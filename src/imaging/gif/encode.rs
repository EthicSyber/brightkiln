//! Writing GIF files.

use super::super::anim::frame_rgba8;
use super::super::lzw;
use super::super::quantize::quantize_with;
use super::super::{
    AnimFrame, AnimatedRaster, Blend, ConvertOptions, Delay, Depth, Dispose, Dither, ImageMeta, ImagingError, Mode,
    PixelFormat, QuantizeOptions, Raster,
};
use super::{COMMENT_KEY, XMP_KEY};
use std::collections::HashMap;

/// Which colour tables [`encode_animated`] writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tables {
    /// One global table, and a local table for a frame whose colours fit a table of their own exactly when the
    /// global table cannot hold them exactly, or when it can but the local table makes the file smaller (the
    /// default). Every frame of at most 256 colours is then written exactly.
    #[default]
    Auto,
    /// One global table for every frame.
    Global,
    /// A local table for every frame (each frame quantized on its own).
    Local,
}

/// Options for writing GIF files.
///
/// GIF holds up to 256 colours per frame, one of them transparent, and no partial transparency, so:
///
/// - alpha is cut at 128: lower is transparent, the rest opaque;
/// - indexed rasters are written with their own palettes (entries made transparent or opaque as above, every
///   transparent entry mapped to one);
/// - other rasters are converted to 8-bit RGBA and mapped onto a palette from [`quantize`](super::super::quantize)
///   with [`EncodeOptions::quantize`]: one palette from all frames together, so colours do not flicker from frame
///   to frame. Colours already in the palette are written exactly; others are dithered with the options' dither
///   (by default an 8 x 8 ordered dither, laid on the canvas's own coordinates, which stays still from frame to
///   frame and compresses better than error diffusion);
/// - delays are rounded to hundredths of a second (at most 655.35 s), and a play count above 65 536 is cut to
///   65 536 (GIF stores the plays after the first);
/// - a frame drawn with [`Blend::Source`] whose clear pixels would clear what is under them cannot be said in GIF
///   (a GIF frame only draws over): such animations are written as their composed canvases instead, every frame
///   the whole canvas, cleared after it is shown;
/// - [`AnimatedRaster::background`] is written as the global table's entry nearest to it (it is added to the
///   table when there is room);
/// - the comments (`Comment` text entries), the ICC profile, XMP and a [`Density`](super::super::Density) as the
///   pixel aspect ratio are written; other metadata is dropped.
///
/// ```
/// use brightkiln::imaging::{gif, Dither};
/// let o = gif::EncodeOptions::default();
/// assert_eq!(o.quantize.colors, 256);
/// assert_eq!(o.quantize.dither, Dither::Ordered { size: 8, amount: None });
/// assert_eq!((o.tables, o.interlace), (gif::Tables::Auto, false));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct EncodeOptions {
    /// How colours are chosen for rasters that are not indexed (default: 256 colours, 3 refinement passes, an
    /// 8 x 8 ordered dither).
    pub quantize: QuantizeOptions,
    /// Which colour tables are written.
    pub tables: Tables,
    /// Write interlaced frames (rows in four passes; default false).
    pub interlace: bool,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        EncodeOptions {
            quantize: QuantizeOptions {
                dither: Dither::Ordered { size: 8, amount: None },
                ..QuantizeOptions::default()
            },
            tables: Tables::Auto,
            interlace: false,
        }
    }
}

/// Writes one image as a GIF file (see [`EncodeOptions`]).
pub fn encode(r: &Raster, meta: &ImageMeta, opts: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    encode_animated(&AnimatedRaster::still_image(r.clone(), meta.clone()), opts)
}

/// A frame ready to map: where it goes and its pixels.
struct Src {
    raster: Raster,
    x: u32,
    y: u32,
    delay: Delay,
    dispose: Dispose,
}

/// A frame's pixels as GIF can hold them: 8-bit RGBA with alpha 0 or 255 (clear pixels all zero), and, for
/// indexed rasters, the indices and palette made the same way.
struct Prep {
    rgba: Vec<u8>,
    indexed: Option<(Vec<u8>, Vec<[u8; 4]>)>,
}

fn cut(c: [u8; 4]) -> [u8; 4] {
    if c[3] < 128 {
        [0; 4]
    } else {
        [c[0], c[1], c[2], 255]
    }
}

fn prep(r: &Raster) -> Result<Prep, ImagingError> {
    if r.format().mode == Mode::Indexed {
        let mut pal: Vec<[u8; 4]> = r.palette().iter().map(|&c| cut(c)).collect();
        let mut clear = pal.iter().position(|c| c[3] == 0);
        let mut map = [0u8; 256];
        for (k, m) in map.iter_mut().enumerate() {
            *m = k as u8;
        }
        let mut raw = vec![0u8; r.width() as usize * r.height() as usize];
        for (y, row) in raw.chunks_exact_mut(r.width() as usize).enumerate() {
            r.raw_row(0, y as u32, row);
        }
        // indices past the palette are clear (as everywhere else); give them the clear entry
        if raw.iter().any(|&v| v as usize >= pal.len()) && clear.is_none() {
            if pal.len() < 256 {
                pal.push([0; 4]);
                clear = Some(pal.len() - 1);
            } else {
                // a full palette without a clear entry, yet indices past it: impossible (256 entries cover all)
                clear = Some(0);
            }
        }
        if let Some(t) = clear {
            for (k, m) in map.iter_mut().enumerate() {
                if k >= pal.len() || pal[k][3] == 0 {
                    *m = t as u8;
                }
            }
        }
        let idx: Vec<u8> = raw.iter().map(|&v| map[v as usize]).collect();
        let mut rgba = Vec::with_capacity(idx.len() * 4);
        for &v in &idx {
            rgba.extend_from_slice(&pal[v as usize]);
        }
        return Ok(Prep { rgba, indexed: Some((idx, pal)) });
    }
    let mut rgba = frame_rgba8(r)?;
    for c in rgba.as_chunks_mut::<4>().0 {
        *c = cut(*c);
    }
    Ok(Prep { rgba, indexed: None })
}

/// Whether some frame drawn with [`Blend::Source`] clears pixels a GIF frame (which only draws over) would leave
/// as they are; checked on the transparency masks GIF sees.
fn needs_canvases(anim: &AnimatedRaster) -> Result<bool, ImagingError> {
    if anim.frames.iter().all(|f| f.blend == Blend::Over) {
        return Ok(false);
    }
    let cw = anim.width as usize;
    let mut canvas = vec![false; cw * anim.height as usize];
    let mut saved: Vec<bool> = Vec::new();
    for f in &anim.frames {
        let p = prep(&f.raster)?;
        let (fw, fh) = (f.raster.width() as usize, f.raster.height() as usize);
        let (x, y) = (f.x as usize, f.y as usize);
        if f.dispose == Dispose::Previous {
            saved.clear();
            for j in 0..fh {
                saved.extend_from_slice(&canvas[(y + j) * cw + x..][..fw]);
            }
        }
        for j in 0..fh {
            let row = &mut canvas[(y + j) * cw + x..][..fw];
            for (c, px) in row.iter_mut().zip(p.rgba[j * fw * 4..].as_chunks::<4>().0) {
                let opaque = px[3] != 0;
                if f.blend == Blend::Source && !opaque && *c {
                    return Ok(true);
                }
                *c |= opaque;
            }
        }
        match f.dispose {
            Dispose::None => {}
            Dispose::Background => {
                for j in 0..fh {
                    canvas[(y + j) * cw + x..][..fw].fill(false);
                }
            }
            Dispose::Previous => {
                for j in 0..fh {
                    canvas[(y + j) * cw + x..][..fw].copy_from_slice(&saved[j * fw..][..fw]);
                }
            }
        }
    }
    Ok(false)
}

/// The frames to write: the animation's own, or its composed canvases when GIF cannot say it otherwise.
fn sources(anim: &AnimatedRaster) -> Result<Vec<Src>, ImagingError> {
    if needs_canvases(anim)? {
        let mut out = Vec::with_capacity(anim.frames.len());
        for (f, c) in anim.frames.iter().zip(anim.canvases(&Default::default())?) {
            out.push(Src { raster: c?, x: 0, y: 0, delay: f.delay, dispose: Dispose::Background });
        }
        return Ok(out);
    }
    Ok(anim
        .frames
        .iter()
        .map(|f: &AnimFrame| Src { raster: f.raster.clone(), x: f.x, y: f.y, delay: f.delay, dispose: f.dispose })
        .collect())
}

/// The bits of a table of `n` entries (1 to 8; a table holds `1 << bits` entries).
fn table_bits(n: usize) -> u32 {
    let mut b = 1;
    while (1usize << b) < n {
        b += 1;
    }
    b
}

/// Packed colours as keys.
fn key(c: [u8; 4]) -> u32 {
    u32::from_be_bytes(c)
}

/// The indices of `rgba` in `pal` when every colour is in it exactly.
fn exact(rgba: &[u8], pal: &[[u8; 4]]) -> Option<Vec<u8>> {
    let mut at: HashMap<u32, u8> = HashMap::new();
    for (k, &c) in pal.iter().enumerate().rev() {
        at.insert(key(c), k as u8);
    }
    rgba.as_chunks::<4>().0.iter().map(|&c| at.get(&key(c)).copied()).collect()
}

/// Whether `rgba` has at most 256 distinct colours.
fn few_colours(rgba: &[u8]) -> bool {
    let mut seen: HashMap<u32, ()> = HashMap::new();
    for &c in rgba.as_chunks::<4>().0 {
        seen.insert(key(c), ());
        if seen.len() > 256 {
            return false;
        }
    }
    true
}

/// Maps a frame's pixels onto `pal`: exactly when every colour is there, else with the dither, laid on the
/// canvas's coordinates.
fn map(s: &Src, rgba: &[u8], pal: &[[u8; 4]], q: &QuantizeOptions) -> Result<Vec<u8>, ImagingError> {
    if let Some(v) = exact(rgba, pal) {
        return Ok(v);
    }
    let (w, h) = (s.raster.width() as usize, s.raster.height() as usize);
    let (px, py) = match q.dither {
        Dither::Ordered { size, .. } if size > 0 => ((s.x % size) as usize, (s.y % size) as usize),
        _ => (0, 0),
    };
    let (pw, ph) = (w + px, h + py);
    let mut buf = vec![0u8; pw * ph * 4];
    for j in 0..h {
        buf[((j + py) * pw + px) * 4..][..w * 4].copy_from_slice(&rgba[j * w * 4..][..w * 4]);
    }
    let r = Raster::from_bytes(pw as u32, ph as u32, PixelFormat::RGBA8, &buf)?;
    let co = ConvertOptions { palette: Some(pal.to_vec()), dither: q.dither, threads: q.threads, ..Default::default() };
    let ix = r.convert(PixelFormat::new(Mode::Indexed, Depth::U8), &co)?.to_bytes();
    let mut out = Vec::with_capacity(w * h);
    for j in 0..h {
        out.extend_from_slice(&ix[(j + py) * pw + px..][..w]);
    }
    Ok(out)
}

/// One frame as it will be written.
struct Coded {
    /// The local table, or `None` for the global one.
    local: Option<Vec<[u8; 4]>>,
    /// The LZW data (not yet in sub-blocks) and its minimum code size.
    lzw: Vec<u8>,
    mcs: u8,
    transparent: Option<u8>,
}

/// LZW-codes indices for a table of `n` entries.
fn code(idx: &[u8], n: usize, w: usize, interlace: bool) -> (Vec<u8>, u8) {
    let mcs = table_bits(n).max(2) as u8;
    let mut out = Vec::new();
    let mut enc = lzw::Encoder::gif(mcs);
    if interlace && w > 0 {
        let h = idx.len() / w;
        let mut rows = Vec::with_capacity(idx.len());
        for (start, step) in [(0, 8), (4, 8), (2, 4), (1, 2)] {
            for y in (start..h).step_by(step) {
                rows.extend_from_slice(&idx[y * w..(y + 1) * w]);
            }
        }
        enc.encode(&rows, &mut out);
    } else {
        enc.encode(idx, &mut out);
    }
    (out, mcs)
}

/// The transparent index: the table's first clear entry (written even when the frame does not use it, so the table
/// reads back as it was).
fn clear_index(pal: &[[u8; 4]]) -> Option<u8> {
    pal.iter().position(|c| c[3] == 0).map(|t| t as u8)
}

fn coded(idx: Vec<u8>, pal: Option<Vec<[u8; 4]>>, global: &[[u8; 4]], w: usize, interlace: bool) -> Coded {
    let table = pal.as_deref().unwrap_or(global);
    let (lzw, mcs) = code(&idx, table.len(), w, interlace);
    let transparent = clear_index(table);
    Coded { local: pal, lzw, mcs, transparent }
}

fn size(c: &Coded) -> usize {
    c.lzw.len() + c.local.as_ref().map_or(0, |p| 3 << table_bits(p.len()))
}

/// Writes an animation as a GIF file (see [`EncodeOptions`]).
pub fn encode_animated(anim: &AnimatedRaster, opts: &EncodeOptions) -> Result<Vec<u8>, ImagingError> {
    anim.validate()?;
    if anim.width > 65535 || anim.height > 65535 {
        return Err(ImagingError::invalid("GIF images are at most 65 535 pixels wide and tall"));
    }
    let srcs = sources(anim)?;
    let q = &opts.quantize;
    // the global palette
    let global: Vec<[u8; 4]> = if opts.tables == Tables::Local {
        Vec::new()
    } else {
        // indexed frames that all share one palette keep it (and their indices)
        let first = &srcs[0].raster;
        let same =
            srcs.iter().all(|s| s.raster.format().mode == Mode::Indexed && s.raster.palette() == first.palette());
        match prep(first)?.indexed {
            Some((_, p)) if same => p,
            _ => quantize_with(srcs.len(), |i| Ok(prep(&srcs[i].raster)?.rgba), q)?,
        }
    };
    let mut global = global;
    if let Some(c) = anim.background {
        // the background colour goes in the global table when there is room, so it reads back as it was
        let c = [c[0], c[1], c[2], 255];
        if opts.tables != Tables::Local && !global.contains(&c) && global.len() < 256 {
            global.push(c);
        }
    }
    let mut frames = Vec::with_capacity(srcs.len());
    for s in &srcs {
        let w = s.raster.width() as usize;
        let p = prep(&s.raster)?;
        let c = match opts.tables {
            Tables::Local => {
                let (idx, pal) = match p.indexed {
                    Some(v) => v,
                    None => {
                        let pal = quantize_with(1, |_| Ok(p.rgba.clone()), q)?;
                        (map(s, &p.rgba, &pal, q)?, pal)
                    }
                };
                coded(idx, Some(pal), &global, w, opts.interlace)
            }
            Tables::Global | Tables::Auto => {
                let (gidx, g_exact) = match &p.indexed {
                    Some((idx, pal)) if global.starts_with(pal) => (idx.clone(), true),
                    _ => match exact(&p.rgba, &global) {
                        Some(v) => (v, true),
                        None => (map(s, &p.rgba, &global, q)?, false),
                    },
                };
                let g = coded(gidx, None, &global, w, opts.interlace);
                let local = if opts.tables == Tables::Global {
                    None
                } else if let Some((idx, pal)) = p.indexed {
                    (!global.starts_with(&pal)).then_some((idx, pal))
                } else if few_colours(&p.rgba) {
                    let pal = quantize_with(
                        1,
                        |_| Ok(p.rgba.clone()),
                        &QuantizeOptions { reserve: Vec::new(), ..q.clone() },
                    )?;
                    exact(&p.rgba, &pal).map(|idx| (idx, pal))
                } else {
                    None
                };
                match local {
                    Some((idx, pal)) => {
                        let l = coded(idx, Some(pal), &global, w, opts.interlace);
                        if !g_exact || size(&l) < size(&g) {
                            l
                        } else {
                            g
                        }
                    }
                    None => g,
                }
            }
        };
        frames.push(c);
    }
    let uses_global = frames.iter().any(|c| c.local.is_none());
    Ok(write(anim, &srcs, &frames, if uses_global { Some(&global) } else { None }, opts))
}

fn put16(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&(v.min(65535) as u16).to_le_bytes());
}

fn put_table(out: &mut Vec<u8>, pal: &[[u8; 4]]) {
    let n = 1usize << table_bits(pal.len());
    for k in 0..n {
        let c = pal.get(k).copied().unwrap_or([0, 0, 0, 255]);
        out.extend_from_slice(&c[..3]);
    }
}

/// Writes `data` as sub-blocks and the terminator.
fn put_blocks(out: &mut Vec<u8>, data: &[u8]) {
    for c in data.chunks(255) {
        out.push(c.len() as u8);
        out.extend_from_slice(c);
    }
    out.push(0);
}

fn write(
    anim: &AnimatedRaster,
    srcs: &[Src],
    frames: &[Coded],
    global: Option<&Vec<[u8; 4]>>,
    opts: &EncodeOptions,
) -> Vec<u8> {
    let meta = &anim.meta;
    let mut out = Vec::new();
    out.extend_from_slice(b"GIF89a");
    put16(&mut out, anim.width);
    put16(&mut out, anim.height);
    let mut packed = 7 << 4; // 8 bits of colour resolution
    if let Some(g) = global {
        packed |= 0x80 | (table_bits(g.len()) - 1) as u8;
    }
    out.push(packed);
    let bg = match (global, anim.background) {
        (Some(g), Some(c)) => nearest(g, c),
        _ => 0,
    };
    out.push(bg);
    let aspect = meta.density.map_or(0, |d| {
        if d.x == 0 || d.y == 0 || d.x == d.y {
            return 0;
        }
        let a = (64.0 * d.y as f64 / d.x as f64).round() - 15.0;
        a.clamp(1.0, 255.0) as u8
    });
    out.push(aspect);
    if let Some(g) = global {
        put_table(&mut out, g);
    }
    let animated = frames.len() > 1;
    if animated && anim.plays != 1 {
        out.extend_from_slice(&[0x21, 0xFF, 11]);
        out.extend_from_slice(b"NETSCAPE2.0");
        out.extend_from_slice(&[3, 1]);
        put16(&mut out, if anim.plays == 0 { 0 } else { anim.plays - 1 });
        out.push(0);
    }
    if let Some(icc) = &meta.icc {
        out.extend_from_slice(&[0x21, 0xFF, 11]);
        out.extend_from_slice(b"ICCRGBG1012");
        put_blocks(&mut out, &icc.data);
    }
    for t in &meta.text {
        if t.key == COMMENT_KEY {
            out.extend_from_slice(&[0x21, 0xFE]);
            put_blocks(&mut out, t.value.as_bytes());
        } else if t.key == XMP_KEY && !t.value.as_bytes().contains(&0) {
            out.extend_from_slice(&[0x21, 0xFF, 11]);
            out.extend_from_slice(b"XMP DataXMP");
            out.extend_from_slice(t.value.as_bytes());
            // the "magic trailer": readers walking the raw XMP as blocks land on the terminator
            out.push(1);
            out.extend((0..=255u8).rev());
            out.push(0);
        }
    }
    for (s, c) in srcs.iter().zip(frames) {
        if animated || c.transparent.is_some() {
            let d: u8 = match s.dispose {
                Dispose::None => animated as u8,
                Dispose::Background => 2,
                Dispose::Previous => 3,
            };
            out.extend_from_slice(&[0x21, 0xF9, 4, (d << 2) | c.transparent.is_some() as u8]);
            put16(&mut out, s.delay.centis_rounded().min(65535) as u32);
            out.extend_from_slice(&[c.transparent.unwrap_or(0), 0]);
        }
        out.push(0x2C);
        put16(&mut out, s.x);
        put16(&mut out, s.y);
        put16(&mut out, s.raster.width());
        put16(&mut out, s.raster.height());
        let mut packed = if opts.interlace { 0x40 } else { 0 };
        if let Some(l) = &c.local {
            packed |= 0x80 | (table_bits(l.len()) - 1) as u8;
        }
        out.push(packed);
        if let Some(l) = &c.local {
            put_table(&mut out, l);
        }
        out.push(c.mcs);
        put_blocks(&mut out, &c.lzw);
    }
    out.push(0x3B);
    out
}

/// The opaque entry of `pal` nearest to `c` (exact when it is there).
fn nearest(pal: &[[u8; 4]], c: [u8; 4]) -> u8 {
    let d = |p: &[u8; 4]| -> u32 {
        (0..3).map(|k| (p[k] as i32 - c[k] as i32).pow(2) as u32).sum::<u32>() + if p[3] == 0 { 1 << 20 } else { 0 }
    };
    pal.iter().enumerate().min_by_key(|(_, p)| d(p)).map_or(0, |(k, _)| k as u8)
}
