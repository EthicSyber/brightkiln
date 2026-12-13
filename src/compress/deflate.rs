//! DEFLATE compression: a hash-chain LZ77 match finder, block splitting, and length-limited Huffman codes.

use super::checksum::{adler32_update, crc32_update};
use super::huffman::{rev_codes, LenBuilder};
use super::inflate::{CLEN_ORDER, DBASE, DEXT, LBASE, LEXT};
use super::{CompressError, DeflateOptions, ErrorKind, Flush, Format, Progress, Status, Strategy};
use crate::imaging::Runner;

/// The farthest a match may reach back, and how far the window slides.
const W: usize = 1 << 15;
/// The window buffer: history plus new input.
const BUF: usize = 2 * W;
/// Bytes that must follow a position before it is matched (unless flushing).
const MIN_LOOK: usize = MAX_MATCH + 4;
const MAX_MATCH: usize = 258;
const HASH_BITS: u32 = 15;
/// Symbols per block at most.
const SYM_CAP: usize = 16384;
/// Symbols between block-split checks.
const CHUNK: usize = 4096;
/// Length-3 matches farther than this cost more than three literals.
const TOO_FAR: usize = 4096;
/// Room for the largest block, its header, an empty stored block and the trailer.
const PENDING: usize = 132 * 1024;
const MATCH: u32 = 1 << 31;

const fn len_codes() -> [u8; 256] {
    let mut t = [0u8; 256];
    let (mut c, mut l) = (0, 0);
    while l < 256 {
        while c < 28 && LBASE[c + 1] as usize - 3 <= l {
            c += 1;
        }
        t[l] = c as u8;
        l += 1;
    }
    t
}

const fn dist_code_slow(d: usize) -> u8 {
    let mut c = 0;
    while c < 29 && DBASE[c + 1] as usize - 1 <= d {
        c += 1;
    }
    c as u8
}

const fn dist_lo() -> [u8; 256] {
    let mut t = [0u8; 256];
    let mut d = 0;
    while d < 256 {
        t[d] = dist_code_slow(d);
        d += 1;
    }
    t
}

const fn dist_hi() -> [u8; 256] {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = dist_code_slow(i << 7);
        i += 1;
    }
    t
}

/// Length code (0..=28) for a length minus 3.
const LCODE: [u8; 256] = len_codes();
const DLO: [u8; 256] = dist_lo();
const DHI: [u8; 256] = dist_hi();

/// Distance code for a distance minus 1.
fn dcode(d: usize) -> usize {
    if d < 256 {
        DLO[d] as usize
    } else {
        DHI[d >> 7] as usize
    }
}

#[derive(Clone, Copy)]
struct Params {
    lazy: bool,
    /// Most chain entries looked at.
    chain: u32,
    /// A match this long ends the search.
    nice: usize,
    /// When the pending match is this long, the next search looks at a quarter of the chain.
    good: usize,
    /// When the pending match is this long, the next position is not searched (lazy levels).
    max_lazy: usize,
    /// Greedy levels: the inside of a longer match is not added to the hash chains.
    max_insert: usize,
}

const fn greedy(chain: u32, nice: usize, max_insert: usize) -> Params {
    Params { lazy: false, chain, nice, good: 0, max_lazy: 0, max_insert }
}

const fn lazy(chain: u32, nice: usize, good: usize, max_lazy: usize) -> Params {
    Params { lazy: true, chain, nice, good, max_lazy, max_insert: usize::MAX }
}

const LEVELS: [Params; 10] = [
    greedy(0, 0, 0),
    greedy(4, 16, 4),
    greedy(8, 32, 8),
    greedy(24, 48, 16),
    lazy(16, 32, 8, 8),
    lazy(32, 64, 8, 16),
    lazy(96, 128, 16, 32),
    lazy(256, 192, 32, 64),
    lazy(1024, 258, 32, 258),
    lazy(4096, 258, 32, 258),
];

/// Bits waiting to become whole bytes, and bytes waiting to be handed out.
struct Bits {
    out: Vec<u8>,
    at: usize,
    acc: u64,
    n: u32,
}

impl Bits {
    #[inline]
    fn put(&mut self, v: u32, bits: u32) {
        self.acc |= (v as u64) << self.n;
        self.n += bits;
        if self.n >= 32 {
            self.out.extend_from_slice(&(self.acc as u32).to_le_bytes());
            self.acc >>= 32;
            self.n -= 32;
        }
    }

    fn align(&mut self) {
        while self.n > 0 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n = self.n.saturating_sub(8);
        }
        self.acc = 0;
    }
}

/// Dynamic-block planning: code lengths, the run-length coded length list and its own code.
struct Planner {
    b: LenBuilder,
    ll: [u8; 286],
    dl: [u8; 30],
    toks: Vec<(u8, u8)>,
    cl: [u8; 19],
    hlit: usize,
    hdist: usize,
    hclen: usize,
}

/// Extra bits every match costs, whatever the codes.
fn extra_bits(lf: &[u32; 286], df: &[u32; 30]) -> u64 {
    let l: u64 = (0..29).map(|c| lf[257 + c] as u64 * LEXT[c] as u64).sum();
    l + (0..30).map(|c| df[c] as u64 * DEXT[c] as u64).sum::<u64>()
}

fn fixed_lit_len(s: usize) -> u64 {
    match s {
        0..=143 => 8,
        144..=255 => 9,
        256..=279 => 7,
        _ => 8,
    }
}

fn fixed_bits(lf: &[u32; 286], df: &[u32; 30]) -> u64 {
    let l: u64 = lf.iter().enumerate().map(|(s, &f)| f as u64 * fixed_lit_len(s)).sum();
    3 + l + df.iter().map(|&f| f as u64 * 5).sum::<u64>() + extra_bits(lf, df)
}

/// A stored block (in pieces of up to 65 535 bytes) starting `n` bits into a byte.
fn stored_bits(len: u64, n: u32) -> u64 {
    let k = len.div_ceil(65535).max(1);
    let pad = ((8 - (n + 3) % 8) % 8) as u64;
    3 * k + pad + 5 * (k - 1) + 32 * k + 8 * len
}

impl Planner {
    fn new() -> Planner {
        Planner {
            b: LenBuilder::new(286),
            ll: [0; 286],
            dl: [0; 30],
            toks: Vec::with_capacity(320),
            cl: [0; 19],
            hlit: 257,
            hdist: 1,
            hclen: 4,
        }
    }

    /// Plans a dynamic block for these frequencies (end of block counted in `lf`) and returns its size in bits.
    fn plan(&mut self, lf: &[u32; 286], df: &[u32; 30]) -> u64 {
        self.b.build(lf, 15, &mut self.ll);
        self.b.build(df, 15, &mut self.dl);
        self.hlit = 286 - self.ll.iter().rev().take_while(|&&l| l == 0).count();
        self.hdist = (30 - self.dl.iter().rev().take_while(|&&l| l == 0).count()).max(1);
        let mut all = [0u8; 316];
        all[..self.hlit].copy_from_slice(&self.ll[..self.hlit]);
        all[self.hlit..self.hlit + self.hdist].copy_from_slice(&self.dl[..self.hdist]);
        let n = self.hlit + self.hdist;
        self.toks.clear();
        let mut i = 0;
        while i < n {
            let v = all[i];
            let mut run = 1;
            while i + run < n && all[i + run] == v {
                run += 1;
            }
            i += run;
            if v == 0 {
                let mut r = run;
                while r >= 11 {
                    let k = r.min(138);
                    self.toks.push((18, (k - 11) as u8));
                    r -= k;
                }
                if r >= 3 {
                    self.toks.push((17, (r - 3) as u8));
                    r = 0;
                }
                for _ in 0..r {
                    self.toks.push((0, 0));
                }
            } else {
                self.toks.push((v, 0));
                let mut r = run - 1;
                while r >= 3 {
                    let k = r.min(6);
                    self.toks.push((16, (k - 3) as u8));
                    r -= k;
                }
                for _ in 0..r {
                    self.toks.push((v, 0));
                }
            }
        }
        let mut cf = [0u32; 19];
        for &(s, _) in &self.toks {
            cf[s as usize] += 1;
        }
        self.b.build(&cf, 7, &mut self.cl);
        self.hclen = (19 - CLEN_ORDER.iter().rev().take_while(|&&s| self.cl[s] == 0).count()).max(4);
        let toks: u64 = self.toks.iter().map(|&(s, _)| self.cl[s as usize] as u64 + extra_of(s)).sum();
        let lits: u64 = lf.iter().zip(&self.ll).map(|(&f, &l)| f as u64 * l as u64).sum();
        let dists: u64 = df.iter().zip(&self.dl).map(|(&f, &l)| f as u64 * l as u64).sum();
        3 + 14 + 3 * self.hclen as u64 + toks + lits + dists + extra_bits(lf, df)
    }
}

/// `log2(1 + i / 256)` in 1/256 bits, by repeated squaring in integers.
const fn log_frac() -> [u16; 256] {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        // m = 1 + i/256 with 30 fraction bits
        let mut m: u64 = (1 << 30) + ((i as u64) << 22);
        let mut f = 0u16;
        let mut b = 0;
        while b < 9 {
            m = (m * m) >> 30;
            f <<= 1;
            if m >= 2 << 30 {
                f |= 1;
                m >>= 1;
            }
            b += 1;
        }
        // nine bits, rounded to eight
        t[i] = f.div_ceil(2);
        i += 1;
    }
    t
}

const LOG_FRAC: [u16; 256] = log_frac();

/// `log2(x)` in 1/256 bits (x >= 1): whole bits from the leading zeros, the fraction from the next 8 bits.
fn log2_fx(x: u64) -> u64 {
    let e = 63 - x.leading_zeros() as u64;
    let top = if e >= 8 { (x >> (e - 8)) & 0xFF } else { (x << (8 - e)) & 0xFF };
    e * 256 + LOG_FRAC[top as usize] as u64
}

/// Entropy of the symbols in 1/256 bits, plus 4 bits per used symbol for the code itself.
fn entropy_fx(freq: &[u32]) -> u64 {
    let total: u64 = freq.iter().map(|&f| f as u64).sum();
    if total == 0 {
        return 0;
    }
    let lt = log2_fx(total);
    freq.iter().filter(|&&f| f > 0).map(|&f| f as u64 * (lt - log2_fx(f as u64)) + 4 * 256).sum()
}

fn extra_of(s: u8) -> u64 {
    match s {
        16 => 2,
        17 => 3,
        18 => 7,
        _ => 0,
    }
}

fn match_len(win: &[u8], a: usize, b: usize, max: usize) -> usize {
    let mut l = 0;
    while l + 8 <= max {
        let x = u64::from_le_bytes(win[a + l..a + l + 8].try_into().unwrap())
            ^ u64::from_le_bytes(win[b + l..b + l + 8].try_into().unwrap());
        if x != 0 {
            return l + (x.trailing_zeros() / 8) as usize;
        }
        l += 8;
    }
    while l < max && win[a + l] == win[b + l] {
        l += 1;
    }
    l
}

fn put_syms(bits: &mut Bits, syms: &[u32], lc: &[u16], ll: &[u8], dc: &[u16], dl: &[u8]) {
    for &s in syms {
        if s & MATCH == 0 {
            bits.put(lc[s as usize] as u32, ll[s as usize] as u32);
        } else {
            let l = ((s >> 16) & 0xFF) as usize;
            let d = (s & 0xFFFF) as usize;
            let c = LCODE[l] as usize;
            bits.put(lc[257 + c] as u32, ll[257 + c] as u32);
            bits.put((l + 3 - LBASE[c] as usize) as u32, LEXT[c] as u32);
            let e = dcode(d);
            bits.put(dc[e] as u32, dl[e] as u32);
            bits.put((d + 1 - DBASE[e] as usize) as u32, DEXT[e] as u32);
        }
    }
    bits.put(lc[256] as u32, ll[256] as u32);
}

/// Compresses data a piece at a time into a DEFLATE stream (raw, zlib or gzip).
///
/// Feed input and take output in pieces of any size with [`Deflater::compress`]; the bytes produced depend only on
/// the input, the options and where [`Flush`] points were asked for, never on how the input was split across calls,
/// so streaming gives exactly what [`deflate_with`](super::deflate_with) gives for the whole buffer. All memory
/// (about half a mebibyte, plus the gzip header) is reserved by [`Deflater::new`].
///
/// ```
/// use brightkiln::compress::{inflate, DeflateOptions, Deflater, Flush, Format, Status};
///
/// let mut d = Deflater::new(&DeflateOptions::new(Format::Zlib)).unwrap();
/// let mut out = vec![0u8; 256];
/// let a = d.compress(b"hello, ", &mut out, Flush::None).unwrap();
/// let b = d.compress(b"world", &mut out[a.written..], Flush::Finish).unwrap();
/// assert_eq!(b.status, Status::Done);
/// out.truncate(a.written + b.written);
/// assert_eq!(inflate(&out, Format::Zlib).unwrap(), b"hello, world");
/// assert_eq!((d.total_in(), d.total_out()), (12, out.len() as u64));
/// ```
pub struct Deflater {
    format: Format,
    level: u8,
    strategy: Strategy,
    params: Params,
    dict: Option<Vec<u8>>,
    header: Vec<u8>,
    win: Vec<u8>,
    head: Vec<u32>,
    prev: Vec<u32>,
    /// Positions in `win`: the end of the data, the next position to tokenize, the next to hash, the start of
    /// reachable history, and the end of the data covered by symbols so far.
    wend: usize,
    p: usize,
    ins: usize,
    floor: usize,
    tok_end: usize,
    /// Lazy matching: the previous position's best match, not yet decided.
    have_prev: bool,
    prev_len: usize,
    prev_dist: usize,
    syms: Vec<u32>,
    /// Symbols (and where their data ends) up to the last split check.
    chk: usize,
    chk_pos: i64,
    /// Where the current block's data starts (negative once slid out of the window: no stored block then).
    block_start: i64,
    fa_l: [u32; 286],
    fa_d: [u32; 30],
    fb_l: [u32; 286],
    fb_d: [u32; 30],
    planner: Planner,
    fixed_lc: [u16; 288],
    fixed_ll: [u8; 288],
    fixed_dc: [u16; 30],
    fixed_dl: [u8; 30],
    bits: Bits,
    check: u32,
    total_in: u64,
    total_out: u64,
    /// `total_in` and kind (full or not) of the last flush marker.
    last_mark: Option<(u64, bool)>,
    finishing: bool,
    done: bool,
    err: Option<CompressError>,
}

fn invalid(msg: &str) -> CompressError {
    CompressError::new(ErrorKind::Invalid, 0, msg)
}

impl Deflater {
    /// A compressor with these options.
    ///
    /// Fails with [`ErrorKind::Invalid`] for [`Format::Auto`], a level above 9, a dictionary with gzip, a gzip name
    /// or comment containing a zero byte, or a gzip extra field longer than 65 535 bytes.
    ///
    /// ```
    /// use brightkiln::compress::{DeflateOptions, Deflater, ErrorKind, Format};
    ///
    /// assert!(Deflater::new(&DeflateOptions::new(Format::Gzip)).is_ok());
    /// let bad = DeflateOptions { level: 10, ..DeflateOptions::new(Format::Raw) };
    /// assert_eq!(Deflater::new(&bad).err().unwrap().kind, ErrorKind::Invalid);
    /// ```
    pub fn new(opts: &DeflateOptions) -> Result<Deflater, CompressError> {
        if opts.format == Format::Auto {
            return Err(invalid("Format::Auto is only for inflating"));
        }
        if opts.level > 9 {
            return Err(invalid("the level must be 0 to 9"));
        }
        let header = match opts.format {
            Format::Zlib => {
                let flevel = match opts.level {
                    0 | 1 => 0,
                    2..=5 => 1,
                    6 => 2,
                    _ => 3,
                };
                let flg = (flevel << 6) | if opts.dictionary.is_some() { 0x20 } else { 0 };
                let fcheck = 31 - ((0x78u32 * 256 + flg) % 31);
                let mut h = vec![0x78, (flg + fcheck % 31) as u8];
                if let Some(d) = &opts.dictionary {
                    h.extend_from_slice(&adler32_update(1, d).to_be_bytes());
                }
                h
            }
            Format::Gzip => {
                if opts.dictionary.is_some() {
                    return Err(invalid("a gzip stream cannot use a preset dictionary"));
                }
                let g = &opts.gzip;
                if g.name.as_ref().is_some_and(|n| n.contains(&0)) {
                    return Err(invalid("the gzip name must not contain a zero byte"));
                }
                if g.comment.as_ref().is_some_and(|c| c.contains(&0)) {
                    return Err(invalid("the gzip comment must not contain a zero byte"));
                }
                if g.extra.as_ref().is_some_and(|e| e.len() > 65535) {
                    return Err(invalid("the gzip extra field is longer than 65535 bytes"));
                }
                let flags = g.text as u8
                    | if g.extra.is_some() { 4 } else { 0 }
                    | if g.name.is_some() { 8 } else { 0 }
                    | if g.comment.is_some() { 16 } else { 0 };
                let xfl = match opts.level {
                    9 => 2,
                    1 => 4,
                    _ => 0,
                };
                let mut h = vec![0x1F, 0x8B, 8, flags];
                h.extend_from_slice(&g.mtime.to_le_bytes());
                h.extend_from_slice(&[xfl, g.os]);
                if let Some(e) = &g.extra {
                    h.extend_from_slice(&(e.len() as u16).to_le_bytes());
                    h.extend_from_slice(e);
                }
                for s in [&g.name, &g.comment].into_iter().flatten() {
                    h.extend_from_slice(s);
                    h.push(0);
                }
                h
            }
            _ => Vec::new(),
        };
        let fixed_ll: [u8; 288] = std::array::from_fn(|s| fixed_lit_len(s) as u8);
        let mut fixed_lc = [0u16; 288];
        rev_codes(&fixed_ll, &mut fixed_lc);
        let fixed_dl = [5u8; 30];
        let mut fixed_dc = [0u16; 30];
        rev_codes(&fixed_dl, &mut fixed_dc);
        let mut d = Deflater {
            format: opts.format,
            level: opts.level,
            strategy: opts.strategy,
            params: LEVELS[opts.level as usize],
            dict: opts.dictionary.clone(),
            win: vec![0; BUF],
            head: vec![0; 1 << HASH_BITS],
            prev: vec![0; W],
            wend: 0,
            p: 0,
            ins: 0,
            floor: 0,
            tok_end: 0,
            have_prev: false,
            prev_len: 0,
            prev_dist: 0,
            syms: Vec::with_capacity(SYM_CAP),
            chk: 0,
            chk_pos: 0,
            block_start: 0,
            fa_l: [0; 286],
            fa_d: [0; 30],
            fb_l: [0; 286],
            fb_d: [0; 30],
            planner: Planner::new(),
            fixed_lc,
            fixed_ll,
            fixed_dc,
            fixed_dl,
            bits: Bits { out: Vec::with_capacity(PENDING + header.len()), at: 0, acc: 0, n: 0 },
            header,
            check: 0,
            total_in: 0,
            total_out: 0,
            last_mark: None,
            finishing: false,
            done: false,
            err: None,
        };
        d.reset();
        Ok(d)
    }

    /// Starts a new stream with the same options, keeping all memory.
    ///
    /// ```
    /// use brightkiln::compress::{deflate, DeflateOptions, Deflater, Flush, Format};
    ///
    /// let mut d = Deflater::new(&DeflateOptions::new(Format::Raw)).unwrap();
    /// let mut out = [0u8; 64];
    /// let a = d.compress(b"abc", &mut out, Flush::Finish).unwrap();
    /// d.reset();
    /// let mut again = [0u8; 64];
    /// let b = d.compress(b"abc", &mut again, Flush::Finish).unwrap();
    /// assert_eq!(out[..a.written], again[..b.written]);
    /// assert_eq!(&out[..a.written], &deflate(b"abc", Format::Raw, 6).unwrap()[..]);
    /// ```
    pub fn reset(&mut self) {
        self.head.fill(0);
        self.prev.fill(0);
        self.have_prev = false;
        self.prev_len = 0;
        self.prev_dist = 0;
        self.syms.clear();
        self.chk = 0;
        self.fa_l = [0; 286];
        self.fa_d = [0; 30];
        self.fb_l = [0; 286];
        self.fb_d = [0; 30];
        self.bits.out.clear();
        self.bits.out.extend_from_slice(&self.header);
        self.bits.at = 0;
        self.bits.acc = 0;
        self.bits.n = 0;
        self.check = if self.format == Format::Zlib { 1 } else { 0 };
        self.total_in = 0;
        self.total_out = 0;
        self.last_mark = None;
        self.finishing = false;
        self.done = false;
        self.err = None;
        let mut start = 0;
        if let Some(dict) = &self.dict {
            let d = &dict[dict.len() - dict.len().min(W)..];
            self.win[..d.len()].copy_from_slice(d);
            start = d.len();
        }
        self.wend = start;
        self.p = start;
        self.tok_end = start;
        self.ins = 0;
        self.floor = 0;
        self.block_start = start as i64;
        self.chk_pos = start as i64;
    }

    /// Input bytes taken so far (a preset dictionary not counted).
    ///
    /// ```
    /// use brightkiln::compress::{DeflateOptions, Deflater, Flush, Format};
    ///
    /// let mut d = Deflater::new(&DeflateOptions::new(Format::Gzip)).unwrap();
    /// let mut out = [0u8; 100];
    /// d.compress(b"four", &mut out, Flush::None).unwrap();
    /// assert_eq!(d.total_in(), 4);
    /// ```
    pub fn total_in(&self) -> u64 {
        self.total_in
    }

    /// Output bytes handed out so far, header included.
    ///
    /// ```
    /// use brightkiln::compress::{DeflateOptions, Deflater, Flush, Format};
    ///
    /// let mut d = Deflater::new(&DeflateOptions::new(Format::Zlib)).unwrap();
    /// let mut out = [0u8; 100];
    /// let p = d.compress(b"", &mut out, Flush::Finish).unwrap();
    /// assert_eq!(d.total_out(), p.written as u64);
    /// assert_eq!(p.written, 8); // header, an empty final block, Adler-32
    /// ```
    pub fn total_out(&self) -> u64 {
        self.total_out
    }

    /// Whether the stream is complete (a [`Flush::Finish`] call has returned [`Status::Done`]).
    ///
    /// ```
    /// use brightkiln::compress::{DeflateOptions, Deflater, Flush, Format};
    ///
    /// let mut d = Deflater::new(&DeflateOptions::new(Format::Raw)).unwrap();
    /// let mut out = [0u8; 16];
    /// assert!(!d.is_done());
    /// d.compress(b"x", &mut out, Flush::Finish).unwrap();
    /// assert!(d.is_done());
    /// ```
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Takes input and writes compressed output, as far as both buffers allow.
    ///
    /// All input given is taken unless the output fills first ([`Status::OutputFull`]: call again with more room and
    /// the input not yet taken). Input may be held inside until enough follows to match it well; [`Flush`] says how
    /// much must come out now:
    ///
    /// - [`Flush::None`]: returns [`Status::NeedInput`] once all input is taken.
    /// - [`Flush::Sync`]: everything taken so far is written, followed by an empty stored block, so the output so far
    ///   ends on a byte boundary and decodes completely.
    /// - [`Flush::Full`]: as `Sync`, and later data never refers back past this point, so decoding can restart here.
    /// - [`Flush::Finish`]: the final block and the trailer; returns [`Status::Done`] once all of it is out. Keep
    ///   calling with `Finish` (and no new input) while it returns `OutputFull`.
    ///
    /// Asking for the same flush again with no new input adds nothing. Input after `Finish` is an
    /// [`ErrorKind::Invalid`] error, and errors are sticky.
    ///
    /// ```
    /// use brightkiln::compress::{DeflateOptions, Deflater, Flush, Format, Inflater, InflateOptions};
    ///
    /// let mut d = Deflater::new(&DeflateOptions::new(Format::Raw)).unwrap();
    /// let mut out = vec![0u8; 100];
    /// let p = d.compress(b"first part ", &mut out, Flush::Sync).unwrap();
    /// // everything so far decodes, though the stream is not finished
    /// let mut inf = Inflater::new(&InflateOptions::new(Format::Raw));
    /// let mut got = [0u8; 100];
    /// let q = inf.decompress(&out[..p.written], &mut got).unwrap();
    /// assert_eq!(&got[..q.written], b"first part ");
    /// assert!(out[..p.written].ends_with(&[0, 0, 0xFF, 0xFF]));
    /// ```
    pub fn compress(&mut self, input: &[u8], output: &mut [u8], flush: Flush) -> Result<Progress, CompressError> {
        if let Some(e) = &self.err {
            return Err(e.clone());
        }
        if (self.done || self.finishing) && !input.is_empty() {
            let e = invalid("input after the stream was finished");
            self.err = Some(e.clone());
            return Err(e);
        }
        let (mut ip, mut op) = (0, 0);
        loop {
            let b = &mut self.bits;
            let n = (b.out.len() - b.at).min(output.len() - op);
            output[op..op + n].copy_from_slice(&b.out[b.at..b.at + n]);
            op += n;
            b.at += n;
            self.total_out += n as u64;
            if b.at < b.out.len() {
                return Ok(Progress { consumed: ip, written: op, status: Status::OutputFull });
            }
            b.out.clear();
            b.at = 0;
            if self.finishing {
                self.done = true;
                return Ok(Progress { consumed: ip, written: op, status: Status::Done });
            }
            if ip < input.len() {
                ip += self.fill(&input[ip..]);
            }
            let all_in = ip == input.len();
            if self.tokenize(flush != Flush::None && all_in) || !all_in {
                continue;
            }
            match flush {
                Flush::None => return Ok(Progress { consumed: ip, written: op, status: Status::NeedInput }),
                Flush::Sync | Flush::Full => {
                    let full = flush == Flush::Full;
                    if let Some((at, was_full)) = self.last_mark {
                        if at == self.total_in && (was_full || !full) {
                            return Ok(Progress { consumed: ip, written: op, status: Status::NeedInput });
                        }
                    }
                    if !self.syms.is_empty() {
                        self.write_block(self.syms.len(), false);
                    }
                    self.bits.put(0, 3);
                    self.bits.align();
                    self.bits.out.extend_from_slice(&[0, 0, 0xFF, 0xFF]);
                    if full {
                        self.head.fill(0);
                        self.prev.fill(0);
                        self.floor = self.p;
                        self.ins = self.p;
                    }
                    self.last_mark = Some((self.total_in, full));
                }
                Flush::Finish => {
                    self.write_block(self.syms.len(), true);
                    self.bits.align();
                    match self.format {
                        Format::Zlib => self.bits.out.extend_from_slice(&self.check.to_be_bytes()),
                        Format::Gzip => {
                            self.bits.out.extend_from_slice(&self.check.to_le_bytes());
                            self.bits.out.extend_from_slice(&(self.total_in as u32).to_le_bytes());
                        }
                        _ => {}
                    }
                    self.finishing = true;
                }
            }
        }
    }

    /// Copies input into the window; returns how much was taken.
    fn fill(&mut self, input: &[u8]) -> usize {
        let n = (BUF - self.wend).min(input.len());
        let src = &input[..n];
        self.win[self.wend..self.wend + n].copy_from_slice(src);
        self.wend += n;
        self.total_in += n as u64;
        self.check = match self.format {
            Format::Zlib => adler32_update(self.check, src),
            Format::Gzip => crc32_update(self.check, src),
            _ => 0,
        };
        n
    }

    fn slide(&mut self) {
        self.win.copy_within(W..BUF, 0);
        self.wend -= W;
        self.p -= W;
        self.ins = self.ins.saturating_sub(W);
        self.floor = self.floor.saturating_sub(W);
        self.tok_end -= W;
        self.block_start -= W as i64;
        self.chk_pos -= W as i64;
        for v in self.head.iter_mut().chain(self.prev.iter_mut()) {
            *v = v.saturating_sub(W as u32);
        }
    }

    /// Turns window data into symbols as far as allowed (all of it when `flushing`). Returns true right after a
    /// block was written (the caller hands it out before going on).
    fn tokenize(&mut self, flushing: bool) -> bool {
        loop {
            if self.p >= BUF - MIN_LOOK {
                self.slide();
            }
            let avail = self.wend - self.p;
            if avail == 0 || (avail < MIN_LOOK && !flushing) {
                if flushing && self.have_prev {
                    self.have_prev = false;
                    if self.prev_len >= 3 {
                        self.emit_match(self.prev_len, self.prev_dist);
                    } else {
                        self.emit_lit(self.p - 1);
                    }
                    if self.after_emit() {
                        return true;
                    }
                }
                return false;
            }
            self.step();
            if self.after_emit() {
                return true;
            }
        }
    }

    #[inline]
    fn hash(&self, q: usize) -> usize {
        let v = self.win[q] as u32 | (self.win[q + 1] as u32) << 8 | (self.win[q + 2] as u32) << 16;
        (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
    }

    #[inline]
    fn insert(&mut self, q: usize) {
        let h = self.hash(q);
        self.prev[q & (W - 1)] = self.head[h];
        self.head[h] = q as u32 + 1;
    }

    /// The longest match at `p` longer than `best`, as (length, distance), or (0, 0).
    fn find(&self, p: usize, maxlen: usize, mut best: usize, mut chain: u32) -> (usize, usize) {
        if best >= maxlen {
            return (0, 0);
        }
        let limit = self.floor.max(p.saturating_sub(W));
        let mut cur = self.head[self.hash(p)] as usize;
        let mut dist = 0;
        while cur > 0 {
            let c = cur - 1;
            if c < limit || c >= p {
                break;
            }
            if self.win[c + best] == self.win[p + best] {
                let l = match_len(&self.win, c, p, maxlen);
                if l > best {
                    best = l;
                    dist = p - c;
                    if l >= self.params.nice || l == maxlen {
                        break;
                    }
                }
            }
            chain -= 1;
            if chain == 0 {
                break;
            }
            let nx = self.prev[c & (W - 1)] as usize;
            if nx >= cur {
                break;
            }
            cur = nx;
        }
        if dist == 0 {
            (0, 0)
        } else {
            (best, dist)
        }
    }

    /// Decides one position (or a whole match).
    fn step(&mut self) {
        let p = self.p;
        let maxlen = (self.wend - p).min(MAX_MATCH);
        if self.level == 0 || self.strategy == Strategy::HuffmanOnly {
            self.emit_lit(p);
            self.p = p + 1;
            return;
        }
        if self.strategy == Strategy::Rle {
            let mut len = 0;
            if p > self.floor && maxlen >= 3 {
                let b = self.win[p - 1];
                while len < maxlen && self.win[p + len] == b {
                    len += 1;
                }
            }
            if len >= 3 {
                self.emit_match(len, 1);
                self.p = p + len;
            } else {
                self.emit_lit(p);
                self.p = p + 1;
            }
            return;
        }
        while self.ins < p && self.ins + 3 <= self.wend {
            self.insert(self.ins);
            self.ins += 1;
        }
        let hashable = p + 3 <= self.wend;
        let pr = self.params;
        if !pr.lazy {
            let (mut len, mut dist) = (0, 0);
            if hashable {
                (len, dist) = self.find(p, maxlen, 2, pr.chain);
                self.insert(p);
                self.ins = p + 1;
                if len == 3 && dist > TOO_FAR {
                    len = 0;
                }
            }
            if len >= 3 {
                self.emit_match(len, dist);
                self.p = p + len;
                if len > pr.max_insert {
                    self.ins = p + len;
                }
            } else {
                self.emit_lit(p);
                self.p = p + 1;
            }
            return;
        }
        let (mut len, mut dist) = (0, 0);
        if hashable {
            if !(self.have_prev && self.prev_len >= pr.max_lazy) {
                let mut chain = pr.chain;
                if self.have_prev && self.prev_len >= pr.good {
                    chain = (chain >> 2).max(1);
                }
                let init = if self.have_prev { self.prev_len.max(2) } else { 2 };
                (len, dist) = self.find(p, maxlen, init, chain);
                if len == 3 && dist > TOO_FAR {
                    len = 0;
                }
            }
            self.insert(p);
            self.ins = p + 1;
        }
        if self.have_prev && self.prev_len >= 3 && len <= self.prev_len {
            self.emit_match(self.prev_len, self.prev_dist);
            self.p = p - 1 + self.prev_len;
            self.have_prev = false;
            self.prev_len = 0;
        } else {
            if self.have_prev {
                self.emit_lit(p - 1);
            }
            self.have_prev = true;
            self.prev_len = len;
            self.prev_dist = dist;
            self.p = p + 1;
        }
    }

    #[inline]
    fn emit_lit(&mut self, q: usize) {
        debug_assert_eq!(q, self.tok_end);
        let b = self.win[q];
        self.syms.push(b as u32);
        self.fb_l[b as usize] += 1;
        self.tok_end += 1;
    }

    #[inline]
    fn emit_match(&mut self, len: usize, dist: usize) {
        self.syms.push(MATCH | ((len - 3) as u32) << 16 | (dist - 1) as u32);
        self.fb_l[257 + LCODE[len - 3] as usize] += 1;
        self.fb_d[dcode(dist - 1)] += 1;
        self.tok_end += len;
    }

    /// Split checks and full-buffer cuts after each symbol. Returns true when a block was written.
    fn after_emit(&mut self) -> bool {
        if self.syms.len() - self.chk < CHUNK {
            return false;
        }
        if self.level > 0 && self.chk > 0 && self.split_pays() {
            self.write_block(self.chk, false);
            return true;
        }
        for (a, b) in self.fa_l.iter_mut().zip(&self.fb_l) {
            *a += b;
        }
        for (a, b) in self.fa_d.iter_mut().zip(&self.fb_d) {
            *a += b;
        }
        self.fb_l = [0; 286];
        self.fb_d = [0; 30];
        self.chk = self.syms.len();
        self.chk_pos = self.tok_end as i64;
        if self.syms.len() == SYM_CAP {
            self.write_block(SYM_CAP, false);
            return true;
        }
        false
    }

    /// About the smallest encoding of these frequencies, end of block added (stored only when `raw` is known):
    /// stored and fixed exactly, dynamic estimated from the entropy (cheap enough for every split check; the block
    /// itself is then written with exact costs).
    fn cost(lf: &[u32; 286], df: &[u32; 30], raw: Option<u64>) -> u64 {
        let mut lf = *lf;
        lf[256] = 1;
        let st = raw.map_or(u64::MAX, |r| stored_bits(r, 0));
        let dy = 3 + 14 + 57 + (entropy_fx(&lf) + entropy_fx(df)).div_ceil(256) + extra_bits(&lf, df);
        st.min(fixed_bits(&lf, df)).min(dy)
    }

    /// Whether ending the block at the last check (and starting a new one with the symbols since) is clearly
    /// smaller than going on.
    fn split_pays(&self) -> bool {
        let end = self.tok_end as i64;
        let a_raw = (self.block_start >= 0).then(|| (self.chk_pos - self.block_start) as u64);
        let b_raw = (self.chk_pos >= 0).then(|| (end - self.chk_pos) as u64);
        let ab_raw = (self.block_start >= 0).then(|| (end - self.block_start) as u64);
        let (fa_l, fa_d, fb_l, fb_d) = (self.fa_l, self.fa_d, self.fb_l, self.fb_d);
        let a = Self::cost(&fa_l, &fa_d, a_raw);
        let b = Self::cost(&fb_l, &fb_d, b_raw);
        let sl: [u32; 286] = std::array::from_fn(|i| fa_l[i] + fb_l[i]);
        let sd: [u32; 30] = std::array::from_fn(|i| fa_d[i] + fb_d[i]);
        let ab = Self::cost(&sl, &sd, ab_raw);
        a + b + ab / 100 < ab
    }

    /// Writes the first `upto` symbols (all of them, or those before the last split check) as one block, as
    /// whichever of stored, fixed or dynamic is smallest.
    fn write_block(&mut self, upto: usize, last: bool) {
        let whole = upto == self.syms.len();
        let (mut lf, mut df) = (self.fa_l, self.fa_d);
        if whole {
            for (a, b) in lf.iter_mut().zip(&self.fb_l) {
                *a += b;
            }
            for (a, b) in df.iter_mut().zip(&self.fb_d) {
                *a += b;
            }
        }
        lf[256] = 1;
        let raw_end = if whole { self.tok_end as i64 } else { self.chk_pos };
        let raw_ok = self.block_start >= 0;
        let raw_len = (raw_end - self.block_start) as u64;
        let st = if raw_ok { stored_bits(raw_len, self.bits.n) } else { u64::MAX };
        let fx = fixed_bits(&lf, &df);
        let dy = if self.level == 0 { u64::MAX } else { self.planner.plan(&lf, &df) };
        let b = &mut self.bits;
        if raw_ok && (self.level == 0 || (st <= fx && st <= dy)) {
            let data = &self.win[self.block_start as usize..raw_end as usize];
            let pieces = data.len().div_ceil(65535).max(1);
            for i in 0..pieces {
                let chunk = &data[(i * 65535).min(data.len())..((i + 1) * 65535).min(data.len())];
                b.put((last && i + 1 == pieces) as u32, 1);
                b.put(0, 2);
                b.align();
                b.put(chunk.len() as u32, 16);
                b.put(!(chunk.len() as u32) & 0xFFFF, 16);
                b.out.extend_from_slice(chunk);
            }
        } else if fx <= dy {
            b.put(last as u32 | 2, 3);
            put_syms(b, &self.syms[..upto], &self.fixed_lc, &self.fixed_ll, &self.fixed_dc, &self.fixed_dl);
        } else {
            let pl = &self.planner;
            b.put(last as u32 | 4, 3);
            b.put((pl.hlit - 257) as u32, 5);
            b.put((pl.hdist - 1) as u32, 5);
            b.put((pl.hclen - 4) as u32, 4);
            for &s in &CLEN_ORDER[..pl.hclen] {
                b.put(pl.cl[s] as u32, 3);
            }
            let mut clc = [0u16; 19];
            rev_codes(&pl.cl, &mut clc);
            for &(s, x) in &pl.toks {
                b.put(clc[s as usize] as u32, pl.cl[s as usize] as u32);
                b.put(x as u32, extra_of(s) as u32);
            }
            let (mut lc, mut dc) = ([0u16; 286], [0u16; 30]);
            rev_codes(&pl.ll, &mut lc);
            rev_codes(&pl.dl, &mut dc);
            put_syms(b, &self.syms[..upto], &lc, &pl.ll, &dc, &pl.dl);
        }
        if whole {
            self.syms.clear();
            self.fa_l = [0; 286];
            self.fa_d = [0; 30];
            self.fb_l = [0; 286];
            self.fb_d = [0; 30];
            self.chk = 0;
            self.block_start = self.tok_end as i64;
            self.chk_pos = self.block_start;
        } else {
            self.syms.copy_within(upto.., 0);
            self.syms.truncate(self.syms.len() - upto);
            self.fa_l = self.fb_l;
            self.fa_d = self.fb_d;
            self.fb_l = [0; 286];
            self.fb_d = [0; 30];
            self.chk = self.syms.len();
            self.block_start = self.chk_pos;
            self.chk_pos = self.tok_end as i64;
        }
    }
}

/// Compresses a whole buffer.
///
/// `level` runs from 0 (stored, no compression) through 1 (fastest) to 9 (smallest); 6 is a good default. Fails
/// only for bad options: [`Format::Auto`] or a level above 9.
///
/// ```
/// use brightkiln::compress::{deflate, inflate, Format};
///
/// let text = b"the kiln, the kiln, the kiln is bright".repeat(20);
/// let z = deflate(&text, Format::Zlib, 6).unwrap();
/// assert!(z.len() < text.len() / 10);
/// assert_eq!(inflate(&z, Format::Zlib).unwrap(), text);
/// ```
pub fn deflate(input: &[u8], format: Format, level: u8) -> Result<Vec<u8>, CompressError> {
    deflate_with(input, &DeflateOptions { level, ..DeflateOptions::new(format) })
}

/// Compresses a whole buffer with options (strategy, preset dictionary, gzip header fields).
///
/// ```
/// use brightkiln::compress::{deflate_with, inflate_with, DeflateOptions, Format, InflateOptions};
///
/// let dict = b"brightkiln sprite tile camera".to_vec();
/// let opts = DeflateOptions { dictionary: Some(dict.clone()), ..DeflateOptions::new(Format::Zlib) };
/// let z = deflate_with(b"sprite tile sprite camera", &opts).unwrap();
/// let back = inflate_with(&z, &InflateOptions { dictionary: Some(dict), ..InflateOptions::new(Format::Zlib) });
/// assert_eq!(back.unwrap(), b"sprite tile sprite camera");
/// ```
pub fn deflate_with(input: &[u8], opts: &DeflateOptions) -> Result<Vec<u8>, CompressError> {
    deflate_run(input, opts, &Runner::default())
}

/// [`deflate_with`] with a [`Runner`]'s cancel flag (its threads are not used): with a flag, the output is made in
/// steps of at most 64 KiB, and once the flag is set the call stops with [`ErrorKind::Cancelled`]. The bytes are
/// the same as [`deflate_with`]'s.
///
/// ```
/// use brightkiln::compress::{deflate_on, deflate_with, DeflateOptions, ErrorKind, Format};
/// use brightkiln::Runner;
/// use std::sync::{atomic::AtomicBool, Arc};
///
/// let data = b"kiln ".repeat(50_000);
/// let opts = DeflateOptions::new(Format::Gzip);
/// let stop = Arc::new(AtomicBool::new(false));
/// let run = Runner::new(1).with_cancel(stop.clone());
/// assert_eq!(deflate_on(&data, &opts, &run).unwrap(), deflate_with(&data, &opts).unwrap());
/// stop.store(true, std::sync::atomic::Ordering::Relaxed);
/// assert_eq!(deflate_on(&data, &opts, &run).unwrap_err().kind, ErrorKind::Cancelled);
/// ```
pub fn deflate_on(input: &[u8], opts: &DeflateOptions, runner: &Runner) -> Result<Vec<u8>, CompressError> {
    deflate_run(input, opts, runner)
}

/// The output step of [`deflate_on`] with a cancel flag.
const CANCEL_STEP: usize = 64 << 10;

fn deflate_run(input: &[u8], opts: &DeflateOptions, runner: &Runner) -> Result<Vec<u8>, CompressError> {
    let step = if runner.has_cancel() { CANCEL_STEP } else { usize::MAX };
    let mut d = Deflater::new(opts)?;
    let mut out = Vec::with_capacity(input.len() / 2 + 64);
    let mut at = 0;
    loop {
        if runner.cancelled() {
            return Err(CompressError::new(ErrorKind::Cancelled, 0, "cancelled"));
        }
        if out.capacity() - out.len() < 4096 {
            out.reserve(out.len().max(1 << 16));
        }
        let start = out.len();
        let end = start + (out.capacity() - start).min(step);
        out.resize(end, 0);
        let p = d.compress(&input[at..], &mut out[start..], Flush::Finish)?;
        at += p.consumed;
        out.truncate(start + p.written);
        if p.status == Status::Done {
            return Ok(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log2_table() {
        assert_eq!((log2_fx(1), log2_fx(2), log2_fx(1024)), (0, 256, 2560));
        // log2(3) = 1.58496..., log2(10) = 3.32193...
        assert_eq!(log2_fx(3), 256 + 150);
        assert_eq!(log2_fx(10), 3 * 256 + 82);
        for x in 1..5000u64 {
            assert!(log2_fx(x) <= log2_fx(x + 1));
        }
    }
}
