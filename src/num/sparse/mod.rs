//! Sparse matrices: large ones that are nearly all 0, of which only the other numbers are kept (since 0.40).
//!
//! The equations of a grid, a mesh or a network have a few numbers in each row, however many rows there are. With 90,000 unknowns an
//! [`Array`] takes 65 GB for them, a [`Sparse`] 7 MB.
//!
//! | | |
//! |---|---|
//! | from a list of places and numbers | [`Sparse::from_triplets`] |
//! | from its diagonals, its blocks, or a full matrix | [`Sparse::from_diagonals`], [`Sparse::from_blocks`], [`Sparse::from_array`] |
//! | times a vector or a full matrix | [`Sparse::matmul`] |
//! | times another sparse one | [`Sparse::matmul_sparse`] |
//! | `A x = b` | [`solve`]; for one right side after another [`cholesky`] or [`lu`] |
//! | the same step by step, symmetric with only positive eigenvalues | [`conjugate_gradients`] |
//! | step by step, any other | [`gmres`], or [`bicgstab`], which needs less memory |
//! | more equations than unknowns, or fewer | [`least_squares`] |
//! | SciPy's files | [`load`], [`save`] |
//!
//! ```
//! use brightkiln::num::{sparse::{self, Sparse}, Array};
//!
//! // a chain of 1,000 springs, held at both ends and pulled down by 1 everywhere
//! let n = 1000;
//! let (side, middle) = (Array::scalar(-1.0f64), Array::scalar(2.0));
//! let a = Sparse::from_diagonals([n, n], &[(-1, &side), (0, &middle), (1, &side)])?;
//! assert_eq!(a.stored(), 2998); // of a million
//! let sag = sparse::solve(&a, &Array::ones(&[n])?)?;
//! assert!((sag.max()? - 125_250.0).abs() < 1e-6); // n (n + 2) / 8
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```
//!
//! [`solve`] takes the matrix apart into triangles, in an order that keeps them sparse. That is the surest way, and for grids and meshes in the plane mostly the quickest. In space, and with
//! millions of unknowns, the triangles get large; the other solvers need little more memory than the matrix.
//!
//! Those go towards the answer step by step, and end when it is as near as [`Steps`] asks for. What they say they reached is worked out anew from the
//! equations, so an answer that is not near enough is an error, never a number. Results are the same bits on every system and with any number of processor cores.

mod direct;
mod file;
mod incomplete;
mod iterate;
mod ops;
#[cfg(test)]
mod tests;

pub use direct::{cholesky, lu, solve, Cholesky, Lu};
pub use file::{load, read, save, write};
pub use iterate::{bicgstab, conjugate_gradients, gmres, least_squares, Help, Solved, Steps};

use super::array::{count, ops::fine, room};
use super::element::Trouble;
use super::{Array, Element, NumError, Number};
use crate::ErrorKind;
use std::fmt;

/// A matrix of which only some numbers are stored, row by row; all the others are 0.
///
/// The stored numbers of a row are in the order of their columns, each column at most once. A stored number can be 0 too (a sum that came out so):
/// that changes no result, and [`prune`](Sparse::prune) takes them out. A matrix has at most 4,294,967,295 rows and as many columns.
///
/// As with [`Array`], nothing panics: shapes that do not match and whole numbers that overflow are errors.
///
/// ```
/// use brightkiln::num::{sparse::Sparse, Array};
///
/// let a = Sparse::from_triplets([2, 3], [(0, 0, 1.0), (1, 2, 4.0), (1, 0, 3.0)])?;
/// assert_eq!(a.matmul(&Array::from(vec![1.0, 1.0, 10.0]))?.to_vec(), [1.0, 43.0]);
/// assert_eq!(a.get(1, 2), Some(4.0));
/// assert_eq!(a.get(0, 1), Some(0.0)); // not stored
/// assert_eq!(a.get(2, 0), None); // not in the matrix
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
#[derive(Clone)]
pub struct Sparse<T: Number> {
    shape: [usize; 2],
    /// Where each row begins in the other two, and where the last ends.
    starts: Vec<usize>,
    columns: Vec<u32>,
    values: Vec<T>,
}

/// That a shape can be one of a sparse matrix.
fn sized([m, n]: [usize; 2]) -> Result<[usize; 2], NumError> {
    if m.max(n) > u32::MAX as usize {
        return Err(NumError::new(ErrorKind::Limit, format!("a sparse matrix of {m} rows and {n} columns")));
    }
    Ok([m, n])
}

/// One more in the list, or an error if there is no memory for it.
#[inline(always)]
fn push<X>(v: &mut Vec<X>, x: X) -> Result<(), NumError> {
    if v.len() == v.capacity() {
        v.try_reserve(1).map_err(|_| no_memory(v.len()))?;
    }
    v.push(x);
    Ok(())
}

fn no_memory(n: usize) -> NumError {
    NumError::new(ErrorKind::Limit, format!("there is no memory for more than {n} numbers"))
}

fn filled<X: Clone>(n: usize, x: X) -> Result<Vec<X>, NumError> {
    let mut v = room(n)?;
    v.resize(n, x);
    Ok(v)
}

/// Turns how many there are in each row (in `starts[i + 1]`) into where each begins.
fn add_up(starts: &mut [usize]) {
    let mut at = 0;
    for s in starts {
        at += *s;
        *s = at;
    }
}

impl<T: Number> Sparse<T> {
    /// A matrix from rows, columns and numbers, in any order. Numbers for the same place are added up, in the order they come.
    pub fn from_triplets(
        shape: [usize; 2],
        triplets: impl IntoIterator<Item = (usize, usize, T)>,
    ) -> Result<Sparse<T>, NumError> {
        let [m, n] = sized(shape)?;
        let triplets = triplets.into_iter();
        let mut all: Vec<(u32, u32, T)> = Vec::new();
        // (a hint can be anything)
        let _ = all.try_reserve(triplets.size_hint().0.min(1 << 24));
        for (i, j, x) in triplets {
            if i >= m || j >= n {
                return Err(NumError::invalid(format!("there is no row {i}, column {j} in a matrix of {m} x {n}")));
            }
            push(&mut all, (i as u32, j as u32, x))?;
        }
        let mut starts = filled(m + 1, 0)?;
        all.iter().for_each(|t| starts[t.0 as usize + 1] += 1);
        add_up(&mut starts);
        let mut at: Vec<usize> = room(m)?;
        at.extend_from_slice(&starts[..m]);
        let (mut columns, mut values) = (filled(all.len(), 0)?, filled(all.len(), T::default())?);
        for (i, j, x) in all {
            let at = &mut at[i as usize];
            (columns[*at], values[*at]) = (j, x);
            *at += 1;
        }
        Sparse { shape, starts, columns, values }.tidy()
    }

    /// A matrix from its parts, as [`starts`](Sparse::starts), [`columns`](Sparse::columns) and [`values`](Sparse::values) give them: row `i`
    /// is what lies from `starts[i]` to `starts[i + 1]` in the other two. The columns of a row can be in any order, and numbers for the same place are added up.
    /// ("Compressed sparse rows" elsewhere.)
    pub fn from_parts(
        shape: [usize; 2],
        starts: Vec<usize>,
        columns: Vec<u32>,
        values: Vec<T>,
    ) -> Result<Sparse<T>, NumError> {
        let [m, n] = sized(shape)?;
        let good = starts.len() == m + 1
            && starts[0] == 0
            && starts.windows(2).all(|w| w[0] <= w[1])
            && starts[m] == columns.len()
            && columns.len() == values.len();
        if !good {
            return Err(NumError::invalid(format!(
                "{} starts, {} columns and {} numbers do not make a matrix of {m} rows",
                starts.len(),
                columns.len(),
                values.len()
            )));
        }
        if let Some(j) = columns.iter().find(|&&j| j as usize >= n) {
            return Err(NumError::invalid(format!("there is no column {j} in a matrix of {m} x {n}")));
        }
        Sparse { shape, starts, columns, values }.tidy()
    }

    /// Puts each row in order and adds up what is there twice.
    fn tidy(mut self) -> Result<Sparse<T>, NumError> {
        let tidy = |c: &[u32]| c.windows(2).all(|w| w[0] < w[1]);
        if self.starts.windows(2).all(|w| tidy(&self.columns[w[0]..w[1]])) {
            return Ok(self);
        }
        let (mut row, mut to, mut from, mut t) = (Vec::new(), 0, 0, Trouble::default());
        for i in 0..self.shape[0] {
            let end = self.starts[i + 1];
            row.clear();
            row.try_reserve(end - from).map_err(|_| no_memory(end - from))?;
            row.extend(self.columns[from..end].iter().copied().zip(self.values[from..end].iter().copied()));
            // (this keeps the order of equal ones)
            row.sort_by_key(|&(j, _)| j);
            let begin = to;
            for &(j, x) in &row {
                if to > begin && self.columns[to - 1] == j {
                    self.values[to - 1] = self.values[to - 1].add_or(x, &mut t);
                } else {
                    (self.columns[to], self.values[to]) = (j, x);
                    to += 1;
                }
            }
            self.starts[i + 1] = to;
            from = end;
        }
        fine::<T>(t, "numbers for the same place")?;
        self.columns.truncate(to);
        self.values.truncate(to);
        Ok(self)
    }

    /// A matrix in which nothing is stored: all 0.
    pub fn zeros(shape: [usize; 2]) -> Result<Sparse<T>, NumError> {
        let [m, _] = sized(shape)?;
        Ok(Sparse { shape, starts: filled(m + 1, 0)?, columns: Vec::new(), values: Vec::new() })
    }

    /// Ones from the top left to the bottom right, in a square.
    pub fn eye(n: usize) -> Result<Sparse<T>, NumError> {
        Sparse::from_diagonals([n, n], &[(0, &Array::scalar(T::one()))])
    }

    /// A matrix from diagonals: number 0 begins at the top left, 1 a column to the right of that, -1 a row below it. Each has as many numbers as that
    /// diagonal has places, or one number for all of them. A diagonal given twice is added up.
    ///
    /// ```
    /// use brightkiln::num::{sparse::Sparse, Array};
    /// let a = Sparse::from_diagonals([2, 3], &[(0, &Array::scalar(7)), (1, &Array::from(vec![1, 2]))])?;
    /// assert_eq!(a.to_array()?.to_vec(), [7, 1, 0, 0, 7, 2]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn from_diagonals(shape: [usize; 2], diagonals: &[(isize, &Array<T>)]) -> Result<Sparse<T>, NumError> {
        let [m, n] = sized(shape)?;
        let mut all = Vec::with_capacity(diagonals.len());
        for &(k, a) in diagonals {
            let (down, right) = if k < 0 { (k.unsigned_abs(), 0) } else { (0, k as usize) };
            if down > m || right > n {
                return Err(NumError::invalid(format!("there is no diagonal {k} in a matrix of {m} x {n}")));
            }
            let long = (m - down).min(n - right);
            if a.ndim() > 1 || a.len() != 1 && a.len() != long {
                return Err(NumError::invalid(format!(
                    "diagonal {k} has {long} places, and the array for it the shape {:?}",
                    a.shape()
                )));
            }
            all.push((down, right, long, a.ordered()?));
        }
        // from left to right, and equal ones as they came
        all.sort_by_key(|d| d.1 as isize - d.0 as isize);
        let mut starts = room(m + 1)?;
        starts.push(0);
        let (mut columns, mut values) = (Vec::new(), Vec::new());
        for i in 0..m {
            for (down, right, long, a) in &all {
                if let Some(k) = i.checked_sub(*down).filter(|k| k < long) {
                    push(&mut columns, (right + k) as u32)?;
                    push(&mut values, a[if a.len() == 1 { 0 } else { k }])?;
                }
            }
            starts.push(columns.len());
        }
        Sparse { shape, starts, columns, values }.tidy()
    }

    /// The numbers of a full matrix that are not 0.
    pub fn from_array(a: &Array<T>) -> Result<Sparse<T>, NumError> {
        let &[m, n] = a.shape() else {
            return Err(NumError::invalid(format!("an array of shape {:?} is no matrix", a.shape())));
        };
        let mut out = Sparse::zeros([m, n])?;
        if a.is_empty() {
            return Ok(out);
        }
        for (i, row) in a.ordered()?.chunks_exact(n).enumerate() {
            for (j, &x) in row.iter().enumerate().filter(|(_, &x)| x != T::default()) {
                push(&mut out.columns, j as u32)?;
                push(&mut out.values, x)?;
            }
            out.starts[i + 1] = out.columns.len();
        }
        Ok(out)
    }

    /// The matrix in full.
    pub fn to_array(&self) -> Result<Array<T>, NumError> {
        let [_, n] = self.shape;
        let mut out = filled(count(&self.shape, size_of::<T>())?, T::default())?;
        for (i, j, x) in self.iter() {
            out[i * n + j] = x;
        }
        Array::new(&self.shape, out)
    }

    /// How many rows and columns there are.
    pub fn shape(&self) -> [usize; 2] {
        self.shape
    }

    /// How many numbers are stored.
    pub fn stored(&self) -> usize {
        self.values.len()
    }

    /// Where each row begins among the stored numbers, and at the end how many there are: one more than there are rows.
    pub fn starts(&self) -> &[usize] {
        &self.starts
    }

    /// The column of each stored number.
    pub fn columns(&self) -> &[u32] {
        &self.columns
    }

    /// The stored numbers, row by row.
    pub fn values(&self) -> &[T] {
        &self.values
    }

    /// The stored numbers, to change: for matrices whose numbers change and whose places do not.
    pub fn values_mut(&mut self) -> &mut [T] {
        &mut self.values
    }

    /// The columns and numbers stored in a row; nothing for a row that is not there.
    pub fn row(&self, i: usize) -> (&[u32], &[T]) {
        match (self.starts.get(i), self.starts.get(i.saturating_add(1))) {
            (Some(&a), Some(&b)) => (&self.columns[a..b], &self.values[a..b]),
            _ => (&[], &[]),
        }
    }

    /// The number in a row and column, 0 if none is stored there; `None` outside the matrix.
    pub fn get(&self, row: usize, column: usize) -> Option<T> {
        if row >= self.shape[0] || column >= self.shape[1] {
            return None;
        }
        let (c, v) = self.row(row);
        Some(c.binary_search(&(column as u32)).map_or(T::default(), |k| v[k]))
    }

    /// Goes through the stored numbers, row by row: row, column and number.
    pub fn iter(&self) -> impl Iterator<Item = (usize, usize, T)> + '_ {
        (0..self.shape[0]).flat_map(|i| {
            let (c, v) = self.row(i);
            c.iter().zip(v).map(move |(&j, &x)| (i, j as usize, x))
        })
    }

    /// The numbers from the top left down to the right, stored or not.
    pub fn diagonal(&self) -> Result<Array<T>, NumError> {
        let n = self.shape[0].min(self.shape[1]);
        let mut out = room(n)?;
        out.extend((0..n).map(|i| self.get(i, i).unwrap_or_default()));
        Ok(out.into())
    }

    /// Every stored number put through a function.
    pub fn map<U: Number>(&self, f: impl FnMut(T) -> U) -> Result<Sparse<U>, NumError> {
        let mut values = room(self.values.len())?;
        values.extend(self.values.iter().copied().map(f));
        self.with(values)
    }

    /// The same places with other numbers.
    fn with<U: Number>(&self, values: Vec<U>) -> Result<Sparse<U>, NumError> {
        let (mut starts, mut columns) = (room(self.starts.len())?, room(self.columns.len())?);
        starts.extend_from_slice(&self.starts);
        columns.extend_from_slice(&self.columns);
        Ok(Sparse { shape: self.shape, starts, columns, values })
    }

    /// The same matrix in another type, by the rules of [`Array::cast`].
    pub fn cast<U: Number>(&self) -> Result<Sparse<U>, NumError> {
        self.with(Array::from(&self.values[..]).cast::<U>()?.to_vec())
    }

    /// The same matrix without the stored numbers that are 0.
    pub fn prune(&self) -> Result<Sparse<T>, NumError> {
        let mut out = Sparse::zeros(self.shape)?;
        for i in 0..self.shape[0] {
            let (c, v) = self.row(i);
            for (&j, &x) in c.iter().zip(v).filter(|(_, &x)| x != T::default()) {
                push(&mut out.columns, j)?;
                push(&mut out.values, x)?;
            }
            out.starts[i + 1] = out.columns.len();
        }
        Ok(out)
    }

    /// Rows and columns changed over.
    pub fn transpose(&self) -> Result<Sparse<T>, NumError> {
        let [m, n] = self.shape;
        let mut starts = filled(n + 1, 0)?;
        self.columns.iter().for_each(|&j| starts[j as usize + 1] += 1);
        add_up(&mut starts);
        let mut at: Vec<usize> = room(n)?;
        at.extend_from_slice(&starts[..n]);
        let (mut columns, mut values) = (filled(self.stored(), 0)?, filled(self.stored(), T::default())?);
        for (i, j, x) in self.iter() {
            (columns[at[j]], values[at[j]]) = (i as u32, x);
            at[j] += 1;
        }
        Ok(Sparse { shape: [n, m], starts, columns, values })
    }
}

/// Equal if the shapes are and all numbers are, whether a 0 is stored or not (NaN is equal to nothing).
impl<T: Number> PartialEq for Sparse<T> {
    fn eq(&self, o: &Sparse<T>) -> bool {
        let there = |t: &(usize, usize, T)| t.2 != T::default();
        self.shape == o.shape && self.iter().filter(there).eq(o.iter().filter(there))
    }
}

/// The shape, the type and how many numbers are stored; not the numbers.
impl<T: Number> fmt::Debug for Sparse<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Sparse({} x {}, {}, {} stored)",
            self.shape[0],
            self.shape[1],
            <T as Element>::dtype(),
            self.stored()
        )
    }
}
