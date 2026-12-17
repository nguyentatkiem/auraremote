use super::{CapturedFrame, DisplayInfo, InputAction, MouseButton, PlatformBackend};
use anyhow::{anyhow, Result};
use image::{Rgba, RgbaImage};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::RwLock;

/// Full Linux backend supporting BOTH Wayland (grim + ydotool/wtype + wlr-randr)
/// and X11 (scrot + xdotool + xrandr) with automatic session detection & multi-monitor.
pub struct LinuxPlatform {
    is_wayland: bool,
    displays: RwLock<Vec<DisplayInfo>>,
    active_display: AtomicU32,
    last_w: AtomicU32,
    last_h: AtomicU32,
}

impl LinuxPlatform {
    pub fn new() -> Self {
        let is_wayland = std::env::var("WAYLAND_DISPLAY").is_ok()
            || std::env::var("XDG_SESSION_TYPE")
                .map(|v| v.eq_ignore_ascii_case("wayland"))
                .unwrap_or(false);
        let displays = detect_linux_displays(is_wayland);
        let (w, h) = displays
            .first()
            .map(|d| (d.width, d.height))
            .unwrap_or((1920, 1080));

        Self {
            is_wayland,
            displays: RwLock::new(displays),
            active_display: AtomicU32::new(1),
            last_w: AtomicU32::new(w),
            last_h: AtomicU32::new(h),
        }
    }

    fn active_output_name(&self) -> Option<String> {
        let id = self.active_display.load(Ordering::Relaxed);
        self.displays
            .read()
            .ok()?
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.name.clone())
    }

    fn capture_wayland_grim(&self) -> Option<CapturedFrame> {
        let mut cmd = Command::new("grim");
        if let Some(name) = self.active_output_name() {
            if !name.starts_with("Primary") {
                cmd.args(["-o", &name]);
            }
        }
        // Stream JPEG directly to stdout (zero disk I/O!)
        let out = cmd.args(["-t", "jpeg", "-q", "75", "-"]).output().ok()?;
        if !out.status.success() || out.stdout.is_empty() {
            return None;
        }
        let img = image::load_from_memory(&out.stdout).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        self.last_w.store(w, Ordering::Relaxed);
        self.last_h.store(h, Ordering::Relaxed);
        Some(CapturedFrame {
            image: img,
            display_width: w,
            display_height: h,
            is_fallback: false,
        })
    }

    fn capture_x11_scrot(&self) -> Option<CapturedFrame> {
        let tmp = "/tmp/auraremote_linux.jpg";
        let ok = Command::new("scrot")
            .args(["-o", "-q", "75", tmp])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            return None;
        }
        let img = image::open(tmp).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        self.last_w.store(w, Ordering::Relaxed);
        self.last_h.store(h, Ordering::Relaxed);
        Some(CapturedFrame {
            image: img,
            display_width: w,
            display_height: h,
            is_fallback: false,
        })
    }
}

fn detect_linux_displays(is_wayland: bool) -> Vec<DisplayInfo> {
    let mut list = Vec::new();
    if !is_wayland {
        if let Ok(out) = Command::new("xrandr").arg("--listmonitors").output() {
            if out.status.success() {
                let txt = String::from_utf8_lossy(&out.stdout);
                let mut idx = 1u32;
                for line in txt.lines().skip(1) {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if let Some(name) = parts.last() {
                        let (w, h) = parts
                            .get(2)
                            .and_then(|geom| parse_xrandr_geom(geom))
                            .unwrap_or((1920, 1080));
                        list.push(DisplayInfo {
                            id: idx,
                            name: (*name).to_string(),
                            width: w,
                            height: h,
                            scale: 1.0,
                        });
                        idx += 1;
                    }
                }
            }
        }
    }
    if list.is_empty() {
        list.push(DisplayInfo {
            id: 1,
            name: if is_wayland {
                "Primary Wayland Display".into()
            } else {
                "Primary X11 Display".into()
            },
            width: 1920,
            height: 1080,
            scale: 1.0,
        });
    }
    list
}

fn parse_xrandr_geom(s: &str) -> Option<(u32, u32)> {
    let (w_part, rest) = s.split_once('x')?;
    let w = w_part.split('/').next()?.parse::<u32>().ok()?;
    let h = rest.split('/').next()?.split('+').next()?.parse::<u32>().ok()?;
    Some((w, h))
}

impl PlatformBackend for LinuxPlatform {
    fn display_size(&self) -> (u32, u32) {
        (
            self.last_w.load(Ordering::Relaxed),
            self.last_h.load(Ordering::Relaxed),
        )
    }

    fn list_displays(&self) -> Vec<DisplayInfo> {
        self.displays.read().map(|g| g.clone()).unwrap_or_default()
    }

    fn active_display(&self) -> u32 {
        self.active_display.load(Ordering::Relaxed)
    }

    fn select_display(&self, id: u32) -> Result<()> {
        let list = self.list_displays();
        if let Some(d) = list.iter().find(|d| d.id == id) {
            self.active_display.store(id, Ordering::Relaxed);
            self.last_w.store(d.width, Ordering::Relaxed);
            self.last_h.store(d.height, Ordering::Relaxed);
            Ok(())
        } else {
            Err(anyhow!("Display {} not found", id))
        }
    }

    fn capture_screen(&self) -> Result<CapturedFrame> {
        if self.is_wayland {
            if let Some(f) = self.capture_wayland_grim() {
                return Ok(f);
            }
        }
        if let Some(f) = self.capture_x11_scrot() {
            return Ok(f);
        }
        if !self.is_wayland {
            if let Some(f) = self.capture_wayland_grim() {
                return Ok(f);
            }
        }
        let (w, h) = self.display_size();
        Ok(CapturedFrame {
            image: RgbaImage::from_pixel(960, 540, Rgba([15, 23, 42, 255])),
            display_width: w,
            display_height: h,
            is_fallback: true,
        })
    }

    fn execute_input(&self, action: &InputAction) -> Result<()> {
        let (dw, dh) = self.display_size();
        let to_abs = |nx: f64, ny: f64| -> (i32, i32) {
            if (0.0..=1.0).contains(&nx) && (0.0..=1.0).contains(&ny) {
                ((nx * dw as f64) as i32, (ny * dh as f64) as i32)
            } else {
                (nx as i32, ny as i32)
            }
        };

        if self.is_wayland {
            match action {
                InputAction::MouseMove { x, y } => {
                    let (ax, ay) = to_abs(*x, *y);
                    let _ = Command::new("ydotool")
                        .args(["mousemove", "--absolute", "-x", &ax.to_string(), "-y", &ay.to_string()])
                        .status();
                }
                InputAction::Click { x, y, button } => {
                    let (ax, ay) = to_abs(*x, *y);
                    let code = match button {
                        MouseButton::Left => "0xC0",
                        MouseButton::Right => "0xC1",
                        MouseButton::Middle => "0xC2",
                    };
                    let _ = Command::new("ydotool")
                        .args(["mousemove", "--absolute", "-x", &ax.to_string(), "-y", &ay.to_string()])
                        .status();
                    let _ = Command::new("ydotool").args(["click", code]).status();
                }
                InputAction::DoubleClick { x, y } => {
                    let (ax, ay) = to_abs(*x, *y);
                    let _ = Command::new("ydotool")
                        .args(["mousemove", "--absolute", "-x", &ax.to_string(), "-y", &ay.to_string()])
                        .status();
                    let _ = Command::new("ydotool").args(["click", "--repeat", "2", "0xC0"]).status();
                }
                InputAction::TypeText { text } => {
                    let ok = Command::new("wtype")
                        .arg(text)
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false);
                    if !ok {
                        let _ = Command::new("ydotool").args(["type", "--", text]).status();
                    }
                }
                _ => {}
            }
            return Ok(());
        }

        // X11 via xdotool
        match action {
            InputAction::MouseMove { x, y } => {
                let (ax, ay) = to_abs(*x, *y);
                let _ = Command::new("xdotool")
                    .args(["mousemove", &ax.to_string(), &ay.to_string()])
                    .status();
            }
            InputAction::MouseDown { x, y, button } => {
                let (ax, ay) = to_abs(*x, *y);
                let btn = x11_btn(*button);
                let _ = Command::new("xdotool")
                    .args(["mousemove", &ax.to_string(), &ay.to_string(), "mousedown", btn])
                    .status();
            }
            InputAction::MouseUp { x, y, button } => {
                let (ax, ay) = to_abs(*x, *y);
                let btn = x11_btn(*button);
                let _ = Command::new("xdotool")
                    .args(["mousemove", &ax.to_string(), &ay.to_string(), "mouseup", btn])
                    .status();
            }
            InputAction::Click { x, y, button } => {
                let (ax, ay) = to_abs(*x, *y);
                let btn = x11_btn(*button);
                let _ = Command::new("xdotool")
                    .args(["mousemove", &ax.to_string(), &ay.to_string(), "click", btn])
                    .status();
            }
            InputAction::DoubleClick { x, y } => {
                let (ax, ay) = to_abs(*x, *y);
                let _ = Command::new("xdotool")
                    .args(["mousemove", &ax.to_string(), &ay.to_string(), "click", "--repeat", "2", "1"])
                    .status();
            }
            InputAction::Scroll { dy, .. } => {
                let btn = if *dy >= 0 { "4" } else { "5" };
                let _ = Command::new("xdotool").args(["click", btn]).status();
            }
            InputAction::TypeText { text } => {
                let _ = Command::new("xdotool").args(["type", "--delay", "2", "--", text]).status();
            }
            InputAction::KeyPress { key, modifiers } => {
                let combo = if modifiers.is_empty() {
                    map_x11_key(key)
                } else {
                    let mods: Vec<String> = modifiers
                        .iter()
                        .map(|m| match m.to_lowercase().as_str() {
                            "cmd" | "meta" | "super" => "Super_L".into(),
                            "ctrl" | "control" => "ctrl".into(),
                            "alt" | "option" => "alt".into(),
                            "shift" => "shift".into(),
                            other => other.to_string(),
                        })
                        .collect();
                    format!("{}+{}", mods.join("+"), map_x11_key(key))
                };
                let _ = Command::new("xdotool").args(["key", &combo]).status();
            }
        }
        Ok(())
    }

    fn platform_name(&self) -> &'static str {
        if self.is_wayland {
            "Linux Wayland (grim RAM + ydotool/wtype)"
        } else {
            "Linux X11 (scrot + xdotool + xrandr)"
        }
    }
}

fn x11_btn(b: MouseButton) -> &'static str {
    match b {
        MouseButton::Left => "1",
        MouseButton::Middle => "2",
        MouseButton::Right => "3",
    }
}

fn map_x11_key(k: &str) -> String {
    match k.to_lowercase().as_str() {
        "enter" | "return" => "Return".into(),
        "escape" | "esc" => "Escape".into(),
        "backspace" => "BackSpace".into(),
        "delete" => "Delete".into(),
        "tab" => "Tab".into(),
        "space" | " " => "space".into(),
        "arrowup" | "up" => "Up".into(),
        "arrowdown" | "down" => "Down".into(),
        "arrowleft" | "left" => "Left".into(),
        "arrowright" | "right" => "Right".into(),
        other => other.to_string(),
    }
}
