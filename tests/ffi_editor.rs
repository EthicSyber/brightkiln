//! The editor from C (0.34): `bk_editor_run_script` against the Rust `run_script`, the options' checks,
//! `bk_editor_run` without a window, the merges and groups and the history's state on a document handle, and
//! closable tabs.

use brightkiln::*;
use std::os::raw::c_char;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

fn ok(rc: i32) {
    assert_eq!(rc, BK_OK, "{}", last());
}

fn last() -> String {
    let n = unsafe { bk_last_error_message(null_mut(), 0) };
    let mut b = vec![0u8; n];
    unsafe { bk_last_error_message(b.as_mut_ptr(), n) };
    String::from_utf8_lossy(&b).into_owned()
}

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bk_ffi_editor_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

const SCRIPT: &str = "brightkiln editor script 1
size 640 400
command file.new
set dialog.width \"40\"
set dialog.height \"30\"
answer 1
command layer.new
screenshot \"shot.png\"
";

#[test]
fn scripts_run_through_c_as_from_rust() {
    let dir = temp("script");
    let o_dir = dir.join("c");
    let os = o_dir.to_str().unwrap();
    unsafe {
        let mut o = std::mem::zeroed::<BkEditorOptions>();
        ok(bk_editor_options_defaults(&mut o));
        assert_eq!((o.width, o.height, o.scale, o.platform), (1280, 800, 1.0, BK_EDITOR_PLATFORM_NATIVE));
        o.platform = BK_EDITOR_PLATFORM_OTHER;
        o.threads = 2;
        o.out = os.as_ptr() as *const c_char;
        o.out_len = os.len();
        let mut r = BkEditorReport::default();
        ok(bk_editor_run_script(SCRIPT.as_ptr() as *const c_char, SCRIPT.len(), &o, &mut r));
        assert_eq!(r, BkEditorReport { lines: 7, screenshots: 1, quit: 0 });
        // the same from Rust
        let ro = editor::ScriptOptions { out: dir.join("rust"), ..Default::default() };
        let rr = editor::run_script(SCRIPT, &ro).unwrap();
        assert_eq!(rr.lines, 7);
        let a = std::fs::read(o_dir.join("shot.png")).unwrap();
        let b = std::fs::read(dir.join("rust/shot.png")).unwrap();
        assert_eq!(a, b, "the same screenshot");
        assert!(o_dir.join("settings/settings.txt").is_file());
        // errors: a bad line, no options, no output folder, a bad platform, a bad size
        let bad = "brightkiln editor script 1\nwave\n";
        assert_eq!(bk_editor_run_script(bad.as_ptr() as *const c_char, bad.len(), &o, null_mut()), BK_ERR_INVALID);
        assert!(last().contains("line 2"), "{}", last());
        assert!(bk_editor_run_script(SCRIPT.as_ptr() as *const c_char, SCRIPT.len(), null(), null_mut()) < 0);
        let mut no_out = o;
        no_out.out_len = 0;
        assert!(bk_editor_run_script(SCRIPT.as_ptr() as *const c_char, SCRIPT.len(), &no_out, null_mut()) < 0);
        let mut p = o;
        p.platform = 9;
        assert!(bk_editor_run_script(SCRIPT.as_ptr() as *const c_char, SCRIPT.len(), &p, null_mut()) < 0);
        let mut s = o;
        s.width = 0;
        assert!(bk_editor_run_script(SCRIPT.as_ptr() as *const c_char, SCRIPT.len(), &s, null_mut()) < 0);
        assert!(bk_editor_options_defaults(null_mut()) < 0);
        // 0.36: struct_size, the dialogs' folder root, thumbnail cache, UTC offset and places
        assert_eq!(o.struct_size, std::mem::size_of::<BkEditorOptions>());
        assert_eq!((o.files_root_len, o.thumbnail_cache_len, o.utc_offset, o.places_len), (0, 0, BK_UTC_LOCAL, 0));
        for size in [0, o.struct_size - 1, o.struct_size + 8] {
            let mut z = o;
            z.struct_size = size;
            assert_eq!(
                bk_editor_run_script(SCRIPT.as_ptr() as *const c_char, SCRIPT.len(), &z, null_mut()),
                BK_ERR_INVALID
            );
            assert!(last().contains("struct_size"), "{}", last());
        }
        for off in [93_601, -93_601, i32::MIN + 1] {
            let mut z = o;
            z.utc_offset = off;
            assert_eq!(
                bk_editor_run_script(SCRIPT.as_ptr() as *const c_char, SCRIPT.len(), &z, null_mut()),
                BK_ERR_INVALID
            );
        }
        let bad_places = r#"[{"name": "x", "path": "/x", "kind": "attic"}]"#;
        let mut z = o;
        (z.places, z.places_len) = (bad_places.as_ptr() as *const c_char, bad_places.len());
        assert_eq!(
            bk_editor_run_script(SCRIPT.as_ptr() as *const c_char, SCRIPT.len(), &z, null_mut()),
            BK_ERR_INVALID
        );
        assert!(last().contains("attic"), "{}", last());
        let root = dir.join("root");
        let cache = dir.join("thumbs");
        std::fs::create_dir_all(&root).unwrap();
        let (rs, cs) = (root.to_str().unwrap(), cache.to_str().unwrap());
        // (`{:?}` quotes a path for JSON: Windows' separators need escaping)
        let places = format!(r#"[{{"name": "Root", "path": {rs:?}, "kind": "bookmark"}}]"#);
        let mut z = o;
        (z.files_root, z.files_root_len) = (rs.as_ptr() as *const c_char, rs.len());
        (z.thumbnail_cache, z.thumbnail_cache_len) = (cs.as_ptr() as *const c_char, cs.len());
        (z.places, z.places_len) = (places.as_ptr() as *const c_char, places.len());
        z.utc_offset = -5 * 3600;
        let mut r = BkEditorReport::default();
        ok(bk_editor_run_script(SCRIPT.as_ptr() as *const c_char, SCRIPT.len(), &z, &mut r));
        assert_eq!(r.lines, 7);
        if !cfg!(feature = "window") {
            assert_eq!(bk_editor_run(&o, null(), null(), 0), BK_ERR_UNSUPPORTED);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn merges_groups_and_the_state_through_c() {
    unsafe {
        let mut doc = null_mut();
        ok(bk_img_doc_new(8, 8, BK_IMG_DEPTH_U8, &mut doc));
        ok(bk_img_doc_history_on(doc, null()));
        let new = |name: &str| BkImgNewLayer {
            parent: 0,
            index: 0,
            name: name.as_ptr() as *const c_char,
            name_len: name.len(),
        };
        let (mut a, mut b) = (0u64, 0u64);
        ok(bk_img_doc_add_group(doc, &new("a"), 0, &mut a));
        ok(bk_img_doc_add_group(doc, &new("b"), 0, &mut b));
        let mut s0 = 0u64;
        ok(bk_img_doc_state(doc, &mut s0));
        let ids = [a, b];
        let name = "pair";
        let mut g = 0u64;
        ok(bk_img_doc_group_layers(doc, ids.as_ptr(), 2, name.as_ptr() as *const c_char, name.len(), &mut g));
        let mut s1 = 0u64;
        ok(bk_img_doc_state(doc, &mut s1));
        assert_ne!(s0, s1);
        ok(bk_img_doc_ungroup(doc, g));
        assert_eq!(bk_img_doc_ungroup(doc, 999), BK_ERR_INVALID, "no such layer");
        let mut m = 0u64;
        ok(bk_img_doc_merge(doc, ids.as_ptr(), 2, name.as_ptr() as *const c_char, name.len(), &mut m));
        let mut count = 0usize;
        ok(bk_img_doc_ids(doc, null_mut(), 0, &mut count));
        assert_eq!(count, 1);
        assert_eq!(bk_img_doc_undo(doc), 1);
        ok(bk_img_doc_merge_down(doc, a, &mut m));
        assert_eq!(bk_img_doc_undo(doc), 1);
        ok(bk_img_doc_merge_visible(doc, null_mut()));
        assert_eq!(bk_img_doc_undo(doc), 1);
        ok(bk_img_doc_flatten_layers(doc, &mut m));
        assert_eq!(bk_img_doc_undo(doc), 1);
        assert!(bk_img_doc_merge(doc, ids.as_ptr(), 0, null(), 0, null_mut()) < 0, "no layers");
        assert!(bk_img_doc_group_layers(doc, null(), 1, null(), 0, null_mut()) < 0, "null ids");
        assert!(bk_img_doc_state(doc, null_mut()) < 0);
        ok(bk_img_doc_free(doc));
    }
}

#[test]
fn tabs_are_made_closable_through_c() {
    unsafe {
        let mut ui = null_mut();
        ok(bk_ui_new(320, 240, &mut ui));
        let mut tabs = 0u32;
        ok(bk_ui_add_tabs(ui, BK_UI_ROOT, &mut tabs));
        let mut page = 0u32;
        ok(bk_ui_add_column(ui, tabs, &mut page));
        assert_eq!(bk_ui_tab_closable(ui, page), 0);
        ok(bk_ui_set_tab_closable(ui, page, 1));
        assert_eq!(bk_ui_tab_closable(ui, page), 1);
        assert!(bk_ui_set_tab_closable(ui, tabs, 1) < 0, "not a page");
        ok(bk_ui_free(ui));
    }
}
