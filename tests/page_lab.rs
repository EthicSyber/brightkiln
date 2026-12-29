//! The page_lab demo (`demos/web/page_lab.rs`) runs end to end in a temporary folder and gives the same files twice.
//! `python/tests/test_page_lab.py` checks that the Python and C demos write these same files.
#![cfg(feature = "html")]

#[allow(dead_code)] // the example's `main` and usage text are not called from here
#[path = "../demos/web/page_lab.rs"]
mod page_lab;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// A temporary folder of its own, removed when dropped.
struct Tmp(PathBuf);

impl Tmp {
    fn new(what: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("bk_page_lab_{what}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let entries = fs::read_dir(dir).unwrap().map(|e| e.unwrap());
    entries.map(|e| (e.file_name().into_string().unwrap(), fs::read(e.path()).unwrap())).collect()
}

const PAGE: &[u8] = include_bytes!("../demos/web/page.html");

#[test]
fn the_demo_writes_its_files_and_the_same_again() {
    let (a, b) = (Tmp::new("a"), Tmp::new("b"));
    let address = "https://kiln.example/cafe/index.html";
    let lines = page_lab::run(&a.0, PAGE, address).unwrap();
    assert!(
        lines.contains(&"clean: 1 scripts and 2 handlers out, the same page when read again".to_string()),
        "{lines:?}"
    );
    let first = files(&a.0);
    assert_eq!(first.len(), 10, "{:?}", first.keys().collect::<Vec<_>>());
    assert_eq!(String::from_utf8_lossy(&first["summary.txt"]), lines.join("\n") + "\n");
    page_lab::run(&b.0, PAGE, address).unwrap();
    assert!(files(&b.0) == first, "a second run wrote other files");
}

#[test]
fn an_address_that_is_none_is_an_error() {
    assert!(page_lab::run(&Tmp::new("bad").0, PAGE, "kiln.example").is_err());
}
