//! Gamepads through XInput, on Windows.
//!
//! Written from Microsoft's documented XInput interface (`xinput.h`): the structures, constants and the two functions
//! used are declared here, and the library is loaded when the backend starts (`xinput1_4.dll`, which every Windows
//! since 8 has, else `xinput1_3.dll` or `xinput9_1_0.dll`), so nothing is linked but the system's own `kernel32`.
//!
//! XInput has four user slots, and every pad in one has the same layout, which the API itself defines: 14 buttons,
//! two sticks (-32768..32767, *y* up) and two triggers (0..255). They are the raw controls here, in that order, and
//! the mapping is that layout (so XInput pads are marked known); `XInputGetState` gives neither the device's name nor
//! its USB ids, so the name says which slot it is in and the ids read 0. The Guide button is not part of the documented
//! interface, so it is never reported.
//!
//! Nothing runs on a thread of its own: [`Backend::poll`] asks each connected slot for its state, and compares the
//! packet number to skip pads that did not change. Asking an empty slot is slow, so empty slots are asked only once a
//! second; a pad plugged in can take that long to appear.
//!
//! **Rumble** sets the two motors' speeds (`XInputSetState`); XInput has no duration, so `poll` stops the motors once the
//! time is up (as precisely as it is called), and they are stopped when the backend goes away.
//!
//! **Testing without Windows.** On other platforms this file is compiled for the tests only, against a *fake* XInput
//! (the `sys` module at the bottom) with four slots that pads come and go from, that counts every call per slot and
//! checks the library is let go. `scripts/check_xinput_decls.sh` compiles the declarations against the MinGW-w64
//! headers, and `scripts/test_all.sh` type-checks and lints the Windows build where that target is installed.

use super::mapping::scale;
use super::Backend;
use super::{
    DeviceDesc, Half, Mapping, RawEvent, Source, Target, BK_PAD_AXIS_LEFTX, BK_PAD_AXIS_LEFTY, BK_PAD_AXIS_RIGHTX,
    BK_PAD_AXIS_RIGHTY, BK_PAD_AXIS_TRIGGERLEFT, BK_PAD_AXIS_TRIGGERRIGHT, BK_PAD_BUTTON_BACK, BK_PAD_BUTTON_DPAD_DOWN,
    BK_PAD_BUTTON_DPAD_LEFT, BK_PAD_BUTTON_DPAD_RIGHT, BK_PAD_BUTTON_DPAD_UP, BK_PAD_BUTTON_EAST,
    BK_PAD_BUTTON_LEFTSHOULDER, BK_PAD_BUTTON_LEFTSTICK, BK_PAD_BUTTON_NORTH, BK_PAD_BUTTON_RIGHTSHOULDER,
    BK_PAD_BUTTON_RIGHTSTICK, BK_PAD_BUTTON_SOUTH, BK_PAD_BUTTON_START, BK_PAD_BUTTON_WEST, BK_PAD_KIND_XBOX,
};
use std::time::{Duration, Instant};

// --- Microsoft's interface, as `xinput.h` defines it ---

const ERROR_SUCCESS: u32 = 0;
#[cfg(test)] // only the fake XInput in the tests returns it; the backend only checks for success
const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;
/// `XUSER_MAX_COUNT`.
const SLOTS: usize = 4;

/// `XINPUT_GAMEPAD`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct XInputGamepad {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

/// `XINPUT_STATE`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct XInputState {
    pub packet: u32,
    pub gamepad: XInputGamepad,
}

/// `XINPUT_VIBRATION`: the left motor is the low-frequency one, the right the high-frequency one.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct XInputVibration {
    pub left: u16,
    pub right: u16,
}

pub(crate) const XINPUT_GAMEPAD_DPAD_UP: u16 = 0x0001;
pub(crate) const XINPUT_GAMEPAD_DPAD_DOWN: u16 = 0x0002;
pub(crate) const XINPUT_GAMEPAD_DPAD_LEFT: u16 = 0x0004;
pub(crate) const XINPUT_GAMEPAD_DPAD_RIGHT: u16 = 0x0008;
pub(crate) const XINPUT_GAMEPAD_START: u16 = 0x0010;
pub(crate) const XINPUT_GAMEPAD_BACK: u16 = 0x0020;
pub(crate) const XINPUT_GAMEPAD_LEFT_THUMB: u16 = 0x0040;
pub(crate) const XINPUT_GAMEPAD_RIGHT_THUMB: u16 = 0x0080;
pub(crate) const XINPUT_GAMEPAD_LEFT_SHOULDER: u16 = 0x0100;
pub(crate) const XINPUT_GAMEPAD_RIGHT_SHOULDER: u16 = 0x0200;
pub(crate) const XINPUT_GAMEPAD_A: u16 = 0x1000;
pub(crate) const XINPUT_GAMEPAD_B: u16 = 0x2000;
pub(crate) const XINPUT_GAMEPAD_X: u16 = 0x4000;
pub(crate) const XINPUT_GAMEPAD_Y: u16 = 0x8000;

/// The raw buttons, in order: each one's bit and the standard button it is.
const BUTTONS: [(u16, i32); 14] = [
    (XINPUT_GAMEPAD_DPAD_UP, BK_PAD_BUTTON_DPAD_UP),
    (XINPUT_GAMEPAD_DPAD_DOWN, BK_PAD_BUTTON_DPAD_DOWN),
    (XINPUT_GAMEPAD_DPAD_LEFT, BK_PAD_BUTTON_DPAD_LEFT),
    (XINPUT_GAMEPAD_DPAD_RIGHT, BK_PAD_BUTTON_DPAD_RIGHT),
    (XINPUT_GAMEPAD_START, BK_PAD_BUTTON_START),
    (XINPUT_GAMEPAD_BACK, BK_PAD_BUTTON_BACK),
    (XINPUT_GAMEPAD_LEFT_THUMB, BK_PAD_BUTTON_LEFTSTICK),
    (XINPUT_GAMEPAD_RIGHT_THUMB, BK_PAD_BUTTON_RIGHTSTICK),
    (XINPUT_GAMEPAD_LEFT_SHOULDER, BK_PAD_BUTTON_LEFTSHOULDER),
    (XINPUT_GAMEPAD_RIGHT_SHOULDER, BK_PAD_BUTTON_RIGHTSHOULDER),
    (XINPUT_GAMEPAD_A, BK_PAD_BUTTON_SOUTH),
    (XINPUT_GAMEPAD_B, BK_PAD_BUTTON_EAST),
    (XINPUT_GAMEPAD_X, BK_PAD_BUTTON_WEST),
    (XINPUT_GAMEPAD_Y, BK_PAD_BUTTON_NORTH),
];

/// The raw axes, in order: left x, left y, right x, right y, left trigger, right trigger. XInput's *y* is up, the
/// standard layout's down, so those two are inverted by the mapping (the raw values stay as XInput gives them).
fn raw_axes(g: &XInputGamepad) -> [f32; 6] {
    let thumb = |v: i16| (v as f32 / 32767.0).max(-1.0);
    let trigger = |v: u8| scale(v as i64, 0, 255);
    [
        thumb(g.thumb_lx),
        thumb(g.thumb_ly),
        thumb(g.thumb_rx),
        thumb(g.thumb_ry),
        trigger(g.left_trigger),
        trigger(g.right_trigger),
    ]
}

/// XInput's own layout, as a mapping.
pub(crate) fn mapping() -> Mapping {
    let mut binds: Vec<(Source, Target)> =
        BUTTONS.iter().enumerate().map(|(i, &(_, b))| (Source::Button(i as u16), Target::Button(b))).collect();
    let axes = [
        BK_PAD_AXIS_LEFTX,
        BK_PAD_AXIS_LEFTY,
        BK_PAD_AXIS_RIGHTX,
        BK_PAD_AXIS_RIGHTY,
        BK_PAD_AXIS_TRIGGERLEFT,
        BK_PAD_AXIS_TRIGGERRIGHT,
    ];
    for (i, a) in axes.into_iter().enumerate() {
        let invert = a == BK_PAD_AXIS_LEFTY || a == BK_PAD_AXIS_RIGHTY;
        binds.push((Source::Axis { index: i as u16, half: Half::Whole, invert }, Target::Axis(a)));
    }
    Mapping { kind: BK_PAD_KIND_XBOX, binds }
}

// --- The backend ---

/// How often empty slots are asked whether a pad has arrived (sooner in the tests).
const EMPTY_CHECK: Duration = Duration::from_millis(if cfg!(test) { 30 } else { 1000 });

#[derive(Default)]
struct Slot {
    key: Option<u64>,
    packet: u32,
    pad: XInputGamepad,
    /// When to stop the motors, while they run.
    rumble_until: Option<Instant>,
}

pub(crate) struct XInput {
    api: sys::Api,
    slots: [Slot; SLOTS],
    next_key: u64,
    last_empty_check: Option<Instant>,
}

impl XInput {
    /// `None` if no XInput library could be loaded.
    pub fn start() -> Option<Self> {
        Some(Self { api: sys::Api::load()?, slots: Default::default(), next_key: 1, last_empty_check: None })
    }

    fn report(&mut self, i: usize, new: XInputGamepad, all: bool, out: &mut Vec<RawEvent>) {
        let s = &mut self.slots[i];
        let Some(key) = s.key else { return };
        for (n, &(bit, _)) in BUTTONS.iter().enumerate() {
            let down = new.buttons & bit != 0;
            if down != (s.pad.buttons & bit != 0) || (all && down) {
                out.push(RawEvent::Button(key, n as u16, down));
            }
        }
        let (was, now) = (raw_axes(&s.pad), raw_axes(&new));
        for n in 0..now.len() {
            if all || now[n] != was[n] {
                out.push(RawEvent::Axis(key, n as u16, now[n]));
            }
        }
        s.pad = new;
    }

    fn stop_motors(&mut self, i: usize) {
        if self.slots[i].rumble_until.take().is_some() {
            let _ = self.api.set_state(i as u32, &mut XInputVibration::default());
        }
    }
}

impl Backend for XInput {
    fn poll(&mut self, out: &mut Vec<RawEvent>) {
        let now = Instant::now();
        let check_empty = !matches!(self.last_empty_check, Some(t) if now.duration_since(t) < EMPTY_CHECK);
        if check_empty {
            self.last_empty_check = Some(now);
        }
        for i in 0..SLOTS {
            if self.slots[i].key.is_none() && !check_empty {
                continue;
            }
            let mut st = XInputState::default();
            let connected = self.api.get_state(i as u32, &mut st) == ERROR_SUCCESS;
            match (connected, self.slots[i].key) {
                (true, None) => {
                    let key = self.next_key;
                    self.next_key += 1;
                    out.push(RawEvent::Added(
                        key,
                        DeviceDesc {
                            name: format!("XInput controller (user {})", i + 1),
                            vendor: 0,
                            product: 0,
                            buttons: BUTTONS.len(),
                            axes: 6,
                            hats: 0,
                            mapping: mapping(),
                            known: true,
                        },
                    ));
                    self.slots[i] = Slot { key: Some(key), packet: st.packet, ..Slot::default() };
                    self.report(i, st.gamepad, true, out);
                }
                (true, Some(_)) if st.packet != self.slots[i].packet => {
                    self.slots[i].packet = st.packet;
                    self.report(i, st.gamepad, false, out);
                }
                (false, Some(key)) => {
                    out.push(RawEvent::Removed(key));
                    self.slots[i] = Slot::default();
                }
                _ => {}
            }
            if self.slots[i].rumble_until.is_some_and(|t| now >= t) {
                self.stop_motors(i);
            }
        }
    }

    fn rumble(&mut self, key: u64, low: f32, high: f32, ms: u32) -> Result<(), String> {
        let i = self.slots.iter().position(|s| s.key == Some(key)).ok_or("no such pad")?;
        let stop = ms == 0 || (low == 0.0 && high == 0.0);
        let speed = |v: f32| if stop { 0 } else { (v.clamp(0.0, 1.0) * 65535.0).round() as u16 };
        let r = self.api.set_state(i as u32, &mut XInputVibration { left: speed(low), right: speed(high) });
        if r != ERROR_SUCCESS {
            return Err(format!("XInput could not set the rumble (error {r})"));
        }
        self.slots[i].rumble_until = (!stop).then(|| Instant::now() + Duration::from_millis(ms as u64));
        Ok(())
    }
}

impl Drop for XInput {
    fn drop(&mut self) {
        for i in 0..SLOTS {
            if self.slots[i].key.is_some() {
                self.stop_motors(i);
            }
        }
    }
}

/// The real thing: XInput's functions, from whichever of its libraries the system has.
#[cfg(windows)]
mod sys {
    // Microsoft's names are kept for its types, so they can be found in its documentation and headers
    #![allow(clippy::upper_case_acronyms)]
    use super::{XInputState, XInputVibration};
    use std::ffi::{c_char, c_void};

    type HMODULE = *mut c_void;
    type GetState = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
    type SetState = unsafe extern "system" fn(u32, *mut XInputVibration) -> u32;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(name: *const u16) -> HMODULE;
        fn GetProcAddress(module: HMODULE, name: *const c_char) -> *mut c_void;
        fn FreeLibrary(module: HMODULE) -> i32;
    }

    pub struct Api {
        module: HMODULE,
        get: GetState,
        set: SetState,
    }

    // SAFETY: the module handle and the functions may be used from any thread; XInput's functions are thread-safe.
    unsafe impl Send for Api {}

    impl Api {
        pub fn load() -> Option<Self> {
            for dll in ["xinput1_4.dll", "xinput1_3.dll", "xinput9_1_0.dll"] {
                let wide: Vec<u16> = dll.encode_utf16().chain([0]).collect();
                // SAFETY: a NUL-terminated wide string; the module is freed once, by `drop` or below.
                unsafe {
                    let module = LoadLibraryW(wide.as_ptr());
                    if module.is_null() {
                        continue;
                    }
                    let get = GetProcAddress(module, c"XInputGetState".as_ptr());
                    let set = GetProcAddress(module, c"XInputSetState".as_ptr());
                    if get.is_null() || set.is_null() {
                        FreeLibrary(module);
                        continue;
                    }
                    // SAFETY: these are the documented functions' addresses, with the documented signatures.
                    let get = std::mem::transmute::<*mut c_void, GetState>(get);
                    let set = std::mem::transmute::<*mut c_void, SetState>(set);
                    return Some(Self { module, get, set });
                }
            }
            None
        }

        pub fn get_state(&self, user: u32, state: &mut XInputState) -> u32 {
            // SAFETY: the function is alive while the module is loaded; the pointer is to a valid structure.
            unsafe { (self.get)(user, state) }
        }

        pub fn set_state(&self, user: u32, vibration: &mut XInputVibration) -> u32 {
            // SAFETY: as above.
            unsafe { (self.set)(user, vibration) }
        }
    }

    impl Drop for Api {
        fn drop(&mut self) {
            // SAFETY: loaded once in `load`, freed once here.
            unsafe { FreeLibrary(self.module) };
        }
    }
}

/// A stand-in XInput with four slots. Only compiled for tests on other platforms.
#[cfg(not(windows))]
pub(crate) mod sys {
    use super::{XInputGamepad, XInputState, XInputVibration, ERROR_DEVICE_NOT_CONNECTED, ERROR_SUCCESS, SLOTS};
    use std::sync::{Mutex, MutexGuard};

    pub struct Fake {
        /// Each slot's pad, as (packet number, state).
        pub pads: [Option<(u32, XInputGamepad)>; SLOTS],
        /// `XInputGetState` calls, per slot.
        pub gets: [usize; SLOTS],
        /// `XInputSetState` calls: (slot, left, right).
        pub sets: Vec<(u32, u16, u16)>,
        /// No XInput library on this system.
        pub missing: bool,
        /// Libraries loaded and not yet freed.
        pub loaded: i32,
    }

    static FAKE: Mutex<Option<Fake>> = Mutex::new(None);
    /// Tests that use the fake take this first, so they do not trample each other.
    pub static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    fn lock() -> MutexGuard<'static, Option<Fake>> {
        FAKE.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn reset() {
        *lock() = Some(Fake { pads: [None; SLOTS], gets: [0; SLOTS], sets: Vec::new(), missing: false, loaded: 0 });
    }

    pub fn with<R>(f: impl FnOnce(&mut Fake) -> R) -> R {
        f(lock().as_mut().expect("the fake must be reset first"))
    }

    impl Fake {
        pub fn connect(&mut self, slot: usize, pad: XInputGamepad) {
            self.pads[slot] = Some((1, pad));
        }

        pub fn disconnect(&mut self, slot: usize) {
            self.pads[slot] = None;
        }

        /// The pad does something: its state changes and its packet number goes up.
        pub fn set(&mut self, slot: usize, f: impl FnOnce(&mut XInputGamepad)) {
            let (packet, pad) = self.pads[slot].as_mut().expect("no pad in that slot");
            f(pad);
            *packet += 1;
        }
    }

    pub struct Api(());

    impl Api {
        pub fn load() -> Option<Self> {
            with(|f| {
                if f.missing {
                    return None;
                }
                f.loaded += 1;
                Some(Api(()))
            })
        }

        pub fn get_state(&self, user: u32, state: &mut XInputState) -> u32 {
            with(|f| {
                let u = user as usize;
                assert!(u < SLOTS, "there are four slots");
                f.gets[u] += 1;
                match f.pads[u] {
                    Some((packet, gamepad)) => {
                        *state = XInputState { packet, gamepad };
                        ERROR_SUCCESS
                    }
                    None => ERROR_DEVICE_NOT_CONNECTED,
                }
            })
        }

        pub fn set_state(&self, user: u32, v: &mut XInputVibration) -> u32 {
            with(|f| {
                assert!((user as usize) < SLOTS, "there are four slots");
                if f.pads[user as usize].is_none() {
                    return ERROR_DEVICE_NOT_CONNECTED;
                }
                f.sets.push((user, v.left, v.right));
                ERROR_SUCCESS
            })
        }
    }

    impl Drop for Api {
        fn drop(&mut self) {
            with(|f| f.loaded -= 1);
        }
    }
}

#[cfg(all(test, not(windows)))]
mod tests;
