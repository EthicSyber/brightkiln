//! Folder watching on Linux: inotify, read by a thread that sleeps in `poll` until the kernel or the end speaks.

use super::{PlatformError, Signal};
use std::ffi::{c_int, c_ulong, c_void, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::Arc;
use std::thread::JoinHandle;

const IN_MODIFY: u32 = 0x2;
const IN_ATTRIB: u32 = 0x4;
const IN_CLOSE_WRITE: u32 = 0x8;
const IN_MOVED_FROM: u32 = 0x40;
const IN_MOVED_TO: u32 = 0x80;
const IN_CREATE: u32 = 0x100;
const IN_DELETE: u32 = 0x200;
const IN_DELETE_SELF: u32 = 0x400;
const IN_MOVE_SELF: u32 = 0x800;
const IN_UNMOUNT: u32 = 0x2000;
const IN_IGNORED: u32 = 0x8000;
const IN_ONLYDIR: u32 = 0x0100_0000;
const IN_EXCL_UNLINK: u32 = 0x0400_0000;
const POLLIN: i16 = 1;
const EINTR: i32 = 4;

const WANTED: u32 = IN_MODIFY
    | IN_ATTRIB
    | IN_CLOSE_WRITE
    | IN_MOVED_FROM
    | IN_MOVED_TO
    | IN_CREATE
    | IN_DELETE
    | IN_DELETE_SELF
    | IN_MOVE_SELF
    | IN_ONLYDIR
    | IN_EXCL_UNLINK;
/// The folder itself is gone from where it was.
const GONE: u32 = IN_DELETE_SELF | IN_MOVE_SELF | IN_UNMOUNT | IN_IGNORED;

/// `IN_CLOEXEC` and `EFD_CLOEXEC` (= `O_CLOEXEC`), which SPARC numbers differently.
#[cfg(any(target_arch = "sparc", target_arch = "sparc64"))]
const CLOEXEC: c_int = 0x40_0000;
#[cfg(not(any(target_arch = "sparc", target_arch = "sparc64")))]
const CLOEXEC: c_int = 0o200_0000;

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

extern "C" {
    fn close(fd: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn poll(fds: *mut PollFd, nfds: c_ulong, timeout: c_int) -> c_int;
    fn eventfd(initval: u32, flags: c_int) -> c_int;
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, path: *const std::ffi::c_char, mask: u32) -> c_int;
}

/// A descriptor of ours, closed once.
struct Fd(c_int);

impl Fd {
    fn new(fd: c_int) -> Result<Fd, PlatformError> {
        if fd < 0 {
            return Err(PlatformError::io(format!("no folder watch: {}", std::io::Error::last_os_error())));
        }
        Ok(Fd(fd))
    }
}

impl Drop for Fd {
    fn drop(&mut self) {
        // SAFETY: the descriptor is ours, and closed here only.
        unsafe { close(self.0) };
    }
}

/// What a batch of events (as `read` gives them) says: the masks of all of them. Events cut short end it.
fn masks(mut b: &[u8]) -> u32 {
    let mut all = 0;
    // struct inotify_event: wd, mask, cookie, len, then len bytes of name
    while let Some((head, rest)) = b.split_at_checked(16) {
        let n = |i: usize| u32::from_ne_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
        all |= n(4);
        let Some(next) = rest.get(n(12) as usize..) else { break };
        b = next;
    }
    all
}

pub(in crate::platform) fn check_events(input: &[u8]) {
    let _ = masks(input);
}

pub(super) struct Watch {
    stop: Arc<Fd>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    pub fn start(path: &Path, signal: Arc<Signal>) -> Result<Watch, PlatformError> {
        let p =
            CString::new(path.as_os_str().as_bytes()).map_err(|_| PlatformError::invalid("a path holds a NUL byte"))?;
        // SAFETY: no pointers.
        let (fd, stop) = unsafe { (Fd::new(inotify_init1(CLOEXEC))?, Arc::new(Fd::new(eventfd(0, CLOEXEC))?)) };
        // SAFETY: the path is a C string that lives through the call.
        if unsafe { inotify_add_watch(fd.0, p.as_ptr(), WANTED) } < 0 {
            let e = std::io::Error::last_os_error();
            return Err(PlatformError::io(format!("{}: {e}", path.display())));
        }
        let end = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("bk-folder-watch".into())
            .spawn(move || run(&fd, &end, &signal))
            .map_err(|e| PlatformError::io(format!("no thread for a folder watch: {e}")))?;
        Ok(Watch { stop, thread: Some(thread) })
    }
}

fn run(fd: &Fd, stop: &Fd, signal: &Signal) {
    let mut buf = [0u8; 4096];
    loop {
        let one = |fd: &Fd| PollFd { fd: fd.0, events: POLLIN, revents: 0 };
        let mut fds = [one(fd), one(stop)];
        // SAFETY: two entries, valid through the call.
        if unsafe { poll(fds.as_mut_ptr(), 2, -1) } < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            return signal.tell(true);
        }
        if fds[1].revents != 0 {
            return;
        }
        // SAFETY: the buffer is valid for its length.
        let n = unsafe { read(fd.0, buf.as_mut_ptr() as *mut c_void, buf.len()) };
        if n <= 0 {
            if n < 0 && std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            return signal.tell(true);
        }
        let over = masks(&buf[..n as usize]) & GONE != 0;
        signal.tell(over);
        if over {
            return;
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let one = 1u64;
        // SAFETY: an eventfd takes eight bytes.
        unsafe { write(self.stop.0, &one as *const u64 as *const c_void, 8) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batches_of_events() {
        let ev = |mask: u32, name: &[u8]| {
            let mut b = [1u32, mask, 0, name.len() as u32].iter().flat_map(|n| n.to_ne_bytes()).collect::<Vec<u8>>();
            b.extend(name);
            b
        };
        let b = [ev(IN_CREATE, b"a.png\0\0\0"), ev(IN_IGNORED, b"")].concat();
        assert_eq!(masks(&b), IN_CREATE | IN_IGNORED);
        for n in 0..b.len() {
            let _ = masks(&b[..n]);
        }
        let mut long = ev(IN_MODIFY, b"");
        long[12..16].fill(0xff);
        assert_eq!(masks(&long), IN_MODIFY);
    }
}
