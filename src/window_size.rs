//! Window sizes: the arithmetic behind surfaces that follow their window's size.
//!
//! A window has a size in *physical* pixels (the screen's own pixels) and a *scale factor*: how many physical pixels
//! make one logical pixel (1 on most screens, 2 on most high-DPI ones). Sizes a program asks for are logical; sizes the
//! window system reports are physical. A window's drawing surface is either *fixed* ([`BK_SURFACE_FIXED`]: it keeps
//! the size it was opened at and is scaled to fill the window) or *follows* the window ([`BK_SURFACE_FOLLOW`]: it is
//! resized with the window, so nothing is stretched). This module needs no window, so it is always built.
//!
//! ```
//! use brightkiln::window_size::{follow_size, logical_size};
//!
//! // A 800 x 450 window on a high-DPI screen is 1600 x 900 screen pixels.
//! assert_eq!(logical_size((1600, 900), 2.0), (800, 450));
//! // A following surface has one pixel per screen pixel (sharp) ...
//! assert_eq!(follow_size((1600, 900), 2.0, true), Some((1600, 900)));
//! // ... or, without high-DPI, one per logical pixel (the same size on every screen).
//! assert_eq!(follow_size((1600, 900), 2.0, false), Some((800, 450)));
//! // A minimized window has no area: the surface keeps its size.
//! assert_eq!(follow_size((0, 0), 2.0, true), None);
//! ```

use crate::surface::BK_MAX_PIXELS;

/// The surface keeps the size it was opened at and is scaled to fill the window (the default).
pub const BK_SURFACE_FIXED: u32 = 0;
/// The surface takes the window's size whenever the window is resized, so nothing is stretched.
pub const BK_SURFACE_FOLLOW: u32 = 1;

pub(crate) const SURFACE_MODE_ERROR: &str = "the surface mode must be BK_SURFACE_FIXED (0) or BK_SURFACE_FOLLOW (1)";

/// An ordinary window with a frame (the default).
pub const BK_WINDOW_WINDOWED: u32 = 0;
/// A frameless window covering a whole monitor, at the monitor's own video mode (switching to it is quick).
pub const BK_WINDOW_BORDERLESS: u32 = 1;
/// A framed window as large as the monitor's work area allows.
pub const BK_WINDOW_MAXIMIZED: u32 = 2;
/// The monitor switched to a video mode of your choice ([`VideoMode`]), with the window covering it.
pub const BK_WINDOW_EXCLUSIVE: u32 = 3;

/// Wait for the display's vertical refresh; never tears, may queue a frame (the default; always available).
pub const BK_VSYNC_FIFO: u32 = 0;
/// Wait for the refresh, but replace a waiting frame with a newer one: no tearing, less delay.
pub const BK_VSYNC_MAILBOX: u32 = 1;
/// Present at once: least delay, may tear.
pub const BK_VSYNC_IMMEDIATE: u32 = 2;

/// The pointer moves freely (the default).
pub const BK_GRAB_NONE: u32 = 0;
/// The pointer cannot leave the window.
pub const BK_GRAB_CONFINED: u32 = 1;
/// The pointer stays in place, its movement still reported.
pub const BK_GRAB_LOCKED: u32 = 2;

/// Make a mode enum: `#[repr(u32)]` with the C numbers, `From<Enum> for u32`, and `TryFrom<u32>` giving
/// a [`WindowError`] of kind `Invalid` with `$err` for any other number.
macro_rules! mode_enum {
    ($(#[$m:meta])* $name:ident, $err:expr, { $($(#[$vm:meta])* $v:ident = $c:expr),+ $(,)? }) => {
        $(#[$m])*
        #[repr(u32)]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$vm])* $v = $c),+
        }

        impl From<$name> for u32 {
            fn from(m: $name) -> u32 {
                m as u32
            }
        }

        impl TryFrom<u32> for $name {
            type Error = $crate::window_size::WindowError;
            fn try_from(v: u32) -> Result<Self, $crate::window_size::WindowError> {
                $(if v == $c {
                    return Ok($name::$v);
                })+
                Err($err.into())
            }
        }
    };
}
pub(crate) use mode_enum;

mode_enum!(
    /// How a window's drawing surface (or GPU canvas) follows the window: [`BK_SURFACE_FIXED`] and
    /// [`BK_SURFACE_FOLLOW`] in C and Python. `u32::from` and `SurfaceMode::try_from` convert.
    ///
    /// ```
    /// use brightkiln::window_size::{SurfaceMode, BK_SURFACE_FOLLOW};
    /// assert_eq!(u32::from(SurfaceMode::Follow), BK_SURFACE_FOLLOW);
    /// assert_eq!(SurfaceMode::try_from(0), Ok(SurfaceMode::Fixed));
    /// assert!(SurfaceMode::try_from(2).is_err());
    /// ```
    SurfaceMode, SURFACE_MODE_ERROR, {
        /// The surface keeps the size it was opened at and is scaled to fill the window (the default).
        #[default]
        Fixed = BK_SURFACE_FIXED,
        /// The surface takes the window's size whenever the window is resized.
        Follow = BK_SURFACE_FOLLOW,
    }
);

mode_enum!(
    /// A window's mode: [`BK_WINDOW_WINDOWED`] and the other `BK_WINDOW_*` numbers in C and Python.
    ///
    /// ```
    /// use brightkiln::window_size::{WindowMode, BK_WINDOW_BORDERLESS};
    /// assert_eq!(WindowMode::try_from(BK_WINDOW_BORDERLESS), Ok(WindowMode::Borderless));
    /// assert_eq!(u32::from(WindowMode::Exclusive), 3);
    /// ```
    WindowMode, WINDOW_MODE_ERROR, {
        /// An ordinary window with a frame (the default).
        #[default]
        Windowed = BK_WINDOW_WINDOWED,
        /// A frameless window covering a whole monitor, at the monitor's own video mode.
        Borderless = BK_WINDOW_BORDERLESS,
        /// A framed window as large as the monitor's work area allows.
        Maximized = BK_WINDOW_MAXIMIZED,
        /// The monitor switched to a video mode of your choice, with the window covering it.
        Exclusive = BK_WINDOW_EXCLUSIVE,
    }
);

mode_enum!(
    /// How a GPU window presents frames: [`BK_VSYNC_FIFO`] and the other `BK_VSYNC_*` numbers in C and Python.
    ///
    /// ```
    /// use brightkiln::window_size::VsyncMode;
    /// assert_eq!(VsyncMode::default(), VsyncMode::Fifo);
    /// assert_eq!(VsyncMode::try_from(2), Ok(VsyncMode::Immediate));
    /// ```
    VsyncMode, VSYNC_ERROR, {
        /// Wait for the display's refresh; never tears (the default; always available).
        #[default]
        Fifo = BK_VSYNC_FIFO,
        /// Wait for the refresh, but replace a waiting frame with a newer one.
        Mailbox = BK_VSYNC_MAILBOX,
        /// Present at once: least delay, may tear.
        Immediate = BK_VSYNC_IMMEDIATE,
    }
);

mode_enum!(
    /// Whether a window holds the mouse pointer: [`BK_GRAB_NONE`] and the other `BK_GRAB_*` numbers in C and Python.
    /// Not every platform supports every mode.
    ///
    /// ```
    /// use brightkiln::window_size::CursorGrab;
    /// assert_eq!(CursorGrab::try_from(1), Ok(CursorGrab::Confined));
    /// assert!(CursorGrab::try_from(3).is_err());
    /// ```
    CursorGrab, CURSOR_GRAB_ERROR, {
        /// The pointer moves freely (the default).
        #[default]
        Free = BK_GRAB_NONE,
        /// The pointer cannot leave the window.
        Confined = BK_GRAB_CONFINED,
        /// The pointer stays in place (its movement still reported).
        Locked = BK_GRAB_LOCKED,
    }
);

pub(crate) const CURSOR_GRAB_ERROR: &str =
    "the cursor grab mode must be BK_GRAB_NONE (0), BK_GRAB_CONFINED (1) or BK_GRAB_LOCKED (2)";

pub(crate) const WINDOW_MODE_ERROR: &str = "the window mode must be BK_WINDOW_WINDOWED (0), BK_WINDOW_BORDERLESS (1), \
     BK_WINDOW_MAXIMIZED (2) or BK_WINDOW_EXCLUSIVE (3)";
pub(crate) const OPEN_EXCLUSIVE_ERROR: &str =
    "a window cannot open in exclusive fullscreen: open it, then choose one of its monitor's video modes";
pub(crate) const VSYNC_ERROR: &str = "vsync must be BK_VSYNC_FIFO (0), BK_VSYNC_MAILBOX (1) or BK_VSYNC_IMMEDIATE (2)";
#[cfg(feature = "window")]
pub(crate) const NO_MONITOR_ERROR: &str = "there is no monitor with that number";
#[cfg(feature = "window")]
pub(crate) const NEED_VIDEO_MODE_ERROR: &str = "exclusive fullscreen needs a video mode";
#[cfg(feature = "window")]
pub(crate) const UNKNOWN_VIDEO_MODE_ERROR: &str = "that video mode is not one of the monitor's";

/// One of a monitor's video modes, for exclusive fullscreen. Sizes are in screen pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VideoMode {
    /// Width in screen pixels.
    pub width: u32,
    /// Height in screen pixels.
    pub height: u32,
    /// Bits per pixel.
    pub bit_depth: u32,
    /// The refresh rate in thousandths of a hertz (59940 is 59.94 Hz).
    pub refresh_millihertz: u32,
}

/// A monitor: where it is on the desktop and how large, in screen pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorInfo {
    /// Left edge on the desktop.
    pub x: i32,
    /// Top edge on the desktop.
    pub y: i32,
    /// Width in screen pixels.
    pub width: u32,
    /// Height in screen pixels.
    pub height: u32,
    /// The current refresh rate in thousandths of a hertz, 0 if unknown.
    pub refresh_millihertz: u32,
    /// Screen pixels per logical pixel on this monitor.
    pub scale: f64,
}

/// Put video modes in the order they are listed: largest first, then highest refresh rate, then deepest colour,
/// with repeats removed. The order depends only on the modes, never on how the system listed them.
///
/// ```
/// use brightkiln::window_size::{sort_video_modes, VideoMode};
/// let m = |w, h, r| VideoMode { width: w, height: h, bit_depth: 32, refresh_millihertz: r };
/// let mut v = vec![m(800, 600, 60000), m(1920, 1080, 60000), m(1920, 1080, 120000), m(800, 600, 60000)];
/// sort_video_modes(&mut v);
/// assert_eq!(v, [m(1920, 1080, 120000), m(1920, 1080, 60000), m(800, 600, 60000)]);
/// ```
pub fn sort_video_modes(modes: &mut Vec<VideoMode>) {
    let key = |m: &VideoMode| (m.width as u64 * m.height as u64, m.width, m.refresh_millihertz, m.bit_depth, m.height);
    modes.sort_by_key(|m| std::cmp::Reverse(key(m)));
    modes.dedup();
}

/// The vsync mode a GPU window gets when it asks for `wanted` and the system offers `offered`: `wanted` if offered,
/// else [`VsyncMode::Fifo`] (every system has it).
///
/// ```
/// use brightkiln::window_size::{pick_vsync, VsyncMode};
/// assert_eq!(pick_vsync(VsyncMode::Mailbox, &[VsyncMode::Fifo, VsyncMode::Immediate]), VsyncMode::Fifo);
/// assert_eq!(pick_vsync(VsyncMode::Immediate, &[VsyncMode::Fifo, VsyncMode::Immediate]), VsyncMode::Immediate);
/// ```
pub fn pick_vsync(wanted: VsyncMode, offered: &[VsyncMode]) -> VsyncMode {
    if offered.contains(&wanted) {
        wanted
    } else {
        VsyncMode::Fifo
    }
}

/// Check a window mode number.
pub(crate) fn check_window_mode(mode: u32) -> Result<(), WindowError> {
    if mode > BK_WINDOW_EXCLUSIVE {
        Err(WINDOW_MODE_ERROR.into())
    } else {
        Ok(())
    }
}

/// A usable scale factor: anything that is not a positive finite number counts as 1.
fn sane_scale(scale: f64) -> f64 {
    if scale.is_nan() || scale <= 0.0 || scale.is_infinite() {
        1.0
    } else {
        scale
    }
}

/// The logical size of a window `physical` pixels large at `scale`: each side divided by the scale and rounded to
/// the nearest whole pixel, at least 1 (a side of 0, a minimized window, stays 0).
///
/// ```
/// use brightkiln::window_size::logical_size;
/// assert_eq!(logical_size((1601, 900), 2.0), (801, 450)); // 800.5 rounds up
/// assert_eq!(logical_size((1, 0), 2.0), (1, 0));
/// assert_eq!(logical_size((640, 480), f64::NAN), (640, 480)); // a nonsense scale counts as 1
/// ```
pub fn logical_size(physical: (u32, u32), scale: f64) -> (u32, u32) {
    let s = sane_scale(scale);
    let side = |p: u32| {
        if p == 0 {
            0
        } else {
            (p as f64 / s).round().clamp(1.0, u32::MAX as f64) as u32
        }
    };
    (side(physical.0), side(physical.1))
}

/// The size a following surface takes in a window `physical` pixels large: the physical size when `high_dpi` (one
/// surface pixel per screen pixel), else the logical size. `None` when the window has no area (minimized) or the
/// size is more than a surface can hold (see [`BK_MAX_PIXELS`]): the surface then keeps the size it has.
///
/// ```
/// use brightkiln::window_size::follow_size;
/// assert_eq!(follow_size((1280, 720), 1.0, true), Some((1280, 720)));
/// assert_eq!(follow_size((1280, 720), 1.5, false), Some((853, 480)));
/// assert_eq!(follow_size((1 << 20, 1 << 20), 1.0, true), None); // too many pixels
/// ```
pub fn follow_size(physical: (u32, u32), scale: f64, high_dpi: bool) -> Option<(u32, u32)> {
    let (w, h) = if high_dpi { physical } else { logical_size(physical, scale) };
    (w > 0 && h > 0 && (w as u64) * (h as u64) <= BK_MAX_PIXELS).then_some((w, h))
}

/// Check a pair of window size limits (logical pixels; 0 on a side means no limit there): the minimum may not be
/// larger than the maximum on a side that has both.
///
/// ```
/// use brightkiln::window_size::check_limits;
/// assert!(check_limits((320, 200), (0, 0)).is_ok());
/// assert!(check_limits((320, 200), (640, 0)).is_ok());
/// assert!(check_limits((320, 200), (300, 0)).is_err());
/// ```
pub fn check_limits(min: (u32, u32), max: (u32, u32)) -> Result<(), WindowError> {
    if (max.0 != 0 && min.0 > max.0) || (max.1 != 0 && min.1 > max.1) {
        Err("the minimum size is larger than the maximum size".into())
    } else {
        Ok(())
    }
}

/// How to open a window: start from `bk_window_options` (Rust: `WindowOptions::new`) and change what you need.
/// Yes/no fields are 1 or 0. Sizes are in logical pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowOptions {
    /// The window's width; with `BK_SURFACE_FIXED`, also the surface's.
    pub width: u32,
    /// The window's height; with `BK_SURFACE_FIXED`, also the surface's.
    pub height: u32,
    /// `BK_SURFACE_FIXED` (the default) or `BK_SURFACE_FOLLOW`.
    pub surface: u32,
    /// With `BK_SURFACE_FOLLOW`: 1 (the default) for one surface pixel per screen pixel, sharp on high-DPI screens;
    /// 0 for one per logical pixel (the same size on every screen, scaled up on high-DPI ones).
    pub high_dpi: i32,
    /// 1 (the default) if the user may resize the window.
    pub resizable: i32,
    /// The narrowest the user can make the window; 0 for no limit.
    pub min_width: u32,
    /// The shortest the user can make the window; 0 for no limit.
    pub min_height: u32,
    /// The widest the user can make the window; 0 for no limit.
    pub max_width: u32,
    /// The tallest the user can make the window; 0 for no limit.
    pub max_height: u32,
    /// How the window opens: `BK_WINDOW_WINDOWED` (the default), `BK_WINDOW_BORDERLESS` or `BK_WINDOW_MAXIMIZED`
    /// (exclusive fullscreen needs a video mode, so it is chosen once the window is open).
    pub window_mode: u32,
    /// GPU windows: `BK_VSYNC_FIFO` (the default), `BK_VSYNC_MAILBOX` or `BK_VSYNC_IMMEDIATE`, falling back to
    /// `BK_VSYNC_FIFO` where the system lacks the mode. The software window ignores it and paces by frame rate.
    pub vsync: u32,
}

impl WindowOptions {
    /// A `width` x `height` window with a fixed surface of that size, resizable, high-DPI on, no size limits.
    ///
    /// ```
    /// use brightkiln::window_size::{WindowOptions, BK_SURFACE_FOLLOW};
    /// let o = WindowOptions { surface: BK_SURFACE_FOLLOW, min_width: 320, min_height: 180, ..WindowOptions::new(640, 360) };
    /// assert!(o.validate().is_ok());
    /// assert!(WindowOptions { width: 0, ..o }.validate().is_err());
    /// ```
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            surface: BK_SURFACE_FIXED,
            high_dpi: 1,
            resizable: 1,
            min_width: 0,
            min_height: 0,
            max_width: 0,
            max_height: 0,
            window_mode: BK_WINDOW_WINDOWED,
            vsync: BK_VSYNC_FIFO,
        }
    }

    /// Check the options: a size of at least 1 x 1, a known surface mode, yes/no fields 0 or 1, limits that do
    /// not cross (see [`check_limits`]), a window mode a window can open in, and a known vsync mode.
    pub fn validate(&self) -> Result<(), WindowError> {
        if self.width == 0 || self.height == 0 {
            return Err("the window size must be at least 1 x 1".into());
        }
        if self.surface != BK_SURFACE_FIXED && self.surface != BK_SURFACE_FOLLOW {
            return Err(SURFACE_MODE_ERROR.into());
        }
        if !matches!(self.high_dpi, 0 | 1) || !matches!(self.resizable, 0 | 1) {
            return Err("high_dpi and resizable must be 0 or 1".into());
        }
        check_limits((self.min_width, self.min_height), (self.max_width, self.max_height))?;
        check_window_mode(self.window_mode)?;
        if self.window_mode == BK_WINDOW_EXCLUSIVE {
            return Err(OPEN_EXCLUSIVE_ERROR.into());
        }
        VsyncMode::try_from(self.vsync).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_sizes_round_to_the_nearest_pixel_and_never_reach_zero() {
        assert_eq!(logical_size((3, 1), 2.0), (2, 1)); // 1.5 rounds away from zero; 0.5 too, and at least 1
        assert_eq!(logical_size((1, 1), 4.0), (1, 1));
        assert_eq!(logical_size((1000, 750), 1.25), (800, 600));
        assert_eq!(logical_size((0, 7), 1.0), (0, 7));
    }

    #[test]
    fn nonsense_scales_count_as_one() {
        for s in [0.0, -2.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(logical_size((640, 480), s), (640, 480), "scale {s}");
            assert_eq!(follow_size((640, 480), s, false), Some((640, 480)), "scale {s}");
        }
    }

    #[test]
    fn a_following_surface_keeps_its_size_for_a_window_with_no_area_or_too_many_pixels() {
        assert_eq!(follow_size((0, 480), 1.0, true), None);
        assert_eq!(follow_size((640, 0), 2.0, false), None);
        assert_eq!(follow_size((u32::MAX, 2), 1.0, true), None);
        let side = 1u32 << 14; // exactly BK_MAX_PIXELS
        assert_eq!(follow_size((side, side), 1.0, true), Some((side, side)));
        assert_eq!(follow_size((side + 1, side), 1.0, true), None);
        assert_eq!(follow_size((side * 2, side * 2), 2.0, false), Some((side, side)));
    }

    #[test]
    fn options_are_checked() {
        let o = WindowOptions::new(10, 10);
        assert_eq!(o.validate(), Ok(()));
        let bad = [
            (WindowOptions { width: 0, ..o }, "at least 1 x 1"),
            (WindowOptions { height: 0, ..o }, "at least 1 x 1"),
            (WindowOptions { surface: 2, ..o }, "BK_SURFACE_FOLLOW (1)"),
            (WindowOptions { high_dpi: 2, ..o }, "0 or 1"),
            (WindowOptions { resizable: -1, ..o }, "0 or 1"),
            (WindowOptions { min_width: 11, max_width: 10, ..o }, "larger than the maximum"),
            (WindowOptions { min_height: 11, max_height: 10, ..o }, "larger than the maximum"),
            (WindowOptions { window_mode: 4, ..o }, "BK_WINDOW_EXCLUSIVE (3)"),
            (WindowOptions { window_mode: BK_WINDOW_EXCLUSIVE, ..o }, "cannot open in exclusive"),
            (WindowOptions { vsync: 3, ..o }, "BK_VSYNC_IMMEDIATE (2)"),
        ];
        for (opts, want) in bad {
            let e = opts.validate().unwrap_err();
            assert!(e.message.contains(want), "{opts:?}: {e}");
        }
        // A limit on one side only, or a minimum with no maximum, is fine.
        assert_eq!(WindowOptions { min_width: 500, max_height: 5, ..o }.validate(), Ok(()));
        for (mode, vsync) in [(BK_WINDOW_BORDERLESS, BK_VSYNC_MAILBOX), (BK_WINDOW_MAXIMIZED, BK_VSYNC_IMMEDIATE)] {
            assert_eq!(WindowOptions { window_mode: mode, vsync, ..o }.validate(), Ok(()));
        }
    }

    #[test]
    fn vsync_falls_back_to_fifo() {
        let all = [VsyncMode::Fifo, VsyncMode::Mailbox, VsyncMode::Immediate];
        for w in all {
            assert_eq!(pick_vsync(w, &all), w);
            assert_eq!(pick_vsync(w, &[VsyncMode::Fifo]), VsyncMode::Fifo);
            assert_eq!(pick_vsync(w, &[]), VsyncMode::Fifo);
        }
    }

    #[test]
    fn modes_convert_both_ways_and_refuse_other_numbers() {
        for m in [BK_WINDOW_WINDOWED, BK_WINDOW_BORDERLESS, BK_WINDOW_MAXIMIZED, BK_WINDOW_EXCLUSIVE] {
            assert_eq!(check_window_mode(m), Ok(()));
            assert_eq!(u32::from(WindowMode::try_from(m).unwrap()), m);
        }
        assert_eq!(check_window_mode(4).unwrap_err().message, WINDOW_MODE_ERROR);
        assert_eq!(WindowMode::try_from(4).unwrap_err().message, WINDOW_MODE_ERROR);
        for v in 0..3 {
            assert_eq!(u32::from(VsyncMode::try_from(v).unwrap()), v);
            assert_eq!(u32::from(CursorGrab::try_from(v).unwrap()), v);
        }
        for v in 0..2 {
            assert_eq!(u32::from(SurfaceMode::try_from(v).unwrap()), v);
        }
        assert_eq!(VsyncMode::try_from(3).unwrap_err().message, VSYNC_ERROR);
        assert_eq!(VsyncMode::try_from(u32::MAX).unwrap_err().message, VSYNC_ERROR);
        assert_eq!(SurfaceMode::try_from(2).unwrap_err().message, SURFACE_MODE_ERROR);
        assert_eq!([BK_GRAB_NONE, BK_GRAB_CONFINED, BK_GRAB_LOCKED], [0, 1, 2]);
        let e = CursorGrab::try_from(3).unwrap_err();
        assert_eq!((e.kind, e.message.as_str()), (crate::ErrorKind::Invalid, CURSOR_GRAB_ERROR));
    }

    #[test]
    fn video_modes_sort_the_same_whatever_order_they_come_in() {
        let m = |w, h, d, r| VideoMode { width: w, height: h, bit_depth: d, refresh_millihertz: r };
        let want = vec![
            m(2560, 1440, 32, 60000),
            m(1920, 1200, 32, 60000),
            m(1920, 1080, 32, 144000),
            m(1920, 1080, 32, 59940),
            m(1920, 1080, 24, 59940),
            m(1440, 1080, 32, 60000),
            m(640, 480, 32, 60000),
        ];
        let mut rev: Vec<_> = want.iter().rev().copied().collect();
        rev.extend(want.iter().copied()); // repeats too
        sort_video_modes(&mut rev);
        assert_eq!(rev, want);
        let mut one = vec![m(1, 1, 8, 0)];
        sort_video_modes(&mut one);
        assert_eq!(one, [m(1, 1, 8, 0)]);
    }
}

crate::error::area_error!(
    /// What went wrong in a window call (0.36: was a `String`): a [`kind`](crate::ErrorKind) and a message.
    /// Arguments and options out of range are [`Invalid`](crate::ErrorKind::Invalid); the window system refusing
    /// or failing (a cursor grab it cannot do included) is [`Display`](crate::ErrorKind::Display); a surface too
    /// large is [`Limit`](crate::ErrorKind::Limit). Used by `Display`, `GpuDisplay`, [`WindowOptions`] and
    /// [`cursor`](crate::cursor).
    ///
    /// ```
    /// use brightkiln::window_size::check_limits;
    /// use brightkiln::ErrorKind;
    /// let e = check_limits((320, 200), (300, 0)).unwrap_err();
    /// assert_eq!(e.kind, ErrorKind::Invalid);
    /// assert_eq!(e.to_string(), "the minimum size is larger than the maximum size");
    /// ```
    WindowError
);

impl WindowError {
    /// An error of kind [`Display`](crate::ErrorKind::Display).
    #[allow(dead_code)]
    pub(crate) fn display(message: impl Into<String>) -> WindowError {
        WindowError::new(crate::ErrorKind::Display, message)
    }
}
