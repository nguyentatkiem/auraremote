use super::{extract_json_block, AiClient};
use crate::config::AiConfig;
use crate::stream::privacy::BlurRegion;
use anyhow::Result;
use image::{codecs::jpeg::JpegEncoder, DynamicImage, RgbaImage};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
pub struct RegionRequest {
    /// Normalized coordinates 0.0..=1.0
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Mode: "ocr", "explain", "translate", "ask"
    pub mode: String,
    #[serde(default)]
    pub question: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MobileFocusSuggestion {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub context_label: String,
    pub suggested_shortcuts: Vec<String>,
}

fn crop_and_encode(img: &RgbaImage, x: f32, y: f32, w: f32, h: f32) -> Result<Vec<u8>> {
    let (iw, ih) = img.dimensions();
    let cx = (x.clamp(0.0, 1.0) * iw as f32) as u32;
    let cy = (y.clamp(0.0, 1.0) * ih as f32) as u32;
    let cw = (w.clamp(0.02, 1.0) * iw as f32).max(16.0) as u32;
    let ch = (h.clamp(0.02, 1.0) * ih as f32).max(16.0) as u32;
    let cw = cw.min(iw.saturating_sub(cx)).max(1);
    let ch = ch.min(ih.saturating_sub(cy)).max(1);

    let cropped = DynamicImage::ImageRgba8(img.clone())
        .crop_imm(cx, cy, cw, ch)
        .to_rgb8();
    let mut buf = Vec::new();
    JpegEncoder::new_with_quality(&mut buf, 92).encode_image(&cropped)?;
    Ok(buf)
}

pub async fn circle_to_ask(
    client: &AiClient,
    cfg: &AiConfig,
    frame: &RgbaImage,
    req: &RegionRequest,
) -> Result<String> {
    let jpeg = crop_and_encode(frame, req.x, req.y, req.w, req.h)?;
    let (sys, prompt) = match req.mode.as_str() {
        "ocr" => (
            "You are a precision OCR engine. Extract ALL visible text cleanly with original formatting. Return ONLY the extracted text without commentary.",
            "Extract all text from this cropped screen region.",
        ),
        "translate" => (
            "You are a concise technical translator. Translate all visible text in the image into natural Vietnamese, preserving code identifiers.",
            "Translate the visible content into Vietnamese.",
        ),
        "explain" => (
            "You are a senior software engineer & desktop assistant. Concisely explain the error, code, UI, or log shown in the image in Vietnamese and suggest the exact fix if it is an error.",
            "Explain what is shown in this screen region and how to resolve any issue.",
        ),
        _ => (
            "You are a helpful AI visual assistant analyzing a cropped desktop screen region. Reply concisely in Vietnamese.",
            if req.question.is_empty() {
                "Describe and analyze this screen region."
            } else {
                req.question.as_str()
            },
        ),
    };

    client
        .complete_vision(cfg, sys, prompt, Some(&jpeg))
        .await
}

pub async fn detect_mobile_focus(
    client: &AiClient,
    cfg: &AiConfig,
    full_jpeg: &[u8],
) -> Result<MobileFocusSuggestion> {
    let sys = r#"You are a Smart Mobile Focus detector for a remote desktop app.
Locate the most active / important region on the screen (e.g., active terminal, code editor, input box, modal dialog, or error panel) so a mobile phone user can zoom straight into it.
Respond ONLY with strict JSON:
{"x":0.1,"y":0.1,"w":0.6,"h":0.5,"context_label":"Terminal / VS Code","suggested_shortcuts":["Enter","Ctrl+C","Tab","Esc","Cmd+S"]}"#;

    let raw = client
        .complete_vision(
            cfg,
            sys,
            "Identify the primary focus region (normalized 0..1) and 4-6 best keyboard shortcuts for this context.",
            Some(full_jpeg),
        )
        .await?;

    let json_str = extract_json_block(&raw);
    let parsed: MobileFocusSuggestion = serde_json::from_str(json_str).unwrap_or(MobileFocusSuggestion {
        x: 0.15,
        y: 0.15,
        w: 0.7,
        h: 0.65,
        context_label: "Active Workspace".to_string(),
        suggested_shortcuts: vec![
            "Enter".into(),
            "Esc".into(),
            "Tab".into(),
            "Ctrl+C".into(),
            "Cmd+S".into(),
        ],
    });
    Ok(parsed)
}

pub async fn scan_privacy_regions(
    client: &AiClient,
    cfg: &AiConfig,
    full_jpeg: &[u8],
) -> Result<Vec<BlurRegion>> {
    let sys = r#"You are an AI Privacy Guard. Detect any visible passwords, API keys, secret tokens, bank details, or private chat messages on the screen.
Return ONLY a JSON array of normalized boxes (0..1):
[{"x":0.1,"y":0.2,"w":0.3,"h":0.06,"label":"API Key"}]
If nothing sensitive is visible, return []."#.to_string();

    let raw = client
        .complete_vision(
            cfg,
            &sys,
            "Scan this screenshot for sensitive secrets/passwords/private messages and return bounding boxes.",
            Some(full_jpeg),
        )
        .await?;

    let json_str = extract_json_block(&raw);
    let regions: Vec<BlurRegion> = serde_json::from_str(json_str).unwrap_or_default();
    Ok(regions)
}
