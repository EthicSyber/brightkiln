//! Points on a plane and in space (since 0.40).
//!
//! | | |
//! |---|---|
//! | which way three points turn, on which side of a plane a point is, whether it is in a circle | [`turn`], [`side`], [`in_circle`], without a mistake |
//! | the outline of points, as a rubber band around them | [`hull`], and in space [`hull_3`] |
//! | the points nearest to a place, all within a distance, all pairs that are close | [`Neighbours`] |
//! | points joined to triangles, also with edges that have to be there | [`triangulate`], [`triangulate_with`] |
//! | the inside of any outline, with holes, in triangles | [`triangulate_outlines`] |
//! | shapes joined, subtracted and overlapped, and outlines that cross untangled | [`combine`], [`untangle`] |
//! | shapes made larger or smaller by a distance | [`grow`] |
//! | the area of a shape, and whether a place is in it | [`area`], [`inside`] |
//! | which part of a plane is nearest to which point | [`voronoi`] |
//! | lines along which the values of a grid are the same | [`contours`] |
//! | random points that keep their distance from each other | [`scatter`] |
//!
//! ```
//! use brightkiln::num::{geometry, random::Generator};
//!
//! // trees for a forest, none nearer than 3 to another, and the ones around its edge
//! let trees = geometry::scatter(&mut Generator::new(7), [0.0, 0.0], [100.0, 60.0], 3.0)?;
//! let edge = geometry::hull(&trees)?;
//! let near = geometry::Neighbours::new(&trees)?;
//! assert!(near.pairs(2.999)?.is_empty() && edge.len() > 6);
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```
//!
//! Surfaces through values at points are in [`interpolate`](super::interpolate::Surface).
//!
//! Points are arrays of two or three `f64`s, and results name points by their places in the list. The results are the same bits on every system.

mod boxes;
mod contour;
mod exact;
mod hull;
pub(crate) mod near;
mod outline;
mod scatter;
mod triangulate;
mod voronoi;

pub use contour::{contours, Contour};
pub use exact::{in_circle, side, turn};
pub use hull::{hull, hull_3, Hull3};
pub use near::{Near, Neighbours};
pub use outline::{area, combine, grow, inside, untangle, Combine, Corners, Fill};
pub use scatter::scatter;
pub use triangulate::{triangulate, triangulate_outlines, triangulate_with, Triangulation};
pub use voronoi::voronoi;

use super::NumError;

fn finite<const N: usize>(points: &[[f64; N]]) -> Result<(), NumError> {
    match points.iter().position(|p| p.iter().any(|x| !x.is_finite())) {
        Some(i) => Err(NumError::invalid(format!("point {i} is {:?}", points[i]))),
        None => Ok(()),
    }
}
