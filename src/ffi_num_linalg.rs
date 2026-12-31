//! The C API of `num::linalg` (`bk_linalg_*`) and `num::fft` (`bk_fft_*`), with matrix products, convolution and correlation of arrays. (0.39)
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{invalid, out, put};
use crate::ffi_ecs::add;
use crate::ffi_num::{array, give, nrun, size, sizes, BkArray, ARRAYS};
use crate::num::fft::{self, Method, Mode};
use crate::num::linalg::{self, Norm};
use crate::num::{AnyArray, Array, DType, NumError};
use crate::BK_OK;

/// `bk_linalg_norm`'s `which`: the square root of the sum of all squares, for an array of any shape.
pub const BK_NORM_LENGTH: u32 = 0;
/// The largest sum of the sizes in a column.
pub const BK_NORM_COLUMNS: u32 = 1;
/// The largest sum of the sizes in a row.
pub const BK_NORM_ROWS: u32 = 2;
/// The largest singular value.
pub const BK_NORM_STRETCH: u32 = 3;

/// `kind` of `bk_fft_axis` and `bk_fft_axes`: the Fourier transform.
pub const BK_FFT_FORWARD: u32 = 0;
/// The way back from `BK_FFT_FORWARD`.
pub const BK_FFT_BACK: u32 = 1;
/// The transform of real numbers, without the half that mirrors the other.
pub const BK_FFT_REAL: u32 = 2;
/// The way back from `BK_FFT_REAL`, to real numbers.
pub const BK_FFT_REAL_BACK: u32 = 3;

/// `mode` of `bk_array_convolve` and `bk_array_correlate`: every place at which the two overlap.
pub const BK_CONVOLVE_FULL: u32 = 0;
/// The middle of that, as large as the first array.
pub const BK_CONVOLVE_SAME: u32 = 1;
/// Only where one array lies wholly within the other.
pub const BK_CONVOLVE_VALID: u32 = 2;

/// Runs `$e` with the array inside as one of the four types that linear algebra works with: whole numbers and booleans become `f64`.
macro_rules! linear {
    ($a:expr, $x:ident => $e:expr) => {
        match $a {
            AnyArray::F32($x) => $e,
            AnyArray::F64($x) => $e,
            AnyArray::C64($x) => $e,
            AnyArray::C128($x) => $e,
            other => {
                let $x = &other.cast::<f64>()?;
                $e
            }
        }
    };
}

/// The same for two arrays, in the type that has the numbers of both.
macro_rules! linear_two {
    ($a:expr, $b:expr, $x:ident, $y:ident => $e:expr) => {{
        let (a, b) = both($a, $b)?;
        match (&a, &b) {
            (AnyArray::F32($x), AnyArray::F32($y)) => $e,
            (AnyArray::C64($x), AnyArray::C64($y)) => $e,
            (AnyArray::C128($x), AnyArray::C128($y)) => $e,
            _ => {
                let ($x, $y) = (&a.cast::<f64>()?, &b.cast::<f64>()?);
                $e
            }
        }
    }};
}

/// Two arrays in the type of linear algebra that has the numbers of both.
fn both(a: &AnyArray, b: &AnyArray) -> Result<(AnyArray, AnyArray), NumError> {
    let to = match crate::num::common(a.dtype(), b.dtype()) {
        d @ (DType::F32 | DType::C64 | DType::C128) => d,
        _ => DType::F64,
    };
    Ok((a.cast_to(to)?, b.cast_to(to)?))
}

/// Runs `$e` with two arrays of one type, any but `bool`.
macro_rules! same_numbers {
    ($a:expr, $b:expr, $x:ident, $y:ident => $e:expr) => {{
        let to = crate::num::common($a.dtype(), $b.dtype());
        let (a, b) = ($a.cast_to(to)?, $b.cast_to(to)?);
        same_numbers!(@ a, b, $x, $y => $e, I8 I16 I32 I64 U8 U16 U32 U64 F32 F64 C64 C128)
    }};
    (@ $a:expr, $b:expr, $x:ident, $y:ident => $e:expr, $($k:ident)*) => {
        match (&$a, &$b) {
            $((AnyArray::$k($x), AnyArray::$k($y)) => $e,)*
            _ => Err(NumError::invalid("this takes numbers, not booleans")),
        }
    };
}

/// As `give`, for what only the library's own errors can come from.
fn made(a: *const BkArray, o: *mut *mut BkArray, f: impl FnOnce(&AnyArray) -> Result<AnyArray, NumError>) -> i32 {
    give(o, || f(&array(a)?).map_err(NumError::fail))
}

fn made_of_two(
    a: *const BkArray,
    b: *const BkArray,
    o: *mut *mut BkArray,
    f: impl FnOnce(&AnyArray, &AnyArray) -> Result<AnyArray, NumError>,
) -> i32 {
    give(o, || f(&array(a)?, &array(b)?).map_err(NumError::fail))
}

/// Gives the handles of several new arrays; a null pointer: not wanted.
pub(crate) fn give_all<const N: usize>(to: [*mut *mut BkArray; N], all: [AnyArray; N]) {
    for (o, a) in to.into_iter().zip(all) {
        if !o.is_null() {
            put(o, add(&ARRAYS, a) as *mut BkArray);
        }
    }
}

fn cut_of(p: *const f64) -> Option<f64> {
    // SAFETY: the caller promises a null or readable pointer.
    unsafe { p.as_ref() }.copied()
}

// ------------------------------------------------------------------ products

/// The matrix product: each row of `a` times each column of `b`, summed up. A list counts as one row in `a` and as one column in `b`, and that axis is
/// not in the result; two lists give one number. With more than two axes the last two are matrices, and the others are matched as in `bk_array_binary`.
#[no_mangle]
pub unsafe extern "C" fn bk_array_matmul(a: *const BkArray, b: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    made_of_two(a, b, out_array, |a, b| same_numbers!(a, b, x, y => Ok(x.matmul(y)?.into())))
}

/// The product of each element of `a` with each of `b`: a table with a row for each element of `a`.
#[no_mangle]
pub unsafe extern "C" fn bk_array_outer(a: *const BkArray, b: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    made_of_two(a, b, out_array, |a, b| same_numbers!(a, b, x, y => Ok(x.outer(y)?.into())))
}

/// The sum of the numbers from the top left to the bottom right of a matrix, as an array of no dimensions.
#[no_mangle]
pub unsafe extern "C" fn bk_array_trace(a: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    made(a, out_array, |a| same_numbers!(a, a, x, _y => Ok(Array::scalar(x.trace()?).into())))
}

/// A square matrix times itself, `n` times over; for an `n` of 0 ones on the diagonal.
#[no_mangle]
pub unsafe extern "C" fn bk_array_matrix_power(a: *const BkArray, n: u32, out_array: *mut *mut BkArray) -> i32 {
    made(a, out_array, |a| same_numbers!(a, a, x, _y => Ok(x.matrix_power(n)?.into())))
}

// ------------------------------------------------------------------ linear algebra

/// The solution of `A x = b`, for a list `b` or for each column of a matrix. A matrix that is singular, or so nearly that its last digits decide what the
/// solution is, is `BK_ERR_INVALID`; `bk_linalg_lstsq` solves those too, in its way. As in all of `bk_linalg_*`, whole numbers and booleans count as
/// `BK_DTYPE_F64`, and the result has the type of the numbers.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_solve(a: *const BkArray, b: *const BkArray, out_x: *mut *mut BkArray) -> i32 {
    made_of_two(a, b, out_x, |a, b| linear_two!(a, b, x, y => Ok(linalg::solve(x, y)?.into())))
}

/// The inverse of a square matrix; `BK_ERR_INVALID` if it has none.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_inv(a: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    made(a, out_array, |a| linear!(a, x => Ok(linalg::inv(x)?.into())))
}

/// The determinant of a square matrix, as an array of no dimensions: infinite if it is too large for the type, and 0 if it is too small.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_det(a: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    made(a, out_array, |a| linear!(a, x => Ok(Array::scalar(linalg::det(x)?).into())))
}

/// The determinant as its sign, an array of no dimensions (for complex numbers, a number at distance 1 from 0), and the natural logarithm of its size, which
/// stay in range for matrices of any size. For a determinant of 0 they are 0 and minus infinity.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_ln_det(a: *const BkArray, out_sign: *mut *mut BkArray, out_ln: *mut f64) -> i32 {
    nrun(|| {
        let ln = out(out_ln, "the logarithm")?;
        let one = |a: &AnyArray| -> Result<(AnyArray, f64), NumError> {
            linear!(a, x => { let (sign, ln) = linalg::lu(x)?.ln_det(); Ok((Array::scalar(sign).into(), ln)) })
        };
        let (sign, value) = one(&array(a)?).map_err(NumError::fail)?;
        give_all([out_sign], [sign]);
        *ln = value;
        Ok(BK_OK)
    })
}

/// Takes a square matrix apart into triangles: row `i` of `L U` is row `order[i]` of `a`. `L` has ones on its diagonal; `order` is a list of `BK_DTYPE_I64`.
/// This works for singular matrices too. Here, as wherever a call makes several arrays, a null pointer is one that is not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_lu(
    a: *const BkArray,
    out_order: *mut *mut BkArray,
    out_lower: *mut *mut BkArray,
    out_upper: *mut *mut BkArray,
) -> i32 {
    several(a, [out_order, out_lower, out_upper], |a| {
        linear!(a, x => {
            let lu = linalg::lu(x)?;
            Ok([Array::from(lu.order()).into(), lu.lower()?.into(), lu.upper()?.into()])
        })
    })
}

/// Several arrays from one.
fn several<const N: usize>(
    a: *const BkArray,
    to: [*mut *mut BkArray; N],
    f: impl FnOnce(&AnyArray) -> Result<[AnyArray; N], NumError>,
) -> i32 {
    nrun(|| {
        let all = f(&array(a)?).map_err(NumError::fail)?;
        give_all(to, all);
        Ok(BK_OK)
    })
}

/// The lower triangle `L` in `A = L Lᴴ`, for a symmetric (or Hermitian) matrix whose eigenvalues are all above 0; `BK_ERR_INVALID` if they are not. Reads
/// only the lower triangle.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_cholesky(a: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    made(a, out_array, |a| linear!(a, x => Ok(linalg::cholesky(x)?.into())))
}

/// `A = Q R`: `Q` with columns of length 1 at right angles to each other, and `R` an upper triangle. `Q` has as many columns as the smaller side of
/// the matrix, or with `full` not 0 as many as it has rows.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_qr(
    a: *const BkArray,
    full: i32,
    out_q: *mut *mut BkArray,
    out_r: *mut *mut BkArray,
) -> i32 {
    several(
        a,
        [out_q, out_r],
        |a| linear!(a, x => { let (q, r) = linalg::qr(x, full != 0)?; Ok([q.into(), r.into()]) }),
    )
}

/// The singular value decomposition of any matrix, `A = U S Vᴴ`: `s` is the list of singular values, largest first. With `full` not 0, `U` and `Vᴴ` are
/// square; else they have a column and a row for each singular value.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_svd(
    a: *const BkArray,
    full: i32,
    out_u: *mut *mut BkArray,
    out_s: *mut *mut BkArray,
    out_vt: *mut *mut BkArray,
) -> i32 {
    several(
        a,
        [out_u, out_s, out_vt],
        |a| linear!(a, x => { let d = linalg::svd(x, full != 0)?; Ok([d.u.into(), d.s.into(), d.vt.into()]) }),
    )
}

/// The singular values alone, largest first, which takes less time.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_svdvals(a: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    made(a, out_array, |a| linear!(a, x => Ok(linalg::svdvals(x)?.into())))
}

/// How many rows (or columns) of a matrix are independent of each other: how many singular values are above `cut` times the largest. A null `cut` is NumPy's
/// choice: the type's precision times the longer side.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_rank(a: *const BkArray, cut: *const f64, out_rank: *mut usize) -> i32 {
    nrun(|| {
        let o = out(out_rank, "the rank")?;
        let f = |a: &AnyArray| linear!(a, x => linalg::rank(x, cut_of(cut)));
        *o = f(&array(a)?).map_err(NumError::fail)?;
        Ok(BK_OK)
    })
}

/// The condition number: the largest singular value divided by the smallest, infinite for a singular matrix.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_cond(a: *const BkArray, out_cond: *mut f64) -> i32 {
    nrun(|| {
        let o = out(out_cond, "the condition number")?;
        let f = |a: &AnyArray| linear!(a, x => linalg::cond(x));
        *o = f(&array(a)?).map_err(NumError::fail)?;
        Ok(BK_OK)
    })
}

/// The `x` for which `A x` is nearest to `b` (least squares); if more than one is, the shortest. For a list `b` or for each column of a matrix. `residuals`
/// has the sum of the squares of what is left for each column, `s` the singular values of the matrix, and `*out_rank` says how many of them were taken as
/// more than 0. `cut` is as in `bk_linalg_rank`.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_lstsq(
    a: *const BkArray,
    b: *const BkArray,
    cut: *const f64,
    out_x: *mut *mut BkArray,
    out_residuals: *mut *mut BkArray,
    out_s: *mut *mut BkArray,
    out_rank: *mut usize,
) -> i32 {
    nrun(|| {
        let f = |a: &AnyArray, b: &AnyArray| -> Result<([AnyArray; 3], usize), NumError> {
            linear_two!(a, b, x, y => {
                let l = linalg::lstsq(x, y, cut_of(cut))?;
                Ok(([l.x.into(), l.residuals.into(), l.s.into()], l.rank))
            })
        };
        let (all, rank) = f(&array(a)?, &array(b)?).map_err(NumError::fail)?;
        give_all([out_x, out_residuals, out_s], all);
        put(out_rank, rank);
        Ok(BK_OK)
    })
}

/// The pseudo-inverse of any matrix (Moore and Penrose's). `cut` is as in `bk_linalg_rank`.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_pinv(a: *const BkArray, cut: *const f64, out_array: *mut *mut BkArray) -> i32 {
    made(a, out_array, |a| linear!(a, x => Ok(linalg::pinv(x, cut_of(cut))?.into())))
}

/// The eigenvalues of a symmetric (or Hermitian) matrix, smallest first, and a column of length 1 for each in `vectors`, at right angles to each
/// other. Reads only the lower triangle.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_eigh(
    a: *const BkArray,
    out_values: *mut *mut BkArray,
    out_vectors: *mut *mut BkArray,
) -> i32 {
    several(
        a,
        [out_values, out_vectors],
        |a| linear!(a, x => { let (w, v) = linalg::eigh(x)?; Ok([w.into(), v.into()]) }),
    )
}

/// The eigenvalues alone of a symmetric (or Hermitian) matrix, smallest first.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_eigvalsh(a: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    made(a, out_array, |a| linear!(a, x => Ok(linalg::eigvalsh(x)?.into())))
}

/// The eigenvalues of any square matrix, in no order, and a column of length 1 for each in `vectors`. Both are complex numbers, those of real matrices too.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_eig(
    a: *const BkArray,
    out_values: *mut *mut BkArray,
    out_vectors: *mut *mut BkArray,
) -> i32 {
    several(
        a,
        [out_values, out_vectors],
        |a| linear!(a, x => { let (w, v) = linalg::eig(x)?; Ok([w.into(), v.into()]) }),
    )
}

/// The eigenvalues alone of any square matrix, in no order.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_eigvals(a: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    made(a, out_array, |a| linear!(a, x => Ok(linalg::eigvals(x)?.into())))
}

/// The size of an array: `which` is a `BK_NORM_*`; all but `BK_NORM_LENGTH` are for matrices.
#[no_mangle]
pub unsafe extern "C" fn bk_linalg_norm(a: *const BkArray, which: u32, out_norm: *mut f64) -> i32 {
    nrun(|| {
        let o = out(out_norm, "the size")?;
        let which = match which {
            BK_NORM_LENGTH => Norm::Length,
            BK_NORM_COLUMNS => Norm::Columns,
            BK_NORM_ROWS => Norm::Rows,
            BK_NORM_STRETCH => Norm::Stretch,
            n => return Err(invalid(format!("{n} is no BK_NORM_*"))),
        };
        let f = |a: &AnyArray| linear!(a, x => linalg::norm(x, which));
        *o = f(&array(a)?).map_err(NumError::fail)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ Fourier transforms

/// The transform of an array of real numbers, as `$e`; an error for complex ones.
macro_rules! real_line {
    ($a:expr, $x:ident => $e:expr) => {
        match $a {
            AnyArray::F32($x) => $e,
            AnyArray::C64(_) | AnyArray::C128(_) => {
                Err(NumError::invalid("a transform of real numbers, and these are complex"))
            }
            other => {
                let $x = &other.cast::<f64>()?;
                $e
            }
        }
    };
}

/// A Fourier transform along an axis; `kind` is a `BK_FFT_*`. The transform's result `k` is `sum(x[j] * exp(-2 pi i j k / n))`; the way back has the other sign
/// and divides by `n`. Of each line the first `n` numbers are taken, or zeros are added at its end; 0: as many as there are, or for
/// `BK_FFT_REAL_BACK`, where `n` is the length of the result, `2 (m - 1)`. `BK_DTYPE_F32` and `_C64` stay that exact, and all other types are worked out
/// with `BK_DTYPE_F64`.
#[no_mangle]
pub unsafe extern "C" fn bk_fft_axis(
    kind: u32,
    a: *const BkArray,
    n: usize,
    axis: i64,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let (n, axis) = ((n > 0).then_some(n), size(axis));
        let f = |a: &AnyArray| match kind {
            BK_FFT_FORWARD => linear!(a, x => Ok(fft::fft(x, n, axis)?.into())),
            BK_FFT_BACK => linear!(a, x => Ok(fft::ifft(x, n, axis)?.into())),
            BK_FFT_REAL => real_line!(a, x => Ok(fft::rfft(x, n, axis)?.into())),
            BK_FFT_REAL_BACK => linear!(a, x => Ok(fft::irfft(x, n, axis)?.into())),
            _ => Err(no_transform(kind)),
        };
        f(&array(a)?).map_err(NumError::fail)
    })
}

fn no_transform(kind: u32) -> NumError {
    NumError::invalid(format!("{kind} is no transform (a BK_FFT_*)"))
}

/// A list of axes, or all of them.
fn axes_of(axes: *const i64, n: usize) -> Result<Option<Vec<isize>>, i32> {
    Ok(if axes.is_null() { None } else { Some(sizes(axes, n, "axes")?) })
}

/// A Fourier transform along `n_axes` axes, one after the other. `axes` null: all of them, or the last `n_axes` if there is a `shape`. `shape` has the
/// length for each axis, as `n` in `bk_fft_axis`; null: the array's own.
#[no_mangle]
pub unsafe extern "C" fn bk_fft_axes(
    kind: u32,
    a: *const BkArray,
    shape: *const usize,
    axes: *const i64,
    n_axes: usize,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let shape = if shape.is_null() { None } else { Some(crate::ffi_ecs::slice(shape, n_axes, "shape")?) };
        let axes = axes_of(axes, n_axes)?;
        let axes = axes.as_deref();
        let f = |a: &AnyArray| match kind {
            BK_FFT_FORWARD => linear!(a, x => Ok(fft::fftn(x, shape, axes)?.into())),
            BK_FFT_BACK => linear!(a, x => Ok(fft::ifftn(x, shape, axes)?.into())),
            BK_FFT_REAL => real_line!(a, x => Ok(fft::rfftn(x, shape, axes)?.into())),
            BK_FFT_REAL_BACK => linear!(a, x => Ok(fft::irfftn(x, shape, axes)?.into())),
            _ => Err(no_transform(kind)),
        };
        f(&array(a)?).map_err(NumError::fail)
    })
}

/// The frequency of each result of a transform of `n` samples that are `spacing` apart: from 0 up, then the negative ones from the lowest up. With `real`
/// not 0, those of `BK_FFT_REAL`, which has no negative ones.
#[no_mangle]
pub unsafe extern "C" fn bk_fft_freq(n: usize, spacing: f64, real: i32, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || {
        let f = if real != 0 { fft::rfftfreq(n, spacing) } else { fft::fftfreq(n, spacing) };
        Ok(f.map_err(NumError::fail)?.into())
    })
}

/// Puts the frequency 0, which a transform has first, in the middle of `n_axes` axes (null: of all). With `back` not 0, the way back from that.
#[no_mangle]
pub unsafe extern "C" fn bk_fft_shift(
    a: *const BkArray,
    axes: *const i64,
    n_axes: usize,
    back: i32,
    out_array: *mut *mut BkArray,
) -> i32 {
    macro_rules! shifted {
        ($a:expr, $axes:expr, $($k:ident)*) => {
            match $a {
                $(AnyArray::$k(x) => {
                    if back != 0 { fft::ifftshift(x, $axes) } else { fft::fftshift(x, $axes) }.map(AnyArray::from)
                })*
            }
        };
    }
    give(out_array, || {
        let axes = axes_of(axes, n_axes)?;
        let a = array(a)?;
        shifted!(&a, axes.as_deref(), Bool I8 I16 I32 I64 U8 U16 U32 U64 F32 F64 C64 C128).map_err(NumError::fail)
    })
}

/// A length of `n` or a little more that transforms quickly.
#[no_mangle]
pub extern "C" fn bk_fft_fast_length(n: usize) -> usize {
    fft::fast_length(n)
}

fn mode_of(mode: u32) -> Result<Mode, NumError> {
    Ok(match mode {
        BK_CONVOLVE_FULL => Mode::Full,
        BK_CONVOLVE_SAME => Mode::Same,
        BK_CONVOLVE_VALID => Mode::Valid,
        n => return Err(NumError::invalid(format!("{n} is no BK_CONVOLVE_*"))),
    })
}

/// The convolution of two arrays with as many axes: result `k` is the sum of `a[j] * b[k - j]`. `mode` is a `BK_CONVOLVE_*`. Large ones go through
/// Fourier transforms, which is still exact for whole numbers. A whole number that does not fit its type is `BK_ERR_LIMIT`.
#[no_mangle]
pub unsafe extern "C" fn bk_array_convolve(
    a: *const BkArray,
    b: *const BkArray,
    mode: u32,
    out_array: *mut *mut BkArray,
) -> i32 {
    made_of_two(a, b, out_array, |a, b| {
        let mode = mode_of(mode)?;
        same_numbers!(a, b, x, y => Ok(fft::convolve_with(x, y, mode, Method::Auto)?.into()))
    })
}

/// How alike two arrays are at each place of `b` along `a`: result `k` is the sum of `a[j + k] * b[j]` (for complex numbers, with `b`'s conjugates), from the
/// first `k` at which they overlap. The rest is as in `bk_array_convolve`.
#[no_mangle]
pub unsafe extern "C" fn bk_array_correlate(
    a: *const BkArray,
    b: *const BkArray,
    mode: u32,
    out_array: *mut *mut BkArray,
) -> i32 {
    made_of_two(a, b, out_array, |a, b| {
        let mode = mode_of(mode)?;
        same_numbers!(a, b, x, y => Ok(fft::correlate_with(x, y, mode, Method::Auto)?.into()))
    })
}
