//! Fourier transforms of any length, in any number of dimensions, and convolution and correlation (since 0.39).
//!
//! [`fft`] tells which frequencies a line of numbers is made of: result `k` is the sum of `x[j] * exp(-2 pi i j k / n)`. [`ifft`] goes back, and divides by
//! `n`. For real numbers the second half of that mirrors the first; [`rfft`] leaves it out, takes half the time, and [`irfft`] goes back from it.
//! The names, signs and scales are NumPy's (`numpy.fft`).
//!
//! ```
//! use brightkiln::num::{fft, Array};
//!
//! // two waves, of 3 and 10 turns in 64 samples
//! let wave = |i: f64, turns: f64| (std::f64::consts::TAU * turns * i / 64.0).sin();
//! let x = Array::from((0..64).map(f64::from).map(|i| wave(i, 3.0) + 0.5 * wave(i, 10.0)).collect::<Vec<_>>());
//! let strength = fft::rfft(&x, None, -1)?.magnitude()?;
//! assert!((strength.get(&[3]).unwrap() - 32.0).abs() < 1e-12);
//! assert!((strength.get(&[10]).unwrap() - 16.0).abs() < 1e-12);
//! assert!(strength.get(&[5]).unwrap() < 1e-12);
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```
//!
//! **Any length** is quick, large primes too; lengths with small factors only are the quickest ([`fast_length`] gives the next one).
//! Many lines, as in a picture, share the processor's cores. The bits of a result do not depend on that, nor on the system.
//!
//! **How exact.** Everything is worked out in `f64`, for `f32` too. The error, taken over the whole line, is a few units in the last place of its length
//! (the root of the sum of squares): small results beside large ones have fewer right digits. One NaN or infinity in a line spoils all of it.

mod convolve;
pub(crate) mod plan;

pub use convolve::{convolve, convolve_with, correlate, correlate_with, Method, Mode};

use super::array::{axis_of, count, room};
use super::element::{Complex, Element, Float};
use super::linalg::{exponent, shift, Linear};
use super::math::Turns;
use super::{Array, NumError};
use crate::imaging::Runner;
use plan::{Plan, Work};
use std::mem::size_of;
use std::sync::OnceLock;

type C = Complex<f64>;

/// How many lines are read or written together, so that each cache line of the array is fetched once.
const TOGETHER: usize = 16;
/// The numbers in one thread's piece of work, about.
const PIECE: usize = 1 << 14;
/// Arrays of fewer numbers than this are done by one thread: starting others takes longer.
const ALONE: usize = 1 << 16;

/// The four kinds of transform of a line.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    /// Complex numbers to complex numbers, forwards or back.
    Full,
    Back,
    /// Real numbers to the first half of their transform, and that to real numbers.
    Real,
    RealBack,
    /// Real numbers to all of their transform.
    Mirrored,
}

impl Way {
    /// How many numbers go into a transform of the length `n`, and how many come out.
    fn lengths(self, n: usize) -> (usize, usize) {
        let half = n / 2 + 1;
        match self {
            Way::Full | Way::Back | Way::Mirrored => (n, n),
            Way::Real => (n, half),
            Way::RealBack => (half, n),
        }
    }
}

/// The plan for a line of `n` numbers.
struct Line {
    n: usize,
    way: Way,
    plan: Plan,
    /// For real numbers of an even length, which are packed two into one: the turns that part them.
    turns: Vec<C>,
}

impl Line {
    fn new(n: usize, way: Way) -> Result<Line, NumError> {
        if n == 0 {
            return Err(NumError::invalid("a transform of no numbers"));
        }
        let packed = !matches!(way, Way::Full | Way::Back) && n.is_multiple_of(2);
        let mut turns = Vec::new();
        if packed {
            let all = Turns::new(n, n / 4)?;
            turns = room(n / 4 + 1)?;
            turns.extend((0..=n / 4).map(|k| all.at(k)));
        }
        Ok(Line { n, way, plan: Plan::new(if packed { n / 2 } else { n })?, turns })
    }

    /// Transforms `x`, which has room for the longer of the two, in place.
    fn run(&self, x: &mut [C], work: &mut Work) -> Result<(), NumError> {
        let (n, h) = (self.n, self.n / 2);
        let half = |x: C| C::new(x.re * 0.5, x.im * 0.5);
        match self.way {
            Way::Full => return self.plan.run(x, false, work),
            Way::Back => return self.plan.run(x, true, work),
            Way::Real | Way::Mirrored if self.turns.is_empty() => {
                self.plan.run(x, false, work)?;
                x[0].im = 0.0;
            }
            Way::Real | Way::Mirrored => {
                for j in 0..h {
                    x[j] = C::new(x[2 * j].re, x[2 * j + 1].re);
                }
                self.plan.run(&mut x[..h], false, work)?;
                let first = x[0];
                x[0] = C::new(first.re + first.im, 0.0);
                x[h] = C::new(first.re - first.im, 0.0);
                for (k, w) in self.turns.iter().enumerate().take(h / 2 + 1).skip(1) {
                    let (a, b) = (x[k], x[h - k].conj());
                    let (even, odd) = (half(a + b), half(a - b) * C::new(w.im, -w.re));
                    x[k] = even + odd;
                    x[h - k] = (even - odd).conj();
                }
            }
            Way::RealBack => {
                x[0].im = 0.0;
                if self.turns.is_empty() {
                    for k in 1..=h {
                        x[n - k] = x[k].conj();
                    }
                    return self.plan.run(x, true, work);
                }
                let (first, last) = (x[0].re, x[h].re);
                x[0] = C::new((first + last) * 0.5, (first - last) * 0.5);
                for (k, w) in self.turns.iter().enumerate().take(h / 2 + 1).skip(1) {
                    let (a, b) = (x[k], x[h - k].conj());
                    let (even, odd) = (half(a + b), half(a - b) * C::new(w.im, w.re));
                    x[k] = even + odd;
                    x[h - k] = (even - odd).conj();
                }
                self.plan.run(&mut x[..h], true, work)?;
                for j in (0..h).rev() {
                    let v = x[j];
                    (x[2 * j], x[2 * j + 1]) = (C::new(v.re, 0.0), C::new(v.im, 0.0));
                }
            }
        }
        if self.way == Way::Mirrored {
            for k in 1..n.div_ceil(2) {
                x[n - k] = x[k].conj();
            }
        }
        Ok(())
    }

    /// As [`run`](Line::run), for numbers so large or small that they would go over the end of the range, or under, on the way.
    fn run_scaled(&self, x: &mut [C], work: &mut Work) -> Result<(), NumError> {
        let top = x.iter().fold(0.0f64, |t, x| t.max(x.re.abs()).max(x.im.abs()));
        if top == 0.0 || !top.is_finite() || exponent(top).abs() < 900 {
            return self.run(x, work);
        }
        let e = exponent(top);
        let by = |x: &mut [C], e: i32| x.iter_mut().for_each(|x| *x = C::new(shift(x.re, e), shift(x.im, e)));
        by(x, -e);
        self.run(x, work)?;
        by(x, e);
        Ok(())
    }
}

/// Transforms along one axis, on so many threads (0 for as many as there are processors). `put` turns results into elements.
fn along<T: Linear, U: Element>(
    a: &Array<T>,
    n: usize,
    axis: usize,
    way: Way,
    threads: usize,
    put: impl Fn(C) -> U + Sync,
) -> Result<Array<U>, NumError> {
    let (takes, gives) = way.lengths(n);
    let shape = a.shape();
    let inner = count(&shape[axis + 1..], 1)?;
    let has = shape[axis];
    let mut out_shape = shape.to_vec();
    out_shape[axis] = gives;
    let size = count(&out_shape, size_of::<U>())?;
    let mut lines = room(size)?;
    // A size that is refused has to be so before the plan's tables are filled: those of a very long line take many gigabytes, which macOS hands out.
    let longest = count(&[n, 2], size_of::<C>())?;
    drop(room::<C>(longest)?);
    let line = Line::new(n, way)?;
    lines.resize(size, U::default());
    if size == 0 {
        return Array::new(&out_shape, lines);
    }
    let from = a.ordered()?;
    let runner = Runner::new(if size.max(from.len()) < ALONE { 1 } else { threads });
    let failed = OnceLock::new();
    // the lines, one after the other: of each place in the outer axes, all the inner ones
    let group = (PIECE / n.max(1)).max(1).next_multiple_of(if inner == 1 { 1 } else { TOGETHER });
    let done = runner.each(lines.chunks_mut(group * gives).collect(), |i, out: &mut [U]| {
        let some = || -> Result<(), NumError> {
            let width = takes.max(gives);
            let mut x: Vec<C> = room(TOGETHER * width)?;
            x.resize(TOGETHER.min(inner) * width, C::default());
            let mut work = Work::default();
            let (mut at, mut out) = (i * group, out);
            while !out.is_empty() {
                let (o, k) = (at / inner, at % inner);
                let some = TOGETHER.min(inner - k).min(out.len() / gives);
                x.fill(C::default());
                for j in 0..has.min(takes) {
                    for (q, v) in from[(o * has + j) * inner + k..][..some].iter().enumerate() {
                        x[q * width + j] = v.parts();
                    }
                }
                let (now, later) = out.split_at_mut(some * gives);
                for (x, out) in x.chunks_exact_mut(width).zip(now.chunks_exact_mut(gives)) {
                    line.run_scaled(x, &mut work)?;
                    out.iter_mut().zip(x.iter()).for_each(|(o, x)| *o = put(*x));
                }
                (at, out) = (at + some, later);
            }
            Ok(())
        };
        if let Err(e) = some() {
            let _ = failed.set(e);
        }
        Ok(())
    });
    debug_assert!(done.is_ok());
    if let Some(e) = failed.into_inner() {
        return Err(e);
    }
    if inner == 1 {
        return Array::new(&out_shape, lines);
    }
    // back into the array's order
    let mut out = room(size)?;
    out.resize(size, U::default());
    let block = inner * gives;
    let rows = TOGETHER.max(PIECE / inner);
    let whole = (PIECE / block).max(1);
    let parts: Vec<(usize, &mut [U])> = if block <= PIECE {
        out.chunks_mut(whole * block).enumerate().map(|(i, p)| (i * whole * gives, p)).collect()
    } else {
        out.chunks_mut(block)
            .enumerate()
            .flat_map(|(o, b)| b.chunks_mut(rows * inner).enumerate().map(move |(i, p)| (o * gives + i * rows, p)))
            .collect()
    };
    // (a part begins at a row; `gives` rows belong to each outer place)
    let done = runner.each(parts, |_, (first, part)| {
        for (b, some) in part.chunks_mut(TOGETHER.min(gives) * inner).enumerate() {
            let row = first + b * TOGETHER.min(gives);
            for k in (0..inner).step_by(TOGETHER) {
                let end = inner.min(k + TOGETHER);
                for (r, some) in some.chunks_exact_mut(inner).enumerate() {
                    let (o, j) = ((row + r) / gives, (row + r) % gives);
                    for (q, v) in some[k..end].iter_mut().enumerate() {
                        *v = lines[(o * inner + k + q) * gives + j];
                    }
                }
            }
        }
        Ok(())
    });
    debug_assert!(done.is_ok());
    Array::new(&out_shape, out)
}

/// The axis and the length to transform.
fn place<T: Element>(a: &Array<T>, n: Option<usize>, axis: isize) -> Result<(usize, usize), NumError> {
    let axis = axis_of(axis, a.ndim())?;
    Ok((n.unwrap_or(a.shape()[axis]), axis))
}

fn full<T: Linear>(
    a: &Array<T>,
    n: usize,
    axis: usize,
    back: bool,
    threads: usize,
) -> Result<Array<T::Complex>, NumError> {
    if !back && T::REAL {
        return along(a, n, axis, Way::Mirrored, threads, T::complex);
    }
    along(a, n, axis, if back { Way::Back } else { Way::Full }, threads, T::complex)
}

/// The Fourier transform along an axis: `sum(x[j] * exp(-2 pi i j k / n))` for each `k` from 0 to `n - 1`.
///
/// With an `n`, the first `n` numbers of each line are taken, or zeros are added at its end. Whole numbers are to be [`cast`](Array::cast) first.
///
/// ```
/// use brightkiln::num::{fft, Array, Complex};
/// let x = Array::from(vec![1.0, 0.0, -1.0, 0.0]);
/// assert_eq!(fft::fft(&x, None, -1)?.to_vec(), [0.0, 2.0, 0.0, 2.0].map(|re| Complex::new(re, 0.0)));
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn fft<T: Linear>(a: &Array<T>, n: Option<usize>, axis: isize) -> Result<Array<T::Complex>, NumError> {
    let (n, axis) = place(a, n, axis)?;
    full(a, n, axis, false, 0)
}

/// The way back from [`fft`]: `sum(x[k] * exp(2 pi i j k / n)) / n`.
pub fn ifft<T: Linear>(a: &Array<T>, n: Option<usize>, axis: isize) -> Result<Array<T::Complex>, NumError> {
    let (n, axis) = place(a, n, axis)?;
    full(a, n, axis, true, 0)
}

/// The transform of real numbers, without the half that mirrors the other: the first `n / 2 + 1` results of [`fft`].
///
/// ```
/// use brightkiln::num::{fft, Array};
/// let x = Array::from(vec![1.0, 2.0, 4.0]);
/// let y = fft::rfft(&x, None, -1)?;
/// assert_eq!(y.shape(), [2]);
/// // the length has to be said: 2 numbers also come from a length of 2
/// assert!(fft::irfft(&y, Some(3), -1)?.close(&x, 0.0, 1e-15)?.all());
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn rfft<T: Linear + Float>(a: &Array<T>, n: Option<usize>, axis: isize) -> Result<Array<T::Complex>, NumError> {
    let (n, axis) = place(a, n, axis)?;
    along(a, n, axis, Way::Real, 0, T::complex)
}

/// The way back from [`rfft`], to `n` real numbers: `2 (m - 1)` from `m`, if `n` is not given.
///
/// What cannot come from real numbers, an imaginary part of the first result or of the middle one, is left out.
pub fn irfft<T: Linear>(a: &Array<T>, n: Option<usize>, axis: isize) -> Result<Array<T::Real>, NumError> {
    let (m, axis) = place(a, None, axis)?;
    along(a, n.unwrap_or(m.saturating_sub(1).saturating_mul(2)), axis, Way::RealBack, 0, real::<T>)
}

fn real<T: Linear>(x: C) -> T::Real {
    T::Real::from_f64(x.re)
}

/// The axes of a transform in several dimensions, and the length for each.
fn places<T: Element>(
    a: &Array<T>,
    shape: Option<&[usize]>,
    axes: Option<&[isize]>,
) -> Result<Vec<(usize, usize)>, NumError> {
    let axes: Vec<usize> = match (axes, shape) {
        (Some(axes), _) => axes.iter().map(|&k| axis_of(k, a.ndim())).collect::<Result<_, _>>()?,
        (None, Some(s)) if s.len() > a.ndim() => {
            return Err(NumError::invalid(format!("{} lengths for an array of {} dimensions", s.len(), a.ndim())));
        }
        (None, s) => (a.ndim() - s.map_or(a.ndim(), <[usize]>::len)..a.ndim()).collect(),
    };
    if axes.iter().enumerate().any(|(i, k)| axes[..i].contains(k)) {
        return Err(NumError::invalid("an axis is given twice"));
    }
    if let Some(s) = shape.filter(|s| s.len() != axes.len()) {
        return Err(NumError::invalid(format!("{} lengths for {} axes", s.len(), axes.len())));
    }
    Ok(axes.iter().enumerate().map(|(i, &k)| (shape.map_or(a.shape()[k], |s| s[i]), k)).collect())
}

fn nothing() -> NumError {
    NumError::invalid("a transform needs an axis")
}

/// The transform along several axes, one after the other: all of them, if `axes` is `None`. `shape` has the length for each, as `n` in [`fft`].
///
/// ```
/// use brightkiln::num::{fft, Array};
/// let picture = Array::from_fn(&[4, 6], |i| (i[0] * i[1]) as f64)?;
/// let y = fft::fftn(&picture, None, None)?;
/// assert_eq!(y.get(&[0, 0]).unwrap().re, 90.0); // the sum
/// assert!(fft::ifftn(&y, None, None)?.re()?.close(&picture, 0.0, 1e-14)?.all());
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn fftn<T: Linear>(
    a: &Array<T>,
    shape: Option<&[usize]>,
    axes: Option<&[isize]>,
) -> Result<Array<T::Complex>, NumError> {
    let (&(n, axis), rest) = places(a, shape, axes)?.split_last().map(|(l, r)| (l, r.to_vec())).ok_or_else(nothing)?;
    others(full(a, n, axis, false, 0)?, &rest, false)
}

/// The way back from [`fftn`].
pub fn ifftn<T: Linear>(
    a: &Array<T>,
    shape: Option<&[usize]>,
    axes: Option<&[isize]>,
) -> Result<Array<T::Complex>, NumError> {
    let (&(n, axis), rest) = places(a, shape, axes)?.split_last().map(|(l, r)| (l, r.to_vec())).ok_or_else(nothing)?;
    others(full(a, n, axis, true, 0)?, &rest, true)
}

/// The transform of real numbers along several axes: [`rfft`] along the last of them, then [`fft`] along the others.
pub fn rfftn<T: Linear + Float>(
    a: &Array<T>,
    shape: Option<&[usize]>,
    axes: Option<&[isize]>,
) -> Result<Array<T::Complex>, NumError> {
    let (&(n, axis), rest) = places(a, shape, axes)?.split_last().map(|(l, r)| (l, r.to_vec())).ok_or_else(nothing)?;
    others(along(a, n, axis, Way::Real, 0, T::complex)?, &rest, false)
}

/// The way back from [`rfftn`], to real numbers. `shape` has the lengths of the result; without it, that of the last axis is `2 (m - 1)`.
pub fn irfftn<T: Linear>(
    a: &Array<T>,
    shape: Option<&[usize]>,
    axes: Option<&[isize]>,
) -> Result<Array<T::Real>, NumError> {
    let all = places(a, shape, axes)?;
    let (&(n, axis), rest) = all.split_last().ok_or_else(nothing)?;
    let n = if shape.is_some() { n } else { n.saturating_sub(1).saturating_mul(2) };
    let mut rest = rest.iter().rev();
    let Some(&(first, k)) = rest.next() else {
        return along(a, n, axis, Way::RealBack, 0, real::<T>);
    };
    let mut x = full(a, first, k, true, 0)?;
    for &(n, k) in rest {
        x = along(&x, n, k, Way::Back, 0, T::complex)?;
    }
    along(&x, n, axis, Way::RealBack, 0, real::<T>)
}

/// The rest of the axes, the last first.
fn others<T: Linear<Complex = T>>(mut x: Array<T>, rest: &[(usize, usize)], back: bool) -> Result<Array<T>, NumError> {
    for &(n, k) in rest.iter().rev() {
        x = along(&x, n, k, if back { Way::Back } else { Way::Full }, 0, T::complex)?;
    }
    Ok(x)
}

fn steps(n: usize, spacing: f64, k: impl Fn(usize) -> f64, m: usize) -> Result<Array<f64>, NumError> {
    if n == 0 || spacing.is_nan() || spacing == 0.0 {
        return Err(NumError::invalid("frequencies need a number of samples and a time between them"));
    }
    let all = n as f64 * spacing;
    count(&[m], size_of::<f64>())?;
    let mut v = room(m)?;
    v.extend((0..m).map(|i| k(i) / all));
    Array::new(&[m], v)
}

/// The frequency of each result of [`fft`], for samples `spacing` apart: from 0 up, then the negative ones from the lowest up.
///
/// ```
/// use brightkiln::num::fft::fftfreq;
/// assert_eq!(fftfreq(5, 0.1)?.to_vec(), [0.0, 2.0, 4.0, -4.0, -2.0]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn fftfreq(n: usize, spacing: f64) -> Result<Array<f64>, NumError> {
    steps(n, spacing, |i| if i < n.div_ceil(2) { i as f64 } else { -((n - i) as f64) }, n)
}

/// The frequency of each result of [`rfft`] of `n` numbers.
pub fn rfftfreq(n: usize, spacing: f64) -> Result<Array<f64>, NumError> {
    steps(n, spacing, |i| i as f64, n / 2 + 1)
}

/// Puts the frequency 0, which [`fft`] has first, in the middle of the axes: all of them, if `axes` is `None`.
///
/// ```
/// use brightkiln::num::fft::{fftfreq, fftshift};
/// assert_eq!(fftshift(&fftfreq(4, 0.25)?, None)?.to_vec(), [-2.0, -1.0, 0.0, 1.0]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn fftshift<T: Element>(a: &Array<T>, axes: Option<&[isize]>) -> Result<Array<T>, NumError> {
    places(a, None, axes)?.iter().try_fold(a.clone(), |a, &(n, k)| a.roll((n / 2) as isize, k as isize))
}

/// The way back from [`fftshift`].
pub fn ifftshift<T: Element>(a: &Array<T>, axes: Option<&[isize]>) -> Result<Array<T>, NumError> {
    places(a, None, axes)?.iter().try_fold(a.clone(), |a, &(n, k)| a.roll(-((n / 2) as isize), k as isize))
}

/// A length of `n` or a little more that transforms quickly: to fill a line up to, where that does no harm.
///
/// ```
/// assert_eq!(brightkiln::num::fft::fast_length(1021), 1024);
/// ```
pub fn fast_length(n: usize) -> usize {
    plan::quick(n.max(1))
}

#[cfg(test)]
mod tests;
