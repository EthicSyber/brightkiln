//! The C API of `num::optimize` (`bk_root*`, `bk_minimize*`), `num::integrate` (`bk_quad*`, `bk_integrate_*`) and `num::interpolate` (`bk_interp`, `bk_spline_*`,
//! `bk_bezier_*`). (0.39)
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{fail, invalid, lock, out, put};
use crate::ffi_ecs::{add, find, slice, table, Table};
use crate::ffi_imaging::free_keep;
use crate::ffi_num::{give, nrun, size, BkArray};
use crate::ffi_num_stats::reals;
use crate::num::integrate::{self, Integral};
use crate::num::interpolate::{self, Bezier, BezierPath, Ends, Spline};
use crate::num::optimize::{self, How, LeastAt, Root, Search};
use crate::num::{Array, NumError};
use crate::{BK_ERR_NULL, BK_OK};
use std::ffi::c_void;
use std::sync::Mutex;

/// A function of one number. `user` is what was given beside it. One that gives NaN ends the search or the integral with an error, which is also the way to
/// break one off.
pub type BkFunction = Option<unsafe extern "C" fn(x: f64, user: *mut c_void) -> f64>;
/// A function of one number that also writes its slope there.
pub type BkFunctionSlope = Option<unsafe extern "C" fn(x: f64, slope: *mut f64, user: *mut c_void) -> f64>;
/// A function of two numbers.
pub type BkFunction2 = Option<unsafe extern "C" fn(x: f64, y: f64, user: *mut c_void) -> f64>;
/// Writes between which two numbers `y` goes at an `x` (`bk_quad_2`).
pub type BkFunctionSides = Option<unsafe extern "C" fn(x: f64, low: *mut f64, high: *mut f64, user: *mut c_void)>;
/// A function of `n` numbers. If `slope` is not null, it also writes there how much it changes with each of them.
pub type BkFunctionN = Option<unsafe extern "C" fn(x: *const f64, n: usize, slope: *mut f64, user: *mut c_void) -> f64>;
/// Writes the values of `n` functions of `n` numbers.
pub type BkFunctionSystem = Option<unsafe extern "C" fn(x: *const f64, n: usize, values: *mut f64, user: *mut c_void)>;

/// `BkSearch.how`: by the slope, and what its changes tell of the bends (BFGS).
pub const BK_MINIMIZE_SLOPES: u32 = 0;
/// With a figure of one more corner than there are unknowns, which moves downhill and shrinks (Nelder and Mead); for functions with edges.
pub const BK_MINIMIZE_SIMPLEX: u32 = 1;

/// `ends` of `bk_spline_cubic`: the first two pieces are one curve, and so are the last two.
pub const BK_SPLINE_SMOOTH: u32 = 0;
/// No bend at the ends.
pub const BK_SPLINE_NATURAL: u32 = 1;
/// With the two slopes that are given.
pub const BK_SPLINE_SLOPES: u32 = 2;
/// It begins again after the last point.
pub const BK_SPLINE_PERIODIC: u32 = 3;

/// A curve through points. Free with `bk_spline_free`.
#[allow(dead_code)]
pub struct BkSpline {
    _private: [u8; 0],
}

/// Bézier curves one after the other, on a plane or in space. Free with `bk_bezier_free`.
#[allow(dead_code)]
pub struct BkBezierPath {
    _private: [u8; 0],
}

/// A place that a search of one unknown found.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkFound {
    /// The place.
    pub x: f64,
    /// What the function gives there.
    pub value: f64,
    /// How often the function was asked.
    pub calls: usize,
}

/// An integral.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkIntegral {
    /// The integral.
    pub value: f64,
    /// About how far off it can be.
    pub error: f64,
    /// How often the function was asked.
    pub calls: usize,
}

/// How `bk_minimize` looks. All zeros is the usual way.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkSearch {
    /// A `BK_MINIMIZE_*`.
    pub how: u32,
    /// It ends when it expects to get no lower than by this part of the value; 0 stands for 1e-14.
    pub tolerance: f64,
    /// After so many calls of the function it gives up; 0 stands for 5,000 for each unknown.
    pub most_calls: usize,
}

/// The place on a path that is nearest to a point (`bk_bezier_nearest`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkNearest {
    /// How far along the path, as `bk_bezier_at` takes it.
    pub t: f64,
    /// The place; the third number is 0 on a plane.
    pub point: [f64; 3],
    /// How far it is from the point.
    pub distance: f64,
}

enum Path {
    Flat(BezierPath<2>),
    Space(BezierPath<3>),
}

static SPLINES: Mutex<Option<Table<Spline>>> = Mutex::new(None);
static PATHS: Mutex<Option<Table<Path>>> = Mutex::new(None);

pub(crate) fn no_function() -> i32 {
    fail(BK_ERR_NULL, "the function is null")
}

fn found(o: *mut BkFound, f: impl FnOnce() -> Result<BkFound, i32>) -> i32 {
    nrun(|| {
        let o = out(o, "the result")?;
        *o = f()?;
        Ok(BK_OK)
    })
}

fn root_found(r: Result<Root, NumError>) -> Result<BkFound, i32> {
    r.map(|r| BkFound { x: r.x, value: r.value, calls: r.calls }).map_err(NumError::fail)
}

fn least_found(r: Result<LeastAt, NumError>) -> Result<BkFound, i32> {
    r.map(|r| BkFound { x: r.x, value: r.value, calls: r.calls }).map_err(NumError::fail)
}

// ------------------------------------------------------------------ roots

/// Finds a place where `f` is 0 between `low` and `high`, where its signs have to differ, as exactly as a `double` can say it.
#[no_mangle]
pub unsafe extern "C" fn bk_root(f: BkFunction, user: *mut c_void, low: f64, high: f64, out_root: *mut BkFound) -> i32 {
    found(out_root, || {
        let f = f.ok_or_else(no_function)?;
        // SAFETY: here and in every call below, the caller's function gets its own `user` and pointers to as many numbers as it is told.
        root_found(optimize::root(|x| unsafe { f(x, user) }, low, high))
    })
}

/// Finds a place where `f` is 0, starting at `start`: looks further and further out to both sides until the sign changes. It does not see a root at which the function
/// only touches 0.
#[no_mangle]
pub unsafe extern "C" fn bk_root_near(f: BkFunction, user: *mut c_void, start: f64, out_root: *mut BkFound) -> i32 {
    found(out_root, || {
        let f = f.ok_or_else(no_function)?;
        root_found(optimize::root_near(|x| unsafe { f(x, user) }, start))
    })
}

/// Finds a place where a function is 0 by Newton's method, from its value and its slope.
#[no_mangle]
pub unsafe extern "C" fn bk_root_newton(
    f: BkFunctionSlope,
    user: *mut c_void,
    start: f64,
    out_root: *mut BkFound,
) -> i32 {
    found(out_root, || {
        let f = f.ok_or_else(no_function)?;
        let both = |x| {
            let mut slope = f64::NAN;
            let value = unsafe { f(x, &mut slope, user) };
            (value, slope)
        };
        root_found(optimize::root_newton(both, start))
    })
}

/// Finds a place where `n` functions of `n` numbers are all 0, starting at the one in `x`, which it writes the place to if it finds one. `values` (null is fine) gets what the
/// functions give there, and `out_calls` (null is fine) how often they were asked.
#[no_mangle]
pub unsafe extern "C" fn bk_root_system(
    f: BkFunctionSystem,
    user: *mut c_void,
    x: *mut f64,
    n: usize,
    values: *mut f64,
    out_calls: *mut usize,
) -> i32 {
    nrun(|| {
        let f = f.ok_or_else(no_function)?;
        let start = slice(x, n, "place")?.to_vec();
        let all = |x: &[f64], o: &mut [f64]| unsafe { f(x.as_ptr(), x.len(), o.as_mut_ptr(), user) };
        let r = optimize::root_system(all, &start).map_err(NumError::fail)?;
        write(x, &r.x);
        write(values, &r.values);
        put(out_calls, r.calls);
        Ok(BK_OK)
    })
}

/// Writes numbers to where the caller has room for as many; null: not wanted.
pub(crate) fn write(to: *mut f64, numbers: &[f64]) {
    if !to.is_null() {
        // SAFETY: the caller promises room for as many numbers as there are unknowns or dimensions.
        unsafe { std::ptr::copy_nonoverlapping(numbers.as_ptr(), to, numbers.len()) }
    }
}

/// All the roots of a polynomial, real and complex (`BK_DTYPE_C128`), from its coefficients, the one of the highest power first.
#[no_mangle]
pub unsafe extern "C" fn bk_root_polynomial(coefficients: *const BkArray, out_roots: *mut *mut BkArray) -> i32 {
    give(out_roots, || Ok(optimize::polynomial_roots(&reals(coefficients)?).map_err(NumError::fail)?.into()))
}

// ------------------------------------------------------------------ least values

/// Finds the least value of `f` between two places, to about seven digits of the place. If there are several hollows, it finds the bottom of one of them.
#[no_mangle]
pub unsafe extern "C" fn bk_minimize_between(
    f: BkFunction,
    user: *mut c_void,
    low: f64,
    high: f64,
    out_least: *mut BkFound,
) -> i32 {
    found(out_least, || {
        let f = f.ok_or_else(no_function)?;
        least_found(optimize::minimize_between(|x| unsafe { f(x, user) }, low, high))
    })
}

/// Finds a place where `f` is less than around it, starting at `start`: goes down until it goes up again.
#[no_mangle]
pub unsafe extern "C" fn bk_minimize_near(
    f: BkFunction,
    user: *mut c_void,
    start: f64,
    out_least: *mut BkFound,
) -> i32 {
    found(out_least, || {
        let f = f.ok_or_else(no_function)?;
        least_found(optimize::minimize_near(|x| unsafe { f(x, user) }, start))
    })
}

/// What a `BkSearch` says; null is the usual way.
pub(crate) fn search_of(search: *const BkSearch) -> Result<Search, i32> {
    // SAFETY: the caller promises a null or readable pointer.
    let s = unsafe { search.as_ref() }.copied().unwrap_or_default();
    let usual = Search::default();
    Ok(Search {
        how: match s.how {
            BK_MINIMIZE_SLOPES => How::Slopes,
            BK_MINIMIZE_SIMPLEX => How::Simplex,
            n => return Err(invalid(format!("{n} is no BK_MINIMIZE_*"))),
        },
        tolerance: if s.tolerance == 0.0 { usual.tolerance } else { s.tolerance },
        most_calls: s.most_calls,
    })
}

/// Finds a place where a function of `n` numbers is less than around it, starting at the one in `x`, which it writes the place to if it finds one. With `with_slope` not 0, `f`
/// is always asked for its slope too, which makes for fewer calls and more digits, and `how` has to be `BK_MINIMIZE_SLOPES`; else its `slope` is always null.
/// `search` null is the usual way. `out_value` and `out_calls` (null is fine) get the least value, and how often `f` was asked.
#[no_mangle]
pub unsafe extern "C" fn bk_minimize(
    f: BkFunctionN,
    user: *mut c_void,
    with_slope: i32,
    x: *mut f64,
    n: usize,
    search: *const BkSearch,
    out_value: *mut f64,
    out_calls: *mut usize,
) -> i32 {
    nrun(|| {
        let f = f.ok_or_else(no_function)?;
        let start = slice(x, n, "place")?.to_vec();
        let search = search_of(search)?;
        if with_slope != 0 && search.how == How::Simplex {
            return Err(invalid("this way of looking takes no slope"));
        }
        let r = if with_slope != 0 {
            let both = |x: &[f64], slope: &mut [f64]| {
                slope.fill(f64::NAN); // (if the function forgets it)
                unsafe { f(x.as_ptr(), x.len(), slope.as_mut_ptr(), user) }
            };
            optimize::minimize_with_slope(both, &start, &search)
        } else {
            let value = |x: &[f64]| unsafe { f(x.as_ptr(), x.len(), std::ptr::null_mut(), user) };
            optimize::minimize(value, &start, &search)
        }
        .map_err(NumError::fail)?;
        write(x, &r.x);
        put(out_value, r.value);
        put(out_calls, r.calls);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ integrals

fn integral(o: *mut BkIntegral, f: impl FnOnce() -> Result<Result<Integral, NumError>, i32>) -> i32 {
    nrun(|| {
        let o = out(o, "the integral")?;
        let i = f()?.map_err(NumError::fail)?;
        *o = BkIntegral { value: i.value, error: i.error, calls: i.calls };
        Ok(BK_OK)
    })
}

/// The integral of `f` from `low` to `high`, either of which can be infinite, to about 11 digits, or to `within` of the function's size, from 1e-14 to 0.1 (0: the
/// usual 11 digits). The function can be infinite at the ends, where it is not asked.
#[no_mangle]
pub unsafe extern "C" fn bk_quad(
    f: BkFunction,
    user: *mut c_void,
    low: f64,
    high: f64,
    within: f64,
    out_integral: *mut BkIntegral,
) -> i32 {
    integral(out_integral, || {
        let f = f.ok_or_else(no_function)?;
        let f = |x| unsafe { f(x, user) };
        Ok(if within == 0.0 { integrate::quad(f, low, high) } else { integrate::quad_within(f, low, high, within) })
    })
}

/// The integral of `f(x, y)` over a region: `x` from `low` to `high`, and for each `x`, `y` between the two numbers that `sides` writes. Both functions get `user`.
#[no_mangle]
pub unsafe extern "C" fn bk_quad_2(
    f: BkFunction2,
    sides: BkFunctionSides,
    user: *mut c_void,
    low: f64,
    high: f64,
    out_integral: *mut BkIntegral,
) -> i32 {
    integral(out_integral, || {
        let (f, sides) = (f.ok_or_else(no_function)?, sides.ok_or_else(no_function)?);
        let ends = |x| {
            let (mut low, mut high) = (f64::NAN, f64::NAN);
            unsafe { sides(x, &mut low, &mut high, user) };
            (low, high)
        };
        Ok(integrate::quad_2(|x, y| unsafe { f(x, y, user) }, low, high, ends))
    })
}

/// The area under values `y` measured at the places `x`, with straight lines between them, for each line of `y` along an axis.
#[no_mangle]
pub unsafe extern "C" fn bk_integrate_trapezoid(
    y: *const BkArray,
    x: *const BkArray,
    axis: i64,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || Ok(integrate::trapezoid(&reals(y)?, &reals(x)?, size(axis)).map_err(NumError::fail)?.into()))
}

/// The same with parabolas through three values at a time (Simpson's rule), which is far more exact for smooth curves.
#[no_mangle]
pub unsafe extern "C" fn bk_integrate_simpson(
    y: *const BkArray,
    x: *const BkArray,
    axis: i64,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || Ok(integrate::simpson(&reals(y)?, &reals(x)?, size(axis)).map_err(NumError::fail)?.into()))
}

/// The area under the straight lines between values, from the first place up to each one: 0, and then more and more.
#[no_mangle]
pub unsafe extern "C" fn bk_integrate_running(
    y: *const BkArray,
    x: *const BkArray,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || Ok(integrate::running_trapezoid(&reals(y)?, &reals(x)?).map_err(NumError::fail)?.into()))
}

// ------------------------------------------------------------------ curves through points

/// Values at the places `at`, on straight lines between the values `y` at the places `x`, which have to grow. Before the first place and after the last it is the value there.
#[no_mangle]
pub unsafe extern "C" fn bk_interp(
    at: *const BkArray,
    x: *const BkArray,
    y: *const BkArray,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || Ok(interpolate::interp(&reals(at)?, &reals(x)?, &reals(y)?).map_err(NumError::fail)?.into()))
}

fn new_spline(o: *mut *mut BkSpline, f: impl FnOnce() -> Result<Result<Spline, NumError>, i32>) -> i32 {
    nrun(|| {
        let o = out(o, "the new spline")?;
        *o = add(&SPLINES, f()?.map_err(NumError::fail)?) as *mut BkSpline;
        Ok(BK_OK)
    })
}

/// Makes the cubic spline through values `y` at places `x`, which have to grow: neither the curve nor its slope nor its bend jumps. `ends` is a `BK_SPLINE_*`; the two slopes are
/// for `BK_SPLINE_SLOPES` only.
#[no_mangle]
pub unsafe extern "C" fn bk_spline_cubic(
    x: *const BkArray,
    y: *const BkArray,
    ends: u32,
    first_slope: f64,
    last_slope: f64,
    out_spline: *mut *mut BkSpline,
) -> i32 {
    new_spline(out_spline, || {
        let ends = match ends {
            BK_SPLINE_SMOOTH => Ends::Smooth,
            BK_SPLINE_NATURAL => Ends::Natural,
            BK_SPLINE_SLOPES => Ends::Slopes(first_slope, last_slope),
            BK_SPLINE_PERIODIC => Ends::Periodic,
            n => return Err(invalid(format!("{n} is no BK_SPLINE_*"))),
        };
        Ok(Spline::cubic(&reals(x)?, &reals(y)?, ends))
    })
}

/// Makes a smooth curve that never goes beyond the values of neighbouring points.
#[no_mangle]
pub unsafe extern "C" fn bk_spline_monotone(
    x: *const BkArray,
    y: *const BkArray,
    out_spline: *mut *mut BkSpline,
) -> i32 {
    new_spline(out_spline, || Ok(Spline::monotone(&reals(x)?, &reals(y)?)))
}

fn value_of(s: &Spline, n: u32, x: f64) -> Result<f64, i32> {
    match n {
        0 => Ok(s.at(x)),
        1 => Ok(s.slope(x)),
        2 => Ok(s.bend(x)),
        n => Err(invalid(format!("a spline has no derivative {n}: 0 is the curve, 1 its slope and 2 its bend"))),
    }
}

/// The curve at `x` (`derivative` 0), its slope there (1) or its bend (2). Beyond its points it goes on with its last piece; a periodic one goes round.
#[no_mangle]
pub unsafe extern "C" fn bk_spline_at(s: *const BkSpline, derivative: u32, x: f64, out_value: *mut f64) -> i32 {
    nrun(|| {
        let o = out(out_value, "the value")?;
        *o = value_of(&lock(&*find(&SPLINES, s as usize, "spline")?), derivative, x)?;
        Ok(BK_OK)
    })
}

/// The same for each element of an array.
#[no_mangle]
pub unsafe extern "C" fn bk_spline_array(
    s: *const BkSpline,
    derivative: u32,
    x: *const BkArray,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let x = reals(x)?;
        let h = find(&SPLINES, s as usize, "spline")?;
        let s = lock(&h);
        value_of(&s, derivative, 0.0)?;
        // (0 cannot come from the last of these)
        Ok(x.map(|x| value_of(&s, derivative, x).unwrap_or(0.0)).map_err(NumError::fail)?.into())
    })
}

/// The area under the curve from `low` to `high`.
#[no_mangle]
pub unsafe extern "C" fn bk_spline_area(s: *const BkSpline, low: f64, high: f64, out_area: *mut f64) -> i32 {
    nrun(|| {
        let o = out(out_area, "the area")?;
        *o = lock(&*find(&SPLINES, s as usize, "spline")?).area(low, high);
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_spline_free(s: *mut BkSpline) -> i32 {
    if s.is_null() {
        return BK_OK;
    }
    free_keep(&SPLINES, s as usize, "spline")
}

/// How many splines and Bézier paths are live together (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_spline_live_handles() -> usize {
    table(&SPLINES, |t| t.len()) + table(&PATHS, |t| t.len())
}

// ------------------------------------------------------------------ Bézier curves

/// Points of `N` numbers each.
fn points<'a, const N: usize>(p: *const f64, n: usize) -> Result<&'a [[f64; N]], i32> {
    if n.checked_mul(size_of::<[f64; N]>()).is_none_or(|b| b > isize::MAX as usize) {
        return Err(invalid(format!("{n} points are more than memory allows")));
    }
    slice(p.cast::<[f64; N]>(), n, "points")
}

/// Runs `$e` with the number of dimensions as `$n`.
macro_rules! in_dims {
    ($dims:expr, $n:ident => $e:expr) => {
        match $dims {
            2 => {
                const $n: usize = 2;
                $e
            }
            3 => {
                const $n: usize = 3;
                $e
            }
            d => Err(invalid(format!("a Bezier curve has 2 or 3 dimensions, not {d}"))),
        }
    };
}

/// Runs `$e` with the path inside.
macro_rules! on_path {
    ($p:expr, $x:ident => $e:expr) => {
        match &*$p {
            Path::Flat($x) => $e,
            Path::Space($x) => $e,
        }
    };
}

fn curve<const N: usize>(p: *const f64) -> Result<Bezier<N>, i32> {
    match points::<N>(p, 4)? {
        &[a, b, c, d] => Ok(Bezier::new([a, b, c, d])),
        _ => Err(invalid("a curve has four points")),
    }
}

/// The place at `t`, from 0 to 1, of the one curve with four points of `dims` numbers each (2 or 3), with its velocity and its acceleration there: how much the place and the velocity
/// change for each 1 of `t`. Each gets `dims` numbers; null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_bezier_curve(
    four: *const f64,
    dims: usize,
    t: f64,
    out_point: *mut f64,
    out_velocity: *mut f64,
    out_acceleration: *mut f64,
) -> i32 {
    nrun(|| {
        in_dims!(dims, N => {
            let c = curve::<N>(four)?;
            write(out_point, &c.at(t));
            write(out_velocity, &c.velocity(t));
            write(out_acceleration, &c.acceleration(t));
            Ok(BK_OK)
        })
    })
}

/// The part of a curve from one `t` to another, as four points again; backwards if the second is less. `out_four` can be `four`.
#[no_mangle]
pub unsafe extern "C" fn bk_bezier_part(four: *const f64, dims: usize, from: f64, to: f64, out_four: *mut f64) -> i32 {
    nrun(|| {
        if out_four.is_null() {
            return Err(fail(BK_ERR_NULL, "the pointer for the points is null"));
        }
        in_dims!(dims, N => {
            write(out_four, curve::<N>(four)?.part(from, to).points.as_flattened());
            Ok(BK_OK)
        })
    })
}

trait Wrap: Sized {
    fn wrap(self) -> Path;
}
impl Wrap for BezierPath<2> {
    fn wrap(self) -> Path {
        Path::Flat(self)
    }
}
impl Wrap for BezierPath<3> {
    fn wrap(self) -> Path {
        Path::Space(self)
    }
}

/// Makes a path of `n` curves, each of four points with `dims` numbers each (2 or 3), one after the other. Each has to begin exactly where the last one ends.
#[no_mangle]
pub unsafe extern "C" fn bk_bezier_new(
    curves: *const f64,
    n: usize,
    dims: usize,
    out_path: *mut *mut BkBezierPath,
) -> i32 {
    nrun(|| {
        let o = out(out_path, "the new path")?;
        let path = in_dims!(dims, N => {
            let p = points::<N>(curves, n.checked_mul(4).ok_or_else(|| invalid("too many curves"))?)?;
            let all = p.chunks_exact(4).map(|c| Bezier::new([c[0], c[1], c[2], c[3]])).collect();
            BezierPath::<N>::new(all).map(Wrap::wrap).map_err(NumError::fail)
        })?;
        *o = add(&PATHS, path) as *mut BkBezierPath;
        Ok(BK_OK)
    })
}

/// Makes a smooth path through `n` points of `dims` numbers each (2 or 3), or, with `closed` not 0, a ring back to the first.
#[no_mangle]
pub unsafe extern "C" fn bk_bezier_through(
    all: *const f64,
    n: usize,
    dims: usize,
    closed: i32,
    out_path: *mut *mut BkBezierPath,
) -> i32 {
    nrun(|| {
        let o = out(out_path, "the new path")?;
        let path = in_dims!(dims, N => {
            BezierPath::<N>::through(points(all, n)?, closed != 0).map(Wrap::wrap).map_err(NumError::fail)
        })?;
        *o = add(&PATHS, path) as *mut BkBezierPath;
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_bezier_free(p: *mut BkBezierPath) -> i32 {
    if p.is_null() {
        return BK_OK;
    }
    free_keep(&PATHS, p as usize, "Bezier path")
}

fn with_path(p: *const BkBezierPath, f: impl FnOnce(&Path) -> Result<(), i32>) -> i32 {
    nrun(|| {
        let h = find(&PATHS, p as usize, "Bezier path")?;
        f(&lock(&h))?;
        Ok(BK_OK)
    })
}

/// The place at `t`, from 0 at the beginning to 1 at the end, and how much it changes there for each 1 of `t`; each curve has an equal part of that. Both get as many numbers as
/// the path has dimensions; null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_bezier_at(
    p: *const BkBezierPath,
    t: f64,
    out_point: *mut f64,
    out_velocity: *mut f64,
) -> i32 {
    with_path(p, |p| {
        on_path!(p, x => {
            write(out_point, &x.at(t));
            write(out_velocity, &x.velocity(t));
        });
        Ok(())
    })
}

/// How long the path is.
#[no_mangle]
pub unsafe extern "C" fn bk_bezier_length(p: *const BkBezierPath, out_length: *mut f64) -> i32 {
    with_path(p, |p| {
        *out(out_length, "the length")? = on_path!(p, x => x.length());
        Ok(())
    })
}

/// The `t` at which it is `distance` long from its beginning: for something that moves along it at an even speed.
#[no_mangle]
pub unsafe extern "C" fn bk_bezier_t_at(p: *const BkBezierPath, distance: f64, out_t: *mut f64) -> i32 {
    with_path(p, |p| {
        *out(out_t, "the place")? = on_path!(p, x => x.t_at(distance));
        Ok(())
    })
}

/// The corners of the smallest upright box around it: the least and the greatest of each coordinate.
#[no_mangle]
pub unsafe extern "C" fn bk_bezier_bounds(p: *const BkBezierPath, out_low: *mut f64, out_high: *mut f64) -> i32 {
    with_path(p, |p| {
        on_path!(p, x => {
            let (low, high) = x.bounds();
            write(out_low, &low);
            write(out_high, &high);
        });
        Ok(())
    })
}

/// The place on the path that is nearest to a point with as many numbers as the path has dimensions.
#[no_mangle]
pub unsafe extern "C" fn bk_bezier_nearest(p: *const BkBezierPath, to: *const f64, out_nearest: *mut BkNearest) -> i32 {
    fn near<const N: usize>(p: &BezierPath<N>, to: *const f64) -> Result<BkNearest, i32> {
        let Some(&to) = points::<N>(to, 1)?.first() else { return Err(invalid("no point")) };
        let n = p.nearest(to);
        let mut point = [0.0; 3];
        point[..N].copy_from_slice(&n.point);
        Ok(BkNearest { t: n.t, point, distance: n.distance })
    }
    with_path(p, |p| {
        *out(out_nearest, "the nearest place")? = on_path!(p, x => near(x, to))?;
        Ok(())
    })
}

/// A table with a row for each point.
fn rows<const N: usize>(all: Vec<[f64; N]>) -> Result<Array<f64>, NumError> {
    Array::new(&[all.len(), N], all.into_flattened())
}

fn table_of(
    p: *const BkBezierPath,
    o: *mut *mut BkArray,
    f: impl FnOnce(&Path) -> Result<Array<f64>, NumError>,
) -> i32 {
    give(o, || {
        let h = find(&PATHS, p as usize, "Bezier path")?;
        let made = f(&lock(&h)).map_err(NumError::fail)?;
        Ok(made.into())
    })
}

/// `n` places on the path, equally far apart along it, a row for each: with both ends if the ends differ, and round a ring with one distance from the last to the first.
#[no_mangle]
pub unsafe extern "C" fn bk_bezier_even(p: *const BkBezierPath, n: usize, out_array: *mut *mut BkArray) -> i32 {
    table_of(p, out_array, |p| on_path!(p, x => rows(x.even(n)?)))
}

/// Points on the path, a row for each, so that straight lines between them are nowhere further from it than `within`: for drawing it.
#[no_mangle]
pub unsafe extern "C" fn bk_bezier_flat(p: *const BkBezierPath, within: f64, out_array: *mut *mut BkArray) -> i32 {
    table_of(p, out_array, |p| on_path!(p, x => rows(x.flat(within))))
}

/// The curves of the path, as an array with an axis of curves, one of their four points and one of the points' numbers.
#[no_mangle]
pub unsafe extern "C" fn bk_bezier_curves(p: *const BkBezierPath, out_array: *mut *mut BkArray) -> i32 {
    fn all<const N: usize>(p: &BezierPath<N>) -> Result<Array<f64>, NumError> {
        let numbers = p.curves().iter().flat_map(|c| c.points.iter().flatten().copied()).collect();
        Array::new(&[p.curves().len(), 4, N], numbers)
    }
    table_of(p, out_array, |p| on_path!(p, x => all(x)))
}
