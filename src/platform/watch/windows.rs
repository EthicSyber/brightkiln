//! Folder watching on Windows: `ReadDirectoryChangesW`, asked again and again by a thread that sleeps until it or the
//! end speaks.

use super::{PlatformError, Signal};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::thread::JoinHandle;

type Handle = *mut c_void;

#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: Handle,
}

const FILE_LIST_DIRECTORY: u32 = 0x1;
const FILE_SHARE_READ: u32 = 0x1;
const FILE_SHARE_WRITE: u32 = 0x2;
const FILE_SHARE_DELETE: u32 = 0x4;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const FILE_NOTIFY_CHANGE_FILE_NAME: u32 = 0x1;
const FILE_NOTIFY_CHANGE_DIR_NAME: u32 = 0x2;
const FILE_NOTIFY_CHANGE_ATTRIBUTES: u32 = 0x4;
const FILE_NOTIFY_CHANGE_SIZE: u32 = 0x8;
const FILE_NOTIFY_CHANGE_LAST_WRITE: u32 = 0x10;
const INFINITE: u32 = 0xffff_ffff;
const WAIT_OBJECT_0: u32 = 0;

const WANTED: u32 = FILE_NOTIFY_CHANGE_FILE_NAME
    | FILE_NOTIFY_CHANGE_DIR_NAME
    | FILE_NOTIFY_CHANGE_ATTRIBUTES
    | FILE_NOTIFY_CHANGE_SIZE
    | FILE_NOTIFY_CHANGE_LAST_WRITE;

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn CreateEventW(security: *const c_void, manual: i32, set: i32, name: *const u16) -> Handle;
    fn SetEvent(event: Handle) -> i32;
    fn ResetEvent(event: Handle) -> i32;
    fn WaitForMultipleObjects(count: u32, handles: *const Handle, all: i32, ms: u32) -> u32;
    fn ReadDirectoryChangesW(
        directory: Handle,
        buffer: *mut c_void,
        size: u32,
        subtree: i32,
        filter: u32,
        returned: *mut u32,
        overlapped: *mut Overlapped,
        completion: *const c_void,
    ) -> i32;
    fn GetOverlappedResult(file: Handle, overlapped: *mut Overlapped, transferred: *mut u32, wait: i32) -> i32;
    fn CancelIoEx(file: Handle, overlapped: *mut Overlapped) -> i32;
}

/// A handle of ours, closed once.
struct Owned(Handle);

// SAFETY: these handles (a folder, events) may be used and closed from any thread.
unsafe impl Send for Owned {}
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle is ours, and closed here only.
        unsafe { CloseHandle(self.0) };
    }
}

fn event() -> Result<Owned, PlatformError> {
    // SAFETY: a nameless manual-reset event, not set.
    let h = unsafe { CreateEventW(null(), 1, 0, null()) };
    if h.is_null() {
        return Err(PlatformError::io(format!("no folder watch: {}", std::io::Error::last_os_error())));
    }
    Ok(Owned(h))
}

pub(super) struct Watch {
    stop: Arc<Owned>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    pub fn start(path: &Path, signal: Arc<Signal>) -> Result<Watch, PlatformError> {
        let mut name: Vec<u16> = path.as_os_str().encode_wide().collect();
        if name.contains(&0) {
            return Err(PlatformError::invalid("a path holds a NUL"));
        }
        name.push(0);
        // SAFETY: the name ends with a NUL and lives through the call.
        let dir = unsafe {
            CreateFileW(
                name.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        };
        if dir as isize == -1 {
            let e = std::io::Error::last_os_error();
            return Err(PlatformError::io(format!("{}: {e}", path.display())));
        }
        let (dir, io, stop) = (Owned(dir), event()?, Arc::new(event()?));
        let end = Arc::clone(&stop);
        // the system starts keeping changes for the handle at the first call, so `start` waits for it
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("bk-folder-watch".into())
            .spawn(move || run(&dir, &io, &end, &signal, tx))
            .map_err(|e| PlatformError::io(format!("no thread for a folder watch: {e}")))?;
        let w = Watch { stop, thread: Some(thread) };
        match rx.recv() {
            Ok(Ok(())) => Ok(w),
            Ok(Err(e)) => Err(PlatformError::io(format!("{}: {e}", path.display()))),
            Err(_) => Err(PlatformError::io(format!("{}: no folder watch", path.display()))),
        }
    }
}

type Started = std::sync::mpsc::Sender<Result<(), std::io::Error>>;

fn run(dir: &Owned, io: &Owned, stop: &Owned, signal: &Signal, started: Started) {
    let mut started = Some(started);
    // (32-bit integers: the system wants the buffer aligned)
    let mut buf = vec![0u32; 4096];
    loop {
        let mut o = Overlapped { internal: 0, internal_high: 0, offset: 0, offset_high: 0, event: io.0 };
        // SAFETY: the buffer and `o` outlive the request: this call returns only once it is done or cancelled.
        let ok = unsafe {
            ResetEvent(io.0);
            let (p, n) = (buf.as_mut_ptr() as *mut c_void, 4 * buf.len() as u32);
            ReadDirectoryChangesW(dir.0, p, n, 0, WANTED, null_mut(), &mut o, null())
        };
        if ok == 0 {
            let e = std::io::Error::last_os_error();
            match started.take() {
                Some(s) => drop(s.send(Err(e))),
                None => signal.tell(true),
            }
            return;
        }
        if let Some(s) = started.take() {
            let _ = s.send(Ok(()));
        }
        let mut n = 0;
        // SAFETY: two live events; then the request above, waited for until it is over.
        unsafe {
            if WaitForMultipleObjects(2, [stop.0, io.0].as_ptr(), 0, INFINITE) != WAIT_OBJECT_0 + 1 {
                CancelIoEx(dir.0, &mut o);
                GetOverlappedResult(dir.0, &mut o, &mut n, 1);
                return;
            }
            // an error: the folder is gone. No bytes: more changes than the buffer holds, told like any other
            if GetOverlappedResult(dir.0, &mut o, &mut n, 1) == 0 {
                return signal.tell(true);
            }
        }
        signal.tell(false);
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the event is ours and live.
        unsafe { SetEvent(self.stop.0) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
