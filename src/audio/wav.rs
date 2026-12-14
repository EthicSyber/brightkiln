//! WAV files: reading (PCM 8/16/24/32-bit, 32/64-bit float, A-law, µ-law, including the "extensible" form) and
//! writing (16-bit, 24-bit, 32-bit float).
//!
//! IMA and Microsoft ADPCM WAV files are decoded by [`super::adpcm`]. Other kinds (MP3 or AC-3 inside a WAV, say) are
//! refused with an error that begins with [`UNSUPPORTED`].

use super::adpcm;
use super::buffer::{
    AudioBuffer, BK_AUDIO_MAX_CHANNELS, BK_AUDIO_MAX_SAMPLES, BK_AUDIO_MAX_SAMPLE_RATE, BK_AUDIO_MIN_SAMPLE_RATE,
};
use super::pcm::{convert_checked, Codec, Layout, PcmKind};
use super::source::{SliceSource, Source, Window};

/// How to store samples when writing a WAV file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavFormat {
    /// 16-bit integers: the usual choice, plays everywhere.
    Pcm16,
    /// 24-bit integers: more headroom for further editing.
    Pcm24,
    /// 32-bit floats: exact, nothing is clipped.
    Float32,
}

const TAG_PCM: u16 = 1;
const TAG_FLOAT: u16 = 3;
const TAG_MS_ADPCM: u16 = 2;
const TAG_ALAW: u16 = 6;
const TAG_MULAW: u16 = 7;
const TAG_IMA_ADPCM: u16 = 0x11;
const TAG_EXTENSIBLE: u16 = 0xFFFE;

/// The text that begins the error for a WAV that is valid but of a kind this reader does not handle.
pub const UNSUPPORTED: &str = "unsupported WAV format";

fn le16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|x| u16::from_le_bytes([x[0], x[1]]))
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}

/// Is this a RIFF/WAVE file?
pub fn is_wav(data: &[u8]) -> bool {
    data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WAVE"
}

pub(crate) fn alaw_to_i16(a: u8) -> i16 {
    let a = a ^ 0x55;
    let mut t = ((a & 0x0F) as i32) << 4;
    let seg = ((a & 0x70) >> 4) as i32;
    match seg {
        0 => t += 8,
        1 => t += 0x108,
        _ => {
            t += 0x108;
            t <<= seg - 1;
        }
    }
    (if a & 0x80 != 0 { t } else { -t }) as i16
}

pub(crate) fn mulaw_to_i16(u: u8) -> i16 {
    let u = !u;
    let mut t = (((u & 0x0F) as i32) << 3) + 0x84;
    t <<= ((u & 0x70) >> 4) as i32;
    (if u & 0x80 != 0 { 0x84 - t } else { t - 0x84 }) as i16
}

/// The number of frames a WAV file says it holds, from its `fact` chunk (compressed kinds such as ADPCM have one,
/// because their data comes in whole blocks that can run past the real end of the sound).
pub fn fact_frames(data: &[u8]) -> Option<usize> {
    if !is_wav(data) {
        return None;
    }
    let mut pos = 12;
    while pos + 8 <= data.len() {
        let size = le32(data, pos + 4)? as usize;
        if &data[pos..pos + 4] == b"fact" && size >= 4 {
            return le32(data, pos + 8).map(|n| n as usize);
        }
        pos = (pos + 8).checked_add(size)?.checked_add(size & 1)?;
    }
    None
}

/// Where a WAV file's sound is and how it is coded. Reads only the chunk headers and the format chunk.
pub(crate) fn layout<S: Source>(w: &mut Window<S>) -> Result<Layout, String> {
    let len = w.len();
    let head = w.get(0, 12)?.to_vec();
    if !is_wav(&head) {
        return Err("not a WAV file".to_string());
    }
    let (mut tag, mut channels, mut rate, mut block, mut bits) = (0u16, 0u16, 0u32, 0u16, 0u16);
    let mut have_fmt = false;
    let mut fmt_bytes: Vec<u8> = Vec::new();
    let mut pos: u64 = 12;
    let mut payload: Option<(u64, u64)> = None;
    let mut fact: Option<u64> = None;
    let mut fact_done = false;
    while pos + 8 <= len {
        let h = w.get(pos, 8)?.to_vec();
        let id = &h[0..4];
        let size32 = le32(&h, 4).unwrap_or(0);
        let size = size32 as u64;
        let body = pos + 8;
        let available = len - body;
        if id == b"fact" && size >= 4 && !fact_done {
            // the first `fact` chunk that holds a count (what `fact_frames` finds)
            fact_done = true;
            fact = w.exact(body, 4)?.map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as u64);
        }
        if id == b"fmt " {
            // only the first 22 + 4 * 65535 bytes can matter (the most predictor pairs there can be)
            let fmt = w.get(body, size.min(available).min(22 + 4 * 65535) as usize)?.to_vec();
            if fmt.len() < 16 {
                return Err("the WAV format chunk is too short".to_string());
            }
            tag = le16(&fmt, 0).unwrap_or(0);
            channels = le16(&fmt, 2).unwrap_or(0);
            rate = le32(&fmt, 4).unwrap_or(0);
            block = le16(&fmt, 12).unwrap_or(0);
            bits = le16(&fmt, 14).unwrap_or(0);
            if tag == TAG_EXTENSIBLE {
                // the real format is the first two bytes of the sub-format GUID
                tag = fmt
                    .get(24..26)
                    .map(|g| u16::from_le_bytes([g[0], g[1]]))
                    .ok_or("the WAV extensible format chunk is too short")?;
            }
            fmt_bytes = fmt;
            have_fmt = true;
        } else if id == b"data" {
            // a streamed file may say 0 or 0xFFFFFFFF: take what is there
            let n = if size == 0 || size > available { available } else { size };
            payload = Some((body, n));
            if have_fmt {
                break;
            }
        }
        pos = body.saturating_add(size).saturating_add(size & 1); // chunks are padded to an even length
    }
    if !fact_done {
        fact = fact_after(w, pos)?;
    }
    if !have_fmt {
        return Err("the WAV file has no format chunk".to_string());
    }
    let (offset, data_len) = payload.ok_or("the WAV file has no sound data")?;
    if channels == 0 || channels > BK_AUDIO_MAX_CHANNELS {
        return Err(format!("{UNSUPPORTED}: {channels} channels (up to {BK_AUDIO_MAX_CHANNELS} are handled)"));
    }
    if !(BK_AUDIO_MIN_SAMPLE_RATE..=BK_AUDIO_MAX_SAMPLE_RATE).contains(&rate) {
        return Err(format!("{UNSUPPORTED}: a sample rate of {rate} Hz"));
    }
    let mut out = Layout {
        sample_rate: rate,
        channels: channels as usize,
        codec: Codec::Pcm(PcmKind::WavU8),
        offset,
        len: data_len,
        frames: None,
    };
    if tag == TAG_IMA_ADPCM || tag == TAG_MS_ADPCM {
        let block_align = block as usize;
        let ch = channels as usize;
        out.codec = if tag == TAG_IMA_ADPCM {
            if block_align < 8 * ch || (block_align - 4 * ch) % (4 * ch) != 0 {
                return Err(format!("unsupported IMA ADPCM block size ({block_align} bytes for {channels} channels)"));
            }
            Codec::Ima(block_align)
        } else {
            // the format chunk carries the predictor pairs: after the 18-byte header come the samples-per-block, the
            // number of pairs, and the pairs themselves
            let count = fmt_bytes.get(20..22).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as usize);
            let pairs: Vec<(i32, i32)> = (0..count)
                .filter_map(|i| {
                    let at = 22 + i * 4;
                    let b = fmt_bytes.get(at..at + 4)?;
                    Some((i16::from_le_bytes([b[0], b[1]]) as i32, i16::from_le_bytes([b[2], b[3]]) as i32))
                })
                .collect();
            let pairs =
                if pairs.len() == count && count > 0 { pairs } else { adpcm::MS_STANDARD_COEFFICIENTS.to_vec() };
            if ch > 2 || block_align < 7 * ch {
                return Err(format!(
                    "unsupported Microsoft ADPCM block size ({block_align} bytes for {channels} channels)"
                ));
            }
            Codec::Ms(block_align, pairs)
        };
        // blocks hold more than the sound: the `fact` chunk says how much is real
        out.frames = fact;
        return Ok(out);
    }
    let kind = match (tag, bits) {
        (TAG_PCM, 8) => PcmKind::WavU8,
        (TAG_ALAW, 8) => PcmKind::Alaw,
        (TAG_MULAW, 8) => PcmKind::Mulaw,
        (TAG_PCM, 16) => PcmKind::WavS16,
        (TAG_PCM, 24) => PcmKind::WavS24,
        (TAG_PCM, 32) => PcmKind::WavS32,
        (TAG_FLOAT, 32) => PcmKind::WavF32,
        (TAG_FLOAT, 64) => PcmKind::WavF64,
        _ => return Err(format!("{UNSUPPORTED} (format {tag}, {bits} bits)")),
    };
    if block as usize != kind.bytes() * channels as usize {
        return Err(format!("{UNSUPPORTED}: the block size {block} does not fit {channels} channels of {bits} bits"));
    }
    out.codec = Codec::Pcm(kind);
    Ok(out)
}

/// The `fact` chunk's frame count, looking on from `pos` (the layout walk stops at the data chunk; the `fact` chunk
/// may come after it).
fn fact_after<S: Source>(w: &mut Window<S>, mut pos: u64) -> Result<Option<u64>, String> {
    let len = w.len();
    while pos + 8 <= len {
        let h = w.get(pos, 8)?.to_vec();
        let size = le32(&h, 4).unwrap_or(0) as u64;
        if &h[0..4] == b"fact" && size >= 4 {
            return Ok(w.exact(pos + 8, 4)?.map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as u64));
        }
        pos = match (pos + 8).checked_add(size).and_then(|p| p.checked_add(size & 1)) {
            Some(p) => p,
            None => return Ok(None),
        };
    }
    Ok(None)
}

/// Read a WAV file.
pub fn decode_wav(data: &[u8]) -> Result<AudioBuffer, super::AudioError> {
    decode_wav_text(data).map_err(super::AudioError::decode)
}

pub(crate) fn decode_wav_text(data: &[u8]) -> Result<AudioBuffer, String> {
    let mut w = Window::new(SliceSource(data));
    let layout = layout(&mut w)?;
    let payload = &data[layout.offset as usize..(layout.offset + layout.len) as usize];
    let channels = layout.channels as u16;
    match &layout.codec {
        Codec::Ima(_) | Codec::Ms(_, _) => {
            let samples = match &layout.codec {
                Codec::Ima(block) => adpcm::decode_ima_text(payload, layout.channels, *block)?,
                Codec::Ms(block, pairs) => adpcm::decode_ms_text(payload, layout.channels, *block, pairs)?,
                Codec::Pcm(_) => unreachable!(),
            };
            let all = AudioBuffer::from_i16(layout.sample_rate, channels, &samples).map_err(|e| e.message)?;
            Ok(match layout.frames {
                Some(n) if n > 0 && (n as usize) < all.frames() => all.slice(0, n as usize),
                _ => all,
            })
        }
        Codec::Pcm(kind) => {
            let per = kind.bytes();
            let samples = payload.len() / per;
            let samples = samples - samples % channels as usize; // whole frames only (a truncated file loses its last bit)
            if samples > BK_AUDIO_MAX_SAMPLES {
                return Err(format!("that is too much audio ({samples} samples)"));
            }
            let mut out = Vec::with_capacity(samples);
            convert_checked(*kind, &payload[..samples * per], &mut out)?;
            AudioBuffer::from_samples(layout.sample_rate, channels, out).map_err(|e| e.message)
        }
    }
}

/// Write audio as a WAV file.
pub fn encode_wav(buf: &AudioBuffer, format: WavFormat) -> Result<Vec<u8>, super::AudioError> {
    let per = match format {
        WavFormat::Pcm16 => 2,
        WavFormat::Pcm24 => 3,
        WavFormat::Float32 => 4,
    };
    let channels = buf.channels();
    let data_len = buf
        .samples()
        .len()
        .checked_mul(per)
        .filter(|n| *n < u32::MAX as usize - 200)
        .ok_or("that is too big for a WAV file (4 GiB)")?;
    // 24-bit and more than two channels use the "extensible" header, as the format requires
    let extensible = channels > 2 || format == WavFormat::Pcm24;
    let tag = if format == WavFormat::Float32 { TAG_FLOAT } else { TAG_PCM };
    let fmt_len: u32 = if extensible { 40 } else { 16 };
    let fact = format == WavFormat::Float32;
    let total = 4 + (8 + fmt_len as usize) + if fact { 12 } else { 0 } + 8 + data_len + (data_len & 1);
    let mut out = Vec::with_capacity(total + 8);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&fmt_len.to_le_bytes());
    out.extend_from_slice(&(if extensible { TAG_EXTENSIBLE } else { tag }).to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&buf.sample_rate().to_le_bytes());
    let block = (per * channels as usize) as u16;
    out.extend_from_slice(&(buf.sample_rate() * block as u32).to_le_bytes());
    out.extend_from_slice(&block.to_le_bytes());
    out.extend_from_slice(&((per * 8) as u16).to_le_bytes());
    if extensible {
        out.extend_from_slice(&22u16.to_le_bytes()); // size of the extension
        out.extend_from_slice(&((per * 8) as u16).to_le_bytes()); // valid bits
        out.extend_from_slice(&0u32.to_le_bytes()); // channel mask: unspecified
        out.extend_from_slice(&tag.to_le_bytes()); // the sub-format GUID: the format tag + a fixed tail
        out.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
    }
    if fact {
        out.extend_from_slice(b"fact");
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&(buf.frames() as u32).to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    match format {
        WavFormat::Pcm16 => {
            for s in buf.to_i16() {
                out.extend_from_slice(&s.to_le_bytes());
            }
        }
        WavFormat::Pcm24 => {
            for &s in buf.samples() {
                let v = (s.clamp(-1.0, 1.0) as f64 * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32;
                out.extend_from_slice(&v.to_le_bytes()[..3]);
            }
        }
        WavFormat::Float32 => {
            for &s in buf.samples() {
                out.extend_from_slice(&s.to_le_bytes());
            }
        }
    }
    if data_len & 1 == 1 {
        out.push(0);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(channels: u16, frames: usize) -> AudioBuffer {
        let data = (0..frames * channels as usize).map(|i| (i as f32 * 0.37).sin() * 0.9).collect();
        AudioBuffer::from_samples(22050, channels, data).unwrap()
    }

    fn max_diff(a: &AudioBuffer, b: &AudioBuffer) -> f32 {
        a.samples().iter().zip(b.samples()).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn every_format_round_trips_within_its_precision() {
        for channels in [1u16, 2, 3, 6] {
            let b = pattern(channels, 500);
            for (fmt, tol) in [
                (WavFormat::Pcm16, 1.0 / 65536.0 + 1e-7),
                (WavFormat::Pcm24, 1.0 / 16_777_216.0 + 1e-9),
                (WavFormat::Float32, 0.0),
            ] {
                let back = decode_wav(&encode_wav(&b, fmt).unwrap()).unwrap();
                assert_eq!(
                    (back.sample_rate(), back.channels(), back.frames()),
                    (22050, channels, 500),
                    "{fmt:?} x{channels}"
                );
                assert!(max_diff(&b, &back) <= tol, "{fmt:?} x{channels}: error {}", max_diff(&b, &back));
            }
        }
    }

    #[test]
    fn loud_samples_are_clipped_not_wrapped_in_integer_formats() {
        let b = AudioBuffer::from_samples(8000, 1, vec![3.0, -3.0]).unwrap();
        let back = decode_wav(&encode_wav(&b, WavFormat::Pcm16).unwrap()).unwrap();
        assert!(back.samples()[0] > 0.99 && back.samples()[1] < -0.99);
        let exact = decode_wav(&encode_wav(&b, WavFormat::Float32).unwrap()).unwrap();
        assert_eq!(exact.samples(), &[3.0, -3.0], "float keeps what integers cannot");
    }

    #[test]
    fn the_header_is_well_formed() {
        let w = encode_wav(&pattern(2, 10), WavFormat::Pcm16).unwrap();
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize, w.len() - 8);
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(w.len(), 44 + 10 * 2 * 2, "the classic 44-byte header for plain stereo 16-bit");
        let e = encode_wav(&pattern(1, 10), WavFormat::Pcm24).unwrap();
        assert_eq!(
            u16::from_le_bytes(e[20..22].try_into().unwrap()),
            TAG_EXTENSIBLE,
            "24-bit uses the extensible form"
        );
    }

    #[test]
    fn a_truncated_file_gives_what_is_there() {
        let w = encode_wav(&pattern(2, 100), WavFormat::Pcm16).unwrap();
        let cut = decode_wav(&w[..w.len() - 7]).unwrap();
        assert_eq!(cut.frames(), 98, "whole frames only");
    }

    #[test]
    fn a_streamed_file_with_an_unknown_length_is_read_to_the_end() {
        let mut w = encode_wav(&pattern(1, 50), WavFormat::Pcm16).unwrap();
        w[40..44].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        assert_eq!(decode_wav(&w).unwrap().frames(), 50);
    }

    #[test]
    fn extra_chunks_before_the_data_are_skipped() {
        let w = encode_wav(&pattern(1, 20), WavFormat::Pcm16).unwrap();
        let mut with_list = w[..36].to_vec();
        with_list.extend_from_slice(b"LIST");
        with_list.extend_from_slice(&5u32.to_le_bytes());
        with_list.extend_from_slice(&[1, 2, 3, 4, 5, 0]); // 5 bytes + the pad byte
        with_list.extend_from_slice(&w[36..]);
        assert_eq!(decode_wav(&with_list).unwrap().frames(), 20);
    }

    #[test]
    fn g711_matches_the_standard_tables() {
        assert_eq!(mulaw_to_i16(0xFF), 0, "mu-law silence");
        assert_eq!(mulaw_to_i16(0x00), -32124);
        assert_eq!(mulaw_to_i16(0x80), 32124);
        assert_eq!(alaw_to_i16(0xD5), 8, "a-law's smallest positive value");
        assert_eq!(alaw_to_i16(0x55), -8);
        assert_eq!(alaw_to_i16(0xAA), 32256);
        for code in 0..=255u8 {
            assert_eq!(
                alaw_to_i16(code).signum() * alaw_to_i16(code ^ 0x80).signum(),
                -1,
                "the sign bit flips the sign: {code}"
            );
        }
    }

    fn raw_wav(tag: u16, bits: u16, channels: u16, rate: u32, payload: &[u8]) -> Vec<u8> {
        let block = (bits / 8) * channels;
        let mut w = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        w.extend_from_slice(&16u32.to_le_bytes());
        for v in [tag, channels] {
            w.extend_from_slice(&v.to_le_bytes());
        }
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&(rate * block as u32).to_le_bytes());
        w.extend_from_slice(&block.to_le_bytes());
        w.extend_from_slice(&bits.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        w.extend_from_slice(payload);
        w
    }

    #[test]
    fn eight_bit_is_unsigned_and_centred_on_128() {
        let b = decode_wav(&raw_wav(TAG_PCM, 8, 1, 8000, &[128, 255, 0])).unwrap();
        assert_eq!(b.samples(), &[0.0, 127.0 / 128.0, -1.0]);
    }

    #[test]
    fn mulaw_and_alaw_files_decode() {
        let m = decode_wav(&raw_wav(TAG_MULAW, 8, 1, 8000, &[0xFF, 0x80, 0x00])).unwrap();
        assert_eq!(m.samples()[0], 0.0);
        assert!(m.samples()[1] > 0.9 && m.samples()[2] < -0.9);
        let a = decode_wav(&raw_wav(TAG_ALAW, 8, 1, 8000, &[0xD5, 0x55])).unwrap();
        assert!(a.samples()[0] > 0.0 && a.samples()[1] < 0.0);
    }

    #[test]
    fn unsupported_and_broken_files_are_errors_with_a_clear_start() {
        assert!(decode_wav(b"nope").unwrap_err().message.contains("not a WAV"));
        let mp3_in_wav = raw_wav(0x55, 16, 1, 8000, &[0; 16]);
        assert!(
            decode_wav(&mp3_in_wav).unwrap_err().message.starts_with(UNSUPPORTED),
            "MP3 in a WAV wrapper is not decoded"
        );
        assert!(decode_wav(&raw_wav(2, 4, 1, 8000, &[0; 16])).is_err(), "an ADPCM file without a usable block size");
        assert!(decode_wav(&raw_wav(TAG_PCM, 16, 0, 8000, &[0; 4])).is_err(), "no channels");
        assert!(decode_wav(&raw_wav(TAG_PCM, 16, 9, 8000, &[0; 36])).is_err(), "too many channels");
        assert!(decode_wav(&raw_wav(TAG_PCM, 16, 1, 10, &[0; 4])).is_err(), "absurd rate");
        assert!(decode_wav(b"RIFF\0\0\0\0WAVEfmt ").is_err(), "cut inside the header");
        let mut no_data = raw_wav(TAG_PCM, 16, 1, 8000, &[]);
        no_data.truncate(36);
        assert!(decode_wav(&no_data).unwrap_err().message.contains("no sound data"));
        let mut bad_block = raw_wav(TAG_PCM, 16, 1, 8000, &[0; 4]);
        bad_block[32] = 9; // the block size no longer fits
        assert!(decode_wav(&bad_block).is_err());
    }

    #[test]
    fn nothing_in_a_damaged_header_makes_the_reader_panic() {
        let good = encode_wav(&pattern(2, 30), WavFormat::Pcm16).unwrap();
        for i in 0..good.len().min(80) {
            for v in [0u8, 1, 0x7F, 0x80, 0xFF] {
                let mut d = good.clone();
                d[i] = v;
                let _ = decode_wav(&d); // an error or a result, never a panic
            }
        }
        for n in 0..good.len() {
            let _ = decode_wav(&good[..n]);
        }
    }
}
