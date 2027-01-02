//! The C API of `num::sparse` (0.40): matrices that are nearly all 0 (`bk_sparse_*`), the solvers that go step by step, and the triangles of a matrix (`bk_sparse_factors_*`).
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{invalid, lock, out, put};
use crate::ffi_ecs::{add, find, slice, table, Table};
use crate::ffi_handle::give_bytes;
use crate::ffi_imaging::{free_keep, input, path_arg};
use crate::ffi_num::{array, arrays, give, limits, nrun, size, BkArray, ARRAYS};
use crate::ffi_num_linalg::give_all;
use crate::num::linalg::Linear;
use crate::num::sparse::{self, Cholesky, Help, Lu, Solved, Sparse, Steps};
use crate::num::{common, AnyArray, Array, Complex, DType, NumError};
use crate::BK_OK;
use std::os::raw::c_char;
use std::sync::{Arc, Mutex};

/// `BkSteps.help`: the diagonal of the matrix, which costs next to nothing and evens out rows of different sizes.
pub const BK_HELP_DIAGONAL: u32 = 0;
/// No help.
pub const BK_HELP_NOTHING: u32 = 1;
/// Triangles that are stored only where the matrix is ("incomplete LU"): each step takes about twice as long, and there are often a third as many.
/// Not for `bk_sparse_least_squares`.
pub const BK_HELP_INCOMPLETE: u32 = 2;

/// A matrix that is nearly all 0, of which only the other numbers are kept. It does not change once it is made, so threads can share it. Free with `bk_sparse_free`.
#[allow(dead_code)]
pub struct BkSparse {
    _private: [u8; 0],
}

/// The triangles of a sparse matrix, which solve its equations for one right side after another. Free with `bk_sparse_factors_free`.
#[allow(dead_code)]
pub struct BkSparseFactors {
    _private: [u8; 0],
}

/// What `bk_sparse_info` says.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkSparseInfo {
    /// The type of the numbers: `BK_DTYPE_F32`, `_F64`, `_C64` or `_C128`.
    pub dtype: u32,
    /// How many rows there are.
    pub rows: usize,
    /// How many columns.
    pub columns: usize,
    /// How many numbers are stored.
    pub stored: usize,
}

/// How far a solver goes, and how. All zeros is the usual way.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkSteps {
    /// It ends when `b - A x` is no longer than this part of `b`; 0 stands for 1e-10.
    pub tolerance: f64,
    /// After so many steps it gives up; 0 stands for ten for each unknown, and at least 1,000.
    pub most: usize,
    /// A `BK_HELP_*`.
    pub help: u32,
    /// For `bk_sparse_gmres` only: it begins anew after so many steps, each of which keeps a vector; 0 stands for 50.
    pub restart: usize,
}

/// How a solver got there.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkSolved {
    /// How many steps it took.
    pub steps: usize,
    /// How long `b - A x` is, as a part of the length of `b`, worked out from the answer.
    pub residual: f64,
}

/// A matrix of one of the four types that equations are solved in.
enum Any {
    F32(Sparse<f32>),
    F64(Sparse<f64>),
    C64(Sparse<Complex<f32>>),
    C128(Sparse<Complex<f64>>),
}

enum Factors {
    F32(Triangles<f32>),
    F64(Triangles<f64>),
    C64(Triangles<Complex<f32>>),
    C128(Triangles<Complex<f64>>),
}

enum Triangles<T: Linear> {
    One(Cholesky<T>),
    Two(Box<Lu<T>>),
}

// (behind an `Arc`, so that no lock is held while something long is worked out, and a matrix can stand on both sides)
static MATRICES: Mutex<Option<Table<Arc<Any>>>> = Mutex::new(None);
static FACTORS: Mutex<Option<Table<Arc<Factors>>>> = Mutex::new(None);

/// Runs `$e` with what is inside, whatever its type; with `=> $of`, puts the result into the same case of that type.
macro_rules! inside {
    ($kind:ident, $a:expr, $x:ident => $e:expr) => {
        match $a {
            $kind::F32($x) => $e,
            $kind::F64($x) => $e,
            $kind::C64($x) => $e,
            $kind::C128($x) => $e,
        }
    };
    ($kind:ident, $a:expr, $x:ident => $of:ident $e:expr) => {
        match $a {
            $kind::F32($x) => $of::F32($e),
            $kind::F64($x) => $of::F64($e),
            $kind::C64($x) => $of::C64($e),
            $kind::C128($x) => $of::C128($e),
        }
    };
}

/// Runs `$e` with a matrix and an array in the type that has the numbers of both.
macro_rules! with_array {
    ($a:expr, $b:expr, $x:ident, $y:ident => $e:expr) => {{
        let to = four(common($a.dtype(), $b.dtype()));
        let a = $a.cast(to)?;
        inside!(Any, &*a, $x => {
            let $y = &$b.cast()?;
            $e
        })
    }};
}

/// Runs `$e` with two matrices in the type that has the numbers of both.
macro_rules! two {
    ($a:expr, $b:expr, $x:ident, $y:ident => $e:expr) => {{
        let to = four(common($a.dtype(), $b.dtype()));
        let (a, b) = ($a.cast(to)?, $b.cast(to)?);
        match (&*a, &*b) {
            (Any::F32($x), Any::F32($y)) => Ok(Any::F32($e)),
            (Any::F64($x), Any::F64($y)) => Ok(Any::F64($e)),
            (Any::C64($x), Any::C64($y)) => Ok(Any::C64($e)),
            (Any::C128($x), Any::C128($y)) => Ok(Any::C128($e)),
            _ => Err(NumError::invalid("matrices of two types")), // (they were cast to one)
        }
    }};
}

/// Runs `$e` with the array inside in one of the four types, and puts the result into that case.
macro_rules! of_array {
    ($a:expr, $x:ident => $e:expr) => {
        match $a {
            AnyArray::F32($x) => Any::F32($e),
            AnyArray::C64($x) => Any::C64($e),
            AnyArray::C128($x) => Any::C128($e),
            other => {
                let $x = &other.cast::<f64>()?;
                Any::F64($e)
            }
        }
    };
}

/// The type for the numbers of another.
fn four(d: DType) -> DType {
    match d {
        DType::F32 | DType::C64 | DType::C128 => d,
        _ => DType::F64,
    }
}

impl Any {
    fn dtype(&self) -> DType {
        match self {
            Any::F32(_) => DType::F32,
            Any::F64(_) => DType::F64,
            Any::C64(_) => DType::C64,
            Any::C128(_) => DType::C128,
        }
    }

    fn to(&self, d: DType) -> Result<Any, NumError> {
        Ok(match d {
            DType::F32 => Any::F32(inside!(Any, self, x => x.cast()?)),
            DType::C64 => Any::C64(inside!(Any, self, x => x.cast()?)),
            DType::C128 => Any::C128(inside!(Any, self, x => x.cast()?)),
            _ => Any::F64(inside!(Any, self, x => x.cast()?)),
        })
    }
}

/// The matrix in a type, which is itself if it is of that.
trait Cast {
    fn cast(&self, d: DType) -> Result<Arc<Any>, NumError>;
}

impl Cast for Arc<Any> {
    fn cast(&self, d: DType) -> Result<Arc<Any>, NumError> {
        Ok(if self.dtype() == d { self.clone() } else { Arc::new(self.to(d)?) })
    }
}

fn matrix(a: *const BkSparse) -> Result<Arc<Any>, i32> {
    Ok(lock(&*find(&MATRICES, a as usize, "sparse matrix")?).clone())
}

fn factors(f: *const BkSparseFactors) -> Result<Arc<Factors>, i32> {
    Ok(lock(&*find(&FACTORS, f as usize, "sparse factors")?).clone())
}

/// Makes a matrix and gives its handle.
fn made(o: *mut *mut BkSparse, f: impl FnOnce() -> Result<Result<Any, NumError>, i32>) -> i32 {
    nrun(|| {
        let o = out(o, "the new matrix")?;
        let a = f()?.map_err(NumError::fail)?;
        *o = add(&MATRICES, Arc::new(a)) as *mut BkSparse;
        Ok(BK_OK)
    })
}

/// A list of places: whole numbers from 0.
fn places(a: *const BkArray, what: &str) -> Result<Vec<usize>, i32> {
    let a = array(a)?;
    if a.ndim() != 1 || !(a.dtype().is_integer() || a.is_empty()) {
        return Err(invalid(format!("the {what} are not a list of whole numbers")));
    }
    let a = a.cast::<i64>().map_err(NumError::fail)?;
    let mut all = Vec::new();
    all.try_reserve(a.len()).map_err(|_| NumError::fail(no_memory()))?;
    for k in a.iter() {
        all.push(usize::try_from(k).map_err(|_| invalid(format!("there is {k} among the {what}")))?);
    }
    Ok(all)
}

fn no_memory() -> NumError {
    NumError::new(crate::ErrorKind::Limit, "there is no memory for so many numbers")
}

/// Places as an array that C gets.
fn whole(all: impl ExactSizeIterator<Item = i64>) -> Result<AnyArray, NumError> {
    let mut v = Vec::new();
    v.try_reserve(all.len()).map_err(|_| no_memory())?;
    v.extend(all);
    Ok(Array::from(v).into())
}

// ------------------------------------------------------------------ making them

/// A matrix of `rows` times `columns` from triplets: number `k` of `values` is in row `i[k]` and column `j[k]`, lists of whole numbers from 0, in any order. Numbers for the
/// same place are added up. Whole numbers become `double`s, here and everywhere else with sparse matrices.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_from_triplets(
    rows: usize,
    columns: usize,
    i: *const BkArray,
    j: *const BkArray,
    values: *const BkArray,
    out_matrix: *mut *mut BkSparse,
) -> i32 {
    made(out_matrix, || {
        let (i, j, v) = (places(i, "rows")?, places(j, "columns")?, array(values)?);
        Ok((|| {
            if i.len() != j.len() || v.ndim() != 1 || v.len() != i.len() {
                let m = format!(
                    "{} rows, {} columns and values of shape {:?} do not go together",
                    i.len(),
                    j.len(),
                    v.shape()
                );
                return Err(NumError::invalid(m));
            }
            let at = i.iter().copied().zip(j.iter().copied());
            Ok(
                of_array!(&v, v => Sparse::from_triplets([rows, columns], at.zip(v.iter()).map(|((i, j), x)| (i, j, x)))?),
            )
        })())
    })
}

/// A matrix from its parts, as `bk_sparse_parts` gives them: row `i` is what lies from `starts[i]` to `starts[i + 1]` in the other two ("compressed sparse rows").
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_from_parts(
    rows: usize,
    columns: usize,
    starts: *const BkArray,
    places: *const BkArray,
    values: *const BkArray,
    out_matrix: *mut *mut BkSparse,
) -> i32 {
    made(out_matrix, || {
        let (starts, at, v) = (self::places(starts, "starts")?, self::places(places, "columns")?, array(values)?);
        if v.ndim() != 1 {
            return Err(invalid(format!("the values have the shape {:?}, and are to be a list", v.shape())));
        }
        if let Some(j) = at.iter().find(|&&j| j >= columns || u32::try_from(j).is_err()) {
            return Err(invalid(format!("there is no column {j} in a matrix of {rows} x {columns}")));
        }
        let at: Vec<u32> = at.into_iter().map(|j| j as u32).collect();
        Ok((|| Ok(of_array!(&v, v => Sparse::from_parts([rows, columns], starts, at, v.to_vec())?)))())
    })
}

/// A matrix from `n` diagonals: number 0 begins at the top left, 1 a column to the right of that, -1 a row below it. Each has as many numbers as that diagonal has places, or
/// one number for all of them.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_from_diagonals(
    rows: usize,
    columns: usize,
    which: *const i64,
    diagonals: *const *const BkArray,
    n: usize,
    out_matrix: *mut *mut BkSparse,
) -> i32 {
    made(out_matrix, || {
        let (which, all) = (slice(which, n, "numbers of the diagonals")?, arrays(diagonals, n)?);
        fn of<T: Linear>(shape: [usize; 2], which: &[i64], all: &[AnyArray]) -> Result<Sparse<T>, NumError> {
            let all = all.iter().map(|a| a.cast::<T>()).collect::<Result<Vec<_>, _>>()?;
            let all: Vec<_> = which.iter().map(|&k| size(k)).zip(&all).collect();
            Sparse::from_diagonals(shape, &all)
        }
        let to = all.iter().map(AnyArray::dtype).reduce(common).map_or(DType::F64, four);
        let shape = [rows, columns];
        Ok((|| {
            Ok(match to {
                DType::F32 => Any::F32(of(shape, which, &all)?),
                DType::C64 => Any::C64(of(shape, which, &all)?),
                DType::C128 => Any::C128(of(shape, which, &all)?),
                _ => Any::F64(of(shape, which, &all)?),
            })
        })())
    })
}

/// A matrix put together from others, `high` rows of `wide` blocks, one row after the other. A null handle is a block of zeros; each row and column of blocks needs one that is
/// there, to know its size.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_from_blocks(
    blocks: *const *const BkSparse,
    high: usize,
    wide: usize,
    out_matrix: *mut *mut BkSparse,
) -> i32 {
    made(out_matrix, || {
        let n = high.checked_mul(wide).filter(|n| *n > 0).ok_or_else(|| invalid(format!("{high} x {wide} blocks")))?;
        let all = slice(blocks, n, "list of blocks")?
            .iter()
            .map(|&b| if b.is_null() { Ok(None) } else { matrix(b).map(Some) })
            .collect::<Result<Vec<_>, i32>>()?;
        let to = all.iter().flatten().map(|b| b.dtype()).reduce(common).map_or(DType::F64, four);
        macro_rules! of {
            ($all:ident, $k:ident) => {{
                let rows: Vec<Vec<_>> = $all
                    .chunks(wide)
                    .map(|r| {
                        r.iter().map(|b| if let Some(Any::$k(b)) = b.as_deref() { Some(b) } else { None }).collect()
                    })
                    .collect();
                Any::$k(Sparse::from_blocks(&rows.iter().map(|r| &r[..]).collect::<Vec<_>>())?)
            }};
        }
        Ok((|| {
            let all = all.iter().map(|b| b.as_ref().map(|b| b.cast(to)).transpose()).collect::<Result<Vec<_>, _>>()?;
            Ok(match to {
                DType::F32 => of!(all, F32),
                DType::C64 => of!(all, C64),
                DType::C128 => of!(all, C128),
                _ => of!(all, F64),
            })
        })())
    })
}

/// The numbers of a full matrix that are not 0.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_from_array(a: *const BkArray, out_matrix: *mut *mut BkSparse) -> i32 {
    made(out_matrix, || {
        let a = array(a)?;
        Ok((|| Ok(of_array!(&a, x => Sparse::from_array(x)?)))())
    })
}

/// The matrix in full.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_to_array(a: *const BkSparse, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || {
        let a = matrix(a)?;
        inside!(Any, &*a, x => x.to_array().map(Into::into)).map_err(NumError::fail)
    })
}

/// Frees a matrix. Null is fine.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_free(a: *mut BkSparse) -> i32 {
    if a.is_null() {
        return BK_OK;
    }
    free_keep(&MATRICES, a as usize, "sparse matrix")
}

/// How many handles of sparse matrices and their factors are not freed yet.
#[no_mangle]
pub extern "C" fn bk_sparse_live_handles() -> usize {
    table(&MATRICES, |t| t.len()) + table(&FACTORS, |t| t.len())
}

// ------------------------------------------------------------------ what is in them

/// The type and the sizes of a matrix.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_info(a: *const BkSparse, out_info: *mut BkSparseInfo) -> i32 {
    nrun(|| {
        let (o, a) = (out(out_info, "the sizes")?, matrix(a)?);
        let ([rows, columns], stored) = inside!(Any, &*a, x => (x.shape(), x.stored()));
        *o = BkSparseInfo { dtype: a.dtype() as u32, rows, columns, stored };
        Ok(BK_OK)
    })
}

/// The parts of a matrix: where each row begins in the other two, and where the last one ends (`rows + 1` numbers); the column of each number, from left to right in each row; and
/// the numbers. A null pointer: not wanted. The first two are of `BK_DTYPE_I64`.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_parts(
    a: *const BkSparse,
    out_starts: *mut *mut BkArray,
    out_places: *mut *mut BkArray,
    out_values: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let a = matrix(a)?;
        let to = [out_starts, out_places, out_values];
        let part = |k: usize| -> Result<AnyArray, NumError> {
            inside!(Any, &*a, x => match k {
                0 => whole(x.starts().iter().map(|&s| s as i64)),
                1 => whole(x.columns().iter().map(|&j| i64::from(j))),
                _ => Ok(Array::from(x.values()).into()),
            })
        };
        let mut all = Vec::new();
        for (k, o) in to.iter().enumerate().filter(|(_, o)| !o.is_null()) {
            all.push((*o, part(k).map_err(NumError::fail)?));
        }
        all.into_iter().for_each(|(o, a)| put(o, add(&ARRAYS, a) as *mut BkArray));
        Ok(BK_OK)
    })
}

/// The number at a place, which is 0 where none is stored. `out_im` gets the imaginary part, 0 for real numbers (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_get(
    a: *const BkSparse,
    row: usize,
    column: usize,
    out_re: *mut f64,
    out_im: *mut f64,
) -> i32 {
    nrun(|| {
        let a = matrix(a)?;
        let [m, n] = inside!(Any, &*a, x => x.shape());
        let none = || invalid(format!("there is no row {row}, column {column} in a matrix of {m} x {n}"));
        let (re, im) = match &*a {
            Any::F32(x) => (f64::from(x.get(row, column).ok_or_else(none)?), 0.0),
            Any::F64(x) => (x.get(row, column).ok_or_else(none)?, 0.0),
            Any::C64(x) => x.get(row, column).map(|c| (f64::from(c.re), f64::from(c.im))).ok_or_else(none)?,
            Any::C128(x) => x.get(row, column).map(|c| (c.re, c.im)).ok_or_else(none)?,
        };
        put(out_re, re);
        put(out_im, im);
        Ok(BK_OK)
    })
}

/// The numbers from the top left down to the right, zeros too.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_diagonal(a: *const BkSparse, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || {
        let a = matrix(a)?;
        inside!(Any, &*a, x => x.diagonal().map(Into::into)).map_err(NumError::fail)
    })
}

// ------------------------------------------------------------------ others from them

/// The matrix in another type, one of the four of `BkSparseInfo`. From complex numbers to real ones, the imaginary parts are left out.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_cast(a: *const BkSparse, element_type: u32, out_matrix: *mut *mut BkSparse) -> i32 {
    made(out_matrix, || {
        let a = matrix(a)?;
        let to = [DType::F32, DType::F64, DType::C64, DType::C128].into_iter().find(|d| *d as u32 == element_type);
        let to = to.ok_or_else(|| invalid(format!("{element_type} is no type of a sparse matrix")))?;
        Ok(a.to(to))
    })
}

/// The matrix without the zeros that are stored in it, such as where a sum came to 0.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_prune(a: *const BkSparse, out_matrix: *mut *mut BkSparse) -> i32 {
    made(out_matrix, || {
        let a = matrix(a)?;
        Ok((|| Ok(inside!(Any, &*a, x => Any x.prune()?)))())
    })
}

/// Rows and columns changed over. (Complex numbers stay as they are.)
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_transpose(a: *const BkSparse, out_matrix: *mut *mut BkSparse) -> i32 {
    made(out_matrix, || {
        let a = matrix(a)?;
        Ok((|| Ok(inside!(Any, &*a, x => Any x.transpose()?)))())
    })
}

/// The sum of two matrices of one shape.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_add(a: *const BkSparse, b: *const BkSparse, out_matrix: *mut *mut BkSparse) -> i32 {
    made(out_matrix, || {
        let (a, b) = (matrix(a)?, matrix(b)?);
        Ok((|| two!(a, b, x, y => x.add(y)?))())
    })
}

/// The first less the second.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_sub(a: *const BkSparse, b: *const BkSparse, out_matrix: *mut *mut BkSparse) -> i32 {
    made(out_matrix, || {
        let (a, b) = (matrix(a)?, matrix(b)?);
        Ok((|| two!(a, b, x, y => x.sub(y)?))())
    })
}

/// Each number of one matrix times the one at the same place of the other.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_mul(a: *const BkSparse, b: *const BkSparse, out_matrix: *mut *mut BkSparse) -> i32 {
    made(out_matrix, || {
        let (a, b) = (matrix(a)?, matrix(b)?);
        Ok((|| two!(a, b, x, y => x.mul(y)?))())
    })
}

fn scaled<T: Linear>(a: &Sparse<T>, by: &AnyArray, columns: bool) -> Result<Sparse<T>, NumError> {
    let by = by.cast::<T>()?;
    match by.get(&[]) {
        Some(one) => a.scale(one),
        None if columns => a.scale_columns(&by),
        None => a.scale_rows(&by),
    }
}

/// A matrix times numbers: with an array of one number, all of it; with a list and `columns` 0, each row times its own number; with `columns` 1, each column.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_scale(
    a: *const BkSparse,
    by: *const BkArray,
    columns: i32,
    out_matrix: *mut *mut BkSparse,
) -> i32 {
    made(out_matrix, || {
        let (a, by) = (matrix(a)?, array(by)?);
        Ok((|| {
            let to = four(common(a.dtype(), by.dtype()));
            let a = a.cast(to)?;
            Ok(inside!(Any, &*a, x => Any scaled(x, &by, columns != 0)?))
        })())
    })
}

/// The product of a matrix and a list, or each column of a full matrix.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_matmul(a: *const BkSparse, x: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || {
        let (a, b) = (matrix(a)?, array(x)?);
        (|| with_array!(a, b, x, y => Ok(x.matmul(y)?.into())))().map_err(NumError::fail)
    })
}

/// The product of two sparse matrices, which is sparse too.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_matmul_sparse(
    a: *const BkSparse,
    b: *const BkSparse,
    out_matrix: *mut *mut BkSparse,
) -> i32 {
    made(out_matrix, || {
        let (a, b) = (matrix(a)?, matrix(b)?);
        Ok((|| two!(a, b, x, y => x.matmul_sparse(y)?))())
    })
}

/// Kronecker's product: each number of `a` becomes a block, `b` times that number.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_kronecker(
    a: *const BkSparse,
    b: *const BkSparse,
    out_matrix: *mut *mut BkSparse,
) -> i32 {
    made(out_matrix, || {
        let (a, b) = (matrix(a)?, matrix(b)?);
        Ok((|| two!(a, b, x, y => x.kronecker(y)?))())
    })
}

/// Some of the rows, in the order given, and some of the columns (null: all of them), as lists of whole numbers from 0.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_select(
    a: *const BkSparse,
    rows: *const BkArray,
    columns: *const BkArray,
    out_matrix: *mut *mut BkSparse,
) -> i32 {
    made(out_matrix, || {
        let a = matrix(a)?;
        let rows = if rows.is_null() { None } else { Some(places(rows, "rows")?) };
        let columns = if columns.is_null() { None } else { Some(places(columns, "columns")?) };
        Ok((|| {
            Ok(inside!(Any, &*a, x => Any match (&rows, &columns) {
                (Some(r), Some(c)) => x.select_rows(r)?.select_columns(c)?,
                (Some(r), None) => x.select_rows(r)?,
                (None, Some(c)) => x.select_columns(c)?,
                (None, None) => x.clone(),
            }))
        })())
    })
}

// ------------------------------------------------------------------ SciPy's files

fn saved(a: &Any, compressed: i32) -> Result<Vec<u8>, NumError> {
    inside!(Any, a, x => sparse::write(x, compressed != 0))
}

/// Files hold any type; we have four.
fn read_any(bytes: Vec<u8>, max_bytes: u64) -> Result<Any, NumError> {
    let limits = limits(max_bytes);
    let to = crate::num::npy::Npz::from_bytes(bytes.clone(), &limits)?.read("data").map(|d| four(d.dtype()));
    Ok(match to {
        Ok(DType::F32) => Any::F32(sparse::read(bytes, &limits)?),
        Ok(DType::C64) => Any::C64(sparse::read(bytes, &limits)?),
        Ok(DType::C128) => Any::C128(sparse::read(bytes, &limits)?),
        _ => Any::F64(sparse::read(bytes, &limits)?), // (if there is no data at all, this says so)
    })
}

/// Reads the bytes of an `.npz` file that SciPy's `save_npz` or `bk_sparse_write` made, in any of SciPy's layouts. `max_bytes` is the most that one array in it may have (0: 1 GiB).
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_read(
    data: *const u8,
    len: usize,
    max_bytes: u64,
    out_matrix: *mut *mut BkSparse,
) -> i32 {
    made(out_matrix, || Ok(read_any(input(data, len, "file")?.to_vec(), max_bytes)))
}

/// Reads the `.npz` file of a sparse matrix at `path` (the system's bytes).
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_load(
    path: *const c_char,
    path_len: usize,
    max_bytes: u64,
    out_matrix: *mut *mut BkSparse,
) -> i32 {
    made(out_matrix, || {
        let path = path_arg(path, path_len)?;
        Ok(std::fs::read(&path)
            .map_err(|e| NumError::io(format!("{}: {e}", path.display())))
            .and_then(|bytes| read_any(bytes, max_bytes)))
    })
}

/// The bytes of an `.npz` file that SciPy's `load_npz` reads, to release with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_write(
    a: *const BkSparse,
    compressed: i32,
    out_data: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    nrun(|| {
        let (o, n) = (out(out_data, "the bytes")?, out(out_len, "the length")?);
        give_bytes(saved(&*matrix(a)?, compressed).map_err(NumError::fail)?, o, n);
        Ok(BK_OK)
    })
}

/// Writes an `.npz` file that SciPy's `load_npz` reads, over any that is there.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_save(
    a: *const BkSparse,
    path: *const c_char,
    path_len: usize,
    compressed: i32,
) -> i32 {
    nrun(|| {
        let (a, path) = (matrix(a)?, path_arg(path, path_len)?);
        inside!(Any, &*a, x => sparse::save(path, x, compressed != 0)).map_err(NumError::fail)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ equations, step by step

fn steps(s: *const BkSteps) -> Result<Steps, i32> {
    // SAFETY: the caller promises a null or readable pointer.
    let s = unsafe { s.as_ref() }.copied().unwrap_or_default();
    let usual = Steps::default();
    Ok(Steps {
        tolerance: if s.tolerance == 0.0 { usual.tolerance } else { s.tolerance },
        most: s.most,
        help: match s.help {
            BK_HELP_DIAGONAL => Help::Diagonal,
            BK_HELP_NOTHING => Help::Nothing,
            BK_HELP_INCOMPLETE => Help::Incomplete,
            n => return Err(invalid(format!("{n} is no BK_HELP_*"))),
        },
        restart: if s.restart == 0 { usual.restart } else { s.restart },
    })
}

/// An answer, of whatever type.
fn given<T: Linear>(s: Solved<T>) -> (AnyArray, BkSolved)
where
    AnyArray: From<Array<T>>,
{
    (s.x.into(), BkSolved { steps: s.steps, residual: s.residual })
}

/// What the solvers share: `$f` with the matrix, the right side, the start (or none) and the steps.
macro_rules! solver {
    ($a:ident, $b:ident, $start:ident, $steps:ident, $out_x:ident, $out_solved:ident, $f:expr) => {
        nrun(|| {
            let (a, b, how) = (matrix($a)?, array($b)?, steps($steps)?);
            let start = if $start.is_null() { None } else { Some(array($start)?) };
            let o = out($out_x, "the unknowns")?;
            let solved = (|| -> Result<(AnyArray, BkSolved), NumError> {
                with_array!(a, b, x, y => {
                    let start = start.as_ref().map(|s| s.cast()).transpose()?;
                    Ok(given($f(x, y, start.as_ref(), &how)?))
                })
            })();
            let (x, s) = solved.map_err(NumError::fail)?;
            *o = add(&ARRAYS, x) as *mut BkArray;
            put($out_solved, s);
            Ok(BK_OK)
        })
    };
}

/// Solves `A x = b` for a symmetric matrix (Hermitian, if complex) whose eigenvalues are above 0, such as those of grids, springs and heat ("conjugate gradients"). `start` is where
/// to begin, if there is a guess (null is fine), and `how` null is the usual way. `out_solved` (null is fine) says how it went. An answer that is not near enough is an error.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_conjugate_gradients(
    a: *const BkSparse,
    b: *const BkArray,
    start: *const BkArray,
    how: *const BkSteps,
    out_x: *mut *mut BkArray,
    out_solved: *mut BkSolved,
) -> i32 {
    solver!(a, b, start, how, out_x, out_solved, sparse::conjugate_gradients)
}

/// Solves `A x = b` for any square matrix ("GMRES"), as `bk_sparse_conjugate_gradients` does for symmetric ones. It keeps a vector for each step until it begins anew.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_gmres(
    a: *const BkSparse,
    b: *const BkArray,
    start: *const BkArray,
    how: *const BkSteps,
    out_x: *mut *mut BkArray,
    out_solved: *mut BkSolved,
) -> i32 {
    solver!(a, b, start, how, out_x, out_solved, sparse::gmres)
}

/// Solves `A x = b` for any square matrix with little memory ("BiCGSTAB"); `bk_sparse_gmres` is steadier.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_bicgstab(
    a: *const BkSparse,
    b: *const BkArray,
    start: *const BkArray,
    how: *const BkSteps,
    out_x: *mut *mut BkArray,
    out_solved: *mut BkSolved,
) -> i32 {
    solver!(a, b, start, how, out_x, out_solved, sparse::bicgstab)
}

/// The `x` for which `A x` comes nearest to `b`, for a matrix of any shape ("LSQR"). `damp` above 0 keeps the unknowns small. Where many `x` are equally good, as with fewer equations
/// than unknowns, `BK_HELP_NOTHING` gives the shortest.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_least_squares(
    a: *const BkSparse,
    b: *const BkArray,
    damp: f64,
    start: *const BkArray,
    how: *const BkSteps,
    out_x: *mut *mut BkArray,
    out_solved: *mut BkSolved,
) -> i32 {
    solver!(a, b, start, how, out_x, out_solved, |a, b, start, how| sparse::least_squares(a, b, damp, start, how))
}

// ------------------------------------------------------------------ equations at once

/// Solves `A x = b` at once, for a list `b` or for each column of a matrix. A matrix so nearly singular that its solution means nothing is an error.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_solve(a: *const BkSparse, b: *const BkArray, out_x: *mut *mut BkArray) -> i32 {
    give(out_x, || {
        let (a, b) = (matrix(a)?, array(b)?);
        (|| with_array!(a, b, x, y => Ok(sparse::solve(x, y)?.into())))().map_err(NumError::fail)
    })
}

fn triangles(
    a: *const BkSparse,
    o: *mut *mut BkSparseFactors,
    f: impl FnOnce(&Any) -> Result<Factors, NumError>,
) -> i32 {
    nrun(|| {
        let o = out(o, "the new factors")?;
        let f = f(&*matrix(a)?).map_err(NumError::fail)?;
        *o = add(&FACTORS, Arc::new(f)) as *mut BkSparseFactors;
        Ok(BK_OK)
    })
}

/// The triangle of a symmetric matrix (Hermitian, if complex) whose eigenvalues are above 0; the numbers above the diagonal are not looked at. Half the work and memory of
/// `bk_sparse_lu`. Any other matrix is an error, which is also a way to find out.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_cholesky(a: *const BkSparse, out_factors: *mut *mut BkSparseFactors) -> i32 {
    triangles(a, out_factors, |a| Ok(inside!(Any, a, x => Factors Triangles::One(sparse::cholesky(x)?))))
}

/// The two triangles of any square matrix.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_lu(a: *const BkSparse, out_factors: *mut *mut BkSparseFactors) -> i32 {
    triangles(a, out_factors, |a| Ok(inside!(Any, a, x => Factors Triangles::Two(Box::new(sparse::lu(x)?)))))
}

/// Solves `A x = b` with the factors of `A`, for a list `b` or for each column of a matrix. The result is of the factors' type, and a complex `b` needs complex factors.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_factors_solve(
    f: *const BkSparseFactors,
    b: *const BkArray,
    out_x: *mut *mut BkArray,
) -> i32 {
    give(out_x, || {
        let (f, b) = (factors(f)?, array(b)?);
        let complex = matches!(&*f, Factors::C64(_) | Factors::C128(_));
        if !complex && matches!(b.dtype(), DType::C64 | DType::C128) {
            return Err(invalid(
                "the factors are of real numbers and the right side is complex: cast the matrix first",
            ));
        }
        (|| {
            inside!(Factors, &*f, t => {
                let b = b.cast()?;
                Ok(match t {
                    Triangles::One(t) => t.solve(&b)?,
                    Triangles::Two(t) => t.solve(&b)?,
                }
                .into())
            })
        })()
        .map_err(NumError::fail)
    })
}

/// The triangles themselves: `L U` is the matrix with its rows and columns in the order of `out_rows` and `out_columns`, lists of whole numbers. After `bk_sparse_cholesky` the
/// upper one is the lower one on its side (conjugated), and both orders are the same. A null pointer: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_factors_parts(
    f: *const BkSparseFactors,
    out_lower: *mut *mut BkSparse,
    out_upper: *mut *mut BkSparse,
    out_rows: *mut *mut BkArray,
    out_columns: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let f = factors(f)?;
        let parts = |upper: bool| -> Result<Any, NumError> {
            Ok(inside!(Factors, &*f, t => Any match t {
                Triangles::One(t) if upper => t.upper()?,
                Triangles::One(t) => t.lower()?,
                Triangles::Two(t) if upper => t.upper()?,
                Triangles::Two(t) => t.lower()?,
            }))
        };
        let (rows, columns) = inside!(Factors, &*f, t => match t {
            Triangles::One(t) => (t.order(), t.order()),
            Triangles::Two(t) => (t.rows(), t.columns()),
        });
        let list = |p: &[usize]| whole(p.iter().map(|&i| i as i64)).map_err(NumError::fail);
        let orders = [list(rows)?, list(columns)?];
        let mut made = Vec::new();
        for (o, upper) in [(out_lower, false), (out_upper, true)] {
            if !o.is_null() {
                made.push((o, parts(upper).map_err(NumError::fail)?));
            }
        }
        made.into_iter().for_each(|(o, a)| put(o, add(&MATRICES, Arc::new(a)) as *mut BkSparse));
        give_all([out_rows, out_columns], orders);
        Ok(BK_OK)
    })
}

/// 1 in the type of the factors.
fn one<T: Linear>(_: &Cholesky<T>) -> AnyArray
where
    AnyArray: From<Array<T>>,
{
    Array::scalar(T::one()).into()
}

/// The determinant as its sign, an array of one number (for complex ones, at distance 1 from 0), and the natural logarithm of its size. `out_stored` gets how many numbers the
/// triangles have. A null pointer: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_factors_ln_det(
    f: *const BkSparseFactors,
    out_sign: *mut *mut BkArray,
    out_ln: *mut f64,
    out_stored: *mut usize,
) -> i32 {
    nrun(|| {
        let f = factors(f)?;
        let (sign, ln, stored): (AnyArray, f64, usize) = inside!(Factors, &*f, t => match t {
            Triangles::One(t) => (one(t), t.ln_det(), t.stored()),
            Triangles::Two(t) => { let (s, ln) = t.ln_det(); (Array::scalar(s).into(), ln, t.stored()) }
        });
        give_all([out_sign], [sign]);
        put(out_ln, ln);
        put(out_stored, stored);
        Ok(BK_OK)
    })
}

/// Frees factors. Null is fine.
#[no_mangle]
pub unsafe extern "C" fn bk_sparse_factors_free(f: *mut BkSparseFactors) -> i32 {
    if f.is_null() {
        return BK_OK;
    }
    free_keep(&FACTORS, f as usize, "sparse factors")
}
