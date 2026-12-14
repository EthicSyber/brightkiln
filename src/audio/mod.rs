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
mod cancel;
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

crate::error::area_error!(
    /// What went wrong in an audio call (0.36: was a `String`): a [`kind`](crate::ErrorKind) and a message.
    ///
    /// Decoding gives [`Decode`](crate::ErrorKind::Decode) for a damaged or unrecognised file,
    /// [`Unsupported`](crate::ErrorKind::Unsupported) for a recognised one that is not supported (MP4, Opus, MP3 Layer
    /// II, ...), [`Limit`](crate::ErrorKind::Limit) for too much audio, [`Io`](crate::ErrorKind::Io) for a file that
    /// cannot be read and [`Cancelled`](crate::ErrorKind::Cancelled) for a cancelled `_on` call; sound devices give
    /// [`Device`](crate::ErrorKind::Device); arguments out of range and bad layout text
    /// [`Invalid`](crate::ErrorKind::Invalid).
    ///
    /// ```
    /// use brightkiln::audio::decode::decode;
    /// use brightkiln::ErrorKind;
    /// let e = decode(b"not audio").unwrap_err();
    /// assert_eq!(e.kind, ErrorKind::Decode);
    /// assert!(e.to_string().starts_with("this is not a recognised audio file"));
    /// ```
    AudioError
);

impl AudioError {
    /// A decoder's message as an error: [`Unsupported`](crate::ErrorKind::Unsupported) when it says something
    /// is not supported, [`Limit`](crate::ErrorKind::Limit) for too much audio, [`Cancelled`](crate::ErrorKind::Cancelled)
    /// when the call's cancel flag is set, else [`Decode`](crate::ErrorKind::Decode).
    pub(crate) fn decode(message: String) -> AudioError {
        use crate::ErrorKind;
        let kind = if cancel::cancelled() {
            return AudioError::cancelled();
        } else if message.contains("not supported") {
            ErrorKind::Unsupported
        } else if message.starts_with("that is too much audio") {
            ErrorKind::Limit
        } else {
            ErrorKind::Decode
        };
        AudioError::new(kind, message)
    }

    /// The same error with a file's path in front of its message (not for a cancel, whose message stays
    /// "cancelled").
    pub(crate) fn in_file(self, path: &std::path::Path) -> AudioError {
        if self.is_cancelled() {
            self
        } else {
            AudioError::new(self.kind, format!("{}: {}", path.display(), self.message))
        }
    }

    /// An error of kind [`Device`](crate::ErrorKind::Device).
    pub(crate) fn device(message: impl Into<String>) -> AudioError {
        AudioError::new(crate::ErrorKind::Device, message)
    }
}
