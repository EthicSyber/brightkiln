//! Parts of arrays: by ranges, by a list of places, by a mask.

use super::super::element::Element;
use super::super::NumError;
use super::{axis_of, count, nth, room, runs, Array, Operand};
use std::ops::{Range, RangeFrom, RangeFull, RangeTo};
use std::sync::Arc;

/// What to take along one axis, for [`Array::slice`]. A range makes one too: `(1..3).into()`, `(..).into()`. Negative places count from the end,
/// and ranges that go past the ends stop there, as in Python.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slice {
    /// One place; the axis goes away.
    At(isize),
    /// The whole axis (Python's `:`).
    All,
    /// The places from `from` up to but not including `to`, `step` apart; with a negative step, backwards. `None` is the end that the
    /// step starts from or leads to.
    Range {
        /// The first place.
        from: Option<isize>,
        /// The place to stop before.
        to: Option<isize>,
        /// How far on each time; not 0.
        step: isize,
    },
    /// No axis of the array: a new one of length 1 (NumPy's `newaxis`).
    New,
    /// As many whole axes as it takes to get to the end (Python's `...`); at most once.
    Rest,
}

impl From<isize> for Slice {
    fn from(at: isize) -> Slice {
        Slice::At(at)
    }
}

impl From<Range<isize>> for Slice {
    fn from(r: Range<isize>) -> Slice {
        Slice::Range { from: Some(r.start), to: Some(r.end), step: 1 }
    }
}

impl From<RangeFrom<isize>> for Slice {
    fn from(r: RangeFrom<isize>) -> Slice {
        Slice::Range { from: Some(r.start), to: None, step: 1 }
    }
}

impl From<RangeTo<isize>> for Slice {
    fn from(r: RangeTo<isize>) -> Slice {
        Slice::Range { from: None, to: Some(r.end), step: 1 }
    }
}

impl From<RangeFull> for Slice {
    fn from(_: RangeFull) -> Slice {
        Slice::All
    }
}

/// The first place, how many, and how far apart, of a range along an axis of length `n`.
fn places(n: usize, from: Option<isize>, to: Option<isize>, step: isize) -> (usize, usize) {
    let n = n as isize;
    let (low, high) = if step > 0 { (0, n) } else { (-1, n - 1) };
    let clamp = |v: isize| (if v < 0 { v.saturating_add(n) } else { v }).clamp(low, high);
    let start = from.map_or(if step > 0 { low } else { high }, clamp);
    let stop = to.map_or(if step > 0 { high } else { low }, clamp);
    let away = if step > 0 { stop - start } else { start - stop };
    if away <= 0 {
        return (0, 0);
    }
    (start as usize, (away as usize - 1) / step.unsigned_abs() + 1)
}

impl<T: Element> Array<T> {
    /// A part of the array, one [`Slice`] for each axis; axes at the end that are not named are taken whole. It shares the elements until one of
    /// the two is changed.
    ///
    /// ```
    /// use brightkiln::num::{Array, Slice};
    /// let a = Array::arange(0, 12, 1)?.reshape(&[3, 4])?;
    /// assert_eq!(a.slice(&[Slice::At(1)])?.to_vec(), [4, 5, 6, 7]);
    /// assert_eq!(a.slice(&[(..2).into(), (1..3).into()])?.to_vec(), [1, 2, 5, 6]);
    /// let back = Slice::Range { from: None, to: None, step: -2 };
    /// assert_eq!(a.slice(&[Slice::At(0), back])?.to_vec(), [3, 1]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn slice(&self, at: &[Slice]) -> Result<Array<T>, NumError> {
        let named = at.iter().filter(|s| !matches!(s, Slice::New | Slice::Rest)).count();
        if named > self.ndim() {
            return Err(NumError::invalid(format!("{named} places for an array of {} dimensions", self.ndim())));
        }
        if at.iter().filter(|s| **s == Slice::Rest).count() > 1 {
            return Err(NumError::invalid("Rest is there more than once"));
        }
        let (mut offset, mut shape, mut strides) = (self.offset, Vec::new(), Vec::new());
        let mut axis = 0;
        let whole = |axis: &mut usize, k: usize, shape: &mut Vec<usize>, strides: &mut Vec<isize>| {
            shape.extend(&self.shape[*axis..*axis + k]);
            strides.extend(&self.strides[*axis..*axis + k]);
            *axis += k;
        };
        for s in at {
            match *s {
                Slice::New => {
                    shape.push(1);
                    strides.push(0);
                }
                Slice::Rest => whole(&mut axis, self.ndim() - named, &mut shape, &mut strides),
                Slice::All => whole(&mut axis, 1, &mut shape, &mut strides),
                Slice::At(i) => {
                    let n = self.shape[axis];
                    let k = if i < 0 { i.checked_add_unsigned(n) } else { Some(i) };
                    let k = k.filter(|&k| k >= 0 && (k as usize) < n).ok_or_else(|| {
                        NumError::invalid(format!("there is no place {i} along axis {axis}, which has the length {n}"))
                    })?;
                    offset = nth(offset, self.strides[axis], k as usize);
                    axis += 1;
                }
                Slice::Range { step: 0, .. } => return Err(NumError::invalid("the step is 0")),
                Slice::Range { from, to, step } => {
                    let (start, n) = places(self.shape[axis], from, to, step);
                    if n > 0 {
                        offset = nth(offset, self.strides[axis], start);
                    }
                    shape.push(n);
                    // (with one place or none, how far it is to the next does not matter, and might not fit)
                    strides.push(if n > 1 { self.strides[axis].wrapping_mul(step) } else { 0 });
                    axis += 1;
                }
            }
        }
        let left = self.ndim() - axis;
        whole(&mut axis, left, &mut shape, &mut strides);
        count(&shape, std::mem::size_of::<T>())?;
        Ok(self.seen(offset, shape, strides))
    }

    /// Changes a part of the array, named as for [`slice`](Array::slice), to one value or to an array that goes into the part's shape.
    ///
    /// ```
    /// use brightkiln::num::{Array, Slice};
    /// let mut a = Array::zeros(&[2, 3])?;
    /// a.assign(&[Slice::All, Slice::At(0)], 7)?;
    /// a.assign(&[Slice::At(1)], &Array::from(vec![1, 2, 3]))?;
    /// assert_eq!(a.to_vec(), [7, 0, 0, 1, 2, 3]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn assign(&mut self, at: &[Slice], values: impl Operand<T>) -> Result<(), NumError> {
        let values = values.array();
        values.broadcast_to(&self.slice(at)?.shape)?;
        // (`values` can share the elements: then this makes a copy of them first)
        self.owned()?;
        let part = self.slice(at)?;
        let values = values.broadcast_to(&part.shape)?;
        let Array { offset, shape, strides, data } = part;
        drop(data);
        let data = Arc::make_mut(&mut self.data);
        runs(&shape, [&strides, &values.strides], [offset, values.offset], |[a, b], [s, t], n| {
            for i in 0..n {
                data[nth(a, s, i)] = values.data[nth(b, t, i)];
            }
        });
        Ok(())
    }

    /// Changes every element to one value.
    pub fn fill(&mut self, value: T) -> Result<(), NumError> {
        *self = Array::full(&self.shape, value)?;
        Ok(())
    }

    /// The parts at some places along an axis, in that order; a place can be there more than once. Negative places count from the end.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::from(vec!['a' as u8, 'b' as u8, 'c' as u8]);
    /// assert_eq!(a.take(&[2, 0, 0], 0)?.to_vec(), b"caa");
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn take(&self, places: &[i64], axis: isize) -> Result<Array<T>, NumError> {
        let axis = axis_of(axis, self.ndim())?;
        let n = self.shape[axis];
        let mut at = room(places.len())?;
        for &p in places {
            let k = if p < 0 { p.checked_add_unsigned(n as u64) } else { Some(p) };
            let k = k.filter(|&k| k >= 0 && (k as u64) < n as u64).ok_or_else(|| {
                NumError::invalid(format!("there is no place {p} along axis {axis}, which has the length {n}"))
            })?;
            at.push(k as usize);
        }
        let mut shape = self.shape.clone();
        shape[axis] = at.len();
        let mut out = room(count(&shape, std::mem::size_of::<T>())?)?;
        // the axes before are gone through first, then the places, then the axes after
        let after = &self.shape[axis + 1..];
        if out.capacity() > 0 {
            runs(&self.shape[..axis], [&self.strides[..axis]], [self.offset], |[from], [s], n| {
                for i in 0..n {
                    let from = nth(from, s, i);
                    for &k in &at {
                        let from = nth(from, self.strides[axis], k);
                        runs(after, [&self.strides[axis + 1..]], [from], |[from], [s], n| {
                            out.extend((0..n).map(|i| self.data[nth(from, s, i)]));
                        });
                    }
                }
            });
        }
        Ok(Array::raw(shape, out))
    }

    fn check_mask(&self, mask: &Array<bool>) -> Result<(), NumError> {
        if mask.shape != self.shape {
            return Err(NumError::invalid(format!(
                "a mask of shape {:?} for an array of shape {:?}",
                mask.shape, self.shape
            )));
        }
        Ok(())
    }

    /// The elements where a mask of the same shape is `true`, in order, in one dimension.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::from(vec![5, -3, 8]);
    /// assert_eq!(a.select(&a.greater(0)?)?.to_vec(), [5, 8]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn select(&self, mask: &Array<bool>) -> Result<Array<T>, NumError> {
        self.check_mask(mask)?;
        let mut out = room(mask.count_true())?;
        runs(&self.shape, [&self.strides, &mask.strides], [self.offset, mask.offset], |[a, b], [s, t], n| {
            out.extend((0..n).filter(|&i| mask.data[nth(b, t, i)]).map(|i| self.data[nth(a, s, i)]));
        });
        Ok(Array::from(out))
    }

    /// Changes the elements where a mask of the same shape is `true` to a value.
    pub fn assign_where(&mut self, mask: &Array<bool>, value: T) -> Result<(), NumError> {
        self.check_mask(mask)?;
        self.owned()?;
        let data = Arc::make_mut(&mut self.data);
        runs(&self.shape, [&self.strides, &mask.strides], [self.offset, mask.offset], |[a, b], [s, t], n| {
            for i in 0..n {
                if mask.data[nth(b, t, i)] {
                    data[nth(a, s, i)] = value;
                }
            }
        });
        Ok(())
    }
}

impl Array<bool> {
    /// How many are `true`.
    pub fn count_true(&self) -> usize {
        let mut n = 0;
        self.each_run(|v| n += v.filter(|&b| b).count());
        n
    }

    /// Are all `true`? (Yes if there are none.)
    pub fn all(&self) -> bool {
        self.count_true() == self.len()
    }

    /// Is one of them `true`?
    pub fn any(&self) -> bool {
        self.count_true() > 0
    }

    /// The places that are `true`, in order: a row for each, a column for each axis.
    pub fn places(&self) -> Result<Array<i64>, NumError> {
        let n = self.count_true();
        let mut out = room(n.saturating_mul(self.ndim()))?;
        let mut index = vec![0usize; self.ndim()];
        for v in self.iter() {
            if v {
                out.extend(index.iter().map(|&i| i as i64));
            }
            for (i, &d) in index.iter_mut().zip(&self.shape).rev() {
                *i += 1;
                if *i < d {
                    break;
                }
                *i = 0;
            }
        }
        Array::new(&[n, self.ndim()], out)
    }

    /// `yes` where this is `true`, `no` elsewhere; the three shapes are matched as in any operation.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::from(vec![5, -3, 8]);
    /// assert_eq!(a.less(0)?.choose(0, &a)?.to_vec(), [5, 0, 8]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn choose<T: Element>(&self, yes: impl Operand<T>, no: impl Operand<T>) -> Result<Array<T>, NumError> {
        let (yes, no) = (yes.array(), no.array());
        let shape = super::ops::both(&super::ops::both(&self.shape, &yes.shape)?, &no.shape)?;
        let (m, y, n) = (self.broadcast_to(&shape)?, yes.broadcast_to(&shape)?, no.broadcast_to(&shape)?);
        let mut out = room(m.len())?;
        runs(
            &shape,
            [&m.strides, &y.strides, &n.strides],
            [m.offset, y.offset, n.offset],
            |[a, b, c], [s, t, u], k| {
                out.extend(
                    (0..k).map(|i| if m.data[nth(a, s, i)] { y.data[nth(b, t, i)] } else { n.data[nth(c, u, i)] }),
                );
            },
        );
        Ok(Array::raw(shape, out))
    }
}
