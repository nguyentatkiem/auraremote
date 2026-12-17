pub mod privacy;
pub mod roi;

use crate::config::StreamConfig;
use crate::platform::CapturedFrame;
use image::{imageops::FilterType, DynamicImage, RgbaImage};
use privacy::{apply_privacy_blur, BlurRegion};
use roi::{encode_smart_roi_jpeg, RoiStats};

pub struct EncodedFrame {
    pub jpeg_bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub display_width: u32,
    pub display_height: u32,
    pub roi: RoiStats,
    pub is_fallback: bool,
    /// Optional decoded RGBA image (None in GPU zero-copy fast path; decoded lazily for Circle-to-Ask)
    pub processed_image: Option<RgbaImage>,
}

impl EncodedFrame {
    /// Fast zero-copy constructor for GPU-encoded JPEG frames (e.g. ScreenCaptureKit).
    pub fn from_gpu_jpeg(
        jpeg_bytes: Vec<u8>,
        width: u32,
        height: u32,
        display_width: u32,
        display_height: u32,
        quality: u8,
    ) -> Self {
        Self {
            jpeg_bytes,
            width,
            height,
            display_width,
            display_height,
            roi: RoiStats {
                total_tiles: 12,
                text_roi_tiles: 12,
                effective_quality: quality,
            },
            is_fallback: false,
            processed_image: None,
        }
    }

    pub fn to_rgba(&self) -> anyhow::Result<RgbaImage> {
        if let Some(ref img) = self.processed_image {
            return Ok(img.clone());
        }
        Ok(image::load_from_memory(&self.jpeg_bytes)?.to_rgba8())
    }
}

pub fn process_and_encode_frame(
    captured: CapturedFrame,
    cfg: &StreamConfig,
    blur_regions: &[BlurRegion],
) -> anyhow::Result<EncodedFrame> {
    let mut img = captured.image;
    let (w, h) = img.dimensions();

    // Scale down if wider than configured max stream width to stay ultra-lightweight
    if cfg.scale_width > 0 && w > cfg.scale_width {
        let new_h = ((h as f64) * (cfg.scale_width as f64 / w as f64)).round() as u32;
        img = DynamicImage::ImageRgba8(img)
            .resize(cfg.scale_width, new_h.max(1), FilterType::Nearest)
            .to_rgba8();
    }

    // Apply AI/User Privacy Blur before encoding
    if cfg.privacy_blur_enabled && !blur_regions.is_empty() {
        apply_privacy_blur(&mut img, blur_regions);
    }

    let (fw, fh) = img.dimensions();
    let (jpeg_bytes, roi) = encode_smart_roi_jpeg(
        &img,
        cfg.base_quality,
        cfg.roi_text_quality,
        cfg.smart_roi_enabled,
    )?;

    Ok(EncodedFrame {
        jpeg_bytes,
        width: fw,
        height: fh,
        display_width: captured.display_width,
        display_height: captured.display_height,
        roi,
        is_fallback: captured.is_fallback,
        processed_image: Some(img),
    })
}
