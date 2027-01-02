//! Radau's method of order 5 (Hairer and Wanner, "Solving Ordinary Differential Equations II"): the values at three places of a step from equations that are solved together.

use super::super::linalg::{self, Lu};
use super::super::{Array, Complex, NumError};
use super::{room, size, Change, Curve, Going};

const ROOT_6: f64 = 2.449_489_742_783_178;
/// The three places.
const PLACES: [f64; 3] = [(4.0 - ROOT_6) / 10.0, (4.0 + ROOT_6) / 10.0, 1.0];
const ERROR: [f64; 3] = [(-13.0 - 7.0 * ROOT_6) / 3.0, (-13.0 + 7.0 * ROOT_6) / 3.0, -1.0 / 3.0];
/// The three sets of equations come apart into one with this number, and one with a complex one.
const REAL: f64 = 3.637_834_252_744_496;
const COMPLEX: Complex<f64> = Complex { re: 2.681_082_873_627_752, im: -3.050_430_199_247_410_5 };
/// From the values that come apart to those at the places, and back.
const OUT: [[f64; 3]; 3] = [
    [0.094_438_762_488_975_24, -0.141_255_295_020_954_2, 0.030_029_194_105_147_42],
    [0.250_213_122_965_333_3, 0.204_129_352_293_799_94, -0.382_942_112_757_261_9],
    [1.0, 1.0, 0.0],
];
const IN: [[f64; 3]; 3] = [
    [4.178_718_591_551_904, 0.327_682_820_761_062_37, 0.523_376_445_499_449_5],
    [-4.178_718_591_551_904, -0.327_682_820_761_062_37, 0.476_623_554_500_550_44],
    [0.502_872_634_945_786_8, -2.571_926_949_855_605, 0.596_039_204_828_224_9],
];
/// The parts of the curve through the places, a row for each place.
const CURVE: [[f64; 3]; 3] = [
    [13.0 / 3.0 + 7.0 * ROOT_6 / 3.0, -23.0 / 3.0 - 22.0 * ROOT_6 / 3.0, 10.0 / 3.0 + 5.0 * ROOT_6],
    [13.0 / 3.0 - 7.0 * ROOT_6 / 3.0, -23.0 / 3.0 + 22.0 * ROOT_6 / 3.0, 10.0 / 3.0 - 5.0 * ROOT_6],
    [1.0 / 3.0, -8.0 / 3.0, 10.0 / 3.0],
];
/// The most rounds for the equations of a step.
const ROUNDS: i32 = 6;

pub(super) struct Stiff {
    n: usize,
    /// How the changes change with the values, and whether that is from the present place.
    slopes: Option<Vec<f64>>,
    fresh: bool,
    /// The triangles for a step of some length.
    triangles: Option<(f64, Lu<f64>, Lu<Complex<f64>>)>,
    /// The length and the error of the step before.
    before: Option<(f64, f64)>,
    last: Option<Curve>,
}

fn mix(by: &[[f64; 3]; 3], v: &[f64], n: usize) -> Vec<f64> {
    (0..3 * n).map(|i| (0..3).map(|k| by[i / n][k] * v[k * n + i % n]).sum()).collect()
}

fn list(x: Vec<f64>) -> Array<f64> {
    Array::from(x)
}

impl Stiff {
    pub fn new(n: usize) -> Result<Stiff, NumError> {
        // (the slopes and the triangles)
        drop(room::<f64>(n.saturating_mul(n).saturating_mul(8))?);
        Ok(Stiff { n, slopes: None, fresh: false, triangles: None, before: None, last: None })
    }

    fn sizes<C: Change>(go: &Going<C>) -> Vec<f64> {
        let near = go.least / go.within;
        go.change.iter().map(|c| near.max((c * go.next).abs())).collect()
    }

    /// The values at the three places less those at the start, and how many rounds that took and how quickly they settled; `None` if they did not.
    fn places<C: Change>(
        &self,
        go: &mut Going<C>,
        h: f64,
        first: Vec<f64>,
        exact: f64,
    ) -> Result<Option<(Vec<f64>, i32, f64)>, NumError> {
        let n = self.n;
        let Some((_, real, complex)) = &self.triangles else { return Ok(None) };
        let mut apart = mix(&IN, &first, n);
        let mut z = first;
        let mut f = vec![0.0; 3 * n];
        let mut before: Option<f64> = None;
        let mut rate = 0.0;
        for round in 0..ROUNDS {
            for (k, f) in f.chunks_exact_mut(n).enumerate() {
                let p: Vec<f64> = (0..n).map(|j| go.y[j] + z[k * n + j]).collect();
                go.f.at(go.t + PLACES[k] * h, &p, f);
            }
            if f.iter().any(|f| !f.is_finite()) {
                return Ok(None);
            }
            let g = mix(&IN, &f, n);
            let (a, b) = (REAL / h, Complex { re: COMPLEX.re / h, im: COMPLEX.im / h });
            let one: Vec<f64> = (0..n).map(|j| g[j] - a * apart[j]).collect();
            let two: Vec<Complex<f64>> = (0..n)
                .map(|j| {
                    let (x, y) = (apart[n + j], apart[2 * n + j]);
                    Complex { re: g[n + j] - (b.re * x - b.im * y), im: g[2 * n + j] - (b.re * y + b.im * x) }
                })
                .collect();
            let (one, two) = (real.solve(&list(one))?.to_vec(), complex.solve(&Array::from(two))?.to_vec());
            let more: Vec<f64> =
                one.into_iter().chain(two.iter().map(|c| c.re)).chain(two.iter().map(|c| c.im)).collect();
            apart.iter_mut().zip(&more).for_each(|(w, d)| *w += d);
            z = mix(&OUT, &apart, n);
            // (a value that begins at 0 has its size only from where it goes)
            let scale: Vec<f64> = (0..n).map(|j| go.scale(j, go.y[j] + z[2 * n + j])).collect();
            let now = size((0..3 * n).map(|i| more[i] / scale[i % n]), 3 * n);
            if !now.is_finite() {
                return Ok(None);
            }
            if let Some(before) = before {
                rate = now / before;
                let rest = (round..ROUNDS).fold(1.0, |p, _| p * rate);
                if rate >= 1.0 || rest / (1.0 - rate) * now > exact {
                    return Ok(None);
                }
            }
            if now == 0.0 || (before.is_some() && rate / (1.0 - rate) * now < exact) {
                return Ok(Some((z, round + 1, rate)));
            }
            before = Some(now);
        }
        Ok(None)
    }

    pub fn step<C: Change>(&mut self, go: &mut Going<C>) -> Result<Curve, NumError> {
        let n = self.n;
        let exact = (10.0 * f64::EPSILON / go.within).max(go.within.sqrt().min(0.03));
        let mut again = false;
        loop {
            let left = go.to - go.t;
            let mut h = go.next.min(go.longest);
            if h < go.shortest() && h < left.abs() {
                return Err(go.too_short());
            }
            let ends = h >= left.abs() * (1.0 - 1e-12);
            h = if ends { left } else { h * go.way() };
            let less = |go: &mut Going<C>, by: f64| go.next = h.abs() * by;
            if self.slopes.is_none() {
                let sizes = Stiff::sizes(go);
                let s = go.f.slopes(go.t, &go.y, &go.change, (go.least, &sizes))?;
                if s.iter().any(|s| !s.is_finite()) {
                    return Err(super::gave_up(format!("the slopes of the changes are not finite at {}", go.t)));
                }
                (self.slopes, self.fresh, self.triangles) = (Some(s), true, None);
            }
            if self.triangles.as_ref().is_none_or(|t| t.0 != h) {
                let Some(s) = &self.slopes else { continue };
                let on = |i: usize, j: usize| f64::from(u8::from(i == j));
                let real = Array::from_fn(&[n, n], |at| REAL / h * on(at[0], at[1]) - s[at[0] * n + at[1]])?;
                let complex = Array::from_fn(&[n, n], |at| Complex {
                    re: COMPLEX.re / h * on(at[0], at[1]) - s[at[0] * n + at[1]],
                    im: COMPLEX.im / h * on(at[0], at[1]),
                })?;
                let (real, complex) = (linalg::lu(&real)?, linalg::lu(&complex)?);
                if real.is_singular() || complex.is_singular() {
                    less(go, 0.5);
                    continue;
                }
                self.triangles = Some((h, real, complex));
            }
            // (the curve of the step before, drawn on, is a good guess)
            let first: Vec<f64> = match &self.last {
                Some(c) => PLACES
                    .iter()
                    .flat_map(|p| c.at(go.t + p * h).into_iter().zip(&go.y).map(|(a, b)| a - b).collect::<Vec<_>>())
                    .collect(),
                None => vec![0.0; 3 * n],
            };
            let first = if first.iter().all(|x| x.is_finite()) { first } else { vec![0.0; 3 * n] };
            let Some((z, rounds, rate)) = self.places(go, h, first, exact)? else {
                if self.fresh {
                    less(go, 0.5);
                } else {
                    self.slopes = None;
                    less(go, 1.0);
                }
                continue;
            };
            let next: Vec<f64> = (0..n).map(|j| go.y[j] + z[2 * n + j]).collect();
            let of: Vec<f64> = (0..n).map(|j| (0..3).map(|k| z[k * n + j] * ERROR[k]).sum::<f64>() / h).collect();
            let Some((_, real, _)) = &self.triangles else { continue };
            let solved = |f: &[f64]| -> Result<Vec<f64>, NumError> {
                Ok(real.solve(&list(f.iter().zip(&of).map(|(a, b)| a + b).collect()))?.to_vec())
            };
            let mut off = solved(&go.change)?;
            let scaled = |off: &[f64], go: &Going<C>| size((0..n).map(|j| off[j] / go.scale(j, next[j])), n);
            let mut error = scaled(&off, go);
            if (again || self.last.is_none()) && error > 1.0 {
                // (what settles at once is not an error)
                let p: Vec<f64> = go.y.iter().zip(&off).map(|(y, e)| y + e).collect();
                let mut f = vec![0.0; n];
                go.f.at(go.t, &p, &mut f);
                off = solved(&f)?;
                error = scaled(&off, go);
            }
            let safe = 0.9 * f64::from(2 * ROUNDS + 1) / f64::from(2 * ROUNDS + rounds);
            let root = |x: f64| x.sqrt().sqrt();
            let more = if error > 0.0 {
                let trend = match self.before {
                    Some((long, was)) => (h.abs() / long * root(was / error)).min(1.0),
                    None => 1.0,
                };
                safe * trend / root(error)
            } else {
                10.0
            };
            if error.is_nan() || error > 1.0 {
                less(go, if more.is_finite() { more.clamp(0.1, 0.9) } else { 0.2 });
                again = true;
                continue;
            }
            let t = if ends { go.to } else { go.t + h };
            let mut change = vec![0.0; n];
            go.f.at(t, &next, &mut change);
            if change.iter().any(|c| !c.is_finite()) {
                less(go, 0.5);
                continue;
            }
            let mut parts = go.y.clone();
            for c in 0..3 {
                parts.extend(
                    (0..n).map(|j| CURVE.iter().enumerate().map(|(k, row)| z[k * n + j] * row[c]).sum::<f64>()),
                );
            }
            let curve = Curve { from: go.t, long: h, parts, n, turns: false };
            let old = rounds > 2 && rate > 1e-3;
            let more = more.clamp(0.2, 10.0);
            // (with a step of the same length, the triangles can stay)
            go.next = h.abs()
                * if !old && (1.0..1.2).contains(&more) {
                    1.0
                } else if again {
                    more.min(1.0)
                } else {
                    more
                };
            if old {
                self.slopes = None;
            }
            self.fresh = false;
            self.before = Some((h.abs(), error.max(1e-4)));
            (go.t, go.y, go.change) = (t, next, change);
            self.last = Some(curve.clone());
            return Ok(curve);
        }
    }
}
