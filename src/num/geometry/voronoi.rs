//! The cells of points on a plane: what is nearer to each than to any other.

use super::super::array::room;
use super::super::dd::scalb;
use super::super::linalg::exponent;
use super::super::NumError;
use super::triangulate;

/// The cell of each point in a rectangle from `low` to `high`: the part of it that is nearer to the point than to any other one (Voronoi's cells). Mosaics, maps of the nearest station, and how much of a field
/// each measurement stands for.
///
/// A cell is a polygon, counterclockwise (with y going up), and the cells together fill the rectangle. A point whose cell lies all outside has an empty one, and so has one at the place of an earlier one.
///
/// ```
/// use brightkiln::num::geometry::voronoi;
/// let cells = voronoi(&[[1.0, 1.0], [3.0, 1.0]], [0.0, 0.0], [4.0, 2.0])?;
/// assert_eq!(cells[0], [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
///
/// Which cells touch is in the edges of [`triangulate`].
pub fn voronoi(points: &[[f64; 2]], low: [f64; 2], high: [f64; 2]) -> Result<Vec<Vec<[f64; 2]>>, NumError> {
    if !(0..2).all(|i| low[i] < high[i] && low[i].is_finite() && high[i].is_finite()) {
        return Err(NumError::invalid(format!("cells from {low:?} to {high:?}")));
    }
    let mut edges = triangulate(points)?.edges()?;
    if edges.is_empty() {
        // all on a line: each has the one before and the one after
        let mut order: Vec<usize> = room(points.len())?;
        order.extend(0..points.len());
        let by = |i: &usize| points[*i].map(|x| x + 0.0);
        order.sort_by(|i, j| by(i)[0].total_cmp(&by(j)[0]).then(by(i)[1].total_cmp(&by(j)[1])));
        order.dedup_by(|j, i| points[*j] == points[*i]);
        edges.extend(order.windows(2).map(|w| [w[0], w[1]]));
    }
    let mut beside: Vec<Vec<usize>> = room(points.len())?;
    beside.resize(points.len(), Vec::new());
    for [a, b] in edges {
        beside[a].push(b);
        beside[b].push(a);
    }
    // (all numbers brought near 1, so that squares neither overflow nor vanish)
    let most = points.iter().flatten().chain(&low).chain(&high).fold(0.0f64, |m, x| m.max(x.abs()));
    let scale = -exponent(most) - 1;
    let small = |p: [f64; 2]| p.map(|x| scalb(x, scale));
    let (l, h) = (small(low), small(high));
    // (if all are at one place, the first has everything)
    let alone = beside.iter().all(Vec::is_empty);
    let mut all = room(points.len())?;
    for (i, near) in beside.iter().enumerate() {
        if near.is_empty() && !(alone && i == 0) {
            all.push(Vec::new());
            continue;
        }
        let p = small(points[i]);
        // the rectangle as seen from the point, cut by the line in the middle to each of its neighbours
        let mut cell = vec![
            [l[0] - p[0], l[1] - p[1]],
            [h[0] - p[0], l[1] - p[1]],
            [h[0] - p[0], h[1] - p[1]],
            [l[0] - p[0], h[1] - p[1]],
        ];
        for j in near {
            let q = small(points[*j]);
            let d = [q[0] - p[0], q[1] - p[1]];
            cut(&mut cell, d, (d[0] * d[0] + d[1] * d[1]) * 0.5);
        }
        all.push(
            cell.iter()
                .map(|c| [0, 1].map(|k| scalb((c[k] + p[k]).clamp(l[k], h[k]), -scale).clamp(low[k], high[k])))
                .collect(),
        );
    }
    Ok(all)
}

/// What of a polygon is not farther than `most` along `d`.
fn cut(cell: &mut Vec<[f64; 2]>, d: [f64; 2], most: f64) {
    let over = |p: [f64; 2]| p[0] * d[0] + p[1] * d[1] - most;
    if cell.iter().all(|p| over(*p) <= 0.0) {
        return;
    }
    let mut left: Vec<[f64; 2]> = Vec::with_capacity(cell.len() + 1);
    for (i, &p) in cell.iter().enumerate() {
        let q = cell[(i + 1) % cell.len()];
        let (a, b) = (over(p), over(q));
        if a <= 0.0 {
            left.push(p);
        }
        if (a < 0.0 && b > 0.0) || (a > 0.0 && b < 0.0) {
            let t = a / (a - b);
            left.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
        }
    }
    left.dedup();
    if left.len() < 3 {
        left.clear();
    }
    *cell = left;
}
