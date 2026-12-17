use image::{codecs::jpeg::JpegEncoder, DynamicImage, RgbaImage};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct RoiStats {
    pub total_tiles: usize,
    pub text_roi_tiles: usize,
    pub effective_quality: u8,
}

/// Computes normalized frame difference (0.0 = identical, 1.0 = completely changed)
/// using fast strided sampling so it runs in microseconds.
pub fn compute_frame_diff(prev: &RgbaImage, curr: &RgbaImage) -> f32 {
    if prev.dimensions() != curr.dimensions() {
        return 1.0;
    }
    let (w, h) = curr.dimensions();
    if w == 0 || h == 0 {
        return 0.0;
    }

    let step_x = (w / 48).max(1) as usize;
    let step_y = (h / 27).max(1) as usize;
    let mut changed = 0u32;
    let mut total = 0u32;

    for y in (0..h as usize).step_by(step_y) {
        for x in (0..w as usize).step_by(step_x) {
            let p1 = prev.get_pixel(x as u32, y as u32);
            let p2 = curr.get_pixel(x as u32, y as u32);
            let diff = (p1[0] as i32 - p2[0] as i32).abs()
                + (p1[1] as i32 - p2[1] as i32).abs()
                + (p1[2] as i32 - p2[2] as i32).abs();
            if diff > 28 {
                changed += 1;
            }
            total += 1;
        }
    }

    if total == 0 {
        0.0
    } else {
        changed as f32 / total as f32
    }
}

/// Estimates whether a region contains sharp text/code/terminal edges.
pub fn is_text_heavy_region(img: &RgbaImage, rx: u32, ry: u32, rw: u32, rh: u32) -> bool {
    let mut sharp_edges = 0u32;
    let mut samples = 0u32;
    let max_x = (rx + rw).min(img.width()).saturating_sub(2);
    let max_y = (ry + rh).min(img.height()).saturating_sub(2);

    for y in (ry..max_y).step_by(3) {
        for x in (rx..max_x).step_by(3) {
            let p = img.get_pixel(x, y);
            let pr = img.get_pixel(x + 1, y);
            let pd = img.get_pixel(x, y + 1);
            let lum = (p[0] as i32 * 3 + p[1] as i32 * 6 + p[2] as i32) / 10;
            let lum_r = (pr[0] as i32 * 3 + pr[1] as i32 * 6 + pr[2] as i32) / 10;
            let lum_d = (pd[0] as i32 * 3 + pd[1] as i32 * 6 + pd[2] as i32) / 10;
            if (lum - lum_r).abs() > 45 || (lum - lum_d).abs() > 45 {
                sharp_edges += 1;
            }
            samples += 1;
        }
    }

    if samples == 0 {
        return false;
    }
    let ratio = sharp_edges as f32 / samples as f32;
    // Text/code screens typically show dense sharp contrast transitions (4% - 45%)
    (0.04..=0.45).contains(&ratio)
}

/// Smart ROI Encoder: analyzes screen tiles to detect code/text density and boosts quality
/// dynamically for text-heavy screens while saving bandwidth on smooth/media scenes.
pub fn encode_smart_roi_jpeg(
    img: &RgbaImage,
    base_quality: u8,
    roi_text_quality: u8,
    smart_roi_enabled: bool,
) -> anyhow::Result<(Vec<u8>, RoiStats)> {
    let (w, h) = img.dimensions();
    let cols = 4u32;
    let rows = 3u32;
    let tile_w = (w / cols).max(1);
    let tile_h = (h / rows).max(1);

    let mut text_tiles = 0usize;
    let total_tiles = (cols * rows) as usize;

    if smart_roi_enabled {
        for r in 0..rows {
            for c in 0..cols {
                if is_text_heavy_region(img, c * tile_w, r * tile_h, tile_w, tile_h) {
                    text_tiles += 1;
                }
            }
        }
    }

    let effective_quality = if !smart_roi_enabled {
        base_quality
    } else if text_tiles >= 3 {
        // Screen has substantial text/code/terminal -> prioritize crispness
        roi_text_quality
    } else if text_tiles >= 1 {
        ((base_quality as u16 + roi_text_quality as u16) / 2) as u8
    } else {
        base_quality
    };

    let rgb = DynamicImage::ImageRgba8(img.clone()).to_rgb8();
    let mut buf = Vec::with_capacity(64 * 1024);
    let mut enc = JpegEncoder::new_with_quality(&mut buf, effective_quality.clamp(25, 95));
    enc.encode_image(&rgb)?;

    Ok((
        buf,
        RoiStats {
            total_tiles,
            text_roi_tiles: text_tiles,
            effective_quality,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn test_frame_diff_identical_vs_changed() {
        let a = RgbaImage::from_pixel(200, 120, Rgba([10, 20, 30, 255]));
        let mut b = a.clone();
        assert_eq!(compute_frame_diff(&a, &b), 0.0);

        for y in 0..120 {
            for x in 0..200 {
                b.put_pixel(x, y, Rgba([240, 240, 240, 255]));
            }
        }
        assert!(compute_frame_diff(&a, &b) > 0.9);
    }

    #[test]
    fn test_smart_roi_detects_text_edges() {
        let mut img = RgbaImage::from_pixel(320, 240, Rgba([18, 18, 22, 255]));
        // Draw crisp synthetic text-like strokes
        for y in (20..200).step_by(9) {
            for x in (20..300).step_by(6) {
                img.put_pixel(x, y, Rgba([230, 235, 240, 255]));
                img.put_pixel(x + 1, y, Rgba([230, 235, 240, 255]));
            }
        }
        let (bytes, stats) = encode_smart_roi_jpeg(&img, 55, 90, true).unwrap();
        assert!(!bytes.is_empty());
        assert!(stats.text_roi_tiles >= 3);
        assert_eq!(stats.effective_quality, 90);
    }
}
