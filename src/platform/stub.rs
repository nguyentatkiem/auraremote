use super::{CapturedFrame, DisplayInfo, InputAction, PlatformBackend};
use anyhow::Result;
use image::{Rgba, RgbaImage};

pub struct StubPlatform;

impl StubPlatform {
    pub fn new() -> Self {
        Self
    }
}

impl PlatformBackend for StubPlatform {
    fn display_size(&self) -> (u32, u32) {
        (1280, 720)
    }

    fn list_displays(&self) -> Vec<DisplayInfo> {
        vec![DisplayInfo {
            id: 1,
            name: "Virtual Display".into(),
            width: 1280,
            height: 720,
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
        let img = RgbaImage::from_pixel(1280, 720, Rgba([18, 24, 38, 255]));
        Ok(CapturedFrame {
            image: img,
            display_width: 1280,
            display_height: 720,
            is_fallback: true,
        })
    }

    fn execute_input(&self, _action: &InputAction) -> Result<()> {
        Ok(())
    }

    fn platform_name(&self) -> &'static str {
        "Cross-Platform Stub"
    }
}
