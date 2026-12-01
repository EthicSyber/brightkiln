//! A reference of linear light in documents (0.34 4a3), written from `Document::set_linear_light`'s documentation
//! with the curves read again by `icc_ref` (its own tag reading and curve arithmetic): decoding a code `k` of `max`
//! gives `curve(k / max)` as `f32` (alpha `k / max`), encoding counts the thresholds at or below a value (alpha
//! rounded), and the pyramid halves in linear values. Needs `icc_ref` as a sibling module.
#![allow(dead_code)]

use super::icc_ref::{curv, para, read, IccFix, RCurve, Rng};
use brightkiln::imaging::color::Profile;
use brightkiln::imaging::composite::{composite, Composite};
use brightkiln::imaging::{ColorSpace, Depth, Mode, PixelFormat, Raster};

/// Linear floats, as the documents draw in.
pub const LIN: PixelFormat = PixelFormat { mode: Mode::Rgba, depth: Depth::F32, space: ColorSpace::Linear };

/// A profile's three curves, with thresholds for both depths.
pub struct LinRef {
    pub curves: Vec<RCurve>,
    thr8: Vec<Vec<f64>>,
    thr16: Vec<Vec<f64>>,
}

fn thresholds(c: &RCurve, max: u32) -> Vec<f64> {
    let mut out = Vec::with_capacity(max as usize);
    let mut top = f64::NEG_INFINITY;
    for k in 1..=max {
        let y = c.at((k as f64 - 0.5) / max as f64);
        if y > top {
            top = y;
        }
        out.push(top);
    }
    out
}

fn max_of(d: Depth) -> u32 {
    if d == Depth::U8 {
        255
    } else {
        65535
    }
}

impl LinRef {
    pub fn new(p: &Profile) -> LinRef {
        let r = read(p.icc());
        let curves = if r.curves.len() == 1 { vec![r.curves[0].clone(); 3] } else { r.curves };
        let thr8 = curves.iter().map(|c| thresholds(c, 255)).collect();
        let thr16 = curves.iter().map(|c| thresholds(c, 65535)).collect();
        LinRef { curves, thr8, thr16 }
    }

    /// Channel `c`'s linear value of code `k` (`f64`, before rounding to `f32`).
    pub fn dec64(&self, c: usize, k: u32, max: u32) -> f64 {
        self.curves[c].at(k as f64 / max as f64)
    }

    /// Channel `c`'s code of linear value `l`: the thresholds at or below it.
    pub fn enc(&self, c: usize, l: f64, max: u32) -> u32 {
        let t = if max == 255 { &self.thr8[c] } else { &self.thr16[c] };
        // bisection of the rising thresholds
        let (mut lo, mut hi) = (0usize, t.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if t[mid] <= l {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo as u32
    }

    /// An RGBA raster of 8 or 16 bits as linear floats.
    pub fn decode(&self, r: &Raster) -> Raster {
        let max = max_of(r.format().depth);
        let codes = codes(r);
        let mut out = Vec::with_capacity(codes.len() * 4);
        for p in codes.chunks(4) {
            for (c, &k) in p.iter().enumerate().take(3) {
                out.extend_from_slice(&(self.dec64(c, k, max) as f32).to_ne_bytes());
            }
            out.extend_from_slice(&(p[3] as f32 / max as f32).to_ne_bytes());
        }
        Raster::from_bytes(r.width(), r.height(), LIN, &out).unwrap()
    }

    /// Linear floats as sRGB-tagged RGBA codes at `depth`.
    pub fn encode(&self, r: &Raster, depth: Depth) -> Raster {
        assert_eq!(r.format(), LIN);
        let max = max_of(depth);
        let b = r.to_bytes();
        let mut codes = Vec::with_capacity(b.len() / 4);
        for p in b.chunks(16) {
            let f = |c: usize| f32::from_ne_bytes([p[4 * c], p[4 * c + 1], p[4 * c + 2], p[4 * c + 3]]);
            for c in 0..3 {
                codes.push(self.enc(c, f(c) as f64, max));
            }
            let a = f(3);
            codes.push(if a.is_nan() { 0 } else { (a.clamp(0.0, 1.0) * max as f32).round() as u32 });
        }
        let fmt = PixelFormat::new(Mode::Rgba, depth);
        from_codes(r.width(), r.height(), fmt, &codes)
    }

    /// `src` (codes, or linear floats already) composited onto `dst` (codes) in linear light by the documented
    /// rule: both decoded, one `composite`, each pixel equal (bit for bit) to the decoded `dst` keeping `dst`'s
    /// codes, else equal to the decoded `src` under it keeping `src`'s, else encoded.
    pub fn composite_keeping(&self, dst: &Raster, src: &Raster, o: &Composite) -> Raster {
        let depth = dst.format().depth;
        let dl = self.decode(dst);
        let coded = src.format() != LIN;
        let sl = if coded { self.decode(src) } else { src.clone() };
        let out = composite(&dl, &sl, o).unwrap();
        let enc = self.encode(&out, depth);
        let (w, h) = (dst.width() as i32, dst.height() as i32);
        let (ob, db, eb, dc) = (out.to_bytes(), dl.to_bytes(), codes(&enc), codes(dst));
        let (sb, sc) = (sl.to_bytes(), if coded { codes(src) } else { Vec::new() });
        let sw = src.width() as i32;
        let mut px = Vec::with_capacity(eb.len());
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                let o16 = &ob[16 * i..16 * i + 16];
                if o16 == &db[16 * i..16 * i + 16] {
                    px.extend_from_slice(&dc[4 * i..4 * i + 4]);
                    continue;
                }
                let (sx, sy) = (x - o.x, y - o.y);
                if coded && sx >= 0 && sy >= 0 && sx < sw && sy < src.height() as i32 {
                    let j = (sy * sw + sx) as usize;
                    if o16 == &sb[16 * j..16 * j + 16] {
                        px.extend_from_slice(&sc[4 * j..4 * j + 4]);
                        continue;
                    }
                }
                px.extend_from_slice(&eb[4 * i..4 * i + 4]);
            }
        }
        from_codes(w as u32, h as u32, dst.format(), &px)
    }

    /// The pyramid's halving in linear light: alpha as on stored values, colour the code of the alpha-weighted
    /// mean of the linear values (in f64, pixels in order).
    pub fn halve(&self, img: &Raster) -> Raster {
        let max = max_of(img.format().depth);
        let (sw, sh) = (img.width() as usize, img.height() as usize);
        let (w, h) = (sw.div_ceil(2), sh.div_ceil(2));
        let c = codes(img);
        let mut out = vec![0u32; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let mut block = Vec::new();
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (px, py) = (2 * x + dx, 2 * y + dy);
                    if px < sw && py < sh {
                        block.push(&c[(py * sw + px) * 4..(py * sw + px) * 4 + 4]);
                    }
                }
                let n = block.len() as u128;
                let alpha: u128 = block.iter().map(|p| p[3] as u128).sum();
                let o = &mut out[(y * w + x) * 4..(y * w + x) * 4 + 4];
                o[3] = ((2 * alpha + n) / (2 * n)) as u32;
                for (ch, v) in o[..3].iter_mut().enumerate() {
                    let mut s = 0f64;
                    for p in &block {
                        s += self.dec64(ch, p[ch], max) * p[3] as f64;
                    }
                    *v = if alpha == 0 { 0 } else { self.enc(ch, s / alpha as f64, max) };
                }
            }
        }
        from_codes(w as u32, h as u32, img.format(), &out)
    }

    /// Every level of a flattened canvas, halved in linear light.
    pub fn levels(&self, flat: &Raster) -> Vec<Raster> {
        let mut v = vec![flat.clone()];
        while v.last().unwrap().width() > 1 || v.last().unwrap().height() > 1 {
            let next = self.halve(v.last().unwrap());
            v.push(next);
        }
        v
    }
}

/// Every code of an RGBA raster of 8 or 16 bits, row by row.
pub fn codes(r: &Raster) -> Vec<u32> {
    let b = r.to_bytes();
    if r.format().depth == Depth::U16 {
        b.chunks(2).map(|c| u16::from_ne_bytes([c[0], c[1]]) as u32).collect()
    } else {
        b.iter().map(|&v| v as u32).collect()
    }
}

fn from_codes(w: u32, h: u32, fmt: PixelFormat, c: &[u32]) -> Raster {
    let bytes: Vec<u8> = if fmt.depth == Depth::U16 {
        c.iter().flat_map(|&v| (v as u16).to_ne_bytes()).collect()
    } else {
        c.iter().map(|&v| v as u8).collect()
    };
    Raster::from_bytes(w, h, fmt, &bytes).unwrap()
}

/// A random curve tag: gamma, each parametric kind, or samples (rising, or falling in places).
pub fn random_curve(rng: &mut Rng) -> Vec<u8> {
    match rng.below(7) {
        0 => curv(&[(256 + rng.below(512)) as u16]),
        1 => para(1, &[1.5 + rng.below(100) as f64 / 100.0, 1.0, 0.0]),
        2 => para(2, &[2.2, 0.95, 0.05, 0.01]),
        3 => para(3, &[2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045]),
        4 => para(4, &[2.6, 0.9, 0.1, 0.07, 0.05, 0.002, 0.003]),
        5 => {
            let n = 2 + rng.below(40) as usize;
            let s: Vec<u16> = (0..n).map(|i| ((i as f64 / (n - 1) as f64).powf(1.8) * 65535.0) as u16).collect();
            curv(&s)
        }
        _ => {
            let n = 3 + rng.below(20) as usize;
            let mut s: Vec<u16> = (0..n).map(|i| (i * 65535 / (n - 1)) as u16).collect();
            let k = 1 + rng.below(n as u32 - 2) as usize;
            s[k] = s[k - 1].saturating_sub(rng.below(3000) as u16); // flat or falling here
            curv(&s)
        }
    }
}

/// A random working profile: a built-in, one curve on every channel, or three curves of their own.
pub fn random_profile(rng: &mut Rng) -> Profile {
    match rng.below(5) {
        0 => Profile::srgb(),
        1 => Profile::display_p3(),
        2 => Profile::linear_srgb(),
        _ => {
            let m = [[0.4361, 0.3851, 0.1431], [0.2225, 0.7169, 0.0606], [0.0139, 0.0971, 0.7141]];
            let c = random_curve(rng);
            let curves =
                if rng.below(2) == 0 { [c.clone(), c.clone(), c] } else { [c, random_curve(rng), random_curve(rng)] };
            Profile::parse(&IccFix::rgb(4, m, curves, "test").bytes()).unwrap()
        }
    }
}
