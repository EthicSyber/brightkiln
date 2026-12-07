//! Kerning: GPOS pair adjustment (lookup type 2, through extension lookups) or the `kern` table (format 0); see
//! the module's "Kerning" for the rules.

use super::read::Bytes;
use super::Kerning;

/// Where a face's kerning comes from.
#[derive(Default)]
pub(super) enum Source {
    #[default]
    None,
    /// GPOS (where it is in the file): each `kern` lookup's pair adjustment subtables (their offsets in GPOS), in
    /// lookup order.
    Gpos((usize, usize), Vec<Vec<usize>>),
    /// `kern` (where it is in the file): each format 0 subtable that counts (horizontal, not minimum, not
    /// cross-stream): where its pairs start in `kern`, how many, and whether it replaces what came before.
    Kern((usize, usize), Vec<(usize, usize, bool)>),
}

/// The most lookups and subtables read.
const MAX_LOOKUPS: usize = 4096;
const MAX_SUBTABLES: usize = 65_536;

fn tag_of(b: Bytes<'_>, at: usize) -> Option<[u8; 4]> {
    b.slice(at, 4).map(|s| [s.0[0], s.0[1], s.0[2], s.0[3]])
}

/// Which GPOS script a face's kerning is read from.
#[derive(Clone, Copy)]
pub(super) enum Want<'a> {
    /// `latn`, else DFLT, else the first script listed.
    Default,
    /// The first of these tags the face lists, else DFLT (and no other).
    Tags(&'a [[u8; 4]]),
}

impl Source {
    /// The source of a face's kerning: GPOS's `kern` feature when the script wanted (by its default language
    /// system) lists one, else the `kern` table.
    pub(super) fn find(
        data: &[u8],
        gpos: Option<(usize, usize)>,
        kern: Option<(usize, usize)>,
        want: Want<'_>,
    ) -> Source {
        if let Some((start, len)) = gpos {
            let lookups = gpos_lookups(Bytes(&data[start..start + len]), want);
            if !lookups.is_empty() {
                return Source::Gpos((start, len), lookups);
            }
        }
        if let Some((start, len)) = kern {
            let subtables = kern_subtables(Bytes(&data[start..start + len]));
            if !subtables.is_empty() {
                return Source::Kern((start, len), subtables);
            }
        }
        Source::None
    }

    pub(super) fn kerning(&self, data: &[u8], first: u16, second: u16) -> Kerning {
        let table = |(start, len): (usize, usize)| Bytes(&data[start..start + len]);
        let mut k = Kerning::default();
        match self {
            Source::None => {}
            Source::Gpos(at, lookups) => {
                let d = table(*at);
                for lookup in lookups {
                    for &at in lookup {
                        if let Some([a, b, c]) = pair(d, at, first, second) {
                            k.left_advance = k.left_advance.wrapping_add(a);
                            k.right_offset = k.right_offset.wrapping_add(b);
                            k.right_advance = k.right_advance.wrapping_add(c);
                            break;
                        }
                    }
                }
            }
            Source::Kern(at, subtables) => {
                let d = table(*at);
                for &(at, n, replace) in subtables {
                    if let Some(v) = kern_pair(d, at, n, first, second) {
                        k.left_advance = if replace { v } else { k.left_advance.wrapping_add(v) };
                    }
                }
            }
        }
        k
    }
}

/// GPOS's `kern` lookups for the script wanted: their pair adjustment subtables, in lookup order (each lookup
/// once).
fn gpos_lookups(g: Bytes<'_>, want: Want<'_>) -> Vec<Vec<usize>> {
    let read = || -> Option<Vec<Vec<usize>>> {
        let (scripts, features, lookups) = (g.u16(4)? as usize, g.u16(6)? as usize, g.u16(8)? as usize);
        let sl = g.from(scripts)?;
        let n = sl.u16(0)? as usize;
        let record =
            |i: usize| -> Option<([u8; 4], usize)> { Some((tag_of(sl, 2 + i * 6)?, sl.u16(6 + i * 6)? as usize)) };
        let langsys = |script: usize| -> Option<Bytes<'_>> {
            let s = sl.from(script)?;
            match s.u16(0)? as usize {
                0 => None,
                o => s.from(o),
            }
        };
        let records: Vec<([u8; 4], usize)> = (0..n).filter_map(record).collect();
        let find = |tags: &[[u8; 4]]| tags.iter().find_map(|want| records.iter().find(|(t, _)| t == want));
        let script = match want {
            Want::Default => find(&[*b"latn", *b"DFLT"]).or(records.first())?,
            Want::Tags(tags) => find(tags).or_else(|| find(&[*b"DFLT"]))?,
        };
        let chosen = langsys(script.1);
        let ls = chosen?;
        let fl = g.from(features)?;
        let feature_count = fl.u16(0)? as usize;
        let mut indices: Vec<u16> = Vec::new();
        let required = ls.u16(2)?;
        let count = ls.u16(4)? as usize;
        let listed = (0..count).filter_map(|i| ls.u16(6 + i * 2));
        for f in std::iter::once(required).filter(|&r| r != 0xFFFF).chain(listed) {
            let f = f as usize;
            if f >= feature_count || tag_of(fl, 2 + f * 6)? != *b"kern" {
                continue;
            }
            let feature = fl.from(fl.u16(6 + f * 6)? as usize)?;
            let n = feature.u16(2)? as usize;
            indices.extend((0..n).filter_map(|i| feature.u16(4 + i * 2)));
        }
        indices.sort_unstable();
        indices.dedup();
        let ll = g.from(lookups)?;
        let lookup_count = ll.u16(0)? as usize;
        let mut out = Vec::new();
        let mut total = 0;
        for &i in indices.iter().take(MAX_LOOKUPS) {
            let i = i as usize;
            if i >= lookup_count {
                continue;
            }
            let Some(lo) = ll.u16(2 + i * 2) else { continue };
            let Some(lookup) = ll.from(lo as usize) else { continue };
            let (Some(kind), Some(n)) = (lookup.u16(0), lookup.u16(4)) else { continue };
            let lookup_at = lookups + lo as usize;
            let mut subtables = Vec::new();
            for s in 0..n as usize {
                let Some(so) = lookup.u16(6 + s * 2) else { break };
                let at = lookup_at + so as usize;
                let at = match kind {
                    2 => at,
                    9 => {
                        // Extension: format 1, the lookup type, a 32-bit offset from the extension subtable.
                        match g.from(at).and_then(|e| Some((e.u16(0)?, e.u16(2)?, e.u32(4)?))) {
                            Some((1, 2, off)) => at + off as usize,
                            _ => continue,
                        }
                    }
                    _ => break,
                };
                subtables.push(at);
                total += 1;
                if total >= MAX_SUBTABLES {
                    break;
                }
            }
            if !subtables.is_empty() {
                out.push(subtables);
            }
            if total >= MAX_SUBTABLES {
                break;
            }
        }
        Some(out)
    };
    read().unwrap_or_default()
}

/// The index of a glyph in a coverage table.
fn coverage(c: Bytes<'_>, g: u16) -> Option<usize> {
    match c.u16(0)? {
        1 => {
            let n = c.u16(2)? as usize;
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let v = c.u16(4 + mid * 2)?;
                match v.cmp(&g) {
                    std::cmp::Ordering::Less => lo = mid + 1,
                    std::cmp::Ordering::Greater => hi = mid,
                    std::cmp::Ordering::Equal => return Some(mid),
                }
            }
            None
        }
        2 => {
            let n = c.u16(2)? as usize;
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let r = 4 + mid * 6;
                let (start, end) = (c.u16(r)?, c.u16(r + 2)?);
                if g < start {
                    hi = mid;
                } else if g > end {
                    lo = mid + 1;
                } else {
                    return Some((c.u16(r + 4)? as usize).wrapping_add((g - start) as usize));
                }
            }
            None
        }
        _ => None,
    }
}

/// A glyph's class in a class definition (0 when not listed).
fn class(c: Option<Bytes<'_>>, g: u16) -> u16 {
    let read = || -> Option<u16> {
        let c = c?;
        match c.u16(0)? {
            1 => {
                let (start, n) = (c.u16(2)?, c.u16(4)?);
                let i = g.checked_sub(start)?;
                if i >= n {
                    return None;
                }
                c.u16(6 + i as usize * 2)
            }
            2 => {
                let n = c.u16(2)? as usize;
                let (mut lo, mut hi) = (0, n);
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    let r = 4 + mid * 6;
                    let (start, end) = (c.u16(r)?, c.u16(r + 2)?);
                    if g < start {
                        hi = mid;
                    } else if g > end {
                        lo = mid + 1;
                    } else {
                        return c.u16(r + 4);
                    }
                }
                None
            }
            _ => None,
        }
    };
    read().unwrap_or(0)
}

/// The size of a value record of this format.
fn value_size(format: u16) -> usize {
    (format & 0xFF).count_ones() as usize * 2
}

/// A value record's x placement and x advance.
fn value(v: Bytes<'_>, at: usize, format: u16) -> (i32, i32) {
    let field = |bit: u16| -> i32 {
        if format & bit == 0 {
            return 0;
        }
        let before = (format & (bit - 1) & 0xFF).count_ones() as usize * 2;
        v.i16(at + before).unwrap_or(0) as i32
    };
    (field(0x1), field(0x4))
}

/// A pair adjustment subtable's values for the pair: `[first's x advance, second's x placement, second's x
/// advance]`, or `None` when the subtable does not apply (the next one is tried).
fn pair(d: Bytes<'_>, at: usize, first: u16, second: u16) -> Option<[i32; 3]> {
    let s = d.from(at)?;
    let format = s.u16(0)?;
    let cov = s.from(s.u16(2)? as usize)?;
    let ci = coverage(cov, first)?;
    let (f1, f2) = (s.u16(4)?, s.u16(6)?);
    let (n1, n2) = (value_size(f1), value_size(f2));
    match format {
        1 => {
            let sets = s.u16(8)? as usize;
            if ci >= sets {
                return None;
            }
            let set = s.from(s.u16(10 + ci * 2)? as usize)?;
            let count = set.u16(0)? as usize;
            let rec = 2 + n1 + n2;
            let (mut lo, mut hi) = (0, count);
            while lo < hi {
                let mid = (lo + hi) / 2;
                let r = 2 + mid * rec;
                let g = set.u16(r)?;
                match g.cmp(&second) {
                    std::cmp::Ordering::Less => lo = mid + 1,
                    std::cmp::Ordering::Greater => hi = mid,
                    std::cmp::Ordering::Equal => {
                        let (_, a) = value(set, r + 2, f1);
                        let (p, b) = value(set, r + 2 + n1, f2);
                        return Some([a, p, b]);
                    }
                }
            }
            None
        }
        2 => {
            let cd1 = s.from(s.u16(8)? as usize);
            let cd2 = s.from(s.u16(10)? as usize);
            let (c1n, c2n) = (s.u16(12)? as usize, s.u16(14)? as usize);
            let (c1, c2) = (class(cd1, first) as usize, class(cd2, second) as usize);
            if c1 >= c1n || c2 >= c2n {
                return None;
            }
            let r = 16 + (c1 * c2n + c2) * (n1 + n2);
            let (_, a) = value(s, r, f1);
            let (p, b) = value(s, r + n1, f2);
            Some([a, p, b])
        }
        _ => None,
    }
}

/// The `kern` table's format 0 subtables that count, as `(pairs start, pair count, replaces)`.
fn kern_subtables(k: Bytes<'_>) -> Vec<(usize, usize, bool)> {
    let mut out = Vec::new();
    let Some(version) = k.u16(0) else { return out };
    if version == 0 {
        // Microsoft: version, count; each subtable: version, length, format (high byte), coverage (low byte).
        let n = k.u16(2).unwrap_or(0) as usize;
        let mut at = 4;
        for _ in 0..n {
            let (Some(len), Some(cov)) = (k.u16(at + 2), k.u16(at + 4)) else { break };
            let (format, flags) = (cov >> 8, cov & 0xFF);
            if format == 0 && flags & 1 != 0 && flags & 0x6 == 0 {
                if let Some(pairs) = k.u16(at + 6) {
                    out.push((at + 14, pairs as usize, flags & 0x8 != 0));
                }
            }
            if len < 6 {
                break;
            }
            at += len as usize;
        }
    } else if k.u32(0) == Some(0x0001_0000) {
        // Apple: version 1.0, count; each subtable: length (32 bits), coverage (flags high, format low), tuple index.
        let n = k.u32(4).unwrap_or(0) as usize;
        let mut at = 8;
        for _ in 0..n.min(MAX_SUBTABLES) {
            let (Some(len), Some(cov)) = (k.u32(at), k.u16(at + 4)) else { break };
            let (flags, format) = (cov >> 8, cov & 0xFF);
            if format == 0 && flags & 0xE0 == 0 {
                if let Some(pairs) = k.u16(at + 8) {
                    out.push((at + 16, pairs as usize, false));
                }
            }
            if len < 8 {
                break;
            }
            at = match at.checked_add(len as usize) {
                Some(a) => a,
                None => break,
            };
        }
    }
    out
}

/// A pair's value in a format 0 subtable (pairs sorted by first then second glyph).
fn kern_pair(d: Bytes<'_>, at: usize, n: usize, first: u16, second: u16) -> Option<i32> {
    let key = (first as u32) << 16 | second as u32;
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let r = at.checked_add(mid * 6)?;
        let k = d.u32(r)?;
        match k.cmp(&key) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => return d.i16(r + 4).map(|v| v as i32),
        }
    }
    None
}
