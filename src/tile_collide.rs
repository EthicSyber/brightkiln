//! Tile collision: the solid cells of a [`TileLayer`] merged into rectangles for the [`collide`](crate::collide)
//! module.
//!
//! A [`TileCollider`] turns the cells you call solid (see [`SolidTiles`]) into as few axis-aligned rectangles as its
//! merge rule finds, and keeps them in a [`SpatialGrid`] (as plain shapes) or a [`World`] (as static bodies) up to
//! date as the layer changes.
//!
//! **The merge rule.** The layer is cut into chunks of `chunk` x `chunk` cells (0 makes the whole layer one chunk).
//! Within a chunk the cells are scanned row by row from the top, left to right. At each solid cell no rectangle has
//! claimed yet, a new rectangle takes the longest run of solid, unclaimed cells to its right, then grows down one
//! row at a time while every cell under that run is solid and unclaimed. Rectangles never cross a chunk's edge.
//! Their edges are the layer's cell edges (as in [`TileLayer::cell_rect`]), so neighbouring rectangles share edges
//! exactly. The rectangles are listed chunk by chunk (row by row of chunks), each chunk's in the order they were
//! made. So the same cells, solid set and chunk size always give the same rectangles, whatever was edited before.
//!
//! **Keeping up with edits.** After changing cells, call [`invalidate`](TileCollider::invalidate) with the changed
//! block: the next [`rebuild`](TileCollider::rebuild) or sync re-merges only the chunks it touches, and a sync
//! removes and adds only those chunks' shapes. A chunk whose rectangles come out the same keeps its shapes (and
//! their ids). A change to the layer's size, tile size or offset is noticed by itself and rebuilds everything.
//!
//! ```
//! use brightkiln::collide::{Aabb, World};
//! use brightkiln::tiles::{SolidTiles, TileBodyOptions, TileCollider, TileLayer};
//!
//! let mut layer = TileLayer::from_text("brightkiln tiles 1\nsize 4 3\ntile 16 16\nrows\n1 . . 1\n1 . . 1\n1 1 1 1\n")
//!     .unwrap();
//! let mut solid = TileCollider::new(&layer, SolidTiles::any(), 16).unwrap();
//! assert_eq!(
//!     solid.rects(),
//!     vec![
//!         Aabb::new(0.0, 0.0, 16.0, 48.0),  // the left wall: one cell wide, grown down to the bottom
//!         Aabb::new(48.0, 0.0, 16.0, 48.0), // the right wall
//!         Aabb::new(16.0, 32.0, 32.0, 16.0), // what is left of the floor
//!     ]
//! );
//!
//! let mut world = World::new(32.0).unwrap();
//! solid.sync_world(&layer, &mut world, &TileBodyOptions::default()).unwrap();
//! assert_eq!(world.len(), 3);
//!
//! layer.set(1, 1, 1).unwrap(); // a block on the floor
//! solid.invalidate(1, 1, 1, 1);
//! solid.sync_world(&layer, &mut world, &TileBodyOptions::default()).unwrap();
//! assert_eq!(solid.rects()[2], Aabb::new(16.0, 16.0, 16.0, 32.0)); // the block grows down through the floor
//! assert_eq!(world.len(), 4);
//! ```

use crate::collide::{Aabb, BodyDef, BodyKind, GridError, Shape, ShapeId, SpatialGrid, Vec2, World, WorldError};
use crate::collide::{ALL_LAYERS, DEFAULT_LAYER};
use crate::tiles::{tile_frame, TileError, TileLayer};
use std::fmt;

enum Solid {
    Any,
    Frames(Vec<u32>),
    Ids(Vec<u32>),
    Fn(Box<dyn Fn(u32) -> bool + Send>),
}

/// Which tile ids a [`TileCollider`] counts as solid. Id 0 (an empty cell) never is.
pub struct SolidTiles(Solid);

impl fmt::Debug for SolidTiles {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Solid::Any => f.write_str("SolidTiles::any()"),
            Solid::Frames(v) => write!(f, "SolidTiles::frames({v:?})"),
            Solid::Ids(v) => write!(f, "SolidTiles::ids({v:?})"),
            Solid::Fn(_) => f.write_str("SolidTiles::from_fn(..)"),
        }
    }
}

fn sorted(items: &[u32]) -> Vec<u32> {
    let mut v = items.to_vec();
    v.sort_unstable();
    v.dedup();
    v
}

impl SolidTiles {
    /// Every non-empty cell is solid.
    pub fn any() -> SolidTiles {
        SolidTiles(Solid::Any)
    }

    /// Cells showing one of these frames (from 0), turned or flipped any way, are solid.
    ///
    /// ```
    /// use brightkiln::tiles::{tile_id, SolidTiles};
    /// let solid = SolidTiles::frames(&[0, 2]);
    /// assert!(solid.is_solid(tile_id(2, true, false, true).unwrap()));
    /// assert!(!solid.is_solid(tile_id(1, false, false, false).unwrap()));
    /// assert!(!solid.is_solid(0));
    /// ```
    pub fn frames(frames: &[u32]) -> SolidTiles {
        SolidTiles(Solid::Frames(sorted(frames)))
    }

    /// Cells holding exactly one of these ids (flag bits included) are solid.
    ///
    /// ```
    /// use brightkiln::tiles::{SolidTiles, BK_TILE_FLIP_X};
    /// let solid = SolidTiles::ids(&[3]);
    /// assert!(solid.is_solid(3));
    /// assert!(!solid.is_solid(3 | BK_TILE_FLIP_X));
    /// ```
    pub fn ids(ids: &[u32]) -> SolidTiles {
        SolidTiles(Solid::Ids(sorted(ids)))
    }

    /// Cells whose id `f` answers `true` for are solid. `f` is asked at most once per distinct id each rebuild, and
    /// never about id 0.
    ///
    /// ```
    /// use brightkiln::tiles::{tile_frame, SolidTiles};
    /// let solid = SolidTiles::from_fn(|id| tile_frame(id).is_some_and(|f| f >= 8)); // frames 8 and up
    /// assert!(solid.is_solid(9));
    /// assert!(!solid.is_solid(8));
    /// ```
    pub fn from_fn(f: impl Fn(u32) -> bool + Send + 'static) -> SolidTiles {
        SolidTiles(Solid::Fn(Box::new(f)))
    }

    /// Whether a cell holding `id` is solid.
    pub fn is_solid(&self, id: u32) -> bool {
        if tile_frame(id).is_none() {
            return false;
        }
        match &self.0 {
            Solid::Any => true,
            Solid::Frames(v) => tile_frame(id).is_some_and(|f| v.binary_search(&f).is_ok()),
            Solid::Ids(v) => v.binary_search(&id).is_ok(),
            Solid::Fn(f) => f(id),
        }
    }
}

/// How a [`TileCollider`] adds its rectangles to a grid or world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileBodyOptions {
    /// Layers the shapes are on (see [`SpatialGrid::set_layers`]). Default [`DEFAULT_LAYER`].
    pub layer: u32,
    /// Layers they collide with. Default [`ALL_LAYERS`].
    pub mask: u32,
    /// Friction of the world bodies (unused for a grid), 0 for ice. Default 0.5.
    pub friction: f32,
    /// Bounciness of the world bodies (unused for a grid), from 0 to 1. Default 0.
    pub restitution: f32,
    /// The user data given to every shape. Default 0.
    pub user_data: u64,
}

impl Default for TileBodyOptions {
    fn default() -> Self {
        TileBodyOptions { layer: DEFAULT_LAYER, mask: ALL_LAYERS, friction: 0.5, restitution: 0.0, user_data: 0 }
    }
}

impl TileBodyOptions {
    fn ok(&self) -> bool {
        let good = |v: f32| v.is_finite() && v >= 0.0;
        good(self.friction) && good(self.restitution)
    }
}

/// Where a collider's shapes live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    None,
    Grid,
    World,
}

/// What a collider keeps its shapes in.
trait Sink {
    fn remove_id(&mut self, id: ShapeId);
    fn add_rect(&mut self, r: Aabb, o: &TileBodyOptions) -> Result<ShapeId, TileError>;
}

impl Sink for SpatialGrid {
    fn remove_id(&mut self, id: ShapeId) {
        self.remove(id);
    }
    fn add_rect(&mut self, r: Aabb, o: &TileBodyOptions) -> Result<ShapeId, TileError> {
        let id = self.insert(Shape::Rect(r), o.user_data).map_err(grid_error)?;
        self.set_layers(id, o.layer, o.mask);
        Ok(id)
    }
}

impl Sink for World {
    fn remove_id(&mut self, id: ShapeId) {
        self.remove(id);
    }
    fn add_rect(&mut self, r: Aabb, o: &TileBodyOptions) -> Result<ShapeId, TileError> {
        let mut def = BodyDef::new(BodyKind::Static, Shape::Rect(r));
        def.layer = o.layer;
        def.mask = o.mask;
        def.friction = o.friction;
        def.restitution = o.restitution;
        def.user_data = o.user_data;
        self.add(&def).map_err(world_error)
    }
}

/// The layer's shape, to notice changes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Geom {
    w: u32,
    h: u32,
    tile: (f32, f32),
    offset: Vec2,
}

fn geom(layer: &TileLayer) -> Geom {
    Geom { w: layer.width(), h: layer.height(), tile: layer.tile_size(), offset: layer.offset() }
}

/// A layer's solid cells as rectangles, kept in a grid or world. See the [module documentation](self).
pub struct TileCollider {
    solid: SolidTiles,
    chunk: u32,
    geom: Geom,
    /// Chunks across and down.
    cx: u32,
    cy: u32,
    rects: Vec<Vec<Aabb>>,
    dirty: Vec<bool>,
    target: Target,
    options: TileBodyOptions,
    /// Per chunk, the ids of its rectangles in the target (same order as `rects`).
    ids: Vec<Vec<ShapeId>>,
    /// Chunks whose shapes in the target are out of date.
    stale: Vec<bool>,
}

impl fmt::Debug for TileCollider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TileCollider")
            .field("solid", &self.solid)
            .field("chunk", &self.chunk)
            .field("rects", &self.rects.iter().map(Vec::len).sum::<usize>())
            .finish()
    }
}

fn grid_error(e: GridError) -> TileError {
    match e {
        GridError::OutOfIds => TileError::OutOfIds,
        _ => TileError::BadValue,
    }
}

fn world_error(e: WorldError) -> TileError {
    match e {
        WorldError::Grid(g) => grid_error(g),
        _ => TileError::BadValue,
    }
}

impl TileCollider {
    /// A collider for `layer`'s cells that `solid` names, merged within chunks of `chunk` x `chunk` cells (0: the
    /// whole layer is one chunk). The rectangles are built at once; nothing is in a grid or world until a sync.
    ///
    /// Smaller chunks make an edit cheaper to rebuild; bigger ones give fewer rectangles. 16 suits most levels.
    pub fn new(layer: &TileLayer, solid: SolidTiles, chunk: u32) -> Result<TileCollider, TileError> {
        let g = geom(layer);
        let mut c = TileCollider {
            solid,
            chunk,
            geom: g,
            cx: 0,
            cy: 0,
            rects: Vec::new(),
            dirty: Vec::new(),
            target: Target::None,
            options: TileBodyOptions::default(),
            ids: Vec::new(),
            stale: Vec::new(),
        };
        c.reshape(g);
        c.rebuild(layer);
        Ok(c)
    }

    /// The chunk size in cells (0: the whole layer is one chunk).
    pub fn chunk(&self) -> u32 {
        self.chunk
    }

    /// Which ids count as solid.
    pub fn solid(&self) -> &SolidTiles {
        &self.solid
    }

    /// Changes which ids count as solid; everything is rebuilt on the next rebuild or sync.
    pub fn set_solid(&mut self, solid: SolidTiles) {
        self.solid = solid;
        self.invalidate_all();
    }

    fn chunk_cells(&self) -> (u32, u32) {
        if self.chunk == 0 {
            (self.geom.w, self.geom.h)
        } else {
            (self.chunk, self.chunk)
        }
    }

    /// Lays out the chunks for layer shape `g`, with everything dirty. Shapes already in the target are kept in
    /// `old_ids` order for the next sync to remove.
    fn reshape(&mut self, g: Geom) {
        let old: Vec<ShapeId> = self.ids.drain(..).flatten().collect();
        self.geom = g;
        let (sw, sh) = self.chunk_cells();
        self.cx = g.w.div_ceil(sw);
        self.cy = g.h.div_ceil(sh);
        let n = (self.cx * self.cy) as usize;
        self.rects = vec![Vec::new(); n];
        self.dirty = vec![true; n];
        self.stale = vec![true; n];
        self.ids = vec![Vec::new(); n];
        // The old shapes ride on chunk 0's list, so the next sync removes them.
        self.ids[0] = old;
    }

    /// Marks the chunks touching cells `x..x + w`, `y..y + h` (clipped to the layer) to be rebuilt: call it after
    /// changing those cells.
    pub fn invalidate(&mut self, x: u32, y: u32, w: u32, h: u32) {
        let x1 = x.saturating_add(w).min(self.geom.w);
        let y1 = y.saturating_add(h).min(self.geom.h);
        if x >= x1 || y >= y1 {
            return;
        }
        let (sw, sh) = self.chunk_cells();
        for cy in y / sh..=(y1 - 1) / sh {
            for cx in x / sw..=(x1 - 1) / sw {
                self.dirty[(cy * self.cx + cx) as usize] = true;
            }
        }
    }

    /// Marks every chunk to be rebuilt.
    pub fn invalidate_all(&mut self) {
        self.dirty.iter_mut().for_each(|d| *d = true);
    }

    /// Re-merges the chunks marked by [`invalidate`](Self::invalidate) (all of them if the layer's size, tile size
    /// or offset changed), and returns how many chunks' rectangles changed. A sync calls this itself.
    pub fn rebuild(&mut self, layer: &TileLayer) -> usize {
        let g = geom(layer);
        if g != self.geom {
            self.reshape(g);
        }
        let mut memo: Vec<(u32, bool)> = Vec::new();
        let mut changed = 0;
        for k in 0..self.dirty.len() {
            if !self.dirty[k] {
                continue;
            }
            self.dirty[k] = false;
            let rects = self.merge_chunk(layer, k as u32, &mut memo);
            if rects != self.rects[k] {
                self.rects[k] = rects;
                self.stale[k] = true;
                changed += 1;
            }
        }
        changed
    }

    fn is_solid(&self, id: u32, memo: &mut Vec<(u32, bool)>) -> bool {
        if id == 0 {
            return false;
        }
        if !matches!(self.solid.0, Solid::Fn(_)) {
            return self.solid.is_solid(id);
        }
        match memo.binary_search_by_key(&id, |&(k, _)| k) {
            Ok(i) => memo[i].1,
            Err(i) => {
                let s = self.solid.is_solid(id);
                memo.insert(i, (id, s));
                s
            }
        }
    }

    fn merge_chunk(&self, layer: &TileLayer, k: u32, memo: &mut Vec<(u32, bool)>) -> Vec<Aabb> {
        let (sw, sh) = self.chunk_cells();
        let x0 = (k % self.cx) * sw;
        let y0 = (k / self.cx) * sh;
        let x1 = (x0 + sw).min(self.geom.w);
        let y1 = (y0 + sh).min(self.geom.h);
        let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let cells = layer.tiles();
        let lw = self.geom.w as usize;
        // Free solid cells of the chunk, row by row.
        let mut free = vec![false; w * h];
        for j in 0..h {
            let row = (y0 as usize + j) * lw + x0 as usize;
            for i in 0..w {
                free[j * w + i] = self.is_solid(cells[row + i], memo);
            }
        }
        let mut out = Vec::new();
        for j in 0..h {
            for i in 0..w {
                if !free[j * w + i] {
                    continue;
                }
                let mut i1 = i;
                while i1 < w && free[j * w + i1] {
                    i1 += 1;
                }
                let mut j1 = j + 1;
                while j1 < h && free[j1 * w + i..j1 * w + i1].iter().all(|&f| f) {
                    j1 += 1;
                }
                for jj in j..j1 {
                    free[jj * w + i..jj * w + i1].iter_mut().for_each(|f| *f = false);
                }
                out.push(Aabb {
                    min: Vec2::new(layer.edge_x(x0 + i as u32), layer.edge_y(y0 + j as u32)),
                    max: Vec2::new(layer.edge_x(x0 + i1 as u32), layer.edge_y(y0 + j1 as u32)),
                });
            }
        }
        out
    }

    /// Every rectangle as of the last rebuild or sync, chunk by chunk.
    pub fn rects(&self) -> Vec<Aabb> {
        self.rects.iter().flatten().copied().collect()
    }

    /// The ids of the shapes (or bodies) the collider has in its grid or world, in the order of
    /// [`rects`](Self::rects) as of the last sync; empty before the first sync and after a detach.
    pub fn ids(&self) -> Vec<ShapeId> {
        self.ids.iter().flatten().copied().collect()
    }

    /// Whether `id` is one of the collider's shapes in its grid or world: for example, whether a slide hit or a
    /// contact was with the level.
    pub fn owns(&self, id: ShapeId) -> bool {
        self.ids.iter().any(|v| v.contains(&id))
    }

    fn bind(&mut self, t: Target, options: &TileBodyOptions) -> Result<(), TileError> {
        if !options.ok() {
            return Err(TileError::BadValue);
        }
        if self.target != Target::None && self.target != t {
            return Err(TileError::WrongTarget);
        }
        self.target = t;
        if *options != self.options {
            self.options = *options;
            self.stale.iter_mut().for_each(|s| *s = true);
        }
        Ok(())
    }

    /// Rebuilds what is out of date and brings `grid`'s shapes in line: the changed chunks' old shapes are
    /// removed and their new rectangles inserted with `options`' layer, mask and user data. Always pass the same
    /// grid: the collider removes shapes by id. Changed options re-add every shape.
    ///
    /// A collider feeds one grid or one world; syncing with the other kind is [`TileError::WrongTarget`] until
    /// [`detach_grid`](Self::detach_grid).
    ///
    /// ```
    /// use brightkiln::collide::{SpatialGrid, Vec2};
    /// use brightkiln::tiles::{SolidTiles, TileBodyOptions, TileCollider, TileLayer};
    /// let mut layer = TileLayer::new(8, 2, 16.0, 16.0).unwrap();
    /// layer.fill_rect(0, 1, 8, 1, 1);
    /// let mut solid = TileCollider::new(&layer, SolidTiles::any(), 0).unwrap();
    /// let mut grid = SpatialGrid::new(32.0).unwrap();
    /// solid.sync_grid(&layer, &mut grid, &TileBodyOptions::default()).unwrap();
    /// assert_eq!(grid.len(), 1); // one 8-cell floor
    /// assert_eq!(grid.query_point(Vec2::new(100.0, 20.0)), solid.ids());
    /// ```
    pub fn sync_grid(
        &mut self,
        layer: &TileLayer,
        grid: &mut SpatialGrid,
        options: &TileBodyOptions,
    ) -> Result<(), TileError> {
        self.bind(Target::Grid, options)?;
        self.rebuild(layer);
        self.sync_with(grid)
    }

    /// As [`sync_grid`](Self::sync_grid), with the rectangles as static bodies in `world`, given `options`'
    /// friction and restitution too.
    pub fn sync_world(
        &mut self,
        layer: &TileLayer,
        world: &mut World,
        options: &TileBodyOptions,
    ) -> Result<(), TileError> {
        self.bind(Target::World, options)?;
        self.rebuild(layer);
        self.sync_with(world)
    }

    fn sync_with(&mut self, target: &mut impl Sink) -> Result<(), TileError> {
        let o = self.options;
        for k in 0..self.stale.len() {
            if !self.stale[k] {
                continue;
            }
            for id in self.ids[k].drain(..) {
                target.remove_id(id);
            }
            for &r in &self.rects[k] {
                // On running out of ids, what was added stays listed so a later sync or detach removes it.
                let id = target.add_rect(r, &o)?;
                self.ids[k].push(id);
            }
            self.stale[k] = false;
        }
        Ok(())
    }

    fn detach_with(&mut self, t: Target, mut remove: impl FnMut(ShapeId)) -> Result<(), TileError> {
        if self.target != Target::None && self.target != t {
            return Err(TileError::WrongTarget);
        }
        for v in &mut self.ids {
            for id in v.drain(..) {
                remove(id);
            }
        }
        self.stale.iter_mut().for_each(|s| *s = true);
        self.target = Target::None;
        Ok(())
    }

    /// Forgets its grid or world without changing it, for when that is gone (dropped or cleared): the next sync, with
    /// any grid or world, adds every rectangle anew.
    pub fn forget_target(&mut self) {
        self.ids.iter_mut().for_each(Vec::clear);
        self.stale.iter_mut().for_each(|s| *s = true);
        self.target = Target::None;
    }

    /// Removes every shape the collider added to `grid` and frees it to sync with another grid or a world.
    pub fn detach_grid(&mut self, grid: &mut SpatialGrid) -> Result<(), TileError> {
        self.detach_with(Target::Grid, |id| {
            grid.remove(id);
        })
    }

    /// Removes every body the collider added to `world` and frees it to sync with another world or a grid.
    pub fn detach_world(&mut self, world: &mut World) -> Result<(), TileError> {
        self.detach_with(Target::World, |id| {
            world.remove(id);
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collide::SlideOptions;
    use proptest::prelude::*;

    fn layer_from(w: u32, h: u32, cells: &[u32]) -> TileLayer {
        let mut l = TileLayer::new(w, h, 16.0, 16.0).unwrap();
        l.tiles_mut().copy_from_slice(cells);
        l
    }

    /// Area-free check: every solid cell centre is in exactly one rect, no other cell centre in any.
    fn check_cover(l: &TileLayer, solid: &SolidTiles, rects: &[Aabb]) {
        for y in 0..l.height() {
            for x in 0..l.width() {
                let c = l.cell_rect(x, y).unwrap();
                let p = (c.min + c.max) * 0.5;
                let n =
                    rects.iter().filter(|r| p.x > r.min.x && p.x < r.max.x && p.y > r.min.y && p.y < r.max.y).count();
                let want = usize::from(solid.is_solid(l.get(x, y).unwrap()));
                assert_eq!(n, want, "cell ({x}, {y})");
            }
        }
        for r in rects {
            assert!(r.max.x > r.min.x && r.max.y > r.min.y);
        }
    }

    #[test]
    fn merges_greedily() {
        #[rustfmt::skip]
        let l = layer_from(5, 3, &[
            1, 1, 0, 1, 1,
            1, 1, 0, 1, 0,
            1, 1, 1, 1, 1,
        ]);
        let c = TileCollider::new(&l, SolidTiles::any(), 0).unwrap();
        assert_eq!(
            c.rects(),
            vec![
                Aabb::new(0.0, 0.0, 32.0, 48.0),
                Aabb::new(48.0, 0.0, 32.0, 16.0),
                Aabb::new(48.0, 16.0, 16.0, 32.0),
                Aabb::new(32.0, 32.0, 16.0, 16.0),
                Aabb::new(64.0, 32.0, 16.0, 16.0),
            ]
        );
    }

    #[test]
    fn chunks_split_rects_and_frames_filter() {
        let mut l = TileLayer::new(6, 1, 10.0, 10.0).unwrap();
        l.fill_rect(0, 0, 6, 1, 3); // frame 2
        l.set(5, 0, 2 | crate::tiles::BK_TILE_FLIP_X).unwrap(); // frame 1, flipped
        let c = TileCollider::new(&l, SolidTiles::frames(&[1, 2]), 4).unwrap();
        assert_eq!(c.rects(), vec![Aabb::new(0.0, 0.0, 40.0, 10.0), Aabb::new(40.0, 0.0, 20.0, 10.0)]);
        let c = TileCollider::new(&l, SolidTiles::ids(&[3]), 4).unwrap();
        assert_eq!(c.rects(), vec![Aabb::new(0.0, 0.0, 40.0, 10.0), Aabb::new(40.0, 0.0, 10.0, 10.0)]);
    }

    #[test]
    fn rebuild_touches_only_dirty_chunks() {
        let mut l = TileLayer::new(8, 8, 8.0, 8.0).unwrap();
        l.fill_rect(0, 7, 8, 1, 1);
        let mut c = TileCollider::new(&l, SolidTiles::any(), 4).unwrap();
        let mut g = SpatialGrid::new(16.0).unwrap();
        c.sync_grid(&l, &mut g, &TileBodyOptions::default()).unwrap();
        let before = c.ids();
        assert_eq!(before.len(), 2);
        l.set(6, 2, 1).unwrap(); // top-right chunk
        c.invalidate(6, 2, 1, 1);
        // Unrelated dirty chunk: rebuilt the same, keeps its ids.
        c.invalidate(0, 7, 1, 1);
        c.sync_grid(&l, &mut g, &TileBodyOptions::default()).unwrap();
        let after = c.ids();
        assert_eq!(after.len(), 3);
        assert!(before.iter().all(|id| after.contains(id)));
        assert_eq!(g.len(), 3);
        // Removing the block takes its shape out again.
        l.set(6, 2, 0).unwrap();
        c.invalidate(6, 2, 1, 1);
        c.sync_grid(&l, &mut g, &TileBodyOptions::default()).unwrap();
        assert_eq!(c.ids(), before);
        assert_eq!(g.len(), 2);
    }

    #[test]
    fn layer_changes_and_options_resync() {
        let mut l = TileLayer::new(4, 4, 8.0, 8.0).unwrap();
        l.fill_rect(0, 3, 4, 1, 1);
        let mut c = TileCollider::new(&l, SolidTiles::any(), 2).unwrap();
        let mut w = World::new(16.0).unwrap();
        c.sync_world(&l, &mut w, &TileBodyOptions::default()).unwrap();
        assert_eq!(w.len(), 2);
        l.set_offset(Vec2::new(100.0, 0.0)).unwrap();
        c.sync_world(&l, &mut w, &TileBodyOptions::default()).unwrap();
        assert_eq!(w.len(), 2);
        assert_eq!(c.rects()[0].min.x, 100.0);
        let o = TileBodyOptions { layer: 4, mask: 1, user_data: 9, ..Default::default() };
        c.sync_world(&l, &mut w, &o).unwrap();
        let id = c.ids()[0];
        assert_eq!((w.user_data(id), w.grid().layers(id)), (Some(9), Some((4, 1))));
        let mut g = SpatialGrid::new(16.0).unwrap();
        assert_eq!(c.sync_grid(&l, &mut g, &o), Err(TileError::WrongTarget));
        let bad = TileBodyOptions { friction: f32::NAN, ..Default::default() };
        assert_eq!(c.sync_world(&l, &mut w, &bad), Err(TileError::BadValue));
        c.detach_world(&mut w).unwrap();
        assert!(w.is_empty() && c.ids().is_empty());
        c.sync_grid(&l, &mut g, &o).unwrap();
        assert_eq!(g.len(), 2);
    }

    #[test]
    fn predicate_is_memoised() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let calls = Arc::new(AtomicUsize::new(0));
        let k = calls.clone();
        let mut l = TileLayer::new(10, 10, 1.0, 1.0).unwrap();
        l.fill_rect(0, 0, 10, 5, 2);
        l.fill_rect(0, 5, 10, 5, 3);
        let c = TileCollider::new(
            &l,
            SolidTiles::from_fn(move |id| {
                k.fetch_add(1, Ordering::Relaxed);
                id == 3
            }),
            0,
        )
        .unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert_eq!(c.rects(), vec![Aabb::new(0.0, 5.0, 10.0, 5.0)]);
    }

    /// A box sliding along a floor and wall made of many chunk-split rects never snags at a seam.
    #[test]
    fn slides_across_chunk_seams() {
        let mut l = TileLayer::new(40, 20, 16.0, 16.0).unwrap();
        l.fill_rect(0, 19, 40, 1, 1); // floor
        l.fill_rect(0, 0, 40, 1, 1); // ceiling
        l.fill_rect(39, 0, 1, 20, 1); // right wall
        let mut c = TileCollider::new(&l, SolidTiles::any(), 3).unwrap();
        let mut g = SpatialGrid::new(32.0).unwrap();
        c.sync_grid(&l, &mut g, &TileBodyOptions::default()).unwrap();
        let opts = SlideOptions::default();
        // Along the floor, pressed into it.
        let mut p = Vec2::new(4.0, 304.0 - 12.0);
        for _ in 0..200 {
            let shape = Shape::rect(p.x, p.y, 12.0, 12.0);
            let r = g.move_and_slide(&shape, Vec2::new(3.0, 1.0), &opts, |_| true);
            p += r.delta;
        }
        assert!(p.x >= 603.9, "stuck at {p:?}"); // the full 600 units
                                                 // Along the ceiling.
        let mut p = Vec2::new(4.0, 16.0);
        for _ in 0..200 {
            let shape = Shape::rect(p.x, p.y, 12.0, 12.0);
            p += g.move_and_slide(&shape, Vec2::new(3.0, -1.0), &opts, |_| true).delta;
        }
        assert!(p.x >= 603.9, "stuck at {p:?}"); // the full 600 units
                                                 // Up and down the wall.
        let mut p = Vec2::new(624.0 - 12.0, 280.0);
        for _ in 0..200 {
            let shape = Shape::rect(p.x, p.y, 12.0, 12.0);
            p += g.move_and_slide(&shape, Vec2::new(1.0, -3.0), &opts, |_| true).delta;
        }
        assert!(p.y <= 16.1, "stuck at {p:?}");
    }

    proptest! {
        #[test]
        fn covers_exactly_and_is_deterministic(
            w in 1u32..12, h in 1u32..12, chunk in 0u32..6,
            seed in proptest::collection::vec(0u32..4, 144),
        ) {
            let cells: Vec<u32> = (0..(w * h) as usize).map(|i| seed[i]).collect();
            let l = layer_from(w, h, &cells);
            for solid in [SolidTiles::any(), SolidTiles::frames(&[0, 2])] {
                let c = TileCollider::new(&l, solid, chunk).unwrap();
                check_cover(&l, &c.solid, &c.rects());
                let again = TileCollider::new(&l, SolidTiles::any(), chunk).unwrap();
                if matches!(c.solid.0, Solid::Any) {
                    prop_assert_eq!(c.rects(), again.rects());
                }
            }
        }

        #[test]
        fn incremental_matches_fresh(
            chunk in 1u32..5,
            edits in proptest::collection::vec((0u32..10, 0u32..8, 0u32..3), 1..20),
        ) {
            let mut l = TileLayer::new(10, 8, 4.0, 4.0).unwrap();
            l.fill_rect(0, 6, 10, 2, 1);
            let mut c = TileCollider::new(&l, SolidTiles::any(), chunk).unwrap();
            let mut g = SpatialGrid::new(8.0).unwrap();
            c.sync_grid(&l, &mut g, &TileBodyOptions::default()).unwrap();
            for (x, y, id) in edits {
                l.set(x, y, id).unwrap();
                c.invalidate(x, y, 1, 1);
                c.sync_grid(&l, &mut g, &TileBodyOptions::default()).unwrap();
            }
            let fresh = TileCollider::new(&l, SolidTiles::any(), chunk).unwrap();
            prop_assert_eq!(c.rects(), fresh.rects());
            let mut in_grid: Vec<Aabb> = c.ids().iter().map(|&id| match g.get(id) {
                Some(Shape::Rect(r)) => *r,
                _ => panic!("missing shape"),
            }).collect();
            let mut want = c.rects();
            prop_assert_eq!(in_grid.len(), g.len());
            in_grid.sort_by(|a, b| a.min.x.total_cmp(&b.min.x).then(a.min.y.total_cmp(&b.min.y)));
            want.sort_by(|a, b| a.min.x.total_cmp(&b.min.x).then(a.min.y.total_cmp(&b.min.y)));
            prop_assert_eq!(in_grid, want);
        }
    }
}
