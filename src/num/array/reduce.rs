//! One number from many: of the whole array, or of each line along an axis.

use super::super::element::{pairwise, Element, Number, Real, Trouble};
use super::super::NumError;
use super::ops::fine;
use super::{axis_of, nth, room, runs, Array};

/// A line of elements along an axis.
#[derive(Clone, Copy)]
pub(in crate::num) struct Line<'a, T> {
    data: &'a [T],
    start: usize,
    step: isize,
    len: usize,
}

impl<T: Copy> Line<'_, T> {
    #[inline(always)]
    pub(super) fn at(&self, i: usize) -> T {
        self.data[nth(self.start, self.step, i)]
    }

    #[inline(always)]
    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(in crate::num) fn iter(&self) -> impl Iterator<Item = T> + '_ {
        (0..self.len).map(|i| self.at(i))
    }
}

fn whole<T: Element>(data: &[T]) -> Line<'_, T> {
    Line { data, start: 0, step: 1, len: data.len() }
}

/// Runs `f` with the line's elements: straight from memory if they lie side by side, which is faster.
macro_rules! of_line {
    ($l:expr, $get:ident, $n:ident => $body:expr) => {{
        let l = $l;
        let $n = l.len;
        if l.step == 1 && l.len > 0 {
            let s = &l.data[l.start..l.start + l.len];
            let $get = |i: usize| s[i];
            $body
        } else {
            let $get = |i: usize| l.at(i);
            $body
        }
    }};
}

fn sum_line<T: Number>(l: Line<'_, T>, t: &mut Trouble) -> T::Sum {
    of_line!(l, get, n => T::sum_of(n, get, t))
}

fn product_line<T: Number>(l: Line<'_, T>, t: &mut Trouble) -> T::Sum {
    l.iter().fold(T::Sum::one(), |p, v| p.mul_or(v.to_sum(), t))
}

fn mean_line<T: Real>(l: Line<'_, T>) -> f64 {
    of_line!(l, get, n => pairwise(n, &|i| get(i).to_f64()) / n as f64)
}

fn var_line<T: Real>(l: Line<'_, T>, ddof: usize) -> f64 {
    let m = mean_line(l);
    // (the second sum would be 0 but for rounding in the mean, which it takes out)
    let (sq, off) = of_line!(l, get, n => (
        pairwise(n, &|i| (get(i).to_f64() - m) * (get(i).to_f64() - m)),
        pairwise(n, &|i| get(i).to_f64() - m)
    ));
    let n = l.len as f64;
    let left = n - ddof as f64;
    if left <= 0.0 {
        return f64::NAN;
    }
    (sq - off * off / n) / left
}

/// Where the first of the smallest (or the largest) is; the first NaN, if there is one.
fn best_line<T: Real>(l: Line<'_, T>, better: impl Fn(T, T) -> bool) -> usize {
    let mut best = 0;
    for i in 0..l.len {
        let v = l.at(i);
        if v.is_nan() {
            return i;
        }
        if better(v, l.at(best)) {
            best = i;
        }
    }
    best
}

fn some(n: usize, what: &str) -> Result<(), NumError> {
    if n == 0 {
        return Err(NumError::invalid(format!("{what} of no elements")));
    }
    Ok(())
}

impl<T: Element> Array<T> {
    /// What `f` gives for each line along an axis; the axis goes away.
    pub(in crate::num) fn each_line<U: Element>(
        &self,
        axis: isize,
        mut f: impl FnMut(Line<'_, T>) -> U,
    ) -> Result<(usize, Array<U>), NumError> {
        let axis = axis_of(axis, self.ndim())?;
        let (mut shape, mut strides) = (self.shape.clone(), self.strides.clone());
        let (len, step) = (shape.remove(axis), strides.remove(axis));
        let mut out = room(super::count(&shape, std::mem::size_of::<U>())?)?;
        runs(&shape, [&strides], [self.offset], |[at], [s], n| {
            out.extend((0..n).map(|i| f(Line { data: &self.data, start: nth(at, s, i), step, len })));
        });
        Ok((len, Array::raw(shape, out)))
    }
}

impl<T: Number> Array<T> {
    /// The sum. Whole numbers are added up as `i64` or `u64`; floating-point ones in pairs of halves, which keeps rounding errors small, and always in
    /// the same order. 0 for no elements.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// assert_eq!(Array::from(vec![200u8, 100]).sum()?, 300u64);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn sum(&self) -> Result<T::Sum, NumError> {
        let mut t = Trouble::default();
        let s = sum_line(whole(&self.ordered()?), &mut t);
        fine::<T::Sum>(t, "sum")?;
        Ok(s)
    }

    /// The sum of each line along an axis.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::new(&[2, 3], vec![1i64, 2, 3, 4, 5, 6])?;
    /// assert_eq!((a.sum_axis(0)?.to_vec(), a.sum_axis(1)?.to_vec()), (vec![5, 7, 9], vec![6, 15]));
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn sum_axis(&self, axis: isize) -> Result<Array<T::Sum>, NumError> {
        let mut t = Trouble::default();
        let out = self.each_line(axis, |l| sum_line(l, &mut t))?.1;
        fine::<T::Sum>(t, "sum_axis")?;
        Ok(out)
    }

    /// The product of all elements; 1 for none.
    pub fn product(&self) -> Result<T::Sum, NumError> {
        let mut t = Trouble::default();
        let p = product_line(whole(&self.ordered()?), &mut t);
        fine::<T::Sum>(t, "product")?;
        Ok(p)
    }

    /// The product of each line along an axis.
    pub fn product_axis(&self, axis: isize) -> Result<Array<T::Sum>, NumError> {
        let mut t = Trouble::default();
        let out = self.each_line(axis, |l| product_line(l, &mut t))?.1;
        fine::<T::Sum>(t, "product_axis")?;
        Ok(out)
    }

    fn running(
        &self,
        axis: isize,
        what: &str,
        f: impl Fn(T::Sum, T::Sum, &mut Trouble) -> T::Sum,
    ) -> Result<Array<T::Sum>, NumError> {
        let mut t = Trouble::default();
        let mut data = room(self.len())?;
        self.each_line(axis, |l| {
            let mut s = None;
            data.extend(l.iter().map(|v| {
                let v = s.map_or(v.to_sum(), |s| f(s, v.to_sum(), &mut t));
                s = Some(v);
                v
            }));
            false
        })?;
        fine::<T::Sum>(t, what)?;
        // the lines are the last axis now: back to where it was
        let axis = axis_of(axis, self.ndim())?;
        self.line_shape(axis, data)
    }

    /// The sums so far along an axis.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// assert_eq!(Array::from(vec![1i64, 2, 3]).running_sum(0)?.to_vec(), [1, 3, 6]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn running_sum(&self, axis: isize) -> Result<Array<T::Sum>, NumError> {
        self.running(axis, "running_sum", T::Sum::add_or)
    }

    /// The products so far along an axis.
    pub fn running_product(&self, axis: isize) -> Result<Array<T::Sum>, NumError> {
        self.running(axis, "running_product", T::Sum::mul_or)
    }
}

impl<T: Element> Array<T> {
    /// An array of this one's shape from its lines along `axis`, one after the other.
    pub(super) fn line_shape<U: Element>(&self, axis: usize, data: Vec<U>) -> Result<Array<U>, NumError> {
        let mut shape = self.shape.clone();
        let len = shape.remove(axis);
        shape.push(len);
        let out = Array::raw(shape, data);
        let last = self.ndim() - 1;
        let order: Vec<isize> = (0..=last)
            .map(|i| match i.cmp(&axis) {
                std::cmp::Ordering::Less => i as isize,
                std::cmp::Ordering::Equal => last as isize,
                std::cmp::Ordering::Greater => i as isize - 1,
            })
            .collect();
        out.permute(&order)?.compact()
    }
}

impl<T: Real> Array<T> {
    /// The mean; an error for no elements.
    pub fn mean(&self) -> Result<f64, NumError> {
        some(self.len(), "the mean")?;
        Ok(mean_line(whole(&self.ordered()?)))
    }

    /// The mean of each line along an axis.
    pub fn mean_axis(&self, axis: isize) -> Result<Array<f64>, NumError> {
        some(self.shape[axis_of(axis, self.ndim())?], "the mean")?;
        Ok(self.each_line(axis, mean_line)?.1)
    }

    /// The variance: the mean of the squared distances from the mean. The sum is divided by the number of elements less `ddof`: 0 if these are all there is, as
    /// NumPy has it by default, 1 if they are a sample of more.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::from(vec![1.0, 2.0, 3.0, 4.0]);
    /// assert_eq!((a.var(0)?, a.var(1)?), (1.25, 5.0 / 3.0));
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn var(&self, ddof: usize) -> Result<f64, NumError> {
        some(self.len(), "the variance")?;
        Ok(var_line(whole(&self.ordered()?), ddof))
    }

    /// The variance of each line along an axis.
    pub fn var_axis(&self, axis: isize, ddof: usize) -> Result<Array<f64>, NumError> {
        some(self.shape[axis_of(axis, self.ndim())?], "the variance")?;
        Ok(self.each_line(axis, |l| var_line(l, ddof))?.1)
    }

    /// The standard deviation: the square root of [`var`](Array::var).
    pub fn std(&self, ddof: usize) -> Result<f64, NumError> {
        Ok(self.var(ddof)?.sqrt())
    }

    /// The standard deviation of each line along an axis.
    pub fn std_axis(&self, axis: isize, ddof: usize) -> Result<Array<f64>, NumError> {
        self.var_axis(axis, ddof)?.sqrt()
    }

    /// The smallest element; NaN if one is. An error for no elements.
    pub fn min(&self) -> Result<T, NumError> {
        let s = self.ordered()?;
        Ok(s[self.argmin()?])
    }

    /// The largest element; NaN if one is. An error for no elements.
    pub fn max(&self) -> Result<T, NumError> {
        let s = self.ordered()?;
        Ok(s[self.argmax()?])
    }

    /// Where the smallest element is, counted through the array in order; the first, if there are several, and the first NaN, if there is one.
    pub fn argmin(&self) -> Result<usize, NumError> {
        some(self.len(), "the smallest")?;
        Ok(best_line(whole(&self.ordered()?), |a, b| a < b))
    }

    /// Where the largest element is; see [`argmin`](Array::argmin).
    pub fn argmax(&self) -> Result<usize, NumError> {
        some(self.len(), "the largest")?;
        Ok(best_line(whole(&self.ordered()?), |a, b| a > b))
    }

    /// The smallest of each line along an axis.
    pub fn min_axis(&self, axis: isize) -> Result<Array<T>, NumError> {
        some(self.shape[axis_of(axis, self.ndim())?], "the smallest")?;
        Ok(self.each_line(axis, |l| l.at(best_line(l, |a, b| a < b)))?.1)
    }

    /// The largest of each line along an axis.
    pub fn max_axis(&self, axis: isize) -> Result<Array<T>, NumError> {
        some(self.shape[axis_of(axis, self.ndim())?], "the largest")?;
        Ok(self.each_line(axis, |l| l.at(best_line(l, |a, b| a > b)))?.1)
    }

    /// Where along an axis the smallest of each line is.
    pub fn argmin_axis(&self, axis: isize) -> Result<Array<i64>, NumError> {
        some(self.shape[axis_of(axis, self.ndim())?], "the smallest")?;
        Ok(self.each_line(axis, |l| best_line(l, |a, b| a < b) as i64)?.1)
    }

    /// Where along an axis the largest of each line is.
    pub fn argmax_axis(&self, axis: isize) -> Result<Array<i64>, NumError> {
        some(self.shape[axis_of(axis, self.ndim())?], "the largest")?;
        Ok(self.each_line(axis, |l| best_line(l, |a, b| a > b) as i64)?.1)
    }
}

impl Array<bool> {
    /// How many of each line along an axis are `true`.
    pub fn count_true_axis(&self, axis: isize) -> Result<Array<i64>, NumError> {
        Ok(self.each_line(axis, |l| l.iter().filter(|&v| v).count() as i64)?.1)
    }
}
