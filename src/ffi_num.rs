//! The C API of `num` (0.39): the basic functions (`bk_num_*`), arrays of numbers (`bk_array_*`) and NumPy's files (`bk_npy_*`, `bk_npz_*`).
//! Linear algebra and Fourier transforms are in `ffi_num_linalg.rs`, chance and statistics in `ffi_num_stats.rs`, and what calls functions of the
//! program's own, with curves, in `ffi_num_methods.rs`.
#![allow(clippy::missing_safety_doc)]

use crate::compress::zip::ZipLimits;
use crate::ffi_collide::{fail, invalid, lock, out, yes};
use crate::ffi_data::bytes_out;
use crate::ffi_ecs::{add, find, slice, table, Table};
use crate::ffi_handle::give_bytes;
use crate::ffi_imaging::{free_keep, input, path_arg};
use crate::ffi_tiles::text;
use crate::num::npy::{self, Npz};
use crate::num::{math, special, AnyArray, Binary, DType, NumError, Reduction, Slice, Unary};
use crate::{BK_ERR_NULL, BK_ERR_PANIC, BK_OK};
use std::ffi::{c_void, CStr};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

/// The types of an array's elements (`BkArrayInfo.dtype`): a `bool`, one byte, 0 or 1.
pub const BK_DTYPE_BOOL: u32 = 0;
/// `int8_t`.
pub const BK_DTYPE_I8: u32 = 1;
/// `int16_t`.
pub const BK_DTYPE_I16: u32 = 2;
/// `int32_t`.
pub const BK_DTYPE_I32: u32 = 3;
/// `int64_t`.
pub const BK_DTYPE_I64: u32 = 4;
/// `uint8_t`.
pub const BK_DTYPE_U8: u32 = 5;
/// `uint16_t`.
pub const BK_DTYPE_U16: u32 = 6;
/// `uint32_t`.
pub const BK_DTYPE_U32: u32 = 7;
/// `uint64_t`.
pub const BK_DTYPE_U64: u32 = 8;
/// `float`.
pub const BK_DTYPE_F32: u32 = 9;
/// `double`.
pub const BK_DTYPE_F64: u32 = 10;
/// A complex number: two `float`s, the real part first.
pub const BK_DTYPE_C64: u32 = 11;
/// A complex number: two `double`s.
pub const BK_DTYPE_C128: u32 = 12;

/// What `bk_array_binary` does: the sums. A whole number that does not fit its type is `BK_ERR_LIMIT`, here and in the next six.
pub const BK_ARRAY_ADD: u32 = 0;
/// The differences.
pub const BK_ARRAY_SUB: u32 = 1;
/// The products.
pub const BK_ARRAY_MUL: u32 = 2;
/// The quotients; of whole numbers in `BK_DTYPE_F64`.
pub const BK_ARRAY_DIV: u32 = 3;
/// The quotients rounded down.
pub const BK_ARRAY_FLOOR_DIV: u32 = 4;
/// The remainders of that, with the divisor's sign.
pub const BK_ARRAY_REM: u32 = 5;
/// The powers.
pub const BK_ARRAY_POW: u32 = 6;
/// The smaller of each two; NaN if one is.
pub const BK_ARRAY_MINIMUM: u32 = 7;
/// The larger of each two.
pub const BK_ARRAY_MAXIMUM: u32 = 8;
/// Where the two are equal (booleans, as from the next five).
pub const BK_ARRAY_EQUAL: u32 = 9;
/// Where they are not.
pub const BK_ARRAY_NOT_EQUAL: u32 = 10;
/// Where the first is less.
pub const BK_ARRAY_LESS: u32 = 11;
/// Where it is less or equal.
pub const BK_ARRAY_LESS_EQUAL: u32 = 12;
/// Where it is greater.
pub const BK_ARRAY_GREATER: u32 = 13;
/// Where it is greater or equal.
pub const BK_ARRAY_GREATER_EQUAL: u32 = 14;
/// Both, of booleans or bit by bit.
pub const BK_ARRAY_AND: u32 = 15;
/// Either or both.
pub const BK_ARRAY_OR: u32 = 16;
/// One but not both.
pub const BK_ARRAY_XOR: u32 = 17;
/// The sums of whole numbers, wrapped around where they do not fit.
pub const BK_ARRAY_WRAPPING_ADD: u32 = 18;
/// The differences, wrapped around.
pub const BK_ARRAY_WRAPPING_SUB: u32 = 19;
/// The products, wrapped around.
pub const BK_ARRAY_WRAPPING_MUL: u32 = 20;
/// `bk_num_hypot` of each two.
pub const BK_ARRAY_HYPOT: u32 = 21;
/// `bk_num_atan2` of each two.
pub const BK_ARRAY_ATAN2: u32 = 22;
/// `bk_num_beta` of each two.
pub const BK_ARRAY_BETA: u32 = 23;
/// `bk_num_ln_beta` of each two.
pub const BK_ARRAY_LN_BETA: u32 = 24;
/// `bk_num_gamma_p` of each two.
pub const BK_ARRAY_GAMMA_P: u32 = 25;
/// `bk_num_gamma_q` of each two.
pub const BK_ARRAY_GAMMA_Q: u32 = 26;

/// What `bk_array_unary` makes of each element: the numbers with their signs changed.
pub const BK_ARRAY_NEG: u32 = 100;
/// Their distances from 0.
pub const BK_ARRAY_ABS: u32 = 101;
/// The opposite of booleans, or of each bit.
pub const BK_ARRAY_NOT: u32 = 102;
/// Where the numbers are NaN.
pub const BK_ARRAY_IS_NAN: u32 = 103;
/// Where they are neither infinite nor NaN.
pub const BK_ARRAY_IS_FINITE: u32 = 104;
/// The real parts.
pub const BK_ARRAY_RE: u32 = 105;
/// The imaginary parts.
pub const BK_ARRAY_IM: u32 = 106;
/// The angles of complex numbers.
pub const BK_ARRAY_ANGLE: u32 = 107;
/// The conjugates.
pub const BK_ARRAY_CONJ: u32 = 108;
/// Rounded down; whole numbers stay as they are, here and in the next three.
pub const BK_ARRAY_FLOOR: u32 = 109;
/// Rounded up.
pub const BK_ARRAY_CEIL: u32 = 110;
/// Without their fractions.
pub const BK_ARRAY_TRUNC: u32 = 111;
/// The nearest whole numbers; halfway between two, the even one.
pub const BK_ARRAY_ROUND: u32 = 112;
/// The square roots. This and what follows gives `BK_DTYPE_F64` for whole numbers and booleans; `_SQRT`, `_EXP` and `_LN` take complex numbers too.
pub const BK_ARRAY_SQRT: u32 = 113;
/// `bk_num_exp` of each.
pub const BK_ARRAY_EXP: u32 = 114;
/// `bk_num_exp2` of each.
pub const BK_ARRAY_EXP2: u32 = 115;
/// `bk_num_exp10` of each.
pub const BK_ARRAY_EXP10: u32 = 116;
/// `bk_num_exp_m1` of each.
pub const BK_ARRAY_EXP_M1: u32 = 117;
/// `bk_num_ln` of each.
pub const BK_ARRAY_LN: u32 = 118;
/// `bk_num_log2` of each.
pub const BK_ARRAY_LOG2: u32 = 119;
/// `bk_num_log10` of each.
pub const BK_ARRAY_LOG10: u32 = 120;
/// `bk_num_ln_1p` of each.
pub const BK_ARRAY_LN_1P: u32 = 121;
/// `bk_num_cbrt` of each.
pub const BK_ARRAY_CBRT: u32 = 122;
/// `bk_num_sin` of each.
pub const BK_ARRAY_SIN: u32 = 123;
/// `bk_num_cos` of each.
pub const BK_ARRAY_COS: u32 = 124;
/// `bk_num_tan` of each.
pub const BK_ARRAY_TAN: u32 = 125;
/// `bk_num_sin_pi` of each.
pub const BK_ARRAY_SIN_PI: u32 = 126;
/// `bk_num_cos_pi` of each.
pub const BK_ARRAY_COS_PI: u32 = 127;
/// `bk_num_atan` of each.
pub const BK_ARRAY_ATAN: u32 = 128;
/// `bk_num_asin` of each.
pub const BK_ARRAY_ASIN: u32 = 129;
/// `bk_num_acos` of each.
pub const BK_ARRAY_ACOS: u32 = 130;
/// `bk_num_sinh` of each.
pub const BK_ARRAY_SINH: u32 = 131;
/// `bk_num_cosh` of each.
pub const BK_ARRAY_COSH: u32 = 132;
/// `bk_num_tanh` of each.
pub const BK_ARRAY_TANH: u32 = 133;
/// `bk_num_asinh` of each.
pub const BK_ARRAY_ASINH: u32 = 134;
/// `bk_num_acosh` of each.
pub const BK_ARRAY_ACOSH: u32 = 135;
/// `bk_num_atanh` of each.
pub const BK_ARRAY_ATANH: u32 = 136;
/// `bk_num_erf` of each.
pub const BK_ARRAY_ERF: u32 = 137;
/// `bk_num_erfc` of each.
pub const BK_ARRAY_ERFC: u32 = 138;
/// `bk_num_gamma` of each.
pub const BK_ARRAY_GAMMA: u32 = 139;
/// `bk_num_ln_gamma` of each.
pub const BK_ARRAY_LN_GAMMA: u32 = 140;

/// What `bk_array_reduce` works out: the sum. Small whole numbers are added up as `BK_DTYPE_I64` or `_U64`.
pub const BK_ARRAY_SUM: u32 = 200;
/// The product, likewise.
pub const BK_ARRAY_PRODUCT: u32 = 201;
/// The mean.
pub const BK_ARRAY_MEAN: u32 = 202;
/// The variance: divided by the number of elements less `ddof`.
pub const BK_ARRAY_VAR: u32 = 203;
/// The standard deviation, the square root of that.
pub const BK_ARRAY_STD: u32 = 204;
/// The smallest; NaN if there is one.
pub const BK_ARRAY_MIN: u32 = 205;
/// The largest.
pub const BK_ARRAY_MAX: u32 = 206;
/// Where the first of the smallest is (`BK_DTYPE_I64`).
pub const BK_ARRAY_ARGMIN: u32 = 207;
/// Where the first of the largest is.
pub const BK_ARRAY_ARGMAX: u32 = 208;
/// Is one of them true (not 0)?
pub const BK_ARRAY_ANY: u32 = 209;
/// Are all true?
pub const BK_ARRAY_ALL: u32 = 210;
/// How many are true.
pub const BK_ARRAY_COUNT: u32 = 211;

/// `BkSlice.kind`: the whole axis.
pub const BK_SLICE_ALL: u32 = 0;
/// One place, `from`; the axis goes away.
pub const BK_SLICE_AT: u32 = 1;
/// The places from `from` up to but not including `to`, `step` apart.
pub const BK_SLICE_RANGE: u32 = 2;
/// No axis of the array: a new one of length 1.
pub const BK_SLICE_NEW: u32 = 3;
/// As many whole axes as it takes to get to the end; at most once.
pub const BK_SLICE_REST: u32 = 4;
/// `BkSlice.from` and `to`: the end that the step starts from or leads to.
pub const BK_SLICE_OPEN: i64 = i64::MIN;

/// An array of numbers in any number of dimensions. Free with `bk_array_free`.
#[allow(dead_code)]
pub struct BkArray {
    _private: [u8; 0],
}

/// An `.npz` file open for reading. Free with `bk_npz_free`.
#[allow(dead_code)]
pub struct BkNpz {
    _private: [u8; 0],
}

/// What an array is like (`bk_array_info`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkArrayInfo {
    /// A `BK_DTYPE_*`.
    pub dtype: u32,
    /// The number of axes, at most 64; 0 for one number.
    pub ndim: u32,
    /// The number of elements.
    pub len: usize,
    /// How many bytes one element takes.
    pub element_size: usize,
    /// The length of each axis, `ndim` of them; the rest are 0.
    pub shape: [usize; 64],
}

/// What to take along one axis (`bk_array_slice`, `bk_array_assign`). Negative places count from the end. All zeros is the whole axis.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkSlice {
    /// A `BK_SLICE_*`.
    pub kind: u32,
    /// The place, or the first one; or `BK_SLICE_OPEN`.
    pub from: i64,
    /// The place to stop before, or `BK_SLICE_OPEN`.
    pub to: i64,
    /// How far on each time; not 0.
    pub step: i64,
}

pub(crate) static ARRAYS: Mutex<Option<Table<AnyArray>>> = Mutex::new(None);
static NPZS: Mutex<Option<Table<Npz>>> = Mutex::new(None);

const DTYPES: [DType; 13] = [
    DType::Bool,
    DType::I8,
    DType::I16,
    DType::I32,
    DType::I64,
    DType::U8,
    DType::U16,
    DType::U32,
    DType::U64,
    DType::F32,
    DType::F64,
    DType::C64,
    DType::C128,
];
/// By number, from 0.
const BINARY: [Binary; 27] = [
    Binary::Add,
    Binary::Sub,
    Binary::Mul,
    Binary::Div,
    Binary::FloorDiv,
    Binary::Rem,
    Binary::Pow,
    Binary::Minimum,
    Binary::Maximum,
    Binary::Equal,
    Binary::NotEqual,
    Binary::Less,
    Binary::LessEqual,
    Binary::Greater,
    Binary::GreaterEqual,
    Binary::And,
    Binary::Or,
    Binary::Xor,
    Binary::WrappingAdd,
    Binary::WrappingSub,
    Binary::WrappingMul,
    Binary::Function("hypot", math::hypot),
    Binary::Function("atan2", math::atan2),
    Binary::Function("beta", special::beta),
    Binary::Function("ln_beta", special::ln_beta),
    Binary::Function("gamma_p", special::gamma_p),
    Binary::Function("gamma_q", special::gamma_q),
];
/// By number, from 100.
const UNARY: [Unary; 41] = [
    Unary::Neg,
    Unary::Abs,
    Unary::Not,
    Unary::IsNan,
    Unary::IsFinite,
    Unary::Re,
    Unary::Im,
    Unary::Angle,
    Unary::Conj,
    Unary::Rounding("floor", f64::floor),
    Unary::Rounding("ceil", f64::ceil),
    Unary::Rounding("trunc", f64::trunc),
    Unary::Rounding("round", f64::round_ties_even),
    Unary::Function("sqrt", f64::sqrt),
    Unary::Function("exp", math::exp),
    Unary::Function("exp2", math::exp2),
    Unary::Function("exp10", math::exp10),
    Unary::Function("exp_m1", math::exp_m1),
    Unary::Function("ln", math::ln),
    Unary::Function("log2", math::log2),
    Unary::Function("log10", math::log10),
    Unary::Function("ln_1p", math::ln_1p),
    Unary::Function("cbrt", math::cbrt),
    Unary::Function("sin", math::sin),
    Unary::Function("cos", math::cos),
    Unary::Function("tan", math::tan),
    Unary::Function("sin_pi", math::sin_pi),
    Unary::Function("cos_pi", math::cos_pi),
    Unary::Function("atan", math::atan),
    Unary::Function("asin", math::asin),
    Unary::Function("acos", math::acos),
    Unary::Function("sinh", math::sinh),
    Unary::Function("cosh", math::cosh),
    Unary::Function("tanh", math::tanh),
    Unary::Function("asinh", math::asinh),
    Unary::Function("acosh", math::acosh),
    Unary::Function("atanh", math::atanh),
    Unary::Function("erf", special::erf),
    Unary::Function("erfc", special::erfc),
    Unary::Function("gamma", special::gamma),
    Unary::Function("ln_gamma", special::ln_gamma),
];

/// Runs the body of a call: errors are codes, with the message kept, and so is a panic.
pub(crate) fn nrun(f: impl FnOnce() -> Result<i32, i32>) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) | Ok(Err(v)) => v,
        Err(_) => {
            fail(BK_ERR_PANIC, "internal error: brightkiln's numerics panicked (this is a bug; please report it)")
        }
    }
}

/// The array of a handle. (A copy, which costs next to nothing and leaves nothing locked.)
pub(crate) fn array(a: *const BkArray) -> Result<AnyArray, i32> {
    let h = find(&ARRAYS, a as usize, "array")?;
    let a = lock(&h).clone();
    Ok(a)
}

/// Makes an array and gives its handle.
pub(crate) fn give(o: *mut *mut BkArray, f: impl FnOnce() -> Result<AnyArray, i32>) -> i32 {
    nrun(|| {
        let o = out(o, "the new array")?;
        *o = add(&ARRAYS, f()?) as *mut BkArray;
        Ok(BK_OK)
    })
}

fn dtype(n: u32) -> Result<DType, i32> {
    DTYPES.get(n as usize).copied().ok_or_else(|| invalid(format!("{n} is no type (a BK_DTYPE_*)")))
}

/// A number for the library; one that does not fit an `isize` is out of every range, as it is.
pub(crate) fn size(v: i64) -> isize {
    isize::try_from(v).unwrap_or(if v < 0 { isize::MIN } else { isize::MAX })
}

pub(crate) fn arrays(p: *const *const BkArray, n: usize) -> Result<Vec<AnyArray>, i32> {
    slice(p, n, "list of arrays")?.iter().map(|&a| array(a)).collect()
}

/// The bytes of `n` elements.
fn elements<'a>(p: *const c_void, dtype: DType, n: usize, what: &str) -> Result<&'a [u8], i32> {
    let bytes = n.checked_mul(dtype.size()).ok_or_else(|| invalid("the shape has too many elements"))?;
    if p.is_null() && n > 0 {
        return Err(fail(BK_ERR_NULL, format!("the pointer for the {what} is null")));
    }
    input(p.cast(), bytes, what)
}

fn one(p: *const c_void, dtype: DType, what: &str) -> Result<AnyArray, i32> {
    AnyArray::from_bytes(dtype, &[], elements(p, dtype, 1, what)?, BIG).map_err(NumError::fail)
}

/// Does this system put the highest byte of a number first?
const BIG: bool = cfg!(target_endian = "big");

/// `n` numbers for a shape or a list of places.
pub(crate) fn sizes(p: *const i64, n: usize, what: &str) -> Result<Vec<isize>, i32> {
    Ok(slice(p, n, what)?.iter().map(|&v| size(v)).collect())
}

fn slices(p: *const BkSlice, n: usize) -> Result<Vec<Slice>, i32> {
    let open = |v: i64| (v != BK_SLICE_OPEN).then(|| size(v));
    slice(p, n, "slices")?
        .iter()
        .map(|s| {
            Ok(match s.kind {
                BK_SLICE_ALL => Slice::All,
                BK_SLICE_AT => Slice::At(size(s.from)),
                BK_SLICE_RANGE => Slice::Range { from: open(s.from), to: open(s.to), step: size(s.step) },
                BK_SLICE_NEW => Slice::New,
                BK_SLICE_REST => Slice::Rest,
                k => return Err(invalid(format!("{k} is no kind of slice (a BK_SLICE_*)"))),
            })
        })
        .collect()
}

// ------------------------------------------------------------------ the basic functions

/// `e` to the power `x`. As all of `bk_num_*`, it gives the same bits on every system.
#[no_mangle]
pub extern "C" fn bk_num_exp(x: f64) -> f64 {
    math::exp(x)
}

/// 2 to the power `x`; exact for whole numbers.
#[no_mangle]
pub extern "C" fn bk_num_exp2(x: f64) -> f64 {
    math::exp2(x)
}

/// 10 to the power `x`; exact for whole numbers from 0 to 22, and the nearest `f64` for others.
#[no_mangle]
pub extern "C" fn bk_num_exp10(x: f64) -> f64 {
    math::exp10(x)
}

/// `e^x - 1`, exact to the last digit for small `x` too, where `exp(x) - 1.0` loses digits.
#[no_mangle]
pub extern "C" fn bk_num_exp_m1(x: f64) -> f64 {
    math::exp_m1(x)
}

/// The natural logarithm (to base `e`).
#[no_mangle]
pub extern "C" fn bk_num_ln(x: f64) -> f64 {
    math::ln(x)
}

/// The logarithm to base 2; exact for powers of 2.
#[no_mangle]
pub extern "C" fn bk_num_log2(x: f64) -> f64 {
    math::log2(x)
}

/// The logarithm to base 10; exact for powers of 10.
#[no_mangle]
pub extern "C" fn bk_num_log10(x: f64) -> f64 {
    math::log10(x)
}

/// `ln(1 + x)`, exact to the last digit for small `x` too, where `ln(1.0 + x)` loses digits.
#[no_mangle]
pub extern "C" fn bk_num_ln_1p(x: f64) -> f64 {
    math::ln_1p(x)
}

/// `x` to the power `y`.
#[no_mangle]
pub extern "C" fn bk_num_pow(x: f64, y: f64) -> f64 {
    math::pow(x, y)
}

/// The cube root, of negative numbers too.
#[no_mangle]
pub extern "C" fn bk_num_cbrt(x: f64) -> f64 {
    math::cbrt(x)
}

/// The square root of `x² + y²`: the length of (x, y), without overflowing on the way.
#[no_mangle]
pub extern "C" fn bk_num_hypot(x: f64, y: f64) -> f64 {
    math::hypot(x, y)
}

/// The sine of an angle in radians. Exact to the last digit however large the angle is.
#[no_mangle]
pub extern "C" fn bk_num_sin(x: f64) -> f64 {
    math::sin(x)
}

/// The cosine of an angle in radians. Exact to the last digit however large the angle is.
#[no_mangle]
pub extern "C" fn bk_num_cos(x: f64) -> f64 {
    math::cos(x)
}

/// The tangent of an angle in radians.
#[no_mangle]
pub extern "C" fn bk_num_tan(x: f64) -> f64 {
    math::tan(x)
}

/// The sine of `x` half turns, `sin(pi * x)`: exactly 0 at whole numbers, and exactly 1 or -1 halfway between.
#[no_mangle]
pub extern "C" fn bk_num_sin_pi(x: f64) -> f64 {
    math::sin_pi(x)
}

/// The cosine of `x` half turns, `cos(pi * x)`: exactly 1 or -1 at whole numbers, and exactly 0 halfway between.
#[no_mangle]
pub extern "C" fn bk_num_cos_pi(x: f64) -> f64 {
    math::cos_pi(x)
}

/// The angle of the point (x, y) from the positive x axis, from -pi to pi, whatever the signs.
#[no_mangle]
pub extern "C" fn bk_num_atan2(y: f64, x: f64) -> f64 {
    math::atan2(y, x)
}

/// The angle whose tangent is `x`, from -pi/2 to pi/2.
#[no_mangle]
pub extern "C" fn bk_num_atan(x: f64) -> f64 {
    math::atan(x)
}

/// The angle whose sine is `x`, from -pi/2 to pi/2; NaN if |x| is over 1.
#[no_mangle]
pub extern "C" fn bk_num_asin(x: f64) -> f64 {
    math::asin(x)
}

/// The angle whose cosine is `x`, from 0 to pi; NaN if |x| is over 1.
#[no_mangle]
pub extern "C" fn bk_num_acos(x: f64) -> f64 {
    math::acos(x)
}

/// The hyperbolic sine.
#[no_mangle]
pub extern "C" fn bk_num_sinh(x: f64) -> f64 {
    math::sinh(x)
}

/// The hyperbolic cosine.
#[no_mangle]
pub extern "C" fn bk_num_cosh(x: f64) -> f64 {
    math::cosh(x)
}

/// The hyperbolic tangent.
#[no_mangle]
pub extern "C" fn bk_num_tanh(x: f64) -> f64 {
    math::tanh(x)
}

/// The number whose hyperbolic sine is `x`.
#[no_mangle]
pub extern "C" fn bk_num_asinh(x: f64) -> f64 {
    math::asinh(x)
}

/// The number, not negative, whose hyperbolic cosine is `x`; NaN if `x` is under 1.
#[no_mangle]
pub extern "C" fn bk_num_acosh(x: f64) -> f64 {
    math::acosh(x)
}

/// The number whose hyperbolic tangent is `x`; NaN if |x| is over 1.
#[no_mangle]
pub extern "C" fn bk_num_atanh(x: f64) -> f64 {
    math::atanh(x)
}

/// The error function: `2 / sqrt(pi)` times the integral of `e^(-t²)` from 0 to `x`. The part of a normal distribution within `x`
/// standard deviations of its mean is `erf(x / sqrt(2))`.
#[no_mangle]
pub extern "C" fn bk_num_erf(x: f64) -> f64 {
    special::erf(x)
}

/// `1 - erf(x)`, with all its digits for large `x` too, where it is small.
#[no_mangle]
pub extern "C" fn bk_num_erfc(x: f64) -> f64 {
    special::erfc(x)
}

/// The gamma function, the factorial for all numbers: `gamma(n + 1)` is `n!`, exactly as far as an `f64` can hold it (to 22!), and
/// the nearest `f64` after that. NaN for negative whole numbers, infinite over 171.6.
#[no_mangle]
pub extern "C" fn bk_num_gamma(x: f64) -> f64 {
    special::gamma(x)
}

/// The natural logarithm of `|gamma(x)|`, which stays a number where `bk_num_gamma` is too large. Infinite at 0 and at negative whole
/// numbers.
#[no_mangle]
pub extern "C" fn bk_num_ln_gamma(x: f64) -> f64 {
    special::ln_gamma(x)
}

/// The beta function, `gamma(a) gamma(b) / gamma(a + b)`, for `a` and `b` over 0 (NaN for others).
#[no_mangle]
pub extern "C" fn bk_num_beta(a: f64, b: f64) -> f64 {
    special::beta(a, b)
}

/// The natural logarithm of `bk_num_beta`, which stays a number where that is too small.
#[no_mangle]
pub extern "C" fn bk_num_ln_beta(a: f64, b: f64) -> f64 {
    special::ln_beta(a, b)
}

/// The lower incomplete gamma function, as a part of the whole: the integral of `t^(a-1) e^-t` from 0 to `x`, over `gamma(a)`. It
/// goes from 0 to 1, and is the chance that a chi-squared number with `2a` degrees of freedom is under `2x`. NaN if `a` or `x` is
/// negative.
#[no_mangle]
pub extern "C" fn bk_num_gamma_p(a: f64, x: f64) -> f64 {
    special::gamma_p(a, x)
}

/// `1 - gamma_p(a, x)`, with its digits when it is small.
#[no_mangle]
pub extern "C" fn bk_num_gamma_q(a: f64, x: f64) -> f64 {
    special::gamma_q(a, x)
}

/// The incomplete beta function, as a part of the whole: the integral of `t^(a-1) (1-t)^(b-1)` from 0 to `x`, over `beta(a, b)`. It
/// goes from 0 to 1 as `x` does. Student's t, F and the binomial distribution are made of it. NaN if `a` or `b` is not over 0, or `x`
/// not from 0 to 1.
#[no_mangle]
pub extern "C" fn bk_num_beta_inc(a: f64, b: f64, x: f64) -> f64 {
    special::beta_inc(a, b, x)
}

// ------------------------------------------------------------------ making arrays

/// Makes an array of a type (`BK_DTYPE_*`) and shape from its elements in order, the last axis running fastest, which are copied; null: zeros. A
/// shape of 0 axes is one number. Free it with `bk_array_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_array_new(
    element_type: u32,
    shape: *const usize,
    ndim: usize,
    data: *const c_void,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let d = dtype(element_type)?;
        let shape = slice(shape, ndim, "shape")?;
        if data.is_null() {
            let zero = [0; 16];
            return full(d, shape, &zero[..d.size()]);
        }
        let n = shape.iter().try_fold(1usize, |n, &d| n.checked_mul(d)).unwrap_or(if shape.contains(&0) {
            0
        } else {
            usize::MAX
        });
        AnyArray::from_bytes(d, shape, elements(data, d, n, "elements")?, BIG).map_err(NumError::fail)
    })
}

/// Makes an array with one value everywhere; `value` points to a number of the array's type.
#[no_mangle]
pub unsafe extern "C" fn bk_array_full(
    element_type: u32,
    shape: *const usize,
    ndim: usize,
    value: *const c_void,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let d = dtype(element_type)?;
        full(d, slice(shape, ndim, "shape")?, elements(value, d, 1, "value")?)
    })
}

/// Makes a list of the numbers from `start` up to but not including `stop`, `step` apart; all three point to a number of its type.
#[no_mangle]
pub unsafe extern "C" fn bk_array_arange(
    element_type: u32,
    start: *const c_void,
    stop: *const c_void,
    step: *const c_void,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let d = dtype(element_type)?;
        AnyArray::arange(&one(start, d, "start")?, &one(stop, d, "stop")?, &one(step, d, "step")?)
            .map_err(NumError::fail)
    })
}

/// Makes a list of `n` numbers evenly apart from `start` to `stop`, both included, of `BK_DTYPE_F32` or `_F64`.
#[no_mangle]
pub unsafe extern "C" fn bk_array_linspace(
    element_type: u32,
    start: f64,
    stop: f64,
    n: usize,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || AnyArray::linspace(dtype(element_type)?, start, stop, n).map_err(NumError::fail))
}

/// Makes a square table with ones from the top left to the bottom right and zeros elsewhere.
#[no_mangle]
pub unsafe extern "C" fn bk_array_eye(element_type: u32, n: usize, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || AnyArray::eye(dtype(element_type)?, n).map_err(NumError::fail))
}

/// Makes a copy, which shares memory with the array until one of the two is changed.
#[no_mangle]
pub unsafe extern "C" fn bk_array_clone(a: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || array(a))
}

/// The same numbers in another type. A fraction going into a whole number is cut off. A number that does not fit is `BK_ERR_INVALID`, or, with `clamp` not 0,
/// becomes the nearest that does (NaN: 0).
#[no_mangle]
pub unsafe extern "C" fn bk_array_cast(
    a: *const BkArray,
    element_type: u32,
    clamp: i32,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let (a, d) = (array(a)?, dtype(element_type)?);
        if clamp != 0 { a.cast_clamped(d) } else { a.cast_to(d) }.map_err(NumError::fail)
    })
}

fn full(d: DType, shape: &[usize], value: &[u8]) -> Result<AnyArray, i32> {
    let one = AnyArray::from_bytes(d, &[], value, BIG).map_err(NumError::fail)?;
    one.broadcast_to(shape).and_then(|a| a.compact()).map_err(NumError::fail)
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_array_free(a: *mut BkArray) -> i32 {
    if a.is_null() {
        return BK_OK;
    }
    free_keep(&ARRAYS, a as usize, "array")
}

/// How many arrays are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_array_live_handles() -> usize {
    table(&ARRAYS, |t| t.len())
}

// ------------------------------------------------------------------ looking at arrays

/// Says what an array is like.
#[no_mangle]
pub unsafe extern "C" fn bk_array_info(a: *const BkArray, out_info: *mut BkArrayInfo) -> i32 {
    nrun(|| {
        let o = out(out_info, "the information")?;
        let a = array(a)?;
        let mut shape = [0; 64];
        shape[..a.ndim()].copy_from_slice(a.shape());
        let d = a.dtype();
        // (the 13 types are in the list)
        let number = DTYPES.iter().position(|&t| t == d).unwrap_or_default() as u32;
        *o = BkArrayInfo { dtype: number, ndim: a.ndim() as u32, len: a.len(), element_size: d.size(), shape };
        Ok(BK_OK)
    })
}

/// Copies the elements in order into `data`, which has `size` bytes: `len * element_size`, or the call is `BK_ERR_INVALID`.
#[no_mangle]
pub unsafe extern "C" fn bk_array_read(a: *const BkArray, data: *mut c_void, size: usize) -> i32 {
    nrun(|| {
        let a = array(a)?;
        let want = a.len() * a.dtype().size();
        if size != want {
            return Err(invalid(format!("the elements take {want} bytes, not {size}")));
        }
        if want == 0 {
            return Ok(BK_OK);
        }
        if data.is_null() {
            return Err(fail(BK_ERR_NULL, "the pointer for the elements is null"));
        }
        let mut bytes = Vec::new();
        a.put_bytes(&mut bytes).map_err(NumError::fail)?;
        // SAFETY: the caller promises `size` writable bytes at `data`, and there are as many in `bytes`.
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), data.cast(), want);
        Ok(BK_OK)
    })
}

/// The array as text, as NumPy shows arrays: rows in brackets, and only the ends of long axes. Writes up to `cap` bytes and the full length to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_array_text(a: *const BkArray, buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    nrun(|| {
        bytes_out(array(a)?.to_string().as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// 1 if two arrays have the same type, shape and elements (NaN is equal to nothing), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_array_same(a: *const BkArray, b: *const BkArray) -> i32 {
    nrun(|| Ok(yes(array(a)? == array(b)?)))
}

// ------------------------------------------------------------------ counting

/// Works out `op` (`BK_ARRAY_ADD` to `BK_ARRAY_GAMMA_Q`) for the elements of two arrays, pair by pair. Shapes are matched from the last axis,
/// and an axis of length 1 stands for any length. The two are first brought into one type that has the numbers of both, by NumPy's table.
#[no_mangle]
pub unsafe extern "C" fn bk_array_binary(
    op: u32,
    a: *const BkArray,
    b: *const BkArray,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let f = *BINARY.get(op as usize).ok_or_else(|| invalid(format!("{op} is nothing bk_array_binary does")))?;
        array(a)?.binary(f, &array(b)?).map_err(NumError::fail)
    })
}

/// Works out `op` (`BK_ARRAY_NEG` to `BK_ARRAY_LN_GAMMA`) for each element.
#[no_mangle]
pub unsafe extern "C" fn bk_array_unary(op: u32, a: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || {
        let f = op.checked_sub(100).and_then(|i| UNARY.get(i as usize));
        let f = *f.ok_or_else(|| invalid(format!("{op} is nothing bk_array_unary does")))?;
        array(a)?.unary(f).map_err(NumError::fail)
    })
}

/// Works out `op` (`BK_ARRAY_SUM` to `BK_ARRAY_COUNT`) of the whole array (`axis` null), as an array of no dimensions, or of each line along
/// an axis (negative: from the last). `ddof` is for `BK_ARRAY_VAR` and `_STD` only: 0, or 1 for a sample.
#[no_mangle]
pub unsafe extern "C" fn bk_array_reduce(
    op: u32,
    a: *const BkArray,
    axis: *const i64,
    ddof: usize,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        use Reduction::*;
        let all = [Sum, Product, Mean, Var(ddof), Std(ddof), Min, Max, ArgMin, ArgMax, Any, All, Count];
        let f = op.checked_sub(200).and_then(|i| all.get(i as usize));
        let f = *f.ok_or_else(|| invalid(format!("{op} is nothing bk_array_reduce does")))?;
        // SAFETY: the caller promises a null or readable pointer.
        let axis = unsafe { axis.as_ref() }.map(|&k| size(k));
        array(a)?.reduce(f, axis).map_err(NumError::fail)
    })
}

/// The sums so far along an axis, or, with `product` not 0, the products.
#[no_mangle]
pub unsafe extern "C" fn bk_array_running(
    a: *const BkArray,
    product: i32,
    axis: i64,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || array(a)?.running(product != 0, size(axis)).map_err(NumError::fail))
}

/// The elements of each line along an axis in order; NaN comes last.
#[no_mangle]
pub unsafe extern "C" fn bk_array_sort(a: *const BkArray, axis: i64, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || array(a)?.sort(size(axis)).map_err(NumError::fail))
}

/// The places (`BK_DTYPE_I64`) that the elements along an axis come from when they are sorted; equal ones keep their order.
#[no_mangle]
pub unsafe extern "C" fn bk_array_argsort(a: *const BkArray, axis: i64, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || array(a)?.argsort(size(axis)).map_err(NumError::fail))
}

/// The different elements in order, and (`out_counts` may be null) how often each is there.
#[no_mangle]
pub unsafe extern "C" fn bk_array_unique(
    a: *const BkArray,
    out_values: *mut *mut BkArray,
    out_counts: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let o = out(out_values, "the values")?;
        let (values, counts) = array(a)?.unique().map_err(NumError::fail)?;
        *o = add(&ARRAYS, values) as *mut BkArray;
        if !out_counts.is_null() {
            *out_counts = add(&ARRAYS, counts) as *mut BkArray;
        }
        Ok(BK_OK)
    })
}

/// For each of `values`, where it goes into this sorted list to keep it sorted: before its equals, or, with `after` not 0, after them.
#[no_mangle]
pub unsafe extern "C" fn bk_array_search_sorted(
    a: *const BkArray,
    values: *const BkArray,
    after: i32,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || array(a)?.search_sorted(&array(values)?, after != 0).map_err(NumError::fail))
}

/// Where the elements of two arrays are within `absolute + relative * |b|` of each other.
#[no_mangle]
pub unsafe extern "C" fn bk_array_close(
    a: *const BkArray,
    b: *const BkArray,
    relative: f64,
    absolute: f64,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || array(a)?.close(&array(b)?, relative, absolute).map_err(NumError::fail))
}

// ------------------------------------------------------------------ shapes

/// The same elements in another shape. One length can be -1: it is worked out from the others.
#[no_mangle]
pub unsafe extern "C" fn bk_array_reshape(
    a: *const BkArray,
    shape: *const i64,
    ndim: usize,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || array(a)?.reshape(&sizes(shape, ndim, "shape")?).map_err(NumError::fail))
}

/// The axes in another order, `axes[0]` first; null: the opposite order, so that rows become columns.
#[no_mangle]
pub unsafe extern "C" fn bk_array_permute(
    a: *const BkArray,
    axes: *const i64,
    n: usize,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let a = array(a)?;
        if axes.is_null() {
            return Ok(a.transpose());
        }
        a.permute(&sizes(axes, n, "axes")?).map_err(NumError::fail)
    })
}

/// Two axes changed over.
#[no_mangle]
pub unsafe extern "C" fn bk_array_swap_axes(
    a: *const BkArray,
    first: i64,
    second: i64,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || array(a)?.swap_axes(size(first), size(second)).map_err(NumError::fail))
}

/// The elements along an axis in the opposite order.
#[no_mangle]
pub unsafe extern "C" fn bk_array_flip(a: *const BkArray, axis: i64, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || array(a)?.flip(size(axis)).map_err(NumError::fail))
}

/// The elements moved on by `by` places along an axis; those that leave at one end come in at the other.
#[no_mangle]
pub unsafe extern "C" fn bk_array_roll(a: *const BkArray, by: i64, axis: i64, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || array(a)?.roll(size(by), size(axis)).map_err(NumError::fail))
}

/// A new axis of length 1 before `axis` (-1: at the end).
#[no_mangle]
pub unsafe extern "C" fn bk_array_insert_axis(a: *const BkArray, axis: i64, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || array(a)?.insert_axis(size(axis)).map_err(NumError::fail))
}

/// An axis of length 1 taken out; `axis` null: all of them.
#[no_mangle]
pub unsafe extern "C" fn bk_array_remove_axis(
    a: *const BkArray,
    axis: *const i64,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let a = array(a)?;
        // SAFETY: the caller promises a null or readable pointer.
        match unsafe { axis.as_ref() } {
            Some(&k) => a.remove_axis(size(k)).map_err(NumError::fail),
            None => Ok(a.squeeze()),
        }
    })
}

/// The array repeated to fill a larger shape.
#[no_mangle]
pub unsafe extern "C" fn bk_array_broadcast_to(
    a: *const BkArray,
    shape: *const usize,
    ndim: usize,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || array(a)?.broadcast_to(slice(shape, ndim, "shape")?).map_err(NumError::fail))
}

/// The numbers from the top left to the bottom right of a table, `k` columns to the right.
#[no_mangle]
pub unsafe extern "C" fn bk_array_diagonal(a: *const BkArray, k: i64, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || array(a)?.diagonal(size(k)).map_err(NumError::fail))
}

/// `n` arrays one after the other along an axis, in the type that has the numbers of all.
#[no_mangle]
pub unsafe extern "C" fn bk_array_concat(
    list: *const *const BkArray,
    n: usize,
    axis: i64,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || AnyArray::concat(&arrays(list, n)?, size(axis)).map_err(NumError::fail))
}

/// `n` arrays of one shape side by side along a new axis.
#[no_mangle]
pub unsafe extern "C" fn bk_array_stack(
    list: *const *const BkArray,
    n: usize,
    axis: i64,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let all = arrays(list, n)?;
        let with = all.iter().map(|a| a.insert_axis(size(axis))).collect::<Result<Vec<_>, _>>();
        with.and_then(|a| AnyArray::concat(&a, size(axis))).map_err(NumError::fail)
    })
}

// ------------------------------------------------------------------ parts

/// A part of the array: a slice for each axis; axes at the end that are not named are taken whole. It shares memory with the array until one of
/// the two is changed: a change to one never shows in the other. `bk_array_assign` changes a part of an array.
#[no_mangle]
pub unsafe extern "C" fn bk_array_slice(
    a: *const BkArray,
    at: *const BkSlice,
    n: usize,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || array(a)?.slice(&slices(at, n)?).map_err(NumError::fail))
}

/// Changes a part of the array, named as for `bk_array_slice`, to `values`, whose shape goes into the part's. Whole numbers can go among
/// floating-point ones, but not the other way round, and a number that does not fit is `BK_ERR_INVALID`.
#[no_mangle]
pub unsafe extern "C" fn bk_array_assign(a: *mut BkArray, at: *const BkSlice, n: usize, values: *const BkArray) -> i32 {
    change(a, || Ok((slices(at, n)?, array(values)?)), |a, (at, v)| a.assign(&at, &v))
}

/// The parts at some places along an axis (a list of whole numbers), in that order.
#[no_mangle]
pub unsafe extern "C" fn bk_array_take(
    a: *const BkArray,
    places: *const BkArray,
    axis: i64,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let places = array(places)?;
        if places.ndim() != 1 {
            return Err(invalid(format!("the places are a list, not of shape {:?}", places.shape())));
        }
        if matches!(places.dtype(), DType::Bool | DType::F32 | DType::F64 | DType::C64 | DType::C128)
            && !places.is_empty()
        {
            return Err(invalid(format!("the places are whole numbers, not {}", places.dtype())));
        }
        let places = places.cast::<i64>().map_err(NumError::fail)?.to_vec();
        array(a)?.take(&places, size(axis)).map_err(NumError::fail)
    })
}

/// The elements where a mask (`BK_DTYPE_BOOL`) of the same shape is true, as a list.
#[no_mangle]
pub unsafe extern "C" fn bk_array_select(a: *const BkArray, mask: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || array(a)?.select(array(mask)?.mask().map_err(NumError::fail)?).map_err(NumError::fail))
}

/// Changes the elements where a mask of the same shape is true to one value, an array with one element.
#[no_mangle]
pub unsafe extern "C" fn bk_array_assign_where(a: *mut BkArray, mask: *const BkArray, value: *const BkArray) -> i32 {
    change(a, || Ok((array(mask)?, array(value)?)), |a, (m, v)| a.assign_where(&m, &v))
}

/// `yes` where the mask is true, `no` elsewhere; the three shapes are matched as in `bk_array_binary`.
#[no_mangle]
pub unsafe extern "C" fn bk_array_choose(
    mask: *const BkArray,
    if_true: *const BkArray,
    if_false: *const BkArray,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || AnyArray::choose(&array(mask)?, &array(if_true)?, &array(if_false)?).map_err(NumError::fail))
}

/// The places that are true (not 0), in order: a row for each and a column for each axis.
#[no_mangle]
pub unsafe extern "C" fn bk_array_places(a: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || array(a)?.places().map_err(NumError::fail))
}

/// Changes an array in place. (What it is changed with is looked up first, as it can be the same array.)
fn change<V>(
    a: *mut BkArray,
    with: impl FnOnce() -> Result<V, i32>,
    f: impl FnOnce(&mut AnyArray, V) -> Result<(), NumError>,
) -> i32 {
    nrun(|| {
        let h = find(&ARRAYS, a as usize, "array")?;
        let v = with()?;
        let mut a = lock(&h);
        f(&mut a, v).map_err(NumError::fail)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ NumPy's files

/// Reads the bytes of an `.npy` file. Files with Python objects, text or records are `BK_ERR_UNSUPPORTED`.
#[no_mangle]
pub unsafe extern "C" fn bk_npy_read(data: *const u8, len: usize, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || npy::read(input(data, len, "file")?).map_err(NumError::fail))
}

/// Reads the `.npy` file at `path` (the system's bytes).
#[no_mangle]
pub unsafe extern "C" fn bk_npy_load(path: *const c_char, path_len: usize, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || npy::load(path_arg(path, path_len)?).map_err(NumError::fail))
}

/// The bytes of an `.npy` file with this array, to release with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_npy_write(a: *const BkArray, out_data: *mut *mut u8, out_len: *mut usize) -> i32 {
    nrun(|| {
        let (o, n) = (out(out_data, "the bytes")?, out(out_len, "the length")?);
        give_bytes(npy::write(array(a)?).map_err(NumError::fail)?, o, n);
        Ok(BK_OK)
    })
}

/// Writes an `.npy` file, over any that is there.
#[no_mangle]
pub unsafe extern "C" fn bk_npy_save(a: *const BkArray, path: *const c_char, path_len: usize) -> i32 {
    nrun(|| {
        npy::save(path_arg(path, path_len)?, array(a)?).map_err(NumError::fail)?;
        Ok(BK_OK)
    })
}

pub(crate) fn limits(max_bytes: u64) -> ZipLimits {
    match max_bytes {
        0 => ZipLimits::default(),
        n => ZipLimits { max_entry_size: n, max_total: n, ..ZipLimits::default() },
    }
}

/// Opens the `.npz` file at `path`: an archive of arrays by name, each read when it is asked for. `max_bytes` is the most that all
/// reads may give together (0: 4 GiB, and 1 GiB for one array), as a small archive can hold a very large array.
#[no_mangle]
pub unsafe extern "C" fn bk_npz_open(
    path: *const c_char,
    path_len: usize,
    max_bytes: u64,
    out_npz: *mut *mut BkNpz,
) -> i32 {
    nrun(|| {
        let o = out(out_npz, "the new file")?;
        let npz = Npz::open(path_arg(path, path_len)?, &limits(max_bytes)).map_err(NumError::fail)?;
        *o = add(&NPZS, npz) as *mut BkNpz;
        Ok(BK_OK)
    })
}

/// Opens the bytes of an `.npz` file, which are copied.
#[no_mangle]
pub unsafe extern "C" fn bk_npz_from_bytes(
    data: *const u8,
    len: usize,
    max_bytes: u64,
    out_npz: *mut *mut BkNpz,
) -> i32 {
    nrun(|| {
        let o = out(out_npz, "the new file")?;
        let npz = Npz::from_bytes(input(data, len, "file")?.to_vec(), &limits(max_bytes)).map_err(NumError::fail)?;
        *o = add(&NPZS, npz) as *mut BkNpz;
        Ok(BK_OK)
    })
}

/// How many arrays there are.
#[no_mangle]
pub unsafe extern "C" fn bk_npz_count(npz: *const BkNpz, out_count: *mut usize) -> i32 {
    nrun(|| {
        let h = find(&NPZS, npz as usize, ".npz")?;
        *out(out_count, "the number")? = lock(&h).names().len();
        Ok(BK_OK)
    })
}

/// The name of an array, by its place from 0. Writes up to `cap` bytes and the full length to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_npz_name(
    npz: *const BkNpz,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    nrun(|| {
        let h = find(&NPZS, npz as usize, ".npz")?;
        let g = lock(&h);
        let name = g.names().get(index).ok_or_else(|| invalid(format!("there is no array number {index}")))?;
        bytes_out(name.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}

/// Reads an array by its name.
#[no_mangle]
pub unsafe extern "C" fn bk_npz_read(
    npz: *mut BkNpz,
    name: *const c_char,
    name_len: usize,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let h = find(&NPZS, npz as usize, ".npz")?;
        let name = text(name, name_len, "name")?;
        let a = lock(&h).read(name);
        a.map_err(NumError::fail)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_npz_free(npz: *mut BkNpz) -> i32 {
    if npz.is_null() {
        return BK_OK;
    }
    free_keep(&NPZS, npz as usize, ".npz")
}

/// How many `.npz` files are open (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_npz_live_handles() -> usize {
    table(&NPZS, |t| t.len())
}

/// The bytes of an `.npz` file from C's lists.
fn npz(names: *const *const c_char, list: *const *const BkArray, n: usize, compressed: i32) -> Result<Vec<u8>, i32> {
    let arrays = arrays(list, n)?;
    let name = |&p: &*const c_char| {
        if p.is_null() {
            return Err(fail(BK_ERR_NULL, "a name is null"));
        }
        // SAFETY: the caller promises texts that end with a zero byte.
        unsafe { CStr::from_ptr(p) }.to_str().map_err(|_| invalid("a name is not UTF-8 text"))
    };
    let names = slice(names, n, "list of names")?.iter().map(name).collect::<Result<Vec<_>, _>>()?;
    let all: Vec<_> = names.into_iter().zip(&arrays).collect();
    npy::write_npz(&all, compressed != 0).map_err(NumError::fail)
}

/// The bytes of an `.npz` file with `n` arrays under their names (zero-terminated UTF-8, without `.npy`), to release with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_npz_write(
    names: *const *const c_char,
    list: *const *const BkArray,
    n: usize,
    compressed: i32,
    out_data: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    nrun(|| {
        let (o, len) = (out(out_data, "the bytes")?, out(out_len, "the length")?);
        give_bytes(npz(names, list, n, compressed)?, o, len);
        Ok(BK_OK)
    })
}

/// Writes an `.npz` file, over any that is there.
#[no_mangle]
pub unsafe extern "C" fn bk_npz_save(
    path: *const c_char,
    path_len: usize,
    names: *const *const c_char,
    list: *const *const BkArray,
    n: usize,
    compressed: i32,
) -> i32 {
    nrun(|| {
        let path = path_arg(path, path_len)?;
        std::fs::write(&path, npz(names, list, n, compressed)?)
            .map_err(|e| fail(crate::BK_ERR_IO, format!("{}: {e}", path.display())))?;
        Ok(BK_OK)
    })
}
