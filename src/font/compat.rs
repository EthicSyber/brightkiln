//! A face read as swash 0.2 read it, for text layers: which face files load, their line metrics, characters'
//! glyphs and glyphs' advances, so that text layers draw byte for byte as they did when swash read their fonts.
//!
//! Crate-private and temporary: text layers move to the font set (and the reader's own rules) in piece 4, and this
//! goes then. It differs from [`Face`](super::Face) only on damaged or unusual files: tables are found by a binary
//! search of the directory, the `cmap` subtable is the first Windows symbol one or else a Unicode one of format 4
//! or 12 (12 preferred), advances are read past the end of `hmtx` when it is cut short, and missing tables give
//! zeros rather than errors.

/// A face as swash read it.
#[derive(Clone, Debug)]
pub(crate) struct SwashFace {
    pub(crate) units_per_em: u16,
    pub(crate) ascent: f32,
    pub(crate) descent: f32,
    pub(crate) line_gap: f32,
    /// Where `hmtx` starts in the file (0 when missing) and its count of long metrics.
    hmtx: usize,
    long_metrics: u16,
    /// The `cmap` subtable used: where it starts in the file, its format, whether it is a symbol one.
    cmap: Option<(usize, u8, bool)>,
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    d.get(at..at.checked_add(2)?).map(|b| u16::from_be_bytes([b[0], b[1]]))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    d.get(at..at.checked_add(4)?).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn is_font(d: &[u8], at: usize) -> bool {
    matches!(u32_at(d, at).unwrap_or(0), 0x0001_0000 | 0x4F54_544F | 0x7472_7565)
}

/// Where face `index`'s table directory starts, as swash finds it.
pub(crate) fn directory(d: &[u8], index: u32) -> Option<usize> {
    let collection = u32_at(d, 0) == Some(0x7474_6366);
    let count = if collection {
        u32_at(d, 8).unwrap_or(0)
    } else if is_font(d, 0) {
        1
    } else {
        return None;
    };
    if index >= count {
        return None;
    }
    let at = if is_font(d, 0) { 0 } else { u32_at(d, 12 + index as usize * 4)? as usize };
    is_font(d, at).then_some(at)
}

/// Whether swash read outlines for face `index`: for a face not at the start of the file, it looked for the face
/// among the faces before it, stopping at the first that is not a font.
pub(crate) fn outlines_found(d: &[u8], index: u32) -> bool {
    let Some(at) = directory(d, index) else { return false };
    if at == 0 {
        return true;
    }
    (0..=index).map_while(|i| directory(d, i)).any(|a| a == at)
}

/// A table's start and end in the file, found by a binary search of the directory (as swash does).
pub(crate) fn table(d: &[u8], dir: usize, tag: &[u8; 4]) -> Option<(usize, usize)> {
    let tag = u32::from_be_bytes(*tag);
    let len = u16_at(d, dir.checked_add(4)?)? as usize;
    let base = dir.checked_add(12)?;
    let (mut l, mut h) = (0, len);
    while l < h {
        let i = (l + h) / 2;
        let rec = base.checked_add(16usize.checked_mul(i)?)?;
        let t = u32_at(d, rec)?;
        match tag.cmp(&t) {
            std::cmp::Ordering::Less => h = i,
            std::cmp::Ordering::Greater => l = i + 1,
            std::cmp::Ordering::Equal => {
                let start = u32_at(d, rec + 8)?;
                let len = u32_at(d, rec + 12)?;
                return Some((start as usize, start.checked_add(len)? as usize));
            }
        }
    }
    None
}

/// A table's bytes (`None` when missing or past the end of the file).
pub(crate) fn table_data<'a>(d: &'a [u8], dir: usize, tag: &[u8; 4]) -> Option<&'a [u8]> {
    let (s, e) = table(d, dir, tag)?;
    d.get(s..e)
}

impl SwashFace {
    /// Face `index` of a file as swash read it, `None` when swash read no font there. The caller checks the rest
    /// (horizontal metrics, outlines, the size of the em).
    pub(crate) fn read(d: &[u8], index: u32) -> Option<SwashFace> {
        let dir = directory(d, index)?;
        let mut f = SwashFace {
            units_per_em: 1,
            ascent: 0.0,
            descent: 0.0,
            line_gap: 0.0,
            hmtx: 0,
            long_metrics: 0,
            cmap: None,
        };
        f.cmap = cmap_subtable(d, dir);
        let Some(head) = table_data(d, dir, b"head") else { return Some(f) };
        f.units_per_em = u16_at(head, 18).unwrap_or(0);
        if table_data(d, dir, b"maxp").is_none() {
            return Some(f);
        }
        let i16_of = |t: &[u8], at: usize| u16_at(t, at).unwrap_or(0) as i16;
        let mut have = false;
        if let Some(os2) = table_data(d, dir, b"OS/2") {
            if u16_at(os2, 62).unwrap_or(0) & 0x80 != 0 {
                f.ascent = i16_of(os2, 68) as f32;
                f.descent = i16_of(os2, 70).wrapping_neg() as f32;
                f.line_gap = i16_of(os2, 72) as f32;
                have = i16_of(os2, 68) != 0;
            }
        }
        let hhea = table_data(d, dir, b"hhea");
        if let Some(h) = hhea {
            if !have {
                f.ascent = i16_of(h, 4) as f32;
                f.descent = i16_of(h, 6).wrapping_neg() as f32;
                f.line_gap = i16_of(h, 8) as f32;
            }
        }
        f.long_metrics = hhea.map_or(1, |h| u16_at(h, 34).unwrap_or(0));
        f.hmtx = table(d, dir, b"hmtx").map_or(0, |t| t.0);
        Some(f)
    }

    /// A glyph's advance in font units, read from the file where `hmtx` says (past its end when it is cut short).
    /// With no long metrics (no `maxp`, so swash never read `hhea`), swash's release build read the last of 65 535
    /// (its count less one, wrapping): so does this.
    pub(crate) fn advance(&self, d: &[u8], glyph: u16) -> u16 {
        let i = if glyph < self.long_metrics { glyph } else { self.long_metrics.wrapping_sub(1) } as usize;
        u16_at(d, self.hmtx.wrapping_add(i * 4)).unwrap_or(0)
    }

    /// Whether the face has no long metrics (where swash's debug build failed on every advance).
    #[cfg(test)]
    pub(crate) fn no_long_metrics(&self) -> bool {
        self.long_metrics == 0
    }

    /// A character's glyph (0 for none).
    pub(crate) fn glyph(&self, d: &[u8], ch: char) -> u16 {
        let Some((at, format, symbol)) = self.cmap else { return 0 };
        let c = ch as u32;
        let mut g = map(d, at, format, c).unwrap_or(0);
        if g == 0 && symbol && c <= 0xFF {
            g = map(d, at, format, c + 0xF000).unwrap_or(0);
        }
        g
    }
}

/// The first Windows symbol subtable of format 4 or 12, or else the Unicode one (format 12 preferred).
fn cmap_subtable(d: &[u8], dir: usize) -> Option<(usize, u8, bool)> {
    let cmap = table(d, dir, b"cmap")?.0;
    if cmap == 0 {
        return None;
    }
    let s = d.get(cmap..)?;
    let len = u16_at(s, 2)? as usize;
    let mut best = None;
    for i in 0..len {
        let r = 4 + i * 8;
        let (platform, encoding, offset) = (u16_at(s, r)?, u16_at(s, r + 2)?, u32_at(s, r + 4)?);
        let format = u16_at(s, offset as usize)? as u8;
        if format != 4 && format != 12 {
            continue;
        }
        let at = (cmap as u32).checked_add(offset)? as usize;
        let unicode = matches!((platform, encoding), (0, _) | (3, 1) | (3, 10));
        if platform == 3 && encoding == 0 {
            return Some((at, format, true));
        } else if (format == 12 && unicode) || (best.is_none() && unicode) {
            best = Some((at, format, false));
        }
    }
    best
}

/// A code point's glyph in a subtable of format 4 or 12.
fn map(d: &[u8], at: usize, format: u8, c: u32) -> Option<u16> {
    if at == 0 {
        return None;
    }
    let b = d.get(at..)?;
    if format == 4 {
        if c >= 65535 {
            return None;
        }
        let ch = c as u16;
        let seg_x2 = u16_at(b, 6)? as usize;
        let segs = seg_x2 / 2;
        if b.len() < 16 + seg_x2 * 4 {
            return None;
        }
        let ends = 14;
        let starts = ends + seg_x2 + 2;
        let (mut l, mut h) = (0, segs);
        while l < h {
            let i = (l + h) / 2;
            let i2 = i * 2;
            let start = u16_at(b, starts + i2)?;
            if ch < start {
                h = i;
            } else if ch > u16_at(b, ends + i2)? {
                l = i + 1;
            } else {
                let deltas = starts + seg_x2;
                let ranges = deltas + seg_x2;
                let range = u16_at(b, ranges + i2)? as usize;
                let delta = u16_at(b, deltas + i2)? as i16 as i32;
                if range == 0 {
                    return Some((c as i32 + delta) as u16);
                }
                let at = ranges + i2 + range + (ch - start) as usize * 2;
                let id = u16_at(b, at).unwrap_or(0);
                return Some(if id != 0 { (id as i32 + delta) as u16 } else { 0 });
            }
        }
    } else if format == 12 {
        let len = u32_at(b, 12).unwrap_or(0) as usize;
        if b.len() < 16usize.checked_add(len.checked_mul(12)?)? {
            return None;
        }
        let (mut l, mut h) = (0, len);
        while l < h {
            let i = (l + h) / 2;
            let rec = 16 + i * 12;
            let start = u32_at(b, rec)?;
            if c < start {
                h = i;
            } else if c > u32_at(b, rec + 4)? {
                l = i + 1;
            } else {
                let delta = u32_at(b, rec + 8)?;
                return Some(c.wrapping_sub(start).wrapping_add(delta) as u16);
            }
        }
    }
    None
}
