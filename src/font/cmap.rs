//! `cmap`: characters to glyphs (formats 0, 4, 6, 12 and 13; format 14 for variation sequences).

use super::read::Bytes;
use super::{mac_roman_char, mac_roman_code, GlyphId, Span};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Unicode,
    Symbol,
    MacRoman,
}

#[derive(Clone, Copy)]
struct Sub {
    /// Offset in the `cmap` table.
    at: usize,
    format: u16,
    kind: Kind,
}

/// The subtables a face uses.
#[derive(Default)]
pub(super) struct Cmap {
    table: Option<Span>,
    main: Option<Sub>,
    /// Offset of the format 14 subtable.
    uvs: Option<usize>,
}

/// A variation sequence's glyph.
pub(super) enum Variant {
    /// The character's usual glyph.
    Default,
    /// A glyph of its own.
    Glyph(GlyphId),
}

/// The most mappings [`Cmap::for_each`] reports.
const MAX_MAPPINGS: u32 = 1 << 21;

impl Cmap {
    pub(super) fn find(data: &[u8], table: Option<Span>) -> Cmap {
        let Some(span) = table else { return Cmap::default() };
        let t = Bytes(&data[span.start..span.start + span.len]);
        let mut best: Option<(u8, Sub)> = None;
        let mut uvs = None;
        for i in 0..t.u16(2).unwrap_or(0) as usize {
            let Some(r) = t.slice(4 + i * 8, 8) else { break };
            let (platform, encoding) = (r.u16(0).unwrap_or(0), r.u16(2).unwrap_or(0));
            let at = r.u32(4).unwrap_or(0) as usize;
            let Some(format) = t.u16(at) else { continue };
            if format == 14 && (platform, encoding) == (0, 5) {
                uvs.get_or_insert(at);
                continue;
            }
            if !matches!(format, 0 | 4 | 6 | 12 | 13) {
                continue;
            }
            let (rank, kind) = match (platform, encoding) {
                (3, 10) | (0, 4) | (0, 6) => (0, Kind::Unicode),
                (3, 1) | (0, 0..=3) => (1, Kind::Unicode),
                (3, 0) => (2, Kind::Symbol),
                (1, 0) => (3, Kind::MacRoman),
                _ => continue,
            };
            if best.is_none_or(|(r, _)| rank < r) {
                best = Some((rank, Sub { at, format, kind }));
            }
        }
        Cmap { table, main: best.map(|b| b.1), uvs }
    }

    fn bytes<'a>(&self, data: &'a [u8]) -> Option<Bytes<'a>> {
        self.table.map(|s| Bytes(&data[s.start..s.start + s.len]))
    }

    /// The glyph the subtable gives (possibly 0, or past the face's glyphs).
    pub(super) fn glyph(&self, data: &[u8], ch: char) -> Option<GlyphId> {
        let (t, sub) = (self.bytes(data)?, self.main?);
        let s = t.from(sub.at)?;
        match sub.kind {
            Kind::Unicode => lookup(s, sub.format, ch as u32),
            Kind::Symbol => {
                let c = ch as u32;
                match lookup(s, sub.format, c) {
                    Some(g) if g.0 != 0 => Some(g),
                    other if c <= 0xFF => lookup(s, sub.format, c + 0xF000).or(other),
                    other => other,
                }
            }
            Kind::MacRoman => lookup(s, sub.format, mac_roman_code(ch)? as u32),
        }
    }

    pub(super) fn variant(&self, data: &[u8], ch: char, selector: char) -> Option<Variant> {
        let s = self.bytes(data)?.from(self.uvs?)?;
        let (c, vs) = (ch as u32, selector as u32);
        let count = s.u32(6)? as usize;
        let rec = search(
            count,
            |i| {
                let r = s.slice(10 + i * 11, 11)?;
                Some((r.u24(0)?, r.u24(0)?))
            },
            vs,
        )?;
        let r = s.slice(10 + rec * 11, 11)?;
        let (default_at, own_at) = (r.u32(3)? as usize, r.u32(7)? as usize);
        if own_at != 0 {
            let m = s.from(own_at)?;
            let n = m.u32(0)? as usize;
            if let Some(i) = search(n, |i| m.u24(4 + i * 5).map(|u| (u, u)), c) {
                return Some(Variant::Glyph(GlyphId(m.u16(4 + i * 5 + 3)?)));
            }
        }
        if default_at != 0 {
            let d = s.from(default_at)?;
            let n = d.u32(0)? as usize;
            let found = search(n, |i| Some((d.u24(4 + i * 4)?, d.u24(4 + i * 4)? + d.u8(4 + i * 4 + 3)? as u32)), c);
            if found.is_some() {
                return Some(Variant::Default);
            }
        }
        None
    }

    pub(super) fn for_each(&self, data: &[u8], f: &mut dyn FnMut(char, GlyphId)) {
        let (Some(t), Some(sub)) = (self.bytes(data), self.main) else { return };
        let Some(s) = t.from(sub.at) else { return };
        let mut left = MAX_MAPPINGS;
        let mut emit = |code: u32, g: u32| {
            if left == 0 {
                return false;
            }
            left -= 1;
            let ch = match sub.kind {
                Kind::MacRoman if code <= 0xFF => Some(mac_roman_char(code as u8)),
                Kind::MacRoman => None,
                _ => char::from_u32(code),
            };
            if let (Some(ch), Ok(g)) = (ch, u16::try_from(g)) {
                f(ch, GlyphId(g));
            }
            true
        };
        match sub.format {
            0 => {
                for c in 0..256u32 {
                    if let Some(g) = s.u8(6 + c as usize) {
                        emit(c, g as u32);
                    }
                }
            }
            4 => {
                let seg_x2 = s.u16(6).unwrap_or(0) as usize;
                for i in 0..seg_x2 / 2 {
                    let (Some(end), Some(start)) = (s.u16(14 + i * 2), s.u16(16 + seg_x2 + i * 2)) else { break };
                    for c in start as u32..=end as u32 {
                        let Some(g) = format4_glyph(s, seg_x2, i, start, c) else { break };
                        if !emit(c, g as u32) {
                            return;
                        }
                    }
                }
            }
            6 => {
                let (first, count) = (s.u16(6).unwrap_or(0) as u32, s.u16(8).unwrap_or(0) as usize);
                for i in 0..count {
                    let Some(g) = s.u16(10 + i * 2) else { break };
                    emit(first + i as u32, g as u32);
                }
            }
            _ => {
                let n = s.u32(12).unwrap_or(0) as usize;
                for i in 0..n {
                    let Some(r) = s.slice(16 + i * 12, 12) else { break };
                    let (start, end, g) = (r.u32(0).unwrap_or(0), r.u32(4).unwrap_or(0), r.u32(8).unwrap_or(0));
                    for c in start..=end.min(0x10FFFF) {
                        let glyph = if sub.format == 12 { g.wrapping_add(c - start) } else { g };
                        if !emit(c, glyph) {
                            return;
                        }
                    }
                }
            }
        }
    }
}

/// The index `i < n` of the range `get(i) = (first, last)` holding `c`, the ranges sorted; by binary search.
fn search(n: usize, get: impl Fn(usize) -> Option<(u32, u32)>, c: u32) -> Option<usize> {
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let (first, last) = get(mid)?;
        if c < first {
            hi = mid;
        } else if c > last {
            lo = mid + 1;
        } else {
            return Some(mid);
        }
    }
    None
}

/// Segment `i`'s glyph for `c` (in the segment) in a format 4 subtable.
fn format4_glyph(s: Bytes<'_>, seg_x2: usize, i: usize, start: u16, c: u32) -> Option<u16> {
    let delta = s.u16(16 + seg_x2 * 2 + i * 2)?;
    let range_at = 16 + seg_x2 * 3 + i * 2;
    let range = s.u16(range_at)? as usize;
    if range == 0 {
        return Some((c as u16).wrapping_add(delta));
    }
    let g = s.u16(range_at + range + (c as usize - start as usize) * 2)?;
    Some(if g == 0 { 0 } else { g.wrapping_add(delta) })
}

fn lookup(s: Bytes<'_>, format: u16, c: u32) -> Option<GlyphId> {
    let g = match format {
        0 if c < 256 => s.u8(6 + c as usize)? as u32,
        4 if c <= 0xFFFF => {
            let seg_x2 = s.u16(6)? as usize;
            let i = search(seg_x2 / 2, |i| Some((s.u16(16 + seg_x2 + i * 2)? as u32, s.u16(14 + i * 2)? as u32)), c)?;
            format4_glyph(s, seg_x2, i, s.u16(16 + seg_x2 + i * 2)?, c)? as u32
        }
        6 => {
            let (first, count) = (s.u16(6)? as u32, s.u16(8)? as u32);
            if c < first || c - first >= count {
                return None;
            }
            s.u16(10 + (c - first) as usize * 2)? as u32
        }
        12 | 13 => {
            let n = s.u32(12)? as usize;
            let i = search(n, |i| Some((s.u32(16 + i * 12)?, s.u32(20 + i * 12)?)), c)?;
            let g = s.u32(24 + i * 12)?;
            if format == 12 {
                g.checked_add(c - s.u32(16 + i * 12)?)?
            } else {
                g
            }
        }
        _ => return None,
    };
    u16::try_from(g).ok().map(GlyphId)
}
