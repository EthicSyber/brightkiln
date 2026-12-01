//! A profile's own curves, for documents drawn in linear light (0.34 4a3).
//!
//! **Decoding** a code `k` of `max` (255 or 65535): each colour channel's `curve.eval(k / max)` rounded to `f32`;
//! alpha `k / max` as `f32` (the converter's rule). **Encoding** a linear value `L` (`f32`): the number of
//! thresholds `t <= L` of 4a1's rule ([`Transform`](super::Transform), step 3: the curve inverted through its
//! rising envelope; values outside 0..1 clip, NaN gives 0); alpha `round(clamp(a, 0, 1) · max)` (NaN 0). The
//! linear values are those of the profile's own primaries (no matrix): a linear-tagged raster of them.

use super::xform::{inputs, thresholds};
use super::{fnv, Curve, Profile};
use crate::imaging::composite::{composite, Composite};
use crate::imaging::raster::alloc_zeroed;
use crate::imaging::{ColorSpace, Depth, ImagingError, Mode, PixelFormat, Raster, Runner};
use crate::surface::Rect;
use std::sync::{Arc, Mutex, OnceLock};

/// The working format of linear light: RGBA floats, linear-tagged.
pub(crate) const LINEAR_F32: PixelFormat =
    PixelFormat { mode: Mode::Rgba, depth: Depth::F32, space: ColorSpace::Linear };

/// One depth's tables, per channel (equal curves share them).
pub(crate) struct Tables {
    pub(crate) max: u32,
    /// The linear value of every code, as `f32` and as `f64`.
    pub(crate) dec: [Arc<Vec<f32>>; 3],
    pub(crate) dec64: [Arc<Vec<f64>>; 3],
    /// `max` thresholds: entry `k - 1` is the linear value from which code `k` is given.
    pub(crate) thr: [Arc<Vec<f64>>; 3],
}

impl Tables {
    fn new(curves: &[Curve; 3], max: u32) -> Tables {
        let first = |i: usize| curves[..i].iter().position(|c| *c == curves[i]);
        let mut dec64: Vec<Arc<Vec<f64>>> = Vec::new();
        let mut dec: Vec<Arc<Vec<f32>>> = Vec::new();
        let mut thr: Vec<Arc<Vec<f64>>> = Vec::new();
        for (i, c) in curves.iter().enumerate() {
            match first(i) {
                Some(j) => {
                    dec64.push(dec64[j].clone());
                    dec.push(dec[j].clone());
                    thr.push(thr[j].clone());
                }
                None => {
                    let d = inputs(c, max);
                    dec.push(Arc::new(d.iter().map(|&v| v as f32).collect()));
                    dec64.push(Arc::new(d));
                    thr.push(Arc::new(thresholds(c, max)));
                }
            }
        }
        let three = |v: Vec<Arc<Vec<f64>>>| [v[0].clone(), v[1].clone(), v[2].clone()];
        Tables { max, dec: [dec[0].clone(), dec[1].clone(), dec[2].clone()], dec64: three(dec64), thr: three(thr) }
    }

    /// Channel `c`'s code for the linear value `l`.
    #[inline]
    pub(crate) fn enc(&self, c: usize, l: f64) -> u32 {
        self.thr[c].partition_point(|t| *t <= l) as u32
    }

    /// The code of an alpha value.
    #[inline]
    pub(crate) fn enc_alpha(&self, a: f32) -> u32 {
        if a.is_nan() {
            0
        } else {
            (a.clamp(0.0, 1.0) * self.max as f32).round() as u32
        }
    }

    /// One pixel's codes as linear floats.
    #[inline]
    pub(crate) fn dec_px(&self, p: [u32; 4]) -> [f32; 4] {
        [
            self.dec[0][p[0] as usize],
            self.dec[1][p[1] as usize],
            self.dec[2][p[2] as usize],
            p[3] as f32 / self.max as f32,
        ]
    }

    /// One pixel of linear floats as codes.
    #[inline]
    pub(crate) fn enc_px(&self, v: [f32; 4]) -> [u32; 4] {
        [self.enc(0, v[0] as f64), self.enc(1, v[1] as f64), self.enc(2, v[2] as f64), self.enc_alpha(v[3])]
    }
}

/// A profile's three curves with their tables, made once per depth.
pub(crate) struct Lin {
    curves: [Curve; 3],
    key: u64,
    t8: OnceLock<Tables>,
    t16: OnceLock<Tables>,
}

impl std::fmt::Debug for Lin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lin").field("key", &self.key).finish()
    }
}

/// A hash of three curves (what a linear-light group tile was drawn with).
fn curves_key(cs: &[Curve; 3]) -> u64 {
    let mut b = Vec::new();
    for c in cs {
        match c {
            Curve::Identity => b.push(0),
            Curve::Gamma(g) => {
                b.push(1);
                b.extend_from_slice(&g.to_bits().to_le_bytes());
            }
            Curve::Sampled(s) => {
                b.push(2);
                b.extend_from_slice(&(s.len() as u64).to_le_bytes());
                for v in s.iter() {
                    b.extend_from_slice(&v.to_le_bytes());
                }
            }
            Curve::Parametric { kind, params } => {
                b.push(3);
                b.push(*kind);
                for p in params {
                    b.extend_from_slice(&p.to_bits().to_le_bytes());
                }
            }
        }
    }
    fnv(&b)
}

/// Lins made lately (a few profiles at a time are in use).
static MADE: Mutex<Vec<Arc<Lin>>> = Mutex::new(Vec::new());

impl Lin {
    /// The curves of `p` (a grey profile's one curve on every channel), shared with any equal curves made lately.
    pub(crate) fn of(p: &Profile) -> Arc<Lin> {
        let cs = p.curves();
        let curves = if cs.len() == 3 {
            [cs[0].clone(), cs[1].clone(), cs[2].clone()]
        } else {
            [cs[0].clone(), cs[0].clone(), cs[0].clone()]
        };
        let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = made.iter().position(|l| l.curves == curves) {
            let l = made.remove(i);
            made.push(l.clone());
            return l;
        }
        let key = curves_key(&curves);
        let l = Arc::new(Lin { curves, key, t8: OnceLock::new(), t16: OnceLock::new() });
        if made.len() >= 8 {
            made.remove(0);
        }
        made.push(l.clone());
        l
    }

    /// What tells these curves apart (equal curves, equal keys).
    pub(crate) fn key(&self) -> u64 {
        self.key
    }

    /// The tables of a depth (8 bits, else 16).
    pub(crate) fn tables(&self, depth: Depth) -> &Tables {
        match depth {
            Depth::U8 => self.t8.get_or_init(|| Tables::new(&self.curves, 255)),
            _ => self.t16.get_or_init(|| Tables::new(&self.curves, 65535)),
        }
    }

    /// An RGBA raster of 8 or 16 bits decoded into [`LINEAR_F32`], tile by tile on `runner`.
    pub(crate) fn decode(&self, r: &Raster, runner: &Runner) -> Result<Raster, ImagingError> {
        let f = r.format();
        if f.mode != Mode::Rgba || f.depth == Depth::F32 {
            return Err(ImagingError::invalid("linear light decodes 8- or 16-bit RGBA"));
        }
        let t = self.tables(f.depth);
        let shell = Raster::shell(r.width(), r.height(), LINEAR_F32)?;
        let tiles = runner.items(shell.tile_count(), |k| {
            let src = r.tile(k);
            let n = src.len() / f.bytes_per_pixel();
            let mut out = alloc_zeroed(n * 16)?;
            for (i, o) in out.as_chunks_mut::<16>().0.iter_mut().enumerate() {
                let p = match f.depth {
                    Depth::U8 => {
                        let s = &src[4 * i..4 * i + 4];
                        [s[0] as u32, s[1] as u32, s[2] as u32, s[3] as u32]
                    }
                    _ => {
                        let s = &src[8 * i..8 * i + 8];
                        let g = |c: usize| u16::from_ne_bytes([s[2 * c], s[2 * c + 1]]) as u32;
                        [g(0), g(1), g(2), g(3)]
                    }
                };
                let v = t.dec_px(p);
                for (c, x) in v.iter().enumerate() {
                    o[4 * c..4 * c + 4].copy_from_slice(&x.to_ne_bytes());
                }
            }
            Ok(Arc::new(out))
        })?;
        Ok(shell.with_tiles(tiles))
    }

    /// A [`LINEAR_F32`] raster encoded into sRGB-tagged RGBA at `depth` (8 or 16 bits), tile by tile on `runner`.
    pub(crate) fn encode(&self, r: &Raster, depth: Depth, runner: &Runner) -> Result<Raster, ImagingError> {
        if r.format() != LINEAR_F32 || depth == Depth::F32 {
            return Err(ImagingError::invalid("linear light encodes linear RGBA floats to 8 or 16 bits"));
        }
        let t = self.tables(depth);
        let ofmt = PixelFormat { mode: Mode::Rgba, depth, space: ColorSpace::Srgb };
        let shell = Raster::shell(r.width(), r.height(), ofmt)?;
        let obpp = ofmt.bytes_per_pixel();
        let tiles = runner.items(shell.tile_count(), |k| {
            let src = r.tile(k);
            let n = src.len() / 16;
            let mut out = alloc_zeroed(n * obpp)?;
            for (i, s) in src.as_chunks::<16>().0.iter().enumerate() {
                let g = |c: usize| f32::from_ne_bytes([s[4 * c], s[4 * c + 1], s[4 * c + 2], s[4 * c + 3]]);
                let p = t.enc_px([g(0), g(1), g(2), g(3)]);
                match depth {
                    Depth::U8 => {
                        for (c, v) in p.iter().enumerate() {
                            out[4 * i + c] = *v as u8;
                        }
                    }
                    _ => {
                        for (c, v) in p.iter().enumerate() {
                            out[8 * i + 2 * c..8 * i + 2 * c + 2].copy_from_slice(&(*v as u16).to_ne_bytes());
                        }
                    }
                }
            }
            Ok(Arc::new(out))
        })?;
        Ok(shell.with_tiles(tiles))
    }

    /// Channel `c`'s linear value of a stored value 0 to 1 (not rounded to a code), as `f32`.
    pub(crate) fn linear(&self, c: usize, v: f32) -> f32 {
        self.curves[c].eval(v as f64) as f32
    }

    /// `src` composited onto `dst` (8- or 16-bit RGBA codes) in linear light: `dst` decoded, `src` decoded unless it
    /// is [`LINEAR_F32`] already, one [`composite`] with `o`, the result encoded at `dst`'s depth. A pixel whose
    /// linear result is bit for bit `dst`'s decoded pixel keeps `dst`'s codes, and one equal to `src`'s decoded
    /// pixel there keeps `src`'s codes, so what the composite leaves or copies keeps its bytes whatever the curve.
    pub(crate) fn composite_keeping(
        &self,
        dst: &Raster,
        src: &Raster,
        o: &Composite,
        runner: &Runner,
    ) -> Result<Raster, ImagingError> {
        let f = dst.format();
        if f.mode != Mode::Rgba || f.depth == Depth::F32 {
            return Err(ImagingError::invalid("linear light composites onto 8- or 16-bit RGBA"));
        }
        let dl = self.decode(dst, runner)?;
        let coded = src.format() != LINEAR_F32;
        let sl = if coded { self.decode(src, runner)? } else { src.clone() };
        let out = composite(&dl, &sl, o)?;
        let t = self.tables(f.depth);
        let bpp = f.bytes_per_pixel();
        let srect = Rect { x: o.x, y: o.y, w: src.width() as i32, h: src.height() as i32 };
        let shell = Raster::shell(dst.width(), dst.height(), f)?;
        let tiles = runner.items(shell.tile_count(), |k| {
            let r = shell.tile_rect(k);
            let (ob, db, dc) = (out.tile(k), dl.tile(k), dst.tile(k));
            let n = r.w as usize * r.h as usize;
            // the source's decoded and coded pixels over this tile, where it lies
            let over = meet(r, srect).filter(|_| coded);
            let (sv, sc) = match over {
                Some(a) => {
                    let at = Rect { x: a.x - srect.x, y: a.y - srect.y, w: a.w, h: a.h };
                    let mut v = alloc_zeroed(a.w as usize * a.h as usize * 16)?;
                    sl.read_rect(at, LINEAR_F32, &mut v, a.w as usize * 16)?;
                    let mut c = alloc_zeroed(a.w as usize * a.h as usize * bpp)?;
                    src.read_rect(at, f, &mut c, a.w as usize * bpp)?;
                    (v, c)
                }
                None => (Vec::new(), Vec::new()),
            };
            let mut px = alloc_zeroed(n * bpp)?;
            for i in 0..n {
                let o16 = &ob[16 * i..16 * i + 16];
                let p = &mut px[bpp * i..bpp * i + bpp];
                if o16 == &db[16 * i..16 * i + 16] {
                    p.copy_from_slice(&dc[bpp * i..bpp * i + bpp]);
                    continue;
                }
                if let Some(a) = over {
                    let (x, y) = (r.x + (i % r.w as usize) as i32, r.y + (i / r.w as usize) as i32);
                    if x >= a.x && y >= a.y && x < a.x + a.w && y < a.y + a.h {
                        let j = (y - a.y) as usize * a.w as usize + (x - a.x) as usize;
                        if o16 == &sv[16 * j..16 * j + 16] {
                            p.copy_from_slice(&sc[bpp * j..bpp * j + bpp]);
                            continue;
                        }
                    }
                }
                let g = |c: usize| f32::from_ne_bytes([o16[4 * c], o16[4 * c + 1], o16[4 * c + 2], o16[4 * c + 3]]);
                let e = t.enc_px([g(0), g(1), g(2), g(3)]);
                if f.depth == Depth::U8 {
                    for (d, v) in p.iter_mut().zip(e) {
                        *d = v as u8;
                    }
                } else {
                    for (c, v) in e.iter().enumerate() {
                        p[2 * c..2 * c + 2].copy_from_slice(&(*v as u16).to_ne_bytes());
                    }
                }
            }
            Ok(Arc::new(px))
        })?;
        Ok(shell.with_tiles(tiles))
    }
}

/// The overlap of two rectangles, if any.
fn meet(a: Rect, b: Rect) -> Option<Rect> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let x1 = (a.x as i64 + a.w as i64).min(b.x as i64 + b.w as i64);
    let y1 = (a.y as i64 + a.h as i64).min(b.y as i64 + b.h as i64);
    (x1 > x0 as i64 && y1 > y0 as i64).then(|| Rect {
        x: x0,
        y: y0,
        w: (x1 - x0 as i64) as i32,
        h: (y1 - y0 as i64) as i32,
    })
}
