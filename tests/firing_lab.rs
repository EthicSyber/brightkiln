//! The firing_lab demo (`demos/num/firing_lab.rs`) runs end to end in a temporary folder, finds what was put into its made-up log, and gives
//! the same files twice. `python/tests/test_firing_lab.py` checks that the Python and C demos write these same files.

#[allow(dead_code)] // the example's `main` is not called from here
#[path = "../demos/num/firing_lab.rs"]
mod firing_lab;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

/// A temporary folder of its own, removed when dropped.
struct Tmp(PathBuf);

impl Tmp {
    fn new(what: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("bk_firing_lab_{what}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        Tmp(p)
    }
    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let read = |p: PathBuf| (p.file_name().unwrap().to_string_lossy().into_owned(), fs::read(&p).unwrap());
        fs::read_dir(&self.0).unwrap().map(|e| read(e.unwrap().path())).collect()
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_demo_finds_what_is_in_the_log() {
    let (a, b) = (Tmp::new("a"), Tmp::new("b"));
    let lines = firing_lab::run(&a.0).unwrap();
    // put in: 3.5 degrees too many, a swing of 6 degrees every 16 minutes, half as hot every 130 ln 2 = 90.1 minutes, noise of 2 degrees
    // (less the mean of three, the square root of 2/3 of it)
    let want = [
        "thermometer 3 reads 3.23 to 3.60 degrees above the others (p < 0.001)",
        "it swings every 16.0 minutes, 5.8 degrees up and down",
        "it cools by half every 90.1 minutes (r squared 0.99995)",
        "it can be opened after 15.0 hours, at 60 degrees",
        "heat work: 110.7 minutes at 1040 degrees, 103.5 planned",
        "on the shelf it is 1032.2 to 1046.2 degrees",
        "the noise: 1.67 degrees, as a normal distribution has it",
    ];
    assert_eq!(lines, want);
    let first = a.files();
    let names = "cooling.svg firing.png firing.svg noise.svg readings.npy shelf.svg summary.txt swing.svg";
    assert_eq!(first.keys().map(String::as_str).collect::<Vec<_>>().join(" "), names);
    assert_eq!(first["summary.txt"], (lines.join("\n") + "\n").as_bytes());
    firing_lab::run(&b.0).unwrap();
    assert!(b.files() == first, "a second run wrote other files");
}
