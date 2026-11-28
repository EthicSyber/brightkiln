//! Selections through C against Rust (0.34 2b): the same selection calls made with `bk_img_doc_select_*` and with
//! `History::select` give the same selections and steps, layers get the selection as a mask or alpha, and the calls
//! check their handles and values.

use brightkiln::imaging::doc::{
    ColorRange, Combine, Document, History, Layer, LayerId, LayerSource, Sample, SelectOp, Wand,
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

/// The selection's bytes through C (`None` when nothing is selected).
fn c_sel(doc: *mut BkImgDoc) -> Option<Vec<u8>> {
    let mut r = null_mut();
    ok(unsafe { bk_img_doc_selection(doc, &mut r) });
    if r.is_null() {
        return None;
    }
    let mut size = 0u64;
    ok(unsafe { bk_img_raster_byte_size(r, &mut size) });
    let mut b = vec![0u8; size as usize];
    ok(unsafe { bk_img_raster_read(r, null(), &GREY8, b.as_mut_ptr(), b.len(), 0) });
    ok(unsafe { bk_img_raster_free(r) });
    Some(b)
}

fn r_sel(h: &History) -> Option<Vec<u8>> {
    h.document().selection().map(Raster::to_bytes)
}

fn text(s: &str) -> (*const c_char, usize) {
    (s.as_ptr() as *const c_char, s.len())
}

#[test]
fn c_selections_match_rust() {
    let _g = serial();
    let pic = picture(50, 40, 2);
    let mut start = Document::new(50, 40, Depth::U8).unwrap();
    let id = start.push(Layer::pixels_at("p", pic.clone(), 3, 2)).unwrap().get();
    let mut doc = null_mut();
    ok(unsafe { bk_img_doc_new(50, 40, BK_IMG_DEPTH_U8, &mut doc) });
    let pr = c_raster(&pic, &RGBA8);
    let at = BkImgNewLayer { parent: 0, index: 0, name: "p".as_ptr() as *const c_char, name_len: 1 };
    let mut cid = 0u64;
    ok(unsafe { bk_img_doc_add_pixels(doc, &at, pr, 3, 2, &mut cid) });
    assert_eq!(cid, id);
    ok(unsafe { bk_img_doc_history_on(doc, null()) });
    ok(unsafe { bk_img_doc_set_threads(doc, 1) });
    let mut h = History::new(start, Default::default());
    let lid = LayerId::from_u64(id);

    let tri = [3.5f32, 1.0, 40.0, 9.5, 12.0, 33.0];
    let mut wand = Wand::at(10, 10);
    wand.tolerance = 40.0;
    wand.diagonal = true;
    wand.sample = Sample::Layer(lid);
    let mut range = ColorRange::default();
    range.color = [100.0 / 255.0, 155.0 / 255.0, 0.0, 1.0];
    range.tolerance = 20.0;
    range.softness = 60.0;
    let grey = Raster::from_bytes(50, 40, PixelFormat::GREY8, &(0..2000).map(|i| (i % 251) as u8).collect::<Vec<_>>())
        .unwrap();
    let gr = c_raster(&grey, &GREY8);
    let wand_text = r#"{"tolerance": 40, "diagonal": true, "layer": 1}"#;
    let range_text = r#"{"color": [0.39215687, 0.60784316, 0, 1], "tolerance": 20, "softness": 60}"#;
    // one call each, the same through both
    type Step<'a> = (SelectOp, Combine, Box<dyn Fn() -> i32 + 'a>);
    let steps: Vec<Step> = vec![
        (
            SelectOp::Ellipse { x: 2.5, y: 3.0, w: 30.0, h: 20.0, antialias: true },
            Combine::Replace,
            Box::new(|| unsafe { bk_img_doc_select_ellipse(doc, 2.5, 3.0, 30.0, 20.0, BK_IMG_SELECT_REPLACE, 1) }),
        ),
        (
            SelectOp::Rect { x: 20.0, y: 10.0, w: 25.25, h: 19.5, antialias: false },
            Combine::Add,
            Box::new(|| unsafe { bk_img_doc_select_rect(doc, 20.0, 10.0, 25.25, 19.5, BK_IMG_SELECT_ADD, 0) }),
        ),
        (
            SelectOp::Polygon { points: tri.as_chunks::<2>().0.to_vec(), antialias: true },
            Combine::Subtract,
            Box::new(|| unsafe { bk_img_doc_select_polygon(doc, tri.as_ptr(), 3, BK_IMG_SELECT_SUBTRACT, 1) }),
        ),
        (
            SelectOp::Lasso { points: tri.as_chunks::<2>().0.to_vec(), antialias: false },
            Combine::Intersect,
            Box::new(|| unsafe { bk_img_doc_select_lasso(doc, tri.as_ptr(), 3, BK_IMG_SELECT_INTERSECT, 0) }),
        ),
        (
            SelectOp::Wand(wand),
            Combine::Add,
            Box::new(|| {
                let (t, n) = text(wand_text);
                unsafe { bk_img_doc_select_wand(doc, 10, 10, t, n, BK_IMG_SELECT_ADD) }
            }),
        ),
        (
            SelectOp::ColorRange(range),
            Combine::Replace,
            Box::new(|| {
                let (t, n) = text(range_text);
                unsafe { bk_img_doc_select_color_range(doc, t, n, BK_IMG_SELECT_REPLACE) }
            }),
        ),
        (SelectOp::Grow(3), Combine::Replace, Box::new(|| unsafe { bk_img_doc_select_grow(doc, 3) })),
        (SelectOp::Shrink(2), Combine::Replace, Box::new(|| unsafe { bk_img_doc_select_shrink(doc, 2) })),
        (SelectOp::Feather(2.5), Combine::Replace, Box::new(|| unsafe { bk_img_doc_select_feather(doc, 2.5) })),
        (SelectOp::Border(3), Combine::Replace, Box::new(|| unsafe { bk_img_doc_select_border(doc, 3) })),
        (SelectOp::Invert, Combine::Replace, Box::new(|| unsafe { bk_img_doc_select_invert(doc) })),
        (
            SelectOp::FromLayer { id: lid, source: LayerSource::Alpha },
            Combine::Intersect,
            Box::new(|| unsafe {
                bk_img_doc_select_from_layer(doc, id, BK_IMG_SELECT_FROM_ALPHA, BK_IMG_SELECT_INTERSECT)
            }),
        ),
        (
            SelectOp::Set(Some(grey.clone())),
            Combine::Add,
            Box::new(|| unsafe { bk_img_doc_set_selection(doc, gr, BK_IMG_SELECT_ADD) }),
        ),
        (SelectOp::None, Combine::Replace, Box::new(|| unsafe { bk_img_doc_select_none(doc) })),
        (SelectOp::All, Combine::Replace, Box::new(|| unsafe { bk_img_doc_select_all(doc) })),
    ];
    for (k, (op, c, call)) in steps.into_iter().enumerate() {
        h.select(op.clone(), c).unwrap();
        ok(call());
        assert_eq!(c_sel(doc), r_sel(&h), "step {k}: {op:?}");
    }
    ok(unsafe { bk_img_doc_selection_to_mask(doc, id) });
    h.selection_to_mask(lid).unwrap();
    ok(unsafe { bk_img_doc_select_ellipse(doc, 0.0, 0.0, 50.0, 40.0, BK_IMG_SELECT_REPLACE, 1) });
    h.select(SelectOp::Ellipse { x: 0.0, y: 0.0, w: 50.0, h: 40.0, antialias: true }, Combine::Replace).unwrap();
    ok(unsafe { bk_img_doc_selection_to_alpha(doc, id) });
    h.selection_to_alpha(lid).unwrap();
    ok(unsafe { bk_img_doc_select_from_layer(doc, id, BK_IMG_SELECT_FROM_MASK, BK_IMG_SELECT_REPLACE) });
    h.select(SelectOp::FromLayer { id: lid, source: LayerSource::Mask }, Combine::Replace).unwrap();
    assert_eq!(c_sel(doc), r_sel(&h));
    // the whole document is the same: compare through a .bkimage file
    let mut bytes = null_mut();
    let mut len = 0usize;
    ok(unsafe { bk_img_doc_to_bkimage(doc, null(), 0, null(), &mut bytes, &mut len) });
    let c_file = unsafe { std::slice::from_raw_parts(bytes, len) }.to_vec();
    unsafe { bk_buffer_free(bytes, len) };
    assert_eq!(c_file, h.document().to_bkimage(&Default::default()).unwrap());
    // the history: the same steps
    let mut info = BkImgHistoryInfo::default();
    ok(unsafe { bk_img_doc_history_info(doc, &mut info) });
    assert_eq!(info.undo_steps, h.undo_count());
    let mut stamp = 0u64;
    ok(unsafe { bk_img_doc_selection_stamp(doc, &mut stamp) });
    assert!(stamp > 0);
    for _ in 0..info.undo_steps {
        assert_eq!(unsafe { bk_img_doc_undo(doc) }, 1);
    }
    assert_eq!(c_sel(doc), None);
    ok(unsafe { bk_img_raster_free(pr) });
    ok(unsafe { bk_img_raster_free(gr) });
    ok(unsafe { bk_img_doc_free(doc) });
}

#[test]
fn c_selection_calls_check_their_values() {
    let _g = serial();
    let mut doc = null_mut();
    ok(unsafe { bk_img_doc_new(20, 10, BK_IMG_DEPTH_U16, &mut doc) });
    let fails = |code: i32| assert!(code < 0, "expected a failure, got {code}");
    unsafe {
        fails(bk_img_doc_select_rect(doc, 0.0, 0.0, 1.0, 1.0, 9, 1));
        fails(bk_img_doc_select_rect(doc, f32::NAN, 0.0, 1.0, 1.0, BK_IMG_SELECT_REPLACE, 1));
        fails(bk_img_doc_select_polygon(doc, null(), 3, BK_IMG_SELECT_REPLACE, 1));
        fails(bk_img_doc_select_polygon(doc, null(), usize::MAX, BK_IMG_SELECT_REPLACE, 1));
        fails(bk_img_doc_select_wand(doc, 30, 0, null(), 0, BK_IMG_SELECT_REPLACE));
        let (t, n) = text(r#"{"tolerance": 300}"#);
        fails(bk_img_doc_select_wand(doc, 1, 1, t, n, BK_IMG_SELECT_REPLACE));
        let (t, n) = text(r#"{"tolerance": 3, "what": 1}"#);
        fails(bk_img_doc_select_wand(doc, 1, 1, t, n, BK_IMG_SELECT_REPLACE));
        fails(bk_img_doc_select_color_range(doc, null(), 0, BK_IMG_SELECT_REPLACE));
        fails(bk_img_doc_select_from_layer(doc, 5, BK_IMG_SELECT_FROM_ALPHA, BK_IMG_SELECT_REPLACE));
        fails(bk_img_doc_select_from_layer(doc, 5, 7, BK_IMG_SELECT_REPLACE));
        fails(bk_img_doc_select_grow(doc, 501));
        fails(bk_img_doc_select_feather(doc, f32::INFINITY));
        fails(bk_img_doc_select_border(doc, 0));
        fails(bk_img_doc_selection_to_mask(doc, 1));
        fails(bk_img_doc_selection(null(), null_mut()));
        fails(bk_img_doc_select_all(null_mut()));
        ok(bk_img_doc_select_wand(doc, 1, 1, null(), 0, BK_IMG_SELECT_REPLACE));
        // a 16-bit document's selection reads back at 16 bits
        let mut r = null_mut();
        ok(bk_img_doc_selection(doc, &mut r));
        let mut f = GREY8;
        ok(bk_img_raster_info(r, null_mut(), null_mut(), &mut f));
        assert_eq!(f.depth, BK_IMG_DEPTH_U16);
        ok(bk_img_raster_free(r));
        ok(bk_img_doc_free(doc));
    }
}
