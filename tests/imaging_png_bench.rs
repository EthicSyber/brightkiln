//! PNG speed and size: `cargo test --release --no-default-features --test imaging_png_bench -- --ignored --nocapture`.

use brightkiln::compress::Strategy as Strat;
use brightkiln::imaging::png::{self, Compression, DecodeOptions, EncodeOptions, Filter};
use brightkiln::imaging::{PixelFormat, Raster};
use std::time::Instant;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

/// Smooth gradients with a little noise, like a photo.
fn photo(w: u32, h: u32) -> Raster {
    let mut rng = Rng(7);
    let mut b = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let n = (rng.next() % 9) as i32 - 4;
            for c in [x * 255 / w, y * 255 / h, (x + y) * 127 / (w + h) + 64] {
                b.push((c as i32 + n).clamp(0, 255) as u8);
            }
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGB8, &b).unwrap()
}

/// Flat shapes in a few colours on a transparent background, like a sprite sheet.
fn sprites(w: u32, h: u32) -> Raster {
    let cols = [[0u8, 0, 0, 0], [30, 30, 40, 255], [200, 60, 50, 255], [250, 200, 80, 255], [90, 160, 220, 255]];
    let mut b = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (cx, cy) = (x % 64, y % 64);
            let d = (cx as i32 - 32).pow(2) + (cy as i32 - 32).pow(2);
            let i = match d {
                0..=99 => 3,
                100..=399 => 2,
                400..=529 => 1,
                _ if (x / 64 + y / 64).is_multiple_of(3) && cy > 50 => 4,
                _ => 0,
            };
            b.extend_from_slice(&cols[i]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &b).unwrap()
}

#[test]
#[ignore]
fn png_speed_and_size() {
    for (name, r) in
        [("photo-like 2048x2048 RGB8", photo(2048, 2048)), ("sprite-like 2048x2048 RGBA8", sprites(2048, 2048))]
    {
        let mb = r.byte_size() as f64 / 1e6;
        println!("{name} ({mb:.1} MB raw)");
        let comps = [
            ("fast", Compression::Fast),
            ("default", Compression::Default),
            ("level 6", Compression::Custom { level: 6, strategy: Strat::Default }),
            ("level 9", Compression::Custom { level: 9, strategy: Strat::Default }),
        ];
        let filters = [Filter::None, Filter::Sub, Filter::Up, Filter::Average, Filter::Paeth, Filter::Adaptive];
        for (cn, c) in comps {
            for f in filters {
                let o = EncodeOptions { filter: f, compression: c, ..EncodeOptions::default() };
                let t = Instant::now();
                let file = png::encode(&r, &o).unwrap();
                let enc = t.elapsed().as_secs_f64();
                let t = Instant::now();
                png::decode(&file, &DecodeOptions::default()).unwrap();
                let dec = t.elapsed().as_secs_f64();
                println!(
                    "  {cn:8} {f:9?}: {:6.1}% encode {:6.1} MB/s decode {:6.1} MB/s",
                    file.len() as f64 / 1e6 / mb * 100.0,
                    mb / enc,
                    mb / dec
                );
            }
        }
        let t = Instant::now();
        let o = EncodeOptions { compression: Compression::Small, ..EncodeOptions::default() };
        let file = png::encode(&r, &o).unwrap();
        println!("  small: {:6.1}% in {:.1} s", file.len() as f64 / 1e6 / mb * 100.0, t.elapsed().as_secs_f64());
    }
}

/// Screens, flat art and smooth photos: file size per compression with the adaptive filter.
fn more_kinds() -> Vec<(&'static str, Raster)> {
    let (w, h) = (1024u32, 1024u32);
    let mut ui = Vec::new();
    let mut art = Vec::new();
    let mut smooth = Vec::new();
    let mut rng = Rng(3);
    let tiles: Vec<u8> = (0..64 * 64).map(|_| (rng.next() % 16) as u8).collect();
    for y in 0..h {
        for x in 0..w {
            // panels with a gradient title bar and glyph-like dots
            let p = if y % 200 < 24 {
                [40 + (x % 256 / 4) as u8, 60, 90, 255]
            } else if (x / 7 + y / 11).is_multiple_of(5) && (x * 31 + y * 17) % 13 < 4 {
                [20, 20, 20, 255]
            } else {
                [235, 235, 240, 255]
            };
            ui.extend_from_slice(&p);
            // 64 x 64 art in 16 colours, enlarged four times and tiled
            let i = tiles[((y / 4 % 64) * 64 + x / 4 % 64) as usize];
            art.extend_from_slice(&[i * 16, 255 - i * 12, i.wrapping_mul(37), if i == 0 { 0 } else { 255 }]);
            let (fx, fy) = (x as f64 / 97.0, y as f64 / 131.0);
            for c in [fx.sin() + fy.cos(), (fx * 0.7 + fy).sin(), (fx - fy * 0.5).cos()] {
                smooth.push(((c + 2.0) * 63.0) as u8);
            }
        }
    }
    vec![
        ("ui-like RGBA8", Raster::from_bytes(w, h, PixelFormat::RGBA8, &ui).unwrap()),
        ("pixel art x4 RGBA8", Raster::from_bytes(w, h, PixelFormat::RGBA8, &art).unwrap()),
        ("smooth photo RGB8", Raster::from_bytes(w, h, PixelFormat::RGB8, &smooth).unwrap()),
        ("photo-like RGB8", photo(w, h)),
        ("sprite-like RGBA8", sprites(w, h)),
    ]
}

#[test]
#[ignore]
fn png_compression_by_image_kind() {
    let comps = [
        ("fast", Compression::Fast),
        ("rle", Compression::Default),
        ("level 1", Compression::Custom { level: 1, strategy: Strat::Default }),
        ("level 3", Compression::Custom { level: 3, strategy: Strat::Default }),
        ("level 6", Compression::Custom { level: 6, strategy: Strat::Default }),
        ("small", Compression::Small),
    ];
    for (name, r) in more_kinds() {
        let mb = r.byte_size() as f64 / 1e6;
        let mut line = format!("{name:20}");
        for (cn, c) in comps {
            let o = EncodeOptions { compression: c, ..EncodeOptions::default() };
            let t = Instant::now();
            let file = png::encode(&r, &o).unwrap();
            let s = t.elapsed().as_secs_f64();
            line += &format!(" | {cn} {:5.2}% {:5.0} MB/s", file.len() as f64 / 1e6 / mb * 100.0, mb / s);
        }
        println!("{line}");
    }
}
