//! Animated WebP: reading every `ANMF` frame and writing animations with the lossless and lossy encoders.

use super::encode::{
    chunk, meta_chunks, vp8_stream, vp8l_stream, EncodeOptions, Force, FrameCoding, FrameKind, MAX_LOSSY_SIDE, MAX_SIDE,
};
use super::riff::{self, Chunk};
use super::{
    image_info, is_image, le24, lossless, lossy, metadata, parse, soft, DecodeOptions, File, WebpHeader, ALPHA_FLAG,
    ANIMATION_FLAG, EXIF_FLAG, ICC_FLAG, XMP_FLAG,
};
use crate::imaging::anim::{changed, frame_rgba8, has_alpha};
use crate::imaging::{
    AnimFrame, AnimatedRaster, Blend, ComposeOptions, Delay, Dispose, ErrorKind, ImagingError, PixelFormat, Raster,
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
fn direct(anim: &AnimatedRaster, opts: &EncodeOptions) -> Result<Option<Vec<Out>>, ImagingError> {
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
        let (stream, alpha) = encode_frame(i, &f.raster, opts)?;
        let (source, clear) = (g.blend == Blend::Source, f.dispose != Dispose::None);
        out.push(Out { stream, x: f.x, y: f.y, w, h, ms: ms(g.delay), source, clear, alpha });
    }
    Ok(Some(out))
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
fn composed(anim: &AnimatedRaster, opts: &EncodeOptions) -> Result<Vec<Out>, ImagingError> {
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
        let (stream, alpha) = encode_frame(i, &r, opts)?;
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
    let frames = match direct(anim, opts)? {
        Some(f) => f,
        None => composed(anim, opts)?,
    };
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
    for f in &frames {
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
