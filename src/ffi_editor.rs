//! The editor app from C (0.34 5b1): `bk_editor_run` (a window; the `window` feature) and `bk_editor_run_script`
//! (no window); the history's state and the layer merges and groups of 5a3 on a document handle.

use crate::editor::{AppOptions, ScriptOptions};
use crate::ffi_collide::out;
use crate::ffi_imaging::{bad, ierr, input, irun, opt_text};
use crate::ffi_imaging_doc::{with_hist, BkImgDoc};
use crate::imaging::doc::LayerId;
use crate::ui::Platform;
use crate::BK_OK;
use std::os::raw::c_char;
use std::path::PathBuf;

/// `BkEditorOptions.platform`: the platform the library was built for (Cmd shortcuts on the Mac, Ctrl elsewhere).
pub const BK_EDITOR_PLATFORM_NATIVE: u32 = 0;
/// `BkEditorOptions.platform`: the Mac's conventions.
pub const BK_EDITOR_PLATFORM_MAC: u32 = 1;
/// `BkEditorOptions.platform`: the conventions of the other systems.
pub const BK_EDITOR_PLATFORM_OTHER: u32 = 2;

/// How the editor app starts (`bk_editor_options_defaults` fills it).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkEditorOptions {
    /// The settings folder (UTF-8, `settings_len` bytes; null with 0: none, nothing is written; for scripts, a
    /// `settings` folder inside the output folder).
    pub settings: *const c_char,
    /// See `settings`.
    pub settings_len: usize,
    /// Threads for the tools, views and files (0: one per core).
    pub threads: u32,
    /// `BK_EDITOR_PLATFORM_*`.
    pub platform: u32,
    /// Scripts: the window's size in physical pixels (default 1280 x 800) and its scale (default 1).
    pub width: u32,
    /// See `width`.
    pub height: u32,
    /// See `width`.
    pub scale: f32,
    /// Scripts: the output folder (UTF-8, `out_len` bytes; made if missing): screenshots, files answered to file
    /// dialogs and the settings folder go there.
    pub out: *const c_char,
    /// See `out`.
    pub out_len: usize,
    /// Scripts: the folder `open` paths are relative to (null with 0: the current folder).
    pub base: *const c_char,
    /// See `base`.
    pub base_len: usize,
}

/// What `bk_editor_run_script` did.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BkEditorReport {
    /// The script's lines run (comments and blank lines not counted).
    pub lines: usize,
    /// The screenshots written.
    pub screenshots: usize,
    /// 1 when the app finished quitting, else 0.
    pub quit: i32,
}

/// Fills `o` with the defaults: no settings folder, threads 0, the native platform, 1280 x 800 at scale 1.
#[no_mangle]
pub unsafe extern "C" fn bk_editor_options_defaults(o: *mut BkEditorOptions) -> i32 {
    irun(|| {
        *out(o, "the options")? = BkEditorOptions {
            settings: std::ptr::null(),
            settings_len: 0,
            threads: 0,
            platform: BK_EDITOR_PLATFORM_NATIVE,
            width: 1280,
            height: 800,
            scale: 1.0,
            out: std::ptr::null(),
            out_len: 0,
            base: std::ptr::null(),
            base_len: 0,
        };
        Ok(BK_OK)
    })
}

fn app_options(o: *const BkEditorOptions) -> Result<AppOptions, i32> {
    let mut a = AppOptions::default();
    // SAFETY: the caller promises a valid options struct or null.
    let Some(o) = (unsafe { o.as_ref() }) else { return Ok(a) };
    a.settings = opt_text(o.settings, o.settings_len, "settings folder")?.map(PathBuf::from);
    a.threads = o.threads as usize;
    a.platform = match o.platform {
        BK_EDITOR_PLATFORM_NATIVE => Platform::native(),
        BK_EDITOR_PLATFORM_MAC => Platform::Mac,
        BK_EDITOR_PLATFORM_OTHER => Platform::Other,
        p => return Err(bad(format!("unknown platform {p} (BK_EDITOR_PLATFORM_*)"))),
    };
    if !(1..=16384).contains(&o.width) || !(1..=16384).contains(&o.height) {
        return Err(bad("the window is 1 to 16384 pixels each way"));
    }
    if !(o.scale.is_finite() && (0.25..=16.0).contains(&o.scale)) {
        return Err(bad("the scale is 0.25 to 16"));
    }
    (a.width, a.height, a.scale) = (o.width, o.height, o.scale);
    Ok(a)
}

/// Runs an app script (`len` bytes of UTF-8; see the editor guide: `brightkiln editor script 1`, then lines naming
/// commands, keys, pointer events on named widgets or canvas points, typed text, dialog answers and screenshots)
/// with no window, as `opts` says (its `out` folder must be given). `report` may be null. An error names the line.
#[no_mangle]
pub unsafe extern "C" fn bk_editor_run_script(
    script: *const c_char,
    len: usize,
    opts: *const BkEditorOptions,
    report: *mut BkEditorReport,
) -> i32 {
    irun(|| {
        let text = std::str::from_utf8(input(script as *const u8, len, "script")?)
            .map_err(|_| bad("the script is not UTF-8"))?;
        // SAFETY: the caller promises a valid options struct or null.
        let o = unsafe { opts.as_ref() }.ok_or_else(|| bad("a script needs its options (the output folder)"))?;
        let out_dir = opt_text(o.out, o.out_len, "output folder")?.ok_or_else(|| bad("the output folder is empty"))?;
        let base = opt_text(o.base, o.base_len, "base folder")?.map(PathBuf::from).unwrap_or_default();
        let app = app_options(opts)?;
        let o = ScriptOptions { app, out: PathBuf::from(out_dir), base, ..Default::default() };
        let r = crate::editor::run_script(text, &o).map_err(ierr)?;
        if !report.is_null() {
            *report = BkEditorReport { lines: r.lines, screenshots: r.screenshots.len(), quit: i32::from(r.quit) };
        }
        Ok(BK_OK)
    })
}

/// Opens the editor in a window (the `window` feature; `BK_ERR_UNSUPPORTED` without it) and runs it until it quits,
/// then writes its settings into the options' settings folder; `paths` (`n` UTF-8 paths, each `lens[i]` bytes) are
/// opened at start. The window opens at the size the settings remember. Must be called on the main thread.
#[no_mangle]
pub unsafe extern "C" fn bk_editor_run(
    opts: *const BkEditorOptions,
    paths: *const *const c_char,
    lens: *const usize,
    n: usize,
) -> i32 {
    irun(|| {
        let app = app_options(opts)?;
        let mut open = Vec::with_capacity(n.min(1024));
        if n > 0 {
            let ps = input(paths as *const u8, n * std::mem::size_of::<*const c_char>(), "paths")?;
            let ls = input(lens as *const u8, n * std::mem::size_of::<usize>(), "lengths")?;
            for i in 0..n {
                let p = ps.as_ptr() as *const *const c_char;
                let l = ls.as_ptr() as *const usize;
                // SAFETY: both arrays hold `n` items (checked as bytes above).
                let (p, l) = unsafe { (*p.add(i), *l.add(i)) };
                let s = opt_text(p, l, "path")?.ok_or_else(|| bad("a path is empty"))?;
                open.push(PathBuf::from(s));
            }
        }
        run_window(app, &open)
    })
}

#[cfg(feature = "window")]
fn run_window(app: AppOptions, open: &[PathBuf]) -> Result<i32, i32> {
    crate::editor::run(app, open).map_err(ierr)?;
    Ok(BK_OK)
}

#[cfg(not(feature = "window"))]
fn run_window(_app: AppOptions, _open: &[PathBuf]) -> Result<i32, i32> {
    Err(crate::ffi_collide::fail(crate::BK_ERR_UNSUPPORTED, "this build of brightkiln has no window support"))
}

// ------------------------------------------------------------------ the history's state, merges and groups (5a3)

/// The history's state to `*state` (0.34 5a2): a number that changes with every change to the document (and with
/// undo and redo), equal again when the document is back where it was; an app compares it with the one it saved
/// at to know whether the document is unsaved.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_state(doc: *mut BkImgDoc, state: *mut u64) -> i32 {
    with_hist(doc, |h| {
        *out(state, "the state")? = h.state();
        Ok(BK_OK)
    })
}

/// `n` layer ids.
fn ids_in(ids: *const u64, n: usize) -> Result<Vec<LayerId>, i32> {
    let b = input(ids as *const u8, n.checked_mul(8).ok_or_else(|| bad("too many ids"))?, "ids")?;
    Ok(b.as_chunks::<8>().0.iter().map(|c| LayerId::from_u64(u64::from_ne_bytes(*c))).collect())
}

/// Merges the `n` layers `ids` into one pixel layer named `name` (UTF-8, `len` bytes) at the topmost's place:
/// what they draw by themselves over transparency, trimmed (see the editor guide). A step `"merge layers"`; the
/// new layer's id to `*made` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_merge(
    doc: *mut BkImgDoc,
    ids: *const u64,
    n: usize,
    name: *const c_char,
    len: usize,
    made: *mut u64,
) -> i32 {
    with_hist(doc, |h| {
        let ids = ids_in(ids, n)?;
        let name = opt_text(name, len, "name")?.unwrap_or("");
        let id = h.merge(&ids, name).map_err(ierr)?;
        put(made, id.get());
        Ok(BK_OK)
    })
}

/// Merges a layer with the one below it in its stack, named after the lower one (a step `"merge layers"`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_merge_down(doc: *mut BkImgDoc, id: u64, made: *mut u64) -> i32 {
    with_hist(doc, |h| {
        let m = h.merge_down(LayerId::from_u64(id)).map_err(ierr)?;
        put(made, m.get());
        Ok(BK_OK)
    })
}

/// Merges the visible layers of the document's own stack (a step `"merge layers"`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_merge_visible(doc: *mut BkImgDoc, made: *mut u64) -> i32 {
    with_hist(doc, |h| {
        let m = h.merge_visible().map_err(ierr)?;
        put(made, m.get());
        Ok(BK_OK)
    })
}

/// Removes the hidden layers of the document's own stack and merges the rest into one named "Background" (a step
/// `"flatten"`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_flatten_layers(doc: *mut BkImgDoc, made: *mut u64) -> i32 {
    with_hist(doc, |h| {
        let m = h.flatten().map_err(ierr)?;
        put(made, m.get());
        Ok(BK_OK)
    })
}

/// Puts the `n` layers `ids` into a new group named `name`, passing through, at the topmost's place (a step
/// `"group layers"`); the group's id to `*made` (may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_group_layers(
    doc: *mut BkImgDoc,
    ids: *const u64,
    n: usize,
    name: *const c_char,
    len: usize,
    made: *mut u64,
) -> i32 {
    with_hist(doc, |h| {
        let ids = ids_in(ids, n)?;
        let name = opt_text(name, len, "name")?.unwrap_or("");
        let g = h.group_layers(&ids, name).map_err(ierr)?;
        put(made, g.get());
        Ok(BK_OK)
    })
}

/// Takes a group's layers out into its place and removes it (a step `"ungroup"`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_ungroup(doc: *mut BkImgDoc, id: u64) -> i32 {
    with_hist(doc, |h| {
        h.ungroup(LayerId::from_u64(id)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

fn put(p: *mut u64, v: u64) {
    if !p.is_null() {
        // SAFETY: the caller promises a writable u64 when not null.
        unsafe { *p = v };
    }
}
