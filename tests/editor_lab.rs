//! The editor_lab demo (`examples/editor_lab.rs`) runs end to end in a temporary folder, and gives the same files
//! with one thread and with all of them (its document's files too, 1b1). `python/tests/test_editor_lab.py` checks that the Python and C demos write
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

/// Every file under `root`, by its path relative to it (with `/`).
fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                out.insert(rel, fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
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
    assert_eq!(
        ta.keys().collect::<Vec<_>>(),
        [
            "archive/copy.zip",
            "archive/lab.zip",
            "document/deep.png",
            "document/flat.png",
            "document/part.png",
            "document/plain.png",
            "document/summary.txt",
            "files/layers/01-sky.png",
            "files/layers/02-sun.png",
            "files/layers/03-stripes.png",
            "files/layers/04-far hill.png",
            "files/layers/05-near hill.png",
            "files/preview.png",
            "files/scene.bkimage",
            "files/scene.jpg",
        ]
    );
    let n = lines.len();
    assert!(lines[n - 8].starts_with("scene.bkimage: ") && lines[n - 8].ends_with(" bytes, read back equal"));
    assert_eq!(
        lines[n - 7..n - 4],
        ["preview: 256x160", "imported flat.png: 1 layer \"Background\", 320x200, 8-bit", "layers: 5 files"]
    );
    assert!(lines[n - 4].starts_with("lab.zip: 10 entries, "), "{lines:?}");
    assert_eq!(lines[n - 3..n - 1], ["read back: 8 files match", "safe paths: 10 of 10"]);
    assert!(lines[n - 1].starts_with("copy.zip: 9 entries, "), "{lines:?}");
    assert!(ta == tb, "the files differ between one thread and all");
    // the files are what the library gives
    let doc = editor_lab::build().unwrap();
    let flat = brightkiln::imaging::open(a.0.join("document/flat.png"), &Default::default()).unwrap().raster;
    let want = doc.flatten(&Default::default()).unwrap();
    assert_eq!(flat.convert(want.format(), &Default::default()).unwrap().to_bytes(), want.to_bytes());
    // the archive holds the files, and its copy the same data with one name changed (1b2a)
    use brightkiln::compress::zip::{ZipLimits, ZipReader};
    let lab = &ta["archive/lab.zip"];
    let mut r = ZipReader::from_bytes(lab, &ZipLimits::default()).unwrap();
    assert_eq!(r.read_name("files/scene.bkimage").unwrap(), ta["files/scene.bkimage"]);
    assert_eq!(r.read_name("files/layers/04-far hill.png").unwrap(), ta["files/layers/04-far hill.png"]);
    let mut c = ZipReader::from_bytes(&ta["archive/copy.zip"], &ZipLimits::default()).unwrap();
    assert_eq!(c.entries()[8].name, "notes/uber.txt");
    assert_eq!(c.read(8).unwrap(), r.read_name("notes/über.txt").unwrap());
}
