//! The C API for compression and zip archives: whole-buffer DEFLATE in its three wrappers, CRC-32 and Adler-32
//! (`bk_deflate`, `bk_inflate`, `bk_crc32`, `bk_adler32`), and archives (`bk_zip_reader_*`, `bk_zip_writer_*`,
//! `bk_zip_safe_path`). Options are JSON text, as `EntryOptions::from_text` and `ZipLimits::from_text` read them.
#![allow(clippy::missing_safety_doc)]

use crate::compress::zip::{safe_path, EntryOptions, ZipLimits, ZipReader, ZipWriter};
use crate::compress::{
    adler32_update, crc32_update, deflate_on, inflate_on, CompressError, DeflateOptions, ErrorKind, Format,
    InflateOptions, Limits,
};
use crate::data::DataError;
use crate::ffi_collide::{fail, lock, out};
use crate::ffi_data::{clear_err, derr};
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_imaging::{control_runner, copy_out, free_keep, input, opt_text, path_arg, BkControl};
use crate::{
    set_last_error, BK_ERR_CANCELLED, BK_ERR_DECODE, BK_ERR_INVALID, BK_ERR_IO, BK_ERR_LIMIT, BK_ERR_PANIC,
    BK_ERR_UNSUPPORTED, BK_OK,
};
use std::cell::Cell;
use std::io::{Cursor, Read, Seek};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

/// Bare DEFLATE data (`bk_deflate` / `bk_inflate`'s `format`).
pub const BK_COMPRESS_RAW: u32 = 1;
/// The zlib wrapper.
pub const BK_COMPRESS_ZLIB: u32 = 2;
/// The gzip wrapper.
pub const BK_COMPRESS_GZIP: u32 = 3;
/// Inflating only: gzip or zlib, from the first byte.
pub const BK_COMPRESS_AUTO: u32 = 4;

/// The kind of the last compress or zip error (`bk_compress_error`): malformed data.
pub const BK_COMPRESS_E_FORMAT: u32 = 1;
/// A checksum (CRC-32, Adler-32) or recorded size does not match.
pub const BK_COMPRESS_E_CHECKSUM: u32 = 2;
/// The data ends early.
pub const BK_COMPRESS_E_TRUNCATED: u32 = 3;
/// Larger than the limits allow.
pub const BK_COMPRESS_E_LIMIT: u32 = 4;
/// A zlib preset dictionary is needed.
pub const BK_COMPRESS_E_DICTIONARY: u32 = 5;
/// An argument out of range.
pub const BK_COMPRESS_E_INVALID: u32 = 6;
/// Reading or writing a file failed.
pub const BK_COMPRESS_E_IO: u32 = 7;
/// Valid but not supported: a zip method, encryption, a split archive.
pub const BK_COMPRESS_E_UNSUPPORTED: u32 = 8;
/// An error in option text (placed by `bk_data_error_position`).
pub const BK_COMPRESS_E_TEXT: u32 = 9;
/// Cancelled through a `BkControl` (the `_ctl` calls).
pub const BK_COMPRESS_E_CANCELLED: u32 = 10;

/// A zip entry's method number: stored (`BkZipEntry.method`).
pub const BK_ZIP_STORED: u32 = 0;
/// Deflated.
pub const BK_ZIP_DEFLATED: u32 = 8;

/// An archive open for reading. Free with `bk_zip_reader_free`.
#[allow(dead_code)]
pub struct BkZipReader {
    _private: [u8; 0],
}

/// An archive being written in memory. Free with `bk_zip_writer_free`.
#[allow(dead_code)]
pub struct BkZipWriter {
    _private: [u8; 0],
}

/// An archive as a whole (`bk_zip_reader_info`). The comment pointer lives as long as the reader.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkZipArchive {
    /// How many entries there are.
    pub count: usize,
    /// 1 when the archive has ZIP64 end records.
    pub zip64: u8,
    /// How many bytes come before the archive (a self-extracting program, say).
    pub prefix_len: u64,
    /// The archive's comment, raw (`comment_len` bytes).
    pub comment: *const u8,
    /// See `comment`.
    pub comment_len: usize,
}

/// One entry (`bk_zip_reader_entry`). The pointers live as long as the reader.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkZipEntry {
    /// The decoded name (UTF-8, `name_len` bytes, followed by a NUL); directories end with `/`.
    pub name: *const c_char,
    /// See `name`.
    pub name_len: usize,
    /// The name's bytes as stored.
    pub raw_name: *const u8,
    /// See `raw_name`.
    pub raw_name_len: usize,
    /// The method number (`BK_ZIP_STORED`, `BK_ZIP_DEFLATED`, or another that cannot be read).
    pub method: u32,
    /// The general-purpose flags (bit 0 encrypted, 3 data descriptor, 11 UTF-8).
    pub flags: u32,
    /// "Version made by" (system in the high byte).
    pub version_made_by: u32,
    /// "Version needed to extract".
    pub version_needed: u32,
    /// The DOS date field.
    pub dos_date: u32,
    /// The DOS time field.
    pub dos_time: u32,
    /// 1 when there is an extended timestamp (`modified`).
    pub has_modified: u8,
    /// Its modification time, seconds since 1970 UTC.
    pub modified: i64,
    /// The CRC-32 of the data.
    pub crc32: u32,
    /// The size of the data as stored.
    pub compressed_size: u64,
    /// The size of the data once read.
    pub size: u64,
    /// Where the local header starts.
    pub offset: u64,
    /// The internal attributes.
    pub internal_attributes: u32,
    /// The external attributes (Unix mode in the high 16 bits when made on Unix).
    pub external_attributes: u32,
    /// The local header's extra fields, raw.
    pub local_extra: *const u8,
    /// See `local_extra`.
    pub local_extra_len: usize,
    /// The central directory's extra fields, raw.
    pub central_extra: *const u8,
    /// See `central_extra`.
    pub central_extra_len: usize,
    /// The decoded comment (UTF-8, `comment_len` bytes, followed by a NUL).
    pub comment: *const c_char,
    /// See `comment`.
    pub comment_len: usize,
    /// 1 for a directory.
    pub is_dir: u8,
    /// 1 when encrypted (its data cannot be read, only copied).
    pub encrypted: u8,
    /// 1 when the central directory used ZIP64 fields for it.
    pub zip64: u8,
}

trait Src: Read + Seek + Send {}
impl<T: Read + Seek + Send> Src for T {}

/// A reader with its names and comments NUL-terminated for C.
struct CReader {
    z: ZipReader<Box<dyn Src>>,
    names: Vec<Vec<u8>>,
    comments: Vec<Vec<u8>>,
}

static READERS: Mutex<Option<Table<CReader>>> = Mutex::new(None);
/// A writer in memory, `None` once finished.
type CWriter = Option<ZipWriter<Vec<u8>>>;

static WRITERS: Mutex<Option<Table<CWriter>>> = Mutex::new(None);

thread_local! {
    /// The kind and byte of the last compress error on this thread.
    static ZERR: Cell<Option<(u32, u64)>> = const { Cell::new(None) };
}

fn kind_num(k: ErrorKind) -> u32 {
    match k {
        ErrorKind::Format => BK_COMPRESS_E_FORMAT,
        ErrorKind::Checksum => BK_COMPRESS_E_CHECKSUM,
        ErrorKind::Truncated => BK_COMPRESS_E_TRUNCATED,
        ErrorKind::Limit => BK_COMPRESS_E_LIMIT,
        ErrorKind::Dictionary => BK_COMPRESS_E_DICTIONARY,
        ErrorKind::Io => BK_COMPRESS_E_IO,
        ErrorKind::Unsupported => BK_COMPRESS_E_UNSUPPORTED,
        ErrorKind::Cancelled => BK_COMPRESS_E_CANCELLED,
        _ => BK_COMPRESS_E_INVALID,
    }
}

/// The return code of a compress error, with its kind and byte recorded for `bk_compress_error`.
fn cerr(e: CompressError) -> i32 {
    let code = match e.kind {
        ErrorKind::Limit => BK_ERR_LIMIT,
        ErrorKind::Io => BK_ERR_IO,
        ErrorKind::Invalid => BK_ERR_INVALID,
        ErrorKind::Unsupported => BK_ERR_UNSUPPORTED,
        ErrorKind::Cancelled => BK_ERR_CANCELLED,
        _ => BK_ERR_DECODE,
    };
    set_last_error(e.to_string());
    ZERR.with(|z| z.set(Some((kind_num(e.kind), e.offset))));
    code
}

fn bad(msg: impl Into<String>) -> i32 {
    cerr(CompressError::new(ErrorKind::Invalid, 0, msg))
}

fn text_err(e: DataError) -> i32 {
    ZERR.with(|z| z.set(Some((BK_COMPRESS_E_TEXT, 0))));
    derr(BK_ERR_INVALID, e)
}

fn zrun(f: impl FnOnce() -> Result<i32, i32>) -> i32 {
    clear_err();
    ZERR.with(|z| z.set(None));
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) | Ok(Err(v)) => v,
        Err(_) => {
            fail(BK_ERR_PANIC, "internal error: brightkiln's compress code panicked (this is a bug; please report it)")
        }
    }
}

fn bytes_out(b: Vec<u8>, data: *mut *mut u8, len: *mut usize) -> Result<i32, i32> {
    let od = out(data, "the data")?;
    let ol = out(len, "the length")?;
    let b = b.into_boxed_slice();
    *ol = b.len();
    *od = Box::into_raw(b) as *mut u8;
    Ok(BK_OK)
}

fn format_arg(f: u32, inflating: bool) -> Result<Format, i32> {
    Ok(match f {
        BK_COMPRESS_RAW => Format::Raw,
        BK_COMPRESS_ZLIB => Format::Zlib,
        BK_COMPRESS_GZIP => Format::Gzip,
        BK_COMPRESS_AUTO if inflating => Format::Auto,
        _ => return Err(bad(format!("{f} is not a format for this call (BK_COMPRESS_*)"))),
    })
}

fn name_arg<'a>(p: *const c_char, len: usize) -> Result<&'a str, i32> {
    match opt_text(p, len, "name")? {
        Some(s) => Ok(s),
        None => Err(bad("the name is empty")),
    }
}

fn limits_arg(p: *const c_char, len: usize) -> Result<ZipLimits, i32> {
    match opt_text(p, len, "option text")? {
        Some(t) => ZipLimits::from_text(t).map_err(text_err),
        None => Ok(ZipLimits::default()),
    }
}

fn entry_opts(p: *const c_char, len: usize) -> Result<EntryOptions, i32> {
    match opt_text(p, len, "option text")? {
        Some(t) => EntryOptions::from_text(t).map_err(text_err),
        None => Ok(EntryOptions::default()),
    }
}

fn with0(b: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(b.len() + 1);
    v.extend_from_slice(b);
    v.push(0);
    v
}

fn adopt(z: ZipReader<Box<dyn Src>>, r: *mut *mut BkZipReader) -> Result<i32, i32> {
    let o = out(r, "the reader")?;
    let names = z.entries().iter().map(|e| with0(e.name.as_bytes())).collect();
    let comments = z.entries().iter().map(|e| with0(e.comment.as_bytes())).collect();
    *o = add(&READERS, CReader { z, names, comments }) as *mut BkZipReader;
    Ok(BK_OK)
}

// ------------------------------------------------------------------ whole buffers

/// The CRC-32 of `len` bytes at `data`, continuing from `crc` (0 to start). Null data counts as no bytes.
#[no_mangle]
pub unsafe extern "C" fn bk_crc32(crc: u32, data: *const u8, len: usize) -> u32 {
    match input(data, len, "data") {
        Ok(b) => crc32_update(crc, b),
        Err(_) => crc,
    }
}

/// The Adler-32 of `len` bytes at `data`, continuing from `adler` (1 to start). Null data counts as no bytes.
#[no_mangle]
pub unsafe extern "C" fn bk_adler32(adler: u32, data: *const u8, len: usize) -> u32 {
    match input(data, len, "data") {
        Ok(b) => adler32_update(adler, b),
        Err(_) => adler,
    }
}

/// Compresses `len` bytes at `data` in `format` (`BK_COMPRESS_RAW`, `_ZLIB` or `_GZIP`) at `level` 0 to 9 (6 is
/// the usual). The same bytes as Rust's `compress::deflate`. Free the result with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_deflate(
    data: *const u8,
    len: usize,
    format: u32,
    level: u32,
    out_data: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    bk_deflate_ctl(data, len, format, level, std::ptr::null(), out_data, out_len)
}

/// `bk_deflate` with a control (null: none): once its cancel flag is set (from any thread), the call stops with
/// `BK_ERR_CANCELLED` (`BK_COMPRESS_E_CANCELLED`). The control's threads are not used. The bytes are the same.
#[no_mangle]
pub unsafe extern "C" fn bk_deflate_ctl(
    data: *const u8,
    len: usize,
    format: u32,
    level: u32,
    control: *const BkControl,
    out_data: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    zrun(|| {
        let b = input(data, len, "data")?;
        let format = format_arg(format, false)?;
        if level > 9 {
            return Err(bad("the DEFLATE level is 0 to 9"));
        }
        let run = control_runner(control)?;
        let opts = DeflateOptions { level: level as u8, ..DeflateOptions::new(format) };
        let z = deflate_on(b, &opts, &run).map_err(cerr)?;
        bytes_out(z, out_data, out_len)
    })
}

/// Inflates `len` bytes at `data` in `format` (`BK_COMPRESS_RAW`, `_ZLIB`, `_GZIP` or `_AUTO`), giving at most
/// `max_output` bytes (0: 1 GiB) or a `BK_ERR_LIMIT`. Free the result with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_inflate(
    data: *const u8,
    len: usize,
    format: u32,
    max_output: u64,
    out_data: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    bk_inflate_ctl(data, len, format, max_output, std::ptr::null(), out_data, out_len)
}

/// `bk_inflate` with a control (null: none): once its cancel flag is set (from any thread), the call stops with
/// `BK_ERR_CANCELLED` (`BK_COMPRESS_E_CANCELLED`). The control's threads are not used. The bytes are the same.
#[no_mangle]
pub unsafe extern "C" fn bk_inflate_ctl(
    data: *const u8,
    len: usize,
    format: u32,
    max_output: u64,
    control: *const BkControl,
    out_data: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    zrun(|| {
        let b = input(data, len, "data")?;
        let format = format_arg(format, true)?;
        let mut limits = Limits::default();
        if max_output != 0 {
            limits.max_output = max_output;
        }
        let run = control_runner(control)?;
        let v = inflate_on(b, &InflateOptions { limits, ..InflateOptions::new(format) }, &run).map_err(cerr)?;
        bytes_out(v, out_data, out_len)
    })
}

/// The kind (`BK_COMPRESS_E_*`) and byte offset of this thread's last compress or zip error: `BK_OK` with them
/// when the last `bk_deflate`, `bk_inflate`, `bk_zip_*` call failed with one, else `BK_ERR_INVALID` (kind 0).
#[no_mangle]
pub unsafe extern "C" fn bk_compress_error(kind: *mut u32, offset: *mut u64) -> i32 {
    let e = ZERR.with(|z| z.get());
    crate::ffi_collide::put(kind, e.map_or(0, |e| e.0));
    crate::ffi_collide::put(offset, e.map_or(0, |e| e.1));
    if e.is_some() {
        BK_OK
    } else {
        BK_ERR_INVALID
    }
}

// ------------------------------------------------------------------ reading

/// Opens an archive from `len` bytes at `data` (copied). Options as `ZipLimits` text (`max_entries`,
/// `max_entry_size`, `max_total`; empty: the defaults).
#[no_mangle]
pub unsafe extern "C" fn bk_zip_reader_from_bytes(
    data: *const u8,
    len: usize,
    options: *const c_char,
    options_len: usize,
    out_reader: *mut *mut BkZipReader,
) -> i32 {
    zrun(|| {
        let b = input(data, len, "archive")?.to_vec();
        let limits = limits_arg(options, options_len)?;
        let src: Box<dyn Src> = Box::new(Cursor::new(b));
        adopt(ZipReader::new(src, &limits).map_err(cerr)?, out_reader)
    })
}

/// Opens the archive at `path` (the system's bytes); its entries' data is read from the file when asked for. Options as
/// `bk_zip_reader_from_bytes`'s.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_reader_open(
    path: *const c_char,
    path_len: usize,
    options: *const c_char,
    options_len: usize,
    out_reader: *mut *mut BkZipReader,
) -> i32 {
    bk_zip_reader_open_ctl(path, path_len, options, options_len, std::ptr::null(), out_reader)
}

/// `bk_zip_reader_open` with a control (null: none): once its cancel flag is set, listing the entries stops with
/// `BK_ERR_CANCELLED` (`BK_COMPRESS_E_CANCELLED`).
#[no_mangle]
pub unsafe extern "C" fn bk_zip_reader_open_ctl(
    path: *const c_char,
    path_len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
    out_reader: *mut *mut BkZipReader,
) -> i32 {
    zrun(|| {
        let p = path_arg(path, path_len)?;
        let limits = limits_arg(options, options_len)?;
        let run = control_runner(control)?;
        if run.cancelled() {
            return Err(cerr(CompressError::new(ErrorKind::Cancelled, 0, "cancelled")));
        }
        let f = std::fs::File::open(&p)
            .map_err(|e| cerr(CompressError::new(ErrorKind::Io, 0, format!("cannot open {}: {e}", p.display()))))?;
        let src: Box<dyn Src> = Box::new(std::io::BufReader::new(f));
        adopt(ZipReader::new_on(src, &limits, &run).map_err(cerr)?, out_reader)
    })
}

/// The archive as a whole.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_reader_info(reader: *const BkZipReader, info: *mut BkZipArchive) -> i32 {
    zrun(|| {
        let o = out(info, "the info")?;
        let s = find(&READERS, reader as usize, "zip reader")?;
        let r = lock(&s);
        let c = r.z.comment();
        *o = BkZipArchive {
            count: r.z.len(),
            zip64: r.z.is_zip64() as u8,
            prefix_len: r.z.prefix_len(),
            comment: c.as_ptr(),
            comment_len: c.len(),
        };
        Ok(BK_OK)
    })
}

/// Entry `index` (from 0).
#[no_mangle]
pub unsafe extern "C" fn bk_zip_reader_entry(reader: *const BkZipReader, index: usize, entry: *mut BkZipEntry) -> i32 {
    zrun(|| {
        let o = out(entry, "the entry")?;
        let s = find(&READERS, reader as usize, "zip reader")?;
        let r = lock(&s);
        let Some(e) = r.z.entries().get(index) else {
            return Err(bad(format!("no entry {index} (there are {})", r.z.len())));
        };
        let (n, c) = (&r.names[index], &r.comments[index]);
        *o = BkZipEntry {
            name: n.as_ptr() as *const c_char,
            name_len: n.len() - 1,
            raw_name: e.raw_name.as_ptr(),
            raw_name_len: e.raw_name.len(),
            method: e.method.number() as u32,
            flags: e.flags as u32,
            version_made_by: e.version_made_by as u32,
            version_needed: e.version_needed as u32,
            dos_date: e.time.date as u32,
            dos_time: e.time.time as u32,
            has_modified: e.modified.is_some() as u8,
            modified: e.modified.unwrap_or(0),
            crc32: e.crc32,
            compressed_size: e.compressed_size,
            size: e.size,
            offset: e.offset,
            internal_attributes: e.internal_attributes as u32,
            external_attributes: e.external_attributes,
            local_extra: e.local_extra.as_ptr(),
            local_extra_len: e.local_extra.len(),
            central_extra: e.central_extra.as_ptr(),
            central_extra_len: e.central_extra.len(),
            comment: c.as_ptr() as *const c_char,
            comment_len: c.len() - 1,
            is_dir: e.is_dir() as u8,
            encrypted: e.is_encrypted() as u8,
            zip64: e.zip64 as u8,
        };
        Ok(BK_OK)
    })
}

/// Finds the last entry named `name` (UTF-8, its decoded name): returns 1 with its index in `*index`, or 0 when
/// there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_reader_find(
    reader: *const BkZipReader,
    name: *const c_char,
    name_len: usize,
    index: *mut usize,
) -> i32 {
    zrun(|| {
        let n = std::str::from_utf8(input(name as *const u8, name_len, "name")?)
            .map_err(|_| bad("the name is not UTF-8"))?;
        let s = find(&READERS, reader as usize, "zip reader")?;
        let r = lock(&s);
        match r.z.index_of(n) {
            Some(i) => {
                crate::ffi_collide::put(index, i);
                Ok(1)
            }
            None => Ok(0),
        }
    })
}

/// Entry `index`'s data, inflated and checked (size and CRC-32). Free it with `bk_buffer_free`. Other methods
/// and encrypted entries fail with `BK_ERR_UNSUPPORTED`.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_reader_read(
    reader: *const BkZipReader,
    index: usize,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    bk_zip_reader_read_ctl(reader, index, std::ptr::null(), data, len)
}

/// `bk_zip_reader_read` with a control (null: none): once its cancel flag is set, inflating stops with
/// `BK_ERR_CANCELLED` (`BK_COMPRESS_E_CANCELLED`); the reader stays usable.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_reader_read_ctl(
    reader: *const BkZipReader,
    index: usize,
    control: *const BkControl,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    zrun(|| {
        let run = control_runner(control)?;
        let s = find(&READERS, reader as usize, "zip reader")?;
        let v = lock(&s).z.read_on(index, &run).map_err(cerr)?;
        bytes_out(v, data, len)
    })
}

/// Entry `index`'s data as stored (compressed, perhaps encrypted), for `bk_zip_writer_add_raw`. Free it with
/// `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_reader_raw(
    reader: *const BkZipReader,
    index: usize,
    data: *mut *mut u8,
    len: *mut usize,
) -> i32 {
    zrun(|| {
        let s = find(&READERS, reader as usize, "zip reader")?;
        let v = lock(&s).z.raw_data(index).map_err(cerr)?;
        bytes_out(v, data, len)
    })
}

/// Frees the reader (null is fine); the pointers its entries gave become invalid.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_reader_free(reader: *mut BkZipReader) -> i32 {
    if reader.is_null() {
        return BK_OK;
    }
    free_keep(&READERS, reader as usize, "zip reader")
}

/// How many zip readers are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_zip_reader_live_handles() -> usize {
    table(&READERS, |t| t.len())
}

// ------------------------------------------------------------------ writing

/// A new archive written in memory.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_writer_new(out_writer: *mut *mut BkZipWriter) -> i32 {
    zrun(|| {
        let o = out(out_writer, "the writer")?;
        *o = add(&WRITERS, Some(ZipWriter::new(Vec::new()))) as *mut BkZipWriter;
        Ok(BK_OK)
    })
}

fn with_writer<T>(
    writer: *const BkZipWriter,
    f: impl FnOnce(&mut ZipWriter<Vec<u8>>) -> Result<T, CompressError>,
) -> Result<T, i32> {
    let s = find(&WRITERS, writer as usize, "zip writer")?;
    let mut g = lock(&s);
    let Some(w) = g.as_mut() else { return Err(bad("the archive is finished already")) };
    f(w).map_err(cerr)
}

/// Adds an entry named `name` (UTF-8, unique) holding `len` bytes at `data`. Options as `EntryOptions` text
/// (`method` `"stored"` or `"deflated"`, `level`, `zip64` `"auto"` or `"always"`, `time` `[y, m, d, h, min, s]`,
/// `modified`, `attributes`, `comment`; empty: deflated at level 6).
#[no_mangle]
pub unsafe extern "C" fn bk_zip_writer_add(
    writer: *const BkZipWriter,
    name: *const c_char,
    name_len: usize,
    data: *const u8,
    len: usize,
    options: *const c_char,
    options_len: usize,
) -> i32 {
    bk_zip_writer_add_ctl(writer, name, name_len, data, len, options, options_len, std::ptr::null())
}

/// `bk_zip_writer_add` with a control (null: none): once its cancel flag is set, compressing the data stops with
/// `BK_ERR_CANCELLED` (`BK_COMPRESS_E_CANCELLED`) and nothing is added; the writer goes on as before.
#[no_mangle]
#[allow(clippy::too_many_arguments)] // the C ABI cannot group them; bk_zip_writer_add's 7 and the control
pub unsafe extern "C" fn bk_zip_writer_add_ctl(
    writer: *const BkZipWriter,
    name: *const c_char,
    name_len: usize,
    data: *const u8,
    len: usize,
    options: *const c_char,
    options_len: usize,
    control: *const BkControl,
) -> i32 {
    zrun(|| {
        let n = name_arg(name, name_len)?;
        let b = input(data, len, "data")?;
        let o = entry_opts(options, options_len)?;
        let run = control_runner(control)?;
        with_writer(writer, |w| w.add_on(n, b, &o, &run))?;
        Ok(BK_OK)
    })
}

/// Adds a directory (a `/` is added to the name when missing). Options as `bk_zip_writer_add`'s.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_writer_add_dir(
    writer: *const BkZipWriter,
    name: *const c_char,
    name_len: usize,
    options: *const c_char,
    options_len: usize,
) -> i32 {
    zrun(|| {
        let n = name_arg(name, name_len)?;
        let o = entry_opts(options, options_len)?;
        with_writer(writer, |w| w.add_dir(n, &o))?;
        Ok(BK_OK)
    })
}

/// Copies entry `index` of `reader` without recompressing it, everything about it kept; with a name
/// (`name_len` > 0) it is renamed.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_writer_add_raw(
    writer: *const BkZipWriter,
    reader: *const BkZipReader,
    index: usize,
    name: *const c_char,
    name_len: usize,
) -> i32 {
    zrun(|| {
        let n = opt_text(name, name_len, "name")?;
        let s = find(&READERS, reader as usize, "zip reader")?;
        let (e, raw) = {
            let mut r = lock(&s);
            let Some(e) = r.z.entries().get(index).cloned() else {
                return Err(bad(format!("no entry {index} (there are {})", r.z.len())));
            };
            let raw = r.z.raw_data(index).map_err(cerr)?;
            (e, raw)
        };
        with_writer(writer, |w| w.add_raw(&e, &raw, n))?;
        Ok(BK_OK)
    })
}

/// Sets the archive's comment (`len` bytes at `data`, at most 65 535).
#[no_mangle]
pub unsafe extern "C" fn bk_zip_writer_set_comment(writer: *const BkZipWriter, data: *const u8, len: usize) -> i32 {
    zrun(|| {
        let b = input(data, len, "comment")?;
        with_writer(writer, |w| w.set_comment(b))?;
        Ok(BK_OK)
    })
}

fn finish(writer: *const BkZipWriter, run: &crate::Runner) -> Result<Vec<u8>, i32> {
    let s = find(&WRITERS, writer as usize, "zip writer")?;
    if run.cancelled() {
        // before taking the writer: a cancelled save leaves it as it was
        return Err(cerr(CompressError::new(ErrorKind::Cancelled, 0, "cancelled")));
    }
    let w = lock(&s).take();
    let Some(w) = w else { return Err(bad("the archive is finished already")) };
    w.finish_on(run).map_err(cerr)
}

/// Finishes the archive (central directory and end records) and gives its bytes; free them with
/// `bk_buffer_free`. The writer can then only be freed.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_writer_finish(writer: *const BkZipWriter, data: *mut *mut u8, len: *mut usize) -> i32 {
    zrun(|| {
        out(data, "the data")?;
        out(len, "the length")?;
        bytes_out(finish(writer, &crate::Runner::new(1))?, data, len)
    })
}

/// Finishes the archive and writes it at `path` (the system's bytes; written beside it, then renamed onto it).
#[no_mangle]
pub unsafe extern "C" fn bk_zip_writer_save(writer: *const BkZipWriter, path: *const c_char, path_len: usize) -> i32 {
    bk_zip_writer_save_ctl(writer, path, path_len, std::ptr::null())
}

/// `bk_zip_writer_save` with a control (null: none): cancelled before the save starts, it fails with
/// `BK_ERR_CANCELLED` (`BK_COMPRESS_E_CANCELLED`) and the writer is as it was; cancelled while the central
/// directory is made, the archive is left unfinished (the writer can then only be freed) and no file is written.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_writer_save_ctl(
    writer: *const BkZipWriter,
    path: *const c_char,
    path_len: usize,
    control: *const BkControl,
) -> i32 {
    zrun(|| {
        let p = path_arg(path, path_len)?;
        let run = control_runner(control)?;
        let b = finish(writer, &run)?;
        crate::imaging::file::write_file(&p, &b).map_err(|e| cerr(CompressError::new(ErrorKind::Io, 0, e.message)))?;
        Ok(BK_OK)
    })
}

/// Frees the writer (null is fine), finished or not.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_writer_free(writer: *mut BkZipWriter) -> i32 {
    if writer.is_null() {
        return BK_OK;
    }
    free_keep(&WRITERS, writer as usize, "zip writer")
}

/// How many zip writers are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_zip_writer_live_handles() -> usize {
    table(&WRITERS, |t| t.len())
}

/// An entry's name as a relative path that stays inside the folder it is extracted to (`/` between parts, empty
/// and `.` parts dropped), into `buf` (up to `cap` bytes, not NUL-terminated; the full length in `*len`); names
/// with `..`, a leading `/`, a drive letter, a backslash or a control character fail with `BK_ERR_INVALID`.
#[no_mangle]
pub unsafe extern "C" fn bk_zip_safe_path(
    name: *const c_char,
    name_len: usize,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    zrun(|| {
        let n = std::str::from_utf8(input(name as *const u8, name_len, "name")?)
            .map_err(|_| bad("the name is not UTF-8"))?;
        let p = safe_path(n).map_err(cerr)?;
        copy_out(p.as_bytes(), buf, cap, len);
        Ok(BK_OK)
    })
}
