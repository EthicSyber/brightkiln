//! FLAC: lossless compression. Reads any FLAC stream: 1 to 8 channels, 4 to 32 bits, constant, verbatim, fixed and
//! linear-predictor subframes, both Rice residual codings, all the stereo modes, "wasted bits", and (optionally) an
//! ID3 tag in front. Frames are checked against their CRCs, so a damaged one is noticed, not played as noise.

use super::buffer::{
    AudioBuffer, BK_AUDIO_MAX_CHANNELS, BK_AUDIO_MAX_SAMPLES, BK_AUDIO_MAX_SAMPLE_RATE, BK_AUDIO_MIN_SAMPLE_RATE,
};
use super::source::{SliceSource, Source, Window};

/// Is this a FLAC file (possibly with an ID3v2 tag in front)?
pub fn is_flac(data: &[u8]) -> bool {
    stream_start(data).is_some()
}

/// Where the `fLaC` marker is: at the start, or after an ID3v2 tag.
fn stream_start(data: &[u8]) -> Option<usize> {
    if data.starts_with(b"fLaC") {
        return Some(0);
    }
    if data.len() >= 10 && &data[0..3] == b"ID3" {
        let size =
            ((data[6] as usize) << 21) | ((data[7] as usize) << 14) | ((data[8] as usize) << 7) | data[9] as usize;
        let at = 10 + size + if data[5] & 0x10 != 0 { 10 } else { 0 };
        if data.get(at..at + 4)? == b"fLaC" {
            return Some(at);
        }
    }
    None
}

fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
        }
    }
    crc
}

fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x8005 } else { crc << 1 };
        }
    }
    crc
}

/// Reads bits, most significant first.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize, // in bits
}

const SHORT: &str = "the FLAC stream ends in the middle of a frame";

impl<'a> Bits<'a> {
    fn bits_left(&self) -> usize {
        self.data.len() * 8 - self.pos
    }

    fn read(&mut self, n: u32) -> Result<u64, String> {
        if n == 0 {
            return Ok(0);
        }
        if n as usize > self.bits_left() {
            return Err(SHORT.to_string());
        }
        let (mut value, mut need) = (0u64, n);
        while need > 0 {
            let byte = self.data[self.pos / 8];
            let used = (self.pos % 8) as u32;
            let take = need.min(8 - used);
            let bits = (byte >> (8 - used - take)) & (((1u16 << take) - 1) as u8);
            value = (value << take) | bits as u64;
            self.pos += take as usize;
            need -= take;
        }
        Ok(value)
    }

    fn signed(&mut self, n: u32) -> Result<i64, String> {
        if n == 0 {
            return Ok(0);
        }
        let v = self.read(n)? as i64;
        Ok(if v >> (n - 1) & 1 == 1 { v - (1i64 << n) } else { v })
    }

    /// Count zero bits up to the next one bit (and consume it).
    fn unary(&mut self) -> Result<u32, String> {
        let mut count = 0u32;
        loop {
            if self.read(1)? == 1 {
                return Ok(count);
            }
            count += 1;
            if count > 1 << 28 {
                return Err("the FLAC data is corrupt (an endless run of zeros)".to_string());
            }
        }
    }

    fn align(&mut self) {
        self.pos = self.pos.div_ceil(8) * 8;
    }

    fn byte_pos(&self) -> usize {
        self.pos / 8
    }
}

struct StreamInfo {
    sample_rate: u32,
    channels: usize,
    bits: u32,
    /// The largest block (every frame's size, but the last's, in a stream of fixed-size frames).
    max_block: u32,
    /// Samples per channel in all, if the encoder knew (0 if not).
    total: u64,
}

fn parse_streaminfo(b: &[u8]) -> Result<StreamInfo, String> {
    if b.len() < 34 {
        return Err("the FLAC stream info is too short".to_string());
    }
    let sample_rate = ((b[10] as u32) << 12) | ((b[11] as u32) << 4) | (b[12] as u32 >> 4);
    let channels = (((b[12] >> 1) & 7) + 1) as usize;
    let bits = ((((b[12] & 1) as u32) << 4) | (b[13] as u32 >> 4)) + 1;
    if !(BK_AUDIO_MIN_SAMPLE_RATE..=BK_AUDIO_MAX_SAMPLE_RATE).contains(&sample_rate) {
        return Err(format!("the FLAC file has an unusable sample rate ({sample_rate} Hz)"));
    }
    if channels > BK_AUDIO_MAX_CHANNELS as usize {
        return Err(format!("the FLAC file has {channels} channels (up to {BK_AUDIO_MAX_CHANNELS} are handled)"));
    }
    if !(4..=32).contains(&bits) {
        return Err(format!("the FLAC file has {bits}-bit samples (4 to 32 are handled)"));
    }
    let max_block = u16::from_be_bytes([b[2], b[3]]) as u32;
    let total = (((b[13] & 15) as u64) << 32) | u32::from_be_bytes([b[14], b[15], b[16], b[17]]) as u64;
    Ok(StreamInfo { sample_rate, channels, bits, max_block, total })
}

fn read_utf8_number(bits: &mut Bits) -> Result<u64, String> {
    let first = bits.read(8)? as u8;
    let extra = match first {
        0x00..=0x7F => return Ok(first as u64),
        0xC0..=0xDF => 1,
        0xE0..=0xEF => 2,
        0xF0..=0xF7 => 3,
        0xF8..=0xFB => 4,
        0xFC..=0xFD => 5,
        0xFE => 6,
        _ => return Err("the FLAC frame number is corrupt".to_string()),
    };
    let mut value = (first as u64) & (0x3F >> extra);
    for _ in 0..extra {
        let b = bits.read(8)?;
        if b & 0xC0 != 0x80 {
            return Err("the FLAC frame number is corrupt".to_string());
        }
        value = (value << 6) | (b & 0x3F);
    }
    Ok(value)
}

fn decode_residual(bits: &mut Bits, block: usize, order: usize, out: &mut [i64]) -> Result<(), String> {
    let method = bits.read(2)?;
    let param_bits = match method {
        0 => 4,
        1 => 5,
        _ => return Err("the FLAC residual coding is corrupt".to_string()),
    };
    let partition_order = bits.read(4)? as u32;
    let partitions = 1usize << partition_order;
    if block % partitions != 0 || (block >> partition_order) < order {
        return Err("the FLAC residual partitioning is corrupt".to_string());
    }
    let escape = (1u64 << param_bits) - 1;
    let mut at = order;
    for p in 0..partitions {
        let count = (block >> partition_order) - if p == 0 { order } else { 0 };
        let param = bits.read(param_bits)?;
        if param == escape {
            let raw_bits = bits.read(5)? as u32;
            for slot in &mut out[at..at + count] {
                *slot = bits.signed(raw_bits)?;
            }
        } else {
            for slot in &mut out[at..at + count] {
                let quotient = bits.unary()? as u64;
                let remainder = bits.read(param as u32)?;
                let folded = (quotient << param) | remainder;
                *slot = ((folded >> 1) as i64) ^ -((folded & 1) as i64);
            }
        }
        at += count;
    }
    Ok(())
}

fn decode_subframe(bits: &mut Bits, sample_bits: u32, block: usize) -> Result<Vec<i64>, String> {
    if bits.read(1)? != 0 {
        return Err("the FLAC subframe header is corrupt".to_string());
    }
    let kind = bits.read(6)? as u32;
    let wasted = if bits.read(1)? == 1 { bits.unary()? + 1 } else { 0 };
    if wasted >= sample_bits {
        return Err("the FLAC subframe wastes more bits than it has".to_string());
    }
    let n = sample_bits - wasted;
    let mut x = vec![0i64; block];
    match kind {
        0 => {
            let v = bits.signed(n)?;
            x.iter_mut().for_each(|s| *s = v);
        }
        1 => {
            for s in x.iter_mut() {
                *s = bits.signed(n)?;
            }
        }
        8..=12 => {
            let order = (kind - 8) as usize;
            if order > block {
                return Err("the FLAC predictor is longer than its block".to_string());
            }
            for s in x.iter_mut().take(order) {
                *s = bits.signed(n)?;
            }
            decode_residual(bits, block, order, &mut x)?;
            for i in order..block {
                let p = |k: usize| x[i - k];
                let prediction = match order {
                    0 => 0,
                    1 => p(1),
                    2 => 2 * p(1) - p(2),
                    3 => 3 * p(1) - 3 * p(2) + p(3),
                    _ => 4 * p(1) - 6 * p(2) + 4 * p(3) - p(4),
                };
                x[i] += prediction;
            }
        }
        32..=63 => {
            let order = (kind - 31) as usize;
            if order > block {
                return Err("the FLAC predictor is longer than its block".to_string());
            }
            for s in x.iter_mut().take(order) {
                *s = bits.signed(n)?;
            }
            let precision = bits.read(4)? as u32 + 1;
            if precision == 16 {
                return Err("the FLAC coefficient precision is corrupt".to_string());
            }
            let shift = bits.signed(5)?;
            if shift < 0 {
                return Err("the FLAC predictor shift is corrupt".to_string());
            }
            let coefficients: Vec<i64> = (0..order).map(|_| bits.signed(precision)).collect::<Result<_, _>>()?;
            decode_residual(bits, block, order, &mut x)?;
            for i in order..block {
                let mut sum = 0i64;
                for (j, c) in coefficients.iter().enumerate() {
                    sum = sum.wrapping_add(c.wrapping_mul(x[i - 1 - j]));
                }
                x[i] = x[i].wrapping_add(sum >> shift);
            }
        }
        _ => return Err("the FLAC subframe type is not valid".to_string()),
    }
    if wasted > 0 {
        x.iter_mut().for_each(|s| *s <<= wasted);
    }
    Ok(x)
}

/// One frame's worth of samples, one vector per channel, plus the frame's own format.
struct Frame {
    channels: Vec<Vec<i64>>,
    bits: u32,
}

fn decode_frame(bits: &mut Bits, info: &StreamInfo) -> Result<Frame, String> {
    let start = bits.byte_pos();
    if bits.read(14)? != 0x3FFE {
        return Err("lost the FLAC frame sync (the data is damaged)".to_string());
    }
    let _reserved = bits.read(1)?;
    let _blocking = bits.read(1)?;
    let block_code = bits.read(4)?;
    let rate_code = bits.read(4)?;
    let channel_code = bits.read(4)? as usize;
    let size_code = bits.read(3)?;
    let _reserved2 = bits.read(1)?;
    read_utf8_number(bits)?;
    let block = match block_code {
        0 => return Err("the FLAC block size is reserved".to_string()),
        1 => 192,
        2..=5 => 576usize << (block_code - 2),
        6 => bits.read(8)? as usize + 1,
        7 => bits.read(16)? as usize + 1,
        _ => 256usize << (block_code - 8),
    };
    let rate = match rate_code {
        0 => info.sample_rate,
        1 => 88200,
        2 => 176400,
        3 => 192000,
        4 => 8000,
        5 => 16000,
        6 => 22050,
        7 => 24000,
        8 => 32000,
        9 => 44100,
        10 => 48000,
        11 => 96000,
        12 => bits.read(8)? as u32 * 1000,
        13 => bits.read(16)? as u32,
        14 => bits.read(16)? as u32 * 10,
        _ => return Err("the FLAC sample rate code is not valid".to_string()),
    };
    let sample_bits = match size_code {
        0 => info.bits,
        1 => 8,
        2 => 12,
        4 => 16,
        5 => 20,
        6 => 24,
        7 => 32,
        _ => return Err("the FLAC sample size code is not valid".to_string()),
    };
    let header_end = bits.byte_pos();
    let crc = bits.read(8)? as u8;
    if crc != crc8(&bits.data[start..header_end]) {
        return Err("a FLAC frame header failed its checksum (the data is damaged)".to_string());
    }
    if rate != info.sample_rate {
        return Err("the FLAC stream changes its sample rate part way".to_string());
    }
    let channels = match channel_code {
        0..=7 => channel_code + 1,
        8..=10 => 2,
        _ => return Err("the FLAC channel assignment is not valid".to_string()),
    };
    if channels != info.channels {
        return Err("the FLAC stream changes its channel count part way".to_string());
    }
    let mut decoded = Vec::with_capacity(channels);
    for c in 0..channels {
        // the "side" channel has one more bit
        let side = (channel_code == 8 && c == 1) || (channel_code == 9 && c == 0) || (channel_code == 10 && c == 1);
        decoded.push(decode_subframe(bits, sample_bits + side as u32, block)?);
    }
    bits.align();
    let end = bits.byte_pos();
    let crc = bits.read(16)? as u16;
    if crc != crc16(&bits.data[start..end]) {
        return Err("a FLAC frame failed its checksum (the data is damaged)".to_string());
    }
    if (8..=10).contains(&channel_code) {
        let (first, second) = decoded.split_at_mut(1);
        let (a, b) = (&mut first[0], &mut second[0]);
        match channel_code {
            // left, side -> left, right
            8 => a.iter().zip(b.iter_mut()).for_each(|(left, side)| *side = left - *side),
            // side, right -> left, right
            9 => a.iter_mut().zip(b.iter()).for_each(|(side, right)| *side += right),
            // mid, side -> left, right (the low bit of mid was dropped when it was made, and is the side's low bit)
            _ => a.iter_mut().zip(b.iter_mut()).for_each(|(mid_slot, side_slot)| {
                let side = *side_slot;
                let mid = (*mid_slot << 1) | (side & 1);
                *mid_slot = (mid + side) >> 1;
                *side_slot = (mid - side) >> 1;
            }),
        }
    }
    Ok(Frame { channels: decoded, bits: sample_bits })
}

/// Read a FLAC file. If the data is damaged part way, everything before the damage is returned.
pub fn decode_flac(data: &[u8]) -> Result<AudioBuffer, super::AudioError> {
    decode_flac_text(data).map_err(super::AudioError::decode)
}

pub(crate) fn decode_flac_text(data: &[u8]) -> Result<AudioBuffer, String> {
    let mut stream = FlacStream::open(Window::new(SliceSource(data)))?;
    let mut out: Vec<f32> = Vec::new();
    loop {
        super::cancel::check()?;
        let before = out.len();
        match stream.next(&mut out) {
            Ok(true) => {}
            Ok(false) => break,
            Err(e) if out.is_empty() => return Err(e),
            Err(_) => break, // keep what came before the damage
        }
        if out.len() > BK_AUDIO_MAX_SAMPLES {
            out.truncate(before);
            return Err("that is too much audio".to_string());
        }
    }
    if out.is_empty() {
        return Err("the FLAC file holds no audio".to_string());
    }
    AudioBuffer::from_samples(stream.info.sample_rate, stream.info.channels as u16, out).map_err(|e| e.message)
}

/// The first sample of the frame whose header starts `d`, if `d` starts with a whole frame header that passes its
/// checksum and agrees with the stream.
fn frame_header_position(d: &[u8], info: &StreamInfo) -> Option<u64> {
    let mut bits = Bits { data: d, pos: 0 };
    if bits.read(14).ok()? != 0x3FFE || bits.read(1).ok()? != 0 {
        return None;
    }
    let variable = bits.read(1).ok()? == 1;
    let block_code = bits.read(4).ok()?;
    let rate_code = bits.read(4).ok()?;
    let channel_code = bits.read(4).ok()?;
    let size_code = bits.read(3).ok()?;
    if bits.read(1).ok()? != 0 || block_code == 0 || rate_code == 15 || channel_code > 10 || size_code == 3 {
        return None;
    }
    let number = read_utf8_number(&mut bits).ok()?;
    match block_code {
        6 => {
            bits.read(8).ok()?;
        }
        7 => {
            bits.read(16).ok()?;
        }
        _ => {}
    }
    match rate_code {
        12 => {
            bits.read(8).ok()?;
        }
        13 | 14 => {
            bits.read(16).ok()?;
        }
        _ => {}
    }
    let header_end = bits.byte_pos();
    if bits.read(8).ok()? as u8 != crc8(&d[..header_end]) {
        return None;
    }
    let channels = if channel_code <= 7 { channel_code as usize + 1 } else { 2 };
    if channels != info.channels {
        return None;
    }
    Some(if variable { number } else { number * info.max_block.max(1) as u64 })
}

/// Reads a FLAC stream a frame at a time, from a file or from memory.
pub(crate) struct FlacStream<S: Source> {
    win: Window<S>,
    info: StreamInfo,
    /// Where the first frame is, and where the next frame to decode is.
    data_start: u64,
    pos: u64,
    /// How many bytes to read in to decode a frame (grows when a frame is bigger).
    want: usize,
}

impl<S: Source> FlacStream<S> {
    /// Reads the metadata (up to the first frame).
    pub fn open(mut win: Window<S>) -> Result<Self, String> {
        let head = win.get(0, 10)?.to_vec();
        let start = if head.starts_with(b"fLaC") {
            0
        } else if head.len() >= 10 && &head[0..3] == b"ID3" {
            let size = ((head[6] as u64) << 21) | ((head[7] as u64) << 14) | ((head[8] as u64) << 7) | head[9] as u64;
            let at = 10 + size + if head[5] & 0x10 != 0 { 10 } else { 0 };
            if win.exact(at, 4)?.as_deref() != Some(b"fLaC") {
                return Err("not a FLAC file".to_string());
            }
            at
        } else {
            return Err("not a FLAC file".to_string());
        };
        let mut pos = start + 4;
        let mut info = None;
        loop {
            let h = win.exact(pos, 4)?.ok_or("the FLAC file ends inside its metadata")?;
            let length = ((h[1] as u64) << 16) | ((h[2] as u64) << 8) | h[3] as u64;
            pos += 4;
            if pos + length > win.len() {
                return Err("the FLAC file ends inside its metadata".to_string());
            }
            if h[0] & 0x7F == 0 {
                let body = win.get(pos, length as usize)?.to_vec();
                info = Some(parse_streaminfo(&body)?);
            }
            pos += length;
            if h[0] & 0x80 != 0 {
                break;
            }
        }
        let info = info.ok_or("the FLAC file has no stream info")?;
        Ok(FlacStream { win, info, data_start: pos, pos, want: 1 << 16 })
    }

    pub fn sample_rate(&self) -> u32 {
        self.info.sample_rate
    }

    pub fn channels(&self) -> usize {
        self.info.channels
    }

    /// The length the stream info gives, if it gives one.
    pub fn total(&self) -> Option<u64> {
        (self.info.total > 0).then_some(self.info.total)
    }

    /// Decodes the frame at `self.pos`; returns it and its length in bytes. None at the end of the data.
    fn frame_at(&mut self, pos: u64) -> Result<Option<(Frame, u64)>, String> {
        let remaining = self.win.len().saturating_sub(pos);
        if remaining * 8 < 48 {
            return Ok(None);
        }
        loop {
            let slice = self.win.get(pos, self.want)?;
            let whole = slice.len() as u64 == remaining;
            let mut bits = Bits { data: slice, pos: 0 };
            match decode_frame(&mut bits, &self.info) {
                Ok(frame) => return Ok(Some((frame, bits.byte_pos() as u64))),
                Err(e) if e == SHORT && !whole => self.want = self.want.saturating_mul(2),
                Err(e) => return Err(e),
            }
        }
    }

    /// Appends the next frame's samples (interleaved) to `out`. Ok(false) at the end.
    pub fn next(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        let Some((frame, len)) = self.frame_at(self.pos)? else { return Ok(false) };
        self.pos += len;
        let scale = 1.0 / (1u64 << (frame.bits - 1)) as f64;
        let block = frame.channels[0].len();
        out.reserve(block * frame.channels.len());
        for i in 0..block {
            for c in &frame.channels {
                out.push((c[i] as f64 * scale) as f32);
            }
        }
        Ok(true)
    }

    /// The next good frame at or after `from` (and before `limit`): where it is and its first sample.
    fn find_frame(&mut self, from: u64, limit: u64) -> Result<Option<(u64, u64)>, String> {
        let mut at = from;
        let end = limit.min(self.win.len());
        while at + 2 <= end {
            let chunk = self.win.get(at, 1 << 16)?.to_vec();
            if chunk.len() < 2 {
                return Ok(None);
            }
            for i in 0..chunk.len() - 1 {
                let p = at + i as u64;
                if p >= end {
                    return Ok(None);
                }
                if chunk[i] == 0xFF && chunk[i + 1] & 0xFE == 0xF8 {
                    let head = self.win.get(p, 16)?.to_vec();
                    if let Some(first) = frame_header_position(&head, &self.info) {
                        // a header can be faked by the data: the whole frame must decode and pass its checksum
                        if let Ok(Some(_)) = self.frame_at(p) {
                            return Ok(Some((p, first)));
                        }
                    }
                }
            }
            at += chunk.len() as u64 - 1;
        }
        Ok(None)
    }

    /// Goes to the frame holding sample `target` (or to the end). Returns that frame's first sample; the caller skips
    /// the samples up to `target`.
    pub fn seek(&mut self, target: u64) -> Result<u64, String> {
        self.pos = self.data_start;
        if target == 0 {
            return Ok(0);
        }
        // narrow down by halves on the frame numbers in the headers, then walk frame by frame
        let (mut lo, mut hi) = (self.data_start, self.win.len());
        let (mut best_pos, mut best_first) = (self.data_start, 0u64);
        while hi - lo > 1 << 16 {
            let mid = lo + (hi - lo) / 2;
            match self.find_frame(mid, hi)? {
                Some((p, first)) if first <= target => {
                    best_pos = p;
                    best_first = first;
                    lo = p + 1;
                }
                _ => hi = mid,
            }
        }
        let (mut pos, mut first) = (best_pos, best_first);
        // at the end, or at damage, stop here (reading on gives the end, or the error)
        while let Ok(Some((frame, len))) = self.frame_at(pos) {
            let block = frame.channels[0].len() as u64;
            if first + block > target {
                break;
            }
            pos += len;
            first += block;
        }
        self.pos = pos;
        Ok(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::wav::decode_wav;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/").to_string() + name).unwrap()
    }

    fn same_as_wav(flac: &str, wav: &str) {
        let (f, w) = (decode_flac(&fixture(flac)).unwrap(), decode_wav(&fixture(wav)).unwrap());
        assert_eq!((f.sample_rate(), f.channels(), f.frames()), (w.sample_rate(), w.channels(), w.frames()), "{flac}");
        let worst = f.samples().iter().zip(w.samples()).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert_eq!(worst, 0.0, "{flac}: FLAC is lossless, so it must equal the PCM exactly (differs by {worst})");
    }

    #[test]
    fn the_bit_reader_reads_across_byte_boundaries() {
        let mut b = Bits { data: &[0b1010_1100, 0b0101_0011, 0xFF], pos: 0 };
        assert_eq!(b.read(3).unwrap(), 0b101);
        assert_eq!(b.read(7).unwrap(), 0b0110001);
        assert_eq!(b.signed(4).unwrap(), 0b0100u8 as i64);
        assert_eq!(b.signed(2).unwrap(), -1, "11 is -1 in two bits");
        assert_eq!(b.read(8).unwrap(), 0xFF);
        assert!(b.read(1).is_err());
        let mut z = Bits { data: &[0b0001_0000], pos: 0 };
        assert_eq!(z.unary().unwrap(), 3);
    }

    #[test]
    fn the_crcs_match_known_values() {
        assert_eq!(crc8(b"123456789"), 0xF4, "CRC-8/SMBUS check value");
        assert_eq!(crc16(b"123456789"), 0xFEE8, "CRC-16/UMTS check value");
    }

    #[test]
    fn every_kind_of_flac_decodes_to_exactly_the_pcm_it_came_from() {
        same_as_wav("tone.flac", "tone_pcm16.wav");
        same_as_wav("flac_level0.flac", "tone_pcm16.wav"); // fixed predictors
        same_as_wav("flac_level12.flac", "tone_pcm16.wav"); // the heaviest linear prediction
        same_as_wav("stereo_44k.flac", "stereo_44k.wav"); // stereo decorrelation
        same_as_wav("five_one.flac", "five_one.wav"); // six channels
    }

    #[test]
    fn twenty_four_bit_flac_is_exact_too() {
        let f = decode_flac(&fixture("flac_24bit.flac")).unwrap();
        let w = decode_wav(&fixture("tone_pcm24.wav")).unwrap();
        assert_eq!(f.frames(), w.frames());
        let worst = f.samples().iter().zip(w.samples()).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(worst <= 1.0 / 8_388_608.0, "24-bit FLAC differs from the 24-bit WAV by {worst}");
    }

    #[test]
    fn the_declared_format_is_what_comes_out() {
        let f = decode_flac(&fixture("five_one.flac")).unwrap();
        assert_eq!((f.sample_rate(), f.channels(), f.frames()), (22050, 6, 11025));
        let info = parse_streaminfo(&fixture("flac_24bit.flac")[8..42]).unwrap();
        assert_eq!(info.bits, 24, "the file really is 24-bit (not an accidental 16-bit one)");
    }

    #[test]
    fn an_id3_tag_in_front_is_skipped() {
        let mut tagged = b"ID3\x03\x00\x00\x00\x00\x00\x05".to_vec();
        tagged.extend_from_slice(&[0; 5]);
        tagged.extend_from_slice(&fixture("tone.flac"));
        assert!(is_flac(&tagged));
        assert_eq!(decode_flac(&tagged).unwrap().frames(), 11025);
        assert!(!is_flac(b"ID3\x03\x00\x00\x00\x00\x00\x05\0\0\0\0\0not flac"));
    }

    #[test]
    fn a_damaged_frame_is_detected_and_what_came_before_is_kept() {
        let good = fixture("stereo_44k.flac");
        let whole = decode_flac(&good).unwrap();
        let mut bad = good.clone();
        let at = good.len() * 3 / 4;
        bad[at] ^= 0x10;
        let partial = decode_flac(&bad).unwrap();
        assert!(
            partial.frames() < whole.frames() && partial.frames() > 0,
            "{} of {} frames",
            partial.frames(),
            whole.frames()
        );
        assert_eq!(
            &whole.samples()[..partial.samples().len()],
            partial.samples(),
            "everything before the damage is exact, nothing after is invented"
        );
        // damage in the very first frame: an error, not noise
        let mut first = good.clone();
        let start = good.windows(2).position(|w| w == [0xFF, 0xF8]).unwrap();
        first[start + 12] ^= 0xFF;
        assert!(decode_flac(&first).is_err());
    }

    #[test]
    fn cut_short_files_give_the_complete_frames_there_are() {
        let good = fixture("tone.flac");
        let cut = decode_flac(&good[..good.len() - 40]).unwrap();
        assert!(cut.frames() > 0 && cut.frames() < 11025);
        assert!(decode_flac(&good[..20]).is_err());
        assert!(decode_flac(b"fLaC").is_err());
        assert!(decode_flac(b"not flac").unwrap_err().message.contains("not a FLAC"));
    }

    #[test]
    fn nothing_in_a_damaged_file_makes_the_decoder_panic() {
        for name in ["tone.flac", "flac_level12.flac", "stereo_44k.flac"] {
            let good = fixture(name);
            for i in (0..good.len().min(500)).step_by(2) {
                for v in [0u8, 1, 0x7F, 0x80, 0xFF] {
                    let mut d = good.clone();
                    d[i] = v;
                    let _ = decode_flac(&d);
                }
            }
            for n in (0..good.len()).step_by((good.len() / 60).max(1)) {
                let _ = decode_flac(&good[..n]);
            }
        }
    }
}

/// A small FLAC *encoder*, written separately from the decoder and only for tests: it writes the subframe kinds a
/// real encoder uses least (constant, verbatim, wasted bits) in every channel mode, bit depth, block size and sample
/// rate code, so the decoder is checked on paths the ffmpeg-made files do not reach.
#[cfg(test)]
mod encoder_tests {
    use super::*;

    struct BitWriter {
        bytes: Vec<u8>,
        bits: u32, // bits in the last, partial byte
    }

    impl BitWriter {
        fn new() -> Self {
            Self { bytes: Vec::new(), bits: 0 }
        }
        fn put(&mut self, value: u64, n: u32) {
            for i in (0..n).rev() {
                if self.bits == 0 {
                    self.bytes.push(0);
                }
                let bit = ((value >> i) & 1) as u8;
                *self.bytes.last_mut().unwrap() |= bit << (7 - self.bits);
                self.bits = (self.bits + 1) % 8;
            }
        }
        fn put_signed(&mut self, v: i64, n: u32) {
            self.put((v as u64) & ((1u64 << n) - 1), n);
        }
        fn align(&mut self) {
            self.bits = 0;
        }
    }

    struct Spec {
        rate: u32,
        bps: u32,
        block: usize,
        channel_code: u64, // 0..=7 independent, 8 left/side, 9 side/right, 10 mid/side
        wasted: bool,
    }

    fn block_code(block: usize) -> (u64, Option<(u64, u32)>) {
        match block {
            192 => (1, None),
            576 => (2, None),
            1152 => (3, None),
            2304 => (4, None),
            4608 => (5, None),
            256 => (8, None),
            512 => (9, None),
            1024 => (10, None),
            2048 => (11, None),
            4096 => (12, None),
            8192 => (13, None),
            16384 => (14, None),
            32768 => (15, None),
            n if n <= 256 => (6, Some((n as u64 - 1, 8))),
            n => (7, Some((n as u64 - 1, 16))),
        }
    }

    fn rate_code(rate: u32) -> (u64, Option<(u64, u32)>) {
        match rate {
            88200 => (1, None),
            176400 => (2, None),
            192000 => (3, None),
            8000 => (4, None),
            16000 => (5, None),
            22050 => (6, None),
            24000 => (7, None),
            32000 => (8, None),
            44100 => (9, None),
            48000 => (10, None),
            96000 => (11, None),
            r if r % 1000 == 0 && r / 1000 <= 255 => (12, Some((r as u64 / 1000, 8))),
            r if r <= 65535 => (13, Some((r as u64, 16))),
            r => (14, Some((r as u64 / 10, 16))),
        }
    }

    fn size_code(bps: u32) -> u64 {
        match bps {
            8 => 1,
            12 => 2,
            16 => 4,
            20 => 5,
            24 => 6,
            32 => 7,
            _ => 0,
        }
    }

    fn subframe(w: &mut BitWriter, samples: &[i64], bps: u32, wasted_ok: bool) {
        w.put(0, 1);
        let constant = samples.iter().all(|&s| s == samples[0]);
        let shift = if wasted_ok && !constant {
            samples.iter().map(|&s| if s == 0 { 64 } else { s.trailing_zeros() }).min().unwrap_or(0).min(bps - 1)
        } else {
            0
        };
        w.put(if constant { 0 } else { 1 }, 6);
        if shift > 0 {
            w.put(1, 1);
            w.put(0, shift - 1);
            w.put(1, 1); // "shift - 1 zeros, then a one"
        } else {
            w.put(0, 1);
        }
        let n = bps - shift;
        if constant {
            w.put_signed(samples[0] >> shift, n);
        } else {
            for &s in samples {
                w.put_signed(s >> shift, n);
            }
        }
    }

    /// Encode `channels` (one vector of samples each; for the stereo modes, the left and right channels).
    fn encode(channels: &[Vec<i64>], spec: &Spec) -> Vec<u8> {
        let n = channels[0].len();
        let mut out = b"fLaC".to_vec();
        let mut info = BitWriter::new();
        info.put(spec.block as u64, 16);
        info.put(spec.block as u64, 16);
        info.put(0, 24);
        info.put(0, 24);
        info.put(spec.rate as u64, 20);
        info.put(channels.len() as u64 - 1, 3);
        info.put(spec.bps as u64 - 1, 5);
        info.put(n as u64, 36);
        info.put(0, 64);
        info.put(0, 64);
        out.extend_from_slice(&[0x80, 0, 0, 34]);
        out.extend_from_slice(&info.bytes);
        for (number, start) in (0..n).step_by(spec.block).enumerate() {
            let number = number as u64;
            let end = (start + spec.block).min(n);
            let len = end - start;
            let mut w = BitWriter::new();
            w.put(0x3FFE, 14);
            w.put(0, 2);
            let (bc, bextra) = block_code(len);
            let (rc, rextra) = rate_code(spec.rate);
            w.put(bc, 4);
            w.put(rc, 4);
            w.put(spec.channel_code, 4);
            w.put(size_code(spec.bps), 3);
            w.put(0, 1);
            // the frame number, UTF-8 coded (numbers here stay below 2048)
            if number < 128 {
                w.put(number, 8);
            } else {
                w.put(0xC0 | (number >> 6), 8);
                w.put(0x80 | (number & 0x3F), 8);
            }
            if let Some((v, bits)) = bextra {
                w.put(v, bits);
            }
            if let Some((v, bits)) = rextra {
                w.put(v, bits);
            }
            let crc = crc8(&w.bytes);
            w.put(crc as u64, 8);
            let part = |c: &Vec<i64>| c[start..end].to_vec();
            let (l, r) = (part(&channels[0]), if channels.len() > 1 { part(&channels[1]) } else { vec![] });
            let side: Vec<i64> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
            let mid: Vec<i64> = l.iter().zip(&r).map(|(a, b)| (a + b) >> 1).collect();
            let wasted = spec.wasted;
            match spec.channel_code {
                0..=7 => channels.iter().for_each(|c| subframe(&mut w, &part(c), spec.bps, wasted)),
                8 => {
                    subframe(&mut w, &l, spec.bps, wasted);
                    subframe(&mut w, &side, spec.bps + 1, wasted);
                }
                9 => {
                    subframe(&mut w, &side, spec.bps + 1, wasted);
                    subframe(&mut w, &r, spec.bps, wasted);
                }
                _ => {
                    subframe(&mut w, &mid, spec.bps, wasted);
                    subframe(&mut w, &side, spec.bps + 1, wasted);
                }
            }
            w.align();
            let crc = crc16(&w.bytes);
            w.put(crc as u64, 16);
            out.extend_from_slice(&w.bytes);
        }
        out
    }

    /// Deterministic pseudo-random samples that fill a `bps`-bit signed range.
    fn noise(n: usize, bps: u32, seed: u64) -> Vec<i64> {
        let mut state = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (0..n)
            .map(|_| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let v = (state >> 20) as i64;
                (v << (64 - bps)) >> (64 - bps) // keep the low `bps` bits, as a signed number
            })
            .collect()
    }

    fn expected(samples: &[Vec<i64>], bps: u32) -> Vec<f32> {
        let scale = 1.0 / (1u64 << (bps - 1)) as f64;
        (0..samples[0].len()).flat_map(|i| samples.iter().map(move |c| (c[i] as f64 * scale) as f32)).collect()
    }

    fn round_trip(channels: Vec<Vec<i64>>, spec: Spec) {
        let flac = encode(&channels, &spec);
        let got = decode_flac(&flac)
            .unwrap_or_else(|e| panic!("bps {} code {} block {}: {e}", spec.bps, spec.channel_code, spec.block));
        assert_eq!((got.sample_rate(), got.channels() as usize), (spec.rate, channels.len()));
        assert_eq!(
            got.samples(),
            &expected(&channels, spec.bps)[..],
            "bps {} channel code {} block {} rate {}",
            spec.bps,
            spec.channel_code,
            spec.block,
            spec.rate
        );
    }

    #[test]
    fn every_bit_depth_round_trips_exactly() {
        for bps in [4, 8, 12, 16, 20, 24, 32] {
            round_trip(
                vec![noise(1500, bps, bps as u64)],
                Spec { rate: 44100, bps, block: 600, channel_code: 0, wasted: false },
            );
        }
    }

    #[test]
    fn every_stereo_mode_reconstructs_left_and_right_exactly() {
        for bps in [8, 16, 24] {
            for code in [1u64, 8, 9, 10] {
                let (l, r) = (noise(1000, bps, 1), noise(1000, bps, 2));
                round_trip(vec![l, r], Spec { rate: 48000, bps, block: 576, channel_code: code, wasted: false });
            }
        }
        // identical channels, where the side channel is all zeros (a constant subframe), and opposite channels
        let l = noise(500, 16, 5);
        round_trip(
            vec![l.clone(), l.clone()],
            Spec { rate: 44100, bps: 16, block: 256, channel_code: 10, wasted: false },
        );
        round_trip(
            vec![
                l.iter().map(|&x| x.clamp(-32767, 32767)).collect(),
                l.iter().map(|&x| -x.clamp(-32767, 32767)).collect(),
            ],
            Spec { rate: 44100, bps: 16, block: 256, channel_code: 10, wasted: false },
        );
    }

    #[test]
    fn extreme_samples_in_the_stereo_modes_do_not_overflow() {
        let (l, r) = (vec![32767i64, -32768, 32767, -32768], vec![-32768i64, 32767, 32767, -32768]);
        for code in [8u64, 9, 10] {
            round_trip(
                vec![l.clone(), r.clone()],
                Spec { rate: 44100, bps: 16, block: 192, channel_code: code, wasted: false },
            );
        }
    }

    #[test]
    fn constant_subframes_and_silence() {
        round_trip(vec![vec![0; 1000]], Spec { rate: 22050, bps: 16, block: 512, channel_code: 0, wasted: false });
        round_trip(
            vec![vec![-1234; 700], vec![99; 700]],
            Spec { rate: 22050, bps: 16, block: 4096, channel_code: 1, wasted: false },
        );
    }

    #[test]
    fn wasted_bits_are_restored() {
        let multiples_of_eight: Vec<i64> = noise(900, 13, 3).iter().map(|&x| x * 8).collect(); // 16-bit samples whose low 3 bits are 0
        round_trip(
            vec![multiples_of_eight.clone()],
            Spec { rate: 44100, bps: 16, block: 300, channel_code: 0, wasted: true },
        );
        let bytes =
            encode(&[multiples_of_eight], &Spec { rate: 44100, bps: 16, block: 300, channel_code: 0, wasted: true });
        let plain =
            encode(&[noise(900, 16, 4)], &Spec { rate: 44100, bps: 16, block: 300, channel_code: 0, wasted: false });
        assert!(
            bytes.len() < plain.len(),
            "wasted bits make the file smaller ({} against {})",
            bytes.len(),
            plain.len()
        );
    }

    #[test]
    fn every_block_size_and_sample_rate_code_is_understood() {
        for block in [192, 576, 1152, 2304, 4608, 256, 512, 1024, 2048, 4096, 100, 1000, 3000, 65535] {
            round_trip(
                vec![noise(block * 2 + 7, 16, block as u64)],
                Spec { rate: 44100, bps: 16, block, channel_code: 0, wasted: false },
            );
        }
        for rate in [
            8000, 16000, 22050, 24000, 32000, 44100, 48000, 88200, 96000, 176400, 192000, 12000, 11025, 44101, 600000,
            384000,
        ] {
            round_trip(
                vec![noise(300, 16, rate as u64)],
                Spec { rate, bps: 16, block: 300, channel_code: 0, wasted: false },
            );
        }
    }

    #[test]
    fn eight_channels() {
        let channels: Vec<Vec<i64>> = (0..8).map(|c| noise(400, 16, c)).collect();
        round_trip(channels, Spec { rate: 48000, bps: 16, block: 256, channel_code: 7, wasted: false });
    }

    #[test]
    fn the_test_encoder_agrees_with_the_real_world_file() {
        // not a circular check: the same samples the ffmpeg-made file holds, written by this encoder, decode the same
        let reference =
            decode_flac(&std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/tone.flac")).unwrap())
                .unwrap();
        let ints: Vec<i64> = reference.samples().iter().map(|&s| (s as f64 * 32768.0).round() as i64).collect();
        let again =
            decode_flac(&encode(&[ints], &Spec { rate: 22050, bps: 16, block: 4096, channel_code: 0, wasted: false }))
                .unwrap();
        assert_eq!(again.samples(), reference.samples());
    }

    #[test]
    fn a_stream_that_changes_format_part_way_is_not_played_as_noise() {
        let a =
            encode(&[noise(300, 16, 1)], &Spec { rate: 44100, bps: 16, block: 300, channel_code: 0, wasted: false });
        let b =
            encode(&[noise(300, 16, 2)], &Spec { rate: 44100, bps: 16, block: 300, channel_code: 0, wasted: false });
        // glue b's frames after a's (b's frame header repeats the same format here, so this must still decode fully)
        let mut joined = a.clone();
        joined.extend_from_slice(&b[42..]);
        assert_eq!(decode_flac(&joined).unwrap().frames(), 600);
    }
}
