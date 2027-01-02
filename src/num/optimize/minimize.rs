//! Where functions are least.

use super::super::autodiff::{Tape, Var};
use super::super::math::hypot;
use super::super::NumError;
use super::{gave_up, nan_at};
use std::cell::Cell;

/// The golden ratio less 1, squared.
const GOLDEN: f64 = 0.381_966_011_250_105_1;

/// The least value of a function of one number.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct LeastAt {
    /// The place, to about seven digits: a function is flat where it is least, so nearer places have the same value.
    pub x: f64,
    /// The function there.
    pub value: f64,
    /// How often the function was asked.
    pub calls: usize,
}

/// Finds the least value of `f` between two places. If there are several hollows, it finds the bottom of one of them. For the greatest value, give the function a minus sign.
///
/// (Brent's method: the bottom of a parabola through three points where that is safe, else a part of the interval by the golden ratio.)
///
/// ```
/// use brightkiln::num::{math, optimize::minimize_between};
/// let m = minimize_between(math::cos, 0.0, 6.0)?;
/// assert!((m.x - std::f64::consts::PI).abs() < 1e-6 && (m.value + 1.0).abs() < 1e-12);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn minimize_between(f: impl FnMut(f64) -> f64, low: f64, high: f64) -> Result<LeastAt, NumError> {
    if !(low.is_finite() && high.is_finite() && low <= high && (high - low).is_finite()) {
        return Err(NumError::invalid(format!("a search from {low} to {high}")));
    }
    let mut f = f;
    let mut calls = 0;
    let first = low + GOLDEN * (high - low);
    let y = ask(&mut f, first, &mut calls)?;
    let mut best = brent(&mut f, (low, high), (first, y), calls)?;
    // (it comes near to the ends, but not to them)
    for x in [low, high] {
        let value = f(x);
        best.calls += 1;
        if value < best.value {
            (best.x, best.value) = (x, value);
        }
    }
    Ok(best)
}

fn ask(f: &mut impl FnMut(f64) -> f64, x: f64, calls: &mut usize) -> Result<f64, NumError> {
    *calls += 1;
    let y = f(x);
    if y.is_nan() {
        Err(nan_at(x))
    } else {
        Ok(y)
    }
}

/// `best` is a place within the ends, and the value there.
fn brent(
    mut f: impl FnMut(f64) -> f64,
    (mut a, mut b): (f64, f64),
    best: (f64, f64),
    mut calls: usize,
) -> Result<LeastAt, NumError> {
    // the best three so far
    let ((mut x, mut fx), mut w, mut v) = (best, best, best);
    let (mut step, mut before) = (0.0f64, 0.0f64);
    let smallest = 1e-12 * a.abs().max(b.abs()) + f64::MIN_POSITIVE;
    for _ in 0..1000 {
        let middle = a + (b - a) * 0.5;
        let least = 1.5e-8 * x.abs() + smallest;
        if (x - middle).abs() <= 2.0 * least - 0.5 * (b - a) {
            return Ok(LeastAt { x, value: fx, calls });
        }
        let mut golden = true;
        if before.abs() > least {
            let r = (x - w.0) * (fx - v.1);
            let q = (x - v.0) * (fx - w.1);
            let p = (x - v.0) * q - (x - w.0) * r;
            let q = 2.0 * (q - r);
            let (p, q) = if q > 0.0 { (-p, q) } else { (p, -q) };
            if p.abs() < (0.5 * q * before).abs() && p > q * (a - x) && p < q * (b - x) {
                before = step;
                step = p / q;
                let u = x + step;
                if u - a < 2.0 * least || b - u < 2.0 * least {
                    step = if x < middle { least } else { -least };
                }
                golden = false;
            }
        }
        if golden {
            before = if x < middle { b - x } else { a - x };
            step = GOLDEN * before;
        }
        let u = if step.abs() >= least { x + step } else { x + if step > 0.0 { least } else { -least } };
        let fu = ask(&mut f, u, &mut calls)?;
        if fu <= fx {
            if u < x {
                b = x;
            } else {
                a = x;
            }
            (v, w) = (w, (x, fx));
            (x, fx) = (u, fu);
        } else {
            if u < x {
                a = u;
            } else {
                b = u;
            }
            if fu <= w.1 || w.0 == x {
                (v, w) = (w, (u, fu));
            } else if fu <= v.1 || v.0 == x || v.0 == w.0 {
                v = (u, fu);
            }
        }
    }
    Err(gave_up("the search for the least value did not come to an end"))
}

/// Finds a place where `f` is less than around it, starting at `start`: goes down until it goes up again, then looks between.
///
/// An error if it goes down without end.
///
/// ```
/// use brightkiln::num::optimize::minimize_near;
/// let m = minimize_near(|x| (x - 200.0).powi(2) + 1.0, 0.0)?;
/// assert!((m.x - 200.0).abs() < 1e-5 && m.value == 1.0);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn minimize_near(mut f: impl FnMut(f64) -> f64, start: f64) -> Result<LeastAt, NumError> {
    if !start.is_finite() {
        return Err(NumError::invalid(format!("a search from {start}")));
    }
    let mut calls = 0;
    let mut step = if start == 0.0 { 0.1 } else { start.abs() * 0.1 };
    let mut a = (start, ask(&mut f, start, &mut calls)?);
    let mut b = (start + step, ask(&mut f, start + step, &mut calls)?);
    if b.1 > a.1 {
        (a, b) = (b, a);
        step = -step;
    }
    for _ in 0..1100 {
        step *= 1.0 / (1.0 - GOLDEN);
        let x = b.0 + step;
        if !x.is_finite() || b.1 == f64::NEG_INFINITY {
            break;
        }
        let c = (x, ask(&mut f, x, &mut calls)?);
        if c.1 > b.1 || (c.1 == b.1 && a.1 > b.1) {
            return brent(f, (a.0.min(c.0), a.0.max(c.0)), b, calls);
        }
        (a, b) = (b, c);
    }
    Err(gave_up("the function goes down, or stays level, without end"))
}

/// How [`minimize`] looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum How {
    /// By the slope, and what its changes tell of the bends (BFGS): quick for smooth functions.
    #[default]
    Slopes,
    /// With a figure of one more corner than there are unknowns, which moves downhill and shrinks (Nelder and Mead). It needs no slope, so it copes with functions that have edges or jumps
    /// or are a little rough. Slow for more than about ten unknowns.
    Simplex,
}

/// How far [`minimize`] goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Search {
    /// The way it looks.
    pub how: How,
    /// It ends when it expects to get no lower than by this part of the value (1e-14 at first): larger is quicker and less exact.
    pub tolerance: f64,
    /// After so many calls of the function it gives up, with an error. 0, as at first, is 5,000 for each unknown.
    pub most_calls: usize,
}

impl Default for Search {
    fn default() -> Search {
        Search { how: How::default(), tolerance: 1e-14, most_calls: 0 }
    }
}

/// The least value of a function of several numbers.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Minimum {
    /// The place, typically to seven or eight digits.
    pub x: Vec<f64>,
    /// The function there.
    pub value: f64,
    /// How often the function was asked. (The slope takes two calls for each unknown, if it is not given.)
    pub calls: usize,
}

/// Finds a place where a function of several numbers is less than around it, starting at `start`. Which hollow it ends in, if there are several, depends on the start.
///
/// ```
/// use brightkiln::num::optimize::{minimize, How, Search};
/// // Rosenbrock's valley, bent and nearly level along its bottom
/// let f = |p: &[f64]| (1.0 - p[0]).powi(2) + 100.0 * (p[1] - p[0] * p[0]).powi(2);
/// for how in [How::Slopes, How::Simplex] {
///     let m = minimize(f, &[-1.2, 1.0], &Search { how, ..Search::default() })?;
///     assert!((m.x[0] - 1.0).abs() < 1e-5 && (m.x[1] - 1.0).abs() < 1e-5);
/// }
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn minimize(mut f: impl FnMut(&[f64]) -> f64, start: &[f64], search: &Search) -> Result<Minimum, NumError> {
    match search.how {
        How::Simplex => simplex(f, start, search),
        How::Slopes => {
            let mut calls = 0;
            let mut p = start.to_vec();
            let both = |x: &[f64], slope: Option<&mut [f64]>| {
                // (either the value or the slope)
                let Some(slope) = slope else {
                    calls += 1;
                    return (f(x), calls);
                };
                {
                    p.copy_from_slice(x);
                    for (i, s) in slope.iter_mut().enumerate() {
                        // (the third root of the rounding error, where the two mistakes are about as large)
                        let by = 6e-6 * x[i].abs().max(1e-3);
                        let ends = [x[i] - by, x[i] + by];
                        let y = ends.map(|e| {
                            p[i] = e;
                            f(&p)
                        });
                        p[i] = x[i];
                        calls += 2;
                        *s = (y[1] - y[0]) / (ends[1] - ends[0]);
                    }
                }
                (f64::NAN, calls)
            };
            slopes(both, start, search, true)
        }
    }
}

/// [`minimize`] with a slope that is worked out, not guessed from differences: fewer calls, and more digits. `f` gives the value, and writes how much it changes with each unknown into its second argument.
/// It always looks by [`How::Slopes`].
///
/// ```
/// use brightkiln::num::optimize::minimize_with_slope;
/// let m = minimize_with_slope(|p, slope| {
///     (slope[0], slope[1]) = (2.0 * (p[0] - 3.0), 20.0 * (p[1] + 1.0));
///     (p[0] - 3.0).powi(2) + 10.0 * (p[1] + 1.0).powi(2)
/// }, &[0.0, 0.0], &Default::default())?;
/// assert!((m.x[0] - 3.0).abs() < 1e-9 && (m.x[1] + 1.0).abs() < 1e-9);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn minimize_with_slope(
    mut f: impl FnMut(&[f64], &mut [f64]) -> f64,
    start: &[f64],
    search: &Search,
) -> Result<Minimum, NumError> {
    let mut calls = 0;
    let mut unused = start.to_vec();
    let both = |x: &[f64], slope: Option<&mut [f64]>| {
        calls += 1;
        (f(x, slope.unwrap_or(&mut unused)), calls)
    };
    slopes(both, start, search, false)
}

/// [`minimize`] with exact slopes that work themselves out ([`autodiff`](super::super::autodiff)): fewer calls and more digits, for a function of any number of unknowns that is written for
/// [`Var`]s or any [`Scalar`](super::super::autodiff::Scalar) (one of those goes in as `|x| f(x)`, not by its name). It always looks by [`How::Slopes`].
///
/// ```
/// use brightkiln::num::{autodiff::Scalar, optimize::minimize_exact};
/// // Rosenbrock's valley again, now to the last digits
/// let m = minimize_exact(|p| (1.0 - p[0]).powi(2) + 100.0 * (p[1] - p[0] * p[0]).powi(2), &[-1.2, 1.0], &Default::default())?;
/// assert!((m.x[0] - 1.0).abs() < 1e-9 && (m.x[1] - 1.0).abs() < 1e-9 && m.calls < 60);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn minimize_exact(
    f: impl for<'t> Fn(&[Var<'t>]) -> Var<'t>,
    start: &[f64],
    search: &Search,
) -> Result<Minimum, NumError> {
    let (mut tape, mut wrong) = (Tape::new(), None);
    let found = minimize_with_slope(
        |x, slope| {
            tape.gradient(&f, x, slope).unwrap_or_else(|e| {
                wrong = Some(e);
                f64::NAN
            })
        },
        start,
        search,
    );
    match wrong {
        Some(e) => Err(e),
        None => found,
    }
}

/// The most calls; an error for a search that cannot begin.
pub(super) fn begin(start: &[f64], search: &Search) -> Result<usize, NumError> {
    if start.is_empty() || start.iter().any(|x| !x.is_finite()) || !(0.0..1.0).contains(&search.tolerance) {
        return Err(NumError::invalid(format!("a search from {start:?} to within {}", search.tolerance)));
    }
    Ok(if search.most_calls == 0 { start.len().saturating_mul(5000) } else { search.most_calls })
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// BFGS. `f` gives the value and how many calls there were, and the slope if it is given room for it; if the slope is guessed, one or the other.
fn slopes(
    mut f: impl FnMut(&[f64], Option<&mut [f64]>) -> (f64, usize),
    start: &[f64],
    search: &Search,
    guessed: bool,
) -> Result<Minimum, NumError> {
    let most = begin(start, search)?;
    let n = start.len();
    let mut x = start.to_vec();
    let mut g = vec![0.0; n];
    let (mut y, mut calls) = f(&x, if guessed { None } else { Some(&mut g) });
    if guessed {
        calls = f(&x, Some(&mut g)).1;
    }
    if !y.is_finite() || g.iter().any(|g| !g.is_finite()) {
        return Err(NumError::invalid(format!("the function is {y} at the start, and its slope {g:?}")));
    }
    let first = y.abs();
    // the inverse of the second derivatives, as far as known; `None` is one that has to be begun
    let mut inverse: Option<Vec<f64>> = None;
    let mut level = 0;
    loop {
        // (a value of 0 at the bottom has no size to compare with, so a little of the first one counts too)
        let size = y.abs() + first * 1e-10;
        let down: Vec<f64> = match &inverse {
            Some(h) => h.chunks_exact(n).map(|row| -dot(row, &g)).collect(),
            None => {
                let long = g.iter().fold(0.0, |s, g| hypot(s, *g));
                let far = x.iter().fold(0.0, |s, x| hypot(s, *x)).max(1.0);
                // a first step of a hundredth of the way from 0, but not beyond where a line would be at 0
                let by = if long > 0.0 {
                    (0.01 * far / long).min(1e3 * size / long / long + 1e-6 * far / long)
                } else {
                    0.0
                };
                g.iter().map(|g| -g * by).collect()
            }
        };
        let slope = dot(&down, &g);
        let known = inverse.is_some();
        if slope == 0.0 && g.iter().all(|&g| g == 0.0) || (known && slope <= 0.0 && -slope <= search.tolerance * size) {
            return Ok(Minimum { x, value: y, calls });
        }
        if slope >= 0.0 || !slope.is_finite() {
            if !known {
                return Err(gave_up(format!("no way down was found from {x:?}")));
            }
            inverse = None;
            continue;
        }
        // A step that goes down enough and to where the slope is less steep: too long ones are cut, too short ones made longer.
        let (mut low, mut high, mut t) = (0.0f64, f64::INFINITY, 1.0);
        let mut found = None;
        for _ in 0..80 {
            if calls >= most {
                return Err(gave_up(format!(
                    "the least value was not found in {calls} calls; the last was {y:e}, at {x:?}"
                )));
            }
            let next: Vec<f64> = x.iter().zip(&down).map(|(x, d)| x + t * d).collect();
            let mut s = vec![0.0; n];
            let (v, c) = f(&next, if guessed { None } else { Some(&mut s) });
            calls = c;
            if v.is_nan() {
                return Err(nan_at(next));
            }
            if v == f64::NEG_INFINITY || next.iter().any(|x| x.is_infinite()) {
                return Err(gave_up("the function goes down without end"));
            }
            if v > y + 1e-4 * t * slope || v >= y {
                high = t;
            } else {
                if guessed {
                    calls = f(&next, Some(&mut s)).1;
                }
                let along = dot(&s, &down);
                if along.is_nan() {
                    high = t;
                } else {
                    let enough = along >= 0.9 * slope;
                    found = Some((next, v, s));
                    if enough {
                        break;
                    }
                    low = t;
                }
            }
            if high.is_finite() {
                t = low + (high - low) * 0.5;
                if t == low || t == high || high < 1e-18 {
                    break;
                }
            } else {
                t *= if known { 2.0 } else { 8.0 };
            }
        }
        let Some((next, v, s)) = found else {
            // nothing lower: the bottom, as near as rounding shows it
            let near: f64 = if guessed { 1e-9 } else { 1e-12 };
            if known && -slope <= near.max(search.tolerance) * size {
                return Ok(Minimum { x, value: y, calls });
            }
            if known {
                inverse = None;
                continue;
            }
            // (a last look at whether the slope itself is lost in the rounding of the values)
            let lost = |i: usize| g[i].abs() * 6e-6 * x[i].abs().max(1e-3) <= 1e-13 * size;
            if (0..n).all(lost) {
                return Ok(Minimum { x, value: y, calls });
            }
            return Err(gave_up(format!(
                "no way down was found from {x:?}, where the function is {y:e}; if it has edges or jumps, look with How::Simplex"
            )));
        };
        let p: Vec<f64> = next.iter().zip(&x).map(|(a, b)| a - b).collect();
        let q: Vec<f64> = s.iter().zip(&g).map(|(a, b)| a - b).collect();
        level = if y - v <= search.tolerance * size { level + 1 } else { 0 };
        (x, y, g) = (next, v, s);
        let bend = dot(&p, &q);
        if bend > 1e-14 * dot(&p, &p).sqrt() * dot(&q, &q).sqrt() {
            let h = inverse.get_or_insert_with(|| {
                let first = bend / dot(&q, &q);
                (0..n * n).map(|i| if i % (n + 1) == 0 { first } else { 0.0 }).collect()
            });
            // H + (1 + q H q / b) p p / b - (H q p + p H q) / b
            let hq: Vec<f64> = h.chunks_exact(n).map(|row| dot(row, &q)).collect();
            let k = (1.0 + dot(&q, &hq) / bend) / bend;
            for (i, row) in h.chunks_exact_mut(n).enumerate() {
                for (j, h) in row.iter_mut().enumerate() {
                    *h += k * p[i] * p[j] - (hq[i] * p[j] + p[i] * hq[j]) / bend;
                }
            }
            if h.iter().any(|h| !h.is_finite()) {
                inverse = None;
            }
        }
        // three steps on level ground are enough
        if level >= 3 {
            return Ok(Minimum { x, value: y, calls });
        }
    }
}

/// Nelder and Mead's method, with Gao and Han's numbers for many unknowns.
pub(super) fn simplex(mut f: impl FnMut(&[f64]) -> f64, start: &[f64], search: &Search) -> Result<Minimum, NumError> {
    let most = begin(start, search)?;
    let n = start.len();
    let calls = Cell::new(0);
    let mut ask = |x: &[f64]| {
        calls.set(calls.get() + 1);
        let y = f(x);
        if y.is_nan() {
            Err(nan_at(x))
        } else {
            Ok(y)
        }
    };
    let many = n.max(2) as f64;
    let (grow, shrink, less) = (1.0 + 2.0 / many, 0.75 - 0.5 / many, 1.0 - 1.0 / many);
    let mut best = (start.to_vec(), ask(start)?);
    let mut by = 0.05;
    // It can come to rest on a slope, so it begins again where it ended, until that leads no further.
    loop {
        let mut corners = vec![best.clone()];
        for i in 0..n {
            let mut x = best.0.clone();
            x[i] += if x[i] == 0.0 { by * 0.02 } else { x[i] * by };
            let y = ask(&x)?;
            corners.push((x, y));
        }
        loop {
            corners.sort_by(|a, b| a.1.total_cmp(&b.1));
            let (low, high) = (corners[0].1, corners[n].1);
            if low == f64::NEG_INFINITY {
                return Err(gave_up("the function goes down without end"));
            }
            let wide = |i: usize| {
                let c = corners[0].0[i];
                corners.iter().map(|x| (x.0[i] - c).abs()).fold(0.0, f64::max) <= 1e-9 * c.abs() + 1e-12
            };
            let level = high - low <= search.tolerance * low.abs() + 1e-300;
            if (0..n).all(wide)
                || (level
                    && (0..n).all(|i| {
                        corners.iter().all(|x| (x.0[i] - corners[0].0[i]).abs() <= 1e-4 * corners[0].0[i].abs() + 1e-7)
                    }))
            {
                break;
            }
            let centre: Vec<f64> = (0..n).map(|i| corners[..n].iter().map(|c| c.0[i] / n as f64).sum()).collect();
            // from the worst corner through the middle of the others
            let place =
                |k: f64| -> Vec<f64> { centre.iter().zip(&corners[n].0).map(|(c, w)| c + k * (c - w)).collect() };
            let x = place(1.0);
            let y = ask(&x)?;
            if y < low {
                let far = place(grow);
                let z = ask(&far)?;
                corners[n] = if z < y { (far, z) } else { (x, y) };
            } else if y < corners[n - 1].1 {
                corners[n] = (x, y);
            } else {
                let near = place(if y < high { shrink } else { -shrink });
                let z = ask(&near)?;
                if z < y.min(high) {
                    corners[n] = (near, z);
                } else {
                    let to = corners[0].0.clone();
                    for c in &mut corners[1..] {
                        c.0.iter_mut().zip(&to).for_each(|(x, t)| *x = t + less * (*x - t));
                        c.1 = ask(&c.0)?;
                    }
                }
            }
            if calls.get() >= most {
                return Err(gave_up(format!(
                    "the least value was not found in {most} calls; the last was {:e}, at {:?}",
                    corners[0].1, corners[0].0
                )));
            }
        }
        let found = corners.swap_remove(0);
        let better = best.1 - found.1 > 1e-10 * found.1.abs().max(1e-10 * best.1.abs());
        best = found;
        if !better {
            return Ok(Minimum { x: best.0, value: best.1, calls: calls.get() });
        }
        by = 0.01;
    }
}
