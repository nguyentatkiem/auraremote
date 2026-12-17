use super::{CapturedFrame, DisplayInfo, InputAction, MouseButton, PlatformBackend};
use anyhow::{anyhow, Result};
use image::{Rgba, RgbaImage};
use std::ffi::c_void;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::RwLock;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventCreateMouseEvent(
        source: *mut c_void,
        mouse_type: u32,
        mouse_cursor_position: CGPoint,
        mouse_button: u32,
    ) -> *mut c_void;
    fn CGEventCreateKeyboardEvent(
        source: *mut c_void,
        virtual_key: u16,
        key_down: bool,
    ) -> *mut c_void;
    fn CGEventKeyboardSetUnicodeString(
        event: *mut c_void,
        string_length: usize,
        unicode_string: *const u16,
    );
    fn CGEventCreateScrollWheelEvent(
        source: *mut c_void,
        units: u32,
        wheel_count: u32,
        wheel1: i32,
        wheel2: i32,
    ) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
    fn CGEventPost(tap: u32, event: *mut c_void);
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: *mut c_void);
}

const K_CG_HID_EVENT_TAP: u32 = 0;
const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
const K_CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
const K_CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
const K_CG_EVENT_RIGHT_MOUSE_UP: u32 = 4;
const K_CG_EVENT_MOUSE_MOVED: u32 = 5;
const K_CG_EVENT_OTHER_MOUSE_DOWN: u32 = 25;
const K_CG_EVENT_OTHER_MOUSE_UP: u32 = 26;
const K_CG_MOUSE_EVENT_CLICK_STATE: u32 = 1;
const K_CG_SCROLL_EVENT_UNIT_PIXEL: u32 = 0;

const K_CG_EVENT_FLAG_MASK_SHIFT: u64 = 0x0002_0000;
const K_CG_EVENT_FLAG_MASK_CONTROL: u64 = 0x0004_0000;
const K_CG_EVENT_FLAG_MASK_ALTERNATE: u64 = 0x0008_0000;
const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;

pub struct MacOsPlatform {
    displays: RwLock<Vec<DisplayInfo>>,
    active_display: AtomicU32,
    last_w: AtomicU32,
    last_h: AtomicU32,
}

impl MacOsPlatform {
    pub fn new() -> Self {
        let displays = detect_macos_displays();
        let (init_w, init_h) = displays
            .first()
            .map(|d| (d.width, d.height))
            .unwrap_or((1440, 900));

        Self {
            displays: RwLock::new(displays),
            active_display: AtomicU32::new(1),
            last_w: AtomicU32::new(init_w),
            last_h: AtomicU32::new(init_h),
        }
    }

    fn capture_screencapture_cli(&self) -> Option<CapturedFrame> {
        let disp = self.active_display.load(Ordering::Relaxed).max(1);
        let tmp_path = format!("/tmp/auraremote_cap_{}.jpg", disp);
        let status = Command::new("/usr/sbin/screencapture")
            .args(["-x", "-C", "-D", &disp.to_string(), "-t", "jpg", &tmp_path])
            .status()
            .ok()?;
        if !status.success() {
            return None;
        }
        let img = image::open(&tmp_path).ok()?.to_rgba8();
        let (w, h) = img.dimensions();

        // Use detected Retina backing scale for accurate CGEvent logical coordinates
        let scale = self
            .displays
            .read()
            .ok()
            .and_then(|list| list.iter().find(|d| d.id == disp).map(|d| d.scale))
            .unwrap_or_else(|| if w >= 2560 { 2.0 } else { 1.0 });

        let logical_w = ((w as f32) / scale).round().max(1.0) as u32;
        let logical_h = ((h as f32) / scale).round().max(1.0) as u32;
        self.last_w.store(logical_w, Ordering::Relaxed);
        self.last_h.store(logical_h, Ordering::Relaxed);

        Some(CapturedFrame {
            image: img,
            display_width: logical_w,
            display_height: logical_h,
            is_fallback: false,
        })
    }

    fn fallback_frame(&self) -> CapturedFrame {
        let (dw, dh) = self.display_size();
        let w = 960u32;
        let h = 540u32;
        let mut img = RgbaImage::from_pixel(w, h, Rgba([15, 23, 42, 255]));
        for y in 40..(h - 40) {
            for x in 60..(w - 60) {
                let is_border = y < 43 || y > h - 43 || x < 63 || x > w - 63;
                if is_border {
                    img.put_pixel(x, y, Rgba([56, 189, 248, 255]));
                } else {
                    let shade = 26 + ((y - 40) * 18 / (h - 80)) as u8;
                    img.put_pixel(x, y, Rgba([shade, shade + 8, shade + 24, 255]));
                }
            }
        }
        CapturedFrame {
            image: img,
            display_width: dw,
            display_height: dh,
            is_fallback: true,
        }
    }

    fn post_mouse(&self, event_type: u32, x: f64, y: f64, button: u32, click_count: i64) {
        unsafe {
            let pt = CGPoint { x, y };
            let ev = CGEventCreateMouseEvent(std::ptr::null_mut(), event_type, pt, button);
            if !ev.is_null() {
                if click_count > 1 {
                    CGEventSetIntegerValueField(ev, K_CG_MOUSE_EVENT_CLICK_STATE, click_count);
                }
                CGEventPost(K_CG_HID_EVENT_TAP, ev);
                CFRelease(ev);
            }
        }
    }

    fn post_unicode_text(&self, text: &str) {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        for ch in utf16 {
            unsafe {
                let down = CGEventCreateKeyboardEvent(std::ptr::null_mut(), 0, true);
                if !down.is_null() {
                    CGEventKeyboardSetUnicodeString(down, 1, &ch);
                    CGEventPost(K_CG_HID_EVENT_TAP, down);
                    CFRelease(down);
                }
                let up = CGEventCreateKeyboardEvent(std::ptr::null_mut(), 0, false);
                if !up.is_null() {
                    CGEventKeyboardSetUnicodeString(up, 1, &ch);
                    CGEventPost(K_CG_HID_EVENT_TAP, up);
                    CFRelease(up);
                }
            }
        }
    }
}

fn detect_macos_displays() -> Vec<DisplayInfo> {
    let mut found = Vec::new();
    if let Ok(out) = Command::new("/usr/sbin/system_profiler")
        .args(["SPDisplaysDataType", "-json"])
        .output()
    {
        if out.status.success() {
            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                if let Some(gpus) = val["SPDisplaysDataType"].as_array() {
                    let mut idx = 1u32;
                    for gpu in gpus {
                        if let Some(ndrv) = gpu["spdisplays_ndrvs"].as_array() {
                            for d in ndrv {
                                let name = d["_name"]
                                    .as_str()
                                    .unwrap_or("Display")
                                    .to_string();
                                let res_str = d["_spdisplays_resolution"]
                                    .as_str()
                                    .or_else(|| d["spdisplays_resolution"].as_str())
                                    .unwrap_or("1440 x 900");
                                let is_retina = res_str.to_lowercase().contains("retina")
                                    || d["spdisplays_retina"].as_str() == Some("spdisplays_yes");
                                let (w, h) = parse_resolution(res_str).unwrap_or((1440, 900));
                                let scale = if is_retina { 2.0 } else { 1.0 };
                                let logical_w = if is_retina && w >= 2560 { w / 2 } else { w };
                                let logical_h = if is_retina && w >= 2560 { h / 2 } else { h };
                                found.push(DisplayInfo {
                                    id: idx,
                                    name,
                                    width: logical_w,
                                    height: logical_h,
                                    scale,
                                });
                                idx += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    if found.is_empty() {
        found.push(DisplayInfo {
            id: 1,
            name: "Main Display".to_string(),
            width: 1440,
            height: 900,
            scale: 2.0,
        });
    }
    found
}

fn parse_resolution(s: &str) -> Option<(u32, u32)> {
    let nums: Vec<u32> = s
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .filter_map(|p| p.parse::<u32>().ok())
        .collect();
    if nums.len() >= 2 {
        Some((nums[0], nums[1]))
    } else {
        None
    }
}

impl PlatformBackend for MacOsPlatform {
    fn display_size(&self) -> (u32, u32) {
        (
            self.last_w.load(Ordering::Relaxed),
            self.last_h.load(Ordering::Relaxed),
        )
    }

    fn list_displays(&self) -> Vec<DisplayInfo> {
        self.displays
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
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
        if let Some(frame) = self.capture_screencapture_cli() {
            return Ok(frame);
        }
        Ok(self.fallback_frame())
    }

    fn execute_input(&self, action: &InputAction) -> Result<()> {
        let (dw, dh) = self.display_size();
        let to_abs = |nx: f64, ny: f64| -> (f64, f64) {
            if nx <= 1.0 && ny <= 1.0 && nx >= 0.0 && ny >= 0.0 {
                (nx * dw as f64, ny * dh as f64)
            } else {
                (nx.clamp(0.0, dw as f64), ny.clamp(0.0, dh as f64))
            }
        };

        match action {
            InputAction::MouseMove { x, y } => {
                let (ax, ay) = to_abs(*x, *y);
                self.post_mouse(K_CG_EVENT_MOUSE_MOVED, ax, ay, 0, 1);
            }
            InputAction::MouseDown { x, y, button } => {
                let (ax, ay) = to_abs(*x, *y);
                let (ev, btn) = match button {
                    MouseButton::Left => (K_CG_EVENT_LEFT_MOUSE_DOWN, 0),
                    MouseButton::Right => (K_CG_EVENT_RIGHT_MOUSE_DOWN, 1),
                    MouseButton::Middle => (K_CG_EVENT_OTHER_MOUSE_DOWN, 2),
                };
                self.post_mouse(ev, ax, ay, btn, 1);
            }
            InputAction::MouseUp { x, y, button } => {
                let (ax, ay) = to_abs(*x, *y);
                let (ev, btn) = match button {
                    MouseButton::Left => (K_CG_EVENT_LEFT_MOUSE_UP, 0),
                    MouseButton::Right => (K_CG_EVENT_RIGHT_MOUSE_UP, 1),
                    MouseButton::Middle => (K_CG_EVENT_OTHER_MOUSE_UP, 2),
                };
                self.post_mouse(ev, ax, ay, btn, 1);
            }
            InputAction::Click { x, y, button } => {
                let (ax, ay) = to_abs(*x, *y);
                let (down, up, btn) = match button {
                    MouseButton::Left => (K_CG_EVENT_LEFT_MOUSE_DOWN, K_CG_EVENT_LEFT_MOUSE_UP, 0),
                    MouseButton::Right => {
                        (K_CG_EVENT_RIGHT_MOUSE_DOWN, K_CG_EVENT_RIGHT_MOUSE_UP, 1)
                    }
                    MouseButton::Middle => {
                        (K_CG_EVENT_OTHER_MOUSE_DOWN, K_CG_EVENT_OTHER_MOUSE_UP, 2)
                    }
                };
                self.post_mouse(K_CG_EVENT_MOUSE_MOVED, ax, ay, 0, 1);
                self.post_mouse(down, ax, ay, btn, 1);
                self.post_mouse(up, ax, ay, btn, 1);
            }
            InputAction::DoubleClick { x, y } => {
                let (ax, ay) = to_abs(*x, *y);
                self.post_mouse(K_CG_EVENT_MOUSE_MOVED, ax, ay, 0, 1);
                self.post_mouse(K_CG_EVENT_LEFT_MOUSE_DOWN, ax, ay, 0, 1);
                self.post_mouse(K_CG_EVENT_LEFT_MOUSE_UP, ax, ay, 0, 1);
                self.post_mouse(K_CG_EVENT_LEFT_MOUSE_DOWN, ax, ay, 0, 2);
                self.post_mouse(K_CG_EVENT_LEFT_MOUSE_UP, ax, ay, 0, 2);
            }
            InputAction::Scroll { dx, dy } => unsafe {
                let ev = CGEventCreateScrollWheelEvent(
                    std::ptr::null_mut(),
                    K_CG_SCROLL_EVENT_UNIT_PIXEL,
                    2,
                    *dy,
                    *dx,
                );
                if !ev.is_null() {
                    CGEventPost(K_CG_HID_EVENT_TAP, ev);
                    CFRelease(ev);
                }
            },
            InputAction::TypeText { text } => {
                self.post_unicode_text(text);
            }
            InputAction::KeyPress { key, modifiers } => {
                let mut flags = 0u64;
                for m in modifiers {
                    match m.to_lowercase().as_str() {
                        "cmd" | "meta" | "super" | "command" => flags |= K_CG_EVENT_FLAG_MASK_COMMAND,
                        "ctrl" | "control" => flags |= K_CG_EVENT_FLAG_MASK_CONTROL,
                        "alt" | "option" => flags |= K_CG_EVENT_FLAG_MASK_ALTERNATE,
                        "shift" => flags |= K_CG_EVENT_FLAG_MASK_SHIFT,
                        _ => {}
                    }
                }
                let code = key_to_macos_keycode(key)
                    .ok_or_else(|| anyhow!("Unsupported key: {}", key))?;
                unsafe {
                    let down = CGEventCreateKeyboardEvent(std::ptr::null_mut(), code, true);
                    let up = CGEventCreateKeyboardEvent(std::ptr::null_mut(), code, false);
                    if !down.is_null() {
                        if flags != 0 {
                            CGEventSetFlags(down, flags);
                        }
                        CGEventPost(K_CG_HID_EVENT_TAP, down);
                        CFRelease(down);
                    }
                    if !up.is_null() {
                        if flags != 0 {
                            CGEventSetFlags(up, flags);
                        }
                        CGEventPost(K_CG_HID_EVENT_TAP, up);
                        CFRelease(up);
                    }
                }
            }
        }
        Ok(())
    }

    fn platform_name(&self) -> &'static str {
        "macOS (Multi-Monitor + Retina + CGEvent Native)"
    }
}

fn key_to_macos_keycode(key: &str) -> Option<u16> {
    match key.to_lowercase().as_str() {
        "a" => Some(0x00),
        "s" => Some(0x01),
        "d" => Some(0x02),
        "f" => Some(0x03),
        "h" => Some(0x04),
        "g" => Some(0x05),
        "z" => Some(0x06),
        "x" => Some(0x07),
        "c" => Some(0x08),
        "v" => Some(0x09),
        "b" => Some(0x0B),
        "q" => Some(0x0C),
        "w" => Some(0x0D),
        "e" => Some(0x0E),
        "r" => Some(0x0F),
        "y" => Some(0x10),
        "t" => Some(0x11),
        "1" => Some(0x12),
        "2" => Some(0x13),
        "3" => Some(0x14),
        "4" => Some(0x15),
        "6" => Some(0x16),
        "5" => Some(0x17),
        "=" => Some(0x18),
        "9" => Some(0x19),
        "7" => Some(0x1A),
        "-" => Some(0x1B),
        "8" => Some(0x1C),
        "0" => Some(0x1D),
        "]" => Some(0x1E),
        "o" => Some(0x1F),
        "u" => Some(0x20),
        "[" => Some(0x21),
        "i" => Some(0x22),
        "p" => Some(0x23),
        "enter" | "return" => Some(0x24),
        "l" => Some(0x25),
        "j" => Some(0x26),
        "'" => Some(0x27),
        "k" => Some(0x28),
        ";" => Some(0x29),
        "\\" => Some(0x2A),
        "," => Some(0x2B),
        "/" => Some(0x2C),
        "n" => Some(0x2D),
        "m" => Some(0x2E),
        "." => Some(0x2F),
        "tab" => Some(0x30),
        "space" | " " => Some(0x31),
        "`" => Some(0x32),
        "backspace" | "delete" => Some(0x33),
        "escape" | "esc" => Some(0x35),
        "f1" => Some(0x7A),
        "f2" => Some(0x78),
        "f3" => Some(0x63),
        "f4" => Some(0x76),
        "f5" => Some(0x60),
        "f6" => Some(0x61),
        "f7" => Some(0x62),
        "f8" => Some(0x64),
        "f9" => Some(0x65),
        "f10" => Some(0x6D),
        "f11" => Some(0x67),
        "f12" => Some(0x6F),
        "arrowleft" | "left" => Some(0x7B),
        "arrowright" | "right" => Some(0x7C),
        "arrowdown" | "down" => Some(0x7D),
        "arrowup" | "up" => Some(0x7E),
        _ => None,
    }
}
