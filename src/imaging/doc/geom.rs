//! Geometry of the whole document (0.34 2d1): crop, canvas size, image size, quarter turns and mirrors, and
//! rotation by any angle. Every operation changes the canvas and every layer, mask and the selection with it.

use super::{new_stamp, Content, Document, Layer, LayerMask};
use crate::imaging::batch::Anchor;
use crate::imaging::color::lin::Lin;
use crate::imaging::filter::{FilterOptions, Light};
use crate::imaging::resample::{project, transform, Affine, Frame, Projective, Sampler, Transform};
use crate::imaging::{Edge, ImagingError, Orientation, Raster, Runner, TILE};
use crate::surface::Rect;

/// How the geometry operations that resample ([`Document::image_size`], [`Document::rotate`]) weigh pixels.
///
/// Layers and masks are resampled with [`sampler`](Resampling::sampler) on their stored values, without dither,
/// through [`resample::transform`](transform); the selection with [`Sampler::Bilinear`] (or [`Sampler::Nearest`]
/// when that is the sampler), so it never rings. In a document drawn in linear light
/// ([`Document::set_linear_light`]) a pixel layer's raster is decoded by the working profile's curves into linear
/// floats, resampled, and encoded back (masks and the selection stay coverage; [`Sampler::Nearest`] only picks
/// pixels, so it gives the same either way and decodes nothing).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Resampling {
    /// The kernel (default [`Sampler::Lanczos3`]).
    pub sampler: Sampler,
}

impl Resampling {
    /// Resampling with `sampler`.
    pub fn with(sampler: Sampler) -> Resampling {
        Resampling { sampler }
    }

    /// The sampler of the selection.
    pub(crate) fn selection_sampler(&self) -> Sampler {
        if self.sampler == Sampler::Nearest {
            Sampler::Nearest
        } else {
            Sampler::Bilinear
        }
    }
}

/// Checks a canvas size as [`Document::new`] does.
pub(super) fn check_canvas(w: u32, h: u32) -> Result<(), ImagingError> {
    if w == 0 || h == 0 {
        return Err(ImagingError::invalid("a document's canvas has at least one pixel"));
    }
    if w as u64 * h as u64 > crate::BK_MAX_PIXELS {
        return Err(ImagingError::limit("image too large"));
    }
    Ok(())
}

/// The quarter turn an angle is (`Normal` for a whole turn), or `None` for another angle; fails for a number
/// that is not finite.
pub(super) fn quarter(degrees: f64) -> Result<Option<Orientation>, ImagingError> {
    if !degrees.is_finite() {
        return Err(ImagingError::invalid("an angle is a finite number"));
    }
    let q = degrees.rem_euclid(360.0);
    let quarters = [
        (0.0, Orientation::Normal),
        (90.0, Orientation::Rotate90),
        (180.0, Orientation::Rotate180),
        (270.0, Orientation::Rotate270),
    ];
    Ok(quarters.iter().find(|(a, _)| *a == q).map(|(_, o)| *o))
}

/// The orientation that undoes `o`.
pub(super) fn inverse(o: Orientation) -> Orientation {
    match o {
        Orientation::Rotate90 => Orientation::Rotate270,
        Orientation::Rotate270 => Orientation::Rotate90,
        o => o,
    }
}

/// An offset moved by `d`, or an error past the `i32` range.
pub(super) fn moved(v: i32, d: i64) -> Result<i32, ImagingError> {
    i32::try_from(v as i64 + d).map_err(|_| ImagingError::limit("a layer would move past the offset range"))
}

/// Every layer of `s` (and in its groups), with its mask, moved by `(dx, dy)`.
fn shift_layers(s: &[Layer], dx: i64, dy: i64) -> Result<Vec<Layer>, ImagingError> {
    s.iter()
        .map(|l| {
            let mut l = l.clone();
            match &mut l.content {
                Content::Pixels { x, y, .. } => (*x, *y) = (moved(*x, dx)?, moved(*y, dy)?),
                Content::Group { children, .. } => *children = shift_layers(children, dx, dy)?,
                Content::Text(t) => t.map(&Affine::translate(dx as f64, dy as f64)),
                _ => {}
            }
            if let Some(m) = &mut l.mask {
                (m.x, m.y) = (moved(m.x, dx)?, moved(m.y, dy)?);
            }
            Ok(l)
        })
        .collect()
}

/// A raster at `(x, y)` cut to the `w` x `h` canvas: kept as it is when it lies inside, else the part inside
/// (none: an empty raster at the origin).
fn cut(r: &Raster, x: i32, y: i32, w: u32, h: u32) -> Result<(Raster, i32, i32), ImagingError> {
    let (x0, y0) = (x as i64, y as i64);
    let (x1, y1) = (x0 + r.width() as i64, y0 + r.height() as i64);
    if x0 >= 0 && y0 >= 0 && x1 <= w as i64 && y1 <= h as i64 {
        return Ok((r.clone(), x, y));
    }
    let (a0, b0, a1, b1) = (x0.max(0), y0.max(0), x1.min(w as i64), y1.min(h as i64));
    if a1 <= a0 || b1 <= b0 {
        return Ok((Raster::new(0, 0, r.format())?, 0, 0));
    }
    let part = Rect { x: (a0 - x0) as i32, y: (b0 - y0) as i32, w: (a1 - a0) as i32, h: (b1 - b0) as i32 };
    Ok((r.crop(part)?, a0 as i32, b0 as i32))
}

/// Every raster of `s` cut to the `w` x `h` canvas (masks too: outside them their outside value holds anyway).
fn cut_layers(s: &[Layer], w: u32, h: u32) -> Result<Vec<Layer>, ImagingError> {
    s.iter()
        .map(|l| {
            let mut l = l.clone();
            match &mut l.content {
                Content::Pixels { raster, x, y } => (*raster, *x, *y) = cut(raster, *x, *y, w, h)?,
                Content::Group { children, .. } => *children = cut_layers(children, w, h)?,
                _ => {}
            }
            if let Some(m) = &mut l.mask {
                (m.raster, m.x, m.y) = cut(&m.raster, m.x, m.y, w, h)?;
            }
            Ok(l)
        })
        .collect()
}

/// A raster's rectangle `[x0, x1) x [y0, y1)` on a `w` x `h` canvas after `o`.
pub(super) fn turned_rect(o: Orientation, (w, h): (i64, i64), (x0, y0, x1, y1): (i64, i64, i64, i64)) -> (i64, i64) {
    match o {
        Orientation::Normal => (x0, y0),
        Orientation::MirrorHorizontal => (w - x1, y0),
        Orientation::Rotate180 => (w - x1, h - y1),
        Orientation::MirrorVertical => (x0, h - y1),
        Orientation::Transpose => (y0, x0),
        Orientation::Rotate90 => (h - y1, x0),
        Orientation::Transverse => (h - y1, w - x1),
        Orientation::Rotate270 => (y0, w - x1),
    }
}

/// The map turning and mirroring a `w` x `h` box at the origin as `o` says (what [`turned_rect`] does to whole
/// pixels).
pub(super) fn orientation_map(o: Orientation, w: f64, h: f64) -> Affine {
    let m = |a, b, c, d, e, f| Affine { a, b, c, d, e, f };
    match o {
        Orientation::Normal => Affine::IDENTITY,
        Orientation::MirrorHorizontal => m(-1.0, 0.0, w, 0.0, 1.0, 0.0),
        Orientation::Rotate180 => m(-1.0, 0.0, w, 0.0, -1.0, h),
        Orientation::MirrorVertical => m(1.0, 0.0, 0.0, 0.0, -1.0, h),
        Orientation::Transpose => m(0.0, 1.0, 0.0, 1.0, 0.0, 0.0),
        Orientation::Rotate90 => m(0.0, -1.0, h, 1.0, 0.0, 0.0),
        Orientation::Transverse => m(0.0, -1.0, h, -1.0, 0.0, w),
        Orientation::Rotate270 => m(0.0, 1.0, 0.0, -1.0, 0.0, w),
    }
}

/// A raster at `(x, y)` turned with the `w` x `h` canvas, and its new place.
fn turn(r: &Raster, x: i32, y: i32, o: Orientation, canvas: (u32, u32)) -> Result<(Raster, i32, i32), ImagingError> {
    let (x0, y0) = (x as i64, y as i64);
    let rect = (x0, y0, x0 + r.width() as i64, y0 + r.height() as i64);
    let (nx, ny) = turned_rect(o, (canvas.0 as i64, canvas.1 as i64), rect);
    let fit = |v: i64| i32::try_from(v).map_err(|_| ImagingError::limit("a layer would move past the offset range"));
    Ok((r.orient(o)?, fit(nx)?, fit(ny)?))
}

fn turn_layers(s: &[Layer], o: Orientation, canvas: (u32, u32)) -> Result<Vec<Layer>, ImagingError> {
    s.iter()
        .map(|l| {
            let mut l = l.clone();
            match &mut l.content {
                Content::Pixels { raster, x, y } => (*raster, *x, *y) = turn(raster, *x, *y, o, canvas)?,
                Content::Group { children, .. } => *children = turn_layers(children, o, canvas)?,
                Content::Text(t) => t.map(&orientation_map(o, canvas.0 as f64, canvas.1 as f64)),
                _ => {}
            }
            if let Some(m) = &mut l.mask {
                (m.raster, m.x, m.y) = turn(&m.raster, m.x, m.y, o, canvas)?;
            }
            Ok(l)
        })
        .collect()
}

/// The options every layer and mask is resampled with.
pub(super) fn options(sampler: Sampler, edge: Edge, frame: Frame, threads: usize) -> Transform {
    Transform {
        sampler,
        frame,
        base: FilterOptions { edge, light: Light::Stored, threads, ..FilterOptions::default() },
    }
}

/// A raster at `(x, y)` mapped through `m` (canvas to canvas) into its fitted bounds, and their corner. An empty
/// raster stays empty, at the origin.
pub(super) fn mapped(
    r: &Raster,
    x: i32,
    y: i32,
    m: &Affine,
    sampler: Sampler,
    edge: Edge,
    threads: usize,
) -> Result<(Raster, i32, i32), ImagingError> {
    if r.width() == 0 || r.height() == 0 {
        return Ok((r.clone(), 0, 0));
    }
    let local = Affine::translate(x as f64, y as f64).then(m);
    let b = local.bounds(r.width(), r.height()).ok_or_else(|| ImagingError::limit("the layer would be too large"))?;
    let out = transform(r, &local, &options(sampler, edge, Frame::Fit, threads))?;
    Ok((out, b.x, b.y))
}

/// A raster at `(x, y)` mapped through the projective map `m` (canvas to canvas) into its fitted bounds
/// ([`Projective::bounds`]), and their corner: [`mapped`] for an affine map (the same bytes), else
/// [`resample::project`](project). An empty raster stays empty, at the origin.
pub(super) fn mapped_by(
    r: &Raster,
    x: i32,
    y: i32,
    m: &Projective,
    sampler: Sampler,
    edge: Edge,
    threads: usize,
) -> Result<(Raster, i32, i32), ImagingError> {
    if let Some(a) = m.to_affine() {
        return mapped(r, x, y, &a, sampler, edge, threads);
    }
    if r.width() == 0 || r.height() == 0 {
        return Ok((r.clone(), 0, 0));
    }
    let local = Projective::from(Affine::translate(x as f64, y as f64)).then(m);
    if !local.in_front(r.width(), r.height()) {
        return Err(ImagingError::invalid("a layer's corner would lie behind the horizon"));
    }
    let b = local.bounds(r.width(), r.height()).ok_or_else(|| ImagingError::limit("the layer would be too large"))?;
    let out = project(r, &local, &options(sampler, edge, Frame::Fit, threads))?;
    Ok((out, b.x, b.y))
}

/// A pixel layer's raster mapped by `f`: in linear light (`lin`) decoded into linear floats first and the result
/// encoded at `r`'s depth; as it is on stored values, and with the nearest sampler (which only picks pixels, the
/// same either way).
pub(super) fn in_light(
    lin: Option<&Lin>,
    sampler: Sampler,
    r: &Raster,
    threads: usize,
    f: impl FnOnce(&Raster) -> Result<(Raster, i32, i32), ImagingError>,
) -> Result<(Raster, i32, i32), ImagingError> {
    match lin {
        Some(l) if sampler != Sampler::Nearest && r.width() > 0 && r.height() > 0 => {
            let runner = Runner::new(threads);
            let (out, x, y) = f(&l.decode(r, &runner)?)?;
            Ok((l.encode(&out, r.format().depth, &runner)?, x, y))
        }
        _ => f(r),
    }
}

/// The edge a mask is resampled with: its outside value.
pub(super) fn mask_edge(m: &LayerMask) -> Edge {
    if m.reveal_outside {
        Edge::Constant([1.0; 4])
    } else {
        Edge::Transparent
    }
}

fn map_layers(
    s: &[Layer],
    m: &Affine,
    sampler: Sampler,
    threads: usize,
    lin: Option<&Lin>,
) -> Result<Vec<Layer>, ImagingError> {
    s.iter()
        .map(|l| {
            let mut l = l.clone();
            match &mut l.content {
                Content::Pixels { raster, x, y } => {
                    (*raster, *x, *y) = in_light(lin, sampler, raster, threads, |r| {
                        mapped(r, *x, *y, m, sampler, Edge::Transparent, threads)
                    })?
                }
                Content::Group { children, .. } => *children = map_layers(children, m, sampler, threads, lin)?,
                Content::Text(t) => t.map(m),
                _ => {}
            }
            if let Some(k) = &mut l.mask {
                let edge = mask_edge(k);
                (k.raster, k.x, k.y) = mapped(&k.raster, k.x, k.y, m, sampler, edge, threads)?;
            }
            Ok(l)
        })
        .collect()
}

impl Document {
    /// The smallest rectangle holding every selected pixel (value above 0), or `None` when nothing is.
    pub fn selection_bounds(&self) -> Option<Rect> {
        let s = self.sel.as_ref()?;
        let bpp = s.format().bytes_per_pixel();
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for t in 0..s.tile_count() {
            let r = s.tile_rect(t);
            let data = s.tile(t);
            if data.iter().all(|&b| b == 0) {
                continue;
            }
            let row = r.w as usize * bpp;
            for (j, line) in data.chunks(row.max(1)).take(r.h as usize).enumerate() {
                let mut first = None;
                let mut last = 0;
                for (i, px) in line[..r.w as usize * bpp].chunks(bpp).enumerate() {
                    if px.iter().any(|&b| b != 0) {
                        first.get_or_insert(i);
                        last = i;
                    }
                }
                if let Some(f) = first {
                    let y = r.y + j as i32;
                    (x0, x1) = (x0.min(r.x + f as i32), x1.max(r.x + last as i32 + 1));
                    (y0, y1) = (y0.min(y), y1.max(y + 1));
                }
            }
        }
        if x1 > x0 {
            Some(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
        } else {
            None
        }
    }

    /// Crops the canvas to `r` (in canvas pixels; it may reach outside the canvas, which then grows there): the
    /// canvas becomes `r.w` x `r.h`, every layer, mask and guide moves by `(-r.x, -r.y)`, and the selection is cut
    /// (or padded with unselected pixels) to the new canvas. With `delete`, the parts of rasters and masks outside
    /// the new canvas are dropped (text layers are kept whole, moved); without, they are kept outside it (a crop
    /// then changes no pixel and can be undone at no cost). Fails for an empty rectangle or a canvas past [`BK_MAX_PIXELS`](crate::BK_MAX_PIXELS).
    pub fn crop(&mut self, r: Rect, delete: bool) -> Result<(), ImagingError> {
        if r.w <= 0 || r.h <= 0 {
            return Err(ImagingError::invalid("a crop keeps at least one pixel"));
        }
        self.reframe(r.w as u32, r.h as u32, -(r.x as i64), -(r.y as i64), delete).map(|_| ())
    }

    /// Crops the canvas to [`selection_bounds`](Document::selection_bounds) ([`Document::crop`]); fails when
    /// nothing is selected.
    pub fn crop_to_selection(&mut self, delete: bool) -> Result<(), ImagingError> {
        let r = self.selection_bounds().ok_or_else(|| ImagingError::invalid("nothing is selected"))?;
        self.crop(r, delete)
    }

    /// Makes the canvas `w` x `h`, the old canvas placed in it by `anchor` ([`Anchor::place`]: a middle rounded
    /// down), as [`Document::crop`] does to the rectangle that gives.
    pub fn canvas_size(&mut self, w: u32, h: u32, anchor: Anchor, delete: bool) -> Result<(), ImagingError> {
        check_canvas(w, h)?;
        let (dx, dy) = anchor.place((w, h), (self.w, self.h));
        self.reframe(w, h, dx as i64, dy as i64, delete).map(|_| ())
    }

    /// The crop and canvas size rule: a `w` x `h` canvas holding the old one at `(dx, dy)`. Gives whether
    /// anything changed. Nothing changes on failure.
    pub(super) fn reframe(&mut self, w: u32, h: u32, dx: i64, dy: i64, delete: bool) -> Result<bool, ImagingError> {
        check_canvas(w, h)?;
        if (w, h, dx, dy) == (self.w, self.h, 0, 0) {
            return Ok(false);
        }
        let mut layers = shift_layers(&self.layers, dx, dy)?;
        if delete {
            layers = cut_layers(&layers, w, h)?;
        }
        super::text::sync_texts(&mut layers, self.format())?;
        let sel = self.shifted_selection(w, h, dx, dy)?;
        self.set_canvas(w, h, layers, sel);
        self.guides_shifted(dx, dy);
        Ok(true)
    }

    /// The selection moved by `(dx, dy)` onto a `w` x `h` canvas.
    pub(super) fn shifted_selection(&self, w: u32, h: u32, dx: i64, dy: i64) -> Result<Option<Raster>, ImagingError> {
        match &self.sel {
            None => Ok(None),
            Some(s) => {
                crate::imaging::resample::crop::copy_region(s, (-dx, -dy), (w, h), Edge::Transparent, &Runner::new(0))
                    .map(Some)
                    .map_err(|_| ImagingError::limit("the selection would move too far"))
            }
        }
    }

    /// Puts in a new canvas size, layers and selection, marking every tile.
    pub(super) fn set_canvas(&mut self, w: u32, h: u32, layers: Vec<Layer>, sel: Option<Raster>) {
        if self.sel != sel {
            self.sel_stamp = new_stamp();
        }
        (self.w, self.h, self.layers, self.sel) = (w, h, layers, sel);
        let stamp = new_stamp();
        self.stamp = stamp;
        self.tile_rev = vec![stamp; w.div_ceil(TILE) as usize * h.div_ceil(TILE) as usize];
    }

    /// Moves every layer and mask by `(dx, dy)` on a `w` x `h` canvas holding `sel` (an undo of a crop without
    /// deleting: no pixel changes).
    pub(super) fn shift_to(
        &mut self,
        w: u32,
        h: u32,
        dx: i64,
        dy: i64,
        sel: Option<Raster>,
    ) -> Result<(), ImagingError> {
        let mut layers = shift_layers(&self.layers, dx, dy)?;
        super::text::sync_texts(&mut layers, self.format())?;
        self.set_canvas(w, h, layers, sel);
        Ok(())
    }

    /// Turns and mirrors the whole document as `o` says (as [`Raster::orient`] turns an image): the canvas
    /// (whose size swaps for [`Orientation::swaps_size`]), every layer and mask (moved exactly, whole pixels), the
    /// selection and the guides (a vertical guide becoming horizontal when the size swaps). Nothing is resampled, so the inverse orientation gives the document back exactly (text layers'
    /// placements to within rounding: they are mapped and drawn again; undoing in a [`History`](super::History)
    /// puts them back exactly).
    pub fn orient(&mut self, o: Orientation) -> Result<(), ImagingError> {
        if o == Orientation::Normal {
            return Ok(());
        }
        let canvas = (self.w, self.h);
        let mut layers = turn_layers(&self.layers, o, canvas)?;
        super::text::sync_texts(&mut layers, self.format())?;
        let sel = match &self.sel {
            Some(s) => Some(s.orient(o)?),
            None => None,
        };
        let (w, h) = if o.swaps_size() { (self.h, self.w) } else { (self.w, self.h) };
        self.guides_oriented(o, canvas);
        self.set_canvas(w, h, layers, sel);
        Ok(())
    }

    /// Resamples the document to a `w` x `h` canvas: every layer and mask is mapped through the scale
    /// `(w / width, h / height)` about the canvas's top-left corner into its fitted bounds (a canvas-sized layer
    /// stays canvas-sized), the selection onto the new canvas, the guides scaled with it. Adjustments and the metadata (its density too) are
    /// left as they are. See [`Resampling`].
    pub fn image_size(&mut self, w: u32, h: u32, how: &Resampling) -> Result<(), ImagingError> {
        self.image_size_with(w, h, how, 0).map(|_| ())
    }

    pub(super) fn image_size_with(
        &mut self,
        w: u32,
        h: u32,
        how: &Resampling,
        threads: usize,
    ) -> Result<bool, ImagingError> {
        check_canvas(w, h)?;
        if (w, h) == (self.w, self.h) {
            return Ok(false);
        }
        let m = Affine::scale(w as f64 / self.w as f64, h as f64 / self.h as f64);
        let old = (self.w, self.h);
        self.remap(w, h, &m, how, threads)?;
        self.guides_scaled(old, (w, h));
        Ok(true)
    }

    /// Turns the document by `degrees` clockwise about the canvas's centre. The canvas grows to the turned
    /// canvas's fitted bounds ([`Affine::bounds`]), every layer and mask is mapped into its own fitted bounds and
    /// the selection onto the new canvas; the corners the old canvas leaves are transparent. Guides stay where they
    /// are in canvas pixels (a turned guide would not be a guide). Multiples of 90° are [`Document::orient`]
    /// (exact). Fails for a number that is not finite.
    pub fn rotate(&mut self, degrees: f64, how: &Resampling) -> Result<(), ImagingError> {
        self.rotate_with(degrees, how, 0).map(|_| ())
    }

    pub(super) fn rotate_with(&mut self, degrees: f64, how: &Resampling, threads: usize) -> Result<bool, ImagingError> {
        if let Some(o) = quarter(degrees)? {
            if o == Orientation::Normal {
                return Ok(false);
            }
            self.orient(o)?;
            return Ok(true);
        }
        let q = degrees.rem_euclid(360.0);
        let turn = Affine::rotate_about(q, self.w as f64 / 2.0, self.h as f64 / 2.0);
        let b = turn.bounds(self.w, self.h).ok_or_else(|| ImagingError::limit("image too large"))?;
        check_canvas(b.w as u32, b.h as u32)?;
        let m = turn.then(&Affine::translate(-(b.x as f64), -(b.y as f64)));
        self.remap(b.w as u32, b.h as u32, &m, how, threads)?;
        Ok(true)
    }

    /// Every layer, mask and the selection mapped through `m` onto a `w` x `h` canvas.
    fn remap(&mut self, w: u32, h: u32, m: &Affine, how: &Resampling, threads: usize) -> Result<(), ImagingError> {
        let lin = self.light().cloned();
        let mut layers = map_layers(&self.layers, m, how.sampler, threads, lin.as_deref())?;
        super::text::sync_texts(&mut layers, self.format())?;
        let sel = match &self.sel {
            Some(s) => {
                let frame = Frame::Rect(Rect { x: 0, y: 0, w: w as i32, h: h as i32 });
                Some(transform(s, m, &options(how.selection_sampler(), Edge::Transparent, frame, threads))?)
            }
            None => None,
        };
        self.set_canvas(w, h, layers, sel);
        Ok(())
    }
}
