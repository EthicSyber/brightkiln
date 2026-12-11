//! Glyph bitmaps for both kinds of text ([`Font`](super::Font) and [`Layout`](super::Layout)): outlines
//! filled by `imaging::path`'s coverage rasterizer at a quarter-pixel offset, a cache of them by face, and the
//! software drawing of laid-out text and its decorations.

use super::layout::{DecorationKind, DecorationRect, Layout, PositionedGlyph};
use super::set::{FontSet, Synthesis};
use super::style::{DecorationStyle, Rgba};
use crate::font::{GlyphId, Outline};
use crate::imaging::path::{self, Path};
use crate::surface::{Color, Surface};
use crate::Rect;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

/// One rasterized glyph: its bitmap's size and placement relative to its pen position's whole pixel and the
/// baseline, and its coverage (0-255, row-major, `width * height`).
#[derive(Debug)]
pub(crate) struct Glyph {
    pub width: usize,
    pub height: usize,
    /// Pixels from the pen's whole pixel to the bitmap's left edge.
    pub left: i32,
    /// Pixels from the baseline up to the bitmap's top edge.
    pub top: i32,
    pub coverage: Vec<u8>,
}

impl Glyph {
    pub(crate) fn empty() -> Glyph {
        Glyph { width: 0, height: 0, left: 0, top: 0, coverage: Vec::new() }
    }
}

/// The largest font size glyphs are cached at; larger ones are drawn uncached, clipped to what they are drawn on.
pub(crate) const MAX_CACHED_PX: f32 = 512.0;

/// Fills an outline at `scale` pixels per unit, its pen `quarter / 4` pixel right of a whole pixel, on a baseline at
/// y = 0: only a few ems (`px`) around the pen (a damaged font's points may lie far away), and only inside `clip`
/// (relative to the pen's whole pixel and the baseline) when given.
pub(crate) fn rasterize(outline: Option<Outline>, scale: f32, px: f32, quarter: u8, clip: Option<Rect>) -> Glyph {
    let Some(outline) = outline else { return Glyph::empty() };
    let (s, dx) = (scale, quarter as f32 * 0.25);
    let at = |p: [f32; 2]| [p[0] * s + dx, -p[1] * s];
    let mut path = Path::new();
    for seg in outline.segments() {
        use crate::font::Segment::*;
        match *seg {
            Move(p) => {
                let [x, y] = at(p);
                path.move_to(x, y);
            }
            Line(p) => {
                let [x, y] = at(p);
                path.line_to(x, y);
            }
            Quad(c, p) => {
                let ([cx, cy], [x, y]) = (at(c), at(p));
                path.quad_to(cx, cy, x, y);
            }
            Cubic(c1, c2, p) => {
                let [x, y] = at(p);
                path.cubic_to(at(c1), at(c2), x, y);
            }
            Close => path.close(),
        }
    }
    let Some(b) = path.bounds() else { return Glyph::empty() };
    let reach = (px.ceil() as i32).saturating_mul(4);
    let (mut x0, mut y0) = (b.x.max(-reach), b.y.max(-reach));
    let (mut x1, mut y1) = (b.x.saturating_add(b.w).min(reach), b.y.saturating_add(b.h).min(reach));
    if let Some(c) = clip {
        (x0, y0) = (x0.max(c.x), y0.max(c.y));
        (x1, y1) = (x1.min(c.x.saturating_add(c.w)), y1.min(c.y.saturating_add(c.h)));
    }
    if x1 <= x0 || y1 <= y0 {
        return Glyph::empty();
    }
    let rect = Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
    let (w, h) = (rect.w as usize, rect.h as usize);
    let mut coverage = vec![0u8; w * h];
    let drawn = path::rows(&path, rect, true, |y, c| {
        for (d, v) in coverage[y * w..(y + 1) * w].iter_mut().zip(c) {
            *d = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        Ok(())
    });
    if drawn.is_err() {
        return Glyph::empty();
    }
    Glyph { width: w, height: h, left: rect.x, top: -rect.y, coverage }
}

/// When the cached bitmaps pass this many bytes, the cache starts over.
const CACHE_BYTES: usize = 16 << 20;

/// A face's uid, a glyph, a pixel size's bits, a quarter-pixel offset and the synthesis key.
pub(crate) type CacheKey = (u64, u16, u32, u8, (u32, bool));

/// A [`FontSet`]'s glyph bitmaps, shared by its clones.
#[derive(Default)]
pub(crate) struct GlyphCache {
    map: HashMap<CacheKey, Arc<Glyph>>,
    bytes: usize,
}

impl std::fmt::Debug for GlyphCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GlyphCache({} glyphs, {} bytes)", self.map.len(), self.bytes)
    }
}

/// Where a glyph of a layout is drawn: its pen's whole pixel and quarter, and its baseline's pixel.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pen {
    pub x: i64,
    pub quarter: u8,
    pub baseline: i64,
}

impl Pen {
    /// A pen at (x, baseline): x to the nearest quarter pixel, the baseline to the nearest whole pixel.
    pub(crate) fn at(x: f32, baseline: f32) -> Pen {
        let quarters = (f64::from(x) * 4.0).round() as i64;
        Pen {
            x: quarters.div_euclid(4),
            quarter: quarters.rem_euclid(4) as u8,
            baseline: f64::from(baseline).round() as i64,
        }
    }
}

/// Where a glyph of a [`Layout`] is drawn, rounded as brightkiln's renderers round it
/// ([`PositionedGlyph::pen_at`]): the pen's x to the nearest quarter pixel (`x` the whole pixel, `quarter` the
/// quarters past it, 0 to 3) and the baseline to the nearest whole pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphPen {
    /// The pen's whole pixel: its x rounded to the nearest quarter pixel, less `quarter / 4`.
    pub x: i64,
    /// The quarter pixels past `x` (0 to 3): the bitmap to draw ([`FontSet::glyph_bitmap`]).
    pub quarter: u8,
    /// The baseline's pixel row.
    pub baseline: i64,
}

impl PositionedGlyph {
    /// The glyph's pen with the layout's top-left corner at (x, y), as [`Layout::draw`] rounds it: draw its
    /// [`FontSet::glyph_bitmap`] at (`pen.x + left`, `pen.baseline - top`).
    pub fn pen_at(&self, x: f32, y: f32) -> GlyphPen {
        let p = Pen::at(x + self.x, y + self.baseline);
        GlyphPen { x: p.x, quarter: p.quarter, baseline: p.baseline }
    }
}

/// A glyph's coverage, as [`Layout::draw`] draws it ([`FontSet::glyph_bitmap`]): `width` x `height` bytes, 0 to
/// 255, row by row, placed `left` pixels right of the pen's whole pixel and `top` pixels above the baseline.
/// Blending the glyph's colour, its alpha times the coverage (`(a·c + 128 + ((a·c + 128) >> 8)) >> 8`), draws the
/// same pixels. Shared with the set's cache: cloning it copies no pixels.
#[derive(Clone, Debug)]
pub struct GlyphBitmap(Arc<Glyph>);

impl GlyphBitmap {
    /// Its width in pixels.
    pub fn width(&self) -> usize {
        self.0.width
    }

    /// Its height in pixels.
    pub fn height(&self) -> usize {
        self.0.height
    }

    /// Pixels from the pen's whole pixel to its left edge.
    pub fn left(&self) -> i32 {
        self.0.left
    }

    /// Pixels from the baseline up to its top edge.
    pub fn top(&self) -> i32 {
        self.0.top
    }

    /// Its coverage, `width * height` bytes.
    pub fn coverage(&self) -> &[u8] {
        &self.0.coverage
    }
}

impl FontSet {
    /// The bitmap of a glyph of a layout this set laid out, at a pen's quarter ([`PositionedGlyph::pen_at`]):
    /// from the set's cache of glyph bitmaps (rasterized and cached first if missing). Glyphs above 512 px are not
    /// cached, and their bitmaps hold only what lies within 4096 pixels of the pen. A glyph of a face the set lacks
    /// is empty.
    ///
    /// ```
    /// use brightkiln::text::{FontSet, LayoutOptions, RichText, Style};
    ///
    /// let set = FontSet::new();
    /// let layout = set.layout(&RichText::new("Hi", Style::new().size_px(20.0)), &LayoutOptions::new());
    /// let g = &layout.glyphs()[0];
    /// let pen = g.pen_at(2.0, 2.0);
    /// let b = set.glyph_bitmap(g, pen.quarter);
    /// assert_eq!(b.coverage().len(), b.width() * b.height());
    /// assert!(b.top() > 0); // 'H' stands on the baseline
    /// ```
    pub fn glyph_bitmap(&self, glyph: &PositionedGlyph, quarter: u8) -> GlyphBitmap {
        let reach = if glyph.size > MAX_CACHED_PX { 4096 } else { i32::MAX / 4 };
        let clip = Rect { x: -reach, y: -reach, w: 2 * reach, h: 2 * reach };
        GlyphBitmap(self.glyph_bitmap_at(glyph.face_id, glyph.glyph, glyph.size, quarter.min(3), glyph.synthesis, clip))
    }
}

impl FontSet {
    /// The bitmap of a glyph of one of the set's faces at a size and quarter, with a synthesis: from the set's
    /// cache, rasterized and cached first if missing, unless its outline lies wholly outside `clip` (relative to
    /// the pen's whole pixel and the baseline; then an empty bitmap). Sizes above [`MAX_CACHED_PX`] are rasterized
    /// each time, inside `clip`.
    pub(crate) fn glyph_bitmap_at(
        &self,
        face_id: super::FaceId,
        glyph: GlyphId,
        size: f32,
        quarter: u8,
        synthesis: Synthesis,
        clip: Rect,
    ) -> Arc<Glyph> {
        let Some(face) = self.face(face_id) else { return Arc::new(Glyph::empty()) };
        let scale = size / f32::from(face.units_per_em().max(1));
        let draw = |clip: Option<Rect>| rasterize(synthesis.outline(face, glyph).ok(), scale, size, quarter, clip);
        if size.is_nan() || size > MAX_CACHED_PX {
            return Arc::new(draw(Some(clip)));
        }
        let key: CacheKey = (self.face_uid(face_id), glyph.0, size.to_bits(), quarter, synthesis.key());
        let mut cache = self.glyph_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(g) = cache.map.get(&key) {
            return g.clone();
        }
        // A glyph that cannot reach the clip is not rasterized (nor cached): only the outline's points are read.
        let outline = synthesis.outline(face, glyph).ok();
        if let Some(b) = outline.as_ref().and_then(|o| o.control_bounds()) {
            let dx = f32::from(quarter) * 0.25;
            let (x0, x1, y0, y1) = (b[0] * scale + dx, b[2] * scale + dx, -b[3] * scale, -b[1] * scale);
            let (cx0, cy0) = (clip.x as f32 - 1.0, clip.y as f32 - 1.0);
            let (cx1, cy1) = (cx0 + clip.w as f32 + 2.0, cy0 + clip.h as f32 + 2.0);
            if x1 < cx0 || x0 > cx1 || y1 < cy0 || y0 > cy1 {
                return Arc::new(Glyph::empty());
            }
        }
        let g = Arc::new(rasterize(outline, scale, size, quarter, None));
        if cache.bytes + g.coverage.len() > CACHE_BYTES {
            cache.map.clear();
            cache.bytes = 0;
        }
        cache.bytes += g.coverage.len();
        cache.map.insert(key, g.clone());
        g
    }
}

/// A colour of 0-1 floats as 8-bit channels.
pub(crate) fn to_color(c: Rgba) -> Color {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::new(b(c[0]), b(c[1]), b(c[2]), b(c[3]))
}

/// Blends coverage (0-255, row-major, `w` wide) in a colour onto a surface, its top-left pixel at (x, y).
pub(crate) fn blend_coverage(dst: &mut Surface, coverage: &[u8], w: usize, x: i64, y: i64, color: Color) {
    if w == 0 {
        return;
    }
    for (row, line) in coverage.chunks_exact(w).enumerate() {
        let py = y + row as i64;
        if py < 0 || py >= i64::from(dst.height()) {
            continue;
        }
        for (col, &cov) in line.iter().enumerate() {
            if cov > 0 {
                let a = crate::sprite::mul255(u32::from(cov), u32::from(color.a)) as u8;
                let px = x + col as i64;
                if let (Ok(px), Ok(py)) = (i32::try_from(px), i32::try_from(py)) {
                    dst.set(px, py, Color::new(color.r, color.g, color.b, a));
                }
            }
        }
    }
}

/// A decoration line as drawn: whole-pixel rectangles (solid, double and dashed strokes), or a path to fill with
/// antialiasing (dotted and wavy), in the pixels of what it is drawn on.
pub(crate) enum DecorationShape {
    Rects(Vec<Rect>),
    Path(Path),
}

/// The shape of a decoration line drawn with the layout's top-left corner at (x, y) on something `width` pixels
/// wide: a stroke of thickness t (at least a pixel, rounded to whole pixels where its edges are snapped), and the
/// styles around it as the module's "Lines" says. Only the part over x from 0 to `width` is built (dots, dashes
/// and waves keep their phase from the line's start).
pub(crate) fn decoration_shape(d: &DecorationRect, x: f32, y: f32, width: f32) -> Option<DecorationShape> {
    let (x0, x1) = (x + d.x0, x + d.x1);
    let top = y + d.top;
    if !top.is_finite() || !x0.is_finite() || !x1.is_finite() || x1 <= x0 || d.thickness.is_nan() || d.thickness >= 1e6
    {
        return None;
    }
    // The part that can show: what lies over the surface, with a stroke's room on each side.
    let room = 6.0 * d.thickness.max(1.0) + 2.0;
    let (vis0, vis1) = (x0.max(-room), x1.min(width.max(0.0) + room));
    if vis1 <= vis0 {
        return None;
    }
    match d.style {
        DecorationStyle::Solid | DecorationStyle::Double | DecorationStyle::Dashed => {
            let t = d.thickness.round().max(1.0);
            let (left, right) = (x0.round() as i64, x1.round() as i64);
            let (vis_left, vis_right) = (vis0.floor() as i64, vis1.ceil() as i64);
            let top = top.round() as i64;
            let ti = t as i64;
            let tops: Vec<i64> = match (d.style, d.kind) {
                (DecorationStyle::Double, DecorationKind::Underline) => vec![top, top + 2 * ti],
                (DecorationStyle::Double, DecorationKind::Overline) => vec![top - 2 * ti, top],
                (DecorationStyle::Double, DecorationKind::LineThrough) => vec![top - ti, top + ti],
                _ => vec![top],
            };
            let mut rects = Vec::new();
            let mut push = |a: i64, b: i64, ty: i64| {
                let clamp = |v: i64| v.clamp(i64::from(i32::MIN / 2), i64::from(i32::MAX / 2)) as i32;
                if b > a {
                    rects.push(Rect { x: clamp(a), y: clamp(ty), w: clamp(b - a), h: ti.min(1 << 20) as i32 });
                }
            };
            for ty in tops {
                if d.style == DecorationStyle::Dashed {
                    let (dash, gap) = (3 * ti, 2 * ti);
                    // From the first dash that can show, in the dashes' phase from the line's start.
                    let skip = (vis_left - left).max(0) / (dash + gap);
                    let mut a = left + skip * (dash + gap);
                    while a < right.min(vis_right) {
                        push(a, (a + dash).min(right), ty);
                        a += dash + gap;
                    }
                } else {
                    push(left.max(vis_left), right.min(vis_right), ty);
                }
            }
            Some(DecorationShape::Rects(rects))
        }
        DecorationStyle::Dotted => {
            let t = d.thickness.max(1.0);
            let mut p = Path::new();
            let cy = top + t * 0.5;
            // Whole dots only, one at least, from the first that can show.
            let first = ((vis0 - x0) / (2.0 * t)).floor().max(0.0);
            let mut cx = x0 + t * 0.5 + first * 2.0 * t;
            let mut n = 0u32;
            while (n == 0 && first == 0.0) || (cx + t * 0.5 <= x1 + 0.01 && cx - t * 0.5 < vis1) {
                p.ellipse(cx - t * 0.5, cy - t * 0.5, t, t);
                cx += 2.0 * t;
                n += 1;
            }
            Some(DecorationShape::Path(p))
        }
        DecorationStyle::Wavy => {
            // A sine wave of period 6t and height 3t (peak to peak) through the stroke's centre, t thick.
            let t = d.thickness.max(1.0);
            let (period, amp) = (6.0 * t, 1.5 * t);
            let cy = top + t * 0.5;
            let steps = (((vis1 - vis0) / period * 16.0).ceil() as usize).clamp(1, 1 << 16);
            let wave = |i: usize| {
                let x = vis0 + (vis1 - vis0) * i as f32 / steps as f32;
                let phase = (x - x0) / period * std::f32::consts::TAU;
                [x, cy - amp * phase.sin()]
            };
            let mut pts: Vec<[f32; 2]> = (0..=steps)
                .map(|i| {
                    let [x, y] = wave(i);
                    [x, y - t * 0.5]
                })
                .collect();
            pts.extend((0..=steps).rev().map(|i| {
                let [x, y] = wave(i);
                [x, y + t * 0.5]
            }));
            Some(DecorationShape::Path(Path::polygon(&pts)))
        }
    }
}

/// A path's antialiased coverage inside a `w` x `h` area at the origin: the rectangle it covers and its coverage
/// (0-255, row-major), `None` when it covers none of it.
pub(crate) fn path_coverage(p: &Path, w: u32, h: u32) -> Option<(Rect, Vec<u8>)> {
    let b = p.bounds()?;
    let (x0, y0) = (b.x.max(0), b.y.max(0));
    let x1 = b.x.saturating_add(b.w).min(i32::try_from(w).unwrap_or(i32::MAX));
    let y1 = b.y.saturating_add(b.h).min(i32::try_from(h).unwrap_or(i32::MAX));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let rect = Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
    let rw = rect.w as usize;
    let mut cov = vec![0u8; rw * rect.h as usize];
    path::rows(p, rect, true, |y, c| {
        for (d, v) in cov[y * rw..(y + 1) * rw].iter_mut().zip(c) {
            *d = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        Ok(())
    })
    .ok()?;
    Some((rect, cov))
}

/// Draws a decoration shape onto a surface.
fn draw_decoration(dst: &mut Surface, shape: DecorationShape, color: Color) {
    match shape {
        DecorationShape::Rects(rects) => {
            for r in rects {
                dst.rect(r, color);
            }
        }
        DecorationShape::Path(p) => {
            if let Some((rect, cov)) = path_coverage(&p, dst.width(), dst.height()) {
                blend_coverage(dst, &cov, rect.w as usize, i64::from(rect.x), i64::from(rect.y), color);
            }
        }
    }
}

impl Layout {
    /// Draws the layout onto a surface with its top-left corner at (x, y), with the set that laid it out:
    /// underlines and overlines, then the glyphs (each pen to the nearest quarter pixel, each baseline to the
    /// nearest whole pixel, glyphs cached by the set), then line-throughs, alpha-blended in their colours.
    ///
    /// ```
    /// use brightkiln::text::{FontSet, LayoutOptions, RichText, Style};
    /// use brightkiln::{Color, Surface};
    ///
    /// let set = FontSet::new();
    /// let layout = set.layout(&RichText::new("Hi", Style::new().size_px(20.0)), &LayoutOptions::new());
    /// let mut s = Surface::new(40, 30);
    /// s.fill(Color::new(255, 255, 255, 255));
    /// layout.draw(&set, &mut s, 2, 2);
    /// assert!((0..40).any(|x| s.get(x, 12).is_some_and(|c| c.r < 128))); // the 'H' crosses row 12
    /// ```
    pub fn draw(&self, set: &FontSet, dst: &mut Surface, x: i32, y: i32) {
        self.draw_lines(set, dst, x, y, 0..self.lines().len(), None);
    }

    /// Draws `lines` of the layout onto a surface as [`draw`](Self::draw) does, painted as `paint` says (the UI's
    /// colour override, which needs no reshaping).
    pub(crate) fn draw_lines(
        &self,
        set: &FontSet,
        dst: &mut Surface,
        x: i32,
        y: i32,
        lines: Range<usize>,
        paint: Option<Color>,
    ) {
        let size = (dst.width(), dst.height());
        self.draw_items(set, x, y, lines, paint, size, |item| match item {
            DrawItem::Glyph { bitmap, x, y, color, .. } => {
                blend_coverage(dst, &bitmap.coverage, bitmap.width, x, y, color)
            }
            DrawItem::Decoration(shape, color) => draw_decoration(dst, shape, color),
        });
    }

    /// What drawing `lines` of the layout with its top-left corner at (x, y) onto a `w` x `h` target takes, in
    /// order: underlines and overlines, glyphs, line-throughs. Both renderers draw through this. Glyphs that cannot
    /// reach the target are skipped before they are looked up (a long line is searched for its first visible
    /// glyph, not walked).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_items(
        &self,
        set: &FontSet,
        x: i32,
        y: i32,
        lines: Range<usize>,
        paint: Option<Color>,
        (w, h): (u32, u32),
        mut f: impl FnMut(DrawItem<'_>),
    ) {
        let lines = lines.start.min(self.lines().len())..lines.end.min(self.lines().len());
        let (ox, oy) = (x as f32, y as f32);
        let (wi, hi) = (i64::from(w), i64::from(h));
        let decorations = |under: bool, f: &mut dyn FnMut(DrawItem<'_>)| {
            for d in self.decorations().iter().filter(|d| lines.contains(&d.line)) {
                if (d.kind == DecorationKind::LineThrough) != under {
                    if let Some(shape) = decoration_shape(d, ox, oy, w as f32) {
                        f(DrawItem::Decoration(shape, painted(d.color, paint)));
                    }
                }
            }
        };
        decorations(true, &mut f);
        let glyphs = self.glyphs();
        for li in lines.clone() {
            let line = &self.lines()[li];
            let a = glyphs.partition_point(|g| g.line < li);
            let b = a + glyphs[a..].partition_point(|g| g.line <= li);
            let reach = self.line_glyph_reach(line) + 2.0;
            // The line's box, with room for the tallest glyph, is above or below the target: nothing of it shows.
            if oy + line.top + line.height + reach < 0.0 || oy + line.top - reach > h as f32 {
                continue;
            }
            // Glyph pens go right along a line (up to kerning offsets, well inside the reach).
            let first = a + glyphs[a..b].partition_point(|g| ox + g.x + 1.25 * reach < 0.0);
            for g in &glyphs[first..b] {
                let gx = ox + g.x;
                if gx - 1.25 * reach > w as f32 {
                    break;
                }
                let r = 4.0 * g.size + 2.0;
                if gx + r < 0.0 {
                    continue;
                }
                let pen = Pen::at(gx, oy + g.baseline);
                let clip = surface_clip(pen, wi, hi);
                let bitmap = set.glyph_bitmap_at(g.face_id, g.glyph, g.size, pen.quarter, g.synthesis, clip);
                if bitmap.width == 0 || bitmap.height == 0 {
                    continue;
                }
                let (bx, by) = (pen.x + i64::from(bitmap.left), pen.baseline - i64::from(bitmap.top));
                f(DrawItem::Glyph { glyph: g, pen, bitmap, x: bx, y: by, color: painted(g.color, paint) });
            }
        }
        decorations(false, &mut f);
    }
}

/// One thing [`Layout::draw_items`] draws: a glyph's bitmap at its top-left pixel, or a decoration's shape, each
/// in its colour.
#[cfg_attr(not(feature = "gpu"), allow(dead_code))] // the GPU renderer reads the glyph and pen
pub(crate) enum DrawItem<'a> {
    Glyph { glyph: &'a super::layout::PositionedGlyph, pen: Pen, bitmap: Arc<Glyph>, x: i64, y: i64, color: Color },
    Decoration(DecorationShape, Color),
}

/// The colour the UI sets on the root of the layouts it makes: text and decorations still in it take the draw
/// command's colour; any other colour (a span's own) keeps its own, its alpha scaled by the command's (so fades and
/// dimmed states reach it too). Fully transparent, so a layout drawn without a paint shows none of it.
pub(crate) const INHERIT: Rgba = [0.25, 0.5, 0.75, 0.0];

/// A colour as painted: `c` itself without a paint; with one, as [`INHERIT`] says.
pub(crate) fn painted(c: Rgba, paint: Option<Color>) -> Color {
    match paint {
        None => to_color(c),
        Some(p) if c == INHERIT => p,
        Some(p) => {
            let mut o = to_color(c);
            o.a = crate::sprite::mul255(u32::from(o.a), u32::from(p.a)) as u8;
            o
        }
    }
}

/// The part of a `w` x `h` surface, relative to a pen's whole pixel and baseline (for glyphs drawn uncached).
pub(crate) fn surface_clip(pen: Pen, w: i64, h: i64) -> Rect {
    let c = |v: i64| v.clamp(i64::from(i32::MIN / 2), i64::from(i32::MAX / 2)) as i32;
    Rect { x: c(-pen.x), y: c(-pen.baseline), w: c(w), h: c(h) }
}
