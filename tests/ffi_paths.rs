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

/// 1c1: the game layer's paths (themes, dock layouts are the UI's, tile layers, emitter configs, world files, audio
/// files and soundboards) take the system's bytes too.
#[cfg(unix)]
#[test]
fn game_files_with_names_that_are_not_utf8() {
    let dir = folder("game");
    unsafe {
        // A UI theme.
        let path = bytes_in(&dir, b"th\xe8me.txt", "thème.txt");
        let (p, n) = arg(&path);
        let mut t = std::mem::zeroed::<BkUiTheme>();
        ok(bk_ui_theme_default(&mut t));
        ok(bk_ui_theme_save(&t, p, n));
        assert!(exists(&path));
        let mut back = std::mem::zeroed::<BkUiTheme>();
        let mut line = 0;
        ok(bk_ui_theme_load(p, n, &mut line, &mut back));
        // A tile layer.
        let path = bytes_in(&dir, b"tuiles-\xe9.txt", "tuiles-é.txt");
        let (p, n) = arg(&path);
        let mut l = null_mut();
        ok(bk_tile_layer_new(3, 2, 16.0, 16.0, &mut l));
        ok(bk_tile_layer_save(l, p, n));
        let mut l2 = null_mut();
        ok(bk_tile_layer_load(p, n, &mut line, &mut l2));
        ok(bk_tile_layer_free(l));
        ok(bk_tile_layer_free(l2));
        // An emitter config.
        let path = bytes_in(&dir, b"\xe9tincelles.txt", "étincelles.txt");
        let (p, n) = arg(&path);
        let mut c = std::mem::zeroed::<BkEmitterConfig>();
        ok(bk_emitter_config_init(&mut c));
        ok(bk_emitter_config_save(&c, p, n));
        let mut c2 = std::mem::zeroed::<BkEmitterConfig>();
        ok(bk_emitter_config_load(p, n, &mut line, &mut c2));
        // A world file.
        let path = bytes_in(&dir, b"monde-\xe9.txt", "monde-é.txt");
        let (p, n) = arg(&path);
        let mut w = null_mut();
        ok(bk_ecs_world_new(&mut w));
        let mut e = 0;
        ok(bk_ecs_spawn(w, &mut e));
        ok(bk_ecs_world_save(w, p, n));
        let mut w2 = null_mut();
        ok(bk_ecs_world_new(&mut w2));
        let mut count = 0;
        ok(bk_ecs_world_load(w2, p, n, null_mut(), 0, &mut count, &mut line));
        assert_eq!(count, 1);
        ok(bk_ecs_world_free(w));
        ok(bk_ecs_world_free(w2));
    }
}

#[cfg(all(unix, feature = "audio"))]
#[test]
fn audio_files_with_names_that_are_not_utf8() {
    let dir = folder("audio");
    unsafe {
        let path = bytes_in(&dir, b"son-\xe9.wav", "son-é.wav");
        let (p, n) = arg(&path);
        let mut b = null_mut();
        ok(bk_audio_tone(BK_WAVE_SINE, 0.5, 440.0, 0.05, 8000, 0.5, &mut b));
        ok(bk_audio_save_wav(b, p, n, BK_WAV_PCM16));
        assert!(exists(&path));
        let mut back = null_mut();
        ok(bk_audio_decode_file(p, n, &mut back));
        let mut s = null_mut();
        ok(bk_audio_stream_open(p, n, &mut s));
        ok(bk_audio_stream_free(s));
        ok(bk_audio_buffer_free(back));
        ok(bk_audio_buffer_free(b));
        // A soundboard layout.
        let path = bytes_in(&dir, b"tableau-\xe9.json", "tableau-é.json");
        let (p, n) = arg(&path);
        let mut m = null_mut();
        ok(bk_mixer_new(8000, 1, &mut m));
        let mut board = null_mut();
        ok(bk_sound_board_new(m, b"b".as_ptr() as _, 1, &mut board));
        ok(bk_sound_board_save(board, p, n));
        let mut board2 = null_mut();
        ok(bk_sound_board_load(m, p, n, 0, &mut board2));
        ok(bk_sound_board_free(board));
        ok(bk_sound_board_free(board2));
        ok(bk_mixer_free(m));
        // Refused paths say why.
        assert_eq!(bk_audio_decode_file(b"a\0b".as_ptr() as _, 3, &mut back), BK_ERR_INVALID);
        assert!(message().contains("NUL"), "{}", message());
        assert_eq!(bk_audio_decode_file(null(), 0, &mut back), BK_ERR_INVALID);
        assert!(message().contains("empty"), "{}", message());
    }
}
