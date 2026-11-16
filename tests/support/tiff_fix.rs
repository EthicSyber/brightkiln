//! Hand-made TIFF files for the tests and the bench: a builder (`Fix`, `Page`, `V`) and small encoders of our
//! own (LZW, PackBits, the predictors).
#![allow(dead_code)]

use brightkiln::compress;

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

// ---- field values and the file builder ----

#[derive(Clone)]
pub enum V {
    Byte(Vec<u8>),
    Ascii(Vec<u8>),
    Short(Vec<u16>),
    Long(Vec<u32>),
    Rational(Vec<(u32, u32)>),
    Undef(Vec<u8>),
}

impl V {
    pub fn typ(&self) -> u16 {
        match self {
            V::Byte(_) => 1,
            V::Ascii(_) => 2,
            V::Short(_) => 3,
            V::Long(_) => 4,
            V::Rational(_) => 5,
            V::Undef(_) => 7,
        }
    }
    pub fn count(&self) -> usize {
        match self {
            V::Byte(v) | V::Ascii(v) | V::Undef(v) => v.len(),
            V::Short(v) => v.len(),
            V::Long(v) => v.len(),
            V::Rational(v) => v.len(),
        }
    }
    pub fn bytes(&self, be: bool) -> Vec<u8> {
        let mut o = Vec::new();
        match self {
            V::Byte(v) | V::Ascii(v) | V::Undef(v) => o.extend(v),
            V::Short(v) => v.iter().for_each(|x| o.extend(if be { x.to_be_bytes() } else { x.to_le_bytes() })),
            V::Long(v) => v.iter().for_each(|x| o.extend(if be { x.to_be_bytes() } else { x.to_le_bytes() })),
            V::Rational(v) => v.iter().for_each(|(a, b)| {
                o.extend(if be { a.to_be_bytes() } else { a.to_le_bytes() });
                o.extend(if be { b.to_be_bytes() } else { b.to_le_bytes() });
            }),
        }
        o
    }
}

/// One page: its tags (offsets and byte counts are added from `units`), and its strips or tiles as stored.
#[derive(Clone, Default)]
pub struct Page {
    pub tags: Vec<(u16, V)>,
    pub units: Vec<Vec<u8>>,
    pub tiled: bool,
    /// Leave the byte counts out.
    pub no_counts: bool,
}

impl Page {
    pub fn tag(mut self, t: u16, v: V) -> Page {
        self.tags.retain(|(x, _)| *x != t);
        self.tags.push((t, v));
        self
    }
    pub fn short(self, t: u16, v: u16) -> Page {
        self.tag(t, V::Short(vec![v]))
    }
    pub fn long(self, t: u16, v: u32) -> Page {
        self.tag(t, V::Long(vec![v]))
    }
}

/// A file in a byte order, classic or BigTIFF.
#[derive(Clone, Copy)]
pub struct Fix {
    pub be: bool,
    pub big: bool,
}

pub const LE: Fix = Fix { be: false, big: false };
pub const BE: Fix = Fix { be: true, big: false };
pub const BIG_LE: Fix = Fix { be: false, big: true };
pub const BIG_BE: Fix = Fix { be: true, big: true };

impl Fix {
    pub fn u16b(&self, v: u16) -> [u8; 2] {
        if self.be {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }
    pub fn u32b(&self, v: u32) -> [u8; 4] {
        if self.be {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }
    pub fn u64b(&self, v: u64) -> [u8; 8] {
        if self.be {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    }
    pub fn off(&self, v: u64) -> Vec<u8> {
        if self.big {
            self.u64b(v).to_vec()
        } else {
            self.u32b(v as u32).to_vec()
        }
    }

    /// The file: header, then per page its data, its out-of-line values and its directory.
    pub fn build(&self, pages: &[Page]) -> Vec<u8> {
        let mut f = Vec::new();
        f.extend_from_slice(if self.be { b"MM" } else { b"II" });
        if self.big {
            f.extend(self.u16b(43));
            f.extend(self.u16b(8));
            f.extend(self.u16b(0));
        } else {
            f.extend(self.u16b(42));
        }
        let mut link = f.len();
        f.extend(self.off(0));
        for p in pages {
            let mut tags = p.tags.clone();
            let mut offs = Vec::new();
            for u in &p.units {
                offs.push(f.len() as u32);
                f.extend(u);
                if !f.len().is_multiple_of(2) {
                    f.push(0);
                }
            }
            let (ot, ct) = if p.tiled { (324, 325) } else { (273, 279) };
            tags.retain(|(t, _)| *t != ot && *t != ct);
            tags.push((ot, V::Long(offs)));
            if !p.no_counts {
                tags.push((ct, V::Long(p.units.iter().map(|u| u.len() as u32).collect())));
            }
            tags.sort_by_key(|(t, _)| *t);
            let inline = if self.big { 8 } else { 4 };
            let mut values = Vec::new();
            for (_, v) in &tags {
                let b = v.bytes(self.be);
                if b.len() > inline {
                    values.push(f.len() as u64);
                    f.extend(&b);
                    if !f.len().is_multiple_of(2) {
                        f.push(0);
                    }
                } else {
                    values.push(0);
                }
            }
            let at = f.len() as u64;
            let o = self.off(at);
            f[link..link + o.len()].copy_from_slice(&o);
            if self.big {
                f.extend(self.u64b(tags.len() as u64));
            } else {
                f.extend(self.u16b(tags.len() as u16));
            }
            for ((t, v), &vo) in tags.iter().zip(&values) {
                f.extend(self.u16b(*t));
                f.extend(self.u16b(v.typ()));
                if self.big {
                    f.extend(self.u64b(v.count() as u64));
                } else {
                    f.extend(self.u32b(v.count() as u32));
                }
                let b = v.bytes(self.be);
                if b.len() > inline {
                    f.extend(self.off(vo));
                } else {
                    let mut x = b.clone();
                    x.resize(inline, 0);
                    f.extend(x);
                }
            }
            link = f.len();
            f.extend(self.off(0));
        }
        f
    }

    /// Samples (in `bits`-bit units, one row after another) as stored bytes: packed from the high bit with rows
    /// starting on a byte, or 16-bit in the file's byte order.
    pub fn pack(&self, samples: &[u32], row_samples: usize, bits: u32) -> Vec<u8> {
        let mut out = Vec::new();
        for row in samples.chunks(row_samples) {
            match bits {
                16 => row.iter().for_each(|&v| out.extend(self.u16b(v as u16))),
                32 => row.iter().for_each(|&v| out.extend(self.u32b(v))),
                8 => out.extend(row.iter().map(|&v| v as u8)),
                b => {
                    let mut acc = 0u32;
                    let mut n = 0;
                    for &v in row {
                        acc = (acc << b) | v;
                        n += b;
                        if n == 8 {
                            out.push(acc as u8);
                            acc = 0;
                            n = 0;
                        }
                    }
                    if n > 0 {
                        out.push((acc << (8 - n)) as u8);
                    }
                }
            }
        }
        out
    }
}

/// A page with the basic tags.
pub fn page(w: u32, h: u32, bits: u16, spp: u16, photometric: u16) -> Page {
    Page::default()
        .long(256, w)
        .long(257, h)
        .tag(258, V::Short(vec![bits; spp as usize]))
        .short(262, photometric)
        .short(277, spp)
}

// ---- encoders (test-side) ----

/// TIFF LZW: MSB first, early change, a clear code first and whenever the table fills.
pub fn lzw(data: &[u8]) -> Vec<u8> {
    lzw_with(data, true)
}

/// `msb` false gives old-style LZW: LSB first, no early change.
pub fn lzw_with(data: &[u8], msb: bool) -> Vec<u8> {
    use std::collections::HashMap;
    let early = msb as u32;
    let mut out = Vec::with_capacity(data.len() / 2);
    let (mut acc, mut n) = (0u64, 0u32);
    let mut put = |code: u32, w: u32, out: &mut Vec<u8>| {
        if msb {
            acc = (acc << w) | code as u64;
            n += w;
            while n >= 8 {
                out.push((acc >> (n - 8)) as u8);
                n -= 8;
            }
        } else {
            acc |= (code as u64) << n;
            n += w;
            while n >= 8 {
                out.push(acc as u8);
                acc >>= 8;
                n -= 8;
            }
        }
    };
    // (prefix code, next byte) -> code
    let mut dict: HashMap<u32, u32> = HashMap::new();
    let (mut next, mut width) = (258u32, 9u32);
    put(256, width, &mut out);
    let mut cur: Option<u32> = None;
    for &b in data {
        let Some(c) = cur else {
            cur = Some(b as u32);
            continue;
        };
        let key = (c << 8) | b as u32;
        if let Some(&k) = dict.get(&key) {
            cur = Some(k);
            continue;
        }
        put(c, width, &mut out);
        dict.insert(key, next);
        next += 1;
        if next + early > 1 << width {
            if width == 12 {
                put(256, width, &mut out);
                dict.clear();
                next = 258;
                width = 9;
            } else {
                width += 1;
            }
        }
        cur = Some(b as u32);
    }
    if let Some(c) = cur {
        put(c, width, &mut out);
        next += 1;
        if next + early > 1 << width && width < 12 {
            width += 1;
        }
    }
    put(257, width, &mut out);
    if n > 0 {
        out.push(if msb { (acc << (8 - n)) as u8 } else { acc as u8 });
    }
    out
}

pub fn packbits(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let mut run = 1;
        while i + run < data.len() && run < 128 && data[i + run] == data[i] {
            run += 1;
        }
        if run >= 3 {
            out.push((1 - run as i32) as i8 as u8);
            out.push(data[i]);
            i += run;
        } else {
            let start = i;
            while i < data.len() && i - start < 128 {
                if i + 2 < data.len() && data[i] == data[i + 1] && data[i] == data[i + 2] {
                    break;
                }
                i += 1;
            }
            out.push((i - start - 1) as u8);
            out.extend(&data[start..i]);
        }
    }
    out
}

pub fn deflate(data: &[u8]) -> Vec<u8> {
    compress::deflate(data, compress::Format::Zlib, 6).unwrap()
}

/// Horizontal differencing of rows of `row_bytes` with `spp` samples per pixel, of `bits`-bit samples in the
/// fix's byte order.
pub fn hpredict(fx: Fix, data: &[u8], row_bytes: usize, spp: usize, bits: u32) -> Vec<u8> {
    let mut out = data.to_vec();
    for row in out.chunks_mut(row_bytes) {
        match bits {
            8 => {
                for i in (spp..row.len()).rev() {
                    row[i] = row[i].wrapping_sub(row[i - spp]);
                }
            }
            16 => {
                let n = row.len() / 2;
                let get = |r: &[u8], i: usize| {
                    let a = [r[2 * i], r[2 * i + 1]];
                    if fx.be {
                        u16::from_be_bytes(a)
                    } else {
                        u16::from_le_bytes(a)
                    }
                };
                for i in (spp..n).rev() {
                    let v = get(row, i).wrapping_sub(get(row, i - spp));
                    row[2 * i..2 * i + 2].copy_from_slice(&fx.u16b(v));
                }
            }
            _ => {
                let n = row.len() / 4;
                let get = |r: &[u8], i: usize| {
                    let a = [r[4 * i], r[4 * i + 1], r[4 * i + 2], r[4 * i + 3]];
                    if fx.be {
                        u32::from_be_bytes(a)
                    } else {
                        u32::from_le_bytes(a)
                    }
                };
                for i in (spp..n).rev() {
                    let v = get(row, i).wrapping_sub(get(row, i - spp));
                    row[4 * i..4 * i + 4].copy_from_slice(&fx.u32b(v));
                }
            }
        }
    }
    out
}

/// The floating-point predictor: each row of f32 samples split into byte planes (most significant first), then
/// differenced with a stride of `spp` bytes.
pub fn fpredict(values: &[f32], row_samples: usize, spp: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for row in values.chunks(row_samples) {
        let wc = row.len();
        let mut p = vec![0u8; wc * 4];
        for (k, v) in row.iter().enumerate() {
            let b = v.to_bits().to_be_bytes();
            for (j, &x) in b.iter().enumerate() {
                p[j * wc + k] = x;
            }
        }
        for i in (spp..p.len()).rev() {
            p[i] = p[i].wrapping_sub(p[i - spp]);
        }
        out.extend(p);
    }
    out
}

/// Cuts `data` (rows of `row_bytes`) into strips of `rps` rows.
pub fn strips(data: &[u8], row_bytes: usize, rps: usize) -> Vec<Vec<u8>> {
    data.chunks(row_bytes * rps).map(|c| c.to_vec()).collect()
}

/// Cuts samples of a `w` x `h` image (`bpp` bytes per pixel) into `tw` x `th` tiles, padded with zeros.
pub fn tiles(data: &[u8], w: usize, h: usize, bpp: usize, tw: usize, th: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for ty in 0..h.div_ceil(th) {
        for tx in 0..w.div_ceil(tw) {
            let mut t = vec![0u8; tw * th * bpp];
            for y in 0..th {
                let sy = ty * th + y;
                if sy >= h {
                    break;
                }
                for x in 0..tw {
                    let sx = tx * tw + x;
                    if sx >= w {
                        break;
                    }
                    let s = (sy * w + sx) * bpp;
                    t[(y * tw + x) * bpp..(y * tw + x + 1) * bpp].copy_from_slice(&data[s..s + bpp]);
                }
            }
            out.push(t);
        }
    }
    out
}

// ---- CCITT (test-side encoder) ----

/// Run codes as bit strings (T.4 tables 2 and 3): terminating codes for 0 to 63, make-up codes from 64.
const FAX_WHITE: &str = "00110101 000111 0111 1000 1011 1100 1110 1111 10011 10100 00111 01000 001000 000011 110100 \
    110101 101010 101011 0100111 0001100 0001000 0010111 0000011 0000100 0101000 0101011 0010011 0100100 0011000 \
    00000010 00000011 00011010 00011011 00010010 00010011 00010100 00010101 00010110 00010111 00101000 00101001 \
    00101010 00101011 00101100 00101101 00000100 00000101 00001010 00001011 01010010 01010011 01010100 01010101 \
    00100100 00100101 01011000 01011001 01011010 01011011 01001010 01001011 00110010 00110011 00110100";
const FAX_WHITE_MAKEUP: &str = "11011 10010 010111 0110111 00110110 00110111 01100100 01100101 01101000 01100111 \
    011001100 011001101 011010010 011010011 011010100 011010101 011010110 011010111 011011000 011011001 011011010 \
    011011011 010011000 010011001 010011010 011000 010011011";
const FAX_BLACK: &str = "0000110111 010 11 10 011 0011 0010 00011 000101 000100 0000100 0000101 0000111 00000100 \
    00000111 000011000 0000010111 0000011000 0000001000 00001100111 00001101000 00001101100 00000110111 00000101000 \
    00000010111 00000011000 000011001010 000011001011 000011001100 000011001101 000001101000 000001101001 \
    000001101010 000001101011 000011010010 000011010011 000011010100 000011010101 000011010110 000011010111 \
    000001101100 000001101101 000011011010 000011011011 000001010100 000001010101 000001010110 000001010111 \
    000001100100 000001100101 000001010010 000001010011 000000100100 000000110111 000000111000 000000100111 \
    000000101000 000001011000 000001011001 000000101011 000000101100 000001011010 000001100110 000001100111";
const FAX_BLACK_MAKEUP: &str = "0000001111 000011001000 000011001001 000001011011 000000110011 000000110100 \
    000000110101 0000001101100 0000001101101 0000001001010 0000001001011 0000001001100 0000001001101 0000001110010 \
    0000001110011 0000001110100 0000001110101 0000001110110 0000001110111 0000001010010 0000001010011 0000001010100 \
    0000001010101 0000001011010 0000001011011 0000001100100 0000001100101";
const FAX_EXT_MAKEUP: &str = "00000001000 00000001100 00000001101 000000010010 000000010011 000000010100 \
    000000010101 000000010110 000000010111 000000011100 000000011101 000000011110 000000011111";

/// How to code bilevel rows.
#[derive(Clone, Copy, Debug)]
pub enum FaxKind {
    /// Compression 2.
    Mh,
    /// Compression 3: `k` rows per one-dimensional row (1 = all 1D), EOLs (optional for 1D), fill bits, RTC.
    G3 { k: usize, eol: bool, fill: bool, rtc: bool },
    /// Compression 4, with or without EOFB.
    G4 { eofb: bool },
}

/// Which codes an encoding used (so a test can check that its edge cases happened).
#[derive(Clone, Debug, Default)]
pub struct FaxStats {
    pub pass: usize,
    pub horizontal: usize,
    /// Vertical codes by offset + 3.
    pub vertical: [usize; 7],
    pub makeup: usize,
    pub ext_makeup: usize,
    pub eol: usize,
    pub rows_1d: usize,
    pub rows_2d: usize,
}

pub struct FaxOut {
    pub data: Vec<u8>,
    /// The bit where each row's code starts (after its EOL and tag bit).
    pub row_bits: Vec<usize>,
    pub stats: FaxStats,
}

struct BitsW {
    out: Vec<u8>,
    n: usize,
}

impl BitsW {
    fn bit(&mut self, b: bool) {
        if self.n.is_multiple_of(8) {
            self.out.push(0);
        }
        if b {
            *self.out.last_mut().unwrap() |= 0x80 >> (self.n % 8);
        }
        self.n += 1;
    }
    fn s(&mut self, code: &str) {
        code.bytes().for_each(|c| self.bit(c == b'1'));
    }
    fn align(&mut self) {
        while !self.n.is_multiple_of(8) {
            self.bit(false);
        }
    }
}

fn fax_codes(s: &str) -> Vec<&str> {
    s.split_whitespace().collect()
}

fn fax_run(w: &mut BitsW, st: &mut FaxStats, black: bool, mut r: usize) {
    let (term, makeup) = if black {
        (fax_codes(FAX_BLACK), fax_codes(FAX_BLACK_MAKEUP))
    } else {
        (fax_codes(FAX_WHITE), fax_codes(FAX_WHITE_MAKEUP))
    };
    let ext = fax_codes(FAX_EXT_MAKEUP);
    let mut mk = |w: &mut BitsW, m: usize| {
        if m <= 1728 {
            w.s(makeup[m / 64 - 1]);
            st.makeup += 1;
        } else {
            w.s(ext[(m - 1792) / 64]);
            st.ext_makeup += 1;
        }
    };
    while r >= 2624 {
        mk(w, 2560);
        r -= 2560;
    }
    if r >= 64 {
        mk(w, r & !63);
    }
    w.s(term[r & 63]);
}

/// Where the colour changes in a row (pixel x differs from x - 1, white before the row), from `from` on, with
/// the width as the last.
fn fax_next(row: &[bool], from: i64) -> usize {
    let start = (from + 1).max(0) as usize;
    for x in start..row.len() {
        let prev = if x == 0 { false } else { row[x - 1] };
        if row[x] != prev {
            return x;
        }
    }
    row.len()
}

fn fax_1d(w: &mut BitsW, st: &mut FaxStats, row: &[bool]) {
    let (mut x, mut black) = (0usize, false);
    while x < row.len() {
        let mut e = x;
        while e < row.len() && row[e] == black {
            e += 1;
        }
        fax_run(w, st, black, e - x);
        x = e;
        black = !black;
    }
    if row.is_empty() {
        fax_run(w, st, false, 0);
    }
    st.rows_1d += 1;
}

fn fax_2d(w: &mut BitsW, st: &mut FaxStats, row: &[bool], refr: &[bool]) {
    let n = row.len();
    let mut a0: i64 = -1;
    let mut black = false;
    loop {
        let colour_at = |r: &[bool], x: usize| if x < n { r[x] } else { !black };
        let a1 = fax_next(row, a0);
        // b1: the first change above, right of a0, whose colour is not a0's
        let mut b1 = fax_next(refr, a0);
        while b1 < n && colour_at(refr, b1) == black {
            b1 = fax_next(refr, b1 as i64);
        }
        let b2 = fax_next(refr, b1 as i64);
        if b2 < a1 {
            w.s("0001");
            st.pass += 1;
            a0 = b2 as i64;
        } else if (a1 as i64 - b1 as i64).abs() <= 3 {
            let d = a1 as i64 - b1 as i64;
            w.s(["0000010", "000010", "010", "1", "011", "000011", "0000011"][(d + 3) as usize]);
            st.vertical[(d + 3) as usize] += 1;
            a0 = a1 as i64;
            black = !black;
        } else {
            let a2 = fax_next(row, a1 as i64);
            w.s("001");
            st.horizontal += 1;
            fax_run(w, st, black, a1 - a0.max(0) as usize);
            fax_run(w, st, !black, a2 - a1);
            a0 = a2 as i64;
        }
        if a0 >= n as i64 {
            break;
        }
    }
    st.rows_2d += 1;
}

/// Codes bilevel rows (`true` black).
pub fn fax(rows: &[Vec<bool>], kind: FaxKind) -> FaxOut {
    let mut w = BitsW { out: Vec::new(), n: 0 };
    let mut st = FaxStats::default();
    let mut row_bits = Vec::new();
    let white = vec![false; rows.first().map_or(0, |r| r.len())];
    let eol = |w: &mut BitsW, st: &mut FaxStats, fill: bool| {
        if fill {
            while w.n % 8 != 4 {
                w.bit(false);
            }
        }
        w.s("000000000001");
        st.eol += 1;
    };
    for (i, row) in rows.iter().enumerate() {
        let refr = if i == 0 { &white } else { &rows[i - 1] };
        match kind {
            FaxKind::Mh => {
                row_bits.push(w.n);
                fax_1d(&mut w, &mut st, row);
                w.align();
            }
            FaxKind::G3 { k, eol: with_eol, fill, .. } => {
                let one_d = i.is_multiple_of(k);
                if with_eol || k > 1 {
                    eol(&mut w, &mut st, fill);
                    if k > 1 {
                        w.bit(one_d);
                    }
                }
                row_bits.push(w.n);
                if one_d {
                    fax_1d(&mut w, &mut st, row);
                } else {
                    fax_2d(&mut w, &mut st, row, refr);
                }
            }
            FaxKind::G4 { .. } => {
                row_bits.push(w.n);
                fax_2d(&mut w, &mut st, row, refr);
            }
        }
    }
    match kind {
        FaxKind::G3 { k, rtc: true, fill, .. } => {
            for _ in 0..6 {
                eol(&mut w, &mut st, fill);
                if k > 1 {
                    w.bit(true);
                }
            }
        }
        FaxKind::G4 { eofb: true } => {
            w.s("000000000001000000000001");
        }
        _ => {}
    }
    w.align();
    FaxOut { data: w.out, row_bits, stats: st }
}

/// Bilevel rows packed 1 bit per pixel from the high bit, each starting on a byte (`true` as 1).
pub fn pack_bilevel(rows: &[Vec<bool>]) -> Vec<u8> {
    let mut out = Vec::new();
    for r in rows {
        for c in r.chunks(8) {
            out.push(c.iter().enumerate().fold(0u8, |a, (i, &b)| a | ((b as u8) << (7 - i))));
        }
    }
    out
}

/// Text-like bilevel content: short strokes on white, in lines.
pub fn text_rows(w: usize, h: usize, rng: &mut Rng) -> Vec<Vec<bool>> {
    let mut rows = vec![vec![false; w]; h];
    let line = 24;
    for top in (4..h.saturating_sub(16)).step_by(line) {
        let mut x = 8 + (rng.next() % 16) as usize;
        while x + 12 < w.saturating_sub(8) {
            // a "glyph": a few strokes in a 10 x 14 box
            for _ in 0..3 + rng.next() % 3 {
                let (gx, gy) = ((rng.next() % 9) as usize, (rng.next() % 12) as usize);
                let (gw, gh) = (1 + (rng.next() % 3) as usize, 2 + (rng.next() % 6) as usize);
                for row in rows.iter_mut().skip(top + gy).take(gh.min(14 - gy)) {
                    row[x + gx..(x + gx + gw).min(x + 10)].fill(true);
                }
            }
            x += 11 + if rng.next().is_multiple_of(6) { 8 } else { 0 };
        }
    }
    rows
}
