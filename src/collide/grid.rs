//! The broad phase: a sparse uniform grid of shapes, with area, point and shape queries, overlapping pairs,
//! raycasts and swept casts.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use super::cast::CastHit;
use super::ray::RayHit;
use super::shape::{Aabb, Shape};
use super::{collide, overlaps, Contact, Vec2};

/// Names a shape in a [`SpatialGrid`]. Ids count up from 1 in the order shapes are inserted and are never reused
/// by the same grid, so sorting by id is insertion order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShapeId(pub u32);

impl ShapeId {
    /// The number inside.
    pub fn get(self) -> u32 {
        self.0
    }
}

/// Why a grid could not be made or a shape could not be inserted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridError {
    /// The cell size is not a finite number above 0.
    BadCellSize,
    /// The shape has a coordinate (or radius) that is infinite or NaN.
    NonFinite,
    /// Every id has been handed out (after about four billion inserts).
    OutOfIds,
}

impl fmt::Display for GridError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            GridError::BadCellSize => "the cell size must be a finite number above 0",
            GridError::NonFinite => "the shape is not finite",
            GridError::OutOfIds => "the grid has run out of shape ids",
        })
    }
}

impl std::error::Error for GridError {}

/// Every layer: the default mask, and a mask that matches everything.
pub const ALL_LAYERS: u32 = u32::MAX;

/// The layer a shape is on until [`SpatialGrid::set_layers`] changes it.
pub const DEFAULT_LAYER: u32 = 1;

/// Which shapes a filtered query, cast or slide looks at (see [`SpatialGrid::accepts`]).
///
/// The default ignores nothing and matches every layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryFilter {
    /// A shape to pass through: the moving or asking shape itself. Its own mask is applied as well, so querying
    /// "as" a shape follows that shape's layers.
    pub ignore: Option<ShapeId>,
    /// Only shapes on a layer in this mask (`shape.layer & mask != 0`) are looked at.
    pub mask: u32,
}

impl Default for QueryFilter {
    fn default() -> QueryFilter {
        QueryFilter { ignore: None, mask: ALL_LAYERS }
    }
}

impl QueryFilter {
    /// Ignores nothing, matches every layer.
    pub fn new() -> QueryFilter {
        QueryFilter::default()
    }

    /// The same filter, passing through `id` (and applying its mask).
    pub fn ignoring(self, id: ShapeId) -> QueryFilter {
        QueryFilter { ignore: Some(id), ..self }
    }

    /// The same filter with `mask` as its mask.
    pub fn with_mask(self, mask: u32) -> QueryFilter {
        QueryFilter { mask, ..self }
    }
}

/// Shapes covering more cells than this are kept on a list every query checks instead.
const MAX_CELLS: i64 = 64;

/// How much [`broad`] pads a box, relative to the size of its coordinates (plus that much absolutely).
const BROAD_PAD: f32 = 1.0e-5;

/// `b` grown by a hair: the exact tests compare squared distances and products in `f32`, which can round to
/// "touching" for shapes a few ulps apart (or a gap below about 1e-19, whose square is 0), just outside their exact
/// bounding boxes. Filing and picking candidates by padded boxes keeps the grid giving the same answers as testing
/// every shape; the exact tests still decide.
fn broad(b: &Aabb) -> Aabb {
    let scale = b.min.x.abs().max(b.min.y.abs()).max(b.max.x.abs()).max(b.max.y.abs());
    let m = BROAD_PAD * (1.0 + scale);
    let pad = Vec2::new(m, m);
    Aabb { min: b.min - pad, max: b.max + pad }
}

/// Cell coordinates further out than this are treated as oversized too (keeps the arithmetic in range).
const MAX_CELL_COORD: f32 = 1.0e9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CellRange {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

#[derive(Clone, Debug)]
struct Entry {
    shape: Shape,
    aabb: Aabb,
    /// `aabb` padded by [`broad`]: what the shape is filed under and what candidates are picked by.
    broad: Aabb,
    user_data: u64,
    /// The layers the shape is on, and the layers it collides with.
    layer: u32,
    mask: u32,
    /// The cells it is filed in, or `None` when oversized.
    cells: Option<CellRange>,
}

/// A broad phase for many shapes: a sparse grid of square cells, each listing the shapes whose bounding boxes
/// touch it. Pick a cell size around twice a typical shape's size; shapes far bigger than a cell still work (a
/// shape covering more than 64 cells goes on a short list that every query checks).
///
/// Every list it returns is sorted by id, and the same calls give the same results bit for bit (see the
/// [module docs](super)).
#[derive(Clone, Debug)]
pub struct SpatialGrid {
    cell: f32,
    next_id: u32,
    entries: BTreeMap<ShapeId, Entry>,
    cells: HashMap<(i32, i32), Vec<ShapeId>>,
    oversized: Vec<ShapeId>,
}

fn finite_shape(s: &Shape) -> bool {
    let core = s.core();
    core.r.is_finite() && core.points().iter().all(|p| p.is_finite())
}

impl SpatialGrid {
    /// An empty grid with square cells `cell_size` wide.
    pub fn new(cell_size: f32) -> Result<SpatialGrid, GridError> {
        if !(cell_size.is_finite() && cell_size > 0.0) {
            return Err(GridError::BadCellSize);
        }
        Ok(SpatialGrid {
            cell: cell_size,
            next_id: 1,
            entries: BTreeMap::new(),
            cells: HashMap::new(),
            oversized: Vec::new(),
        })
    }

    /// The cell size.
    pub fn cell_size(&self) -> f32 {
        self.cell
    }

    /// How many shapes are in the grid.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the grid holds no shapes.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Removes every shape. Ids are still not reused.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.cells.clear();
        self.oversized.clear();
    }

    /// Adds a shape with a number of the caller's choosing (an entity index, say) and returns its id.
    pub fn insert(&mut self, shape: Shape, user_data: u64) -> Result<ShapeId, GridError> {
        if !finite_shape(&shape) {
            return Err(GridError::NonFinite);
        }
        if self.next_id == u32::MAX {
            return Err(GridError::OutOfIds);
        }
        let id = ShapeId(self.next_id);
        self.next_id += 1;
        let aabb = shape.aabb();
        let broad = broad(&aabb);
        let cells = self.range(&broad);
        self.file(id, cells);
        self.entries.insert(id, Entry { shape, aabb, broad, user_data, layer: DEFAULT_LAYER, mask: ALL_LAYERS, cells });
        Ok(id)
    }

    /// Replaces the shape with id `id` (to move, turn or resize it). False, changing nothing, if there is no such
    /// shape or the new one is not finite.
    pub fn set_shape(&mut self, id: ShapeId, shape: Shape) -> bool {
        if !finite_shape(&shape) || !self.entries.contains_key(&id) {
            return false;
        }
        let aabb = shape.aabb();
        let broad = broad(&aabb);
        let cells = self.range(&broad);
        let old = self.entries[&id].cells;
        if old != cells {
            self.unfile(id, old);
            self.file(id, cells);
        }
        let e = self.entries.get_mut(&id).expect("checked above");
        e.shape = shape;
        e.aabb = aabb;
        e.broad = broad;
        e.cells = cells;
        true
    }

    /// Moves the shape with id `id` by `d`. False if there is no such shape or the result is not finite.
    pub fn translate(&mut self, id: ShapeId, d: Vec2) -> bool {
        match self.entries.get(&id) {
            Some(e) => {
                let s = e.shape.translated(d);
                self.set_shape(id, s)
            }
            None => false,
        }
    }

    /// Takes the shape with id `id` out of the grid and returns it.
    pub fn remove(&mut self, id: ShapeId) -> Option<Shape> {
        let e = self.entries.remove(&id)?;
        self.unfile(id, e.cells);
        Some(e.shape)
    }

    /// The shape with id `id`.
    pub fn get(&self, id: ShapeId) -> Option<&Shape> {
        self.entries.get(&id).map(|e| &e.shape)
    }

    /// The number given with the shape when it was inserted (or set since).
    pub fn user_data(&self, id: ShapeId) -> Option<u64> {
        self.entries.get(&id).map(|e| e.user_data)
    }

    /// Changes a shape's number; false if there is no such shape.
    pub fn set_user_data(&mut self, id: ShapeId, user_data: u64) -> bool {
        match self.entries.get_mut(&id) {
            Some(e) => {
                e.user_data = user_data;
                true
            }
            None => false,
        }
    }

    /// Puts a shape on the layers `layer` (a bit set; usually one bit) and makes it collide only with shapes on a
    /// layer in `mask`. New shapes are on [`DEFAULT_LAYER`] with mask [`ALL_LAYERS`]. False if there is no such
    /// shape.
    ///
    /// [`pairs`](Self::pairs) and [`contacts`](Self::contacts) report two shapes only when each one's mask holds a
    /// layer of the other; filtered queries use a [`QueryFilter`].
    pub fn set_layers(&mut self, id: ShapeId, layer: u32, mask: u32) -> bool {
        match self.entries.get_mut(&id) {
            Some(e) => {
                e.layer = layer;
                e.mask = mask;
                true
            }
            None => false,
        }
    }

    /// A shape's `(layer, mask)`.
    pub fn layers(&self, id: ShapeId) -> Option<(u32, u32)> {
        self.entries.get(&id).map(|e| (e.layer, e.mask))
    }

    /// Whether `filter` lets a query look at shape `id`: it is not the ignored shape, and it is on a layer in the
    /// filter's mask and in the ignored shape's mask (when that shape is in the grid). False for an unknown id.
    pub fn accepts(&self, filter: &QueryFilter, id: ShapeId) -> bool {
        let Some(e) = self.entries.get(&id) else {
            return false;
        };
        let mut mask = filter.mask;
        if let Some(own) = filter.ignore {
            if own == id {
                return false;
            }
            if let Some(o) = self.entries.get(&own) {
                mask &= o.mask;
            }
        }
        e.layer & mask != 0
    }

    /// Whether two shapes may collide by their layers: each one's mask holds a layer of the other. False if
    /// either is unknown.
    pub fn layers_match(&self, a: ShapeId, b: ShapeId) -> bool {
        match (self.entries.get(&a), self.entries.get(&b)) {
            (Some(x), Some(y)) => x.mask & y.layer != 0 && y.mask & x.layer != 0,
            _ => false,
        }
    }

    /// As [`query_shape`](Self::query_shape), looking only at shapes `filter` [accepts](Self::accepts).
    pub fn query_shape_with(&self, shape: &Shape, filter: &QueryFilter) -> Vec<ShapeId> {
        self.query_shape_filtered(shape, |id| self.accepts(filter, id))
    }

    /// As [`query_point`](Self::query_point), looking only at shapes `filter` accepts.
    pub fn query_point_with(&self, p: Vec2, filter: &QueryFilter) -> Vec<ShapeId> {
        let mut out = self.query_point(p);
        out.retain(|&id| self.accepts(filter, id));
        out
    }

    /// As [`raycast`](Self::raycast), looking only at shapes `filter` accepts.
    pub fn raycast_with(&self, from: Vec2, to: Vec2, filter: &QueryFilter) -> Option<(ShapeId, RayHit)> {
        self.raycast_filtered(from, to, |id| self.accepts(filter, id))
    }

    /// As [`cast`](Self::cast), looking only at shapes `filter` accepts.
    pub fn cast_with(&self, shape: &Shape, motion: Vec2, filter: &QueryFilter) -> Option<(ShapeId, CastHit)> {
        self.cast_filtered(shape, motion, |id| self.accepts(filter, id))
    }

    /// Every shape with its id, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (ShapeId, &Shape)> + '_ {
        self.entries.iter().map(|(id, e)| (*id, &e.shape))
    }

    /// The shapes whose bounding boxes touch `area` (a quick, rough test).
    pub fn query_aabb(&self, area: &Aabb) -> Vec<ShapeId> {
        let mut out = self.candidates(area);
        out.retain(|id| self.entries[id].aabb.overlaps(area));
        out
    }

    /// The shapes that overlap `shape` (touching counts).
    pub fn query_shape(&self, shape: &Shape) -> Vec<ShapeId> {
        self.query_shape_filtered(shape, |_| true)
    }

    /// As [`query_shape`](Self::query_shape), leaving out shapes for which `filter` returns false.
    pub fn query_shape_filtered(&self, shape: &Shape, mut filter: impl FnMut(ShapeId) -> bool) -> Vec<ShapeId> {
        let mut out = self.near(&shape.aabb());
        out.retain(|&id| filter(id) && overlaps(shape, &self.entries[&id].shape));
        out
    }

    /// The shapes holding the point `p` (the boundary counts).
    pub fn query_point(&self, p: Vec2) -> Vec<ShapeId> {
        let mut out = self.near(&Aabb { min: p, max: p });
        out.retain(|&id| self.entries[&id].shape.contains_point(p));
        out
    }

    /// What `f` gives for a shape that `filter` accepts and that comes within `distance` of `p`: its first `Some`. A
    /// shape in more than one cell may be seen more than once.
    pub(crate) fn find_near<T>(
        &self,
        p: Vec2,
        distance: f32,
        filter: &QueryFilter,
        mut f: impl FnMut(ShapeId, &Shape) -> Option<T>,
    ) -> Option<T> {
        let around = Shape::circle(p, distance);
        let area = broad(&around.aabb());
        let mut near = |id: &ShapeId| {
            let e = &self.entries[id];
            let hit = e.broad.overlaps(&area) && self.accepts(filter, *id) && overlaps(&around, &e.shape);
            if hit {
                f(*id, &e.shape)
            } else {
                None
            }
        };
        let Some(r) = self.range(&area) else { return self.entries.keys().find_map(near) };
        self.oversized.iter().find_map(&mut near).or_else(|| {
            let mut cells = (r.y0..=r.y1).flat_map(|y| (r.x0..=r.x1).map(move |x| (x, y)));
            cells.find_map(|c| self.cells.get(&c)?.iter().find_map(&mut near))
        })
    }

    /// Whether everything within `distance` of `p` is in one cell of the grid: then a cast to `p` that hits nothing has
    /// looked at every shape that close to it.
    #[inline]
    pub(crate) fn in_one_cell(&self, p: Vec2, distance: f32) -> bool {
        // Twice the padding of `broad`, as this is rounded differently. Done for every particle in the open, so without
        // `floor`, which is a call on many machines: both ends go the same way towards 0.
        let m = distance + 2.0 * BROAD_PAD * (1.0 + p.x.abs().max(p.y.abs()) + distance);
        let one = |x: f32| {
            let (low, high) = ((x - m) / self.cell, (x + m) / self.cell);
            low as i32 == high as i32 && (low > 0.0) == (high > 0.0)
        };
        one(p.x) && one(p.y)
    }

    /// Whether a shape `filter` accepts, other than `but`, comes within `distance` of `p`.
    pub(crate) fn any_near(&self, p: Vec2, distance: f32, filter: &QueryFilter, but: Option<ShapeId>) -> bool {
        self.find_near(p, distance, filter, |id, _| (Some(id) != but).then_some(())).is_some()
    }

    /// Every pair of shapes that overlap (touching counts) and whose [layers](Self::set_layers) match, each as
    /// (smaller id, larger id), sorted.
    pub fn pairs(&self) -> Vec<(ShapeId, ShapeId)> {
        let mut out = self.candidate_pairs();
        out.retain(|(a, b)| overlaps(&self.entries[a].shape, &self.entries[b].shape));
        out
    }

    /// As [`pairs`](Self::pairs) (layers apply too), with how each pair meets; the normal points from the first shape to the second.
    pub fn contacts(&self) -> Vec<(ShapeId, ShapeId, Contact)> {
        self.candidate_pairs()
            .into_iter()
            .filter_map(|(a, b)| collide(&self.entries[&a].shape, &self.entries[&b].shape).map(|c| (a, b, c)))
            .collect()
    }

    /// The first shape the segment from `from` to `to` meets (see [`Shape::raycast`]); on a tie, the smaller id.
    pub fn raycast(&self, from: Vec2, to: Vec2) -> Option<(ShapeId, RayHit)> {
        self.raycast_filtered(from, to, |_| true)
    }

    /// As [`raycast`](Self::raycast), skipping shapes for which `filter` returns false.
    pub fn raycast_filtered(
        &self,
        from: Vec2,
        to: Vec2,
        mut filter: impl FnMut(ShapeId) -> bool,
    ) -> Option<(ShapeId, RayHit)> {
        if !from.is_finite() || !to.is_finite() {
            return None;
        }
        let mut best: Option<(ShapeId, RayHit)> = None;
        let mut tested: HashSet<ShapeId> = HashSet::new();
        let mut consider = |id: ShapeId, best: &mut Option<(ShapeId, RayHit)>| {
            if !tested.insert(id) || !filter(id) {
                return;
            }
            if let Some(h) = self.entries[&id].shape.raycast(from, to) {
                if best.is_none_or(|(bid, bh)| h.t < bh.t || (h.t == bh.t && id < bid)) {
                    *best = Some((id, h));
                }
            }
        };
        for &id in &self.oversized {
            consider(id, &mut best);
        }
        let c = self.cell;
        let d = to - from;
        let steps = (d.x.abs() / c) as f64 + (d.y.abs() / c) as f64 + 2.0;
        let cell_of = |x: f32| (x / c).floor();
        let (fx, fy) = (cell_of(from.x), cell_of(from.y));
        let far = fx.abs().max(fy.abs()).max(cell_of(to.x).abs()).max(cell_of(to.y).abs()) > MAX_CELL_COORD;
        if far || steps > 1024.0 + 4.0 * self.entries.len() as f64 {
            // A long walk through mostly empty cells: testing every shape is cheaper.
            let ids: Vec<ShapeId> = self.entries.keys().copied().collect();
            for id in ids {
                consider(id, &mut best);
            }
            return best;
        }
        let (mut cx, mut cy) = (fx as i32, fy as i32);
        let (sx, sy) = (if d.x > 0.0 { 1 } else { -1 }, if d.y > 0.0 { 1 } else { -1 });
        // Distance along the cast (as t) to the next vertical and horizontal cell borders, and per cell.
        let next_border = |p: f32, cell: i32, dir: f32, step: i32| {
            if dir == 0.0 {
                return f32::INFINITY;
            }
            let edge = (cell + i32::from(step > 0)) as f32 * c;
            ((edge - p) / dir).max(0.0)
        };
        let mut tx = next_border(from.x, cx, d.x, sx);
        let mut ty = next_border(from.y, cy, d.y, sy);
        let dtx = if d.x == 0.0 { f32::INFINITY } else { c / d.x.abs() };
        let dty = if d.y == 0.0 { f32::INFINITY } else { c / d.y.abs() };
        let mut visit = |x: i32, y: i32, best: &mut Option<(ShapeId, RayHit)>| {
            if let Some(list) = self.cells.get(&(x, y)) {
                for &id in list {
                    consider(id, best);
                }
            }
        };
        let mut t_enter = 0.0f32;
        loop {
            visit(cx, cy, &mut best);
            // Near a corner, the cells on both sides of it too (rounding may pick either way round it).
            let near = 1e-5;
            if (tx - ty).abs() <= near {
                visit(cx + sx, cy, &mut best);
                visit(cx, cy + sy, &mut best);
            }
            if best.is_some_and(|(_, h)| h.t < t_enter) {
                break;
            }
            let t_next = tx.min(ty);
            if t_next > 1.0 {
                break;
            }
            if tx < ty {
                cx += sx;
                tx += dtx;
            } else {
                cy += sy;
                ty += dty;
            }
            t_enter = t_next;
        }
        best
    }

    /// Sweeps `shape` by `motion` through the grid (see [`Shape::cast`]) and returns the first shape it meets; on a
    /// tie, the smaller id.
    pub fn cast(&self, shape: &Shape, motion: Vec2) -> Option<(ShapeId, CastHit)> {
        self.cast_filtered(shape, motion, |_| true)
    }

    /// As [`cast`](Self::cast), skipping shapes for which `filter` returns false (the moving shape itself, if it
    /// is in the grid).
    pub fn cast_filtered(
        &self,
        shape: &Shape,
        motion: Vec2,
        mut filter: impl FnMut(ShapeId) -> bool,
    ) -> Option<(ShapeId, CastHit)> {
        self.cast_dyn(shape, motion, &mut filter)
    }

    pub(crate) fn cast_dyn(
        &self,
        shape: &Shape,
        motion: Vec2,
        filter: &mut dyn FnMut(ShapeId) -> bool,
    ) -> Option<(ShapeId, CastHit)> {
        self.cast_counting(shape, motion, filter, &|_| true)
    }

    /// The first hit of those that count.
    pub(crate) fn cast_counting(
        &self,
        shape: &Shape,
        motion: Vec2,
        filter: &mut dyn FnMut(ShapeId) -> bool,
        counts: &dyn Fn(&CastHit) -> bool,
    ) -> Option<(ShapeId, CastHit)> {
        if !motion.is_finite() || !finite_shape(shape) {
            return None;
        }
        let start = shape.aabb();
        let swept = start.union(&Aabb { min: start.min + motion, max: start.max + motion });
        let mut best: Option<(ShapeId, CastHit)> = None;
        for id in self.near(&swept) {
            if !filter(id) {
                continue;
            }
            if let Some(h) = shape.cast(motion, &self.entries[&id].shape).filter(counts) {
                // Ids come in order, so a later equal t keeps the smaller id.
                if best.is_none_or(|(_, b)| h.t < b.t) {
                    best = Some((id, h));
                }
            }
        }
        best
    }

    pub(crate) fn contact_dyn(
        &self,
        shape: &Shape,
        filter: &mut dyn FnMut(ShapeId) -> bool,
    ) -> Vec<(ShapeId, Contact)> {
        self.near(&shape.aabb())
            .into_iter()
            .filter(|&id| filter(id))
            .filter_map(|id| collide(shape, &self.entries[&id].shape).map(|c| (id, c)))
            .collect()
    }

    /// The cells a box covers, or `None` if it covers too many (or is too far out) to file cell by cell.
    fn range(&self, b: &Aabb) -> Option<CellRange> {
        let c = self.cell;
        let (x0, y0, x1, y1) =
            ((b.min.x / c).floor(), (b.min.y / c).floor(), (b.max.x / c).floor(), (b.max.y / c).floor());
        if [x0, y0, x1, y1].iter().any(|v| !v.is_finite() || v.abs() > MAX_CELL_COORD) {
            return None;
        }
        let r = CellRange { x0: x0 as i32, y0: y0 as i32, x1: x1 as i32, y1: y1 as i32 };
        let count = (i64::from(r.x1) - i64::from(r.x0) + 1) * (i64::from(r.y1) - i64::from(r.y0) + 1);
        (count <= MAX_CELLS).then_some(r)
    }

    fn file(&mut self, id: ShapeId, cells: Option<CellRange>) {
        match cells {
            None => {
                let at = self.oversized.binary_search(&id).unwrap_or_else(|i| i);
                self.oversized.insert(at, id);
            }
            Some(r) => {
                for y in r.y0..=r.y1 {
                    for x in r.x0..=r.x1 {
                        self.cells.entry((x, y)).or_default().push(id);
                    }
                }
            }
        }
    }

    fn unfile(&mut self, id: ShapeId, cells: Option<CellRange>) {
        match cells {
            None => self.oversized.retain(|&o| o != id),
            Some(r) => {
                for y in r.y0..=r.y1 {
                    for x in r.x0..=r.x1 {
                        if let Some(list) = self.cells.get_mut(&(x, y)) {
                            list.retain(|&o| o != id);
                            if list.is_empty() {
                                self.cells.remove(&(x, y));
                            }
                        }
                    }
                }
            }
        }
    }

    /// Ids whose padded boxes touch `area` padded the same way: every shape an exact test against something inside
    /// `area` could accept, and a few more; sorted.
    fn near(&self, area: &Aabb) -> Vec<ShapeId> {
        let area = broad(area);
        let mut out = self.candidates(&area);
        out.retain(|id| self.entries[id].broad.overlaps(&area));
        out
    }

    /// Ids whose cells (or the oversized list) touch `area`, sorted and without repeats; boxes not yet checked.
    fn candidates(&self, area: &Aabb) -> Vec<ShapeId> {
        let mut out = self.oversized.clone();
        match self.range(area) {
            Some(r) => {
                for y in r.y0..=r.y1 {
                    for x in r.x0..=r.x1 {
                        if let Some(list) = self.cells.get(&(x, y)) {
                            out.extend_from_slice(list);
                        }
                    }
                }
            }
            None => out.extend(self.entries.keys().copied()),
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Pairs (smaller, larger) sharing a cell, or involving an oversized shape, whose boxes touch; sorted.
    pub(super) fn candidate_pairs(&self) -> Vec<(ShapeId, ShapeId)> {
        let mut out = Vec::new();
        for list in self.cells.values() {
            for (i, &a) in list.iter().enumerate() {
                for &b in &list[i + 1..] {
                    out.push(if a < b { (a, b) } else { (b, a) });
                }
            }
        }
        for &a in &self.oversized {
            for &b in self.entries.keys() {
                if a != b {
                    out.push(if a < b { (a, b) } else { (b, a) });
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out.retain(|(a, b)| {
            let (x, y) = (&self.entries[a], &self.entries[b]);
            x.mask & y.layer != 0 && y.mask & x.layer != 0 && x.broad.overlaps(&y.broad)
        });
        out
    }
}
