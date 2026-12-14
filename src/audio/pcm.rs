//! What the uncompressed containers (WAV, AIFF, CAF) have in common: where the sound is in the file, how its samples
//! are stored, and turning them into floats. The whole-file decoders and the streaming decoder both use this, so they
//! give the same samples.

use super::adpcm;
use super::source::{Source, Window};
use super::wav::{alaw_to_i16, mulaw_to_i16};

/// How one sample is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PcmKind {
    /// WAV's own integer and float formats.
    WavU8,
    WavS16,
    WavS24,
    WavS32,
    WavF32,
    WavF64,
    Alaw,
    Mulaw,
    /// A signed integer in this many bytes, left-aligned, either byte order (AIFF and CAF).
    IntBig(usize),
    IntLittle(usize),
    /// An IEEE float in 4 or 8 bytes, either byte order.
    FloatBig(usize),
    FloatLittle(usize),
}

impl PcmKind {
    pub fn bytes(self) -> usize {
        match self {
            PcmKind::WavU8 | PcmKind::Alaw | PcmKind::Mulaw => 1,
            PcmKind::WavS16 => 2,
            PcmKind::WavS24 => 3,
            PcmKind::WavS32 | PcmKind::WavF32 => 4,
            PcmKind::WavF64 => 8,
            PcmKind::IntBig(n) | PcmKind::IntLittle(n) | PcmKind::FloatBig(n) | PcmKind::FloatLittle(n) => n,
        }
    }
}

/// [`convert`] a megabyte at a time, checking the `_on` call's cancel flag between them (0.36; the same samples).
pub(crate) fn convert_checked(kind: PcmKind, b: &[u8], out: &mut Vec<f32>) -> Result<(), String> {
    let step = (1 << 20) / kind.bytes() * kind.bytes();
    for part in b.chunks(step) {
        super::cancel::check()?;
        convert(kind, part, out);
    }
    Ok(())
}

/// Converts whole samples (`b.len()` a multiple of the sample size), appending to `out`.
pub(crate) fn convert(kind: PcmKind, b: &[u8], out: &mut Vec<f32>) {
    match kind {
        PcmKind::WavU8 => out.extend(b.iter().map(|&v| (v as f32 - 128.0) / 128.0)),
        PcmKind::WavS16 => out.extend(b.chunks_exact(2).map(|v| i16::from_le_bytes([v[0], v[1]]) as f32 / 32768.0)),
        PcmKind::WavS24 => {
            out.extend(b.chunks_exact(3).map(|v| (i32::from_le_bytes([0, v[0], v[1], v[2]]) >> 8) as f32 / 8_388_608.0))
        }
        PcmKind::WavS32 => {
            out.extend(b.chunks_exact(4).map(|v| i32::from_le_bytes([v[0], v[1], v[2], v[3]]) as f32 / 2_147_483_648.0))
        }
        PcmKind::WavF32 => out.extend(b.chunks_exact(4).map(|v| f32::from_le_bytes([v[0], v[1], v[2], v[3]]))),
        PcmKind::WavF64 => out.extend(
            b.chunks_exact(8).map(|v| f64::from_le_bytes([v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]]) as f32),
        ),
        PcmKind::Alaw => out.extend(b.iter().map(|&v| alaw_to_i16(v) as f32 / 32768.0)),
        PcmKind::Mulaw => out.extend(b.iter().map(|&v| mulaw_to_i16(v) as f32 / 32768.0)),
        PcmKind::FloatBig(per) | PcmKind::FloatLittle(per) => {
            let little = matches!(kind, PcmKind::FloatLittle(_));
            out.extend(b.chunks_exact(per).map(|v| {
                let mut x = [0u8; 8];
                x[..per].copy_from_slice(v);
                if little {
                    if per == 4 {
                        f32::from_le_bytes([x[0], x[1], x[2], x[3]])
                    } else {
                        f64::from_le_bytes(x) as f32
                    }
                } else if per == 4 {
                    f32::from_be_bytes([x[0], x[1], x[2], x[3]])
                } else {
                    f64::from_be_bytes(x) as f32
                }
            }))
        }
        PcmKind::IntBig(per) | PcmKind::IntLittle(per) => {
            // an integer stored left-aligned in `per` bytes: the top bit of the top byte is the sign
            let little = matches!(kind, PcmKind::IntLittle(_));
            let scale = 1.0 / (1u64 << (8 * per - 1)) as f64;
            let sign_bit = 1i64 << (8 * per - 1);
            out.extend(b.chunks_exact(per).map(|v| {
                let mut x: i64 = 0;
                if little {
                    for &byte in v.iter().rev() {
                        x = (x << 8) | byte as i64;
                    }
                } else {
                    for &byte in v {
                        x = (x << 8) | byte as i64;
                    }
                }
                if x & sign_bit != 0 {
                    x -= sign_bit << 1;
                }
                (x as f64 * scale) as f32
            }))
        }
    }
}

/// How the sound in a container is coded.
#[derive(Clone, Debug)]
pub(crate) enum Codec {
    Pcm(PcmKind),
    /// IMA ADPCM in blocks of this many bytes.
    Ima(usize),
    /// Microsoft ADPCM in blocks of this many bytes, with these predictor pairs.
    Ms(usize, Vec<(i32, i32)>),
}

/// Where the sound is and how it is stored.
#[derive(Clone, Debug)]
pub(crate) struct Layout {
    pub sample_rate: u32,
    pub channels: usize,
    pub codec: Codec,
    /// The sound's bytes in the file.
    pub offset: u64,
    pub len: u64,
    /// At most this many frames (when the file says how many are real).
    pub frames: Option<u64>,
}

impl Layout {
    /// Bytes in one frame of PCM, or one ADPCM block.
    pub fn unit(&self) -> usize {
        match &self.codec {
            Codec::Pcm(k) => k.bytes() * self.channels,
            Codec::Ima(b) | Codec::Ms(b, _) => *b,
        }
    }

    /// Frames in one ADPCM block (1 for PCM).
    pub fn frames_per_unit(&self) -> usize {
        match &self.codec {
            Codec::Pcm(_) => 1,
            Codec::Ima(b) => 1 + (b - 4 * self.channels) / (4 * self.channels) * 8,
            Codec::Ms(b, _) => 2 + (b - 7 * self.channels) * 2 / self.channels,
        }
    }

    /// Decodes whole units (and a cut-short last block of ADPCM) into `out`.
    pub fn decode(&self, b: &[u8], out: &mut Vec<f32>) -> Result<(), String> {
        match &self.codec {
            Codec::Pcm(k) => {
                convert(*k, b, out);
                Ok(())
            }
            Codec::Ima(block) => {
                let s = adpcm::decode_ima_text(b, self.channels, *block)?;
                out.extend(s.iter().map(|&v| v as f32 / 32768.0));
                Ok(())
            }
            Codec::Ms(block, pairs) => {
                let s = adpcm::decode_ms_text(b, self.channels, *block, pairs)?;
                out.extend(s.iter().map(|&v| v as f32 / 32768.0));
                Ok(())
            }
        }
    }

    /// The frames of PCM in `len` bytes (whole frames only).
    pub fn pcm_frames(&self) -> Option<u64> {
        match self.codec {
            Codec::Pcm(_) => {
                let f = self.len / self.unit() as u64;
                Some(self.frames.map_or(f, |n| n.min(f)))
            }
            _ => None,
        }
    }
}

/// Reads a container's sound a piece at a time.
pub(crate) struct PcmStream<S: Source> {
    win: Window<S>,
    layout: Layout,
    /// The next unit (frame or block) to read, and the next frame to give.
    unit: u64,
    frame: u64,
}

/// Units read at a time: about 4096 frames of PCM, or 4 ADPCM blocks.
const PCM_FRAMES_AT_ONCE: u64 = 4096;

impl<S: Source> PcmStream<S> {
    pub fn new(win: Window<S>, layout: Layout) -> Self {
        PcmStream { win, layout, unit: 0, frame: 0 }
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The frames there are in all, when that is known before reading them all (always, for PCM).
    pub fn total(&self) -> Option<u64> {
        match self.layout.codec {
            Codec::Pcm(_) => self.layout.pcm_frames(),
            _ => {
                let unit = self.layout.unit() as u64;
                let whole = self.layout.len / unit;
                let rest = self.layout.len % unit;
                // a cut-short last block gives the whole groups of 8 it has
                let c = self.layout.channels as u64;
                let partial = match self.layout.codec {
                    Codec::Ima(_) if rest >= 4 * c => (rest - 4 * c) / (4 * c) * 8 + 1,
                    Codec::Ms(_, _) if rest >= 7 * c => 2 + (rest - 7 * c) * 2 / c,
                    _ => 0,
                };
                let all = whole * self.layout.frames_per_unit() as u64 + partial;
                Some(match self.layout.frames {
                    Some(n) if n > 0 && n < all => n,
                    _ => all,
                })
            }
        }
    }

    /// Appends the next frames to `out`. Ok(false) at the end.
    pub fn next(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        let total = self.total().unwrap_or(u64::MAX);
        if self.frame >= total {
            return Ok(false);
        }
        let unit = self.layout.unit() as u64;
        let per_unit = self.layout.frames_per_unit() as u64;
        let units = (PCM_FRAMES_AT_ONCE / per_unit).max(4);
        let at = self.unit * unit;
        if at >= self.layout.len {
            return Ok(false);
        }
        let n = (units * unit).min(self.layout.len - at) as usize;
        let n = if matches!(self.layout.codec, Codec::Pcm(_)) { n - n % unit as usize } else { n };
        if n == 0 {
            return Ok(false);
        }
        let bytes = self.win.get(self.layout.offset + at, n)?.to_vec();
        if bytes.len() < n {
            return Err("the file is shorter than it says".to_string());
        }
        let start = out.len();
        self.layout.decode(&bytes, out)?;
        let ch = self.layout.channels;
        let mut got = ((out.len() - start) / ch) as u64;
        out.truncate(start + got as usize * ch);
        if self.frame + got > total {
            got = total - self.frame;
            out.truncate(start + got as usize * ch);
        }
        self.unit += n as u64 / unit + if n as u64 % unit != 0 { 1 } else { 0 };
        self.frame += got;
        Ok(true)
    }

    /// Goes to the unit holding `frame`; returns the first frame of that unit (the caller skips the rest).
    pub fn seek(&mut self, frame: u64) -> u64 {
        let per_unit = self.layout.frames_per_unit() as u64;
        let total = self.total().unwrap_or(u64::MAX);
        let frame = frame.min(total);
        self.unit = frame / per_unit;
        self.frame = self.unit * per_unit;
        self.frame
    }
}
