use super::{extract_json_block, AiClient};
use crate::config::AiConfig;
use anyhow::Result;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchRule {
    pub id: String,
    pub condition: String,
    pub active: bool,
    pub triggered_count: u32,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchEvalResult {
    pub triggered: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WatchAlert {
    pub rule_id: String,
    pub condition: String,
    pub summary: String,
    pub timestamp: String,
    pub snapshot_b64: String,
}

impl WatchRule {
    pub fn new(condition: String) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            condition,
            active: true,
            triggered_count: 0,
            created_at: Utc::now().to_rfc3339(),
        }
    }
}

pub async fn evaluate_watch_rule(
    client: &AiClient,
    cfg: &AiConfig,
    rule: &WatchRule,
    screen_jpeg: &[u8],
) -> Result<WatchEvalResult> {
    let sys = r#"You are an AI Remote Desktop Watchdog.
Check if the user's watch condition is currently satisfied on this screenshot.
Respond ONLY with strict JSON:
{"triggered": true/false, "summary": "Short Vietnamese explanation of what happened on screen"}"#;

    let prompt = format!("Watch Condition: {}", rule.condition);
    let raw = client
        .complete_vision(cfg, sys, &prompt, Some(screen_jpeg))
        .await?;
    let json_str = extract_json_block(&raw);
    let parsed: WatchEvalResult = serde_json::from_str(json_str).unwrap_or(WatchEvalResult {
        triggered: false,
        summary: String::new(),
    });
    Ok(parsed)
}
