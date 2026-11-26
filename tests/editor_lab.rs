//! The editor_lab demo (`examples/editor_lab.rs`) runs end to end in a temporary folder, and gives the same files
//! with one thread and with all of them. `python/tests/test_editor_lab.py` checks that the Python and C demos write
//! these same files.

#[allow(dead_code)] // the example's `main` and usage text are not called from here
#[path = "../examples/editor_lab.rs"]
mod editor_lab;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A temporary folder of its own, removed when dropped.
struct Tmp(PathBuf);

impl Tmp {
    fn new(what: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("bk_editor_lab_{what}_{}_{n}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for e in fs::read_dir(root.join("document")).unwrap() {
        let p = e.unwrap().path();
        out.insert(p.file_name().unwrap().to_string_lossy().into_owned(), fs::read(&p).unwrap());
    }
    out
}

#[test]
fn the_demo_runs_and_the_thread_count_changes_nothing() {
    let (a, b) = (Tmp::new("one"), Tmp::new("all"));
    let lines = editor_lab::run(&a.0, 1).unwrap();
    assert_eq!(lines[0], "canvas 320x200, 8-bit, 7 layers");
    assert!(lines.contains(&"3 pixels \"stripes\" multiply 0.500 clipped".to_string()), "{lines:?}");
    assert!(lines.contains(&"  5 pixels \"far hill\" normal 1.000 masked".to_string()), "{lines:?}");
    assert!(lines.contains(&"hiding warm changed 2 tiles".to_string()));
    assert!(lines.contains(&"renderer: 4 tiles drawn, 2 kept".to_string()));
    editor_lab::run(&b.0, 0).unwrap();
    let (ta, tb) = (tree(&a.0), tree(&b.0));
    assert_eq!(ta.keys().collect::<Vec<_>>(), ["deep.png", "flat.png", "part.png", "plain.png", "summary.txt"]);
    assert!(ta == tb, "the files differ between one thread and all");
    // the files are what the library gives
    let doc = editor_lab::build().unwrap();
    let flat = brightkiln::imaging::open(a.0.join("document/flat.png"), &Default::default()).unwrap().raster;
    let want = doc.flatten(&Default::default()).unwrap();
    assert_eq!(flat.convert(want.format(), &Default::default()).unwrap().to_bytes(), want.to_bytes());
}
