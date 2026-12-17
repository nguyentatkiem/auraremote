use crate::stream::privacy::redact_sensitive_text;
use chrono::Utc;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct DigestEntry {
    pub timestamp: String,
    pub category: String,
    pub detail: String,
}

#[derive(Default)]
pub struct SessionDigest {
    pub started_at: String,
    pub entries: Vec<DigestEntry>,
}

impl SessionDigest {
    pub fn new() -> Self {
        Self {
            started_at: Utc::now().to_rfc3339(),
            entries: Vec::new(),
        }
    }

    pub fn log(&mut self, category: &str, detail: impl AsRef<str>) {
        let safe = redact_sensitive_text(detail.as_ref());
        self.entries.push(DigestEntry {
            timestamp: Utc::now().format("%H:%M:%S").to_string(),
            category: category.to_string(),
            detail: safe,
        });
        if self.entries.len() > 500 {
            self.entries.remove(0);
        }
    }

    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "# AuraRemote Session Digest\n\n- **Started:** {}\n- **Events:** {}\n\n---\n\n",
            self.started_at,
            self.entries.len()
        );
        for e in &self.entries {
            out.push_str(&format!(
                "- `{}` **[{}]** {}\n",
                e.timestamp, e.category, e.detail
            ));
        }
        out
    }
}
