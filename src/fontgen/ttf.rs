//! The TrueType writer: tables head, hhea, maxp, OS/2, name, cmap (format 4), hmtx, loca, glyf and post.

use super::{Contour, FontInfo, Glyph, Point};

/// Components nested deeper than this are refused (a glyph placing a glyph placing a glyph ... 8 levels).
pub(crate) const MAX_DEPTH: usize = 8;

/// Write a TrueType font file.
///
/// Glyph 0 (`.notdef`, drawn for characters the font lacks) is added as a box. Glyphs with a character follow in
/// character order, then those without one in the order given, so the same input always gives the same bytes.
///
/// A glyph made only of components that are not mirrored is stored as a TrueType composite glyph; one with contours
/// of its own as well, or with a mirrored component (a negative `sx · sy`), is stored flattened as [`flatten`] gives
/// it (a mirror reverses an outline's direction, which would cut holes where it overlaps other parts under the
/// nonzero rule; flattening turns it back).
///
/// Fails with a message on a duplicate character, a character above `U+FFFE`, more than 65534 glyphs, a contour with
/// fewer than 2 points or none on the curve, a glyph over 65535 points, a point outside −16383 to 16383 (its own or
/// placed by a component: `glyf` stores points as 16-bit steps from the one before), a component naming a glyph that
/// is not in the slice, a scale outside −2 to 2 (or rounding to 0), components that place themselves (a cycle) or nest
/// more than 8 deep, or [`FontInfo`] values out of range.
///
/// ```
/// use brightkiln::fontgen::{build_ttf, Component, Contour, FontInfo, Glyph, Point};
///
/// let p = |x, y| Point { x, y, on_curve: true };
/// // A square, clockwise (y up), and the same square raised as a second glyph's component.
/// let square = Contour { points: vec![p(100, 0), p(100, 500), p(500, 500), p(500, 0)] };
/// let glyphs = [
///     Glyph { ch: Some('x'), advance: 600, contours: vec![square], ..Glyph::default() },
///     Glyph { ch: Some('y'), advance: 600, components: vec![Component::at(0, 0, 200)], ..Glyph::default() },
/// ];
/// let ttf = build_ttf(&FontInfo { family: "Box".into(), ..FontInfo::default() }, &glyphs).unwrap();
/// assert_eq!(&ttf[..4], &[0, 1, 0, 0]);
/// let face = brightkiln::font::Face::new(ttf, 0).unwrap();
/// let y = face.outline(face.glyph('y').unwrap()).unwrap();
/// assert_eq!(y.control_bounds(), Some([100.0, 200.0, 500.0, 700.0]));
/// ```
pub fn build_ttf(info: &FontInfo, glyphs: &[Glyph]) -> Result<Vec<u8>, String> {
    check_info(info)?;
    check_glyphs(glyphs)?;
    let depth = depths(glyphs)?;
    // Encoded glyphs in character order, then the others as given.
    let mut order: Vec<usize> = (0..glyphs.len()).filter(|&i| glyphs[i].ch.is_some()).collect();
    order.sort_by_key(|&i| glyphs[i].ch);
    for pair in order.windows(2) {
        if glyphs[pair[0]].ch == glyphs[pair[1]].ch {
            return Err(format!("character {} appears twice", label(glyphs[pair[0]].ch.unwrap_or('\0'))));
        }
    }
    let encoded = order.len();
    order.extend((0..glyphs.len()).filter(|&i| glyphs[i].ch.is_none()));
    if order.len() > 65534 {
        return Err("more than 65534 glyphs".to_string());
    }
    let mut gid = vec![0u16; glyphs.len()];
    for (n, &i) in order.iter().enumerate() {
        gid[i] = n as u16 + 1;
    }
    let notdef = notdef_glyph(info);
    let flat = flatten(glyphs)?;
    // Each glyph's stored form: its contours (flattened) or its components.
    let as_composite =
        |g: &Glyph| !g.components.is_empty() && g.contours.is_empty() && g.components.iter().all(|c| c.sx * c.sy > 0.0);
    let all: Vec<(&Glyph, &[Contour], bool)> = std::iter::once((&notdef, &notdef.contours[..], false))
        .chain(order.iter().map(|&i| (&glyphs[i], &flat[i].contours[..], as_composite(&glyphs[i]))))
        .collect();
    for (g, contours, _) in &all {
        if contours.iter().map(|c| c.points.len()).sum::<usize>() > 65535 || contours.len() > 32767 {
            return Err(format!("glyph {} has too many points", name_of(g)));
        }
    }

    // glyf and loca, plus the per-glyph boxes the other tables summarise.
    let mut glyf = Vec::new();
    let mut loca = vec![0u32];
    let mut boxes: Vec<Option<[i16; 4]>> = Vec::new();
    let mut m = Maxp::default();
    for (n, (g, contours, composite)) in all.iter().enumerate() {
        let b = bbox(contours);
        if let Some(b) = b {
            let (points, count) =
                (contours.iter().map(|c| c.points.len()).sum::<usize>() as u16, contours.len() as u16);
            if *composite {
                encode_composite(&mut glyf, &g.components, &gid, b);
                m.composite_points = m.composite_points.max(points);
                m.composite_contours = m.composite_contours.max(count);
                m.elements = m.elements.max(g.components.len() as u16);
                m.depth = m.depth.max(depth[order[n - 1]] as u16);
            } else {
                encode_glyph(&mut glyf, contours, b);
                m.points = m.points.max(points);
                m.contours = m.contours.max(count);
            }
            while !glyf.len().is_multiple_of(4) {
                glyf.push(0);
            }
        }
        boxes.push(b);
        loca.push(glyf.len() as u32);
    }
    let font_box = boxes.iter().flatten().fold(None, |acc: Option<[i16; 4]>, b| match acc {
        None => Some(*b),
        Some(a) => Some([a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]),
    });
    let fb = font_box.unwrap_or([0; 4]);
    let n = all.len() as u16;
    let advances: Vec<u16> = all.iter().map(|g| g.0.advance).collect();
    let chars: Vec<(char, u16)> =
        order[..encoded].iter().map(|&i| (glyphs[i].ch.unwrap_or('\0'), glyphs[i].advance)).collect();

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"OS/2", os2(info, &chars, fb)),
        (*b"cmap", cmap(&chars)),
        (*b"glyf", glyf),
        (*b"head", head(info, fb)),
        (*b"hhea", hhea(info, &advances, &boxes)),
        (*b"hmtx", hmtx(&advances, &boxes)),
        (*b"loca", loca.iter().flat_map(|o| o.to_be_bytes()).collect()),
        (*b"maxp", maxp(n, &m)),
        (*b"name", name(info)),
        (*b"post", post(info)),
    ];
    tables.sort_by_key(|t| t.0);
    Ok(assemble(&tables))
}

/// The glyphs with every component drawn into their contours, as TrueType readers build composite glyphs (each
/// scaled coordinate rounded as FreeType rounds 16.16 products), mirrored components' contours turned back to their
/// direction. The result has no components and draws the same; [`build_ttf`] stores glyphs this way where a
/// composite cannot hold them. Fails as [`build_ttf`] does on bad components.
///
/// ```
/// use brightkiln::fontgen::{flatten, Component, Contour, Glyph, Point};
///
/// let p = |x, y| Point { x, y, on_curve: true };
/// let bar = Glyph { contours: vec![Contour { points: vec![p(0, 0), p(0, 10), p(50, 10), p(50, 0)] }], ..Glyph::default() };
/// let mirrored = Glyph { components: vec![Component { glyph: 0, dx: 100, dy: 0, sx: -1.0, sy: 1.0 }], ..Glyph::default() };
/// let flat = flatten(&[bar, mirrored]).unwrap();
/// let xs: Vec<i16> = flat[1].contours[0].points.iter().map(|p| p.x).collect();
/// assert_eq!(xs, [50, 50, 100, 100]); // mirrored, moved, and its order reversed so it still runs clockwise
/// ```
pub fn flatten(glyphs: &[Glyph]) -> Result<Vec<Glyph>, String> {
    check_glyphs(glyphs)?;
    depths(glyphs)?;
    let mut done: Vec<Option<Vec<Contour>>> = vec![None; glyphs.len()];
    let mut out = Vec::with_capacity(glyphs.len());
    for i in 0..glyphs.len() {
        let contours = flat_contours(glyphs, i, &mut done)?;
        out.push(Glyph { ch: glyphs[i].ch, advance: glyphs[i].advance, contours, components: Vec::new() });
    }
    Ok(out)
}

/// A scale in F2Dot14, as stored; `None` outside −2 to 2 or rounding to 0.
pub(crate) fn f2dot14(s: f32) -> Option<i16> {
    let v = (s as f64 * 16384.0).round();
    (s.is_finite() && (-32768.0..=32767.0).contains(&v) && v != 0.0).then_some(v as i16)
}

/// 16.16 multiplication, rounded as FreeType rounds (as the reader does).
fn mul_fix(a: i32, b: i32) -> i32 {
    let ab = a as i64 * b as i64;
    ((ab + 0x8000 - i64::from(ab < 0)) >> 16) as i32
}

fn flat_contours(glyphs: &[Glyph], i: usize, done: &mut [Option<Vec<Contour>>]) -> Result<Vec<Contour>, String> {
    if let Some(c) = &done[i] {
        return Ok(c.clone());
    }
    let g = &glyphs[i];
    let mut out = g.contours.clone();
    let mut points: usize = out.iter().map(|c| c.points.len()).sum();
    for c in &g.components {
        let sub = flat_contours(glyphs, c.glyph, done)?;
        points += sub.iter().map(|c| c.points.len()).sum::<usize>();
        if points > 65535 || out.len() + sub.len() > 32767 {
            return Err(format!("glyph {} has too many points", name_of(g)));
        }
        let (sx, sy) = (f2dot14(c.sx).unwrap_or(16384) as i32 * 4, f2dot14(c.sy).unwrap_or(16384) as i32 * 4);
        let scaled = (sx, sy) != (65536, 65536);
        for mut contour in sub {
            for p in &mut contour.points {
                let (mut x, mut y) = (p.x as i32, p.y as i32);
                if scaled {
                    (x, y) = (mul_fix(x, sx), mul_fix(y, sy));
                }
                let (x, y) = (x + c.dx as i32, y + c.dy as i32);
                if !(-COORD_MAX..=COORD_MAX).contains(&x) || !(-COORD_MAX..=COORD_MAX).contains(&y) {
                    return Err(format!("glyph {}: a component lands outside the coordinate range", name_of(g)));
                }
                (p.x, p.y) = (x as i16, y as i16);
            }
            if (sx < 0) != (sy < 0) {
                contour.points.reverse();
            }
            out.push(contour);
        }
    }
    done[i] = Some(out.clone());
    Ok(out)
}

/// The largest coordinate a glyph's points may have: `glyf` stores each point as a 16-bit step from the one before,
/// so points across the whole 16-bit range could not be reached in one step.
pub(crate) const COORD_MAX: i32 = 16383;

fn check_glyphs(glyphs: &[Glyph]) -> Result<(), String> {
    for g in glyphs {
        let far = |p: &Point| {
            !(-COORD_MAX..=COORD_MAX).contains(&(p.x as i32)) || !(-COORD_MAX..=COORD_MAX).contains(&(p.y as i32))
        };
        if g.contours.iter().any(|c| c.points.iter().any(far)) {
            return Err(format!("glyph {}: a point is outside -16383 to 16383", name_of(g)));
        }
        if g.ch.is_some_and(|c| c as u32 > 0xFFFE) {
            return Err(format!("character {} is above U+FFFE", name_of(g)));
        }
        for c in &g.contours {
            if c.points.len() < 2 || !c.points.iter().any(|p| p.on_curve) {
                return Err(format!("glyph {}: a contour needs 2 or more points, one on the curve", name_of(g)));
            }
        }
        if g.contours.iter().map(|c| c.points.len()).sum::<usize>() > 65535 || g.contours.len() > 32767 {
            return Err(format!("glyph {} has too many points", name_of(g)));
        }
        if g.components.len() > 1024 {
            return Err(format!("glyph {} has more than 1024 components", name_of(g)));
        }
        for c in &g.components {
            if c.glyph >= glyphs.len() {
                return Err(format!("glyph {}: a component names glyph {}, which is not given", name_of(g), c.glyph));
            }
            if f2dot14(c.sx).is_none() || f2dot14(c.sy).is_none() {
                return Err(format!("glyph {}: a component's scale is outside -2 to 2 or 0", name_of(g)));
            }
        }
    }
    Ok(())
}

/// Each glyph's component depth (0 for none); fails on a cycle or past [`MAX_DEPTH`].
fn depths(glyphs: &[Glyph]) -> Result<Vec<usize>, String> {
    const VISITING: usize = usize::MAX;
    fn visit(glyphs: &[Glyph], i: usize, level: usize, d: &mut [Option<usize>]) -> Result<usize, String> {
        if level > MAX_DEPTH + 1 {
            // Deeper than any glyph may nest: a cycle or a chain too long (found before walking it all).
            return Err(format!("glyph {}: components nested more than {MAX_DEPTH} deep", name_of(&glyphs[i])));
        }
        match d[i] {
            Some(VISITING) => {
                return Err(format!("glyph {} places itself (a cycle of components)", name_of(&glyphs[i])))
            }
            Some(v) => return Ok(v),
            None => {}
        }
        d[i] = Some(VISITING);
        let mut deepest = 0;
        for c in &glyphs[i].components {
            deepest = deepest.max(visit(glyphs, c.glyph, level + 1, d)? + 1);
            if deepest > MAX_DEPTH {
                return Err(format!("glyph {}: components nested more than {MAX_DEPTH} deep", name_of(&glyphs[i])));
            }
        }
        d[i] = Some(deepest);
        Ok(deepest)
    }
    let mut d = vec![None; glyphs.len()];
    for i in 0..glyphs.len() {
        visit(glyphs, i, 0, &mut d)?;
    }
    Ok(d.into_iter().map(|v| v.unwrap_or(0)).collect())
}

fn name_of(g: &Glyph) -> String {
    g.ch.map_or_else(|| "without a character".to_string(), label)
}

fn label(ch: char) -> String {
    format!("U+{:04X}", ch as u32)
}

fn check_info(info: &FontInfo) -> Result<(), String> {
    let f = &info.family;
    if f.is_empty() || f.len() > 63 || !f.bytes().all(|b| (0x20..0x7F).contains(&b)) || f.trim() != f {
        return Err("family must be 1 to 63 printable ASCII characters, no spaces at the ends".to_string());
    }
    if !(16..=16384).contains(&info.units_per_em) {
        return Err("units per em must be 16 to 16384".to_string());
    }
    if info.ascent <= 0 || info.descent < 0 || info.line_gap < 0 || info.cap_height <= 0 || info.x_height <= 0 {
        return Err("ascent, cap height and x height must be positive; descent and line gap not negative".to_string());
    }
    if info.copyright.len() > 4096 || info.license.len() > 4096 {
        return Err("copyright and license are limited to 4096 bytes".to_string());
    }
    Ok(())
}

/// Glyph 0: a hollow box, the height of capitals.
fn notdef_glyph(info: &FontInfo) -> Glyph {
    let u = info.units_per_em as i32;
    let (w, t, h) = (u / 2, (u / 20).max(1), info.cap_height as i32);
    let p = |x: i32, y: i32| Point { x: x as i16, y: y as i16, on_curve: true };
    let (x0, x1) = (u / 20, w - u / 20);
    let outer = Contour { points: vec![p(x0, 0), p(x0, h), p(x1, h), p(x1, 0)] };
    let inner = Contour { points: vec![p(x0 + t, t), p(x1 - t, t), p(x1 - t, h - t), p(x0 + t, h - t)] };
    Glyph { ch: None, advance: w as u16, contours: vec![outer, inner], components: Vec::new() }
}

fn bbox(contours: &[Contour]) -> Option<[i16; 4]> {
    let mut it = contours.iter().flat_map(|c| c.points.iter());
    let first = it.next()?;
    Some(it.fold([first.x, first.y, first.x, first.y], |b, p| {
        [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]
    }))
}

fn encode_glyph(out: &mut Vec<u8>, contours: &[Contour], b: [i16; 4]) {
    out.extend((contours.len() as i16).to_be_bytes());
    for v in b {
        out.extend(v.to_be_bytes());
    }
    let mut end = 0usize;
    for c in contours {
        end += c.points.len();
        out.extend(((end - 1) as u16).to_be_bytes());
    }
    out.extend(0u16.to_be_bytes()); // no instructions
    let (mut flags, mut xs, mut ys) = (Vec::new(), Vec::new(), Vec::new());
    let (mut px, mut py) = (0i32, 0i32);
    for p in contours.iter().flat_map(|c| c.points.iter()) {
        let (dx, dy) = (p.x as i32 - px, p.y as i32 - py);
        (px, py) = (p.x as i32, p.y as i32);
        let mut f = u8::from(p.on_curve);
        f |= coord(dx, 0x02, 0x10, &mut xs);
        f |= coord(dy, 0x04, 0x20, &mut ys);
        flags.push(f);
    }
    // OVERLAP_SIMPLE: contours may overlap (strokes are joined by overlapping them).
    flags[0] |= 0x40;
    out.extend(flags);
    out.extend(xs);
    out.extend(ys);
}

/// Encode one coordinate delta; returns its flag bits.
fn coord(d: i32, short: u8, same_or_positive: u8, out: &mut Vec<u8>) -> u8 {
    if d == 0 {
        same_or_positive
    } else if (-255..=255).contains(&d) {
        out.push(d.unsigned_abs() as u8);
        short | if d > 0 { same_or_positive } else { 0 }
    } else {
        out.extend((d as i16).to_be_bytes());
        0
    }
}

fn head(info: &FontInfo, b: [i16; 4]) -> Vec<u8> {
    let mut t = Vec::with_capacity(54);
    t.extend(0x0001_0000u32.to_be_bytes()); // version
    t.extend(0x0001_0000u32.to_be_bytes()); // font revision 1.0
    t.extend(0u32.to_be_bytes()); // checksum adjustment, filled in last
    t.extend(0x5F0F_3CF5u32.to_be_bytes());
    t.extend(0x0003u16.to_be_bytes()); // baseline at y 0, left side bearing at x 0
    t.extend(info.units_per_em.to_be_bytes());
    t.extend([0u8; 16]); // created, modified: left at 0 so builds are reproducible
    for v in b {
        t.extend(v.to_be_bytes());
    }
    t.extend(0u16.to_be_bytes()); // mac style
    t.extend(8u16.to_be_bytes()); // lowest readable size
    t.extend(2i16.to_be_bytes()); // direction hint
    t.extend(1i16.to_be_bytes()); // long loca offsets
    t.extend(0i16.to_be_bytes());
    t
}

fn hhea(info: &FontInfo, advances: &[u16], boxes: &[Option<[i16; 4]>]) -> Vec<u8> {
    let adv_max = advances.iter().copied().max().unwrap_or(0);
    let (mut min_lsb, mut min_rsb, mut max_ext) = (i16::MAX, i16::MAX, i16::MIN);
    for (&a, b) in advances.iter().zip(boxes) {
        if let Some(b) = b {
            min_lsb = min_lsb.min(b[0]);
            min_rsb = min_rsb.min((a as i32 - b[2] as i32).clamp(-32768, 32767) as i16);
            max_ext = max_ext.max(b[2]);
        }
    }
    let mut t = Vec::with_capacity(36);
    t.extend(0x0001_0000u32.to_be_bytes());
    t.extend(info.ascent.to_be_bytes());
    t.extend((-info.descent).to_be_bytes());
    t.extend(info.line_gap.to_be_bytes());
    t.extend(adv_max.to_be_bytes());
    for v in [min_lsb, min_rsb, max_ext] {
        t.extend(v.to_be_bytes());
    }
    t.extend(1i16.to_be_bytes()); // caret slope rise
    t.extend([0u8; 14]); // caret slope run, caret offset, 4 reserved, metric data format
    t.extend((advances.len() as u16).to_be_bytes());
    t
}

fn hmtx(advances: &[u16], boxes: &[Option<[i16; 4]>]) -> Vec<u8> {
    let mut t = Vec::with_capacity(advances.len() * 4);
    for (a, b) in advances.iter().zip(boxes) {
        t.extend(a.to_be_bytes());
        t.extend(b.map_or(0, |b| b[0]).to_be_bytes());
    }
    t
}

/// `maxp`'s largest simple and composite glyphs, components per glyph and nesting.
#[derive(Default)]
struct Maxp {
    points: u16,
    contours: u16,
    composite_points: u16,
    composite_contours: u16,
    elements: u16,
    depth: u16,
}

fn maxp(n: u16, m: &Maxp) -> Vec<u8> {
    let mut t = Vec::with_capacity(32);
    t.extend(0x0001_0000u32.to_be_bytes());
    for v in [n, m.points, m.contours, m.composite_points, m.composite_contours, 2] {
        t.extend(v.to_be_bytes());
    }
    t.extend([0u8; 12]); // twilight points .. instruction size: no hinting
    t.extend(m.elements.to_be_bytes());
    t.extend(m.depth.to_be_bytes());
    t
}

/// A composite glyph: its header, then each component's flags, glyph id, offset and scale.
fn encode_composite(out: &mut Vec<u8>, components: &[super::Component], gid: &[u16], b: [i16; 4]) {
    const ARGS_ARE_WORDS: u16 = 0x0001;
    const ARGS_ARE_XY: u16 = 0x0002;
    const HAVE_SCALE: u16 = 0x0008;
    const MORE_COMPONENTS: u16 = 0x0020;
    const HAVE_XY_SCALE: u16 = 0x0040;
    const OVERLAP_COMPOUND: u16 = 0x0400;
    const UNSCALED_OFFSET: u16 = 0x1000;
    out.extend((-1i16).to_be_bytes());
    for v in b {
        out.extend(v.to_be_bytes());
    }
    for (k, c) in components.iter().enumerate() {
        let (sx, sy) = (f2dot14(c.sx).unwrap_or(16384), f2dot14(c.sy).unwrap_or(16384));
        let bytes = !(-128..=127).contains(&c.dx) || !(-128..=127).contains(&c.dy);
        let mut flags = ARGS_ARE_XY;
        if bytes {
            flags |= ARGS_ARE_WORDS;
        }
        if sx == sy && sx != 16384 {
            flags |= HAVE_SCALE | UNSCALED_OFFSET;
        } else if sx != sy {
            flags |= HAVE_XY_SCALE | UNSCALED_OFFSET;
        }
        if k + 1 < components.len() {
            flags |= MORE_COMPONENTS;
        }
        if k == 0 {
            flags |= OVERLAP_COMPOUND; // components may overlap
        }
        out.extend(flags.to_be_bytes());
        out.extend(gid[c.glyph].to_be_bytes());
        if bytes {
            out.extend(c.dx.to_be_bytes());
            out.extend(c.dy.to_be_bytes());
        } else {
            out.extend([c.dx as i8 as u8, c.dy as i8 as u8]);
        }
        if flags & HAVE_SCALE != 0 {
            out.extend(sx.to_be_bytes());
        } else if flags & HAVE_XY_SCALE != 0 {
            out.extend(sx.to_be_bytes());
            out.extend(sy.to_be_bytes());
        }
    }
}

/// `OS/2`'s Unicode range bits: (bit, first, last) of the blocks a font may cover.
const RANGES: [(u32, u32, u32); 17] = [
    (0, 0x20, 0x7E),
    (1, 0xA0, 0xFF),
    (2, 0x100, 0x17F),
    (3, 0x180, 0x24F),
    (5, 0x2B0, 0x2FF),
    (6, 0x300, 0x36F),
    (7, 0x370, 0x3FF),
    (9, 0x400, 0x4FF),
    (31, 0x2000, 0x206F),
    (33, 0x20A0, 0x20CF),
    (35, 0x2100, 0x214F),
    (37, 0x2190, 0x21FF),
    (38, 0x2200, 0x22FF),
    (45, 0x25A0, 0x25FF),
    (46, 0x2600, 0x26FF),
    (47, 0x2700, 0x27BF),
    (69, 0xFFF0, 0xFFFF),
];

fn os2(info: &FontInfo, chars: &[(char, u16)], b: [i16; 4]) -> Vec<u8> {
    let u = info.units_per_em as i32;
    let widths: Vec<i32> = chars.iter().map(|g| g.1 as i32).filter(|&a| a > 0).collect();
    let avg = if widths.is_empty() {
        0
    } else {
        (widths.iter().sum::<i32>() + widths.len() as i32 / 2) / widths.len() as i32
    };
    let first = chars.first().map_or(0, |g| g.0 as u32) as u16;
    let last = chars.last().map_or(0, |g| g.0 as u32) as u16;
    let has = |lo: u32, hi: u32| chars.iter().any(|g| (lo..=hi).contains(&(g.0 as u32)));
    let mut range = [0u32; 4];
    for (bit, lo, hi) in RANGES {
        if has(lo, hi) {
            range[bit as usize / 32] |= 1 << (bit % 32);
        }
    }
    // Code pages: Latin 1 always (as before), then Latin 2, Cyrillic, Greek, Turkish and Baltic by a letter each
    // needs (Ő, Я, Ω, Ğ, Ė).
    let all = |cs: &[u32]| cs.iter().all(|&c| has(c, c));
    let mut pages = 1u32;
    for (bit, cs) in [(1, &[0x150u32, 0x141][..]), (2, &[0x42F]), (3, &[0x3A9]), (4, &[0x11E, 0x130]), (7, &[0x116])] {
        if all(cs) {
            pages |= 1 << bit;
        }
    }
    let i = |v: i32| (v.clamp(-32768, 32767) as i16).to_be_bytes();
    let mut t = Vec::with_capacity(96);
    t.extend(4u16.to_be_bytes());
    t.extend(i(avg));
    t.extend(400u16.to_be_bytes()); // regular
    t.extend(5u16.to_be_bytes()); // medium width
    t.extend(0u16.to_be_bytes()); // installable
    for v in [u * 65 / 100, u * 60 / 100, 0, u * 75 / 1000, u * 65 / 100, u * 60 / 100, 0, u * 35 / 100] {
        t.extend(i(v)); // subscript and superscript sizes and offsets
    }
    t.extend(i(u / 20)); // strikeout size
    t.extend(i(info.x_height as i32 / 2 + u / 40)); // strikeout position
    t.extend([0u8; 12]); // family class, PANOSE
    for r in range {
        t.extend(r.to_be_bytes());
    }
    t.extend(*b"BKLN");
    t.extend(0x00C0u16.to_be_bytes()); // regular, use typographic metrics
    t.extend(first.to_be_bytes());
    t.extend(last.to_be_bytes());
    t.extend(info.ascent.to_be_bytes());
    t.extend((-info.descent).to_be_bytes());
    t.extend(info.line_gap.to_be_bytes());
    t.extend((info.ascent.max(b[3]).max(0) as u16).to_be_bytes());
    t.extend(((info.descent as i32).max(-(b[1] as i32)).max(0) as u16).to_be_bytes());
    t.extend(pages.to_be_bytes());
    t.extend(0u32.to_be_bytes());
    t.extend(info.x_height.to_be_bytes());
    t.extend(info.cap_height.to_be_bytes());
    t.extend(0u16.to_be_bytes()); // default char
    t.extend(32u16.to_be_bytes()); // break char
    t.extend(0u16.to_be_bytes()); // max context
    t
}

fn cmap(chars: &[(char, u16)]) -> Vec<u8> {
    // Runs of consecutive characters map to consecutive glyph ids (glyphs are sorted, glyph 0 is .notdef).
    let mut segs: Vec<(u16, u16, u16)> = Vec::new(); // (start, end, delta)
    for (i, g) in chars.iter().enumerate() {
        let (c, gid) = (g.0 as u32 as u16, i as u16 + 1);
        match segs.last_mut() {
            Some(s) if s.1 as u32 + 1 == c as u32 => s.1 = c,
            _ => segs.push((c, c, gid.wrapping_sub(c))),
        }
    }
    segs.push((0xFFFF, 0xFFFF, 1));
    let n = segs.len() as u16;
    let search = 2 * (1u16 << (15 - n.leading_zeros()));
    let selector = (search / 2).trailing_zeros() as u16;
    let mut sub = Vec::new();
    for v in [4u16, 16 + 8 * n, 0, 2 * n, search, selector, 2 * n - search] {
        sub.extend(v.to_be_bytes());
    }
    sub.extend(segs.iter().flat_map(|s| s.1.to_be_bytes()));
    sub.extend(0u16.to_be_bytes());
    sub.extend(segs.iter().flat_map(|s| s.0.to_be_bytes()));
    sub.extend(segs.iter().flat_map(|s| s.2.to_be_bytes()));
    sub.extend(segs.iter().flat_map(|_| 0u16.to_be_bytes()));
    let mut t = Vec::new();
    for v in [0u16, 2, 0, 3] {
        t.extend(v.to_be_bytes()); // version, 2 records; Unicode BMP
    }
    t.extend(20u32.to_be_bytes());
    t.extend([0u8, 3, 0, 1]); // Windows Unicode BMP, the same subtable
    t.extend(20u32.to_be_bytes());
    t.extend(sub);
    t
}

fn name(info: &FontInfo) -> Vec<u8> {
    let ps: String = info.family.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '-' }).collect();
    let strings: Vec<(u16, String)> = [
        (0, info.copyright.clone()),
        (1, info.family.clone()),
        (2, "Regular".to_string()),
        (3, format!("{};1.000;Regular", info.family)),
        (4, info.family.clone()),
        (5, "Version 1.000".to_string()),
        (6, format!("{ps}-Regular")),
        (13, info.license.clone()),
    ]
    .into_iter()
    .filter(|s| !s.1.is_empty())
    .collect();
    // (platform, encoding, language, name id, bytes); Mac Roman records only for ASCII text.
    let mut recs: Vec<(u16, u16, u16, u16, Vec<u8>)> = Vec::new();
    for (id, s) in &strings {
        if s.is_ascii() {
            recs.push((1, 0, 0, *id, s.as_bytes().to_vec()));
        }
        recs.push((3, 1, 0x409, *id, s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect()));
    }
    recs.sort_by_key(|r| (r.0, r.1, r.2, r.3));
    let mut t = Vec::new();
    let n = recs.len() as u16;
    for v in [0u16, n, 6 + 12 * n] {
        t.extend(v.to_be_bytes());
    }
    let mut store: Vec<u8> = Vec::new();
    for r in &recs {
        for v in [r.0, r.1, r.2, r.3, r.4.len() as u16, store.len() as u16] {
            t.extend(v.to_be_bytes());
        }
        store.extend(&r.4);
    }
    t.extend(store);
    t
}

fn post(info: &FontInfo) -> Vec<u8> {
    let u = info.units_per_em as i32;
    let mut t = Vec::with_capacity(32);
    t.extend(0x0003_0000u32.to_be_bytes()); // no glyph names
    t.extend(0u32.to_be_bytes()); // italic angle
    t.extend((-(u / 10) as i16).to_be_bytes()); // underline position
    t.extend(((u / 20) as i16).to_be_bytes()); // underline thickness
    t.extend([0u8; 20]); // not fixed pitch, memory hints
    t
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, c| {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        sum.wrapping_add(u32::from_be_bytes(w))
    })
}

fn assemble(tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let n = tables.len() as u16;
    let search = 16 * (1u16 << (15 - n.leading_zeros()));
    let mut out = Vec::new();
    out.extend(0x0001_0000u32.to_be_bytes());
    for v in [n, search, (search / 16).trailing_zeros() as u16, 16 * n - search] {
        out.extend(v.to_be_bytes());
    }
    let mut offset = 12 + 16 * tables.len();
    let mut head_at = 0;
    for (tag, data) in tables {
        out.extend(tag);
        out.extend(checksum(data).to_be_bytes());
        out.extend((offset as u32).to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        if tag == b"head" {
            head_at = offset;
        }
        offset += data.len().div_ceil(4) * 4;
    }
    for (_, data) in tables {
        out.extend(data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    let adjust = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
    out[head_at + 8..head_at + 12].copy_from_slice(&adjust.to_be_bytes());
    out
}
