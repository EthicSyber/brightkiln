//! A document's geometry through C against Rust (0.34 2d1): the same crops, canvas and image sizes, orientations
//! and rotations made with `bk_img_doc_*` and with `History` give the same documents (as `.bkimage` bytes) and
//! steps, undo goes back to the start, and the calls check their handles and values.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::batch::Anchor;
use brightkiln::imaging::doc::{Combine, Document, History, Resampling, SelectOp};
use brightkiln::imaging::resample::Sampler;
use brightkiln::imaging::{Depth, Orientation};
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

fn text(s: &str) -> (*const c_char, usize) {
    (s.as_ptr() as *const c_char, s.len())
}

unsafe fn take(data: *mut u8, len: usize) -> Vec<u8> {
    let v = std::slice::from_raw_parts(data, len).to_vec();
    bk_buffer_free(data, len);
    v
}

/// The document loaded into a C handle.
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

fn start() -> Document {
    let mut d = doc_fix::random_doc(7, 90, 60, Depth::U16, 5);
    d.select(SelectOp::Ellipse { x: 10.0, y: 5.5, w: 40.0, h: 30.0, antialias: true }, Combine::Replace).unwrap();
    d
}

#[test]
fn c_geometry_matches_rust() {
    let _g = serial();
    let d = start();
    let mut h = History::new(d.clone(), Default::default());
    h.set_threads(1);
    unsafe {
        let c = c_doc(&d);
        ok(bk_img_doc_history_on(c, null()));
        ok(bk_img_doc_set_threads(c, 3));
        let mut b = BkImgRect { x: 9, y: 9, w: 9, h: 9 };
        ok(bk_img_doc_selection_bounds(c, &mut b));
        let r = d.selection_bounds().unwrap();
        assert_eq!((b.x, b.y, b.w, b.h), (r.x as u32, r.y as u32, r.w as u32, r.h as u32));

        ok(bk_img_doc_crop(c, -4, 3, 80, 70, 0));
        h.crop(Rect { x: -4, y: 3, w: 80, h: 70 }, false).unwrap();
        ok(bk_img_doc_crop_to_selection(c, 1));
        h.crop_to_selection(true).unwrap();
        let (p, n) = text(r#"{"anchor": "bottom_right", "delete": true}"#);
        ok(bk_img_doc_canvas_size(c, 70, 33, p, n));
        h.canvas_size(70, 33, Anchor::BottomRight, true).unwrap();
        ok(bk_img_doc_canvas_size(c, 75, 50, null(), 0));
        h.canvas_size(75, 50, Anchor::Centre, false).unwrap();
        let (p, n) = text(r#"{"sampler": "mitchell"}"#);
        ok(bk_img_doc_image_size(c, 101, 47, p, n));
        h.image_size(101, 47, &Resampling::with(Sampler::Mitchell)).unwrap();
        ok(bk_img_doc_orient(c, 6));
        h.orient(Orientation::Rotate90).unwrap();
        ok(bk_img_doc_orient(c, 2));
        h.orient(Orientation::MirrorHorizontal).unwrap();
        ok(bk_img_doc_rotate(c, 21.5, null(), 0));
        h.rotate(21.5, &Resampling::default()).unwrap();
        let (p, n) = text(r#"{"sampler": "nearest"}"#);
        ok(bk_img_doc_rotate(c, -90.0, p, n));
        h.rotate(-90.0, &Resampling::with(Sampler::Nearest)).unwrap();

        assert_eq!(c_bytes(c), h.document().to_bkimage(&Default::default()).unwrap());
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

#[test]
fn c_geometry_calls_check_their_values() {
    let _g = serial();
    unsafe {
        let mut c = null_mut();
        ok(bk_img_doc_new(20, 10, BK_IMG_DEPTH_U8, &mut c));
        let before = c_bytes(c);
        assert_ne!(bk_img_doc_crop(null_mut(), 0, 0, 5, 5, 0), BK_OK);
        assert_ne!(bk_img_doc_crop(c, 0, 0, 0, 5, 0), BK_OK);
        assert_ne!(bk_img_doc_crop(c, 0, 0, u32::MAX, 5, 0), BK_OK);
        assert_ne!(bk_img_doc_crop(c, 0, 0, 1 << 20, 1 << 20, 0), BK_OK);
        assert_ne!(bk_img_doc_crop_to_selection(c, 0), BK_OK);
        assert!(message().contains("nothing is selected"), "{}", message());
        let (p, n) = text(r#"{"anchor": "middle"}"#);
        assert_ne!(bk_img_doc_canvas_size(c, 5, 5, p, n), BK_OK);
        let (p, n) = text(r#"{"sampler": "cubic"}"#);
        assert_ne!(bk_img_doc_image_size(c, 5, 5, p, n), BK_OK);
        assert_ne!(bk_img_doc_image_size(c, 0, 5, null(), 0), BK_OK);
        for o in [0, 9, u32::MAX] {
            assert_ne!(bk_img_doc_orient(c, o), BK_OK);
        }
        assert!(message().contains("orientation"), "{}", message());
        for deg in [f64::NAN, f64::INFINITY] {
            assert_ne!(bk_img_doc_rotate(c, deg, null(), 0), BK_OK);
        }
        let mut b = BkImgRect { x: 1, y: 1, w: 1, h: 1 };
        ok(bk_img_doc_selection_bounds(c, &mut b));
        assert_eq!((b.w, b.h), (0, 0));
        assert_ne!(bk_img_doc_selection_bounds(c, null_mut()), BK_OK);
        assert_eq!(c_bytes(c), before);
        ok(bk_img_doc_free(c));
    }
}
