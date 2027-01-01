//! What an array can hold: booleans, whole numbers, floating-point numbers and complex numbers.

use super::linalg::product::{self, Job};
use super::{math, NumError};
use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, Div, Mul, Neg, Sub};

/// The type of an array's elements, as a value. The names are NumPy's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DType {
    /// `bool`.
    Bool,
    /// `i8`.
    I8,
    /// `i16`.
    I16,
    /// `i32`.
    I32,
    /// `i64`.
    I64,
    /// `u8`.
    U8,
    /// `u16`.
    U16,
    /// `u32`.
    U32,
    /// `u64`.
    U64,
    /// `f32`.
    F32,
    /// `f64`.
    F64,
    /// [`Complex<f32>`].
    C64,
    /// [`Complex<f64>`].
    C128,
}

impl DType {
    /// NumPy's name for it: `"bool"`, `"int32"`, `"float64"`, `"complex128"`.
    pub fn name(self) -> &'static str {
        match self {
            DType::Bool => "bool",
            DType::I8 => "int8",
            DType::I16 => "int16",
            DType::I32 => "int32",
            DType::I64 => "int64",
            DType::U8 => "uint8",
            DType::U16 => "uint16",
            DType::U32 => "uint32",
            DType::U64 => "uint64",
            DType::F32 => "float32",
            DType::F64 => "float64",
            DType::C64 => "complex64",
            DType::C128 => "complex128",
        }
    }

    pub(super) fn is_complex(self) -> bool {
        matches!(self, DType::C64 | DType::C128)
    }

    /// Is it one of the eight types of whole numbers?
    pub(super) fn is_integer(self) -> bool {
        !matches!(self, DType::Bool | DType::F32 | DType::F64 | DType::C64 | DType::C128)
    }

    /// How many bytes one element takes.
    pub fn size(self) -> usize {
        match self {
            DType::Bool | DType::I8 | DType::U8 => 1,
            DType::I16 | DType::U16 => 2,
            DType::I32 | DType::U32 | DType::F32 => 4,
            DType::I64 | DType::U64 | DType::F64 | DType::C64 => 8,
            DType::C128 => 16,
        }
    }
}

impl fmt::Display for DType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A complex number, `re + im i`.
///
/// ```
/// use brightkiln::num::Complex;
/// let i = Complex::new(0.0, 1.0);
/// assert_eq!(i * i, Complex::new(-1.0, 0.0));
/// assert_eq!(Complex::new(3.0, 4.0).abs(), 5.0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Complex<T> {
    /// The real part.
    pub re: T,
    /// The imaginary part.
    pub im: T,
}

impl<T> Complex<T> {
    /// A number from its two parts.
    pub const fn new(re: T, im: T) -> Complex<T> {
        Complex { re, im }
    }
}

impl<T: Float> Complex<T> {
    /// The number at a distance from 0 and an angle in radians.
    pub fn from_polar(r: T, angle: T) -> Complex<T> {
        let (s, c) = math::sin_cos(angle.to_f64());
        Complex::new(T::from_f64(r.to_f64() * c), T::from_f64(r.to_f64() * s))
    }

    fn wide(self) -> (f64, f64) {
        (self.re.to_f64(), self.im.to_f64())
    }

    fn narrow(re: f64, im: f64) -> Complex<T> {
        Complex::new(T::from_f64(re), T::from_f64(im))
    }

    /// The distance from 0.
    pub fn abs(self) -> T {
        let (re, im) = self.wide();
        T::from_f64(math::hypot(re, im))
    }

    /// The angle from the positive real axis, from -pi to pi.
    pub fn arg(self) -> T {
        let (re, im) = self.wide();
        T::from_f64(math::atan2(im, re))
    }

    /// The conjugate, `re - im i`.
    pub fn conj(self) -> Complex<T> {
        Complex::new(self.re, -self.im)
    }

    /// `e` to the power of the number.
    pub fn exp(self) -> Complex<T> {
        let (re, im) = self.wide();
        let e = math::exp(re);
        if im == 0.0 {
            return Complex::narrow(e, im);
        }
        let (s, c) = math::sin_cos(im);
        Complex::narrow(e * c, e * s)
    }

    /// The natural logarithm, its imaginary part from -pi to pi.
    pub fn ln(self) -> Complex<T> {
        let (re, im) = self.wide();
        Complex::narrow(math::ln(math::hypot(re, im)), math::atan2(im, re))
    }

    /// The square root whose real part is not negative.
    pub fn sqrt(self) -> Complex<T> {
        let (re, im) = self.wide();
        if re == 0.0 && im == 0.0 {
            return Complex::narrow(0.0, im);
        }
        if im.is_infinite() {
            return Complex::narrow(f64::INFINITY, im);
        }
        // (halves, so that the sum cannot overflow)
        let h = (re.abs() * 0.5 + math::hypot(re * 0.5, im * 0.5)).sqrt();
        if re >= 0.0 {
            Complex::narrow(h, im / (2.0 * h))
        } else {
            Complex::narrow(im.abs() / (2.0 * h), h.copysign(im))
        }
    }
}

impl<T: Add<Output = T>> Add for Complex<T> {
    type Output = Complex<T>;
    fn add(self, o: Complex<T>) -> Complex<T> {
        Complex::new(self.re + o.re, self.im + o.im)
    }
}

impl<T: Sub<Output = T>> Sub for Complex<T> {
    type Output = Complex<T>;
    fn sub(self, o: Complex<T>) -> Complex<T> {
        Complex::new(self.re - o.re, self.im - o.im)
    }
}

impl<T: Copy + Add<Output = T> + Sub<Output = T> + Mul<Output = T>> Mul for Complex<T> {
    type Output = Complex<T>;
    fn mul(self, o: Complex<T>) -> Complex<T> {
        Complex::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
}

impl<T: Float> Div for Complex<T> {
    type Output = Complex<T>;
    /// By Smith's method, which does not overflow where the result does not.
    fn div(self, o: Complex<T>) -> Complex<T> {
        let ((a, b), (c, d)) = (self.wide(), o.wide());
        if c.abs() >= d.abs() {
            let r = d / c;
            if c == 0.0 {
                return Complex::narrow(a / c, b / c);
            }
            let q = c + d * r;
            Complex::narrow((a + b * r) / q, (b - a * r) / q)
        } else {
            let r = c / d;
            let q = c * r + d;
            Complex::narrow((a * r + b) / q, (b * r - a) / q)
        }
    }
}

impl<T: Neg<Output = T>> Neg for Complex<T> {
    type Output = Complex<T>;
    fn neg(self) -> Complex<T> {
        Complex::new(-self.re, -self.im)
    }
}

impl<T: fmt::Display + Copy + PartialOrd + Default> fmt::Display for Complex<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let im = self.im.to_string();
        f.pad(&format!("{}{}{im}i", self.re, if im.starts_with('-') { "" } else { "+" }))
    }
}

mod sealed {
    use super::Complex;

    /// A number on its way from one type to another.
    #[derive(Clone, Copy)]
    pub enum Wide {
        Int(i128),
        Real(f64),
        Complex(f64, f64),
    }

    pub trait Sealed: Sized {
        fn wide(self) -> Wide;
        /// The value in this type, if it fits; a fraction is cut off.
        fn from_wide(w: Wide) -> Option<Self>;
        /// The nearest value this type has; 0 for NaN in a whole number.
        fn from_wide_clamped(w: Wide) -> Self;
        /// How it is shown in an array: the shortest digits that give the number back, very large and small ones with an exponent.
        fn text(self) -> String;
        /// The value from its bytes, as many as it takes, the last first if `swap`.
        fn from_bytes(bytes: &[u8], swap: bool) -> Self;
        /// Puts its bytes at the end, the lowest first.
        fn put_bytes(self, out: &mut Vec<u8>);
    }

    impl Sealed for bool {
        #[inline(always)]
        fn wide(self) -> Wide {
            Wide::Int(self.into())
        }
        #[inline(always)]
        fn from_wide(w: Wide) -> Option<bool> {
            Some(bool::from_wide_clamped(w))
        }
        #[inline(always)]
        fn from_wide_clamped(w: Wide) -> bool {
            match w {
                Wide::Int(v) => v != 0,
                Wide::Real(v) => v != 0.0,
                Wide::Complex(re, im) => re != 0.0 || im != 0.0,
            }
        }
        fn text(self) -> String {
            self.to_string()
        }
        #[inline(always)]
        fn from_bytes(bytes: &[u8], _: bool) -> bool {
            bytes.first().is_some_and(|&b| b != 0)
        }
        #[inline(always)]
        fn put_bytes(self, out: &mut Vec<u8>) {
            out.push(self.into());
        }
    }

    macro_rules! int {
        ($($t:ty),*) => {$(
            impl Sealed for $t {
                #[inline(always)]
                fn wide(self) -> Wide {
                    Wide::Int(self.into())
                }
                #[inline(always)]
                fn from_wide(w: Wide) -> Option<$t> {
                    match w {
                        Wide::Int(v) => <$t>::try_from(v).ok(),
                        Wide::Complex(_, im) if im != 0.0 => None,
                        Wide::Real(v) | Wide::Complex(v, _) => {
                            // (the first number past the end is a power of two, which f64 has exactly)
                            let end = (<$t>::MAX / 2 + 1) as f64 * 2.0;
                            let v = v.trunc();
                            (v >= <$t>::MIN as f64 && v < end).then_some(v as $t)
                        }
                    }
                }
                #[inline(always)]
                fn from_wide_clamped(w: Wide) -> $t {
                    match w {
                        Wide::Int(v) => v.clamp(<$t>::MIN.into(), <$t>::MAX.into()) as $t,
                        Wide::Real(v) | Wide::Complex(v, _) => v as $t,
                    }
                }
                fn text(self) -> String {
                    self.to_string()
                }
                #[inline(always)]
                fn from_bytes(bytes: &[u8], swap: bool) -> $t {
                    let b = bytes.first_chunk().copied().unwrap_or_default();
                    if swap { <$t>::from_be_bytes(b) } else { <$t>::from_le_bytes(b) }
                }
                #[inline(always)]
                fn put_bytes(self, out: &mut Vec<u8>) {
                    out.extend_from_slice(&self.to_le_bytes());
                }
            }
        )*};
    }
    int!(i8, i16, i32, i64, u8, u16, u32, u64);

    macro_rules! float {
        ($($t:ty),*) => {$(
            impl Sealed for $t {
                #[inline(always)]
                fn wide(self) -> Wide {
                    Wide::Real(self.into())
                }
                #[inline(always)]
                fn from_wide(w: Wide) -> Option<$t> {
                    match w {
                        Wide::Complex(_, im) if im != 0.0 => None,
                        w => Some(<$t>::from_wide_clamped(w)),
                    }
                }
                #[inline(always)]
                fn from_wide_clamped(w: Wide) -> $t {
                    match w {
                        Wide::Int(v) => v as $t,
                        Wide::Real(v) | Wide::Complex(v, _) => v as $t,
                    }
                }
                fn text(self) -> String {
                    format!("{self:?}")
                }
                #[inline(always)]
                fn from_bytes(bytes: &[u8], swap: bool) -> $t {
                    let b = bytes.first_chunk().copied().unwrap_or_default();
                    if swap { <$t>::from_be_bytes(b) } else { <$t>::from_le_bytes(b) }
                }
                #[inline(always)]
                fn put_bytes(self, out: &mut Vec<u8>) {
                    out.extend_from_slice(&self.to_le_bytes());
                }
            }
            impl Sealed for Complex<$t> {
                #[inline(always)]
                fn wide(self) -> Wide {
                    Wide::Complex(self.re.into(), self.im.into())
                }
                #[inline(always)]
                fn from_wide(w: Wide) -> Option<Self> {
                    Some(Self::from_wide_clamped(w))
                }
                #[inline(always)]
                fn from_wide_clamped(w: Wide) -> Self {
                    match w {
                        Wide::Int(v) => Complex::new(v as $t, 0.0),
                        Wide::Real(v) => Complex::new(v as $t, 0.0),
                        Wide::Complex(re, im) => Complex::new(re as $t, im as $t),
                    }
                }
                fn text(self) -> String {
                    let im = self.im.text();
                    format!("{}{}{im}i", self.re.text(), if im.starts_with('-') { "" } else { "+" })
                }
                #[inline(always)]
                fn from_bytes(bytes: &[u8], swap: bool) -> Self {
                    let (re, im) = bytes.split_at(bytes.len().min(size_of::<$t>()));
                    Complex::new(<$t>::from_bytes(re, swap), <$t>::from_bytes(im, swap))
                }
                #[inline(always)]
                fn put_bytes(self, out: &mut Vec<u8>) {
                    self.re.put_bytes(out);
                    self.im.put_bytes(out);
                }
            }
        )*};
    }
    float!(f32, f64);
}
pub(super) use sealed::{Sealed, Wide};

/// What an [`Array`](super::Array) can hold: `bool`, `i8` to `i64`, `u8` to `u64`, `f32`, `f64` and [`Complex`] of the last two. No other type
/// can be made one.
pub trait Element: Copy + Default + PartialEq + Send + Sync + fmt::Debug + fmt::Display + Sealed + 'static {
    /// The type as a value.
    fn dtype() -> DType;
    /// 1, or `true`.
    fn one() -> Self;
}

/// Why an operation on two whole numbers has no answer.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Trouble(u8);

/// (In one number: with a field for each, the compiler does not do several elements at once, which takes nine times as long.)
impl Trouble {
    #[inline(always)]
    pub(super) fn overflow_if(&mut self, is: bool) {
        self.0 |= u8::from(is);
    }
    #[inline(always)]
    pub(super) fn zero(&mut self) {
        self.0 |= 2;
    }
    #[inline(always)]
    pub(super) fn negative(&mut self) {
        self.0 |= 4;
    }
    /// What went wrong in either.
    pub(super) fn and(self, o: Trouble) -> Trouble {
        Trouble(self.0 | o.0)
    }
    /// An overflow, a division by 0, a negative power.
    pub(super) fn all(self) -> [bool; 3] {
        [self.0 & 1 != 0, self.0 & 2 != 0, self.0 & 4 != 0]
    }
}

/// Elements that can be counted with: all but `bool`.
pub trait Number: Element {
    /// What sums and products are kept in, so that small types do not overflow: `i64`, `u64` or the type itself.
    type Sum: Number;
    #[doc(hidden)]
    fn add_or(self, o: Self, t: &mut Trouble) -> Self;
    #[doc(hidden)]
    fn sub_or(self, o: Self, t: &mut Trouble) -> Self;
    #[doc(hidden)]
    fn mul_or(self, o: Self, t: &mut Trouble) -> Self;
    #[doc(hidden)]
    fn to_sum(self) -> Self::Sum;
    /// The sum of `n` numbers.
    #[doc(hidden)]
    fn sum_of(n: usize, get: impl Fn(usize) -> Self, t: &mut Trouble) -> Self::Sum;
    /// A product of two matrices added to `out`.
    #[doc(hidden)]
    fn product(job: &Job<Self>, out: &mut [Self], t: &mut Trouble) -> Result<(), NumError> {
        product::rows(job, out, t);
        Ok(())
    }
}

/// Numbers in an order: all but `bool` and complex numbers.
pub trait Real: Number + PartialOrd {
    /// The nearest `f64`.
    fn to_f64(self) -> f64;
    /// The order that sorting uses: NaN after everything else, `-0.0` equal to `0.0`.
    fn order(self, o: Self) -> Ordering;
    /// Is it NaN? Never so for whole numbers.
    fn is_nan(self) -> bool;
    #[doc(hidden)]
    fn abs_or(self, t: &mut Trouble) -> Self;
    #[doc(hidden)]
    fn floor_div_or(self, o: Self, t: &mut Trouble) -> Self;
    #[doc(hidden)]
    fn rem_or(self, o: Self, t: &mut Trouble) -> Self;
    #[doc(hidden)]
    fn pow_or(self, o: Self, t: &mut Trouble) -> Self;
}

/// Whole numbers.
pub trait Integer: Real {
    /// The sum, wrapped around at the ends of the type.
    fn wrapping_add(self, o: Self) -> Self;
    /// The difference, wrapped around.
    fn wrapping_sub(self, o: Self) -> Self;
    /// The product, wrapped around.
    fn wrapping_mul(self, o: Self) -> Self;
}

/// Numbers that division stays within: floating-point and complex ones.
pub trait Field: Number + Div<Output = Self> + Neg<Output = Self> {}

/// `f32` and `f64`.
pub trait Float: Real + Field + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> {
    /// The nearest number of this type.
    fn from_f64(x: f64) -> Self;
}

/// Elements that have bits to combine: `bool` and whole numbers.
pub trait Bits: Element {
    #[doc(hidden)]
    fn and(self, o: Self) -> Self;
    #[doc(hidden)]
    fn or(self, o: Self) -> Self;
    #[doc(hidden)]
    fn xor(self, o: Self) -> Self;
    #[doc(hidden)]
    fn not(self) -> Self;
}

impl Element for bool {
    fn dtype() -> DType {
        DType::Bool
    }
    fn one() -> bool {
        true
    }
}

macro_rules! bits {
    ($($t:ty),*) => {$(
        impl Bits for $t {
            #[inline(always)]
            fn and(self, o: $t) -> $t {
                self & o
            }
            #[inline(always)]
            fn or(self, o: $t) -> $t {
                self | o
            }
            #[inline(always)]
            fn xor(self, o: $t) -> $t {
                self ^ o
            }
            #[inline(always)]
            fn not(self) -> $t {
                !self
            }
        }
    )*};
}
bits!(bool, i8, i16, i32, i64, u8, u16, u32, u64);

macro_rules! int {
    ($($t:ident $d:ident $sum:ident $signed:literal),*) => {$(
        impl Element for $t {
            fn dtype() -> DType {
                DType::$d
            }
            fn one() -> $t {
                1
            }
        }
        impl Number for $t {
            type Sum = $sum;
            #[inline(always)]
            fn add_or(self, o: $t, t: &mut Trouble) -> $t {
                let (v, over) = self.overflowing_add(o);
                t.overflow_if(over);
                v
            }
            #[inline(always)]
            fn sub_or(self, o: $t, t: &mut Trouble) -> $t {
                let (v, over) = self.overflowing_sub(o);
                t.overflow_if(over);
                v
            }
            #[inline(always)]
            fn mul_or(self, o: $t, t: &mut Trouble) -> $t {
                let (v, over) = self.overflowing_mul(o);
                t.overflow_if(over);
                v
            }
            #[inline(always)]
            fn to_sum(self) -> $sum {
                self.into()
            }
            #[inline(always)]
            fn sum_of(n: usize, get: impl Fn(usize) -> $t, t: &mut Trouble) -> $sum {
                if size_of::<$t>() < 8 && n <= 1 << 31 {
                    return (0..n).fold(0, |s, i| s + $sum::from(get(i)));
                }
                // (an i128 holds more than 2^63 of the largest numbers)
                let s = (0..n).fold(0i128, |s, i| s + i128::from(get(i)));
                $sum::try_from(s).unwrap_or_else(|_| {
                    t.overflow_if(true);
                    0
                })
            }
        }
        impl Real for $t {
            #[inline(always)]
            fn to_f64(self) -> f64 {
                self as f64
            }
            #[inline(always)]
            fn order(self, o: $t) -> Ordering {
                self.cmp(&o)
            }
            #[inline(always)]
            fn is_nan(self) -> bool {
                false
            }
            #[inline(always)]
            #[allow(unused_comparisons)] // unsigned numbers are never negative
            fn abs_or(self, t: &mut Trouble) -> $t {
                if self < 0 { (0 as $t).sub_or(self, t) } else { self }
            }
            #[inline(always)]
            #[allow(unused_comparisons)]
            fn floor_div_or(self, o: $t, t: &mut Trouble) -> $t {
                if o == 0 {
                    t.zero();
                    return 0;
                }
                let (q, over) = self.overflowing_div(o);
                t.overflow_if(over);
                if $signed && self.wrapping_rem(o) != 0 && (self < 0) != (o < 0) { q - 1 } else { q }
            }
            #[inline(always)]
            #[allow(unused_comparisons)]
            fn rem_or(self, o: $t, t: &mut Trouble) -> $t {
                if o == 0 {
                    t.zero();
                    return 0;
                }
                let r = self.wrapping_rem(o);
                if $signed && r != 0 && (r < 0) != (o < 0) { r + o } else { r }
            }
            #[allow(unused_comparisons)]
            fn pow_or(self, o: $t, t: &mut Trouble) -> $t {
                if o < 0 {
                    t.negative();
                    return 0;
                }
                let (mut base, mut n, mut out, mut over) = (self, o, 1 as $t, false);
                loop {
                    if n & 1 == 1 {
                        // (a square that overflowed matters only once it is used)
                        t.overflow_if(over);
                        out = out.mul_or(base, t);
                    }
                    n >>= 1;
                    if n == 0 {
                        return out;
                    }
                    let (sq, o) = base.overflowing_mul(base);
                    base = sq;
                    over |= o;
                }
            }
        }
        impl Integer for $t {
            #[inline(always)]
            fn wrapping_add(self, o: $t) -> $t {
                self.wrapping_add(o)
            }
            #[inline(always)]
            fn wrapping_sub(self, o: $t) -> $t {
                self.wrapping_sub(o)
            }
            #[inline(always)]
            fn wrapping_mul(self, o: $t) -> $t {
                self.wrapping_mul(o)
            }
        }
    )*};
}
int!(
    i8 I8 i64 true, i16 I16 i64 true, i32 I32 i64 true, i64 I64 i64 true,
    u8 U8 u64 false, u16 U16 u64 false, u32 U32 u64 false, u64 U64 u64 false
);

/// The sum of `n` numbers, in pairs of halves down to blocks of 128, so that rounding errors stay small however many there are. The order
/// is always the same, so the sum is too.
#[inline(always)]
pub(super) fn pairwise(n: usize, get: &impl Fn(usize) -> f64) -> f64 {
    fn block(from: usize, n: usize, get: &impl Fn(usize) -> f64) -> f64 {
        let mut s = [0.0; 8];
        let whole = n / 8 * 8;
        let mut i = 0;
        while i < whole {
            for (k, s) in s.iter_mut().enumerate() {
                *s += get(from + i + k);
            }
            i += 8;
        }
        let rest = (whole..n).fold(0.0, |s, i| s + get(from + i));
        ((s[0] + s[1]) + (s[2] + s[3])) + ((s[4] + s[5]) + (s[6] + s[7])) + rest
    }
    fn halves(from: usize, n: usize, get: &impl Fn(usize) -> f64) -> f64 {
        if n <= 128 {
            return block(from, n, get);
        }
        let half = (n / 2).div_ceil(8) * 8;
        halves(from, half, get) + halves(from + half, n - half, get)
    }
    halves(0, n, get)
}

macro_rules! float {
    ($($t:ident $d:ident $c:ident $n:literal),*) => {$(
        impl Element for $t {
            fn dtype() -> DType {
                DType::$d
            }
            fn one() -> $t {
                1.0
            }
        }
        impl Number for $t {
            type Sum = $t;
            #[inline(always)]
            fn add_or(self, o: $t, _: &mut Trouble) -> $t {
                self + o
            }
            #[inline(always)]
            fn sub_or(self, o: $t, _: &mut Trouble) -> $t {
                self - o
            }
            #[inline(always)]
            fn mul_or(self, o: $t, _: &mut Trouble) -> $t {
                self * o
            }
            #[inline(always)]
            fn to_sum(self) -> $t {
                self
            }
            #[inline(always)]
            fn sum_of(n: usize, get: impl Fn(usize) -> $t, _: &mut Trouble) -> $t {
                pairwise(n, &|i| get(i).into()) as $t
            }
            fn product(job: &Job<$t>, out: &mut [$t], _: &mut Trouble) -> Result<(), NumError> {
                product::tiles::<$t, $n>(job, out)
            }
        }
        impl Real for $t {
            #[inline(always)]
            fn to_f64(self) -> f64 {
                self.into()
            }
            #[inline(always)]
            fn order(self, o: $t) -> Ordering {
                self.partial_cmp(&o).unwrap_or_else(|| self.is_nan().cmp(&o.is_nan()))
            }
            #[inline(always)]
            fn is_nan(self) -> bool {
                self != self
            }
            #[inline(always)]
            fn abs_or(self, _: &mut Trouble) -> $t {
                self.abs()
            }
            #[inline(always)]
            fn floor_div_or(self, o: $t, _: &mut Trouble) -> $t {
                if o == 0.0 {
                    return self / o;
                }
                // as Python has it: exact but for the rounding of a whole number
                let r = self % o;
                let q = (self - r) / o - if r != 0.0 && (r < 0.0) != (o < 0.0) { 1.0 } else { 0.0 };
                if q == 0.0 { (0.0 as $t).copysign(self / o) } else { q.round() }
            }
            #[inline(always)]
            fn rem_or(self, o: $t, _: &mut Trouble) -> $t {
                let r = self % o;
                if r == 0.0 {
                    (0.0 as $t).copysign(o)
                } else if (r < 0.0) != (o < 0.0) {
                    r + o
                } else {
                    r
                }
            }
            #[inline(always)]
            fn pow_or(self, o: $t, _: &mut Trouble) -> $t {
                math::pow(self.into(), o.into()) as $t
            }
        }
        impl Field for $t {}
        impl Float for $t {
            #[inline(always)]
            fn from_f64(x: f64) -> $t {
                x as $t
            }
        }
        impl Element for Complex<$t> {
            fn dtype() -> DType {
                DType::$c
            }
            fn one() -> Self {
                Complex::new(1.0, 0.0)
            }
        }
        impl Number for Complex<$t> {
            type Sum = Self;
            #[inline(always)]
            fn add_or(self, o: Self, _: &mut Trouble) -> Self {
                self + o
            }
            #[inline(always)]
            fn sub_or(self, o: Self, _: &mut Trouble) -> Self {
                self - o
            }
            #[inline(always)]
            fn mul_or(self, o: Self, _: &mut Trouble) -> Self {
                self * o
            }
            #[inline(always)]
            fn to_sum(self) -> Self {
                self
            }
            #[inline(always)]
            fn sum_of(n: usize, get: impl Fn(usize) -> Self, _: &mut Trouble) -> Self {
                Complex::new(pairwise(n, &|i| get(i).re.into()) as $t, pairwise(n, &|i| get(i).im.into()) as $t)
            }
            fn product(job: &Job<Self>, out: &mut [Self], _: &mut Trouble) -> Result<(), NumError> {
                product::complex::<$t, $n>(job, out)
            }
        }
        impl Field for Complex<$t> {}
    )*};
}
float!(f32 F32 C64 16, f64 F64 C128 8);
