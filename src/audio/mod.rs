//! Audio: buffers, decoding, synthesis, analysis, mixing and effects.
//!
//! The foundation is [`AudioBuffer`]: interleaved 32-bit float samples with a sample rate and a channel count.
//! Everything else produces or transforms one:
//!
//! - [`decode`] reads audio files: WAV, AIFF, CAF, FLAC, Ogg Vorbis and MP3 (each decoder is written in this crate), and
//!   [`wav`] writes WAV files;
//! - [`synth`] generates sound: oscillators, noise, sweeps, envelopes, notes;
//! - [`resample`] converts sample rates; [`analysis`] measures what you have (spectrum, pitch, level);
//! - [`mixer`] plays many sounds at once (voices, buses, a limiter) and renders them into a buffer;
//! - [`effects`] are filters, delay, reverb, a compressor, distortion and chorus for the mixer's voices and buses;
//! - [`soundboard`] is a set of pads over a mixer, with layouts that can be saved and loaded;
//! - [`output`] plays a mixer through the sound card (CoreAudio on macOS, ALSA on Linux, WASAPI on Windows).
//!
//! The guide, with examples that `cargo test` runs, is `docs/audio.md`.
//!
//! No function here panics on bad input: sizes, rates and channel counts are validated and reported as errors.
//!
//! ```
//! use brightkiln::audio::mixer::{Mixer, PlayOptions};
//! use brightkiln::audio::synth::{tone, Waveform};
//!
//! let beep = tone(Waveform::Sine, 440.0, 0.25, 48_000, 0.5).unwrap();
//! let mut mixer = Mixer::new(48_000, 2).unwrap();
//! let sound = mixer.load(&beep).unwrap();
//! let voice = mixer.play(sound, &PlayOptions::default()).unwrap();
//! let out = mixer.render(4_800).unwrap(); // what an output would hear (see `output`)
//! assert!(out.peak() > 0.0 && mixer.is_playing(voice));
//! mixer.render(12_000).unwrap();
//! assert!(!mixer.is_playing(voice));
//! ```

// Newer clippy suggests `is_multiple_of` and `repeat_n`, which older compilers do not have; the plain forms are kept so
// the crate builds on the Rust versions people actually have.
#![allow(unknown_lints)]
#![allow(clippy::manual_is_multiple_of)]

pub mod adpcm;
pub mod aiff;
// ALSA's functions are declared in here; they are not part of this library's C interface (cbindgen: ignore)
/// cbindgen:ignore
#[cfg(any(target_os = "linux", all(test, unix)))]
mod alsa;
pub mod analysis;
pub mod buffer;
pub mod caf;
// Apple's functions are declared in here; they are not part of this library's C interface (cbindgen: ignore)
/// cbindgen:ignore
#[cfg(any(target_os = "macos", test))]
mod coreaudio;
pub mod decode;
pub mod effects;
pub mod flac;
mod json;
pub mod mixer;
pub mod mp3;
mod mp3_tables;
mod mp3_window;
pub mod ogg;
pub mod output;
// Shared by the WAV, AIFF and CAF readers and their streaming (cbindgen: ignore)
/// cbindgen:ignore
mod pcm;
pub mod resample;
pub mod soundboard;
// Where a stream's bytes come from (cbindgen: ignore)
/// cbindgen:ignore
mod source;
pub mod stream;
pub mod synth;
pub mod vorbis;
// Microsoft's COM interfaces are declared in here; they are not part of this library's C interface (cbindgen: ignore)
/// cbindgen:ignore
#[cfg(any(windows, test))]
mod wasapi;
pub mod wav;

pub use buffer::{
    AudioBuffer, BK_AUDIO_MAX_CHANNELS, BK_AUDIO_MAX_SAMPLES, BK_AUDIO_MAX_SAMPLE_RATE, BK_AUDIO_MIN_SAMPLE_RATE,
};
