//! Numbers with their slopes beside them.

use super::Scalar;
use std::ops::{Add, Div, Mul, Neg, Sub};

/// A number and how much it changes with each of `N` unknowns. Arithmetic with it, and the functions of [`Scalar`], work out the slopes of the result.
///
/// The value and the slopes are `f64`s, or for second slopes, `Dual`s themselves.
///
/// ```
/// use brightkiln::num::autodiff::{Dual, Scalar};
/// let (x, y): (Dual<2>, _) = (Dual::variable(3.0, 0), Dual::variable(4.0, 1));
/// let r = x.hypot(y);
/// assert_eq!((r.value, r.slope), (5.0, [0.6, 0.8]));
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Dual<const N: usize, T = f64> {
    /// The number.
    pub value: T,
    /// How much it changes with each unknown.
    pub slope: [T; N],
}

impl<const N: usize, T: Scalar> Dual<N, T> {
    /// Unknown number `i`, which changes with itself only. An `i` of `N` or more is none of them: a number that does not change.
    #[inline(always)]
    pub fn variable(value: T, i: usize) -> Dual<N, T> {
        let mut slope = [T::constant(0.0); N];
        if let Some(s) = slope.get_mut(i) {
            *s = T::constant(1.0);
        }
        Dual { value, slope }
    }

    /// The result of a function of your own, whose value and slope at this number you know.
    ///
    /// ```
    /// use brightkiln::num::autodiff::{slope, Dual};
    /// // the sine, from a table of one line
    /// let sine = |x: Dual<1>| x.known(0.0, 1.0);
    /// assert_eq!(slope(|x| sine(x * 2.0), 0.0), (0.0, 2.0));
    /// ```
    #[inline(always)]
    pub fn known(self, value: T, slope: T) -> Dual<N, T> {
        self.one(value, slope)
    }

    #[inline(always)]
    pub(super) fn one(self, value: T, by: T) -> Self {
        Dual { value, slope: self.slope.map(|s| s.times(by)) }
    }

    #[inline(always)]
    pub(super) fn two(self, o: Self, value: T, (a, b): (T, T)) -> Self {
        Dual { value, slope: std::array::from_fn(|i| self.slope[i].times(a) + o.slope[i].times(b)) }
    }
}

impl<const N: usize, T: Scalar> Neg for Dual<N, T> {
    type Output = Self;
    #[inline(always)]
    fn neg(self) -> Self {
        Dual { value: -self.value, slope: self.slope.map(|s| -s) }
    }
}

impl<const N: usize, T: Scalar> Add for Dual<N, T> {
    type Output = Self;
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        Dual { value: self.value + o.value, slope: std::array::from_fn(|i| self.slope[i] + o.slope[i]) }
    }
}

impl<const N: usize, T: Scalar> Sub for Dual<N, T> {
    type Output = Self;
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        Dual { value: self.value - o.value, slope: std::array::from_fn(|i| self.slope[i] - o.slope[i]) }
    }
}

impl<const N: usize, T: Scalar> Mul for Dual<N, T> {
    type Output = Self;
    #[inline(always)]
    fn mul(self, o: Self) -> Self {
        self.two(o, self.value * o.value, (o.value, self.value))
    }
}

impl<const N: usize, T: Scalar> Div for Dual<N, T> {
    type Output = Self;
    #[inline(always)]
    fn div(self, o: Self) -> Self {
        let y = self.value / o.value;
        self.two(o, y, (T::constant(1.0) / o.value, -y / o.value))
    }
}

impl<const N: usize, T: Scalar> Add<f64> for Dual<N, T> {
    type Output = Self;
    #[inline(always)]
    fn add(self, o: f64) -> Self {
        Dual { value: self.value + o, ..self }
    }
}

impl<const N: usize, T: Scalar> Sub<f64> for Dual<N, T> {
    type Output = Self;
    #[inline(always)]
    fn sub(self, o: f64) -> Self {
        Dual { value: self.value - o, ..self }
    }
}

impl<const N: usize, T: Scalar> Mul<f64> for Dual<N, T> {
    type Output = Self;
    #[inline(always)]
    fn mul(self, o: f64) -> Self {
        self.one(self.value * o, T::constant(o))
    }
}

impl<const N: usize, T: Scalar> Div<f64> for Dual<N, T> {
    type Output = Self;
    #[inline(always)]
    fn div(self, o: f64) -> Self {
        self.one(self.value / o, T::constant(1.0 / o))
    }
}

impl<const N: usize, T: Scalar> Add<Dual<N, T>> for f64 {
    type Output = Dual<N, T>;
    #[inline(always)]
    fn add(self, o: Dual<N, T>) -> Dual<N, T> {
        o + self
    }
}

impl<const N: usize, T: Scalar> Sub<Dual<N, T>> for f64 {
    type Output = Dual<N, T>;
    #[inline(always)]
    fn sub(self, o: Dual<N, T>) -> Dual<N, T> {
        Dual { value: T::constant(self) - o.value, slope: o.slope.map(|s| -s) }
    }
}

impl<const N: usize, T: Scalar> Mul<Dual<N, T>> for f64 {
    type Output = Dual<N, T>;
    #[inline(always)]
    fn mul(self, o: Dual<N, T>) -> Dual<N, T> {
        o * self
    }
}

impl<const N: usize, T: Scalar> Div<Dual<N, T>> for f64 {
    type Output = Dual<N, T>;
    #[inline(always)]
    fn div(self, o: Dual<N, T>) -> Dual<N, T> {
        let y = T::constant(self) / o.value;
        o.one(y, -y / o.value)
    }
}
