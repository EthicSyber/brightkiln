//! Equations solved at once, by elimination: the matrix taken apart into triangles that are sparse too.

mod cholesky;
mod lu;
mod order;

pub use cholesky::{cholesky, Cholesky};
pub use lu::{lu, Lu};

use super::super::linalg::{exponent, fast, shift, Linear, Work};
use super::super::{Array, NumError};
use super::{filled, no_memory, room, Sparse};
use crate::ErrorKind;

/// The solution of `A x = b`, for a list `b` or for each column of a matrix: by [`cholesky`] if the matrix is symmetric (or Hermitian) with only positive eigenvalues, else by [`lu`].
///
/// A matrix that is singular, or so nearly that its last digits decide what the solution is, is an error. For several right sides that come one after another, keep what those two give.
///
/// ```
/// use brightkiln::num::{sparse::{self, Sparse}, Array};
/// let a = Sparse::from_triplets([3, 3], [(0, 0, 2.0), (1, 2, 4.0), (2, 1, 5.0), (2, 0, 1.0)])?;
/// assert_eq!(sparse::solve(&a, &Array::from(vec![2.0, 8.0, 11.0]))?.to_vec(), [1.0, 2.0, 2.0]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn solve<T: Linear>(a: &Sparse<T>, b: &Array<T>) -> Result<Array<T>, NumError> {
    square(a)?;
    let mirrored = || -> Result<bool, NumError> {
        let mut t = a.transpose()?;
        t.values.iter_mut().for_each(|x| *x = T::down(x.up().conj()));
        Ok(t == *a)
    };
    if (0..a.shape[0]).all(|i| a.get(i, i).is_some_and(|x| x.up().re() > 0.0)) && mirrored()? {
        if let Some(c) = cholesky::made(a)? {
            return c.solve(b);
        }
    }
    lu(a)?.solve(b)
}

fn square<T: Linear>(a: &Sparse<T>) -> Result<(), NumError> {
    if a.shape[0] != a.shape[1] {
        return Err(NumError::invalid(format!("a matrix of shape {:?} is not square", a.shape)));
    }
    if a.values.iter().any(|x| !(x.up().re().is_finite() && x.up().im().is_finite())) {
        return Err(NumError::invalid("a number in the matrix is infinite or NaN"));
    }
    Ok(())
}

fn singular() -> NumError {
    NumError::invalid("the matrix is singular, or too nearly so for a solution to mean anything")
}

/// The larger part of a number.
fn part<W: Work>(x: W) -> f64 {
    x.re().abs().max(x.im().abs())
}

/// `x` times 2 to the power `e`.
fn by<W: Work>(x: W, e: i32) -> W {
    let (a, b) = (e / 2, e - e / 2);
    x.times(shift(1.0, a)).times(shift(1.0, b))
}

/// Solves for each column of `b` with `f`, which gets and gives numbers near 1: the right side times 2 to the powers `rows`, and the unknowns less the powers `columns`.
fn each_column<T: Linear>(
    b: &Array<T>,
    (rows, columns): (&[i32], &[i32]),
    mut f: impl FnMut(&mut [T::Work]) -> Result<(), NumError>,
) -> Result<Array<T>, NumError> {
    let n = rows.len();
    if b.shape().first() != Some(&n) || b.ndim() > 2 {
        return Err(NumError::invalid(format!(
            "a right side of shape {:?} does not fit a matrix of {n} rows",
            b.shape()
        )));
    }
    if b.iter().any(|x| !(x.up().re().is_finite() && x.up().im().is_finite())) {
        return Err(NumError::invalid("a number in b is infinite or NaN"));
    }
    let k = if b.ndim() == 2 { b.shape()[1] } else { 1 };
    let from = b.ordered()?;
    let (mut out, mut x) = (filled(b.len(), T::default())?, filled(n, T::Work::default())?);
    for c in 0..k {
        let all = || from.iter().skip(c).step_by(k).map(|x| x.up()).zip(rows);
        let top = all().filter(|(x, _)| part(*x) > 0.0).map(|(x, r)| exponent(part(x)) + r).max();
        // (all 0: so are the unknowns)
        let Some(top) = top else { continue };
        x.iter_mut().zip(all()).for_each(|(x, (b, r))| *x = by(b, r - top));
        f(&mut x)?;
        for ((out, &x), e) in out.iter_mut().skip(c).step_by(k).zip(&x).zip(columns) {
            *out = T::down(by(x, e + top));
            let p = out.up();
            if !(p.re().is_finite() && p.im().is_finite()) {
                return Err(NumError::new(ErrorKind::Limit, format!("the solution does not fit in {}", T::dtype())));
            }
        }
    }
    Array::new(b.shape(), out)
}

/// The columns of a triangle, one after another: where each begins, and the rows and numbers.
#[derive(Clone, Debug, Default)]
struct Columns<W> {
    starts: Vec<usize>,
    rows: Vec<u32>,
    values: Vec<W>,
}

impl<W: Work> Columns<W> {
    #[inline(always)]
    fn of(&self, k: usize) -> impl DoubleEndedIterator<Item = (usize, W)> + '_ {
        let r = self.starts[k]..self.starts[k + 1];
        self.rows[r.clone()].iter().zip(&self.values[r]).map(|(&i, &x)| (i as usize, x))
    }

    /// `x -= k` times a column.
    #[inline(always)]
    fn take(&self, column: usize, k: W, x: &mut [W]) {
        self.of(column).for_each(|(i, l)| x[i] = x[i] - l * k);
    }

    /// Solves with the triangle of the columns from `from` on, as many as `d` is long: the first of their numbers are for each other. `pivot` divides by what is on the diagonal.
    #[inline(always)]
    fn within(&self, from: usize, d: &mut [W], pivot: impl Fn(usize, W) -> W) {
        for t in 0..d.len() {
            let y = pivot(from + t, d[t]);
            d[t] = y;
            let rest = &mut d[t + 1..];
            let l = &self.values[self.starts[from + t]..][..rest.len()];
            rest.iter_mut().zip(l).for_each(|(d, &l)| *d = *d - l * y);
        }
    }

    /// `x -= d` times those columns, in the `long` rows below that triangle, which are the same and in the same order in all of them.
    fn below(&self, from: usize, long: usize, d: &[W], x: &mut [W], sum: &mut Vec<W>) -> Result<(), NumError> {
        let wide = d.len();
        let numbers = |t: usize| &self.values[self.starts[from + t] + wide - 1 - t..][..long];
        let rows = &self.rows[self.starts[from + wide - 1]..][..long];
        if wide == 1 {
            rows.iter().zip(numbers(0)).for_each(|(&i, &l)| x[i as usize] = x[i as usize] - l * d[0]);
            return Ok(());
        }
        sum.clear();
        sum.try_reserve(long).map_err(|_| no_memory(long))?;
        sum.resize(long, W::default());
        fast(false, || {
            let mut t = 0;
            while t + 4 <= wide {
                let [a, b, c, e] = [0, 1, 2, 3].map(|k| numbers(t + k));
                for ((((s, &a), &b), &c), &e) in sum.iter_mut().zip(a).zip(b).zip(c).zip(e) {
                    *s = *s + ((a * d[t] + b * d[t + 1]) + (c * d[t + 2] + e * d[t + 3]));
                }
                t += 4;
            }
            for (t, &d) in d.iter().enumerate().skip(t) {
                sum.iter_mut().zip(numbers(t)).for_each(|(s, &l)| *s = *s + l * d);
            }
        });
        rows.iter().zip(&*sum).for_each(|(&i, &s)| x[i as usize] = x[i as usize] - s);
        Ok(())
    }

    /// A column, conjugated, times `x`.
    #[inline(always)]
    fn dot(&self, column: usize, x: &[W]) -> W {
        self.of(column).fold(W::default(), |s, (i, l)| s + l.conj() * x[i])
    }

    /// As a matrix, each number put through `f` with its row and column, and `diagonal` added to it.
    fn matrix<T: Linear<Work = W>>(
        &self,
        diagonal: impl Fn(usize) -> W,
        f: impl Fn(usize, usize, W) -> W,
    ) -> Result<Sparse<T>, NumError> {
        let n = self.starts.len() - 1;
        let long = self.rows.len() + n;
        let (mut starts, mut columns, mut values) = (room(n + 1)?, room(long)?, room(long)?);
        starts.push(0);
        for k in 0..n {
            for (i, x) in std::iter::once((k, diagonal(k))).chain(self.of(k)) {
                columns.push(i as u32);
                values.push(T::down(f(i, k, x)));
            }
            starts.push(columns.len());
        }
        // (turning it over puts the columns of each row in order)
        Sparse { shape: [n, n], starts, columns, values }.transpose()
    }
}
