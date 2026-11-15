//! Writes brightkiln's blend mode and compositing results for fixed small cases, for
//! python/tests/test_composite_reference.py to compare with numpy. Usage: `cargo run --example composite_reference --
//! OUT_DIR` (writes OUT_DIR/composite.json).
//!
//! Every blend mode under over and every Porter–Duff operator (under normal, multiply and hue) run in stored values
//! and in linear light over pairs of small images: float RGBA (sRGB-encoded values reaching a little outside 0..1),
//! float RGB (no alpha) as destination or source, 8-bit RGBA and float grey + alpha. Composite cases add a clipped
//! offset, opacity and a grey or colour (luma) mask at its own offset.

use brightkiln::imaging::adjust::AdjustOptions;
use brightkiln::imaging::composite::*;
use brightkiln::imaging::filter::Light;
use brightkiln::imaging::{ColorSpace, Depth, Mode, PixelFormat, Raster};
use std::fmt::Write as _;

/// A deterministic test image: noise with transparent, opaque and partly transparent pixels.
fn image(w: u32, h: u32, fmt: PixelFormat, seed: u64) -> Raster {
    let mut img = Raster::new(w, h, fmt).unwrap();
    let mut s = seed;
    let mut rnd = || {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((s >> 40) as f32) / (1u64 << 24) as f32
    };
    for y in 0..h {
        for x in 0..w {
            let mut c = [0.0f32; 3];
            for v in &mut c {
                let k = rnd();
                // exact 0 and 1 now and then (the edge cases of dodge, burn and divide), else a little outside 0..1
                *v = if k < 0.08 {
                    0.0
                } else if k < 0.16 {
                    1.0
                } else {
                    rnd() * 1.1 - 0.05
                };
            }
            let k = rnd();
            let a = if k < 0.15 {
                0.0
            } else if k < 0.45 {
                1.0
            } else {
                rnd()
            };
            img.set_pixel(x, y, [c[0], c[1], c[2], a]);
        }
    }
    img
}

fn floats(img: &Raster, s: &mut String) {
    s.push('[');
    for y in 0..img.height() {
        for x in 0..img.width() {
            let p = img.get_pixel(x, y).unwrap();
            if x + y > 0 {
                s.push(',');
            }
            write!(s, "{:?},{:?},{:?},{:?}", p[0], p[1], p[2], p[3]).unwrap();
        }
    }
    s.push(']');
}

/// One case: images by name and the settings.
struct Case {
    dst: &'static str,
    src: &'static str,
    mask: Option<(&'static str, (i32, i32), MaskChannel)>,
    o: Composite,
}

fn main() {
    let dir = std::env::args().nth(1).expect("usage: composite_reference OUT_DIR");
    let f32s = |mode| PixelFormat { mode, depth: Depth::F32, space: ColorSpace::Srgb };
    let images: Vec<(&str, Raster)> = vec![
        ("d_rgba_f32", image(12, 10, f32s(Mode::Rgba), 1)),
        ("s_rgba_f32", image(12, 10, f32s(Mode::Rgba), 2)),
        ("d_rgb_f32", image(12, 10, f32s(Mode::Rgb), 3)),
        ("s_rgb_f32", image(12, 10, f32s(Mode::Rgb), 4)),
        ("d_rgba8", image(12, 10, PixelFormat::RGBA8, 5)),
        ("s_rgba8", image(12, 10, PixelFormat::RGBA8, 6)),
        ("d_ga_f32", image(12, 10, f32s(Mode::GreyAlpha), 7)),
        ("s_ga_f32", image(12, 10, f32s(Mode::GreyAlpha), 8)),
        ("m_grey8", image(8, 6, PixelFormat::GREY8, 9)),
        ("m_rgb8", image(9, 7, PixelFormat::RGB8, 10)),
    ];
    let get = |n: &str| &images.iter().find(|(k, _)| *k == n).unwrap().1;
    let mut cases = Vec::new();
    let pairs = [
        ("d_rgba_f32", "s_rgba_f32"),
        ("d_rgb_f32", "s_rgba_f32"),
        ("d_rgba_f32", "s_rgb_f32"),
        ("d_rgba8", "s_rgba8"),
        ("d_ga_f32", "s_ga_f32"),
    ];
    for (dst, src) in pairs {
        for blend in BlendMode::ALL {
            cases.push(Case { dst, src, mask: None, o: Composite { blend, ..Default::default() } });
        }
    }
    for (dst, src) in [pairs[0], pairs[1], pairs[3]] {
        for op in PorterDuff::ALL {
            for blend in [BlendMode::Normal, BlendMode::Multiply, BlendMode::Hue] {
                cases.push(Case { dst, src, mask: None, o: Composite { op, blend, ..Default::default() } });
            }
        }
    }
    for (dst, src) in [pairs[0], pairs[1], pairs[3], pairs[4]] {
        for (op, blend) in [
            (PorterDuff::Over, BlendMode::Normal),
            (PorterDuff::Over, BlendMode::SoftLight),
            (PorterDuff::Atop, BlendMode::Screen),
            (PorterDuff::Source, BlendMode::Normal),
            (PorterDuff::Xor, BlendMode::Difference),
        ] {
            let o = Composite { x: 3, y: -2, op, blend, opacity: 0.7, ..Default::default() };
            cases.push(Case { dst, src, mask: None, o: o.clone() });
            cases.push(Case { dst, src, mask: Some(("m_grey8", (2, 1), MaskChannel::Auto)), o: o.clone() });
            let w = Composite { luma_weights: LUMA_W3C, ..o };
            cases.push(Case { dst, src, mask: Some(("m_rgb8", (4, 0), MaskChannel::Luma)), o: w });
        }
        let hue = Composite { x: -2, y: 1, blend: BlendMode::Hue, luma_weights: LUMA_W3C, ..Default::default() };
        cases.push(Case { dst, src, mask: Some(("m_rgb8", (0, 2), MaskChannel::Grey)), o: hue });
    }

    let mut s = String::from("{\"images\":{");
    for (k, (name, img)) in images.iter().enumerate() {
        if k > 0 {
            s.push(',');
        }
        let f = img.format();
        write!(
            s,
            "\"{name}\":{{\"w\":{},\"h\":{},\"alpha\":{},\"grey\":{},\"bits\":{},\"px\":",
            img.width(),
            img.height(),
            f.mode.has_alpha(),
            !f.mode.has_color(),
            if f.depth == Depth::U8 { 8 } else { 32 }
        )
        .unwrap();
        floats(img, &mut s);
        s.push('}');
    }
    s.push_str("},\"cases\":[");
    let mut first = true;
    for c in &cases {
        for (light, l) in [("stored", Light::Stored), ("linear", Light::Linear)] {
            let mut o = Composite { base: AdjustOptions { light: l, ..Default::default() }, ..c.o.clone() };
            if let Some((m, off, channel)) = c.mask {
                o.mask = Some(Mask { raster: get(m).clone(), offset: Some(off), channel });
            }
            let out = composite(get(c.dst), get(c.src), &o).unwrap();
            if !first {
                s.push(',');
            }
            first = false;
            let (mask, mx, my, ch) = match c.mask {
                Some((m, (x, y), ch)) => (format!("\"{m}\""), x, y, format!("\"{ch:?}\"")),
                None => ("null".into(), 0, 0, "null".into()),
            };
            write!(
                s,
                "{{\"dst\":\"{}\",\"src\":\"{}\",\"mask\":{mask},\"mx\":{mx},\"my\":{my},\"channel\":{ch},\"x\":{},\
                 \"y\":{},\"op\":\"{:?}\",\"blend\":\"{:?}\",\"opacity\":{:?},\"weights\":{:?},\"light\":\"{light}\",\
                 \"out\":",
                c.dst, c.src, o.x, o.y, o.op, o.blend, o.opacity, o.luma_weights
            )
            .unwrap();
            floats(&out, &mut s);
            s.push('}');
        }
    }
    s.push_str("]}");
    std::fs::write(std::path::Path::new(&dir).join("composite.json"), s).unwrap();
}
