use crate::ai::agent::{assess_step_safety, plan_next_step, step_to_input_action};
use crate::ai::digest::SessionDigest;
use crate::ai::macros::{adapt_macro_step, MacroStore};
use crate::ai::vision::{circle_to_ask, detect_mobile_focus, scan_privacy_regions, RegionRequest};
use crate::ai::watchdog::{evaluate_watch_rule, WatchAlert, WatchRule};
use crate::ai::AiClient;
use crate::config::{AiConfig, AppConfig, StreamConfig};
use crate::platform::{InputAction, PlatformBackend};
use crate::stream::privacy::BlurRegion;
use crate::stream::roi::compute_frame_diff;
use crate::stream::{process_and_encode_frame, EncodedFrame};
use crate::system;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;
use tokio::sync::{broadcast, oneshot, watch, RwLock};
use tower_http::cors::CorsLayer;
use tracing::{info, warn};
use uuid::Uuid;

const INDEX_HTML: &str = include_str!("../web/index.html");
const STYLE_CSS: &str = include_str!("../web/style.css");
const APP_JS: &str = include_str!("../web/app.js");
const MANIFEST_JSON: &str = include_str!("../web/manifest.json");
const ICON_SVG: &str = include_str!("../web/icon.svg");
const SW_JS: &str = include_str!("../web/sw.js");

pub struct AppState {
    pub config: RwLock<AppConfig>,
    pub platform: Arc<dyn PlatformBackend>,
    pub ai: AiClient,
    pub latest_frame: RwLock<Option<Arc<EncodedFrame>>>,
    pub blur_regions: RwLock<Vec<BlurRegion>>,
    pub watch_rules: RwLock<Vec<WatchRule>>,
    pub macros: RwLock<MacroStore>,
    pub digest: RwLock<SessionDigest>,
    pub pending_approvals: RwLock<HashMap<String, oneshot::Sender<bool>>>,
    pub event_tx: broadcast::Sender<String>,
    /// Zero-lag latest-frame-wins channel (eliminates frame queue buildup on slow networks)
    pub frame_tx: watch::Sender<Option<Arc<EncodedFrame>>>,
    /// Live System Audio PCM16 24kHz mono broadcast channel
    pub audio_tx: broadcast::Sender<Vec<u8>>,
}

impl AppState {
    pub fn new(config: AppConfig, platform: Arc<dyn PlatformBackend>) -> Arc<Self> {
        let (event_tx, _) = broadcast::channel(128);
        let (frame_tx, _) = watch::channel(None);
        let (audio_tx, _) = broadcast::channel(32);
        let mut digest = SessionDigest::new();
        digest.log(
            "SYSTEM",
            format!("AuraRemote started on {}", platform.platform_name()),
        );

        Arc::new(Self {
            config: RwLock::new(config),
            platform,
            ai: AiClient::new(),
            latest_frame: RwLock::new(None),
            blur_regions: RwLock::new(Vec::new()),
            watch_rules: RwLock::new(Vec::new()),
            macros: RwLock::new(MacroStore::load()),
            digest: RwLock::new(digest),
            pending_approvals: RwLock::new(HashMap::new()),
            event_tx,
            frame_tx,
            audio_tx,
        })
    }

    pub fn emit_event(&self, kind: &str, payload: Value) {
        let msg = json!({ "type": kind, "data": payload }).to_string();
        let _ = self.event_tx.send(msg);
    }
}

fn find_sck_helper() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("auraremote-sck");
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

async fn run_sck_gpu_stream(state: Arc<AppState>, sck_bin: PathBuf) -> bool {
    let stream_cfg = state.config.read().await.stream.clone();
    let disp = state.platform.active_display().max(1);
    let (dw, dh) = state.platform.display_size();
    let fps = stream_cfg.fps.clamp(5, 60);
    let width = stream_cfg.scale_width.clamp(640, 2560);
    let quality = stream_cfg.base_quality.clamp(30, 92);

    let mut child = match tokio::process::Command::new(&sck_bin)
        .args([
            disp.to_string(),
            width.to_string(),
            fps.to_string(),
            quality.to_string(),
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return false,
    };

    let Some(mut stdout) = child.stdout.take() else {
        return false;
    };

    info!(
        "GPU ScreenCaptureKit fast-path active ({}px @ {} FPS, Q={})",
        width, fps, quality
    );

    let mut hdr_buf = [0u8; 5];
    let mut got_any_frame = false;
    let mut last_watchdog_check = Instant::now() - Duration::from_secs(60);

    loop {
        // Restart stream if user switched monitor or changed FPS/scale/quality
        let cur_cfg = state.config.read().await.stream.clone();
        if state.platform.active_display().max(1) != disp
            || cur_cfg.fps.clamp(5, 60) != fps
            || cur_cfg.scale_width.clamp(640, 2560) != width
            || cur_cfg.base_quality.clamp(30, 92) != quality
        {
            let _ = child.kill().await;
            return true;
        }

        if stdout.read_exact(&mut hdr_buf).await.is_err() {
            break;
        }
        let pkt_type = hdr_buf[0];
        let payload_len =
            u32::from_be_bytes([hdr_buf[1], hdr_buf[2], hdr_buf[3], hdr_buf[4]]) as usize;
        if payload_len == 0 || payload_len > 16 * 1024 * 1024 {
            break;
        }

        let mut payload = vec![0u8; payload_len];
        if stdout.read_exact(&mut payload).await.is_err() {
            break;
        }

        // System Audio packet (0x02): forward directly to audio subscribers
        if pkt_type == 0x02 {
            let _ = state.audio_tx.send(payload);
            continue;
        }
        if pkt_type != 0x01 {
            continue;
        }

        let jpeg = payload;
        got_any_frame = true;

        // Zero-copy pass-through when Privacy Blur has no regions; blur only when needed
        let blur_regions = state.blur_regions.read().await.clone();
        let final_frame = if cur_cfg.privacy_blur_enabled && !blur_regions.is_empty() {
            let q = cur_cfg.base_quality;
            match tokio::task::spawn_blocking(move || -> anyhow::Result<EncodedFrame> {
                let mut img = image::load_from_memory(&jpeg)?.to_rgba8();
                crate::stream::privacy::apply_privacy_blur(&mut img, &blur_regions);
                let (fw, fh) = img.dimensions();
                let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
                let mut out = Vec::with_capacity(jpeg.len());
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q.clamp(30, 92))
                    .encode_image(&rgb)?;
                Ok(EncodedFrame::from_gpu_jpeg(out, fw, fh, dw, dh, q))
            })
            .await
            {
                Ok(Ok(f)) => f,
                _ => continue,
            }
        } else {
            let est_h = ((dh as f64 / dw.max(1) as f64) * width as f64).round() as u32;
            EncodedFrame::from_gpu_jpeg(jpeg, width, est_h.max(1), dw, dh, quality)
        };

        let arc_frame = Arc::new(final_frame);
        *state.latest_frame.write().await = Some(arc_frame.clone());
        let _ = state.frame_tx.send(Some(arc_frame.clone()));

        // Periodic AI Watchdog check
        if last_watchdog_check.elapsed() >= Duration::from_secs(8) {
            let active_rules: Vec<WatchRule> = state
                .watch_rules
                .read()
                .await
                .iter()
                .filter(|r| r.active)
                .cloned()
                .collect();
            if !active_rules.is_empty() {
                last_watchdog_check = Instant::now();
                let wd_state = state.clone();
                let wd_jpeg = arc_frame.jpeg_bytes.clone();
                tokio::spawn(async move {
                    let ai_cfg = wd_state.config.read().await.ai.clone();
                    for rule in active_rules {
                        if let Ok(res) =
                            evaluate_watch_rule(&wd_state.ai, &ai_cfg, &rule, &wd_jpeg).await
                        {
                            if res.triggered {
                                {
                                    let mut rules = wd_state.watch_rules.write().await;
                                    if let Some(r) = rules.iter_mut().find(|r| r.id == rule.id) {
                                        r.triggered_count += 1;
                                        r.active = false;
                                    }
                                }
                                wd_state.digest.write().await.log(
                                    "WATCHDOG",
                                    format!("Triggered '{}': {}", rule.condition, res.summary),
                                );
                                let alert = WatchAlert {
                                    rule_id: rule.id,
                                    condition: rule.condition,
                                    summary: res.summary,
                                    timestamp: Utc::now().format("%H:%M:%S").to_string(),
                                    snapshot_b64: B64.encode(&wd_jpeg),
                                };
                                wd_state.emit_event(
                                    "watch_alert",
                                    serde_json::to_value(alert).unwrap_or_default(),
                                );
                            }
                        }
                    }
                });
            }
        }
    }

    got_any_frame
}

pub fn spawn_background_loops(state: Arc<AppState>) {
    // Capture + Privacy Blur + Smart ROI streaming loop (GPU ScreenCaptureKit fast-path first!)
    let cap_state = state.clone();
    tokio::spawn(async move {
        if let Some(sck_bin) = find_sck_helper() {
            loop {
                let worked = run_sck_gpu_stream(cap_state.clone(), sck_bin.clone()).await;
                if !worked {
                    warn!("GPU ScreenCaptureKit unavailable (permission or sandbox) — falling back to standard capture");
                    break;
                }
            }
        }

        let mut prev_img: Option<image::RgbaImage> = None;
        let mut last_sent = Instant::now() - Duration::from_secs(10);
        let mut last_watchdog_check = Instant::now() - Duration::from_secs(60);
        let mut skipped_frames: u64 = 0;

        loop {
            let stream_cfg = cap_state.config.read().await.stream.clone();
            let interval_ms = (1000 / stream_cfg.fps.clamp(1, 60)) as u64;
            let blur_regions = cap_state.blur_regions.read().await.clone();
            let platform = cap_state.platform.clone();

            let raw_cap = tokio::task::spawn_blocking(move || platform.capture_screen()).await;

            if let Ok(Ok(raw)) = raw_cap {
                let diff = prev_img
                    .as_ref()
                    .map(|p| compute_frame_diff(p, &raw.image))
                    .unwrap_or(1.0);

                let heartbeat_due = last_sent.elapsed() >= Duration::from_secs(2);
                if diff < 0.002 && !heartbeat_due && prev_img.is_some() {
                    skipped_frames += 1;
                    tokio::time::sleep(Duration::from_millis(interval_ms)).await;
                    continue;
                }

                prev_img = Some(raw.image.clone());
                let encoded = tokio::task::spawn_blocking(move || {
                    process_and_encode_frame(raw, &stream_cfg, &blur_regions)
                })
                .await;

                if let Ok(Ok(frame)) = encoded {
                    last_sent = Instant::now();
                    let arc_frame = Arc::new(frame);
                    *cap_state.latest_frame.write().await = Some(arc_frame.clone());
                    let _ = cap_state.frame_tx.send(Some(arc_frame.clone()));

                    if skipped_frames > 0 {
                        cap_state.emit_event(
                            "delta_stats",
                            json!({ "skipped_idle_frames": skipped_frames }),
                        );
                    }

                    if diff > 0.03 && last_watchdog_check.elapsed() >= Duration::from_secs(8) {
                        let active_rules: Vec<WatchRule> = cap_state
                            .watch_rules
                            .read()
                            .await
                            .iter()
                            .filter(|r| r.active)
                            .cloned()
                            .collect();

                        if !active_rules.is_empty() {
                            last_watchdog_check = Instant::now();
                            let wd_state = cap_state.clone();
                            let jpeg = arc_frame.jpeg_bytes.clone();
                            tokio::spawn(async move {
                                let ai_cfg = wd_state.config.read().await.ai.clone();
                                for rule in active_rules {
                                    if let Ok(res) =
                                        evaluate_watch_rule(&wd_state.ai, &ai_cfg, &rule, &jpeg)
                                            .await
                                    {
                                        if res.triggered {
                                            {
                                                let mut rules = wd_state.watch_rules.write().await;
                                                if let Some(r) =
                                                    rules.iter_mut().find(|r| r.id == rule.id)
                                                {
                                                    r.triggered_count += 1;
                                                    r.active = false;
                                                }
                                            }
                                            wd_state.digest.write().await.log(
                                                "WATCHDOG",
                                                format!(
                                                    "Triggered '{}': {}",
                                                    rule.condition, res.summary
                                                ),
                                            );
                                            let alert = WatchAlert {
                                                rule_id: rule.id,
                                                condition: rule.condition,
                                                summary: res.summary,
                                                timestamp: Utc::now()
                                                    .format("%H:%M:%S")
                                                    .to_string(),
                                                snapshot_b64: B64.encode(&jpeg),
                                            };
                                            wd_state.emit_event(
                                                "watch_alert",
                                                serde_json::to_value(alert).unwrap_or_default(),
                                            );
                                        }
                                    }
                                }
                            });
                        }
                    }
                }
            }

            tokio::time::sleep(Duration::from_millis(interval_ms)).await;
        }
    });
}

pub fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(|| async { Html(INDEX_HTML) }))
        .route(
            "/style.css",
            get(|| async { ([("content-type", "text/css; charset=utf-8")], STYLE_CSS) }),
        )
        .route(
            "/app.js",
            get(|| async {
                (
                    [("content-type", "application/javascript; charset=utf-8")],
                    APP_JS,
                )
            }),
        )
        .route(
            "/manifest.json",
            get(|| async {
                (
                    [("content-type", "application/manifest+json; charset=utf-8")],
                    MANIFEST_JSON,
                )
            }),
        )
        .route(
            "/icon.svg",
            get(|| async { ([("content-type", "image/svg+xml")], ICON_SVG) }),
        )
        .route(
            "/sw.js",
            get(|| async {
                (
                    [("content-type", "application/javascript; charset=utf-8")],
                    SW_JS,
                )
            }),
        )
        .route("/ws", get(ws_handler))
        .route("/api/status", get(api_status))
        .route("/api/displays", get(api_get_displays))
        .route("/api/displays/select", post(api_select_display))
        .route("/api/config", get(api_get_config).post(api_update_config))
        .route("/api/ai/agent", post(api_ai_agent))
        .route("/api/ai/approve", post(api_ai_approve))
        .route("/api/ai/circle", post(api_circle_to_ask))
        .route("/api/ai/focus", post(api_mobile_focus))
        .route("/api/ai/privacy-scan", post(api_privacy_scan))
        .route(
            "/api/privacy",
            get(api_get_privacy)
                .post(api_add_privacy)
                .delete(api_clear_privacy),
        )
        .route("/api/watchdog", get(api_get_watchdog).post(api_add_watchdog))
        .route("/api/watchdog/:id", delete(api_delete_watchdog))
        .route("/api/macros", get(api_get_macros))
        .route("/api/macros/record/start", post(api_macro_record_start))
        .route("/api/macros/record/stop", post(api_macro_record_stop))
        .route("/api/macros/:id/run", post(api_macro_run))
        .route("/api/macros/:id", delete(api_macro_delete))
        .route("/api/digest", get(api_get_digest))
        // Deep OS Control endpoints (v0.3.0)
        .route("/api/shell", post(api_shell_exec))
        .route("/api/files", get(api_files_list))
        .route("/api/files/upload", post(api_files_upload))
        .route("/api/files/download", get(api_files_download))
        .route("/api/clipboard", get(api_clipboard_get).post(api_clipboard_set))
        .route("/api/system/stats", get(api_system_stats))
        .route("/api/system/processes", get(api_system_processes))
        .route("/api/system/kill", post(api_system_kill))
        .route("/api/system/apps", get(api_system_apps))
        .route("/api/system/apps/focus", post(api_system_app_focus))
        .route("/api/system/volume", post(api_system_volume))
        .route("/api/system/power", post(api_system_power))
        .route("/api/system/ax", get(api_system_ax))
        .route("/api/system/launchagent", post(api_system_launchagent))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

#[derive(Deserialize)]
struct AuthQuery {
    token: Option<String>,
}

async fn verify_auth(
    state: &AppState,
    headers: &HeaderMap,
    query_token: Option<&str>,
) -> Result<(), StatusCode> {
    let expected = state.config.read().await.pairing_token.clone();
    let header_token = headers
        .get("x-aura-token")
        .and_then(|v| v.to_str().ok());
    let provided = header_token.or(query_token).unwrap_or("");
    if provided == expected {
        Ok(())
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if verify_auth(&state, &headers, q.token.as_deref()).await.is_err() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn handle_socket(socket: WebSocket, state: Arc<AppState>) {
    info!("WebSocket client connected");
    state
        .digest
        .write()
        .await
        .log("CONNECTION", "Remote browser client connected");

    let (mut sender, mut receiver) = socket.split();
    let mut frame_rx = state.frame_tx.subscribe();
    let mut event_rx = state.event_tx.subscribe();
    let mut audio_rx = state.audio_tx.subscribe();
    let audio_enabled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let audio_flag_send = audio_enabled.clone();

    let wrap_packet = |tag: u8, data: &[u8]| -> Vec<u8> {
        let mut out = Vec::with_capacity(1 + data.len());
        out.push(tag);
        out.extend_from_slice(data);
        out
    };

    // Send initial frame immediately if available
    if let Some(frame) = state.latest_frame.read().await.clone() {
        let meta = json!({
            "type": "frame_meta",
            "data": {
                "width": frame.width,
                "height": frame.height,
                "display_width": frame.display_width,
                "display_height": frame.display_height,
                "roi": frame.roi,
                "is_fallback": frame.is_fallback,
            }
        });
        let _ = sender.send(Message::Text(meta.to_string())).await;
        let _ = sender
            .send(Message::Binary(wrap_packet(0x01, &frame.jpeg_bytes)))
            .await;
    }

    let send_task = tokio::spawn(async move {
        let mut frame_count = 0u64;
        loop {
            tokio::select! {
                Ok(()) = frame_rx.changed() => {
                    let frame = match frame_rx.borrow_and_update().clone() {
                        Some(f) => f,
                        None => continue,
                    };
                    frame_count += 1;
                    if frame_count % 30 == 1 {
                        let meta = json!({
                            "type": "frame_meta",
                            "data": {
                                "width": frame.width,
                                "height": frame.height,
                                "display_width": frame.display_width,
                                "display_height": frame.display_height,
                                "roi": frame.roi,
                                "is_fallback": frame.is_fallback,
                            }
                        });
                        if sender.send(Message::Text(meta.to_string())).await.is_err() {
                            break;
                        }
                    }
                    let mut pkt = Vec::with_capacity(1 + frame.jpeg_bytes.len());
                    pkt.push(0x01);
                    pkt.extend_from_slice(&frame.jpeg_bytes);
                    if sender.send(Message::Binary(pkt)).await.is_err() {
                        break;
                    }
                }
                Ok(pcm) = audio_rx.recv() => {
                    if audio_flag_send.load(std::sync::atomic::Ordering::Relaxed) {
                        let mut pkt = Vec::with_capacity(1 + pcm.len());
                        pkt.push(0x02);
                        pkt.extend_from_slice(&pcm);
                        if sender.send(Message::Binary(pkt)).await.is_err() {
                            break;
                        }
                    }
                }
                Ok(ev) = event_rx.recv() => {
                    if sender.send(Message::Text(ev)).await.is_err() {
                        break;
                    }
                }
            }
        }
    });

    while let Some(Ok(msg)) = receiver.next().await {
        if let Message::Text(txt) = msg {
            if let Ok(val) = serde_json::from_str::<Value>(&txt) {
                if val["kind"].as_str() == Some("audio_toggle") {
                    let on = val["enabled"].as_bool().unwrap_or(false);
                    audio_enabled.store(on, std::sync::atomic::Ordering::Relaxed);
                    continue;
                }
            }
            if let Ok(action) = serde_json::from_str::<InputAction>(&txt) {
                let _ = state.platform.execute_input(&action);
                let hint = format!("{:?}", action);
                state.macros.write().await.record_action(action, hint);
            }
        }
    }

    send_task.abort();
    info!("WebSocket client disconnected");
}

async fn api_status(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let (dw, dh) = state.platform.display_size();
    let frame_info = state.latest_frame.read().await.as_ref().map(|f| {
        json!({
            "width": f.width,
            "height": f.height,
            "roi": f.roi,
            "is_fallback": f.is_fallback,
        })
    });
    let cfg = state.config.read().await;
    Ok(Json(json!({
        "app": "AuraRemote",
        "version": env!("CARGO_PKG_VERSION"),
        "platform": state.platform.platform_name(),
        "display": { "width": dw, "height": dh },
        "frame": frame_info,
        "ai_provider": cfg.ai.provider,
        "ai_model": cfg.ai.model,
        "smart_roi": cfg.stream.smart_roi_enabled,
        "privacy_blur": cfg.stream.privacy_blur_enabled,
    })))
}

async fn api_get_config(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let cfg = state.config.read().await;
    let mut ai = cfg.ai.clone();
    if !ai.api_key.is_empty() {
        ai.api_key = "••••••••".to_string();
    }
    Ok(Json(json!({
        "ai": ai,
        "stream": cfg.stream,
    })))
}

#[derive(Deserialize)]
struct UpdateConfigReq {
    ai: Option<AiConfig>,
    stream: Option<StreamConfig>,
}

async fn api_update_config(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<UpdateConfigReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let mut cfg = state.config.write().await;
    if let Some(mut new_ai) = req.ai {
        if new_ai.api_key == "••••••••" || new_ai.api_key.is_empty() {
            // Preserve existing key if user didn't overwrite it
            if !cfg.ai.api_key.is_empty() && new_ai.provider == cfg.ai.provider {
                new_ai.api_key = cfg.ai.api_key.clone();
            }
        }
        cfg.ai = new_ai;
    }
    if let Some(new_stream) = req.stream {
        cfg.stream = new_stream;
    }
    let _ = cfg.save();
    state
        .digest
        .write()
        .await
        .log("CONFIG", format!("Updated AI provider: {:?} ({})", cfg.ai.provider, cfg.ai.model));
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct AgentTaskReq {
    goal: String,
}

async fn api_ai_agent(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<AgentTaskReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let task_id = Uuid::new_v4().to_string();
    let goal = req.goal.trim().to_string();
    if goal.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }

    state
        .digest
        .write()
        .await
        .log("AI_AGENT", format!("Started task: {}", goal));

    let bg_state = state.clone();
    let bg_task_id = task_id.clone();
    tokio::spawn(async move {
        let ai_cfg = bg_state.config.read().await.ai.clone();
        let mut history = Vec::new();
        bg_state.emit_event(
            "agent_log",
            json!({ "task_id": bg_task_id, "status": "running", "message": format!("Đang thực hiện: {}", goal) }),
        );

        for step_idx in 1..=ai_cfg.max_agent_steps.clamp(1, 25) {
            let jpeg = match bg_state.latest_frame.read().await.clone() {
                Some(f) => f.jpeg_bytes.clone(),
                None => {
                    bg_state.emit_event(
                        "agent_log",
                        json!({ "task_id": bg_task_id, "status": "error", "message": "Chưa có khung hình để phân tích." }),
                    );
                    return;
                }
            };

            let ax_tree = tokio::task::spawn_blocking(system::read_accessibility_tree)
                .await
                .unwrap_or_default();

            let planned = match plan_next_step(
                &bg_state.ai,
                &ai_cfg,
                &goal,
                &history,
                &ax_tree,
                &jpeg,
            )
            .await
            {
                Ok(s) => s,
                Err(e) => {
                    warn!("AI Agent step failed: {}", e);
                    bg_state.emit_event(
                        "agent_log",
                        json!({ "task_id": bg_task_id, "status": "error", "message": format!("Lỗi AI: {}", e) }),
                    );
                    bg_state
                        .digest
                        .write()
                        .await
                        .log("AI_ERROR", format!("Agent error: {}", e));
                    return;
                }
            };

            if planned.action == "done" {
                let msg = if planned.summary.is_empty() {
                    planned.thought.clone()
                } else {
                    planned.summary.clone()
                };
                bg_state.emit_event(
                    "agent_log",
                    json!({ "task_id": bg_task_id, "status": "done", "message": msg }),
                );
                bg_state
                    .digest
                    .write()
                    .await
                    .log("AI_AGENT", format!("Completed: {}", msg));
                return;
            }

            // Human-in-the-loop Safety Guard
            if ai_cfg.safety_guard {
                let safety = assess_step_safety(&planned);
                if safety.is_sensitive {
                    let approval_id = Uuid::new_v4().to_string();
                    let (tx, rx) = oneshot::channel::<bool>();
                    bg_state
                        .pending_approvals
                        .write()
                        .await
                        .insert(approval_id.clone(), tx);

                    bg_state.emit_event(
                        "safety_prompt",
                        json!({
                            "approval_id": approval_id,
                            "task_id": bg_task_id,
                            "reason": safety.reason,
                            "action": planned.action,
                            "thought": planned.thought,
                            "text": planned.text,
                        }),
                    );

                    let approved = tokio::time::timeout(Duration::from_secs(60), rx)
                        .await
                        .ok()
                        .and_then(|r| r.ok())
                        .unwrap_or(false);

                    bg_state.pending_approvals.write().await.remove(&approval_id);

                    if !approved {
                        bg_state.emit_event(
                            "agent_log",
                            json!({ "task_id": bg_task_id, "status": "stopped", "message": "Đã hủy thao tác nhạy cảm theo yêu cầu người dùng." }),
                        );
                        bg_state.digest.write().await.log(
                            "SAFETY_GUARD",
                            format!("User rejected sensitive action: {}", planned.thought),
                        );
                        return;
                    }
                    bg_state.digest.write().await.log(
                        "SAFETY_GUARD",
                        format!("User approved sensitive action: {}", planned.thought),
                    );
                }
            }

            if planned.action == "shell_cmd" && !planned.cmd.is_empty() {
                let cmd_str = planned.cmd.clone();
                let res = tokio::task::spawn_blocking(move || system::run_shell_command(&cmd_str, None))
                    .await;
                if let Ok(Ok(out)) = res {
                    let preview = if out.stdout.trim().is_empty() {
                        out.stderr.chars().take(240).collect::<String>()
                    } else {
                        out.stdout.chars().take(240).collect::<String>()
                    };
                    history.push(format!("Shell `{}` (exit {}): {}", planned.cmd, out.exit_code, preview));
                    bg_state.emit_event(
                        "agent_log",
                        json!({ "task_id": bg_task_id, "status": "step", "message": format!("💻 Shell: {} -> exit {}", planned.cmd, out.exit_code) }),
                    );
                }
            } else if let Some(input_action) = step_to_input_action(&planned) {
                let _ = bg_state.platform.execute_input(&input_action);
            }

            let step_desc = format!(
                "Step {}: {} -> {}",
                step_idx, planned.action, planned.thought
            );
            history.push(step_desc.clone());
            bg_state.emit_event(
                "agent_log",
                json!({ "task_id": bg_task_id, "status": "step", "message": step_desc }),
            );

            tokio::time::sleep(Duration::from_millis(900)).await;
        }

        bg_state.emit_event(
            "agent_log",
            json!({ "task_id": bg_task_id, "status": "done", "message": "Đã hoàn tất số bước tối đa cho tác vụ." }),
        );
    });

    Ok(Json(json!({ "ok": true, "task_id": task_id })))
}

#[derive(Deserialize)]
struct ApprovalReq {
    approval_id: String,
    approved: bool,
}

async fn api_ai_approve(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<ApprovalReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    if let Some(tx) = state.pending_approvals.write().await.remove(&req.approval_id) {
        let _ = tx.send(req.approved);
        Ok(Json(json!({ "ok": true })))
    } else {
        Ok(Json(json!({ "ok": false, "message": "Approval expired" })))
    }
}

async fn api_circle_to_ask(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<RegionRequest>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let frame = state
        .latest_frame
        .read()
        .await
        .clone()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let ai_cfg = state.config.read().await.ai.clone();

    let rgba = frame
        .to_rgba()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    match circle_to_ask(&state.ai, &ai_cfg, &rgba, &req).await {
        Ok(answer) => {
            state.digest.write().await.log(
                "CIRCLE_AI",
                format!("Mode '{}' analyzed selected region", req.mode),
            );
            Ok(Json(json!({ "ok": true, "result": answer })))
        }
        Err(e) => Ok(Json(json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn api_mobile_focus(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let frame = state
        .latest_frame
        .read()
        .await
        .clone()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let ai_cfg = state.config.read().await.ai.clone();

    match detect_mobile_focus(&state.ai, &ai_cfg, &frame.jpeg_bytes).await {
        Ok(focus) => Ok(Json(json!({ "ok": true, "focus": focus }))),
        Err(e) => Ok(Json(json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn api_privacy_scan(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let frame = state
        .latest_frame
        .read()
        .await
        .clone()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let ai_cfg = state.config.read().await.ai.clone();

    match scan_privacy_regions(&state.ai, &ai_cfg, &frame.jpeg_bytes).await {
        Ok(regions) => {
            let count = regions.len();
            if count > 0 {
                state.blur_regions.write().await.extend(regions.clone());
                state.digest.write().await.log(
                    "PRIVACY",
                    format!("AI auto-blurred {} sensitive region(s)", count),
                );
            }
            Ok(Json(json!({ "ok": true, "added": count, "regions": regions })))
        }
        Err(e) => Ok(Json(json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn api_get_privacy(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let regions = state.blur_regions.read().await.clone();
    Ok(Json(json!({ "regions": regions })))
}

async fn api_add_privacy(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(region): Json<BlurRegion>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    state.blur_regions.write().await.push(region);
    Ok(Json(json!({ "ok": true })))
}

async fn api_clear_privacy(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    state.blur_regions.write().await.clear();
    Ok(Json(json!({ "ok": true })))
}

async fn api_get_watchdog(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let rules = state.watch_rules.read().await.clone();
    Ok(Json(json!({ "rules": rules })))
}

#[derive(Deserialize)]
struct AddWatchReq {
    condition: String,
}

async fn api_add_watchdog(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<AddWatchReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let rule = WatchRule::new(req.condition.trim().to_string());
    state.watch_rules.write().await.push(rule.clone());
    state
        .digest
        .write()
        .await
        .log("WATCHDOG", format!("Added rule: {}", rule.condition));
    Ok(Json(json!({ "ok": true, "rule": rule })))
}

async fn api_delete_watchdog(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    state.watch_rules.write().await.retain(|r| r.id != id);
    Ok(Json(json!({ "ok": true })))
}

async fn api_get_macros(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let store = state.macros.read().await;
    Ok(Json(json!({
        "recording": store.recording_name,
        "recorded_steps": store.recording_steps.len(),
        "macros": store.macros,
    })))
}

#[derive(Deserialize)]
struct MacroStartReq {
    name: String,
}

async fn api_macro_record_start(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<MacroStartReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    state.macros.write().await.start_recording(req.name);
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct MacroStopReq {
    #[serde(default)]
    description: String,
}

async fn api_macro_record_stop(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<MacroStopReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let saved = state.macros.write().await.stop_recording(req.description);
    Ok(Json(json!({ "ok": saved.is_some(), "macro": saved })))
}

#[derive(Deserialize, Default)]
struct MacroRunReq {
    #[serde(default)]
    adaptive: bool,
}

async fn api_macro_run(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    body: Option<Json<MacroRunReq>>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let adaptive = body.map(|b| b.adaptive).unwrap_or(false);
    let found = state
        .macros
        .read()
        .await
        .macros
        .iter()
        .find(|m| m.id == id)
        .cloned();

    if let Some(m) = found {
        let bg = state.clone();
        tokio::spawn(async move {
            bg.digest.write().await.log(
                "MACRO",
                format!(
                    "Running Smart Macro '{}' (adaptive={})",
                    m.name, adaptive
                ),
            );
            let ai_cfg = bg.config.read().await.ai.clone();
            for step in &m.steps {
                let action_to_run = if adaptive {
                    if let Some(frame) = bg.latest_frame.read().await.clone() {
                        adapt_macro_step(&bg.ai, &ai_cfg, step, &frame.jpeg_bytes).await
                    } else {
                        step.action.clone()
                    }
                } else {
                    step.action.clone()
                };
                let _ = bg.platform.execute_input(&action_to_run);
                tokio::time::sleep(Duration::from_millis(step.delay_ms.max(80))).await;
            }
            bg.emit_event(
                "agent_log",
                json!({ "status": "done", "message": format!("Smart Macro '{}' hoàn tất ({} bước, adaptive={}).", m.name, m.steps.len(), adaptive) }),
            );
        });
        Ok(Json(json!({ "ok": true, "adaptive": adaptive })))
    } else {
        Err(StatusCode::NOT_FOUND)
    }
}

async fn api_get_displays(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    Ok(Json(json!({
        "active": state.platform.active_display(),
        "displays": state.platform.list_displays(),
    })))
}

#[derive(Deserialize)]
struct SelectDisplayReq {
    id: u32,
}

async fn api_select_display(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<SelectDisplayReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    match state.platform.select_display(req.id) {
        Ok(()) => {
            state
                .digest
                .write()
                .await
                .log("DISPLAY", format!("Switched active monitor to #{}", req.id));
            Ok(Json(json!({ "ok": true, "active": req.id })))
        }
        Err(e) => Ok(Json(json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn api_macro_delete(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let ok = state.macros.write().await.delete(&id);
    Ok(Json(json!({ "ok": ok })))
}

#[derive(Serialize)]
struct DigestResponse {
    started_at: String,
    entries: Vec<crate::ai::digest::DigestEntry>,
    markdown: String,
}

async fn api_get_digest(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<DigestResponse>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let d = state.digest.read().await;
    Ok(Json(DigestResponse {
        started_at: d.started_at.clone(),
        entries: d.entries.clone(),
        markdown: d.to_markdown(),
    }))
}

// ============================================================================
// Deep OS Control APIs (v0.3.0): Shell, Files, Clipboard, System, AX, LaunchAgent
// ============================================================================

#[derive(Deserialize)]
struct ShellExecReq {
    command: String,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    force: bool,
}

async fn api_shell_exec(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<ShellExecReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let safety_on = state.config.read().await.ai.safety_guard;
    if safety_on && !req.force {
        if let Some(reason) = system::is_dangerous_shell_cmd(&req.command) {
            return Ok(Json(json!({
                "ok": false,
                "requires_confirmation": true,
                "reason": reason,
            })));
        }
    }

    let cmd = req.command.clone();
    let cwd = req.cwd.clone();
    state
        .digest
        .write()
        .await
        .log("SHELL", format!("Executed: {}", cmd));

    let res = tokio::task::spawn_blocking(move || system::run_shell_command(&cmd, cwd.as_deref()))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    match res {
        Ok(out) => Ok(Json(json!({ "ok": true, "result": out }))),
        Err(e) => Ok(Json(json!({ "ok": false, "error": e.to_string() }))),
    }
}

#[derive(Deserialize)]
struct PathQuery {
    token: Option<String>,
    path: Option<String>,
}

async fn api_files_list(
    State(state): State<Arc<AppState>>,
    Query(q): Query<PathQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let p = q.path.clone();
    let res = tokio::task::spawn_blocking(move || system::list_directory(p.as_deref()))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    match res {
        Ok((cwd, entries)) => Ok(Json(json!({ "ok": true, "path": cwd, "entries": entries }))),
        Err(e) => Ok(Json(json!({ "ok": false, "error": e.to_string() }))),
    }
}

#[derive(Deserialize)]
struct FileUploadReq {
    dir: String,
    filename: String,
    data_b64: String,
}

async fn api_files_upload(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<FileUploadReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let bytes = B64
        .decode(req.data_b64.trim())
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let dir = req.dir.clone();
    let filename = req.filename.clone();
    let res = tokio::task::spawn_blocking(move || system::write_uploaded_file(&dir, &filename, &bytes))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    match res {
        Ok(saved) => {
            state
                .digest
                .write()
                .await
                .log("FILES", format!("Uploaded file to {}", saved));
            Ok(Json(json!({ "ok": true, "saved_path": saved })))
        }
        Err(e) => Ok(Json(json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn api_files_download(
    State(state): State<Arc<AppState>>,
    Query(q): Query<PathQuery>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if verify_auth(&state, &headers, q.token.as_deref()).await.is_err() {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some(path) = q.path else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match tokio::task::spawn_blocking(move || system::read_download_file(&path)).await {
        Ok(Ok((name, bytes))) => (
            [
                ("content-type", "application/octet-stream".to_string()),
                (
                    "content-disposition",
                    format!("attachment; filename=\"{}\"", name),
                ),
            ],
            bytes,
        )
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn api_clipboard_get(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let txt = tokio::task::spawn_blocking(system::get_clipboard)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default();
    Ok(Json(json!({ "ok": true, "text": txt })))
}

#[derive(Deserialize)]
struct ClipboardReq {
    text: String,
}

async fn api_clipboard_set(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<ClipboardReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let txt = req.text;
    let _ = tokio::task::spawn_blocking(move || system::set_clipboard(&txt)).await;
    Ok(Json(json!({ "ok": true })))
}

async fn api_system_stats(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let stats = tokio::task::spawn_blocking(system::get_system_stats)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({ "ok": true, "stats": stats })))
}

async fn api_system_processes(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let procs = tokio::task::spawn_blocking(system::list_top_processes)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({ "ok": true, "processes": procs })))
}

#[derive(Deserialize)]
struct KillReq {
    pid: u32,
}

async fn api_system_kill(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<KillReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let pid = req.pid;
    let _ = tokio::task::spawn_blocking(move || system::kill_process(pid)).await;
    state
        .digest
        .write()
        .await
        .log("SYSTEM", format!("Force-killed PID {}", pid));
    Ok(Json(json!({ "ok": true })))
}

async fn api_system_apps(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let apps = tokio::task::spawn_blocking(system::list_running_apps)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({ "ok": true, "apps": apps })))
}

#[derive(Deserialize)]
struct AppFocusReq {
    name: String,
}

async fn api_system_app_focus(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<AppFocusReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let name = req.name;
    let _ = tokio::task::spawn_blocking(move || system::focus_or_launch_app(&name)).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct VolumeReq {
    level: u8,
}

async fn api_system_volume(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<VolumeReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let level = req.level;
    let _ = tokio::task::spawn_blocking(move || system::set_volume(level)).await;
    Ok(Json(json!({ "ok": true, "level": level })))
}

#[derive(Deserialize)]
struct PowerReq {
    action: String,
}

async fn api_system_power(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<PowerReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let act = req.action;
    let res = tokio::task::spawn_blocking(move || system::power_action(&act))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    match res {
        Ok(msg) => Ok(Json(json!({ "ok": true, "message": msg }))),
        Err(e) => Ok(Json(json!({ "ok": false, "error": e.to_string() }))),
    }
}

async fn api_system_ax(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    let tree = tokio::task::spawn_blocking(system::read_accessibility_tree)
        .await
        .unwrap_or_default();
    Ok(Json(json!({ "ok": true, "tree": tree })))
}

#[derive(Deserialize)]
struct LaunchAgentReq {
    enable: bool,
}

async fn api_system_launchagent(
    State(state): State<Arc<AppState>>,
    Query(q): Query<AuthQuery>,
    headers: HeaderMap,
    Json(req): Json<LaunchAgentReq>,
) -> Result<Json<Value>, StatusCode> {
    verify_auth(&state, &headers, q.token.as_deref()).await?;
    if req.enable {
        let cfg = state.config.read().await;
        let port = cfg.port;
        let token = cfg.pairing_token.clone();
        match system::install_launch_agent(port, &token) {
            Ok(p) => Ok(Json(json!({ "ok": true, "installed": true, "path": p }))),
            Err(e) => Ok(Json(json!({ "ok": false, "error": e.to_string() }))),
        }
    } else {
        match system::uninstall_launch_agent() {
            Ok(()) => Ok(Json(json!({ "ok": true, "installed": false }))),
            Err(e) => Ok(Json(json!({ "ok": false, "error": e.to_string() }))),
        }
    }
}
