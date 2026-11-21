//! Speed and size of the lossy encoders on a 6 MP photo-like image (gradients, waves, hard edges and noise): each
//! row is the encode time (best of 3, ms) on one thread and on one per core, the file size and the PSNR of our
//! decoding against the source.
//!
//! `cargo test --release --no-default-features --test imaging_lossy_bench -- --ignored --nocapture`

use brightkiln::imaging::jpeg::{self, EncodeOptions, Subsampling};
use brightkiln::imaging::{ImageMeta, PixelFormat, Raster};
use std::time::Instant;

const W: u32 = 3000;
const H: u32 = 2000;

fn photo() -> Raster {
    let mut seed = 7u64;
    let mut b = Vec::with_capacity((W * H * 3) as usize);
    for y in 0..H {
        for x in 0..W {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let n = ((seed >> 33) % 13) as i32 - 6;
            let edge = if (x / 211 + y / 137).is_multiple_of(4) { 50 } else { 0 };
            let wave = (40.0 * ((x as f32 / 37.0).sin() * (y as f32 / 53.0).cos())) as i32;
            for c in [x * 255 / W, y * 255 / H, (x + y) * 127 / (W + H) + 64] {
                b.push((c as i32 + n + edge + wave).clamp(0, 255) as u8);
            }
        }
    }
    Raster::from_bytes(W, H, PixelFormat::RGB8, &b).unwrap()
}

fn best(f: impl Fn()) -> f64 {
    (0..3)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1000.0
        })
        .fold(f64::INFINITY, f64::min)
}

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let mse = a.iter().zip(b).map(|(&x, &y)| (x as f64 - y as f64).powi(2)).sum::<f64>() / a.len() as f64;
    10.0 * (255.0 * 255.0 / mse).log10()
}

#[test]
#[ignore]
fn lossy_encoders() {
    let img = photo();
    let src = img.to_bytes();
    println!("{:<34} {:>9} {:>9} {:>10} {:>7}", "JPEG (6 MP RGB)", "1 thread", "all", "bytes", "PSNR");
    let rows: Vec<(&str, EncodeOptions)> = vec![
        ("quality 50, 4:2:0", EncodeOptions { quality: 50, ..Default::default() }),
        ("quality 75, 4:2:0", EncodeOptions::default()),
        ("quality 90, 4:2:0", EncodeOptions { quality: 90, ..Default::default() }),
        ("quality 75, standard tables", EncodeOptions { optimize: false, ..Default::default() }),
        ("quality 75, progressive", EncodeOptions { progressive: true, ..Default::default() }),
        ("quality 90, 4:4:4", EncodeOptions { quality: 90, subsampling: Subsampling::S444, ..Default::default() }),
    ];
    for (name, o) in rows {
        let run = |threads: usize| {
            let o = EncodeOptions { threads, ..o.clone() };
            best(|| {
                jpeg::encode(&img, &ImageMeta::default(), &o).unwrap();
            })
        };
        let (one, all) = (run(1), run(0));
        let file = jpeg::encode(&img, &ImageMeta::default(), &o).unwrap();
        let back = jpeg::decode(&file, &Default::default()).unwrap().raster.to_bytes();
        println!("{name:<34} {one:>9.1} {all:>9.1} {:>10} {:>7.2}", file.len(), psnr(&src, &back));
    }
}
