pub mod agent;
pub mod digest;
pub mod macros;
pub mod vision;
pub mod watchdog;

use crate::config::{AiConfig, AiProviderKind};
use anyhow::{anyhow, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use reqwest::Client;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Clone)]
pub struct AiClient {
    http: Client,
}

impl AiClient {
    pub fn new() -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(45))
            .build()
            .expect("reqwest client build");
        Self { http }
    }

    /// Unified Vision + Text call across Local (Ollama/LM Studio/MLX) and Cloud (Gemini/OpenAI/Anthropic).
    pub async fn complete_vision(
        &self,
        cfg: &AiConfig,
        system_prompt: &str,
        user_prompt: &str,
        jpeg_bytes: Option<&[u8]>,
    ) -> Result<String> {
        match cfg.provider {
            AiProviderKind::LocalOpenAi | AiProviderKind::OpenAi => {
                self.call_openai_compat(cfg, system_prompt, user_prompt, jpeg_bytes)
                    .await
            }
            AiProviderKind::Gemini => {
                self.call_gemini(cfg, system_prompt, user_prompt, jpeg_bytes)
                    .await
            }
            AiProviderKind::Anthropic => {
                self.call_anthropic(cfg, system_prompt, user_prompt, jpeg_bytes)
                    .await
            }
        }
    }

    async fn call_openai_compat(
        &self,
        cfg: &AiConfig,
        system_prompt: &str,
        user_prompt: &str,
        jpeg_bytes: Option<&[u8]>,
    ) -> Result<String> {
        let base = cfg.base_url.trim_end_matches('/');
        let url = format!("{}/chat/completions", base);

        let user_content = if let Some(bytes) = jpeg_bytes {
            let b64 = B64.encode(bytes);
            json!([
                { "type": "text", "text": user_prompt },
                { "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{}", b64) } }
            ])
        } else {
            json!(user_prompt)
        };

        let body = json!({
            "model": cfg.model,
            "temperature": 0.2,
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_content }
            ]
        });

        let mut req = self.http.post(&url).json(&body);
        if !cfg.api_key.is_empty() {
            req = req.bearer_auth(&cfg.api_key);
        }

        let resp = req.send().await?;
        let status = resp.status();
        let val: Value = resp.json().await?;
        if !status.is_success() {
            return Err(anyhow!("AI API error ({}): {}", status, val));
        }

        val["choices"][0]["message"]["content"]
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| anyhow!("Unexpected OpenAI-compatible response: {}", val))
    }

    async fn call_gemini(
        &self,
        cfg: &AiConfig,
        system_prompt: &str,
        user_prompt: &str,
        jpeg_bytes: Option<&[u8]>,
    ) -> Result<String> {
        if cfg.api_key.is_empty() {
            return Err(anyhow!("Gemini API key is required"));
        }
        let base = if cfg.base_url.is_empty() {
            "https://generativelanguage.googleapis.com/v1beta"
        } else {
            cfg.base_url.trim_end_matches('/')
        };
        let url = format!(
            "{}/models/{}:generateContent?key={}",
            base, cfg.model, cfg.api_key
        );

        let mut parts = vec![json!({ "text": format!("{}\n\n{}", system_prompt, user_prompt) })];
        if let Some(bytes) = jpeg_bytes {
            parts.push(json!({
                "inline_data": {
                    "mime_type": "image/jpeg",
                    "data": B64.encode(bytes)
                }
            }));
        }

        let body = json!({
            "contents": [{ "parts": parts }],
            "generationConfig": { "temperature": 0.2 }
        });

        let resp = self.http.post(&url).json(&body).send().await?;
        let status = resp.status();
        let val: Value = resp.json().await?;
        if !status.is_success() {
            return Err(anyhow!("Gemini API error ({}): {}", status, val));
        }

        val["candidates"][0]["content"]["parts"][0]["text"]
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| anyhow!("Unexpected Gemini response: {}", val))
    }

    async fn call_anthropic(
        &self,
        cfg: &AiConfig,
        system_prompt: &str,
        user_prompt: &str,
        jpeg_bytes: Option<&[u8]>,
    ) -> Result<String> {
        if cfg.api_key.is_empty() {
            return Err(anyhow!("Anthropic API key is required"));
        }
        let base = if cfg.base_url.is_empty() {
            "https://api.anthropic.com/v1"
        } else {
            cfg.base_url.trim_end_matches('/')
        };
        let url = format!("{}/messages", base);

        let mut content = Vec::new();
        if let Some(bytes) = jpeg_bytes {
            content.push(json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": "image/jpeg",
                    "data": B64.encode(bytes)
                }
            }));
        }
        content.push(json!({ "type": "text", "text": user_prompt }));

        let body = json!({
            "model": cfg.model,
            "max_tokens": 1024,
            "system": system_prompt,
            "messages": [{ "role": "user", "content": content }]
        });

        let resp = self
            .http
            .post(&url)
            .header("x-api-key", &cfg.api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        let val: Value = resp.json().await?;
        if !status.is_success() {
            return Err(anyhow!("Anthropic API error ({}): {}", status, val));
        }

        val["content"][0]["text"]
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| anyhow!("Unexpected Anthropic response: {}", val))
    }
}

/// Extracts the first JSON object or array from an LLM response (handles markdown code fences).
pub fn extract_json_block(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(start) = trimmed.find("```json") {
        let rest = &trimmed[start + 7..];
        if let Some(end) = rest.find("```") {
            return rest[..end].trim();
        }
    }
    if let Some(start) = trimmed.find("```") {
        let rest = &trimmed[start + 3..];
        if let Some(end) = rest.find("```") {
            return rest[..end].trim();
        }
    }
    if let (Some(s), Some(e)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if e >= s {
            return &trimmed[s..=e];
        }
    }
    if let (Some(s), Some(e)) = (trimmed.find('['), trimmed.rfind(']')) {
        if e >= s {
            return &trimmed[s..=e];
        }
    }
    trimmed
}
