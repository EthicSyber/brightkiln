//! DEFLATE decoding, with the zlib and gzip wrappers.

use super::checksum::{adler32_update, crc32_update};
use super::huffman::{Dec, Table};
use super::{CompressError, ErrorKind, Format, GzipHeader, InflateOptions, Progress, Status};
use crate::imaging::Runner;

const WSIZE: usize = 1 << 15;
const WMASK: usize = WSIZE - 1;

pub(crate) const LBASE: [u16; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
pub(crate) const LEXT: [u8; 29] =
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
pub(crate) const DBASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
pub(crate) const DEXT: [u8; 30] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
pub(crate) const CLEN_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Start,
    ZHead,
    ZDict,
    GHead,
    GExtraLen,
    GExtra,
    GName,
    GComment,
    GHcrc,
    Block,
    StoredLen,
    Stored,
    DynHead,
    DynClen,
    DynLens,
    Codes,
    LenExtra,
    Dist,
    DistExtra,
    Copy,
    Trailer,
    MemberEnd,
    Done,
}

/// A streaming DEFLATE / zlib / gzip decoder: feed input and take output in pieces of any size.
///
/// All memory (a 32 KiB window and the code tables) is reserved by [`Inflater::new`]; gzip header fields kept for
/// [`Inflater::header`] are bounded by [`Limits::max_header`](super::Limits::max_header).
///
/// ```
/// use brightkiln::compress::{Format, InflateOptions, Inflater, Status};
///
/// let z = [0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x06, 0x2c, 0x02, 0x15];
/// let mut inf = Inflater::new(&InflateOptions::new(Format::Zlib));
/// let (mut out, mut buf) = (Vec::new(), [0u8; 2]);
/// let mut input = &z[..];
/// loop {
///     // one input byte at a time, two output bytes at a time
///     let p = inf.decompress(&input[..input.len().min(1)], &mut buf).unwrap();
///     input = &input[p.consumed..];
///     out.extend_from_slice(&buf[..p.written]);
///     if p.status == Status::Done {
///         break;
///     }
/// }
/// assert_eq!(out, b"hello");
/// inf.finish().unwrap();
/// ```
pub struct Inflater {
    opts: InflateOptions,
    fmt: Format,
    st: St,
    failed: Option<CompressError>,
    bitbuf: u64,
    bitcnt: u32,
    total_in: u64,
    total_out: u64,
    // window history
    win: Vec<u8>,
    wpos: usize,
    hist: u64,
    // block state
    last: bool,
    fixed: bool,
    len: u32,
    dist: u32,
    sym: u32,
    idx: usize,
    nlit: usize,
    ndist: usize,
    nclen: usize,
    lens: [u8; 320],
    lit: Table,
    dst: Table,
    clen: Table,
    flit: Table,
    fdst: Table,
    // checks
    check: u32,
    member_out: u32,
    gflags: u8,
    hcrc: u32,
    gcur: GzipHeader,
    header: Option<GzipHeader>,
}

struct Cur<'a, 'b> {
    inp: &'a [u8],
    pos: usize,
    out: &'b mut [u8],
    o: usize,
    /// Where this call's not-yet-checksummed output starts.
    sum_from: usize,
}

type R<T> = Result<T, CompressError>;

impl Inflater {
    /// A decoder with the given options.
    pub fn new(opts: &InflateOptions) -> Inflater {
        let mut flit = Table::new(9, 288);
        let mut fl = [8u8; 288];
        fl[144..256].fill(9);
        fl[256..280].fill(7);
        flit.build(&fl, false).expect("fixed literal code");
        let mut fdst = Table::new(5, 32);
        fdst.build(&[5u8; 32], false).expect("fixed distance code");
        let mut inf = Inflater {
            opts: opts.clone(),
            fmt: opts.format,
            st: St::Start,
            failed: None,
            bitbuf: 0,
            bitcnt: 0,
            total_in: 0,
            total_out: 0,
            win: vec![0; WSIZE],
            wpos: 0,
            hist: 0,
            last: false,
            fixed: false,
            len: 0,
            dist: 0,
            sym: 0,
            idx: 0,
            nlit: 0,
            ndist: 0,
            nclen: 0,
            lens: [0; 320],
            lit: Table::new(10, 288),
            dst: Table::new(8, 32),
            clen: Table::new(7, 19),
            flit,
            fdst,
            check: 0,
            member_out: 0,
            gflags: 0,
            hcrc: 0,
            gcur: GzipHeader::default(),
            header: None,
        };
        inf.reset();
        inf
    }

    /// Starts over with the same options, as if just made.
    pub fn reset(&mut self) {
        self.fmt = self.opts.format;
        self.st = St::Start;
        self.failed = None;
        self.bitbuf = 0;
        self.bitcnt = 0;
        self.total_in = 0;
        self.total_out = 0;
        self.header = None;
        self.wpos = 0;
        self.hist = 0;
        if self.fmt == Format::Raw {
            self.load_dictionary();
        }
    }

    fn load_dictionary(&mut self) {
        if let Some(d) = self.opts.dictionary.take() {
            self.put_window(&d);
            self.hist = d.len() as u64;
            self.opts.dictionary = Some(d);
        }
    }

    /// The first gzip member's header, once it has been read.
    pub fn header(&self) -> Option<&GzipHeader> {
        self.header.as_ref()
    }

    /// Input bytes used so far.
    pub fn total_in(&self) -> u64 {
        self.total_in
    }

    /// Output bytes written so far.
    pub fn total_out(&self) -> u64 {
        self.total_out
    }

    /// The error that stopped decoding, once found (it may not have been returned yet: see
    /// [`Inflater::decompress`]).
    pub(crate) fn error(&self) -> Option<&CompressError> {
        self.failed.as_ref()
    }

    /// Whether the stream is complete (for gzip with every member, whether the input so far ends at a member's
    /// end).
    pub fn is_done(&self) -> bool {
        self.failed.is_none() && matches!(self.st, St::Done | St::MemberEnd)
    }

    /// Checks that the stream is complete, after the last input has been given: an [`ErrorKind::Truncated`] error
    /// if it is not (or the error that stopped decoding).
    pub fn finish(&self) -> Result<(), CompressError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        if self.is_done() {
            Ok(())
        } else {
            Err(CompressError::new(ErrorKind::Truncated, self.total_in, "the compressed data ends too early"))
        }
    }

    /// Decodes as much of `input` into `output` as fits.
    ///
    /// Returns how many input bytes were used and output bytes written, and why it stopped. Input not used must be
    /// given again in the next call. Once an error is returned, every later call returns it again.
    ///
    /// Output written before an error is never lost: a call that wrote bytes and then found an error returns those
    /// bytes with [`Status::OutputFull`] (call again), and the next call (or [`Inflater::finish`]) returns the
    /// error. So the bytes before an error are the same however the input is cut into pieces.
    pub fn decompress(&mut self, input: &[u8], output: &mut [u8]) -> Result<Progress, CompressError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        let room = (self.opts.limits.max_output.saturating_sub(self.total_out)).min(output.len() as u64) as usize;
        let limited = room < output.len();
        let mut c = Cur { inp: input, pos: 0, out: &mut output[..room], o: 0, sum_from: 0 };
        let mut res = self.run(&mut c);
        if let Ok(Status::OutputFull) = res {
            if limited {
                res = Err(self.err(&c, ErrorKind::Limit, "the output is larger than the limits allow"));
            }
        }
        // Give back whole bytes taken into the bit buffer but not used (only ones taken in this call). When more
        // input is needed, every byte held is part of the field being read, so they are kept.
        let keep = matches!(res, Ok(Status::NeedInput));
        let give = if keep { 0 } else { ((self.bitcnt / 8) as usize).min(c.pos) };
        c.pos -= give;
        self.bitcnt -= give as u32 * 8;
        if self.bitcnt < 64 {
            self.bitbuf &= (1u64 << self.bitcnt) - 1;
        }
        self.sum(&mut c);
        self.total_in += c.pos as u64;
        self.total_out += c.o as u64;
        match res {
            Ok(status) => Ok(Progress { consumed: c.pos, written: c.o, status }),
            Err(e) => {
                self.failed = Some(e.clone());
                if c.o > 0 {
                    // the bytes before the error first; the error comes with the next call
                    return Ok(Progress { consumed: c.pos, written: c.o, status: Status::OutputFull });
                }
                Err(e)
            }
        }
    }

    fn err(&self, c: &Cur, kind: ErrorKind, msg: &str) -> CompressError {
        let at = (self.total_in + c.pos as u64).saturating_sub(self.bitcnt as u64 / 8);
        CompressError::new(kind, at, msg)
    }

    /// Adds this call's new output to the running checksum.
    fn sum(&mut self, c: &mut Cur) {
        let new = &c.out[c.sum_from..c.o];
        match self.fmt {
            Format::Zlib => self.check = adler32_update(self.check, new),
            Format::Gzip => self.check = crc32_update(self.check, new),
            _ => {}
        }
        self.member_out = self.member_out.wrapping_add(new.len() as u32);
        c.sum_from = c.o;
    }

    #[inline]
    fn pull(&mut self, c: &mut Cur) -> bool {
        if c.pos < c.inp.len() {
            self.bitbuf |= (c.inp[c.pos] as u64) << self.bitcnt;
            self.bitcnt += 8;
            c.pos += 1;
            true
        } else {
            false
        }
    }

    #[inline]
    fn need(&mut self, c: &mut Cur, n: u32) -> bool {
        while self.bitcnt < n {
            if !self.pull(c) {
                return false;
            }
        }
        true
    }

    #[inline]
    fn fill(&mut self, c: &mut Cur) {
        while self.bitcnt <= 56 && c.pos < c.inp.len() {
            self.bitbuf |= (c.inp[c.pos] as u64) << self.bitcnt;
            self.bitcnt += 8;
            c.pos += 1;
        }
    }

    #[inline]
    fn bits(&mut self, n: u32) -> u32 {
        let v = (self.bitbuf & ((1u64 << n) - 1)) as u32;
        self.bitbuf >>= n;
        self.bitcnt -= n;
        v
    }

    fn align(&mut self) {
        let r = self.bitcnt % 8;
        self.bits(r);
    }

    fn put_window(&mut self, bytes: &[u8]) {
        let bytes = &bytes[bytes.len().saturating_sub(WSIZE)..];
        let mut done = 0;
        while done < bytes.len() {
            let at = self.wpos & WMASK;
            let n = (WSIZE - at).min(bytes.len() - done);
            self.win[at..at + n].copy_from_slice(&bytes[done..done + n]);
            self.wpos = self.wpos.wrapping_add(n);
            done += n;
        }
    }

    /// Reads one header byte, adding it to the gzip header CRC.
    fn hbyte(&mut self, c: &mut Cur) -> Option<u8> {
        if !self.need(c, 8) {
            return None;
        }
        let b = self.bits(8) as u8;
        self.hcrc = crc32_update(self.hcrc, &[b]);
        Some(b)
    }

    fn start_member(&mut self) {
        self.check = if self.fmt == Format::Zlib { 1 } else { 0 };
        self.member_out = 0;
    }

    fn run(&mut self, c: &mut Cur) -> R<Status> {
        loop {
            match self.st {
                St::Start => {
                    if self.fmt == Format::Auto {
                        if !self.need(c, 8) {
                            return Ok(Status::NeedInput);
                        }
                        self.fmt = if self.bitbuf & 0xFF == 0x1F { Format::Gzip } else { Format::Zlib };
                    }
                    self.start_member();
                    self.st = match self.fmt {
                        Format::Zlib => St::ZHead,
                        Format::Gzip => {
                            self.idx = 0;
                            self.hcrc = 0;
                            self.gcur = GzipHeader::default();
                            St::GHead
                        }
                        _ => St::Block,
                    };
                }
                St::ZHead => {
                    if !self.need(c, 16) {
                        return Ok(Status::NeedInput);
                    }
                    let (cmf, flg) = (self.bitbuf & 0xFF, (self.bitbuf >> 8) & 0xFF);
                    if cmf & 0x0F != 8 {
                        return Err(self.err(c, ErrorKind::Format, "not a zlib stream (unknown compression method)"));
                    }
                    if cmf >> 4 > 7 {
                        return Err(self.err(c, ErrorKind::Format, "zlib window size is too large"));
                    }
                    if (cmf * 256 + flg) % 31 != 0 {
                        return Err(self.err(c, ErrorKind::Format, "not a zlib stream (header check failed)"));
                    }
                    self.bits(16);
                    if flg & 0x20 != 0 {
                        self.st = St::ZDict;
                    } else {
                        self.st = St::Block;
                    }
                }
                St::ZDict => {
                    if !self.need(c, 32) {
                        return Ok(Status::NeedInput);
                    }
                    let id = self.bits(32).swap_bytes();
                    let Some(d) = self.opts.dictionary.take() else {
                        return Err(self.err(c, ErrorKind::Dictionary, "the zlib stream needs a preset dictionary"));
                    };
                    let ok = adler32_update(1, &d) == id;
                    self.opts.dictionary = Some(d);
                    if !ok {
                        return Err(self.err(c, ErrorKind::Dictionary, "the preset dictionary does not match"));
                    }
                    self.load_dictionary();
                    self.st = St::Block;
                }
                St::GHead => {
                    while self.idx < 10 {
                        if !self.need(c, 8) {
                            return Ok(Status::NeedInput);
                        }
                        // checked before it is taken, so errors point at the byte itself
                        let b = (self.bitbuf & 0xFF) as u8;
                        let bad = match self.idx {
                            0 => b != 0x1F,
                            1 => b != 0x8B,
                            _ => false,
                        };
                        if bad {
                            return Err(self.err(c, ErrorKind::Format, "not a gzip stream (bad magic bytes)"));
                        }
                        match self.idx {
                            2 if b != 8 => {
                                return Err(self.err(c, ErrorKind::Format, "unknown gzip compression method"));
                            }
                            3 if b & 0xE0 != 0 => {
                                return Err(self.err(c, ErrorKind::Format, "reserved gzip flags are set"));
                            }
                            3 => {
                                self.gflags = b;
                                self.gcur.text = b & 1 != 0;
                            }
                            4..=7 => self.gcur.mtime |= (b as u32) << (8 * (self.idx - 4)),
                            9 => self.gcur.os = b,
                            _ => {}
                        }
                        self.hbyte(c);
                        self.idx += 1;
                    }
                    self.idx = 0;
                    self.st = St::GExtraLen;
                }
                St::GExtraLen => {
                    if self.gflags & 4 == 0 {
                        self.st = St::GName;
                        continue;
                    }
                    while self.idx < 2 {
                        let Some(b) = self.hbyte(c) else { return Ok(Status::NeedInput) };
                        if self.idx == 0 {
                            self.len = b as u32;
                        } else {
                            self.len |= (b as u32) << 8;
                        }
                        self.idx += 1;
                    }
                    if self.len as usize > self.opts.limits.max_header {
                        return Err(self.err(
                            c,
                            ErrorKind::Limit,
                            "a gzip header field is longer than the limits allow",
                        ));
                    }
                    self.gcur.extra = Some(Vec::new());
                    self.st = St::GExtra;
                }
                St::GExtra => {
                    while self.len > 0 {
                        let Some(b) = self.hbyte(c) else { return Ok(Status::NeedInput) };
                        if let Some(x) = self.gcur.extra.as_mut() {
                            x.push(b);
                        }
                        self.len -= 1;
                    }
                    self.st = St::GName;
                }
                St::GName | St::GComment => {
                    let name = self.st == St::GName;
                    if self.gflags & if name { 8 } else { 16 } != 0 {
                        loop {
                            let Some(b) = self.hbyte(c) else { return Ok(Status::NeedInput) };
                            let field = if name { &mut self.gcur.name } else { &mut self.gcur.comment };
                            let v = field.get_or_insert_with(Vec::new);
                            if b == 0 {
                                break;
                            }
                            if v.len() >= self.opts.limits.max_header {
                                return Err(self.err(
                                    c,
                                    ErrorKind::Limit,
                                    "a gzip header field is longer than the limits allow",
                                ));
                            }
                            v.push(b);
                        }
                    }
                    self.st = if name { St::GComment } else { St::GHcrc };
                }
                St::GHcrc => {
                    if self.gflags & 2 != 0 {
                        let want = self.hcrc & 0xFFFF;
                        if !self.need(c, 16) {
                            return Ok(Status::NeedInput);
                        }
                        if self.bits(16) != want {
                            return Err(self.err(c, ErrorKind::Checksum, "the gzip header checksum does not match"));
                        }
                    }
                    if self.header.is_none() {
                        self.header = Some(std::mem::take(&mut self.gcur));
                    }
                    self.wpos = 0;
                    self.hist = 0;
                    self.st = St::Block;
                }
                St::Block => {
                    if !self.need(c, 3) {
                        return Ok(Status::NeedInput);
                    }
                    self.last = self.bits(1) == 1;
                    match self.bits(2) {
                        0 => {
                            self.align();
                            self.st = St::StoredLen;
                        }
                        1 => {
                            self.fixed = true;
                            self.st = St::Codes;
                        }
                        2 => {
                            self.fixed = false;
                            self.st = St::DynHead;
                        }
                        _ => return Err(self.err(c, ErrorKind::Format, "invalid block type")),
                    }
                }
                St::StoredLen => {
                    if !self.need(c, 32) {
                        return Ok(Status::NeedInput);
                    }
                    let (len, nlen) = (self.bitbuf & 0xFFFF, (self.bitbuf >> 16) & 0xFFFF);
                    if len != !nlen & 0xFFFF {
                        return Err(self.err(c, ErrorKind::Format, "stored block length check failed"));
                    }
                    self.bits(32);
                    self.len = len as u32;
                    self.st = St::Stored;
                }
                St::Stored => {
                    while self.len > 0 && self.bitcnt >= 8 {
                        if c.o == c.out.len() {
                            return Ok(Status::OutputFull);
                        }
                        let b = self.bits(8) as u8;
                        c.out[c.o] = b;
                        c.o += 1;
                        self.put_window(&[b]);
                        self.hist += 1;
                        self.len -= 1;
                    }
                    let n = (self.len as usize).min(c.inp.len() - c.pos).min(c.out.len() - c.o);
                    if n > 0 {
                        c.out[c.o..c.o + n].copy_from_slice(&c.inp[c.pos..c.pos + n]);
                        let (a, b) = (c.o, c.o + n);
                        c.pos += n;
                        c.o += n;
                        let mut k = a;
                        while k < b {
                            let at = self.wpos & WMASK;
                            let m = (WSIZE - at).min(b - k);
                            self.win[at..at + m].copy_from_slice(&c.out[k..k + m]);
                            self.wpos = self.wpos.wrapping_add(m);
                            k += m;
                        }
                        self.hist += n as u64;
                        self.len -= n as u32;
                    }
                    if self.len > 0 {
                        return Ok(if c.o == c.out.len() { Status::OutputFull } else { Status::NeedInput });
                    }
                    self.st = self.after_block();
                }
                St::DynHead => {
                    if !self.need(c, 14) {
                        return Ok(Status::NeedInput);
                    }
                    self.nlit = self.bits(5) as usize + 257;
                    self.ndist = self.bits(5) as usize + 1;
                    self.nclen = self.bits(4) as usize + 4;
                    if self.nlit > 286 || self.ndist > 30 {
                        return Err(self.err(c, ErrorKind::Format, "too many length or distance codes"));
                    }
                    self.lens = [0; 320];
                    self.idx = 0;
                    self.st = St::DynClen;
                }
                St::DynClen => {
                    while self.idx < self.nclen {
                        if !self.need(c, 3) {
                            return Ok(Status::NeedInput);
                        }
                        self.lens[CLEN_ORDER[self.idx]] = self.bits(3) as u8;
                        self.idx += 1;
                    }
                    let l = self.lens;
                    if self.clen.build(&l[..19], false).is_err() {
                        return Err(self.err(c, ErrorKind::Format, "invalid code length code"));
                    }
                    self.lens = [0; 320];
                    self.idx = 0;
                    self.st = St::DynLens;
                }
                St::DynLens => {
                    let total = self.nlit + self.ndist;
                    while self.idx < total {
                        let (sym, l) = loop {
                            match self.clen.decode(self.bitbuf, self.bitcnt) {
                                Dec::Hit(s, l) => break (s, l),
                                Dec::More => {
                                    if !self.pull(c) {
                                        return Ok(Status::NeedInput);
                                    }
                                }
                                Dec::Bad => return Err(self.err(c, ErrorKind::Format, "invalid code length code")),
                            }
                        };
                        let (extra, base) = match sym {
                            16 => (2, 3),
                            17 => (3, 3),
                            18 => (7, 11),
                            _ => (0, 0),
                        };
                        if !self.need(c, l + extra) {
                            return Ok(Status::NeedInput);
                        }
                        self.bits(l);
                        if sym < 16 {
                            self.lens[self.idx] = sym as u8;
                            self.idx += 1;
                            continue;
                        }
                        let n = base + self.bits(extra) as usize;
                        let v = if sym == 16 {
                            if self.idx == 0 {
                                return Err(self.err(
                                    c,
                                    ErrorKind::Format,
                                    "repeated code length with no previous one",
                                ));
                            }
                            self.lens[self.idx - 1]
                        } else {
                            0
                        };
                        if self.idx + n > total {
                            return Err(self.err(c, ErrorKind::Format, "code lengths run past the end"));
                        }
                        self.lens[self.idx..self.idx + n].fill(v);
                        self.idx += n;
                    }
                    if self.lens[256] == 0 {
                        return Err(self.err(c, ErrorKind::Format, "the block has no end-of-block code"));
                    }
                    let l = self.lens;
                    if self.lit.build(&l[..self.nlit], true).is_err() {
                        return Err(self.err(c, ErrorKind::Format, "invalid literal/length code lengths"));
                    }
                    if self.dst.build(&l[self.nlit..total], true).is_err() {
                        return Err(self.err(c, ErrorKind::Format, "invalid distance code lengths"));
                    }
                    self.st = St::Codes;
                }
                St::Codes => loop {
                    self.fill(c);
                    let t = if self.fixed { &self.flit } else { &self.lit };
                    let (sym, l) = match t.decode(self.bitbuf, self.bitcnt) {
                        Dec::Hit(s, l) => (s, l),
                        Dec::More => return Ok(Status::NeedInput),
                        Dec::Bad => {
                            return Err(self.err(c, ErrorKind::Format, "invalid literal/length code"));
                        }
                    };
                    if sym < 256 {
                        if c.o == c.out.len() {
                            return Ok(Status::OutputFull);
                        }
                        self.bits(l);
                        c.out[c.o] = sym as u8;
                        c.o += 1;
                        self.win[self.wpos & WMASK] = sym as u8;
                        self.wpos = self.wpos.wrapping_add(1);
                        self.hist += 1;
                        continue;
                    }
                    self.bits(l);
                    if sym == 256 {
                        self.st = self.after_block();
                        break;
                    }
                    if sym > 285 {
                        return Err(self.err(c, ErrorKind::Format, "invalid literal/length code"));
                    }
                    self.sym = sym - 257;
                    self.st = St::LenExtra;
                    break;
                },
                St::LenExtra => {
                    let e = LEXT[self.sym as usize] as u32;
                    if !self.need(c, e) {
                        return Ok(Status::NeedInput);
                    }
                    self.len = LBASE[self.sym as usize] as u32 + self.bits(e);
                    self.st = St::Dist;
                }
                St::Dist => {
                    let (sym, l) = loop {
                        let t = if self.fixed { &self.fdst } else { &self.dst };
                        match t.decode(self.bitbuf, self.bitcnt) {
                            Dec::Hit(s, l) => break (s, l),
                            Dec::More => {
                                if !self.pull(c) {
                                    return Ok(Status::NeedInput);
                                }
                            }
                            Dec::Bad => return Err(self.err(c, ErrorKind::Format, "invalid distance code")),
                        }
                    };
                    if sym > 29 {
                        return Err(self.err(c, ErrorKind::Format, "invalid distance code"));
                    }
                    self.bits(l);
                    self.sym = sym;
                    self.st = St::DistExtra;
                }
                St::DistExtra => {
                    let e = DEXT[self.sym as usize] as u32;
                    if !self.need(c, e) {
                        return Ok(Status::NeedInput);
                    }
                    self.dist = DBASE[self.sym as usize] as u32 + self.bits(e);
                    if self.dist as u64 > self.hist.min(WSIZE as u64) {
                        return Err(self.err(c, ErrorKind::Format, "distance too far back"));
                    }
                    self.st = St::Copy;
                }
                St::Copy => {
                    let n = (self.len as usize).min(c.out.len() - c.o);
                    let d = self.dist as usize;
                    for k in c.o..c.o + n {
                        let b = self.win[self.wpos.wrapping_sub(d) & WMASK];
                        self.win[self.wpos & WMASK] = b;
                        self.wpos = self.wpos.wrapping_add(1);
                        c.out[k] = b;
                    }
                    c.o += n;
                    self.hist += n as u64;
                    self.len -= n as u32;
                    if self.len > 0 {
                        return Ok(Status::OutputFull);
                    }
                    self.st = St::Codes;
                }
                St::Trailer => {
                    let need = match self.fmt {
                        Format::Zlib => 32,
                        _ => 64,
                    };
                    if !self.need(c, need) {
                        return Ok(Status::NeedInput);
                    }
                    self.sum(c);
                    if self.fmt == Format::Zlib {
                        if self.bits(32).swap_bytes() != self.check {
                            return Err(self.err(c, ErrorKind::Checksum, "the zlib checksum does not match"));
                        }
                        self.st = St::Done;
                    } else {
                        if self.bits(32) != self.check {
                            return Err(self.err(c, ErrorKind::Checksum, "the gzip checksum does not match"));
                        }
                        if self.bits(32) != self.member_out {
                            return Err(self.err(c, ErrorKind::Checksum, "the gzip size does not match"));
                        }
                        self.st = if self.opts.all_members { St::MemberEnd } else { St::Done };
                    }
                }
                St::MemberEnd => {
                    if !self.need(c, 8) {
                        return Ok(Status::Done);
                    }
                    if self.bitbuf & 0xFF != 0x1F {
                        return Err(self.err(c, ErrorKind::Format, "data after the end of the gzip stream"));
                    }
                    self.st = St::Start;
                }
                St::Done => return Ok(Status::Done),
            }
        }
    }

    /// Whether the wrapper turned out to be raw or zlib (no further members can follow).
    pub(crate) fn fmt_is_raw_or_zlib(&self) -> bool {
        matches!(self.fmt, Format::Raw | Format::Zlib)
    }

    fn after_block(&mut self) -> St {
        if !self.last {
            return St::Block;
        }
        self.align();
        match self.fmt {
            Format::Raw => St::Done,
            _ => St::Trailer,
        }
    }
}

/// Inflates a whole stream with the default options for `format`.
///
/// ```
/// use brightkiln::compress::{inflate, ErrorKind, Format};
///
/// // a raw stored block holding "hi"
/// assert_eq!(inflate(&[0x01, 0x02, 0x00, 0xFD, 0xFF, b'h', b'i'], Format::Raw).unwrap(), b"hi");
/// // the same, cut short
/// assert_eq!(inflate(&[0x01, 0x02, 0x00, 0xFD, 0xFF, b'h'], Format::Raw).unwrap_err().kind, ErrorKind::Truncated);
/// ```
pub fn inflate(input: &[u8], format: Format) -> Result<Vec<u8>, CompressError> {
    inflate_with(input, &InflateOptions::new(format))
}

/// Inflates a whole stream. Data after the end of the stream is an error (except after the first gzip member when
/// [`InflateOptions::all_members`] is off).
///
/// ```
/// use brightkiln::compress::{inflate_with, Format, InflateOptions};
///
/// // a raw stream that copies from a preset dictionary: fixed block, length 3 at distance 3, end
/// let opts = InflateOptions { dictionary: Some(b"abc".to_vec()), ..InflateOptions::new(Format::Raw) };
/// assert_eq!(inflate_with(&[0x03, 0x22, 0x00], &opts).unwrap(), b"abc");
/// ```
pub fn inflate_with(input: &[u8], opts: &InflateOptions) -> Result<Vec<u8>, CompressError> {
    inflate_run(input, opts, &Runner::default())
}

/// [`inflate_with`] with a [`Runner`]'s cancel flag (its threads are not used): with a flag, the work goes in steps
/// of at most 256 KiB of output and 1 MiB of input, and once the flag is set it stops with
/// [`ErrorKind::Cancelled`]. The result is the same as [`inflate_with`]'s.
///
/// ```
/// use brightkiln::compress::{deflate, inflate_on, ErrorKind, Format, InflateOptions};
/// use brightkiln::Runner;
/// use std::sync::{atomic::AtomicBool, Arc};
///
/// let z = deflate(&[7u8; 100_000], Format::Zlib, 6).unwrap();
/// let stop = Arc::new(AtomicBool::new(false));
/// let run = Runner::new(1).with_cancel(stop.clone());
/// assert_eq!(inflate_on(&z, &InflateOptions::new(Format::Zlib), &run).unwrap(), vec![7u8; 100_000]);
/// stop.store(true, std::sync::atomic::Ordering::Relaxed);
/// let e = inflate_on(&z, &InflateOptions::new(Format::Zlib), &run).unwrap_err();
/// assert_eq!(e.kind, ErrorKind::Cancelled);
/// ```
pub fn inflate_on(input: &[u8], opts: &InflateOptions, runner: &Runner) -> Result<Vec<u8>, CompressError> {
    inflate_run(input, opts, runner)
}

/// Output and input steps of [`inflate_on`] with a cancel flag.
const CANCEL_OUT_STEP: usize = 256 << 10;
const CANCEL_IN_STEP: usize = 1 << 20;

fn inflate_run(input: &[u8], opts: &InflateOptions, runner: &Runner) -> Result<Vec<u8>, CompressError> {
    let (out_step, in_step) =
        if runner.has_cancel() { (CANCEL_OUT_STEP, CANCEL_IN_STEP) } else { (usize::MAX, usize::MAX) };
    let mut inf = Inflater::new(opts);
    let mut out: Vec<u8> = Vec::new();
    let mut at = 0;
    let mut chunk = (input.len().saturating_mul(4)).clamp(1 << 12, 1 << 24);
    loop {
        if runner.cancelled() {
            return Err(CompressError::new(ErrorKind::Cancelled, inf.total_in(), "cancelled"));
        }
        let len = out.len();
        let grow = (chunk as u64).min(opts.limits.max_output.saturating_sub(len as u64).saturating_add(1)) as usize;
        let grow = grow.min(out_step);
        if out.try_reserve(grow).is_err() {
            return Err(CompressError::new(ErrorKind::Limit, inf.total_in(), "out of memory for the output"));
        }
        out.resize(len + grow, 0);
        let end = at + (input.len() - at).min(in_step);
        let p = inf.decompress(&input[at..end], &mut out[len..])?;
        at += p.consumed;
        out.truncate(len + p.written);
        match p.status {
            // a gzip member ended exactly where this step's input did: the next step sees what follows
            Status::Done if at == end && end < input.len() => {}
            Status::Done => {
                let first_member_only = inf.fmt == Format::Gzip && !opts.all_members;
                if at < input.len() && !first_member_only {
                    return Err(CompressError::new(ErrorKind::Format, at as u64, "data after the end of the stream"));
                }
                return Ok(out);
            }
            Status::NeedInput if at < input.len() => {}
            Status::NeedInput => {
                inf.finish()?;
            }
            Status::OutputFull => {
                if let Some(e) = &inf.failed {
                    return Err(e.clone());
                }
                chunk = chunk.saturating_mul(2).min(1 << 26)
            }
        }
    }
}
