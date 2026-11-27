//! Compression and zip archives through C against Rust (0.34 1b2a): whole-buffer DEFLATE and checksums give the
//! Rust bytes, archives written from C are the Rust writer's bytes, every entry field reads back, raw copies keep
//! entries, errors give their kind and byte, option text errors are placed, and no handle is left behind.

use brightkiln::compress::zip::{DosTime, EntryOptions, Zip64, ZipLimits, ZipReader, ZipWriter};
use brightkiln::compress::{adler32_update, crc32_update, deflate, Format};
use brightkiln::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|p| p.into_inner())
}

fn message() -> String {
    let mut buf = vec![0u8; 2048];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn ok(code: i32) {
    assert_eq!(code, BK_OK, "{}", message());
}

fn text(s: &str) -> (*const c_char, usize) {
    (s.as_ptr() as *const c_char, s.len())
}

unsafe fn take(data: *mut u8, len: usize) -> Vec<u8> {
    let v = std::slice::from_raw_parts(data, len).to_vec();
    bk_buffer_free(data, len);
    v
}

fn kind() -> (u32, u64) {
    let (mut k, mut o) = (0, 0);
    unsafe { bk_compress_error(&mut k, &mut o) };
    (k, o)
}

fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 7) ^ (i >> 5)) as u8).collect()
}

#[test]
fn whole_buffers() {
    let _g = serial();
    let d = data(50_000);
    unsafe {
        assert_eq!(bk_crc32(0, d.as_ptr(), d.len()), crc32_update(0, &d));
        assert_eq!(bk_adler32(1, d.as_ptr(), d.len()), adler32_update(1, &d));
        assert_eq!(bk_crc32(5, null(), 10), 5);
        for (f, rf) in
            [(BK_COMPRESS_RAW, Format::Raw), (BK_COMPRESS_ZLIB, Format::Zlib), (BK_COMPRESS_GZIP, Format::Gzip)]
        {
            let (mut p, mut n) = (null_mut(), 0);
            ok(bk_deflate(d.as_ptr(), d.len(), f, 9, &mut p, &mut n));
            let z = take(p, n);
            assert_eq!(z, deflate(&d, rf, 9).unwrap());
            let auto = if f == BK_COMPRESS_RAW { f } else { BK_COMPRESS_AUTO };
            ok(bk_inflate(z.as_ptr(), z.len(), auto, 0, &mut p, &mut n));
            assert_eq!(take(p, n), d);
            assert_eq!(bk_inflate(z.as_ptr(), z.len(), f, 100, &mut p, &mut n), BK_ERR_LIMIT);
            assert_eq!(kind().0, BK_COMPRESS_E_LIMIT);
        }
        let (mut p, mut n) = (null_mut(), 0);
        assert_eq!(bk_deflate(d.as_ptr(), 1, BK_COMPRESS_AUTO, 6, &mut p, &mut n), BK_ERR_INVALID);
        assert_eq!(bk_deflate(d.as_ptr(), 1, BK_COMPRESS_RAW, 10, &mut p, &mut n), BK_ERR_INVALID);
        let bad = [0x78u8, 0x9c, 0xFF, 0xFF];
        assert_eq!(bk_inflate(bad.as_ptr(), bad.len(), BK_COMPRESS_ZLIB, 0, &mut p, &mut n), BK_ERR_DECODE);
        assert_eq!(kind().0, BK_COMPRESS_E_FORMAT);
        // a successful call clears the record
        ok(bk_deflate(d.as_ptr(), 1, BK_COMPRESS_RAW, 6, &mut p, &mut n));
        bk_buffer_free(p, n);
        assert_eq!(bk_compress_error(null_mut(), null_mut()), BK_ERR_INVALID);
    }
}

/// The archive the C calls below write, made by the Rust writer.
fn rust_archive(big: &[u8]) -> Vec<u8> {
    let mut w = ZipWriter::new(Vec::new());
    w.add("mimetype", b"image/openraster", &EntryOptions::stored()).unwrap();
    let o = EntryOptions {
        level: 9,
        zip64: Zip64::Always,
        time: DosTime::new(2026, 11, 26, 10, 20, 30).unwrap(),
        modified: Some(1_764_000_000),
        external_attributes: Some(0o100600 << 16),
        comment: "ünï".into(),
        ..EntryOptions::default()
    };
    w.add("data/big.bin", big, &o).unwrap();
    w.add_dir("Thumbnails", &EntryOptions::default()).unwrap();
    w.set_comment(b"from C").unwrap();
    w.finish().unwrap()
}

#[test]
fn archives_match_rust() {
    let _g = serial();
    let big = data(100_000);
    let want = rust_archive(&big);
    unsafe {
        let mut w = null_mut();
        ok(bk_zip_writer_new(&mut w));
        let (n, nl) = text("mimetype");
        let (o, ol) = text(r#"{"method": "stored"}"#);
        ok(bk_zip_writer_add(w, n, nl, b"image/openraster".as_ptr(), 16, o, ol));
        let (n, nl) = text("data/big.bin");
        let opts = r#"{"level": 9, "zip64": "always", "time": [2026, 11, 26, 10, 20, 30], "modified": 1764000000,
            "attributes": 2172649472, "comment": "ünï"}"#;
        let (o, ol) = text(opts);
        ok(bk_zip_writer_add(w, n, nl, big.as_ptr(), big.len(), o, ol));
        assert_eq!(bk_zip_writer_add(w, n, nl, big.as_ptr(), 1, null(), 0), BK_ERR_INVALID); // a second "data/big.bin"
        let (n, nl) = text("Thumbnails");
        ok(bk_zip_writer_add_dir(w, n, nl, null(), 0));
        ok(bk_zip_writer_set_comment(w, b"from C".as_ptr(), 6));
        let (mut p, mut len) = (null_mut(), 0);
        ok(bk_zip_writer_finish(w, &mut p, &mut len));
        let got = take(p, len);
        assert_eq!(got, want);
        assert_eq!(bk_zip_writer_finish(w, &mut p, &mut len), BK_ERR_INVALID);
        ok(bk_zip_writer_free(w));

        // read back every field
        let mut r = null_mut();
        ok(bk_zip_reader_from_bytes(got.as_ptr(), got.len(), null(), 0, &mut r));
        let mut a = std::mem::zeroed::<BkZipArchive>();
        ok(bk_zip_reader_info(r, &mut a));
        assert_eq!((a.count, a.zip64, a.prefix_len), (3, 1, 0));
        assert_eq!(std::slice::from_raw_parts(a.comment, a.comment_len), b"from C");
        let rust = ZipReader::from_bytes(&got, &ZipLimits::default()).unwrap();
        for (i, e) in rust.entries().iter().enumerate() {
            let mut c = std::mem::zeroed::<BkZipEntry>();
            ok(bk_zip_reader_entry(r, i, &mut c));
            let name = std::slice::from_raw_parts(c.name as *const u8, c.name_len + 1);
            assert_eq!(&name[..c.name_len], e.name.as_bytes());
            assert_eq!(name[c.name_len], 0);
            assert_eq!(std::slice::from_raw_parts(c.raw_name, c.raw_name_len), &e.raw_name[..]);
            assert_eq!(
                (c.method, c.flags, c.version_made_by, c.version_needed, c.dos_date, c.dos_time),
                (
                    e.method.number() as u32,
                    e.flags as u32,
                    e.version_made_by as u32,
                    e.version_needed as u32,
                    e.time.date as u32,
                    e.time.time as u32
                )
            );
            assert_eq!((c.has_modified == 1, c.modified), (e.modified.is_some(), e.modified.unwrap_or(0)));
            assert_eq!((c.crc32, c.compressed_size, c.size, c.offset), (e.crc32, e.compressed_size, e.size, e.offset));
            assert_eq!(
                (c.internal_attributes, c.external_attributes),
                (e.internal_attributes as u32, e.external_attributes)
            );
            assert_eq!(std::slice::from_raw_parts(c.local_extra, c.local_extra_len), &e.local_extra[..]);
            assert_eq!(std::slice::from_raw_parts(c.central_extra, c.central_extra_len), &e.central_extra[..]);
            assert_eq!(std::slice::from_raw_parts(c.comment as *const u8, c.comment_len), e.comment.as_bytes());
            assert_eq!((c.is_dir == 1, c.encrypted == 1, c.zip64 == 1), (e.is_dir(), e.is_encrypted(), e.zip64));
        }
        let mut c = std::mem::zeroed::<BkZipEntry>();
        assert_eq!(bk_zip_reader_entry(r, 3, &mut c), BK_ERR_INVALID);
        let mut idx = 99;
        let (n, nl) = text("data/big.bin");
        assert_eq!(bk_zip_reader_find(r, n, nl, &mut idx), 1);
        assert_eq!(idx, 1);
        let (n, nl) = text("missing");
        assert_eq!(bk_zip_reader_find(r, n, nl, &mut idx), 0);
        let (mut p, mut len) = (null_mut(), 0);
        ok(bk_zip_reader_read(r, 1, &mut p, &mut len));
        assert_eq!(take(p, len), big);

        // a raw copy, renamed
        let mut w = null_mut();
        ok(bk_zip_writer_new(&mut w));
        ok(bk_zip_writer_add_raw(w, r, 1, null(), 0));
        let (n, nl) = text("copy/ü.bin");
        ok(bk_zip_writer_add_raw(w, r, 1, n, nl));
        ok(bk_zip_writer_finish(w, &mut p, &mut len));
        let copy = take(p, len);
        ok(bk_zip_writer_free(w));
        let mut cr = ZipReader::from_bytes(&copy, &ZipLimits::default()).unwrap();
        assert_eq!(cr.entries()[1].name, "copy/ü.bin");
        assert_eq!(cr.entries()[0].crc32, rust.entries()[1].crc32);
        assert_eq!(cr.read(1).unwrap(), big);
        ok(bk_zip_reader_raw(r, 1, &mut p, &mut len));
        assert_eq!(take(p, len).len() as u64, rust.entries()[1].compressed_size);
        ok(bk_zip_reader_free(r));
    }
}

#[test]
fn files_and_errors() {
    let _g = serial();
    let dir = std::env::temp_dir().join(format!("bk-ffi-zip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.zip");
    let ps = path.to_str().unwrap();
    unsafe {
        let mut w = null_mut();
        ok(bk_zip_writer_new(&mut w));
        let (n, nl) = text("x.txt");
        ok(bk_zip_writer_add(w, n, nl, b"xx".as_ptr(), 2, null(), 0));
        let (pp, pl) = text(ps);
        ok(bk_zip_writer_save(w, pp, pl));
        ok(bk_zip_writer_free(w));
        let mut r = null_mut();
        ok(bk_zip_reader_open(pp, pl, null(), 0, &mut r));
        let (mut p, mut len) = (null_mut(), 0);
        ok(bk_zip_reader_read(r, 0, &mut p, &mut len));
        assert_eq!(take(p, len), b"xx");
        ok(bk_zip_reader_free(r));

        // a damaged CRC: the kind and the byte
        let mut f = std::fs::read(&path).unwrap();
        f[14] ^= 1; // the local header's CRC is not checked; the central one is
        let cd = f.windows(4).rposition(|w| w == [0x50, 0x4b, 1, 2]).unwrap();
        f[cd + 16] ^= 1;
        ok(bk_zip_reader_from_bytes(f.as_ptr(), f.len(), null(), 0, &mut r));
        assert_eq!(bk_zip_reader_read(r, 0, &mut p, &mut len), BK_ERR_DECODE);
        assert_eq!(kind(), (BK_COMPRESS_E_CHECKSUM, 30 + 5 + 4));
        assert!(message().contains("CRC-32"), "{}", message());
        ok(bk_zip_reader_free(r));

        // not an archive; bad option text placed; limits from text
        assert_eq!(bk_zip_reader_from_bytes(b"nope".as_ptr(), 4, null(), 0, &mut r), BK_ERR_DECODE);
        let (o, ol) = text(r#"{"max_entries": "many"}"#);
        assert_eq!(bk_zip_reader_from_bytes(f.as_ptr(), f.len(), o, ol, &mut r), BK_ERR_INVALID);
        assert_eq!(kind().0, BK_COMPRESS_E_TEXT);
        let (o, ol) = text(r#"{"max_entries": 0}"#);
        assert_eq!(bk_zip_reader_from_bytes(f.as_ptr(), f.len(), o, ol, &mut r), BK_ERR_LIMIT);
        let (o, ol) = text(r#"{"method": "lzma"}"#);
        ok(bk_zip_writer_new(&mut w));
        assert_eq!(bk_zip_writer_add(w, n, nl, null(), 0, o, ol), BK_ERR_INVALID);
        assert_eq!(kind().0, BK_COMPRESS_E_TEXT);
        ok(bk_zip_writer_free(w));
        assert_eq!(bk_zip_reader_info(null(), &mut std::mem::zeroed()), BK_ERR_NULL);
        ok(bk_zip_reader_free(null_mut()));
        let missing = dir.join("missing.zip");
        let (pp, pl) = text(missing.to_str().unwrap());
        assert_eq!(bk_zip_reader_open(pp, pl, null(), 0, &mut r), BK_ERR_IO);

        // safe paths
        let mut buf = [0u8; 64];
        let (n, nl) = text("a/./b//c/");
        ok(bk_zip_safe_path(n, nl, buf.as_mut_ptr(), buf.len(), &mut len));
        assert_eq!(&buf[..len], b"a/b/c");
        let (n, nl) = text("../x");
        assert_eq!(bk_zip_safe_path(n, nl, buf.as_mut_ptr(), buf.len(), &mut len), BK_ERR_INVALID);
        assert_eq!(bk_zip_reader_live_handles(), 0);
        assert_eq!(bk_zip_writer_live_handles(), 0);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
