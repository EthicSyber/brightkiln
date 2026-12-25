//! The C API of the image browser (0.34) against the Rust one: a folder listed, sorted and refreshed through
//! `bk_img_folder_*` as `Listing` lists it; file details and thumbnails made now and on worker threads as Rust's
//! (the second pass hitting the cache); the disk cache's file names; a save dialog driven through `BkUi` that
//! gives the path and format, confirming a replace; the browser panel's events; bad handles and the wrong `BkUi`.
use brightkiln::imaging::browse::{self, DiskCache, ListOptions, Listing, ThumbOptions};
use brightkiln::imaging::{self, EncodeOptions, PixelFormat, Raster};
use brightkiln::keys::{BK_K_HOME, BK_K_RETURN};
use brightkiln::*;
use std::os::raw::c_char;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

/// A handle number no object has (far past any the tests make).
const DEAD_HANDLE: usize = 1 << 40;

fn ok(rc: i32) {
    assert_eq!(rc, BK_OK, "{}", last());
}

fn last() -> String {
    let mut buf = vec![0u8; 512];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bk_ffi_browse_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("sub")).unwrap();
    for (n, w, h) in [("b.png", 40, 30), ("a.png", 20, 50), ("c.png", 64, 64)] {
        let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
        r.fill([0.8, 0.1, 0.05, 1.0]);
        imaging::save(d.join(n), &r, &Default::default(), &EncodeOptions::for_path(n).unwrap()).unwrap();
    }
    std::fs::write(d.join("notes.txt"), b"not a picture").unwrap();
    // the temp folder may be a link (macOS /var -> /private/var); the dialogs show the real path
    std::fs::canonicalize(&d).unwrap()
}

fn bytes(p: &Path) -> Vec<u8> {
    p.to_str().unwrap().as_bytes().to_vec()
}

/// A path as a JSON string, quotes and all (Windows' separators need escaping).
fn json(p: &Path) -> String {
    format!("{:?}", p.to_str().unwrap())
}

/// Calls a (buf, cap, &len) function, growing the buffer until the whole result fits.
fn text(f: impl Fn(*mut u8, usize, *mut usize) -> i32) -> String {
    let mut cap = 16;
    loop {
        let mut buf = vec![0u8; cap];
        let mut n = 0usize;
        let rc = f(buf.as_mut_ptr(), cap, &mut n);
        assert!(rc >= 0, "{}", last());
        if n <= cap {
            buf.truncate(n);
            return String::from_utf8(buf).unwrap();
        }
        cap = n;
    }
}

#[test]
fn a_folder_lists_as_rust_lists_it() {
    let d = temp("list");
    let p = bytes(&d);
    let o = br#"{"filter": "images", "sort": "size", "descending": true}"#;
    let mut f = null_mut();
    unsafe {
        ok(bk_img_folder_open(p.as_ptr() as *const c_char, p.len(), o.as_ptr() as *const c_char, o.len(), 0, &mut f));
        let rust = Listing::read(&d, &ListOptions::from_text(std::str::from_utf8(o).unwrap()).unwrap()).unwrap();
        let mut n = 0;
        ok(bk_img_folder_count(f, &mut n));
        assert_eq!(n, rust.len());
        let mut names = Vec::new();
        for (i, e) in rust.entries().iter().enumerate() {
            let mut c = BkImgEntry::default();
            ok(bk_img_folder_entry(f, i, &mut c));
            assert_eq!((c.key, c.size), (e.key, e.size));
            let name = text(|b, cap, l| bk_img_folder_name(f, c.key, b, cap, l));
            assert_eq!(name, e.name.to_str().unwrap());
            let mut at = 0;
            assert_eq!(bk_img_folder_index_of(f, c.key, &mut at), 1);
            assert_eq!(at, i);
            names.push((name, c.kind));
        }
        assert_eq!(
            names,
            [("sub".into(), BK_IMG_ENTRY_FOLDER), ("c.png".into(), 0), ("a.png".into(), 0), ("b.png".into(), 0)]
                .map(|(n, k): (String, u32)| (n, k))
        );
        // sorted by name now, then a new file comes in
        ok(bk_img_folder_sort(f, 0, 0, 1));
        let mut c = BkImgEntry::default();
        ok(bk_img_folder_entry(f, 1, &mut c));
        assert_eq!(text(|b, cap, l| bk_img_folder_name(f, c.key, b, cap, l)), "a.png");
        std::fs::copy(d.join("a.png"), d.join("aa.png")).unwrap();
        let mut ch = BkImgFolderChanges::default();
        ok(bk_img_folder_refresh(f, &mut ch));
        assert_eq!((ch.added, ch.removed, ch.changed), (1, 0, 0));
        let mut keys = [0u64; 4];
        let mut got = 0;
        ok(bk_img_folder_changed_keys(f, 0, keys.as_mut_ptr(), 4, &mut got));
        assert_eq!(got, 1);
        assert_eq!(text(|b, cap, l| bk_img_folder_path_of(f, keys[0], b, cap, l)), d.join("aa.png").to_str().unwrap());
        assert_eq!(text(|b, cap, l| bk_img_folder_path(f, b, cap, l)), d.to_str().unwrap());
        assert_eq!(bk_img_folder_truncated(f), 0);
        let mut len = 9;
        assert_eq!(bk_img_folder_error(f, null_mut(), 0, &mut len), 0);
        assert_eq!(len, 0);
        // bad arguments
        assert_eq!(bk_img_folder_sort(f, 9, 0, 0), BK_ERR_INVALID);
        assert_eq!(bk_img_folder_changed_keys(f, 3, null_mut(), 0, &mut got), BK_ERR_INVALID);
        let missing = bytes(&d.join("missing"));
        let mut g = null_mut();
        assert!(bk_img_folder_open(missing.as_ptr() as *const c_char, missing.len(), null(), 0, 0, &mut g) < 0);
        assert_eq!(bk_img_folder_open(p.as_ptr() as *const c_char, 0, null(), 0, 0, &mut g), BK_ERR_INVALID);
        ok(bk_img_folder_free(f));
        assert_eq!(bk_img_folder_count(f, &mut n), BK_ERR_HANDLE);
        assert_eq!(bk_img_folder_count(DEAD_HANDLE as *const BkImgFolder, &mut n), BK_ERR_HANDLE);
    }
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn details_and_thumbnails_now_and_on_workers() {
    let d = temp("thumbs");
    let cache = d.join("cache");
    unsafe {
        let a = bytes(&d.join("a.png"));
        let mut info = BkImgFileInfo::default();
        ok(bk_img_file_info(a.as_ptr() as *const c_char, a.len(), &mut info));
        assert_eq!((info.kind, info.width, info.height, info.orientation), (BK_IMG_FILE_IMAGE, 20, 50, 1));
        assert_eq!(info.extension_matches, 1);
        // a thumbnail made now is Rust's
        let c = bytes(&d.join("c.png"));
        let mut r = null_mut();
        let mut ti = BkImgThumbInfo::default();
        ok(bk_img_thumbnail(c.as_ptr() as *const c_char, c.len(), 32, null(), 0, &mut r, &mut ti));
        let rust = browse::thumbnail(d.join("c.png"), 32, &ThumbOptions::default()).unwrap();
        let mut w = 0;
        let mut h = 0;
        ok(bk_img_raster_info(r, &mut w, &mut h, null_mut()));
        assert_eq!((w, h), (rust.raster.width(), rust.raster.height()));
        assert_eq!(ti.source, BK_IMG_THUMB_DECODED);
        ok(bk_img_raster_free(r));
        // the folder's thumbnail
        let dp = bytes(&d);
        ok(bk_img_folder_thumbnail(dp.as_ptr() as *const c_char, dp.len(), 128, null(), 0, &mut r, null_mut()));
        ok(bk_img_raster_free(r));

        // details on workers, an error for a file that is not a picture
        let mut inf = null_mut();
        ok(bk_img_infos_new(2, &mut inf));
        for (k, n) in [(1u64, "a.png"), (2, "notes.txt")] {
            let p = bytes(&d.join(n));
            ok(bk_img_infos_request(inf, k, p.as_ptr() as *const c_char, p.len(), BK_IMG_PRIORITY_VISIBLE));
        }
        let mut got = Vec::new();
        let end = Instant::now() + Duration::from_secs(20);
        while got.len() < 2 && Instant::now() < end {
            bk_img_infos_wait(inf, 100);
            let (mut k, mut st) = (0u64, 0i32);
            if bk_img_infos_poll(inf, &mut k, &mut info, &mut st) == 1 {
                got.push((k, st, info.width));
            }
        }
        got.sort();
        assert_eq!(got[0], (1, BK_OK, 20));
        assert_eq!(got[1].0, 2);
        assert!(got[1].1 < 0);
        assert!(!text(|b, cap, l| bk_img_infos_error(inf, b, cap, l)).is_empty());
        assert_eq!(bk_img_infos_request(inf, 1, a.as_ptr() as *const c_char, a.len(), 7), BK_ERR_INVALID);
        ok(bk_img_infos_free(inf));

        // thumbnails on workers through a disk cache: the second thumbnailer finds them on disk
        let o = format!(r#"{{"threads": 2, "disk": {}, "disk_min_file": 0}}"#, json(&cache));
        let mut sources = Vec::new();
        for _pass in 0..2 {
            let mut t = null_mut();
            ok(bk_img_thumbnailer_new(o.as_ptr() as *const c_char, o.len(), &mut t));
            for (k, n) in [(1u64, "a.png"), (2, "b.png"), (3, "c.png")] {
                let p = bytes(&d.join(n));
                ok(bk_img_thumbnailer_request(t, k, p.as_ptr() as *const c_char, p.len(), 64, 0, 0));
            }
            let mut pass = Vec::new();
            let end = Instant::now() + Duration::from_secs(20);
            while pass.len() < 3 && Instant::now() < end {
                bk_img_thumbnailer_wait(t, 100);
                let (mut k, mut st, mut r) = (0u64, 0i32, null_mut());
                if bk_img_thumbnailer_poll(t, &mut k, &mut r, &mut ti, &mut st) == 1 {
                    assert_eq!(st, BK_OK, "{}", text(|b, cap, l| bk_img_thumbnailer_error(t, b, cap, l)));
                    ok(bk_img_raster_free(r));
                    pass.push((k, ti.source));
                }
            }
            pass.sort();
            sources.push(pass.iter().map(|p| p.1).collect::<Vec<_>>());
            let (mut pending, mut count, mut size) = (9, 0, 0);
            ok(bk_img_thumbnailer_usage(t, &mut pending, &mut count, &mut size));
            assert_eq!((pending, count), (0, 3));
            ok(bk_img_thumbnailer_free(t));
        }
        assert_eq!(sources, [vec![BK_IMG_THUMB_DECODED; 3], vec![BK_IMG_THUMB_DISK; 3]]);

        // the disk cache: its file names are Rust's, pruning keeps what is there
        let cp = bytes(&cache);
        let mut dc = null_mut();
        ok(bk_img_disk_cache_new(cp.as_ptr() as *const c_char, cp.len(), 1 << 30, &mut dc));
        let rust = DiskCache::new(&cache, 1 << 30).unwrap();
        let bucket = browse::bucket(64);
        let file =
            text(|b, cap, l| bk_img_disk_cache_file_for(dc, a.as_ptr() as *const c_char, a.len(), bucket, b, cap, l));
        assert_eq!(file, rust.file_for(&d.join("a.png"), bucket).to_str().unwrap());
        assert!(Path::new(&file).is_file());
        let (mut files, mut size) = (0, 0u64);
        ok(bk_img_disk_cache_usage(dc, &mut files, &mut size));
        assert_eq!(files, 3);
        assert_eq!(bk_img_disk_cache_get(dc, a.as_ptr() as *const c_char, a.len(), bucket, &mut r), 1);
        ok(bk_img_disk_cache_put(dc, a.as_ptr() as *const c_char, a.len(), bucket * 2, r));
        ok(bk_img_raster_free(r));
        let mut pr = BkImgPruned::default();
        ok(bk_img_disk_cache_prune(dc, &mut pr));
        assert_eq!((pr.gone, pr.files), (0, 4));
        ok(bk_img_disk_cache_remove(dc, a.as_ptr() as *const c_char, a.len()));
        ok(bk_img_disk_cache_usage(dc, &mut files, null_mut()));
        assert_eq!(files, 2);
        ok(bk_img_disk_cache_free(dc));
    }
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn places_and_dates() {
    let t = text(|b, cap, l| unsafe { bk_img_places(b, cap, l) });
    assert!(t.starts_with('['), "{t}");
    let s = text(|b, cap, l| unsafe { bk_img_format_time(946_728_000, 0, 3600, b, cap, l) });
    assert_eq!(s, "2000-01-01 13:00");
    let s = text(|b, cap, l| unsafe { bk_img_format_time(-60, 0, 0, b, cap, l) });
    assert_eq!(s, "1969-12-31 23:59");
    assert_eq!(unsafe { bk_img_format_time(0, 1_000_000_000, 0, null_mut(), 0, null_mut()) }, BK_ERR_INVALID);
}

/// Polls the UI's events into the dialog and updates it until its workers are done.
unsafe fn pump(ui: *mut BkUi, d: *mut BkImgFileDialog) -> i32 {
    let mut done = 0;
    let end = Instant::now() + Duration::from_secs(20);
    let mut quiet = 0;
    while Instant::now() < end && quiet < 3 {
        ok(bk_ui_layout(ui));
        let mut e = BkUiEvent::default();
        while bk_ui_poll(ui, &mut e) == 1 {
            if bk_img_file_dialog_handle(d, ui, &e) == 1 {
                done = 1;
            }
        }
        let changed = bk_img_file_dialog_update(d, ui) == 1;
        let busy = bk_img_file_dialog_busy(d, ui) == 1;
        quiet = if changed || busy { 0 } else { quiet + 1 };
        if busy {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    done
}

unsafe fn enter(ui: *mut BkUi) {
    assert!(bk_ui_key(ui, BK_K_RETURN, 1, 0) >= 0);
    assert!(bk_ui_key(ui, BK_K_RETURN, 0, 0) >= 0);
}

#[test]
fn a_save_dialog_through_c() {
    let d = temp("save");
    unsafe {
        let mut ui = null_mut();
        ok(bk_ui_new(1000, 680, &mut ui));
        let o = format!(
            r#"{{"mode": "save", "name": "Untitled", "browser": {{"folder": {}, "watch_ms": 0, "system_places": []}}}}"#,
            json(&d)
        );
        let mut dlg = null_mut();
        ok(bk_img_file_dialog_new(ui, o.as_ptr() as *const c_char, o.len(), null(), null(), &mut dlg));
        ok(bk_img_file_dialog_open(dlg, ui));
        assert_eq!(bk_img_file_dialog_is_open(dlg, ui), 1);
        pump(ui, dlg);
        let mut parts = BkImgFileDialogParts::default();
        ok(bk_img_file_dialog_parts(dlg, &mut parts));
        assert!(parts.name != 0 && parts.options != 0 && parts.browser.table != 0);
        assert_eq!(text(|b, cap, l| bk_img_file_dialog_folder(dlg, b, cap, l)), d.to_str().unwrap());
        // a name with an extension picks the format
        let name = b"drawing.png";
        ok(bk_ui_set_text(ui, parts.name, name.as_ptr() as *const c_char, name.len()));
        enter(ui);
        assert_eq!(pump(ui, dlg), 1);
        let mut n = 0;
        assert_eq!(bk_img_file_dialog_result(dlg, &mut n), BK_IMG_DIALOG_SAVED as i32);
        assert_eq!(n, 1);
        let p = text(|b, cap, l| bk_img_file_dialog_result_path(dlg, 0, b, cap, l));
        assert_eq!(p, d.join("drawing.png").to_str().unwrap());
        assert_eq!(
            text(|b, cap, l| bk_img_file_dialog_result_format(dlg, b, cap, l)),
            r#"{"image": {"format": {"png": {}}}}"#
        );
        // an existing file asks: Yes replaces
        ok(bk_img_file_dialog_open(dlg, ui));
        pump(ui, dlg);
        let name = b"a.png";
        ok(bk_ui_focus(ui, parts.name));
        ok(bk_ui_set_text(ui, parts.name, name.as_ptr() as *const c_char, name.len()));
        enter(ui);
        assert_eq!(pump(ui, dlg), 0);
        let mut q = 0;
        assert_eq!(bk_img_file_dialog_overlay(dlg, 1, &mut q), 1);
        enter(ui); // Yes is the default
        assert_eq!(pump(ui, dlg), 1);
        assert_eq!(bk_img_file_dialog_result(dlg, &mut n), BK_IMG_DIALOG_SAVED as i32);
        assert_eq!(
            text(|b, cap, l| bk_img_file_dialog_result_path(dlg, 0, b, cap, l)),
            d.join("a.png").to_str().unwrap()
        );
        assert_eq!(bk_img_file_dialog_overlay(dlg, 1, &mut q), 0);
        // the state as text, the choice, going about
        let st = text(|b, cap, l| bk_img_file_dialog_state(dlg, ui, b, cap, l));
        assert!(st.contains("\"folder\""), "{st}");
        let mut i = 9;
        ok(bk_img_file_dialog_choice(dlg, &mut i));
        assert!(i > 0);
        ok(bk_img_file_dialog_set_choice(dlg, ui, 0));
        let sub = b"sub";
        ok(bk_img_file_dialog_go(dlg, ui, sub.as_ptr() as *const c_char, sub.len()));
        assert_eq!(text(|b, cap, l| bk_img_file_dialog_folder(dlg, b, cap, l)), d.join("sub").to_str().unwrap());
        ok(bk_img_file_dialog_set_state(dlg, ui, st.as_ptr() as *const c_char, st.len()));
        assert_eq!(text(|b, cap, l| bk_img_file_dialog_folder(dlg, b, cap, l)), d.to_str().unwrap());
        assert!(text(|b, cap, l| bk_img_file_dialog_user_places(dlg, b, cap, l)).contains("recent"));
        // the wrong BkUi, bad handles, bad text
        let mut other = null_mut();
        ok(bk_ui_new(10, 10, &mut other));
        assert_eq!(bk_img_file_dialog_open(dlg, other), BK_ERR_INVALID);
        assert_eq!(bk_img_file_dialog_set_choice(dlg, ui, 99), BK_ERR_INVALID);
        let bad = b"{\"mode\": \"edit\"}";
        let mut d2 = null_mut();
        assert!(bk_img_file_dialog_new(ui, bad.as_ptr() as *const c_char, bad.len(), null(), null(), &mut d2) < 0);
        ok(bk_img_file_dialog_free(dlg));
        assert_eq!(bk_img_file_dialog_open(dlg, ui), BK_ERR_HANDLE);
        ok(bk_ui_free(other));
        ok(bk_ui_free(ui));
    }
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn the_browser_panel_through_c_shares_a_thumbnailer() {
    let d = temp("panel");
    unsafe {
        let mut ui = null_mut();
        ok(bk_ui_new(1000, 680, &mut ui));
        let mut t = null_mut();
        let to = br#"{"threads": 1, "disk": ""}"#;
        ok(bk_img_thumbnailer_new(to.as_ptr() as *const c_char, to.len(), &mut t));
        let o = format!(r#"{{"folder": {}, "view": "grid", "watch_ms": 0, "system_places": []}}"#, json(&d));
        let mut b = null_mut();
        ok(bk_img_browser_new(ui, BK_UI_ROOT, o.as_ptr() as *const c_char, o.len(), t, null(), &mut b));
        // the thumbnailer handle can go: the panel keeps its share
        ok(bk_img_thumbnailer_free(t));
        let mut parts = BkImgBrowserParts::default();
        ok(bk_img_browser_parts(b, &mut parts));
        assert!(parts.grid != 0);
        let end = Instant::now() + Duration::from_secs(20);
        let mut quiet = 0;
        while Instant::now() < end && quiet < 3 {
            ok(bk_ui_layout(ui));
            let mut e = BkUiEvent::default();
            while bk_ui_poll(ui, &mut e) == 1 {
                bk_img_browser_handle(b, ui, &e);
            }
            let busy = bk_img_browser_update(b, ui) == 1 || bk_img_browser_busy(b, ui) == 1;
            quiet = if busy { 0 } else { quiet + 1 };
            std::thread::sleep(Duration::from_millis(5));
        }
        // Home selects the folder (folders first), Enter goes in: SELECTED, then FOLDER_CHANGED with its path
        ok(bk_ui_focus(ui, parts.grid));
        let mut seen = Vec::new();
        for k in [BK_K_HOME, BK_K_RETURN] {
            assert!(bk_ui_key(ui, k, 1, 0) >= 0);
            assert!(bk_ui_key(ui, k, 0, 0) >= 0);
            let mut e = BkUiEvent::default();
            while bk_ui_poll(ui, &mut e) == 1 {
                let k = bk_img_browser_handle(b, ui, &e);
                if k > 0 {
                    let mut count = 0;
                    ok(bk_img_browser_event_path(b, 0, &mut count, null_mut(), 0, null_mut()));
                    let p = text(|buf, cap, l| bk_img_browser_event_path(b, 0, null_mut(), buf, cap, l));
                    seen.push((k as u32, count, p));
                }
            }
        }
        let sub = d.join("sub").to_str().unwrap().to_string();
        assert_eq!(seen, [(BK_IMG_BROWSER_SELECTED, 1, sub.clone()), (BK_IMG_BROWSER_FOLDER_CHANGED, 1, sub)]);
        assert_eq!(text(|buf, cap, l| bk_img_browser_folder(b, buf, cap, l)), d.join("sub").to_str().unwrap());
        let st = text(|buf, cap, l| bk_img_browser_state(b, ui, buf, cap, l));
        assert!(st.contains("grid"), "{st}");
        // all the folder's rows dragged out (0.36): one event with their paths
        ok(bk_ui_layout(ui));
        let e = BkUiEvent { widget: parts.grid, kind: BK_UI_EVENT_DRAG_OUT, ..Default::default() };
        assert_eq!(bk_img_browser_handle(b, ui, &e), 0, "nothing is selected here");
        ok(bk_img_browser_ask_name(b, ui, 0));
        let up = b"..";
        ok(bk_img_browser_go(b, ui, up.as_ptr() as *const c_char, up.len()));
        assert_eq!(text(|buf, cap, l| bk_img_browser_folder(b, buf, cap, l)), d.to_str().unwrap());
        ok(bk_ui_layout(ui));
        let mut keys = [0u64; 2];
        for (i, k) in keys.iter_mut().enumerate() {
            assert_eq!(bk_ui_view_row_at(ui, parts.grid, i, k), 1);
        }
        ok(bk_ui_set_selection(ui, parts.grid, keys.as_ptr(), keys.len()));
        assert_eq!(bk_img_browser_handle(b, ui, &e), BK_IMG_BROWSER_DRAG_OUT as i32);
        let mut count = 0;
        ok(bk_img_browser_event_path(b, 0, &mut count, null_mut(), 0, null_mut()));
        assert_eq!(count, 2);
        let p = text(|buf, cap, l| bk_img_browser_event_path(b, 0, null_mut(), buf, cap, l));
        assert_eq!(p, d.join("sub").to_str().unwrap());
        ok(bk_img_browser_free(b));
        assert_eq!(bk_img_browser_update(b, ui), BK_ERR_HANDLE);
        ok(bk_ui_free(ui));
    }
    std::fs::remove_dir_all(&d).unwrap();
}
