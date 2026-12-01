//! Layer transforms (0.34 2d2): moving, turning, mirroring and freely transforming (scale, rotation, skew,
//! perspective) a layer or the selection's contents, and the bounds of a layer's content.

use super::geom::{in_light, mapped_by, moved, orientation_map, turned_rect, Resampling};
use super::paint::{grow_to, pixel, region, sel_codes, Placed};
use super::select::{locked, sub_code};
use super::text::each_text;
use super::{Content, Document, Layer, LayerId};
use crate::imaging::adjust::AdjustOptions;
use crate::imaging::composite::{composite, Composite};
use crate::imaging::resample::{project, Affine, Frame, Projective, Sampler};
use crate::imaging::{Depth, Edge, ImagingError, Mode, Orientation, PixelFormat, Raster, Runner};
use crate::surface::Rect;

/// Which parts of a layer a layer transform moves ([`Document::translate`], [`Document::transform`],
/// [`Document::orient_layer`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Parts {
    /// The layer's content and its mask together (the default: a mask is linked to its layer).
    #[default]
    Both,
    /// The content only: a pixel layer's pixels, or every layer in a group (each with its own mask); the layer's
    /// own mask stays where it is.
    Content,
    /// The layer's own mask only.
    Mask,
}

/// What a raster is, for the walk over a layer's rasters.
#[derive(Clone, Copy)]
enum Of {
    /// Pixels (transparent outside).
    Pixels,
    /// A mask, revealing outside when `true`.
    Mask(bool),
}

/// Whether a pixel's bytes show.
type Shows = Box<dyn Fn(&[u8]) -> bool>;

/// What a turn of a layer did: the turned box and the old box's corner (what undoes it).
type Turned = Option<(Rect, (i32, i32))>;

type Visit<'a> = dyn FnMut(&mut Raster, &mut i32, &mut i32, Of) -> Result<(), ImagingError> + 'a;

/// Every raster of `l` that `parts` names: a pixel layer's pixels, or every raster of every layer in a group, and
/// the layer's own mask (text layers' pixels are drawn from their settings: [`texts`] maps those).
fn visit(l: &mut Layer, parts: Parts, f: &mut Visit<'_>) -> Result<(), ImagingError> {
    if parts != Parts::Mask {
        match &mut l.content {
            Content::Pixels { raster, x, y } => f(raster, x, y, Of::Pixels)?,
            Content::Group { children, .. } => {
                for c in children {
                    visit(c, Parts::Both, f)?;
                }
            }
            _ => {}
        }
    }
    if parts != Parts::Content {
        if let Some(m) = &mut l.mask {
            let reveal = m.reveal_outside;
            f(&mut m.raster, &mut m.x, &mut m.y, Of::Mask(reveal))?;
        }
    }
    Ok(())
}

/// Maps every text layer that `parts` of `l` name by `m` (canvas to canvas).
fn texts(l: &mut Layer, parts: Parts, m: &Affine) -> Result<(), ImagingError> {
    if parts == Parts::Mask {
        return Ok(());
    }
    each_text(l, &mut |t| {
        t.map(m);
        Ok(())
    })
}

/// Whether `parts` of `l` name a text layer.
fn has_text(l: &Layer, parts: Parts) -> bool {
    let mut v = Vec::new();
    super::text::texts_in(std::slice::from_ref(l), &mut v);
    parts != Parts::Mask && !v.is_empty()
}

/// Fails when `parts` of `l` name nothing that exists: content of an adjustment layer, the mask of a layer
/// without one, or both of an adjustment without a mask.
fn check_parts(l: &Layer, parts: Parts) -> Result<(), ImagingError> {
    let id = l.id.0;
    let adj = matches!(l.content, Content::Adjustment(_));
    match parts {
        Parts::Content if adj => Err(ImagingError::invalid(format!("layer {id} is an adjustment: it holds no pixels"))),
        Parts::Mask if l.mask.is_none() => Err(ImagingError::invalid(format!("layer {id} has no mask"))),
        Parts::Both if adj && l.mask.is_none() => {
            Err(ImagingError::invalid(format!("layer {id} has nothing to move (an adjustment without a mask)")))
        }
        _ => Ok(()),
    }
}

/// Fails when `l` or a layer in it is locked.
fn check_unlocked(l: &Layer) -> Result<(), ImagingError> {
    locked(l)?;
    l.children().iter().try_for_each(check_unlocked)
}

/// The smallest rectangle (in canvas pixels) holding the visible pixels of a raster at `(x, y)`: alpha above 0
/// for pixels, values other than the outside value for masks.
fn visible(r: &Raster, x: i32, y: i32, of: Of) -> Option<Rect> {
    let fmt = r.format();
    let bpp = fmt.bytes_per_pixel();
    let sample = if fmt.depth == Depth::U16 { 2 } else { 1 };
    let shows: Shows = match of {
        Of::Pixels => Box::new(move |p: &[u8]| p[bpp - sample..].iter().any(|&b| b != 0)),
        Of::Mask(false) => Box::new(|p: &[u8]| p.iter().any(|&b| b != 0)),
        Of::Mask(true) => Box::new(|p: &[u8]| p.iter().any(|&b| b != 0xff)),
    };
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for t in 0..r.tile_count() {
        let tr = r.tile_rect(t);
        let data = r.tile(t);
        let quick = match of {
            Of::Mask(true) => data.iter().all(|&b| b == 0xff),
            _ => data.iter().all(|&b| b == 0),
        };
        if quick {
            continue;
        }
        let row = tr.w as usize * bpp;
        for (j, line) in data.chunks(row.max(1)).take(tr.h as usize).enumerate() {
            let mut first = None;
            let mut last = 0;
            for (i, p) in line[..row].chunks(bpp).enumerate() {
                if shows(p) {
                    first.get_or_insert(i);
                    last = i;
                }
            }
            if let Some(f) = first {
                let yy = tr.y as i64 + j as i64;
                (x0, x1) = (x0.min(tr.x as i64 + f as i64), x1.max(tr.x as i64 + last as i64 + 1));
                (y0, y1) = (y0.min(yy), y1.max(yy + 1));
            }
        }
    }
    (x1 > x0).then(|| Rect { x: x0 as i32 + x, y: y0 as i32 + y, w: (x1 - x0) as i32, h: (y1 - y0) as i32 })
}

/// The union of two rectangles.
fn union(a: Option<Rect>, b: Rect) -> Rect {
    match a {
        None => b,
        Some(a) => {
            let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
            let (x1, y1) = (
                (a.x as i64 + a.w as i64).max(b.x as i64 + b.w as i64),
                (a.y as i64 + a.h as i64).max(b.y as i64 + b.h as i64),
            );
            Rect { x: x0, y: y0, w: (x1 - x0 as i64) as i32, h: (y1 - y0 as i64) as i32 }
        }
    }
}

/// A map that is a move by whole pixels (and the move), if it is one.
fn whole_move(m: &Projective) -> Option<(i32, i32)> {
    let a = m.to_affine()?;
    let whole = |v: f64| v == v.floor() && v.abs() <= i32::MAX as f64;
    let moves = a.a == 1.0 && a.b == 0.0 && a.d == 0.0 && a.e == 1.0 && whole(a.c) && whole(a.f);
    moves.then_some((a.c as i32, a.f as i32))
}

/// What a layer transform did, for the history.
pub(super) enum Moved {
    /// Nothing changed.
    Nothing,
    /// The layer moved by whole pixels.
    Shifted(i32, i32),
    /// The layer was resampled: what it was.
    Replaced(Box<Layer>),
}

/// What moving or transforming the selection's contents gives: the target (raster and offset), the canvas
/// rectangles it changed, and the new selection.
pub(super) type Lifted = (Placed, Vec<Rect>, Option<Raster>);

impl Document {
    /// The smallest rectangle (canvas pixels) holding what `parts` of layer `id` show: pixels with alpha above 0,
    /// mask values other than the mask's outside value; `None` when nothing shows. This is the box layer flips and
    /// turns pivot on ([`Document::orient_layer`]). Fails for a layer that does not exist or `parts` naming
    /// nothing that exists (an adjustment's content, a missing mask).
    pub fn content_bounds(&self, id: LayerId, parts: Parts) -> Result<Option<Rect>, ImagingError> {
        let mut l = self.layer(id).ok_or_else(|| ImagingError::invalid(format!("no layer {}", id.0)))?.clone();
        check_parts(&l, parts)?;
        let mut u: Option<Rect> = None;
        visit(&mut l, parts, &mut |r, x, y, of| {
            if let Some(b) = visible(r, *x, *y, of) {
                u = Some(union(u, b));
            }
            Ok(())
        })?;
        if parts != Parts::Mask {
            each_text(&mut l, &mut |t| {
                if let Some(b) = t.drawn().and_then(|(r, x, y)| visible(r, x, y, Of::Pixels)) {
                    u = Some(union(u, b));
                }
                Ok(())
            })?;
        }
        Ok(u)
    }

    /// The layer `id`, checked for a layer transform: it exists, it and the layers in it are unlocked, and
    /// `parts` name something.
    fn movable(&self, id: LayerId, parts: Parts) -> Result<Layer, ImagingError> {
        let l = self.layer(id).ok_or_else(|| ImagingError::invalid(format!("no layer {}", id.0)))?;
        check_unlocked(l)?;
        check_parts(l, parts)?;
        Ok(l.clone())
    }

    /// Moves `parts` of layer `id` by `(dx, dy)` whole pixels: no pixel is resampled. A group moves every layer
    /// in it; an adjustment layer only its mask. Fails for a locked layer (or one holding a locked layer),
    /// `parts` naming nothing that exists, and offsets past the `i32` range.
    pub fn translate(&mut self, id: LayerId, dx: i32, dy: i32, parts: Parts) -> Result<(), ImagingError> {
        self.movable(id, parts)?;
        self.shift_layer(id, dx, dy, parts)
    }

    /// Moves `parts` of layer `id` by `(dx, dy)` without checks (what undoing a move does).
    pub(super) fn shift_layer(&mut self, id: LayerId, dx: i32, dy: i32, parts: Parts) -> Result<(), ImagingError> {
        if (dx, dy) == (0, 0) {
            return Ok(());
        }
        let mut l = self.layer(id).ok_or_else(|| ImagingError::invalid(format!("no layer {}", id.0)))?.clone();
        visit(&mut l, parts, &mut |_, x, y, _| {
            (*x, *y) = (moved(*x, dx as i64)?, moved(*y, dy as i64)?);
            Ok(())
        })?;
        texts(&mut l, parts, &Affine::translate(dx as f64, dy as f64))?;
        self.edit(id, |old| *old = l)
    }

    /// Maps `parts` of layer `id` through `m` (canvas to canvas: an [`Affine`] turned into one with `.into()`,
    /// or a perspective from [`Projective::quad`]): every raster is resampled into its fitted bounds as
    /// [`resample::project`](project) maps it, with `how`'s sampler on the stored values (pixels in linear values in
    /// a document drawn in linear light, as [`Resampling`] says); pixels have a
    /// transparent edge, masks their outside value. A group maps every layer in it, an adjustment layer only its
    /// mask. A map that moves by whole pixels is [`Document::translate`]. Fails for a locked layer, `parts`
    /// naming nothing that exists, a raster whose corner the map puts behind the horizon, and sizes past the
    /// limits; nothing changes then.
    pub fn transform(
        &mut self,
        id: LayerId,
        m: &Projective,
        how: &Resampling,
        parts: Parts,
    ) -> Result<(), ImagingError> {
        self.transform_with(id, m, how, parts, 0).map(|_| ())
    }

    pub(super) fn transform_with(
        &mut self,
        id: LayerId,
        m: &Projective,
        how: &Resampling,
        parts: Parts,
        threads: usize,
    ) -> Result<Moved, ImagingError> {
        let old = self.movable(id, parts)?;
        if !m.is_finite() || m.inverse().is_none() {
            return Err(ImagingError::invalid("a layer's transform must be finite and not singular"));
        }
        let affine = m.to_affine();
        if affine.is_none() && has_text(&old, parts) {
            return Err(ImagingError::invalid(format!(
                "layer {} is or holds a text layer: rasterize it before a perspective transform",
                id.0
            )));
        }
        if let Some((dx, dy)) = whole_move(m) {
            if (dx, dy) == (0, 0) {
                return Ok(Moved::Nothing);
            }
            self.shift_layer(id, dx, dy, parts)?;
            return Ok(Moved::Shifted(dx, dy));
        }
        let mut l = old.clone();
        if let Some(a) = affine {
            texts(&mut l, parts, &a)?;
        }
        let sampler = how.sampler;
        let lin = self.light().cloned();
        visit(&mut l, parts, &mut |r, x, y, of| {
            let edge = match of {
                Of::Mask(true) => Edge::Constant([1.0; 4]),
                _ => Edge::Transparent,
            };
            let light = if matches!(of, Of::Pixels) { lin.as_deref() } else { None };
            (*r, *x, *y) = in_light(light, sampler, r, threads, |r| mapped_by(r, *x, *y, m, sampler, edge, threads))?;
            Ok(())
        })?;
        if l == old {
            return Ok(Moved::Nothing);
        }
        self.edit(id, |o| *o = l)?;
        Ok(Moved::Replaced(Box::new(old)))
    }

    /// Turns and mirrors `parts` of layer `id` as `o` says ([`Raster::orient`]), exactly (whole pixels), about the
    /// box of what it shows ([`Document::content_bounds`]): the turned box keeps the old box's centre, rounded
    /// down to whole pixels (`x + ⌊(w − w′) / 2⌋`, likewise for `y`), and every raster turns inside it. A layer
    /// showing nothing does not change. Fails as [`Document::translate`] does.
    pub fn orient_layer(&mut self, id: LayerId, o: Orientation, parts: Parts) -> Result<(), ImagingError> {
        self.orient_layer_with(id, o, parts).map(|_| ())
    }

    /// [`Document::orient_layer`], giving the turned box and the old box's corner (what undoes it) when it
    /// changed something.
    pub(super) fn orient_layer_with(
        &mut self,
        id: LayerId,
        o: Orientation,
        parts: Parts,
    ) -> Result<Turned, ImagingError> {
        self.movable(id, parts)?;
        if o == Orientation::Normal {
            return Ok(None);
        }
        let Some(u) = self.content_bounds(id, parts)? else { return Ok(None) };
        let (w2, h2) = if o.swaps_size() { (u.h, u.w) } else { (u.w, u.h) };
        let to = |v: i32, a: i32, b: i32| moved(v, (a as i64 - b as i64).div_euclid(2));
        let corner = (to(u.x, u.w, w2)?, to(u.y, u.h, h2)?);
        self.turn_layer(id, parts, o, u, corner)?;
        Ok(Some((Rect { x: corner.0, y: corner.1, w: w2, h: h2 }, (u.x, u.y))))
    }

    /// Turns every raster `parts` of layer `id` name as `o` says inside the box `from`, the turned box's corner
    /// going to `to` (no checks: also what undoing a turn does).
    pub(super) fn turn_layer(
        &mut self,
        id: LayerId,
        parts: Parts,
        o: Orientation,
        from: Rect,
        to: (i32, i32),
    ) -> Result<(), ImagingError> {
        let mut l = self.layer(id).ok_or_else(|| ImagingError::invalid(format!("no layer {}", id.0)))?.clone();
        let size = (from.w as i64, from.h as i64);
        visit(&mut l, parts, &mut |r, x, y, _| {
            let (rx, ry) = (*x as i64 - from.x as i64, *y as i64 - from.y as i64);
            let rect = (rx, ry, rx + r.width() as i64, ry + r.height() as i64);
            let (nx, ny) = turned_rect(o, size, rect);
            (*x, *y) = (moved(to.0, nx)?, moved(to.1, ny)?);
            *r = r.orient(o)?;
            Ok(())
        })?;
        let m = Affine::translate(-(from.x as f64), -(from.y as f64))
            .then(&orientation_map(o, from.w as f64, from.h as f64))
            .then(&Affine::translate(to.0 as f64, to.1 as f64));
        texts(&mut l, parts, &m)?;
        self.edit(id, |old| *old = l)
    }

    /// Moves the selected part of a layer's pixels (or, with `mask`, of its mask) by `(dx, dy)` whole pixels, the
    /// selection with it: [`Document::transform_selected`] with that move (a hard selection's pixels move as
    /// bytes).
    pub fn move_selected(&mut self, id: LayerId, mask: bool, dx: i32, dy: i32) -> Result<(), ImagingError> {
        let m = Projective::from(Affine::translate(dx as f64, dy as f64));
        self.transform_selected(id, mask, &m, &Resampling::default())
    }

    /// Lifts the selected part of a layer's pixels (or, with `mask`, of its mask) and maps it through `m`
    /// (canvas to canvas), the selection with it.
    ///
    /// With `s` the selection (0 to 1): the lifted part is the pixels with alpha `α·s`, the remainder those with
    /// alpha `α·(1 − s)` (each rounded to the nearest code, halves up); for a mask of values `v` and outside value
    /// `o`, the lifted part is grey `v` with alpha `s` and the remainder `v·(1 − s) + o·s`, so the vacated part
    /// takes the outside value. The lifted part is mapped as [`Document::transform`] maps a raster, into its
    /// fitted bounds, then composited with normal blending over the remainder, which grows by whole tiles of its
    /// own grid when it does not already hold it (in a document drawn in linear light, pixels are mapped and
    /// composited in linear values, as [`Document::transform`] and [`Fill`](super::Fill) say). The selection is
    /// mapped onto the canvas bilinearly (with the nearest pixel when that is
    /// the sampler). Fails without a selection (nothing selected), for a locked layer, a layer without pixels (or
    /// mask), and the transform's failures.
    pub fn transform_selected(
        &mut self,
        id: LayerId,
        mask: bool,
        m: &Projective,
        how: &Resampling,
    ) -> Result<(), ImagingError> {
        if let Some((cur, marks, sel)) = self.lifted(id, mask, m, how, 0)? {
            self.put_target(id, mask, cur, &marks)?;
            if sel != self.sel {
                self.set_selection(sel);
            }
        }
        Ok(())
    }

    /// What [`Document::transform_selected`] makes (none when nothing would change), leaving the document as
    /// it is.
    pub(super) fn lifted(
        &self,
        id: LayerId,
        mask: bool,
        m: &Projective,
        how: &Resampling,
        threads: usize,
    ) -> Result<Option<Lifted>, ImagingError> {
        let l = self.layer(id).ok_or_else(|| ImagingError::invalid(format!("no layer {}", id.0)))?;
        locked(l)?;
        let (base, bx, by) = self.target(id, mask)?;
        if !m.is_finite() || m.inverse().is_none() {
            return Err(ImagingError::invalid("a transform must be finite and not singular"));
        }
        let sel = self.sel.as_ref().ok_or_else(|| ImagingError::invalid("nothing is selected"))?;
        let sb = self.selection_bounds().ok_or_else(|| ImagingError::invalid("nothing is selected"))?;
        if m.to_affine() == Some(Affine::IDENTITY) {
            return Ok(None);
        }
        let (fmt, outside) = if mask {
            let reveal = l.mask.as_ref().is_some_and(|k| k.reveal_outside);
            (self.mask_format(), if reveal { 1.0 } else { 0.0 })
        } else {
            (self.format(), 0.0)
        };
        let fill = if mask { pixel(fmt, &[outside]) } else { vec![0u8; fmt.bytes_per_pixel()] };
        let top: u32 = if fmt.depth == Depth::U16 { 65535 } else { 255 };
        let wide = fmt.depth == Depth::U16;
        let o_code = if outside > 0.0 { top } else { 0 };
        let lift_fmt = if mask { PixelFormat { mode: Mode::GreyAlpha, ..fmt } } else { fmt };
        // the target and the selection over the selection's bounds
        let t = region(&base, bx, by, sb, &fill, fmt)?;
        let s = sel_codes(sel, sb)?;
        let codes = |b: &[u8]| -> Vec<u32> {
            if wide {
                b.as_chunks::<2>().0.iter().map(|c| u16::from_ne_bytes(*c) as u32).collect()
            } else {
                b.iter().map(|&c| c as u32).collect()
            }
        };
        let put = |v: &[u32]| -> Vec<u8> {
            if wide {
                v.iter().flat_map(|&c| (c as u16).to_ne_bytes()).collect()
            } else {
                v.iter().map(|&c| c as u8).collect()
            }
        };
        let tv = codes(&t.to_bytes());
        let nc = if mask { 1 } else { 4 };
        let mut lift = Vec::with_capacity(s.len() * if mask { 2 } else { 4 });
        let mut rest = tv.clone();
        for (k, &sv) in s.iter().enumerate() {
            let sv = sv as u32;
            let p = &tv[k * nc..k * nc + nc];
            if mask {
                let v = p[0];
                lift.extend_from_slice(&[v, sv]);
                let r = v as u64 * (top - sv) as u64 + o_code as u64 * sv as u64;
                rest[k] = ((2 * r + top as u64) / (2 * top as u64)) as u32;
            } else {
                let a = p[3];
                lift.extend_from_slice(&[p[0], p[1], p[2], sub_code(a as u16, (top - sv) as u16, top) as u32]);
                rest[k * 4 + 3] = sub_code(a as u16, sv as u16, top) as u32;
            }
        }
        let lift = Raster::from_bytes(sb.w as u32, sb.h as u32, lift_fmt, &put(&lift))?;
        let rest = Raster::from_bytes(sb.w as u32, sb.h as u32, fmt, &put(&rest))?;
        // the remainder into the target where the target is
        let mut cur: Placed = (base.clone(), bx, by);
        let own = Rect { x: bx, y: by, w: base.width() as i32, h: base.height() as i32 };
        if let Some(a) = meet(sb, own) {
            let bpp = fmt.bytes_per_pixel();
            let mut buf = vec![0u8; a.w as usize * a.h as usize * bpp];
            rest.read_rect(Rect { x: a.x - sb.x, y: a.y - sb.y, w: a.w, h: a.h }, fmt, &mut buf, a.w as usize * bpp)?;
            cur.0.write_rect(Rect { x: a.x - bx, y: a.y - by, w: a.w, h: a.h }, fmt, &buf, a.w as usize * bpp)?;
        }
        // the lifted part mapped, then composited over the remainder grown to hold it
        let lin = if mask { None } else { self.light().cloned() };
        let (moved, lx, ly) = in_light(lin.as_deref(), how.sampler, &lift, threads, |r| {
            mapped_by(r, sb.x, sb.y, m, how.sampler, Edge::Transparent, threads)
        })?;
        let mut marks = vec![sb];
        if moved.width() > 0 && moved.height() > 0 {
            let mr = Rect { x: lx, y: ly, w: moved.width() as i32, h: moved.height() as i32 };
            let n = (lx as i64, ly as i64, lx as i64 + mr.w as i64, ly as i64 + mr.h as i64);
            let (rx, ry) = (cur.1 as i64, cur.2 as i64);
            let (rw, rh) = (cur.0.width() as i64, cur.0.height() as i64);
            if rw == 0 || rh == 0 || n.0 < rx || n.1 < ry || n.2 > rx + rw || n.3 > ry + rh {
                grow_to(&mut cur, fmt, &fill, n)?;
            }
            let c = Composite {
                x: lx - cur.1,
                y: ly - cur.2,
                base: AdjustOptions { threads, ..AdjustOptions::default() },
                ..Composite::default()
            };
            cur.0 = match &lin {
                Some(l) => l.composite_keeping(&cur.0, &moved, &c, &Runner::new(threads))?,
                None => composite(&cur.0, &moved, &c)?,
            };
            marks.push(mr);
        }
        // the selection mapped with it
        let new_sel = Some(mapped_selection(sel, Some(sb), m, how.selection_sampler(), threads)?);
        let same = (cur.1, cur.2) == (bx, by)
            && cur.0.bounds() == base.bounds()
            && super::history::diff_rect(&base, &cur.0).is_none();
        if same && new_sel == self.sel {
            return Ok(None);
        }
        Ok(Some((cur, marks, new_sel)))
    }
}

/// The overlap of two rectangles, if any.
fn meet(a: Rect, b: Rect) -> Option<Rect> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let x1 = (a.x as i64 + a.w as i64).min(b.x as i64 + b.w as i64);
    let y1 = (a.y as i64 + a.h as i64).min(b.y as i64 + b.h as i64);
    (x1 > x0 as i64 && y1 > y0 as i64).then(|| Rect {
        x: x0,
        y: y0,
        w: (x1 - x0 as i64) as i32,
        h: (y1 - y0 as i64) as i32,
    })
}

/// The selection `sel` (whose selected pixels lie in `bounds`) mapped through `m` onto the canvas with `sampler`:
/// only the bounds are mapped (outside them nothing is selected), so a map needs only their corners in front of
/// the horizon.
pub(super) fn mapped_selection(
    sel: &Raster,
    bounds: Option<Rect>,
    m: &Projective,
    sampler: Sampler,
    threads: usize,
) -> Result<Raster, ImagingError> {
    if !m.is_finite() || m.inverse().is_none() {
        return Err(ImagingError::invalid("a transform must be finite and not singular"));
    }
    let canvas = Rect { x: 0, y: 0, w: sel.width() as i32, h: sel.height() as i32 };
    let Some(b) = bounds else { return Ok(sel.clone()) };
    let part = sel.crop(b)?;
    let local = Projective::from(Affine::translate(b.x as f64, b.y as f64)).then(m);
    if !local.in_front(part.width(), part.height()) {
        return Err(ImagingError::invalid("a corner of the selection would lie behind the horizon"));
    }
    let opts = super::geom::options(sampler, Edge::Transparent, Frame::Rect(canvas), threads);
    project(&part, &local, &opts)
}
