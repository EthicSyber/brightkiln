//! Reading bits of a scan's entropy-coded data: byte stuffing (0xFF 0x00), stopping at markers, made-up zero bits
//! past a marker or the end of what has arrived, and exact byte positions for giving back unused bytes.

use super::huffman::{HuffTable, Look};

/// The reader's state between MCUs, copied to roll back an MCU that ran out of input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct BitState {
    /// The next byte of the buffer to read.
    pub(crate) pos: usize,
    /// Held bits, the next one highest.
    acc: u64,
    /// How many bits are held.
    n: u32,
    /// Per held byte (newest in bit 0): it came from a stuffed 0xFF 0x00 pair.
    stuffed: u64,
    /// Per held byte: a made-up zero (past a marker or the end).
    pad: u64,
    /// Made-up bytes pushed since this state started.
    pads: u32,
    /// Reading stopped at a marker.
    marker: bool,
    /// Reading stopped at the end of the file.
    pub(crate) eof: bool,
}

impl BitState {
    /// A fresh state reading from byte `pos`.
    pub(crate) fn at(pos: usize) -> BitState {
        BitState { pos, ..BitState::default() }
    }

    /// The bytes held whole (`n / 8` newest ones) that came from the input, counting a stuffed pair as two.
    fn held_input(&self, whole: u32) -> usize {
        (0..whole).map(|i| if self.pad >> i & 1 == 1 { 0 } else { 1 + (self.stuffed >> i & 1) as usize }).sum()
    }

    /// The position of the first input byte not yet used at all (a partly used byte counts as used).
    pub(crate) fn next_byte(&self) -> usize {
        self.pos - self.held_input(self.n / 8)
    }

    /// The position of the byte holding the next bit to read.
    pub(crate) fn bit_byte(&self) -> usize {
        let whole = self.n / 8;
        let mut p = self.pos - self.held_input(whole);
        if !self.n.is_multiple_of(8) && self.pad >> whole & 1 == 0 {
            p -= 1 + (self.stuffed >> whole & 1) as usize;
        }
        p
    }

    /// The rest of the partly read byte (if any) is all one bits: padding, as an encoder writes it before a marker
    /// (no Huffman code is all ones, so such bits cannot be a whole code).
    pub(crate) fn rest_is_padding(&self) -> bool {
        let k = self.n % 8;
        k == 0 || self.acc >> (64 - k) == (1u64 << k) - 1
    }

    /// Drops the rest of the current byte and gives back unused whole bytes: a fresh state at the next byte.
    pub(crate) fn aligned(&self) -> BitState {
        BitState::at(self.next_byte())
    }
}

/// A reader over the buffered input.
pub(crate) struct Reader<'a> {
    d: &'a [u8],
    /// The state.
    pub(crate) s: BitState,
    /// The input ends here for good.
    end: bool,
    /// Reading needed bytes that have not arrived yet: the caller must roll back and wait.
    pub(crate) starved: bool,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(d: &'a [u8], s: BitState, end: bool) -> Reader<'a> {
        Reader { d, s, end, starved: false }
    }

    fn push(&mut self) {
        let s = &mut self.s;
        let (byte, st, pd) = if s.marker || s.eof {
            (0u8, 0u64, 1u64)
        } else if s.pos >= self.d.len() || (self.d[s.pos] == 0xFF && s.pos + 1 >= self.d.len()) {
            if self.end {
                s.eof = true;
            } else {
                self.starved = true;
            }
            (0, 0, 1)
        } else if self.d[s.pos] != 0xFF {
            s.pos += 1;
            (self.d[s.pos - 1], 0, 0)
        } else if self.d[s.pos + 1] == 0 {
            s.pos += 2;
            (0xFF, 1, 0)
        } else {
            s.marker = true;
            (0, 0, 1)
        };
        s.pads += pd as u32;
        s.acc |= (byte as u64) << (56 - s.n);
        s.n += 8;
        s.stuffed = s.stuffed << 1 | st;
        s.pad = s.pad << 1 | pd;
    }

    #[inline]
    fn fill(&mut self) {
        while self.s.n <= 56 {
            self.push();
        }
    }

    /// The next 16 bits, first bit highest.
    #[inline]
    fn peek16(&mut self) -> u32 {
        if self.s.n < 16 {
            self.fill();
        }
        (self.s.acc >> 48) as u32
    }

    #[inline]
    fn skip(&mut self, k: u32) {
        self.s.acc <<= k;
        self.s.n -= k;
    }

    /// Reads `k` bits (0 to 16).
    #[inline]
    pub(crate) fn bits(&mut self, k: u32) -> u32 {
        if k == 0 {
            return 0;
        }
        if self.s.n < k {
            self.fill();
        }
        let v = (self.s.acc >> (64 - k)) as u32;
        self.skip(k);
        v
    }

    /// Decodes one Huffman symbol.
    #[inline]
    pub(crate) fn huff(&mut self, t: &HuffTable) -> Result<u8, &'static str> {
        let p = self.peek16();
        match t.look(p) {
            Look::Hit(sym, len) => {
                self.skip(len);
                Ok(sym)
            }
            Look::Bad => Err("bad Huffman code in the scan data"),
        }
    }

    /// Reads an `s`-bit magnitude and extends it to its signed value.
    #[inline]
    pub(crate) fn receive(&mut self, s: u32) -> i32 {
        if s == 0 {
            return 0;
        }
        let v = self.bits(s) as i32;
        if v < 1 << (s - 1) {
            v - (1 << s) + 1
        } else {
            v
        }
    }

    /// Whether any made-up bit was used: the data ran into a marker or the end.
    pub(crate) fn overran(&self) -> bool {
        let whole = self.s.n / 8;
        let held = (self.s.pad & ((1u64 << whole) - 1)).count_ones();
        self.s.pads > held
    }
}
