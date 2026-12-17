use image::{Rgba, RgbaImage};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Normalized rectangle (0.0..=1.0) representing a sensitive region to blur.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlurRegion {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub label: String,
}

/// Fast pixelation + soft blur on sensitive regions before frame leaves host.
pub fn apply_privacy_blur(img: &mut RgbaImage, regions: &[BlurRegion]) {
    let (img_w, img_h) = img.dimensions();
    if img_w == 0 || img_h == 0 {
        return;
    }

    for r in regions {
        let x0 = ((r.x.clamp(0.0, 1.0)) * img_w as f32) as u32;
        let y0 = ((r.y.clamp(0.0, 1.0)) * img_h as f32) as u32;
        let x1 = (((r.x + r.w).clamp(0.0, 1.0)) * img_w as f32) as u32;
        let y1 = (((r.y + r.h).clamp(0.0, 1.0)) * img_h as f32) as u32;

        if x1 <= x0 || y1 <= y0 {
            continue;
        }

        let block = 12u32;
        let mut by = y0;
        while by < y1 {
            let mut bx = x0;
            while bx < x1 {
                let end_x = (bx + block).min(x1);
                let end_y = (by + block).min(y1);
                let mut sum_r = 0u64;
                let mut sum_g = 0u64;
                let mut sum_b = 0u64;
                let mut count = 0u64;

                for y in by..end_y {
                    for x in bx..end_x {
                        let p = img.get_pixel(x, y);
                        sum_r += p[0] as u64;
                        sum_g += p[1] as u64;
                        sum_b += p[2] as u64;
                        count += 1;
                    }
                }

                if count > 0 {
                    let avg = Rgba([
                        (sum_r / count) as u8,
                        (sum_g / count) as u8,
                        (sum_b / count) as u8,
                        255,
                    ]);
                    for y in by..end_y {
                        for x in bx..end_x {
                            img.put_pixel(x, y, avg);
                        }
                    }
                }
                bx += block;
            }
            by += block;
        }
    }
}

/// Scrubs secrets (API keys, Bearer tokens, passwords, JWTs) from text before logging or cloud AI calls.
pub fn redact_sensitive_text(input: &str) -> String {
    static PATTERNS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    let patterns = PATTERNS.get_or_init(|| {
        vec![
            (Regex::new(r"sk-[A-Za-z0-9_\-]{16,}").unwrap(), "[REDACTED_OPENAI_KEY]"),
            (Regex::new(r"AIza[0-9A-Za-z\-_]{20,}").unwrap(), "[REDACTED_GEMINI_KEY]"),
            (Regex::new(r"ghp_[A-Za-z0-9]{20,}").unwrap(), "[REDACTED_GITHUB_TOKEN]"),
            (Regex::new(r"AKIA[0-9A-Z]{16}").unwrap(), "[REDACTED_AWS_KEY]"),
            (Regex::new(r"(?i)(bearer\s+)[A-Za-z0-9\-._~+/]+=*").unwrap(), "${1}[REDACTED_TOKEN]"),
            (Regex::new(r"(?i)(password|passwd|secret|api_key|token)\s*[:=]\s*\S+").unwrap(), "${1}=[REDACTED]"),
            (Regex::new(r"eyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}").unwrap(), "[REDACTED_JWT]"),
        ]
    });

    let mut out = input.to_string();
    for (re, replacement) in patterns {
        out = re.replace_all(&out, *replacement).into_owned();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_redact_sensitive_text() {
        let raw = "export OPENAI_API_KEY=sk-proj1234567890abcdef123456 and password=mysecretpass";
        let scrubbed = redact_sensitive_text(raw);
        assert!(!scrubbed.contains("sk-proj1234567890abcdef123456"));
        assert!(!scrubbed.contains("mysecretpass"));
        assert!(scrubbed.contains("[REDACTED"));
    }

    #[test]
    fn test_apply_privacy_blur() {
        let mut img = RgbaImage::from_pixel(100, 100, Rgba([200, 100, 50, 255]));
        img.put_pixel(10, 10, Rgba([0, 0, 0, 255]));
        apply_privacy_blur(
            &mut img,
            &[BlurRegion {
                x: 0.0,
                y: 0.0,
                w: 0.5,
                h: 0.5,
                label: "secret".into(),
            }],
        );
        // Pixel (10,10) should now be averaged with its neighbors instead of pure black
        assert!(img.get_pixel(10, 10)[0] > 150);
    }
}
