use anyhow::Result;
use image::RgbaImage;
use serde::{Deserialize, Serialize};

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub mod stub;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub id: u32,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InputAction {
    MouseMove { x: f64, y: f64 },
    MouseDown { x: f64, y: f64, button: MouseButton },
    MouseUp { x: f64, y: f64, button: MouseButton },
    Click { x: f64, y: f64, button: MouseButton },
    DoubleClick { x: f64, y: f64 },
    Scroll { dx: i32, dy: i32 },
    TypeText { text: String },
    KeyPress { key: String, modifiers: Vec<String> },
}

pub struct CapturedFrame {
    pub image: RgbaImage,
    pub display_width: u32,
    pub display_height: u32,
    pub is_fallback: bool,
}

pub trait PlatformBackend: Send + Sync {
    fn display_size(&self) -> (u32, u32);
    fn list_displays(&self) -> Vec<DisplayInfo>;
    fn active_display(&self) -> u32;
    fn select_display(&self, id: u32) -> Result<()>;
    fn capture_screen(&self) -> Result<CapturedFrame>;
    fn execute_input(&self, action: &InputAction) -> Result<()>;
    fn platform_name(&self) -> &'static str;
}

pub fn create_platform() -> Box<dyn PlatformBackend> {
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacOsPlatform::new())
    }
    #[cfg(target_os = "windows")]
    {
        Box::new(windows::WindowsPlatform::new())
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(linux::LinuxPlatform::new())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Box::new(stub::StubPlatform::new())
    }
}
