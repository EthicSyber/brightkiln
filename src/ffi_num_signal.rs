//! The C API of `num::signal`: filters (`bk_filter_*`), spectra, peaks and smoothing (`bk_signal_*`), and following by measurements (`bk_kalman_*`). (0.40)
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{invalid, lock, out, put};
use crate::ffi_ecs::{add, find, slice, table, Table};
use crate::ffi_imaging::free_keep;
use crate::ffi_num::{array, give, nrun, BkArray};
use crate::ffi_num_linalg::give_all;
use crate::ffi_num_stats::reals;
use crate::num::signal::{self, Band, Filter, Kalman, Peaks, Pieces, RunningFilter, Window};
use crate::num::{Array, Complex, NumError};
use crate::BK_OK;
use std::sync::Mutex;

/// `BkTaper.kind`: half a wave, from 0 to 1 and back (Hann's).
pub const BK_TAPER_HANN: u32 = 0;
/// None: all 1.
pub const BK_TAPER_RECTANGLE: u32 = 1;
/// One that does not go down to 0, but hides the nearest frequencies better.
pub const BK_TAPER_HAMMING: u32 = 2;
/// Hides what is 58 dB weaker, and blurs more.
pub const BK_TAPER_BLACKMAN: u32 = 3;
/// Hides what is 92 dB weaker.
pub const BK_TAPER_BLACKMAN_HARRIS: u32 = 4;
/// For reading off how strong a frequency is, wherever it falls.
pub const BK_TAPER_FLAT_TOP: u32 = 5;
/// Kaiser's with the number `BkTaper.number`: 0 is a rectangle, and 14 a strong one.
pub const BK_TAPER_KAISER: u32 = 6;
/// A bell curve whose standard deviation is so many numbers of the signal.
pub const BK_TAPER_GAUSS: u32 = 7;
/// Flat, with half waves at the ends that take this part of the whole, from 0 to 1 (Tukey's).
pub const BK_TAPER_TUKEY: u32 = 8;
/// Kaiser's, as strong as it needs to be to hide what is so many decibels weaker.
pub const BK_TAPER_HIDING: u32 = 9;

/// `band` of a filter: what is below `low` comes through (`high` is not used).
pub const BK_BAND_LOW: u32 = 0;
/// What is above `low` (`high` is not used).
pub const BK_BAND_HIGH: u32 = 1;
/// What is from `low` to `high`.
pub const BK_BAND_PASS: u32 = 2;
/// All but that.
pub const BK_BAND_STOP: u32 = 3;

/// `kind` of `bk_filter_new`: the one that is flattest in its band (Butterworth's). `decibels` is not used.
pub const BK_DESIGN_BUTTERWORTH: u32 = 0;
/// One that cuts more sharply, with ripples of so many decibels in its band (Chebyshev's first kind).
pub const BK_DESIGN_CHEBYSHEV: u32 = 1;
/// One that is flat in its band, and holds back the rest by at least so many decibels (Chebyshev's second kind).
pub const BK_DESIGN_CHEBYSHEV_STOP: u32 = 2;

/// How the ends of a piece of a signal are faded. All zeros is Hann's window.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkTaper {
    /// A `BK_TAPER_*`.
    pub kind: u32,
    /// The number that some of them need.
    pub number: f64,
}

/// How a signal is cut into pieces, for its spectrum.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkPieces {
    /// How many numbers each has: powers of two are quickest.
    pub length: usize,
    /// How many numbers the next one begins after the one before; 0 stands for half the length.
    pub step: usize,
    /// How its ends are faded.
    pub taper: BkTaper,
}

/// A filter: lets some frequencies through and holds back others. Free with `bk_filter_free`. It never changes, so threads can share it.
#[allow(dead_code)]
pub struct BkFilter {
    _private: [u8; 0],
}

/// A filter at work on a signal that comes in bit by bit. Free with `bk_running_filter_free`.
#[allow(dead_code)]
pub struct BkRunningFilter {
    _private: [u8; 0],
}

/// Follows something by noisy measurements (Kalman's filter). Free with `bk_kalman_free`.
#[allow(dead_code)]
pub struct BkKalman {
    _private: [u8; 0],
}

static FILTERS: Mutex<Option<Table<Filter>>> = Mutex::new(None);
static RUNNING: Mutex<Option<Table<RunningFilter>>> = Mutex::new(None);
static KALMANS: Mutex<Option<Table<Kalman>>> = Mutex::new(None);

fn taper(t: BkTaper) -> Result<Window, i32> {
    Ok(match t.kind {
        BK_TAPER_HANN => Window::Hann,
        BK_TAPER_RECTANGLE => Window::Rectangle,
        BK_TAPER_HAMMING => Window::Hamming,
        BK_TAPER_BLACKMAN => Window::Blackman,
        BK_TAPER_BLACKMAN_HARRIS => Window::BlackmanHarris,
        BK_TAPER_FLAT_TOP => Window::FlatTop,
        BK_TAPER_KAISER => Window::Kaiser(t.number),
        BK_TAPER_GAUSS => Window::Gauss(t.number),
        BK_TAPER_TUKEY => Window::Tukey(t.number),
        BK_TAPER_HIDING => Window::hiding(t.number),
        n => return Err(invalid(format!("{n} is no BK_TAPER_*"))),
    })
}

fn band_of(band: u32, low: f64, high: f64) -> Result<Band, i32> {
    Ok(match band {
        BK_BAND_LOW => Band::Low(low),
        BK_BAND_HIGH => Band::High(low),
        BK_BAND_PASS => Band::Pass(low, high),
        BK_BAND_STOP => Band::Stop(low, high),
        n => return Err(invalid(format!("{n} is no BK_BAND_*"))),
    })
}

fn pieces_of(p: *const BkPieces) -> Result<Pieces, i32> {
    // SAFETY: the caller promises a null or readable pointer.
    let Some(p) = (unsafe { p.as_ref() }) else {
        return Err(crate::ffi_collide::fail(crate::BK_ERR_NULL, "the pieces are null"));
    };
    let all = Pieces::new(p.length).window(taper(p.taper)?);
    Ok(if p.step == 0 { all } else { all.step(p.step) })
}

// ------------------------------------------------------------------ filters

/// The `n` numbers of a window; if `periodic` is not 0 the first `n` of one for `n + 1`, as pieces of a signal need it.
#[no_mangle]
pub unsafe extern "C" fn bk_signal_taper(
    kind: u32,
    number: f64,
    n: usize,
    periodic: i32,
    out_numbers: *mut *mut BkArray,
) -> i32 {
    give(out_numbers, || {
        let w = taper(BkTaper { kind, number })?;
        let all = if periodic != 0 { w.periodic(n) } else { w.values(n) };
        Ok(Array::from(all.map_err(NumError::fail)?).into())
    })
}

fn make(o: *mut *mut BkFilter, f: impl FnOnce() -> Result<Filter, i32>) -> i32 {
    nrun(|| {
        let o = out(o, "the new filter")?;
        *o = add(&FILTERS, f()?) as *mut BkFilter;
        Ok(BK_OK)
    })
}

/// Designs a filter of a kind (a `BK_DESIGN_*`) and an order, 1 to 50; a higher one cuts more sharply and rings longer. The `band` is a `BK_BAND_*`, and its edges are in the units of `rate`, which is how many numbers there are to a unit of time.
#[no_mangle]
pub unsafe extern "C" fn bk_filter_new(
    kind: u32,
    order: usize,
    decibels: f64,
    band: u32,
    low: f64,
    high: f64,
    rate: f64,
    out_filter: *mut *mut BkFilter,
) -> i32 {
    make(out_filter, || {
        let band = band_of(band, low, high)?;
        match kind {
            BK_DESIGN_BUTTERWORTH => Filter::butterworth(order, band, rate),
            BK_DESIGN_CHEBYSHEV => Filter::chebyshev(order, decibels, band, rate),
            BK_DESIGN_CHEBYSHEV_STOP => Filter::chebyshev_stop(order, decibels, band, rate),
            n => return Err(invalid(format!("{n} is no kind of filter"))),
        }
        .map_err(NumError::fail)
    })
}

/// A filter that takes out one frequency; `quality` is that divided by the width of what goes with it, such as 30.
#[no_mangle]
pub unsafe extern "C" fn bk_filter_notch(
    frequency: f64,
    quality: f64,
    rate: f64,
    out_filter: *mut *mut BkFilter,
) -> i32 {
    make(out_filter, || Filter::notch(frequency, quality, rate).map_err(NumError::fail))
}

/// A filter that weighs the last `many` numbers (an FIR filter): every frequency is late by the same `(many - 1) / 2` numbers. `taper` null is Hamming's.
#[no_mangle]
pub unsafe extern "C" fn bk_filter_weights(
    many: usize,
    band: u32,
    low: f64,
    high: f64,
    rate: f64,
    taper: *const BkTaper,
    out_filter: *mut *mut BkFilter,
) -> i32 {
    make(out_filter, || {
        // SAFETY: the caller promises a null or readable pointer.
        let window = unsafe { taper.as_ref() }.map_or(Ok(Window::Hamming), |t| self::taper(*t))?;
        Filter::weights(many, band_of(band, low, high)?, rate, window).map_err(NumError::fail)
    })
}

/// A filter from coefficients: `a[0] y[n] = b[0] x[n] + b[1] x[n - 1] + ... - a[1] y[n - 1] - ...`.
#[no_mangle]
pub unsafe extern "C" fn bk_filter_ratio(
    b: *const f64,
    n_b: usize,
    a: *const f64,
    n_a: usize,
    out_filter: *mut *mut BkFilter,
) -> i32 {
    make(out_filter, || Filter::ratio(slice(b, n_b, "b")?, slice(a, n_a, "a")?).map_err(NumError::fail))
}

/// A filter from `n` sections one after the other, each with the 6 numbers `b0, b1, b2, a0, a1, a2`.
#[no_mangle]
pub unsafe extern "C" fn bk_filter_from_sections(
    sections: *const f64,
    n: usize,
    out_filter: *mut *mut BkFilter,
) -> i32 {
    make(out_filter, || {
        let many = n.checked_mul(6).ok_or_else(|| invalid("too many sections"))?;
        let all: Vec<[f64; 6]> =
            slice(sections, many, "sections")?.chunks_exact(6).map(|s| std::array::from_fn(|i| s[i])).collect();
        Filter::from_sections(&all).map_err(NumError::fail)
    })
}

/// Frees a filter. Null is fine.
#[no_mangle]
pub unsafe extern "C" fn bk_filter_free(f: *mut BkFilter) -> i32 {
    if f.is_null() {
        return BK_OK;
    }
    free_keep(&FILTERS, f as usize, "filter")
}

/// How many `BkFilter`, `BkRunningFilter` and `BkKalman` are not freed yet.
#[no_mangle]
pub extern "C" fn bk_signal_live_handles() -> usize {
    table(&FILTERS, |t| t.len()) + table(&RUNNING, |t| t.len()) + table(&KALMANS, |t| t.len())
}

fn filter(f: *const BkFilter) -> Result<Filter, i32> {
    let h = find(&FILTERS, f as usize, "filter")?;
    let f = lock(&h).clone();
    Ok(f)
}

/// What a filter is made of: its sections, in rows of `b0, b1, b2, 1, a1, a2` (none for one from weights or coefficients), its coefficients `b` and `a` (none for one in sections), and whether it comes to rest. Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_filter_parts(
    f: *const BkFilter,
    out_sections: *mut *mut BkArray,
    out_b: *mut *mut BkArray,
    out_a: *mut *mut BkArray,
    out_stable: *mut i32,
) -> i32 {
    nrun(|| {
        let f = filter(f)?;
        let sections = f.sections().unwrap_or_default();
        let sections = Array::new(&[sections.len(), 6], sections.concat()).map_err(NumError::fail)?;
        let (b, a) = f.coefficients().unwrap_or_default();
        put(out_stable, i32::from(f.is_stable()));
        give_all(
            [out_sections, out_b, out_a],
            [sections.into(), Array::from(b.to_vec()).into(), Array::from(a.to_vec()).into()],
        );
        Ok(BK_OK)
    })
}

/// What comes out for waves of these frequencies, as complex numbers (`BK_DTYPE_C128`): how much of each, and by how much of a turn it is late.
#[no_mangle]
pub unsafe extern "C" fn bk_filter_response(
    f: *const BkFilter,
    frequencies: *const BkArray,
    rate: f64,
    out_response: *mut *mut BkArray,
) -> i32 {
    give(out_response, || {
        let at = reals(frequencies)?;
        let all = filter(f)?.response(&at.to_vec(), rate).map_err(NumError::fail)?;
        Ok(Array::new(at.shape(), all).map_err(NumError::fail)?.into())
    })
}

/// A signal as it comes out of a filter, each number from those before it; in an array of several dimensions each last line is one. If `both_ways` is not 0 it goes over it forwards and then backwards, so that nothing is late.
#[no_mangle]
pub unsafe extern "C" fn bk_filter_apply(
    f: *const BkFilter,
    x: *const BkArray,
    both_ways: i32,
    out_signal: *mut *mut BkArray,
) -> i32 {
    give(out_signal, || {
        let (f, x) = (filter(f)?, reals(x)?);
        let y = if both_ways != 0 { f.apply_both(&x) } else { f.apply(&x) };
        Ok(y.map_err(NumError::fail)?.into())
    })
}

/// A filter that remembers what came before, for a signal that comes in bit by bit. The filter itself may be freed then.
#[no_mangle]
pub unsafe extern "C" fn bk_running_filter_new(f: *const BkFilter, out_running: *mut *mut BkRunningFilter) -> i32 {
    nrun(|| {
        let o = out(out_running, "the new running filter")?;
        *o = add(&RUNNING, filter(f)?.run()) as *mut BkRunningFilter;
        Ok(BK_OK)
    })
}

/// Frees a running filter. Null is fine.
#[no_mangle]
pub unsafe extern "C" fn bk_running_filter_free(f: *mut BkRunningFilter) -> i32 {
    if f.is_null() {
        return BK_OK;
    }
    free_keep(&RUNNING, f as usize, "running filter")
}

/// Takes the next `n` numbers in, and writes as many that come out to `out_numbers`, which may be the same place.
#[no_mangle]
pub unsafe extern "C" fn bk_running_filter_push(
    f: *mut BkRunningFilter,
    numbers: *const f64,
    n: usize,
    out_numbers: *mut f64,
) -> i32 {
    nrun(|| {
        let h = find(&RUNNING, f as usize, "running filter")?;
        let mut f = lock(&h);
        slice(numbers, n, "numbers")?;
        slice(out_numbers, n, "place for the numbers")?;
        for i in 0..n {
            // SAFETY: the caller promises `n` numbers at both; they may be the same, so there are no slices of them here.
            unsafe { out_numbers.add(i).write(f.push(numbers.add(i).read())) };
        }
        Ok(BK_OK)
    })
}

/// As if the signal had been `x` forever, so that it does not start with a jump. NaN forgets what came before, as if it had been 0.
#[no_mangle]
pub unsafe extern "C" fn bk_running_filter_settle(f: *mut BkRunningFilter, x: f64) -> i32 {
    nrun(|| {
        let h = find(&RUNNING, f as usize, "running filter")?;
        let mut f = lock(&h);
        if x.is_nan() {
            f.clear();
        } else {
            f.settle(x);
        }
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ spectra, peaks, smoothing

/// How strong each frequency of a signal is, as the mean over its pieces (Welch's way): the frequencies, and the power for each unit of frequency. Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_signal_power_spectrum(
    x: *const BkArray,
    rate: f64,
    pieces: *const BkPieces,
    out_frequencies: *mut *mut BkArray,
    out_power: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let s = signal::power_spectrum(&reals(x)?, rate, &pieces_of(pieces)?).map_err(NumError::fail)?;
        give_all([out_frequencies, out_power], [s.frequencies.into(), s.power.into()]);
        Ok(BK_OK)
    })
}

/// How strong each frequency is at each time: the frequencies, the times of the middles of the pieces, and the power, with a row for each frequency and a column for each time. Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_signal_spectrogram(
    x: *const BkArray,
    rate: f64,
    pieces: *const BkPieces,
    out_frequencies: *mut *mut BkArray,
    out_times: *mut *mut BkArray,
    out_power: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let s = signal::spectrogram(&reals(x)?, rate, &pieces_of(pieces)?).map_err(NumError::fail)?;
        give_all([out_frequencies, out_times, out_power], [s.frequencies.into(), s.times.into(), s.power.into()]);
        Ok(BK_OK)
    })
}

/// The Fourier transforms of the pieces of a signal (`BK_DTYPE_C128`), with a row for each frequency and a column for each piece; piece `k` has its middle at number `k * step`. `bk_signal_istft` puts them together again.
#[no_mangle]
pub unsafe extern "C" fn bk_signal_stft(
    x: *const BkArray,
    pieces: *const BkPieces,
    out_transforms: *mut *mut BkArray,
) -> i32 {
    give(out_transforms, || Ok(signal::stft(&reals(x)?, &pieces_of(pieces)?).map_err(NumError::fail)?.into()))
}

/// The signal of `n` numbers whose `bk_signal_stft`, with the same pieces, is nearest to this one.
#[no_mangle]
pub unsafe extern "C" fn bk_signal_istft(
    transforms: *const BkArray,
    pieces: *const BkPieces,
    n: usize,
    out_signal: *mut *mut BkArray,
) -> i32 {
    give(out_signal, || {
        let s = array(transforms)?.cast::<Complex<f64>>().map_err(NumError::fail)?;
        Ok(signal::istft(&s, &pieces_of(pieces)?, n).map_err(NumError::fail)?.into())
    })
}

/// The peaks of a signal: where they are (`BK_DTYPE_I64`), and for each a row with its height, its prominence, its width, and where that begins and ends. Only those at least as high, as prominent and as wide (NaN: any), and not nearer to each other than `distance` (0: any). Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_signal_peaks(
    x: *const BkArray,
    height: f64,
    prominence: f64,
    width: f64,
    distance: usize,
    out_which: *mut *mut BkArray,
    out_measures: *mut *mut BkArray,
) -> i32 {
    nrun(|| {
        let mut p = Peaks::new().distance(distance);
        if !height.is_nan() {
            p = p.height(height);
        }
        if !prominence.is_nan() {
            p = p.prominence(prominence);
        }
        if !width.is_nan() {
            p = p.width(width);
        }
        let all = p.find(&reals(x)?).map_err(NumError::fail)?;
        let which = Array::from(all.iter().map(|p| p.index as i64).collect::<Vec<_>>());
        let rows = all.iter().flat_map(|p| [p.height, p.prominence, p.width, p.left, p.right]).collect();
        let rows = Array::new(&[all.len(), 5], rows).map_err(NumError::fail)?;
        give_all([out_which, out_measures], [which.into(), rows.into()]);
        Ok(BK_OK)
    })
}

/// Smooths a signal by polynomials of a degree through each `window` numbers, an odd number (Savitzky and Golay's way), or gives their slope (`derivative` 1), bend (2) and so on, for numbers that are `spacing` apart. In an array of several dimensions each last line is a signal.
#[no_mangle]
pub unsafe extern "C" fn bk_signal_smooth(
    x: *const BkArray,
    window: usize,
    degree: usize,
    derivative: usize,
    spacing: f64,
    out_signal: *mut *mut BkArray,
) -> i32 {
    give(out_signal, || {
        let y = signal::smooth_derivative(&reals(x)?, window, degree, derivative, spacing);
        Ok(y.map_err(NumError::fail)?.into())
    })
}

// ------------------------------------------------------------------ following by measurements

fn kalman(o: *mut *mut BkKalman, f: impl FnOnce() -> Result<Kalman, i32>) -> i32 {
    nrun(|| {
        let o = out(o, "the new filter")?;
        *o = add(&KALMANS, f()?) as *mut BkKalman;
        Ok(BK_OK)
    })
}

/// Runs a call that looks at one, or changes it.
fn with<T>(k: *const BkKalman, f: impl FnOnce(&mut Kalman) -> Result<T, i32>) -> Result<T, i32> {
    let h = find(&KALMANS, k as usize, "Kalman filter")?;
    let mut k = lock(&h);
    f(&mut k)
}

/// For any model. With `n` numbers in a state and `m` in a measurement: the next state is `step` (`n` by `n`) times the last one, and a measurement is `sees` (`m` by `n`) times the state; `drift` (`n` by `n`) says how much a state changes by itself, and `noise` (`m` by `m`) how far measurements are off, as covariances.
#[no_mangle]
pub unsafe extern "C" fn bk_kalman_new(
    step: *const BkArray,
    sees: *const BkArray,
    drift: *const BkArray,
    noise: *const BkArray,
    out_kalman: *mut *mut BkKalman,
) -> i32 {
    kalman(out_kalman, || {
        Kalman::new(&reals(step)?, &reals(sees)?, &reals(drift)?, &reals(noise)?).map_err(NumError::fail)
    })
}

/// For something that moves in `dims` directions and whose place is measured every `time`. A state has the place and then the speed for each direction. `drift` is how much the speed changes in a unit of time, and `noise` how far measurements are off, as standard deviations.
#[no_mangle]
pub unsafe extern "C" fn bk_kalman_motion(
    dims: usize,
    time: f64,
    drift: f64,
    noise: f64,
    out_kalman: *mut *mut BkKalman,
) -> i32 {
    kalman(out_kalman, || Kalman::motion(dims, time, drift, noise).map_err(NumError::fail))
}

/// A copy, which goes on from the same place.
#[no_mangle]
pub unsafe extern "C" fn bk_kalman_clone(k: *const BkKalman, out_kalman: *mut *mut BkKalman) -> i32 {
    kalman(out_kalman, || with(k, |k| Ok(k.clone())))
}

/// Frees one. Null is fine.
#[no_mangle]
pub unsafe extern "C" fn bk_kalman_free(k: *mut BkKalman) -> i32 {
    if k.is_null() {
        return BK_OK;
    }
    free_keep(&KALMANS, k as usize, "Kalman filter")
}

/// Begins at a state (`n` numbers), with how sure it is, as a covariance (`n` by `n`).
#[no_mangle]
pub unsafe extern "C" fn bk_kalman_start(k: *mut BkKalman, state: *const f64, n: usize, spread: *const BkArray) -> i32 {
    nrun(|| {
        let (state, spread) = (slice(state, n, "state")?.to_vec(), reals(spread)?);
        with(k, |k| k.start(&state, &spread).map_err(NumError::fail))?;
        Ok(BK_OK)
    })
}

/// Moves on by one step, as far as that is known without a measurement.
#[no_mangle]
pub unsafe extern "C" fn bk_kalman_predict(k: *mut BkKalman) -> i32 {
    nrun(|| {
        with(k, |k| {
            k.predict();
            Ok(BK_OK)
        })
    })
}

/// Takes a measurement in, of `m` numbers; NaN stands for what was not seen. If it fails nothing changes.
#[no_mangle]
pub unsafe extern "C" fn bk_kalman_update(k: *mut BkKalman, seen: *const f64, m: usize) -> i32 {
    nrun(|| {
        let seen = slice(seen, m, "measurement")?;
        with(k, |k| k.update(seen).map_err(NumError::fail))?;
        Ok(BK_OK)
    })
}

/// The state, how sure it is, as a covariance, and the logarithm of how likely the measurements so far were. Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_kalman_state(
    k: *const BkKalman,
    out_state: *mut *mut BkArray,
    out_spread: *mut *mut BkArray,
    out_likelihood: *mut f64,
) -> i32 {
    nrun(|| {
        with(k, |k| {
            let n = k.state().len();
            let spread = Array::new(&[n, n], k.spread().to_vec()).map_err(NumError::fail)?;
            put(out_likelihood, k.likelihood());
            give_all([out_state, out_spread], [Array::from(k.state().to_vec()).into(), spread.into()]);
            Ok(BK_OK)
        })
    })
}

/// The states at all measurements (a row for each), how sure each is, as a covariance, and the logarithm of how likely the measurements are. It begins at the present state, which is the one at the first measurement, and stays as it is. If `back` is not 0, each state is from all measurements, also those after it. Null: not wanted.
#[no_mangle]
pub unsafe extern "C" fn bk_kalman_follow(
    k: *const BkKalman,
    seen: *const BkArray,
    back: i32,
    out_states: *mut *mut BkArray,
    out_spreads: *mut *mut BkArray,
    out_likelihood: *mut f64,
) -> i32 {
    nrun(|| {
        let (seen, k) = (reals(seen)?, with(k, |k| Ok(k.clone()))?);
        let t = if back != 0 { k.smooth(&seen) } else { k.follow(&seen) }.map_err(NumError::fail)?;
        put(out_likelihood, t.likelihood);
        give_all([out_states, out_spreads], [t.states.into(), t.spreads.into()]);
        Ok(BK_OK)
    })
}
