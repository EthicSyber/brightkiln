//! Making sound: oscillators, noise, sweeps, envelopes and notes.
//!
//! Saw, square and pulse waves are *band-limited* (PolyBLEP): the sharp edges are smoothed over a sample or two so
//! they do not alias into harsh, inharmonic whistles at high pitches. Noise is generated from a seeded generator, so
//! the same seed always gives the same noise.
//!
//! ```
//! use brightkiln::audio::synth::{note_frequency, tone, Waveform};
//!
//! let a4 = note_frequency("A4").unwrap();
//! assert_eq!(a4, 440.0);
//! let note = tone(Waveform::Triangle, a4, 0.5, 44_100, 0.8).unwrap();
//! assert_eq!((note.sample_rate(), note.channels(), note.frames()), (44_100, 1, 22_050));
//! ```

use super::buffer::{AudioBuffer, BK_AUDIO_MAX_SAMPLES, BK_AUDIO_MAX_SAMPLE_RATE, BK_AUDIO_MIN_SAMPLE_RATE};
use super::AudioError;

/// The shape of a periodic wave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Waveform {
    /// A sine wave: a pure tone.
    Sine,
    /// Equal time high and low.
    Square,
    /// Rises to the peak and falls again, in straight lines.
    Triangle,
    /// Ramps up and drops.
    Saw,
    /// A square wave whose "high" part lasts this fraction of the cycle (0.01 to 0.99). 0.5 is a square wave.
    Pulse(f32),
}

/// The colour of noise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseKind {
    /// The same power at every frequency: a hiss.
    White,
    /// Power falls 3 dB per octave: equal energy in every octave, like rain or wind.
    Pink,
    /// Power falls 6 dB per octave: a deep rumble.
    Brown,
}

/// How a sweep moves from its start frequency to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SweepCurve {
    /// The frequency changes by the same number of hertz each second.
    Linear,
    /// The frequency changes by the same ratio each second: it sounds like an even glide in pitch.
    Exponential,
}

fn frames_for(secs: f64, rate: u32) -> Result<usize, String> {
    if !(BK_AUDIO_MIN_SAMPLE_RATE..=BK_AUDIO_MAX_SAMPLE_RATE).contains(&rate) {
        return Err(format!(
            "the sample rate must be from {BK_AUDIO_MIN_SAMPLE_RATE} to {BK_AUDIO_MAX_SAMPLE_RATE} Hz, not {rate}"
        ));
    }
    if !secs.is_finite() || secs < 0.0 {
        return Err("the duration must be a finite number of seconds, 0 or more".to_string());
    }
    let frames = secs * rate as f64;
    if frames > BK_AUDIO_MAX_SAMPLES as f64 {
        return Err(format!(
            "{secs} seconds is too long (the limit is about {} seconds at {rate} Hz)",
            BK_AUDIO_MAX_SAMPLES / rate as usize
        ));
    }
    Ok(frames.round() as usize)
}

fn check_frequency(freq: f64, rate: u32, what: &str) -> Result<(), String> {
    if !freq.is_finite() || freq <= 0.0 || freq >= rate as f64 / 2.0 {
        return Err(format!(
            "{what} must be above 0 and below half the sample rate ({} Hz), not {freq}",
            rate as f64 / 2.0
        ));
    }
    Ok(())
}

fn check_amplitude(amplitude: f32) -> Result<(), String> {
    if !amplitude.is_finite() {
        return Err("the amplitude must be a finite number".to_string());
    }
    Ok(())
}

/// The band-limiting correction for a jump at phase 0 (`t` is the phase, 0 to 1; `dt` the phase step per sample).
fn poly_blep(t: f64, dt: f64) -> f64 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

fn oscillator(wave: Waveform, t: f64, dt: f64) -> f64 {
    match wave {
        Waveform::Sine => (2.0 * std::f64::consts::PI * t).sin(),
        Waveform::Triangle => {
            if t < 0.25 {
                4.0 * t
            } else if t < 0.75 {
                2.0 - 4.0 * t
            } else {
                4.0 * t - 4.0
            }
        }
        Waveform::Saw => {
            // shifted half a cycle so it starts at 0, like the sine
            let s = (t + 0.5).fract();
            2.0 * s - 1.0 - poly_blep(s, dt)
        }
        Waveform::Square => oscillator(Waveform::Pulse(0.5), t, dt),
        Waveform::Pulse(duty) => {
            let d = duty as f64;
            let mut v = if t < d { 1.0 } else { -1.0 };
            v += poly_blep(t, dt);
            v -= poly_blep((t + 1.0 - d).fract(), dt);
            v
        }
    }
}

fn check_wave(wave: Waveform) -> Result<(), String> {
    if let Waveform::Pulse(d) = wave {
        if !(0.01..=0.99).contains(&d) {
            return Err(format!("a pulse width must be from 0.01 to 0.99, not {d}"));
        }
    }
    Ok(())
}

/// A steady tone of `freq` Hz for `secs` seconds, mono, with the given peak `amplitude` (1.0 is full scale).
/// There is no fade in or out; shape it with [`Adsr`] or `AudioBuffer::fade_in`/`fade_out`.
pub fn tone(wave: Waveform, freq: f64, secs: f64, sample_rate: u32, amplitude: f32) -> Result<AudioBuffer, AudioError> {
    let frames = frames_for(secs, sample_rate)?;
    check_frequency(freq, sample_rate, "the frequency")?;
    check_amplitude(amplitude)?;
    check_wave(wave)?;
    let dt = freq / sample_rate as f64;
    let mut phase = 0.0;
    let mut out = Vec::with_capacity(frames);
    for _ in 0..frames {
        out.push((oscillator(wave, phase, dt) * amplitude as f64) as f32);
        phase += dt;
        if phase >= 1.0 {
            phase -= 1.0;
        }
    }
    AudioBuffer::from_samples(sample_rate, 1, out)
}

/// A tone whose frequency glides from `from_hz` to `to_hz` over `secs` seconds.
pub fn sweep(
    wave: Waveform,
    from_hz: f64,
    to_hz: f64,
    secs: f64,
    sample_rate: u32,
    amplitude: f32,
    curve: SweepCurve,
) -> Result<AudioBuffer, AudioError> {
    let frames = frames_for(secs, sample_rate)?;
    check_frequency(from_hz, sample_rate, "the starting frequency")?;
    check_frequency(to_hz, sample_rate, "the ending frequency")?;
    check_amplitude(amplitude)?;
    check_wave(wave)?;
    let mut phase = 0.0;
    let mut out = Vec::with_capacity(frames);
    for i in 0..frames {
        let x = if frames > 1 { i as f64 / (frames - 1) as f64 } else { 0.0 };
        let freq = match curve {
            SweepCurve::Linear => from_hz + (to_hz - from_hz) * x,
            SweepCurve::Exponential => from_hz * (to_hz / from_hz).powf(x),
        };
        let dt = freq / sample_rate as f64;
        out.push((oscillator(wave, phase, dt) * amplitude as f64) as f32);
        phase += dt;
        if phase >= 1.0 {
            phase -= 1.0;
        }
    }
    AudioBuffer::from_samples(sample_rate, 1, out).map_err(|e| e.message).map_err(AudioError::from)
}

/// A small, fast, seeded random generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// A value from -1.0 (inclusive) to 1.0 (exclusive).
    fn bipolar(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let v = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D);
        (v >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
}

/// Noise for `secs` seconds, mono. The same `seed` always gives the same noise.
pub fn noise(
    kind: NoiseKind,
    secs: f64,
    sample_rate: u32,
    amplitude: f32,
    seed: u64,
) -> Result<AudioBuffer, AudioError> {
    let frames = frames_for(secs, sample_rate)?;
    check_amplitude(amplitude)?;
    let mut rng = Rng::new(seed);
    let mut out = Vec::with_capacity(frames);
    let (mut b0, mut b1, mut b2, mut b3, mut b4, mut b5, mut b6) =
        (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut brown = 0.0f64;
    for _ in 0..frames {
        let w = rng.bipolar();
        let v = match kind {
            NoiseKind::White => w,
            NoiseKind::Pink => {
                // Paul Kellet's filter: a good -3 dB/octave from a handful of one-pole filters
                b0 = 0.99886 * b0 + w * 0.0555179;
                b1 = 0.99332 * b1 + w * 0.0750759;
                b2 = 0.96900 * b2 + w * 0.1538520;
                b3 = 0.86650 * b3 + w * 0.3104856;
                b4 = 0.55000 * b4 + w * 0.5329522;
                b5 = -0.7616 * b5 - w * 0.0168980;
                let pink = b0 + b1 + b2 + b3 + b4 + b5 + b6 + w * 0.5362;
                b6 = w * 0.115926;
                pink * 0.11
            }
            NoiseKind::Brown => {
                brown = (brown + 0.02 * w) / 1.02;
                brown * 3.5
            }
        };
        out.push((v * amplitude as f64).clamp(-1.0, 1.0) as f32);
    }
    AudioBuffer::from_samples(sample_rate, 1, out)
}

/// An attack-decay-sustain-release envelope: the loudness shape of a note.
///
/// Over the audio it is applied to: the level rises from 0 to full in `attack` seconds, falls to the `sustain` level
/// over `decay` seconds, stays there, and falls to 0 over the last `release` seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adsr {
    /// Seconds to rise to full.
    pub attack: f64,
    /// Seconds to fall to the sustain level.
    pub decay: f64,
    /// The held level, from 0.0 to 1.0.
    pub sustain: f32,
    /// Seconds to fall to 0 at the end.
    pub release: f64,
}

impl Adsr {
    /// Multiply the audio by the envelope.
    pub fn apply(&self, buf: &mut AudioBuffer) -> Result<(), AudioError> {
        for (name, v) in [("attack", self.attack), ("decay", self.decay), ("release", self.release)] {
            if !v.is_finite() || v < 0.0 {
                return Err(format!("the {name} time must be a finite number of seconds, 0 or more").into());
            }
        }
        if !(0.0..=1.0).contains(&self.sustain) {
            return Err("the sustain level must be from 0.0 to 1.0".into());
        }
        let rate = buf.sample_rate() as f64;
        let (a, d, r) = (
            (self.attack * rate).round() as usize,
            (self.decay * rate).round() as usize,
            (self.release * rate).round() as usize,
        );
        let c = buf.channels() as usize;
        let len = buf.frames();
        let release_start = len.saturating_sub(r);
        let sustain = self.sustain;
        let data = buf.samples().to_vec();
        let shaped: Vec<f32> = data
            .iter()
            .enumerate()
            .map(|(idx, &s)| {
                let i = idx / c;
                let level = if i < a {
                    i as f32 / a as f32
                } else if i < a.saturating_add(d) {
                    1.0 - (1.0 - sustain) * ((i - a) as f32 / d as f32)
                } else {
                    sustain
                };
                let fade = if r > 0 && i >= release_start { (len - i) as f32 / r as f32 } else { 1.0 };
                s * level * fade
            })
            .collect();
        *buf = AudioBuffer::from_samples(buf.sample_rate(), buf.channels(), shaped)?;
        Ok(())
    }
}

/// The frequency of a note given as MIDI note number (60 is middle C, 69 is the A at 440 Hz). Fractions are cents.
pub fn midi_frequency(note: f64) -> f64 {
    440.0 * ((note - 69.0) / 12.0).exp2()
}

/// The frequency of a note given by name: a letter A to G, optional sharps (`#`) or flats (`b`), and an octave
/// number, such as `"A4"` (440 Hz), `"C#3"`, `"Bb2"` or `"C-1"`. Octaves run from -2 to 10; middle C is `"C4"`.
pub fn note_frequency(name: &str) -> Result<f64, AudioError> {
    let bad = || format!("{name:?} is not a note name (try something like \"A4\", \"C#3\" or \"Bb2\")");
    let name_trimmed = name.trim();
    let mut chars = name_trimmed.chars();
    let letter = chars.next().ok_or_else(bad)?;
    let mut semitone: i32 = match letter.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return Err(bad().into()),
    };
    let rest = chars.as_str();
    let octave_text = rest.trim_start_matches(|c| {
        let sharp = c == '#' || c == '\u{266F}';
        let flat = c == 'b' || c == '\u{266D}';
        if sharp {
            semitone += 1;
        }
        if flat {
            semitone -= 1;
        }
        sharp || flat
    });
    let octave: i32 = octave_text.parse().map_err(|_| bad())?;
    if !(-2..=10).contains(&octave) {
        return Err(format!("the octave must be from -2 to 10, not {octave}").into());
    }
    Ok(midi_frequency((12 * (octave + 1) + semitone) as f64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::{dominant_frequency, goertzel, spectrum};

    const RATE: u32 = 44100;

    /// The average power in a frequency band, over many frames (Welch's method) so noise gives a steady reading.
    /// With `per_bin` the result is a density (power per bin, which is what "falls 6 dB per octave" refers to);
    /// without it, the total power in the band (what "equal energy in every octave" refers to).
    fn band_power(samples: &[f32], rate: u32, lo: f64, hi: f64, per_bin: bool) -> f64 {
        let size = 4096;
        let (mut total, mut count, mut bins) = (0.0, 0, 0);
        for frame in samples.chunks_exact(size).take(40) {
            let mags = spectrum(frame, size).unwrap();
            bins = 0;
            for (k, m) in mags.iter().enumerate() {
                let f = k as f64 * rate as f64 / size as f64;
                if f >= lo && f < hi {
                    total += (*m as f64).powi(2);
                    bins += 1;
                }
            }
            count += 1;
        }
        let mean = total / count as f64;
        if per_bin {
            mean / bins as f64
        } else {
            mean
        }
    }

    fn db(ratio: f64) -> f64 {
        10.0 * ratio.log10()
    }

    #[test]
    fn note_names_become_the_right_frequencies() {
        for (n, f) in [
            ("A4", 440.0),
            ("a4", 440.0),
            ("C4", 261.6256),
            ("C#4", 277.1826),
            ("Db4", 277.1826),
            ("B#3", 261.6256),
            ("Cb4", 246.9417),
            ("A0", 27.5),
            ("C-1", 8.1758),
            ("A5", 880.0),
            (" G4 ", 391.9954),
            ("E♭4", 311.1270),
        ] {
            assert!((note_frequency(n).unwrap() - f).abs() < 0.001, "{n}");
        }
        for bad in ["", "H4", "A", "4", "A#", "A44", "Ab", "A4x", "C11", "C-3", "##4"] {
            assert!(note_frequency(bad).is_err(), "{bad:?} should be refused");
        }
        assert!((midi_frequency(69.0) - 440.0).abs() < 1e-9 && (midi_frequency(81.0) - 880.0).abs() < 1e-9);
    }

    #[test]
    fn every_waveform_has_the_pitch_asked_for() {
        for wave in [Waveform::Sine, Waveform::Square, Waveform::Triangle, Waveform::Saw, Waveform::Pulse(0.3)] {
            for (f, rate) in [(440.0, 44100), (110.0, 22050), (1500.5, 48000), (3000.0, 16000)] {
                let b = tone(wave, f, 1.0, rate, 0.5).unwrap();
                let got = dominant_frequency(&b).unwrap() as f64;
                assert!((got - f).abs() < 1.0, "{wave:?} {f} Hz at {rate}: measured {got}");
            }
        }
    }

    #[test]
    fn a_sine_has_the_amplitude_and_starting_point_asked_for() {
        let b = tone(Waveform::Sine, 1000.0, 0.1, RATE, 0.6).unwrap();
        assert!((b.peak() - 0.6).abs() < 0.001);
        assert_eq!(b.samples()[0], 0.0);
        assert_eq!((b.frames(), b.channels(), b.sample_rate()), (4410, 1, RATE));
    }

    #[test]
    fn the_harmonics_of_each_shape_are_the_textbook_ones() {
        // amplitude 1: a square's fundamental is 4/pi and its 3rd harmonic 4/(3 pi); a saw's are 2/pi and 1/pi;
        // a triangle's are 8/pi^2 and 8/(9 pi^2)
        let f = 441.0;
        let pi = std::f64::consts::PI;
        let read = |wave, h: f64| goertzel(tone(wave, f, 1.0, RATE, 1.0).unwrap().samples(), RATE, f * h) as f64;
        assert!((read(Waveform::Square, 1.0) - 4.0 / pi).abs() < 0.03);
        assert!((read(Waveform::Square, 3.0) - 4.0 / (3.0 * pi)).abs() < 0.03);
        assert!(read(Waveform::Square, 2.0) < 0.02, "a square has only odd harmonics");
        assert!((read(Waveform::Saw, 1.0) - 2.0 / pi).abs() < 0.03);
        assert!((read(Waveform::Saw, 2.0) - 1.0 / pi).abs() < 0.03);
        assert!((read(Waveform::Triangle, 1.0) - 8.0 / (pi * pi)).abs() < 0.02);
        assert!((read(Waveform::Triangle, 3.0) - 8.0 / (9.0 * pi * pi)).abs() < 0.02);
    }

    #[test]
    fn a_pulse_waves_average_follows_its_width() {
        let mean = |w| tone(w, 441.0, 1.0, RATE, 1.0).unwrap().samples().iter().sum::<f32>() / RATE as f32;
        assert!(mean(Waveform::Square).abs() < 0.01);
        assert!((mean(Waveform::Pulse(0.25)) + 0.5).abs() < 0.02, "25% high, 75% low averages -0.5");
        assert!((mean(Waveform::Pulse(0.9)) - 0.8).abs() < 0.02);
    }

    #[test]
    fn band_limited_waves_keep_aliasing_low_where_a_naive_wave_would_not() {
        // a 7 kHz saw has a harmonic at 28 kHz that folds to 16.1 kHz; PolyBLEP keeps what lands there well down
        let b = tone(Waveform::Saw, 7000.0, 1.0, RATE, 1.0).unwrap();
        let naive: Vec<f32> = (0..RATE as usize)
            .map(|i| (2.0 * ((i as f64 * 7000.0 / RATE as f64 + 0.5).fract()) - 1.0) as f32)
            .collect();
        let alias_db =
            |s: &[f32]| 20.0 * (goertzel(s, RATE, RATE as f64 - 28000.0) / goertzel(s, RATE, 7000.0)).log10() as f64;
        let (smooth, rough) = (alias_db(b.samples()), alias_db(&naive));
        assert!(
            smooth < rough - 8.0,
            "band-limited alias {smooth} dB, a naive saw {rough} dB: it should be at least 8 dB better"
        );
        assert!(smooth < -20.0, "and low in itself: {smooth} dB");
    }

    #[test]
    fn a_sweep_glides_the_right_way_and_ends_where_asked() {
        let b = sweep(Waveform::Sine, 200.0, 3200.0, 1.0, RATE, 0.5, SweepCurve::Exponential).unwrap();
        let at = |t: f64| {
            dominant_frequency(&b.slice((t * RATE as f64) as usize, ((t + 0.08) * RATE as f64) as usize)).unwrap()
        };
        let readings: Vec<f32> = [0.0, 0.25, 0.5, 0.75, 0.92].iter().map(|&t| at(t)).collect();
        assert!(readings.windows(2).all(|w| w[0] < w[1]), "rising: {readings:?}");
        assert!(
            (at(0.46) - 800.0).abs() < 90.0,
            "halfway up an exponential glide from 200 to 3200 is 800 Hz, got {}",
            at(0.46)
        );
        let down = sweep(Waveform::Sine, 3000.0, 300.0, 0.5, RATE, 0.5, SweepCurve::Linear).unwrap();
        assert!(
            dominant_frequency(&down.slice(0, 3000)).unwrap() > dominant_frequency(&down.slice(18000, 21000)).unwrap()
        );
    }

    #[test]
    fn white_noise_is_flat_zero_centred_and_seeded() {
        let a = noise(NoiseKind::White, 2.0, RATE, 0.8, 7).unwrap();
        assert!((a.samples().iter().sum::<f32>().abs() / a.samples().len() as f32) < 0.01);
        assert!(
            (a.rms() - 0.8 / 3f32.sqrt()).abs() < 0.01,
            "uniform noise has rms amplitude / sqrt(3), got {}",
            a.rms()
        );
        assert!(a.peak() <= 0.8);
        assert_eq!(a, noise(NoiseKind::White, 2.0, RATE, 0.8, 7).unwrap(), "the same seed gives the same noise");
        assert_ne!(a, noise(NoiseKind::White, 2.0, RATE, 0.8, 8).unwrap());
        let (low, high) =
            (band_power(a.samples(), RATE, 200.0, 800.0, true), band_power(a.samples(), RATE, 8000.0, 16000.0, true));
        assert!(
            db(low / high).abs() < 1.5,
            "the same power per bin at low and high frequencies: {} dB apart",
            db(low / high)
        );
    }

    #[test]
    fn pink_noise_has_equal_energy_in_every_octave() {
        let n = noise(NoiseKind::Pink, 4.0, RATE, 0.8, 3).unwrap();
        let octaves: Vec<f64> = [(100.0, 200.0), (400.0, 800.0), (1600.0, 3200.0)]
            .iter()
            .map(|&(lo, hi)| band_power(n.samples(), RATE, lo, hi, false))
            .collect();
        for pair in octaves.windows(2) {
            assert!(db(pair[0] / pair[1]).abs() < 3.0, "octave levels {octaves:?}");
        }
    }

    #[test]
    fn brown_noise_falls_six_decibels_per_octave() {
        let n = noise(NoiseKind::Brown, 4.0, RATE, 0.8, 3).unwrap();
        // the density at the centres of the bands is three octaves apart: 6 dB per octave is 18 dB
        let (low, high) =
            (band_power(n.samples(), RATE, 200.0, 400.0, true), band_power(n.samples(), RATE, 1600.0, 3200.0, true));
        let drop = db(low / high);
        assert!((drop - 18.0).abs() < 4.0, "three octaves should be about 18 dB, got {drop}");
    }

    #[test]
    fn an_envelope_has_the_shape_it_describes() {
        let mut b = AudioBuffer::from_samples(1000, 1, vec![1.0; 1000]).unwrap();
        Adsr { attack: 0.1, decay: 0.2, sustain: 0.5, release: 0.3 }.apply(&mut b).unwrap();
        let s = b.samples();
        assert_eq!(s[0], 0.0);
        assert!((s[50] - 0.5).abs() < 0.01, "halfway up the attack");
        assert!((s[100] - 1.0).abs() < 0.01, "the peak, where the attack ends");
        assert!((s[200] - 0.75).abs() < 0.01, "halfway down the decay");
        assert!((s[300] - 0.5).abs() < 0.01 && (s[600] - 0.5).abs() < 0.01, "held at the sustain level");
        assert!((s[850] - 0.25).abs() < 0.01, "halfway through the release");
        assert!(s[999] < 0.01);
    }

    #[test]
    fn envelopes_longer_than_the_sound_and_stereo_do_not_break() {
        let mut b = AudioBuffer::from_samples(1000, 2, vec![1.0; 200]).unwrap(); // 100 frames
        Adsr { attack: 5.0, decay: 5.0, sustain: 1.0, release: 5.0 }.apply(&mut b).unwrap();
        assert!(b.samples().chunks(2).all(|f| f[0] == f[1]), "both channels get the same shape");
        assert!(Adsr { attack: -1.0, decay: 0.0, sustain: 0.5, release: 0.0 }.apply(&mut b).is_err());
        assert!(Adsr { attack: 0.0, decay: 0.0, sustain: 1.5, release: 0.0 }.apply(&mut b).is_err());
        assert!(Adsr { attack: f64::NAN, decay: 0.0, sustain: 0.5, release: 0.0 }.apply(&mut b).is_err());
    }

    #[test]
    fn bad_arguments_are_errors_not_panics_or_enormous_allocations() {
        let t = |w, f, s, r| tone(w, f, s, r, 0.5);
        assert!(t(Waveform::Sine, 0.0, 1.0, RATE).is_err());
        assert!(t(Waveform::Sine, 22050.0, 1.0, RATE).is_err(), "at Nyquist");
        assert!(t(Waveform::Sine, f64::NAN, 1.0, RATE).is_err());
        assert!(t(Waveform::Sine, 440.0, -1.0, RATE).is_err());
        assert!(t(Waveform::Sine, 440.0, f64::INFINITY, RATE).is_err());
        assert!(t(Waveform::Sine, 440.0, 1e9, RATE).is_err(), "far too long");
        assert!(t(Waveform::Sine, 440.0, 1.0, 10).is_err());
        assert!(
            t(Waveform::Pulse(0.0), 440.0, 1.0, RATE).is_err()
                && t(Waveform::Pulse(f32::NAN), 440.0, 1.0, RATE).is_err()
        );
        assert!(tone(Waveform::Sine, 440.0, 1.0, RATE, f32::NAN).is_err());
        assert!(
            t(Waveform::Sine, 440.0, 0.0, RATE).unwrap().is_empty(),
            "zero seconds is an empty sound, not an error"
        );
        assert!(sweep(Waveform::Sine, 100.0, 30000.0, 1.0, RATE, 0.5, SweepCurve::Linear).is_err());
        assert!(noise(NoiseKind::White, 1e9, RATE, 0.5, 0).is_err());
    }
}
