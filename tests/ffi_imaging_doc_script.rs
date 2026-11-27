//! Session scripts through C against Rust (0.34 2a2): a session recorded through `bk_img_doc_*` gives the script
//! text the same session gives in Rust, byte for byte; scripts go in and out as text and files and play back;
//! errors keep their position, and every call checks its handles.

use brightkiln::imaging::doc::{Document, History, Layer, Script};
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

fn picture(w: u32, h: u32) -> Raster {
    let px: Vec<u8> = (0..w * h * 4).map(|i| (i * 7 % 251) as u8).collect();
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap()
}

fn text_of(s: *const BkImgScript) -> String {
    let (mut d, mut n) = (null_mut(), 0usize);
    ok(unsafe { bk_img_script_to_text(s, &mut d, &mut n) });
    let t = String::from_utf8(unsafe { std::slice::from_raw_parts(d, n) }.to_vec()).unwrap();
    unsafe { bk_buffer_free(d, n) };
    t
}

/// The session in Rust.
fn rust_script() -> (String, Document) {
    let mut h = History::new(Document::new(300, 200, Depth::U8).unwrap(), Default::default());
    h.record();
    let id = h.push(Layer::pixels_at("sky", picture(300, 200), 0, 0)).unwrap();
    h.begin("stroke");
    for k in 0..6 {
        let rc = Rect { x: 40 + 3 * k, y: 60, w: 4, h: 4 };
        let p = picture(4, 4).to_bytes();
        h.edit_pixels(id, rc, |r| r.write_rect(rc, PixelFormat::RGBA8, &p, 16)).unwrap();
    }
    h.end().unwrap();
    h.edit(id, |l| l.opacity = 0.5).unwrap();
    h.undo().unwrap();
    (h.take_script().unwrap().to_text().unwrap(), h.document().clone())
}

#[test]
fn a_session_through_c_writes_the_rust_script() {
    let _g = serial();
    let (want, end) = rust_script();
    unsafe {
        let mut doc = null_mut();
        ok(bk_img_doc_new(300, 200, BK_IMG_DEPTH_U8, &mut doc));
        let mut start = null_mut();
        ok(bk_img_doc_clone(doc, &mut start));
        ok(bk_img_doc_history_on(doc, null()));
        assert_eq!(bk_img_doc_recording(doc), 0);
        ok(bk_img_doc_record_start(doc));
        assert_eq!(bk_img_doc_recording(doc), 1);
        let p = picture(300, 200).to_bytes();
        let mut r = null_mut();
        ok(bk_img_raster_from_bytes(300, 200, &RGBA8, p.as_ptr(), p.len(), 0, &mut r));
        let mut id = 0u64;
        let place = BkImgNewLayer { parent: 0, index: 0, name: "sky".as_ptr() as *const c_char, name_len: 3 };
        ok(bk_img_doc_add_pixels(doc, &place, r, 0, 0, &mut id));
        ok(bk_img_raster_free(r));
        ok(bk_img_doc_step_begin(doc, "stroke".as_ptr() as *const c_char, 6, null(), 0));
        for k in 0..6 {
            let rc = BkImgRect { x: 40 + 3 * k, y: 60, w: 4, h: 4 };
            let p = picture(4, 4).to_bytes();
            ok(bk_img_doc_layer_write(doc, id, &rc, &RGBA8, p.as_ptr(), p.len(), 0));
        }
        ok(bk_img_doc_step_end(doc));
        let mut li = BkImgLayerInfo::default();
        ok(bk_img_doc_layer_info(doc, id, &mut li));
        li.opacity = 0.5;
        ok(bk_img_doc_layer_set_info(doc, id, &li));
        assert_eq!(bk_img_doc_undo(doc), 1);
        let mut s = null_mut();
        ok(bk_img_doc_record_take(doc, &mut s));
        assert_eq!(bk_img_doc_recording(doc), 0);
        assert_eq!(bk_img_doc_record_take(doc, &mut s), BK_ERR_INVALID);
        let text = text_of(s);
        assert_eq!(text, want);
        let (mut w, mut h, mut d, mut n) = (0, 0, 0, 0);
        ok(bk_img_script_info(s, &mut w, &mut h, &mut d, &mut n));
        assert_eq!((w, h, d, n), (300, 200, BK_IMG_DEPTH_U8, 4));

        // read back from the text and played onto the start
        let mut back = null_mut();
        ok(bk_img_script_from_text(text.as_ptr() as *const c_char, text.len(), null(), 0, &mut back));
        ok(bk_img_script_play(back, start, null()));
        assert_eq!(bk_img_doc_equal(start, doc), 1);
        let rust = Script::from_text(&text, &Default::default()).unwrap();
        let mut d2 = Document::new(300, 200, Depth::U8).unwrap();
        rust.play_document(&mut d2, &Default::default()).unwrap();
        assert!(d2 == end);

        // saved with its pictures as files, loaded, and played onto a new document of its canvas
        let dir = std::env::temp_dir().join(format!("bk_ffi_script_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.json");
        let ps = path.to_str().unwrap();
        ok(bk_img_script_save(s, ps.as_ptr() as *const c_char, ps.len(), 1));
        assert!(dir.join("pixels/0001.png").exists());
        let mut loaded = null_mut();
        ok(bk_img_script_load(ps.as_ptr() as *const c_char, ps.len(), &mut loaded));
        let mut fresh = null_mut();
        ok(bk_img_script_new_document(loaded, &mut fresh));
        ok(bk_img_script_play(loaded, fresh, null()));
        assert_eq!(bk_img_doc_equal(fresh, doc), 1);
        std::fs::remove_dir_all(&dir).unwrap();

        // the history took the played steps: undoing them gives the start
        ok(bk_img_doc_history_on(fresh, null()));
        ok(bk_img_script_play(loaded, fresh, null()));
        let mut hi = BkImgHistoryInfo::default();
        ok(bk_img_doc_history_info(fresh, &mut hi));
        assert_eq!((hi.undo_steps, hi.redo_steps), (2, 1));

        for h in [s, back, loaded] {
            ok(bk_img_script_free(h));
        }
        for d in [doc, start, fresh] {
            ok(bk_img_doc_free(d));
        }
    }
}

#[test]
fn script_calls_check_what_they_are_given() {
    let _g = serial();
    unsafe {
        let live = bk_img_script_live_handles();
        let mut s = null_mut();
        let bad = r#"{"format": "brightkiln_session", "version": 1,
 "canvas": {"width": 8, "height": 8, "depth": 8}, "entries": ["jump"]}"#;
        assert_eq!(
            bk_img_script_from_text(bad.as_ptr() as *const c_char, bad.len(), null(), 0, &mut s),
            BK_ERR_INVALID
        );
        let (mut line, mut col, mut off) = (0u32, 0u32, 0u64);
        assert_eq!(bk_data_error_position(&mut line, &mut col, &mut off), 1);
        assert_eq!((line, col), (2, 63));
        assert!(message().contains("unknown entry \"jump\""), "{}", message());
        assert_eq!(bk_img_script_from_text(null(), 0, null(), 0, &mut s), BK_ERR_INVALID);
        let good = r#"{"format": "brightkiln_session", "version": 1,
 "canvas": {"width": 8, "height": 8, "depth": 8}, "entries": ["undo"]}"#;
        ok(bk_img_script_from_text(good.as_ptr() as *const c_char, good.len(), null(), 0, &mut s));
        let mut doc = null_mut();
        ok(bk_img_doc_new(8, 8, BK_IMG_DEPTH_U8, &mut doc));
        assert_eq!(bk_img_script_play(s, doc, null()), BK_ERR_INVALID);
        assert!(message().contains("entries[0]: undo: there is no step to undo"), "{}", message());
        assert_eq!(bk_data_error_position(&mut line, &mut col, &mut off), 1);
        assert_eq!((line, col), (2, 63));
        let mut other = null_mut();
        ok(bk_img_doc_new(9, 8, BK_IMG_DEPTH_U8, &mut other));
        assert_eq!(bk_img_script_play(s, other, null()), BK_ERR_INVALID);
        assert_eq!(bk_img_script_play(null(), doc, null()), BK_ERR_NULL);
        let missing = "/nonexistent/folder/s.json";
        let mut l = null_mut();
        assert_eq!(bk_img_script_load(missing.as_ptr() as *const c_char, missing.len(), &mut l), BK_ERR_INVALID);
        ok(bk_img_script_free(s));
        assert_eq!(bk_img_script_free(s), BK_ERR_HANDLE);
        ok(bk_img_script_free(null_mut()));
        assert_eq!(bk_img_script_live_handles(), live);
        ok(bk_img_doc_free(doc));
        ok(bk_img_doc_free(other));
    }
}
