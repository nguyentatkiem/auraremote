use super::{extract_json_block, AiClient};
use crate::config::AiConfig;
use crate::platform::{InputAction, MouseButton};
use anyhow::Result;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MacroStep {
    pub action: InputAction,
    /// Semantic intent of this step so AI can adapt if UI shifts
    pub semantic_hint: String,
    pub delay_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartMacro {
    pub id: String,
    pub name: String,
    pub description: String,
    pub created_at: String,
    pub steps: Vec<MacroStep>,
}

#[derive(Default)]
pub struct MacroStore {
    pub macros: Vec<SmartMacro>,
    pub recording_name: Option<String>,
    pub recording_steps: Vec<MacroStep>,
}

impl MacroStore {
    fn store_path() -> PathBuf {
        let base = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join(".auraremote").join("macros.json")
    }

    pub fn load() -> Self {
        let path = Self::store_path();
        if let Ok(raw) = std::fs::read_to_string(path) {
            if let Ok(macros) = serde_json::from_str::<Vec<SmartMacro>>(&raw) {
                return Self {
                    macros,
                    recording_name: None,
                    recording_steps: Vec::new(),
                };
            }
        }
        Self::default()
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::store_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(&self.macros)?)?;
        Ok(())
    }

    pub fn start_recording(&mut self, name: String) {
        self.recording_name = Some(name);
        self.recording_steps.clear();
    }

    pub fn record_action(&mut self, action: InputAction, hint: String) {
        if self.recording_name.is_some() {
            self.recording_steps.push(MacroStep {
                action,
                semantic_hint: hint,
                delay_ms: 250,
            });
        }
    }

    pub fn stop_recording(&mut self, description: String) -> Option<SmartMacro> {
        let name = self.recording_name.take()?;
        let m = SmartMacro {
            id: Uuid::new_v4().to_string(),
            name,
            description,
            created_at: Utc::now().to_rfc3339(),
            steps: std::mem::take(&mut self.recording_steps),
        };
        self.macros.push(m.clone());
        let _ = self.save();
        Some(m)
    }

    pub fn delete(&mut self, id: &str) -> bool {
        let before = self.macros.len();
        self.macros.retain(|m| m.id != id);
        let changed = self.macros.len() != before;
        if changed {
            let _ = self.save();
        }
        changed
    }
}

#[derive(Deserialize)]
struct AdaptedPoint {
    x: f64,
    y: f64,
}

/// AI Adaptive Macro Replay: if a click step has a semantic hint, asks Vision AI to locate
/// the current UI coordinates even if the window/button moved since recording.
pub async fn adapt_macro_step(
    client: &AiClient,
    cfg: &AiConfig,
    step: &MacroStep,
    screen_jpeg: &[u8],
) -> InputAction {
    let is_pointer = matches!(
        step.action,
        InputAction::Click { .. } | InputAction::DoubleClick { .. }
    );
    if !is_pointer || step.semantic_hint.is_empty() {
        return step.action.clone();
    }

    let sys = r#"You are an AI Adaptive Macro locator.
Given a screenshot and the semantic description of a UI element from a recorded macro, return its current normalized coordinates (0.0..1.0) ONLY as JSON: {"x":0.5,"y":0.5}"#;
    let prompt = format!("Locate UI target for step: {}", step.semantic_hint);

    if let Ok(raw) = client
        .complete_vision(cfg, sys, &prompt, Some(screen_jpeg))
        .await
    {
        if let Ok(pt) = serde_json::from_str::<AdaptedPoint>(extract_json_block(&raw)) {
            let x = pt.x.clamp(0.0, 1.0);
            let y = pt.y.clamp(0.0, 1.0);
            return match step.action {
                InputAction::Click { button, .. } => InputAction::Click { x, y, button },
                InputAction::DoubleClick { .. } => InputAction::DoubleClick { x, y },
                _ => InputAction::Click {
                    x,
                    y,
                    button: MouseButton::Left,
                },
            };
        }
    }

    step.action.clone()
}
