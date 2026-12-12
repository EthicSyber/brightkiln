//! Paths through the C API as the system's bytes: a name that is not UTF-8 goes through image files, documents,
//! data files and archives, and comes back as the same bytes, where the file system takes such names (Linux's do;
//! macOS's APFS and HFS+ take UTF-8 only, so there the same tests use UTF-8 names that are not ASCII); a NUL inside,
//! an empty path and a null pointer are refused with their own messages.

use brightkiln::*;
use std::os::raw::c_char;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

fn message() -> String {
    let mut buf = vec![0u8; 1024];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn ok(code: i32) {
    assert_eq!(code, BK_OK, "{}", message());
}

/// A fresh folder for one test.
fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bk_ffi_paths_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `dir` joined with `raw` as the bytes C passes, where the file system takes a name that is not UTF-8; else
/// joined with `utf8` (macOS refuses other names: "Illegal byte sequence").
#[cfg(unix)]
fn bytes_in(dir: &std::path::Path, raw: &[u8], utf8: &str) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    let join = |name: &[u8]| {
        let mut b = dir.as_os_str().as_bytes().to_vec();
        b.push(b'/');
        b.extend_from_slice(name);
        b
    };
    let probe = join(b"probe-\xe9");
    let p = std::path::Path::new(std::ffi::OsStr::from_bytes(&probe));
    if std::fs::write(p, b"").is_ok() {
        std::fs::remove_file(p).unwrap();
        join(raw)
    } else {
        join(utf8.as_bytes())
    }
}

#[cfg(unix)]
fn exists(b: &[u8]) -> bool {
    use std::os::unix::ffi::OsStrExt;
    std::path::Path::new(std::ffi::OsStr::from_bytes(b)).is_file()
}

fn arg(b: &[u8]) -> (*const c_char, usize) {
    (b.as_ptr() as *const c_char, b.len())
}

#[cfg(unix)]
#[test]
fn image_files_with_names_that_are_not_utf8() {
    let dir = folder("image");
    // "café" in Latin-1: é is the single byte 0xE9, which is not UTF-8.
    let path = bytes_in(&dir, b"caf\xe9.png", "café.png");
    let f = BkImgPixelFormat { mode: 2, depth: 0, space: 0 };
    let px: Vec<u8> = (0..4 * 3 * 3).map(|i| (i * 7) as u8).collect();
    let mut r = null_mut();
    ok(unsafe { bk_img_raster_from_bytes(4, 3, &f, px.as_ptr(), px.len(), 0, &mut r) });
    let (p, n) = arg(&path);
    ok(unsafe { bk_img_save(p, n, r, null(), null(), 0, null()) });
    assert!(exists(&path));
    let mut d = BkImgDecoded { raster: null_mut(), meta: null_mut(), format: 0 };
    ok(unsafe { bk_img_open(p, n, null(), 0, null(), &mut d) });
    let mut back = vec![0u8; px.len()];
    ok(unsafe { bk_img_raster_read(d.raster, null(), &f, back.as_mut_ptr(), back.len(), 0) });
    assert_eq!(back, px);
    for h in [r, d.raster] {
        ok(unsafe { bk_img_raster_free(h) });
    }
    ok(unsafe { bk_img_meta_free(d.meta) });
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn documents_data_and_archives_with_names_that_are_not_utf8() {
    let dir = folder("files");

    let doc_path = bytes_in(&dir, b"\xff\xfe layers.bkimage", "ÿþ layers.bkimage");
    let mut doc = null_mut();
    ok(unsafe { bk_img_doc_new(5, 4, 0, &mut doc) });
    let (p, n) = arg(&doc_path);
    ok(unsafe { bk_img_doc_save(doc, p, n, null(), 0, null()) });
    let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
    ok(unsafe { bk_img_doc_open(p, n, null(), 0, null(), &mut l) });
    let (mut w, mut h, mut depth) = (0, 0, 9);
    ok(unsafe { bk_img_doc_info(l.doc, &mut w, &mut h, &mut depth) });
    assert_eq!((w, h), (5, 4));
    ok(unsafe { bk_img_doc_free(doc) });
    ok(unsafe { bk_img_doc_free(l.doc) });

    let data_path = bytes_in(&dir, b"d\xe9j\xe0.json", "déjà.json");
    let json = br#"{"a":[1,2]}"#;
    let mut d = null_mut();
    ok(unsafe { bk_data_parse(BK_DATA_JSON, json.as_ptr(), json.len(), null(), &mut d) });
    let mut root = 0;
    ok(unsafe { bk_data_root(d, &mut root) });
    let (p, n) = arg(&data_path);
    ok(unsafe { bk_data_save(d, root, BK_DATA_JSON, p, n, null()) });
    let mut d2 = null_mut();
    ok(unsafe { bk_data_load(BK_DATA_JSON, p, n, null(), &mut d2) });
    let mut len = 0;
    ok(unsafe { bk_data_root(d2, &mut root) });
    ok(unsafe { bk_data_write(d2, root, BK_DATA_JSON, null(), null_mut(), 0, &mut len) });
    let mut buf = vec![0u8; len];
    ok(unsafe { bk_data_write(d2, root, BK_DATA_JSON, null(), buf.as_mut_ptr(), len, &mut len) });
    assert_eq!(buf, json);
    ok(unsafe { bk_data_doc_free(d) });
    ok(unsafe { bk_data_doc_free(d2) });

    let zip_path = bytes_in(&dir, b"\x80.zip", "€.zip");
    let mut zw = null_mut();
    ok(unsafe { bk_zip_writer_new(&mut zw) });
    let (name, body) = (b"hello.txt", b"kiln");
    ok(unsafe { bk_zip_writer_add(zw, name.as_ptr() as _, name.len(), body.as_ptr(), body.len(), null(), 0) });
    let (p, n) = arg(&zip_path);
    ok(unsafe { bk_zip_writer_save(zw, p, n) });
    ok(unsafe { bk_zip_writer_free(zw) });
    let mut zr = null_mut();
    ok(unsafe { bk_zip_reader_open(p, n, null(), 0, &mut zr) });
    let (mut data, mut len) = (null_mut(), 0);
    ok(unsafe { bk_zip_reader_read(zr, 0, &mut data, &mut len) });
    assert_eq!(unsafe { std::slice::from_raw_parts(data, len) }, body);
    unsafe { bk_buffer_free(data, len) };
    ok(unsafe { bk_zip_reader_free(zr) });

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn refused_paths_say_why() {
    let px = [0u8; 3];
    let f = BkImgPixelFormat { mode: 2, depth: 0, space: 0 };
    let mut r = null_mut();
    ok(unsafe { bk_img_raster_from_bytes(1, 1, &f, px.as_ptr(), px.len(), 0, &mut r) });
    let nul = b"a\0b.png";
    let (p, n) = arg(nul);
    assert_eq!(unsafe { bk_img_save(p, n, r, null(), null(), 0, null()) }, BK_ERR_INVALID);
    assert_eq!(message(), "the path holds a NUL byte");
    assert_eq!(unsafe { bk_img_save(null(), 4, r, null(), null(), 0, null()) }, BK_ERR_NULL);
    assert_eq!(message(), "the path is null");
    assert_eq!(unsafe { bk_img_save(p, 0, r, null(), null(), 0, null()) }, BK_ERR_INVALID);
    assert_eq!(message(), "the path is empty");
    ok(unsafe { bk_img_raster_free(r) });

    let mut d = null_mut();
    assert_eq!(unsafe { bk_data_load(BK_DATA_JSON, p, n, null(), &mut d) }, BK_ERR_INVALID);
    assert_eq!(message(), "the path holds a NUL byte");
    let mut zr = null_mut();
    assert_eq!(unsafe { bk_zip_reader_open(null(), 3, null(), 0, &mut zr) }, BK_ERR_NULL);
}
