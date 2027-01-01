//! Where functions are 0.

use super::super::array::room;
use super::super::autodiff::{self, Dual};
use super::super::dd::scalb;
use super::super::linalg;
use super::super::{Array, Complex, NumError, Real};
use super::{gave_up, nan_at};

/// Where a function is 0.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Root {
    /// The place.
    pub x: f64,
    /// What the function gives there: 0, or about as near to it as rounding allows. If it is large, the function jumps over 0 there, as `1 / x` does.
    pub value: f64,
    /// How often the function was asked.
    pub calls: usize,
}

/// A function that counts how often it is asked, and does not give NaN.
struct Asked<F> {
    f: F,
    calls: usize,
}

impl<F: FnMut(f64) -> f64> Asked<F> {
    fn at(&mut self, x: f64) -> Result<f64, NumError> {
        self.calls += 1;
        let y = (self.f)(x);
        if y.is_nan() {
            Err(nan_at(x))
        } else {
            Ok(y)
        }
    }

    fn root(&self, x: f64, value: f64) -> Root {
        Root { x, value, calls: self.calls }
    }
}

/// Finds a place where `f` is 0 between `low` and `high`, where its signs have to differ. If there are several, it finds one of them.
///
/// It goes on until the place is as exact as an `f64` can be: typically after 8 to 15 calls. No function takes more than some hundred. (Chandrupatla's method: a curve through three points where that is
/// safe, else halving.)
///
/// ```
/// use brightkiln::num::optimize::root;
/// let r = root(|x| x * x - 2.0, 0.0, 2.0)?;
/// assert!((r.x - 2f64.sqrt()).abs() < 1e-15);
/// assert!(root(|x| x * x + 1.0, 0.0, 2.0).is_err()); // no 0 to be found
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn root(f: impl FnMut(f64) -> f64, low: f64, high: f64) -> Result<Root, NumError> {
    if !(low.is_finite() && high.is_finite()) {
        return Err(NumError::invalid(format!("a search from {low} to {high}")));
    }
    let mut f = Asked { f, calls: 0 };
    let (a, b) = (f.at(low)?, f.at(high)?);
    between(&mut f, (low, a), (high, b))
}

fn between<F: FnMut(f64) -> f64>(f: &mut Asked<F>, mut a: (f64, f64), mut b: (f64, f64)) -> Result<Root, NumError> {
    if a.1 == 0.0 {
        return Ok(f.root(a.0, a.1));
    }
    if b.1 == 0.0 {
        return Ok(f.root(b.0, b.1));
    }
    if (a.1 < 0.0) == (b.1 < 0.0) {
        return Err(NumError::invalid(format!(
            "the signs at the two ends have to differ, but there is {:e} at {:e} and {:e} at {:e}",
            a.1, a.0, b.1, b.0
        )));
    }
    let mut t = 0.5;
    // (each halving takes a bit, and there are 2,100 of them between the largest number and the smallest; other steps are only taken where they are quicker)
    for n in 0..10_000 {
        let mut x = a.0 * (1.0 - t) + b.0 * t;
        if n > 60 && t == 0.5 {
            // near 0 there are numbers of a thousand sizes: 0 itself is next, and then halfway is counted in the numbers there are
            x = if a.0 != 0.0 && b.0 != 0.0 && (a.0 < 0.0) != (b.0 < 0.0) {
                0.0
            } else {
                let (p, q) = (a.0.abs().to_bits(), b.0.abs().to_bits());
                f64::from_bits(p.min(q) + p.abs_diff(q) / 2).copysign(a.0 + b.0)
            };
        }
        let y = f.at(x)?;
        let c;
        if (y < 0.0) == (a.1 < 0.0) {
            c = a;
        } else {
            c = b;
            b = a;
        }
        a = (x, y);
        let best = if a.1.abs() < b.1.abs() { a } else { b };
        // (not from halves of both, as half of one of the smallest numbers is rounded)
        let wide = (b.0 - a.0).abs().min(f64::MAX);
        // about half of what is between neighbouring numbers there, or all of it for the smallest ones
        let least = (best.0.abs() * f64::EPSILON * 0.5).max(f64::MIN_POSITIVE * f64::EPSILON);
        if best.1 == 0.0 || wide <= 2.0 * least || a.0 == b.0 {
            if best.1.is_infinite() {
                return Err(gave_up(format!("the function jumps over 0 at {:e}, where it is infinite", best.0)));
            }
            return Ok(f.root(best.0, best.1));
        }
        let xi = (a.0 - b.0) / (c.0 - b.0);
        let phi = (a.1 - b.1) / (c.1 - b.1);
        t = 0.5;
        if phi * phi < xi && (1.0 - phi) * (1.0 - phi) < 1.0 - xi {
            let curve = a.1 / (b.1 - a.1) * (c.1 / (b.1 - c.1))
                + (c.0 - a.0) / (b.0 - a.0) * (a.1 / (c.1 - a.1)) * (b.1 / (c.1 - b.1));
            if curve.is_finite() {
                t = curve;
            }
        }
        let edge = (least / wide).min(0.5);
        t = t.clamp(edge, 1.0 - edge);
    }
    Err(gave_up("the search for a root did not come to an end"))
}

/// Finds a place where `f` is 0, starting at `start`: looks further and further out to both sides until the sign changes, then goes on as [`root`].
///
/// An error if the sign does not change as far as 10²⁰ times the first step. It does not see a root at which the function only touches 0, such as that of `x * x`.
///
/// ```
/// use brightkiln::num::{math, optimize::root_near};
/// let r = root_near(|x| math::exp(x) - 1000.0, 1.0)?;
/// assert!((r.x - math::ln(1000.0)).abs() < 1e-14);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn root_near(f: impl FnMut(f64) -> f64, start: f64) -> Result<Root, NumError> {
    if !start.is_finite() {
        return Err(NumError::invalid(format!("a search from {start}")));
    }
    let mut f = Asked { f, calls: 0 };
    let first = (start, f.at(start)?);
    if first.1 == 0.0 {
        return Ok(f.root(start, 0.0));
    }
    let step = if start == 0.0 { 0.1 } else { start.abs() * 0.1 };
    // the last place on each side; a side ends where the function is infinite or NaN, or numbers do
    let mut sides = [Some(first), Some(first)];
    let mut far = step;
    for _ in 0..70 {
        for (side, away) in sides.iter_mut().zip([far, -far]) {
            let Some(last) = *side else {
                continue;
            };
            let x = start + away;
            f.calls += 1;
            let y = if x.is_finite() { (f.f)(x) } else { f64::NAN };
            if !y.is_finite() {
                *side = None;
            } else if y == 0.0 {
                return Ok(f.root(x, y));
            } else if (y < 0.0) != (last.1 < 0.0) {
                return between(&mut f, last, (x, y));
            } else {
                *side = Some((x, y));
            }
        }
        if sides == [None, None] {
            break;
        }
        far *= 2.0;
    }
    Err(gave_up(format!("no change of sign was found around {start}")))
}

/// Finds a place where a function is 0 by Newton's method, from its value and its slope: `f` gives both. Each step doubles the digits, so near a root it takes the fewest calls. It
/// also finds roots at which the function only touches 0, though slowly.
///
/// From far away it can lead nowhere, which is an error. Steps that make the value larger are shortened.
///
/// ```
/// use brightkiln::num::optimize::root_newton;
/// let r = root_newton(|x| (x * x * x - 8.0, 3.0 * x * x), 3.0)?;
/// assert_eq!(r.x, 2.0);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn root_newton(mut f: impl FnMut(f64) -> (f64, f64), start: f64) -> Result<Root, NumError> {
    let mut calls = 0;
    let mut at = |x: f64| {
        calls += 1;
        (f(x), calls)
    };
    let mut x = start;
    let ((mut y, mut slope), mut n) = at(x);
    if y.is_nan() || !x.is_finite() {
        return Err(nan_at(x));
    }
    for _ in 0..1200 {
        if y == 0.0 {
            return Ok(Root { x, value: y, calls: n });
        }
        let mut step = -y / slope;
        if !step.is_finite() {
            return Err(gave_up(format!("the slope at {x:e} is {slope:e}, which leads nowhere")));
        }
        let mut shortened = 0;
        loop {
            let next = x + step;
            if next == x || step.abs() <= x.abs() * f64::EPSILON {
                return Ok(Root { x, value: y, calls: n });
            }
            let ((v, s), count) = at(next);
            n = count;
            if v.is_finite() && v.abs() < y.abs() {
                (x, y, slope) = (next, v, s);
                break;
            }
            if step.abs() <= x.abs() * 1e-14 && shortened > 0 {
                // (rounding is all that is left)
                return Ok(Root { x, value: y, calls: n });
            }
            shortened += 1;
            if shortened > 60 {
                return Err(gave_up(format!("the function does not get nearer to 0 from {x:e}")));
            }
            step *= 0.5;
        }
    }
    Err(gave_up(format!("Newton's method did not settle; it was at {x:e}")))
}

/// All the roots of a polynomial, real and complex, from its coefficients, the one of the highest power first: `[1, -3, 2]` is `x² - 3x + 2`. A root that is there twice is given twice. They are in the
/// order of their real parts, then their imaginary ones.
///
/// Roots that are close together, or there several times, are less exact: a small change to the coefficients moves them far.
///
/// ```
/// use brightkiln::num::{optimize::polynomial_roots, Array, Complex};
/// let r = polynomial_roots(&Array::from(vec![1.0, -3.0, 2.0]))?;
/// assert!(r.iter().zip([1.0, 2.0]).all(|(r, x)| (r - Complex::new(x, 0.0)).abs() < 1e-15));
/// let r = polynomial_roots(&Array::from(vec![1, 0, 4]))?;
/// assert_eq!(r.to_vec(), [Complex::new(0.0, -2.0), Complex::new(0.0, 2.0)]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn polynomial_roots<T: Real>(coefficients: &Array<T>) -> Result<Array<Complex<f64>>, NumError> {
    let mut c: Vec<f64> = room(coefficients.len())?;
    c.extend(coefficients.iter().map(T::to_f64));
    if coefficients.ndim() != 1 || c.iter().any(|x| !x.is_finite()) {
        return Err(NumError::invalid("a polynomial is a list of finite coefficients"));
    }
    let Some(first) = c.iter().position(|&x| x != 0.0) else {
        return Err(NumError::invalid("a polynomial whose coefficients are all 0 is 0 everywhere"));
    };
    c.drain(..first);
    let mut zeros = 0;
    while c.last() == Some(&0.0) {
        c.pop();
        zeros += 1;
    }
    let n = c.len() - 1;
    let mut roots = vec![Complex::new(0.0, 0.0); zeros];
    if n > 0 {
        let c = Scaled::new(&c);
        for (first, last) in c.groups() {
            let m = last - first;
            // x = 2^s y, with which the first and the last coefficient of the group have about the same size
            let s = (f64::from(c.power[last] - c.power[first]) / m as f64).round() as i32;
            let part = |i: usize| c.times(first + i, -s.saturating_mul(i as i32) - c.power[first]) / c.part[first];
            let companion = Array::from_fn(&[m, m], |at| match (at[0], at[1]) {
                (0, j) => -part(j + 1),
                (i, j) if i == j + 1 => 1.0,
                _ => 0.0,
            })?;
            for y in linalg::eigvals(&companion)?.iter() {
                let (y, s) = c.polished(y, s)?;
                let x = Complex::new(scalb(y.re, s), scalb(y.im, s));
                if !x.re.is_finite() || !x.im.is_finite() || x.abs() == 0.0 {
                    return Err(NumError::invalid(
                        "the coefficients are too far apart in size: a root is too large or too small for a number",
                    ));
                }
                roots.push(x);
            }
        }
    }
    roots.sort_by(|a, b| a.re.total_cmp(&b.re).then(a.im.total_cmp(&b.im)));
    roots.iter_mut().for_each(|r| *r = Complex::new(r.re + 0.0, r.im + 0.0));
    Ok(roots.into())
}

/// Coefficients that are not 0 at both ends, each a number from 1 to 2 times a power of 2: so none of what is made of them is too large or too small.
struct Scaled {
    part: Vec<f64>,
    power: Vec<i32>,
}

/// The power of 2 in a number that is not 0.
fn power_of(x: f64) -> i32 {
    let exponent = |x: f64| ((x.to_bits() >> 52) & 0x7FF) as i32 - 1023;
    if x.is_normal() {
        exponent(x)
    } else {
        exponent(x * (1u64 << 60) as f64) - 60
    }
}

impl Scaled {
    fn new(c: &[f64]) -> Scaled {
        let power: Vec<i32> = c.iter().map(|&x| if x == 0.0 { 0 } else { power_of(x) }).collect();
        Scaled { part: c.iter().zip(&power).map(|(&x, &p)| scalb(x, -p)).collect(), power }
    }

    /// A coefficient times a power of 2.
    fn times(&self, i: usize, by: i32) -> f64 {
        scalb(self.part[i], self.power[i].saturating_add(by))
    }

    /// The coefficients cut where the roots on one side are a million times as large as those on the other, or more: there each group by itself has nearly the roots that it has among the others.
    fn groups(&self) -> Vec<(usize, usize)> {
        // the coefficients that matter: the corners of the hull over their powers (Newton's polygon)
        let slope = |a: usize, b: usize| f64::from(self.power[b] - self.power[a]) / (b - a) as f64;
        let mut hull: Vec<usize> = vec![];
        for i in (0..self.part.len()).filter(|&i| self.part[i] != 0.0) {
            while let [.., a, b] = hull[..] {
                if slope(a, b) > slope(b, i) {
                    break;
                }
                hull.pop();
            }
            hull.push(i);
        }
        let mut groups = vec![];
        let mut first = 0;
        for w in hull.windows(3) {
            if slope(w[0], w[1]) - slope(w[1], w[2]) > 20.0 {
                groups.push((first, w[1]));
                first = w[1];
            }
        }
        groups.push((first, self.part.len() - 1));
        groups
    }

    /// The root `2^s y` made more exact by Newton's method, as long as the polynomial gets smaller there.
    fn polished(&self, y: Complex<f64>, s: i32) -> Result<(Complex<f64>, i32), NumError> {
        // (first so that the root itself is about 1 in size)
        let size = y.abs();
        if size == 0.0 || !size.is_finite() {
            return Err(gave_up("a root was lost: the coefficients are too far apart in size"));
        }
        let by = power_of(size);
        let (mut y, s) = (Complex::new(scalb(y.re, -by), scalb(y.im, -by)), s + by);
        let top = self.part.len() - 1;
        // 2^s to the power of the coefficient's own
        let own = |i: usize| s.saturating_mul((top - i) as i32);
        let used = (0..=top).filter(|&i| self.part[i] != 0.0);
        let most = used.map(|i| self.power[i].saturating_add(own(i))).max().unwrap_or(0);
        let c: Vec<f64> = (0..=top).map(|i| self.times(i, own(i) - most)).collect();
        let at = |y: Complex<f64>| {
            let zero = Complex::new(0.0, 0.0);
            c.iter().fold((zero, zero), |(p, d), &c| (p * y + Complex::new(c, 0.0), d * y + p))
        };
        let (mut p, mut d) = at(y);
        for _ in 0..8 {
            let next = y - p / d;
            let (q, e) = at(next);
            // (a step is small, or it leads to another root)
            if q.abs() < p.abs() && (next - y).abs() <= 1e-3 * y.abs() {
                (y, p, d) = (next, q, e);
            } else {
                break;
            }
        }
        let far = y.abs();
        if p.abs() > 1e-9 * c.iter().fold(0.0, |s, c| s * far + c.abs()) {
            return Err(gave_up("the roots were not found exactly enough: the coefficients are too far apart in size"));
        }
        Ok((y, s))
    }
}

/// Where several functions are 0 together.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SystemRoot {
    /// The place.
    pub x: Vec<f64>,
    /// What the functions give there.
    pub values: Vec<f64>,
    /// How often the functions were asked.
    pub calls: usize,
}

/// Finds a place where as many functions as there are unknowns are all 0, starting at `start`. `f` gets the place, and writes the functions' values into its second argument.
///
/// Steps are Newton's, with slopes from small differences, held back where the functions bend (Levenberg and Marquardt). An error if it ends in a hollow that is not 0, or does not settle: another start may help.
///
/// ```
/// use brightkiln::num::optimize::root_system;
/// // a circle and a line
/// let r = root_system(|p, out| {
///     out[0] = p[0] * p[0] + p[1] * p[1] - 25.0;
///     out[1] = p[0] - p[1] + 1.0;
/// }, &[1.0, 1.0])?;
/// assert!((r.x[0] - 3.0).abs() < 1e-12 && (r.x[1] - 4.0).abs() < 1e-12);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn root_system(mut f: impl FnMut(&[f64], &mut [f64]), start: &[f64]) -> Result<SystemRoot, NumError> {
    let n = start.len();
    let mut calls = 0;
    let at = |x: &[f64], y: &[f64], slopes: Option<&mut [f64]>| {
        let mut at = |x: &[f64]| {
            calls += 1;
            let mut y = vec![0.0; n];
            f(x, &mut y);
            y
        };
        let Some(slopes) = slopes else { return Ok((at(x), calls)) };
        for j in 0..n {
            let mut by = 1.5e-8 * x[j].abs().max(1e-3);
            let mut column = None;
            for by_sign in [1.0, -1.0] {
                let mut p = x.to_vec();
                p[j] += by * by_sign;
                by = p[j] - x[j]; // (what it is after rounding)
                let v = at(&p);
                if v.iter().all(|v| v.is_finite()) {
                    column = Some(v);
                    break;
                }
                by = by.abs();
            }
            let Some(v) = column else {
                return Err(gave_up(format!("the functions are not finite around {x:?}")));
            };
            (0..n).for_each(|i| slopes[i * n + j] = (v[i] - y[i]) / by);
        }
        Ok((Vec::new(), calls))
    };
    system(at, start)
}

/// [`root_system`] with exact slopes that work themselves out ([`autodiff`]), for functions written for [`Dual`]s or any [`Scalar`](autodiff::Scalar): fewer calls, and
/// it gets there where small differences drown in rounding.
///
/// ```
/// use brightkiln::num::{autodiff::Scalar, optimize::root_system_exact};
/// let r = root_system_exact(|p, out| {
///     out[0] = p[0].exp() - p[1];
///     out[1] = p[0] * p[1] - 1.0;
/// }, &[1.0, 1.0])?;
/// assert!((r.x[0] - 0.5671432904097838).abs() < 1e-15);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn root_system_exact(mut f: impl FnMut(&[Dual<8>], &mut [Dual<8>]), start: &[f64]) -> Result<SystemRoot, NumError> {
    let n = start.len();
    let mut calls = 0;
    let mut last: Option<(Vec<f64>, Array<f64>)> = None;
    let at = |x: &[f64], _: &[f64], slopes: Option<&mut [f64]>| {
        if let Some(slopes) = slopes {
            // (those of the last place that was asked for, mostly)
            let all = match last.take() {
                Some((p, s)) if p == x => s,
                _ => {
                    let counted = |p: &[Dual<8>], out: &mut [Dual<8>]| {
                        calls += 1;
                        f(p, out);
                    };
                    autodiff::jacobian(counted, x, n)?.1
                }
            };
            slopes.iter_mut().zip(all.iter()).for_each(|(to, s)| *to = s);
            if slopes.iter().any(|s| !s.is_finite()) {
                return Err(gave_up(format!("the slopes of the functions are not finite at {x:?}")));
            }
            return Ok((Vec::new(), calls));
        }
        let counted = |p: &[Dual<8>], out: &mut [Dual<8>]| {
            calls += 1;
            f(p, out);
        };
        let (y, s) = autodiff::jacobian(counted, x, n)?;
        last = Some((x.to_vec(), s));
        Ok((y, calls))
    };
    system(at, start)
}

/// The search of both. `at` gives the functions' values at a place and how many calls there were; or, if it is given room for them, writes the slopes there, where the values are known.
fn system(
    mut at: impl FnMut(&[f64], &[f64], Option<&mut [f64]>) -> Result<(Vec<f64>, usize), NumError>,
    start: &[f64],
) -> Result<SystemRoot, NumError> {
    let n = start.len();
    if n == 0 || start.iter().any(|x| !x.is_finite()) {
        return Err(NumError::invalid(format!("a search from {start:?}")));
    }
    let size = |y: &[f64]| y.iter().fold(0.0f64, |s, y| super::super::math::hypot(s, *y));
    let mut x = start.to_vec();
    let (mut y, mut count) = at(&x, &[], None)?;
    if y.iter().any(|y| !y.is_finite()) {
        return Err(NumError::invalid(format!("the functions are {y:?} at the start")));
    }
    let first = size(&y);
    let mut held = 0.0; // how much steps are held back
    for _ in 0..500 {
        let now = size(&y);
        if now == 0.0 {
            return Ok(SystemRoot { x, values: y, calls: count });
        }
        // the slopes: a column for each unknown
        let mut slopes = vec![0.0; n * n];
        count = at(&x, &y, Some(&mut slopes))?.1;
        let scale: Vec<f64> = (0..n)
            .map(|j| size(&(0..n).map(|i| slopes[i * n + j]).collect::<Vec<_>>()))
            .map(|s| if s > 0.0 { s } else { 1.0 })
            .collect();
        // the step in units of `scale`, held back by `held`
        let step = |held: f64| -> Result<Vec<f64>, NumError> {
            let rows = if held > 0.0 { 2 * n } else { n };
            let a = Array::from_fn(&[rows, n], |at| match (at[0], at[1]) {
                (i, j) if i < n => slopes[i * n + j] / scale[j],
                (i, j) if i - n == j => held,
                _ => 0.0,
            })?;
            let b = Array::from_fn(&[rows], |at| if at[0] < n { -y[at[0]] } else { 0.0 })?;
            let p = linalg::lstsq(&a, &b, None)?.x;
            Ok(p.iter().zip(&scale).map(|(p, s)| p / s).collect())
        };
        // near enough: all of a whole step is lost in rounding, and it does lead to 0
        let whole = step(0.0)?;
        let left =
            size(&(0..n).map(|i| y[i] + (0..n).map(|j| slopes[i * n + j] * whole[j]).sum::<f64>()).collect::<Vec<_>>());
        let leads = left <= 0.5 * now;
        let (far, long) = (size(&x), size(&whole));
        let small = |by: f64| long <= by * far;
        if leads && small(1e-15) {
            return Ok(SystemRoot { x, values: y, calls: count });
        }
        let mut moved = false;
        for _ in 0..60 {
            let p = if held > 0.0 { step(held)? } else { whole.clone() };
            let next: Vec<f64> = x.iter().zip(&p).map(|(x, p)| x + p).collect();
            if next == x {
                break;
            }
            let (v, c) = at(&next, &[], None)?;
            count = c;
            let then = size(&v);
            if then < now * (1.0 - 1e-4 * f64::from(u8::from(!small(1e-7)))) {
                (x, y) = (next, v);
                held = if held < 1e-10 { 0.0 } else { held * 0.1 };
                moved = true;
                break;
            }
            held = if held == 0.0 { 1e-3 } else { held * 4.0 };
        }
        if !moved {
            // rounding is in the way of anything nearer
            if (leads && small(1e-6)) || now <= 1e-14 * first {
                return Ok(SystemRoot { x, values: y, calls: count });
            }
            return Err(gave_up(format!("the functions do not get nearer to 0 than {y:?}, at {x:?}")));
        }
    }
    if size(&y) <= 1e-14 * first {
        // (a place where the functions only touch 0 is come to slowly)
        return Ok(SystemRoot { x, values: y, calls: count });
    }
    Err(gave_up(format!("the search for a root did not settle; it was at {x:?}")))
}
