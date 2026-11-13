//! JPEG rendering on threads: every process (sequential, progressive, lossless, each Huffman- and
//! arithmetic-coded), every scale, CMYK kept or converted, odd sampling and nearest upsampling give the same pixels
//! for every thread count, whole files and snapshots alike; cancelling.
#![allow(clippy::needless_range_loop)]

mod jpeg_writer;

use brightkiln::imaging::jpeg::{self, CmykOutput, DecodeOptions, JpegDecoder, Scale, Upsampling};
use brightkiln::imaging::{ErrorKind, Raster};
use jpeg_writer::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Thread counts compared with one thread (0 is one per core).
const THREADS: [usize; 5] = [2, 3, 4, 7, 0];
const SCALES: [Scale; 4] = [Scale::Full, Scale::Half, Scale::Quarter, Scale::Eighth];

/// Big enough to be rendered on threads (more than 2^16 samples): several tiles and several bands of block rows.
fn spec(color: Color) -> Spec {
    let mut s = Spec::new(301, 263, color);
    s.kind = 2;
    s
}

/// Decodes `f` with `o` at one thread and at each of [`THREADS`], expecting the same pixels.
fn same_for_all_threads(f: &[u8], o: DecodeOptions, what: &str) -> Raster {
    let one = jpeg::decode(f, &DecodeOptions { threads: 1, ..o }).unwrap_or_else(|e| panic!("{what}: {e}"));
    for t in THREADS {
        let d = jpeg::decode(f, &DecodeOptions { threads: t, ..o }).unwrap();
        assert!(d.raster == one.raster, "{what}: {t} threads differ from 1");
        assert_eq!(d.warnings, one.warnings, "{what}");
    }
    one.raster
}

/// [`same_for_all_threads`] at every scale, and with nearest upsampling.
fn check(f: &[u8], what: &str) {
    for scale in SCALES {
        let o = DecodeOptions { scale, ..DecodeOptions::default() };
        same_for_all_threads(f, o, &format!("{what} {scale:?}"));
    }
    let o = DecodeOptions { upsampling: Upsampling::Nearest, ..DecodeOptions::default() };
    same_for_all_threads(f, o, &format!("{what} nearest"));
}

/// Feeds `f` in pieces to a one-thread and an all-cores decoder side by side; their snapshots after every few
/// pieces and their results are the same.
fn snapshots_agree(f: &[u8], scale: Scale, what: &str) {
    let o = DecodeOptions { scale, ..DecodeOptions::default() };
    let mut a = JpegDecoder::new(&DecodeOptions { threads: 1, ..o });
    let mut b = JpegDecoder::new(&DecodeOptions { threads: 0, ..o });
    let mut shots = 0;
    for (i, p) in f.chunks(f.len().div_ceil(23)).enumerate() {
        a.feed(p).unwrap();
        b.feed(p).unwrap();
        if i % 3 == 2 {
            let (x, y) = (a.snapshot().unwrap(), b.snapshot().unwrap());
            assert!(x == y, "{what}: snapshot after piece {i}");
            shots += x.is_some() as u32;
        }
    }
    assert!(shots > 0, "{what}");
    assert!(a.finish().unwrap().raster == b.finish().unwrap().raster, "{what}");
}

#[test]
fn sequential_files_render_the_same_on_any_thread_count() {
    for color in [Color::Grey, Color::Jfif, Color::RgbIds] {
        let s = spec(color);
        check(&encode(&s).file, &format!("{color:?}"));
    }
    let mut s = spec(Color::Jfif);
    s.hv = vec![(2, 2), (1, 1), (1, 1)];
    s.restart = 5;
    check(&encode(&s).file, "4:2:0");
    let mut s = spec(Color::Plain);
    s.hv = vec![(1, 2), (3, 1), (2, 3)];
    s.seed = 9;
    check(&encode(&s).file, "odd sampling");
    let mut s = spec(Color::Jfif);
    s.precision = 12;
    s.hv = vec![(2, 1), (1, 1), (1, 1)];
    check(&encode(&s).file, "12-bit");
}

#[test]
fn four_component_files_render_the_same_on_any_thread_count() {
    for color in [Color::CmykApp14, Color::CmykPlain, Color::Ycck] {
        let mut s = spec(color);
        s.hv = vec![(2, 2), (1, 1), (1, 2), (2, 1)];
        let f = encode(&s).file;
        for cmyk in [CmykOutput::Rgb, CmykOutput::Keep] {
            for scale in [Scale::Full, Scale::Quarter] {
                let o = DecodeOptions { cmyk, scale, ..DecodeOptions::default() };
                same_for_all_threads(&f, o, &format!("{color:?} {cmyk:?} {scale:?}"));
            }
        }
    }
}

#[test]
fn progressive_files_render_the_same_on_any_thread_count() {
    for (twelve, hv) in [(false, vec![(2, 2), (1, 1), (1, 1)]), (true, vec![(1, 1), (1, 2), (2, 1)])] {
        let mut s = spec(Color::Jfif);
        s.hv = hv;
        if twelve {
            s.precision = 12;
        }
        let e = encode(&s);
        let p = prog_file(&s, &e, &std_script(&s), 0);
        check(&p.file, &format!("progressive twelve={twelve}"));
        for scale in [Scale::Full, Scale::Eighth] {
            snapshots_agree(&p.file, scale, &format!("progressive snapshots twelve={twelve} {scale:?}"));
        }
    }
}

#[test]
fn lossless_files_render_the_same_on_any_thread_count() {
    for (precision, color, pred) in [(8u8, Color::Grey, 1u8), (12, Color::Plain, 4), (16, Color::RgbIds, 7)] {
        let mut s = spec(color);
        s.precision = precision;
        if color.comps() == 3 {
            s.hv = vec![(2, 1), (1, 1), (1, 2)];
        }
        let e = encode_lossless(&s, pred, 0);
        let what = format!("lossless {precision}-bit");
        same_for_all_threads(&e.file, DecodeOptions::default(), &what);
        let o = DecodeOptions { upsampling: Upsampling::Nearest, ..DecodeOptions::default() };
        same_for_all_threads(&e.file, o, &what);
        snapshots_agree(&e.file, Scale::Full, &what);
    }
}

#[test]
fn arithmetic_files_render_the_same_on_any_thread_count() {
    let o = ArOpts { dac: Dac::Random(5), strip: true };
    let mut s = spec(Color::Jfif);
    s.hv = vec![(2, 2), (1, 1), (1, 1)];
    let e = encode(&s);
    let (seq, _) = arith_seq(&s, &e, o);
    check(&seq, "arithmetic sequential");
    let (prog, _) = arith_prog(&s, &e, &std_script(&s), o);
    check(&prog, "arithmetic progressive");
    snapshots_agree(&prog, Scale::Half, "arithmetic progressive snapshots");
    let mut s = spec(Color::Plain);
    s.precision = 10;
    let le = arith_lossless(&s, &encode_lossless(&s, 6, 1), o);
    same_for_all_threads(&le.file, DecodeOptions::default(), "arithmetic lossless");
    snapshots_agree(&le.file, Scale::Full, "arithmetic lossless snapshots");
}

#[test]
fn damaged_files_render_the_same_on_any_thread_count() {
    let mut s = spec(Color::Jfif);
    s.restart = 3;
    let e = encode(&s);
    let mut f = e.file.clone();
    // a restart marker out of order inside the first scan: skipped to the next one, those blocks mid grey
    let at = e.scans[0] + find(&f[e.scans[0]..], &[0xFF, 0xD1]);
    f[at + 1] = 0xD5;
    let o = DecodeOptions { allow_partial: true, ..DecodeOptions::default() };
    assert!(!jpeg::decode(&f, &o).unwrap().warnings.is_empty());
    same_for_all_threads(&f, o, "damaged");
    // a file cut short
    let o = DecodeOptions { allow_partial: true, ..DecodeOptions::default() };
    same_for_all_threads(&e.file[..e.file.len() * 2 / 3], o, "cut short");
}

#[test]
fn small_images_and_one_thread_agree() {
    // under the size where threads start: one thread whatever is asked, and the same pixels
    for (w, h) in [(1, 1), (9, 7), (64, 64), (257, 255)] {
        let s = Spec::new(w, h, Color::Jfif);
        same_for_all_threads(&encode(&s).file, DecodeOptions::default(), &format!("{w}x{h}"));
    }
}

#[test]
fn cancelling_stops_feeding_and_rendering() {
    let s = spec(Color::Jfif);
    let f = encode(&s).file;
    // set before the end: the next feed fails, and so does everything after it
    let stop = Arc::new(AtomicBool::new(false));
    let mut d = JpegDecoder::new(&DecodeOptions::default()).with_cancel(stop.clone());
    d.feed(&f[..f.len() / 2]).unwrap();
    assert!(d.snapshot().unwrap().is_some());
    stop.store(true, Ordering::Relaxed);
    let e = d.snapshot().unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);
    assert_eq!(d.feed(&f[f.len() / 2..]).unwrap_err().kind, ErrorKind::Cancelled);
    stop.store(false, Ordering::Relaxed);
    assert_eq!(d.feed(&[]).unwrap_err().kind, ErrorKind::Cancelled, "a cancelled decoder stays failed");
    assert_eq!(d.finish().unwrap_err().kind, ErrorKind::Cancelled);
    // set after the last feed: rendering in finish stops, on one thread or several
    for threads in [1, 0] {
        let stop = Arc::new(AtomicBool::new(false));
        let mut d = JpegDecoder::new(&DecodeOptions { threads, ..DecodeOptions::default() }).with_cancel(stop.clone());
        d.feed(&f).unwrap();
        stop.store(true, Ordering::Relaxed);
        assert_eq!(d.finish().unwrap_err().kind, ErrorKind::Cancelled);
    }
    // a flag never set changes nothing
    let d = JpegDecoder::new(&DecodeOptions::default()).with_cancel(Arc::new(AtomicBool::new(false)));
    let mut d = d;
    d.feed(&f).unwrap();
    assert!(d.finish().unwrap().raster == jpeg::decode(&f, &DecodeOptions::default()).unwrap().raster);
}
