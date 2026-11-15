//! Writes brightkiln's colour adjustment results for fixed small cases, for python/tests/test_adjust_reference.py
//! to compare with numpy. Usage: `cargo run --example adjust_reference -- OUT_DIR` (writes OUT_DIR/adjust.json).
//!
//! Each case runs one adjustment with fixed settings in stored values and in linear light over three images: float
//! RGBA and float RGB with sRGB-encoded values, and 8-bit RGBA (which goes through the exact per-code tables).

use brightkiln::imaging::adjust::*;
use brightkiln::imaging::filter::Light;
use brightkiln::imaging::{ColorSpace, Depth, Mode, PixelFormat, Raster};
use std::fmt::Write as _;

/// A deterministic test image: gradients and noise, with transparent, opaque and partly transparent pixels.
fn image(w: u32, h: u32, fmt: PixelFormat) -> Raster {
    let mut img = Raster::new(w, h, fmt).unwrap();
    let mut s = 0x2545_f491_4f6c_dd1du64;
    let mut rnd = || {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((s >> 40) as f32) / (1u64 << 24) as f32
    };
    for y in 0..h {
        for x in 0..w {
            let r = (0.7 * x as f32 / w as f32 + 0.3 * rnd()).min(1.0);
            let g = (0.7 * y as f32 / h as f32 + 0.3 * rnd()).min(1.0);
            let b = rnd();
            let k = rnd();
            let a = if k < 0.15 {
                0.0
            } else if k < 0.5 {
                1.0
            } else {
                rnd()
            };
            img.set_pixel(x, y, [r, g, b, a]);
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

type Run = Box<dyn Fn(&Raster, AdjustOptions) -> Raster>;

/// (op, settings as JSON, the call).
fn cases() -> Vec<(&'static str, &'static str, Run)> {
    let lv = |ib, iw, g, ob, ow| Level { in_black: ib, in_white: iw, gamma: g, out_black: ob, out_white: ow };
    vec![
        (
            "brightness_contrast",
            r#"{"brightness":0.07,"contrast":1.4,"pivot":0.45}"#,
            Box::new(|i, b| {
                let o = BrightnessContrast { brightness: 0.07, contrast: 1.4, pivot: 0.45, base: b };
                brightness_contrast(i, &o).unwrap()
            }),
        ),
        (
            "exposure",
            r#"{"stops":-0.8,"offset":0.02}"#,
            Box::new(|i, b| exposure(i, &Exposure { stops: -0.8, offset: 0.02, base: b }).unwrap()),
        ),
        ("gamma", r#"{"gamma":1.7}"#, Box::new(|i, b| gamma(i, &Gamma { gamma: 1.7, base: b }).unwrap())),
        (
            "levels",
            r#"{"master":[0.05,0.9,1.3,0.02,0.97],"red":[0.1,1.0,0.8,0.0,1.0],"green":[0.0,0.8,1.0,0.0,1.0],
                "blue":[0.0,1.0,1.0,0.1,0.9],"alpha":[0.0,1.0,1.5,0.0,1.0],"clip":true}"#,
            Box::new(move |i, b| {
                let o = Levels {
                    master: lv(0.05, 0.9, 1.3, 0.02, 0.97),
                    red: lv(0.1, 1.0, 0.8, 0.0, 1.0),
                    green: lv(0.0, 0.8, 1.0, 0.0, 1.0),
                    blue: lv(0.0, 1.0, 1.0, 0.1, 0.9),
                    alpha: lv(0.0, 1.0, 1.5, 0.0, 1.0),
                    clip: true,
                    base: b,
                };
                levels(i, &o).unwrap()
            }),
        ),
        (
            "levels_noclip",
            r#"{"master":[0.2,0.7,1.6,0.0,1.0],"clip":false}"#,
            Box::new(move |i, b| {
                let o = Levels { master: lv(0.2, 0.7, 1.6, 0.0, 1.0), clip: false, base: b, ..Default::default() };
                levels(i, &o).unwrap()
            }),
        ),
        (
            "curves",
            r#"{"master":[[0.0,0.05],[0.25,0.18],[0.6,0.7],[1.0,0.95]],"red":[[0.0,0.0],[0.5,0.62],[1.0,1.0]],
                "blue":[[0.1,0.0],[0.4,0.4],[0.45,0.8],[0.9,1.0]],"alpha":[[0.0,0.0],[0.5,0.3],[1.0,1.0]]}"#,
            Box::new(|i, b| {
                let o = Curves {
                    master: Curve::new(vec![[0.0, 0.05], [0.25, 0.18], [0.6, 0.7], [1.0, 0.95]]),
                    red: Curve::new(vec![[0.0, 0.0], [0.5, 0.62], [1.0, 1.0]]),
                    blue: Curve::new(vec![[0.1, 0.0], [0.4, 0.4], [0.45, 0.8], [0.9, 1.0]]),
                    alpha: Curve::new(vec![[0.0, 0.0], [0.5, 0.3], [1.0, 1.0]]),
                    base: b,
                    ..Default::default()
                };
                curves(i, &o).unwrap()
            }),
        ),
        (
            "hsl",
            r#"{"hue":-75.0,"saturation":1.3,"lightness":0.15}"#,
            Box::new(|i, b| hsl(i, &Hsl { hue: -75.0, saturation: 1.3, lightness: 0.15, base: b }).unwrap()),
        ),
        (
            "hsl_dark",
            r#"{"hue":200.0,"saturation":0.5,"lightness":-0.3}"#,
            Box::new(|i, b| hsl(i, &Hsl { hue: 200.0, saturation: 0.5, lightness: -0.3, base: b }).unwrap()),
        ),
        ("vibrance", r#"{"amount":0.7}"#, Box::new(|i, b| vibrance(i, &Vibrance { amount: 0.7, base: b }).unwrap())),
        (
            "color_balance",
            r#"{"shadows":[0.1,-0.05,0.0],"midtones":[0.0,0.08,-0.1],"highlights":[-0.06,0.0,0.12],"preserve":true}"#,
            Box::new(|i, b| {
                let o = ColorBalance {
                    shadows: [0.1, -0.05, 0.0],
                    midtones: [0.0, 0.08, -0.1],
                    highlights: [-0.06, 0.0, 0.12],
                    preserve_luminosity: true,
                    base: b,
                };
                color_balance(i, &o).unwrap()
            }),
        ),
        (
            "color_balance_free",
            r#"{"shadows":[0.0,0.0,0.2],"midtones":[0.1,0.0,0.0],"highlights":[0.0,-0.1,0.0],"preserve":false}"#,
            Box::new(|i, b| {
                let o = ColorBalance {
                    shadows: [0.0, 0.0, 0.2],
                    midtones: [0.1, 0.0, 0.0],
                    highlights: [0.0, -0.1, 0.0],
                    preserve_luminosity: false,
                    base: b,
                };
                color_balance(i, &o).unwrap()
            }),
        ),
        (
            "white_balance",
            r#"{"temperature":3400.0,"target":6504.0,"tint":0.2}"#,
            Box::new(|i, b| {
                let o = WhiteBalance { temperature: 3400.0, target: 6504.0, tint: 0.2, gains: None, base: b };
                white_balance(i, &o).unwrap()
            }),
        ),
        (
            "white_balance_warm",
            r#"{"temperature":9000.0,"target":5000.0,"tint":-0.1}"#,
            Box::new(|i, b| {
                let o = WhiteBalance { temperature: 9000.0, target: 5000.0, tint: -0.1, gains: None, base: b };
                white_balance(i, &o).unwrap()
            }),
        ),
        ("invert", "{}", Box::new(|i, b| invert(i, &b).unwrap())),
        (
            "threshold",
            r#"{"level":0.43,"per_channel":false}"#,
            Box::new(|i, b| threshold(i, &Threshold { level: 0.43, per_channel: false, base: b }).unwrap()),
        ),
        (
            "threshold_channels",
            r#"{"level":0.61,"per_channel":true}"#,
            Box::new(|i, b| threshold(i, &Threshold { level: 0.61, per_channel: true, base: b }).unwrap()),
        ),
        ("posterize", r#"{"levels":5}"#, Box::new(|i, b| posterize(i, &Posterize { levels: 5, base: b }).unwrap())),
        (
            "greyscale",
            r#"{"weights":[0.3,0.59,0.11]}"#,
            Box::new(|i, b| greyscale(i, &Greyscale { weights: [0.3, 0.59, 0.11], base: b }).unwrap()),
        ),
        (
            "channel_mixer",
            r#"{"matrix":[[0.7,0.3,0.0,0.0,0.01],[0.1,0.8,0.1,0.0,0.0],[0.0,0.2,0.9,0.0,-0.02],[0.0,0.0,0.1,0.8,0.05]]}"#,
            Box::new(|i, b| {
                let m = [
                    [0.7, 0.3, 0.0, 0.0, 0.01],
                    [0.1, 0.8, 0.1, 0.0, 0.0],
                    [0.0, 0.2, 0.9, 0.0, -0.02],
                    [0.0, 0.0, 0.1, 0.8, 0.05],
                ];
                channel_mixer(i, &ChannelMixer { matrix: m, base: b }).unwrap()
            }),
        ),
        ("set_alpha", r#"{"value":0.35}"#, Box::new(|i, b| set_alpha(i, 0.35, &b).unwrap())),
        ("multiply_alpha", r#"{"factor":0.6}"#, Box::new(|i, b| multiply_alpha(i, 0.6, &b).unwrap())),
        (
            "auto_levels",
            r#"{"clip":0.02}"#,
            Box::new(|i, b| auto_levels(i, &AutoLevels { clip: 0.02, base: b }).unwrap()),
        ),
        (
            "auto_contrast",
            r#"{"clip":0.03}"#,
            Box::new(|i, b| auto_contrast(i, &AutoLevels { clip: 0.03, base: b }).unwrap()),
        ),
        (
            "equalize",
            r#"{"by":"channel"}"#,
            Box::new(|i, b| equalize(i, &Equalize { by: EqualizeBy::PerChannel, base: b }).unwrap()),
        ),
        (
            "equalize_luma",
            r#"{"by":"luma"}"#,
            Box::new(|i, b| equalize(i, &Equalize { by: EqualizeBy::Luma, base: b }).unwrap()),
        ),
    ]
}

fn main() {
    let dir = std::env::args().nth(1).expect("usage: adjust_reference OUT_DIR");
    let f32s = |mode| PixelFormat { mode, depth: Depth::F32, space: ColorSpace::Srgb };
    let images = [
        ("rgba_f32", image(16, 12, f32s(Mode::Rgba))),
        ("rgb_f32", image(16, 12, f32s(Mode::Rgb))),
        ("rgba8", image(16, 12, PixelFormat::RGBA8)),
    ];
    let mut s = String::from("{\"images\":{");
    for (k, (name, img)) in images.iter().enumerate() {
        if k > 0 {
            s.push(',');
        }
        let f = img.format();
        write!(
            s,
            "\"{name}\":{{\"w\":{},\"h\":{},\"alpha\":{},\"bits\":{},\"px\":",
            img.width(),
            img.height(),
            f.mode.has_alpha(),
            if f.depth == Depth::U8 { 8 } else { 32 }
        )
        .unwrap();
        floats(img, &mut s);
        s.push('}');
    }
    s.push_str("},\"cases\":[");
    let mut first = true;
    for (op, params, run) in cases() {
        for (light, l) in [("stored", Light::Stored), ("linear", Light::Linear)] {
            for (name, img) in &images {
                let out = run(img, AdjustOptions { light: l, ..Default::default() });
                if !first {
                    s.push(',');
                }
                first = false;
                let params: String = params.split_whitespace().collect();
                write!(
                    s,
                    "{{\"op\":\"{op}\",\"params\":{params},\"light\":\"{light}\",\"image\":\"{name}\",\"out_alpha\":{},\"out\":",
                    out.format().mode.has_alpha()
                )
                .unwrap();
                floats(&out, &mut s);
                s.push('}');
            }
        }
    }
    s.push_str("]}");
    std::fs::write(std::path::Path::new(&dir).join("adjust.json"), s).unwrap();
}
