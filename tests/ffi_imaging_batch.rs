//! Pipelines and batch runs through C against Rust: the golden batch document loaded, run and written back
//! through C gives Rust's files, bytes and report; pipelines built from text, step by step, with pictures from a
//! sources handle, applied to rasters and animations; inputs and outputs in memory; the `on_item` callback in item
//! order and cancelling from it; progress counts; custom steps of C code on worker threads (their errors, and
//! `release` called once); run and apply option text; and no handle left behind.

use brightkiln::imaging::batch::{
    ApplyOptions, Batch, Input, LoadOptions, Output, Pipeline, RunOptions, Sources, Step,
};
use brightkiln::imaging::{
    self, AnimFrame, AnimatedRaster, Delay, Depth, EncodeOptions, ImageMeta, Mode, PixelFormat, Raster,
};
use brightkiln::*;
use std::collections::HashSet;
use std::os::raw::{c_char, c_void};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// A handle number no object has (far past any the tests make).
const DEAD_HANDLE: usize = 1 << 40;

const GOLDEN: &str = include_str!("batch_text/full.json");

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|p| p.into_inner())
}

fn s(t: &str) -> (*const c_char, usize) {
    (t.as_ptr() as *const c_char, t.len())
}

fn message() -> String {
    let mut buf = vec![0u8; 2048];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn ok(code: i32) {
    assert_eq!(code, BK_OK, "{}", message());
}

fn grab(mut f: impl FnMut(*mut u8, usize, *mut usize) -> i32) -> String {
    let mut n = 0;
    ok(f(null_mut(), 0, &mut n));
    let mut buf = vec![0u8; n];
    let mut m = 0;
    ok(f(buf.as_mut_ptr(), n, &mut m));
    assert_eq!(m, n);
    String::from_utf8(buf).unwrap()
}

fn error_kind() -> u32 {
    let (mut k, mut has, mut off) = (0, 0u8, 0u64);
    unsafe { bk_img_error(&mut k, &mut has, &mut off) };
    k
}

fn c_fmt(f: PixelFormat) -> BkImgPixelFormat {
    let mode = [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Indexed, Mode::Cmyk]
        .iter()
        .position(|m| *m == f.mode)
        .unwrap() as u32;
    let depth = [Depth::U8, Depth::U16, Depth::F32].iter().position(|d| *d == f.depth).unwrap() as u32;
    let space = if f.space == imaging::ColorSpace::Srgb { BK_IMG_SPACE_SRGB } else { BK_IMG_SPACE_LINEAR };
    BkImgPixelFormat { mode, depth, space }
}

fn pixel_format(f: &BkImgPixelFormat) -> PixelFormat {
    let mode = [Mode::Grey, Mode::GreyAlpha, Mode::Rgb, Mode::Rgba, Mode::Indexed, Mode::Cmyk][f.mode as usize];
    let depth = [Depth::U8, Depth::U16, Depth::F32][f.depth as usize];
    let space = [imaging::ColorSpace::Srgb, imaging::ColorSpace::Linear][f.space as usize];
    PixelFormat { mode, depth, space }
}

fn c_raster(r: &Raster) -> *mut BkImgRaster {
    let f = c_fmt(r.format());
    let b = r.to_bytes();
    let mut h = null_mut();
    ok(unsafe { bk_img_raster_from_bytes(r.width(), r.height(), &f, b.as_ptr(), b.len(), 0, &mut h) });
    if !r.palette().is_empty() {
        let flat: Vec<u8> = r.palette().iter().flatten().copied().collect();
        ok(unsafe { bk_img_raster_set_palette(h, flat.as_ptr(), r.palette().len()) });
    }
    h
}

fn rust_raster(h: *const BkImgRaster) -> Raster {
    let (mut w, mut hh) = (0, 0);
    let mut f = BkImgPixelFormat { mode: 0, depth: 0, space: 0 };
    ok(unsafe { bk_img_raster_info(h, &mut w, &mut hh, &mut f) });
    let mut size = 0u64;
    ok(unsafe { bk_img_raster_byte_size(h, &mut size) });
    let mut b = vec![0u8; size as usize];
    ok(unsafe { bk_img_raster_read(h, null(), &f, b.as_mut_ptr(), b.len(), 0) });
    let mut r = Raster::from_bytes(w, hh, pixel_format(&f), &b).unwrap();
    let mut n = 0;
    ok(unsafe { bk_img_raster_palette(h, null_mut(), 0, &mut n) });
    if n > 0 {
        let mut p = vec![0u8; n * 4];
        ok(unsafe { bk_img_raster_palette(h, p.as_mut_ptr(), n, &mut n) });
        r.set_palette(p.as_chunks::<4>().0.to_vec()).unwrap();
    }
    r
}

/// A temporary folder, removed when dropped.
struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("bk_ffi_batch_{tag}_{}_{n}", std::process::id()));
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
    t.write("job.json", GOLDEN.as_bytes());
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

fn take(d: *mut u8, n: usize) -> Vec<u8> {
    let v = unsafe { std::slice::from_raw_parts(d, n) }.to_vec();
    unsafe { bk_buffer_free(d, n) };
    v
}

fn take_text(d: *mut u8, n: usize) -> String {
    String::from_utf8(take(d, n)).unwrap()
}

fn live() -> [usize; 6] {
    [
        bk_img_raster_live_handles(),
        bk_img_meta_live_handles(),
        bk_img_pipeline_live_handles(),
        bk_img_batch_live_handles(),
        bk_img_report_live_handles(),
        bk_img_anim_live_handles(),
    ]
}

fn report_text(r: *const BkImgReport, base: &Path) -> String {
    let b = base.to_str().unwrap();
    let (bp, bl) = s(b);
    let (mut d, mut n) = (null_mut(), 0usize);
    ok(unsafe { bk_img_report_to_text(r, bp, bl, &mut d, &mut n) });
    take_text(d, n)
}

fn new_control(threads: usize) -> *mut BkControl {
    let mut c = null_mut();
    ok(unsafe { bk_control_new(&mut c) });
    ok(unsafe { bk_control_set_threads(c, threads) });
    c
}

#[test]
fn the_golden_batch_runs_through_c_as_in_rust() {
    let _g = serial();
    let l0 = live();
    let (tc, tr) = (job_folder(), job_folder());
    // loaded through C, written back: the same text
    let path = tc.0.join("job.json");
    let (pp, pl) = s(path.to_str().unwrap());
    let mut b = null_mut();
    ok(unsafe { bk_img_batch_load(pp, pl, null(), &mut b) });
    let base = tc.0.to_str().unwrap();
    let (bp, bl) = s(base);
    let (mut d, mut n) = (null_mut(), 0usize);
    ok(unsafe { bk_img_batch_to_text(b, bp, bl, &mut d, &mut n) });
    assert_eq!(take_text(d, n), GOLDEN);
    let mut count = 0;
    ok(unsafe { bk_img_batch_input_count(b, &mut count) });
    assert_eq!(count, 3);
    // run on 3 threads, 2 in flight
    let c = new_control(3);
    let (op, ol) = s(r#"{"in_flight": 2}"#);
    let mut rep = null_mut();
    ok(unsafe { bk_img_batch_run(b, op, ol, c, None, null_mut(), &mut rep) });
    let rust = Batch::load(tr.0.join("job.json"), &LoadOptions::default()).unwrap();
    let want = rust.run(&RunOptions { threads: 3, in_flight: 2, ..RunOptions::default() });
    assert_eq!(listing(&tc.0.join("out")), listing(&tr.0.join("out")));
    for f in listing(&tr.0.join("out")) {
        assert_eq!(
            std::fs::read(tc.0.join("out").join(&f)).unwrap(),
            std::fs::read(tr.0.join("out").join(&f)).unwrap(),
            "{f}"
        );
    }
    assert_eq!(report_text(rep, &tc.0), want.to_text(&tr.0));
    let mut t = BkImgTotals::default();
    ok(unsafe { bk_img_report_totals(rep, &mut t) });
    assert_eq!(
        (t.items, t.done, t.outputs, t.bytes),
        (want.totals.items, want.totals.done, want.totals.outputs, want.totals.bytes)
    );
    let sum = grab(|bf, cp, l| unsafe { bk_img_report_summary(rep, bf, cp, l) });
    assert_eq!(sum, "5 items: 5 done");
    // items and outputs as Rust's
    for (i, wi) in want.items.iter().enumerate() {
        let mut it = std::mem::MaybeUninit::<BkImgItem>::uninit();
        ok(unsafe { bk_img_report_item(rep, i, it.as_mut_ptr()) });
        let it = unsafe { it.assume_init() };
        let name = unsafe { std::slice::from_raw_parts(it.name, it.name_len) };
        assert_eq!((it.index, it.status, name), (i, BK_IMG_ITEM_DONE, wi.name.as_bytes()));
        assert_eq!((it.outputs, it.step, it.error_kind), (wi.outputs.len(), -1, BK_IMG_E_NONE));
        let mut o = std::mem::MaybeUninit::<BkImgOutput>::uninit();
        ok(unsafe { bk_img_report_item_output(rep, i, 0, o.as_mut_ptr()) });
        let o = unsafe { o.assume_init() };
        let w = &wi.outputs[0];
        assert_eq!((o.width, o.height, o.size, o.has_bytes), (w.width, w.height, w.size, 0));
        let p = unsafe { std::slice::from_raw_parts(o.path, o.path_len) };
        let wp = w.path.as_ref().unwrap().strip_prefix(&tr.0).unwrap();
        assert!(Path::new(std::str::from_utf8(p).unwrap()).ends_with(wp));
    }
    // the progress counts of the run
    let mut pr = BkImgProgress::default();
    ok(unsafe { bk_control_progress(c, &mut pr) });
    assert_eq!((pr.total, pr.finished, pr.done, pr.in_flight), (5, 5, 5, 0));
    // the report saved beside the job
    let sp = tc.0.join("report.json");
    let (sp_p, sp_l) = s(sp.to_str().unwrap());
    ok(unsafe { bk_img_report_save(rep, sp_p, sp_l) });
    assert_eq!(std::fs::read_to_string(&sp).unwrap(), want.to_text(&tr.0));
    ok(unsafe { bk_img_report_free(rep) });
    ok(unsafe { bk_img_batch_free(b) });
    ok(unsafe { bk_control_free(c) });
    assert_eq!(live(), l0);
}

fn photo(w: u32, h: u32, seed: u32) -> Raster {
    picture(w, h, seed)
}

const PIPE: &str = r#"{"format": "brightkiln_pipeline", "version": 1, "steps": [
    {"resize": {"fit": [20, 20]}},
    {"overlay": {"image": "logo", "anchor": "top_left"}},
    {"meta": {"set_text": {"key": "Title", "value": "t"}}}
]}"#;

fn c_pipeline(text: &str, src: *const BkImgSources) -> *mut BkImgPipeline {
    let (p, n) = s(text);
    let mut h = null_mut();
    ok(unsafe { bk_img_pipeline_from_text(p, n, null(), 0, src, &mut h) });
    h
}

fn logo_sources() -> (*mut BkImgSources, Sources) {
    let logo = photo(4, 3, 9);
    let mut src = null_mut();
    ok(unsafe { bk_img_sources_new(&mut src) });
    let cl = c_raster(&logo);
    let (n, l) = s("logo");
    ok(unsafe { bk_img_sources_add_image(src, n, l, cl) });
    ok(unsafe { bk_img_raster_free(cl) });
    let mut r = Sources::default();
    r.image("logo", &logo);
    (src, r)
}

fn rust_pipeline(text: &str, _: &Sources) -> Pipeline {
    // the Rust pipeline with the same picture: "logo" read as a lossless QOI of it
    let enc = imaging::encode(&photo(4, 3, 9), &ImageMeta::default(), &EncodeOptions::Qoi).unwrap();
    let files =
        move |p: &Path| if p == Path::new("logo") { Ok(enc.clone()) } else { Err(std::io::ErrorKind::NotFound.into()) };
    Pipeline::from_text(text, &LoadOptions { files: Some(std::sync::Arc::new(files)), ..LoadOptions::default() })
        .unwrap()
}

#[test]
fn pipelines_from_text_step_by_step_and_applied() {
    let _g = serial();
    let l0 = live();
    let (src, rsrc) = logo_sources();
    let p = c_pipeline(PIPE, src);
    let rp = rust_pipeline(PIPE, &rsrc);
    let mut n = 0;
    ok(unsafe { bk_img_pipeline_step_count(p, &mut n) });
    assert_eq!(n, 3);
    let name = grab(|b, c, l| unsafe { bk_img_pipeline_step_name(p, 1, b, c, l) });
    assert_eq!(name, "overlay");
    let (mut d, mut dl) = (null_mut(), 0usize);
    ok(unsafe { bk_img_pipeline_step_text(p, 1, &mut d, &mut dl) });
    assert_eq!(take_text(d, dl), r#"{"overlay": {"image": "logo", "anchor": "top_left"}}"#);
    ok(unsafe { bk_img_pipeline_to_text(p, null(), 0, &mut d, &mut dl) });
    assert_eq!(take_text(d, dl), rp.to_text("".as_ref()).unwrap());
    // applied: Rust's raster and metadata
    let img = photo(37, 23, 1);
    let cr = c_raster(&img);
    let mut out = BkImgImage { raster: null_mut(), meta: null_mut() };
    ok(unsafe { bk_img_pipeline_apply(p, cr, null(), null(), 0, null(), &mut out) });
    let want = rp.apply(&img, &ImageMeta::default(), &ApplyOptions::default()).unwrap();
    assert_eq!(rust_raster(out.raster), want.raster);
    let mut k = 0;
    ok(unsafe { bk_img_meta_text_count(out.meta, &mut k) });
    assert_eq!(k, 1);
    ok(unsafe { bk_img_raster_free(out.raster) });
    ok(unsafe { bk_img_meta_free(out.meta) });
    // edited: a step inserted (its picture from other sources, recorded), one removed
    let (s2, _) = logo_sources();
    let (t, tl) = s(r#"{"alpha_from_grey": {"grey": "logo"}}"#);
    assert_eq!(unsafe { bk_img_pipeline_insert_step(p, 9, t, tl, s2) }, BK_ERR_INVALID);
    ok(unsafe { bk_img_pipeline_insert_step(p, 3, t, tl, s2) });
    ok(unsafe { bk_img_pipeline_remove_step(p, 0) });
    assert_eq!(unsafe { bk_img_pipeline_remove_step(p, 3) }, BK_ERR_INVALID);
    ok(unsafe { bk_img_pipeline_step_text(p, 2, &mut d, &mut dl) });
    assert_eq!(take_text(d, dl), r#"{"alpha_from_grey": {"grey": "logo"}}"#);
    // the error names the step: the grey image is 4 x 3, the picture 37 x 23
    assert_eq!(unsafe { bk_img_pipeline_apply(p, cr, null(), null(), 0, null(), &mut out) }, BK_ERR_INVALID);
    assert_eq!(message(), "step 2 (alpha_from_grey): the grey image has the image's size");
    // apply options: limits for animations
    let mut anim = AnimatedRaster::new(8, 8);
    for k in 0..3 {
        anim.frames.push(AnimFrame::new(photo(8, 8, k), Delay::from_ms(40)));
    }
    let png = imaging::encode_animated(&anim, &EncodeOptions::from_text(r#"{"png": {}}"#).unwrap()).unwrap();
    let mut da = std::mem::MaybeUninit::<BkImgDecodedAnim>::uninit();
    ok(unsafe { bk_img_decode_animated(png.as_ptr(), png.len(), null(), 0, null(), da.as_mut_ptr()) });
    let da = unsafe { da.assume_init() };
    let ra = imaging::decode_animated(&png, &Default::default()).unwrap().animation;
    let p2 = c_pipeline(r#"{"format": "brightkiln_pipeline", "version": 1, "steps": [{"invert": {}}]}"#, null());
    let mut oa = null_mut();
    ok(unsafe { bk_img_pipeline_apply_animated(p2, da.anim, null(), 0, null(), &mut oa) });
    let rp2 = Pipeline::new()
        .then(Step::from_text(r#"{"invert": {}}"#, &Default::default(), &mut Sources::default()).unwrap());
    let wa = rp2.apply_animated(&ra, &Default::default()).unwrap();
    let enc = |h: *const BkImgAnim| {
        let (op, ol) = s(r#"{"png": {}}"#);
        let (mut d, mut n) = (null_mut(), 0usize);
        ok(unsafe { bk_img_encode_animated(h, op, ol, null(), &mut d, &mut n) });
        take(d, n)
    };
    assert_eq!(enc(oa), imaging::encode_animated(&wa, &EncodeOptions::from_text(r#"{"png": {}}"#).unwrap()).unwrap());
    let (lt, ll) = s(r#"{"limits": {"max_animation_bytes": 10}}"#);
    let mut oa2 = null_mut();
    assert_eq!(unsafe { bk_img_pipeline_apply_animated(p2, da.anim, lt, ll, null(), &mut oa2) }, BK_ERR_LIMIT);
    let (bt, bl) = s(r#"{"limit": {}}"#);
    assert_eq!(unsafe { bk_img_pipeline_apply_animated(p2, da.anim, bt, bl, null(), &mut oa2) }, BK_ERR_INVALID);
    assert_eq!(error_kind(), BK_IMG_E_TEXT);
    for h in [oa, da.anim] {
        ok(unsafe { bk_img_anim_free(h) });
    }
    // text errors carry their place; a pipeline document that is a batch is refused
    let mut bad = null_mut();
    let (gt, gl) = s(GOLDEN);
    assert_eq!(unsafe { bk_img_pipeline_from_text(gt, gl, null(), 0, null(), &mut bad) }, BK_ERR_INVALID);
    assert!(message().contains("expected format \"brightkiln_pipeline\""), "{}", message());
    for h in [p, p2] {
        ok(unsafe { bk_img_pipeline_free(h) });
    }
    for h in [src, s2] {
        ok(unsafe { bk_img_sources_free(h) });
    }
    ok(unsafe { bk_img_raster_free(cr) });
    assert_eq!(live(), l0);
}

/// What a custom C step counts.
struct Calls {
    n: AtomicUsize,
    released: AtomicUsize,
    threads: Mutex<HashSet<std::thread::ThreadId>>,
    fail: bool,
}

unsafe extern "C" fn invert_step(
    user: *mut c_void,
    r: *const BkImgRaster,
    m: *const BkImgMeta,
    out: *mut BkImgImage,
) -> i32 {
    let c = unsafe { &*(user as *const Calls) };
    let first = c.n.fetch_add(1, Ordering::SeqCst) == 0;
    c.threads.lock().unwrap().insert(std::thread::current().id());
    if first && !c.fail {
        // on a busy machine one thread could do all the pictures before another starts: the first waits for a second
        let since = std::time::Instant::now();
        while c.threads.lock().unwrap().len() < 2 && since.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    if c.fail {
        let msg = "nope";
        unsafe { bk_img_set_error(BK_IMG_E_FORMAT, msg.as_ptr() as *const c_char, msg.len()) };
        return BK_ERR_DECODE;
    }
    let (t, tl) = s(r#"{"invert": {}}"#);
    unsafe { bk_img_apply(r, m, t, tl, null(), null(), out) }
}

unsafe extern "C" fn release(user: *mut c_void) {
    let c = unsafe { &*(user as *const Calls) };
    c.released.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn plain_fail(_: *mut c_void, _: *const BkImgRaster, _: *const BkImgMeta, _: *mut BkImgImage) -> i32 {
    -4
}

#[derive(Default)]
struct Seen {
    items: Mutex<Vec<(usize, u32, String)>>,
    stop_at: Option<usize>,
}

unsafe extern "C" fn on_item(user: *mut c_void, item: *const BkImgItem) -> i32 {
    let s = unsafe { &*(user as *const Seen) };
    let it = unsafe { &*item };
    let err = if it.error.is_null() {
        String::new()
    } else {
        String::from_utf8(unsafe { std::slice::from_raw_parts(it.error, it.error_len) }.to_vec()).unwrap()
    };
    s.items.lock().unwrap().push((it.index, it.status, err));
    i32::from(s.stop_at == Some(it.index))
}

fn memory_batch(p: *const BkImgPipeline, n: u32) -> (*mut BkImgBatch, Batch) {
    let mut b = null_mut();
    ok(unsafe { bk_img_batch_new(p, &mut b) });
    let mut rb = Batch::new(Pipeline::new(), Output::Memory);
    for k in 0..n {
        let img = photo(30 + k, 20, k);
        let name = format!("img{k}.png");
        let (np, nl) = s(&name);
        if k % 2 == 0 {
            let cr = c_raster(&img);
            ok(unsafe { bk_img_batch_add_input_raster(b, np, nl, cr, null()) });
            ok(unsafe { bk_img_raster_free(cr) });
            rb.inputs.push(Input::Image { name, raster: img, meta: ImageMeta::default() });
        } else {
            let bytes = imaging::encode(&img, &ImageMeta::default(), &EncodeOptions::Qoi).unwrap();
            ok(unsafe { bk_img_batch_add_input_bytes(b, np, nl, bytes.as_ptr(), bytes.len()) });
            rb.inputs.push(Input::Bytes { name, bytes });
        }
    }
    (b, rb)
}

#[test]
fn memory_runs_callbacks_custom_steps_and_cancelling() {
    let _g = serial();
    let l0 = live();
    let calls = Box::new(Calls {
        n: AtomicUsize::new(0),
        released: AtomicUsize::new(0),
        threads: Mutex::new(HashSet::new()),
        fail: false,
    });
    let user = &*calls as *const Calls as *mut c_void;
    let p =
        c_pipeline(r#"{"format": "brightkiln_pipeline", "version": 1, "steps": [{"resize": {"scale": 0.5}}]}"#, null());
    let step = BkImgCustomStep { run: Some(invert_step), release: Some(release), user };
    let (nm, nl) = s("mine");
    ok(unsafe { bk_img_pipeline_insert_custom(p, 1, nm, nl, &step) });
    let name = grab(|b, c, l| unsafe { bk_img_pipeline_step_name(p, 1, b, c, l) });
    assert_eq!(name, "mine");
    let (mut d, mut dl) = (null_mut(), 0usize);
    assert_eq!(unsafe { bk_img_pipeline_to_text(p, null(), 0, &mut d, &mut dl) }, BK_ERR_INVALID);
    assert!(message().contains("custom step \"mine\" has no text form"), "{}", message());
    let (b, mut rb) = memory_batch(p, 8);
    rb.pipeline = Pipeline::new()
        .then(Step::from_text(r#"{"resize": {"scale": 0.5}}"#, &Default::default(), &mut Sources::default()).unwrap())
        .then(Step::from_text(r#"{"invert": {}}"#, &Default::default(), &mut Sources::default()).unwrap());
    let seen = Seen::default();
    let c = new_control(4);
    let (op, ol) = s(r#"{"in_flight": 4}"#);
    let mut rep = null_mut();
    ok(unsafe { bk_img_batch_run(b, op, ol, c, Some(on_item), &seen as *const Seen as *mut c_void, &mut rep) });
    let want = rb.run(&RunOptions { threads: 4, in_flight: 4, ..Default::default() });
    // the custom step ran once per item, on worker threads; the callback in item order
    assert_eq!(calls.n.load(Ordering::SeqCst), 8);
    assert!(calls.threads.lock().unwrap().len() >= 2);
    assert!(!calls.threads.lock().unwrap().contains(&std::thread::current().id()));
    let order: Vec<usize> = seen.items.lock().unwrap().iter().map(|x| x.0).collect();
    assert_eq!(order, (0..8).collect::<Vec<_>>());
    // the bytes Rust's memory outputs hold (the C step inverts as the invert step does)
    for (i, wi) in want.items.iter().enumerate() {
        let wb = wi.outputs[0].bytes.as_ref().unwrap();
        let (mut d, mut n) = (null_mut(), 0usize);
        ok(unsafe { bk_img_report_item_output_bytes(rep, i, 0, &mut d, &mut n) });
        assert_eq!(&take(d, n), wb, "item {i}");
        ok(unsafe { bk_img_report_take_output_bytes(rep, i, 0, &mut d, &mut n) });
        assert_eq!(&take(d, n), wb);
        assert_eq!(unsafe { bk_img_report_take_output_bytes(rep, i, 0, &mut d, &mut n) }, BK_ERR_INVALID);
        let mut o = std::mem::MaybeUninit::<BkImgOutput>::uninit();
        ok(unsafe { bk_img_report_item_output(rep, i, 0, o.as_mut_ptr()) });
        let o = unsafe { o.assume_init() };
        assert_eq!((o.has_bytes, o.path_len), (0, 0));
        assert_eq!(
            unsafe { std::slice::from_raw_parts(o.name, o.name_len) },
            wi.outputs[0].name.as_deref().unwrap().as_bytes()
        );
    }
    ok(unsafe { bk_img_report_free(rep) });

    // cancelled from the callback at item 2: later items are not written
    let stop = Seen { stop_at: Some(2), ..Seen::default() };
    ok(unsafe { bk_img_batch_run(b, op, ol, c, Some(on_item), &stop as *const Seen as *mut c_void, &mut rep) });
    let mut t = BkImgTotals::default();
    ok(unsafe { bk_img_report_totals(rep, &mut t) });
    assert_eq!((t.cancelled, t.done, t.not_run + t.done + t.failed), (1, 3, 8), "{t:?}");
    assert_eq!(unsafe { bk_control_cancelled(c) }, 1, "the callback's stop sets the control's flag");
    // a cancelled control stops the next run before it starts
    let mut rep2 = null_mut();
    assert_eq!(unsafe { bk_img_batch_run(b, op, ol, c, None, null_mut(), &mut rep2) }, BK_ERR_CANCELLED);
    ok(unsafe { bk_control_reset(c) });
    ok(unsafe { bk_img_report_free(rep) });

    // a failing step: the item's error, its kind and the step
    let failing = Box::new(Calls {
        fail: true,
        n: AtomicUsize::new(0),
        released: AtomicUsize::new(0),
        threads: Mutex::new(HashSet::new()),
    });
    let fs = BkImgCustomStep {
        run: Some(invert_step),
        release: Some(release),
        user: &*failing as *const Calls as *mut c_void,
    };
    let p3 = c_pipeline(r#"{"format": "brightkiln_pipeline", "version": 1, "steps": [{"invert": {}}]}"#, null());
    ok(unsafe { bk_img_pipeline_insert_custom(p3, 1, nm, nl, &fs) });
    let plain = BkImgCustomStep { run: Some(plain_fail), release: None, user: null_mut() };
    let (pn, pl) = s("plain");
    ok(unsafe { bk_img_pipeline_insert_custom(p3, 0, pn, pl, &plain) });
    ok(unsafe { bk_img_batch_set_pipeline(b, p3) });
    let seen3 = Seen::default();
    ok(unsafe {
        bk_img_batch_run(b, null(), 0, null(), Some(on_item), &seen3 as *const Seen as *mut c_void, &mut rep)
    });
    let mut it = std::mem::MaybeUninit::<BkImgItem>::uninit();
    ok(unsafe { bk_img_report_item(rep, 0, it.as_mut_ptr()) });
    let it = unsafe { it.assume_init() };
    let err = unsafe { std::slice::from_raw_parts(it.error, it.error_len) };
    assert_eq!((it.status, it.step, it.error_kind), (BK_IMG_ITEM_FAILED, 0, BK_IMG_E_INVALID));
    assert_eq!(std::str::from_utf8(err).unwrap(), "step 0 (plain): the custom step returned -4");
    assert_eq!(seen3.items.lock().unwrap()[0].2, "step 0 (plain): the custom step returned -4");
    ok(unsafe { bk_img_report_free(rep) });
    ok(unsafe { bk_img_pipeline_remove_step(p3, 0) });
    ok(unsafe { bk_img_batch_set_pipeline(b, p3) });
    ok(unsafe { bk_img_batch_run(b, null(), 0, null(), None, null_mut(), &mut rep) });
    let mut it = std::mem::MaybeUninit::<BkImgItem>::uninit();
    ok(unsafe { bk_img_report_item(rep, 1, it.as_mut_ptr()) });
    let it = unsafe { it.assume_init() };
    let err = unsafe { std::slice::from_raw_parts(it.error, it.error_len) };
    assert_eq!((it.step, it.error_kind), (1, BK_IMG_E_FORMAT));
    assert_eq!(std::str::from_utf8(err).unwrap(), "step 1 (mine): nope");
    ok(unsafe { bk_img_report_free(rep) });

    // release: once each, when the last pipeline or batch holding the step is gone
    // (the batch was given p3, so only p holds the first step; p3 and the batch hold the failing one)
    ok(unsafe { bk_img_pipeline_free(p) });
    assert_eq!(calls.released.load(Ordering::SeqCst), 1);
    ok(unsafe { bk_img_pipeline_free(p3) });
    assert_eq!(failing.released.load(Ordering::SeqCst), 0, "the batch still holds the step");
    ok(unsafe { bk_img_batch_free(b) });
    assert_eq!(failing.released.load(Ordering::SeqCst), 1);
    // a null run function: refused, released at once
    let nul = BkImgCustomStep { run: None, release: Some(release), user };
    let p4 = c_pipeline(r#"{"format": "brightkiln_pipeline", "version": 1, "steps": []}"#, null());
    assert_eq!(unsafe { bk_img_pipeline_insert_custom(p4, 0, nm, nl, &nul) }, BK_ERR_NULL);
    assert_eq!(calls.released.load(Ordering::SeqCst), 2);
    ok(unsafe { bk_img_pipeline_free(p4) });
    ok(unsafe { bk_control_free(c) });
    assert_eq!(live(), l0);
}

#[test]
fn inputs_outputs_and_options_as_text() {
    let _g = serial();
    let l0 = live();
    let t = Tmp::new("io");
    let img = photo(12, 9, 4);
    t.write("in/a.qoi", &imaging::encode(&img, &ImageMeta::default(), &EncodeOptions::Qoi).unwrap());
    t.write("in/b.qoi", &imaging::encode(&photo(8, 8, 5), &ImageMeta::default(), &EncodeOptions::Qoi).unwrap());
    let mut b = null_mut();
    ok(unsafe { bk_img_batch_new(null(), &mut b) });
    let base = t.0.to_str().unwrap();
    let (bp, bl) = s(base);
    let (it, il) = s(r#"{"folder": {"path": "in"}}"#);
    ok(unsafe { bk_img_batch_add_input(b, it, il, bp, bl) });
    let (ot, ol) = s(r#"{"folder": {"path": "out", "template": "{stem}.png"}}"#);
    ok(unsafe { bk_img_batch_set_output(b, ot, ol, bp, bl) });
    let (mut d, mut dl) = (null_mut(), 0usize);
    ok(unsafe { bk_img_batch_to_text(b, bp, bl, &mut d, &mut dl) });
    let text = take_text(d, dl);
    assert!(text.contains(r#"{"folder": {"path": "in"}}"#) && text.contains(r#""path": "out""#), "{text}");
    let mut rep = null_mut();
    let (dr, drl) = s(r#"{"dry_run": "plan"}"#);
    ok(unsafe { bk_img_batch_run(b, dr, drl, null(), None, null_mut(), &mut rep) });
    let mut tt = BkImgTotals::default();
    ok(unsafe { bk_img_report_totals(rep, &mut tt) });
    assert_eq!((tt.items, tt.planned), (2, 2));
    assert!(!t.0.join("out").exists());
    ok(unsafe { bk_img_report_free(rep) });
    ok(unsafe { bk_img_batch_run(b, null(), 0, null(), None, null_mut(), &mut rep) });
    assert_eq!(listing(&t.0.join("out")), ["a.png", "b.png"]);
    let rt = report_text(rep, &t.0);
    assert!(rt.starts_with("{\n  \"format\": \"brightkiln_report\",\n  \"version\": 1,\n"), "{rt}");
    assert!(rt.contains("\"path\": \"in/a.qoi\"") && rt.contains("\"error_kind\": null"), "{rt}");
    ok(unsafe { bk_img_report_free(rep) });
    // inputs in memory have no text form
    let (np, nl) = s("x.png");
    ok(unsafe { bk_img_batch_add_input_bytes(b, np, nl, [1u8].as_ptr(), 1) });
    assert_eq!(unsafe { bk_img_batch_to_text(b, bp, bl, &mut d, &mut dl) }, BK_ERR_INVALID);
    assert!(message().contains("an input of bytes (\"x.png\") has no text form"), "{}", message());
    ok(unsafe { bk_img_batch_clear_inputs(b) });
    let mut count = 9;
    ok(unsafe { bk_img_batch_input_count(b, &mut count) });
    assert_eq!(count, 0);
    // option text errors, with their place
    for (txt, msg) in [
        (r#"{"threads": 2}"#, "unknown key \"threads\""),
        (r#"{"dry_run": "maybe"}"#, "unknown dry run \"maybe\""),
        (r#"{"in_flight": -1}"#, "expected a whole number"),
    ] {
        let (p, n) = s(txt);
        assert_eq!(unsafe { bk_img_batch_run(b, p, n, null(), None, null_mut(), &mut rep) }, BK_ERR_INVALID, "{txt}");
        assert_eq!(error_kind(), BK_IMG_E_TEXT);
        assert!(message().contains(msg), "{txt}: {}", message());
    }
    let (p, n) = s(r#"{"file": 3}"#);
    assert_eq!(unsafe { bk_img_batch_add_input(b, p, n, null(), 0) }, BK_ERR_INVALID);
    let (p, n) = s(r#""disk""#);
    assert_eq!(unsafe { bk_img_batch_set_output(b, p, n, null(), 0) }, BK_ERR_INVALID);
    // a run that cannot start: a report saying why
    let (it, il) = s(r#"{"file": "missing.png"}"#);
    ok(unsafe { bk_img_batch_add_input(b, it, il, bp, bl) });
    ok(unsafe { bk_img_batch_run(b, null(), 0, null(), None, null_mut(), &mut rep) });
    ok(unsafe { bk_img_report_totals(rep, &mut tt) });
    let e = grab(|bf, cp, l| unsafe { bk_img_report_error(rep, bf, cp, l) });
    let want = Batch::new(Pipeline::new(), Output::Memory)
        .input(Input::File(t.0.join("missing.png")))
        .run(&Default::default());
    assert_eq!(tt.failed + tt.has_error as usize, want.totals.failed + want.error.is_some() as usize);
    let _ = e;
    ok(unsafe { bk_img_report_free(rep) });
    // hostile arguments
    assert_eq!(unsafe { bk_img_batch_run(null(), null(), 0, null(), None, null_mut(), &mut rep) }, BK_ERR_NULL);
    assert_eq!(unsafe { bk_img_batch_run(b, null(), 0, null(), None, null_mut(), null_mut()) }, BK_ERR_NULL);
    assert_eq!(unsafe { bk_img_report_item(DEAD_HANDLE as *const BkImgReport, 0, std::ptr::null_mut()) }, BK_ERR_NULL);
    let mut item = std::mem::MaybeUninit::<BkImgItem>::uninit();
    assert_eq!(unsafe { bk_img_report_item(DEAD_HANDLE as *const BkImgReport, 0, item.as_mut_ptr()) }, BK_ERR_HANDLE);
    let mut pp = null_mut();
    assert_eq!(unsafe { bk_img_pipeline_from_text(null(), 0, null(), 0, null(), &mut pp) }, BK_ERR_INVALID);
    let mut pr = BkImgProgress::default();
    assert_eq!(unsafe { bk_control_progress(null(), &mut pr) }, BK_ERR_NULL);
    ok(unsafe { bk_img_batch_free(b) });
    for h in [null_mut(), null_mut()] {
        ok(unsafe { bk_img_batch_free(h) });
        ok(unsafe { bk_img_report_free(h as *mut BkImgReport) });
        ok(unsafe { bk_img_pipeline_free(h as *mut BkImgPipeline) });
    }
    assert_eq!(live(), l0);
    let _: Option<PathBuf> = None;
}

/// The FNV-1a `tests/c/imaging_batch_smoke.c` checks: its 37 x 23 picture (the C smoke tests' pixels) through a
/// resize to 10 x 7 and an invert, written to memory (PNG, the default for an image in memory).
const SMOKE_OUT: u64 = 0x7e63_9a2d_2d57_709f;

#[test]
fn the_c_smoke_test_value() {
    let _g = serial();
    let mut px = Vec::new();
    for y in 0..23u32 {
        for x in 0..37u32 {
            px.extend_from_slice(&[(x * 7 + y) as u8, (y * 11) as u8, (x * y) as u8, (255 - x * 3) as u8]);
        }
    }
    let img = Raster::from_bytes(37, 23, PixelFormat::RGBA8, &px).unwrap();
    let mut b = Batch::new(Pipeline::new(), Output::Memory);
    b.pipeline.steps.push(
        Step::from_text(r#"{"resize": {"exact": [10, 7]}}"#, &Default::default(), &mut Sources::default()).unwrap(),
    );
    b.pipeline.steps.push(Step::from_text(r#"{"invert": {}}"#, &Default::default(), &mut Sources::default()).unwrap());
    b.inputs.push(Input::Image { name: "a.png".into(), raster: img, meta: ImageMeta::default() });
    let r = b.run(&Default::default());
    let bytes = r.items[0].outputs[0].bytes.as_ref().unwrap();
    let h = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x0100_0000_01b3));
    assert_eq!(h, SMOKE_OUT, "0x{h:016x}");
}
