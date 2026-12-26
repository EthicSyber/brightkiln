//! A document's files through C against Rust (0.34): loading, saving, previews, exporting and layer files
//! give the bytes the Rust calls give; options come as text; errors name their cause; no handle is left behind.

#[path = "support/doc_fix.rs"]
mod doc_fix;
#[path = "support/psd_fix.rs"]
mod psd_fix;

use brightkiln::imaging::doc::{self, Document, ExportOptions, LayerExportOptions, SaveOptions};
use brightkiln::imaging::{self, Depth, EncodeOptions, PixelFormat, Raster};
use brightkiln::*;
use std::os::raw::c_char;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

/// A handle number no object has (far past any the tests make).
const DEAD_HANDLE: usize = 1 << 40;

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

fn sample() -> Document {
    let mut d = doc_fix::random_doc(21, 280, 300, Depth::U16, 5);
    d.set_meta(doc_fix::full_meta(2));
    d
}

/// The document loaded into a C handle.
unsafe fn c_doc(d: &Document) -> *mut BkImgDoc {
    let f = d.to_bkimage(&Default::default()).unwrap();
    let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
    ok(bk_img_doc_load(f.as_ptr(), f.len(), null(), 0, null(), &mut l));
    assert_eq!(l.kind, BK_IMG_DOC_BKIMAGE);
    l.doc
}

#[test]
fn saving_and_loading_give_the_rust_bytes() {
    let _g = serial();
    let d = sample();
    unsafe {
        let h = c_doc(&d);
        for opts in ["", r#"{"preview": "full", "level": 9}"#, r#"{"preview": "none"}"#] {
            let (p, n) = text(opts);
            let (mut data, mut len) = (null_mut(), 0);
            ok(bk_img_doc_to_bkimage(h, p, n, null(), &mut data, &mut len));
            let want = d.to_bkimage(&if opts.is_empty() {
                SaveOptions::default()
            } else {
                SaveOptions::from_text(opts).unwrap()
            });
            assert_eq!(take(data, len), want.unwrap(), "{opts}");
        }
        // on disk, and the preview read on its own
        let dir = std::env::temp_dir().join(format!("bk_ffi_doc_file_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("doc.bkimage").to_str().unwrap().to_string();
        let (pp, pn) = text(&path);
        ok(bk_img_doc_save(h, pp, pn, null(), 0, null()));
        let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
        ok(bk_img_doc_open(pp, pn, null(), 0, null(), &mut l));
        assert_eq!(bk_img_doc_equal(h, l.doc), 1);
        ok(bk_img_doc_free(l.doc));
        let file = std::fs::read(&path).unwrap();
        let mut r = null_mut();
        ok(bk_img_doc_read_preview(file.as_ptr(), file.len(), null(), 0, &mut r));
        let want = doc::read_preview(&file, &Default::default()).unwrap().unwrap();
        let (mut w, mut hh) = (0, 0);
        let mut f = BkImgPixelFormat { mode: 0, depth: 0, space: 0 };
        ok(bk_img_raster_info(r, &mut w, &mut hh, &mut f));
        assert_eq!((w, hh), (want.width(), want.height()));
        ok(bk_img_raster_free(r));
        let none = d.to_bkimage(&SaveOptions { preview: doc::Preview::None, ..Default::default() }).unwrap();
        ok(bk_img_doc_read_preview(none.as_ptr(), none.len(), null(), 0, &mut r));
        assert!(r.is_null());
        std::fs::remove_dir_all(&dir).unwrap();
        ok(bk_img_doc_free(h));
    }
    assert_eq!(bk_img_doc_live_handles(), 0);
}

#[test]
fn importing_through_c() {
    let _g = serial();
    let r = doc_fix::picture(&mut doc_fix::Lcg(3), 20, 10, Depth::U8, false);
    let png = imaging::encode(&r, &Default::default(), &EncodeOptions::Png(Default::default())).unwrap();
    unsafe {
        let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
        let (p, n) = text(r#"{"frames_as_layers": false}"#);
        ok(bk_img_doc_load(png.as_ptr(), png.len(), p, n, null(), &mut l));
        assert_eq!((l.kind, l.image_format), (BK_IMG_DOC_IMAGE, BK_IMG_FORMAT_PNG));
        ok(bk_img_doc_free(l.doc));
        // from a raster handle
        let px = r.to_bytes();
        let f = BkImgPixelFormat { mode: BK_IMG_MODE_RGBA, depth: BK_IMG_DEPTH_U8, space: BK_IMG_SPACE_SRGB };
        let mut rh = null_mut();
        ok(bk_img_raster_from_bytes(20, 10, &f, px.as_ptr(), px.len(), 0, &mut rh));
        let mut h = null_mut();
        ok(bk_img_doc_from_image(rh, null(), &mut h));
        let want = Document::from_image(&r, Default::default()).unwrap();
        let wh = c_doc(&want);
        assert_eq!(bk_img_doc_equal(h, wh), 1);
        ok(bk_img_raster_free(rh));
        ok(bk_img_doc_free(h));
        ok(bk_img_doc_free(wh));
    }
    assert_eq!(bk_img_doc_live_handles(), 0);
}

#[test]
fn exporting_gives_the_rust_bytes() {
    let _g = serial();
    let d = sample();
    unsafe {
        let h = c_doc(&d);
        for opts in ["", r#"{"format": {"jpeg": {"quality": 70}}}"#, r#"{"format": "qoi", "background": [1, 2, 3]}"#] {
            let (p, n) = text(opts);
            let (mut data, mut len) = (null_mut(), 0);
            ok(bk_img_doc_export(h, p, n, null(), &mut data, &mut len));
            let o = if opts.is_empty() { ExportOptions::default() } else { ExportOptions::from_text(opts).unwrap() };
            assert_eq!(take(data, len), d.export(&o).unwrap(), "{opts}");
        }
        let opts = r#"{"names": "{id}-{name}", "trim": true, "groups": true}"#;
        let want = d.export_layers(&LayerExportOptions::from_text(opts).unwrap()).unwrap();
        let (p, n) = text(opts);
        let mut files = null_mut();
        ok(bk_img_doc_export_layers(h, p, n, null(), &mut files));
        let mut count = 0;
        ok(bk_img_layer_files_count(files, &mut count));
        assert_eq!(count, want.len());
        for (i, w) in want.iter().enumerate() {
            let mut f = BkImgLayerFile { id: 0, name: null(), name_len: 0, data: null(), len: 0 };
            ok(bk_img_layer_files_get(files, i, &mut f));
            let name = std::slice::from_raw_parts(f.name as *const u8, f.name_len + 1);
            assert_eq!(&name[..f.name_len], w.name.as_bytes());
            assert_eq!(name[f.name_len], 0);
            assert_eq!((f.id, std::slice::from_raw_parts(f.data, f.len)), (w.id.get(), &w.data[..]));
        }
        ok(bk_img_layer_files_free(files));
        // into a folder, and export_to taking the format from the extension
        let dir = std::env::temp_dir().join(format!("bk_ffi_doc_layers_{}", std::process::id()));
        let ds = dir.to_str().unwrap().to_string();
        let (dp, dn) = text(&ds);
        let mut written = 0;
        ok(bk_img_doc_export_layers_to(h, dp, dn, null(), 0, null(), &mut written));
        assert_eq!(written, std::fs::read_dir(&dir).unwrap().count());
        let path = dir.join("flat.webp").to_str().unwrap().to_string();
        let (pp, pn) = text(&path);
        ok(bk_img_doc_export_to(h, pp, pn, null(), 0, null()));
        let o = ExportOptions { encode: EncodeOptions::WebP(Default::default()), ..Default::default() };
        assert_eq!(std::fs::read(&path).unwrap(), d.export(&o).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
        ok(bk_img_doc_free(h));
    }
    assert_eq!(bk_img_layer_files_live_handles(), 0);
    assert_eq!(bk_img_doc_live_handles(), 0);
}

#[test]
fn errors() {
    let _g = serial();
    unsafe {
        let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
        let junk = b"not a file";
        assert_eq!(bk_img_doc_load(junk.as_ptr(), junk.len(), null(), 0, null(), &mut l), BK_ERR_DECODE);
        assert!(message().contains("not a .bkimage file or an image file"), "{}", message());
        let mut kind = 0;
        bk_img_error(&mut kind, null_mut(), null_mut());
        assert_eq!(kind, BK_IMG_E_FORMAT);
        // option text errors name the key
        let png =
            imaging::encode(&Raster::new(1, 1, PixelFormat::RGB8).unwrap(), &Default::default(), &EncodeOptions::Qoi)
                .unwrap();
        let (p, n) = text(r#"{"frames": true}"#);
        assert_ne!(bk_img_doc_load(png.as_ptr(), png.len(), p, n, null(), &mut l), BK_OK);
        assert!(message().contains("unknown key \"frames\""), "{}", message());
        bk_img_error(&mut kind, null_mut(), null_mut());
        assert_eq!(kind, BK_IMG_E_TEXT);
        // a cancelled control stops before starting
        let mut c = null_mut();
        ok(bk_control_new(&mut c));
        ok(bk_control_cancel(c));
        let h = c_doc(&Document::new(4, 4, Depth::U8).unwrap());
        let (mut data, mut len) = (null_mut(), 0usize);
        assert_ne!(bk_img_doc_to_bkimage(h, null(), 0, c, &mut data, &mut len), BK_OK);
        bk_img_error(&mut kind, null_mut(), null_mut());
        assert_eq!(kind, BK_IMG_E_CANCELLED);
        ok(bk_control_free(c));
        // bad template, null results, dead handles
        let (p, n) = text(r#"{"names": "{nope}"}"#);
        let mut files = null_mut();
        assert_ne!(bk_img_doc_export_layers(h, p, n, null(), &mut files), BK_OK);
        assert!(message().contains("unknown field {nope}"), "{}", message());
        assert_eq!(bk_img_doc_export(h, null(), 0, null(), null_mut(), &mut len), BK_ERR_NULL);
        assert_eq!(bk_img_layer_files_count(DEAD_HANDLE as *const BkImgLayerFiles, &mut len), BK_ERR_HANDLE);
        ok(bk_img_doc_free(h));
        assert_eq!(bk_img_doc_export(h, null(), 0, null(), &mut data, &mut len), BK_ERR_HANDLE);
        ok(bk_img_layer_files_free(null_mut()));
    }
    assert_eq!(bk_img_doc_live_handles(), 0);
}

/// The messages of the last call's warnings.
unsafe fn warning_messages() -> Vec<String> {
    (0..bk_img_warning_count())
        .map(|i| {
            let (mut k, mut has, mut off, mut n) = (0u32, 0u8, 0u64, 0usize);
            let mut buf = vec![0u8; 4096];
            ok(bk_img_warning(i, &mut k, &mut has, &mut off, buf.as_mut_ptr(), buf.len(), &mut n));
            String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
        })
        .collect()
}

#[test]
fn openraster_through_c() {
    let _g = serial();
    let d = sample();
    unsafe {
        let h = c_doc(&d);
        for opts in ["", r#"{"level": 1}"#] {
            let (p, n) = text(opts);
            let (mut data, mut len) = (null_mut(), 0);
            ok(bk_img_doc_to_ora(h, p, n, null(), &mut data, &mut len));
            let got_warnings = warning_messages();
            let o =
                if opts.is_empty() { doc::OraOptions::default() } else { doc::OraOptions::from_text(opts).unwrap() };
            let want = d.to_ora(&o).unwrap();
            let msgs: Vec<String> = want.warnings.iter().map(|w| w.message.clone()).collect();
            assert!(!msgs.is_empty());
            assert_eq!(got_warnings, msgs, "{opts}");
            let file = take(data, len);
            assert_eq!(file, want.data, "{opts}");
            let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
            ok(bk_img_doc_load(file.as_ptr(), file.len(), null(), 0, null(), &mut l));
            assert_eq!((l.kind, l.image_format), (BK_IMG_DOC_OPENRASTER, 0));
            let back = doc::load(&file, &Default::default()).unwrap();
            assert_eq!(warning_messages().len(), back.warnings.len());
            ok(bk_img_doc_free(l.doc));
        }
        let dir = std::env::temp_dir().join(format!("bk_ffi_doc_ora_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("doc.ora").to_str().unwrap().to_string();
        let (pp, pn) = text(&path);
        ok(bk_img_doc_save_ora(h, pp, pn, null(), 0, null()));
        assert!(!warning_messages().is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), d.to_ora(&Default::default()).unwrap().data);
        let (p, n) = text(r#"{"level": 12}"#);
        assert_ne!(bk_img_doc_save_ora(h, pp, pn, p, n, null()), BK_OK);
        assert!(message().contains("level"), "{}", message());
        std::fs::remove_dir_all(&dir).unwrap();
        ok(bk_img_doc_free(h));
    }
    assert_eq!(bk_img_doc_live_handles(), 0);
}

#[test]
fn save_as_through_c() {
    let _g = serial();
    let d = sample();
    let dir = std::env::temp_dir().join(format!("bk_ffi_doc_save_as_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let named = |n: &str| dir.join(n).to_str().unwrap().to_string();
    unsafe {
        let h = c_doc(&d);
        // the format given, whatever the name; else the name's
        let formats = [
            r#"{"bkimage": {"level": 1}}"#,
            r#"{"ora": {}}"#,
            r#"{"psd": {"compression": "zip"}}"#,
            r#"{"image": {"format": {"jpeg": {"quality": 70}}}}"#,
            "",
        ];
        for (i, t) in formats.iter().enumerate() {
            let (path, want) = (named(&format!("doc{i}.ora")), named("want"));
            let ((pp, pn), (fp, fn_)) = (text(&path), text(t));
            ok(bk_img_doc_save_as(h, pp, pn, fp, fn_, null()));
            let got = warning_messages();
            let f = match *t {
                "" => doc::SaveFormat::OpenRaster(Default::default()),
                t => doc::SaveFormat::from_text(t).unwrap(),
            };
            let warnings: Vec<String> = f.write(&d, &want).unwrap().iter().map(|w| w.message.clone()).collect();
            assert_eq!(got, warnings, "{t}");
            assert_eq!(std::fs::read(&path).unwrap(), std::fs::read(&want).unwrap(), "{t}");
        }
        // refused, with nothing written
        let gone = named("gone.xyz");
        let (pp, pn) = text(&gone);
        assert_eq!(bk_img_doc_save_as(h, pp, pn, null(), 0, null()), BK_ERR_INVALID);
        for t in ["{}", "{", r#"{"ora": {"level": 12}}"#, r#"{"ora": {}, "psd": {}}"#] {
            let (fp, fn_) = text(t);
            assert!(bk_img_doc_save_as(h, pp, pn, fp, fn_, null()) < 0, "{t}");
        }
        // cancelled before it starts
        let mut c = null_mut();
        ok(bk_control_new(&mut c));
        ok(bk_control_cancel(c));
        for t in &formats[..4] {
            let (fp, fn_) = text(t);
            assert_eq!(bk_img_doc_save_as(h, pp, pn, fp, fn_, c), BK_ERR_CANCELLED, "{t}");
        }
        ok(bk_control_free(c));
        assert!(!Path::new(&gone).exists());
        ok(bk_img_doc_free(h));
        let (fp, fn_) = text(formats[0]);
        assert_eq!(bk_img_doc_save_as(h, pp, pn, fp, fn_, null()), BK_ERR_HANDLE);
    }
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(bk_img_doc_live_handles(), 0);
}

#[test]
fn psd_through_c() {
    let _g = serial();
    let d = sample();
    unsafe {
        let h = c_doc(&d);
        for opts in ["", r#"{"compression": "zip", "grey": "auto"}"#] {
            let (p, n) = text(opts);
            let (mut data, mut len) = (null_mut(), 0);
            ok(bk_img_doc_to_psd(h, p, n, null(), &mut data, &mut len));
            let got_warnings = warning_messages();
            let o =
                if opts.is_empty() { doc::PsdOptions::default() } else { doc::PsdOptions::from_text(opts).unwrap() };
            let want = d.to_psd(&o).unwrap();
            let msgs: Vec<String> = want.warnings.iter().map(|w| w.message.clone()).collect();
            assert_eq!(got_warnings, msgs, "{opts}");
            let file = take(data, len);
            assert_eq!(file, want.data, "{opts}");
            let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
            ok(bk_img_doc_load(file.as_ptr(), file.len(), null(), 0, null(), &mut l));
            assert_eq!((l.kind, l.image_format), (BK_IMG_DOC_PSD, 0));
            ok(bk_img_doc_free(l.doc));
        }
        let dir = std::env::temp_dir().join(format!("bk_ffi_doc_psd_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("doc.psd").to_str().unwrap().to_string();
        let (pp, pn) = text(&path);
        ok(bk_img_doc_save_psd(h, pp, pn, null(), 0, null()));
        assert_eq!(std::fs::read(&path).unwrap(), d.to_psd(&Default::default()).unwrap().data);
        let (p, n) = text(r#"{"compression": "lzw"}"#);
        assert_ne!(bk_img_doc_save_psd(h, pp, pn, p, n, null()), BK_OK);
        assert!(message().contains("compression"), "{}", message());
        std::fs::remove_dir_all(&dir).unwrap();
        ok(bk_img_doc_free(h));
    }
    assert_eq!(bk_img_doc_live_handles(), 0);
}

#[test]
fn psd_files_load_through_c() {
    let _g = serial();
    let mut f = psd_fix::PFile::new(3, 2, 8, 3, vec![vec![10; 6], vec![20; 6], vec![30; 6]]);
    f.layers = vec![psd_fix::PLayer::rgba8("a", 1, 0, 2, 2, &[1, 2, 3, 255].repeat(4), 1).block(b"hue2", vec![0; 8])];
    let file = psd_fix::build(&f);
    let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
    ok(unsafe { bk_img_doc_load(file.as_ptr(), file.len(), null(), 0, null(), &mut l) });
    assert_eq!((l.kind, l.image_format), (BK_IMG_DOC_PSD, 0));
    let back = doc::load(&file, &Default::default()).unwrap();
    assert_eq!(unsafe { warning_messages() }, back.warnings.iter().map(|w| w.message.clone()).collect::<Vec<_>>());
    ok(unsafe { bk_img_doc_free(l.doc) });
}
