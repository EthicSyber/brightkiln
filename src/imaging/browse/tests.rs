//! Lib tests of the browser model: the worker pool, natural order, dates and the system's places.

use super::places::{places_in, Env, Os};
use super::pool::{Pool, Priority, Work, MAX_ABANDONED};
use super::*;
use crate::imaging::ImagingError;
use crate::platform::civil;
use std::cmp::Ordering;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bk_browse_lib_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A job that blocks until its gate opens, then gives `v`.
fn gated(rx: Receiver<()>, v: u32) -> Work<u32> {
    Box::new(move || {
        let _ = rx.recv();
        Ok(v)
    })
}

fn job(v: u32, log: &Arc<Mutex<Vec<u32>>>) -> Work<u32> {
    let log = Arc::clone(log);
    Box::new(move || {
        log.lock().unwrap().push(v);
        Ok(v)
    })
}

/// Polls until `n` results came (or 20 s pass).
fn collect(p: &Pool<u32>, n: usize) -> Vec<(u64, Result<u32, ImagingError>)> {
    let end = Instant::now() + Duration::from_secs(20);
    let mut out = Vec::new();
    while out.len() < n && Instant::now() < end {
        p.wait(Duration::from_millis(100));
        out.extend(p.poll());
    }
    out
}

/// One worker held by a gated job: the queue's order is what runs next.
fn held() -> (Pool<u32>, Sender<()>) {
    let p = Pool::new(1).unwrap();
    let tx = hold(&p, 1000);
    (p, tx)
}

/// Requests a gated job and waits until a worker has taken it off the queue.
fn hold(p: &Pool<u32>, key: u64) -> Sender<()> {
    let ((tx, rx), (started, running)) = (channel(), channel());
    let work = gated(rx, key as u32);
    let job = Box::new(move || {
        let _ = started.send(());
        work()
    });
    p.request(key, Priority::Visible, false, job);
    running.recv_timeout(Duration::from_secs(20)).expect("the worker took the job");
    tx
}

#[test]
fn pool_priority_order() {
    let (p, tx) = held();
    let log = Arc::new(Mutex::new(Vec::new()));
    p.request(1, Priority::Later, false, job(1, &log));
    p.request(2, Priority::Soon, false, job(2, &log));
    p.request(3, Priority::Visible, false, job(3, &log));
    p.request(4, Priority::Later, false, job(4, &log));
    p.request(5, Priority::Visible, false, job(5, &log));
    p.reprioritize(&[4], Priority::Visible); // behind 3 and 5
    p.request(1, Priority::Visible, false, job(11, &log)); // replaces 1's job, moved up
    tx.send(()).unwrap();
    let done = collect(&p, 6);
    assert_eq!(*log.lock().unwrap(), [3, 5, 4, 11, 2]);
    let keys: Vec<u64> = done.iter().map(|d| d.0).collect();
    assert_eq!(keys, [1000, 3, 5, 4, 1, 2]);
    assert_eq!(p.pending(), 0);
}

#[test]
fn pool_cancel_and_generations() {
    let (p, tx) = held();
    let log = Arc::new(Mutex::new(Vec::new()));
    p.request(1, Priority::Visible, false, job(1, &log));
    p.request(2, Priority::Visible, false, job(2, &log));
    p.cancel(2);
    p.cancel(1000); // the running job: its result is dropped
    tx.send(()).unwrap();
    let done = collect(&p, 1);
    assert_eq!(done.iter().map(|d| d.0).collect::<Vec<_>>(), [1]);
    assert!(!p.wait(Duration::from_millis(100)));
    assert_eq!(*log.lock().unwrap(), [1]);

    // a new generation drops the queue, the running job's result and unpolled results
    let tx = hold(&p, 5);
    p.request(6, Priority::Visible, false, job(6, &log));
    p.cancel_all();
    p.request(7, Priority::Visible, false, job(7, &log));
    tx.send(()).unwrap();
    let done = collect(&p, 1);
    assert_eq!(done.iter().map(|d| d.0).collect::<Vec<_>>(), [7]);
    assert!(!p.wait(Duration::from_millis(100)));
    assert_eq!(*log.lock().unwrap(), [1, 7]);
}

#[test]
fn pool_running_key_not_run_twice() {
    let (p, tx) = held();
    let log = Arc::new(Mutex::new(Vec::new()));
    p.request(1000, Priority::Visible, false, job(1, &log)); // running: not queued
    assert_eq!(p.pending(), 1);
    p.request(1000, Priority::Visible, true, job(2, &log)); // again: queued
    assert_eq!(p.pending(), 2);
    tx.send(()).unwrap();
    let done = collect(&p, 2);
    assert_eq!(done.iter().map(|d| d.1.clone().unwrap()).collect::<Vec<_>>(), [1000, 2]);
    assert_eq!(*log.lock().unwrap(), [2]);
}

#[test]
fn pool_panics_are_errors() {
    let p: Pool<u32> = Pool::new(1).unwrap();
    p.request(1, Priority::Visible, false, Box::new(|| panic!("a bug")));
    p.request(2, Priority::Visible, false, Box::new(|| Ok(2)));
    let done = collect(&p, 2);
    assert_eq!(done[0].0, 1);
    assert!(done[0].1.as_ref().unwrap_err().message.contains("internal error"));
    assert_eq!(done[1].1, Ok(2));
    assert_eq!(p.live_threads(), 1);
}

#[test]
fn pool_hanging_workers_set_aside() {
    let p: Pool<u32> = Pool::new(1).unwrap();
    p.set_stuck_after(Duration::from_millis(100));
    let mut gates = Vec::new();
    for k in 0..MAX_ABANDONED as u64 + 1 {
        let (tx, rx) = channel();
        gates.push(tx);
        p.request(k, Priority::Visible, false, gated(rx, k as u32));
    }
    // each hangs in turn: answered "not responding", its worker replaced, up to MAX_ABANDONED
    let done = collect(&p, MAX_ABANDONED);
    assert_eq!(done.iter().map(|d| d.0).collect::<Vec<_>>(), (0..MAX_ABANDONED as u64).collect::<Vec<_>>());
    assert!(done.iter().all(|d| d.1.as_ref().unwrap_err().message.starts_with("not responding")));
    std::thread::sleep(Duration::from_millis(300));
    p.poll();
    assert_eq!(p.hanging(), MAX_ABANDONED); // the fifth is not set aside: no more than MAX_ABANDONED at once
    assert_eq!(p.live_threads(), MAX_ABANDONED + 1);
    // the first set aside wakes: its late result is dropped, and it ends (the pool has its worker)
    gates[0].send(()).unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while p.hanging() != MAX_ABANDONED - 1 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(p.hanging(), MAX_ABANDONED - 1);
    // the fifth job is now set aside too, and answered
    let done = collect(&p, 1);
    assert_eq!(done[0].0, MAX_ABANDONED as u64);
    for g in &gates {
        let _ = g.send(());
    }
    let log = Arc::new(Mutex::new(Vec::new()));
    p.request(99, Priority::Visible, false, job(99, &log));
    let done = collect(&p, 1);
    assert_eq!(done.iter().map(|d| (d.0, d.1.clone().unwrap())).collect::<Vec<_>>(), [(99, 99)]);
    let end = Instant::now() + Duration::from_secs(10);
    while (p.hanging() != 0 || p.live_threads() != 1) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
        p.poll();
    }
    assert_eq!((p.hanging(), p.live_threads()), (0, 1));
}

#[test]
fn pool_threads_end_when_dropped() {
    let p: Pool<u32> = Pool::new(3).unwrap();
    assert_eq!(p.live_threads(), 3);
    let live = p.live_handle();
    drop(p);
    let end = Instant::now() + Duration::from_secs(10);
    while live.load(std::sync::atomic::Ordering::SeqCst) != 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(live.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn natural_order() {
    let mut v = vec!["img10", "IMG_2", "img2", "img02", "Img1", "a", "B", "img", "img 3", "x9y10", "x9y9", "10", "9"];
    v.sort_by(|a, b| natural_cmp(a, b).then_with(|| a.cmp(b)));
    assert_eq!(v, ["9", "10", "a", "B", "img", "img 3", "Img1", "img02", "img2", "img10", "IMG_2", "x9y9", "x9y10"]);
    assert_eq!(natural_cmp("a001", "a1"), Ordering::Equal);
    assert_eq!(natural_cmp("Ä", "ä"), Ordering::Equal);
    assert_eq!(natural_cmp("99999999999999999999999", "100000000000000000000000"), Ordering::Less);
}

#[test]
fn dates() {
    // every day from 1600 to 2400 against a plain count
    let mut days: i64 = -135_140; // 1600-01-01
    for y in 1600i64..2400 {
        let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
        for (m, n) in [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31].iter().enumerate() {
            for d in 1..=*n {
                assert_eq!(civil(days), (y, m as u32 + 1, d));
                days += 1;
            }
        }
    }
    use std::time::{Duration, UNIX_EPOCH};
    assert_eq!(format_time(UNIX_EPOCH, 0), "1970-01-01 00:00");
    assert_eq!(format_time(UNIX_EPOCH + Duration::from_nanos(59_999_999_999), 0), "1970-01-01 00:00");
    // 100 ns, the smallest step of a Windows time
    assert_eq!(format_time(UNIX_EPOCH - Duration::from_nanos(100), 3600), "1970-01-01 00:59");
    assert_eq!(format_time(UNIX_EPOCH + Duration::from_secs(951_782_400), 0), "2000-02-29 00:00");
}

#[test]
fn places_from_env() {
    let root = temp("places");
    let home = root.join("home");
    for d in ["Desktop", "Bilder", "Dokumente", "Downloads", ".config"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    std::fs::write(
        home.join(".config/user-dirs.dirs"),
        "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOCUMENTS_DIR=\"$HOME/Dokumente\"\n\
         XDG_PICTURES_DIR=\"$HOME/Bilder\"\nXDG_DOWNLOAD_DIR=\"$HOME/\"\nXDG_MUSIC_DIR=\"/abs\"\n",
    )
    .unwrap();
    let mounts = root.join("media");
    for v in ["USB 10", "USB 9"] {
        std::fs::create_dir_all(mounts.join(v)).unwrap();
    }
    std::fs::write(mounts.join("not a folder"), b"").unwrap();
    let env = Env {
        os: Os::Unix,
        home: Some(home.clone()),
        config: None,
        mounts: vec![mounts.clone()],
        root: Some(root.clone()),
    };
    let got: Vec<(String, PathBuf, PlaceKind)> =
        places_in(&env).into_iter().map(|p| (p.name, p.path, p.kind)).collect();
    assert_eq!(
        got,
        [
            ("Home".into(), home.clone(), PlaceKind::Home),
            ("Desktop".into(), home.join("Desktop"), PlaceKind::Desktop),
            ("Documents".into(), home.join("Dokumente"), PlaceKind::Documents),
            // the downloads folder set to $HOME: not shown
            ("Pictures".into(), home.join("Bilder"), PlaceKind::Pictures),
            ("USB 9".into(), mounts.join("USB 9"), PlaceKind::Volume),
            ("USB 10".into(), mounts.join("USB 10"), PlaceKind::Volume),
            ("Computer".into(), root.clone(), PlaceKind::Root),
        ]
    );
    // a Mac reads no user-dirs.dirs, and a volume that is the root is the root's
    #[cfg(unix)]
    std::os::unix::fs::symlink(&root, mounts.join("Start")).unwrap();
    let mac = Env { os: Os::Mac, root: Some(std::fs::canonicalize(&root).unwrap()), ..env };
    let got: Vec<String> = places_in(&mac).into_iter().map(|p| p.name).collect();
    assert_eq!(got, ["Home", "Desktop", "Downloads", "USB 9", "USB 10", "Computer"]);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn user_places_text() {
    let mut u = UserPlaces { max_recent: 3, ..Default::default() };
    for p in ["/a", "/b", "/c", "/d", "/b"] {
        u.add_recent(p);
    }
    assert_eq!(u.recent, ["/b", "/d", "/c"].map(PathBuf::from));
    u.add_bookmark("One", "/one");
    u.add_bookmark("Two", "/two");
    u.add_bookmark("Uno", "/one");
    assert_eq!(u.bookmarks.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["Uno", "Two"]);
    let t = u.to_text().unwrap();
    assert_eq!(
        t,
        r#"{"bookmarks": [{"name": "Uno", "path": "/one"}, {"name": "Two", "path": "/two"}], "recent": ["/b", "/d", "/c"], "max_recent": 3}"#
    );
    assert_eq!(UserPlaces::from_text(&t).unwrap(), u);
    assert!(u.remove_bookmark(std::path::Path::new("/one")) && !u.remove_bookmark(std::path::Path::new("/one")));
    assert_eq!(UserPlaces::default().to_text().unwrap(), "{}");
    let cut = UserPlaces::from_text(r#"{"recent": ["/a", "/b", "/c"], "max_recent": 2}"#).unwrap();
    assert_eq!(cut.recent.len(), 2);
    for bad in [r#"{"bookmarks": [{"name": "x"}]}"#, r#"{"max_recent": 1001}"#, r#"{"recent": [""]}"#, r#"{"x": 1}"#] {
        assert!(UserPlaces::from_text(bad).is_err(), "{bad}");
    }
    assert_eq!(u.recent_places()[0].kind, PlaceKind::Recent);
}
