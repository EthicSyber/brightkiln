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
pub fn check_limits(min: (u32, u32), max: (u32, u32)) -> Result<(), String> {
    if (max.0 != 0 && min.0 > max.0) || (max.1 != 0 && min.1 > max.1) {
        Err("the minimum size is larger than the maximum size".to_string())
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
        }
    }

    /// Check the options: a size of at least 1 x 1, a known surface mode, yes/no fields 0 or 1, and limits that do
    /// not cross (see [`check_limits`]).
    pub fn validate(&self) -> Result<(), String> {
        if self.width == 0 || self.height == 0 {
            return Err("the window size must be at least 1 x 1".to_string());
        }
        if self.surface != BK_SURFACE_FIXED && self.surface != BK_SURFACE_FOLLOW {
            return Err(SURFACE_MODE_ERROR.to_string());
        }
        if !matches!(self.high_dpi, 0 | 1) || !matches!(self.resizable, 0 | 1) {
            return Err("high_dpi and resizable must be 0 or 1".to_string());
        }
        check_limits((self.min_width, self.min_height), (self.max_width, self.max_height))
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
        ];
        for (opts, want) in bad {
            let e = opts.validate().unwrap_err();
            assert!(e.contains(want), "{opts:?}: {e}");
        }
        // A limit on one side only, or a minimum with no maximum, is fine.
        assert_eq!(WindowOptions { min_width: 500, max_height: 5, ..o }.validate(), Ok(()));
    }
}
