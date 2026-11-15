//! A rough timing of piece 3b's resizing on a 6 MP RGBA8 photo-like image: down by 2, 3.7 and 8 and up by 2 with
//! each kernel, then rotations by 17° (Lanczos 3 and bilinear) and 90° (a lossless move), at 1 thread and all
//! cores (run with `cargo test --release --test imaging_resample_bench --
//! --ignored --nocapture`).

use brightkiln::imaging::resample::{resize_by, rotate, Resize, Sampler, Transform};
use brightkiln::imaging::{PixelFormat, Raster};
use std::time::Instant;

fn photo(w: u32, h: u32) -> Raster {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let n = (x.wrapping_mul(2654435761) ^ y.wrapping_mul(40503)) >> 28;
            px.extend_from_slice(&[(x / 12) as u8, (y / 8) as u8, ((x + y) / 24) as u8 ^ n as u8, 255]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap()
}

#[test]
#[ignore]
fn bench_imaging_resample() {
    let img = photo(3000, 2000);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    println!("6 MP RGBA8, ms at 1 thread / {cores} threads");
    let samplers =
        [Sampler::Nearest, Sampler::Bilinear, Sampler::CatmullRom, Sampler::Mitchell, Sampler::Lanczos3, Sampler::Box];
    for (what, s) in [("down 2", 0.5), ("down 3.7", 1.0 / 3.7), ("down 8", 0.125), ("up 2", 2.0)] {
        for k in samplers {
            let mut ms = Vec::new();
            for t in [1, 0] {
                let mut o = Resize { sampler: k, ..Default::default() };
                o.base.threads = t;
                let t0 = Instant::now();
                let r = resize_by(&img, s, s, &o).unwrap();
                ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                std::hint::black_box(r);
            }
            println!("{what:>9} {:<11} {:8.1} {:8.1}", format!("{k:?}"), ms[0], ms[1]);
        }
    }
    for (what, deg, k) in
        [("rot 17", 17.0, Sampler::Lanczos3), ("rot 17", 17.0, Sampler::Bilinear), ("rot 90", 90.0, Sampler::Lanczos3)]
    {
        let mut ms = Vec::new();
        for t in [1, 0] {
            let mut o = Transform { sampler: k, ..Default::default() };
            o.base.threads = t;
            let t0 = Instant::now();
            let r = rotate(&img, deg, &o).unwrap();
            ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box(r);
        }
        let k = if deg == 90.0 { "lossless".to_string() } else { format!("{k:?}") };
        println!("{what:>9} {k:<11} {:8.1} {:8.1}", ms[0], ms[1]);
    }
}
