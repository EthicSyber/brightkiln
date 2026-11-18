//! The LZW core shared by TIFF (and later GIF): one string table set by a [`Variant`], with the bit reader passed
//! in, so each format brings its own bit order and framing.
//!
//! Every table entry is a string that was written to the output before, so an entry is kept as where it starts in
//! the output and how long it is: writing a code is a copy from earlier output (overlapping forward for the
//! `KwKwK` case, like an LZ77 match). The output is one slice that only grows, so those places stay valid.

/// Which flavour of LZW a stream uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Variant {
    /// GIF: codes least significant bit first, a clear code of `1 << min_code_size`, no early change.
    Gif {
        /// The number of bits of the root codes (2 to 8; 1 is read as 2, as the format asks).
        min_code_size: u8,
    },
    /// TIFF (compression 5): codes most significant bit first, 8-bit roots, the code width growing one code early.
    Tiff,
    /// The old-style TIFF LZW some early writers made: codes least significant bit first, no early change.
    TiffOld,
}

/// A source of codes: `bits(n)` reads the next `n` bits (1 to 12) in the stream's bit order.
pub(crate) trait BitRead {
    /// The next `n` bits, or `None` at the end of the data.
    fn bits(&mut self, n: u32) -> Option<u32>;
    /// The byte the next code starts in (for error offsets).
    fn byte_pos(&self) -> usize;
}

/// Bits read most significant first (TIFF).
pub(crate) struct MsbBits<'a> {
    d: &'a [u8],
    i: usize,
    acc: u64,
    n: u32,
}

impl<'a> MsbBits<'a> {
    pub(crate) fn new(d: &'a [u8]) -> Self {
        MsbBits { d, i: 0, acc: 0, n: 0 }
    }
}

impl BitRead for MsbBits<'_> {
    #[inline]
    fn bits(&mut self, k: u32) -> Option<u32> {
        if self.n < k {
            // fill up to 56 bits at once when there is room
            if self.i + 8 <= self.d.len() {
                let take = (63 - self.n) / 8;
                for _ in 0..take {
                    self.acc = (self.acc << 8) | self.d[self.i] as u64;
                    self.i += 1;
                }
                self.n += take * 8;
            } else {
                while self.n < k {
                    if self.i >= self.d.len() {
                        return None;
                    }
                    self.acc = (self.acc << 8) | self.d[self.i] as u64;
                    self.i += 1;
                    self.n += 8;
                }
            }
        }
        self.n -= k;
        Some(((self.acc >> self.n) & ((1u64 << k) - 1)) as u32)
    }

    fn byte_pos(&self) -> usize {
        (self.i * 8 - self.n as usize) / 8
    }
}

/// Bits read least significant first (GIF, old-style TIFF LZW).
pub(crate) struct LsbBits<'a> {
    d: &'a [u8],
    i: usize,
    acc: u64,
    n: u32,
}

impl<'a> LsbBits<'a> {
    pub(crate) fn new(d: &'a [u8]) -> Self {
        LsbBits { d, i: 0, acc: 0, n: 0 }
    }
}

impl BitRead for LsbBits<'_> {
    #[inline]
    fn bits(&mut self, k: u32) -> Option<u32> {
        while self.n < k {
            if self.i >= self.d.len() {
                return None;
            }
            self.acc |= (self.d[self.i] as u64) << self.n;
            self.i += 1;
            self.n += 8;
        }
        let v = (self.acc & ((1u64 << k) - 1)) as u32;
        self.acc >>= k;
        self.n -= k;
        Some(v)
    }

    fn byte_pos(&self) -> usize {
        (self.i * 8 - self.n as usize) / 8
    }
}

/// Why [`Decoder::decode`] stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    /// The end-of-information code was read.
    End,
    /// The output is full.
    Full,
    /// The data ran out before either.
    Eof,
}

/// A damaged stream: what went wrong and the byte of the stream where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LzwError {
    pub(crate) message: &'static str,
    pub(crate) offset: usize,
}

const MAX_CODES: usize = 4096;

/// An LZW decoder (one string table).
pub(crate) struct Decoder {
    clear: u16,
    root_bits: u32,
    early: u16,
    /// Where each entry's string starts in the output.
    start: Box<[u32; MAX_CODES]>,
    /// Each entry's length.
    len: Box<[u16; MAX_CODES]>,
    next: u16,
    width: u32,
    prev: Option<u16>,
    /// Where the previous code's string was just written.
    last: u32,
}

impl Decoder {
    pub(crate) fn new(v: Variant) -> Decoder {
        let (root_bits, early) = match v {
            Variant::Gif { min_code_size } => (min_code_size.clamp(2, 11) as u32, 0),
            Variant::Tiff => (8, 1),
            Variant::TiffOld => (8, 0),
        };
        let clear = 1u16 << root_bits;
        let mut d = Decoder {
            clear,
            root_bits,
            early,
            start: Box::new([0; MAX_CODES]),
            len: Box::new([1; MAX_CODES]),
            next: 0,
            width: 0,
            prev: None,
            last: 0,
        };
        d.reset();
        d
    }

    fn reset(&mut self) {
        self.next = self.clear + 2;
        self.width = self.root_bits + 1;
        self.prev = None;
    }

    /// Decodes codes from `r` into `out` from `*pos` on, moving `*pos` past what was written. Output past the end
    /// of `out` is cut off (and decoding stops with [`Status::Full`]).
    pub(crate) fn decode<R: BitRead>(
        &mut self,
        r: &mut R,
        out: &mut [u8],
        pos: &mut usize,
    ) -> Result<Status, LzwError> {
        let clear = self.clear;
        let eoi = clear + 1;
        let mut p = *pos;
        let status = loop {
            if p >= out.len() {
                break Status::Full;
            }
            let at = r.byte_pos();
            let Some(code) = r.bits(self.width) else { break Status::Eof };
            let code = code as u16;
            if code == clear {
                self.reset();
                continue;
            }
            if code == eoi {
                break Status::End;
            }
            let Some(prev) = self.prev else {
                if code >= clear {
                    *pos = p;
                    return Err(LzwError { message: "LZW data starts with a code that is not a byte", offset: at });
                }
                out[p] = code as u8;
                self.last = p as u32;
                p += 1;
                self.prev = Some(code);
                continue;
            };
            if code > self.next || (code == self.next && (self.next as usize) >= MAX_CODES) {
                *pos = p;
                return Err(LzwError { message: "LZW code is not in the table yet", offset: at });
            }
            // the new entry: the previous string plus the first byte of this one, which is where the previous
            // string was last written, one byte longer
            if (self.next as usize) < MAX_CODES {
                let n = self.next as usize;
                self.start[n] = self.last;
                self.len[n] = self.len_of(prev) + 1;
                self.next += 1;
                if self.next + self.early >= (1 << self.width) && self.width < 12 {
                    self.width += 1;
                }
            }
            let start_out = p;
            if code < clear {
                out[p] = code as u8;
                p += 1;
            } else {
                let (s, l) = (self.start[code as usize] as usize, self.len[code as usize] as usize);
                let n = l.min(out.len() - p);
                if s + n <= p {
                    out.copy_within(s..s + n, p);
                } else {
                    // overlapping (the string being written is the entry just made)
                    for k in 0..n {
                        out[p + k] = out[s + k];
                    }
                }
                p += n;
            }
            self.last = start_out as u32;
            self.prev = Some(code);
        };
        *pos = p;
        Ok(status)
    }

    /// The length of `code`'s string.
    #[inline]
    fn len_of(&self, code: u16) -> u16 {
        if code < self.clear {
            1
        } else {
            self.len[code as usize]
        }
    }
}

/// Slots in the encoder's string table (a power of two, about twice the most entries it ever holds).
const HASH_SLOTS: usize = 1 << 13;

/// The LZW encoder. TIFF (compression 5): codes most significant bit first, 8-bit roots, the code width growing
/// one code early. GIF: codes least significant bit first, roots of the minimum code size, no early change. Both
/// write a clear code first and whenever the table fills, and the end code last.
pub(crate) struct Encoder {
    /// `(prefix << 8 | byte) + 1` per slot, 0 when empty.
    keys: Vec<u32>,
    codes: Vec<u16>,
    next: u32,
    width: u32,
    acc: u64,
    n: u32,
    /// Bits of the root codes.
    root: u32,
    /// 1 when the width grows one code early (TIFF), else 0.
    early: u32,
    msb: bool,
}

impl Encoder {
    /// The TIFF encoder.
    pub(crate) fn new() -> Encoder {
        Encoder::with(8, 1, true)
    }

    /// The GIF encoder for roots of `min_code_size` bits (2 to 8).
    pub(crate) fn gif(min_code_size: u8) -> Encoder {
        Encoder::with(min_code_size.clamp(2, 8) as u32, 0, false)
    }

    fn with(root: u32, early: u32, msb: bool) -> Encoder {
        let mut e = Encoder {
            keys: vec![0; HASH_SLOTS],
            codes: vec![0; HASH_SLOTS],
            next: 0,
            width: 0,
            acc: 0,
            n: 0,
            root,
            early,
            msb,
        };
        e.reset();
        e
    }

    fn clear(&self) -> u32 {
        1 << self.root
    }

    #[inline]
    fn put(&mut self, code: u32, out: &mut Vec<u8>) {
        if self.msb {
            self.acc = (self.acc << self.width) | code as u64;
            self.n += self.width;
            while self.n >= 8 {
                self.n -= 8;
                out.push((self.acc >> self.n) as u8);
            }
        } else {
            self.acc |= (code as u64) << self.n;
            self.n += self.width;
            while self.n >= 8 {
                out.push(self.acc as u8);
                self.acc >>= 8;
                self.n -= 8;
            }
        }
    }

    fn reset(&mut self) {
        self.keys.fill(0);
        self.next = self.clear() + 2;
        self.width = self.root + 1;
    }

    /// Codes `data` as one whole stream (clear code first, end code last), appended to `out`. Every byte of
    /// `data` must be below `1 << root bits` (always true for TIFF).
    pub(crate) fn encode(&mut self, data: &[u8], out: &mut Vec<u8>) {
        self.reset();
        self.acc = 0;
        self.n = 0;
        let clear = self.clear();
        self.put(clear, out);
        let mask = HASH_SLOTS - 1;
        if let Some((&first, rest)) = data.split_first() {
            let mut cur = first as u32;
            for &b in rest {
                let key = (cur << 8 | b as u32) + 1;
                let mut h = (key.wrapping_mul(0x9E37_79B1) >> (32 - 13)) as usize;
                loop {
                    let k = self.keys[h];
                    if k == key {
                        cur = self.codes[h] as u32;
                        break;
                    }
                    if k == 0 {
                        // not in the table: write the current string, add it plus `b`
                        self.put(cur, out);
                        self.keys[h] = key;
                        self.codes[h] = self.next as u16;
                        self.next += 1;
                        if self.next as usize >= MAX_CODES {
                            self.put(clear, out);
                            self.reset();
                        } else if self.next + self.early > 1 << self.width {
                            self.width += 1;
                        }
                        cur = b as u32;
                        break;
                    }
                    h = (h + 1) & mask;
                }
            }
            self.put(cur, out);
            // the decoder adds an entry for this last code too, which can widen the end code
            self.next += 1;
            if self.next + self.early > 1 << self.width && self.width < 12 {
                self.width += 1;
            }
        }
        self.put(clear + 1, out);
        if self.n > 0 {
            if self.msb {
                out.push((self.acc << (8 - self.n)) as u8);
            } else {
                out.push(self.acc as u8);
            }
            self.n = 0;
        }
        self.acc = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif_encoder_round_trips_at_every_code_size() {
        for mcs in 2..=8u8 {
            let top = 1u32 << mcs;
            for n in [0usize, 1, 2, 5, 300, 5000, 70_000] {
                // a mix of runs and noise, so strings grow and the table fills and is cleared
                let mut x = 12345u32 ^ n as u32;
                let d: Vec<u8> = (0..n)
                    .map(|i| {
                        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                        if (i / 64).is_multiple_of(2) {
                            (i as u32 / 200 % top) as u8
                        } else {
                            ((x >> 16) % top) as u8
                        }
                    })
                    .collect();
                let mut z = Vec::new();
                Encoder::gif(mcs).encode(&d, &mut z);
                let mut out = vec![0u8; n];
                let mut pos = 0;
                let st =
                    Decoder::new(Variant::Gif { min_code_size: mcs }).decode(&mut LsbBits::new(&z), &mut out, &mut pos);
                assert_eq!(pos, n, "mcs {mcs} n {n}");
                assert_eq!(out, d, "mcs {mcs} n {n}");
                if n > 0 {
                    // the end code follows the last pixel
                    let mut more = vec![0u8; n + 1];
                    let mut p = 0;
                    let st2 = Decoder::new(Variant::Gif { min_code_size: mcs })
                        .decode(&mut LsbBits::new(&z), &mut more, &mut p)
                        .unwrap();
                    assert_eq!((st2, p), (Status::End, n));
                } else {
                    assert_eq!(st.unwrap(), Status::Full);
                }
            }
        }
    }

    #[test]
    fn encoder_matches_the_plain_one() {
        for n in [0usize, 1, 2, 3, 100, 5000, 70_000, 200_000] {
            let d = data(n);
            let (plain, _) = encode(&d, true, 1);
            let mut mine = Vec::new();
            Encoder::new().encode(&d, &mut mine);
            assert_eq!(mine, plain, "n = {n}");
        }
        // runs of one byte make the longest strings and fill the table fastest
        let d = vec![7u8; 100_000];
        let mut mine = Vec::new();
        let mut e = Encoder::new();
        e.encode(&d, &mut mine);
        assert_eq!(mine, encode(&d, true, 1).0);
        // the same encoder again gives the same bytes
        let mut again = Vec::new();
        e.encode(&d, &mut again);
        assert_eq!(again, mine);
    }

    /// A plain LZW encoder (test only), MSB-first with early change, or LSB-first without.
    fn encode(data: &[u8], msb: bool, early: u16) -> (Vec<u8>, usize) {
        use std::collections::HashMap;
        let mut out = Vec::new();
        let (mut acc, mut n) = (0u64, 0u32);
        let mut put = |code: u32, w: u32, out: &mut Vec<u8>, flush: bool| {
            if msb {
                acc = (acc << w) | code as u64;
                n += w;
                while n >= 8 {
                    out.push((acc >> (n - 8)) as u8);
                    n -= 8;
                }
                if flush && n > 0 {
                    out.push((acc << (8 - n)) as u8);
                    n = 0;
                }
            } else {
                acc |= (code as u64) << n;
                n += w;
                while n >= 8 {
                    out.push(acc as u8);
                    acc >>= 8;
                    n -= 8;
                }
                if flush && n > 0 {
                    out.push(acc as u8);
                    n = 0;
                }
            }
        };
        let mut clears = 0;
        let mut dict: HashMap<Vec<u8>, u32> = HashMap::new();
        let mut next = 258u32;
        let mut width = 9;
        put(256, width, &mut out, false);
        let mut cur: Vec<u8> = Vec::new();
        for &b in data {
            let mut t = cur.clone();
            t.push(b);
            if t.len() == 1 || dict.contains_key(&t) {
                cur = t;
                continue;
            }
            let code = if cur.len() == 1 { cur[0] as u32 } else { dict[&cur] };
            put(code, width, &mut out, false);
            dict.insert(t, next);
            next += 1;
            if next + early as u32 > 1 << width {
                if width == 12 {
                    put(256, width, &mut out, false);
                    clears += 1;
                    dict.clear();
                    next = 258;
                    width = 9;
                } else {
                    width += 1;
                }
            }
            cur = vec![b];
        }
        if !cur.is_empty() {
            let code = if cur.len() == 1 { cur[0] as u32 } else { dict[&cur] };
            put(code, width, &mut out, false);
            next += 1;
            if next + early as u32 > 1 << width && width < 12 {
                width += 1;
            }
        }
        put(257, width, &mut out, true);
        (out, clears)
    }

    fn data(n: usize) -> Vec<u8> {
        let mut s = 1u32;
        (0..n)
            .map(|i| {
                s = s.wrapping_mul(1103515245).wrapping_add(12345);
                if i % 7 < 4 {
                    (i / 13) as u8
                } else {
                    (s >> 24) as u8 & 7
                }
            })
            .collect()
    }

    #[test]
    fn tiff_and_old_style_round_trip() {
        for n in [0usize, 1, 2, 3, 100, 5000, 70_000] {
            let d = data(n);
            for (msb, early, v) in [(true, 1, Variant::Tiff), (false, 0, Variant::TiffOld)] {
                let (enc, clears) = encode(&d, msb, early);
                // the large input fills the table, so the stream clears it on the way
                assert_eq!(clears > 0, n == 70_000);
                let mut out = vec![0u8; n];
                let mut pos = 0;
                let st = if msb {
                    Decoder::new(v).decode(&mut MsbBits::new(&enc), &mut out, &mut pos)
                } else {
                    Decoder::new(v).decode(&mut LsbBits::new(&enc), &mut out, &mut pos)
                }
                .unwrap();
                assert_eq!(pos, n);
                assert_eq!(out, d, "n = {n}, msb = {msb}");
                assert_eq!(st, Status::Full);
            }
        }
    }

    #[test]
    fn kwkwk_and_short_output() {
        let d = vec![9u8; 50];
        let (enc, _) = encode(&d, true, 1);
        let mut out = vec![0u8; 20];
        let mut pos = 0;
        let st = Decoder::new(Variant::Tiff).decode(&mut MsbBits::new(&enc), &mut out, &mut pos).unwrap();
        assert_eq!((st, pos), (Status::Full, 20));
        assert_eq!(out, vec![9u8; 20]);
        let mut out = vec![0u8; 60];
        let mut pos = 0;
        let st = Decoder::new(Variant::Tiff).decode(&mut MsbBits::new(&enc), &mut out, &mut pos).unwrap();
        assert_eq!((st, pos), (Status::End, 50));
    }

    #[test]
    fn bad_codes_are_errors() {
        // clear, then code 300 (not in the table) in 9 bits, MSB first
        let mut bits = 0u32;
        bits = (bits << 9) | 256;
        bits = (bits << 9) | 300;
        let enc = [(bits >> 10) as u8, (bits >> 2) as u8, (bits << 6) as u8];
        let mut out = vec![0u8; 10];
        let mut pos = 0;
        let e = Decoder::new(Variant::Tiff).decode(&mut MsbBits::new(&enc), &mut out, &mut pos).unwrap_err();
        assert_eq!(e.offset, 1);
    }
}
