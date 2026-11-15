//! Speed and size of the second set of codecs (BMP and QOI so far) on a 6-megapixel image:
//! `cargo test --release --no-default-features --test imaging_codecs_bench -- --ignored --nocapture`.
//! Each row gives decode and encode times (best of 3, ms) and the file size against the raw pixels.

use brightkiln::imaging::{self, bmp, png, qoi, Depth, Mode, OpenOptions, PixelFormat, Raster};
use std::time::Instant;

const W: u32 = 3000;
const H: u32 = 2000;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

/// Smooth gradients with a little noise, like a photo.
fn photo(alpha: bool) -> Raster {
    let mut rng = Rng(7);
    let ch = if alpha { 4 } else { 3 };
    let mut b = Vec::with_capacity((W * H) as usize * ch);
    for y in 0..H {
        for x in 0..W {
            let n = (rng.next() % 9) as i32 - 4;
            for c in [x * 255 / W, y * 255 / H, (x + y) * 127 / (W + H) + 64] {
                b.push((c as i32 + n).clamp(0, 255) as u8);
            }
            if alpha {
                b.push(if (x / 300 + y / 200).is_multiple_of(3) { 255 } else { (x % 256) as u8 });
            }
        }
    }
    Raster::from_bytes(W, H, if alpha { PixelFormat::RGBA8 } else { PixelFormat::RGB8 }, &b).unwrap()
}

/// 200 colours in blocks with dithered noise, like flat art with a palette.
fn art() -> Raster {
    let mut rng = Rng(9);
    let idx: Vec<u8> = (0..W * H)
        .map(|i| {
            let (x, y) = (i % W, i / W);
            ((x / 40 + y / 30 * 7 + (rng.next() % 3)) % 200) as u8
        })
        .collect();
    let mut r = Raster::from_bytes(W, H, PixelFormat::new(Mode::Indexed, Depth::U8), &idx).unwrap();
    r.set_palette((0..200u32).map(|i| [(i * 37) as u8, (i * 11) as u8, (255 - i) as u8, 255]).collect()).unwrap();
    r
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

fn row(name: &str, r: &Raster, enc: impl Fn(&Raster) -> Vec<u8>, dec: impl Fn(&[u8])) {
    let file = enc(r);
    let e = best(|| {
        enc(r);
    });
    let d = best(|| dec(&file));
    let pct = file.len() as f64 / r.byte_size() as f64 * 100.0;
    println!("  {name:28} decode {d:8.1}  encode {e:8.1}  size {pct:6.1}%");
}

#[test]
#[ignore]
fn codecs_speed_and_size() {
    println!("{W} x {H} ({:.1} MP); best of 3, ms", (W * H) as f64 / 1e6);
    let (rgb, rgba, ix) = (photo(false), photo(true), art());
    let bo = bmp::DecodeOptions::default();
    let be = bmp::EncodeOptions::default();
    println!("BMP");
    row(
        "24-bit (photo RGB)",
        &rgb,
        |r| bmp::encode(r, &be).unwrap(),
        |f| {
            bmp::decode(f, &bo).unwrap();
        },
    );
    row(
        "32-bit (photo RGBA)",
        &rgba,
        |r| bmp::encode(r, &be).unwrap(),
        |f| {
            bmp::decode(f, &bo).unwrap();
        },
    );
    row(
        "8-bit palette (art)",
        &ix,
        |r| bmp::encode(r, &be).unwrap(),
        |f| {
            bmp::decode(f, &bo).unwrap();
        },
    );
    println!("QOI");
    let qo = qoi::DecodeOptions::default();
    row(
        "RGB (photo)",
        &rgb,
        |r| qoi::encode(r).unwrap(),
        |f| {
            qoi::decode(f, &qo).unwrap();
        },
    );
    row(
        "RGBA (photo)",
        &rgba,
        |r| qoi::encode(r).unwrap(),
        |f| {
            qoi::decode(f, &qo).unwrap();
        },
    );
    row(
        "RGB (art, expanded)",
        &ix,
        |r| qoi::encode(r).unwrap(),
        |f| {
            qoi::decode(f, &qo).unwrap();
        },
    );
    println!("PNG default, for comparison");
    let pe = png::EncodeOptions::default();
    let po = png::DecodeOptions::default();
    row(
        "RGB (photo)",
        &rgb,
        |r| png::encode(r, &pe).unwrap(),
        |f| {
            png::decode(f, &po).unwrap();
        },
    );
    println!("imaging::decode (format detection + the codec)");
    let f = qoi::encode(&rgb).unwrap();
    let o = OpenOptions::default();
    let d = best(|| {
        imaging::decode(&f, &o).unwrap();
    });
    println!("  {:28} decode {d:8.1}", "QOI RGB (photo)");
}
