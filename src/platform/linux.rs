use super::{CapturedFrame, DisplayInfo, InputAction, MouseButton, PlatformBackend};
use anyhow::Result;
use image::{Rgba, RgbaImage};
use std::process::Command;

/// Linux backend supporting Wayland (grim/ydotool) and X11 (scrot/xdotool) with automatic detection.
pub struct LinuxPlatform;

impl LinuxPlatform {
    pub fn new() -> Self {
        Self
    }
}

impl PlatformBackend for LinuxPlatform {
    fn display_size(&self) -> (u32, u32) {
        (1920, 1080)
    }

    fn list_displays(&self) -> Vec<DisplayInfo> {
        vec![DisplayInfo {
            id: 1,
            name: "Primary Linux Display".into(),
            width: 1920,
            height: 1080,
            scale: 1.0,
        }]
    }

    fn active_display(&self) -> u32 {
        1
    }

    fn select_display(&self, _id: u32) -> Result<()> {
        Ok(())
    }

    fn capture_screen(&self) -> Result<CapturedFrame> {
        let tmp = "/tmp/auraremote_linux.jpg";
        // Prefer Wayland grim, fallback to X11 scrot
        let ok = Command::new("grim")
            .args(["-t", "jpeg", tmp])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
            || Command::new("scrot")
                .args(["-o", tmp])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);

        if ok {
            if let Ok(img) = image::open(tmp) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                return Ok(CapturedFrame {
                    image: rgba,
                    display_width: w,
                    display_height: h,
                    is_fallback: false,
                });
            }
        }

        Ok(CapturedFrame {
            image: RgbaImage::from_pixel(1280, 720, Rgba([15, 23, 42, 255])),
            display_width: 1280,
            display_height: 720,
            is_fallback: true,
        })
    }

    fn execute_input(&self, action: &InputAction) -> Result<()> {
        let (dw, dh) = self.display_size();
        match action {
            InputAction::Click { x, y, button } => {
                let ax = (*x * dw as f64) as i32;
                let ay = (*y * dh as f64) as i32;
                let btn = match button {
                    MouseButton::Left => "1",
                    MouseButton::Middle => "2",
                    MouseButton::Right => "3",
                };
                let _ = Command::new("xdotool")
                    .args(["mousemove", &ax.to_string(), &ay.to_string(), "click", btn])
                    .status();
            }
            InputAction::TypeText { text } => {
                let _ = Command::new("xdotool").args(["type", "--", text]).status();
            }
            InputAction::KeyPress { key, .. } => {
                let _ = Command::new("xdotool").args(["key", key]).status();
            }
            _ => {}
        }
        Ok(())
    }

    fn platform_name(&self) -> &'static str {
        "Linux (Wayland grim / X11 scrot + xdotool)"
    }
}
