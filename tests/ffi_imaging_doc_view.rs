//! Canvas views and render caches through C against Rust (0.34 3a3): `bk_img_view_*` views give Rust's `View`
//! pixels byte for byte at many zooms, pans, scales and settings on `doc_fix` documents of every kind of layer, with
//! and without a selection; the mapping, zoom steps and fits agree; settings text round trips and bad text is
//! refused at its place; drawing is polled, waited with timeouts, cancelled and replaced, from other threads too,
//! with the document handle changed or freed meanwhile, leaving no handles or threads; render caches
//! (`bk_img_cache_*`) are shared by documents, renderers and views and the pyramid's levels drawn as Rust draws them;
//! surfaces, UI images and GPU canvases show the same pixels; hostile values fail cleanly.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::doc::{
    Combine, Content, Document, Grid, Guide, LayerId, Outline, RenderCache, Renderer, SelectOp, View, ViewSettings,
};
use brightkiln::imaging::Depth;
use brightkiln::*;
use doc_fix::{random_doc, Lcg};
use std::os::raw::c_char;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::time::{Duration, Instant};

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

/// A raster's bytes (RGBA, 8 or 16 bits) and size; the raster is freed.
unsafe fn raster_bytes(r: *mut BkImgRaster) -> (u32, u32, Vec<u8>) {
    let (mut w, mut h) = (0, 0);
    let mut f = std::mem::zeroed::<BkImgPixelFormat>();
    ok(bk_img_raster_info(r, &mut w, &mut h, &mut f));
    let bpp = if f.depth == BK_IMG_DEPTH_U16 { 8 } else { 4 };
    let stride = w as usize * bpp;
    let mut buf = vec![0u8; stride * h as usize];
    if !buf.is_empty() {
        ok(bk_img_raster_read(r, null(), &f, buf.as_mut_ptr(), buf.len(), stride));
    }
    ok(bk_img_raster_free(r));
    (w, h, buf)
}

unsafe fn c_new(w: u32, h: u32, scale: f64) -> *mut BkImgView {
    let mut v = null_mut();
    ok(bk_img_view_new(w, h, scale, &mut v));
    v
}

unsafe fn c_render(v: *mut BkImgView, d: *mut BkImgDoc) -> Vec<u8> {
    let mut r = null_mut();
    ok(bk_img_view_render(v, d, &mut r));
    raster_bytes(r).2
}

unsafe fn c_settings(v: *const BkImgView) -> String {
    let (mut data, mut len) = (null_mut(), 0);
    ok(bk_img_view_settings(v, &mut data, &mut len));
    String::from_utf8(take(data, len)).unwrap()
}

unsafe fn set_text(v: *mut BkImgView, t: &str) -> i32 {
    bk_img_view_set_settings(v, t.as_ptr() as *const c_char, t.len())
}

unsafe fn c_origin(v: *const BkImgView) -> (i64, i64) {
    let (mut x, mut y) = (0, 0);
    ok(bk_img_view_origin(v, &mut x, &mut y));
    (x, y)
}

unsafe fn c_zoom(v: *const BkImgView) -> f64 {
    let mut z = 0.0;
    ok(bk_img_view_zoom(v, &mut z));
    z
}

fn selected(doc: &mut Document, seed: u64) {
    let mut rng = Lcg(seed);
    let (w, h) = (doc.width() as f32, doc.height() as f32);
    let op = SelectOp::Ellipse {
        x: rng.unit() * w / 2.0,
        y: rng.unit() * h / 2.0,
        w: w / 2.0 + rng.unit() * w / 3.0,
        h: h / 3.0 + rng.unit() * h / 3.0,
        antialias: true,
    };
    doc.select(op, Combine::Replace).unwrap();
}

fn first_pixels(doc: &Document) -> Option<LayerId> {
    doc.ids().into_iter().find(|&id| matches!(doc.layer(id).unwrap().content, Content::Pixels { .. }))
}

/// The settings of case `k`: text for C, and the same settings and guides for Rust.
fn case(k: u64, doc: &Document) -> (String, ViewSettings, Vec<Guide>) {
    let mut s = ViewSettings::default();
    let mut guides = Vec::new();
    let mut t = Vec::new();
    if k.is_multiple_of(2) {
        s.grid = Some(Grid::new(50.0, 5));
        t.push(r#""grid": {"spacing": 50, "subdivisions": 5}"#.to_string());
    }
    if k % 3 == 1 {
        s.outline = Outline::Static([255, 0, 0]);
        s.edge = None;
        s.checker_size = 3.0;
        s.pixel_grid = Some(2.0);
        t.push(r#""outline": {"static": [255, 0, 0]}, "edge": null, "checker_size": 3, "pixel_grid": 2"#.into());
    }
    if k % 3 == 2 {
        s.outline = Outline::None;
        s.background = [9, 80, 7];
        s.checker_light = [250, 240, 230];
        s.pixel_grid = None;
        t.push(
            r#""outline": "none", "background": [9, 80, 7], "checker_light": [250, 240, 230], "pixel_grid": null"#
                .into(),
        );
    }
    if let Some(id) = first_pixels(doc).filter(|_| k % 4 != 3) {
        s.bounds = Some(id);
        s.bounds_color = [1, 2, 3];
        t.push(format!(r#""bounds": {}, "bounds_color": [1, 2, 3]"#, id.get()));
    }
    if k % 2 == 1 {
        guides = vec![Guide::Vertical(40.5), Guide::Horizontal(77.0), Guide::Vertical(-3.25)];
        t.push(
            r#""guides": [{"vertical": 40.5}, {"horizontal": 77}, {"vertical": -3.25}], "guide_color": [200, 0, 200]"#
                .into(),
        );
        s.guide_color = [200, 0, 200];
    }
    (format!("{{{}}}", t.join(", ")), s, guides)
}

#[test]
fn c_views_give_rusts_pixels() {
    let _g = serial();
    let zooms = [1.0 / 40.0, 0.25, 0.3, 0.5, 0.61, 2.0 / 3.0, 1.0, 1.37, 2.0, 3.0, 8.0, 11.5];
    for seed in 0..6u64 {
        let depth = if seed % 2 == 1 { Depth::U16 } else { Depth::U8 };
        let mut doc = random_doc(seed + 900, 300 + seed as u32 * 40, 200 + seed as u32 * 27, depth, 5);
        if seed % 3 != 2 {
            selected(&mut doc, seed);
        }
        let scale = [1.0, 2.0, 1.5][seed as usize % 3];
        let (vw, vh) = (170 + seed as u32 * 11, 110);
        unsafe {
            let cd = c_doc(&doc);
            let cv = c_new(vw, vh, scale);
            let mut rv = View::new(vw, vh, scale).unwrap();
            ok(bk_img_view_set_threads(cv, 1 + seed as u32 % 3));
            let (text, s, guides) = case(seed, &doc);
            ok(set_text(cv, &text));
            rv.set_settings(s).unwrap();
            rv.set_guides(guides).unwrap();
            ok(bk_img_view_set_ants_phase(cv, seed as u8 * 3 + 8));
            rv.set_ants_phase(seed as u8 * 3 + 8);
            let mut rng = Lcg(seed);
            for &z in &zooms {
                let anchor = [rng.below(100) as f64, rng.below(80) as f64];
                ok(bk_img_view_set_zoom(cv, z, anchor.as_ptr()));
                rv.set_zoom(z, Some((anchor[0], anchor[1]))).unwrap();
                ok(bk_img_view_update(cv, cd));
                rv.update(&doc);
                let (dx, dy) = (rng.below(400) as f64 - 200.0, rng.below(300) as f64 - 150.0);
                ok(bk_img_view_pan_by(cv, dx, dy));
                rv.pan_by(dx, dy).unwrap();
                assert_eq!(c_origin(cv), rv.origin(), "seed {seed} zoom {z}");
                assert_eq!(c_zoom(cv), rv.zoom());
                let want = rv.render(&doc).unwrap().to_bytes();
                assert!(c_render(cv, cd) == want, "seed {seed} zoom {z}: pixels differ");
                // pixels as they are now: the same, exact
                let mut r = null_mut();
                ok(bk_img_view_pixels(cv, &mut r));
                assert!(raster_bytes(r).2 == want);
                let mut st = 0;
                ok(bk_img_view_state(cv, &mut st));
                assert_eq!(st, BK_IMG_VIEW_CURRENT);
                let (mut done, mut total) = (0u64, 0u64);
                ok(bk_img_view_progress(cv, &mut done, &mut total));
                assert_eq!(done, total); // how many depends on what the update before had finished
            }
            ok(bk_img_view_fit(cv, cd));
            rv.fit(&doc);
            assert_eq!((c_zoom(cv), c_origin(cv)), (rv.zoom(), rv.origin()));
            assert!(c_render(cv, cd) == rv.render(&doc).unwrap().to_bytes(), "seed {seed} fit");
            ok(bk_img_view_free(cv));
            ok(bk_img_doc_free(cd));
        }
    }
    assert_eq!(bk_img_view_live_handles(), 0);
    assert_eq!(bk_img_view_live_threads(), 0);
}

#[test]
fn the_mapping_steps_and_fits_are_rusts() {
    let _g = serial();
    let mut doc = random_doc(31, 410, 260, Depth::U8, 3);
    unsafe {
        let cd = c_doc(&doc);
        let cv = c_new(200, 150, 1.5);
        let mut rv = View::new(200, 150, 1.5).unwrap();
        // the steps
        let mut n = 0;
        ok(bk_img_view_zoom_steps(null_mut(), 0, &mut n));
        let mut steps = vec![0.0; n];
        ok(bk_img_view_zoom_steps(steps.as_mut_ptr(), n, &mut n));
        assert_eq!(steps, View::zoom_steps());
        ok(bk_img_view_update(cv, cd));
        rv.update(&doc);
        for (k, n) in [3, -1, 7, 40, -60, 2, -3].into_iter().enumerate() {
            let a = [k as f64 * 17.0, 30.0];
            let ap = if k.is_multiple_of(2) { a.as_ptr() } else { null() };
            ok(bk_img_view_zoom_step(cv, n, ap));
            rv.zoom_step(n, k.is_multiple_of(2).then_some((a[0], a[1]))).unwrap();
            assert_eq!((c_zoom(cv), c_origin(cv)), (rv.zoom(), rv.origin()), "step {n}");
        }
        ok(bk_img_view_actual_pixels(cv, [10.0, 20.0].as_ptr()));
        rv.actual_pixels(Some((10.0, 20.0))).unwrap();
        assert_eq!((c_zoom(cv), c_origin(cv)), (rv.zoom(), rv.origin()));
        ok(bk_img_view_actual_size(cv, null()));
        rv.actual_size(None).unwrap();
        assert_eq!((c_zoom(cv), c_origin(cv)), (rv.zoom(), rv.origin()));
        ok(bk_img_view_set_origin(cv, -77, 41));
        rv.set_origin(-77, 41);
        assert_eq!(c_origin(cv), rv.origin());
        // the mapping both ways
        for (x, y) in [(0.0, 0.0), (13.25, 99.5), (-40.0, 300.0)] {
            let (mut a, mut b) = (0.0, 0.0);
            ok(bk_img_view_to_canvas(cv, x, y, &mut a, &mut b));
            assert_eq!((a, b), rv.to_canvas(x, y));
            ok(bk_img_view_to_screen(cv, x, y, &mut a, &mut b));
            assert_eq!((a, b), rv.to_screen(x, y));
            ok(bk_img_view_to_canvas_px(cv, x, y, &mut a, &mut b));
            assert_eq!((a, b), rv.to_canvas_px(x, y));
            ok(bk_img_view_to_screen_px(cv, x, y, &mut a, &mut b));
            assert_eq!((a, b), rv.to_screen_px(x, y));
            let (mut px, mut py) = (0, 0);
            ok(bk_img_view_pixel_at(cv, x as i64, y as i64, &mut px, &mut py));
            assert_eq!((px, py), rv.pixel_at(x as i64, y as i64));
        }
        // fits
        let r = BkImgRect { x: 30, y: 40, w: 120, h: 50 };
        ok(bk_img_view_fit_rect(cv, cd, &r));
        rv.fit_rect(&doc, Rect { x: 30, y: 40, w: 120, h: 50 }).unwrap();
        assert_eq!((c_zoom(cv), c_origin(cv)), (rv.zoom(), rv.origin()));
        let mut fitted = 7;
        ok(bk_img_view_fit_selection(cv, cd, &mut fitted));
        assert_eq!(fitted, 0); // nothing selected
        assert!(!rv.fit_selection(&doc));
        assert_eq!((c_zoom(cv), c_origin(cv)), (rv.zoom(), rv.origin()));
        selected(&mut doc, 4);
        ok(bk_img_doc_free(cd));
        let cd = c_doc(&doc);
        ok(bk_img_view_fit_selection(cv, cd, &mut fitted));
        assert_eq!(fitted, 1);
        assert!(rv.fit_selection(&doc));
        assert_eq!((c_zoom(cv), c_origin(cv)), (rv.zoom(), rv.origin()));
        let empty = BkImgRect { x: 3, y: 3, w: 0, h: 9 };
        assert_eq!(bk_img_view_fit_rect(cv, cd, &empty), BK_ERR_INVALID);
        assert_eq!(bk_img_view_fit_rect(cv, cd, null()), BK_ERR_NULL);
        // size and scale
        ok(bk_img_view_set_size(cv, 321, 99, 2.0));
        rv.set_size(321, 99, 2.0).unwrap();
        let (mut w, mut h, mut s) = (0, 0, 0.0);
        ok(bk_img_view_size(cv, &mut w, &mut h, &mut s));
        assert_eq!((w, h, s), (321, 99, 2.0));
        assert_eq!((c_zoom(cv), c_origin(cv)), (rv.zoom(), rv.origin()));
        ok(bk_img_view_size(cv, null_mut(), null_mut(), null_mut()));
        ok(bk_img_view_free(cv));
        ok(bk_img_doc_free(cd));
    }
}

#[test]
fn settings_text_round_trips_and_bad_text_is_refused() {
    let _g = serial();
    unsafe {
        let cv = c_new(10, 10, 1.0);
        assert_eq!(c_settings(cv), "{}");
        let t = r#"{"checker_size": 4, "checker_dark": [1, 2, 3], "background": [4, 5, 6], "edge": null, "pixel_grid": 2.5, "pixel_grid_color": [1, 2, 3, 4], "grid": {"spacing": 10, "subdivisions": 2, "color": [9, 9, 9, 9]}, "outline": {"static": [7, 8, 9]}, "bounds": 12, "bounds_color": [3, 3, 3], "guide_color": [4, 4, 4], "guides": [{"vertical": 1.5}, {"horizontal": 2}]}"#;
        ok(set_text(cv, t));
        let back = c_settings(cv);
        ok(set_text(cv, &back));
        assert_eq!(c_settings(cv), back);
        for k in ["\"edge\": null", "\"outline\": {\"static\": [7, 8, 9]}", "\"bounds\": 12", "{\"horizontal\": 2.0}"] {
            assert!(back.contains(k), "{k} in {back}");
        }
        // a key left out takes its default
        ok(set_text(cv, r#"{"outline": "none"}"#));
        assert_eq!(c_settings(cv), r#"{"outline": "none"}"#);
        ok(set_text(cv, ""));
        assert_eq!(c_settings(cv), "{}");
        ok(bk_img_view_set_settings(cv, null(), 0));
        // bad text: refused at its place, nothing changed
        ok(set_text(cv, r#"{"checker_size": 5}"#));
        let five = c_settings(cv);
        assert_eq!(five, r#"{"checker_size": 5.0}"#);
        for (bad, col) in [
            (r#"{"checker_size": 0.5}"#, 18),
            (r#"{"pixel_grid": -1}"#, 16),
            (r#"{"grid": {"subdivisions": 0}}"#, 27),
            (r#"{"bounds": 0}"#, 12),
            (r#"{"outline": "dots"}"#, 13),
            (r#"{"guides": [{"diagonal": 1}]}"#, 13),
            (r#"{"background": [1, 2]}"#, 16),
            (r#"{"colour": [1, 2, 3]}"#, 12),
            (r#"{"checker_size": 4"#, 0),
        ] {
            assert_eq!(set_text(cv, bad), BK_ERR_INVALID, "{bad}");
            let mut kind = 0;
            bk_img_error(&mut kind, null_mut(), null_mut());
            assert_eq!(kind, BK_IMG_E_TEXT, "{bad}");
            let (mut line, mut column) = (0, 0);
            bk_data_error_position(&mut line, &mut column, null_mut());
            if col > 0 {
                assert_eq!((line, column), (1, col), "{bad}: {}", message());
            }
            assert_eq!(c_settings(cv), five, "{bad}");
        }
        // a NaN guide cannot be written as JSON; positions past f64 are refused
        assert_eq!(set_text(cv, r#"{"guides": [{"vertical": 1e999}]}"#), BK_ERR_INVALID);
        let mut p = 0;
        ok(bk_img_view_set_ants_phase(cv, 13));
        ok(bk_img_view_ants_phase(cv, &mut p));
        assert_eq!(p, 5);
        ok(bk_img_view_free(cv));
    }
}

/// A document large enough that drawing it takes a while.
fn big_doc() -> Document {
    random_doc(77, 2400, 1800, Depth::U16, 6)
}

#[test]
fn drawing_is_polled_waited_cancelled_and_replaced() {
    let _g = serial();
    let doc = big_doc();
    unsafe {
        let cd = c_doc(&doc);
        let cv = c_new(1600, 1200, 1.0);
        ok(bk_img_view_set_zoom(cv, 0.37, null()));
        ok(bk_img_view_set_threads(cv, 1));
        ok(bk_img_view_update(cv, cd));
        let mut st = 0;
        ok(bk_img_view_wait(cv, 0, &mut st));
        assert!(st == BK_IMG_VIEW_WORKING || st == BK_IMG_VIEW_CURRENT);
        ok(bk_img_view_wait(cv, 5, null_mut()));
        let (mut done, mut total) = (0, 0);
        ok(bk_img_view_progress(cv, &mut done, &mut total));
        assert!(total > 0 && done <= total);
        // a cancel from another thread ends a wait
        let h = cv as usize;
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            ok(bk_img_view_cancel(h as *mut BkImgView));
        });
        let start = Instant::now();
        ok(bk_img_view_wait(cv, -1, &mut st));
        t.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(60));
        ok(bk_img_view_state(cv, &mut st));
        assert!(st == BK_IMG_VIEW_WORKING || st == BK_IMG_VIEW_CURRENT, "{st}");
        assert_eq!(bk_img_view_live_threads(), 0);
        // other calls work while one thread waits
        ok(bk_img_view_update(cv, cd));
        let t = std::thread::spawn(move || {
            let mut st = 0;
            ok(bk_img_view_wait(h as *mut BkImgView, -1, &mut st));
            st
        });
        for _ in 0..20 {
            ok(bk_img_view_progress(cv, null_mut(), null_mut()));
            assert_eq!(c_zoom(cv), 0.37);
            std::thread::sleep(Duration::from_millis(1));
        }
        // a newer update replaces the drawing the other thread waits on: its wait ends
        ok(bk_img_view_set_zoom(cv, 0.5, null()));
        ok(bk_img_view_update(cv, cd));
        let st = t.join().unwrap();
        assert!(st == BK_IMG_VIEW_WORKING || st == BK_IMG_VIEW_CURRENT, "{st}");
        // then the drawing finishes: exact
        let mut st = 0;
        ok(bk_img_view_wait(cv, -1, &mut st));
        assert_eq!(st, BK_IMG_VIEW_CURRENT);
        ok(bk_img_view_error(cv));
        let mut rv = View::new(1600, 1200, 1.0).unwrap();
        rv.set_zoom(0.5, None).unwrap();
        let want = rv.render(&doc).unwrap().to_bytes();
        let mut r = null_mut();
        ok(bk_img_view_pixels(cv, &mut r));
        assert!(raster_bytes(r).2 == want);
        // a render cancelled from another thread fails as cancelled (or finished first)
        ok(bk_img_view_set_zoom(cv, 0.29, null()));
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(15));
            ok(bk_img_view_cancel(h as *mut BkImgView));
        });
        let mut r = null_mut();
        let code = bk_img_view_render(cv, cd, &mut r);
        t.join().unwrap();
        if code == BK_OK {
            raster_bytes(r);
        } else {
            assert_eq!(code, BK_ERR_CANCELLED, "{}", message());
            let mut kind = 0;
            bk_img_error(&mut kind, null_mut(), null_mut());
            assert_eq!(kind, BK_IMG_E_CANCELLED);
        }
        ok(bk_img_view_free(cv));
        ok(bk_img_doc_free(cd));
    }
    assert_eq!(bk_img_view_live_handles(), 0);
    assert_eq!(bk_img_view_live_threads(), 0);
}

#[test]
fn the_document_changed_or_freed_meanwhile_and_the_view_freed_during_a_wait() {
    let _g = serial();
    let doc = big_doc();
    let mut rv = View::new(900, 700, 1.0).unwrap();
    rv.set_zoom(0.45, None).unwrap();
    let want = rv.render(&doc).unwrap().to_bytes();
    unsafe {
        // freed right after the update: the view drew its copy
        let cd = c_doc(&doc);
        let cv = c_new(900, 700, 1.0);
        ok(bk_img_view_set_zoom(cv, 0.45, null()));
        ok(bk_img_view_update(cv, cd));
        ok(bk_img_doc_free(cd));
        let mut st = 0;
        ok(bk_img_view_wait(cv, -1, &mut st));
        assert_eq!(st, BK_IMG_VIEW_CURRENT);
        let mut r = null_mut();
        ok(bk_img_view_pixels(cv, &mut r));
        assert!(raster_bytes(r).2 == want);
        // changed meanwhile: the view shows the document as it was given
        let cd = c_doc(&doc);
        ok(bk_img_view_set_zoom(cv, 0.6, null()));
        ok(bk_img_view_update(cv, cd));
        ok(bk_img_doc_set_depth(cd, BK_IMG_DEPTH_U8));
        ok(bk_img_view_wait(cv, -1, &mut st));
        rv.set_zoom(0.6, None).unwrap();
        let mut r = null_mut();
        ok(bk_img_view_pixels(cv, &mut r));
        assert!(raster_bytes(r).2 == rv.render(&doc).unwrap().to_bytes());
        // freed while another thread waits: the wait ends with a handle error
        ok(bk_img_view_set_zoom(cv, 0.31, null()));
        ok(bk_img_view_update(cv, cd));
        let h = cv as usize;
        let t = std::thread::spawn(move || bk_img_view_wait(h as *mut BkImgView, -1, null_mut()));
        std::thread::sleep(Duration::from_millis(10));
        ok(bk_img_view_free(cv));
        let code = t.join().unwrap();
        assert!(code == BK_ERR_HANDLE || code == BK_OK, "{code}");
        assert_eq!(bk_img_view_live_threads(), 0);
        // the freed view's handle fails cleanly
        assert_eq!(bk_img_view_update(cv, cd), BK_ERR_HANDLE);
        assert_eq!(bk_img_view_wait(cv, 0, null_mut()), BK_ERR_HANDLE);
        ok(bk_img_doc_free(cd));
    }
    assert_eq!(bk_img_view_live_handles(), 0);
}

#[test]
fn render_caches_are_shared_and_levels_drawn_as_rust_draws_them() {
    let _g = serial();
    let doc = random_doc(55, 700, 520, Depth::U8, 5);
    unsafe {
        let cd = c_doc(&doc);
        // the document's cache, shared with a view: the view's second drawing reuses what the first made
        let mut dc = null_mut();
        ok(bk_img_doc_cache(cd, &mut dc));
        let mut dc2 = null_mut();
        ok(bk_img_doc_cache(cd, &mut dc2));
        let mut same = 0;
        ok(bk_img_cache_same(dc, dc2, &mut same));
        assert_eq!(same, 1);
        ok(bk_img_cache_free(dc2));
        let cv = c_new(300, 200, 1.0);
        let mut vc = null_mut();
        ok(bk_img_view_cache(cv, &mut vc));
        ok(bk_img_cache_same(dc, vc, &mut same));
        assert_eq!(same, 0);
        ok(bk_img_cache_free(vc));
        ok(bk_img_view_set_cache(cv, dc));
        ok(bk_img_view_cache(cv, &mut vc));
        ok(bk_img_cache_same(dc, vc, &mut same));
        assert_eq!(same, 1);
        ok(bk_img_cache_free(vc));
        c_render(cv, cd);
        let mut s0 = std::mem::zeroed::<BkImgCacheStats>();
        ok(bk_img_cache_stats(dc, &mut s0));
        assert!(s0.tiles > 0 && s0.tiles_drawn > 0, "{s0:?}");
        assert_eq!(s0.budget, BK_IMG_CACHE_DEFAULT_BUDGET);
        let cv2 = c_new(300, 200, 1.0);
        ok(bk_img_view_set_cache(cv2, dc));
        c_render(cv2, cd);
        let mut s1 = std::mem::zeroed::<BkImgCacheStats>();
        ok(bk_img_cache_stats(dc, &mut s1));
        assert_eq!(s1.tiles_drawn, s0.tiles_drawn, "nothing drawn again");
        assert!(s1.tiles_reused > s0.tiles_reused);
        // a cache's counts against Rust's for the same drawing
        let mut c = null_mut();
        ok(bk_img_cache_new(1 << 30, &mut c));
        let mut rend = null_mut();
        ok(bk_img_renderer_new_cached(c, &mut rend));
        let rc = RenderCache::new(1 << 30);
        let mut rr = Renderer::with_cache(rc.clone());
        let mut n = 0;
        ok(bk_img_doc_level_count(cd, &mut n));
        assert_eq!(n, Renderer::level_count(&doc));
        for level in 0..n {
            let (mut w, mut h) = (0, 0);
            ok(bk_img_doc_level_size(cd, level, &mut w, &mut h));
            assert_eq!(Some((w, h)), Renderer::level_size(&doc, level));
            let mut r = null_mut();
            ok(bk_img_renderer_render_level(rend, cd, level, null(), null(), &mut r));
            let want = rr.render_level(&doc, level, Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, &Default::default());
            assert!(raster_bytes(r).2 == want.unwrap().to_bytes(), "level {level}");
            if w > 3 && h > 3 {
                let part = BkImgRect { x: 1, y: 2, w: w - 2, h: h - 3 };
                ok(bk_img_renderer_render_level(rend, cd, level, &part, null(), &mut r));
                let want = rr.render_level(
                    &doc,
                    level,
                    Rect { x: 1, y: 2, w: w as i32 - 2, h: h as i32 - 3 },
                    &Default::default(),
                );
                assert!(raster_bytes(r).2 == want.unwrap().to_bytes(), "level {level} part");
            }
        }
        let mut st = std::mem::zeroed::<BkImgCacheStats>();
        ok(bk_img_cache_stats(c, &mut st));
        let rs = rc.stats();
        assert_eq!(
            (st.bytes, st.tiles, st.level_tiles, st.groups, st.tiles_drawn, st.tiles_reused),
            (rs.bytes, rs.tiles, rs.level_tiles, rs.groups, rs.tiles_drawn, rs.tiles_reused)
        );
        assert_eq!(
            (st.levels_drawn, st.levels_reused, st.groups_drawn),
            (rs.levels_drawn, rs.levels_reused, rs.groups_drawn)
        );
        let mut r = null_mut();
        assert_eq!(bk_img_renderer_render_level(rend, cd, n, null(), null(), &mut r), BK_ERR_INVALID);
        assert_eq!(bk_img_doc_level_size(cd, n, null_mut(), null_mut()), BK_ERR_INVALID);
        let off = BkImgRect { x: 0, y: 0, w: 701, h: 1 };
        assert_eq!(bk_img_renderer_render_level(rend, cd, 0, &off, null(), &mut r), BK_ERR_INVALID);
        // budget and clearing
        ok(bk_img_cache_set_budget(c, 1000));
        let mut b = 0;
        ok(bk_img_cache_budget(c, &mut b));
        assert_eq!(b, 1000);
        ok(bk_img_cache_stats(c, &mut st));
        assert!(st.bytes <= 1000);
        ok(bk_img_cache_clear(dc));
        ok(bk_img_cache_stats(dc, &mut st));
        assert_eq!((st.bytes, st.tiles), (0, 0));
        // the document's tools through another cache
        ok(bk_img_doc_set_cache(cd, c));
        let mut dc3 = null_mut();
        ok(bk_img_doc_cache(cd, &mut dc3));
        ok(bk_img_cache_same(dc3, c, &mut same));
        assert_eq!(same, 1);
        // a cache handle freed while others still use the cache: they go on
        ok(bk_img_cache_free(dc));
        c_render(cv, cd);
        for h in [dc3, c] {
            ok(bk_img_cache_free(h));
        }
        ok(bk_img_renderer_free(rend));
        ok(bk_img_view_free(cv));
        ok(bk_img_view_free(cv2));
        ok(bk_img_doc_free(cd));
        assert_eq!(bk_img_cache_stats(dc, &mut st), BK_ERR_HANDLE);
        assert_eq!(bk_img_cache_free(null_mut()), BK_OK);
    }
    assert_eq!(bk_img_cache_live_handles(), 0);
}

#[test]
fn surfaces_and_ui_images_show_the_same_pixels() {
    let _g = serial();
    let doc = random_doc(4, 300, 200, Depth::U8, 4);
    let mut rv = View::new(120, 90, 1.0).unwrap();
    let want = rv.render(&doc).unwrap().to_bytes();
    unsafe {
        let cd = c_doc(&doc);
        let cv = c_new(120, 90, 1.0);
        assert!(c_render(cv, cd) == want);
        let s = bk_surface_new(1, 1);
        ok(bk_img_view_draw(cv, s));
        assert_eq!((*s).as_bytes(), &want[..]);
        let mut ui = null_mut();
        ok(bk_ui_new(200, 200, &mut ui));
        let mut img = 0;
        ok(bk_ui_register_image(ui, s, &mut img));
        ok(bk_img_view_show(cv, ui, img));
        assert_ne!(bk_img_view_show(cv, ui, img + 100), BK_OK);
        assert_eq!(bk_img_view_show(cv, null_mut(), img), BK_ERR_NULL);
        assert_eq!(bk_img_view_draw(cv, null_mut()), BK_ERR_NULL);
        ok(bk_ui_free(ui));
        bk_surface_free(s);
        ok(bk_img_view_free(cv));
        ok(bk_img_doc_free(cd));
    }
}

#[test]
fn hostile_values_fail_cleanly() {
    let _g = serial();
    let doc = random_doc(9, 200, 150, Depth::U8, 3);
    unsafe {
        let mut v = null_mut();
        for (w, h, s) in [(32769, 1, 1.0), (20000, 20000, 1.0), (10, 10, 0.0), (10, 10, f64::NAN), (10, 10, 17.0)] {
            let code = bk_img_view_new(w, h, s, &mut v);
            assert!(code == BK_ERR_LIMIT || code == BK_ERR_INVALID, "{w} {h} {s}: {code}");
        }
        assert_eq!(bk_img_view_new(10, 10, 1.0, null_mut()), BK_ERR_NULL);
        let cd = c_doc(&doc);
        let cv = c_new(50, 40, 1.0);
        let rv = View::new(50, 40, 1.0).unwrap();
        for z in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
            assert_eq!(bk_img_view_set_zoom(cv, z, null()), BK_ERR_INVALID, "{z}");
        }
        assert_eq!(bk_img_view_set_zoom(cv, 2.0, [f64::NAN, 0.0].as_ptr()), BK_ERR_INVALID);
        assert_eq!(bk_img_view_zoom_step(cv, 1, [0.0, f64::INFINITY].as_ptr()), BK_ERR_INVALID);
        assert_eq!(bk_img_view_pan_by(cv, f64::NAN, 0.0), BK_ERR_INVALID);
        assert_eq!(bk_img_view_pan_by(cv, 0.0, f64::NEG_INFINITY), BK_ERR_INVALID);
        assert_eq!(bk_img_view_set_size(cv, 10, 10, f64::NAN), BK_ERR_INVALID);
        assert_eq!(bk_img_view_set_size(cv, 40000, 10, 1.0), BK_ERR_LIMIT);
        assert_eq!((c_zoom(cv), c_origin(cv)), (rv.zoom(), rv.origin()), "nothing changed");
        // huge values clamp
        ok(bk_img_view_set_zoom(cv, 1e300, null()));
        assert_eq!(c_zoom(cv), 128.0);
        ok(bk_img_view_set_zoom(cv, 1e-300, null()));
        assert_eq!(c_zoom(cv), 1.0 / 128.0);
        ok(bk_img_view_update(cv, cd));
        ok(bk_img_view_pan_by(cv, 1e300, -1e300));
        ok(bk_img_view_set_origin(cv, i64::MIN, i64::MAX));
        ok(bk_img_view_zoom_step(cv, i32::MAX, null()));
        ok(bk_img_view_zoom_step(cv, i32::MIN, null()));
        c_render(cv, cd);
        let (mut px, mut py) = (0, 0);
        ok(bk_img_view_pixel_at(cv, i64::MAX, i64::MIN, &mut px, &mut py));
        // a zero-sized view: as Rust's
        let z = c_new(0, 0, 1.0);
        let mut zr = View::new(0, 0, 1.0).unwrap();
        let mut r = null_mut();
        let code = bk_img_view_render(z, cd, &mut r);
        assert_eq!(code == BK_OK, zr.render(&doc).is_ok());
        if code == BK_OK {
            assert_eq!(raster_bytes(r).2.len(), 0);
        }
        ok(bk_img_view_fit(z, cd));
        ok(bk_img_view_free(z));
        // null and freed handles and pointers
        let mut st = 0;
        assert_eq!(bk_img_view_state(null_mut(), &mut st), BK_ERR_NULL);
        assert_eq!(bk_img_view_update(cv, null()), BK_ERR_NULL);
        assert_eq!(bk_img_view_state(cv, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_img_view_zoom(cv, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_img_view_to_canvas(cv, 1.0, 1.0, null_mut(), null_mut()), BK_ERR_NULL);
        assert_eq!(bk_img_view_render(cv, cd, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_img_view_set_cache(cv, null()), BK_ERR_NULL);
        assert_eq!(bk_img_view_settings(cv, null_mut(), null_mut()), BK_ERR_NULL);
        assert_eq!(bk_img_view_zoom_steps(null_mut(), 3, &mut 0), BK_ERR_NULL);
        let bad = cd as *mut BkImgView; // another kind of handle
        assert_eq!(bk_img_view_update(bad, cd), BK_ERR_HANDLE);
        ok(bk_img_view_free(cv));
        assert_eq!(bk_img_view_free(cv), BK_ERR_HANDLE);
        assert_eq!(bk_img_view_free(null_mut()), BK_OK);
        assert_eq!(bk_img_view_render(cv, cd, &mut r), BK_ERR_HANDLE);
        ok(bk_img_doc_free(cd));
        let cv = c_new(10, 10, 1.0);
        assert_eq!(bk_img_view_update(cv, cd), BK_ERR_HANDLE);
        assert_eq!(bk_img_view_fit(cv, cd), BK_ERR_HANDLE);
        ok(bk_img_view_free(cv));
        let mut c = null_mut();
        assert_eq!(bk_img_doc_cache(cd, &mut c), BK_ERR_HANDLE);
    }
    assert_eq!(bk_img_view_live_handles(), 0);
    assert_eq!(bk_img_view_live_threads(), 0);
}

#[cfg(feature = "gpu")]
#[test]
fn the_gpu_shows_the_same_pixels_from_c() {
    use brightkiln::gpu::{Canvas, GpuContext};
    let _g = serial();
    let Ok(ctx) = GpuContext::new_headless() else {
        assert!(std::env::var("BRIGHTKILN_REQUIRE_GPU").is_err(), "GPU required but unavailable");
        eprintln!("SKIP: no GPU adapter");
        return;
    };
    let mut doc = random_doc(812, 520, 400, Depth::U8, 5);
    selected(&mut doc, 2);
    unsafe {
        let cd = c_doc(&doc);
        let cv = c_new(300, 200, 2.0);
        ok(set_text(cv, r#"{"guides": [{"vertical": 33}]}"#));
        ok(bk_img_view_set_zoom(cv, 0.6, null()));
        let want = c_render(cv, cd);
        let mut canvas = Canvas::new(&ctx, 320, 230).unwrap();
        ok(bk_img_view_draw_gpu(cv, &mut canvas, 10, 20));
        let got = canvas.read_pixels().unwrap();
        for y in 0..200usize {
            for x in 0..300usize {
                let c = got.get(x as i32 + 10, y as i32 + 20).unwrap();
                let k = (y * 300 + x) * 4;
                assert_eq!([c.r, c.g, c.b, c.a], [want[k], want[k + 1], want[k + 2], want[k + 3]], "({x}, {y})");
            }
        }
        assert_eq!(bk_img_view_draw_gpu(cv, null_mut(), 0, 0), BK_ERR_NULL);
        ok(bk_img_view_free(cv));
        ok(bk_img_doc_free(cd));
    }
}
