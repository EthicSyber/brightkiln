//! Writing WebP files: the options, the conversion of the raster to ARGB (or palette indices) for lossless files
//! and to YUV for lossy ones, the container (a simple `VP8L` or `VP8 ` file, or `VP8X` with `ICCP`, `ALPH`,
//! `EXIF` and `XMP ` chunks) and the encoder's report.

use super::alpha_enc::{self, AlphaParams};
use super::vp8_enc::{self, Params};
use super::vp8l_enc::{self, Pixels, Settings};
use super::{csp, XMP_KEY};
use crate::imaging::meta::{exif_orientation, exif_set_orientation};
use crate::imaging::{
    ColorSpace, Depth, FrameLayout, ImageMeta, ImagingError, Mode, Orientation, PixelFormat, Raster, Runner,
};

/// The largest width or height a WebP image can have.
pub(crate) const MAX_SIDE: u32 = 16384;

/// How [`encode`](super::encode) writes a WebP file: lossless by default, lossy when [`lossy`](Self::lossy) is
/// set.
///
/// ```
/// use brightkiln::imaging::webp::EncodeOptions;
/// let o = EncodeOptions::default();
/// assert_eq!((o.effort, o.threads), (6, 0));
/// assert!(!o.exact && o.reduce && o.write_icc && o.write_exif && o.write_xmp);
/// assert!(o.lossy.is_none());
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct EncodeOptions {
    /// How hard the lossless encoder works for a smaller file, 0 (fastest) to 9 (smallest), in the spirit of
    /// `cwebp -lossless -z`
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
    /// seen, may be changed to compress better, as `cwebp` does without `-exact`; in a lossy file, the colour
    /// under clear pixels is smoothed).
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
    /// Threads for the analysis, and for a lossy file the colour conversion, the macroblocks (a wavefront of
    /// rows) and the probability fitting too (0, the default, for one per core).
    pub threads: usize,
    /// Write a lossy (`VP8 `) file with these settings instead of a lossless one (default `None`: lossless).
    /// [`effort`](Self::effort) and [`reduce`](Self::reduce) are then not used.
    pub lossy: Option<LossyOptions>,
    /// How [`encode_animated`](super::encode_animated) writes each frame (default [`FrameCoding::AsStill`]: as a
    /// still would be, lossy when [`lossy`](Self::lossy) is set).
    pub frames: FrameCoding,
    /// How [`encode_animated`](super::encode_animated) lays out the frames (default [`FrameLayout::Optimized`]:
    /// rebuilt from the composed canvases for a smaller file; [`FrameLayout::AsGiven`] writes them as they are).
    pub frame_layout: FrameLayout,
}

/// How the frames of an animation are written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum FrameCoding {
    /// Every frame as [`encode`](super::encode) writes a still: lossless, or lossy when
    /// [`EncodeOptions::lossy`] is set (default).
    #[default]
    AsStill,
    /// Each frame both ways (lossy with [`EncodeOptions::lossy`], or the default [`LossyOptions`]), the smaller
    /// kept, as `img2webp -mixed`.
    Smaller,
    /// One kind per frame (lossy frames as for [`Smaller`](Self::Smaller)); a list of another length is an error.
    Each(Vec<FrameKind>),
}

/// The kind of one frame of an animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameKind {
    /// A `VP8L` frame.
    Lossless,
    /// A `VP8 ` frame (with `ALPH` when a pixel is not opaque).
    Lossy,
}

/// What a lossy still aims at, found by encoding at several qualities.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Target {
    /// [`LossyOptions::quality`] as it is (default).
    #[default]
    None,
    /// The file at most this many bytes: the largest file at or under it among the qualities tried (or the
    /// smallest tried, when none fits).
    Size(u64),
    /// The decoded image at least this PSNR in dB (1 to 99) against the source: the smallest file reaching it among
    /// the qualities tried (or the one of the highest PSNR, when none does). The PSNR is of the 8-bit RGB, or for
    /// images with alpha of the colour times alpha and the alpha.
    Psnr(f32),
}

/// How a lossy WebP file is written: our own VP8 encoder (RFC 6386), whose settings follow `cwebp`'s, with the
/// same defaults (`cwebp -q 75 -m 4 -f 60 -strong -sharpness 0 -segments 4 -sns 50 -partitions 0`, its
/// alpha settings `-alpha_q 100 -alpha_filter fast -alpha_method 1`). Only integer arithmetic is used, so a raster
/// and options give the same bytes on every machine and for every thread count.
///
/// ```
/// use brightkiln::imaging::webp::{AlphaFilter, LossyOptions};
/// let o = LossyOptions::default();
/// assert_eq!((o.quality, o.effort, o.filter_strength, o.sharpness), (75.0, 4, 60, 0));
/// assert!(o.strong_filter && !o.auto_filter);
/// assert_eq!((o.segments, o.sns, o.partitions), (4, 50, 0));
/// assert_eq!((o.alpha.quality, o.alpha.filter, o.alpha.effort), (100, AlphaFilter::Fast, 1));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct LossyOptions {
    /// Quality, 0 (smallest) to 100 (best), default 75, as `cwebp -q`: it sets the quantizers along libwebp's
    /// curve (finer than whole numbers count; the value is taken in 1/256 steps). Outside 0 to 100, or not a
    /// number, is an error.
    pub quality: f32,
    /// How hard to work for a better file, 0 (fastest) to 6, default 4, as `cwebp -m`:
    ///
    /// - 0: a quick texture test picks 16x16 or 4x4 prediction for each macroblock, the modes chosen by
    ///   distortion and mode cost, the chroma mode by the analysis;
    /// - 1: the chroma mode chosen by distortion too;
    /// - 2: 16x16 and 4x4 both tried, by distortion and mode cost;
    /// - 3 and 4: modes chosen by rate and distortion (the rate of the coefficients estimated with the
    ///   standard's probabilities);
    /// - 5: and the levels of the final choice quantized by a trellis search for the best rate and distortion;
    /// - 6: the trellis while choosing too, and a second pass whose rates use the first pass's probabilities.
    ///
    /// Above 6 is an error.
    pub effort: u8,
    /// The loop filter's strength, 0 (off) to 100, default 60, as `cwebp -f`: each segment's level follows its
    /// quantizer. Above 100 is an error.
    pub filter_strength: u8,
    /// The normal ("strong") loop filter (default true), or the simple one (luma only), as `cwebp -strong` /
    /// `-nostrong`.
    pub strong_filter: bool,
    /// The filter's sharpness, 0 (default, softest) to 7, as `cwebp -sharpness`. Above 7 is an error.
    pub sharpness: u8,
    /// Choose each segment's filter level by trying levels on the result (slower; default false), as
    /// `cwebp -af`; [`filter_strength`](Self::filter_strength) is then not used.
    pub auto_filter: bool,
    /// Segments, 1 to 4 (default 4), as `cwebp -segments`: macroblocks are grouped by how much their
    /// quantization shows, each group with its own quantizer and filter level. Outside 1 to 4 is an error.
    pub segments: u8,
    /// Spatial noise shaping, 0 to 100 (default 50), as `cwebp -sns`: how much the segments' quantizers (and the
    /// chroma quantizer) differ. Above 100 is an error.
    pub sns: u8,
    /// The coefficient data split into 2^`partitions` partitions, 0 to 3 (default 0, one), as `cwebp -partitions`
    /// (a decoder can read them in parallel). Above 3 is an error.
    pub partitions: u8,
    /// How the alpha plane is written (rasters with a pixel that is not opaque).
    pub alpha: AlphaOptions,
    /// A size or quality to aim at instead of [`quality`](Self::quality) (default [`Target::None`]), for stills:
    /// [`quality`](Self::quality) is tried first, then the qualities halfway between the closest ones on either
    /// side of the target, [`passes`](Self::passes) encodes in all (fewer when the step falls under 1/256). The
    /// alpha plane is written once. Animations do not use it.
    pub target: Target,
    /// The most encodes for a [`target`](Self::target), 1 to 10 (default 6). Outside 1 to 10 is an error.
    pub passes: u8,
}

impl Default for LossyOptions {
    fn default() -> Self {
        LossyOptions {
            quality: 75.0,
            effort: 4,
            filter_strength: 60,
            strong_filter: true,
            sharpness: 0,
            auto_filter: false,
            segments: 4,
            sns: 50,
            partitions: 0,
            alpha: AlphaOptions::default(),
            target: Target::None,
            passes: 6,
        }
    }
}

/// How the alpha plane of a lossy file (the `ALPH` chunk) is written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlphaOptions {
    /// 0 to 100 (default 100, lossless), as `cwebp -alpha_q`: under 100 the levels are reduced (to `2 + q / 5`
    /// levels up to 70, `16 + 8 * (q - 70)` above) before they are stored. Above 100 is an error.
    pub quality: u8,
    /// The filter applied before compression (default [`AlphaFilter::Fast`]), as `cwebp -alpha_filter`.
    pub filter: AlphaFilter,
    /// 0 to store the levels raw, 1 (default) to compress them with the lossless encoder, as `cwebp
    /// -alpha_method`. Its effort follows the lossy [`effort`](LossyOptions::effort): lossless effort 0 at lossy
    /// effort 0, 1 at 1 to 4, 3 at 5 and 5 at 6 (where a palette without the predictor is tried as well). Above 1
    /// is an error.
    pub effort: u8,
}

impl Default for AlphaOptions {
    fn default() -> Self {
        AlphaOptions { quality: 100, filter: AlphaFilter::Fast, effort: 1 }
    }
}

/// The filter of a lossy file's alpha plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlphaFilter {
    /// No filter.
    None,
    /// The filter an estimate prefers (and no filter too, when the plane has many levels).
    Fast,
    /// All four (none, horizontal, vertical, gradient) tried, the smallest kept.
    Best,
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
            lossy: None,
            frames: FrameCoding::AsStill,
            frame_layout: FrameLayout::Optimized,
        }
    }
}

/// Checks the options' ranges (the errors [`encode`](super::encode) would give).
pub(crate) fn check_options(o: &EncodeOptions) -> Result<(), ImagingError> {
    if o.effort > 9 {
        return Err(ImagingError::invalid(format!("WebP effort {} is not 0 to 9", o.effort)));
    }
    let Some(l) = &o.lossy else {
        return Ok(());
    };
    let bad = |what: &str, v: String, range: &str| {
        Err(ImagingError::invalid(format!("lossy WebP {what} {v} is not {range}")))
    };
    if !(0.0..=100.0).contains(&l.quality) {
        return bad("quality", l.quality.to_string(), "0 to 100");
    }
    if l.effort > 6 {
        return bad("effort", l.effort.to_string(), "0 to 6");
    }
    if l.filter_strength > 100 {
        return bad("filter strength", l.filter_strength.to_string(), "0 to 100");
    }
    if l.sharpness > 7 {
        return bad("sharpness", l.sharpness.to_string(), "0 to 7");
    }
    if !(1..=4).contains(&l.segments) {
        return bad("segment count", l.segments.to_string(), "1 to 4");
    }
    if l.sns > 100 {
        return bad("SNS", l.sns.to_string(), "0 to 100");
    }
    if l.partitions > 3 {
        return bad("partitions", l.partitions.to_string(), "0 to 3");
    }
    if l.alpha.quality > 100 {
        return bad("alpha quality", l.alpha.quality.to_string(), "0 to 100");
    }
    if l.alpha.effort > 1 {
        return bad("alpha effort", l.alpha.effort.to_string(), "0 or 1");
    }
    if !(1..=10).contains(&l.passes) {
        return bad("passes", l.passes.to_string(), "1 to 10");
    }
    match l.target {
        Target::Size(0) => return bad("target size", "0".into(), "at least 1 byte"),
        Target::Psnr(p) if !(1.0..=99.0).contains(&p) => return bad("target PSNR", p.to_string(), "1 to 99 dB"),
        _ => {}
    }
    Ok(())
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
    check_options(opts)?;
    if let Some(l) = &opts.lossy {
        return lossy_file(r, meta, opts, l);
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

/// The largest width or height of a lossy (VP8) image.
pub(crate) const MAX_LOSSY_SIDE: u32 = 16383;

/// The raster as the colour conversion reads it: itself when it is 8-bit sRGB RGB or RGBA, else converted to
/// RGBA (`own` holds the converted raster).
fn csp_source<'a>(r: &'a Raster, own: &'a mut Option<Raster>) -> Result<&'a Raster, ImagingError> {
    let fmt = r.format();
    if (fmt == PixelFormat::RGBA8 || fmt == PixelFormat::RGB8) && fmt.space == ColorSpace::Srgb {
        return Ok(r);
    }
    Ok(own.insert(r.convert(PixelFormat::RGBA8, &Default::default())?))
}

/// The raster as 8-bit sRGB RGBA bytes.
fn rgba(r: &Raster) -> Result<Vec<u8>, ImagingError> {
    let fmt = r.format();
    if fmt == PixelFormat::RGBA8 && fmt.space == ColorSpace::Srgb {
        return Ok(r.to_bytes());
    }
    if fmt == PixelFormat::RGB8 && fmt.space == ColorSpace::Srgb {
        let b = r.to_bytes();
        let mut out = Vec::new();
        out.try_reserve_exact(b.len() / 3 * 4)
            .map_err(|_| ImagingError::limit("not enough memory to encode the image"))?;
        for p in b.as_chunks::<3>().0 {
            out.extend_from_slice(&[p[0], p[1], p[2], 255]);
        }
        return Ok(out);
    }
    Ok(r.convert(PixelFormat::RGBA8, &Default::default())?.to_bytes())
}

/// The encoder's parameters at `quality` (1/256 steps).
fn params(l: &LossyOptions, quality: u32) -> Params {
    Params {
        quality,
        effort: l.effort,
        filter_strength: l.filter_strength,
        strong: l.strong_filter,
        sharpness: l.sharpness,
        auto_filter: l.auto_filter,
        segments: l.segments,
        sns: l.sns,
        partitions: l.partitions,
    }
}

fn alpha_params(l: &LossyOptions) -> AlphaParams {
    AlphaParams {
        quality: l.alpha.quality,
        filter: match l.alpha.filter {
            AlphaFilter::None => 0,
            AlphaFilter::Fast => 1,
            AlphaFilter::Best => 2,
        },
        method: l.alpha.effort,
        effort: l.effort,
    }
}

/// The quality of the options in 1/256 steps.
fn quality256(l: &LossyOptions) -> u32 {
    (l.quality * 256.0).round() as u32
}

/// The VP8 frame at `p` and, given an alpha plane, its `ALPH` data (on a second thread when there are threads).
fn frame_and_alpha(
    src: &vp8_enc::Source,
    plane: Option<&[u8]>,
    (p, ap): (&Params, &AlphaParams),
    runner: &Runner,
) -> Result<(vp8_enc::Encoded, Option<Vec<u8>>), ImagingError> {
    let (w, h) = (src.width, src.height);
    let (vp8, alph) = match plane {
        Some(a) if runner.threads() > 1 => std::thread::scope(|s| {
            let t = s.spawn(|| alpha_enc::encode(a, w, h, ap, runner));
            let v = vp8_enc::encode(src, p, runner);
            let a = t.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
            (v, Some(a))
        }),
        Some(a) => (vp8_enc::encode(src, p, runner), Some(alpha_enc::encode(a, w, h, ap, runner))),
        None => (vp8_enc::encode(src, p, runner), None),
    };
    Ok((vp8?, alph.transpose()?))
}

/// The `VP8 ` frame of a raster (checked by the caller: not empty, at most 16 383 on a side, options in range) at
/// the options' quality, and its `ALPH` chunk data when a pixel is not opaque.
pub(crate) fn vp8_stream(
    r: &Raster,
    opts: &EncodeOptions,
    l: &LossyOptions,
) -> Result<(Vec<u8>, Option<Vec<u8>>), ImagingError> {
    let runner = Runner::new(opts.threads);
    let mut own = None;
    let (src, plane) = csp::convert(csp_source(r, &mut own)?, opts.exact, &runner)?;
    drop(own);
    let (vp8, alph) = frame_and_alpha(&src, plane.as_deref(), (&params(l, quality256(l)), &alpha_params(l)), &runner)?;
    Ok((vp8.data, alph))
}

/// A lossy file from its frame, alpha data and metadata chunks.
fn lossy_container(
    w: u32,
    h: u32,
    vp8: &[u8],
    alph: Option<&[u8]>,
    (icc, exif, xmp): &MetaChunks,
) -> Result<Vec<u8>, ImagingError> {
    let mut body = Vec::new();
    if icc.is_some() || exif.is_some() || xmp.is_some() || alph.is_some() {
        let mut flags = 0u8;
        for (set, flag) in [
            (icc.is_some(), super::ICC_FLAG),
            (alph.is_some(), super::ALPHA_FLAG),
            (exif.is_some(), super::EXIF_FLAG),
            (xmp.is_some(), super::XMP_FLAG),
        ] {
            if set {
                flags |= flag;
            }
        }
        let mut x = vec![flags, 0, 0, 0];
        x.extend_from_slice(&(w - 1).to_le_bytes()[..3]);
        x.extend_from_slice(&(h - 1).to_le_bytes()[..3]);
        chunk(&mut body, b"VP8X", &x);
        if let Some(d) = icc {
            chunk(&mut body, b"ICCP", d);
        }
        if let Some(d) = alph {
            chunk(&mut body, b"ALPH", d);
        }
        chunk(&mut body, b"VP8 ", vp8);
        if let Some(d) = exif {
            chunk(&mut body, b"EXIF", d);
        }
        if let Some(d) = xmp {
            chunk(&mut body, b"XMP ", d);
        }
    } else {
        chunk(&mut body, b"VP8 ", vp8);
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
    Ok(out)
}

/// Whether `file` decodes to at least `db256` / 256 dB of PSNR against the RGBA bytes `px` (RGB, or with alpha
/// the colour times alpha and the alpha), and the squared error found (integers only: the threshold is
/// `65025 n 10^(-db / 10)` in fixed point).
fn psnr_at_least(file: &[u8], px: &[u8], db256: u32) -> Result<(bool, u64, u64), ImagingError> {
    let d = super::decode(file, &Default::default())?.raster;
    let got = rgba(&d)?;
    let alpha = px.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
    let (mut sse, mut n) = (0u64, 0u64);
    let pre = |c: u8, a: u8| (c as u32 * a as u32 + 127) / 255;
    for (a, b) in px.as_chunks::<4>().0.iter().zip(got.as_chunks::<4>().0) {
        if alpha {
            for c in 0..3 {
                let e = pre(a[c], a[3]) as i64 - pre(b[c], b[3]) as i64;
                sse += (e * e) as u64;
            }
            let e = a[3] as i64 - b[3] as i64;
            sse += (e * e) as u64;
            n += 4;
        } else {
            for c in 0..3 {
                let e = a[c] as i64 - b[c] as i64;
                sse += (e * e) as u64;
            }
            n += 3;
        }
    }
    // 10^(-db / 10) = 2^(-db / 10 * log2 10)
    let l10 = vp8_enc::log2_q32(10 << 32) as i128;
    let e = ((((db256 as i128) << 24) * l10) >> 32) / 10;
    let f = vp8_enc::exp2_q32(-(e as i64)) as u128;
    let limit = ((65025u128 * n as u128 * f) >> 32) as u64;
    Ok((sse <= limit, sse, n))
}

/// Writes a lossy file.
fn lossy_file(
    r: &Raster,
    meta: &ImageMeta,
    opts: &EncodeOptions,
    l: &LossyOptions,
) -> Result<(Vec<u8>, EncodeStats), ImagingError> {
    let (w, h) = (r.width(), r.height());
    if w > MAX_LOSSY_SIDE || h > MAX_LOSSY_SIDE {
        return Err(ImagingError::invalid(format!(
            "a lossy WebP image is at most {MAX_LOSSY_SIDE} x {MAX_LOSSY_SIDE} pixels; this one is {w} x {h}"
        )));
    }
    let runner = Runner::new(opts.threads);
    let mut own = None;
    let (src, plane) = csp::convert(csp_source(r, &mut own)?, opts.exact, &runner)?;
    drop(own);
    // the source's pixels only for a PSNR target
    let px = if matches!(l.target, Target::Psnr(_)) { rgba(r)? } else { Vec::new() };
    let chunks = meta_chunks(meta, opts);
    let ap = alpha_params(l);
    let q0 = quality256(l);
    let (first, alph) = frame_and_alpha(&src, plane.as_deref(), (&params(l, q0), &ap), &runner)?;
    let file = |vp8: &[u8]| lossy_container(w, h, vp8, alph.as_deref(), &chunks);
    let out = match l.target {
        Target::None => (file(&first.data)?, first.data.len()),
        target => {
            // a bisection over quality (1/256 steps) from the options' quality: the side of the target decides
            // the half; kept: the best file meeting the target, else the closest one
            let (mut lo, mut hi) = (0u32, 25600u32);
            let mut q = q0;
            let mut best: Option<(Vec<u8>, usize, u64)> = None;
            let mut fallback: Option<(Vec<u8>, usize, u64)> = None;
            let mut data = first.data;
            for pass in 0..l.passes {
                if pass > 0 {
                    data = vp8_enc::encode(&src, &params(l, q), &runner)?.data;
                }
                let f = file(&data)?;
                let size = f.len() as u64;
                let up = match target {
                    Target::Size(max) => {
                        if size <= max {
                            // the largest file that fits
                            if best.as_ref().is_none_or(|b| size > b.2) {
                                best = Some((f, data.len(), size));
                            }
                            true
                        } else {
                            if fallback.as_ref().is_none_or(|b| size < b.2) {
                                fallback = Some((f, data.len(), size));
                            }
                            false
                        }
                    }
                    Target::Psnr(db) => {
                        let (ok, sse, n) = psnr_at_least(&f, &px, (db * 256.0).round() as u32)?;
                        if ok {
                            // the smallest file that reaches it
                            if best.as_ref().is_none_or(|b| size < b.2) {
                                best = Some((f, data.len(), size));
                            }
                            false
                        } else {
                            // the smallest error per sample (in 1/2^20 steps)
                            let err = (((sse as u128) << 20) / n.max(1) as u128).min(u64::MAX as u128) as u64;
                            if fallback.as_ref().is_none_or(|b| err < b.2) {
                                fallback = Some((f, data.len(), err));
                            }
                            true
                        }
                    }
                    Target::None => unreachable!("handled above"),
                };
                if up {
                    lo = q;
                } else {
                    hi = q;
                }
                let next = lo + (hi - lo) / 2;
                if hi <= lo + 1 || next == q {
                    break;
                }
                q = next;
            }
            let (f, n, _) = best.or(fallback).expect("at least one pass");
            (f, n)
        }
    };
    let stats = EncodeStats { bytes: out.1 as u64, ..EncodeStats::default() };
    Ok((out.0, stats))
}
