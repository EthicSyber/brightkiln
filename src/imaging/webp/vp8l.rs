//! The VP8L lossless bitstream (RFC 9649, section 3): its header, an LSB-first bit reader, prefix codes, the
//! colour cache, LZ77 back-references and the entropy-coded images, including the transforms' data (undone in
//! [`super::transform`]).
//!
//! [`stream`] reads everything after the five-byte header given the image size, as ALPH chunks store alpha.

use super::transform::{Step, Transform};
use crate::compress::huffman::{canon, reverse};
use crate::imaging::tiff::soft;
use crate::imaging::{ImagingError, Limits};

/// The first byte of a VP8L stream.
const SIGNATURE: u8 = 0x2F;
/// Bits of a prefix code's root table (fewer when the longest code is shorter).
const ROOT: u32 = 8;
/// Literal values (of each channel).
const LITERALS: usize = 256;
/// Length prefix codes, after the literals in the green alphabet.
const LENGTH_CODES: u32 = 24;
/// Distance prefix codes.
const DISTANCE_CODES: usize = 40;
/// The order the code-length code's lengths come in.
pub(crate) const CL_ORDER: [usize; 19] = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
/// Marks a root-table entry that points to a subtable.
const SUB: u32 = 0x100;
/// The colour cache's hash multiplier.
pub(crate) const HASH: u32 = 0x1e35_a7bd;

/// The (x, y) offsets of the 120 short distance codes.
#[rustfmt::skip]
pub(crate) const PLANE: [(i8, i8); 120] = [
    (0, 1), (1, 0), (1, 1), (-1, 1), (0, 2), (2, 0), (1, 2),
    (-1, 2), (2, 1), (-2, 1), (2, 2), (-2, 2), (0, 3), (3, 0),
    (1, 3), (-1, 3), (3, 1), (-3, 1), (2, 3), (-2, 3), (3, 2),
    (-3, 2), (0, 4), (4, 0), (1, 4), (-1, 4), (4, 1), (-4, 1),
    (3, 3), (-3, 3), (2, 4), (-2, 4), (4, 2), (-4, 2), (0, 5),
    (3, 4), (-3, 4), (4, 3), (-4, 3), (5, 0), (1, 5), (-1, 5),
    (5, 1), (-5, 1), (2, 5), (-2, 5), (5, 2), (-5, 2), (4, 4),
    (-4, 4), (3, 5), (-3, 5), (5, 3), (-5, 3), (0, 6), (6, 0),
    (1, 6), (-1, 6), (6, 1), (-6, 1), (2, 6), (-2, 6), (6, 2),
    (-6, 2), (4, 5), (-4, 5), (5, 4), (-5, 4), (3, 6), (-3, 6),
    (6, 3), (-6, 3), (0, 7), (7, 0), (1, 7), (-1, 7), (5, 5),
    (-5, 5), (7, 1), (-7, 1), (4, 6), (-4, 6), (6, 4), (-6, 4),
    (2, 7), (-2, 7), (7, 2), (-7, 2), (3, 7), (-3, 7), (7, 3),
    (-7, 3), (5, 6), (-5, 6), (6, 5), (-6, 5), (8, 0), (4, 7),
    (-4, 7), (7, 4), (-7, 4), (8, 1), (8, 2), (6, 6), (-6, 6),
    (8, 3), (5, 7), (-5, 7), (7, 5), (-7, 5), (8, 4), (6, 7),
    (-6, 7), (7, 6), (-7, 6), (8, 5), (7, 7), (-7, 7), (8, 6),
    (8, 7),
];

/// A VP8L stream's header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Header {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// The alpha_is_used hint.
    pub(crate) alpha: bool,
}

/// The length of the header.
pub(crate) const HEADER: usize = 5;

/// Reads the header of the VP8L stream `data`, which starts at byte `at` of the file.
pub(crate) fn header(data: &[u8], at: u64) -> Result<Header, ImagingError> {
    if data.len() < HEADER {
        return Err(ImagingError::format("VP8L header ends early").at(at + data.len() as u64));
    }
    if data[0] != SIGNATURE {
        return Err(ImagingError::format(format!("VP8L signature byte is 0x{:02X}, not 0x2F", data[0])).at(at));
    }
    let v = u32::from_le_bytes([data[1], data[2], data[3], data[4]]);
    let version = v >> 29;
    if version != 0 {
        return Err(ImagingError::format(format!("VP8L version {version} is not 0")).at(at + 4));
    }
    Ok(Header { width: (v & 0x3FFF) + 1, height: ((v >> 14) & 0x3FFF) + 1, alpha: (v >> 28) & 1 == 1 })
}

/// An LSB-first bit reader with a 64-bit window. Past the end it reads zeros; [`Bits::past_end`] tells when bits
/// that are not there have been used.
pub(crate) struct Bits<'a> {
    data: &'a [u8],
    /// The next byte to load (it may go past the end: those bytes are zeros).
    pos: usize,
    /// The window; bits above `nbits` are zero or the true next bits.
    buf: u64,
    nbits: u32,
    /// Where `data` starts in the file.
    at: u64,
    /// Whether the window has reached the last 8 bytes (only then can bits run out).
    tail: bool,
}

impl<'a> Bits<'a> {
    pub(crate) fn new(data: &'a [u8], at: u64) -> Bits<'a> {
        let mut b = Bits { data, pos: 0, buf: 0, nbits: 0, at, tail: false };
        b.refill();
        b
    }

    /// Makes at least 56 bits available.
    #[inline(always)]
    fn refill(&mut self) {
        if self.nbits < 56 {
            if let Some(w) = self.data.get(self.pos..self.pos + 8) {
                let w = u64::from_le_bytes([w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7]]);
                self.buf |= w << self.nbits;
                self.pos += (63 - self.nbits as usize) >> 3;
                self.nbits |= 56;
            } else {
                self.refill_slow();
            }
        }
    }

    #[cold]
    fn refill_slow(&mut self) {
        self.tail = true;
        while self.nbits <= 56 {
            let b = self.data.get(self.pos).copied().unwrap_or(0);
            self.buf |= (b as u64) << self.nbits;
            self.pos += 1;
            self.nbits += 8;
        }
    }

    /// Makes at least `n` bits available.
    #[inline(always)]
    fn ensure(&mut self, n: u32) {
        if self.nbits < n {
            self.refill();
        }
    }

    #[inline(always)]
    fn skip(&mut self, n: u32) {
        self.buf >>= n;
        self.nbits -= n;
    }

    /// Reads `n` (at most 32) bits.
    #[inline(always)]
    pub(crate) fn read(&mut self, n: u32) -> u32 {
        self.ensure(n);
        let v = (self.buf & ((1u64 << n) - 1)) as u32;
        self.skip(n);
        v
    }

    /// Bits used so far.
    fn used(&self) -> u64 {
        self.pos as u64 * 8 - self.nbits as u64
    }

    /// Whether more bits were used than the data holds.
    #[inline(always)]
    pub(crate) fn past_end(&self) -> bool {
        self.tail && self.pos > self.data.len() && self.used() > self.data.len() as u64 * 8
    }

    /// The byte in the file being read.
    pub(crate) fn offset(&self) -> u64 {
        self.at + (self.used() / 8).min(self.data.len() as u64)
    }

    fn err(&self, msg: impl Into<String>) -> ImagingError {
        ImagingError::format(msg).at(self.offset())
    }

    fn ends_early(&self) -> ImagingError {
        ImagingError::format("VP8L data ends early").at(self.at + self.data.len() as u64)
    }
}

/// One prefix code: where its table starts in the arena, the mask of its root index (0 for a single-symbol code,
/// which takes no bits) and its longest code length (0 for a single symbol).
#[derive(Clone, Copy, Debug, Default)]
struct Code {
    off: u32,
    mask: u32,
    max: u32,
}

/// Bits a packed literal table is indexed by.
const PACKED_BITS: u32 = 6;
/// A packed-table entry's bit count when the window does not start with a literal.
const NOT_LITERAL: u32 = 0x100;

/// The five prefix codes of a group, with the literal's red, blue and alpha when those three codes have one symbol
/// each.
#[derive(Clone, Copy, Debug, Default)]
struct Group {
    green: Code,
    red: Code,
    blue: Code,
    alpha: Code,
    dist: Code,
    /// Whether red, blue and alpha take no bits; `arb` then holds them.
    trivial: bool,
    arb: u32,
    /// Whether every code of the group fits its root table (no subtables).
    root: bool,
    /// Whether `Codes::packed[poff..poff + 64]` gives each literal pixel of the next 6 bits whole.
    packed: bool,
    poff: u32,
}

/// Crate-private hooks for the decoder's fast-path tests: path counters and a switch to the slow paths. They exist
/// only in test builds; elsewhere they are no-ops.
#[cfg(test)]
pub(crate) mod fast {
    use std::cell::Cell;

    /// Literals read from a packed table.
    pub(crate) const PACKED: usize = 0;
    /// Literals of groups whose codes are all root-only.
    pub(crate) const ROOT: usize = 1;
    /// Literals read the general way.
    pub(crate) const GENERAL: usize = 2;

    thread_local! {
        static SLOW: Cell<bool> = const { Cell::new(false) };
        static HITS: [Cell<u64>; 3] = const { [Cell::new(0), Cell::new(0), Cell::new(0)] };
    }

    /// Whether the fast paths are off.
    pub(crate) fn slow() -> bool {
        SLOW.with(|s| s.get())
    }

    /// Turns the fast paths off (`true`) or on.
    pub(crate) fn set_slow(v: bool) {
        SLOW.with(|s| s.set(v));
    }

    pub(crate) fn hit(i: usize) {
        HITS.with(|h| h[i].set(h[i].get() + 1));
    }

    /// The counters, then zeroes them.
    pub(crate) fn take() -> [u64; 3] {
        HITS.with(|h| [h[0].replace(0), h[1].replace(0), h[2].replace(0)])
    }
}

#[cfg(not(test))]
pub(crate) mod fast {
    pub(crate) const PACKED: usize = 0;
    pub(crate) const ROOT: usize = 1;
    pub(crate) const GENERAL: usize = 2;

    #[inline(always)]
    pub(crate) fn slow() -> bool {
        false
    }

    #[inline(always)]
    pub(crate) fn hit(_: usize) {}
}

/// Every table of every prefix code, in one arena. Entries: a leaf is `symbol << 16 | length`; a root entry
/// pointing to a subtable is `offset << 16 | SUB | subtable bits` (the offset from the table's start).
struct Tables {
    t: Vec<u32>,
    /// The most entries allowed.
    limit: usize,
}

impl Tables {
    fn new(limit: usize) -> Tables {
        Tables { t: Vec::new(), limit }
    }

    fn grow(&mut self, n: usize, at: u64) -> Result<usize, ImagingError> {
        let off = self.t.len();
        let over = || ImagingError::limit("VP8L prefix codes need more memory than the limits allow").at(at);
        if off + n > self.limit {
            return Err(over());
        }
        self.t.try_reserve(n).map_err(|_| over())?;
        self.t.resize(off + n, 0);
        Ok(off)
    }

    /// Builds the table for `lens` (VP8L codes are complete, or have exactly one symbol, which takes no bits).
    fn build(&mut self, lens: &[u8], at: u64) -> Result<Code, ImagingError> {
        let c = canon(lens);
        let n: u32 = c.count.iter().sum();
        if n == 0 {
            return Err(ImagingError::format("VP8L prefix code has no symbols").at(at));
        }
        if n == 1 {
            let sym = lens.iter().position(|&l| l != 0).unwrap_or(0) as u32;
            let off = self.grow(1, at)?;
            self.t[off] = sym << 16;
            return Ok(Code { off: off as u32, mask: 0, max: 0 });
        }
        if c.left != 0 {
            let what = if c.left < 0 { "over-subscribed" } else { "incomplete" };
            return Err(ImagingError::format(format!("VP8L prefix code is {what}")).at(at));
        }
        let root = ROOT.min(c.max_len);
        let rmask = (1u32 << root) - 1;
        // how deep the subtable under each root index must be
        let mut sub = [0u8; 1 << ROOT];
        let mut codes = c.next;
        for &l in lens {
            let l = l as u32;
            if l > root {
                let p = (reverse(codes[l as usize], l) & rmask) as usize;
                sub[p] = sub[p].max((l - root) as u8);
            }
            if l > 0 {
                codes[l as usize] += 1;
            }
        }
        let mut subs = [0u32; 1 << ROOT];
        let mut size = 1usize << root;
        for (s, &d) in subs.iter_mut().zip(&sub).take(1 << root) {
            if d > 0 {
                *s = size as u32;
                size += 1 << d;
            }
        }
        if size >= 1 << 16 {
            return Err(ImagingError::format("VP8L prefix code table is too large").at(at));
        }
        let off = self.grow(size, at)?;
        let t = &mut self.t[off..off + size];
        for ((e, &d), &s) in t.iter_mut().zip(&sub).zip(&subs).take(1 << root) {
            if d > 0 {
                *e = (s << 16) | SUB | d as u32;
            }
        }
        let mut codes = c.next;
        for (sym, &l) in lens.iter().enumerate() {
            let l = l as u32;
            if l == 0 {
                continue;
            }
            let rev = reverse(codes[l as usize], l);
            codes[l as usize] += 1;
            let leaf = ((sym as u32) << 16) | l;
            if l <= root {
                let mut i = rev as usize;
                while i < 1 << root {
                    t[i] = leaf;
                    i += 1 << l;
                }
            } else {
                let p = (rev & rmask) as usize;
                let (base, sb) = (subs[p] as usize, sub[p] as u32);
                let mut j = (rev >> root) as usize;
                while j < 1 << sb {
                    t[base + j] = leaf;
                    j += 1 << (l - root);
                }
            }
        }
        Ok(Code { off: off as u32, mask: rmask, max: c.max_len })
    }
}

/// The leaf of `c` the bits `bits` start with (`symbol << 16 | length`). With `ROOT_ONLY`, `c` must have no
/// subtables.
#[inline(always)]
fn leaf<const ROOT_ONLY: bool>(t: &[u32], c: Code, bits: u32) -> u32 {
    let mut e = t[(c.off + (bits & c.mask)) as usize];
    if !ROOT_ONLY && e & SUB != 0 {
        e = t[(c.off + (e >> 16) + ((bits >> ROOT) & ((1 << (e & 0xF)) - 1))) as usize];
    }
    e
}

/// Reads one symbol of `c` (at least 15 bits must be available). With `ROOT_ONLY`, `c` must have no subtables.
#[inline(always)]
fn sym<const ROOT_ONLY: bool>(br: &mut Bits, t: &[u32], c: Code) -> u32 {
    let e = leaf::<ROOT_ONLY>(t, c, br.buf as u32);
    br.skip(e & 0xFF);
    e >> 16
}

/// The packed literal table of group `g` (whose green literals and red, blue and alpha codes take at most
/// [`PACKED_BITS`] bits together): for each value of the next 6 bits, the ARGB literal pixel they start with and
/// its bit count, or [`NOT_LITERAL`] when they don't start with a literal. Each entry is what the general path
/// reads from those bits, by construction.
fn pack(t: &[u32], g: &Group, out: &mut Vec<(u32, u32)>) {
    for v in 0..1u32 << PACKED_BITS {
        let e = leaf::<false>(t, g.green, v);
        let (gs, mut n) = (e >> 16, e & 0xFF);
        if gs >= LITERALS as u32 || n > PACKED_BITS {
            out.push((0, NOT_LITERAL));
            continue;
        }
        let mut ch = |c: Code| {
            let e = leaf::<false>(t, c, v >> n);
            n += e & 0xFF;
            e >> 16
        };
        let r = ch(g.red);
        let b = ch(g.blue);
        let a = ch(g.alpha);
        if n > PACKED_BITS {
            out.push((0, NOT_LITERAL));
        } else {
            out.push(((a << 24) | (r << 16) | (gs << 8) | b, n));
        }
    }
}

/// The value of a length or distance prefix symbol, reading its extra bits.
#[inline(always)]
fn prefix_value(br: &mut Bits, s: u32) -> u32 {
    if s < 4 {
        return s + 1;
    }
    let extra = (s - 2) >> 1;
    let offset = (2 + (s & 1)) << extra;
    offset + br.read(extra) + 1
}

/// The distance of distance code `code` (from 1) in an image `w` pixels wide.
#[inline(always)]
fn plane_distance(code: u32, w: usize) -> usize {
    if code as usize > PLANE.len() {
        return code as usize - PLANE.len();
    }
    let (dx, dy) = PLANE[code as usize - 1];
    (dy as i64 * w as i64 + dx as i64).max(1) as usize
}

/// The meta prefix-code image: the group of each block.
struct Meta {
    bits: u32,
    /// Blocks per row.
    w: usize,
    /// The group (an index into the used groups) of each block.
    map: Vec<u32>,
}

/// The prefix codes of one entropy-coded image.
struct Codes {
    groups: Vec<Group>,
    meta: Option<Meta>,
    /// The packed literal tables of the groups that have one, 64 entries each.
    packed: Vec<(u32, u32)>,
}

/// The decoder's state while reading one stream.
struct Dec<'a, 'b> {
    br: Bits<'a>,
    tables: Tables,
    /// Scratch space for the code-length code.
    cl: Tables,
    lens: Vec<u8>,
    limits: &'b Limits,
    strict: bool,
    warnings: &'b mut Vec<ImagingError>,
}

/// A decoded VP8L image before its transforms are undone.
pub(crate) struct Image {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// The entropy-coded pixels, `xsize` per row (fewer than `width` when colour indexing packs them).
    pub(crate) px: Vec<u32>,
    pub(crate) xsize: u32,
    /// The transforms in stream order.
    pub(crate) steps: Vec<Step>,
    /// Rows decoded in full (all of them unless the data was damaged).
    pub(crate) rows: u32,
    /// The damage that stopped decoding, if any.
    pub(crate) damage: Option<ImagingError>,
}

/// Allocates `n` zero pixels.
fn alloc_px(n: usize, at: u64) -> Result<Vec<u32>, ImagingError> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| ImagingError::limit("not enough memory for the image").at(at))?;
    v.resize(n, 0);
    Ok(v)
}

/// Decodes the stream `data` after its header: `data` starts at byte `at` of the file and holds a
/// `width` x `height` image. Damage in the main image's pixels is returned in [`Image::damage`] with the rows
/// before it; damage anywhere before them is an error.
pub(crate) fn stream(
    data: &[u8],
    at: u64,
    width: u32,
    height: u32,
    limits: &Limits,
    strict: bool,
    warnings: &mut Vec<ImagingError>,
) -> Result<Image, ImagingError> {
    let limit = (limits.max_chunk as usize / 4).max(1 << 16);
    let mut d = Dec {
        br: Bits::new(data, at),
        tables: Tables::new(limit),
        cl: Tables::new(1 << 8),
        lens: Vec::new(),
        limits,
        strict,
        warnings,
    };
    let mut steps = Vec::new();
    let mut xsize = width;
    let mut seen = [false; 4];
    while d.br.read(1) == 1 {
        let tat = d.br.offset();
        let kind = d.br.read(2) as usize;
        if seen[kind] {
            return Err(ImagingError::format("VP8L transform is used twice").at(tat));
        }
        seen[kind] = true;
        let t = match kind {
            0 | 1 => {
                let bits = d.br.read(3) + 2;
                let bw = xsize.div_ceil(1 << bits);
                let bh = height.div_ceil(1 << bits);
                let sub = d.image(bw, bh)?;
                if kind == 0 {
                    let modes: Vec<u8> = sub.iter().map(|p| ((p >> 8) & 0xF) as u8).collect();
                    if modes.iter().any(|&m| m > 13) {
                        let e = ImagingError::format("VP8L predictor mode 14 or 15 is not defined (black is used)");
                        soft(d.strict, d.warnings, e.at(tat))?;
                    }
                    Transform::Predictor { bits, bw, modes }
                } else {
                    Transform::Color { bits, bw, mult: sub }
                }
            }
            2 => Transform::SubtractGreen,
            _ => {
                let size = d.br.read(8) + 1;
                let wbits = match size {
                    0..=2 => 3,
                    3..=4 => 2,
                    5..=16 => 1,
                    _ => 0,
                };
                let mut table = d.image(size, 1)?;
                for i in 1..table.len() {
                    table[i] = super::transform::add(table[i], table[i - 1]);
                }
                table.resize(1 << (8 >> wbits), 0);
                Transform::Indexing { wbits, size, table }
            }
        };
        steps.push(Step { t, xsize });
        if let Some(Step { t: Transform::Indexing { wbits, .. }, .. }) = steps.last() {
            xsize = xsize.div_ceil(1 << wbits);
        }
    }
    let cache_bits = d.cache_bits()?;
    let codes = d.codes(xsize, height, cache_bits, true)?;
    let mut px = alloc_px(xsize as usize * height as usize, d.br.offset())?;
    let (rows, damage) = match pixels(&mut d.br, &d.tables.t, &mut px, xsize as usize, &codes, cache_bits) {
        Ok(()) => (height, None),
        Err((p, e)) => ((p / xsize as usize) as u32, Some(e)),
    };
    Ok(Image { width, height, px, xsize, steps, rows, damage })
}

impl Dec<'_, '_> {
    fn cache_bits(&mut self) -> Result<u32, ImagingError> {
        if self.br.read(1) == 0 {
            return Ok(0);
        }
        let at = self.br.offset();
        let b = self.br.read(4);
        if !(1..=11).contains(&b) {
            return Err(ImagingError::format(format!("VP8L colour cache size of {b} bits is not 1 to 11")).at(at));
        }
        Ok(b)
    }

    /// Decodes a sub-image (transform data, the colour table or the meta prefix image) of `w` x `h` pixels.
    fn image(&mut self, w: u32, h: u32) -> Result<Vec<u32>, ImagingError> {
        let at = self.br.offset();
        self.limits.check(w as u64, h as u64).map_err(|e| e.at(at))?;
        let mark = self.tables.t.len();
        let cache_bits = self.cache_bits()?;
        let codes = self.codes(w, h, cache_bits, false)?;
        let mut px = alloc_px(w as usize * h as usize, at)?;
        let r = pixels(&mut self.br, &self.tables.t, &mut px, w as usize, &codes, cache_bits);
        self.tables.t.truncate(mark);
        r.map_err(|(_, e)| e)?;
        Ok(px)
    }

    /// Reads an image's prefix codes (with the meta prefix image when `main`).
    fn codes(&mut self, w: u32, h: u32, cache_bits: u32, main: bool) -> Result<Codes, ImagingError> {
        let mut meta = None;
        let mut used: Vec<bool> = vec![true];
        if main && self.br.read(1) == 1 {
            let bits = self.br.read(3) + 2;
            let (mw, mh) = (w.div_ceil(1 << bits), h.div_ceil(1 << bits));
            let mut map = self.image(mw, mh)?;
            let mut n = 0usize;
            for v in map.iter_mut() {
                *v = (*v >> 8) & 0xFFFF;
                n = n.max(*v as usize + 1);
            }
            used = vec![false; n];
            for &v in &map {
                used[v as usize] = true;
            }
            // number the used groups in order
            let mut index = vec![0u32; n];
            let mut k = 0;
            for (i, u) in index.iter_mut().zip(&used) {
                *i = k;
                k += *u as u32;
            }
            for v in map.iter_mut() {
                *v = index[*v as usize];
            }
            meta = Some(Meta { bits, w: mw as usize, map });
        }
        let mut groups = Vec::new();
        groups.try_reserve_exact(used.iter().filter(|&&u| u).count()).map_err(|_| {
            ImagingError::limit("VP8L prefix codes need more memory than the limits allow").at(self.br.offset())
        })?;
        let mut packed = Vec::new();
        // packed tables are an optimisation: within this budget (as many words as the tables may hold), and left
        // out past it
        let budget = self.tables.limit;
        for &u in &used {
            let mark = self.tables.t.len();
            let (mut g, lit_max) = self.group(cache_bits)?;
            if u {
                let fits = lit_max + g.red.max + g.blue.max + g.alpha.max <= PACKED_BITS;
                let room =
                    (packed.len() + (1 << PACKED_BITS)) * 2 <= budget && packed.try_reserve(1 << PACKED_BITS).is_ok();
                if !g.trivial && fits && room && !fast::slow() {
                    g.packed = true;
                    g.poff = packed.len() as u32;
                    pack(&self.tables.t, &g, &mut packed);
                }
                if fast::slow() {
                    g.root = false;
                }
                groups.push(g);
            } else {
                // an unused group must still be valid, but its tables are not kept
                self.tables.t.truncate(mark);
            }
        }
        Ok(Codes { groups, meta, packed })
    }

    /// Reads a group's five codes; also returns the longest code length of the green literals.
    fn group(&mut self, cache_bits: u32) -> Result<(Group, u32), ImagingError> {
        let cache = if cache_bits > 0 { 1usize << cache_bits } else { 0 };
        let green = self.code(LITERALS + LENGTH_CODES as usize + cache)?;
        let lit_max = self.lens[..LITERALS].iter().copied().max().unwrap_or(0) as u32;
        // a single-symbol code takes no bits
        let lit_max = if green.max == 0 { 0 } else { lit_max };
        let red = self.code(LITERALS)?;
        let blue = self.code(LITERALS)?;
        let alpha = self.code(LITERALS)?;
        let dist = self.code(DISTANCE_CODES)?;
        let trivial = red.mask == 0 && blue.mask == 0 && alpha.mask == 0;
        let arb = if trivial {
            let t = &self.tables.t;
            let s = |c: Code| t[c.off as usize] >> 16;
            (s(alpha) << 24) | (s(red) << 16) | s(blue)
        } else {
            0
        };
        let root = [green, red, blue, alpha, dist].iter().all(|c| c.max <= ROOT);
        Ok((Group { green, red, blue, alpha, dist, trivial, arb, root, packed: false, poff: 0 }, lit_max))
    }

    /// Reads one prefix code over `alphabet` symbols and builds its table.
    fn code(&mut self, alphabet: usize) -> Result<Code, ImagingError> {
        let at = self.br.offset();
        let br = &mut self.br;
        let lens = &mut self.lens;
        lens.clear();
        lens.resize(alphabet, 0);
        if br.read(1) == 1 {
            // simple: one or two symbols (those beyond the alphabet are dropped, as libwebp does)
            let two = br.read(1) == 1;
            let first8 = br.read(1) == 1;
            let s0 = br.read(if first8 { 8 } else { 1 }) as usize;
            if let Some(l) = lens.get_mut(s0) {
                *l = 1;
            }
            if two {
                let s1 = br.read(8) as usize;
                if let Some(l) = lens.get_mut(s1) {
                    *l = 1;
                }
            }
        } else {
            let n = br.read(4) as usize + 4;
            let mut cl = [0u8; 19];
            for &i in &CL_ORDER[..n] {
                cl[i] = br.read(3) as u8;
            }
            self.cl.t.clear();
            let clc = self.cl.build(&cl, at)?;
            let mut max = alphabet;
            if br.read(1) == 1 {
                let nb = 2 + 2 * br.read(3);
                let m = 2 + br.read(nb) as usize;
                if m > alphabet {
                    return Err(br.err("VP8L code length count is larger than the alphabet"));
                }
                max = m;
            }
            let mut prev = 8u8;
            let mut s = 0;
            while s < alphabet && max > 0 {
                max -= 1;
                br.ensure(7);
                let v = sym::<false>(br, &self.cl.t, clc);
                if v < 16 {
                    lens[s] = v as u8;
                    s += 1;
                    if v != 0 {
                        prev = v as u8;
                    }
                } else {
                    let (extra, base) = [(2, 3), (3, 3), (7, 11)][v as usize - 16];
                    let rep = br.read(extra) as usize + base;
                    if s + rep > alphabet {
                        return Err(br.err("VP8L code length repeat runs past the alphabet"));
                    }
                    lens[s..s + rep].fill(if v == 16 { prev } else { 0 });
                    s += rep;
                }
                if br.past_end() {
                    return Err(br.ends_early());
                }
            }
        }
        if br.past_end() {
            return Err(br.ends_early());
        }
        self.tables.build(&self.lens, at)
    }
}

/// Decodes the pixels of an entropy-coded image `w` pixels wide into `out`. On damage, returns the pixel where it
/// was found (every pixel before it is decoded) and the error.
fn pixels(
    br: &mut Bits,
    t: &[u32],
    out: &mut [u32],
    w: usize,
    codes: &Codes,
    cache_bits: u32,
) -> Result<(), (usize, ImagingError)> {
    let total = out.len();
    // the cache at its largest size (11 bits), so masked indices need no bounds checks
    let mut cache = vec![0u32; 1 << 11].into_boxed_slice();
    let cache: &mut [u32; 1 << 11] = (&mut cache[..]).try_into().expect("2048 entries");
    let csize = if cache_bits > 0 { 1usize << cache_bits } else { 0 };
    let shift = 32 - cache_bits;
    let slot = |px: u32| (px.wrapping_mul(HASH) >> shift) as usize & ((1 << 11) - 1);
    let groups = &codes.groups[..];
    let (mbits, mw, map, mmask) = match &codes.meta {
        Some(m) => (m.bits, m.w, &m.map[..], (1usize << m.bits) - 1),
        None => (0, 0, &[][..], usize::MAX),
    };
    let group_at = |x: usize, y: usize| -> Group {
        if map.is_empty() {
            groups[0]
        } else {
            groups[map[(y >> mbits) * mw + (x >> mbits)] as usize]
        }
    };
    let packed = &codes.packed[..];
    let (mut p, mut x, mut y) = (0usize, 0usize, 0usize);
    let mut g = group_at(0, 0);
    'next: while p < total {
        if x & mmask == 0 {
            g = group_at(x, y);
        }
        let start = p;
        br.refill();
        // a literal or colour-cache pixel ends the block with the pixel; back-references go on to the next one
        let px = 'pixel: {
            if g.packed {
                let (v, n) = packed[g.poff as usize + (br.buf as usize & ((1 << PACKED_BITS) - 1))];
                if n != NOT_LITERAL {
                    fast::hit(fast::PACKED);
                    br.skip(n);
                    break 'pixel v;
                }
            }
            let code = if g.root { sym::<true>(br, t, g.green) } else { sym::<false>(br, t, g.green) };
            if code < LITERALS as u32 {
                if g.trivial {
                    break 'pixel g.arb | (code << 8);
                }
                if g.root {
                    // four codes of at most 8 bits fit the 56 bits a refill leaves
                    fast::hit(fast::ROOT);
                    let r = sym::<true>(br, t, g.red);
                    let b = sym::<true>(br, t, g.blue);
                    let a = sym::<true>(br, t, g.alpha);
                    break 'pixel (a << 24) | (r << 16) | (code << 8) | b;
                }
                fast::hit(fast::GENERAL);
                let r = sym::<false>(br, t, g.red);
                let b = sym::<false>(br, t, g.blue);
                br.ensure(15);
                let a = sym::<false>(br, t, g.alpha);
                break 'pixel (a << 24) | (r << 16) | (code << 8) | b;
            }
            if code >= LITERALS as u32 + LENGTH_CODES {
                let key = (code - LITERALS as u32 - LENGTH_CODES) as usize;
                if key >= csize {
                    return Err((start, br.err("VP8L colour cache code is out of range")));
                }
                break 'pixel cache[key & ((1 << 11) - 1)];
            }
            let len = prefix_value(br, code - LITERALS as u32) as usize;
            br.ensure(15);
            let dsym = if g.root { sym::<true>(br, t, g.dist) } else { sym::<false>(br, t, g.dist) };
            let dcode = prefix_value(br, dsym);
            let dist = plane_distance(dcode, w);
            if br.past_end() {
                return Err((start, br.ends_early()));
            }
            if dist > p {
                return Err((start, br.err("VP8L back-reference reaches before the first pixel")));
            }
            if len > total - p {
                return Err((start, br.err("VP8L back-reference runs past the last pixel")));
            }
            copy(out, p, dist, len);
            if cache_bits > 0 {
                for &px in &out[p..p + len] {
                    cache[slot(px)] = px;
                }
            }
            p += len;
            x += len;
            if x >= w {
                y += x / w;
                x %= w;
            }
            if p < total && x & mmask != 0 {
                g = group_at(x, y);
            }
            if br.past_end() {
                return Err((start, br.ends_early()));
            }
            continue 'next;
        };
        out[p] = px;
        if cache_bits > 0 {
            cache[slot(px)] = px;
        }
        p += 1;
        x += 1;
        if x == w {
            x = 0;
            y += 1;
        }
        if br.past_end() {
            return Err((start, br.ends_early()));
        }
    }
    Ok(())
}

/// Copies `len` pixels from `dist` back to `p` (the spans may overlap: the copy repeats them).
#[inline(always)]
fn copy(out: &mut [u32], p: usize, dist: usize, len: usize) {
    let end = p + len;
    if dist == 1 {
        let v = out[p - 1];
        out[p..end].fill(v);
        return;
    }
    if dist >= len {
        out.copy_within(p - dist..p - dist + len, p);
        return;
    }
    if len <= 16 {
        // short overlapping copies element by element (forwards, so the span repeats)
        let s = &mut out[p - dist..end];
        for k in 0..len {
            s[dist + k] = s[k];
        }
        return;
    }
    let src = p - dist;
    let mut q = p;
    while q < end {
        // the span from `src` to `q` repeats with period `dist`, so it can be copied whole
        let n = (q - src).min(end - q);
        out.copy_within(src..src + n, q);
        q += n;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::webp::webp_fix::{self as fix, put_lengths, BitW, Stats};

    /// One step of a hand-written stream: a literal pixel, or a back-reference by length prefix symbol and its
    /// extra bits, at distance 1 (distance symbol 1).
    enum Op {
        Lit(u32),
        Back(u32, u32),
    }

    /// Lengths over `n` symbols: `(symbol, length)` pairs, the rest 0.
    fn lens(n: usize, set: &[(std::ops::Range<usize>, u8)]) -> Vec<u8> {
        let mut l = vec![0u8; n];
        for (r, v) in set {
            l[r.clone()].fill(*v);
        }
        l
    }

    /// A stream after its header (no transforms, no cache, one group with the codes `codes`) and its pixels.
    fn build(w: usize, codes: [Vec<u8>; 5], ops: &[Op]) -> (Vec<u8>, Vec<u32>) {
        let mut bw = BitW::default();
        bw.put(0, 3);
        for c in &codes {
            put_lengths(&mut bw, c, false, &mut Stats::default());
        }
        let [g, r, b, a, d] = codes.map(fix::Code::new);
        let mut px = Vec::new();
        for op in ops {
            match *op {
                Op::Lit(v) => {
                    g.put(&mut bw, ((v >> 8) & 0xFF) as usize);
                    r.put(&mut bw, ((v >> 16) & 0xFF) as usize);
                    b.put(&mut bw, (v & 0xFF) as usize);
                    a.put(&mut bw, (v >> 24) as usize);
                    px.push(v);
                }
                Op::Back(s, extra) => {
                    g.put(&mut bw, 256 + s as usize);
                    let len = if s < 4 {
                        s + 1
                    } else {
                        let e = (s - 2) >> 1;
                        bw.put(extra, e);
                        ((2 + (s & 1)) << e) + extra + 1
                    };
                    d.put(&mut bw, 1);
                    let last = *px.last().unwrap();
                    px.extend(std::iter::repeat_n(last, len as usize));
                }
            }
        }
        assert!(px.len().is_multiple_of(w));
        (bw.finish(), px)
    }

    /// Decodes `data` with the fast paths, then without: both must give `want`. Returns the fast run's counters.
    fn both(data: &[u8], w: usize, want: &[u32]) -> [u64; 3] {
        let h = want.len() / w;
        let run = |slow: bool| {
            fast::set_slow(slow);
            fast::take();
            let img = stream(data, 0, w as u32, h as u32, &Limits::default(), true, &mut Vec::new()).unwrap();
            fast::set_slow(false);
            assert!(img.damage.is_none());
            (img.px, fast::take())
        };
        let (fpx, fc) = run(false);
        let (spx, sc) = run(true);
        assert_eq!(fpx, want);
        assert_eq!(spx, want);
        assert_eq!(sc[fast::PACKED] + sc[fast::ROOT], 0, "slow run took a fast path");
        fc
    }

    /// Literals drawn from the given channel values, with back-references between them, `n` pixels in all.
    fn ops(n: usize, g: &[u32], r: &[u32], b: &[u32], a: &[u32], backs: &[(u32, u32)], seed: u64) -> Vec<Op> {
        let mut rng = fix::Rng(seed);
        let mut v = Vec::new();
        let mut left = n;
        let pick = |rng: &mut fix::Rng, s: &[u32]| s[rng.below(s.len() as u32) as usize];
        while left > 0 {
            let back = backs[rng.below(backs.len() as u32) as usize];
            let blen = if back.0 < 4 { back.0 + 1 } else { ((2 + (back.0 & 1)) << ((back.0 - 2) >> 1)) + back.1 + 1 };
            if !v.is_empty() && rng.below(4) == 0 && blen as usize <= left {
                v.push(Op::Back(back.0, back.1));
                left -= blen as usize;
            } else {
                let p = (pick(&mut rng, a) << 24)
                    | (pick(&mut rng, r) << 16)
                    | (pick(&mut rng, g) << 8)
                    | pick(&mut rng, b);
                v.push(Op::Lit(p));
                left -= 1;
            }
        }
        v
    }

    const GREEN: usize = 256 + 24;

    #[test]
    fn packed_at_the_limit() {
        // green literals of 3 bits and length codes of 3 and 7 bits; red, blue and alpha of 1 bit: 6 bits in all
        let codes = [
            lens(GREEN, &[(0..6, 3), (256..257, 3), (257..273, 7)]),
            lens(256, &[(10..11, 1), (200..201, 1)]),
            lens(256, &[(3..5, 1)]),
            lens(256, &[(0..1, 1), (255..256, 1)]),
            lens(40, &[(1..2, 1)]),
        ];
        let ops = ops(32 * 9, &[0, 1, 2, 3, 4, 5], &[10, 200], &[3, 4], &[0, 255], &[(0, 0), (4, 1), (4, 0)], 1);
        let (data, want) = build(32, codes, &ops);
        let c = both(&data, 32, &want);
        assert!(c[fast::PACKED] > 0 && c[fast::GENERAL] == 0 && c[fast::ROOT] == 0, "{c:?}");
    }

    #[test]
    fn one_bit_over_the_limit_is_not_packed() {
        // as above with alpha of 2 bits: 7 bits, root-only
        let codes = [
            lens(GREEN, &[(0..6, 3), (256..257, 3), (257..273, 7)]),
            lens(256, &[(10..11, 1), (200..201, 1)]),
            lens(256, &[(3..5, 1)]),
            lens(256, &[(0..2, 2), (254..256, 2)]),
            lens(40, &[(1..2, 1)]),
        ];
        let ops = ops(32 * 9, &[0, 5], &[10, 200], &[3, 4], &[0, 1, 254, 255], &[(0, 0), (4, 1)], 2);
        let (data, want) = build(32, codes, &ops);
        let c = both(&data, 32, &want);
        assert!(c[fast::PACKED] == 0 && c[fast::ROOT] > 0 && c[fast::GENERAL] == 0, "{c:?}");
    }

    #[test]
    fn single_symbol_code_in_a_packed_group() {
        // red has one symbol (no bits); green literals of 4 bits, blue and alpha of 1
        let codes = [
            lens(GREEN, &[(0..15, 4), (256..257, 4)]),
            lens(256, &[(77..78, 1)]),
            lens(256, &[(3..5, 1)]),
            lens(256, &[(0..1, 1), (255..256, 1)]),
            lens(40, &[(1..2, 1)]),
        ];
        let g: Vec<u32> = (0..15).collect();
        let ops = ops(17 * 11, &g, &[77], &[3, 4], &[0, 255], &[(0, 0)], 3);
        let (data, want) = build(17, codes, &ops);
        let c = both(&data, 17, &want);
        assert!(c[fast::PACKED] > 0 && c[fast::GENERAL] == 0, "{c:?}");
    }

    #[test]
    fn codes_of_exactly_root_bits_are_root_only() {
        let all8 = |n: usize| lens(n, &[(0..256, 8)]);
        let codes = [all8(GREEN), all8(256), all8(256), all8(256), lens(40, &[(1..2, 1)])];
        let v: Vec<u32> = (0..256).collect();
        let ops = ops(64 * 8, &v, &v, &v, &v, &[(0, 0)], 4)
            .into_iter()
            .filter(|o| matches!(o, Op::Lit(_)))
            .collect::<Vec<_>>();
        let n = ops.len() / 64 * 64;
        let (data, want) = build(64, codes, &ops[..n]);
        let c = both(&data, 64, &want);
        assert!(c[fast::ROOT] > 0 && c[fast::PACKED] == 0 && c[fast::GENERAL] == 0, "{c:?}");
    }

    #[test]
    fn codes_one_bit_past_root_take_the_general_path() {
        // green literal 255 and length code 0 of 9 bits
        let codes = [
            lens(GREEN, &[(0..255, 8), (255..257, 9)]),
            lens(256, &[(0..256, 8)]),
            lens(256, &[(0..256, 8)]),
            lens(256, &[(0..256, 8)]),
            lens(40, &[(1..2, 1)]),
        ];
        let v: Vec<u32> = (0..256).collect();
        let ops = ops(64 * 8, &[0, 254, 255], &v, &v, &v, &[(0, 0)], 5);
        let (data, want) = build(64, codes, &ops);
        let c = both(&data, 64, &want);
        assert!(c[fast::GENERAL] > 0 && c[fast::ROOT] == 0 && c[fast::PACKED] == 0, "{c:?}");
    }

    /// Whole streams from the test writer (transforms, cache, meta groups, codes up to 15 bits): fast and slow
    /// decodes agree.
    #[test]
    fn writer_streams_decode_the_same_both_ways() {
        let mut seen = [0u64; 3];
        for (i, (img, groups, cache)) in [
            (fix::photo(97, 61, true, 9), true, 10),
            (fix::palette_art(130, 47, 12, false, 3), false, 0),
            (fix::palette_art(64, 64, 200, true, 4), true, 4),
        ]
        .into_iter()
        .enumerate()
        {
            let o = fix::Opts {
                transforms: vec![
                    fix::T::SubtractGreen,
                    fix::T::Predictor { bits: 3, modes: fix::Modes::Cycle((0..14).collect()) },
                ],
                main: fix::Entropy {
                    cache_bits: cache,
                    lz: fix::Lz::Greedy { window: 1 << 12, tries: 4, min: 3 },
                    ..Default::default()
                },
                groups: groups.then(|| fix::Groups { bits: 3, index: (0..5).collect() }),
                ..Default::default()
            };
            let (s, _) = fix::vp8l(&img, &o);
            let run = |slow: bool| {
                fast::set_slow(slow);
                let r = stream(&s[HEADER..], 0, img.w, img.h, &Limits::default(), true, &mut Vec::new()).unwrap();
                fast::set_slow(false);
                r.px
            };
            let fpx = run(false);
            let c = fast::take();
            assert_eq!(fpx, run(true), "stream {i}");
            fast::take();
            for (s, c) in seen.iter_mut().zip(c) {
                *s += c;
            }
        }
        assert!(seen[fast::GENERAL] > 0, "{seen:?}");
    }
}
