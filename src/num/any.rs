//! [`AnyArray`]: an array whose type is known only when the program runs, as those from files, C and Python are.

use super::element::{Bits, Complex, DType, Element, Float, Integer, Number, Real, Sealed, Wide};
use super::{Array, NumError, Slice};
use crate::ErrorKind;
use std::any::Any;

/// An array of any of the 13 types, for when a program learns the type only as it runs, as when it reads a file
/// ([`npy`](super::npy)).
///
/// ```
/// use brightkiln::num::{AnyArray, Array, DType};
///
/// let any = AnyArray::from(Array::from(vec![1i32, 2, 3]));
/// assert_eq!((any.dtype(), any.shape()), (DType::I32, &[3][..]));
/// assert!(any.get::<f64>().is_none()); // it is not one of these
/// let floats: Array<f64> = any.cast()?; // but can be made one
/// assert_eq!(floats.to_vec(), [1.0, 2.0, 3.0]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum AnyArray {
    /// Booleans.
    Bool(Array<bool>),
    /// `i8`.
    I8(Array<i8>),
    /// `i16`.
    I16(Array<i16>),
    /// `i32`.
    I32(Array<i32>),
    /// `i64`.
    I64(Array<i64>),
    /// `u8`.
    U8(Array<u8>),
    /// `u16`.
    U16(Array<u16>),
    /// `u32`.
    U32(Array<u32>),
    /// `u64`.
    U64(Array<u64>),
    /// `f32`.
    F32(Array<f32>),
    /// `f64`.
    F64(Array<f64>),
    /// Complex numbers of two `f32`.
    C64(Array<Complex<f32>>),
    /// Complex numbers of two `f64`.
    C128(Array<Complex<f64>>),
}

/// Runs `$e` with the array inside, whatever its type; or only for the types named, and `$other` for the rest.
macro_rules! each {
    ($a:expr, $x:ident => $e:expr) => {
        each!($a, [Bool I8 I16 I32 I64 U8 U16 U32 U64 F32 F64 C64 C128], $x => $e)
    };
    ($a:expr, [$($k:ident)*], $x:ident => $e:expr $(, $other:expr)?) => {
        match $a {
            $(AnyArray::$k($x) => $e,)*
            $(#[allow(unreachable_patterns)] _ => $other,)?
        }
    };
}
macro_rules! ints {
    ($a:expr, $x:ident => $e:expr, $other:expr) => { each!($a, [I8 I16 I32 I64 U8 U16 U32 U64], $x => $e, $other) };
}
macro_rules! reals {
    ($a:expr, $x:ident => $e:expr, $other:expr) => {
        each!($a, [I8 I16 I32 I64 U8 U16 U32 U64 F32 F64], $x => $e, $other)
    };
}
macro_rules! numbers {
    ($a:expr, $x:ident => $e:expr, $other:expr) => {
        each!($a, [I8 I16 I32 I64 U8 U16 U32 U64 F32 F64 C64 C128], $x => $e, $other)
    };
}
/// Runs `$e` with the type that a [`DType`] stands for.
macro_rules! with_type {
    ($d:expr, $t:ident => $e:expr) => {
        with_type!(@ $d, $t => $e, Bool bool, I8 i8, I16 i16, I32 i32, I64 i64, U8 u8, U16 u16, U32 u32, U64 u64, F32 f32,
            F64 f64, C64 Complex<f32>, C128 Complex<f64>)
    };
    (@ $d:expr, $t:ident => $e:expr, $($k:ident $ty:ty),*) => {
        match $d { $(DType::$k => { type $t = $ty; $e })* }
    };
}

macro_rules! from {
    ($($k:ident $t:ty),*) => {$(
        impl From<Array<$t>> for AnyArray {
            fn from(a: Array<$t>) -> AnyArray {
                AnyArray::$k(a)
            }
        }
        impl From<&Array<$t>> for AnyArray {
            fn from(a: &Array<$t>) -> AnyArray {
                AnyArray::$k(a.clone())
            }
        }
    )*};
}
from!(Bool bool, I8 i8, I16 i16, I32 i32, I64 i64, U8 u8, U16 u16, U32 u32, U64 u64, F32 f32, F64 f64,
    C64 Complex<f32>, C128 Complex<f64>);

impl From<&AnyArray> for AnyArray {
    fn from(a: &AnyArray) -> AnyArray {
        a.clone()
    }
}

impl AnyArray {
    /// The type of the elements.
    pub fn dtype(&self) -> DType {
        each!(self, a => a.dtype())
    }

    /// The length of each axis.
    pub fn shape(&self) -> &[usize] {
        each!(self, a => a.shape())
    }

    /// The number of axes.
    pub fn ndim(&self) -> usize {
        self.shape().len()
    }

    /// The number of elements.
    pub fn len(&self) -> usize {
        each!(self, a => a.len())
    }

    /// Are there no elements?
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The array itself, if its elements are of this type.
    pub fn get<T: Element>(&self) -> Option<&Array<T>> {
        each!(self, a => (a as &dyn Any).downcast_ref())
    }

    /// The same numbers in a type, by the rules of [`Array::cast`]. Nothing is copied if they are in it already.
    pub fn cast<T: Element>(&self) -> Result<Array<T>, NumError> {
        match self.get() {
            Some(a) => Ok(a.clone()),
            None => each!(self, a => a.cast()),
        }
    }

    /// The same numbers in a type named by a value.
    pub fn cast_to(&self, to: DType) -> Result<AnyArray, NumError> {
        with_type!(to, T => Ok(self.cast::<T>()?.into()))
    }
}

/// The shapes that depend on nothing else.
macro_rules! same {
    ($($name:ident($($arg:ident: $t:ty),*);)*) => {
        impl AnyArray {
            $(pub(crate) fn $name(&self, $($arg: $t),*) -> Result<AnyArray, NumError> {
                each!(self, a => Ok(a.$name($($arg),*)?.into()))
            })*
        }
    };
}
same! {
    reshape(shape: &[isize]);
    permute(axes: &[isize]);
    swap_axes(a_: isize, b: isize);
    flip(axis: isize);
    insert_axis(axis: isize);
    remove_axis(axis: isize);
    broadcast_to(shape: &[usize]);
    roll(by: isize, axis: isize);
    slice(at: &[Slice]);
    compact();
    take(places: &[i64], axis: isize);
    select(mask: &Array<bool>);
}

/// An operation on two arrays.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Binary {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Rem,
    Pow,
    Minimum,
    Maximum,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    And,
    Or,
    Xor,
    WrappingAdd,
    WrappingSub,
    WrappingMul,
    /// A function of two floating-point numbers.
    Function(&'static str, fn(f64, f64) -> f64),
}

/// What is made of one array, element by element.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Unary {
    Neg,
    Abs,
    Not,
    IsNan,
    IsFinite,
    Re,
    Im,
    Angle,
    Conj,
    /// A function of a floating-point number.
    Function(&'static str, fn(f64) -> f64),
    /// The same for one that leaves whole numbers as they are.
    Rounding(&'static str, fn(f64) -> f64),
}

/// One number for many.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Reduction {
    Sum,
    Product,
    Mean,
    Var(usize),
    Std(usize),
    Min,
    Max,
    ArgMin,
    ArgMax,
    Any,
    All,
    Count,
}

/// The type that two types go into without losing numbers, by NumPy's table: `f64` for `i64` with `u64` and for whole numbers of
/// over 16 bits with `f32`.
pub(crate) fn common(a: DType, b: DType) -> DType {
    use DType::*;
    // (kind: 0 bool, 1 unsigned, 2 signed, 3 floating, 4 complex; and the bits of one number)
    let of = |d: DType| match d {
        Bool => (0, 0),
        U8 | U16 | U32 | U64 => (1, d.size() * 8),
        I8 | I16 | I32 | I64 => (2, d.size() * 8),
        F32 | F64 => (3, d.size() * 8),
        C64 | C128 => (4, d.size() * 4),
    };
    let ((ka, na), (kb, nb)) = if of(a) <= of(b) { (of(a), of(b)) } else { (of(b), of(a)) };
    let bits = match (ka, kb) {
        (0, _) => nb,
        (1, 2) if na >= nb => na * 2,
        (1 | 2, 3 | 4) if na > 16 => 64,
        _ => na.max(nb),
    };
    match (kb, bits) {
        (0, _) => Bool,
        (1, 8) => U8,
        (1, 16) => U16,
        (1, 32) => U32,
        (1, _) => U64,
        (2, 8) => I8,
        (2, 16) => I16,
        (2, 32) => I32,
        (2, 64) => I64,
        (4, 32) => C64,
        (4, _) => C128,
        (3, 32) => F32,
        _ => F64,
    }
}

fn no(what: &str, d: DType) -> NumError {
    let why = match d {
        DType::Bool => "booleans are not numbers (cast them first)",
        DType::C64 | DType::C128 => "complex numbers do not have it",
        _ => "only whole numbers and booleans have it",
    };
    NumError::invalid(format!("{what} of {d}: {why}"))
}

/// The type for the results of functions: whole numbers and booleans become `f64`.
fn floating(d: DType) -> DType {
    match d {
        DType::F32 | DType::F64 | DType::C64 | DType::C128 => d,
        _ => DType::F64,
    }
}

fn compare<T: Element, U: Element>(
    a: &Array<T>,
    b: &Array<U>,
    op: Binary,
    order: impl Fn(T, U) -> Option<std::cmp::Ordering>,
) -> Result<AnyArray, NumError> {
    use std::cmp::Ordering::*;
    let f = |want: fn(Option<std::cmp::Ordering>) -> bool| a.zip_map(b, |x, y| want(order(x, y)));
    Ok(AnyArray::Bool(match op {
        Binary::Equal => f(|o| o == Some(Equal)),
        Binary::NotEqual => f(|o| o != Some(Equal)),
        Binary::Less => f(|o| o == Some(Less)),
        Binary::LessEqual => f(|o| matches!(o, Some(Less | Equal))),
        Binary::Greater => f(|o| o == Some(Greater)),
        _ => f(|o| matches!(o, Some(Greater | Equal))),
    }?))
}

fn whole_number<T: Element>(v: T) -> i128 {
    match v.wide() {
        Wide::Int(v) => v,
        _ => 0,
    }
}

impl AnyArray {
    pub(crate) fn binary(&self, op: Binary, o: &AnyArray) -> Result<AnyArray, NumError> {
        use Binary::*;
        let name = match op {
            Function(name, _) => name.to_string(),
            op => format!("{op:?}").to_lowercase(),
        };
        let mut to = common(self.dtype(), o.dtype());
        match op {
            Equal | NotEqual | Less | LessEqual | Greater | GreaterEqual => {
                match (self, o) {
                    // (these two go into no one type that has all their numbers)
                    (AnyArray::I64(a), AnyArray::U64(b)) => {
                        return compare(a, b, op, |x, y| whole_number(x).partial_cmp(&whole_number(y)));
                    }
                    (AnyArray::U64(a), AnyArray::I64(b)) => {
                        return compare(a, b, op, |x, y| whole_number(x).partial_cmp(&whole_number(y)));
                    }
                    _ => {}
                }
                if to == DType::Bool {
                    to = DType::U8;
                }
            }
            Div => to = floating(to),
            Function(..) => to = floating(to),
            _ => {}
        }
        let (a, b) = (self.cast_to(to)?, o.cast_to(to)?);
        fn other<T: Element>(o: &AnyArray, _: &Array<T>) -> Result<Array<T>, NumError> {
            o.cast()
        }
        let refuse = Err(no(&name, to));
        match op {
            Add => numbers!(&a, x => Ok(x.add(other(&b, x)?)?.into()), refuse),
            Sub => numbers!(&a, x => Ok(x.sub(other(&b, x)?)?.into()), refuse),
            Mul => numbers!(&a, x => Ok(x.mul(other(&b, x)?)?.into()), refuse),
            Div => each!(&a, [F32 F64 C64 C128], x => Ok(x.div(other(&b, x)?)?.into()), refuse),
            FloorDiv => reals!(&a, x => Ok(x.floor_div(other(&b, x)?)?.into()), refuse),
            Rem => reals!(&a, x => Ok(x.rem(other(&b, x)?)?.into()), refuse),
            Pow => reals!(&a, x => Ok(x.pow(other(&b, x)?)?.into()), refuse),
            Minimum => reals!(&a, x => Ok(x.minimum(other(&b, x)?)?.into()), refuse),
            Maximum => reals!(&a, x => Ok(x.maximum(other(&b, x)?)?.into()), refuse),
            Equal if matches!(to, DType::C64 | DType::C128) => {
                each!(&a, [C64 C128], x => Ok(x.equal(other(&b, x)?)?.into()), refuse)
            }
            NotEqual if matches!(to, DType::C64 | DType::C128) => {
                each!(&a, [C64 C128], x => Ok(x.not_equal(other(&b, x)?)?.into()), refuse)
            }
            Equal | NotEqual | Less | LessEqual | Greater | GreaterEqual => {
                reals!(&a, x => compare(x, &other(&b, x)?, op, |x, y| x.partial_cmp(&y)), refuse)
            }
            And | Or | Xor => {
                fn bits<T: Bits>(a: &Array<T>, b: Array<T>, op: Binary) -> Result<Array<T>, NumError> {
                    match op {
                        And => a.and(b),
                        Or => a.or(b),
                        _ => a.xor(b),
                    }
                }
                each!(&a, [Bool I8 I16 I32 I64 U8 U16 U32 U64], x => Ok(bits(x, other(&b, x)?, op)?.into()), refuse)
            }
            WrappingAdd | WrappingSub | WrappingMul => {
                fn wrapping<T: Integer>(a: &Array<T>, b: Array<T>, op: Binary) -> Result<Array<T>, NumError> {
                    match op {
                        WrappingAdd => a.wrapping_add(b),
                        WrappingSub => a.wrapping_sub(b),
                        _ => a.wrapping_mul(b),
                    }
                }
                ints!(&a, x => Ok(wrapping(x, other(&b, x)?, op)?.into()), refuse)
            }
            Function(_, f) => {
                fn apply<T: Float>(a: &Array<T>, b: Array<T>, f: fn(f64, f64) -> f64) -> Result<Array<T>, NumError> {
                    a.zip_map(b, |x, y: T| T::from_f64(f(x.to_f64(), y.to_f64())))
                }
                each!(&a, [F32 F64], x => Ok(apply(x, other(&b, x)?, f)?.into()), refuse)
            }
        }
    }

    pub(crate) fn unary(&self, op: Unary) -> Result<AnyArray, NumError> {
        fn apply<T: Float>(a: &Array<T>, f: fn(f64) -> f64) -> Result<Array<T>, NumError> {
            a.map(|v| T::from_f64(f(v.to_f64())))
        }
        let d = self.dtype();
        let complex = matches!(d, DType::C64 | DType::C128);
        match op {
            Unary::Neg => numbers!(self, a => Ok(a.neg()?.into()), Err(no("neg", d))),
            Unary::Abs if complex => each!(self, [C64 C128], a => Ok(a.magnitude()?.into()), Err(no("abs", d))),
            Unary::Abs => reals!(self, a => Ok(a.abs()?.into()), Err(no("abs", d))),
            Unary::Not => {
                each!(self, [Bool I8 I16 I32 I64 U8 U16 U32 U64], a => Ok(a.not()?.into()), Err(no("not", d)))
            }
            Unary::IsNan => each!(self, [C64 C128], a => Ok(a.map(|v| v.re.is_nan() || v.im.is_nan())?.into()),
                reals!(self, a => Ok(a.map(|v| v.is_nan())?.into()), Ok(self.unary_bool(false)?))),
            Unary::IsFinite => {
                each!(self, [C64 C128], a => Ok(a.map(|v| v.re.is_finite() && v.im.is_finite())?.into()),
                each!(self, [F32 F64], a => Ok(a.is_finite()?.into()), Ok(self.unary_bool(true)?)))
            }
            Unary::Re => each!(self, [C64 C128], a => Ok(a.re()?.into()), Ok(self.clone())),
            Unary::Im => each!(self, [C64 C128], a => Ok(a.im()?.into()), each!(self, a => Ok(like(a)?.into()))),
            Unary::Angle => match self.cast_to(if complex { d } else { DType::C128 })? {
                AnyArray::C64(a) => Ok(a.angle()?.into()),
                a => Ok(a.cast::<Complex<f64>>()?.angle()?.into()),
            },
            Unary::Conj => each!(self, [C64 C128], a => Ok(a.conj()?.into()), Ok(self.clone())),
            Unary::Rounding(name, _) if complex => Err(no(name, d)),
            Unary::Rounding(_, f) => each!(self, [F32 F64], a => Ok(apply(a, f)?.into()), Ok(self.clone())),
            Unary::Function(name, f) if complex => {
                fn of<T: Float>(a: &Array<Complex<T>>, name: &str, d: DType) -> Result<Array<Complex<T>>, NumError>
                where
                    Complex<T>: Element,
                {
                    match name {
                        "exp" => a.map(Complex::exp),
                        "ln" => a.map(Complex::ln),
                        "sqrt" => a.map(Complex::sqrt),
                        _ => Err(no(name, d)),
                    }
                }
                let _ = f;
                each!(self, [C64 C128], a => Ok(of(a, name, d)?.into()), Err(no(name, d)))
            }
            Unary::Function(name, f) => {
                each!(&self.cast_to(floating(d))?, [F32 F64], a => Ok(apply(a, f)?.into()), Err(no(name, d)))
            }
        }
    }

    fn unary_bool(&self, value: bool) -> Result<AnyArray, NumError> {
        Ok(Array::full(self.shape(), value)?.into())
    }

    /// `op` of the whole array (then the result has no dimensions) or of each line along an axis.
    pub(crate) fn reduce(&self, op: Reduction, axis: Option<isize>) -> Result<AnyArray, NumError> {
        use Reduction::*;
        let d = self.dtype();
        // (booleans are counted, as NumPy does)
        if d == DType::Bool && !matches!(op, Any | All | Count) {
            let a = self.cast_to(if matches!(op, Sum | Product) { DType::I64 } else { DType::U8 })?;
            let out = a.reduce(op, axis)?;
            return if matches!(op, Min | Max) { out.cast_to(DType::Bool) } else { Ok(out) };
        }
        fn count(a: &Array<bool>, op: Reduction, axis: Option<isize>) -> Result<AnyArray, NumError> {
            let Some(axis) = axis else {
                return Ok(match op {
                    Any => Array::scalar(a.any()).into(),
                    All => Array::scalar(a.all()).into(),
                    _ => Array::scalar(a.count_true() as i64).into(),
                });
            };
            let n = a.count_true_axis(axis)?;
            // (that the axis is there is known now)
            let len = a.shape()[axis.rem_euclid(a.ndim() as isize) as usize] as i64;
            Ok(match op {
                Any => n.greater(0)?.into(),
                All => n.equal(len)?.into(),
                _ => n.into(),
            })
        }
        fn number<T: Number>(a: &Array<T>, op: Reduction, axis: Option<isize>) -> Result<Array<T::Sum>, NumError> {
            match (op, axis) {
                (Sum, None) => Ok(Array::scalar(a.sum()?)),
                (Sum, Some(k)) => a.sum_axis(k),
                (_, None) => Ok(Array::scalar(a.product()?)),
                (_, Some(k)) => a.product_axis(k),
            }
        }
        fn real<T: Real>(a: &Array<T>, op: Reduction, axis: Option<isize>) -> Result<Array<f64>, NumError> {
            match (op, axis) {
                (Mean, None) => Ok(Array::scalar(a.mean()?)),
                (Mean, Some(k)) => a.mean_axis(k),
                (Var(n), None) => Ok(Array::scalar(a.var(n)?)),
                (Var(n), Some(k)) => a.var_axis(k, n),
                (Std(n), Some(k)) => a.std_axis(k, n),
                (Std(n), None) => Ok(Array::scalar(a.std(n)?)),
                _ => Err(NumError::invalid("not a mean")),
            }
        }
        fn best<T: Real>(a: &Array<T>, op: Reduction, axis: Option<isize>) -> Result<Array<T>, NumError> {
            match (op, axis) {
                (Min, None) => Ok(Array::scalar(a.min()?)),
                (Min, Some(k)) => a.min_axis(k),
                (_, None) => Ok(Array::scalar(a.max()?)),
                (_, Some(k)) => a.max_axis(k),
            }
        }
        fn place<T: Real>(a: &Array<T>, op: Reduction, axis: Option<isize>) -> Result<Array<i64>, NumError> {
            match (op, axis) {
                (ArgMin, None) => Ok(Array::scalar(a.argmin()? as i64)),
                (ArgMin, Some(k)) => a.argmin_axis(k),
                (_, None) => Ok(Array::scalar(a.argmax()? as i64)),
                (_, Some(k)) => a.argmax_axis(k),
            }
        }
        let name = format!("{op:?}").to_lowercase();
        let name = name.split('(').next().unwrap_or_default();
        match op {
            Any | All | Count => count(&self.cast()?, op, axis),
            Sum | Product => numbers!(self, a => Ok(number(a, op, axis)?.into()), Err(no(name, d))),
            // (complex numbers have a mean, though no variance here)
            Mean if matches!(d, DType::C64 | DType::C128) => {
                let n = match axis {
                    None => self.len(),
                    Some(k) => self.shape()[super::array::axis_of(k, self.ndim())?],
                };
                if n == 0 {
                    return Err(NumError::invalid("the mean of no elements"));
                }
                let n = AnyArray::from(Array::scalar(Complex::new(n as f64, 0.0))).cast_to(d)?;
                self.reduce(Sum, axis)?.binary(Binary::Div, &n)
            }
            Mean | Var(_) | Std(_) => reals!(self, a => Ok(real(a, op, axis)?.into()), Err(no(name, d))),
            Min | Max => reals!(self, a => Ok(best(a, op, axis)?.into()), Err(no(name, d))),
            ArgMin | ArgMax => reals!(self, a => Ok(place(a, op, axis)?.into()), Err(no(name, d))),
        }
    }

    pub(crate) fn sort(&self, axis: isize) -> Result<AnyArray, NumError> {
        if self.dtype() == DType::Bool {
            return self.cast_to(DType::U8)?.sort(axis)?.cast_to(DType::Bool);
        }
        reals!(self, a => Ok(a.sort(axis)?.into()), Err(no("sort", self.dtype())))
    }

    pub(crate) fn argsort(&self, axis: isize) -> Result<AnyArray, NumError> {
        if self.dtype() == DType::Bool {
            return self.cast_to(DType::U8)?.argsort(axis);
        }
        reals!(self, a => Ok(a.argsort(axis)?.into()), Err(no("argsort", self.dtype())))
    }

    /// The sums, or the products, so far.
    pub(crate) fn running(&self, product: bool, axis: isize) -> Result<AnyArray, NumError> {
        if self.dtype() == DType::Bool {
            return self.cast_to(DType::I64)?.running(product, axis);
        }
        let of = "a running sum";
        numbers!(self, a => Ok(if product { a.running_product(axis)?.into() } else { a.running_sum(axis)?.into() }),
            Err(no(of, self.dtype())))
    }

    pub(crate) fn unique(&self) -> Result<(AnyArray, AnyArray), NumError> {
        if self.dtype() == DType::Bool {
            let (v, n) = self.cast_to(DType::U8)?.unique()?;
            return Ok((v.cast_to(DType::Bool)?, n));
        }
        reals!(self, a => { let (v, n) = a.unique()?; Ok((v.into(), n.into())) }, Err(no("unique", self.dtype())))
    }

    pub(crate) fn search_sorted(&self, values: &AnyArray, after: bool) -> Result<AnyArray, NumError> {
        let to = common(self.dtype(), values.dtype());
        let to = if to == DType::Bool { DType::U8 } else { to };
        fn find<T: Real>(a: &Array<T>, v: &AnyArray, after: bool) -> Result<Array<i64>, NumError> {
            a.search_sorted(&v.cast()?, after)
        }
        reals!(&self.cast_to(to)?, a => Ok(find(a, values, after)?.into()), Err(no("search_sorted", to)))
    }

    pub(crate) fn close(&self, o: &AnyArray, relative: f64, absolute: f64) -> Result<AnyArray, NumError> {
        let to = common(self.dtype(), o.dtype());
        if matches!(to, DType::C64 | DType::C128) {
            let (a, b) = (self.cast::<Complex<f64>>()?, o.cast::<Complex<f64>>()?);
            let near = |x: Complex<f64>, y: Complex<f64>| {
                x == y || (y.abs().is_finite() && (x - y).abs() <= absolute + relative * y.abs())
            };
            return Ok(a.zip_map(b, near)?.into());
        }
        Ok(self.cast::<f64>()?.close(o.cast::<f64>()?, relative, absolute)?.into())
    }

    pub(crate) fn diagonal(&self, k: isize) -> Result<AnyArray, NumError> {
        if self.dtype() == DType::Bool {
            return self.cast_to(DType::U8)?.diagonal(k)?.cast_to(DType::Bool);
        }
        numbers!(self, a => Ok(a.diagonal(k)?.into()), Err(no("diagonal", self.dtype())))
    }

    pub(crate) fn transpose(&self) -> AnyArray {
        each!(self, a => a.transpose().into())
    }

    pub(crate) fn squeeze(&self) -> AnyArray {
        each!(self, a => a.squeeze().into())
    }

    pub(crate) fn cast_clamped(&self, to: DType) -> Result<AnyArray, NumError> {
        with_type!(to, T => each!(self, a => Ok(a.cast_clamped::<T>()?.into())))
    }

    /// Arrays one after the other, in the type that all go into.
    pub(crate) fn concat(arrays: &[AnyArray], axis: isize) -> Result<AnyArray, NumError> {
        let first = arrays.first().ok_or_else(|| NumError::invalid("there are no arrays to put together"))?;
        let to = arrays.iter().fold(first.dtype(), |d, a| common(d, a.dtype()));
        with_type!(to, T => {
            let all = arrays.iter().map(|a| a.cast::<T>()).collect::<Result<Vec<_>, _>>()?;
            Ok(Array::concat(&all.iter().collect::<Vec<_>>(), axis)?.into())
        })
    }

    pub(crate) fn choose(mask: &AnyArray, yes: &AnyArray, no: &AnyArray) -> Result<AnyArray, NumError> {
        let mask = mask.mask()?;
        with_type!(common(yes.dtype(), no.dtype()), T => Ok(mask.choose(yes.cast::<T>()?, no.cast::<T>()?)?.into()))
    }

    /// The array as a mask: it must be of booleans.
    pub(crate) fn mask(&self) -> Result<&Array<bool>, NumError> {
        self.get().ok_or_else(|| NumError::invalid(format!("a mask holds booleans, not {}", self.dtype())))
    }

    /// Changes a part of the array; the values must fit its type.
    pub(crate) fn assign(&mut self, at: &[Slice], values: &AnyArray) -> Result<(), NumError> {
        each!(self, a => { let v = fitting(values, a)?; a.assign(at, v) })
    }

    pub(crate) fn assign_where(&mut self, mask: &AnyArray, value: &AnyArray) -> Result<(), NumError> {
        let mask = mask.mask()?;
        each!(self, a => {
            let v = fitting(value, a)?;
            match v.item() {
                Some(v) => a.assign_where(mask, v),
                None => Err(NumError::invalid(format!("one value goes where a mask is true, not {}", v.len()))),
            }
        })
    }

    /// An array from the bytes of its elements in order; `swap`: the highest first.
    pub(crate) fn from_bytes(dtype: DType, shape: &[usize], bytes: &[u8], swap: bool) -> Result<AnyArray, NumError> {
        with_type!(dtype, T => {
            let n = super::array::count(shape, dtype.size())?;
            let Some(bytes) = bytes.get(..n * dtype.size()) else {
                let (want, have) = (n * dtype.size(), bytes.len());
                return Err(NumError::new(ErrorKind::Decode, format!("{have} bytes, where the shape {shape:?} takes {want}")));
            };
            let mut data: Vec<T> = super::array::room(n)?;
            data.extend(bytes.chunks_exact(size_of::<T>()).map(|b| T::from_bytes(b, swap)));
            Ok(Array::new(shape, data)?.into())
        })
    }

    /// The numbers from `start` up to `stop`, `step` apart, in `start`'s type; each of the three is one number.
    pub(crate) fn arange(start: &AnyArray, stop: &AnyArray, step: &AnyArray) -> Result<AnyArray, NumError> {
        fn one<T: Number>(like: &Array<T>, stop: &AnyArray, step: &AnyArray) -> Result<Array<T>, NumError> {
            let need = || NumError::invalid("a range takes one number each");
            let of = |a: &Array<T>| a.item().ok_or_else(need);
            Array::arange(of(like)?, of(&stop.cast()?)?, of(&step.cast()?)?)
        }
        numbers!(start, a => Ok(one(a, stop, step)?.into()), Err(no("a range", start.dtype())))
    }

    pub(crate) fn linspace(dtype: DType, start: f64, stop: f64, n: usize) -> Result<AnyArray, NumError> {
        match dtype {
            DType::F32 => Ok(Array::linspace(start as f32, stop as f32, n)?.into()),
            DType::F64 => Ok(Array::linspace(start, stop, n)?.into()),
            d => Err(NumError::invalid(format!("linspace gives float32 or float64, not {d}"))),
        }
    }

    pub(crate) fn eye(dtype: DType, n: usize) -> Result<AnyArray, NumError> {
        with_type!(dtype, T => Ok(Array::<T>::eye(n)?.into()))
    }

    pub(crate) fn places(&self) -> Result<AnyArray, NumError> {
        Ok(self.cast::<bool>()?.places()?.into())
    }

    /// Puts the bytes of the elements in order at the end of `out`, the lowest first.
    pub(crate) fn put_bytes(&self, out: &mut Vec<u8>) -> Result<(), NumError> {
        let n = self.len() * self.dtype().size();
        out.try_reserve(n).map_err(|_| NumError::new(ErrorKind::Limit, format!("there is no memory for {n} bytes")))?;
        each!(self, a => match a.as_slice() {
            Some(s) => s.iter().for_each(|v| v.put_bytes(out)),
            None => a.iter().for_each(|v| v.put_bytes(out)),
        });
        Ok(())
    }
}

/// Zeros of an array's type and shape.
fn like<T: Element>(a: &Array<T>) -> Result<Array<T>, NumError> {
    Array::zeros(a.shape())
}

/// Values for a place in an array of another type: as that type, if no kind of number is lost on the way.
fn fitting<T: Element>(values: &AnyArray, _: &Array<T>) -> Result<Array<T>, NumError> {
    let (from, to) = (values.dtype(), T::dtype());
    let kind = |d: DType| match d {
        DType::Bool => 0,
        DType::F32 | DType::F64 => 2,
        DType::C64 | DType::C128 => 3,
        _ => 1,
    };
    if kind(from) > kind(to) {
        return Err(NumError::invalid(format!("{from} does not go into an array of {to} (cast it first)")));
    }
    values.cast()
}

impl std::fmt::Display for AnyArray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        each!(self, a => a.fmt(f))
    }
}
