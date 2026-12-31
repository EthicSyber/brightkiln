//! Making arrays, and changing their shape.

use super::super::element::{DType, Element, Float, Number, Wide};
use super::super::NumError;
use super::{axis_of, count, in_order, nth, room, runs, Array};
use std::mem::size_of;

impl<T: Element> Array<T> {
    /// An array of this shape holding `data`, the last axis running fastest.
    pub fn new(shape: &[usize], data: Vec<T>) -> Result<Array<T>, NumError> {
        let n = count(shape, size_of::<T>())?;
        if n != data.len() {
            return Err(NumError::invalid(format!("the shape {shape:?} takes {n} elements, not {}", data.len())));
        }
        Ok(Array::raw(shape.to_vec(), data))
    }

    /// An array of no dimensions: one number.
    pub fn scalar(value: T) -> Array<T> {
        Array::raw(Vec::new(), vec![value])
    }

    /// An array with the same value everywhere.
    pub fn full(shape: &[usize], value: T) -> Result<Array<T>, NumError> {
        let n = count(shape, size_of::<T>())?;
        let mut data = room(n)?;
        data.resize(n, value);
        Ok(Array::raw(shape.to_vec(), data))
    }

    /// An array of zeros (`false` for `bool`).
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// assert_eq!(Array::<f32>::zeros(&[2, 2])?.to_vec(), [0.0; 4]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn zeros(shape: &[usize]) -> Result<Array<T>, NumError> {
        Array::full(shape, T::default())
    }

    /// An array of ones (`true` for `bool`).
    pub fn ones(shape: &[usize]) -> Result<Array<T>, NumError> {
        Array::full(shape, T::one())
    }

    /// An array of what `f` gives for each place.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let times = Array::from_fn(&[3, 3], |i| (i[0] * i[1]) as i32)?;
    /// assert_eq!(times.get(&[2, 2]), Some(4));
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn from_fn(shape: &[usize], mut f: impl FnMut(&[usize]) -> T) -> Result<Array<T>, NumError> {
        let n = count(shape, size_of::<T>())?;
        let mut data = room(n)?;
        let mut index = vec![0; shape.len()];
        for _ in 0..n {
            data.push(f(&index));
            for (i, &d) in index.iter_mut().zip(shape).rev() {
                *i += 1;
                if *i < d {
                    break;
                }
                *i = 0;
            }
        }
        Ok(Array::raw(shape.to_vec(), data))
    }

    /// A square table with ones from the top left to the bottom right and zeros elsewhere.
    pub fn eye(n: usize) -> Result<Array<T>, NumError> {
        let mut a = Array::zeros(&[n, n])?;
        let data = a.owned()?;
        for i in 0..n {
            data[i * n + i] = T::one();
        }
        Ok(a)
    }

    /// The type of the elements.
    pub fn dtype(&self) -> DType {
        T::dtype()
    }

    /// The same numbers in another type. A fraction going into a whole number is cut off. An error if a number does not fit: one too large
    /// for a whole number, NaN in one, or an imaginary part where there is no room for it. Rounding to a floating-point number is no error.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// assert_eq!(Array::from(vec![1.9, -1.9]).cast::<i32>()?.to_vec(), [1, -1]);
    /// assert!(Array::from(vec![300]).cast::<u8>().is_err());
    /// assert_eq!(Array::from(vec![300]).cast_clamped::<u8>()?.to_vec(), [255]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn cast<U: Element>(&self) -> Result<Array<U>, NumError> {
        let mut bad = None;
        let out = self.map(|v| {
            U::from_wide(v.wide()).unwrap_or_else(|| {
                bad.get_or_insert(v);
                U::default()
            })
        })?;
        match bad {
            Some(v) => Err(NumError::invalid(format!("{} does not fit in {}", v.text(), U::dtype()))),
            None => Ok(out),
        }
    }

    /// The same numbers in another type, each as the nearest that the type has: numbers too large for a whole number become its largest, and NaN
    /// becomes 0. Imaginary parts are left out where there is no room for them.
    pub fn cast_clamped<U: Element>(&self) -> Result<Array<U>, NumError> {
        self.map(|v| U::from_wide_clamped(v.wide()))
    }

    /// The same elements in another shape. One length can be -1: it is worked out from the others.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::arange(0, 6, 1)?.reshape(&[2, -1])?;
    /// assert_eq!(a.shape(), [2, 3]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn reshape(&self, shape: &[isize]) -> Result<Array<T>, NumError> {
        let n = self.len();
        let bad = || NumError::invalid(format!("{n} elements do not fit the shape {shape:?}"));
        if shape.iter().any(|&d| d < -1) || shape.iter().filter(|&&d| d == -1).count() > 1 {
            return Err(NumError::invalid(format!("the shape {shape:?} has a negative length other than one -1")));
        }
        let mut new: Vec<usize> = shape.iter().map(|&d| if d == -1 { 1 } else { d as usize }).collect();
        let known = count(&new, size_of::<T>())?;
        if let Some(at) = shape.iter().position(|&d| d == -1) {
            if known == 0 || !n.is_multiple_of(known) {
                return Err(bad());
            }
            new[at] = n / known;
        } else if known != n {
            return Err(bad());
        }
        if self.as_slice().is_some() {
            let strides = in_order(&new);
            return Ok(self.seen(self.offset, new, strides));
        }
        Ok(Array::raw(new, self.try_vec()?))
    }

    /// The elements in one dimension.
    pub fn flatten(&self) -> Result<Array<T>, NumError> {
        self.reshape(&[-1])
    }

    /// The axes in another order: `axes[0]` says which one comes first.
    pub fn permute(&self, axes: &[isize]) -> Result<Array<T>, NumError> {
        let n = self.ndim();
        let order = axes.iter().map(|&a| axis_of(a, n)).collect::<Result<Vec<_>, _>>()?;
        if order.len() != n || (0..n).any(|a| !order.contains(&a)) {
            return Err(NumError::invalid(format!("{axes:?} does not name each of {n} axes once")));
        }
        let shape = order.iter().map(|&a| self.shape[a]).collect();
        Ok(self.seen(self.offset, shape, order.iter().map(|&a| self.strides[a]).collect()))
    }

    /// The axes in the opposite order: rows become columns.
    pub fn transpose(&self) -> Array<T> {
        let shape = self.shape.iter().rev().copied().collect();
        self.seen(self.offset, shape, self.strides.iter().rev().copied().collect())
    }

    /// Two axes changed over.
    pub fn swap_axes(&self, a: isize, b: isize) -> Result<Array<T>, NumError> {
        let (a, b) = (axis_of(a, self.ndim())?, axis_of(b, self.ndim())?);
        let mut out = self.clone();
        out.shape.swap(a, b);
        out.strides.swap(a, b);
        Ok(out)
    }

    /// The elements along an axis in the opposite order.
    pub fn flip(&self, axis: isize) -> Result<Array<T>, NumError> {
        let axis = axis_of(axis, self.ndim())?;
        let mut out = self.clone();
        if !self.is_empty() {
            out.offset = nth(self.offset, self.strides[axis], self.shape[axis] - 1);
            out.strides[axis] = -self.strides[axis];
        }
        Ok(out)
    }

    /// A new axis of length 1 before axis `axis` (-1: at the end).
    pub fn insert_axis(&self, axis: isize) -> Result<Array<T>, NumError> {
        let axis = axis_of(axis, self.ndim() + 1)?;
        let mut out = self.clone();
        out.shape.insert(axis, 1);
        out.strides.insert(axis, 0);
        count(&out.shape, size_of::<T>())?;
        Ok(out)
    }

    /// An axis of length 1 taken out.
    pub fn remove_axis(&self, axis: isize) -> Result<Array<T>, NumError> {
        let axis = axis_of(axis, self.ndim())?;
        if self.shape[axis] != 1 {
            return Err(NumError::invalid(format!("axis {axis} has the length {}, not 1", self.shape[axis])));
        }
        let mut out = self.clone();
        out.shape.remove(axis);
        out.strides.remove(axis);
        Ok(out)
    }

    /// All axes of length 1 taken out.
    pub fn squeeze(&self) -> Array<T> {
        let keep = |(i, _): &(usize, &usize)| self.shape[*i] != 1;
        let shape = self.shape.iter().enumerate().filter(keep).map(|v| *v.1).collect();
        let strides = self.strides.iter().zip(&self.shape).filter(|v| *v.1 != 1).map(|v| *v.0).collect();
        self.seen(self.offset, shape, strides)
    }

    /// The array repeated to fill a larger shape, by the rules for two shapes in one operation. No element is copied.
    pub fn broadcast_to(&self, shape: &[usize]) -> Result<Array<T>, NumError> {
        let bad = || NumError::invalid(format!("the shape {:?} does not go into {shape:?}", self.shape));
        // (only counted: nothing takes up memory yet)
        count(shape, size_of::<T>())?;
        let extra = shape.len().checked_sub(self.ndim()).ok_or_else(bad)?;
        let mut strides = vec![0; extra];
        for ((&d, &s), &to) in self.shape.iter().zip(&self.strides).zip(&shape[extra..]) {
            strides.push(if d == to {
                s
            } else if d == 1 {
                0
            } else {
                return Err(bad());
            });
        }
        Ok(self.seen(self.offset, shape.to_vec(), strides))
    }

    /// Arrays one after the other along an axis; their other axes are the same.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::new(&[1, 2], vec![1, 2])?;
    /// let b = Array::new(&[2, 2], vec![3, 4, 5, 6])?;
    /// assert_eq!(Array::concat(&[&a, &b], 0)?.shape(), [3, 2]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn concat(arrays: &[&Array<T>], axis: isize) -> Result<Array<T>, NumError> {
        let first = arrays.first().ok_or_else(|| NumError::invalid("there are no arrays to put together"))?;
        let axis = axis_of(axis, first.ndim())?;
        let mut shape = first.shape.clone();
        shape[axis] = 0;
        for a in arrays {
            let fits = a.ndim() == shape.len() && (0..shape.len()).all(|i| i == axis || a.shape[i] == shape[i]);
            if !fits {
                return Err(NumError::invalid(format!(
                    "the shapes {:?} and {:?} differ in more than axis {axis}",
                    first.shape, a.shape
                )));
            }
            shape[axis] = shape[axis].saturating_add(a.shape[axis]);
        }
        let mut out = Array::zeros(&shape)?;
        let strides = out.strides.clone();
        let data = out.owned()?;
        let mut at = 0;
        for a in arrays {
            runs(&a.shape, [&a.strides, &strides], [a.offset, at], |[from, to], [s, t], n| {
                for i in 0..n {
                    data[nth(to, t, i)] = a.data[nth(from, s, i)];
                }
            });
            at = nth(at, strides[axis], a.shape[axis]);
        }
        Ok(out)
    }

    /// Arrays of one shape side by side along a new axis.
    pub fn stack(arrays: &[&Array<T>], axis: isize) -> Result<Array<T>, NumError> {
        let with = arrays.iter().map(|a| a.insert_axis(axis)).collect::<Result<Vec<_>, _>>()?;
        Array::concat(&with.iter().collect::<Vec<_>>(), axis)
    }

    /// The elements moved on by `by` places along an axis; those that leave at one end come in at the other.
    pub fn roll(&self, by: isize, axis: isize) -> Result<Array<T>, NumError> {
        let axis = axis_of(axis, self.ndim())?;
        if self.is_empty() {
            return Ok(self.clone());
        }
        let n = self.shape[axis];
        let cut = by.wrapping_neg().rem_euclid(n as isize) as usize;
        // (the wrapping only matters for the one number that has no opposite)
        let cut = if by == isize::MIN { (n - (by.rem_euclid(n as isize) as usize)) % n } else { cut };
        let part = |from: usize, len: usize| {
            let mut p = self.clone();
            p.offset = nth(self.offset, self.strides[axis], from);
            p.shape[axis] = len;
            p
        };
        if cut == 0 {
            return Ok(self.clone());
        }
        Array::concat(&[&part(cut, n - cut), &part(0, cut)], axis as isize)
    }
}

impl<T: Number> Array<T> {
    /// The numbers from `start` up to but not including `stop`, `step` apart. For floating-point numbers, [`linspace`](Array::linspace) says
    /// more surely how many there are.
    pub fn arange(start: T, stop: T, step: T) -> Result<Array<T>, NumError> {
        let n = match (start.wide(), stop.wide(), step.wide()) {
            (_, _, Wide::Int(0)) => return Err(NumError::invalid("the step is 0")),
            (Wide::Int(a), Wide::Int(b), Wide::Int(s)) => {
                let away = if s > 0 { b - a } else { a - b };
                if away <= 0 {
                    0
                } else {
                    usize::try_from((away - 1) / s.abs() + 1).unwrap_or(usize::MAX)
                }
            }
            (Wide::Real(a), Wide::Real(b), Wide::Real(s)) => {
                let n = ((b - a) / s).ceil();
                if s == 0.0 || !n.is_finite() {
                    return Err(NumError::invalid(format!("there is no range from {a} to {b} in steps of {s}")));
                }
                n as usize // (0 if negative)
            }
            _ => return Err(NumError::invalid("complex numbers have no order to make a range of")),
        };
        count(&[n], size_of::<T>())?;
        let mut data = room(n)?;
        for i in 0..n {
            let v = match (start.wide(), step.wide()) {
                (Wide::Int(a), Wide::Int(s)) => Wide::Int(a + i as i128 * s),
                (Wide::Real(a), Wide::Real(s)) => Wide::Real(a + i as f64 * s),
                (a, _) => a,
            };
            data.push(T::from_wide_clamped(v));
        }
        Ok(Array::from(data))
    }

    /// The numbers from the top left to the bottom right of a table, `k` columns to the right.
    pub fn diagonal(&self, k: isize) -> Result<Array<T>, NumError> {
        let [rows, cols] = self.shape[..] else {
            return Err(NumError::invalid(format!("an array of shape {:?} is not a table", self.shape)));
        };
        let (row, col) = if k >= 0 { (0, k as usize) } else { (k.unsigned_abs(), 0) };
        let n = rows.saturating_sub(row).min(cols.saturating_sub(col));
        if n == 0 {
            return Ok(Array::from(Vec::new()));
        }
        let at = nth(nth(self.offset, self.strides[0], row), self.strides[1], col);
        Ok(self.seen(at, vec![n], vec![self.strides[0] + self.strides[1]]))
    }
}

impl<T: Float> Array<T> {
    /// `n` numbers evenly apart from `start` to `stop`, both included.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// assert_eq!(Array::linspace(0.0, 1.0, 5)?.to_vec(), [0.0, 0.25, 0.5, 0.75, 1.0]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn linspace(start: T, stop: T, n: usize) -> Result<Array<T>, NumError> {
        count(&[n], size_of::<T>())?;
        let mut data = room(n)?;
        let (a, b) = (start.to_f64(), stop.to_f64());
        let gaps = n.saturating_sub(1).max(1) as f64;
        // (the difference of two huge numbers can overflow: then by halves)
        let step = if (b - a).is_finite() { (b - a) / gaps } else { b / gaps - a / gaps };
        data.extend((0..n).map(|i| if i > 0 && i + 1 == n { stop } else { T::from_f64(a + i as f64 * step) }));
        Ok(Array::from(data))
    }
}
