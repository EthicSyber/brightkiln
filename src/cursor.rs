//! Mouse cursor shapes.
//!
//! A window shows one of these shapes while the pointer is over it (`set_cursor` on a window), and a
//! [`Ui`](crate::ui::Ui) reports the shape its widgets want ([`Ui::cursor`](crate::ui::Ui::cursor)) so a program
//! can apply it each frame. The values are always built, so a UI can report a shape without the window feature.
//!
//! ```
//! use brightkiln::cursor::{check_cursor, cursor_name, BK_CURSOR_TEXT};
//!
//! assert_eq!(check_cursor(BK_CURSOR_TEXT), Ok(BK_CURSOR_TEXT));
//! assert_eq!(cursor_name(BK_CURSOR_TEXT), Some("text"));
//! assert!(check_cursor(99).is_err());
//! ```

/// The usual pointer (the default).
pub const BK_CURSOR_ARROW: u32 = 0;
/// An I-beam, for text that can be selected or edited.
pub const BK_CURSOR_TEXT: u32 = 1;
/// A pointing hand, for links and things to click.
pub const BK_CURSOR_HAND: u32 = 2;
/// A cross, for picking a point precisely.
pub const BK_CURSOR_CROSSHAIR: u32 = 3;
/// Busy: the program is working and cannot take input.
pub const BK_CURSOR_WAIT: u32 = 4;
/// Resize left and right (east-west).
pub const BK_CURSOR_RESIZE_EW: u32 = 5;
/// Resize up and down (north-south).
pub const BK_CURSOR_RESIZE_NS: u32 = 6;
/// Resize along the diagonal from top-left to bottom-right.
pub const BK_CURSOR_RESIZE_NWSE: u32 = 7;
/// Resize along the diagonal from top-right to bottom-left.
pub const BK_CURSOR_RESIZE_NESW: u32 = 8;
/// Move something in any direction.
pub const BK_CURSOR_MOVE: u32 = 9;
/// What is under the pointer cannot be used, or dropped here.
pub const BK_CURSOR_NOT_ALLOWED: u32 = 10;
/// An open hand: something can be grabbed and dragged (a view to pan).
pub const BK_CURSOR_GRAB: u32 = 11;
/// A closed hand: something is being dragged (a view being panned).
pub const BK_CURSOR_GRABBING: u32 = 12;
/// For a UI widget's cursor only: no shape of its own, so the widget kind's usual one applies.
pub const BK_CURSOR_AUTO: u32 = 255;

crate::window_size::mode_enum!(
    /// A mouse cursor shape: the `BK_CURSOR_*` numbers in C and Python (`u32::from` and `CursorShape::try_from`
    /// convert). [`BK_CURSOR_AUTO`] is not a shape: a UI widget with no cursor of its own has `None`.
    ///
    /// ```
    /// use brightkiln::cursor::{CursorShape, BK_CURSOR_HAND};
    /// assert_eq!(CursorShape::try_from(BK_CURSOR_HAND), Ok(CursorShape::Hand));
    /// assert_eq!(CursorShape::ResizeEw.name(), "resize_ew");
    /// assert!(CursorShape::try_from(13).is_err());
    /// ```
    CursorShape, CURSOR_ERROR, {
        /// The usual pointer (the default).
        #[default]
        Arrow = BK_CURSOR_ARROW,
        /// An I-beam, for text that can be selected or edited.
        Text = BK_CURSOR_TEXT,
        /// A pointing hand, for links and things to click.
        Hand = BK_CURSOR_HAND,
        /// A cross, for picking a point precisely.
        Crosshair = BK_CURSOR_CROSSHAIR,
        /// Busy: the program is working and cannot take input.
        Wait = BK_CURSOR_WAIT,
        /// Resize left and right.
        ResizeEw = BK_CURSOR_RESIZE_EW,
        /// Resize up and down.
        ResizeNs = BK_CURSOR_RESIZE_NS,
        /// Resize along the diagonal from top-left to bottom-right.
        ResizeNwse = BK_CURSOR_RESIZE_NWSE,
        /// Resize along the diagonal from top-right to bottom-left.
        ResizeNesw = BK_CURSOR_RESIZE_NESW,
        /// Move something in any direction.
        Move = BK_CURSOR_MOVE,
        /// What is under the pointer cannot be used, or dropped here.
        NotAllowed = BK_CURSOR_NOT_ALLOWED,
        /// An open hand: something can be grabbed and dragged.
        Grab = BK_CURSOR_GRAB,
        /// A closed hand: something is being dragged.
        Grabbing = BK_CURSOR_GRABBING,
    }
);

impl CursorShape {
    /// The shape's name in lower case (`"resize_ew"`), as [`cursor_name`] gives it.
    pub fn name(self) -> &'static str {
        NAMES[self as usize]
    }
}

/// The number of cursor shapes (`BK_CURSOR_ARROW` to `BK_CURSOR_GRABBING`).
pub(crate) const CURSOR_COUNT: u32 = 13;

/// The error for a value that is not a cursor shape.
pub const CURSOR_ERROR: &str = "the cursor shape must be a BK_CURSOR_* value (0 to 12)";

const NAMES: [&str; CURSOR_COUNT as usize] = [
    "arrow",
    "text",
    "hand",
    "crosshair",
    "wait",
    "resize_ew",
    "resize_ns",
    "resize_nwse",
    "resize_nesw",
    "move",
    "not_allowed",
    "grab",
    "grabbing",
];

/// `shape` if it is a cursor shape, else [`CURSOR_ERROR`].
pub fn check_cursor(shape: u32) -> Result<u32, crate::window_size::WindowError> {
    if shape < CURSOR_COUNT {
        Ok(shape)
    } else {
        Err(CURSOR_ERROR.into())
    }
}

/// A shape's name in lower case (`"resize_ew"`), or `None` if it is not a shape.
pub fn cursor_name(shape: u32) -> Option<&'static str> {
    NAMES.get(shape as usize).copied()
}

/// The resize shape for a rectangle's edge or corner, as a set of edges (left 1, top 2, right 4, bottom 8).
pub(crate) fn resize_cursor(edges: u8) -> u32 {
    let (h, v) = (edges & 5, edges & 10);
    match (h, v) {
        (0, 0) => BK_CURSOR_ARROW,
        (_, 0) => BK_CURSOR_RESIZE_EW,
        (0, _) => BK_CURSOR_RESIZE_NS,
        _ if (edges & 1 != 0) == (edges & 2 != 0) => BK_CURSOR_RESIZE_NWSE,
        _ => BK_CURSOR_RESIZE_NESW,
    }
}

/// The window system's icon for a shape (the arrow for a value that is not one).
#[cfg(feature = "window")]
pub(crate) fn to_icon(shape: u32) -> winit::window::CursorIcon {
    use winit::window::CursorIcon as I;
    match shape {
        BK_CURSOR_TEXT => I::Text,
        BK_CURSOR_HAND => I::Pointer,
        BK_CURSOR_CROSSHAIR => I::Crosshair,
        BK_CURSOR_WAIT => I::Wait,
        BK_CURSOR_RESIZE_EW => I::EwResize,
        BK_CURSOR_RESIZE_NS => I::NsResize,
        BK_CURSOR_RESIZE_NWSE => I::NwseResize,
        BK_CURSOR_RESIZE_NESW => I::NeswResize,
        BK_CURSOR_MOVE => I::Move,
        BK_CURSOR_NOT_ALLOWED => I::NotAllowed,
        BK_CURSOR_GRAB => I::Grab,
        BK_CURSOR_GRABBING => I::Grabbing,
        _ => I::Default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_check_and_name() {
        for s in 0..CURSOR_COUNT {
            assert_eq!(check_cursor(s), Ok(s));
            assert!(cursor_name(s).is_some());
        }
        for s in [CURSOR_COUNT, BK_CURSOR_AUTO, u32::MAX] {
            assert_eq!(check_cursor(s), Err(crate::WindowError::invalid(CURSOR_ERROR)));
            assert_eq!(cursor_name(s), None);
        }
        assert_eq!(cursor_name(BK_CURSOR_GRABBING), Some("grabbing"));
    }

    #[test]
    fn resize_edges() {
        assert_eq!(resize_cursor(0), BK_CURSOR_ARROW);
        assert_eq!(resize_cursor(1), BK_CURSOR_RESIZE_EW);
        assert_eq!(resize_cursor(4), BK_CURSOR_RESIZE_EW);
        assert_eq!(resize_cursor(2), BK_CURSOR_RESIZE_NS);
        assert_eq!(resize_cursor(8), BK_CURSOR_RESIZE_NS);
        assert_eq!(resize_cursor(1 | 2), BK_CURSOR_RESIZE_NWSE);
        assert_eq!(resize_cursor(4 | 8), BK_CURSOR_RESIZE_NWSE);
        assert_eq!(resize_cursor(4 | 2), BK_CURSOR_RESIZE_NESW);
        assert_eq!(resize_cursor(1 | 8), BK_CURSOR_RESIZE_NESW);
    }

    #[cfg(feature = "window")]
    #[test]
    fn icons_differ() {
        let icons: Vec<_> = (0..CURSOR_COUNT).map(to_icon).collect();
        for (i, a) in icons.iter().enumerate() {
            for b in &icons[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert_eq!(to_icon(BK_CURSOR_AUTO), winit::window::CursorIcon::Default);
    }
}
