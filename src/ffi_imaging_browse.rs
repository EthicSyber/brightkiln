//! The C API of the image browser (0.34): folders listed, sorted and watched (`bk_img_folder_*`), what files
//! are (`bk_img_file_info`, `bk_img_infos_*` on worker threads), thumbnails (`bk_img_thumbnail`,
//! `bk_img_folder_thumbnail`, `bk_img_thumbnailer_*` on worker threads with caches, `bk_img_disk_cache_*`), the
//! places (`bk_img_places`), dates (`bk_img_format_time`), and the open and save dialogs and the browser panel on a
//! `BkUi` (`bk_img_file_dialog_*`, `bk_img_browser_*`).
//!
//! Paths go in and out as the system's bytes, as everywhere in the C API: on Unix any bytes but NUL (a name that is
//! not UTF-8 is given as it is), on Windows UTF-8 with WTF-8's form for unpaired surrogates. Options are JSON text, as everywhere in the imaging API. Answers from worker threads are polled one at a
//! time (no callbacks). The dialogs and the panel take the `BkUi` they were made on with every call, and the UI's
//! events through `bk_img_file_dialog_handle` / `bk_img_browser_handle`.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{lock, out, put};
use crate::ffi_ecs::{add, find, Table};
use crate::ffi_imaging::{bad, copy_out, format_num, free_keep, ierr, irun, new_raster, opt_text, raster, BkImgRaster};
use crate::ffi_imaging_color::transform_map;
use crate::ffi_platform::BK_UTC_LOCAL;
use crate::ffi_ui::{rust_event, BkUi, BkUiEvent};
use crate::imaging::browse::{
    self, Applied, Browser, BrowserEvent, BrowserOptions, BrowserParts, BrowserState, DiskCache, EntryKind, FileDialog,
    FileDialogOptions, FileDialogResult, FileInfo, InfoOptions, Infos, ListOptions, Listing, Priority, SortKey, Stamp,
    ThumbOptions, ThumbProfile, ThumbSource, Thumbnail, Thumbnailer, ThumbnailerOptions, Watcher,
};
use crate::imaging::doc::DocFormat;
use crate::imaging::ImagingError;
use crate::platform::TimeZone;
use crate::ui::WidgetId;
use crate::BK_OK;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::os::raw::c_char;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

/// `BkImgEntry.kind`: a file.
pub const BK_IMG_ENTRY_FILE: u32 = 0;
/// A folder.
pub const BK_IMG_ENTRY_FOLDER: u32 = 1;
/// Anything else (a device, a link to nothing, an entry whose details could not be read).
pub const BK_IMG_ENTRY_OTHER: u32 = 2;

/// How soon a job is wanted: showing now.
pub const BK_IMG_PRIORITY_VISIBLE: u32 = 0;
/// About to show.
pub const BK_IMG_PRIORITY_SOON: u32 = 1;
/// Wanted some time.
pub const BK_IMG_PRIORITY_LATER: u32 = 2;

/// `BkImgFileInfo.kind`: a `.bkimage` document.
pub const BK_IMG_FILE_BKIMAGE: u32 = 0;
/// An OpenRaster document.
pub const BK_IMG_FILE_OPENRASTER: u32 = 1;
/// A PSD document.
pub const BK_IMG_FILE_PSD: u32 = 2;
/// An image of one of the codecs (`format` says which).
pub const BK_IMG_FILE_IMAGE: u32 = 3;

/// `BkImgThumbInfo.source`: the thumbnailer's memory cache.
pub const BK_IMG_THUMB_MEMORY: u32 = 0;
/// The disk cache.
pub const BK_IMG_THUMB_DISK: u32 = 1;
/// The file's own preview.
pub const BK_IMG_THUMB_EMBEDDED: u32 = 2;
/// The image decoded (or a folder drawn).
pub const BK_IMG_THUMB_DECODED: u32 = 3;

/// `BkImgThumbInfo.profile`: the file's profile was applied.
pub const BK_IMG_THUMB_CONVERTED: u32 = 0;
/// The file gives no profile: its values are taken as sRGB.
pub const BK_IMG_THUMB_ASSUMED: u32 = 1;
/// The file's profile cannot be applied: the values are shown as stored.
pub const BK_IMG_THUMB_UNSUPPORTED: u32 = 2;

/// `bk_img_file_dialog_result`: files to open.
pub const BK_IMG_DIALOG_OPENED: u32 = 1;
/// A file to save (its path and format).
pub const BK_IMG_DIALOG_SAVED: u32 = 2;
/// The user cancelled.
pub const BK_IMG_DIALOG_CANCELLED: u32 = 3;

/// `bk_img_browser_handle`: files were opened (read them with `bk_img_browser_event_path`).
pub const BK_IMG_BROWSER_ACTIVATED: u32 = 1;
/// The selection changed (the paths selected).
pub const BK_IMG_BROWSER_SELECTED: u32 = 2;
/// The folder shown changed (its path).
pub const BK_IMG_BROWSER_FOLDER_CHANGED: u32 = 3;
/// Files and folders are dragged out of the browser (0.36; the paths): give them to `bk_display_drag_files` while the
/// button is held.
pub const BK_IMG_BROWSER_DRAG_OUT: u32 = 4;

/// A folder listed, and watched when asked. Free with `bk_img_folder_free`.
#[allow(dead_code)]
pub struct BkImgFolder {
    _private: [u8; 0],
}

/// File details made on worker threads. Free with `bk_img_infos_free`.
#[allow(dead_code)]
pub struct BkImgInfos {
    _private: [u8; 0],
}

/// Thumbnails made on worker threads, with a memory cache and a disk cache. Free with `bk_img_thumbnailer_free`
/// (dialogs and panels using it keep their own share).
#[allow(dead_code)]
pub struct BkImgThumbnailer {
    _private: [u8; 0],
}

/// A thumbnail disk cache. Free with `bk_img_disk_cache_free`.
#[allow(dead_code)]
pub struct BkImgDiskCache {
    _private: [u8; 0],
}

/// An open or save dialog on a `BkUi`. Free with `bk_img_file_dialog_free` (its widgets stay in the UI).
#[allow(dead_code)]
pub struct BkImgFileDialog {
    _private: [u8; 0],
}

/// The browser as a panel on a `BkUi`. Free with `bk_img_browser_free` (its widgets stay in the UI).
#[allow(dead_code)]
pub struct BkImgBrowser {
    _private: [u8; 0],
}

/// One entry of a folder (its name and path come apart: `bk_img_folder_name`, `bk_img_folder_path_of`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgEntry {
    /// The entry's key: the same for the same name while the folder handle lives.
    pub key: u64,
    /// The size in bytes (0 for folders).
    pub size: u64,
    /// When it was last changed: seconds from 1970 (negative before), when `has_modified`.
    pub modified_sec: i64,
    /// The nanoseconds of that second.
    pub modified_nsec: u32,
    /// 1 when the system gives a date.
    pub has_modified: u32,
    /// `BK_IMG_ENTRY_*`.
    pub kind: u32,
    /// 1 for a symbolic link.
    pub link: u32,
    /// 1 for a hidden entry.
    pub hidden: u32,
    /// 1 when its details could not be read.
    pub error: u32,
}

/// What a folder handle's last poll changed (`bk_img_folder_poll`; the keys with `bk_img_folder_changed_keys`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgFolderChanges {
    /// Entries added.
    pub added: usize,
    /// Entries removed (their keys are gone from the folder).
    pub removed: usize,
    /// Entries changed (their details and thumbnails are stale).
    pub changed: usize,
}

/// What a file is (`bk_img_file_info`, `bk_img_infos_poll`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgFileInfo {
    /// `BK_IMG_FILE_*`.
    pub kind: u32,
    /// The image format (`BK_IMG_FORMAT_*`) of a `BK_IMG_FILE_IMAGE` (and `BK_IMG_FORMAT_PSD` for a PSD).
    pub format: u32,
    /// The width and height as stored.
    pub stored_width: u32,
    /// See `stored_width`.
    pub stored_height: u32,
    /// The width and height as shown (turned by the EXIF orientation).
    pub width: u32,
    /// See `width`.
    pub height: u32,
    /// The EXIF orientation, 1 to 8.
    pub orientation: u32,
    /// 1 for an animation.
    pub animated: u32,
    /// The number of frames, when the file says (0 when not).
    pub frames: u32,
    /// 1 when the name's extension is one of the format's.
    pub extension_matches: u32,
}

/// How a thumbnail was made (`bk_img_thumbnail`, `bk_img_thumbnailer_poll`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgThumbInfo {
    /// `BK_IMG_THUMB_MEMORY` to `_DECODED`.
    pub source: u32,
    /// `BK_IMG_THUMB_CONVERTED` to `_UNSUPPORTED`.
    pub profile: u32,
    /// 1 when the picture's size as shown is known.
    pub has_size: u32,
    /// The picture's width and height as shown.
    pub width: u32,
    /// See `width`.
    pub height: u32,
}

/// What a disk cache's pruning did (`bk_img_disk_cache_prune`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgPruned {
    /// Entries dropped as least recently used.
    pub old: usize,
    /// Entries whose pictures are gone.
    pub gone: usize,
    /// Leftover temporary files.
    pub temporary: usize,
    /// Entries left.
    pub files: usize,
    /// Bytes left.
    pub bytes: u64,
}

/// A browser's widgets (`bk_img_browser_parts`, and inside `BkImgFileDialogParts`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgBrowserParts {
    /// The column holding everything.
    pub root: u32,
    /// Back.
    pub back: u32,
    /// Forward.
    pub forward: u32,
    /// Up.
    pub up: u32,
    /// The path bar.
    pub path_bar: u32,
    /// "...": the path's parts that do not fit.
    pub more: u32,
    /// The path bar's empty space.
    pub filler: u32,
    /// The path as text.
    pub path_field: u32,
    /// The View button.
    pub view_button: u32,
    /// The View menu.
    pub view_menu: u32,
    /// The places tree.
    pub places: u32,
    /// The folder as a table.
    pub table: u32,
    /// The folder as a thumbnail grid.
    pub grid: u32,
    /// A message in place of the folder.
    pub message: u32,
    /// The preview's picture.
    pub preview: u32,
    /// The preview's lines: name, kind, dimensions, size, date.
    pub details: [u32; 5],
    /// The entries' context menu.
    pub entry_menu: u32,
    /// The places' context menu.
    pub place_menu: u32,
    /// The preview pane.
    pub side: u32,
    /// The column holding the folder's views.
    pub main: u32,
}

/// A file dialog's widgets (`bk_img_file_dialog_parts`); 0 for those its mode has none of.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgFileDialogParts {
    /// The dialog.
    pub dialog: u32,
    /// Open or Save.
    pub accept: u32,
    /// Cancel.
    pub cancel: u32,
    /// Save: the name field.
    pub name: u32,
    /// The format (save) or filter (open) button.
    pub chooser: u32,
    /// Its menu.
    pub chooser_menu: u32,
    /// Save: Options...
    pub options: u32,
    /// Save: New folder.
    pub new_folder: u32,
    /// The browser's parts.
    pub browser: BkImgBrowserParts,
}

// ------------------------------------------------------------------ helpers

struct FolderH {
    listing: Listing,
    watcher: Watcher,
    dims: HashMap<u64, (u32, u32)>,
    last: Applied,
}

struct InfosH {
    infos: Infos,
    error: String,
    queue: VecDeque<(u64, Result<FileInfo, ImagingError>)>,
}

struct ThumbsH {
    t: Arc<Thumbnailer>,
    error: String,
    /// The keys asked through this handle (a dialog sharing the thumbnailer polls its own).
    asked: HashSet<u64>,
    queue: VecDeque<(u64, Result<Thumbnail, ImagingError>)>,
}

struct DialogH {
    d: FileDialog,
    ui: usize,
    result: Option<FileDialogResult>,
    dragged: Vec<PathBuf>,
}

struct BrowserH {
    b: Browser,
    ui: usize,
    event: Option<BrowserEvent>,
}

static FOLDERS: Mutex<Option<Table<FolderH>>> = Mutex::new(None);
static INFOS: Mutex<Option<Table<InfosH>>> = Mutex::new(None);
static THUMBS: Mutex<Option<Table<ThumbsH>>> = Mutex::new(None);
static DISKS: Mutex<Option<Table<DiskCache>>> = Mutex::new(None);
static DIALOGS: Mutex<Option<Table<DialogH>>> = Mutex::new(None);
static BROWSERS: Mutex<Option<Table<BrowserH>>> = Mutex::new(None);

/// A path given as the system's bytes (see `ffi_path`).
fn path_in(p: *const c_char, len: usize, what: &str) -> Result<PathBuf, i32> {
    crate::ffi_imaging::named_path(p, len, what)
}

/// A path's bytes as given out (see `ffi_path`).
fn path_bytes(p: &Path) -> Vec<u8> {
    crate::ffi_path::path_out(p)
}

fn name_bytes(n: &OsString) -> Vec<u8> {
    crate::ffi_path::os_out(n)
}

fn priority(p: u32) -> Result<Priority, i32> {
    match p {
        BK_IMG_PRIORITY_VISIBLE => Ok(Priority::Visible),
        BK_IMG_PRIORITY_SOON => Ok(Priority::Soon),
        BK_IMG_PRIORITY_LATER => Ok(Priority::Later),
        _ => Err(bad(format!("{p} is not a BK_IMG_PRIORITY_* value"))),
    }
}

/// A UI error as an imaging one (`BK_ERR_INVALID`), so every failure of this API has an imaging kind.
fn ui_err(e: crate::ui::UiError) -> i32 {
    bad(e.to_string())
}

fn data_err(e: crate::data::DataError) -> i32 {
    bad(e.to_string())
}

fn text_in<'a>(p: *const c_char, len: usize, what: &str) -> Result<Option<&'a str>, i32> {
    opt_text(p, len, what)
}

fn entry_c(e: &browse::Entry) -> BkImgEntry {
    let (sec, nsec, has) = match e.modified.map(|t| t.duration_since(UNIX_EPOCH)) {
        None => (0, 0, 0),
        Some(Ok(d)) => (d.as_secs().min(i64::MAX as u64) as i64, d.subsec_nanos(), 1),
        Some(Err(e)) => {
            let d = e.duration();
            let (s, n) = (d.as_secs().min(i64::MAX as u64 / 2) as i64, d.subsec_nanos());
            if n == 0 {
                (-s, 0, 1)
            } else {
                (-s - 1, 1_000_000_000 - n, 1)
            }
        }
    };
    BkImgEntry {
        key: e.key,
        size: e.size,
        modified_sec: sec,
        modified_nsec: nsec,
        has_modified: has,
        kind: match e.kind {
            EntryKind::File => BK_IMG_ENTRY_FILE,
            EntryKind::Folder => BK_IMG_ENTRY_FOLDER,
            EntryKind::Other => BK_IMG_ENTRY_OTHER,
        },
        link: e.link as u32,
        hidden: e.hidden as u32,
        error: e.error.is_some() as u32,
    }
}

fn info_c(i: &FileInfo) -> BkImgFileInfo {
    let (kind, format) = match i.format {
        DocFormat::BkImage => (BK_IMG_FILE_BKIMAGE, 0),
        DocFormat::OpenRaster => (BK_IMG_FILE_OPENRASTER, 0),
        DocFormat::Psd => (BK_IMG_FILE_PSD, format_num(crate::imaging::Format::Psd)),
        DocFormat::Image(f) => (BK_IMG_FILE_IMAGE, format_num(f)),
    };
    let (w, h) = i.size();
    BkImgFileInfo {
        kind,
        format,
        stored_width: i.stored.0,
        stored_height: i.stored.1,
        width: w,
        height: h,
        orientation: i.orientation.exif() as u32,
        animated: i.animated as u32,
        frames: i.frames.unwrap_or(0),
        extension_matches: i.extension_matches as u32,
    }
}

fn thumb_c(t: &Thumbnail) -> BkImgThumbInfo {
    BkImgThumbInfo {
        source: match t.source {
            ThumbSource::Memory => BK_IMG_THUMB_MEMORY,
            ThumbSource::Disk => BK_IMG_THUMB_DISK,
            ThumbSource::Embedded => BK_IMG_THUMB_EMBEDDED,
            ThumbSource::Decoded => BK_IMG_THUMB_DECODED,
        },
        profile: match t.profile {
            ThumbProfile::Converted => BK_IMG_THUMB_CONVERTED,
            ThumbProfile::Assumed => BK_IMG_THUMB_ASSUMED,
            ThumbProfile::Unsupported => BK_IMG_THUMB_UNSUPPORTED,
        },
        has_size: t.size.is_some() as u32,
        width: t.size.map_or(0, |s| s.0),
        height: t.size.map_or(0, |s| s.1),
    }
}

fn browser_parts_c(p: &BrowserParts) -> BkImgBrowserParts {
    BkImgBrowserParts {
        root: p.root.0,
        back: p.back.0,
        forward: p.forward.0,
        up: p.up.0,
        path_bar: p.path_bar.0,
        more: p.more.0,
        filler: p.filler.0,
        path_field: p.path_field.0,
        view_button: p.view_button.0,
        view_menu: p.view_menu.0,
        places: p.places.0,
        table: p.table.0,
        grid: p.grid.0,
        message: p.message.0,
        preview: p.preview.0,
        details: p.details.map(|w| w.0),
        entry_menu: p.entry_menu.0,
        place_menu: p.place_menu.0,
        side: p.side.0,
        main: p.main.0,
    }
}

fn thumbnailer_of(h: *const BkImgThumbnailer) -> Result<Option<Arc<Thumbnailer>>, i32> {
    if h.is_null() {
        return Ok(None);
    }
    let s = find(&THUMBS, h as usize, "thumbnailer")?;
    let t = Arc::clone(&lock(&s).t);
    Ok(Some(t))
}

/// Copies text (a path's bytes, a message) out: up to `cap` bytes into `buf`, the full length in `*len`.
fn bytes_out(b: &[u8], buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    copy_out(b, buf, cap, len);
    BK_OK
}

// ------------------------------------------------------------------ folders

/// Lists a folder (`path`, `len` bytes) with listing options (JSON text: `filter`, `hidden`, `max_entries`, `sort`,
/// `descending`, `folders_first`; null for the defaults), watching it with a `watch_ms` over 0: read again
/// when the system says something changed there, and every `watch_ms` milliseconds where the system cannot be relied on
/// (0.36; with 0 only when `bk_img_folder_refresh` asks). Fails when the folder cannot be read.
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_open(
    path: *const c_char,
    len: usize,
    options: *const c_char,
    options_len: usize,
    watch_ms: u64,
    out_folder: *mut *mut BkImgFolder,
) -> i32 {
    irun(|| {
        let p = path_in(path, len, "folder path")?;
        let o = match text_in(options, options_len, "listing options")? {
            Some(t) => ListOptions::from_text(t).map_err(data_err)?,
            None => ListOptions::default(),
        };
        let listing = Listing::read(&p, &o).map_err(ierr)?;
        let watcher = Watcher::new(&listing, Duration::from_millis(watch_ms));
        let h = FolderH { listing, watcher, dims: HashMap::new(), last: Applied::default() };
        *out(out_folder, "the new folder")? = add(&FOLDERS, h) as *mut BkImgFolder;
        Ok(BK_OK)
    })
}

/// Frees a folder handle (its watching stops).
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_free(folder: *mut BkImgFolder) -> i32 {
    free_keep(&FOLDERS, folder as usize, "folder")
}

fn with_folder(h: *const BkImgFolder, f: impl FnOnce(&mut FolderH) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&FOLDERS, h as usize, "folder")?;
        let mut g = lock(&s);
        f(&mut g)
    })
}

/// How many entries the folder lists.
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_count(folder: *const BkImgFolder, count: *mut usize) -> i32 {
    with_folder(folder, |f| {
        *out(count, "the count")? = f.listing.len();
        Ok(BK_OK)
    })
}

/// The entry at `index` in the folder's order.
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_entry(folder: *const BkImgFolder, index: usize, entry: *mut BkImgEntry) -> i32 {
    with_folder(folder, |f| {
        let e = f.listing.entries().get(index).ok_or_else(|| bad(format!("no entry {index}")))?;
        *out(entry, "the entry")? = entry_c(e);
        Ok(BK_OK)
    })
}

/// Where the entry with `key` is in the order: 1 with `*index`, or 0 when there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_index_of(folder: *const BkImgFolder, key: u64, index: *mut usize) -> i32 {
    with_folder(folder, |f| match f.listing.index_of(key) {
        Some(i) => {
            put(index, i);
            Ok(1)
        }
        None => Ok(0),
    })
}

/// The name of the entry with `key`, as bytes (up to `cap` into `buf`, the length in `*len`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_name(
    folder: *const BkImgFolder,
    key: u64,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_folder(folder, |f| {
        let e = f.listing.entry(key).ok_or_else(|| bad(format!("no entry with key {key}")))?;
        Ok(bytes_out(&name_bytes(&e.name), buf, cap, len))
    })
}

/// The full path of the entry with `key`, as bytes.
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_path_of(
    folder: *const BkImgFolder,
    key: u64,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_folder(folder, |f| {
        let p = f.listing.path_of(key).ok_or_else(|| bad(format!("no entry with key {key}")))?;
        Ok(bytes_out(&path_bytes(&p), buf, cap, len))
    })
}

/// The folder's own path, as bytes.
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_path(
    folder: *const BkImgFolder,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_folder(folder, |f| Ok(bytes_out(&path_bytes(f.listing.path()), buf, cap, len)))
}

/// Sorts again: `key` (0 name, 1 size, 2 date, 3 kind, 4 dimensions, from `bk_img_folder_set_dims`), largest
/// first when `descending`, folders before files when `folders_first`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_sort(
    folder: *mut BkImgFolder,
    key: u32,
    descending: i32,
    folders_first: i32,
) -> i32 {
    with_folder(folder, |f| {
        let k = match key {
            0 => SortKey::Name,
            1 => SortKey::Size,
            2 => SortKey::Modified,
            3 => SortKey::Kind,
            4 => SortKey::Dimensions,
            _ => return Err(bad(format!("{key} is not a sort key (0 to 4)"))),
        };
        let sort = browse::Sort { key: k, descending: descending != 0, folders_first: folders_first != 0 };
        let dims = f.dims.clone();
        f.listing.set_sort(sort, |k| dims.get(&k).copied());
        Ok(BK_OK)
    })
}

/// Gives an entry's picture size (from `bk_img_infos_poll`), for sorting by dimensions; sorts again.
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_set_dims(folder: *mut BkImgFolder, key: u64, width: u32, height: u32) -> i32 {
    with_folder(folder, |f| {
        f.dims.insert(key, (width, height));
        let dims = f.dims.clone();
        f.listing.resort(|k| dims.get(&k).copied());
        Ok(BK_OK)
    })
}

/// Takes in what watching found since the last poll (`bk_img_folder_refresh`: reads the folder now first), sorted
/// again; `*changes` counts what was added, removed and changed.
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_poll(folder: *mut BkImgFolder, changes: *mut BkImgFolderChanges) -> i32 {
    with_folder(folder, |f| poll_folder(f, false, changes))
}

/// Reads the folder now and takes in what changed (as `bk_img_folder_poll`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_refresh(folder: *mut BkImgFolder, changes: *mut BkImgFolderChanges) -> i32 {
    with_folder(folder, |f| poll_folder(f, true, changes))
}

fn poll_folder(f: &mut FolderH, now: bool, changes: *mut BkImgFolderChanges) -> Result<i32, i32> {
    let c = if now { f.watcher.poll_now() } else { f.watcher.poll() };
    let dims = f.dims.clone();
    f.last = f.listing.apply(&c, |k| dims.get(&k).copied());
    for k in &f.last.removed {
        f.dims.remove(k);
    }
    put(
        changes,
        BkImgFolderChanges { added: f.last.added.len(), removed: f.last.removed.len(), changed: f.last.changed.len() },
    );
    Ok(BK_OK)
}

/// The keys the last poll added (`which` 0), removed (1) or changed (2): up to `cap` into `keys`, how many in
/// `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_changed_keys(
    folder: *const BkImgFolder,
    which: u32,
    keys: *mut u64,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_folder(folder, |f| {
        let v = match which {
            0 => &f.last.added,
            1 => &f.last.removed,
            2 => &f.last.changed,
            _ => return Err(bad(format!("{which} is not 0 (added), 1 (removed) or 2 (changed)"))),
        };
        if !keys.is_null() {
            for (i, k) in v.iter().take(cap).enumerate() {
                // SAFETY: the caller promises `cap` writable keys at a non-null pointer.
                unsafe { *keys.add(i) = *k };
            }
        }
        put(count, v.len());
        Ok(BK_OK)
    })
}

/// Why the folder cannot be read now, when watching found it so: 1 with the message, or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_error(
    folder: *const BkImgFolder,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_folder(folder, |f| match f.listing.error() {
        Some(m) => {
            copy_out(m.as_bytes(), buf, cap, len);
            Ok(1)
        }
        None => {
            put(len, 0);
            Ok(0)
        }
    })
}

/// Whether the folder holds more entries than `max_entries` lists: 1 or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_truncated(folder: *const BkImgFolder) -> i32 {
    with_folder(folder, |f| Ok(f.listing.truncated() as i32))
}

// ------------------------------------------------------------------ file details

/// What a file is, from its first bytes (format, size, orientation; the pixels are not read).
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_info(path: *const c_char, len: usize, info: *mut BkImgFileInfo) -> i32 {
    irun(|| {
        let p = path_in(path, len, "path")?;
        let i = browse::file_info(&p, &InfoOptions::default()).map_err(ierr)?;
        *out(info, "the details")? = info_c(&i);
        Ok(BK_OK)
    })
}

/// Worker threads for file details (`threads` 0: one per core, at most 4).
#[no_mangle]
pub unsafe extern "C" fn bk_img_infos_new(threads: usize, out_infos: *mut *mut BkImgInfos) -> i32 {
    irun(|| {
        let i = Infos::new(threads, InfoOptions::default()).map_err(ierr)?;
        let h = InfosH { infos: i, error: String::new(), queue: VecDeque::new() };
        *out(out_infos, "the new infos")? = add(&INFOS, h) as *mut BkImgInfos;
        Ok(BK_OK)
    })
}

/// Frees the details' workers (a file being read finishes on its own).
#[no_mangle]
pub unsafe extern "C" fn bk_img_infos_free(infos: *mut BkImgInfos) -> i32 {
    free_keep(&INFOS, infos as usize, "infos")
}

fn with_infos(h: *const BkImgInfos, f: impl FnOnce(&mut InfosH) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&INFOS, h as usize, "infos")?;
        let mut g = lock(&s);
        f(&mut g)
    })
}

/// Asks for a file's details under `key` (`BK_IMG_PRIORITY_*`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_infos_request(
    infos: *mut BkImgInfos,
    key: u64,
    path: *const c_char,
    len: usize,
    prio: u32,
) -> i32 {
    with_infos(infos, |i| {
        let p = path_in(path, len, "path")?;
        i.infos.request(key, p, priority(prio)?);
        Ok(BK_OK)
    })
}

/// Drops a key's request (`all` 1: every request and answer not yet polled).
#[no_mangle]
pub unsafe extern "C" fn bk_img_infos_cancel(infos: *mut BkImgInfos, key: u64, all: i32) -> i32 {
    with_infos(infos, |i| {
        if all != 0 {
            i.infos.cancel_all();
            i.queue.clear();
        } else {
            i.infos.cancel(key);
            i.queue.retain(|q| q.0 != key);
        }
        Ok(BK_OK)
    })
}

/// Takes the next answer: 1 with its `*key` and, when `*status` is `BK_OK`, `*info` (else `*status` is the
/// error's code and `bk_img_infos_error` its message); 0 when none has come.
#[no_mangle]
pub unsafe extern "C" fn bk_img_infos_poll(
    infos: *mut BkImgInfos,
    key: *mut u64,
    info: *mut BkImgFileInfo,
    status: *mut i32,
) -> i32 {
    with_infos(infos, |i| {
        if i.queue.is_empty() {
            i.queue.extend(i.infos.poll());
        }
        let Some((k, r)) = i.queue.pop_front() else { return Ok(0) };
        put(key, k);
        match r {
            Ok(x) => {
                put(info, info_c(&x));
                put(status, BK_OK);
            }
            Err(e) => {
                i.error = e.message.clone();
                put(status, error_code(&e));
            }
        }
        Ok(1)
    })
}

/// The message of the last error `bk_img_infos_poll` gave.
#[no_mangle]
pub unsafe extern "C" fn bk_img_infos_error(
    infos: *const BkImgInfos,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_infos(infos, |i| Ok(bytes_out(i.error.as_bytes(), buf, cap, len)))
}

/// Requests waiting or being read.
#[no_mangle]
pub unsafe extern "C" fn bk_img_infos_pending(infos: *const BkImgInfos, count: *mut usize) -> i32 {
    with_infos(infos, |i| {
        *out(count, "the count")? = i.infos.pending();
        Ok(BK_OK)
    })
}

/// Waits up to `ms` milliseconds (at most a minute) for an answer: 1 when one can be polled, 0 when the time
/// passed.
#[no_mangle]
pub unsafe extern "C" fn bk_img_infos_wait(infos: *const BkImgInfos, ms: u64) -> i32 {
    with_infos(infos, |i| Ok((!i.queue.is_empty() || i.infos.wait(Duration::from_millis(ms.min(60_000)))) as i32))
}

fn error_code(e: &ImagingError) -> i32 {
    // the code ierr gives, without touching the thread's last error
    use crate::imaging::ErrorKind;
    match e.kind {
        ErrorKind::Limit => crate::BK_ERR_LIMIT,
        ErrorKind::Format => crate::BK_ERR_DECODE,
        ErrorKind::Io => crate::BK_ERR_IO,
        ErrorKind::Invalid => crate::BK_ERR_INVALID,
        ErrorKind::Cancelled => crate::BK_ERR_CANCELLED,
    }
}

// ------------------------------------------------------------------ thumbnails

/// A file's thumbnail at `side` physical pixels, made now on this thread (no caches): a new 8-bit sRGB RGBA raster
/// in `*out_thumb`, how it was made in `*info` (may be null). `options` as `bk_img_thumbnailer_new`'s (only how
/// thumbnails are made counts; null for the defaults).
#[no_mangle]
pub unsafe extern "C" fn bk_img_thumbnail(
    path: *const c_char,
    len: usize,
    side: u32,
    options: *const c_char,
    options_len: usize,
    out_thumb: *mut *mut BkImgRaster,
    info: *mut BkImgThumbInfo,
) -> i32 {
    irun(|| {
        let p = path_in(path, len, "path")?;
        let o = thumb_options(options, options_len)?.thumb;
        let t = browse::thumbnail(&p, side, &o).map_err(ierr)?;
        put(info, thumb_c(&t));
        *out(out_thumb, "the new thumbnail")? = new_raster(t.raster);
        Ok(BK_OK)
    })
}

/// A folder's thumbnail (up to four of its pictures in a drawn folder), as `bk_img_thumbnail`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_folder_thumbnail(
    path: *const c_char,
    len: usize,
    side: u32,
    options: *const c_char,
    options_len: usize,
    out_thumb: *mut *mut BkImgRaster,
    info: *mut BkImgThumbInfo,
) -> i32 {
    irun(|| {
        let p = path_in(path, len, "folder path")?;
        let o: ThumbOptions = thumb_options(options, options_len)?.thumb;
        let t = browse::folder_thumbnail(&p, side, &o).map_err(ierr)?;
        put(info, thumb_c(&t));
        *out(out_thumb, "the new thumbnail")? = new_raster(t.raster);
        Ok(BK_OK)
    })
}

fn thumb_options(p: *const c_char, len: usize) -> Result<ThumbnailerOptions, i32> {
    match text_in(p, len, "thumbnailer options")? {
        Some(t) => ThumbnailerOptions::from_text(t).map_err(data_err),
        None => Ok(ThumbnailerOptions::default()),
    }
}

/// A thumbnailer: worker threads, a memory cache and a disk cache, from options (JSON text: `threads`,
/// `memory_bytes`, `disk` (a folder; `""` for none; absent: the system's usual place), `disk_bytes`,
/// `disk_min_file`, `embedded`, `max_file_bytes`, `max_pixels`, `flatten_documents`; null for the defaults).
#[no_mangle]
pub unsafe extern "C" fn bk_img_thumbnailer_new(
    options: *const c_char,
    options_len: usize,
    out_thumbnailer: *mut *mut BkImgThumbnailer,
) -> i32 {
    irun(|| {
        let o = thumb_options(options, options_len)?;
        let t = Thumbnailer::new(o).map_err(ierr)?;
        let h = ThumbsH { t: Arc::new(t), error: String::new(), asked: HashSet::new(), queue: VecDeque::new() };
        *out(out_thumbnailer, "the new thumbnailer")? = add(&THUMBS, h) as *mut BkImgThumbnailer;
        Ok(BK_OK)
    })
}

/// Frees a thumbnailer handle (dialogs and panels given it keep theirs).
#[no_mangle]
pub unsafe extern "C" fn bk_img_thumbnailer_free(thumbnailer: *mut BkImgThumbnailer) -> i32 {
    free_keep(&THUMBS, thumbnailer as usize, "thumbnailer")
}

fn with_thumbs(h: *const BkImgThumbnailer, f: impl FnOnce(&mut ThumbsH) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&THUMBS, h as usize, "thumbnailer")?;
        let mut g = lock(&s);
        f(&mut g)
    })
}

/// Asks for a file's thumbnail at `side` physical pixels under `key` (`folder` 1: a folder's,
/// `bk_img_folder_thumbnail`'s). The file's size and date are read now for the memory cache.
#[no_mangle]
pub unsafe extern "C" fn bk_img_thumbnailer_request(
    thumbnailer: *mut BkImgThumbnailer,
    key: u64,
    path: *const c_char,
    len: usize,
    side: u32,
    prio: u32,
    folder: i32,
) -> i32 {
    with_thumbs(thumbnailer, |t| {
        let p = path_in(path, len, "path")?;
        let pr = priority(prio)?;
        let stamp = Stamp::read(&p).unwrap_or(Stamp { size: 0, modified: None });
        t.asked.insert(key);
        if folder != 0 {
            t.t.request_folder(key, p, stamp, side, pr);
        } else {
            t.t.request(key, p, stamp, side, pr);
        }
        Ok(BK_OK)
    })
}

/// Drops a key's request (`all` 1: every request and answer not yet polled).
#[no_mangle]
pub unsafe extern "C" fn bk_img_thumbnailer_cancel(thumbnailer: *mut BkImgThumbnailer, key: u64, all: i32) -> i32 {
    with_thumbs(thumbnailer, |t| {
        let keys: Vec<u64> =
            if all != 0 { t.asked.drain().collect() } else { t.asked.take(&key).into_iter().collect() };
        for k in keys {
            t.t.cancel(k);
        }
        if all != 0 {
            t.queue.clear();
        } else {
            t.queue.retain(|q| q.0 != key);
        }
        Ok(BK_OK)
    })
}

/// Takes the next answer: 1 with `*key` and, when `*status` is `BK_OK`, a new raster in `*out_thumb` and how it was made
/// in `*info` (else the error's code, its message from `bk_img_thumbnailer_error`); 0 when none has come.
#[no_mangle]
pub unsafe extern "C" fn bk_img_thumbnailer_poll(
    thumbnailer: *mut BkImgThumbnailer,
    key: *mut u64,
    out_thumb: *mut *mut BkImgRaster,
    info: *mut BkImgThumbInfo,
    status: *mut i32,
) -> i32 {
    with_thumbs(thumbnailer, |t| {
        if t.queue.is_empty() {
            let asked = &t.asked;
            let got = t.t.poll_where(|k| asked.contains(&k));
            for (k, _) in &got {
                t.asked.remove(k);
            }
            t.queue.extend(got);
        }
        let next = t.queue.pop_front();
        let Some((k, r)) = next else { return Ok(0) };
        put(key, k);
        match r {
            Ok(x) => {
                put(info, thumb_c(&x));
                if !out_thumb.is_null() {
                    put(out_thumb, new_raster(x.raster));
                }
                put(status, BK_OK);
            }
            Err(e) => {
                t.error = e.message.clone();
                put(status, error_code(&e));
            }
        }
        Ok(1)
    })
}

/// The message of the last error `bk_img_thumbnailer_poll` gave.
#[no_mangle]
pub unsafe extern "C" fn bk_img_thumbnailer_error(
    thumbnailer: *const BkImgThumbnailer,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_thumbs(thumbnailer, |t| Ok(bytes_out(t.error.as_bytes(), buf, cap, len)))
}

/// Waits up to `ms` milliseconds (at most a minute) for an answer: 1 when one can perhaps be polled (an answer for
/// a dialog sharing the thumbnailer wakes it too), 0 when the time passed.
#[no_mangle]
pub unsafe extern "C" fn bk_img_thumbnailer_wait(thumbnailer: *const BkImgThumbnailer, ms: u64) -> i32 {
    with_thumbs(thumbnailer, |t| Ok((!t.queue.is_empty() || t.t.wait(Duration::from_millis(ms.min(60_000)))) as i32))
}

/// Requests waiting or being made, and the memory cache's thumbnails and bytes (any pointer may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_img_thumbnailer_usage(
    thumbnailer: *const BkImgThumbnailer,
    pending: *mut usize,
    count: *mut usize,
    bytes: *mut usize,
) -> i32 {
    with_thumbs(thumbnailer, |t| {
        let (n, b) = t.t.memory_usage();
        put(pending, t.t.pending());
        put(count, n);
        put(bytes, b);
        Ok(BK_OK)
    })
}

/// Drops a picture's thumbnails from memory and disk (it changed).
#[no_mangle]
pub unsafe extern "C" fn bk_img_thumbnailer_forget(
    thumbnailer: *mut BkImgThumbnailer,
    path: *const c_char,
    len: usize,
) -> i32 {
    with_thumbs(thumbnailer, |t| {
        t.t.forget(&path_in(path, len, "path")?);
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ the disk cache

/// A disk cache in `dir` (made private to its owner on Unix) of at most `max_bytes`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_disk_cache_new(
    dir: *const c_char,
    len: usize,
    max_bytes: u64,
    out_cache: *mut *mut BkImgDiskCache,
) -> i32 {
    irun(|| {
        let d = DiskCache::new(path_in(dir, len, "folder")?, max_bytes).map_err(ierr)?;
        *out(out_cache, "the new cache")? = add(&DISKS, d) as *mut BkImgDiskCache;
        Ok(BK_OK)
    })
}

/// Frees a disk cache handle (its files stay).
#[no_mangle]
pub unsafe extern "C" fn bk_img_disk_cache_free(cache: *mut BkImgDiskCache) -> i32 {
    free_keep(&DISKS, cache as usize, "disk cache")
}

fn with_disk(h: *const BkImgDiskCache, f: impl FnOnce(&DiskCache) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&DISKS, h as usize, "disk cache")?;
        let g = lock(&s);
        f(&g)
    })
}

/// The system's usual place for thumbnails (`~/.cache/brightkiln/thumbnails` and the like): 1 with its bytes, 0
/// when there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_img_disk_cache_default_dir(buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    irun(|| match DiskCache::default_dir() {
        Some(d) => {
            copy_out(&path_bytes(&d), buf, cap, len);
            Ok(1)
        }
        None => {
            put(len, 0);
            Ok(0)
        }
    })
}

/// The file a picture's thumbnail at `bucket` is kept in (named by the MD5 of the path, a 0 byte and the bucket).
#[no_mangle]
pub unsafe extern "C" fn bk_img_disk_cache_file_for(
    cache: *const BkImgDiskCache,
    path: *const c_char,
    path_len: usize,
    bucket: u32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_disk(cache, |d| {
        let f = d.file_for(&path_in(path, path_len, "path")?, bucket);
        Ok(bytes_out(&path_bytes(&f), buf, cap, len))
    })
}

/// A picture's kept thumbnail at `bucket`, when it was kept at the file's size and date now: 1 with a new raster,
/// or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_disk_cache_get(
    cache: *const BkImgDiskCache,
    path: *const c_char,
    len: usize,
    bucket: u32,
    out_thumb: *mut *mut BkImgRaster,
) -> i32 {
    with_disk(cache, |d| {
        let p = path_in(path, len, "path")?;
        let Ok(stamp) = Stamp::read(&p) else { return Ok(0) };
        match d.get(&p, stamp, bucket) {
            Some(r) => {
                *out(out_thumb, "the thumbnail")? = new_raster(r);
                Ok(1)
            }
            None => Ok(0),
        }
    })
}

/// Keeps a picture's thumbnail (an 8-bit RGBA raster) at `bucket`, stamped with the file's size and date now.
#[no_mangle]
pub unsafe extern "C" fn bk_img_disk_cache_put(
    cache: *const BkImgDiskCache,
    path: *const c_char,
    len: usize,
    bucket: u32,
    thumb: *const BkImgRaster,
) -> i32 {
    with_disk(cache, |d| {
        let p = path_in(path, len, "path")?;
        let r = raster(thumb)?;
        let stamp = Stamp::read(&p).map_err(ierr)?;
        d.put(&p, stamp, bucket, &r).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Drops a picture's kept thumbnails (`path` null: all of them).
#[no_mangle]
pub unsafe extern "C" fn bk_img_disk_cache_remove(
    cache: *const BkImgDiskCache,
    path: *const c_char,
    len: usize,
) -> i32 {
    with_disk(cache, |d| {
        if path.is_null() || len == 0 {
            d.clear();
        } else {
            d.remove(&path_in(path, len, "path")?);
        }
        Ok(BK_OK)
    })
}

/// The cache's entries and bytes (either pointer may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_img_disk_cache_usage(
    cache: *const BkImgDiskCache,
    files: *mut usize,
    bytes: *mut u64,
) -> i32 {
    with_disk(cache, |d| {
        let (n, b) = d.usage();
        put(files, n);
        put(bytes, b);
        Ok(BK_OK)
    })
}

/// Prunes the cache: entries whose pictures are gone, leftover temporary files, then the least recently used down
/// to 90% of the budget.
#[no_mangle]
pub unsafe extern "C" fn bk_img_disk_cache_prune(cache: *const BkImgDiskCache, pruned: *mut BkImgPruned) -> i32 {
    with_disk(cache, |d| {
        let p = d.prune();
        put(pruned, BkImgPruned { old: p.old, gone: p.gone, temporary: p.temporary, files: p.files, bytes: p.bytes });
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ places and dates

/// The system's places that exist now, as JSON text: an array of objects of `name`, `path` and `kind`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_places(buf: *mut u8, cap: usize, len: *mut usize) -> i32 {
    irun(|| {
        let t = crate::imaging::batch::text::browse::places_text(&browse::places()).map_err(data_err)?;
        Ok(bytes_out(t.as_bytes(), buf, cap, len))
    })
}

/// A time (`sec` from 1970 and `nsec`) as `YYYY-MM-DD HH:MM`, `utc_offset` seconds from UTC, or with
/// `BK_UTC_LOCAL` in the system's time zone (the offset in force there at that time).
#[no_mangle]
pub unsafe extern "C" fn bk_img_format_time(
    sec: i64,
    nsec: u32,
    utc_offset: i32,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        if nsec >= 1_000_000_000 {
            return Err(bad("nsec is under 1e9"));
        }
        let t = if sec >= 0 {
            UNIX_EPOCH + Duration::new(sec as u64, nsec)
        } else {
            UNIX_EPOCH - Duration::from_secs(sec.unsigned_abs()) + Duration::from_nanos(nsec as u64)
        };
        let s = match utc_offset {
            BK_UTC_LOCAL => browse::format_time_in(t, &TimeZone::local()),
            o => browse::format_time(t, o),
        };
        Ok(bytes_out(s.as_bytes(), buf, cap, len))
    })
}

// ------------------------------------------------------------------ the file dialogs

fn same_ui(h: usize, ui: *const BkUi) -> Result<(), i32> {
    if h != ui as usize {
        return Err(bad("this is not the BkUi it was made on"));
    }
    Ok(())
}

/// Runs `f` on a dialog with its Ui (locked in that order: the UI, then the dialog).
fn with_dialog(
    d: *const BkImgFileDialog,
    ui: *mut BkUi,
    f: impl FnOnce(&mut DialogH, &mut crate::ui::Ui) -> Result<i32, i32>,
) -> i32 {
    let s = match find(&DIALOGS, d as usize, "file dialog") {
        Ok(s) => s,
        Err(e) => return e,
    };
    crate::ffi_ui::with(ui, |u| {
        let mut g = lock(&s);
        same_ui(g.ui, ui)?;
        f(&mut g, u)
    })
}

/// Makes an open or save dialog (closed) on `ui` from options (JSON text, as `FileDialogOptions::from_text` reads:
/// `mode`, `title`, `browser`, `filters`, `formats`, `name`, `size`; null for an open dialog's defaults), with a
/// thumbnailer to share (null: its own) and a display transform for its thumbnails (null: none).
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_new(
    ui: *mut BkUi,
    options: *const c_char,
    options_len: usize,
    thumbnailer: *const BkImgThumbnailer,
    display: *const crate::ffi_imaging_color::BkImgTransform,
    out_dialog: *mut *mut BkImgFileDialog,
) -> i32 {
    let o = (|| -> Result<FileDialogOptions, i32> {
        let mut o = match text_in(options, options_len, "dialog options")? {
            Some(t) => FileDialogOptions::from_text(t).map_err(data_err)?,
            None => FileDialogOptions::open(),
        };
        o.browser.thumbnailer = thumbnailer_of(thumbnailer)?;
        o.browser.display = transform_map(display)?;
        Ok(o)
    })();
    let o = match o {
        Ok(o) => o,
        Err(e) => return e,
    };
    crate::ffi_ui::with(ui, |u| {
        let d = FileDialog::new(u, o).map_err(ui_err)?;
        let h = DialogH { d, ui: ui as usize, result: None, dragged: Vec::new() };
        *out(out_dialog, "the new dialog")? = add(&DIALOGS, h) as *mut BkImgFileDialog;
        Ok(BK_OK)
    })
}

/// Frees a dialog handle (closing it; its widgets stay in the UI, unused).
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_free(dialog: *mut BkImgFileDialog) -> i32 {
    free_keep(&DIALOGS, dialog as usize, "file dialog")
}

/// Opens the dialog (at the folder it was left in; the start folder the first time).
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_open(dialog: *mut BkImgFileDialog, ui: *mut BkUi) -> i32 {
    with_dialog(dialog, ui, |d, u| {
        d.result = None;
        d.d.open(u).map_err(ui_err)?;
        Ok(BK_OK)
    })
}

/// Closes the dialog from code (nothing is given back).
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_close(dialog: *mut BkImgFileDialog, ui: *mut BkUi) -> i32 {
    with_dialog(dialog, ui, |d, u| {
        d.d.close(u);
        Ok(BK_OK)
    })
}

/// Whether the dialog is open: 1 or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_is_open(dialog: *mut BkImgFileDialog, ui: *mut BkUi) -> i32 {
    with_dialog(dialog, ui, |d, u| Ok(d.d.is_open(u) as i32))
}

/// Takes in what the workers and the folder's watcher found (call it each frame while open): 1 when something
/// changed, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_update(dialog: *mut BkImgFileDialog, ui: *mut BkUi) -> i32 {
    with_dialog(dialog, ui, |d, u| Ok(d.d.update(u) as i32))
}

/// Whether workers still owe answers: 1 or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_busy(dialog: *mut BkImgFileDialog, ui: *mut BkUi) -> i32 {
    with_dialog(dialog, ui, |d, _| Ok(d.d.busy() as i32))
}

/// Handles one of the UI's events (give it every event): 1 when the user is done (read `bk_img_file_dialog_result`;
/// the dialog is closed), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_handle(
    dialog: *mut BkImgFileDialog,
    ui: *mut BkUi,
    event: *const BkUiEvent,
) -> i32 {
    with_dialog(dialog, ui, |d, u| {
        let e = crate::ffi_ui::read(event, "event")?;
        let Some(e) = rust_event(e) else { return Ok(0) };
        match d.d.handle(u, &e) {
            Some(r) => {
                d.result = Some(r);
                Ok(1)
            }
            None => Ok(0),
        }
    })
}

/// The files and folders the user has begun to drag out of the dialog since last asked (0.36): how many, mostly 0, and
/// their paths then with `bk_img_file_dialog_drag_path`. Ask after giving it the UI's events, and give them to
/// `bk_display_drag_files` while the button is held; the dialog stays open.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_take_drag(
    dialog: *mut BkImgFileDialog,
    ui: *mut BkUi,
    out_count: *mut usize,
) -> i32 {
    with_dialog(dialog, ui, |d, _| {
        let n = out(out_count, "out_count")?;
        d.dragged = d.d.take_drag();
        *n = d.dragged.len();
        Ok(BK_OK)
    })
}

/// Path `index` of the last `bk_img_file_dialog_take_drag`, as bytes.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_drag_path(
    dialog: *const BkImgFileDialog,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let s = find(&DIALOGS, dialog as usize, "file dialog")?;
        let g = lock(&s);
        let p = g.dragged.get(index).ok_or_else(|| bad(format!("the drag has no path {index}")))?;
        Ok(bytes_out(&path_bytes(p), buf, cap, len))
    })
}

/// What the user chose last: `BK_IMG_DIALOG_OPENED`, `_SAVED` or `_CANCELLED`, and how many paths (1 when saved);
/// 0 before any.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_result(dialog: *const BkImgFileDialog, count: *mut usize) -> i32 {
    irun(|| {
        let s = find(&DIALOGS, dialog as usize, "file dialog")?;
        let g = lock(&s);
        let (k, n) = match &g.result {
            None => (0, 0),
            Some(FileDialogResult::Opened(p)) => (BK_IMG_DIALOG_OPENED, p.len()),
            Some(FileDialogResult::Saved { .. }) => (BK_IMG_DIALOG_SAVED, 1),
            Some(FileDialogResult::Cancelled) => (BK_IMG_DIALOG_CANCELLED, 0),
        };
        put(count, n);
        Ok(k as i32)
    })
}

/// The result's path `index`, as bytes.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_result_path(
    dialog: *const BkImgFileDialog,
    index: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let s = find(&DIALOGS, dialog as usize, "file dialog")?;
        let g = lock(&s);
        let p = match &g.result {
            Some(FileDialogResult::Opened(p)) => p.get(index),
            Some(FileDialogResult::Saved { path, .. }) if index == 0 => Some(path),
            _ => None,
        };
        let p = p.ok_or_else(|| bad(format!("the result has no path {index}")))?;
        Ok(bytes_out(&path_bytes(p), buf, cap, len))
    })
}

/// A save result's format and options, as JSON text (`SaveFormat::to_text`: `{"bkimage": {...}}`,
/// `{"image": {"format": ...}}`, ...).
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_result_format(
    dialog: *const BkImgFileDialog,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let s = find(&DIALOGS, dialog as usize, "file dialog")?;
        let g = lock(&s);
        match &g.result {
            Some(FileDialogResult::Saved { format, .. }) => {
                let t = format.to_text().map_err(data_err)?;
                Ok(bytes_out(t.as_bytes(), buf, cap, len))
            }
            _ => Err(bad("the result is not a save")),
        }
    })
}

/// The dialog's widgets.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_parts(
    dialog: *const BkImgFileDialog,
    parts: *mut BkImgFileDialogParts,
) -> i32 {
    irun(|| {
        let s = find(&DIALOGS, dialog as usize, "file dialog")?;
        let p = lock(&s).d.parts();
        let id = |w: Option<WidgetId>| w.map_or(0, |w| w.0);
        *out(parts, "the parts")? = BkImgFileDialogParts {
            dialog: p.dialog.0,
            accept: p.accept.0,
            cancel: p.cancel.0,
            name: id(p.name),
            chooser: p.chooser.0,
            chooser_menu: p.chooser_menu.0,
            options: id(p.options),
            new_folder: id(p.new_folder),
            browser: browser_parts_c(&p.browser),
        };
        Ok(BK_OK)
    })
}

/// A dialog open above this one (`which`: 0 the format's options, 1 the replace question, 2 the name dialog, 3 the
/// completions' menu): 1 with its widget id, or 0 when none is.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_overlay(dialog: *const BkImgFileDialog, which: u32, id: *mut u32) -> i32 {
    irun(|| {
        let s = find(&DIALOGS, dialog as usize, "file dialog")?;
        let g = lock(&s);
        let w = match which {
            0 => g.d.options_dialog(),
            1 => g.d.confirm_dialog(),
            2 => g.d.name_dialog(),
            3 => g.d.completion_menu(),
            _ => return Err(bad(format!("{which} is not 0 to 3"))),
        };
        match w {
            Some(w) => {
                put(id, w.0);
                Ok(1)
            }
            None => Ok(0),
        }
    })
}

/// The folder shown, as bytes.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_folder(
    dialog: *const BkImgFileDialog,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let s = find(&DIALOGS, dialog as usize, "file dialog")?;
        let p = path_bytes(lock(&s).d.folder());
        Ok(bytes_out(&p, buf, cap, len))
    })
}

/// Goes into a folder (relative to the one shown; `~` for home); fails, changing nothing, when it cannot be read.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_go(
    dialog: *mut BkImgFileDialog,
    ui: *mut BkUi,
    path: *const c_char,
    len: usize,
) -> i32 {
    with_dialog(dialog, ui, |d, u| {
        let p = path_in(path, len, "folder path")?;
        d.d.go(u, p).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Reads the folder again now (as F5 does).
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_refresh(dialog: *mut BkImgFileDialog, ui: *mut BkUi) -> i32 {
    with_dialog(dialog, ui, |d, u| {
        d.d.refresh(u);
        Ok(BK_OK)
    })
}

/// The dialog's state (`BrowserState::to_text`: folder, view, sort, hidden files, panes, box size), as JSON text.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_state(
    dialog: *mut BkImgFileDialog,
    ui: *mut BkUi,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_dialog(dialog, ui, |d, u| {
        let t = d.d.state(u).to_text().map_err(data_err)?;
        Ok(bytes_out(t.as_bytes(), buf, cap, len))
    })
}

/// Shows a state again (JSON text as `bk_img_file_dialog_state` gives); its folder when it can be read (an
/// error, the rest kept, when it cannot).
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_set_state(
    dialog: *mut BkImgFileDialog,
    ui: *mut BkUi,
    text: *const c_char,
    len: usize,
) -> i32 {
    with_dialog(dialog, ui, |d, u| {
        let t = text_in(text, len, "state")?.ok_or_else(|| bad("the state is empty"))?;
        let s = BrowserState::from_text(t).map_err(data_err)?;
        d.d.set_state(u, &s).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// The bookmarks and recent folders as the user left them (`UserPlaces::to_text`), as JSON text.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_user_places(
    dialog: *const BkImgFileDialog,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let s = find(&DIALOGS, dialog as usize, "file dialog")?;
        let t = lock(&s).d.user_places().to_text().map_err(data_err)?;
        Ok(bytes_out(t.as_bytes(), buf, cap, len))
    })
}

/// The chosen format (save) or filter (open), as an index into the options' list.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_choice(dialog: *const BkImgFileDialog, index: *mut usize) -> i32 {
    irun(|| {
        let s = find(&DIALOGS, dialog as usize, "file dialog")?;
        let g = lock(&s);
        let i = match g.d.parts().name {
            Some(_) => g.d.format(),
            None => g.d.filter(),
        };
        *out(index, "the index")? = i;
        Ok(BK_OK)
    })
}

/// Chooses a format (save) or filter (open) by index.
#[no_mangle]
pub unsafe extern "C" fn bk_img_file_dialog_set_choice(
    dialog: *mut BkImgFileDialog,
    ui: *mut BkUi,
    index: usize,
) -> i32 {
    with_dialog(dialog, ui, |d, u| {
        let r = match d.d.parts().name {
            Some(_) => d.d.set_format(u, index),
            None => d.d.set_filter(u, index),
        };
        r.map_err(ui_err)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ the browser panel

fn with_browser(
    b: *const BkImgBrowser,
    ui: *mut BkUi,
    f: impl FnOnce(&mut BrowserH, &mut crate::ui::Ui) -> Result<i32, i32>,
) -> i32 {
    let s = match find(&BROWSERS, b as usize, "browser") {
        Ok(s) => s,
        Err(e) => return e,
    };
    crate::ffi_ui::with(ui, |u| {
        let mut g = lock(&s);
        same_ui(g.ui, ui)?;
        f(&mut g, u)
    })
}

/// Makes the browser panel inside `parent` (filling it) from options (JSON text as `BrowserOptions::from_text`;
/// null for the defaults), with a thumbnailer to share and a display transform (either null), and shows its start
/// folder.
#[no_mangle]
pub unsafe extern "C" fn bk_img_browser_new(
    ui: *mut BkUi,
    parent: u32,
    options: *const c_char,
    options_len: usize,
    thumbnailer: *const BkImgThumbnailer,
    display: *const crate::ffi_imaging_color::BkImgTransform,
    out_browser: *mut *mut BkImgBrowser,
) -> i32 {
    let o = (|| -> Result<BrowserOptions, i32> {
        let mut o = match text_in(options, options_len, "browser options")? {
            Some(t) => BrowserOptions::from_text(t).map_err(data_err)?,
            None => BrowserOptions::default(),
        };
        o.thumbnailer = thumbnailer_of(thumbnailer)?;
        o.display = transform_map(display)?;
        Ok(o)
    })();
    let o = match o {
        Ok(o) => o,
        Err(e) => return e,
    };
    crate::ffi_ui::with(ui, |u| {
        let p = crate::ffi_ui::live(u, parent).map_err(|_| bad(format!("no widget {parent}")))?;
        let b = Browser::new(u, p, o).map_err(ui_err)?;
        *out(out_browser, "the new browser")? =
            add(&BROWSERS, BrowserH { b, ui: ui as usize, event: None }) as *mut BkImgBrowser;
        Ok(BK_OK)
    })
}

/// Frees a browser handle (its widgets stay in the UI, unused).
#[no_mangle]
pub unsafe extern "C" fn bk_img_browser_free(browser: *mut BkImgBrowser) -> i32 {
    free_keep(&BROWSERS, browser as usize, "browser")
}

/// Takes in what the workers and the watcher found (each frame): 1 when something changed, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_browser_update(browser: *mut BkImgBrowser, ui: *mut BkUi) -> i32 {
    with_browser(browser, ui, |b, u| Ok(b.b.update(u) as i32))
}

/// Whether workers still owe answers: 1 or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_browser_busy(browser: *mut BkImgBrowser, ui: *mut BkUi) -> i32 {
    with_browser(browser, ui, |b, _| Ok(b.b.busy() as i32))
}

/// Handles one of the UI's events: `BK_IMG_BROWSER_ACTIVATED`, `_SELECTED`, `_FOLDER_CHANGED` or `_DRAG_OUT` when one happened
/// (its paths with `bk_img_browser_event_path`), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_browser_handle(
    browser: *mut BkImgBrowser,
    ui: *mut BkUi,
    event: *const BkUiEvent,
) -> i32 {
    with_browser(browser, ui, |b, u| {
        let e = crate::ffi_ui::read(event, "event")?;
        let Some(e) = rust_event(e) else { return Ok(0) };
        let got = b.b.handle(u, &e);
        let k = match &got {
            Some(BrowserEvent::Activated(_)) => BK_IMG_BROWSER_ACTIVATED,
            Some(BrowserEvent::Selected(_)) => BK_IMG_BROWSER_SELECTED,
            Some(BrowserEvent::FolderChanged(_)) => BK_IMG_BROWSER_FOLDER_CHANGED,
            Some(BrowserEvent::DragOut(_)) => BK_IMG_BROWSER_DRAG_OUT,
            None => 0,
        };
        if got.is_some() {
            b.event = got;
        }
        Ok(k as i32)
    })
}

/// The last event's paths: how many (`buf` null), or path `index` as bytes.
#[no_mangle]
pub unsafe extern "C" fn bk_img_browser_event_path(
    browser: *const BkImgBrowser,
    index: usize,
    count: *mut usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let s = find(&BROWSERS, browser as usize, "browser")?;
        let g = lock(&s);
        let paths: Vec<&PathBuf> = match &g.event {
            Some(BrowserEvent::Activated(p) | BrowserEvent::Selected(p) | BrowserEvent::DragOut(p)) => {
                p.iter().collect()
            }
            Some(BrowserEvent::FolderChanged(p)) => vec![p],
            None => Vec::new(),
        };
        put(count, paths.len());
        if buf.is_null() && len.is_null() {
            return Ok(BK_OK);
        }
        let p = paths.get(index).ok_or_else(|| bad(format!("the event has no path {index}")))?;
        Ok(bytes_out(&path_bytes(p), buf, cap, len))
    })
}

/// The browser's widgets.
#[no_mangle]
pub unsafe extern "C" fn bk_img_browser_parts(browser: *const BkImgBrowser, parts: *mut BkImgBrowserParts) -> i32 {
    irun(|| {
        let s = find(&BROWSERS, browser as usize, "browser")?;
        *out(parts, "the parts")? = browser_parts_c(&lock(&s).b.parts());
        Ok(BK_OK)
    })
}

/// The folder shown, as bytes.
#[no_mangle]
pub unsafe extern "C" fn bk_img_browser_folder(
    browser: *const BkImgBrowser,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let s = find(&BROWSERS, browser as usize, "browser")?;
        let p = path_bytes(lock(&s).b.folder());
        Ok(bytes_out(&p, buf, cap, len))
    })
}

/// Goes into a folder (relative to the one shown; `~` for home).
#[no_mangle]
pub unsafe extern "C" fn bk_img_browser_go(
    browser: *mut BkImgBrowser,
    ui: *mut BkUi,
    path: *const c_char,
    len: usize,
) -> i32 {
    with_browser(browser, ui, |b, u| {
        b.b.go(u, path_in(path, len, "folder path")?).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// The browser's state as JSON text (as `bk_img_file_dialog_state`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_browser_state(
    browser: *mut BkImgBrowser,
    ui: *mut BkUi,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    with_browser(browser, ui, |b, u| {
        let t = b.b.state(u).to_text().map_err(data_err)?;
        Ok(bytes_out(t.as_bytes(), buf, cap, len))
    })
}

/// Shows a state again (as `bk_img_file_dialog_set_state`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_browser_set_state(
    browser: *mut BkImgBrowser,
    ui: *mut BkUi,
    text: *const c_char,
    len: usize,
) -> i32 {
    with_browser(browser, ui, |b, u| {
        let t = text_in(text, len, "state")?.ok_or_else(|| bad("the state is empty"))?;
        let s = BrowserState::from_text(t).map_err(data_err)?;
        b.b.set_state(u, &s).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Asks for a new folder's name (`rename` 0, as Ctrl+Shift+N) or a new name for the entry under the cursor (1, as
/// F2), in a dialog above.
#[no_mangle]
pub unsafe extern "C" fn bk_img_browser_ask_name(browser: *mut BkImgBrowser, ui: *mut BkUi, rename: i32) -> i32 {
    with_browser(browser, ui, |b, u| {
        if rename != 0 {
            b.b.rename(u);
        } else {
            b.b.new_folder(u);
        }
        Ok(BK_OK)
    })
}

/// The bookmarks and recent folders as JSON text.
#[no_mangle]
pub unsafe extern "C" fn bk_img_browser_user_places(
    browser: *const BkImgBrowser,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let s = find(&BROWSERS, browser as usize, "browser")?;
        let t = lock(&s).b.user_places().to_text().map_err(data_err)?;
        Ok(bytes_out(t.as_bytes(), buf, cap, len))
    })
}
