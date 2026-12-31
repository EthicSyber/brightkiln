//! Areas under curves: integrals of functions, and of values measured at some places (since 0.39).
//!
//! ```
//! use brightkiln::num::{integrate, math};
//!
//! let area = integrate::quad(math::sin, 0.0, std::f64::consts::PI)?;
//! assert!((area.value - 2.0).abs() < 1e-14);
//! // as far as numbers go, too: the bell curve
//! let all = integrate::quad(|x| math::exp(-x * x), f64::NEG_INFINITY, f64::INFINITY)?;
//! assert!((all.value - std::f64::consts::PI.sqrt()).abs() < 1e-14);
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```

use super::array::room;
use super::{Array, NumError, Real};
use crate::ErrorKind;
use std::collections::BinaryHeap;

/// What [`quad`] finds.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Integral {
    /// The integral.
    pub value: f64,
    /// About how far off it can be. It is mostly much nearer than that.
    pub error: f64,
    /// How often the function was asked.
    pub calls: usize,
}

/// The places of Kronrod's rule with 21 points on one side of the middle, their weights, and those of Gauss' rule with 10 points, which has every other one.
const RULE: [(f64, f64, f64); 11] = [
    (0.0, 0.1494455540029169, 0.0),
    (0.14887433898163122, 0.14773910490133849, 0.29552422471475287),
    (0.2943928627014602, 0.14277593857706009, 0.0),
    (0.4333953941292472, 0.13470921731147334, 0.26926671930999635),
    (0.5627571346686047, 0.12349197626206584, 0.0),
    (0.6794095682990244, 0.10938715880229764, 0.21908636251598204),
    (0.7808177265864169, 0.0931254545836976, 0.0),
    (0.8650633666889845, 0.07503967481091996, 0.1494513491505806),
    (0.9301574913557082, 0.054755896574351995, 0.0),
    (0.9739065285171717, 0.032558162307964725, 0.06667134430868814),
    (0.9956571630258081, 0.011694638867371874, 0.0),
];

/// A part of the way, and what is known of it.
#[derive(Clone, Copy)]
struct Part {
    from: f64,
    to: f64,
    value: f64,
    error: f64,
    /// The integral of the size.
    size: f64,
}

impl PartialEq for Part {
    fn eq(&self, o: &Part) -> bool {
        self.cmp(o).is_eq()
    }
}
impl Eq for Part {}
impl PartialOrd for Part {
    fn partial_cmp(&self, o: &Part) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Part {
    fn cmp(&self, o: &Part) -> std::cmp::Ordering {
        self.error.total_cmp(&o.error).then(o.from.total_cmp(&self.from))
    }
}

/// How exact [`quad`] is, as a part of the integral of the function's size.
const EXACT: f64 = 1e-11;
/// Where it is cut at first.
const PLACES: [f64; 7] = [-1.0, -0.7, -0.35, 0.0, 0.35, 0.7, 1.0];
/// The most parts that it cuts the way into.
const MOST_PARTS: usize = 5000;

/// The integral of `f` from `low` to `high`, either of which can be infinite. From a larger number to a smaller one it has the other sign.
///
/// The result is good to about 11 digits or better, or it is an error. The function can be infinite at the ends, as `1 / sqrt(x)` is at 0 (it is not asked right there), and can jump or have edges, which only take more calls. Where one is
/// known inside, two integrals up to it and from it are quicker, and they are needed if the function is infinite there. A function that is 0 nearly everywhere, but for a narrow peak in a long way, can deceive it: give the ends of the peak. (So can one far from 0 on an infinite way, such as a bell curve around 1000.)
///
/// (Gauss' and Kronrod's rules with 10 and 21 points; the part that is least sure is halved until all are.)
///
/// ```
/// use brightkiln::num::{integrate::quad, math::ln};
/// let i = quad(|x| 1.0 / x.sqrt(), 0.0, 1.0)?;
/// assert!((i.value - 2.0).abs() < 1e-10);
/// assert!(quad(|x| 1.0 / x, 0.0, 1.0).is_err()); // there is no end to it
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn quad(f: impl FnMut(f64) -> f64, low: f64, high: f64) -> Result<Integral, NumError> {
    quad_within(f, low, high, EXACT)
}

/// [`quad`] to within another part of the integral of the function's size, from 1e-14 to 0.1: 1e-4, say, for a quicker and rougher one.
pub fn quad_within(mut f: impl FnMut(f64) -> f64, low: f64, high: f64, within: f64) -> Result<Integral, NumError> {
    if low.is_nan() || high.is_nan() || !(1e-14..=0.1).contains(&within) {
        return Err(NumError::invalid(format!("an integral from {low} to {high}, to within {within}")));
    }
    if low == high {
        return Ok(Integral { value: 0.0, error: 0.0, calls: 0 });
    }
    if low > high {
        let i = quad_within(f, high, low, within)?;
        return Ok(Integral { value: -i.value, ..i });
    }
    // The way is replaced by one from -1 to 1, or from 0 to 1, on which each place has a weight that is 0 at the ends. That takes away most of what is infinite there.
    let mut calls = 0;
    let mut wrong = None;
    let mut ask = |x: f64, weight: f64| {
        // (what is rounded to an end is as good as at it)
        if x <= low || x >= high || weight == 0.0 {
            return 0.0;
        }
        calls += 1;
        let y = f(x);
        if !y.is_finite() && wrong.is_none() {
            wrong = Some((x, y));
        }
        y * weight
    };
    let result = match (low.is_finite(), high.is_finite()) {
        (true, true) => {
            let half = high * 0.5 - low * 0.5;
            let g = |t: f64| {
                // both ends are at 0, near which there are numbers enough: the way from the lower one is over 0, that from the upper one under it
                let u = t.abs();
                let far = half * u * u * (3.0 - u) * 0.5;
                ask(if t > 0.0 { low + far } else { high - far }, 1.5 * half * u * (2.0 - u))
            };
            adaptive(g, &PLACES, within)
        }
        // (both ways from 0 at once, so that a narrow peak there is not found on one side alone)
        (from, to) => {
            let g = |t: f64| {
                // (the square is for what is infinite at the finite end)
                let part = t.abs() * 0.5;
                let (far, grows) = if t > 0.0 {
                    let u = part / (1.0 - part);
                    (u * u, u / ((1.0 - part) * (1.0 - part)))
                } else {
                    let u = (1.0 - part) / part;
                    (u * u, u / part / part)
                };
                match (from, to) {
                    (true, _) => ask(low + far, grows),
                    (_, true) => ask(high - far, grows),
                    _ => ask(far, grows) + ask(-far, grows),
                }
            };
            adaptive(g, &PLACES, within)
        }
    };
    if let Some((x, y)) = wrong {
        return Err(NumError::invalid(format!("the function gives {y} at {x:e}")));
    }
    let Some((value, error)) = result else {
        return Err(NumError::new(
            ErrorKind::Limit,
            format!("the integral from {low} to {high} does not settle: it may be infinite, or the function too rough"),
        ));
    };
    Ok(Integral { value, error, calls })
}

/// The integral over places in order, or `None` if it does not settle.
fn adaptive(mut f: impl FnMut(f64) -> f64, places: &[f64], within: f64) -> Option<(f64, f64)> {
    let mut parts: BinaryHeap<Part> = places.windows(2).map(|w| kronrod(&mut f, w[0], w[1])).collect();
    loop {
        let all = |get: &dyn Fn(&Part) -> f64| parts.iter().map(get).sum::<f64>();
        let (error, size) = (all(&|p| p.error), all(&|p| p.size));
        if !size.is_finite() {
            return None;
        }
        if error <= within * size || error == 0.0 {
            // from the smallest on, so that rounding does least
            let mut values: Vec<f64> = parts.iter().map(|p| p.value).collect();
            values.sort_by(|a, b| a.abs().total_cmp(&b.abs()).then(a.total_cmp(b)));
            return Some((values.iter().sum(), error));
        }
        if parts.len() > MOST_PARTS {
            return None;
        }
        // a few of the worst at a time: the sums above are the more work, else
        for _ in 0..1 + parts.len() / 16 {
            let p = parts.pop()?;
            let middle = p.from * 0.5 + p.to * 0.5;
            if middle <= p.from || middle >= p.to {
                // (there is nothing between)
                return None;
            }
            parts.push(kronrod(&mut f, p.from, middle));
            parts.push(kronrod(&mut f, middle, p.to));
        }
    }
}

fn kronrod(f: &mut impl FnMut(f64) -> f64, from: f64, to: f64) -> Part {
    let (middle, half) = (from * 0.5 + to * 0.5, to * 0.5 - from * 0.5);
    let mut y = [(0.0, 0.0); 11];
    let (mut fine, mut rough, mut size) = (0.0, 0.0, 0.0);
    for (y, &(x, k, g)) in y.iter_mut().zip(&RULE).rev() {
        *y = if x == 0.0 { (f(middle), 0.0) } else { (f(middle - half * x), f(middle + half * x)) };
        fine += k * (y.0 + y.1);
        rough += g * (y.0 + y.1);
        size += k * (y.0.abs() + y.1.abs());
    }
    // How much the two rules differ is far more than the finer one is off; QUADPACK's way from the one to the other.
    let mean = fine * 0.5;
    let bends: f64 = y
        .iter()
        .zip(&RULE)
        .map(|(y, r)| r.1 * ((y.0 - mean).abs() + if r.0 == 0.0 { 0.0 } else { (y.1 - mean).abs() }))
        .sum::<f64>()
        * half;
    let mut error = ((fine - rough) * half).abs();
    if bends != 0.0 && error != 0.0 {
        let r = 200.0 * error / bends;
        error = bends * if r < 1.0 { r * r.sqrt() } else { 1.0 };
    }
    let size = size * half;
    // (what rounding does is no reason to go on)
    if error <= 2.0 * f64::EPSILON * size {
        error = 0.0;
    }
    Part { from, to, value: fine * half, error, size }
}

/// The integral of `f(x, y)` over a region: `x` from `low` to `high`, and for each `x`, `y` between the two numbers that `sides` gives.
///
/// ```
/// use brightkiln::num::integrate::quad_2;
/// // half a ball of radius 1
/// let half = quad_2(|x, y| (1.0 - x * x - y * y).max(0.0).sqrt(), -1.0, 1.0, |x| {
///     let y = (1.0 - x * x).sqrt();
///     (-y, y)
/// })?;
/// assert!((half.value - 2.0 / 3.0 * std::f64::consts::PI).abs() < 1e-9);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn quad_2(
    mut f: impl FnMut(f64, f64) -> f64,
    low: f64,
    high: f64,
    mut sides: impl FnMut(f64) -> (f64, f64),
) -> Result<Integral, NumError> {
    let (mut calls, mut failed, mut inner) = (0, None, 0.0f64);
    let outer = quad_within(
        |x| {
            if failed.is_some() {
                return f64::NAN;
            }
            let (a, b) = sides(x);
            match quad_within(|y| f(x, y), a, b, EXACT) {
                Ok(i) => {
                    calls += i.calls;
                    inner = inner.max(i.error);
                    i.value
                }
                Err(e) => {
                    failed = Some(e);
                    f64::NAN
                }
            }
        },
        low,
        high,
        // (the inner ones are off a little, which has to stay under what this one looks at)
        1e-10,
    );
    match (failed, outer) {
        (Some(e), _) => Err(e),
        (None, i) => i.map(|i| {
            let wide = if (high - low).is_finite() { (high - low).abs() } else { 1.0 };
            Integral { value: i.value, error: i.error + inner * wide, calls }
        }),
    }
}

/// The distances between places; an error for places that do not go with `n` values.
fn steps<T: Real>(x: &Array<T>, n: usize) -> Result<Vec<f64>, NumError> {
    if x.ndim() != 1 || x.len() != n {
        return Err(NumError::invalid(format!("{n} values at places of shape {:?}", x.shape())));
    }
    let mut v: Vec<f64> = room(n)?;
    v.extend(x.iter().map(T::to_f64));
    Ok(v.windows(2).map(|w| w[1] - w[0]).collect())
}

/// The area under values measured at the places `x`, with straight lines between them, for each line of `y` along an axis.
///
/// ```
/// use brightkiln::num::{integrate::trapezoid, Array};
/// let (x, y) = (Array::from(vec![0.0, 1.0, 3.0]), Array::from(vec![1.0, 2.0, 2.0]));
/// assert_eq!(trapezoid(&y, &x, 0)?.item(), Some(5.5));
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn trapezoid<T: Real, X: Real>(y: &Array<T>, x: &Array<X>, axis: isize) -> Result<Array<f64>, NumError> {
    let n = y.shape()[super::array::axis_of(axis, y.ndim())?];
    let h = steps(x, n)?;
    let area = y.each_line(axis, |l| {
        let mut last = None;
        let mut sum = 0.0;
        for (i, v) in l.iter().map(T::to_f64).enumerate() {
            if let Some(last) = last {
                sum += h[i - 1] * (last + v) * 0.5;
            }
            last = Some(v);
        }
        sum
    })?;
    Ok(area.1)
}

/// The same with parabolas through three values at a time (Simpson's rule), which is far more exact for smooth curves. With an even number of values, the last one gets a parabola through the last three. Places need not be at equal
/// distances, but have to grow or fall all along.
///
/// ```
/// use brightkiln::num::{integrate::simpson, Array};
/// let x = Array::from(vec![0.0, 1.0, 2.0, 3.0]);
/// let y = x.mul(&x)?;
/// assert!((simpson(&y, &x, 0)?.item().unwrap() - 9.0).abs() < 1e-14);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn simpson<T: Real, X: Real>(y: &Array<T>, x: &Array<X>, axis: isize) -> Result<Array<f64>, NumError> {
    let n = y.shape()[super::array::axis_of(axis, y.ndim())?];
    let h = steps(x, n)?;
    if !(h.iter().all(|&h| h > 0.0) || h.iter().all(|&h| h < 0.0)) {
        return Err(NumError::invalid("the places of a parabola have to grow, or fall, all along"));
    }
    if n < 3 {
        return trapezoid(y, x, axis);
    }
    let mut v: Vec<f64> = vec![];
    let area = y.each_line(axis, |l| {
        v.clear();
        v.extend(l.iter().map(T::to_f64));
        let mut sum = 0.0;
        for i in (0..n - 2).step_by(2) {
            let (a, b) = (h[i], h[i + 1]);
            let s = a + b;
            sum += s / 6.0 * ((2.0 - b / a) * v[i] + s / a * (s / b) * v[i + 1] + (2.0 - a / b) * v[i + 2]);
        }
        if n.is_multiple_of(2) {
            // only the last step of the parabola through the last three
            let (a, b) = (h[n - 3], h[n - 2]);
            let s = a + b;
            sum += b * (2.0 * b + 3.0 * a) / (6.0 * s) * v[n - 1] + b * (b + 3.0 * a) / (6.0 * a) * v[n - 2]
                - b / a * (b / s) * b / 6.0 * v[n - 3];
        }
        sum
    })?;
    Ok(area.1)
}

/// The area under the straight lines between values, from the first place up to each one: 0, and then more and more.
///
/// ```
/// use brightkiln::num::{integrate::running_trapezoid, Array};
/// let (x, y) = (Array::from(vec![0.0, 1.0, 3.0]), Array::from(vec![1.0, 2.0, 2.0]));
/// assert_eq!(running_trapezoid(&y, &x)?.to_vec(), [0.0, 1.5, 5.5]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn running_trapezoid<T: Real, X: Real>(y: &Array<T>, x: &Array<X>) -> Result<Array<f64>, NumError> {
    if y.ndim() != 1 {
        return Err(NumError::invalid(format!("a list of values is needed, not the shape {:?}", y.shape())));
    }
    let h = steps(x, y.len())?;
    let v = y.map(T::to_f64)?.to_vec();
    let mut out: Vec<f64> = room(v.len())?;
    let mut sum = 0.0;
    for (i, _) in v.iter().enumerate() {
        if i > 0 {
            sum += h[i - 1] * (v[i - 1] + v[i]) * 0.5;
        }
        out.push(sum);
    }
    Ok(out.into())
}
