//! WebP files: reading lossless (VP8L) images, still and animated, with their metadata.
//!
//! [`decode`] reads:
//! - simple lossless files (a `VP8L` chunk) and extended files (`VP8X`) holding one; every VP8L feature (the
//!   predictor, colour, subtract-green and colour-indexing transforms, simple and normal prefix codes, the colour
//!   cache, LZ77 back-references with the short distance codes, the meta prefix-code image);
//! - animated files (`ANMF` frames), as their first frame placed on the canvas (transparent elsewhere), with a
//!   warning; the other frames are not read;
//! - from extended files: the `ICCP` profile into [`ImageMeta::icc`], `EXIF` into [`ImageMeta::exif`] (an
//!   `Exif\0\0` prefix, which some writers add, is dropped), its orientation applied as for JPEG when
//!   [`DecodeOptions::apply_orientation`] is on (and its resolution as [`ImageMeta::density`]), and `XMP ` as the
//!   `XML:com.adobe.xmp` text entry, as for PNG, JPEG and TIFF. Other chunks are dropped.
//!
//! What comes out, as libwebp gives it: 8-bit sRGB, [`Mode::Rgba`](super::Mode::Rgba) when the stream's
//! alpha_is_used hint is set (for animated files, when the `VP8X` alpha flag is set or the first frame does not
//! cover the canvas) and [`Mode::Rgb`](super::Mode::Rgb) otherwise. Images whose last transform to undo is colour
//! indexing (as libwebp writes every palette image) come out as 8-bit [`Mode::Indexed`](super::Mode::Indexed),
//! with the stream's colour table as the palette (padded with transparent black up to the highest index used, as
//! libwebp maps indices past the table; opaque when the alpha hint is off), unless
//! [`DecodeOptions::expand_palette`] asks for RGBA.
//!
//! Not read: lossy images (a `VP8 ` chunk, with or without `ALPH`), a [`Format`](super::ErrorKind::Format)
//! error naming the chunk; raw VP8L streams without the RIFF container.
//!
//! Damaged files: every chunk size is checked against the file and the RIFF size, sizes are checked against the
//! [`Limits`] before anything is allocated (the image, every sub-image of the stream, and the prefix-code tables,
//! which together may take at most [`Limits::max_chunk`] bytes), and each error gives the byte where it was found.
//! `VP8X` flags that disagree with the chunks present are a warning. With [`DecodeOptions::allow_partial`], damage
//! in the image's pixels keeps the rows decoded before it (with every transform undone as usual) and leaves the
//! rest zero, with a warning; damage before the pixels (in the transforms' data or the prefix codes) is still an
//! error.
//!
//! ```
//! use brightkiln::imaging::{self, webp, Format, Mode, OpenOptions};
//!
//! // a 2 x 1 lossless image made by cwebp: one red and one blue pixel
//! let file = [
//!     0x52, 0x49, 0x46, 0x46, 0x18, 0x00, 0x00, 0x00, 0x57, 0x45, 0x42, 0x50, 0x56, 0x50, 0x38, 0x4C,
//!     0x0C, 0x00, 0x00, 0x00, 0x2F, 0x01, 0x00, 0x00, 0x00, 0x88, 0xF9, 0x9F, 0xFF, 0xFE, 0x47, 0x02,
//! ];
//! let h = webp::probe(&file).unwrap();
//! assert_eq!((h.width, h.height, h.lossless, h.alpha, h.animated), (2, 1, true, false, false));
//! let d = webp::decode(&file, &webp::DecodeOptions::default()).unwrap();
//! assert_eq!(d.raster.format().mode, Mode::Rgb);
//! assert_eq!(d.raster.to_bytes(), [255, 0, 0, 0, 0, 255]);
//! assert_eq!(imaging::decode(&file, &OpenOptions::default()).unwrap().format, Format::WebP);
//! ```

mod riff;
mod transform;
mod vp8l;

use super::jpeg::meta::{exif_density, exif_ok};
use super::meta::{exif_orientation, exif_set_orientation};
use super::tiff::soft;
use super::{
    IccProfile, ImageMeta, ImagingError, Limits, Orientation, PixelFormat, Raster, Runner, TextEntry, TextKind,
};
use riff::Chunk;
use transform::{Out, Step, Transform};

/// The text key XMP is kept under (as for PNG, JPEG and TIFF).
const XMP_KEY: &str = "XML:com.adobe.xmp";

/// VP8X flags.
const ICC_FLAG: u8 = 0x20;
const ALPHA_FLAG: u8 = 0x10;
const EXIF_FLAG: u8 = 0x08;
const XMP_FLAG: u8 = 0x04;
const ANIMATION_FLAG: u8 = 0x02;

/// A WebP file's description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WebpHeader {
    /// The width in pixels (the canvas's, for extended files).
    pub width: u32,
    /// The height in pixels (the canvas's, for extended files).
    pub height: u32,
    /// Whether the image (the first frame, for animated files) is lossless (VP8L) rather than lossy (VP8).
    pub lossless: bool,
    /// Whether the file is in the extended format (has a `VP8X` chunk).
    pub extended: bool,
    /// Whether the image has alpha: the VP8L stream's alpha_is_used hint for lossless still images (as libwebp
    /// reads it, whatever the `VP8X` flag says), and the `VP8X` alpha flag (or an `ALPH` chunk) otherwise.
    pub alpha: bool,
    /// Whether the file is animated (has `ANMF` frames).
    pub animated: bool,
    /// The number of frames (1 for a still image).
    pub frames: u32,
}

/// Options for reading WebP files.
///
/// ```
/// use brightkiln::imaging::webp::DecodeOptions;
/// let o = DecodeOptions::default();
/// assert!(o.apply_orientation && o.keep_metadata && !o.expand_palette && !o.strict && !o.allow_partial);
/// assert_eq!(o.threads, 0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeOptions {
    /// Size limits for untrusted files ([`Limits::max_chunk`] bounds each chunk and the memory for the prefix-code
    /// tables; [`Limits::max_metadata`] the ICC profile, EXIF and XMP kept).
    pub limits: Limits,
    /// Turn the image as its EXIF orientation says (default true).
    pub apply_orientation: bool,
    /// Keep the ICC profile, EXIF and XMP (default true; the orientation and resolution are small and always
    /// kept).
    pub keep_metadata: bool,
    /// Give palette images as 8-bit RGBA instead of indexed (default false).
    pub expand_palette: bool,
    /// Treat recoverable damage (a RIFF size past the end of the file, `VP8X` flags that disagree with the chunks,
    /// bad or cut metadata) as errors instead of warnings (default false).
    pub strict: bool,
    /// Return an image whose pixel data is damaged or cut short, with the rows that could not be read zero, plus a
    /// warning, instead of an error (default false).
    pub allow_partial: bool,
    /// Threads to undo the transforms and fill the tiles on (0, the default, for one per core). The result is the
    /// same for every thread count.
    pub threads: usize,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        DecodeOptions {
            limits: Limits::default(),
            apply_orientation: true,
            keep_metadata: true,
            expand_palette: false,
            strict: false,
            allow_partial: false,
            threads: 0,
        }
    }
}

/// A decoded WebP file.
#[derive(Clone, Debug)]
pub struct Decoded {
    /// The pixels.
    pub raster: Raster,
    /// The metadata.
    pub meta: ImageMeta,
    /// The file's description.
    pub header: WebpHeader,
    /// Problems that were skipped, each with the byte where it was found.
    pub warnings: Vec<ImagingError>,
    /// Bytes after the RIFF data (and its padding byte), ignored.
    pub trailing_bytes: u64,
}

/// Where the first frame of an animated file goes on the canvas.
#[derive(Clone, Copy, Debug)]
struct Frame {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    /// The ANMF chunk's offset.
    at: u64,
}

/// A WebP file's chunks, sorted out.
struct File<'a> {
    header: WebpHeader,
    /// The image data of the still image or the first frame (`VP8 ` or `VP8L`).
    image: Chunk<'a>,
    frame: Option<Frame>,
    /// The `VP8X` alpha flag.
    alpha_flag: bool,
    iccp: Option<Chunk<'a>>,
    exif: Option<Chunk<'a>>,
    xmp: Option<Chunk<'a>>,
    trailing: u64,
}

/// The size of a VP8 key frame.
fn vp8_size(c: &Chunk) -> Result<(u32, u32), ImagingError> {
    let d = c.data;
    if d.len() < 10 {
        return Err(ImagingError::format("VP8 frame header ends early").at(c.data_at() + d.len() as u64));
    }
    if d[0] & 1 != 0 {
        return Err(ImagingError::format("VP8 frame is not a key frame").at(c.data_at()));
    }
    if d[3..6] != [0x9D, 0x01, 0x2A] {
        return Err(ImagingError::format("VP8 start code is missing").at(c.data_at() + 3));
    }
    let w = u16::from_le_bytes([d[6], d[7]]) as u32 & 0x3FFF;
    let h = u16::from_le_bytes([d[8], d[9]]) as u32 & 0x3FFF;
    if w == 0 || h == 0 {
        return Err(ImagingError::format("VP8 image has no pixels").at(c.data_at() + 6));
    }
    Ok((w, h))
}

/// The size, the lossless flag and the alpha hint of an image chunk (`VP8 ` or `VP8L`).
fn image_info(c: &Chunk) -> Result<(u32, u32, bool, bool), ImagingError> {
    if &c.id == b"VP8L" {
        let h = vp8l::header(c.data, c.data_at())?;
        Ok((h.width, h.height, true, h.alpha))
    } else {
        let (w, h) = vp8_size(c)?;
        Ok((w, h, false, false))
    }
}

fn le24(b: &[u8]) -> u32 {
    b[0] as u32 | (b[1] as u32) << 8 | (b[2] as u32) << 16
}

fn is_image(c: &Chunk) -> bool {
    &c.id == b"VP8 " || &c.id == b"VP8L"
}

/// Reads the container and sorts out its chunks.
fn parse<'a>(
    bytes: &'a [u8],
    limits: &Limits,
    strict: bool,
    warnings: &mut Vec<ImagingError>,
) -> Result<File<'a>, ImagingError> {
    let r = riff::parse(bytes, limits, strict, warnings)?;
    let first = r.chunks[0];
    if is_image(&first) {
        let (width, height, lossless, alpha) = image_info(&first)?;
        let header = WebpHeader { width, height, lossless, extended: false, alpha, animated: false, frames: 1 };
        return Ok(File {
            header,
            image: first,
            frame: None,
            alpha_flag: false,
            iccp: None,
            exif: None,
            xmp: None,
            trailing: r.trailing,
        });
    }
    if &first.id != b"VP8X" {
        return Err(ImagingError::format(format!(
            "WebP file starts with chunk {}, not VP8, VP8L or VP8X",
            first.name()
        ))
        .at(first.at));
    }
    if first.data.len() < 10 {
        return Err(ImagingError::format("VP8X chunk is too short").at(first.at));
    }
    let flags = first.data[0];
    let cw = le24(&first.data[4..]) + 1;
    let ch = le24(&first.data[7..]) + 1;
    if cw as u64 * ch as u64 >= 1 << 32 {
        return Err(ImagingError::format("VP8X canvas is too large").at(first.data_at() + 4));
    }
    let (mut iccp, mut exif, mut xmp) = (None, None, None);
    let mut image = None;
    let mut alph = None;
    let mut frames = Vec::new();
    for c in &r.chunks[1..] {
        let slot = match &c.id {
            b"ICCP" => &mut iccp,
            b"EXIF" => &mut exif,
            b"XMP " => &mut xmp,
            b"ANMF" => {
                frames.push(*c);
                continue;
            }
            b"ALPH" => {
                if image.is_none() && alph.is_none() {
                    alph = Some(*c);
                }
                continue;
            }
            b"VP8 " | b"VP8L" => {
                if image.is_none() {
                    image = Some(*c);
                }
                continue;
            }
            b"VP8X" => {
                soft(strict, warnings, ImagingError::format("WebP file has a second VP8X chunk").at(c.at))?;
                continue;
            }
            _ => continue,
        };
        if slot.is_some() {
            let e = ImagingError::format(format!("WebP file has a second {} chunk (ignored)", c.name()));
            soft(strict, warnings, e.at(c.at))?;
        } else {
            *slot = Some(*c);
        }
    }
    let animated = !frames.is_empty() && (flags & ANIMATION_FLAG != 0 || image.is_none());
    let mut flag_check = |flag: u8, present: bool, what: &str, at: u64| -> Result<(), ImagingError> {
        if (flags & flag != 0) != present {
            let e = if present {
                format!("WebP file has {what}, but its VP8X flags do not say so")
            } else {
                format!("VP8X flags say the file has {what}, but it has none")
            };
            soft(strict, warnings, ImagingError::format(e).at(at))?;
        }
        Ok(())
    };
    let vp8x_at = first.data_at();
    flag_check(ICC_FLAG, iccp.is_some(), "an ICC profile", vp8x_at)?;
    flag_check(EXIF_FLAG, exif.is_some(), "EXIF data", vp8x_at)?;
    flag_check(XMP_FLAG, xmp.is_some(), "XMP data", vp8x_at)?;
    flag_check(ANIMATION_FLAG, animated, "an animation", vp8x_at)?;
    let alpha_flag = flags & ALPHA_FLAG != 0;
    let (image, frame, lossless, alpha, nframes) = if animated {
        let a = frames[0];
        if a.data.len() < 16 {
            return Err(ImagingError::format("ANMF chunk is too short").at(a.at));
        }
        let d = a.data;
        let f = Frame { x: le24(d) * 2, y: le24(&d[3..]) * 2, w: le24(&d[6..]) + 1, h: le24(&d[9..]) + 1, at: a.at };
        if f.x as u64 + f.w as u64 > cw as u64 || f.y as u64 + f.h as u64 > ch as u64 {
            return Err(ImagingError::format("ANMF frame does not fit on the canvas").at(a.data_at()));
        }
        let subs = riff::chunks(&d[16..], a.data_at() + 16, limits, strict, warnings)?;
        let Some(img) = subs.iter().find(|c| is_image(c)).copied() else {
            return Err(ImagingError::format("ANMF frame has no image data").at(a.at));
        };
        let (w, h, lossless, _) = image_info(&img)?;
        if (w, h) != (f.w, f.h) {
            return Err(ImagingError::format(format!("ANMF frame is {} x {}, but its image is {w} x {h}", f.w, f.h))
                .at(img.data_at()));
        }
        (img, Some(f), lossless, alpha_flag, frames.len() as u32)
    } else {
        let Some(img) = image else {
            return Err(ImagingError::format("WebP file has no image data").at(bytes.len() as u64));
        };
        let (w, h, lossless, hint) = image_info(&img)?;
        if (w, h) != (cw, ch) {
            return Err(ImagingError::format(format!("VP8X canvas is {cw} x {ch}, but the image is {w} x {h}"))
                .at(img.data_at()));
        }
        let alpha = if lossless { hint } else { alpha_flag || alph.is_some() };
        if alpha_flag != alpha {
            let e = if alpha {
                "WebP image has alpha, but its VP8X flags do not say so"
            } else {
                "VP8X flags say the image has alpha, but it has none"
            };
            soft(strict, warnings, ImagingError::format(e).at(vp8x_at))?;
        }
        (img, None, lossless, alpha, 1)
    };
    let header = WebpHeader { width: cw, height: ch, lossless, extended: true, alpha, animated, frames: nframes };
    Ok(File { header, image, frame, alpha_flag, iccp, exif, xmp, trailing: r.trailing })
}

/// The file's description, without decoding its pixels.
///
/// ```
/// use brightkiln::imaging::webp;
/// let e = webp::probe(b"RIFF\x04\0\0\0WEBP").unwrap_err();
/// assert_eq!(e.to_string(), "RIFF size 4 is too small for a WebP file at byte 4");
/// ```
pub fn probe(bytes: &[u8]) -> Result<WebpHeader, ImagingError> {
    let mut warnings = Vec::new();
    Ok(parse(bytes, &Limits::default(), false, &mut warnings)?.header)
}

/// Reads a whole WebP file (for animated files, the first frame).
pub fn decode(bytes: &[u8], opts: &DecodeOptions) -> Result<Decoded, ImagingError> {
    let mut warnings = Vec::new();
    let f = parse(bytes, &opts.limits, opts.strict, &mut warnings)?;
    let header = f.header;
    let c = f.image;
    if &c.id == b"VP8 " {
        return Err(ImagingError::format("lossy WebP (VP8 chunk) is not supported yet").at(c.at));
    }
    opts.limits.check(header.width as u64, header.height as u64).map_err(|e| e.at(0))?;
    let hd = vp8l::header(c.data, c.data_at())?;
    let frame = f.frame.unwrap_or(Frame { x: 0, y: 0, w: header.width, h: header.height, at: 0 });
    let covers = (frame.w, frame.h) == (header.width, header.height);
    let alpha = if header.animated { f.alpha_flag || !covers } else { header.alpha };
    let at = c.data_at() + vp8l::HEADER as u64;
    let mut img =
        vp8l::stream(&c.data[vp8l::HEADER..], at, hd.width, hd.height, &opts.limits, opts.strict, &mut warnings)?;
    match img.damage.take() {
        Some(e) if !opts.allow_partial => return Err(e),
        Some(e) => warnings.push(e),
        None if c.cut => {
            let e = ImagingError::format("VP8L chunk runs past the end of the file").at(bytes.len() as u64);
            soft(opts.strict, &mut warnings, e)?;
        }
        None => {}
    }
    let palette = matches!(img.steps.first(), Some(Step { t: Transform::Indexing { .. }, .. }));
    let out = if palette && covers && !opts.expand_palette {
        Out::Indexed
    } else if alpha || (palette && opts.expand_palette) {
        Out::Rgba
    } else {
        Out::Rgb
    };
    let (mut raster, table) = transform::render(img, out, &Runner::new(opts.threads))?;
    if out == Out::Indexed {
        let a = |v: u32| if alpha { (v >> 24) as u8 } else { 255 };
        let pal = table.iter().map(|&v| [(v >> 16) as u8, (v >> 8) as u8, v as u8, a(v)]).collect();
        raster.set_palette(pal)?;
    }
    if !covers {
        let mut canvas = Raster::new(header.width, header.height, PixelFormat::RGBA8)?;
        let rect = crate::Rect { x: frame.x as i32, y: frame.y as i32, w: frame.w as i32, h: frame.h as i32 };
        canvas.write_rect(rect, PixelFormat::RGBA8, &raster.to_bytes(), frame.w as usize * 4)?;
        raster = canvas;
    }
    if header.animated {
        warnings.push(ImagingError::format("animated WebP: only the first frame was read").at(frame.at));
    }
    let (raster, meta) = metadata(&f, raster, opts, &mut warnings)?;
    Ok(Decoded { raster, meta, header, warnings, trailing_bytes: f.trailing })
}

/// Reads the metadata chunks, turning the raster as the EXIF orientation says when asked to.
fn metadata(
    f: &File,
    mut raster: Raster,
    opts: &DecodeOptions,
    warnings: &mut Vec<ImagingError>,
) -> Result<(Raster, ImageMeta), ImagingError> {
    let mut m = ImageMeta::default();
    let mut used = 0u64;
    let mut budget = |n: usize, at: u64| -> Result<(), ImagingError> {
        used += n as u64;
        if used > opts.limits.max_metadata {
            return Err(ImagingError::limit("metadata is larger than the limits allow").at(at));
        }
        Ok(())
    };
    let whole = |c: &Chunk, warnings: &mut Vec<ImagingError>| -> Result<bool, ImagingError> {
        if c.cut {
            let e = ImagingError::format(format!("WebP {} chunk runs past the end of the file", c.name()));
            soft(opts.strict, warnings, e.at(c.at))?;
        }
        Ok(!c.cut)
    };
    if let Some(c) = f.exif {
        if whole(&c, warnings)? {
            let d = c.data.strip_prefix(b"Exif\0\0").unwrap_or(c.data);
            if exif_ok(d) {
                let mut exif = d.to_vec();
                m.density = exif_density(&exif);
                if let Some((o, at, big)) = exif_orientation(&exif) {
                    if opts.apply_orientation && o != Orientation::Normal {
                        raster = raster.orient(o)?;
                        exif_set_orientation(&mut exif, at, big, Orientation::Normal);
                    } else {
                        m.orientation = o;
                    }
                }
                if opts.keep_metadata {
                    budget(exif.len(), c.data_at())?;
                    m.exif = Some(exif);
                }
            } else {
                let e = ImagingError::format("WebP EXIF data is not TIFF-structured").at(c.data_at());
                soft(opts.strict, warnings, e)?;
            }
        }
    }
    if !opts.keep_metadata {
        return Ok((raster, m));
    }
    if let Some(c) = f.iccp {
        if whole(&c, warnings)? && !c.data.is_empty() {
            budget(c.data.len(), c.data_at())?;
            m.icc = Some(IccProfile { name: String::new(), data: c.data.to_vec() });
        }
    }
    if let Some(c) = f.xmp {
        if whole(&c, warnings)? {
            budget(c.data.len(), c.data_at())?;
            let v = c.data.strip_suffix(&[0]).unwrap_or(c.data);
            match std::str::from_utf8(v) {
                Ok(s) => m.text.push(TextEntry { kind: TextKind::Utf8, ..TextEntry::new(XMP_KEY, s) }),
                Err(_) => {
                    let e = ImagingError::format("WebP XMP packet is not UTF-8").at(c.data_at());
                    soft(opts.strict, warnings, e)?;
                }
            }
        }
    }
    Ok((raster, m))
}
