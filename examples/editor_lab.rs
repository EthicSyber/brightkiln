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
//! layer to its own file, trimmed, in `layers/`. Then (1b2a) a zip archive, in OUT_FOLDER/archive: `lab.zip` packs
//! the flattened PNG and the `.bkimage` file (stored, and deflated), the layer files and a note with a Unicode name,
//! is read back and checked against the files, and its entries are copied as they are into `copy.zip`, one
//! renamed. Then (1b2b) OpenRaster, in OUT_FOLDER/openraster: the document saved as `scene.ora` (what OpenRaster
//! cannot hold baked into pixels, each change a warning, printed), opened again, its layers listed and flattened
//! into `flat.png` (the same picture as the document's). Then (1b3b) PSD, in OUT_FOLDER/psd: the document saved
//! as `scene.psd` (the warnings printed), opened again with its warnings, its layers listed and flattened, and the
//! file's flattened image decoded through `imaging::open` into `composite.png`. Then (2a1) the history, in
//! OUT_FOLDER/history: the 8-bit document edited in five named steps (a brush stroke of twelve dabs, the sun moved,
//! an opacity slider merged into one step, the warm layer hidden, the near hill removed), each step's bytes listed,
//! then two steps undone and one redone, each with the canvas tiles it changed, drawn by one renderer. Then (2a2)
//! the session recorded as it went is saved as `session.json`, read back and played onto the document as it was,
//! giving the same document (flattened into `played.png`). Then (2b) selections, in OUT_FOLDER/selection: an
//! ellipse, a rectangle added, a lasso taken out, the magic wand met with it, grown and feathered, each step's
//! selected pixels counted (no canvas tile changes), the result saved as `selection.png`, the warming layer
//! masked by it (`masked.png`), undone and redone, and the session saved as `session.json` and played back.
//! Then (2c1) painting, in OUT_FOLDER/painting, inside an ellipse selected, recorded with hashes: a brush stroke
//! with pen pressure on a new layer (it grows), an eraser stroke painted live in three parts (each part's tiles
//! counted), a clone of the sun, the far hill's mask painted, a colour picked and painted with an image tip, then
//! (2c2) a bucket fill, a gradient over the sky, and shapes (a rectangle filled and stroked, an ellipse, a polygon
//! with round joins, a line with round caps); each step's changed tiles listed, the result flattened into
//! `painted.png`, and the session saved as `session.json` and played back (its hashes checked). Then (2d1)
//! geometry, in OUT_FOLDER/geometry, recorded with hashes: an ellipse selected and its bounds, the canvas cropped
//! with a margin around it, cropped to the selection (what is outside dropped), grown with the old canvas at the
//! bottom right, turned a quarter turn, mirrored, turned by 15 degrees (the canvas growing to fit) and resampled;
//! each step's canvas and bytes kept listed, the result saved as `turned.png`, three steps undone and one redone
//! (`redone.png`), and the session saved as `session.json` and played back. Then (2d2) layer transforms, in
//! OUT_FOLDER/transforms, recorded with hashes: the sun and its stripes moved, the stripes turned a quarter turn,
//! the hills flipped, the far hill's mask moved on its own, the sky tilted (a parallelogram) and the near hill put
//! in perspective (a quad), a rectangle of the sky moved and squeezed into a quad, the selection moved and scaled;
//! what each layer shows listed, the result saved as `transformed.png`, each step's bytes kept listed, three steps
//! undone and one redone (`redone.png`), and the session saved as `session.json` and played back. Then (2d3) text
//! layers, in OUT_FOLDER/text: a title and a skewed note added, edited, moved, flipped, turned with the canvas, one
//! rasterized, saved as a version 5 `text.bkimage` and played back. Then (2e) filters, in OUT_FOLDER/filters,
//! recorded with hashes: a soft ellipse selected, the sky blurred inside it, the far hill's mask smoothed, the sun
//! sharpened and brightened (two steps as one), a preview of the near hill's median replaced by a newer blur's
//! preview of the view's lower half (its progress, saved as `preview.png`) and applied; each step's changed tiles
//! listed, the result saved as `filtered.png`, two steps undone and one redone, and the session saved as
//! `session.json` and played back. Then (3a) the canvas view, in OUT_FOLDER/view: a view of 240 x 160 pixels
//! sharing the history's render cache, an ellipse selected, fitted, then rendered headless at 1/3, 1/2, 100%, 200%
//! and 800% (the pixel grid shows) about one point (`zoom_*.png`), at a device scale of 2 (`retina_200.png`), with
//! the selection's ants at two phases (`ants_0.png`, `ants_3.png`), with a user grid, the sun's bounds, two guides
//! and a static outline (`overlays.png`), and after the stripes are hidden, which redraws only the chunks over
//! them (`changed.png`, the chunks counted); the canvas pixel under the view's centre, and level 2 of the tile
//! pyramid (`level_2.png`). Then (3b) the editor's UI, in OUT_FOLDER/ui: a menu bar (File with a Recent submenu,
//! Edit, View with a Zoom submenu), a context menu on the canvas viewport and shortcuts (one only while the canvas
//! has focus), driven headless from the keyboard and the pointer; the events listed, three frames drawn
//! (`view_menu.png`, `context.png`, `file_menu.png`), the shortcuts written as `shortcuts.txt`, then changed from
//! text and a colliding change refused. Then (3b2) a layer's properties in a modal dialog over the UI, in
//! OUT_FOLDER/ui: the name typed, the visible box and the opacity slider changed from the keyboard, OK answered by a
//! dialog that holds while a question stacked over it is answered (`dialog.png`), then a message of the result
//! (`message.png`); the events listed. Then (3b2b) colours, in OUT_FOLDER/ui: a colour dialog at 16 bits answered
//! from its hex and hue fields (its codes, floats and the recent colours listed), and a picker at 8 bits with presets
//! clicked on its square and a preset (`picker.png`). Then (4a) colour, in OUT_FOLDER/color: the working profile,
//! the document converted to Display P3 (`p3.png`) and drawn in linear light (`linear.png`, `linear.bkimage` of
//! version 3), a view through an sRGB display (`display_srgb.png`) and a swatch's colour there, an export to sRGB
//! with the profile embedded (`export_srgb.png`) and a profile of its own (`gamma18.icc`). Then (4b) the image
//! browser, in OUT_FOLDER/browser (the current folder for that section, so the paths it prints are relative to it):
//! four pictures and a folder with fixed dates in `pictures/`, listed by name, size and dimensions (the details read
//! on worker threads), thumbnails made twice through a disk cache in `cache/` (decoded, then found on disk; the
//! cache's file names listed), and a save dialog driven headless: a name typed over an existing file, the replace
//! question answered Yes, the path and the format's text printed. Then (5a1) guides, in OUT_FOLDER/guides: three
//! guides kept in the document, read back from `guides.bkimage` (version 4) and `guides.psd`, moved by a crop
//! (undone); a view's ruler marks (pixels along the top, millimetres down the left); with snapping on, a guide
//! dragged out of the left ruler onto the canvas's centre, the sun moved until an edge meets a guide, a free
//! transform set by numbers (turned, mirrored, widened), a colour sampled for the app, and a crop box drawn with a
//! 3:2 ratio, then set by numbers and committed (the guides moving with it); the result in `final.png` and the
//! steps listed.
//! `python/editor_lab.py` (Python) and `examples/editor_lab.c` (C) do the same work and
//! write the same files, byte for byte (`python/tests/test_editor_lab.py` checks it; `tests/editor_lab.rs` runs
//! this one).

use brightkiln::compress::zip::{self, DosTime, EntryOptions, ZipLimits, ZipReader, ZipWriter};
use brightkiln::imaging::adjust::{BrightnessContrast, Hsl};
use brightkiln::imaging::batch::Anchor;
use brightkiln::imaging::batch::{Pipeline, Step};
use brightkiln::imaging::composite::BlendMode;
use brightkiln::imaging::doc::{
    self, Brush, Combine, Command, Content, Document, ExportOptions, Fill, Filter, Gradient, GradientKind, History,
    Layer, LayerExportOptions, LayerId, LayerMask, OraOptions, Parts, PreviewState, PsdOptions, RenderOptions,
    Renderer, Resampling, Sample, SaveOptions, Script, SelectOp, Shape, ShapeKind, Spread, Stroke, StrokePoint,
    StrokeTool, TextAlign, TextLayer, Tip, View, ViewSettings, Wand,
};
use brightkiln::imaging::filter::{GaussianBlur, Median, UnsharpMask};
use brightkiln::imaging::path::{Cap, Join, LineStyle};
use brightkiln::imaging::resample::{Affine, Projective, Sampler};
use brightkiln::imaging::Orientation;
use brightkiln::imaging::{self, Depth, EncodeOptions, ImageMeta, PixelFormat, Raster};
use brightkiln::text::LineEnd;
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
        Content::Text(_) => "text",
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

    history(&doc, out, threads, &mut lines)?;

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
    archive(out, &mut lines)?;
    openraster(&doc, out, threads, &mut lines)?;
    psd(&doc, out, threads, &mut lines)?;
    selections(&build().map_err(e)?, out, threads, &mut lines)?;
    painting(&build().map_err(e)?, out, threads, &mut lines)?;
    geometry(&build().map_err(e)?, out, threads, &mut lines)?;
    transforms(&build().map_err(e)?, out, threads, &mut lines)?;
    texts(&build().map_err(e)?, out, threads, &mut lines)?;
    filters(&build().map_err(e)?, out, threads, &mut lines)?;
    canvas_view(&build().map_err(e)?, out, threads, &mut lines)?;
    editor_ui(out, &mut lines)?;
    editor_dialogs(out, &mut lines)?;
    editor_colours(out, &mut lines)?;
    editor_thumbs(out, &mut lines)?;
    editor_tools(&build().map_err(e)?, out, threads, &mut lines)?;
    editor_color(&build().map_err(e)?, out, threads, &mut lines)?;
    editor_browser(out, &mut lines)?;
    editor_guides(&build().map_err(e)?, out, threads, &mut lines)?;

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

/// A zip archive of the files (1b2a): written, read back and checked, its names made safe, and copied raw.
fn archive(out: &Path, lines: &mut Vec<String>) -> Result<(), String> {
    let z = |e: brightkiln::compress::CompressError| e.to_string();
    let read = |p: &Path| fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    let dir = out.join("archive");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // what goes in: (name, the file's bytes, stored?)
    let mut parts = vec![
        ("document/flat.png".to_string(), read(&out.join("document/flat.png"))?, true),
        ("files/scene.bkimage".to_string(), read(&out.join("files/scene.bkimage"))?, false),
    ];
    let mut names: Vec<String> = fs::read_dir(out.join("files/layers"))
        .map_err(|e| e.to_string())?
        .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    names.sort();
    for n in names {
        let b = read(&out.join("files/layers").join(&n))?;
        parts.push((format!("files/layers/{n}"), b, false));
    }
    let note = b"brightkiln editor_lab, 1b2a\n";

    let mut w = ZipWriter::new(Vec::new());
    w.add("mimetype", b"application/x-brightkiln-lab", &EntryOptions::stored()).map_err(z)?;
    for (i, (name, bytes, stored)) in parts.iter().enumerate() {
        if i == 2 {
            w.add_dir("files/layers", &EntryOptions::default()).map_err(z)?;
        }
        let o = if *stored { EntryOptions::stored() } else { EntryOptions { level: 9, ..EntryOptions::default() } };
        w.add(name, bytes, &o).map_err(z)?;
    }
    let o = EntryOptions {
        time: DosTime::new(2026, 11, 26, 12, 0, 0).ok_or("time")?,
        modified: Some(1_764_158_400),
        comment: "a note".into(),
        ..EntryOptions::default()
    };
    w.add("notes/über.txt", note, &o).map_err(z)?;
    w.set_comment(b"editor_lab").map_err(z)?;
    let path = dir.join("lab.zip");
    fs::write(&path, w.finish().map_err(z)?).map_err(|e| e.to_string())?;
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();

    let mut r = ZipReader::open(&path, &ZipLimits::default()).map_err(z)?;
    lines.push(format!("lab.zip: {} entries, {size} bytes", r.len()));
    let mut matching = 0;
    for (name, bytes, _) in &parts {
        let i = r.index_of(name).ok_or("an entry is missing")?;
        matching += (r.read(i).map_err(z)? == *bytes) as usize;
    }
    matching += (r.read_name("notes/über.txt").map_err(z)? == note) as usize;
    lines.push(format!("read back: {matching} files match"));
    let safe = r.entries().iter().filter(|e| zip::safe_path(&e.name).is_ok()).count();
    lines.push(format!("safe paths: {safe} of {}", r.len()));

    let mut c = ZipWriter::new(Vec::new());
    let entries = r.entries().to_vec();
    for (i, e) in entries.iter().enumerate().skip(1) {
        let raw = r.raw_data(i).map_err(z)?;
        let name = (e.name == "notes/über.txt").then_some("notes/uber.txt");
        c.add_raw(e, &raw, name).map_err(z)?;
    }
    let copy = c.finish().map_err(z)?;
    fs::write(dir.join("copy.zip"), &copy).map_err(|e| e.to_string())?;
    lines.push(format!("copy.zip: {} entries, {} bytes", entries.len() - 1, copy.len()));
    Ok(())
}

/// OpenRaster (1b2b): saved with its warnings, opened again and compared.
fn openraster(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("openraster");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join("scene.ora");
    let warnings = doc.save_ora(&path, &OraOptions { threads, ..Default::default() }).map_err(e)?;
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
    lines.push(format!("scene.ora: {size} bytes, {} warnings", warnings.len()));
    for w in &warnings {
        lines.push(format!("  {}", w.message));
    }
    let lo = doc::LoadOptions { open: imaging::OpenOptions { threads, ..Default::default() }, ..Default::default() };
    let back = doc::open(&path, &lo).map_err(e)?;
    let d = &back.document;
    let bits = if d.depth() == Depth::U16 { 16 } else { 8 };
    lines.push(format!(
        "reopened: {}, {} layers, {bits}-bit, {} warnings",
        back.format.name(),
        d.ids().len(),
        back.warnings.len()
    ));
    describe(d.layers(), 1, lines);
    let o = RenderOptions { threads, ..Default::default() };
    let flat = d.flatten(&o).map_err(e)?;
    let same = if flat.to_bytes() == doc.flatten(&o).map_err(e)?.to_bytes() { "the same" } else { "different" };
    lines.push(format!("flattened: {same} pixels"));
    save(&dir.join("flat.png"), &flat)
}

/// PSD (1b3b): saved with its warnings, opened again with its warnings, and its flattened image decoded.
fn psd(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("psd");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join("scene.psd");
    let warnings = doc.save_psd(&path, &PsdOptions { threads, ..Default::default() }).map_err(e)?;
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
    lines.push(format!("scene.psd: {size} bytes, {} warnings", warnings.len()));
    for w in &warnings {
        lines.push(format!("  {}", w.message));
    }
    let lo = doc::LoadOptions { open: imaging::OpenOptions { threads, ..Default::default() }, ..Default::default() };
    let back = doc::open(&path, &lo).map_err(e)?;
    let d = &back.document;
    let bits = if d.depth() == Depth::U16 { 16 } else { 8 };
    lines.push(format!(
        "reopened: {}, {} layers, {bits}-bit, {} warnings",
        back.format.name(),
        d.ids().len(),
        back.warnings.len()
    ));
    for w in &back.warnings {
        lines.push(format!("  {}", w.message));
    }
    describe(d.layers(), 1, lines);
    let o = RenderOptions { threads, ..Default::default() };
    let flat = d.flatten(&o).map_err(e)?;
    let same = if flat.to_bytes() == doc.flatten(&o).map_err(e)?.to_bytes() { "the same" } else { "different" };
    lines.push(format!("flattened: {same} pixels"));
    let c = imaging::open(&path, &imaging::OpenOptions { threads, ..Default::default() }).map_err(e)?;
    let (w, h) = (c.raster.width(), c.raster.height());
    lines.push(format!("composite: {}, {w}x{h}, {} warnings", c.format.name(), c.warnings.len()));
    save(&dir.join("composite.png"), &c.raster)
}

/// The history (2a1): five named steps, two undone and one redone, drawn by one renderer.
fn history(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("history");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let o = RenderOptions { threads, ..Default::default() };
    let id = LayerId::from_u64;
    let (sky, sun, stripes, near, warm) = (id(1), id(2), id(3), id(6), id(7));
    let mut h = History::new(doc.clone(), Default::default());
    h.record();
    h.begin("brush");
    for k in 0..12 {
        let dab = picture(6, 6, |_, _| [250, 240, 220, 255]);
        h.apply(Command::WritePixels { id: sky, x: 20 + 10 * k, y: 20 + (k * k) % 15, pixels: dab }).map_err(e)?;
    }
    h.end().map_err(e)?;
    h.begin("move sun");
    h.edit(sun, |l| {
        if let Content::Pixels { x, .. } = &mut l.content {
            *x += 40;
        }
    })
    .map_err(e)?;
    h.end().map_err(e)?;
    for v in [0.625f32, 0.75, 0.875] {
        h.begin_merging("opacity", "stripes opacity");
        h.edit(stripes, |l| l.opacity = v).map_err(e)?;
        h.end().map_err(e)?;
    }
    h.begin("hide warm");
    h.edit(warm, |l| l.visible = false).map_err(e)?;
    h.end().map_err(e)?;
    h.begin("remove near hill");
    h.remove(near).map_err(e)?;
    h.end().map_err(e)?;
    let steps = h.steps();
    lines.push(format!("history: {} steps, {} bytes", steps.len(), h.bytes()));
    for s in &steps {
        lines.push(format!("  {}: {} bytes", s.name, s.bytes));
    }
    let mut view = Renderer::new();
    save(&dir.join("edited.png"), &view.render(h.document(), h.document().bounds(), &o).map_err(e)?)?;
    for redo in [false, false, true] {
        let name = if redo { h.redo_name() } else { h.undo_name() }.unwrap_or("").to_string();
        let before = h.document().stamp();
        if redo { h.redo() } else { h.undo() }.map_err(e)?;
        let what = if redo { "redo" } else { "undo" };
        lines.push(format!("{what} \"{name}\": {} tiles changed", h.document().changed_since(before).len()));
        let r = view.render(h.document(), h.document().bounds(), &o).map_err(e)?;
        if !redo && h.redo_count() == 2 {
            save(&dir.join("undone.png"), &r)?;
        }
    }
    save(&dir.join("redone.png"), &view.render(h.document(), h.document().bounds(), &o).map_err(e)?)?;
    lines.push(format!("renderer: {} tiles drawn", view.tiles_drawn()));
    lines.push(format!("history: {} to undo, {} to redo", h.undo_count(), h.redo_count()));
    // the session as a script (2a2), played back onto the document as it was
    let script = h.take_script().ok_or("not recording")?;
    let path = dir.join("session.json");
    script.save(&path, &Default::default()).map_err(|e| e.to_string())?;
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
    lines.push(format!("session.json: {size} bytes, {} entries", script.len()));
    let back = Script::load(&path, &Default::default()).map_err(|e| e.to_string())?;
    let mut played = doc.clone();
    back.play_document(&mut played, &Default::default()).map_err(|e| e.to_string())?;
    let same = if played == *h.document() { "the same" } else { "another" };
    lines.push(format!("played back: {same} document"));
    save(&dir.join("played.png"), &played.flatten(&o).map_err(e)?)
}

/// Selections (2b): made and changed in named steps, a layer masked by one, the session played back.
fn selections(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("selection");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let o = RenderOptions { threads, ..Default::default() };
    let mut h = History::new(doc.clone(), Default::default());
    h.set_threads(threads);
    h.record();
    let stamp = h.document().stamp();
    let lasso = vec![[60.0, 40.0], [120.0, 30.0], [140.0, 90.0], [90.0, 70.5], [50.0, 100.0]];
    let mut wand = Wand::at(5, 5);
    wand.tolerance = 24.0;
    let ops = [
        ("ellipse", SelectOp::Ellipse { x: 30.0, y: 15.0, w: 140.0, h: 100.0, antialias: true }, Combine::Replace),
        ("add rectangle", SelectOp::Rect { x: 150.5, y: 60.0, w: 90.0, h: 40.25, antialias: false }, Combine::Add),
        ("subtract lasso", SelectOp::Lasso { points: lasso, antialias: true }, Combine::Subtract),
        ("add wand", SelectOp::Wand(wand), Combine::Add),
        ("grow 4", SelectOp::Grow(4), Combine::Replace),
        ("feather 3", SelectOp::Feather(3.0), Combine::Replace),
    ];
    for (what, op, c) in ops {
        h.select(op, c).map_err(e)?;
        let v = h.document().selection().ok_or("no selection")?.to_bytes();
        let (n, sum) = (v.iter().filter(|&&b| b != 0).count(), v.iter().map(|&b| b as u64).sum::<u64>());
        lines.push(format!("{what}: {n} pixels selected, {sum} in all"));
    }
    lines.push(format!("selecting changed {} tiles", h.document().changed_since(stamp).len()));
    save(&dir.join("selection.png"), h.document().selection().ok_or("no selection")?)?;
    let warm = LayerId::from_u64(7);
    let before = h.document().stamp();
    h.selection_to_mask(warm).map_err(e)?;
    lines.push(format!("warm masked by the selection: {} tiles changed", h.document().changed_since(before).len()));
    save(&dir.join("masked.png"), &h.document().flatten(&o).map_err(e)?)?;
    let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
    lines.push(format!("steps: {}", names.join(", ")));
    h.undo().map_err(e)?;
    h.undo().map_err(e)?;
    h.redo().map_err(e)?;
    let n = h.document().selection().map_or(0, |s| s.to_bytes().iter().filter(|&&b| b != 0).count());
    lines.push(format!("undone twice, redone once: {n} pixels selected"));
    let script = h.take_script().ok_or("not recording")?;
    let path = dir.join("session.json");
    script.save(&path, &Default::default()).map_err(|e| e.to_string())?;
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
    lines.push(format!("session.json: {size} bytes, {} entries", script.len()));
    let back = Script::load(&path, &Default::default()).map_err(|e| e.to_string())?;
    let mut played = doc.clone();
    back.play_document(&mut played, &Default::default()).map_err(|e| e.to_string())?;
    let same = if played == *h.document() { "the same" } else { "another" };
    lines.push(format!("played back: {same} document"));
    Ok(())
}

/// A wave of points with pressures in eighths (exact in every language).
fn wave(n: i32, x0: i32, dx: i32, y0: i32) -> Vec<StrokePoint> {
    (0..n)
        .map(|i| {
            StrokePoint::with_pressure((x0 + dx * i) as f32, (y0 - (i % 3) * 12) as f32, ((i % 8) + 1) as f32 / 8.0)
        })
        .collect()
}

/// The image tip: a 7 x 7 grey diamond.
fn diamond() -> Raster {
    let v: Vec<u8> = (0..49).map(|i| (255 - 60 * ((i % 7 - 3i32).abs() + (i / 7 - 3i32).abs())).max(0) as u8).collect();
    Raster::from_bytes(7, 7, PixelFormat::GREY8, &v).expect("7 x 7")
}

/// Painting (2c1): strokes inside a selection, live and whole, recorded with hashes and played back.
fn painting(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("painting");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let o = RenderOptions { threads, ..Default::default() };
    let mut h = History::new(doc.clone(), Default::default());
    h.set_threads(threads);
    h.record_hashed();
    h.select(SelectOp::Ellipse { x: 20.0, y: 10.0, w: 280.0, h: 180.0, antialias: true }, Combine::Replace)
        .map_err(e)?;
    let paint =
        h.push(Layer::pixels_at("paint", Raster::new(0, 0, PixelFormat::RGBA8).map_err(e)?, 64, 32)).map_err(e)?;
    let tiles = |h: &History, since: u64| h.document().changed_since(since).len();
    // a brush stroke with pen pressure on size and opacity
    let mut brush = Brush::round(18.0);
    (brush.hardness, brush.flow, brush.size_pressure, brush.opacity_pressure) = (0.5, 0.75, 1.0, 0.5);
    let st = h.document().stamp();
    let orange = StrokeTool::paint([1.0, 0.5, 0.125, 1.0]);
    h.stroke(Stroke::new(paint, orange, brush, wave(9, 40, 30, 150))).map_err(e)?;
    let Some(Content::Pixels { raster, x, y }) = h.document().layer(paint).map(|l| &l.content) else {
        return Err("no paint layer".into());
    };
    lines.push(format!(
        "brush: {} tiles, the layer now {}x{} at {x},{y}",
        tiles(&h, st),
        raster.width(),
        raster.height()
    ));
    // an eraser stroke, live in three parts
    let mut rubber = Brush::round(10.0);
    rubber.spacing = 0.5;
    h.stroke_begin(paint, false, StrokeTool::Erase, rubber).map_err(e)?;
    let pts = wave(7, 70, 35, 140);
    for part in [&pts[..2], &pts[2..5], &pts[5..]] {
        let st = h.document().stamp();
        h.stroke_add(part).map_err(e)?;
        lines.push(format!("eraser, {} points: {} tiles", part.len(), tiles(&h, st)));
    }
    h.stroke_end().map_err(e)?;
    // the sun cloned onto the paint layer, 120 pixels left
    let st = h.document().stamp();
    let sun = LayerId::from_u64(2);
    h.stroke(Stroke::new(
        paint,
        StrokeTool::clone_from(Sample::Layer(sun), 120, 0),
        Brush::round(40.0),
        wave(4, 90, 20, 90),
    ))
    .map_err(e)?;
    lines.push(format!("clone: {} tiles", tiles(&h, st)));
    // the far hill's mask painted black (hidden there)
    let st = h.document().stamp();
    let mut m = Stroke::new(
        LayerId::from_u64(5),
        StrokeTool::paint([0.0, 0.0, 0.0, 1.0]),
        Brush::round(24.0),
        wave(5, 30, 60, 175),
    );
    m.mask = true;
    h.stroke(m).map_err(e)?;
    lines.push(format!("mask: {} tiles", tiles(&h, st)));
    // a colour picked from the merged image, painted with an image tip
    let c = h.document().pick(230, 70, 2, Sample::Merged).map_err(e)?;
    let codes: Vec<String> = c.iter().map(|v| ((*v as f64 * 255.0 + 0.5).floor() as u32).to_string()).collect();
    lines.push(format!("picked at 230,70: {}", codes.join(" ")));
    let mut tipped = Brush::round(14.0);
    (tipped.tip, tipped.spacing) = (Tip::Image(diamond()), 0.75);
    let st = h.document().stamp();
    h.stroke(Stroke::new(paint, StrokeTool::paint(c), tipped, wave(6, 150, 25, 60))).map_err(e)?;
    lines.push(format!("tip: {} tiles", tiles(&h, st)));
    // a bucket fill of the merged image's colours near the middle, half opaque
    let st = h.document().stamp();
    let mut f = Fill::new(paint, 160, 100, [0.25, 0.5, 1.0, 1.0]);
    (f.tolerance, f.sample, f.opacity) = (40.0, Some(Sample::Merged), 0.5);
    h.apply(Command::Fill(f)).map_err(e)?;
    lines.push(format!("fill: {} tiles", tiles(&h, st)));
    // a gradient over the sky, multiplied
    let st = h.document().stamp();
    let stops = vec![(0.0, [1.0, 0.75, 0.5, 1.0]), (0.5, [1.0, 1.0, 1.0, 1.0]), (1.0, [0.5, 0.75, 1.0, 1.0])];
    let mut g = Gradient::new(LayerId::from_u64(1), GradientKind::Linear, [0.0, 0.0], [160.0, 50.0], stops);
    (g.spread, g.blend, g.opacity) = (Spread::Reflect, BlendMode::Multiply, 0.75);
    h.apply(Command::Gradient(g)).map_err(e)?;
    lines.push(format!("gradient: {} tiles", tiles(&h, st)));
    // shapes
    let st = h.document().stamp();
    let mut rect = Shape::new(paint, ShapeKind::Rect { x: 40.5, y: 30.0, w: 60.0, h: 40.0 });
    (rect.fill, rect.stroke, rect.line) =
        (Some([1.0, 1.0, 0.5, 0.75]), Some([0.25, 0.125, 0.0, 1.0]), LineStyle::new(4.0));
    let mut ellipse = Shape::new(paint, ShapeKind::Ellipse { x: 200.0, y: 120.0, w: 70.0, h: 36.0 });
    (ellipse.fill, ellipse.antialias) = (Some([0.5, 0.0, 0.5, 1.0]), false);
    let mut poly = Shape::new(paint, ShapeKind::Polygon(vec![[120.0, 150.0], [180.0, 110.0], [150.0, 175.0]]));
    let mut l = LineStyle::new(6.0);
    l.join = Join::Round;
    (poly.stroke, poly.line) = (Some([0.0, 0.5, 0.25, 1.0]), l);
    let mut line = Shape::new(paint, ShapeKind::Line(vec![[60.0, 170.0], [100.0, 140.0], [130.0, 165.0]]));
    let mut l = LineStyle::new(5.0);
    (l.cap, l.join) = (Cap::Round, Join::Bevel);
    (line.stroke, line.line) = (Some([1.0, 0.25, 0.25, 1.0]), l);
    for s in [rect, ellipse, poly, line] {
        h.apply(Command::Shape(s)).map_err(e)?;
    }
    lines.push(format!("shapes: {} tiles", tiles(&h, st)));
    save(&dir.join("painted.png"), &h.document().flatten(&o).map_err(e)?)?;
    let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
    lines.push(format!("steps: {}", names.join(", ")));
    let script = h.take_script().ok_or("not recording")?;
    let path = dir.join("session.json");
    script.save(&path, &Default::default()).map_err(|e| e.to_string())?;
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
    let hashed = if script.has_hashes() { "with hashes" } else { "without hashes" };
    lines.push(format!("session.json: {size} bytes, {} entries, {hashed}", script.len()));
    let back = Script::load(&path, &Default::default()).map_err(|e| e.to_string())?;
    let mut played = doc.clone();
    back.play_document(&mut played, &Default::default()).map_err(|e| e.to_string())?;
    let same = if played == *h.document() { "the same" } else { "another" };
    lines.push(format!("played back: {same} document"));
    Ok(())
}

/// The canvas's size and what the newest step keeps.
fn canvas_line(what: &str, h: &History) -> String {
    let d = h.document();
    let bytes = h.steps().last().map_or(0, |s| s.bytes);
    format!("{what}: {}x{}, {bytes} bytes kept", d.width(), d.height())
}

fn geometry(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("geometry");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let o = RenderOptions { threads, ..Default::default() };
    let mut h = History::new(doc.clone(), Default::default());
    h.set_threads(threads);
    h.record_hashed();
    h.select(SelectOp::Ellipse { x: 60.0, y: 20.0, w: 160.0, h: 120.5, antialias: true }, Combine::Replace)
        .map_err(e)?;
    let b = h.document().selection_bounds().ok_or("nothing selected")?;
    lines.push(format!("selection bounds: {}x{} at {},{}", b.w, b.h, b.x, b.y));
    // a margin around the canvas, then the selection's bounds with what is outside dropped
    h.crop(Rect { x: -10, y: -6, w: W as i32 + 20, h: H as i32 + 12 }, false).map_err(e)?;
    lines.push(canvas_line("crop with a margin", &h));
    h.crop_to_selection(true).map_err(e)?;
    lines.push(canvas_line("crop to the selection", &h));
    let (w, ht) = (h.document().width(), h.document().height());
    h.canvas_size(w + 40, ht + 20, Anchor::BottomRight, false).map_err(e)?;
    lines.push(canvas_line("canvas size", &h));
    h.orient(Orientation::Rotate90).map_err(e)?;
    lines.push(canvas_line("rotate 90", &h));
    h.orient(Orientation::MirrorHorizontal).map_err(e)?;
    lines.push(canvas_line("flip horizontal", &h));
    h.rotate(15.0, &Resampling::with(Sampler::Bilinear)).map_err(e)?;
    lines.push(canvas_line("rotate 15", &h));
    h.image_size(150, 160, &Resampling::default()).map_err(e)?;
    lines.push(canvas_line("image size", &h));
    save(&dir.join("turned.png"), &h.document().flatten(&o).map_err(e)?)?;
    let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
    lines.push(format!("steps: {}", names.join(", ")));
    for _ in 0..3 {
        h.undo().map_err(e)?;
    }
    h.redo().map_err(e)?;
    let d = h.document();
    lines.push(format!("undone three times, redone once: {}x{}", d.width(), d.height()));
    save(&dir.join("redone.png"), &d.flatten(&o).map_err(e)?)?;
    let script = h.take_script().ok_or("not recording")?;
    let path = dir.join("session.json");
    script.save(&path, &Default::default()).map_err(|e| e.to_string())?;
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
    lines.push(format!("session.json: {size} bytes, {} entries", script.len()));
    let back = Script::load(&path, &Default::default()).map_err(|e| e.to_string())?;
    let mut played = doc.clone();
    back.play_document(&mut played, &Default::default()).map_err(|e| e.to_string())?;
    let same = if played == *h.document() { "the same" } else { "another" };
    lines.push(format!("played back: {same} document"));
    Ok(())
}

/// What a layer's parts show, as a line.
fn shows(what: &str, h: &History, id: LayerId, parts: Parts) -> Result<String, String> {
    Ok(match h.document().content_bounds(id, parts).map_err(|e| e.to_string())? {
        Some(b) => format!("{what}: shows {}x{} at {},{}", b.w, b.h, b.x, b.y),
        None => format!("{what}: shows nothing"),
    })
}

/// The selection's bounds, as a line.
fn selected(what: &str, h: &History) -> String {
    match h.document().selection_bounds() {
        Some(b) => format!("{what}: selection {}x{} at {},{}", b.w, b.h, b.x, b.y),
        None => format!("{what}: nothing selected"),
    }
}

/// Layer transforms (2d2): layers moved, turned, flipped and transformed, the selection's contents moved and
/// transformed, the selection itself, undone and redone, played back.
fn transforms(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("transforms");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let o = RenderOptions { threads, ..Default::default() };
    let mut h = History::new(doc.clone(), Default::default());
    h.set_threads(threads);
    h.record_hashed();
    let id = LayerId::from_u64;
    let (sky, sun, stripes, hills, far, near) = (id(1), id(2), id(3), id(4), id(5), id(6));
    let both = Parts::Both;
    h.translate(sun, -40, 25, both).map_err(e)?;
    lines.push(shows("move the sun", &h, sun, both)?);
    h.translate(stripes, -40, 25, both).map_err(e)?;
    lines.push(shows("move the stripes with it", &h, stripes, both)?);
    h.orient_layer(stripes, Orientation::Rotate90, both).map_err(e)?;
    lines.push(shows("turn the stripes", &h, stripes, both)?);
    h.orient_layer(hills, Orientation::MirrorHorizontal, both).map_err(e)?;
    lines.push(shows("flip the hills", &h, hills, both)?);
    h.translate(far, 40, 0, Parts::Mask).map_err(e)?;
    lines.push(shows("move the far hill's mask", &h, far, Parts::Mask)?);
    let q = |r: [f64; 4], to: [[f64; 2]; 4]| Projective::quad(r, to).map_err(e);
    let tilt = q([0.0, 0.0, 320.0, 200.0], [[16.0, -8.0], [336.0, 8.0], [320.0, 216.0], [0.0, 200.0]])?;
    h.transform(sky, &tilt, &Resampling::with(Sampler::Bilinear), both).map_err(e)?;
    lines.push(shows("tilt the sky", &h, sky, both)?);
    let keystone = q([0.0, 140.0, 320.0, 60.0], [[40.0, 140.0], [280.0, 140.0], [320.0, 200.0], [0.0, 200.0]])?;
    h.transform(near, &keystone, &Resampling::default(), both).map_err(e)?;
    lines.push(shows("near hill in perspective", &h, near, both)?);
    h.select(SelectOp::Rect { x: 20.0, y: 20.0, w: 80.0, h: 50.0, antialias: false }, Combine::Replace).map_err(e)?;
    h.move_selected(sky, false, 30, 10).map_err(e)?;
    lines.push(selected("move a part of the sky", &h));
    let squeeze = q([50.0, 30.0, 80.0, 50.0], [[60.0, 30.0], [120.0, 35.0], [130.0, 80.0], [50.0, 80.0]])?;
    h.transform_selected(sky, false, &squeeze, &Resampling::default()).map_err(e)?;
    lines.push(selected("squeeze it", &h));
    h.select(SelectOp::Translate { dx: -10, dy: 5 }, Combine::Replace).map_err(e)?;
    lines.push(selected("move the selection", &h));
    let grow = Projective::from(Affine { a: 1.5, b: 0.0, c: 0.0, d: 0.0, e: 1.5, f: 0.0 });
    h.select(SelectOp::Transform { map: grow, nearest: true }, Combine::Replace).map_err(e)?;
    lines.push(selected("scale the selection", &h));
    save(&dir.join("transformed.png"), &h.document().flatten(&o).map_err(e)?)?;
    let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
    lines.push(format!("steps: {}", names.join(", ")));
    let kept: Vec<String> = h.steps().iter().map(|s| s.bytes.to_string()).collect();
    lines.push(format!("kept: {}", kept.join(", ")));
    for _ in 0..3 {
        h.undo().map_err(e)?;
    }
    h.redo().map_err(e)?;
    lines.push(format!("undone three times, redone once: {} to undo", h.undo_count()));
    save(&dir.join("redone.png"), &h.document().flatten(&o).map_err(e)?)?;
    let script = h.take_script().ok_or("not recording")?;
    let path = dir.join("session.json");
    script.save(&path, &Default::default()).map_err(|e| e.to_string())?;
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
    lines.push(format!("session.json: {size} bytes, {} entries", script.len()));
    let back = Script::load(&path, &Default::default()).map_err(|e| e.to_string())?;
    let mut played = doc.clone();
    back.play_document(&mut played, &Default::default()).map_err(|e| e.to_string())?;
    let same = if played == *h.document() { "the same" } else { "another" };
    lines.push(format!("played back: {same} document"));
    Ok(())
}

/// The lines and carets of a text layer, as a line.
fn laid_out(what: &str, h: &History, id: LayerId) -> Result<String, String> {
    let Some(Content::Text(t)) = h.document().layer(id).map(|l| &l.content) else {
        return Err(format!("{what}: not a text layer"));
    };
    let l = t.layout().map_err(|e| e.to_string())?;
    // a caret at each grapheme cluster boundary of each line, its line break left out
    let text = l.layout.text();
    let carets: usize = l
        .layout
        .lines()
        .iter()
        .map(|n| {
            let mut r = n.range.clone();
            if n.end == LineEnd::Break {
                r.end = brightkiln::unicode::prev_grapheme_boundary(text, r.end);
            }
            brightkiln::unicode::graphemes(&text[r]).count() + 1
        })
        .sum();
    Ok(format!("{what}: {} lines, {carets} carets", l.layout.lines().len()))
}

/// Text layers (2d3): a title and a note added, edited, moved, flipped and turned with the canvas, one rasterized,
/// undone and redone, saved as a version 5 `.bkimage`, played back.
fn texts(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("text");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let o = RenderOptions { threads, ..Default::default() };
    let mut h = History::new(doc.clone(), Default::default());
    h.set_threads(threads);
    h.record_hashed();
    let both = Parts::Both;
    let mut title = TextLayer::new("brightkiln\neditor lab");
    title.set_size(28.0);
    title.set_color([1.0, 0.95, 0.8, 1.0]);
    title.align = TextAlign::Centre;
    title.placement = Affine::translate(160.0, 12.0);
    let t = h.push(Layer::text("title", title)).map_err(e)?;
    lines.push(shows("add a title", &h, t, both)?);
    let mut note = TextLayer::new("Hills at dusk");
    note.set_size(14.0);
    note.set_color([0.1, 0.1, 0.2, 0.85]);
    note.align = TextAlign::Right;
    note.placement = Affine { a: 1.0, b: -0.125, c: 300.0, d: 0.0625, e: 1.0, f: 160.0 };
    let n = h.push(Layer::text("note", note)).map_err(e)?;
    lines.push(shows("add a note, skewed", &h, n, both)?);
    h.edit(t, |l| {
        if let Content::Text(t) = &mut l.content {
            t.set_plain_text("brightkiln\nimage editor");
            t.set_line_spacing(1.25);
        }
    })
    .map_err(e)?;
    lines.push(laid_out("edit the title", &h, t)?);
    h.translate(n, -6, 4, both).map_err(e)?;
    lines.push(shows("move the note", &h, n, both)?);
    h.orient_layer(t, Orientation::MirrorHorizontal, both).map_err(e)?;
    lines.push(shows("flip the title", &h, t, both)?);
    h.orient(Orientation::Rotate90).map_err(e)?;
    lines.push(canvas_line("turn the canvas", &h));
    h.rasterize(n).map_err(e)?;
    lines.push(format!("rasterize the note: {}", kind(h.document().layer(n).ok_or("no note")?)));
    save(&dir.join("text.png"), &h.document().flatten(&o).map_err(e)?)?;
    let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
    lines.push(format!("steps: {}", names.join(", ")));
    for _ in 0..2 {
        h.undo().map_err(e)?;
    }
    h.redo().map_err(e)?;
    lines.push(format!("undone twice, redone once: {} to undo", h.undo_count()));
    let file = h.document().to_bkimage(&SaveOptions { threads, ..Default::default() }).map_err(e)?;
    fs::write(dir.join("text.bkimage"), &file).map_err(|e| e.to_string())?;
    let version = u16::from_le_bytes([file[20], file[21]]);
    let back = doc::load(&file, &Default::default()).map_err(e)?.document;
    let same = if back == *h.document() { "the same" } else { "another" };
    lines.push(format!("text.bkimage: version {version}, reads back as {same} document"));
    let script = h.take_script().ok_or("not recording")?;
    let path = dir.join("session.json");
    script.save(&path, &Default::default()).map_err(|e| e.to_string())?;
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
    lines.push(format!("session.json: {size} bytes, {} entries", script.len()));
    let back = Script::load(&path, &Default::default()).map_err(|e| e.to_string())?;
    let mut played = doc.clone();
    back.play_document(&mut played, &Default::default()).map_err(|e| e.to_string())?;
    let same = if played == *h.document() { "the same" } else { "another" };
    lines.push(format!("played back: {same} document"));
    Ok(())
}

/// Filters (2e): the sky blurred, a mask smoothed and the sun sharpened inside a soft selection, a preview replaced
/// by a newer one and applied, undone and redone, played back.
fn filters(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("filters");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let o = RenderOptions { threads, ..Default::default() };
    let mut h = History::new(doc.clone(), Default::default());
    h.set_threads(threads);
    h.record_hashed();
    let id = LayerId::from_u64;
    let (sky, sun, far, near) = (id(1), id(2), id(5), id(6));
    h.select(SelectOp::Ellipse { x: 40.0, y: 30.0, w: 240.0, h: 140.0, antialias: true }, Combine::Replace)
        .map_err(e)?;
    h.select(SelectOp::Feather(6.0), Combine::Replace).map_err(e)?;
    lines.push(selected("select a soft ellipse", &h));
    let tiles =
        |what: &str, h: &History, since: u64| format!("{what}: {} tiles", h.document().changed_since(since).len());
    let st = h.document().stamp();
    h.filter(Filter::step(sky, Step::GaussianBlur(GaussianBlur::new(4.0)))).map_err(e)?;
    lines.push(tiles("blur the sky", &h, st));
    let st = h.document().stamp();
    let mut smooth = Filter::step(far, Step::Median(Median { radius: 3, ..Median::default() }));
    smooth.mask = true;
    h.filter(smooth).map_err(e)?;
    lines.push(tiles("smooth the far hill's mask", &h, st));
    let st = h.document().stamp();
    let sharpen = Step::UnsharpMask(UnsharpMask { amount: 1.0, sigma: 1.5, ..UnsharpMask::default() });
    let brighten = Step::BrightnessContrast(BrightnessContrast { contrast: 0.15, ..BrightnessContrast::default() });
    h.filter(Filter::new(sun, Pipeline { steps: vec![sharpen, brighten], ..Pipeline::default() })).map_err(e)?;
    lines.push(tiles("sharpen and brighten the sun", &h, st));
    let first =
        h.preview(Filter::step(near, Step::Median(Median { radius: 6, ..Median::default() })), None).map_err(e)?;
    let view = Rect { x: 0, y: 100, w: 320, h: 100 };
    let p = h.preview(Filter::step(near, Step::GaussianBlur(GaussianBlur::new(2.5))), Some(view)).map_err(e)?;
    drop(first);
    lines.push("preview the near hill's median, then a blur instead".to_string());
    if p.wait() != PreviewState::Done {
        return Err(format!("the preview did not finish: {:?}", p.error()));
    }
    let (done, total) = p.progress();
    lines.push(format!("preview: done, {done} of {total} tiles"));
    save(&dir.join("preview.png"), &p.document(h.document()).map_err(e)?.render(view, &o).map_err(e)?)?;
    let st = h.document().stamp();
    h.apply_preview(&p).map_err(e)?;
    lines.push(tiles("apply the preview", &h, st));
    save(&dir.join("filtered.png"), &h.document().flatten(&o).map_err(e)?)?;
    let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
    lines.push(format!("steps: {}", names.join(", ")));
    for _ in 0..2 {
        h.undo().map_err(e)?;
    }
    h.redo().map_err(e)?;
    lines.push(format!("undone twice, redone once: {} to undo", h.undo_count()));
    let script = h.take_script().ok_or("not recording")?;
    let path = dir.join("session.json");
    script.save(&path, &Default::default()).map_err(|e| e.to_string())?;
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
    lines.push(format!("session.json: {size} bytes, {} entries", script.len()));
    let back = Script::load(&path, &Default::default()).map_err(|e| e.to_string())?;
    let mut played = doc.clone();
    back.play_document(&mut played, &Default::default()).map_err(|e| e.to_string())?;
    let same = if played == *h.document() { "the same" } else { "another" };
    lines.push(format!("played back: {same} document"));
    Ok(())
}

/// The canvas view (3a): headless renders at several zooms, a device scale of 2, the ants at two phases, grids,
/// bounds and guides, and a document change redrawing only its chunks.
fn canvas_view(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    use brightkiln::imaging::doc::{Grid, Guide, Outline};
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("view");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut h = History::new(doc.clone(), Default::default());
    h.set_threads(threads);
    h.select(SelectOp::Ellipse { x: 60.0, y: 40.0, w: 200.0, h: 120.0, antialias: true }, Combine::Replace)
        .map_err(e)?;
    let mut v = View::new(240, 160, 1.0).map_err(e)?;
    v.set_cache(h.render_cache().clone());
    v.set_threads(threads);
    v.fit(h.document());
    let (ox, oy) = v.origin();
    lines.push(format!("view: fitted at {:.4}, origin {ox} {oy}", v.zoom()));
    for (name, z) in [("33", 1.0 / 3.0), ("50", 0.5), ("100", 1.0), ("200", 2.0), ("800", 8.0)] {
        v.set_zoom(z, Some((60.0, 40.0))).map_err(e)?;
        save(&dir.join(format!("zoom_{name}.png")), &v.render(h.document()).map_err(e)?)?;
        let (ox, oy) = v.origin();
        lines.push(format!("view: zoom {:.4}, origin {ox} {oy}", v.zoom()));
    }
    let (cx, cy) = v.pixel_at(120, 80);
    lines.push(format!("view: the centre shows canvas pixel {cx} {cy}"));
    let mut hi = View::new(480, 320, 2.0).map_err(e)?;
    hi.set_cache(h.render_cache().clone());
    hi.set_threads(threads);
    hi.set_zoom(2.0, Some((60.0, 40.0))).map_err(e)?;
    let r = hi.render(h.document()).map_err(e)?;
    lines.push(format!("view: scale 2, {}x{} pixels", r.width(), r.height()));
    save(&dir.join("retina_200.png"), &r)?;
    v.fit(h.document());
    for phase in [0u8, 3] {
        v.set_ants_phase(phase);
        save(&dir.join(format!("ants_{phase}.png")), &v.render(h.document()).map_err(e)?)?;
    }
    let mut s = ViewSettings::default();
    s.grid = Some(Grid::new(32.0, 4));
    s.bounds = Some(LayerId::from_u64(2));
    s.outline = Outline::Static([255, 64, 0]);
    v.set_settings(s).map_err(e)?;
    h.set_guides(vec![Guide::Vertical(160.0), Guide::Horizontal(100.5)]).map_err(e)?;
    save(&dir.join("overlays.png"), &v.render(h.document()).map_err(e)?)?;
    let (_, all) = v.progress();
    h.edit(LayerId::from_u64(3), |l| l.visible = false).map_err(e)?;
    v.update(h.document());
    v.wait();
    let (done, _) = v.progress();
    lines.push(format!("view: hiding the stripes redrew {done} of {all} chunks"));
    save(&dir.join("changed.png"), &v.render(h.document()).map_err(e)?)?;
    let n = Renderer::level_count(h.document());
    let (lw, lh) = Renderer::level_size(h.document(), 2).ok_or("no level 2")?;
    lines.push(format!("pyramid: {n} levels, level 2 is {lw}x{lh}"));
    let mut r = Renderer::with_cache(h.render_cache().clone());
    let o = RenderOptions { threads, ..Default::default() };
    let level = r.render_level(h.document(), 2, Rect { x: 0, y: 0, w: lw as i32, h: lh as i32 }, &o).map_err(e)?;
    save(&dir.join("level_2.png"), &level)
}

/// Colour (4a), in OUT_FOLDER/color: the working profile, the document converted to Display P3 (`p3.png`) and drawn
/// in linear light (`linear.png`, saved as a version 3 `linear.bkimage`), a view of it through an sRGB display
/// (`display_srgb.png`) and a swatch's colour there, the document exported to sRGB with the profile embedded
/// (`export_srgb.png`, its profile read back), and a profile of its own (`gamma18.icc`, its header).
fn editor_color(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    use brightkiln::imaging::color::{Curve, Primaries, Profile, ProfileInfo};
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("color");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let o = RenderOptions { threads, ..Default::default() };
    let px = |r: &Raster| -> Vec<u8> {
        let b = r.to_bytes();
        let i = (164 * W as usize + 308) * 4;
        b[i..i + 4].to_vec()
    };
    let mut h = History::new(doc.clone(), Default::default());
    h.set_threads(threads);
    lines.push(format!("color: working profile {}", h.document().profile().map_err(e)?.name()));
    h.convert_profile(&Profile::display_p3()).map_err(e)?;
    let flat = h.document().flatten(&o).map_err(e)?;
    let name = h.document().profile().map_err(e)?.name().to_string();
    lines.push(format!("color: converted to {name}, pixel 308 164 is {:?}", px(&flat)));
    save(&dir.join("p3.png"), &flat)?;
    h.set_linear_light(true).map_err(e)?;
    let lin = h.document().flatten(&o).map_err(e)?;
    lines.push(format!("color: in linear light, pixel 308 164 is {:?}", px(&lin)));
    save(&dir.join("linear.png"), &lin)?;
    let file = h.document().to_bkimage(&SaveOptions { threads, ..Default::default() }).map_err(e)?;
    lines.push(format!("color: linear.bkimage is version {}", u16::from_le_bytes([file[20], file[21]])));
    fs::write(dir.join("linear.bkimage"), &file).map_err(|e| format!("linear.bkimage: {e}"))?;
    let mut v = View::new(240, 160, 1.0).map_err(e)?;
    v.set_threads(threads);
    v.fit(h.document());
    v.set_display_profile(Some(Profile::srgb()));
    save(&dir.join("display_srgb.png"), &v.render(h.document()).map_err(e)?)?;
    let c = v.display_color(h.document(), [234, 51, 35, 255]);
    lines.push(format!("color: P3 234 51 35 shows as {:?} on an sRGB display", c));
    let eo = ExportOptions { threads, profile: Some(Profile::srgb()), ..Default::default() };
    let png = h.document().export(&eo).map_err(e)?;
    fs::write(dir.join("export_srgb.png"), &png).map_err(|e| format!("export_srgb.png: {e}"))?;
    let back = imaging::decode(&png, &Default::default()).map_err(e)?;
    let embedded = back.meta.icc.as_ref().map_or("none".to_string(), |p| p.name.clone());
    lines.push(format!("color: export_srgb.png embeds \"{embedded}\""));
    let g18 = Profile::rgb(&Primaries::SRGB, Curve::Gamma(1.8), "sRGB primaries, gamma 1.8").map_err(e)?;
    fs::write(dir.join("gamma18.icc"), g18.icc()).map_err(|e| format!("gamma18.icc: {e}"))?;
    let i = ProfileInfo::read(g18.icc()).map_err(e)?;
    lines.push(format!(
        "color: gamma18.icc, version {}.{}, {} {}, {} bytes",
        i.version.0,
        i.version.1,
        i.class,
        i.space.trim_end(),
        g18.icc().len()
    ));
    Ok(())
}

/// The browser's pictures: name, size and a seed for the formula (integer arithmetic, the same bytes everywhere).
const BROWSER_PICTURES: [(&str, u32, u32, i32); 4] =
    [("a.png", 96, 64, 3), ("b.png", 48, 48, 5), ("c.png", 160, 90, 0), ("d.png", 80, 100, 11)];

/// The dates given to the browser's files: 2026-01-01 00:00 UTC, a day apart.
const BROWSER_DATE: u64 = 1_767_225_600;

fn browser_pixel(s: i32) -> impl Fn(i32, i32) -> [u8; 4] {
    move |x, y| [((x * x + y * s) % 256) as u8, ((x * s + y * y) % 256) as u8, (((x ^ y) * s) % 256) as u8, 255]
}

/// Sets the current folder and puts the old one back when dropped (on errors too).
struct InFolder(std::path::PathBuf);

impl InFolder {
    fn enter(dir: &Path) -> Result<InFolder, String> {
        let old = std::env::current_dir().map_err(|e| format!("the current folder: {e}"))?;
        std::env::set_current_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(InFolder(old))
    }
}

impl Drop for InFolder {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.0);
    }
}

/// The image browser (4b), in OUT_FOLDER/browser, which this section works in (as the current folder, given back
/// at the end) so that every path it uses or prints is relative to it: pictures and a folder made in `pictures/`
/// with fixed dates, listed and sorted by name, size and dimensions (from file details on worker threads),
/// thumbnails made twice through a disk cache in `cache/` (decoded, then found on disk; the cache's file names are
/// the MD5 of the relative path, a 0 byte and the bucket), and a save dialog driven headless: `b` typed over the
/// offered name, which gives an existing `b.png`, the replace question answered Yes, the path and format printed.
fn editor_browser(out: &Path, lines: &mut Vec<String>) -> Result<(), String> {
    use brightkiln::actions::Mods;
    use brightkiln::imaging::browse::{
        bucket, DiskCache, EntryKind, FileDialog, FileDialogOptions, FileDialogResult, Infos, ListOptions, Listing,
        Priority, SortKey, Stamp, Thumbnailer, ThumbnailerOptions,
    };
    use brightkiln::imaging::doc::SaveFormat;
    use brightkiln::keys::BK_K_RETURN;
    use brightkiln::ui::{Platform, Ui};
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant, SystemTime};
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("browser");
    fs::create_dir_all(dir.join("pictures/old")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let _here = InFolder::enter(&dir)?;
    // the thumbnails' cache, emptied first (a run into the same folder again starts afresh)
    let cache = DiskCache::new("cache", 1 << 20).map_err(e)?;
    cache.clear();
    let date = |i: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(BROWSER_DATE + 86_400 * i);
    for (i, &(name, w, h, s)) in BROWSER_PICTURES.iter().enumerate() {
        let p = Path::new("pictures").join(name);
        save(&p, &picture(w, h, browser_pixel(s)))?;
        let f = fs::File::options().write(true).open(&p).map_err(|e| format!("{name}: {e}"))?;
        f.set_modified(date(i as u64)).map_err(|e| format!("{name}: {e}"))?;
    }
    let mut list = Listing::read("pictures", &ListOptions::default()).map_err(e)?;
    let shown = |list: &Listing| -> String {
        let names: Vec<String> = list
            .entries()
            .iter()
            .map(|en| if en.kind == EntryKind::Folder { format!("{}/", en.display_name()) } else { en.display_name() })
            .collect();
        names.join(", ")
    };
    lines.push(format!("browser: by name: {}", shown(&list)));
    list.set_sort(SortKey::Size.ascending(), |_| None);
    let bytes: Vec<String> =
        list.entries().iter().filter(|en| en.kind != EntryKind::Folder).map(|en| en.size.to_string()).collect();
    lines.push(format!("browser: by size: {} ({} bytes)", shown(&list), bytes.join(", ")));
    // the dimensions come from each file's details, read on worker threads
    let infos = Infos::new(2, Default::default()).map_err(e)?;
    let files: Vec<_> = list.entries().iter().filter(|en| en.kind != EntryKind::Folder).map(|en| en.key).collect();
    for &k in &files {
        infos.request(k, list.path_of(k).ok_or("a listed file has no path")?, Priority::Visible);
    }
    let mut dims = BTreeMap::new();
    let end = Instant::now() + Duration::from_secs(30);
    while dims.len() < files.len() && Instant::now() < end {
        infos.wait(Duration::from_millis(50));
        for (k, r) in infos.poll() {
            dims.insert(k, r.map_err(e)?.size());
        }
    }
    list.set_sort(SortKey::Dimensions.ascending(), |k| dims.get(&k).copied());
    let sizes: Vec<String> =
        list.entries().iter().filter_map(|en| dims.get(&en.key).map(|(w, h)| format!("{w}x{h}"))).collect();
    lines.push(format!("browser: by dimensions: {} ({})", shown(&list), sizes.join(", ")));
    // thumbnails through a disk cache, twice: each pass with a thumbnailer of its own (an empty memory cache)
    for pass in ["first", "second"] {
        let t = Thumbnailer::new(ThumbnailerOptions {
            threads: 2,
            disk: Some("cache".into()),
            disk_min_file: 0,
            ..Default::default()
        })
        .map_err(e)?;
        for &k in &files {
            let en = list.entry(k).ok_or("a listed file is gone")?;
            t.request(k, list.path_of(k).ok_or("no path")?, Stamp::of(en), 64, Priority::Visible);
        }
        let mut got = BTreeMap::new();
        let end = Instant::now() + Duration::from_secs(30);
        while got.len() < files.len() && Instant::now() < end {
            t.wait(Duration::from_millis(50));
            for (k, r) in t.poll() {
                let th = r.map_err(e)?;
                let name = list.entry(k).ok_or("no entry")?.display_name();
                got.insert(name, format!("{:?}", th.source).to_lowercase());
            }
        }
        let says: Vec<String> = got.iter().map(|(n, s)| format!("{n} {s}")).collect();
        lines.push(format!("browser: thumbnails, {pass} pass: {}", says.join(", ")));
    }
    let mut cached: Vec<String> = fs::read_dir("cache")
        .map_err(|e| format!("cache: {e}"))?
        .filter_map(|d| d.ok().map(|d| d.file_name().to_string_lossy().into_owned()))
        .collect();
    cached.sort();
    // each file is named by the MD5 of the picture's path as given, a 0 byte and the bucket (64 asked: 128)
    let mut whose = BTreeMap::new();
    for &k in &files {
        let p = list.path_of(k).ok_or("no path")?;
        let f = cache.file_for(&p, bucket(64));
        whose.insert(f.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()), p);
    }
    lines.push(format!("browser: cache: {} files", cached.len()));
    for c in &cached {
        let p = whose.get(c).map_or("?".into(), |p| p.to_string_lossy().replace('\\', "/"));
        lines.push(format!("browser:   {c} {p} {}", bucket(64)));
    }
    // a save dialog: the name typed over an existing file, the replace question answered Yes (Enter)
    let here = fs::canonicalize(".").map_err(|e| format!("the browser folder: {e}"))?;
    let mut ui = Ui::new(1000, 680);
    ui.set_platform(Platform::Other);
    let mut o = FileDialogOptions::save("Untitled");
    o.formats = SaveFormat::all().into_iter().filter(|f| ["PNG", "JPEG"].contains(&f.name())).collect();
    o.browser.folder = Some(here.join("pictures"));
    o.browser.watch_interval = Duration::ZERO;
    o.browser.system_places = Some(Vec::new());
    let u = |e: brightkiln::ui::UiError| e.to_string();
    let mut d = FileDialog::new(&mut ui, o).map_err(u)?;
    d.open(&mut ui).map_err(u)?;
    let pump = |ui: &mut Ui, d: &mut FileDialog| -> Option<FileDialogResult> {
        let (mut got, mut quiet) = (None, 0);
        let end = Instant::now() + Duration::from_secs(20);
        while quiet < 3 && Instant::now() < end {
            ui.layout();
            while let Some(ev) = ui.poll() {
                got = d.handle(ui, &ev).or(got);
            }
            quiet = if d.update(ui) || d.busy() { 0 } else { quiet + 1 };
            std::thread::sleep(Duration::from_millis(5));
        }
        got
    };
    pump(&mut ui, &mut d);
    let name = d.parts().name.ok_or("the save dialog has no name field")?;
    lines.push(format!("browser: save dialog offers \"{}\"", ui.text(name).unwrap_or("")));
    ui.type_text("b");
    ui.key(BK_K_RETURN, true, Mods::NONE);
    ui.key(BK_K_RETURN, false, Mods::NONE);
    if pump(&mut ui, &mut d).is_some() || d.confirm_dialog().is_none() {
        return Err("the save dialog did not ask before replacing b.png".into());
    }
    lines.push(format!("browser: \"{}\" exists: asked to replace it", ui.text(name).unwrap_or("")));
    ui.key(BK_K_RETURN, true, Mods::NONE);
    ui.key(BK_K_RETURN, false, Mods::NONE);
    match pump(&mut ui, &mut d) {
        Some(FileDialogResult::Saved { path, format }) => {
            let rel = path.strip_prefix(&here).map_err(|_| format!("{} is outside the folder", path.display()))?;
            let text = format.to_text().map_err(|e| e.to_string())?;
            lines.push(format!("browser: saved {} as {text}", rel.to_string_lossy().replace('\\', "/")));
        }
        other => return Err(format!("the save dialog gave {other:?}")),
    }
    Ok(())
}

/// The editor's UI (3b): a menu bar, a submenu, a context menu on the canvas viewport and shortcuts, driven by keys
/// and the pointer headless; the events, the shortcuts text and three drawn frames.
fn editor_ui(out: &Path, lines: &mut Vec<String>) -> Result<(), String> {
    use brightkiln::actions::Mods;
    use brightkiln::keys::{BK_K_B, BK_K_DOWN, BK_K_ESCAPE, BK_K_QUOTE, BK_K_RETURN, BK_K_RIGHT, BK_K_V};
    use brightkiln::ui::{Chord, CommandCheck, Platform, Scope, Size, Ui, UiEventKind};
    use brightkiln::{Color, Surface};
    let dir = out.join("ui");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let u = |e: brightkiln::ui::UiError| e.to_string();
    let mut ui = Ui::new(480, 300);
    ui.set_platform(Platform::Other);
    let col = ui.add_column(ui.root()).map_err(u)?;
    ui.set_size(col, Size::Fill(1.0), Size::Fill(1.0)).map_err(u)?;
    let bar = ui.add_menu_bar(col).map_err(u)?;
    ui.set_size(bar, Size::Fill(1.0), Size::Fit).map_err(u)?;
    let mut paper = Surface::new(32, 32);
    paper.fill(Color::new(70, 96, 88, 255));
    let paper = ui.register_image(&paper).map_err(u)?;
    let canvas = ui.add_viewport(col, paper).map_err(u)?;
    ui.set_size(canvas, Size::Fill(1.0), Size::Fill(1.0)).map_err(u)?;
    ui.set_scope_name(canvas, Some("canvas")).map_err(u)?;
    let mut cmd = |name: &str| ui.add_command(Some(name));
    let open = cmd("file.open").map_err(u)?;
    let save_c = cmd("file.save").map_err(u)?;
    let undo = cmd("edit.undo").map_err(u)?;
    let redo = cmd("edit.redo").map_err(u)?;
    let grid = cmd("view.grid").map_err(u)?;
    let fit = cmd("view.fit").map_err(u)?;
    let actual = cmd("view.actual").map_err(u)?;
    let brush = cmd("tool.brush").map_err(u)?;
    ui.set_command_check(grid, CommandCheck::Check).map_err(u)?;
    ui.set_command_check(fit, CommandCheck::Radio(1)).map_err(u)?;
    ui.set_command_check(actual, CommandCheck::Radio(1)).map_err(u)?;
    ui.set_command_checked(fit, true).map_err(u)?;
    ui.set_command_enabled(redo, false).map_err(u)?;
    for (c, k, scope) in [
        (open, "primary+o", Scope::Global),
        (save_c, "primary+s", Scope::Global),
        (undo, "primary+z", Scope::Global),
        (redo, "primary+shift+z", Scope::Global),
        (grid, "primary+quote", Scope::Global),
        (brush, "b", Scope::Widget(canvas)),
    ] {
        ui.bind_shortcut(c, Chord::parse(k).map_err(|e| e.to_string())?, scope).map_err(u)?;
    }
    let file = ui.add_menu(bar, "&File").map_err(u)?;
    ui.add_menu_item(file, "&Open...", Some(open)).map_err(u)?;
    ui.add_menu_item(file, "&Save", Some(save_c)).map_err(u)?;
    ui.add_menu_separator(file).map_err(u)?;
    let recent = ui.add_menu(file, "&Recent").map_err(u)?;
    ui.add_menu_item(recent, "hills.bkimage", None).map_err(u)?;
    ui.add_menu_item(recent, "sky.bkimage", None).map_err(u)?;
    let edit = ui.add_menu(bar, "&Edit").map_err(u)?;
    ui.add_menu_item(edit, "&Undo", Some(undo)).map_err(u)?;
    ui.add_menu_item(edit, "&Redo", Some(redo)).map_err(u)?;
    let view = ui.add_menu(bar, "&View").map_err(u)?;
    ui.add_menu_item(view, "Show &grid", Some(grid)).map_err(u)?;
    ui.add_menu_separator(view).map_err(u)?;
    let zoom = ui.add_menu(view, "&Zoom").map_err(u)?;
    ui.add_menu_item(zoom, "&Fit", Some(fit)).map_err(u)?;
    ui.add_menu_item(zoom, "&Actual size", Some(actual)).map_err(u)?;
    let context = ui.add_menu(col, "Canvas").map_err(u)?;
    ui.add_menu_item(context, "&Undo", Some(undo)).map_err(u)?;
    let grid_row = ui.add_menu_item(context, "Show &grid", Some(grid)).map_err(u)?;
    ui.set_context_menu(canvas, Some(context)).map_err(u)?;
    lines.push(format!("ui: {} commands, {} menus", ui.command_count(), 5));

    let shot = |ui: &mut Ui, name: &str| -> Result<(), String> {
        let mut s = Surface::new(480, 300);
        s.fill(Color::new(16, 18, 26, 255));
        ui.draw(&mut s);
        save(&dir.join(name), &Raster::from_surface(&s).map_err(|e| e.to_string())?)
    };
    // From the keyboard: Alt+V, Down to Zoom, Right into it, Down to Actual size, then Enter.
    ui.key(BK_K_V, true, Mods::ALT);
    ui.key(BK_K_DOWN, true, Mods::NONE);
    ui.key(BK_K_RIGHT, true, Mods::NONE);
    ui.key(BK_K_DOWN, true, Mods::NONE);
    shot(&mut ui, "view_menu.png")?;
    ui.key(BK_K_RETURN, true, Mods::NONE);
    // Shortcuts: the grid (global), then the brush (only while the canvas has focus).
    ui.key(BK_K_QUOTE, true, Mods::CTRL);
    ui.key(BK_K_B, true, Mods::NONE);
    ui.focus(canvas).map_err(u)?;
    ui.key(BK_K_B, true, Mods::NONE);
    // The pointer: a right click on the canvas, then Show grid in its context menu.
    ui.pointer_button(3, true, 300, 200);
    ui.pointer_button(3, false, 300, 200);
    shot(&mut ui, "context.png")?;
    let r = ui.menu_row_rect(grid_row).ok_or("no grid row")?;
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    ui.pointer_moved(x, y);
    ui.pointer_button(1, true, x, y);
    ui.pointer_button(1, false, x, y);
    // File, by its title; the Recent submenu by hovering its row.
    let t = ui.menu_title_rect(file).ok_or("no File title")?;
    ui.pointer_button(1, true, t.x + 4, t.y + 4);
    ui.pointer_button(1, false, t.x + 4, t.y + 4);
    let r = ui.menu_row_rect(recent).ok_or("no Recent row")?;
    ui.pointer_moved(r.x + 4, r.y + 4);
    shot(&mut ui, "file_menu.png")?;
    ui.key(BK_K_ESCAPE, true, Mods::NONE);
    ui.key(BK_K_ESCAPE, true, Mods::NONE);
    while let Some(ev) = ui.poll() {
        let what = match ev.kind {
            UiEventKind::Command { command } => format!("command {}", ui.command_name(command).unwrap_or("(unnamed)")),
            UiEventKind::MenuOpened => format!("opened {}", ui.text(ev.widget).unwrap_or("")),
            UiEventKind::MenuClosed => format!("closed {}", ui.text(ev.widget).unwrap_or("")),
            other => format!("{other:?}"),
        };
        lines.push(format!("ui: {what} (widget {})", ev.widget.0));
    }
    let checked = |c| ui.command_checked(c).unwrap_or(false);
    lines.push(format!("ui: grid {}, actual size {}, fit {}", checked(grid), checked(actual), checked(fit)));
    let text = ui.shortcuts_text();
    fs::write(dir.join("shortcuts.txt"), &text).map_err(|e| format!("shortcuts.txt: {e}"))?;
    ui.set_shortcuts_text("brightkiln shortcuts 1\nfile.save = f2\n").map_err(|e| e.to_string())?;
    let label = ui.shortcut_label(ui.shortcuts(save_c).map_err(u)?[0].0);
    lines.push(format!("ui: save is now {label}"));
    let bad = ui.set_shortcuts_text("brightkiln shortcuts 1\nfile.open = f2\n").unwrap_err();
    lines.push(format!("ui: refused at line {}: {}", bad.line, bad.message));
    Ok(())
}

/// The editor's dialogs (3b2): a layer's properties in a dialog that holds, a question stacked over it and a message,
/// driven by keys headless; the events and two drawn frames.
fn editor_dialogs(out: &Path, lines: &mut Vec<String>) -> Result<(), String> {
    use brightkiln::actions::Mods;
    use brightkiln::keys::{BK_K_A, BK_K_ESCAPE, BK_K_LEFT, BK_K_RETURN, BK_K_SPACE, BK_K_TAB};
    use brightkiln::ui::{Answer, Buttons, Platform, Ui, UiEventKind};
    use brightkiln::{Color, Surface};
    let dir = out.join("ui");
    let u = |e: brightkiln::ui::UiError| e.to_string();
    let mut ui = Ui::new(480, 300);
    ui.set_platform(Platform::Other);
    let col = ui.add_column(ui.root()).map_err(u)?;
    ui.add_label(col, "Layers: Sun, Hills, Sky").map_err(u)?;
    let props_button = ui.add_button(col, "Layer properties...").map_err(u)?;
    let props = ui.add_dialog("Layer properties").map_err(u)?;
    let body = ui.dialog_body(props).ok_or("no body")?;
    ui.add_label(body, "Name:").map_err(u)?;
    let name = ui.add_text_input(body, "Sun").map_err(u)?;
    let visible = ui.add_checkbox(body, "Visible", true).map_err(u)?;
    ui.add_label(body, "Opacity:").map_err(u)?;
    let opacity = ui.add_slider(body, 0.0, 100.0, 100.0).map_err(u)?;
    let ok = ui.add_dialog_button(props, "OK", 1).map_err(u)?;
    ui.add_dialog_button(props, "Cancel", 0).map_err(u)?;
    ui.set_dialog_default(props, Some(ok)).map_err(u)?;
    ui.set_dialog_cancel(props, Some(0)).map_err(u)?;
    ui.set_dialog_hold(props, true).map_err(u)?;
    lines.push(format!("dialogs: properties {} (body {}), {} dialogs open", props.0, body.0, ui.dialogs().len()));

    let shot = |ui: &mut Ui, name: &str| -> Result<(), String> {
        let mut s = Surface::new(480, 300);
        s.fill(Color::new(16, 18, 26, 255));
        ui.draw(&mut s);
        save(&dir.join(name), &Raster::from_surface(&s).map_err(|e| e.to_string())?)
    };
    let log = |ui: &mut Ui, lines: &mut Vec<String>| {
        while let Some(ev) = ui.poll() {
            let what = match ev.kind {
                UiEventKind::Clicked => "clicked".to_string(),
                UiEventKind::Changed => "changed".to_string(),
                UiEventKind::Submitted => "submitted".to_string(),
                UiEventKind::DialogClosed { result } => format!("dialog_closed {result}"),
                UiEventKind::DialogResponse { result } => format!("dialog_response {result}"),
                other => format!("{other:?}"),
            };
            lines.push(format!("dialogs: {what} (widget {})", ev.widget.0));
        }
    };
    ui.focus(props_button).map_err(u)?;
    ui.open_dialog(props).map_err(u)?;
    lines.push(format!("dialogs: focus on {} inside {}", ui.focused().map_or(0, |w| w.0), props.0));
    // The name replaced, the box unticked, the opacity three steps down; Enter answers OK, which holds.
    ui.key(BK_K_A, true, Mods::CTRL);
    ui.type_text("Morning sun");
    ui.key(BK_K_TAB, true, Mods::NONE);
    ui.key(BK_K_SPACE, true, Mods::NONE);
    ui.key(BK_K_TAB, true, Mods::NONE);
    for _ in 0..3 {
        ui.key(BK_K_LEFT, true, Mods::NONE);
    }
    ui.key(BK_K_RETURN, true, Mods::NONE);
    log(&mut ui, lines);
    let question = ui.question_dialog("Apply", "Apply the changes to Sun?\nThis can be undone.", Buttons::YesNoCancel);
    let question = question.map_err(u)?;
    lines.push(format!("dialogs: {} open, focus on {}", ui.dialogs().len(), ui.focused().map_or(0, |w| w.0)));
    shot(&mut ui, "dialog.png")?;
    ui.key(BK_K_RETURN, true, Mods::NONE); // Yes
    log(&mut ui, lines);
    lines.push(format!("dialogs: question gone {}", !ui.contains(question)));
    ui.close_dialog(props, Answer::Yes.code()).map_err(u)?;
    log(&mut ui, lines);
    let word = |b: bool| if b { "true" } else { "false" };
    let text = format!(
        "Name: {}\nVisible: {}\nOpacity: {:.1}",
        ui.text(name).unwrap_or(""),
        word(ui.checked(visible) == Some(true)),
        ui.value(opacity).unwrap_or(0.0)
    );
    let message = ui.message_dialog("Layer properties", &text).map_err(u)?;
    shot(&mut ui, "message.png")?;
    ui.key(BK_K_ESCAPE, true, Mods::NONE);
    log(&mut ui, lines);
    lines.push(format!(
        "dialogs: message {} closed, focus back on {}, {} open",
        message.0,
        ui.focused().map_or(0, |w| w.0),
        ui.dialogs().len()
    ));
    for l in text.lines() {
        lines.push(format!("dialogs: {l}"));
    }
    Ok(())
}

/// The editor's colours (3b2b): a colour dialog at 16 bits answered from its fields, and a picker at 8 bits used by
/// the pointer; the colours, the recent colours and a drawn frame.
fn editor_colours(out: &Path, lines: &mut Vec<String>) -> Result<(), String> {
    use brightkiln::actions::Mods;
    use brightkiln::keys::{BK_K_A, BK_K_RETURN};
    use brightkiln::ui::{PickerPart, Platform, Size, Ui, UiEventKind};
    use brightkiln::{Color, Surface};
    let dir = out.join("ui");
    let u = |e: brightkiln::ui::UiError| e.to_string();
    let mut ui = Ui::new(520, 420);
    ui.set_platform(Platform::Other);
    let row = ui.add_row(ui.root()).map_err(u)?;
    ui.set_size(row, Size::Fill(1.0), Size::Fill(1.0)).map_err(u)?;
    let picker = ui.add_color_picker(row, [255, 200, 40, 255], 8).map_err(u)?;
    let presets = [Color::new(200, 60, 50, 255), Color::new(60, 160, 90, 255), Color::new(40, 110, 210, 200)];
    ui.set_color_picker_swatches(picker, &presets).map_err(u)?;
    let part = |ui: &Ui, p, which| ui.color_picker_part(p, which).ok_or("no part");
    let codes = |c: [u16; 4]| format!("{} {} {} {}", c[0], c[1], c[2], c[3]);

    // A fill colour at the document's depth: the hex field (taken when the focus moves on), the hue field, then
    // Enter: the hue field takes its text and OK closes the dialog.
    let d = ui.color_dialog("Fill colour", [0, 0, 0, 65535], 16).map_err(u)?;
    let p = ui.dialog_color_picker(d).ok_or("no picker")?;
    for (which, text) in [(PickerPart::Hex, "#3080c0"), (PickerPart::HueField, "200")] {
        let f = part(&ui, p, which)?;
        ui.focus(f).map_err(u)?;
        ui.key(BK_K_A, true, Mods::CTRL);
        ui.type_text(text);
    }
    ui.key(BK_K_RETURN, true, Mods::NONE);
    let fill = ui.color_picker_value(p).ok_or("no colour")?;
    let floats = ui.color_picker_f32(p).ok_or("no colour")?;
    while let Some(ev) = ui.poll() {
        let what = match ev.kind {
            UiEventKind::Changed => "changed".to_string(),
            UiEventKind::Clicked => "clicked".to_string(),
            UiEventKind::DialogClosed { result } => format!("dialog_closed {result}"),
            other => format!("{other:?}"),
        };
        lines.push(format!("colours: {what} (widget {})", ev.widget.0));
    }
    lines.push(format!("colours: fill {} at 16 bits", codes(fill)));
    lines.push(format!("colours: as floats {:.6} {:.6} {:.6} {:.6}", floats[0], floats[1], floats[2], floats[3]));
    lines.push(format!("colours: recent {}", ui.recent_colors_text().trim_end().replace('\n', " ")));
    ui.remove(d).map_err(u)?;
    // The 8-bit picker: a click on its square (the middle), then on the third preset.
    ui.layout();
    let sq = ui.rect(part(&ui, picker, PickerPart::Square)?).ok_or("no square")?;
    let (x, y) = (sq.x + sq.w / 2, sq.y + sq.h / 2);
    ui.pointer_moved(x, y);
    ui.pointer_button(1, true, x, y);
    ui.pointer_button(1, false, x, y);
    lines.push(format!("colours: square {}", codes(ui.color_picker_value(picker).ok_or("no colour")?)));
    let swatch = ui.color_picker_swatch_widgets(picker).ok_or("no swatches")?[2];
    let r = ui.rect(swatch).ok_or("no swatch")?;
    ui.pointer_moved(r.x + 2, r.y + 2);
    ui.pointer_button(1, true, r.x + 2, r.y + 2);
    ui.pointer_button(1, false, r.x + 2, r.y + 2);
    let hex = ui.text(part(&ui, picker, PickerPart::Hex)?).unwrap_or("").to_string();
    lines.push(format!("colours: preset {} ({hex})", codes(ui.color_picker_value(picker).ok_or("no colour")?)));
    let changed = std::iter::from_fn(|| ui.poll()).filter(|e| e.kind == UiEventKind::Changed).count();
    lines.push(format!("colours: {changed} changes, {} images owned", ui.owned_image_count()));
    let mut s = Surface::new(520, 420);
    s.fill(Color::new(16, 18, 26, 255));
    ui.draw(&mut s);
    save(&dir.join("picker.png"), &Raster::from_surface(&s).map_err(|e| e.to_string())?)?;
    Ok(())
}

/// A layer's picture for the browser grid: `48 + 13i % 80` by `36 + 7i % 60`, from integer arithmetic.
fn layer_picture(i: u32) -> brightkiln::Surface {
    let (w, h) = (48 + (i * 13) % 80, 36 + (i * 7) % 60);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            px.extend([((x * 255 / (w - 1)) ^ (i * 29)) as u8, (y * 255 / (h - 1)) as u8, ((i * 41) % 256) as u8, 255]);
        }
    }
    brightkiln::Surface::from_rgba(w, h, px).expect("w x h pixels")
}

/// The browser grid's items: 40 layers, keys their numbers.
struct LayerItems;

impl brightkiln::ui::RowSource for LayerItems {
    fn count(&mut self, _parent: Option<u64>) -> usize {
        40
    }
    fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut brightkiln::ui::ViewRow) {
        if index == 0 {
            row.cell("The sun over the far hills");
        } else {
            row.cell(&format!("Layer {index}"));
        }
    }
}

/// The editor's browser grid (3b3): 40 layer pictures as thumbnails, given late (the even ones first), moved through
/// by keys, a context menu on an item, the byte budget and the grid's end; the events and two drawn frames.
fn editor_thumbs(out: &Path, lines: &mut Vec<String>) -> Result<(), String> {
    use brightkiln::actions::Mods;
    use brightkiln::keys::{BK_K_DOWN, BK_K_END, BK_K_RIGHT};
    use brightkiln::ui::{Platform, Size, Ui, UiEventKind, WidgetId};
    use brightkiln::{Color, Surface};
    let dir = out.join("ui");
    let u = |e: brightkiln::ui::UiError| e.to_string();
    let mut ui = Ui::new(400, 260);
    ui.set_platform(Platform::Other);
    let grid = ui.add_thumbnail_grid(ui.root()).map_err(u)?;
    ui.set_size(grid, Size::Fill(1.0), Size::Fill(1.0)).map_err(u)?;
    ui.set_thumbnail_size(grid, 64.0).map_err(u)?;
    ui.set_view_source(grid, Box::new(LayerItems)).map_err(u)?;
    let mut changed = 0;
    // The keys asked for since the last call (the "changed" events counted).
    let mut drain = |ui: &mut Ui| {
        ui.layout();
        let mut keys = Vec::new();
        while let Some(e) = ui.poll() {
            match e.kind {
                UiEventKind::ThumbnailWanted { key } => keys.push(key),
                UiEventKind::Changed => changed += 1,
                _ => {}
            }
        }
        keys
    };
    let give = |ui: &mut Ui, keys: &[u64]| -> Result<(), String> {
        for &k in keys {
            ui.set_thumbnail(grid, k, &layer_picture(k as u32)).map_err(u)?;
        }
        Ok(())
    };
    let usage = |ui: &Ui, what: &str| {
        let (n, b) = (ui.thumbnail_count(grid).unwrap_or(0), ui.thumbnail_bytes(grid).unwrap_or(0));
        format!("thumbs: {what}: {n} copies, {b} bytes")
    };
    let state = |ui: &mut Ui, what: &str| {
        let sel: Vec<String> = ui.selection(grid).unwrap_or_default().iter().map(|k| k.to_string()).collect();
        format!(
            "thumbs: {what}: cursor {}, selection [{}]",
            ui.view_cursor(grid).map_or(-1, |k| k as i64),
            sel.join(" ")
        )
    };
    let shot = |ui: &mut Ui, name: &str| -> Result<(), String> {
        let mut s = Surface::new(400, 260);
        s.fill(Color::new(16, 18, 26, 255));
        ui.draw(&mut s);
        save(&dir.join(name), &Raster::from_surface(&s).map_err(|e| e.to_string())?)
    };
    let asked = drain(&mut ui);
    let cols = ui.grid_columns(grid).unwrap_or(0);
    lines.push(format!(
        "thumbs: grid {}, {cols} columns, {} asked for, {} to {}",
        grid.0,
        asked.len(),
        asked[0],
        asked[asked.len() - 1]
    ));
    let even: Vec<u64> = asked.iter().copied().filter(|k| k % 2 == 0).collect();
    give(&mut ui, &even)?;
    lines.push(usage(&ui, "the even ones given"));
    let first = ui.thumbnail_image(grid, 0).ok_or("no copy")?;
    let p = ui.image_pixels(first).ok_or("no pixels")?;
    lines.push(format!("thumbs: the first copy {}x{} (image {:#x})", p.width(), p.height(), first.0));
    shot(&mut ui, "thumbs.png")?;
    let odd: Vec<u64> = asked.iter().copied().filter(|k| k % 2 == 1).collect();
    give(&mut ui, &odd)?;
    ui.focus(grid).map_err(u)?;
    for k in [BK_K_RIGHT, BK_K_RIGHT, BK_K_DOWN] {
        ui.key(k, true, Mods::NONE);
    }
    lines.push(state(&mut ui, "right, right, down"));
    ui.key(BK_K_DOWN, true, Mods::SHIFT);
    lines.push(state(&mut ui, "shift+down"));
    let menu = ui.add_menu(ui.root(), "Layer").map_err(u)?;
    ui.add_menu_item(menu, "Show in layers", None).map_err(u)?;
    ui.set_context_menu(grid, Some(menu)).map_err(u)?;
    ui.layout();
    let r = ui.thumbnail_rect(grid, 6).ok_or("item 6 does not show")?;
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    ui.pointer_button(3, true, x, y);
    let open: Vec<WidgetId> = ui.open_menus();
    lines.push(state(&mut ui, &format!("right press on 6 (open menus: {})", open.len())));
    ui.pointer_button(3, false, x, y);
    ui.close_menus();
    ui.set_thumbnail_budget(grid, 0).map_err(u)?;
    lines.push(usage(&ui, "budget 0"));
    ui.key(BK_K_END, true, Mods::NONE);
    let end = drain(&mut ui);
    let ks: Vec<String> = end.iter().map(|k| k.to_string()).collect();
    lines.push(format!("thumbs: end: asked for {}", ks.join(" ")));
    give(&mut ui, &end)?;
    lines.push(usage(&ui, "end given"));
    lines.push(state(&mut ui, "end"));
    drain(&mut ui);
    lines.push(format!("thumbs: {changed} selection changes, {} images owned", ui.owned_image_count()));
    shot(&mut ui, "thumbs_end.png")?;
    Ok(())
}

/// What a tool event says in the summary (steps, refusals, colours picked, text wanted, layers chosen); the rest
/// (status, cursor, view changes) is left out.
fn tool_note(ev: &brightkiln::imaging::doc::tools::ToolEvent) -> Option<String> {
    use brightkiln::imaging::doc::tools::ToolEvent;
    match ev {
        ToolEvent::StepMade(n) => Some(format!("step {n}")),
        ToolEvent::Refused(w) => Some(format!("refused {w}")),
        ToolEvent::ColorPicked { color, background } => Some(format!(
            "picked {} {} {} {}{}",
            color[0],
            color[1],
            color[2],
            color[3],
            if *background { " (background)" } else { "" }
        )),
        ToolEvent::TextWanted { layer, at, text } => {
            Some(format!("text wanted for {} at {:.2} {:.2} (\"{text}\")", layer.map_or(0, |l| l.get()), at.0, at.1))
        }
        ToolEvent::LayerChosen(id) => Some(format!("layer {}", id.get())),
        ToolEvent::Sampled(c) => Some(format!("sampled {} {} {} {}", c[0], c[1], c[2], c[3])),
        _ => None,
    }
}

/// A tool session: the controller, the history, the view, the clock and what the events said.
struct ToolRun {
    t: brightkiln::imaging::doc::tools::Tools,
    h: History,
    v: View,
    clock: f64,
    notes: Vec<String>,
}

impl ToolRun {
    fn send(&mut self, i: &brightkiln::imaging::doc::tools::Input) -> Result<(), String> {
        self.t.event(&mut self.h, &mut self.v, i).map_err(|e| e.to_string())?;
        self.drain();
        Ok(())
    }

    fn drain(&mut self) {
        while let Some(ev) = self.t.poll() {
            self.notes.extend(tool_note(&ev));
        }
    }

    fn tick(&mut self) -> f64 {
        self.clock += 1.0;
        self.clock
    }

    /// A mouse drag from canvas point `a` to `b` in four moves.
    fn drag(&mut self, a: (f64, f64), b: (f64, f64)) -> Result<(), String> {
        use brightkiln::imaging::doc::tools::Input;
        let n = brightkiln::actions::Mods::NONE;
        let p = self.v.to_screen(a.0, a.1);
        let t = self.tick();
        self.send(&Input::press(p.0, p.1, t, n))?;
        self.follow(a, b)
    }

    /// The moves of a drag from canvas point `a` to `b` (pressed already), four of them, and the release.
    fn follow(&mut self, a: (f64, f64), b: (f64, f64)) -> Result<(), String> {
        use brightkiln::imaging::doc::tools::Input;
        let n = brightkiln::actions::Mods::NONE;
        for k in 1..=4 {
            let f = k as f64 / 4.0;
            let q = self.v.to_screen(a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
            let t = self.tick();
            self.send(&Input::drag(q.0, q.1, t, true, n))?;
        }
        let q = self.v.to_screen(b.0, b.1);
        let t = self.tick();
        self.send(&Input::release(q.0, q.1, t, n))
    }

    fn click(&mut self, c: (f64, f64)) -> Result<(), String> {
        self.drag(c, c)
    }

    fn command(&mut self, name: &str) -> Result<(), String> {
        self.t.run_command(&mut self.h, &mut self.v, name).map_err(|e| e.to_string())?;
        self.drain();
        Ok(())
    }

    fn tool(&mut self, tool: brightkiln::imaging::doc::tools::Tool, layer: u64) {
        self.t.set_tool_with(&mut self.h, &mut self.v, tool);
        self.t.set_layer(Some(LayerId::from_u64(layer)));
        self.drain();
    }

    /// A pen stroke through canvas points with their pressures, `per` samples an event.
    fn pen(
        &mut self,
        device: brightkiln::imaging::doc::tools::Device,
        pts: &[(f64, f64, f32)],
        per: usize,
    ) -> Result<(), String> {
        use brightkiln::imaging::doc::tools::{Button, Input, Sample};
        let n = brightkiln::actions::Mods::NONE;
        let sample = |v: &View, p: &(f64, f64, f32), t: f64| {
            let s = v.to_screen(p.0, p.1);
            Sample { pressure: p.2, ..Sample::at(s.0, s.1, t) }
        };
        let t = self.tick();
        let at = sample(&self.v, &pts[0], t);
        self.send(&Input::Down { pointer: 1, device, button: Button::Primary, at, mods: n })?;
        for chunk in pts[1..].chunks(per) {
            let t = self.tick();
            let samples = chunk.iter().enumerate().map(|(k, p)| sample(&self.v, p, t + k as f64 * 0.01)).collect();
            self.send(&Input::Move { pointer: 1, device, buttons: 1, samples, mods: n })?;
        }
        let t = self.tick();
        let at = sample(&self.v, &pts[pts.len() - 1], t);
        self.send(&Input::Up { pointer: 1, button: Button::Primary, at, mods: n })
    }

    fn line(&mut self, what: &str, lines: &mut Vec<String>) {
        lines.push(format!("tools: {what}: {}", self.notes.join(", ")));
        self.notes.clear();
    }

    fn shot(&mut self, path: &Path) -> Result<(), String> {
        let shown = self.t.shown(&self.h).clone();
        save(path, &self.v.render(&shown).map_err(|e| e.to_string())?)
    }
}

/// The tool controller (3c3, 3c4): a scripted session through a view at scale 1.5 (selections, a move, a free
/// transform, a smoothed pen stroke with pressure, the pen's eraser end, a fill, a gradient with an end dragged, an
/// eyedropper pick, text, a crop), the view turned and mirrored with the brush's outline over it, the steps played
/// back from a script.
fn editor_tools(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    use brightkiln::imaging::doc::tools::{Device, Input, Tool, ToolSettings, Tools};
    use brightkiln::ui::Platform;
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("tools");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut h = History::new(doc.clone(), Default::default());
    h.set_threads(threads);
    h.record();
    let mut v = View::new(480, 300, 1.5).map_err(e)?;
    v.set_cache(h.render_cache().clone());
    v.set_threads(threads);
    v.fit(h.document());
    let mut t = Tools::new();
    t.set_platform(Platform::Other);
    let opts = "brightkiln tools 1\nbrush.size = 14\nbrush.smoothing = 6\neraser.size = 10\npen.pressure = 0 0, 0.5 0.2, 1 1\n";
    t.set_settings(ToolSettings::from_text(opts).map_err(e)?).map_err(e)?;
    let mut r = ToolRun { t, h, v, clock: 0.0, notes: Vec::new() };
    lines.push(format!("tools: view at {:.4}, {} options", r.v.zoom(), opts.lines().count() - 1));

    r.tool(Tool::Marquee, 1);
    r.drag((40.0, 30.0), (120.0, 90.0))?;
    let b = r.h.document().selection_bounds().ok_or("nothing selected")?;
    r.line(&format!("marquee {} {} {} {}", b.x, b.y, b.w, b.h), lines);
    r.tool(Tool::Move, 1);
    r.drag((80.0, 60.0), (100.0, 70.0))?;
    r.command("select.none")?;
    r.line("move", lines);
    r.tool(Tool::Move, 2);
    r.command("edit.free_transform")?;
    let q = r.t.transform_quad().ok_or("no free transform")?;
    r.drag(q[2], (q[2].0 + 16.0, q[2].1 + 10.0))?;
    r.send(&Input::key(brightkiln::keys::BK_K_RETURN, true, brightkiln::actions::Mods::NONE))?;
    r.line("free transform", lines);

    r.tool(Tool::Brush, 5);
    r.t.set_foreground([0.9, 0.3, 0.1, 1.0]).map_err(e)?;
    let stroke: Vec<(f64, f64, f32)> = (0..13)
        .map(|k| {
            let f = k as f64;
            (30.0 + f * 20.0, 150.0 + ((k * 7) % 11) as f64 * 2.0 - 10.0, 0.2 + 0.06 * k as f32)
        })
        .collect();
    r.pen(Device::Pen, &stroke, 4)?;
    let pts = r.t.last_stroke();
    let (p0, p1) = (pts[0], pts[pts.len() - 1]);
    let note = format!("brush {} points, pressure {:.3} to {:.3}", pts.len(), p0.pressure, p1.pressure);
    r.line(&note, lines);
    r.pen(Device::Eraser, &[(60.0, 180.0, 1.0), (140.0, 185.0, 1.0), (220.0, 178.0, 1.0)], 1)?;
    let back = r.t.active_tool().name();
    r.line(&format!("eraser end ({back})"), lines);

    r.tool(Tool::Fill, 6);
    r.click((10.5, 190.5))?;
    r.line("fill", lines);
    r.tool(Tool::Gradient, 1);
    r.t.set_foreground([0.2, 0.3, 0.9, 1.0]).map_err(e)?;
    r.t.set_background([1.0, 0.8, 0.4, 1.0]).map_err(e)?;
    r.drag((160.0, 0.0), (160.0, 80.0))?;
    r.shot(&dir.join("gradient_open.png"))?;
    r.drag((160.0, 80.0), (200.0, 110.0))?;
    r.send(&Input::key(brightkiln::keys::BK_K_RETURN, true, brightkiln::actions::Mods::NONE))?;
    r.line("gradient", lines);

    r.tool(Tool::Eyedropper, 1);
    r.click((150.5, 60.5))?;
    r.line("eyedropper", lines);
    r.tool(Tool::Text, 7);
    r.click((20.0, 20.0))?;
    r.t.set_text(&mut r.h, &mut r.v, "brightkiln").map_err(e)?;
    r.drain();
    r.line("text", lines);
    r.tool(Tool::Crop, 1);
    r.drag((8.0, 6.0), (312.0, 194.0))?;
    r.send(&Input::key(brightkiln::keys::BK_K_RETURN, true, brightkiln::actions::Mods::NONE))?;
    let (w, h) = (r.h.document().width(), r.h.document().height());
    r.line(&format!("crop to {w}x{h}"), lines);

    // the view turned and mirrored, the brush's outline over it
    r.v.fit(r.h.document());
    r.v.set_rotation(30.0).map_err(e)?;
    r.v.set_flip(true);
    r.tool(Tool::Brush, 5);
    let p = r.v.to_screen(150.0, 90.0);
    let t = r.tick();
    r.send(&Input::drag(p.0, p.1, t, false, brightkiln::actions::Mods::NONE))?;
    r.shot(&dir.join("turned.png"))?;
    lines.push(format!("tools: turned {:.1}, mirrored, {} overlay shapes", r.v.rotation(), r.v.overlay().len()));
    let names: Vec<String> = r.h.steps().iter().take(r.h.undo_count()).map(|s| s.name.clone()).collect();
    lines.push(format!("tools: {} steps: {}", names.len(), names.join(", ")));
    save(
        &dir.join("final.png"),
        &r.h.document().flatten(&RenderOptions { threads, ..Default::default() }).map_err(e)?,
    )?;
    let script = r.h.take_script().ok_or("no script")?;
    let mut again = History::new(doc.clone(), Default::default());
    again.set_threads(threads);
    script.play(&mut again, &Default::default()).map_err(|e| e.to_string())?;
    let same = if again.document() == r.h.document() { "the same document" } else { "a different document" };
    lines.push(format!("tools: played back: {same}"));
    Ok(())
}

/// Guides, rulers, snapping and numbers (5a1): guides kept in the document (saved in a version 4 `.bkimage` and in
/// a PSD, moved by a crop), the rulers' marks of a view, a guide dragged out of a ruler and snapped to the canvas's
/// centre, a layer moved until its edge snaps to a guide, a free transform set by numbers, a crop box set by
/// numbers with a ratio, and a colour sampled for the app.
fn editor_guides(doc: &Document, out: &Path, threads: usize, lines: &mut Vec<String>) -> Result<(), String> {
    use brightkiln::imaging::doc::tools::{Tool, ToolSettings, Tools, TransformNumbers};
    use brightkiln::imaging::doc::{Guide, RulerUnits};
    use brightkiln::ui::Platform;
    let e = |e: imaging::ImagingError| e.to_string();
    let dir = out.join("guides");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut h = History::new(doc.clone(), Default::default());
    h.set_threads(threads);
    h.set_guides(vec![Guide::Vertical(160.0), Guide::Horizontal(100.5), Guide::Vertical(40.25)]).map_err(e)?;
    let gl = |d: &Document| -> String {
        let v: Vec<String> = d
            .guides()
            .iter()
            .map(|g| format!("{} {:.2}", if g.is_vertical() { "v" } else { "h" }, g.position()))
            .collect();
        v.join(", ")
    };
    lines.push(format!("guides: {}", gl(h.document())));
    let path = dir.join("guides.bkimage");
    h.document().save(&path, &SaveOptions { threads, ..Default::default() }).map_err(e)?;
    let lo = doc::LoadOptions { open: imaging::OpenOptions { threads, ..Default::default() }, ..Default::default() };
    let back = doc::open(&path, &lo).map_err(e)?;
    lines.push(format!("guides: read back from .bkimage: {}", gl(&back.document)));
    let psd = dir.join("guides.psd");
    let w = h.document().save_psd(&psd, &Default::default()).map_err(e)?;
    let back = doc::open(&psd, &lo).map_err(e)?;
    lines.push(format!("guides: read back from PSD: {} ({} warnings)", gl(&back.document), w.len()));
    h.crop(Rect { x: 10, y: 20, w: 300, h: 180 }, false).map_err(e)?;
    lines.push(format!("guides: after a crop at 10 20: {}", gl(h.document())));
    h.undo().map_err(e)?;

    let mut v = View::new(480, 300, 1.5).map_err(e)?;
    v.set_cache(h.render_cache().clone());
    v.set_threads(threads);
    v.set_zoom(1.25, None).map_err(e)?;
    v.update(h.document());
    v.set_origin(30, 45);
    for (vertical, units) in [(false, RulerUnits::Pixels), (true, RulerUnits::Millimeters)] {
        let m = v.ruler_marks(h.document(), vertical, units);
        let labels: Vec<String> =
            m.iter().filter(|k| k.major).map(|k| format!("{}@{:.1}", k.label.as_deref().unwrap_or(""), k.at)).collect();
        lines.push(format!(
            "rulers: {} in {}, {} marks: {}",
            if vertical { "left" } else { "top" },
            units.name(),
            m.len(),
            labels.join(" ")
        ));
    }

    let mut t = Tools::new();
    t.set_platform(Platform::Other);
    let opts = "brightkiln tools 1\ngeneral.snap = true\nmove.auto_select = false\ncrop.ratio = 3:2\n";
    t.set_settings(ToolSettings::from_text(opts).map_err(e)?).map_err(e)?;
    let mut r = ToolRun { t, h, v, clock: 0.0, notes: Vec::new() };
    // a vertical guide out of the left ruler, let go near the canvas's centre (x 160)
    let p = r.v.to_screen(-20.0, 50.0);
    r.t.guide_from_ruler(&mut r.h, &mut r.v, 0, true, p).map_err(e)?;
    r.follow((-20.0, 50.0), (162.0, 50.0))?;
    r.line(&format!("ruler: {}", gl(r.h.document())), lines);
    // the sun moved left until an edge meets a guide
    r.tool(Tool::Move, 2);
    let b0 = r.h.document().content_bounds(LayerId::from_u64(2), doc::Parts::Both).map_err(e)?.ok_or("no sun")?;
    r.drag((248.0, 78.0), (210.0, 78.0))?;
    let b1 = r.h.document().content_bounds(LayerId::from_u64(2), doc::Parts::Both).map_err(e)?.ok_or("no sun")?;
    r.line(&format!("move snapped: the sun's left edge from {} to {}", b0.x, b1.x), lines);
    // a free transform set by numbers
    r.command("edit.free_transform")?;
    let n = r.t.transform_numbers().ok_or("no free transform")?;
    lines.push(format!(
        "numbers: centre {:.2} {:.2}, {:.2} x {:.2}, {:.2} degrees",
        n.x, n.y, n.width, n.height, n.angle
    ));
    let set = TransformNumbers::new(n.x + 10.0, n.y, n.width * 1.5, -n.height, 30.0);
    r.t.set_transform_numbers(&mut r.h, &mut r.v, set).map_err(e)?;
    let n = r.t.transform_numbers().ok_or("no free transform")?;
    lines.push(format!(
        "numbers: now {:.2} {:.2}, {:.2} x {:.2}, {:.2} degrees, a rectangle: {}",
        n.x, n.y, n.width, n.height, n.angle, n.rectangle
    ));
    r.send(&doc::tools::Input::key(brightkiln::keys::BK_K_RETURN, true, brightkiln::actions::Mods::NONE))?;
    r.line("free transform", lines);
    // a colour sampled for the app (the foreground stays)
    r.t.sample_once(&mut r.h, &mut r.v);
    r.click((150.5, 60.5))?;
    r.line("sampled", lines);
    // a crop box: drawn with the ratio, then set by numbers
    r.tool(Tool::Crop, 1);
    r.drag((20.0, 20.0), (200.0, 90.0))?;
    let (c, bw, bh, _) = r.t.crop_box().ok_or("no crop box")?;
    lines.push(format!("crop: drawn {bw} x {bh} at {:.1} {:.1}", c.0, c.1));
    r.t.set_crop_box(&mut r.h, &mut r.v, (160.0, 100.0), 240.0, 160.0, 0.0).map_err(e)?;
    r.send(&doc::tools::Input::key(brightkiln::keys::BK_K_RETURN, true, brightkiln::actions::Mods::NONE))?;
    let d = r.h.document();
    r.line(&format!("crop: {} x {}, guides {}", d.width(), d.height(), gl(d)), lines);
    save(
        &dir.join("final.png"),
        &r.h.document().flatten(&RenderOptions { threads, ..Default::default() }).map_err(e)?,
    )?;
    let names: Vec<String> = r.h.steps().iter().take(r.h.undo_count()).map(|s| s.name.clone()).collect();
    lines.push(format!("guides: {} steps: {}", names.len(), names.join(", ")));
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
