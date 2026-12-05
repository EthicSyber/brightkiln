//! `glyf` and `loca`: TrueType outlines (see the module's "Outlines" for the rules).

use super::read::Bytes;
use super::{FontError, FontErrorKind, GlyphId, Segment};

pub(super) struct Source<'a> {
    pub glyf: Bytes<'a>,
    pub loca: Bytes<'a>,
    pub long: bool,
    pub glyphs: u16,
    /// `hmtx` and its count of long metrics.
    pub hmtx: Bytes<'a>,
    pub long_metrics: u16,
}

impl Source<'_> {
    fn lsb(&self, g: u16) -> i32 {
        let (g, long) = (g as usize, self.long_metrics as usize);
        if self.hmtx.len() < long * 4 {
            // Cut short (only in faces read for text layers): no side bearings, as FreeType's readers find none.
            return 0;
        }
        let at = if g < long { g * 4 + 2 } else { long * 4 + (g - long) * 2 };
        self.hmtx.i16(at).unwrap_or(0) as i32
    }
}

const MAX_POINTS: usize = 65_535;
const MAX_CONTOURS: usize = 65_535;
const MAX_DEPTH: u32 = 32;
const MAX_VISITS: u32 = 65_535;

// Simple glyph flags.
const ON_CURVE: u8 = 0x01;
const X_SHORT: u8 = 0x02;
const Y_SHORT: u8 = 0x04;
const REPEAT: u8 = 0x08;
const X_SAME_OR_POSITIVE: u8 = 0x10;
const Y_SAME_OR_POSITIVE: u8 = 0x20;

// Component flags.
const ARGS_ARE_WORDS: u16 = 0x0001;
const ARGS_ARE_XY: u16 = 0x0002;
const HAVE_SCALE: u16 = 0x0008;
const MORE_COMPONENTS: u16 = 0x0020;
const HAVE_XY_SCALE: u16 = 0x0040;
const HAVE_TWO_BY_TWO: u16 = 0x0080;
const USE_MY_METRICS: u16 = 0x0200;
const SCALED_OFFSET: u16 = 0x0800;
const UNSCALED_OFFSET: u16 = 0x1000;

#[derive(Default)]
struct Points {
    xy: Vec<[i32; 2]>,
    on: Vec<bool>,
    ends: Vec<usize>,
    visits: u32,
    /// FreeType's first phantom point's x: the glyph header's x_min less the glyph's left side bearing.
    pp1: i32,
}

fn damaged(what: &str) -> FontError {
    FontError::damaged(what)
}

fn limit(what: &str) -> FontError {
    FontError::new(FontErrorKind::Limit, format!("a glyph has {what}"))
}

/// A glyph's bytes in `glyf`; `None` for an empty glyph.
fn glyph_data<'a>(src: &Source<'a>, g: u16) -> Result<Option<Bytes<'a>>, FontError> {
    if g >= src.glyphs {
        return Err(damaged("a component names a glyph the font does not have"));
    }
    let i = g as usize;
    let at = |i: usize| -> Option<usize> {
        if src.long {
            src.loca.u32(i * 4).map(|v| v as usize)
        } else {
            src.loca.u16(i * 2).map(|v| v as usize * 2)
        }
    };
    let (start, end) = match (at(i), at(i + 1)) {
        (Some(s), Some(e)) => (s, e),
        _ => return Err(damaged("its `loca` table is cut short")),
    };
    if end < start || end > src.glyf.len() {
        return Err(damaged("a glyph's place in `glyf` is out of order or past its end"));
    }
    if end == start {
        return Ok(None);
    }
    Ok(src.glyf.slice(start, end - start))
}

/// 16.16 multiplication, rounded as FreeType rounds.
fn mul_fix(a: i32, b: i32) -> i32 {
    let ab = a as i64 * b as i64;
    ((ab + 0x8000 - i64::from(ab < 0)) >> 16) as i32
}

fn load(src: &Source<'_>, g: u16, depth: u32, p: &mut Points) -> Result<(), FontError> {
    if depth > MAX_DEPTH {
        return Err(limit("components nested more than 32 deep"));
    }
    p.visits += 1;
    if p.visits > MAX_VISITS {
        return Err(limit("more than 65 535 components"));
    }
    let data = glyph_data(src, g)?;
    let x_min = match data {
        Some(d) => d.i16(2).ok_or_else(|| damaged("a glyph's header is cut short"))? as i32,
        None => 0,
    };
    p.pp1 = x_min.wrapping_sub(src.lsb(g));
    let Some(d) = data else { return Ok(()) };
    let contours = d.i16(0).ok_or_else(|| damaged("a glyph's header is cut short"))?;
    if contours >= 0 {
        simple(d, contours as usize, p)
    } else {
        composite(src, d, depth, p)
    }
}

fn simple(d: Bytes<'_>, contours: usize, p: &mut Points) -> Result<(), FontError> {
    let cut = || damaged("a glyph is cut short");
    let base = p.xy.len();
    if d.len() < 10 + contours * 2 {
        // Contour ends past the glyph's end: no points at all, as FreeType's readers find none.
        return Ok(());
    }
    if p.ends.len() + contours > MAX_CONTOURS {
        return Err(limit("more than 65 535 contours"));
    }
    let mut count = 0usize;
    for i in 0..contours {
        let end = d.u16(10 + i * 2).ok_or_else(cut)? as usize;
        if end < count {
            return Err(damaged("a glyph's contours end out of order"));
        }
        count = end + 1;
    }
    if base + count > MAX_POINTS {
        return Err(limit("more than 65 535 points"));
    }
    let ins = d.u16(10 + contours * 2).ok_or_else(cut)? as usize;
    let mut at = 12 + contours * 2 + ins;
    let mut flags = Vec::with_capacity(count);
    while flags.len() < count {
        let f = d.u8(at).ok_or_else(cut)?;
        at += 1;
        let mut n = 1;
        if f & REPEAT != 0 {
            n += d.u8(at).ok_or_else(cut)? as usize;
            at += 1;
        }
        for _ in 0..n.min(count - flags.len()) {
            flags.push(f);
        }
    }
    let mut coords = |short: u8, same: u8| -> Result<Vec<i32>, FontError> {
        let mut v = 0i32;
        let mut out = Vec::with_capacity(count);
        for &f in &flags {
            if f & short != 0 {
                let b = d.u8(at).ok_or_else(cut)? as i32;
                at += 1;
                v = v.wrapping_add(if f & same != 0 { b } else { -b });
            } else if f & same == 0 {
                v = v.wrapping_add(d.i16(at).ok_or_else(cut)? as i32);
                at += 2;
            }
            out.push(v);
        }
        Ok(out)
    };
    let xs = coords(X_SHORT, X_SAME_OR_POSITIVE)?;
    let ys = coords(Y_SHORT, Y_SAME_OR_POSITIVE)?;
    for i in 0..contours {
        p.ends.push(base + d.u16(10 + i * 2).unwrap_or(0) as usize);
    }
    for ((x, y), f) in xs.into_iter().zip(ys).zip(&flags) {
        p.xy.push([x, y]);
        p.on.push(f & ON_CURVE != 0);
    }
    Ok(())
}

fn composite(src: &Source<'_>, d: Bytes<'_>, depth: u32, p: &mut Points) -> Result<(), FontError> {
    let base = p.xy.len();
    let mut at = 10;
    loop {
        // A component cut short ends the glyph there (the components before it stay), as FreeType's readers do.
        let Some(Component { flags, glyph, a1, a2, m, next }) = component(d, at) else { return Ok(()) };
        at = next;
        let start = p.xy.len();
        let pp1 = p.pp1;
        load(src, glyph, depth + 1, p)?;
        if flags & USE_MY_METRICS == 0 {
            p.pp1 = pp1;
        }
        if let Some([xx, yx, xy, yy]) = m {
            for q in &mut p.xy[start..] {
                let [x, y] = *q;
                *q = [mul_fix(x, xx).wrapping_add(mul_fix(y, xy)), mul_fix(x, yx).wrapping_add(mul_fix(y, yy))];
            }
        }
        let offset = if flags & ARGS_ARE_XY != 0 {
            let (mut x, mut y) = (a1, a2);
            if let Some([xx, yx, xy, yy]) = m {
                if flags & (SCALED_OFFSET | UNSCALED_OFFSET) == SCALED_OFFSET {
                    let hypot = |a: i32, b: i32| {
                        let (a, b) = (a.abs(), b.abs());
                        if a > b {
                            a + ((3 * b) >> 3)
                        } else {
                            b + ((3 * a) >> 3)
                        }
                    };
                    x = mul_fix(x, hypot(xx, xy));
                    y = mul_fix(y, hypot(yy, yx));
                }
            }
            [x, y]
        } else {
            let b = p.xy.get(base + a1 as usize).ok_or_else(|| damaged("a component's anchor point is missing"))?;
            let c = p.xy.get(start + a2 as usize).ok_or_else(|| damaged("a component's anchor point is missing"))?;
            [b[0].wrapping_sub(c[0]), b[1].wrapping_sub(c[1])]
        };
        if offset != [0, 0] {
            for q in &mut p.xy[start..] {
                *q = [q[0].wrapping_add(offset[0]), q[1].wrapping_add(offset[1])];
            }
        }
        if flags & MORE_COMPONENTS == 0 {
            return Ok(());
        }
    }
}

/// The walk FreeType's readers make before loading a glyph: every component's glyph (read from its flags and id
/// alone, its other fields skipped even when cut short) must be readable, nested at most 32 deep.
fn check(src: &Source<'_>, g: u16, depth: u32, visits: &mut u32) -> Result<(), FontError> {
    if depth > MAX_DEPTH {
        return Err(limit("components nested more than 32 deep"));
    }
    *visits += 1;
    if *visits > MAX_VISITS {
        return Err(limit("more than 65 535 components"));
    }
    let Some(d) = glyph_data(src, g)? else { return Ok(()) };
    let contours = d.i16(0).ok_or_else(|| damaged("a glyph's header is cut short"))?;
    if d.len() < if contours >= 0 { 12 } else { 10 } {
        return Err(damaged("a glyph's header is cut short"));
    }
    if contours >= 0 {
        return Ok(());
    }
    let mut at = 10usize;
    while let (Some(flags), Some(glyph)) = (d.u16(at), d.u16(at + 2)) {
        at += 4 + if flags & ARGS_ARE_WORDS != 0 { 4 } else { 2 };
        at += if flags & HAVE_SCALE != 0 {
            2
        } else if flags & HAVE_XY_SCALE != 0 {
            4
        } else if flags & HAVE_TWO_BY_TWO != 0 {
            8
        } else {
            0
        };
        check(src, glyph, depth + 1, visits)?;
        if flags & MORE_COMPONENTS == 0 {
            break;
        }
    }
    Ok(())
}

/// A component's flags, glyph, arguments, transform (16.16 `[xx, yx, xy, yy]`) and where the next starts.
struct Component {
    flags: u16,
    glyph: u16,
    a1: i32,
    a2: i32,
    m: Option<[i32; 4]>,
    next: usize,
}

/// The component at `at`; `None` when cut short.
fn component(d: Bytes<'_>, mut at: usize) -> Option<Component> {
    let flags = d.u16(at)?;
    let glyph = d.u16(at + 2)?;
    at += 4;
    let (a1, a2) = if flags & ARGS_ARE_WORDS != 0 {
        let (a, b) = (d.u16(at)?, d.u16(at + 2)?);
        at += 4;
        if flags & ARGS_ARE_XY != 0 {
            (a as i16 as i32, b as i16 as i32)
        } else {
            (a as i32, b as i32)
        }
    } else {
        let (a, b) = (d.u8(at)?, d.u8(at + 1)?);
        at += 2;
        if flags & ARGS_ARE_XY != 0 {
            (a as i8 as i32, b as i8 as i32)
        } else {
            (a as i32, b as i32)
        }
    };
    // F2Dot14 to 16.16: [xx, yx, xy, yy], with x' = x·xx + y·xy and y' = x·yx + y·yy.
    let f = |o: usize| d.i16(o).map(|v| v as i32 * 4);
    let m = if flags & HAVE_SCALE != 0 {
        let s = f(at)?;
        at += 2;
        Some([s, 0, 0, s])
    } else if flags & HAVE_XY_SCALE != 0 {
        let (sx, sy) = (f(at)?, f(at + 2)?);
        at += 4;
        Some([sx, 0, 0, sy])
    } else if flags & HAVE_TWO_BY_TWO != 0 {
        let v = [f(at)?, f(at + 2)?, f(at + 4)?, f(at + 6)?];
        at += 8;
        Some(v)
    } else {
        None
    };
    Some(Component { flags, glyph, a1, a2, m, next: at })
}

/// A glyph's outline as segments.
pub(super) fn outline(src: &Source<'_>, g: GlyphId) -> Result<Vec<Segment>, FontError> {
    check(src, g.0, 0, &mut 0)?;
    let mut p = Points::default();
    load(src, g.0, 0, &mut p)?;
    if p.pp1 != 0 {
        for q in &mut p.xy {
            q[0] = q[0].wrapping_sub(p.pp1);
        }
    }
    let mut out = Vec::new();
    let mut start = 0;
    for &end in &p.ends {
        if end < start || end >= p.xy.len() {
            return Err(damaged("a glyph's contours end out of order"));
        }
        contour(&p.xy[start..=end], &p.on[start..=end], &mut out);
        start = end + 1;
    }
    Ok(out)
}

fn pt(p: [i32; 2]) -> [f32; 2] {
    [p[0] as f32, p[1] as f32]
}

fn mid(a: [i32; 2], b: [i32; 2]) -> [f32; 2] {
    [((a[0] as f64 + b[0] as f64) / 2.0) as f32, ((a[1] as f64 + b[1] as f64) / 2.0) as f32]
}

/// One contour (at least one point), decomposed as FreeType does.
fn contour(xy: &[[i32; 2]], on: &[bool], out: &mut Vec<Segment>) {
    let n = xy.len();
    let (first, last) = (0, n - 1);
    // The start point, and which points remain to visit.
    let (start, range) = if on[first] {
        (pt(xy[first]), 1..n)
    } else if on[last] {
        (pt(xy[last]), 0..n - 1)
    } else {
        (mid(xy[last], xy[first]), 0..n)
    };
    out.push(Segment::Move(start));
    let mut pending: Option<[i32; 2]> = None;
    for i in range {
        match (on[i], pending) {
            (true, None) => out.push(Segment::Line(pt(xy[i]))),
            (true, Some(c)) => {
                out.push(Segment::Quad(pt(c), pt(xy[i])));
                pending = None;
            }
            (false, None) => pending = Some(xy[i]),
            (false, Some(c)) => {
                out.push(Segment::Quad(pt(c), mid(c, xy[i])));
                pending = Some(xy[i]);
            }
        }
    }
    if let Some(c) = pending {
        out.push(Segment::Quad(pt(c), start));
    }
    out.push(Segment::Close);
}
