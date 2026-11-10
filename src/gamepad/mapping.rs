//! How a device's raw controls become the standard layout.
//!
//! A device reports *raw* controls: buttons (up or down), axes (scaled by the backend to -1..1 over the range the
//! device declares) and hats (a direction, as a bit mask of `BK_PAD_HAT_*`). A [`Mapping`] lists which raw control
//! drives which standard button or axis. Each raw control is first turned into an *activation* from 0 to 1:
//!
//! - a button: 0 or 1;
//! - a hat: 1 while it points in any of the bound directions;
//! - a whole axis: `(v + 1) / 2`, so a trigger reported over the whole range reads 0 released and 1 pulled;
//! - half an axis: how far it is past the middle on that side (`max(v, 0)` or `max(-v, 0)`), for devices that put
//!   two controls on one axis.
//!
//! A standard button is down while any of its sources has an activation of at least one half. A trigger takes the
//! largest activation of its sources. A stick axis adds up its sources: a whole axis gives its value `v`, half an
//! axis its signed part (`max(v, 0)` or `min(v, 0)`), and a button or hat its activation; the sum is limited to -1..1.
//! `invert` flips an axis (`v` becomes `-v`) before any of this.

use super::{BK_PAD_AXIS_COUNT, BK_PAD_AXIS_TRIGGERLEFT, BK_PAD_BUTTON_COUNT};

/// Hat directions, as bits.
pub const BK_PAD_HAT_UP: u8 = 1;
/// Hat pointing right.
pub const BK_PAD_HAT_RIGHT: u8 = 2;
/// Hat pointing down.
pub const BK_PAD_HAT_DOWN: u8 = 4;
/// Hat pointing left.
pub const BK_PAD_HAT_LEFT: u8 = 8;

/// The kind of controller, for showing the right button labels.
pub const BK_PAD_KIND_UNKNOWN: u32 = 0;
/// An Xbox-style pad.
pub const BK_PAD_KIND_XBOX: u32 = 1;
/// A PlayStation-style pad.
pub const BK_PAD_KIND_PLAYSTATION: u32 = 2;
/// A Nintendo-style pad.
pub const BK_PAD_KIND_NINTENDO: u32 = 3;

/// Which part of an axis a source uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    /// The whole axis.
    Whole,
    /// Only its positive half.
    Positive,
    /// Only its negative half.
    Negative,
}

/// A raw control of the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A raw button, by index.
    Button(u16),
    /// A raw axis (or half of one), possibly inverted.
    Axis {
        /// The raw axis.
        index: u16,
        /// Which part of it.
        half: Half,
        /// Flip its direction.
        invert: bool,
    },
    /// A raw hat direction.
    Hat {
        /// The raw hat.
        index: u16,
        /// The `BK_PAD_HAT_*` bits.
        mask: u8,
    },
}

/// A standard control (`BK_PAD_BUTTON_*` or `BK_PAD_AXIS_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// A standard button.
    Button(i32),
    /// A standard axis.
    Axis(i32),
}

/// A device's mapping to the standard layout.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mapping {
    /// `BK_PAD_KIND_*`.
    pub kind: u32,
    /// Which raw control drives which standard one.
    pub binds: Vec<(Source, Target)>,
}

/// The raw controls of a device, as last reported.
#[derive(Clone, Debug, Default)]
pub(crate) struct Raw {
    pub buttons: Vec<bool>,
    pub axes: Vec<f32>,
    pub hats: Vec<u8>,
}

impl Raw {
    pub fn new(buttons: usize, axes: usize, hats: usize) -> Self {
        Self { buttons: vec![false; buttons], axes: vec![0.0; axes], hats: vec![0; hats] }
    }

    fn axis(&self, index: u16, invert: bool) -> f32 {
        let v = self.axes.get(index as usize).copied().unwrap_or(0.0);
        if invert {
            -v
        } else {
            v
        }
    }

    /// The source's activation, 0..1.
    fn activation(&self, s: Source) -> f32 {
        match s {
            Source::Button(i) => self.buttons.get(i as usize).map_or(0.0, |&d| d as u8 as f32),
            Source::Hat { index, mask } => self.hats.get(index as usize).map_or(0.0, |&h| (h & mask != 0) as u8 as f32),
            Source::Axis { index, half, invert } => {
                let v = self.axis(index, invert);
                match half {
                    Half::Whole => (v + 1.0) / 2.0,
                    Half::Positive => v.max(0.0),
                    Half::Negative => (-v).max(0.0),
                }
            }
        }
    }

    /// The source's contribution to a stick axis, -1..1.
    fn signed(&self, s: Source) -> f32 {
        match s {
            Source::Axis { index, half, invert } => {
                let v = self.axis(index, invert);
                match half {
                    Half::Whole => v,
                    Half::Positive => v.max(0.0),
                    Half::Negative => v.min(0.0),
                }
            }
            other => self.activation(other),
        }
    }
}

impl Mapping {
    /// Raw button `i` is standard button `i`; raw axes 0-3 are the sticks over -1..1 and 4-5 the triggers over 0..1.
    /// Virtual pads use it, so their controls are set with the standard numbers.
    pub fn standard(kind: u32) -> Self {
        let mut binds: Vec<(Source, Target)> =
            (0..BK_PAD_BUTTON_COUNT).map(|b| (Source::Button(b as u16), Target::Button(b))).collect();
        for a in 0..BK_PAD_AXIS_COUNT {
            let half = if a >= BK_PAD_AXIS_TRIGGERLEFT { Half::Positive } else { Half::Whole };
            binds.push((Source::Axis { index: a as u16, half, invert: false }, Target::Axis(a)));
        }
        Self { kind, binds }
    }

    /// The standard buttons held (bit `n` for button `n`) and the axes before deadzones.
    pub(crate) fn apply(&self, raw: &Raw) -> (u32, [f32; BK_PAD_AXIS_COUNT as usize]) {
        let mut buttons = 0u32;
        let mut axes = [0f32; BK_PAD_AXIS_COUNT as usize];
        for &(s, t) in &self.binds {
            match t {
                Target::Button(b) if (0..BK_PAD_BUTTON_COUNT).contains(&b) => {
                    if raw.activation(s) >= 0.5 {
                        buttons |= 1 << b;
                    }
                }
                Target::Axis(a) if (BK_PAD_AXIS_TRIGGERLEFT..BK_PAD_AXIS_COUNT).contains(&a) => {
                    axes[a as usize] = axes[a as usize].max(raw.activation(s));
                }
                Target::Axis(a) if (0..BK_PAD_AXIS_TRIGGERLEFT).contains(&a) => axes[a as usize] += raw.signed(s),
                _ => {}
            }
        }
        for v in &mut axes {
            *v = v.clamp(-1.0, 1.0);
        }
        (buttons, axes)
    }
}

/// A raw value over `min..=max` as -1..1 (values outside are limited to the range).
pub(crate) fn scale(v: i64, min: i64, max: i64) -> f32 {
    let t = (v.clamp(min, max) - min) as f64 / (max - min) as f64;
    (2.0 * t - 1.0) as f32
}

/// The kind of controller a USB vendor id suggests.
pub fn kind_for_vendor(vendor: u16) -> u32 {
    match vendor {
        0x045e => BK_PAD_KIND_XBOX,
        0x054c => BK_PAD_KIND_PLAYSTATION,
        0x057e => BK_PAD_KIND_NINTENDO,
        _ => BK_PAD_KIND_UNKNOWN,
    }
}

/// Apply a radial deadzone to a stick: inside `dz` it reads (0, 0); outside, the distance from the centre is
/// rescaled so it rises smoothly from 0 at the deadzone's edge to 1 at full tilt (the direction is kept).
pub fn stick_deadzone(x: f32, y: f32, dz: f32) -> (f32, f32) {
    let m = (x * x + y * y).sqrt();
    if m <= dz || m == 0.0 {
        return (0.0, 0.0);
    }
    let s = ((m.min(1.0) - dz) / (1.0 - dz)) / m;
    (x * s, y * s)
}

/// Apply a deadzone to a trigger: below `dz` it reads 0, then it rises to 1.
pub fn trigger_deadzone(v: f32, dz: f32) -> f32 {
    if v <= dz {
        0.0
    } else {
        ((v - dz) / (1.0 - dz)).min(1.0)
    }
}
