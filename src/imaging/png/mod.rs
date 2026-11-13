//! PNG files: every colour type and bit depth, interlaced or not, with their metadata.
//!
//! [`decode`] reads a whole file, [`decode_reader`] reads from any [`Read`], and [`PngDecoder`]
//! takes the file in pieces of any size (the compressed image data is never held whole: it is decompressed row by
//! row as it arrives). [`probe`] reads only the header.
//!
//! Pixels come out as a [`Raster`]: grey, grey + alpha, RGB, RGBA or indexed at 8 or 16 bits (bit depths 1, 2 and
//! 4 are scaled to 8 bits exactly; a transparent colour key becomes an alpha channel). Metadata comes out as an
//! [`ImageMeta`]. Damage in a part of the file that only adds information (a bad text chunk, data after the end) is
//! reported in [`Decoded::warnings`] and skipped, unless [`DecodeOptions::strict`] is set; damage to the image
//! itself is always an error. Every error and warning gives the byte where it was found.
//!
//! [`encode`], [`encode_with`] (with metadata) and [`encode_to`] (into any [`Write`]) write files: by default in
//! the smallest lossless form (see [`EncodeOptions::reduce`]), with adaptive row filters and DEFLATE
//! level 3. The output is the same, byte for byte, for the same raster and options on every machine.
//!
//! ```
//! use brightkiln::imaging::{png, Mode, Raster};
//! use brightkiln::{Color, Surface};
//!
//! let mut s = Surface::new(4, 3);
//! s.fill(Color::new(200, 100, 50, 255));
//! // `reduce: false` keeps RGBA; by default a one-colour image would be written with a palette
//! let o = png::EncodeOptions { reduce: false, ..png::EncodeOptions::default() };
//! let file = png::encode(&Raster::from_surface(&s).unwrap(), &o).unwrap();
//!
//! let header = png::probe(&file).unwrap();
//! assert_eq!((header.width, header.height), (4, 3));
//!
//! let d = png::decode(&file, &png::DecodeOptions::default()).unwrap();
//! assert!(d.warnings.is_empty());
//! assert_eq!(d.raster.format().mode, Mode::Rgba);
//! assert_eq!(d.raster.to_bytes(), s.as_bytes());
//! ```

mod decode;
mod encode;
mod encode_meta;
mod filter;

pub use decode::PngDecoder;
pub use encode::{Compression, EncodeOptions, Filter, OutputDepth};

use super::{ImageMeta, ImagingError, Limits, Raster};
use std::io::{Read, Write};

/// The eight bytes every PNG file starts with.
pub(crate) const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

/// How a PNG file stores its pixels.
///
/// ```
/// use brightkiln::imaging::png::ColorType;
/// assert_eq!(ColorType::from_code(6), Some(ColorType::Rgba));
/// assert_eq!(ColorType::Rgba.code(), 6);
/// assert!(ColorType::Indexed.allows_depth(4));
/// assert!(!ColorType::Rgb.allows_depth(4));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorType {
    /// 0: grey (bit depths 1, 2, 4, 8, 16).
    Grey,
    /// 2: RGB (8, 16).
    Rgb,
    /// 3: palette indices (1, 2, 4, 8).
    Indexed,
    /// 4: grey and alpha (8, 16).
    GreyAlpha,
    /// 6: RGBA (8, 16).
    Rgba,
}

impl ColorType {
    /// The colour type for its number in the file.
    pub fn from_code(c: u8) -> Option<ColorType> {
        Some(match c {
            0 => ColorType::Grey,
            2 => ColorType::Rgb,
            3 => ColorType::Indexed,
            4 => ColorType::GreyAlpha,
            6 => ColorType::Rgba,
            _ => return None,
        })
    }

    /// Its number in the file.
    pub fn code(self) -> u8 {
        match self {
            ColorType::Grey => 0,
            ColorType::Rgb => 2,
            ColorType::Indexed => 3,
            ColorType::GreyAlpha => 4,
            ColorType::Rgba => 6,
        }
    }

    /// Samples per pixel in the file.
    pub fn channels(self) -> usize {
        match self {
            ColorType::Grey | ColorType::Indexed => 1,
            ColorType::GreyAlpha => 2,
            ColorType::Rgb => 3,
            ColorType::Rgba => 4,
        }
    }

    /// Whether `depth` bits per sample is allowed for this colour type.
    pub fn allows_depth(self, depth: u8) -> bool {
        match self {
            ColorType::Grey => matches!(depth, 1 | 2 | 4 | 8 | 16),
            ColorType::Indexed => matches!(depth, 1 | 2 | 4 | 8),
            _ => matches!(depth, 8 | 16),
        }
    }
}

/// What a PNG file's header says.
///
/// ```
/// use brightkiln::imaging::png::{ColorType, PngHeader};
/// let h = PngHeader { width: 1, height: 1, color_type: ColorType::Grey, bit_depth: 1, interlaced: false,
///                     animated: false };
/// assert_eq!(h.color_type.channels(), 1);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PngHeader {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// How pixels are stored.
    pub color_type: ColorType,
    /// Bits per sample (1, 2, 4, 8 or 16).
    pub bit_depth: u8,
    /// Whether rows are stored in seven interlaced passes (Adam7).
    pub interlaced: bool,
    /// Whether the file is an animated PNG (only its default image is read).
    pub animated: bool,
}

/// Options for reading PNG files.
///
/// ```
/// use brightkiln::imaging::png::DecodeOptions;
/// let o = DecodeOptions { strict: true, ..DecodeOptions::default() };
/// assert!(o.apply_orientation && o.keep_metadata && !o.expand_palette && !o.allow_partial);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeOptions {
    /// Size limits for untrusted files.
    pub limits: Limits,
    /// Turn the image as its EXIF orientation says (default true).
    pub apply_orientation: bool,
    /// Give palette images as 8-bit RGBA instead of indexed (default false).
    pub expand_palette: bool,
    /// Keep text, ICC profiles, EXIF and unknown chunks (default true). Colour tags, density, time, significant bits
    /// and background are small and always kept.
    pub keep_metadata: bool,
    /// Treat damage outside the image (bad ancillary chunks, misplaced or repeated ones, data after the end, a
    /// missing end) as errors instead of warnings (default false).
    pub strict: bool,
    /// Return an image whose data ends early with the missing rows zero, plus a warning, instead of an error
    /// (default false).
    pub allow_partial: bool,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        DecodeOptions {
            limits: Limits::default(),
            apply_orientation: true,
            expand_palette: false,
            keep_metadata: true,
            strict: false,
            allow_partial: false,
        }
    }
}

/// A decoded PNG file.
///
/// ```
/// use brightkiln::imaging::png;
/// use brightkiln::Surface;
///
/// let mut file = brightkiln::imageio::encode_png(&Surface::new(2, 2)).unwrap();
/// file.extend_from_slice(b"junk");
/// let d = png::decode(&file, &png::DecodeOptions::default()).unwrap();
/// assert_eq!(d.trailing_bytes, 4);
/// assert_eq!(d.warnings[0].message, "data after the IEND chunk");
/// ```
#[derive(Clone, Debug)]
pub struct Decoded {
    /// The pixels (turned by the EXIF orientation unless that was turned off).
    pub raster: Raster,
    /// The metadata.
    pub meta: ImageMeta,
    /// The file's header (its width and height are as stored, before any orientation).
    pub header: PngHeader,
    /// Problems that were skipped, each with the byte where it was found.
    pub warnings: Vec<ImagingError>,
    /// Bytes after the end of the file (after IEND), ignored.
    pub trailing_bytes: u64,
}

/// Reads a whole PNG file.
///
/// ```
/// use brightkiln::imaging::{png, ErrorKind};
/// let e = png::decode(b"not a png", &png::DecodeOptions::default()).unwrap_err();
/// assert_eq!(e.kind, ErrorKind::Format);
/// assert_eq!(e.to_string(), "not a PNG file at byte 0");
/// ```
pub fn decode(bytes: &[u8], opts: &DecodeOptions) -> Result<Decoded, ImagingError> {
    let mut d = PngDecoder::new(opts);
    d.feed(bytes)?;
    d.finish()
}

/// Reads a PNG file from `r` (in pieces of 64 KiB) up to its end.
///
/// ```
/// use brightkiln::imaging::png;
/// use brightkiln::Surface;
///
/// let file = brightkiln::imageio::encode_png(&Surface::new(5, 5)).unwrap();
/// let d = png::decode_reader(std::io::Cursor::new(file), &png::DecodeOptions::default()).unwrap();
/// assert_eq!(d.raster.width(), 5);
/// ```
pub fn decode_reader(mut r: impl Read, opts: &DecodeOptions) -> Result<Decoded, ImagingError> {
    let mut d = PngDecoder::new(opts);
    let mut buf = vec![0u8; 64 << 10];
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => d.feed(&buf[..n])?,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(ImagingError::new(super::ErrorKind::Io, e.to_string())),
        }
    }
    d.finish()
}

/// Reads only the header of a PNG file (up to its first image data), checking the IHDR chunk's CRC. Says whether
/// the file is animated when the animation chunk comes before the image data, as it must.
///
/// ```
/// use brightkiln::imaging::png::{self, ColorType, EncodeOptions};
/// use brightkiln::imaging::Raster;
/// use brightkiln::Surface;
///
/// let o = EncodeOptions { reduce: false, ..EncodeOptions::default() };
/// let file = png::encode(&Raster::from_surface(&Surface::new(640, 480)).unwrap(), &o).unwrap();
/// let h = png::probe(&file).unwrap();
/// assert_eq!((h.width, h.height, h.color_type, h.bit_depth), (640, 480, ColorType::Rgba, 8));
/// ```
pub fn probe(bytes: &[u8]) -> Result<PngHeader, ImagingError> {
    if !bytes.starts_with(&PNG_SIGNATURE) {
        return Err(ImagingError::format("not a PNG file").at(0));
    }
    let mut pos = 8usize;
    let mut header: Option<PngHeader> = None;
    let mut animated = false;
    while pos + 8 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]) as usize;
        let name = [bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]];
        if header.is_none() {
            if &name != b"IHDR" {
                return Err(ImagingError::format("the first chunk is not IHDR").at(pos as u64));
            }
            let body = bytes
                .get(pos + 8..pos + 12 + len.min(13))
                .filter(|_| len == 13)
                .ok_or_else(|| ImagingError::format("file ends inside chunk IHDR").at(bytes.len() as u64))?;
            let crc = crate::compress::crc32_update(0, &bytes[pos + 4..pos + 21]);
            if body[13..17] != crc.to_be_bytes() {
                return Err(ImagingError::format("bad CRC in chunk IHDR").at(pos as u64));
            }
            header = Some(decode::parse_ihdr(&body[..13]).map_err(|m| ImagingError::format(m).at(pos as u64))?);
        } else if &name == b"acTL" {
            animated = true;
        } else if &name == b"IDAT" {
            break;
        }
        pos = match pos.checked_add(12 + len) {
            Some(p) => p,
            None => break,
        };
    }
    let mut h = header.ok_or_else(|| ImagingError::format("file ends before the IHDR chunk").at(bytes.len() as u64))?;
    h.animated = animated;
    Ok(h)
}

/// Writes `r` as a PNG file. Ink ([`Mode::Cmyk`](super::Mode::Cmyk)) rasters are written as RGB.
///
/// ```
/// use brightkiln::imaging::{png, Mode, PixelFormat, Raster};
///
/// let mut r = Raster::new(8, 4, PixelFormat::RGBA8).unwrap();
/// r.fill([1.0, 1.0, 1.0, 1.0]);
/// let file = png::encode(&r, &png::EncodeOptions::default()).unwrap();
///
/// // opaque white is written as 1-bit grey and comes back as 8-bit grey
/// let h = png::probe(&file).unwrap();
/// assert_eq!((h.color_type, h.bit_depth), (png::ColorType::Grey, 1));
/// let back = png::decode(&file, &png::DecodeOptions::default()).unwrap().raster;
/// assert_eq!(back.format().mode, Mode::Grey);
/// assert_eq!(back.get_pixel(3, 2), r.get_pixel(3, 2));
/// ```
pub fn encode(r: &Raster, opts: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    encode_with(r, &ImageMeta::default(), opts)
}

/// Writes `r` as a PNG file with the metadata in `meta`.
///
/// Chunks go in a fixed order: colour information (cHRM, gAMA, iCCP or sRGB) and sBIT, unknown chunks placed
/// [`ChunkPlace::BeforePlte`](super::ChunkPlace::BeforePlte), the palette and transparency, bKGD, pHYs, eXIf, tIME,
/// text in the order given, unknown chunks placed before the image data, the image data, then unknown chunks placed
/// after it. Without a palette, chunks placed between the palette and the image data are read back as placed
/// before the palette. The rules:
///
/// - Colour: a linear raster gets a gamma of 1.0 (when [`EncodeOptions::write_color_tag`] is set or the metadata
///   says so), and the metadata's sRGB, ICC profile and other gamma are left out, since they would contradict it.
///   An sRGB raster gets the metadata's own gamma, ICC profile and sRGB intent (the intent wins over a profile, as a
///   file may not hold both; a gamma of 1.0 alone is left out), or an sRGB chunk when it has none and
///   `write_color_tag` is set. Chromaticities are written as they are.
/// - Significant bits are written for the colour type chosen (grey takes the largest of red, green and blue), cut
///   to the bit depth written; a missing alpha value becomes the full depth; left out when a value needed is 0.
/// - The background colour is on the sample scale of the raster given (0..=65535 for 16-bit and float rasters,
///   0..=255 for 8-bit ones, a palette index for indexed ones). It is written in the colour type chosen, exactly:
///   left out when it cannot be (a colour that is not grey for grey output, a colour not in the palette, a value
///   between the steps of a low bit depth, or a 16-bit value that does not fit 8 bits unless the depth was lowered
///   by [`EncodeOptions::depth`], which rounds it). An indexed raster's palette keeps the background's entry.
/// - Orientation other than [`Orientation::Normal`](super::Orientation::Normal) is written into the EXIF data's
///   orientation tag; without EXIF data, a small block holding only that tag is made; EXIF data without the tag
///   keeps no orientation. EXIF data is otherwise written as it is.
/// - Text with a language, a translated key or [`TextKind::Utf8`](super::TextKind::Utf8) is written as
///   international (UTF-8) text and reads back as UTF-8; other text as Latin-1, compressed when asked. Keys and
///   ICC profile names must be 1 to 79 printable Latin-1 characters with no leading, trailing or double spaces;
///   text may not hold a zero character.
/// - Unknown chunks are written only when safe to copy, unless [`EncodeOptions::keep_unsafe_chunks`] is set; they
///   must not be critical or a chunk this module knows (animation chunks included).
/// - The modified time is written only when set.
///
/// ```
/// use brightkiln::imaging::{png, Density, DensityUnit, ImageMeta, PixelFormat, Raster, TextEntry};
///
/// let r = Raster::new(4, 4, PixelFormat::RGB8).unwrap();
/// let mut meta = ImageMeta::default();
/// meta.text.push(TextEntry::new("Title", "Kiln at dusk"));
/// meta.density = Some(Density { x: 2835, y: 2835, unit: DensityUnit::Meter });
/// let file = png::encode_with(&r, &meta, &png::EncodeOptions::default()).unwrap();
///
/// let back = png::decode(&file, &png::DecodeOptions::default()).unwrap().meta;
/// assert_eq!(back.text_value("Title"), Some("Kiln at dusk"));
/// assert_eq!(back.density, meta.density);
///
/// let mut bad = ImageMeta::default();
/// bad.text.push(TextEntry::new(" Title", "x"));
/// let e = png::encode_with(&r, &bad, &png::EncodeOptions::default()).unwrap_err();
/// assert!(e.to_string().starts_with("the text key ' Title' must be 1 to 79"));
/// ```
pub fn encode_with(r: &Raster, meta: &ImageMeta, opts: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    let mut out = Vec::new();
    encode::encode_into(&mut out, r, meta, opts)?;
    Ok(out)
}

/// Writes `r` with `meta` as a PNG file into `w`, chunk by chunk as they are made (with
/// [`Compression::Small`], once the smallest file has been found), and returns the number of bytes written.
///
/// ```
/// use brightkiln::imaging::{png, ImageMeta, PixelFormat, Raster};
///
/// let r = Raster::new(16, 16, PixelFormat::GREY16).unwrap();
/// let mut file = Vec::new();
/// let n = png::encode_to(&mut file, &r, &ImageMeta::default(), &png::EncodeOptions::default()).unwrap();
/// assert_eq!(n, file.len() as u64);
/// ```
pub fn encode_to(w: impl Write, r: &Raster, meta: &ImageMeta, opts: &EncodeOptions) -> Result<u64, ImagingError> {
    encode::encode_into(w, r, meta, opts)
}
