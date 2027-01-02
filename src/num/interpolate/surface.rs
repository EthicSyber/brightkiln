//! Surfaces through values at scattered points: flat triangles, or smooth ones (Clough and Tocher's) whose slopes bend as little as they can (Nielson's).

use super::super::array::room;
use super::super::dd::scalb;
use super::super::geometry::{triangulate, Triangulation};
use super::super::linalg::exponent;
use super::super::{Array, NumError};

/// A surface through values at any points of a plane, such as heights that were measured here and there, temperatures of weather stations, or a few expensive results.
///
/// ```
/// use brightkiln::num::interpolate::Surface;
/// // heights at five places
/// let places = [[0.0, 0.0], [10.0, 0.0], [0.0, 10.0], [10.0, 10.0], [4.0, 5.0]];
/// let ground = Surface::smooth(&places, &[1.0, 2.0, 2.0, 3.0, 4.0])?;
/// assert_eq!(ground.at([4.0, 5.0]), Some(4.0));
/// assert!(ground.at([7.0, 5.0]).is_some_and(|h| h > 2.0 && h < 4.0));
/// assert_eq!(ground.at([11.0, 5.0]), None); // beyond the places, nobody knows
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
///
/// Where several values are given for one place, the first counts.
#[derive(Clone, Debug)]
pub struct Surface {
    net: Triangulation,
    values: Vec<f64>,
    /// The points times a power of two, so that the largest number is near 1.
    small: Vec<[f64; 2]>,
    /// How much it goes up along x and along y at each point, in the units of `small`. Empty if it is flat.
    slopes: Vec<[f64; 2]>,
}

/// More rounds than the slopes ever need: each makes their error at least some times smaller.
const ROUNDS: usize = 200;

impl Surface {
    /// Flat triangles between the points. It never goes beyond the values around it, but has edges.
    pub fn flat(points: &[[f64; 2]], values: &[f64]) -> Result<Surface, NumError> {
        if points.len() != values.len() {
            return Err(NumError::invalid(format!("{} points with {} values", points.len(), values.len())));
        }
        if let Some(i) = values.iter().position(|v| !v.is_finite()) {
            return Err(NumError::invalid(format!("value {i} is {}", values[i])));
        }
        let net = triangulate(points)?;
        if net.triangles.is_empty() {
            return Err(NumError::invalid("a surface needs three points that are not on a line"));
        }
        let most = points.iter().flatten().fold(0.0f64, |m, x| m.max(x.abs()));
        let scale = -exponent(most);
        let (mut small, mut own) = (room(points.len())?, room(values.len())?);
        small.extend(points.iter().map(|p| p.map(|x| scalb(x, scale))));
        own.extend_from_slice(values);
        Ok(Surface { net, values: own, small, slopes: Vec::new() })
    }

    /// A smooth surface, without edges, that bends as little as it can. It can go a little beyond the values around it. Planes come out as planes.
    pub fn smooth(points: &[[f64; 2]], values: &[f64]) -> Result<Surface, NumError> {
        let mut s = Surface::flat(points, values)?;
        // each point's neighbours, one after the other
        let edges = s.net.edges()?;
        let mut from: Vec<usize> = room(points.len() + 1)?;
        from.resize(points.len() + 1, 0);
        edges.iter().flatten().for_each(|p| from[p + 1] += 1);
        (0..points.len()).for_each(|i| from[i + 1] += from[i]);
        let mut beside: Vec<usize> = room(2 * edges.len())?;
        beside.resize(2 * edges.len(), 0);
        let mut next = from.clone();
        for [a, b] in &edges {
            for (p, q) in [(*a, *b), (*b, *a)] {
                beside[next[p]] = q;
                next[p] += 1;
            }
        }
        // (in units of the largest value)
        let most = values.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let scale = if most > 0.0 { exponent(most) } else { 0 };
        let v = |i: usize| scalb(values[i], -scale);
        // The bend of the curve along an edge of the length l from p to q is least, as far as the slope g at p goes, where the sum over p's edges e of
        // (4 (g e) - 6 (v(q) - v(p)) + 2 (slope(q) e)) e / l³ is 0: two equations at each point, which are solved in turn.
        let mut slopes: Vec<[f64; 2]> = room(points.len())?;
        slopes.resize(points.len(), [0.0; 2]);
        for _ in 0..ROUNDS {
            let mut change = 0.0f64;
            for p in 0..points.len() {
                let (mut a, mut b, mut c, mut r) = (0.0, 0.0, 0.0, [0.0; 2]);
                for &q in &beside[from[p]..from[p + 1]] {
                    let e = [s.small[q][0] - s.small[p][0], s.small[q][1] - s.small[p][1]];
                    let square = e[0] * e[0] + e[1] * e[1];
                    // (the nearest neighbours count most; those at no distance to speak of would be all that counts)
                    let w = 1.0 / (square * square.sqrt()).max(1e-250);
                    a += 4.0 * e[0] * e[0] * w;
                    b += 4.0 * e[0] * e[1] * w;
                    c += 4.0 * e[1] * e[1] * w;
                    let d = (6.0 * (v(q) - v(p)) - 2.0 * (slopes[q][0] * e[0] + slopes[q][1] * e[1])) * w;
                    (r[0], r[1]) = (r[0] + d * e[0], r[1] + d * e[1]);
                }
                if a + c == 0.0 {
                    continue;
                }
                let size = a * c - b * b;
                let new = if size > 1e-13 * (a + c) * (a + c) {
                    [(c * r[0] - b * r[1]) / size, (a * r[1] - b * r[0]) / size]
                } else {
                    // all edges go one way: no slope across it
                    [r[0] / (a + c), r[1] / (a + c)]
                };
                if !(new[0].is_finite() && new[1].is_finite()) {
                    return Err(NumError::invalid("the points are too close together for a smooth surface"));
                }
                let by = (new[0] - slopes[p][0]).abs().max((new[1] - slopes[p][1]).abs());
                change = change.max(by / (1.0 + new[0].abs().max(new[1].abs())));
                slopes[p] = new;
            }
            if change < 1e-15 {
                break;
            }
        }
        slopes.iter_mut().for_each(|g| *g = g.map(|x| scalb(x, scale)));
        s.slopes = slopes;
        Ok(s)
    }

    /// The triangles that it is made of.
    pub fn triangulation(&self) -> &Triangulation {
        &self.net
    }

    /// The value at a place. `None` outside the convex hull of the points.
    pub fn at(&self, place: [f64; 2]) -> Option<f64> {
        let (t, parts) = self.net.find(place)?;
        Some(self.value(t, parts))
    }

    /// The values on a grid, with a row for each of `y` and a column for each of `x`, as a heat map or [`contours`](super::super::geometry::contours) take them. NaN outside the convex hull of the points.
    pub fn grid(&self, x: &[f64], y: &[f64]) -> Result<Array<f64>, NumError> {
        let mut all = room(x.len().saturating_mul(y.len()))?;
        let mut t = 0;
        for y in y {
            for (i, x) in x.iter().enumerate() {
                // the next place is mostly near the last one
                if i == 0 {
                    t = self.net.near([*x, *y]).unwrap_or(0);
                }
                let found = self.net.find_from(t, [*x, *y]);
                t = found.map_or(t, |f| f.0);
                all.push(found.map_or(f64::NAN, |(t, parts)| self.value(t, parts)));
            }
        }
        Array::new(&[y.len(), x.len()], all)
    }

    /// The value in triangle `t`, where its corners count as much as `b` says.
    fn value(&self, t: usize, b: [f64; 3]) -> f64 {
        let corners = self.net.triangles[t];
        let f = corners.map(|i| self.values[i]);
        if let Some(i) = (0..3).find(|i| b[*i] == 1.0) {
            return f[i];
        }
        if self.slopes.is_empty() {
            let (low, high) = (f[0].min(f[1]).min(f[2]), f[0].max(f[1]).max(f[2]));
            return (b[0] * f[0] + b[1] * f[1] + b[2] * f[2]).clamp(low, high);
        }
        let p = corners.map(|i| self.small[i]);
        let g = corners.map(|i| self.slopes[i]);
        // Three cubic triangles that meet in the middle, each by Bézier points. Those on the sides come from the slopes: `side[i][j]` is a third of the way from corner i to corner j.
        let side = |i: usize, j: usize| f[i] + (g[i][0] * (p[j][0] - p[i][0]) + g[i][1] * (p[j][1] - p[i][1])) / 3.0;
        let s = [0, 1, 2].map(|i| [0, 1, 2].map(|j| side(i, j)));
        // by each corner, one step towards the middle
        let near = [0, 1, 2].map(|i| (f[i] + s[i][(i + 1) % 3] + s[i][(i + 2) % 3]) / 3.0);
        // Behind the middle of each side (named by the corner opposite): so that the slope across the side changes evenly along it, in the direction to the middle of the triangle beyond, as that one sees it too.
        let behind = [0, 1, 2].map(|k| {
            let (i, j) = ((k + 1) % 3, (k + 2) % 3);
            let way = self.net.beyond(t)[i].map_or(-0.5, |o| {
                let q = self.net.triangles[o].map(|i| self.small[i]);
                let middle = [0, 1].map(|a| (q[0][a] + q[1][a] + q[2][a]) / 3.0);
                let c = share(p, middle);
                (2.0 * c[j] + c[i] - 1.0) / (2.0 - 3.0 * c[j] - 3.0 * c[i])
            });
            let way = if way.is_finite() { way } else { -0.5 };
            let (a, b, c, d) = (f[i], s[i][j], s[j][i], f[j]);
            (way * (-a + 3.0 * b - 3.0 * c + d) + (-a + 2.0 * b - c + near[j] + near[i])) / 2.0
        });
        let inner = [0, 1, 2].map(|i| (near[i] + behind[(i + 1) % 3] + behind[(i + 2) % 3]) / 3.0);
        let middle = (inner[0] + inner[1] + inner[2]) / 3.0;
        // in the one of the three that the place is in: the corner that counts least is not one of its corners
        let k = (1..3).fold(0, |m, i| if b[i] < b[m] { i } else { m });
        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
        let (u, v, w) = (b[i] - b[k], b[j] - b[k], 3.0 * b[k]);
        u * u * u * f[i]
            + v * v * v * f[j]
            + w * w * w * middle
            + 3.0 * (u * u * v * s[i][j] + u * v * v * s[j][i])
            + 3.0 * (u * u * w * near[i] + v * v * w * near[j])
            + 3.0 * w * w * (u * inner[i] + v * inner[j])
            + 6.0 * u * v * w * behind[k]
    }
}

/// How much each corner of a triangle counts at a place, which can be outside it.
fn share(p: [[f64; 2]; 3], at: [f64; 2]) -> [f64; 3] {
    let size = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let all = size(p[0], p[1], p[2]);
    let (b, c) = (size(p[0], at, p[2]) / all, size(p[0], p[1], at) / all);
    [1.0 - b - c, b, c]
}
