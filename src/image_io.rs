#![forbid(unsafe_code)]
//! PNG/JPEG decode and PNG encode, with limits against decompression bombs.

use crate::surface::{Surface, BK_MAX_PIXELS};
use image::{ImageFormat, ImageReader, Limits};
use std::io::Cursor;

const MAX_DIM: u32 = 16384;

/// Decodes PNG or JPEG bytes into a surface (with limits on the size).
pub fn decode(bytes: &[u8]) -> Result<Surface, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIM);
    limits.max_image_height = Some(MAX_DIM);
    limits.max_alloc = Some(BK_MAX_PIXELS.min(1 << 27) * 4);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = img.dimensions();
    Surface::from_rgba(w, h, img.into_raw()).ok_or_else(|| "image too large".to_string())
}

/// Encodes a surface as PNG.
pub fn encode_png(s: &Surface) -> Result<Vec<u8>, String> {
    let img = image::RgbaImage::from_raw(s.width(), s.height(), s.as_bytes().to_vec())
        .ok_or_else(|| "bad surface dimensions".to_string())?;
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::Color;

    #[test]
    fn png_roundtrip_is_lossless() {
        let mut s = Surface::new(7, 5);
        s.fill(Color::new(10, 20, 30, 255));
        s.set(3, 2, Color::new(255, 128, 0, 255));
        let back = decode(&encode_png(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        assert!(decode(b"").is_err());
        assert!(decode(b"not an image at all").is_err());
        assert!(decode(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]).is_err());
    }
}
