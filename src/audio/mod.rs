//! Audio: buffers, decoding, synthesis and analysis (and, in later layers, effects and mixing).
//!
//! The foundation is [`AudioBuffer`]: interleaved 32-bit float samples with a sample rate and a channel count.
//! Everything else produces or transforms one:
//!
//! - [`decode`] reads audio files: WAV, AIFF, CAF and FLAC today (each decoder is written in this crate), and [`wav`]
//!   writes WAV files;
//! - [`synth`] generates sound: oscillators, noise, sweeps, envelopes, notes;
//! - [`resample`] converts sample rates; [`analysis`] measures what you have (spectrum, pitch, level).
//!
//! No function here panics on bad input: sizes, rates and channel counts are validated and reported as errors.

// Newer clippy suggests `is_multiple_of` and `repeat_n`, which older compilers do not have; the plain forms are kept so
// the crate builds on the Rust versions people actually have.
#![allow(unknown_lints)]
#![allow(clippy::manual_is_multiple_of)]

pub mod adpcm;
pub mod aiff;
pub mod analysis;
pub mod buffer;
pub mod caf;
pub mod decode;
pub mod flac;
mod mp3;
mod mp3_tables;
mod mp3_window;
pub mod ogg;
pub mod resample;
pub mod synth;
pub mod vorbis;
pub mod wav;

pub use buffer::{
    AudioBuffer, BK_AUDIO_MAX_CHANNELS, BK_AUDIO_MAX_SAMPLES, BK_AUDIO_MAX_SAMPLE_RATE, BK_AUDIO_MIN_SAMPLE_RATE,
};
