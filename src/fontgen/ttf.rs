//! The TrueType writer: tables head, hhea, maxp, OS/2, name, cmap (format 4), hmtx, loca, glyf and post.

use super::{Contour, FontInfo, Glyph, Point};

/// Write a TrueType font file.
///
/// Glyph 0 (`.notdef`, drawn for characters the font lacks) is added as a box. The other glyphs are stored in
/// character order, so the same input always gives the same bytes. Fails with a message on a duplicate character, a
/// character above `U+FFFE`, more than 65534 glyphs, a contour with fewer than 2 points or none on the curve, a
/// glyph over 65535 points, or [`FontInfo`] values out of range.
///
/// ```
/// use brightkiln::fontgen::{build_ttf, Contour, FontInfo, Glyph, Point};
///
/// let p = |x, y| Point { x, y, on_curve: true };
/// // A square, clockwise (y up).
/// let square = Contour { points: vec![p(100, 0), p(100, 500), p(500, 500), p(500, 0)] };
/// let glyphs = [Glyph { ch: 'x', advance: 600, contours: vec![square] }];
/// let ttf = build_ttf(&FontInfo { family: "Box".into(), ..FontInfo::default() }, &glyphs).unwrap();
/// assert_eq!(&ttf[..4], &[0, 1, 0, 0]);
/// assert!(brightkiln::Font::from_bytes(&ttf).is_ok());
/// ```
pub fn build_ttf(info: &FontInfo, glyphs: &[Glyph]) -> Result<Vec<u8>, String> {
    check_info(info)?;
    let mut sorted: Vec<&Glyph> = glyphs.iter().collect();
    sorted.sort_by_key(|g| g.ch);
    for pair in sorted.windows(2) {
        if pair[0].ch == pair[1].ch {
            return Err(format!("character {} appears twice", label(pair[0].ch)));
        }
    }
    if sorted.len() > 65534 {
        return Err("more than 65534 glyphs".to_string());
    }
    let notdef = notdef_glyph(info);
    let mut all: Vec<&Glyph> = Vec::with_capacity(sorted.len() + 1);
    all.push(&notdef);
    for g in &sorted {
        if g.ch as u32 > 0xFFFE {
            return Err(format!("character {} is above U+FFFE", label(g.ch)));
        }
        all.push(g);
    }
    for g in &all {
        for c in &g.contours {
            if c.points.len() < 2 || !c.points.iter().any(|p| p.on_curve) {
                return Err(format!("glyph {}: a contour needs 2 or more points, one on the curve", label(g.ch)));
            }
        }
        if g.contours.iter().map(|c| c.points.len()).sum::<usize>() > 65535 || g.contours.len() > 32767 {
            return Err(format!("glyph {} has too many points", label(g.ch)));
        }
    }

    // glyf and loca, plus the per-glyph boxes the other tables summarise.
    let mut glyf = Vec::new();
    let mut loca = vec![0u32];
    let mut boxes: Vec<Option<[i16; 4]>> = Vec::new();
    let (mut max_points, mut max_contours) = (0u16, 0u16);
    for g in &all {
        let b = bbox(&g.contours);
        if let Some(b) = b {
            encode_glyph(&mut glyf, &g.contours, b);
            while !glyf.len().is_multiple_of(4) {
                glyf.push(0);
            }
            max_points = max_points.max(g.contours.iter().map(|c| c.points.len()).sum::<usize>() as u16);
            max_contours = max_contours.max(g.contours.len() as u16);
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

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"OS/2", os2(info, &sorted, fb)),
        (*b"cmap", cmap(&sorted)),
        (*b"glyf", glyf),
        (*b"head", head(info, fb)),
        (*b"hhea", hhea(info, &all, &boxes)),
        (*b"hmtx", hmtx(&all, &boxes)),
        (*b"loca", loca.iter().flat_map(|o| o.to_be_bytes()).collect()),
        (*b"maxp", maxp(n, max_points, max_contours)),
        (*b"name", name(info)),
        (*b"post", post(info)),
    ];
    tables.sort_by_key(|t| t.0);
    Ok(assemble(&tables))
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
    Glyph { ch: '\0', advance: w as u16, contours: vec![outer, inner] }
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

fn hhea(info: &FontInfo, all: &[&Glyph], boxes: &[Option<[i16; 4]>]) -> Vec<u8> {
    let adv_max = all.iter().map(|g| g.advance).max().unwrap_or(0);
    let (mut min_lsb, mut min_rsb, mut max_ext) = (i16::MAX, i16::MAX, i16::MIN);
    for (g, b) in all.iter().zip(boxes) {
        if let Some(b) = b {
            min_lsb = min_lsb.min(b[0]);
            min_rsb = min_rsb.min((g.advance as i32 - b[2] as i32).clamp(-32768, 32767) as i16);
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
    t.extend((all.len() as u16).to_be_bytes());
    t
}

fn hmtx(all: &[&Glyph], boxes: &[Option<[i16; 4]>]) -> Vec<u8> {
    let mut t = Vec::with_capacity(all.len() * 4);
    for (g, b) in all.iter().zip(boxes) {
        t.extend(g.advance.to_be_bytes());
        t.extend(b.map_or(0, |b| b[0]).to_be_bytes());
    }
    t
}

fn maxp(n: u16, points: u16, contours: u16) -> Vec<u8> {
    let mut t = Vec::with_capacity(32);
    t.extend(0x0001_0000u32.to_be_bytes());
    for v in [n, points, contours, 0, 0, 2] {
        t.extend(v.to_be_bytes());
    }
    t.extend([0u8; 16]); // twilight points .. component depth: no hinting, no composites
    t
}

fn os2(info: &FontInfo, glyphs: &[&Glyph], b: [i16; 4]) -> Vec<u8> {
    let u = info.units_per_em as i32;
    let widths: Vec<i32> = glyphs.iter().map(|g| g.advance as i32).filter(|&a| a > 0).collect();
    let avg = if widths.is_empty() {
        0
    } else {
        (widths.iter().sum::<i32>() + widths.len() as i32 / 2) / widths.len() as i32
    };
    let first = glyphs.first().map_or(0, |g| g.ch as u32) as u16;
    let last = glyphs.last().map_or(0, |g| g.ch as u32) as u16;
    let has = |lo: u32, hi: u32| glyphs.iter().any(|g| (lo..=hi).contains(&(g.ch as u32)));
    let range1 = u32::from(has(0x20, 0x7E)) | (u32::from(has(0xA0, 0xFF)) << 1);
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
    t.extend(range1.to_be_bytes());
    t.extend([0u8; 12]);
    t.extend(*b"BKLN");
    t.extend(0x00C0u16.to_be_bytes()); // regular, use typographic metrics
    t.extend(first.to_be_bytes());
    t.extend(last.to_be_bytes());
    t.extend(info.ascent.to_be_bytes());
    t.extend((-info.descent).to_be_bytes());
    t.extend(info.line_gap.to_be_bytes());
    t.extend((info.ascent.max(b[3]).max(0) as u16).to_be_bytes());
    t.extend(((info.descent as i32).max(-(b[1] as i32)).max(0) as u16).to_be_bytes());
    t.extend(1u32.to_be_bytes()); // code page: Latin 1
    t.extend(0u32.to_be_bytes());
    t.extend(info.x_height.to_be_bytes());
    t.extend(info.cap_height.to_be_bytes());
    t.extend(0u16.to_be_bytes()); // default char
    t.extend(32u16.to_be_bytes()); // break char
    t.extend(0u16.to_be_bytes()); // max context
    t
}

fn cmap(glyphs: &[&Glyph]) -> Vec<u8> {
    // Runs of consecutive characters map to consecutive glyph ids (glyphs are sorted, glyph 0 is .notdef).
    let mut segs: Vec<(u16, u16, u16)> = Vec::new(); // (start, end, delta)
    for (i, g) in glyphs.iter().enumerate() {
        let (c, gid) = (g.ch as u32 as u16, i as u16 + 1);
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
