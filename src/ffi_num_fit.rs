//! The C API of `num::autodiff` (`bk_tape_*`), and of what 0.40 added to `num::optimize`: the nearest curve through measured values, the least squares of any numbers, and the least value within
//! limits. (0.40)
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{invalid, lock, out, put};
use crate::ffi_ecs::{add, find, slice, table, Table};
use crate::ffi_imaging::free_keep;
use crate::ffi_num::*;
use crate::ffi_num_methods::{no_function, search_of, write, BkFunctionN, BkSearch};
use crate::num::autodiff::{Scalar, Tape, Var};
use crate::num::optimize::{self, Fit, Fitting, How, Limits, Outliers};
use crate::num::{Array, NumError};
use crate::BK_OK;
use std::ffi::c_void;
use std::sync::Mutex;

// ------------------------------------------------------------------ exact slopes

/// The steps of a calculation, which are read backwards for the slopes. Free with `bk_tape_free`.
///
/// Every call writes down one step. If one fails, its result is NaN and the tape remembers the error, which `bk_tape_slopes` then gives: in a long calculation it is enough to look at what that returns.
/// A tape is for one thread at a time.
#[allow(dead_code)]
pub struct BkTape {
    _private: [u8; 0],
}

/// `BkVar.at` of a number that depends on no unknown: `{3.0, BK_VAR_CONSTANT}` is 3.
pub const BK_VAR_CONSTANT: u32 = u32::MAX;

/// A number whose every step is written down on a tape.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkVar {
    /// The number.
    pub value: f64,
    /// Which step of the tape it is, or `BK_VAR_CONSTANT`.
    pub at: u32,
}

#[derive(Default)]
struct Steps {
    tape: Tape,
    /// The first error.
    wrong: Option<String>,
}

static TAPES: Mutex<Option<Table<Steps>>> = Mutex::new(None);

/// Makes an empty tape.
#[no_mangle]
pub unsafe extern "C" fn bk_tape_new(out_tape: *mut *mut BkTape) -> i32 {
    nrun(|| {
        let o = out(out_tape, "the new tape")?;
        *o = add(&TAPES, Steps::default()) as *mut BkTape;
        Ok(BK_OK)
    })
}

/// Frees a tape. Null is fine.
#[no_mangle]
pub unsafe extern "C" fn bk_tape_free(tape: *mut BkTape) -> i32 {
    if tape.is_null() {
        return BK_OK;
    }
    free_keep(&TAPES, tape as usize, "tape")
}

/// How many tapes are not freed yet.
#[no_mangle]
pub extern "C" fn bk_tape_live_handles() -> usize {
    table(&TAPES, |t| t.len())
}

/// Takes all steps away and keeps the memory for the next ones: for a function that is asked many times. Numbers from before must not be used any more.
#[no_mangle]
pub unsafe extern "C" fn bk_tape_clear(tape: *mut BkTape) -> i32 {
    nrun(|| {
        let h = find(&TAPES, tape as usize, "tape")?;
        let mut steps = lock(&h);
        steps.tape.clear();
        steps.wrong = None;
        Ok(BK_OK)
    })
}

/// One step: `f` makes it from the numbers in `from`.
fn step<const N: usize>(
    tape: *mut BkTape,
    from: [BkVar; N],
    o: *mut BkVar,
    f: impl for<'t> FnOnce(&'t Tape, [Var<'t>; N]) -> Result<Var<'t>, String>,
) -> i32 {
    nrun(|| {
        let o = out(o, "the result")?;
        *o = BkVar { value: f64::NAN, at: BK_VAR_CONSTANT };
        let h = find(&TAPES, tape as usize, "tape")?;
        let steps = &mut *lock(&h);
        let all = from.map(|v| steps.tape.number(v.at, v.value));
        let done = if let Some(i) = all.iter().position(|v| v.is_none()) {
            Err(format!("step {} is not on the tape, which has {}", from[i].at, steps.tape.len()))
        } else {
            f(&steps.tape, all.map(|v| v.unwrap_or_else(|| Var::constant(f64::NAN))))
        };
        match done {
            Ok(v) => *o = BkVar { value: v.value(), at: v.place() },
            Err(e) => {
                let code = invalid(e.clone());
                steps.wrong.get_or_insert(e);
                return Err(code);
            }
        }
        Ok(BK_OK)
    })
}

/// An unknown.
#[no_mangle]
pub unsafe extern "C" fn bk_tape_variable(tape: *mut BkTape, value: f64, out_var: *mut BkVar) -> i32 {
    step(tape, [], out_var, |t, []| Ok(t.variable(value)))
}

/// A step with two numbers. `op` is one of `BK_ARRAY_ADD`, `_SUB`, `_MUL`, `_DIV`, `_POW`, `_MINIMUM`, `_MAXIMUM`, `_HYPOT` and `_ATAN2`.
#[no_mangle]
pub unsafe extern "C" fn bk_tape_binary(tape: *mut BkTape, op: u32, a: BkVar, b: BkVar, out_var: *mut BkVar) -> i32 {
    step(tape, [a, b], out_var, |_, [a, b]| {
        // (the one that is NaN, as for arrays)
        let pick = |second: bool| if a.value().is_nan() || !(second || b.value().is_nan()) { a } else { b };
        Ok(match op {
            BK_ARRAY_ADD => a + b,
            BK_ARRAY_SUB => a - b,
            BK_ARRAY_MUL => a * b,
            BK_ARRAY_DIV => a / b,
            BK_ARRAY_POW if b.place() == BK_VAR_CONSTANT => a.powf(b.value()),
            BK_ARRAY_POW => a.pow(b),
            BK_ARRAY_MINIMUM => pick(b < a),
            BK_ARRAY_MAXIMUM => pick(b > a),
            BK_ARRAY_HYPOT => a.hypot(b),
            BK_ARRAY_ATAN2 => a.atan2(b),
            n => return Err(format!("{n} is no BK_ARRAY_* of two numbers that has a slope")),
        })
    })
}

/// A step with one number. `op` is `BK_ARRAY_NEG`, `_ABS` or one of those from `BK_ARRAY_SQRT` to `BK_ARRAY_ERFC`.
#[no_mangle]
pub unsafe extern "C" fn bk_tape_unary(tape: *mut BkTape, op: u32, a: BkVar, out_var: *mut BkVar) -> i32 {
    step(tape, [a], out_var, |_, [a]| {
        Ok(match op {
            BK_ARRAY_NEG => -a,
            BK_ARRAY_ABS => a.abs(),
            BK_ARRAY_SQRT => a.sqrt(),
            BK_ARRAY_EXP => a.exp(),
            BK_ARRAY_EXP2 => a.exp2(),
            BK_ARRAY_EXP10 => a.exp10(),
            BK_ARRAY_EXP_M1 => a.exp_m1(),
            BK_ARRAY_LN => a.ln(),
            BK_ARRAY_LOG2 => a.log2(),
            BK_ARRAY_LOG10 => a.log10(),
            BK_ARRAY_LN_1P => a.ln_1p(),
            BK_ARRAY_CBRT => a.cbrt(),
            BK_ARRAY_SIN => a.sin(),
            BK_ARRAY_COS => a.cos(),
            BK_ARRAY_TAN => a.tan(),
            BK_ARRAY_SIN_PI => a.sin_pi(),
            BK_ARRAY_COS_PI => a.cos_pi(),
            BK_ARRAY_ATAN => a.atan(),
            BK_ARRAY_ASIN => a.asin(),
            BK_ARRAY_ACOS => a.acos(),
            BK_ARRAY_SINH => a.sinh(),
            BK_ARRAY_COSH => a.cosh(),
            BK_ARRAY_TANH => a.tanh(),
            BK_ARRAY_ASINH => a.asinh(),
            BK_ARRAY_ACOSH => a.acosh(),
            BK_ARRAY_ATANH => a.atanh(),
            BK_ARRAY_ERF => a.erf(),
            BK_ARRAY_ERFC => a.erfc(),
            n => return Err(format!("{n} is no BK_ARRAY_* of one number that has a slope")),
        })
    })
}

/// The result of a function of your own, whose value and slope at `a` you know.
#[no_mangle]
pub unsafe extern "C" fn bk_tape_known(
    tape: *mut BkTape,
    a: BkVar,
    value: f64,
    slope: f64,
    out_var: *mut BkVar,
) -> i32 {
    step(tape, [a], out_var, |_, [a]| Ok(a.known(value, slope)))
}

/// How much `y` changes with each of the `n` numbers in `x`, which can be unknowns or any numbers between: written to `slopes`. Gives the first error of the steps before, if there was one.
#[no_mangle]
pub unsafe extern "C" fn bk_tape_slopes(
    tape: *mut BkTape,
    y: BkVar,
    x: *const BkVar,
    n: usize,
    slopes: *mut f64,
) -> i32 {
    nrun(|| {
        let x = slice(x, n, "numbers")?;
        if n > 0 {
            out(slopes, "the slopes")?;
        }
        let h = find(&TAPES, tape as usize, "tape")?;
        let steps = lock(&h);
        if let Some(e) = &steps.wrong {
            return Err(invalid(e.clone()));
        }
        let on = |v: &BkVar| {
            let gone = || invalid(format!("step {} is not on the tape, which has {}", v.at, steps.tape.len()));
            steps.tape.number(v.at, v.value).ok_or_else(gone)
        };
        let all = steps.tape.slopes(on(&y)?).map_err(NumError::fail)?;
        let found: Vec<f64> = x.iter().map(|v| Ok(all.of(on(v)?))).collect::<Result<_, i32>>()?;
        write(slopes, &found);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ fitting

/// Writes `m` numbers for `n` unknowns. If `slopes` is not null, also how much each number changes with each unknown: a row of `n` for each number.
pub type BkFunctionNumbers =
    Option<unsafe extern "C" fn(x: *const f64, n: usize, out: *mut f64, m: usize, slopes: *mut f64, user: *mut c_void)>;
/// The height of a curve at `x` for `n` parameters `p`. If `slope` is not null, it also writes there how much that changes with each parameter.
pub type BkCurve =
    Option<unsafe extern "C" fn(x: f64, p: *const f64, n: usize, slope: *mut f64, user: *mut c_void) -> f64>;

/// `BkFitting.outliers`: all values count fully, by the square of how far they are off.
pub const BK_OUTLIERS_COUNT: u32 = 0;
/// Values that are off by more than `outlier_size` count by how far they are off, not by its square (Huber's way), so that wild ones pull much less.
pub const BK_OUTLIERS_SOFTEN: u32 = 1;
/// Values that are off by more than `outlier_size` do not count at all, and ones near it count little (Tukey's way).
pub const BK_OUTLIERS_IGNORE: u32 = 2;

/// How `bk_fit` and `bk_least_squares` look. All zeros is the usual way.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkFitting {
    /// The least that each parameter may be; null for no limits. `-INFINITY` is none for one of them.
    pub low: *const f64,
    /// The most that each may be.
    pub high: *const f64,
    /// How uncertain each measured value is (its standard deviation); null if all are alike.
    pub noise: *const f64,
    /// Not 0 if `noise` is known in the units of the values. If it is 0, only how the values compare matters, and the size of the noise is taken from how well the curve fits.
    pub noise_is_known: i32,
    /// A `BK_OUTLIERS_*`.
    pub outliers: u32,
    /// The size for that, in the units of the values (if `noise` is given, in multiples of it). 0 works it out from the spread of most of the values.
    pub outlier_size: f64,
    /// It ends when the next step would be smaller than this part of the parameters' uncertainty; 0 stands for 1e-8.
    pub tolerance: f64,
    /// After so many calls for all the numbers it gives up; 0 stands for 1,000 for each parameter and one more.
    pub most_calls: usize,
}

/// What a fit found, beside the parameters. Free the arrays in it with `bk_fit_free`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkFit {
    /// How uncertain each parameter is (its standard deviation). 0 for one that ended at a limit, infinite for one that the values do not settle.
    pub errors: *mut BkArray,
    /// The squares of `errors` on the diagonal, and beside it how the uncertainties go together (the covariance).
    pub covariance: *mut BkArray,
    /// How far each value is off: the measured one less the curve's, over its noise if that is given.
    pub residuals: *mut BkArray,
    /// How much each value counted, from 0 to 1: below 1 only for outliers.
    pub weights: *mut BkArray,
    /// The sum of the squares of `residuals`, each by its weight.
    pub squares: f64,
    /// The size of the noise that `residuals` show. NaN if there are no more values than free parameters.
    pub deviation: f64,
    /// How often all the numbers were asked for.
    pub calls: usize,
}

/// A list that may be null, for none.
fn list(p: *const f64, n: usize, what: &str) -> Result<Vec<f64>, i32> {
    if p.is_null() {
        return Ok(Vec::new());
    }
    Ok(slice(p, n, what)?.to_vec())
}

fn fitting(how: *const BkFitting, n: usize, m: usize) -> Result<Fitting, i32> {
    // SAFETY: the caller promises a null or readable pointer.
    let Some(h) = (unsafe { how.as_ref() }) else { return Ok(Fitting::default()) };
    Ok(Fitting {
        low: list(h.low, n, "low limits")?,
        high: list(h.high, n, "high limits")?,
        noise: list(h.noise, m, "noise")?,
        noise_is_known: h.noise_is_known != 0,
        outliers: match h.outliers {
            BK_OUTLIERS_COUNT => Outliers::Count,
            BK_OUTLIERS_SOFTEN => Outliers::Soften(h.outlier_size),
            BK_OUTLIERS_IGNORE => Outliers::Ignore(h.outlier_size),
            n => return Err(invalid(format!("{n} is no BK_OUTLIERS_*"))),
        },
        tolerance: if h.tolerance == 0.0 { 1e-8 } else { h.tolerance },
        most_calls: h.most_calls,
    })
}

fn found(r: Result<Fit, NumError>, x: *mut f64, out_fit: *mut BkFit) -> Result<i32, i32> {
    let r = r.map_err(NumError::fail)?;
    write(x, &r.x);
    if !out_fit.is_null() {
        let array = |a: Array<f64>| add(&ARRAYS, a.into()) as *mut BkArray;
        put(
            out_fit,
            BkFit {
                errors: array(r.errors.into()),
                covariance: array(r.covariance),
                residuals: array(r.residuals.into()),
                weights: array(r.weights.into()),
                squares: r.squares,
                deviation: r.deviation,
                calls: r.calls,
            },
        );
    }
    Ok(BK_OK)
}

/// Finds the parameters for which a curve comes nearest to `m` measured values: `curve` at each of the places is to be the value there. The search begins at the `n` parameters in `x`, which it writes
/// what it found to. With `with_slopes` not 0, the curve is always asked for its slope too, which makes for fewer calls and more digits; else its `slope` is always null. `how` null is the
/// usual way, and `out_fit` null is fine.
#[no_mangle]
pub unsafe extern "C" fn bk_fit(
    curve: BkCurve,
    user: *mut c_void,
    with_slopes: i32,
    places: *const f64,
    values: *const f64,
    m: usize,
    x: *mut f64,
    n: usize,
    how: *const BkFitting,
    out_fit: *mut BkFit,
) -> i32 {
    nrun(|| {
        let curve = curve.ok_or_else(no_function)?;
        let (places, values) = (slice(places, m, "places")?.to_vec(), slice(values, m, "values")?.to_vec());
        let start = slice(x, n, "parameters")?.to_vec();
        let how = fitting(how, n, m)?;
        let r = if with_slopes != 0 {
            if let Some(i) = values.iter().position(|v| !v.is_finite()) {
                return Err(invalid(format!("value {i} is {}", values[i])));
            }
            let off = |p: &[f64], out: &mut [f64], slopes: &mut [f64]| {
                for (i, row) in slopes.chunks_exact_mut(n.max(1)).enumerate() {
                    row.fill(f64::NAN); // (if the function forgets it)
                                        // SAFETY: here and in every call below, the caller's function gets its own `user` and pointers to as many numbers as it is told.
                    out[i] = values[i] - unsafe { curve(places[i], p.as_ptr(), n, row.as_mut_ptr(), user) };
                    row.iter_mut().for_each(|s| *s = -*s);
                }
            };
            optimize::least_squares_given(off, m, &start, &how)
        } else {
            let model = |x: f64, p: &[f64]| unsafe { curve(x, p.as_ptr(), n, std::ptr::null_mut(), user) };
            optimize::fit(model, &places, &values, &start, &how)
        };
        found(r, x, out_fit)
    })
}

/// Finds where the squares of `m` numbers have the least sum: `f` writes the numbers, which say how far something is off. It is what `bk_fit` does, for what is not a curve, and has the same arguments.
#[no_mangle]
pub unsafe extern "C" fn bk_least_squares(
    f: BkFunctionNumbers,
    user: *mut c_void,
    with_slopes: i32,
    m: usize,
    x: *mut f64,
    n: usize,
    how: *const BkFitting,
    out_fit: *mut BkFit,
) -> i32 {
    nrun(|| {
        let f = f.ok_or_else(no_function)?;
        let start = slice(x, n, "place")?.to_vec();
        let how = fitting(how, n, m)?;
        let r = if with_slopes != 0 {
            optimize::least_squares_given(numbers(f, user), m, &start, &how)
        } else {
            let off = |x: &[f64], o: &mut [f64]| unsafe {
                f(x.as_ptr(), x.len(), o.as_mut_ptr(), o.len(), std::ptr::null_mut(), user)
            };
            optimize::least_squares(off, m, &start, &how)
        };
        found(r, x, out_fit)
    })
}

type Numbers = unsafe extern "C" fn(*const f64, usize, *mut f64, usize, *mut f64, *mut c_void);

fn numbers(f: Numbers, user: *mut c_void) -> impl FnMut(&[f64], &mut [f64], &mut [f64]) {
    move |x, o, slopes| {
        slopes.fill(f64::NAN); // (if the function forgets them)
        unsafe { f(x.as_ptr(), x.len(), o.as_mut_ptr(), o.len(), slopes.as_mut_ptr(), user) }
    }
}

/// Frees the arrays of a fit, and makes their pointers null. Null is fine.
#[no_mangle]
pub unsafe extern "C" fn bk_fit_free(fit: *mut BkFit) -> i32 {
    // SAFETY: the caller promises a null or writable pointer.
    let Some(fit) = (unsafe { fit.as_mut() }) else { return BK_OK };
    let mut code = BK_OK;
    for a in [&mut fit.errors, &mut fit.covariance, &mut fit.residuals, &mut fit.weights] {
        let c = bk_array_free(std::mem::replace(a, std::ptr::null_mut()));
        code = if code == BK_OK { c } else { code };
    }
    code
}

/// `bk_root_system` with slopes: `f` always writes the values of the `n` functions and their slopes, a row for each function.
#[no_mangle]
pub unsafe extern "C" fn bk_root_system_slopes(
    f: BkFunctionNumbers,
    user: *mut c_void,
    x: *mut f64,
    n: usize,
    values: *mut f64,
    out_calls: *mut usize,
) -> i32 {
    nrun(|| {
        let f = f.ok_or_else(no_function)?;
        let start = slice(x, n, "place")?.to_vec();
        let r = optimize::root_system_given(numbers(f, user), &start).map_err(NumError::fail)?;
        write(x, &r.x);
        write(values, &r.values);
        put(out_calls, r.calls);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ within limits

/// A condition on the sum of the unknowns, each times its number in `by`: it is to be from `low` to `high`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkLinearCondition {
    /// A number for each unknown.
    pub by: *const f64,
    /// `-INFINITY` is no limit on that side.
    pub low: f64,
    /// The same as `low` for a sum that is to be exactly that.
    pub high: f64,
}

/// A condition of any kind: what `f` gives is to be from `low` to `high`. It should be smooth, as the search goes by its slopes.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkCondition {
    /// The function. Its `slope` is null if only the value is asked for, and always if `with_slope` is 0.
    pub f: BkFunctionN,
    /// What it gets.
    pub user: *mut c_void,
    /// Not 0 if it can write its slope.
    pub with_slope: i32,
    /// `-INFINITY` is no limit on that side.
    pub low: f64,
    /// The same as `low` for a number that is to be exactly that.
    pub high: f64,
}

/// Where `bk_minimize_within` may look. All zeros is no limits.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkLimits {
    /// The least that each unknown may be; null for no limits.
    pub low: *const f64,
    /// The most that each may be.
    pub high: *const f64,
    /// The linear conditions.
    pub linear: *const BkLinearCondition,
    /// How many there are.
    pub n_linear: usize,
    /// The other conditions.
    pub conditions: *const BkCondition,
    /// How many there are.
    pub n_conditions: usize,
}

fn limits_of<'a>(l: *const BkLimits, n: usize) -> Result<Limits<'a>, i32> {
    // SAFETY: the caller promises a null or readable pointer.
    let Some(l) = (unsafe { l.as_ref() }) else { return Ok(Limits::new()) };
    let mut all = Limits::new().between(&list(l.low, n, "low limits")?, &list(l.high, n, "high limits")?);
    for c in slice(l.linear, l.n_linear, "linear conditions")? {
        all = all.linear(slice(c.by, n, "linear condition")?, c.low, c.high);
    }
    for &c in slice(l.conditions, l.n_conditions, "conditions")? {
        let f = c.f.ok_or_else(no_function)?;
        all = if c.with_slope != 0 {
            let both = move |x: &[f64], slope: Option<&mut [f64]>| {
                let to = slope.map_or(std::ptr::null_mut(), |s| {
                    s.fill(f64::NAN);
                    s.as_mut_ptr()
                });
                unsafe { f(x.as_ptr(), x.len(), to, c.user) }
            };
            all.condition_given(both, c.low, c.high)
        } else {
            let value = move |x: &[f64]| unsafe { f(x.as_ptr(), x.len(), std::ptr::null_mut(), c.user) };
            all.condition(value, c.low, c.high)
        };
    }
    Ok(all)
}

/// `bk_minimize` within limits: finds a place where the function is less than around it, among those that `limits` allows (null: all). The start may be outside. Each unknown's own limits are kept
/// exactly, and the function is never asked outside them; the conditions are kept to about eleven digits. `BK_MINIMIZE_SIMPLEX` copes with the unknowns' own limits only.
///
/// Limits that leave no place at all are an error that says which ones are against each other.
#[no_mangle]
pub unsafe extern "C" fn bk_minimize_within(
    f: BkFunctionN,
    user: *mut c_void,
    with_slope: i32,
    x: *mut f64,
    n: usize,
    limits: *const BkLimits,
    search: *const BkSearch,
    out_value: *mut f64,
    out_calls: *mut usize,
) -> i32 {
    nrun(|| {
        let f = f.ok_or_else(no_function)?;
        let start = slice(x, n, "place")?.to_vec();
        let search = search_of(search)?;
        let limits = limits_of(limits, n)?;
        let r = if with_slope != 0 {
            if search.how == How::Simplex {
                return Err(invalid("this way of looking takes no slope"));
            }
            let both = |x: &[f64], slope: &mut [f64]| {
                slope.fill(f64::NAN); // (if the function forgets it)
                unsafe { f(x.as_ptr(), x.len(), slope.as_mut_ptr(), user) }
            };
            optimize::minimize_within_given(both, &start, &limits, &search)
        } else {
            let value = |x: &[f64]| unsafe { f(x.as_ptr(), x.len(), std::ptr::null_mut(), user) };
            optimize::minimize_within(value, &start, &limits, &search)
        }
        .map_err(NumError::fail)?;
        write(x, &r.x);
        put(out_value, r.value);
        put(out_calls, r.calls);
        Ok(BK_OK)
    })
}
