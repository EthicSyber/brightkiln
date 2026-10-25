//! Gamepads through evdev, on Linux.
//!
//! Written from the kernel's documented input interface (`linux/input.h`, `Documentation/input/`): the structures,
//! codes and ioctl requests are declared here, so nothing but the C library's `read`, `write`, `ioctl`, `poll` and
//! `inotify` calls is involved, and no extra library (libudev, libevdev) is needed.
//!
//! **Finding pads.** Every `/dev/input/event*` node is opened (read and write when allowed, for rumble; read only
//! otherwise) and asked what it has; it is a pad if it has a joystick or gamepad button (`BTN_JOYSTICK` to
//! `BTN_THUMBR`), so keyboards, mice, touchpads and motion sensors are closed again at once. An inotify watch on the
//! directory says when nodes appear, change permission (udev grants access just after creating a node) or go away;
//! where inotify is not available, the directory is looked at again every two seconds. A pad that is unplugged is
//! noticed by its node hanging up.
//!
//! **Reading.** Nothing runs on a thread of its own: [`Backend::poll`] asks `poll(2)` which nodes have input, without
//! waiting, and reads what is there. Each key and absolute axis becomes a raw control (keys by code, gamepad and joystick
//! buttons first; axes by code; each `ABS_HATnX`/`ABS_HATnY` pair is one hat). When a pad is opened, and after the
//! kernel says it dropped events (`SYN_DROPPED`), the whole state is asked for and reported, so nothing stays stuck.
//!
//! **Mappings** are written in event codes. The Xbox one follows how the kernel presents those pads: `xpad` over USB
//! (right stick `ABS_RX`/`ABS_RY`, triggers `ABS_Z`/`ABS_RZ`, the X button as `BTN_X`) and the HID driver over
//! Bluetooth (right stick `ABS_Z`/`ABS_RZ`, triggers `ABS_BRAKE`/`ABS_GAS`, View and Xbox as `KEY_BACK` and
//! `KEY_HOMEPAGE`, the same buttons as the macOS recording). Other gamepads get the kernel's own layout for gamepads
//! (`BTN_SOUTH`, `BTN_NORTH`... by position), which the DualShock 4 and DualSense (`hid-playstation`, `hid-sony`) and
//! the Switch Pro Controller (`hid-nintendo`) follow, with `ABS_Z`/`ABS_RZ` as analog triggers where there are some;
//! joysticks get a guess by button order. None of these has been checked on a real pad yet, so all are marked not
//! known.
//!
//! **Rumble** uploads one `FF_RUMBLE` effect per pad and plays it; the kernel stops it after its length (at most 65.5
//! seconds; a longer rumble is played again), and `poll` stops it at the deadline too. It needs write access to the
//! node, which desktop sessions normally grant for gamepads.
//!
//! **Testing without a pad.** The tests run the backend against a *fake* `/dev/input` (the `sys` module at the bottom,
//! compiled for tests on every platform, Linux included) that checks every ioctl request's encoding and size, keeps
//! per-file event queues, hangs up unplugged nodes, raises inotify events and counts open files.
//! `scripts/check_evdev_decls.sh` checks the declarations against the system's `linux/input.h`.

use super::mapping::scale;
use super::Backend;
use super::{
    kind_for_vendor, DeviceDesc, Half, Mapping, RawEvent, Source, Target, BK_PAD_AXIS_LEFTX, BK_PAD_AXIS_LEFTY,
    BK_PAD_AXIS_RIGHTX, BK_PAD_AXIS_RIGHTY, BK_PAD_AXIS_TRIGGERLEFT, BK_PAD_AXIS_TRIGGERRIGHT, BK_PAD_BUTTON_BACK,
    BK_PAD_BUTTON_DPAD_DOWN, BK_PAD_BUTTON_DPAD_LEFT, BK_PAD_BUTTON_DPAD_RIGHT, BK_PAD_BUTTON_DPAD_UP,
    BK_PAD_BUTTON_EAST, BK_PAD_BUTTON_GUIDE, BK_PAD_BUTTON_LEFTSHOULDER, BK_PAD_BUTTON_LEFTSTICK, BK_PAD_BUTTON_MISC1,
    BK_PAD_BUTTON_NORTH, BK_PAD_BUTTON_RIGHTSHOULDER, BK_PAD_BUTTON_RIGHTSTICK, BK_PAD_BUTTON_SOUTH,
    BK_PAD_BUTTON_START, BK_PAD_BUTTON_WEST, BK_PAD_HAT_DOWN, BK_PAD_HAT_LEFT, BK_PAD_HAT_RIGHT, BK_PAD_HAT_UP,
    BK_PAD_MAX_RAW,
};
use std::collections::{HashMap, HashSet};
use std::ffi::{c_long, c_ulong, c_void};
use std::time::{Duration, Instant};

// --- The kernel's interface, as `linux/input.h` and `linux/input-event-codes.h` define it ---

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;
const EV_FF: u16 = 0x15;
const SYN_REPORT: u16 = 0;
const SYN_DROPPED: u16 = 3;
const KEY_MAX: usize = 0x2ff;
const ABS_MAX: usize = 0x3f;
const FF_MAX: usize = 0x7f;
const FF_RUMBLE: u16 = 0x50;

const KEY_BACK: u16 = 0x9e;
const KEY_RECORD: u16 = 0xa7;
const KEY_HOMEPAGE: u16 = 0xac;
const BTN_JOYSTICK: u16 = 0x120;
const BTN_SOUTH: u16 = 0x130;
const BTN_EAST: u16 = 0x131;
/// `BTN_X`: the kernel's north, but the X (west) button of Xbox pads.
const BTN_NORTH: u16 = 0x133;
/// `BTN_Y`: the kernel's west, but the Y (north) button of Xbox pads.
const BTN_WEST: u16 = 0x134;
const BTN_TL: u16 = 0x136;
const BTN_TR: u16 = 0x137;
const BTN_TL2: u16 = 0x138;
const BTN_TR2: u16 = 0x139;
const BTN_SELECT: u16 = 0x13a;
const BTN_START: u16 = 0x13b;
const BTN_MODE: u16 = 0x13c;
const BTN_THUMBL: u16 = 0x13d;
const BTN_THUMBR: u16 = 0x13e;
const BTN_DPAD_UP: u16 = 0x220;
const BTN_DPAD_DOWN: u16 = 0x221;
const BTN_DPAD_LEFT: u16 = 0x222;
const BTN_DPAD_RIGHT: u16 = 0x223;

const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_Z: u16 = 0x02;
const ABS_RX: u16 = 0x03;
const ABS_RY: u16 = 0x04;
const ABS_RZ: u16 = 0x05;
const ABS_GAS: u16 = 0x09;
const ABS_BRAKE: u16 = 0x0a;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT3Y: u16 = 0x17;
const ABS_MISC: u16 = 0x28;

/// `struct input_event`: the time is two longs on every architecture the kernel's header serves.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct InputEvent {
    pub time: [c_long; 2],
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

/// `struct input_id`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct InputId {
    pub bustype: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
}

/// `struct input_absinfo`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct AbsInfo {
    pub value: i32,
    pub minimum: i32,
    pub maximum: i32,
    pub fuzz: i32,
    pub flat: i32,
    pub resolution: i32,
}

/// `struct ff_periodic_effect`: only here because it is the largest member of the union, so it sets the size.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FfPeriodic {
    waveform: u16,
    period: u16,
    magnitude: i16,
    offset: i16,
    phase: u16,
    envelope: [u16; 4],
    custom_len: u32,
    custom_data: *mut i16,
}

/// The union in `struct ff_effect`; a rumble is (strong magnitude, weak magnitude).
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) union FfUnion {
    pub rumble: [u16; 2],
    periodic: FfPeriodic,
}

/// `struct ff_effect`. `trigger` is (button, interval), `replay` is (length in ms, delay).
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct FfEffect {
    pub kind: u16,
    pub id: i16,
    pub direction: u16,
    pub trigger: [u16; 2],
    pub replay: [u16; 2],
    pub u: FfUnion,
}

/// The kernel's `_IOC` encoding: generic, or the one PowerPC, MIPS and SPARC use (direction bits 4/2, 13 size bits).
#[cfg(any(
    target_arch = "powerpc",
    target_arch = "powerpc64",
    target_arch = "mips",
    target_arch = "mips64",
    target_arch = "mips32r6",
    target_arch = "mips64r6",
    target_arch = "sparc",
    target_arch = "sparc64"
))]
mod ioc {
    pub const WRITE: u64 = 4;
    pub const READ: u64 = 2;
    pub const SIZE_BITS: u64 = 13;
}
#[cfg(not(any(
    target_arch = "powerpc",
    target_arch = "powerpc64",
    target_arch = "mips",
    target_arch = "mips64",
    target_arch = "mips32r6",
    target_arch = "mips64r6",
    target_arch = "sparc",
    target_arch = "sparc64"
)))]
mod ioc {
    pub const WRITE: u64 = 1;
    pub const READ: u64 = 2;
    pub const SIZE_BITS: u64 = 14;
}

/// An `'E'` (evdev) request number.
const fn ioc(dir: u64, nr: u64, size: usize) -> c_ulong {
    ((dir << (16 + ioc::SIZE_BITS)) | ((size as u64) << 16) | ((b'E' as u64) << 8) | nr) as c_ulong
}
const fn eviocgid() -> c_ulong {
    ioc(ioc::READ, 0x02, std::mem::size_of::<InputId>())
}
const fn eviocgname(len: usize) -> c_ulong {
    ioc(ioc::READ, 0x06, len)
}
const fn eviocgkey(len: usize) -> c_ulong {
    ioc(ioc::READ, 0x18, len)
}
const fn eviocgbit(ev: u16, len: usize) -> c_ulong {
    ioc(ioc::READ, 0x20 + ev as u64, len)
}
const fn eviocgabs(abs: u16) -> c_ulong {
    ioc(ioc::READ, 0x40 + abs as u64, std::mem::size_of::<AbsInfo>())
}
const fn eviocsff() -> c_ulong {
    ioc(ioc::WRITE, 0x80, std::mem::size_of::<FfEffect>())
}

// poll(2) and inotify(7); these values are the same on every Linux architecture.
const POLLIN: i16 = 0x1;
const POLLERR: i16 = 0x8;
const POLLHUP: i16 = 0x10;
const POLLNVAL: i16 = 0x20;
const IN_ATTRIB: u32 = 0x4;
const IN_MOVED_TO: u32 = 0x80;
const IN_CREATE: u32 = 0x100;
const IN_DELETE: u32 = 0x200;
const IN_Q_OVERFLOW: u32 = 0x4000;
const EINTR: i32 = 4;

/// `struct pollfd`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PollFd {
    pub fd: i32,
    pub events: i16,
    pub revents: i16,
}

// --- Raw controls and mappings ---

const fn bit(bits: &[u8], n: usize) -> bool {
    n / 8 < bits.len() && bits[n / 8] & (1 << (n % 8)) != 0
}

/// What a device reports, as asked of it when it is opened.
#[derive(Clone, Debug, Default)]
pub(crate) struct Caps {
    pub name: String,
    pub id: InputId,
    pub keys: Vec<u16>,
    pub abs: Vec<(u16, AbsInfo)>,
    pub rumble: bool,
}

impl Caps {
    /// A pad has at least one joystick or gamepad button.
    pub fn is_pad(&self) -> bool {
        self.keys.iter().any(|k| (BTN_JOYSTICK..=BTN_THUMBR).contains(k))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AbsCtl {
    Axis(u16),
    HatX(u16),
    HatY(u16),
}

/// A device's raw controls.
#[derive(Clone, Debug, Default)]
pub(crate) struct Layout {
    /// Raw button index by key code.
    keys: HashMap<u16, u16>,
    /// By axis code: the control and the axis's range.
    abs: HashMap<u16, (AbsCtl, i32, i32)>,
    pub buttons: usize,
    pub axes: usize,
    pub hats: usize,
}

impl Layout {
    /// Buttons: the button codes (0x100 up) in code order, then keyboard-style keys (Back, Home, Record...). Axes: every
    /// absolute axis up to `ABS_MISC` but the hats, in code order. Hats: `ABS_HAT0` to `ABS_HAT3`, each X/Y pair one.
    /// Axes with an empty range are left out.
    pub fn new(caps: &Caps) -> Self {
        let mut keys = caps.keys.clone();
        keys.sort_by_key(|&k| (k < 0x100, k));
        keys.dedup();
        let mut l = Layout::default();
        for k in keys.into_iter().take(BK_PAD_MAX_RAW) {
            l.keys.insert(k, l.buttons as u16);
            l.buttons += 1;
        }
        let mut abs: Vec<(u16, AbsInfo)> =
            caps.abs.iter().copied().filter(|(c, a)| *c <= ABS_MISC && a.minimum < a.maximum).collect();
        abs.sort_by_key(|x| x.0);
        abs.dedup_by_key(|x| x.0);
        for &(code, a) in &abs {
            if (ABS_HAT0X..=ABS_HAT3Y).contains(&code) || l.axes >= BK_PAD_MAX_RAW {
                continue;
            }
            l.abs.insert(code, (AbsCtl::Axis(l.axes as u16), a.minimum, a.maximum));
            l.axes += 1;
        }
        for n in 0..4u16 {
            let (x, y) = (ABS_HAT0X + 2 * n, ABS_HAT0X + 2 * n + 1);
            let range = |c| abs.iter().find(|a| a.0 == c).map(|a| (a.1.minimum, a.1.maximum));
            let (rx, ry) = (range(x), range(y));
            if rx.is_none() && ry.is_none() {
                continue;
            }
            let i = l.hats as u16;
            l.hats += 1;
            if let Some((lo, hi)) = rx {
                l.abs.insert(x, (AbsCtl::HatX(i), lo, hi));
            }
            if let Some((lo, hi)) = ry {
                l.abs.insert(y, (AbsCtl::HatY(i), lo, hi));
            }
        }
        l
    }

    pub fn button(&self, code: u16) -> Option<u16> {
        self.keys.get(&code).copied()
    }

    pub fn axis(&self, code: u16) -> Option<u16> {
        match self.abs.get(&code) {
            Some(&(AbsCtl::Axis(i), _, _)) => Some(i),
            _ => None,
        }
    }

    pub fn hat(&self, n: u16) -> Option<u16> {
        self.abs.values().find_map(|&(c, _, _)| match c {
            AbsCtl::HatX(i) | AbsCtl::HatY(i) if n == i => Some(i),
            _ => None,
        })
    }
}

/// -1, 0 or 1: which side of the middle of its range a hat axis is on.
fn side(v: i32, min: i32, max: i32) -> i8 {
    let (v2, mid2) = (2 * v as i64, min as i64 + max as i64);
    (v2 > mid2) as i8 - (v2 < mid2) as i8
}

/// A hat's direction bits from its two sides.
fn hat_bits(x: i8, y: i8) -> u8 {
    let mut b = 0;
    if x < 0 {
        b |= BK_PAD_HAT_LEFT;
    }
    if x > 0 {
        b |= BK_PAD_HAT_RIGHT;
    }
    if y < 0 {
        b |= BK_PAD_HAT_UP;
    }
    if y > 0 {
        b |= BK_PAD_HAT_DOWN;
    }
    b
}

/// One line of a mapping table: an event code, or for a hat (its number, the directions), to a standard control.
#[derive(Clone, Copy, Debug)]
enum Code {
    Key(u16),
    Abs(u16),
    Hat(u16, u8),
}

const fn key(code: u16, b: i32) -> (Code, Target) {
    (Code::Key(code), Target::Button(b))
}
const fn abs(code: u16, a: i32) -> (Code, Target) {
    (Code::Abs(code), Target::Axis(a))
}

const DPAD: [(Code, Target); 8] = [
    key(BTN_DPAD_UP, BK_PAD_BUTTON_DPAD_UP),
    key(BTN_DPAD_DOWN, BK_PAD_BUTTON_DPAD_DOWN),
    key(BTN_DPAD_LEFT, BK_PAD_BUTTON_DPAD_LEFT),
    key(BTN_DPAD_RIGHT, BK_PAD_BUTTON_DPAD_RIGHT),
    (Code::Hat(0, BK_PAD_HAT_UP), Target::Button(BK_PAD_BUTTON_DPAD_UP)),
    (Code::Hat(0, BK_PAD_HAT_DOWN), Target::Button(BK_PAD_BUTTON_DPAD_DOWN)),
    (Code::Hat(0, BK_PAD_HAT_LEFT), Target::Button(BK_PAD_BUTTON_DPAD_LEFT)),
    (Code::Hat(0, BK_PAD_HAT_RIGHT), Target::Button(BK_PAD_BUTTON_DPAD_RIGHT)),
];

/// Xbox pads, as `xpad` (USB) and the HID driver (Bluetooth) present them. Both drivers' View, Xbox and Share codes are
/// listed; a pad has one or the other.
const XBOX_BUTTONS: [(Code, Target); 14] = [
    key(BTN_SOUTH, BK_PAD_BUTTON_SOUTH),
    key(BTN_EAST, BK_PAD_BUTTON_EAST),
    key(BTN_NORTH, BK_PAD_BUTTON_WEST),
    key(BTN_WEST, BK_PAD_BUTTON_NORTH),
    key(BTN_TL, BK_PAD_BUTTON_LEFTSHOULDER),
    key(BTN_TR, BK_PAD_BUTTON_RIGHTSHOULDER),
    key(BTN_SELECT, BK_PAD_BUTTON_BACK),
    key(KEY_BACK, BK_PAD_BUTTON_BACK),
    key(BTN_START, BK_PAD_BUTTON_START),
    key(BTN_MODE, BK_PAD_BUTTON_GUIDE),
    key(KEY_HOMEPAGE, BK_PAD_BUTTON_GUIDE),
    key(BTN_THUMBL, BK_PAD_BUTTON_LEFTSTICK),
    key(BTN_THUMBR, BK_PAD_BUTTON_RIGHTSTICK),
    key(KEY_RECORD, BK_PAD_BUTTON_MISC1),
];

/// Any other gamepad, by the kernel's own layout (`Documentation/input/gamepad.rst`): buttons by position.
const GAMEPAD_BUTTONS: [(Code, Target); 11] = [
    key(BTN_SOUTH, BK_PAD_BUTTON_SOUTH),
    key(BTN_EAST, BK_PAD_BUTTON_EAST),
    key(BTN_NORTH, BK_PAD_BUTTON_NORTH),
    key(BTN_WEST, BK_PAD_BUTTON_WEST),
    key(BTN_TL, BK_PAD_BUTTON_LEFTSHOULDER),
    key(BTN_TR, BK_PAD_BUTTON_RIGHTSHOULDER),
    key(BTN_SELECT, BK_PAD_BUTTON_BACK),
    key(BTN_START, BK_PAD_BUTTON_START),
    key(BTN_MODE, BK_PAD_BUTTON_GUIDE),
    key(BTN_THUMBL, BK_PAD_BUTTON_LEFTSTICK),
    key(BTN_THUMBR, BK_PAD_BUTTON_RIGHTSTICK),
];

/// A joystick with no gamepad buttons: its buttons in order, as the most common pads have them.
const JOYSTICK_ORDER: [i32; 11] = [
    BK_PAD_BUTTON_SOUTH,
    BK_PAD_BUTTON_EAST,
    BK_PAD_BUTTON_WEST,
    BK_PAD_BUTTON_NORTH,
    BK_PAD_BUTTON_LEFTSHOULDER,
    BK_PAD_BUTTON_RIGHTSHOULDER,
    BK_PAD_BUTTON_BACK,
    BK_PAD_BUTTON_START,
    BK_PAD_BUTTON_LEFTSTICK,
    BK_PAD_BUTTON_RIGHTSTICK,
    BK_PAD_BUTTON_GUIDE,
];

/// Sticks and triggers: X/Y left; with `ABS_RX` (xpad and most drivers) RX/RY right and Z/RZ triggers, otherwise
/// Z/RZ right (HID devices); `ABS_BRAKE`/`ABS_GAS` triggers. A trigger with no axis is its digital `BTN_TL2`/`BTN_TR2`
/// (a pad with both, such as a DualSense, sets the button early in the pull, which would make the trigger jump to 1).
fn axes(l: &Layout) -> Vec<(Code, Target)> {
    let mut v = vec![abs(ABS_X, BK_PAD_AXIS_LEFTX), abs(ABS_Y, BK_PAD_AXIS_LEFTY)];
    let (mut left, mut right) = (vec![ABS_BRAKE], vec![ABS_GAS]);
    if l.axis(ABS_RX).is_some() {
        v.extend([abs(ABS_RX, BK_PAD_AXIS_RIGHTX), abs(ABS_RY, BK_PAD_AXIS_RIGHTY)]);
        left.push(ABS_Z);
        right.push(ABS_RZ);
    } else {
        v.extend([abs(ABS_Z, BK_PAD_AXIS_RIGHTX), abs(ABS_RZ, BK_PAD_AXIS_RIGHTY)]);
    }
    for (codes, button, target) in
        [(left, BTN_TL2, BK_PAD_AXIS_TRIGGERLEFT), (right, BTN_TR2, BK_PAD_AXIS_TRIGGERRIGHT)]
    {
        v.extend(codes.iter().map(|&c| abs(c, target)));
        if codes.iter().all(|&c| l.axis(c).is_none()) {
            v.push((Code::Key(button), Target::Axis(target)));
        }
    }
    v
}

/// Pads whose Linux mapping has been checked on the device, as (vendor, product) (none yet).
const CHECKED: &[(u16, u16)] = &[];

/// The mapping for a device, and whether it has been checked on that device.
pub(crate) fn mapping_for(vendor: u16, product: u16, l: &Layout) -> (Mapping, bool) {
    let mut table: Vec<(Code, Target)> = Vec::new();
    if vendor == 0x045e {
        table.extend(XBOX_BUTTONS);
    } else if l.button(BTN_SOUTH).is_some() {
        table.extend(GAMEPAD_BUTTONS);
    } else {
        // A joystick: its buttons by raw order (the raw index is the code's rank, so look the codes up by index).
        let mut codes: Vec<(u16, u16)> = l.keys.iter().map(|(&c, &i)| (i, c)).collect();
        codes.sort();
        table.extend(codes.iter().zip(JOYSTICK_ORDER).map(|(&(_, c), b)| key(c, b)));
    }
    let known = CHECKED.contains(&(vendor, product));
    table.extend(axes(l));
    table.extend(DPAD);
    let mut binds = Vec::new();
    for (from, target) in table {
        let source = match from {
            Code::Key(c) => l.button(c).map(Source::Button),
            Code::Abs(c) => l.axis(c).map(|index| Source::Axis { index, half: Half::Whole, invert: false }),
            Code::Hat(n, mask) => l.hat(n).map(|index| Source::Hat { index, mask }),
        };
        if let Some(s) = source {
            binds.push((s, target));
        }
    }
    (Mapping { kind: kind_for_vendor(vendor), binds }, known)
}

// --- The backend ---

/// How often the directory is looked at again when inotify is not there (sooner in the tests).
const RESCAN: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 2000 });
/// The kernel's longest effect; a longer rumble is played again before this runs out.
const FF_LONGEST_MS: u32 = 65_535;
const FF_REPLAY: Duration = Duration::from_secs(60);

struct Rumble {
    effect: i16,
    until: Option<Instant>,
    replay_at: Option<Instant>,
}

/// An open pad.
struct Dev {
    node: String,
    fd: i32,
    key: u64,
    layout: Layout,
    /// Each hat's (x side, y side).
    hats: Vec<(i8, i8)>,
    /// Events are being skipped after a `SYN_DROPPED`, until the next `SYN_REPORT`.
    dropping: bool,
    /// `Some` if the node was opened for writing and the device has `FF_RUMBLE`.
    rumble: Option<Rumble>,
}

pub(crate) struct Evdev {
    dir: String,
    inotify: Option<i32>,
    devices: Vec<Dev>,
    /// Nodes not to open again until inotify says they changed: not pads, or not openable.
    skip: HashSet<String>,
    rescan: bool,
    last_scan: Option<Instant>,
    next_key: u64,
}

/// Ask a device what it has (`None` if it will not say).
fn caps(fd: i32) -> Option<Caps> {
    let mut c = Caps::default();
    // SAFETY: each request is given a buffer of exactly the size encoded in it.
    unsafe {
        let mut name = [0u8; 256];
        if sys::ioctl(fd, eviocgname(name.len()), name.as_mut_ptr() as *mut c_void).is_ok() {
            let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
            c.name = String::from_utf8_lossy(&name[..end]).trim().to_string();
        }
        sys::ioctl(fd, eviocgid(), &mut c.id as *mut InputId as *mut c_void).ok()?;
        let mut evs = [0u8; 4];
        sys::ioctl(fd, eviocgbit(0, evs.len()), evs.as_mut_ptr() as *mut c_void).ok()?;
        if bit(&evs, EV_KEY as usize) {
            let mut keys = [0u8; KEY_MAX / 8 + 1];
            sys::ioctl(fd, eviocgbit(EV_KEY, keys.len()), keys.as_mut_ptr() as *mut c_void).ok()?;
            c.keys = (0..=KEY_MAX).filter(|&k| bit(&keys, k)).map(|k| k as u16).collect();
        }
        if bit(&evs, EV_ABS as usize) {
            let mut axes = [0u8; ABS_MAX / 8 + 1];
            sys::ioctl(fd, eviocgbit(EV_ABS, axes.len()), axes.as_mut_ptr() as *mut c_void).ok()?;
            for a in (0..=ABS_MAX as u16).filter(|&a| bit(&axes, a as usize)) {
                let mut info = AbsInfo::default();
                if sys::ioctl(fd, eviocgabs(a), &mut info as *mut AbsInfo as *mut c_void).is_ok() {
                    c.abs.push((a, info));
                }
            }
        }
        if bit(&evs, EV_FF as usize) {
            let mut ff = [0u8; FF_MAX / 8 + 1];
            if sys::ioctl(fd, eviocgbit(EV_FF, ff.len()), ff.as_mut_ptr() as *mut c_void).is_ok() {
                c.rumble = bit(&ff, FF_RUMBLE as usize);
            }
        }
    }
    (!c.name.is_empty() || c.id.vendor != 0 || !c.keys.is_empty()).then_some(c)
}

/// Is this the name of an event node (`event` and digits)?
fn is_event_node(name: &str) -> bool {
    name.strip_prefix("event").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

impl Evdev {
    /// Watch `/dev/input`. Always succeeds: pads may appear later.
    // Only the Linux build calls it; elsewhere this file is compiled for its tests, which use `watching`
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn start() -> Option<Self> {
        Some(Self::watching("/dev/input"))
    }

    fn watching(dir: &str) -> Self {
        let inotify = sys::inotify_init().ok().and_then(|fd| {
            match sys::inotify_watch(fd, dir, IN_CREATE | IN_DELETE | IN_ATTRIB | IN_MOVED_TO) {
                Ok(_) => Some(fd),
                Err(_) => {
                    sys::close(fd);
                    None
                }
            }
        });
        Self {
            dir: dir.to_string(),
            inotify,
            devices: Vec::new(),
            skip: HashSet::new(),
            rescan: true,
            last_scan: None,
            next_key: 1,
        }
    }

    /// Read the inotify events: forget what was known about each node named, and look at the directory again.
    fn read_inotify(&mut self) {
        let Some(fd) = self.inotify else { return };
        let mut buf = [0u8; 4096];
        loop {
            let mut p = [PollFd { fd, events: POLLIN, revents: 0 }];
            if !matches!(sys::poll(&mut p), Ok(n) if n > 0) || p[0].revents & POLLIN == 0 {
                return;
            }
            let Ok(n) = sys::read(fd, &mut buf) else { return };
            let mut at = 0;
            // struct inotify_event: wd (int), mask, cookie, len (u32), then `len` bytes of NUL-padded name
            while at + 16 <= n {
                let field = |i: usize| u32::from_ne_bytes(buf[at + i..at + i + 4].try_into().unwrap_or([0; 4]));
                let (mask, len) = (field(4), field(12) as usize);
                let name = &buf[(at + 16).min(n)..(at + 16 + len).min(n)];
                let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
                self.skip.remove(String::from_utf8_lossy(&name[..end]).as_ref());
                if mask & IN_Q_OVERFLOW != 0 {
                    self.skip.clear();
                }
                self.rescan = true;
                at += 16 + len;
            }
            if n == 0 {
                return;
            }
        }
    }

    /// Open the event nodes not yet open (or skipped), and drop pads whose node has gone.
    fn scan(&mut self, out: &mut Vec<RawEvent>) {
        self.rescan = false;
        self.last_scan = Some(Instant::now());
        if self.inotify.is_none() {
            self.skip.clear(); // nothing would say a node changed, so try everything again
        }
        let mut names: Vec<String> = sys::list(&self.dir).into_iter().filter(|n| is_event_node(n)).collect();
        names.sort_by_key(|n| (n.len(), n.clone()));
        let gone: Vec<u64> = self.devices.iter().filter(|d| !names.contains(&d.node)).map(|d| d.key).collect();
        for k in gone {
            self.remove(k, out);
        }
        for name in names {
            if self.skip.contains(&name) || self.devices.iter().any(|d| d.node == name) {
                continue;
            }
            if !self.open(&name, out) {
                self.skip.insert(name);
            }
        }
    }

    /// Open a node; true if it is now an open pad.
    fn open(&mut self, name: &str, out: &mut Vec<RawEvent>) -> bool {
        let path = format!("{}/{}", self.dir, name);
        let (fd, writable) = match sys::open(&path, true) {
            Ok(fd) => (fd, true),
            Err(_) => match sys::open(&path, false) {
                Ok(fd) => (fd, false),
                Err(_) => return false,
            },
        };
        let Some(c) = caps(fd).filter(Caps::is_pad) else {
            sys::close(fd);
            return false;
        };
        let layout = Layout::new(&c);
        let (mapping, known) = mapping_for(c.id.vendor, c.id.product, &layout);
        let key = self.next_key;
        self.next_key += 1;
        let name_shown = if c.name.is_empty() { "Gamepad".to_string() } else { c.name.clone() };
        let (buttons, axes, hats) = (layout.buttons, layout.axes, layout.hats);
        out.push(RawEvent::Added(
            key,
            DeviceDesc {
                name: name_shown,
                vendor: c.id.vendor,
                product: c.id.product,
                buttons,
                axes,
                hats,
                mapping,
                known,
            },
        ));
        let rumble = (writable && c.rumble).then_some(Rumble { effect: -1, until: None, replay_at: None });
        let mut d = Dev { node: name.to_string(), fd, key, layout, hats: vec![(0, 0); hats], dropping: false, rumble };
        d.resync(out);
        self.devices.push(d);
        true
    }

    fn remove(&mut self, key: u64, out: &mut Vec<RawEvent>) {
        if let Some(i) = self.devices.iter().position(|d| d.key == key) {
            let d = self.devices.remove(i);
            sys::close(d.fd);
            out.push(RawEvent::Removed(d.key));
        }
    }

    /// Read every pad that has input; drop those that hung up.
    fn read_devices(&mut self, out: &mut Vec<RawEvent>) {
        let mut buf = [InputEvent::default(); 64];
        // A pad sends at most a few hundred events a second, so a few rounds empty the kernel's buffers.
        for _ in 0..16 {
            let mut fds: Vec<PollFd> =
                self.devices.iter().map(|d| PollFd { fd: d.fd, events: POLLIN, revents: 0 }).collect();
            if fds.is_empty() || !matches!(sys::poll(&mut fds), Ok(n) if n > 0) {
                return;
            }
            let mut gone = Vec::new();
            for (p, d) in fds.iter().zip(self.devices.iter_mut()) {
                if p.revents & POLLIN != 0 {
                    // SAFETY: the buffer is plain old data of the kernel's layout, as many bytes as it holds.
                    let bytes = unsafe {
                        std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, std::mem::size_of_val(&buf))
                    };
                    match sys::read(d.fd, bytes) {
                        Ok(n) => {
                            for e in &buf[..n / std::mem::size_of::<InputEvent>()] {
                                d.event(e, out);
                            }
                        }
                        Err(EINTR) => {}
                        Err(_) => gone.push(d.key),
                    }
                } else if p.revents & (POLLERR | POLLHUP | POLLNVAL) != 0 {
                    gone.push(d.key);
                }
            }
            for k in gone {
                self.remove(k, out);
            }
        }
    }

    /// Stop rumbles whose time is up; play long ones again before the kernel stops them.
    fn rumble_timers(&mut self) {
        let now = Instant::now();
        for d in &mut self.devices {
            let Some(r) = d.rumble.as_mut() else { continue };
            if r.until.is_some_and(|t| now >= t) {
                r.until = None;
                r.replay_at = None;
                let _ = play(d.fd, r.effect, false);
            } else if r.replay_at.is_some_and(|t| now >= t) {
                r.replay_at = Some(now + FF_REPLAY);
                let _ = play(d.fd, r.effect, true);
            }
        }
    }
}

/// Start (or stop) an uploaded effect by writing an `EV_FF` event.
fn play(fd: i32, effect: i16, on: bool) -> Result<(), i32> {
    if effect < 0 {
        return Ok(());
    }
    let e = InputEvent { time: [0; 2], kind: EV_FF, code: effect as u16, value: on as i32 };
    // SAFETY: the event is plain old data of the kernel's layout.
    let bytes =
        unsafe { std::slice::from_raw_parts(&e as *const InputEvent as *const u8, std::mem::size_of::<InputEvent>()) };
    sys::write(fd, bytes).map(|_| ())
}

impl Dev {
    fn event(&mut self, e: &InputEvent, out: &mut Vec<RawEvent>) {
        match (e.kind, e.code) {
            (EV_SYN, SYN_DROPPED) => self.dropping = true,
            (EV_SYN, SYN_REPORT) if self.dropping => {
                self.dropping = false;
                self.resync(out);
            }
            _ if self.dropping => {}
            (EV_KEY, code) if e.value != 2 => {
                if let Some(i) = self.layout.button(code) {
                    out.push(RawEvent::Button(self.key, i, e.value != 0));
                }
            }
            (EV_ABS, code) => self.abs(code, e.value, out),
            _ => {}
        }
    }

    fn abs(&mut self, code: u16, v: i32, out: &mut Vec<RawEvent>) {
        let Some(&(ctl, min, max)) = self.layout.abs.get(&code) else { return };
        match ctl {
            AbsCtl::Axis(i) => out.push(RawEvent::Axis(self.key, i, scale(v as i64, min as i64, max as i64))),
            AbsCtl::HatX(i) | AbsCtl::HatY(i) => {
                let Some(h) = self.hats.get_mut(i as usize) else { return };
                let s = side(v, min, max);
                let new = if matches!(ctl, AbsCtl::HatX(_)) { (s, h.1) } else { (h.0, s) };
                if new != *h {
                    *h = new;
                    out.push(RawEvent::Hat(self.key, i, hat_bits(new.0, new.1)));
                }
            }
        }
    }

    /// Report the device's whole state, as the kernel has it now.
    fn resync(&mut self, out: &mut Vec<RawEvent>) {
        let mut keys = [0u8; KEY_MAX / 8 + 1];
        // SAFETY: the buffer is the size encoded in the request.
        if unsafe { sys::ioctl(self.fd, eviocgkey(keys.len()), keys.as_mut_ptr() as *mut c_void) }.is_ok() {
            let mut held: Vec<(u16, u16)> = self.layout.keys.iter().map(|(&c, &i)| (i, c)).collect();
            held.sort();
            for (i, c) in held {
                out.push(RawEvent::Button(self.key, i, bit(&keys, c as usize)));
            }
        }
        let mut codes: Vec<u16> = self.layout.abs.keys().copied().collect();
        codes.sort();
        for c in codes {
            let mut info = AbsInfo::default();
            // SAFETY: as above.
            if unsafe { sys::ioctl(self.fd, eviocgabs(c), &mut info as *mut AbsInfo as *mut c_void) }.is_ok() {
                self.abs(c, info.value, out);
            }
        }
        // A hat centred all along still says so, so a new pad's hats are reported.
        for (i, &(x, y)) in self.hats.iter().enumerate() {
            out.push(RawEvent::Hat(self.key, i as u16, hat_bits(x, y)));
        }
    }

    fn rumble(&mut self, low: f32, high: f32, ms: u32) -> Result<(), String> {
        let fd = self.fd;
        let r = self.rumble.as_mut().ok_or("this pad cannot rumble (or its device is not writable)")?;
        if ms == 0 || (low == 0.0 && high == 0.0) {
            r.until = None;
            r.replay_at = None;
            return play(fd, r.effect, false).map_err(|e| format!("could not stop the rumble (error {e})"));
        }
        let magnitude = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
        let mut effect = FfEffect {
            kind: FF_RUMBLE,
            id: r.effect,
            direction: 0,
            trigger: [0; 2],
            replay: [ms.min(FF_LONGEST_MS) as u16, 0],
            u: FfUnion { rumble: [magnitude(low), magnitude(high)] },
        };
        // SAFETY: the request's size is that of `FfEffect`; the kernel writes the effect's id back into it.
        unsafe { sys::ioctl(fd, eviocsff(), &mut effect as *mut FfEffect as *mut c_void) }
            .map_err(|e| format!("could not set up the rumble (error {e})"))?;
        r.effect = effect.id;
        play(fd, r.effect, true).map_err(|e| format!("could not start the rumble (error {e})"))?;
        let now = Instant::now();
        r.until = Some(now + Duration::from_millis(ms as u64));
        r.replay_at = (ms > FF_LONGEST_MS).then(|| now + FF_REPLAY);
        Ok(())
    }
}

impl Backend for Evdev {
    fn poll(&mut self, out: &mut Vec<RawEvent>) {
        self.read_inotify();
        self.read_devices(out);
        let due = !matches!(self.last_scan, Some(t) if t.elapsed() < RESCAN);
        if self.rescan || (self.inotify.is_none() && due) {
            self.scan(out);
        }
        self.rumble_timers();
    }

    fn rumble(&mut self, key: u64, low: f32, high: f32, ms: u32) -> Result<(), String> {
        self.devices.iter_mut().find(|d| d.key == key).ok_or("no such pad")?.rumble(low, high, ms)
    }
}

impl Drop for Evdev {
    fn drop(&mut self) {
        for d in &self.devices {
            if let Some(r) = &d.rumble {
                if r.until.is_some() {
                    let _ = play(d.fd, r.effect, false);
                }
            }
            sys::close(d.fd); // closing also frees the effects uploaded through it
        }
        if let Some(fd) = self.inotify {
            sys::close(fd);
        }
    }
}

/// The real thing: the C library's calls.
#[cfg(all(target_os = "linux", not(test)))]
mod sys {
    use super::PollFd;
    use std::ffi::{c_char, c_int, c_ulong, c_void, CString};
    use std::os::fd::IntoRawFd;

    /// glibc declares the request `unsigned long`, musl `int`.
    #[cfg(not(target_env = "musl"))]
    type Request = c_ulong;
    #[cfg(target_env = "musl")]
    type Request = c_int;

    mod c {
        use super::{c_char, c_int, c_ulong, c_void, PollFd, Request};
        extern "C" {
            pub fn close(fd: c_int) -> c_int;
            pub fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
            pub fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
            pub fn ioctl(fd: c_int, request: Request, ...) -> c_int;
            pub fn poll(fds: *mut PollFd, nfds: c_ulong, timeout: c_int) -> c_int;
            pub fn inotify_init1(flags: c_int) -> c_int;
            pub fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
        }
    }

    /// `IN_CLOEXEC` (= `O_CLOEXEC`), which SPARC numbers differently.
    #[cfg(any(target_arch = "sparc", target_arch = "sparc64"))]
    const IN_CLOEXEC: c_int = 0x40_0000;
    #[cfg(not(any(target_arch = "sparc", target_arch = "sparc64")))]
    const IN_CLOEXEC: c_int = 0o200_0000;

    fn errno() -> i32 {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    fn check(r: isize) -> Result<usize, i32> {
        if r < 0 {
            Err(errno())
        } else {
            Ok(r as usize)
        }
    }

    /// Open a file (close-on-exec, as the standard library always does).
    pub fn open(path: &str, write: bool) -> Result<i32, i32> {
        std::fs::OpenOptions::new()
            .read(true)
            .write(write)
            .open(path)
            .map(|f| f.into_raw_fd())
            .map_err(|e| e.raw_os_error().unwrap_or(0))
    }

    pub fn close(fd: i32) {
        // SAFETY: the descriptor is ours and closed once.
        unsafe { c::close(fd) };
    }

    pub fn read(fd: i32, buf: &mut [u8]) -> Result<usize, i32> {
        // SAFETY: the buffer is valid for its length.
        check(unsafe { c::read(fd, buf.as_mut_ptr() as *mut c_void, buf.len()) })
    }

    pub fn write(fd: i32, buf: &[u8]) -> Result<usize, i32> {
        // SAFETY: the buffer is valid for its length.
        check(unsafe { c::write(fd, buf.as_ptr() as *const c_void, buf.len()) })
    }

    /// # Safety
    /// `arg` must point to as many bytes as the request encodes.
    pub unsafe fn ioctl(fd: i32, request: c_ulong, arg: *mut c_void) -> Result<i32, i32> {
        check(c::ioctl(fd, request as Request, arg) as isize).map(|r| r as i32)
    }

    /// Which descriptors are ready, without waiting.
    pub fn poll(fds: &mut [PollFd]) -> Result<usize, i32> {
        // SAFETY: the slice is valid for its length.
        check(unsafe { c::poll(fds.as_mut_ptr(), fds.len() as c_ulong, 0) } as isize)
    }

    pub fn inotify_init() -> Result<i32, i32> {
        // SAFETY: no pointers.
        check(unsafe { c::inotify_init1(IN_CLOEXEC) } as isize).map(|r| r as i32)
    }

    pub fn inotify_watch(fd: i32, path: &str, mask: u32) -> Result<i32, i32> {
        let p = CString::new(path).map_err(|_| 0)?;
        // SAFETY: the path is a valid C string.
        check(unsafe { c::inotify_add_watch(fd, p.as_ptr(), mask) } as isize).map(|r| r as i32)
    }

    pub fn list(dir: &str) -> Vec<String> {
        std::fs::read_dir(dir)
            .map(|d| d.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect())
            .unwrap_or_default()
    }
}

/// A stand-in `/dev/input`, for the tests (on every platform).
#[cfg(test)]
pub(crate) mod sys;

#[cfg(test)]
mod tests;
