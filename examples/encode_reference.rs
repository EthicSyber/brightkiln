//! Writes brightkiln's JPEG and lossy WebP files for python/tests/test_encode_reference.py to compare with Pillow
//! (libjpeg-turbo and libwebp): every PNG in IN_DIR is encoded with fixed settings, and each file and our own
//! decoding of it are written to OUT_DIR. Usage: `cargo run --example encode_reference -- IN_DIR OUT_DIR` (writes
//! OUT_DIR/cases.json for JPEG and OUT_DIR/webp_cases.json for WebP: per case the source, the setting's name and
//! options, the file and our decoded samples as raw bytes). Sources named `alpha_*` are written as WebP only.
//! Animated lossy WebP: three frames cut from the first sources and the alpha cut-out, written as stills would be
//! (lossy) and "smaller" (each frame's smaller kind), with our composed canvases (OverMath::Libwebp, as libwebp
//! composes) in OUT_DIR/anim_cases.json.

use brightkiln::imaging::jpeg::{self, CmykOutput, EncodeOptions, JpegColor, Subsampling};
use brightkiln::imaging::webp::{self, FrameCoding, LossyOptions};
use brightkiln::imaging::{
    self, AnimFrame, AnimatedRaster, Blend, ComposeOptions, Delay, ImageMeta, OpenOptions, OverMath, PixelFormat,
    Raster,
};
use std::fmt::Write as _;

/// (name, quality, subsampling as Pillow numbers it, progressive, colour)
const SETTINGS: &[(&str, u8, u8, bool, &str)] = &[
    ("q50", 50, 2, false, "ycbcr"),
    ("q75", 75, 2, false, "ycbcr"),
    ("q90", 90, 2, false, "ycbcr"),
    ("q75_444", 75, 0, false, "ycbcr"),
    ("q75_422", 75, 1, false, "ycbcr"),
    ("q75_prog", 75, 2, true, "ycbcr"),
    ("q90_prog_444", 90, 0, true, "ycbcr"),
    ("q85_grey", 85, 0, false, "grey"),
    ("q90_cmyk", 90, 0, false, "cmyk"),
    ("q90_ycck", 90, 0, false, "ycck"),
];

/// (name, quality, effort) for lossy WebP
const WEBP: &[(&str, f32, u8)] = &[
    ("q30_m4", 30.0, 4),
    ("q50_m4", 50.0, 4),
    ("q75_m4", 75.0, 4),
    ("q90_m4", 90.0, 4),
    ("q75_m0", 75.0, 0),
    ("q75_m2", 75.0, 2),
    ("q75_m6", 75.0, 6),
    ("q95_m5", 95.0, 5),
];

fn webp_cases(names: &[std::path::PathBuf], out: &std::path::Path) {
    let mut json = String::from("[\n");
    for path in names {
        let src = imaging::open(path, &OpenOptions::default()).unwrap().raster;
        let stem = path.file_stem().unwrap().to_str().unwrap();
        for &(name, quality, effort) in WEBP {
            let o = webp::EncodeOptions {
                lossy: Some(LossyOptions { quality, effort, ..LossyOptions::default() }),
                ..webp::EncodeOptions::default()
            };
            let file = webp::encode(&src, &ImageMeta::default(), &o).unwrap();
            let d = webp::decode(&file, &webp::DecodeOptions::default()).unwrap();
            let base = format!("{stem}__{name}");
            std::fs::write(out.join(format!("{base}.webp")), &file).unwrap();
            std::fs::write(out.join(format!("{base}.raw")), d.raster.to_bytes()).unwrap();
            if json.len() > 2 {
                json.push_str(",\n");
            }
            let _ = write!(
                json,
                "  {{\"source\": \"{stem}.png\", \"setting\": \"{name}\", \"quality\": {quality}, \"method\": {effort}, \
                 \"webp\": \"{base}.webp\", \"raw\": \"{base}.raw\", \"width\": {}, \"height\": {}, \"channels\": {}}}",
                d.raster.width(),
                d.raster.height(),
                d.raster.format().bytes_per_pixel()
            );
        }
    }
    json.push_str("\n]\n");
    std::fs::write(out.join("webp_cases.json"), json).unwrap();
}

/// A `w` x `h` piece of a picture as RGBA (from its top-left corner).
fn piece(r: &Raster, w: u32, h: u32) -> Raster {
    let rgba = r.convert(PixelFormat::RGBA8, &Default::default()).unwrap();
    let mut b = vec![0u8; (w * h * 4) as usize];
    rgba.read_rect(
        brightkiln::Rect { x: 0, y: 0, w: w as i32, h: h as i32 },
        PixelFormat::RGBA8,
        &mut b,
        w as usize * 4,
    )
    .unwrap();
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &b).unwrap()
}

fn anim_cases(names: &[std::path::PathBuf], out: &std::path::Path) {
    let open = |stem: &str| {
        names
            .iter()
            .find(|p| p.file_stem().unwrap() == stem)
            .map(|p| imaging::open(p, &OpenOptions::default()).unwrap().raster)
    };
    let (Some(a), Some(b), Some(c)) = (open("astronaut"), open("coffee"), open("alpha_cutout")) else {
        std::fs::write(out.join("anim_cases.json"), "[]\n").unwrap();
        return;
    };
    let mut anim = AnimatedRaster::new(160, 120);
    anim.frames.push(AnimFrame::new(piece(&a, 160, 120), Delay::from_ms(100)));
    anim.frames.push(AnimFrame {
        x: 20,
        y: 10,
        blend: Blend::Over,
        ..AnimFrame::new(piece(&b, 64, 48), Delay::from_ms(100))
    });
    anim.frames.push(AnimFrame {
        x: 40,
        y: 30,
        blend: Blend::Over,
        ..AnimFrame::new(piece(&c, 100, 80), Delay::from_ms(100))
    });
    let mut json = String::from("[\n");
    for (name, frames, lossy) in [("as_still", FrameCoding::AsStill, true), ("smaller", FrameCoding::Smaller, false)] {
        let o =
            webp::EncodeOptions { frames, lossy: lossy.then(LossyOptions::default), ..webp::EncodeOptions::default() };
        let file = webp::encode_animated(&anim, &o).unwrap();
        let back = webp::decode_animated(&file, &webp::DecodeOptions::default()).unwrap().animation;
        let co = ComposeOptions { over: OverMath::Libwebp, ..ComposeOptions::default() };
        let mut raw = Vec::new();
        for pic in back.canvases(&co).unwrap() {
            raw.extend_from_slice(&pic.unwrap().to_bytes());
        }
        let base = format!("anim__{name}");
        std::fs::write(out.join(format!("{base}.webp")), &file).unwrap();
        std::fs::write(out.join(format!("{base}.raw")), raw).unwrap();
        if json.len() > 2 {
            json.push_str(",\n");
        }
        let _ = write!(
            json,
            "  {{\"setting\": \"{name}\", \"webp\": \"{base}.webp\", \"raw\": \"{base}.raw\", \"width\": 160, \"height\": 120, \"frames\": 3}}"
        );
    }
    json.push_str("\n]\n");
    std::fs::write(out.join("anim_cases.json"), json).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (input, out) = (std::path::Path::new(&args[1]), std::path::Path::new(&args[2]));
    let mut names: Vec<_> = std::fs::read_dir(input)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    names.sort();
    webp_cases(&names, out);
    anim_cases(&names, out);
    names.retain(|p| !p.file_stem().unwrap().to_str().unwrap().starts_with("alpha_"));
    let mut json = String::from("[\n");
    for path in &names {
        let src = imaging::open(path, &OpenOptions::default()).unwrap().raster;
        let stem = path.file_stem().unwrap().to_str().unwrap();
        for &(name, quality, sub, progressive, color) in SETTINGS {
            let o = EncodeOptions {
                quality,
                subsampling: [Subsampling::S444, Subsampling::S422, Subsampling::S420][sub as usize],
                progressive,
                color: match color {
                    "grey" => Some(JpegColor::Grey),
                    "cmyk" => Some(JpegColor::Cmyk),
                    "ycck" => Some(JpegColor::Ycck),
                    _ => None,
                },
                ..EncodeOptions::default()
            };
            let file = jpeg::encode(&src, &ImageMeta::default(), &o).unwrap();
            let d = jpeg::decode(&file, &jpeg::DecodeOptions { cmyk: CmykOutput::Keep, ..Default::default() }).unwrap();
            let base = format!("{stem}__{name}");
            std::fs::write(out.join(format!("{base}.jpg")), &file).unwrap();
            std::fs::write(out.join(format!("{base}.raw")), d.raster.to_bytes()).unwrap();
            if json.len() > 2 {
                json.push_str(",\n");
            }
            let _ = write!(
                json,
                "  {{\"source\": \"{stem}.png\", \"setting\": \"{name}\", \"quality\": {quality}, \"subsampling\": {sub}, \
                 \"progressive\": {progressive}, \"color\": \"{color}\", \"jpeg\": \"{base}.jpg\", \"raw\": \"{base}.raw\", \
                 \"width\": {}, \"height\": {}, \"channels\": {}}}",
                d.raster.width(),
                d.raster.height(),
                d.raster.format().bytes_per_pixel()
            );
        }
    }
    json.push_str("\n]\n");
    std::fs::write(out.join("cases.json"), json).unwrap();
}
