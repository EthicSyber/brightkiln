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
    let mut r = StreamResampler::new(channels, from, to);
    r.push(input);
    r.finish();
    let mut out = Vec::new();
    r.pull(&mut out, usize::MAX);
    out
}

/// The same conversion as [`resample`], done a piece at a time: input is pushed as it arrives and output pulled as soon
/// as the input it depends on is there. Pushing all of a sound and pulling everything gives exactly the samples
/// `resample` gives, however the input and output are split up. It can start part way through (see [`seek`]), and
/// then gives the same samples from there as converting the whole sound would.
///
/// [`seek`]: StreamResampler::seek
pub(crate) struct StreamResampler {
    channels: usize,
    from: u32,
    to: u32,
    ratio: f64,
    cutoff: f64,
    half: f64,
    /// Input frames held, starting with input frame `base`.
    input: Vec<f32>,
    base: u64,
    /// The next output frame.
    next: u64,
    /// The input's length, once its end has been reached.
    total_in: Option<u64>,
    weights: Vec<f64>,
}

impl StreamResampler {
    pub fn new(channels: usize, from: u32, to: u32) -> Self {
        let cutoff = (to as f64 / from as f64).min(1.0);
        StreamResampler {
            channels,
            from,
            to,
            ratio: from as f64 / to as f64,
            cutoff,
            half: LOBES / cutoff,
            input: Vec::new(),
            base: 0,
            next: 0,
            total_in: None,
            weights: Vec::new(),
        }
    }

    fn passthrough(&self) -> bool {
        self.from == self.to
    }

    /// The first input frame output frame `n` reads (it may be before the start).
    fn first_needed(&self, n: u64) -> i64 {
        if self.passthrough() {
            return n as i64;
        }
        (n as f64 * self.ratio - self.half).ceil() as i64
    }

    /// Starts again at output frame `n`. Returns the input frame to give next (the caller seeks its decoder there,
    /// then calls [`set_input_start`] with where the decoder really is).
    ///
    /// [`set_input_start`]: StreamResampler::set_input_start
    pub fn seek(&mut self, n: u64) -> u64 {
        self.next = n;
        self.input.clear();
        self.total_in = None;
        self.base = self.first_needed(n).max(0) as u64;
        self.base
    }

    /// Where the input given next really starts (a decoder asked to seek past its end stops at its end).
    pub fn set_input_start(&mut self, at: u64) {
        self.base = at;
    }

    pub fn push(&mut self, frames: &[f32]) {
        self.input.extend_from_slice(frames);
    }

    /// The input has ended (all of it has been pushed).
    pub fn finish(&mut self) {
        self.total_in = Some(self.base + (self.input.len() / self.channels) as u64);
    }

    pub fn finished(&self) -> bool {
        self.total_in.is_some()
    }

    /// How many output frames there are in all, once the input's end is known.
    pub fn total_out(&self) -> Option<u64> {
        let t = self.total_in?;
        if self.passthrough() {
            return Some(t);
        }
        Some(((t as u128 * self.to as u128 + self.from as u128 / 2) / self.from as u128) as u64)
    }

    /// Whether every output frame has been pulled.
    pub fn done(&self) -> bool {
        self.total_out().is_some_and(|t| self.next >= t)
    }

    /// Appends up to `max` output frames whose input is all there. Returns how many.
    pub fn pull(&mut self, out: &mut Vec<f32>, max: usize) -> usize {
        let ch = self.channels;
        let have = self.base + (self.input.len() / ch) as u64; // one past the last input frame held
        let limit = self.total_out();
        let mut made = 0;
        if self.passthrough() {
            let start = (self.next - self.base) as usize;
            let mut n = (have - self.next).min(max as u64) as usize;
            if let Some(t) = limit {
                n = n.min(t.saturating_sub(self.next) as usize);
            }
            out.extend_from_slice(&self.input[start * ch..(start + n) * ch]);
            self.next += n as u64;
            made = n;
        } else {
            while made < max {
                let n = self.next;
                if limit.is_some_and(|t| n >= t) {
                    break;
                }
                let pos = n as f64 * self.ratio;
                let first = (pos - self.half).ceil() as i64;
                let last = (pos + self.half).floor() as i64;
                // every input frame this output reads must be here (or past the end of the input)
                if self.total_in.is_none() && last >= have as i64 {
                    break;
                }
                let frames_in = self.total_in.unwrap_or(u64::MAX);
                self.weights.clear();
                let mut sum = 0.0;
                for k in first..=last {
                    let w = kernel(k as f64 - pos, self.cutoff, self.half);
                    self.weights.push(w);
                    sum += w;
                }
                let inv = if sum.abs() > 1e-12 { 1.0 / sum } else { 0.0 };
                for c in 0..ch {
                    let mut acc = 0.0;
                    for (i, k) in (first..=last).enumerate() {
                        if k >= 0 && (k as u64) < frames_in && (k as u64) >= self.base && (k as u64) < have {
                            acc += self.weights[i] * self.input[(k as u64 - self.base) as usize * ch + c] as f64;
                        }
                    }
                    out.push((acc * inv) as f32);
                }
                self.next += 1;
                made += 1;
            }
        }
        // let go of input no later output needs
        let keep_from = self.first_needed(self.next).max(0) as u64;
        if keep_from > self.base {
            let drop = ((keep_from - self.base) as usize).min(self.input.len() / ch);
            if drop * ch * 2 >= self.input.len() || drop > 4096 {
                self.input.drain(..drop * ch);
                self.base += drop as u64;
            }
        }
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::goertzel;

    fn sine(freq: f64, rate: u32, frames: usize) -> Vec<f32> {
        (0..frames).map(|i| (0.5 * (2.0 * PI * freq * i as f64 / rate as f64).sin()) as f32).collect()
    }

    #[test]
    fn converting_in_pieces_gives_exactly_what_converting_all_at_once_gives() {
        let x: Vec<f32> =
            sine(997.0, 44100, 9000).iter().zip(sine(1500.0, 44100, 9000)).flat_map(|(a, b)| [*a, b]).collect();
        for (from, to) in [(44100, 48000), (44100, 22050), (44100, 44100), (44100, 8000), (8000, 44100)] {
            let whole = resample(&x, 2, from, to);
            for (inc, outc) in [(1usize, 1usize), (7, 300), (1000, 3), (4096, 4096)] {
                let mut r = StreamResampler::new(2, from, to);
                let mut got = Vec::new();
                for piece in x.chunks(inc * 2) {
                    r.push(piece);
                    while r.pull(&mut got, outc) > 0 {}
                }
                r.finish();
                while r.pull(&mut got, outc) > 0 {}
                assert!(r.done());
                assert_eq!(got, whole, "{from} -> {to} in pieces of {inc} and {outc}");
            }
            // starting part way gives what the whole conversion has from there
            for start in
                [0u64, 1, 37, 2000, whole.len() as u64 / 2 - 5].into_iter().filter(|&s| s < whole.len() as u64 / 2)
            {
                let mut r = StreamResampler::new(2, from, to);
                let at = r.seek(start) as usize;
                r.set_input_start(at as u64);
                r.push(&x[at.min(x.len() / 2) * 2..]);
                r.finish();
                let mut got = Vec::new();
                r.pull(&mut got, usize::MAX);
                assert_eq!(got, whole[start as usize * 2..], "{from} -> {to} from {start}");
            }
        }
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
