//! Arithmetic, comparisons and bits, on two arrays or an array and a number.

use super::super::element::{Bits, Element, Field, Integer, Number, Real, Trouble};
use super::super::NumError;
use super::{count, nth, room, runs, Array};
use crate::ErrorKind;

/// How many elements [`Array::checked`] does at a time.
const BLOCK: usize = 256;

/// The other side of an operation: a number, an array or a reference to one.
pub trait Operand<T: Element> {
    /// It as an array (of no dimensions, for a number).
    fn array(self) -> Array<T>;
}

impl<T: Element> Operand<T> for T {
    fn array(self) -> Array<T> {
        Array::scalar(self)
    }
}

impl<T: Element> Operand<T> for &Array<T> {
    fn array(self) -> Array<T> {
        self.clone()
    }
}

impl<T: Element> Operand<T> for Array<T> {
    fn array(self) -> Array<T> {
        self
    }
}

/// The shape that two shapes go into.
pub(in super::super) fn both(a: &[usize], b: &[usize]) -> Result<Vec<usize>, NumError> {
    let n = a.len().max(b.len());
    let at = |s: &[usize], i: usize| (i + s.len()).checked_sub(n).map_or(1, |i| s[i]);
    (0..n)
        .map(|i| match (at(a, i), at(b, i)) {
            (x, y) if x == y => Ok(x),
            (1, y) => Ok(y),
            (x, 1) => Ok(x),
            _ => Err(NumError::invalid(format!("the shapes {a:?} and {b:?} do not match"))),
        })
        .collect()
}

/// What went wrong with whole numbers, as an error.
pub(in super::super) fn fine<T: Element>(t: Trouble, what: &str) -> Result<(), NumError> {
    let (ty, [overflow, zero, negative]) = (T::dtype(), t.all());
    if zero {
        return Err(NumError::invalid(format!("{what}: a whole number ({ty}) divided by 0")));
    }
    if negative {
        return Err(NumError::invalid(format!("{what}: a whole number ({ty}) to a negative power")));
    }
    if overflow {
        return Err(NumError::new(ErrorKind::Limit, format!("{what}: a result does not fit in {ty}")));
    }
    Ok(())
}

impl<T: Element> Array<T> {
    /// What a function makes of the elements of two arrays, pair by pair.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::from(vec![1.0, 5.0]);
    /// assert_eq!(a.zip_map(3.0, |x, y| x > y)?.to_vec(), [false, true]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn zip_map<U: Element, V: Element>(
        &self,
        o: impl Operand<U>,
        mut f: impl FnMut(T, U) -> V,
    ) -> Result<Array<V>, NumError> {
        let o = o.array();
        let shape = both(&self.shape, &o.shape)?;
        let n = count(&shape, std::mem::size_of::<V>())?;
        let (a, b) = (self.broadcast_to(&shape)?, o.broadcast_to(&shape)?);
        let mut out = room(n)?;
        runs(&shape, [&a.strides, &b.strides], [a.offset, b.offset], |[i, j], steps, n| match steps {
            [1, 1] => out.extend(a.data[i..i + n].iter().zip(&b.data[j..j + n]).map(|(&x, &y)| f(x, y))),
            [1, 0] => {
                let y = b.data[j];
                out.extend(a.data[i..i + n].iter().map(|&x| f(x, y)));
            }
            [0, 1] => {
                let x = a.data[i];
                out.extend(b.data[j..j + n].iter().map(|&y| f(x, y)));
            }
            [s, t] => out.extend((0..n).map(|k| f(a.data[nth(i, s, k)], b.data[nth(j, t, k)]))),
        });
        Ok(Array::raw(shape, out))
    }

    /// The same, with what can go wrong with whole numbers.
    fn checked(
        &self,
        o: impl Operand<T>,
        what: &str,
        f: impl Fn(T, T, &mut Trouble) -> T,
    ) -> Result<Array<T>, NumError> {
        let o = o.array();
        let shape = both(&self.shape, &o.shape)?;
        let n = count(&shape, std::mem::size_of::<T>())?;
        let (a, b) = (self.broadcast_to(&shape)?, o.broadcast_to(&shape)?);
        let mut out = room(n)?;
        // by way of a small buffer: so the compiler does several elements at once, which it does not when they go straight to `out` (then whole
        // numbers take eight times as long)
        let (mut all, mut buf) = (Trouble::default(), [T::default(); BLOCK]);
        runs(&shape, [&a.strides, &b.strides], [a.offset, b.offset], |[i, j], [s, t], n| {
            for from in (0..n).step_by(BLOCK) {
                let k = BLOCK.min(n - from);
                let (i, j, buf, mut trouble) = (nth(i, s, from), nth(j, t, from), &mut buf[..k], all);
                match [s, t] {
                    [1, 1] => {
                        for ((v, &x), &y) in buf.iter_mut().zip(&a.data[i..i + k]).zip(&b.data[j..j + k]) {
                            *v = f(x, y, &mut trouble);
                        }
                    }
                    [1, 0] => {
                        let y = b.data[j];
                        buf.iter_mut().zip(&a.data[i..i + k]).for_each(|(v, &x)| *v = f(x, y, &mut trouble));
                    }
                    [0, 1] => {
                        let x = a.data[i];
                        buf.iter_mut().zip(&b.data[j..j + k]).for_each(|(v, &y)| *v = f(x, y, &mut trouble));
                    }
                    _ => {
                        for (k, v) in buf.iter_mut().enumerate() {
                            *v = f(a.data[nth(i, s, k)], b.data[nth(j, t, k)], &mut trouble);
                        }
                    }
                }
                all = trouble;
                out.extend_from_slice(buf);
            }
        });
        fine::<T>(all, what)?;
        Ok(Array::raw(shape, out))
    }

    /// Where the elements are equal.
    pub fn equal(&self, o: impl Operand<T>) -> Result<Array<bool>, NumError> {
        self.zip_map(o, |a, b| a == b)
    }

    /// Where the elements are not equal.
    pub fn not_equal(&self, o: impl Operand<T>) -> Result<Array<bool>, NumError> {
        self.zip_map(o, |a, b| a != b)
    }
}

impl<T: Number> Array<T> {
    /// The sums. A whole number that overflows is an error; [`wrapping_add`](Array::wrapping_add) lets it.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::new(&[2, 2], vec![1u8, 2, 3, 250])?;
    /// assert_eq!(a.add(5)?.to_vec(), [6, 7, 8, 255]);
    /// assert!(a.add(6).is_err());
    /// assert_eq!(a.wrapping_add(6)?.to_vec(), [7, 8, 9, 0]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn add(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.checked(o, "add", T::add_or)
    }

    /// The differences.
    pub fn sub(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.checked(o, "sub", T::sub_or)
    }

    /// The products, element by element.
    pub fn mul(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.checked(o, "mul", T::mul_or)
    }

    /// The elements with their signs changed. For unsigned types an error, unless they are all 0.
    pub fn neg(&self) -> Result<Array<T>, NumError> {
        // (from -0.0, so that 0.0 becomes -0.0; 0 in whole numbers)
        let mut t = Trouble::default();
        let minus = T::from_wide(super::super::element::Wide::Complex(-0.0, -0.0)).unwrap_or_default();
        let out = self.map(|v| minus.sub_or(v, &mut t))?;
        fine::<T>(t, "neg")?;
        Ok(out)
    }
}

impl<T: Field> Array<T> {
    /// The quotients, of floating-point and complex numbers. For whole numbers, use [`floor_div`](Array::floor_div) or
    /// [`cast`](Array::cast) them first.
    pub fn div(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.zip_map(o, |a, b| a / b)
    }
}

impl<T: Real> Array<T> {
    /// The quotients rounded down to whole numbers, as Python's `//` has them: `-7 // 2` is -4.
    pub fn floor_div(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.checked(o, "floor_div", T::floor_div_or)
    }

    /// The remainders of [`floor_div`](Array::floor_div), with the sign of the divisor, as Python's `%` has them: `-7 % 2` is 1.
    ///
    /// ```
    /// use brightkiln::num::Array;
    /// let a = Array::from(vec![7, -7]);
    /// assert_eq!((a.floor_div(2)?.to_vec(), a.rem(2)?.to_vec()), (vec![3, -4], vec![1, 1]));
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn rem(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.checked(o, "rem", T::rem_or)
    }

    /// The elements to the powers of the other side.
    pub fn pow(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.checked(o, "pow", T::pow_or)
    }

    /// The elements without their signs.
    pub fn abs(&self) -> Result<Array<T>, NumError> {
        let mut t = Trouble::default();
        let out = self.map(|v| v.abs_or(&mut t))?;
        fine::<T>(t, "abs")?;
        Ok(out)
    }

    /// The smaller of each pair; NaN if one of them is.
    pub fn minimum(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.zip_map(o, |a, b| if a.is_nan() || a <= b { a } else { b })
    }

    /// The larger of each pair; NaN if one of them is.
    pub fn maximum(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.zip_map(o, |a, b| if a.is_nan() || a >= b { a } else { b })
    }

    /// The elements moved into the range from `low` to `high`.
    pub fn clip(&self, low: impl Operand<T>, high: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.maximum(low)?.minimum(high)
    }

    /// Where the elements are less than the other side's.
    pub fn less(&self, o: impl Operand<T>) -> Result<Array<bool>, NumError> {
        self.zip_map(o, |a, b| a < b)
    }

    /// Where they are less or equal.
    pub fn less_equal(&self, o: impl Operand<T>) -> Result<Array<bool>, NumError> {
        self.zip_map(o, |a, b| a <= b)
    }

    /// Where they are greater.
    pub fn greater(&self, o: impl Operand<T>) -> Result<Array<bool>, NumError> {
        self.zip_map(o, |a, b| a > b)
    }

    /// Where they are greater or equal.
    pub fn greater_equal(&self, o: impl Operand<T>) -> Result<Array<bool>, NumError> {
        self.zip_map(o, |a, b| a >= b)
    }

    /// Where the elements are within `absolute + relative * |other side|` of each other; equal infinities are, NaN never is.
    pub fn close(&self, o: impl Operand<T>, relative: f64, absolute: f64) -> Result<Array<bool>, NumError> {
        self.zip_map(o, |a: T, b: T| {
            let (x, y) = (a.to_f64(), b.to_f64());
            a == b || (y.is_finite() && (x - y).abs() <= absolute + relative * y.abs())
        })
    }
}

impl<T: Integer> Array<T> {
    /// The sums, wrapped around where they overflow.
    pub fn wrapping_add(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.zip_map(o, T::wrapping_add)
    }

    /// The differences, wrapped around where they overflow.
    pub fn wrapping_sub(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.zip_map(o, T::wrapping_sub)
    }

    /// The products, wrapped around where they overflow.
    pub fn wrapping_mul(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.zip_map(o, T::wrapping_mul)
    }
}

impl<T: Bits> Array<T> {
    /// Both: of booleans, or bit by bit.
    pub fn and(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.zip_map(o, T::and)
    }

    /// Either or both.
    pub fn or(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.zip_map(o, T::or)
    }

    /// One but not both.
    pub fn xor(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.zip_map(o, T::xor)
    }

    /// The opposite.
    pub fn not(&self) -> Result<Array<T>, NumError> {
        self.map(T::not)
    }
}
