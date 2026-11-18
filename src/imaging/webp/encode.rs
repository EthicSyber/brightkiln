//! Writing lossless WebP files: the options, the conversion of the raster to ARGB (or palette indices), the
//! container (a simple `VP8L` file, or `VP8X` with `ICCP`, `EXIF` and `XMP ` chunks) and the encoder's report.

use super::vp8l_enc::{self, Pixels, Settings};
use super::XMP_KEY;
use crate::imaging::meta::{exif_orientation, exif_set_orientation};
use crate::imaging::{ColorSpace, Depth, ImageMeta, ImagingError, Mode, Orientation, PixelFormat, Raster, Runner};

/// The largest width or height a WebP image can have.
pub(crate) const MAX_SIDE: u32 = 16384;

/// How [`encode`](super::encode) writes a lossless WebP file.
///
/// ```
/// use brightkiln::imaging::webp::EncodeOptions;
/// let o = EncodeOptions::default();
/// assert_eq!((o.effort, o.threads), (6, 0));
/// assert!(!o.exact && o.reduce && o.write_icc && o.write_exif && o.write_xmp);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodeOptions {
    /// How hard to work for a smaller file, 0 (fastest) to 9 (smallest), in the spirit of `cwebp -lossless -z`
    /// (default 6, as `cwebp -lossless`):
    ///
    /// - 0: subtract green and one fixed predictor (or a palette), a short hash-chain match search, no colour
    ///   cache, one set of prefix codes;
    /// - 1 and 2: the predictor chosen per block from six modes (and, at 2, the cross-colour transform), the
    ///   colour cache, prefix codes clustered per block (the meta prefix image);
    /// - 3 and 4: all 14 predictor modes, lazy matching;
    /// - 5 and 6: a cost-model parse of the matches, finer blocks, each block's codes chosen again;
    /// - 7 and 8: deeper match searches, a second cost-model parse, a palette tried for real when there is one;
    /// - 9: the two transform sets the entropy estimate likes best, and a palette with and without the predictor
    ///   on its indices, all encoded, and the smallest kept.
    ///
    /// At every level the transforms are chosen by an entropy estimate (a palette, subtract green, the predictor),
    /// and back-references, the colour cache and the meta prefix image are each kept only when they pay.
    /// The file is the same for any thread count. Above 9 is an error.
    pub effort: u8,
    /// Keep the red, green and blue of pixels whose alpha is 0 (default false: those colours, which cannot be
    /// seen, may be changed to compress better, as `cwebp` does without `-exact`).
    pub exact: bool,
    /// Write rasters with at most 256 colours through the colour-indexing transform when that is smaller (default
    /// true). [`decode`](super::decode) then gives an indexed raster with the same colours. Indexed rasters are
    /// always written with their own palette and indices.
    pub reduce: bool,
    /// Write [`ImageMeta::icc`] as an `ICCP` chunk (default true).
    pub write_icc: bool,
    /// Write [`ImageMeta::exif`] as an `EXIF` chunk, with [`ImageMeta::orientation`] set in it as the PNG
    /// encoder does (default true).
    pub write_exif: bool,
    /// Write the `XML:com.adobe.xmp` text entry as an `XMP ` chunk (default true).
    pub write_xmp: bool,
    /// Threads for the analysis (0, the default, for one per core).
    pub threads: usize,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        EncodeOptions {
            effort: 6,
            exact: false,
            reduce: true,
            write_icc: true,
            write_exif: true,
            write_xmp: true,
            threads: 0,
        }
    }
}

/// A VP8L transform, as [`EncodeStats::transforms`] lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransformKind {
    /// The predictor transform.
    Predictor,
    /// The cross-colour transform.
    CrossColor,
    /// Subtract green.
    SubtractGreen,
    /// Colour indexing (a palette).
    ColorIndexing,
}

/// What [`encode_with_stats`](super::encode_with_stats) wrote.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EncodeStats {
    /// The transforms, in stream order.
    pub transforms: Vec<TransformKind>,
    /// The predictor's block bits (0 without it).
    pub predictor_bits: u32,
    /// How many predictor blocks use each mode.
    pub modes_used: [u32; 14],
    /// The cross-colour transform's block bits (0 without it).
    pub cross_colour_bits: u32,
    /// The palette's colour count (0 without colour indexing).
    pub palette_len: u32,
    /// Pixels bundled per stored pixel, as bits: 0 to 3 (1 to 8 pixels).
    pub bundle_bits: u32,
    /// The colour cache's bits (0 for none).
    pub cache_bits: u32,
    /// The meta prefix image's block bits (0 for one set of codes).
    pub entropy_bits: u32,
    /// Sets of prefix codes.
    pub groups: u32,
    /// Literal pixels in the main image.
    pub literals: u64,
    /// Back-references in the main image.
    pub backrefs: u64,
    /// Back-references with one of the 120 short distance codes.
    pub short_distances: u64,
    /// Colour cache symbols in the main image.
    pub cache_hits: u64,
    /// Prefix codes of the main image written in the simple form (one or two symbols).
    pub simple_codes: u32,
    /// The VP8L stream's size in bytes (with its header).
    pub bytes: u64,
}

/// Choices the encoder would otherwise make itself, forced (for tests).
#[doc(hidden)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Force {
    pub predictor: Option<bool>,
    pub cross_colour: Option<bool>,
    pub subtract_green: Option<bool>,
    pub palette: Option<bool>,
    pub predictor_bits: Option<u8>,
    pub cross_colour_bits: Option<u8>,
    pub cache_bits: Option<u8>,
    pub entropy_bits: Option<u8>,
    pub lz77: Option<bool>,
}

/// EXIF data holding only an orientation tag.
pub(crate) fn minimal_exif(o: Orientation) -> Vec<u8> {
    let mut b = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
    b.extend_from_slice(&o.exif().to_be_bytes());
    b.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    b
}

/// Appends one RIFF chunk, padded to an even size.
pub(crate) fn chunk(out: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if !data.len().is_multiple_of(2) {
        out.push(0);
    }
}

/// The raster's pixels as the stream takes them.
enum Source {
    Argb(Vec<u32>, bool),
    Indexed(Vec<u8>, Vec<u32>, bool),
}

fn source(r: &Raster) -> Result<Source, ImagingError> {
    let fmt = r.format();
    let (w, h) = (r.width() as usize, r.height() as usize);
    let n = w * h;
    let mut px = Vec::new();
    px.try_reserve_exact(n).map_err(|_| ImagingError::limit("not enough memory to encode the image"))?;
    if fmt.mode == Mode::Indexed && fmt.depth == Depth::U8 {
        let pal = r.palette();
        let mut ix = vec![0u8; n];
        for (y, row) in ix.chunks_mut(w).enumerate() {
            r.raw_row(0, y as u32, row);
        }
        let top = ix.iter().copied().max().unwrap_or(0) as usize;
        if !pal.is_empty() && top < pal.len() {
            let argb: Vec<u32> = pal.iter().map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect();
            let alpha = pal.iter().any(|p| p[3] != 255);
            return Ok(Source::Indexed(ix, argb, alpha));
        }
    }
    let direct = fmt.depth == Depth::U8
        && fmt.space == ColorSpace::Srgb
        && matches!(fmt.mode, Mode::Grey | Mode::GreyAlpha | Mode::Rgb | Mode::Rgba);
    let conv;
    let (src, mode) = if direct {
        (r, fmt.mode)
    } else {
        let to = PixelFormat::new(
            if fmt.mode.has_alpha() || fmt.mode == Mode::Indexed { Mode::Rgba } else { Mode::Rgb },
            Depth::U8,
        );
        conv = r.convert(to, &Default::default())?;
        (&conv, to.mode)
    };
    let ch = match mode {
        Mode::Grey => 1,
        Mode::GreyAlpha => 2,
        Mode::Rgb => 3,
        _ => 4,
    };
    let mut row = vec![0u8; w * ch];
    let mut alpha = false;
    for y in 0..h {
        src.raw_row(0, y as u32, &mut row);
        match ch {
            1 => px.extend(row.iter().map(|&g| u32::from_be_bytes([255, g, g, g]))),
            2 => px.extend(row.as_chunks::<2>().0.iter().map(|p| u32::from_be_bytes([p[1], p[0], p[0], p[0]]))),
            3 => px.extend(row.as_chunks::<3>().0.iter().map(|p| u32::from_be_bytes([255, p[0], p[1], p[2]]))),
            _ => px.extend(row.as_chunks::<4>().0.iter().map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]]))),
        }
    }
    if ch == 2 || ch == 4 {
        alpha = px.iter().any(|&p| p >> 24 != 255);
    }
    Ok(Source::Argb(px, alpha))
}

/// The ICC profile, EXIF data and XMP to write, as the options say.
pub(crate) type MetaChunks = (Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>);

/// The metadata chunks' data: the ICC profile, EXIF (with the orientation set in it) and XMP.
pub(crate) fn meta_chunks(meta: &ImageMeta, opts: &EncodeOptions) -> MetaChunks {
    let icc = meta.icc.as_ref().filter(|_| opts.write_icc).map(|p| p.data.clone());
    let mut exif = meta.exif.clone().filter(|_| opts.write_exif);
    if opts.write_exif && meta.orientation != Orientation::Normal {
        match &mut exif {
            Some(e) => {
                if let Some((_, pos, big)) = exif_orientation(e) {
                    exif_set_orientation(e, pos, big, meta.orientation);
                }
            }
            None => exif = Some(minimal_exif(meta.orientation)),
        }
    }
    let xmp = if opts.write_xmp {
        meta.text.iter().find(|t| t.key == XMP_KEY).map(|t| t.value.as_bytes().to_vec())
    } else {
        None
    };
    (icc, exif, xmp)
}

/// The `VP8L` stream of a raster (checked by the caller: not empty, at most 16 384 on a side, effort 0 to 9),
/// what was written, and whether a pixel is not opaque.
pub(crate) fn vp8l_stream(
    r: &Raster,
    opts: &EncodeOptions,
    force: &Force,
) -> Result<(Vec<u8>, EncodeStats, bool), ImagingError> {
    let (w, h) = (r.width(), r.height());
    let runner = Runner::new(opts.threads);
    let mut s =
        Settings { effort: opts.effort, exact: opts.exact, reduce: opts.reduce, alpha: false, force: force.clone() };
    let (stream, stats) = match source(r)? {
        Source::Argb(px, alpha) => {
            s.alpha = alpha;
            vp8l_enc::stream(w, h, Pixels::Argb(&px), &s, &runner)?
        }
        Source::Indexed(ix, pal, alpha) => {
            s.alpha = alpha;
            vp8l_enc::stream(w, h, Pixels::Indexed(&ix, &pal), &s, &runner)?
        }
    };
    Ok((stream, stats, s.alpha))
}

/// Writes a file (see [`super::encode_with_stats`]), with `force`d choices.
pub(crate) fn encode_file(
    r: &Raster,
    meta: &ImageMeta,
    opts: &EncodeOptions,
    force: &Force,
) -> Result<(Vec<u8>, EncodeStats), ImagingError> {
    let (w, h) = (r.width(), r.height());
    if w == 0 || h == 0 {
        return Err(ImagingError::invalid(format!("a WebP image cannot be empty ({w} x {h})")));
    }
    if w > MAX_SIDE || h > MAX_SIDE {
        return Err(ImagingError::invalid(format!(
            "a WebP image is at most {MAX_SIDE} x {MAX_SIDE} pixels; this one is {w} x {h}"
        )));
    }
    if opts.effort > 9 {
        return Err(ImagingError::invalid(format!("WebP effort {} is not 0 to 9", opts.effort)));
    }
    let (stream, stats, alpha) = vp8l_stream(r, opts, force)?;
    let (icc, exif, xmp) = meta_chunks(meta, opts);
    let mut body = Vec::new();
    if icc.is_some() || exif.is_some() || xmp.is_some() {
        let mut flags = 0u8;
        if icc.is_some() {
            flags |= super::ICC_FLAG;
        }
        if alpha {
            flags |= super::ALPHA_FLAG;
        }
        if exif.is_some() {
            flags |= super::EXIF_FLAG;
        }
        if xmp.is_some() {
            flags |= super::XMP_FLAG;
        }
        let mut x = vec![flags, 0, 0, 0];
        x.extend_from_slice(&(w - 1).to_le_bytes()[..3]);
        x.extend_from_slice(&(h - 1).to_le_bytes()[..3]);
        chunk(&mut body, b"VP8X", &x);
        if let Some(d) = &icc {
            chunk(&mut body, b"ICCP", d);
        }
        chunk(&mut body, b"VP8L", &stream);
        if let Some(d) = &exif {
            chunk(&mut body, b"EXIF", d);
        }
        if let Some(d) = &xmp {
            chunk(&mut body, b"XMP ", d);
        }
    } else {
        chunk(&mut body, b"VP8L", &stream);
    }
    let size = body.len() as u64 + 4;
    if size > u32::MAX as u64 - 1 {
        return Err(ImagingError::limit("the WebP file would be larger than 4 GB"));
    }
    let mut out = Vec::with_capacity(body.len() + 12);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend_from_slice(&body);
    Ok((out, stats))
}
