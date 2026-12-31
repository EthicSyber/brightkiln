//! Draws a chart on a surface; on a GPU canvas it is drawn on a surface first, so that both show the same pixels.

use super::plan::{plan, Anchor, Box4, Mark, Plan, Round, Texts, Words, P, RAISED, RAISED_BY};
use super::{Chart, Kind, Marker};
use crate::imaging::path::{coverage, Cap, Join, LineStyle, Path};
use crate::surface::{path_alpha, Color, Rect, Surface};
use crate::text::{FontSet, Layout, LayoutOptions, RichText};
use std::collections::HashMap;

/// The most points of a line that are drawn as one shape.
const PART: usize = 2000;

impl Chart {
    /// Draws the chart into `rect` (and inside the surface's clip rectangle), with `scale` pixels for each of its own: 1, or 2 on displays with
    /// twice the pixels. The chart takes the size that this leaves it, not its [own](Self::set_size).
    pub fn draw(&self, dst: &mut Surface, rect: Rect, scale: f64) {
        let Some((plan, scale)) = self.plan_for(rect, scale) else { return };
        let clip = dst.clip();
        let to = To { x: f64::from(rect.x), y: f64::from(rect.y), scale };
        dst.set_clip(Some(crate::ui::intersect(clip, rect)));
        let inside = dst.clip();
        for m in &plan.marks {
            match m {
                Mark::Within(r) => dst.set_clip(Some(crate::ui::intersect(inside, to.whole(r)))),
                Mark::Free => dst.set_clip(Some(inside)),
                m => to.draw(self, &plan, m, dst),
            }
        }
        dst.set_clip(Some(clip));
    }

    /// [`draw`](Self::draw) on a GPU canvas: the same pixels, sent to the GPU as one image. To show a chart in every frame, make a
    /// [`GpuImage`](crate::gpu::GpuImage) of [`to_surface`](Self::to_surface) once, or use the UI's chart widget, which does that.
    #[cfg(feature = "gpu")]
    pub fn draw_gpu(&self, dst: &mut crate::gpu::Canvas, rect: Rect, scale: f64) -> Result<(), crate::gpu::GpuError> {
        let (x, y) = (i64::from(rect.x), i64::from(rect.y));
        let edges = (0, 0, i64::from(dst.width()), i64::from(dst.height()));
        let Some(seen) = crate::surface::cut(rect, edges) else { return Ok(()) };
        let Some(mut s) = Surface::try_new(seen.w as u32, seen.h as u32) else { return Ok(()) };
        // both fit: what is seen is not empty, so the rectangle is not further away than it is large
        let at = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        self.draw(&mut s, Rect { x: at(x - i64::from(seen.x)), y: at(y - i64::from(seen.y)), ..rect }, scale);
        let image = crate::gpu::GpuImage::from_surface(dst.context(), &s)?;
        dst.blit(&image, seen.x, seen.y);
        Ok(())
    }

    fn plan_for(&self, rect: Rect, scale: f64) -> Option<(Plan, f64)> {
        if rect.w <= 0 || rect.h <= 0 || !(scale > 0.0 && scale.is_finite()) {
            return None;
        }
        let scale = scale.clamp(0.01, 100.0);
        // far more than any surface has; past this, numbers would lose their fractions
        let (w, h) = (f64::from(rect.w.min(1 << 20)) / scale, f64::from(rect.h.min(1 << 20)) / scale);
        Some((plan(self, w, h, self.fonts()), scale))
    }

    /// The cells of a heat map in the box `r` of a chart, as a picture of `w` by `h` pixels: the cell in the middle of each pixel, or the mean of
    /// those whose middles are in it.
    pub(super) fn cells(&self, plan: &Plan, i: usize, r: Box4, w: u32, h: u32) -> Option<Surface> {
        let Kind::Cells { values, rows, cols, extent } = &self.series[i].kind else { return None };
        if *rows == 0 || *cols == 0 {
            return None;
        }
        let e = extent.unwrap_or([-0.5, *cols as f64 - 0.5, -0.5, *rows as f64 - 0.5]);
        // for each pixel along x or y of the picture, the columns or rows it shows
        let shown = |down: bool, n: u32| -> Vec<(usize, usize)> {
            let axis = usize::from(down != plan.frame.flipped);
            let count = if axis == 0 { *cols } else { *rows };
            let (first, last) = (e[2 * axis], e[2 * axis + 1]);
            let (a, b) = if down { (r[1], r[3]) } else { (r[0], r[2]) };
            let cell = |t: f64| {
                let at = a + (b - a) * t / f64::from(n);
                let v = plan.frame.number(axis, [at, at]);
                (v * 0.5 - first * 0.5) / (last * 0.5 - first * 0.5) * count as f64
            };
            (0..n)
                .map(|k| {
                    let k = f64::from(k);
                    let (c0, c1) = (cell(k), cell(k + 1.0));
                    let (c0, c1) = (c0.min(c1), c0.max(c1));
                    let whole = |v: f64| v.clamp(0.0, count as f64) as usize;
                    if c1 - c0 <= 1.0 {
                        let c = whole(cell(k + 0.5)).min(count - 1);
                        (c, c + 1)
                    } else {
                        let from = whole((c0 - 0.5).ceil()).min(count - 1);
                        (from, whole((c1 - 0.5).ceil()).max(from + 1))
                    }
                })
                .collect()
        };
        let mut s = Surface::try_new(w, h)?;
        let (across, down) = (shown(false, w), shown(true, h));
        for (y, &v) in down.iter().enumerate() {
            for (x, &u) in across.iter().enumerate() {
                let (c, r) = if plan.frame.flipped { (v, u) } else { (u, v) };
                let color = if c.1 - c.0 == 1 && r.1 - r.0 == 1 {
                    plan.colors.of(values[r.0 * cols + c.0])
                } else {
                    let (mut sum, mut n) = (0.0, 0.0);
                    for row in r.0..r.1 {
                        for v in values[row * cols + c.0..row * cols + c.1].iter().filter(|v| !v.is_nan()) {
                            n += 1.0;
                            sum += (v - sum) / n; // the mean so far, which cannot overflow as a sum could
                        }
                    }
                    if n > 0.0 {
                        plan.colors.of(sum)
                    } else {
                        None
                    }
                };
                if let Some(c) = color {
                    s.set(x as i32, y as i32, c);
                }
            }
        }
        Some(s)
    }
}

/// From a chart's pixels to those of a surface.
struct To {
    x: f64,
    y: f64,
    scale: f64,
}

impl To {
    fn p(&self, p: P) -> P {
        [self.x + p[0] * self.scale, self.y + p[1] * self.scale]
    }

    /// The box on whole pixels, at least one wide and high.
    fn whole(&self, r: &Box4) -> Rect {
        let (a, b) = (self.p([r[0], r[1]]), self.p([r[2], r[3]]));
        let (x, y) = (a[0].round() as i32, a[1].round() as i32);
        let (x1, y1) = (b[0].round() as i32, b[1].round() as i32);
        Rect { x, y, w: x1.saturating_sub(x).max(1), h: y1.saturating_sub(y).max(1) }
    }

    fn draw(&self, chart: &Chart, plan: &Plan, m: &Mark, dst: &mut Surface) {
        match m {
            Mark::Box { r, color } => dst.rect(self.whole(r), *color),
            Mark::Bar { r, round, color } => {
                let r = self.whole(r);
                match rounded(r, *round, 4.0 * self.scale) {
                    Some(p) => dst.fill_path(&p, *color),
                    None => dst.rect(r, *color),
                }
            }
            Mark::Lines { runs, width, color, dashed } => self.lines(runs, *width, *color, *dashed, dst),
            Mark::Dots { shape, size, at, color, ring } => self.dots(*shape, *size, at, *color, *ring, dst),
            Mark::Words(w) => self.words(chart.fonts(), w, dst),
            Mark::Cells { r, series } => {
                let to = self.whole(r);
                if let Some(s) = chart.cells(plan, *series, *r, to.w as u32, to.h as u32) {
                    dst.blit(&s, to.x, to.y);
                }
            }
            Mark::Ramp { r } => {
                let r = self.whole(r);
                for row in 0..r.h {
                    let t = 1.0 - (f64::from(row) + 0.5) / f64::from(r.h);
                    dst.rect(Rect { y: r.y + row, h: 1, ..r }, plan.colors.at(t));
                }
            }
            Mark::Within(_) | Mark::Free => {}
        }
    }

    fn lines(&self, runs: &[Vec<P>], width: f64, color: Color, dashed: bool, dst: &mut Surface) {
        let style = LineStyle {
            cap: if dashed { Cap::Butt } else { Cap::Round },
            join: Join::Round,
            ..LineStyle::new(((width * self.scale) as f32).min(4096.0))
        };
        let mut path = Path::new();
        let mut put = |run: &[P], last: bool| {
            for (i, p) in run.iter().enumerate() {
                let [x, y] = self.p(*p).map(|v| v as f32);
                if i == 0 {
                    path.move_to(x, y);
                } else {
                    path.line_to(x, y);
                }
            }
            if path.len() > PART || last {
                dst.fill_path(&path.stroked(&style), color);
                path = Path::new();
            }
        };
        for run in runs {
            if dashed {
                dashes(run, 3.0 * width.max(1.0), 2.0 * width.max(1.0)).iter().for_each(|d| put(d, false));
                continue;
            }
            // parts that share a point, so that the line goes on
            let mut from = 0;
            while from == 0 || from + 1 < run.len() {
                put(&run[from..run.len().min(from + PART)], false);
                from += PART - 1;
            }
        }
        put(&[], true);
    }

    fn dots(&self, shape: Marker, size: f64, at: &[P], color: Color, ring: Color, dst: &mut Surface) {
        // Markers stand at quarters of pixels: there are only 16 different ones.
        type Stamp = Vec<(i32, i32, u8, u8)>;
        let mut stamps: HashMap<(i32, i32), Stamp> = HashMap::new();
        let half = size * 0.5 * self.scale;
        for p in at {
            let q = self.p(*p).map(|v| (v * 4.0).round());
            let (px, py) = ((q[0] * 0.25).floor(), (q[1] * 0.25).floor());
            let quarter = ((q[0] - px * 4.0) as i32, (q[1] - py * 4.0) as i32);
            let stamp = stamps.entry(quarter).or_insert_with(|| {
                let mid = [f64::from(quarter.0) * 0.25, f64::from(quarter.1) * 0.25];
                let reach = (half * 1.5 + self.scale).ceil() as i32 + 1;
                let r = Rect { x: -reach, y: -reach, w: 2 * reach, h: 2 * reach };
                let cover = |half: f64| coverage(&marker(shape, mid, half), r, true).ok();
                let (Some(inner), Some(outer)) = (cover(half), cover(half + self.scale)) else { return Vec::new() };
                let get = |c: &crate::imaging::Raster, x: i32, y: i32, color: Color| {
                    path_alpha(c.get_pixel(x as u32, y as u32).map_or(0.0, |v| v[0]), color)
                };
                (0..r.h)
                    .flat_map(|y| (0..r.w).map(move |x| (x, y)))
                    .map(|(x, y)| (x - reach, y - reach, get(&inner, x, y, color), get(&outer, x, y, ring)))
                    .filter(|s| s.2 > 0 || s.3 > 0)
                    .collect()
            });
            let (px, py) = (px as i32, py as i32);
            for &(x, y, a, b) in stamp.iter() {
                let (x, y) = (px.saturating_add(x), py.saturating_add(y));
                if b > 0 {
                    dst.set(x, y, Color::new(ring.r, ring.g, ring.b, b));
                }
                dst.set(x, y, Color::new(color.r, color.g, color.b, a));
            }
        }
    }

    fn words(&self, set: &FontSet, w: &Words, dst: &mut Surface) {
        let part = |text: &str, px: f64| -> Option<Layout> {
            (!text.is_empty()).then(|| {
                set.layout(&RichText::new(text, Texts::style(px * self.scale, w.bold, w.color)), &LayoutOptions::new())
            })
        };
        let parts = [part(&w.label.text, w.px), part(&w.label.raised, w.px * RAISED)];
        let wide = |l: &Option<Layout>| l.as_ref().map_or(0.0, |l| f64::from(l.size().0));
        let all = wide(&parts[0]) + wide(&parts[1]);
        let mut along = match w.anchor {
            Anchor::Start => 0.0,
            Anchor::Middle => -all * 0.5,
            Anchor::End => -all,
        };
        let at = self.p(w.at);
        for (i, l) in parts.iter().enumerate() {
            let Some(l) = l else { continue };
            let over = i as f64 * w.px * RAISED_BY * self.scale;
            if w.up {
                let place = |u: f64, v: f64| [at[0] - over + v, at[1] - along - u];
                dst.fill_path(&upright(set, l, place), w.color);
            } else {
                let top = at[1] - over - f64::from(l.first_baseline());
                l.draw(set, dst, (at[0] + along).round() as i32, top.round() as i32);
            }
            along += wide(&parts[i]);
        }
    }
}

/// The outlines of a line of text; `place` gives the pixel of a point so far along the baseline and so far below it.
fn upright(set: &FontSet, l: &Layout, place: impl Fn(f64, f64) -> P) -> Path {
    use crate::font::Segment::*;
    let mut path = Path::new();
    for g in l.glyphs() {
        let Some(face) = set.face(g.face_id) else { continue };
        let Ok(outline) = g.synthesis.outline(face, g.glyph) else { continue };
        let s = f64::from(g.size) / f64::from(face.units_per_em().max(1));
        let at = |p: [f32; 2]| place(f64::from(g.x) + f64::from(p[0]) * s, -f64::from(p[1]) * s).map(|v| v as f32);
        for seg in outline.segments() {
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
                Cubic(a, b, p) => {
                    let [x, y] = at(p);
                    path.cubic_to(at(a), at(b), x, y);
                }
                Close => path.close(),
            }
        }
    }
    path
}

/// The points of a marker with a middle and half a size.
pub(super) fn corners(shape: Marker, [x, y]: P, half: f64) -> Vec<P> {
    match shape {
        Marker::Circle => Vec::new(),
        Marker::Square => {
            let a = half * 0.88;
            vec![[x - a, y - a], [x + a, y - a], [x + a, y + a], [x - a, y + a]]
        }
        Marker::Triangle => {
            vec![[x, y - half * 1.15], [x + half * 1.1, y + half * 0.8], [x - half * 1.1, y + half * 0.8]]
        }
        Marker::Diamond => {
            let a = half * 1.2;
            vec![[x, y - a], [x + a, y], [x, y + a], [x - a, y]]
        }
    }
}

fn marker(shape: Marker, mid: P, half: f64) -> Path {
    let mut p = Path::new();
    if shape == Marker::Circle {
        let d = (2.0 * half) as f32;
        p.ellipse((mid[0] - half) as f32, (mid[1] - half) as f32, d, d);
    } else {
        p.add_polygon(&corners(shape, mid, half).iter().map(|p| p.map(|v| v as f32)).collect::<Vec<_>>());
    }
    p
}

/// A box with two of its corners rounded, if it is large enough for that.
fn rounded(r: Rect, round: Round, radius: f64) -> Option<Path> {
    let (across, along) = match round {
        Round::None => return None,
        Round::Top | Round::Bottom => (r.w, r.h),
        Round::Left | Round::Right => (r.h, r.w),
    };
    let radius = radius.min(f64::from(across) * 0.5).min(f64::from(along));
    if radius < 1.0 {
        return None;
    }
    let mut p = Path::new();
    for (i, c) in outline(
        [f64::from(r.x), f64::from(r.y), f64::from(r.x) + f64::from(r.w), f64::from(r.y) + f64::from(r.h)],
        round,
        radius,
    )
    .into_iter()
    .enumerate()
    {
        let [a, b, [x, y]] = c.map(|p| p.map(|v| v as f32));
        match i {
            0 => p.move_to(x, y),
            _ if a == b => p.line_to(x, y),
            _ => p.cubic_to(a, b, x, y),
        }
    }
    p.close();
    Some(p)
}

/// The outline of a box with two rounded corners: where each line or curve ends, with the points that pull a curve (the same twice for a line).
pub(super) fn outline([x0, y0, x1, y1]: Box4, round: Round, r: f64) -> Vec<[P; 3]> {
    // clockwise from the top left, and which corners are round
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let is = match round {
        Round::None => [false; 4],
        Round::Top => [true, true, false, false],
        Round::Right => [false, true, true, false],
        Round::Bottom => [false, false, true, true],
        Round::Left => [true, false, false, true],
    };
    let mut out = Vec::new();
    for (i, (&c, is)) in corners.iter().zip(is).enumerate() {
        if !is {
            out.push([c, c, c]);
            continue;
        }
        let toward = |p: P, by: f64| {
            let d = [p[0] - c[0], p[1] - c[1]];
            let len = d[0].abs() + d[1].abs(); // along an axis
            [c[0] + d[0] / len * by, c[1] + d[1] / len * by]
        };
        let (before, after) = (corners[(i + 3) % 4], corners[(i + 1) % 4]);
        let start = toward(before, r);
        out.push([start; 3]);
        // the usual way to make a quarter of a circle of a cubic curve
        out.push([toward(before, r * 0.4477), toward(after, r * 0.4477), toward(after, r)]);
    }
    out
}

/// A line cut into dashes.
fn dashes(run: &[P], on: f64, off: f64) -> Vec<Vec<P>> {
    let mut out = Vec::new();
    let mut now = vec![run[0]];
    let (mut drawn, mut left) = (true, on);
    for w in run.windows(2) {
        let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
        let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
        let mut at = 0.0;
        while len - at > left {
            at += left;
            let p = [w[0][0] + d[0] * at / len, w[0][1] + d[1] * at / len];
            if drawn {
                now.push(p);
                out.push(std::mem::take(&mut now));
            } else {
                now = vec![p];
            }
            drawn = !drawn;
            left = if drawn { on } else { off };
        }
        left -= len - at;
        if drawn {
            now.push(w[1]);
        }
    }
    if drawn && now.len() > 1 {
        out.push(now);
    }
    out
}
