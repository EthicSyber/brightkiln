//! Outlines joined, subtracted, overlapped, untangled, grown and shrunk.
//!
//! All corners are brought to the points of a fine grid, 2^39 steps to each side, where every question is answered exactly with whole numbers. Sides are cut where they cross, and each goes over the middle of every
//! grid square with a corner or a crossing in it that it runs through (Hobby's snap rounding): after that nothing crosses any more. The pieces become the edges of triangles, and from outside inwards it is counted how
//! often each triangle is gone around. The edges between triangles that belong to the result and those that do not are its outlines.

use super::super::array::room;
use super::super::dd::scalb;
use super::super::linalg::exponent;
use super::super::math::{cos, hypot, sin};
use super::super::NumError;
use super::boxes::Boxes;
use super::triangulate::Net;
use super::turn;
use crate::ErrorKind;
use std::cmp::Ordering;
use std::collections::HashMap;

/// What [`combine`] makes of two shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Combine {
    /// What is in one of them or in both.
    Join = 0,
    /// What is in both.
    Overlap = 1,
    /// What is in the first but not in the second.
    Subtract = 2,
    /// What is in one of them but not in both.
    Differ = 3,
}

/// What counts as inside where outlines cross or lie in each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(u32)]
pub enum Fill {
    /// What an odd number of outlines go around: an outline within another is a hole, whichever way round it goes.
    #[default]
    EvenOdd = 0,
    /// What is gone around more often in one direction than in the other, as in fonts: a hole goes the other way round than what it is in, and outlines that go the same way are joined.
    NonZero = 1,
}

/// What [`grow`] does at corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(u32)]
pub enum Corners {
    /// Arcs, so that the new outline is as far away at a corner as it is along the sides. They are made of short lines, which are off by less than a thousandth of the distance.
    #[default]
    Round = 0,
    /// The sides go on until they meet. Where that would be farther from the corner than four times the distance, it is cut off.
    Sharp = 1,
    /// A straight line from one side to the next.
    Cut = 2,
}

/// Two shapes combined: joined, subtracted, overlapped.
///
/// Each shape is a list of outlines, filled as with [`Fill::EvenOdd`]: an outline within another is a hole. What comes out are outlines that do not cross: counterclockwise (with y going up) around what is filled,
/// and clockwise around holes. Points on straight sides are left out. They can touch each other at corners.
///
/// ```
/// use brightkiln::num::geometry::{area, combine, Combine};
/// let wall = [[[0.0, 0.0], [10.0, 0.0], [10.0, 4.0], [0.0, 4.0]]];
/// let window = [[[3.0, 2.0], [5.0, 2.0], [5.0, 5.0], [3.0, 5.0]]];
/// let left = combine(&wall, &window, Combine::Subtract)?;
/// assert_eq!(left, [[[0.0, 0.0], [10.0, 0.0], [10.0, 4.0], [5.0, 4.0], [5.0, 2.0], [3.0, 2.0], [3.0, 4.0], [0.0, 4.0]]]);
/// assert_eq!(area(&combine(&wall, &window, Combine::Overlap)?), 4.0);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
///
/// It holds for any outlines, also such that share sides, touch or cross themselves, and never gives a shape with a crossing. Corners keep their numbers to the last digit, where that is possible; what is smaller
/// than about a millionth of a millionth of the whole can vanish.
pub fn combine<A: AsRef<[[f64; 2]]>, B: AsRef<[[f64; 2]]>>(
    a: &[A],
    b: &[B],
    how: Combine,
) -> Result<Vec<Vec<[f64; 2]>>, NumError> {
    let a = a.iter().map(|o| (o.as_ref(), 0));
    let all: Vec<(&[[f64; 2]], usize)> = a.chain(b.iter().map(|o| (o.as_ref(), 1))).collect();
    arrange(&all, |[a, b]| {
        let (a, b) = (a % 2 != 0, b % 2 != 0);
        match how {
            Combine::Join => a || b,
            Combine::Overlap => a && b,
            Combine::Subtract => a && !b,
            Combine::Differ => a != b,
        }
    })
}

/// Outlines that cross themselves and each other, made into ones that do not, around the same area. With [`Fill::NonZero`] it joins any number of shapes at once that all go the same way round.
///
/// ```
/// use brightkiln::num::geometry::{untangle, Fill};
/// // a bow tie is two triangles
/// let bow = [[[0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [0.0, 2.0]]];
/// let two = untangle(&bow, Fill::EvenOdd)?;
/// assert_eq!(two.len(), 2);
/// assert!(two.iter().all(|t| t.contains(&[1.0, 1.0]) && t.len() == 3));
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn untangle<O: AsRef<[[f64; 2]]>>(outlines: &[O], fill: Fill) -> Result<Vec<Vec<[f64; 2]>>, NumError> {
    let all: Vec<(&[[f64; 2]], usize)> = outlines.iter().map(|o| (o.as_ref(), 0)).collect();
    arrange(&all, |[a, _]| match fill {
        Fill::EvenOdd => a % 2 != 0,
        Fill::NonZero => a != 0,
    })
}

/// A shape made larger by a distance on all sides, or smaller if that is below 0: borders, room to move for a robot or a cutter, the space around walls.
///
/// The outlines are filled as with [`Fill::EvenOdd`]. Parts that grow into each other are joined, holes that close are gone, and so are parts that are too thin to shrink. The result is as that of [`combine`].
/// It is off by less than a thousandth of the distance, and where corners are sharp or cut and no two are closer together than that, only by rounding.
///
/// ```
/// use brightkiln::num::geometry::{area, grow, Corners};
/// let room = [[[0.0, 0.0], [6.0, 0.0], [6.0, 4.0], [0.0, 4.0]]];
/// assert_eq!(grow(&room, -1.0, Corners::Sharp)?, [[[1.0, 1.0], [5.0, 1.0], [5.0, 3.0], [1.0, 3.0]]]);
/// assert_eq!(area(&grow(&room, 1.0, Corners::Sharp)?), 48.0);
/// assert!((area(&grow(&room, 1.0, Corners::Round)?) - (44.0 + 3.1416)).abs() < 0.01);
/// assert!(grow(&room, -2.5, Corners::Sharp)?.is_empty());
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn grow<O: AsRef<[[f64; 2]]>>(outlines: &[O], by: f64, corners: Corners) -> Result<Vec<Vec<[f64; 2]>>, NumError> {
    if !by.is_finite() {
        return Err(NumError::invalid(format!("a shape grown by {by}")));
    }
    let mut shape = untangle(outlines, Fill::EvenOdd)?;
    if by == 0.0 {
        return Ok(shape);
    }
    // Curves of many short sides would cross themselves over and over where they bend more than the distance, so corners that make no difference to speak of go first.
    let before: usize = shape.iter().map(Vec::len).sum();
    for ring in &mut shape {
        let few = straight(ring.len(), 0, by.abs() * 1e-4, |i, j| [ring[i][0] - ring[j][0], ring[i][1] - ring[j][1]]);
        *ring = few.into_iter().map(|i| ring[i]).collect();
    }
    if shape.iter().map(Vec::len).sum::<usize>() < before {
        shape = untangle(&shape, Fill::EvenOdd)?;
    }
    // Each side moves out, and at the corners that open, the gap is filled; at the others, the line goes back to the corner. That line is the sum of the shape's outline and of a strip beside each side and a wedge at
    // each corner, so what it goes around more than 0 times is the shape with all of them, or without them.
    let mut lines: Vec<Vec<[f64; 2]>> = Vec::new();
    for ring in &shape {
        let n = ring.len();
        let out = |i: usize| {
            let (p, q) = (ring[i % n], ring[(i + 1) % n]);
            let d = [q[0] * 0.5 - p[0] * 0.5, q[1] * 0.5 - p[1] * 0.5];
            let long = hypot(d[0], d[1]);
            [d[1] / long, -d[0] / long]
        };
        let mut line = Vec::new();
        for i in 0..n {
            let (p, a, b) = (ring[i], out(i + n - 1), out(i));
            let at = |v: [f64; 2], by: f64| [p[0] + v[0] * by, p[1] + v[1] * by];
            line.try_reserve(80).map_err(|_| NumError::new(ErrorKind::Limit, "no memory for the larger shape"))?;
            line.push(at(a, by));
            let opens = match turn(ring[(i + n - 1) % n], p, ring[(i + 1) % n]) {
                Ordering::Greater => by > 0.0,
                Ordering::Less => by < 0.0,
                Ordering::Equal => false,
            };
            // the cosine and the sine of the angle between the two
            let (c, s) = (a[0] * b[0] + a[1] * b[1], a[0] * b[1] - a[1] * b[0]);
            if !opens {
                line.push(p);
            } else if corners == Corners::Sharp && 1.0 + c > 0.125 {
                // (the tip is by / cos(half the angle) away)
                line.push(at([a[0] + b[0], a[1] + b[1]], by / (1.0 + c)));
            } else if corners == Corners::Round {
                arc(a, c, s, |v| line.push(at(v, by)));
            }
            line.push(at(b, by));
        }
        lines.push(line);
    }
    if lines.iter().flatten().flatten().any(|x| !x.is_finite()) {
        return Err(NumError::invalid(format!("a shape grown by {by} is too large for numbers")));
    }
    let all: Vec<(&[[f64; 2]], usize)> = lines.iter().map(|o| (&o[..], 0)).collect();
    arrange(&all, |[a, _]| a > 0)
}

/// The directions between `a` and the one that is at an angle with the cosine `c` and the sine `s` from it, without the ends.
fn arc(a: [f64; 2], c: f64, s: f64, mut put: impl FnMut([f64; 2])) {
    // a step of 0.0875 is off by a thousandth in its middle
    const STEP: f64 = std::f64::consts::PI / 36.0;
    let way = if s < 0.0 { -1.0 } else { 1.0 };
    for k in 1..=36 {
        let angle = STEP * f64::from(k);
        let (x, y) = (cos(angle), sin(angle));
        // (is it past the end? the angle from it to the end is then below 0, or nearly)
        if k == 36 || s.abs() * x - c * y < 1e-3 && (c > -0.5 || k > 18) {
            break;
        }
        put([a[0] * x - a[1] * y * way, a[0] * y * way + a[1] * x]);
    }
}

/// The area within outlines that do not cross, such as those of [`combine`]: what goes counterclockwise counts, and what goes clockwise is taken away.
pub fn area<O: AsRef<[[f64; 2]]>>(outlines: &[O]) -> f64 {
    let one = |o: &[[f64; 2]]| {
        let Some(&from) = o.first() else { return 0.0 };
        let less = |p: [f64; 2]| [p[0] - from[0], p[1] - from[1]];
        o.windows(2)
            .map(|w| {
                let (p, q) = (less(w[0]), less(w[1]));
                p[0] * q[1] - p[1] * q[0]
            })
            .sum::<f64>()
    };
    outlines.iter().map(|o| one(o.as_ref())).sum::<f64>() / 2.0
}

/// Is a place inside outlines? [`Greater`](Ordering::Greater) inside, [`Less`](Ordering::Less) outside, and [`Equal`](Ordering::Equal) on a side or a corner. Outlines are filled as with [`Fill::EvenOdd`], and can
/// cross.
///
/// ```
/// use brightkiln::num::geometry::inside;
/// let field = [[[0.0, 0.0], [4.0, 0.0], [0.0, 3.0]]];
/// assert!(inside(&field, [1.0, 1.0]).is_gt() && inside(&field, [3.0, 3.0]).is_lt() && inside(&field, [2.0, 1.5]).is_eq());
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
///
/// It is exact, and looks at every side. A place that is not finite is outside.
pub fn inside<O: AsRef<[[f64; 2]]>>(outlines: &[O], at: [f64; 2]) -> Ordering {
    if !at.iter().all(|x| x.is_finite()) {
        return Ordering::Less;
    }
    let mut odd = false;
    for o in outlines {
        let o = o.as_ref();
        for (i, &a) in o.iter().enumerate() {
            let b = o[(i + 1) % o.len()];
            let (low, high) = if a[1] <= b[1] { (a, b) } else { (b, a) };
            if at[1] < low[1] || at[1] > high[1] || at[0] > a[0].max(b[0]) {
                continue;
            }
            if at[0] >= a[0].min(b[0]) {
                // (beside the whole of the side, or on it?)
                match turn(low, high, at) {
                    Ordering::Equal => return Ordering::Equal,
                    Ordering::Less => continue,
                    Ordering::Greater => {}
                }
            }
            // does a way to the right cross it?
            odd ^= low[1] <= at[1] && at[1] < high[1];
        }
    }
    if odd {
        Ordering::Greater
    } else {
        Ordering::Less
    }
}

/// So many bits has the number of a grid step, to each side of 0.
const BITS: i32 = 39;

/// A corner or a crossing: its place on the grid, and its own numbers.
#[derive(Clone, Copy)]
struct Spot {
    on: [i64; 2],
    own: [f64; 2],
}

/// The grid that corners are brought to.
struct Grid {
    middle: [f64; 2],
    step: i32,
    /// How many steps a point can be beside a straight side and still be on it: where crossings are rounded to the grid, they are off by one or so.
    off: f64,
}

impl Grid {
    fn new(outlines: &[(&[[f64; 2]], usize)]) -> Result<Grid, NumError> {
        let (mut low, mut high, mut most) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2], 0.0f64);
        for (k, (o, _)) in outlines.iter().enumerate() {
            for (i, p) in o.iter().enumerate() {
                for a in 0..2 {
                    if !p[a].is_finite() {
                        return Err(NumError::invalid(format!("corner {i} of outline {k} is {p:?}")));
                    }
                    (low[a], high[a], most) = (low[a].min(p[a]), high[a].max(p[a]), most.max(p[a].abs()));
                }
            }
        }
        if (0..2).all(|a| high[a] <= low[a]) {
            return Ok(Grid { middle: [0.0; 2], step: 0, off: 0.5 });
        }
        // (half of the smallest number there is would be 0)
        let wide = (0..2).fold(5e-324f64, |m, a| m.max(high[a] * 0.5 - low[a] * 0.5));
        // no finer than the numbers themselves are, so that each place on the grid is one
        let fine = exponent(wide) + 2 - BITS;
        let step = fine.max(exponent(most) - 52).max(-1074);
        let middle = [0, 1].map(|a| {
            let m = low[a] * 0.5 + high[a] * 0.5;
            scalb(scalb(m, -step).round(), step)
        });
        // (steps as large as those of the numbers can be what somebody meant)
        Ok(Grid { middle, step, off: if step > fine { 0.5 } else { 1.5 } })
    }

    fn on(&self, p: [f64; 2]) -> [i64; 2] {
        // (each half by itself, as the distance of two numbers could be larger than any)
        [0, 1].map(|a| (scalb(p[a], -self.step) - scalb(self.middle[a], -self.step)).round() as i64)
    }

    fn back(&self, on: [i64; 2]) -> [f64; 2] {
        [0, 1].map(|a| scalb(scalb(self.middle[a], -self.step) + on[a] as f64, self.step))
    }
}

/// A side: from and to, as places in the spots, and whose it is.
#[derive(Clone, Copy)]
struct Side {
    from: u32,
    to: u32,
    whose: usize,
}

fn less(a: [i64; 2], b: [i64; 2]) -> [i128; 2] {
    [i128::from(a[0] - b[0]), i128::from(a[1] - b[1])]
}

fn cross(a: [i128; 2], b: [i128; 2]) -> i128 {
    a[0] * b[1] - a[1] * b[0]
}

/// Where two sides cross, if they do that in the middle of both.
fn crossing(a: [Spot; 2], b: [Spot; 2]) -> Option<Spot> {
    let (u, v) = (less(a[1].on, a[0].on), less(b[1].on, b[0].on));
    let (p, q) = (cross(u, less(b[0].on, a[0].on)), cross(u, less(b[1].on, a[0].on)));
    let (r, s) = (cross(v, less(a[0].on, b[0].on)), cross(v, less(a[1].on, b[0].on)));
    if p.signum() * q.signum() != -1 || r.signum() * s.signum() != -1 {
        return None;
    }
    // so far along a: r / (r - s)
    let (mut part, mut all) = (r, r - s);
    if all < 0 {
        (part, all) = (-part, -all);
    }
    let on = [0, 1].map(|i| a[0].on[i] + (2 * u[i] * part + all).div_euclid(2 * all) as i64);
    // from the nearer end
    let (from, to, t) = if 2 * part <= all {
        (a[0], a[1], part as f64 / all as f64)
    } else {
        (a[1], a[0], (all - part) as f64 / all as f64)
    };
    let own = [0, 1].map(|i| {
        (from.own[i] * (1.0 - t) + to.own[i] * t).clamp(from.own[i].min(to.own[i]), from.own[i].max(to.own[i]))
    });
    Some(Spot { on, own })
}

/// Does a side run through the square of a grid point? The square's right and upper edge are not part of it.
fn through(a: [i64; 2], b: [i64; 2], q: [i64; 2]) -> bool {
    if (0..2).any(|i| a[i].max(b[i]) < q[i] || a[i].min(b[i]) > q[i]) {
        return false;
    }
    let (d, e) = (less(b, a), less(q, a));
    let middle = 2 * cross(d, e);
    // the corners of the square: how far each is from the line
    let (x, y) = (d[1], d[0]);
    let corner = [middle + x - y, middle - x - y, middle + x + y, middle - x + y];
    let (more, fewer) = (corner.iter().filter(|c| **c > 0).count(), corner.iter().filter(|c| **c < 0).count());
    // (the first is the lower left one, the only one that belongs to it)
    (more > 0 && fewer > 0) || corner[0] == 0
}

/// Cuts sides at all crossings and gives the outlines of what `counts` says yes to: for how often the sides of the first shape go around it counterclockwise, and those of the second.
fn arrange(
    outlines: &[(&[[f64; 2]], usize)],
    counts: impl Fn([i64; 2]) -> bool,
) -> Result<Vec<Vec<[f64; 2]>>, NumError> {
    let full = |_| NumError::new(ErrorKind::Limit, "no memory for all the crossings of these outlines");
    let grid = Grid::new(outlines)?;
    let many = outlines.iter().fold(0usize, |n, o| n.saturating_add(o.0.len()));
    if many > (u32::MAX / 16) as usize {
        return Err(NumError::new(ErrorKind::Limit, format!("{many} corners are too many")));
    }
    // the squares with something in them, each once, with the numbers of the first corner in it
    let mut spots: Vec<Spot> = room(many)?;
    let mut places: HashMap<[i64; 2], u32> = HashMap::new();
    places.try_reserve(many).map_err(full)?;
    let mut sides: Vec<Side> = room(many)?;
    for (o, whose) in outlines {
        let mut last = None;
        let mut first = None;
        for p in *o {
            let on = grid.on(*p);
            let i = *places.entry(on).or_insert_with(|| {
                spots.push(Spot { on, own: *p });
                spots.len() as u32 - 1
            });
            if let Some(from) = last.replace(i).filter(|l| *l != i) {
                sides.push(Side { from, to: i, whose: *whose });
            }
            first = first.or(Some(i));
        }
        if let (Some(from), Some(to)) = (last, first) {
            if from != to {
                sides.push(Side { from, to, whose: *whose });
            }
        }
    }
    let box_of = |s: &Side, spots: &[Spot]| {
        let (a, b) = (spots[s.from as usize].on, spots[s.to as usize].on);
        [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]
    };
    // where they cross
    let corners = spots.len();
    let mut boxes = room(sides.len())?;
    boxes.extend(sides.iter().map(|s| box_of(s, &spots)));
    let tree = Boxes::new(boxes)?;
    for (i, s) in sides.iter().enumerate() {
        let a = [spots[s.from as usize], spots[s.to as usize]];
        tree.meet(box_of(s, &spots[..corners]), |j| {
            if j <= i {
                return Ok(());
            }
            let b = [spots[sides[j].from as usize], spots[sides[j].to as usize]];
            if let Some(new) = crossing(a, b) {
                places.try_reserve(1).map_err(full)?;
                spots.try_reserve(1).map_err(full)?;
                places.entry(new.on).or_insert_with(|| {
                    spots.push(new);
                    spots.len() as u32 - 1
                });
            }
            Ok(())
        })?;
    }
    if spots.len() > (u32::MAX / 8) as usize {
        return Err(NumError::new(ErrorKind::Limit, format!("{} corners and crossings are too many", spots.len())));
    }
    // each side from square to square
    let mut boxes = room(spots.len())?;
    boxes.extend(spots.iter().map(|s| [s.on[0], s.on[1], s.on[0], s.on[1]]));
    let tree = Boxes::new(boxes)?;
    let mut pieces: Vec<([usize; 2], [i64; 2])> = Vec::new();
    let mut known: HashMap<[usize; 2], usize> = HashMap::new();
    let mut on: Vec<(i128, usize)> = Vec::new();
    for s in &sides {
        let (a, b) = (spots[s.from as usize].on, spots[s.to as usize].on);
        let [x0, y0, x1, y1] = box_of(s, &spots);
        let d = less(b, a);
        on.clear();
        tree.meet([x0 - 1, y0 - 1, x1 + 1, y1 + 1], |j| {
            let q = spots[j].on;
            if through(a, b, q) {
                let e = less(q, a);
                on.try_reserve(1).map_err(full)?;
                on.push((d[0] * e[0] + d[1] * e[1], j));
            }
            Ok(())
        })?;
        on.sort_unstable();
        for w in on.windows(2) {
            let (p, q) = (w[0].1, w[1].1);
            let (way, by) = if p < q { ([p, q], 1) } else { ([q, p], -1) };
            pieces.try_reserve(1).map_err(full)?;
            known.try_reserve(1).map_err(full)?;
            let k = *known.entry(way).or_insert_with(|| {
                pieces.push((way, [0; 2]));
                pieces.len() - 1
            });
            pieces[k].1[s.whose] += by;
        }
    }
    pieces.retain(|p| p.1 != [0; 2]);
    drop((known, places, tree));
    // triangles between them
    let mut points: Vec<[f64; 2]> = room(spots.len())?;
    points.extend(spots.iter().map(|s| s.on.map(|x| x as f64)));
    let mut net = Net::new(&points)?;
    net.fix(pieces.iter().map(|p| p.0))
        .map_err(|_| NumError::new(ErrorKind::Limit, "these outlines are too close together"))?;
    let inside = net.around(
        |e, by| {
            let (way, w) = pieces[by];
            if e == way[0] {
                w
            } else {
                w.map(|w| -w)
            }
        },
        counts,
    )?;
    // The corners' own numbers, if the triangles stay as they are with them: then nothing can cross. Where one would not, its corners take those of the grid.
    let mut own: Vec<[f64; 2]> = room(spots.len())?;
    own.extend(spots.iter().map(|s| s.own));
    let mut moved = true;
    while moved {
        moved = false;
        for c in net.all() {
            if turn(own[c[0]], own[c[1]], own[c[2]]) != Ordering::Greater {
                for i in c {
                    let to = grid.back(spots[i].on);
                    moved |= own[i] != to;
                    own[i] = to;
                }
            }
        }
    }
    let rings = net.rings(&inside);
    let mut all: Vec<Vec<[f64; 2]>> = Vec::new();
    for ring in &rings {
        let on = |i: usize| spots[ring[i]].on;
        let first = (0..ring.len()).min_by_key(|i| on(*i)).unwrap_or(0);
        let few = straight(ring.len(), first, grid.off, |i, j| less(on(i), on(j)).map(|x| x as f64));
        if few.len() > 2 {
            all.push(few.into_iter().map(|i| own[ring[i]]).collect());
        }
    }
    // without the points on straight sides, could anything cross?
    let mut flat: Vec<[f64; 2]> = room(all.iter().map(Vec::len).sum())?;
    flat.extend(all.iter().flatten());
    let mut from = 0;
    let mut edges: Vec<[usize; 2]> = room(flat.len())?;
    for o in &all {
        edges.extend((0..o.len()).map(|i| [from + i, from + (i + 1) % o.len()]));
        from += o.len();
    }
    if Net::new(&flat)?.fix(edges.into_iter()).is_err() {
        all = rings.iter().map(|r| r.iter().map(|i| own[*i]).collect()).collect();
    }
    Ok(all)
}

/// The corners of a ring that are needed: those left out are no more than `off` from the line between the ones before and after. `less` gives the way from its second corner to its first.
fn straight(n: usize, first: usize, off: f64, less: impl Fn(usize, usize) -> [f64; 2]) -> Vec<usize> {
    let mut keep = vec![first];
    let mut last = first;
    // the directions from the last corner kept in which all since then are near the line, as slopes beside the way to the first of them, and how far that goes
    let mut way: Option<([f64; 2], f64, f64, f64)> = None;
    let beside = |u: [f64; 2], v: [f64; 2]| (v[0] * u[0] + v[1] * u[1], u[0] * v[1] - u[1] * v[0]);
    for i in first + 1..=first + n {
        let mut v = less(i % n, last % n);
        if let Some((u, low, high, far)) = way {
            let (along, aside) = beside(u, v);
            if along > far && (low..=high).contains(&(aside / along)) {
                way = Some((u, low.max((aside - off) / along), high.min((aside + off) / along), along));
                continue;
            }
            keep.push((i - 1) % n);
            last = i - 1;
            v = less(i % n, last % n);
        }
        let long = (v[0] * v[0] + v[1] * v[1]).sqrt();
        let u = [v[0] / long, v[1] / long];
        way = Some((u, -off / long, off / long, long));
    }
    keep
}
