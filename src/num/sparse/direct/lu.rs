//! `L U` of a sparse matrix, column by column (Gilbert and Peierls, 1988).

use super::super::super::linalg::{determinant, exponent, log, swaps, unsure, Linear, Work};
use super::super::super::{Array, Element, NumError};
use super::super::{filled, push, room, Sparse};
use super::{by, each_column, order, part, singular, square, Columns};
use crate::ErrorKind;

const NONE: u32 = u32::MAX;

/// A number on the diagonal is taken as pivot if it is at least this part of the largest in its column: the order that keeps the triangles sparse counts on the diagonal.
/// What that costs in digits is won back in [`Lu::solve`], and if not, the largest are taken after all.
const ENOUGH: f64 = 0.01;

/// A square matrix taken apart into two sparse triangles, by [`lu`].
#[derive(Clone, Debug)]
pub struct Lu<T: Linear> {
    t: Triangles<T::Work>,
    /// The matrix, times the powers of 2 below.
    a: Sparse<T::Work>,
    columns: Vec<usize>,
    row_scale: Vec<i32>,
    column_scale: Vec<i32>,
}

#[derive(Clone, Debug)]
struct Triangles<W> {
    /// Below the diagonal, which is all ones.
    lower: Columns<W>,
    /// Above the diagonal.
    upper: Columns<W>,
    pivots: Vec<W>,
    rows: Vec<usize>,
}

/// Takes a square matrix apart into triangles, with its rows and columns in an order that keeps them sparse and the rounding small. With the result, equations with
/// this matrix are quick to solve, one right side after another. For a symmetric matrix with only positive eigenvalues, [`cholesky`](super::cholesky) takes half the time and memory.
///
/// An error if the matrix is singular, or so nearly that its last digits decide what a solution is.
///
/// ```
/// use brightkiln::num::{sparse::{self, Sparse}, Array};
/// let a = Sparse::from_triplets([3, 3], [(0, 1, 2.0), (1, 0, 4.0), (1, 2, 1.0), (2, 2, 8.0)])?;
/// let lu = sparse::lu(&a)?;
/// assert_eq!(lu.solve(&Array::from(vec![2.0, 9.0, 8.0]))?.to_vec(), [2.0, 1.0, 1.0]);
/// assert_eq!(lu.det(), -64.0);
/// assert_eq!(lu.lower()?.matmul_sparse(&lu.upper()?)?, a.select_rows(lu.rows())?.select_columns(lu.columns())?);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn lu<T: Linear>(a: &Sparse<T>) -> Result<Lu<T>, NumError> {
    square(a)?;
    let n = a.shape[0];
    let mut a = a.map(T::up)?;
    let (row_scale, column_scale) = scales(&a)?;
    for (i, e) in row_scale.iter().enumerate() {
        for k in a.starts[i]..a.starts[i + 1] {
            a.values[k] = by(a.values[k], e + column_scale[a.columns[k] as usize]);
        }
    }
    let t = a.transpose()?;
    let diagonal = mirrored(&a, &t);
    let mut columns =
        order::find(if diagonal { order::both_ways(&a, false)? } else { order::columns_together(&a, &t)? })?;
    let mut lu = None;
    for enough in [ENOUGH, 1.0] {
        if enough < 1.0 && !diagonal {
            continue;
        }
        let Some(triangles) = factor(&t, &columns, diagonal.then_some(enough))? else { continue };
        let made = Lu { t: triangles, a, columns, row_scale: Vec::new(), column_scale: Vec::new() };
        // does it find what is known?
        let (mut x, mut ones) = (filled(n, T::Work::default())?, filled(n, T::Work::one())?);
        ones.iter_mut().skip(1).step_by(2).for_each(|x| *x = x.times(-0.75));
        made.a.multiply(&ones, &mut x, 1, 0);
        if made.near(&mut x).is_ok() {
            lu = Some(made);
            break;
        }
        (a, columns) = (made.a, made.columns);
    }
    let mut lu: Lu<T> = lu.ok_or_else(singular)?;
    let mut long = room(n)?;
    long.extend((0..n).map(|i| lu.a.row(i).1.iter().fold(0.0, |s, x| s + x.abs())));
    let by_rows = |x: &mut [T::Work]| x.iter_mut().zip(&long).for_each(|(x, &r): (&mut T::Work, &f64)| *x = x.times(r));
    let (mut y, mut z) = (filled(n, T::Work::default())?, filled(n, T::Work::default())?);
    let nearly = unsure(
        n,
        |x| {
            lu.adjoint(x, &mut y);
            by_rows(x);
            Ok(())
        },
        |x| {
            by_rows(x);
            lu.both(x, &mut z);
            Ok(())
        },
    )?;
    if nearly {
        return Err(singular());
    }
    (lu.row_scale, lu.column_scale) = (row_scale, column_scale);
    Ok(lu)
}

/// Powers of 2 for rows and columns that bring all numbers near 1, as far as that goes: equations can mix units in which one is a million times the other, and nothing
/// else says which number is small (Curtis and Reid, 1972). Then the largest of each row, and after that of each column, is from 1 to 2. An error if a row or column is all 0.
fn scales<W: Work>(a: &Sparse<W>) -> Result<(Vec<i32>, Vec<i32>), NumError> {
    let n = a.shape[0];
    let size = |x: &W| if part(*x) > 0.0 { Some(exponent(part(*x))) } else { None };
    let (mut rows, mut columns) = (filled(n, 0i32)?, filled(n, 0i32)?);
    let sizes = || a.values.iter().filter_map(size);
    let spread = sizes().max().unwrap_or(0) - sizes().min().unwrap_or(0);
    if spread > 16 {
        let (mut sum, mut many) = (filled(n, 0i64)?, filled(n, 0i64)?);
        let middle = |sum: i64, many: i64| if many > 0 { -(sum as f64 / many as f64).round() as i32 } else { 0 };
        for _ in 0..10 {
            for (i, row) in rows.iter_mut().enumerate() {
                let (c, v) = a.row(i);
                let all = c.iter().zip(v).filter_map(|(&j, x)| size(x).map(|e| i64::from(e + columns[j as usize])));
                let (s, m) = all.fold((0, 0), |(s, m), e| (s + e, m + 1));
                *row = middle(s, m);
            }
            sum.fill(0);
            many.fill(0);
            for (i, j, x) in a.iter() {
                if let Some(e) = size(&x) {
                    sum[j] += i64::from(e + rows[i]);
                    many[j] += 1;
                }
            }
            columns.iter_mut().zip(sum.iter().zip(&many)).for_each(|(c, (&s, &m))| *c = middle(s, m));
        }
    }
    let mut top = filled(n, i32::MIN)?;
    for (i, row) in rows.iter_mut().enumerate() {
        let (c, v) = a.row(i);
        let most = c.iter().zip(v).filter_map(|(&j, x)| size(x).map(|e| e + columns[j as usize])).max();
        *row = -most.ok_or_else(singular)?;
        for (&j, x) in c.iter().zip(v) {
            if let Some(e) = size(x) {
                let j = j as usize;
                top[j] = top[j].max(e + *row);
            }
        }
    }
    if top.contains(&i32::MIN) {
        return Err(singular());
    }
    columns.iter_mut().zip(top).for_each(|(c, t)| *c = -t);
    Ok((rows, columns))
}

/// Are most numbers stored on both sides of the diagonal, and nearly all of the diagonal?
fn mirrored<W: Work>(a: &Sparse<W>, t: &Sparse<W>) -> bool {
    let (mut both, mut middle, n) = (0, 0, a.shape[0]);
    for i in 0..n {
        let (mut x, mut y) = (a.row(i).0.iter().peekable(), t.row(i).0.iter().peekable());
        while let (Some(&&p), Some(&&q)) = (x.peek(), y.peek()) {
            if p == q {
                both += 1;
                middle += usize::from(p as usize == i);
            }
            if p <= q {
                x.next();
            }
            if q <= p {
                y.next();
            }
        }
    }
    middle >= n - n / 10 && (both - middle) * 2 >= a.stored() - middle
}

/// `t` is the matrix column by column. With `enough`, the diagonal is the pivot where it is at least that part of the largest. `None` if a column has no pivot.
fn factor<W: Work>(t: &Sparse<W>, order: &[usize], enough: Option<f64>) -> Result<Option<Triangles<W>>, NumError> {
    let n = order.len();
    let empty = || -> Result<Columns<W>, NumError> {
        let mut starts = room(n + 1)?;
        starts.push(0);
        Ok(Columns { starts, rows: Vec::new(), values: Vec::new() })
    };
    // (the rows of `lower` are the matrix's own until the end)
    let (mut lower, mut upper) = (empty()?, empty()?);
    let (mut pivots, mut rows): (Vec<W>, Vec<usize>) = (room(n)?, room(n)?);
    // which pivot each row became
    let mut became = filled(n, NONE)?;
    let (mut seen, mut x) = (filled(n, NONE)?, filled(n, W::default())?);
    // Columns of L with the same rows, but for their pivots, go together as a group: where each begins (the last ends where L does), the group of each column, and in
    // which of its columns the search came in, and for which column.
    let (mut groups, mut group): (Vec<usize>, Vec<u32>) = (room(n)?, room(n)?);
    let (mut entry, mut visited) = (filled(n, 0u32)?, filled(n, NONE)?);
    // the way to where the search is: a group, and how far into its rows
    let mut way: Vec<(u32, usize)> = room(n)?;
    let (mut old, mut new): (Vec<u32>, Vec<u32>) = (room(n)?, room(n)?);
    let (mut d, mut sum) = (room(n)?, Vec::new());
    for (k, &column) in order.iter().enumerate() {
        let (at, numbers) = t.row(column);
        old.clear();
        new.clear();
        let after = |g: u32| groups.get(g as usize + 1).copied().unwrap_or(k);
        // every row that the column's own lead to, through the columns of L
        let mut visit = |i: u32, way: &mut Vec<(u32, usize)>| {
            let j = became[i as usize];
            if j == NONE {
                if seen[i as usize] != k as u32 {
                    seen[i as usize] = k as u32;
                    new.push(i);
                }
                return;
            }
            let g = group[j as usize] as usize;
            if visited[g] != k as u32 {
                (visited[g], entry[g]) = (k as u32, j);
                way.push((g as u32, 0));
            } else {
                entry[g] = entry[g].min(j);
            }
        };
        for &i in at {
            visit(i, &mut way);
            while let Some((g, from)) = way.last_mut() {
                let last = after(*g) - 1;
                match lower.rows[lower.starts[last]..lower.starts[last + 1]].get(*from) {
                    Some(&i) => {
                        *from += 1;
                        visit(i, &mut way);
                    }
                    None => {
                        old.push(*g);
                        way.pop();
                    }
                }
            }
        }
        at.iter().zip(numbers).for_each(|(&i, &a)| x[i as usize] = a);
        for &g in old.iter().rev() {
            let (from, to) = (entry[g as usize] as usize, after(g));
            d.clear();
            d.extend(rows[from..to].iter().map(|&i| std::mem::take(&mut x[i])));
            lower.within(from, &mut d, |_, x| x);
            lower.below(from, lower.starts[to] - lower.starts[to - 1], &d, &mut x, &mut sum)?;
            for (j, &u) in (from..to).zip(&d).filter(|(_, &u)| u != W::default()) {
                push(&mut upper.rows, j as u32)?;
                push(&mut upper.values, u)?;
            }
        }
        upper.starts.push(upper.rows.len());
        let size = |i: usize| x[i].re().abs() + x[i].im().abs();
        let (mut row, mut top) = (0, 0.0);
        for &i in &new {
            if size(i as usize) > top {
                (row, top) = (i as usize, size(i as usize));
            }
        }
        if top == 0.0 || !top.is_finite() {
            return Ok(None);
        }
        if enough.is_some_and(|e| became[column] == NONE && seen[column] == k as u32 && size(column) >= e * top) {
            row = column;
        }
        let pivot = x[row];
        became[row] = k as u32;
        pivots.push(pivot);
        rows.push(row);
        x[row] = W::default();
        // Does it go with the column before? That one's rows are all here, if the search came by; so if there are as many, they are the same.
        let before = if k > 0 { lower.starts[k - 1]..lower.starts[k] } else { 0..0 };
        let same = k > 0 && visited[group[k - 1] as usize] == k as u32 && before.len() == new.len();
        if same {
            let p = lower.rows[before.clone()].iter().position(|&i| i as usize == row).unwrap_or(0);
            for j in groups[groups.len() - 1]..k {
                let first = lower.starts[j] + (k - 1 - j);
                lower.rows.swap(first, first + p);
                lower.values.swap(first, first + p);
            }
            new.clear();
            new.extend_from_slice(&lower.rows[before.start + 1..before.end]);
        } else {
            groups.push(k);
        }
        group.push(groups.len() as u32 - 1);
        for &i in new.iter().filter(|&&i| i as usize != row) {
            push(&mut lower.rows, i)?;
            push(&mut lower.values, std::mem::take(&mut x[i as usize]) / pivot)?;
        }
        lower.starts.push(lower.rows.len());
    }
    lower.rows.iter_mut().for_each(|i| *i = became[*i as usize]);
    Ok(Some(Triangles { lower, upper, pivots, rows }))
}

impl<T: Linear> Lu<T> {
    /// `x` becomes the solution for the right side `x`, as good as the triangles give it at once.
    fn both(&self, x: &mut [T::Work], y: &mut [T::Work]) {
        let t = &self.t;
        y.iter_mut().zip(&t.rows).for_each(|(y, &i)| *y = x[i]);
        for k in 0..y.len() {
            if y[k] != T::Work::default() {
                t.lower.take(k, y[k], y);
            }
        }
        for k in (0..y.len()).rev() {
            y[k] = y[k] / t.pivots[k];
            t.upper.take(k, y[k], y);
        }
        self.columns.iter().zip(y).for_each(|(&j, &mut y)| x[j] = y);
    }

    /// The same for the conjugate transpose of the matrix.
    fn adjoint(&self, x: &mut [T::Work], y: &mut [T::Work]) {
        let t = &self.t;
        y.iter_mut().zip(&self.columns).for_each(|(y, &j)| *y = x[j]);
        for k in 0..y.len() {
            y[k] = (y[k] - t.upper.dot(k, y)) / t.pivots[k].conj();
        }
        for k in (0..y.len()).rev() {
            y[k] = y[k] - t.lower.dot(k, y);
        }
        t.rows.iter().zip(y).for_each(|(&i, &mut y)| x[i] = y);
    }

    /// The same as `both`, and then what is left over solved for too, until nothing is to be won. An error if too much is left.
    fn near(&self, x: &mut [T::Work]) -> Result<(), NumError> {
        let n = x.len();
        let zero = T::Work::default();
        let (mut b, mut y, mut r, mut best) = (room(n)?, filled(n, zero)?, filled(n, zero)?, filled(n, zero)?);
        b.extend_from_slice(x);
        self.both(x, &mut y);
        let mut least = (f64::INFINITY, f64::INFINITY);
        for round in 0..6 {
            // what is left in each row beside the numbers it comes from, and the same over all rows
            let (mut most, mut top, mut beside) = (0.0f64, 0.0f64, 0.0f64);
            let mut fine = true;
            for i in 0..n {
                let (c, v) = self.a.row(i);
                let start = (b[i], part(b[i]));
                let (left, size) = c.iter().zip(v).fold(start, |(s, t), (&j, &a)| {
                    let p = a * x[j as usize];
                    (s - p, t + part(p))
                });
                r[i] = left;
                let left = part(left);
                fine &= left.is_finite() && size.is_finite();
                if size > 0.0 {
                    most = most.max(left / size);
                }
                (top, beside) = (top.max(left), beside.max(size));
            }
            if !fine || most >= least.0 * 0.5 {
                // (no nearer: what there was)
                if least.0.is_finite() && (!fine || most > least.0) {
                    x.copy_from_slice(&best);
                } else if fine {
                    least = (most, top / beside);
                }
                break;
            }
            least = (most, if beside > 0.0 { top / beside } else { 0.0 });
            if most <= 2.0 * f64::EPSILON || round == 5 {
                break;
            }
            best.copy_from_slice(x);
            self.both(&mut r, &mut y);
            x.iter_mut().zip(&r).for_each(|(x, &r)| *x = *x + r);
        }
        if least.1 <= 1e-13 {
            return Ok(());
        }
        Err(NumError::new(
            ErrorKind::Limit,
            format!("the solution lost its digits on the way: {:.1e} of the right side is left over", least.1),
        ))
    }

    /// The solution of `A x = b`, for a list `b` or for each column of a matrix.
    pub fn solve(&self, b: &Array<T>) -> Result<Array<T>, NumError> {
        each_column(b, (&self.row_scale, &self.column_scale), |x| self.near(x))
    }

    /// The lower triangle `L`, with ones on its diagonal: `L U` is the matrix with its rows in the order [`rows`](Lu::rows) and its columns in the order
    /// [`columns`](Lu::columns).
    pub fn lower(&self) -> Result<Sparse<T>, NumError> {
        let e = |k: usize| self.row_scale[self.t.rows[k]];
        self.t.lower.matrix(|_| T::Work::one(), |i, k, x| by(x, e(k) - e(i)))
    }

    /// The upper triangle `U`.
    pub fn upper(&self) -> Result<Sparse<T>, NumError> {
        self.t.upper.matrix(
            |k| self.t.pivots[k],
            |i, k, x| by(x, -self.row_scale[self.t.rows[i]] - self.column_scale[self.columns[k]]),
        )
    }

    /// Which row of the matrix each row of `L U` is.
    pub fn rows(&self) -> &[usize] {
        &self.t.rows
    }

    /// Which column of the matrix each column of `L U` is.
    pub fn columns(&self) -> &[usize] {
        &self.columns
    }

    /// How many numbers the two triangles have, without the ones on the diagonal of `L`.
    pub fn stored(&self) -> usize {
        self.t.lower.values.len() + self.t.upper.values.len() + self.t.pivots.len()
    }

    /// The determinant of the matrix without its scales, near 1, and the power of 2 it is to be taken times.
    fn product(&self) -> (T::Work, i64) {
        let (d, e) = determinant(self.t.pivots.iter().copied());
        let scales = self.row_scale.iter().chain(&self.column_scale).fold(0, |s, &e| s + i64::from(e));
        (if swaps(&self.t.rows) != swaps(&self.columns) { -d } else { d }, e - scales)
    }

    /// The determinant: infinite if it is too large for the type, and 0 if it is too small.
    pub fn det(&self) -> T {
        let (d, e) = self.product();
        T::down(by(by(d, 0), e.clamp(-2040, 2040) as i32))
    }

    /// The determinant as its sign (for complex numbers, a number at distance 1 from 0) and the natural logarithm of its size, which stay in range for matrices of any size.
    pub fn ln_det(&self) -> (T, f64) {
        let (d, e) = self.product();
        let size = d.abs();
        (T::down(d.times(1.0 / size)), log(size, e))
    }
}
