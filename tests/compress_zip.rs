//! Zip archives: round trips of every option, ZIP64 (forced, by entry count, and past 4 GiB in an ignored test),
//! names (UTF-8, Unicode path fields, code page 437), data descriptors, hand-made damaged and hostile archives
//! (bad CRCs, overlapping entries, cut files, other methods, encryption), limits, raw copies and streaming.

use brightkiln::compress::zip::{
    safe_path, DosTime, Entry, EntryOptions, Method, Zip64, ZipLimits, ZipReader, ZipWriter,
};
use brightkiln::compress::{crc32_update, deflate, ErrorKind, Format};
use std::io::{Cursor, Read};

fn noise(n: usize, seed: u32) -> Vec<u8> {
    let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..n)
        .map(|i| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            // half noise, half runs, so deflate has something to do
            if (i / 512) % 2 == 0 {
                s as u8
            } else {
                (i / 700) as u8
            }
        })
        .collect()
}

fn open(b: &[u8]) -> ZipReader<Cursor<&[u8]>> {
    ZipReader::from_bytes(b, &ZipLimits::default()).unwrap()
}

// ---------------------------------------------------------------- a hand builder for archives

#[derive(Clone)]
struct H {
    name: Vec<u8>,
    flags: u16,
    method: u16,
    crc: u32,
    data: Vec<u8>,
    size: u32,
    local_extra: Vec<u8>,
    central_extra: Vec<u8>,
    descriptor: Option<Vec<u8>>,
    local_name: Option<Vec<u8>>,
}

fn h(name: &[u8], data: &[u8]) -> H {
    H {
        name: name.to_vec(),
        flags: 0,
        method: 0,
        crc: crc32_update(0, data),
        data: data.to_vec(),
        size: data.len() as u32,
        local_extra: Vec::new(),
        central_extra: Vec::new(),
        descriptor: None,
        local_name: None,
    }
}

fn le16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn le32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

/// Builds an archive from entries; `offsets` overrides the central directory's offsets.
fn build(es: &[H], offsets: Option<&[u32]>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut offs = Vec::new();
    for e in es {
        offs.push(out.len() as u32);
        let ln = e.local_name.as_ref().unwrap_or(&e.name);
        le32(&mut out, 0x0403_4b50);
        le16(&mut out, 20);
        le16(&mut out, e.flags);
        le16(&mut out, e.method);
        le16(&mut out, 0);
        le16(&mut out, 0x21);
        let d = e.descriptor.is_some();
        le32(&mut out, if d { 0 } else { e.crc });
        le32(&mut out, if d { 0 } else { e.data.len() as u32 });
        le32(&mut out, if d { 0 } else { e.size });
        le16(&mut out, ln.len() as u16);
        le16(&mut out, e.local_extra.len() as u16);
        out.extend_from_slice(ln);
        out.extend_from_slice(&e.local_extra);
        out.extend_from_slice(&e.data);
        if let Some(desc) = &e.descriptor {
            out.extend_from_slice(desc);
        }
    }
    let cd = out.len() as u32;
    for (k, e) in es.iter().enumerate() {
        le32(&mut out, 0x0201_4b50);
        le16(&mut out, 20);
        le16(&mut out, 20);
        le16(&mut out, e.flags);
        le16(&mut out, e.method);
        le16(&mut out, 0);
        le16(&mut out, 0x21);
        le32(&mut out, e.crc);
        le32(&mut out, e.data.len() as u32);
        le32(&mut out, e.size);
        le16(&mut out, e.name.len() as u16);
        le16(&mut out, e.central_extra.len() as u16);
        le16(&mut out, 0);
        le16(&mut out, 0);
        le16(&mut out, 0);
        le32(&mut out, 0);
        le32(&mut out, offsets.map_or(offs[k], |o| o[k]));
        out.extend_from_slice(&e.name);
        out.extend_from_slice(&e.central_extra);
    }
    let cd_size = out.len() as u32 - cd;
    le32(&mut out, 0x0605_4b50);
    le16(&mut out, 0);
    le16(&mut out, 0);
    le16(&mut out, es.len() as u16);
    le16(&mut out, es.len() as u16);
    le32(&mut out, cd_size);
    le32(&mut out, cd);
    le16(&mut out, 0);
    out
}

// ---------------------------------------------------------------- round trips

#[test]
fn round_trip_every_option() {
    let big = noise(200_000, 1);
    let mut w = ZipWriter::new(Vec::new());
    w.add("mimetype", b"image/openraster", &EntryOptions::stored()).unwrap();
    w.add("empty.txt", b"", &EntryOptions::default()).unwrap();
    w.add("empty-stored", b"", &EntryOptions::stored()).unwrap();
    w.add("data/big.bin", &big, &EntryOptions { level: 9, ..EntryOptions::default() }).unwrap();
    w.add("data/level0.bin", &big[..5000], &EntryOptions { level: 0, ..EntryOptions::default() }).unwrap();
    w.add_dir("Thumbnails", &EntryOptions::default()).unwrap();
    let t = DosTime::new(2001, 2, 3, 4, 5, 6).unwrap();
    let o = EntryOptions {
        time: t,
        modified: Some(1_700_000_000),
        external_attributes: Some(0o100755 << 16),
        comment: "a comment, ünïcode".into(),
        local_extra: vec![0x34, 0x12, 2, 0, 9, 9],
        central_extra: vec![0x78, 0x56, 1, 0, 7],
        ..EntryOptions::default()
    };
    w.add("名前/ファイル.txt", "こんにちは".as_bytes(), &o).unwrap();
    w.set_comment(b"archive comment").unwrap();
    let file = w.finish().unwrap();

    let mut r = open(&file);
    assert_eq!(r.len(), 7);
    assert!(!r.is_zip64());
    assert_eq!(r.comment(), b"archive comment");
    let e = &r.entries()[0];
    assert_eq!((e.method, e.flags, e.offset, e.version_needed), (Method::Stored, 0, 0, 10));
    // the mimetype's data starts at byte 38, as OpenRaster and EPUB readers expect
    assert_eq!(&file[30..38], b"mimetype");
    assert_eq!(&file[38..54], b"image/openraster");
    let e = &r.entries()[3];
    assert_eq!((e.method, e.size, e.version_needed), (Method::Deflated, 200_000, 20));
    assert!(e.compressed_size < 200_000);
    assert_eq!(e.unix_mode(), Some(0o100644));
    let e = &r.entries()[5];
    assert!(e.is_dir());
    assert_eq!((e.name.as_str(), e.size, e.external_attributes), ("Thumbnails/", 0, (0o40755 << 16) | 0x10));
    let e = r.entries()[6].clone();
    assert_eq!(e.name, "名前/ファイル.txt");
    assert_eq!(e.flags, 1 << 11);
    assert_eq!(e.time, t);
    assert_eq!(e.modified, Some(1_700_000_000));
    assert_eq!(e.external_attributes, 0o100755 << 16);
    assert_eq!(e.comment, "a comment, ünïcode");
    assert!(e.local_extra.ends_with(&[0x34, 0x12, 2, 0, 9, 9]));
    assert!(e.central_extra.ends_with(&[0x78, 0x56, 1, 0, 7]));
    for (i, want) in
        [&b"image/openraster"[..], b"", b"", &big, &big[..5000], b"", "こんにちは".as_bytes()].iter().enumerate()
    {
        assert_eq!(r.read(i).unwrap(), *want, "entry {i}");
    }
    assert_eq!(r.read_name("data/big.bin").unwrap(), big);
    assert_eq!(r.read_name("nope").unwrap_err().kind, ErrorKind::Invalid);
    assert_eq!(r.read(7).unwrap_err().kind, ErrorKind::Invalid);
}

#[test]
fn bytes_are_deterministic() {
    let make = || {
        let mut w = ZipWriter::new(Vec::new());
        w.add("a", &noise(10_000, 3), &EntryOptions::default()).unwrap();
        w.add("b", b"bee", &EntryOptions::stored()).unwrap();
        w.finish().unwrap()
    };
    assert_eq!(make(), make());
}

#[test]
fn empty_archive() {
    let file = ZipWriter::new(Vec::new()).finish().unwrap();
    assert_eq!(file.len(), 22);
    let r = open(&file);
    assert!(r.is_empty());
}

#[test]
fn reading_in_pieces_matches_whole() {
    let data = noise(150_000, 9);
    let mut w = ZipWriter::new(Vec::new());
    w.add("d", &data, &EntryOptions::default()).unwrap();
    w.add("s", &data, &EntryOptions::stored()).unwrap();
    let file = w.finish().unwrap();
    let mut r = open(&file);
    for i in 0..2 {
        for piece in [1usize, 7, 4096, 100_000] {
            let mut s = r.reader(i).unwrap();
            assert_eq!(s.size(), 150_000);
            let mut got = Vec::new();
            let mut buf = vec![0u8; piece];
            loop {
                let n = s.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
            }
            assert_eq!(got, data, "entry {i} in pieces of {piece}");
        }
    }
}

#[test]
fn zip64_forced() {
    let data = noise(3000, 5);
    let mut w = ZipWriter::new(Vec::new());
    let z = EntryOptions { zip64: Zip64::Always, ..EntryOptions::default() };
    w.add("a.bin", &data, &z).unwrap();
    w.add("b.bin", &data, &EntryOptions { zip64: Zip64::Always, ..EntryOptions::stored() }).unwrap();
    w.add("c.bin", &data, &EntryOptions::default()).unwrap();
    let file = w.finish().unwrap();
    // ZIP64 end record and locator before the end record
    let end = file.len() - 22;
    assert_eq!(&file[end - 20..end - 16], &0x0706_4b50u32.to_le_bytes());
    assert_eq!(&file[end - 76..end - 72], &0x0606_4b50u32.to_le_bytes());
    // the local header's sizes are 0xFFFFFFFF, the real ones in its ZIP64 field
    assert_eq!(&file[18..26], &[0xFF; 8]);
    let mut r = open(&file);
    assert!(r.is_zip64());
    let e = &r.entries()[0];
    assert!(e.zip64);
    assert_eq!((e.size, e.version_needed), (3000, 45));
    assert!(!r.entries()[2].zip64);
    for i in 0..3 {
        assert_eq!(r.read(i).unwrap(), data);
    }
}

#[test]
fn zip64_by_entry_count() {
    let n = 70_000u32;
    let mut w = ZipWriter::new(Vec::new());
    for i in 0..n {
        w.add(&format!("{i}"), &[], &EntryOptions::stored()).unwrap();
    }
    let file = w.finish().unwrap();
    let end = file.len() - 22;
    assert_eq!(&file[end + 8..end + 12], &[0xFF; 4]); // 16-bit counts maxed out
    assert!(ZipReader::from_bytes(&file, &ZipLimits::default()).unwrap_err().kind == ErrorKind::Limit);
    let lim = ZipLimits { max_entries: 100_000, ..ZipLimits::default() };
    let r = ZipReader::from_bytes(&file, &lim).unwrap();
    assert!(r.is_zip64());
    assert_eq!(r.len(), n as usize);
    assert_eq!(r.entries()[69_999].name, "69999");
}

/// About 4.3 GB of zeros, deflated in a stream (about a minute in release builds): the entry and the archive
/// need ZIP64 by size; with `Zip64::Auto` the stream fails.
#[test]
#[ignore]
fn zip64_past_4_gib() {
    struct Zeros(u64);
    impl Read for Zeros {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let n = (b.len() as u64).min(self.0) as usize;
            b[..n].fill(0);
            self.0 -= n as u64;
            Ok(n)
        }
    }
    let size = (1u64 << 32) + 300_000_000;
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let o = EntryOptions { level: 1, zip64: Zip64::Always, ..EntryOptions::default() };
    w.add_from("zeros", &mut Zeros(size), &o).unwrap();
    w.add("after", b"after", &EntryOptions::default()).unwrap();
    let file = w.finish().unwrap().into_inner();
    let mut r = ZipReader::from_bytes(&file, &ZipLimits::none()).unwrap();
    assert_eq!(r.entries()[0].size, size);
    let mut s = r.reader(0).unwrap();
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let n = s.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        assert!(buf[..n].iter().all(|&b| b == 0));
        total += n as u64;
    }
    assert_eq!(total, size);
    assert_eq!(r.read(1).unwrap(), b"after");

    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let o = EntryOptions { level: 1, ..EntryOptions::default() };
    assert_eq!(w.add_from("zeros", &mut Zeros(size), &o).unwrap_err().kind, ErrorKind::Limit);
}

#[test]
fn streaming_gives_the_same_bytes() {
    let data = noise(300_000, 4);
    for o in [
        EntryOptions::default(),
        EntryOptions::stored(),
        EntryOptions { zip64: Zip64::Always, level: 2, ..EntryOptions::default() },
        EntryOptions { zip64: Zip64::Always, ..EntryOptions::stored() },
    ] {
        let mut a = ZipWriter::new(Vec::new());
        a.add("x", b"first", &EntryOptions::default()).unwrap();
        a.add("data", &data, &o).unwrap();
        let a = a.finish().unwrap();
        let mut b = ZipWriter::new(Cursor::new(Vec::new()));
        b.add("x", b"first", &EntryOptions::default()).unwrap();
        b.add_from("data", &mut Cursor::new(&data), &o).unwrap();
        let b = b.finish().unwrap().into_inner();
        assert_eq!(a, b, "{o:?}");
    }
}

#[test]
fn writer_refuses() {
    let mut w = ZipWriter::new(Vec::new());
    w.add("a", b"", &EntryOptions::default()).unwrap();
    assert_eq!(w.add("a", b"", &EntryOptions::default()).unwrap_err().kind, ErrorKind::Invalid);
    assert_eq!(w.add("", b"", &EntryOptions::default()).unwrap_err().kind, ErrorKind::Invalid);
    let bad = [
        EntryOptions { method: Method::Other(12), ..EntryOptions::default() },
        EntryOptions { level: 10, ..EntryOptions::default() },
        EntryOptions { local_extra: vec![1, 0, 4, 0, 0], ..EntryOptions::default() },
        EntryOptions { central_extra: vec![1, 0, 0, 0], ..EntryOptions::default() },
        EntryOptions { modified: Some(1 << 40), ..EntryOptions::default() },
        EntryOptions { modified: Some(5), local_extra: vec![0x55, 0x54, 1, 0, 0], ..EntryOptions::default() },
    ];
    for o in bad {
        let k = w.add("b", b"", &o).unwrap_err().kind;
        assert!(matches!(k, ErrorKind::Invalid | ErrorKind::Unsupported), "{o:?}");
    }
    assert!(w.set_comment(&vec![0; 70_000]).is_err());
    w.add("b", b"", &EntryOptions::default()).unwrap();
}

// ---------------------------------------------------------------- names

#[test]
fn names_cp437_and_unicode_fields() {
    let raw = [b'c', b'a', b'f', 0x82, b'.', b't', b'x', b't']; // "café.txt" in code page 437
    let mut e1 = h(&raw, b"one");
    let mut e2 = h(&raw[..4], b"two");
    // a Unicode path field (version 1, CRC of the stored name, UTF-8 name)
    let mut f = vec![0x75, 0x70];
    let body: Vec<u8> = [&[1u8][..], &crc32_update(0, &raw[..4]).to_le_bytes(), "naïve".as_bytes()].concat();
    le16(&mut f, body.len() as u16);
    f.extend_from_slice(&body);
    e2.central_extra = f.clone();
    // the same field whose CRC does not match is ignored
    let mut e3 = h(&raw[..3], b"three");
    e3.central_extra = f;
    // under the UTF-8 flag, bad bytes become U+FFFD
    e1.name = raw.to_vec();
    let mut e4 = h(&[b'x', 0xFF], b"four");
    e4.flags = 1 << 11;
    let file = build(&[e1, e2, e3, e4], None);
    let r = open(&file);
    let names: Vec<&str> = r.entries().iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["caf\u{e9}.txt", "naïve", "caf", "x\u{FFFD}"]);
    assert_eq!(r.entries()[0].raw_name, raw);
}

#[test]
fn safe_paths() {
    assert_eq!(safe_path("a//b/./c/").unwrap(), "a/b/c");
    assert_eq!(safe_path("..a/b..").unwrap(), "..a/b..");
    for bad in ["..", "a/..", "/", "//x", "c:x", "\\x", "a\nb", "."] {
        assert_eq!(safe_path(bad).unwrap_err().kind, ErrorKind::Invalid, "{bad:?}");
    }
}

// ---------------------------------------------------------------- descriptors, damage, hostile archives

fn deflated(name: &[u8], data: &[u8]) -> H {
    let mut e = h(name, data);
    e.method = 8;
    e.data = deflate(data, Format::Raw, 6).unwrap();
    e
}

#[test]
fn data_descriptors() {
    let data = noise(5000, 2);
    for sig in [true, false] {
        let mut e = deflated(b"d", &data);
        e.flags = 8;
        let mut d = Vec::new();
        if sig {
            le32(&mut d, 0x0807_4b50);
        }
        le32(&mut d, e.crc);
        le32(&mut d, e.data.len() as u32);
        le32(&mut d, data.len() as u32);
        e.descriptor = Some(d);
        let file = build(&[e.clone(), h(b"next", b"n")], None);
        let mut r = open(&file);
        assert_eq!(r.read(0).unwrap(), data);
        assert_eq!(r.read(1).unwrap(), b"n");
        // a descriptor whose CRC differs
        let mut bad = e.clone();
        let mut d = bad.descriptor.take().unwrap();
        let at = if sig { 4 } else { 0 };
        d[at] ^= 1;
        bad.descriptor = Some(d);
        let file = build(&[bad], None);
        assert_eq!(open(&file).read(0).unwrap_err().kind, ErrorKind::Checksum);
    }
}

#[test]
fn damaged_entries() {
    let data = noise(4000, 6);
    // bad CRC
    let mut e = deflated(b"crc", &data);
    e.crc ^= 1;
    let mut s = h(b"crc-stored", b"abc");
    s.crc ^= 1;
    // stored, sizes differ
    let mut sz = h(b"sizes", b"abcd");
    sz.size = 5;
    // the inflated data is shorter / longer than recorded
    let mut short = deflated(b"short", &data);
    short.size += 1;
    let mut long = deflated(b"long", &data);
    long.size -= 1;
    // local header names another file
    let mut ln = h(b"name", b"x");
    ln.local_name = Some(b"other".to_vec());
    // DEFLATE data cut short
    let mut cut = deflated(b"cut", &data);
    cut.data.truncate(cut.data.len() / 2);
    let file = build(&[e, s, sz, short, long, ln, cut, h(b"good", b"fine")], None);
    let mut r = open(&file);
    let kinds: Vec<ErrorKind> = (0..7).map(|i| r.read(i).unwrap_err().kind).collect();
    use ErrorKind::*;
    assert_eq!(kinds, [Checksum, Checksum, Format, Format, Format, Format, Truncated]);
    assert_eq!(r.read(7).unwrap(), b"fine");
}

#[test]
fn overlapping_entries_refused() {
    let a = h(b"a", &[1; 100]);
    let b = h(b"b", &[1; 100]);
    // both point at the first local header
    let file = build(&[a.clone(), b.clone()], Some(&[0, 0]));
    let mut fixed = file.clone();
    // give the second central entry the first's name so the local header check passes
    let p = fixed.windows(4).rposition(|w| w == [0x50, 0x4b, 1, 2]).unwrap();
    fixed[p + 46] = b'a';
    for f in [&file, &fixed] {
        let e = ZipReader::from_bytes(f, &ZipLimits::default()).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Format);
        assert!(e.message.contains("overlap"), "{e}");
    }
    // an entry whose data runs into the central directory
    let mut c = h(b"c", &[1; 10]);
    c.data = vec![1; 10];
    let mut file = build(&[c], None);
    // claim a larger compressed size in the central directory
    let p = file.windows(4).rposition(|w| w == [0x50, 0x4b, 1, 2]).unwrap();
    file[p + 20..p + 24].copy_from_slice(&40u32.to_le_bytes());
    let e = ZipReader::from_bytes(&file, &ZipLimits::default()).unwrap_err();
    assert!(e.message.contains("central directory"), "{e}");
}

#[test]
fn other_methods_and_encryption() {
    let mut m = h(b"lzma.bin", b"pretend");
    m.method = 14;
    let mut enc = h(b"secret", b"12-byte head+data");
    enc.flags = 1 | 8;
    let mut d = Vec::new();
    le32(&mut d, 0x0807_4b50);
    le32(&mut d, enc.crc);
    le32(&mut d, enc.data.len() as u32);
    le32(&mut d, enc.size);
    enc.descriptor = Some(d);
    let file = build(&[m, enc], None);
    let mut r = open(&file);
    let e = r.read(0).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (ErrorKind::Unsupported, "unsupported method 14"));
    let e = r.read(1).unwrap_err();
    assert_eq!((e.kind, e.message.as_str()), (ErrorKind::Unsupported, "entry 1 is encrypted"));
    assert_eq!(r.entries()[0].method, Method::Other(14));
    assert!(r.entries()[1].is_encrypted());
    // both copy over raw, with everything kept
    let entries: Vec<Entry> = r.entries().to_vec();
    let mut w = ZipWriter::new(Vec::new());
    for (i, e) in entries.iter().enumerate() {
        let raw = r.raw_data(i).unwrap();
        w.add_raw(e, &raw, None).unwrap();
    }
    w.add_raw(&entries[0], &r.raw_data(0).unwrap(), Some("renamed/ü.bin")).unwrap();
    assert!(w.add_raw(&entries[0], b"wrong length", None).is_err());
    let copy = w.finish().unwrap();
    let mut c = open(&copy);
    for (a, b) in entries.iter().zip(c.entries()) {
        assert_eq!((&a.name, a.method, a.flags, a.crc32, a.size), (&b.name, b.method, b.flags, b.crc32, b.size));
    }
    assert_eq!(c.entries()[2].name, "renamed/ü.bin");
    assert_eq!(c.entries()[2].flags & (1 << 11), 1 << 11);
    assert_eq!(c.raw_data(1).unwrap(), b"12-byte head+data");
    // the encrypted one kept its data descriptor
    let p = copy.windows(4).position(|w| w == [0x50, 0x4b, 7, 8]).unwrap();
    assert_eq!(&copy[p + 4..p + 8], &entries[1].crc32.to_le_bytes());
}

#[test]
fn raw_copy_of_deflated_entries() {
    let data = noise(20_000, 8);
    let mut w = ZipWriter::new(Vec::new());
    let o = EntryOptions { modified: Some(12345), comment: "c".into(), ..EntryOptions::default() };
    w.add("a", &data, &o).unwrap();
    w.add("z", &data, &EntryOptions { zip64: Zip64::Always, ..EntryOptions::default() }).unwrap();
    let file = w.finish().unwrap();
    let mut r = open(&file);
    let es = r.entries().to_vec();
    let mut w = ZipWriter::new(Vec::new());
    for (i, e) in es.iter().enumerate() {
        w.add_raw(e, &r.raw_data(i).unwrap(), None).unwrap();
    }
    // a copy of an archive this writer made is the same bytes
    assert_eq!(w.finish().unwrap(), file);
}

#[test]
fn limits() {
    let data = vec![7u8; 10_000];
    let mut w = ZipWriter::new(Vec::new());
    w.add("a", &data, &EntryOptions::default()).unwrap();
    w.add("b", &data, &EntryOptions::default()).unwrap();
    let file = w.finish().unwrap();
    let lim = ZipLimits { max_entry_size: 9_999, ..ZipLimits::default() };
    let mut r = ZipReader::from_bytes(&file, &lim).unwrap();
    assert_eq!(r.read(0).unwrap_err().kind, ErrorKind::Limit);
    let lim = ZipLimits { max_total: 15_000, ..ZipLimits::default() };
    let mut r = ZipReader::from_bytes(&file, &lim).unwrap();
    r.read(0).unwrap();
    assert_eq!(r.read(1).unwrap_err().kind, ErrorKind::Limit);
    let lim = ZipLimits { max_entries: 1, ..ZipLimits::default() };
    assert_eq!(ZipReader::from_bytes(&file, &lim).unwrap_err().kind, ErrorKind::Limit);
    // a deflated entry that inflates past its recorded size stops there
    let mut bomb = deflated(b"bomb", &vec![0u8; 1 << 20]);
    bomb.size = 1000;
    bomb.crc = crc32_update(0, &[0u8; 1000]);
    let f = build(&[bomb], None);
    let e = open(&f).read(0).unwrap_err();
    assert!(e.message.contains("more data than its recorded size"), "{e}");
}

#[test]
fn data_in_front() {
    let mut w = ZipWriter::new(Vec::new());
    w.add("a", b"hello", &EntryOptions::default()).unwrap();
    w.add("b", b"world", &EntryOptions { zip64: Zip64::Always, ..EntryOptions::default() }).unwrap();
    let file = w.finish().unwrap();
    let mut joined = b"#!/bin/sh\nexit 0\n".to_vec();
    joined.extend_from_slice(&file);
    let mut r = open(&joined);
    assert_eq!(r.prefix_len(), 17);
    assert_eq!((r.read(0).unwrap(), r.read(1).unwrap()), (b"hello".to_vec(), b"world".to_vec()));
    assert_eq!(r.entries()[0].offset, 17);
}

#[test]
fn every_cut_and_flip_is_handled() {
    let mut w = ZipWriter::new(Vec::new());
    w.add("a.txt", &noise(600, 1), &EntryOptions::default()).unwrap();
    w.add("b", b"bbbb", &EntryOptions { zip64: Zip64::Always, ..EntryOptions::stored() }).unwrap();
    w.add_dir("d", &EntryOptions::default()).unwrap();
    let file = w.finish().unwrap();
    let read_all = |b: &[u8]| {
        if let Ok(mut r) = ZipReader::from_bytes(b, &ZipLimits::default()) {
            for i in 0..r.len() {
                let _ = r.read(i);
                let _ = r.raw_data(i);
            }
        }
    };
    for n in 0..file.len() {
        read_all(&file[..n]);
    }
    for i in 0..file.len() {
        for bit in [0x01u8, 0x80] {
            let mut f = file.clone();
            f[i] ^= bit;
            read_all(&f);
        }
    }
    // a flipped byte in data or CRC is caught
    let mut f = file.clone();
    f[40] ^= 1;
    let mut r = open(&f);
    assert!(r.read(0).is_err());
}

#[test]
fn not_archives() {
    for b in [&b""[..], b"PK", &[0u8; 100], b"PK\x05\x06"] {
        assert_eq!(ZipReader::from_bytes(b, &ZipLimits::default()).unwrap_err().kind, ErrorKind::Format);
    }
    // a split archive
    let mut file = ZipWriter::new(Vec::new()).finish().unwrap();
    file[4] = 1;
    assert_eq!(ZipReader::from_bytes(&file, &ZipLimits::default()).unwrap_err().kind, ErrorKind::Unsupported);
}

#[test]
fn files_on_disk() {
    let dir = std::env::temp_dir().join(format!("bk-zip-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.zip");
    let mut w = ZipWriter::new(std::fs::File::create(&path).unwrap());
    w.add_from("s", &mut Cursor::new(b"streamed"), &EntryOptions::default()).unwrap();
    w.finish().unwrap();
    let mut r = ZipReader::open(&path, &ZipLimits::default()).unwrap();
    assert_eq!(r.read(0).unwrap(), b"streamed");
    std::fs::remove_dir_all(&dir).unwrap();
}
