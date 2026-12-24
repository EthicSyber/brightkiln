//! The text_lab demo (`demos/text/text_lab.rs`) runs end to end in a temporary folder, with bk_sans alone and with a
//! font file added, and gives the same files twice. `python/tests/test_text_lab.py` checks that the Python and C
//! demos write these same files.

#[allow(dead_code)] // the example's `main` and usage text are not called from here
#[path = "../demos/text/text_lab.rs"]
mod text_lab;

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
        let p = std::env::temp_dir().join(format!("bk_text_lab_{what}_{}_{n}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Every file under a folder, by path.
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

fn dejavu() -> Vec<u8> {
    fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/assets/DejaVuSans.ttf")).unwrap()
}

#[test]
fn the_demo_writes_its_files_and_the_same_again() {
    let (a, b) = (Tmp::new("a"), Tmp::new("b"));
    let lines = text_lab::run(&a.0, None).unwrap();
    assert_eq!(lines[0], "fonts: bk_sans");
    assert!(lines.contains(&"glyphs: 21 drawn from their bitmaps, the same pixels as the engine's".to_string()));
    let files = tree(&a.0);
    assert_eq!(files.len(), 23, "{:?}", files.keys().collect::<Vec<_>>());
    assert_eq!(files["glyphs/own.png"], files["glyphs/engine.png"]);
    assert_eq!(String::from_utf8_lossy(&files["summary.txt"]), lines.join("\n") + "\n");
    text_lab::run(&b.0, None).unwrap();
    assert!(tree(&b.0) == files, "a second run wrote other files");
}

#[test]
fn a_font_file_changes_the_serif_span_and_the_text_layers() {
    let (a, b) = (Tmp::new("plain"), Tmp::new("font"));
    text_lab::run(&a.0, None).unwrap();
    let lines = text_lab::run(&b.0, Some(&dejavu())).unwrap();
    assert_eq!(lines[0], "fonts: bk_sans, and DejaVu Sans (faces: 1) as serif and the fallback");
    let (x, y) = (tree(&a.0), tree(&b.0));
    let changed: Vec<&String> = x.keys().filter(|n| x[*n] != y[*n]).collect();
    assert_eq!(changed, ["layers/flat.png", "layers/layers.txt", "layers/text.bkimage", "styles.png", "summary.txt"]);
}

#[test]
fn a_file_that_is_not_a_font_is_an_error() {
    let a = Tmp::new("bad");
    let e = text_lab::run(&a.0, Some(b"not a font")).unwrap_err();
    assert!(e.starts_with("the font: "), "{e}");
}
