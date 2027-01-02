//! Convex hulls: what a rubber band around points would touch, and a sheet around points in space.

use super::super::array::room;
use super::super::NumError;
use super::{finite, side, turn};
use std::cmp::Ordering;
use std::collections::HashMap;

/// The corners of the convex hull of points on a plane, as a rubber band around them would have them: their places in `points`, counterclockwise (with y going up), beginning with the one of the least x (and
/// then the least y). Points on the edges between corners are not corners.
///
/// Points that all lie on a line have the two ends, and points that are all the same have one.
///
/// ```
/// use brightkiln::num::geometry::hull;
/// let points = [[1.0, 1.0], [0.0, 0.0], [2.0, 0.0], [1.0, 0.0], [0.0, 2.0]];
/// assert_eq!(hull(&points)?, [1, 2, 4]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn hull(points: &[[f64; 2]]) -> Result<Vec<usize>, NumError> {
    finite(points)?;
    let mut order = room(points.len())?;
    order.extend(0..points.len());
    Ok(around(points, order))
}

/// The corners among those points that `order` names.
fn around(points: &[[f64; 2]], mut order: Vec<usize>) -> Vec<usize> {
    let by = |i: &usize, j: &usize| {
        let (p, q) = (points[*i], points[*j]);
        // (0 and -0 are one place)
        p[0].partial_cmp(&q[0])
            .and_then(|o| Some(o.then(p[1].partial_cmp(&q[1])?)))
            .unwrap_or(Ordering::Equal)
            .then(i.cmp(j))
    };
    order.sort_unstable_by(by);
    order.dedup_by(|j, i| points[*i] == points[*j]);
    if order.len() < 3 {
        return order;
    }
    let mut corners: Vec<usize> = Vec::new();
    let mut go = |i: usize, least: usize| {
        while corners.len() > least
            && turn(points[corners[corners.len() - 2]], points[corners[corners.len() - 1]], points[i])
                != Ordering::Greater
        {
            corners.pop();
        }
        corners.push(i);
        corners.len()
    };
    // below from left to right, and above back again
    let mut below = 0;
    for &i in &order {
        below = go(i, 1);
    }
    for &i in order.iter().rev().skip(1) {
        go(i, below);
    }
    corners.pop();
    corners
}

/// The convex hull of points in space, from [`hull_3`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Hull3 {
    /// The places of its corners in the points, in order. Points on its edges and faces are not corners.
    pub corners: Vec<usize>,
    /// The corners of each face, counterclockwise as seen from outside. A face is flat and has as many corners as it needs: a cube has six with four each.
    pub faces: Vec<Vec<usize>>,
}

impl Hull3 {
    /// The faces cut into triangles, each counterclockwise as seen from outside.
    pub fn triangles(&self) -> Vec<[usize; 3]> {
        self.faces.iter().flat_map(|f| (2..f.len()).map(move |i| [f[0], f[i - 1], f[i]])).collect()
    }

    /// How much space is inside. `points` are the ones that the hull was made of.
    pub fn volume(&self, points: &[[f64; 3]]) -> f64 {
        let Some(&from) = self.corners.first() else { return 0.0 };
        // (from a corner, so that a hull far from 0 loses no digits)
        let at = |i: usize| less(points[i], points[from]);
        let six: f64 = self.triangles().iter().map(|[a, b, c]| dot(cross(at(*a), at(*b)), at(*c))).sum();
        // (one that is nearly flat could come out a hair below 0)
        (six / 6.0).max(0.0)
    }

    /// The area of all faces together.
    pub fn area(&self, points: &[[f64; 3]]) -> f64 {
        let size = |[a, b, c]: [usize; 3]| {
            let n = cross(less(points[b], points[a]), less(points[c], points[a]));
            super::super::math::hypot(super::super::math::hypot(n[0], n[1]), n[2])
        };
        self.triangles().into_iter().map(size).sum::<f64>() / 2.0
    }
}

fn less(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// A triangle of the hull while it grows.
struct Face {
    at: [usize; 3],
    /// The faces beyond its edges, from `at[i]` to the next.
    beyond: [usize; 3],
    /// The points outside it that no other face has.
    outside: Vec<usize>,
    /// Straight out of it, about.
    out: [f64; 3],
    gone: bool,
}

/// The convex hull of points in space, as a tight sheet around them would be.
///
/// The questions that it asks of the points are answered exactly ([`side`](super::side)), so points that lie nearly or wholly in a plane, such as those of a grid, are no trouble. Points that are all in one plane
/// have no hull in space, which is an error: project them and take [`hull`].
///
/// ```
/// use brightkiln::num::geometry::hull_3;
/// // a cube, with something in the middle
/// let mut points: Vec<[f64; 3]> = (0..8).map(|i| [i & 1, i >> 1 & 1, i >> 2].map(f64::from)).collect();
/// points.push([0.5; 3]);
/// let cube = hull_3(&points)?;
/// assert_eq!((cube.corners.len(), cube.faces.len(), cube.triangles().len()), (8, 6, 12));
/// assert_eq!((cube.volume(&points), cube.area(&points)), (1.0, 6.0));
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn hull_3(points: &[[f64; 3]]) -> Result<Hull3, NumError> {
    finite(points)?;
    let mut faces = first(points)?;
    let mut all: Vec<usize> = room(points.len())?;
    all.extend(0..points.len());
    share(points, &mut faces, 0, all);
    let mut open: Vec<usize> = (0..4).collect();
    let mut seen: Vec<usize> = Vec::new();
    // which round a face was looked at in last
    let mut looked = vec![0usize; 4];
    let mut round = 0;
    while let Some(f) = open.pop() {
        if faces[f].gone || faces[f].outside.is_empty() {
            continue;
        }
        // the point farthest out (about: any of them would do)
        let (from, out) = (points[faces[f].at[0]], faces[f].out);
        let far = |i: usize| dot(less(points[i], from), out);
        let p = farthest(faces[f].outside.iter().copied(), far);
        // the faces that it sees, and the edges around them
        round += 1;
        seen.clear();
        seen.push(f);
        looked[f] = round;
        let mut rim: HashMap<usize, (usize, usize, usize)> = HashMap::new();
        let mut next = 0;
        while next < seen.len() {
            let g = seen[next];
            next += 1;
            for e in 0..3 {
                let h = faces[g].beyond[e];
                if looked[h] == round {
                    continue;
                }
                let [a, b, c] = faces[h].at.map(|i| points[i]);
                if side(a, b, c, points[p]) == Ordering::Greater {
                    looked[h] = round;
                    seen.push(h);
                } else {
                    let (from, to) = (faces[g].at[e], faces[g].at[(e + 1) % 3]);
                    rim.insert(from, (to, h, g));
                }
            }
        }
        // new ones from those edges to the point
        let first = faces.len();
        let many = rim.len();
        let start = *rim.keys().min().unwrap_or(&0);
        let mut from = start;
        for k in 0..many {
            let Some(&(to, h, g)) = rim.get(&from) else { break };
            let (before, after) = (first + (k + many - 1) % many, first + (k + 1) % many);
            faces.push(face(points, [from, to, p], [h, after, before]));
            if let Some(e) = (0..3).find(|e| faces[h].beyond[*e] == g && faces[h].at[*e] == to) {
                faces[h].beyond[e] = first + k;
            }
            from = to;
        }
        looked.resize(faces.len(), 0);
        for &g in &seen {
            faces[g].gone = true;
            let left = std::mem::take(&mut faces[g].outside);
            share(points, &mut faces, first, left);
        }
        open.extend(first..faces.len());
    }
    Ok(flat(points, &faces))
}

/// The one with the largest number, the first if there are several.
fn farthest(all: impl Iterator<Item = usize>, far: impl Fn(usize) -> f64) -> usize {
    let mut most = (f64::NEG_INFINITY, usize::MAX);
    for i in all {
        let d = far(i);
        if d > most.0 || most.1 == usize::MAX {
            most = (d, i);
        }
    }
    most.1
}

fn face(points: &[[f64; 3]], at: [usize; 3], beyond: [usize; 3]) -> Face {
    let [a, b, c] = at.map(|i| points[i]);
    Face { at, beyond, outside: Vec::new(), out: cross(less(b, a), less(c, a)), gone: false }
}

/// Gives each point to the first of the faces from `first` on that it is outside of. One that is outside of none is inside the hull.
fn share(points: &[[f64; 3]], faces: &mut [Face], first: usize, all: Vec<usize>) {
    for i in all {
        for f in &mut faces[first..] {
            let [a, b, c] = f.at.map(|i| points[i]);
            if side(a, b, c, points[i]) == Ordering::Greater {
                f.outside.push(i);
                break;
            }
        }
    }
}

fn on_a_line(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> bool {
    (0..3).all(|k| turn(along(a, k), along(b, k), along(c, k)) == Ordering::Equal)
}

/// A point as it is seen along an axis.
fn along(p: [f64; 3], axis: usize) -> [f64; 2] {
    [p[(axis + 1) % 3], p[(axis + 2) % 3]]
}

/// Four faces to begin with, around four points that are in no plane.
fn first(points: &[[f64; 3]]) -> Result<Vec<Face>, NumError> {
    let flat =
        |what: &str| NumError::invalid(format!("the {} points {what}, which have no hull in space", points.len()));
    let all = || 0..points.len();
    if points.len() < 4 {
        return Err(flat("are fewer than four"));
    }
    let a = farthest(all(), |i| -points[i][0]);
    // (far apart is quicker; what matters is that they are not at one place, on one line, in one plane, which is asked exactly)
    let long = |v: [f64; 3]| dot(v, v);
    let b = farthest(all(), |i| long(less(points[i], points[a])));
    let b = Some(b).filter(|b| points[*b] != points[a]).or_else(|| all().find(|i| points[*i] != points[a]));
    let b = b.ok_or_else(|| flat("are all the same"))?;
    let (p, q) = (points[a], points[b]);
    let c = farthest(all(), |i| long(cross(less(q, p), less(points[i], p))));
    let good = |i: &usize| !on_a_line(p, q, points[*i]);
    let c = Some(c).filter(good).or_else(|| all().find(good)).ok_or_else(|| flat("are all on a line"))?;
    let r = points[c];
    let out = cross(less(q, p), less(r, p));
    let d = farthest(all(), |i| dot(less(points[i], p), out).abs());
    let good = |i: &usize| side(p, q, r, points[*i]) != Ordering::Equal;
    let d = Some(d).filter(good).or_else(|| all().find(good)).ok_or_else(|| flat("are all in a plane"))?;
    // (`d` below the first face)
    let (b, c) = if side(p, q, r, points[d]) == Ordering::Greater { (c, b) } else { (b, c) };
    Ok(vec![
        face(points, [a, b, c], [1, 2, 3]),
        face(points, [b, a, d], [0, 3, 2]),
        face(points, [c, b, d], [0, 1, 3]),
        face(points, [a, c, d], [0, 2, 1]),
    ])
}

/// The hull with the triangles of each flat part put together.
fn flat(points: &[[f64; 3]], faces: &[Face]) -> Hull3 {
    let mut done: Vec<bool> = faces.iter().map(|f| f.gone).collect();
    let mut all: Vec<Vec<usize>> = Vec::new();
    for f in 0..faces.len() {
        if done[f] {
            continue;
        }
        done[f] = true;
        let [a, b, c] = faces[f].at.map(|i| points[i]);
        let mut part = vec![f];
        let mut next = 0;
        while next < part.len() {
            for g in faces[part[next]].beyond {
                if !done[g] && faces[g].at.iter().all(|i| side(a, b, c, points[*i]) == Ordering::Equal) {
                    done[g] = true;
                    part.push(g);
                }
            }
            next += 1;
        }
        let mut corners = faces[f].at.to_vec();
        if part.len() > 1 {
            // seen along an axis that is not in its plane
            let axis = (0..3).find(|k| turn(along(a, *k), along(b, *k), along(c, *k)) != Ordering::Equal).unwrap_or(0);
            let up = turn(along(a, axis), along(b, axis), along(c, axis)) == Ordering::Greater;
            let mut ends: Vec<usize> = part.iter().flat_map(|g| faces[*g].at).collect();
            ends.sort_unstable();
            ends.dedup();
            let seen: Vec<[f64; 2]> = ends.iter().map(|i| along(points[*i], axis)).collect();
            corners = around(&seen, (0..ends.len()).collect()).into_iter().map(|i| ends[i]).collect();
            if !up {
                corners.reverse();
            }
        }
        let least = (0..corners.len()).min_by_key(|i| corners[*i]).unwrap_or(0);
        corners.rotate_left(least);
        all.push(corners);
    }
    all.sort_unstable();
    let mut corners: Vec<usize> = all.iter().flatten().copied().collect();
    corners.sort_unstable();
    corners.dedup();
    Hull3 { corners, faces: all }
}
