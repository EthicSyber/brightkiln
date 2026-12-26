#![no_main]
//! The image browser through the C API (0.34). The input's first byte picks how the rest is used:
//! - as option text for `bk_img_folder_open`, `bk_img_thumbnailer_new`, `bk_img_file_dialog_new` and
//!   `bk_img_browser_new` (refused cleanly exactly when Rust's `from_text` refuses it; empty text is the defaults);
//! - as a file's bytes: `bk_img_file_info` and `bk_img_thumbnail` agree with Rust's on success and failure;
//! - as a script of calls on a dialog and a panel over a small folder (keys, typed text, clicks, going about, state
//!   text, choices, events from the UI given back), with stale handles and the wrong `BkUi` refused. Every handle is
//!   freed. Both browsers keep to the fuzzing folder (`root`): it is checked after every step.
use brightkiln::imaging::browse::{
    self, BrowserOptions, FileDialogOptions, Filter, ListOptions, Listing, ThumbOptions, ThumbnailerOptions, Watcher,
};
use brightkiln::imaging::doc::SaveFormat;
use brightkiln::keys::*;
use brightkiln::*;
use libfuzzer_sys::fuzz_target;
use std::os::raw::c_char;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

fn dir() -> &'static PathBuf {
    static D: OnceLock<PathBuf> = OnceLock::new();
    D.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("bk_fuzz_browse_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        fixtures(&d);
        std::fs::canonicalize(&d).unwrap()
    })
}

unsafe fn options(text: &[u8]) {
    // empty text is the defaults (as everywhere in the C API), not text to read
    let Ok(t) = std::str::from_utf8(text) else { return };
    if t.is_empty() {
        return;
    }
    let p = dir().to_str().unwrap().as_bytes();
    let tp = t.as_ptr() as *const c_char;

    let mut f = null_mut();
    let rc = bk_img_folder_open(p.as_ptr() as *const c_char, p.len(), tp, t.len(), 0, &mut f);
    assert_eq!(rc == BK_OK, ListOptions::from_text(t).is_ok(), "{t}");
    if rc == BK_OK {
        assert_eq!(bk_img_folder_free(f), BK_OK);
    }

    let want = ThumbnailerOptions::from_text(t);
    // a disk cache would write: only the text is checked unless it has none
    if want.as_ref().is_ok_and(|o| o.disk.is_none()) {
        let mut h = null_mut();
        let rc = bk_img_thumbnailer_new(tp, t.len(), &mut h);
        if rc == BK_OK {
            assert_eq!(bk_img_thumbnailer_free(h), BK_OK);
        }
    }

    // a small document saved in the format the text gives, or refused as Rust refuses the text
    let mut doc = null_mut();
    assert_eq!(bk_img_doc_new(3, 2, BK_IMG_DEPTH_U8, &mut doc), BK_OK);
    let to = std::env::temp_dir().join(format!("bk_fuzz_save_as_{}.png", std::process::id()));
    let to = to.to_str().expect("a plain path");
    let rc = bk_img_doc_save_as(doc, to.as_ptr() as *const c_char, to.len(), tp, t.len(), null());
    if t.is_empty() {
        assert_eq!(rc, BK_OK);
    } else if SaveFormat::from_text(t).is_err() {
        assert!(rc < 0, "{t}");
    }
    let _ = std::fs::remove_file(to);
    assert_eq!(bk_img_doc_free(doc), BK_OK);

    let mut ui = null_mut();
    assert_eq!(bk_ui_new(400, 300, &mut ui), BK_OK);
    let mut d = null_mut();
    let rc = bk_img_file_dialog_new(ui, tp, t.len(), null(), null(), &mut d);
    if FileDialogOptions::from_text(t).is_err() {
        assert!(rc < 0);
    }
    if rc == BK_OK {
        assert_eq!(bk_img_file_dialog_free(d), BK_OK);
    }
    let mut b = null_mut();
    let rc = bk_img_browser_new(ui, BK_UI_ROOT, tp, t.len(), null(), null(), &mut b);
    if BrowserOptions::from_text(t).is_err() {
        assert!(rc < 0);
    }
    if rc == BK_OK {
        assert_eq!(bk_img_browser_free(b), BK_OK);
    }
    assert_eq!(bk_ui_free(ui), BK_OK);
}

unsafe fn file(data: &[u8]) {
    let p = std::env::temp_dir().join(format!("bk_fuzz_browse_file_{}.png", std::process::id()));
    std::fs::write(&p, data).unwrap();
    let b = p.to_str().unwrap().as_bytes();
    let mut info = BkImgFileInfo::default();
    let rc = bk_img_file_info(b.as_ptr() as *const c_char, b.len(), &mut info);
    let want = browse::file_info(&p, &Default::default());
    assert_eq!(rc == BK_OK, want.is_ok());
    if let Ok(w) = want {
        assert_eq!((info.width, info.height), w.size());
    }
    let mut r = null_mut();
    let mut ti = BkImgThumbInfo::default();
    let rc = bk_img_thumbnail(b.as_ptr() as *const c_char, b.len(), 64, null(), 0, &mut r, &mut ti);
    let want = browse::thumbnail(&p, 64, &ThumbOptions::default());
    assert_eq!(rc == BK_OK, want.is_ok());
    if rc == BK_OK {
        let (mut w, mut h) = (0, 0);
        assert_eq!(bk_img_raster_info(r, &mut w, &mut h, null_mut()), BK_OK);
        let want = want.unwrap();
        assert_eq!((w, h), (want.raster.width(), want.raster.height()));
        assert_eq!(bk_img_raster_free(r), BK_OK);
    }
    let _ = std::fs::remove_file(&p);
}

const KEYS: [i32; 14] = [
    BK_K_RETURN,
    BK_K_ESCAPE,
    BK_K_TAB,
    BK_K_BACKSPACE,
    BK_K_UP,
    BK_K_DOWN,
    BK_K_LEFT,
    BK_K_RIGHT,
    BK_K_HOME,
    BK_K_END,
    BK_K_F2,
    BK_K_F5,
    BK_K_L,
    BK_K_H,
];

unsafe fn drain(ui: *mut BkUi, d: *mut BkImgFileDialog, b: *mut BkImgBrowser) {
    assert_eq!(bk_ui_layout(ui), BK_OK);
    let mut e = BkUiEvent::default();
    let mut n = 0;
    while bk_ui_poll(ui, &mut e) == 1 && n < 4096 {
        n += 1;
        assert!(bk_img_file_dialog_handle(d, ui, &e) >= 0);
        let did = bk_img_browser_handle(b, ui, &e);
        assert!(did >= 0);
        // files dragged out (0.36) are the root's own, whichever way they come
        let mut n = 0;
        if did == BK_IMG_BROWSER_DRAG_OUT as i32 {
            assert_eq!(bk_img_browser_event_path(b, 0, &mut n, null_mut(), 0, null_mut()), BK_OK);
            assert!(n > 0, "a drag of nothing");
            dragged(n, |i, buf, cap, len| bk_img_browser_event_path(b, i, null_mut(), buf, cap, len));
        }
        assert_eq!(bk_img_file_dialog_take_drag(d, ui, &mut n), BK_OK);
        dragged(n, |i, buf, cap, len| bk_img_file_dialog_drag_path(d, i, buf, cap, len));
        assert!(bk_img_file_dialog_drag_path(d, n, null_mut(), 0, null_mut()) < 0);
    }
    assert!(bk_img_file_dialog_update(d, ui) >= 0);
    assert!(bk_img_browser_update(b, ui) >= 0);
}

/// The dialog and the panel never leave the fuzzing folder: both are made with it as their `root`, so `..`,
/// Backspace, the path bar and the crumbs stop there, and the folders they make and rename are inside it. A fuzzer
/// must never touch anything outside its own folder.
unsafe fn inside(d: *mut BkImgFileDialog, b: *mut BkImgBrowser) {
    let mut buf = vec![0u8; 4096];
    let mut len = 0;
    assert_eq!(bk_img_file_dialog_folder(d, buf.as_mut_ptr(), buf.len(), &mut len), BK_OK);
    kept(&buf[..len.min(buf.len())]);
    assert_eq!(bk_img_browser_folder(b, buf.as_mut_ptr(), buf.len(), &mut len), BK_OK);
    kept(&buf[..len.min(buf.len())]);
}

unsafe fn dragged(n: usize, path: impl Fn(usize, *mut u8, usize, *mut usize) -> i32) {
    let mut buf = vec![0u8; 4096];
    for i in 0..n {
        let mut len = 0;
        assert_eq!(path(i, buf.as_mut_ptr(), buf.len(), &mut len), BK_OK);
        kept(&buf[..len.min(buf.len())]);
    }
}

fn kept(folder: &[u8]) {
    let f = std::path::Path::new(std::str::from_utf8(folder).unwrap());
    let f = std::fs::canonicalize(f).unwrap_or_else(|_| f.to_path_buf());
    assert!(f.starts_with(dir()), "the browser left its root: {}", f.display());
}

/// What the fuzzing folder holds: `sub`, tiny pictures written by the library itself and a text file (each written
/// again when an input renamed it away).
fn fixtures(d: &std::path::Path) {
    std::fs::create_dir_all(d.join("sub")).unwrap();
    for (n, w, h) in [("a.png", 3u32, 2u32), ("b.qoi", 2, 5)] {
        if !d.join(n).is_file() {
            let mut r = imaging::Raster::new(w, h, imaging::PixelFormat::RGBA8).unwrap();
            r.fill([0.2, 0.5, 0.9, 1.0]);
            imaging::save(d.join(n), &r, &Default::default(), &imaging::EncodeOptions::for_path(n).unwrap()).unwrap();
        }
    }
    if !d.join("notes.txt").is_file() {
        std::fs::write(d.join("notes.txt"), b"text").unwrap();
    }
}

/// Takes away what earlier inputs made in the fuzzing folder (new folders, renamed entries), keeping the pictures,
/// the text file and `sub`, so the folder does not grow over a long run.
fn fresh() {
    let keep = ["a.png", "b.qoi", "notes.txt", "sub"];
    for e in std::fs::read_dir(dir()).into_iter().flatten().flatten() {
        let p = e.path();
        if keep.iter().any(|k| e.file_name() == *k) {
            continue;
        }
        let _ = if p.is_dir() && !p.is_symlink() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
    }
    for e in std::fs::read_dir(dir().join("sub")).into_iter().flatten().flatten() {
        let _ = std::fs::remove_dir_all(e.path()).or_else(|_| std::fs::remove_file(e.path()));
    }
    fixtures(dir());
}

/// The names a listing holds.
fn names(l: &Listing) -> Vec<std::ffi::OsString> {
    let mut n: Vec<_> = l.entries().iter().map(|e| e.name.clone()).collect();
    n.sort();
    n
}

unsafe fn script(data: &[u8]) {
    fresh();
    let root = dir().to_str().unwrap();
    // some inputs watch the folder through the system: its changes are told and found (0.36)
    let watched = data.first().is_some_and(|b| b & 0x0e == 0x0e).then(|| {
        let mut w = null_mut();
        let rc = bk_folder_watch_new(root.as_ptr() as *const c_char, root.len(), &mut w);
        assert!(rc == BK_OK || rc == BK_ERR_IO, "a system out of watches is a refusal");
        let all = ListOptions { filter: Filter::All, ..ListOptions::default() };
        let list = Listing::read(dir(), &all).unwrap();
        let watcher = Watcher::new(&list, Duration::from_secs(2));
        (w, list, watcher)
    });
    let mut ui = null_mut();
    assert_eq!(bk_ui_new(900, 600, &mut ui), BK_OK);
    let save = data.first().is_some_and(|b| b & 1 == 1);
    let o = format!(
        r#"{{"mode": "{}", "browser": {{"folder": "{root}", "root": "{root}", "watch_ms": 0, "system_places": []}}}}"#,
        if save { "save" } else { "open" }
    );
    let mut d = null_mut();
    assert_eq!(bk_img_file_dialog_new(ui, o.as_ptr() as *const c_char, o.len(), null(), null(), &mut d), BK_OK);
    let bo = format!(r#"{{"folder": "{root}", "root": "{root}", "watch_ms": 0, "system_places": [], "view": "grid"}}"#);
    let mut panel = 0;
    assert_eq!(bk_ui_add_column(ui, BK_UI_ROOT, &mut panel), BK_OK);
    let mut b = null_mut();
    assert_eq!(bk_img_browser_new(ui, panel, bo.as_ptr() as *const c_char, bo.len(), null(), null(), &mut b), BK_OK);
    assert_eq!(bk_img_file_dialog_open(d, ui), BK_OK);
    let mut buf = [0u8; 256];
    let mut len = 0;
    for c in data.chunks(2).skip(1).take(64) {
        let (op, arg) = (c[0], c.get(1).copied().unwrap_or(0));
        match op % 12 {
            0 | 1 => {
                let k = KEYS[arg as usize % KEYS.len()];
                let mods = (arg as u32 >> 4) & 0b111;
                let _ = bk_ui_key(ui, k, 1, mods);
                let _ = bk_ui_key(ui, k, 0, mods);
            }
            2 => {
                let t = [b'a' + arg % 26, b'.', b'p'];
                assert!(bk_ui_type_text(ui, t.as_ptr() as *const c_char, (arg as usize % 3) + 1) >= 0);
            }
            3 => {
                let (x, y) = (arg as i32 * 4 % 900, arg as i32 * 7 % 600);
                let _ = bk_ui_pointer_button(ui, 1, 1, x, y);
                let _ = bk_ui_pointer_button(ui, 1, 0, x, y);
            }
            4 => {
                let to: &[u8] = [b"sub".as_slice(), b"..", b"missing", b"a.png"][arg as usize % 4];
                let _ = bk_img_file_dialog_go(d, ui, to.as_ptr() as *const c_char, to.len());
                let _ = bk_img_browser_go(b, ui, to.as_ptr() as *const c_char, to.len());
            }
            5 => {
                let rc = bk_img_file_dialog_state(d, ui, buf.as_mut_ptr(), buf.len(), &mut len);
                assert_eq!(rc, BK_OK);
                if len <= buf.len() {
                    // the state given back is taken (its folder may be gone: an error, the rest kept)
                    let _ = bk_img_browser_set_state(b, ui, buf.as_ptr() as *const c_char, len);
                }
            }
            6 => {
                let _ = bk_img_file_dialog_set_choice(d, ui, arg as usize % 8);
                let mut i = 0;
                assert_eq!(bk_img_file_dialog_choice(d, &mut i), BK_OK);
            }
            7 => {
                if bk_img_file_dialog_is_open(d, ui) == 1 {
                    assert_eq!(bk_img_file_dialog_close(d, ui), BK_OK);
                } else {
                    assert_eq!(bk_img_file_dialog_open(d, ui), BK_OK);
                }
            }
            8 => {
                let mut id = 0;
                assert!(bk_img_file_dialog_overlay(d, arg as u32 % 4, &mut id) >= 0);
                assert_eq!(bk_img_file_dialog_overlay(d, 4, &mut id), BK_ERR_INVALID);
            }
            9 => assert_eq!(bk_img_browser_ask_name(b, ui, (arg & 1) as i32), BK_OK),
            10 => {
                let mut n = 0;
                let k = bk_img_file_dialog_result(d, &mut n);
                for i in 0..n {
                    assert_eq!(bk_img_file_dialog_result_path(d, i, buf.as_mut_ptr(), buf.len(), &mut len), BK_OK);
                }
                if k == BK_IMG_DIALOG_SAVED as i32 {
                    assert_eq!(bk_img_file_dialog_result_format(d, buf.as_mut_ptr(), buf.len(), &mut len), BK_OK);
                }
            }
            _ => {
                let _ = bk_ui_pointer_wheel(ui, 0.0, arg as f32 - 128.0, 450, 300);
            }
        }
        drain(ui, d, b);
        inside(d, b);
    }
    if let Some((w, mut list, watcher)) = watched {
        let now = names(&Listing::read(dir(), list.options()).unwrap());
        let start = Instant::now();
        while names(&list) != now {
            assert!(start.elapsed() < Duration::from_secs(30), "the watcher never found {now:?}: {:?}", names(&list));
            std::thread::sleep(Duration::from_millis(2));
            list.apply(&watcher.poll(), |_| None);
        }
        if !w.is_null() {
            assert_eq!(bk_folder_watch_is_live(w), 1);
            assert!(bk_folder_watch_changed(w) >= 0);
            assert_eq!(bk_folder_watch_free(w), BK_OK);
            assert_eq!(bk_folder_watch_wait(w, 0), BK_ERR_HANDLE);
        }
    }
    // the wrong BkUi and freed handles are refused
    let mut other = null_mut();
    assert_eq!(bk_ui_new(10, 10, &mut other), BK_OK);
    assert_eq!(bk_img_file_dialog_update(d, other), BK_ERR_INVALID);
    assert_eq!(bk_img_browser_update(b, other), BK_ERR_INVALID);
    assert_eq!(bk_ui_free(other), BK_OK);
    assert_eq!(bk_img_file_dialog_free(d), BK_OK);
    assert_eq!(bk_img_browser_free(b), BK_OK);
    assert_eq!(bk_img_file_dialog_open(d, ui), BK_ERR_HANDLE);
    assert_eq!(bk_img_browser_update(b, ui), BK_ERR_HANDLE);
    assert_eq!(bk_ui_free(ui), BK_OK);
}

fuzz_target!(|data: &[u8]| {
    let Some((&first, rest)) = data.split_first() else { return };
    unsafe {
        match first % 3 {
            0 => options(rest),
            1 => file(rest),
            _ => script(rest),
        }
    }
});
