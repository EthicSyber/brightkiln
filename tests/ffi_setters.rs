//! 0.36 1c3: setters that cannot lose a change (C's masked updates of layers, metadata, animations and physics
//! settings; whole-list replaces of metadata entries), batch settings, `export_layers_to` giving paths, and the
//! public quantizing forms against `bk_img_quantize`.
use brightkiln::imaging::batch::{Existing, OutputFormat};
use brightkiln::imaging::doc::{Document, Layer, LayerExportOptions};
use brightkiln::imaging::{self, Depth, EncodeOptions, PixelFormat, QuantizeOptions, Raster};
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

const RGBA8: BkImgPixelFormat =
    BkImgPixelFormat { mode: BK_IMG_MODE_RGBA, depth: BK_IMG_DEPTH_U8, space: BK_IMG_SPACE_SRGB };

fn picture(w: u32, h: u32, seed: u32) -> Raster {
    let mut px = Vec::new();
    for y in 0..h {
        for x in 0..w {
            px.extend_from_slice(&[(x * 7 + seed) as u8, (y * 11 + seed) as u8, (x ^ y) as u8, 255]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &px).unwrap()
}

fn c_raster(r: &Raster) -> *mut BkImgRaster {
    let b = r.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes();
    let mut h = null_mut();
    ok(unsafe { bk_img_raster_from_bytes(r.width(), r.height(), &RGBA8, b.as_ptr(), b.len(), 0, &mut h) });
    h
}

fn layer_info(doc: *mut BkImgDoc, id: u64) -> BkImgLayerInfo {
    let mut i = BkImgLayerInfo::default();
    ok(unsafe { bk_img_doc_layer_info(doc, id, &mut i) });
    i
}

#[test]
fn layer_update_sets_only_the_named_fields() {
    let _g = serial();
    unsafe {
        let mut doc = null_mut();
        ok(bk_img_doc_new(8, 8, BK_IMG_DEPTH_U8, &mut doc));
        let r = c_raster(&picture(4, 4, 1));
        let new = BkImgNewLayer { parent: 0, index: 0, name: null(), name_len: 0 };
        let mut id = 0;
        ok(bk_img_doc_add_pixels(doc, &new, r, 1, 2, &mut id));
        ok(bk_img_raster_free(r));
        let mut g = 0;
        ok(bk_img_doc_add_group(doc, &BkImgNewLayer { index: 1, ..new }, 0, &mut g));
        let before = layer_info(doc, id);
        // everything else in the struct is junk: only the named fields are read
        let junk = BkImgLayerInfo { blend: 999, x: 77, y: 88, opacity: 0.25, visible: 0, locked: 1, ..before };
        ok(bk_img_doc_layer_update(doc, id, &junk, BK_IMG_LAYER_SET_OPACITY));
        let after = layer_info(doc, id);
        assert_eq!((after.opacity, after.visible, after.locked), (0.25, before.visible, before.locked));
        assert_eq!((after.x, after.y, after.blend), (before.x, before.y, before.blend));
        ok(bk_img_doc_layer_update(doc, id, &junk, BK_IMG_LAYER_SET_OFFSET | BK_IMG_LAYER_SET_LOCKED));
        let after = layer_info(doc, id);
        assert_eq!((after.x, after.y, after.locked), (77, 88, 1));
        // a named value out of range: nothing changes
        let bad = BkImgLayerInfo { visible: 0, ..junk };
        assert_eq!(
            bk_img_doc_layer_update(doc, id, &bad, BK_IMG_LAYER_SET_BLEND | BK_IMG_LAYER_SET_VISIBLE),
            BK_ERR_INVALID
        );
        assert!(message().contains("unknown blend mode 999"), "{}", message());
        assert_eq!(layer_info(doc, id).visible, after.visible);
        // an unknown bit, a null info, a dead layer
        assert_eq!(bk_img_doc_layer_update(doc, id, &junk, 1 << 7), BK_ERR_INVALID);
        assert!(message().contains("BK_IMG_LAYER_SET_"), "{}", message());
        assert_eq!(bk_img_doc_layer_update(doc, id, null(), BK_IMG_LAYER_SET_ALL), BK_ERR_NULL);
        assert_ne!(bk_img_doc_layer_update(doc, 12345, &junk, BK_IMG_LAYER_SET_VISIBLE), BK_OK);
        // pass-through reaches groups; an offset is ignored there
        let gi = layer_info(doc, g);
        let pt = BkImgLayerInfo { pass_through: 1, x: 5, ..gi };
        ok(bk_img_doc_layer_update(doc, g, &pt, BK_IMG_LAYER_SET_PASS_THROUGH | BK_IMG_LAYER_SET_OFFSET));
        assert_eq!(layer_info(doc, g).pass_through, 1);
        // the whole-struct setter is every bit
        let all = BkImgLayerInfo { blend: BK_IMG_LAYER_BLEND_SCREEN, opacity: 0.5, x: -3, y: 4, ..layer_info(doc, id) };
        let mut copy = null_mut();
        ok(bk_img_doc_clone(doc, &mut copy));
        ok(bk_img_doc_layer_set_info(doc, id, &all));
        ok(bk_img_doc_layer_update(copy, id, &all, BK_IMG_LAYER_SET_ALL));
        let (a, b) = (layer_info(doc, id), layer_info(copy, id));
        assert_eq!((a.blend, a.opacity, a.x, a.y, a.visible), (b.blend, b.opacity, b.x, b.y, b.visible));
        ok(bk_img_doc_free(copy));
        ok(bk_img_doc_free(doc));
    }
}

#[test]
fn two_threads_updating_one_layer_lose_nothing() {
    let _g = serial();
    unsafe {
        let mut doc = null_mut();
        ok(bk_img_doc_new(4, 4, BK_IMG_DEPTH_U8, &mut doc));
        let r = c_raster(&picture(2, 2, 0));
        let mut id = 0;
        ok(bk_img_doc_add_pixels(
            doc,
            &BkImgNewLayer { parent: 0, index: 0, name: null(), name_len: 0 },
            r,
            0,
            0,
            &mut id,
        ));
        ok(bk_img_raster_free(r));
        let d = doc as usize;
        // one thread moves the layer, the other changes its opacity; each checks its own field after every call
        let mover = std::thread::spawn(move || {
            for k in 0..300 {
                let i = BkImgLayerInfo { x: k, y: -k, ..Default::default() };
                ok(bk_img_doc_layer_update(d as *mut BkImgDoc, id, &i, BK_IMG_LAYER_SET_OFFSET));
            }
        });
        for k in 0..300 {
            let i = BkImgLayerInfo { opacity: k as f32 / 300.0, ..Default::default() };
            ok(bk_img_doc_layer_update(doc, id, &i, BK_IMG_LAYER_SET_OPACITY));
            assert_eq!(layer_info(doc, id).opacity, k as f32 / 300.0);
        }
        mover.join().unwrap();
        let i = layer_info(doc, id);
        assert_eq!((i.x, i.y, i.opacity), (299, -299, 299.0 / 300.0));
        ok(bk_img_doc_free(doc));
    }
}

fn meta_fields(m: *mut BkImgMeta) -> BkImgMetaFields {
    let mut f = unsafe { std::mem::zeroed::<BkImgMetaFields>() };
    ok(unsafe { bk_img_meta_fields(m, &mut f) });
    f
}

#[test]
fn meta_update_sets_only_the_named_groups() {
    let _g = serial();
    unsafe {
        let mut m = null_mut();
        ok(bk_img_meta_new(&mut m));
        let mut f = std::mem::zeroed::<BkImgMetaFields>(); // orientation 0: invalid, but not named below
        f.has_gamma = 1;
        f.gamma = 45455;
        ok(bk_img_meta_update_fields(m, &f, BK_IMG_META_SET_GAMMA));
        let got = meta_fields(m);
        assert_eq!((got.orientation, got.has_gamma, got.gamma), (1, 1, 45455));
        f.orientation = 6;
        f.has_gamma = 0;
        f.has_density = 1;
        (f.density_x, f.density_y, f.density_unit) = (72, 72, BK_IMG_DENSITY_INCH);
        ok(bk_img_meta_update_fields(m, &f, BK_IMG_META_SET_ORIENTATION | BK_IMG_META_SET_DENSITY));
        let got = meta_fields(m);
        assert_eq!((got.orientation, got.has_gamma, got.has_density, got.density_x), (6, 1, 1, 72));
        // a named group refused: nothing changes, the other named group included
        f.orientation = 3;
        f.background_kind = 99;
        assert_eq!(
            bk_img_meta_update_fields(m, &f, BK_IMG_META_SET_ORIENTATION | BK_IMG_META_SET_BACKGROUND),
            BK_ERR_INVALID
        );
        assert!(message().contains("unknown background kind 99"), "{}", message());
        assert_eq!(meta_fields(m).orientation, 6);
        assert_eq!(bk_img_meta_update_fields(m, &f, 256), BK_ERR_INVALID);
        assert_eq!(bk_img_meta_update_fields(m, null(), 1), BK_ERR_NULL);
        // set_fields is every group
        let mut all = meta_fields(m);
        all.has_gamma = 0;
        let mut n = null_mut();
        ok(bk_img_meta_new(&mut n));
        ok(bk_img_meta_set_fields(m, &all));
        ok(bk_img_meta_update_fields(n, &all, BK_IMG_META_SET_ALL));
        assert_eq!(bk_img_meta_equal(m, n), 1);
        ok(bk_img_meta_free(n));
        ok(bk_img_meta_free(m));
    }
}

#[test]
fn meta_lists_are_replaced_whole() {
    let _g = serial();
    unsafe {
        let mut m = null_mut();
        ok(bk_img_meta_new(&mut m));
        let entry = |k: &'static str, v: &'static str| BkImgText {
            key: k.as_ptr() as *const c_char,
            key_len: k.len(),
            value: v.as_ptr() as *const c_char,
            value_len: v.len(),
            language: null(),
            language_len: 0,
            translated_key: null(),
            translated_key_len: 0,
            kind: BK_IMG_TEXT_UTF8,
            compressed: 0,
        };
        let ts = [entry("Title", "kiln"), entry("Author", "me")];
        ok(bk_img_meta_set_texts(m, ts.as_ptr(), 2));
        let mut n = 0;
        ok(bk_img_meta_text_count(m, &mut n));
        assert_eq!(n, 2);
        // one bad entry: none set, the old ones kept
        let bad = [entry("A", "b"), entry("", "no key")];
        assert_eq!(bk_img_meta_set_texts(m, bad.as_ptr(), 2), BK_ERR_INVALID);
        ok(bk_img_meta_text_count(m, &mut n));
        assert_eq!(n, 2);
        ok(bk_img_meta_set_texts(m, null(), 0));
        ok(bk_img_meta_text_count(m, &mut n));
        assert_eq!(n, 0);
        assert_eq!(bk_img_meta_set_texts(m, null(), 1), BK_ERR_NULL);
        // chunks
        let d = b"data";
        let cs = [
            BkImgChunk { name: *b"tEXq", place: BK_IMG_CHUNK_AFTER_IDAT, data: d.as_ptr(), len: 4 },
            BkImgChunk { name: *b"abCd", place: BK_IMG_CHUNK_BEFORE_PLTE, data: null(), len: 0 },
        ];
        ok(bk_img_meta_set_chunks(m, cs.as_ptr(), 2));
        ok(bk_img_meta_chunk_count(m, &mut n));
        assert_eq!(n, 2);
        let bad = [BkImgChunk { name: *b"ab1d", ..cs[0] }];
        assert_eq!(bk_img_meta_set_chunks(m, bad.as_ptr(), 1), BK_ERR_INVALID);
        ok(bk_img_meta_chunk_count(m, &mut n));
        assert_eq!(n, 2);
        // segments
        let ss = [BkImgSegment { marker: 0xE5, data: d.as_ptr(), len: 4 }];
        ok(bk_img_meta_set_segments(m, ss.as_ptr(), 1));
        let bad = [ss[0], BkImgSegment { marker: 0xDA, data: null(), len: 0 }];
        assert_eq!(bk_img_meta_set_segments(m, bad.as_ptr(), 2), BK_ERR_INVALID);
        ok(bk_img_meta_segment_count(m, &mut n));
        assert_eq!(n, 1);
        let (mut marker, mut len) = (0u8, 0usize);
        let mut buf = [0u8; 8];
        ok(bk_img_meta_segment(m, 0, &mut marker, buf.as_mut_ptr(), buf.len(), &mut len));
        assert_eq!((marker, &buf[..len]), (0xE5, &d[..]));
        ok(bk_img_meta_free(m));
    }
}

#[test]
fn anim_update_sets_only_the_named_fields() {
    let _g = serial();
    unsafe {
        let mut a = null_mut();
        ok(bk_img_anim_new(10, 20, &mut a));
        let get = || {
            let mut i = BkImgAnimInfo::default();
            ok(bk_img_anim_info(a, &mut i));
            i
        };
        let i = BkImgAnimInfo { width: 1, height: 2, plays: 3, has_background: 1, background: [1, 2, 3, 4], ..get() };
        ok(bk_img_anim_update_info(a, &i, BK_IMG_ANIM_SET_PLAYS));
        assert_eq!((get().width, get().height, get().plays, get().has_background), (10, 20, 3, 0));
        ok(bk_img_anim_update_info(a, &i, BK_IMG_ANIM_SET_HEIGHT | BK_IMG_ANIM_SET_BACKGROUND));
        assert_eq!((get().width, get().height, get().background), (10, 2, [1, 2, 3, 4]));
        let bad = BkImgAnimInfo { has_background: 2, width: 99, ..i };
        assert_eq!(
            bk_img_anim_update_info(a, &bad, BK_IMG_ANIM_SET_WIDTH | BK_IMG_ANIM_SET_BACKGROUND),
            BK_ERR_INVALID
        );
        assert_eq!(get().width, 10);
        assert_eq!(bk_img_anim_update_info(a, &i, 16), BK_ERR_INVALID);
        ok(bk_img_anim_free(a));
    }
}

#[test]
fn physics_update_sets_only_the_named_settings() {
    let _g = serial();
    unsafe {
        let mut w = null_mut();
        ok(bk_physics_world_new(32.0, &mut w));
        let get = || {
            let mut s = std::mem::zeroed::<BkPhysicsSettings>();
            ok(bk_physics_world_settings(w, &mut s));
            s
        };
        let before = get();
        // fixed_step 0 is invalid, but not named
        let s = BkPhysicsSettings {
            gravity: BkVec2 { x: 1.0, y: 2.0 },
            fixed_step: 0.0,
            max_substeps: 3,
            iterations: 4,
            bounce_threshold: 5.0,
        };
        ok(bk_physics_world_update_settings(w, &s, BK_PHYSICS_SET_GRAVITY | BK_PHYSICS_SET_ITERATIONS));
        let g = get();
        assert_eq!((g.gravity.x, g.gravity.y, g.iterations), (1.0, 2.0, 4));
        assert_eq!(
            (g.fixed_step, g.max_substeps, g.bounce_threshold),
            (before.fixed_step, before.max_substeps, before.bounce_threshold)
        );
        assert_eq!(
            bk_physics_world_update_settings(w, &s, BK_PHYSICS_SET_FIXED_STEP | BK_PHYSICS_SET_MAX_SUBSTEPS),
            BK_ERR_INVALID
        );
        assert_eq!(get().max_substeps, before.max_substeps);
        assert_eq!(bk_physics_world_update_settings(w, &s, 32), BK_ERR_INVALID);
        let all = BkPhysicsSettings { fixed_step: 0.01, ..s };
        ok(bk_physics_world_update_settings(w, &all, BK_PHYSICS_SET_ALL));
        let g = get();
        assert_eq!((g.fixed_step, g.max_substeps, g.bounce_threshold), (0.01, 3, 5.0));
        ok(bk_physics_world_free(w));
    }
}

fn settings(b: *mut BkImgBatch) -> String {
    let mut len = 0;
    unsafe {
        ok(bk_img_batch_settings(b, null_mut(), 0, &mut len));
        let mut buf = vec![0u8; len];
        ok(bk_img_batch_settings(b, buf.as_mut_ptr(), buf.len(), &mut len));
        String::from_utf8(buf).unwrap()
    }
}

#[test]
fn batch_settings_from_c() {
    let _g = serial();
    unsafe {
        let mut b = null_mut();
        ok(bk_img_batch_new(null(), &mut b));
        let d = settings(b);
        for k in [
            "\"output_format\"",
            "\"existing\": \"error\"",
            "\"animation_in\": \"keep\"",
            "\"animation_out\"",
            "\"open\"",
        ] {
            assert!(d.contains(k), "{k} in {d}");
        }
        let (p, n) = text(r#"{"output_format": {"fixed": {"webp": {}}}, "existing": "skip"}"#);
        ok(bk_img_batch_set_settings(b, p, n));
        let (p, n) = text(r#"{"animation_out": "frames", "open": {"strict": true}}"#);
        ok(bk_img_batch_set_settings(b, p, n));
        let s = settings(b);
        assert!(s.contains("\"existing\": \"skip\"") && s.contains("\"animation_out\": \"frames\""), "{s}");
        assert!(s.contains("\"strict\": true") && s.contains("webp"), "{s}");
        // the batch document holds the same
        let (mut data, mut len) = (null_mut(), 0usize);
        ok(bk_img_batch_to_text(b, null(), 0, &mut data, &mut len));
        let doc = String::from_utf8(std::slice::from_raw_parts(data, len).to_vec()).unwrap();
        ok(bk_buffer_free(data, len));
        let rb = imaging::batch::Batch::from_text(&doc, &Default::default()).unwrap();
        assert_eq!(rb.existing, Existing::Skip);
        assert!(matches!(rb.format, OutputFormat::Fixed(EncodeOptions::WebP(_))));
        assert!(rb.open.strict);
        // refused text changes nothing, the good keys in it included
        let (p, n) = text(r#"{"existing": "replace", "output_format": "png"}"#);
        assert_eq!(bk_img_batch_set_settings(b, p, n), BK_ERR_INVALID);
        assert!(message().contains("output_format"), "{}", message());
        let (p, n) = text(r#"{"inputs": []}"#);
        assert_eq!(bk_img_batch_set_settings(b, p, n), BK_ERR_INVALID);
        assert!(message().contains("unknown key \"inputs\""), "{}", message());
        assert_eq!(settings(b), s);
        // the settings read back set the same
        let mut c = null_mut();
        ok(bk_img_batch_new(null(), &mut c));
        let (p, n) = text(&s);
        ok(bk_img_batch_set_settings(c, p, n));
        assert_eq!(settings(c), s);
        ok(bk_img_batch_free(c));
        ok(bk_img_batch_free(b));
        let mut len = 0;
        assert_eq!(bk_img_batch_settings(b, null_mut(), 0, &mut len), BK_ERR_HANDLE);
    }
}

#[test]
fn export_layers_to_files_gives_the_paths() {
    let _g = serial();
    let mut d = Document::new(6, 5, Depth::U8).unwrap();
    d.push(Layer::pixels("one", picture(6, 5, 1))).unwrap();
    d.push(Layer::pixels_at("two", picture(3, 2, 2), 1, 1)).unwrap();
    let dir = std::env::temp_dir().join(format!("bk_ffi_setters_layers_{}", std::process::id()));
    let want = d.export_layers_to(dir.join("rust"), &LayerExportOptions::default()).unwrap();
    unsafe {
        let bytes = d.to_bkimage(&Default::default()).unwrap();
        let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
        ok(bk_img_doc_load(bytes.as_ptr(), bytes.len(), null(), 0, null(), &mut l));
        let c = dir.join("c");
        let cs = c.to_str().unwrap().to_string();
        let (p, n) = text(&cs);
        let mut files = null_mut();
        ok(bk_img_doc_export_layers_to_files(l.doc, p, n, null(), 0, null(), &mut files));
        let mut count = 0;
        ok(bk_img_layer_files_count(files, &mut count));
        assert_eq!(count, want.len());
        for (i, w) in want.iter().enumerate() {
            let mut len = 0;
            ok(bk_img_layer_files_path(files, i, null_mut(), 0, &mut len));
            let mut buf = vec![0u8; len];
            ok(bk_img_layer_files_path(files, i, buf.as_mut_ptr(), len, &mut len));
            let got = std::path::PathBuf::from(String::from_utf8(buf).unwrap());
            assert_eq!(got, c.join(w.file_name().unwrap()));
            assert_eq!(std::fs::read(&got).unwrap(), std::fs::read(w).unwrap());
            let mut f = BkImgLayerFile { id: 0, name: null(), name_len: 0, data: null(), len: 0 };
            ok(bk_img_layer_files_get(files, i, &mut f));
            assert_eq!(f.len, 0, "no bytes kept");
            assert_ne!(f.id, 0);
        }
        let mut len = 0;
        assert_eq!(bk_img_layer_files_path(files, count, null_mut(), 0, &mut len), BK_ERR_INVALID);
        ok(bk_img_layer_files_free(files));
        // files made in memory have no paths
        ok(bk_img_doc_export_layers(l.doc, null(), 0, null(), &mut files));
        assert_eq!(bk_img_layer_files_path(files, 0, null_mut(), 0, &mut len), BK_ERR_INVALID);
        assert!(message().contains("no paths"), "{}", message());
        ok(bk_img_layer_files_free(files));
        ok(bk_img_doc_free(l.doc));
    }
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(bk_img_layer_files_live_handles(), 0);
}

#[test]
fn quantizing_several_rasters_in_rust_and_c() {
    let _g = serial();
    let rs = [picture(20, 10, 1), picture(7, 9, 40), picture(3, 3, 90)];
    let o = QuantizeOptions { colors: 16, ..Default::default() };
    let want = imaging::quantize_all(&rs, &o).unwrap();
    assert_eq!(want.len(), 16);
    // one raster alone is `quantize`'s palette
    assert_eq!(imaging::quantize_all(&rs[..1], &o).unwrap(), imaging::quantize(&rs[0], &o).unwrap());
    let run = Runner::new(2);
    assert_eq!(imaging::quantize_all_on(&rs, &o, &run).unwrap(), want);
    assert_eq!(imaging::quantize_on(&rs[1], &o, &run).unwrap(), imaging::quantize(&rs[1], &o).unwrap());
    assert_eq!(rs[0].to_indexed_on(&o, &run).unwrap(), rs[0].to_indexed(&o).unwrap());
    // cancelled before starting
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let stop = Runner::new(1).with_cancel(flag);
    assert!(imaging::quantize_all_on(&rs, &o, &stop).unwrap_err().kind == imaging::ErrorKind::Cancelled);
    assert!(rs[0].to_indexed_on(&o, &stop).unwrap_err().kind == imaging::ErrorKind::Cancelled);
    unsafe {
        let hs: Vec<*mut BkImgRaster> = rs.iter().map(c_raster).collect();
        let cs: Vec<*const BkImgRaster> = hs.iter().map(|&h| h as *const BkImgRaster).collect();
        let (p, n) = text(r#"{"colors": 16}"#);
        let mut buf = [0u8; 1024];
        let mut count = 0;
        ok(bk_img_quantize(cs.as_ptr(), cs.len(), p, n, null(), buf.as_mut_ptr(), &mut count));
        assert_eq!(buf[..count * 4].as_chunks::<4>().0.to_vec(), want);
        for h in hs {
            ok(bk_img_raster_free(h));
        }
    }
}
