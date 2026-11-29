//! Filters and previews through C against Rust (0.34 2e2): the same filters made with `bk_img_doc_filter` and with
//! `History::filter` give the same documents (as `.bkimage` bytes) and steps, and undo goes back to the start;
//! previews through `bk_img_doc_preview` show and apply the pixels Rust's do, report progress and state, cancel,
//! refuse a changed document, and free their threads; the calls check their handles and values.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::batch::{Pipeline, Step};
use brightkiln::imaging::doc::{Combine, Content, Document, Filter, History, LayerId, SelectOp};
use brightkiln::imaging::filter::{GaussianBlur, Median};
use brightkiln::imaging::Depth;
use brightkiln::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|p| p.into_inner())
}

fn message() -> String {
    let mut buf = vec![0u8; 2048];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn ok(code: i32) {
    assert_eq!(code, BK_OK, "{}", message());
}

unsafe fn take(data: *mut u8, len: usize) -> Vec<u8> {
    let v = std::slice::from_raw_parts(data, len).to_vec();
    bk_buffer_free(data, len);
    v
}

unsafe fn c_doc(d: &Document) -> *mut BkImgDoc {
    let f = d.to_bkimage(&Default::default()).unwrap();
    let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
    ok(bk_img_doc_load(f.as_ptr(), f.len(), null(), 0, null(), &mut l));
    l.doc
}

unsafe fn c_bytes(h: *mut BkImgDoc) -> Vec<u8> {
    let (mut data, mut len) = (null_mut(), 0);
    ok(bk_img_doc_to_bkimage(h, null(), 0, null(), &mut data, &mut len));
    take(data, len)
}

unsafe fn c_steps(h: *mut BkImgDoc) -> Vec<String> {
    let mut info = std::mem::zeroed::<BkImgHistoryInfo>();
    ok(bk_img_doc_history_info(h, &mut info));
    (0..info.undo_steps + info.redo_steps)
        .map(|i| {
            let mut buf = [0u8; 64];
            let mut n = 0;
            ok(bk_img_doc_history_step(h, i, buf.as_mut_ptr(), buf.len(), &mut n, null_mut()));
            String::from_utf8_lossy(&buf[..n]).into_owned()
        })
        .collect()
}

/// A C pipeline of a Rust one, through its text.
unsafe fn c_pipe(p: &Pipeline) -> *mut BkImgPipeline {
    let t = p.to_text(std::path::Path::new("")).unwrap();
    let mut h = null_mut();
    ok(bk_img_pipeline_from_text(t.as_ptr() as *const c_char, t.len(), null(), 0, null(), &mut h));
    h
}

unsafe fn raster_bytes(r: *mut BkImgRaster) -> Vec<u8> {
    let (mut w, mut h) = (0, 0);
    let mut f = std::mem::zeroed::<BkImgPixelFormat>();
    ok(bk_img_raster_info(r, &mut w, &mut h, &mut f));
    let stride = w as usize * 8; // RGBA16 documents
    let mut buf = vec![0u8; stride * h as usize];
    ok(bk_img_raster_read(r, null(), &f, buf.as_mut_ptr(), buf.len(), stride));
    buf
}

fn start(seed: u64) -> (Document, LayerId) {
    let mut d = doc_fix::random_doc(seed, 300, 280, Depth::U16, 3);
    let mut rng = doc_fix::Lcg(seed);
    let pic = doc_fix::picture(&mut rng, 280, 270, Depth::U16, false);
    let id = d.push(brightkiln::imaging::doc::Layer::pixels_at("photo", pic, 10, 5)).unwrap();
    let g = doc_fix::grey(&mut rng, 200, 150, Depth::U16);
    d.edit(id, |l| l.mask = Some(brightkiln::imaging::doc::LayerMask::new(g, 30, 40))).unwrap();
    for i in d.ids() {
        d.edit(i, |l| l.locked = false).unwrap();
    }
    d.select(SelectOp::Ellipse { x: 20.0, y: 15.5, w: 240.0, h: 200.0, antialias: true }, Combine::Replace).unwrap();
    (d, id)
}

#[test]
fn c_filters_match_rust() {
    let _g = serial();
    for seed in 0..4u64 {
        let (d, id) = start(seed);
        let mut h = History::new(d.clone(), Default::default());
        h.set_threads(1);
        let mut rng = doc_fix::Lcg(seed + 9);
        unsafe {
            let c = c_doc(&d);
            ok(bk_img_doc_history_on(c, null()));
            ok(bk_img_doc_set_threads(c, 3));
            for k in 0..4 {
                let p = doc_fix::filter_steps(&mut rng);
                let mask = k % 2 == 1;
                let mut f = Filter::new(id, p.clone());
                f.mask = mask;
                let cp = c_pipe(&p);
                let rc = bk_img_doc_filter(c, id.get(), mask as u8, cp);
                let rr = h.filter(f);
                assert_eq!(rc == BK_OK, rr.is_ok(), "seed {seed} filter {k}: {} / {rr:?}", message());
                ok(bk_img_pipeline_free(cp));
            }
            assert_eq!(c_bytes(c), h.document().to_bkimage(&Default::default()).unwrap(), "seed {seed}");
            let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
            assert_eq!(c_steps(c), names);
            while h.can_undo() {
                assert_eq!(bk_img_doc_undo(c), 1);
                h.undo().unwrap();
            }
            assert_eq!(c_bytes(c), d.to_bkimage(&Default::default()).unwrap());
            ok(bk_img_doc_free(c));
        }
    }
}

#[test]
fn c_previews_show_and_apply_rusts_pixels() {
    let _g = serial();
    let (d, id) = start(7);
    let p = Pipeline { steps: vec![Step::GaussianBlur(GaussianBlur::new(3.0))], ..Pipeline::default() };
    let mut h = History::new(d.clone(), Default::default());
    let rp = h.preview(Filter::new(id, p.clone()), None).unwrap();
    let shown = rp.document(h.document()).unwrap().flatten(&Default::default()).unwrap().to_bytes();
    h.apply_preview(&rp).unwrap();
    unsafe {
        let live = bk_img_preview_live_handles();
        let c = c_doc(&d);
        ok(bk_img_doc_history_on(c, null()));
        let cp = c_pipe(&p);
        let mut pv = null_mut();
        ok(bk_img_doc_preview(c, id.get(), 0, cp, null(), &mut pv));
        assert_eq!(bk_img_preview_live_handles(), live + 1);
        let mut state = 0;
        ok(bk_img_preview_wait(pv, -1, &mut state));
        assert_eq!(state, BK_IMG_PREVIEW_DONE);
        let (mut done, mut total) = (0, 0);
        ok(bk_img_preview_progress(pv, &mut done, &mut total));
        assert_eq!((done, total), (2, 2)); // the canvas tiles the ellipse reaches
        let mut cur = 0;
        ok(bk_img_preview_is_current(pv, c, &mut cur));
        assert_eq!(cur, 1);
        let mut r = null_mut();
        ok(bk_img_preview_render(pv, c, null(), null(), &mut r));
        assert!(raster_bytes(r) == shown);
        ok(bk_img_raster_free(r));
        ok(bk_img_doc_apply_preview(c, pv));
        assert_eq!(c_bytes(c), h.document().to_bkimage(&Default::default()).unwrap());
        assert_eq!(c_steps(c), ["gaussian blur"]);
        // the document changed: refused
        ok(bk_img_preview_is_current(pv, c, &mut cur));
        assert_eq!(cur, 0);
        assert_ne!(bk_img_doc_apply_preview(c, pv), BK_OK);
        assert!(message().contains("changed"), "{}", message());
        ok(bk_img_preview_free(pv));

        // a region, then cancelled and newer previews
        let slow =
            Pipeline { steps: vec![Step::Median(Median { radius: 9, ..Median::default() })], ..Default::default() };
        let sp = c_pipe(&slow);
        let region = BkImgRect { x: 0, y: 0, w: 100, h: 100 };
        let mut a = null_mut();
        ok(bk_img_doc_preview(c, id.get(), 0, sp, &region, &mut a));
        let mut b = null_mut();
        ok(bk_img_doc_preview(c, id.get(), 1, sp, null(), &mut b)); // cancels a
        ok(bk_img_preview_wait(a, -1, &mut state));
        assert!(state == BK_IMG_PREVIEW_CANCELLED || state == BK_IMG_PREVIEW_DONE);
        ok(bk_img_preview_cancel(b));
        ok(bk_img_preview_wait(b, 5000, &mut state));
        assert!(state == BK_IMG_PREVIEW_CANCELLED || state == BK_IMG_PREVIEW_DONE);
        if state == BK_IMG_PREVIEW_CANCELLED {
            let before = c_bytes(c);
            assert_ne!(bk_img_doc_apply_preview(c, b), BK_OK);
            assert_eq!(c_bytes(c), before);
            let mut r = null_mut();
            assert_ne!(bk_img_preview_render(b, c, null(), null(), &mut r), BK_OK);
        }
        // freed while running: cancelled and joined
        let mut e = null_mut();
        ok(bk_img_doc_preview(c, id.get(), 0, sp, null(), &mut e));
        ok(bk_img_preview_wait(e, 0, &mut state));
        ok(bk_img_preview_free(e));
        ok(bk_img_preview_free(a));
        ok(bk_img_preview_free(b));
        assert_eq!(bk_img_preview_live_handles(), live);
        ok(bk_img_pipeline_free(sp));
        ok(bk_img_pipeline_free(cp));
        ok(bk_img_doc_free(c));
    }
}

#[test]
fn c_filter_calls_check_their_values() {
    let _g = serial();
    let (d, id) = start(3);
    let group = d.ids().into_iter().find(|&i| matches!(d.layer(i).unwrap().content, Content::Group { .. }));
    unsafe {
        let c = c_doc(&d);
        let before = c_bytes(c);
        let blur = Pipeline { steps: vec![Step::GaussianBlur(GaussianBlur::new(1.0))], ..Default::default() };
        let cp = c_pipe(&blur);
        let resize = c_pipe(&Pipeline {
            steps: vec![Step::Resize {
                size: brightkiln::imaging::batch::Size::Exact(5, 5),
                only_shrink: false,
                options: Default::default(),
            }],
            ..Default::default()
        });
        let empty = c_pipe(&Pipeline::default());
        assert_ne!(bk_img_doc_filter(null_mut(), id.get(), 0, cp), BK_OK);
        assert_ne!(bk_img_doc_filter(c, id.get(), 0, null()), BK_OK);
        assert_ne!(bk_img_doc_filter(c, 9999, 0, cp), BK_OK);
        assert_ne!(bk_img_doc_filter(c, id.get(), 0, resize), BK_OK);
        assert!(message().contains("resize"), "{}", message());
        assert_ne!(bk_img_doc_filter(c, id.get(), 0, empty), BK_OK);
        if let Some(g) = group {
            assert_ne!(bk_img_doc_filter(c, g.get(), 0, cp), BK_OK);
        }
        let mut pv = null_mut();
        assert_ne!(bk_img_doc_preview(c, id.get(), 0, resize, null(), &mut pv), BK_OK);
        assert!(pv.is_null());
        assert_ne!(bk_img_doc_preview(c, id.get(), 0, cp, null(), null_mut()), BK_OK);
        let bad = BkImgRect { x: u32::MAX, y: 0, w: 1, h: 1 };
        assert_ne!(bk_img_doc_preview(c, id.get(), 0, cp, &bad, &mut pv), BK_OK);
        let mut state = 0;
        assert_ne!(bk_img_preview_state(null(), &mut state), BK_OK);
        assert_ne!(bk_img_preview_wait(null(), 0, &mut state), BK_OK);
        assert_ne!(bk_img_preview_cancel(null()), BK_OK);
        assert_ne!(bk_img_doc_apply_preview(c, null()), BK_OK);
        ok(bk_img_doc_preview(c, id.get(), 0, cp, null(), &mut pv));
        assert_ne!(bk_img_preview_state(pv, null_mut()), BK_OK);
        ok(bk_img_preview_progress(pv, null_mut(), null_mut()));
        ok(bk_img_preview_free(pv));
        assert_ne!(bk_img_preview_state(pv, &mut state), BK_OK); // freed
        ok(bk_img_preview_free(null_mut()));
        assert_eq!(c_bytes(c), before);
        for p in [cp, resize, empty] {
            ok(bk_img_pipeline_free(p));
        }
        ok(bk_img_doc_free(c));
    }
}
