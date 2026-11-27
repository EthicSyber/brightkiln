//! A document's history through C against Rust (0.34 2a1): the same changes made with `bk_img_doc_*` (history on)
//! and with `History` give the same steps, bytes and pixels, undo and redo through C give back each state, and the
//! history calls check their handles and values.

use brightkiln::imaging::doc::{Document, History, HistoryLimits, Layer, LayerId, LayerMask};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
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

fn place(parent: u64, index: usize, name: &str) -> BkImgNewLayer {
    BkImgNewLayer { parent, index, name: name.as_ptr() as *const c_char, name_len: name.len() }
}

const RGBA8: BkImgPixelFormat =
    BkImgPixelFormat { mode: BK_IMG_MODE_RGBA, depth: BK_IMG_DEPTH_U8, space: BK_IMG_SPACE_SRGB };
const GREY8: BkImgPixelFormat =
    BkImgPixelFormat { mode: BK_IMG_MODE_GREY, depth: BK_IMG_DEPTH_U8, space: BK_IMG_SPACE_SRGB };

fn picture(w: u32, h: u32, seed: u32) -> Raster {
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            px.extend_from_slice(&[(x * 7 + seed) as u8, (y * 11) as u8, (x ^ y) as u8, 255]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap()
}

fn c_raster(r: &Raster, f: &BkImgPixelFormat) -> *mut BkImgRaster {
    let b = r.to_bytes();
    let mut h = null_mut();
    ok(unsafe { bk_img_raster_from_bytes(r.width(), r.height(), f, b.as_ptr(), b.len(), 0, &mut h) });
    h
}

fn flat(doc: *mut BkImgDoc) -> Vec<u8> {
    let mut r = null_mut();
    ok(unsafe { bk_img_doc_flatten(doc, null(), &mut r) });
    let mut size = 0u64;
    ok(unsafe { bk_img_raster_byte_size(r, &mut size) });
    let mut b = vec![0u8; size as usize];
    ok(unsafe { bk_img_raster_read(r, null(), &RGBA8, b.as_mut_ptr(), b.len(), 0) });
    ok(unsafe { bk_img_raster_free(r) });
    b
}

fn info(doc: *mut BkImgDoc) -> BkImgHistoryInfo {
    let mut i = BkImgHistoryInfo::default();
    ok(unsafe { bk_img_doc_history_info(doc, &mut i) });
    i
}

fn steps(doc: *mut BkImgDoc) -> Vec<(String, u64)> {
    let n = info(doc);
    (0..n.undo_steps + n.redo_steps)
        .map(|k| {
            let (mut buf, mut len, mut bytes) = (vec![0u8; 64], 0usize, 0u64);
            ok(unsafe { bk_img_doc_history_step(doc, k, buf.as_mut_ptr(), buf.len(), &mut len, &mut bytes) });
            (String::from_utf8(buf[..len].to_vec()).unwrap(), bytes)
        })
        .collect()
}

fn begin(doc: *mut BkImgDoc, name: &str, merge: Option<&str>) {
    let (k, kl) = merge.map_or((null(), 0), |m| (m.as_ptr() as *const c_char, m.len()));
    ok(unsafe { bk_img_doc_step_begin(doc, name.as_ptr() as *const c_char, name.len(), k, kl) });
}

fn patch(k: u32) -> Raster {
    picture(6, 5, k)
}

/// The changes made in C, as a list of states (after each step) of the same changes made in Rust.
fn rust_side() -> (History, Vec<Document>) {
    let limits = HistoryLimits { max_bytes: 50_000_000, max_steps: 40 };
    let mut h = History::new(Document::new(300, 200, Depth::U8).unwrap(), limits);
    let mut states = vec![h.document().clone()];
    let sky = h.push(Layer::pixels("sky", picture(300, 200, 1))).unwrap();
    states.push(h.document().clone());
    let g = h.push(Layer::group("hills")).unwrap();
    states.push(h.document().clone());
    let hill = h.insert(Some(g), 0, Layer::pixels_at("hill", picture(120, 80, 2), 100, 110)).unwrap();
    states.push(h.document().clone());
    h.begin("stroke");
    for k in 0..5 {
        let p = patch(k);
        let rc = Rect { x: 20 + 9 * k as i32, y: 30, w: 6, h: 5 };
        h.edit_pixels(sky, rc, |r| r.write_rect(rc, PixelFormat::RGBA8, &p.to_bytes(), 24)).unwrap();
    }
    h.end().unwrap();
    states.push(h.document().clone());
    for o in [0.8f32, 0.6] {
        h.begin_merging("opacity", "slider");
        h.edit(hill, |l| l.opacity = o).unwrap();
        h.end().unwrap();
    }
    states.push(h.document().clone());
    h.edit(hill, |l| {
        let m = Raster::from_bytes(4, 4, PixelFormat::GREY8, &[128; 16]).unwrap();
        l.mask = Some(LayerMask::new(m, 100, 110));
    })
    .unwrap();
    states.push(h.document().clone());
    let rc = Rect { x: 1, y: 1, w: 2, h: 2 };
    h.edit_mask(hill, rc, |r| r.write_rect(rc, PixelFormat::GREY8, &[255; 4], 2)).unwrap();
    states.push(h.document().clone());
    h.edit(LayerId::from_u64(g.get()), |l| l.name = "the hills".into()).unwrap();
    states.push(h.document().clone());
    (h, states)
}

#[test]
fn changes_through_c_keep_the_rust_steps() {
    let _g = serial();
    let (h, states) = rust_side();
    unsafe {
        let mut doc = null_mut();
        ok(bk_img_doc_new(300, 200, BK_IMG_DEPTH_U8, &mut doc));
        assert_eq!(info(doc).on, 0);
        ok(bk_img_doc_history_on(doc, &BkImgHistoryLimits { max_bytes: 50_000_000, max_steps: 40 }));
        let mut start = null_mut();
        ok(bk_img_doc_clone(doc, &mut start));
        let (mut sky, mut g, mut hill) = (0u64, 0u64, 0u64);
        let r = c_raster(&picture(300, 200, 1), &RGBA8);
        ok(bk_img_doc_add_pixels(doc, &place(0, 0, "sky"), r, 0, 0, &mut sky));
        ok(bk_img_raster_free(r));
        ok(bk_img_doc_add_group(doc, &place(0, 1, "hills"), 0, &mut g));
        let r = c_raster(&picture(120, 80, 2), &RGBA8);
        ok(bk_img_doc_add_pixels(doc, &place(g, 0, "hill"), r, 100, 110, &mut hill));
        ok(bk_img_raster_free(r));
        begin(doc, "stroke", None);
        for k in 0..5 {
            let p = patch(k).to_bytes();
            let rc = BkImgRect { x: 20 + 9 * k, y: 30, w: 6, h: 5 };
            ok(bk_img_doc_layer_write(doc, sky, &rc, &RGBA8, p.as_ptr(), p.len(), 0));
        }
        ok(bk_img_doc_step_end(doc));
        for o in [0.8f32, 0.6] {
            begin(doc, "opacity", Some("slider"));
            let mut li = BkImgLayerInfo::default();
            ok(bk_img_doc_layer_info(doc, hill, &mut li));
            li.opacity = o;
            ok(bk_img_doc_layer_set_info(doc, hill, &li));
            ok(bk_img_doc_step_end(doc));
        }
        let m = c_raster(&Raster::from_bytes(4, 4, PixelFormat::GREY8, &[128; 16]).unwrap(), &GREY8);
        ok(bk_img_doc_layer_set_mask(doc, hill, &BkImgLayerMask { x: 100, y: 110, reveal_outside: 0, enabled: 1 }, m));
        ok(bk_img_raster_free(m));
        let rc = BkImgRect { x: 1, y: 1, w: 2, h: 2 };
        ok(bk_img_doc_layer_write_mask(doc, hill, &rc, &GREY8, [255u8; 4].as_ptr(), 4, 0));
        let name = "the hills";
        ok(bk_img_doc_layer_set_name(doc, g, name.as_ptr() as *const c_char, name.len()));

        let want: Vec<(String, u64)> = h.steps().into_iter().map(|s| (s.name, s.bytes)).collect();
        assert_eq!(steps(doc), want);
        let i = info(doc);
        assert_eq!((i.on, i.in_step, i.undo_steps, i.redo_steps), (1, 0, 8, 0));
        assert_eq!((i.bytes, i.max_bytes, i.max_steps, i.oversize), (h.bytes(), 50_000_000, 40, 0));
        let names: Vec<&str> = want.iter().map(|s| s.0.as_str()).collect();
        assert_eq!(
            names,
            ["add layer", "add layer", "add layer", "stroke", "opacity", "edit layer", "paint mask", "edit layer"]
        );

        // undo through C gives each Rust state back; redo goes forward again
        let flats: Vec<Vec<u8>> = states.iter().map(|d| d.flatten(&Default::default()).unwrap().to_bytes()).collect();
        assert_eq!(flat(doc), flats[8]);
        for k in (0..8).rev() {
            assert_eq!(bk_img_doc_undo(doc), 1);
            assert_eq!(flat(doc), flats[k], "undo to {k}");
        }
        assert_eq!(bk_img_doc_undo(doc), 0);
        assert_eq!(bk_img_doc_equal(doc, start), 1);
        for (k, f) in flats.iter().enumerate().skip(1) {
            assert_eq!(bk_img_doc_redo(doc), 1);
            assert_eq!(flat(doc), *f, "redo to {k}");
        }
        assert_eq!(bk_img_doc_redo(doc), 0);

        // a cancelled step puts the document back
        begin(doc, "cancelled", None);
        ok(bk_img_doc_remove(doc, sky));
        assert_eq!(info(doc).in_step, 1);
        ok(bk_img_doc_step_cancel(doc));
        assert_eq!(flat(doc), flats[8]);
        assert_eq!(info(doc).undo_steps, 8);

        ok(bk_img_doc_history_clear(doc));
        assert_eq!(info(doc).undo_steps, 0);
        ok(bk_img_doc_history_off(doc));
        ok(bk_img_doc_remove(doc, sky));
        assert_eq!((info(doc).on, info(doc).undo_steps), (0, 0));
        assert_eq!(bk_img_doc_undo(doc), 0);
        ok(bk_img_doc_free(doc));
        ok(bk_img_doc_free(start));
    }
}

#[test]
fn the_history_calls_check_their_arguments() {
    let _g = serial();
    unsafe {
        let mut doc = null_mut();
        ok(bk_img_doc_new(10, 10, BK_IMG_DEPTH_U8, &mut doc));
        ok(bk_img_doc_history_on(doc, null()));
        let i = info(doc);
        assert_eq!((i.max_bytes, i.max_steps), (1 << 30, 100));
        assert_eq!(bk_img_doc_step_end(doc), BK_ERR_INVALID);
        assert_eq!(bk_img_doc_step_cancel(doc), BK_ERR_INVALID);
        assert_eq!(bk_img_doc_history_info(doc, null_mut()), BK_ERR_NULL);
        let mut len = 0;
        assert_eq!(bk_img_doc_history_step(doc, 0, null_mut(), 0, &mut len, null_mut()), BK_ERR_INVALID);
        let bad = [0xffu8];
        assert_eq!(bk_img_doc_step_begin(doc, bad.as_ptr() as *const c_char, 1, null(), 0), BK_ERR_INVALID);
        let mut id = 0;
        ok(bk_img_doc_add_group(doc, &place(0, 0, "g"), 0, &mut id));
        let rc = BkImgRect { x: 0, y: 0, w: 1, h: 1 };
        assert_eq!(bk_img_doc_layer_write_mask(doc, id, &rc, &GREY8, [0u8].as_ptr(), 1, 0), BK_ERR_INVALID);
        // only one step per change: the history holds one step, the failed write none
        assert_eq!(info(doc).undo_steps, 1);
        // a limit of one step keeps only the newest
        ok(bk_img_doc_history_on(doc, &BkImgHistoryLimits { max_bytes: 1 << 20, max_steps: 1 }));
        ok(bk_img_doc_add_group(doc, &place(0, 0, "h"), 0, &mut id));
        assert_eq!(steps(doc).len(), 1);
        ok(bk_img_doc_free(doc));
        let gone = doc;
        assert_eq!(bk_img_doc_undo(gone), BK_ERR_HANDLE);
        assert_eq!(bk_img_doc_history_on(null_mut(), null()), BK_ERR_NULL);
    }
}
