//! What the factorizations are made of: matrices of `f64` or complex `f64`, dot products, reflections and rotations.

use super::super::array::{count, room};
use super::super::element::{Complex, Field, Trouble};
use super::super::math::hypot;
use super::super::{Array, NumError};
use super::product::{fast, How, Job};
use super::Linear;
use std::mem::size_of;
use std::ops::{Add, Mul, Neg, Sub};

/// That an array is a square matrix.
pub(super) fn square<T: Linear>(a: &Array<T>) -> Result<&Array<T>, NumError> {
    match a.shape() {
        [m, n] if m == n => Ok(a),
        s => Err(super::not_square(s)),
    }
}

/// What factorizations are worked out in: `f64` or complex `f64`.
pub trait Work: Field + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Neg<Output = Self> {
    fn conj(self) -> Self;
    fn re(self) -> f64;
    fn im(self) -> f64;
    fn of(re: f64) -> Self;
    fn times(self, k: f64) -> Self;
    /// The square of its distance from 0.
    fn square(self) -> f64;
    fn abs(self) -> f64;
}

impl Work for f64 {
    #[inline(always)]
    fn conj(self) -> f64 {
        self
    }
    #[inline(always)]
    fn re(self) -> f64 {
        self
    }
    #[inline(always)]
    fn im(self) -> f64 {
        0.0
    }
    #[inline(always)]
    fn of(re: f64) -> f64 {
        re
    }
    #[inline(always)]
    fn times(self, k: f64) -> f64 {
        self * k
    }
    #[inline(always)]
    fn square(self) -> f64 {
        self * self
    }
    #[inline(always)]
    fn abs(self) -> f64 {
        self.abs()
    }
}

impl Work for Complex<f64> {
    #[inline(always)]
    fn conj(self) -> Self {
        Complex::new(self.re, -self.im)
    }
    #[inline(always)]
    fn re(self) -> f64 {
        self.re
    }
    #[inline(always)]
    fn im(self) -> f64 {
        self.im
    }
    #[inline(always)]
    fn of(re: f64) -> Self {
        Complex::new(re, 0.0)
    }
    #[inline(always)]
    fn times(self, k: f64) -> Self {
        Complex::new(self.re * k, self.im * k)
    }
    #[inline(always)]
    fn square(self) -> f64 {
        self.re * self.re + self.im * self.im
    }
    #[inline(always)]
    fn abs(self) -> f64 {
        hypot(self.re, self.im)
    }
}

/// The unit in the last place of 1.
pub(super) const EPS: f64 = f64::EPSILON;

/// `x` times 2 to the power `e`, for any `e` that two finite numbers can be apart.
#[inline(always)]
pub(in super::super) fn shift(x: f64, e: i32) -> f64 {
    let pow = |e: i32| f64::from_bits(((1023 + e.clamp(-1022, 1023)) as u64) << 52);
    let (a, b) = (e / 2, e - e / 2);
    x * pow(a) * pow(b)
}

/// The power of 2 in a number above 0: `2^e <= x < 2^(e + 1)`.
pub(in super::super) fn exponent(x: f64) -> i32 {
    let field = |x: f64| ((x.to_bits() >> 52) & 0x7FF) as i32 - 1023;
    if x < f64::MIN_POSITIVE {
        field(x * (1u64 << 60) as f64) - 60
    } else {
        field(x)
    }
}

/// A matrix, row after row.
#[derive(Clone, Debug)]
pub(super) struct Mat<W> {
    pub m: usize,
    pub n: usize,
    pub v: Vec<W>,
}

impl<W: Work> Mat<W> {
    pub fn zeros(m: usize, n: usize) -> Result<Mat<W>, NumError> {
        let size = count(&[m, n], size_of::<W>())?;
        let mut v = room(size)?;
        v.resize(size, W::default());
        Ok(Mat { m, n, v })
    }

    /// Ones from the top left.
    pub fn eye(m: usize, n: usize) -> Result<Mat<W>, NumError> {
        let mut a = Mat::zeros(m, n)?;
        for i in 0..m.min(n) {
            a.v[i * n + i] = W::one();
        }
        Ok(a)
    }

    /// The numbers of an array, times a power of 2 that takes the largest near 1; and that power, to undo it with. An error if one is infinite or NaN.
    pub fn read<T: Linear<Work = W>>(a: &Array<T>) -> Result<(Mat<W>, i32), NumError> {
        let (mut a, e) = Mat::plain(a)?;
        a.scale(-e);
        Ok((a, e))
    }

    /// The same, but scaled only if the largest number is near an end of its range: then small ones stay exact beside large ones.
    pub fn wide<T: Linear<Work = W>>(a: &Array<T>) -> Result<(Mat<W>, i32), NumError> {
        let (mut a, e) = Mat::plain(a)?;
        let e = if e > 900 {
            100
        } else if e < -900 {
            e
        } else {
            0
        };
        a.scale(-e);
        Ok((a, e))
    }

    /// The numbers of an array as they are, and the power of 2 in the largest.
    fn plain<T: Linear<Work = W>>(a: &Array<T>) -> Result<(Mat<W>, i32), NumError> {
        let &[m, n] = a.shape() else {
            return Err(NumError::invalid(format!("an array of shape {:?} is no matrix", a.shape())));
        };
        let mut v = room(a.len())?;
        v.extend(a.ordered()?.iter().map(|&x| x.up()));
        let a = Mat { m, n, v };
        let top = a.v.iter().fold(0.0f64, |t, x| t.max(x.re().abs()).max(x.im().abs()));
        // (`max` passes over NaN)
        if !top.is_finite() || a.v.iter().any(|x| x.re().is_nan() || x.im().is_nan()) {
            return Err(NumError::invalid("a number in the matrix is infinite or NaN"));
        }
        Ok((a, if top > 0.0 { exponent(top) } else { 0 }))
    }

    /// Times 2 to the power `e`.
    pub fn scale(&mut self, e: i32) {
        if e == 0 {
            return;
        }
        let (a, b) = (shift(1.0, e / 2), shift(1.0, e - e / 2));
        self.v.iter_mut().for_each(|x| *x = x.times(a).times(b));
    }

    pub fn write<T: Linear<Work = W>>(&self) -> Result<Array<T>, NumError> {
        let mut out = room(self.v.len())?;
        out.extend(self.v.iter().map(|&x| T::down(x)));
        Array::new(&[self.m, self.n], out)
    }

    #[inline(always)]
    pub fn at(&self, i: usize, j: usize) -> W {
        self.v[i * self.n + j]
    }

    #[inline(always)]
    pub fn put(&mut self, i: usize, j: usize, x: W) {
        self.v[i * self.n + j] = x;
    }

    #[inline(always)]
    pub fn row(&self, i: usize) -> &[W] {
        &self.v[i * self.n..][..self.n]
    }

    #[inline(always)]
    pub fn row_mut(&mut self, i: usize) -> &mut [W] {
        &mut self.v[i * self.n..][..self.n]
    }

    /// Row `i`, to change, and row `j` (another).
    #[inline(always)]
    pub fn two(&mut self, i: usize, j: usize) -> (&mut [W], &mut [W]) {
        let n = self.n;
        if i < j {
            let (a, b) = self.v.split_at_mut(j * n);
            (&mut a[i * n..][..n], &mut b[..n])
        } else {
            let (a, b) = self.v.split_at_mut(i * n);
            (&mut b[..n], &mut a[j * n..][..n])
        }
    }

    /// Rows and columns changed over, and the conjugate of each number.
    pub fn adjoint(&self) -> Result<Mat<W>, NumError> {
        let mut t = self.transposed()?;
        t.v.iter_mut().for_each(|x| *x = x.conj());
        Ok(t)
    }

    pub fn transposed(&self) -> Result<Mat<W>, NumError> {
        let mut t = Mat::zeros(self.n, self.m)?;
        if t.v.is_empty() {
            return Ok(t);
        }
        // (in squares, which stay in the processor's cache)
        for i0 in (0..self.m).step_by(32) {
            for j0 in (0..self.n).step_by(32) {
                for i in i0..(i0 + 32).min(self.m) {
                    for j in j0..(j0 + 32).min(self.n) {
                        t.v[j * self.m + i] = self.v[i * self.n + j];
                    }
                }
            }
        }
        Ok(t)
    }

    pub fn times(&self, o: &Mat<W>) -> Result<Mat<W>, NumError> {
        let mut out = Mat::zeros(self.m, o.n)?;
        multiply((self.m, self.n, o.n), (&self.v, self.n), (&o.v, o.n), (&mut out.v, o.n), false)?;
        Ok(out)
    }
}

/// `C + A B` or `C - A B`; of each matrix its numbers and how far apart its rows are.
pub(super) fn multiply<W: Work>(
    (m, k, n): (usize, usize, usize),
    (a, lda): (&[W], usize),
    (b, ldb): (&[W], usize),
    (c, ldc): (&mut [W], usize),
    minus: bool,
) -> Result<(), NumError> {
    if m == 0 || n == 0 || k == 0 {
        return Ok(());
    }
    W::product(&Job { m, k, n, a, lda, b, ldb, ldc, minus, how: How::default() }, c, &mut Trouble::default())
}

/// The sum of `a[i] * b[i]`, always added up in one order.
#[inline(always)]
pub(super) fn dot<W: Work>(a: &[W], b: &[W]) -> W {
    let mut s = [W::default(); 8];
    let (mut x, mut y) = (a.chunks_exact(8), b.chunks_exact(8));
    for (x, y) in x.by_ref().zip(y.by_ref()) {
        for ((s, &x), &y) in s.iter_mut().zip(x).zip(y) {
            *s = *s + x * y;
        }
    }
    let rest = x.remainder().iter().zip(y.remainder()).fold(W::default(), |s, (&x, &y)| s + x * y);
    ((s[0] + s[1]) + (s[2] + s[3])) + ((s[4] + s[5]) + (s[6] + s[7])) + rest
}

/// `y + k x`, into `y`.
#[inline(always)]
pub(super) fn add<W: Work>(y: &mut [W], k: W, x: &[W]) {
    y.iter_mut().zip(x).for_each(|(y, &x)| *y = *y + k * x);
}

/// The length of a vector whose numbers are at most about 1.
#[inline(always)]
fn squares<W: Work>(x: &[W]) -> f64 {
    let mut s = [0.0; 8];
    let mut parts = x.chunks_exact(8);
    for x in parts.by_ref() {
        s.iter_mut().zip(x).for_each(|(s, x)| *s += x.square());
    }
    let rest = parts.remainder().iter().fold(0.0, |s, x| s + x.square());
    ((s[0] + s[1]) + (s[2] + s[3])) + ((s[4] + s[5]) + (s[6] + s[7])) + rest
}

/// The length of any vector of finite numbers.
pub(super) fn length<W: Work>(x: &[W]) -> f64 {
    let s = squares(x);
    if s > 1e-280 && s < 1e280 {
        return s.sqrt();
    }
    let top = x.iter().fold(0.0f64, |t, x| t.max(x.re().abs()).max(x.im().abs()));
    if top == 0.0 || !top.is_finite() {
        return top;
    }
    let e = exponent(top);
    let square = |x: f64| shift(x, -e) * shift(x, -e);
    let s = x.iter().fold(0.0, |s, x| s + (square(x.re()) + square(x.im())));
    shift(s.sqrt(), e)
}

/// The reflection that turns `x` into a real number `beta` followed by zeros: `(I - conj(tau) v vᴴ) x = beta e₁`. `x` becomes `v`, whose first
/// number is 1.
pub(super) fn reflect<W: Work>(x: &mut [W]) -> (W, f64) {
    let Some((&first, rest)) = x.split_first() else { return (W::default(), 0.0) };
    let tail = length(rest);
    if tail == 0.0 && first.im() == 0.0 {
        x[0] = W::one();
        return (W::default(), first.re());
    }
    let size = hypot(first.abs(), tail);
    // numbers so small that their squares are lost are made larger first: neither `v` nor `tau` changes with that
    if size < 1e-140 {
        let e = exponent(size);
        x.iter_mut().for_each(|x| *x = x.times(shift(1.0, -e / 2)).times(shift(1.0, -e - -e / 2)));
        let (tau, beta) = reflect(x);
        return (tau, shift(beta, e));
    }
    let beta = -size.copysign(first.re());
    let tau = (W::of(beta) - first).times(1.0 / beta);
    let k = W::one() / (first - W::of(beta));
    x[0] = W::one();
    x[1..].iter_mut().for_each(|x| *x = *x * k);
    (tau, beta)
}

/// Takes `k v (vᴴ A)` from the rows of `A` that begin at `a`, `ld` apart and `n` long: with `k = conj(tau)` that is the reflection's effect.
#[inline(always)]
pub(super) fn reflect_rows<W: Work>(v: &[W], k: W, a: &mut [W], ld: usize, n: usize, w: &mut Vec<W>) {
    if n == 0 {
        return;
    }
    w.clear();
    w.resize(n, W::default());
    for (i, &v) in v.iter().enumerate() {
        add(w, v.conj(), &a[i * ld..][..n]);
    }
    for (i, &v) in v.iter().enumerate() {
        add(&mut a[i * ld..][..n], -(k * v), w);
    }
}

/// A product of reflections `H₁ H₂ ...`, each `I - tau v vᴴ`: an orthogonal (or unitary) matrix of `m` rows and columns. Vector `j` begins with `lead + j` zeros.
pub(super) struct Reflections<W> {
    pub m: usize,
    pub lead: usize,
    pub tau: Vec<W>,
    /// The vectors, one after the other, zeros included.
    pub v: Vec<W>,
}

/// How many reflections are applied at a time.
pub(super) const PANEL: usize = 32;

impl<W: Work> Reflections<W> {
    pub fn new(m: usize, lead: usize, most: usize) -> Result<Self, NumError> {
        Ok(Reflections { m, lead, tau: room(most)?, v: room(count(&[m, most], size_of::<W>())?)? })
    }

    pub fn push(&mut self, v: &[W], tau: W) {
        self.v.resize(self.v.len() + self.m - v.len(), W::default());
        self.v.extend_from_slice(v);
        self.tau.push(tau);
    }

    /// Turns the columns of `c` (`m` rows, `n` long and `ld` apart) by the whole matrix, or by its adjoint.
    pub fn apply(&self, c: &mut [W], ld: usize, n: usize, adjoint: bool) -> Result<(), NumError> {
        let blocks = (0..self.tau.len()).step_by(PANEL);
        if adjoint {
            blocks.into_iter().try_for_each(|j| self.block(j, c, ld, n, true))
        } else {
            blocks.rev().try_for_each(|j| self.block(j, c, ld, n, false))
        }
    }

    /// The reflections from `j` on, a panel of them: `I - V T Vᴴ` with a small triangle `T`.
    fn block(&self, j: usize, c: &mut [W], ld: usize, n: usize, adjoint: bool) -> Result<(), NumError> {
        let (b, top) = (PANEL.min(self.tau.len() - j), self.lead + j);
        let m = self.m - top;
        if n == 0 || m == 0 {
            return Ok(());
        }
        let vec = |i: usize| &self.v[(j + i) * self.m + top..][..m];
        let mut vh = Mat::zeros(b, m)?;
        for i in 0..b {
            vh.row_mut(i).iter_mut().zip(vec(i)).for_each(|(x, v)| *x = v.conj());
        }
        let mut t = Mat::<W>::zeros(b, b)?;
        for i in 0..b {
            let tau = self.tau[j + i];
            let with: Vec<W> = (0..i).map(|k| fast(false, || dot(vh.row(k), vec(i)))).collect();
            for k in 0..i {
                let s = dot(&t.row(k)[k..i], &with[k..]);
                t.put(k, i, -(tau * s));
            }
            t.put(i, i, tau);
        }
        if adjoint {
            t = t.adjoint()?;
        }
        let c = &mut c[top * ld..];
        let mut w = Mat::zeros(b, n)?;
        multiply((b, m, n), (&vh.v, m), (c, ld), (&mut w.v, n), false)?;
        let w = t.times(&w)?;
        let v = vh.adjoint()?;
        multiply((m, b, n), (&v.v, b), (&w.v, n), (c, ld), true)
    }

    /// The first `n` columns of the matrix.
    pub fn columns(&self, n: usize) -> Result<Mat<W>, NumError> {
        let mut q = Mat::eye(self.m, n)?;
        self.apply(&mut q.v, n, n, false)?;
        Ok(q)
    }
}

/// Turns pairs of neighbouring rows, one pair after the other: for each `(i, c, s)` row `i` becomes `c a + s b` and row `i + 1` `c b - s a`.
pub(super) fn rotate_rows(a: &mut Mat<f64>, turns: &[(usize, f64, f64)]) {
    // (a strip of all the rows at a time, which stays in the processor's cache)
    const STRIP: usize = 64;
    let n = a.n;
    fast(false, || {
        for left in (0..n).step_by(STRIP) {
            let w = STRIP.min(n - left);
            for &(i, c, s) in turns {
                let (x, y) = a.v[i * n + left..].split_at_mut(n);
                for (x, y) in x[..w].iter_mut().zip(&mut y[..w]) {
                    (*x, *y) = (c * *x + s * *y, c * *y - s * *x);
                }
            }
        }
    });
}
