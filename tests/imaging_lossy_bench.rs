//! Speed and size of the lossy encoders on a 6 MP photo-like image (gradients, waves, hard edges and noise): each
//! row is the encode time (best of 3, ms) on one thread and on one per core, the file size and the PSNR of our
//! decoding against the source (for the alpha row, as the tests measure it: of the colour times alpha, with the
//! alpha; then the alpha's own PSNR, `inf` when it is kept exactly; 12-bit JPEG files against the 8-bit source). The
//! JPEG and WebP rows end with the file's FNV-1a, so runs on different machines or versions can be compared byte for
//! byte; `lossy_webp_threads` times one setting on 1, 2, 4, 8 and all threads (the same file every time).
//!
//! `cargo test --release --no-default-features --test imaging_lossy_bench -- --ignored --nocapture`

use brightkiln::imaging::jpeg::{self, Coding, EncodeOptions, Subsampling};
use brightkiln::imaging::{webp, ConvertOptions, ImageMeta, PixelFormat, Raster};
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
        ("quality 75, 4:2:0, 12-bit", EncodeOptions { precision: 12, ..Default::default() }),
        (
            "quality 90, 4:4:4, 12-bit",
            EncodeOptions { quality: 90, subsampling: Subsampling::S444, precision: 12, ..Default::default() },
        ),
        ("quality 75, 4:2:0, arithmetic", EncodeOptions { coding: Coding::Arithmetic, ..Default::default() }),
        (
            "quality 75, prog., arithmetic",
            EncodeOptions { coding: Coding::Arithmetic, progressive: true, ..Default::default() },
        ),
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
        let back = jpeg::decode(&file, &Default::default()).unwrap().raster;
        let back = back.convert(PixelFormat::RGB8, &ConvertOptions::default()).unwrap().to_bytes();
        println!("{name:<34} {one:>9.1} {all:>9.1} {:>10} {:>7.2} {:016x}", file.len(), psnr(&src, &back), fnv(&file));
    }
}

/// The photo with an alpha plane: a soft-edged disc, clear outside.
fn photo_alpha(img: &Raster) -> Raster {
    let src = img.to_bytes();
    let mut b = Vec::with_capacity((W * H * 4) as usize);
    let (cx, cy, r) = (W as i64 / 2, H as i64 / 2, H as i64 * 9 / 20);
    for y in 0..H as i64 {
        for x in 0..W as i64 {
            let i = ((y * W as i64 + x) * 3) as usize;
            let d = ((x - cx).pow(2) + (y - cy).pow(2)) as f64;
            let a = ((r as f64 - d.sqrt()) * 4.0).clamp(0.0, 255.0) as u8;
            b.extend_from_slice(&[src[i], src[i + 1], src[i + 2], a]);
        }
    }
    Raster::from_bytes(W, H, PixelFormat::RGBA8, &b).unwrap()
}

#[test]
#[ignore]
fn lossy_webp() {
    let img = photo();
    let with_alpha = photo_alpha(&img);
    let src = img.to_bytes();
    println!(
        "{:<34} {:>9} {:>9} {:>10} {:>7} {:>16}",
        "lossy WebP (6 MP RGB)", "1 thread", "all", "bytes", "PSNR", "FNV-1a"
    );
    let lossy = |quality: f32, effort: u8| webp::EncodeOptions {
        lossy: Some(webp::LossyOptions { quality, effort, ..Default::default() }),
        ..Default::default()
    };
    let rows: Vec<(&str, &Raster, webp::EncodeOptions)> = vec![
        ("quality 50, effort 4", &img, lossy(50.0, 4)),
        ("quality 75, effort 4", &img, lossy(75.0, 4)),
        ("quality 90, effort 4", &img, lossy(90.0, 4)),
        ("quality 75, effort 0", &img, lossy(75.0, 0)),
        ("quality 75, effort 5", &img, lossy(75.0, 5)),
        ("quality 75, effort 6", &img, lossy(75.0, 6)),
        ("quality 75, effort 4, alpha", &with_alpha, lossy(75.0, 4)),
    ];
    for (name, r, o) in rows {
        let run = |threads: usize| {
            let o = webp::EncodeOptions { threads, ..o.clone() };
            best(|| {
                webp::encode(r, &ImageMeta::default(), &o).unwrap();
            })
        };
        let (one, all) = (run(1), run(0));
        let file = webp::encode(r, &ImageMeta::default(), &o).unwrap();
        let back = webp::decode(&file, &Default::default()).unwrap().raster;
        let _ = &src;
        if r.format() == PixelFormat::RGBA8 {
            // as the tests measure it: the visible colour (times alpha) with the alpha, and the alpha alone
            let back = back.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes();
            let want = r.to_bytes();
            let alpha = |b: &[u8]| b.chunks(4).map(|p| p[3]).collect::<Vec<u8>>();
            println!(
                "{name:<34} {one:>9.1} {all:>9.1} {:>10} {:>7.2} {:016x} (alpha {:.2})",
                file.len(),
                psnr(&visible(&want), &visible(&back)),
                fnv(&file),
                psnr(&alpha(&want), &alpha(&back))
            );
        } else {
            let back = back.convert(PixelFormat::RGB8, &Default::default()).unwrap().to_bytes();
            let want = r.convert(PixelFormat::RGB8, &Default::default()).unwrap().to_bytes();
            println!(
                "{name:<34} {one:>9.1} {all:>9.1} {:>10} {:>7.2} {:016x}",
                file.len(),
                psnr(&want, &back),
                fnv(&file)
            );
        }
    }
}

/// FNV-1a (64 bits).
fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3))
}

#[test]
#[ignore]
fn lossy_webp_threads() {
    let img = photo();
    let threads = [1usize, 2, 4, 8, 0];
    println!("{:<34} {:>7} {:>7} {:>7} {:>7} {:>7}", "lossy WebP threads (ms)", "1", "2", "4", "8", "all");
    for (name, quality, effort) in [("quality 75, effort 4", 75.0, 4u8), ("quality 75, effort 6", 75.0, 6)] {
        let o = |threads: usize| webp::EncodeOptions {
            threads,
            lossy: Some(webp::LossyOptions { quality, effort, ..Default::default() }),
            ..Default::default()
        };
        let want = webp::encode(&img, &ImageMeta::default(), &o(1)).unwrap();
        let mut row = format!("{name:<34}");
        for t in threads {
            let ms = best(|| {
                assert!(webp::encode(&img, &ImageMeta::default(), &o(t)).unwrap() == want, "threads {t}");
            });
            row += &format!(" {ms:>7.1}");
        }
        println!("{row}");
    }
}

/// The visible colour (premultiplied) and the alpha of RGBA bytes, as the lossy WebP tests compare them.
fn visible(px: &[u8]) -> Vec<u8> {
    px.chunks(4)
        .flat_map(|p| [0, 1, 2].map(|c| (p[c] as u32 * p[3] as u32 / 255) as u8).into_iter().chain([p[3]]))
        .collect()
}
