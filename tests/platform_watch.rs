//! Folders watched through the system (0.36 4a2): each kind of change is told, a folder's end too, and the browser's
//! `Watcher` built on it finds what changed long before it would have read the folder again.

use brightkiln::imaging::browse::{Change, Filter, ListOptions, Listing, Watcher};
use brightkiln::platform::FolderWatch;
use brightkiln::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LONG: Duration = Duration::from_secs(20);

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let p = std::env::temp_dir().join(format!("bk_watch_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Waits until nothing more is told of what was done.
fn settle(w: &FolderWatch) {
    while w.wait(Duration::from_millis(400)) {}
}

#[test]
fn every_kind_of_change_is_told() {
    let t = Temp::new("kinds");
    std::fs::create_dir(t.0.join("sub")).unwrap();
    let w = FolderWatch::new(&t.0).unwrap();
    settle(&w); // (macOS may tell of the folder's own making)
    assert!(!w.changed() && w.is_live());
    let f = t.0.join("a.txt");
    type Step<'a> = (&'a str, Box<dyn Fn() + 'a>);
    let steps: Vec<Step> = vec![
        ("make", Box::new(|| std::fs::write(&f, b"1").unwrap())),
        ("write", Box::new(|| std::fs::write(&f, b"22").unwrap())),
        ("rename", Box::new(|| std::fs::rename(&f, t.0.join("b.txt")).unwrap())),
        ("move out", Box::new(|| std::fs::rename(t.0.join("b.txt"), t.0.join("sub").join("b.txt")).unwrap())),
        ("move in", Box::new(|| std::fs::rename(t.0.join("sub").join("b.txt"), &f).unwrap())),
        ("remove", Box::new(|| std::fs::remove_file(&f).unwrap())),
        ("a folder", Box::new(|| std::fs::create_dir(t.0.join("new")).unwrap())),
    ];
    for (what, step) in steps {
        step();
        let start = Instant::now();
        assert!(w.wait(LONG), "{what} is told");
        assert!(start.elapsed() < Duration::from_secs(10), "{what} is told soon");
        settle(&w);
    }
    assert!(w.is_live());
}

#[test]
fn a_folder_removed_ends_its_watch() {
    let t = Temp::new("gone");
    let p = t.0.join("inner");
    std::fs::create_dir(&p).unwrap();
    let w = FolderWatch::new(&p).unwrap();
    std::fs::remove_dir(&p).unwrap();
    let start = Instant::now();
    while w.is_live() && start.elapsed() < LONG {
        w.wait(Duration::from_millis(100));
    }
    assert!(!w.is_live());
    let start = Instant::now();
    w.changed();
    assert!(!w.wait(LONG) && start.elapsed() < Duration::from_secs(5), "a watch that is over does not wait");
}

#[test]
fn what_cannot_be_watched() {
    let t = Temp::new("bad");
    let f = t.0.join("file");
    std::fs::write(&f, b"").unwrap();
    for p in [f.as_path(), &t.0.join("none"), Path::new("")] {
        let e = FolderWatch::new(p).err().unwrap();
        assert_eq!(e.kind, ErrorKind::Io, "{e}");
    }
    // many, made and dropped at once, never waiting long
    for _ in 0..50 {
        let start = Instant::now();
        let w: Vec<_> = (0..4).map(|_| FolderWatch::new(&t.0).unwrap()).collect();
        std::fs::write(&f, b"x").unwrap();
        drop(w);
        assert!(start.elapsed() < Duration::from_secs(10), "made and dropped in {:?}", start.elapsed());
    }
}

fn wait_for(w: &Watcher, all: &mut Vec<Change>, most: Duration, done: impl Fn(&[Change]) -> bool) -> Duration {
    let start = Instant::now();
    while !done(all) {
        assert!(start.elapsed() < most, "only {all:?}");
        std::thread::sleep(Duration::from_millis(5));
        all.extend(w.poll());
    }
    start.elapsed()
}

#[test]
fn the_browsers_watcher_is_told() {
    let t = Temp::new("browse");
    let o = ListOptions { filter: Filter::All, ..ListOptions::default() };
    let list = Listing::read(&t.0, &o).unwrap();
    // (reading it again by the clock alone would take a minute)
    let w = Watcher::new(&list, Duration::from_secs(60));
    std::thread::sleep(Duration::from_millis(300));
    let mut all = Vec::new();
    std::fs::write(t.0.join("a.png"), b"1").unwrap();
    wait_for(&w, &mut all, LONG, |c| c.iter().any(|c| matches!(c, Change::Added(e) if e.name == "a.png")));
    std::fs::write(t.0.join("a.png"), b"22").unwrap();
    wait_for(&w, &mut all, LONG, |c| c.iter().any(|c| matches!(c, Change::Changed(e) if e.size == 2)));
    // a burst: every file found, in few readings
    for i in 0..300 {
        std::fs::write(t.0.join(format!("{i}.png")), b"x").unwrap();
    }
    wait_for(&w, &mut all, LONG, |c| c.iter().filter(|c| matches!(c, Change::Added(_))).count() == 301);
    std::fs::remove_file(t.0.join("a.png")).unwrap();
    wait_for(&w, &mut all, LONG, |c| c.iter().any(|c| matches!(c, Change::Removed(n) if n == "a.png")));
}

#[test]
fn a_folder_that_comes_back_is_watched_again() {
    let t = Temp::new("back");
    let p = t.0.join("inner");
    std::fs::create_dir(&p).unwrap();
    let o = ListOptions { filter: Filter::All, ..ListOptions::default() };
    let w = Watcher::new(&Listing::read(&p, &o).unwrap(), Duration::from_millis(200));
    std::thread::sleep(Duration::from_millis(300));
    std::fs::remove_dir(&p).unwrap();
    let mut all = Vec::new();
    wait_for(&w, &mut all, LONG, |c| c.iter().any(|c| matches!(c, Change::Failed(_))));
    std::fs::create_dir(&p).unwrap();
    wait_for(&w, &mut all, LONG, |c| c.contains(&Change::Readable));
    std::fs::write(p.join("x.png"), b"x").unwrap();
    wait_for(&w, &mut all, LONG, |c| c.iter().any(|c| matches!(c, Change::Added(e) if e.name == "x.png")));
}

#[test]
fn the_c_api() {
    let t = Temp::new("c");
    let before = bk_folder_watch_live_handles();
    let (mut w, p) = (std::ptr::null_mut(), t.0.to_str().unwrap().to_string());
    unsafe {
        assert_eq!(bk_folder_watch_new(p.as_ptr().cast(), p.len(), &mut w), BK_OK);
        let h = w as usize;
        let waiting = std::thread::spawn(move || {
            while bk_folder_watch_wait(h as *const _, 20_000) == 1 {
                if Path::new(&p).join("x").exists() {
                    return true;
                }
            }
            false
        });
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(t.0.join("x"), b"x").unwrap();
        assert!(waiting.join().unwrap());
        assert_eq!(bk_folder_watch_is_live(w), 1);
        assert!(bk_folder_watch_changed(w) >= 0);
        assert_eq!(bk_folder_watch_free(w), BK_OK);
        assert_eq!(bk_folder_watch_changed(w), BK_ERR_HANDLE);
        assert_eq!(bk_folder_watch_wait(w, 0), BK_ERR_HANDLE);
        assert_eq!(bk_folder_watch_free(w), BK_ERR_HANDLE);
        assert_eq!(bk_folder_watch_new(c"/none/such".as_ptr(), 10, &mut w), BK_ERR_IO);
        assert!(w.is_null());
    }
    assert_eq!(bk_folder_watch_live_handles(), before);
}

/// A folder of more entries than one watch covers (64 on macOS) still tells of each entry added, and of a file written
/// among the first ones.
#[test]
fn a_full_folder() {
    let t = Temp::new("full");
    for i in 0..100 {
        std::fs::write(t.0.join(format!("{i:03}.png")), b"x").unwrap();
    }
    let w = FolderWatch::new(&t.0).unwrap();
    settle(&w);
    std::fs::write(t.0.join("000.png"), b"xy").unwrap();
    assert!(w.wait(LONG), "a write is told");
    settle(&w);
    std::fs::write(t.0.join("new.png"), b"x").unwrap();
    assert!(w.wait(LONG), "a new entry is told");
    settle(&w);
    std::fs::remove_file(t.0.join("099.png")).unwrap();
    assert!(w.wait(LONG), "a removed entry is told");
    assert!(w.is_live());
}
