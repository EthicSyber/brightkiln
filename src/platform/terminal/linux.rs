//! What Linux calls things: the numbers and structures of its C libraries (glibc's and musl's are the same here).

use std::ffi::{c_int, c_ulong};

pub const SIGHUP: i32 = 1;
pub const SIGINT: i32 = 2;
pub const SIGQUIT: i32 = 3;
pub const SIGILL: i32 = 4;
pub const SIGTRAP: i32 = 5;
pub const SIGABRT: i32 = 6;
pub const SIGBUS: i32 = 7;
pub const SIGFPE: i32 = 8;
pub const SIGSEGV: i32 = 11;
pub const SIGTERM: i32 = 15;
pub const SIGCONT: i32 = 18;
pub const SIGTSTP: i32 = 20;
pub const SIGTTOU: i32 = 22;
pub const SIGWINCH: i32 = 28;
pub const SIGSYS: i32 = 31;

pub const SA_SIGINFO: i32 = 0x4;
pub const SA_ONSTACK: i32 = 0x0800_0000;
pub const SA_RESTART: i32 = 0x1000_0000;
pub const SIG_BLOCK: i32 = 0;
pub const SIG_UNBLOCK: i32 = 1;
pub const SIG_SETMASK: i32 = 2;

pub const BRKINT: u32 = 0x2;
pub const IGNBRK: u32 = 0x1;
pub const PARMRK: u32 = 0x8;
pub const INPCK: u32 = 0x10;
pub const ISTRIP: u32 = 0x20;
pub const INLCR: u32 = 0x40;
pub const IGNCR: u32 = 0x80;
pub const ICRNL: u32 = 0x100;
pub const IXON: u32 = 0x400;
pub const OPOST: u32 = 0x1;
pub const CS8: u32 = 0x30;
pub const PARENB: u32 = 0x100;
pub const ISIG: u32 = 0x1;
pub const ICANON: u32 = 0x2;
pub const ECHO: u32 = 0x8;
pub const ECHONL: u32 = 0x40;
pub const IEXTEN: u32 = 0x8000;
pub const VTIME: usize = 5;
pub const VMIN: usize = 6;
pub const TCSANOW: i32 = 0;
pub const TIOCGWINSZ: c_ulong = 0x5413;

/// A set of flags of a [`Termios`].
pub type Flags = u32;

/// `struct termios`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Termios {
    pub c_iflag: Flags,
    pub c_oflag: Flags,
    pub c_cflag: Flags,
    pub c_lflag: Flags,
    pub c_line: u8,
    pub c_cc: [u8; 32],
    pub c_ispeed: u32,
    pub c_ospeed: u32,
}

/// `sigset_t`.
pub type SigSet = [c_ulong; 128 / size_of::<c_ulong>()];

/// `struct sigaction`, its handler as a number (0 is the default, 1 is "ignore").
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SigAction {
    pub handler: usize,
    pub mask: SigSet,
    pub flags: c_int,
    pub restorer: usize,
}

impl SigAction {
    pub const fn new(handler: usize, flags: c_int) -> SigAction {
        SigAction { handler, mask: [0; 128 / size_of::<c_ulong>()], flags, restorer: 0 }
    }
}

extern "C" {
    #[link_name = "__errno_location"]
    pub fn errno() -> *mut c_int;
}
