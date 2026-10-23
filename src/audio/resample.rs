//! Sample-rate conversion by windowed-sinc interpolation.
//!
//! Each output frame is a weighted sum of the input frames around its position. The weights are a sinc function (the
//! ideal low-pass filter) shaped by a Blackman-Harris window, 16 zero-crossings each side. When the rate goes *down*
//! the sinc is stretched so frequencies the new rate cannot hold are filtered out first (without that they would fold
//! back as aliasing). The weights are normalised to add up to exactly 1, so a constant (DC) level passes unchanged.

use std::f64::consts::PI;

/// Zero crossings of the sinc on each side of the centre (the quality/cost knob).
const LOBES: f64 = 16.0;

fn kernel(x: f64, cutoff: f64, half: f64) -> f64 {
    let r = x / half;
    if r.abs() >= 1.0 {
        return 0.0;
    }
    let a = PI * cutoff * x;
    let sinc = if a.abs() < 1e-12 { 1.0 } else { a.sin() / a };
    let window = 0.35875 + 0.48829 * (PI * r).cos() + 0.14128 * (2.0 * PI * r).cos() + 0.01168 * (3.0 * PI * r).cos();
    cutoff * sinc * window
}

/// Convert interleaved `input` (with `channels` channels) from `from` Hz to `to` Hz. The output has
/// `round(frames * to / from)` frames.
pub fn resample(input: &[f32], channels: usize, from: u32, to: u32) -> Vec<f32> {
    if from == to || input.is_empty() || channels == 0 {
        return input.to_vec();
    }
    let frames_in = input.len() / channels;
    let frames_out = ((frames_in as u128 * to as u128 + from as u128 / 2) / from as u128) as usize;
    let ratio = from as f64 / to as f64; // source frames per output frame
    let cutoff = (to as f64 / from as f64).min(1.0);
    let half = LOBES / cutoff;
    let mut out = vec![0.0f32; frames_out * channels];
    let mut weights: Vec<f64> = Vec::new();
    for n in 0..frames_out {
        let pos = n as f64 * ratio;
        let first = (pos - half).ceil() as i64;
        let last = (pos + half).floor() as i64;
        weights.clear();
        let mut sum = 0.0;
        for k in first..=last {
            let w = kernel(k as f64 - pos, cutoff, half);
            weights.push(w);
            sum += w;
        }
        let inv = if sum.abs() > 1e-12 { 1.0 / sum } else { 0.0 };
        for c in 0..channels {
            let mut acc = 0.0;
            for (i, k) in (first..=last).enumerate() {
                if k >= 0 && (k as usize) < frames_in {
                    acc += weights[i] * input[k as usize * channels + c] as f64;
                }
            }
            out[n * channels + c] = (acc * inv) as f32;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::goertzel;

    fn sine(freq: f64, rate: u32, frames: usize) -> Vec<f32> {
        (0..frames).map(|i| (0.5 * (2.0 * PI * freq * i as f64 / rate as f64).sin()) as f32).collect()
    }

    #[test]
    fn the_same_rate_is_a_copy() {
        let x = sine(440.0, 44100, 1000);
        assert_eq!(resample(&x, 1, 44100, 44100), x);
    }

    #[test]
    fn the_length_follows_the_ratio() {
        for (from, to, frames, want) in [
            (44100, 48000, 44100, 48000),
            (48000, 44100, 48000, 44100),
            (22050, 44100, 1000, 2000),
            (44100, 8000, 44100, 8000),
            (8000, 44100, 3, 17),
        ] {
            assert_eq!(resample(&vec![0.0; frames], 1, from, to).len(), want, "{from} -> {to}");
        }
    }

    #[test]
    fn a_tone_keeps_its_pitch_and_loudness_going_up_and_down() {
        let x = sine(1000.0, 44100, 44100);
        let up = resample(&x, 1, 44100, 48000);
        assert!((goertzel(&up[2000..40000], 48000, 1000.0) - 0.5).abs() < 0.01);
        let down = resample(&x, 1, 44100, 16000);
        assert!((goertzel(&down[800..15000], 16000, 1000.0) - 0.5).abs() < 0.01);
    }

    #[test]
    fn frequencies_the_new_rate_cannot_hold_are_filtered_out_not_aliased() {
        // 15 kHz at 44.1 kHz down to 16 kHz (Nyquist 8 kHz) would fold to 1 kHz if it were not filtered
        let down = resample(&sine(15000.0, 44100, 44100), 1, 44100, 16000);
        let inner = &down[800..15000];
        assert!(goertzel(inner, 16000, 1000.0) < 0.01, "aliased energy {}", goertzel(inner, 16000, 1000.0));
        let rms = (inner.iter().map(|s| s * s).sum::<f32>() / inner.len() as f32).sqrt();
        assert!(rms < 0.01, "rms {rms}");
    }

    #[test]
    fn a_constant_level_passes_unchanged() {
        let y = resample(&vec![0.7; 5000], 1, 44100, 48000);
        assert!(y[100..y.len() - 100].iter().all(|v| (v - 0.7).abs() < 1e-4));
    }

    #[test]
    fn channels_stay_separate() {
        let l = sine(500.0, 22050, 4000);
        let r = sine(1500.0, 22050, 4000);
        let inter: Vec<f32> = l.iter().zip(&r).flat_map(|(a, b)| [*a, *b]).collect();
        let out = resample(&inter, 2, 22050, 44100);
        let (ol, or): (Vec<f32>, Vec<f32>) =
            (out.iter().step_by(2).copied().collect(), out.iter().skip(1).step_by(2).copied().collect());
        assert!(goertzel(&ol[500..7000], 44100, 500.0) > 0.45 && goertzel(&ol[500..7000], 44100, 1500.0) < 0.01);
        assert!(goertzel(&or[500..7000], 44100, 1500.0) > 0.45 && goertzel(&or[500..7000], 44100, 500.0) < 0.01);
    }

    #[test]
    fn going_up_and_back_down_returns_close_to_the_original() {
        let x = sine(2000.0, 44100, 8000);
        let back = resample(&resample(&x, 1, 44100, 48000), 1, 48000, 44100);
        assert_eq!(back.len(), x.len());
        let err = x[500..7500].iter().zip(&back[500..7500]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(err < 0.01, "max error {err}");
    }

    #[test]
    fn very_short_input_is_fine() {
        assert_eq!(resample(&[0.5], 1, 8000, 44100).len(), 6);
        assert!(resample(&[], 1, 8000, 44100).is_empty());
    }
}
