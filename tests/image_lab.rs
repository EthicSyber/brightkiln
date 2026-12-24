//! The image_lab demo (`demos/imaging/image_lab.rs`) runs end to end in a temporary folder, and gives the same files
//! with one thread and with all of them. `python/tests/test_image_lab.py` checks that the Python and C demos write
//! these same files.

#[allow(dead_code)] // the example's `main` and usage text are not called from here
#[path = "../demos/imaging/image_lab.rs"]
mod image_lab;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A temporary folder of its own (a counter as well as the process id: tests run on threads of one process),
/// removed when dropped.
struct Tmp(PathBuf);

impl Tmp {
    fn new(what: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("bk_image_lab_{what}_{}_{n}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Every file but those in `cancelled/` (timing decides how many it holds), by path.
fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                if !rel.starts_with("cancelled/") {
                    out.insert(rel, fs::read(&p).unwrap());
                }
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
    let lines = image_lab::run(&a.0, 1).unwrap();
    assert_eq!(lines.len(), 9 + 3 + 6 + 2);
    assert_eq!(lines.last().unwrap(), "batch: 8 items: 8 done");
    assert!(lines.contains(&"pipeline: auto_orient > resize > unsharp_mask > overlay, 64x43".to_string()));
    image_lab::run(&b.0, 0).unwrap();
    let (ta, tb) = (tree(&a.0), tree(&b.0));
    assert_eq!(ta.len(), 35, "{:?}", ta.keys().collect::<Vec<_>>());
    assert_eq!(ta.keys().collect::<Vec<_>>(), tb.keys().collect::<Vec<_>>());
    for (k, v) in &ta {
        assert!(tb[k] == *v, "{k} differs between one thread and all");
    }
    // the cancelled run left only finished files
    for t in [&a, &b] {
        let n = fs::read_dir(t.0.join("cancelled")).unwrap().count();
        assert!((2..8).contains(&n), "{n} files in cancelled/");
    }
}

#[test]
fn running_again_into_the_same_folder_gives_the_same_files() {
    let t = Tmp::new("again");
    image_lab::run(&t.0, 2).unwrap();
    let first = tree(&t.0);
    image_lab::run(&t.0, 2).unwrap();
    assert_eq!(tree(&t.0), first);
}
