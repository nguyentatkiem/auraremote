use super::{extract_json_block, AiClient};
use crate::config::AiConfig;
use crate::platform::{InputAction, MouseButton};
use crate::system::is_dangerous_shell_cmd;
use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedStep {
    pub thought: String,
    /// "click", "double_click", "right_click", "type_text", "key_press", "scroll", "shell_cmd", "done"
    pub action: String,
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub cmd: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub modifiers: Vec<String>,
    #[serde(default)]
    pub dx: i32,
    #[serde(default)]
    pub dy: i32,
    #[serde(default)]
    pub requires_approval: bool,
    #[serde(default)]
    pub summary: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SafetyAssessment {
    pub is_sensitive: bool,
    pub reason: String,
}

/// Human-in-the-loop Safety Guard: detects potentially destructive or irreversible actions.
pub fn assess_step_safety(step: &PlannedStep) -> SafetyAssessment {
    if step.requires_approval {
        return SafetyAssessment {
            is_sensitive: true,
            reason: format!("AI flagged action as sensitive: {}", step.thought),
        };
    }

    if !step.cmd.is_empty() {
        if let Some(reason) = is_dangerous_shell_cmd(&step.cmd) {
            return SafetyAssessment {
                is_sensitive: true,
                reason: reason.to_string(),
            };
        }
    }

    let combined = format!(
        "{} {} {} {} {}",
        step.thought, step.text, step.cmd, step.key, step.summary
    )
    .to_lowercase();

    let risky_keywords = [
        ("rm -rf", "Destructive file deletion command (rm -rf)"),
        ("sudo ", "Elevated privilege command (sudo)"),
        ("delete", "Delete / remove operation"),
        ("xóa", "Thao tác xóa dữ liệu"),
        ("format", "Disk/data format operation"),
        ("drop table", "Database table deletion"),
        ("shutdown", "System shutdown/restart"),
        ("reboot", "System reboot"),
        ("pay", "Payment / financial action"),
        ("checkout", "Purchase / checkout confirmation"),
        ("thanh toán", "Thao tác thanh toán"),
        ("send email", "Sending external email"),
        ("gửi email", "Gửi email ra bên ngoài"),
        ("chmod 777", "Unsafe permission change"),
        ("kill -9", "Force-killing process"),
    ];

    for (kw, reason) in risky_keywords {
        if combined.contains(kw) {
            return SafetyAssessment {
                is_sensitive: true,
                reason: reason.to_string(),
            };
        }
    }

    SafetyAssessment {
        is_sensitive: false,
        reason: String::new(),
    }
}

pub fn step_to_input_action(step: &PlannedStep) -> Option<InputAction> {
    match step.action.as_str() {
        "click" => Some(InputAction::Click {
            x: step.x,
            y: step.y,
            button: MouseButton::Left,
        }),
        "right_click" => Some(InputAction::Click {
            x: step.x,
            y: step.y,
            button: MouseButton::Right,
        }),
        "double_click" => Some(InputAction::DoubleClick {
            x: step.x,
            y: step.y,
        }),
        "type_text" => Some(InputAction::TypeText {
            text: step.text.clone(),
        }),
        "key_press" => Some(InputAction::KeyPress {
            key: step.key.clone(),
            modifiers: step.modifiers.clone(),
        }),
        "scroll" => Some(InputAction::Scroll {
            dx: step.dx,
            dy: step.dy,
        }),
        _ => None,
    }
}

pub async fn plan_next_step(
    client: &AiClient,
    cfg: &AiConfig,
    goal: &str,
    history: &[String],
    ax_tree: &str,
    screen_jpeg: &[u8],
) -> Result<PlannedStep> {
    let sys = r#"You are AuraRemote Hybrid Computer Use Agent (GUI + OS Shell) controlling a desktop.
You can EITHER perform a GUI action (coordinates x,y normalized 0.0..1.0) OR run a fast OS command ("action":"shell_cmd","cmd":"...") when CLI is faster and more reliable (e.g. git, build, opening apps, checking system info).
Respond ONLY with strict JSON:
{
  "thought": "brief reasoning",
  "action": "click | double_click | right_click | type_text | key_press | scroll | shell_cmd | done",
  "x": 0.5,
  "y": 0.5,
  "text": "",
  "cmd": "",
  "key": "",
  "modifiers": [],
  "dx": 0,
  "dy": 0,
  "requires_approval": false,
  "summary": "final Vietnamese summary when action is done"
}
Set requires_approval=true for ANY destructive, privileged (sudo/delete/kill), financial, or external messaging action."#;

    let hist_text = if history.is_empty() {
        "None yet.".to_string()
    } else {
        history.join("\n")
    };

    let prompt = format!(
        "User Goal: {}\n\nActive Accessibility Tree (OS UI Elements):\n{}\n\nPrevious Steps:\n{}\n\nInspect the screenshot & UI tree and return the single next JSON action.",
        goal, ax_tree, hist_text
    );

    let raw = client
        .complete_vision(cfg, sys, &prompt, Some(screen_jpeg))
        .await?;
    let json_str = extract_json_block(&raw);
    let step: PlannedStep = serde_json::from_str(json_str)?;
    Ok(step)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_safety_guard_catches_sudo_and_rm() {
        let step = PlannedStep {
            thought: "Run cleanup".into(),
            action: "type_text".into(),
            x: 0.0,
            y: 0.0,
            text: "sudo rm -rf /tmp/old".into(),
            cmd: "".into(),
            key: "".into(),
            modifiers: vec![],
            dx: 0,
            dy: 0,
            requires_approval: false,
            summary: "".into(),
        };
        let check = assess_step_safety(&step);
        assert!(check.is_sensitive);
    }

    #[test]
    fn test_safety_guard_allows_safe_click() {
        let step = PlannedStep {
            thought: "Click Play button in editor".into(),
            action: "click".into(),
            x: 0.4,
            y: 0.2,
            text: "".into(),
            cmd: "".into(),
            key: "".into(),
            modifiers: vec![],
            dx: 0,
            dy: 0,
            requires_approval: false,
            summary: "".into(),
        };
        let check = assess_step_safety(&step);
        assert!(!check.is_sensitive);
    }
}
