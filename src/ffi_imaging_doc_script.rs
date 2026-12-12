//! The C API for session scripts (`bk_img_script_*`, recording with `bk_img_doc_record_*`): a document's changes
//! recorded as a script, written as text (`brightkiln_session`) and played back onto a document.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{lock, out, put, yes};
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_imaging::{bad, ctl, free_keep, irun, opt_path, opt_text, path_arg, terr, BkImgControl};
use crate::ffi_imaging_doc::{new_doc, with_hist, BkImgDoc};
use crate::imaging::batch::LoadOptions;
use crate::imaging::doc::{PlayOptions, Script, ScriptSaveOptions};
use crate::imaging::Depth;
use crate::BK_OK;
use std::os::raw::c_char;
use std::sync::Mutex;

/// A recorded session. Free with `bk_img_script_free`.
#[allow(dead_code)]
pub struct BkImgScript {
    _private: [u8; 0],
}

static SCRIPTS: Mutex<Option<Table<Script>>> = Mutex::new(None);

fn script(h: *const BkImgScript) -> Result<Script, i32> {
    let s = find(&SCRIPTS, h as usize, "script")?;
    let v = lock(&s).clone();
    Ok(v)
}

fn new_script(s: Script, o: *mut *mut BkImgScript) -> Result<i32, i32> {
    *out(o, "the new script")? = add(&SCRIPTS, s) as *mut BkImgScript;
    Ok(BK_OK)
}

/// Starts recording the document's changes as a script (until `bk_img_doc_record_take`); its history's steps
/// so far are dropped (a script undoes only its own), and a recording already going starts again.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_record_start(doc: *mut BkImgDoc) -> i32 {
    with_hist(doc, |d| {
        d.record();
        Ok(BK_OK)
    })
}

/// `bk_img_doc_record_start`, each step of the script carrying a hash of the document's tiles after it: playing
/// the script checks them, so a step that comes out otherwise is an error naming it (play such a script onto the
/// document it was recorded from, or drop the hashes with `bk_img_script_drop_hashes`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_record_start_hashed(doc: *mut BkImgDoc) -> i32 {
    with_hist(doc, |d| {
        d.record_hashed();
        Ok(BK_OK)
    })
}

/// 1 while the document is recording, 0 when not.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_recording(doc: *const BkImgDoc) -> i32 {
    with_hist(doc, |d| Ok(yes(d.recording())))
}

/// Stops recording and gives the script as a new handle (a step still open is left out). Fails when the
/// document is not recording.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_record_take(doc: *mut BkImgDoc, out_script: *mut *mut BkImgScript) -> i32 {
    with_hist(doc, |d| {
        out(out_script, "the new script")?;
        let s = d.take_script().ok_or_else(|| bad("the document is not recording"))?;
        new_script(s, out_script)
    })
}

/// Reads a script from JSON text (`len` bytes); pictures given as files are read from `base` (the system's bytes, `base_len`
/// bytes; null with 0: the current folder). Text errors carry their line, column and path
/// (`bk_data_error_position`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_script_from_text(
    text: *const c_char,
    len: usize,
    base: *const c_char,
    base_len: usize,
    out_script: *mut *mut BkImgScript,
) -> i32 {
    irun(|| {
        out(out_script, "the new script")?;
        let t = opt_text(text, len, "script text")?.ok_or_else(|| bad("the script text is empty"))?;
        let o =
            LoadOptions { base: opt_path(base, base_len, "base folder")?.unwrap_or_default(), ..Default::default() };
        new_script(Script::from_text(t, &o).map_err(terr)?, out_script)
    })
}

/// Reads a script from a file (JSON or the binary form; pictures given as files are read from its folder).
#[no_mangle]
pub unsafe extern "C" fn bk_img_script_load(path: *const c_char, len: usize, out_script: *mut *mut BkImgScript) -> i32 {
    irun(|| {
        out(out_script, "the new script")?;
        let p = path_arg(path, len)?;
        new_script(Script::load(&p, &LoadOptions::default()).map_err(terr)?, out_script)
    })
}

/// The script as JSON text, every picture inline (free with `bk_buffer_free`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_script_to_text(script: *const BkImgScript, data: *mut *mut u8, len: *mut usize) -> i32 {
    irun(|| {
        let od = out(data, "the data")?;
        let ol = out(len, "the length")?;
        let t = self::script(script)?.to_text().map_err(terr)?;
        let b = t.into_bytes().into_boxed_slice();
        *ol = b.len();
        *od = Box::into_raw(b) as *mut u8;
        Ok(BK_OK)
    })
}

/// Writes the script to a file as JSON: pictures inline, or (`files` non-zero) each in `pixels/NNNN.png` beside
/// it.
#[no_mangle]
pub unsafe extern "C" fn bk_img_script_save(
    script: *const BkImgScript,
    path: *const c_char,
    len: usize,
    files: u8,
) -> i32 {
    irun(|| {
        let p = path_arg(path, len)?;
        self::script(script)?.save(&p, &ScriptSaveOptions { files: files != 0 }).map_err(terr)?;
        Ok(BK_OK)
    })
}

/// Plays the script onto a document: its steps (and undos and redos) are made as recorded and join the
/// document's history (when it is on); the control's cancel flag is checked between entries. Fails, changing
/// nothing, when the canvas differs, a step is open, an entry fails (the error names it, with its line and
/// column) or the play is cancelled.
#[no_mangle]
pub unsafe extern "C" fn bk_img_script_play(
    script: *const BkImgScript,
    doc: *mut BkImgDoc,
    control: *const BkImgControl,
) -> i32 {
    irun(|| {
        let s = self::script(script)?;
        let (_, cancel) = ctl(control)?;
        Ok(with_hist(doc, |d| {
            s.play(d, &PlayOptions { cancel }).map_err(terr)?;
            Ok(BK_OK)
        }))
    })
}

/// 1 when the script's steps carry hashes (recorded with `bk_img_doc_record_start_hashed`), 0 when not.
#[no_mangle]
pub unsafe extern "C" fn bk_img_script_has_hashes(script: *const BkImgScript) -> i32 {
    irun(|| Ok(yes(self::script(script)?.has_hashes())))
}

/// Drops the hashes of the script's steps (to play it onto another document than the one it was recorded from).
#[no_mangle]
pub unsafe extern "C" fn bk_img_script_drop_hashes(script: *mut BkImgScript) -> i32 {
    irun(|| {
        let s = find(&SCRIPTS, script as usize, "script")?;
        let mut v = lock(&s);
        *v = v.without_hashes();
        Ok(BK_OK)
    })
}

/// The canvas the script was recorded on (`BK_IMG_DEPTH_*`) and how many entries it has; null pointers are
/// skipped.
#[no_mangle]
pub unsafe extern "C" fn bk_img_script_info(
    script: *const BkImgScript,
    w: *mut u32,
    h: *mut u32,
    depth: *mut u32,
    entries: *mut usize,
) -> i32 {
    irun(|| {
        let s = self::script(script)?;
        let (sw, sh, sd) = s.canvas();
        put(w, sw);
        put(h, sh);
        let d =
            if sd == Depth::U16 { crate::ffi_imaging::BK_IMG_DEPTH_U16 } else { crate::ffi_imaging::BK_IMG_DEPTH_U8 };
        put(depth, d);
        put(entries, s.len());
        Ok(BK_OK)
    })
}

/// A new empty document of the script's canvas (its history off).
#[no_mangle]
pub unsafe extern "C" fn bk_img_script_new_document(script: *const BkImgScript, out_doc: *mut *mut BkImgDoc) -> i32 {
    irun(|| {
        let o = out(out_doc, "the new document")?;
        let d = self::script(script)?.new_document().map_err(crate::ffi_imaging::ierr)?;
        *o = new_doc(d);
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine).
#[no_mangle]
pub unsafe extern "C" fn bk_img_script_free(script: *mut BkImgScript) -> i32 {
    if script.is_null() {
        return BK_OK;
    }
    free_keep(&SCRIPTS, script as usize, "script")
}

/// How many script handles are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_img_script_live_handles() -> usize {
    table(&SCRIPTS, |t| t.len())
}
