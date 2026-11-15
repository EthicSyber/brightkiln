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
