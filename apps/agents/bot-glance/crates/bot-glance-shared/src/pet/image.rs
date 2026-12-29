//! 纯 Rust 图片解码与命中框提取：给 Codex/立绘内核提供 Cairo/Wayland 可直接使用的预乘 BGRA。
//!
//! 不引入新的 C 图像库；尺寸与字节数上限在解码前检查，避免大图拖垮常驻守护进程。

use std::path::Path;

use image::{GenericImageView, ImageFormat, ImageReader, Limits};

pub const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_IMAGE_DIMENSION: u32 = 8192;
pub const MAX_IMAGE_PIXELS: u64 = 16_777_216; // 4096x4096 等价像素预算，足够大立绘且防解码炸弹

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    /// Cairo ARgb32 / Wayland ARGB8888 的小端字节序（B, G, R, A），已预乘 alpha。
    pub premul_bgra: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ImageError {
    Io(String),
    TooLarge { bytes: u64, limit: u64 },
    DimensionTooLarge { width: u32, height: u32, limit: u32 },
    PixelBudgetExceeded { pixels: u64, limit: u64 },
    Decode(String),
    Invalid,
}

impl std::fmt::Display for ImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use crate::i18n::t;
        f.write_str(&match self {
            Self::Io(_) => t("pb.image.read"),
            Self::TooLarge { .. }
            | Self::PixelBudgetExceeded { .. }
            | Self::DimensionTooLarge { .. } => t("pb.image.large"),
            Self::Decode(_) | Self::Invalid => t("pb.image.invalid"),
        })
    }
}

impl std::error::Error for ImageError {}

fn check_dimensions(width: u32, height: u32) -> Result<(), ImageError> {
    if width == 0 || height == 0 {
        return Err(ImageError::Invalid);
    }
    if width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(ImageError::DimensionTooLarge {
            width,
            height,
            limit: MAX_IMAGE_DIMENSION,
        });
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_IMAGE_PIXELS {
        return Err(ImageError::PixelBudgetExceeded {
            pixels,
            limit: MAX_IMAGE_PIXELS,
        });
    }
    Ok(())
}

fn premultiply_rgba_to_bgra(rgba: &[u8]) -> Result<Vec<u8>, ImageError> {
    if !rgba.len().is_multiple_of(4) {
        return Err(ImageError::Invalid);
    }
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.as_chunks::<4>().0 {
        let (r, g, b, a) = (px[0], px[1], px[2], px[3]);
        let alpha = u16::from(a);
        // alpha < 8 的残影直接清零，与现有 dsh-pet VP9-alpha 口径一致。
        if a < 8 {
            out.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        let premul = |c: u8| -> u8 { ((u16::from(c) * alpha + 127) / 255) as u8 };
        out.extend_from_slice(&[premul(b), premul(g), premul(r), a]);
    }
    Ok(out)
}

fn load_dynamic(bytes: &[u8]) -> Result<image::DynamicImage, ImageError> {
    let format = image::guess_format(bytes).map_err(|e| ImageError::Decode(e.to_string()))?;
    if !matches!(
        format,
        ImageFormat::WebP | ImageFormat::Png | ImageFormat::Jpeg
    ) {
        return Err(ImageError::Invalid);
    }
    let reader = || ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let (w, h) = reader()
        .into_dimensions()
        .map_err(|e| ImageError::Decode(e.to_string()))?;
    check_dimensions(w, h)?;
    let mut r = reader();
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_IMAGE_PIXELS * 8);
    r.limits(limits);
    r.decode().map_err(|e| ImageError::Decode(e.to_string()))
}

pub fn decode_image_bytes(bytes: &[u8]) -> Result<DecodedImage, ImageError> {
    if bytes.is_empty() {
        return Err(ImageError::Invalid);
    }
    if (bytes.len() as u64) > MAX_IMAGE_BYTES {
        return Err(ImageError::TooLarge {
            bytes: bytes.len() as u64,
            limit: MAX_IMAGE_BYTES,
        });
    }
    let image = load_dynamic(bytes)?;
    let (width, height) = image.dimensions();
    check_dimensions(width, height)?;
    let rgba = image.into_rgba8();
    let premul_bgra = premultiply_rgba_to_bgra(rgba.as_raw())?;
    Ok(DecodedImage {
        width,
        height,
        premul_bgra,
    })
}

pub fn decode_image_path(path: &Path) -> Result<DecodedImage, ImageError> {
    let meta = std::fs::metadata(path).map_err(|e| ImageError::Io(e.to_string()))?;
    if !meta.is_file() {
        return Err(ImageError::Invalid);
    }
    if meta.len() > MAX_IMAGE_BYTES {
        return Err(ImageError::TooLarge {
            bytes: meta.len(),
            limit: MAX_IMAGE_BYTES,
        });
    }
    let bytes = std::fs::read(path).map_err(|e| ImageError::Io(e.to_string()))?;
    decode_image_bytes(&bytes)
}

/// 返回 alpha >= `threshold` 的最小外接矩形；全透明时返回 `None`。
pub fn alpha_bounding_box(
    premul_bgra: &[u8],
    width: u32,
    height: u32,
    threshold: u8,
) -> Option<PixelRect> {
    check_dimensions(width, height).ok()?;
    let expected = (width as usize) * (height as usize) * 4;
    if premul_bgra.len() != expected || width == 0 || height == 0 {
        return None;
    }
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut seen = false;
    for y in 0..height {
        for x in 0..width {
            let idx = ((y * width + x) * 4 + 3) as usize;
            if premul_bgra[idx] >= threshold {
                seen = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if !seen {
        return None;
    }
    Some(PixelRect {
        x: min_x,
        y: min_y,
        width: max_x - min_x + 1,
        height: max_y - min_y + 1,
    })
}

impl DecodedImage {
    pub fn bounds(&self) -> Option<PixelRect> {
        alpha_bounding_box(&self.premul_bgra, self.width, self.height, 16)
    }
    pub fn fit(self, w: u32, h: u32, crisp: bool) -> Result<Self, ImageError> {
        check_dimensions(w, h)?;
        let k = (w as f64 / self.width as f64)
            .min(h as f64 / self.height as f64)
            .min(1.);
        if k >= 1. {
            return Ok(self);
        }
        let width = (self.width as f64 * k).round().max(1.) as u32;
        let height = (self.height as f64 * k).round().max(1.) as u32;
        let raw = image::RgbaImage::from_raw(self.width, self.height, self.premul_bgra)
            .ok_or(ImageError::Invalid)?;
        use image::imageops::{resize, FilterType};
        let pixels = resize(
            &raw,
            width,
            height,
            if crisp {
                FilterType::Nearest
            } else {
                FilterType::Triangle
            },
        );
        Ok(Self {
            width,
            height,
            premul_bgra: pixels.into_raw(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_png_rgba(width: u32, height: u32, pixels: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let mut img: image::RgbaImage = image::ImageBuffer::new(width, height);
        for y in 0..height {
            for x in 0..width {
                img.put_pixel(x, y, image::Rgba(pixels(x, y)));
            }
        }
        let mut bytes = std::io::Cursor::new(Vec::new());
        img.write_to(&mut bytes, ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn decode_png_and_premultiply_alpha() {
        let bytes = make_png_rgba(2, 1, |x, _| {
            if x == 0 {
                [100, 50, 25, 128]
            } else {
                [255, 255, 255, 0]
            }
        });
        let decoded = decode_image_bytes(&bytes).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 1));
        // BGRA premultiplied：alpha=128 => 约一半；alpha=0 => 清零。
        assert_eq!(&decoded.premul_bgra[0..4], &[13, 25, 50, 128]);
        assert_eq!(&decoded.premul_bgra[4..8], &[0, 0, 0, 0]);
    }

    #[test]
    fn alpha_bounding_box_finds_visible_pixels() {
        let mut bgra = vec![0u8; 4 * 4 * 4];
        // (1,1)-(2,2) 可见
        for y in 1..=2 {
            for x in 1..=2 {
                bgra[((y * 4 + x) * 4 + 3) as usize] = 200;
            }
        }
        let rect = alpha_bounding_box(&bgra, 4, 4, 16).unwrap();
        assert_eq!(
            rect,
            PixelRect {
                x: 1,
                y: 1,
                width: 2,
                height: 2
            }
        );
    }

    #[test]
    fn alpha_bounding_box_returns_none_for_transparent() {
        let bgra = vec![0u8; 4 * 2 * 2];
        assert_eq!(alpha_bounding_box(&bgra, 2, 2, 16), None);
    }

    #[test]
    fn rejects_too_large_bytes() {
        let bytes = vec![0u8; (MAX_IMAGE_BYTES as usize) + 1];
        let err = decode_image_bytes(&bytes).unwrap_err();
        assert!(matches!(err, ImageError::TooLarge { .. }));
    }

    #[test]
    fn scale_to_height_keeps_bottom_alignment_ready_dimensions() {
        let bytes = make_png_rgba(4, 2, |_, _| [10, 20, 30, 255]);
        let decoded = decode_image_bytes(&bytes).unwrap();
        let scaled = decoded.fit(2, 1, true).unwrap();
        assert_eq!((scaled.width, scaled.height), (2, 1));
    }
}
