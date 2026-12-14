//! CAF files (Apple's Core Audio Format): linear PCM of 8 to 32 bits in either byte order, 32/64-bit floats, µ-law and
//! A-law.

use super::buffer::{AudioBuffer, BK_AUDIO_MAX_SAMPLES};
use super::pcm::{convert_checked, Codec, Layout, PcmKind};
use super::source::{SliceSource, Source, Window};

/// Is this a CAF file?
pub fn is_caf(data: &[u8]) -> bool {
    data.len() >= 8 && &data[0..4] == b"caff"
}

/// Where a CAF file's sound is and how it is coded.
pub(crate) fn layout<S: Source>(w: &mut Window<S>) -> Result<Layout, String> {
    let len = w.len();
    let head = w.get(0, 8)?.to_vec();
    if !is_caf(&head) {
        return Err("not a CAF file".to_string());
    }
    let mut desc: Option<(f64, [u8; 4], u32)> = None; // rate, format, flags
    let (mut bits, mut channels, mut bytes_per_packet) = (0usize, 0usize, 0usize);
    let mut payload: Option<(u64, u64)> = None;
    let mut pos: u64 = 8;
    while pos + 12 <= len {
        let h = w.get(pos, 12)?.to_vec();
        let kind = &h[0..4];
        let size = i64::from_be_bytes(h[4..12].try_into().unwrap());
        let body = pos + 12;
        // a data chunk may have size -1, meaning "to the end of the file"
        let end = if size < 0 { len } else { body.saturating_add(size as u64).min(len) };
        if kind == b"desc" {
            let chunk = w.get(body, (end - body).min(32) as usize)?.to_vec();
            if chunk.len() < 32 {
                return Err("the CAF description chunk is too short".to_string());
            }
            let rate = f64::from_be_bytes(chunk[0..8].try_into().unwrap());
            let format: [u8; 4] = chunk[8..12].try_into().unwrap();
            let flags = u32::from_be_bytes(chunk[12..16].try_into().unwrap());
            bytes_per_packet = u32::from_be_bytes(chunk[16..20].try_into().unwrap()) as usize;
            channels = u32::from_be_bytes(chunk[24..28].try_into().unwrap()) as usize;
            bits = u32::from_be_bytes(chunk[28..32].try_into().unwrap()) as usize;
            desc = Some((rate, format, flags));
        } else if kind == b"data" {
            // the first four bytes are an edit count
            payload = Some(if body + 4 <= end { (body + 4, end - body - 4) } else { (end, 0) });
        }
        if size < 0 {
            break;
        }
        pos = body.saturating_add(size as u64);
    }
    let (rate, format, flags) = desc.ok_or("the CAF file has no description chunk")?;
    let (offset, data_len) = payload.ok_or("the CAF file has no sound data")?;
    if !rate.is_finite() || rate < 1.0 || rate > u32::MAX as f64 {
        return Err(format!("the CAF file has an impossible sample rate ({rate})"));
    }
    if channels == 0 {
        return Err("the CAF file has no channels".to_string());
    }
    let (is_float, little) = (flags & 1 != 0, flags & 2 != 0);
    let kind = match &format {
        b"ulaw" => PcmKind::Mulaw,
        b"alaw" => PcmKind::Alaw,
        b"lpcm" => {
            let per = bits.div_ceil(8);
            let valid = if is_float { bits == 32 || bits == 64 } else { (1..=32).contains(&bits) };
            if !valid || per == 0 {
                return Err(format!(
                    "unsupported CAF format ({bits}-bit linear PCM{})",
                    if is_float { ", float" } else { "" }
                ));
            }
            if bytes_per_packet != 0 && bytes_per_packet != per * channels {
                return Err(format!("unsupported CAF format (packets of {bytes_per_packet} bytes for {channels} channels of {bits} bits)"));
            }
            match (is_float, little) {
                (true, true) => PcmKind::FloatLittle(per),
                (true, false) => PcmKind::FloatBig(per),
                (false, true) => PcmKind::IntLittle(per),
                (false, false) => PcmKind::IntBig(per),
            }
        }
        other => {
            return Err(format!(
                "unsupported CAF format {:?} (only linear PCM, µ-law and A-law)",
                String::from_utf8_lossy(other)
            ))
        }
    };
    Ok(Layout {
        sample_rate: rate.round() as u32,
        channels,
        codec: Codec::Pcm(kind),
        offset,
        len: data_len,
        frames: None,
    })
}

/// Read a CAF file.
pub fn decode_caf(data: &[u8]) -> Result<AudioBuffer, super::AudioError> {
    decode_caf_text(data).map_err(super::AudioError::decode)
}

pub(crate) fn decode_caf_text(data: &[u8]) -> Result<AudioBuffer, String> {
    let layout = layout(&mut Window::new(SliceSource(data)))?;
    let Codec::Pcm(kind) = layout.codec else { unreachable!("CAF is read as PCM only") };
    let payload = &data[layout.offset as usize..(layout.offset + layout.len) as usize];
    let frames = layout.pcm_frames().unwrap_or(0) as usize;
    let samples =
        frames.checked_mul(layout.channels).filter(|n| *n <= BK_AUDIO_MAX_SAMPLES).ok_or("that is too much audio")?;
    let mut out = Vec::with_capacity(samples);
    convert_checked(kind, &payload[..samples * kind.bytes()], &mut out)?;
    AudioBuffer::from_samples(layout.sample_rate, layout.channels as u16, out).map_err(|e| e.message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/").to_string() + name).unwrap()
    }

    fn build(
        format: &[u8; 4],
        flags: u32,
        channels: u32,
        bits: u32,
        rate: f64,
        payload: &[u8],
        data_size: i64,
    ) -> Vec<u8> {
        let mut f = b"caff\0\x01\0\0".to_vec();
        f.extend_from_slice(b"desc");
        f.extend_from_slice(&32i64.to_be_bytes());
        f.extend_from_slice(&rate.to_be_bytes());
        f.extend_from_slice(format);
        f.extend_from_slice(&flags.to_be_bytes());
        f.extend_from_slice(&(channels * bits.div_ceil(8).max(1)).to_be_bytes());
        f.extend_from_slice(&1u32.to_be_bytes());
        f.extend_from_slice(&channels.to_be_bytes());
        f.extend_from_slice(&bits.to_be_bytes());
        f.extend_from_slice(b"data");
        f.extend_from_slice(&data_size.to_be_bytes());
        f.extend_from_slice(&[0; 4]);
        f.extend_from_slice(payload);
        f
    }

    #[test]
    fn integer_pcm_in_either_byte_order() {
        let le = decode_caf(&build(b"lpcm", 2, 1, 16, 8000.0, &[0x00, 0x80, 0xFF, 0x7F], 8)).unwrap();
        assert_eq!(le.samples(), &[-1.0, 32767.0 / 32768.0]);
        let be = decode_caf(&build(b"lpcm", 0, 1, 16, 8000.0, &[0x80, 0x00, 0x7F, 0xFF], 8)).unwrap();
        assert_eq!(be.samples(), le.samples());
        let b24 = decode_caf(&build(b"lpcm", 2, 1, 24, 8000.0, &[0, 0, 0x80, 0xFF, 0xFF, 0x7F], 10)).unwrap();
        assert_eq!(b24.samples(), &[-1.0, 8_388_607.0 / 8_388_608.0]);
        let b8 = decode_caf(&build(b"lpcm", 2, 1, 8, 8000.0, &[0x80, 0x7F], 6)).unwrap();
        assert_eq!(b8.samples(), &[-1.0, 127.0 / 128.0], "CAF's 8-bit integers are signed");
    }

    #[test]
    fn floats_and_g711() {
        let mut p = Vec::new();
        p.extend_from_slice(&0.25f32.to_le_bytes());
        assert_eq!(decode_caf(&build(b"lpcm", 3, 1, 32, 8000.0, &p, 8)).unwrap().samples(), &[0.25]);
        let mut q = Vec::new();
        q.extend_from_slice(&(-0.5f64).to_be_bytes());
        assert_eq!(decode_caf(&build(b"lpcm", 1, 1, 64, 8000.0, &q, 12)).unwrap().samples(), &[-0.5]);
        let u = decode_caf(&build(b"ulaw", 0, 1, 8, 8000.0, &[0xFF, 0x80], 6)).unwrap();
        assert_eq!(u.samples()[0], 0.0);
    }

    #[test]
    fn a_data_chunk_of_unknown_size_runs_to_the_end() {
        let b = decode_caf(&build(b"lpcm", 2, 2, 16, 8000.0, &[1, 0, 2, 0, 3, 0, 4, 0], -1)).unwrap();
        assert_eq!((b.channels(), b.frames()), (2, 2));
    }

    #[test]
    fn the_real_files_decode_to_exactly_the_pcm_the_wav_has() {
        let wav = super::super::wav::decode_wav(&fixture("tone_pcm16.wav")).unwrap();
        for name in ["tone.caf", "tone_caf_be16.caf"] {
            assert_eq!(decode_caf(&fixture(name)).unwrap().samples(), wav.samples(), "{name}");
        }
        let w24 = super::super::wav::decode_wav(&fixture("tone_pcm24.wav")).unwrap();
        assert_eq!(decode_caf(&fixture("tone_caf_24.caf")).unwrap().samples(), w24.samples());
        let wf = super::super::wav::decode_wav(&fixture("tone_f32.wav")).unwrap();
        assert_eq!(decode_caf(&fixture("tone_caf_f32.caf")).unwrap().samples(), wf.samples());
        let wu = super::super::wav::decode_wav(&fixture("tone_mulaw.wav")).unwrap();
        assert_eq!(decode_caf(&fixture("tone_caf_ulaw.caf")).unwrap().samples(), wu.samples());
    }

    #[test]
    fn unsupported_and_broken_files_are_clear_errors() {
        assert!(decode_caf(b"nope").is_err());
        assert!(decode_caf(&build(b"aac ", 0, 1, 0, 8000.0, &[0; 4], 8)).unwrap_err().message.contains("aac"));
        assert!(decode_caf(&build(b"lpcm", 2, 0, 16, 8000.0, &[0; 4], 8)).is_err(), "no channels");
        assert!(decode_caf(&build(b"lpcm", 2, 1, 40, 8000.0, &[0; 8], 12)).is_err(), "too many bits");
        assert!(decode_caf(&build(b"lpcm", 2, 1, 16, f64::NAN, &[0; 4], 8)).is_err(), "no sample rate");
        assert!(decode_caf(b"caff\0\x01\0\0").unwrap_err().message.contains("no description"));
    }

    #[test]
    fn damage_never_panics() {
        let good = fixture("tone.caf");
        for i in 0..good.len().min(120) {
            for v in [0u8, 1, 0x7F, 0x80, 0xFF] {
                let mut d = good.clone();
                d[i] = v;
                let _ = decode_caf(&d);
            }
        }
        for n in 0..good.len().min(200) {
            let _ = decode_caf(&good[..n]);
        }
    }
}
