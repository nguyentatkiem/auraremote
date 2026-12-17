use auraremote::config::AppConfig;
use auraremote::platform::{CapturedFrame, DisplayInfo, InputAction, MouseButton, PlatformBackend};
use auraremote::server::{build_router, AppState};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use image::{Rgba, RgbaImage};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;
use tower::ServiceExt;

struct MockPlatform {
    active: AtomicU32,
    executed: Mutex<Vec<InputAction>>,
}

impl MockPlatform {
    fn new() -> Self {
        Self {
            active: AtomicU32::new(1),
            executed: Mutex::new(Vec::new()),
        }
    }
}

impl PlatformBackend for MockPlatform {
    fn display_size(&self) -> (u32, u32) {
        (1920, 1080)
    }

    fn list_displays(&self) -> Vec<DisplayInfo> {
        vec![
            DisplayInfo {
                id: 1,
                name: "Built-in Retina".into(),
                width: 1512,
                height: 982,
                scale: 2.0,
            },
            DisplayInfo {
                id: 2,
                name: "External 4K".into(),
                width: 1920,
                height: 1080,
                scale: 2.0,
            },
        ]
    }

    fn active_display(&self) -> u32 {
        self.active.load(Ordering::Relaxed)
    }

    fn select_display(&self, id: u32) -> anyhow::Result<()> {
        if id == 1 || id == 2 {
            self.active.store(id, Ordering::Relaxed);
            Ok(())
        } else {
            Err(anyhow::anyhow!("invalid display"))
        }
    }

    fn capture_screen(&self) -> anyhow::Result<CapturedFrame> {
        Ok(CapturedFrame {
            image: RgbaImage::from_pixel(320, 180, Rgba([20, 30, 50, 255])),
            display_width: 1920,
            display_height: 1080,
            is_fallback: false,
        })
    }

    fn execute_input(&self, action: &InputAction) -> anyhow::Result<()> {
        self.executed.lock().unwrap().push(action.clone());
        Ok(())
    }

    fn platform_name(&self) -> &'static str {
        "MockPlatform"
    }
}

async fn read_json(resp: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn setup() -> (axum::Router, Arc<AppState>, Arc<MockPlatform>) {
    let cfg = AppConfig::default_with_token(7443, "secret-pin".to_string());
    let mock = Arc::new(MockPlatform::new());
    let state = AppState::new(cfg, mock.clone());
    let app = build_router(state.clone());
    (app, state, mock)
}

#[tokio::test]
async fn test_auth_and_embedded_web_ui() {
    let (app, _, _) = setup();

    // Embedded Web UI loads without auth
    let res = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Protected API rejects missing/wrong token
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // Protected API accepts valid X-Aura-Token
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .header("x-aura-token", "secret-pin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = read_json(res).await;
    assert_eq!(body["app"], "AuraRemote");
    assert_eq!(body["platform"], "MockPlatform");
}

#[tokio::test]
async fn test_multi_monitor_display_selection() {
    let (app, _, mock) = setup();

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/displays")
                .header("x-aura-token", "secret-pin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = read_json(res).await;
    assert_eq!(body["displays"].as_array().unwrap().len(), 2);
    assert_eq!(body["active"], 1);

    let res = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/displays/select")
                .header("x-aura-token", "secret-pin")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "id": 2 }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(mock.active_display(), 2);
}

#[tokio::test]
async fn test_privacy_watchdog_macros_and_digest_flow() {
    let (app, state, _) = setup();

    // 1. Add Privacy Blur region
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/privacy")
                .header("x-aura-token", "secret-pin")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "x": 0.1, "y": 0.2, "w": 0.3, "h": 0.1, "label": "API Key" })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(state.blur_regions.read().await.len(), 1);

    // 2. Add Watchdog rule
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/watchdog")
                .header("x-aura-token", "secret-pin")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "condition": "Notify when cargo build finishes" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let wd_json = read_json(res).await;
    let rule_id = wd_json["rule"]["id"].as_str().unwrap().to_string();
    assert_eq!(state.watch_rules.read().await.len(), 1);

    // Delete Watchdog rule
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/watchdog/{}", rule_id))
                .header("x-aura-token", "secret-pin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(state.watch_rules.read().await.len(), 0);

    // 3. Record & stop Smart Macro
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/macros/record/start")
                .header("x-aura-token", "secret-pin")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "name": "Build & Test" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    state.macros.write().await.record_action(
        InputAction::Click {
            x: 0.5,
            y: 0.5,
            button: MouseButton::Left,
        },
        "Click Run button".into(),
    );

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/macros/record/stop")
                .header("x-aura-token", "secret-pin")
                .header("content-type", "application/json")
                .body(Body::from(json!({ "description": "CI macro" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let macro_json = read_json(res).await;
    assert_eq!(macro_json["ok"], true);
    let macro_id = macro_json["macro"]["id"].as_str().unwrap().to_string();

    // Delete test macro so it doesn't pollute user's ~/.auraremote/macros.json
    let _ = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/macros/{}", macro_id))
                .header("x-aura-token", "secret-pin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    // 4. Safety Guard Approval channel round-trip
    let (tx, rx) = oneshot::channel::<bool>();
    state
        .pending_approvals
        .write()
        .await
        .insert("approval-123".into(), tx);

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/ai/approve")
                .header("x-aura-token", "secret-pin")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "approval_id": "approval-123", "approved": true }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(rx.await.unwrap(), true);

    // 5. Session Digest redacts secrets automatically
    state
        .digest
        .write()
        .await
        .log("TEST", "Using key sk-secret1234567890abcdef123456");

    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/digest")
                .header("x-aura-token", "secret-pin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let digest = read_json(res).await;
    let md = digest["markdown"].as_str().unwrap();
    assert!(!md.contains("sk-secret1234567890abcdef123456"));
    assert!(md.contains("[REDACTED_OPENAI_KEY]"));
}

#[tokio::test]
async fn test_deep_os_shell_files_and_system_apis() {
    let (app, _, _) = setup();

    // 1. Dangerous shell command intercepted by Safety Guard
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/shell")
                .header("x-aura-token", "secret-pin")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "command": "sudo rm -rf /tmp/fake" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = read_json(res).await;
    assert_eq!(body["requires_confirmation"], true);

    // 2. Safe shell command executes cleanly
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/shell")
                .header("x-aura-token", "secret-pin")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "command": "echo deep_os_v03" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let body = read_json(res).await;
    assert_eq!(body["ok"], true);
    assert!(body["result"]["stdout"].as_str().unwrap().contains("deep_os_v03"));

    // 3. File listing on current directory (valid URI across macOS/Linux/Windows)
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/files?path=.")
                .header("x-aura-token", "secret-pin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let files = read_json(res).await;
    assert_eq!(files["ok"], true);

    // 4. System stats endpoint
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/system/stats")
                .header("x-aura-token", "secret-pin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let stats = read_json(res).await;
    assert_eq!(stats["ok"], true);
    assert!(stats["stats"]["hostname"].is_string());
}
