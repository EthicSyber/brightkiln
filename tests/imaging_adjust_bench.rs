//! A rough timing of piece 3c's adjustments on a 6 MP RGBA8 photo-like image: levels and curves (exact per-code
//! tables), hue / saturation / lightness and vibrance (floats), exposure in linear light, auto levels and a
//! histogram; and blend modes (multiply, soft light, hue) and compositing over (an opaque source, a partly
//! transparent one, and an opaque one through a grey mask) of a second such image, at 1 thread and all cores (run with `cargo test --release --test imaging_adjust_bench --
//! --ignored --nocapture`).

use brightkiln::imaging::adjust::*;
use brightkiln::imaging::composite::{blend, composite, BlendMode, Composite, Mask};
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

type Run = Box<dyn Fn(&Raster, AdjustOptions)>;

#[test]
#[ignore]
fn bench_imaging_adjust() {
    let img = photo(3000, 2000);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    println!("6 MP RGBA8, ms at 1 thread / {cores} threads");
    let l = Level { in_black: 0.05, in_white: 0.9, gamma: 1.2, ..Default::default() };
    let c = Curve::new(vec![[0.0, 0.0], [0.3, 0.22], [0.7, 0.8], [1.0, 1.0]]);
    let src = photo(3000, 2000);
    let px: Vec<u8> = src.to_bytes().as_chunks::<4>().0.iter().flat_map(|p| [p[1], p[0], p[2], p[0] ^ p[2]]).collect();
    let half = Raster::from_bytes(3000, 2000, PixelFormat::RGBA8, &px).unwrap();
    let m: Vec<u8> = (0..3000 * 2000u32).map(|i| ((i % 3000) * 255 / 2999) as u8).collect();
    let mask = Raster::from_bytes(3000, 2000, PixelFormat::GREY8, &m).unwrap();
    let (s1, s2, s3, s4, s5, s6) = (src.clone(), src.clone(), src.clone(), src.clone(), half, src);
    let rows: Vec<(&str, Run)> = vec![
        ("levels", Box::new(move |i, b| drop(levels(i, &Levels { master: l, base: b, ..Default::default() })))),
        ("curves", Box::new(move |i, b| drop(curves(i, &Curves { master: c.clone(), base: b, ..Default::default() })))),
        ("hsl", Box::new(|i, b| drop(hsl(i, &Hsl { hue: 30.0, saturation: 1.2, lightness: 0.05, base: b })))),
        ("vibrance", Box::new(|i, b| drop(vibrance(i, &Vibrance { amount: 0.5, base: b })))),
        ("exposure", Box::new(|i, b| drop(exposure(i, &Exposure { stops: 0.5, base: b, ..Default::default() })))),
        ("auto levels", Box::new(|i, b| drop(auto_levels(i, &AutoLevels { base: b, ..Default::default() })))),
        (
            "histogram",
            Box::new(|i, b| drop(histogram(i, &HistogramOptions { threads: b.threads, ..Default::default() }))),
        ),
        ("multiply", Box::new(move |i, b| drop(blend(i, &s1, BlendMode::Multiply, &b)))),
        ("soft light", Box::new(move |i, b| drop(blend(i, &s2, BlendMode::SoftLight, &b)))),
        ("hue", Box::new(move |i, b| drop(blend(i, &s3, BlendMode::Hue, &b)))),
        ("over", Box::new(move |i, b| drop(composite(i, &s4, &Composite { base: b, ..Default::default() })))),
        ("over alpha", Box::new(move |i, b| drop(composite(i, &s5, &Composite { base: b, ..Default::default() })))),
        (
            "over mask",
            Box::new(move |i, b| {
                let o = Composite { mask: Some(Mask::new(mask.clone())), base: b, ..Default::default() };
                drop(composite(i, &s6, &o))
            }),
        ),
    ];
    for (what, run) in rows {
        let mut ms = Vec::new();
        for t in [1, 0] {
            let t0 = Instant::now();
            run(&img, AdjustOptions { threads: t, ..Default::default() });
            ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        println!("{what:>12} {:8.1} {:8.1}", ms[0], ms[1]);
    }
}
