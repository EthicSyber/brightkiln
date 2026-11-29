//! Selections (0.34 2b): a grey coverage mask over the canvas, made from shapes, colours and layers, combined
//! and changed. See [`SelectOp`] and the editor guide's "Selections".

use super::*;
use crate::imaging::filter::{gaussian_blur, FilterOptions, GaussianBlur, Light};
use crate::imaging::path::{self, Path};
use crate::imaging::resample::{Projective, Sampler};

/// The largest radius of [`SelectOp::Grow`] and [`SelectOp::Shrink`].
const MAX_GROW: u32 = 500;
/// The largest radius of [`SelectOp::Feather`].
const MAX_FEATHER: f32 = 1000.0;
/// The largest width of [`SelectOp::Border`].
const MAX_BORDER: u32 = 200;

/// Where a tool reads the canvas's colours from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Sample {
    /// The whole document as drawn ([`Document::flatten`]).
    #[default]
    Merged,
    /// One pixel layer's own pixels at their place on the canvas (transparent where it has none; not its
    /// opacity, mask or blend mode).
    Layer(LayerId),
}

/// What a layer gives a selection: its alpha or its mask.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum LayerSource {
    /// A pixel layer's alpha at its place on the canvas (0 where it has no pixels).
    #[default]
    Alpha,
    /// The layer's mask at its place (its outside value outside it; a mask turned off still gives its values).
    Mask,
}

/// How a new selection meets the one there is (no selection counts as nothing selected).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Combine {
    /// The new selection replaces the old.
    #[default]
    Replace,
    /// Selected where either is: the larger value.
    Add,
    /// The old with the new taken out: old times one minus new, rounded to the nearest code.
    Subtract,
    /// Selected where both are: the smaller value.
    Intersect,
}

/// The magic wand: the pixels whose colour is near the colour at `(x, y)`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Wand {
    /// The pixel whose colour is matched (on the canvas).
    pub x: i32,
    /// See [`Wand::x`].
    pub y: i32,
    /// How far a colour may be, from 0 to 255 in 8-bit units at both depths (default 32): a pixel matches when
    /// none of its four samples differs from the matched colour's by more (straight colour; pixels of alpha 0
    /// count as all zero).
    pub tolerance: f32,
    /// Only the matching pixels joined to `(x, y)` through matching pixels (default `true`), else every
    /// matching pixel.
    pub contiguous: bool,
    /// Pixels touching only at a corner are joined too (8 neighbours; default `false`: 4).
    pub diagonal: bool,
    /// Where colours are read.
    pub sample: Sample,
}

impl Default for Wand {
    fn default() -> Wand {
        Wand { x: 0, y: 0, tolerance: 32.0, contiguous: true, diagonal: false, sample: Sample::Merged }
    }
}

impl Wand {
    /// The wand at `(x, y)` with the default settings.
    pub fn at(x: i32, y: i32) -> Wand {
        Wand { x, y, ..Wand::default() }
    }
}

/// A colour range: every pixel by how near its colour is to `color`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ColorRange {
    /// The colour, straight RGBA from 0 to 1.
    pub color: [f32; 4],
    /// From 0 to 255 in 8-bit units (default 32): a pixel whose largest sample difference `d` is at most this is
    /// selected fully.
    pub tolerance: f32,
    /// From 0 to 255 (default 0): beyond the tolerance the selection falls linearly to 0 at `tolerance +
    /// softness`.
    pub softness: f32,
    /// Where colours are read.
    pub sample: Sample,
}

impl Default for ColorRange {
    fn default() -> ColorRange {
        ColorRange { color: [0.0, 0.0, 0.0, 1.0], tolerance: 32.0, softness: 0.0, sample: Sample::Merged }
    }
}

/// A change to the selection: what [`Command::Select`] applies.
///
/// The ops that make a selection (the shapes, the wand, the colour range, a layer's alpha or mask, a mask given)
/// meet the selection there is by a [`Combine`]; the others change it as it is and take only
/// [`Combine::Replace`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SelectOp {
    /// A rectangle (canvas coordinates, any fraction of a pixel).
    Rect {
        /// The left edge.
        x: f32,
        /// The top edge.
        y: f32,
        /// The width.
        w: f32,
        /// The height.
        h: f32,
        /// Edges by covered area (else by pixel centre).
        antialias: bool,
    },
    /// The ellipse filling a rectangle.
    Ellipse {
        /// The rectangle's left edge.
        x: f32,
        /// Its top edge.
        y: f32,
        /// Its width.
        w: f32,
        /// Its height.
        h: f32,
        /// Edges by covered area (else by pixel centre).
        antialias: bool,
    },
    /// A closed polygon (the nonzero rule).
    Polygon {
        /// Its corners.
        points: Vec<[f32; 2]>,
        /// Edges by covered area (else by pixel centre).
        antialias: bool,
    },
    /// A freehand outline, closed: a polygon through the points drawn, named as the lasso tool's step.
    Lasso {
        /// The points drawn.
        points: Vec<[f32; 2]>,
        /// Edges by covered area (else by pixel centre).
        antialias: bool,
    },
    /// The magic wand.
    Wand(Wand),
    /// A colour range.
    ColorRange(ColorRange),
    /// A layer's alpha or mask.
    FromLayer {
        /// The layer.
        id: LayerId,
        /// Which.
        source: LayerSource,
    },
    /// A mask given: a canvas-sized raster converted to grey at the document's depth (colour by Rec. 709 luma,
    /// alpha not used). `None` is the same as [`SelectOp::None`].
    Set(Option<Raster>),
    /// Everything.
    All,
    /// Nothing: no selection.
    None,
    /// One minus the selection (with none, everything).
    Invert,
    /// The largest value within `r` pixels (a disc, `dx² + dy² ≤ r²`, inside the canvas), r up to 500.
    Grow(u32),
    /// The smallest value within `r` pixels inside the canvas (so the canvas's edge does not wear it away).
    Shrink(u32),
    /// Softens the edges: a Gaussian blur of standard deviation `r / 2` on the stored values, the canvas's edge
    /// pixels extended (`r` from 0 to 1000).
    Feather(f32),
    /// A band `w` pixels wide along the edges: grown by `ceil(w / 2)`, minus shrunk by `floor(w / 2)` (w up to
    /// 200).
    Border(u32),
    /// Moves the selection by whole pixels (what leaves the canvas is lost; what comes in is unselected).
    Translate {
        /// Pixels to the right.
        dx: i32,
        /// Pixels down.
        dy: i32,
    },
    /// Maps the selection through `map` (canvas to canvas) onto the canvas, bilinearly (or with the nearest pixel),
    /// as [`resample::project`](crate::imaging::resample::project) maps it (an affine map as
    /// [`resample::transform`](crate::imaging::resample::transform) does); fails for a map that is not finite, is
    /// singular, or puts a corner of the selection's bounds behind the horizon.
    Transform {
        /// The map.
        map: Projective,
        /// The nearest pixel instead of bilinear.
        nearest: bool,
    },
}

impl SelectOp {
    /// Whether the op makes a selection that meets the old one (else it changes the one there is).
    pub fn combines(&self) -> bool {
        matches!(
            self,
            SelectOp::Rect { .. }
                | SelectOp::Ellipse { .. }
                | SelectOp::Polygon { .. }
                | SelectOp::Lasso { .. }
                | SelectOp::Wand(_)
                | SelectOp::ColorRange(_)
                | SelectOp::FromLayer { .. }
                | SelectOp::Set(Some(_))
        )
    }

    /// The name of a step holding this op alone.
    pub fn name(&self) -> &'static str {
        match self {
            SelectOp::Rect { .. } => "select rectangle",
            SelectOp::Ellipse { .. } => "select ellipse",
            SelectOp::Polygon { .. } => "select polygon",
            SelectOp::Lasso { .. } => "lasso",
            SelectOp::Wand(_) => "magic wand",
            SelectOp::ColorRange(_) => "color range",
            SelectOp::FromLayer { .. } => "selection from layer",
            SelectOp::Set(Some(_)) => "set selection",
            SelectOp::All => "select all",
            SelectOp::None | SelectOp::Set(None) => "deselect",
            SelectOp::Invert => "invert selection",
            SelectOp::Grow(_) => "grow selection",
            SelectOp::Shrink(_) => "shrink selection",
            SelectOp::Feather(_) => "feather selection",
            SelectOp::Border(_) => "border selection",
            SelectOp::Translate { .. } => "move selection",
            SelectOp::Transform { .. } => "transform selection",
        }
    }
}

// ------------------------------------------------------------------ codes

/// The largest code of a depth.
fn top(fmt: PixelFormat) -> u32 {
    if fmt.depth == Depth::U16 {
        65535
    } else {
        255
    }
}

/// Grey codes of a whole canvas, row by row.
pub(super) struct Codes {
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) v: Vec<u16>,
}

impl Codes {
    fn zero(w: usize, h: usize) -> Result<Codes, ImagingError> {
        let n = w * h;
        let mut v = Vec::new();
        v.try_reserve_exact(n).map_err(|_| ImagingError::limit("not enough memory for the selection"))?;
        v.resize(n, 0);
        Ok(Codes { w, h, v })
    }

    fn of(r: &Raster) -> Result<Codes, ImagingError> {
        let (w, h) = (r.width() as usize, r.height() as usize);
        let mut c = Codes::zero(w, h)?;
        let bpp = r.format().bytes_per_pixel();
        let mut row = vec![0u8; w * bpp];
        for y in 0..h {
            r.raw_row(0, y as u32, &mut row);
            let out = &mut c.v[y * w..(y + 1) * w];
            if bpp == 2 {
                for (o, b) in out.iter_mut().zip(row.as_chunks::<2>().0) {
                    *o = u16::from_ne_bytes(*b);
                }
            } else {
                for (o, b) in out.iter_mut().zip(&row) {
                    *o = *b as u16;
                }
            }
        }
        Ok(c)
    }

    fn raster(&self, fmt: PixelFormat) -> Result<Raster, ImagingError> {
        let mut r = blank(self.w as u32, self.h as u32, fmt)?;
        let bpp = fmt.bytes_per_pixel();
        let mut row = vec![0u8; self.w * bpp];
        for y in 0..self.h {
            let line = &self.v[y * self.w..(y + 1) * self.w];
            if line.iter().all(|&v| v == 0) {
                continue;
            }
            if bpp == 2 {
                for (o, v) in row.as_chunks_mut::<2>().0.iter_mut().zip(line) {
                    *o = v.to_ne_bytes();
                }
            } else {
                for (o, v) in row.iter_mut().zip(line) {
                    *o = *v as u8;
                }
            }
            r.put_row(0, y as u32, &row);
        }
        Ok(r)
    }
}

/// A raster of zeros whose tiles of one size share one buffer (copy on write).
pub(crate) fn blank(w: u32, h: u32, fmt: PixelFormat) -> Result<Raster, ImagingError> {
    filled(w, h, fmt, 0)
}

/// A grey raster of one code whose tiles of one size share one buffer.
fn filled(w: u32, h: u32, fmt: PixelFormat, code: u32) -> Result<Raster, ImagingError> {
    let shell = Raster::shell(w, h, fmt)?;
    let bpp = fmt.bytes_per_pixel();
    let mut bufs: HashMap<usize, Arc<Vec<u8>>> = HashMap::new();
    let mut tiles = Vec::with_capacity(shell.tile_count());
    for t in 0..shell.tile_count() {
        let r = shell.tile_rect(t);
        let n = r.w as usize * r.h as usize * bpp;
        let b = match bufs.get(&n) {
            Some(b) => b.clone(),
            None => {
                let mut v = crate::imaging::raster::alloc_zeroed(n)?;
                if code != 0 {
                    if bpp == 2 {
                        for p in v.as_chunks_mut::<2>().0 {
                            *p = (code as u16).to_ne_bytes();
                        }
                    } else {
                        v.iter_mut().for_each(|b| *b = code as u8);
                    }
                }
                let b = Arc::new(v);
                bufs.insert(n, b.clone());
                b
            }
        };
        tiles.push(b);
    }
    Ok(shell.with_tiles(tiles))
}

/// Coverage from 0 to 1 as the nearest code.
fn code(c: f32, m: u32) -> u16 {
    (c as f64 * m as f64 + 0.5).floor() as u16
}

/// `a` times one minus `b`, rounded to the nearest code (half up).
pub(super) fn sub_code(a: u16, b: u16, m: u32) -> u16 {
    let p = a as u64 * (m - b as u32) as u64;
    ((2 * p + m as u64) / (2 * m as u64)) as u16
}

/// Meets `new` with the selection `old` (`None`: nothing selected) tile by tile, sharing the tiles that do not
/// change.
fn combine(old: Option<&Raster>, new: Raster, how: Combine, m: u32) -> Raster {
    let Some(old) = old else {
        return match how {
            Combine::Replace | Combine::Add => new,
            // nothing selected stays nothing
            Combine::Subtract | Combine::Intersect => {
                blank(new.width(), new.height(), new.format()).expect("a raster of that size exists")
            }
        };
    };
    if how == Combine::Replace {
        return new;
    }
    let bpp = new.format().bytes_per_pixel();
    let zero = |t: &[u8]| t.iter().all(|&b| b == 0);
    let mut tiles = Vec::with_capacity(new.tile_count());
    for t in 0..new.tile_count() {
        let (a, b) = (old.tile(t), new.tile(t));
        let tile = match how {
            Combine::Add | Combine::Subtract if zero(b) => a.clone(),
            Combine::Intersect if zero(b) => b.clone(),
            Combine::Intersect | Combine::Add if zero(a) => {
                if how == Combine::Add {
                    b.clone()
                } else {
                    a.clone()
                }
            }
            Combine::Subtract if zero(a) => a.clone(),
            _ => {
                let mut out = Vec::with_capacity(a.len());
                if bpp == 2 {
                    for (x, y) in a.as_chunks::<2>().0.iter().zip(b.as_chunks::<2>().0) {
                        let (x, y) = (u16::from_ne_bytes(*x), u16::from_ne_bytes(*y));
                        out.extend_from_slice(&meet(x, y, how, m).to_ne_bytes());
                    }
                } else {
                    for (&x, &y) in a.iter().zip(b.iter()) {
                        out.push(meet(x as u16, y as u16, how, m) as u8);
                    }
                }
                if out == **a {
                    a.clone()
                } else {
                    Arc::new(out)
                }
            }
        };
        tiles.push(tile);
    }
    let shell = Raster::shell(new.width(), new.height(), new.format()).expect("the same size");
    shell.with_tiles(tiles)
}

fn meet(a: u16, b: u16, how: Combine, m: u32) -> u16 {
    match how {
        Combine::Replace => b,
        Combine::Add => a.max(b),
        Combine::Subtract => sub_code(a, b, m),
        Combine::Intersect => a.min(b),
    }
}

// ------------------------------------------------------------------ the ops

impl Document {
    /// The selection: a canvas-sized grey raster at the document's depth ([`Document::mask_format`]), or `None`
    /// when nothing is selected (tools then work on the whole canvas). See [`SelectOp`].
    pub fn selection(&self) -> Option<&Raster> {
        self.sel.as_ref()
    }

    /// The stamp of the latest change to the selection (from the same counter as [`Document::stamp`]). A change
    /// of the selection changes no pixels, so it marks no canvas tiles: a view compares this stamp to redraw the
    /// selection's outline.
    pub fn selection_stamp(&self) -> u64 {
        self.sel_stamp
    }

    /// Changes the selection (see [`SelectOp`]; `combine` is used by the ops that make a selection, the others
    /// take only [`Combine::Replace`]). Fails for bad values, layers that do not exist or hold the wrong kind of
    /// content, leaving the selection as it was.
    pub fn select(&mut self, op: SelectOp, combine: Combine) -> Result<(), ImagingError> {
        self.select_changed(&op, combine, 0).map(|_| ())
    }

    /// [`Document::select`] on `threads` threads, telling whether the selection changed.
    pub(super) fn select_changed(&mut self, op: &SelectOp, how: Combine, threads: usize) -> Result<bool, ImagingError> {
        let new = self.selected(op, how, threads)?;
        if new == self.sel {
            return Ok(false);
        }
        self.set_selection(new);
        Ok(true)
    }

    /// Puts a selection in (already in the mask format and canvas-sized), with a new stamp.
    pub(super) fn set_selection(&mut self, sel: Option<Raster>) -> Option<Raster> {
        self.sel_stamp = new_stamp();
        std::mem::replace(&mut self.sel, sel)
    }

    /// The selection `op` gives.
    fn selected(&self, op: &SelectOp, how: Combine, threads: usize) -> Result<Option<Raster>, ImagingError> {
        if !op.combines() && how != Combine::Replace {
            return Err(ImagingError::invalid(format!("{} takes no combine other than replace", op.name())));
        }
        let fmt = self.mask_format();
        let m = top(fmt);
        let (w, h) = (self.w, self.h);
        let old = self.sel.as_ref();
        let made = match op {
            SelectOp::Rect { x, y, w: rw, h: rh, antialias } => {
                let mut p = Path::new();
                p.rect(*x, *y, *rw, *rh);
                self.shape(&p, *antialias)?
            }
            SelectOp::Ellipse { x, y, w: rw, h: rh, antialias } => {
                let mut p = Path::new();
                p.ellipse(*x, *y, *rw, *rh);
                self.shape(&p, *antialias)?
            }
            SelectOp::Polygon { points, antialias } | SelectOp::Lasso { points, antialias } => {
                self.shape(&Path::polygon(points), *antialias)?
            }
            SelectOp::Wand(wd) => self.wand(wd, threads)?,
            SelectOp::ColorRange(cr) => self.color_range(cr, threads)?,
            SelectOp::FromLayer { id, source } => self.layer_selection(*id, *source)?,
            SelectOp::Set(Some(r)) => {
                if (r.width(), r.height()) != (w, h) {
                    return Err(ImagingError::invalid(format!(
                        "a selection is {w} x {h} (the canvas), not {} x {}",
                        r.width(),
                        r.height()
                    )));
                }
                if r.format() == fmt {
                    r.clone()
                } else {
                    r.convert(fmt, &ConvertOptions::default())?
                }
            }
            SelectOp::Set(None) | SelectOp::None => return Ok(None),
            SelectOp::All => return filled(w, h, fmt, m).map(Some),
            SelectOp::Invert => {
                return Ok(Some(match old {
                    None => filled(w, h, fmt, m)?,
                    Some(s) => {
                        let mut c = Codes::of(s)?;
                        c.v.iter_mut().for_each(|v| *v = (m - *v as u32) as u16);
                        c.raster(fmt)?
                    }
                }));
            }
            SelectOp::Grow(r) | SelectOp::Shrink(r) => {
                let grow = matches!(op, SelectOp::Grow(_));
                if *r > MAX_GROW {
                    return Err(ImagingError::invalid(format!("a selection grows or shrinks by 0 to {MAX_GROW}")));
                }
                let Some(s) = old else { return Ok(None) };
                if *r == 0 {
                    return Ok(Some(s.clone()));
                }
                let c = Codes::of(s)?;
                return Ok(Some(spread(&c, *r, grow, m)?.raster(fmt)?));
            }
            SelectOp::Feather(r) => {
                if !(r.is_finite() && (0.0..=MAX_FEATHER).contains(r)) {
                    return Err(ImagingError::invalid(format!("a feather radius is 0 to {MAX_FEATHER}")));
                }
                let Some(s) = old else { return Ok(None) };
                if *r == 0.0 {
                    return Ok(Some(s.clone()));
                }
                let base = FilterOptions { light: Light::Stored, threads, ..FilterOptions::default() };
                let g = GaussianBlur { base, ..GaussianBlur::new(r / 2.0) };
                return gaussian_blur(s, &g).map(Some);
            }
            SelectOp::Border(bw) => {
                if *bw == 0 || *bw > MAX_BORDER {
                    return Err(ImagingError::invalid(format!("a border is 1 to {MAX_BORDER} pixels wide")));
                }
                let Some(s) = old else { return Ok(None) };
                let c = Codes::of(s)?;
                let g = spread(&c, bw.div_ceil(2), true, m)?;
                let k = bw / 2;
                let sh = if k == 0 { c } else { spread(&c, k, false, m)? };
                let mut out = g;
                for (a, b) in out.v.iter_mut().zip(&sh.v) {
                    *a = sub_code(*a, *b, m);
                }
                return Ok(Some(out.raster(fmt)?));
            }
            SelectOp::Translate { dx, dy } => {
                if old.is_none() {
                    return Ok(None);
                }
                return self.shifted_selection(w, h, *dx as i64, *dy as i64);
            }
            SelectOp::Transform { map, nearest } => {
                let Some(s) = old else { return Ok(None) };
                let sampler = if *nearest { Sampler::Nearest } else { Sampler::Bilinear };
                return super::xform::mapped_selection(s, self.selection_bounds(), map, sampler, threads).map(Some);
            }
        };
        Ok(Some(combine(old, made, how, m)))
    }

    /// A path's coverage over the canvas as codes.
    fn shape(&self, p: &Path, antialias: bool) -> Result<Raster, ImagingError> {
        p.check()?;
        let fmt = self.mask_format();
        let m = top(fmt);
        let mut r = blank(self.w, self.h, fmt)?;
        let Some(b) = p.bounds() else { return Ok(r) };
        let b = Rect64::of(b).meet(&Rect64::new(0, 0, self.w as i64, self.h as i64));
        if b.is_empty() {
            return Ok(r);
        }
        let rect = Rect { x: b.x0 as i32, y: b.y0 as i32, w: (b.x1 - b.x0) as i32, h: (b.y1 - b.y0) as i32 };
        let bpp = fmt.bytes_per_pixel();
        let mut row = vec![0u8; rect.w as usize * bpp];
        path::rows(p, rect, antialias, |y, cov| {
            if cov.iter().all(|&c| c == 0.0) {
                return Ok(());
            }
            if bpp == 2 {
                for (o, c) in row.as_chunks_mut::<2>().0.iter_mut().zip(cov) {
                    *o = code(*c, m).to_ne_bytes();
                }
            } else {
                for (o, c) in row.iter_mut().zip(cov) {
                    *o = code(*c, m) as u8;
                }
            }
            r.put_row(rect.x as u32, (rect.y as usize + y) as u32, &row);
            Ok(())
        })?;
        Ok(r)
    }

    /// The canvas's colours as `sample` reads them: RGBA codes, each pixel of alpha 0 all zero.
    pub(super) fn sampled(&self, sample: Sample, threads: usize) -> Result<Vec<[u16; 4]>, ImagingError> {
        let (w, h) = (self.w as usize, self.h as usize);
        let fmt = self.format();
        let mut out = Vec::new();
        out.try_reserve_exact(w * h).map_err(|_| ImagingError::limit("not enough memory to read the canvas"))?;
        out.resize(w * h, [0u16; 4]);
        let put = |out: &mut [[u16; 4]], r: &Raster, rx: i64, ry: i64| {
            let b =
                Rect64::new(rx, ry, r.width() as i64, r.height() as i64).meet(&Rect64::new(0, 0, w as i64, h as i64));
            if b.is_empty() {
                return;
            }
            let bpp = fmt.bytes_per_pixel();
            let n = (b.x1 - b.x0) as usize;
            let mut row = vec![0u8; n * bpp];
            for y in b.y0..b.y1 {
                r.raw_row((b.x0 - rx) as u32, (y - ry) as u32, &mut row);
                let dst = &mut out[y as usize * w + b.x0 as usize..][..n];
                for (i, d) in dst.iter_mut().enumerate() {
                    let mut px = [0u16; 4];
                    for (k, p) in px.iter_mut().enumerate() {
                        *p = if bpp == 8 {
                            u16::from_ne_bytes([row[i * 8 + k * 2], row[i * 8 + k * 2 + 1]])
                        } else {
                            row[i * 4 + k] as u16
                        };
                    }
                    *d = if px[3] == 0 { [0; 4] } else { px };
                }
            }
        };
        match sample {
            Sample::Merged => {
                let flat = self.merged(self.bounds(), &RenderOptions { threads, ..RenderOptions::default() })?;
                put(&mut out, &flat, 0, 0);
            }
            Sample::Layer(id) => match self.layer(id).ok_or_else(|| missing(id))?.content.placed() {
                Some((raster, x, y)) => put(&mut out, raster, x as i64, y as i64),
                None => return Err(ImagingError::invalid(format!("layer {} holds no pixels to sample", id.0))),
            },
        }
        Ok(out)
    }

    fn wand(&self, wd: &Wand, threads: usize) -> Result<Raster, ImagingError> {
        check_tolerance(wd.tolerance, "tolerance")?;
        let (w, h) = (self.w as usize, self.h as usize);
        if wd.x < 0 || wd.y < 0 || wd.x as usize >= w || wd.y as usize >= h {
            return Err(ImagingError::invalid(format!("the wand's pixel ({}, {}) is outside the canvas", wd.x, wd.y)));
        }
        let px = self.sampled(wd.sample, threads)?;
        let fmt = self.mask_format();
        let m = top(fmt);
        let how = (wd.tolerance, wd.contiguous, wd.diagonal);
        let c = region(&px, (w, h), (wd.x as usize, wd.y as usize), how, m)?;
        c.raster(fmt)
    }

    fn color_range(&self, cr: &ColorRange, threads: usize) -> Result<Raster, ImagingError> {
        check_tolerance(cr.tolerance, "tolerance")?;
        check_tolerance(cr.softness, "softness")?;
        if cr.color.iter().any(|v| !(v.is_finite() && (0.0..=1.0).contains(v))) {
            return Err(ImagingError::invalid("a colour's samples are 0 to 1"));
        }
        let px = self.sampled(cr.sample, threads)?;
        let fmt = self.mask_format();
        let m = top(fmt);
        let mut col = [0u16; 4];
        for (c, v) in col.iter_mut().zip(cr.color) {
            *c = code(v, m);
        }
        if col[3] == 0 {
            col = [0; 4];
        }
        let unit = if m == 255 { 1.0 } else { 257.0 };
        let mut c = Codes::zero(self.w as usize, self.h as usize)?;
        for (o, p) in c.v.iter_mut().zip(&px) {
            let d = distance(p, &col, unit);
            *o = if d <= cr.tolerance {
                m as u16
            } else if cr.softness > 0.0 && d < cr.tolerance + cr.softness {
                code(1.0 - (d - cr.tolerance) / cr.softness, m)
            } else {
                0
            };
        }
        c.raster(fmt)
    }

    fn layer_selection(&self, id: LayerId, source: LayerSource) -> Result<Raster, ImagingError> {
        let l = self.layer(id).ok_or_else(|| missing(id))?;
        let fmt = self.mask_format();
        let (w, h) = (self.w as usize, self.h as usize);
        let canvas = Rect64::new(0, 0, w as i64, h as i64);
        match source {
            LayerSource::Alpha => {
                let Some((raster, x, y)) = l.content.placed() else {
                    return Err(ImagingError::invalid(format!("layer {} holds no pixels (no alpha)", id.0)));
                };
                let mut c = Codes::zero(w, h)?;
                let b = Rect64::new(x as i64, y as i64, raster.width() as i64, raster.height() as i64).meet(&canvas);
                if !b.is_empty() {
                    let bpp = raster.format().bytes_per_pixel();
                    let n = (b.x1 - b.x0) as usize;
                    let mut row = vec![0u8; n * bpp];
                    for yy in b.y0..b.y1 {
                        raster.raw_row((b.x0 - x as i64) as u32, (yy - y as i64) as u32, &mut row);
                        let dst = &mut c.v[yy as usize * w + b.x0 as usize..][..n];
                        for (i, d) in dst.iter_mut().enumerate() {
                            *d = if bpp == 8 {
                                u16::from_ne_bytes([row[i * 8 + 6], row[i * 8 + 7]])
                            } else {
                                row[i * 4 + 3] as u16
                            };
                        }
                    }
                }
                c.raster(fmt)
            }
            LayerSource::Mask => {
                let Some(mk) = &l.mask else {
                    return Err(ImagingError::invalid(format!("layer {} has no mask", id.0)));
                };
                let mut c = Codes::zero(w, h)?;
                if mk.reveal_outside {
                    c.v.iter_mut().for_each(|v| *v = top(fmt) as u16);
                }
                let r = &mk.raster;
                let b = Rect64::new(mk.x as i64, mk.y as i64, r.width() as i64, r.height() as i64).meet(&canvas);
                if !b.is_empty() {
                    let src = Codes::of(r)?;
                    for yy in b.y0..b.y1 {
                        let sy = (yy - mk.y as i64) as usize;
                        let sx = (b.x0 - mk.x as i64) as usize;
                        let n = (b.x1 - b.x0) as usize;
                        c.v[yy as usize * w + b.x0 as usize..][..n].copy_from_slice(&src.v[sy * src.w + sx..][..n]);
                    }
                }
                c.raster(fmt)
            }
        }
    }

    /// The layer's mask set to the selection (canvas-sized at the origin, hiding outside, enabled).
    pub(super) fn mask_from_selection(&self, id: LayerId) -> Result<LayerMask, ImagingError> {
        let l = self.layer(id).ok_or_else(|| missing(id))?;
        locked(l)?;
        let s = self.sel.as_ref().ok_or_else(|| ImagingError::invalid("nothing is selected"))?;
        Ok(LayerMask::new(s.clone(), 0, 0))
    }

    /// A pixel layer's raster with its alpha replaced by the selection at each pixel's place (0 outside the
    /// canvas), its colour kept.
    pub(super) fn alpha_from_selection(&self, id: LayerId) -> Result<Raster, ImagingError> {
        let l = self.layer(id).ok_or_else(|| missing(id))?;
        locked(l)?;
        let s = self.sel.as_ref().ok_or_else(|| ImagingError::invalid("nothing is selected"))?;
        super::text::not_text(l)?;
        let Content::Pixels { raster, x, y } = &l.content else {
            return Err(ImagingError::invalid(format!("layer {} holds no pixels (no alpha)", id.0)));
        };
        let sel = Codes::of(s)?;
        let mut out = raster.clone();
        let bpp = raster.format().bytes_per_pixel();
        let (rw, rh) = (raster.width() as usize, raster.height() as usize);
        let mut row = vec![0u8; rw * bpp];
        for ry in 0..rh {
            raster.raw_row(0, ry as u32, &mut row);
            let cy = *y as i64 + ry as i64;
            let mut changed = false;
            for rx in 0..rw {
                let cx = *x as i64 + rx as i64;
                let a = if cx >= 0 && cy >= 0 && (cx as usize) < sel.w && (cy as usize) < sel.h {
                    sel.v[cy as usize * sel.w + cx as usize]
                } else {
                    0
                };
                if bpp == 8 {
                    let b = a.to_ne_bytes();
                    changed |= row[rx * 8 + 6..rx * 8 + 8] != b;
                    row[rx * 8 + 6..rx * 8 + 8].copy_from_slice(&b);
                } else {
                    changed |= row[rx * 4 + 3] != a as u8;
                    row[rx * 4 + 3] = a as u8;
                }
            }
            if changed {
                out.put_row(0, ry as u32, &row);
            }
        }
        Ok(out)
    }

    /// Sets a layer's mask to the selection ([`SelectOp`]'s page tells how); fails when nothing is selected or the
    /// layer is locked.
    pub fn selection_to_mask(&mut self, id: LayerId) -> Result<(), ImagingError> {
        let m = self.mask_from_selection(id)?;
        self.edit(id, |l| l.mask = Some(m))
    }

    /// Replaces a pixel layer's alpha with the selection (its colour kept); fails when nothing is selected, the
    /// layer holds no pixels or is locked.
    pub fn selection_to_alpha(&mut self, id: LayerId) -> Result<(), ImagingError> {
        let r = self.alpha_from_selection(id)?;
        let b = r.bounds();
        self.edit_pixels(id, b, |x| {
            *x = r;
            Ok(())
        })
    }
}

fn missing(id: LayerId) -> ImagingError {
    ImagingError::invalid(format!("no layer {}", id.0))
}

/// Tools refuse locked layers.
pub(super) fn locked(l: &Layer) -> Result<(), ImagingError> {
    if l.locked {
        Err(ImagingError::invalid(format!("layer {} is locked", l.id.0)))
    } else {
        Ok(())
    }
}

fn check_tolerance(v: f32, what: &str) -> Result<(), ImagingError> {
    if v.is_finite() && (0.0..=255.0).contains(&v) {
        Ok(())
    } else {
        Err(ImagingError::invalid(format!("a {what} is 0 to 255")))
    }
}

/// The pixels of `px` (RGBA codes of a `w` x `h` canvas) whose colour is within `tolerance` (8-bit units) of the
/// colour at `seed`: joined to it by sides (or also corners, `diagonal`) when `contiguous`, else anywhere; codes of
/// `m` where they are, 0 elsewhere. What the magic wand and the bucket fill select; `how` is the tolerance,
/// `contiguous` and `diagonal`.
pub(super) fn region(
    px: &[[u16; 4]],
    (w, h): (usize, usize),
    seed: (usize, usize),
    how: (f32, bool, bool),
    m: u32,
) -> Result<Codes, ImagingError> {
    let (tolerance, contiguous, diagonal) = how;
    let s = px[seed.1 * w + seed.0];
    let unit = if m == 255 { 1.0 } else { 257.0 };
    let near = |p: &[u16; 4]| distance(p, &s, unit) <= tolerance;
    let mut c = Codes::zero(w, h)?;
    if !contiguous {
        for (o, p) in c.v.iter_mut().zip(px) {
            if near(p) {
                *o = m as u16;
            }
        }
        return Ok(c);
    }
    // a fill from the seed, row runs at a time
    let mut todo = vec![seed];
    while let Some((x, y)) = todo.pop() {
        let row = y * w;
        if c.v[row + x] != 0 || !near(&px[row + x]) {
            continue;
        }
        let (mut a, mut b) = (x, x);
        while a > 0 && c.v[row + a - 1] == 0 && near(&px[row + a - 1]) {
            a -= 1;
        }
        while b + 1 < w && c.v[row + b + 1] == 0 && near(&px[row + b + 1]) {
            b += 1;
        }
        c.v[row + a..=row + b].iter_mut().for_each(|v| *v = m as u16);
        let (lo, hi) = if diagonal { (a.saturating_sub(1), (b + 1).min(w - 1)) } else { (a, b) };
        for ny in [y.wrapping_sub(1), y + 1] {
            if ny >= h {
                continue;
            }
            let nrow = ny * w;
            let mut inside = false;
            for nx in lo..=hi {
                let ok = c.v[nrow + nx] == 0 && near(&px[nrow + nx]);
                if ok && !inside {
                    todo.push((nx, ny));
                }
                inside = ok;
            }
        }
    }
    Ok(c)
}

/// The largest sample difference in 8-bit units.
fn distance(a: &[u16; 4], b: &[u16; 4], unit: f32) -> f32 {
    let d = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
    d as f32 / unit
}

/// Grows (`grow`) or shrinks the codes by a disc of radius `r` inside the canvas.
fn spread(c: &Codes, r: u32, grow: bool, m: u32) -> Result<Codes, ImagingError> {
    let mm = m as u16;
    // shrinking is growing the complement
    let mut src = Codes { w: c.w, h: c.h, v: Vec::new() };
    src.v.try_reserve_exact(c.v.len()).map_err(|_| ImagingError::limit("not enough memory for the selection"))?;
    if grow {
        src.v.extend_from_slice(&c.v);
    } else {
        src.v.extend(c.v.iter().map(|v| mm - v));
    }
    let mut out =
        if src.v.iter().all(|&v| v == 0 || v == mm) { grow_binary(&src, r, mm)? } else { grow_grey(&src, r)? };
    if !grow {
        out.v.iter_mut().for_each(|v| *v = mm - *v);
    }
    Ok(out)
}

/// The largest value within the disc, for values of 0 and `m` only: by the exact Euclidean distance to the
/// nearest pixel of `m`.
fn grow_binary(c: &Codes, r: u32, m: u16) -> Result<Codes, ImagingError> {
    let (w, h) = (c.w, c.h);
    let mut d = Vec::new();
    d.try_reserve_exact(w * h).map_err(|_| ImagingError::limit("not enough memory for the selection"))?;
    d.resize(w * h, f64::INFINITY);
    let n = w.max(h);
    let mut f = vec![0f64; n];
    let mut g = vec![0f64; n];
    let mut v = vec![0usize; n];
    let mut z = vec![0f64; n + 1];
    // columns: the distance to the nearest set pixel in the column
    for x in 0..w {
        for (y, fy) in f[..h].iter_mut().enumerate() {
            *fy = if c.v[y * w + x] == m { 0.0 } else { f64::INFINITY };
        }
        envelope(&f[..h], &mut g[..h], &mut v, &mut z);
        for (y, gy) in g[..h].iter().enumerate() {
            d[y * w + x] = *gy;
        }
    }
    let rr = r as f64 * r as f64;
    let mut out = Codes::zero(w, h)?;
    for y in 0..h {
        f[..w].copy_from_slice(&d[y * w..(y + 1) * w]);
        envelope(&f[..w], &mut g[..w], &mut v, &mut z);
        for (o, gx) in out.v[y * w..(y + 1) * w].iter_mut().zip(&g[..w]) {
            if *gx <= rr {
                *o = m;
            }
        }
    }
    Ok(out)
}

/// The squared distance transform of one line (Felzenszwalb and Huttenlocher): `d[q] = min_p (q - p)² + f[p]`
/// over the finite `f[p]` (infinite when there is none).
fn envelope(f: &[f64], d: &mut [f64], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    let mut k: isize = -1;
    for q in 0..n {
        if !f[q].is_finite() {
            continue;
        }
        let fq = f[q] + (q * q) as f64;
        let mut s = f64::NEG_INFINITY;
        while k >= 0 {
            let p = v[k as usize];
            s = (fq - (f[p] + (p * p) as f64)) / (2.0 * q as f64 - 2.0 * p as f64);
            if s <= z[k as usize] {
                k -= 1;
            } else {
                break;
            }
        }
        if k < 0 {
            s = f64::NEG_INFINITY;
        }
        k += 1;
        v[k as usize] = q;
        z[k as usize] = s;
        z[k as usize + 1] = f64::INFINITY;
    }
    if k < 0 {
        d.iter_mut().for_each(|x| *x = f64::INFINITY);
        return;
    }
    let mut j = 0usize;
    for (q, out) in d.iter_mut().enumerate() {
        while z[j + 1] < q as f64 {
            j += 1;
        }
        let p = v[j];
        let dq = q as f64 - p as f64;
        *out = dq * dq + f[p];
    }
}

/// The largest value within the disc of radius `r` (cut to the canvas), for any values: row maxima over the
/// chord of each row of the disc.
fn grow_grey(c: &Codes, r: u32) -> Result<Codes, ImagingError> {
    let (w, h) = (c.w, c.h);
    let mut out = Codes::zero(w, h)?;
    let r = r as i64;
    // only rows and columns near a value above 0 can change
    let mut bbox: Option<(usize, usize, usize, usize)> = None;
    for y in 0..h {
        let line = &c.v[y * w..(y + 1) * w];
        if let (Some(a), Some(b)) = (line.iter().position(|&v| v != 0), line.iter().rposition(|&v| v != 0)) {
            bbox = Some(match bbox {
                None => (a, y, b, y),
                Some((x0, y0, x1, _)) => (x0.min(a), y0, x1.max(b), y),
            });
        }
    }
    let Some((bx0, by0, bx1, by1)) = bbox else { return Ok(out) };
    let ox0 = (bx0 as i64 - r).max(0) as usize;
    let ox1 = (bx1 as i64 + r).min(w as i64 - 1) as usize;
    let oy0 = (by0 as i64 - r).max(0) as usize;
    let oy1 = (by1 as i64 + r).min(h as i64 - 1) as usize;
    let chords: Vec<usize> = (0..=r).map(|dy| isqrt((r * r - dy * dy) as u64) as usize).collect();
    let span = ox1 - ox0 + 1;
    let mut maxed = vec![0u16; span];
    let mut pre = vec![0u16; span];
    let mut suf = vec![0u16; span];
    for y in oy0..=oy1 {
        let acc = &mut out.v[y * w + ox0..y * w + ox1 + 1];
        for dy in -r..=r {
            let sy = y as i64 + dy;
            if sy < by0 as i64 || sy > by1 as i64 {
                continue;
            }
            let k = chords[dy.unsigned_abs() as usize];
            let line = &c.v[sy as usize * w + ox0..sy as usize * w + ox1 + 1];
            window_max(line, k, &mut maxed, &mut pre, &mut suf);
            for (a, b) in acc.iter_mut().zip(&maxed) {
                *a = (*a).max(*b);
            }
        }
    }
    Ok(out)
}

/// `out[x] = max(line[x - k ..= x + k])` (cut to the line), in linear time (van Herk, Gil and Werman).
fn window_max(line: &[u16], k: usize, out: &mut [u16], pre: &mut [u16], suf: &mut [u16]) {
    let n = line.len();
    let b = 2 * k + 1;
    for s in (0..n).step_by(b) {
        let e = (s + b).min(n);
        let mut m = 0;
        for i in s..e {
            m = m.max(line[i]);
            pre[i] = m;
        }
        m = 0;
        for i in (s..e).rev() {
            m = m.max(line[i]);
            suf[i] = m;
        }
    }
    for (x, o) in out.iter_mut().enumerate().take(n) {
        let lo = x.saturating_sub(k);
        let hi = (x + k).min(n - 1);
        // the window spans at most two blocks: the suffix max of the first, the prefix max of the second; inside
        // one block it starts at the block's start or ends at its end (a window cut by the line's ends, or one
        // exactly a block)
        *o = if lo / b != hi / b {
            suf[lo].max(pre[hi])
        } else if lo.is_multiple_of(b) {
            pre[hi]
        } else {
            suf[lo]
        };
    }
}

fn isqrt(v: u64) -> u64 {
    let mut x = (v as f64).sqrt() as u64;
    while x * x > v {
        x -= 1;
    }
    while (x + 1) * (x + 1) <= v {
        x += 1;
    }
    x
}
