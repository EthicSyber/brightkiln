//! Inflate: hand-built known streams, wrappers, limits, damaged input, streaming in pieces.
#![allow(clippy::needless_range_loop)]

use std::io::Read;

use brightkiln::compress::{
    adler32_update, crc32_update, inflate, inflate_with, CompressError, ErrorKind, Format, InflateOptions,
    InflateReader, Inflater, Limits, Status,
};
use proptest::prelude::*;

// ---------- a tiny DEFLATE writer for building test streams by hand ----------

#[derive(Default)]
struct BitW {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitW {
    fn put(&mut self, v: u32, bits: u32) {
        self.acc |= (v as u64) << self.n;
        self.n += bits;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }
    /// A Huffman code, most significant bit first.
    fn code(&mut self, code: u32, len: u32) {
        for i in (0..len).rev() {
            self.put((code >> i) & 1, 1);
        }
    }
    fn align(&mut self) {
        if self.n > 0 {
            self.put(0, 8 - self.n);
        }
    }
    fn finish(mut self) -> Vec<u8> {
        self.align();
        self.out
    }
}

fn canonical(lens: &[u8]) -> Vec<u32> {
    let mut count = [0u32; 16];
    for &l in lens {
        count[l as usize] += 1;
    }
    count[0] = 0;
    let mut next = [0u32; 16];
    let mut code = 0;
    for b in 1..16 {
        code = (code + count[b - 1]) << 1;
        next[b] = code;
    }
    lens.iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let c = next[l as usize];
            next[l as usize] += 1;
            c
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum Tok {
    Lit(u8),
    Copy(u16, u16),
}

const LBASE: [u16; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEXT: [u32; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DEXT: [u32; 30] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

fn len_sym(len: u16) -> usize {
    if len == 258 {
        return 28;
    }
    (0..29).rev().find(|&i| LBASE[i] <= len).unwrap()
}

fn dist_sym(d: u16) -> usize {
    (0..30).rev().find(|&i| DBASE[i] <= d).unwrap()
}

fn fixed_lens() -> (Vec<u8>, Vec<u8>) {
    let mut l = vec![8u8; 288];
    l[144..256].fill(9);
    l[256..280].fill(7);
    (l, vec![5u8; 30])
}

/// Literal/length lengths (286) and distance lengths (30) that are complete and use every symbol.
fn even_lens() -> (Vec<u8>, Vec<u8>) {
    let mut l = vec![8u8; 286];
    l[226..].fill(9);
    let mut d = vec![5u8; 30];
    d[..2].fill(4);
    (l, d)
}

fn write_tokens(w: &mut BitW, toks: &[Tok], lit: &[u8], dist: &[u8]) {
    let (lc, dc) = (canonical(lit), canonical(dist));
    for &t in toks {
        match t {
            Tok::Lit(b) => w.code(lc[b as usize], lit[b as usize] as u32),
            Tok::Copy(len, d) => {
                let s = len_sym(len);
                w.code(lc[257 + s], lit[257 + s] as u32);
                w.put((len - LBASE[s]) as u32, LEXT[s]);
                let s = dist_sym(d);
                w.code(dc[s], dist[s] as u32);
                w.put((d - DBASE[s]) as u32, DEXT[s]);
            }
        }
    }
    w.code(lc[256], lit[256] as u32);
}

/// A fixed-code block.
fn fixed_block(w: &mut BitW, toks: &[Tok], last: bool) {
    w.put(last as u32, 1);
    w.put(1, 2);
    let (l, d) = fixed_lens();
    write_tokens(w, toks, &l, &d);
}

/// A dynamic block with the given code lengths; `repeats` uses code-length codes 16, 17 and 18.
fn dynamic_block(w: &mut BitW, toks: &[Tok], lit: &[u8], dist: &[u8], last: bool, repeats: bool) {
    w.put(last as u32, 1);
    w.put(2, 2);
    w.put(lit.len() as u32 - 257, 5);
    w.put(dist.len() as u32 - 1, 5);
    w.put(15, 4);
    // every code-length symbol present: 13 of length 4, 6 of length 5
    let mut cl = [4u8; 19];
    for s in [11, 4, 12, 3, 13, 2] {
        cl[s] = 5;
    }
    for &s in &ORDER {
        w.put(cl[s] as u32, 3);
    }
    let cc = canonical(&cl);
    let all: Vec<u8> = lit.iter().chain(dist.iter()).copied().collect();
    let mut i = 0;
    while i < all.len() {
        let v = all[i];
        let mut run = 1;
        while i + run < all.len() && all[i + run] == v {
            run += 1;
        }
        if repeats && v == 0 && run >= 11 {
            let n = run.min(138);
            w.code(cc[18], cl[18] as u32);
            w.put(n as u32 - 11, 7);
            i += n;
        } else if repeats && v == 0 && run >= 3 {
            let n = run.min(10);
            w.code(cc[17], cl[17] as u32);
            w.put(n as u32 - 3, 3);
            i += n;
        } else if repeats && i > 0 && all[i - 1] == v && run >= 3 {
            let n = run.min(6);
            w.code(cc[16], cl[16] as u32);
            w.put(n as u32 - 3, 2);
            i += n;
        } else {
            w.code(cc[v as usize], cl[v as usize] as u32);
            i += 1;
        }
    }
    write_tokens(w, toks, lit, dist);
}

fn stored_block(w: &mut BitW, data: &[u8], last: bool) {
    w.put(last as u32, 1);
    w.put(0, 2);
    w.align();
    let n = data.len() as u32;
    w.put(n, 16);
    w.put(!n & 0xFFFF, 16);
    for &b in data {
        w.put(b as u32, 8);
    }
}

fn expand(toks: &[Tok], dict: &[u8]) -> Vec<u8> {
    let mut v = dict.to_vec();
    for &t in toks {
        match t {
            Tok::Lit(b) => v.push(b),
            Tok::Copy(len, d) => {
                for _ in 0..len {
                    v.push(v[v.len() - d as usize]);
                }
            }
        }
    }
    v.split_off(dict.len())
}

fn wrap(raw: Vec<u8>, data: &[u8], format: Format) -> Vec<u8> {
    match format {
        Format::Zlib => {
            let mut v = vec![0x78, 0x9C];
            v.extend(raw);
            v.extend(adler32_update(1, data).to_be_bytes());
            v
        }
        Format::Gzip => {
            let mut v = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 0, 255];
            v.extend(raw);
            v.extend(crc32_update(0, data).to_le_bytes());
            v.extend((data.len() as u32).to_le_bytes());
            v
        }
        _ => raw,
    }
}

/// Raw stored blocks of at most `block` bytes (an empty final block when `data` is empty).
fn stored_raw(data: &[u8], block: usize) -> Vec<u8> {
    let mut w = BitW::default();
    let chunks: Vec<&[u8]> = data.chunks(block.clamp(1, 65535)).collect();
    if chunks.is_empty() {
        stored_block(&mut w, &[], true);
    }
    for (i, c) in chunks.iter().enumerate() {
        stored_block(&mut w, c, i + 1 == chunks.len());
    }
    w.finish()
}

/// Decodes with input and output in pieces of the given sizes.
fn pieces(stream: &[u8], opts: &InflateOptions, inp: usize, outp: usize) -> Result<Vec<u8>, CompressError> {
    let mut inf = Inflater::new(opts);
    let (mut out, mut buf) = (Vec::new(), vec![0u8; outp]);
    let mut at = 0;
    loop {
        let end = (at + inp).min(stream.len());
        let p = inf.decompress(&stream[at..end], &mut buf)?;
        at += p.consumed;
        out.extend_from_slice(&buf[..p.written]);
        let stuck = p.consumed == 0 && p.written == 0;
        match p.status {
            Status::Done if at == stream.len() => break,
            Status::Done if stuck => {
                return Err(CompressError::new(ErrorKind::Format, at as u64, "data after the end of the stream"));
            }
            Status::NeedInput if at == stream.len() => {
                inf.finish()?;
                unreachable!("finish passed while more input was wanted");
            }
            Status::OutputFull => assert!(p.written > 0 || outp == 0, "no room made no progress"),
            _ => {}
        }
    }
    inf.finish()?;
    assert_eq!(inf.total_in(), stream.len() as u64);
    assert_eq!(inf.total_out(), out.len() as u64);
    Ok(out)
}

fn fmt_of(i: u8) -> Format {
    [Format::Raw, Format::Zlib, Format::Gzip][i as usize % 3]
}

// ---------- known streams ----------

#[test]
fn known_streams() {
    // stored (zlib)
    let z = [0x78, 0x01, 0x01, 0x03, 0x00, 0xFC, 0xFF, b'a', b'b', b'c', 0x02, 0x4D, 0x01, 0x27];
    assert_eq!(inflate(&z, Format::Zlib).unwrap(), b"abc");
    // fixed (raw): "a"
    let mut w = BitW::default();
    fixed_block(&mut w, &[Tok::Lit(b'a')], true);
    let f = w.finish();
    assert_eq!(f, [0x4B, 0x04, 0x00]);
    assert_eq!(inflate(&f, Format::Raw).unwrap(), b"a");
    // fixed (zlib): "hello"
    let z = [0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x06, 0x2c, 0x02, 0x15];
    assert_eq!(inflate(&z, Format::Zlib).unwrap(), b"hello");
    // dictionary copy (the doc example)
    let opts = InflateOptions { dictionary: Some(b"abc".to_vec()), ..InflateOptions::new(Format::Raw) };
    let mut w = BitW::default();
    fixed_block(&mut w, &[Tok::Copy(3, 3)], true);
    let d = w.finish();
    assert_eq!(inflate_with(&d, &opts).unwrap(), b"abc");
    // dynamic, with and without repeat codes, checked byte by byte
    let toks: Vec<Tok> = b"abracadabra".iter().map(|&b| Tok::Lit(b)).chain([Tok::Copy(7, 7)]).collect();
    let want = expand(&toks, &[]);
    assert_eq!(want, b"abracadabracadabra");
    for repeats in [false, true] {
        // a complete code: a, b, r, x, y, end-of-block and length 7 (symbol 261) in 3 bits, c and d in 4
        let mut lit = vec![0u8; 262];
        for &b in b"abrxy" {
            lit[b as usize] = 3;
        }
        lit[256] = 3;
        lit[261] = 3;
        lit[b'c' as usize] = 4;
        lit[b'd' as usize] = 4;
        let mut w = BitW::default();
        dynamic_block(&mut w, &toks, &lit, &[0, 0, 0, 0, 1, 1], true, repeats);
        let s = w.finish();
        let got = inflate(&s, Format::Raw).unwrap();
        assert_eq!(got.len(), want.len());
        for i in 0..want.len() {
            assert_eq!(got[i], want[i], "byte {i}");
        }
    }
}

#[test]
fn checksums() {
    assert_eq!(crc32_update(0, b""), 0);
    assert_eq!(crc32_update(0, b"The quick brown fox jumps over the lazy dog"), 0x414F_A339);
    assert_eq!(adler32_update(1, b""), 1);
    let big = vec![0xFFu8; 100_000];
    let mut a = 1;
    for c in big.chunks(777) {
        a = adler32_update(a, c);
    }
    assert_eq!(a, adler32_update(1, &big));
}

// ---------- wrappers ----------

fn gzip_with_header(data: &[u8], flags: u8, hcrc_ok: bool) -> Vec<u8> {
    let mut h = vec![0x1F, 0x8B, 8, flags, 0x78, 0x56, 0x34, 0x12, 0, 3];
    if flags & 4 != 0 {
        h.extend([3, 0, b'x', b'y', b'z']);
    }
    if flags & 8 != 0 {
        h.extend(b"name.txt\0");
    }
    if flags & 16 != 0 {
        h.extend(b"a comment\0");
    }
    if flags & 2 != 0 {
        let c = crc32_update(0, &h) as u16 ^ if hcrc_ok { 0 } else { 1 };
        h.extend(c.to_le_bytes());
    }
    h.extend(stored_raw(data, 100));
    h.extend(crc32_update(0, data).to_le_bytes());
    h.extend((data.len() as u32).to_le_bytes());
    h
}

#[test]
fn gzip_header_fields() {
    let g = gzip_with_header(b"payload", 1 | 2 | 4 | 8 | 16, true);
    let mut inf = Inflater::new(&InflateOptions::new(Format::Auto));
    let mut buf = [0u8; 64];
    let p = inf.decompress(&g, &mut buf).unwrap();
    assert_eq!(p.status, Status::Done);
    assert_eq!(&buf[..p.written], b"payload");
    let h = inf.header().unwrap();
    assert_eq!(h.name.as_deref(), Some(&b"name.txt"[..]));
    assert_eq!(h.comment.as_deref(), Some(&b"a comment"[..]));
    assert_eq!(h.extra.as_deref(), Some(&b"xyz"[..]));
    assert_eq!((h.mtime, h.os, h.text), (0x1234_5678, 3, true));
    let e = inflate(&gzip_with_header(b"payload", 2 | 8, false), Format::Gzip).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Checksum);
    assert_eq!(e.message, "the gzip header checksum does not match");
    // a name longer than the limits allow
    let opts =
        InflateOptions { limits: Limits { max_header: 4, ..Limits::default() }, ..InflateOptions::new(Format::Gzip) };
    assert_eq!(inflate_with(&gzip_with_header(b"p", 8, true), &opts).unwrap_err().kind, ErrorKind::Limit);
    // reserved flags
    let e = inflate(&gzip_with_header(b"p", 0x20, true), Format::Gzip).unwrap_err();
    assert_eq!((e.kind, e.offset), (ErrorKind::Format, 3));
}

#[test]
fn gzip_members() {
    let mut g = wrap(stored_raw(b"one ", 3), b"one ", Format::Gzip);
    g.extend(wrap(stored_raw(b"two", 2), b"two", Format::Gzip));
    assert_eq!(inflate(&g, Format::Gzip).unwrap(), b"one two");
    for inp in 1..8 {
        assert_eq!(pieces(&g, &InflateOptions::new(Format::Auto), inp, 3).unwrap(), b"one two");
    }
    let first = InflateOptions { all_members: false, ..InflateOptions::new(Format::Gzip) };
    assert_eq!(inflate_with(&g, &first).unwrap(), b"one ");
    let mut bad = g.clone();
    bad.push(0);
    let e = inflate(&bad, Format::Gzip).unwrap_err();
    assert_eq!(
        (e.kind, e.message.as_str(), e.offset),
        (ErrorKind::Format, "data after the end of the gzip stream", g.len() as u64)
    );
    // a reader that hands out one byte at a time
    struct Slow<'a>(&'a [u8]);
    impl Read for Slow<'_> {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() || b.is_empty() {
                return Ok(0);
            }
            b[0] = self.0[0];
            self.0 = &self.0[1..];
            Ok(1)
        }
    }
    let mut s = Vec::new();
    InflateReader::new(Slow(&g), &InflateOptions::default()).read_to_end(&mut s).unwrap();
    assert_eq!(s, b"one two");
    let e = InflateReader::new(Slow(&g[..g.len() - 1]), &InflateOptions::default()).read_to_end(&mut s).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidData);
    let inner = e.get_ref().unwrap().downcast_ref::<CompressError>().unwrap();
    assert_eq!(inner.kind, ErrorKind::Truncated);
}

#[test]
fn zlib_wrapper_and_dictionary() {
    let z = wrap(stored_raw(b"data", 9), b"data", Format::Zlib);
    assert_eq!(inflate(&z, Format::Auto).unwrap(), b"data");
    let mut bad = z.clone();
    *bad.last_mut().unwrap() ^= 1;
    let e = inflate(&bad, Format::Zlib).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (ErrorKind::Checksum, "the zlib checksum does not match"));
    let mut bad = z.clone();
    bad[1] ^= 1;
    assert_eq!(inflate(&bad, Format::Zlib).unwrap_err().message, "not a zlib stream (header check failed)");
    let mut trail = z.clone();
    trail.push(7);
    let e = inflate(&trail, Format::Zlib).unwrap_err();
    assert_eq!((e.message.as_str(), e.offset), ("data after the end of the stream", z.len() as u64));
    // FDICT: 0x78 0xBB passes the header check with the dictionary bit set
    let dict = b"hello world".to_vec();
    let mut w = BitW::default();
    fixed_block(&mut w, &[Tok::Copy(5, 11), Tok::Lit(b'!')], true);
    let mut s = vec![0x78, 0xBB];
    s.extend(adler32_update(1, &dict).to_be_bytes());
    s.extend(w.finish());
    s.extend(adler32_update(1, b"hello!").to_be_bytes());
    assert_eq!(inflate(&s, Format::Zlib).unwrap_err().kind, ErrorKind::Dictionary);
    let wrong = InflateOptions { dictionary: Some(b"nope".to_vec()), ..InflateOptions::new(Format::Zlib) };
    assert_eq!(inflate_with(&s, &wrong).unwrap_err().message, "the preset dictionary does not match");
    let right = InflateOptions { dictionary: Some(dict), ..InflateOptions::new(Format::Zlib) };
    assert_eq!(inflate_with(&s, &right).unwrap(), b"hello!");
    assert_eq!(pieces(&s, &right, 1, 1).unwrap(), b"hello!");
}

// ---------- malformed data ----------

#[test]
fn malformed_blocks() {
    let check = |s: &[u8], kind: ErrorKind, msg: &str| {
        let e = inflate(s, Format::Raw).unwrap_err();
        assert_eq!((e.kind, e.message.as_str()), (kind, msg), "{s:?}");
        e.offset
    };
    check(&[0x07], ErrorKind::Format, "invalid block type");
    check(&[0x01, 0x02, 0x00, 0xFD, 0xFE, 1, 2], ErrorKind::Format, "stored block length check failed");
    check(&[], ErrorKind::Truncated, "the compressed data ends too early");
    // distance before the start of the data
    let mut w = BitW::default();
    fixed_block(&mut w, &[Tok::Lit(1), Tok::Copy(3, 2)], true);
    check(&w.finish(), ErrorKind::Format, "distance too far back");
    // a fixed-code distance symbol 30
    let mut w = BitW::default();
    w.put(1, 1);
    w.put(1, 2);
    w.code(0x30 + 1, 8);
    w.code(1, 7); // length 3
    w.code(30, 5);
    check(&w.finish(), ErrorKind::Format, "invalid distance code");
    // literal/length symbol 286
    let mut w = BitW::default();
    w.put(1, 1);
    w.put(1, 2);
    w.code(0xC6, 8);
    check(&w.finish(), ErrorKind::Format, "invalid literal/length code");
    // dynamic: too many codes, missing end-of-block, over-subscribed
    let mut w = BitW::default();
    w.put(1, 1);
    w.put(2, 2);
    w.put(30, 5);
    w.put(0, 5);
    w.put(0, 4);
    check(&w.finish(), ErrorKind::Format, "too many length or distance codes");
    let (mut lit, dist) = even_lens();
    lit[256] = 0;
    let mut w = BitW::default();
    w.put(1, 1);
    w.put(2, 2);
    let _ = (&lit, &dist);
    let mut lens = lit.clone();
    lens[256] = 0;
    let mut w2 = BitW::default();
    dynamic_block_lens_only(&mut w2, &lens, &dist);
    check(&w2.finish(), ErrorKind::Format, "the block has no end-of-block code");
    let mut lens = even_lens().0;
    lens[0] = 1;
    let mut w3 = BitW::default();
    dynamic_block_lens_only(&mut w3, &lens, &dist);
    check(&w3.finish(), ErrorKind::Format, "invalid literal/length code lengths");
    let _ = w;
}

/// A dynamic block header (and nothing after it) for checking code-length errors.
fn dynamic_block_lens_only(w: &mut BitW, lit: &[u8], dist: &[u8]) {
    let mut tmp = BitW::default();
    dynamic_block(&mut tmp, &[], lit, dist, true, true);
    // the code lengths are checked before any symbol is read, so the whole block is fine to use
    *w = tmp;
}

#[test]
fn limits_and_sticky_errors() {
    let data = vec![7u8; 5000];
    let s = wrap(stored_raw(&data, 999), &data, Format::Zlib);
    let exact = InflateOptions {
        limits: Limits { max_output: 5000, ..Limits::default() },
        ..InflateOptions::new(Format::Zlib)
    };
    assert_eq!(inflate_with(&s, &exact).unwrap(), data);
    let less = InflateOptions {
        limits: Limits { max_output: 4999, ..Limits::default() },
        ..InflateOptions::new(Format::Zlib)
    };
    let e = inflate_with(&s, &less).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (ErrorKind::Limit, "the output is larger than the limits allow"));
    assert_eq!(pieces(&s, &less, 3, 7).unwrap_err().kind, ErrorKind::Limit);
    // errors stay; reset starts over
    let mut inf = Inflater::new(&InflateOptions::new(Format::Raw));
    let mut buf = [0u8; 8];
    let e = inf.decompress(&[0x07], &mut buf).unwrap_err();
    assert_eq!(inf.decompress(&[0x01], &mut buf).unwrap_err(), e);
    assert_eq!(inf.finish().unwrap_err(), e);
    inf.reset();
    let p = inf.decompress(&[0x01, 0x01, 0x00, 0xFE, 0xFF, b'q'], &mut buf).unwrap();
    assert_eq!((p.status, &buf[..p.written]), (Status::Done, &b"q"[..]));
    // an unfinished stream
    let mut inf = Inflater::new(&InflateOptions::new(Format::Zlib));
    inf.decompress(&s[..10], &mut vec![0u8; 9000]).unwrap();
    assert_eq!(inf.finish().unwrap_err().kind, ErrorKind::Truncated);
}

#[test]
fn every_piece_size_and_window_wrap() {
    // 70 000 bytes with copies at the farthest distance, across many blocks of all three kinds
    let mut toks = Vec::new();
    let mut x = 12345u32;
    for _ in 0..40_000 {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
        toks.push(Tok::Lit((x >> 16) as u8));
    }
    for _ in 0..120 {
        toks.push(Tok::Copy(258, 32768));
    }
    let want = expand(&toks, &[]);
    let mut w = BitW::default();
    let (el, ed) = even_lens();
    for (i, c) in toks.chunks(9_000).enumerate() {
        let last = (i + 1) * 9_000 >= toks.len();
        match i % 3 {
            0 => fixed_block(&mut w, c, last),
            1 => dynamic_block(&mut w, c, &el, &ed, last, i % 2 == 0),
            _ => {
                // a stored block needs the bytes: put the literals' bytes in a stored block when possible
                if c.iter().all(|t| matches!(t, Tok::Lit(_))) {
                    let bytes: Vec<u8> = c.iter().map(|t| if let Tok::Lit(b) = t { *b } else { 0 }).collect();
                    stored_block(&mut w, &bytes, last);
                } else {
                    fixed_block(&mut w, c, last);
                }
            }
        }
    }
    let s = wrap(w.finish(), &want, Format::Gzip);
    assert_eq!(inflate(&s, Format::Gzip).unwrap(), want);
    let opts = InflateOptions::new(Format::Gzip);
    for (inp, outp) in [(1, 1), (2, 3), (7, 64), (4096, 1), (1, 70_000), (100_000, 100_000)] {
        assert_eq!(pieces(&s, &opts, inp, outp).unwrap(), want, "{inp} {outp}");
    }
    // every input piece size for a smaller stream
    let small = &s[..];
    let short = {
        let mut w = BitW::default();
        dynamic_block(&mut w, &toks[..300], &el, &ed, false, true);
        fixed_block(&mut w, &[Tok::Copy(100, 37)], true);
        let mut t = toks[..300].to_vec();
        t.push(Tok::Copy(100, 37));
        (wrap(w.finish(), &expand(&t, &[]), Format::Zlib), expand(&t, &[]))
    };
    for n in 1..=short.0.len() {
        assert_eq!(pieces(&short.0, &InflateOptions::new(Format::Zlib), n, n).unwrap(), short.1, "{n}");
    }
    let _ = small;
}

// ---------- property tests ----------

fn tokens_from(raw: &[(bool, u8, u16, u16)]) -> Vec<Tok> {
    let mut have = 0usize;
    raw.iter()
        .map(|&(copy, b, len, d)| {
            let t = if copy && have > 0 {
                Tok::Copy(3 + len % 256, 1 + (d as usize % have.min(32768)) as u16)
            } else {
                Tok::Lit(b)
            };
            have += match t {
                Tok::Lit(_) => 1,
                Tok::Copy(l, _) => l as usize,
            };
            t
        })
        .collect()
}

fn encode_blocks(toks: &[Tok], kinds: &[u8], per: usize) -> Vec<u8> {
    let mut w = BitW::default();
    let (el, ed) = even_lens();
    let chunks: Vec<&[Tok]> = toks.chunks(per.max(1)).collect();
    if chunks.is_empty() {
        fixed_block(&mut w, &[], true);
    }
    for (i, c) in chunks.iter().enumerate() {
        let last = i + 1 == chunks.len();
        match kinds[i % kinds.len()] % 3 {
            0 => fixed_block(&mut w, c, last),
            1 => dynamic_block(&mut w, c, &el, &ed, last, true),
            _ => dynamic_block(&mut w, c, &el, &ed, last, false),
        }
    }
    w.finish()
}

fn check_tokens(raw: &[(bool, u8, u16, u16)], kinds: &[u8], per: usize, f: u8, inp: usize, outp: usize) {
    let toks = tokens_from(raw);
    let want = expand(&toks, &[]);
    let s = wrap(encode_blocks(&toks, kinds, per), &want, fmt_of(f));
    let opts = InflateOptions::new(fmt_of(f));
    assert_eq!(inflate_with(&s, &opts).unwrap(), want);
    assert_eq!(pieces(&s, &opts, inp, outp).unwrap(), want);
}

fn check_stored(data: &[u8], block: usize, f: u8, inp: usize, outp: usize) {
    let s = wrap(stored_raw(data, block), data, fmt_of(f));
    let opts = InflateOptions::new(fmt_of(f));
    assert_eq!(inflate_with(&s, &opts).unwrap(), data);
    assert_eq!(pieces(&s, &opts, inp, outp).unwrap(), data);
}

/// Codes up to 15 bits long: 16 literal/length symbols with lengths 1..=15 and 15, in a chosen order.
fn check_deep(order: &[usize], picks: &[u8], inp: usize) {
    let syms = *b"abcdefghijkl";
    let mut lit = vec![0u8; 286];
    let slots: Vec<usize> = syms.iter().map(|&b| b as usize).chain([256, 257, 265, 285]).collect();
    let mut lens: Vec<u8> = (1..=15).chain([15]).collect();
    // apply the permutation chosen by the test
    for (i, &o) in order.iter().enumerate() {
        lens.swap(i % 16, o % 16);
    }
    for (i, &s) in slots.iter().enumerate() {
        lit[s] = lens[i];
    }
    let dist = [1u8, 0, 0, 0, 1];
    let mut toks = vec![Tok::Lit(b'a'), Tok::Lit(b'b'), Tok::Lit(b'c'), Tok::Lit(b'd'), Tok::Lit(b'e'), Tok::Lit(b'f')];
    for &p in picks {
        toks.push(match p % 16 {
            n @ 0..=11 => Tok::Lit(syms[n as usize]),
            12 => Tok::Copy(3, 1),
            13 => Tok::Copy(11 + (p as u16 / 16) % 2, 5 + (p as u16 / 32) % 2),
            14 => Tok::Copy(258, 6),
            _ => Tok::Lit(b'a'),
        });
    }
    let want = expand(&toks, &[]);
    let mut w = BitW::default();
    dynamic_block(&mut w, &toks, &lit, &dist, true, true);
    let s = w.finish();
    let opts = InflateOptions::new(Format::Raw);
    assert_eq!(inflate_with(&s, &opts).unwrap(), want);
    assert_eq!(pieces(&s, &opts, inp, 5).unwrap(), want);
}

/// Damaged streams never panic, and the whole-buffer and streaming decoders agree.
fn check_damage(raw: &[(bool, u8, u16, u16)], f: u8, edits: &[(usize, u8)], cut: usize, inp: usize) {
    let toks = tokens_from(raw);
    let want = expand(&toks, &[]);
    let mut s = wrap(encode_blocks(&toks, &[0, 1, 2], 50), &want, fmt_of(f));
    for &(at, x) in edits {
        let n = s.len();
        s[at % n] ^= x;
    }
    s.truncate(s.len() - cut % (s.len() + 1));
    for opts in [InflateOptions::new(fmt_of(f)), InflateOptions::new(Format::Auto)] {
        let whole = inflate_with(&s, &opts);
        let streamed = pieces(&s, &opts, inp, 13);
        assert_eq!(whole.is_ok(), streamed.is_ok(), "{whole:?} {streamed:?}");
        if let (Ok(a), Ok(b)) = (&whole, &streamed) {
            assert_eq!(a, b);
        }
        if let Err(e) = &whole {
            assert!(e.offset <= s.len() as u64);
        }
    }
}

fn tok() -> impl Strategy<Value = (bool, u8, u16, u16)> {
    (any::<bool>(), any::<u8>(), any::<u16>(), any::<u16>())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn stored_round_trips(data in proptest::collection::vec(any::<u8>(), 0..3000), block in 1usize..400,
                          f in 0u8..3, inp in 1usize..64, outp in 1usize..64) {
        check_stored(&data, block, f, inp, outp);
    }

    #[test]
    fn token_streams(raw in proptest::collection::vec(tok(), 0..600),
                     kinds in proptest::collection::vec(0u8..3, 1..4), per in 1usize..300,
                     f in 0u8..3, inp in 1usize..40, outp in 1usize..300) {
        check_tokens(&raw, &kinds, per, f, inp, outp);
    }

    #[test]
    fn deep_codes(order in proptest::collection::vec(0usize..16, 0..20),
                  picks in proptest::collection::vec(any::<u8>(), 0..300), inp in 1usize..9) {
        check_deep(&order, &picks, inp);
    }

    #[test]
    fn damaged_streams(raw in proptest::collection::vec(tok(), 0..200),
                       f in 0u8..3, edits in proptest::collection::vec((any::<usize>(), 1u8..=255), 0..4),
                       cut in 0usize..40, inp in 1usize..17) {
        check_damage(&raw, f, &edits, cut, inp);
    }
}
