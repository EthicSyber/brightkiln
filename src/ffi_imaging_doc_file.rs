//! The C API for a document's files (`bk_img_doc_load`, `_save`, `_export`, ...): the native `.bkimage` format,
//! importing image files as documents and exporting documents flattened or layer by layer. Options are JSON
//! text, as `LoadOptions::from_text`, `SaveOptions::from_text`, `ExportOptions::from_text` and
//! `LayerExportOptions::from_text` read them; threads and the cancel flag come from the control.
#![allow(clippy::missing_safety_doc)]

use crate::ffi_collide::{fail, lock, out, put};
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_imaging::{
    copy_out, ctl, format_num, free_keep, ierr, input, irun, meta_or_default, new_raster, opt_text, path_arg, raster,
    terr, BkControl, BkImgMeta, BkImgRaster, WARNINGS,
};
use crate::ffi_imaging_doc::{doc, new_doc, BkImgDoc};
use crate::ffi_path::path_out;
use crate::imaging::doc::{
    self, DocFormat, Document, ExportOptions, ExportedLayer, LayerExportOptions, LoadOptions, Loaded, OraOptions,
    PsdOptions, SaveFormat, SaveOptions,
};
use crate::imaging::EncodeOptions;
use crate::{BK_ERR_INVALID, BK_OK};
use std::os::raw::c_char;
use std::sync::Mutex;

/// What a document was read from (`BkImgLoaded.kind`): a `.bkimage` file.
pub const BK_IMG_DOC_BKIMAGE: u32 = 1;
/// An image file of one of the codecs, imported (`BkImgLoaded.image_format` says which).
pub const BK_IMG_DOC_IMAGE: u32 = 2;
/// An OpenRaster file (`.ora`).
pub const BK_IMG_DOC_OPENRASTER: u32 = 3;
/// A Photoshop file (`.psd`, or `.psb`).
pub const BK_IMG_DOC_PSD: u32 = 4;

/// A document read by `bk_img_doc_load` or `bk_img_doc_open`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgLoaded {
    /// The document (free with `bk_img_doc_free`).
    pub doc: *mut BkImgDoc,
    /// `BK_IMG_DOC_*`.
    pub kind: u32,
    /// For `BK_IMG_DOC_IMAGE`, the file's format (`BK_IMG_FORMAT_*`); else 0.
    pub image_format: u32,
}

/// Files made by `bk_img_doc_export_layers`. Free with `bk_img_layer_files_free`.
#[allow(dead_code)]
pub struct BkImgLayerFiles {
    _private: [u8; 0],
}

/// One file of a `BkImgLayerFiles` (`bk_img_layer_files_get`). The pointers stay valid until the files handle is
/// freed.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgLayerFile {
    /// The layer (or group) written.
    pub id: u64,
    /// The file name with its extension (UTF-8, `name_len` bytes, followed by a NUL).
    pub name: *const c_char,
    /// See `name`.
    pub name_len: usize,
    /// The file's bytes.
    pub data: *const u8,
    /// See `data`.
    pub len: usize,
}

/// Exported files with their names NUL-terminated for C and, when written to a folder, their paths (the system's
/// bytes).
struct Files(Vec<(ExportedLayer, Vec<u8>, Option<Vec<u8>>)>);

static FILES: Mutex<Option<Table<Files>>> = Mutex::new(None);

fn load_opts(p: *const c_char, len: usize, control: *const BkControl) -> Result<LoadOptions, i32> {
    let mut o = match opt_text(p, len, "option text")? {
        Some(t) => LoadOptions::from_text(t).map_err(terr)?,
        None => LoadOptions::default(),
    };
    let (threads, cancel) = ctl(control)?;
    o.open.threads = threads;
    o.cancel = cancel;
    Ok(o)
}

fn save_opts(p: *const c_char, len: usize, control: *const BkControl) -> Result<SaveOptions, i32> {
    let mut o = match opt_text(p, len, "option text")? {
        Some(t) => SaveOptions::from_text(t).map_err(terr)?,
        None => SaveOptions::default(),
    };
    (o.threads, o.cancel) = ctl(control)?;
    Ok(o)
}

fn ora_opts(p: *const c_char, len: usize, control: *const BkControl) -> Result<OraOptions, i32> {
    let mut o = match opt_text(p, len, "option text")? {
        Some(t) => OraOptions::from_text(t).map_err(terr)?,
        None => OraOptions::default(),
    };
    (o.threads, o.cancel) = ctl(control)?;
    Ok(o)
}

fn psd_opts(p: *const c_char, len: usize, control: *const BkControl) -> Result<PsdOptions, i32> {
    let mut o = match opt_text(p, len, "option text")? {
        Some(t) => PsdOptions::from_text(t).map_err(terr)?,
        None => PsdOptions::default(),
    };
    (o.threads, o.cancel) = ctl(control)?;
    Ok(o)
}

fn export_opts(p: *const c_char, len: usize, control: *const BkControl) -> Result<Option<ExportOptions>, i32> {
    let Some(t) = opt_text(p, len, "option text")? else { return Ok(None) };
    let mut o = ExportOptions::from_text(t).map_err(terr)?;
    (o.threads, o.cancel) = ctl(control)?;
    Ok(Some(o))
}

fn layer_opts(p: *const c_char, len: usize, control: *const BkControl) -> Result<LayerExportOptions, i32> {
    let mut o = match opt_text(p, len, "option text")? {
        Some(t) => LayerExportOptions::from_text(t).map_err(terr)?,
        None => LayerExportOptions::default(),
    };
    (o.threads, o.cancel) = ctl(control)?;
    Ok(o)
}

fn loaded(l: Loaded, o: &mut BkImgLoaded) {
    WARNINGS.with(|w| *w.borrow_mut() = l.warnings);
    let (kind, image_format) = match l.format {
        DocFormat::Image(f) => (BK_IMG_DOC_IMAGE, format_num(f)),
        DocFormat::OpenRaster => (BK_IMG_DOC_OPENRASTER, 0),
        DocFormat::Psd => (BK_IMG_DOC_PSD, 0),
        _ => (BK_IMG_DOC_BKIMAGE, 0),
    };
    *o = BkImgLoaded { doc: new_doc(l.document), kind, image_format };
}

fn bytes_out(b: Vec<u8>, data: *mut *mut u8, len: *mut usize) -> Result<i32, i32> {
    crate::ffi_handle::bytes_out(b, data, len)
}

/// Reads a document from a file in memory: a `.bkimage` file whole, or an image file of any codec imported
/// (one layer; animations' frames and TIFF pages as layers unless `frames_as_layers` is false). Options as
/// `LoadOptions` text (`bk_img_decode`'s keys, then `max_layers`, `max_document_bytes`, `frames_as_layers`;
/// empty: the defaults). Warnings as `bk_img_warning` gives them.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_load(
    data: *const u8,
    len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    result: *mut BkImgLoaded,
) -> i32 {
    irun(|| {
        let o = out(result, "the result")?;
        let d = input(data, len, "data")?;
        let opts = load_opts(options, options_len, control)?;
        loaded(doc::load(d, &opts).map_err(ierr)?, o);
        Ok(BK_OK)
    })
}

/// Reads the file at `path` (the system's bytes) as `bk_img_doc_load` does; a file that cannot be read is `BK_ERR_IO`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_open(
    path: *const c_char,
    path_len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    result: *mut BkImgLoaded,
) -> i32 {
    irun(|| {
        let o = out(result, "the result")?;
        let p = path_arg(path, path_len)?;
        let opts = load_opts(options, options_len, control)?;
        loaded(doc::open(&p, &opts).map_err(ierr)?, o);
        Ok(BK_OK)
    })
}

/// Makes a document of one layer, `Background`, holding a copy of the raster (8 bits deep for rasters of 8 bits
/// or fewer, else 16), with the metadata (null: none).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_from_image(
    raster: *const BkImgRaster,
    meta: *const BkImgMeta,
    out_doc: *mut *mut BkImgDoc,
) -> i32 {
    irun(|| {
        let o = out(out_doc, "the new document")?;
        let r = self::raster(raster)?;
        let m = meta_or_default(meta)?;
        let d = Document::from_image(&r, m).map_err(ierr)?;
        *o = new_doc(d);
        Ok(BK_OK)
    })
}

/// The document as a `.bkimage` file, with options as `SaveOptions` text (`preview`: `"none"`, `"full"` or a
/// thumbnail's longest side; `level`; empty: the defaults). Free the bytes with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_to_bkimage(
    doc: *const BkImgDoc,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let o = save_opts(options, options_len, control)?;
        let d = self::doc(doc)?;
        bytes_out(d.to_bkimage(&o).map_err(ierr)?, data, len)
    })
}

/// Writes the document as a `.bkimage` file at `path` (the system's bytes; written beside it, then renamed onto it).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_save(
    doc: *const BkImgDoc,
    path: *const c_char,
    path_len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
) -> i32 {
    irun(|| {
        let p = path_arg(path, path_len)?;
        let o = save_opts(options, options_len, control)?;
        let d = self::doc(doc)?;
        d.save(&p, &o).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// The document as an OpenRaster file, with options as `OraOptions` text (`level`, the DEFLATE level 0 to 9;
/// empty: the defaults). What OpenRaster cannot hold is baked into pixels, each change a warning as
/// `bk_img_warning` gives them. Free the bytes with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_to_ora(
    doc: *const BkImgDoc,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let o = ora_opts(options, options_len, control)?;
        let d = self::doc(doc)?;
        let f = d.to_ora(&o).map_err(ierr)?;
        WARNINGS.with(|w| *w.borrow_mut() = f.warnings);
        bytes_out(f.data, data, len)
    })
}

/// Writes the document as an OpenRaster file at `path` (the system's bytes; written beside it, then renamed onto it), with
/// options and warnings as `bk_img_doc_to_ora`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_save_ora(
    doc: *const BkImgDoc,
    path: *const c_char,
    path_len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
) -> i32 {
    irun(|| {
        let p = path_arg(path, path_len)?;
        let o = ora_opts(options, options_len, control)?;
        let d = self::doc(doc)?;
        let w = d.save_ora(&p, &o).map_err(ierr)?;
        WARNINGS.with(|x| *x.borrow_mut() = w);
        Ok(BK_OK)
    })
}

/// The document as a PSD file, with options as `PsdOptions` text (`compression`: `"rle"`, `"raw"` or `"zip"`;
/// `grey`: `"rgb"`, `"auto"` or `"grey"`; empty: the defaults). What PSD cannot hold is baked into pixels or left
/// out, each change a warning as `bk_img_warning` gives them; a document wider or taller than 30 000 pixels is
/// `BK_ERR_LIMIT`. Free the bytes with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_to_psd(
    doc: *const BkImgDoc,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let o = psd_opts(options, options_len, control)?;
        let d = self::doc(doc)?;
        let f = d.to_psd(&o).map_err(ierr)?;
        WARNINGS.with(|w| *w.borrow_mut() = f.warnings);
        bytes_out(f.data, data, len)
    })
}

/// Writes the document as a PSD file at `path` (the system's bytes; written beside it, then renamed onto it), with options and
/// warnings as `bk_img_doc_to_psd`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_save_psd(
    doc: *const BkImgDoc,
    path: *const c_char,
    path_len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
) -> i32 {
    irun(|| {
        let p = path_arg(path, path_len)?;
        let o = psd_opts(options, options_len, control)?;
        let d = self::doc(doc)?;
        let w = d.save_psd(&p, &o).map_err(ierr)?;
        WARNINGS.with(|x| *x.borrow_mut() = w);
        Ok(BK_OK)
    })
}

/// Writes the document to `path` (the system's bytes; written beside it, then renamed onto it) in a format given as
/// `SaveFormat` text: one of `{"bkimage": {...}}`, `{"ora": {...}}`, `{"psd": {...}}` (the options of `bk_img_doc_save`,
/// `_save_ora` and `_save_psd`) and `{"image": {...}}` (those of `bk_img_doc_export`), as `bk_img_file_dialog_result_format`
/// gives it. No text (a length of 0): the format of the path's extension with its defaults, `BK_ERR_INVALID` when no format
/// has it. What the format cannot hold is a warning each, as `bk_img_warning` gives them.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_save_as(
    doc: *const BkImgDoc,
    path: *const c_char,
    path_len: usize,
    format: *const c_char,
    format_len: usize,
    control: *const BkControl,
) -> i32 {
    irun(|| {
        let p = path_arg(path, path_len)?;
        let mut f = match opt_text(format, format_len, "format text")? {
            Some(t) => SaveFormat::from_text(t).map_err(terr)?,
            None => SaveFormat::for_path(&p).map_err(ierr)?,
        };
        let c = ctl(control)?;
        match &mut f {
            SaveFormat::BkImage(o) => (o.threads, o.cancel) = c,
            SaveFormat::OpenRaster(o) => (o.threads, o.cancel) = c,
            SaveFormat::Psd(o) => (o.threads, o.cancel) = c,
            SaveFormat::Image(o) => (o.threads, o.cancel) = c,
        }
        let d = self::doc(doc)?;
        let w = f.write(&d, &p).map_err(ierr)?;
        WARNINGS.with(|x| *x.borrow_mut() = w);
        Ok(BK_OK)
    })
}

/// The preview of a `.bkimage` file in memory as a new 8-bit RGBA raster in `*out_raster` (null when the file has
/// none), reading nothing else of the file. Options as `bk_img_decode`'s (the limits).
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_read_preview(
    data: *const u8,
    len: usize,
    options: *const c_char,
    options_len: usize,
    out_raster: *mut *mut BkImgRaster,
) -> i32 {
    irun(|| {
        let o = out(out_raster, "the raster")?;
        let d = input(data, len, "data")?;
        let opts = crate::ffi_imaging::open_text(options, options_len)?;
        *o = match doc::read_preview(d, &opts).map_err(ierr)? {
            Some(r) => new_raster(r),
            None => std::ptr::null_mut(),
        };
        Ok(BK_OK)
    })
}

/// The document flattened and encoded, with options as `ExportOptions` text: `format` (an encoding text,
/// `{"jpeg": {"quality": 90}}` or `"qoi"`; PNG by default) and `background` (`[r, g, b]`, 8-bit). Free the bytes
/// with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_export(
    doc: *const BkImgDoc,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    irun(|| {
        let o = match export_opts(options, options_len, control)? {
            Some(o) => o,
            None => {
                let (threads, cancel) = ctl(control)?;
                ExportOptions { threads, cancel, ..ExportOptions::default() }
            }
        };
        let d = self::doc(doc)?;
        bytes_out(d.export(&o).map_err(ierr)?, data, len)
    })
}

/// Exports as `bk_img_doc_export` into the file at `path` (the system's bytes); empty options take the format and its
/// defaults from the path's extension.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_export_to(
    doc: *const BkImgDoc,
    path: *const c_char,
    path_len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
) -> i32 {
    irun(|| {
        let p = path_arg(path, path_len)?;
        let o = match export_opts(options, options_len, control)? {
            Some(o) => o,
            None => {
                let (threads, cancel) = ctl(control)?;
                let encode = EncodeOptions::for_path(&p).map_err(ierr)?;
                ExportOptions { encode, threads, cancel, ..ExportOptions::default() }
            }
        };
        let d = self::doc(doc)?;
        d.export_to(&p, &o).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Writes each layer to its own file in memory, with options as `LayerExportOptions` text (the keys of
/// `bk_img_doc_export`, then `names`, `trim`, `groups`, `hidden`). Read the files with `bk_img_layer_files_count`
/// and `bk_img_layer_files_get`; free them with `bk_img_layer_files_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_export_layers(
    doc: *const BkImgDoc,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    out_files: *mut *mut BkImgLayerFiles,
) -> i32 {
    irun(|| {
        let of = out(out_files, "the files")?;
        let o = layer_opts(options, options_len, control)?;
        let d = self::doc(doc)?;
        let fs = d.export_layers(&o).map_err(ierr)?;
        let held = fs
            .into_iter()
            .map(|f| {
                let mut n = f.name.clone().into_bytes();
                n.push(0);
                (f, n, None)
            })
            .collect();
        *of = add(&FILES, Files(held)) as *mut BkImgLayerFiles;
        Ok(BK_OK)
    })
}

/// Writes each layer to its own file in the folder `dir` (the system's bytes; made if missing, files of the same names
/// replaced), as `bk_img_doc_export_layers` makes them; `*count` (null: not wanted) gets how many.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_export_layers_to(
    doc: *const BkImgDoc,
    dir: *const c_char,
    dir_len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    count: *mut usize,
) -> i32 {
    irun(|| {
        let p = path_arg(dir, dir_len)?;
        let o = layer_opts(options, options_len, control)?;
        let d = self::doc(doc)?;
        let paths = d.export_layers_to(&p, &o).map_err(ierr)?;
        put(count, paths.len());
        Ok(BK_OK)
    })
}

/// Writes each layer to its own file in the folder `dir`, as `bk_img_doc_export_layers_to` does, and gives the
/// files in `*out_files` as `bk_img_doc_export_layers` does, but without their bytes (`data` null, `len` 0): each
/// file's id and name, and its path through `bk_img_layer_files_path`. Free with `bk_img_layer_files_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_doc_export_layers_to_files(
    doc: *const BkImgDoc,
    dir: *const c_char,
    dir_len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    out_files: *mut *mut BkImgLayerFiles,
) -> i32 {
    irun(|| {
        let of = out(out_files, "the files")?;
        let p = path_arg(dir, dir_len)?;
        let o = layer_opts(options, options_len, control)?;
        let d = self::doc(doc)?;
        let held = d
            .export_layers_written(&p, &o)
            .map_err(ierr)?
            .into_iter()
            .map(|(f, path)| {
                let mut n = f.name.clone().into_bytes();
                n.push(0);
                (f, n, Some(path_out(&path)))
            })
            .collect();
        *of = add(&FILES, Files(held)) as *mut BkImgLayerFiles;
        Ok(BK_OK)
    })
}

/// The path file `index` was written to (the system's bytes, not terminated) into `(buf, cap)`; `*out_len` is
/// its full length. `BK_ERR_INVALID` for files made in memory (`bk_img_doc_export_layers`), which have none.
#[no_mangle]
pub unsafe extern "C" fn bk_img_layer_files_path(
    files: *const BkImgLayerFiles,
    index: usize,
    buf: *mut u8,
    cap: usize,
    out_len: *mut usize,
) -> i32 {
    irun(|| {
        let s = find(&FILES, files as usize, "layer files")?;
        let g = lock(&s);
        let Some((_, _, p)) = g.0.get(index) else {
            return Err(fail(BK_ERR_INVALID, format!("no file {index} (there are {})", g.0.len())));
        };
        let Some(p) = p else {
            return Err(fail(BK_ERR_INVALID, "these files were made in memory: they have no paths"));
        };
        copy_out(p, buf, cap, out_len);
        Ok(BK_OK)
    })
}

/// How many files the handle holds.
#[no_mangle]
pub unsafe extern "C" fn bk_img_layer_files_count(files: *const BkImgLayerFiles, count: *mut usize) -> i32 {
    irun(|| {
        let o = out(count, "the count")?;
        let s = find(&FILES, files as usize, "layer files")?;
        *o = lock(&s).0.len();
        Ok(BK_OK)
    })
}

/// File `index` (from 0) of the handle.
#[no_mangle]
pub unsafe extern "C" fn bk_img_layer_files_get(
    files: *const BkImgLayerFiles,
    index: usize,
    file: *mut BkImgLayerFile,
) -> i32 {
    irun(|| {
        let o = out(file, "the file")?;
        let s = find(&FILES, files as usize, "layer files")?;
        let g = lock(&s);
        let Some((f, n, _)) = g.0.get(index) else {
            return Err(fail(BK_ERR_INVALID, format!("no file {index} (there are {})", g.0.len())));
        };
        *o = BkImgLayerFile {
            id: f.id.get(),
            name: n.as_ptr() as *const c_char,
            name_len: n.len() - 1,
            data: f.data.as_ptr(),
            len: f.data.len(),
        };
        Ok(BK_OK)
    })
}

/// Frees the handle (null is fine); the pointers `bk_img_layer_files_get` gave become invalid.
#[no_mangle]
pub unsafe extern "C" fn bk_img_layer_files_free(files: *mut BkImgLayerFiles) -> i32 {
    if files.is_null() {
        return BK_OK;
    }
    free_keep(&FILES, files as usize, "layer files")
}

/// How many layer files handles are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_img_layer_files_live_handles() -> usize {
    table(&FILES, |t| t.len())
}
