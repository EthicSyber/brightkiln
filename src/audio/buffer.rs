//! [`AudioBuffer`]: a block of audio.

use super::resample;
use super::AudioError;

/// The most channels a buffer can have.
pub const BK_AUDIO_MAX_CHANNELS: u16 = 8;
/// The lowest and highest sample rates accepted (in Hz).
pub const BK_AUDIO_MIN_SAMPLE_RATE: u32 = 1_000;
/// The highest sample rate accepted (in Hz).
pub const BK_AUDIO_MAX_SAMPLE_RATE: u32 = 768_000;
/// The most samples (all channels together) one buffer can hold: 2^27, which is 512 MiB of 32-bit floats, or about
/// 25 minutes of 44.1 kHz stereo.
pub const BK_AUDIO_MAX_SAMPLES: usize = 1 << 27;

fn check_format(sample_rate: u32, channels: u16) -> Result<(), String> {
    if !(BK_AUDIO_MIN_SAMPLE_RATE..=BK_AUDIO_MAX_SAMPLE_RATE).contains(&sample_rate) {
        return Err(format!(
            "the sample rate must be from {BK_AUDIO_MIN_SAMPLE_RATE} to {BK_AUDIO_MAX_SAMPLE_RATE} Hz, not {sample_rate}"
        ));
    }
    if channels == 0 || channels > BK_AUDIO_MAX_CHANNELS {
        return Err(format!("the number of channels must be from 1 to {BK_AUDIO_MAX_CHANNELS}, not {channels}"));
    }
    Ok(())
}

fn too_long(samples: usize) -> String {
    format!("that is too much audio ({samples} samples; the limit is {BK_AUDIO_MAX_SAMPLES}, about 25 minutes of CD-quality stereo)")
}

/// Audio: interleaved 32-bit float samples (one value per channel for each frame), nominally in -1.0..=1.0.
///
/// Every operation that can fail reports it as an error rather than panicking, and samples that are not finite
/// (NaN, infinity) are replaced with silence when they enter a buffer, so they can never poison a mix.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioBuffer {
    sample_rate: u32,
    channels: u16,
    data: Vec<f32>,
}

impl AudioBuffer {
    /// An empty buffer.
    pub fn new(sample_rate: u32, channels: u16) -> Result<Self, AudioError> {
        check_format(sample_rate, channels)?;
        Ok(Self { sample_rate, channels, data: Vec::new() })
    }

    /// A buffer from interleaved samples. The number of samples must be a whole number of frames.
    pub fn from_samples(sample_rate: u32, channels: u16, mut data: Vec<f32>) -> Result<Self, AudioError> {
        check_format(sample_rate, channels)?;
        if data.len() % channels as usize != 0 {
            return Err(format!("{} samples is not a whole number of {channels}-channel frames", data.len()).into());
        }
        if data.len() > BK_AUDIO_MAX_SAMPLES {
            return Err(too_long(data.len()).into());
        }
        for s in &mut data {
            if !s.is_finite() {
                *s = 0.0;
            }
        }
        Ok(Self { sample_rate, channels, data })
    }

    /// `frames` frames of silence.
    pub fn silence(sample_rate: u32, channels: u16, frames: usize) -> Result<Self, AudioError> {
        check_format(sample_rate, channels)?;
        let n = frames
            .checked_mul(channels as usize)
            .filter(|n| *n <= BK_AUDIO_MAX_SAMPLES)
            .ok_or_else(|| too_long(usize::MAX))?;
        Ok(Self { sample_rate, channels, data: vec![0.0; n] })
    }

    /// 16-bit integer samples, interleaved.
    pub fn from_i16(sample_rate: u32, channels: u16, samples: &[i16]) -> Result<Self, AudioError> {
        Self::from_samples(sample_rate, channels, samples.iter().map(|&s| s as f32 / 32768.0).collect())
    }

    /// Frames per second.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Channels per frame (1 mono, 2 stereo, ...).
    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// The number of frames (samples per channel).
    pub fn frames(&self) -> usize {
        self.data.len() / self.channels as usize
    }

    /// True when it holds no samples.
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// Its length in seconds.
    pub fn duration_secs(&self) -> f64 {
        self.frames() as f64 / self.sample_rate as f64
    }

    /// All the samples, interleaved.
    pub fn samples(&self) -> &[f32] {
        &self.data
    }

    /// The samples of one frame (one per channel). Panics if `i` is not a valid frame index.
    pub fn frame(&self, i: usize) -> &[f32] {
        let c = self.channels as usize;
        &self.data[i * c..(i + 1) * c]
    }

    /// Its samples, interleaved by channel.
    pub fn into_samples(self) -> Vec<f32> {
        self.data
    }

    /// 16-bit integers, clipped to range and rounded. The scale is the same as [`AudioBuffer::from_i16`] uses, so
    /// integers survive a round trip exactly (1.0 is just over the top of the range and clips to 32767).
    pub fn to_i16(&self) -> Vec<i16> {
        self.data
            .iter()
            .map(|&s| (s.clamp(-1.0, 1.0) as f64 * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
            .collect()
    }

    // ---- measuring

    /// The largest absolute sample value (0 for an empty buffer).
    pub fn peak(&self) -> f32 {
        self.data.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    }

    /// The root-mean-square level over all channels (0 for an empty buffer).
    pub fn rms(&self) -> f32 {
        if self.data.is_empty() {
            return 0.0;
        }
        let sum: f64 = self.data.iter().map(|&s| s as f64 * s as f64).sum();
        (sum / self.data.len() as f64).sqrt() as f32
    }

    // ---- changing levels

    /// Multiply every sample by `factor`.
    pub fn gain(&mut self, factor: f32) -> Result<(), AudioError> {
        if !factor.is_finite() {
            return Err("the gain must be a finite number".into());
        }
        for s in &mut self.data {
            *s *= factor;
        }
        Ok(())
    }

    /// Change the level by `db` decibels (positive is louder).
    pub fn gain_db(&mut self, db: f32) -> Result<(), AudioError> {
        if !db.is_finite() {
            return Err("the gain must be a finite number of decibels".into());
        }
        self.gain(10f32.powf(db / 20.0))
    }

    /// Scale so the loudest sample is `target_peak` (for example 1.0 for full scale). Returns the gain applied;
    /// silence is left alone (gain 1.0).
    pub fn normalize(&mut self, target_peak: f32) -> Result<f32, AudioError> {
        if !target_peak.is_finite() || target_peak < 0.0 {
            return Err("the target peak must be a finite number, 0 or more".into());
        }
        let peak = self.peak();
        if peak <= 0.0 {
            return Ok(1.0);
        }
        let g = target_peak / peak;
        self.gain(g)?;
        Ok(g)
    }

    /// Subtract each channel's average, removing any constant offset.
    pub fn remove_dc(&mut self) {
        let c = self.channels as usize;
        let frames = self.frames();
        if frames == 0 {
            return;
        }
        for ch in 0..c {
            let mean = self.data.iter().skip(ch).step_by(c).map(|&s| s as f64).sum::<f64>() / frames as f64;
            for s in self.data.iter_mut().skip(ch).step_by(c) {
                *s -= mean as f32;
            }
        }
    }

    /// Fade in over the first `frames` frames, on a smooth (raised cosine) curve.
    pub fn fade_in(&mut self, frames: usize) {
        let n = frames.min(self.frames());
        let c = self.channels as usize;
        for i in 0..n {
            let g = (0.5 * (1.0 - (std::f64::consts::PI * i as f64 / n as f64).cos())) as f32;
            for s in &mut self.data[i * c..(i + 1) * c] {
                *s *= g;
            }
        }
    }

    /// Fade out over the last `frames` frames, on a smooth (raised cosine) curve.
    pub fn fade_out(&mut self, frames: usize) {
        let total = self.frames();
        let n = frames.min(total);
        let c = self.channels as usize;
        for i in 0..n {
            let g = (0.5 * (1.0 + (std::f64::consts::PI * i as f64 / n as f64).cos())) as f32;
            let at = (total - n + i) * c;
            for s in &mut self.data[at..at + c] {
                *s *= g;
            }
        }
    }

    // ---- cutting and joining

    /// Play backwards.
    pub fn reverse(&mut self) {
        let c = self.channels as usize;
        let frames = self.frames();
        for i in 0..frames / 2 {
            for ch in 0..c {
                self.data.swap(i * c + ch, (frames - 1 - i) * c + ch);
            }
        }
    }

    /// The frames from `start` up to (not including) `end`, both clamped to the buffer.
    pub fn slice(&self, start: usize, end: usize) -> AudioBuffer {
        let c = self.channels as usize;
        let end = end.min(self.frames());
        let start = start.min(end);
        AudioBuffer {
            sample_rate: self.sample_rate,
            channels: self.channels,
            data: self.data[start * c..end * c].to_vec(),
        }
    }

    /// Cut off leading and trailing frames where every channel is at or below `threshold` (an absolute level).
    /// A buffer that is all quiet becomes empty.
    pub fn trim_silence(&self, threshold: f32) -> AudioBuffer {
        let c = self.channels as usize;
        let loud = |i: usize| self.data[i * c..(i + 1) * c].iter().any(|s| s.abs() > threshold);
        let frames = self.frames();
        match (0..frames).find(|&i| loud(i)) {
            None => AudioBuffer { sample_rate: self.sample_rate, channels: self.channels, data: Vec::new() },
            Some(first) => {
                let last = (first..frames).rev().find(|&i| loud(i)).unwrap_or(first);
                self.slice(first, last + 1)
            }
        }
    }

    fn require_same_format(&self, other: &AudioBuffer) -> Result<(), String> {
        if self.sample_rate != other.sample_rate || self.channels != other.channels {
            return Err(format!(
                "the audio does not match: {} Hz with {} channels against {} Hz with {} channels (convert one first)",
                self.sample_rate, self.channels, other.sample_rate, other.channels
            ));
        }
        Ok(())
    }

    /// Add `other` to the end. It must have the same sample rate and channel count.
    pub fn append(&mut self, other: &AudioBuffer) -> Result<(), AudioError> {
        self.require_same_format(other)?;
        if self.data.len() + other.data.len() > BK_AUDIO_MAX_SAMPLES {
            return Err(too_long(self.data.len() + other.data.len()).into());
        }
        self.data.extend_from_slice(&other.data);
        Ok(())
    }

    /// Join buffers end to end. They must all match, and there must be at least one.
    pub fn concat(parts: &[AudioBuffer]) -> Result<AudioBuffer, AudioError> {
        let (first, rest) = parts.split_first().ok_or("there is nothing to join")?;
        let mut out = first.clone();
        for p in rest {
            out.append(p)?;
        }
        Ok(out)
    }

    /// Add `other`, multiplied by `gain`, into this buffer starting at frame `offset`, making this buffer longer
    /// (with silence) if `other` runs past its end. They must have the same sample rate and channel count.
    pub fn mix_in(&mut self, other: &AudioBuffer, offset: usize, gain: f32) -> Result<(), AudioError> {
        self.require_same_format(other)?;
        if !gain.is_finite() {
            return Err("the gain must be a finite number".into());
        }
        let c = self.channels as usize;
        let end = offset.checked_add(other.frames()).ok_or_else(|| too_long(usize::MAX))?;
        let needed = end.checked_mul(c).filter(|n| *n <= BK_AUDIO_MAX_SAMPLES).ok_or_else(|| too_long(usize::MAX))?;
        if needed > self.data.len() {
            self.data.resize(needed, 0.0);
        }
        for (d, s) in self.data[offset * c..].iter_mut().zip(&other.data) {
            *d += s * gain;
        }
        Ok(())
    }

    // ---- converting

    /// The same audio with `n` channels. Mono becomes any number of channels by copying; any number becomes mono
    /// by averaging; going up from more than one channel keeps the channels you have and adds silent ones; going
    /// down to more than one channel keeps the first `n`.
    pub fn to_channels(&self, n: u16) -> Result<AudioBuffer, AudioError> {
        check_format(self.sample_rate, n)?;
        let (from, to) = (self.channels as usize, n as usize);
        let frames = self.frames();
        if from == to {
            return Ok(self.clone());
        }
        let total =
            frames.checked_mul(to).filter(|t| *t <= BK_AUDIO_MAX_SAMPLES).ok_or_else(|| too_long(usize::MAX))?;
        let mut out = Vec::with_capacity(total);
        for i in 0..frames {
            let f = &self.data[i * from..(i + 1) * from];
            if to == 1 {
                out.push(f.iter().sum::<f32>() / from as f32);
            } else if from == 1 {
                out.resize(out.len() + to, f[0]);
            } else if to > from {
                out.extend_from_slice(f);
                out.resize(out.len() + (to - from), 0.0);
            } else {
                out.extend_from_slice(&f[..to]);
            }
        }
        Ok(AudioBuffer { sample_rate: self.sample_rate, channels: n, data: out })
    }

    /// The same audio at another sample rate (windowed-sinc interpolation, with the anti-aliasing filter applied
    /// when going down). The pitch and duration are unchanged.
    pub fn resampled(&self, sample_rate: u32) -> Result<AudioBuffer, AudioError> {
        check_format(sample_rate, self.channels)?;
        if sample_rate == self.sample_rate {
            return Ok(self.clone());
        }
        let out_frames =
            (self.frames() as u128 * sample_rate as u128 + self.sample_rate as u128 / 2) / self.sample_rate as u128;
        if out_frames.saturating_mul(self.channels as u128) > BK_AUDIO_MAX_SAMPLES as u128 {
            return Err(too_long(usize::MAX).into());
        }
        let data = resample::resample(&self.data, self.channels as usize, self.sample_rate, sample_rate);
        Ok(AudioBuffer { sample_rate, channels: self.channels, data })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(frames: usize, channels: u16) -> AudioBuffer {
        let data = (0..frames * channels as usize).map(|i| i as f32 / 100.0).collect();
        AudioBuffer::from_samples(8000, channels, data).unwrap()
    }

    #[test]
    fn the_format_is_validated_everywhere_it_comes_in() {
        assert!(AudioBuffer::new(999, 1).is_err());
        assert!(AudioBuffer::new(768_001, 1).is_err());
        assert!(AudioBuffer::new(44100, 0).is_err());
        assert!(AudioBuffer::new(44100, 9).is_err());
        assert!(AudioBuffer::from_samples(44100, 2, vec![0.0; 3]).is_err(), "not whole frames");
        assert!(AudioBuffer::silence(44100, 2, usize::MAX).is_err());
        assert!(AudioBuffer::silence(44100, 2, BK_AUDIO_MAX_SAMPLES).is_err(), "twice the limit");
        assert!(AudioBuffer::silence(44100, 1, 100).is_ok());
    }

    #[test]
    fn samples_that_are_not_finite_become_silence() {
        let b =
            AudioBuffer::from_samples(8000, 1, vec![0.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.5]).unwrap();
        assert_eq!(b.samples(), &[0.5, 0.0, 0.0, 0.0, -0.5]);
    }

    #[test]
    fn frames_duration_and_access() {
        let b = ramp(8000, 2);
        assert_eq!((b.frames(), b.channels(), b.sample_rate()), (8000, 2, 8000));
        assert!((b.duration_secs() - 1.0).abs() < 1e-12);
        assert_eq!(b.frame(1), &[0.02, 0.03]);
    }

    #[test]
    fn peak_rms_and_the_empty_buffer() {
        let b = AudioBuffer::from_samples(8000, 1, vec![0.5, -1.0, 0.25, 0.0]).unwrap();
        assert_eq!(b.peak(), 1.0);
        assert!((b.rms() - ((0.25 + 1.0 + 0.0625) / 4.0f32).sqrt()).abs() < 1e-6);
        let e = AudioBuffer::new(8000, 1).unwrap();
        assert_eq!((e.peak(), e.rms(), e.frames()), (0.0, 0.0, 0));
    }

    #[test]
    fn gain_and_decibels() {
        let mut b = AudioBuffer::from_samples(8000, 1, vec![0.5, -0.5]).unwrap();
        b.gain_db(-6.0206).unwrap();
        assert!((b.samples()[0] - 0.25).abs() < 1e-4);
        assert!(b.gain(f32::NAN).is_err() && b.gain_db(f32::INFINITY).is_err());
    }

    #[test]
    fn normalize_scales_the_peak_and_leaves_silence_alone() {
        let mut b = AudioBuffer::from_samples(8000, 1, vec![0.1, -0.2]).unwrap();
        assert!((b.normalize(1.0).unwrap() - 5.0).abs() < 1e-5);
        assert!((b.peak() - 1.0).abs() < 1e-6);
        let mut s = AudioBuffer::silence(8000, 1, 10).unwrap();
        assert_eq!(s.normalize(1.0).unwrap(), 1.0);
        assert!(b.normalize(-1.0).is_err());
    }

    #[test]
    fn fades_start_and_end_at_silence_and_are_smooth() {
        let mut b = AudioBuffer::from_samples(8000, 1, vec![1.0; 100]).unwrap();
        b.fade_in(20);
        b.fade_out(20);
        assert_eq!(b.samples()[0], 0.0);
        assert!(b.samples()[19] < 1.0 && b.samples()[20] == 1.0 && b.samples()[79] == 1.0);
        assert!(b.samples()[99] < 0.01);
        assert!(b.samples()[..20].windows(2).all(|w| w[0] <= w[1]), "rises smoothly");
        b.fade_in(10_000); // longer than the buffer: clamped, no panic
    }

    #[test]
    fn reverse_keeps_frames_together() {
        let mut b = ramp(3, 2); // frames: [0,.01] [.02,.03] [.04,.05]
        b.reverse();
        assert_eq!(b.samples(), &[0.04, 0.05, 0.02, 0.03, 0.0, 0.01]);
    }

    #[test]
    fn slice_clamps_and_trim_silence_finds_the_sound() {
        let b = ramp(10, 1);
        assert_eq!(b.slice(2, 4).samples(), &[0.02, 0.03]);
        assert_eq!(b.slice(8, 1000).frames(), 2);
        assert_eq!(b.slice(500, 600).frames(), 0);
        let mut v = vec![0.0; 5];
        v.extend([0.5, -0.4]);
        v.extend([0.0; 3]);
        let t = AudioBuffer::from_samples(8000, 1, v).unwrap().trim_silence(0.01);
        assert_eq!(t.samples(), &[0.5, -0.4]);
        assert!(AudioBuffer::silence(8000, 2, 50).unwrap().trim_silence(0.01).is_empty());
    }

    #[test]
    fn append_concat_and_mix_in_need_matching_formats() {
        let a = ramp(4, 1);
        let mut b = ramp(4, 1);
        b.append(&a).unwrap();
        assert_eq!(b.frames(), 8);
        assert!(b.append(&ramp(4, 2)).is_err());
        assert!(AudioBuffer::concat(&[]).is_err());
        assert_eq!(AudioBuffer::concat(&[a.clone(), a.clone(), a.clone()]).unwrap().frames(), 12);
        let other_rate = AudioBuffer::from_samples(16000, 1, vec![0.0; 4]).unwrap();
        assert!(a.clone().mix_in(&other_rate, 0, 1.0).is_err());
    }

    #[test]
    fn mix_in_adds_at_an_offset_and_grows_the_buffer() {
        let mut base = AudioBuffer::from_samples(8000, 1, vec![1.0, 1.0, 1.0]).unwrap();
        let add = AudioBuffer::from_samples(8000, 1, vec![0.5, 0.5, 0.5]).unwrap();
        base.mix_in(&add, 2, 2.0).unwrap();
        assert_eq!(base.samples(), &[1.0, 1.0, 2.0, 1.0, 1.0]);
        assert!(base.mix_in(&add, usize::MAX, 1.0).is_err(), "an absurd offset is an error, not an overflow");
    }

    #[test]
    fn channel_conversion_rules() {
        let stereo = AudioBuffer::from_samples(8000, 2, vec![1.0, 0.0, 0.5, 0.5]).unwrap();
        assert_eq!(stereo.to_channels(1).unwrap().samples(), &[0.5, 0.5], "averaged");
        let mono = AudioBuffer::from_samples(8000, 1, vec![0.25, 0.75]).unwrap();
        assert_eq!(mono.to_channels(2).unwrap().samples(), &[0.25, 0.25, 0.75, 0.75], "copied");
        assert_eq!(
            stereo.to_channels(4).unwrap().samples(),
            &[1.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0],
            "silent extras"
        );
        let six = AudioBuffer::from_samples(8000, 6, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).unwrap();
        assert_eq!(six.to_channels(2).unwrap().samples(), &[1.0, 2.0], "the first two");
        assert!(stereo.to_channels(0).is_err() && stereo.to_channels(9).is_err());
    }

    #[test]
    fn remove_dc_zeroes_each_channels_average() {
        let mut b = AudioBuffer::from_samples(8000, 2, vec![1.0, -3.0, 2.0, -2.0, 3.0, -1.0]).unwrap();
        b.remove_dc();
        let mean = |ch: usize| b.samples().iter().skip(ch).step_by(2).sum::<f32>();
        assert!(mean(0).abs() < 1e-6 && mean(1).abs() < 1e-6);
    }

    #[test]
    fn integer_samples_round_trip() {
        let all: Vec<i16> = (i16::MIN..=i16::MAX).collect();
        let b = AudioBuffer::from_i16(8000, 1, &all).unwrap();
        assert_eq!(b.to_i16(), all, "every one of the 65536 values survives exactly");
        let loud = AudioBuffer::from_samples(8000, 1, vec![2.0, -2.0, 1.0, -1.0]).unwrap();
        assert_eq!(loud.to_i16(), vec![32767, -32768, 32767, -32768], "clipped, not wrapped");
    }
}
