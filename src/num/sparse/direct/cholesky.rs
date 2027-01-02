//! `L Lᴴ` of a sparse matrix, row by row.

use super::super::super::linalg::{exponent, log, unsure, Linear, Work};
use super::super::super::{Array, NumError};
use super::super::incomplete::not_positive;
use super::super::{add_up, filled, room, Sparse};
use super::{by, each_column, order, part, singular, square, Columns};

const NONE: u32 = u32::MAX;

/// A symmetric (or Hermitian) matrix with only positive eigenvalues taken apart into a sparse triangle and its mirror image, by [`cholesky`].
#[derive(Clone, Debug)]
pub struct Cholesky<T: Linear> {
    /// What is below the diagonal.
    lower: Columns<T::Work>,
    diagonal: Vec<f64>,
    order: Vec<usize>,
    /// The powers of 2 that rows and columns were multiplied by to bring the diagonal near 1.
    scale: Vec<i32>,
}

/// Takes a symmetric (or Hermitian) matrix with only positive eigenvalues apart into triangles, in an order that keeps them sparse. With the result,
/// equations with this matrix are quick to solve, one right side after another. It reads only the lower triangle, as [`linalg::cholesky`](crate::num::linalg::cholesky) does.
///
/// An error if an eigenvalue is not positive, or if the matrix is so nearly singular that its last digits decide what a solution is.
///
/// The triangles of a grid in the plane have some 20 to 40 numbers for each unknown; those of a grid in space have many more, and there
/// [`conjugate_gradients`](crate::num::sparse::conjugate_gradients) needs far less memory.
///
/// ```
/// use brightkiln::num::{sparse::{self, Sparse}, Array};
/// let (side, middle) = (Array::scalar(-1.0f64), Array::scalar(2.0));
/// let a = Sparse::from_diagonals([1000, 1000], &[(-1, &side), (0, &middle), (1, &side)])?;
/// let c = sparse::cholesky(&a)?;
/// assert_eq!(c.stored(), 1999); // as many as there are in the lower triangle of `a`
/// let x = c.solve(&Array::ones(&[1000])?)?;
/// assert!((x.get(&[0]).unwrap() - 500.0).abs() < 1e-9);
/// assert!((c.ln_det() - 1001f64.ln()).abs() < 1e-9); // its determinant is n + 1
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn cholesky<T: Linear>(a: &Sparse<T>) -> Result<Cholesky<T>, NumError> {
    square(a)?;
    made(a)?.ok_or_else(negative)
}

fn negative() -> NumError {
    not_positive("elimination came to a number on the diagonal that is not".into())
}

/// The lower triangle of the matrix in another order, row by row, with its scales.
fn lower<T: Linear>(a: &Sparse<T>, order: &[usize], scale: &[i32]) -> Result<Sparse<T::Work>, NumError> {
    let n = order.len();
    let mut place = filled(n, 0u32)?;
    order.iter().enumerate().for_each(|(k, &i)| place[i] = k as u32);
    let low = a.iter().filter(|&(i, j, _)| j <= i).map(|(i, j, x)| {
        let (x, p, q) = (by(x.up(), scale[i] + scale[j]), place[i] as usize, place[j] as usize);
        if p >= q {
            (p, q, x)
        } else {
            (q, p, x.conj())
        }
    });
    Sparse::from_triplets([n, n], low)
}

/// The columns in which row `k` of the triangle has numbers: every one that the row's own hand on to, each after those that hand on to it. They end up at the end of `stack`;
/// gives where they begin.
fn reached(k: usize, row: &[u32], parent: &[u32], seen: &mut [u32], stack: &mut [u32]) -> usize {
    let mut top = stack.len();
    seen[k] = k as u32;
    for &j in row {
        let (mut j, mut long) = (j as usize, 0);
        while seen[j] != k as u32 {
            seen[j] = k as u32;
            stack[long] = j as u32;
            long += 1;
            j = parent[j] as usize;
        }
        // (the way just gone, before what is there)
        stack.copy_within(..long, top - long);
        top -= long;
    }
    top
}

/// `None` if an eigenvalue is not positive.
pub(super) fn made<T: Linear>(a: &Sparse<T>) -> Result<Option<Cholesky<T>>, NumError> {
    let n = a.shape[0];
    let mut scale: Vec<i32> = room(n)?;
    for i in 0..n {
        let d = a.get(i, i).unwrap_or_default().up().re();
        if d <= 0.0 {
            return Ok(None);
        }
        scale.push(-exponent(d).div_euclid(2));
    }
    let own = order::find(order::both_ways(a, true)?)?;
    let low = lower(a, &own, &scale)?;
    let parent = order::parents(n, |k| low.row(k).0.iter().copied())?;
    // (next to a diagonal from 1 to 4, a number of 4 or more cannot be)
    if low.values.iter().any(|&x| part(x) > 4.0) {
        return Ok(None);
    }
    let (mut seen, mut stack) = (filled(n, NONE)?, filled(n, 0u32)?);
    let mut starts = filled(n + 1, 0usize)?;
    for k in 0..n {
        let top = reached(k, low.row(k).0, &parent, &mut seen, &mut stack);
        stack[top..].iter().for_each(|&j| starts[j as usize + 1] += 1);
    }
    // does a column have the same rows as the one before it, but for the first?
    let mut alike = filled(n, false)?;
    (1..n).for_each(|j| alike[j] = parent[j - 1] == j as u32 && starts[j] == starts[j + 1] + 1);
    add_up(&mut starts);
    let mut end: Vec<usize> = room(n)?;
    end.extend_from_slice(&starts[..n]);
    let zero = T::Work::default();
    let mut l = Columns { rows: filled(starts[n], 0u32)?, values: filled(starts[n], zero)?, starts };
    let mut diagonal: Vec<f64> = room(n)?;
    let (mut x, mut d, mut sum) = (filled(n, zero)?, room(n)?, Vec::new());
    seen.fill(NONE);
    for k in 0..n {
        let (columns, numbers) = low.row(k);
        let mut top = reached(k, columns, &parent, &mut seen, &mut stack);
        columns.iter().zip(numbers).for_each(|(&j, &a)| x[j as usize] = a.conj());
        let mut left = std::mem::take(&mut x[k]).re();
        while top < n {
            // columns with the same rows go together
            let from = stack[top] as usize;
            let mut to = from + 1;
            while top + to - from < n && stack[top + to - from] as usize == to && alike[to] {
                to += 1;
            }
            top += to - from;
            d.clear();
            d.extend(x[from..to].iter_mut().map(std::mem::take));
            let long = end[to - 1] - l.starts[to - 1];
            l.within(from, &mut d, |j, x| x.times(1.0 / diagonal[j]));
            l.below(from, long, &d, &mut x, &mut sum)?;
            for (j, y) in (from..to).zip(&d) {
                left -= y.square();
                (l.rows[end[j]], l.values[end[j]]) = (k as u32, y.conj());
                end[j] += 1;
            }
        }
        if left.is_nan() || left <= 0.0 {
            return Ok(None);
        }
        diagonal.push(left.sqrt());
    }
    let c = Cholesky { lower: l, diagonal, order: own, scale };
    // how large the rows of the whole matrix are
    let mut long = filled(n, 0.0f64)?;
    for (i, j, x) in low.iter() {
        long[i] += x.abs();
        if i != j {
            long[j] += x.abs();
        }
    }
    let by_rows = |x: &mut [T::Work]| x.iter_mut().zip(&long).for_each(|(x, &r)| *x = x.times(r));
    let nearly = unsure(
        n,
        |x| {
            c.both(x);
            by_rows(x);
            Ok(())
        },
        |x| {
            by_rows(x);
            c.both(x);
            Ok(())
        },
    )?;
    if nearly {
        return Err(singular());
    }
    Ok(Some(c))
}

impl<T: Linear> Cholesky<T> {
    /// `L Lᴴ x = b`, in the order of the triangle.
    fn both(&self, x: &mut [T::Work]) {
        for k in 0..x.len() {
            x[k] = x[k].times(1.0 / self.diagonal[k]);
            self.lower.take(k, x[k], x);
        }
        for k in (0..x.len()).rev() {
            x[k] = (x[k] - self.lower.dot(k, x)).times(1.0 / self.diagonal[k]);
        }
    }

    /// The solution of `A x = b`, for a list `b` or for each column of a matrix.
    pub fn solve(&self, b: &Array<T>) -> Result<Array<T>, NumError> {
        let mut y = filled(self.order.len(), T::Work::default())?;
        each_column(b, (&self.scale, &self.scale), |x| {
            y.iter_mut().zip(&self.order).for_each(|(y, &i)| *y = x[i]);
            self.both(&mut y);
            self.order.iter().zip(&y).for_each(|(&i, &y)| x[i] = y);
            Ok(())
        })
    }

    /// The lower triangle `L`: `L Lᴴ` is the matrix with its rows and columns in this [`order`](Cholesky::order).
    ///
    /// ```
    /// use brightkiln::num::sparse::{self, Sparse};
    /// let a = Sparse::from_triplets([2, 2], [(0, 0, 9.0), (1, 0, 6.0), (0, 1, 6.0), (1, 1, 5.0)])?;
    /// let c = sparse::cholesky(&a)?;
    /// let l = c.lower()?;
    /// assert_eq!(l.matmul_sparse(&l.transpose()?)?, a.select_rows(c.order())?.select_columns(c.order())?);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn lower(&self) -> Result<Sparse<T>, NumError> {
        self.lower.matrix(|k| T::Work::of(self.diagonal[k]), |i, _, x| by(x, -self.scale[self.order[i]]))
    }

    /// The triangle on its side, conjugated.
    pub(crate) fn upper(&self) -> Result<Sparse<T>, NumError> {
        self.lower()?.transpose()?.map(|x| T::down(x.up().conj()))
    }

    /// Which row and column of the matrix each one of the triangle is.
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    /// How many numbers the triangle has.
    pub fn stored(&self) -> usize {
        self.lower.values.len() + self.diagonal.len()
    }

    /// The natural logarithm of the determinant, which is above 0.
    pub fn ln_det(&self) -> f64 {
        // (the product of them, with the powers of 2 by themselves)
        let (mut x, mut e) = (1.0, 0i64);
        for (&d, &s) in self.diagonal.iter().zip(&self.scale) {
            x *= d;
            let top = exponent(x);
            x = by(x, -top);
            e += i64::from(top) - i64::from(s);
        }
        2.0 * log(x, e)
    }
}
