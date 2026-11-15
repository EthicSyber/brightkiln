//! The sampling kernels and the weight tables they give along one axis.

use super::Sampler;
use crate::imaging::math::cos_turns;
use crate::imaging::ImagingError;

/// The most taps one output pixel may take along one axis.
const MAX_TAPS: usize = 1 << 20;
/// The most weights one axis's table may hold.
const MAX_TABLE: usize = 1 << 28;

impl Sampler {
    /// How far the kernel reaches on each side, in source pixels, when it is not widened (0.5 for nearest and box,
    /// which cover one pixel).
    pub fn radius(self) -> f64 {
        match self {
            Sampler::Nearest | Sampler::Box => 0.5,
            Sampler::Bilinear => 1.0,
            Sampler::CatmullRom | Sampler::Mitchell => 2.0,
            Sampler::Lanczos3 => 3.0,
        }
    }

    /// The kernel's value at `x` (for the kernels evaluated pointwise).
    pub(crate) fn eval(self, x: f64) -> f64 {
        let a = x.abs();
        match self {
            Sampler::Nearest | Sampler::Box => {
                if a < 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
            Sampler::Bilinear => (1.0 - a).max(0.0),
            Sampler::CatmullRom => cubic(0.0, 0.5, a),
            Sampler::Mitchell => cubic(1.0 / 3.0, 1.0 / 3.0, a),
            Sampler::Lanczos3 => {
                if a == 0.0 {
                    1.0
                } else if a >= 3.0 {
                    0.0
                } else {
                    let pi = std::f64::consts::PI;
                    // sin(pi a) sin(pi a / 3) / (pi^2 a^2 / 3), with sin(pi t) = cos(2 pi (t/2 - 1/4))
                    3.0 * cos_turns(a / 2.0 - 0.25) * cos_turns(a / 6.0 - 0.25) / (pi * pi * a * a)
                }
            }
        }
    }
}

/// The Mitchell–Netravali cubic with parameters `b`, `c` at `a = |x|`.
fn cubic(b: f64, c: f64, a: f64) -> f64 {
    let (a2, a3) = (a * a, a * a * a);
    if a < 1.0 {
        ((12.0 - 9.0 * b - 6.0 * c) * a3 + (-18.0 + 12.0 * b + 6.0 * c) * a2 + (6.0 - 2.0 * b)) / 6.0
    } else if a < 2.0 {
        ((-b - 6.0 * c) * a3 + (6.0 * b + 30.0 * c) * a2 + (-12.0 * b - 48.0 * c) * a + (8.0 * b + 24.0 * c)) / 6.0
    } else {
        0.0
    }
}

/// Table steps per source pixel for the kernels read from [`Table`].
const STEPS: f64 = 4096.0;

/// Kernel values for the 2D sampler: the cubics and Lanczos 3 from a fixed table of [`STEPS`] entries per pixel
/// (the nearest entry), bilinear and box computed exactly.
pub(crate) struct Table {
    s: Sampler,
    v: Vec<f32>,
}

impl Table {
    pub(crate) fn new(s: Sampler) -> Table {
        let v = match s {
            Sampler::CatmullRom | Sampler::Mitchell | Sampler::Lanczos3 => {
                (0..=(s.radius() * STEPS) as usize).map(|i| s.eval(i as f64 / STEPS) as f32).collect()
            }
            _ => Vec::new(),
        };
        Table { s, v }
    }

    /// The kernel's value at `x`.
    #[inline]
    pub(crate) fn get(&self, x: f64) -> f32 {
        let a = x.abs();
        match self.s {
            Sampler::Bilinear => (1.0 - a).max(0.0) as f32,
            Sampler::Nearest | Sampler::Box => {
                if a < 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
            _ => {
                let i = a * STEPS + 0.5;
                if i < self.v.len() as f64 {
                    self.v[i as usize]
                } else {
                    0.0
                }
            }
        }
    }
}

/// The weights of every output pixel along one axis: output `i` is the sum over `j` of `w[off[i] + j]` times
/// source pixel `start[i] + j` (which may lie outside the source; the edge decides what it reads).
pub(crate) struct Taps {
    pub(crate) start: Vec<i64>,
    pub(crate) off: Vec<usize>,
    pub(crate) w: Vec<f32>,
}

impl Taps {
    /// Output `i`'s first source pixel and weights.
    pub(crate) fn get(&self, i: usize) -> (i64, &[f32]) {
        let end = self.off.get(i + 1).copied().unwrap_or(self.w.len());
        (self.start[i], &self.w[self.off[i]..end])
    }

    /// The source pixels output pixels `a..b` read: the first and one past the last.
    pub(crate) fn span(&self, a: usize, b: usize) -> (i64, i64) {
        let lo = (a..b).map(|i| self.start[i]).min().unwrap_or(0);
        let hi = (a..b).map(|i| self.get(i)).map(|(s, w)| s + w.len() as i64).max().unwrap_or(lo);
        (lo, hi)
    }

    /// The source pixels the whole axis reads.
    pub(crate) fn full_span(&self) -> (i64, i64) {
        self.span(0, self.start.len())
    }

    /// Whether every output pixel is one source pixel with weight 1.
    #[cfg(test)]
    pub(crate) fn is_pick(&self) -> bool {
        (0..self.start.len()).all(|i| self.get(i).1 == [1.0])
    }
}

/// The source position (in pixel-area coordinates: pixel `k` covers `k..k + 1`) of the centre of output pixel `i`
/// of `n`, when the outputs cover `x0..x0 + span` of the source.
pub(crate) fn centre(i: usize, n: u32, x0: f64, span: f64) -> f64 {
    x0 + (i as f64 + 0.5) * span / n as f64
}

/// The source pixel nearest output pixel `i`'s centre (the one whose area holds it).
pub(crate) fn nearest_index(i: usize, n: u32, x0: f64, span: f64) -> i64 {
    centre(i, n, x0, span).floor() as i64
}

/// The weight table of `n` outputs covering `x0..x0 + span` of the source with sampler `s` (not
/// [`Sampler::Nearest`], which picks). Shrinking widens the kernel by the scale factor.
pub(crate) fn taps(s: Sampler, n: u32, x0: f64, span: f64) -> Result<Taps, ImagingError> {
    let scale = n as f64 / span;
    let f = scale.min(1.0);
    let mut t = Taps { start: Vec::with_capacity(n as usize), off: Vec::with_capacity(n as usize), w: Vec::new() };
    let mut ws: Vec<f64> = Vec::new();
    for i in 0..n as usize {
        ws.clear();
        let first;
        if s == Sampler::Box {
            // exact area overlap of the output pixel's footprint with each source pixel
            let a = x0 + i as f64 * span / n as f64;
            let b = x0 + (i + 1) as f64 * span / n as f64;
            first = a.floor() as i64;
            let last = (b.ceil() as i64 - 1).max(first);
            check_taps((last - first + 1) as usize)?;
            for k in first..=last {
                let (k0, k1) = (k as f64, (k + 1) as f64);
                ws.push((b.min(k1) - a.max(k0)).max(0.0));
            }
        } else {
            let c = centre(i, n, x0, span) - 0.5;
            let r = s.radius() / f;
            let lo = (c - r).ceil() as i64;
            let hi = (c + r).floor() as i64;
            check_taps((hi - lo + 1).max(0) as usize)?;
            first = lo;
            for k in lo..=hi {
                ws.push(s.eval((k as f64 - c) * f));
            }
        }
        // trim zero weights at both ends
        let lead = ws.iter().take_while(|&&w| w == 0.0).count();
        let tail = ws.iter().rev().take_while(|&&w| w == 0.0).count();
        let keep = if lead == ws.len() { 0..0 } else { lead..ws.len() - tail };
        let sum: f64 = ws[keep.clone()].iter().sum();
        t.off.push(t.w.len());
        if keep.is_empty() || sum == 0.0 {
            // cannot happen for these kernels; read the nearest pixel then
            t.start.push(nearest_index(i, n, x0, span));
            t.w.push(1.0);
        } else {
            t.start.push(first + keep.start as i64);
            t.w.extend(ws[keep].iter().map(|w| (w / sum) as f32));
        }
        if t.w.len() > MAX_TABLE {
            return Err(ImagingError::limit("the resampling weights would be too large"));
        }
    }
    Ok(t)
}

fn check_taps(n: usize) -> Result<(), ImagingError> {
    if n > MAX_TAPS {
        return Err(ImagingError::limit("a resampled pixel would read too many source pixels"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernels_are_one_at_zero_and_vanish_at_their_radius() {
        for s in [Sampler::Bilinear, Sampler::CatmullRom, Sampler::Lanczos3] {
            assert_eq!(s.eval(0.0), 1.0, "{s:?}");
            for k in 1..=3 {
                assert_eq!(s.eval(k as f64), 0.0, "{s:?} at {k}");
            }
            assert_eq!(s.eval(s.radius()), 0.0);
        }
        assert!((Sampler::Mitchell.eval(0.0) - 8.0 / 9.0).abs() < 1e-15);
        assert!((Sampler::Mitchell.eval(1.0) - 1.0 / 18.0).abs() < 1e-15);
        assert_eq!(Sampler::Mitchell.eval(2.0), 0.0);
        // Lanczos 3 against the platform's sine
        for i in 1..300 {
            let x = i as f64 / 100.0;
            let pi = std::f64::consts::PI;
            let want = (pi * x).sin() * (pi * x / 3.0).sin() / (pi * pi * x * x / 3.0);
            assert!((Sampler::Lanczos3.eval(x) - want).abs() < 1e-14, "{x}");
        }
    }

    #[test]
    fn tables_follow_the_kernels() {
        for s in [Sampler::Bilinear, Sampler::CatmullRom, Sampler::Mitchell, Sampler::Lanczos3, Sampler::Box] {
            let t = Table::new(s);
            for i in -4000..4000 {
                let x = i as f64 / 997.0;
                let err = (t.get(x) as f64 - s.eval(x)).abs();
                // a jump at the box's edge; elsewhere within half a step's slope
                assert!(err < 4e-4 || (s == Sampler::Box && (x.abs() - 0.5).abs() < 1e-3), "{s:?} {x} {err}");
            }
            assert_eq!(t.get(0.0), 1.0f32.min(s.eval(0.0) as f32));
            assert_eq!(t.get(s.radius() + 0.1), 0.0);
        }
    }

    #[test]
    fn scale_one_tables_pick_for_interpolating_kernels() {
        for s in [Sampler::Bilinear, Sampler::CatmullRom, Sampler::Lanczos3, Sampler::Box] {
            assert!(taps(s, 10, 3.0, 10.0).unwrap().is_pick(), "{s:?}");
        }
        assert!(!taps(Sampler::Mitchell, 10, 0.0, 10.0).unwrap().is_pick());
    }

    #[test]
    fn box_by_two_is_halves_and_weights_sum_to_one() {
        let t = taps(Sampler::Box, 4, 0.0, 8.0).unwrap();
        for i in 0..4 {
            assert_eq!(t.get(i), (2 * i as i64, &[0.5f32, 0.5][..]));
        }
        for s in [Sampler::Bilinear, Sampler::CatmullRom, Sampler::Mitchell, Sampler::Lanczos3, Sampler::Box] {
            for (n, span) in [(7, 26.0), (26, 7.0), (5, 5.5)] {
                let t = taps(s, n, -0.25, span).unwrap();
                for i in 0..n as usize {
                    let sum: f64 = t.get(i).1.iter().map(|&w| w as f64).sum();
                    assert!((sum - 1.0).abs() < 1e-6, "{s:?} {n} {span} {i}");
                }
            }
        }
        // shrinking by 4 widens Lanczos 3 to 12 pixels each side
        let t = taps(Sampler::Lanczos3, 4, 0.0, 16.0).unwrap();
        assert!(t.get(1).1.len() >= 22);
    }
}
