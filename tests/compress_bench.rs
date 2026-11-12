//! Speed and ratio of deflate per level and of inflate, on photo-like, text-like and random data. Ignored by
//! default; run with `cargo test --release --no-default-features --test compress_bench -- --ignored --nocapture`.

use std::time::Instant;

use brightkiln::compress::{deflate_with, inflate, DeflateOptions, Format, Strategy};

fn lcg(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *seed >> 33
}

fn data(kind: usize, len: usize) -> Vec<u8> {
    let mut r = 0x2545F4914F6CDD1D;
    let words = ["kiln", "bright", "sprite", "tile", "camera", "the", "and", "of", "glaze", "fire", "clay", "a"];
    let mut v = Vec::with_capacity(len + 16);
    while v.len() < len {
        match kind {
            // photo-like: rows of a smooth image with noise, filtered to neighbour differences
            0 => {
                let mut d = (lcg(&mut r) % 7) as i64 - 3;
                if lcg(&mut r).is_multiple_of(50) {
                    d += (lcg(&mut r) % 61) as i64 - 30;
                }
                v.push(d as u8);
            }
            1 => {
                v.extend_from_slice(words[(lcg(&mut r) % 12) as usize].as_bytes());
                v.push(if lcg(&mut r).is_multiple_of(9) { b'\n' } else { b' ' });
            }
            _ => v.push(lcg(&mut r) as u8),
        }
    }
    v.truncate(len);
    v
}

fn mbs(bytes: usize, secs: f64) -> f64 {
    bytes as f64 / secs / 1e6
}

#[test]
#[ignore]
fn compress_bench() {
    let len = 8 << 20;
    for (kind, name) in ["photo-like", "text-like", "random"].iter().enumerate() {
        let src = data(kind, len);
        println!("{name}, {} MiB:", len >> 20);
        let mut runs: Vec<(String, DeflateOptions)> = (0..=9)
            .map(|l| (format!("level {l}"), DeflateOptions { level: l, ..DeflateOptions::new(Format::Raw) }))
            .collect();
        for (s, n) in [(Strategy::Rle, "rle"), (Strategy::HuffmanOnly, "huffman only")] {
            runs.push((format!("{n} (level 6)"), DeflateOptions { strategy: s, ..DeflateOptions::new(Format::Raw) }));
        }
        for (label, opts) in runs {
            let t = Instant::now();
            let z = deflate_with(&src, &opts).unwrap();
            let dt = t.elapsed().as_secs_f64();
            let t = Instant::now();
            let back = inflate(&z, Format::Raw).unwrap();
            let it = t.elapsed().as_secs_f64();
            assert!(back == src);
            println!(
                "  {label:20} ratio {:6.2}%  deflate {:8.1} MB/s  inflate {:8.1} MB/s",
                100.0 * z.len() as f64 / len as f64,
                mbs(len, dt),
                mbs(len, it)
            );
        }
    }
}
