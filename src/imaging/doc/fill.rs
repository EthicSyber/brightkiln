//! The other painting tools (0.34 2c2): the bucket fill, gradients and shapes. See [`Fill`], [`Gradient`] and
//! [`Shape`], and the editor guide's "Painting".

use super::paint::{check_color, luma, pixel, solid, Painter, Placed};
use super::select::region;
use super::*;
use crate::imaging::color::lin::LINEAR_F32;
use crate::imaging::composite::PorterDuff;
use crate::imaging::path::{LineStyle, Path};
use std::collections::BTreeMap;

/// The most stops a gradient may have.
const MAX_STOPS: usize = 256;
/// The largest coordinate magnitude a tool takes.
const MAX_COORD: f32 = 16_777_216.0;

/// The bucket fill: the pixels whose colour is near the colour at `(x, y)`, painted with a colour.
///
/// A pixel matches as for the magic wand ([`Wand`]): none of its four samples differs from the colour at `(x, y)`
/// by more than `tolerance` (8-bit units at both depths; pixels of alpha 0 count as all zero; a mask's values as
/// grey), joined to it through matching pixels by their sides (or also their corners, `diagonal`) when
/// `contiguous`, else anywhere. The matching pixels are composited with the colour (its Rec. 709 luma on a mask),
/// the opacity and the blend mode, under the selection (colours rounded to the document's codes first). In a document drawn in linear light ([`Document::set_linear_light`]) a pixel layer's composite runs in linear
/// values: the layer as it was and the source (rounded to codes as above) are decoded by the working profile's
/// curves, composited as floats and encoded, a pixel left as it was (or copied whole from the source) keeping its
/// codes; masks stay coverage.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Fill {
    /// The layer.
    pub id: LayerId,
    /// Fills the layer's mask instead of its pixels.
    pub mask: bool,
    /// The pixel whose colour is matched (on the canvas).
    pub x: i32,
    /// See [`Fill::x`].
    pub y: i32,
    /// The colour, straight RGBA from 0 to 1.
    pub color: [f32; 4],
    /// 0 to 255 in 8-bit units (default 32).
    pub tolerance: f32,
    /// Only the pixels joined to `(x, y)` (default true).
    pub contiguous: bool,
    /// Joined through corners too (default false).
    pub diagonal: bool,
    /// Where the colours are matched: `None` (the default) the layer's own pixels (or mask), else a pixel layer's
    /// pixels or the merged image.
    pub sample: Option<Sample>,
    /// 0 to 1 (default 1).
    pub opacity: f32,
    /// The blend mode.
    pub blend: BlendMode,
}

impl Fill {
    /// A fill of layer `id`'s pixels from `(x, y)` with `color`, the other settings their defaults.
    pub fn new(id: LayerId, x: i32, y: i32, color: [f32; 4]) -> Fill {
        Fill {
            id,
            mask: false,
            x,
            y,
            color,
            tolerance: 32.0,
            contiguous: true,
            diagonal: false,
            sample: None,
            opacity: 1.0,
            blend: BlendMode::Normal,
        }
    }
}

/// A gradient's shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GradientKind {
    /// Along the line from `start` to `end`.
    #[default]
    Linear,
    /// Around `start`, out to the distance of `end`.
    Radial,
}

/// What a gradient does past its ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Spread {
    /// The end colours go on.
    #[default]
    Pad,
    /// It starts again.
    Repeat,
    /// It goes back and forth.
    Reflect,
}

/// A gradient over the canvas, painted under the selection.
///
/// At each pixel centre `p` it takes a position `t`: linear, `(p − start)·(end − start) / |end − start|²`;
/// radial, `|p − start| / |end − start|` (in 64-bit floats); then [`Spread`] (pad: `t` clamped to 0..1; repeat:
/// `t − ⌊t⌋`; reflect: `t` folded back and forth over 0..1). The colour at `t` comes from the stops (positions 0
/// to 1, in order; before the first and after the last, their colours; two stops at one position make a hard
/// edge, the later one from there): between two stops, the premultiplied colours mixed linearly, then divided by
/// the mixed alpha. `start` equal to `end` gives the last stop's colour everywhere. Colours are rounded to the
/// document's codes (no dither) and composited with the opacity and the blend mode; on a mask, their Rec. 709
/// luma. In a document drawn in linear light ([`Document::set_linear_light`]) the pixels' stops are decoded by the
/// working profile's curves first (`curve(v)` of each straight value, not rounded to a code), mixed as above in
/// linear values, and composited as floats; the result is encoded (see [`Document::set_linear_light`]).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Gradient {
    /// The layer.
    pub id: LayerId,
    /// Paints the layer's mask instead of its pixels.
    pub mask: bool,
    /// Linear or radial.
    pub kind: GradientKind,
    /// The start (linear) or centre (radial), on the canvas.
    pub start: [f32; 2],
    /// The end (linear), or a point on the circle of `t = 1` (radial).
    pub end: [f32; 2],
    /// The stops: position and straight RGBA colour (1 to 256 of them, positions in order).
    pub stops: Vec<(f32, [f32; 4])>,
    /// Past the ends.
    pub spread: Spread,
    /// 0 to 1 (default 1).
    pub opacity: f32,
    /// The blend mode.
    pub blend: BlendMode,
}

impl Gradient {
    /// A gradient of layer `id`'s pixels, padded, opaque and normal.
    pub fn new(
        id: LayerId,
        kind: GradientKind,
        start: [f32; 2],
        end: [f32; 2],
        stops: Vec<(f32, [f32; 4])>,
    ) -> Gradient {
        Gradient {
            id,
            mask: false,
            kind,
            start,
            end,
            stops,
            spread: Spread::Pad,
            opacity: 1.0,
            blend: BlendMode::Normal,
        }
    }
}

/// A shape's outline.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ShapeKind {
    /// A rectangle (any fraction of a pixel).
    Rect {
        /// The left edge.
        x: f32,
        /// The top edge.
        y: f32,
        /// The width.
        w: f32,
        /// The height.
        h: f32,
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
    },
    /// A closed polygon (filled by the nonzero rule).
    Polygon(Vec<[f32; 2]>),
    /// An open line through the points (stroked only).
    Line(Vec<[f32; 2]>),
}

impl ShapeKind {
    /// The name of a step holding a shape of this kind.
    pub fn name(&self) -> &'static str {
        match self {
            ShapeKind::Rect { .. } => "rectangle",
            ShapeKind::Ellipse { .. } => "ellipse",
            ShapeKind::Polygon(_) => "polygon",
            ShapeKind::Line(_) => "line",
        }
    }
}

/// A shape filled and stroked: its fill (`fill`, not for lines) composited first, then its outline stroked with
/// `line` ([`Path::stroked`](crate::imaging::path::Path::stroked)), both by the in-house rasterizer
/// ([`imaging::path`](crate::imaging::path)), antialiased or not, with the opacity and the blend mode, under the
/// selection; on a mask, the colours' Rec. 709 luma (colours rounded to the document's codes first). In a document drawn in linear light ([`Document::set_linear_light`]) a pixel layer's composite runs in linear
/// values: the layer as it was and the source (rounded to codes as above) are decoded by the working profile's
/// curves, composited as floats and encoded, a pixel left as it was (or copied whole from the source) keeping its
/// codes; masks stay coverage.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Shape {
    /// The layer.
    pub id: LayerId,
    /// Paints the layer's mask instead of its pixels.
    pub mask: bool,
    /// The outline.
    pub kind: ShapeKind,
    /// The fill colour (none: not filled).
    pub fill: Option<[f32; 4]>,
    /// The stroke colour (none: not stroked).
    pub stroke: Option<[f32; 4]>,
    /// The stroke's width, joins and caps.
    pub line: LineStyle,
    /// Edges by covered area (default true), else by pixel centre.
    pub antialias: bool,
    /// 0 to 1 (default 1).
    pub opacity: f32,
    /// The blend mode.
    pub blend: BlendMode,
}

impl Shape {
    /// A shape on layer `id`'s pixels, neither filled nor stroked yet (set `fill`, `stroke`), a line of width 1.
    pub fn new(id: LayerId, kind: ShapeKind) -> Shape {
        Shape {
            id,
            mask: false,
            kind,
            fill: None,
            stroke: None,
            line: LineStyle::default(),
            antialias: true,
            opacity: 1.0,
            blend: BlendMode::Normal,
        }
    }

    /// The name of a step holding it: `"rectangle"`, `"ellipse"`, `"polygon"` or `"line"`.
    pub fn name(&self) -> &'static str {
        self.kind.name()
    }
}

fn opacity_ok(v: f32) -> Result<(), ImagingError> {
    if v.is_finite() && (0.0..=1.0).contains(&v) {
        Ok(())
    } else {
        Err(ImagingError::invalid("an opacity is 0 to 1"))
    }
}

fn coord_ok(v: &[f32]) -> Result<(), ImagingError> {
    if v.iter().all(|c| c.is_finite() && c.abs() <= MAX_COORD) {
        Ok(())
    } else {
        Err(ImagingError::invalid("a coordinate is not finite or larger than 2^24"))
    }
}

/// One pixel of a colour for the target (its luma on a mask).
fn paint_pixel(fmt: PixelFormat, mask: bool, c: &[f32; 4]) -> Vec<u8> {
    if mask {
        pixel(fmt, &[luma(c)])
    } else {
        pixel(fmt, c)
    }
}

/// A raster of one pixel repeated over an area.
fn solid_of(a: Rect, fmt: PixelFormat, px: &[u8]) -> Result<Raster, ImagingError> {
    solid(a.w as u32, a.h as u32, fmt, px)
}

/// A tile's coverage of `n` values, allocated fallibly.
fn values(n: usize, v: f32) -> Result<Vec<f32>, ImagingError> {
    let mut out = Vec::new();
    out.try_reserve_exact(n).map_err(|_| ImagingError::limit("not enough memory to paint"))?;
    out.resize(n, v);
    Ok(out)
}

// ------------------------------------------------------------------ the fill

/// The bucket fill on `doc`: the target painted (with the marks), or `None` when it changes nothing.
pub(super) fn fill(doc: &Document, f: &Fill, threads: usize) -> Result<Option<(Placed, Vec<Rect>)>, ImagingError> {
    let p = Painter::new(doc, f.id, f.mask, threads)?;
    check_color(&f.color)?;
    opacity_ok(f.opacity)?;
    if !(f.tolerance.is_finite() && (0.0..=255.0).contains(&f.tolerance)) {
        return Err(ImagingError::invalid("a fill's tolerance is 0 to 255"));
    }
    let (w, h) = (doc.width() as usize, doc.height() as usize);
    if f.x < 0 || f.y < 0 || f.x as usize >= w || f.y as usize >= h {
        return Err(ImagingError::invalid(format!("the fill's pixel ({}, {}) is outside the canvas", f.x, f.y)));
    }
    let px = match f.sample {
        Some(s) => doc.sampled(s, threads)?,
        None if f.mask => p.mask_codes()?,
        None => doc.sampled(Sample::Layer(f.id), threads)?,
    };
    let m = if doc.depth() == Depth::U16 { 65535 } else { 255 };
    let how = (f.tolerance, f.contiguous, f.diagonal);
    let r = region(&px, (w, h), (f.x as usize, f.y as usize), how, m)?;
    // the coverage of the tiles holding matching pixels
    let mut cov = BTreeMap::new();
    for k in 0..p.tile_count() {
        let tr = p.tile_rect(k);
        let mut v = values(tr.w as usize * tr.h as usize, 0.0)?;
        let mut any = false;
        for y in 0..tr.h as usize {
            let row = (tr.y as usize + y) * w + tr.x as usize;
            for x in 0..tr.w as usize {
                if r.v[row + x] != 0 {
                    v[y * tr.w as usize + x] = 1.0;
                    any = true;
                }
            }
        }
        if any {
            cov.insert(k, v);
        }
    }
    let tiles: Vec<usize> = cov.keys().copied().collect();
    let paint = paint_pixel(p.fmt, f.mask, &f.color);
    let src = |_: usize, a: Rect| solid_of(a, p.fmt, &paint);
    let mut target = p.base.clone();
    let marks = p.paint(&mut target, &cov, &tiles, true, &src, (PorterDuff::Over, f.blend, f.opacity))?;
    Ok(p.changed(&target).then_some((target, marks)))
}

// ------------------------------------------------------------------ gradients

/// Checks a gradient's values.
fn check_gradient(g: &Gradient) -> Result<(), ImagingError> {
    opacity_ok(g.opacity)?;
    coord_ok(&[g.start[0], g.start[1], g.end[0], g.end[1]])?;
    if g.stops.is_empty() || g.stops.len() > MAX_STOPS {
        return Err(ImagingError::invalid("a gradient has 1 to 256 stops"));
    }
    let mut last = 0.0f32;
    for (pos, c) in &g.stops {
        if !(pos.is_finite() && (0.0..=1.0).contains(pos)) || *pos < last {
            return Err(ImagingError::invalid("a gradient's stop positions are 0 to 1, in order"));
        }
        last = *pos;
        check_color(c)?;
    }
    Ok(())
}

/// The colour of a gradient at position `t` (spread already applied).
fn color_at(stops: &[(f32, [f32; 4])], t: f64) -> [f32; 4] {
    let first = &stops[0];
    if t < first.0 as f64 {
        return first.1;
    }
    // the last stop at or before t
    let i = stops.iter().rposition(|s| s.0 as f64 <= t).unwrap_or(0);
    let Some(b) = stops.get(i + 1) else { return stops[i].1 };
    let a = &stops[i];
    let f = ((t - a.0 as f64) / (b.0 as f64 - a.0 as f64)) as f32;
    let al = a.1[3] + (b.1[3] - a.1[3]) * f;
    if al <= 0.0 {
        return [0.0; 4];
    }
    let mut out = [0.0f32; 4];
    for (k, o) in out.iter_mut().take(3).enumerate() {
        let pa = a.1[k] * a.1[3];
        let pb = b.1[k] * b.1[3];
        *o = ((pa + (pb - pa) * f) / al).clamp(0.0, 1.0);
    }
    out[3] = al.clamp(0.0, 1.0);
    out
}

/// A gradient's position at canvas point `(x, y)`, spread applied (`None`: start and end are the same point).
fn position(g: &Gradient, x: f64, y: f64) -> Option<f64> {
    let (sx, sy) = (g.start[0] as f64, g.start[1] as f64);
    let (dx, dy) = (g.end[0] as f64 - sx, g.end[1] as f64 - sy);
    let l2 = dx * dx + dy * dy;
    if l2 == 0.0 {
        return None;
    }
    let t = match g.kind {
        GradientKind::Linear => ((x - sx) * dx + (y - sy) * dy) / l2,
        GradientKind::Radial => (((x - sx) * (x - sx) + (y - sy) * (y - sy)) / l2).sqrt(),
    };
    Some(match g.spread {
        Spread::Pad => t.clamp(0.0, 1.0),
        Spread::Repeat => t - t.floor(),
        Spread::Reflect => {
            let u = t - 2.0 * (t / 2.0).floor();
            if u > 1.0 {
                2.0 - u
            } else {
                u
            }
        }
    })
}

/// The gradient's colour at a pixel (its centre).
pub(crate) fn gradient_color(g: &Gradient, x: i64, y: i64) -> [f32; 4] {
    match position(g, x as f64 + 0.5, y as f64 + 0.5) {
        Some(t) => color_at(&g.stops, t),
        None => g.stops[g.stops.len() - 1].1,
    }
}

/// A gradient on `doc`: the target painted (with the marks), or `None` when it changes nothing.
pub(super) fn gradient(
    doc: &Document,
    g: &Gradient,
    threads: usize,
) -> Result<Option<(Placed, Vec<Rect>)>, ImagingError> {
    let p = Painter::new(doc, g.id, g.mask, threads)?;
    check_gradient(g)?;
    let tiles = p.selected_tiles()?;
    let mut cov = BTreeMap::new();
    for &k in &tiles {
        let tr = p.tile_rect(k);
        cov.insert(k, values(tr.w as usize * tr.h as usize, 1.0)?);
    }
    let (fmt, mask) = (p.fmt, g.mask);
    // linear light: the stops' colours decoded by the curves (not rounded) and mixed in linear values, as floats
    let lin_stops: Option<Vec<(f32, [f32; 4])>> = p.lin.as_ref().map(|l| {
        g.stops.iter().map(|(t, c)| (*t, [l.linear(0, c[0]), l.linear(1, c[1]), l.linear(2, c[2]), c[3]])).collect()
    });
    let src = |_: usize, a: Rect| -> Result<Raster, ImagingError> {
        if let Some(stops) = &lin_stops {
            let mut v = crate::imaging::raster::alloc_zeroed(a.w as usize * a.h as usize * 16)?;
            let mut i = 0;
            for y in a.y as i64..(a.y + a.h) as i64 {
                for x in a.x as i64..(a.x + a.w) as i64 {
                    let c = match position(g, x as f64 + 0.5, y as f64 + 0.5) {
                        Some(t) => color_at(stops, t),
                        None => stops[stops.len() - 1].1,
                    };
                    for (k, ch) in c.iter().enumerate() {
                        v[i + 4 * k..i + 4 * k + 4].copy_from_slice(&ch.to_ne_bytes());
                    }
                    i += 16;
                }
            }
            return Raster::from_bytes(a.w as u32, a.h as u32, LINEAR_F32, &v);
        }
        let bpp = fmt.bytes_per_pixel();
        let mut v = crate::imaging::raster::alloc_zeroed(a.w as usize * a.h as usize * bpp)?;
        let mut i = 0;
        for y in a.y as i64..(a.y + a.h) as i64 {
            for x in a.x as i64..(a.x + a.w) as i64 {
                let px = paint_pixel(fmt, mask, &gradient_color(g, x, y));
                v[i..i + bpp].copy_from_slice(&px);
                i += bpp;
            }
        }
        Raster::from_bytes(a.w as u32, a.h as u32, fmt, &v)
    };
    let mut target = p.base.clone();
    let marks = p.paint(&mut target, &cov, &tiles, true, &src, (PorterDuff::Over, g.blend, g.opacity))?;
    Ok(p.changed(&target).then_some((target, marks)))
}

// ------------------------------------------------------------------ shapes

/// A shape's path: closed for rectangles, ellipses and polygons, open for lines.
fn shape_path(k: &ShapeKind) -> Result<Path, ImagingError> {
    let mut p = Path::new();
    match k {
        ShapeKind::Rect { x, y, w, h } => {
            coord_ok(&[*x, *y, *w, *h, x + w, y + h])?;
            p.rect(*x, *y, *w, *h);
        }
        ShapeKind::Ellipse { x, y, w, h } => {
            coord_ok(&[*x, *y, *w, *h, x + w, y + h])?;
            p.ellipse(*x, *y, *w, *h);
        }
        ShapeKind::Polygon(pts) => p.add_polygon(pts),
        ShapeKind::Line(pts) => {
            for (i, q) in pts.iter().enumerate() {
                if i == 0 {
                    p.move_to(q[0], q[1]);
                } else {
                    p.line_to(q[0], q[1]);
                }
            }
        }
    }
    p.check()?;
    Ok(p)
}

/// A shape on `doc`: the target painted (with the marks), or `None` when it changes nothing.
pub(super) fn shape(doc: &Document, s: &Shape, threads: usize) -> Result<Option<(Placed, Vec<Rect>)>, ImagingError> {
    let mut p = Painter::new(doc, s.id, s.mask, threads)?;
    opacity_ok(s.opacity)?;
    s.line.check()?;
    if let ShapeKind::Line(_) = s.kind {
        if s.fill.is_some() {
            return Err(ImagingError::invalid("a line has no fill: stroke it"));
        }
    }
    for c in s.fill.iter().chain(s.stroke.iter()) {
        check_color(c)?;
    }
    let outline = shape_path(&s.kind)?;
    let stroked = match s.stroke {
        Some(_) => {
            let o = outline.stroked(&s.line);
            o.check()?;
            Some(o)
        }
        None => None,
    };
    let mut target = p.base.clone();
    let mut marks: Vec<Rect> = Vec::new();
    let passes = [(s.fill, Some(&outline)), (s.stroke, stroked.as_ref())];
    for (k, (color, path)) in passes.into_iter().enumerate() {
        let (Some(color), Some(path)) = (color, path) else { continue };
        if k == 1 {
            // the stroke goes over the fill: its layer as the fill left it
            p.base = target.clone();
        }
        let cov = p.path_cov(path, s.antialias)?;
        let tiles: Vec<usize> = cov.keys().copied().collect();
        let paint = paint_pixel(p.fmt, s.mask, &color);
        let src = |_: usize, a: Rect| solid_of(a, p.fmt, &paint);
        for m in p.paint(&mut target, &cov, &tiles, true, &src, (PorterDuff::Over, s.blend, s.opacity))? {
            if !marks.contains(&m) {
                marks.push(m);
            }
        }
    }
    let first = Painter::new(doc, s.id, s.mask, threads)?;
    Ok(first.changed(&target).then_some((target, marks)))
}
