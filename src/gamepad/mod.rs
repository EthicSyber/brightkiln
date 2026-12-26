//! Gamepads: game-style polling plus events, independent of any window.
//!
//! Call [`Gamepads::update`] once a frame. It reads what the devices did since the last call and queues events for
//! it; [`Gamepads::poll_event`] hands them out one by one. The polling answers ([`Gamepads::button_down`],
//! [`Gamepads::axis`], [`Gamepads::pads`], [`Gamepads::info`]) change when an event is *delivered*, so they always
//! agree with the events the program has seen, as the keyboard's do.
//!
//! - Every pad is shown in the **standard layout**: buttons named by position (`BK_PAD_BUTTON_SOUTH` is the bottom
//!   face button, whatever its label), sticks from -1 to 1 with *y* positive **down**, triggers from 0 to 1. Each
//!   device's [`Mapping`] says how its raw controls make up that layout, and the raw controls can still be read.
//! - Pad ids start at 1 and are never reused. A pad also gets a **slot**: the lowest number (from 0) not taken by
//!   another connected pad, which suits "player 1, player 2".
//! - Button events keep their order, even a press and release between two updates. Axis events are coalesced: at
//!   most one per axis per update, with its latest value.
//! - When a pad goes away, its held buttons are released and its moved axes return to 0 (with events) before
//!   `BK_PAD_EV_REMOVED`, so code that tracks state from events never sees a button stuck down.
//! - The queue holds up to [`BK_PAD_QUEUE_CAP`] events. Past that, the oldest are skipped, but the polling state
//!   still takes them into account; [`Gamepads::dropped_events`] counts them.
//! - **Virtual pads** are fed by the program ([`Gamepads::add_virtual`]) and behave exactly like real ones; tests,
//!   replays and bots use them.
//! - `Gamepads` is `Send` but not `Sync`: use it from one thread at a time. A system backend may read devices on its own
//!   thread.
//!
//! ```
//! use brightkiln::gamepad::*;
//!
//! let mut pads = Gamepads::virtual_only(); // no devices: only pads the program adds
//! let handle = pads.add_virtual("test pad", BK_PAD_KIND_XBOX);
//! pads.update();
//! let added = pads.poll_event().unwrap();
//! assert_eq!(added.kind, BK_PAD_EV_ADDED);
//! pads.virtual_button(handle, BK_PAD_BUTTON_SOUTH, true).unwrap();
//! pads.virtual_axis(handle, BK_PAD_AXIS_LEFTX, 1.0).unwrap();
//! pads.update();
//! while pads.poll_event().is_some() {} // the polling answers follow the events delivered
//! assert!(pads.button_down(added.pad, BK_PAD_BUTTON_SOUTH));
//! assert_eq!(pads.axis(added.pad, BK_PAD_AXIS_LEFTX), 1.0);
//! ```

// HID usages and the systems' functions (Apple's, the Linux kernel's, XInput's) are declared in here; they are not part of this library's C interface
/// cbindgen:ignore
#[cfg(any(target_os = "linux", test))]
mod evdev;
/// cbindgen:ignore
#[cfg(any(target_os = "macos", test))]
mod hid;
/// cbindgen:ignore
#[cfg(any(target_os = "macos", test))]
mod iokit;
mod mapping;
#[cfg(test)]
mod tests;
mod usermap;
/// cbindgen:ignore
#[cfg(any(windows, test))]
mod xinput;

pub use mapping::*;
pub use usermap::{axis_name, button_name, UserMapping, AXIS_NAMES, BUTTON_NAMES};

use std::collections::{BTreeMap, HashMap, VecDeque};

/// Standard buttons, by position: the bottom face button (A on an Xbox pad, Cross on a PlayStation pad).
pub const BK_PAD_BUTTON_SOUTH: i32 = 0;
/// The right face button.
pub const BK_PAD_BUTTON_EAST: i32 = 1;
/// The left face button.
pub const BK_PAD_BUTTON_WEST: i32 = 2;
/// The top face button.
pub const BK_PAD_BUTTON_NORTH: i32 = 3;
/// View / Select / Share / Minus.
pub const BK_PAD_BUTTON_BACK: i32 = 4;
/// The Xbox, PS or Home button.
pub const BK_PAD_BUTTON_GUIDE: i32 = 5;
/// Menu / Start / Options / Plus.
pub const BK_PAD_BUTTON_START: i32 = 6;
/// Pressing the left stick in.
pub const BK_PAD_BUTTON_LEFTSTICK: i32 = 7;
/// Pressing the right stick in.
pub const BK_PAD_BUTTON_RIGHTSTICK: i32 = 8;
/// The left shoulder button (bumper).
pub const BK_PAD_BUTTON_LEFTSHOULDER: i32 = 9;
/// The right shoulder button (bumper).
pub const BK_PAD_BUTTON_RIGHTSHOULDER: i32 = 10;
/// D-pad up.
pub const BK_PAD_BUTTON_DPAD_UP: i32 = 11;
/// D-pad down.
pub const BK_PAD_BUTTON_DPAD_DOWN: i32 = 12;
/// D-pad left.
pub const BK_PAD_BUTTON_DPAD_LEFT: i32 = 13;
/// D-pad right.
pub const BK_PAD_BUTTON_DPAD_RIGHT: i32 = 14;
/// The Xbox Series Share button, the PlayStation microphone button, the Switch Capture button.
pub const BK_PAD_BUTTON_MISC1: i32 = 15;
/// The first back paddle.
pub const BK_PAD_BUTTON_PADDLE1: i32 = 16;
/// The second back paddle.
pub const BK_PAD_BUTTON_PADDLE2: i32 = 17;
/// The third back paddle.
pub const BK_PAD_BUTTON_PADDLE3: i32 = 18;
/// The fourth back paddle.
pub const BK_PAD_BUTTON_PADDLE4: i32 = 19;
/// Pressing the touchpad.
pub const BK_PAD_BUTTON_TOUCHPAD: i32 = 20;
/// How many standard buttons there are.
pub const BK_PAD_BUTTON_COUNT: i32 = 21;

/// Standard axes: the left stick across (-1 left to 1 right).
pub const BK_PAD_AXIS_LEFTX: i32 = 0;
/// The left stick down (-1 up to 1 down).
pub const BK_PAD_AXIS_LEFTY: i32 = 1;
/// The right stick across.
pub const BK_PAD_AXIS_RIGHTX: i32 = 2;
/// The right stick down.
pub const BK_PAD_AXIS_RIGHTY: i32 = 3;
/// The left trigger (0 to 1).
pub const BK_PAD_AXIS_TRIGGERLEFT: i32 = 4;
/// The right trigger (0 to 1).
pub const BK_PAD_AXIS_TRIGGERRIGHT: i32 = 5;
/// How many standard axes there are.
pub const BK_PAD_AXIS_COUNT: i32 = 6;

/// `pad` = the new pad's id, `control` = its slot.
pub const BK_PAD_EV_ADDED: u32 = 1;
/// `pad` = the id of the pad that went away.
pub const BK_PAD_EV_REMOVED: u32 = 2;
/// `control` = the button (`BK_PAD_BUTTON_*`).
pub const BK_PAD_EV_BUTTONDOWN: u32 = 3;
/// `control` = the button (`BK_PAD_BUTTON_*`), released.
pub const BK_PAD_EV_BUTTONUP: u32 = 4;
/// `control` = the axis (`BK_PAD_AXIS_*`), `value` = its new value (after the deadzone).
pub const BK_PAD_EV_AXIS: u32 = 5;

/// The most pads connected at once; further devices are ignored until one goes away.
pub const BK_MAX_PADS: usize = 16;
/// The most events waiting at once.
pub const BK_PAD_QUEUE_CAP: usize = 1024;
/// The most raw buttons, axes and hats a device can have (each); more are ignored.
pub const BK_PAD_MAX_RAW: usize = 64;

/// The stick deadzone a new pad starts with.
pub const BK_PAD_DEFAULT_STICK_DEADZONE: f32 = 0.15;
/// The trigger deadzone a new pad starts with.
pub const BK_PAD_DEFAULT_TRIGGER_DEADZONE: f32 = 0.05;

/// A gamepad event (fixed layout, for the C ABI).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadEvent {
    /// `BK_PAD_EV_*`.
    pub kind: u32,
    /// The pad's id.
    pub pad: u32,
    /// The button or axis, as the kind says.
    pub control: i32,
    /// An axis's new value.
    pub value: f32,
}

/// What is known about a pad.
#[derive(Clone, Debug, PartialEq)]
pub struct PadInfo {
    /// The pad's id (from 1, never reused).
    pub id: u32,
    /// The lowest number (from 0) not taken by another connected pad: "player 1" is slot 0.
    pub slot: u32,
    /// The device's name.
    pub name: String,
    /// USB vendor and product ids (0 if unknown).
    pub vendor: u16,
    /// USB product id (0 if unknown).
    pub product: u16,
    /// `BK_PAD_KIND_*`.
    pub kind: u32,
    /// False when the mapping is a guess (the device is not one the library knows).
    pub known: bool,
    /// How many raw buttons the device has.
    pub raw_buttons: u32,
    /// How many raw axes.
    pub raw_axes: u32,
    /// How many raw hats.
    pub raw_hats: u32,
}

/// What a backend says about a device when it appears.
#[derive(Clone, Debug)]
pub(crate) struct DeviceDesc {
    pub name: String,
    pub vendor: u16,
    pub product: u16,
    pub buttons: usize,
    pub axes: usize,
    pub hats: usize,
    pub mapping: Mapping,
    pub known: bool,
}

/// A change reported by a backend. `key` is the backend's own name for the device.
#[derive(Clone, Debug)]
pub(crate) enum RawEvent {
    Added(u64, DeviceDesc),
    Removed(u64),
    Button(u64, u16, bool),
    /// -1..1 over the range the device declares.
    Axis(u64, u16, f32),
    /// A bit mask of `BK_PAD_HAT_*` (0 when centred).
    // Only the macOS and Linux backends report hats (XInput's d-pad is buttons).
    #[cfg_attr(not(any(test, target_os = "macos", target_os = "linux")), allow(dead_code))]
    Hat(u64, u16, u8),
}

/// A source of devices: the operating system's, or the virtual pads.
pub(crate) trait Backend: Send {
    /// Append what happened since the last call.
    fn poll(&mut self, out: &mut Vec<RawEvent>);
    /// `low` and `high` are the strengths (0..1) of the low- and high-frequency motors.
    fn rumble(&mut self, _key: u64, _low: f32, _high: f32, _ms: u32) -> Result<(), String> {
        Err("this pad cannot rumble".to_string())
    }
}

const SRC_SYSTEM: u8 = 0;
const SRC_VIRTUAL: u8 = 1;

/// A connected pad, as the hardware has it (what has been queued, not yet necessarily delivered).
struct Live {
    id: u32,
    src: u8,
    key: u64,
    info: PadInfo,
    mapping: Mapping,
    /// The backend's mapping and whether it is known, before any user mapping.
    base: (Mapping, bool),
    raw: Raw,
    stick_dz: f32,
    trigger_dz: f32,
    /// The standard state as of the last queued event.
    buttons: u32,
    axes: [f32; BK_PAD_AXIS_COUNT as usize],
}

impl Live {
    /// The standard state now, after deadzones.
    fn standard(&self) -> (u32, [f32; BK_PAD_AXIS_COUNT as usize]) {
        let (buttons, mut a) = self.mapping.apply(&self.raw);
        let (lx, ly) = stick_deadzone(a[0], a[1], self.stick_dz);
        let (rx, ry) = stick_deadzone(a[2], a[3], self.stick_dz);
        a[0..4].copy_from_slice(&[lx, ly, rx, ry]);
        a[4] = trigger_deadzone(a[4], self.trigger_dz);
        a[5] = trigger_deadzone(a[5], self.trigger_dz);
        (buttons, a)
    }
}

/// A pad as the program has been shown it.
struct Shown {
    info: PadInfo,
    buttons: u32,
    axes: [f32; BK_PAD_AXIS_COUNT as usize],
}

/// The virtual pads' backend: changes wait here until the next update.
#[derive(Default)]
struct Virtual {
    pending: Vec<RawEvent>,
    alive: HashMap<u64, Option<(f32, f32, u32)>>,
    next: u64,
}

impl Backend for Virtual {
    fn poll(&mut self, out: &mut Vec<RawEvent>) {
        out.append(&mut self.pending);
    }
    fn rumble(&mut self, key: u64, low: f32, high: f32, ms: u32) -> Result<(), String> {
        let r = self.alive.get_mut(&key).ok_or("no such virtual pad")?;
        *r = Some((low, high, ms));
        Ok(())
    }
}

/// The connected pads: events, game-style polling, rumble and virtual pads (see the module docs).
pub struct Gamepads {
    system: Option<Box<dyn Backend>>,
    virt: Virtual,
    live: Vec<Live>,
    by_key: HashMap<(u8, u64), u32>,
    shown: BTreeMap<u32, Shown>,
    /// Each pad's info, from when it is added until its `BK_PAD_EV_REMOVED` is delivered.
    infos: HashMap<u32, PadInfo>,
    queue: VecDeque<PadEvent>,
    next_id: u32,
    dropped: u64,
    scratch: Vec<RawEvent>,
    /// Mappings the program gave, by (vendor, product).
    user: HashMap<(u16, u16), UserMapping>,
}

impl Default for Gamepads {
    fn default() -> Self {
        Self::new()
    }
}

impl Gamepads {
    /// Pads from the operating system (where this platform has a backend) plus any virtual pads you add.
    pub fn new() -> Self {
        Self::with_backend(system_backend())
    }

    /// Only virtual pads: nothing from the operating system (for tests, replays and headless runs).
    pub fn virtual_only() -> Self {
        Self::with_backend(None)
    }

    fn with_backend(system: Option<Box<dyn Backend>>) -> Self {
        Self {
            system,
            virt: Virtual { next: 1, ..Virtual::default() },
            live: Vec::new(),
            by_key: HashMap::new(),
            shown: BTreeMap::new(),
            infos: HashMap::new(),
            queue: VecDeque::new(),
            next_id: 1,
            dropped: 0,
            scratch: Vec::new(),
            user: HashMap::new(),
        }
    }

    /// Read what the devices did since the last call and queue the events for it.
    pub fn update(&mut self) {
        let mut evs = std::mem::take(&mut self.scratch);
        if let Some(s) = self.system.as_mut() {
            s.poll(&mut evs);
            for e in evs.drain(..) {
                self.apply(SRC_SYSTEM, e);
            }
        }
        self.virt.poll(&mut evs);
        for e in evs.drain(..) {
            self.apply(SRC_VIRTUAL, e);
        }
        self.scratch = evs;
        for i in 0..self.live.len() {
            self.queue_axes(i);
        }
    }

    /// The next event, if any (this is when the polling state takes it into account).
    pub fn poll_event(&mut self) -> Option<PadEvent> {
        let e = self.queue.pop_front()?;
        self.deliver(&e);
        Some(e)
    }

    /// The number of events waiting.
    pub fn pending(&self) -> usize {
        self.queue.len()
    }

    /// Events skipped because the queue was full (they still count toward the polling state).
    pub fn dropped_events(&self) -> u64 {
        self.dropped
    }

    /// The ids of the pads connected, in id order.
    pub fn pads(&self) -> Vec<u32> {
        self.shown.keys().copied().collect()
    }

    /// What is known about a pad; `None` if it is not connected.
    pub fn info(&self, pad: u32) -> Option<PadInfo> {
        self.shown.get(&pad).map(|s| s.info.clone())
    }

    /// Is this standard button held? False for an unknown pad or button.
    pub fn button_down(&self, pad: u32, button: i32) -> bool {
        (0..BK_PAD_BUTTON_COUNT).contains(&button)
            && self.shown.get(&pad).is_some_and(|s| s.buttons & (1 << button) != 0)
    }

    /// The standard buttons held, as a bit mask (bit `n` for button `n`).
    pub fn buttons(&self, pad: u32) -> u32 {
        self.shown.get(&pad).map_or(0, |s| s.buttons)
    }

    /// A standard axis, after the deadzone. 0 for an unknown pad or axis.
    pub fn axis(&self, pad: u32, axis: i32) -> f32 {
        if !(0..BK_PAD_AXIS_COUNT).contains(&axis) {
            return 0.0;
        }
        self.shown.get(&pad).map_or(0.0, |s| s.axes[axis as usize])
    }

    fn live_of(&self, pad: u32) -> Option<&Live> {
        self.live.iter().find(|l| l.id == pad)
    }

    /// Raw controls, as of the last update (not tied to event delivery). `None` for an unknown pad or index.
    pub fn raw_button(&self, pad: u32, index: u32) -> Option<bool> {
        self.live_of(pad)?.raw.buttons.get(index as usize).copied()
    }

    /// A raw axis, -1 to 1.
    pub fn raw_axis(&self, pad: u32, index: u32) -> Option<f32> {
        self.live_of(pad)?.raw.axes.get(index as usize).copied()
    }

    /// A bit mask of `BK_PAD_HAT_*`.
    pub fn raw_hat(&self, pad: u32, index: u32) -> Option<u8> {
        self.live_of(pad)?.raw.hats.get(index as usize).copied()
    }

    /// Set a pad's deadzones (each from 0 up to but not including 1). Takes effect at the next update.
    pub fn set_deadzone(&mut self, pad: u32, stick: f32, trigger: f32) -> Result<(), GamepadError> {
        let ok = |v: f32| (0.0..1.0).contains(&v);
        if !ok(stick) || !ok(trigger) {
            return Err("a deadzone must be at least 0 and less than 1".into());
        }
        let l = self.live.iter_mut().find(|l| l.id == pad).ok_or("no such pad")?;
        l.stick_dz = stick;
        l.trigger_dz = trigger;
        Ok(())
    }

    /// Read a mapping text (see `usermap.rs` and the reference) and use its entries from now on: for pads that appear
    /// later and, at once, for pads already connected (with events for any button or axis that changes). An entry
    /// replaces an earlier one for the same ids. A pad mapped this way is marked known. Returns how many entries
    /// there were; on an error nothing changes.
    pub fn add_mappings(&mut self, text: &str) -> Result<usize, GamepadError> {
        let entries = usermap::parse(text)?;
        let n = entries.len();
        for e in entries {
            self.user.insert((e.vendor, e.product), e);
        }
        for i in 0..self.live.len() {
            let l = &self.live[i];
            let Some(u) = self.user.get(&(l.info.vendor, l.info.product)) else { continue };
            if l.src != SRC_SYSTEM {
                continue;
            }
            let mapping = u.apply(&l.base.0);
            let (id, src, key, kind) = (l.id, l.src, l.key, mapping.kind);
            self.live[i].mapping = mapping;
            for info in
                [Some(&mut self.live[i].info), self.infos.get_mut(&id), self.shown.get_mut(&id).map(|s| &mut s.info)]
                    .into_iter()
                    .flatten()
            {
                info.kind = kind;
                info.known = true;
            }
            self.change(src, key, |_| {});
            self.queue_axes(i);
        }
        Ok(n)
    }

    /// A pad's mapping as mapping text (a whole entry, ready to edit and give back to `add_mappings`).
    pub fn mapping_text(&self, pad: u32) -> Option<String> {
        self.shown.get(&pad)?;
        let l = self.live_of(pad)?;
        Some(usermap::format(&l.mapping, l.info.vendor, l.info.product))
    }

    /// The (stick, trigger) deadzones.
    pub fn deadzone(&self, pad: u32) -> Option<(f32, f32)> {
        self.live_of(pad).map(|l| (l.stick_dz, l.trigger_dz))
    }

    /// Run the low- and high-frequency motors at `low` and `high` (0..1) for `ms` milliseconds; a new call
    /// replaces the old one, and 0, 0 stops. An error if the pad cannot rumble.
    pub fn rumble(&mut self, pad: u32, low: f32, high: f32, ms: u32) -> Result<(), GamepadError> {
        if !(0.0..=1.0).contains(&low) || !(0.0..=1.0).contains(&high) {
            return Err("rumble strengths must be from 0 to 1".into());
        }
        let l = self.live_of(pad).ok_or("no such pad")?;
        let (src, key) = (l.src, l.key);
        match src {
            SRC_VIRTUAL => self.virt.rumble(key, low, high, ms).map_err(GamepadError::from),
            _ => self
                .system
                .as_mut()
                .ok_or("no such pad")?
                .rumble(key, low, high, ms)
                .map_err(|e| GamepadError::new(crate::ErrorKind::Unsupported, e)),
        }
    }

    /// Add a virtual pad; it appears at the next update. Returns its handle (not its pad id: that comes with the
    /// `BK_PAD_EV_ADDED` event). Its controls use the standard numbers ([`Mapping::standard`]).
    pub fn add_virtual(&mut self, name: &str, kind: u32) -> u64 {
        let key = self.virt.next;
        self.virt.next += 1;
        self.virt.alive.insert(key, None);
        let desc = DeviceDesc {
            name: name.to_string(),
            vendor: 0,
            product: 0,
            buttons: BK_PAD_BUTTON_COUNT as usize,
            axes: BK_PAD_AXIS_COUNT as usize,
            hats: 0,
            mapping: Mapping::standard(kind),
            known: true,
        };
        self.virt.pending.push(RawEvent::Added(key, desc));
        key
    }

    /// Is this the handle of a virtual pad that has not been removed?
    pub fn is_virtual(&self, handle: u64) -> bool {
        self.virt.alive.contains_key(&handle)
    }

    fn check_virtual(&self, handle: u64) -> Result<(), String> {
        if self.is_virtual(handle) {
            Ok(())
        } else {
            Err("no such virtual pad".to_string())
        }
    }

    /// Presses or releases a standard button of a virtual pad.
    pub fn virtual_button(&mut self, handle: u64, button: i32, down: bool) -> Result<(), GamepadError> {
        self.check_virtual(handle)?;
        if !(0..BK_PAD_BUTTON_COUNT).contains(&button) {
            return Err(format!("button must be from 0 to {}", BK_PAD_BUTTON_COUNT - 1).into());
        }
        self.virt.pending.push(RawEvent::Button(handle, button as u16, down));
        Ok(())
    }

    /// Sticks take -1..1 and triggers 0..1 (values outside are limited to the range).
    pub fn virtual_axis(&mut self, handle: u64, axis: i32, value: f32) -> Result<(), GamepadError> {
        self.check_virtual(handle)?;
        if !(0..BK_PAD_AXIS_COUNT).contains(&axis) {
            return Err(format!("axis must be from 0 to {}", BK_PAD_AXIS_COUNT - 1).into());
        }
        if value.is_nan() {
            return Err("an axis value cannot be NaN".into());
        }
        let lo = if axis >= BK_PAD_AXIS_TRIGGERLEFT { 0.0 } else { -1.0 };
        self.virt.pending.push(RawEvent::Axis(handle, axis as u16, value.clamp(lo, 1.0)));
        Ok(())
    }

    /// The last rumble asked of a virtual pad: (low, high, ms).
    pub fn virtual_rumble(&self, handle: u64) -> Option<(f32, f32, u32)> {
        self.virt.alive.get(&handle).copied().flatten()
    }

    /// Unplugs a virtual pad (its removal arrives as an event).
    pub fn remove_virtual(&mut self, handle: u64) -> Result<(), GamepadError> {
        self.virt.alive.remove(&handle).ok_or("no such virtual pad")?;
        self.virt.pending.push(RawEvent::Removed(handle));
        Ok(())
    }

    fn apply(&mut self, src: u8, e: RawEvent) {
        match e {
            RawEvent::Added(key, d) => self.add(src, key, d),
            RawEvent::Removed(key) => self.remove(src, key),
            RawEvent::Button(key, i, down) => self.change(src, key, |r| {
                if let Some(b) = r.buttons.get_mut(i as usize) {
                    *b = down;
                }
            }),
            RawEvent::Axis(key, i, v) => self.change(src, key, |r| {
                if let (Some(a), false) = (r.axes.get_mut(i as usize), v.is_nan()) {
                    *a = v.clamp(-1.0, 1.0);
                }
            }),
            RawEvent::Hat(key, i, h) => self.change(src, key, |r| {
                if let Some(x) = r.hats.get_mut(i as usize) {
                    *x = h & 15;
                }
            }),
        }
    }

    fn add(&mut self, src: u8, key: u64, d: DeviceDesc) {
        if self.live.len() >= BK_MAX_PADS || self.by_key.contains_key(&(src, key)) {
            return;
        }
        let slot = (0..).find(|s| self.live.iter().all(|l| l.info.slot != *s)).unwrap_or(0);
        let id = self.next_id;
        self.next_id += 1;
        let (nb, na, nh) = (d.buttons.min(BK_PAD_MAX_RAW), d.axes.min(BK_PAD_MAX_RAW), d.hats.min(BK_PAD_MAX_RAW));
        let base = (d.mapping.clone(), d.known);
        let (mapping, known) = match self.user.get(&(d.vendor, d.product)) {
            Some(u) if src == SRC_SYSTEM => (u.apply(&d.mapping), true),
            _ => (d.mapping, d.known),
        };
        let info = PadInfo {
            id,
            slot,
            name: d.name,
            vendor: d.vendor,
            product: d.product,
            kind: mapping.kind,
            known,
            raw_buttons: nb as u32,
            raw_axes: na as u32,
            raw_hats: nh as u32,
        };
        self.infos.insert(id, info.clone());
        self.live.push(Live {
            id,
            src,
            key,
            info,
            mapping,
            base,
            raw: Raw::new(nb, na, nh),
            stick_dz: BK_PAD_DEFAULT_STICK_DEADZONE,
            trigger_dz: BK_PAD_DEFAULT_TRIGGER_DEADZONE,
            buttons: 0,
            axes: [0.0; BK_PAD_AXIS_COUNT as usize],
        });
        self.by_key.insert((src, key), id);
        self.push(PadEvent { kind: BK_PAD_EV_ADDED, pad: id, control: slot as i32, value: 0.0 });
    }

    fn remove(&mut self, src: u8, key: u64) {
        let Some(id) = self.by_key.remove(&(src, key)) else { return };
        let Some(i) = self.live.iter().position(|l| l.id == id) else { return };
        // Release everything first, so state tracked from events ends clean.
        let (held, axes) = (self.live[i].buttons, self.live[i].axes);
        for b in 0..BK_PAD_BUTTON_COUNT {
            if held & (1 << b) != 0 {
                self.push(PadEvent { kind: BK_PAD_EV_BUTTONUP, pad: id, control: b, value: 0.0 });
            }
        }
        for (a, &v) in axes.iter().enumerate() {
            if v != 0.0 {
                self.push(PadEvent { kind: BK_PAD_EV_AXIS, pad: id, control: a as i32, value: 0.0 });
            }
        }
        self.live.remove(i);
        self.push(PadEvent { kind: BK_PAD_EV_REMOVED, pad: id, control: 0, value: 0.0 });
    }

    /// Apply a raw change, then queue button events at once (so a quick press and release both show).
    fn change(&mut self, src: u8, key: u64, f: impl FnOnce(&mut Raw)) {
        let Some(&id) = self.by_key.get(&(src, key)) else { return };
        let Some(i) = self.live.iter().position(|l| l.id == id) else { return };
        f(&mut self.live[i].raw);
        let (now, _) = self.live[i].standard();
        let was = self.live[i].buttons;
        self.live[i].buttons = now;
        for b in 0..BK_PAD_BUTTON_COUNT {
            let bit = 1 << b;
            if (now ^ was) & bit != 0 {
                let kind = if now & bit != 0 { BK_PAD_EV_BUTTONDOWN } else { BK_PAD_EV_BUTTONUP };
                self.push(PadEvent { kind, pad: id, control: b, value: 0.0 });
            }
        }
    }

    /// Queue one event for each axis that changed since the last one queued.
    fn queue_axes(&mut self, i: usize) {
        let (_, now) = self.live[i].standard();
        let id = self.live[i].id;
        for (a, &v) in now.iter().enumerate() {
            if v != self.live[i].axes[a] {
                self.live[i].axes[a] = v;
                self.push(PadEvent { kind: BK_PAD_EV_AXIS, pad: id, control: a as i32, value: v });
            }
        }
    }

    fn push(&mut self, e: PadEvent) {
        if self.queue.len() >= BK_PAD_QUEUE_CAP {
            if let Some(old) = self.queue.pop_front() {
                self.deliver(&old);
                self.dropped += 1;
            }
        }
        self.queue.push_back(e);
    }

    fn deliver(&mut self, e: &PadEvent) {
        match e.kind {
            BK_PAD_EV_ADDED => {
                if let Some(info) = self.infos.get(&e.pad) {
                    let info = info.clone();
                    self.shown.insert(e.pad, Shown { info, buttons: 0, axes: [0.0; BK_PAD_AXIS_COUNT as usize] });
                }
            }
            BK_PAD_EV_REMOVED => {
                self.shown.remove(&e.pad);
                self.infos.remove(&e.pad);
            }
            BK_PAD_EV_BUTTONDOWN | BK_PAD_EV_BUTTONUP => {
                if let Some(s) = self.shown.get_mut(&e.pad) {
                    let bit = 1u32 << e.control;
                    if e.kind == BK_PAD_EV_BUTTONDOWN {
                        s.buttons |= bit;
                    } else {
                        s.buttons &= !bit;
                    }
                }
            }
            BK_PAD_EV_AXIS => {
                if let Some(s) = self.shown.get_mut(&e.pad) {
                    s.axes[e.control as usize] = e.value;
                }
            }
            _ => {}
        }
    }
}

/// This platform's gamepad backend, if it has one yet.
#[cfg(target_os = "macos")]
fn system_backend() -> Option<Box<dyn Backend>> {
    iokit::IoKit::start().map(|b| Box::new(b) as Box<dyn Backend>)
}

#[cfg(target_os = "linux")]
fn system_backend() -> Option<Box<dyn Backend>> {
    evdev::Evdev::start().map(|b| Box::new(b) as Box<dyn Backend>)
}

#[cfg(windows)]
fn system_backend() -> Option<Box<dyn Backend>> {
    xinput::XInput::start().map(|b| Box::new(b) as Box<dyn Backend>)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn system_backend() -> Option<Box<dyn Backend>> {
    None
}

crate::error::area_error!(
    /// What went wrong in a [`Gamepads`] call or reading mappings (0.36: was a `String`): a
    /// [`kind`](crate::ErrorKind) and a message. A pad that cannot rumble is
    /// [`Unsupported`](crate::ErrorKind::Unsupported); arguments and mapping text are
    /// [`Invalid`](crate::ErrorKind::Invalid).
    GamepadError
);
