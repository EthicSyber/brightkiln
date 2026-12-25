//! Plays a few sounds through the default sound output, to hear that sound output works.
//!
//!     cargo run --release --example sound_demo
//!
//! It plays an arpeggio that moves from the left speaker to the right, then a short beat from a soundboard (a kick, and a
//! hi-hat that is cut off by the next one), and prints how the audio thread did. Nothing is read from disk. `--silent`
//! needs no sound card: it does everything and nothing is heard. `--out FOLDER` plays nothing either: it writes what would
//! have been heard to sound.wav, with a log.

#[path = "../common/demo_common.rs"]
mod demo_common;

use brightkiln::audio::mixer::{Mixer, PlayOptions, SoundId};
use brightkiln::audio::output::AudioOutput;
use brightkiln::audio::soundboard::{PadSpec, Soundboard};
use brightkiln::audio::synth::{noise, note_frequency, sweep, tone, Adsr, NoiseKind, SweepCurve, Waveform};
use brightkiln::audio::wav::{encode_wav, WavFormat};
use brightkiln::audio::{AudioBuffer, AudioError};
use demo_common::{finish, Golden, Options, Result};
use std::thread::sleep;
use std::time::Duration;

const RATE: u32 = 48000;

/// Where the sound goes.
trait Speakers {
    /// Does something with the mixer.
    fn mixer<R>(&mut self, f: impl FnOnce(&mut Mixer) -> R) -> R;
    /// Puts a sound into the mixer.
    fn load(&mut self, sound: &AudioBuffer) -> std::result::Result<SoundId, AudioError>;
    /// Lets the sound go on for so many milliseconds.
    fn wait(&mut self, ms: u64) -> Result<()>;
}

/// A sound card plays by itself.
impl Speakers for AudioOutput {
    fn mixer<R>(&mut self, f: impl FnOnce(&mut Mixer) -> R) -> R {
        self.with_mixer(f)
    }

    /// The output's own call prepares the sound before it holds the mixer: what plays meanwhile is not interrupted.
    fn load(&mut self, sound: &AudioBuffer) -> std::result::Result<SoundId, AudioError> {
        AudioOutput::load(self, sound)
    }

    fn wait(&mut self, ms: u64) -> Result<()> {
        sleep(Duration::from_millis(ms));
        Ok(())
    }
}

/// For `--out`: the mixer rendered by hand instead of by a sound card.
struct Written {
    mixer: Mixer,
    heard: AudioBuffer,
    golden: Golden,
}

impl Speakers for Written {
    fn mixer<R>(&mut self, f: impl FnOnce(&mut Mixer) -> R) -> R {
        f(&mut self.mixer)
    }

    fn load(&mut self, sound: &AudioBuffer) -> std::result::Result<SoundId, AudioError> {
        self.mixer.load(sound)
    }

    fn wait(&mut self, ms: u64) -> Result<()> {
        let sound = self.mixer.render(ms as usize * RATE as usize / 1000)?;
        self.heard.append(&sound)?;
        let (frames, voices, peak) = (sound.frames(), self.mixer.voice_count(), sound.peak());
        self.golden.log(format!("{frames} frames, {voices} voices left, peak {peak:.6}"));
        Ok(())
    }
}

/// Plays it all.
fn play(speakers: &mut impl Speakers) -> Result<()> {
    let rate = speakers.mixer(|m| m.sample_rate());

    // 1. an A major arpeggio, panned from left to right
    for (i, name) in (0..).zip(["A4", "C#5", "E5", "A5"]) {
        let mut note = tone(Waveform::Triangle, note_frequency(name)?, 0.7, rate, 0.4)?;
        Adsr { attack: 0.01, decay: 0.12, sustain: 0.4, release: 0.35 }.apply(&mut note)?;
        let options = PlayOptions { pan: (-0.8 + 0.5333 * f64::from(i)) as f32, ..PlayOptions::default() };
        let sound = speakers.load(&note)?;
        speakers.mixer(|m| m.play(sound, &options))?;
        speakers.wait(280)?;
    }
    speakers.wait(800)?;

    // 2. a beat from a soundboard: a kick, and a hi-hat whose pads choke each other
    let mut kick = sweep(Waveform::Sine, 150.0, 40.0, 0.3, rate, 0.9, SweepCurve::Exponential)?;
    Adsr { attack: 0.001, decay: 0.25, sustain: 0.0, release: 0.04 }.apply(&mut kick)?;
    let mut hat = noise(NoiseKind::White, 0.25, rate, 0.25, 7)?;
    Adsr { attack: 0.0, decay: 0.2, sustain: 0.0, release: 0.04 }.apply(&mut hat)?;
    let mut board = Soundboard::new("demo beat");
    let kick_spec = PadSpec { polyphony: 1, ..PadSpec::new("kick") };
    let hat_spec = PadSpec { choke_group: Some(1), volume: 0.6, pan: 0.3, ..PadSpec::new("hat") };
    // the sounds are made ready first: the speakers wait for no more than putting them in
    let (kick, hat) = (Mixer::prepare_sound(rate, &kick)?, Mixer::prepare_sound(rate, &hat)?);
    let kick_pad = speakers.mixer(|m| board.add_prepared_pad(m, kick_spec, Some(kick)))?;
    let hat_pad = speakers.mixer(|m| board.add_prepared_pad(m, hat_spec, Some(hat)))?;
    for step in 0..16 {
        if step % 4 == 0 {
            speakers.mixer(|m| board.press(m, kick_pad))?;
        }
        speakers.mixer(|m| board.press(m, hat_pad))?;
        speakers.wait(125)?; // 8 steps a second: 120 beats a minute in eighth notes
    }
    speakers.wait(600)
}

fn start() -> Result<()> {
    let o = Options::read();
    if let Some(folder) = &o.out {
        let (mixer, heard) = (Mixer::new(RATE, 2)?, AudioBuffer::new(RATE, 2)?);
        let mut written = Written { mixer, heard, golden: Golden::new(folder)? };
        play(&mut written)?;
        std::fs::write(written.golden.path("sound.wav"), encode_wav(&written.heard, WavFormat::Pcm16)?)?;
        return written.golden.close();
    }
    let output = if o.has("--silent") { AudioOutput::start_silent(RATE, 2) } else { AudioOutput::start_default() };
    let mut output = output.map_err(|e| format!("could not open the sound output: {e}"))?;
    println!("sound output open: {} Hz, {} channel(s)", output.sample_rate(), output.channels());
    play(&mut output)?;
    let s = output.status();
    println!(
        "{} blocks, {} frames; {} blocks lost to contention, {} to panics",
        s.callbacks, s.frames, s.contended, s.panics
    );
    output.stop();
    Ok(())
}

fn main() {
    finish(start());
}
