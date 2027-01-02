//! Exact slopes of functions written as ordinary code (since 0.40).
//!
//! | | |
//! |---|---|
//! | the slope of a function of one number | [`slope`] |
//! | how one result changes with each of many numbers | [`gradient`] |
//! | how several results change with each of several numbers | [`jacobian`] |
//! | how the slopes themselves change | [`hessian`] |
//! | the least value of a function, or where several are 0, with such slopes | [`minimize_exact`](super::optimize::minimize_exact), [`root_system_exact`](super::optimize::root_system_exact) |
//!
//! The function is written for any [`Scalar`]: a number that can be an `f64`, or one that carries its slopes along. Each step of the code has a slope that is known, and the
//! steps are put together by the chain rule. So the slopes are right to about as many digits as the results are, where small differences lose half of them.
//!
//! ```
//! use brightkiln::num::autodiff::{gradient, Scalar};
//!
//! /// How high a ball gets that is thrown at some speed and angle.
//! fn height<T: Scalar>(p: &[T]) -> T {
//!     let up = p[0] * p[1].sin();
//!     up * up / (2.0 * 9.81)
//! }
//! // as a plain function
//! assert!((height(&[20.0, 1.0]) - 14.435).abs() < 1e-3);
//! // with how much it gains for a little more speed, and for a little more angle
//! let (h, slopes) = gradient(|p| height(p), &[20.0, 1.0])?;
//! assert!((slopes[0] - 2.0 * h / 20.0).abs() < 1e-12 && slopes[1] > 0.0);
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```
//!
//! There are two kinds of such numbers. A [`Dual`] has a slope for each unknown beside its value, and every step works them all out: that is quick for up to about ten unknowns. A [`Var`] writes each step
//! down on a [`Tape`], which is then read backwards: that takes the time of a few calls of the function, however many unknowns there are, and memory for each step. [`gradient`] uses these, the others `Dual`s.
//!
//! Where a function has an edge, as [`abs`](Scalar::abs) has at 0, the slope is that of one side or 0. Comparisons (`if x > 1.0`) go by the value, and the slope is that of the way taken. What does not depend on an
//! unknown has the slope 0, also where a slope beside it is infinite, as that of the square root at 0 is.

mod dual;
mod tape;

pub use dual::Dual;
pub use tape::{Slopes, Tape, Var};

use super::{math, special, Array, NumError};
use std::f64::consts::{FRAC_2_SQRT_PI, LN_10, LN_2, PI};
use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Div, DivAssign, Mul, MulAssign, Neg, Sub, SubAssign};

/// A [`Dual`] whose value and slopes carry slopes themselves: what [`hessian`] gives its function.
pub type Twice = Dual<4, Dual<4>>;

/// `1 - x²` with all its digits, and those of its slopes.
#[inline(always)]
fn less_square<T: Scalar>(x: T) -> T {
    if x.value().abs() < 0.5 {
        -(x * x) + 1.0
    } else {
        (-x + 1.0) * (x + 1.0)
    }
}

macro_rules! functions {
    ($($(#[$doc:meta])* $name:ident($x:ident) = $value:expr, $slope:expr;)*) => {
        /// Each function with its slope: `(y, dy/dx)`.
        mod rules {
            use super::*;
            $(#[inline(always)]
            pub fn $name<T: Scalar>($x: T) -> (T, T) {
                let y = $x.$name();
                let slope: fn(T, T) -> T = |$x, y| { let _ = ($x, y); $slope(y) };
                (y, slope($x, y))
            })*
        }

        /// A number that a function with slopes can be written for: an `f64`, a [`Dual`] or a [`Var`].
        ///
        /// It has the operators, also with an `f64` on either side, and comparisons, which go by the value. In a function for any `Scalar`, an `f64` on the left is the one thing that Rust cannot promise for all
        /// of them: write `x * 2.0` there, or `T::constant(2.0) * x`.
        ///
        /// The functions are those of [`math`](super::math), with the same bits everywhere. (`x.sin()` for an `x` that is known to be an `f64` is the standard library's, which is not; for a `T: Scalar` it
        /// is the one here.)
        ///
        /// ```
        /// use brightkiln::num::autodiff::{slope, Scalar};
        /// fn bell<T: Scalar>(x: T) -> T {
        ///     (-x * x / 2.0).exp()
        /// }
        /// assert_eq!(bell(0.0), 1.0);
        /// let (y, s) = slope(bell, 1.0);
        /// assert!((s + y).abs() < 1e-15); // the slope is -x times the value
        /// ```
        pub trait Scalar:
            Copy
            + fmt::Debug
            + PartialEq
            + PartialOrd
            + PartialEq<f64>
            + PartialOrd<f64>
            + From<f64>
            + Neg<Output = Self>
            + Add<Output = Self>
            + Sub<Output = Self>
            + Mul<Output = Self>
            + Div<Output = Self>
            + Add<f64, Output = Self>
            + Sub<f64, Output = Self>
            + Mul<f64, Output = Self>
            + Div<f64, Output = Self>
            + AddAssign
            + SubAssign
            + MulAssign
            + DivAssign
            + AddAssign<f64>
            + SubAssign<f64>
            + MulAssign<f64>
            + DivAssign<f64>
            + Sum
        {
            /// A number that depends on no unknown.
            fn constant(x: f64) -> Self;
            /// The number alone.
            fn value(self) -> f64;
            #[doc(hidden)]
            fn is_nothing(self) -> bool;
            /// The product of two slopes: 0 if either is 0, also if the other is infinite.
            #[doc(hidden)]
            fn times(self, o: Self) -> Self;
            /// `self` to the power `y`. At and below 0, where the slope for a change of the power is not a number, it is taken as 0 if the result is one.
            fn pow(self, y: Self) -> Self;
            /// To a power that is a plain number.
            fn powf(self, y: f64) -> Self;
            /// To a whole power.
            #[inline(always)]
            fn powi(self, n: i32) -> Self {
                match n {
                    1 => self,
                    2 => self * self,
                    3 => self * self * self,
                    -1 => Self::constant(1.0) / self,
                    _ => Self::powf(self, f64::from(n)),
                }
            }
            /// The length of the vector from `(0, 0)` to `(self, y)`, without overflow on the way.
            fn hypot(self, y: Self) -> Self;
            /// The angle of the point `(x, self)`, from -pi to pi.
            fn atan2(self, x: Self) -> Self;
            /// The sine and the cosine.
            #[inline(always)]
            fn sin_cos(self) -> (Self, Self) {
                (self.sin(), self.cos())
            }
            /// The size without the sign. The slope at 0 is 0.
            #[inline(always)]
            fn abs(self) -> Self {
                if self < 0.0 {
                    -self
                } else if self == 0.0 {
                    Self::constant(0.0)
                } else {
                    self
                }
            }
            /// The smaller one; the first if they are equal, and the other if one is NaN.
            #[inline(always)]
            fn min(self, o: Self) -> Self {
                if o < self || self.value().is_nan() {
                    o
                } else {
                    self
                }
            }
            /// The larger one; the first if they are equal, and the other if one is NaN.
            #[inline(always)]
            fn max(self, o: Self) -> Self {
                if o > self || self.value().is_nan() {
                    o
                } else {
                    self
                }
            }
            $($(#[$doc])* fn $name(self) -> Self;)*
        }

        impl Scalar for f64 {
            #[inline(always)]
            fn constant(x: f64) -> f64 {
                x
            }
            #[inline(always)]
            fn value(self) -> f64 {
                self
            }
            #[inline(always)]
            fn is_nothing(self) -> bool {
                self == 0.0
            }
            #[inline(always)]
            fn times(self, o: f64) -> f64 {
                if self == 0.0 || o == 0.0 {
                    0.0
                } else {
                    self * o
                }
            }
            fn pow(self, y: f64) -> f64 {
                math::pow(self, y)
            }
            fn powf(self, y: f64) -> f64 {
                math::pow(self, y)
            }
            fn hypot(self, y: f64) -> f64 {
                math::hypot(self, y)
            }
            fn atan2(self, x: f64) -> f64 {
                math::atan2(self, x)
            }
            fn sin_cos(self) -> (f64, f64) {
                math::sin_cos(self)
            }
            $(fn $name(self) -> f64 {
                let f: fn(f64) -> f64 = $value;
                f(self)
            })*
        }

        impl<const N: usize, T: Scalar> Scalar for Dual<N, T> {
            #[inline(always)]
            fn constant(x: f64) -> Self {
                Dual { value: T::constant(x), slope: [T::constant(0.0); N] }
            }
            #[inline(always)]
            fn value(self) -> f64 {
                self.value.value()
            }
            #[inline(always)]
            fn is_nothing(self) -> bool {
                self.value.is_nothing() && self.slope.iter().all(|s| s.is_nothing())
            }
            #[inline(always)]
            fn times(self, o: Self) -> Self {
                self.two(o, self.value.times(o.value), (o.value, self.value))
            }
            fn pow(self, y: Self) -> Self {
                let (v, by) = (pow(self.value, y.value), power(self.value, y.value));
                self.two(y, v, by)
            }
            fn powf(self, y: f64) -> Self {
                let c = T::constant(y);
                self.one(pow(self.value, c), power(self.value, c).0)
            }
            fn hypot(self, y: Self) -> Self {
                let h = self.value.hypot(y.value);
                self.two(y, h, lengths(self.value, y.value, h))
            }
            fn atan2(self, x: Self) -> Self {
                self.two(x, T::atan2(self.value, x.value), turns(self.value, x.value))
            }
            fn sin_cos(self) -> (Self, Self) {
                let (s, c) = T::sin_cos(self.value);
                (self.one(s, c), self.one(c, -s))
            }
            $(#[inline]
            fn $name(self) -> Self {
                let (y, s) = rules::$name(self.value);
                self.one(y, s)
            })*
        }

        impl Scalar for Var<'_> {
            #[inline(always)]
            fn constant(x: f64) -> Self {
                Var::from(x)
            }
            #[inline(always)]
            fn value(self) -> f64 {
                self.number()
            }
            #[inline(always)]
            fn is_nothing(self) -> bool {
                self.number() == 0.0 && self.is_constant()
            }
            #[inline(always)]
            fn times(self, o: Self) -> Self {
                self.two(o, self.number().times(o.number()), (o.number(), self.number()))
            }
            fn pow(self, y: Self) -> Self {
                let (a, b) = (self.number(), y.number());
                self.two(y, math::pow(a, b), power(a, b))
            }
            fn powf(self, y: f64) -> Self {
                self.one(math::pow(self.number(), y), power(self.number(), y).0)
            }
            fn hypot(self, y: Self) -> Self {
                let (a, b) = (self.number(), y.number());
                let h = math::hypot(a, b);
                self.two(y, h, lengths(a, b, h))
            }
            fn atan2(self, x: Self) -> Self {
                let (a, b) = (self.number(), x.number());
                self.two(x, math::atan2(a, b), turns(a, b))
            }
            fn sin_cos(self) -> (Self, Self) {
                let (s, c) = math::sin_cos(self.number());
                (self.one(s, c), self.one(c, -s))
            }
            $(#[inline]
            fn $name(self) -> Self {
                let (y, s) = rules::$name(self.number());
                self.one(y, s)
            })*
        }
    };
}

functions! {
    /// The square root.
    sqrt(x) = f64::sqrt, |y: T| T::constant(0.5) / y;
    /// The cube root, also of negative numbers.
    cbrt(x) = math::cbrt, |y: T| T::constant(1.0) / (y * y * 3.0);
    /// `e` to the power `self`.
    exp(x) = math::exp, |y: T| y;
    /// 2 to the power `self`.
    exp2(x) = math::exp2, |y: T| y * LN_2;
    /// 10 to the power `self`.
    exp10(x) = math::exp10, |y: T| y * LN_10;
    /// `exp(self) - 1`, with its digits near 0.
    exp_m1(x) = math::exp_m1, |_| x.exp();
    /// The natural logarithm.
    ln(x) = math::ln, |_| T::constant(1.0) / x;
    /// The logarithm to base 2.
    log2(x) = math::log2, |_| T::constant(1.0 / LN_2) / x;
    /// The logarithm to base 10.
    log10(x) = math::log10, |_| T::constant(1.0 / LN_10) / x;
    /// `ln(1 + self)`, with its digits near 0.
    ln_1p(x) = math::ln_1p, |_| T::constant(1.0) / (x + 1.0);
    /// The sine of an angle in radians.
    sin(x) = math::sin, |_| x.cos();
    /// The cosine of an angle in radians.
    cos(x) = math::cos, |_| -x.sin();
    /// The tangent of an angle in radians.
    tan(x) = math::tan, |y: T| y * y + 1.0;
    /// The sine of `self` half turns.
    sin_pi(x) = math::sin_pi, |_| x.cos_pi() * PI;
    /// The cosine of `self` half turns.
    cos_pi(x) = math::cos_pi, |_| x.sin_pi() * -PI;
    /// The angle whose sine this is.
    asin(x) = math::asin, |_| T::constant(1.0) / less_square(x).sqrt();
    /// The angle whose cosine this is.
    acos(x) = math::acos, |_| T::constant(-1.0) / less_square(x).sqrt();
    /// The angle whose tangent this is.
    atan(x) = math::atan, |_| T::constant(1.0) / (x * x + 1.0);
    /// The hyperbolic sine.
    sinh(x) = math::sinh, |_| x.cosh();
    /// The hyperbolic cosine.
    cosh(x) = math::cosh, |_| x.sinh();
    /// The hyperbolic tangent.
    tanh(x) = math::tanh, |_| { let c = T::constant(1.0) / x.cosh(); c * c };
    /// The number whose hyperbolic sine this is.
    asinh(x) = math::asinh, |_| T::constant(1.0) / x.hypot(T::constant(1.0));
    /// The number, not below 0, whose hyperbolic cosine this is.
    acosh(x) = math::acosh, |_| T::constant(1.0) / ((x - 1.0).sqrt() * (x + 1.0).sqrt());
    /// The number whose hyperbolic tangent this is.
    atanh(x) = math::atanh, |_| T::constant(1.0) / less_square(x);
    /// The error function.
    erf(x) = special::erf, |_| (-x * x).exp() * FRAC_2_SQRT_PI;
    /// `1 - erf(self)`, with its digits when it is small.
    erfc(x) = special::erfc, |_| (-x * x).exp() * -FRAC_2_SQRT_PI;
}

/// `x` to the power `y`: for a `y` that carries nothing, by the way that asks for no logarithm.
fn pow<T: Scalar>(x: T, y: T) -> T {
    if (y - y.value()).is_nothing() {
        T::powf(x, y.value())
    } else {
        x.pow(y)
    }
}

/// The slopes of `x` to the power `y`, for `x` and for `y`.
fn power<T: Scalar>(x: T, y: T) -> (T, T) {
    let nothing = T::constant(0.0);
    let first = if y.is_nothing() { nothing } else { y.times(pow(x, y - 1.0)) };
    (first, if x > 0.0 { pow(x, y).times(x.ln()) } else { nothing })
}

/// The slopes of the length `h` of `(x, y)`.
fn lengths<T: Scalar>(x: T, y: T, h: T) -> (T, T) {
    if h == 0.0 {
        return (T::constant(0.0), T::constant(0.0));
    }
    (x / h, y / h)
}

/// The slopes of the angle of `(x, y)`, for `y` and for `x`.
fn turns<T: Scalar>(y: T, x: T) -> (T, T) {
    // (in two divisions, as the square of the length can be too large or too small)
    let h = x.hypot(y);
    (x / h / h, -(y / h / h))
}

/// A function of one number, and its slope there: what [`root_newton`](super::optimize::root_newton) asks for.
///
/// ```
/// use brightkiln::num::{autodiff::{slope, Scalar}, optimize};
/// assert_eq!(slope(|x| x * x * x, 2.0), (8.0, 12.0));
/// let r = optimize::root_newton(|x| slope(|x| x.exp() - 5.0, x), 1.0)?;
/// assert!((r.x - 5f64.ln()).abs() < 1e-15);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn slope(f: impl FnOnce(Dual<1>) -> Dual<1>, x: f64) -> (f64, f64) {
    let y = f(Dual::variable(x, 0));
    (y.value, y.slope[0])
}

/// A function of any number of unknowns at `x`, and its slope for each of them: how much it changes with that one, for a small change.
///
/// It takes the time of a few calls of the function, however many unknowns there are, and 24 bytes for each step of the function while it runs. An error if there is no memory for that.
///
/// (A function `f` that is written for any [`Scalar`] goes in as `|x| f(x)`: by its name alone, Rust says that it is "not general enough".)
///
/// ```
/// use brightkiln::num::autodiff::{gradient, Scalar, Var};
/// // a thousand unknowns at once
/// let x: Vec<f64> = (0..1000).map(f64::from).collect();
/// let (sum, slopes) = gradient(|x| x.iter().map(|&x| x * x).sum(), &x)?;
/// assert_eq!(sum, 332_833_500.0);
/// assert!(slopes.iter().zip(&x).all(|(s, x)| *s == 2.0 * x));
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn gradient(f: impl for<'t> Fn(&[Var<'t>]) -> Var<'t>, x: &[f64]) -> Result<(f64, Vec<f64>), NumError> {
    let mut slopes = super::array::room(x.len())?;
    slopes.resize(x.len(), 0.0);
    let y = Tape::new().gradient(f, x, &mut slopes)?;
    Ok((y, slopes))
}

/// Several functions at `x`, and the slope of each (a row) for each unknown (a column). `f` gets the unknowns, and writes the `many` results into its second argument, which are 0 at first.
///
/// It calls the function once for every eight unknowns.
///
/// ```
/// use brightkiln::num::autodiff::{jacobian, Scalar};
/// // from an angle and a distance to a place
/// let (at, slopes) = jacobian(|p, out| {
///     let (sin, cos) = p[0].sin_cos();
///     (out[0], out[1]) = (p[1] * cos, p[1] * sin);
/// }, &[0.0, 3.0], 2)?;
/// assert_eq!(at, [3.0, 0.0]);
/// assert_eq!(slopes.to_vec(), [0.0, 1.0, 3.0, 0.0]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn jacobian(
    mut f: impl FnMut(&[Dual<8>], &mut [Dual<8>]),
    x: &[f64],
    many: usize,
) -> Result<(Vec<f64>, Array<f64>), NumError> {
    let n = x.len();
    let mut slopes = super::array::room(super::array::count(&[many, n], size_of::<f64>())?)?;
    slopes.resize(many * n, 0.0);
    let mut values = super::array::room(many)?;
    values.resize(many, 0.0);
    let (mut p, mut out) = (super::array::room(n)?, super::array::room(many)?);
    for from in (0..n.max(1)).step_by(8) {
        p.clear();
        p.extend(x.iter().enumerate().map(|(i, &x)| Dual::variable(x, i.wrapping_sub(from))));
        out.clear();
        out.resize(many, Dual::constant(0.0));
        f(&p, &mut out);
        for (i, y) in out.iter().enumerate() {
            values[i] = y.value;
            let to = (from + 8).min(n);
            slopes[i * n + from.min(to)..i * n + to].copy_from_slice(&y.slope[..to - from.min(to)]);
        }
    }
    Ok((values, Array::new(&[many, n], slopes)?))
}

/// A function at `x`, its slopes, and how each slope changes with each unknown: a symmetric matrix.
///
/// It calls the function about `n² / 32` times for `n` unknowns, so it is for some dozens of them.
///
/// ```
/// use brightkiln::num::autodiff::{hessian, Scalar};
/// let (y, slopes, bends) = hessian(|p| p[0] * p[0] * p[1] + p[1].exp(), &[3.0, 0.0])?;
/// assert_eq!((y, slopes), (1.0, vec![0.0, 10.0]));
/// assert_eq!(bends.to_vec(), [0.0, 6.0, 6.0, 1.0]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn hessian(mut f: impl FnMut(&[Twice]) -> Twice, x: &[f64]) -> Result<(f64, Vec<f64>, Array<f64>), NumError> {
    let n = x.len();
    let mut bends = super::array::room(super::array::count(&[n, n], size_of::<f64>())?)?;
    bends.resize(n * n, 0.0);
    let mut slopes = super::array::room(n)?;
    slopes.resize(n, 0.0);
    let mut p = super::array::room(n)?;
    let mut value = 0.0;
    for a in (0..n.max(1)).step_by(4) {
        for b in (0..=a).step_by(4) {
            p.clear();
            p.extend(x.iter().enumerate().map(|(i, &x)| {
                let mut t = Twice::variable(Dual::variable(x, i.wrapping_sub(b)), i.wrapping_sub(a));
                t.value.value = x;
                t
            }));
            let y = f(&p);
            value = y.value.value;
            for i in a..(a + 4).min(n) {
                slopes[i] = y.slope[i - a].value;
                for j in b..(b + 4).min(i + 1) {
                    let s = y.slope[i - a].slope[j - b];
                    (bends[i * n + j], bends[j * n + i]) = (s, s);
                }
            }
        }
    }
    Ok((value, slopes, Array::new(&[n, n], bends)?))
}

/// The operators that follow from the others, for both kinds.
macro_rules! more_operators {
    ([$($p:tt)*] $t:ty) => {
        more_operators!(@op [$($p)*] $t, Add add AddAssign add_assign);
        more_operators!(@op [$($p)*] $t, Sub sub SubAssign sub_assign);
        more_operators!(@op [$($p)*] $t, Mul mul MulAssign mul_assign);
        more_operators!(@op [$($p)*] $t, Div div DivAssign div_assign);
        impl<$($p)*> From<f64> for $t {
            #[inline(always)]
            fn from(x: f64) -> Self {
                Self::constant(x)
            }
        }
        /// By the value alone.
        impl<$($p)*> PartialEq for $t {
            fn eq(&self, o: &Self) -> bool {
                self.value() == o.value()
            }
        }
        /// By the value alone.
        impl<$($p)*> PartialOrd for $t {
            fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
                self.value().partial_cmp(&o.value())
            }
        }
        impl<$($p)*> PartialEq<f64> for $t {
            fn eq(&self, o: &f64) -> bool {
                self.value() == *o
            }
        }
        impl<$($p)*> PartialOrd<f64> for $t {
            fn partial_cmp(&self, o: &f64) -> Option<std::cmp::Ordering> {
                self.value().partial_cmp(o)
            }
        }
        impl<$($p)*> Sum for $t {
            fn sum<I: Iterator<Item = Self>>(all: I) -> Self {
                all.fold(Self::constant(0.0), |s, x| s + x)
            }
        }
    };
    (@op [$($p:tt)*] $t:ty, $op:ident $f:ident $assign:ident $g:ident) => {
        impl<$($p)*> $assign for $t {
            #[inline(always)]
            fn $g(&mut self, o: Self) {
                *self = $op::$f(*self, o);
            }
        }
        impl<$($p)*> $assign<f64> for $t {
            #[inline(always)]
            fn $g(&mut self, o: f64) {
                *self = $op::$f(*self, o);
            }
        }
    };
}
more_operators!([const N: usize, T: Scalar] Dual<N, T>);
more_operators!(['t] Var<'t>);
