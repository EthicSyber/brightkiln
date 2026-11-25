//! Animated WebP: reading every `ANMF` frame and writing animations with the lossless and lossy encoders.

use super::encode::{
    chunk, meta_chunks, vp8_stream, vp8l_stream, EncodeOptions, Force, FrameCoding, FrameKind, LossyOptions,
    MAX_LOSSY_SIDE, MAX_SIDE,
};
use super::riff::{self, Chunk};
use super::{
    image_info, is_image, le24, lossless, lossy, metadata, parse, soft, DecodeOptions, File, WebpHeader, ALPHA_FLAG,
    ANIMATION_FLAG, EXIF_FLAG, ICC_FLAG, XMP_FLAG,
};
use crate::imaging::anim::{changed, frame_rgba8, has_alpha};
use crate::imaging::layout;
use crate::imaging::{
    AnimFrame, AnimatedRaster, Blend, ComposeOptions, Delay, Depth, Dispose, ErrorKind, FrameLayout, ImagingError,
    Mode, PixelFormat, Raster,
};

/// A decoded animated WebP file, from [`decode_animated`].
#[derive(Clone, Debug)]
pub struct DecodedAnimation {
    /// The animation.
    pub animation: AnimatedRaster,
    /// The file's description.
    pub header: WebpHeader,
    /// Problems that were skipped, each with the byte where it was found.
    pub warnings: Vec<ImagingError>,
}

/// One `ANMF` frame read: its place and timing, and its image.
fn frame(
    f: &File,
    a: &Chunk,
    opts: &DecodeOptions,
    warnings: &mut Vec<ImagingError>,
) -> Result<AnimFrame, ImagingError> {
    let (cw, ch) = (f.header.width, f.header.height);
    let d = a.data;
    if d.len() < 16 {
        return Err(ImagingError::format("ANMF chunk is too short").at(a.at));
    }
    let (x, y, w, h) = (le24(d) * 2, le24(&d[3..]) * 2, le24(&d[6..]) + 1, le24(&d[9..]) + 1);
    if x as u64 + w as u64 > cw as u64 || y as u64 + h as u64 > ch as u64 {
        return Err(ImagingError::format("ANMF frame does not fit on the canvas").at(a.data_at()));
    }
    let ms = le24(&d[12..]);
    let flags = d[15];
    let subs = riff::chunks(&d[16..], a.data_at() + 16, &opts.limits, opts.strict, warnings)?;
    let Some(pos) = subs.iter().position(is_image) else {
        return Err(ImagingError::format("ANMF frame has no image data").at(a.at));
    };
    let img = subs[pos];
    let alph = subs[..pos].iter().rev().find(|c| &c.id == b"ALPH").copied();
    let (iw, ih, is_lossless, hint) = image_info(&img)?;
    if (iw, ih) != (w, h) {
        return Err(
            ImagingError::format(format!("ANMF frame is {w} x {h}, but its image is {iw} x {ih}")).at(img.data_at())
        );
    }
    opts.limits.check(w as u64, h as u64).map_err(|e| e.at(a.at))?;
    let one = File {
        image: img,
        alph: if is_lossless { None } else { alph },
        frame: None,
        iccp: None,
        exif: None,
        xmp: None,
        anmf: Vec::new(),
        anim: None,
        ..*f
    };
    let raster = if is_lossless {
        lossless(&one, hint || f.alpha_flag, true, opts, warnings)?
    } else {
        lossy(&one, one.alph.is_some(), opts, warnings)?
    };
    Ok(AnimFrame {
        raster,
        x,
        y,
        delay: Delay::from_ms(ms),
        dispose: if flags & 1 == 1 { Dispose::Background } else { Dispose::None },
        blend: if flags & 2 == 2 { Blend::Source } else { Blend::Over },
    })
}

/// Reads every frame of an animated WebP file; a WebP file that is not animated gives its image as one frame
/// filling the canvas, played once.
///
/// - Frames are kept as stored: lossless frames as [`decode`](super::decode) gives a lossless image (RGB, RGBA,
///   or indexed for palette images unless [`DecodeOptions::expand_palette`]), lossy ones as RGB, or RGBA with an
///   `ALPH` chunk. Durations are milliseconds; each frame is drawn over the canvas ([`Blend::Over`]) or replaces
///   it ([`Blend::Source`]), and is left or cleared ([`Dispose::Background`]) afterwards.
/// - The `ANIM` chunk gives [`AnimatedRaster::background`] (players, and [`AnimatedRaster::canvases`] by
///   default, use a transparent background instead) and [`AnimatedRaster::plays`] (the loop count: 0 for
///   forever, otherwise the number of times it plays).
/// - Compose with [`OverMath::Libwebp`](crate::imaging::OverMath::Libwebp) for canvases equal to libwebp's.
/// - The EXIF orientation is not applied to animations; it stays in [`ImageMeta::orientation`](
///   crate::imaging::ImageMeta::orientation).
/// - A problem in the first frame is an error, as for [`decode`](super::decode); a frame after it that is
///   damaged (or does not fit on the canvas) ends the animation there with a warning; a missing or short `ANIM`
///   chunk, or a second one, is a warning unless [`DecodeOptions::strict`].
/// - [`Limits::max_frames`](crate::imaging::Limits::max_frames) and
///   [`Limits::max_animation_bytes`](crate::imaging::Limits::max_animation_bytes) bound the frames.
///
/// ```
/// use brightkiln::imaging::{webp, AnimFrame, AnimatedRaster, Delay, PixelFormat, Raster};
///
/// let mut anim = AnimatedRaster::new(4, 4);
/// anim.plays = 3;
/// for v in [0.0, 1.0] {
///     let mut f = Raster::new(4, 4, PixelFormat::RGB8).unwrap();
///     f.fill([v, 0.5, 0.25, 1.0]);
///     anim.frames.push(AnimFrame::new(f, Delay::from_ms(80)));
/// }
/// let file = webp::encode_animated(&anim, &webp::EncodeOptions::default()).unwrap();
/// let back = webp::decode_animated(&file, &webp::DecodeOptions::default()).unwrap();
/// assert!(back.header.animated && back.warnings.is_empty());
/// assert_eq!((back.animation.frames.len(), back.animation.plays), (2, 3));
/// assert_eq!(back.animation.frames[1].delay, Delay::from_ms(80));
/// ```
pub fn decode_animated(bytes: &[u8], opts: &DecodeOptions) -> Result<DecodedAnimation, ImagingError> {
    let mut warnings = Vec::new();
    let f = parse(bytes, &opts.limits, opts.strict, &mut warnings)?;
    let header = f.header;
    if !header.animated {
        let d = super::decode(bytes, opts)?;
        let animation = AnimatedRaster::still_image(d.raster, d.meta);
        return Ok(DecodedAnimation { animation, header: d.header, warnings: d.warnings });
    }
    opts.limits.check(header.width as u64, header.height as u64).map_err(|e| e.at(0))?;
    let (mut background, mut plays) = (None, 0);
    match f.anim {
        Some(c) if c.data.len() >= 6 => {
            let d = c.data;
            background = Some([d[2], d[1], d[0], d[3]]);
            plays = u16::from_le_bytes([d[4], d[5]]) as u32;
        }
        Some(c) => soft(opts.strict, &mut warnings, ImagingError::format("ANIM chunk is too short").at(c.at))?,
        None => soft(opts.strict, &mut warnings, ImagingError::format("WebP animation has no ANIM chunk").at(12))?,
    }
    if f.anims > 1 {
        let e = ImagingError::format("WebP file has a second ANIM chunk (ignored)").at(12);
        soft(opts.strict, &mut warnings, e)?;
    }
    let mut frames: Vec<AnimFrame> = Vec::with_capacity(f.anmf.len());
    let mut total = 0u64;
    for (i, a) in f.anmf.iter().enumerate() {
        let mut fw = Vec::new();
        let r = frame(&f, a, opts, &mut fw);
        let r = r.and_then(|fr| {
            let bytes =
                fr.raster.width() as u64 * fr.raster.height() as u64 * fr.raster.format().bytes_per_pixel() as u64;
            opts.limits.check_frame(i, total, bytes).map_err(|e| e.at(a.at))?;
            total += bytes;
            Ok(fr)
        });
        match r {
            Ok(fr) => {
                warnings.append(&mut fw);
                frames.push(fr);
            }
            Err(e) if i == 0 || e.kind == ErrorKind::Limit => return Err(e),
            Err(e) => {
                let at = e.offset.unwrap_or(a.at);
                let e = ImagingError::format(format!("WebP frame {i}: {}; the animation ends there", e.message));
                warnings.push(e.at(at));
                break;
            }
        }
    }
    let mo = DecodeOptions { apply_orientation: false, ..*opts };
    let (_, meta) = metadata(&f, Raster::new(1, 1, PixelFormat::RGB8)?, &mo, &mut warnings)?;
    let animation =
        AnimatedRaster { width: header.width, height: header.height, frames, plays, background, still: None, meta };
    Ok(DecodedAnimation { animation, header, warnings })
}

/// A frame ready to be written.
struct Out {
    /// The frame's image chunks (`VP8L`, or `ALPH` and `VP8 `), as written in the `ANMF` chunk.
    stream: Vec<u8>,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    ms: u32,
    source: bool,
    clear: bool,
    alpha: bool,
}

/// Pixels of the canvas `c` (8-bit RGBA), or clear ones when there is none.
fn canvas_px(c: Option<&Raster>, x: u32, y: u32, out: &mut [u8]) {
    match c {
        Some(r) => r.raw_row(x, y, out),
        None => out.fill(0),
    }
}

/// A frame at (`x`, `y`) widened left and up to even offsets: the added column and row are clear, or taken from
/// the canvas `before` (clear when there is none) with `from_canvas`. Returns the widened 8-bit RGBA raster and
/// its place, or `None` when `need_clear` and a pixel of `before` under the added ones is not transparent black.
fn widen(
    r: &Raster,
    (x, y): (u32, u32),
    from_canvas: bool,
    need_clear: bool,
    before: Option<&Raster>,
) -> Result<Option<(Raster, u32, u32)>, ImagingError> {
    let (dx, dy) = (x & 1, y & 1);
    let (x0, y0) = (x - dx, y - dy);
    let (fw, fh) = (r.width() as usize, r.height() as usize);
    let (w, h) = (fw + dx as usize, fh + dy as usize);
    let src = frame_rgba8(r)?;
    let mut buf = crate::imaging::raster::alloc_zeroed(w * h * 4)?;
    for (j, row) in src.chunks_exact(fw * 4).enumerate() {
        let at = ((j + dy as usize) * w + dx as usize) * 4;
        buf[at..at + fw * 4].copy_from_slice(row);
    }
    let mut strip = vec![0u8; w * 4];
    let put = |px: &mut [u8], from: &[u8]| -> bool {
        if need_clear && from.iter().any(|&v| v != 0) {
            return false;
        }
        if from_canvas {
            px.copy_from_slice(from);
        }
        true
    };
    if dy == 1 {
        canvas_px(before, x0, y0, &mut strip);
        for (px, from) in buf[..w * 4].as_chunks_mut::<4>().0.iter_mut().zip(strip.as_chunks::<4>().0) {
            if !put(px, from) {
                return Ok(None);
            }
        }
    }
    if dx == 1 {
        let mut one = [0u8; 4];
        for j in dy as usize..h {
            canvas_px(before, x0, y0 + j as u32, &mut one);
            let at = j * w * 4;
            if !put(&mut buf[at..at + 4], &one) {
                return Ok(None);
            }
        }
    }
    Ok(Some((Raster::from_bytes(w as u32, h as u32, PixelFormat::RGBA8, &buf)?, x0, y0)))
}

/// A budget of bytes for writing frames: once their streams pass it, writing stops ([`Cap::stopped`]).
struct Cap {
    left: Option<usize>,
    stopped: bool,
}

impl Cap {
    fn new(cap: Option<usize>) -> Cap {
        Cap { left: cap, stopped: false }
    }

    /// Takes a frame's stream (and its `ANMF` header) from the budget; true when that passes it.
    fn take(&mut self, stream: usize) -> bool {
        if let Some(l) = self.left.as_mut() {
            let n = stream + 24;
            if n > *l {
                self.stopped = true;
                return true;
            }
            *l -= n;
        }
        false
    }
}

/// Frames already encoded, by index (4k4c2): the rebuilt animation's frames, kept so that writing the frames as
/// given encodes again only those that differ. A frame's stream depends only on its index, its raster and the
/// options, so a frame with the same index and raster gets the same bytes.
#[derive(Default)]
struct Memo {
    record: bool,
    frames: Vec<Option<(Raster, Vec<u8>, bool)>>,
}

#[cfg(test)]
thread_local! {
    /// Frames whose stream was taken from the rebuilt animation's instead of being encoded again.
    static REUSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Memo {
    /// Frame `i`'s chunks ([`encode_frame`]), from the memo when it holds frame `i` with this raster.
    fn frame(&mut self, i: usize, r: &Raster, opts: &EncodeOptions) -> Result<(Vec<u8>, bool), ImagingError> {
        if let Some(Some((raster, stream, alpha))) = self.frames.get(i) {
            if same_frame(raster, r)? {
                #[cfg(test)]
                REUSED.with(|n| n.set(n.get() + 1));
                return Ok((stream.clone(), *alpha));
            }
        }
        let (stream, alpha) = encode_frame(i, r, opts)?;
        if self.record {
            if self.frames.len() <= i {
                self.frames.resize_with(i + 1, || None);
            }
            self.frames[i] = Some((r.clone(), stream.clone(), alpha));
        }
        Ok((stream, alpha))
    }
}

/// Whether two frames are encoded to the same chunks: the same raster, or two 8-bit sRGB RGB or RGBA rasters of the
/// same pixels (the encoders read both as the same RGBA, opaque RGBA with no alpha plane and no alpha flag, as RGB:
/// the rebuild gives opaque frames as RGB, writing a widened frame gives RGBA).
fn same_frame(a: &Raster, b: &Raster) -> Result<bool, ImagingError> {
    if a == b {
        return Ok(true);
    }
    let plain = |f: PixelFormat| f == PixelFormat::RGB8 || f == PixelFormat::RGBA8;
    if !plain(a.format()) || !plain(b.format()) || (a.width(), a.height()) != (b.width(), b.height()) {
        return Ok(false);
    }
    Ok(frame_rgba8(a)? == frame_rgba8(b)?)
}

fn check_side(i: usize, w: u32, h: u32, max: u32) -> Result<(), ImagingError> {
    if w > max || h > max {
        let what = if max == MAX_SIDE { "a WebP frame" } else { "a lossy WebP frame" };
        return Err(ImagingError::invalid(format!(
            "frame {i} is {w} x {h}, but {what} is at most {max} x {max} pixels"
        )));
    }
    Ok(())
}

/// The kinds frame `i` is tried as.
fn kinds(i: usize, opts: &EncodeOptions) -> &'static [FrameKind] {
    const LOSSLESS: &[FrameKind] = &[FrameKind::Lossless];
    const LOSSY: &[FrameKind] = &[FrameKind::Lossy];
    const BOTH: &[FrameKind] = &[FrameKind::Lossless, FrameKind::Lossy];
    match &opts.frames {
        FrameCoding::AsStill if opts.lossy.is_some() => LOSSY,
        FrameCoding::AsStill => LOSSLESS,
        FrameCoding::Smaller => BOTH,
        FrameCoding::Each(v) => match v.get(i) {
            Some(FrameKind::Lossy) => LOSSY,
            _ => LOSSLESS,
        },
    }
}

/// Frame `i`'s image chunks (the smallest of its kinds) and whether a pixel is not opaque; checks its size.
fn encode_frame(i: usize, r: &Raster, opts: &EncodeOptions) -> Result<(Vec<u8>, bool), ImagingError> {
    let (w, h) = (r.width(), r.height());
    let ks = kinds(i, opts);
    let lossy = ks.contains(&FrameKind::Lossy);
    check_side(i, w, h, if lossy { MAX_LOSSY_SIDE } else { MAX_SIDE })?;
    let mut best: Option<(Vec<u8>, bool)> = None;
    for k in ks {
        let mut c = Vec::new();
        let alpha = match k {
            FrameKind::Lossless => {
                let (s, _, alpha) = vp8l_stream(r, opts, &Force::default())?;
                chunk(&mut c, b"VP8L", &s);
                alpha
            }
            FrameKind::Lossy => {
                let l = opts.lossy.clone().unwrap_or_default();
                let (vp8, alph) = vp8_stream(r, opts, &l)?;
                if let Some(a) = &alph {
                    chunk(&mut c, b"ALPH", a);
                }
                chunk(&mut c, b"VP8 ", &vp8);
                alph.is_some()
            }
        };
        if best.as_ref().is_none_or(|b| c.len() < b.0.len()) {
            best = Some((c, alpha));
        }
    }
    Ok(best.expect("one kind at least"))
}

fn ms(d: Delay) -> u32 {
    d.ms_rounded().min(0xFF_FFFF) as u32
}

/// How the writer composes canvases: as libwebp does, so a file plays the same whichever way it was written.
fn libwebp() -> ComposeOptions {
    ComposeOptions { over: crate::imaging::OverMath::Libwebp, ..ComposeOptions::default() }
}

/// The frames as they are, widened where their offsets are odd; `None` when the animation must be written from
/// its composed canvases instead.
fn direct(
    anim: &AnimatedRaster,
    opts: &EncodeOptions,
    cap: &mut Cap,
    memo: &mut Memo,
) -> Result<Option<Vec<Out>>, ImagingError> {
    if anim.frames.iter().skip(1).any(|f| f.dispose == Dispose::Previous) {
        return Ok(None);
    }
    let odd = anim.frames.iter().any(|f| (f.x | f.y) & 1 == 1);
    let mut pics = if odd { Some(anim.canvases(&libwebp())?) } else { None };
    let mut before: Option<Raster> = None;
    // the frames as they will be written
    let mut written = AnimatedRaster::new(anim.width, anim.height);
    for f in &anim.frames {
        let clear = f.dispose != Dispose::None;
        let (raster, x, y) = if (f.x | f.y) & 1 == 1 {
            match widen(&f.raster, (f.x, f.y), f.blend == Blend::Source, clear, before.as_ref())? {
                Some(w) => w,
                None => return Ok(None),
            }
        } else {
            (f.raster.clone(), f.x, f.y)
        };
        let dispose = if clear { Dispose::Background } else { Dispose::None };
        written.frames.push(AnimFrame { raster, x, y, dispose, ..f.clone() });
        if let Some(p) = pics.as_mut() {
            let mut pic = p.next().unwrap_or_else(|| Err(ImagingError::invalid("no canvas")))?;
            if clear {
                let rect = f.rect();
                let zeros = vec![0u8; rect.w as usize * rect.h as usize * 4];
                pic.write_rect(rect, PixelFormat::RGBA8, &zeros, rect.w as usize * 4)?;
            }
            before = Some(pic);
        }
    }
    // libwebp decides from the frames as written which ones it draws without blending (key frames, and pixels
    // inside a cleared frame): a widened frame, or Previous on the first frame written as Background, can change
    // that where pixels are not opaque, so then the frames must play as the animation does
    if anim.frames.iter().any(|f| has_alpha(&f.raster)) && !plays_the_same(anim, &written)? {
        return Ok(None);
    }
    let mut out = Vec::with_capacity(written.frames.len());
    for (i, (f, g)) in written.frames.iter().zip(&anim.frames).enumerate() {
        let (w, h) = (f.raster.width(), f.raster.height());
        let (stream, alpha) = memo.frame(i, &f.raster, opts)?;
        if cap.take(stream.len()) {
            return Ok(Some(out));
        }
        let (source, clear) = (g.blend == Blend::Source, f.dispose != Dispose::None);
        out.push(Out { stream, x: f.x, y: f.y, w, h, ms: ms(g.delay), source, clear, alpha });
    }
    Ok(Some(out))
}

#[cfg(test)]
thread_local! {
    /// How many times writing the frames as given stopped early, and how many times it was smaller.
    static STOPPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static AS_GIVEN_SMALLER: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The WebP side of [`layout::rebuild`]: 8-bit RGB or RGBA frames (or indices into the frames' one palette), estimated by
/// the lossless encoder at effort 0 (lossy frames: the lossy one at effort 0), over a sample of rows.
struct Webp<'a> {
    opts: &'a EncodeOptions,
    palette: Option<(Vec<[u8; 4]>, layout::Lookup, Option<u8>)>,
}

impl layout::Target for Webp<'_> {
    fn fit(&self, px: &[u8], w: u32, h: u32) -> Result<Option<Raster>, ImagingError> {
        if w > MAX_LOSSY_SIDE || h > MAX_LOSSY_SIDE {
            return Ok(None);
        }
        if let Some((pal, index, clear)) = &self.palette {
            let idx: Option<Vec<u8>> =
                px.as_chunks::<4>().0.iter().map(|p| index.get(*p).or(if p[3] == 0 { *clear } else { None })).collect();
            if let Some(idx) = idx {
                let mut r = Raster::from_bytes(w, h, PixelFormat::new(Mode::Indexed, Depth::U8), &idx)?;
                r.set_palette(pal.clone())?;
                return Ok(Some(r));
            }
        }
        // opaque pixels without alpha, so the file says no more alpha than the frames as given
        let quads = px.as_chunks::<4>().0;
        if quads.iter().all(|p| p[3] == 255) {
            let rgb: Vec<u8> = quads.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
            return Raster::from_bytes(w, h, PixelFormat::RGB8, &rgb).map(Some);
        }
        Raster::from_bytes(w, h, PixelFormat::RGBA8, px).map(Some)
    }

    fn estimate(&mut self, i: usize, r: &Raster) -> Result<u64, ImagingError> {
        let (part, all, taken) = layout::sampled(r)?;
        let r = part.as_ref().unwrap_or(r);
        let mut best = u64::MAX;
        for k in kinds(i, self.opts) {
            let n = match k {
                FrameKind::Lossless => {
                    let o = EncodeOptions { effort: 0, ..self.opts.clone() };
                    vp8l_stream(r, &o, &Force::default())?.0.len()
                }
                FrameKind::Lossy => {
                    let l = self.opts.lossy.clone().unwrap_or_default();
                    let (vp8, alph) = vp8_stream(r, self.opts, &LossyOptions { effort: 0, ..l })?;
                    vp8.len() + alph.map_or(0, |a| a.len())
                }
            };
            best = best.min(n as u64);
        }
        Ok(best.saturating_mul(all) / taken)
    }

    fn over_ok(&self, i: usize) -> bool {
        // a lossy frame keeps its clear pixels clear only when its alpha is lossless
        let lossy_alpha = self.opts.lossy.as_ref().map_or(100, |l| l.alpha.quality);
        lossy_alpha == 100 || !kinds(i, self.opts).contains(&FrameKind::Lossy)
    }
}

/// The animation with its frames rebuilt (see [`FrameLayout::Optimized`]), or `None` when it is best written as
/// given.
fn optimized(anim: &AnimatedRaster, opts: &EncodeOptions) -> Result<Option<AnimatedRaster>, ImagingError> {
    let pal = anim.frames[0].raster.palette();
    let shared = anim.frames.iter().all(|f| f.raster.format().mode == Mode::Indexed && f.raster.palette() == pal);
    let palette = (shared && !pal.is_empty()).then(|| {
        let clear = pal.iter().position(|c| c[3] == 0).map(|k| k as u8);
        (pal.to_vec(), layout::Lookup::new(pal), clear)
    });
    // Over frames with clear pixels only where the file says it has alpha anyway (a frame with a pixel not
    // opaque, or a first frame not covering the canvas), so readers see no more alpha than in the frames as given
    let f0 = &anim.frames[0];
    let mut over = (f0.x, f0.y, f0.raster.width(), f0.raster.height()) != (0, 0, anim.width, anim.height);
    for f in &anim.frames {
        if over {
            break;
        }
        over = has_alpha(&f.raster) && frame_rgba8(&f.raster)?.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
    }
    let rules = layout::Rules { wide: false, previous: false, even: true, over, libwebp: true, crop_first: true };
    let Some(frames) = layout::rebuild(anim, &rules, &mut Webp { opts, palette })? else {
        return Ok(None);
    };
    let rebuilt = AnimatedRaster { frames, still: None, ..AnimatedRaster::new(anim.width, anim.height) };
    let rebuilt = AnimatedRaster { plays: anim.plays, background: anim.background, meta: anim.meta.clone(), ..rebuilt };
    // the last guard: the rebuilt frames play as the animation does in libwebp (else they are written as given)
    if !plays_the_same(anim, &rebuilt)? {
        #[cfg(test)]
        GUARD.with(|n| n.set(n.get() + 1));
        return Ok(None);
    }
    Ok(Some(rebuilt))
}

#[cfg(test)]
thread_local! {
    /// How many rebuilt animations the last guard sent back to the frames as given.
    static GUARD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether two animations on one canvas give the same canvases composed as libwebp does (colour under clear pixels
/// not counted).
fn plays_the_same(a: &AnimatedRaster, b: &AnimatedRaster) -> Result<bool, ImagingError> {
    for (p, q) in a.canvases(&libwebp())?.zip(b.canvases(&libwebp())?) {
        let (p, q) = (p?.to_bytes(), q?.to_bytes());
        let same = |u: &[u8; 4], v: &[u8; 4]| u == v || (u[3] == 0 && v[3] == 0);
        if !p.as_chunks::<4>().0.iter().zip(q.as_chunks::<4>().0).all(|(u, v)| same(u, v)) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The animation from its composed canvases: each frame the rectangle that changed, drawn with
/// [`Blend::Source`] and left in place, widened from the canvas before it where its offsets are odd.
fn composed(
    anim: &AnimatedRaster,
    opts: &EncodeOptions,
    cap: &mut Cap,
    memo: &mut Memo,
) -> Result<Vec<Out>, ImagingError> {
    let mut prev: Option<Raster> = None;
    let mut out = Vec::with_capacity(anim.frames.len());
    for (i, (pic, f)) in anim.canvases(&libwebp())?.zip(&anim.frames).enumerate() {
        let pic = pic?;
        let (r, x, y) = match &prev {
            None => (pic.clone(), 0, 0),
            Some(p) => changed(p, &pic)?,
        };
        let (r, x, y) = if (x | y) & 1 == 1 {
            widen(&r, (x, y), true, false, prev.as_ref())?.unwrap_or((r, x, y))
        } else {
            (r, x, y)
        };
        let (w, h) = (r.width(), r.height());
        let (stream, alpha) = memo.frame(i, &r, opts)?;
        if cap.take(stream.len()) {
            return Ok(out);
        }
        out.push(Out { stream, x, y, w, h, ms: ms(f.delay), source: true, clear: false, alpha });
        prev = Some(pic);
    }
    Ok(out)
}

/// Writes an animation as an animated WebP file, each frame as [`EncodeOptions::frames`] says (by default as
/// [`encode`](super::encode) writes a still: lossless, or lossy when [`EncodeOptions::lossy`] is set; a lossy
/// target is not used), with the ICC profile, EXIF and XMP of [`AnimatedRaster::meta`] as
/// [`encode`](super::encode) writes them.
///
/// - Frames are written as they are, with their blending and their disposal ([`Dispose::Previous`] on frame 0
///   is written as [`Dispose::Background`], the same on a clear canvas). WebP frames start at even offsets: a
///   frame at an odd one is widened by a pixel left or up, the pixels added clear for a [`Blend::Over`] frame and
///   taken from the canvas before it for a [`Blend::Source`] frame, so the canvases are unchanged.
/// - Animations WebP cannot say that way are written from their composed canvases: each frame the rectangle that
///   changed, replacing what was there. That is a [`Dispose::Previous`] frame after the first, a widened frame
///   cleared afterwards over pixels that were not clear, and frames that, as written (widened, or Previous on the
///   first frame written as Background), libwebp would draw differently: it draws some frames after a cleared one
///   without blending, which matters where pixels are not opaque.
/// - Where the writer composes (those canvases, and the pixels added to a widened [`Blend::Source`] frame), it
///   composes as libwebp does ([`OverMath::Libwebp`](crate::imaging::OverMath::Libwebp)), the rounding players
///   use for frames written as they are, so a file plays the same whichever way it was written. Composing a file
///   of lossless frames with [`OverMath::Libwebp`](crate::imaging::OverMath::Libwebp) gives the animation's own
///   canvases composed that way (with [`OverMath::Exact`](crate::imaging::OverMath::Exact) too where frames were
///   written as they are); lossy frames give canvases close to them, not the same (and, with
///   [`EncodeOptions::exact`] off, other colours under clear pixels).
/// - With [`EncodeOptions::frame_layout`] at [`FrameLayout::Optimized`] (the default), the frames are rebuilt
///   from the canvases composed as libwebp does: the first frame cropped to what is not clear, then each frame
///   the frame as given (at even offsets) or the rectangle that changed (widened to even offsets), drawn with
///   [`Blend::Source`] or with [`Blend::Over`] and its unchanged pixels clear (only where every changed pixel is
///   opaque, the frames as given already make the file say it has alpha, and, for a lossy frame, its alpha is
///   lossless: `alpha.quality` 100), after the frame before it is left or cleared, whichever is smallest by a
///   quick estimate (the lossless encoder at effort 0, or the lossy one at effort 0 for lossy frames, over a
///   sample of rows); a frame that changes nothing becomes 1 x 1. Every candidate is drawn as libwebp would draw
///   it (its key frames, and its unblended pixels inside a cleared frame) and kept only when it gives the
///   canvas, and the rebuilt frames are composed once more and compared before they are written. Frames keep
///   their kinds ([`FrameCoding`]), the frame count and their durations; the file shows the same canvases in
///   libwebp (lossless frames; the colour under clear pixels aside) and is never larger than with
///   [`FrameLayout::AsGiven`], whose file is written instead when it is smaller. [`FrameLayout::AsGiven`] writes
///   the frames as the rest of this list says.
/// - Durations are rounded to milliseconds (at most 16 777 215); [`AnimatedRaster::plays`] becomes the loop count
///   (at most 65 535) and [`AnimatedRaster::background`] the background colour (transparent black when unset).
/// - Errors: a canvas over 16 777 216 pixels on a side, a frame (after widening) over 16 384 (16 383 for a lossy
///   one), an option out of its range, a [`FrameCoding::Each`] list whose length is not the frame count.
///
/// ```
/// use brightkiln::imaging::{webp, AnimFrame, AnimatedRaster, Blend, ComposeOptions, Delay, PixelFormat, Raster};
///
/// let mut anim = AnimatedRaster::new(9, 9);
/// let mut bg = Raster::new(9, 9, PixelFormat::RGB8).unwrap();
/// bg.fill([0.0, 0.0, 1.0, 1.0]);
/// anim.frames.push(AnimFrame::new(bg, Delay::from_ms(100)));
/// let mut dot = Raster::new(2, 2, PixelFormat::RGBA8).unwrap();
/// dot.fill([1.0, 1.0, 0.0, 1.0]);
/// // an odd offset: written as a 3 x 3 frame at (2, 2), its added pixels clear
/// anim.frames.push(AnimFrame { x: 3, y: 3, blend: Blend::Over, ..AnimFrame::new(dot, Delay::from_ms(100)) });
/// let file = webp::encode_animated(&anim, &webp::EncodeOptions::default()).unwrap();
/// let back = webp::decode_animated(&file, &webp::DecodeOptions::default()).unwrap().animation;
/// assert_eq!((back.frames[1].x, back.frames[1].raster.width()), (2, 3));
/// let o = ComposeOptions::default();
/// assert_eq!(back.compose_frame(1, &o).unwrap(), anim.compose_frame(1, &o).unwrap());
///
/// // the first frame lossy, the second lossless
/// let o = webp::EncodeOptions { frames: webp::FrameCoding::Each(vec![webp::FrameKind::Lossy, webp::FrameKind::Lossless]), ..Default::default() };
/// let file = webp::encode_animated(&anim, &o).unwrap();
/// assert_eq!(webp::decode_animated(&file, &webp::DecodeOptions::default()).unwrap().animation.frames.len(), 2);
/// ```
pub fn encode_animated(anim: &AnimatedRaster, opts: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    anim.validate()?;
    let (cw, ch) = (anim.width, anim.height);
    if cw > 1 << 24 || ch > 1 << 24 || cw as u64 * ch as u64 >= 1 << 32 {
        return Err(ImagingError::invalid(format!(
            "a WebP canvas is at most 16 777 216 pixels on a side (and under 2^32 pixels); this one is {cw} x {ch}"
        )));
    }
    super::encode::check_options(opts)?;
    if let FrameCoding::Each(v) = &opts.frames {
        if v.len() != anim.frames.len() {
            return Err(ImagingError::invalid(format!(
                "FrameCoding::Each lists {} frame kinds for {} frames",
                v.len(),
                anim.frames.len()
            )));
        }
    }
    let given = |cap: Option<usize>, memo: &mut Memo| -> Result<Option<Vec<u8>>, ImagingError> {
        let mut c = Cap::new(cap);
        let frames = match direct(anim, opts, &mut c, memo)? {
            Some(f) => f,
            None => composed(anim, opts, &mut c, memo)?,
        };
        if c.stopped {
            #[cfg(test)]
            STOPPED.with(|n| n.set(n.get() + 1));
            return Ok(None);
        }
        container(anim, &frames, opts).map(Some)
    };
    if opts.frame_layout == FrameLayout::AsGiven || anim.frames.len() < 2 {
        return Ok(given(None, &mut Memo::default())?.expect("no cap"));
    }
    let Some(rebuilt) = optimized(anim, opts)? else {
        return Ok(given(None, &mut Memo::default())?.expect("no cap"));
    };
    // the rebuilt frames' streams are kept: the frames as given that are the same are not encoded again
    let mut memo = Memo { record: true, ..Memo::default() };
    let small = match direct(&rebuilt, opts, &mut Cap::new(None), &mut memo)? {
        Some(f) => container(&rebuilt, &f, opts)?,
        None => return Ok(given(None, &mut Memo::default())?.expect("no cap")),
    };
    memo.record = false;
    match given(Some(small.len()), &mut memo)? {
        Some(f) if f.len() < small.len() => {
            #[cfg(test)]
            AS_GIVEN_SMALLER.with(|n| n.set(n.get() + 1));
            Ok(f)
        }
        _ => Ok(small),
    }
}

/// The file of frames ready to write, with the animation's canvas, loop count, background and metadata.
fn container(anim: &AnimatedRaster, frames: &[Out], opts: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    let (cw, ch) = (anim.width, anim.height);
    let (icc, exif, xmp) = meta_chunks(&anim.meta, opts);
    let f0 = &frames[0];
    let mut flags = ANIMATION_FLAG;
    if frames.iter().any(|f| f.alpha) || (f0.x, f0.y, f0.w, f0.h) != (0, 0, cw, ch) {
        flags |= ALPHA_FLAG;
    }
    for (set, flag) in [(icc.is_some(), ICC_FLAG), (exif.is_some(), EXIF_FLAG), (xmp.is_some(), XMP_FLAG)] {
        if set {
            flags |= flag;
        }
    }
    let mut body = Vec::new();
    let mut x = vec![flags, 0, 0, 0];
    x.extend_from_slice(&(cw - 1).to_le_bytes()[..3]);
    x.extend_from_slice(&(ch - 1).to_le_bytes()[..3]);
    chunk(&mut body, b"VP8X", &x);
    if let Some(d) = &icc {
        chunk(&mut body, b"ICCP", d);
    }
    let bg = anim.background.unwrap_or([0; 4]);
    let mut a = vec![bg[2], bg[1], bg[0], bg[3]];
    a.extend_from_slice(&(anim.plays.min(0xFFFF) as u16).to_le_bytes());
    chunk(&mut body, b"ANIM", &a);
    for f in frames {
        let mut d = Vec::with_capacity(f.stream.len() + 26);
        for v in [f.x / 2, f.y / 2, f.w - 1, f.h - 1, f.ms] {
            d.extend_from_slice(&v.to_le_bytes()[..3]);
        }
        d.push(((f.source as u8) << 1) | f.clear as u8);
        if f.stream.len() as u64 > u32::MAX as u64 - 64 {
            return Err(ImagingError::limit("the WebP file would be larger than 4 GB"));
        }
        d.extend_from_slice(&f.stream);
        chunk(&mut body, b"ANMF", &d);
    }
    if let Some(d) = &exif {
        chunk(&mut body, b"EXIF", d);
    }
    if let Some(d) = &xmp {
        chunk(&mut body, b"XMP ", d);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::layout::{ALL_GIVEN, CHOSEN, WORST};
    use crate::imaging::webp::{AlphaOptions, LossyOptions};
    use crate::imaging::OverMath;

    fn noise(w: u32, h: u32, fmt: PixelFormat, seed: u32) -> Raster {
        let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
        let n = w as usize * h as usize * fmt.bytes_per_pixel();
        let b: Vec<u8> = (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s >> 7) as u8
            })
            .collect();
        Raster::from_bytes(w, h, fmt, &b).unwrap()
    }

    fn solid(w: u32, h: u32, fmt: PixelFormat, c: [f32; 4]) -> Raster {
        let mut r = Raster::new(w, h, fmt).unwrap();
        r.fill(c);
        r
    }

    fn frame(r: Raster, x: u32, y: u32) -> AnimFrame {
        AnimFrame { x, y, ..AnimFrame::new(r, Delay::from_ms(40)) }
    }

    fn pictures(a: &AnimatedRaster) -> Vec<Vec<u8>> {
        a.canvases(&ComposeOptions { over: OverMath::Libwebp, ..ComposeOptions::default() })
            .unwrap()
            .map(|c| {
                let mut b = c.unwrap().to_bytes();
                for p in b.chunks_mut(4) {
                    if p[3] == 0 {
                        p.fill(0);
                    }
                }
                b
            })
            .collect()
    }

    fn back(f: &[u8]) -> AnimatedRaster {
        super::decode_animated(f, &DecodeOptions::default()).unwrap().animation
    }

    fn given(o: &EncodeOptions) -> EncodeOptions {
        EncodeOptions { frame_layout: FrameLayout::AsGiven, ..o.clone() }
    }

    /// Writes both ways and checks the rules: the same canvases (lossless), frame count, delays and plays, never
    /// larger, and the last guard never needed. Returns (as given, optimized) and the kinds chosen.
    fn both(a: &AnimatedRaster, o: &EncodeOptions) -> (Vec<u8>, Vec<u8>, [usize; 4]) {
        let g = encode_animated(a, &given(o)).unwrap();
        CHOSEN.with(|c| c.set([0; 4]));
        GUARD.with(|n| n.set(0));
        let p = encode_animated(a, o).unwrap();
        let kinds = CHOSEN.with(|c| c.get());
        assert_eq!(GUARD.with(|n| n.get()), 0);
        assert!(p.len() <= g.len(), "{} > {}", p.len(), g.len());
        let (bg, bp) = (back(&g), back(&p));
        if o.lossy.is_none() && o.frames == FrameCoding::AsStill {
            assert_eq!(pictures(&bg), pictures(&bp));
            assert_eq!(pictures(&bp), pictures(a));
        }
        assert_eq!(bp.frames.len(), a.frames.len());
        assert_eq!(bp.plays, a.plays);
        for (f, h) in bp.frames.iter().zip(&a.frames) {
            assert_eq!(f.delay.ms_rounded(), h.delay.ms_rounded());
            assert_eq!((f.x | f.y) & 1, 0);
        }
        (g, p, kinds)
    }

    /// A noisy background and an opaque square at each (x, y) in turn, as whole canvases.
    fn moving(fmt: PixelFormat, places: &[(u32, u32)]) -> AnimatedRaster {
        let bg = noise(64, 48, fmt, 3);
        let mut a = AnimatedRaster::new(64, 48);
        a.frames.push(frame(bg.clone(), 0, 0));
        for (k, &(x, y)) in places.iter().enumerate() {
            let mut c = bg.clone();
            let sq = solid(8, 8, fmt, [1.0, k as f32 / 8.0, 0.0, 1.0]);
            let px = sq.to_bytes();
            c.write_rect(crate::Rect { x: x as i32, y: y as i32, w: 8, h: 8 }, fmt, &px, 8 * fmt.bytes_per_pixel())
                .unwrap();
            a.frames.push(frame(c, 0, 0));
        }
        a
    }

    fn fast() -> EncodeOptions {
        EncodeOptions { effort: 2, ..EncodeOptions::default() }
    }

    #[test]
    fn whole_canvases_become_what_changed_at_even_offsets() {
        let a = moving(PixelFormat::RGB8, &[(5, 3), (21, 11), (41, 31)]);
        let (g, p, kinds) = both(&a, &fast());
        assert!(p.len() * 2 < g.len(), "{} {}", p.len(), g.len());
        assert_eq!(kinds[0], 1); // frame 0, whole and opaque, stays as given
        for f in &back(&p).frames[1..] {
            assert!(f.raster.width() <= 30 && f.raster.height() <= 30);
        }
    }

    #[test]
    fn over_with_clear_pixels_when_it_is_smallest() {
        let bg = noise(64, 48, PixelFormat::RGBA8, 5);
        let mut c = bg.clone();
        c.set_pixel(2, 2, [1.0, 1.0, 1.0, 1.0]);
        c.set_pixel(60, 44, [1.0, 1.0, 1.0, 1.0]);
        let mut a = AnimatedRaster::new(64, 48);
        a.frames.push(frame(bg, 0, 0));
        a.frames.push(frame(c, 0, 0));
        let (_, p, kinds) = both(&a, &fast());
        assert_eq!(kinds[2], 1);
        let f = &back(&p).frames[1];
        assert_eq!((f.blend, f.x, f.y, f.raster.width(), f.raster.height()), (Blend::Over, 2, 2, 59, 43));
    }

    #[test]
    fn frame_zero_is_cropped_and_odd_frames_are_rebuilt() {
        // frame 0: a dot on a clear canvas; frame 1 given at an odd offset
        let mut a = AnimatedRaster::new(40, 30);
        let mut f0 = Raster::new(40, 30, PixelFormat::RGBA8).unwrap();
        for y in 10..14 {
            for x in 11..17 {
                f0.set_pixel(x, y, [0.2, 0.4, 0.6, 1.0]);
            }
        }
        a.frames.push(frame(f0, 0, 0));
        a.frames.push(AnimFrame { blend: Blend::Over, ..frame(noise(5, 5, PixelFormat::RGB8, 2), 21, 7) });
        let (_, p, kinds) = both(&a, &fast());
        assert_eq!(kinds[0], 0);
        let b = back(&p);
        let f = &b.frames[0];
        assert_eq!((f.x, f.y, f.raster.width(), f.raster.height()), (10, 10, 7, 4));
        assert_eq!((b.frames[1].x, b.frames[1].y), (20, 6));
    }

    /// Opaque tiles at odd offsets, as the codec bench's animation: the rebuild gives what writing them as given
    /// gives (each widened by a pixel), and the as-given pass takes the rebuilt frames' streams instead of encoding
    /// them again (4k4c2): the same file, every frame after the first reused.
    #[test]
    fn frames_written_twice_are_encoded_once() {
        let bg = noise(64, 48, PixelFormat::RGB8, 7);
        let mut a = AnimatedRaster::new(64, 48);
        a.frames.push(frame(bg, 0, 0));
        for k in 0..4u32 {
            a.frames.push(frame(noise(12, 10, PixelFormat::RGB8, 20 + k), 40 - 9 * k, 1 + 9 * k));
        }
        // what `same_frame` rests on: an RGB frame and the same pixels as opaque RGBA give the same chunks
        let rgb = noise(37, 23, PixelFormat::RGB8, 9);
        let rgba = rgb.convert(PixelFormat::RGBA8, &Default::default()).unwrap();
        assert!(same_frame(&rgb, &rgba).unwrap());
        let lossy = EncodeOptions { lossy: Some(Default::default()), ..fast() };
        let mixed = EncodeOptions { frames: FrameCoding::Smaller, ..fast() };
        for o in [fast(), lossy.clone(), mixed, EncodeOptions { exact: true, ..lossy.clone() }] {
            for i in 0..2 {
                assert_eq!(encode_frame(i, &rgb, &o).unwrap(), encode_frame(i, &rgba, &o).unwrap());
            }
        }
        for o in [fast(), lossy] {
            let before = REUSED.with(|n| n.get());
            let (g, p, _) = both(&a, &o);
            assert_eq!(g, p);
            assert!(REUSED.with(|n| n.get()) >= before + 4, "reused {}", REUSED.with(|n| n.get()) - before);
        }
    }

    #[test]
    fn unchanged_frames_and_the_shortcut() {
        let mut a = moving(PixelFormat::RGBA8, &[(4, 4)]);
        a.frames.push(a.frames[1].clone());
        let (_, p, kinds) = both(&a, &fast());
        assert_eq!(kinds[3], 1);
        let f = &back(&p).frames[2];
        assert_eq!((f.x, f.y, f.raster.width(), f.raster.height()), (0, 0, 1, 1));
        // frames already as small as they get: every frame chosen as given, the file written once as given
        let pics: Vec<(Raster, Delay)> =
            moving(PixelFormat::RGB8, &[(4, 4)]).frames.iter().map(|f| (f.raster.clone(), f.delay)).collect();
        let c = AnimatedRaster::from_canvases(pics, true).unwrap();
        ALL_GIVEN.with(|n| n.set(0));
        let (g, p, _) = both(&c, &fast());
        assert_eq!(ALL_GIVEN.with(|n| n.get()), 1);
        assert_eq!(g, p);
    }

    #[test]
    fn the_frames_as_given_when_they_are_smaller() {
        let m = moving(PixelFormat::RGBA8, &[(4, 4), (20, 10), (40, 30)]);
        let pics: Vec<(Raster, Delay)> = m.frames.iter().map(|f| (f.raster.clone(), f.delay)).collect();
        let a = AnimatedRaster::from_canvases(pics, true).unwrap();
        let o = fast();
        let g = encode_animated(&a, &given(&o)).unwrap();
        WORST.with(|w| w.set(true));
        AS_GIVEN_SMALLER.with(|n| n.set(0));
        let p = encode_animated(&a, &o);
        WORST.with(|w| w.set(false));
        assert_eq!(p.unwrap(), g);
        assert_eq!(AS_GIVEN_SMALLER.with(|n| n.get()), 1);
        STOPPED.with(|n| n.set(0));
        let p = encode_animated(&m, &o).unwrap();
        assert!(p.len() < encode_animated(&m, &given(&o)).unwrap().len());
        assert_eq!(STOPPED.with(|n| n.get()), 1);
    }

    #[test]
    fn a_shared_palette_is_kept() {
        let fmt = PixelFormat::new(Mode::Indexed, Depth::U8);
        let pal: Vec<[u8; 4]> = (0..40u8).map(|k| [k * 6, 255 - k * 5, k * 3, if k == 7 { 0 } else { 255 }]).collect();
        let idx = |seed: u32| {
            let n = noise(50, 30, PixelFormat::GREY8, seed).to_bytes();
            let b: Vec<u8> = n.iter().map(|v| v % 40).collect();
            Raster::from_bytes(50, 30, fmt, &b).unwrap().with_palette(pal.clone())
        };
        let mut a = AnimatedRaster::new(50, 30);
        let base = idx(1);
        a.frames.push(frame(base.clone(), 0, 0));
        let mut b = base.to_bytes();
        for v in &mut b[300..340] {
            *v = 3;
        }
        a.frames.push(frame(Raster::from_bytes(50, 30, fmt, &b).unwrap().with_palette(pal.clone()), 0, 0));
        let r = optimized(&a, &fast()).unwrap().unwrap();
        assert!(r.frames.iter().all(|f| f.raster.palette() == pal.as_slice()));
        both(&a, &fast());
    }

    #[test]
    fn lossy_frames_draw_over_only_with_lossless_alpha() {
        let bg = noise(64, 48, PixelFormat::RGBA8, 5);
        let mut c = bg.clone();
        c.set_pixel(2, 2, [1.0, 1.0, 1.0, 1.0]);
        c.set_pixel(60, 44, [1.0, 1.0, 1.0, 1.0]);
        let mut a = AnimatedRaster::new(64, 48);
        a.frames.push(frame(bg, 0, 0));
        a.frames.push(frame(c, 0, 0));
        for (q, over) in [(100u8, true), (50, false)] {
            let alpha = AlphaOptions { quality: q, ..AlphaOptions::default() };
            let o = EncodeOptions { lossy: Some(LossyOptions { alpha, ..LossyOptions::default() }), ..fast() };
            let (_, _, kinds) = both(&a, &o);
            assert_eq!(kinds[2] > 0, over, "alpha quality {q}");
        }
        // mixed and per-frame kinds keep their lists
        let m = moving(PixelFormat::RGB8, &[(5, 3), (21, 11)]);
        both(&m, &EncodeOptions { frames: FrameCoding::Smaller, ..fast() });
        let each = FrameCoding::Each(vec![FrameKind::Lossy, FrameKind::Lossless, FrameKind::Lossy]);
        both(&m, &EncodeOptions { frames: each, ..fast() });
    }

    #[test]
    fn libwebp_key_frames_and_cleared_frames_play_the_same() {
        // partly clear pixels over a frame cleared to the background: libwebp draws them without blending
        let mut a = AnimatedRaster::new(32, 24);
        a.frames.push(AnimFrame { dispose: Dispose::Background, ..frame(noise(16, 12, PixelFormat::RGBA8, 1), 4, 4) });
        a.frames.push(AnimFrame { blend: Blend::Over, ..frame(noise(20, 14, PixelFormat::RGBA8, 2), 2, 2) });
        a.frames.push(AnimFrame { blend: Blend::Over, ..frame(noise(32, 24, PixelFormat::RGBA8, 3), 0, 0) });
        a.frames.push(AnimFrame {
            blend: Blend::Over,
            dispose: Dispose::Previous,
            ..frame(solid(6, 6, PixelFormat::RGBA8, [1.0, 0.0, 0.0, 0.5]), 11, 9)
        });
        a.frames.push(frame(solid(4, 4, PixelFormat::RGB8, [0.0, 1.0, 0.0, 1.0]), 3, 5));
        both(&a, &fast());
        a.frames[0].dispose = Dispose::None;
        a.frames[2].dispose = Dispose::Background;
        both(&a, &fast());
        let pics: Vec<(Raster, Delay)> =
            a.canvases(&libwebp()).unwrap().zip(&a.frames).map(|(c, f)| (c.unwrap(), f.delay)).collect();
        both(&AnimatedRaster::from_canvases(pics, false).unwrap(), &fast());
    }
}
