//! The kiln_design demo (`demos/num/kiln_design.rs`) runs end to end in a temporary folder, comes to the same kiln as ever, and gives the same
//! files twice. `python/tests/test_kiln_design.py` checks that the Python and C demos write these same files.

#[allow(dead_code)] // the example's `main` is not called from here
#[path = "../demos/num/kiln_design.rs"]
mod kiln_design;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

/// A temporary folder of its own, removed when dropped.
struct Tmp(PathBuf);

impl Tmp {
    fn new(what: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("bk_kiln_design_{what}_{}", std::process::id()));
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
fn the_demo_plans_a_kiln() {
    let (a, b) = (Tmp::new("a"), Tmp::new("b"));
    let lines = kiln_design::run(&a.0).unwrap();
    // a block of 90 by 80 less a chamber of 58 by 48 and eight grooves of 3 by 4 is 4320; the last time that the heating goes off is
    // at the very end, where there is no peak; three readings were made wrong; and both limits of the cheapest wall are reached
    let want = [
        "4320 square centimetres of brick, in 3982 triangles between 2292 points",
        "the wall loses 37.5 watts for a centimetre of height, the kiln 4.7 kilowatts",
        "it is hot after 1.6 hours, and then heats every 9.7 minutes: 21 peaks in the log, switched off 22 times",
        "it cools by half in 43 minutes at first and in 4.42 hours later; 3 readings are wrong",
        "it can be opened 18.6 hours after the firing, at 60 degrees",
        "cheapest wall: 9.8 cm of brick and 19.8 cm of fibre, 350 a square metre in five years",
        "its skin gets to 60 degrees, and the fibre to 850",
    ];
    assert_eq!(lines, want);
    let first = a.files();
    let names = "cooling.svg cost.png cost.svg holding.svg log.npy summary.txt wall.svg";
    assert_eq!(first.keys().map(String::as_str).collect::<Vec<_>>().join(" "), names);
    assert_eq!(first["summary.txt"], (lines.join("\n") + "\n").as_bytes());
    kiln_design::run(&b.0).unwrap();
    assert!(b.files() == first, "a second run wrote other files");
}
