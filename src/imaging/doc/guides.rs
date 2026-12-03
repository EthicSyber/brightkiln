//! Guides kept in the document (0.34 5a1): lines across the canvas at a position, saved with it, changed as history
//! steps, moved with the canvas by crops, canvas sizes, image sizes and quarter turns, and drawn by every
//! [`View`](super::View) of the document.

use super::geom::orientation_map;
use super::Document;
use crate::imaging::{ImagingError, Orientation};

/// A guide: a line across the canvas at a position in canvas pixels (fractions allowed; the tools place guides on
/// whole pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Guide {
    /// A vertical line at canvas x.
    Vertical(f64),
    /// A horizontal line at canvas y.
    Horizontal(f64),
}

impl Guide {
    /// The guide's position (x for a vertical guide, y for a horizontal one).
    pub fn position(&self) -> f64 {
        match *self {
            Guide::Vertical(v) | Guide::Horizontal(v) => v,
        }
    }

    /// Whether the guide is vertical.
    pub fn is_vertical(&self) -> bool {
        matches!(self, Guide::Vertical(_))
    }

    /// The same kind of guide at another position.
    pub fn at(&self, v: f64) -> Guide {
        match self {
            Guide::Vertical(_) => Guide::Vertical(v),
            Guide::Horizontal(_) => Guide::Horizontal(v),
        }
    }
}

/// The most guides a document holds.
pub const MAX_GUIDES: usize = 4096;

/// How far from the canvas's origin a guide may be, in canvas pixels, either way.
pub const GUIDE_REACH: f64 = 1e9;

/// Checks a list of guides: at most [`MAX_GUIDES`], each finite and within [`GUIDE_REACH`] of the origin.
pub(crate) fn check_guides(g: &[Guide]) -> Result<(), ImagingError> {
    if g.len() > MAX_GUIDES {
        return Err(ImagingError::limit(format!("a document holds at most {MAX_GUIDES} guides")));
    }
    if !g.iter().all(|g| g.position().abs() <= GUIDE_REACH) {
        return Err(ImagingError::invalid("a guide's position is a finite number within 1e9 of the canvas's origin"));
    }
    Ok(())
}

/// Whether [`check_guides`] passes.
pub(crate) fn guides_ok(g: &[Guide]) -> bool {
    check_guides(g).is_ok()
}

/// Guides mapped by `f` (a position to a guide), those the map takes out of reach dropped.
fn mapped(g: &[Guide], f: impl Fn(&Guide) -> Guide) -> Vec<Guide> {
    g.iter().map(f).filter(|g| g.position().abs() <= GUIDE_REACH).collect()
}

impl Document {
    /// The guides, in the order they were given.
    pub fn guides(&self) -> &[Guide] {
        &self.guides
    }

    /// Replaces the guides (a [`History`](super::History) records it with
    /// [`History::set_guides`](super::History::set_guides)). Fails for more than [`MAX_GUIDES`] or a position that
    /// is not finite or farther than [`GUIDE_REACH`] from the origin. Guides change no pixel and mark no tile.
    pub fn set_guides(&mut self, guides: Vec<Guide>) -> Result<(), ImagingError> {
        check_guides(&guides)?;
        self.guides = guides;
        Ok(())
    }

    /// The guides moved with the canvas by `(dx, dy)` (a crop or canvas size).
    pub(super) fn guides_shifted(&mut self, dx: i64, dy: i64) {
        self.guides = mapped(&self.guides, |g| match *g {
            Guide::Vertical(x) => Guide::Vertical(x + dx as f64),
            Guide::Horizontal(y) => Guide::Horizontal(y + dy as f64),
        });
    }

    /// The guides scaled with the canvas from `w0` x `h0` to `w` x `h` (an image size).
    pub(super) fn guides_scaled(&mut self, (w0, h0): (u32, u32), (w, h): (u32, u32)) {
        let (sx, sy) = (w as f64 / w0 as f64, h as f64 / h0 as f64);
        self.guides = mapped(&self.guides, |g| match *g {
            Guide::Vertical(x) => Guide::Vertical(x * sx),
            Guide::Horizontal(y) => Guide::Horizontal(y * sy),
        });
    }

    /// The guides turned and mirrored with a `w` x `h` canvas as `o` says (a vertical guide becomes horizontal when
    /// the size swaps).
    pub(super) fn guides_oriented(&mut self, o: Orientation, (w, h): (u32, u32)) {
        let m = orientation_map(o, w as f64, h as f64);
        let swaps = o.swaps_size();
        self.guides = mapped(&self.guides, |g| match *g {
            Guide::Vertical(x) => {
                let (u, v) = m.apply(x, 0.0);
                if swaps {
                    Guide::Horizontal(v)
                } else {
                    Guide::Vertical(u)
                }
            }
            Guide::Horizontal(y) => {
                let (u, v) = m.apply(0.0, y);
                if swaps {
                    Guide::Vertical(u)
                } else {
                    Guide::Horizontal(v)
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::Depth;

    #[test]
    fn limits() {
        let mut d = Document::new(4, 4, Depth::U8).unwrap();
        assert!(d.set_guides(vec![Guide::Vertical(f64::NAN)]).is_err());
        assert!(d.set_guides(vec![Guide::Horizontal(2e9)]).is_err());
        assert!(d.set_guides(vec![Guide::Vertical(1.0); MAX_GUIDES + 1]).is_err());
        d.set_guides(vec![Guide::Vertical(-1e9), Guide::Horizontal(1.5)]).unwrap();
        assert_eq!(d.guides(), &[Guide::Vertical(-1e9), Guide::Horizontal(1.5)]);
    }

    #[test]
    fn quarter_turns() {
        let mut d = Document::new(10, 4, Depth::U8).unwrap();
        d.set_guides(vec![Guide::Vertical(3.0), Guide::Horizontal(1.0)]).unwrap();
        // clockwise: x' = h - y, y' = x
        d.guides_oriented(Orientation::Rotate90, (10, 4));
        assert_eq!(d.guides(), &[Guide::Horizontal(3.0), Guide::Vertical(3.0)]);
        let mut e = Document::new(10, 4, Depth::U8).unwrap();
        e.set_guides(vec![Guide::Vertical(3.0), Guide::Horizontal(1.0)]).unwrap();
        e.guides_oriented(Orientation::MirrorHorizontal, (10, 4));
        assert_eq!(e.guides(), &[Guide::Vertical(7.0), Guide::Horizontal(1.0)]);
    }
}
