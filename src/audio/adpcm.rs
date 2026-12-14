//! The two ADPCM kinds that live in WAV files: IMA ADPCM (format 0x0011) and Microsoft ADPCM (format 0x0002). Both
//! store each sample as a 4-bit step from a prediction, in blocks that start with the information needed to begin
//! decoding, so they are about a quarter the size of 16-bit PCM.
//!
//! The arithmetic matches ffmpeg's decoders, which is what most files in the wild are made and tested with.

const IMA_STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107,
    118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963,
    1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894,
    6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];
const IMA_INDEX: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

const MS_ADAPT: [i32; 16] = [230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230];
/// The seven coefficient pairs every MS ADPCM file starts from (a file may carry its own in its format chunk).
pub const MS_STANDARD_COEFFICIENTS: [(i32, i32); 7] =
    [(256, 0), (512, -256), (0, 0), (192, 64), (240, 0), (460, -208), (392, -232)];

struct ImaChannel {
    predictor: i32,
    index: i32,
}

impl ImaChannel {
    fn step(&mut self, nibble: u8) -> i16 {
        let step = IMA_STEPS[self.index as usize];
        let delta = (nibble & 7) as i32;
        let diff = ((2 * delta + 1) * step) >> 3;
        self.predictor =
            if nibble & 8 != 0 { self.predictor - diff } else { self.predictor + diff }.clamp(-32768, 32767);
        self.index = (self.index + IMA_INDEX[delta as usize]).clamp(0, 88);
        self.predictor as i16
    }
}

/// Decode IMA ADPCM: `data` is the sound data, in blocks of `block_align` bytes. Returns interleaved 16-bit samples
/// (whole blocks; the last block may run past the real end of the sound).
pub fn decode_ima(data: &[u8], channels: usize, block_align: usize) -> Result<Vec<i16>, super::AudioError> {
    decode_ima_text(data, channels, block_align).map_err(super::AudioError::decode)
}

pub(crate) fn decode_ima_text(data: &[u8], channels: usize, block_align: usize) -> Result<Vec<i16>, String> {
    if channels == 0 || block_align < 4 * channels + 4 * channels || (block_align - 4 * channels) % (4 * channels) != 0
    {
        return Err(format!("unsupported IMA ADPCM block size ({block_align} bytes for {channels} channels)"));
    }
    let groups = (block_align - 4 * channels) / (4 * channels);
    let mut out = Vec::with_capacity(data.len() * 2);
    for block in data.chunks(block_align) {
        super::cancel::check()?;
        if block.len() < 4 * channels {
            break;
        }
        let mut state: Vec<ImaChannel> = Vec::with_capacity(channels);
        for c in 0..channels {
            let h = &block[c * 4..c * 4 + 4];
            let index = h[2] as i32;
            if index > 88 {
                return Err("an IMA ADPCM block has a corrupt step index".to_string());
            }
            state.push(ImaChannel { predictor: i16::from_le_bytes([h[0], h[1]]) as i32, index });
        }
        let frames = 1 + groups * 8;
        let base = out.len();
        out.resize(base + frames * channels, 0);
        for c in 0..channels {
            out[base + c] = state[c].predictor as i16;
        }
        for g in 0..groups {
            for c in 0..channels {
                let at = channels * 4 + (g * channels + c) * 4;
                for k in 0..4 {
                    let byte = block.get(at + k).copied().unwrap_or(0);
                    for (half, nibble) in [byte & 15, byte >> 4].into_iter().enumerate() {
                        let frame = 1 + g * 8 + k * 2 + half;
                        out[base + frame * channels + c] = state[c].step(nibble);
                    }
                }
            }
        }
        // a block cut short by the end of the file: only the samples that were really there
        if block.len() < block_align {
            let have = (block.len() - 4 * channels) / (4 * channels) * 8 + 1;
            out.truncate(base + have.min(frames) * channels);
        }
    }
    Ok(out)
}

/// The largest step size allowed. Real files stay far below it (their steps are about the size of the change between
/// two 16-bit samples); the cap keeps the arithmetic from running away on a damaged file.
const MS_MAX_DELTA: i64 = 1 << 20;

struct MsChannel {
    coefficient: usize,
    delta: i64,
    sample1: i64,
    sample2: i64,
}

/// Decode Microsoft ADPCM. `coefficients` are the file's predictor pairs.
pub fn decode_ms(
    data: &[u8],
    channels: usize,
    block_align: usize,
    coefficients: &[(i32, i32)],
) -> Result<Vec<i16>, super::AudioError> {
    decode_ms_text(data, channels, block_align, coefficients).map_err(super::AudioError::decode)
}

pub(crate) fn decode_ms_text(
    data: &[u8],
    channels: usize,
    block_align: usize,
    coefficients: &[(i32, i32)],
) -> Result<Vec<i16>, String> {
    let header = 7 * channels;
    if channels == 0 || channels > 2 || block_align < header || coefficients.is_empty() {
        return Err(format!("unsupported Microsoft ADPCM block size ({block_align} bytes for {channels} channels)"));
    }
    let mut out = Vec::with_capacity(data.len() * 4);
    for block in data.chunks(block_align) {
        super::cancel::check()?;
        if block.len() < header {
            break;
        }
        let mut state = Vec::with_capacity(channels);
        for c in 0..channels {
            let coefficient = block[c] as usize;
            if coefficient >= coefficients.len() {
                return Err("a Microsoft ADPCM block names a predictor that does not exist".to_string());
            }
            let i16at = |at: usize| i16::from_le_bytes([block[at], block[at + 1]]) as i64;
            state.push(MsChannel {
                coefficient,
                delta: i16at(channels + c * 2),
                sample1: i16at(3 * channels + c * 2),
                sample2: i16at(5 * channels + c * 2),
            });
        }
        for s in &state {
            out.push(s.sample2 as i16); // the two samples in the header come out oldest first
        }
        for s in &state {
            out.push(s.sample1 as i16);
        }
        let mut channel = 0;
        for &byte in &block[header..] {
            for nibble in [byte >> 4, byte & 15] {
                let s = &mut state[channel];
                let (c1, c2) = coefficients[s.coefficient];
                let predicted = (s.sample1 * c1 as i64 + s.sample2 * c2 as i64) / 256;
                let signed = if nibble >= 8 { nibble as i64 - 16 } else { nibble as i64 };
                let sample = (predicted + signed * s.delta).clamp(-32768, 32767);
                s.sample2 = s.sample1;
                s.sample1 = sample;
                s.delta = ((MS_ADAPT[nibble as usize] as i64 * s.delta) >> 8).clamp(16, MS_MAX_DELTA);
                out.push(sample as i16);
                channel = (channel + 1) % channels;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::wav::decode_wav;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/").to_string() + name).unwrap()
    }

    #[test]
    fn ima_adpcm_follows_the_step_tables() {
        let mut c = ImaChannel { predictor: 0, index: 0 };
        assert_eq!(c.step(0b0111), 13, "the biggest positive step from the smallest step size: (2*7+1)*7 >> 3 = 13");
        assert_eq!(c.index, 8, "and the step size grows");
        assert_eq!(c.step(0b1000), 11, "a 'zero' step down from step size 16 moves by (2*0+1)*16 >> 3 = 2");
        let mut low = ImaChannel { predictor: -32760, index: 88 };
        assert_eq!(low.step(0b1111), -32768, "clamped, not wrapped");
        assert_eq!(low.index, 88);
        let mut zero = ImaChannel { predictor: 0, index: 0 };
        zero.step(0);
        assert_eq!(zero.index, 0, "the index cannot go below 0");
    }

    #[test]
    fn a_block_with_a_corrupt_step_index_is_an_error() {
        let mut block = vec![0u8; 36];
        block[2] = 200;
        assert!(decode_ima(&block, 1, 36).is_err());
        assert!(decode_ima(&[0; 36], 1, 10).is_err(), "a block size that does not fit");
        assert!(decode_ima(&[], 1, 36).unwrap().is_empty());
    }

    #[test]
    fn a_ms_step_size_never_drops_below_16() {
        // predictor 2 is (0, 0), so each sample is just the nibble times the step size; nibble 1 shrinks the step by
        // 230/256 each time, but it can never go below 16, so with a step of 16 the samples stay at exactly 16
        let mut block = vec![2u8]; // predictor index
        block.extend_from_slice(&16i16.to_le_bytes()); // the step size
        block.extend_from_slice(&0i16.to_le_bytes()); // sample 1
        block.extend_from_slice(&0i16.to_le_bytes()); // sample 2
        block.extend_from_slice(&[0x11; 10]); // twenty nibbles of 1
        let out = decode_ms(&block, 1, block.len(), &MS_STANDARD_COEFFICIENTS).unwrap();
        assert_eq!(&out[..2], &[0, 0], "the header's two samples come first");
        assert!(out[2..].iter().all(|&s| s == 16), "{:?}", &out[2..]);
        // and the same with a bigger step: it decays by the table's 230/256 until it reaches 16, then stays
        let mut big = vec![2u8];
        big.extend_from_slice(&100i16.to_le_bytes());
        big.extend_from_slice(&[0; 4]);
        big.extend_from_slice(&[0x11; 30]);
        let out = decode_ms(&big, 1, big.len(), &MS_STANDARD_COEFFICIENTS).unwrap();
        assert_eq!(out[2], 100);
        assert_eq!(out[3], (100 * 230) >> 8, "the next step is 230/256 of the last");
        assert!(out[2..].windows(2).all(|w| w[1] <= w[0]) && *out.last().unwrap() == 16);
    }

    #[test]
    fn a_ms_block_naming_a_missing_predictor_is_an_error() {
        let mut block = vec![0u8; 20];
        block[0] = 9;
        assert!(decode_ms(&block, 1, 20, &MS_STANDARD_COEFFICIENTS).is_err());
        assert!(decode_ms(&block, 3, 40, &MS_STANDARD_COEFFICIENTS).is_err(), "more than two channels");
    }

    fn matches_reference(file: &str, reference: &str) {
        let ours = decode_wav(&fixture(file)).unwrap();
        let theirs = decode_wav(&fixture(reference)).unwrap();
        assert_eq!((ours.sample_rate(), ours.channels()), (theirs.sample_rate(), theirs.channels()), "{file}");
        // the reference holds whole blocks; ours is cut to the length the file declares
        assert!(
            ours.frames() <= theirs.frames() && ours.frames() + 2000 > theirs.frames(),
            "{file}: {} against {} frames",
            ours.frames(),
            theirs.frames()
        );
        let n = ours.samples().len();
        let worst =
            ours.samples().iter().zip(&theirs.samples()[..n]).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert_eq!(worst, 0.0, "{file}: must match what ffmpeg decodes, sample for sample (differs by {worst})");
    }

    #[test]
    fn the_decoders_match_ffmpeg_sample_for_sample() {
        matches_reference("tone_ima_adpcm.wav", "reference_ima_adpcm.wav");
        matches_reference("tone_ms_adpcm.wav", "reference_ms_adpcm.wav");
        matches_reference("stereo_ima_adpcm.wav", "reference_stereo_ima_adpcm.wav");
        matches_reference("stereo_ms_adpcm.wav", "reference_stereo_ms_adpcm.wav");
    }

    #[test]
    fn the_length_is_the_one_the_file_declares() {
        assert_eq!(decode_wav(&fixture("tone_ima_adpcm.wav")).unwrap().frames(), 11025);
        assert_eq!(decode_wav(&fixture("tone_ms_adpcm.wav")).unwrap().frames(), 11025);
        assert_eq!(decode_wav(&fixture("stereo_ima_adpcm.wav")).unwrap().frames(), 22050);
        assert_eq!(decode_wav(&fixture("stereo_ms_adpcm.wav")).unwrap().frames(), 22050);
    }

    #[test]
    fn the_decoded_tone_is_the_tone_that_went_in() {
        for name in ["tone_ima_adpcm.wav", "tone_ms_adpcm.wav"] {
            let b = decode_wav(&fixture(name)).unwrap();
            let f = crate::audio::analysis::dominant_frequency(&b).unwrap();
            assert!((f - 440.0).abs() < 1.5 && (b.peak() - 0.5).abs() < 0.05, "{name}: {f} Hz, peak {}", b.peak());
        }
    }

    #[test]
    fn cut_short_and_damaged_files_never_panic() {
        for name in ["tone_ima_adpcm.wav", "tone_ms_adpcm.wav", "stereo_ima_adpcm.wav", "stereo_ms_adpcm.wav"] {
            let good = fixture(name);
            for n in (0..good.len()).step_by((good.len() / 50).max(1)) {
                let _ = decode_wav(&good[..n]);
            }
            for i in (0..good.len().min(300)).step_by(2) {
                for v in [0u8, 1, 0x7F, 0xFF] {
                    let mut d = good.clone();
                    d[i] = v;
                    let _ = decode_wav(&d);
                }
            }
        }
    }
}
