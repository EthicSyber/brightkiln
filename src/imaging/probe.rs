//! Reading an image file's size and kind from its header, without decoding the pixels.

use super::{bmp, gif, jpeg, png, pnm, qoi, tiff, webp, Format, ImagingError};

/// What [`probe`] finds in an image file's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Probe {
    /// The file's format.
    pub format: Format,
    /// The stored width (before any EXIF orientation is applied).
    pub width: u32,
    /// The stored height.
    pub height: u32,
    /// Bytes per pixel of the decoded image, as an upper bound for the default options (indexed images count one;
    /// GIF counts four, as a frame may be placed on an RGBA canvas).
    pub bytes_per_pixel: u8,
    /// Whether the file holds an animation.
    pub animated: bool,
    /// The number of frames when the header says (GIF and animated WebP; `None` for others).
    pub frames: Option<u32>,
}

impl Probe {
    /// The decoded size of one image (one frame) in bytes, by [`Probe::bytes_per_pixel`].
    pub fn decoded_bytes(&self) -> u64 {
        self.width as u64 * self.height as u64 * self.bytes_per_pixel as u64
    }
}

fn sample_bytes(bits: u32) -> u32 {
    match bits {
        0..=8 => 1,
        9..=16 => 2,
        _ => 4,
    }
}

fn dim(v: u64) -> Result<u32, ImagingError> {
    u32::try_from(v).map_err(|_| ImagingError::limit("the image is too large"))
}

/// Reads an image file's format, size and kind from its header alone (the pixels are not decoded; a GIF file's
/// blocks are walked to count its frames). The bytes may stop after the header.
///
/// ```
/// use brightkiln::imaging::{self, Format, PixelFormat, Raster};
///
/// let png = imaging::png::encode(&Raster::new(300, 200, PixelFormat::RGBA8).unwrap(), &Default::default()).unwrap();
/// let p = imaging::probe(&png[..40]).unwrap();
/// assert_eq!((p.format, p.width, p.height, p.animated), (Format::Png, 300, 200, false));
/// assert!(imaging::probe(b"nothing here").is_err());
/// ```
pub fn probe(bytes: &[u8]) -> Result<Probe, ImagingError> {
    let Some(format) = Format::detect(bytes) else {
        return Err(ImagingError::format("not an image file of a known format").at(0));
    };
    let still = |width, height, bpp: u32| Probe {
        format,
        width,
        height,
        bytes_per_pixel: bpp.min(255) as u8,
        animated: false,
        frames: None,
    };
    Ok(match format {
        Format::Png => {
            let h = png::probe(bytes)?;
            let n = h.color_type.channels() as u32 * sample_bytes(h.bit_depth as u32);
            Probe { animated: h.animated, ..still(h.width, h.height, n) }
        }
        Format::Jpeg => {
            let h = jpeg::probe(bytes)?;
            let ch = match h.color {
                jpeg::JpegColor::Grey => 1,
                jpeg::JpegColor::Cmyk | jpeg::JpegColor::Ycck => 4,
                _ => 3,
            };
            still(h.width, h.height, ch * sample_bytes(h.precision as u32))
        }
        Format::Gif => {
            let h = gif::header(bytes)?;
            Probe { animated: h.frames > 1, frames: Some(h.frames), ..still(h.width, h.height, 4) }
        }
        Format::WebP => {
            let h = webp::probe(bytes)?;
            let frames = h.animated.then_some(h.frames);
            let n = if h.alpha || h.animated { 4 } else { 3 };
            Probe { animated: h.animated, frames, ..still(h.width, h.height, n) }
        }
        Format::Tiff => {
            let h = tiff::probe(bytes)?;
            let n = match h.photometric {
                tiff::Photometric::Palette => 1,
                tiff::Photometric::YCbCr | tiff::Photometric::CieLab => {
                    3 + (h.samples_per_pixel as u32).saturating_sub(3)
                }
                _ => h.samples_per_pixel as u32,
            };
            still(h.width, h.height, n.max(1) * sample_bytes(h.bits_per_sample as u32))
        }
        Format::Bmp => {
            let h = bmp::probe(bytes)?;
            let n = match h.bits {
                0..=8 => 1,
                24 => 3,
                _ => 4,
            };
            still(h.width, h.height, n)
        }
        Format::Qoi => {
            let h = qoi::probe(bytes)?;
            still(h.width, h.height, h.channels as u32)
        }
        Format::Psd => {
            let (w, h, n) = super::psd::probe(bytes)?;
            still(w, h, n)
        }
        Format::Pnm => {
            let (w, h, ch, b) = pnm::header(bytes)?;
            still(dim(w)?, dim(h)?, (ch * b) as u32)
        }
    })
}
