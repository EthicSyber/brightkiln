//! Transforms between profiles.

use super::{invert, mul, Colors, Curve, Profile, D50, M3};
use crate::imaging::raster::alloc_zeroed;
use crate::imaging::{ColorSpace, Depth, ImagingError, Mode, PixelFormat, Raster, Runner};
use std::sync::{Arc, OnceLock};

#[cfg(test)]
pub(crate) static COPIED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How linear values go from the source to the destination.
#[derive(Clone, Copy, Debug)]
enum Map {
    /// RGB to RGB: `D⁻¹ · S`.
    Rgb(M3),
    /// Grey to RGB: the grey value times `D⁻¹ · D50`.
    GreyToRgb([f64; 3]),
    /// RGB to grey: Y, the second row of `S`.
    RgbToGrey([f64; 3]),
    /// Grey to grey.
    Grey,
}

/// Per-depth tables: each source curve's linear value of every code, and each destination curve's thresholds.
struct Tables {
    /// Per source curve (3 or 1), `max + 1` linear values.
    inp: Vec<Arc<Vec<f64>>>,
    /// Per destination curve (3 or 1), `max` thresholds: entry `k - 1` is the linear value from which code `k`
    /// is given.
    thr: Vec<Arc<Vec<f64>>>,
}

struct Inner {
    src: Profile,
    dst: Profile,
    map: Map,
    same: bool,
    t8: OnceLock<Tables>,
    t16: OnceLock<Tables>,
}

/// A colour transform from one [`Profile`] to another (relative colorimetric).
///
/// **The rule**, for one pixel of a raster whose samples are codes `v` of `max` (255 or 65535) or floats:
///
/// 1. Decode each colour sample with its source curve: `L = curve.eval(v / max)` ([`Curve::eval`]); a raster
///    tagged [`ColorSpace::Linear`] holds linear values already (`L = v / max`, or the float itself unclamped).
///    Grey pixels with an RGB source decode their one sample with each of the three curves.
/// 2. Map the linear values: RGB to RGB by `T = D⁻¹ · S` (`S` the source's colorant matrix, `D` the
///    destination's, the inverse by the adjugate over the determinant, every product summed over k = 0, 1, 2 in
///    order), `out_i = T[i][0] r + T[i][1] g + T[i][2] b`; grey to RGB by `out_i = v_i L` with `v = D⁻¹ · D50`;
///    RGB to grey by `Y = S[1][0] r + S[1][1] g + S[1][2] b`; grey to grey as it is.
/// 3. Encode each value `L` with its destination curve: the code is the number of `k` in `1..=max` whose
///    threshold `t_k <= L`, where `t_k` is the largest of `curve.eval((j - 0.5) / max)` for `j` in `1..=k` (so a
///    curve that falls somewhere is inverted through its rising envelope, and values outside the gamut clip to
///    0 and `max`). Linear-tagged rasters take `round(clamp(L, 0, 1) max)`; linear floats `L` unclamped; floats
///    in an encoded space the 16-bit code over 65535.
///
/// Alpha is copied. Grey pixels become RGB (grey and alpha become RGBA) when the destination is RGB, and RGB
/// pixels grey when it is grey; an indexed raster has its palette transformed (a grey destination writing the
/// grey into red, green and blue). When the two profiles compare equal the raster is returned as it is. Errors:
/// a colour raster with a grey source profile, and CMYK rasters (CMYK profiles are not supported).
///
/// ```
/// use brightkiln::imaging::color::{Profile, Transform};
/// use brightkiln::imaging::{PixelFormat, Raster, Runner};
/// let img = Raster::from_bytes(2, 1, PixelFormat::RGB8, &[0, 0, 0, 255, 255, 255]).unwrap();
/// let t = Transform::new(&Profile::srgb(), &Profile::linear_srgb()).unwrap();
/// assert_eq!(t.apply(&img, &Runner::default()).unwrap().to_bytes(), vec![0, 0, 0, 255, 255, 255]);
/// ```
#[derive(Clone)]
pub struct Transform {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Transform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transform").field("src", &self.inner.src).field("dst", &self.inner.dst).finish()
    }
}

impl Transform {
    /// The transform from `src` to `dst`. Errors: a destination matrix that cannot be inverted (a parsed profile
    /// never has one).
    pub fn new(src: &Profile, dst: &Profile) -> Result<Transform, ImagingError> {
        let dinv = || -> Result<M3, ImagingError> {
            let m = dst.matrix().expect("an RGB destination");
            invert(&m).ok_or_else(|| ImagingError::invalid("the destination's colorant matrix cannot be inverted"))
        };
        let map = match (src.colors(), dst.colors()) {
            (Colors::Rgb { m, .. }, Colors::Rgb { .. }) => Map::Rgb(mul(&dinv()?, m)),
            (Colors::Grey { .. }, Colors::Rgb { .. }) => Map::GreyToRgb(super::mul_vec(&dinv()?, &D50)),
            (Colors::Rgb { m, .. }, Colors::Grey { .. }) => Map::RgbToGrey(m[1]),
            (Colors::Grey { .. }, Colors::Grey { .. }) => Map::Grey,
        };
        let same = src.same(dst);
        let inner = Inner { src: src.clone(), dst: dst.clone(), map, same, t8: OnceLock::new(), t16: OnceLock::new() };
        Ok(Transform { inner: Arc::new(inner) })
    }

    /// The source profile.
    pub fn source(&self) -> &Profile {
        &self.inner.src
    }

    /// The destination profile.
    pub fn destination(&self) -> &Profile {
        &self.inner.dst
    }

    /// Whether the two profiles compare equal (so applying it changes nothing).
    pub fn is_identity(&self) -> bool {
        self.inner.same
    }

    fn tables(&self, depth: Depth) -> &Tables {
        let (cell, max) = match depth {
            Depth::U8 => (&self.inner.t8, 255u32),
            _ => (&self.inner.t16, 65535),
        };
        cell.get_or_init(|| {
            let shared = |cs: Vec<Curve>, f: &dyn Fn(&Curve) -> Vec<f64>| -> Vec<Arc<Vec<f64>>> {
                let mut out: Vec<Arc<Vec<f64>>> = Vec::new();
                for (i, c) in cs.iter().enumerate() {
                    let t = match cs[..i].iter().position(|d| d == c) {
                        Some(j) => out[j].clone(),
                        None => Arc::new(f(c)),
                    };
                    out.push(t);
                }
                out
            };
            let inp = shared(self.inner.src.curves(), &|c| inputs(c, max));
            let thr = shared(self.inner.dst.curves(), &|c| thresholds(c, max));
            Tables { inp, thr }
        })
    }

    /// The output mode for an input mode.
    fn out_mode(&self, mode: Mode) -> Result<Mode, ImagingError> {
        let dst_grey = self.inner.dst.is_grey();
        if self.inner.src.is_grey() && mode.has_color() && mode != Mode::Indexed {
            return Err(ImagingError::invalid("colour pixels with a grey source profile"));
        }
        Ok(match mode {
            Mode::Cmyk => return Err(ImagingError::format("CMYK pixels need a CMYK profile, which is not supported")),
            Mode::Indexed => Mode::Indexed,
            Mode::Grey | Mode::Rgb => {
                if dst_grey {
                    Mode::Grey
                } else {
                    Mode::Rgb
                }
            }
            Mode::GreyAlpha | Mode::Rgba => {
                if dst_grey {
                    Mode::GreyAlpha
                } else {
                    Mode::Rgba
                }
            }
        })
    }

    /// Linear values in, linear values out (`n` 1 or 3 each way, as the profiles are grey or RGB).
    #[inline]
    fn map(&self, l: [f64; 3]) -> [f64; 3] {
        match &self.inner.map {
            Map::Rgb(t) => t.map(|r| r[0] * l[0] + r[1] * l[1] + r[2] * l[2]),
            Map::GreyToRgb(v) => [v[0] * l[0], v[1] * l[0], v[2] * l[0]],
            Map::RgbToGrey(s) => [s[0] * l[0] + s[1] * l[1] + s[2] * l[2], 0.0, 0.0],
            Map::Grey => l,
        }
    }

    /// Transforms a raster on `runner`'s threads (see the rule above); the raster keeps its size, depth and
    /// colour-space tag.
    pub fn apply(&self, r: &Raster, runner: &Runner) -> Result<Raster, ImagingError> {
        let fmt = r.format();
        let mode = self.out_mode(fmt.mode)?;
        if self.inner.same {
            #[cfg(test)]
            COPIED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return Ok(r.clone());
        }
        if fmt.mode == Mode::Indexed {
            let pal: Vec<u8> = r.palette().iter().flatten().copied().collect();
            let pf = PixelFormat { mode: Mode::Rgba, ..fmt };
            let of = PixelFormat { mode: self.out_mode(Mode::Rgba)?, ..fmt };
            let mut o = vec![0u8; pal.len() / 4 * of.bytes_per_pixel()];
            self.run(pf, &pal, of, &mut o, pal.len() / 4);
            let entries: Vec<[u8; 4]> = match of.mode {
                Mode::GreyAlpha => o.as_chunks::<2>().0.iter().map(|&[g, a]| [g, g, g, a]).collect(),
                _ => o.as_chunks::<4>().0.to_vec(),
            };
            let mut out = r.clone();
            out.set_palette(entries)?;
            return Ok(out);
        }
        let ofmt = PixelFormat { mode, ..fmt };
        let shell = Raster::shell(r.width(), r.height(), ofmt)?;
        let obpp = ofmt.bytes_per_pixel();
        let tiles = runner.items(shell.tile_count(), |t| {
            let rect = shell.tile_rect(t);
            let n = rect.w as usize * rect.h as usize;
            let mut px = alloc_zeroed(n * obpp)?;
            self.run(fmt, r.tile(t), ofmt, &mut px, n);
            Ok(Arc::new(px))
        })?;
        Ok(shell.with_tiles(tiles))
    }

    /// Transforms packed pixels in place. The format's mode must stay as it is under this transform (RGB or RGBA
    /// between RGB profiles, grey or grey and alpha between grey profiles); indexed and CMYK are refused.
    ///
    /// ```
    /// use brightkiln::imaging::color::{Profile, Transform};
    /// use brightkiln::imaging::PixelFormat;
    /// let mut px = [255u8, 0, 0, 128];
    /// Transform::new(&Profile::srgb(), &Profile::display_p3()).unwrap().apply_pixels(PixelFormat::RGBA8, &mut px).unwrap();
    /// assert_eq!(px, [234, 51, 35, 128]);
    /// ```
    pub fn apply_pixels(&self, fmt: PixelFormat, data: &mut [u8]) -> Result<(), ImagingError> {
        if fmt.mode == Mode::Indexed || self.out_mode(fmt.mode)? != fmt.mode {
            return Err(ImagingError::invalid("these pixels would change mode: use Transform::apply"));
        }
        let bpp = fmt.bytes_per_pixel();
        if !data.len().is_multiple_of(bpp) {
            return Err(ImagingError::invalid("the data is not a whole number of pixels"));
        }
        if self.inner.same {
            return Ok(());
        }
        let src = data.to_vec();
        self.run(fmt, &src, fmt, data, src.len() / bpp);
        Ok(())
    }

    /// `n` pixels of `src` in `sf` into `dst` in `df` (same depth and space).
    fn run(&self, sf: PixelFormat, src: &[u8], df: PixelFormat, dst: &mut [u8], n: usize) {
        let (si, di) = (sf.mode.channels(), df.mode.channels());
        let (sc, dc) = (if sf.mode.has_alpha() { si - 1 } else { si }, if df.mode.has_alpha() { di - 1 } else { di });
        let lin = sf.space == ColorSpace::Linear;
        let three = !self.inner.src.is_grey();
        match sf.depth {
            Depth::U8 => {
                let t = self.tables(Depth::U8);
                let dec = |c: usize, v: u8| if lin { v as f64 / 255.0 } else { t.inp[c][v as usize] };
                for (s, d) in src.chunks_exact(si).zip(dst.chunks_exact_mut(di)).take(n) {
                    let l = self.decode(s, sc, three, |c, k| dec(c, s[k]));
                    let o = self.map(l);
                    for (c, v) in d.iter_mut().take(dc).enumerate() {
                        *v = encode(&t.thr[c.min(t.thr.len() - 1)], lin, 255.0, o[c]) as u8;
                    }
                    if dc < di {
                        d[dc] = s[sc];
                    }
                }
            }
            Depth::U16 => {
                let t = self.tables(Depth::U16);
                let rd = |s: &[u8], k: usize| u16::from_ne_bytes([s[2 * k], s[2 * k + 1]]);
                let dec = |c: usize, v: u16| if lin { v as f64 / 65535.0 } else { t.inp[c][v as usize] };
                for (s, d) in src.chunks_exact(2 * si).zip(dst.chunks_exact_mut(2 * di)).take(n) {
                    let l = self.decode(s, sc, three, |c, k| dec(c, rd(s, k)));
                    let o = self.map(l);
                    for (c, &oc) in o.iter().enumerate().take(dc) {
                        let v = encode(&t.thr[c.min(t.thr.len() - 1)], lin, 65535.0, oc) as u16;
                        d[2 * c..2 * c + 2].copy_from_slice(&v.to_ne_bytes());
                    }
                    if dc < di {
                        d[2 * dc..2 * dc + 2].copy_from_slice(&s[2 * sc..2 * sc + 2]);
                    }
                }
            }
            Depth::F32 => {
                let t = if lin { None } else { Some(self.tables(Depth::U16)) };
                let curves = self.inner.src.curves();
                let rd = |s: &[u8], k: usize| f32::from_ne_bytes([s[4 * k], s[4 * k + 1], s[4 * k + 2], s[4 * k + 3]]);
                for (s, d) in src.chunks_exact(4 * si).zip(dst.chunks_exact_mut(4 * di)).take(n) {
                    let l = self.decode(s, sc, three, |c, k| {
                        let v = rd(s, k) as f64;
                        if lin {
                            v
                        } else {
                            curves[c].eval(v)
                        }
                    });
                    let o = self.map(l);
                    for (c, &oc) in o.iter().enumerate().take(dc) {
                        let v = match t {
                            None => oc as f32,
                            Some(t) => (encode(&t.thr[c.min(t.thr.len() - 1)], false, 65535.0, oc) / 65535.0) as f32,
                        };
                        d[4 * c..4 * c + 4].copy_from_slice(&v.to_ne_bytes());
                    }
                    if dc < di {
                        d[4 * dc..4 * dc + 4].copy_from_slice(&s[4 * sc..4 * sc + 4]);
                    }
                }
            }
        }
    }

    /// The linear values of one pixel whose colour samples are `sc` (1 or 3): `dec(curve, sample)`.
    #[inline]
    fn decode(&self, _s: &[u8], sc: usize, three: bool, dec: impl Fn(usize, usize) -> f64) -> [f64; 3] {
        match (three, sc) {
            (true, 1) => [dec(0, 0), dec(1, 0), dec(2, 0)],
            (true, _) => [dec(0, 0), dec(1, 1), dec(2, 2)],
            (false, _) => [dec(0, 0), 0.0, 0.0],
        }
    }
}

/// A transform shows a colour picker's images (8-bit RGBA, alpha kept) through it
/// ([`Ui::set_color_picker_display`](crate::ui::Ui::set_color_picker_display)). Pixels it cannot map (a grey
/// destination) are left as they are.
impl crate::ui::ColorMap for Transform {
    fn map_rgba8(&self, px: &mut [u8]) {
        let _ = self.apply_pixels(PixelFormat::RGBA8, px);
    }
    fn key(&self) -> u64 {
        self.inner.src.fingerprint().rotate_left(1) ^ self.inner.dst.fingerprint()
    }
}

/// One linear value as a code: thresholds counted, or rounded when the raster is linear (as a float, `max` at
/// most).
#[inline]
/// A curve's linear value of every code `0..=max`: `curve.eval(k / max)`.
pub(super) fn inputs(c: &Curve, max: u32) -> Vec<f64> {
    let m = max as f64;
    (0..=max).map(|k| c.eval(k as f64 / m)).collect()
}

/// A curve's `max` thresholds: entry `k - 1` is the largest of `curve.eval((j - 0.5) / max)` for `j` in `1..=k`.
pub(super) fn thresholds(c: &Curve, max: u32) -> Vec<f64> {
    let m = max as f64;
    let mut top = f64::NEG_INFINITY;
    (1..=max)
        .map(|k| {
            top = top.max(c.eval((k as f64 - 0.5) / m));
            top
        })
        .collect()
}

fn encode(thr: &[f64], lin: bool, max: f64, l: f64) -> f64 {
    if lin {
        if l.is_nan() {
            0.0
        } else {
            (l.clamp(0.0, 1.0) * max).round()
        }
    } else {
        thr.partition_point(|t| *t <= l) as f64
    }
}
