//! The glyph text format and the stroke-to-outline geometry.

use super::{build_ttf, Contour, FontInfo, Glyph, Point};
use crate::sprite::sin_cos_deg;
use std::fmt;

/// One shape of a glyph in the text format, in font units (y up). See the [module docs](super) for each one.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A polyline stroke: open (`line`) or closed (`loop`).
    Line {
        /// The points.
        points: Vec<(f32, f32)>,
        /// Joins the last point to the first.
        closed: bool,
        /// Stroke width.
        width: f32,
    },
    /// An elliptical arc stroke; degrees, 0 right, 90 down, clockwise as seen; `sweep` may be negative.
    Arc {
        /// Centre x.
        cx: f32,
        /// Centre y.
        cy: f32,
        /// Radius across.
        rx: f32,
        /// Radius down.
        ry: f32,
        /// Start angle.
        start: f32,
        /// Angle swept.
        sweep: f32,
        /// Stroke width.
        width: f32,
    },
    /// A whole-ellipse stroke.
    Ring {
        /// Centre x.
        cx: f32,
        /// Centre y.
        cy: f32,
        /// Radius across.
        rx: f32,
        /// Radius down.
        ry: f32,
        /// Stroke width.
        width: f32,
    },
    /// A filled circle.
    Dot {
        /// Centre x.
        cx: f32,
        /// Centre y.
        cy: f32,
        /// Radius.
        r: f32,
    },
    /// A filled polygon.
    Fill {
        /// The polygon's corners.
        points: Vec<(f32, f32)>,
    },
}

/// One glyph of a [`FontSource`]: its character, advance width and shapes.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceGlyph {
    /// The character it draws.
    pub ch: char,
    /// How far the pen moves after it, in font units.
    pub advance: u16,
    /// The strokes and fills it is made of.
    pub shapes: Vec<Shape>,
}

/// A font in the glyph text format, parsed: names and metrics plus glyphs made of strokes.
///
/// ```
/// use brightkiln::fontgen::{FontSource, Shape};
///
/// let src = FontSource::parse("brightkiln font 1\nstroke 60\nglyph - 500\nline 50 250 450 250\n").unwrap();
/// assert_eq!(src.glyphs[0].ch, '-');
/// assert_eq!(src.glyphs[0].shapes[0], Shape::Line { points: vec![(50.0, 250.0), (450.0, 250.0)], closed: false, width: 60.0 });
/// // The bar becomes one rectangle, 60 units thick.
/// let outline = src.glyphs[0].shapes[0].outline().unwrap();
/// assert_eq!(outline.len(), 1);
/// assert_eq!(outline[0].points.iter().map(|p| p.y).max(), Some(280));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct FontSource {
    /// The font's names and metrics.
    pub info: FontInfo,
    /// Default stroke width.
    pub stroke: f32,
    /// The glyphs.
    pub glyphs: Vec<SourceGlyph>,
}

/// A line of glyph text that could not be read: its number (from 1) and what was wrong.
///
/// ```
/// let err = brightkiln::fontgen::FontSource::parse("brightkiln font 1\nglyph a 500\nring 1 2 3\n").unwrap_err();
/// assert_eq!(err.line, 3);
/// assert_eq!(err.to_string(), "line 3: ring takes 4 numbers");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontSourceError {
    /// 1-based line.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for FontSourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for FontSourceError {}

const HEADER: &str = "brightkiln font 1";
/// Coordinates, sizes and widths are limited to this magnitude (font units).
const LIMIT: f32 = 16384.0;

impl FontSource {
    /// Read glyph text (see the [module docs](super)). Fails with the first bad line.
    pub fn parse(text: &str) -> Result<FontSource, FontSourceError> {
        let mut lines = text.lines().enumerate().map(|(i, l)| (i + 1, l.trim()));
        let err = |line: usize, message: &str| FontSourceError { line, message: message.to_string() };
        match lines.next() {
            Some((_, l)) if l == HEADER => {}
            _ => return Err(err(1, "the first line must be \"brightkiln font 1\"")),
        }
        let mut src = FontSource { info: FontInfo::default(), stroke: 80.0, glyphs: Vec::new() };
        let mut width = src.stroke;
        for (n, line) in lines {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let rest = rest.trim();
            if key == "glyph" {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                if parts.len() != 2 {
                    return Err(err(n, "glyph takes a character and an advance width"));
                }
                let ch =
                    parse_char(parts[0]).ok_or_else(|| err(n, "glyph character must be one character or U+XXXX"))?;
                if ch as u32 > 0xFFFE {
                    return Err(err(n, "glyph character must be at most U+FFFE"));
                }
                if src.glyphs.iter().any(|g| g.ch == ch) {
                    return Err(err(n, "this character already has a glyph"));
                }
                let advance =
                    parts[1].parse::<u16>().map_err(|_| err(n, "advance must be a whole number 0 to 65535"))?;
                src.glyphs.push(SourceGlyph { ch, advance, shapes: Vec::new() });
                width = src.stroke;
                continue;
            }
            if src.glyphs.is_empty() {
                src.header_line(key, rest).map_err(|m| err(n, &m))?;
                width = src.stroke;
                continue;
            }
            let nums = numbers(rest).map_err(|m| err(n, &m))?;
            let pts = || nums.chunks(2).map(|c| (c[0], c[1])).collect::<Vec<_>>();
            let shape = match key {
                "width" => {
                    width = one_positive(&nums).ok_or_else(|| err(n, "width takes one positive number"))?;
                    continue;
                }
                "line" | "loop" | "fill" => {
                    let min = if key == "line" { 2 } else { 3 };
                    if !nums.len().is_multiple_of(2) || nums.len() < 2 * min {
                        return Err(err(n, &format!("{key} takes {min} or more x y pairs")));
                    }
                    match key {
                        "fill" => Shape::Fill { points: pts() },
                        _ => Shape::Line { points: pts(), closed: key == "loop", width },
                    }
                }
                "arc" => match nums[..] {
                    [cx, cy, rx, ry, start, sweep] => {
                        if rx < 0.0 || ry < 0.0 || sweep == 0.0 || sweep.abs() > 360.0 {
                            return Err(err(n, "arc radii must not be negative; sweep must be nonzero, at most 360"));
                        }
                        Shape::Arc { cx, cy, rx, ry, start, sweep, width }
                    }
                    _ => return Err(err(n, "arc takes 6 numbers")),
                },
                "ring" => match nums[..] {
                    [cx, cy, rx, ry] if rx >= 0.0 && ry >= 0.0 => Shape::Ring { cx, cy, rx, ry, width },
                    [_, _, _, _] => return Err(err(n, "ring radii must not be negative")),
                    _ => return Err(err(n, "ring takes 4 numbers")),
                },
                "dot" => match nums[..] {
                    [cx, cy, r] if r > 0.0 => Shape::Dot { cx, cy, r },
                    [_, _, _] => return Err(err(n, "dot radius must be positive")),
                    _ => return Err(err(n, "dot takes 3 numbers")),
                },
                _ => return Err(err(n, &format!("unknown shape \"{key}\""))),
            };
            shape.outline().map_err(|m| err(n, &m))?;
            src.glyphs.last_mut().expect("checked above").shapes.push(shape);
        }
        Ok(src)
    }

    fn header_line(&mut self, key: &str, rest: &str) -> Result<(), String> {
        let int = |lo: i32, hi: i32| -> Result<i32, String> {
            rest.parse::<i32>()
                .ok()
                .filter(|v| (lo..=hi).contains(v))
                .ok_or_else(|| format!("{key} must be a whole number {lo} to {hi}"))
        };
        let i = &mut self.info;
        match key {
            "family" => i.family = rest.to_string(),
            "units" => i.units_per_em = int(16, 16384)? as u16,
            "ascent" => i.ascent = int(1, 16384)? as i16,
            "descent" => i.descent = int(0, 16384)? as i16,
            "line_gap" => i.line_gap = int(0, 16384)? as i16,
            "cap_height" => i.cap_height = int(1, 16384)? as i16,
            "x_height" => i.x_height = int(1, 16384)? as i16,
            "copyright" => i.copyright = rest.to_string(),
            "license" => i.license = rest.to_string(),
            "stroke" => {
                self.stroke = one_positive(&numbers(rest)?).ok_or("stroke takes one positive number")?;
            }
            _ => return Err(format!("unknown header line \"{key}\" (shapes go after a glyph line)")),
        }
        Ok(())
    }

    /// Outline every glyph (strokes become contours).
    pub fn to_glyphs(&self) -> Result<Vec<Glyph>, String> {
        self.glyphs
            .iter()
            .map(|g| {
                let mut contours = Vec::new();
                for s in &g.shapes {
                    contours.extend(s.outline()?);
                }
                Ok(Glyph { ch: g.ch, advance: g.advance, contours })
            })
            .collect()
    }

    /// Build the TrueType file: [`to_glyphs`](Self::to_glyphs) then [`build_ttf`].
    pub fn to_ttf(&self) -> Result<Vec<u8>, String> {
        build_ttf(&self.info, &self.to_glyphs()?)
    }
}

fn parse_char(s: &str) -> Option<char> {
    let mut it = s.chars();
    match (it.next(), it.next()) {
        (Some(c), None) => Some(c),
        _ => {
            let hex = s.strip_prefix("U+")?;
            if hex.is_empty() || hex.len() > 6 {
                return None;
            }
            char::from_u32(u32::from_str_radix(hex, 16).ok()?)
        }
    }
}

fn numbers(s: &str) -> Result<Vec<f32>, String> {
    s.split_whitespace()
        .map(|t| match t.parse::<f32>() {
            Ok(v) if v.is_finite() && v.abs() <= LIMIT => Ok(v),
            _ => Err(format!("\"{t}\" is not a number from -16384 to 16384")),
        })
        .collect()
}

fn one_positive(nums: &[f32]) -> Option<f32> {
    match nums {
        [w] if *w > 0.0 => Some(*w),
        _ => None,
    }
}

type P = (f64, f64);

impl Shape {
    /// The shape's outline as TrueType contours: filled parts clockwise, holes anticlockwise. Fails if a point
    /// lands outside the 16-bit coordinate range.
    pub fn outline(&self) -> Result<Vec<Contour>, String> {
        let mut out: Vec<(Vec<(P, bool)>, bool)> = Vec::new(); // (points with on-curve flags, is a hole)
        let filled = |pts: Vec<P>| (pts.into_iter().map(|p| (p, true)).collect::<Vec<_>>(), false);
        match self {
            Shape::Line { points, closed, width } => {
                let h = *width as f64 / 2.0;
                let pts: Vec<P> = points.iter().map(|&(x, y)| (x as f64, y as f64)).collect();
                // Drop repeated points; they have no direction.
                let mut p: Vec<P> = Vec::with_capacity(pts.len());
                for q in pts {
                    if p.last() != Some(&q) {
                        p.push(q);
                    }
                }
                if *closed && p.len() > 1 && p.first() == p.last() {
                    p.pop();
                }
                let segs: Vec<(P, P)> = if *closed && p.len() > 2 {
                    (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).collect()
                } else {
                    p.windows(2).map(|w| (w[0], w[1])).collect()
                };
                for &(a, b) in &segs {
                    let n = normal(a, b, h);
                    out.push(filled(vec![add(a, n), add(b, n), sub(b, n), sub(a, n)]));
                }
                let joins = if *closed { segs.len() } else { segs.len().saturating_sub(1) };
                for i in 0..joins {
                    let (s1, s2) = (segs[i], segs[(i + 1) % segs.len()]);
                    if let Some(j) = join(s1, s2, h) {
                        out.push(filled(j));
                    }
                }
            }
            Shape::Arc { cx, cy, rx, ry, start, sweep, width } => {
                let (c, h) = ((*cx as f64, *cy as f64), *width as f64 / 2.0);
                let (rx, ry, a0, sw) = (*rx as f64, *ry as f64, *start as f64, *sweep as f64);
                let mut pts = arc_points(c, rx + h, ry + h, a0, sw);
                pts.extend(arc_points(c, (rx - h).max(0.0), (ry - h).max(0.0), a0 + sw, -sw));
                out.push((pts, false));
            }
            Shape::Ring { cx, cy, rx, ry, width } => {
                let (c, h) = ((*cx as f64, *cy as f64), *width as f64 / 2.0);
                let (rx, ry) = (*rx as f64, *ry as f64);
                out.push((ellipse(c, rx + h, ry + h), false));
                if rx - h > 0.5 && ry - h > 0.5 {
                    out.push((ellipse(c, rx - h, ry - h), true));
                }
            }
            Shape::Dot { cx, cy, r } => {
                let r = *r as f64;
                out.push((ellipse((*cx as f64, *cy as f64), r, r), false));
            }
            Shape::Fill { points } => {
                out.push(filled(points.iter().map(|&(x, y)| (x as f64, y as f64)).collect()));
            }
        }
        let mut contours = Vec::with_capacity(out.len());
        for (pts, hole) in out {
            let mut c = Contour { points: Vec::with_capacity(pts.len()) };
            for ((x, y), on) in pts {
                let (x, y) = (x.round(), y.round());
                if !(-32768.0..=32767.0).contains(&x) || !(-32768.0..=32767.0).contains(&y) {
                    return Err("a point lands outside the font's coordinate range".to_string());
                }
                c.points.push(Point { x: x as i16, y: y as i16, on_curve: on });
            }
            let area = signed_area(&c);
            if area == 0 {
                continue; // degenerate after rounding: draws nothing
            }
            // Positive area is anticlockwise (y up): right for holes, reversed for filled parts.
            if (area > 0) != hole {
                c.points.reverse();
            }
            contours.push(c);
        }
        Ok(contours)
    }
}

fn add(a: P, b: P) -> P {
    (a.0 + b.0, a.1 + b.1)
}

fn sub(a: P, b: P) -> P {
    (a.0 - b.0, a.1 - b.1)
}

/// The left normal of a to b, `h` long (y up).
fn normal(a: P, b: P, h: f64) -> P {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = (dx * dx + dy * dy).sqrt();
    (-dy / len * h, dx / len * h)
}

/// The wedge filling the outside of the corner between two segments sharing an end: mitred, or bevelled when the
/// mitre would reach past twice the half-width.
fn join(s1: (P, P), s2: (P, P), h: f64) -> Option<Vec<P>> {
    let v = s1.1;
    let (d1, d2) = (sub(s1.1, s1.0), sub(s2.1, s2.0));
    let cross = d1.0 * d2.1 - d1.1 * d2.0;
    if cross == 0.0 {
        return None; // straight on (or doubling back, where the butt ends already meet)
    }
    let (mut o1, mut o2) = (normal(s1.0, s1.1, h), normal(s2.0, s2.1, h));
    if cross > 0.0 {
        // Turning left: the outside is on the right.
        o1 = (-o1.0, -o1.1);
        o2 = (-o2.0, -o2.1);
    }
    let u = ((o1.0 + o2.0) / 2.0, (o1.1 + o2.1) / 2.0);
    let u2 = u.0 * u.0 + u.1 * u.1;
    if u2 >= h * h / 4.0 {
        let k = h * h / u2;
        Some(vec![v, add(v, o1), add(v, (u.0 * k, u.1 * k)), add(v, o2)])
    } else {
        Some(vec![v, add(v, o1), add(v, o2)])
    }
}

fn at(c: P, rx: f64, ry: f64, deg: f64, scale: f64) -> P {
    let (s, co) = sin_cos_deg(deg);
    (c.0 + rx * co * scale, c.1 - ry * s * scale)
}

/// An elliptical arc as quadratic pieces of at most 45 degrees: on, off, on, off, ..., on.
fn arc_points(c: P, rx: f64, ry: f64, start: f64, sweep: f64) -> Vec<(P, bool)> {
    let n = (sweep.abs() / 45.0).ceil().max(1.0) as usize;
    let step = sweep / n as f64;
    let (_, half_cos) = sin_cos_deg(step / 2.0);
    let mut pts = vec![(at(c, rx, ry, start, 1.0), true)];
    for i in 0..n {
        let a0 = start + step * i as f64;
        pts.push((at(c, rx, ry, a0 + step / 2.0, 1.0 / half_cos), false));
        pts.push((at(c, rx, ry, a0 + step, 1.0), true));
    }
    pts
}

/// A whole ellipse: 8 quadratic pieces, closed (the last point is not repeated).
fn ellipse(c: P, rx: f64, ry: f64) -> Vec<(P, bool)> {
    let mut pts = arc_points(c, rx, ry, 0.0, 360.0);
    pts.pop();
    pts
}

/// Twice the signed area of the control polygon (positive = anticlockwise, y up).
fn signed_area(c: &Contour) -> i64 {
    let p = &c.points;
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            a.x as i64 * b.y as i64 - b.x as i64 * a.y as i64
        })
        .sum()
}
