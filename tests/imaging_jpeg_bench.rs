//! JPEG decoding speed: `cargo test --release --no-default-features --test imaging_jpeg_bench -- --ignored
//! --nocapture`. A 6-megapixel photo-like image as a baseline, progressive, 12-bit, lossless and arithmetic-coded
//! file; one thread against all cores; the whole file against 64 KiB pieces (split into reading the data and the
//! final render); every scale.

mod jpeg_writer;

use brightkiln::imaging::jpeg::{self, DecodeOptions, JpegDecoder, Scale};
use jpeg_writer::*;
use std::time::Instant;

const W: usize = 3072;
const H: usize = 2048;

fn files() -> Vec<(&'static str, Vec<u8>)> {
    let mut s = Spec::new(W, H, Color::Jfif);
    s.kind = 2;
    s.quality = 20;
    s.hv = vec![(2, 2), (1, 1), (1, 1)];
    let e = encode(&s);
    let script = std_script(&s);
    let prog = prog_file(&s, &e, &script, 0).file;
    let ar = ArOpts { dac: Dac::None, strip: false };
    let ar_seq = arith_seq(&s, &e, ar).0;
    let ar_prog = arith_prog(&s, &e, &script, ar).0;
    let mut s12 = s.clone();
    s12.precision = 12;
    let twelve = encode(&s12).file;
    let mut sl = Spec::new(W, H, Color::Plain);
    sl.kind = 2;
    let lossless = encode_lossless(&sl, 1, 0).file;
    vec![
        ("baseline 4:2:0", e.file),
        ("progressive 4:2:0", prog),
        ("12-bit 4:2:0", twelve),
        ("lossless 8-bit 4:4:4", lossless),
        ("arithmetic sequential", ar_seq),
        ("arithmetic progressive", ar_prog),
    ]
}

/// The best of three runs, in milliseconds.
fn best(f: impl Fn()) -> f64 {
    (0..3)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1000.0
        })
        .fold(f64::INFINITY, f64::min)
}

#[test]
#[ignore]
fn jpeg_decode_speed() {
    let mp = (W * H) as f64 / 1e6;
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    println!("{W} x {H} ({mp:.1} MP), {cores} cores; best of 3, ms (ms per megapixel)");
    for (name, f) in files() {
        println!("{name} ({:.2} MB)", f.len() as f64 / 1e6);
        for threads in [1, 0] {
            let label = if threads == 1 { "1 thread".to_string() } else { format!("all ({cores})") };
            let o = DecodeOptions { threads, ..DecodeOptions::default() };
            let ms = best(|| {
                jpeg::decode(&f, &o).unwrap();
            });
            println!("  whole, {label:10} {ms:8.1} ({:5.1})", ms / mp);
            // in pieces: reading the data as it arrives, then the render in finish
            let (mut read, mut render) = (f64::INFINITY, f64::INFINITY);
            for _ in 0..3 {
                let mut d = JpegDecoder::new(&o);
                let t = Instant::now();
                for p in f.chunks(64 << 10) {
                    d.feed(p).unwrap();
                }
                let t2 = Instant::now();
                d.finish().unwrap();
                read = read.min((t2 - t).as_secs_f64() * 1000.0);
                render = render.min(t2.elapsed().as_secs_f64() * 1000.0);
            }
            println!(
                "  pieces, {label:9} {:8.1} ({:5.1})  reading {read:.1}, render {render:.1}",
                read + render,
                (read + render) / mp
            );
        }
        if name.starts_with("lossless") {
            continue; // lossless files ignore the scale
        }
        for scale in [Scale::Half, Scale::Quarter, Scale::Eighth] {
            let mut line = format!("  {scale:?}:");
            for threads in [1, 0] {
                let o = DecodeOptions { threads, scale, ..DecodeOptions::default() };
                let ms = best(|| {
                    jpeg::decode(&f, &o).unwrap();
                });
                line += &format!("  {} {ms:7.1} ({:5.1})", if threads == 1 { "1 thread" } else { "all" }, ms / mp);
            }
            println!("{line}");
        }
    }
}
