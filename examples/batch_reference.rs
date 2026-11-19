//! Writes brightkiln's pipeline results for fixed small cases, for python/tests/test_batch_reference.py to compare
//! with Pillow doing the same steps. Usage: `cargo run --example batch_reference -- OUT_DIR` (writes
//! OUT_DIR/batch.json: each case's name, input and output as base64 bytes with their sizes and modes).

use brightkiln::data::base64_encode;
use brightkiln::imaging::adjust::{AdjustOptions, AutoLevels};
use brightkiln::imaging::batch::{Anchor, Overlay, Pipeline, Region, Size, Step};
use brightkiln::imaging::composite::Composite;
use brightkiln::imaging::filter::{BoxBlur, FilterOptions, Light};
use brightkiln::imaging::resample::{self, Sampler};
use brightkiln::imaging::{ConvertOptions, Edge, ImageMeta, Orientation, PixelFormat, Raster};
use brightkiln::Rect;
use std::fmt::Write as _;

/// A deterministic 8-bit test image: gradients, a hard-edged square and per-pixel noise.
fn image(w: u32, h: u32, fmt: PixelFormat) -> Raster {
    let mut img = Raster::new(w, h, fmt).unwrap();
    for y in 0..h {
        for x in 0..w {
            let n = ((x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) >> 24) as f32 / 255.0;
            let sq = if (w / 4..w / 2).contains(&x) && (h / 4..3 * h / 4).contains(&y) { 1.0 } else { 0.0 };
            let a = 0.25 + 0.75 * ((x + 2 * y) % 9) as f32 / 8.0;
            img.set_pixel(
                x,
                y,
                [0.1 + 0.8 * x as f32 / w as f32, 0.6 * sq + 0.3 * n, 0.2 + 0.7 * y as f32 / h as f32, a],
            );
        }
    }
    img
}

fn mode(r: &Raster) -> &'static str {
    match r.format() {
        f if f == PixelFormat::RGB8 => "RGB",
        f if f == PixelFormat::RGBA8 => "RGBA",
        f if f == PixelFormat::GREY8 => "L",
        f => panic!("unexpected format {f:?}"),
    }
}

fn put(s: &mut String, key: &str, r: &Raster) {
    let _ = write!(
        s,
        r#""{key}": {{"w": {}, "h": {}, "mode": "{}", "data": "{}"}}"#,
        r.width(),
        r.height(),
        mode(r),
        base64_encode(&r.to_bytes())
    );
}

fn main() {
    let out = std::env::args().nth(1).expect("usage: batch_reference OUT_DIR");
    let stored = FilterOptions { light: Light::Stored, ..FilterOptions::default() };
    let stored_adj = AdjustOptions { light: Light::Stored, ..AdjustOptions::default() };
    let photo = image(64, 48, PixelFormat::RGB8);
    let logo = image(12, 8, PixelFormat::RGBA8);
    let lanczos = resample::Resize { sampler: Sampler::Lanczos3, base: stored.clone(), ..Default::default() };
    let boxs = resample::Resize { sampler: Sampler::Box, base: stored.clone(), ..Default::default() };
    let p601 = ConvertOptions { luma_weights: [0.299, 0.587, 0.114], ..ConvertOptions::default() };
    let wm = Overlay { margin: (4, 3), ..Overlay::new(logo.clone(), Anchor::BottomRight) };
    let cases: Vec<(&str, Pipeline, ImageMeta)> = vec![
        (
            "orient_crop_pad",
            Pipeline::new()
                .then(Step::Orient(Orientation::Rotate90))
                .then(Step::Orient(Orientation::MirrorHorizontal))
                .then(Step::Crop(Region::Rect(Rect { x: 5, y: 6, w: 30, h: 20 })))
                .then(Step::Pad { left: 2, top: 3, right: 4, bottom: 5, edge: Edge::Constant([1.0, 0.0, 0.0, 1.0]) }),
            ImageMeta::default(),
        ),
        (
            "rotate180_flip",
            Pipeline::new().then(Step::Orient(Orientation::Rotate180)).then(Step::Orient(Orientation::MirrorVertical)),
            ImageMeta::default(),
        ),
        (
            "resize_lanczos",
            Pipeline::new().then(Step::Resize {
                size: Size::Exact(37, 23),
                only_shrink: false,
                options: lanczos.clone(),
            }),
            ImageMeta::default(),
        ),
        (
            "resize_box",
            Pipeline::new().then(Step::Resize { size: Size::Exact(16, 12), only_shrink: false, options: boxs }),
            ImageMeta::default(),
        ),
        (
            "box_blur",
            Pipeline::new().then(Step::BoxBlur(BoxBlur { radius_x: 2, radius_y: 2, base: stored.clone() })),
            ImageMeta::default(),
        ),
        (
            "auto_levels",
            Pipeline::new().then(Step::AutoLevels(AutoLevels { clip: 0.0, base: stored_adj.clone() })),
            ImageMeta::default(),
        ),
        ("invert", Pipeline::new().then(Step::Invert(stored_adj.clone())), ImageMeta::default()),
        (
            "greyscale",
            Pipeline::new().then(Step::Convert { format: PixelFormat::GREY8, options: p601.clone() }),
            ImageMeta::default(),
        ),
        ("watermark", Pipeline::new().then(Step::Overlay(Box::new(wm.clone()))), ImageMeta::default()),
        (
            "web_chain",
            Pipeline::new()
                .then(Step::AutoOrient)
                .then(Step::Resize { size: Size::LongEdge(32), only_shrink: true, options: lanczos })
                .then(Step::Overlay(Box::new(Overlay { composite: Composite::default(), ..wm })))
                .then(Step::Convert { format: PixelFormat::GREY8, options: p601 }),
            ImageMeta { orientation: Orientation::Rotate90, ..ImageMeta::default() },
        ),
    ];
    let mut s = String::from("[");
    for (i, (name, p, meta)) in cases.iter().enumerate() {
        let got = p.apply(&photo, meta, &Default::default()).unwrap().raster;
        if i > 0 {
            s.push(',');
        }
        let _ = write!(s, "\n{{\"name\": \"{name}\", ");
        put(&mut s, "input", &photo);
        s.push_str(", ");
        put(&mut s, "logo", &logo);
        s.push_str(", ");
        put(&mut s, "output", &got);
        s.push('}');
    }
    s.push_str("\n]\n");
    std::fs::write(std::path::Path::new(&out).join("batch.json"), s).unwrap();
}
