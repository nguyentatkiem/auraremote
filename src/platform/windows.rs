use super::{CapturedFrame, DisplayInfo, InputAction, PlatformBackend};
use anyhow::Result;
use image::{Rgba, RgbaImage};
use std::process::Command;

/// Windows backend using built-in PowerShell/GDI+ capture & input fallback (zero external DLL deps).
pub struct WindowsPlatform;

impl WindowsPlatform {
    pub fn new() -> Self {
        Self
    }
}

impl PlatformBackend for WindowsPlatform {
    fn display_size(&self) -> (u32, u32) {
        (1920, 1080)
    }

    fn list_displays(&self) -> Vec<DisplayInfo> {
        vec![DisplayInfo {
            id: 1,
            name: "Primary Windows Display".into(),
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
        let tmp = std::env::temp_dir().join("auraremote_win.jpg");
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \
             $b=[System.Windows.Forms.Screen]::PrimaryScreen.Bounds; \
             $bmp=New-Object System.Drawing.Bitmap($b.Width,$b.Height); \
             $g=[System.Drawing.Graphics]::FromImage($bmp); \
             $g.CopyFromScreen($b.Location,[System.Drawing.Point]::Empty,$b.Size); \
             $bmp.Save('{}',[System.Drawing.Imaging.ImageFormat]::Jpeg)",
            tmp.display()
        );
        if let Ok(st) = Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps])
            .status()
        {
            if st.success() {
                if let Ok(img) = image::open(&tmp) {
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
        }
        Ok(CapturedFrame {
            image: RgbaImage::from_pixel(1280, 720, Rgba([15, 23, 42, 255])),
            display_width: 1280,
            display_height: 720,
            is_fallback: true,
        })
    }

    fn execute_input(&self, action: &InputAction) -> Result<()> {
        if let InputAction::TypeText { text } = action {
            let escaped = text.replace('\'', "''");
            let _ = Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!(
                        "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait('{}')",
                        escaped
                    ),
                ])
                .status();
        }
        Ok(())
    }

    fn platform_name(&self) -> &'static str {
        "Windows (Native GDI/PowerShell)"
    }
}
