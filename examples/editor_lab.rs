//! editor_lab: the image editor's library from Rust, with no window (0.34, growing piece by piece).
//!
//! ```text
//! cargo run --release --example editor_lab -- OUT_FOLDER [--threads N]
//! ```
//!
//! It builds a layered document from formulas: a sky, a sun with stripes clipped to it, a group of two hills (the
//! far one through a mask) and a warming adjustment over everything. Then it flattens the document, draws a
//! rectangle of it, hides the adjustment (and counts the canvas tiles that changed), draws it with a renderer that
//! keeps its tiles, and turns it to 16 bits. Everything goes into OUT_FOLDER/document (made if missing), with a
//! summary of the layers. Then (1b1) its files, in OUT_FOLDER/files: it saves the document as `scene.bkimage`,
//! reads it back (equal) and its preview, exports it as a JPEG, imports `flat.png` as a document, and writes each
//! layer to its own file, trimmed, in `layers/`. `python/editor_lab.py` (Python) and `examples/editor_lab.c` (C) do the same work and
//! write the same files, byte for byte (`python/tests/test_editor_lab.py` checks it; `tests/editor_lab.rs` runs
//! this one).

use brightkiln::imaging::adjust::Hsl;
use brightkiln::imaging::batch::Step;
use brightkiln::imaging::composite::BlendMode;
use brightkiln::imaging::doc::{
    self, Content, Document, ExportOptions, Layer, LayerExportOptions, LayerMask, RenderOptions, Renderer, SaveOptions,
};
use brightkiln::imaging::{self, Depth, EncodeOptions, ImageMeta, PixelFormat, Raster};
use brightkiln::Rect;
use std::fs;
use std::path::Path;

const W: u32 = 320;
const H: u32 = 200;

/// The blend modes' names, in `BlendMode::ALL`'s order (the text form's names).
const BLEND_NAMES: [&str; 19] = [
    "normal",
    "multiply",
    "screen",
    "overlay",
    "darken",
    "lighten",
    "color_dodge",
    "color_burn",
    "hard_light",
    "soft_light",
    "difference",
    "exclusion",
    "add",
    "subtract",
    "divide",
    "hue",
    "saturation",
    "color",
    "luminosity",
];

/// An RGBA picture from a formula giving each pixel (integer arithmetic, so every language makes the same bytes).
fn picture(w: u32, h: u32, f: impl Fn(i32, i32) -> [u8; 4]) -> Raster {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            px.extend_from_slice(&f(x, y));
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).expect("the picture's bytes fit")
}

fn sky(x: i32, y: i32) -> [u8; 4] {
    [(x * 255 / 319) as u8, (80 + y * 100 / 199) as u8, (200 - y * 150 / 199) as u8, 255]
}

fn sun(x: i32, y: i32) -> [u8; 4] {
    let d = (2 * x - 95) * (2 * x - 95) + (2 * y - 95) * (2 * y - 95);
    if d <= 95 * 95 {
        [255, 200, 60, 255]
    } else {
        [0; 4]
    }
}

fn stripes(x: i32, y: i32) -> [u8; 4] {
    if ((x + y) / 8) % 2 == 0 {
        [40, 20, 120, 255]
    } else {
        [0; 4]
    }
}

fn far_hill(x: i32, y: i32) -> [u8; 4] {
    let t = x % 64 - 32;
    if y >= 20 + t * t / 40 {
        [30, 120, 40, 255]
    } else {
        [0; 4]
    }
}

fn near_hill(x: i32, y: i32) -> [u8; 4] {
    let t = (x + 100) % 80 - 40;
    if y >= 10 + t * t / 60 {
        [20, 90, 30, 255]
    } else {
        [0; 4]
    }
}

/// A grey ramp from left to right: the far hill's mask.
fn ramp() -> Raster {
    let px: Vec<u8> = (0..60).flat_map(|_| (0..W as i32).map(|x| (x * 255 / 319) as u8)).collect();
    Raster::from_bytes(W, 60, PixelFormat::GREY8, &px).expect("the ramp's bytes fit")
}

/// The document: five layers in the document's own stack, two in the group.
pub fn build() -> Result<Document, imaging::ImagingError> {
    let mut doc = Document::new(W, H, Depth::U8)?;
    doc.push(Layer::pixels("sky", picture(W, H, sky)))?;
    let mut s = Layer::pixels_at("sun", picture(96, 96, sun), 200, 30);
    s.blend = BlendMode::Screen;
    doc.push(s)?;
    let mut st = Layer::pixels_at("stripes", picture(96, 96, stripes), 200, 30);
    (st.blend, st.opacity, st.clip) = (BlendMode::Multiply, 0.5, true);
    doc.push(st)?;
    let mut hills = Layer::group("hills");
    hills.opacity = 0.875;
    let hills = doc.push(hills)?;
    let mut far = Layer::pixels_at("far hill", picture(W, 80, far_hill), 0, 120);
    far.mask = Some(LayerMask::new(ramp(), 0, 140));
    far.mask.as_mut().expect("just set").reveal_outside = true;
    doc.insert(Some(hills), 0, far)?;
    doc.insert(Some(hills), 1, Layer::pixels_at("near hill", picture(W, 60, near_hill), 0, 140))?;
    let mut warm = Layer::adjustment("warm", Step::Hsl(Hsl { hue: 12.0, saturation: 1.25, ..Default::default() }));
    warm.opacity = 0.75;
    doc.push(warm)?;
    Ok(doc)
}

fn kind(l: &Layer) -> &'static str {
    match l.content {
        Content::Pixels { .. } => "pixels",
        Content::Group { .. } => "group",
        Content::Adjustment(_) => "adjustment",
        _ => "other",
    }
}

/// One line per layer, depth first, indented by group.
fn describe(layers: &[Layer], depth: usize, lines: &mut Vec<String>) {
    for l in layers {
        let blend = BLEND_NAMES[BlendMode::ALL.iter().position(|&b| b == l.blend).unwrap_or(0)];
        let clip = if l.clip { " clipped" } else { "" };
        let mask = if l.mask.is_some() { " masked" } else { "" };
        lines.push(format!(
            "{}{} {} \"{}\" {} {:.3}{clip}{mask}",
            "  ".repeat(depth),
            l.id().get(),
            kind(l),
            l.name,
            blend,
            l.opacity
        ));
        describe(l.children(), depth + 1, lines);
    }
}

fn save(path: &Path, r: &Raster) -> Result<(), String> {
    imaging::save(path, r, &ImageMeta::default(), &EncodeOptions::Png(Default::default()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Does everything; gives the summary lines (also written to `document/summary.txt`).
pub fn run(out: &Path, threads: usize) -> Result<Vec<String>, String> {
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("document");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let o = RenderOptions { threads, ..Default::default() };
    let mut doc = build().map_err(e)?;
    let mut lines = vec![format!("canvas {}x{}, 8-bit, {} layers", doc.width(), doc.height(), doc.ids().len())];
    describe(doc.layers(), 0, &mut lines);

    save(&dir.join("flat.png"), &doc.flatten(&o).map_err(e)?)?;
    save(&dir.join("part.png"), &doc.render(Rect { x: 150, y: 20, w: 160, h: 120 }, &o).map_err(e)?)?;

    let mut view = Renderer::new();
    view.render(&doc, doc.bounds(), &o).map_err(e)?;
    let before = doc.stamp();
    let warm = doc.layers().last().expect("five layers").id();
    doc.edit(warm, |l| l.visible = false).map_err(e)?;
    lines.push(format!("hiding warm changed {} tiles", doc.changed_since(before).len()));
    let plain = view.render(&doc, doc.bounds(), &o).map_err(e)?;
    lines.push(format!("renderer: {} tiles drawn, {} kept", view.tiles_drawn(), view.tiles_kept()));
    save(&dir.join("plain.png"), &plain)?;

    doc.set_depth(Depth::U16).map_err(e)?;
    save(&dir.join("deep.png"), &doc.flatten(&o).map_err(e)?)?;
    lines.push("deep: 16-bit".to_string());

    files(&doc, out, threads, &mut lines)?;

    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    fs::write(dir.join("summary.txt"), text).map_err(|e| format!("summary.txt: {e}"))?;
    Ok(lines)
}

/// The document's files (1b1): saved, read back, exported, imported, and layer by layer.
fn files(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("files");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join("scene.bkimage");
    doc.save(&path, &SaveOptions { threads, ..Default::default() }).map_err(e)?;
    let lo = doc::LoadOptions { open: imaging::OpenOptions { threads, ..Default::default() }, ..Default::default() };
    let back = doc::open(&path, &lo).map_err(e)?;
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
    let same = if back.document == *doc { "equal" } else { "different" };
    lines.push(format!("scene.bkimage: {size} bytes, read back {same}"));
    let file = fs::read(&path).map_err(|e| e.to_string())?;
    let preview = doc::read_preview(&file, &Default::default()).map_err(e)?.ok_or("no preview")?;
    lines.push(format!("preview: {}x{}", preview.width(), preview.height()));
    save(&dir.join("preview.png"), &preview)?;

    let jpeg = EncodeOptions::from_text(r#"{"jpeg": {"quality": 90}}"#).map_err(|e| e.to_string())?;
    doc.export_to(dir.join("scene.jpg"), &ExportOptions { encode: jpeg, threads, ..Default::default() }).map_err(e)?;

    let flat = doc::open(out.join("document").join("flat.png"), &lo).map_err(e)?;
    let d = &flat.document;
    lines.push(format!(
        "imported flat.png: {} layer \"{}\", {}x{}, {}-bit",
        d.layers().len(),
        d.layers()[0].name,
        d.width(),
        d.height(),
        if d.depth() == Depth::U16 { 16 } else { 8 }
    ));

    let lo = LayerExportOptions { names: "{index:2}-{name}".into(), trim: true, threads, ..Default::default() };
    let written = doc.export_layers_to(dir.join("layers"), &lo).map_err(e)?;
    lines.push(format!("layers: {} files", written.len()));
    Ok(())
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut out, mut threads) = (None, 0usize);
    while let Some(a) = args.next() {
        if a == "--threads" {
            threads = args.next().and_then(|n| n.parse().ok()).unwrap_or_else(|| usage());
        } else if out.is_none() && !a.starts_with('-') {
            out = Some(a);
        } else {
            usage();
        }
    }
    let out = out.unwrap_or_else(|| usage());
    match run(Path::new(&out), threads) {
        Ok(lines) => {
            for l in lines {
                println!("{l}");
            }
            println!("editor_lab: done, files in {out}");
        }
        Err(e) => {
            eprintln!("editor_lab: {e}");
            std::process::exit(1);
        }
    }
}

fn usage() -> ! {
    eprintln!("usage: editor_lab OUT_FOLDER [--threads N]");
    std::process::exit(2);
}
