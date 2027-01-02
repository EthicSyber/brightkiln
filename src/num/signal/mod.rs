//! Signals: numbers taken at regular times, such as sound, vibrations, heartbeats, prices or the readings of a sensor (since 0.40).
//!
//! | | |
//! |---|---|
//! | let some frequencies through and hold back others | [`Filter`] |
//! | which frequencies there are, and when | [`power_spectrum`], [`spectrogram`] |
//! | take a signal apart into frequencies over time, change them, and put it together again | [`stft`], [`istft`] |
//! | fade out the ends of a piece | [`Window`] |
//! | where the peaks are | [`Peaks`] |
//! | smooth without flattening the peaks, and slopes of noisy values | [`smooth`], [`smooth_derivative`] |
//! | follow something by noisy measurements | [`Kalman`] |
//!
//! ```
//! use brightkiln::num::{signal::{Band, Filter, Peaks}, Array};
//!
//! // a heartbeat of 1.2 Hz with the hum of the mains, 250 times a second
//! let wave = |t: f64, f: f64| (std::f64::consts::TAU * f * t).sin();
//! let x = Array::from((0..2500).map(|i| f64::from(i) / 250.0).map(|t| wave(t, 1.2) + 0.5 * wave(t, 50.0)).collect::<Vec<_>>());
//! let clean = Filter::butterworth(4, Band::Low(10.0), 250.0)?.apply_both(&x)?;
//! let beats = Peaks::new().height(0.5).find(&clean)?;
//! assert_eq!(beats.len(), 12); // in ten seconds
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```
//!
//! Frequencies are in the units of `rate`, which is how many numbers there are to one unit of time: with 44,100 numbers a second they are in hertz, up to half of that. The names of SciPy's `scipy.signal` are given where they differ.
//! Everything is worked out in `f64`, and the bits are the same on every system. Arrays of several dimensions hold a signal in each of their last lines (`axis=-1`), where nothing else is said.

mod design;
mod filter;
mod peaks;
mod smooth;
mod spectrum;
mod track;
mod window;

pub use filter::{Band, Filter, RunningFilter};
pub use peaks::{Peak, Peaks};
pub use smooth::{smooth, smooth_derivative};
pub use spectrum::{istft, power_spectrum, spectrogram, stft, Pieces, PowerSpectrum, Spectrogram};
pub use track::{Kalman, Track};
pub use window::Window;

use super::array::room;
use super::{Array, NumError, Real};

/// The numbers of an array as `f64`, in order.
fn numbers<T: Real>(x: &Array<T>) -> Result<Vec<f64>, NumError> {
    let mut v = room(x.len())?;
    v.extend(x.iter().map(T::to_f64));
    Ok(v)
}

/// What `f` makes of each of the last lines, each as long as the line was.
fn each_line<T: Real>(
    x: &Array<T>,
    mut f: impl FnMut(&mut Vec<f64>) -> Result<(), NumError>,
) -> Result<Array<f64>, NumError> {
    let Some(&n) = x.shape().last() else {
        return Err(NumError::invalid("a signal is a list of numbers, not a single one"));
    };
    let all = numbers(x)?;
    if n == 0 || all.is_empty() {
        return Array::new(x.shape(), all);
    }
    let mut out = room(all.len())?;
    let mut line: Vec<f64> = room(n)?;
    for l in all.chunks_exact(n) {
        line.clear();
        line.extend_from_slice(l);
        f(&mut line)?;
        out.extend_from_slice(&line);
    }
    Array::new(x.shape(), out)
}

/// One signal.
fn one_line<T: Real>(x: &Array<T>) -> Result<Vec<f64>, NumError> {
    if x.ndim() != 1 {
        return Err(NumError::invalid(format!("one signal is wanted here, not an array of shape {:?}", x.shape())));
    }
    numbers(x)
}

fn good_rate(rate: f64) -> Result<(), NumError> {
    if rate > 0.0 && rate.is_finite() {
        Ok(())
    } else {
        Err(NumError::invalid(format!("{rate} numbers to a unit of time")))
    }
}
