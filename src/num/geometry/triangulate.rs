//! Triangles between points (Delaunay's), also with edges that have to be there, and inside outlines.
//!
//! Points are added one at a time: the triangles whose circles the new one is in go, and it is joined to the rim of the hole (Bowyer and Watson's way). Beyond the edge of all triangles lies a ring of triangles
//! to a point that is not there, so that nothing has a border. An edge that has to be there takes out the triangles that it crosses, and both sides of it are filled again (Anglada's way).

use super::super::array::room;
use super::super::random::Generator;
use super::super::NumError;
use super::exact::in_circle_of;
use super::{finite, turn};
use crate::ErrorKind;
use std::cmp::Ordering;
use std::collections::HashMap;

/// Points joined to triangles, from [`triangulate`] and [`triangulate_with`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Triangulation {
    /// The points that it was made of.
    pub points: Vec<[f64; 2]>,
    /// The places of each triangle's corners in the points, counterclockwise (with y going up) and from the lowest place on. Together they fill the convex hull of the points.
    pub triangles: Vec<[usize; 3]>,
    /// The triangles beyond each one's edges; `NONE` where there is none.
    beyond: Vec<[usize; 3]>,
}

const NONE: usize = usize::MAX;

impl Triangulation {
    /// The triangles that triangle `t` has an edge with: beyond the edge from its first corner to its second, from the second to the third, and from the third to the first. `None` at the edge of all.
    ///
    /// Panics if there is no triangle `t`.
    pub fn beyond(&self, t: usize) -> [Option<usize>; 3] {
        self.beyond[t].map(|b| Some(b).filter(|b| *b != NONE))
    }

    /// Every edge once, with its lower place first, in order. Two points with an edge between them are neighbours: their cells in [`voronoi`](super::voronoi) touch.
    pub fn edges(&self) -> Result<Vec<[usize; 2]>, NumError> {
        let mut all = room(self.triangles.len().saturating_mul(3))?;
        for (t, b) in self.triangles.iter().zip(&self.beyond) {
            for i in 0..3 {
                let (p, q) = (t[i], t[(i + 1) % 3]);
                if p < q || b[i] == NONE {
                    all.push([p.min(q), p.max(q)]);
                }
            }
        }
        all.sort_unstable();
        Ok(all)
    }

    /// The triangle that a place is in, and how much each of its corners counts there: three numbers from 0 to 1 that add up to 1. On an edge it is one of the triangles beside it. `None` outside all.
    ///
    /// ```
    /// use brightkiln::num::geometry::triangulate;
    /// let t = triangulate(&[[0.0, 0.0], [4.0, 0.0], [0.0, 4.0]])?;
    /// assert_eq!(t.find([1.0, 2.0]), Some((0, [0.25, 0.25, 0.5])));
    /// assert_eq!(t.find([3.0, 3.0]), None);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn find(&self, at: [f64; 2]) -> Option<(usize, [f64; 3])> {
        self.find_from(self.near(at)?, at)
    }

    /// A triangle that is not far from a place, by looking at a few.
    pub(crate) fn near(&self, at: [f64; 2]) -> Option<usize> {
        let n = self.triangles.len();
        let few = (1..).find(|k| k * k * k >= n)?;
        let far = |t: usize| {
            let p = self.points[self.triangles[t][0]];
            (p[0] - at[0]).abs() + (p[1] - at[1]).abs()
        };
        (0..n).step_by((n / few).max(1)).map(|t| (far(t), t)).min_by(|a, b| a.0.total_cmp(&b.0)).map(|f| f.1)
    }

    /// [`find`](Self::find), on a way that begins at triangle `t`.
    pub(crate) fn find_from(&self, mut t: usize, at: [f64; 2]) -> Option<(usize, [f64; 3])> {
        if !at.iter().all(|x| x.is_finite()) {
            return None;
        }
        // (between edges that had to be there, the way can go round in a circle: then all are looked at)
        let n = self.triangles.len();
        let many = 8 * ((n as f64).sqrt() as usize) + 50;
        for step in 0..many {
            let p = self.triangles[t].map(|i| self.points[i]);
            let over = (0..3).map(|i| (i + step) % 3).find(|i| turn(p[*i], p[(i + 1) % 3], at).is_lt());
            match over.map(|i| self.beyond[t][i]) {
                None => return Some((t, parts(p, at))),
                Some(NONE) => return None,
                Some(b) => t = b,
            }
        }
        (0..n).find_map(|t| {
            let p = self.triangles[t].map(|i| self.points[i]);
            (0..3).all(|i| turn(p[i], p[(i + 1) % 3], at).is_ge()).then(|| (t, parts(p, at)))
        })
    }
}

/// How much each corner of a triangle counts at a place in it.
fn parts(p: [[f64; 2]; 3], at: [f64; 2]) -> [f64; 3] {
    // (halves, so that corners at both ends of what an `f64` can be do not overflow; and the largest is 1)
    let less = |a: [f64; 2], b: [f64; 2]| [a[0] * 0.5 - b[0] * 0.5, a[1] * 0.5 - b[1] * 0.5];
    let d = [less(p[0], at), less(p[1], at), less(p[2], at)];
    let most = d.iter().flatten().fold(0.0f64, |m, x| m.max(x.abs()));
    if most == 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let d = d.map(|v| v.map(|x| x / most));
    let size = |a: [f64; 2], b: [f64; 2]| (a[0] * b[1] - a[1] * b[0]).max(0.0);
    let s = [size(d[1], d[2]), size(d[2], d[0]), size(d[0], d[1])];
    let all = s[0] + s[1] + s[2];
    if all > 0.0 {
        let (b, c) = (s[1] / all, s[2] / all);
        return [(1.0 - b - c).max(0.0), b, c];
    }
    // a triangle as thin as a line: by the distance between the ends of its longest side
    let long = |i: usize| {
        let v = less(p[(i + 1) % 3], p[i]);
        v[0].abs().max(v[1].abs())
    };
    let i = (1..3).fold(0, |m, i| if long(i) > long(m) { i } else { m });
    let axis = usize::from(
        d[(i + 1) % 3][1] != d[i][1] && (d[(i + 1) % 3][0] - d[i][0]).abs() < (d[(i + 1) % 3][1] - d[i][1]).abs(),
    );
    let (from, to) = (d[i][axis], d[(i + 1) % 3][axis]);
    let part = if from == to { 0.0 } else { (from / (from - to)).clamp(0.0, 1.0) };
    let mut all = [0.0; 3];
    (all[i], all[(i + 1) % 3]) = (1.0 - part, part);
    all
}

/// Joins points to triangles, as evenly as it goes: no point is inside the circle through the corners of any triangle (Delaunay's triangulation). That is what landscapes, surfaces from measurements and nets for
/// calculations are made of.
///
/// Points at a place where there was one before are in no triangle. Points that all lie on a line, or fewer than three, have no triangles. Which way a square is cut is not said.
///
/// ```
/// use brightkiln::num::geometry::triangulate;
/// let t = triangulate(&[[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0], [1.0, 1.0]])?;
/// assert_eq!(t.triangles.len(), 4);
/// assert!(t.triangles.iter().all(|t| t.contains(&4)));
/// assert_eq!(t.edges()?.len(), 8);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
///
/// A million points take about a second. The questions it asks are answered exactly ([`in_circle`](super::in_circle)), so no points are too close to a line or a circle.
pub fn triangulate(points: &[[f64; 2]]) -> Result<Triangulation, NumError> {
    Net::new(points)?.finish(points)
}

/// [`triangulate`] with edges that have to be there, such as rivers, walls and borders, each given by the places of its two points. The triangles are as even as the edges allow.
///
/// An edge that has other points on it goes over them. Edges may meet, but not cross: that is an error, which names both.
///
/// ```
/// use brightkiln::num::geometry::{triangulate, triangulate_with};
/// let kite = [[0.0, 0.0], [5.0, -1.0], [10.0, 0.0], [5.0, 1.0]];
/// assert!(triangulate(&kite)?.edges()?.contains(&[1, 3]));
/// assert!(triangulate_with(&kite, &[[0, 2]])?.edges()?.contains(&[0, 2]));
/// assert!(triangulate_with(&kite, &[[0, 2], [1, 3]]).is_err());
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn triangulate_with(points: &[[f64; 2]], edges: &[[usize; 2]]) -> Result<Triangulation, NumError> {
    if let Some((i, e)) = edges.iter().enumerate().find(|(_, e)| e.iter().any(|p| *p >= points.len())) {
        return Err(NumError::invalid(format!("edge {i} goes from point {} to {} of {}", e[0], e[1], points.len())));
    }
    let mut net = Net::new(points)?;
    net.fix(edges.iter().copied()).map_err(|[a, b]| {
        NumError::invalid(format!("edge {a} {:?} and edge {b} {:?} cross each other", edges[a], edges[b]))
    })?;
    net.finish(points)
}

/// The inside of outlines cut into triangles, for drawing and filling any shape: the corners' places are counted through all outlines, one after the other, and the triangles are counterclockwise (with y going up).
///
/// An outline within another is a hole, and one within a hole is filled again, whichever way round they go. Outlines may touch each other and themselves, but not cross: that is an error that names the
/// corners.
///
/// ```
/// use brightkiln::num::geometry::triangulate_outlines;
/// // a square frame
/// let outer = vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
/// let hole = vec![[1.0, 1.0], [3.0, 1.0], [3.0, 3.0], [1.0, 3.0]];
/// let frame = triangulate_outlines(&[outer, hole])?;
/// assert_eq!(frame.len(), 8);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn triangulate_outlines<O: AsRef<[[f64; 2]]>>(outlines: &[O]) -> Result<Vec<[usize; 3]>, NumError> {
    let many = outlines.iter().fold(0usize, |n, o| n.saturating_add(o.as_ref().len()));
    let (mut points, mut edges) = (room(many)?, room(many)?);
    for o in outlines {
        let (from, n) = (points.len(), o.as_ref().len());
        points.extend_from_slice(o.as_ref());
        edges.extend((0..n).map(|i| [from + i, from + (i + 1) % n]));
    }
    let mut net = Net::new(&points)?;
    let corner = |mut i: usize| {
        for (k, o) in outlines.iter().enumerate() {
            match i.checked_sub(o.as_ref().len()) {
                Some(rest) => i = rest,
                None => return format!("corner {i} of outline {k}"),
            }
        }
        String::new()
    };
    net.fix(edges.iter().copied()).map_err(|[a, b]| {
        NumError::invalid(format!("the sides after {} and {} cross each other", corner(a), corner(b)))
    })?;
    net.inside()
}

/// What is known of an edge that has to be there.
#[derive(Clone, Copy, Default, PartialEq)]
struct Fixed {
    /// Which one it is, counted from 1; 0 for an edge that is only there as it is.
    by: u32,
    /// So many of them lie here that one side of it is inside and the other is not.
    odd: bool,
}

/// The triangles while they are made. Triangle `t` has the edges `3 * t` to `3 * t + 2`, seen from inside it.
pub(super) struct Net<'a> {
    points: &'a [[f64; 2]],
    /// Where each edge begins. The point that is not there is `points.len()`.
    from: Vec<u32>,
    /// The same edge from the triangle beyond.
    twin: Vec<u32>,
    /// Empty if no edge has to be there.
    fixed: Vec<Fixed>,
    /// For each point the first one at its place. Empty if that is always itself.
    first: Vec<u32>,
}

fn next(e: u32) -> u32 {
    if e % 3 == 2 {
        e - 2
    } else {
        e + 1
    }
}

/// Where points on a square grid of 65,536 come on a line that fills it (Hilbert's).
pub(super) fn along(mut x: u32, mut y: u32) -> u32 {
    let mut d = 0;
    let mut s = 1 << 15;
    while s > 0 {
        let (rx, ry) = (u32::from(x & s > 0), u32::from(y & s > 0));
        d += s * s * ((3 * rx) ^ ry);
        if ry == 0 {
            if rx == 1 {
                (x, y) = (65535 - x, 65535 - y);
            }
            (x, y) = (y, x);
        }
        s /= 2;
    }
    d
}

/// Is `q` strictly between `a` and `b`, all on one line?
fn between(a: [f64; 2], b: [f64; 2], q: [f64; 2]) -> bool {
    (0..2).any(|i| (a[i] < q[i] && q[i] < b[i]) || (b[i] < q[i] && q[i] < a[i]))
}

impl<'a> Net<'a> {
    pub(super) fn new(points: &'a [[f64; 2]]) -> Result<Net<'a>, NumError> {
        finite(points)?;
        let n = points.len();
        if n > (u32::MAX / 7) as usize {
            return Err(NumError::new(ErrorKind::Limit, format!("{n} points are more than triangles can be made of")));
        }
        let mut net = Net { points, from: Vec::new(), twin: Vec::new(), fixed: Vec::new(), first: Vec::new() };
        let order = net.order()?;
        // three to begin with that are on no line
        let Some((&a, rest)) = order.split_first() else { return Ok(net) };
        let Some(&b) = rest.iter().find(|i| points[**i as usize] != points[a as usize]) else { return Ok(net) };
        let way = |c: u32| turn(points[a as usize], points[b as usize], points[c as usize]);
        let Some(&c) = rest.iter().find(|c| way(**c).is_ne()) else { return Ok(net) };
        let (b, c) = if way(c).is_gt() { (b, c) } else { (c, b) };
        let none = n as u32;
        net.from = room(6 * n)?;
        net.twin = room(6 * n)?;
        net.from.extend([a, b, c, b, a, none, c, b, none, a, c, none]);
        net.twin.extend([3, 6, 9, 0, 11, 7, 1, 5, 10, 2, 8, 4]);
        let mut hole = Hole { seen: room(2 * n)?, round: 0, out: Vec::new(), rim: Vec::new(), at: room(n + 1)? };
        hole.seen.resize(4, 0);
        hole.at.resize(n + 1, 0);
        let mut last = 0;
        let mut same: Vec<(u32, u32)> = Vec::new();
        for &p in order.iter().filter(|p| ![a, b, c].contains(p)) {
            last = net.add(p, last, &mut hole, &mut same);
        }
        if !same.is_empty() {
            // of points at one place the first is the one that is there
            net.first = room(n + 1)?;
            net.first.extend(0..=none);
            for (p, there) in &same {
                net.first[*there as usize] = net.first[*there as usize].min(*p);
            }
            for (p, there) in &same {
                net.first[*p as usize] = net.first[*there as usize];
            }
            net.from.iter_mut().for_each(|p| *p = net.first[*p as usize]);
        }
        Ok(net)
    }

    /// The order to add the points in: about half of them at the end, a quarter before, and so on, each part along a line that goes everywhere. That way the next one is near the last one, and no order
    /// that the points come in is a bad one.
    fn order(&self) -> Result<Vec<u32>, NumError> {
        let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in self.points {
            for i in 0..2 {
                (low[i], high[i]) = (low[i].min(p[i]), high[i].max(p[i]));
            }
        }
        let half = [0, 1].map(|i| high[i] * 0.5 - low[i] * 0.5);
        let on = |p: [f64; 2], i: usize| {
            if half[i] > 0.0 {
                ((p[i] * 0.5 - low[i] * 0.5) / half[i] * 65535.0) as u32
            } else {
                0
            }
        };
        let mut random = Generator::new(0);
        let mut keys: Vec<(u64, u32)> = room(self.points.len())?;
        keys.extend(self.points.iter().enumerate().map(|(i, p)| {
            let round = 63 - u64::from(random.next_u64().trailing_zeros().min(31));
            (round << 32 | u64::from(along(on(*p, 0), on(*p, 1))), i as u32)
        }));
        keys.sort_unstable();
        let mut order = room(keys.len())?;
        order.extend(keys.iter().map(|k| k.1));
        Ok(order)
    }

    fn at(&self, p: u32) -> [f64; 2] {
        self.points[p as usize]
    }

    /// The corner of triangle `t` that is not there, if it has one.
    fn ghost(&self, t: u32) -> Option<u32> {
        (3 * t..3 * t + 3).find(|e| self.from[*e as usize] as usize == self.points.len())
    }

    /// Is the point inside the circle of the triangle? For one of the ring around all: is it beyond its edge, or on it?
    fn takes(&self, t: u32, p: u32) -> bool {
        let q = self.at(p);
        match self.ghost(t) {
            Some(e) => {
                let a = next(e);
                let (a, b) = (self.at(self.from[a as usize]), self.at(self.from[next(a) as usize]));
                match turn(a, b, q) {
                    Ordering::Greater => true,
                    Ordering::Equal => between(a, b, q),
                    Ordering::Less => false,
                }
            }
            None => {
                let [a, b, c] = [0, 1, 2].map(|i| self.at(self.from[(3 * t + i) as usize]));
                in_circle_of(a, b, c, q).is_gt()
            }
        }
    }

    /// Adds a point, on a way that begins at triangle `t`, and gives a triangle near it.
    fn add(&mut self, p: u32, mut t: u32, hole: &mut Hole, same: &mut Vec<(u32, u32)>) -> u32 {
        let q = self.at(p);
        if let Some(e) = self.ghost(t) {
            t = self.twin[next(e) as usize] / 3;
        }
        loop {
            let over = (3 * t..3 * t + 3)
                .find(|e| turn(self.at(self.from[*e as usize]), self.at(self.from[next(*e) as usize]), q).is_lt());
            let Some(e) = over else { break };
            t = self.twin[e as usize] / 3;
            if self.ghost(t).is_some() {
                break;
            }
        }
        if self.ghost(t).is_none() {
            if let Some(e) = (3 * t..3 * t + 3).find(|e| self.at(self.from[*e as usize]) == q) {
                same.push((p, self.from[e as usize]));
                return t;
            }
        }
        // (two marks for each point: a triangle that goes, and one that was asked and stays)
        hole.round += 2;
        let (goes, stays) = (hole.round, hole.round + 1);
        hole.out.clear();
        hole.rim.clear();
        hole.out.push(t);
        hole.seen[t as usize] = goes;
        let mut i = 0;
        while let Some(&t) = hole.out.get(i) {
            i += 1;
            for e in 3 * t..3 * t + 3 {
                let over = self.twin[e as usize];
                let o = over / 3;
                if hole.seen[o as usize] < goes {
                    let gone = self.takes(o, p);
                    hole.seen[o as usize] = if gone { goes } else { stays };
                    if gone {
                        hole.out.push(o);
                    }
                }
                if hole.seen[o as usize] == stays {
                    hole.rim.push((self.from[e as usize], self.from[next(e) as usize], over));
                }
            }
        }
        // the rim has two edges more than triangles went
        for (k, (a, b, over)) in hole.rim.iter().enumerate() {
            if k == hole.out.len() {
                hole.out.push(hole.seen.len() as u32);
                hole.seen.push(0);
                self.from.extend([0; 3]);
                self.twin.extend([0; 3]);
            }
            let t = hole.out[k];
            let e = 3 * t as usize;
            (self.from[e], self.from[e + 1], self.from[e + 2]) = (p, *a, *b);
            self.twin[e + 1] = *over;
            self.twin[*over as usize] = e as u32 + 1;
            hole.at[*a as usize] = t;
        }
        for (k, (_, b, _)) in hole.rim.iter().enumerate() {
            let (t, o) = (hole.out[k], hole.at[*b as usize]);
            self.twin[3 * t as usize + 2] = 3 * o;
            self.twin[3 * o as usize] = 3 * t + 2;
        }
        hole.out[0]
    }

    /// Makes the edges be there. The error is the places of two that cross.
    pub(super) fn fix(&mut self, edges: impl Iterator<Item = [usize; 2]>) -> Result<(), [usize; 2]> {
        // an edge that begins at each point
        self.fixed = vec![Fixed::default(); self.from.len()];
        let mut one = vec![u32::MAX; self.points.len() + 1];
        (0..self.from.len()).for_each(|e| one[self.from[e] as usize] = e as u32);
        if self.from.is_empty() {
            return Ok(());
        }
        let mut work = Work::default();
        for (i, [a, b]) in edges.enumerate() {
            let first = |p: usize| self.first.get(p).copied().unwrap_or(p as u32);
            let (mut a, b) = (first(a), first(b));
            while a != b {
                a = self.towards(a, b, i as u32 + 1, &mut one, &mut work)?;
            }
        }
        Ok(())
    }

    /// Makes the edge from `a` to `b` be there, as far as the first point on its way, which it gives.
    fn towards(&mut self, a: u32, b: u32, by: u32, one: &mut [u32], work: &mut Work) -> Result<u32, [usize; 2]> {
        let (p, q) = (self.at(a), self.at(b));
        let none = self.points.len() as u32;
        // around `a`, until the way goes along an edge or into a triangle
        let begin = one[a as usize];
        let mut e = begin;
        let mut cross = loop {
            let (u, v) = (self.from[next(e) as usize], self.from[next(next(e)) as usize]);
            if u != none {
                let side = turn(p, self.at(u), q);
                if u == b || (side.is_eq() && !between(self.at(u), q, p)) {
                    self.mark(e, by);
                    return Ok(u);
                }
                if v != none && side.is_gt() && turn(p, self.at(v), q).is_lt() {
                    break next(e);
                }
            }
            e = self.twin[next(next(e)) as usize];
            if e == begin {
                // (it cannot be: a way from a corner goes somewhere)
                return Ok(b);
            }
        };
        // the triangles on its way, and the points to its right and left
        work.clear();
        work.out.push(cross / 3);
        work.right.extend([a, self.from[cross as usize]]);
        work.left.extend([a, self.from[next(cross) as usize]]);
        let end = loop {
            if self.fixed[cross as usize].by != 0 {
                let other = self.fixed[cross as usize].by as usize - 1;
                return Err([other.min(by as usize - 1), other.max(by as usize - 1)]);
            }
            let over = self.twin[cross as usize];
            work.out.push(over / 3);
            let (f, g) = (next(over), next(next(over)));
            let w = self.from[g as usize];
            match if w == b { Ordering::Equal } else { turn(p, q, self.at(w)) } {
                Ordering::Equal => break w,
                // (the edges of the triangle beyond are `over`, from the left to the right, `f`, from the right to `w`, and `g`)
                Ordering::Greater => {
                    work.left.push(w);
                    cross = f;
                }
                Ordering::Less => {
                    work.right.push(w);
                    cross = g;
                }
            }
        };
        work.right.push(end);
        work.left.push(end);
        work.left.reverse();
        // what lies beyond the edges of what goes
        for t in &work.out {
            for e in 3 * t..3 * t + 3 {
                let way = (self.from[e as usize], self.from[next(e) as usize]);
                work.old.insert(way, (self.twin[e as usize], self.fixed[e as usize]));
            }
        }
        self.fill(a, end, by, one, work);
        Ok(end)
    }

    fn mark(&mut self, e: u32, by: u32) {
        for e in [e, self.twin[e as usize]] {
            let f = &mut self.fixed[e as usize];
            *f = Fixed { by: if f.by == 0 { by } else { f.by }, odd: !f.odd };
        }
    }

    /// Fills both sides of the new edge with triangles again.
    fn fill(&mut self, a: u32, b: u32, by: u32, one: &mut [u32], work: &mut Work) {
        let mut slots = std::mem::take(&mut work.out);
        for side in [&work.left, &work.right] {
            // each part is a row of points whose ends are joined, with the rest to the left of the way from its last point to its first
            let mut parts = vec![(0, side.len() - 1)];
            while let Some((i, j)) = parts.pop() {
                if j - i < 2 {
                    continue;
                }
                // the corner whose circle has no other point of the row in it
                let (p, q) = (self.at(side[j]), self.at(side[i]));
                let mut k = i + 1;
                for m in i + 2..j {
                    if in_circle_of(p, q, self.at(side[k]), self.at(side[m])).is_gt() {
                        k = m;
                    }
                }
                if let Some(t) = slots.pop() {
                    for (e, v) in (3 * t..).zip([side[j], side[i], side[k]]) {
                        self.from[e as usize] = v;
                        work.new.push(e);
                    }
                }
                parts.extend([(i, k), (k, j)]);
            }
        }
        // join them
        let ways: HashMap<(u32, u32), u32> =
            work.new.iter().map(|e| ((self.from[*e as usize], self.from[next(*e) as usize]), *e)).collect();
        for &e in &work.new {
            let (u, v) = (self.from[e as usize], self.from[next(e) as usize]);
            one[u as usize] = e;
            let (beyond, fixed) = work.old.get(&(u, v)).copied().unwrap_or_default();
            let beyond = ways.get(&(v, u)).copied().unwrap_or(beyond);
            (self.twin[e as usize], self.twin[beyond as usize]) = (beyond, e);
            self.fixed[e as usize] = fixed;
        }
        if let Some(e) = ways.get(&(a, b)) {
            self.mark(*e, by);
        }
    }

    /// The corners of a triangle from the lowest place on, and which one that is.
    fn corners(&self, t: usize) -> ([usize; 3], usize) {
        let at = |i: usize| self.from[3 * t + i % 3] as usize;
        let first = (0..3).min_by_key(|i| at(*i)).unwrap_or(0);
        ([at(first), at(first + 1), at(first + 2)], first)
    }

    /// The triangles that are not of the ring, with what is beyond them.
    fn finish(self, points: &[[f64; 2]]) -> Result<Triangulation, NumError> {
        let many = self.from.len() / 3;
        let mut place: Vec<usize> = room(many)?;
        let mut n = 0;
        for t in 0..many as u32 {
            let there = self.ghost(t).is_none();
            place.push(if there { n } else { NONE });
            n += usize::from(there);
        }
        let (mut triangles, mut beyond) = (room(n)?, room(n)?);
        for t in (0..many).filter(|t| place[*t] != NONE) {
            let (corners, first) = self.corners(t);
            triangles.push(corners);
            beyond.push([0, 1, 2].map(|i| place[self.twin[3 * t + (first + i) % 3] as usize / 3]));
        }
        let mut all = room(points.len())?;
        all.extend_from_slice(points);
        Ok(Triangulation { points: all, triangles, beyond })
    }

    /// The corners of all triangles that are not of the ring around them.
    pub(super) fn all(&self) -> impl Iterator<Item = [usize; 3]> + '_ {
        (0..self.from.len() / 3).filter(|t| self.ghost(*t as u32).is_none()).map(|t| self.corners(t).0)
    }

    /// Which triangles count, by how often outlines go around each: `by` says how often an edge that has to be there goes from its first point, which it is given with the edge's place, to its second one.
    pub(super) fn around(
        &self,
        by: impl Fn(usize, usize) -> [i64; 2],
        counts: impl Fn([i64; 2]) -> bool,
    ) -> Result<Vec<bool>, NumError> {
        let many = self.from.len() / 3;
        let mut times: Vec<Option<[i64; 2]>> = room(many)?;
        times.extend((0..many as u32).map(|t| self.ghost(t).map(|_| [0; 2])));
        let mut open: Vec<(usize, [i64; 2])> = room(many)?;
        open.extend((0..many).filter_map(|t| times[t].map(|w| (t, w))));
        while let Some((t, w)) = open.pop() {
            for e in 3 * t..3 * t + 3 {
                let o = self.twin[e] as usize / 3;
                if times[o].is_none() {
                    // (the triangle is to the left of its edge, and the one beyond to the right)
                    let over = match self.fixed[e].by {
                        0 => [0; 2],
                        k => by(self.from[e] as usize, k as usize - 1),
                    };
                    let w = [w[0] - over[0], w[1] - over[1]];
                    times[o] = Some(w);
                    open.push((o, w));
                }
            }
        }
        let mut all = room(many)?;
        all.extend(times.iter().map(|w| w.is_some_and(&counts)));
        Ok(all)
    }

    /// The ways around the triangles that count, with those to the left. No way goes over a point twice.
    pub(super) fn rings(&self, counts: &[bool]) -> Vec<Vec<usize>> {
        let edge = |e: usize| counts[e / 3] && !counts[self.twin[e] as usize / 3];
        let mut done = vec![false; self.from.len()];
        // where a point is on the present way, counted from 1
        let mut at = vec![0u32; self.points.len() + 1];
        let mut all = Vec::new();
        for first in 0..self.from.len() {
            if done[first] || !edge(first) {
                continue;
            }
            let mut way: Vec<usize> = Vec::new();
            let mut e = first;
            while !done[e] {
                done[e] = true;
                let p = self.from[e] as usize;
                if at[p] > 0 {
                    // back at a point: what lies between is a ring by itself
                    let ring = way.split_off(at[p] as usize - 1);
                    ring.iter().for_each(|p| at[*p] = 0);
                    all.push(ring);
                }
                way.push(p);
                at[p] = way.len() as u32;
                // on around the end of the edge, as long as triangles count
                e = next(e as u32) as usize;
                while !edge(e) {
                    e = next(self.twin[e]) as usize;
                }
            }
            way.iter().for_each(|p| at[*p] = 0);
            all.push(way);
        }
        all
    }

    /// The triangles inside: those to which the way from outside crosses an odd number of outlines.
    fn inside(&self) -> Result<Vec<[usize; 3]>, NumError> {
        let many = self.from.len() / 3;
        let mut odd: Vec<Option<bool>> = room(many)?;
        odd.extend((0..many as u32).map(|t| self.ghost(t).map(|_| false)));
        let mut open: Vec<usize> = room(many)?;
        open.extend((0..many).filter(|t| odd[*t].is_some()));
        while let Some(t) = open.pop() {
            for e in 3 * t..3 * t + 3 {
                let o = self.twin[e] as usize / 3;
                if odd[o].is_none() {
                    odd[o] = odd[t].map(|odd| odd != self.fixed[e].odd);
                    open.push(o);
                }
            }
        }
        let mut all = room(odd.iter().filter(|o| **o == Some(true)).count())?;
        all.extend((0..many).filter(|t| odd[*t] == Some(true)).map(|t| self.corners(t).0));
        Ok(all)
    }
}

/// What a new point needs, kept from one to the next.
struct Hole {
    /// The round in which each triangle was last asked.
    seen: Vec<u32>,
    round: u32,
    out: Vec<u32>,
    /// The edges around the hole: from, to, and the edge as it is seen from beyond.
    rim: Vec<(u32, u32, u32)>,
    /// The new triangle whose edge on the rim begins at a point.
    at: Vec<u32>,
}

/// What a new edge needs.
#[derive(Default)]
struct Work {
    out: Vec<u32>,
    right: Vec<u32>,
    left: Vec<u32>,
    new: Vec<u32>,
    old: HashMap<(u32, u32), (u32, Fixed)>,
}

impl Work {
    fn clear(&mut self) {
        for v in [&mut self.out, &mut self.right, &mut self.left, &mut self.new] {
            v.clear();
        }
        self.old.clear();
    }
}
