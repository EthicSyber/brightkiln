//! The blend functions B(Cb, Cs), the Porter–Duff factors and the per-pixel compositing formula.

use super::{BlendMode, PorterDuff};
use crate::imaging::filter::work::ALPHA_EPS;

/// What happens to one pixel.
pub(super) const GENERAL: u8 = 0;
/// The destination's bytes are kept.
pub(super) const KEEP: u8 = 1;
/// The source's converted codes are copied.
pub(super) const COPY: u8 = 2;

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

fn screen(b: f32, s: f32) -> f32 {
    b + s - b * s
}

fn hard_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        b * (2.0 * s)
    } else {
        screen(b, 2.0 * s - 1.0)
    }
}

fn soft_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        b - (1.0 - 2.0 * s) * b * (1.0 - b)
    } else {
        let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
        b + (2.0 * s - 1.0) * (d - b)
    }
}

fn dodge(b: f32, s: f32) -> f32 {
    if b == 0.0 {
        0.0
    } else if s >= 1.0 {
        1.0
    } else {
        (b / (1.0 - s)).min(1.0)
    }
}

fn burn(b: f32, s: f32) -> f32 {
    if b >= 1.0 {
        1.0
    } else if s <= 0.0 {
        0.0
    } else {
        1.0 - ((1.0 - b) / s).min(1.0)
    }
}

fn divide(b: f32, s: f32) -> f32 {
    if s == 0.0 {
        if b > 0.0 {
            1.0
        } else {
            0.0
        }
    } else {
        (b / s).min(1.0)
    }
}

impl BlendMode {
    /// B(Cb, Cs) of one channel for the separable modes (inputs already clamped where the mode clamps).
    pub(super) fn separable(self, b: f32, s: f32) -> f32 {
        use BlendMode::*;
        match self {
            Normal => s,
            Multiply => b * s,
            Screen => screen(b, s),
            Overlay => hard_light(s, b),
            Darken => b.min(s),
            Lighten => b.max(s),
            ColorDodge => dodge(b, s),
            ColorBurn => burn(b, s),
            HardLight => hard_light(b, s),
            SoftLight => soft_light(b, s),
            Difference => (b - s).abs(),
            Exclusion => b + s - 2.0 * b * s,
            Add => b + s,
            Subtract => b - s,
            Divide => divide(b, s),
            // grey working images: hue, saturation and colour keep the backdrop, luminosity takes the source
            Hue | Saturation | Color => b,
            Luminosity => s,
        }
    }
}

fn lum(c: [f32; 3], w: [f32; 3]) -> f32 {
    w[0] * c[0] + w[1] * c[1] + w[2] * c[2]
}

fn clip_color(mut c: [f32; 3], w: [f32; 3]) -> [f32; 3] {
    let l = lum(c, w);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    if n < 0.0 && l > n {
        for v in &mut c {
            *v = l + (*v - l) * l / (l - n);
        }
    }
    if x > 1.0 && x > l {
        for v in &mut c {
            *v = l + (*v - l) * (1.0 - l) / (x - l);
        }
    }
    c
}

fn set_lum(c: [f32; 3], l: f32, w: [f32; 3]) -> [f32; 3] {
    let d = l - lum(c, w);
    clip_color([c[0] + d, c[1] + d, c[2] + d], w)
}

fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    if x > n {
        c.map(|v| (v - n) * s / (x - n))
    } else {
        [0.0; 3]
    }
}

/// B(Cb, Cs) for the non-separable modes on RGB (inputs clamped).
pub(super) fn non_separable(mode: BlendMode, b: [f32; 3], s: [f32; 3], w: [f32; 3]) -> [f32; 3] {
    match mode {
        BlendMode::Hue => set_lum(set_sat(s, sat(b)), lum(b, w), w),
        BlendMode::Saturation => set_lum(set_sat(b, sat(s)), lum(b, w), w),
        BlendMode::Color => set_lum(s, lum(b, w), w),
        _ => set_lum(b, lum(s, w), w),
    }
}

impl PorterDuff {
    /// The factors Fa (of the source) and Fb (of the destination) for alphas `a_s`, `a_b`.
    pub(super) fn factors(self, a_s: f32, a_b: f32) -> (f32, f32) {
        use PorterDuff::*;
        match self {
            Clear => (0.0, 0.0),
            Source => (1.0, 0.0),
            Destination => (0.0, 1.0),
            Over => (1.0, 1.0 - a_s),
            DestinationOver => (1.0 - a_b, 1.0),
            In => (a_b, 0.0),
            DestinationIn => (0.0, a_s),
            Out => (1.0 - a_b, 0.0),
            DestinationOut => (0.0, 1.0 - a_s),
            Atop => (a_b, 1.0 - a_s),
            DestinationAtop => (1.0 - a_b, a_s),
            Xor => (1.0 - a_b, 1.0 - a_s),
            Lighter => (1.0, 1.0),
        }
    }

    /// Whether a fully transparent source leaves the destination as it is.
    fn keeps_without_source(self) -> bool {
        use PorterDuff::*;
        matches!(self, Over | Atop | DestinationOver | Xor | Lighter | Destination)
    }
}

/// The settings one pixel needs.
pub(super) struct Px {
    pub(super) op: PorterDuff,
    pub(super) mode: BlendMode,
    pub(super) opacity: f32,
    pub(super) weights: [f32; 3],
    /// Colour channels (1 or 3).
    pub(super) colour: usize,
    /// Whether the destination has alpha.
    pub(super) dst_alpha: bool,
}

impl Px {
    /// What happens to a pixel with source alpha `sa` (stored), destination alpha `ab` and mask `m`.
    pub(super) fn class(&self, sa: f32, ab: f32, m: f32) -> u8 {
        let a_s = clamp01(sa) * self.opacity;
        if m <= 0.0 || (a_s <= 0.0 && self.op.keeps_without_source()) {
            return KEEP;
        }
        if self.op == PorterDuff::DestinationOver && ab >= 1.0 {
            return KEEP;
        }
        if m >= 1.0
            && a_s >= 1.0
            && self.mode == BlendMode::Normal
            && matches!(self.op, PorterDuff::Over | PorterDuff::Source)
        {
            return COPY;
        }
        GENERAL
    }

    /// Composites the pixels of a tile whose class is general (every pixel with `all`): `b` the destination's
    /// straight working floats (colour, then alpha when it has one), `s` the source's (colour, then alpha), `m` the
    /// coverage. Writes the results' straight floats into `b`. The blend mode is chosen once here, so each mode's
    /// loop is compiled on its own.
    pub(super) fn run_all(&self, b: &mut [f32], s: &[f32], m: &[f32], cls: &[u8], all: bool) {
        use BlendMode::*;
        let w = self.weights;
        macro_rules! sep {
            ($f:expr) => {
                self.each(b, s, m, cls, all, |cb: &[f32], cs: &[f32], out: &mut [f32; 3]| {
                    for c in 0..cb.len() {
                        out[c] = $f(cb[c], cs[c]);
                    }
                })
            };
        }
        macro_rules! clamped {
            ($f:expr) => {
                sep!(|x: f32, y: f32| $f(clamp01(x), clamp01(y)))
            };
        }
        let ns = |cb: &[f32], cs: &[f32], out: &mut [f32; 3]| {
            let k = |c: &[f32]| [clamp01(c[0]), clamp01(c[1]), clamp01(c[2])];
            *out = non_separable(self.mode, k(cb), k(cs), w);
        };
        match self.mode {
            Normal => sep!(|_, y| y),
            Multiply => sep!(|x: f32, y: f32| x * y),
            Screen => sep!(screen),
            Overlay => clamped!(|x, y| hard_light(y, x)),
            Darken => sep!(|x: f32, y: f32| x.min(y)),
            Lighten => sep!(|x: f32, y: f32| x.max(y)),
            ColorDodge => clamped!(dodge),
            ColorBurn => clamped!(burn),
            HardLight => clamped!(hard_light),
            SoftLight => clamped!(soft_light),
            Difference => sep!(|x: f32, y: f32| (x - y).abs()),
            Exclusion => sep!(|x: f32, y: f32| x + y - 2.0 * x * y),
            Add => sep!(|x: f32, y: f32| x + y),
            Subtract => sep!(|x: f32, y: f32| x - y),
            Divide => clamped!(divide),
            Hue | Saturation | Color | Luminosity if self.colour == 3 => self.each(b, s, m, cls, all, ns),
            _ => clamped!(|x, y| self.mode.separable(x, y)),
        }
    }

    #[inline(always)]
    fn each(
        &self,
        b: &mut [f32],
        s: &[f32],
        m: &[f32],
        cls: &[u8],
        all: bool,
        f: impl Fn(&[f32], &[f32], &mut [f32; 3]),
    ) {
        let nb = self.colour + self.dst_alpha as usize;
        let ns = self.colour + 1;
        for (i, (&k, &mi)) in cls.iter().zip(m).enumerate() {
            if k == GENERAL || all {
                self.pixel(&mut b[i * nb..(i + 1) * nb], &s[i * ns..(i + 1) * ns], mi, &f);
            }
        }
    }

    #[inline(always)]
    fn pixel(&self, b: &mut [f32], s: &[f32], m: f32, f: &impl Fn(&[f32], &[f32], &mut [f32; 3])) {
        let nc = self.colour;
        let a_s = clamp01(s[nc]) * self.opacity;
        let a_b = if self.dst_alpha { clamp01(b[nc]) } else { 1.0 };
        let m = if m.is_nan() { 0.0 } else { clamp01(m) };
        let mut bl = [0.0f32; 3];
        f(&b[..nc], &s[..nc], &mut bl);
        let (fa, fb) = self.op.factors(a_s, a_b);
        let mut ao = fa * a_s + fb * a_b;
        if self.op == PorterDuff::Lighter {
            ao = ao.min(1.0);
        }
        let ao = m * ao + (1.0 - m) * a_b;
        for c in 0..nc {
            let cs = a_s * ((1.0 - a_b) * s[c] + a_b * bl[c]);
            let cb = a_b * b[c];
            let co = m * (fa * cs + fb * cb) + (1.0 - m) * cb;
            b[c] = if !self.dst_alpha {
                co
            } else if ao > ALPHA_EPS {
                co / ao
            } else {
                0.0
            };
        }
        if self.dst_alpha {
            b[nc] = ao;
        }
    }

    /// Composites one pixel (see [`Px::run_all`]).
    #[cfg(test)]
    pub(super) fn run(&self, b: &mut [f32], s: &[f32], m: f32) {
        self.run_all(b, s, &[m], &[GENERAL], false);
    }
}
