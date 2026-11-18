//! Writing animated PNG: every frame in one IHDR format, `acTL`, `fcTL` and `fdAT`.

use super::{
    choose, compress_err, deflate_opts, encode_meta, prepare, rows_into, write_head, Compression, DefaultImage,
    EncodeOptions, Filter, Job, Out, Plan,
};
use crate::compress::{DeflateOptions, Deflater, Format};
use crate::imaging::{
    AnimatedRaster, Background, ComposeOptions, ConvertOptions, Delay, Depth, Dispose, ImagingError, Mode, PixelFormat,
    Raster,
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

/// Writes an animation as an APNG file (see [`super::super::encode_animated`]).
pub(crate) fn encode_animated(anim: &AnimatedRaster, o: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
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
    let mut places = Vec::with_capacity(anim.frames.len());
    if let Some(s) = still {
        imgs.push(s.clone());
    }
    for (i, f) in anim.frames.iter().enumerate() {
        let full = (f.x, f.y, f.raster.width(), f.raster.height()) == (0, 0, cw, ch);
        if i == 0 && still.is_none() && !full {
            // the default image covers the canvas: frame 0 on the clear canvas, which is what it shows
            let wide = f.raster.format().depth != Depth::U8;
            let format = if wide { PixelFormat::RGBA16 } else { PixelFormat::RGBA8 };
            imgs.push(anim.compose_frame(0, &ComposeOptions { format, ..ComposeOptions::default() })?);
            places.push((0, 0));
        } else {
            imgs.push(f.raster.clone());
            places.push((f.x, f.y));
        }
    }
    let orig = imgs[0].format();
    let orig_palette = imgs[0].palette().to_vec();
    let mut imgs = imgs.iter().map(|r| prepare(r, o)).collect::<Result<Vec<_>, _>>()?;
    let changed = unify(&mut imgs, o)?;
    let mut meta = anim.meta.clone();
    let mut keep = None;
    if let Some(Background::Index(i)) = meta.background {
        match orig_palette.get(i as usize) {
            Some(c) if changed => meta.background = Some(Background::Rgb([c[0] as u16, c[1] as u16, c[2] as u16])),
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
        scale16: orig.depth != Depth::U8,
        rounded: orig.depth != Depth::U8 && imgs[0].format().depth == Depth::U8,
        orig_palette: if changed { imgs[0].palette() } else { &orig_palette },
    };
    // the streams, chosen for the smallest file with Compression::Small
    let (plan, streams) = if o.compression == Compression::Small {
        let mut best: Option<(Plan, Vec<Vec<u8>>, u64)> = None;
        for p in std::iter::once(&plan).chain(other.as_ref()) {
            let s = imgs.iter().map(|r| smallest(r, p, o.interlace)).collect::<Result<Vec<_>, _>>()?;
            let n = s.iter().map(|v| v.len() as u64).sum::<u64>() + p.raw_size(0, 0);
            if best.as_ref().is_none_or(|b| n < b.2) {
                best = Some((p.clone(), s, n));
            }
        }
        let (p, s, _) = best.expect("a plan");
        (p, Some(s))
    } else {
        (plan, None)
    };
    let mut out = Out { w: Vec::new(), n: 0 };
    let mut actl = (anim.frames.len() as u32).to_be_bytes().to_vec();
    actl.extend_from_slice(&anim.plays.to_be_bytes());
    write_head(&mut out, &job, &plan, Some((b"acTL", &actl)))?;
    let dopts = deflate_opts(o.compression);
    let piece = (o.idat_size as usize).min(0x7FFF_FFFF - 4);
    let mut seq = 0u32;
    let mut streams = streams.map(|v| v.into_iter());
    for (k, img) in imgs.iter().enumerate() {
        let frame = if still.is_some() { k.checked_sub(1) } else { Some(k) };
        if let Some(i) = frame {
            let f = &anim.frames[i];
            let (n, d) = fraction(f.delay);
            let dispose = match f.dispose {
                Dispose::None => 0u8,
                Dispose::Background => 1,
                Dispose::Previous if i == 0 => 1,
                Dispose::Previous => 2,
            };
            let mut c = Vec::with_capacity(26);
            for v in [seq, img.width(), img.height(), places[i].0, places[i].1] {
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
    Ok(out.w)
}
