//! A naive f64 reference for the imaging filters: direct per-pixel sums over edge-mapped, premultiplied pixels.

#![allow(dead_code)]

use brightkiln::imaging::{ColorSpace, Depth, Edge, Mode, PixelFormat, Raster};
use brightkiln::Rect;

/// An image as straight, normalized RGBA in its own colour space (grey as r = g = b).
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[f64; 4]>,
    /// The format results come back in.
    pub out: PixelFormat,
}

pub fn out_format(img: &Raster) -> PixelFormat {
    let f = img.format();
    match f.mode {
        Mode::Indexed => {
            let m = if img.palette().iter().any(|c| c[3] != 255) { Mode::Rgba } else { Mode::Rgb };
            PixelFormat { mode: m, depth: Depth::U8, space: f.space }
        }
        Mode::Cmyk => PixelFormat { mode: Mode::Rgb, ..f },
        _ => f,
    }
}

/// Reads every pixel as straight RGBA floats in the image's own space.
pub fn rgba(img: &Raster) -> Vec<[f64; 4]> {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let fmt = PixelFormat { mode: Mode::Rgba, depth: Depth::F32, space: img.format().space };
    let mut b = vec![0u8; w * h * 16];
    img.read_rect(Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, fmt, &mut b, w * 16).unwrap();
    b.as_chunks::<16>()
        .0
        .iter()
        .map(|p| {
            let f = |i: usize| f32::from_ne_bytes([p[4 * i], p[4 * i + 1], p[4 * i + 2], p[4 * i + 3]]) as f64;
            [f(0), f(1), f(2), f(3)]
        })
        .collect()
}

pub fn load(img: &Raster) -> Img {
    Img { w: img.width() as usize, h: img.height() as usize, px: rgba(img), out: out_format(img) }
}

pub fn s2l(v: f64) -> f64 {
    let a = v.abs();
    let r = if a <= 0.04045 { a / 12.92 } else { ((a + 0.055) / 1.055).powf(2.4) };
    r.copysign(v)
}

pub fn l2s(v: f64) -> f64 {
    let a = v.abs();
    let r = if a <= 0.0031308 { a * 12.92 } else { 1.055 * a.powf(1.0 / 2.4) - 0.055 };
    r.copysign(v)
}

fn map(edge: Edge, v: i64, n: i64) -> Option<i64> {
    match edge {
        Edge::Clamp => Some(v.clamp(0, n - 1)),
        Edge::Wrap => Some(v.rem_euclid(n)),
        Edge::Mirror => {
            if n == 1 {
                return Some(0);
            }
            let p = 2 * (n - 1);
            let m = v.rem_euclid(p);
            Some(if m >= n { p - m } else { m })
        }
        Edge::Reflect => {
            let m = v.rem_euclid(2 * n);
            Some(if m >= n { 2 * n - 1 - m } else { m })
        }
        _ => (0..n).contains(&v).then_some(v),
    }
}

/// The settings a reference run uses.
#[derive(Clone, Copy)]
pub struct Ref {
    pub edge: Edge,
    pub linear: bool,
}

impl Img {
    pub fn has_alpha(&self) -> bool {
        self.out.mode.has_alpha()
    }

    fn to_lin(&self, r: Ref) -> bool {
        r.linear && self.out.space == ColorSpace::Srgb
    }

    /// The straight pixel at (x, y), which may be outside, in the working space.
    pub fn at(&self, r: Ref, x: i64, y: i64) -> [f64; 4] {
        let c = match (map(r.edge, x, self.w as i64), map(r.edge, y, self.h as i64)) {
            (Some(x), Some(y)) => self.px[y as usize * self.w + x as usize],
            _ => match r.edge {
                Edge::Constant(c) => {
                    let mut c = c.map(|v| v as f64);
                    // the constant goes through the output format (grey takes its luma, no alpha means opaque)
                    if !self.out.mode.has_color() {
                        let g = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                        c = [g, g, g, c[3]];
                    }
                    if !self.has_alpha() {
                        c[3] = 1.0;
                    }
                    c
                }
                _ => {
                    if self.has_alpha() {
                        [0.0; 4]
                    } else {
                        [0.0, 0.0, 0.0, 1.0]
                    }
                }
            },
        };
        let mut c = c;
        if self.to_lin(r) {
            for v in c.iter_mut().take(3) {
                *v = s2l(*v);
            }
        }
        c
    }

    /// Premultiplied working pixel.
    pub fn pm(&self, r: Ref, x: i64, y: i64) -> [f64; 4] {
        let mut c = self.at(r, x, y);
        let a = if self.has_alpha() { c[3] } else { 1.0 };
        for v in c.iter_mut().take(3) {
            *v = if a == 0.0 { 0.0 } else { *v * a };
        }
        c[3] = a;
        c
    }

    /// Direct 2-D sums of premultiplied pixels.
    pub fn conv2d(&self, r: Ref, kw: usize, kh: usize, ax: usize, ay: usize, k: &[f64]) -> Vec<[f64; 4]> {
        let mut out = vec![[0.0; 4]; self.w * self.h];
        for y in 0..self.h {
            for x in 0..self.w {
                let mut s = [0.0; 4];
                for j in 0..kh {
                    for i in 0..kw {
                        let t = k[j * kw + i];
                        let p = self.pm(r, x as i64 + i as i64 - ax as i64, y as i64 + j as i64 - ay as i64);
                        for c in 0..4 {
                            s[c] += t * p[c];
                        }
                    }
                }
                out[y * self.w + x] = s;
            }
        }
        out
    }

    /// Separable sums: rows (with the column reach of rows outside) then columns.
    pub fn sep(&self, r: Ref, row: &[f64], ax: usize, col: &[f64], ay: usize) -> Vec<[f64; 4]> {
        let (by, rows) = (col.len() - 1 - ay, self.h + col.len() - 1);
        let mut mid = vec![[0.0; 4]; self.w * rows];
        for yy in 0..rows {
            let y = yy as i64 - ay as i64;
            for x in 0..self.w {
                let mut s = [0.0; 4];
                for (i, t) in row.iter().enumerate() {
                    let p = self.pm(r, x as i64 + i as i64 - ax as i64, y);
                    for c in 0..4 {
                        s[c] += t * p[c];
                    }
                }
                mid[yy * self.w + x] = s;
            }
        }
        let _ = by;
        let mut out = vec![[0.0; 4]; self.w * self.h];
        for y in 0..self.h {
            for x in 0..self.w {
                let mut s = [0.0; 4];
                for (j, t) in col.iter().enumerate() {
                    let p = mid[(y + j) * self.w + x];
                    for c in 0..4 {
                        s[c] += t * p[c];
                    }
                }
                out[y * self.w + x] = s;
            }
        }
        out
    }

    /// Smoothing finish: colour over the filtered alpha.
    pub fn finish_smooth(&self, v: &mut [[f64; 4]]) {
        if !self.has_alpha() {
            return;
        }
        for p in v.iter_mut() {
            let a = p[3];
            for c in p.iter_mut().take(3) {
                *c = if a > 1e-7 { *c / a } else { 0.0 };
            }
        }
    }

    /// Non-smoothing finish: neighbours mixed over the centre's colour by their alpha; own alpha kept.
    pub fn finish_keep(&self, r: Ref, v: &mut [[f64; 4]], sum: f64) {
        if !self.has_alpha() {
            return;
        }
        for (i, p) in v.iter_mut().enumerate() {
            let c0 = self.at(r, (i % self.w) as i64, (i / self.w) as i64);
            let a = c0[3];
            let rest = sum - p[3];
            for c in 0..3 {
                p[c] = if a > 0.0 { p[c] + c0[c] * rest } else { 0.0 };
            }
            p[3] = a;
        }
    }

    /// Back from the working space to the image's own space.
    pub fn back(&self, r: Ref, v: &mut [[f64; 4]]) {
        if self.to_lin(r) {
            for p in v.iter_mut() {
                for c in p.iter_mut().take(3) {
                    *c = l2s(*c);
                }
            }
        }
    }
}

/// The largest difference between `got` and `want` (straight, own space) over the output's channels, colour
/// differences weighted by the expected alpha. Integers clamp `want` to 0..1 first.
pub fn max_err(img: &Img, got: &Raster, want: &[[f64; 4]]) -> f64 {
    assert_eq!(got.format(), img.out, "result format");
    let g = rgba(got);
    let int = img.out.depth != Depth::F32;
    let chans: &[usize] = match img.out.mode {
        Mode::Grey => &[0],
        Mode::GreyAlpha => &[0, 3],
        Mode::Rgb => &[0, 1, 2],
        _ => &[0, 1, 2, 3],
    };
    let mut worst = 0.0f64;
    for (p, q) in g.iter().zip(want) {
        let a = if img.has_alpha() { q[3].clamp(0.0, 1.0) } else { 1.0 };
        for &c in chans {
            let w = if int { q[c].clamp(0.0, 1.0) } else { q[c] };
            let mut d = (p[c] - w).abs();
            if !int {
                // floats keep large results, whose rounding is relative
                d /= w.abs().max(1.0);
            }
            if c < 3 && img.has_alpha() {
                // colour of nearly transparent pixels is amplified rounding: weight it by alpha
                d *= a;
            }
            worst = worst.max(d);
        }
    }
    worst
}

/// One code at the output depth (or a small float tolerance).
pub fn code(img: &Img) -> f64 {
    match img.out.depth {
        Depth::U8 => 1.0 / 255.0,
        Depth::U16 => 1.0 / 65535.0,
        Depth::F32 => 5e-6,
    }
}

/// Gaussian taps as the library makes them (radius ⌈3σ⌉, normalized).
pub fn gauss(s: f64) -> (Vec<f64>, usize) {
    let r = ((3.0 * s).ceil() as usize).max(1);
    let w: Vec<f64> = (0..=2 * r).map(|i| (-((i as f64 - r as f64).powi(2)) / (2.0 * s * s)).exp()).collect();
    let sum: f64 = w.iter().sum();
    (w.iter().map(|v| v / sum).collect(), r)
}

/// The taps of `n` extended boxes of total variance `n * v`, combined into one kernel.
pub fn boxes(v: f64, n: usize) -> (Vec<f64>, usize) {
    let var = |r: usize| (r * (r + 1)) as f64 / 3.0;
    let mut r = 0;
    while var(r + 1) <= v {
        r += 1;
    }
    let rf = r as f64;
    let alpha = (2.0 * rf + 1.0) * (rf * (rf + 1.0) - 3.0 * v) / (6.0 * (v - (rf + 1.0) * (rf + 1.0)));
    let wgt = 1.0 / (2.0 * rf + 1.0 + 2.0 * alpha);
    let mut one = vec![alpha * wgt];
    one.extend(std::iter::repeat_n(wgt, 2 * r + 1));
    one.push(alpha * wgt);
    let mut k = vec![1.0];
    for _ in 0..n {
        let mut c = vec![0.0; k.len() + one.len() - 1];
        for (i, a) in k.iter().enumerate() {
            for (j, b) in one.iter().enumerate() {
                c[i + j] += a * b;
            }
        }
        k = c;
    }
    let reach = (k.len() - 1) / 2;
    (k, reach)
}

/// Luminance of straight colour (grey: r).
pub fn luma(p: &[f64; 4], colour: bool) -> f64 {
    if colour {
        0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
    } else {
        p[0]
    }
}
