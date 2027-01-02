//! The C API of `num::random` (`bk_random_*`), `num::noise` (`bk_noise_*`) and `num::stats` (`bk_dist_*`, `bk_stats_*`, `bk_running_*`). (0.39)
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{invalid, lock, out, put};
use crate::ffi_ecs::{add, find, slice, table, Table};
use crate::ffi_imaging::free_keep;
use crate::ffi_num::{array, arrays, give, nrun, size, BkArray};
use crate::ffi_num_linalg::give_all;
use crate::num::noise::Noise;
use crate::num::random::Generator;
use crate::num::stats::{self, Bins, Distribution, Running, RunningQuantiles, Side, Test};
use crate::num::{AnyArray, Array, DType, NumError};
use crate::BK_OK;
use std::sync::Mutex;

/// `BkDistribution.kind`: the normal distribution; `a` is its mean and `b` its standard deviation.
pub const BK_DIST_NORMAL: u32 = 0;
/// Every number from `a` to `b`, each as likely as the others.
pub const BK_DIST_UNIFORM: u32 = 1;
/// The time until something happens that can happen at any moment: `a` on average.
pub const BK_DIST_EXPONENTIAL: u32 = 2;
/// The gamma distribution; `a` is its shape and `b` its scale.
pub const BK_DIST_GAMMA: u32 = 3;
/// The beta distribution of `a` and `b`, of numbers from 0 to 1.
pub const BK_DIST_BETA: u32 = 4;
/// Student's t distribution with `a` degrees of freedom.
pub const BK_DIST_STUDENT_T: u32 = 5;
/// The chi-squared distribution with `a` degrees of freedom.
pub const BK_DIST_CHI_SQUARED: u32 = 6;
/// The F distribution with `a` and `b` degrees of freedom.
pub const BK_DIST_F: u32 = 7;
/// How many of `a` tries, a whole number up to 2⁵³, succeed if each does with the chance `b`.
pub const BK_DIST_BINOMIAL: u32 = 8;
/// How often something happens in a time in which it does so `a` times on average.
pub const BK_DIST_POISSON: u32 = 9;

/// What `bk_dist_at` and `bk_dist_array` give for an `x`: the density, or for whole numbers only the chance of `x` itself.
pub const BK_DIST_PDF: u32 = 0;
/// The chance of a number that is `x` or less.
pub const BK_DIST_CDF: u32 = 1;
/// The chance of a number over `x`, with its digits when that is small.
pub const BK_DIST_SF: u32 = 2;
/// The number that `BK_DIST_CDF` gives `x` for, or the smallest whole number that it gives `x` or more for.
pub const BK_DIST_QUANTILE: u32 = 3;
/// The number that `BK_DIST_SF` gives `x` for.
pub const BK_DIST_QUANTILE_ABOVE: u32 = 4;

/// `side` of a test, which differences count: those to either side.
pub const BK_SIDE_BOTH: u32 = 0;
/// Only that the first is less.
pub const BK_SIDE_LESS: u32 = 1;
/// Only that the first is greater.
pub const BK_SIDE_GREATER: u32 = 2;

/// A generator of random numbers, NumPy's PCG64. Free with `bk_random_free`.
#[allow(dead_code)]
pub struct BkGenerator {
    _private: [u8; 0],
}

/// Statistics of numbers that come one at a time. Free with `bk_running_free`.
#[allow(dead_code)]
pub struct BkRunning {
    _private: [u8; 0],
}

/// About the quantiles of numbers that come one at a time. Free with `bk_running_quantiles_free`.
#[allow(dead_code)]
pub struct BkRunningQuantiles {
    _private: [u8; 0],
}

/// A distribution of random numbers. One that cannot be, such as a normal one with a negative standard deviation, is `BK_ERR_INVALID` where it is used.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkDistribution {
    /// A `BK_DIST_*`.
    pub kind: u32,
    /// The first number that it needs, as its `BK_DIST_*` says.
    pub a: f64,
    /// The second, or anything.
    pub b: f64,
}

/// What a distribution is like (`bk_dist_info`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkDistributionInfo {
    /// The mean; NaN if it has none.
    pub mean: f64,
    /// The variance; infinite or NaN if it has none.
    pub var: f64,
    /// The smallest number it can have.
    pub low: f64,
    /// The largest.
    pub high: f64,
    /// Not 0 if it has whole numbers only.
    pub discrete: i32,
}

/// Smooth noise of one seed (`bk_noise_at`, `bk_noise_grid`), the same on every system.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkNoise {
    /// The seed.
    pub seed: u64,
    /// How many layers there are, each finer and weaker than the one before: 1 to 32.
    pub layers: u32,
    /// How many times as fine, from 1 to 16; 0 stands for 2. Not used for one layer.
    pub finer: f64,
    /// How many times as strong, over 0 and up to 1; 0 stands for 0.5.
    pub weaker: f64,
}

/// A summary of numbers (`bk_stats_describe`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkSummary {
    /// How many numbers there are.
    pub count: usize,
    /// Their mean.
    pub mean: f64,
    /// The standard deviation of what they are a sample of; NaN for one number.
    pub std: f64,
    /// The smallest.
    pub min: f64,
    /// A quarter of them is under this.
    pub quarter: f64,
    /// Half of them.
    pub median: f64,
    /// Three quarters.
    pub three_quarters: f64,
    /// The largest.
    pub max: f64,
    /// How much further they reach to the right of the mean than to the left. NaN if they are all the same.
    pub skew: f64,
    /// How much of the spread comes from few numbers far out: 0 for a normal distribution.
    pub kurtosis: f64,
}

/// The result of a test.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkTest {
    /// The number that the test is about: a t, F, chi-squared or the like.
    pub statistic: f64,
    /// The chance of such a statistic, or one further out, if there were no difference.
    pub p: f64,
    /// The degrees of freedom, where the test has them; the first of two.
    pub df: f64,
}

/// How two lists go together (`bk_stats_pearson`, `bk_stats_spearman`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkCorrelation {
    /// From -1 over 0 to 1. NaN if one of them is always the same.
    pub r: f64,
    /// The chance of an `r` as far from 0 or further if they had nothing to do with one another.
    pub p: f64,
}

/// A straight line through points (`bk_stats_linear_fit`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkLinearFit {
    /// How much `y` grows for each 1 of `x`.
    pub slope: f64,
    /// `y` where `x` is 0.
    pub intercept: f64,
    /// Pearson's correlation.
    pub r: f64,
    /// The chance of so steep a slope if `y` had nothing to do with `x`.
    pub p: f64,
    /// The standard error of the slope.
    pub slope_error: f64,
    /// The standard error of the intercept.
    pub intercept_error: f64,
}

/// A linear regression with several columns (`bk_stats_regression`). The arrays are new ones, each to be freed with `bk_array_free`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkRegression {
    /// How much of each column makes up `y`: first the constant, if there is one.
    pub coefficients: *mut BkArray,
    /// Their standard errors.
    pub errors: *mut BkArray,
    /// Each over its standard error.
    pub t: *mut BkArray,
    /// The chance of a coefficient so far from 0 if its column had nothing to do with `y`.
    pub p: *mut BkArray,
    /// What is left of each `y`.
    pub residuals: *mut BkArray,
    /// The standard deviation of the residuals.
    pub residual_std: f64,
    /// The part of `y`'s variance (of its squares, without a constant) that is explained.
    pub r_squared: f64,
    /// The same, corrected for the number of columns.
    pub adjusted_r_squared: f64,
    /// How much more the columns explain than chance would.
    pub f: f64,
    /// The chance of so large an `f` if no column had anything to do with `y`.
    pub f_p: f64,
    /// The rows less the coefficients.
    pub df: usize,
}

/// What a `BkRunning` has seen so far (`bk_running_info`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkRunningInfo {
    /// How many numbers there were.
    pub count: u64,
    /// Their mean; NaN for none.
    pub mean: f64,
    /// Their variance; NaN for as many numbers as `ddof` or fewer.
    pub var: f64,
    /// The smallest; infinite for none.
    pub min: f64,
    /// The largest; minus infinite for none.
    pub max: f64,
    /// As in `BkSummary`.
    pub skew: f64,
    /// As in `BkSummary`.
    pub kurtosis: f64,
}

static GENERATORS: Mutex<Option<Table<Generator>>> = Mutex::new(None);
static RUNNING: Mutex<Option<Table<Running>>> = Mutex::new(None);
static QUANTILES: Mutex<Option<Table<RunningQuantiles>>> = Mutex::new(None);

/// An array of real numbers as `f64`.
pub(crate) fn reals(a: *const BkArray) -> Result<Array<f64>, i32> {
    let a = array(a)?;
    if matches!(a.dtype(), DType::C64 | DType::C128) {
        return Err(invalid("this takes real numbers, not complex ones"));
    }
    a.cast::<f64>().map_err(NumError::fail)
}

fn distribution(d: *const BkDistribution) -> Result<Distribution, i32> {
    // SAFETY: the caller promises a null or readable pointer.
    let Some(&BkDistribution { kind, a, b }) = (unsafe { d.as_ref() }) else {
        return Err(crate::ffi_collide::fail(crate::BK_ERR_NULL, "the distribution is null"));
    };
    match kind {
        BK_DIST_NORMAL => Distribution::normal(a, b),
        BK_DIST_UNIFORM => Distribution::uniform(a, b),
        BK_DIST_EXPONENTIAL => Distribution::exponential(a),
        BK_DIST_GAMMA => Distribution::gamma(a, b),
        BK_DIST_BETA => Distribution::beta(a, b),
        BK_DIST_STUDENT_T => Distribution::student_t(a),
        BK_DIST_CHI_SQUARED => Distribution::chi_squared(a),
        BK_DIST_F => Distribution::f(a, b),
        BK_DIST_BINOMIAL if a >= 0.0 && a <= (1u64 << 53) as f64 && a.fract() == 0.0 => {
            Distribution::binomial(a as u64, b)
        }
        BK_DIST_BINOMIAL => return Err(invalid(format!("{a} tries: a whole number up to 2^53 is needed"))),
        BK_DIST_POISSON => Distribution::poisson(a),
        n => return Err(invalid(format!("{n} is no distribution (a BK_DIST_*)"))),
    }
    .map_err(NumError::fail)
}

fn side_of(side: u32) -> Result<Side, i32> {
    Ok(match side {
        BK_SIDE_BOTH => Side::Both,
        BK_SIDE_LESS => Side::Less,
        BK_SIDE_GREATER => Side::Greater,
        n => return Err(invalid(format!("{n} is no BK_SIDE_*"))),
    })
}

fn finish<T: Copy>(o: *mut T, what: &str, f: impl FnOnce() -> Result<T, i32>) -> i32 {
    nrun(|| {
        let o = out(o, what)?;
        *o = f()?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ random numbers

/// Makes a generator from a seed: with the same seed, the same numbers on every system, and the same raw ones as NumPy's `default_rng(seed)`.
#[no_mangle]
pub unsafe extern "C" fn bk_random_new(seed: u64, out_generator: *mut *mut BkGenerator) -> i32 {
    finish(out_generator, "the new generator", || Ok(add(&GENERATORS, Generator::new(seed)) as *mut BkGenerator))
}

/// Makes one of many generators from one seed, each with numbers of its own: one for each thread, say.
#[no_mangle]
pub unsafe extern "C" fn bk_random_stream(seed: u64, index: u32, out_generator: *mut *mut BkGenerator) -> i32 {
    finish(out_generator, "the new generator", || {
        Ok(add(&GENERATORS, Generator::stream(seed, index)) as *mut BkGenerator)
    })
}

/// Makes the generator that `bk_random_state` gave these four numbers of.
#[no_mangle]
pub unsafe extern "C" fn bk_random_from_state(state: *const u64, out_generator: *mut *mut BkGenerator) -> i32 {
    finish(out_generator, "the new generator", || {
        let mut four = [0; 4];
        four.copy_from_slice(slice(state, 4, "state")?);
        Ok(add(&GENERATORS, Generator::from_state(four)) as *mut BkGenerator)
    })
}

/// Writes four numbers that say where the generator is.
#[no_mangle]
pub unsafe extern "C" fn bk_random_state(g: *const BkGenerator, out_state: *mut u64) -> i32 {
    draw(g, out_state.cast::<[u64; 4]>(), |g| Ok(g.state()))
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_random_free(g: *mut BkGenerator) -> i32 {
    if g.is_null() {
        return BK_OK;
    }
    free_keep(&GENERATORS, g as usize, "generator")
}

/// How many generators, `BkRunning` and `BkRunningQuantiles` are live together (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_random_live_handles() -> usize {
    table(&GENERATORS, |t| t.len()) + table(&RUNNING, |t| t.len()) + table(&QUANTILES, |t| t.len())
}

/// Something of a generator's, which goes on by it.
fn draw<T: Copy>(g: *const BkGenerator, o: *mut T, f: impl FnOnce(&mut Generator) -> Result<T, NumError>) -> i32 {
    finish(o, "the result", || {
        let h = find(&GENERATORS, g as usize, "generator")?;
        let mut g = lock(&h);
        f(&mut g).map_err(NumError::fail)
    })
}

/// What something makes with a generator, which goes on by it.
pub(crate) fn with_generator<T>(
    g: *const BkGenerator,
    f: impl FnOnce(&mut Generator) -> Result<T, NumError>,
) -> Result<T, i32> {
    let h = find(&GENERATORS, g as usize, "generator")?;
    let mut g = lock(&h);
    f(&mut g).map_err(NumError::fail)
}

fn draw_array(
    g: *mut BkGenerator,
    o: *mut *mut BkArray,
    f: impl FnOnce(&mut Generator) -> Result<AnyArray, NumError>,
) -> i32 {
    give(o, || {
        let h = find(&GENERATORS, g as usize, "generator")?;
        let mut g = lock(&h);
        f(&mut g).map_err(NumError::fail)
    })
}

/// The next 64 random bits.
#[no_mangle]
pub unsafe extern "C" fn bk_random_bits(g: *mut BkGenerator, out_bits: *mut u64) -> i32 {
    draw(g, out_bits, |g| Ok(g.next_u64()))
}

/// A number from 0 up to but not including 1.
#[no_mangle]
pub unsafe extern "C" fn bk_random_fraction(g: *mut BkGenerator, out_value: *mut f64) -> i32 {
    draw(g, out_value, |g| Ok(g.fraction()))
}

/// A whole number under `n`, each as likely as the others; 0 for an `n` of 0.
#[no_mangle]
pub unsafe extern "C" fn bk_random_below(g: *mut BkGenerator, n: u64, out_value: *mut u64) -> i32 {
    draw(g, out_value, |g| Ok(g.below(n)))
}

/// A number of a distribution.
#[no_mangle]
pub unsafe extern "C" fn bk_random_draw(g: *mut BkGenerator, from: *const BkDistribution, out_value: *mut f64) -> i32 {
    nrun(|| {
        let from = distribution(from)?;
        Ok(draw(g, out_value, |g| Ok(g.draw(&from))))
    })
}

/// An array of numbers of a distribution.
#[no_mangle]
pub unsafe extern "C" fn bk_random_array(
    g: *mut BkGenerator,
    shape: *const usize,
    ndim: usize,
    from: *const BkDistribution,
    out_array: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let (shape, from) = (slice(shape, ndim, "shape")?, distribution(from)?);
        Ok(draw_array(g, out_array, |g| Ok(g.array(shape, &from)?.into())))
    })
}

/// An array of whole numbers (`BK_DTYPE_I64`) from `low` up to but not including `high`.
#[no_mangle]
pub unsafe extern "C" fn bk_random_integers(
    g: *mut BkGenerator,
    shape: *const usize,
    ndim: usize,
    low: i64,
    high: i64,
    out_array: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let shape = slice(shape, ndim, "shape")?;
        Ok(draw_array(g, out_array, |g| Ok(g.integers(shape, low, high)?.into())))
    })
}

/// `k` different places of `n` (a list of `BK_DTYPE_I64`), in random order: with `bk_array_take`, a sample of an array, none twice. All `n` make a shuffle.
#[no_mangle]
pub unsafe extern "C" fn bk_random_sample(
    g: *mut BkGenerator,
    n: usize,
    k: usize,
    out_places: *mut *mut BkArray,
) -> i32 {
    draw_array(g, out_places, |g| Ok(Array::from(g.sample(n, k)?).into()))
}

/// `k` places, each drawn anew, with chances in proportion to a list of `weights`.
#[no_mangle]
pub unsafe extern "C" fn bk_random_weighted(
    g: *mut BkGenerator,
    weights: *const BkArray,
    k: usize,
    out_places: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let weights = reals(weights)?;
        if weights.ndim() != 1 {
            return Err(invalid(format!("the weights are a list, not of shape {:?}", weights.shape())));
        }
        let weights = weights.to_vec();
        Ok(draw_array(g, out_places, |g| Ok(Array::from(g.weighted(&weights, k)?).into())))
    })
}

// ------------------------------------------------------------------ noise

fn noise(n: *const BkNoise) -> Result<Noise, i32> {
    // SAFETY: the caller promises a null or readable pointer.
    let Some(&BkNoise { seed, layers, finer, weaker }) = (unsafe { n.as_ref() }) else {
        return Err(crate::ffi_collide::fail(crate::BK_ERR_NULL, "the noise is null"));
    };
    let or = |x: f64, usual: f64| if x == 0.0 { usual } else { x };
    Noise::new(seed).layered_by(layers, or(finer, 2.0), or(weaker, 0.5)).map_err(NumError::fail)
}

/// The noise at a place in `n` dimensions, 1 to 3: a number from -1 to 1 that changes smoothly with the place, and is 0 at whole places for one layer.
#[no_mangle]
pub unsafe extern "C" fn bk_noise_at(of: *const BkNoise, place: *const f64, n: usize, out_value: *mut f64) -> i32 {
    finish(out_value, "the value", || {
        let of = noise(of)?;
        Ok(match *slice(place, n.min(4), "place")? {
            [x] => of.at(x),
            [x, y] => of.at_2(x, y),
            [x, y, z] => of.at_3(x, y, z),
            _ => return Err(invalid(format!("noise has 1 to 3 dimensions, not {n}"))),
        })
    })
}

/// An array of noise in 1 to 3 dimensions: the first element is at the place `from`, and each next one `step` further along its axis. The last axis is the `x` of
/// `bk_noise_at`, the one before it `y`, and `from`, with `ndim` numbers (null: all 0), has the axes' order.
#[no_mangle]
pub unsafe extern "C" fn bk_noise_grid(
    of: *const BkNoise,
    shape: *const usize,
    ndim: usize,
    from: *const f64,
    step: f64,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let (of, shape) = (noise(of)?, slice(shape, ndim, "shape")?);
        let zeros = [0.0; 3];
        let from = if from.is_null() { &zeros[..ndim.min(3)] } else { slice(from, ndim, "place")? };
        Ok(of.grid(shape, from, step).map_err(NumError::fail)?.into())
    })
}

// ------------------------------------------------------------------ distributions

fn of_distribution(what: u32) -> Result<fn(&Distribution, f64) -> f64, i32> {
    Ok(match what {
        BK_DIST_PDF => Distribution::pdf,
        BK_DIST_CDF => Distribution::cdf,
        BK_DIST_SF => Distribution::sf,
        BK_DIST_QUANTILE => Distribution::quantile,
        BK_DIST_QUANTILE_ABOVE => Distribution::quantile_above,
        n => return Err(invalid(format!("{n} is nothing bk_dist_at gives (BK_DIST_PDF to _QUANTILE_ABOVE)"))),
    })
}

/// A number about a distribution at `x`; `what` is `BK_DIST_PDF` to `BK_DIST_QUANTILE_ABOVE`.
#[no_mangle]
pub unsafe extern "C" fn bk_dist_at(d: *const BkDistribution, what: u32, x: f64, out_value: *mut f64) -> i32 {
    finish(out_value, "the value", || Ok(of_distribution(what)?(&distribution(d)?, x)))
}

/// The same for each element of an array.
#[no_mangle]
pub unsafe extern "C" fn bk_dist_array(
    d: *const BkDistribution,
    what: u32,
    x: *const BkArray,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let (f, d) = (of_distribution(what)?, distribution(d)?);
        Ok(reals(x)?.map(|x| f(&d, x)).map_err(NumError::fail)?.into())
    })
}

/// Says what a distribution is like.
#[no_mangle]
pub unsafe extern "C" fn bk_dist_info(d: *const BkDistribution, out_info: *mut BkDistributionInfo) -> i32 {
    finish(out_info, "the information", || {
        let d = distribution(d)?;
        let (low, high) = d.support();
        Ok(BkDistributionInfo { mean: d.mean(), var: d.var(), low, high, discrete: i32::from(d.is_discrete()) })
    })
}

// ------------------------------------------------------------------ statistics

/// The number that the part `q` of the elements, from 0 to 1, is under, of the whole array (`axis` null), as an array of no dimensions, or of each line along an
/// axis: 0.5 is the median. Between two elements it is taken in proportion. NaN if an element is; `BK_ERR_INVALID` for no elements.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_quantile(
    a: *const BkArray,
    q: f64,
    axis: *const i64,
    out_array: *mut *mut BkArray,
) -> i32 {
    give(out_array, || {
        let a = reals(a)?;
        // SAFETY: the caller promises a null or readable pointer.
        match unsafe { axis.as_ref() } {
            Some(&k) => a.quantile_axis(q, size(k)),
            None => a.quantile(q).map(Array::scalar),
        }
        .map(AnyArray::from)
        .map_err(NumError::fail)
    })
}

/// A summary of an array's elements.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_describe(a: *const BkArray, out_summary: *mut BkSummary) -> i32 {
    finish(out_summary, "the summary", || {
        let s = stats::describe(&reals(a)?).map_err(NumError::fail)?;
        Ok(BkSummary {
            count: s.count,
            mean: s.mean,
            std: s.std,
            min: s.min,
            quarter: s.quarter,
            median: s.median,
            three_quarters: s.three_quarters,
            max: s.max,
            skew: s.skew,
            kurtosis: s.kurtosis,
        })
    })
}

/// Counts how many elements fall into each of a row of bins. With `edges` not null, a list, these are the bins' edges. Else there are `bins` of them, all as
/// wide (0: as many as suit the numbers), over the two numbers of `range`, or, if that is null, from the smallest number to the largest; a `range` needs
/// a number of bins. A number at an edge is in the bin that begins there, and the last bin has its end too. `counts` is of `BK_DTYPE_I64`; there is one edge
/// more than there are bins.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_histogram(
    a: *const BkArray,
    edges: *const BkArray,
    bins: usize,
    range: *const f64,
    out_counts: *mut *mut BkArray,
    out_edges: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let bins = if !edges.is_null() {
            let edges = reals(edges)?;
            if edges.ndim() != 1 {
                return Err(invalid(format!("the edges are a list, not of shape {:?}", edges.shape())));
            }
            Bins::Edges(edges.to_vec())
        } else if !range.is_null() {
            let r = slice(range, 2, "range")?;
            Bins::Range(bins, r[0], r[1])
        } else if bins == 0 {
            Bins::Auto
        } else {
            Bins::Count(bins)
        };
        let h = stats::histogram(&reals(a)?, &bins).map_err(NumError::fail)?;
        give_all([out_counts, out_edges], [h.counts.into(), h.edges.into()]);
        Ok(BK_OK)
    })
}

/// The covariances of the rows of a table, which has a row for each thing measured and a column for each time: a square table. `ddof` is 1 for a sample, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_covariance(a: *const BkArray, ddof: usize, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || Ok(stats::covariance(&reals(a)?, ddof).map_err(NumError::fail)?.into()))
}

/// Pearson's correlations of the rows of such a table.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_correlations(a: *const BkArray, out_array: *mut *mut BkArray) -> i32 {
    give(out_array, || Ok(stats::correlations(&reals(a)?).map_err(NumError::fail)?.into()))
}

/// Pearson's correlation: how near the points (x, y) are to a straight line.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_pearson(x: *const BkArray, y: *const BkArray, out_result: *mut BkCorrelation) -> i32 {
    finish(out_result, "the correlation", || {
        let c = stats::pearson(&reals(x)?, &reals(y)?).map_err(NumError::fail)?;
        Ok(BkCorrelation { r: c.r, p: c.p })
    })
}

/// Spearman's correlation, of the ranks: how surely one grows as the other does, on a line or not.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_spearman(
    x: *const BkArray,
    y: *const BkArray,
    out_result: *mut BkCorrelation,
) -> i32 {
    finish(out_result, "the correlation", || {
        let c = stats::spearman(&reals(x)?, &reals(y)?).map_err(NumError::fail)?;
        Ok(BkCorrelation { r: c.r, p: c.p })
    })
}

/// The straight line that is nearest to points: the least sum of squares of the distances up and down.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_linear_fit(x: *const BkArray, y: *const BkArray, out_fit: *mut BkLinearFit) -> i32 {
    finish(out_fit, "the line", || {
        let l = stats::linear_fit(&reals(x)?, &reals(y)?).map_err(NumError::fail)?;
        Ok(BkLinearFit {
            slope: l.slope,
            intercept: l.intercept,
            r: l.r,
            p: l.p,
            slope_error: l.slope_error,
            intercept_error: l.intercept_error,
        })
    })
}

/// How much each column of a table `x` makes up of the list `y`, which has a number for each row; with `constant` not 0, a constant too.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_regression(
    x: *const BkArray,
    y: *const BkArray,
    constant: i32,
    out_regression: *mut BkRegression,
) -> i32 {
    finish(out_regression, "the regression", || {
        let r = stats::regression(&reals(x)?, &reals(y)?, constant != 0).map_err(NumError::fail)?;
        let new = |a: Array<f64>| add(&crate::ffi_num::ARRAYS, a.into()) as *mut BkArray;
        Ok(BkRegression {
            coefficients: new(r.coefficients),
            errors: new(r.errors),
            t: new(r.t),
            p: new(r.p),
            residuals: new(r.residuals),
            residual_std: r.residual_std,
            r_squared: r.r_squared,
            adjusted_r_squared: r.adjusted_r_squared,
            f: r.f,
            f_p: r.f_p,
            df: r.df,
        })
    })
}

// ------------------------------------------------------------------ tests

fn tested(o: *mut BkTest, f: impl FnOnce() -> Result<Result<Test, NumError>, i32>) -> i32 {
    finish(o, "the result", || {
        let t = f()?.map_err(NumError::fail)?;
        Ok(BkTest { statistic: t.statistic, p: t.p, df: t.df })
    })
}

/// Student's t test of whether numbers are a sample of something with a certain mean. `side` is a `BK_SIDE_*`.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_t_test(a: *const BkArray, mean: f64, side: u32, out_test: *mut BkTest) -> i32 {
    tested(out_test, || Ok(stats::t_test(&reals(a)?, mean, side_of(side)?)))
}

/// Whether two samples are of things with the same mean: Student's test with `same_variance` not 0, else Welch's.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_t_test_two(
    a: *const BkArray,
    b: *const BkArray,
    same_variance: i32,
    side: u32,
    out_test: *mut BkTest,
) -> i32 {
    tested(out_test, || Ok(stats::t_test_two(&reals(a)?, &reals(b)?, same_variance != 0, side_of(side)?)))
}

/// Whether pairs of numbers, such as before and after, differ on average.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_t_test_pairs(
    a: *const BkArray,
    b: *const BkArray,
    side: u32,
    out_test: *mut BkTest,
) -> i32 {
    tested(out_test, || Ok(stats::t_test_pairs(&reals(a)?, &reals(b)?, side_of(side)?)))
}

/// The interval that has the mean of what numbers are a sample of with the chance `confidence`, such as 0.95.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_mean_interval(
    a: *const BkArray,
    confidence: f64,
    out_low: *mut f64,
    out_high: *mut f64,
) -> i32 {
    nrun(|| {
        let (l, h) = (out(out_low, "the low end")?, out(out_high, "the high end")?);
        (*l, *h) = stats::mean_interval(&reals(a)?, confidence).map_err(NumError::fail)?;
        Ok(BK_OK)
    })
}

/// Whether counts are as expected (`expected` null: all the same), by chi squared.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_chi_squared_test(
    observed: *const BkArray,
    expected: *const BkArray,
    out_test: *mut BkTest,
) -> i32 {
    tested(out_test, || {
        let expected = if expected.is_null() { None } else { Some(reals(expected)?) };
        Ok(stats::chi_squared_test(&reals(observed)?, expected.as_ref()))
    })
}

/// Whether the rows and columns of a table of counts have to do with each other, by chi squared. With `corrected` not 0, Yates' correction for a table of 2 by 2.
/// `out_expected` (null is fine) gets how many would be expected in each place if they had not.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_chi_squared_table(
    counts: *const BkArray,
    corrected: i32,
    out_test: *mut BkTest,
    out_expected: *mut *mut BkArray,
) -> i32 {
    tested(out_test, || {
        Ok(stats::chi_squared_table(&reals(counts)?, corrected != 0).map(|t| {
            give_all([out_expected], [t.expected.into()]);
            t.test
        }))
    })
}

/// Whether `n` samples are of things with the same mean (the one-way analysis of variance).
#[no_mangle]
pub unsafe extern "C" fn bk_stats_anova(samples: *const *const BkArray, n: usize, out_test: *mut BkTest) -> i32 {
    tested(out_test, || {
        arrays(samples, n)?; // (all alive)
        let all = slice(samples, n, "list of samples")?.iter().map(|&a| reals(a)).collect::<Result<Vec<_>, _>>()?;
        Ok(stats::anova(&all.iter().collect::<Vec<_>>()))
    })
}

/// Whether numbers of one sample are mostly larger than those of another, by their ranks (Mann and Whitney's U).
#[no_mangle]
pub unsafe extern "C" fn bk_stats_mann_whitney(
    a: *const BkArray,
    b: *const BkArray,
    side: u32,
    out_test: *mut BkTest,
) -> i32 {
    tested(out_test, || Ok(stats::mann_whitney(&reals(a)?, &reals(b)?, side_of(side)?)))
}

/// Whether the differences of pairs are mostly on one side of 0, by their ranks (Wilcoxon's signed-rank test).
#[no_mangle]
pub unsafe extern "C" fn bk_stats_wilcoxon(differences: *const BkArray, side: u32, out_test: *mut BkTest) -> i32 {
    tested(out_test, || Ok(stats::wilcoxon(&reals(differences)?, side_of(side)?)))
}

/// Whether numbers are of a distribution (Kolmogorov and Smirnov's test).
#[no_mangle]
pub unsafe extern "C" fn bk_stats_ks_test(a: *const BkArray, d: *const BkDistribution, out_test: *mut BkTest) -> i32 {
    tested(out_test, || Ok(stats::ks_test(&reals(a)?, &distribution(d)?)))
}

/// Whether two samples are of the same distribution.
#[no_mangle]
pub unsafe extern "C" fn bk_stats_ks_test_two(a: *const BkArray, b: *const BkArray, out_test: *mut BkTest) -> i32 {
    tested(out_test, || Ok(stats::ks_test_two(&reals(a)?, &reals(b)?)))
}

// ------------------------------------------------------------------ running statistics

/// Makes statistics of no numbers yet: count, mean, variance and extremes in little memory, however many come.
#[no_mangle]
pub unsafe extern "C" fn bk_running_new(out_running: *mut *mut BkRunning) -> i32 {
    finish(out_running, "the new statistics", || Ok(add(&RUNNING, Running::new()) as *mut BkRunning))
}

/// Takes `n` more numbers.
#[no_mangle]
pub unsafe extern "C" fn bk_running_push(r: *mut BkRunning, numbers: *const f64, n: usize) -> i32 {
    nrun(|| {
        let h = find(&RUNNING, r as usize, "running statistics")?;
        lock(&h).extend(slice(numbers, n, "numbers")?.iter().copied());
        Ok(BK_OK)
    })
}

/// Takes all the numbers that `other` has had.
#[no_mangle]
pub unsafe extern "C" fn bk_running_merge(r: *mut BkRunning, other: *const BkRunning) -> i32 {
    nrun(|| {
        let h = find(&RUNNING, r as usize, "running statistics")?;
        let o = *lock(&*find(&RUNNING, other as usize, "running statistics")?);
        lock(&h).merge(&o);
        Ok(BK_OK)
    })
}

/// Says what they are so far. `ddof` is for the variance: 1 for a sample, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_running_info(r: *const BkRunning, ddof: u64, out_info: *mut BkRunningInfo) -> i32 {
    finish(out_info, "the information", || {
        let r = *lock(&*find(&RUNNING, r as usize, "running statistics")?);
        Ok(BkRunningInfo {
            count: r.count(),
            mean: r.mean(),
            var: r.var(ddof),
            min: r.min(),
            max: r.max(),
            skew: r.skew(),
            kurtosis: r.kurtosis(),
        })
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_running_free(r: *mut BkRunning) -> i32 {
    if r.is_null() {
        return BK_OK;
    }
    free_keep(&RUNNING, r as usize, "running statistics")
}

/// Makes quantiles of no numbers yet. `size`, from 20 to 10,000 (0: 200), says how exact: twice as large is twice as exact or more, and takes twice the memory.
#[no_mangle]
pub unsafe extern "C" fn bk_running_quantiles_new(size: usize, out_quantiles: *mut *mut BkRunningQuantiles) -> i32 {
    finish(out_quantiles, "the new quantiles", || {
        let q = RunningQuantiles::with_size(if size == 0 { 200 } else { size }).map_err(NumError::fail)?;
        Ok(add(&QUANTILES, q) as *mut BkRunningQuantiles)
    })
}

/// Takes `n` more numbers. After a NaN, all quantiles are NaN.
#[no_mangle]
pub unsafe extern "C" fn bk_running_quantiles_push(r: *mut BkRunningQuantiles, numbers: *const f64, n: usize) -> i32 {
    nrun(|| {
        let h = find(&QUANTILES, r as usize, "running quantiles")?;
        lock(&h).extend(slice(numbers, n, "numbers")?.iter().copied());
        Ok(BK_OK)
    })
}

/// Takes all that `other` has had.
#[no_mangle]
pub unsafe extern "C" fn bk_running_quantiles_merge(
    r: *mut BkRunningQuantiles,
    other: *const BkRunningQuantiles,
) -> i32 {
    nrun(|| {
        let h = find(&QUANTILES, r as usize, "running quantiles")?;
        let o = lock(&*find(&QUANTILES, other as usize, "running quantiles")?).clone();
        lock(&h).merge(&o);
        Ok(BK_OK)
    })
}

/// About the number that the part `q` of them, from 0 to 1, is under; NaN for no numbers, or another `q`. `out_count` (null is fine) gets how many there were.
#[no_mangle]
pub unsafe extern "C" fn bk_running_quantiles_at(
    r: *const BkRunningQuantiles,
    q: f64,
    out_value: *mut f64,
    out_count: *mut u64,
) -> i32 {
    finish(out_value, "the quantile", || {
        let h = find(&QUANTILES, r as usize, "running quantiles")?;
        let r = lock(&h);
        put(out_count, r.count());
        Ok(r.quantile(q))
    })
}

/// About which part of the numbers is at `x` or less; NaN for no numbers.
#[no_mangle]
pub unsafe extern "C" fn bk_running_quantiles_part_under(
    r: *const BkRunningQuantiles,
    x: f64,
    out_part: *mut f64,
) -> i32 {
    finish(out_part, "the part", || Ok(lock(&*find(&QUANTILES, r as usize, "running quantiles")?).part_under(x)))
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_running_quantiles_free(r: *mut BkRunningQuantiles) -> i32 {
    if r.is_null() {
        return BK_OK;
    }
    free_keep(&QUANTILES, r as usize, "running quantiles")
}
