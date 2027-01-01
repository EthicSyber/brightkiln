//! Linear algebra: solving, factorizations, eigenvalues and singular values of matrices, which are [`Array`]s of two dimensions. Products are
//! [`Array::matmul`], and small vectors and matrices for geometry [`Vec3`](super::Vec3), [`Mat4`](super::Mat4) and their relatives.
//!
//! Names and conventions are those of `numpy.linalg`. Everything takes `f32`, `f64` and [`Complex`] numbers of both ([`Linear`]), and all of it is worked out
//! in `f64`, for `f32` too. Results are the same bits on every system. An array of another shape, or one with an infinite number or NaN in it,
//! is an error.
//!
//! What fits which matrix:
//!
//! | | |
//! |---|---|
//! | `A x = b`, once | [`solve`] |
//! | the same `A` with one `b` after another | [`lu`], then [`Lu::solve`] |
//! | more equations than unknowns, or singular | [`lstsq`] |
//! | symmetric (or Hermitian) | [`eigh`], [`cholesky`] |
//! | any square one | [`eig`] |
//! | any at all | [`svd`], [`qr`], [`rank`], [`pinv`] |
//!
//! ```
//! use brightkiln::num::{linalg, Array};
//!
//! // 2x + y = 5, x + 3y = 10
//! let a = Array::new(&[2, 2], vec![2.0, 1.0, 1.0, 3.0])?;
//! let x = linalg::solve(&a, &Array::from(vec![5.0, 10.0]))?;
//! assert_eq!(x.to_vec(), [1.0, 3.0]);
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```
//!
//! **How exact.** Factors multiplied back give the matrix to within a few units in the last place of its largest numbers. How much of that
//! reaches a solution depends on the matrix: with a condition number ([`cond`]) of 10⁶, six digits are lost.

mod eig;
mod eigh;
mod lu;
mod mat;
pub(super) mod product;
mod svd;

use super::array::ops::{both, fine};
use super::array::{count, room};
use super::element::{Complex, Element, Field, Float, Number, Trouble};
use super::{Array, NumError};
use eig::Triangular;
pub(super) use lu::{determinant, log, swaps, unsure};
pub(super) use mat::Work;
pub(super) use mat::{exponent, shift};
use mat::{square, Mat};
use product::Job;
pub(super) use product::{fast, How};
use std::mem::size_of;

/// The numbers that linear algebra works with: `f32`, `f64`, and [`Complex`] numbers of either.
pub trait Linear: Field {
    /// The type of lengths and sizes: `f32` or `f64`.
    type Real: Float;
    /// The type of eigenvalues: the complex numbers of that precision.
    type Complex: Linear<Real = Self::Real, Complex = Self::Complex>;
    #[doc(hidden)]
    const REAL: bool;
    /// As a complex number.
    #[doc(hidden)]
    fn parts(self) -> Complex<f64>;
    #[doc(hidden)]
    type Work: Triangular;
    #[doc(hidden)]
    const EPS: f64;
    #[doc(hidden)]
    fn up(self) -> Self::Work;
    #[doc(hidden)]
    fn down(x: Self::Work) -> Self;
    #[doc(hidden)]
    fn complex(x: Complex<f64>) -> Self::Complex;
}

macro_rules! linear {
    ($($t:ident)*) => {$(
        impl Linear for $t {
            type Real = $t;
            type Complex = Complex<$t>;
            type Work = f64;
            const REAL: bool = true;
            #[inline(always)]
            fn parts(self) -> Complex<f64> {
                Complex::new(self.into(), 0.0)
            }
            const EPS: f64 = $t::EPSILON as f64;
            #[inline(always)]
            fn up(self) -> f64 {
                self.into()
            }
            #[inline(always)]
            fn down(x: f64) -> $t {
                x as $t
            }
            fn complex(x: Complex<f64>) -> Complex<$t> {
                Complex::new(x.re as $t, x.im as $t)
            }
        }
        impl Linear for Complex<$t> {
            type Real = $t;
            type Complex = Complex<$t>;
            type Work = Complex<f64>;
            const REAL: bool = false;
            #[inline(always)]
            fn parts(self) -> Complex<f64> {
                self.up()
            }
            const EPS: f64 = $t::EPSILON as f64;
            #[inline(always)]
            fn up(self) -> Complex<f64> {
                Complex::new(self.re.into(), self.im.into())
            }
            #[inline(always)]
            fn down(x: Complex<f64>) -> Self {
                Complex::new(x.re as $t, x.im as $t)
            }
            fn complex(x: Complex<f64>) -> Self {
                Self::down(x)
            }
        }
    )*};
}
linear!(f32 f64);

impl<T: Number> Array<T> {
    /// The matrix product: each row of this array times each column of the other, summed up. (NumPy's `@`.)
    ///
    /// A list counts as one row here and as one column in the other array, and that axis is not in the result; two lists give one number. With more
    /// than two dimensions the last two are matrices, and the others are matched as in any operation. A whole number that does not fit is an error.
    ///
    /// Large products use all processor cores, and the result is the same bits with any number of them.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::new(&[2, 2], vec![1, 2, 3, 4])?;
    /// assert_eq!(a.matmul(&Array::from(vec![1, 1]))?.to_vec(), [3, 7]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn matmul(&self, o: &Array<T>) -> Result<Array<T>, NumError> {
        self.matmul_how(o, How::default())
    }

    pub(crate) fn matmul_how(&self, o: &Array<T>, how: How) -> Result<Array<T>, NumError> {
        let bad =
            || NumError::invalid(format!("the shapes {:?} and {:?} have no matrix product", self.shape(), o.shape()));
        let (row, column) = (self.ndim() == 1, o.ndim() == 1);
        if self.ndim() == 0 || o.ndim() == 0 {
            return Err(bad());
        }
        let a = if row { self.insert_axis(0)? } else { self.clone() };
        let b = if column { o.insert_axis(1)? } else { o.clone() };
        let ((sa, a2), (sb, b2)) = (a.shape().split_at(a.ndim() - 2), b.shape().split_at(b.ndim() - 2));
        let ([m, k], [k2, n]) = ([a2[0], a2[1]], [b2[0], b2[1]]);
        if k != k2 {
            return Err(bad());
        }
        let stack = both(sa, sb).map_err(|_| bad())?;
        let with = |last: &[usize]| [&stack[..], last].concat();
        let shape = with(&[m, n]);
        let size = count(&shape, size_of::<T>())?;
        let mut out = room(size)?;
        out.resize(size, T::default());
        let mut trouble = Trouble::default();
        if !out.is_empty() && k > 0 {
            count(&with(&[m, k]), 1)?;
            let (a, b) = (a.broadcast_to(&with(&[m, k]))?, b.broadcast_to(&with(&[k, n]))?);
            let (a, b) = (a.ordered()?, b.ordered()?);
            for ((a, b), c) in a.chunks_exact(m * k).zip(b.chunks_exact(k * n)).zip(out.chunks_exact_mut(m * n)) {
                T::product(&Job { m, k, n, a, lda: k, b, ldb: n, ldc: n, minus: false, how }, c, &mut trouble)?;
            }
        }
        fine::<T>(trouble, "matmul")?;
        let mut shape = stack;
        if !row {
            shape.push(m);
        }
        if !column {
            shape.push(n);
        }
        Array::new(&shape, out)
    }
}

impl<T: Number> Array<T> {
    /// The product of each element of this array with each of the other: a table with a row for each element here. Both are taken as lists.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let table = Array::from(vec![1, 2, 3]).outer(&Array::from(vec![1, 10]))?;
    /// assert_eq!(table, Array::new(&[3, 2], vec![1, 10, 2, 20, 3, 30])?);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn outer(&self, o: &Array<T>) -> Result<Array<T>, NumError> {
        self.flatten()?.insert_axis(1)?.mul(&o.flatten()?)
    }

    /// The sum of the numbers from the top left to the bottom right of a matrix.
    pub fn trace(&self) -> Result<T::Sum, NumError> {
        self.diagonal(0)?.sum()
    }

    /// A square matrix times itself, `n` times over; for `n` = 0 ones on the diagonal.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let step = Array::new(&[2, 2], vec![1u64, 1, 1, 0])?;
    /// assert_eq!(step.matrix_power(50)?.get(&[0, 1]), Some(12_586_269_025)); // the 50th Fibonacci number
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn matrix_power(&self, mut n: u32) -> Result<Array<T>, NumError> {
        let &[rows, columns] = self.shape() else { return Err(not_square(self.shape())) };
        if rows != columns {
            return Err(not_square(self.shape()));
        }
        let mut out: Option<Array<T>> = None;
        let mut square = self.clone();
        loop {
            if n & 1 == 1 {
                out = Some(match out {
                    Some(o) => o.matmul(&square)?,
                    None => square.clone(),
                });
            }
            n >>= 1;
            if n == 0 {
                return out.map_or_else(|| Array::eye(rows), Ok);
            }
            square = square.matmul(&square)?;
        }
    }
}

fn not_square(shape: &[usize]) -> NumError {
    NumError::invalid(format!("an array of shape {shape:?} is no square matrix"))
}

fn real<T: Linear>(v: Vec<f64>, e: i32) -> Array<T::Real> {
    Array::from(v.into_iter().map(|x| T::Real::from_f64(shift(x, e))).collect::<Vec<_>>())
}

fn complex<T: Linear>(v: Vec<Complex<f64>>, e: i32) -> Vec<T::Complex> {
    v.into_iter().map(|x| T::complex(Complex::new(shift(x.re, e), shift(x.im, e)))).collect()
}

/// The right side of equations: its numbers as columns, their power of 2, and whether it was a list.
fn right<T: Linear>(b: &Array<T>, rows: usize) -> Result<(Mat<T::Work>, i32, bool), NumError> {
    let list = b.ndim() == 1;
    if b.shape().first() != Some(&rows) || b.ndim() > 2 {
        return Err(NumError::invalid(format!(
            "a right side of shape {:?} does not fit a matrix of {rows} rows",
            b.shape()
        )));
    }
    let (m, e) = if list { Mat::wide(&b.insert_axis(1)?)? } else { Mat::wide(b)? };
    Ok((m, e, list))
}

fn written<T: Linear>(x: &Mat<T::Work>, list: bool) -> Result<Array<T>, NumError> {
    let x = x.write()?;
    if list {
        x.remove_axis(1)
    } else {
        Ok(x)
    }
}

/// A square matrix taken apart into two triangles, by [`lu`]: `A = P L U`.
#[derive(Clone, Debug)]
pub struct Lu<T: Linear> {
    /// `U`, with `L` less its ones below.
    both: Mat<T::Work>,
    order: Vec<usize>,
    scale: i32,
    singular: bool,
}

/// Takes a square matrix apart into triangles, by elimination with the largest number of each column as its pivot. With the result, equations
/// with this matrix are quick to solve, one right side after another.
///
/// ```
/// use brightkiln::num::{linalg, Array};
/// let a = Array::new(&[2, 2], vec![1.0, 2.0, 4.0, 4.0])?;
/// let lu = linalg::lu(&a)?;
/// assert_eq!((lu.det(), lu.order()), (-4.0, vec![1, 0]));
/// assert_eq!(lu.lower()?.matmul(&lu.upper()?)?, a.take(&lu.order(), 0)?);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn lu<T: Linear>(a: &Array<T>) -> Result<Lu<T>, NumError> {
    let (m, scale) = Mat::wide(square(a)?)?;
    let mut both = m.clone();
    let order = lu::factor(&mut both)?;
    let singular = lu::singular(&m, &both, &order)?;
    Ok(Lu { both, order, scale, singular })
}

impl<T: Linear> Lu<T> {
    /// The lower triangle, with ones on its diagonal.
    pub fn lower(&self) -> Result<Array<T>, NumError> {
        let mut l = self.both.clone();
        for i in 0..l.m {
            l.row_mut(i)[i..].iter_mut().for_each(|x| *x = T::Work::default());
            l.put(i, i, T::Work::one());
        }
        l.write()
    }

    /// The upper triangle.
    pub fn upper(&self) -> Result<Array<T>, NumError> {
        let mut u = self.both.clone();
        (0..u.m).for_each(|i| u.row_mut(i)[..i].iter_mut().for_each(|x| *x = T::Work::default()));
        u.scale(self.scale);
        u.write()
    }

    /// Which row of the matrix each row of `L U` is.
    pub fn order(&self) -> Vec<i64> {
        self.order.iter().map(|&i| i as i64).collect()
    }

    /// Is the matrix singular, or so nearly that the digits it is given with do not say what a solution is?
    pub fn is_singular(&self) -> bool {
        self.singular
    }

    /// The solution of `A x = b`, for a list `b` or for each column of a matrix. An error if the matrix [is singular](Lu::is_singular).
    pub fn solve(&self, b: &Array<T>) -> Result<Array<T>, NumError> {
        if self.singular {
            return Err(NumError::invalid("the matrix is singular, or too nearly so for a solution to mean anything"));
        }
        let (b, e, list) = right(b, self.both.n)?;
        let mut x = Mat::zeros(b.m, b.n)?;
        self.order.iter().enumerate().for_each(|(i, &from)| x.row_mut(i).copy_from_slice(b.row(from)));
        lu::triangle(&self.both, true, true, &mut x.v, b.n)?;
        lu::triangle(&self.both, false, false, &mut x.v, b.n)?;
        x.scale(e - self.scale);
        written(&x, list)
    }

    fn product(&self) -> (T::Work, i64) {
        let (d, e) = lu::determinant((0..self.both.n).map(|i| self.both.at(i, i)));
        (if d != T::Work::default() && lu::swaps(&self.order) { -d } else { d }, e)
    }

    /// The determinant: infinite if it is too large for the type, and 0 if it is too small.
    pub fn det(&self) -> T {
        let (d, e) = self.product();
        let e = (e + i64::from(self.scale) * self.both.n as i64).clamp(-2500, 2500) as i32;
        // (in steps that `shift` has)
        T::down(
            d.times(shift(1.0, e / 4))
                .times(shift(1.0, e / 4))
                .times(shift(1.0, e / 4))
                .times(shift(1.0, e - e / 4 * 3)),
        )
    }

    /// The determinant as its sign (for complex numbers, a number at distance 1 from 0) and the natural logarithm of its size, which stay in range for matrices
    /// of any size. For a determinant of 0 they are 0 and minus infinity.
    pub fn ln_det(&self) -> (T, f64) {
        let (d, e) = self.product();
        let size = d.abs();
        if size == 0.0 {
            return (T::default(), f64::NEG_INFINITY);
        }
        (T::down(d.times(1.0 / size)), lu::log(size, e + i64::from(self.scale) * self.both.n as i64))
    }
}

/// The solution of `A x = b`, for a list `b` or for each column of a matrix.
///
/// A matrix that is singular, or so nearly that its last digits decide what the solution is, is an error. (NumPy gives numbers for the second kind, and they mean
/// nothing.) [`lstsq`] solves those too, in its way.
pub fn solve<T: Linear>(a: &Array<T>, b: &Array<T>) -> Result<Array<T>, NumError> {
    lu(a)?.solve(b)
}

/// The inverse of a square matrix; an error if it has none, as with [`solve`], which is the better way to `A⁻¹ b`.
pub fn inv<T: Linear>(a: &Array<T>) -> Result<Array<T>, NumError> {
    let lu = lu(a)?;
    lu.solve(&Array::eye(lu.both.n)?)
}

/// The determinant of a square matrix.
pub fn det<T: Linear>(a: &Array<T>) -> Result<T, NumError> {
    Ok(lu(a)?.det())
}

/// `L` in `A = L Lᴴ`, a lower triangle, for a symmetric (or Hermitian) matrix whose eigenvalues are all above 0; an error if they are not. Reads only the
/// lower triangle of `a`.
///
/// ```
/// use brightkiln::num::{linalg, Array};
/// let a = Array::new(&[2, 2], vec![4.0, 2.0, 2.0, 10.0])?;
/// assert_eq!(linalg::cholesky(&a)?.to_vec(), [2.0, 0.0, 1.0, 3.0]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn cholesky<T: Linear>(a: &Array<T>) -> Result<Array<T>, NumError> {
    let (mut m, mut e) = Mat::read(square(a)?)?;
    if e % 2 != 0 {
        m.scale(1);
        e -= 1;
    }
    let Some(mut l) = lu::cholesky(&m)? else {
        return Err(NumError::invalid("the matrix has an eigenvalue that is 0 or less"));
    };
    l.scale(e / 2);
    l.write()
}

/// `A = Q R`: `Q` with columns of length 1 at right angles to each other, and `R` an upper triangle. For `m` rows and `n` columns `Q` has as many columns as
/// the smaller of the two, or with `full` it is a square matrix of `m`.
pub fn qr<T: Linear>(a: &Array<T>, full: bool) -> Result<(Array<T>, Array<T>), NumError> {
    let (mut m, e) = Mat::read(a)?;
    let q = lu::qr(&mut m)?;
    let k = if full { m.m } else { m.m.min(m.n) };
    m.v.truncate(k * m.n);
    m.m = k;
    m.scale(e);
    Ok((q.columns(k)?.write()?, m.write()?))
}

/// What [`svd`] gives.
#[derive(Clone, Debug)]
pub struct Svd<T: Linear> {
    /// Columns of length 1 at right angles to each other.
    pub u: Array<T>,
    /// The singular values, largest first; none is below 0.
    pub s: Array<T::Real>,
    /// Rows of length 1 at right angles to each other (NumPy's `Vh`).
    pub vt: Array<T>,
}

type Parts<W> = (Vec<f64>, Option<(Mat<W>, Mat<W>)>, i32);

fn values_of<T: Linear>(a: &Array<T>, vectors: bool, full: bool) -> Result<Parts<T::Work>, NumError> {
    let (m, e) = Mat::read(a)?;
    if m.m >= m.n {
        let (s, with) = svd::tall(m, vectors, full)?;
        return Ok((s, with, e));
    }
    let (s, with) = svd::tall(m.adjoint()?, vectors, full)?;
    let with = match with {
        Some((u, vt)) => Some((vt.adjoint()?, u.adjoint()?)),
        None => None,
    };
    Ok((s, with, e))
}

/// The singular value decomposition of any matrix, `A = U S Vᴴ` with a diagonal `S`. With `full`, `U` and `Vᴴ` are square; else they have a column and a row
/// for each singular value, of which there are as many as the smaller side of the matrix.
///
/// ```
/// use brightkiln::num::{linalg, Array};
/// let a = Array::new(&[2, 3], vec![3.0, 0.0, 0.0, 0.0, 0.0, 2.0])?;
/// let svd = linalg::svd(&a, false)?;
/// assert_eq!(svd.s.to_vec(), [3.0, 2.0]);
/// assert_eq!(svd.u.mul(&svd.s)?.matmul(&svd.vt)?, a);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn svd<T: Linear>(a: &Array<T>, full: bool) -> Result<Svd<T>, NumError> {
    let (s, with, e) = values_of(a, true, full)?;
    let Some((u, vt)) = with else { return Err(eigh::no_end("singular values")) };
    Ok(Svd { u: u.write()?, s: real::<T>(s, e), vt: vt.write()? })
}

/// The singular values alone, largest first, which takes less time.
pub fn svdvals<T: Linear>(a: &Array<T>) -> Result<Array<T::Real>, NumError> {
    let (s, _, e) = values_of(a, false, false)?;
    Ok(real::<T>(s, e))
}

/// Singular values up to this part of the largest count as 0, unless the call says otherwise.
fn cutoff<T: Linear>(cut: Option<f64>, m: usize, n: usize) -> f64 {
    cut.unwrap_or(T::EPS * m.max(n) as f64)
}

/// How many rows (or columns) of a matrix are independent of each other: how many singular values are above `cut` times the largest. `None` is NumPy's
/// choice: the type's precision times the longer side.
pub fn rank<T: Linear>(a: &Array<T>, cut: Option<f64>) -> Result<usize, NumError> {
    let (s, ..) = values_of(a, false, false)?;
    let cut = cutoff::<T>(cut, a.shape()[0], a.shape()[1]);
    let least = s.first().map_or(0.0, |s| s * cut);
    Ok(s.iter().filter(|&&s| s > least).count())
}

/// The condition number: the largest singular value divided by the smallest, infinite for a singular matrix. About how many times larger the relative error of a
/// solution can be than that of the numbers in the matrix.
pub fn cond<T: Linear>(a: &Array<T>) -> Result<f64, NumError> {
    let (s, ..) = values_of(a, false, false)?;
    match (s.first(), s.last()) {
        (Some(&top), Some(&least)) => Ok(if least == 0.0 { f64::INFINITY } else { top / least }),
        _ => Err(NumError::invalid("an empty matrix has no condition number")),
    }
}

/// What [`lstsq`] gives.
#[derive(Clone, Debug)]
pub struct Lstsq<T: Linear> {
    /// The solution: a list, or a column for each of the right side.
    pub x: Array<T>,
    /// For each column of the right side, the sum of the squares of what is left, `b - A x`.
    pub residuals: Array<T::Real>,
    /// How many singular values were taken as more than 0.
    pub rank: usize,
    /// The singular values of the matrix.
    pub s: Array<T::Real>,
}

/// The `x` for which `A x` is nearest to `b`: the sum of the squares of what is left is the least there can be. If more than one `x` does that, the shortest. For a list `b` or for each column of
/// a matrix. `cut` is as in [`rank`].
///
/// ```
/// use brightkiln::num::{linalg, Array};
/// // the line nearest to the points (0, 1), (1, 3), (2, 5), (3, 7.4)
/// let a = Array::new(&[4, 2], vec![0.0, 1.0, 1.0, 1.0, 2.0, 1.0, 3.0, 1.0])?;
/// let fit = linalg::lstsq(&a, &Array::from(vec![1.0, 3.0, 5.0, 7.4]), None)?;
/// let want = Array::from(vec![2.12, 0.92]);
/// assert!(fit.x.close(&want, 0.0, 1e-12)?.all());
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn lstsq<T: Linear>(a: &Array<T>, b: &Array<T>, cut: Option<f64>) -> Result<Lstsq<T>, NumError> {
    let (s, with, e) = values_of(a, true, false)?;
    let (m, n) = (a.shape()[0], a.shape()[1]);
    let Some((u, vt)) = with else { return Err(eigh::no_end("singular values")) };
    let (b, up, list) = right(b, m)?;
    let mut c = u.adjoint()?.times(&b)?;
    let least = s.first().map_or(0.0, |s| s * cutoff::<T>(cut, m, n));
    let rank = s.iter().filter(|&&s| s > least).count();
    for (i, &s) in s.iter().enumerate() {
        let k = if i < rank { 1.0 / s } else { 0.0 };
        c.row_mut(i).iter_mut().for_each(|x| *x = x.times(k));
    }
    let mut x = vt.adjoint()?.times(&c)?;
    // (from the matrix itself, scaled as the factors are)
    let (scaled, _) = Mat::read(a)?;
    let mut rest = b;
    mat::multiply((m, n, rest.n), (&scaled.v, n), (&x.v, x.n), (&mut rest.v, x.n), true)?;
    let columns = rest.transposed()?;
    let residuals = (0..columns.m).map(|i| mat::length(columns.row(i))).map(|r| r * r).collect();
    x.scale(up - e);
    Ok(Lstsq { x: written(&x, list)?, residuals: real::<T>(residuals, 2 * up), rank, s: real::<T>(s, e) })
}

/// The pseudo-inverse of any matrix (Moore and Penrose's): the inverse where there is one, and else what [`lstsq`] multiplies right sides by.
/// `cut` is as in [`rank`].
pub fn pinv<T: Linear>(a: &Array<T>, cut: Option<f64>) -> Result<Array<T>, NumError> {
    let m = a.shape().first().copied().unwrap_or(0);
    Ok(lstsq(a, &Array::eye(m)?, cut)?.x)
}

/// The eigenvalues of a symmetric (or Hermitian) matrix, smallest first, and a column for each in the second array: vectors of length 1 at right angles to
/// each other, which the matrix makes longer by that value and does not turn. Reads only the lower triangle of `a`.
///
/// ```
/// use brightkiln::num::{linalg, Array};
/// let a = Array::new(&[2, 2], vec![2.0, 1.0, 1.0, 2.0])?;
/// let (values, vectors) = linalg::eigh(&a)?;
/// assert!(values.close(&Array::from(vec![1.0, 3.0]), 1e-14, 0.0)?.all());
/// assert!(a.matmul(&vectors)?.close(&vectors.mul(&values)?, 0.0, 1e-14)?.all());
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn eigh<T: Linear>(a: &Array<T>) -> Result<(Array<T::Real>, Array<T>), NumError> {
    let (m, e) = Mat::read(square(a)?)?;
    let (values, vectors) = eigh::eigh(m, true)?;
    let Some(vectors) = vectors else { return Err(eigh::no_end("eigenvalues")) };
    Ok((real::<T>(values, e), vectors.write()?))
}

/// The eigenvalues alone of a symmetric (or Hermitian) matrix, smallest first.
pub fn eigvalsh<T: Linear>(a: &Array<T>) -> Result<Array<T::Real>, NumError> {
    let (m, e) = Mat::read(square(a)?)?;
    Ok(real::<T>(eigh::eigh(m, false)?.0, e))
}

/// Eigenvalues, and the vectors that belong to them: what [`eig`] gives.
pub type Eigen<T> = (Array<<T as Linear>::Complex>, Array<<T as Linear>::Complex>);

/// The eigenvalues of any square matrix, in no order, and a column for each in the second array: vectors of length 1 that the matrix only multiplies by that value. They
/// are complex numbers, as those of real matrices can be; there they come in pairs, one the other's conjugate, and the first has the
/// imaginary part above 0. A real value has a real vector.
///
/// A matrix can have fewer independent vectors than values; then some columns are the same but for rounding.
///
/// ```
/// use brightkiln::num::{linalg, Array, Complex};
/// let quarter_turn = Array::new(&[2, 2], vec![0.0, -1.0, 1.0, 0.0])?;
/// let (values, _) = linalg::eig(&quarter_turn)?;
/// assert_eq!(values.to_vec(), [Complex::new(0.0, 1.0), Complex::new(0.0, -1.0)]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn eig<T: Linear>(a: &Array<T>) -> Result<Eigen<T>, NumError> {
    let (m, e) = Mat::read(square(a)?)?;
    let n = m.n;
    let (values, vectors) = eig::eig(m, true)?;
    let Some(vectors) = vectors else { return Err(eigh::no_end("eigenvalues")) };
    Ok((Array::from(complex::<T>(values, e)), Array::new(&[n, n], complex::<T>(vectors.v, 0))?))
}

/// The eigenvalues alone of any square matrix, in no order.
pub fn eigvals<T: Linear>(a: &Array<T>) -> Result<Array<T::Complex>, NumError> {
    let (m, e) = Mat::read(square(a)?)?;
    Ok(Array::from(complex::<T>(eig::eig(m, false)?.0, e)))
}

/// How [`norm`] measures a matrix.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Norm {
    /// The square root of the sum of all squares: the length of a list, and for a matrix Frobenius's norm.
    #[default]
    Length,
    /// The largest sum of the sizes in a column.
    Columns,
    /// The largest sum of the sizes in a row.
    Rows,
    /// The largest singular value: how much longer the matrix can make a vector.
    Stretch,
}

/// The size of an array. [`Norm::Length`] is for any shape, without overflowing on the way, and the others are for matrices. Infinite numbers make the
/// first three infinite, and NaN makes them NaN.
///
/// ```
/// use brightkiln::num::{linalg::{norm, Norm}, Array};
/// assert_eq!(norm(&Array::from(vec![3.0, 4.0]), Norm::Length)?, 5.0);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn norm<T: Linear>(a: &Array<T>, which: Norm) -> Result<f64, NumError> {
    if which == Norm::Stretch {
        let (s, _, e) = values_of(a, false, false)?;
        return Ok(s.first().map_or(0.0, |&s| shift(s, e)));
    }
    if which != Norm::Length && a.ndim() != 2 {
        return Err(NumError::invalid(format!("an array of shape {:?} is no matrix", a.shape())));
    }
    if a.is_empty() {
        return Ok(0.0);
    }
    let v: Vec<T::Work> = a.iter().map(T::up).collect();
    if v.iter().any(|x| x.re().is_nan() || x.im().is_nan()) {
        return Ok(f64::NAN);
    }
    if which == Norm::Length {
        return Ok(mat::length(&v));
    }
    let (m, n) = (a.shape()[0], a.shape()[1]);
    let sum = |of: &mut dyn Iterator<Item = usize>| of.fold(0.0, |s, i| s + v[i].abs());
    Ok(if which == Norm::Rows {
        (0..m).fold(0.0, |t: f64, i| t.max(sum(&mut (0..n).map(|j| i * n + j))))
    } else {
        (0..n).fold(0.0, |t: f64, j| t.max(sum(&mut (0..m).map(|i| i * n + j))))
    })
}

#[cfg(test)]
mod tests;
