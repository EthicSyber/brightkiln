//! Writing animated PNG: every frame in one IHDR format, `acTL`, `fcTL` and `fdAT`.

use super::{
    choose, compress_err, deflate_opts, direct_plan, encode_meta, prepare, rows_into, write_head, Compression,
    DefaultImage, EncodeOptions, Filter, Job, Out, Plan,
};
use crate::compress::{DeflateOptions, Deflater, Format};
use crate::imaging::layout;
use crate::imaging::{
    AnimFrame, AnimatedRaster, Background, ColorSpace, ComposeOptions, ConvertOptions, Delay, Depth, Dispose,
    FrameLayout, ImagingError, Mode, PixelFormat, Raster,
};
use std::collections::HashMap;

/// The largest value of a 16-bit fraction part.
const MAX16: u64 = 0xFFFF;

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// `|n/q - a/b|` compared for two fractions: whether `a1/b1` is strictly nearer than `a2/b2`.
fn nearer(n: u64, q: u64, (a1, b1): (u64, u64), (a2, b2): (u64, u64)) -> bool {
    let e1 = (n as u128 * b1 as u128).abs_diff(a1 as u128 * q as u128) * b2 as u128;
    let e2 = (n as u128 * b2 as u128).abs_diff(a2 as u128 * q as u128) * b1 as u128;
    e1 < e2 || (e1 == e2 && b1 < b2)
}

/// A delay as an APNG fraction: exact when its parts fit 16 bits (reduced when they need to be), otherwise the
/// nearest fraction whose parts fit (ties to the smaller denominator), and at most 65 535 seconds.
pub(crate) fn fraction(d: Delay) -> (u16, u16) {
    if d.num as u64 <= MAX16 && d.den as u64 <= MAX16 {
        return (d.num as u16, d.den as u16);
    }
    let (n, q) = (d.num as u64, d.denominator() as u64);
    let g = gcd(n, q).max(1);
    let (n, q) = (n / g, q / g);
    if n <= MAX16 && q <= MAX16 {
        return (n as u16, q as u16);
    }
    if n >= MAX16 * q {
        return (MAX16 as u16, 1);
    }
    // continued fractions: the last convergent that fits, or the largest semiconvergent after it that fits
    let (mut h1, mut h2, mut k1, mut k2) = (1u64, 0u64, 0u64, 1u64);
    let (mut a, mut b) = (n, q);
    loop {
        let t = a / b;
        let (h, k) = (t * h1 + h2, t * k1 + k2);
        if h > MAX16 || k > MAX16 {
            let lim = |top: u64, p1: u64, p2: u64| (top - p2).checked_div(p1).unwrap_or(u64::MAX);
            let s = lim(MAX16, h1, h2).min(lim(MAX16, k1, k2));
            let semi = (s * h1 + h2, s * k1 + k2);
            if s >= 1 && semi.1 > 0 && nearer(n, q, semi, (h1, k1)) {
                return (semi.0 as u16, semi.1 as u16);
            }
            return (h1 as u16, k1 as u16);
        }
        (h2, h1, k2, k1) = (h1, h, k1, k);
        (a, b) = (b, a - t * b);
        if b == 0 {
            return (h1 as u16, k1 as u16);
        }
    }
}

/// Brings every image to one format: one colour space, then one palette (when every image is indexed and their
/// colours fit 256 entries) or one non-indexed mode and depth that holds each exactly. Returns whether the first
/// image's palette changed.
fn unify(imgs: &mut [Raster], o: &EncodeOptions) -> Result<bool, ImagingError> {
    let first = imgs[0].format();
    let space = o.space.unwrap_or(first.space);
    for r in imgs.iter_mut() {
        let f = r.format();
        if f.space != space {
            let mode = if f.mode == Mode::Indexed { Mode::Rgba } else { f.mode };
            let depth = if f.depth == Depth::U16 { Depth::U16 } else { Depth::U8 };
            *r = r.convert(PixelFormat::new(mode, depth).with_space(space), &ConvertOptions::default())?;
        }
    }
    if imgs.iter().all(|r| r.format().mode == Mode::Indexed) {
        if imgs.iter().all(|r| r.palette() == imgs[0].palette()) {
            return Ok(false);
        }
        if let Some(merged) = merge(imgs)? {
            for (r, m) in imgs.iter_mut().zip(merged) {
                *r = m;
            }
            return Ok(true);
        }
    }
    let alpha = imgs.iter().any(|r| match r.format().mode {
        Mode::Indexed => r.palette().iter().any(|p| p[3] != 255),
        m => m.has_alpha(),
    });
    let colour = imgs.iter().any(|r| !matches!(r.format().mode, Mode::Grey | Mode::GreyAlpha));
    let wide = imgs.iter().any(|r| r.format().depth == Depth::U16);
    let mode = match (colour, alpha) {
        (false, false) => Mode::Grey,
        (false, true) => Mode::GreyAlpha,
        (true, false) => Mode::Rgb,
        (true, true) => Mode::Rgba,
    };
    let fmt = PixelFormat::new(mode, if wide { Depth::U16 } else { Depth::U8 }).with_space(space);
    let changed = imgs[0].format() != fmt;
    for r in imgs.iter_mut() {
        if r.format() != fmt {
            *r = r.convert(fmt, &ConvertOptions::default())?;
        }
    }
    Ok(changed)
}

/// Indexed images remapped onto one palette of the colours they use (in order of first use), or `None` when
/// those colours do not fit 256 entries.
fn merge(imgs: &[Raster]) -> Result<Option<Vec<Raster>>, ImagingError> {
    let mut palette: Vec<[u8; 4]> = Vec::new();
    let mut at: HashMap<[u8; 4], u8> = HashMap::new();
    let mut luts = Vec::with_capacity(imgs.len());
    for r in imgs {
        let (w, h) = (r.width() as usize, r.height());
        let mut used = [false; 256];
        let mut row = vec![0u8; w];
        for y in 0..h {
            r.raw_row(0, y, &mut row);
            for &i in &row {
                used[i as usize] = true;
            }
        }
        let mut lut = [0u8; 256];
        for (i, (&u, slot)) in used.iter().zip(lut.iter_mut()).enumerate() {
            let Some(&c) = r.palette().get(i).filter(|_| u) else { continue };
            *slot = match at.get(&c) {
                Some(&k) => k,
                None if palette.len() == 256 => return Ok(None),
                None => {
                    at.insert(c, palette.len() as u8);
                    palette.push(c);
                    (palette.len() - 1) as u8
                }
            };
        }
        luts.push(lut);
    }
    let mut out = Vec::with_capacity(imgs.len());
    for (r, lut) in imgs.iter().zip(luts) {
        let (w, h) = (r.width(), r.height());
        let mut m = Raster::new(w, h, r.format())?;
        m.set_palette(palette.clone())?;
        let mut row = vec![0u8; w as usize];
        for y in 0..h {
            r.raw_row(0, y, &mut row);
            for v in row.iter_mut() {
                *v = lut[*v as usize];
            }
            m.put_row(0, y, &row);
        }
        out.push(m);
    }
    Ok(Some(out))
}

/// The compressed image data of one image.
fn stream(
    src: &Raster,
    plan: &Plan,
    filter: Filter,
    interlace: bool,
    d: &DeflateOptions,
) -> Result<Vec<u8>, ImagingError> {
    let deflater = Deflater::new(d).map_err(compress_err)?;
    let mut out = Vec::new();
    let mut sink = |b: &[u8]| -> Result<(), ImagingError> {
        out.extend_from_slice(b);
        Ok(())
    };
    rows_into(deflater, src, plan, filter, interlace, &mut sink)?;
    Ok(out)
}

/// The smallest stream of one image with [`Compression::Small`]'s choices of filter and matching.
fn smallest(src: &Raster, plan: &Plan, interlace: bool) -> Result<Vec<u8>, ImagingError> {
    let mut level9 = DeflateOptions::new(Format::Zlib);
    level9.level = 9;
    let mut filters = vec![Filter::Adaptive];
    if !interlace && plan.pixel_bits() >= 8 {
        filters.extend([Filter::None, Filter::Paeth]);
    } else {
        filters.push(Filter::Paeth);
    }
    let mut best: Option<Vec<u8>> = None;
    for f in filters {
        for d in [deflate_opts(Compression::Default), deflate_opts(Compression::Small), level9.clone()] {
            let s = stream(src, plan, f, interlace, &d)?;
            if best.as_ref().is_none_or(|b| s.len() < b.len()) {
                best = Some(s);
            }
        }
    }
    Ok(best.unwrap_or_default())
}

/// A frame's place and timing as written.
#[derive(Clone, Copy)]
struct Op {
    x: u32,
    y: u32,
    delay: Delay,
    dispose: Dispose,
    blend: crate::imaging::Blend,
}

/// The images to write, in one format, and what the writer needs to know about the originals.
struct Prepared {
    /// The images in the order written (the still image first, when there is one).
    imgs: Vec<Raster>,
    /// Each frame's place and timing.
    ops: Vec<Op>,
    still: bool,
    /// The first image's format and palette before preparing, and whether its palette changed.
    orig: PixelFormat,
    orig_palette: Vec<[u8; 4]>,
    changed: bool,
}

/// Checks the animation and options, and brings every image to one format.
fn prepared(anim: &AnimatedRaster, o: &EncodeOptions) -> Result<Prepared, ImagingError> {
    anim.validate()?;
    let (cw, ch) = (anim.width, anim.height);
    if cw > i32::MAX as u32 || ch > i32::MAX as u32 {
        return Err(ImagingError::invalid("a PNG image is at most 2147483647 pixels wide and high"));
    }
    if o.idat_size == 0 || o.idat_size > i32::MAX as u32 {
        return Err(ImagingError::invalid("idat_size must be 1 to 2147483647"));
    }
    if let Compression::Custom { level, .. } = o.compression {
        if level > 9 {
            return Err(ImagingError::invalid("the level must be 0 to 9"));
        }
    }
    if anim.frames.len() as u64 > u32::MAX as u64 / 2 {
        return Err(ImagingError::invalid("an APNG file holds fewer frames"));
    }
    let still = match (o.default_image, &anim.still) {
        (DefaultImage::Auto, Some(s)) => Some(s),
        _ => None,
    };
    if let Some(s) = still {
        if (s.width(), s.height()) != (cw, ch) {
            return Err(ImagingError::invalid(format!("the still image must be the canvas's size ({cw} x {ch})")));
        }
    }
    // the images in the order written (the still image first), and each frame's place
    let mut imgs = Vec::with_capacity(anim.frames.len() + 1);
    let mut ops = Vec::with_capacity(anim.frames.len());
    if let Some(s) = still {
        imgs.push(s.clone());
    }
    for (i, f) in anim.frames.iter().enumerate() {
        let full = (f.x, f.y, f.raster.width(), f.raster.height()) == (0, 0, cw, ch);
        let (x, y) = if i == 0 && still.is_none() && !full {
            // the default image covers the canvas: frame 0 on the clear canvas, which is what it shows
            let wide = f.raster.format().depth != Depth::U8;
            let format = if wide { PixelFormat::RGBA16 } else { PixelFormat::RGBA8 };
            imgs.push(anim.compose_frame(0, &ComposeOptions { format, ..ComposeOptions::default() })?);
            (0, 0)
        } else {
            imgs.push(f.raster.clone());
            (f.x, f.y)
        };
        ops.push(Op { x, y, delay: f.delay, dispose: f.dispose, blend: f.blend });
    }
    let orig = imgs[0].format();
    let orig_palette = imgs[0].palette().to_vec();
    let mut imgs = imgs.iter().map(|r| prepare(r, o)).collect::<Result<Vec<_>, _>>()?;
    let changed = unify(&mut imgs, o)?;
    Ok(Prepared { imgs, ops, still: still.is_some(), orig, orig_palette, changed })
}

/// The file of prepared images, or `None` as soon as it would be longer than `cap` bytes.
fn write(
    anim: &AnimatedRaster,
    p: &Prepared,
    o: &EncodeOptions,
    cap: Option<usize>,
) -> Result<Option<Vec<u8>>, ImagingError> {
    let imgs = &p.imgs;
    let mut meta = anim.meta.clone();
    let mut keep = None;
    if let Some(Background::Index(i)) = meta.background {
        match p.orig_palette.get(i as usize) {
            Some(c) if p.changed => meta.background = Some(Background::Rgb([c[0] as u16, c[1] as u16, c[2] as u16])),
            Some(_) => keep = Some(i),
            None => {}
        }
    }
    let refs: Vec<&Raster> = imgs.iter().collect();
    let (plan, other) = choose(&refs, o, keep);
    let space = imgs[0].format().space;
    let job = Job {
        src: &imgs[0],
        o,
        meta: &meta,
        fixed: encode_meta::fixed(&meta, space, o)?,
        scale16: p.orig.depth != Depth::U8,
        rounded: p.orig.depth != Depth::U8 && imgs[0].format().depth == Depth::U8,
        orig_palette: if p.changed { imgs[0].palette() } else { &p.orig_palette },
    };
    // the streams, chosen for the smallest file with Compression::Small
    let (plan, streams) = if o.compression == Compression::Small {
        let mut best: Option<(Plan, Vec<Vec<u8>>, u64)> = None;
        for q in std::iter::once(&plan).chain(other.as_ref()) {
            let s = imgs.iter().map(|r| smallest(r, q, o.interlace)).collect::<Result<Vec<_>, _>>()?;
            let n = s.iter().map(|v| v.len() as u64).sum::<u64>() + q.raw_size(0, 0);
            if best.as_ref().is_none_or(|b| n < b.2) {
                best = Some((q.clone(), s, n));
            }
        }
        let (q, s, _) = best.expect("a plan");
        (q, Some(s))
    } else {
        (plan, None)
    };
    let over = |out: &Out<Vec<u8>>| cap.is_some_and(|c| out.w.len() > c);
    let mut out = Out { w: Vec::new(), n: 0 };
    let mut actl = (p.ops.len() as u32).to_be_bytes().to_vec();
    actl.extend_from_slice(&anim.plays.to_be_bytes());
    write_head(&mut out, &job, &plan, Some((b"acTL", &actl)))?;
    let dopts = deflate_opts(o.compression);
    let piece = (o.idat_size as usize).min(0x7FFF_FFFF - 4);
    let mut seq = 0u32;
    let mut streams = streams.map(|v| v.into_iter());
    for (k, img) in imgs.iter().enumerate() {
        if over(&out) {
            #[cfg(test)]
            STOPPED.with(|n| n.set(n.get() + 1));
            return Ok(None);
        }
        let frame = if p.still { k.checked_sub(1) } else { Some(k) };
        if let Some(i) = frame {
            let f = &p.ops[i];
            let (n, d) = fraction(f.delay);
            let dispose = match f.dispose {
                Dispose::None => 0u8,
                Dispose::Background => 1,
                Dispose::Previous if i == 0 => 1,
                Dispose::Previous => 2,
            };
            let mut c = Vec::with_capacity(26);
            for v in [seq, img.width(), img.height(), f.x, f.y] {
                c.extend_from_slice(&v.to_be_bytes());
            }
            c.extend_from_slice(&n.to_be_bytes());
            c.extend_from_slice(&d.to_be_bytes());
            c.extend_from_slice(&[dispose, (f.blend == crate::imaging::Blend::Over) as u8]);
            out.chunk(b"fcTL", &c)?;
            seq += 1;
        }
        let data = match streams.as_mut().and_then(|s| s.next()) {
            Some(s) => s,
            None => stream(img, &plan, o.filter, o.interlace, &dopts)?,
        };
        if k == 0 {
            for p in data.chunks(o.idat_size as usize) {
                out.chunk(b"IDAT", p)?;
            }
        } else {
            for p in data.chunks(piece) {
                let mut b = Vec::with_capacity(p.len() + 4);
                b.extend_from_slice(&seq.to_be_bytes());
                b.extend_from_slice(p);
                out.chunk(b"fdAT", &b)?;
                seq += 1;
            }
        }
    }
    for (n, d) in &job.fixed.after_idat {
        out.chunk(n, d)?;
    }
    out.chunk(b"IEND", &[])?;
    Ok((!over(&out)).then_some(out.w))
}

#[cfg(test)]
thread_local! {
    /// How many times writing the frames as given stopped early, and how many times it was smaller.
    static STOPPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static AS_GIVEN_SMALLER: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// RGBA colours to palette indices: an open-addressing table of 1 024 slots (at most 256 keys), each slot the
/// colour in the high bits, the index in the low byte and bit 40 set when used.
struct Lookup(Vec<u64>);

impl Lookup {
    const MASK: usize = 1023;

    fn slot(c: u32) -> usize {
        let h = c.wrapping_mul(0x9E37_79B1);
        ((h ^ (h >> 15)) >> 7) as usize & Self::MASK
    }

    /// The table of `palette`, the first index of equal entries kept.
    fn new(palette: &[[u8; 4]]) -> Lookup {
        let mut t = vec![0u64; Self::MASK + 1];
        for (k, c) in palette.iter().enumerate() {
            let c = u32::from_le_bytes(*c);
            let mut at = Self::slot(c);
            loop {
                if t[at] == 0 {
                    t[at] = (1 << 40) | ((c as u64) << 8) | k as u64;
                    break;
                }
                if (t[at] >> 8) as u32 == c {
                    break;
                }
                at = (at + 1) & Self::MASK;
            }
        }
        Lookup(t)
    }

    fn get(&self, c: [u8; 4]) -> Option<u8> {
        let c = u32::from_le_bytes(c);
        let mut at = Self::slot(c);
        loop {
            let v = self.0[at];
            if v == 0 {
                return None;
            }
            if (v >> 8) as u32 == c {
                return Some(v as u8);
            }
            at = (at + 1) & Self::MASK;
        }
    }
}

/// The APNG side of [`layout::rebuild`]: frames in the prepared images' format, estimated by a fast deflate.
struct Apng {
    fmt: PixelFormat,
    palette: Vec<[u8; 4]>,
    /// RGBA to palette index (the first of equal entries), and the first clear entry.
    index: Lookup,
    clear: Option<u8>,
    deflate: DeflateOptions,
}

impl layout::Target for Apng {
    fn fit(&self, px: &[u8], w: u32, h: u32) -> Result<Option<Raster>, ImagingError> {
        let f = self.fmt;
        let n = w as usize * h as usize;
        let wide = f.depth == Depth::U16;
        let bpp = if wide { 8 } else { 4 };
        let s = if wide { 2 } else { 1 };
        let alpha_max = |p: &[u8]| p[3 * s..4 * s].iter().all(|&b| b == 255);
        let grey = |p: &[u8]| p[..s] == p[s..2 * s] && p[..s] == p[2 * s..3 * s];
        let mut out = Vec::with_capacity(n * f.bytes_per_pixel());
        for p in px.chunks_exact(bpp) {
            match f.mode {
                Mode::Indexed => {
                    let k = match self.index.get([p[0], p[1], p[2], p[3]]) {
                        Some(k) => k,
                        None if p[3] == 0 => match self.clear {
                            Some(k) => k,
                            None => return Ok(None),
                        },
                        None => return Ok(None),
                    };
                    out.push(k);
                }
                Mode::Rgba => out.extend_from_slice(p),
                Mode::Rgb if alpha_max(p) => out.extend_from_slice(&p[..3 * s]),
                Mode::GreyAlpha if grey(p) => {
                    out.extend_from_slice(&p[..s]);
                    out.extend_from_slice(&p[3 * s..]);
                }
                Mode::Grey if grey(p) && alpha_max(p) => out.extend_from_slice(&p[..s]),
                _ => return Ok(None),
            }
        }
        let mut r = Raster::from_bytes(w, h, f, &out)?;
        if f.mode == Mode::Indexed {
            r.set_palette(self.palette.clone())?;
        }
        Ok(Some(r))
    }

    fn estimate(&mut self, _i: usize, r: &Raster) -> Result<u64, ImagingError> {
        let (part, all, taken) = layout::sampled(r)?;
        let r = part.as_ref().unwrap_or(r);
        let n = stream(r, &direct_plan(r), Filter::Adaptive, false, &self.deflate)?.len() as u64;
        Ok(n * all / taken)
    }
}

/// The prepared images with their frames rebuilt (see [`FrameLayout::Optimized`]), or `None` when they are best
/// written as given.
fn optimized(anim: &AnimatedRaster, p: &Prepared) -> Result<Option<Prepared>, ImagingError> {
    let start = p.still as usize;
    let fmt = p.imgs[start].format();
    let palette = p.imgs[start].palette().to_vec();
    // canvases are composed in sRGB, converting frames in another space: those are written as given
    if fmt.space != ColorSpace::Srgb {
        return Ok(None);
    }
    let mut a = AnimatedRaster::new(anim.width, anim.height);
    for (img, op) in p.imgs[start..].iter().zip(&p.ops) {
        let f =
            AnimFrame { raster: img.clone(), x: op.x, y: op.y, delay: op.delay, dispose: op.dispose, blend: op.blend };
        a.frames.push(f);
    }
    let index = Lookup::new(&palette);
    let clear = palette.iter().position(|c| c[3] == 0).map(|k| k as u8);
    let mut deflate = DeflateOptions::new(Format::Zlib);
    deflate.level = 1;
    let over = match fmt.mode {
        Mode::Indexed => clear.is_some(),
        m => m.has_alpha(),
    };
    let rules = layout::Rules { wide: fmt.depth == Depth::U16, previous: true, even: false, over };
    let mut t = Apng { fmt, palette, index, clear, deflate };
    let Some(frames) = layout::rebuild(&a, &rules, &mut t)? else {
        return Ok(None);
    };
    let mut imgs = Vec::with_capacity(p.imgs.len());
    if p.still {
        imgs.push(p.imgs[0].clone());
    }
    let mut ops = Vec::with_capacity(frames.len());
    for f in frames {
        imgs.push(f.raster);
        ops.push(Op { x: f.x, y: f.y, delay: f.delay, dispose: f.dispose, blend: f.blend });
    }
    Ok(Some(Prepared {
        imgs,
        ops,
        still: p.still,
        orig: p.orig,
        orig_palette: p.orig_palette.clone(),
        changed: p.changed,
    }))
}

/// Writes an animation as an APNG file (see [`super::super::encode_animated`]).
pub(crate) fn encode_animated(anim: &AnimatedRaster, o: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    let p = prepared(anim, o)?;
    let given = |cap| write(anim, &p, o, cap);
    if o.frame_layout == FrameLayout::AsGiven || p.ops.len() < 2 {
        return Ok(given(None)?.expect("no cap"));
    }
    let Some(q) = optimized(anim, &p)? else {
        return Ok(given(None)?.expect("no cap"));
    };
    let small = write(anim, &q, o, None)?.expect("no cap");
    match given(Some(small.len()))? {
        Some(f) if f.len() < small.len() => {
            #[cfg(test)]
            AS_GIVEN_SMALLER.with(|n| n.set(n.get() + 1));
            Ok(f)
        }
        _ => Ok(small),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::layout::{Target, ALL_GIVEN, CHOSEN, DEAD_ENDS, WORST};
    use crate::imaging::Blend;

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

    fn pictures(a: &AnimatedRaster, wide: bool) -> Vec<Vec<u8>> {
        let format = if wide { PixelFormat::RGBA16 } else { PixelFormat::RGBA8 };
        let n = if wide { 8 } else { 4 };
        a.canvases(&ComposeOptions { format, ..ComposeOptions::default() })
            .unwrap()
            .map(|c| {
                let mut b = c.unwrap().to_bytes();
                for p in b.chunks_mut(n) {
                    if p[n - 2..].iter().all(|&v| v == 0) {
                        p.fill(0);
                    }
                }
                b
            })
            .collect()
    }

    fn back(f: &[u8]) -> AnimatedRaster {
        crate::imaging::png::decode_animated(f, &crate::imaging::png::DecodeOptions::default()).unwrap().animation
    }

    fn given(o: &EncodeOptions) -> EncodeOptions {
        EncodeOptions { frame_layout: FrameLayout::AsGiven, ..o.clone() }
    }

    /// Writes both ways and checks the rules: the same canvases, frame count, delays and plays, never larger.
    /// Returns (as given, optimized) and the kinds chosen.
    fn both(a: &AnimatedRaster, o: &EncodeOptions) -> (Vec<u8>, Vec<u8>, [usize; 4]) {
        let g = encode_animated(a, &given(o)).unwrap();
        CHOSEN.with(|c| c.set([0; 4]));
        let p = encode_animated(a, o).unwrap();
        let kinds = CHOSEN.with(|c| c.get());
        assert!(p.len() <= g.len(), "{} > {}", p.len(), g.len());
        let (bg, bp) = (back(&g), back(&p));
        let wide = bg.frames.iter().any(|f| f.raster.format().depth == Depth::U16);
        assert_eq!(pictures(&bg, wide), pictures(&bp, wide));
        assert_eq!(bp.frames.len(), a.frames.len());
        assert_eq!(bp.plays, a.plays);
        for (f, h) in bp.frames.iter().zip(&a.frames) {
            assert_eq!(f.delay, h.delay);
        }
        (g, p, kinds)
    }

    /// A photo-like background and an opaque square at each (x, y) in turn, as whole canvases.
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

    #[test]
    fn whole_canvases_become_what_changed() {
        let a = moving(PixelFormat::RGB8, &[(4, 4), (20, 10), (40, 30)]);
        let (g, p, kinds) = both(&a, &EncodeOptions::default());
        assert!(p.len() * 2 < g.len(), "{} {}", p.len(), g.len());
        assert_eq!(kinds[0], 0);
        let b = back(&p);
        for f in &b.frames[1..] {
            assert!(f.raster.width() <= 30 && f.raster.height() <= 30, "{} x {}", f.raster.width(), f.raster.height());
        }
    }

    #[test]
    fn previous_disposal_when_it_is_smallest() {
        // the square at one corner, then the other: putting the first back is smaller than covering both
        let a = moving(PixelFormat::RGB8, &[(0, 0), (56, 40)]);
        let (_, p, _) = both(&a, &EncodeOptions::default());
        let b = back(&p);
        assert_eq!(b.frames[1].dispose, Dispose::Previous);
        assert_eq!((b.frames[2].x, b.frames[2].y, b.frames[2].raster.width()), (56, 40, 8));
    }

    #[test]
    fn over_with_clear_pixels_when_it_is_smallest() {
        // two opaque dots far apart: one rectangle holding both, clear between them, drawn over
        let bg = noise(64, 48, PixelFormat::RGBA8, 5);
        let mut c = bg.clone();
        c.set_pixel(2, 2, [1.0, 1.0, 1.0, 1.0]);
        c.set_pixel(60, 44, [1.0, 1.0, 1.0, 1.0]);
        let mut a = AnimatedRaster::new(64, 48);
        a.frames.push(frame(bg, 0, 0));
        a.frames.push(frame(c, 0, 0));
        let (_, p, kinds) = both(&a, &EncodeOptions::default());
        assert_eq!(kinds, [0, 0, 1, 0]);
        let f = &back(&p).frames[1];
        assert_eq!((f.blend, f.x, f.y, f.raster.width(), f.raster.height()), (Blend::Over, 2, 2, 59, 43));
        // no clear value (RGB): no Over candidate
        let mut a2 = moving(PixelFormat::RGB8, &[(2, 2)]);
        a2.frames[1].raster.set_pixel(60, 44, [1.0, 1.0, 1.0, 1.0]);
        let (_, _, kinds) = both(&a2, &EncodeOptions::default());
        assert_eq!(kinds[2], 0);
    }

    #[test]
    fn frames_already_small_stay_as_given_and_ties_keep_them() {
        // from_canvases with crop gives what the rebuild would: the frame as given wins the tie
        let a = moving(PixelFormat::RGB8, &[(4, 4)]);
        let pics: Vec<(Raster, Delay)> = a.frames.iter().map(|f| (f.raster.clone(), f.delay)).collect();
        let c = AnimatedRaster::from_canvases(pics, true).unwrap();
        ALL_GIVEN.with(|n| n.set(0));
        let (g, p, kinds) = both(&c, &EncodeOptions::default());
        assert_eq!(kinds, [1, 0, 0, 0]);
        assert_eq!(ALL_GIVEN.with(|n| n.get()), 1);
        assert_eq!(g, p);
    }

    #[test]
    fn unchanged_frames_become_one_pixel() {
        let mut a = moving(PixelFormat::RGBA8, &[(4, 4)]);
        a.frames.push(a.frames[1].clone());
        a.frames.push(a.frames[1].clone());
        let (_, p, kinds) = both(&a, &EncodeOptions::default());
        assert_eq!(kinds[3], 2);
        let b = back(&p);
        assert_eq!(b.frames.len(), 4);
        for f in &b.frames[2..] {
            assert_eq!((f.x, f.y, f.raster.width(), f.raster.height()), (0, 0, 1, 1));
        }
    }

    #[test]
    fn the_frames_as_given_when_they_are_smaller() {
        // frames already as small as they get; choosing the largest estimate makes the rebuilt file larger, so the
        // frames as given are written
        let m = moving(PixelFormat::RGBA8, &[(4, 4), (20, 10), (40, 30)]);
        let pics: Vec<(Raster, Delay)> = m.frames.iter().map(|f| (f.raster.clone(), f.delay)).collect();
        let a = AnimatedRaster::from_canvases(pics, true).unwrap();
        let o = EncodeOptions::default();
        let g = encode_animated(&a, &given(&o)).unwrap();
        WORST.with(|w| w.set(true));
        AS_GIVEN_SMALLER.with(|n| n.set(0));
        let p = encode_animated(&a, &o);
        WORST.with(|w| w.set(false));
        assert_eq!(p.unwrap(), g);
        assert_eq!(AS_GIVEN_SMALLER.with(|n| n.get()), 1);
        // and writing them as given stops early when the rebuilt file is smaller
        STOPPED.with(|n| n.set(0));
        let p = encode_animated(&m, &o).unwrap();
        assert!(p.len() < encode_animated(&m, &given(&o)).unwrap().len());
        assert_eq!(STOPPED.with(|n| n.get()), 1);
    }

    #[test]
    fn a_dead_end_keeps_the_frames_as_given() {
        // RGB frames cleared to the transparent background: after a small frame is chosen for frame 1, frame 2's
        // clear canvas can only come from clearing all of frame 1, which RGB cannot draw
        let mut a = moving(PixelFormat::RGB8, &[(4, 4)]);
        a.frames[0].dispose = Dispose::Background;
        a.frames[1].dispose = Dispose::Background;
        a.frames.push(frame(solid(8, 8, PixelFormat::RGB8, [0.0, 0.0, 1.0, 1.0]), 30, 30));
        DEAD_ENDS.with(|n| n.set(0));
        let (g, p, _) = both(&a, &EncodeOptions::default());
        assert_eq!(DEAD_ENDS.with(|n| n.get()), 1);
        assert_eq!(g, p);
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
        let p = prepared(&a, &EncodeOptions::default()).unwrap();
        let q = optimized(&a, &p).unwrap().unwrap();
        assert!(q.imgs.iter().all(|r| r.palette() == pal.as_slice() && r.format().mode == Mode::Indexed));
        assert!(q.imgs[1].width() < 50 || q.imgs[1].height() < 30);
        both(&a, &EncodeOptions::default());
        both(&a, &EncodeOptions { reduce: false, ..EncodeOptions::default() });
    }

    #[test]
    fn the_palette_lookup_finds_every_entry_and_nothing_else() {
        // 256 colours that differ in one byte, and a full grey ramp: every one found, at its first index
        for pal in [
            (0..256u32).map(|i| [i as u8, 7, 7, 255]).collect::<Vec<_>>(),
            (0..256u32).map(|i| [0, 0, 0, i as u8]).collect(),
            (0..256u32).map(|i| [(i * 37) as u8, (i * 11) as u8, 255 - i as u8, 255]).collect(),
        ] {
            let t = Lookup::new(&pal);
            for (k, c) in pal.iter().enumerate() {
                assert_eq!(t.get(*c), Some(k as u8));
            }
            for c in [[1u8, 2, 3, 4], [255, 255, 255, 254], [9, 9, 9, 9]] {
                assert_eq!(t.get(c), pal.iter().position(|p| *p == c).map(|k| k as u8));
            }
        }
        let t = Lookup::new(&[[255; 4], [1, 1, 1, 1], [255; 4]]);
        assert_eq!((t.get([255; 4]), t.get([1, 1, 1, 1]), t.get([0; 4])), (Some(0), Some(1), None));
    }

    #[test]
    fn fit_refuses_what_the_format_cannot_hold() {
        let mk = |fmt: PixelFormat, palette: Vec<[u8; 4]>| {
            let index = Lookup::new(&palette);
            let clear = palette.iter().position(|c| c[3] == 0).map(|k| k as u8);
            Apng { fmt, palette, index, clear, deflate: DeflateOptions::new(Format::Zlib) }
        };
        let rgb = mk(PixelFormat::RGB8, Vec::new());
        assert!(rgb.fit(&[1, 2, 3, 0], 1, 1).unwrap().is_none());
        assert_eq!(rgb.fit(&[1, 2, 3, 255], 1, 1).unwrap().unwrap().to_bytes(), [1, 2, 3]);
        let grey = mk(PixelFormat::GREY8, Vec::new());
        assert!(grey.fit(&[1, 2, 1, 255], 1, 1).unwrap().is_none());
        assert_eq!(grey.fit(&[9, 9, 9, 255], 1, 1).unwrap().unwrap().to_bytes(), [9]);
        let ga = mk(PixelFormat::new(Mode::GreyAlpha, Depth::U8), Vec::new());
        assert_eq!(ga.fit(&[9, 9, 9, 7], 1, 1).unwrap().unwrap().to_bytes(), [9, 7]);
        let fmt = PixelFormat::new(Mode::Indexed, Depth::U8);
        let pal = mk(fmt, vec![[1, 1, 1, 255], [5, 5, 5, 0], [1, 1, 1, 255]]);
        // a clear pixel of any colour takes the clear entry; a colour not there is refused; equal entries: the first
        assert_eq!(pal.fit(&[1, 1, 1, 255, 77, 0, 3, 0], 2, 1).unwrap().unwrap().to_bytes(), [0, 1]);
        assert!(pal.fit(&[2, 1, 1, 255], 1, 1).unwrap().is_none());
        assert!(mk(fmt, vec![[1, 1, 1, 255]]).fit(&[0, 0, 0, 0], 1, 1).unwrap().is_none());
        let g16 = mk(PixelFormat::GREY16, Vec::new());
        let p16: Vec<u8> = [300u16, 300, 300, 65535].iter().flat_map(|v| v.to_ne_bytes()).collect();
        assert_eq!(g16.fit(&p16, 1, 1).unwrap().unwrap().to_bytes(), 300u16.to_ne_bytes());
    }

    #[test]
    fn every_format_plays_the_same() {
        let places = [(4, 4), (20, 10), (20, 10), (40, 30), (0, 0)];
        for fmt in [
            PixelFormat::RGB8,
            PixelFormat::RGBA8,
            PixelFormat::GREY8,
            PixelFormat::new(Mode::GreyAlpha, Depth::U8),
            PixelFormat::new(Mode::Rgb, Depth::U16),
            PixelFormat::RGBA16,
            PixelFormat::GREY16,
        ] {
            let mut a = moving(fmt, &places);
            a.plays = 2;
            // some frames as small pieces, with each disposal and blending
            a.frames[2] = AnimFrame {
                x: 20,
                y: 10,
                dispose: Dispose::Previous,
                blend: Blend::Over,
                ..frame(solid(8, 8, fmt, [0.0, 1.0, 0.0, 1.0]), 20, 10)
            };
            a.frames[3].dispose = Dispose::Background;
            for o in [
                EncodeOptions::default(),
                EncodeOptions { reduce: false, ..EncodeOptions::default() },
                EncodeOptions { compression: Compression::Small, ..EncodeOptions::default() },
                EncodeOptions { interlace: true, ..EncodeOptions::default() },
                EncodeOptions { depth: crate::imaging::png::OutputDepth::Eight, ..EncodeOptions::default() },
            ] {
                both(&a, &o);
            }
        }
    }

    #[test]
    fn a_still_image_and_one_frame() {
        let mut a = moving(PixelFormat::RGBA8, &[(4, 4), (30, 20)]);
        a.still = Some(noise(64, 48, PixelFormat::RGB8, 9));
        let (_, p, _) = both(&a, &EncodeOptions::default());
        let d = crate::imaging::png::decode_animated(&p, &Default::default()).unwrap();
        assert!(d.animation.still.is_some());
        // not sRGB: written as given
        let lin = moving(PixelFormat::RGB8.with_space(ColorSpace::Linear), &[(4, 4), (30, 20)]);
        let (g, p, _) = both(&lin, &EncodeOptions::default());
        assert_eq!(g, p);
        let one = moving(PixelFormat::RGB8, &[]);
        let (g, p, _) = both(&one, &EncodeOptions::default());
        assert_eq!(g, p);
        // a 1 x 1 canvas
        let mut tiny = AnimatedRaster::new(1, 1);
        for k in 0..3 {
            tiny.frames.push(frame(solid(1, 1, PixelFormat::RGBA8, [k as f32 / 2.0, 0.0, 0.0, 0.5]), 0, 0));
        }
        both(&tiny, &EncodeOptions::default());
    }
}
