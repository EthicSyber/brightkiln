//! AIFF and AIFF-C files (the Apple/Amiga audio format): big-endian PCM of 8 to 32 bits, 32/64-bit floats, µ-law and
//! A-law, and the little-endian PCM variant (`sowt`).

use super::buffer::{AudioBuffer, BK_AUDIO_MAX_SAMPLES};
use super::wav::{alaw_to_i16, mulaw_to_i16};

/// Is this an AIFF or AIFF-C file?
pub fn is_aiff(data: &[u8]) -> bool {
    data.len() >= 12 && &data[0..4] == b"FORM" && (&data[8..12] == b"AIFF" || &data[8..12] == b"AIFC")
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|x| u16::from_be_bytes([x[0], x[1]]))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
}

/// The 80-bit IEEE extended float AIFF uses for the sample rate.
fn extended_to_f64(b: &[u8]) -> f64 {
    let exponent = (((b[0] & 0x7F) as i32) << 8) | b[1] as i32;
    let mantissa = u64::from_be_bytes([b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9]]);
    if exponent == 0 && mantissa == 0 {
        return 0.0;
    }
    let v = mantissa as f64 * ((exponent - 16383 - 63) as f64).exp2();
    if b[0] & 0x80 != 0 {
        -v
    } else {
        v
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    PcmBig,
    PcmLittle,
    Float,
    Mulaw,
    Alaw,
}

/// Read an AIFF or AIFF-C file.
pub fn decode_aiff(data: &[u8]) -> Result<AudioBuffer, String> {
    if !is_aiff(data) {
        return Err("not an AIFF file".to_string());
    }
    let is_c = &data[8..12] == b"AIFC";
    let (mut channels, mut frames_declared, mut bits, mut rate) = (0usize, 0usize, 0usize, 0.0f64);
    let mut kind = Kind::PcmBig;
    let mut have_comm = false;
    let mut sound: Option<&[u8]> = None;
    let mut pos = 12;
    while pos + 8 <= data.len() {
        let id = &data[pos..pos + 4];
        let size = be32(data, pos + 4).unwrap_or(0) as usize;
        let body = pos + 8;
        let body_end = body.saturating_add(size).min(data.len());
        let chunk = &data[body..body_end];
        if id == b"COMM" {
            if chunk.len() < 18 {
                return Err("the AIFF format chunk is too short".to_string());
            }
            channels = be16(chunk, 0).unwrap_or(0) as usize;
            frames_declared = be32(chunk, 2).unwrap_or(0) as usize;
            bits = be16(chunk, 6).unwrap_or(0) as usize;
            rate = extended_to_f64(&chunk[8..18]);
            kind = Kind::PcmBig;
            if is_c {
                let code = chunk.get(18..22).ok_or("the AIFF-C format chunk is too short")?;
                kind = match code {
                    b"NONE" | b"none" | b"twos" => Kind::PcmBig,
                    b"sowt" => Kind::PcmLittle,
                    b"fl32" | b"FL32" | b"fl64" | b"FL64" => Kind::Float,
                    b"ulaw" | b"ULAW" => Kind::Mulaw,
                    b"alaw" | b"ALAW" => Kind::Alaw,
                    other => {
                        return Err(format!("unsupported AIFF-C compression {:?}", String::from_utf8_lossy(other)))
                    }
                };
                if kind == Kind::Float {
                    bits = if code.eq_ignore_ascii_case(b"fl64") { 64 } else { 32 };
                }
            }
            have_comm = true;
        } else if id == b"SSND" {
            if chunk.len() < 8 {
                return Err("the AIFF sound chunk is too short".to_string());
            }
            let offset = be32(chunk, 0).unwrap_or(0) as usize;
            sound = Some(chunk.get(8usize.saturating_add(offset)..).unwrap_or(&[]));
        }
        pos = body.saturating_add(size).saturating_add(size & 1);
    }
    if !have_comm {
        return Err("the AIFF file has no format chunk".to_string());
    }
    let sound = sound.ok_or("the AIFF file has no sound data")?;
    if !rate.is_finite() || rate < 1.0 || rate > u32::MAX as f64 {
        return Err(format!("the AIFF file has an impossible sample rate ({rate})"));
    }
    let rate = rate.round() as u32;
    // bytes per sample
    let per = match kind {
        Kind::Mulaw | Kind::Alaw => 1,
        Kind::Float => bits / 8,
        _ => bits.div_ceil(8),
    };
    let valid = match kind {
        Kind::Float => bits == 32 || bits == 64,
        Kind::Mulaw | Kind::Alaw => true,
        _ => (1..=32).contains(&bits),
    };
    if channels == 0 || !valid || per == 0 {
        return Err(format!("unsupported AIFF format ({channels} channels, {bits} bits)"));
    }
    let frames = frames_declared.min(sound.len() / (per * channels));
    let samples =
        frames.checked_mul(channels).filter(|n| *n <= BK_AUDIO_MAX_SAMPLES).ok_or("that is too much audio")?;
    let b = &sound[..samples * per];
    let out: Vec<f32> = match kind {
        Kind::Mulaw => b.iter().map(|&v| mulaw_to_i16(v) as f32 / 32768.0).collect(),
        Kind::Alaw => b.iter().map(|&v| alaw_to_i16(v) as f32 / 32768.0).collect(),
        Kind::Float if per == 4 => b.chunks_exact(4).map(|v| f32::from_be_bytes([v[0], v[1], v[2], v[3]])).collect(),
        Kind::Float => b
            .chunks_exact(8)
            .map(|v| f64::from_be_bytes([v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]]) as f32)
            .collect(),
        Kind::PcmBig | Kind::PcmLittle => {
            // an integer of `bits` bits, stored left-aligned in `per` bytes: the top bit of the top byte is the sign
            let scale = 1.0 / (1u64 << (8 * per - 1)) as f64;
            b.chunks_exact(per)
                .map(|v| {
                    let mut x: i64 = 0;
                    if kind == Kind::PcmBig {
                        for &byte in v {
                            x = (x << 8) | byte as i64;
                        }
                    } else {
                        for &byte in v.iter().rev() {
                            x = (x << 8) | byte as i64;
                        }
                    }
                    let sign_bit = 1i64 << (8 * per - 1);
                    if x & sign_bit != 0 {
                        x -= sign_bit << 1;
                    }
                    (x as f64 * scale) as f32
                })
                .collect()
        }
    };
    AudioBuffer::from_samples(rate, channels as u16, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/").to_string() + name).unwrap()
    }

    /// Build an AIFF/AIFF-C file: `compression` None makes plain AIFF.
    fn build(
        compression: Option<&[u8; 4]>,
        channels: u16,
        bits: u16,
        rate: f64,
        payload: &[u8],
        frames: u32,
    ) -> Vec<u8> {
        let mut comm = Vec::new();
        comm.extend_from_slice(&channels.to_be_bytes());
        comm.extend_from_slice(&frames.to_be_bytes());
        comm.extend_from_slice(&bits.to_be_bytes());
        // the sample rate as an 80-bit extended float
        let exp = rate.log2().floor() as i32;
        let mant = (rate * 2f64.powi(63 - exp)) as u64;
        comm.extend_from_slice(&((16383 + exp) as u16).to_be_bytes());
        comm.extend_from_slice(&mant.to_be_bytes());
        if let Some(c) = compression {
            comm.extend_from_slice(c);
            comm.extend_from_slice(&[0, 0]); // an empty Pascal string, padded
        }
        let mut f = b"FORM\0\0\0\0".to_vec();
        f.extend_from_slice(if compression.is_some() { b"AIFC" } else { b"AIFF" });
        f.extend_from_slice(b"COMM");
        f.extend_from_slice(&(comm.len() as u32).to_be_bytes());
        f.extend_from_slice(&comm);
        f.extend_from_slice(b"SSND");
        f.extend_from_slice(&(payload.len() as u32 + 8).to_be_bytes());
        f.extend_from_slice(&[0; 8]);
        f.extend_from_slice(payload);
        f
    }

    #[test]
    fn the_extended_float_sample_rates_decode() {
        for rate in [8000.0, 11025.0, 22050.0, 44100.0, 48000.0, 96000.0, 192000.0] {
            let b = decode_aiff(&build(None, 1, 16, rate, &[0, 0], 1)).unwrap();
            assert_eq!(b.sample_rate(), rate as u32);
        }
    }

    #[test]
    fn every_pcm_width_is_signed_big_endian_and_exact() {
        let sixteen =
            decode_aiff(&build(None, 1, 16, 8000.0, &[0x80, 0x00, 0x7F, 0xFF, 0x00, 0x01, 0xFF, 0xFF], 4)).unwrap();
        assert_eq!(sixteen.samples(), &[-1.0, 32767.0 / 32768.0, 1.0 / 32768.0, -1.0 / 32768.0]);
        let eight = decode_aiff(&build(None, 1, 8, 8000.0, &[0x80, 0x7F, 0x00], 3)).unwrap();
        assert_eq!(eight.samples(), &[-1.0, 127.0 / 128.0, 0.0], "AIFF 8-bit is signed, unlike WAV's");
        let twenty_four = decode_aiff(&build(None, 1, 24, 8000.0, &[0x80, 0, 0, 0x7F, 0xFF, 0xFF], 2)).unwrap();
        assert_eq!(twenty_four.samples(), &[-1.0, 8_388_607.0 / 8_388_608.0]);
        let thirty_two = decode_aiff(&build(None, 1, 32, 8000.0, &[0x80, 0, 0, 0, 0x40, 0, 0, 0], 2)).unwrap();
        assert_eq!(thirty_two.samples(), &[-1.0, 0.5]);
        let twelve_in_two_bytes = decode_aiff(&build(None, 1, 12, 8000.0, &[0x40, 0x00], 1)).unwrap();
        assert_eq!(twelve_in_two_bytes.samples(), &[0.5], "odd widths are stored left-aligned");
    }

    #[test]
    fn little_endian_float_and_g711_variants() {
        let sowt = decode_aiff(&build(Some(b"sowt"), 1, 16, 8000.0, &[0x00, 0x80, 0xFF, 0x7F], 2)).unwrap();
        assert_eq!(sowt.samples(), &[-1.0, 32767.0 / 32768.0]);
        let mut f32be = Vec::new();
        for v in [0.25f32, -0.5] {
            f32be.extend_from_slice(&v.to_be_bytes());
        }
        assert_eq!(decode_aiff(&build(Some(b"fl32"), 1, 32, 8000.0, &f32be, 2)).unwrap().samples(), &[0.25, -0.5]);
        let mut f64be = Vec::new();
        f64be.extend_from_slice(&0.125f64.to_be_bytes());
        assert_eq!(decode_aiff(&build(Some(b"fl64"), 1, 64, 8000.0, &f64be, 1)).unwrap().samples(), &[0.125]);
        let ulaw = decode_aiff(&build(Some(b"ulaw"), 1, 16, 8000.0, &[0xFF, 0x80], 2)).unwrap();
        assert_eq!(ulaw.samples()[0], 0.0);
        assert!(ulaw.samples()[1] > 0.9);
    }

    #[test]
    fn stereo_frames_stay_interleaved() {
        let b = decode_aiff(&build(None, 2, 16, 8000.0, &[0x10, 0, 0x20, 0, 0x30, 0, 0x40, 0], 2)).unwrap();
        assert_eq!((b.channels(), b.frames()), (2, 2));
        assert_eq!(b.frame(1), &[0x3000 as f32 / 32768.0, 0x4000 as f32 / 32768.0]);
    }

    #[test]
    fn the_real_files_decode_to_exactly_the_pcm_the_wav_has() {
        let wav = super::super::wav::decode_wav(&fixture("tone_pcm16.wav")).unwrap();
        for name in ["tone.aiff", "tone_aifc_sowt.aifc"] {
            assert_eq!(decode_aiff(&fixture(name)).unwrap().samples(), wav.samples(), "{name}");
        }
        let wav24 = super::super::wav::decode_wav(&fixture("tone_pcm24.wav")).unwrap();
        let aiff24 = decode_aiff(&fixture("tone_aiff_24.aiff")).unwrap();
        assert_eq!(aiff24.samples(), wav24.samples());
        let f32wav = super::super::wav::decode_wav(&fixture("tone_f32.wav")).unwrap();
        assert_eq!(decode_aiff(&fixture("tone_aifc_f32.aifc")).unwrap().samples(), f32wav.samples());
        let mulaw = super::super::wav::decode_wav(&fixture("tone_mulaw.wav")).unwrap();
        assert_eq!(decode_aiff(&fixture("tone_aifc_ulaw.aifc")).unwrap().samples(), mulaw.samples());
    }

    #[test]
    fn a_short_data_chunk_gives_the_whole_frames_there_are() {
        let b = decode_aiff(&build(None, 2, 16, 8000.0, &[0; 10], 100)).unwrap();
        assert_eq!(b.frames(), 2, "10 bytes hold two 4-byte frames; the header's claim of 100 is not believed");
    }

    #[test]
    fn unsupported_and_broken_files_are_clear_errors() {
        assert!(decode_aiff(b"nope").is_err());
        assert!(decode_aiff(&build(Some(b"ima4"), 1, 16, 8000.0, &[0; 4], 1)).unwrap_err().contains("ima4"));
        assert!(decode_aiff(&build(None, 0, 16, 8000.0, &[0; 4], 1)).is_err(), "no channels");
        assert!(decode_aiff(&build(None, 1, 0, 8000.0, &[0; 4], 1)).is_err(), "no bits");
        assert!(decode_aiff(&build(None, 1, 33, 8000.0, &[0; 8], 1)).is_err(), "too many bits");
        assert!(decode_aiff(b"FORM\0\0\0\0AIFF").unwrap_err().contains("no format"));
    }

    #[test]
    fn damage_never_panics() {
        let good = fixture("tone_aifc_sowt.aifc");
        for i in 0..good.len().min(120) {
            for v in [0u8, 1, 0x7F, 0x80, 0xFF] {
                let mut d = good.clone();
                d[i] = v;
                let _ = decode_aiff(&d);
            }
        }
        for n in 0..good.len().min(200) {
            let _ = decode_aiff(&good[..n]);
        }
    }
}
