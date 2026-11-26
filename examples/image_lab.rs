//! image_lab: brightkiln's imaging from Rust, end to end, with no window.
//!
//! ```text
//! cargo run --release --example image_lab -- OUT_FOLDER [--threads N]
//! ```
//!
//! It makes two pictures from a formula (a scene and a logo), writes the scene in every format brightkiln writes
//! and reads each file back, makes an animation and writes it as GIF, APNG and WebP, runs operations on the scene,
//! writes a pipeline document and runs it, then runs a batch over the files it wrote, with a progress line per
//! item, and a second batch cancelled after its second item. Everything goes into OUT_FOLDER (made if missing).
//! `python/image_lab.py` (Python) and `examples/image_lab.c` (C) do the same work and write the same files, byte
//! for byte (`python/tests/test_image_lab.py` checks it; `tests/image_lab.rs` runs this one); only `cancelled/`
//! and the printed lines may differ, as a cancelled run's last items depend on timing.

use brightkiln::imaging::adjust::{self, AutoLevels, Greyscale};
use brightkiln::imaging::batch::{
    Anchor, ApplyOptions, Batch, ItemResult, ItemStatus, LoadOptions, Overlay, Pipeline, Progress, RunOptions, Step,
};
use brightkiln::imaging::composite::{self, Composite};
use brightkiln::imaging::filter::{self, GaussianBlur};
use brightkiln::imaging::resample::{self, Resize, Sampler, Transform};
use brightkiln::imaging::{
    self, bmp, gif, jpeg, png, tiff, webp, AnimatedRaster, ComposeOptions, Delay, Density, DensityUnit, EncodeOptions,
    ImageMeta, OpenOptions, PixelFormat, Raster, TextEntry,
};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const W: u32 = 96;
const H: u32 = 64;

/// The scene: an RGBA picture from integer arithmetic, so every language makes the same bytes.
fn scene() -> Raster {
    let mut px = Vec::with_capacity((W * H * 4) as usize);
    for y in 0..H as i32 {
        for x in 0..W as i32 {
            let d = (x - 60) * (x - 60) + (y - 28) * (y - 28);
            let g = if d < 300 { 230 } else { y * 255 / (H as i32 - 1) };
            px.extend_from_slice(&[(x * 255 / (W as i32 - 1)) as u8, g as u8, (((x ^ y) & 15) * 16) as u8, 255]);
        }
    }
    Raster::from_bytes(W, H, PixelFormat::RGBA8, &px).expect("the scene's bytes fit")
}

/// The logo: a 16 x 16 ring, transparent outside it.
fn logo() -> Raster {
    let mut px = vec![0u8; 16 * 16 * 4];
    for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i % 16) as i32, (i / 16) as i32);
        let d = (2 * x - 15) * (2 * x - 15) + (2 * y - 15) * (2 * y - 15);
        if (100..=225).contains(&d) {
            *p = [255, 140, 0, 255];
        }
    }
    Raster::from_bytes(16, 16, PixelFormat::RGBA8, &px).expect("the logo's bytes fit")
}

/// Every format, with its options, into `codecs/`.
fn codecs() -> Vec<(&'static str, EncodeOptions)> {
    let jpeg = jpeg::EncodeOptions { quality: 85, ..Default::default() };
    let lossy = webp::LossyOptions { quality: 75.0, ..Default::default() };
    vec![
        ("scene.png", EncodeOptions::Png(png::EncodeOptions::default())),
        ("scene.jpg", EncodeOptions::Jpeg(jpeg.clone())),
        ("scene_progressive.jpg", EncodeOptions::Jpeg(jpeg::EncodeOptions { progressive: true, ..jpeg })),
        ("scene.webp", EncodeOptions::WebP(webp::EncodeOptions::default())),
        ("scene_lossy.webp", EncodeOptions::WebP(webp::EncodeOptions { lossy: Some(lossy), ..Default::default() })),
        (
            "scene.tif",
            EncodeOptions::Tiff(tiff::EncodeOptions { compression: tiff::Compression::Lzw, ..Default::default() }),
        ),
        ("scene.gif", EncodeOptions::Gif(gif::EncodeOptions::default())),
        ("scene.bmp", EncodeOptions::Bmp(bmp::EncodeOptions::default())),
        ("scene.qoi", EncodeOptions::Qoi),
    ]
}

const PIPELINE: &str = r#"{
  "format": "brightkiln_pipeline",
  "version": 1,
  "steps": [
    {"auto_orient": {}},
    {"resize": {"long_edge": 64}},
    {"unsharp_mask": {"sigma": 1, "amount": 0.6}},
    {"overlay": {"image": "sources/logo.png", "anchor": "bottom_right", "margin": [2, 2]}}
  ]
}
"#;

const BATCH: &str = r#"{
  "format": "brightkiln_batch",
  "version": 1,
  "inputs": [{"folder": {"path": "codecs", "select": {"extensions": ["png", "jpg", "webp", "tif", "bmp", "qoi"]}}}],
  "steps": [
    {"resize": {"long_edge": 40}},
    {"overlay": {"image": "sources/logo.png", "anchor": "top_left", "margin": [1, 1], "opacity": 0.5}}
  ],
  "output": {"folder": {"path": "OUTPUT", "template": "{stem}_{src_ext}.{ext}"}},
  "output_format": {"fixed": {"png": {}}},
  "existing": "replace"
}
"#;

fn mode_name(f: PixelFormat) -> String {
    let m = format!("{:?}", f.mode).to_lowercase().replace("greyalpha", "grey_alpha");
    format!("{m} {}", format!("{:?}", f.depth).to_lowercase())
}

/// The options with `threads` threads, for the encoders that use them (the bytes are the same with any count; C and
/// Python take the threads from their control).
fn threaded(mut o: EncodeOptions, threads: usize) -> EncodeOptions {
    match &mut o {
        EncodeOptions::Jpeg(j) => j.threads = threads,
        EncodeOptions::Tiff(t) => t.threads = threads,
        EncodeOptions::WebP(w) => w.threads = threads,
        EncodeOptions::Gif(g) => g.quantize.threads = threads,
        _ => {}
    }
    o
}

/// Writes a file, saying which when it fails.
fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    fs::write(path, data).map_err(|e| format!("{}: {e}", path.display()))
}

/// Saves a raster in the format its file name says, with that format's defaults.
fn save(path: &Path, r: &Raster, meta: &ImageMeta, threads: usize) -> Result<(), String> {
    let o = threaded(EncodeOptions::for_path(path).map_err(|e| e.to_string())?, threads);
    imaging::save(path, r, meta, &o).map_err(|e| format!("{}: {e}", path.display()))
}

/// Does everything; gives the summary lines (also written to `summary.txt`).
pub fn run(out: &Path, threads: usize) -> Result<Vec<String>, String> {
    let e = |e: imaging::ImagingError| e.to_string();
    for sub in ["sources", "codecs", "anim", "ops", "pipeline"] {
        fs::create_dir_all(out.join(sub)).map_err(|e| format!("{}: {e}", out.join(sub).display()))?;
    }
    let open = OpenOptions { threads, ..Default::default() };
    let mut lines = Vec::new();

    // 1. pictures, and their metadata
    let mut meta =
        ImageMeta { density: Some(Density { x: 2835, y: 2835, unit: DensityUnit::Meter }), ..Default::default() };
    meta.text.push(TextEntry::new("Software", "brightkiln image_lab"));
    let (pic, mark) = (scene(), logo());
    save(&out.join("sources/scene.png"), &pic, &meta, threads)?;
    save(&out.join("sources/logo.png"), &mark, &ImageMeta::default(), threads)?;

    // 2. every format, written and read back
    for (name, o) in codecs() {
        let data = imaging::encode(&pic, &meta, &threaded(o, threads)).map_err(e)?;
        write(&out.join("codecs").join(name), &data)?;
        let back = imaging::decode(&data, &open).map_err(e)?;
        let p = imaging::probe(&data).map_err(e)?;
        lines.push(format!(
            "{name}: {} {}x{}, {} bytes, read back as {}",
            p.format.name(),
            p.width,
            p.height,
            data.len(),
            mode_name(back.raster.format())
        ));
    }

    // 3. an animation: the logo moving across the scene, in the three formats that animate
    let mut frames = Vec::new();
    for i in 0..6 {
        let c = Composite { x: 8 + 14 * i, y: 24, ..Default::default() };
        frames.push(composite::composite(&pic, &mark, &c).map_err(e)?);
    }
    let anim = AnimatedRaster::from_canvases(frames.iter().map(|f| (f.clone(), Delay { num: 1, den: 10 })), true)
        .map_err(e)?;
    let animated = [
        ("moving.gif", EncodeOptions::Gif(Default::default())),
        ("moving.png", EncodeOptions::Png(Default::default())),
        ("moving.webp", EncodeOptions::WebP(Default::default())),
    ];
    for (name, o) in animated {
        let data = imaging::encode_animated(&anim, &threaded(o, threads)).map_err(e)?;
        write(&out.join("anim").join(name), &data)?;
        let back = imaging::decode_animated(&data, &open).map_err(e)?;
        let last = back.animation.compose_frame(5, &ComposeOptions::default()).map_err(e)?;
        let rgba = |r: &Raster| r.convert(PixelFormat::RGBA8, &Default::default()).map(|r| r.to_bytes());
        let same = rgba(&last).map_err(e)? == rgba(&frames[5]).map_err(e)?;
        lines.push(format!(
            "{name}: {}, {} frames, {} bytes, last canvas {}",
            back.format.name(),
            back.animation.frames.len(),
            data.len(),
            if same { "exact" } else { "close" }
        ));
    }

    // 4. operations on the scene read back from PNG: functions, and a step built in code
    let png = imaging::open(out.join("codecs/scene.png"), &open).map_err(e)?;
    let src = &png.raster;
    let lanczos = Resize { sampler: Sampler::Lanczos3, ..Default::default() };
    let mut overlay = Overlay::new(mark.clone(), Anchor::BottomRight);
    overlay.margin = (4, 4);
    overlay.composite.opacity = 0.8;
    let overlaid = Pipeline::new().then(Step::Overlay(Box::new(overlay)));
    let ops: Vec<(&str, Raster)> = vec![
        ("blur.png", filter::gaussian_blur(src, &GaussianBlur::new(1.5)).map_err(e)?),
        ("resize.png", resample::resize(src, 48, 32, &lanczos).map_err(e)?),
        ("levels.png", adjust::auto_levels(src, &AutoLevels::default()).map_err(e)?),
        ("grey.png", adjust::greyscale(src, &Greyscale::default()).map_err(e)?),
        ("rotate.png", resample::rotate(src, 15.0, &Transform::default()).map_err(e)?),
        ("overlay.png", overlaid.apply(src, &png.meta, &ApplyOptions::default()).map_err(e)?.raster),
    ];
    for (name, r) in ops {
        save(&out.join("ops").join(name), &r, &ImageMeta::default(), threads)?;
        lines.push(format!("{name}: {}x{}", r.width(), r.height()));
    }

    // 5. a pipeline document, read (its logo from the file it names), run, and written back
    write(&out.join("pipeline.json"), PIPELINE.as_bytes())?;
    let pipeline = Pipeline::load(out.join("pipeline.json"), &LoadOptions::default()).map_err(|e| e.to_string())?;
    let apply = ApplyOptions { threads, ..Default::default() };
    let done = pipeline.apply(src, &png.meta, &apply).map_err(e)?;
    save(&out.join("pipeline/scene.png"), &done.raster, &done.meta, threads)?;
    write(&out.join("pipeline_normal.json"), pipeline.to_text(out).map_err(|e| e.to_string())?.as_bytes())?;
    let names: Vec<&str> = pipeline.steps.iter().map(|s| s.name()).collect();
    lines.push(format!("pipeline: {}, {}x{}", names.join(" > "), done.raster.width(), done.raster.height()));

    // 6. a batch run over the files written, with progress
    write(&out.join("batch.json"), BATCH.replace("OUTPUT", "batch").as_bytes())?;
    let batch = Batch::load(out.join("batch.json"), &LoadOptions::default()).map_err(|e| e.to_string())?;
    let progress = Arc::new(Progress::new());
    let p = progress.clone();
    let o = RunOptions {
        threads,
        in_flight: 2,
        progress: progress.clone(),
        on_item: Some(Arc::new(move |item: &ItemResult| {
            let s = p.snapshot();
            println!("  batch: item {} of {}, {}: {}", item.index + 1, s.total, item.name, status(&item.status));
        })),
        ..Default::default()
    };
    let report = batch.run(&o);
    report.save(out.join("batch_report.json")).map_err(|e| e.to_string())?;
    lines.push(format!("batch: {}", report.summary()));

    // 7. the same batch cancelled from on_item after its second item: nothing half-written is left
    write(&out.join("cancel.json"), BATCH.replace("OUTPUT", "cancelled").as_bytes())?;
    let batch = Batch::load(out.join("cancel.json"), &LoadOptions::default()).map_err(|e| e.to_string())?;
    let cancel = Arc::new(AtomicBool::new(false));
    let c = cancel.clone();
    let o = RunOptions {
        threads,
        in_flight: 1,
        cancel: Some(cancel),
        on_item: Some(Arc::new(move |item: &ItemResult| {
            if item.index == 1 {
                c.store(true, Ordering::Relaxed);
            }
        })),
        ..Default::default()
    };
    let report = batch.run(&o);
    let mut written: Vec<String> = fs::read_dir(out.join("cancelled"))
        .map_err(|e| e.to_string())?
        .filter_map(|d| d.ok().map(|d| d.file_name().to_string_lossy().into_owned()))
        .collect();
    written.sort();
    let mut done: Vec<String> = report
        .items
        .iter()
        .filter(|i| matches!(i.status, ItemStatus::Done))
        .flat_map(|i| i.outputs.iter().filter_map(|o| o.name.clone()))
        .collect();
    done.sort();
    let t = &report.totals;
    if !(report.cancelled && t.done >= 2 && t.not_run >= 1 && written == done) {
        return Err(format!("the cancelled run is not as expected: {}, {written:?}", report.summary()));
    }
    println!("  cancelled: {}", report.summary());

    write(&out.join("summary.txt"), (lines.join("\n") + "\n").as_bytes())?;
    Ok(lines)
}

/// An item's status as the other languages print it.
fn status(s: &ItemStatus) -> &'static str {
    match s {
        ItemStatus::Done => "done",
        ItemStatus::Planned => "planned",
        ItemStatus::Processed => "processed",
        ItemStatus::Skipped(_) => "skipped",
        ItemStatus::Failed(_) => "failed",
        ItemStatus::NotRun => "not_run",
    }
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
            println!("image_lab: done, files in {out}");
        }
        Err(e) => {
            eprintln!("image_lab: {e}");
            std::process::exit(1);
        }
    }
}

fn usage() -> ! {
    eprintln!("usage: image_lab OUT_FOLDER [--threads N]");
    std::process::exit(2);
}
