//! The batch text form end to end: the golden document in `tests/batch_text/full.json`, read, run in a temporary
//! folder and written back unchanged.

use brightkiln::imaging::batch::{Batch, ItemStatus, LoadOptions, Pipeline, RunOptions, Step};
use brightkiln::imaging::{self, AnimFrame, AnimatedRaster, Delay, EncodeOptions, ImageMeta, PixelFormat, Raster};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A temporary folder, removed when dropped.
struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("bk_batch_text_{tag}_{}_{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        let p = self.0.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Every file under `dir`, as relative paths with `/`, sorted.
fn listing(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, d: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                out.push(p.strip_prefix(base).unwrap().to_str().unwrap().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn picture(w: u32, h: u32, seed: u32) -> Raster {
    let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
    for y in 0..h {
        for x in 0..w {
            let v = |k: u32| ((x * 37 + y * 11 + seed * k) % 255) as f32 / 255.0;
            r.set_pixel(x, y, [v(3), v(5), v(7), 1.0]);
        }
    }
    r
}

fn enc(r: &Raster, o: &EncodeOptions) -> Vec<u8> {
    imaging::encode(r, &ImageMeta::default(), o).unwrap()
}

/// The files the golden document names.
fn job_folder() -> Tmp {
    let t = Tmp::new("golden");
    t.write("job.json", include_bytes!("batch_text/full.json"));
    t.write("single.bmp", &enc(&picture(40, 30, 1), &EncodeOptions::Bmp(Default::default())));
    t.write("loose/one.png", &enc(&picture(20, 50, 2), &EncodeOptions::Png(Default::default())));
    t.write("loose/two.qoi", &enc(&picture(16, 16, 3), &EncodeOptions::Qoi));
    t.write("photos/a.png", &enc(&picture(64, 48, 4), &EncodeOptions::Png(Default::default())));
    t.write("photos/skipped.qoi", &enc(&picture(8, 8, 5), &EncodeOptions::Qoi));
    let mut anim = AnimatedRaster::new(30, 20);
    for k in 0..3 {
        anim.frames.push(AnimFrame::new(picture(30, 20, 10 + k), Delay::from_ms(100)));
    }
    let gif = imaging::encode_animated(&anim, &EncodeOptions::Gif(Default::default())).unwrap();
    t.write("photos/deep/moving.gif", &gif);
    t.write("art/logo.png", &enc(&picture(12, 6, 20), &EncodeOptions::Png(Default::default())));
    let mut mask = Raster::new(12, 6, PixelFormat::GREY8).unwrap();
    mask.fill([0.5, 0.5, 0.5, 1.0]);
    t.write("art/mask.png", &enc(&mask, &EncodeOptions::Png(Default::default())));
    t.write("art/profile.icc", &(0..300u32).map(|v| (v % 253) as u8).collect::<Vec<_>>());
    t
}

#[test]
fn golden_batch_document_reads_runs_and_writes_back_unchanged() {
    let t = job_folder();
    let text = std::str::from_utf8(include_bytes!("batch_text/full.json")).unwrap();
    let batch = Batch::load(t.0.join("job.json"), &LoadOptions::default()).unwrap();
    assert_eq!(batch.inputs.len(), 3);
    assert_eq!(batch.pipeline.steps.len(), 8);
    assert_eq!(batch.pipeline.sources.len(), 3);
    // written back with the document's folder as the base: the same text
    assert_eq!(batch.to_text(&t.0).unwrap(), text);

    let report = batch.run(&RunOptions::default());
    assert_eq!(report.summary(), "5 items: 5 done", "{report:?}");
    assert!(report.items.iter().all(|i| i.status == ItemStatus::Done));
    let out = listing(&t.0.join("out"));
    assert_eq!(
        out,
        ["a_24x18_00.png", "deep/moving_24x16_00.bmp", "one_10x24_00.png", "single_24x18_00.png", "two_16x16_00.qoi",]
    );
    // the run's metadata: keep_only dropped the rest, the profile and the text were set
    let a = imaging::open(t.0.join("out/a_24x18_00.png"), &Default::default()).unwrap();
    assert_eq!(a.meta.icc.as_ref().map(|p| p.data.len()), Some(300));
    assert_eq!(a.meta.text_value("Software"), Some("brightkiln"));

    // the same run from the batch built back from its text, and from the binary form, gives the same files
    let bytes = |name: &str| std::fs::read(t.0.join("out").join(name)).unwrap();
    let first: Vec<Vec<u8>> = out.iter().map(|n| bytes(n)).collect();
    let doc = batch.to_data(&t.0).unwrap();
    let bin = doc.to_binary(doc.root(), &Default::default()).unwrap();
    t.write("job.bkd", &bin);
    let again = Batch::load(t.0.join("job.bkd"), &LoadOptions::default()).unwrap();
    assert_eq!(again, batch);
    std::fs::remove_dir_all(t.0.join("out")).unwrap();
    assert_eq!(again.run(&RunOptions::default()).summary(), "5 items: 5 done");
    assert_eq!(out.iter().map(|n| bytes(n)).collect::<Vec<_>>(), first);
}

#[test]
fn saved_documents_load_from_their_own_folder() {
    let t = job_folder();
    let p = Pipeline::load(t.0.join("job.json"), &LoadOptions::default()).unwrap_err();
    assert_eq!(
        p.to_string(),
        "line 2, column 13: format: expected format \"brightkiln_pipeline\", found \"brightkiln_batch\""
    );
    let batch = Batch::load(t.0.join("job.json"), &LoadOptions::default()).unwrap();
    let mut pipeline = batch.pipeline.clone();
    pipeline.steps.push(Step::AutoOrient);
    std::fs::create_dir_all(t.0.join("jobs")).unwrap();
    pipeline.save(t.0.join("jobs/p.json")).unwrap();
    let saved = std::fs::read_to_string(t.0.join("jobs/p.json")).unwrap();
    assert!(saved.contains("\"image\": \"../art/logo.png\""), "{saved}");
    let back = Pipeline::load(t.0.join("jobs/p.json"), &LoadOptions::default()).unwrap();
    assert_eq!(back, pipeline);
    assert_eq!(back.sources.len(), 3);
}
