//! One control for long calls (0.36 1b2): the Rust `_on` forms of the data, compress, zip and ECS calls give the
//! plain calls' results with a cancel flag that is not set (their smaller steps included), stop with their
//! module's cancelled error when it is set before or during the call, and leave things as they were; the C
//! `_ctl` forms through a `BkControl` likewise, with `BK_ERR_CANCELLED`, and the imaging control's old names
//! still reach the same handles.

use brightkiln::compress::zip::{EntryOptions, ZipLimits, ZipReader, ZipWriter};
use brightkiln::compress::{
    deflate_on, deflate_with, inflate_on, inflate_with, DeflateOptions, ErrorKind, Format, InflateOptions,
};
use brightkiln::data::{Document, ErrorKind as DataErrorKind, Format as DataFormat, ReadOptions, WriteOptions};
use brightkiln::ecs::{World, WorldTextErrorKind};
use brightkiln::*;
use std::os::raw::c_char;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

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

/// A runner whose flag is not set (so the `_on` calls take their stepped paths), and the flag.
fn flagged() -> (Runner, Arc<AtomicBool>) {
    let flag = Arc::new(AtomicBool::new(false));
    (Runner::new(1).with_cancel(flag.clone()), flag)
}

fn cancelled_runner() -> Runner {
    Runner::new(1).with_cancel(Arc::new(AtomicBool::new(true)))
}

/// Bytes that compress somewhat: a xorshift stream folded to 16 values, with runs.
fn sample(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    let mut v = Vec::with_capacity(n);
    while v.len() < n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let run = 1 + (x >> 60) as usize;
        let b = b'a' + (x & 15) as u8;
        for _ in 0..run.min(n - v.len()) {
            v.push(b);
        }
    }
    v
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bk_control_{}_{name}", std::process::id()));
    let _ = std::fs::remove_file(&d);
    d
}

// ------------------------------------------------------------------ compress

#[test]
fn deflate_on_gives_the_same_bytes_in_steps() {
    let (run, _flag) = flagged();
    for (n, seed) in [(0usize, 1u64), (1, 2), (70_000, 3), (1_500_000, 4)] {
        let data = sample(n, seed);
        for format in [Format::Raw, Format::Zlib, Format::Gzip] {
            for level in [0u8, 1, 6, 9] {
                let o = DeflateOptions { level, ..DeflateOptions::new(format) };
                assert_eq!(deflate_on(&data, &o, &run).unwrap(), deflate_with(&data, &o).unwrap(), "{n} {level}");
            }
        }
    }
}

#[test]
fn inflate_on_gives_the_same_bytes_in_steps() {
    let (run, _flag) = flagged();
    for (n, seed) in [(0usize, 5u64), (300_000, 6), (3_000_000, 7)] {
        let data = sample(n, seed);
        for format in [Format::Raw, Format::Zlib, Format::Gzip] {
            let z = deflate_with(&data, &DeflateOptions { level: 1, ..DeflateOptions::new(format) }).unwrap();
            let o = InflateOptions::new(format);
            assert_eq!(inflate_on(&z, &o, &run).unwrap(), data);
            assert_eq!(inflate_on(&z, &o, &run), inflate_with(&z, &o));
        }
    }
    // stored data: 3 MiB of input in 1 MiB steps
    let data = sample(3 << 20, 8);
    let z = deflate_with(&data, &DeflateOptions { level: 0, ..DeflateOptions::new(Format::Zlib) }).unwrap();
    assert_eq!(inflate_on(&z, &InflateOptions::new(Format::Zlib), &run).unwrap(), data);
    // errors are the same too: a cut stream, data after the end
    let o = InflateOptions::new(Format::Zlib);
    assert_eq!(inflate_on(&z[..z.len() - 3], &o, &run), inflate_with(&z[..z.len() - 3], &o));
    let mut more = z.clone();
    more.extend_from_slice(b"xyz");
    assert_eq!(inflate_on(&more, &o, &run), inflate_with(&more, &o));
}

/// A gzip member ending exactly where a 1 MiB input step does, with another member after it.
#[test]
fn inflate_on_reads_on_past_a_member_ending_at_a_step() {
    let gz = |n: usize| {
        deflate_with(&vec![9u8; n], &DeflateOptions { level: 0, ..DeflateOptions::new(Format::Gzip) }).unwrap()
    };
    // a stored member's length grows by one per byte of data (and by 5 per 64 KiB block): find 1 MiB exactly
    let (mut lo, mut hi) = (0usize, 1 << 20);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if gz(mid).len() < 1 << 20 {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let first = gz(lo);
    assert_eq!(first.len(), 1 << 20, "a stored member of exactly 1 MiB");
    let mut two = first.clone();
    two.extend_from_slice(&deflate_with(b"after", &DeflateOptions::new(Format::Gzip)).unwrap());
    let (run, _flag) = flagged();
    let all = InflateOptions { all_members: true, ..InflateOptions::new(Format::Gzip) };
    let got = inflate_on(&two, &all, &run).unwrap();
    assert_eq!(got.len(), lo + 5);
    assert_eq!(&got[lo..], b"after");
    assert_eq!(Ok(got), inflate_with(&two, &all));
    let one = InflateOptions { all_members: false, ..InflateOptions::new(Format::Gzip) };
    assert_eq!(inflate_on(&two, &one, &run), inflate_with(&two, &one));
}

#[test]
fn compress_calls_stop_when_cancelled() {
    let data = sample(200_000, 9);
    let z = deflate_with(&data, &DeflateOptions::new(Format::Zlib)).unwrap();
    let run = cancelled_runner();
    assert_eq!(deflate_on(&data, &DeflateOptions::new(Format::Zlib), &run).unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(inflate_on(&z, &InflateOptions::new(Format::Zlib), &run).unwrap_err().kind, ErrorKind::Cancelled);
}

/// The flag set from another thread while the call runs stops it before the end.
#[test]
fn a_cancel_from_another_thread_stops_a_long_call() {
    let data = sample(48 << 20, 10);
    let z = deflate_with(&data, &DeflateOptions { level: 1, ..DeflateOptions::new(Format::Raw) }).unwrap();
    for which in 0..2 {
        let (run, flag) = flagged();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(2));
            flag.store(true, Ordering::Relaxed);
        });
        let e = if which == 0 {
            deflate_on(&data, &DeflateOptions { level: 9, ..DeflateOptions::new(Format::Raw) }, &run).unwrap_err()
        } else {
            inflate_on(&z, &InflateOptions::new(Format::Raw), &run).unwrap_err()
        };
        t.join().unwrap();
        assert_eq!(e.kind, ErrorKind::Cancelled, "{which}");
    }
}

// ------------------------------------------------------------------ zip

fn archive(entries: usize, size: usize) -> Vec<u8> {
    let mut w = ZipWriter::new(Vec::new());
    for i in 0..entries {
        w.add(&format!("e{i}.txt"), &sample(size, i as u64 + 11), &EntryOptions::default()).unwrap();
    }
    w.finish().unwrap()
}

#[test]
fn zip_calls_on_a_runner() {
    let (run, _flag) = flagged();
    let zip = archive(3000, 10);
    let path = temp("list.zip");
    std::fs::write(&path, &zip).unwrap();
    let mut r = ZipReader::open_on(&path, &ZipLimits::default(), &run).unwrap();
    assert_eq!(r.len(), 3000);
    assert_eq!(r.read_on(2999, &run).unwrap(), sample(10, 2999 + 11));
    let cut = cancelled_runner();
    assert_eq!(ZipReader::open_on(&path, &ZipLimits::default(), &cut).unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(r.read_on(0, &cut).unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(r.read(0).unwrap(), sample(10, 11), "the reader goes on after a cancel");
    std::fs::remove_file(&path).unwrap();

    // a big entry read in 256 KiB steps
    let big = sample(3 << 20, 12);
    let mut w = ZipWriter::new(Vec::new());
    w.add_on("big", &big, &EntryOptions::default(), &run).unwrap();
    assert_eq!(w.add_on("no", b"x", &EntryOptions::default(), &cut).unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(w.len(), 1, "nothing added when cancelled");
    w.add("small", b"x", &EntryOptions::default()).unwrap();
    let bytes = w.finish_on(&run).unwrap();
    let mut plain = ZipWriter::new(Vec::new());
    plain.add("big", &big, &EntryOptions::default()).unwrap();
    plain.add("small", b"x", &EntryOptions::default()).unwrap();
    assert_eq!(bytes, plain.finish().unwrap(), "the same archive as the plain calls");
    let mut r = ZipReader::from_bytes(&bytes, &ZipLimits::default()).unwrap();
    assert_eq!(r.read_on(0, &run).unwrap(), big);
    let mut w = ZipWriter::new(Vec::new());
    w.add("a", b"a", &EntryOptions::default()).unwrap();
    assert_eq!(w.finish_on(&cut).unwrap_err().kind, ErrorKind::Cancelled);
}

// ------------------------------------------------------------------ data

fn json_text(items: usize) -> String {
    let mut s = String::from("[");
    for i in 0..items {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("{{\"id\": {i}, \"name\": \"item {i}\", \"tags\": [\"a\", \"b\"]}}"));
    }
    s.push(']');
    s
}

#[test]
fn data_reads_on_a_runner() {
    let (run, _flag) = flagged();
    let text = json_text(20_000);
    let o = ReadOptions::default();
    let plain = Document::read_json(text.as_bytes(), &o).unwrap();
    let w = WriteOptions::default();
    let doc = Document::read_on(DataFormat::Json, text.as_bytes(), &o, &run).unwrap();
    assert_eq!(doc.to_json(doc.root(), &w).unwrap(), plain.to_json(plain.root(), &w).unwrap());
    // every format, through bytes and through a file
    for f in [DataFormat::Xml, DataFormat::Csv, DataFormat::Binary] {
        let bytes = match f {
            DataFormat::Xml => {
                let mut s = String::from("<r>");
                for i in 0..5000 {
                    s.push_str(&format!("<i n=\"{i}\">text {i}</i>"));
                }
                s.push_str("</r>");
                s.into_bytes()
            }
            DataFormat::Csv => (0..20_000).map(|i| format!("{i},name {i},x\n")).collect::<String>().into_bytes(),
            _ => plain.to_binary(plain.root(), &w).unwrap(),
        };
        let a = Document::read_on(f, &bytes, &o, &run).unwrap();
        let path = temp("doc.data");
        std::fs::write(&path, &bytes).unwrap();
        let b = Document::load_on(f, &path, &o, &run).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(a.to_binary(a.root(), &w).unwrap(), b.to_binary(b.root(), &w).unwrap());
        let e = Document::read_on(f, &bytes, &o, &cancelled_runner()).unwrap_err();
        assert_eq!(e.kind, DataErrorKind::Cancelled);
        assert!(e.is_cancelled());
    }
    let e = Document::load_on(DataFormat::Json, temp("missing.json"), &o, &run).unwrap_err();
    assert_eq!(e.kind, DataErrorKind::Io);
    assert_eq!(Document::parse_json("[1,").unwrap_err().kind, DataErrorKind::Invalid);
    // a big read stopped from another thread
    let big = json_text(400_000);
    let (run, flag) = flagged();
    let t = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(2));
        flag.store(true, Ordering::Relaxed);
    });
    let e = Document::read_on(DataFormat::Json, big.as_bytes(), &o, &run).unwrap_err();
    t.join().unwrap();
    assert!(e.is_cancelled(), "{e}");
}

// ------------------------------------------------------------------ ECS

#[test]
fn world_load_on_a_runner() {
    let mut w = World::new();
    for _ in 0..3000 {
        w.spawn();
    }
    let path = temp("world.txt");
    w.save(&path).unwrap();
    let (run, _flag) = flagged();
    let mut a = World::new();
    assert_eq!(a.load_on(&path, &run).unwrap().len(), 3000);
    let mut b = World::new();
    b.load(&path).unwrap();
    assert_eq!(a.to_text(), b.to_text());
    let mut c = World::new();
    let e = c.load_on(&path, &cancelled_runner()).unwrap_err();
    assert_eq!(e.kind, WorldTextErrorKind::Cancelled);
    assert!(e.is_cancelled());
    assert_eq!(c.len(), 0, "nothing added when cancelled");
    std::fs::remove_file(&path).unwrap();
    assert_eq!(c.load(&path).unwrap_err().kind, WorldTextErrorKind::Io);
}

// ------------------------------------------------------------------ C

fn control() -> *mut BkControl {
    let mut c = null_mut();
    ok(unsafe { bk_control_new(&mut c) });
    c
}

fn compress_kind() -> u32 {
    let (mut kind, mut off) = (0u32, 0u64);
    unsafe { bk_compress_error(&mut kind, &mut off) };
    kind
}

#[test]
fn c_compress_and_zip_with_a_control() {
    let _g = serial();
    let before = (bk_control_live_handles(), bk_zip_reader_live_handles(), bk_zip_writer_live_handles());
    let c = control();
    let data = sample(400_000, 20);
    unsafe {
        // a control that is not cancelled: the plain call's bytes; null: the plain call
        let (mut p, mut n) = (null_mut(), 0usize);
        ok(bk_deflate_ctl(data.as_ptr(), data.len(), BK_COMPRESS_GZIP, 6, c, &mut p, &mut n));
        let z = std::slice::from_raw_parts(p, n).to_vec();
        bk_buffer_free(p, n);
        assert_eq!(z, deflate_with(&data, &DeflateOptions::new(Format::Gzip)).unwrap());
        ok(bk_inflate_ctl(z.as_ptr(), z.len(), BK_COMPRESS_AUTO, 0, null(), &mut p, &mut n));
        assert_eq!(std::slice::from_raw_parts(p, n), &data[..]);
        bk_buffer_free(p, n);
        // cancelled
        ok(bk_control_cancel(c));
        assert_eq!(bk_deflate_ctl(data.as_ptr(), data.len(), BK_COMPRESS_RAW, 6, c, &mut p, &mut n), BK_ERR_CANCELLED);
        assert_eq!(compress_kind(), BK_COMPRESS_E_CANCELLED);
        assert_eq!(bk_inflate_ctl(z.as_ptr(), z.len(), BK_COMPRESS_GZIP, 0, c, &mut p, &mut n), BK_ERR_CANCELLED);
        assert_eq!(compress_kind(), BK_COMPRESS_E_CANCELLED);
        ok(bk_control_reset(c));

        // zip: open, read, add and save
        let zip = archive(5, 1000);
        let path = temp("c.zip");
        std::fs::write(&path, &zip).unwrap();
        let pb = path.as_os_str().as_encoded_bytes();
        let pp = pb.as_ptr() as *const c_char;
        let mut r = null_mut();
        ok(bk_zip_reader_open_ctl(pp, pb.len(), null(), 0, c, &mut r));
        ok(bk_zip_reader_read_ctl(r, 4, c, &mut p, &mut n));
        assert_eq!(std::slice::from_raw_parts(p, n), &sample(1000, 4 + 11)[..]);
        bk_buffer_free(p, n);
        ok(bk_control_cancel(c));
        assert_eq!(bk_zip_reader_read_ctl(r, 4, c, &mut p, &mut n), BK_ERR_CANCELLED);
        ok(bk_zip_reader_read(r, 4, &mut p, &mut n));
        bk_buffer_free(p, n);
        let mut r2 = null_mut();
        assert_eq!(bk_zip_reader_open_ctl(pp, pb.len(), null(), 0, c, &mut r2), BK_ERR_CANCELLED);
        assert!(r2.is_null());
        ok(bk_zip_reader_free(r));

        let mut w = null_mut();
        ok(bk_zip_writer_new(&mut w));
        let name = "a.txt";
        let np = name.as_ptr() as *const c_char;
        assert_eq!(bk_zip_writer_add_ctl(w, np, name.len(), data.as_ptr(), data.len(), null(), 0, c), BK_ERR_CANCELLED);
        assert_eq!(bk_zip_writer_save_ctl(w, pp, pb.len(), c), BK_ERR_CANCELLED);
        ok(bk_control_reset(c));
        ok(bk_zip_writer_add_ctl(w, np, name.len(), data.as_ptr(), data.len(), null(), 0, c));
        ok(bk_zip_writer_save_ctl(w, pp, pb.len(), c));
        ok(bk_zip_writer_free(w));
        let mut zr = ZipReader::open(&path, &ZipLimits::default()).unwrap();
        assert_eq!(zr.len(), 1, "the cancelled add left nothing behind");
        assert_eq!(zr.read(0).unwrap(), data);
        drop(zr);
        std::fs::remove_file(&path).unwrap();

        // a freed control is refused
        ok(bk_control_free(c));
        assert_eq!(bk_deflate_ctl(data.as_ptr(), 10, BK_COMPRESS_RAW, 6, c, &mut p, &mut n), BK_ERR_HANDLE);
    }
    assert_eq!(before, (bk_control_live_handles(), bk_zip_reader_live_handles(), bk_zip_writer_live_handles()));
}

#[test]
fn c_data_and_ecs_with_a_control() {
    let _g = serial();
    let c = control();
    let text = json_text(1000);
    let path = temp("c.json");
    std::fs::write(&path, &text).unwrap();
    let pb = path.as_os_str().as_encoded_bytes();
    let pp = pb.as_ptr() as *const c_char;
    unsafe {
        let mut o = std::mem::zeroed::<BkDataOptions>();
        ok(bk_data_options_default(&mut o));
        let mut d = null_mut();
        ok(bk_data_parse_ctl(BK_DATA_JSON, text.as_ptr(), text.len(), &o, c, &mut d));
        let (mut n1, mut n2) = (0usize, 0usize);
        ok(bk_data_node_count(d, &mut n1));
        ok(bk_data_doc_free(d));
        ok(bk_data_load_ctl(BK_DATA_JSON, pp, pb.len(), &o, null(), &mut d));
        ok(bk_data_node_count(d, &mut n2));
        ok(bk_data_doc_free(d));
        assert_eq!(n1, n2);
        ok(bk_control_cancel(c));
        d = null_mut();
        assert_eq!(bk_data_parse_ctl(BK_DATA_JSON, text.as_ptr(), text.len(), &o, c, &mut d), BK_ERR_CANCELLED);
        assert_eq!(bk_data_load_ctl(BK_DATA_JSON, pp, pb.len(), &o, c, &mut d), BK_ERR_CANCELLED);
        assert!(d.is_null());
        ok(bk_control_reset(c));
        std::fs::remove_file(&path).unwrap();

        // a world file
        let mut w = World::new();
        for _ in 0..10 {
            w.spawn();
        }
        let wpath = temp("c_world.txt");
        w.save(&wpath).unwrap();
        let wb = wpath.as_os_str().as_encoded_bytes();
        let mut world = null_mut();
        ok(bk_ecs_world_new(&mut world));
        let (mut roots, mut count, mut line) = ([0u64; 16], 0usize, 0u32);
        ok(bk_ecs_world_load_ctl(
            world,
            wb.as_ptr() as *const c_char,
            wb.len(),
            c,
            roots.as_mut_ptr(),
            16,
            &mut count,
            &mut line,
        ));
        assert_eq!(count, 10);
        ok(bk_control_cancel(c));
        let r = bk_ecs_world_load_ctl(
            world,
            wb.as_ptr() as *const c_char,
            wb.len(),
            c,
            roots.as_mut_ptr(),
            16,
            &mut count,
            &mut line,
        );
        assert_eq!((r, line), (BK_ERR_CANCELLED, 0));
        let mut len = 0usize;
        ok(bk_ecs_len(world, &mut len));
        assert_eq!(len, 10, "nothing added when cancelled");
        ok(bk_ecs_world_free(world));
        std::fs::remove_file(&wpath).unwrap();
    }
    unsafe { ok(bk_control_free(c)) };
}
