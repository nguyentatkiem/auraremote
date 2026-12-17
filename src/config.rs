use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    /// Local OpenAI-compatible server: Ollama, LM Studio, Apple MLX
    LocalOpenAi,
    /// Google Gemini API
    Gemini,
    /// OpenAI API (GPT-4o / etc.)
    OpenAi,
    /// Anthropic Claude API
    Anthropic,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiConfig {
    pub provider: AiProviderKind,
    /// Base URL (e.g. http://localhost:11434/v1 for Ollama, http://localhost:1234/v1 for LM Studio)
    pub base_url: String,
    /// Model name (e.g. llava, qwen2.5-vl, gemini-2.5-flash, gpt-4o-mini, claude-3-5-sonnet-latest)
    pub model: String,
    /// API key (optional for LocalOpenAi, required for Cloud providers)
    #[serde(default)]
    pub api_key: String,
    /// Enable Human-in-the-loop safety guard for dangerous actions
    #[serde(default = "default_true")]
    pub safety_guard: bool,
    /// Max autonomous steps per Computer Use task
    #[serde(default = "default_max_steps")]
    pub max_agent_steps: usize,
}

fn default_true() -> bool {
    true
}

fn default_max_steps() -> usize {
    12
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: AiProviderKind::LocalOpenAi,
            base_url: "http://localhost:11434/v1".to_string(),
            model: "qwen2.5vl".to_string(),
            api_key: String::new(),
            safety_guard: true,
            max_agent_steps: 12,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamConfig {
    pub fps: u32,
    pub base_quality: u8,
    pub roi_text_quality: u8,
    pub smart_roi_enabled: bool,
    pub privacy_blur_enabled: bool,
    pub scale_width: u32,
}

impl Default for StreamConfig {
    fn default() -> Self {
        Self {
            fps: 30,
            base_quality: 65,
            roi_text_quality: 88,
            smart_roi_enabled: true,
            privacy_blur_enabled: true,
            scale_width: 1280,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub bind_addr: String,
    pub port: u16,
    pub pairing_token: String,
    pub ai: AiConfig,
    pub stream: StreamConfig,
}

impl AppConfig {
    pub fn default_with_token(port: u16, token: String) -> Self {
        Self {
            bind_addr: "0.0.0.0".to_string(),
            port,
            pairing_token: token,
            ai: AiConfig::default(),
            stream: StreamConfig::default(),
        }
    }

    pub fn config_path() -> PathBuf {
        let base = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join(".auraremote").join("config.json")
    }

    pub fn load_or_create(port: u16, token: String) -> Self {
        let path = Self::config_path();
        if let Ok(data) = std::fs::read_to_string(&path) {
            if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&data) {
                cfg.port = port;
                if !token.is_empty() {
                    cfg.pairing_token = token;
                }
                return cfg;
            }
        }
        Self::default_with_token(port, token)
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }
}
