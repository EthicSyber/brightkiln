//! Layer transforms and projective maps through C against Rust (0.34 2d2): the same moves, free transforms,
//! turns, the selection's contents and the selection itself made with `bk_img_doc_*` and with `History` give the
//! same documents (as `.bkimage` bytes) and steps, undo goes back to the start, `bk_img_projective_*` match
//! `Projective`, the `project` step matches `resample::project`, and the calls check their handles and values.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::doc::{Combine, Content, Document, History, LayerId, Parts, Resampling, SelectOp};
use brightkiln::imaging::resample::{project, Affine, Projective, Sampler, Transform};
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

fn nine(m: &Projective) -> [f64; 9] {
    [m.a, m.b, m.c, m.d, m.e, m.f, m.g, m.h, m.i]
}

fn start() -> (Document, LayerId, LayerId) {
    let mut d = doc_fix::random_doc(11, 90, 60, Depth::U16, 5);
    for id in d.ids() {
        d.edit(id, |l| l.locked = false).unwrap();
    }
    let px: Vec<LayerId> =
        d.ids().into_iter().filter(|&i| matches!(d.layer(i).unwrap().content, Content::Pixels { .. })).collect();
    let first = d.layers()[0].id();
    d.select(SelectOp::Ellipse { x: 10.0, y: 5.5, w: 40.0, h: 30.0, antialias: true }, Combine::Replace).unwrap();
    (d, px[0], first)
}

#[test]
fn c_layer_transforms_match_rust() {
    let _g = serial();
    let (d, id, top) = start();
    let mut h = History::new(d.clone(), Default::default());
    h.set_threads(1);
    let q = Projective::quad([0.0, 0.0, 90.0, 60.0], [[5.0, 2.0], [85.0, 0.0], [90.0, 60.0], [0.0, 55.0]]).unwrap();
    let rot = Projective::from(Affine::rotate_about(13.0, 45.0, 30.0));
    unsafe {
        let c = c_doc(&d);
        ok(bk_img_doc_history_on(c, null()));
        ok(bk_img_doc_set_threads(c, 3));
        let n = id.get();
        let mut r = [9i32; 4];
        ok(bk_img_doc_content_bounds(c, n, null(), 0, r.as_mut_ptr()));
        let b = d.content_bounds(id, Parts::Both).unwrap().unwrap();
        assert_eq!(r, [b.x, b.y, b.w, b.h]);

        let (p, l) = text(r#"{"parts": "content"}"#);
        ok(bk_img_doc_translate(c, n, 4, -3, p, l));
        h.translate(id, 4, -3, Parts::Content).unwrap();
        let (p, l) = text(r#"{"sampler": "bilinear"}"#);
        ok(bk_img_doc_transform(c, n, nine(&q).as_ptr(), p, l));
        h.transform(id, &q, &Resampling::with(Sampler::Bilinear), Parts::Both).unwrap();
        ok(bk_img_doc_transform(c, top.get(), nine(&rot).as_ptr(), null(), 0));
        h.transform(top, &rot, &Resampling::default(), Parts::Both).unwrap();
        ok(bk_img_doc_orient_layer(c, n, 6, null(), 0));
        h.orient_layer(id, Orientation::Rotate90, Parts::Both).unwrap();
        ok(bk_img_doc_move_selected(c, n, 0, 7, 2));
        h.move_selected(id, false, 7, 2).unwrap();
        let (p, l) = text(r#"{"sampler": "catmull_rom"}"#);
        ok(bk_img_doc_transform_selected(c, n, 0, nine(&rot).as_ptr(), p, l));
        h.transform_selected(id, false, &rot, &Resampling::with(Sampler::CatmullRom)).unwrap();
        ok(bk_img_doc_select_translate(c, -3, 4));
        h.select(SelectOp::Translate { dx: -3, dy: 4 }, Combine::Replace).unwrap();
        ok(bk_img_doc_select_transform(c, nine(&q).as_ptr(), 1));
        h.select(SelectOp::Transform { map: q, nearest: true }, Combine::Replace).unwrap();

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
fn c_projective_maps_match_rust() {
    let _g = serial();
    let to = [[3.0, 1.0], [20.0, -2.0], [25.0, 18.0], [-1.0, 12.0]];
    let m = Projective::quad([2.0, 4.0, 10.0, 6.0], to).unwrap();
    unsafe {
        let rect = [2.0, 4.0, 10.0, 6.0];
        let corners: Vec<f64> = to.iter().flatten().copied().collect();
        let mut got = [0.0; 9];
        ok(bk_img_projective_quad(rect.as_ptr(), corners.as_ptr(), got.as_mut_ptr()));
        assert_eq!(got, nine(&m));
        let mut inv = [0.0; 9];
        ok(bk_img_projective_inverse(got.as_ptr(), inv.as_mut_ptr()));
        assert_eq!(inv, nine(&m.inverse().unwrap()));
        let mut both = [0.0; 9];
        ok(bk_img_projective_then(got.as_ptr(), inv.as_ptr(), both.as_mut_ptr()));
        assert_eq!(both, nine(&m.then(&m.inverse().unwrap())));
        let mut p = [0.0; 2];
        ok(bk_img_projective_apply(got.as_ptr(), 5.0, 7.0, p.as_mut_ptr()));
        assert_eq!((p[0], p[1]), m.apply(5.0, 7.0).unwrap());
        let a = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        ok(bk_img_projective_from_affine(a.as_ptr(), got.as_mut_ptr()));
        assert_eq!(got, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 0.0, 0.0, 1.0]);
        // bad values
        let fold = [0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 1.0];
        assert_ne!(bk_img_projective_quad([0.0, 0.0, 1.0, 1.0].as_ptr(), fold.as_ptr(), got.as_mut_ptr()), BK_OK);
        assert!(message().contains("folds"), "{}", message());
        let zero = [0.0; 9];
        assert_ne!(bk_img_projective_inverse(zero.as_ptr(), got.as_mut_ptr()), BK_OK);
        let ahead = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0];
        assert_ne!(bk_img_projective_apply(ahead.as_ptr(), -2.0, 0.0, p.as_mut_ptr()), BK_OK);
        assert_ne!(bk_img_projective_apply(null(), 0.0, 0.0, p.as_mut_ptr()), BK_OK);
        assert_ne!(bk_img_projective_apply(ahead.as_ptr(), 0.0, 0.0, null_mut()), BK_OK);
        assert_ne!(bk_img_projective_quad(null(), corners.as_ptr(), got.as_mut_ptr()), BK_OK);

        // the project step through bk_img_apply
        let img = doc_fix::picture(&mut doc_fix::Lcg(4), 30, 20, Depth::U8, false);
        let mut src = null_mut();
        let b = img.to_bytes();
        let f = BkImgPixelFormat { mode: BK_IMG_MODE_RGBA, depth: BK_IMG_DEPTH_U8, space: BK_IMG_SPACE_SRGB };
        ok(bk_img_raster_from_bytes(30, 20, &f, b.as_ptr(), b.len(), 0, &mut src));
        let q = Projective::quad([0.0, 0.0, 30.0, 20.0], [[4.0, 0.0], [26.0, 1.0], [30.0, 20.0], [0.0, 19.0]]).unwrap();
        let step = format!(r#"{{"project": {{"matrix": {:?}, "sampler": "mitchell"}}}}"#, nine(&q));
        let (p, l) = text(&step);
        let mut out = BkImgImage { raster: null_mut(), meta: null_mut() };
        ok(bk_img_apply(src, null(), p, l, null(), null(), &mut out));
        let want = project(&img, &q, &Transform { sampler: Sampler::Mitchell, ..Default::default() }).unwrap();
        let (mut w, mut hh) = (0, 0);
        ok(bk_img_raster_info(out.raster, &mut w, &mut hh, null_mut()));
        assert_eq!((w, hh), (want.width(), want.height()));
        let mut got = vec![0u8; want.to_bytes().len()];
        ok(bk_img_raster_read(out.raster, null(), &f, got.as_mut_ptr(), got.len(), 0));
        assert_eq!(got, want.to_bytes());
        bk_img_raster_free(out.raster);
        bk_img_meta_free(out.meta);
        bk_img_raster_free(src);
    }
}

#[test]
fn c_layer_transform_calls_check_their_values() {
    let _g = serial();
    let (d, id, _) = start();
    unsafe {
        let c = c_doc(&d);
        let before = c_bytes(c);
        let n = id.get();
        let m = nine(&Projective::IDENTITY);
        let nan = [f64::NAN, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        assert_ne!(bk_img_doc_translate(null_mut(), n, 1, 1, null(), 0), BK_OK);
        assert_ne!(bk_img_doc_translate(c, 9999, 1, 1, null(), 0), BK_OK);
        let (p, l) = text(r#"{"parts": "everything"}"#);
        assert_ne!(bk_img_doc_translate(c, n, 1, 1, p, l), BK_OK);
        assert_ne!(bk_img_doc_translate(c, n, i32::MAX, 0, null(), 0), BK_OK);
        assert_ne!(bk_img_doc_transform(c, n, null(), null(), 0), BK_OK);
        assert_ne!(bk_img_doc_transform(c, n, nan.as_ptr(), null(), 0), BK_OK);
        let (p, l) = text(r#"{"sampler": "cubic"}"#);
        assert_ne!(bk_img_doc_transform(c, n, m.as_ptr(), p, l), BK_OK);
        for o in [0, 9] {
            assert_ne!(bk_img_doc_orient_layer(c, n, o, null(), 0), BK_OK);
        }
        assert_ne!(bk_img_doc_transform_selected(c, n, 0, nan.as_ptr(), null(), 0), BK_OK);
        assert_ne!(bk_img_doc_select_transform(c, nan.as_ptr(), 0), BK_OK);
        assert_ne!(bk_img_doc_content_bounds(c, n, null(), 0, null_mut()), BK_OK);
        assert_eq!(c_bytes(c), before);
        // nothing selected: the contents cannot move
        ok(bk_img_doc_select_none(c));
        assert_ne!(bk_img_doc_move_selected(c, n, 0, 1, 1), BK_OK);
        assert!(message().contains("nothing is selected"), "{}", message());
        ok(bk_img_doc_free(c));
    }
}
