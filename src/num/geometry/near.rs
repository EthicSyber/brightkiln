//! Nearest neighbours, by a tree of boxes that hold points.

use super::super::array::room;
use super::super::dd::scalb;
use super::super::linalg::exponent;
use super::super::math::hypot;
use super::super::NumError;
use crate::ErrorKind;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

/// So many points are looked through one by one.
const FEW: usize = 8;
/// The largest number of the points is brought to this power of two: squares of it do not overflow, and squares of differences that are 280 digits smaller do not vanish.
const TOP: i32 = 400;
/// A place farther away than this power of two is at the same distance from all points to the last digit.
const FAR: i32 = TOP + 60;
/// The square of a distance that is less than this may have lost digits.
const LOST: f64 = 1e-280;

/// A point that was found, from [`Neighbours`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    /// Its place in the points.
    pub index: usize,
    /// How far away it is.
    pub distance: f64,
}

/// Points on a plane, in space or in more dimensions, sorted so that the nearest ones to a place are found without looking at all of them: among a million, in a few microseconds.
///
/// ```
/// use brightkiln::num::geometry::Neighbours;
/// let wells = Neighbours::new(&[[0.0, 0.0], [3.0, 1.0], [2.0, 5.0], [7.0, 2.0]])?;
/// let near = wells.nearest([6.0, 2.0]).unwrap();
/// assert_eq!((near.index, near.distance), (3, 1.0));
/// let two: Vec<usize> = wells.nearest_few([0.0, 0.0], 2)?.iter().map(|n| n.index).collect();
/// assert_eq!(two, [0, 1]);
/// assert_eq!(wells.within([2.0, 2.0], 3.0)?.len(), 3);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
///
/// What it finds is what looking at every point would find, and points at the same distance come in the order of their places. Nothing is near a place that is not finite.
///
/// In many dimensions, some twenty or more, nearly all points have to be looked at, and it is no quicker than that.
#[derive(Clone, Debug)]
pub struct Neighbours<const N: usize>(Tree);

impl<const N: usize> Neighbours<N> {
    /// Sorts the points, which it keeps a copy of.
    pub fn new(points: &[[f64; N]]) -> Result<Self, NumError> {
        let mut all = room(points.len().saturating_mul(N))?;
        all.extend(points.iter().flatten());
        Ok(Neighbours(Tree::new(all, N, points.len())?))
    }

    /// How many points there are.
    pub fn len(&self) -> usize {
        self.0.places.len()
    }

    /// Are there none?
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The nearest point. `None` if there is none.
    pub fn nearest(&self, to: [f64; N]) -> Option<Near> {
        self.0.nearest(&to, 1).ok()?.first().copied()
    }

    /// The `many` nearest points, the nearest first; all of them, if there are no more.
    pub fn nearest_few(&self, to: [f64; N], many: usize) -> Result<Vec<Near>, NumError> {
        self.0.nearest(&to, many)
    }

    /// All points that are at most `radius` away, the nearest first.
    pub fn within(&self, to: [f64; N], radius: f64) -> Result<Vec<Near>, NumError> {
        self.0.within(&to, radius)
    }

    /// All pairs of points that are at most `radius` apart, each with its lower place first, in order.
    ///
    /// ```
    /// use brightkiln::num::geometry::Neighbours;
    /// let balls = Neighbours::new(&[[0.0, 0.0], [5.0, 0.0], [0.5, 0.5], [5.0, 0.9]])?;
    /// assert_eq!(balls.pairs(1.0)?, [[0, 2], [1, 3]]);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn pairs(&self, radius: f64) -> Result<Vec<[usize; 2]>, NumError> {
        self.0.pairs(radius)
    }
}

/// A box of points, and how it is cut in two. Its first part is the next one in the list.
#[derive(Clone, Debug)]
struct Node {
    /// Which of the points it has, in the order of the tree.
    from: usize,
    to: usize,
    /// Where its second part is; 0 if it is not cut.
    second: usize,
    /// Across which axis, where the first part ends, and where the second begins.
    axis: usize,
    ends: f64,
    begins: f64,
}

/// The tree, for any number of dimensions.
#[derive(Clone, Debug)]
pub(crate) struct Tree {
    dims: usize,
    /// The points in the order of the tree, times 2 to the power `scale`, so that the largest is about 2 to the power [`TOP`].
    numbers: Vec<f64>,
    places: Vec<usize>,
    nodes: Vec<Node>,
    scale: i32,
}

/// A place that is looked for.
struct Place {
    /// In the tree's units.
    at: Vec<f64>,
    /// It is so far away that it was moved nearer.
    moved: bool,
}

/// What collects points: whether it wants one whose distance has this square, and takes one.
trait Takes {
    fn wants(&self, square: f64) -> bool;
    fn take(&mut self, found: Found) -> Result<(), NumError>;
}

/// The nearest few, the worst of them on top of a heap.
struct Few {
    best: BinaryHeap<Found>,
    many: usize,
}

/// A distance's square and a point's place, in that order, and where the tree has it. (No square is NaN.)
#[derive(PartialEq)]
struct Found(f64, usize, usize);

impl Eq for Found {}

impl Ord for Found {
    fn cmp(&self, o: &Found) -> Ordering {
        self.0.total_cmp(&o.0).then(self.1.cmp(&o.1))
    }
}

impl PartialOrd for Found {
    fn partial_cmp(&self, o: &Found) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl Takes for Few {
    fn wants(&self, square: f64) -> bool {
        self.best.len() < self.many || self.best.peek().is_some_and(|worst| square <= worst.0)
    }

    fn take(&mut self, new: Found) -> Result<(), NumError> {
        if self.best.len() < self.many {
            self.best.push(new);
        } else if let Some(mut worst) = self.best.peek_mut() {
            if new < *worst {
                *worst = new;
            }
        }
        Ok(())
    }
}

/// All within a distance.
struct Within {
    found: Vec<Found>,
    radius: f64,
}

impl Takes for Within {
    fn wants(&self, square: f64) -> bool {
        square.sqrt() <= self.radius
    }

    fn take(&mut self, new: Found) -> Result<(), NumError> {
        more(&mut self.found)?;
        self.found.push(new);
        Ok(())
    }
}

fn more<T>(all: &mut Vec<T>) -> Result<(), NumError> {
    let n = all.len();
    if n == all.capacity() {
        let full = |_| NumError::new(ErrorKind::Limit, format!("there is no memory for more than {n} points"));
        all.try_reserve(n.max(16)).map_err(full)?;
    }
    Ok(())
}

impl Tree {
    /// `numbers` has those of one point after the other.
    pub(crate) fn new(numbers: Vec<f64>, dims: usize, many: usize) -> Result<Tree, NumError> {
        let largest = numbers.iter().fold(0.0f64, |m, x| m.max(x.abs()));
        if let Some(i) = numbers.iter().position(|x| !x.is_finite()) {
            return Err(NumError::invalid(format!("point {} has the number {}", i / dims, numbers[i])));
        }
        let scale = if largest == 0.0 { 0 } else { TOP - 1 - exponent(largest) };
        let mut places = room(many)?;
        places.extend(0..many);
        let mut tree = Tree { dims, numbers: Vec::new(), places, nodes: room(many / FEW * 2 + 2)?, scale };
        tree.cut(&numbers, 0, many);
        let mut sorted = room(numbers.len())?;
        for p in &tree.places {
            sorted.extend(numbers[p * dims..(p + 1) * dims].iter().map(|x| scalb(*x, scale)));
        }
        tree.numbers = sorted;
        Ok(tree)
    }

    fn cut(&mut self, numbers: &[f64], from: usize, to: usize) {
        let (dims, me) = (self.dims, self.nodes.len());
        self.nodes.push(Node { from, to, second: 0, axis: 0, ends: 0.0, begins: 0.0 });
        if to - from <= FEW || dims == 0 {
            return;
        }
        let of = |p: usize, axis: usize| numbers[p * dims + axis];
        // across the longest side, in the middle of the points
        let long = |axis: usize| {
            let all = self.places[from..to].iter().map(|p| of(*p, axis));
            let (low, high) = all.fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), x| (l.min(x), h.max(x)));
            high * 0.5 - low * 0.5
        };
        let axis = (0..dims).map(|a| (long(a), a)).fold((-1.0, 0), |m, a| if a.0 > m.0 { a } else { m }).1;
        let middle = from + (to - from) / 2;
        self.places[from..to].select_nth_unstable_by(middle - from, |p, q| of(*p, axis).total_cmp(&of(*q, axis)));
        let ends = self.places[from..middle].iter().fold(f64::NEG_INFINITY, |m, p| m.max(of(*p, axis)));
        let begins = of(self.places[middle], axis);
        self.cut(numbers, from, middle);
        let second = self.nodes.len();
        self.cut(numbers, middle, to);
        let scale = self.scale;
        let node = &mut self.nodes[me];
        (node.second, node.axis, node.ends, node.begins) = (second, axis, scalb(ends, scale), scalb(begins, scale));
    }

    fn place(&self, to: &[f64]) -> Option<Place> {
        if to.len() != self.dims || to.iter().any(|x| !x.is_finite()) {
            return None;
        }
        let at: Vec<f64> = to.iter().map(|x| scalb(*x, self.scale)).collect();
        let far = scalb(1.0, FAR);
        let moved = at.iter().any(|x| x.abs() > far);
        Some(Place { at: at.into_iter().map(|x| x.clamp(-far, far)).collect(), moved })
    }

    /// Looks through the box `node`, if what collects still wants something from there. `gaps` is how far the place is from the box along each axis.
    ///
    /// The gap is never more than the distance of a point in the box along that axis, also after rounding, and the squares are added up in the same order; so no point is missed by a last digit.
    fn search(&self, node: usize, to: &[f64], gaps: &mut [f64], takes: &mut impl Takes) -> Result<(), NumError> {
        let n = &self.nodes[node];
        if n.second == 0 {
            for i in n.from..n.to {
                let p = &self.numbers[i * self.dims..(i + 1) * self.dims];
                let square = p.iter().zip(to).map(|(p, t)| (p - t) * (p - t)).sum();
                if takes.wants(square) {
                    takes.take(Found(square, self.places[i], i))?;
                }
            }
            return Ok(());
        }
        let x = to[n.axis];
        let parts = [(node + 1, x - n.ends), (n.second, n.begins - x)];
        // the nearer one first
        for (part, gap) in if parts[0].1 <= parts[1].1 { parts } else { [parts[1], parts[0]] } {
            let was = gaps[n.axis];
            gaps[n.axis] = was.max(gap);
            if takes.wants(gaps.iter().map(|g| g * g).sum()) {
                self.search(part, to, gaps, takes)?;
            }
            gaps[n.axis] = was;
        }
        Ok(())
    }

    /// How far the tree's point `i` is from a place, in the units of the points.
    fn distance(&self, i: usize, to: &[f64]) -> f64 {
        let p = &self.numbers[i * self.dims..(i + 1) * self.dims];
        p.iter().zip(to).fold(0.0, |d, (p, t)| hypot(d, scalb(*p, -self.scale) - t))
    }

    /// The points that were found, the nearest first.
    fn list(&self, mut found: Vec<Found>, place: &Place, to: &[f64]) -> Result<Vec<Near>, NumError> {
        found.sort_unstable();
        let mut all = room(found.len())?;
        all.extend(found.into_iter().map(|Found(square, index, i)| {
            let lost = place.moved || square < LOST;
            let distance = if lost { self.distance(i, to) } else { scalb(square.sqrt(), -self.scale) };
            Near { index, distance }
        }));
        Ok(all)
    }

    pub(crate) fn nearest(&self, to: &[f64], many: usize) -> Result<Vec<Near>, NumError> {
        let Some(place) = self.place(to).filter(|_| many > 0) else { return Ok(Vec::new()) };
        let mut few = Few { best: room(many.min(self.places.len()))?.into(), many };
        self.search(0, &place.at, &mut vec![0.0; self.dims], &mut few)?;
        self.list(few.best.into_vec(), &place, to)
    }

    pub(crate) fn within(&self, to: &[f64], radius: f64) -> Result<Vec<Near>, NumError> {
        let mut within = Within { found: Vec::new(), radius: self.radius(radius)? };
        let Some(place) = self.place(to) else { return Ok(Vec::new()) };
        if place.moved {
            for (i, p) in self.places.iter().enumerate().filter(|(i, _)| self.distance(*i, to) <= radius) {
                within.take(Found(0.0, *p, i))?;
            }
        } else {
            self.search(0, &place.at, &mut vec![0.0; self.dims], &mut within)?;
        }
        self.list(within.found, &place, to)
    }

    /// A radius in the tree's units.
    fn radius(&self, radius: f64) -> Result<f64, NumError> {
        if radius.is_nan() || radius < 0.0 {
            return Err(NumError::invalid(format!("points within {radius}")));
        }
        Ok(scalb(radius, self.scale))
    }

    pub(crate) fn pairs(&self, radius: f64) -> Result<Vec<[usize; 2]>, NumError> {
        let radius = self.radius(radius)?;
        let mut all: Vec<[usize; 2]> = Vec::new();
        let mut within = Within { found: Vec::new(), radius };
        let mut gaps = vec![0.0; self.dims];
        for (i, place) in self.places.iter().enumerate() {
            within.found.clear();
            self.search(0, &self.numbers[i * self.dims..(i + 1) * self.dims], &mut gaps, &mut within)?;
            for Found(_, other, _) in &within.found {
                if other > place {
                    more(&mut all)?;
                    all.push([*place, *other]);
                }
            }
        }
        all.sort_unstable();
        Ok(all)
    }
}
