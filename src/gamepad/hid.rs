//! USB HID gamepads: which of a device's HID elements are its raw controls, how their values become raw events, and
//! the mappings, written in HID usages so they do not depend on the order a system lists elements in.
//!
//! **Raw controls.** Only input elements with a usable range count. Buttons are the Button page (by usage), then the
//! Generic Desktop d-pad usages, then one-bit Consumer usages (Home, Back, Record...), in that order. Axes are the
//! Generic Desktop X to Wheel usages, then the Simulation ones (rudder, throttle, accelerator, brake, steering).
//! Hats are the Generic Desktop hat switch. A usage listed twice counts once.
//!
//! **Mappings** are tables of (usage page, usage) → standard control. The Xbox one comes from an Xbox Wireless
//! Controller (045e:02fd, firmware 0x0903) over Bluetooth on macOS: its element dump and a recorded press of every
//! control are in this module's tests. Other devices get a guess built from the usual meaning of the usages, marked
//! as not known.

use super::{
    kind_for_vendor, Half, Mapping, RawEvent, Source, Target, BK_PAD_AXIS_LEFTX, BK_PAD_AXIS_LEFTY, BK_PAD_AXIS_RIGHTX,
    BK_PAD_AXIS_RIGHTY, BK_PAD_AXIS_TRIGGERLEFT, BK_PAD_AXIS_TRIGGERRIGHT, BK_PAD_BUTTON_BACK, BK_PAD_BUTTON_DPAD_DOWN,
    BK_PAD_BUTTON_DPAD_LEFT, BK_PAD_BUTTON_DPAD_RIGHT, BK_PAD_BUTTON_DPAD_UP, BK_PAD_BUTTON_EAST, BK_PAD_BUTTON_GUIDE,
    BK_PAD_BUTTON_LEFTSHOULDER, BK_PAD_BUTTON_LEFTSTICK, BK_PAD_BUTTON_MISC1, BK_PAD_BUTTON_NORTH,
    BK_PAD_BUTTON_RIGHTSHOULDER, BK_PAD_BUTTON_RIGHTSTICK, BK_PAD_BUTTON_SOUTH, BK_PAD_BUTTON_START,
    BK_PAD_BUTTON_WEST, BK_PAD_HAT_DOWN, BK_PAD_HAT_LEFT, BK_PAD_HAT_RIGHT, BK_PAD_HAT_UP, BK_PAD_MAX_RAW,
};
use std::collections::HashMap;

pub(crate) const PAGE_GENERIC_DESKTOP: u32 = 0x01;
pub(crate) const PAGE_SIMULATION: u32 = 0x02;
pub(crate) const PAGE_BUTTON: u32 = 0x09;
pub(crate) const PAGE_CONSUMER: u32 = 0x0c;

pub(crate) const USAGE_JOYSTICK: u32 = 0x04;
pub(crate) const USAGE_GAMEPAD: u32 = 0x05;
pub(crate) const USAGE_MULTI_AXIS: u32 = 0x08;

const GD_X: u32 = 0x30;
const GD_Y: u32 = 0x31;
const GD_Z: u32 = 0x32;
const GD_RX: u32 = 0x33;
const GD_RY: u32 = 0x34;
const GD_RZ: u32 = 0x35;
const GD_WHEEL: u32 = 0x38;
const GD_HAT: u32 = 0x39;
const GD_DPAD_UP: u32 = 0x90;
const GD_DPAD_DOWN: u32 = 0x91;
const GD_DPAD_RIGHT: u32 = 0x92;
const GD_DPAD_LEFT: u32 = 0x93;
const SIM_ACCELERATOR: u32 = 0xc4;
const SIM_BRAKE: u32 = 0xc5;
const CONSUMER_RECORD: u32 = 0xb2;
const CONSUMER_HOME: u32 = 0x223;
const CONSUMER_BACK: u32 = 0x224;

/// One input element of a device, as the system lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Element {
    /// The system's id for the element within the device.
    pub cookie: u32,
    pub page: u32,
    pub usage: u32,
    pub min: i64,
    pub max: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ctl {
    Button(u16),
    Axis(u16),
    Hat(u16),
}

/// A device's raw controls.
#[derive(Clone, Debug, Default)]
pub(crate) struct Layout {
    /// By cookie: the control and the element's logical range.
    pub by_cookie: HashMap<u32, (Ctl, i64, i64)>,
    pub by_usage: HashMap<(u32, u32), Ctl>,
    pub buttons: usize,
    pub axes: usize,
    pub hats: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Button,
    Axis,
    Hat,
}

/// The group of a usage and its rank within the group (lower first).
fn class(e: &Element) -> Option<(Group, u8)> {
    match (e.page, e.usage) {
        (PAGE_BUTTON, _) => Some((Group::Button, 0)),
        (PAGE_GENERIC_DESKTOP, GD_DPAD_UP..=GD_DPAD_LEFT) => Some((Group::Button, 1)),
        (PAGE_CONSUMER, _) if e.max - e.min == 1 => Some((Group::Button, 2)),
        (PAGE_GENERIC_DESKTOP, GD_X..=GD_WHEEL) => Some((Group::Axis, 0)),
        (PAGE_SIMULATION, 0xba | 0xbb | SIM_ACCELERATOR | SIM_BRAKE | 0xc8) => Some((Group::Axis, 1)),
        (PAGE_GENERIC_DESKTOP, GD_HAT) => Some((Group::Hat, 0)),
        _ => None,
    }
}

impl Layout {
    pub fn new(elements: &[Element]) -> Self {
        let mut found: Vec<(Group, u8, u32, u32, Element)> = Vec::new();
        for e in elements {
            if e.min >= e.max || found.iter().any(|f| (f.2, f.3) == (e.page, e.usage)) {
                continue;
            }
            if let Some((g, rank)) = class(e) {
                found.push((g, rank, e.page, e.usage, *e));
            }
        }
        found.sort_by_key(|f| (f.0, f.1, f.3));
        let mut l = Layout::default();
        for (g, _, page, usage, e) in found {
            let n = match g {
                Group::Button => &mut l.buttons,
                Group::Axis => &mut l.axes,
                Group::Hat => &mut l.hats,
            };
            if *n >= BK_PAD_MAX_RAW {
                continue;
            }
            let i = *n as u16;
            *n += 1;
            let ctl = match g {
                Group::Button => Ctl::Button(i),
                Group::Axis => Ctl::Axis(i),
                Group::Hat => Ctl::Hat(i),
            };
            l.by_cookie.insert(e.cookie, (ctl, e.min, e.max));
            l.by_usage.insert((page, usage), ctl);
        }
        l
    }

    /// The raw event for an element's new value, if the element is one of the controls.
    pub fn event(&self, key: u64, cookie: u32, value: i64) -> Option<RawEvent> {
        let &(ctl, min, max) = self.by_cookie.get(&cookie)?;
        Some(match ctl {
            Ctl::Button(i) => RawEvent::Button(key, i, value > min),
            Ctl::Axis(i) => RawEvent::Axis(key, i, scale(value, min, max)),
            Ctl::Hat(i) => RawEvent::Hat(key, i, hat_bits(value, min, max)),
        })
    }
}

/// A value over `min..=max` as -1..1.
pub(crate) fn scale(v: i64, min: i64, max: i64) -> f32 {
    let t = (v.clamp(min, max) - min) as f64 / (max - min) as f64;
    (2.0 * t - 1.0) as f32
}

/// A hat switch's value as `BK_PAD_HAT_*` bits. Eight positions run clockwise from up, four likewise; anything
/// outside the range (the "null state") is centred.
pub(crate) fn hat_bits(v: i64, min: i64, max: i64) -> u8 {
    const EIGHT: [u8; 8] = [
        BK_PAD_HAT_UP,
        BK_PAD_HAT_UP | BK_PAD_HAT_RIGHT,
        BK_PAD_HAT_RIGHT,
        BK_PAD_HAT_DOWN | BK_PAD_HAT_RIGHT,
        BK_PAD_HAT_DOWN,
        BK_PAD_HAT_DOWN | BK_PAD_HAT_LEFT,
        BK_PAD_HAT_LEFT,
        BK_PAD_HAT_UP | BK_PAD_HAT_LEFT,
    ];
    const FOUR: [u8; 4] = [BK_PAD_HAT_UP, BK_PAD_HAT_RIGHT, BK_PAD_HAT_DOWN, BK_PAD_HAT_LEFT];
    if v < min || v > max {
        return 0;
    }
    let i = (v - min) as usize;
    match max - min + 1 {
        8 => EIGHT[i],
        4 => FOUR[i],
        _ => 0,
    }
}

/// One line of a mapping table.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bind {
    page: u32,
    usage: u32,
    /// For a hat: the directions; otherwise 0.
    mask: u8,
    invert: bool,
    target: Target,
}

const fn button(page: u32, usage: u32, b: i32) -> Bind {
    Bind { page, usage, mask: 0, invert: false, target: Target::Button(b) }
}
const fn axis(page: u32, usage: u32, a: i32) -> Bind {
    Bind { page, usage, mask: 0, invert: false, target: Target::Axis(a) }
}
const fn hat(mask: u8, b: i32) -> Bind {
    Bind { page: PAGE_GENERIC_DESKTOP, usage: GD_HAT, mask, invert: false, target: Target::Button(b) }
}

const DPAD_HAT: [Bind; 4] = [
    hat(BK_PAD_HAT_UP, BK_PAD_BUTTON_DPAD_UP),
    hat(BK_PAD_HAT_DOWN, BK_PAD_BUTTON_DPAD_DOWN),
    hat(BK_PAD_HAT_LEFT, BK_PAD_BUTTON_DPAD_LEFT),
    hat(BK_PAD_HAT_RIGHT, BK_PAD_BUTTON_DPAD_RIGHT),
];
const DPAD_USAGES: [Bind; 4] = [
    button(PAGE_GENERIC_DESKTOP, GD_DPAD_UP, BK_PAD_BUTTON_DPAD_UP),
    button(PAGE_GENERIC_DESKTOP, GD_DPAD_DOWN, BK_PAD_BUTTON_DPAD_DOWN),
    button(PAGE_GENERIC_DESKTOP, GD_DPAD_LEFT, BK_PAD_BUTTON_DPAD_LEFT),
    button(PAGE_GENERIC_DESKTOP, GD_DPAD_RIGHT, BK_PAD_BUTTON_DPAD_RIGHT),
];

/// The Xbox Wireless Controller over Bluetooth, from the recording of a 045e:02fd pad (see the tests). The Record
/// usage is the Series pads' Share button; the recorded pad has none. The d-pad is the hat (added with the others).
const XBOX_BLUETOOTH: [Bind; 18] = [
    button(PAGE_BUTTON, 1, BK_PAD_BUTTON_SOUTH),
    button(PAGE_BUTTON, 2, BK_PAD_BUTTON_EAST),
    button(PAGE_BUTTON, 4, BK_PAD_BUTTON_WEST),
    button(PAGE_BUTTON, 5, BK_PAD_BUTTON_NORTH),
    button(PAGE_BUTTON, 7, BK_PAD_BUTTON_LEFTSHOULDER),
    button(PAGE_BUTTON, 8, BK_PAD_BUTTON_RIGHTSHOULDER),
    button(PAGE_BUTTON, 12, BK_PAD_BUTTON_START),
    button(PAGE_BUTTON, 14, BK_PAD_BUTTON_LEFTSTICK),
    button(PAGE_BUTTON, 15, BK_PAD_BUTTON_RIGHTSTICK),
    button(PAGE_CONSUMER, CONSUMER_BACK, BK_PAD_BUTTON_BACK),
    button(PAGE_CONSUMER, CONSUMER_HOME, BK_PAD_BUTTON_GUIDE),
    button(PAGE_CONSUMER, CONSUMER_RECORD, BK_PAD_BUTTON_MISC1),
    axis(PAGE_GENERIC_DESKTOP, GD_X, BK_PAD_AXIS_LEFTX),
    axis(PAGE_GENERIC_DESKTOP, GD_Y, BK_PAD_AXIS_LEFTY),
    axis(PAGE_GENERIC_DESKTOP, GD_Z, BK_PAD_AXIS_RIGHTX),
    axis(PAGE_GENERIC_DESKTOP, GD_RZ, BK_PAD_AXIS_RIGHTY),
    axis(PAGE_SIMULATION, SIM_BRAKE, BK_PAD_AXIS_TRIGGERLEFT),
    axis(PAGE_SIMULATION, SIM_ACCELERATOR, BK_PAD_AXIS_TRIGGERRIGHT),
];

/// Xbox pads whose mapping has been checked on the device.
const XBOX_KNOWN: [u16; 1] = [0x02fd];

/// Stick and trigger usages for a device not in a table: X/Y left; Z/Rz right with Rx/Ry as triggers, or Rx/Ry right
/// when there is no Rz; the Simulation brake and accelerator as triggers.
fn guessed_axes(l: &Layout) -> Vec<Bind> {
    let gd = PAGE_GENERIC_DESKTOP;
    let mut v = vec![axis(gd, GD_X, BK_PAD_AXIS_LEFTX), axis(gd, GD_Y, BK_PAD_AXIS_LEFTY)];
    if l.by_usage.contains_key(&(gd, GD_RZ)) {
        v.extend([axis(gd, GD_Z, BK_PAD_AXIS_RIGHTX), axis(gd, GD_RZ, BK_PAD_AXIS_RIGHTY)]);
        v.extend([axis(gd, GD_RX, BK_PAD_AXIS_TRIGGERLEFT), axis(gd, GD_RY, BK_PAD_AXIS_TRIGGERRIGHT)]);
    } else {
        v.extend([axis(gd, GD_RX, BK_PAD_AXIS_RIGHTX), axis(gd, GD_RY, BK_PAD_AXIS_RIGHTY)]);
    }
    v.extend([
        axis(PAGE_SIMULATION, SIM_BRAKE, BK_PAD_AXIS_TRIGGERLEFT),
        axis(PAGE_SIMULATION, SIM_ACCELERATOR, BK_PAD_AXIS_TRIGGERRIGHT),
    ]);
    v
}

/// Buttons for a device not in a table, by Button-page usage, in the most common order.
const GUESSED_BUTTONS: [i32; 11] = [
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

/// Turn table lines into a mapping for this device; lines whose usage it lacks are left out.
fn resolve(kind: u32, l: &Layout, binds: &[Bind]) -> Mapping {
    let mut out = Vec::new();
    for b in binds {
        let Some(&ctl) = l.by_usage.get(&(b.page, b.usage)) else { continue };
        let source = match ctl {
            Ctl::Button(i) => Source::Button(i),
            Ctl::Axis(i) => Source::Axis { index: i, half: Half::Whole, invert: b.invert },
            Ctl::Hat(_) if b.mask == 0 => continue,
            Ctl::Hat(i) => Source::Hat { index: i, mask: b.mask },
        };
        out.push((source, b.target));
    }
    Mapping { kind, binds: out }
}

/// The mapping for a device, and whether it has been checked on that device.
pub(crate) fn mapping_for(vendor: u16, product: u16, l: &Layout) -> (Mapping, bool) {
    let kind = kind_for_vendor(vendor);
    let mut binds: Vec<Bind> = Vec::new();
    let known = if vendor == 0x045e {
        binds.extend(XBOX_BLUETOOTH);
        XBOX_KNOWN.contains(&product)
    } else {
        binds.extend(GUESSED_BUTTONS.iter().enumerate().map(|(i, &b)| button(PAGE_BUTTON, i as u32 + 1, b)));
        binds.extend(guessed_axes(l));
        false
    };
    binds.extend(DPAD_HAT);
    binds.extend(DPAD_USAGES);
    (resolve(kind, l, &binds), known)
}

/// Where a raw axis rests before the device first reports it: -1 if it feeds a trigger as a whole axis (released),
/// otherwise 0 (the middle). Each is (index, value).
pub(crate) fn resting_axes(m: &Mapping) -> Vec<(u16, f32)> {
    let mut v: Vec<(u16, f32)> = m
        .binds
        .iter()
        .filter_map(|&(s, t)| match (s, t) {
            (Source::Axis { index, half: Half::Whole, invert }, Target::Axis(a)) if a >= BK_PAD_AXIS_TRIGGERLEFT => {
                Some((index, if invert { 1.0 } else { -1.0 }))
            }
            _ => None,
        })
        .collect();
    v.sort_by_key(|x| x.0);
    v.dedup_by_key(|x| x.0);
    v
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The input elements of an Xbox Wireless Controller, 045e:02fd firmware 0x0903, over Bluetooth on macOS, as
    /// IOKit listed them: (cookie, page, usage, min, max). Collections, outputs and the report-level elements (page
    /// 0) are not inputs and are left out here; the backend skips them by type.
    pub const XBOX_02FD: [(u32, u32, u32, i64, i64); 22] = [
        (33, 0x01, 0x30, 0, 65535),
        (34, 0x01, 0x31, 0, 65535),
        (35, 0x01, 0x32, 0, 65535),
        (36, 0x01, 0x35, 0, 65535),
        (32, 0x0c, 0x223, 0, 1),
        (16, 0x09, 1, 0, 1),
        (17, 0x09, 2, 0, 1),
        (18, 0x09, 3, 0, 1),
        (19, 0x09, 4, 0, 1),
        (20, 0x09, 5, 0, 1),
        (21, 0x09, 6, 0, 1),
        (22, 0x09, 7, 0, 1),
        (23, 0x09, 8, 0, 1),
        (24, 0x09, 9, 0, 1),
        (25, 0x09, 10, 0, 1),
        (26, 0x09, 11, 0, 1),
        (27, 0x09, 12, 0, 1),
        (28, 0x09, 13, 0, 1),
        (29, 0x09, 14, 0, 1),
        (30, 0x09, 15, 0, 1),
        (31, 0x0c, 0x224, 0, 1),
        (37, 0x02, 0xc5, 0, 1023),
    ];
    /// The rest of that pad's inputs: the right trigger, the hat and the battery strength (page 6, not a control).
    pub const XBOX_02FD_MORE: [(u32, u32, u32, i64, i64); 3] =
        [(38, 0x02, 0xc4, 0, 1023), (39, 0x01, 0x39, 1, 8), (40, 0x06, 0x20, 0, 255)];

    pub fn xbox_elements() -> Vec<Element> {
        XBOX_02FD
            .iter()
            .chain(XBOX_02FD_MORE.iter())
            .map(|&(cookie, page, usage, min, max)| Element { cookie, page, usage, min, max })
            .collect()
    }

    #[test]
    fn the_xbox_pad_has_17_buttons_6_axes_and_a_hat_in_usage_order() {
        let l = Layout::new(&xbox_elements());
        assert_eq!((l.buttons, l.axes, l.hats), (17, 6, 1));
        // Button page 1..15 first, then Consumer Home and Back.
        assert_eq!(l.by_usage[&(PAGE_BUTTON, 1)], Ctl::Button(0));
        assert_eq!(l.by_usage[&(PAGE_BUTTON, 15)], Ctl::Button(14));
        assert_eq!(l.by_usage[&(PAGE_CONSUMER, 0x223)], Ctl::Button(15));
        assert_eq!(l.by_usage[&(PAGE_CONSUMER, 0x224)], Ctl::Button(16));
        // X Y Z Rz, then brake (0xc4 accelerator sorts first).
        let axes: Vec<_> =
            [(1, 0x30), (1, 0x31), (1, 0x32), (1, 0x35), (2, 0xc4), (2, 0xc5)].iter().map(|u| l.by_usage[u]).collect();
        assert_eq!(axes, (0..6).map(Ctl::Axis).collect::<Vec<_>>());
        assert_eq!(l.by_cookie[&39], (Ctl::Hat(0), 1, 8));
        assert!(!l.by_cookie.contains_key(&40), "the battery is not a control");
    }

    #[test]
    fn values_scale_and_hats_decode() {
        assert_eq!(scale(0, 0, 65535), -1.0);
        assert_eq!(scale(65535, 0, 65535), 1.0);
        assert!(scale(32768, 0, 65535).abs() < 1e-4);
        assert_eq!(scale(2000, 0, 1023), 1.0, "limited to the range");
        assert_eq!(hat_bits(1, 1, 8), BK_PAD_HAT_UP);
        assert_eq!(hat_bits(3, 1, 8), BK_PAD_HAT_RIGHT);
        assert_eq!(hat_bits(4, 1, 8), BK_PAD_HAT_RIGHT | BK_PAD_HAT_DOWN);
        assert_eq!(hat_bits(8, 1, 8), BK_PAD_HAT_UP | BK_PAD_HAT_LEFT);
        assert_eq!(hat_bits(0, 1, 8), 0, "the null state is centred");
        assert_eq!(hat_bits(2, 0, 3), BK_PAD_HAT_DOWN);
        assert_eq!(hat_bits(2, 0, 5), 0, "a hat with an odd number of positions is not understood");
    }

    #[test]
    fn duplicates_empty_ranges_and_unknown_usages_are_skipped() {
        let e = |cookie, page, usage, min, max| Element { cookie, page, usage, min, max };
        let l = Layout::new(&[
            e(1, 0x09, 1, 0, 1),
            e(2, 0x09, 1, 0, 1),
            e(3, 0x09, 2, 0, 0),
            e(4, 0xff00, 1, 0, 255),
            e(5, 0x0c, 0xe9, 0, 1),
            e(6, 0x0c, 0xe0, 0, 100),
        ]);
        assert_eq!((l.buttons, l.axes, l.hats), (2, 0, 0));
        assert_eq!(l.by_cookie[&5].0, Ctl::Button(1), "a one-bit Consumer usage is a button");
        assert!(!l.by_cookie.contains_key(&2) && !l.by_cookie.contains_key(&6));
    }

    #[test]
    fn the_xbox_mapping_is_known_only_for_checked_products() {
        let l = Layout::new(&xbox_elements());
        let (m, known) = mapping_for(0x045e, 0x02fd, &l);
        assert!(known);
        assert_eq!(m.kind, crate::gamepad::BK_PAD_KIND_XBOX);
        // 11 buttons (no Record on this pad) + 6 axes + 4 hat directions.
        assert_eq!(m.binds.len(), 21);
        assert!(!mapping_for(0x045e, 0x0b13, &l).1);
        assert_eq!(resting_axes(&m), vec![(4, -1.0), (5, -1.0)]);
    }

    #[test]
    fn an_unknown_pad_gets_a_guess() {
        let e = |cookie, page, usage, min, max| Element { cookie, page, usage, min, max };
        let mut els: Vec<Element> = (1..=12).map(|u| e(u, 0x09, u, 0, 1)).collect();
        els.extend([e(20, 1, 0x30, 0, 255), e(21, 1, 0x31, 0, 255), e(22, 1, 0x32, 0, 255), e(23, 1, 0x35, 0, 255)]);
        els.extend([e(24, 1, 0x39, 0, 7)]);
        let l = Layout::new(&els);
        let (m, known) = mapping_for(0x1234, 0x5678, &l);
        assert!(!known);
        assert_eq!(m.kind, crate::gamepad::BK_PAD_KIND_UNKNOWN);
        assert!(m.binds.contains(&(Source::Button(0), Target::Button(BK_PAD_BUTTON_SOUTH))));
        assert!(m.binds.contains(&(
            Source::Axis { index: 3, half: Half::Whole, invert: false },
            Target::Axis(BK_PAD_AXIS_RIGHTY)
        )));
        assert!(m
            .binds
            .contains(&(Source::Hat { index: 0, mask: BK_PAD_HAT_LEFT }, Target::Button(BK_PAD_BUTTON_DPAD_LEFT))));
        assert!(resting_axes(&m).is_empty(), "no trigger axes, so nothing rests at -1");
    }
}
