//! Convolution and correlation: summed up as they are defined, or through Fourier transforms.

use super::super::array::ops::fine;
use super::super::element::{Number, Sealed, Trouble, Wide};
use super::super::linalg::fast;
use super::super::Slice;
use super::*;
use crate::ErrorKind;

/// Which part of a convolution is wanted.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    /// All of it: `n + m - 1` numbers, where the two overlap at all.
    #[default]
    Full,
    /// The middle, as long as the first array.
    Same,
    /// Where one lies within the other: `|n - m| + 1` numbers.
    Valid,
}

/// How a convolution is worked out.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Method {
    /// The one that is quicker for these sizes, as far as that gives the right result.
    #[default]
    Auto,
    /// Each product summed: every result is right to its own last digits, in a time that grows with the product of the sizes.
    Direct,
    /// Through Fourier transforms: right to the last digits of the largest results.
    Fft,
}

/// The convolution of two arrays with as many dimensions: result `k` is the sum of `a[j] * b[k - j]`.
///
/// It smooths, sharpens or echoes a signal, and it multiplies polynomials. Large ones go through Fourier transforms, which is exact for whole numbers
/// still, and right to the last digits of the largest results for others; [`convolve_with`] says which way. A whole number that does not fit its
/// type is an error: [`cast`](Array::cast) small types first.
///
/// ```
/// use brightkiln::num::{fft::{convolve, Mode}, Array};
/// // (1 + 2x) (3 + x + x^2)
/// let c = convolve(&Array::from(vec![1, 2]), &Array::from(vec![3, 1, 1]), Mode::Full)?;
/// assert_eq!(c.to_vec(), [3, 7, 3, 2]);
/// // the mean of each three neighbours
/// let x = Array::from(vec![0.0, 3.0, 0.0, 6.0, 0.0]);
/// let third = Array::from(vec![1.0 / 3.0; 3]);
/// assert_eq!(convolve(&x, &third, Mode::Valid)?.to_vec(), [1.0, 3.0, 2.0]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn convolve<T: Number>(a: &Array<T>, b: &Array<T>, mode: Mode) -> Result<Array<T>, NumError> {
    convolve_with(a, b, mode, Method::Auto)
}

/// [`convolve`], worked out as `method` says.
pub fn convolve_with<T: Number>(a: &Array<T>, b: &Array<T>, mode: Mode, method: Method) -> Result<Array<T>, NumError> {
    let (sa, sb) = (a.shape(), b.shape());
    if sa.len() != sb.len() {
        return Err(NumError::invalid(format!("a convolution of {} and {} dimensions", sa.len(), sb.len())));
    }
    if a.is_empty() || b.is_empty() {
        return Err(NumError::invalid("a convolution of no numbers"));
    }
    let pairs = || sa.iter().zip(sb);
    if mode == Mode::Valid && pairs().any(|(a, b)| a > b) && pairs().any(|(a, b)| a < b) {
        return Err(NumError::invalid(format!("neither of the shapes {sa:?} and {sb:?} lies within the other")));
    }
    // (both are at most isize::MAX)
    let shape: Vec<usize> = pairs().map(|(a, b)| a + b - 1).collect();
    let size = count(&shape, size_of::<C>())?;
    // (before a look at every number: a small array can be spread out over any shape)
    drop(room::<C>(size)?);
    let part: Vec<Slice> = pairs()
        .zip(&shape)
        .map(|((&a, &b), &all)| match mode {
            Mode::Full => (0, all),
            Mode::Same => ((all - a) / 2, a),
            Mode::Valid => (a.min(b) - 1, a.abs_diff(b) + 1),
        })
        .map(|(at, n)| (at as isize..(at + n) as isize).into())
        .collect();
    match method {
        Method::Direct => direct(a, b, &shape, size, &part),
        Method::Fft => through(a, b, &shape, &part)?
            .ok_or_else(|| NumError::new(ErrorKind::Limit, "whole numbers too large for a transform to be exact")),
        Method::Auto => {
            // (what each takes, in some unit: from trying many sizes)
            let slow = a.len() as f64 * b.len() as f64;
            let log = f64::from(usize::BITS - size.leading_zeros());
            let found = if slow > 2000.0 + 40.0 * size as f64 * log && finite(a) && finite(b) {
                through(a, b, &shape, &part)?
            } else {
                None
            };
            match found {
                Some(c) => Ok(c),
                None => direct(a, b, &shape, size, &part),
            }
        }
    }
}

/// How alike two arrays are at each place of `b` along `a`: result `k` is the sum of `a[j + k] * b[j]` (for complex numbers, `b`'s with the
/// imaginary part's sign turned round), from the first `k` at which they overlap.
///
/// That is the convolution of `a` and `b` turned round, and what [`convolve`] says of sizes and of whole numbers goes for this too.
///
/// ```
/// use brightkiln::num::{fft::{correlate, Mode}, Array};
/// let signal = Array::from(vec![0, 0, 1, 2, 1, 0]);
/// let found = correlate(&signal, &Array::from(vec![1, 2, 1]), Mode::Valid)?;
/// assert_eq!(found.to_vec(), [1, 4, 6, 4]);
/// assert_eq!(found.argmax()?, 2); // that is where the pattern is
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn correlate<T: Number>(a: &Array<T>, b: &Array<T>, mode: Mode) -> Result<Array<T>, NumError> {
    correlate_with(a, b, mode, Method::Auto)
}

/// [`correlate`], worked out as `method` says.
pub fn correlate_with<T: Number>(a: &Array<T>, b: &Array<T>, mode: Mode, method: Method) -> Result<Array<T>, NumError> {
    let mut b = (0..b.ndim()).try_fold(b.clone(), |b, k| b.flip(k as isize))?;
    if T::dtype().is_complex() {
        b = b.map(|x| match x.wide() {
            Wide::Complex(re, im) => T::from_wide_clamped(Wide::Complex(re, -im)),
            _ => x,
        })?;
    }
    convolve_with(a, &b, mode, method)
}

fn parts<T: Number>(x: T) -> C {
    match x.wide() {
        Wide::Int(v) => C::new(v as f64, 0.0),
        Wide::Real(v) => C::new(v, 0.0),
        Wide::Complex(re, im) => C::new(re, im),
    }
}

fn finite<T: Number>(a: &Array<T>) -> bool {
    a.iter().map(parts).all(|x| x.re.is_finite() && x.im.is_finite())
}

/// `out[i + j] += a[i] * b[j]`
#[inline(always)]
fn line<S: Number>(a: &[S], b: &[S], out: &mut [S], t: &mut Trouble) {
    let (a, b) = if a.len() < b.len() { (b, a) } else { (a, b) };
    let mut trouble = *t;
    // (in pieces that stay in the nearest cache)
    for (i, a) in a.chunks(1024).enumerate() {
        for (j, &b) in b.iter().enumerate() {
            let out = &mut out[i * 1024 + j..][..a.len()];
            out.iter_mut().zip(a).for_each(|(o, &a)| *o = o.add_or(a.mul_or(b, &mut trouble), &mut trouble));
        }
    }
    *t = trouble;
}

fn direct<T: Number>(
    a: &Array<T>,
    b: &Array<T>,
    shape: &[usize],
    size: usize,
    part: &[Slice],
) -> Result<Array<T>, NumError> {
    let wide = |a: &Array<T>| a.map(T::to_sum)?.compact();
    let (wa, wb) = (wide(a)?, wide(b)?);
    let (va, vb) = (wa.ordered()?, wb.ordered()?);
    let last = |a: &Array<T>| a.shape().last().copied().unwrap_or(1);
    let (na, nb, n) = (last(a), last(b), shape.last().copied().unwrap_or(1));
    let mut out = room(size)?;
    out.resize(size, <T::Sum>::default());
    // where each line of `a` and of `b` goes: the lines of `out` are numbered as those of an array of its shape
    let starts = |s: &[usize], lines: usize| -> Result<Vec<usize>, NumError> {
        let mut v = room(lines)?;
        v.extend((0..lines).map(|mut i| {
            let (mut at, mut step) = (0, 1);
            for (&d, &all) in s.iter().zip(shape).rev().skip(1) {
                at += i % d * step;
                i /= d;
                step *= all;
            }
            at * n
        }));
        Ok(v)
    };
    let (la, lb) = (starts(a.shape(), va.len() / na)?, starts(b.shape(), vb.len() / nb)?);
    let mut t = Trouble::default();
    fast(false, || {
        for (a, &at) in va.chunks_exact(na).zip(&la) {
            for (b, &more) in vb.chunks_exact(nb).zip(&lb) {
                line(a, b, &mut out[at + more..][..n], &mut t);
            }
        }
    });
    fine::<T>(t, "a convolution")?;
    finish(&Array::new(shape, out)?, part, |x: T::Sum| x.wide())
}

/// `part` of the convolution through transforms; `None` for whole numbers so large that rounding might show.
fn through<T: Number>(
    a: &Array<T>,
    b: &Array<T>,
    shape: &[usize],
    part: &[Slice],
) -> Result<Option<Array<T>>, NumError> {
    let ty = T::dtype();
    let largest = |a: &Array<T>| a.iter().map(parts).fold(0.0f64, |t, x| t.max(x.re.abs()).max(x.im.abs()));
    if ty.is_integer() {
        let length = |a: &Array<T>| a.iter().map(parts).map(|x| x.re * x.re).sum::<f64>().sqrt();
        // The error of a result is below a few last digits for each doubling of the size, of the product of the two lengths; it has to stay
        // well under a half. (No result, nor any number in the two arrays, is over that product.)
        let doublings = shape.iter().map(|&n| f64::from(usize::BITS - n.leading_zeros()) + 1.0).sum::<f64>();
        if length(a) * length(b) * doublings * 32.0 * f64::EPSILON > 0.25 {
            return Ok(None);
        }
    }
    // (so that no product goes over the end of the range on the way)
    let scale = |a: &Array<T>| match largest(a) {
        x if x > 0.0 && x.is_finite() && !ty.is_integer() => exponent(x),
        _ => 0,
    };
    let (ea, eb) = (scale(a), scale(b));
    let scaled = |x: T, e: i32| {
        let x = parts(x);
        if e == 0 {
            x
        } else {
            C::new(shift(x.re, -e), shift(x.im, -e))
        }
    };
    if shape.is_empty() {
        return direct(a, b, shape, 1, part).map(Some);
    }
    let long: Vec<usize> = shape.iter().map(|&n| fast_length(n)).collect();
    count(&long, size_of::<C>())?;
    let fits = |x: Array<f64>| finish(&x, part, |v| Wide::Real(shift_by(v, ea + eb)));
    if !ty.is_complex() {
        let forward = |a: &Array<T>, e: i32| rfftn(&a.map(|x| scaled(x, e).re)?, Some(&long), None);
        let (x, y) = (forward(a, ea)?, forward(b, eb)?);
        return fits(irfftn(&x.mul(&y)?, Some(&long), None)?).map(Some);
    }
    let forward = |a: &Array<T>, e: i32| fftn(&a.map(|x| scaled(x, e))?, Some(&long), None);
    let (x, y) = (forward(a, ea)?, forward(b, eb)?);
    let z = ifftn(&x.mul(&y)?, Some(&long), None)?;
    finish(&z, part, |v| Wide::Complex(shift_by(v.re, ea + eb), shift_by(v.im, ea + eb))).map(Some)
}

fn shift_by(x: f64, e: i32) -> f64 {
    if e == 0 {
        x
    } else {
        shift(x, e)
    }
}

/// The part of `x` that is wanted, in the type of the result.
fn finish<T: Number, U: Element>(x: &Array<U>, part: &[Slice], wide: impl Fn(U) -> Wide) -> Result<Array<T>, NumError> {
    let mut fits = true;
    let whole = T::dtype().is_integer();
    let out = x.slice(part)?.map(|v| {
        let v = match wide(v) {
            Wide::Real(v) if whole => Wide::Real(v.round()),
            v => v,
        };
        T::from_wide(v).unwrap_or_else(|| {
            fits = false;
            T::default()
        })
    })?;
    if fits {
        Ok(out)
    } else {
        Err(NumError::new(ErrorKind::Limit, format!("a convolution: a result does not fit in {}", T::dtype())))
    }
}
