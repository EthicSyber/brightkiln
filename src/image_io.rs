#![forbid(unsafe_code)]
//! PNG/JPEG decode and PNG encode for surfaces, through the in-house codecs in [`crate::imaging`], with limits
//! against decompression bombs.

use crate::imaging::{jpeg, png, ColorSpace, ConvertOptions, ImagingError, Limits, Mode, PixelFormat, Raster};
use crate::surface::{Surface, BK_MAX_PIXELS};

/// The widest and tallest image accepted.
const MAX_DIM: u32 = 16384;
/// The most pixels accepted.
const MAX_PIXELS: u64 = 1 << 27;

/// The PNG signature.
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

fn limits() -> Limits {
    Limits { max_width: MAX_DIM, max_height: MAX_DIM, max_pixels: BK_MAX_PIXELS.min(MAX_PIXELS), ..Limits::default() }
}

/// Decodes PNG or JPEG bytes into a surface (8-bit sRGB RGBA), with limits on the size: at most 16384 pixels wide
/// or tall and 2^27 pixels in all. The EXIF orientation is applied; grey, palette, 16-bit, 12-bit and CMYK images
/// all end as RGBA; a PNG tagged as linear keeps its stored values. Metadata is not kept.
///
/// Errors (0.36: were a `String`) are [`ImagingError`]s: [`Format`](crate::imaging::ErrorKind::Format) for a
/// damaged or unknown file, [`Limit`](crate::imaging::ErrorKind::Limit) for one too large; the message names the
/// format (`PNG: ...`).
pub fn decode(bytes: &[u8]) -> Result<Surface, ImagingError> {
    let named = |name: &str, e: ImagingError| ImagingError { message: format!("{name}: {}", e.message), ..e };
    let raster = if bytes.starts_with(&PNG_SIGNATURE) {
        let o = png::DecodeOptions { limits: limits(), keep_metadata: false, ..png::DecodeOptions::default() };
        png::decode(bytes, &o).map_err(|e| named("PNG", e))?.raster
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        let o = jpeg::DecodeOptions { limits: limits(), keep_metadata: false, ..jpeg::DecodeOptions::default() };
        jpeg::decode(bytes, &o).map_err(|e| named("JPEG", e))?.raster
    } else {
        return Err(ImagingError::format("not a PNG or JPEG file"));
    };
    stored_values(raster)?.to_surface(&ConvertOptions::default())
}

/// The raster with its values read as sRGB, as surfaces have always loaded them (a PNG whose gamma says linear is
/// not converted).
fn stored_values(r: Raster) -> Result<Raster, ImagingError> {
    let fmt = r.format();
    if fmt.space != ColorSpace::Linear {
        return Ok(r);
    }
    let mut out =
        Raster::from_bytes(r.width(), r.height(), PixelFormat { space: ColorSpace::Srgb, ..fmt }, &r.to_bytes())?;
    if fmt.mode == Mode::Indexed {
        out.set_palette(r.palette().to_vec())?;
    }
    Ok(out)
}

/// Encodes a surface as PNG (the default [`png::EncodeOptions`]: the smallest lossless form of its pixels).
pub fn encode_png(s: &Surface) -> Result<Vec<u8>, ImagingError> {
    png::encode(&Raster::from_surface(s)?, &png::EncodeOptions::default())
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
        assert_eq!(decode(b"").unwrap_err().message, "not a PNG or JPEG file");
        assert_eq!(decode(b"not an image at all").unwrap_err().message, "not a PNG or JPEG file");
        assert!(decode(&PNG_SIGNATURE).unwrap_err().message.starts_with("PNG: "));
        assert!(decode(&[0xFF, 0xD8, 0xFF]).unwrap_err().message.starts_with("JPEG: "));
    }

    #[test]
    fn the_size_limits_hold() {
        // a PNG header claiming 16385 x 1 pixels, and one claiming 16384 x 16384
        for (w, h) in [(16385u32, 1u32), (16384, 16384)] {
            let mut s = Surface::new(1, 1);
            s.fill(Color::new(1, 2, 3, 255));
            let mut f = encode_png(&s).unwrap();
            f[16..20].copy_from_slice(&w.to_be_bytes());
            f[20..24].copy_from_slice(&h.to_be_bytes());
            let crc = crate::compress::crc32_update(0, &f[12..29]);
            f[29..33].copy_from_slice(&crc.to_be_bytes());
            let e = decode(&f).unwrap_err();
            assert!(e.message.starts_with("PNG: "), "{e}");
        }
    }
}
