//! [`Array`]: numbers in any number of dimensions.

mod make;
mod maths;
pub(super) mod ops;
mod reduce;
mod show;
mod slice;
mod sort;

pub use ops::Operand;
pub use slice::Slice;

use super::element::Element;
use super::NumError;
use crate::ErrorKind;
use std::sync::Arc;

/// The most dimensions an array can have.
const MAX_NDIM: usize = 64;

/// Numbers (or booleans) of one type in a grid of any number of dimensions, such as a list, a table or a stack of pictures.
///
/// # Copies and slices
///
/// An array is a value. A copy ([`clone`](Clone::clone)), a [`slice`](Array::slice), a [`transpose`](Array::transpose) or
/// a [`reshape`](Array::reshape) costs next to nothing, however large the array: it shares the numbers until one of the two is changed, and only then are they
/// copied. So a change to one array never shows in another. (NumPy's slices do change the array that they were taken from. Here,
/// [`assign`](Array::assign) changes a part of an array.) A small slice keeps the whole array's memory until it is [`compact`](Array::compact)ed.
///
/// # Shapes
///
/// The last axis runs fastest, as in NumPy. Axes count from 0, or back from -1, the last. In operations on two arrays, shapes are matched
/// from the last axis, and an axis of length 1 stands for any length ("broadcasting"): a table of 3 rows and 4 columns plus a list of 4 adds the
/// list to each row. An array of no dimensions holds one number.
///
/// # Errors
///
/// Nothing panics, so arithmetic is methods, not `+`: shapes that do not match, a whole number that overflows and a whole number divided
/// by 0 are errors. Floating-point numbers become infinite or NaN instead, as always.
///
/// ```
/// use brightkiln::num::{Array, Slice};
///
/// let table = Array::new(&[2, 3], vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0])?;
/// let means = table.mean_axis(0)?;
/// assert_eq!(means, Array::from(vec![2.5, 3.5, 4.5]));
/// let off = table.sub(&means)?; // from each row
/// assert_eq!(off.to_vec(), [-1.5, -1.5, -1.5, 1.5, 1.5, 1.5]);
/// let last = table.slice(&[Slice::All, Slice::At(-1)])?; // the last column
/// assert_eq!(last.to_vec(), [3.0, 6.0]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
#[derive(Clone)]
pub struct Array<T: Element> {
    data: Arc<Vec<T>>,
    /// Where the first element is in `data`.
    offset: usize,
    shape: Vec<usize>,
    /// How far apart neighbours along each axis are in `data`. Every index within the shape is within `data`.
    strides: Vec<isize>,
}

/// How many elements a shape has, if that and their bytes can be counted.
pub(super) fn count(shape: &[usize], size: usize) -> Result<usize, NumError> {
    if shape.len() > MAX_NDIM {
        return Err(NumError::new(ErrorKind::Limit, format!("{} dimensions are more than {MAX_NDIM}", shape.len())));
    }
    if let Some(d) = shape.iter().find(|&&d| d > isize::MAX as usize) {
        return Err(NumError::new(ErrorKind::Limit, format!("an axis cannot be {d} long")));
    }
    if shape.contains(&0) {
        return Ok(0);
    }
    shape
        .iter()
        .try_fold(1usize, |n, &d| n.checked_mul(d))
        .filter(|n| n.checked_mul(size).is_some_and(|b| b <= isize::MAX as usize))
        .ok_or_else(|| NumError::new(ErrorKind::Limit, format!("the shape {shape:?} has too many elements")))
}

/// Room for `n` elements, or an error if there is not that much memory.
pub(super) fn room<T>(n: usize) -> Result<Vec<T>, NumError> {
    let mut v = Vec::new();
    v.try_reserve_exact(n)
        .map_err(|_| NumError::new(ErrorKind::Limit, format!("there is no memory for {n} elements")))?;
    Ok(v)
}

/// The strides of numbers in order.
fn in_order(shape: &[usize]) -> Vec<isize> {
    let mut strides = vec![0; shape.len()];
    let mut step = 1usize;
    for (s, &d) in strides.iter_mut().zip(shape).rev() {
        *s = step as isize;
        step = step.saturating_mul(d.max(1));
    }
    strides
}

/// An axis from 0, of `ndim`.
pub(super) fn axis_of(axis: isize, ndim: usize) -> Result<usize, NumError> {
    let n = ndim as isize;
    if (-n..n).contains(&axis) {
        return Ok(axis.rem_euclid(n) as usize);
    }
    Err(NumError::invalid(format!("there is no axis {axis} in an array of {ndim} dimensions")))
}

/// Goes through `N` arrays of one shape together, in order: calls `f` with where each one is, how far apart its elements are, and how many
/// follow in that way. Neighbouring axes that all the arrays run through evenly are one run.
fn runs<const N: usize>(
    shape: &[usize],
    strides: [&[isize]; N],
    offsets: [usize; N],
    mut f: impl FnMut([usize; N], [isize; N], usize),
) {
    if shape.contains(&0) {
        return;
    }
    let mut axes: Vec<(usize, [isize; N])> = Vec::with_capacity(shape.len());
    for (i, &d) in shape.iter().enumerate() {
        if d == 1 {
            continue;
        }
        let s = strides.map(|s| s[i]);
        match axes.last_mut() {
            Some((n, last)) if last.iter().zip(&s).all(|(&l, &s)| s.checked_mul(d as isize) == Some(l)) => {
                *n *= d;
                *last = s;
            }
            _ => axes.push((d, s)),
        }
    }
    let (n, step) = axes.pop().unwrap_or((1, [0; N]));
    let mut at = offsets.map(|o| o as isize);
    let mut index = vec![0; axes.len()];
    loop {
        f(at.map(|a| a as usize), step, n);
        // on to the next, from the last axis
        let mut k = axes.len();
        loop {
            if k == 0 {
                return;
            }
            k -= 1;
            let (d, s) = &axes[k];
            index[k] += 1;
            at.iter_mut().zip(s).for_each(|(a, s)| *a += s);
            if index[k] < *d {
                break;
            }
            index[k] = 0;
            at.iter_mut().zip(s).for_each(|(a, s)| *a -= s * *d as isize);
        }
    }
}

/// Where the `i`th of a run's elements is.
#[inline(always)]
fn nth(start: usize, step: isize, i: usize) -> usize {
    start.wrapping_add_signed(step.wrapping_mul(i as isize))
}

impl<T: Element> Array<T> {
    /// An array of numbers in order (`data.len()` is the shape's product).
    fn raw(shape: Vec<usize>, data: Vec<T>) -> Array<T> {
        debug_assert_eq!(count(&shape, 1).ok(), Some(data.len()));
        Array { strides: in_order(&shape), data: Arc::new(data), offset: 0, shape }
    }

    /// The same numbers seen another way.
    fn seen(&self, offset: usize, shape: Vec<usize>, strides: Vec<isize>) -> Array<T> {
        Array { data: self.data.clone(), offset, shape, strides }
    }

    /// The length of each axis.
    pub fn shape(&self) -> &[usize] {
        &self.shape
    }

    /// The number of axes.
    pub fn ndim(&self) -> usize {
        self.shape.len()
    }

    /// The number of elements.
    pub fn len(&self) -> usize {
        if self.shape.contains(&0) {
            0
        } else {
            self.shape.iter().product()
        }
    }

    /// Are there no elements?
    pub fn is_empty(&self) -> bool {
        self.shape.contains(&0)
    }

    /// The elements as a slice, if they lie in memory in order and without gaps; [`compact`](Array::compact) makes them do so.
    pub fn as_slice(&self) -> Option<&[T]> {
        let n = self.len();
        if n == 0 {
            return Some(&[]);
        }
        let tidy =
            self.strides.iter().zip(in_order(&self.shape)).zip(&self.shape).all(|((&s, o), &d)| d == 1 || s == o);
        if tidy {
            self.data.get(self.offset..self.offset + n)
        } else {
            None
        }
    }

    /// The elements in order.
    pub fn to_vec(&self) -> Vec<T> {
        match self.as_slice() {
            Some(s) => s.to_vec(),
            None => self.iter().collect(),
        }
    }

    /// The elements in order, or an error if there is no memory for them.
    fn try_vec(&self) -> Result<Vec<T>, NumError> {
        let mut out = room(self.len())?;
        self.each_run(|v| out.extend(v));
        Ok(out)
    }

    /// Goes through the elements in order.
    pub fn iter(&self) -> impl Iterator<Item = T> + '_ {
        let mut index = vec![0; self.shape.len()];
        let mut at = self.offset;
        (0..self.len()).map(move |_| {
            let v = self.data[at];
            for k in (0..index.len()).rev() {
                index[k] += 1;
                at = at.wrapping_add_signed(self.strides[k]);
                if index[k] < self.shape[k] {
                    break;
                }
                index[k] = 0;
                at = nth(at, self.strides[k].wrapping_neg(), self.shape[k]);
            }
            v
        })
    }

    /// Goes through the elements in order, a run at a time.
    fn each_run(&self, mut f: impl FnMut(&mut dyn ExactSizeIterator<Item = T>)) {
        runs(&self.shape, [&self.strides], [self.offset], |[at], [step], n| {
            if step == 1 {
                f(&mut self.data[at..at + n].iter().copied());
            } else {
                f(&mut (0..n).map(|i| self.data[nth(at, step, i)]));
            }
        });
    }

    /// The same array with its elements in order in memory of its own size. Nothing is copied if it is so already.
    pub fn compact(&self) -> Result<Array<T>, NumError> {
        if self.data.len() == self.len() && self.as_slice().is_some() {
            return Ok(self.clone());
        }
        Ok(Array::raw(self.shape.clone(), self.try_vec()?))
    }

    /// The elements in order, as a slice: these, or a copy.
    pub(super) fn ordered(&self) -> Result<std::borrow::Cow<'_, [T]>, NumError> {
        Ok(match self.as_slice() {
            Some(s) => s.into(),
            None => self.try_vec()?.into(),
        })
    }

    /// The numbers to change, belonging to this array alone and each to one place.
    fn owned(&mut self) -> Result<&mut Vec<T>, NumError> {
        let repeats = self.shape.iter().zip(&self.strides).any(|(&d, &s)| d > 1 && s == 0);
        if repeats || Arc::get_mut(&mut self.data).is_none() {
            *self = Array::raw(self.shape.clone(), self.try_vec()?);
        }
        Ok(Arc::make_mut(&mut self.data))
    }

    fn place(&self, index: &[usize]) -> Option<usize> {
        if index.len() != self.shape.len() || index.iter().zip(&self.shape).any(|(i, d)| i >= d) {
            return None;
        }
        Some(index.iter().zip(&self.strides).fold(self.offset, |at, (&i, &s)| nth(at, s, i)))
    }

    /// The element at a place, one index for each axis; `None` if there is no such place.
    pub fn get(&self, index: &[usize]) -> Option<T> {
        self.place(index).map(|at| self.data[at])
    }

    /// Changes the element at a place.
    pub fn set(&mut self, index: &[usize], value: T) -> Result<(), NumError> {
        if self.place(index).is_none() {
            return Err(NumError::invalid(format!("there is no {index:?} in an array of shape {:?}", self.shape)));
        }
        self.owned()?;
        // (its own copy can be laid out in another way)
        if let Some(at) = self.place(index) {
            Arc::make_mut(&mut self.data)[at] = value;
        }
        Ok(())
    }

    /// The only element of an array that has one, whatever its shape.
    pub fn item(&self) -> Option<T> {
        if self.len() == 1 {
            self.data.get(self.offset).copied()
        } else {
            None
        }
    }

    /// Every element put through a function.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::from(vec![1, 2, 3]);
    /// assert_eq!(a.map(|v| v * 10)?, Array::from(vec![10, 20, 30]));
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn map<U: Element>(&self, mut f: impl FnMut(T) -> U) -> Result<Array<U>, NumError> {
        let mut out = room(self.len())?;
        runs(&self.shape, [&self.strides], [self.offset], |[at], [step], n| {
            if step == 1 {
                out.extend(self.data[at..at + n].iter().map(|&v| f(v)));
            } else {
                out.extend((0..n).map(|i| f(self.data[nth(at, step, i)])));
            }
        });
        Ok(Array::raw(self.shape.clone(), out))
    }

    /// Puts every element through a function, in place.
    pub fn map_in_place(&mut self, mut f: impl FnMut(T) -> T) -> Result<(), NumError> {
        self.owned()?;
        let data = Arc::make_mut(&mut self.data);
        runs(&self.shape, [&self.strides], [self.offset], |[at], [step], n| {
            for i in 0..n {
                let v = &mut data[nth(at, step, i)];
                *v = f(*v);
            }
        });
        Ok(())
    }
}

/// Equal if the shapes are and all elements are (NaN is equal to nothing).
impl<T: Element> PartialEq for Array<T> {
    fn eq(&self, o: &Array<T>) -> bool {
        if self.shape != o.shape {
            return false;
        }
        let mut same = true;
        runs(&self.shape, [&self.strides, &o.strides], [self.offset, o.offset], |[a, b], [s, t], n| {
            same = same && (0..n).all(|i| self.data[nth(a, s, i)] == o.data[nth(b, t, i)]);
        });
        same
    }
}

/// One dimension.
impl<T: Element> From<Vec<T>> for Array<T> {
    fn from(data: Vec<T>) -> Array<T> {
        Array::raw(vec![data.len()], data)
    }
}

/// One dimension.
impl<T: Element> From<&[T]> for Array<T> {
    fn from(data: &[T]) -> Array<T> {
        data.to_vec().into()
    }
}
