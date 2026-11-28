//! Painting through C against Rust (0.34 2c1): strokes (brush, eraser, clone, on pixels and masks, an image tip,
//! pressure) made with `bk_img_doc_stroke*` and with `History::stroke` give the same documents and steps, live
//! strokes equal one call, picking, recording with hashes, and the calls check their handles and values.

use brightkiln::imaging::composite::BlendMode;
use brightkiln::imaging::doc::{
    Brush, Document, History, Layer, LayerId, LayerMask, Sample, Stroke, StrokePoint, StrokeTool, Tip,
};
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

const RGBA8: BkImgPixelFormat =
    BkImgPixelFormat { mode: BK_IMG_MODE_RGBA, depth: BK_IMG_DEPTH_U8, space: BK_IMG_SPACE_SRGB };
const GREY8: BkImgPixelFormat =
    BkImgPixelFormat { mode: BK_IMG_MODE_GREY, depth: BK_IMG_DEPTH_U8, space: BK_IMG_SPACE_SRGB };

fn picture(w: u32, h: u32, seed: u32) -> Raster {
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let c = ((x / 5 + y / 4 + seed) % 3) as u8 * 100;
            px.extend_from_slice(&[c, 255 - c, (x * 3) as u8, if (x + y) % 9 == 0 { 0 } else { 255 }]);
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

fn text(s: &str) -> (*const c_char, usize) {
    (s.as_ptr() as *const c_char, s.len())
}

fn flat(p: &[StrokePoint]) -> Vec<f32> {
    p.iter().flat_map(|q| [q.x, q.y, q.pressure]).collect()
}

fn c_file(doc: *mut BkImgDoc) -> Vec<u8> {
    let mut bytes = null_mut();
    let mut len = 0usize;
    ok(unsafe { bk_img_doc_to_bkimage(doc, null(), 0, null(), &mut bytes, &mut len) });
    let v = unsafe { std::slice::from_raw_parts(bytes, len) }.to_vec();
    unsafe { bk_buffer_free(bytes, len) };
    v
}

/// The same document in C and Rust: a pixel layer with a mask, and an empty one.
fn both() -> (*mut BkImgDoc, History, u64, u64) {
    let pic = picture(40, 30, 1);
    let mut start = Document::new(40, 30, Depth::U8).unwrap();
    let a = start.push(Layer::pixels_at("a", pic.clone(), 2, 1)).unwrap();
    let mask = Raster::from_bytes(20, 20, PixelFormat::GREY8, &[200; 400]).unwrap();
    start.edit(a, |l| l.mask = Some(LayerMask::new(mask.clone(), 5, 5))).unwrap();
    let b = start.push(Layer::pixels("b", Raster::new(0, 0, PixelFormat::RGBA8).unwrap())).unwrap();
    let mut doc = null_mut();
    ok(unsafe { bk_img_doc_new(40, 30, BK_IMG_DEPTH_U8, &mut doc) });
    let pr = c_raster(&pic, &RGBA8);
    let at = BkImgNewLayer { parent: 0, index: 0, name: "a".as_ptr() as *const c_char, name_len: 1 };
    let mut id = 0u64;
    ok(unsafe { bk_img_doc_add_pixels(doc, &at, pr, 2, 1, &mut id) });
    assert_eq!(id, a.get());
    let mr = c_raster(&mask, &GREY8);
    let mi = BkImgLayerMask { x: 5, y: 5, reveal_outside: 0, enabled: 1 };
    ok(unsafe { bk_img_doc_layer_set_mask(doc, id, &mi, mr) });
    let er = c_raster(&Raster::new(0, 0, PixelFormat::RGBA8).unwrap(), &RGBA8);
    let at = BkImgNewLayer { parent: 0, index: 1, name: "b".as_ptr() as *const c_char, name_len: 1 };
    ok(unsafe { bk_img_doc_add_pixels(doc, &at, er, 0, 0, &mut id) });
    assert_eq!(id, b.get());
    for r in [pr, mr, er] {
        ok(unsafe { bk_img_raster_free(r) });
    }
    ok(unsafe { bk_img_doc_history_on(doc, null()) });
    ok(unsafe { bk_img_doc_set_threads(doc, 2) });
    (doc, History::new(start, Default::default()), a.get(), b.get())
}

#[test]
fn c_strokes_match_rust() {
    let _g = serial();
    let (doc, mut h, a, b) = both();
    let (la, lb) = (LayerId::from_u64(a), LayerId::from_u64(b));
    let pts = vec![
        StrokePoint::with_pressure(3.0, 4.0, 0.2),
        StrokePoint::with_pressure(20.5, 9.0, 0.9),
        StrokePoint::with_pressure(33.0, 25.0, 0.5),
    ];
    let fp = flat(&pts);
    h.select(
        brightkiln::imaging::doc::SelectOp::Ellipse { x: 1.0, y: 1.0, w: 36.0, h: 26.0, antialias: true },
        Default::default(),
    )
    .unwrap();
    ok(unsafe { bk_img_doc_select_ellipse(doc, 1.0, 1.0, 36.0, 26.0, BK_IMG_SELECT_REPLACE, 1) });
    // a brush with pressure on the empty layer (it grows), blend multiply
    let mut br = Brush::round(7.0);
    (br.hardness, br.flow, br.size_pressure, br.opacity_pressure) = (0.5, 0.4, 1.0, 0.5);
    let t1 = r#"{"tool": "brush", "color": [1, 0.5, 0, 0.75], "blend": "multiply",
        "brush": {"size": 7, "hardness": 0.5, "flow": 0.4, "size_pressure": 1, "opacity_pressure": 0.5}}"#;
    let (t, n) = text(t1);
    ok(unsafe { bk_img_doc_stroke(doc, b, t, n, null(), fp.as_ptr(), pts.len()) });
    h.stroke(Stroke::new(
        lb,
        StrokeTool::Paint { color: [1.0, 0.5, 0.0, 0.75], blend: BlendMode::Multiply },
        br,
        pts.clone(),
    ))
    .unwrap();
    // an eraser with an image tip on layer a
    let tip = Raster::from_bytes(3, 3, PixelFormat::GREY8, &[0, 128, 0, 128, 255, 128, 0, 128, 0]).unwrap();
    let tr = c_raster(&tip, &GREY8);
    let (t, n) = text(r#"{"tool": "eraser", "brush": {"size": 9, "spacing": 0.5}}"#);
    ok(unsafe { bk_img_doc_stroke(doc, a, t, n, tr, fp.as_ptr(), pts.len()) });
    ok(unsafe { bk_img_raster_free(tr) });
    let mut eb = Brush::round(9.0);
    eb.spacing = 0.5;
    eb.tip = Tip::Image(tip);
    h.stroke(Stroke::new(la, StrokeTool::Erase, eb, pts.clone())).unwrap();
    // the clone stamp from layer a onto b, and the brush on a's mask, live in C
    let (t, n) = text(r#"{"tool": "clone", "layer": 1, "dx": -3, "dy": 2, "brush": {"size": 5}}"#);
    ok(unsafe { bk_img_doc_stroke_begin(doc, b, t, n, null()) });
    assert_eq!(unsafe { bk_img_doc_stroke_active(doc) }, 1);
    ok(unsafe { bk_img_doc_stroke_add(doc, fp.as_ptr(), 1) });
    ok(unsafe { bk_img_doc_stroke_add(doc, fp[3..].as_ptr(), 2) });
    ok(unsafe { bk_img_doc_stroke_end(doc) });
    assert_eq!(unsafe { bk_img_doc_stroke_active(doc) }, 0);
    h.stroke(Stroke::new(lb, StrokeTool::clone_from(Sample::Layer(la), -3, 2), Brush::round(5.0), pts.clone()))
        .unwrap();
    let (t, n) = text(r#"{"mask": true, "color": [0, 0, 0, 1], "brush": {"size": 4}}"#);
    ok(unsafe { bk_img_doc_stroke(doc, a, t, n, null(), fp.as_ptr(), pts.len()) });
    let mut ms = Stroke::new(la, StrokeTool::paint([0.0, 0.0, 0.0, 1.0]), Brush::round(4.0), pts.clone());
    ms.mask = true;
    h.stroke(ms).unwrap();
    // the documents and the steps are the same
    assert_eq!(c_file(doc), h.document().to_bkimage(&Default::default()).unwrap());
    let mut info = BkImgHistoryInfo::default();
    ok(unsafe { bk_img_doc_history_info(doc, &mut info) });
    assert_eq!(info.undo_steps, h.undo_count());
    // picking
    let mut c = [0f32; 4];
    let (t, n) = text(r#"{"radius": 2, "layer": 1}"#);
    ok(unsafe { bk_img_doc_pick(doc, 10, 10, t, n, c.as_mut_ptr()) });
    assert_eq!(c, h.document().pick(10, 10, 2, Sample::Layer(la)).unwrap());
    ok(unsafe { bk_img_doc_pick(doc, 10, 10, null(), 0, c.as_mut_ptr()) });
    assert_eq!(c, h.document().pick(10, 10, 0, Sample::Merged).unwrap());
    ok(unsafe { bk_img_doc_free(doc) });
}

#[test]
fn c_recording_with_hashes() {
    let _g = serial();
    let (doc, _, a, _) = both();
    let mut d2 = null_mut();
    ok(unsafe { bk_img_doc_clone(doc, &mut d2) });
    ok(unsafe { bk_img_doc_record_start_hashed(doc) });
    let p = [4.0f32, 4.0, 1.0, 30.0, 20.0, 1.0];
    let (t, n) = text(r#"{"color": [0, 0, 1, 1]}"#);
    ok(unsafe { bk_img_doc_stroke(doc, a, t, n, null(), p.as_ptr(), 2) });
    let mut s = null_mut();
    ok(unsafe { bk_img_doc_record_take(doc, &mut s) });
    assert_eq!(unsafe { bk_img_script_has_hashes(s) }, 1);
    let end = c_file(doc);
    // played onto the document as it was: the same document
    ok(unsafe { bk_img_script_play(s, d2, null()) });
    assert_eq!(c_file(d2), end);
    ok(unsafe { bk_img_script_drop_hashes(s) });
    assert_eq!(unsafe { bk_img_script_has_hashes(s) }, 0);
    ok(unsafe { bk_img_script_free(s) });
    ok(unsafe { bk_img_doc_free(d2) });
    ok(unsafe { bk_img_doc_free(doc) });
}

#[test]
fn c_stroke_calls_check_their_values() {
    let _g = serial();
    let (doc, _, a, _) = both();
    let p = [4.0f32, 4.0, 1.0];
    let bad = [
        r#"{"tool": "pencil"}"#,
        r#"{"brush": {"size": 5000}}"#,
        r#"{"brush": {"spacing": 0}}"#,
        r#"{"color": [2, 0, 0, 1]}"#,
        r#"{"tool": "eraser", "color": [0, 0, 0, 1]}"#,
        r#"{"brush": {"width": 3}}"#,
        "not json",
    ];
    for b in bad {
        let (t, n) = text(b);
        assert_ne!(unsafe { bk_img_doc_stroke(doc, a, t, n, null(), p.as_ptr(), 1) }, BK_OK, "{b}");
    }
    let nan = [4.0f32, 4.0, f32::NAN];
    assert_ne!(unsafe { bk_img_doc_stroke(doc, a, null(), 0, null(), nan.as_ptr(), 1) }, BK_OK);
    assert_ne!(unsafe { bk_img_doc_stroke(doc, a, null(), 0, null(), null(), 1) }, BK_OK);
    assert_ne!(unsafe { bk_img_doc_stroke(doc, 99, null(), 0, null(), p.as_ptr(), 1) }, BK_OK);
    assert_ne!(unsafe { bk_img_doc_stroke(doc, a, null(), 0, null(), p.as_ptr(), 0) }, BK_OK);
    assert_ne!(unsafe { bk_img_doc_stroke_add(doc, p.as_ptr(), 1) }, BK_OK);
    assert_ne!(unsafe { bk_img_doc_stroke_end(doc) }, BK_OK);
    ok(unsafe { bk_img_doc_stroke_begin(doc, a, null(), 0, null()) });
    assert_ne!(unsafe { bk_img_doc_undo(doc) }, 1);
    assert_ne!(unsafe { bk_img_doc_stroke_begin(doc, a, null(), 0, null()) }, BK_OK);
    ok(unsafe { bk_img_doc_stroke_cancel(doc) });
    let mut c = [0f32; 4];
    assert_ne!(unsafe { bk_img_doc_pick(doc, 40, 0, null(), 0, c.as_mut_ptr()) }, BK_OK);
    assert_ne!(unsafe { bk_img_doc_pick(doc, 0, 0, null(), 0, null_mut()) }, BK_OK);
    let (t, n) = text(r#"{"radius": 501}"#);
    assert_ne!(unsafe { bk_img_doc_pick(doc, 0, 0, t, n, c.as_mut_ptr()) }, BK_OK);
    assert_ne!(unsafe { bk_img_doc_stroke(null_mut(), a, null(), 0, null(), p.as_ptr(), 1) }, BK_OK);
    ok(unsafe { bk_img_doc_free(doc) });
}

#[test]
fn c_fills_gradients_and_shapes_match_rust() {
    use brightkiln::imaging::doc::{Command, Fill, Gradient, GradientKind, Shape, ShapeKind, Spread};
    use brightkiln::imaging::path::{Cap, Join, LineStyle};
    let _g = serial();
    let (doc, mut h, a, b) = both();
    let (la, lb) = (LayerId::from_u64(a), LayerId::from_u64(b));
    // a fill matched in the merged image, onto the empty layer (it grows), multiply at 0.5
    let (t, n) = text(
        r#"{"color": [0, 0.5, 1, 1], "tolerance": 60, "diagonal": true, "sample": "merged",
        "opacity": 0.5, "blend": "multiply"}"#,
    );
    ok(unsafe { bk_img_doc_fill(doc, b, 12, 9, t, n) });
    let mut f = Fill::new(lb, 12, 9, [0.0, 0.5, 1.0, 1.0]);
    (f.tolerance, f.diagonal, f.sample, f.opacity, f.blend) =
        (60.0, true, Some(Sample::Merged), 0.5, BlendMode::Multiply);
    h.apply(Command::Fill(f)).unwrap();
    // a reflected radial gradient on a's mask
    let (t, n) = text(
        r#"{"mask": true, "kind": "radial", "start": [20, 15], "end": [26, 15],
        "stops": [[0, [1, 1, 1, 1]], [0.5, [0, 0, 0, 0.5]], [1, [0.25, 0.5, 0.75, 1]]], "spread": "reflect"}"#,
    );
    ok(unsafe { bk_img_doc_gradient(doc, a, t, n) });
    let stops = vec![(0.0, [1.0, 1.0, 1.0, 1.0]), (0.5, [0.0, 0.0, 0.0, 0.5]), (1.0, [0.25, 0.5, 0.75, 1.0])];
    let mut g = Gradient::new(la, GradientKind::Radial, [20.0, 15.0], [26.0, 15.0], stops);
    (g.mask, g.spread) = (true, Spread::Reflect);
    h.apply(Command::Gradient(g)).unwrap();
    // a polygon filled and stroked with round joins, a line with square caps, an ellipse not antialiased
    let tri = [3.0f32, 3.0, 35.0, 8.0, 14.0, 27.0];
    let (t, n) =
        text(r#"{"shape": "polygon", "fill": [1, 0, 0, 0.5], "stroke": [0, 0, 1, 1], "width": 3, "join": "round"}"#);
    ok(unsafe { bk_img_doc_shape(doc, a, t, n, tri.as_ptr(), 3) });
    let mut s = Shape::new(la, ShapeKind::Polygon(tri.as_chunks::<2>().0.to_vec()));
    (s.fill, s.stroke) = (Some([1.0, 0.0, 0.0, 0.5]), Some([0.0, 0.0, 1.0, 1.0]));
    let mut l = LineStyle::new(3.0);
    l.join = Join::Round;
    s.line = l;
    h.apply(Command::Shape(s)).unwrap();
    let (t, n) = text(r#"{"shape": "line", "stroke": [0, 1, 0, 1], "width": 2.5, "cap": "square", "miter_limit": 2}"#);
    ok(unsafe { bk_img_doc_shape(doc, b, t, n, tri.as_ptr(), 3) });
    let mut s = Shape::new(lb, ShapeKind::Line(tri.as_chunks::<2>().0.to_vec()));
    s.stroke = Some([0.0, 1.0, 0.0, 1.0]);
    let mut l = LineStyle::new(2.5);
    (l.cap, l.join) = (Cap::Square, Join::Miter(2.0));
    s.line = l;
    h.apply(Command::Shape(s)).unwrap();
    let (t, n) =
        text(r#"{"shape": "ellipse", "x": 5, "y": 4, "w": 20.5, "h": 11, "fill": [0, 0, 0, 1], "antialias": false}"#);
    ok(unsafe { bk_img_doc_shape(doc, b, t, n, null(), 0) });
    let mut s = Shape::new(lb, ShapeKind::Ellipse { x: 5.0, y: 4.0, w: 20.5, h: 11.0 });
    (s.fill, s.antialias) = (Some([0.0, 0.0, 0.0, 1.0]), false);
    h.apply(Command::Shape(s)).unwrap();
    assert_eq!(c_file(doc), h.document().to_bkimage(&Default::default()).unwrap());
    let mut info = BkImgHistoryInfo::default();
    ok(unsafe { bk_img_doc_history_info(doc, &mut info) });
    assert_eq!(info.undo_steps, h.undo_count());
    // bad values
    for bad in [
        r#"{"color": [0, 0, 0, 1], "tolerance": 300}"#,
        r#"{"sample": "layer"}"#,
        r#"{"sample": "everything"}"#,
        r#"{"opacity": 2}"#,
    ] {
        let (t, n) = text(bad);
        assert_ne!(unsafe { bk_img_doc_fill(doc, b, 1, 1, t, n) }, BK_OK, "{bad}");
    }
    assert_ne!(unsafe { bk_img_doc_fill(doc, b, 40, 1, null(), 0) }, BK_OK);
    for bad in [
        r#"{"start": [0, 0], "end": [1, 1], "stops": []}"#,
        r#"{"start": [0, 0], "end": [1, 1], "stops": [[0.5, [0, 0, 0, 1]], [0.2, [0, 0, 0, 1]]]}"#,
        r#"{"start": [0, 0], "stops": [[0, [0, 0, 0, 1]]]}"#,
        r#"{"start": [0, 0], "end": [1, 1], "stops": [[0, [0, 0, 0, 1]]], "spread": "mirror"}"#,
    ] {
        let (t, n) = text(bad);
        assert_ne!(unsafe { bk_img_doc_gradient(doc, b, t, n) }, BK_OK, "{bad}");
    }
    assert_ne!(unsafe { bk_img_doc_gradient(doc, b, null(), 0) }, BK_OK);
    for (bad, k) in [
        (r#"{"shape": "rect", "x": 0, "y": 0, "w": 3, "h": 3, "stroke": [0, 0, 0, 1]}"#, 3),
        (r#"{"shape": "line", "fill": [0, 0, 0, 1]}"#, 3),
        (r#"{"shape": "polygon", "stroke": [0, 0, 0, 1], "width": -1}"#, 3),
        (r#"{"shape": "polygon", "stroke": [0, 0, 0, 1], "join": "miter", "miter_limit": 0}"#, 3),
        (r#"{"shape": "star"}"#, 3),
        (r#"{"shape": "rect", "x": 0, "y": 0, "w": 3}"#, 0),
    ] {
        let (t, n) = text(bad);
        assert_ne!(unsafe { bk_img_doc_shape(doc, b, t, n, tri.as_ptr(), k) }, BK_OK, "{bad}");
    }
    let (t, n) = text(r#"{"shape": "polygon", "fill": [0, 0, 0, 1]}"#);
    assert_ne!(unsafe { bk_img_doc_shape(doc, b, t, n, null(), 3) }, BK_OK);
    ok(unsafe { bk_img_doc_free(doc) });
}
