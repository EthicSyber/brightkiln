//! Which frequencies a signal has: over all of it, and piece by piece.

use super::super::array::room;
use super::super::element::Complex;
use super::super::fft::{irfft, rfft};
use super::super::{Array, NumError, Real};
use super::{good_rate, one_line, Window};

/// How a signal is cut into pieces: how long each is, how far the next one begins after it, and how its ends are faded.
///
/// Long pieces tell near frequencies apart, short ones tell when something happened.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pieces {
    /// How many numbers each has. The quickest lengths have small factors only, such as powers of two.
    pub length: usize,
    /// How many numbers the next one begins after the one before.
    pub step: usize,
    /// How its ends are faded.
    pub window: Window,
}

impl Pieces {
    /// Pieces that each begin in the middle of the one before, faded with [`Window::Hann`].
    pub fn new(length: usize) -> Pieces {
        Pieces { length, step: (length / 2).max(1), window: Window::Hann }
    }

    /// Another step.
    pub fn step(mut self, step: usize) -> Pieces {
        self.step = step;
        self
    }

    /// Another window.
    pub fn window(mut self, window: Window) -> Pieces {
        self.window = window;
        self
    }

    fn check(&self) -> Result<(), NumError> {
        if self.length == 0 || self.step == 0 {
            return Err(NumError::invalid(format!("pieces of {} numbers, {} apart", self.length, self.step)));
        }
        Ok(())
    }
}

/// How strong each frequency is, from [`power_spectrum`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PowerSpectrum {
    /// From 0 to half of the rate.
    pub frequencies: Array<f64>,
    /// The power for each unit of frequency: added up over the frequencies, times the step between them, it is the mean square of the signal around its mean.
    pub power: Array<f64>,
}

/// How strong each frequency is at each time, from [`spectrogram`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Spectrogram {
    /// The frequencies of the rows, from 0 to half of the rate.
    pub frequencies: Array<f64>,
    /// The times of the columns: the middle of each piece.
    pub times: Array<f64>,
    /// The power for each unit of frequency, with a row for each frequency and a column for each time, as a heat map takes it.
    pub power: Array<f64>,
}

/// How strong each frequency of a signal is, as the mean over its pieces, which takes the noise out of it (Welch's way, `welch` in SciPy). Each piece's mean is taken away first. Longer pieces show finer steps of frequency, more of them less noise. A
/// signal shorter than a piece is one piece.
///
/// ```
/// use brightkiln::num::{signal::{power_spectrum, Pieces}, Array};
/// // a wave of 50 Hz and height 2, 1,000 numbers a second
/// let x = Array::from((0..4000).map(|i| 2.0 * (std::f64::consts::TAU * 0.05 * f64::from(i)).sin()).collect::<Vec<_>>());
/// let s = power_spectrum(&x, 1000.0, &Pieces::new(500))?;
/// assert_eq!(s.frequencies.get(&[s.power.argmax()?]), Some(50.0));
/// // half of the height squared
/// assert!((s.power.iter().sum::<f64>() * 2.0 - 2.0).abs() < 1e-9);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn power_spectrum<T: Real>(x: &Array<T>, rate: f64, pieces: &Pieces) -> Result<PowerSpectrum, NumError> {
    let Spectrogram { frequencies, power, .. } = spectrogram(x, rate, pieces)?;
    let &[rows, columns] = power.shape() else { return Err(NumError::invalid("no spectrum")) };
    let v = power.to_vec();
    let mut mean = room(rows)?;
    mean.extend(v.chunks_exact(columns.max(1)).map(|r| r.iter().sum::<f64>() / columns as f64));
    Ok(PowerSpectrum { frequencies, power: Array::from(mean) })
}

/// How strong each frequency is over time: the power of each piece of a signal, without its mean. It shows songs of birds, speech, or a machine that goes out of step. A signal shorter than a piece is one piece; what is left over at the end is not looked at.
///
/// ```
/// use brightkiln::num::{chart::{Chart, Series}, signal::{spectrogram, Pieces}, Array};
/// // a tone that rises
/// let x = Array::from((0..8000).map(|i| f64::from(i) / 8000.0).map(|t| (4000.0 * t * (1.0 + t)).sin()).collect::<Vec<_>>());
/// let s = spectrogram(&x, 8000.0, &Pieces::new(256))?;
/// assert_eq!(s.power.shape(), [129, 61]);
/// let mut c = Chart::new();
/// c.add(Series::heat_map(&s.power).extent(0.0, 1.0, 0.0, 4000.0))?;
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn spectrogram<T: Real>(x: &Array<T>, rate: f64, pieces: &Pieces) -> Result<Spectrogram, NumError> {
    good_rate(rate)?;
    pieces.check()?;
    let x = one_line(x)?;
    if x.is_empty() {
        return Err(NumError::invalid("a spectrum of no numbers"));
    }
    let length = pieces.length.min(x.len());
    let w = pieces.window.periodic(length)?;
    let size = rate * w.iter().map(|w| w * w).sum::<f64>();
    let many = (x.len() - length) / pieces.step + 1;
    let all = cut(&x, many, |k| (k * pieces.step) as isize, &w, true)?;
    let bins = length / 2 + 1;
    let all = rfft(&Array::new(&[many, length], all)?, None, -1)?.to_vec();
    let mut power = room(bins * many)?;
    for f in 0..bins {
        // what is not at 0 or in the middle stands for two, above and below 0
        let twice = if f == 0 || 2 * f == length { 1.0 } else { 2.0 };
        power.extend((0..many).map(|k| {
            let c = all[k * bins + f];
            (c.re * c.re + c.im * c.im) * twice / size
        }));
    }
    let (mut frequencies, mut times) = (room(bins)?, room(many)?);
    frequencies.extend((0..bins).map(|f| f as f64 * rate / length as f64));
    times.extend((0..many).map(|k| ((k * pieces.step) as f64 + length as f64 * 0.5) / rate));
    Ok(Spectrogram {
        frequencies: Array::from(frequencies),
        times: Array::from(times),
        power: Array::new(&[bins, many], power)?,
    })
}

/// The pieces one after the other, each times the window. Beyond the ends are zeros.
fn cut(x: &[f64], many: usize, at: impl Fn(usize) -> isize, w: &[f64], centred: bool) -> Result<Vec<f64>, NumError> {
    let n = w.len();
    let mut all = room(many.saturating_mul(n))?;
    for k in 0..many {
        let from = at(k);
        let number = |i: usize| usize::try_from(from + i as isize).ok().and_then(|i| x.get(i)).copied().unwrap_or(0.0);
        let mean = if centred { (0..n).map(number).sum::<f64>() / n as f64 } else { 0.0 };
        all.extend((0..n).map(|i| (number(i) - mean) * w[i]));
    }
    Ok(all)
}

/// The Fourier transforms of the pieces of a signal, with a row for each frequency and a column for each piece, to be changed and put together again by [`istft`]. Piece `k` has its middle at number `k * step`, so there are
/// pieces over both ends, with zeros beyond them.
///
/// ```
/// use brightkiln::num::{signal::{istft, stft, Pieces}, Array};
/// let x = Array::from((0..1000).map(|i| (f64::from(i) * 0.3).sin()).collect::<Vec<_>>());
/// let p = Pieces::new(64);
/// let s = stft(&x, &p)?;
/// assert_eq!(s.shape(), [33, 33]);
/// let back = istft(&s, &p, 1000)?;
/// assert!(back.iter().zip(x.iter()).all(|(a, b)| (a - b).abs() < 1e-14));
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn stft<T: Real>(x: &Array<T>, pieces: &Pieces) -> Result<Array<Complex<f64>>, NumError> {
    pieces.check()?;
    let x = one_line(x)?;
    let w = pieces.window.periodic(pieces.length)?;
    let many = columns(x.len(), pieces.step);
    let half = (pieces.length / 2) as isize;
    let all = cut(&x, many, |k| middle(k, pieces.step) as isize - half, &w, false)?;
    let all = rfft(&Array::new(&[many, pieces.length], all)?, None, -1)?;
    Ok(all.transpose())
}

/// Where piece `k` has its middle; beyond what there can be, if the step is.
fn middle(k: usize, step: usize) -> usize {
    k.saturating_mul(step).min(isize::MAX as usize / 2)
}

/// So many pieces that the last one has its middle at the end or after it.
fn columns(n: usize, step: usize) -> usize {
    n.div_ceil(step).saturating_add(1)
}

/// The signal of `n` numbers whose [`stft`], with the same pieces, is nearest to this one; if nothing was changed in it, the signal that it was made of.
///
/// An error if the pieces leave numbers out: the step has to be smaller than the length, or the window must not go down to 0.
pub fn istft(s: &Array<Complex<f64>>, pieces: &Pieces, n: usize) -> Result<Array<f64>, NumError> {
    pieces.check()?;
    let (bins, many) = (pieces.length / 2 + 1, columns(n, pieces.step));
    if s.shape() != [bins, many] {
        return Err(NumError::invalid(format!(
            "transforms of shape {:?}, where these pieces of {n} numbers have [{bins}, {many}]",
            s.shape()
        )));
    }
    if n > many.saturating_mul(pieces.length) {
        return Err(NumError::invalid("these pieces leave numbers out: they have to overlap"));
    }
    let w = pieces.window.periodic(pieces.length)?;
    let all = irfft(&s.transpose(), Some(pieces.length), -1)?.to_vec();
    let half = pieces.length / 2;
    let (mut x, mut size): (Vec<f64>, Vec<f64>) = (room(n)?, room(n)?);
    x.resize(n, 0.0);
    size.resize(n, 0.0);
    for (k, piece) in all.chunks_exact(pieces.length).enumerate() {
        for (i, v) in piece.iter().enumerate() {
            if let Some(at) = (middle(k, pieces.step) + i).checked_sub(half).filter(|at| *at < n) {
                x[at] += v * w[i];
                size[at] += w[i] * w[i];
            }
        }
    }
    if let Some(i) = size.iter().position(|s| *s <= 1e-10) {
        return Err(NumError::invalid(format!("these pieces leave out number {i}: they have to overlap more")));
    }
    x.iter_mut().zip(&size).for_each(|(x, s)| *x /= s);
    Ok(Array::from(x))
}
