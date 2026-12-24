//! The image_editor demo (`demos/editor/image_editor.rs`) runs its script end to end in a temporary folder, with the
//! same files on one thread and on all of them. `python/tests/test_image_editor.py` checks that the Python and C
//! demos write these same files.

#[allow(dead_code)] // the example's `main` and usage text are not called from here
#[path = "../demos/editor/image_editor.rs"]
mod image_editor;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bk_image_editor_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    d
}

/// The pictures and documents under `root` (not the settings, whose recent files name the folder).
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for e in fs::read_dir(root).unwrap() {
        let p = e.unwrap().path();
        if p.is_file() {
            out.insert(p.file_name().unwrap().to_string_lossy().into_owned(), fs::read(&p).unwrap());
        }
    }
    out
}

#[test]
fn the_demo_script_runs_and_the_thread_count_changes_nothing() {
    let (a, b) = (temp("one"), temp("all"));
    let r = image_editor::scripted(&a, 1).unwrap();
    assert_eq!(r.screenshots.len(), 6);
    assert!(r.quit, "{:?}", r.notes);
    let names: Vec<String> = files(&a).into_keys().collect();
    assert_eq!(
        names,
        [
            "01-new.png",
            "02-sky.png",
            "03-blur-preview.png",
            "04-hills.png",
            "05-adjusted.png",
            "06-info.png",
            "landscape.bkimage",
            "landscape.png"
        ]
    );
    for f in ["settings.txt", "layout.txt", "browser.txt", "places.txt"] {
        assert!(a.join("settings").join(f).is_file(), "{f}");
    }
    // the document: a background, the sky, the sun, the hills in a group, the adjustment
    let doc = brightkiln::imaging::doc::open(a.join("landscape.bkimage"), &Default::default()).unwrap().document;
    let names: Vec<String> = doc.layers().iter().map(|l| l.name.clone()).collect();
    assert_eq!(names, ["Background", "Sky", "Sun", "Group 1", "Hue/Saturation"]);
    let flat = brightkiln::imaging::open(a.join("landscape.png"), &Default::default()).unwrap();
    assert_eq!((flat.raster.width(), flat.raster.height()), (480, 320));
    image_editor::scripted(&b, 0).unwrap();
    assert!(files(&a) == files(&b), "the same files on one thread and on all");
    let _ = fs::remove_dir_all(&a);
    let _ = fs::remove_dir_all(&b);
}
