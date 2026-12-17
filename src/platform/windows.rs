use super::{CapturedFrame, DisplayInfo, InputAction, MouseButton, PlatformBackend};
use anyhow::{anyhow, Result};
use image::{Rgba, RgbaImage};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicU32, Ordering};

// Pure Win32 FFI (user32.dll + gdi32.dll) — zero extra Cargo crates, ultra-tiny binary!
const SM_CXSCREEN: i32 = 0;
const SM_CYSCREEN: i32 = 1;
const SRCCOPY: u32 = 0x00CC0020;
const DIB_RGB_COLORS: u32 = 0;
const BI_RGB: u32 = 0;

const INPUT_MOUSE: u32 = 0;
const INPUT_KEYBOARD: u32 = 1;

const MOUSEEVENTF_MOVE: u32 = 0x0001;
const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
const MOUSEEVENTF_WHEEL: u32 = 0x0800;
const MOUSEEVENTF_HWHEEL: u32 = 0x1000;
const MOUSEEVENTF_ABSOLUTE: u32 = 0x8000;

const KEYEVENTF_KEYUP: u32 = 0x0002;
const KEYEVENTF_UNICODE: u32 = 0x0004;

#[repr(C)]
struct BitmapInfoHeader {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_pels_per_meter: i32,
    bi_y_pels_per_meter: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    bmi_header: BitmapInfoHeader,
    bmi_colors: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MouseInput {
    dx: i32,
    dy: i32,
    mouse_data: u32,
    dw_flags: u32,
    time: u32,
    dw_extra_info: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct KeybdInput {
    w_vk: u16,
    w_scan: u16,
    dw_flags: u32,
    time: u32,
    dw_extra_info: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
union InputUnion {
    mi: MouseInput,
    ki: KeybdInput,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Input {
    r#type: u32,
    u: InputUnion,
}

#[link(name = "user32")]
extern "system" {
    fn GetSystemMetrics(n_index: i32) -> i32;
    fn GetDC(hwnd: *mut c_void) -> *mut c_void;
    fn ReleaseDC(hwnd: *mut c_void, hdc: *mut c_void) -> i32;
    fn SendInput(c_inputs: u32, p_inputs: *const Input, cb_size: i32) -> u32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
    fn CreateCompatibleBitmap(hdc: *mut c_void, cx: i32, cy: i32) -> *mut c_void;
    fn SelectObject(hdc: *mut c_void, h: *mut c_void) -> *mut c_void;
    fn BitBlt(
        hdc: *mut c_void,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        hdc_src: *mut c_void,
        x1: i32,
        y1: i32,
        rop: u32,
    ) -> i32;
    fn GetDIBits(
        hdc: *mut c_void,
        hbm: *mut c_void,
        start: u32,
        c_lines: u32,
        lpv_bits: *mut c_void,
        lpbmi: *mut BitmapInfo,
        usage: u32,
    ) -> i32;
    fn DeleteObject(ho: *mut c_void) -> i32;
    fn DeleteDC(hdc: *mut c_void) -> i32;
}

pub struct WindowsPlatform {
    active_display: AtomicU32,
}

impl WindowsPlatform {
    pub fn new() -> Self {
        Self {
            active_display: AtomicU32::new(1),
        }
    }

    fn send_mouse(dx: i32, dy: i32, mouse_data: u32, dw_flags: u32) {
        let inp = Input {
            r#type: INPUT_MOUSE,
            u: InputUnion {
                mi: MouseInput {
                    dx,
                    dy,
                    mouse_data,
                    dw_flags,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        };
        unsafe {
            SendInput(1, &inp, size_of::<Input>() as i32);
        }
    }

    fn send_key(vk: u16, scan: u16, flags: u32) {
        let inp = Input {
            r#type: INPUT_KEYBOARD,
            u: InputUnion {
                ki: KeybdInput {
                    w_vk: vk,
                    w_scan: scan,
                    dw_flags: flags,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        };
        unsafe {
            SendInput(1, &inp, size_of::<Input>() as i32);
        }
    }

    fn capture_gdi_in_memory(&self) -> Option<CapturedFrame> {
        unsafe {
            let w = GetSystemMetrics(SM_CXSCREEN).max(1);
            let h = GetSystemMetrics(SM_CYSCREEN).max(1);
            let screen_dc = GetDC(std::ptr::null_mut());
            if screen_dc.is_null() {
                return None;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bmp = CreateCompatibleBitmap(screen_dc, w, h);
            if mem_dc.is_null() || bmp.is_null() {
                if !bmp.is_null() {
                    DeleteObject(bmp);
                }
                if !mem_dc.is_null() {
                    DeleteDC(mem_dc);
                }
                ReleaseDC(std::ptr::null_mut(), screen_dc);
                return None;
            }

            let old = SelectObject(mem_dc, bmp);
            BitBlt(mem_dc, 0, 0, w, h, screen_dc, 0, 0, SRCCOPY);

            let mut bmi = BitmapInfo {
                bmi_header: BitmapInfoHeader {
                    bi_size: size_of::<BitmapInfoHeader>() as u32,
                    bi_width: w,
                    bi_height: -h, // top-down DIB
                    bi_planes: 1,
                    bi_bit_count: 32,
                    bi_compression: BI_RGB,
                    bi_size_image: 0,
                    bi_x_pels_per_meter: 0,
                    bi_y_pels_per_meter: 0,
                    bi_clr_used: 0,
                    bi_clr_important: 0,
                },
                bmi_colors: [0; 3],
            };

            let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
            let lines = GetDIBits(
                mem_dc,
                bmp,
                0,
                h as u32,
                bgra.as_mut_ptr() as *mut c_void,
                &mut bmi,
                DIB_RGB_COLORS,
            );

            SelectObject(mem_dc, old);
            DeleteObject(bmp);
            DeleteDC(mem_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);

            if lines == 0 {
                return None;
            }

            // Convert BGRA -> RGBA in place
            for px in bgra.chunks_exact_mut(4) {
                px.swap(0, 2);
                px[3] = 255;
            }

            RgbaImage::from_raw(w as u32, h as u32, bgra).map(|image| CapturedFrame {
                image,
                display_width: w as u32,
                display_height: h as u32,
                is_fallback: false,
            })
        }
    }
}

impl PlatformBackend for WindowsPlatform {
    fn display_size(&self) -> (u32, u32) {
        unsafe {
            let w = GetSystemMetrics(SM_CXSCREEN).max(1280) as u32;
            let h = GetSystemMetrics(SM_CYSCREEN).max(720) as u32;
            (w, h)
        }
    }

    fn list_displays(&self) -> Vec<DisplayInfo> {
        let (w, h) = self.display_size();
        vec![DisplayInfo {
            id: 1,
            name: "Primary Display".into(),
            width: w,
            height: h,
            scale: 1.0,
        }]
    }

    fn active_display(&self) -> u32 {
        self.active_display.load(Ordering::Relaxed)
    }

    fn select_display(&self, id: u32) -> Result<()> {
        self.active_display.store(id.max(1), Ordering::Relaxed);
        Ok(())
    }

    fn capture_screen(&self) -> Result<CapturedFrame> {
        if let Some(frame) = self.capture_gdi_in_memory() {
            return Ok(frame);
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
        let to_abs65535 = |nx: f64, ny: f64| -> (i32, i32) {
            let fx = if (0.0..=1.0).contains(&nx) {
                nx
            } else {
                (nx / dw.max(1) as f64).clamp(0.0, 1.0)
            };
            let fy = if (0.0..=1.0).contains(&ny) {
                ny
            } else {
                (ny / dh.max(1) as f64).clamp(0.0, 1.0)
            };
            ((fx * 65535.0) as i32, (fy * 65535.0) as i32)
        };

        match action {
            InputAction::MouseMove { x, y } => {
                let (ax, ay) = to_abs65535(*x, *y);
                Self::send_mouse(ax, ay, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE);
            }
            InputAction::MouseDown { x, y, button } => {
                let (ax, ay) = to_abs65535(*x, *y);
                let flag = match button {
                    MouseButton::Left => MOUSEEVENTF_LEFTDOWN,
                    MouseButton::Right => MOUSEEVENTF_RIGHTDOWN,
                    MouseButton::Middle => MOUSEEVENTF_MIDDLEDOWN,
                };
                Self::send_mouse(ax, ay, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | flag);
            }
            InputAction::MouseUp { x, y, button } => {
                let (ax, ay) = to_abs65535(*x, *y);
                let flag = match button {
                    MouseButton::Left => MOUSEEVENTF_LEFTUP,
                    MouseButton::Right => MOUSEEVENTF_RIGHTUP,
                    MouseButton::Middle => MOUSEEVENTF_MIDDLEUP,
                };
                Self::send_mouse(ax, ay, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | flag);
            }
            InputAction::Click { x, y, button } => {
                let (ax, ay) = to_abs65535(*x, *y);
                let (down, up) = match button {
                    MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
                    MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
                    MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
                };
                Self::send_mouse(ax, ay, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | down);
                Self::send_mouse(ax, ay, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | up);
            }
            InputAction::DoubleClick { x, y } => {
                let (ax, ay) = to_abs65535(*x, *y);
                for _ in 0..2 {
                    Self::send_mouse(
                        ax,
                        ay,
                        0,
                        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_LEFTDOWN,
                    );
                    Self::send_mouse(
                        ax,
                        ay,
                        0,
                        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_LEFTUP,
                    );
                }
            }
            InputAction::Scroll { dx, dy } => {
                if *dy != 0 {
                    Self::send_mouse(0, 0, (*dy * 30) as u32, MOUSEEVENTF_WHEEL);
                }
                if *dx != 0 {
                    Self::send_mouse(0, 0, (*dx * 30) as u32, MOUSEEVENTF_HWHEEL);
                }
            }
            InputAction::TypeText { text } => {
                for ch in text.encode_utf16() {
                    Self::send_key(0, ch, KEYEVENTF_UNICODE);
                    Self::send_key(0, ch, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP);
                }
            }
            InputAction::KeyPress { key, modifiers } => {
                let mod_vks: Vec<u16> = modifiers
                    .iter()
                    .filter_map(|m| match m.to_lowercase().as_str() {
                        "ctrl" | "control" => Some(0x11),
                        "shift" => Some(0x10),
                        "alt" | "option" => Some(0x12),
                        "cmd" | "meta" | "super" | "win" => Some(0x5B),
                        _ => None,
                    })
                    .collect();
                let vk = key_to_win_vk(key).ok_or_else(|| anyhow!("Unsupported key: {}", key))?;

                for &m in &mod_vks {
                    Self::send_key(m, 0, 0);
                }
                Self::send_key(vk, 0, 0);
                Self::send_key(vk, 0, KEYEVENTF_KEYUP);
                for &m in mod_vks.iter().rev() {
                    Self::send_key(m, 0, KEYEVENTF_KEYUP);
                }
            }
        }
        Ok(())
    }

    fn platform_name(&self) -> &'static str {
        "Windows (Native Win32 BitBlt + SendInput)"
    }
}

fn key_to_win_vk(key: &str) -> Option<u16> {
    let k = key.to_lowercase();
    if k.len() == 1 {
        let b = k.as_bytes()[0];
        if b.is_ascii_lowercase() {
            return Some((b - b'a' + 0x41) as u16);
        }
        if b.is_ascii_digit() {
            return Some(b as u16);
        }
    }
    match k.as_str() {
        "enter" | "return" => Some(0x0D),
        "tab" => Some(0x09),
        "space" | " " => Some(0x20),
        "backspace" => Some(0x08),
        "delete" => Some(0x2E),
        "escape" | "esc" => Some(0x1B),
        "arrowleft" | "left" => Some(0x25),
        "arrowup" | "up" => Some(0x26),
        "arrowright" | "right" => Some(0x27),
        "arrowdown" | "down" => Some(0x28),
        "f1" => Some(0x70),
        "f2" => Some(0x71),
        "f3" => Some(0x72),
        "f4" => Some(0x73),
        "f5" => Some(0x74),
        "f6" => Some(0x75),
        "f7" => Some(0x76),
        "f8" => Some(0x77),
        "f9" => Some(0x78),
        "f10" => Some(0x79),
        "f11" => Some(0x7A),
        "f12" => Some(0x7B),
        _ => None,
    }
}
