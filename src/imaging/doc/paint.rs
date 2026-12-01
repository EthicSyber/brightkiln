//! Painting (0.34 2c1): the brush, the eraser and the clone stamp, live strokes and colour picking. See
//! [`Stroke`] and the editor guide's "Painting".

use super::history::crop;
use super::select::locked;
use super::*;
use crate::imaging::adjust::AdjustOptions;
use crate::imaging::composite::{composite, Composite, Mask, MaskChannel, PorterDuff};
use crate::imaging::runner::Runner;
use crate::imaging::ColorSpace;
use std::collections::BTreeMap;

/// The largest brush diameter.
const MAX_SIZE: f32 = 4096.0;
/// The most points a stroke may have.
const MAX_POINTS: usize = 1 << 20;
/// The most dabs a stroke may place.
const MAX_DABS: u64 = 1 << 24;
/// The most pixels a stroke's dabs may cover, summed over the dabs (what painting costs).
const MAX_WORK: u64 = 1 << 34;
/// The smallest distance between two dabs, in pixels.
const MIN_STEP: f64 = 0.25;
/// The largest side of an image tip.
const MAX_TIP: u32 = 4096;
/// The largest coordinate magnitude of a point.
const MAX_COORD: f32 = 16_777_216.0;
/// The largest radius of [`Document::pick`].
const MAX_PICK: u32 = 500;

/// A brush's tip: the shape of one dab.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub enum Tip {
    /// A disc, its edge softened by [`Brush::hardness`].
    #[default]
    Round,
    /// An image: its alpha when it has one, else its grey (Rec. 709 luma of the stored colour), as a value from 0
    /// to 1 for each pixel. Its larger side is scaled to the dab's diameter (sides 1 to 4096).
    Image(Raster),
}

/// How a stroke lays down paint: the size and shape of its dabs, how far apart they are and how much each adds.
///
/// A stroke places dabs along its points: one at the first point, then one every `spacing` times the diameter
/// (at least a quarter of a pixel) along the lines between the points, the pressure taken linearly along each
/// line. Each dab has a diameter `size · (1 − size_pressure + size_pressure · p)` and a cap `opacity · (1 −
/// opacity_pressure + opacity_pressure · p)` for its pressure `p`. See [`Stroke`] for how dabs add up.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Brush {
    /// The diameter in pixels, 0 to 4096 (default 10).
    pub size: f32,
    /// Round tips: how hard the edge is, 0 (soft over the whole radius) to 1 (default: about a pixel's ramp).
    pub hardness: f32,
    /// The most a stroke covers, 0 to 1 (default 1).
    pub opacity: f32,
    /// How much each dab adds, 0 to 1 (default 1).
    pub flow: f32,
    /// The distance between dabs as a fraction of the diameter, 0.01 to 10 (default 0.25).
    pub spacing: f32,
    /// The tip.
    pub tip: Tip,
    /// How much the pen pressure changes the diameter, 0 to 1 (default 0: not at all).
    pub size_pressure: f32,
    /// How much the pen pressure changes the opacity, 0 to 1 (default 0).
    pub opacity_pressure: f32,
}

impl Default for Brush {
    fn default() -> Brush {
        Brush {
            size: 10.0,
            hardness: 1.0,
            opacity: 1.0,
            flow: 1.0,
            spacing: 0.25,
            tip: Tip::Round,
            size_pressure: 0.0,
            opacity_pressure: 0.0,
        }
    }
}

impl Brush {
    /// A round brush of this diameter with the default settings.
    pub fn round(size: f32) -> Brush {
        Brush { size, ..Brush::default() }
    }
}

/// A point of a stroke on the canvas, with the pen's pressure there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokePoint {
    /// Canvas coordinates (a pixel's centre is at `x + 0.5`).
    pub x: f32,
    /// See [`StrokePoint::x`].
    pub y: f32,
    /// From 0 to 1 (1: full pressure, what points without a pen have).
    pub pressure: f32,
}

impl StrokePoint {
    /// A point at full pressure.
    pub fn new(x: f32, y: f32) -> StrokePoint {
        StrokePoint { x, y, pressure: 1.0 }
    }

    /// A point with a pressure.
    pub fn with_pressure(x: f32, y: f32, pressure: f32) -> StrokePoint {
        StrokePoint { x, y, pressure }
    }
}

/// What a stroke does with its coverage.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum StrokeTool {
    /// The brush: a colour (straight RGBA from 0 to 1) composited with a blend mode. On a mask its Rec. 709 luma
    /// is painted (alpha not used).
    Paint {
        /// The colour.
        color: [f32; 4],
        /// The blend mode.
        blend: BlendMode,
    },
    /// The eraser: destination-out on pixels (alpha taken away), 0 painted on a mask.
    Erase,
    /// The clone stamp: the pixels at `(x + dx, y + dy)` of the source as it was before the stroke, composited at
    /// `(x, y)` with a blend mode. On a mask the source is that mask (`source` is not used).
    Clone {
        /// Where the pixels come from (a pixel layer's own pixels, or the merged image).
        source: Sample,
        /// The offset to the source, in whole pixels.
        dx: i32,
        /// See [`StrokeTool::Clone::dx`].
        dy: i32,
        /// The blend mode.
        blend: BlendMode,
    },
}

impl Default for StrokeTool {
    fn default() -> StrokeTool {
        StrokeTool::Paint { color: [0.0, 0.0, 0.0, 1.0], blend: BlendMode::Normal }
    }
}

impl StrokeTool {
    /// The brush with a colour (normal blend mode).
    pub fn paint(color: [f32; 4]) -> StrokeTool {
        StrokeTool::Paint { color, blend: BlendMode::Normal }
    }

    /// The clone stamp reading `source` at an offset (normal blend mode).
    pub fn clone_from(source: Sample, dx: i32, dy: i32) -> StrokeTool {
        StrokeTool::Clone { source, dx, dy, blend: BlendMode::Normal }
    }

    /// The name of a step holding a stroke of this tool: `"brush"`, `"eraser"` or `"clone stamp"`.
    pub fn name(&self) -> &'static str {
        match self {
            StrokeTool::Paint { .. } => "brush",
            StrokeTool::Erase => "eraser",
            StrokeTool::Clone { .. } => "clone stamp",
        }
    }
}

/// A brush stroke: what [`Command::Stroke`] applies, and what a live stroke ([`History::stroke_begin`]) gives once
/// it ends.
///
/// The stroke paints a pixel layer's pixels, or a layer's mask (`mask`), inside the selection (the whole canvas
/// when nothing is selected); a locked layer is refused. Its dabs ([`Brush`]) add up in a float coverage `m`
/// (0 everywhere at first): a dab of cap `c` and tip value `v` at a pixel makes `m = max(m, min(c, m + flow ·
/// v · (1 − m)))`. A round tip of diameter `d` (radius `R = d / 2`) has at a pixel whose centre is `r` from the
/// dab's centre the value `S(clamp((R + ½ − r) / (1 + (1 − hardness) · R), 0, 1))`, `S(t) = t²(3 − 2t)`; an image
/// tip is sampled bilinearly (from a copy halved in size as often as needed so that it is shrunk at most twice).
/// Diameters under one pixel multiply the values by `d²`. Once all the dabs are placed, the layer as it was before
/// the stroke is composited once with the tool's source ([`StrokeTool`]) under the coverage `m` times the
/// selection (one [`composite`](crate::imaging::composite::composite) call per canvas tile; colours rounded to the
/// document's codes first). Only the canvas tiles the dabs touch are composited and marked changed. In a document drawn in linear light ([`Document::set_linear_light`]) a pixel layer's composite runs in linear
/// values: the layer as it was and the source (rounded to codes as above) are decoded by the working profile's
/// curves, composited as floats and encoded, a pixel left as it was (or copied whole from the source) keeping its
/// codes; masks stay coverage.
///
/// Painting outside a layer's raster (or mask) grows it to take in the canvas tiles the dabs touch, by whole tiles
/// of its own grid (so a grown raster may reach up to 255 pixels past the canvas's edge); a mask grows with its
/// outside value. The eraser does not grow a pixel layer.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Stroke {
    /// The layer.
    pub id: LayerId,
    /// Paints the layer's mask instead of its pixels.
    pub mask: bool,
    /// What it does.
    pub tool: StrokeTool,
    /// The brush.
    pub brush: Brush,
    /// The points (at least one; at most 2²⁰).
    pub points: Vec<StrokePoint>,
}

impl Stroke {
    /// A stroke on a layer's pixels.
    pub fn new(id: LayerId, tool: StrokeTool, brush: Brush, points: Vec<StrokePoint>) -> Stroke {
        Stroke { id, mask: false, tool, brush, points }
    }

    /// The name of a step holding it.
    pub fn name(&self) -> &'static str {
        self.tool.name()
    }
}

// ------------------------------------------------------------------ checks

fn unit(v: f32, what: &str) -> Result<(), ImagingError> {
    if v.is_finite() && (0.0..=1.0).contains(&v) {
        Ok(())
    } else {
        Err(ImagingError::invalid(format!("a brush's {what} is 0 to 1")))
    }
}

/// Checks a brush's values.
pub(crate) fn check_brush(b: &Brush) -> Result<(), ImagingError> {
    if !(b.size.is_finite() && (0.0..=MAX_SIZE).contains(&b.size)) {
        return Err(ImagingError::invalid("a brush's size is 0 to 4096 pixels"));
    }
    if !(b.spacing.is_finite() && (0.01..=10.0).contains(&b.spacing)) {
        return Err(ImagingError::invalid("a brush's spacing is 0.01 to 10"));
    }
    unit(b.hardness, "hardness")?;
    unit(b.opacity, "opacity")?;
    unit(b.flow, "flow")?;
    unit(b.size_pressure, "size pressure")?;
    unit(b.opacity_pressure, "opacity pressure")?;
    if let Tip::Image(r) = &b.tip {
        let (w, h) = (r.width(), r.height());
        if w == 0 || h == 0 || w > MAX_TIP || h > MAX_TIP {
            return Err(ImagingError::invalid("an image tip is 1 to 4096 pixels on each side"));
        }
    }
    Ok(())
}

/// Checks a colour: four samples from 0 to 1.
pub(crate) fn check_color(c: &[f32; 4]) -> Result<(), ImagingError> {
    if c.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)) {
        Ok(())
    } else {
        Err(ImagingError::invalid("a colour's samples are 0 to 1"))
    }
}

fn check_point(p: &StrokePoint) -> Result<(), ImagingError> {
    let ok = p.x.is_finite()
        && p.y.is_finite()
        && p.x.abs() <= MAX_COORD
        && p.y.abs() <= MAX_COORD
        && p.pressure.is_finite()
        && (0.0..=1.0).contains(&p.pressure);
    if ok {
        Ok(())
    } else {
        Err(ImagingError::invalid(
            "a stroke's points have finite coordinates up to 2^24 in magnitude and a pressure of 0 to 1",
        ))
    }
}

// ------------------------------------------------------------------ the engine

/// One dab: its centre, diameter and cap.
#[derive(Clone, Copy, Debug)]
struct Dab {
    x: f64,
    y: f64,
    d: f64,
    c: f32,
}

/// Dabs placed at once.
const BATCH: usize = 1 << 16;

/// Dab placing over some points: the next point, the line being walked (its ends, length and the distance walked)
/// and where placing stands.
#[derive(Clone, Copy, Debug)]
struct Gen {
    i: usize,
    seg: Option<(StrokePoint, StrokePoint, f64, f64)>,
    walk: Walk,
}

/// Where dab placing stands: the last point and the distance left to the next dab.
#[derive(Clone, Copy, Debug, Default)]
struct Walk {
    last: Option<StrokePoint>,
    left: f64,
}

/// An image tip at one size: values row by row.
#[derive(Clone, Debug)]
struct Level {
    w: usize,
    h: usize,
    v: Vec<f32>,
}

/// What a stroke composites.
#[derive(Clone, Debug)]
enum Source {
    /// One pixel of paint (the brush and the eraser).
    Solid(Vec<u8>),
    /// A raster at its offset, with the value outside it (clone from a layer or a mask).
    Raster(Raster, i32, i32, Vec<u8>),
    /// The merged image of the document as it was (clone).
    Merged(Box<Document>),
}

/// What every painting tool shares: the target (a layer's pixels or mask) as it was, its format and value
/// outside its raster, the selection and the canvas; it grows the target and composites a coverage onto it.
#[derive(Clone, Debug)]
pub(crate) struct Painter {
    pub(crate) id: LayerId,
    pub(crate) mask: bool,
    pub(crate) fmt: PixelFormat,
    /// One pixel of the target's value outside its raster.
    pub(crate) fill: Vec<u8>,
    /// The target as it was, with its offset.
    pub(crate) base: Placed,
    sel: Option<Raster>,
    canvas: (u32, u32),
    pub(crate) threads: usize,
    /// The document's curves when it is drawn in linear light and the target is pixels (masks stay coverage).
    pub(crate) lin: Option<std::sync::Arc<crate::imaging::color::lin::Lin>>,
}

/// How a coverage is composited: the operator, the blend mode and the opacity.
pub(crate) type How = (PorterDuff, BlendMode, f32);

/// A source of pixels for a canvas area inside a tile (the tile's number and the area).
pub(crate) type SourceFn<'a> = dyn Fn(usize, Rect) -> Result<Raster, ImagingError> + Sync + 'a;

/// A stroke being painted: its coverage by canvas tile, the layer as it was, and where dab placing stands.
#[derive(Clone, Debug)]
pub(crate) struct Engine {
    pub(crate) p: Painter,
    tool: StrokeTool,
    brush: Brush,
    points: Vec<StrokePoint>,
    levels: Vec<Level>,
    source: Source,
    dx: i32,
    dy: i32,
    cov: BTreeMap<usize, Vec<f32>>,
    sources: BTreeMap<usize, (Rect, Raster)>,
    walk: Walk,
    dabs: u64,
    work: u64,
}

/// A raster's place: the raster, then its left and top edges on the canvas.
pub(crate) type Placed = (Raster, i32, i32);

/// The bytes of one pixel of `fmt` (8 or 16 bits) from values 0 to 1, rounded to the nearest code.
pub(crate) fn pixel(fmt: PixelFormat, vals: &[f32]) -> Vec<u8> {
    let mut out = Vec::new();
    for &v in vals {
        if fmt.depth == Depth::U16 {
            out.extend_from_slice(&((v.clamp(0.0, 1.0) * 65535.0).round() as u16).to_ne_bytes());
        } else {
            out.push((v.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
    }
    out
}

/// Rec. 709 luma of a straight colour.
pub(crate) fn luma(c: &[f32; 4]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

impl Painter {
    /// A painter of layer `id`'s pixels (or mask) in `doc`: fails for a layer that does not exist, is locked or
    /// holds no pixels (or no mask).
    pub(crate) fn new(doc: &Document, id: LayerId, mask: bool, threads: usize) -> Result<Painter, ImagingError> {
        let l = doc.layer(id).ok_or_else(|| ImagingError::invalid(format!("no layer {}", id.0)))?;
        locked(l)?;
        let (fmt, base, fill) = if mask {
            let m = l.mask.as_ref().ok_or_else(|| ImagingError::invalid(format!("layer {} has no mask", id.0)))?;
            let f = doc.mask_format();
            let out = if m.reveal_outside { 1.0 } else { 0.0 };
            (f, (m.raster.clone(), m.x, m.y), pixel(f, &[out]))
        } else {
            super::text::not_text(l)?;
            let Content::Pixels { raster, x, y } = &l.content else {
                return Err(ImagingError::invalid(format!("layer {} holds no pixels", id.0)));
            };
            let f = doc.format();
            (f, (raster.clone(), *x, *y), vec![0u8; f.bytes_per_pixel()])
        };
        Ok(Painter {
            id,
            mask,
            fmt,
            fill,
            base,
            sel: doc.selection().cloned(),
            canvas: (doc.width(), doc.height()),
            threads,
            lin: if mask { None } else { doc.light().cloned() },
        })
    }

    fn tiles_x(&self) -> usize {
        self.canvas.0.div_ceil(TILE) as usize
    }

    /// How many canvas tiles there are.
    pub(crate) fn tile_count(&self) -> usize {
        self.tiles_x() * self.canvas.1.div_ceil(TILE) as usize
    }

    /// Canvas tile `t`'s rectangle (cut to the canvas).
    pub(crate) fn tile_rect(&self, t: usize) -> Rect {
        let tx = self.tiles_x();
        let (x, y) = ((t % tx) as u32 * TILE, (t / tx) as u32 * TILE);
        Rect {
            x: x as i32,
            y: y as i32,
            w: (self.canvas.0 - x).min(TILE) as i32,
            h: (self.canvas.1 - y).min(TILE) as i32,
        }
    }

    /// Composites `cov` (coverage by canvas tile, each tile's values row by row) of tiles `tiles` onto `target`
    /// from the target as it was, with `src` and `how`, under the selection; first grows the target to take in
    /// those tiles when `grows`. Gives the canvas rectangles of the tiles.
    pub(crate) fn paint(
        &self,
        target: &mut Placed,
        cov: &BTreeMap<usize, Vec<f32>>,
        tiles: &[usize],
        grows: bool,
        src: &SourceFn<'_>,
        how: How,
    ) -> Result<Vec<Rect>, ImagingError> {
        if tiles.is_empty() {
            return Ok(Vec::new());
        }
        if grows {
            self.grow(target, tiles)?;
        }
        let (rx, ry) = (target.1, target.2);
        let cur = Rect { x: rx, y: ry, w: target.0.width() as i32, h: target.0.height() as i32 };
        let areas: Vec<(usize, Rect)> =
            tiles.iter().filter_map(|&k| meet(self.tile_rect(k), cur).map(|a| (k, a))).collect();
        let runner = Runner::new(self.threads);
        let outs = runner.items(areas.len(), |i| {
            let (k, a) = areas[i];
            let c = cov.get(&k).map(Vec::as_slice).unwrap_or(&[]);
            self.composite_area(self.tile_rect(k), c, a, src(k, a)?, how)
        })?;
        let fmt = self.fmt;
        for ((_, a), out) in areas.iter().zip(outs) {
            let rect = Rect { x: a.x - rx, y: a.y - ry, w: a.w, h: a.h };
            target.0.write_rect(rect, fmt, &out.to_bytes(), a.w as usize * fmt.bytes_per_pixel())?;
        }
        Ok(tiles.iter().map(|&k| self.tile_rect(k)).collect())
    }

    /// The composite of one canvas area `a` (inside tile `tr`, whose coverage is `cov`, and inside the target):
    /// the target as it was under `src` by the coverage times the selection.
    fn composite_area(&self, tr: Rect, cov: &[f32], a: Rect, src: Raster, how: How) -> Result<Raster, ImagingError> {
        let fmt = self.fmt;
        let (b, bx, by) = &self.base;
        let dst = region(b, *bx, *by, a, &self.fill, fmt)?;
        let n = a.w as usize * a.h as usize;
        let mut vals = Vec::new();
        vals.try_reserve_exact(n * 4).map_err(|_| ImagingError::limit("not enough memory to paint"))?;
        let sel = match &self.sel {
            Some(s) => Some(sel_codes(s, a)?),
            None => None,
        };
        let top = if fmt.depth == Depth::U16 { 65535.0f32 } else { 255.0 };
        for j in 0..a.h as usize {
            let row = (a.y - tr.y) as usize + j;
            for i in 0..a.w as usize {
                let col = (a.x - tr.x) as usize + i;
                let mut m = cov.get(row * tr.w as usize + col).copied().unwrap_or(0.0);
                if let Some(s) = &sel {
                    m *= s[j * a.w as usize + i] as f32 / top;
                }
                vals.extend_from_slice(&m.to_ne_bytes());
            }
        }
        let cf = PixelFormat { mode: Mode::Grey, depth: Depth::F32, space: ColorSpace::Linear };
        let cr = Raster::from_bytes(a.w as u32, a.h as u32, cf, &vals)?;
        let o = Composite {
            op: how.0,
            blend: how.1,
            opacity: how.2,
            mask: Some(Mask { raster: cr, offset: Some((0, 0)), channel: MaskChannel::Grey }),
            base: AdjustOptions { threads: 1, ..AdjustOptions::default() },
            ..Composite::default()
        };
        match &self.lin {
            Some(l) => l.composite_keeping(&dst, &src, &o, &Runner::new(1)),
            None => composite(&dst, &src, &o),
        }
    }

    /// Grows the target to take in tiles `tiles` of the canvas (cut to it), by whole tiles of its own grid.
    pub(crate) fn grow(&self, target: &mut Placed, tiles: &[usize]) -> Result<(), ImagingError> {
        let mut need: Option<(i64, i64, i64, i64)> = None;
        for &k in tiles {
            let a = self.tile_rect(k);
            let b = (a.x as i64, a.y as i64, (a.x + a.w) as i64, (a.y + a.h) as i64);
            need = Some(match need {
                None => b,
                Some(n) => (n.0.min(b.0), n.1.min(b.1), n.2.max(b.2), n.3.max(b.3)),
            });
        }
        let Some(n) = need else { return Ok(()) };
        grow_to(target, self.fmt, &self.fill, n)
    }

    /// Whether `cur` differs from the target as it was.
    pub(crate) fn changed(&self, cur: &Placed) -> bool {
        let (b, bx, by) = &self.base;
        (cur.1, cur.2) != (*bx, *by) || cur.0.bounds() != b.bounds() || super::history::diff_rect(b, &cur.0).is_some()
    }

    /// The target's values over the whole canvas as grey RGBA codes (`[v, v, v, top]`; its outside value outside
    /// it): what a fill of a mask matches.
    pub(crate) fn mask_codes(&self) -> Result<Vec<[u16; 4]>, ImagingError> {
        let (w, h) = (self.canvas.0, self.canvas.1);
        let top = if self.fmt.depth == Depth::U16 { 65535 } else { 255 };
        let (b, bx, by) = &self.base;
        let r = region(b, *bx, *by, Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, &self.fill, self.fmt)?;
        let bytes = r.to_bytes();
        let mut out = Vec::new();
        out.try_reserve_exact(w as usize * h as usize).map_err(|_| ImagingError::limit("not enough memory"))?;
        if self.fmt.bytes_per_pixel() == 2 {
            out.extend(bytes.as_chunks::<2>().0.iter().map(|c| {
                let v = u16::from_ne_bytes(*c);
                [v, v, v, top]
            }));
        } else {
            out.extend(bytes.iter().map(|&v| [v as u16, v as u16, v as u16, top]));
        }
        Ok(out)
    }

    /// The canvas tiles where something is selected (all of them with no selection).
    pub(crate) fn selected_tiles(&self) -> Result<Vec<usize>, ImagingError> {
        let n = self.tiles_x() * self.canvas.1.div_ceil(TILE) as usize;
        let Some(s) = &self.sel else { return Ok((0..n).collect()) };
        let mut out = Vec::new();
        for k in 0..n {
            if sel_codes(s, self.tile_rect(k))?.iter().any(|&v| v != 0) {
                out.push(k);
            }
        }
        Ok(out)
    }

    /// A path's coverage by canvas tile, for the tiles where it covers something.
    pub(crate) fn path_cov(
        &self,
        path: &crate::imaging::path::Path,
        antialias: bool,
    ) -> Result<BTreeMap<usize, Vec<f32>>, ImagingError> {
        let mut out = BTreeMap::new();
        let Some(b) = path.bounds() else { return Ok(out) };
        let canvas = Rect { x: 0, y: 0, w: self.canvas.0 as i32, h: self.canvas.1 as i32 };
        let grown = Rect {
            x: b.x.saturating_sub(1),
            y: b.y.saturating_sub(1),
            w: b.w.saturating_add(2),
            h: b.h.saturating_add(2),
        };
        let Some(area) = meet(grown, canvas) else { return Ok(out) };
        let t = TILE as i32;
        let tx = self.tiles_x();
        let ks: Vec<usize> = (area.y / t..=(area.y + area.h - 1) / t)
            .flat_map(|ty| (area.x / t..=(area.x + area.w - 1) / t).map(move |x| ty as usize * tx + x as usize))
            .collect();
        let runner = Runner::new(self.threads);
        let covs = runner.items(ks.len(), |i| {
            let r = crate::imaging::path::coverage(path, self.tile_rect(ks[i]), antialias)?;
            Ok(r.to_bytes().as_chunks::<4>().0.iter().map(|c| f32::from_ne_bytes(*c)).collect::<Vec<f32>>())
        })?;
        for (k, c) in ks.into_iter().zip(covs) {
            if c.iter().any(|&v| v > 0.0) {
                out.insert(k, c);
            }
        }
        Ok(out)
    }
}

impl Engine {
    /// A stroke on layer `id` (its pixels, or its mask) of `doc`, nothing painted yet.
    pub(crate) fn new(
        doc: &Document,
        id: LayerId,
        mask: bool,
        tool: &StrokeTool,
        brush: &Brush,
        threads: usize,
    ) -> Result<Engine, ImagingError> {
        let p = Painter::new(doc, id, mask, threads)?;
        check_brush(brush)?;
        let fmt = p.fmt;
        let (source, d) = match tool {
            StrokeTool::Paint { color, .. } => {
                check_color(color)?;
                let px = if mask { pixel(fmt, &[luma(color)]) } else { pixel(fmt, color) };
                (Source::Solid(px), (0, 0))
            }
            StrokeTool::Erase => {
                let px = if mask { pixel(fmt, &[0.0]) } else { pixel(fmt, &[0.0, 0.0, 0.0, 1.0]) };
                (Source::Solid(px), (0, 0))
            }
            StrokeTool::Clone { source, dx, dy, .. } => {
                let s = if mask {
                    Source::Raster(p.base.0.clone(), p.base.1, p.base.2, p.fill.clone())
                } else {
                    match source {
                        Sample::Merged => Source::Merged(Box::new(doc.clone())),
                        Sample::Layer(sid) => match doc.layer(*sid).map(|l| l.content.placed()) {
                            Some(Some((raster, x, y))) => {
                                Source::Raster(raster.clone(), x, y, vec![0u8; fmt.bytes_per_pixel()])
                            }
                            Some(_) => {
                                return Err(ImagingError::invalid(format!("layer {} holds no pixels", sid.0)));
                            }
                            None => return Err(ImagingError::invalid(format!("no layer {}", sid.0))),
                        },
                    }
                };
                (s, (*dx, *dy))
            }
        };
        let levels = match &brush.tip {
            Tip::Round => Vec::new(),
            Tip::Image(r) => levels(r)?,
        };
        Ok(Engine {
            p,
            tool: tool.clone(),
            brush: brush.clone(),
            points: Vec::new(),
            levels,
            source,
            dx: d.0,
            dy: d.1,
            cov: BTreeMap::new(),
            sources: BTreeMap::new(),
            walk: Walk::default(),
            dabs: 0,
            work: 0,
        })
    }

    /// The stroke as one command (every point given so far).
    pub(crate) fn stroke(&self) -> Stroke {
        Stroke {
            id: self.p.id,
            mask: self.p.mask,
            tool: self.tool.clone(),
            brush: self.brush.clone(),
            points: self.points.clone(),
        }
    }

    /// The step name.
    pub(crate) fn name(&self) -> &'static str {
        self.tool.name()
    }

    /// Every canvas tile the stroke has touched, as canvas rectangles.
    pub(crate) fn marks(&self) -> Vec<Rect> {
        self.cov.keys().map(|&t| self.p.tile_rect(t)).collect()
    }

    fn diameter(&self, p: f64) -> f64 {
        let k = self.brush.size_pressure as f64;
        self.brush.size as f64 * (1.0 - k + k * p)
    }

    fn cap(&self, p: f64) -> f32 {
        let k = self.brush.opacity_pressure as f64;
        (self.brush.opacity as f64 * (1.0 - k + k * p)) as f32
    }

    fn step(&self, d: f64) -> f64 {
        (self.brush.spacing as f64 * d).max(MIN_STEP)
    }

    fn dab(&self, x: f64, y: f64, p: f64) -> Dab {
        Dab { x, y, d: self.diameter(p), c: self.cap(p) }
    }

    /// The next dab of points `pts` from where `g` stands (`None`: no more).
    fn next_dab(&self, g: &mut Gen, pts: &[StrokePoint]) -> Option<Dab> {
        loop {
            if let Some((a, b, len, done)) = &mut g.seg {
                if g.walk.left <= *len - *done {
                    *done += g.walk.left;
                    let t = *done / *len;
                    let (ax, ay, ap) = (a.x as f64, a.y as f64, a.pressure as f64);
                    let (bx, by, bp) = (b.x as f64, b.y as f64, b.pressure as f64);
                    let d = self.dab(ax + t * (bx - ax), ay + t * (by - ay), ap + t * (bp - ap));
                    g.walk.left = self.step(d.d);
                    return Some(d);
                }
                g.walk.left -= *len - *done;
                g.walk.last = Some(*b);
                g.seg = None;
                continue;
            }
            let p = *pts.get(g.i)?;
            g.i += 1;
            match g.walk.last {
                None => {
                    let d = self.dab(p.x as f64, p.y as f64, p.pressure as f64);
                    g.walk.left = self.step(d.d);
                    g.walk.last = Some(p);
                    return Some(d);
                }
                Some(a) => {
                    let (ex, ey) = (p.x as f64 - a.x as f64, p.y as f64 - a.y as f64);
                    g.seg = Some((a, p, (ex * ex + ey * ey).sqrt(), 0.0));
                }
            }
        }
    }

    /// What a dab costs: the pixels of its square footprint.
    fn cost(&self, d: &Dab) -> u64 {
        let side = (self.footprint(d) * 2.0 + 3.0).min(1e12) as u64;
        side.saturating_mul(side)
    }

    /// Half the side of a dab's square footprint (beyond it the dab is 0).
    fn footprint(&self, d: &Dab) -> f64 {
        match self.levels.first() {
            None => d.d / 2.0 + 0.5,
            Some(l0) => {
                let (k, s) = self.level_of(d.d, l0);
                let l = &self.levels[k];
                (l.w.max(l.h) as f64 * s) / 2.0 + 1.0
            }
        }
    }

    /// The level an image dab of diameter `d` samples, with its scale (pixels per value).
    fn level_of(&self, d: f64, l0: &Level) -> (usize, f64) {
        let mut s = d / l0.w.max(l0.h) as f64;
        let mut k = 0;
        while s < 0.5 && k + 1 < self.levels.len() {
            k += 1;
            s *= 2.0;
        }
        (k, s)
    }

    /// Adds points to the stroke: places their dabs, adds them to the coverage and composites the canvas tiles
    /// they touch into `target` (the layer's raster or mask with its offset, as painted so far). Gives the canvas
    /// rectangles of those tiles. Fails, changing nothing, for bad points or a stroke past the limits.
    pub(crate) fn add(&mut self, pts: &[StrokePoint], target: &mut Placed) -> Result<Vec<Rect>, ImagingError> {
        for p in pts {
            check_point(p)?;
        }
        if self.points.len() + pts.len() > MAX_POINTS {
            return Err(ImagingError::limit("a stroke has at most 2^20 points"));
        }
        // first the count, so that a stroke past the limits changes nothing
        let (mut n, mut work) = (self.dabs, self.work);
        let mut g = Gen { i: 0, seg: None, walk: self.walk };
        while let Some(d) = self.next_dab(&mut g, pts) {
            n += 1;
            if n > MAX_DABS {
                return Err(ImagingError::limit("a stroke places at most 2^24 dabs"));
            }
            work = work.saturating_add(self.cost(&d));
            if work > MAX_WORK {
                return Err(ImagingError::limit("a stroke's dabs cover at most 2^34 pixels in all"));
            }
        }
        // then the dabs, a batch at a time
        let runner = Runner::new(self.p.threads);
        let mut g = Gen { i: 0, seg: None, walk: self.walk };
        let mut touched = std::collections::BTreeSet::new();
        let mut batch: Vec<Dab> = Vec::new();
        batch.try_reserve_exact(BATCH).map_err(|_| ImagingError::limit("not enough memory for the stroke"))?;
        loop {
            batch.clear();
            while batch.len() < BATCH {
                match self.next_dab(&mut g, pts) {
                    Some(d) => batch.push(d),
                    None => break,
                }
            }
            if batch.is_empty() {
                break;
            }
            self.cover(&batch, &mut touched, &runner)?;
        }
        self.points.extend_from_slice(pts);
        (self.dabs, self.work, self.walk) = (n, work, g.walk);
        if touched.is_empty() {
            return Ok(Vec::new());
        }
        // grow the target to take in the tiles touched, then composite them from the layer as it was
        let tiles: Vec<usize> = touched.into_iter().collect();
        if !matches!(self.tool, StrokeTool::Erase) || self.p.mask {
            self.p.grow(target, &tiles)?;
        }
        if let Source::Merged(d) = &self.source {
            let cur = Rect { x: target.1, y: target.2, w: target.0.width() as i32, h: target.0.height() as i32 };
            for &k in &tiles {
                let Some(a) = meet(self.p.tile_rect(k), cur) else { continue };
                if self.sources.get(&k).is_none_or(|(r, _)| *r != a) {
                    let s = merged_region(d, a, self.dx, self.dy, self.p.fmt)?;
                    self.sources.insert(k, (a, s));
                }
            }
        }
        let how = match &self.tool {
            StrokeTool::Paint { blend, .. } | StrokeTool::Clone { blend, .. } => (PorterDuff::Over, *blend, 1.0),
            StrokeTool::Erase if !self.p.mask => (PorterDuff::DestinationOut, BlendMode::Normal, 1.0),
            StrokeTool::Erase => (PorterDuff::Over, BlendMode::Normal, 1.0),
        };
        let (fmt, d) = (self.p.fmt, (self.dx, self.dy));
        let src = |k: usize, a: Rect| -> Result<Raster, ImagingError> {
            match &self.source {
                Source::Solid(px) => solid(a.w as u32, a.h as u32, fmt, px),
                Source::Raster(r, sx, sy, out) => {
                    region(r, *sx, *sy, Rect { x: a.x + d.0, y: a.y + d.1, w: a.w, h: a.h }, out, fmt)
                }
                Source::Merged(_) => Ok(self.sources.get(&k).map(|(_, r)| r.clone()).expect("rendered before")),
            }
        };
        self.p.paint(target, &self.cov, &tiles, false, &src, how)
    }

    /// Adds a batch of dabs to the coverage, tile by tile on threads (each tile's dabs in order), noting the tiles
    /// they touch.
    fn cover(
        &mut self,
        dabs: &[Dab],
        touched: &mut std::collections::BTreeSet<usize>,
        runner: &Runner,
    ) -> Result<(), ImagingError> {
        let (cw, ch) = (self.p.canvas.0 as i64, self.p.canvas.1 as i64);
        let t = TILE as i64;
        let tx = self.p.tiles_x() as i64;
        let mut per: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        for (i, d) in dabs.iter().enumerate() {
            let f = self.footprint(d);
            let x0 = ((d.x - f).floor().max(0.0) as i64).min(cw);
            let y0 = ((d.y - f).floor().max(0.0) as i64).min(ch);
            let x1 = ((d.x + f).ceil().max(0.0) as i64).min(cw);
            let y1 = ((d.y + f).ceil().max(0.0) as i64).min(ch);
            if x0 >= x1 || y0 >= y1 || d.d <= 0.0 {
                continue;
            }
            for ty in y0 / t..=(y1 - 1) / t {
                for txi in x0 / t..=(x1 - 1) / t {
                    per.entry((ty * tx + txi) as usize).or_default().push(i as u32);
                }
            }
        }
        for &k in per.keys() {
            if !self.cov.contains_key(&k) {
                let r = self.p.tile_rect(k);
                let n = r.w as usize * r.h as usize;
                let mut v = Vec::new();
                v.try_reserve_exact(n).map_err(|_| ImagingError::limit("not enough memory for the stroke"))?;
                v.resize(n, 0.0f32);
                self.cov.insert(k, v);
            }
            touched.insert(k);
        }
        let rects: BTreeMap<usize, Rect> = per.keys().map(|&k| (k, self.p.tile_rect(k))).collect();
        let parts: Vec<(Rect, &mut Vec<f32>, &Vec<u32>)> =
            self.cov.iter_mut().filter_map(|(k, v)| per.get(k).map(|ds| (rects[k], v, ds))).collect();
        let brush = (&self.brush, &self.levels);
        runner.each(parts, |_, (r, v, ds)| {
            for &i in ds {
                apply_dab(brush, &dabs[i as usize], r, v);
            }
            Ok(())
        })
    }

    /// Whether the stroke changed the target (painted as `cur`) from what it was.
    pub(crate) fn changed(&self, cur: &Placed) -> bool {
        self.p.changed(cur)
    }
}

/// Adds one dab to a tile's coverage (`r` the tile's canvas rectangle).
fn apply_dab((brush, levels): (&Brush, &Vec<Level>), d: &Dab, r: Rect, cov: &mut [f32]) {
    let flow = brush.flow;
    let small = if d.d < 1.0 { (d.d * d.d) as f32 } else { 1.0 };
    let (f, value): (f64, Box<dyn Fn(f64, f64) -> f32>) = match levels.first() {
        None => {
            let rad = d.d / 2.0;
            let soft = 1.0 + (1.0 - brush.hardness as f64) * rad;
            let (cx, cy) = (d.x, d.y);
            (
                rad + 0.5,
                Box::new(move |px: f64, py: f64| {
                    let (ex, ey) = (px - cx, py - cy);
                    let dist = (ex * ex + ey * ey).sqrt();
                    let t = ((rad + 0.5 - dist) / soft).clamp(0.0, 1.0);
                    (t * t * (3.0 - 2.0 * t)) as f32
                }),
            )
        }
        Some(l0) => {
            let mut s = d.d / l0.w.max(l0.h) as f64;
            let mut k = 0;
            while s < 0.5 && k + 1 < levels.len() {
                k += 1;
                s *= 2.0;
            }
            let l = &levels[k];
            let (cx, cy) = (d.x, d.y);
            let (hw, hh) = (l.w as f64 / 2.0, l.h as f64 / 2.0);
            (
                (l.w.max(l.h) as f64 * s) / 2.0 + 1.0,
                Box::new(move |px: f64, py: f64| {
                    let u = (px - cx) / s + hw - 0.5;
                    let v = (py - cy) / s + hh - 0.5;
                    bilinear(l, u, v)
                }),
            )
        }
    };
    let x0 = ((d.x - f).floor() as i64).max(r.x as i64);
    let y0 = ((d.y - f).floor() as i64).max(r.y as i64);
    let x1 = ((d.x + f).ceil() as i64).min((r.x + r.w) as i64);
    let y1 = ((d.y + f).ceil() as i64).min((r.y + r.h) as i64);
    for y in y0..y1 {
        let row = (y - r.y as i64) as usize * r.w as usize;
        for x in x0..x1 {
            let v = value(x as f64 + 0.5, y as f64 + 0.5) * small;
            if v <= 0.0 {
                continue;
            }
            let m = &mut cov[row + (x - r.x as i64) as usize];
            *m = m.max(d.c.min(*m + flow * v * (1.0 - *m)));
        }
    }
}

/// A tip level's value at `(u, v)` (value coordinates, centres at whole numbers), bilinear, 0 outside.
fn bilinear(l: &Level, u: f64, v: f64) -> f32 {
    let (i, j) = (u.floor(), v.floor());
    let (fu, fv) = ((u - i) as f32, (v - j) as f32);
    let (i, j) = (i as i64, j as i64);
    let at = |x: i64, y: i64| -> f32 {
        if x < 0 || y < 0 || x >= l.w as i64 || y >= l.h as i64 {
            0.0
        } else {
            l.v[y as usize * l.w + x as usize]
        }
    };
    let top = at(i, j) * (1.0 - fu) + at(i + 1, j) * fu;
    let bot = at(i, j + 1) * (1.0 - fu) + at(i + 1, j + 1) * fu;
    top * (1.0 - fv) + bot * fv
}

/// An image tip's values, then copies halved in size down to one value (each value the mean of the four it
/// covers, those past the edge counting 0).
fn levels(r: &Raster) -> Result<Vec<Level>, ImagingError> {
    let (w, h) = (r.width() as usize, r.height() as usize);
    let mut v = Vec::new();
    v.try_reserve_exact(w * h).map_err(|_| ImagingError::limit("not enough memory for the tip"))?;
    let alpha = matches!(r.format().mode, Mode::GreyAlpha | Mode::Rgba)
        || (r.format().mode == Mode::Indexed && r.palette().iter().any(|p| p[3] != 255));
    for y in 0..h as u32 {
        for x in 0..w as u32 {
            let p = r.get_pixel(x, y).unwrap_or([0.0; 4]);
            let val = if alpha { p[3] } else { 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2] };
            v.push(val.clamp(0.0, 1.0));
        }
    }
    let mut out = vec![Level { w, h, v }];
    loop {
        let l = out.last().expect("one level");
        if l.w == 1 && l.h == 1 {
            break;
        }
        let (nw, nh) = (l.w.div_ceil(2), l.h.div_ceil(2));
        let mut n = Vec::new();
        n.try_reserve_exact(nw * nh).map_err(|_| ImagingError::limit("not enough memory for the tip"))?;
        for y in 0..nh {
            for x in 0..nw {
                let mut s = 0.0f32;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = (2 * x + dx, 2 * y + dy);
                    if sx < l.w && sy < l.h {
                        s += l.v[sy * l.w + sx];
                    }
                }
                n.push(s / 4.0);
            }
        }
        out.push(Level { w: nw, h: nh, v: n });
    }
    Ok(out)
}

/// Where two rectangles meet (`None`: nowhere).
fn meet(a: Rect, b: Rect) -> Option<Rect> {
    let (x0, y0) = (a.x.max(b.x) as i64, a.y.max(b.y) as i64);
    let x1 = (a.x as i64 + a.w as i64).min(b.x as i64 + b.w as i64);
    let y1 = (a.y as i64 + a.h as i64).min(b.y as i64 + b.h as i64);
    (x1 > x0 && y1 > y0).then(|| Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 })
}

/// A raster of `w` x `h` pixels of one value.
pub(crate) fn solid(w: u32, h: u32, fmt: PixelFormat, px: &[u8]) -> Result<Raster, ImagingError> {
    let mut v = crate::imaging::raster::alloc_zeroed(w as usize * h as usize * px.len())?;
    if px.iter().any(|&b| b != 0) {
        for c in v.chunks_mut(px.len()) {
            c.copy_from_slice(px);
        }
    }
    Raster::from_bytes(w, h, fmt, &v)
}

/// Canvas area `a` of a raster placed at `(x, y)`, `out` where it has no pixels.
pub(super) fn region(
    r: &Raster,
    x: i32,
    y: i32,
    a: Rect,
    out: &[u8],
    fmt: PixelFormat,
) -> Result<Raster, ImagingError> {
    let mut dst = solid(a.w as u32, a.h as u32, fmt, out)?;
    let own = Rect { x, y, w: r.width() as i32, h: r.height() as i32 };
    if let Some(o) = meet(a, own) {
        let rc = Rect { x: o.x - x, y: o.y - y, w: o.w, h: o.h };
        let part = crop(r, rc)?;
        let stride = o.w as usize * fmt.bytes_per_pixel();
        dst.write_rect(Rect { x: o.x - a.x, y: o.y - a.y, w: o.w, h: o.h }, fmt, &part.to_bytes(), stride)?;
    }
    Ok(dst)
}

/// Canvas area `a` shifted by `(dx, dy)` of a document's merged image (transparent outside the canvas).
fn merged_region(d: &Document, a: Rect, dx: i32, dy: i32, fmt: PixelFormat) -> Result<Raster, ImagingError> {
    let s = Rect { x: a.x + dx, y: a.y + dy, w: a.w, h: a.h };
    let zero = vec![0u8; fmt.bytes_per_pixel()];
    let mut dst = solid(a.w as u32, a.h as u32, fmt, &zero)?;
    if let Some(o) = meet(s, d.bounds()) {
        let part = d.merged(o, &RenderOptions { threads: 1, cancel: None })?;
        let stride = o.w as usize * fmt.bytes_per_pixel();
        dst.write_rect(Rect { x: o.x - s.x, y: o.y - s.y, w: o.w, h: o.h }, fmt, &part.to_bytes(), stride)?;
    }
    Ok(dst)
}

/// The selection's codes over canvas area `a`.
pub(super) fn sel_codes(s: &Raster, a: Rect) -> Result<Vec<u16>, ImagingError> {
    let fmt = s.format();
    let n = a.w as usize * a.h as usize;
    let mut buf = crate::imaging::raster::alloc_zeroed(n * fmt.bytes_per_pixel())?;
    s.read_rect(a, fmt, &mut buf, a.w as usize * fmt.bytes_per_pixel())?;
    Ok(if fmt.bytes_per_pixel() == 2 {
        buf.as_chunks::<2>().0.iter().map(|b| u16::from_ne_bytes(*b)).collect()
    } else {
        buf.iter().map(|&b| b as u16).collect()
    })
}

/// Grows `target` (in format `fmt`, `fill` outside it) by whole tiles of its own grid to take in the canvas
/// rectangle `n` (`x0, y0, x1, y1`); old tiles are reused where the grids meet, new ones share one fill buffer per
/// size.
pub(crate) fn grow_to(
    target: &mut Placed,
    fmt: PixelFormat,
    fill: &[u8],
    n: (i64, i64, i64, i64),
) -> Result<(), ImagingError> {
    let (r, rx, ry) = (&target.0, target.1 as i64, target.2 as i64);
    let (rw, rh) = (r.width() as i64, r.height() as i64);
    let (mut x0, mut y0, mut x1, mut y1) = (rx, ry, rx + rw, ry + rh);
    let empty = rw == 0 || rh == 0;
    let t = TILE as i64;
    // grid lines of the raster's own tiles at or below, and at or above, a coordinate
    let down = |anchor: i64, v: i64| anchor + (v - anchor).div_euclid(t) * t;
    let up = |anchor: i64, v: i64| anchor + (v - anchor + t - 1).div_euclid(t) * t;
    if empty {
        (x0, y0, x1, y1) = (down(rx, n.0), down(ry, n.1), up(rx, n.2), up(ry, n.3));
    } else {
        (x0, y0) = (x0.min(down(rx, n.0)), y0.min(down(ry, n.1)));
        (x1, y1) = (x1.max(up(rx, n.2)), y1.max(up(ry, n.3)));
    }
    if (x0, y0, x1, y1) == (rx, ry, rx + rw, ry + rh) {
        return Ok(());
    }
    let (nw, nh) = (x1 - x0, y1 - y0);
    if nw > u32::MAX as i64 || nh > u32::MAX as i64 || x0 < i32::MIN as i64 || y0 < i32::MIN as i64 {
        return Err(ImagingError::limit("the layer would grow too large"));
    }
    let shell = Raster::shell(nw as u32, nh as u32, fmt)?;
    let bpp = fmt.bytes_per_pixel();
    let (sx, sy) = ((rx - x0) as u32, (ry - y0) as u32);
    let aligned = sx.is_multiple_of(TILE) && sy.is_multiple_of(TILE);
    let old_tx = (rw as u32).div_ceil(TILE);
    let mut fills: BTreeMap<(i32, i32), Arc<Vec<u8>>> = BTreeMap::new();
    let mut tiles_out = Vec::new();
    tiles_out
        .try_reserve_exact(shell.tile_count())
        .map_err(|_| ImagingError::limit("not enough memory for the layer"))?;
    for t in 0..shell.tile_count() {
        let tr = shell.tile_rect(t);
        // the same tile of the old raster, when the grids meet
        let old = if aligned && !empty {
            let (ox, oy) = (tr.x as i64 - sx as i64, tr.y as i64 - sy as i64);
            if ox >= 0 && oy >= 0 && ox < rw && oy < rh {
                let ot = (oy as u32 / TILE * old_tx + ox as u32 / TILE) as usize;
                let orc = r.tile_rect(ot);
                (orc.w == tr.w && orc.h == tr.h && orc.x as i64 == ox && orc.y as i64 == oy).then(|| r.tile(ot).clone())
            } else {
                None
            }
        } else {
            None
        };
        if let Some(o) = old {
            tiles_out.push(o);
            continue;
        }
        let ov = if empty {
            None
        } else {
            meet(
                Rect { x: tr.x, y: tr.y, w: tr.w, h: tr.h },
                Rect { x: sx as i32, y: sy as i32, w: rw as i32, h: rh as i32 },
            )
        };
        match ov {
            None => {
                let f = match fills.get(&(tr.w, tr.h)) {
                    Some(f) => f.clone(),
                    None => {
                        let n = tr.w as usize * tr.h as usize;
                        let mut v = crate::imaging::raster::alloc_zeroed(n * bpp)?;
                        if fill.iter().any(|&b| b != 0) {
                            for c in v.chunks_mut(bpp) {
                                c.copy_from_slice(fill);
                            }
                        }
                        let f = Arc::new(v);
                        fills.insert((tr.w, tr.h), f.clone());
                        f
                    }
                };
                tiles_out.push(f);
            }
            Some(o) => {
                let n = tr.w as usize * tr.h as usize;
                let mut v = crate::imaging::raster::alloc_zeroed(n * bpp)?;
                if fill.iter().any(|&b| b != 0) {
                    for c in v.chunks_mut(bpp) {
                        c.copy_from_slice(fill);
                    }
                }
                let src = Rect { x: o.x - sx as i32, y: o.y - sy as i32, w: o.w, h: o.h };
                let mut buf = crate::imaging::raster::alloc_zeroed(o.w as usize * o.h as usize * bpp)?;
                r.read_rect(src, fmt, &mut buf, o.w as usize * bpp)?;
                let row = tr.w as usize * bpp;
                for j in 0..o.h as usize {
                    let dy = (o.y - tr.y) as usize + j;
                    let dx = (o.x - tr.x) as usize;
                    v[dy * row + dx * bpp..dy * row + (dx + o.w as usize) * bpp]
                        .copy_from_slice(&buf[j * o.w as usize * bpp..(j + 1) * o.w as usize * bpp]);
                }
                tiles_out.push(Arc::new(v));
            }
        }
    }
    *target = (shell.with_tiles(tiles_out), x0 as i32, y0 as i32);
    Ok(())
}

// ------------------------------------------------------------------ the document's side

impl Document {
    /// A layer's raster (or mask) and offset, to paint.
    pub(super) fn target(&self, id: LayerId, mask: bool) -> Result<Placed, ImagingError> {
        let l = self.layer(id).ok_or_else(|| ImagingError::invalid(format!("no layer {}", id.0)))?;
        if mask {
            let m = l.mask.as_ref().ok_or_else(|| ImagingError::invalid(format!("layer {} has no mask", id.0)))?;
            return Ok((m.raster.clone(), m.x, m.y));
        }
        super::text::not_text(l)?;
        match &l.content {
            Content::Pixels { raster, x, y } => Ok((raster.clone(), *x, *y)),
            _ => Err(ImagingError::invalid(format!("layer {} holds no pixels", id.0))),
        }
    }

    /// Puts a painted raster (or mask) and its offset into a layer, marking `marks` (canvas rectangles: a
    /// painted raster changes nothing outside them, a grown part being transparent or the mask's outside value);
    /// gives what was there.
    pub(super) fn put_target(
        &mut self,
        id: LayerId,
        mask: bool,
        p: Placed,
        marks: &[Rect],
    ) -> Result<Placed, ImagingError> {
        let (parent, i) = self.find(id)?;
        let l = &mut self.stack_mut(parent)[i];
        let old = if mask {
            let m = l.mask.as_mut().ok_or_else(|| ImagingError::invalid(format!("layer {} has no mask", id.0)))?;
            let old = (std::mem::replace(&mut m.raster, p.0), m.x, m.y);
            (m.x, m.y) = (p.1, p.2);
            old
        } else {
            let Content::Pixels { raster, x, y } = &mut l.content else {
                return Err(ImagingError::invalid(format!("layer {} holds no pixels", id.0)));
            };
            let old = (std::mem::replace(raster, p.0), *x, *y);
            (*x, *y) = (p.1, p.2);
            old
        };
        self.mark(marks.iter().map(|r| Some(Rect64::of(*r))).collect());
        Ok(old)
    }

    /// The colour at canvas pixel `(x, y)` as `sample` reads it, straight RGBA from 0 to 1: one pixel (`radius`
    /// 0), or the mean of the square of side `2 · radius + 1` around it inside the canvas (radius up to 500),
    /// weighted by alpha (the mean of the premultiplied colours divided by the mean alpha; colour 0 where every
    /// pixel is transparent). A layer gives its own pixels (transparent where it has none; not its opacity, mask
    /// or blend mode). Fails when the pixel is outside the canvas.
    pub fn pick(&self, x: i32, y: i32, radius: u32, sample: Sample) -> Result<[f32; 4], ImagingError> {
        if radius > MAX_PICK {
            return Err(ImagingError::invalid("a pick's radius is at most 500"));
        }
        if x < 0 || y < 0 || x as u32 >= self.w || y as u32 >= self.h {
            return Err(ImagingError::invalid(format!("({x}, {y}) is outside the canvas")));
        }
        let r = radius as i64;
        let (x0, y0) = ((x as i64 - r).max(0), (y as i64 - r).max(0));
        let (x1, y1) = ((x as i64 + r + 1).min(self.w as i64), (y as i64 + r + 1).min(self.h as i64));
        let a = Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 };
        let fmt = self.format();
        let px = match sample {
            Sample::Merged => self.merged(a, &RenderOptions { threads: 1, cancel: None })?,
            Sample::Layer(id) => match self.layer(id).map(|l| l.content.placed()) {
                Some(Some((raster, x, y))) => region(raster, x, y, a, &vec![0u8; fmt.bytes_per_pixel()], fmt)?,
                Some(_) => return Err(ImagingError::invalid(format!("layer {} holds no pixels", id.0))),
                None => return Err(ImagingError::invalid(format!("no layer {}", id.0))),
            },
        };
        let top = if fmt.depth == Depth::U16 { 65535.0f64 } else { 255.0 };
        let b = px.to_bytes();
        let (mut sum, mut alpha) = ([0.0f64; 3], 0.0f64);
        let n = a.w as usize * a.h as usize;
        for i in 0..n {
            let s = |k: usize| -> f64 {
                if fmt.depth == Depth::U16 {
                    u16::from_ne_bytes([b[i * 8 + k * 2], b[i * 8 + k * 2 + 1]]) as f64 / top
                } else {
                    b[i * 4 + k] as f64 / top
                }
            };
            let al = s(3);
            for (k, v) in sum.iter_mut().enumerate() {
                *v += s(k) * al;
            }
            alpha += al;
        }
        if alpha <= 0.0 {
            return Ok([0.0; 4]);
        }
        Ok([
            (sum[0] / alpha).clamp(0.0, 1.0) as f32,
            (sum[1] / alpha).clamp(0.0, 1.0) as f32,
            (sum[2] / alpha).clamp(0.0, 1.0) as f32,
            (alpha / n as f64) as f32,
        ])
    }
}
