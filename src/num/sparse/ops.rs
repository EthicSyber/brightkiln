//! Arithmetic and products of sparse matrices, and matrices put together from others.

use super::super::array::{count, ops::fine, room};
use super::super::element::Trouble;
use super::super::{Array, NumError, Number};
use super::{filled, no_memory, push, sized, Sparse};
use crate::imaging::Runner;
use std::ops::Range;

/// Products of fewer multiplications than this are done by one thread: starting others takes longer.
const ALONE: usize = 400_000;

/// The rows in `parts` pieces that have about as many numbers each.
fn split(starts: &[usize], parts: usize) -> Vec<Range<usize>> {
    let (m, all) = (starts.len() - 1, starts[starts.len() - 1]);
    let (mut out, mut from) = (Vec::with_capacity(parts), 0);
    for p in 1..=parts {
        let want = (all as u128 * p as u128 / parts as u128) as usize;
        let to = if p == parts { m } else { starts.partition_point(|&s| s < want).clamp(from, m) };
        if to > from {
            out.push(from..to);
        }
        from = to;
    }
    out
}

impl<T: Number> Sparse<T> {
    fn same_shape(&self, o: &Sparse<T>) -> Result<(), NumError> {
        if self.shape == o.shape {
            return Ok(());
        }
        Err(NumError::invalid(format!("sparse matrices of the shapes {:?} and {:?} do not match", self.shape, o.shape)))
    }

    /// Goes through the places stored in either.
    fn merge(&self, o: &Sparse<T>, what: &str, f: impl Fn(T, T, &mut Trouble) -> T) -> Result<Sparse<T>, NumError> {
        self.same_shape(o)?;
        let (mut out, mut t) = (Sparse::zeros(self.shape)?, Trouble::default());
        for i in 0..self.shape[0] {
            let ((ac, av), (bc, bv)) = (self.row(i), o.row(i));
            let (mut a, mut b) = (0, 0);
            while a < ac.len() || b < bc.len() {
                // (no column has the number that stands for none)
                let (ja, jb) = (ac.get(a).map_or(u32::MAX, |&j| j), bc.get(b).map_or(u32::MAX, |&j| j));
                let (mut x, mut y) = (T::default(), T::default());
                if ja <= jb {
                    x = av[a];
                    a += 1;
                }
                if jb <= ja {
                    y = bv[b];
                    b += 1;
                }
                push(&mut out.columns, ja.min(jb))?;
                push(&mut out.values, f(x, y, &mut t))?;
            }
            out.starts[i + 1] = out.columns.len();
        }
        fine::<T>(t, what)?;
        Ok(out)
    }

    /// The sum. What is stored in either is stored in it, also where it comes out as 0.
    pub fn add(&self, o: &Sparse<T>) -> Result<Sparse<T>, NumError> {
        self.merge(o, "add", |x, y, t| x.add_or(y, t))
    }

    /// The difference.
    pub fn sub(&self, o: &Sparse<T>) -> Result<Sparse<T>, NumError> {
        self.merge(o, "sub", |x, y, t| x.sub_or(y, t))
    }

    /// Each number times the one in the same place. ([`matmul_sparse`](Sparse::matmul_sparse) is the matrix product.) What is not stored in both is 0, also beside an
    /// infinite number or NaN.
    pub fn mul(&self, o: &Sparse<T>) -> Result<Sparse<T>, NumError> {
        self.same_shape(o)?;
        let (mut out, mut t) = (Sparse::zeros(self.shape)?, Trouble::default());
        for i in 0..self.shape[0] {
            let ((ac, av), (bc, bv)) = (self.row(i), o.row(i));
            let mut b = 0;
            for (&j, &x) in ac.iter().zip(av) {
                b += bc[b..].partition_point(|&k| k < j);
                if bc.get(b) == Some(&j) {
                    push(&mut out.columns, j)?;
                    push(&mut out.values, x.mul_or(bv[b], &mut t))?;
                }
            }
            out.starts[i + 1] = out.columns.len();
        }
        fine::<T>(t, "mul")?;
        Ok(out)
    }

    /// Every number times `by`.
    pub fn scale(&self, by: T) -> Result<Sparse<T>, NumError> {
        let mut t = Trouble::default();
        let out = self.map(|x| x.mul_or(by, &mut t))?;
        fine::<T>(t, "scale")?;
        Ok(out)
    }

    /// Each row times a number of its own.
    pub fn scale_rows(&self, by: &Array<T>) -> Result<Sparse<T>, NumError> {
        self.scale_each(by, 0)
    }

    /// Each column times a number of its own.
    pub fn scale_columns(&self, by: &Array<T>) -> Result<Sparse<T>, NumError> {
        self.scale_each(by, 1)
    }

    fn scale_each(&self, by: &Array<T>, axis: usize) -> Result<Sparse<T>, NumError> {
        if by.shape() != [self.shape[axis]] {
            return Err(NumError::invalid(format!(
                "an array of shape {:?} for the {} {} of a matrix",
                by.shape(),
                self.shape[axis],
                ["rows", "columns"][axis]
            )));
        }
        let (by, mut t) = (by.ordered()?, Trouble::default());
        let mut values = room(self.stored())?;
        values.extend(self.iter().map(|(i, j, x)| x.mul_or(by[[i, j][axis]], &mut t)));
        fine::<T>(t, "scale")?;
        self.with(values)
    }

    /// The matrix product with a list of numbers (a column), or with a full matrix.
    ///
    /// What is not stored is left out, so a 0 that is not there beside an infinite number or NaN in the other makes no NaN. Large products use all processor
    /// cores, and the result is the same bits with any number of them.
    pub fn matmul(&self, o: &Array<T>) -> Result<Array<T>, NumError> {
        let [m, n] = self.shape;
        let (k, shape) = match o.shape() {
            &[r] if r == n => (1, vec![m]),
            &[r, k] if r == n => (k, vec![m, k]),
            s => {
                return Err(NumError::invalid(format!(
                    "a matrix of shape {:?} times an array of shape {s:?}",
                    self.shape
                )))
            }
        };
        let mut out = filled(count(&shape, size_of::<T>())?, T::default())?;
        fine::<T>(self.multiply(&o.ordered()?, &mut out, k, 0), "matmul")?;
        Array::new(&shape, out)
    }

    /// `y = A x`, with `k` columns in `x` and `y`. 0 threads are as many as there are processors.
    pub(super) fn multiply(&self, x: &[T], y: &mut [T], k: usize, threads: usize) -> Trouble {
        let rows = |r: Range<usize>, y: &mut [T], t: &mut Trouble| {
            let mut trouble = *t;
            if k == 1 {
                for (i, y) in r.zip(y) {
                    let (c, v) = self.row(i);
                    let mut s = T::default();
                    for (&j, &a) in c.iter().zip(v) {
                        s = s.add_or(a.mul_or(x[j as usize], &mut trouble), &mut trouble);
                    }
                    *y = s;
                }
            } else {
                for (i, y) in r.zip(y.chunks_exact_mut(k)) {
                    y.fill(T::default());
                    let (c, v) = self.row(i);
                    for (&j, &a) in c.iter().zip(v) {
                        let x = &x[j as usize * k..][..k];
                        y.iter_mut().zip(x).for_each(|(y, &x)| *y = y.add_or(a.mul_or(x, &mut trouble), &mut trouble));
                    }
                }
            }
            *t = trouble;
        };
        if y.is_empty() {
            return Trouble::default();
        }
        let work = self.stored().saturating_mul(k);
        let threads = if work < ALONE && threads == 0 { 1 } else { Runner::new(threads).threads() };
        if threads == 1 {
            let mut t = Trouble::default();
            rows(0..self.shape[0], y, &mut t);
            return t;
        }
        let pieces = split(&self.starts, threads * 4);
        let mut troubles = vec![Trouble::default(); pieces.len()];
        let (mut parts, mut rest) = (Vec::with_capacity(pieces.len()), y);
        for (r, t) in pieces.into_iter().zip(&mut troubles) {
            let (own, more) = rest.split_at_mut(r.len() * k);
            rest = more;
            parts.push((r, own, t));
        }
        let done = Runner::new(threads).each(parts, |_, (r, y, t)| {
            rows(r, y, t);
            Ok(())
        });
        // (nothing in there fails)
        debug_assert!(done.is_ok());
        troubles.into_iter().fold(Trouble::default(), Trouble::and)
    }

    /// The matrix product with another sparse matrix, a sparse one.
    ///
    /// ```
    /// use brightkiln::num::sparse::Sparse;
    /// let a = Sparse::from_triplets([2, 2], [(0, 1, 2), (1, 0, 3)])?;
    /// assert_eq!(a.matmul_sparse(&a)?, Sparse::eye(2)?.scale(6)?);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn matmul_sparse(&self, o: &Sparse<T>) -> Result<Sparse<T>, NumError> {
        self.multiply_sparse(o, 0)
    }

    pub(super) fn multiply_sparse(&self, o: &Sparse<T>, threads: usize) -> Result<Sparse<T>, NumError> {
        let ([m, n], [r, k]) = (self.shape, o.shape);
        if n != r {
            return Err(NumError::invalid(format!("a matrix of shape {:?} times one of {:?}", self.shape, o.shape)));
        }
        let mut out = Sparse::zeros([m, k])?;
        let work = self.columns.iter().fold(0usize, |s, &j| s.saturating_add(o.row(j as usize).0.len()));
        if work == 0 {
            return Ok(out);
        }
        /// Some rows of the result.
        struct Part<T> {
            long: Vec<usize>,
            columns: Vec<u32>,
            values: Vec<T>,
            trouble: Trouble,
        }
        let rows = |rows: Range<usize>| -> Result<Part<T>, NumError> {
            let mut p =
                Part { long: room(rows.len())?, columns: Vec::new(), values: Vec::new(), trouble: Trouble::default() };
            // a full row to add up in, and the last row that had something in each place
            let (mut sum, mut last) = (filled(k, T::default())?, filled(k, u32::MAX)?);
            for i in rows {
                let from = p.columns.len();
                let (c, v) = self.row(i);
                for (&j, &a) in c.iter().zip(v) {
                    let (bc, bv) = o.row(j as usize);
                    for (&j, &b) in bc.iter().zip(bv) {
                        let (at, x) = (j as usize, a.mul_or(b, &mut p.trouble));
                        if last[at] == i as u32 {
                            sum[at] = sum[at].add_or(x, &mut p.trouble);
                        } else {
                            last[at] = i as u32;
                            sum[at] = x;
                            push(&mut p.columns, j)?;
                        }
                    }
                }
                let new = &mut p.columns[from..];
                new.sort_unstable();
                p.long.push(new.len());
                p.values.try_reserve(new.len()).map_err(|_| no_memory(from))?;
                p.values.extend(new.iter().map(|&j| sum[j as usize]));
            }
            Ok(p)
        };
        let threads = if work < ALONE && threads == 0 { 1 } else { Runner::new(threads).threads() };
        let pieces = if threads == 1 { std::iter::once(0..m).collect() } else { split(&self.starts, threads * 4) };
        let mut done: Vec<Result<Part<T>, NumError>> = Vec::new();
        if threads == 1 {
            done.extend(pieces.into_iter().map(rows));
        } else {
            let mut slots: Vec<Option<Result<Part<T>, NumError>>> = pieces.iter().map(|_| None).collect();
            let ran = Runner::new(threads).each(pieces.into_iter().zip(&mut slots).collect(), |_, (r, slot)| {
                *slot = Some(rows(r));
                Ok(())
            });
            debug_assert!(ran.is_ok());
            done.extend(slots.into_iter().flatten());
        }
        let parts = done.into_iter().collect::<Result<Vec<_>, _>>()?;
        fine::<T>(parts.iter().fold(Trouble::default(), |t, p| t.and(p.trouble)), "matmul")?;
        let all = parts.iter().map(|p| p.values.len()).sum();
        (out.columns, out.values) = (room(all)?, room(all)?);
        let (mut i, mut at) = (0, 0);
        for p in parts {
            for long in p.long {
                i += 1;
                at += long;
                out.starts[i] = at;
            }
            out.columns.extend(p.columns);
            out.values.extend(p.values);
        }
        Ok(out)
    }

    /// Some of the rows, in the order given; one can be there more than once.
    pub fn select_rows(&self, rows: &[usize]) -> Result<Sparse<T>, NumError> {
        let [m, n] = self.shape;
        if let Some(i) = rows.iter().find(|&&i| i >= m) {
            return Err(NumError::invalid(format!("there is no row {i} in a matrix of {m} x {n}")));
        }
        let mut out = Sparse::zeros([rows.len(), n])?;
        let all = rows.iter().fold(0usize, |s, &i| s.saturating_add(self.row(i).0.len()));
        (out.columns, out.values) = (room(all)?, room(all)?);
        for (k, &i) in rows.iter().enumerate() {
            let (c, v) = self.row(i);
            out.columns.extend_from_slice(c);
            out.values.extend_from_slice(v);
            out.starts[k + 1] = out.columns.len();
        }
        Ok(out)
    }

    /// Some of the columns, in the order given.
    pub fn select_columns(&self, columns: &[usize]) -> Result<Sparse<T>, NumError> {
        let [m, n] = self.shape;
        if let Some(j) = columns.iter().find(|&&j| j >= n) {
            return Err(NumError::invalid(format!("there is no column {j} in a matrix of {m} x {n}")));
        }
        self.transpose()?.select_rows(columns)?.transpose()
    }

    /// A matrix put together from others, given as rows of blocks. `None` is a block of zeros; each row and column of blocks needs one that is there, to
    /// know its size.
    ///
    /// ```
    /// use brightkiln::num::sparse::Sparse;
    /// let a = Sparse::from_triplets([1, 2], [(0, 1, 5)])?;
    /// // the equations of a minimum under conditions: the conditions beside and below
    /// let all = Sparse::from_blocks(&[&[Some(&Sparse::eye(2)?), Some(&a.transpose()?)], &[Some(&a), None]])?;
    /// assert_eq!(all.to_array()?.to_vec(), [1, 0, 0, 0, 1, 5, 0, 5, 0]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn from_blocks(blocks: &[&[Option<&Sparse<T>>]]) -> Result<Sparse<T>, NumError> {
        let wide = blocks.first().map_or(0, |r| r.len());
        if blocks.iter().any(|r| r.len() != wide) {
            return Err(NumError::invalid("rows of blocks that are not equally long"));
        }
        let size = |what: &str, k: usize, all: Vec<usize>| match all[..] {
            [] => Err(NumError::invalid(format!("{what} {k} of the blocks has none"))),
            [n, ref more @ ..] if more.iter().all(|&m| m == n) => Ok(n),
            _ => Err(NumError::invalid(format!("the blocks in {what} {k} are not of one size"))),
        };
        let mut high = Vec::with_capacity(blocks.len());
        for (k, row) in blocks.iter().enumerate() {
            high.push(size("row", k, row.iter().flatten().map(|b| b.shape[0]).collect())?);
        }
        // (where each column of blocks begins)
        let mut left = vec![0usize];
        for k in 0..wide {
            let n = size("column", k, blocks.iter().filter_map(|r| r[k]).map(|b| b.shape[1]).collect())?;
            left.push(left[k].saturating_add(n));
        }
        let shape = sized([high.iter().fold(0usize, |s, &n| s.saturating_add(n)), left[wide]])?;
        let all = blocks.iter().flat_map(|r| r.iter().flatten()).map(|b| b.stored()).sum();
        let (mut starts, mut columns, mut values) = (room(shape[0] + 1)?, room(all)?, room(all)?);
        starts.push(0);
        for (row, &high) in blocks.iter().zip(&high) {
            for i in 0..high {
                for (b, &left) in row.iter().zip(&left) {
                    let (c, v) = b.map_or((&[][..], &[][..]), |b| b.row(i));
                    columns.extend(c.iter().map(|&j| j + left as u32));
                    values.extend_from_slice(v);
                }
                starts.push(columns.len());
            }
        }
        Ok(Sparse { shape, starts, columns, values })
    }

    /// Kronecker's product: each number of this matrix becomes a block, the other matrix times that number. With the matrix of a line and ones on the diagonal it makes those
    /// of grids.
    ///
    /// ```
    /// use brightkiln::num::{sparse::Sparse, Array};
    /// let (side, middle) = (Array::scalar(-1.0), Array::scalar(2.0));
    /// let line = Sparse::from_diagonals([30, 30], &[(-1, &side), (0, &middle), (1, &side)])?;
    /// let ones = Sparse::eye(30)?;
    /// // each of 30 x 30 points, less its four neighbours
    /// let grid = line.kronecker(&ones)?.add(&ones.kronecker(&line)?)?;
    /// assert_eq!((grid.shape(), grid.get(31, 31), grid.get(31, 1)), ([900, 900], Some(4.0), Some(-1.0)));
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn kronecker(&self, o: &Sparse<T>) -> Result<Sparse<T>, NumError> {
        let ([m, n], [p, q]) = (self.shape, o.shape);
        let shape = sized([m.saturating_mul(p), n.saturating_mul(q)])?;
        let all = self.stored().saturating_mul(o.stored());
        let (mut starts, mut columns, mut values) = (room(shape[0] + 1)?, room(all)?, room(all)?);
        let mut t = Trouble::default();
        starts.push(0);
        for i in 0..m {
            let (ac, av) = self.row(i);
            for r in 0..p {
                let (bc, bv) = o.row(r);
                for (&j, &a) in ac.iter().zip(av) {
                    columns.extend(bc.iter().map(|&c| j * q as u32 + c));
                    values.extend(bv.iter().map(|&b| a.mul_or(b, &mut t)));
                }
                starts.push(columns.len());
            }
        }
        fine::<T>(t, "kronecker")?;
        Ok(Sparse { shape, starts, columns, values })
    }
}
