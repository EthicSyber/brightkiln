//! Writes brightkiln's colour transforms for fixed cases, for python/tests/test_color_reference.py to compare with
//! Little CMS (through Pillow's ImageCms, a test-only reference). Usage:
//! `cargo run --example color_reference -- OUT_DIR` (writes OUT_DIR/color.json, the profiles as `.icc` files and the
//! pixels as raw files).
//!
//! Each case transforms one 8-bit image (every code of each channel, then seeded noise) from one profile to another:
//! the built-in sRGB, linear sRGB and Display P3, an RGB profile of other primaries with a gamma of 1.8, and a grey
//! profile.

use brightkiln::imaging::color::{Curve, Primaries, Profile, Transform};
use brightkiln::imaging::{Depth, Mode, PixelFormat, Raster, Runner};
use std::fmt::Write as _;

fn image(mode: Mode) -> Raster {
    let ch = mode.channels();
    let mut s = 0x2545_f491_4f6c_dd1du64;
    let mut px = Vec::new();
    for p in 0..1024usize {
        for c in 0..ch {
            px.push(if p < 256 {
                ((p * (2 * c + 1) + 37 * c) % 256) as u8
            } else {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (s >> 56) as u8
            });
        }
    }
    Raster::from_bytes(32, 32, PixelFormat::new(mode, Depth::U8), &px).unwrap()
}

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).expect("usage: color_reference OUT_DIR"));
    std::fs::create_dir_all(&out).unwrap();
    let wide =
        Primaries { white: [0.3457, 0.3585], red: [0.7347, 0.2653], green: [0.1596, 0.8404], blue: [0.0366, 0.0001] };
    let profiles = [
        ("srgb", Profile::srgb()),
        ("linear", Profile::linear_srgb()),
        ("p3", Profile::display_p3()),
        ("wide18", Profile::rgb(&wide, Curve::Gamma(1.8), "Wide primaries, gamma 1.8").unwrap()),
        ("grey22", Profile::grey(Curve::Gamma(2.2), "Grey gamma 2.2").unwrap()),
    ];
    for (n, p) in &profiles {
        std::fs::write(out.join(format!("{n}.icc")), p.icc()).unwrap();
    }
    let mut json = String::from("{\"cases\": [");
    let mut first = true;
    for (sn, s) in &profiles {
        for (dn, d) in &profiles {
            let mode = if s.is_grey() { Mode::Grey } else { Mode::Rgb };
            let img = image(mode);
            let t = Transform::new(s, d).unwrap();
            let res = t.apply(&img, &Runner::default()).unwrap();
            let name = format!("{sn}_{dn}");
            std::fs::write(out.join(format!("{name}.in")), img.to_bytes()).unwrap();
            std::fs::write(out.join(format!("{name}.out")), res.to_bytes()).unwrap();
            let (im, om) = (if s.is_grey() { "L" } else { "RGB" }, if d.is_grey() { "L" } else { "RGB" });
            if !first {
                json.push(',');
            }
            first = false;
            write!(json, "{{\"name\": \"{name}\", \"src\": \"{sn}\", \"dst\": \"{dn}\", \"in_mode\": \"{im}\", \"out_mode\": \"{om}\"}}").unwrap();
        }
    }
    json.push_str("], \"size\": [32, 32]}\n");
    std::fs::write(out.join("color.json"), json).unwrap();
}
