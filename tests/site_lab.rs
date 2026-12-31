//! The site_lab demo (`demos/web/site_lab.rs`) runs end to end in a temporary folder and gives the same files twice.
//! `python/tests/test_site_lab.py` checks that the Python and C demos write these same files.
#![cfg(feature = "html")]

#[allow(dead_code)] // the example's `main` and usage text are not called from here
#[path = "../demos/web/site_lab.rs"]
mod site_lab;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// A temporary folder of its own, removed when dropped.
struct Tmp(PathBuf);

impl Tmp {
    fn new(what: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("bk_site_lab_{what}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// All files in a folder and those in it, by their paths.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    let mut left = vec![dir.to_path_buf()];
    while let Some(d) = left.pop() {
        for e in fs::read_dir(d).unwrap() {
            let path = e.unwrap().path();
            if path.is_dir() {
                left.push(path);
            } else {
                all.insert(path.strip_prefix(dir).unwrap().to_path_buf(), fs::read(&path).unwrap());
            }
        }
    }
    all
}

#[test]
fn the_demo_writes_its_files_and_the_same_again() {
    let (a, b) = (Tmp::new("a"), Tmp::new("b"));
    let lines = site_lab::run(&a.0).unwrap();
    let want = [
        "site: 4 pages, 19 files, 48 links followed, 2 to other sites",
        "built again: 0 files written",
        "look: 4 pages on 3 screens, 4 texts too pale",
    ];
    assert_eq!(lines, want);
    let first = files(&a.0);
    let text = |name: &str| String::from_utf8(first[Path::new(name)].clone()).unwrap();
    assert_eq!(text("summary.txt"), lines.join("\n") + "\n");
    assert!(text("look.txt").contains("\n  too pale: p, 2.07, from .hours on line 13\n"));
    let guests = text("site/guests/index.html");
    assert!(guests.contains(">Bo &lt;script&gt;</h2>") && !guests.contains("steal"), "{guests}");
    site_lab::run(&b.0).unwrap();
    assert!(files(&b.0) == first, "a second run wrote other files");
}
