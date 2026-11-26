//! Layered documents through C against Rust: a document built with `bk_img_doc_*` draws the bytes of the same
//! document built in Rust; layer settings, names, pixels, masks and steps go in and out unchanged; the renderer
//! keeps its tiles; changes are recorded; and every call checks its handles, ids and values.

use brightkiln::imaging::adjust::Hsl;
use brightkiln::imaging::batch::Step;
use brightkiln::imaging::composite::BlendMode;
use brightkiln::imaging::doc::{Document, Layer, LayerMask};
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

fn c_raster(r: &Raster) -> *mut BkImgRaster {
    let b = r.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes();
    let mut h = null_mut();
    ok(unsafe { bk_img_raster_from_bytes(r.width(), r.height(), &RGBA8, b.as_ptr(), b.len(), 0, &mut h) });
    h
}

fn c_grey(r: &Raster) -> *mut BkImgRaster {
    let f = BkImgPixelFormat { mode: BK_IMG_MODE_GREY, depth: BK_IMG_DEPTH_U8, space: BK_IMG_SPACE_SRGB };
    let b = r.to_bytes();
    let mut h = null_mut();
    ok(unsafe { bk_img_raster_from_bytes(r.width(), r.height(), &f, b.as_ptr(), b.len(), 0, &mut h) });
    h
}

fn bytes(h: *mut BkImgRaster) -> Vec<u8> {
    let (mut w, mut hh) = (0, 0);
    let mut f = RGBA8;
    ok(unsafe { bk_img_raster_info(h, &mut w, &mut hh, &mut f) });
    let mut size = 0u64;
    ok(unsafe { bk_img_raster_byte_size(h, &mut size) });
    let mut b = vec![0u8; size as usize];
    ok(unsafe { bk_img_raster_read(h, null(), &f, b.as_mut_ptr(), b.len(), 0) });
    ok(unsafe { bk_img_raster_free(h) });
    b
}

fn picture(w: u32, h: u32, seed: u32) -> Raster {
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let a = if (x + y + seed).is_multiple_of(3) { 255 } else { (x * 9 + y * 5 + seed) % 256 };
            px.extend_from_slice(&[(x * 7 + seed) as u8, (y * 11) as u8, (x ^ y) as u8, a as u8]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap()
}

fn mask(w: u32, h: u32) -> Raster {
    let px: Vec<u8> = (0..w * h).map(|i| ((i * 37) % 256) as u8).collect();
    Raster::from_bytes(w, h, PixelFormat::GREY8, &px).unwrap()
}

/// The same document in Rust.
fn rust_doc() -> Document {
    let mut d = Document::new(300, 260, Depth::U8).unwrap();
    d.push(Layer::pixels("paper", picture(300, 260, 1))).unwrap();
    let g = d.push(Layer::group("group")).unwrap();
    let mut a = Layer::pixels_at("a", picture(120, 90, 2), 200, 180);
    a.blend = BlendMode::Multiply;
    a.opacity = 0.75;
    let mut m = LayerMask::new(mask(100, 100), 190, 170);
    m.reveal_outside = true;
    a.mask = Some(m);
    d.insert(Some(g), 0, a).unwrap();
    let mut c = Layer::pixels_at("clipped", picture(60, 60, 3), 230, 200);
    c.clip = true;
    c.blend = BlendMode::Screen;
    d.insert(Some(g), 1, c).unwrap();
    let mut adj = Layer::adjustment("hue", Step::Hsl(Hsl { hue: 30.0, ..Default::default() }));
    adj.opacity = 0.5;
    d.push(adj).unwrap();
    d
}

#[test]
fn a_document_built_in_c_draws_the_rust_bytes() {
    let _g = serial();
    let expect = rust_doc().flatten(&Default::default()).unwrap().to_bytes();
    unsafe {
        let mut doc = null_mut();
        ok(bk_img_doc_new(300, 260, BK_IMG_DEPTH_U8, &mut doc));
        let mut id = 0u64;
        let r = c_raster(&picture(300, 260, 1));
        ok(bk_img_doc_add_pixels(doc, &place(0, 0, "paper"), r, 0, 0, &mut id));
        ok(bk_img_raster_free(r));
        let mut group = 0u64;
        ok(bk_img_doc_add_group(doc, &place(0, 1, "group"), 0, &mut group));
        let r = c_raster(&picture(120, 90, 2));
        let mut a = 0u64;
        ok(bk_img_doc_add_pixels(doc, &place(group, 0, "a"), r, 200, 180, &mut a));
        ok(bk_img_raster_free(r));
        let mut info = BkImgLayerInfo::default();
        ok(bk_img_doc_layer_info(doc, a, &mut info));
        assert_eq!((info.kind, info.x, info.y, info.width, info.height), (BK_IMG_LAYER_PIXELS, 200, 180, 120, 90));
        assert_eq!((info.visible, info.blend, info.opacity), (1, BK_IMG_LAYER_BLEND_NORMAL, 1.0));
        info.blend = BK_IMG_LAYER_BLEND_MULTIPLY;
        info.opacity = 0.75;
        ok(bk_img_doc_layer_set_info(doc, a, &info));
        let m = c_grey(&mask(100, 100));
        ok(bk_img_doc_layer_set_mask(doc, a, &BkImgLayerMask { x: 190, y: 170, reveal_outside: 1, enabled: 1 }, m));
        ok(bk_img_raster_free(m));
        let r = c_raster(&picture(60, 60, 3));
        let mut c = 0u64;
        ok(bk_img_doc_add_pixels(doc, &place(group, 1, "clipped"), r, 230, 200, &mut c));
        ok(bk_img_raster_free(r));
        ok(bk_img_doc_layer_info(doc, c, &mut info));
        info.clip = 1;
        info.blend = BK_IMG_LAYER_BLEND_SCREEN;
        ok(bk_img_doc_layer_set_info(doc, c, &info));
        let step = r#"{"hsl": {"hue": 30}}"#;
        let mut adj = 0u64;
        ok(bk_img_doc_add_adjustment(doc, &place(0, 2, "hue"), step.as_ptr() as *const c_char, step.len(), &mut adj));
        ok(bk_img_doc_layer_info(doc, adj, &mut info));
        assert_eq!(info.kind, BK_IMG_LAYER_ADJUSTMENT);
        info.opacity = 0.5;
        ok(bk_img_doc_layer_set_info(doc, adj, &info));

        let mut out = null_mut();
        ok(bk_img_doc_flatten(doc, null(), &mut out));
        assert!(bytes(out) == expect);
        // the C document is the Rust one, ids and all
        let mut rd = null_mut();
        ok(bk_img_doc_new(1, 1, BK_IMG_DEPTH_U8, &mut rd));
        let mut copy = null_mut();
        ok(bk_img_doc_clone(doc, &mut copy));
        assert_eq!(bk_img_doc_equal(doc, copy), 1);
        assert_eq!(bk_img_doc_equal(doc, rd), 0);
        let mut ids = [0u64; 8];
        let mut n = 0;
        ok(bk_img_doc_ids(doc, ids.as_mut_ptr(), ids.len(), &mut n));
        assert_eq!(&ids[..n], [id, group, a, c, adj]);
        let mut count = 0;
        ok(bk_img_doc_layer_count(doc, group, &mut count));
        assert_eq!(count, 2);
        ok(bk_img_doc_layer_count(doc, 0, &mut count));
        assert_eq!(count, 3);
        let mut at = 0;
        ok(bk_img_doc_layer_at(doc, group, 1, &mut at));
        assert_eq!(at, c);
        let (mut p, mut i) = (9u64, 9usize);
        ok(bk_img_doc_layer_location(doc, c, &mut p, &mut i));
        assert_eq!((p, i), (group, 1));

        // a rectangle, and the renderer
        let rect = BkImgRect { x: 190, y: 170, w: 100, h: 80 };
        ok(bk_img_doc_render(doc, &rect, null(), &mut out));
        let part = bytes(out);
        let mut view = null_mut();
        ok(bk_img_renderer_new(&mut view));
        ok(bk_img_renderer_render(view, doc, &rect, null(), &mut out));
        assert!(bytes(out) == part);
        let (mut drawn, mut kept) = (0u64, 0usize);
        ok(bk_img_renderer_stats(view, &mut drawn, &mut kept));
        assert_eq!((drawn, kept), (2, 2));
        ok(bk_img_renderer_render(view, doc, &rect, null(), &mut out));
        bytes(out);
        ok(bk_img_renderer_stats(view, &mut drawn, &mut kept));
        assert_eq!(drawn, 2);
        ok(bk_img_renderer_clear(view));
        ok(bk_img_renderer_stats(view, null_mut(), &mut kept));
        assert_eq!(kept, 0);

        for h in [doc, rd, copy] {
            ok(bk_img_doc_free(h));
        }
        ok(bk_img_renderer_free(view));
        assert_eq!(bk_img_doc_live_handles(), 0);
        assert_eq!(bk_img_renderer_live_handles(), 0);
        assert_eq!(bk_img_raster_live_handles(), 0);
    }
}

#[test]
fn names_pixels_masks_and_steps_go_in_and_out() {
    let _g = serial();
    unsafe {
        let mut doc = null_mut();
        ok(bk_img_doc_new(40, 30, BK_IMG_DEPTH_U16, &mut doc));
        let (mut w, mut h, mut d) = (0, 0, 0);
        ok(bk_img_doc_info(doc, &mut w, &mut h, &mut d));
        assert_eq!((w, h, d), (40, 30, BK_IMG_DEPTH_U16));
        let r = c_raster(&picture(4, 3, 0));
        let mut id = 0;
        ok(bk_img_doc_add_pixels(doc, &place(0, 0, ""), r, 1, 2, &mut id));
        ok(bk_img_raster_free(r));
        let name = "Ébauche";
        ok(bk_img_doc_layer_set_name(doc, id, name.as_ptr() as *const c_char, name.len()));
        let mut buf = [0u8; 32];
        let mut n = 0;
        ok(bk_img_doc_layer_name(doc, id, buf.as_mut_ptr(), buf.len(), &mut n));
        assert_eq!(&buf[..n], name.as_bytes());
        // pixels come back in the document's format (16 bits)
        let mut px = null_mut();
        ok(bk_img_doc_layer_pixels(doc, id, &mut px));
        let mut f = RGBA8;
        ok(bk_img_raster_info(px, null_mut(), null_mut(), &mut f));
        assert_eq!(f.depth, BK_IMG_DEPTH_U16);
        ok(bk_img_raster_free(px));
        // writing a rectangle marks only it
        let mut s0 = 0;
        ok(bk_img_doc_stamp(doc, &mut s0));
        let red = [255u8, 0, 0, 255];
        let one = BkImgRect { x: 3, y: 2, w: 1, h: 1 };
        ok(bk_img_doc_layer_write(doc, id, &one, &RGBA8, red.as_ptr(), 4, 0));
        let mut rects = [BkImgRect { x: 0, y: 0, w: 0, h: 0 }; 4];
        ok(bk_img_doc_changed_since(doc, s0, rects.as_mut_ptr(), rects.len(), &mut n));
        assert_eq!(n, 1);
        assert_eq!((rects[0].w, rects[0].h), (40, 30));
        let mut out = null_mut();
        let at = BkImgRect { x: 4, y: 4, w: 1, h: 1 };
        ok(bk_img_doc_render(doc, &at, null(), &mut out));
        let b = bytes(out);
        assert_eq!(b, [255, 255, 0, 0, 0, 0, 255, 255]);
        // a mask: in and out
        let m = c_grey(&mask(5, 5));
        ok(bk_img_doc_layer_set_mask(doc, id, null(), m));
        ok(bk_img_raster_free(m));
        let mut mi = BkImgLayerMask::default();
        let mut mr = null_mut();
        ok(bk_img_doc_layer_mask(doc, id, &mut mi, &mut mr));
        assert_eq!((mi.x, mi.y, mi.reveal_outside, mi.enabled), (0, 0, 0, 1));
        ok(bk_img_raster_info(mr, &mut w, &mut h, &mut f));
        assert_eq!((w, h, f.mode, f.depth), (5, 5, BK_IMG_MODE_GREY, BK_IMG_DEPTH_U16));
        ok(bk_img_raster_free(mr));
        ok(bk_img_doc_layer_remove_mask(doc, id));
        assert_eq!(bk_img_doc_layer_mask(doc, id, &mut mi, null_mut()), BK_ERR_INVALID);
        // a step: in and out, normalized
        let st = r#"{"levels": {"master": {"gamma": 1.5}}}"#;
        let mut adj = 0;
        ok(bk_img_doc_add_adjustment(doc, &place(0, 1, "lv"), st.as_ptr() as *const c_char, st.len(), &mut adj));
        let (mut t, mut tl) = (null_mut(), 0);
        ok(bk_img_doc_layer_step(doc, adj, &mut t, &mut tl));
        let text = String::from_utf8(std::slice::from_raw_parts(t, tl).to_vec()).unwrap();
        bk_buffer_free(t, tl);
        assert!(text.contains("levels") && text.contains("1.5"), "{text}");
        let inv = r#"{"invert": {}}"#;
        ok(bk_img_doc_layer_set_step(doc, adj, inv.as_ptr() as *const c_char, inv.len()));
        // metadata and depth
        let mut meta = null_mut();
        ok(bk_img_doc_meta(doc, &mut meta));
        ok(bk_img_doc_set_meta(doc, meta));
        ok(bk_img_meta_free(meta));
        ok(bk_img_doc_set_depth(doc, BK_IMG_DEPTH_U8));
        ok(bk_img_doc_info(doc, null_mut(), null_mut(), &mut d));
        assert_eq!(d, BK_IMG_DEPTH_U8);
        // duplicate, move, remove
        let mut copy = 0;
        ok(bk_img_doc_duplicate(doc, id, &mut copy));
        ok(bk_img_doc_move(doc, copy, 0, 0));
        let mut first = 0;
        ok(bk_img_doc_layer_at(doc, 0, 0, &mut first));
        assert_eq!(first, copy);
        ok(bk_img_doc_remove(doc, copy));
        ok(bk_img_doc_free(doc));
        assert_eq!(bk_img_doc_live_handles(), 0);
        assert_eq!(bk_img_raster_live_handles(), 0);
    }
}

#[test]
fn every_call_checks_what_it_is_given() {
    let _g = serial();
    unsafe {
        let mut doc = null_mut();
        assert_eq!(bk_img_doc_new(10, 10, BK_IMG_DEPTH_F32, &mut doc), BK_ERR_INVALID);
        assert_eq!(bk_img_doc_new(0, 10, BK_IMG_DEPTH_U8, &mut doc), BK_ERR_INVALID);
        assert_eq!(bk_img_doc_new(10, 10, BK_IMG_DEPTH_U8, null_mut()), BK_ERR_NULL);
        ok(bk_img_doc_new(10, 10, BK_IMG_DEPTH_U8, &mut doc));
        let mut id = 0;
        assert_eq!(bk_img_doc_add_group(doc, null(), 0, &mut id), BK_ERR_NULL);
        assert_eq!(bk_img_doc_add_group(doc, &place(0, 1, "g"), 0, &mut id), BK_ERR_INVALID);
        assert_eq!(bk_img_doc_add_group(doc, &place(77, 0, "g"), 0, &mut id), BK_ERR_INVALID);
        ok(bk_img_doc_add_group(doc, &place(0, 0, "g"), 1, &mut id));
        let mut info = BkImgLayerInfo::default();
        ok(bk_img_doc_layer_info(doc, id, &mut info));
        assert_eq!((info.kind, info.pass_through, info.children), (BK_IMG_LAYER_GROUP, 1, 0));
        assert_eq!(bk_img_doc_layer_info(doc, 99, &mut info), BK_ERR_INVALID);
        assert!(message().contains("no layer 99"), "{}", message());
        info.blend = 19;
        assert_eq!(bk_img_doc_layer_set_info(doc, id, &info), BK_ERR_INVALID);
        info.blend = 0;
        info.opacity = 2.0;
        assert_eq!(bk_img_doc_layer_set_info(doc, id, &info), BK_ERR_INVALID);
        assert_eq!(bk_img_doc_layer_set_info(doc, id, null()), BK_ERR_NULL);
        let blur = r#"{"gaussian_blur": {}}"#;
        let e = bk_img_doc_add_adjustment(doc, &place(0, 0, "b"), blur.as_ptr() as *const c_char, blur.len(), &mut id);
        assert_eq!(e, BK_ERR_INVALID);
        assert!(message().contains("not gaussian_blur"), "{}", message());
        let typo = r#"{"levles": {}}"#;
        let e = bk_img_doc_add_adjustment(doc, &place(0, 0, "b"), typo.as_ptr() as *const c_char, typo.len(), &mut id);
        assert_eq!(e, BK_ERR_INVALID);
        let mut px = null_mut();
        assert_eq!(bk_img_doc_layer_pixels(doc, id, &mut px), BK_ERR_INVALID);
        let mut out = null_mut();
        let outside = BkImgRect { x: 5, y: 5, w: 6, h: 1 };
        assert_eq!(bk_img_doc_render(doc, &outside, null(), &mut out), BK_ERR_INVALID);
        // a cancelled control
        let mut ctl = null_mut();
        ok(bk_img_control_new(&mut ctl));
        ok(bk_img_control_cancel(ctl));
        assert_eq!(bk_img_doc_flatten(doc, ctl, &mut out), BK_ERR_CANCELLED);
        ok(bk_img_control_free(ctl));
        ok(bk_img_doc_free(doc));
        assert_eq!(bk_img_doc_free(doc), BK_ERR_HANDLE);
        assert_eq!(bk_img_doc_layer_count(doc, 0, &mut 0), BK_ERR_HANDLE);
        assert_eq!(bk_img_doc_free(null_mut()), BK_OK);
        assert_eq!(bk_img_doc_live_handles(), 0);
    }
}
