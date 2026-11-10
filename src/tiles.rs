//! Tile layers: a grid of tiles from a tile set, drawn through a [`Camera2D`] on either renderer.
//!
//! A [`TileLayer`] is a `width` x `height` grid of `u32` tile ids over the world, each cell `tile_w` x `tile_h` world
//! units, starting at the layer's `offset`. Id `0` is an empty cell; id `n` shows frame `n - 1` of the tile set's
//! [`SpriteSheet`]. The top three bits turn the tile (see [`tile_id`]):
//!
//! | bit | constant | meaning |
//! |---|---|---|
//! | 31 | [`BK_TILE_FLIP_X`] | mirror left to right |
//! | 30 | [`BK_TILE_FLIP_Y`] | mirror top to bottom |
//! | 29 | [`BK_TILE_DIAG`] | mirror about the main diagonal, done before the other two |
//!
//! So a quarter turn clockwise is `BK_TILE_DIAG | BK_TILE_FLIP_X`, a half turn `BK_TILE_FLIP_X | BK_TILE_FLIP_Y`, and a quarter
//! turn anticlockwise `BK_TILE_DIAG | BK_TILE_FLIP_Y`.
//!
//! [`Surface::draw_tiles`] (and `Canvas::draw_tiles` with the `gpu` feature) draws only the cells the camera can see,
//! inside the camera's viewport and the current clip. Each tile fills the screen rectangle
//! [`Camera2D::world_rect_to_screen`] gives for its cell, with edges shared between neighbours, so there are no seams
//! or overlaps at any zoom. A frame of a different size from the cell is stretched to fill it. Both renderers use the
//! same integer rule (see [`crate::sprite`]), so they draw the same pixels.
//!
//! Layers save to and load from a small text format ([`TileLayer::to_text`], [`TileLayer::from_text`]):
//!
//! ```text
//! brightkiln tiles 1
//! size 4 2          # cells across and down
//! tile 16 16        # cell size in world units
//! offset 0 0        # optional, default 0 0
//! opacity 255       # optional, default 255
//! visible 1         # optional, default 1
//! rows
//! . 1 2 2x
//! 3 3 3d 3xyd
//! ```
//!
//! `.` is an empty cell; other cells are the id without its flag bits, followed by any of the letters `x`, `y`, `d`
//! (in that order) for [`BK_TILE_FLIP_X`], [`BK_TILE_FLIP_Y`] and [`BK_TILE_DIAG`]. `#` starts a comment.
//!
//! ```
//! use brightkiln::camera::Camera2D;
//! use brightkiln::collide::Vec2;
//! use brightkiln::tiles::{tile_id, TileLayer, TileSet};
//! use brightkiln::{Color, Rect, SpriteSheet, Surface};
//!
//! // Two 8 x 8 tiles side by side: red and blue.
//! let mut image = Surface::new(16, 8);
//! image.rect(Rect { x: 0, y: 0, w: 8, h: 8 }, Color::new(255, 0, 0, 255));
//! image.rect(Rect { x: 8, y: 0, w: 8, h: 8 }, Color::new(0, 0, 255, 255));
//! let tiles = TileSet::new(image, SpriteSheet::grid(16, 8, 8, 8).unwrap());
//!
//! let mut layer = TileLayer::new(4, 4, 8.0, 8.0).unwrap();
//! layer.fill_rect(0, 3, 4, 1, tile_id(0, false, false, false).unwrap()); // a red floor
//! layer.set(1, 2, tile_id(1, false, false, false).unwrap()).unwrap(); // one blue block on it
//!
//! let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 64, h: 64 }).unwrap();
//! cam.set_zoom(2.0).unwrap();
//! cam.set_center(Vec2::new(16.0, 16.0)).unwrap();
//! let mut screen = Surface::new(64, 64);
//! screen.draw_tiles(&layer, &tiles, &cam);
//! assert_eq!(screen.get(0, 63), Some(Color::new(255, 0, 0, 255)));
//! assert_eq!(screen.get(20, 40), Some(Color::new(0, 0, 255, 255)));
//! assert_eq!(screen.get(0, 0), Some(Color::new(0, 0, 0, 0)));
//!
//! let text = layer.to_text();
//! assert_eq!(TileLayer::from_text(&text).unwrap(), layer);
//! ```

use crate::anim::SpriteSheet;
use crate::camera::Camera2D;
use crate::collide::{Aabb, Vec2};
use crate::sprite::{Plan, BK_MAX_COORD};
use crate::{Rect, Surface};
use std::fmt;
use std::path::Path;

pub use crate::tile_collide::{SolidTiles, TileBodyOptions, TileCollider};

/// Tile id bit: mirror the tile left to right.
pub const BK_TILE_FLIP_X: u32 = 0x8000_0000;
/// Tile id bit: mirror the tile top to bottom.
pub const BK_TILE_FLIP_Y: u32 = 0x4000_0000;
/// Tile id bit: mirror the tile about its main diagonal (before the other flips), for quarter turns.
pub const BK_TILE_DIAG: u32 = 0x2000_0000;
/// The bits of a tile id that number the frame (the id without its flag bits; frame `n` is `n + 1`).
pub const BK_TILE_FRAME_MASK: u32 = 0x1FFF_FFFF;
/// The most cells a layer can have (`width * height`), 2^24.
pub const BK_MAX_TILE_CELLS: u32 = 1 << 24;

/// The id that shows frame `frame` with these flips, or `None` if `frame` is too big for the id
/// (`frame + 1` must fit in [`BK_TILE_FRAME_MASK`]).
///
/// ```
/// use brightkiln::tiles::{tile_id, BK_TILE_DIAG, BK_TILE_FLIP_X};
/// assert_eq!(tile_id(0, false, false, false), Some(1));
/// assert_eq!(tile_id(4, true, false, true), Some(5 | BK_TILE_FLIP_X | BK_TILE_DIAG));
/// ```
pub fn tile_id(frame: u32, flip_x: bool, flip_y: bool, diag: bool) -> Option<u32> {
    if frame >= BK_TILE_FRAME_MASK {
        return None;
    }
    let mut id = frame + 1;
    if flip_x {
        id |= BK_TILE_FLIP_X;
    }
    if flip_y {
        id |= BK_TILE_FLIP_Y;
    }
    if diag {
        id |= BK_TILE_DIAG;
    }
    Some(id)
}

/// The frame a tile id shows, or `None` for an empty cell (an id whose frame bits are 0).
///
/// ```
/// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
/// assert_eq!(tile_frame(5 | BK_TILE_FLIP_Y), Some(4));
/// assert_eq!(tile_frame(0), None);
/// assert_eq!(tile_frame(BK_TILE_FLIP_X), None); // flags alone: still empty
/// let id = tile_id(6, true, true, false).unwrap();
/// assert_eq!(id & BK_TILE_FRAME_MASK, 7); // frame 6 is id 7, whatever the flips
/// assert_eq!(id & !BK_TILE_FRAME_MASK, BK_TILE_FLIP_X | BK_TILE_FLIP_Y);
/// // Turned and mirrored versions of frame 2 (id 3):
/// let quarter_cw = 3 | BK_TILE_DIAG | BK_TILE_FLIP_X;
/// let half = 3 | BK_TILE_FLIP_X | BK_TILE_FLIP_Y;
/// let quarter_ccw = 3 | BK_TILE_DIAG | BK_TILE_FLIP_Y;
/// let across_the_diagonal = 3 | BK_TILE_DIAG;
/// let across_the_other_diagonal = 3 | BK_TILE_DIAG | BK_TILE_FLIP_X | BK_TILE_FLIP_Y;
/// for id in [quarter_cw, half, quarter_ccw, across_the_diagonal, across_the_other_diagonal] {
///     assert_eq!(tile_frame(id), Some(2));
/// }
/// ```
pub fn tile_frame(id: u32) -> Option<u32> {
    (id & BK_TILE_FRAME_MASK).checked_sub(1)
}

/// Why a tile layer operation was refused. The layer is left unchanged.
///
/// ```
/// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
/// let text = "brightkiln tiles 1\nsize 2 1\ntile 8 8\nrows\n1 2q\n";
/// match TileLayer::from_text(text) {
///     Err(TileError::Parse { line, message }) => {
///         assert_eq!(line, 5);
///         println!("line {line}: {message}");
///     }
///     other => panic!("{other:?}"),
/// }
/// let mut layer = TileLayer::new(2, 2, 8.0, 8.0).unwrap();
/// assert_eq!(layer.set(2, 0, 1), Err(TileError::OutOfRange));
/// assert_eq!(layer.set_tile_size(0.0, 8.0), Err(TileError::BadValue));
/// assert!(matches!(TileLayer::load("/no/such/dir/level.txt"), Err(TileError::Io(_))));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TileError {
    /// A width or height of 0, or more than [`BK_MAX_TILE_CELLS`] cells.
    BadSize,
    /// A tile size or offset that is not finite, a tile size of 0 or less, or a layer reaching past
    /// ±[`BK_MAX_COORD`].
    BadValue,
    /// A cell outside the layer.
    OutOfRange,
    /// Text that is not a valid tile layer: the line (from 1) and what is wrong.
    Parse {
        /// The line, from 1.
        line: usize,
        /// What is wrong.
        message: String,
    },
    /// A file could not be read or written.
    Io(String),
    /// A [`TileCollider`] was synced with (or detached from) a grid while it feeds a world, or the other way round.
    WrongTarget,
    /// The grid or world a [`TileCollider`] syncs with has no shape ids left.
    OutOfIds,
}

impl fmt::Display for TileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TileError::BadSize => write!(f, "a tile layer needs 1 to {BK_MAX_TILE_CELLS} cells"),
            TileError::BadValue => f.write_str("a tile size or offset is not finite, not positive or out of range"),
            TileError::OutOfRange => f.write_str("the cell is outside the tile layer"),
            TileError::Parse { line, message } => write!(f, "tile layer line {line}: {message}"),
            TileError::Io(e) => write!(f, "tile layer file: {e}"),
            TileError::WrongTarget => {
                f.write_str("the tile collider feeds the other kind of target (a grid or a world); detach it first")
            }
            TileError::OutOfIds => f.write_str("the grid or world has no shape ids left"),
        }
    }
}

impl std::error::Error for TileError {}

/// An image and the [`SpriteSheet`] that cuts it into tiles. `I` is [`Surface`] for the software renderer, or
/// `GpuImage` for the GPU one.
#[derive(Clone, Debug)]
pub struct TileSet<I> {
    /// The image the tiles come from.
    pub image: I,
    /// How the image is cut into tiles (tile id 1 is frame 0).
    pub sheet: SpriteSheet,
}

impl<I> TileSet<I> {
    /// A tile set of `image` cut up by `sheet`.
    ///
    /// ```
    /// # use brightkiln::{tiles::TileSet, SpriteSheet, Surface};
    /// // A 64 x 32 image of 16 x 16 tiles: frames 0 to 7, ids 1 to 8.
    /// let tiles = TileSet::new(Surface::new(64, 32), SpriteSheet::grid(64, 32, 16, 16).unwrap());
    /// assert_eq!(tiles.sheet.len(), 8);
    /// ```
    pub fn new(image: I, sheet: SpriteSheet) -> Self {
        Self { image, sheet }
    }
}

/// A grid of tiles. See the [module documentation](self).
#[derive(Clone, Debug, PartialEq)]
pub struct TileLayer {
    w: u32,
    h: u32,
    tile_w: f32,
    tile_h: f32,
    offset: Vec2,
    opacity: u8,
    visible: bool,
    cells: Vec<u32>,
}

fn extent_ok(n: u32, tile: f32, offset: f32) -> bool {
    tile.is_finite() && tile > 0.0 && offset.is_finite() && offset.abs() + n as f32 * tile <= BK_MAX_COORD
}

impl TileLayer {
    /// An empty layer of `width` x `height` cells, each `tile_w` x `tile_h` world units, at offset `(0, 0)`.
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// let mut layer = TileLayer::new(4, 3, 16.0, 16.0).unwrap();
    ///
    /// assert_eq!((layer.width(), layer.height(), layer.tile_size()), (4, 3, (16.0, 16.0)));
    /// assert!(layer.tiles().iter().all(|&id| id == 0));
    /// layer.set(1, 2, 5).unwrap();
    /// assert_eq!(layer.get(1, 2), Some(5));
    /// assert_eq!(TileLayer::new(0, 3, 16.0, 16.0), Err(TileError::BadSize));
    /// assert!(TileLayer::new(4096, 4096, 1.0, 1.0).is_ok()); // 2^24 cells exactly
    /// assert_eq!(TileLayer::new(4097, 4096, 1.0, 1.0), Err(TileError::BadSize));
    /// assert_eq!(TileLayer::new(4, 3, -16.0, 16.0), Err(TileError::BadValue));
    /// ```
    pub fn new(width: u32, height: u32, tile_w: f32, tile_h: f32) -> Result<TileLayer, TileError> {
        if width == 0 || height == 0 || width as u64 * height as u64 > BK_MAX_TILE_CELLS as u64 {
            return Err(TileError::BadSize);
        }
        if !(extent_ok(width, tile_w, 0.0) && extent_ok(height, tile_h, 0.0)) {
            return Err(TileError::BadValue);
        }
        let cells = vec![0; (width * height) as usize];
        Ok(TileLayer {
            w: width,
            h: height,
            tile_w,
            tile_h,
            offset: Vec2::new(0.0, 0.0),
            opacity: 255,
            visible: true,
            cells,
        })
    }

    /// Cells across.
    pub fn width(&self) -> u32 {
        self.w
    }

    /// Cells down.
    pub fn height(&self) -> u32 {
        self.h
    }

    /// The size of a cell in world units, `(tile_w, tile_h)`.
    pub fn tile_size(&self) -> (f32, f32) {
        (self.tile_w, self.tile_h)
    }

    /// Change the cell size.
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// let mut layer = TileLayer::new(4, 3, 16.0, 16.0).unwrap();
    ///
    /// layer.set_tile_size(8.0, 32.0).unwrap();
    /// assert_eq!(layer.world_bounds(), Aabb::new(0.0, 0.0, 32.0, 96.0));
    /// ```
    pub fn set_tile_size(&mut self, tile_w: f32, tile_h: f32) -> Result<(), TileError> {
        if !(extent_ok(self.w, tile_w, self.offset.x) && extent_ok(self.h, tile_h, self.offset.y)) {
            return Err(TileError::BadValue);
        }
        (self.tile_w, self.tile_h) = (tile_w, tile_h);
        Ok(())
    }

    /// Where the layer's top-left corner is in the world.
    pub fn offset(&self) -> Vec2 {
        self.offset
    }

    /// Move the layer's top-left corner to `offset`.
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// let mut layer = TileLayer::new(4, 3, 16.0, 16.0).unwrap();
    ///
    /// layer.set_offset(Vec2::new(-32.0, 100.0)).unwrap();
    /// assert_eq!(layer.cell_rect(0, 0), Some(Aabb::new(-32.0, 100.0, 16.0, 16.0)));
    /// assert!(layer.set_offset(Vec2::new(f32::NAN, 0.0)).is_err());
    /// ```
    pub fn set_offset(&mut self, offset: Vec2) -> Result<(), TileError> {
        if !(extent_ok(self.w, self.tile_w, offset.x) && extent_ok(self.h, self.tile_h, offset.y)) {
            return Err(TileError::BadValue);
        }
        self.offset = offset;
        Ok(())
    }

    /// Opacity multiplied into every tile (255, the default, leaves them unchanged).
    pub fn opacity(&self) -> u8 {
        self.opacity
    }

    /// Set the opacity multiplied into every tile.
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// let mut layer = TileLayer::new(4, 3, 16.0, 16.0).unwrap();
    ///
    /// layer.set_opacity(128); // drawn half see-through
    /// layer.set_visible(false); // not drawn at all (the cells are kept)
    /// assert_eq!((layer.opacity(), layer.visible()), (128, false));
    /// ```
    pub fn set_opacity(&mut self, opacity: u8) {
        self.opacity = opacity;
    }

    /// Whether the layer draws (true by default).
    pub fn visible(&self) -> bool {
        self.visible
    }

    /// Show or hide the layer.
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    fn index(&self, x: u32, y: u32) -> Option<usize> {
        (x < self.w && y < self.h).then(|| (y * self.w + x) as usize)
    }

    /// The tile id at cell `(x, y)`, or `None` outside the layer.
    pub fn get(&self, x: u32, y: u32) -> Option<u32> {
        self.index(x, y).map(|i| self.cells[i])
    }

    /// Put tile id `id` at cell `(x, y)` (0 empties it).
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// let mut layer = TileLayer::new(4, 3, 16.0, 16.0).unwrap();
    ///
    /// layer.set(3, 2, tile_id(0, true, false, false).unwrap()).unwrap();
    /// assert_eq!(layer.get(3, 2), Some(1 | BK_TILE_FLIP_X));
    /// assert_eq!(layer.set(4, 0, 1), Err(TileError::OutOfRange));
    /// assert_eq!(layer.get(4, 0), None);
    /// ```
    pub fn set(&mut self, x: u32, y: u32, id: u32) -> Result<(), TileError> {
        let i = self.index(x, y).ok_or(TileError::OutOfRange)?;
        self.cells[i] = id;
        Ok(())
    }

    /// Put tile id `id` in every cell of the `w` x `h` block at `(x, y)`; the part outside the layer is ignored.
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// let mut layer = TileLayer::new(4, 3, 16.0, 16.0).unwrap();
    ///
    /// layer.fill_rect(2, 1, 10, 10, 3); // clipped to columns 2..4, rows 1..3
    /// assert_eq!(layer.tiles(), &[0, 0, 0, 0, 0, 0, 3, 3, 0, 0, 3, 3]);
    /// layer.clear();
    /// assert_eq!(layer.tiles().iter().sum::<u32>(), 0);
    /// ```
    pub fn fill_rect(&mut self, x: u32, y: u32, w: u32, h: u32, id: u32) {
        let x1 = x.saturating_add(w).min(self.w);
        let y1 = y.saturating_add(h).min(self.h);
        for yy in y..y1 {
            let row = (yy * self.w) as usize;
            for xx in x..x1 {
                self.cells[row + xx as usize] = id;
            }
        }
    }

    /// Empty every cell.
    pub fn clear(&mut self) {
        self.cells.fill(0);
    }

    /// Every cell's id, row by row from the top (`width * height` of them).
    pub fn tiles(&self) -> &[u32] {
        &self.cells
    }

    /// Every cell's id, row by row from the top, to change in place.
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// let mut layer = TileLayer::new(4, 3, 16.0, 16.0).unwrap();
    ///
    /// let w = layer.width() as usize;
    /// for (i, id) in layer.tiles_mut().iter_mut().enumerate() {
    ///     *id = if i / w == 2 { 1 } else { 0 }; // the bottom row solid
    /// }
    /// assert_eq!(layer.get(0, 2), Some(1));
    /// assert_eq!(layer.get(0, 1), Some(0));
    /// ```
    pub fn tiles_mut(&mut self) -> &mut [u32] {
        &mut self.cells
    }

    /// World x of the left edge of column `k` (`k == width` is the right edge of the layer).
    pub(crate) fn edge_x(&self, k: u32) -> f32 {
        self.offset.x + k as f32 * self.tile_w
    }

    pub(crate) fn edge_y(&self, k: u32) -> f32 {
        self.offset.y + k as f32 * self.tile_h
    }

    /// The world rectangle of cell `(x, y)`, or `None` outside the layer.
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// let mut layer = TileLayer::new(4, 3, 16.0, 16.0).unwrap();
    ///
    /// assert_eq!(layer.cell_rect(1, 2), Some(Aabb::new(16.0, 32.0, 16.0, 16.0)));
    /// assert_eq!(layer.cell_rect(4, 0), None);
    /// ```
    pub fn cell_rect(&self, x: u32, y: u32) -> Option<Aabb> {
        self.index(x, y)?;
        Some(Aabb {
            min: Vec2::new(self.edge_x(x), self.edge_y(y)),
            max: Vec2::new(self.edge_x(x + 1), self.edge_y(y + 1)),
        })
    }

    /// The world rectangle the whole layer covers.
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// # use brightkiln::{camera::Camera2D, Rect};
    /// let layer = TileLayer::new(40, 12, 16.0, 16.0).unwrap();
    /// assert_eq!(layer.world_bounds(), Aabb::new(0.0, 0.0, 640.0, 192.0));
    /// let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 320, h: 180 }).unwrap();
    /// cam.set_bounds(Some(layer.world_bounds())).unwrap(); // never show past the level's edges
    /// ```
    pub fn world_bounds(&self) -> Aabb {
        Aabb {
            min: Vec2::new(self.edge_x(0), self.edge_y(0)),
            max: Vec2::new(self.edge_x(self.w), self.edge_y(self.h)),
        }
    }

    /// The cell that world point `p` lies in (a point on an edge belongs to the cell right of or below it), or
    /// `None` outside the layer.
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// let mut layer = TileLayer::new(4, 3, 16.0, 16.0).unwrap();
    ///
    /// assert_eq!(layer.cell_at(Vec2::new(20.0, 40.0)), Some((1, 2)));
    /// assert_eq!(layer.cell_at(Vec2::new(16.0, 0.0)), Some((1, 0))); // on an edge: the cell to the right
    /// assert_eq!(layer.cell_at(Vec2::new(-1.0, 0.0)), None);
    /// ```
    pub fn cell_at(&self, p: Vec2) -> Option<(u32, u32)> {
        let fx = ((p.x - self.offset.x) / self.tile_w).floor();
        let fy = ((p.y - self.offset.y) / self.tile_h).floor();
        if !(fx >= 0.0 && fy >= 0.0 && fx < self.w as f32 && fy < self.h as f32) {
            return None;
        }
        Some((fx as u32, fy as u32))
    }

    /// The block of cells that touch world rectangle `r`, as `(x0, y0, x1, y1)` with `x0..x1` and `y0..y1`
    /// half-open and inside the layer (empty when `r` misses it). It may hold one extra cell on each side.
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// let mut layer = TileLayer::new(4, 3, 16.0, 16.0).unwrap();
    ///
    /// let (x0, y0, x1, y1) = layer.cells_in(Aabb::new(20.0, 20.0, 10.0, 10.0));
    /// assert!(x0 <= 1 && x1 >= 2 && y0 <= 1 && y1 >= 2); // cell (1, 1), perhaps a neighbour more
    /// assert!(x1 <= 4 && y1 <= 3);
    /// let (x0, _, x1, _) = layer.cells_in(Aabb::new(500.0, 0.0, 10.0, 10.0));
    /// assert_eq!(x0, x1); // misses the layer: empty
    /// ```
    pub fn cells_in(&self, r: Aabb) -> (u32, u32, u32, u32) {
        let range = |lo: f32, hi: f32, off: f32, size: f32, n: u32| -> (u32, u32) {
            let a = ((lo - off) / size).floor() - 1.0;
            let b = ((hi - off) / size).floor() + 2.0;
            if a.is_nan() || b.is_nan() {
                return (0, 0);
            }
            let a = a.clamp(0.0, n as f32) as u32;
            let b = b.clamp(0.0, n as f32) as u32;
            (a, b.max(a))
        };
        let (x0, x1) = range(r.min.x, r.max.x, self.offset.x, self.tile_w, self.w);
        let (y0, y1) = range(r.min.y, r.max.y, self.offset.y, self.tile_h, self.h);
        (x0, y0, x1, y1)
    }

    /// Call `f` with the plan of every visible tile the camera can see, top row first, left to right. `image` is the
    /// tile set image's size and `clip` the destination's clip.
    pub(crate) fn for_each_plan(
        &self,
        sheet: &SpriteSheet,
        image: (u32, u32),
        camera: &Camera2D,
        clip: (i64, i64, i64, i64),
        mut f: impl FnMut(Plan),
    ) {
        if !self.visible || self.opacity == 0 {
            return;
        }
        let vp = camera.viewport();
        let clip = (
            clip.0.max(vp.x as i64),
            clip.1.max(vp.y as i64),
            clip.2.min(vp.x as i64 + vp.w as i64),
            clip.3.min(vp.y as i64 + vp.h as i64),
        );
        if clip.0 >= clip.2 || clip.1 >= clip.3 {
            return;
        }
        let (x0, y0, x1, y1) = self.cells_in(camera.visible_world());
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        // Screen edges, each computed once, so neighbouring cells share them exactly.
        let screen = |x: f32, y: f32| {
            let r = camera.world_rect_to_screen(Aabb { min: Vec2::new(x, y), max: Vec2::new(x, y) });
            (r.x as i64, r.y as i64)
        };
        let xs: Vec<i64> = (x0..=x1).map(|k| screen(self.edge_x(k), 0.0).0).collect();
        let ys: Vec<i64> = (y0..=y1).map(|k| screen(0.0, self.edge_y(k)).1).collect();
        for (j, y) in (y0..y1).enumerate() {
            let (sy0, sy1) = (ys[j], ys[j + 1]);
            if sy1 <= clip.1 || sy0 >= clip.3 || sy1 <= sy0 {
                continue;
            }
            let row = (y * self.w) as usize;
            for (i, x) in (x0..x1).enumerate() {
                let id = self.cells[row + x as usize];
                let Some(frame) = tile_frame(id) else { continue };
                let (sx0, sx1) = (xs[i], xs[i + 1]);
                if sx1 <= clip.0 || sx0 >= clip.2 || sx1 <= sx0 {
                    continue;
                }
                let Some(area) = sheet.frame(frame) else { continue };
                let dst = Rect { x: sx0 as i32, y: sy0 as i32, w: (sx1 - sx0) as i32, h: (sy1 - sy0) as i32 };
                let (fx, fy, fd) = (id & BK_TILE_FLIP_X != 0, id & BK_TILE_FLIP_Y != 0, id & BK_TILE_DIAG != 0);
                if let Some(p) = Plan::to_rect(image.0, image.1, area, dst, fx, fy, fd, self.opacity, clip) {
                    f(p);
                }
            }
        }
    }

    /// The layer in the text format (see the [module documentation](self)). Loading it back gives an equal layer.
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// let mut layer = TileLayer::new(3, 1, 8.0, 8.0).unwrap();
    /// layer.set(1, 0, 2 | BK_TILE_FLIP_X | BK_TILE_DIAG).unwrap();
    /// let text = layer.to_text();
    /// assert!(text.starts_with("brightkiln tiles 1\n"));
    /// assert!(text.ends_with("rows\n. 2xd .\n"));
    /// ```
    pub fn to_text(&self) -> String {
        let mut s = String::from("brightkiln tiles 1\n");
        s += &format!("size {} {}\n", self.w, self.h);
        s += &format!("tile {} {}\n", self.tile_w, self.tile_h);
        s += &format!("offset {} {}\n", self.offset.x, self.offset.y);
        s += &format!("opacity {}\n", self.opacity);
        s += &format!("visible {}\n", self.visible as u8);
        s += "rows\n";
        for row in self.cells.chunks(self.w as usize) {
            for (i, &id) in row.iter().enumerate() {
                if i > 0 {
                    s.push(' ');
                }
                if id & BK_TILE_FRAME_MASK == 0 {
                    s.push('.');
                    continue;
                }
                s += &(id & BK_TILE_FRAME_MASK).to_string();
                for (bit, c) in [(BK_TILE_FLIP_X, 'x'), (BK_TILE_FLIP_Y, 'y'), (BK_TILE_DIAG, 'd')] {
                    if id & bit != 0 {
                        s.push(c);
                    }
                }
            }
            s.push('\n');
        }
        s
    }

    /// A layer from the text format (see the [module documentation](self)).
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// let layer = TileLayer::from_text(
    ///     "brightkiln tiles 1
    /// ## a ledge with a turned corner tile
    /// size 3 2
    /// tile 16 16
    /// offset 0 -32
    /// opacity 200
    /// rows
    /// 1 1 2xd
    /// . . 3y
    /// ",
    /// )
    /// .unwrap();
    /// assert_eq!(layer.get(2, 0), Some(2 | BK_TILE_FLIP_X | BK_TILE_DIAG));
    /// assert_eq!(layer.get(2, 1), Some(3 | BK_TILE_FLIP_Y));
    /// assert_eq!((layer.offset(), layer.opacity(), layer.visible()), (Vec2::new(0.0, -32.0), 200, true));
    /// ```
    pub fn from_text(text: &str) -> Result<TileLayer, TileError> {
        let err = |line: usize, m: &str| TileError::Parse { line, message: m.to_string() };
        let mut lines = text
            .lines()
            .enumerate()
            .map(|(i, l)| (i + 1, l.split('#').next().unwrap_or("").trim()))
            .filter(|(_, l)| !l.is_empty());
        let last = text.lines().count().max(1);
        match lines.next() {
            Some((_, "brightkiln tiles 1")) => {}
            Some((n, _)) => return Err(err(n, "expected \"brightkiln tiles 1\"")),
            None => return Err(err(1, "empty text")),
        }
        let (mut size, mut tile, mut offset) = (None, None, (0.0f32, 0.0f32));
        let (mut opacity, mut visible) = (255u8, true);
        let mut seen: Vec<&str> = Vec::new();
        loop {
            let Some((n, l)) = lines.next() else { return Err(err(last, "missing \"rows\"")) };
            if l == "rows" {
                break;
            }
            let words: Vec<&str> = l.split_whitespace().collect();
            let key = words[0];
            if seen.contains(&key) {
                return Err(err(n, &format!("\"{key}\" given twice")));
            }
            let args = &words[1..];
            let count =
                |k: usize| if args.len() == k { Ok(()) } else { Err(err(n, &format!("\"{key}\" takes {k} values"))) };
            let num = |s: &str| -> Result<f32, TileError> {
                s.parse::<f32>().ok().filter(|v| v.is_finite()).ok_or_else(|| err(n, &format!("bad number \"{s}\"")))
            };
            let int = |s: &str| s.parse::<u32>().map_err(|_| err(n, &format!("bad whole number \"{s}\"")));
            match key {
                "size" => {
                    count(2)?;
                    size = Some((int(args[0])?, int(args[1])?));
                }
                "tile" => {
                    count(2)?;
                    tile = Some((num(args[0])?, num(args[1])?));
                }
                "offset" => {
                    count(2)?;
                    offset = (num(args[0])?, num(args[1])?);
                }
                "opacity" => {
                    count(1)?;
                    opacity = args[0].parse().map_err(|_| err(n, "opacity must be 0 to 255"))?;
                }
                "visible" => {
                    count(1)?;
                    visible = match args[0] {
                        "1" => true,
                        "0" => false,
                        _ => return Err(err(n, "visible must be 0 or 1")),
                    };
                }
                _ => return Err(err(n, &format!("unknown setting \"{key}\""))),
            }
            seen.push(key);
        }
        let (Some((w, h)), Some((tw, th))) = (size, tile) else {
            return Err(err(last, "\"size\" and \"tile\" are needed before \"rows\""));
        };
        let mut layer = TileLayer::new(w, h, tw, th).map_err(|e| err(last, &e.to_string()))?;
        layer.set_offset(Vec2::new(offset.0, offset.1)).map_err(|e| err(last, &e.to_string()))?;
        layer.opacity = opacity;
        layer.visible = visible;
        for y in 0..h {
            let Some((n, l)) = lines.next() else { return Err(err(last, &format!("expected {h} rows, found {y}"))) };
            let mut count = 0u32;
            for tok in l.split_whitespace() {
                if count == w {
                    return Err(err(n, &format!("more than {w} cells in the row")));
                }
                let id = parse_cell(tok).ok_or_else(|| err(n, &format!("bad cell \"{tok}\"")))?;
                layer.cells[(y * w + count) as usize] = id;
                count += 1;
            }
            if count != w {
                return Err(err(n, &format!("expected {w} cells in the row, found {count}")));
            }
        }
        if let Some((n, _)) = lines.next() {
            return Err(err(n, "text after the last row"));
        }
        Ok(layer)
    }

    /// Load a layer from a text file.
    pub fn load(path: impl AsRef<Path>) -> Result<TileLayer, TileError> {
        let text = std::fs::read_to_string(path).map_err(|e| TileError::Io(e.to_string()))?;
        Self::from_text(&text)
    }

    /// Save the layer to a text file.
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// let path = std::env::temp_dir().join(format!("brightkiln_doc_tiles_{}.txt", std::process::id()));
    /// let mut layer = TileLayer::new(2, 2, 8.0, 8.0).unwrap();
    /// layer.set(0, 1, 4).unwrap();
    /// layer.save(&path).unwrap();
    /// assert_eq!(TileLayer::load(&path).unwrap(), layer);
    /// std::fs::remove_file(&path).unwrap();
    /// ```
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), TileError> {
        std::fs::write(path, self.to_text()).map_err(|e| TileError::Io(e.to_string()))
    }
}

/// One cell of the text format: `.` or digits then `x`, `y`, `d` (each optional, in that order).
fn parse_cell(tok: &str) -> Option<u32> {
    if tok == "." {
        return Some(0);
    }
    let digits = tok.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || (digits > 1 && tok.starts_with('0')) {
        return None;
    }
    let n: u32 = tok[..digits].parse().ok()?;
    if n == 0 || n > BK_TILE_FRAME_MASK {
        return None;
    }
    let mut id = n;
    let mut rest = &tok[digits..];
    for (c, bit) in [('x', BK_TILE_FLIP_X), ('y', BK_TILE_FLIP_Y), ('d', BK_TILE_DIAG)] {
        if let Some(r) = rest.strip_prefix(c) {
            id |= bit;
            rest = r;
        }
    }
    rest.is_empty().then_some(id)
}

impl Surface {
    /// Draw the cells of `layer` that `camera` can see, from `tiles`, inside the camera's viewport and this
    /// surface's clip. See the [`tiles` module](crate::tiles).
    ///
    /// ```
    /// # use brightkiln::{collide::{Aabb, Vec2}, tiles::*, TileError};
    /// # use brightkiln::{camera::Camera2D, tiles::*, Color, Rect, SpriteSheet, Surface};
    /// let mut image = Surface::new(8, 8);
    /// image.fill(Color::new(0, 200, 0, 255));
    /// let tiles = TileSet::new(image, SpriteSheet::grid(8, 8, 8, 8).unwrap());
    /// let mut layer = TileLayer::new(8, 8, 8.0, 8.0).unwrap();
    /// layer.fill_rect(0, 0, 8, 8, 1);
    /// layer.set_opacity(255);
    /// // A camera drawing into the right half of a 64 x 64 screen, which is also clipped to its top half.
    /// let cam = Camera2D::new(Rect { x: 32, y: 0, w: 32, h: 64 }).unwrap();
    /// let mut screen = Surface::new(64, 64);
    /// screen.set_clip(Some(Rect { x: 0, y: 0, w: 64, h: 32 }));
    /// screen.draw_tiles(&layer, &tiles, &cam);
    /// assert_eq!(screen.get(40, 10), Some(Color::new(0, 200, 0, 255))); // in the viewport and the clip
    /// assert_eq!(screen.get(10, 10), Some(Color::new(0, 0, 0, 0))); // outside the viewport
    /// assert_eq!(screen.get(40, 50), Some(Color::new(0, 0, 0, 0))); // outside the clip
    /// ```
    pub fn draw_tiles(&mut self, layer: &TileLayer, tiles: &TileSet<Surface>, camera: &Camera2D) {
        self.draw_tiles_from(layer, &tiles.image, &tiles.sheet, camera);
    }

    /// [`draw_tiles`](Self::draw_tiles) from a borrowed image and sheet (the C API's tile set).
    pub(crate) fn draw_tiles_from(
        &mut self,
        layer: &TileLayer,
        image: &Surface,
        sheet: &SpriteSheet,
        camera: &Camera2D,
    ) {
        let size = (image.width(), image.height());
        let clip = self.clip_i64();
        layer.for_each_plan(sheet, size, camera, clip, |p| self.draw_plan(image, &p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;

    fn quad_image() -> Surface {
        // A 2 x 2 image with four different colours, so every flip and turn is visible.
        let mut img = Surface::new(2, 2);
        img.set(0, 0, Color::new(255, 0, 0, 255));
        img.set(1, 0, Color::new(0, 255, 0, 255));
        img.set(0, 1, Color::new(0, 0, 255, 255));
        img.set(1, 1, Color::new(255, 255, 0, 255));
        img
    }

    fn draw_one(id: u32) -> Surface {
        let set = TileSet::new(quad_image(), SpriteSheet::grid(2, 2, 2, 2).unwrap());
        let mut layer = TileLayer::new(1, 1, 2.0, 2.0).unwrap();
        layer.set(0, 0, id).unwrap();
        let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 2, h: 2 }).unwrap();
        cam.set_center(Vec2::new(1.0, 1.0)).unwrap();
        let mut s = Surface::new(2, 2);
        s.draw_tiles(&layer, &set, &cam);
        s
    }

    fn corners(s: &Surface) -> [Color; 4] {
        [s.get(0, 0).unwrap(), s.get(1, 0).unwrap(), s.get(0, 1).unwrap(), s.get(1, 1).unwrap()]
    }

    #[test]
    fn flips_and_turns() {
        let [r, g, b, y] = corners(&quad_image());
        assert_eq!(corners(&draw_one(1)), [r, g, b, y]);
        assert_eq!(corners(&draw_one(1 | BK_TILE_FLIP_X)), [g, r, y, b]);
        assert_eq!(corners(&draw_one(1 | BK_TILE_FLIP_Y)), [b, y, r, g]);
        assert_eq!(corners(&draw_one(1 | BK_TILE_DIAG)), [r, b, g, y]);
        assert_eq!(corners(&draw_one(1 | BK_TILE_DIAG | BK_TILE_FLIP_X)), [b, r, y, g]); // quarter turn clockwise
        assert_eq!(corners(&draw_one(1 | BK_TILE_FLIP_X | BK_TILE_FLIP_Y)), [y, b, g, r]); // half turn
        assert_eq!(corners(&draw_one(1 | BK_TILE_DIAG | BK_TILE_FLIP_Y)), [g, y, r, b]); // quarter turn anticlockwise
        assert_eq!(corners(&draw_one(0)), [Color::new(0, 0, 0, 0); 4]);
        assert_eq!(corners(&draw_one(2)), [Color::new(0, 0, 0, 0); 4]); // no frame 1: skipped
    }

    #[test]
    fn ids_and_frames() {
        assert_eq!(tile_id(0, false, false, false), Some(1));
        assert_eq!(tile_id(BK_TILE_FRAME_MASK - 1, true, true, true), Some(u32::MAX));
        assert_eq!(tile_id(BK_TILE_FRAME_MASK, false, false, false), None);
        assert_eq!(tile_frame(0), None);
        assert_eq!(tile_frame(BK_TILE_FLIP_X), None);
        assert_eq!(tile_frame(3 | BK_TILE_DIAG), Some(2));
    }

    #[test]
    fn layer_checks() {
        assert_eq!(TileLayer::new(0, 1, 1.0, 1.0), Err(TileError::BadSize));
        assert_eq!(TileLayer::new(5000, 5000, 1.0, 1.0), Err(TileError::BadSize));
        assert_eq!(TileLayer::new(2, 2, 0.0, 1.0), Err(TileError::BadValue));
        assert_eq!(TileLayer::new(2, 2, f32::NAN, 1.0), Err(TileError::BadValue));
        assert_eq!(TileLayer::new(2, 2, 2e9, 1.0), Err(TileError::BadValue));
        let mut l = TileLayer::new(3, 2, 10.0, 5.0).unwrap();
        assert_eq!(l.set(3, 0, 1), Err(TileError::OutOfRange));
        assert_eq!(l.set_offset(Vec2::new(f32::INFINITY, 0.0)), Err(TileError::BadValue));
        l.set_offset(Vec2::new(-5.0, 10.0)).unwrap();
        l.fill_rect(1, 1, 9, 9, 7);
        assert_eq!(l.tiles(), &[0, 0, 0, 0, 7, 7]);
        assert_eq!(l.cell_at(Vec2::new(-5.0, 10.0)), Some((0, 0)));
        assert_eq!(l.cell_at(Vec2::new(24.9, 19.9)), Some((2, 1)));
        assert_eq!(l.cell_at(Vec2::new(25.0, 10.0)), None);
        assert_eq!(l.cell_rect(1, 1), Some(Aabb::new(5.0, 15.0, 10.0, 5.0)));
        assert_eq!(l.world_bounds(), Aabb::new(-5.0, 10.0, 30.0, 10.0));
        assert_eq!(l.cells_in(Aabb::new(100.0, 0.0, 5.0, 5.0)), (3, 0, 3, 1));
        l.clear();
        assert!(l.tiles().iter().all(|&t| t == 0));
    }

    #[test]
    fn text_round_trip_and_errors() {
        let mut l = TileLayer::new(3, 2, 16.5, 8.0).unwrap();
        l.set_offset(Vec2::new(-0.1, 3.0)).unwrap();
        l.set_opacity(128);
        l.set_visible(false);
        l.set(0, 0, 1).unwrap();
        l.set(2, 0, 12 | BK_TILE_FLIP_X | BK_TILE_DIAG).unwrap();
        l.set(1, 1, BK_TILE_FRAME_MASK | BK_TILE_FLIP_Y).unwrap();
        let t = l.to_text();
        assert!(t.contains("1 . 12xd\n"));
        assert_eq!(TileLayer::from_text(&t).unwrap(), l);

        let ok = "# map\nbrightkiln tiles 1\nsize 2 1\ntile 4 4 # cells\nrows\n\n1y .\n";
        let m = TileLayer::from_text(ok).unwrap();
        assert_eq!(m.tiles(), &[1 | BK_TILE_FLIP_Y, 0]);
        let line = |t: &str| match TileLayer::from_text(t) {
            Err(TileError::Parse { line, .. }) => line,
            other => panic!("{other:?}"),
        };
        assert_eq!(line("brightkiln tiles 2\n"), 1);
        assert_eq!(line("brightkiln tiles 1\nsize 2 1\ntile 4 4\nrows\n1 dx\n"), 5);
        assert_eq!(line("brightkiln tiles 1\nsize 2 1\ntile 4 4\nrows\n1 1 1\n"), 5);
        assert_eq!(line("brightkiln tiles 1\nsize 2 1\ntile 4 4\nrows\n1\n"), 5);
        assert_eq!(line("brightkiln tiles 1\nsize 2 2\ntile 4 4\nrows\n1 1\n"), 5);
        assert_eq!(line("brightkiln tiles 1\nsize 1 1\ntile 4 4\nrows\n1\n1\n"), 6);
        assert_eq!(line("brightkiln tiles 1\nsize 1 1\nsize 1 1\n"), 3);
        assert_eq!(line("brightkiln tiles 1\nsize 1 1\ntile 4 nan\nrows\n1\n"), 3);
        assert_eq!(line("brightkiln tiles 1\nsize 1 1\ntile 4 4\nopacity 256\nrows\n1\n"), 4);
        assert_eq!(line("brightkiln tiles 1\nsize 1 1\nrows\n1\n"), 4);
        for bad in ["0", "01", "1dx", "1xx", "x", "-1", ".x", "536870912"] {
            assert_eq!(parse_cell(bad), None, "{bad}");
        }
        assert_eq!(parse_cell("536870911xyd"), Some(u32::MAX));
    }

    #[test]
    fn stretches_to_cell_and_respects_viewport_clip_and_opacity() {
        let mut img = Surface::new(4, 4);
        img.fill(Color::new(10, 20, 30, 255));
        let set = TileSet::new(img, SpriteSheet::grid(4, 4, 4, 4).unwrap());
        let mut layer = TileLayer::new(10, 10, 3.0, 3.0).unwrap();
        layer.fill_rect(0, 0, 10, 10, 1);
        let mut cam = Camera2D::new(Rect { x: 5, y: 5, w: 20, h: 10 }).unwrap();
        cam.set_center(Vec2::new(15.0, 15.0)).unwrap();
        let mut s = Surface::new(40, 40);
        s.draw_tiles(&layer, &set, &cam);
        for y in 0..40 {
            for x in 0..40 {
                let inside = (5..25).contains(&x) && (5..15).contains(&y);
                assert_eq!(s.get(x, y).unwrap().a == 255, inside, "{x},{y}");
            }
        }
        layer.set_opacity(0);
        let mut t = Surface::new(40, 40);
        t.draw_tiles(&layer, &set, &cam);
        assert!(t.get(10, 10).unwrap().a == 0);
        layer.set_opacity(255);
        layer.set_visible(false);
        t.draw_tiles(&layer, &set, &cam);
        assert!(t.get(10, 10).unwrap().a == 0);
    }
}
