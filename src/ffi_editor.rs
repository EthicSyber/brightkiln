//! The editor app from C (0.34): `bk_editor_run` (a window; the `window` feature) and `bk_editor_run_script`
//! (no window); the history's state and the layer merges and groups of 5a3 on a document handle.

use crate::editor::{AppOptions, ScriptOptions};
use crate::ffi_collide::out;
use crate::ffi_imaging::{bad, ierr, input, irun, named_path, opt_path, opt_text};
use crate::ffi_imaging_doc::{with_hist, BkImgDoc};
use crate::ffi_platform::{offset_of, BK_UTC_LOCAL};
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

/// How the editor app starts (`bk_editor_options_defaults` fills it, `struct_size` included: start from it and
/// change what you need). `struct_size` lets later versions add fields at the end: the library reads the fields
/// that fit in it, and gives the newer ones their defaults.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkEditorOptions {
    /// `sizeof(BkEditorOptions)` as the caller's header has it (`bk_editor_options_defaults` sets it).
    pub struct_size: usize,
    /// The settings folder (`settings_len` bytes, the system's; null with 0: none, nothing is written; for scripts, a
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
    /// Scripts: the output folder (`out_len` bytes, the system's; made if missing): screenshots, files answered to file
    /// dialogs and the settings folder go there.
    pub out: *const c_char,
    /// See `out`.
    pub out_len: usize,
    /// Scripts: the folder `open` paths are relative to (null with 0: the current folder).
    pub base: *const c_char,
    /// See `base`.
    pub base_len: usize,
    /// A folder the file dialogs keep to and start in (`files_root_len` bytes, the system's; null with 0: anywhere).
    pub files_root: *const c_char,
    /// See `files_root`.
    pub files_root_len: usize,
    /// The thumbnails' disk cache folder (`thumbnail_cache_len` bytes, the system's; null with 0: in memory only).
    pub thumbnail_cache: *const c_char,
    /// See `thumbnail_cache`.
    pub thumbnail_cache_len: usize,
    /// The offset from UTC of the dialogs' dates in seconds, within 26 hours, or `BK_UTC_LOCAL` (the default): the
    /// system's time zone, and UTC for `bk_editor_run_script`, so that a script draws the same everywhere.
    pub utc_offset: i32,
    /// The places the file dialogs show, as `places_len` bytes of the JSON `bk_img_places` gives (an array of
    /// `name`, `path` and `kind`); null with 0: the system's.
    pub places: *const c_char,
    /// See `places`.
    pub places_len: usize,
}

/// The size of the first `BkEditorOptions` with `struct_size` (0.36): smaller sizes are refused.
const OPTIONS_SIZE_0_36: usize = std::mem::size_of::<BkEditorOptions>();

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

/// Fills `o` with the defaults: `struct_size` set, no settings folder, threads 0, the native platform, 1280 x 800 at
/// scale 1, no files root, no thumbnail cache, `BK_UTC_LOCAL`, the system's places.
#[no_mangle]
pub unsafe extern "C" fn bk_editor_options_defaults(o: *mut BkEditorOptions) -> i32 {
    irun(|| {
        *out(o, "the options")? = BkEditorOptions {
            struct_size: std::mem::size_of::<BkEditorOptions>(),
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
            files_root: std::ptr::null(),
            files_root_len: 0,
            thumbnail_cache: std::ptr::null(),
            thumbnail_cache_len: 0,
            utc_offset: BK_UTC_LOCAL,
            places: std::ptr::null(),
            places_len: 0,
        };
        Ok(BK_OK)
    })
}

/// The caller's options, checked for their size: `Ok(None)` for null.
fn options_ref<'a>(o: *const BkEditorOptions) -> Result<Option<&'a BkEditorOptions>, i32> {
    // SAFETY: the caller promises a valid options struct or null.
    let Some(o) = (unsafe { o.as_ref() }) else { return Ok(None) };
    let have = std::mem::size_of::<BkEditorOptions>();
    if o.struct_size < OPTIONS_SIZE_0_36 || o.struct_size > have {
        return Err(bad(format!(
            "BkEditorOptions.struct_size is {} (this library reads {OPTIONS_SIZE_0_36} to {have}): fill the options \
             with bk_editor_options_defaults first",
            o.struct_size
        )));
    }
    Ok(Some(o))
}

fn app_options(o: *const BkEditorOptions) -> Result<AppOptions, i32> {
    let mut a = AppOptions::default();
    let Some(o) = options_ref(o)? else { return Ok(a) };
    a.settings = opt_path(o.settings, o.settings_len, "settings folder")?;
    a.files_root = opt_path(o.files_root, o.files_root_len, "files root")?;
    a.thumbnail_cache = opt_path(o.thumbnail_cache, o.thumbnail_cache_len, "thumbnail cache folder")?;
    a.utc_offset = offset_of(o.utc_offset)?;
    if let Some(t) = opt_text(o.places, o.places_len, "places")? {
        a.system_places = Some(crate::imaging::browse::places_from_text(t).map_err(|e| bad(e.to_string()))?);
    }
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
        let o = options_ref(opts)?.ok_or_else(|| bad("a script needs its options (the output folder)"))?;
        let out_dir = named_path(o.out, o.out_len, "output folder")?;
        let base = opt_path(o.base, o.base_len, "base folder")?.unwrap_or_default();
        let app = app_options(opts)?;
        let o = ScriptOptions { app, out: out_dir, base, ..Default::default() };
        let r = crate::editor::run_script(text, &o).map_err(ierr)?;
        if !report.is_null() {
            *report = BkEditorReport { lines: r.lines, screenshots: r.screenshots.len(), quit: i32::from(r.quit) };
        }
        Ok(BK_OK)
    })
}

/// Opens the editor in a window (the `window` feature; `BK_ERR_UNSUPPORTED` without it) and runs it until it quits,
/// then writes its settings into the options' settings folder; `paths` (`n` paths, each `lens[i]` bytes) are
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
            let bytes = n.checked_mul(std::mem::size_of::<usize>()).ok_or_else(|| bad("too many paths"))?;
            let ps = input(paths as *const u8, bytes, "paths")?;
            let ls = input(lens as *const u8, bytes, "lengths")?;
            for i in 0..n {
                let p = ps.as_ptr() as *const *const c_char;
                let l = ls.as_ptr() as *const usize;
                // SAFETY: both arrays hold `n` items (checked as bytes above).
                let (p, l) = unsafe { (*p.add(i), *l.add(i)) };
                open.push(named_path(p, l, "path")?);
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

/// The history's state to `*state` (0.34): a number that changes with every change to the document (and with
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
