//! Sizes, regions and anchors that steps resolve against each image's own size.

use crate::imaging::ImagingError;
use crate::surface::Rect;

/// A target size for [`Step::Resize`](super::Step::Resize), resolved against each image's size by
/// [`Size::resolve`].
///
/// Derived sides are computed in `f64` and rounded half away from zero, and are at least 1.
///
/// ```
/// use brightkiln::imaging::batch::Size;
/// assert_eq!(Size::LongEdge(1600).resolve(6000, 4000).unwrap(), (1600, 1067));
/// assert_eq!(Size::LongEdge(1600).resolve(4000, 6000).unwrap(), (1067, 1600));
/// assert_eq!(Size::Fit(100, 100).resolve(300, 150).unwrap(), (100, 50));
/// assert_eq!(Size::Fill(100, 100).resolve(300, 150).unwrap(), (200, 100));
/// assert_eq!(Size::Scale(0.5).resolve(3, 3).unwrap(), (2, 2));
/// assert!(Size::Scale(-1.0).resolve(3, 3).is_err());
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    /// Exactly this width and height (the aspect may change).
    Exact(u32, u32),
    /// This width, the height keeping the aspect.
    Width(u32),
    /// This height, the width keeping the aspect.
    Height(u32),
    /// As large as fits inside the box, keeping the aspect: the side that meets the box is exact.
    Fit(u32, u32),
    /// As small as covers the box, keeping the aspect: the side that meets the box is exact.
    Fill(u32, u32),
    /// The longer side this long (the width when the image is square), keeping the aspect.
    LongEdge(u32),
    /// The shorter side this long (the width when the image is square), keeping the aspect.
    ShortEdge(u32),
    /// Both sides times this factor (finite and above 0).
    Scale(f64),
}

/// `v` rounded half away from zero, at least 1, as a `u32`.
fn side(v: f64) -> Result<u32, ImagingError> {
    let r = v.round();
    if !r.is_finite() || r > u32::MAX as f64 {
        return Err(ImagingError::limit("the resized image is too large"));
    }
    Ok((r as u32).max(1))
}

/// `other * num / den` as a side.
fn scaled(other: u32, num: u32, den: u32) -> Result<u32, ImagingError> {
    side(other as f64 * num as f64 / den as f64)
}

impl Size {
    /// The size an image of `w` x `h` pixels is resized to.
    pub fn resolve(&self, w: u32, h: u32) -> Result<(u32, u32), ImagingError> {
        let zero = |a: u32, b: u32| {
            if a == 0 || b == 0 {
                Err(ImagingError::invalid("a target size is at least 1 x 1"))
            } else {
                Ok(())
            }
        };
        if w == 0 || h == 0 {
            return Err(ImagingError::invalid("an empty image has no size to keep"));
        }
        match *self {
            Size::Exact(a, b) => {
                zero(a, b)?;
                Ok((a, b))
            }
            Size::Width(a) => {
                zero(a, 1)?;
                Ok((a, scaled(h, a, w)?))
            }
            Size::Height(b) => {
                zero(1, b)?;
                Ok((scaled(w, b, h)?, b))
            }
            Size::Fit(a, b) | Size::Fill(a, b) => {
                zero(a, b)?;
                // a / w <= b / h: the width meets the box first
                let width_first = a as u64 * h as u64 <= b as u64 * w as u64;
                let by_width = matches!(self, Size::Fit(..)) == width_first;
                if by_width {
                    Ok((a, scaled(h, a, w)?))
                } else {
                    Ok((scaled(w, b, h)?, b))
                }
            }
            Size::LongEdge(n) => Size::by_edge(n, w >= h, w, h),
            Size::ShortEdge(n) => Size::by_edge(n, w <= h, w, h),
            Size::Scale(s) => {
                if !(s.is_finite() && s > 0.0) {
                    return Err(ImagingError::invalid("a scale factor is finite and above 0"));
                }
                Ok((side(w as f64 * s)?, side(h as f64 * s)?))
            }
        }
    }

    fn by_edge(n: u32, width: bool, w: u32, h: u32) -> Result<(u32, u32), ImagingError> {
        if width {
            Size::Width(n).resolve(w, h)
        } else {
            Size::Height(n).resolve(w, h)
        }
    }
}

/// Where a smaller rectangle sits inside a larger one (or a larger one over a smaller one).
///
/// ```
/// use brightkiln::imaging::batch::Anchor;
/// assert_eq!(Anchor::Centre.place((10, 10), (4, 3)), (3, 3));
/// assert_eq!(Anchor::BottomRight.place((10, 10), (4, 3)), (6, 7));
/// assert_eq!(Anchor::Centre.place((4, 4), (7, 7)), (-2, -2)); // rounded down
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Anchor {
    /// The top-left corner.
    TopLeft,
    /// The middle of the top edge.
    Top,
    /// The top-right corner.
    TopRight,
    /// The middle of the left edge.
    Left,
    /// The middle (the default).
    #[default]
    Centre,
    /// The middle of the right edge.
    Right,
    /// The bottom-left corner.
    BottomLeft,
    /// The middle of the bottom edge.
    Bottom,
    /// The bottom-right corner.
    BottomRight,
}

impl Anchor {
    /// Horizontal and vertical parts: 0 start, 1 middle, 2 end.
    pub(crate) fn parts(self) -> (u8, u8) {
        match self {
            Anchor::TopLeft => (0, 0),
            Anchor::Top => (1, 0),
            Anchor::TopRight => (2, 0),
            Anchor::Left => (0, 1),
            Anchor::Centre => (1, 1),
            Anchor::Right => (2, 1),
            Anchor::BottomLeft => (0, 2),
            Anchor::Bottom => (1, 2),
            Anchor::BottomRight => (2, 2),
        }
    }

    /// The top-left corner of an `inner` (width, height) rectangle anchored in an `outer` one: start 0, end
    /// `outer - inner`, middle half of that rounded down (towards minus infinity); clamped to the `i32` range.
    pub fn place(self, outer: (u32, u32), inner: (u32, u32)) -> (i32, i32) {
        let one = |part: u8, o: u32, i: u32| -> i32 {
            let d = o as i64 - i as i64;
            let v = match part {
                0 => 0,
                1 => d.div_euclid(2),
                _ => d,
            };
            v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
        };
        let (h, v) = self.parts();
        (one(h, outer.0, inner.0), one(v, outer.1, inner.1))
    }
}

/// The part of an image [`Step::Crop`](super::Step::Crop) keeps, resolved against each image's size by
/// [`Region::resolve`].
///
/// ```
/// use brightkiln::imaging::batch::{Anchor, Region};
/// use brightkiln::Rect;
/// let r = Region::Aspect { w: 1, h: 1, anchor: Anchor::Centre }.resolve(300, 200).unwrap();
/// assert_eq!(r, Rect { x: 50, y: 0, w: 200, h: 200 });
/// let r = Region::Fraction([0.25, 0.0, 0.5, 1.0]).resolve(300, 200).unwrap();
/// assert_eq!(r, Rect { x: 75, y: 0, w: 150, h: 200 });
/// let r = Region::Rect(Rect { x: -10, y: 150, w: 50, h: 100 }).resolve(300, 200).unwrap();
/// assert_eq!(r, Rect { x: 0, y: 150, w: 40, h: 50 }); // cut to the image
/// assert!(Region::Rect(Rect { x: 400, y: 0, w: 10, h: 10 }).resolve(300, 200).is_err());
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Region {
    /// A rectangle in pixels, cut to the image; an error when nothing of it is inside.
    Rect(Rect),
    /// `[x, y, w, h]` as fractions of the image's width and height: the edges `x·W`, `(x + w)·W` (likewise for
    /// y) are rounded half away from zero and cut to the image; an error when nothing is left or a value is not
    /// finite.
    Fraction([f64; 4]),
    /// The largest rectangle of aspect `w : h` inside the image, placed by `anchor`; its derived side is rounded
    /// half away from zero (at least 1, at most the image's).
    Aspect {
        /// The aspect's width part (at least 1).
        w: u32,
        /// The aspect's height part (at least 1).
        h: u32,
        /// Where the rectangle sits.
        anchor: Anchor,
    },
}

impl Region {
    /// The rectangle of a `w` x `h` image this region keeps (inside the image, at least 1 x 1).
    pub fn resolve(&self, w: u32, h: u32) -> Result<Rect, ImagingError> {
        let empty = || ImagingError::invalid("the crop region holds no part of the image");
        let cut = |x0: i64, y0: i64, x1: i64, y1: i64| -> Result<Rect, ImagingError> {
            let (x0, y0) = (x0.clamp(0, w as i64), y0.clamp(0, h as i64));
            let (x1, y1) = (x1.clamp(0, w as i64), y1.clamp(0, h as i64));
            if x1 <= x0 || y1 <= y0 {
                return Err(empty());
            }
            Ok(Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 })
        };
        if w == 0 || h == 0 || w > i32::MAX as u32 || h > i32::MAX as u32 {
            return Err(empty());
        }
        match *self {
            Region::Rect(r) => {
                if r.w <= 0 || r.h <= 0 {
                    return Err(empty());
                }
                cut(r.x as i64, r.y as i64, r.x as i64 + r.w as i64, r.y as i64 + r.h as i64)
            }
            Region::Fraction([x, y, fw, fh]) => {
                if ![x, y, fw, fh].iter().all(|v| v.is_finite()) {
                    return Err(ImagingError::invalid("crop fractions are finite"));
                }
                let e = |v: f64, n: u32| (v * n as f64).round().clamp(-1.0, n as f64 + 1.0) as i64;
                cut(e(x, w), e(y, h), e(x + fw, w), e(y + fh, h))
            }
            Region::Aspect { w: aw, h: ah, anchor } => {
                if aw == 0 || ah == 0 {
                    return Err(ImagingError::invalid("an aspect's parts are at least 1"));
                }
                // wider than the aspect: keep the height
                let (cw, ch) = if w as u64 * ah as u64 >= h as u64 * aw as u64 {
                    (scaled(h, aw, ah)?.min(w), h)
                } else {
                    (w, scaled(w, ah, aw)?.min(h))
                };
                let (x, y) = anchor.place((w, h), (cw, ch));
                Ok(Rect { x, y, w: cw as i32, h: ch as i32 })
            }
        }
    }
}
