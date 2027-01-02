//! Lines of one height through the values of a grid.

use super::super::array::room;
use super::super::{Array, NumError, Real};

/// A line along which values are the same, from [`contours`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Contour {
    /// The points that it goes through. Larger values are to its left (with y going up), so hills are gone around counterclockwise, and hollows clockwise.
    pub points: Vec<[f64; 2]>,
    /// It goes on from its last point to its first. Lines that are not closed begin and end at the edge of the grid, or where values are missing.
    pub closed: bool,
}

/// The lines along which the values of a grid would be `level`, with straight lines between its points: heights on a map, pressure on a weather map, or the edge of something in measurements.
///
/// `values` has a row for each of `y` and a column for each of `x`, which both have to grow. Around values that are not finite there are no lines. Open lines come first, then closed ones.
///
/// ```
/// use brightkiln::num::{geometry::contours, Array};
/// let hill = Array::from(vec![0.0, 0.0, 0.0, 0.0, 4.0, 0.0, 0.0, 0.0, 0.0]).reshape(&[3, 3])?;
/// let around = contours(&hill, &[0.0, 1.0, 2.0], &[0.0, 1.0, 2.0], 2.0)?;
/// assert_eq!(around[0].points, [[0.5, 1.0], [1.0, 0.5], [1.5, 1.0], [1.0, 1.5]]);
/// assert!(around.len() == 1 && around[0].closed);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
///
/// [`Series::contours`](crate::num::chart::Series::contours) shows them in a chart.
pub fn contours<T: Real>(values: &Array<T>, x: &[f64], y: &[f64], level: f64) -> Result<Vec<Contour>, NumError> {
    let (h, w) = (y.len(), x.len());
    if *values.shape() != [h, w] {
        return Err(NumError::invalid(format!("values of shape {:?} at {h} rows and {w} columns", values.shape())));
    }
    for (what, v) in [("columns", x), ("rows", y)] {
        if v.iter().any(|x| !x.is_finite()) || v.windows(2).any(|p| p[0] >= p[1]) {
            return Err(NumError::invalid(format!("the places of the {what} have to be finite and grow")));
        }
    }
    if !level.is_finite() {
        return Err(NumError::invalid(format!("a contour at {level}")));
    }
    let mut v = room(values.len())?;
    v.extend(values.iter().map(T::to_f64));
    lines(&v, x, y, level)
}

/// [`contours`] of values that fit `x` and `y`, which grow.
fn lines(v: &[f64], x: &[f64], y: &[f64], level: f64) -> Result<Vec<Contour>, NumError> {
    let (h, w) = (y.len(), x.len());
    // each edge between two points of the grid has a number: those along x first, then those along y; a line goes over an edge in one direction only
    let along = h * w;
    let mut ways: Vec<(usize, usize)> = Vec::new();
    for i in 1..h {
        for j in 1..w {
            let (a, b) = ((i - 1) * w + j - 1, i * w + j - 1);
            let corners = [v[a], v[a + 1], v[b + 1], v[b]];
            let up = corners.map(|v| v >= level);
            if up == [up[0]; 4] || corners.iter().any(|v| !v.is_finite()) {
                continue;
            }
            // the edges around the cell, each from a corner to the next
            let edges = [a, along + a + 1, b, along + a];
            // where hills touch hollows across the cell: what is in the middle?
            let middle = corners.iter().map(|v| v * 0.25).sum::<f64>() >= level;
            for k in 0..4 {
                if up[k] && !up[(k + 1) % 4] {
                    // on to where it is high again, or back to where it was not yet
                    let mut ends = (1..4).map(|d| if middle { (k + d) % 4 } else { (k + 4 - d) % 4 });
                    if let Some(e) = ends.find(|e| !up[*e] && up[(e + 1) % 4]) {
                        ways.try_reserve(1)
                            .map_err(|_| NumError::new(crate::ErrorKind::Limit, "no memory for the contours"))?;
                        ways.push((edges[k], edges[e]));
                    }
                }
            }
        }
    }
    ways.sort_unstable();
    let mut ends: Vec<usize> = room(ways.len())?;
    ends.extend(ways.iter().map(|w| w.1));
    ends.sort_unstable();
    let point = |e: usize| {
        let a = e % along;
        let (i, j) = (a / w, a % w);
        let b = if e < along { a + 1 } else { a + w };
        let t = ((level * 0.5 - v[a] * 0.5) / (v[b] * 0.5 - v[a] * 0.5)).clamp(0.0, 1.0);
        let between = |p: f64, q: f64| (p * (1.0 - t) + q * t).clamp(p, q);
        if e < along {
            [between(x[j], x[j + 1]), y[i]]
        } else {
            [x[j], between(y[i], y[i + 1])]
        }
    };
    let mut done = room(ways.len())?;
    done.resize(ways.len(), false);
    let mut all = Vec::new();
    // first from where nothing leads to
    for open in [true, false] {
        for first in 0..ways.len() {
            if done[first] || (open && ends.binary_search(&ways[first].0).is_ok()) {
                continue;
            }
            let mut points = vec![point(ways[first].0)];
            let mut at = Some(first);
            while let Some(i) = at.filter(|i| !done[*i]) {
                done[i] = true;
                points.push(point(ways[i].1));
                at = ways.binary_search_by_key(&ways[i].1, |w| w.0).ok();
            }
            // (a line through a point of the grid meets it on several edges)
            points.dedup();
            if !open && points.len() > 1 && points.first() == points.last() {
                points.pop();
            }
            if points.len() > 1 {
                all.push(Contour { points, closed: !open });
            }
        }
    }
    Ok(all)
}
