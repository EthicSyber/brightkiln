//! What macOS calls things: the numbers and structures of its C library.

use std::ffi::{c_int, c_ulong};

pub const SIGHUP: i32 = 1;
pub const SIGINT: i32 = 2;
pub const SIGQUIT: i32 = 3;
pub const SIGILL: i32 = 4;
pub const SIGTRAP: i32 = 5;
pub const SIGABRT: i32 = 6;
pub const SIGFPE: i32 = 8;
pub const SIGBUS: i32 = 10;
pub const SIGSEGV: i32 = 11;
pub const SIGSYS: i32 = 12;
pub const SIGTERM: i32 = 15;
pub const SIGTSTP: i32 = 18;
pub const SIGCONT: i32 = 19;
pub const SIGTTOU: i32 = 22;
pub const SIGWINCH: i32 = 28;

pub const SA_ONSTACK: i32 = 0x1;
pub const SA_RESTART: i32 = 0x2;
pub const SA_SIGINFO: i32 = 0x40;
pub const SIG_BLOCK: i32 = 1;
pub const SIG_UNBLOCK: i32 = 2;
pub const SIG_SETMASK: i32 = 3;

pub const IGNBRK: u64 = 0x1;
pub const BRKINT: u64 = 0x2;
pub const PARMRK: u64 = 0x8;
pub const INPCK: u64 = 0x10;
pub const ISTRIP: u64 = 0x20;
pub const INLCR: u64 = 0x40;
pub const IGNCR: u64 = 0x80;
pub const ICRNL: u64 = 0x100;
pub const IXON: u64 = 0x200;
pub const OPOST: u64 = 0x1;
pub const CS8: u64 = 0x300;
pub const PARENB: u64 = 0x1000;
pub const ECHO: u64 = 0x8;
pub const ECHONL: u64 = 0x10;
pub const ISIG: u64 = 0x80;
pub const ICANON: u64 = 0x100;
pub const IEXTEN: u64 = 0x400;
pub const VMIN: usize = 16;
pub const VTIME: usize = 17;
pub const TCSANOW: i32 = 0;
pub const TIOCGWINSZ: c_ulong = 0x4008_7468;

/// A set of flags of a [`Termios`].
pub type Flags = u64;

/// `struct termios`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Termios {
    pub c_iflag: Flags,
    pub c_oflag: Flags,
    pub c_cflag: Flags,
    pub c_lflag: Flags,
    pub c_cc: [u8; 20],
    pub c_ispeed: u64,
    pub c_ospeed: u64,
}

/// `sigset_t`.
pub type SigSet = u32;

/// `struct sigaction`, its handler as a number (0 is the default, 1 is "ignore").
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SigAction {
    pub handler: usize,
    pub mask: SigSet,
    pub flags: c_int,
}

impl SigAction {
    pub const fn new(handler: usize, flags: c_int) -> SigAction {
        SigAction { handler, mask: 0, flags }
    }
}

extern "C" {
    #[link_name = "__error"]
    pub fn errno() -> *mut c_int;
}
