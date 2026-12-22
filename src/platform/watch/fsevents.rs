//! Folder watching on macOS: an FSEvents stream, called back on a dispatch queue of its own.
//!
//! The stream is started and ended on that queue, not on the caller's thread: `FSEventStreamStart` asks the system's
//! `fseventsd` and waits for its answer, which can take long (seen for minutes, after many streams made and dropped
//! at once). `start` waits for it up to `ANSWER`; past that the watch is given at once, tells nothing until the answer
//! comes, and ends if it is a refusal. A browser reads the folder on its own meanwhile.

use super::{PlatformError, Signal};
use std::ffi::{c_char, c_void, CStr};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null;
use std::sync::Arc;

type CFTypeRef = *const c_void;
type CFIndex = isize;
type FSEventStreamRef = *mut c_void;
type FSEventStreamCallback =
    unsafe extern "C" fn(*const c_void, *mut c_void, usize, *mut c_void, *const u32, *const u64);

#[repr(C)]
struct FSEventStreamContext {
    version: CFIndex,
    info: *mut c_void,
    retain: Option<unsafe extern "C" fn(*const c_void) -> *const c_void>,
    release: Option<unsafe extern "C" fn(*const c_void)>,
    copy_description: *const c_void,
}

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_FS_EVENT_STREAM_EVENT_ID_SINCE_NOW: u64 = 0xffff_ffff_ffff_ffff;
const K_FS_EVENT_STREAM_CREATE_FLAG_NO_DEFER: u32 = 0x2;
const K_FS_EVENT_STREAM_CREATE_FLAG_WATCH_ROOT: u32 = 0x4;
const K_FS_EVENT_STREAM_EVENT_FLAG_MUST_SCAN_SUB_DIRS: u32 = 0x1;
const K_FS_EVENT_STREAM_EVENT_FLAG_HISTORY_DONE: u32 = 0x10;
const K_FS_EVENT_STREAM_EVENT_FLAG_ROOT_CHANGED: u32 = 0x20;
const K_FS_EVENT_STREAM_EVENT_FLAG_UNMOUNT: u32 = 0x80;

/// How long `start` waits for `fseventsd` to take the stream.
const ANSWER: std::time::Duration = std::time::Duration::from_secs(2);

/// How long the system gathers changes before it tells (with NO_DEFER the first is told at once).
const LATENCY: f64 = 0.05;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    fn CFRelease(cf: CFTypeRef);
    fn CFStringCreateWithBytes(
        allocator: CFTypeRef,
        bytes: *const u8,
        count: CFIndex,
        encoding: u32,
        external: u8,
    ) -> CFTypeRef;
    fn CFArrayCreate(
        allocator: CFTypeRef,
        values: *const *const c_void,
        count: CFIndex,
        callbacks: *const c_void,
    ) -> CFTypeRef;
}

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    fn FSEventStreamCreate(
        allocator: CFTypeRef,
        callback: FSEventStreamCallback,
        context: *const FSEventStreamContext,
        paths: CFTypeRef,
        since: u64,
        latency: f64,
        flags: u32,
    ) -> FSEventStreamRef;
    fn FSEventStreamSetDispatchQueue(stream: FSEventStreamRef, queue: *mut c_void);
    fn FSEventStreamStart(stream: FSEventStreamRef) -> u8;
    fn FSEventStreamStop(stream: FSEventStreamRef);
    fn FSEventStreamInvalidate(stream: FSEventStreamRef);
    fn FSEventStreamRelease(stream: FSEventStreamRef);
}

// (in libSystem, which every program has)
extern "C" {
    fn dispatch_queue_create(label: *const c_char, attr: *const c_void) -> *mut c_void;
    fn dispatch_async_f(queue: *mut c_void, context: *mut c_void, work: unsafe extern "C" fn(*mut c_void));
    fn dispatch_release(object: *mut c_void);
}

/// What the callback reads.
struct Info {
    signal: Arc<Signal>,
    /// The folder's real path.
    root: Vec<u8>,
}

/// Whether a change told at `path` concerns a folder: in it, or in a folder directly inside (whose date changes
/// with it), or somewhere unexpected.
fn concerns(root: &[u8], path: &[u8]) -> bool {
    let trim = |p: &[u8]| p.strip_suffix(b"/").unwrap_or(p).to_vec();
    let (root, path) = (trim(root), trim(path));
    match path.strip_prefix(root.as_slice()) {
        Some([]) => true,
        Some([b'/', rest @ ..]) => !rest.contains(&b'/'),
        _ => true,
    }
}

unsafe extern "C" fn told(
    _stream: *const c_void,
    info: *mut c_void,
    count: usize,
    paths: *mut c_void,
    flags: *const u32,
    _ids: *const u64,
) {
    // SAFETY: the stream holds a count on `info` (`keep`) until it is released; FSEvents gives `count` C strings and
    // flags.
    let (info, paths) = unsafe { (&*(info as *const Info), paths as *const *const c_char) };
    let (mut any, mut over) = (false, false);
    for i in 0..count {
        // SAFETY: as above.
        let (path, f) = unsafe { (CStr::from_ptr(*paths.add(i)).to_bytes(), *flags.add(i)) };
        if f & K_FS_EVENT_STREAM_EVENT_FLAG_HISTORY_DONE != 0 {
            continue;
        }
        over |= f & (K_FS_EVENT_STREAM_EVENT_FLAG_ROOT_CHANGED | K_FS_EVENT_STREAM_EVENT_FLAG_UNMOUNT) != 0;
        any |= over || f & K_FS_EVENT_STREAM_EVENT_FLAG_MUST_SCAN_SUB_DIRS != 0 || concerns(&info.root, path);
    }
    if any {
        info.signal.tell(over);
    }
}

/// The stream's count on `info`, an `Arc<Info>`.
unsafe extern "C" fn keep(info: *const c_void) -> *const c_void {
    // SAFETY: `info` came from `Arc::into_raw` and is still counted.
    unsafe { Arc::increment_strong_count(info as *const Info) };
    info
}

unsafe extern "C" fn let_go(info: *const c_void) {
    // SAFETY: as in `keep`; each `keep` is matched by one `let_go`.
    unsafe { Arc::decrement_strong_count(info as *const Info) };
}

/// On the queue: asks `fseventsd`, however long it takes; a refusal ends the watch.
unsafe extern "C" fn begin(job: *mut c_void) {
    // SAFETY: `job` is the `Job` of `Watch::start`; the stream is released only by `end`, which runs after this on
    // the same serial queue.
    let job = unsafe { Box::from_raw(job as *mut Job) };
    let started = unsafe { FSEventStreamStart(job.stream) } != 0;
    if !started {
        job.signal.tell(true);
    }
    // (no one waits any more past `ANSWER`)
    let _ = job.answer.send(started);
}

/// On the queue, after `begin`: no callback runs while this does, none starts after the invalidation, and a stream
/// that never started is ended all the same.
unsafe extern "C" fn end(stream: *mut c_void) {
    // SAFETY: each call once, in FSEvents' order, on the stream's own queue.
    unsafe {
        FSEventStreamStop(stream);
        FSEventStreamInvalidate(stream);
        FSEventStreamRelease(stream);
    }
}

struct Job {
    stream: FSEventStreamRef,
    signal: Arc<Signal>,
    answer: std::sync::mpsc::Sender<bool>,
}

pub(super) struct Watch {
    stream: FSEventStreamRef,
    queue: *mut c_void,
}

// SAFETY: the stream is used on its queue only (`begin`, `end`); `Drop` only queues work.
unsafe impl Send for Watch {}
unsafe impl Sync for Watch {}

impl Watch {
    pub fn start(path: &Path, signal: Arc<Signal>) -> Result<Watch, PlatformError> {
        let none = || PlatformError::io(format!("{}: no folder watch", path.display()));
        let real = std::fs::canonicalize(path).map_err(|e| PlatformError::io(format!("{}: {e}", path.display())))?;
        let root = real.as_os_str().as_bytes().to_vec();
        // SAFETY: Core Foundation and FSEvents calls with live arguments; what is created is released on every way
        // out (the array keeps the string, the stream keeps the array).
        unsafe {
            let s = CFStringCreateWithBytes(null(), root.as_ptr(), root.len() as CFIndex, K_CF_STRING_ENCODING_UTF8, 0);
            if s.is_null() {
                return Err(none());
            }
            let paths = CFArrayCreate(null(), &s, 1, std::ptr::addr_of!(kCFTypeArrayCallBacks));
            CFRelease(s);
            if paths.is_null() {
                return Err(none());
            }
            let info = Arc::into_raw(Arc::new(Info { signal: Arc::clone(&signal), root }));
            let context = FSEventStreamContext {
                version: 0,
                info: info as *mut c_void,
                retain: Some(keep),
                release: Some(let_go),
                copy_description: null(),
            };
            let flags = K_FS_EVENT_STREAM_CREATE_FLAG_NO_DEFER | K_FS_EVENT_STREAM_CREATE_FLAG_WATCH_ROOT;
            let since = K_FS_EVENT_STREAM_EVENT_ID_SINCE_NOW;
            let stream = FSEventStreamCreate(null(), told, &context, paths, since, LATENCY, flags);
            CFRelease(paths);
            // (the stream keeps its own count when it was made)
            drop(Arc::from_raw(info));
            if stream.is_null() {
                return Err(none());
            }
            let queue = dispatch_queue_create(crate::platform::c_text("brightkiln.folder-watch\0"), null());
            if queue.is_null() {
                FSEventStreamRelease(stream);
                return Err(none());
            }
            FSEventStreamSetDispatchQueue(stream, queue);
            let (answer, answered) = std::sync::mpsc::channel();
            let job = Box::into_raw(Box::new(Job { stream, signal, answer }));
            dispatch_async_f(queue, job as *mut c_void, begin);
            let w = Watch { stream, queue };
            match answered.recv_timeout(ANSWER) {
                Ok(false) => Err(none()), // (`w` ends the stream)
                _ => Ok(w),
            }
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the stream is ended on its queue, after `begin` (never waited for here: `fseventsd` may be slow);
        // the queue lives on while it has work.
        unsafe {
            dispatch_async_f(self.queue, self.stream, end);
            dispatch_release(self.queue);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_changes_concern_a_folder() {
        let c = |p: &str| concerns(b"/Users/a/Pictures", p.as_bytes());
        assert!(c("/Users/a/Pictures") && c("/Users/a/Pictures/") && c("/Users/a/Pictures/Holiday/"));
        assert!(!c("/Users/a/Pictures/Holiday/Raw/"));
        assert!(c("/Volumes/x")); // (nothing expected there: read again)
    }
}
