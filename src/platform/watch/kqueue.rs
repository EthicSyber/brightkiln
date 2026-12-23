//! Folder watching on macOS: kqueue, the kernel's own word on files (no daemon to ask, so a watch starts and ends at
//! once). The folder is watched for entries added, removed or renamed, and each entry in it, up to `PER_WATCH` and
//! `ALL_WATCHES` together, for being written: one file descriptor each, opened for events only (`O_EVTONLY`, which
//! keeps no volume from being ejected). Past those limits a file written in place is found by the browser's own
//! reading again. A thread sleeps in `kevent` until the kernel or the end speaks.

use super::{PlatformError, Signal};
use std::collections::HashMap;
use std::collections::HashSet;
use std::ffi::{c_int, c_long, c_void, OsString};
use std::fs::File;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

/// The most entries of one folder watched for writes,
const PER_WATCH: usize = 64;
/// and of all folders together (macOS gives a program 256 file descriptors unless it asks for more).
const ALL_WATCHES: usize = 160;
static OPEN: AtomicUsize = AtomicUsize::new(0);

const EVFILT_VNODE: i16 = -4;
const EVFILT_USER: i16 = -10;
const EV_ADD: u16 = 0x1;
const EV_CLEAR: u16 = 0x20;
const NOTE_DELETE: u32 = 0x1;
const NOTE_WRITE: u32 = 0x2;
const NOTE_EXTEND: u32 = 0x4;
const NOTE_ATTRIB: u32 = 0x8;
const NOTE_LINK: u32 = 0x10;
const NOTE_RENAME: u32 = 0x20;
const NOTE_REVOKE: u32 = 0x40;
const NOTE_TRIGGER: u32 = 0x0100_0000;
const O_NONBLOCK: i32 = 0x4;
const O_EVTONLY: i32 = 0x8000;
const O_SYMLINK: i32 = 0x0020_0000;

/// What a watched entry tells: anything that changes its details in a listing.
const ENTRY_NOTES: u32 = NOTE_DELETE | NOTE_WRITE | NOTE_EXTEND | NOTE_ATTRIB | NOTE_LINK | NOTE_RENAME | NOTE_REVOKE;
/// The `ident` of the user event that ends the thread (no file descriptor is 0 here: 0 is standard input).
const END: usize = 0;

#[repr(C)]
#[derive(Clone, Copy)]
struct KEvent {
    ident: usize,
    filter: i16,
    flags: u16,
    fflags: u32,
    data: isize,
    udata: *mut c_void,
}

#[repr(C)]
struct Timespec {
    tv_sec: c_long,
    tv_nsec: c_long,
}

// (in libSystem, which every program has)
extern "C" {
    fn kqueue() -> c_int;
    fn kevent(
        kq: c_int,
        changes: *const KEvent,
        nchanges: c_int,
        events: *mut KEvent,
        nevents: c_int,
        timeout: *const Timespec,
    ) -> c_int;
}

fn event(ident: usize, filter: i16, flags: u16, fflags: u32) -> KEvent {
    KEvent { ident, filter, flags, fflags, data: 0, udata: std::ptr::null_mut() }
}

/// Opens a path for events only, without following a link, without waiting on a pipe.
fn open(path: &Path) -> std::io::Result<File> {
    std::fs::OpenOptions::new().read(true).custom_flags(O_EVTONLY | O_NONBLOCK | O_SYMLINK).open(path)
}

/// The kqueue, closed with its watches when dropped.
struct Queue(File);

impl Queue {
    fn new() -> Result<Queue, PlatformError> {
        // SAFETY: no arguments; the descriptor is owned from here.
        let fd = unsafe { kqueue() };
        if fd < 0 {
            return Err(PlatformError::io(format!("no folder watch: {}", std::io::Error::last_os_error())));
        }
        // SAFETY: a fresh descriptor nothing else owns.
        Ok(Queue(unsafe { <File as std::os::fd::FromRawFd>::from_raw_fd(fd) }))
    }

    fn change(&self, e: KEvent) -> std::io::Result<()> {
        // SAFETY: one change, no events back, no wait.
        let r = unsafe { kevent(self.0.as_raw_fd(), &e, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
        if r < 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }
}

/// The entries watched for writes, by file descriptor, each counted in `OPEN`.
struct Entries {
    by_fd: HashMap<usize, (OsString, File)>,
}

impl Entries {
    /// Watches what is new in the folder and lets go of what is gone.
    fn sync(&mut self, folder: &Path, q: &Queue) {
        let Ok(dir) = std::fs::read_dir(folder) else { return };
        let names: HashSet<OsString> = dir.flatten().map(|e| e.file_name()).collect();
        self.by_fd.retain(|_, (name, _)| {
            let keep = names.contains(name);
            if !keep {
                OPEN.fetch_sub(1, Ordering::Relaxed);
            }
            keep
        });
        let watched: HashSet<&OsString> = self.by_fd.values().map(|(n, _)| n).collect();
        let mut new: Vec<OsString> = names.iter().filter(|n| !watched.contains(n)).cloned().collect();
        new.sort(); // (the same ones every time when there are too many)
        for name in new {
            if self.by_fd.len() >= PER_WATCH || !take_one() {
                break;
            }
            let file = match open(&folder.join(&name)) {
                Ok(f) => f,
                Err(_) => {
                    OPEN.fetch_sub(1, Ordering::Relaxed);
                    continue; // (a socket, or gone already: the folder's own events still tell)
                }
            };
            let fd = file.as_raw_fd() as usize;
            if q.change(event(fd, EVFILT_VNODE, EV_ADD | EV_CLEAR, ENTRY_NOTES)).is_err() {
                OPEN.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            self.by_fd.insert(fd, (name, file));
        }
    }
}

impl Drop for Entries {
    fn drop(&mut self) {
        OPEN.fetch_sub(self.by_fd.len(), Ordering::Relaxed);
    }
}

/// Takes one of `ALL_WATCHES`, if any is left.
fn take_one() -> bool {
    // (`fetch_update` is deprecated from Rust 1.99, and its new name not in 1.91)
    if OPEN.fetch_add(1, Ordering::Relaxed) < ALL_WATCHES {
        true
    } else {
        OPEN.fetch_sub(1, Ordering::Relaxed);
        false
    }
}

pub(super) struct Watch {
    queue: Arc<Queue>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    pub fn start(path: &Path, signal: Arc<Signal>) -> Result<Watch, PlatformError> {
        let io = |e: std::io::Error| PlatformError::io(format!("{}: {e}", path.display()));
        let folder = open(path).map_err(io)?;
        let queue = Arc::new(Queue::new()?);
        let notes = NOTE_WRITE | NOTE_DELETE | NOTE_RENAME | NOTE_REVOKE | NOTE_LINK | NOTE_ATTRIB | NOTE_EXTEND;
        queue.change(event(folder.as_raw_fd() as usize, EVFILT_VNODE, EV_ADD | EV_CLEAR, notes)).map_err(io)?;
        queue.change(event(END, EVFILT_USER, EV_ADD | EV_CLEAR, 0)).map_err(io)?;
        let mut entries = Entries { by_fd: HashMap::new() };
        entries.sync(path, &queue);
        let (q, path) = (Arc::clone(&queue), path.to_path_buf());
        let thread = std::thread::Builder::new()
            .name("bk-folder-watch".into())
            .spawn(move || run(&q, folder, entries, &path, &signal))
            .map_err(|e| PlatformError::io(format!("no thread for a folder watch: {e}")))?;
        Ok(Watch { queue, thread: Some(thread) })
    }
}

fn run(q: &Queue, folder: File, mut entries: Entries, path: &Path, signal: &Signal) {
    let folder_fd = folder.as_raw_fd() as usize;
    let mut got = [event(0, 0, 0, 0); 32];
    loop {
        // SAFETY: room for `got.len()` events; no change; waits until something comes.
        let n = unsafe {
            kevent(q.0.as_raw_fd(), std::ptr::null(), 0, got.as_mut_ptr(), got.len() as c_int, std::ptr::null())
        };
        if n < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            signal.tell(true);
            return;
        }
        let (mut any, mut entries_changed) = (false, false);
        for e in &got[..n as usize] {
            if e.filter == EVFILT_USER {
                return;
            }
            if e.ident == folder_fd {
                if e.fflags & (NOTE_DELETE | NOTE_RENAME | NOTE_REVOKE) != 0 {
                    signal.tell(true);
                    return;
                }
                entries_changed |= e.fflags & (NOTE_WRITE | NOTE_LINK) != 0;
            } else {
                // (a removed or renamed entry is told by the folder too; its descriptor goes at the next sync)
                entries_changed |= e.fflags & (NOTE_DELETE | NOTE_RENAME | NOTE_REVOKE) != 0;
            }
            any = true;
        }
        if entries_changed {
            entries.sync(path, q);
        }
        if any {
            signal.tell(false);
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // (the thread is woken at once, and closes the folder and its entries)
        let _ = self.queue.change(event(END, EVFILT_USER, 0, NOTE_TRIGGER));
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
