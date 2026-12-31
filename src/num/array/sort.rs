//! Sorting, and what sorted numbers are good for.

use super::super::element::Real;
use super::super::NumError;
use super::{axis_of, room, Array};
use std::cmp::Ordering;

impl<T: Real> Array<T> {
    /// The elements of each line along an axis in order, the smallest first; NaN comes last.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// assert_eq!(Array::from(vec![3, 1, 2]).sort(0)?.to_vec(), [1, 2, 3]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn sort(&self, axis: isize) -> Result<Array<T>, NumError> {
        let mut data = room(self.len())?;
        self.each_line(axis, |l| {
            let from = data.len();
            data.extend(l.iter());
            data[from..].sort_by(|a, b| a.order(*b));
            false
        })?;
        self.line_shape(axis_of(axis, self.ndim())?, data)
    }

    /// The places that the elements of each line along an axis would be [`take`](Array::take)n from to sort them. Equal elements keep their order.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::from(vec![3, 1, 2]);
    /// assert_eq!(a.argsort(0)?.to_vec(), [1, 2, 0]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn argsort(&self, axis: isize) -> Result<Array<i64>, NumError> {
        let mut data: Vec<i64> = room(self.len())?;
        self.each_line(axis, |l| {
            let from = data.len();
            data.extend((0..l.len()).map(|i| i as i64));
            data[from..].sort_by(|&a, &b| l.at(a as usize).order(l.at(b as usize)));
            false
        })?;
        self.line_shape(axis_of(axis, self.ndim())?, data)
    }

    /// The different elements in order, each once, and how often each is there. NaN is there once however many there are.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let (values, counts) = Array::from(vec![2, 1, 2]).unique()?;
    /// assert_eq!((values.to_vec(), counts.to_vec()), (vec![1, 2], vec![1, 2]));
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn unique(&self) -> Result<(Array<T>, Array<i64>), NumError> {
        let mut all = self.try_vec()?;
        all.sort_by(|a, b| a.order(*b));
        let (mut values, mut counts): (Vec<T>, Vec<i64>) = (Vec::new(), Vec::new());
        for v in all {
            match (values.last(), counts.last_mut()) {
                (Some(last), Some(n)) if last.order(v) == Ordering::Equal => *n += 1,
                _ => {
                    values.push(v);
                    counts.push(1);
                }
            }
        }
        Ok((Array::from(values), Array::from(counts)))
    }

    /// For each of some values, where it would go into this sorted list to keep it sorted: before those equal to it, or, with `after`, after
    /// them. The list is taken to be sorted: if it is not, the places mean nothing.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let edges = Array::from(vec![0.0, 10.0, 20.0]);
    /// assert_eq!(edges.search_sorted(&Array::from(vec![5.0, 10.0]), true)?.to_vec(), [1, 2]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn search_sorted(&self, values: &Array<T>, after: bool) -> Result<Array<i64>, NumError> {
        if self.ndim() != 1 {
            return Err(NumError::invalid(format!("an array of shape {:?} is not a list", self.shape())));
        }
        let list = self.ordered()?;
        values.map(|v| {
            list.partition_point(|x| match x.order(v) {
                Ordering::Less => true,
                Ordering::Equal => after,
                Ordering::Greater => false,
            }) as i64
        })
    }
}
