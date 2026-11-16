//! CCITT bilevel decompression (ITU-T T.4 and T.6, as TIFF stores them): Modified Huffman (compression 2),
//! Group 3 one- and two-dimensional (3) and Group 4 (4). Rows come out packed 1 bit per pixel from the high bit,
//! each starting on a byte, white as 0 and black as 1 (PhotometricInterpretation then says which is which).
//!
//! Damage ends a strip or tile: the rows before the damaged one are kept. Later rows of two-dimensional data are
//! coded against the rows above them, so nothing after a damaged row can be trusted, and nothing is resynchronised.

use std::sync::OnceLock;

/// Which coding, and its options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Coding {
    /// Compression 2: one-dimensional rows, each starting on a byte, no EOLs.
    ModifiedHuffman,
    /// Compression 3: EOLs (optional for one-dimensional rows) and, when `two_d`, a tag bit after each EOL.
    Group3 { two_d: bool },
    /// Compression 4: two-dimensional rows against the row above (white above the first), no EOLs.
    Group4,
}

// ---- the code tables (T.4, tables 2 and 3, and the extended make-up codes) ----

/// White terminating codes for runs 0 to 63: (code, length).
const WHITE_TERM: [(u16, u8); 64] = [
    (0x35, 8),
    (0x07, 6),
    (0x07, 4),
    (0x08, 4),
    (0x0B, 4),
    (0x0C, 4),
    (0x0E, 4),
    (0x0F, 4),
    (0x13, 5),
    (0x14, 5),
    (0x07, 5),
    (0x08, 5),
    (0x08, 6),
    (0x03, 6),
    (0x34, 6),
    (0x35, 6),
    (0x2A, 6),
    (0x2B, 6),
    (0x27, 7),
    (0x0C, 7),
    (0x08, 7),
    (0x17, 7),
    (0x03, 7),
    (0x04, 7),
    (0x28, 7),
    (0x2B, 7),
    (0x13, 7),
    (0x24, 7),
    (0x18, 7),
    (0x02, 8),
    (0x03, 8),
    (0x1A, 8),
    (0x1B, 8),
    (0x12, 8),
    (0x13, 8),
    (0x14, 8),
    (0x15, 8),
    (0x16, 8),
    (0x17, 8),
    (0x28, 8),
    (0x29, 8),
    (0x2A, 8),
    (0x2B, 8),
    (0x2C, 8),
    (0x2D, 8),
    (0x04, 8),
    (0x05, 8),
    (0x0A, 8),
    (0x0B, 8),
    (0x52, 8),
    (0x53, 8),
    (0x54, 8),
    (0x55, 8),
    (0x24, 8),
    (0x25, 8),
    (0x58, 8),
    (0x59, 8),
    (0x5A, 8),
    (0x5B, 8),
    (0x4A, 8),
    (0x4B, 8),
    (0x32, 8),
    (0x33, 8),
    (0x34, 8),
];

/// White make-up codes for runs 64 to 1728 (steps of 64).
const WHITE_MAKEUP: [(u16, u8); 27] = [
    (0x1B, 5),
    (0x12, 5),
    (0x17, 6),
    (0x37, 7),
    (0x36, 8),
    (0x37, 8),
    (0x64, 8),
    (0x65, 8),
    (0x68, 8),
    (0x67, 8),
    (0xCC, 9),
    (0xCD, 9),
    (0xD2, 9),
    (0xD3, 9),
    (0xD4, 9),
    (0xD5, 9),
    (0xD6, 9),
    (0xD7, 9),
    (0xD8, 9),
    (0xD9, 9),
    (0xDA, 9),
    (0xDB, 9),
    (0x98, 9),
    (0x99, 9),
    (0x9A, 9),
    (0x18, 6),
    (0x9B, 9),
];

/// Black terminating codes for runs 0 to 63.
const BLACK_TERM: [(u16, u8); 64] = [
    (0x37, 10),
    (0x02, 3),
    (0x03, 2),
    (0x02, 2),
    (0x03, 3),
    (0x03, 4),
    (0x02, 4),
    (0x03, 5),
    (0x05, 6),
    (0x04, 6),
    (0x04, 7),
    (0x05, 7),
    (0x07, 7),
    (0x04, 8),
    (0x07, 8),
    (0x18, 9),
    (0x17, 10),
    (0x18, 10),
    (0x08, 10),
    (0x67, 11),
    (0x68, 11),
    (0x6C, 11),
    (0x37, 11),
    (0x28, 11),
    (0x17, 11),
    (0x18, 11),
    (0xCA, 12),
    (0xCB, 12),
    (0xCC, 12),
    (0xCD, 12),
    (0x68, 12),
    (0x69, 12),
    (0x6A, 12),
    (0x6B, 12),
    (0xD2, 12),
    (0xD3, 12),
    (0xD4, 12),
    (0xD5, 12),
    (0xD6, 12),
    (0xD7, 12),
    (0x6C, 12),
    (0x6D, 12),
    (0xDA, 12),
    (0xDB, 12),
    (0x54, 12),
    (0x55, 12),
    (0x56, 12),
    (0x57, 12),
    (0x64, 12),
    (0x65, 12),
    (0x52, 12),
    (0x53, 12),
    (0x24, 12),
    (0x37, 12),
    (0x38, 12),
    (0x27, 12),
    (0x28, 12),
    (0x58, 12),
    (0x59, 12),
    (0x2B, 12),
    (0x2C, 12),
    (0x5A, 12),
    (0x66, 12),
    (0x67, 12),
];

/// Black make-up codes for runs 64 to 1728.
const BLACK_MAKEUP: [(u16, u8); 27] = [
    (0x0F, 10),
    (0xC8, 12),
    (0xC9, 12),
    (0x5B, 12),
    (0x33, 12),
    (0x34, 12),
    (0x35, 12),
    (0x6C, 13),
    (0x6D, 13),
    (0x4A, 13),
    (0x4B, 13),
    (0x4C, 13),
    (0x4D, 13),
    (0x72, 13),
    (0x73, 13),
    (0x74, 13),
    (0x75, 13),
    (0x76, 13),
    (0x77, 13),
    (0x52, 13),
    (0x53, 13),
    (0x54, 13),
    (0x55, 13),
    (0x5A, 13),
    (0x5B, 13),
    (0x64, 13),
    (0x65, 13),
];

/// Make-up codes for runs 1792 to 2560, shared by both colours.
const EXT_MAKEUP: [(u16, u8); 13] = [
    (0x08, 11),
    (0x0C, 11),
    (0x0D, 11),
    (0x12, 12),
    (0x13, 12),
    (0x14, 12),
    (0x15, 12),
    (0x16, 12),
    (0x17, 12),
    (0x1C, 12),
    (0x1D, 12),
    (0x1E, 12),
    (0x1F, 12),
];

/// Bits looked at for one run code (the longest is 13).
const PEEK: u32 = 13;

/// What a run-table entry is.
const INVALID: u8 = 0;
const TERM: u8 = 1;
const MAKEUP: u8 = 2;

/// One lookup entry: (kind, length, run).
#[derive(Clone, Copy)]
struct Run {
    kind: u8,
    len: u8,
    run: u16,
}

struct Tables {
    white: Vec<Run>,
    black: Vec<Run>,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let build = |term: &[(u16, u8); 64], makeup: &[(u16, u8); 27]| {
            let mut t = vec![Run { kind: INVALID, len: 0, run: 0 }; 1 << PEEK];
            let mut put = |code: u16, len: u8, kind: u8, run: u16| {
                let shift = PEEK - len as u32;
                let base = (code as usize) << shift;
                for e in &mut t[base..base + (1 << shift)] {
                    debug_assert_eq!(e.kind, INVALID, "overlapping CCITT codes");
                    *e = Run { kind, len, run };
                }
            };
            for (i, &(c, l)) in term.iter().enumerate() {
                put(c, l, TERM, i as u16);
            }
            for (i, &(c, l)) in makeup.iter().enumerate() {
                put(c, l, MAKEUP, 64 * (i as u16 + 1));
            }
            for (i, &(c, l)) in EXT_MAKEUP.iter().enumerate() {
                put(c, l, MAKEUP, 1792 + 64 * i as u16);
            }
            t
        };
        Tables { white: build(&WHITE_TERM, &WHITE_MAKEUP), black: build(&BLACK_TERM, &BLACK_MAKEUP) }
    })
}

/// Two-dimensional mode codes, looked up on 7 bits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum M {
    /// Seven zero bits: an EOL (or damage).
    Zeros,
    Pass,
    Horizontal,
    /// Vertical by -3 to 3.
    V(i8),
    /// 0000001: an extension (uncompressed mode).
    Ext,
}

fn mode_table() -> &'static [(M, u8); 128] {
    static T: OnceLock<[(M, u8); 128]> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = [(M::Zeros, 7u8); 128];
        let codes: [(u8, u8, M); 9] = [
            (0b1, 1, M::V(0)),
            (0b011, 3, M::V(1)),
            (0b010, 3, M::V(-1)),
            (0b001, 3, M::Horizontal),
            (0b0001, 4, M::Pass),
            (0b000011, 6, M::V(2)),
            (0b000010, 6, M::V(-2)),
            (0b0000011, 7, M::V(3)),
            (0b0000010, 7, M::V(-3)),
        ];
        for (c, l, m) in codes {
            let shift = 7 - l;
            for i in 0..1usize << shift {
                t[((c as usize) << shift) | i] = (m, l);
            }
        }
        t[1] = (M::Ext, 7);
        t
    })
}

// ---- bits ----

struct Bits<'a> {
    d: &'a [u8],
    /// The bit position.
    pos: usize,
    /// Just past the data's last one bit (zero bits after it are padding).
    end: usize,
}

impl<'a> Bits<'a> {
    fn new(d: &'a [u8]) -> Bits<'a> {
        let end = match d.iter().rposition(|&x| x != 0) {
            Some(i) => i * 8 + 8 - d[i].trailing_zeros() as usize,
            None => 0,
        };
        Bits { d, pos: 0, end }
    }

    /// The 32 bits from `pos` (zeros past the end).
    #[inline]
    fn peek_at(&self, pos: usize) -> u32 {
        let i = pos >> 3;
        let v = if i + 8 <= self.d.len() {
            u64::from_be_bytes(self.d[i..i + 8].try_into().unwrap())
        } else {
            let mut b = [0u8; 8];
            if i < self.d.len() {
                let n = self.d.len() - i;
                b[..n].copy_from_slice(&self.d[i..]);
            }
            u64::from_be_bytes(b)
        };
        ((v << (pos & 7)) >> 32) as u32
    }

    #[inline]
    fn peek32(&self) -> u32 {
        self.peek_at(self.pos)
    }

    #[inline]
    fn skip(&mut self, n: u32) {
        self.pos += n as usize;
    }

    /// Whether nothing but padding is left.
    fn at_end(&self) -> bool {
        self.pos >= self.end
    }

    fn byte_at(&self) -> usize {
        (self.pos / 8).min(self.d.len())
    }

    fn align(&mut self) {
        self.pos = self.pos.next_multiple_of(8);
    }

    /// Reads an EOL (11 or more zero bits, then a one: fill bits before it included) if one is next.
    fn eol(&mut self) -> bool {
        let mut p = self.pos;
        loop {
            if p >= self.end {
                return false;
            }
            let lz = self.peek_at(p).leading_zeros();
            p += lz as usize;
            if lz < 32 {
                break;
            }
        }
        if p - self.pos < 11 {
            return false;
        }
        self.pos = p + 1;
        true
    }
}

/// Why a strip stopped.
enum Stop {
    /// The end of the data: RTC or EOFB, or no more bits.
    End,
    /// Damage: what, and the byte in the data.
    Bad(String, usize),
}

fn bad<T>(b: &Bits, what: &str) -> Result<T, Stop> {
    if b.pos >= b.end {
        return Err(Stop::Bad("CCITT data ends inside a row".into(), b.d.len()));
    }
    Err(Stop::Bad(format!("CCITT data has {what}"), b.byte_at()))
}

/// One run of a colour (make-up codes, then a terminating code).
#[inline]
fn run(b: &mut Bits, black: bool) -> Result<u32, Stop> {
    let t = tables();
    let table = if black { &t.black } else { &t.white };
    let mut total = 0u32;
    loop {
        let e = table[(b.peek32() >> (32 - PEEK)) as usize];
        if e.kind == INVALID {
            return bad(b, if black { "an invalid black run code" } else { "an invalid white run code" });
        }
        b.skip(e.len as u32);
        total += e.run as u32;
        if e.kind == TERM {
            return Ok(total);
        }
        if total > 1 << 20 {
            return bad(b, "a run longer than any row");
        }
    }
}

/// A one-dimensional row: the changing elements (positions where the colour changes, white first) into `cur`.
fn row_1d(b: &mut Bits, width: u32, cur: &mut Vec<u32>) -> Result<(), Stop> {
    cur.clear();
    let (mut a0, mut black) = (0u32, false);
    loop {
        let r = run(b, black)?;
        a0 += r;
        if a0 > width {
            return bad(b, "a row longer than the image width");
        }
        if a0 == width {
            return Ok(());
        }
        cur.push(a0);
        black = !black;
        if cur.len() > width as usize {
            return bad(b, "a row longer than the image width");
        }
    }
}

/// A two-dimensional row coded against `refs` (changing elements, then the width three times).
fn row_2d(b: &mut Bits, width: u32, refs: &[u32], cur: &mut Vec<u32>) -> Result<(), Stop> {
    cur.clear();
    let modes = mode_table();
    // a0 starts on an imaginary white pixel before the row
    let mut a0: i64 = -1;
    let mut black = false;
    let mut bi = 0usize;
    loop {
        // b1: the first changing element above, right of a0, of the colour opposite to a0's
        while bi > 0 && refs[bi - 1] as i64 > a0 {
            bi -= 1;
        }
        while (refs[bi] as i64) <= a0 || (bi & 1 == 1) != black {
            bi += 1;
        }
        let b1 = refs[bi];
        let (m, len) = modes[(b.peek32() >> 25) as usize];
        match m {
            M::Zeros => return bad(b, "an invalid mode code"),
            M::Ext => return bad(b, "an uncompressed-mode extension, which is not supported"),
            _ => b.skip(len as u32),
        }
        let start = a0.max(0) as u32;
        match m {
            M::Pass => {
                let b2 = refs[bi + 1];
                a0 = b2 as i64;
                if b2 >= width {
                    return Ok(());
                }
            }
            M::Horizontal => {
                let r1 = run(b, black)?;
                let r2 = run(b, !black)?;
                let a1 = start + r1;
                let a2 = a1 + r2;
                if a2 > width {
                    return bad(b, "a row longer than the image width");
                }
                if a1 < width {
                    cur.push(a1);
                }
                if a2 == width {
                    return Ok(());
                }
                cur.push(a2);
                a0 = a2 as i64;
            }
            M::V(d) => {
                let a1 = b1 as i64 + d as i64;
                if a1 < start as i64 || (a0 >= 0 && a1 <= a0) || a1 > width as i64 {
                    return bad(b, "a vertical code outside the row");
                }
                if a1 == width as i64 {
                    return Ok(());
                }
                cur.push(a1 as u32);
                a0 = a1;
                black = !black;
            }
            _ => unreachable!(),
        }
        if cur.len() > width as usize + 2 {
            return bad(b, "a row longer than the image width");
        }
    }
}

/// Sets the black runs of a row (changing elements `ch`, white first) in `out`, which is zero.
fn fill(out: &mut [u8], ch: &[u32], width: u32) {
    let mut i = 0;
    while i < ch.len() {
        let s = ch[i] as usize;
        let e = ch.get(i + 1).copied().unwrap_or(width) as usize;
        set_bits(out, s, e);
        i += 2;
    }
}

fn set_bits(out: &mut [u8], s: usize, e: usize) {
    if s >= e {
        return;
    }
    let (bs, be) = (s / 8, (e - 1) / 8);
    let head = 0xFFu8 >> (s % 8);
    let tail = 0xFFu8 << (7 - (e - 1) % 8);
    if bs == be {
        out[bs] |= head & tail;
        return;
    }
    out[bs] |= head;
    out[bs + 1..be].fill(0xFF);
    out[be] |= tail;
}

/// Decompresses one strip or tile (`width` pixels per row) into `out` (rows of `rb` bytes, zero): how much was
/// written and, when the data is damaged, what and where in the data.
pub(super) fn decompress(
    coding: Coding,
    width: u32,
    data: &[u8],
    out: &mut [u8],
    rb: usize,
) -> (usize, Option<(String, usize)>) {
    let rows = out.len().checked_div(rb).unwrap_or(0);
    let mut b = Bits::new(data);
    let mut refs: Vec<u32> = Vec::new();
    let mut cur: Vec<u32> = Vec::new();
    let mut done = 0;
    while done < rows {
        let r = match coding {
            Coding::ModifiedHuffman => {
                b.align();
                if b.at_end() {
                    Err(Stop::End)
                } else {
                    row_1d(&mut b, width, &mut cur)
                }
            }
            Coding::Group3 { two_d } => g3_row(&mut b, two_d, done == 0, width, &mut refs, &mut cur),
            Coding::Group4 => {
                if done == 0 {
                    refs.clear();
                    refs.extend([width; 3]);
                }
                g4_row(&mut b, width, &refs, &mut cur)
            }
        };
        match r {
            Ok(()) => {}
            Err(Stop::End) => return (done * rb, None),
            Err(Stop::Bad(m, at)) => return (done * rb, Some((m, at))),
        }
        fill(&mut out[done * rb..(done + 1) * rb], &cur, width);
        std::mem::swap(&mut refs, &mut cur);
        refs.extend([width; 3]);
        done += 1;
    }
    (done * rb, None)
}

/// One Group 3 row: an EOL first (needed before two-dimensional rows), RTC ends the data.
fn g3_row(
    b: &mut Bits,
    two_d: bool,
    first: bool,
    width: u32,
    refs: &mut Vec<u32>,
    cur: &mut Vec<u32>,
) -> Result<(), Stop> {
    if b.at_end() {
        return Err(Stop::End);
    }
    let had_eol = b.eol();
    let mut one_d = true;
    if had_eol {
        if two_d {
            one_d = b.peek32() >> 31 == 1;
            b.skip(1);
        }
        // a second EOL is RTC
        if b.at_end() || b.eol() {
            return Err(Stop::End);
        }
    } else if two_d && !first {
        return bad(b, "a two-dimensional row without an EOL");
    }
    if one_d {
        row_1d(b, width, cur)
    } else {
        if first {
            refs.clear();
            refs.extend([width; 3]);
        }
        row_2d(b, width, refs, cur)
    }
}

/// One Group 4 row: EOFB (two EOLs) ends the data.
fn g4_row(b: &mut Bits, width: u32, refs: &[u32], cur: &mut Vec<u32>) -> Result<(), Stop> {
    if b.at_end() {
        return Err(Stop::End);
    }
    let save = b.pos;
    if b.peek32() >> 20 == 1 {
        b.skip(12);
        if b.peek32() >> 20 == 1 || b.at_end() {
            return Err(Stop::End);
        }
        b.pos = save;
        return bad(b, "an EOL inside Group 4 data");
    }
    row_2d(b, width, refs, cur)
}

// ---- Group 4 encoding ----

/// An MSB-first bit writer.
struct BitsOut {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitsOut {
    #[inline]
    fn put(&mut self, code: u32, len: u32) {
        self.acc = (self.acc << len) | code as u64;
        self.n += len;
        while self.n >= 8 {
            self.n -= 8;
            self.out.push((self.acc >> self.n) as u8);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push((self.acc << (8 - self.n)) as u8);
        }
        self.out
    }
}

/// Writes a run: make-up codes for the multiples of 64, then the terminating code.
fn put_run(w: &mut BitsOut, black: bool, mut r: u32) {
    let (term, makeup) = if black { (&BLACK_TERM, &BLACK_MAKEUP) } else { (&WHITE_TERM, &WHITE_MAKEUP) };
    let mk = |w: &mut BitsOut, m: u32| {
        let (c, l) = if m <= 1728 { makeup[(m / 64 - 1) as usize] } else { EXT_MAKEUP[((m - 1792) / 64) as usize] };
        w.put(c as u32, l as u32);
    };
    while r >= 2624 {
        mk(w, 2560);
        r -= 2560;
    }
    if r >= 64 {
        mk(w, r & !63);
    }
    let (c, l) = term[(r & 63) as usize];
    w.put(c as u32, l as u32);
}

/// The changing elements of a packed row (1 bit per pixel from the high bit, black as 1), white first, then
/// three `width` sentinels.
fn changes(row: &[u8], width: u32, out: &mut Vec<u32>) {
    out.clear();
    let mut colour = 0u8;
    'bytes: for (k, &byte) in row.iter().enumerate() {
        let mut d = byte ^ colour;
        while d != 0 {
            let lz = d.leading_zeros();
            let pos = k as u32 * 8 + lz;
            if pos >= width {
                break 'bytes;
            }
            out.push(pos);
            colour = !colour;
            d = (byte ^ colour) & (0x7F >> lz);
        }
    }
    out.extend([width; 3]);
}

/// Codes `rows` packed rows of `rb` bytes each (`width` pixels, black as 1) as Group 4 data, each row against the
/// one above (white above the first), ending with EOFB.
pub(super) fn encode_g4(data: &[u8], width: u32, rows: usize, rb: usize) -> Vec<u8> {
    let mut w = BitsOut { out: Vec::with_capacity(data.len() / 8 + 16), acc: 0, n: 0 };
    let mut refs: Vec<u32> = vec![width; 3];
    let mut cur: Vec<u32> = Vec::new();
    const VERT: [(u32, u32); 7] =
        [(0b0000010, 7), (0b000010, 6), (0b010, 3), (0b1, 1), (0b011, 3), (0b000011, 6), (0b0000011, 7)];
    for y in 0..rows {
        changes(&data[y * rb..(y + 1) * rb], width, &mut cur);
        let mut a0: i64 = -1;
        let mut black = false;
        let (mut ai, mut bi) = (0usize, 0usize);
        loop {
            // a1: the next change in this row right of a0
            while cur[ai] as i64 <= a0 {
                ai += 1;
            }
            let a1 = cur[ai];
            // b1: the first change above, right of a0, of the colour opposite to a0's; b2 the one after it
            while bi > 0 && refs[bi - 1] as i64 > a0 {
                bi -= 1;
            }
            while (refs[bi] as i64) <= a0 || (bi & 1 == 1) != black {
                bi += 1;
            }
            let b1 = refs[bi];
            let b2 = refs[(bi + 1).min(refs.len() - 1)];
            if b2 < a1 {
                w.put(0b0001, 4);
                a0 = b2 as i64;
            } else if (a1 as i64 - b1 as i64).abs() <= 3 {
                let (c, l) = VERT[(a1 as i64 - b1 as i64 + 3) as usize];
                w.put(c, l);
                a0 = a1 as i64;
                black = !black;
            } else {
                let a2 = cur[(ai + 1).min(cur.len() - 1)];
                w.put(0b001, 3);
                put_run(&mut w, black, a1 - a0.max(0) as u32);
                put_run(&mut w, !black, a2 - a1);
                a0 = a2 as i64;
            }
            if a0 >= width as i64 {
                break;
            }
        }
        std::mem::swap(&mut refs, &mut cur);
    }
    // EOFB
    w.put(1, 12);
    w.put(1, 12);
    w.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every code set is prefix-free and exactly fills its code space (with EOL's prefix and the extension left
    /// out), so no table entry is ambiguous and no bit pattern is missing.
    #[test]
    fn codes_are_complete_and_prefix_free() {
        for (term, makeup) in [(&WHITE_TERM, &WHITE_MAKEUP), (&BLACK_TERM, &BLACK_MAKEUP)] {
            let all: Vec<(u16, u8)> = term.iter().chain(makeup.iter()).chain(EXT_MAKEUP.iter()).copied().collect();
            let mut used = vec![0u8; 1 << PEEK];
            for &(c, l) in &all {
                assert!(c < 1 << l);
                let shift = PEEK - l as u32;
                for e in &mut used[(c as usize) << shift..((c as usize) + 1) << shift] {
                    *e += 1;
                }
            }
            assert!(used.iter().all(|&u| u <= 1), "overlapping codes");
            // all that is unused starts with eight zeros (EOL and the 1D uncompressed-mode entry live there)
            for (i, &u) in used.iter().enumerate() {
                if u == 0 {
                    assert!(i >> (PEEK - 8) == 0, "unused pattern {i:013b}");
                }
            }
        }
        let t = mode_table();
        assert_eq!(t[0b1000000].0, M::V(0));
        assert_eq!(t[0b0000001].0, M::Ext);
        assert_eq!(t[0].0, M::Zeros);
    }

    #[test]
    fn group4_round_trips() {
        let mut s = 7u32;
        let mut rnd = || {
            s = s.wrapping_mul(1103515245).wrapping_add(12345);
            s >> 16
        };
        for &width in &[1u32, 2, 7, 8, 9, 63, 64, 65, 200, 1728, 2600, 5000] {
            let rows = 9;
            let rb = width.div_ceil(8) as usize;
            let mut data = vec![0u8; rb * rows];
            for y in 0..rows {
                // long runs, short runs, all white, all black
                let mut x = 0u32;
                let mut colour = y % 3 == 1;
                while x < width {
                    let len = if y.is_multiple_of(4) { 1 + rnd() % 4 } else { 1 + rnd() % 3000 };
                    let e = (x + len).min(width);
                    if colour || y == 5 {
                        set_bits(&mut data[y * rb..(y + 1) * rb], x as usize, e as usize);
                    }
                    colour = !colour;
                    x = e;
                }
                if y == 6 {
                    data[y * rb..(y + 1) * rb].fill(0);
                }
            }
            // bits past the width stay 0 in what the decoder gives back
            if !width.is_multiple_of(8) {
                for y in 0..rows {
                    data[y * rb + rb - 1] &= 0xFFu8 << (8 - width % 8);
                }
            }
            let enc = encode_g4(&data, width, rows, rb);
            let mut out = vec![0u8; rb * rows];
            let (n, err) = decompress(Coding::Group4, width, &enc, &mut out, rb);
            assert_eq!((n, err), (rb * rows, None), "width {width}");
            assert_eq!(out, data, "width {width}");
        }
    }

    #[test]
    fn set_bits_spans() {
        let mut o = [0u8; 4];
        set_bits(&mut o, 3, 5);
        assert_eq!(o, [0b0001_1000, 0, 0, 0]);
        let mut o = [0u8; 4];
        set_bits(&mut o, 6, 26);
        assert_eq!(o, [0b11, 0xFF, 0xFF, 0b1100_0000]);
    }
}
