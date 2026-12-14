//! Reading audio files.
//!
//! Every decoder here is written in this crate. The format is recognised from the file's contents, never its name.
//!
//! | Format | Support |
//! |---|---|
//! | WAV | PCM 8/16/24/32-bit, 32/64-bit float, A-law, µ-law, IMA ADPCM, Microsoft ADPCM |
//! | AIFF, AIFF-C | big-endian PCM 8 to 32-bit, little-endian (`sowt`), float, A-law, µ-law |
//! | CAF | linear PCM 8 to 32-bit either way round, float, A-law, µ-law |
//! | FLAC | everything the format allows (1 to 8 channels, 4 to 32 bits) |
//! | Ogg Vorbis | what libvorbis writes (floor type 1, all residue types, channel coupling, 1 to 8 channels) |
//! | MP3 | MPEG-1, 2 and 2.5 Layer III, all nine sample rates, mono and stereo (not Layers I and II, not free format) |
//!
//! Not supported yet, and said so in the error: AAC and ALAC (MP4/M4A), Opus (also inside Ogg), Matroska, WMA.
//!
//! A damaged file gives what could be decoded before the damage when there is any, and an error otherwise. Nothing
//! here panics on bad input.

use super::buffer::AudioBuffer;
use super::{aiff, caf, flac, mp3, vorbis, wav};
use super::{cancel, AudioError};
use crate::{ErrorKind, Runner};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// The biggest file read from disk (1 GiB).
pub const BK_AUDIO_MAX_FILE_BYTES: u64 = 1 << 30;

/// What kind of audio or media file this looks like, from its first bytes: `"wav"`, `"aiff"`, `"caf"`, `"flac"`,
/// `"ogg"`, `"mp3"`, `"mp4"` or `"matroska"`. None if it is none of those. (Recognising a format is not the same as
/// being able to decode it.)
pub fn detect_format(data: &[u8]) -> Option<&'static str> {
    if wav::is_wav(data) {
        Some("wav")
    } else if aiff::is_aiff(data) {
        Some("aiff")
    } else if caf::is_caf(data) {
        Some("caf")
    } else if flac::is_flac(data) {
        Some("flac")
    } else if data.starts_with(b"OggS") {
        Some("ogg")
    } else if data.len() >= 8 && &data[4..8] == b"ftyp" {
        Some("mp4")
    } else if data.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        Some("matroska")
    } else if data.starts_with(b"ID3") || looks_like_mp3_frame(data) {
        Some("mp3")
    } else {
        None
    }
}

/// An MPEG audio frame header: 11 set sync bits, and version, layer, bitrate and sample rate fields that are valid.
fn looks_like_mp3_frame(d: &[u8]) -> bool {
    d.len() >= 4
        && d[0] == 0xFF
        && d[1] & 0xE0 == 0xE0
        && (d[1] >> 3) & 3 != 1
        && (d[1] >> 1) & 3 != 0
        && d[2] >> 4 != 0xF
        && (d[2] >> 2) & 3 != 3
}

/// Decode an audio file's bytes.
pub fn decode(data: &[u8]) -> Result<AudioBuffer, AudioError> {
    // The decoders parse untrusted bytes: if one has a bug, that is an error for this file, not a crash.
    catch_unwind(AssertUnwindSafe(|| decode_inner(data))).unwrap_or_else(|_| {
        Err(AudioError::new(ErrorKind::Decode, "the audio file could not be read (the decoder failed on it)"))
    })
}

/// [`decode`] with a [`Runner`]'s cancel flag (0.36): the decoders check it between frames, packets and blocks of
/// samples, and a cancelled call gives an error of kind [`Cancelled`](crate::ErrorKind::Cancelled). With the flag
/// not set the result is [`decode`]'s.
///
/// ```
/// use brightkiln::audio::decode::decode_on;
/// use brightkiln::audio::synth::{tone, Waveform};
/// use brightkiln::audio::wav::{encode_wav, WavFormat};
/// use brightkiln::Runner;
/// use std::sync::{atomic::AtomicBool, Arc};
///
/// let wav = encode_wav(&tone(Waveform::Sine, 440.0, 0.1, 8000, 0.5).unwrap(), WavFormat::Pcm16).unwrap();
/// let stop = Arc::new(AtomicBool::new(true));
/// assert!(decode_on(&wav, &Runner::new(1).with_cancel(stop)).unwrap_err().is_cancelled());
/// assert_eq!(decode_on(&wav, &Runner::new(1)).unwrap().frames(), 800);
/// ```
pub fn decode_on(data: &[u8], runner: &Runner) -> Result<AudioBuffer, AudioError> {
    if runner.cancelled() {
        return Err(AudioError::cancelled());
    }
    let got = cancel::on(runner, || decode(data));
    cancelled_after(got, runner)
}

/// A call's result, or the cancelled error when the flag was set during it (a decoder that keeps what came before
/// damage may have stopped at the cancel and given what it had).
pub(crate) fn cancelled_after<T>(got: Result<T, AudioError>, runner: &Runner) -> Result<T, AudioError> {
    if runner.cancelled() {
        Err(AudioError::cancelled())
    } else {
        got
    }
}

/// Read and decode a file.
pub fn decode_file(path: impl AsRef<std::path::Path>) -> Result<AudioBuffer, AudioError> {
    let data = read_file(path.as_ref())?;
    decode(&data).map_err(|e| e.in_file(path.as_ref()))
}

/// [`decode_file`] with a [`Runner`]'s cancel flag, as [`decode_on`] (0.36).
pub fn decode_file_on(path: impl AsRef<std::path::Path>, runner: &Runner) -> Result<AudioBuffer, AudioError> {
    if runner.cancelled() {
        return Err(AudioError::cancelled());
    }
    let data = read_file(path.as_ref())?;
    decode_on(&data, runner).map_err(|e| e.in_file(path.as_ref()))
}

/// Reads a file of at most [`BK_AUDIO_MAX_FILE_BYTES`].
pub(crate) fn read_file(p: &std::path::Path) -> Result<Vec<u8>, AudioError> {
    let path = p.display();
    let meta = std::fs::metadata(p).map_err(|e| AudioError::io(format!("could not open {path}: {e}")))?;
    if !meta.is_file() {
        return Err(AudioError::io(format!("{path} is not a file")));
    }
    if meta.len() > BK_AUDIO_MAX_FILE_BYTES {
        return Err(AudioError::new(
            ErrorKind::Limit,
            format!("{path} is too big ({} bytes; the limit is {BK_AUDIO_MAX_FILE_BYTES})", meta.len()),
        ));
    }
    std::fs::read(p).map_err(|e| AudioError::io(format!("could not read {path}: {e}")))
}

fn decode_inner(data: &[u8]) -> Result<AudioBuffer, AudioError> {
    if data.is_empty() {
        return Err(AudioError::new(ErrorKind::Decode, "the audio file is empty"));
    }
    match detect_format(data) {
        Some("wav") => wav::decode_wav(data),
        Some("aiff") => aiff::decode_aiff(data),
        Some("caf") => caf::decode_caf(data),
        Some("flac") => flac::decode_flac(data),
        Some("ogg") => vorbis::decode_ogg_vorbis(data),
        Some("mp3") => mp3::decode_mp3(data),
        Some("mp4") => Err(AudioError::new(ErrorKind::Unsupported, "MP4/M4A files (AAC, ALAC) are not supported yet")),
        Some("matroska") => Err(AudioError::new(ErrorKind::Unsupported, "Matroska/WebM files are not supported yet")),
        _ => Err(AudioError::new(
            ErrorKind::Decode,
            "this is not a recognised audio file (WAV, AIFF, CAF, FLAC, Ogg Vorbis and MP3 are supported)",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::dominant_frequency;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/").to_string() + name)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn channel(b: &AudioBuffer, ch: usize) -> AudioBuffer {
        let c = b.channels() as usize;
        AudioBuffer::from_samples(b.sample_rate(), 1, b.samples().iter().skip(ch).step_by(c).copied().collect())
            .unwrap()
    }

    /// (file, how far the peak may be from 0.5): everything supported so far is exactly 0.5 s of 440 Hz at 22050 Hz
    const SUPPORTED_TONES: &[(&str, f32)] = &[
        ("tone_pcm8.wav", 0.02),
        ("tone_pcm16.wav", 0.001),
        ("tone_pcm24.wav", 0.001),
        ("tone_f32.wav", 0.001),
        ("tone_alaw.wav", 0.03),
        ("tone_mulaw.wav", 0.03),
        ("tone.aiff", 0.001),
        ("tone_aifc_sowt.aifc", 0.001),
        ("tone_aiff_24.aiff", 0.001),
        ("tone_aifc_f32.aifc", 0.001),
        ("tone_aifc_ulaw.aifc", 0.03),
        ("tone.caf", 0.001),
        ("tone_caf_24.caf", 0.001),
        ("tone_caf_f32.caf", 0.001),
        ("tone_caf_be16.caf", 0.001),
        ("tone_caf_ulaw.caf", 0.03),
        ("tone.flac", 0.001),
        ("flac_level0.flac", 0.001),
        ("flac_level12.flac", 0.001),
        ("flac_24bit.flac", 0.001),
        ("tone.ogg", 0.08),
        ("tone_ima_adpcm.wav", 0.05),
        ("tone_ms_adpcm.wav", 0.05),
    ];

    #[test]
    fn every_supported_file_decodes_to_exactly_the_tone_that_went_in() {
        for &(name, peak_tol) in SUPPORTED_TONES {
            let b = decode(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((b.sample_rate(), b.channels(), b.frames()), (22050, 1, 11025), "{name}");
            assert!((b.peak() - 0.5).abs() <= peak_tol, "{name}: peak {}", b.peak());
            let f = dominant_frequency(&b).unwrap() as f64;
            assert!((f - 440.0).abs() < 1.0, "{name}: pitch {f}");
        }
    }

    #[test]
    fn stereo_keeps_the_channels_in_order() {
        for name in ["stereo_44k.wav", "stereo_44k.flac", "stereo_44k.ogg"] {
            let b = decode(&fixture(name)).unwrap();
            assert_eq!((b.sample_rate(), b.channels(), b.frames()), (44100, 2, 22050), "{name}");
            let (l, r) = (dominant_frequency(&channel(&b, 0)).unwrap(), dominant_frequency(&channel(&b, 1)).unwrap());
            assert!((l - 440.0).abs() < 2.0 && (r - 880.0).abs() < 3.0, "{name}: left {l} Hz, right {r} Hz");
        }
    }

    #[test]
    fn each_format_is_recognised_by_its_contents() {
        for (name, want) in [
            ("tone_pcm16.wav", "wav"),
            ("tone.aiff", "aiff"),
            ("tone_aifc_sowt.aifc", "aiff"),
            ("tone.caf", "caf"),
            ("tone.flac", "flac"),
            ("tone.ogg", "ogg"),
            ("tone.opus", "ogg"),
            ("tone.mp3", "mp3"),
            ("stereo_44k.mp3", "mp3"),
            ("tone_aac.m4a", "mp4"),
            ("tone_alac.m4a", "mp4"),
            ("tone.mka", "matroska"),
        ] {
            assert_eq!(detect_format(&fixture(name)), Some(want), "{name}");
        }
        assert_eq!(detect_format(b"hello, this is text"), None);
        assert_eq!(detect_format(&[]), None);
    }

    #[test]
    fn formats_not_supported_yet_say_so_and_do_not_pretend() {
        for name in ["tone.opus", "tone_aac.m4a", "tone_alac.m4a", "tone.mka"] {
            let e = decode(&fixture(name)).unwrap_err();
            assert!(e.message.contains("not supported yet"), "{name}: {e}");
        }
        assert!(decode(&fixture("tone.wma")).unwrap_err().message.contains("not a recognised"));
        assert!(decode(b"just some text, long enough to be tested").unwrap_err().message.contains("not a recognised"));
        assert!(decode(&[]).unwrap_err().message.contains("empty"));
    }

    #[test]
    fn damaged_and_cut_up_files_never_panic() {
        for name in [
            "tone_pcm16.wav",
            "tone_alaw.wav",
            "tone.aiff",
            "tone_aifc_sowt.aifc",
            "tone.caf",
            "tone.flac",
            "stereo_44k.flac",
            "tone.mp3",
            "tone.ogg",
            "tone_aac.m4a",
        ] {
            let good = fixture(name);
            for n in (0..good.len()).step_by((good.len() / 40).max(1)) {
                let _ = decode(&good[..n]);
            }
            for i in (0..good.len().min(600)).step_by(3) {
                for v in [0x00u8, 0xFF, 0x7F] {
                    let mut d = good.clone();
                    d[i] = v;
                    let _ = decode(&d);
                }
            }
        }
    }

    #[test]
    fn files_can_be_read_from_disk_with_clear_errors() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/tone_pcm16.wav");
        assert_eq!(decode_file(path).unwrap().frames(), 11025);
        assert!(decode_file("/no/such/file.wav").unwrap_err().message.contains("/no/such/file.wav"));
        assert!(decode_file(env!("CARGO_MANIFEST_DIR")).unwrap_err().message.contains("not a file"));
        let opus = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/tone.opus");
        assert!(decode_file(opus).unwrap_err().message.contains("tone.opus"), "an error names the file");
    }
}
