//! Text layers through C against Rust (0.34): the same text layers added, edited, given fonts, moved, turned
//! and rasterized with `bk_img_doc_*` and with `History` give the same documents (as `.bkimage` bytes) and steps;
//! the text, font and layout read back as Rust gives them; and the calls check their handles and values.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::doc::{Content, Document, History, Layer, LayerId, Parts, TextAlign, TextFont, TextLayer};
use brightkiln::imaging::resample::Affine;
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

unsafe fn c_text(h: *mut BkImgDoc, id: u64) -> String {
    let (mut data, mut len) = (null_mut(), 0);
    ok(bk_img_doc_text(h, id, &mut data, &mut len));
    String::from_utf8(take(data, len)).unwrap()
}

unsafe fn add(h: *mut BkImgDoc, name: &str, settings: &str, font: Option<&BkImgTextFont>) -> u64 {
    let place = BkImgNewLayer { parent: 0, index: 0, name: name.as_ptr() as *const c_char, name_len: name.len() };
    let (s, n) = text(settings);
    let mut id = 0;
    ok(bk_img_doc_add_text(h, &place, s, n, font.map_or(null(), |f| f as *const _), &mut id));
    id
}

#[test]
fn text_layers_through_c_are_the_rust_ones() {
    let _g = serial();
    let font = doc_fix::test_font();
    let bytes = font.data().to_vec();
    for depth in [Depth::U8, Depth::U16] {
        let start = Document::new(90, 60, depth).unwrap();
        // Rust
        let mut r = History::new(start.clone(), Default::default());
        let mut a = TextLayer::new("Hello,\nkiln");
        a.set_size(21.0);
        a.align = TextAlign::Centre;
        a.set_color([0.9, 0.2, 0.1, 1.0]);
        a.placement = Affine::rotate(12.0).then(&Affine::translate(45.0, 3.5));
        let ra = r.insert(None, 0, Layer::text("title", a.clone())).unwrap();
        let mut b = TextLayer::new("Ax o");
        b.set_font(font.clone());
        b.set_size(17.0);
        b.set_line_spacing(1.25);
        let rb = r.insert(None, 0, Layer::text("note", b.clone())).unwrap();
        let mut a2 = a.clone();
        a2.set_plain_text("Hello,\nbrightkiln");
        a2.set_size(18.0);
        r.set_text(ra, a2.clone()).unwrap();
        let mut a3 = a2.clone();
        a3.set_font(font.clone());
        r.set_text(ra, a3).unwrap();
        r.translate(rb, 4, -2, Parts::Both).unwrap();
        r.orient_layer(ra, Orientation::MirrorHorizontal, Parts::Both).unwrap();
        r.rasterize(rb).unwrap();
        // C
        unsafe {
            let mut h = null_mut();
            ok(bk_img_doc_new(90, 60, if depth == Depth::U16 { BK_IMG_DEPTH_U16 } else { BK_IMG_DEPTH_U8 }, &mut h));
            ok(bk_img_doc_history_on(h, null()));
            let f = BkImgTextFont { data: bytes.as_ptr(), len: bytes.len(), face: 0 };
            let s = r#"{"text": "Hello,\nkiln", "size": 21, "align": "centre", "color": [0.9, 0.2, 0.1, 1]}"#;
            let ca = add(h, "title", s, None);
            let p = a.placement;
            let place = format!(r#"{{"placement": [{}, {}, {}, {}, {}, {}]}}"#, p.a, p.b, p.c, p.d, p.e, p.f);
            let (t, n) = text(&place);
            ok(bk_img_doc_set_text(h, ca, t, n));
            let cb = add(h, "note", r#"{"text": "Ax o", "size": 17, "line_spacing": 1.25}"#, Some(&f));
            let (t, n) = text(r#"{"text": "Hello,\nbrightkiln", "size": 18}"#);
            ok(bk_img_doc_set_text(h, ca, t, n));
            ok(bk_img_doc_set_text_font(h, ca, &f));
            ok(bk_img_doc_translate(h, cb, 4, -2, null(), 0));
            ok(bk_img_doc_orient_layer(h, ca, 2, null(), 0));
            ok(bk_img_doc_rasterize(h, cb));
            assert_eq!((ca, cb), (ra.get(), rb.get()));
            let mut steps = c_steps(h);
            // the placement went in as its own step in C
            assert_eq!(steps.remove(1), "edit text");
            let want: Vec<String> = r.steps().iter().map(|s| s.name.clone()).collect();
            assert_eq!(steps, want);
            assert_eq!(c_bytes(h), r.document().to_bkimage(&Default::default()).unwrap(), "{depth:?}");
            // read back
            let Content::Text(t) = &r.document().layer(ra).unwrap().content else { unreachable!() };
            let got = c_text(h, ca);
            assert!(
                got.contains("\"text\": \"Hello,\\nbrightkiln\"") && got.contains("\"align\": \"centre\""),
                "{got}"
            );
            let (mut data, mut len, mut face, mut builtin) = (null_mut(), 0, 9, 9);
            ok(bk_img_doc_text_font(h, ca, &mut data, &mut len, &mut face, &mut builtin));
            assert_eq!((take(data, len), face, builtin), (bytes.clone(), 0, 0));
            let (mut data, mut len) = (null_mut(), 0);
            ok(bk_img_doc_text_layout(h, ca, &mut data, &mut len));
            let layout = String::from_utf8(take(data, len)).unwrap();
            let l = t.layout().unwrap();
            assert!(layout.contains(&format!("\"shown\": {}", l.shown)), "{layout}");
            assert!(layout.contains(&format!("\"height\": {}", l.layout.size().1 as f64)), "{layout}");
            assert_eq!(layout.matches("\"carets\"").count(), 2);
            let mut info = std::mem::zeroed::<BkImgLayerInfo>();
            ok(bk_img_doc_layer_info(h, ca, &mut info));
            let (raster, x, y) = t.drawn().unwrap();
            assert_eq!((info.kind, info.x, info.y, info.width), (BK_IMG_LAYER_TEXT, x, y, raster.width()));
            let mut px = null_mut();
            ok(bk_img_doc_layer_pixels(h, ca, &mut px));
            bk_img_raster_free(px);
            // undo all the way
            while bk_img_doc_undo(h) == 1 {}
            let mut fresh = null_mut();
            ok(bk_img_doc_new(
                90,
                60,
                if depth == Depth::U16 { BK_IMG_DEPTH_U16 } else { BK_IMG_DEPTH_U8 },
                &mut fresh,
            ));
            assert_eq!(bk_img_doc_equal(h, fresh), 1, "undone to the start (ids are never given again)");
            bk_img_doc_free(fresh);
            bk_img_doc_free(h);
        }
    }
}

#[test]
fn one_font_given_twice_is_kept_once() {
    let _g = serial();
    let bytes = doc_fix::test_font().data().to_vec();
    unsafe {
        let mut h = null_mut();
        ok(bk_img_doc_new(40, 30, BK_IMG_DEPTH_U8, &mut h));
        for _ in 0..2 {
            let copy = bytes.clone();
            let f = BkImgTextFont { data: copy.as_ptr(), len: copy.len(), face: 0 };
            add(h, "t", r#"{"text": "ox"}"#, Some(&f));
        }
        let file = c_bytes(h);
        assert_eq!(file.windows(bytes.len()).filter(|w| *w == &bytes[..]).count(), 1);
        bk_img_doc_free(h);
    }
}

#[test]
fn bad_values_and_handles_fail_cleanly() {
    let _g = serial();
    unsafe {
        let mut h = null_mut();
        ok(bk_img_doc_new(40, 30, BK_IMG_DEPTH_U8, &mut h));
        let id = add(h, "t", r#"{"text": "hi"}"#, None);
        let before = c_bytes(h);
        for s in [
            r#"{"size": 0}"#,
            r#"{"size": "big"}"#,
            r#"{"color": [2, 0, 0, 1]}"#,
            r#"{"align": "middle"}"#,
            r#"{"placement": [0, 0, 0, 0, 0, 0]}"#,
            r#"{"placement": [1, 0]}"#,
            r#"{"text": "bell\u0007"}"#,
            r#"{"wrap": 3}"#,
            "not json",
        ] {
            let (t, n) = text(s);
            assert_ne!(bk_img_doc_set_text(h, id, t, n), BK_OK, "{s}");
            let place = BkImgNewLayer { parent: 0, index: 0, name: null(), name_len: 0 };
            let mut out = 0;
            assert_ne!(bk_img_doc_add_text(h, &place, t, n, null(), &mut out), BK_OK, "{s}");
        }
        let junk = [0u8; 64];
        let f = BkImgTextFont { data: junk.as_ptr(), len: junk.len(), face: 0 };
        assert_ne!(bk_img_doc_set_text_font(h, id, &f), BK_OK);
        let f = BkImgTextFont { data: null(), len: 10, face: 0 };
        assert_ne!(bk_img_doc_set_text_font(h, id, &f), BK_OK);
        assert_eq!(c_bytes(h), before);
        // not a text layer, no layer, no handle
        let mut g = 0;
        let place = BkImgNewLayer { parent: 0, index: 0, name: null(), name_len: 0 };
        ok(bk_img_doc_add_group(h, &place, 0, &mut g));
        let (t, n) = text(r#"{"size": 10}"#);
        assert_ne!(bk_img_doc_set_text(h, g, t, n), BK_OK);
        assert_ne!(bk_img_doc_rasterize(h, g), BK_OK);
        assert_ne!(bk_img_doc_rasterize(h, 999), BK_OK);
        let (mut data, mut len) = (null_mut(), 0);
        assert_ne!(bk_img_doc_text(h, g, &mut data, &mut len), BK_OK);
        assert_ne!(bk_img_doc_text(null_mut(), id, &mut data, &mut len), BK_OK);
        assert_ne!(bk_img_doc_text_layout(h, id, null_mut(), &mut len), BK_OK);
        assert_ne!(bk_img_doc_rasterize(null_mut(), id), BK_OK);
        // the built-in font reads back as built in
        let (mut face, mut builtin) = (9, 9);
        ok(bk_img_doc_text_font(h, id, &mut data, &mut len, &mut face, &mut builtin));
        assert_eq!((take(data, len), face, builtin), (TextFont::builtin().data().to_vec(), 0, 1));
        bk_img_doc_free(h);
    }
    let _ = LayerId::from_u64(1);
}

/// Fonts added under family names, listed, and a layer's layout as a handle (0.35 6b1).
#[test]
fn fonts_by_family_and_layout_handles() {
    let _g = serial();
    let bytes = doc_fix::test_font().data().to_vec();
    unsafe {
        let mut h = null_mut();
        ok(bk_img_doc_new(120, 60, BK_IMG_DEPTH_U8, &mut h));
        ok(bk_img_doc_history_on(h, null()));
        let id = add(
            h,
            "t",
            r#"{"text": "Some text in WoAx", "style": "font-size: 14px", "spans": [{"start": 13, "end": 17, "style": "font-family: Test"}], "frame": {"area": {"width": 60}}, "placement": [1, 0, 5, 0, 1, 7]}"#,
            None,
        );
        let f = BkImgTextFont { data: bytes.as_ptr(), len: bytes.len(), face: 0 };
        let (fam, fl) = text("Test");
        ok(bk_img_doc_add_text_font(h, id, fam, fl, &f));
        assert_eq!(c_steps(h).last().map(String::as_str), Some("edit text"));
        let mut n = 9;
        ok(bk_img_doc_text_font_count(h, id, &mut n));
        assert_eq!(n, 1);
        let mut info = std::mem::zeroed::<BkImgTextFontInfo>();
        let (mut buf, mut flen) = ([0u8; 16], 0);
        ok(bk_img_doc_text_font_at(h, id, 0, buf.as_mut_ptr(), buf.len(), &mut flen, &mut info));
        assert_eq!((&buf[..flen], info.face, info.stand_in), (&b"Test"[..], 0, 0));
        assert_eq!(take(info.data, info.len), bytes);

        // The layout handle is the layer's layout.
        let mut l = null_mut();
        let mut where_ = BkImgTextLayoutInfo::default();
        ok(bk_img_doc_text_layout_handle(h, id, &mut l, &mut where_));
        let doc = {
            let file = c_bytes(h);
            brightkiln::imaging::doc::load(&file, &Default::default()).unwrap().document
        };
        let Some(Content::Text(t)) = doc.layer(LayerId::from_u64(id)).map(|x| &x.content) else { panic!("text") };
        let want = t.layout().unwrap();
        assert_eq!((where_.offset_x, where_.offset_y, where_.shown), (want.offset.0, want.offset.1, want.shown));
        assert_eq!(where_.placement, [1.0, 0.0, 5.0, 0.0, 1.0, 7.0]);
        let mut count = 0;
        ok(bk_layout_lines(l, null_mut(), 0, &mut count));
        assert_eq!(count, want.layout.lines().len());
        assert!(count > 1, "the area wraps");
        let mut gl = vec![BkTextGlyph::default(); want.layout.glyphs().len()];
        ok(bk_layout_glyphs(l, gl.as_mut_ptr(), gl.len(), &mut count));
        assert_eq!(count, gl.len());
        for (c, r) in gl.iter().zip(want.layout.glyphs()) {
            assert_eq!((c.x, c.baseline, c.glyph, c.face), (r.x, r.baseline, u32::from(r.glyph.0), r.face_id.0));
        }
        assert!(gl.iter().any(|g| g.face == 1), "the span's family is the added font");
        bk_layout_free(l);
        ok(bk_img_doc_text_layout_handle(h, id, &mut l, null_mut()));
        bk_layout_free(l);

        // Errors.
        let mut g = 0;
        let place = BkImgNewLayer { parent: 0, index: 0, name: null(), name_len: 0 };
        ok(bk_img_doc_add_group(h, &place, 0, &mut g));
        assert_eq!(bk_img_doc_add_text_font(h, id, fam, 0, &f), BK_ERR_INVALID, "empty family");
        assert_eq!(bk_img_doc_add_text_font(h, id, fam, fl, null()), BK_ERR_NULL);
        assert_eq!(bk_img_doc_add_text_font(h, g, fam, fl, &f), BK_ERR_INVALID);
        let junk = [0u8; 32];
        let bad = BkImgTextFont { data: junk.as_ptr(), len: junk.len(), face: 0 };
        assert_ne!(bk_img_doc_add_text_font(h, id, fam, fl, &bad), BK_OK);
        assert_eq!(bk_img_doc_text_font_count(h, g, &mut n), BK_ERR_INVALID);
        assert_eq!(bk_img_doc_text_font_count(h, id, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_img_doc_text_font_at(h, id, 1, null_mut(), 0, &mut flen, &mut info), BK_ERR_INVALID);
        assert_eq!(bk_img_doc_text_font_at(h, id, 0, null_mut(), 0, &mut flen, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_img_doc_text_layout_handle(h, g, &mut l, null_mut()), BK_ERR_INVALID);
        assert_eq!(bk_img_doc_text_layout_handle(h, id, null_mut(), null_mut()), BK_ERR_NULL);
        assert_ne!(bk_img_doc_text_layout_handle(null_mut(), id, &mut l, null_mut()), BK_OK);
        ok(bk_img_doc_text_font_count(h, id, &mut n));
        assert_eq!(n, 1, "failed calls add nothing");
        bk_img_doc_free(h);
    }
}
