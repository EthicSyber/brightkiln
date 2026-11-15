//! BMP files: reading every common variant and writing palette, 24-bit and 32-bit files.
//!
//! [`decode`] reads:
//! - the Windows headers from BITMAPINFOHEADER (40 bytes) through V2, V3, V4 and V5, and the OS/2 1.x (12 bytes)
//!   and 2.x (16 to 64 bytes) headers;
//! - 1, 2, 4 and 8-bit palette images (also RLE4 and RLE8), 16 and 32-bit images with the default layouts or
//!   with bit fields (masks of any width, alpha included), 24-bit images, and the PNG and JPEG data a BMP file can
//!   carry (read with [`png`] and [`jpeg`]);
//! - palettes of the size the header gives, or (when it gives none) of the room before the pixels, up to what
//!   the depth can index;
//! - bottom-up and top-down rows, the resolution (as [`Density`]), V5 embedded ICC profiles, and the V4/V5
//!   "sRGB" colour space (as [`ImageMeta::srgb_intent`]).
//!
//! What comes out: palette images are [`Mode::Indexed`] (an 8-bit palette that is exactly the 256-step grey ramp
//! gives [`Mode::Grey`]); 24-bit images and 16/32-bit images without alpha are 8-bit RGB; images with an alpha
//! mask are 8-bit RGBA; masks wider than 8 bits give 16-bit samples. Pixels an RLE image skips (with a delta or
//! an early end of line or bitmap) are transparent: the palette gains one transparent entry for them (or, with
//! 256 colours already, the image is RGBA). A 32-bit image without bit fields keeps no alpha (its fourth byte is
//! unused by the format's rules).
//!
//! Not read: OS/2 Huffman-coded and RLE24 files and 64-bit files; they give a [`Format`](super::ErrorKind::Format)
//! error.
//!
//! [`encode`] writes 1, 4 or 8-bit palette files (from indexed rasters with an opaque palette, and 8-bit grey as
//! a grey palette), 24-bit files (RGB) and 32-bit files with alpha (BITMAPV5HEADER with bit fields). Every 8-bit
//! sRGB grey, RGB, RGBA and opaque indexed raster is written exactly; other formats are converted to 8-bit sRGB.
//!
//! ```
//! use brightkiln::imaging::{bmp, PixelFormat, Raster};
//!
//! let mut img = Raster::new(5, 3, PixelFormat::RGBA8).unwrap();
//! img.fill([0.2, 0.4, 0.6, 1.0]);
//! img.set_pixel(4, 0, [1.0, 0.0, 0.0, 0.0]);
//! let file = bmp::encode(&img, &bmp::EncodeOptions::default()).unwrap();
//! assert!(file.starts_with(b"BM"));
//! let back = bmp::decode(&file, &bmp::DecodeOptions::default()).unwrap();
//! assert_eq!(back.raster, img);
//! assert_eq!(back.header.bits, 32);
//! ```

use super::meta::RenderingIntent;
use super::{
    jpeg, png, ConvertOptions, Density, DensityUnit, Depth, IccProfile, ImageMeta, ImagingError, Limits, Mode,
    PixelFormat, Raster,
};

/// How a BMP file's pixels are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BmpCompression {
    /// Plain pixels.
    Rgb,
    /// 8-bit run lengths.
    Rle8,
    /// 4-bit run lengths.
    Rle4,
    /// 16 or 32-bit pixels laid out by red, green and blue masks.
    Bitfields,
    /// Bit fields with an alpha mask too.
    AlphaBitfields,
    /// A JPEG file inside.
    Jpeg,
    /// A PNG file inside.
    Png,
}

/// A BMP file's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BmpHeader {
    /// The size of the information header in bytes (12, 16 to 64 for OS/2, 40, 52, 56, 108 or 124).
    pub header_size: u32,
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// Whether the first row in the file is the top one.
    pub top_down: bool,
    /// Bits per pixel (0 when PNG or JPEG data is inside).
    pub bits: u16,
    /// How the pixels are stored.
    pub compression: BmpCompression,
    /// The number of palette entries.
    pub palette_len: u32,
    /// The red, green, blue and alpha masks of 16 and 32-bit pixels (the defaults when the file gives none; 0
    /// otherwise).
    pub masks: [u32; 4],
    /// Where the pixels start in the file.
    pub data_offset: u32,
}

/// Options for reading BMP files.
///
/// ```
/// use brightkiln::imaging::bmp::DecodeOptions;
/// let o = DecodeOptions::default();
/// assert!(o.keep_metadata && !o.expand_palette && !o.strict && !o.allow_partial);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeOptions {
    /// Size limits for untrusted files.
    pub limits: Limits,
    /// Give palette images as 8-bit RGBA instead of indexed (default false).
    pub expand_palette: bool,
    /// Keep the ICC profile (default true; the resolution and colour space are small and always kept).
    pub keep_metadata: bool,
    /// Treat recoverable damage (pixel indices past the palette, run-length data without its end code, more
    /// palette entries than the depth allows) as errors instead of warnings (default false).
    pub strict: bool,
    /// Return an image whose data ends early with the missing rows zero (transparent for run-length data), plus a
    /// warning, instead of an error (default false).
    pub allow_partial: bool,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        DecodeOptions {
            limits: Limits::default(),
            expand_palette: false,
            keep_metadata: true,
            strict: false,
            allow_partial: false,
        }
    }
}

/// A decoded BMP file.
#[derive(Clone, Debug)]
pub struct Decoded {
    /// The pixels.
    pub raster: Raster,
    /// The metadata: density, ICC profile, sRGB intent (and, for PNG or JPEG data inside, theirs).
    pub meta: ImageMeta,
    /// The file's header.
    pub header: BmpHeader,
    /// Problems that were skipped, each with the byte where it was found.
    pub warnings: Vec<ImagingError>,
    /// Bytes after the pixels (and after an embedded profile stored behind them), ignored.
    pub trailing_bytes: u64,
}

/// Which kind of BMP file [`encode`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BmpBits {
    /// The smallest kind that holds the pixels exactly: a 1, 4 or 8-bit palette for indexed rasters with an
    /// opaque palette (by palette size) and for grey, 32 bits for anything with alpha, 24 bits otherwise.
    #[default]
    Auto,
    /// A palette file: needs an indexed raster with an opaque palette, or grey.
    Palette,
    /// 24-bit RGB (alpha is dropped).
    Rgb,
    /// 32-bit RGBA.
    Rgba,
}

/// Options for writing BMP files.
///
/// ```
/// use brightkiln::imaging::bmp::{BmpBits, EncodeOptions};
/// assert_eq!(EncodeOptions::default().bits, BmpBits::Auto);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct EncodeOptions {
    /// Which kind of file to write.
    pub bits: BmpBits,
}

const FILE_HEADER: usize = 14;
const CS_SRGB: u32 = 0x7352_4742; // 'sRGB'
const CS_WINDOWS: u32 = 0x5769_6E20; // 'Win '
const CS_EMBEDDED: u32 = 0x4D42_4544; // 'MBED'

struct Rd<'a>(&'a [u8]);

impl Rd<'_> {
    fn u16(&self, i: usize) -> u16 {
        u16::from_le_bytes([self.0[i], self.0[i + 1]])
    }
    fn u32(&self, i: usize) -> u32 {
        u32::from_le_bytes([self.0[i], self.0[i + 1], self.0[i + 2], self.0[i + 3]])
    }
    fn i32(&self, i: usize) -> i32 {
        self.u32(i) as i32
    }
}

fn err(msg: impl Into<String>, at: usize) -> ImagingError {
    ImagingError::format(msg).at(at as u64)
}

/// Everything read from the headers.
struct Parsed {
    header: BmpHeader,
    /// Palette entries as RGBA.
    palette: Vec<[u8; 4]>,
    /// The size of the pixel data the header gives (0 when it gives none).
    image_size: u32,
    density: Option<Density>,
    color_space: u32,
    intent: u32,
    /// The embedded profile's place in the file.
    profile: Option<(usize, usize)>,
    /// Warnings found while reading the headers.
    warnings: Vec<ImagingError>,
}

/// Reads a BMP file's header.
///
/// ```
/// use brightkiln::imaging::bmp;
/// let e = bmp::probe(b"BM\0\0").unwrap_err();
/// assert_eq!(e.to_string(), "BMP header ends early at byte 4");
/// ```
pub fn probe(bytes: &[u8]) -> Result<BmpHeader, ImagingError> {
    Ok(parse(bytes, false)?.header)
}

fn parse(bytes: &[u8], strict: bool) -> Result<Parsed, ImagingError> {
    if !bytes.starts_with(b"BM") {
        return Err(err("not a BMP file", 0));
    }
    let r = Rd(bytes);
    if bytes.len() < FILE_HEADER + 4 {
        return Err(err("BMP header ends early", bytes.len()));
    }
    let data_offset = r.u32(10);
    let hs = r.u32(14) as usize;
    if hs < 16 && hs != 12 {
        return Err(err(format!("BMP information header size {hs} is not supported"), 14));
    }
    if bytes.len() < FILE_HEADER + hs.min(124) {
        return Err(err("BMP header ends early", bytes.len()));
    }
    let b = FILE_HEADER;
    let os2_v2 = hs != 12 && hs < 40 || hs == 64;
    let mut warnings = Vec::new();
    let (width, height_raw, planes, bits);
    let mut comp_code = 0u32;
    let (mut image_size, mut xppm, mut yppm, mut clr_used) = (0u32, 0i32, 0i32, 0u32);
    if hs == 12 {
        width = r.u16(b + 4) as i64;
        height_raw = r.u16(b + 6) as i16 as i64;
        planes = r.u16(b + 8);
        bits = r.u16(b + 10);
    } else {
        width = r.i32(b + 4) as i64;
        height_raw = r.i32(b + 8) as i64;
        planes = r.u16(b + 12);
        bits = r.u16(b + 14);
        // shorter OS/2 2.x headers leave the rest zero
        let field = |i: usize| if i + 4 <= hs { r.u32(b + i) } else { 0 };
        comp_code = field(16);
        image_size = field(20);
        xppm = field(24) as i32;
        yppm = field(28) as i32;
        clr_used = field(32);
    }
    if planes != 1 {
        warnings.push(err(format!("BMP plane count is {planes}, not 1"), b + if hs == 12 { 8 } else { 12 }));
    }
    let comp_at = b + 16;
    let compression = match (comp_code, os2_v2) {
        (0, _) => BmpCompression::Rgb,
        (1, _) => BmpCompression::Rle8,
        (2, _) => BmpCompression::Rle4,
        (3, false) => BmpCompression::Bitfields,
        (3, true) => return Err(err("OS/2 Huffman-coded BMP files are not supported", comp_at)),
        (4, false) => BmpCompression::Jpeg,
        (4, true) => return Err(err("OS/2 RLE24 BMP files are not supported", comp_at)),
        (5, false) => BmpCompression::Png,
        (6, false) => BmpCompression::AlphaBitfields,
        (c, _) => return Err(err(format!("BMP compression {c} is not supported"), comp_at)),
    };
    if width <= 0 {
        return Err(err("BMP width is not positive", b + 4));
    }
    if height_raw == 0 {
        return Err(err("BMP height is zero", b + 8));
    }
    let top_down = height_raw < 0;
    let height = height_raw.unsigned_abs();
    if width > u32::MAX as i64 || height > u32::MAX as u64 {
        return Err(err("BMP size is too large", b + 4));
    }
    let bits_at = b + if hs == 12 { 10 } else { 14 };
    let ok = match compression {
        BmpCompression::Rgb => matches!(bits, 1 | 2 | 4 | 8 | 16 | 24 | 32),
        BmpCompression::Rle8 => bits == 8,
        BmpCompression::Rle4 => bits == 4,
        BmpCompression::Bitfields | BmpCompression::AlphaBitfields => matches!(bits, 16 | 32),
        BmpCompression::Jpeg | BmpCompression::Png => true,
    };
    if !ok {
        let what = if bits == 64 {
            "64-bit BMP files are not supported".to_string()
        } else {
            format!("BMP depth {bits} does not fit compression {comp_code}")
        };
        return Err(err(what, bits_at));
    }
    // masks
    let mut masks = [0u32; 4];
    let mut after = b + hs;
    match compression {
        BmpCompression::Bitfields | BmpCompression::AlphaBitfields => {
            let n = if compression == BmpCompression::AlphaBitfields { 4 } else { 3 };
            let at = if hs >= 52 && !os2_v2 {
                b + 40
            } else {
                after += 4 * n;
                b + hs
            };
            if bytes.len() < at + 4 * n {
                return Err(err("BMP bit fields end early", bytes.len()));
            }
            for (i, m) in masks.iter_mut().enumerate().take(n) {
                *m = r.u32(at + 4 * i);
            }
            if hs >= 56 && !os2_v2 {
                masks[3] = r.u32(b + 52);
            }
            for (i, &m) in masks.iter().enumerate() {
                let bad =
                    m != 0 && (m >> m.trailing_zeros()).count_ones() != 32 - (m >> m.trailing_zeros()).leading_zeros();
                if bad || (bits == 16 && m >> 16 != 0) {
                    return Err(err("BMP bit field mask is not one run of bits", at + 4 * i.min(n - 1)));
                }
            }
            let overlap = masks.iter().enumerate().any(|(i, &a)| masks[i + 1..].iter().any(|&b| a & b != 0));
            if overlap {
                return Err(err("BMP bit field masks overlap", at));
            }
        }
        BmpCompression::Rgb if bits == 16 => masks = [0x7C00, 0x03E0, 0x001F, 0],
        BmpCompression::Rgb if bits == 32 => masks = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0],
        _ => {}
    }
    // colour space, intent and profile (V4 and V5)
    let (mut color_space, mut intent, mut profile) = (0u32, 0u32, None);
    if hs >= 108 && !os2_v2 {
        color_space = r.u32(b + 56);
    }
    if hs >= 124 && !os2_v2 {
        intent = r.u32(b + 108);
        if color_space == CS_EMBEDDED {
            let (off, size) = (r.u32(b + 112) as usize, r.u32(b + 116) as usize);
            let start = b.checked_add(off).filter(|s| s.checked_add(size).is_some_and(|e| e <= bytes.len()));
            match start {
                Some(s) if size > 0 => profile = Some((s, size)),
                _ => warnings.push(err("BMP embedded colour profile lies outside the file", b + 112)),
            }
        }
    }
    // palette
    let mut palette = Vec::new();
    if bits <= 8 && bits > 0 {
        let max = 1u32 << bits;
        let entry = if hs == 12 { 3 } else { 4 };
        // with no count given, the palette fills the room before the pixels, up to what the depth can index
        let room = (data_offset as usize).saturating_sub(after) / entry;
        let mut n = if clr_used == 0 { max.min(room.max(1) as u32) } else { clr_used };
        if n > max {
            let e = err(format!("BMP palette has {n} entries, more than {bits} bits can index"), b + 32);
            if strict {
                return Err(e);
            }
            warnings.push(e);
            n = max;
        }
        let end = after + n as usize * entry;
        if end > bytes.len() {
            return Err(err("BMP palette ends early", bytes.len()));
        }
        palette = bytes[after..end].chunks(entry).map(|c| [c[2], c[1], c[0], 255]).collect();
    }
    let density =
        (xppm > 0 && yppm > 0).then_some(Density { x: xppm as u32, y: yppm as u32, unit: DensityUnit::Meter });
    let header = BmpHeader {
        header_size: hs as u32,
        width: width as u32,
        height: height as u32,
        top_down,
        bits,
        compression,
        palette_len: palette.len() as u32,
        masks,
        data_offset,
    };
    Ok(Parsed { header, palette, image_size, density, color_space, intent, profile, warnings })
}

/// Records a recoverable problem (an error when strict).
fn soft(strict: bool, warnings: &mut Vec<ImagingError>, e: ImagingError) -> Result<(), ImagingError> {
    if strict {
        return Err(e);
    }
    warnings.push(e);
    Ok(())
}

/// Reads a whole BMP file.
///
/// ```
/// use brightkiln::imaging::{bmp, ErrorKind};
/// let e = bmp::decode(b"not a bmp", &bmp::DecodeOptions::default()).unwrap_err();
/// assert_eq!(e.kind, ErrorKind::Format);
/// assert_eq!(e.to_string(), "not a BMP file at byte 0");
/// ```
pub fn decode(bytes: &[u8], opts: &DecodeOptions) -> Result<Decoded, ImagingError> {
    let p = parse(bytes, opts.strict)?;
    let h = p.header;
    let mut warnings = p.warnings;
    let data = h.data_offset as usize;
    if data > bytes.len() {
        return Err(err("BMP pixel data starts past the end of the file", 10));
    }
    let mut meta = ImageMeta { density: p.density, ..ImageMeta::default() };
    if p.color_space == CS_SRGB {
        meta.srgb_intent = Some(match p.intent {
            1 => RenderingIntent::Saturation,
            2 => RenderingIntent::RelativeColorimetric,
            8 => RenderingIntent::AbsoluteColorimetric,
            _ => RenderingIntent::Perceptual,
        });
    }
    if let (Some((s, n)), true) = (p.profile, opts.keep_metadata) {
        if n as u64 > opts.limits.max_metadata {
            soft(opts.strict, &mut warnings, err("BMP colour profile is larger than the limits allow", s))?;
        } else {
            meta.icc = Some(IccProfile { name: String::new(), data: bytes[s..s + n].to_vec() });
        }
    }
    let end_of = |e: usize| p.profile.map_or(e, |(s, n)| if s >= e { s + n } else { e }).max(e);
    if matches!(h.compression, BmpCompression::Jpeg | BmpCompression::Png) {
        let len = if p.image_size == 0 { bytes.len() - data } else { (p.image_size as usize).min(bytes.len() - data) };
        let inner = &bytes[data..data + len];
        let (raster, inner_meta, inner_warn) = if h.compression == BmpCompression::Png {
            let o = png::DecodeOptions {
                limits: opts.limits,
                expand_palette: opts.expand_palette,
                keep_metadata: opts.keep_metadata,
                strict: opts.strict,
                allow_partial: opts.allow_partial,
                ..png::DecodeOptions::default()
            };
            let d = png::decode(inner, &o).map_err(|e| shift(e, data))?;
            (d.raster, d.meta, d.warnings)
        } else {
            let o = jpeg::DecodeOptions {
                limits: opts.limits,
                keep_metadata: opts.keep_metadata,
                strict: opts.strict,
                allow_partial: opts.allow_partial,
                ..jpeg::DecodeOptions::default()
            };
            let d = jpeg::decode(inner, &o).map_err(|e| shift(e, data))?;
            (d.raster, d.meta, d.warnings)
        };
        warnings.extend(inner_warn.into_iter().map(|e| shift(e, data)));
        let meta = ImageMeta {
            density: meta.density.or(inner_meta.density),
            icc: meta.icc.or(inner_meta.icc.clone()),
            srgb_intent: meta.srgb_intent.or(inner_meta.srgb_intent),
            ..inner_meta
        };
        let trailing = (bytes.len() - end_of(data + len)) as u64;
        return Ok(Decoded { raster, meta, header: h, warnings, trailing_bytes: trailing });
    }
    opts.limits.check(h.width as u64, h.height as u64)?;
    let (raster, end) = match h.compression {
        BmpCompression::Rle8 | BmpCompression::Rle4 => rle(bytes, &h, p.palette, opts, &mut warnings)?,
        _ => plain(bytes, &h, p.palette, opts, &mut warnings)?,
    };
    let trailing = (bytes.len().saturating_sub(end_of(end))) as u64;
    Ok(Decoded { raster, meta, header: h, warnings, trailing_bytes: trailing })
}

/// An error from data inside the BMP file, placed in the BMP file.
fn shift(mut e: ImagingError, by: usize) -> ImagingError {
    if let Some(o) = e.offset.as_mut() {
        *o += by as u64;
    }
    e
}

/// The row stride of uncompressed data.
fn stride(h: &BmpHeader) -> usize {
    (h.width as usize * h.bits as usize).div_ceil(32) * 4
}

/// The output row of file row `i`.
fn out_y(h: &BmpHeader, i: u32) -> u32 {
    if h.top_down {
        i
    } else {
        h.height - 1 - i
    }
}

/// One channel of a bit-field pixel: shift, width and the depth it decodes to.
#[derive(Clone, Copy)]
struct Field {
    shift: u32,
    max: u32,
}

impl Field {
    fn new(mask: u32) -> Field {
        if mask == 0 {
            return Field { shift: 0, max: 0 };
        }
        let shift = mask.trailing_zeros();
        Field { shift, max: mask >> shift }
    }
    fn bits(self) -> u32 {
        32 - self.max.leading_zeros()
    }
    /// The value scaled to `top` (255 or 65535), rounded.
    #[inline]
    fn get(self, px: u32, top: u64) -> u64 {
        if self.max == 0 {
            return 0;
        }
        let v = ((px >> self.shift) & self.max) as u64;
        (v * top + self.max as u64 / 2) / self.max as u64
    }
}

/// Uncompressed pixels: the raster and the end of the pixel data in the file.
fn plain(
    bytes: &[u8],
    h: &BmpHeader,
    mut palette: Vec<[u8; 4]>,
    opts: &DecodeOptions,
    warnings: &mut Vec<ImagingError>,
) -> Result<(Raster, usize), ImagingError> {
    let data = h.data_offset as usize;
    let st = stride(h);
    let w = h.width as usize;
    let last_row = (w * h.bits as usize).div_ceil(8);
    let have = bytes.len() - data;
    let need = (h.height as usize - 1) * st + last_row;
    let rows_ok = if have >= need { h.height as usize } else { have / st };
    if rows_ok < h.height as usize && !opts.allow_partial {
        return Err(err("BMP pixel data ends early", bytes.len()));
    }
    let indexed = h.bits <= 8;
    let fields = h.masks.map(Field::new);
    let alpha = !indexed && fields[3].max != 0;
    let wide = !indexed && fields.iter().any(|f| f.bits() > 8);
    let fmt = if indexed {
        PixelFormat::new(Mode::Indexed, Depth::U8)
    } else {
        let mode = if alpha { Mode::Rgba } else { Mode::Rgb };
        PixelFormat::new(mode, if wide { Depth::U16 } else { Depth::U8 })
    };
    let mut raster = Raster::new(h.width, h.height, fmt)?;
    let ch = fmt.mode.channels();
    let mut row = vec![0u8; w * fmt.bytes_per_pixel()];
    let mut max_index = 0u8;
    let standard32 = h.bits == 32 && h.masks[..3] == [0x00FF_0000, 0x0000_FF00, 0x0000_00FF];
    for i in 0..rows_ok as u32 {
        let off = data + i as usize * st;
        let src = &bytes[off..(off + st).min(bytes.len())];
        match h.bits {
            1 | 2 | 4 => {
                let per = 8 / h.bits as usize;
                let m = (1u8 << h.bits) - 1;
                for (x, o) in row.iter_mut().enumerate() {
                    let byte = src[x / per];
                    let sh = 8 - h.bits as usize * (x % per + 1);
                    *o = (byte >> sh) & m;
                }
            }
            8 => row.copy_from_slice(&src[..w]),
            24 => {
                for (o, s) in row.chunks_mut(3).zip(src.chunks(3)) {
                    o.copy_from_slice(&[s[2], s[1], s[0]]);
                }
            }
            _ if standard32 && !wide => {
                for (x, s) in src[..w * 4].chunks(4).enumerate() {
                    let o = &mut row[x * ch..x * ch + ch];
                    o[..3].copy_from_slice(&[s[2], s[1], s[0]]);
                    if alpha {
                        o[3] = (Field::get(fields[3], u32::from_le_bytes([s[0], s[1], s[2], s[3]]), 255)) as u8;
                    }
                }
            }
            _ => {
                let bpp = h.bits as usize / 8;
                let top = if wide { 65535 } else { 255 };
                for x in 0..w {
                    let s = &src[x * bpp..x * bpp + bpp];
                    let px = if bpp == 2 {
                        u16::from_le_bytes([s[0], s[1]]) as u32
                    } else {
                        u32::from_le_bytes([s[0], s[1], s[2], s[3]])
                    };
                    for (c, f) in fields.iter().enumerate().take(ch) {
                        let v = f.get(px, top);
                        if wide {
                            row[(x * ch + c) * 2..(x * ch + c) * 2 + 2].copy_from_slice(&(v as u16).to_ne_bytes());
                        } else {
                            row[x * ch + c] = v as u8;
                        }
                    }
                }
            }
        }
        if indexed {
            max_index = max_index.max(row.iter().copied().max().unwrap_or(0));
        }
        raster.put_row(0, out_y(h, i), &row);
    }
    if rows_ok < h.height as usize {
        warnings.push(err("BMP pixel data ends early", bytes.len()));
    }
    if indexed {
        if max_index as usize >= palette.len() {
            let e = err("BMP pixel index is past the end of the palette", data);
            soft(opts.strict, warnings, e)?;
            palette.resize(max_index as usize + 1, [0, 0, 0, 255]);
        }
        if palette.is_empty() {
            palette.push([0, 0, 0, 255]);
        }
        raster = finish_indexed(raster, palette, opts)?;
    }
    let end = (data + h.height as usize * st).min(bytes.len());
    Ok((raster, end))
}

/// The 256-step grey ramp check and palette expansion for palette images.
fn finish_indexed(raster: Raster, palette: Vec<[u8; 4]>, opts: &DecodeOptions) -> Result<Raster, ImagingError> {
    let grey = palette.len() == 256 && palette.iter().enumerate().all(|(i, p)| *p == [i as u8, i as u8, i as u8, 255]);
    let mut raster = raster;
    if grey {
        let bytes = raster.to_bytes();
        return Raster::from_bytes(raster.width(), raster.height(), PixelFormat::GREY8, &bytes);
    }
    raster.set_palette(palette)?;
    if opts.expand_palette {
        return raster.convert(PixelFormat::RGBA8, &ConvertOptions::default());
    }
    Ok(raster)
}

/// Run-length pixels: the raster and the end of the data used.
fn rle(
    bytes: &[u8],
    h: &BmpHeader,
    mut palette: Vec<[u8; 4]>,
    opts: &DecodeOptions,
    warnings: &mut Vec<ImagingError>,
) -> Result<(Raster, usize), ImagingError> {
    const SKIP: u16 = 0x100;
    let (w, ht) = (h.width as usize, h.height as usize);
    let n = w.checked_mul(ht).ok_or_else(|| ImagingError::limit("BMP image is too large"))?;
    let mut idx = vec![SKIP; n];
    let four = h.compression == BmpCompression::Rle4;
    let mut i = h.data_offset as usize;
    let (mut x, mut row) = (0usize, 0usize);
    let mut ended = false;
    let mut short = false;
    let put = |x: usize, row: usize, v: u8, idx: &mut [u16]| {
        if x < w && row < ht {
            idx[row * w + x] = v as u16;
        }
    };
    while row < ht {
        if i + 2 > bytes.len() {
            short = true;
            break;
        }
        let (a, b) = (bytes[i], bytes[i + 1]);
        i += 2;
        if a > 0 {
            for k in 0..a as usize {
                let v = if four {
                    if k.is_multiple_of(2) {
                        b >> 4
                    } else {
                        b & 15
                    }
                } else {
                    b
                };
                put(x + k, row, v, &mut idx);
            }
            x += a as usize;
            continue;
        }
        match b {
            0 => {
                x = 0;
                row += 1;
            }
            1 => {
                ended = true;
                break;
            }
            2 => {
                if i + 2 > bytes.len() {
                    short = true;
                    break;
                }
                x += bytes[i] as usize;
                row += bytes[i + 1] as usize;
                i += 2;
            }
            count => {
                let len = if four { (count as usize).div_ceil(2) } else { count as usize };
                let padded = len.div_ceil(2) * 2;
                if i + len > bytes.len() {
                    short = true;
                    break;
                }
                for k in 0..count as usize {
                    let byte = bytes[i + if four { k / 2 } else { k }];
                    let v = if four {
                        if k.is_multiple_of(2) {
                            byte >> 4
                        } else {
                            byte & 15
                        }
                    } else {
                        byte
                    };
                    put(x + k, row, v, &mut idx);
                }
                x += count as usize;
                i = (i + padded).min(bytes.len());
            }
        }
    }
    if short {
        let e = err("BMP run-length data ends early", bytes.len());
        if !opts.allow_partial {
            return Err(e);
        }
        warnings.push(e);
    } else if !ended && row >= ht {
        // the rows are full; a missing end-of-bitmap code is harmless unless strict
        if !(i + 2 <= bytes.len() && bytes[i] == 0 && bytes[i + 1] == 1) {
            soft(opts.strict, warnings, err("BMP run-length data has no end-of-bitmap code", i))?;
        } else {
            i += 2;
        }
    }
    let max = idx.iter().filter(|&&v| v != SKIP).copied().max().unwrap_or(0) as usize;
    if max >= palette.len() && idx.iter().any(|&v| v != SKIP) {
        soft(opts.strict, warnings, err("BMP pixel index is past the end of the palette", h.data_offset as usize))?;
        palette.resize(max + 1, [0, 0, 0, 255]);
    }
    let skipped = idx.contains(&SKIP);
    let transparent = if skipped && palette.len() < 256 {
        palette.push([0, 0, 0, 0]);
        Some((palette.len() - 1) as u8)
    } else {
        None
    };
    let mut out = Raster::new(h.width, h.height, PixelFormat::new(Mode::Indexed, Depth::U8))?;
    if skipped && transparent.is_none() {
        // 256 colours and skipped pixels: RGBA
        let mut rgba = Raster::new(h.width, h.height, PixelFormat::RGBA8)?;
        let mut line = vec![0u8; w * 4];
        for r in 0..ht {
            for (xx, o) in line.chunks_mut(4).enumerate() {
                let v = idx[r * w + xx];
                o.copy_from_slice(&if v == SKIP { [0; 4] } else { palette[v as usize] });
            }
            rgba.put_row(0, out_y(h, r as u32), &line);
        }
        return Ok((rgba, i));
    }
    let mut line = vec![0u8; w];
    for r in 0..ht {
        for (xx, o) in line.iter_mut().enumerate() {
            let v = idx[r * w + xx];
            *o = if v == SKIP { transparent.unwrap_or(0) } else { v as u8 };
        }
        out.put_row(0, out_y(h, r as u32), &line);
    }
    if palette.is_empty() {
        palette.push([0, 0, 0, 255]);
    }
    if skipped {
        out.set_palette(palette)?;
        if opts.expand_palette {
            out = out.convert(PixelFormat::RGBA8, &ConvertOptions::default())?;
        }
        return Ok((out, i));
    }
    Ok((finish_indexed(out, palette, opts)?, i))
}

/// Writes a BMP file.
///
/// ```
/// use brightkiln::imaging::{bmp, PixelFormat, Raster};
///
/// let mut img = Raster::new(4, 2, PixelFormat::GREY8).unwrap();
/// img.set_pixel(1, 1, [0.5, 0.5, 0.5, 1.0]);
/// let file = bmp::encode(&img, &Default::default()).unwrap();
/// let back = bmp::decode(&file, &Default::default()).unwrap();
/// assert_eq!(back.header.bits, 8);
/// assert_eq!(back.raster, img); // the grey ramp palette reads back as grey
/// ```
pub fn encode(r: &Raster, opts: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    encode_with(r, &ImageMeta::default(), opts)
}

/// Writes a BMP file with metadata: the density, the ICC profile (in a V5 header) and the sRGB intent.
///
/// ```
/// use brightkiln::imaging::{bmp, Density, DensityUnit, ImageMeta, PixelFormat, Raster};
///
/// let img = Raster::new(2, 2, PixelFormat::RGB8).unwrap();
/// let meta = ImageMeta { density: Some(Density { x: 2835, y: 2835, unit: DensityUnit::Meter }), ..ImageMeta::default() };
/// let file = bmp::encode_with(&img, &meta, &Default::default()).unwrap();
/// assert_eq!(bmp::decode(&file, &Default::default()).unwrap().meta.density, meta.density);
/// ```
pub fn encode_with(r: &Raster, meta: &ImageMeta, opts: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    let fmt = r.format();
    let opaque_palette = fmt.mode == Mode::Indexed && r.palette().iter().all(|p| p[3] == 255);
    let grey8 = fmt == PixelFormat::GREY8;
    let has_alpha = fmt.mode.has_alpha() || (fmt.mode == Mode::Indexed && !opaque_palette);
    let kind = match opts.bits {
        BmpBits::Auto if opaque_palette || fmt.mode == Mode::Grey => BmpBits::Palette,
        BmpBits::Auto if has_alpha => BmpBits::Rgba,
        BmpBits::Auto => BmpBits::Rgb,
        k => k,
    };
    let (src, palette, bits): (Raster, Vec<[u8; 4]>, u16) = match kind {
        BmpBits::Palette => {
            if opaque_palette {
                let n = r.palette().len();
                let bits = if n <= 2 {
                    1
                } else if n <= 16 {
                    4
                } else {
                    8
                };
                (r.clone(), r.palette().to_vec(), bits)
            } else if fmt.mode == Mode::Grey {
                let g = if grey8 { r.clone() } else { r.convert(PixelFormat::GREY8, &ConvertOptions::default())? };
                (g, (0..=255u8).map(|i| [i, i, i, 255]).collect(), 8)
            } else {
                return Err(ImagingError::invalid(
                    "BMP palette files need an indexed raster with an opaque palette, or grey (quantize first)",
                ));
            }
        }
        BmpBits::Rgb => (to8(r, PixelFormat::RGB8)?, Vec::new(), 24),
        _ => (to8(r, PixelFormat::RGBA8)?, Vec::new(), 32),
    };
    let (w, h) = (src.width() as usize, src.height() as usize);
    let v5 = bits == 32 || meta.icc.is_some() || meta.srgb_intent.is_some();
    let hs: usize = if v5 { 124 } else { 40 };
    let pal_bytes = palette.len() * 4;
    let st = (w * bits as usize).div_ceil(32) * 4;
    let image = st.checked_mul(h).ok_or_else(|| ImagingError::limit("BMP image is too large"))?;
    let data = FILE_HEADER + hs + pal_bytes;
    let icc = meta.icc.as_ref().map(|p| p.data.as_slice()).unwrap_or(&[]);
    let total = data + image + icc.len();
    if total > u32::MAX as usize {
        return Err(ImagingError::limit("BMP file would be larger than 4 GiB"));
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(data as u32).to_le_bytes());
    let ppm = |d: Density| -> (u32, u32) {
        match d.unit {
            DensityUnit::Meter => (d.x, d.y),
            DensityUnit::Inch => ((d.x as f64 / 0.0254).round() as u32, (d.y as f64 / 0.0254).round() as u32),
            DensityUnit::Unknown => (0, 0),
        }
    };
    let (xp, yp) = meta.density.map(ppm).unwrap_or((0, 0));
    let comp: u32 = if bits == 32 { 3 } else { 0 };
    for v in [hs as u32, w as u32, h as u32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    for v in [comp, image as u32, xp, yp, palette.len() as u32, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    if v5 {
        let masks: [u32; 4] = if bits == 32 { [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000] } else { [0; 4] };
        for m in masks {
            out.extend_from_slice(&m.to_le_bytes());
        }
        let cs = if !icc.is_empty() {
            CS_EMBEDDED
        } else if meta.srgb_intent.is_some() {
            CS_SRGB
        } else {
            CS_WINDOWS
        };
        out.extend_from_slice(&cs.to_le_bytes());
        out.extend_from_slice(&[0; 36 + 12]); // endpoints and gamma
        let intent = match meta.srgb_intent {
            Some(RenderingIntent::Saturation) => 1,
            Some(RenderingIntent::RelativeColorimetric) => 2,
            Some(RenderingIntent::AbsoluteColorimetric) => 8,
            _ => 4,
        };
        let (poff, psize) = if icc.is_empty() { (0, 0) } else { ((hs + pal_bytes + image) as u32, icc.len() as u32) };
        for v in [intent, poff, psize, 0u32] {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    for p in &palette {
        out.extend_from_slice(&[p[2], p[1], p[0], 0]);
    }
    let bpp = src.format().bytes_per_pixel();
    let mut line = vec![0u8; w * bpp];
    let mut packed = vec![0u8; st];
    for y in (0..h).rev() {
        src.raw_row(0, y as u32, &mut line);
        packed.fill(0);
        match bits {
            1 | 4 => {
                let per = 8 / bits as usize;
                for (x, &v) in line.iter().enumerate() {
                    packed[x / per] |= v << (8 - bits as usize * (x % per + 1));
                }
            }
            8 => packed[..w].copy_from_slice(&line),
            24 => {
                for (o, s) in packed.chunks_mut(3).zip(line.chunks(3)) {
                    o.copy_from_slice(&[s[2], s[1], s[0]]);
                }
            }
            _ => {
                for (o, s) in packed.chunks_mut(4).zip(line.chunks(4)) {
                    o.copy_from_slice(&[s[2], s[1], s[0], s[3]]);
                }
            }
        }
        out.extend_from_slice(&packed);
    }
    out.extend_from_slice(icc);
    Ok(out)
}

/// The raster as 8-bit sRGB in `fmt` (unchanged when it already is).
fn to8(r: &Raster, fmt: PixelFormat) -> Result<Raster, ImagingError> {
    if r.format() == fmt {
        return Ok(r.clone());
    }
    r.convert(fmt, &ConvertOptions::default())
}
