//! The basic functions on every element.

use super::super::element::{Complex, Float};
use super::super::{math, special, NumError};
use super::{Array, Operand};

macro_rules! each {
    ($($(#[$doc:meta])* $name:ident $f:expr;)*) => {$(
        $(#[$doc])*
        pub fn $name(&self) -> Result<Array<T>, NumError> {
            self.map(|v| T::from_f64($f(v.to_f64())))
        }
    )*};
}

/// The functions of [`math`] and [`special`] on every element, worked out in `f64` and rounded for `f32`: the same bits on every
/// system. For one that is not here, use [`map`](Array::map).
impl<T: Float> Array<T> {
    each! {
        /// The square roots; NaN for negative numbers.
        sqrt f64::sqrt;
        /// The numbers rounded down.
        floor f64::floor;
        /// The numbers rounded up.
        ceil f64::ceil;
        /// The numbers without their fractions.
        trunc f64::trunc;
        /// The nearest whole numbers; halfway between two, the even one, as in NumPy.
        round f64::round_ties_even;
        /// [`math::exp`] of each.
        ///
        /// ```
        /// use brightkiln::num::Array;
        /// assert_eq!(Array::from(vec![0.0, 1.0]).exp()?.to_vec(), [1.0, std::f64::consts::E]);
        /// # Ok::<(), brightkiln::num::NumError>(())
        /// ```
        exp math::exp;
        /// [`math::exp_m1`] of each.
        exp_m1 math::exp_m1;
        /// [`math::ln`] of each.
        ln math::ln;
        /// [`math::ln_1p`] of each.
        ln_1p math::ln_1p;
        /// [`math::log2`] of each.
        log2 math::log2;
        /// [`math::log10`] of each.
        log10 math::log10;
        /// [`math::cbrt`] of each.
        cbrt math::cbrt;
        /// [`math::sin`] of each.
        sin math::sin;
        /// [`math::cos`] of each.
        cos math::cos;
        /// [`math::tan`] of each.
        tan math::tan;
        /// [`math::asin`] of each.
        asin math::asin;
        /// [`math::acos`] of each.
        acos math::acos;
        /// [`math::atan`] of each.
        atan math::atan;
        /// [`math::sinh`] of each.
        sinh math::sinh;
        /// [`math::cosh`] of each.
        cosh math::cosh;
        /// [`math::tanh`] of each.
        tanh math::tanh;
        /// [`special::erf`] of each.
        erf special::erf;
        /// [`special::gamma`] of each.
        gamma special::gamma;
        /// [`special::ln_gamma`] of each.
        ln_gamma special::ln_gamma;
    }

    /// [`math::atan2`] of each pair: this is y, the other side x.
    pub fn atan2(&self, x: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.zip_map(x, |y, x: T| T::from_f64(math::atan2(y.to_f64(), x.to_f64())))
    }

    /// [`math::hypot`] of each pair.
    pub fn hypot(&self, o: impl Operand<T>) -> Result<Array<T>, NumError> {
        self.zip_map(o, |a, b: T| T::from_f64(math::hypot(a.to_f64(), b.to_f64())))
    }

    /// Where the elements are NaN.
    pub fn is_nan(&self) -> Result<Array<bool>, NumError> {
        self.map(|v| v.is_nan())
    }

    /// Where the elements are neither infinite nor NaN.
    pub fn is_finite(&self) -> Result<Array<bool>, NumError> {
        self.map(|v| v.to_f64().is_finite())
    }
}

impl<T: Float> Array<Complex<T>>
where
    Complex<T>: super::super::element::Element,
{
    /// Complex numbers from their parts.
    pub fn complex(re: &Array<T>, im: impl Operand<T>) -> Result<Array<Complex<T>>, NumError> {
        re.zip_map(im, Complex::new)
    }

    /// The real parts.
    pub fn re(&self) -> Result<Array<T>, NumError> {
        self.map(|v| v.re)
    }

    /// The imaginary parts.
    pub fn im(&self) -> Result<Array<T>, NumError> {
        self.map(|v| v.im)
    }

    /// The distances from 0.
    pub fn magnitude(&self) -> Result<Array<T>, NumError> {
        self.map(Complex::abs)
    }

    /// The angles from the positive real axis.
    pub fn angle(&self) -> Result<Array<T>, NumError> {
        self.map(Complex::arg)
    }

    /// The conjugates.
    pub fn conj(&self) -> Result<Array<Complex<T>>, NumError> {
        self.map(Complex::conj)
    }
}
