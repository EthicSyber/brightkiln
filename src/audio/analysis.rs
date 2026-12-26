//! Measuring audio: spectrum, the strength of one frequency, and the strongest frequency.
//!
//! [`spectrum`] and [`goertzel`] take the samples of **one channel**. The samples of a stereo buffer are interleaved (left,
//! right, left, ...), and given as they are they measure wrong frequencies without an error: mix them down first
//! (`buffer.to_channels(1)`).

use super::AudioBuffer;
use std::f64::consts::PI;

/// The largest FFT size accepted.
pub const BK_AUDIO_MAX_FFT_SIZE: usize = 1 << 20;

/// In-place radix-2 FFT. `re` and `im` must have the same power-of-two length.
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    // the twiddle factors, computed directly (not by repeated multiplication, which drifts for big transforms)
    let twiddle: Vec<(f64, f64)> =
        (0..n / 2).map(|k| (-2.0 * PI * k as f64 / n as f64).sin_cos()).map(|(s, c)| (c, s)).collect();
    let mut len = 2;
    while len <= n {
        let stride = n / len;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (cr, ci) = twiddle[k * stride];
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

fn hann(n: usize, size: usize) -> f64 {
    0.5 - 0.5 * (2.0 * PI * n as f64 / size as f64).cos()
}

/// Refuses an FFT size [`spectrum`] does not take.
pub(crate) fn check_size(size: usize) -> Result<(), super::AudioError> {
    if !size.is_power_of_two() || !(2..=BK_AUDIO_MAX_FFT_SIZE).contains(&size) {
        return Err(format!("the FFT size must be a power of two from 2 to {BK_AUDIO_MAX_FFT_SIZE}, not {size}").into());
    }
    Ok(())
}

/// The magnitude spectrum of the first `size` samples of one channel (zero-padded if there are fewer), as
/// `size / 2 + 1` values for the frequencies 0, rate/size, 2*rate/size, ... up to half the sample rate. A Hann window
/// is applied and the scale is such that a full-scale sine wave reads about 1.0. `size` must be a power of two from 2
/// to 2^20.
pub fn spectrum(samples: &[f32], size: usize) -> Result<Vec<f32>, super::AudioError> {
    check_size(size)?;
    let mut re: Vec<f64> = (0..size).map(|i| samples.get(i).map_or(0.0, |&s| s as f64) * hann(i, size)).collect();
    let mut im = vec![0.0; size];
    fft(&mut re, &mut im);
    let window_sum: f64 = (0..size).map(|i| hann(i, size)).sum();
    Ok((0..=size / 2).map(|k| (2.0 * (re[k] * re[k] + im[k] * im[k]).sqrt() / window_sum) as f32).collect())
}

/// The strength of one channel's component at `freq_hz` (a Hann-windowed single-frequency transform, so any frequency can be
/// asked about, not just FFT bin centres). A full-scale sine at exactly that frequency reads about 1.0. 0 for fewer than two
/// samples, a rate of 0 or a frequency that is not a number.
pub fn goertzel(samples: &[f32], sample_rate: u32, freq_hz: f64) -> f32 {
    let n = samples.len();
    let step = 2.0 * PI * freq_hz / sample_rate as f64;
    if n < 2 || !(step * n as f64).is_finite() {
        return 0.0; // (a window of one sample weighs nothing)
    }
    let (mut re, mut im, mut window_sum) = (0.0, 0.0, 0.0);
    for (i, &s) in samples.iter().enumerate() {
        let w = hann(i, n);
        let (sin, cos) = (step * i as f64).sin_cos();
        re += s as f64 * w * cos;
        im -= s as f64 * w * sin;
        window_sum += w;
    }
    (2.0 * (re * re + im * im).sqrt() / window_sum) as f32
}

/// The strongest frequency in the audio (channels averaged), measured over up to 65536 frames from the middle, with
/// the peak refined to better than a bin. That is the strongest component, which in the sound of an instrument can be an
/// overtone rather than the note played. None if the audio is too short (under 256 frames) or silent.
pub fn dominant_frequency(buf: &AudioBuffer) -> Option<f32> {
    let frames = buf.frames();
    let size = (1usize << (usize::BITS - 1 - frames.clamp(1, 1 << 16).leading_zeros())).min(1 << 16);
    if frames < 256 || size < 256 {
        return None;
    }
    let c = buf.channels() as usize;
    let start = (frames - size) / 2;
    let mono: Vec<f32> =
        (start..start + size).map(|i| buf.samples()[i * c..(i + 1) * c].iter().sum::<f32>() / c as f32).collect();
    let mags = spectrum(&mono, size).ok()?;
    let (k, &peak) = mags.iter().enumerate().skip(1).take(size / 2 - 2).max_by(|a, b| a.1.total_cmp(b.1))?;
    if peak.is_nan() || peak < 1e-5 {
        return None;
    }
    // parabolic interpolation on the log magnitudes around the peak
    let (a, b, c3) = ((mags[k - 1].max(1e-12) as f64).ln(), (peak as f64).ln(), (mags[k + 1].max(1e-12) as f64).ln());
    let denom = a - 2.0 * b + c3;
    let delta = if denom.abs() < 1e-12 || !denom.is_finite() { 0.0 } else { (0.5 * (a - c3) / denom).clamp(-0.5, 0.5) };
    Some(((k as f64 + delta) * buf.sample_rate() as f64 / size as f64) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f64, rate: u32, frames: usize, amp: f32) -> Vec<f32> {
        (0..frames).map(|i| amp * (2.0 * PI * freq * i as f64 / rate as f64).sin() as f32).collect()
    }

    #[test]
    fn the_spectrum_peaks_at_the_sines_bin_and_reads_its_amplitude() {
        let s = sine(1000.0, 8192, 8192, 0.5); // exactly bin 1000 of an 8192-point FFT at 8192 Hz
        let mags = spectrum(&s, 8192).unwrap();
        let (k, &peak) = mags.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
        assert_eq!(k, 1000);
        assert!((peak - 0.5).abs() < 0.01, "amplitude {peak}");
        assert!(mags[3000] < 1e-4, "nothing elsewhere");
    }

    #[test]
    fn the_fft_matches_a_slow_direct_transform() {
        let x: Vec<f64> = (0..64).map(|i| ((i * 7 % 13) as f64 - 6.0) / 6.0).collect();
        let mut re = x.clone();
        let mut im = vec![0.0; 64];
        fft(&mut re, &mut im);
        for k in 0..64 {
            let (mut dr, mut di) = (0.0, 0.0);
            for (n, v) in x.iter().enumerate() {
                let a = -2.0 * PI * (k * n) as f64 / 64.0;
                dr += v * a.cos();
                di += v * a.sin();
            }
            assert!((re[k] - dr).abs() < 1e-9 && (im[k] - di).abs() < 1e-9, "bin {k}");
        }
    }

    #[test]
    fn bad_sizes_are_errors() {
        for bad in [0, 1, 3, 1000, BK_AUDIO_MAX_FFT_SIZE * 2] {
            assert!(spectrum(&[0.0; 4], bad).is_err(), "{bad}");
        }
        assert_eq!(spectrum(&[], 8).unwrap().len(), 5, "short input is zero-padded");
    }

    #[test]
    fn goertzel_finds_any_frequency_not_only_bin_centres() {
        let s = sine(1234.5, 44100, 20000, 0.8);
        assert!((goertzel(&s, 44100, 1234.5) - 0.8).abs() < 0.02);
        assert!(goertzel(&s, 44100, 3000.0) < 0.01);
        assert_eq!(goertzel(&[], 44100, 100.0), 0.0);
        assert_eq!(goertzel(&s, 44100, f64::NAN), 0.0);
        // these were not a number
        assert_eq!(goertzel(&[1.0], 44100, 100.0), 0.0);
        assert_eq!(goertzel(&s, 1, f64::MAX), 0.0);
        assert_eq!(goertzel(&s, 0, 0.0), 0.0);
    }

    #[test]
    fn the_dominant_frequency_is_found_to_a_fraction_of_a_hertz() {
        for (f, rate) in [(440.0, 44100u32), (1000.3, 48000), (97.5, 22050), (5000.0, 16000)] {
            let b = AudioBuffer::from_samples(rate, 1, sine(f, rate, rate as usize, 0.5)).unwrap();
            let got = dominant_frequency(&b).unwrap() as f64;
            assert!((got - f).abs() < 0.5, "wanted {f}, got {got}");
        }
    }

    #[test]
    fn short_and_silent_audio_have_no_dominant_frequency() {
        assert!(
            dominant_frequency(&AudioBuffer::from_samples(44100, 1, sine(440.0, 44100, 100, 0.5)).unwrap()).is_none()
        );
        assert!(dominant_frequency(&AudioBuffer::silence(44100, 1, 5000).unwrap()).is_none());
        assert!(dominant_frequency(&AudioBuffer::new(44100, 1).unwrap()).is_none());
    }

    #[test]
    fn samples_as_large_as_they_get_never_give_a_frequency_that_is_not_a_number() {
        for channels in [1u16, 2] {
            let s: Vec<f32> =
                (0..4096).map(|i| if i / channels as usize % 8 < 4 { f32::MAX } else { -f32::MAX }).collect();
            let f = dominant_frequency(&AudioBuffer::from_samples(8000, channels, s).unwrap());
            assert!(f.is_none_or(|f| f.is_finite()), "{f:?}");
        }
    }
}
