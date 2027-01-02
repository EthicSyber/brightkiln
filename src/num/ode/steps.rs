//! Dormand and Prince's method of order 8, with values of order 7 between the steps.

use super::super::math;
use super::super::NumError;
use super::numbers::{CURVE, ERROR_3, ERROR_5, PARTS, PLACES};
use super::{size, Change, Curve, Going};

/// How much of a wrong slope in the middle of the curve goes into its values.
const BETWEEN: f64 = 0.05;

pub(super) struct Steps {
    /// The slopes of a step, a row for each.
    k: Vec<f64>,
    /// How many steps of late looked stiff, and how many since did not.
    stiff: (u32, u32),
}

impl Steps {
    pub fn new(n: usize) -> Steps {
        Steps { k: vec![0.0; 16 * n], stiff: (0, 0) }
    }

    pub fn is_stiff(&self) -> bool {
        self.stiff.0 >= 15
    }

    fn sum(&self, parts: &[(usize, f64)], j: usize, n: usize) -> f64 {
        parts.iter().map(|(i, a)| a * self.k[i * n + j]).sum()
    }

    /// The slope at the place `s` of the step; gives the values there.
    fn slope<C: Change>(&mut self, go: &mut Going<C>, s: usize, h: f64) -> Vec<f64> {
        let n = go.y.len();
        let p: Vec<f64> = (0..n).map(|j| go.y[j] + h * self.sum(PARTS[s], j, n)).collect();
        go.f.at(go.t + PLACES[s] * h, &p, &mut self.k[s * n..(s + 1) * n]);
        p
    }

    pub fn step<C: Change>(&mut self, go: &mut Going<C>) -> Result<Curve, NumError> {
        let n = go.y.len();
        self.k[..n].copy_from_slice(&go.change);
        let mut again = false;
        loop {
            let left = go.to - go.t;
            let mut h = go.next.min(go.longest);
            if h < go.shortest() && h < left.abs() {
                return Err(go.too_short());
            }
            let ends = h >= left.abs() * (1.0 - 1e-12);
            h = if ends { left } else { h * go.way() };
            let mut before = Vec::new();
            for s in 1..12 {
                before = self.slope(go, s, h);
            }
            let next = self.slope(go, 12, h);
            let t = if ends { go.to } else { go.t + h };
            let fine = self.k[..13 * n].iter().chain(&next).all(|x| x.is_finite());
            let error = if fine {
                let of = |e: &[(usize, f64)]| size((0..n).map(|j| self.sum(e, j, n) / go.scale(j, next[j])), n);
                let (five, three) = (of(ERROR_5), of(ERROR_3));
                let all = (five * five + 0.01 * three * three).sqrt();
                if all == 0.0 {
                    0.0
                } else {
                    h.abs() * five * (five / all)
                }
            } else {
                f64::NAN
            };
            if error.is_nan() || error > 1.0 {
                // (a place without a value is a step too far)
                let less = if error.is_finite() { (0.9 * math::pow(error, -0.125)).max(0.2) } else { 0.2 };
                go.next = h.abs() * less;
                again = true;
                continue;
            }
            // is the step as long as it is allowed to be, not as long as it could be exact?
            let apart = |a: &dyn Fn(usize) -> f64| (0..n).map(|j| a(j) * a(j)).sum::<f64>();
            let bend = apart(&|j| self.k[12 * n + j] - self.k[11 * n + j]);
            let off = apart(&|j| next[j] - before[j]);
            if off > 0.0 && h.abs() * (bend / off).sqrt() > 6.1 {
                self.stiff = (self.stiff.0 + 1, 0);
            } else {
                self.stiff.1 += 1;
                if self.stiff.1 == 6 {
                    self.stiff.0 = 0;
                }
            }
            for s in 13..16 {
                self.slope(go, s, h);
            }
            let mut parts = go.y.clone();
            let change = &self.k[12 * n..13 * n];
            let by: Vec<f64> = next.iter().zip(&go.y).map(|(a, b)| a - b).collect();
            parts.extend(&by);
            parts.extend((0..n).map(|j| h * self.k[j] - by[j]));
            parts.extend((0..n).map(|j| 2.0 * by[j] - h * (change[j] + self.k[j])));
            for c in CURVE {
                parts.extend((0..n).map(|j| h * self.sum(c, j, n)));
            }
            let mut curve = Curve { from: go.t, long: h, parts, n, turns: true };
            if !curve.parts.iter().all(|x| x.is_finite()) {
                // (the places between ask the function elsewhere: a straight way, with the slopes at the ends, if it has no values there)
                curve.parts.iter_mut().skip(4 * n).for_each(|x| *x = 0.0);
            } else {
                // With a long step the curve can be much less exact than the end. In its middle, it changes as the function says, or not.
                let middle = go.t + 0.5 * h;
                let mut f = vec![0.0; n];
                go.f.at(middle, &curve.at(middle), &mut f);
                let off = curve.slope(middle);
                let off = h.abs() * BETWEEN * size((0..n).map(|j| (off[j] - f[j]) / go.scale(j, next[j])), n);
                if off > 1.0 {
                    go.next = h.abs() * (0.9 * math::pow(off, -0.125)).max(0.2);
                    again = true;
                    continue;
                }
            }
            let more = if error == 0.0 { 10.0 } else { (0.9 * math::pow(error, -0.125)).clamp(0.2, 10.0) };
            go.next = h.abs() * if again { more.min(1.0) } else { more };
            go.change.copy_from_slice(change);
            (go.t, go.y) = (t, next);
            return Ok(curve);
        }
    }
}
