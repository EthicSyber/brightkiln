//! Colour transform timings (0.34 4a1): `cargo test --release --no-default-features --test imaging_color_bench --
//! --ignored --nocapture`. A 6 MP RGBA picture from sRGB to Display P3 at 8 and 16 bits, on one thread and on all
//! (best of 3, ms, with the output's FNV-1a so machines and versions can be compared), the tables built once first;
//! `doc_linear_light` (4a3) flattens a document on stored values and in linear light.

use brightkiln::imaging::color::{Profile, Transform};
use brightkiln::imaging::{Depth, Mode, PixelFormat, Raster, Runner};
use std::time::Instant;

fn fnv(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn picture(depth: Depth) -> Raster {
    let (w, h) = (3000u32, 2000u32);
    let fmt = PixelFormat::new(Mode::Rgba, depth);
    let mut s = 0x9e37_79b9_7f4a_7c15u64;
    let mut px = Vec::with_capacity((w * h) as usize * fmt.bytes_per_pixel());
    for y in 0..h {
        for x in 0..w {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let n = (s >> 58) as u32;
            let v = [(x * 65535 / w + n * 300) % 65536, (y * 65535 / h) % 65536, (x ^ y) * 37 % 65536, 65535];
            for c in v {
                match depth {
                    Depth::U8 => px.push((c >> 8) as u8),
                    _ => px.extend_from_slice(&(c as u16).to_ne_bytes()),
                }
            }
        }
    }
    Raster::from_bytes(w, h, fmt, &px).unwrap()
}

#[test]
#[ignore]
fn color_transform() {
    let t = Transform::new(&Profile::srgb(), &Profile::display_p3()).unwrap();
    for depth in [Depth::U8, Depth::U16] {
        let img = picture(depth);
        t.apply(&img.crop(brightkiln::Rect { x: 0, y: 0, w: 1, h: 1 }).unwrap(), &Runner::new(1)).unwrap();
        for threads in [1, 0] {
            let mut best = f64::MAX;
            let mut out = None;
            for _ in 0..3 {
                let s = Instant::now();
                let r = t.apply(&img, &Runner::new(threads)).unwrap();
                best = best.min(s.elapsed().as_secs_f64() * 1000.0);
                out = Some(r);
            }
            let name = format!(
                "srgb_to_p3_{}_{}",
                if depth == Depth::U8 { "rgba8" } else { "rgba16" },
                if threads == 1 { "1t" } else { "all" }
            );
            println!("{name:<24} {best:9.1} ms  fnv {:016x}", fnv(&out.unwrap().to_bytes()));
        }
    }
}

/// A 6 MP document of four layers (one at 60 %, one multiplied, two in a group) flattened on stored values and in
/// linear light (0.34 4a3), at 8 and 16 bits on all threads: best of 3, ms, with the output's FNV-1a.
#[test]
#[ignore]
fn doc_linear_light() {
    use brightkiln::imaging::composite::BlendMode;
    use brightkiln::imaging::doc::{Content, Document, Layer, RenderOptions};
    for depth in [Depth::U8, Depth::U16] {
        let img = picture(depth);
        let mut d = Document::new(img.width(), img.height(), depth).unwrap();
        d.push(Layer::pixels("base", img.clone())).unwrap();
        let mut half = Layer::pixels_at("half", img.clone(), 300, 200);
        half.opacity = 0.6;
        d.push(half).unwrap();
        let mut mul = Layer::pixels_at("mul", img.clone(), -500, 100);
        mul.blend = BlendMode::Multiply;
        let mut g = Layer::group("g");
        g.opacity = 0.8;
        g.content = Content::Group {
            children: vec![mul, Layer::pixels_at("top", img.clone(), 700, -300)],
            pass_through: false,
        };
        d.push(g).unwrap();
        for linear in [false, true] {
            d.set_linear_light(linear);
            let mut best = f64::MAX;
            let mut out = None;
            for _ in 0..3 {
                let s = Instant::now();
                let r = d.flatten(&RenderOptions::default()).unwrap();
                best = best.min(s.elapsed().as_secs_f64() * 1000.0);
                out = Some(r);
            }
            let name = format!(
                "doc_{}_{}",
                if linear { "linear" } else { "stored" },
                if depth == Depth::U8 { "rgba8" } else { "rgba16" }
            );
            println!("{name:<24} {best:9.1} ms  fnv {:016x}", fnv(&out.unwrap().to_bytes()));
        }
    }
}
