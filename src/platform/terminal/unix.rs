//! The terminal a program runs in, on macOS and Linux: its modes and size, and the signals that end, stop and continue a
//! program, each of which has to leave the terminal as it was found.
//!
//! What puts the terminal back may run at any moment, in a signal handler too. So everything it needs lies ready in a
//! [`Restore`], which is never changed once a handler can see it, and it makes only calls that POSIX allows there: no
//! memory is taken, no lock waited for.

use super::PlatformError;
use crate::ErrorKind;
use std::cell::UnsafeCell;
use std::ffi::{c_int, c_ulong, c_void};
use std::fs::File;
use std::io::{IsTerminal, Read};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU32, AtomicU8, AtomicUsize, Ordering::SeqCst};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod os;
use os::*;

#[repr(C)]
#[derive(Default)]
struct Winsize {
    rows: u16,
    columns: u16,
    width: u16,
    height: u16,
}

extern "C" {
    fn tcgetattr(fd: c_int, t: *mut Termios) -> c_int;
    fn tcsetattr(fd: c_int, when: c_int, t: *const Termios) -> c_int;
    fn tcgetpgrp(fd: c_int) -> i32;
    fn getpgrp() -> i32;
    fn getpid() -> i32;
    // (the "..." matters: Apple's ARM processors pass what stands there in another way)
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn sigaction(signal: c_int, new: *const SigAction, old: *mut SigAction) -> c_int;
    fn sigemptyset(set: *mut SigSet) -> c_int;
    fn sigaddset(set: *mut SigSet, signal: c_int) -> c_int;
    fn pthread_sigmask(how: c_int, set: *const SigSet, old: *mut SigSet) -> c_int;
    fn raise(signal: c_int) -> c_int;
    fn kill(pid: i32, signal: c_int) -> c_int;
    fn atexit(f: extern "C" fn()) -> c_int;
}

// ------------------------------------------------------------------ waiting for a descriptor

#[cfg(target_os = "linux")]
mod ready {
    use super::*;

    #[repr(C)]
    struct PollFd {
        fd: c_int,
        events: i16,
        revents: i16,
    }

    const POLLIN: i16 = 1;
    const POLLOUT: i16 = 4;

    extern "C" {
        fn poll(fds: *mut PollFd, nfds: c_ulong, timeout: c_int) -> c_int;
    }

    /// Whether there is something to read from each, after at most `ms` (-1: however long it takes). `None` when a
    /// signal came.
    pub fn readable(fds: [c_int; 2], ms: c_int) -> Option<[bool; 2]> {
        let mut p = fds.map(|fd| PollFd { fd, events: POLLIN, revents: 0 });
        // SAFETY: two entries, valid through the call.
        let n = unsafe { poll(p.as_mut_ptr(), 2, ms) };
        (n >= 0).then(|| [p[0].revents != 0, p[1].revents != 0])
    }

    /// Whether it takes bytes within `ms`. (Allowed in a signal handler.)
    pub fn writable(fd: c_int, ms: c_int) -> bool {
        let mut p = PollFd { fd, events: POLLOUT, revents: 0 };
        // SAFETY: one entry, valid through the call.
        unsafe { poll(&mut p, 1, ms) > 0 }
    }
}

/// macOS: `poll` does not take every terminal there (`/dev/tty` among those it does not), `select` does.
#[cfg(target_os = "macos")]
mod ready {
    use super::*;

    #[repr(C)]
    struct Timeval {
        sec: isize,
        usec: i32,
    }

    /// `FD_SETSIZE` descriptors, one bit each.
    type FdSet = [u32; 32];

    extern "C" {
        #[cfg_attr(target_arch = "x86_64", link_name = "select$1050")]
        fn select(n: c_int, read: *mut FdSet, write: *mut FdSet, err: *mut FdSet, most: *mut Timeval) -> c_int;
    }

    fn put(set: &mut FdSet, fd: c_int) -> bool {
        let Some(word) = usize::try_from(fd).ok().and_then(|fd| set.get_mut(fd / 32)) else { return false };
        *word |= 1 << (fd % 32);
        true
    }

    fn time(ms: c_int) -> Timeval {
        Timeval { sec: (ms / 1000) as isize, usec: ms % 1000 * 1000 }
    }

    /// Whether there is something to read from each, after at most `ms` (-1: however long it takes). `None` when a
    /// signal came.
    pub fn readable(fds: [c_int; 2], ms: c_int) -> Option<[bool; 2]> {
        let mut set: FdSet = [0; 32];
        if !fds.iter().all(|&fd| put(&mut set, fd)) {
            return Some([true; 2]); // (out of `select`'s reach: `read` waits by itself then)
        }
        let mut t = time(ms.max(0));
        let most = if ms < 0 { std::ptr::null_mut() } else { &mut t as *mut Timeval };
        let none = std::ptr::null_mut();
        // SAFETY: the set and the time live through the call.
        let n = unsafe { select(fds[0].max(fds[1]) + 1, &mut set, none, none, most) };
        let has = |fd: c_int| n > 0 && set[fd as usize / 32] >> (fd % 32) & 1 == 1;
        (n >= 0).then(|| fds.map(has))
    }

    /// Whether it takes bytes within `ms`. (Allowed in a signal handler.)
    pub fn writable(fd: c_int, ms: c_int) -> bool {
        let mut set: FdSet = [0; 32];
        if !put(&mut set, fd) {
            return true;
        }
        let none = std::ptr::null_mut();
        // SAFETY: the set and the time live through the call.
        unsafe { select(fd + 1, none, &mut set, none, &mut time(ms)) > 0 }
    }
}

// ------------------------------------------------------------------ what the handlers see

/// What puts the terminal back, and sets it up again.
struct Restore {
    input: c_int,
    output: c_int,
    /// The process that opened it: one forked from it has no say.
    pid: i32,
    found: Termios,
    ours: Termios,
    enter: Vec<u8>,
    leave: Vec<u8>,
}

/// One terminal at a time is open.
static OPEN: AtomicBool = AtomicBool::new(false);
static CURRENT: AtomicPtr<Restore> = AtomicPtr::new(std::ptr::null_mut());
/// Whether the terminal is set up for us now.
static INSIDE: AtomicBool = AtomicBool::new(false);
/// How many handlers are at work: what they see is freed only at 0.
static BUSY: AtomicUsize = AtomicUsize::new(0);
/// What the handlers leave word of,
static WORDS: AtomicU8 = AtomicU8::new(0);
const RESUMED: u8 = 1;
const CONTINUED: u8 = 2;
/// and the descriptor that wakes the one who waits for it.
static WAKE: AtomicI32 = AtomicI32::new(-1);
/// Another program has the terminal: Ctrl+C and Ctrl+\ are meant for it.
static LENT: AtomicBool = AtomicBool::new(false);
/// The thread that used the terminal last (the address of a variable of its own).
static OWNER: AtomicUsize = AtomicUsize::new(0);
/// Messages of other threads' panics, shown once the terminal is back.
static LATER: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// What each signal did before.
struct Before([UnsafeCell<SigAction>; 32]);
// SAFETY: an entry is written only before the handler that reads it is set, and by the one who has `OPEN`.
unsafe impl Sync for Before {}
static BEFORE: Before = Before([const { UnsafeCell::new(SigAction::new(0, 0)) }; 32]);
/// The signals whose handler is ours now, one bit each.
static TAKEN: AtomicU32 = AtomicU32::new(0);

/// The longest single wait, in milliseconds. macOS does not wake a program from it when it goes on after `kill -STOP`
/// (the signal is told only once something else ends the wait), so there it looks around twice a second.
const ONE_WAIT: u128 = if cfg!(target_os = "macos") { 500 } else { 3_600_000 };

const DEFAULT: usize = 0;
const IGNORED: usize = 1;
/// These end a program: what an app itself does at them stays.
const ENDING: [i32; 4] = [SIGHUP, SIGINT, SIGQUIT, SIGTERM];
/// These mean it went wrong: what was there before gets its turn after us.
const CRASHING: [i32; 7] = [SIGILL, SIGTRAP, SIGABRT, SIGBUS, SIGFPE, SIGSEGV, SIGSYS];
const TELLING: [i32; 2] = [SIGWINCH, SIGCONT];

fn me() -> usize {
    thread_local!(static HERE: u8 = const { 0 });
    HERE.with(|h| h as *const u8 as usize)
}

/// Writes it all, or as much as the terminal takes. In a handler nothing may wait for ever, so there a terminal that
/// takes nothing for a fifth of a second is given up.
unsafe fn put(fd: c_int, mut b: &[u8], patient: bool) -> bool {
    while !b.is_empty() {
        if !patient && !ready::writable(fd, 200) {
            return false;
        }
        let n = write(fd, b.as_ptr() as *const c_void, b.len());
        if n > 0 {
            b = &b[n as usize..];
            continue;
        }
        match std::io::Error::last_os_error().kind() {
            std::io::ErrorKind::Interrupted => {}
            // another program made the terminal one that does not wait
            std::io::ErrorKind::WouldBlock => {
                ready::writable(fd, 200);
            }
            _ => return false,
        }
    }
    true
}

unsafe fn mask(how: c_int, signal: c_int) -> SigSet {
    let (mut set, mut old) = (SigAction::new(0, 0).mask, SigAction::new(0, 0).mask);
    sigemptyset(&mut set);
    sigaddset(&mut set, signal);
    pthread_sigmask(how, &set, &mut old);
    old
}

/// Puts the terminal back as it was found: whether it was ours to put back. Safe to call at any time.
fn leave_now() -> bool {
    // SAFETY: what `CURRENT` points to lives as long as it stands there and a handler is at work; only calls that are
    // allowed in a handler.
    unsafe {
        let Some(r) = CURRENT.load(SeqCst).as_ref() else { return false };
        if getpid() != r.pid || !INSIDE.swap(false, SeqCst) {
            return false;
        }
        let front = tcgetpgrp(r.input);
        if front > 0 && front != getpgrp() {
            return false; // another program is in front, with the terminal as it wants it
        }
        let old = mask(SIG_BLOCK, SIGTTOU);
        put(r.output, &r.leave, false);
        tcsetattr(r.input, TCSANOW, &r.found);
        pthread_sigmask(SIG_SETMASK, &old, std::ptr::null_mut());
        true
    }
}

/// Sets the terminal up. In the background this stops the program until it is in front.
fn enter_now() -> bool {
    // SAFETY: as in `leave_now`.
    unsafe {
        let Some(r) = CURRENT.load(SeqCst).as_ref() else { return false };
        if getpid() != r.pid {
            return false;
        }
        INSIDE.store(true, SeqCst); // first: a signal that comes now has to put it back
        let mut set = tcsetattr(r.input, TCSANOW, &r.ours);
        while set != 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            set = tcsetattr(r.input, TCSANOW, &r.ours);
        }
        set == 0 && put(r.output, &r.enter, false)
    }
}

/// The modes that tell whether a terminal is set up for us.
fn looks(fd: c_int) -> Option<[Flags; 2]> {
    let mut t = std::mem::MaybeUninit::<Termios>::uninit();
    // SAFETY: the structure the call fills; read only when it did.
    unsafe {
        (tcgetattr(fd, t.as_mut_ptr()) == 0).then(|| {
            let t = t.assume_init();
            [t.c_iflag & ICRNL, t.c_lflag & (ICANON | ECHO | ISIG)]
        })
    }
}

fn tell(word: u8) {
    WORDS.fetch_or(word, SeqCst);
    // SAFETY: one byte; the descriptor does not wait, and a full one wakes as well.
    unsafe { write(WAKE.load(SeqCst), b"!".as_ptr() as *const c_void, 1) };
}

/// Runs a handler's work, with the thread's error number kept.
fn at_work(f: impl FnOnce()) {
    BUSY.fetch_add(1, SeqCst);
    // SAFETY: the thread's own number.
    let e = unsafe { *errno() };
    f();
    // SAFETY: as above.
    unsafe { *errno() = e };
    BUSY.fetch_sub(1, SeqCst);
}

/// Does what the system does at this signal, once the handler returns.
fn by_default(signal: c_int) {
    // SAFETY: a valid action; the signal is held back until the handler returns.
    unsafe {
        sigaction(signal, &SigAction::new(DEFAULT, 0), std::ptr::null_mut());
        raise(signal);
    }
}

extern "C" fn on_end(signal: c_int, _info: *mut c_void, _context: *mut c_void) {
    at_work(|| {
        if LENT.load(SeqCst) && (signal == SIGINT || signal == SIGQUIT) {
            return;
        }
        leave_now();
        by_default(signal);
    });
}

/// What was there before us, if it was a handler.
fn before(signal: c_int, info: *mut c_void, context: *mut c_void) -> bool {
    // SAFETY: written before our handler was set.
    let old = unsafe { *BEFORE.0[signal as usize & 31].get() };
    if old.handler == DEFAULT || old.handler == IGNORED {
        return false;
    }
    // SAFETY: the handler that another part of the program gave the system, called as its flags say.
    unsafe {
        if old.flags & SA_SIGINFO != 0 {
            std::mem::transmute::<usize, extern "C" fn(c_int, *mut c_void, *mut c_void)>(old.handler)(
                signal, info, context,
            );
        } else {
            std::mem::transmute::<usize, extern "C" fn(c_int)>(old.handler)(signal);
        }
    }
    true
}

extern "C" fn on_crash(signal: c_int, info: *mut c_void, context: *mut c_void) {
    at_work(|| {
        leave_now();
        if !before(signal, info, context) {
            by_default(signal);
        }
    });
}

/// Ctrl+Z: puts the terminal back, stops, and sets it up again when the program goes on.
extern "C" fn on_stop(signal: c_int, _info: *mut c_void, _context: *mut c_void) {
    at_work(|| {
        let left = leave_now();
        // SAFETY: valid actions and sets; this thread's own mask.
        unsafe {
            let mut ours = SigAction::new(DEFAULT, 0);
            sigaction(signal, &SigAction::new(DEFAULT, 0), &mut ours);
            raise(signal);
            let old = mask(SIG_UNBLOCK, signal); // here it stops, and from here it goes on
            pthread_sigmask(SIG_SETMASK, &old, std::ptr::null_mut());
            sigaction(signal, &ours, std::ptr::null_mut());
        }
        if left {
            enter_now();
            tell(RESUMED);
        }
    });
}

extern "C" fn on_word(signal: c_int, info: *mut c_void, context: *mut c_void) {
    at_work(|| {
        tell(if signal == SIGCONT { CONTINUED } else { 0 });
        before(signal, info, context);
    });
}

extern "C" fn on_exit() {
    if leave_now() {
        show_later();
    }
}

fn show_later() {
    let waiting = std::mem::take(&mut *LATER.lock().unwrap_or_else(|p| p.into_inner()));
    for m in waiting {
        eprintln!("{m}");
    }
}

type Handler = extern "C" fn(c_int, *mut c_void, *mut c_void);

fn handlers() -> impl Iterator<Item = (i32, Handler)> {
    let all = |s: &'static [i32], h: Handler| s.iter().map(move |&s| (s, h));
    all(&ENDING, on_end).chain(all(&CRASHING, on_crash)).chain(all(&TELLING, on_word)).chain(all(&[SIGTSTP], on_stop))
}

fn take_signals() {
    for (signal, handler) in handlers() {
        let mut old = SigAction::new(DEFAULT, 0);
        // SAFETY: asks only.
        if unsafe { sigaction(signal, std::ptr::null(), &mut old) } != 0 {
            continue;
        }
        // An app that has its own way of ending or stopping, or ignores it (as under `nohup`), keeps it.
        if old.handler != DEFAULT && (ENDING.contains(&signal) || signal == SIGTSTP) {
            continue;
        }
        // Only a crash needs the stack kept for handlers (its own may be what ran out). That one is small: with the large
        // registers of newer processors, two handlers at once (stopped, then continued) do not fit on it.
        let stack = if CRASHING.contains(&signal) { SA_ONSTACK } else { 0 };
        let new = SigAction::new(handler as usize, SA_SIGINFO | SA_RESTART | stack);
        // SAFETY: the entry is read only by the handler set after it; the handler makes only calls allowed there.
        unsafe {
            *BEFORE.0[signal as usize & 31].get() = old;
            if sigaction(signal, &new, std::ptr::null_mut()) == 0 {
                TAKEN.fetch_or(1 << signal, SeqCst);
            }
        }
    }
}

fn is_ours(signal: i32) -> bool {
    let mut now = SigAction::new(DEFAULT, 0);
    // SAFETY: asks only.
    unsafe { sigaction(signal, std::ptr::null(), &mut now) };
    handlers().any(|(s, h)| s == signal && h as usize == now.handler)
}

fn give_signals_back() {
    let taken = TAKEN.swap(0, SeqCst);
    for (signal, _) in handlers() {
        // (one that another part of the program took since is its own)
        if taken >> signal & 1 == 1 && is_ours(signal) {
            // SAFETY: what the system gave us for it.
            unsafe { sigaction(signal, BEFORE.0[signal as usize & 31].get(), std::ptr::null_mut()) };
        }
    }
}

/// Once for the program: the terminal is put back before a panic's message, and when it ends by `exit`.
fn watch_ends() {
    static ONCE: Once = Once::new();
    if std::thread::panicking() {
        return; // (the hook cannot be changed now)
    }
    ONCE.call_once(|| {
        // SAFETY: a function that lives as long as the program.
        unsafe { atexit(on_exit) };
        let old = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if INSIDE.load(SeqCst) && std::io::stderr().is_terminal() {
                if OWNER.load(SeqCst) == me() || cfg!(panic = "abort") {
                    leave_now();
                } else if let Ok(mut l) = LATER.try_lock() {
                    // The one who has the terminal goes on with it: this is shown afterwards.
                    let t = std::thread::current();
                    l.push(format!("thread '{}' {info}", t.name().unwrap_or("<unnamed>")));
                    return;
                }
            }
            old(info);
        }));
    });
}

// ------------------------------------------------------------------ the session

/// How a terminal is set up.
pub(crate) struct Setup {
    /// Ctrl+C, Ctrl+\ and Ctrl+Z are the signals they are in a shell, not keys.
    pub signal_keys: bool,
    /// What is sent to set it up, and to put it back.
    pub enter: Vec<u8>,
    pub leave: Vec<u8>,
}

/// What came from waiting.
#[derive(Debug, PartialEq)]
pub(crate) enum Word {
    Bytes(Vec<u8>),
    Resized([u32; 4]),
    Resumed,
    Ended,
    Nothing,
}

/// The terminal, set up; put back when dropped.
pub(crate) struct Session {
    input: c_int,
    output: c_int,
    /// The terminal itself, when standard input or output is something else.
    _file: Option<File>,
    wake: UnixStream,
    _teller: UnixStream,
    size: [u32; 4],
    /// What the modes looked like once they were set up.
    looks: Option<[Flags; 2]>,
    /// The `Restore` that `CURRENT` points to.
    restore: *mut Restore,
}

// SAFETY: the pointer is the session's own, and what it points to is only read.
unsafe impl Send for Session {}

fn io(what: &str) -> PlatformError {
    PlatformError::io(format!("{what}: {}", std::io::Error::last_os_error()))
}

fn size_of_fd(fd: c_int) -> Option<[u32; 4]> {
    let mut w = Winsize::default();
    // SAFETY: the structure the request fills, valid through the call.
    let ok = unsafe { ioctl(fd, TIOCGWINSZ, &mut w as *mut Winsize) } == 0;
    (ok && w.columns > 0 && w.rows > 0).then(|| [w.columns, w.rows, w.width, w.height].map(u32::from))
}

/// The size of the terminal in columns, rows and pixels (0 where it does not say), if the program has one.
pub(crate) fn size() -> Option<[u32; 4]> {
    [1, 2, 0].into_iter().find_map(size_of_fd).or_else(|| size_of_fd(File::open("/dev/tty").ok()?.as_raw_fd()))
}

/// What a terminal that does not know its size is taken to have: what the shell says, or the 80 by 24 of old.
fn size_or_guess(fd: c_int) -> [u32; 4] {
    size_of_fd(fd).unwrap_or_else(|| {
        let n = |name, or| {
            std::env::var(name).ok().and_then(|v| v.parse().ok()).filter(|n| (1..=9999).contains(n)).unwrap_or(or)
        };
        [n("COLUMNS", 80), n("LINES", 24), 0, 0]
    })
}

fn set_up(found: &Termios, signal_keys: bool) -> Termios {
    let mut t = *found;
    t.c_iflag &= !(IGNBRK | BRKINT | PARMRK | INPCK | ISTRIP | INLCR | IGNCR | ICRNL | IXON);
    t.c_oflag &= !OPOST;
    t.c_lflag &= !(ECHO | ECHONL | ICANON | IEXTEN | ISIG);
    if signal_keys {
        t.c_lflag |= ISIG;
    }
    t.c_cflag = t.c_cflag & !PARENB | CS8;
    (t.c_cc[VMIN], t.c_cc[VTIME]) = (1, 0);
    t
}

impl Session {
    pub fn open(setup: Setup) -> Result<Session, PlatformError> {
        let (stdin, stdout) = (std::io::stdin().is_terminal(), std::io::stdout().is_terminal());
        let file = if stdin && stdout {
            None
        } else {
            let f = File::options().read(true).write(true).open("/dev/tty");
            Some(f.map_err(|_| PlatformError::new(ErrorKind::Unsupported, "this program does not run in a terminal"))?)
        };
        let fd = |std: bool, n: c_int| if std { n } else { file.as_ref().map_or(n, |f| f.as_raw_fd()) };
        let (input, output) = (fd(stdin, 0), fd(stdout, 1));
        let mut found = std::mem::MaybeUninit::uninit();
        // SAFETY: the structure the call fills; read only when it did.
        let found = unsafe {
            if tcgetattr(input, found.as_mut_ptr()) != 0 {
                return Err(io("the terminal's modes"));
            }
            found.assume_init()
        };
        let pair = || -> std::io::Result<_> {
            let (a, b) = UnixStream::pair()?;
            a.set_nonblocking(true)?;
            b.set_nonblocking(true)?;
            Ok((a, b))
        };
        let (wake, teller) = pair().map_err(|e| PlatformError::io(format!("waiting for the terminal: {e}")))?;
        if OPEN.swap(true, SeqCst) {
            return Err(PlatformError::invalid("the terminal is open already: one at a time"));
        }
        let restore = Box::into_raw(Box::new(Restore {
            input,
            output,
            // SAFETY: asks only.
            pid: unsafe { getpid() },
            found,
            ours: set_up(&found, setup.signal_keys),
            enter: setup.enter,
            leave: setup.leave,
        }));
        WAKE.store(teller.as_raw_fd(), SeqCst);
        WORDS.store(0, SeqCst);
        OWNER.store(me(), SeqCst);
        CURRENT.store(restore, SeqCst);
        // (from here its drop puts everything back)
        let size = size_or_guess(output);
        let mut s = Session { input, output, _file: file, wake, _teller: teller, size, looks: None, restore };
        watch_ends();
        take_signals();
        if !enter_now() {
            return Err(io("setting up the terminal"));
        }
        s.looks = looks(input);
        Ok(s)
    }

    /// Columns, rows and pixels, as they are now.
    pub fn size(&self) -> [u32; 4] {
        size_or_guess(self.output)
    }

    /// Ours again, if a panic that was caught put it back.
    fn inside(&mut self) -> Result<(), PlatformError> {
        OWNER.store(me(), SeqCst);
        // SAFETY: the session's own, freed when it is dropped.
        if unsafe { getpid() != (*self.restore).pid } {
            return Err(PlatformError::invalid("the terminal belongs to the process that opened it"));
        }
        if !INSIDE.load(SeqCst) {
            if !enter_now() {
                return Err(io("setting up the terminal"));
            }
            tell(RESUMED);
        }
        Ok(())
    }

    /// Whether someone else set the terminal's modes, as a shell does when it takes over from a program that was stopped.
    fn changed(&self) -> bool {
        // SAFETY: asks only. (In the background the modes are another program's, and rightly so.)
        let front = unsafe { tcgetpgrp(self.input) == getpgrp() };
        front && looks(self.input).is_some_and(|l| self.looks.is_some_and(|ours| l != ours))
    }

    pub fn write(&mut self, bytes: &[u8]) -> Result<(), PlatformError> {
        self.inside()?;
        // SAFETY: a descriptor of the session's.
        if unsafe { put(self.output, bytes, true) } {
            Ok(())
        } else {
            Err(io("writing to the terminal"))
        }
    }

    /// The next thing that happens, or `Nothing` after `most`.
    pub fn wait(&mut self, most: Duration) -> Result<Word, PlatformError> {
        let end = Instant::now().checked_add(most); // (none: for ever)
        loop {
            self.inside()?;
            let mut drain = [0u8; 64];
            while (&self.wake).read(&mut drain).is_ok_and(|n| n == drain.len()) {}
            let mut words = WORDS.swap(0, SeqCst);
            if words == 0 && self.changed() {
                words = CONTINUED;
            }
            if words != 0 {
                // stopped in a way that cannot be caught, so the shell has changed things: set it up anew
                if words & RESUMED != 0 || enter_now() {
                    return Ok(Word::Resumed);
                }
                // (it cannot be when the terminal is gone: reading tells)
            }
            if let Some(size) = size_of_fd(self.output).filter(|&s| s != self.size) {
                self.size = size;
                return Ok(Word::Resized(size));
            }
            let left = end.map(|e| e.saturating_duration_since(Instant::now()));
            // rounded up, so that the last part is waited for too
            let ms = left.map_or(ONE_WAIT, |d| d.as_nanos().div_ceil(1_000_000).min(ONE_WAIT)) as c_int;
            match ready::readable([self.input, self.wake.as_raw_fd()], ms) {
                Some([true, _]) => {
                    if let Some(w) = self.read()? {
                        return Ok(w);
                    }
                }
                Some([false, false]) if left.is_some_and(|d| d.is_zero()) => return Ok(Word::Nothing),
                Some(_) => {}
                None if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {}
                None => return Err(io("waiting for the terminal")),
            }
        }
    }

    fn read(&mut self) -> Result<Option<Word>, PlatformError> {
        let mut buf = [0u8; 4096];
        // SAFETY: a buffer of that length.
        let n = unsafe { read(self.input, buf.as_mut_ptr() as *mut c_void, buf.len()) };
        if n > 0 {
            return Ok(Some(Word::Bytes(buf[..n as usize].to_vec())));
        }
        if n == 0 {
            return Ok(Some(Word::Ended));
        }
        const EIO: i32 = 5;
        const ENXIO: i32 = 6;
        let e = std::io::Error::last_os_error();
        match e.kind() {
            std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock => Ok(None),
            _ if matches!(e.raw_os_error(), Some(EIO | ENXIO)) => Ok(Some(Word::Ended)), // the terminal is gone
            _ => Err(PlatformError::io(format!("reading from the terminal: {e}"))),
        }
    }

    /// Stops the program, as Ctrl+Z does; returns when it goes on.
    pub fn suspend(&mut self) -> Result<(), PlatformError> {
        self.inside()?;
        if !is_ours(SIGTSTP) {
            return Err(PlatformError::new(ErrorKind::Unsupported, "this program is not to be stopped"));
        }
        WORDS.fetch_and(!RESUMED, SeqCst);
        // SAFETY: no pointers. The whole group, as the key does it.
        if unsafe { kill(0, SIGTSTP) } != 0 {
            return Err(io("stopping the program"));
        }
        // Another thread's handler may be the one that stops it: wait for its word (in steps, as the time stopped counts).
        for _ in 0..400 {
            if WORDS.load(SeqCst) & RESUMED != 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }

    /// Runs `f` with the terminal as it was found. With `lent`, Ctrl+C is meant for the program that `f` runs.
    pub fn outside<R>(&mut self, lent: bool, f: impl FnOnce() -> R) -> Result<R, PlatformError> {
        struct Back;
        impl Drop for Back {
            fn drop(&mut self) {
                LENT.store(false, SeqCst);
            }
        }
        self.inside()?;
        LENT.store(lent, SeqCst);
        let back = Back;
        leave_now();
        let r = f();
        drop(back);
        self.inside()?;
        Ok(r)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the session's own, freed below.
        let mine = unsafe { getpid() == (*self.restore).pid };
        leave_now();
        give_signals_back();
        CURRENT.store(std::ptr::null_mut(), SeqCst);
        INSIDE.store(false, SeqCst);
        WAKE.store(-1, SeqCst);
        while BUSY.load(SeqCst) != 0 {
            std::thread::yield_now(); // a handler on another thread may still look at it
        }
        // SAFETY: made by `open`, and no one sees it any more.
        drop(unsafe { Box::from_raw(self.restore) });
        OPEN.store(false, SeqCst);
        if mine {
            show_later();
        }
    }
}
