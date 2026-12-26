//! Time zone files (TZif, RFC 9636, versions 1 to 4): the table of a zone's changes, and the footer's rule for the
//! times after them. Written from the RFC; hostile files give an error, never a panic or a large allocation.

use super::posix_tz::{Offset, Rule, MAX_OFFSET};
use super::PlatformError;

/// A zone read from a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Table {
    /// When (seconds from 1970, UTC, ascending) each type starts.
    changes: Vec<(i64, u8)>,
    types: Vec<Offset>,
    /// The offset in force before the first change.
    early: u8,
    /// The rule after the last change.
    rule: Option<Rule>,
}

impl Table {
    pub fn at(&self, t: i64) -> &Offset {
        let n = self.changes.partition_point(|c| c.0 <= t);
        if n == self.changes.len() {
            if let Some(r) = &self.rule {
                return r.at(t);
            }
        }
        // (each index was checked, and there is at least one type)
        &self.types[if n == 0 { self.early } else { self.changes[n - 1].1 } as usize]
    }
}

fn bad(what: &str) -> PlatformError {
    PlatformError::new(crate::ErrorKind::Decode, format!("not a time zone file: {what}"))
}

struct Header {
    version: u8,
    isut: usize,
    isstd: usize,
    leap: usize,
    time: usize,
    typ: usize,
    chars: usize,
}

const HEADER: usize = 44;

fn header(b: &[u8]) -> Result<Header, PlatformError> {
    let h = b.get(..HEADER).ok_or_else(|| bad("it is cut short"))?;
    if &h[..4] != b"TZif" {
        return Err(bad("no TZif signature"));
    }
    let n = |i: usize| u32::from_be_bytes([h[20 + 4 * i], h[21 + 4 * i], h[22 + 4 * i], h[23 + 4 * i]]) as usize;
    Ok(Header { version: h[4], isut: n(0), isstd: n(1), leap: n(2), time: n(3), typ: n(4), chars: n(5) })
}

impl Header {
    /// The size of the data after the header, its times `w` bytes each.
    fn size(&self, w: usize) -> Option<usize> {
        [(self.time, w + 1), (self.typ, 6), (self.chars, 1), (self.leap, w + 4), (self.isstd, 1), (self.isut, 1)]
            .iter()
            .try_fold(0usize, |s, &(n, size)| s.checked_add(n.checked_mul(size)?))
    }
}

/// Reads a file's bytes.
pub(super) fn parse(b: &[u8]) -> Result<Table, PlatformError> {
    let short = || bad("it is cut short");
    let first = header(b)?;
    if first.version == 0 {
        let n = first.size(4).ok_or_else(short)?;
        let d = b[HEADER..].get(..n).ok_or_else(short)?;
        return block(&first, d, 4, None);
    }
    // from version 2 on, the 32-bit table is followed by a 64-bit one and the footer
    let skip = first.size(4).and_then(|n| n.checked_add(HEADER)).ok_or_else(short)?;
    let b = b.get(skip..).ok_or_else(short)?;
    let h = header(b)?;
    let n = h.size(8).ok_or_else(short)?;
    let d = b[HEADER..].get(..n).ok_or_else(short)?;
    let foot = b[HEADER + n..].strip_prefix(b"\n").ok_or_else(|| bad("no footer"))?;
    let end = foot.iter().position(|&c| c == b'\n').ok_or_else(|| bad("the footer does not end"))?;
    let text = std::str::from_utf8(&foot[..end]).map_err(|_| bad("the footer is not text"))?;
    let rule = if text.is_empty() { None } else { Some(Rule::parse(text)?) };
    block(&h, d, 8, rule)
}

/// The big-endian integer of `w` (4 or 8) bytes at the start of `b`.
fn int(b: &[u8], w: usize) -> i64 {
    let v = b[..w].iter().fold(0u64, |v, &x| v << 8 | u64::from(x));
    if w == 4 {
        i64::from(v as u32 as i32)
    } else {
        v as i64
    }
}

/// `d` is exactly the size the header gives.
fn block(h: &Header, d: &[u8], w: usize, rule: Option<Rule>) -> Result<Table, PlatformError> {
    if h.typ == 0 || h.typ > 256 || h.chars == 0 {
        return Err(bad("it has no offsets"));
    }
    let (times, d) = d.split_at(h.time * w);
    let (index, d) = d.split_at(h.time);
    let (typ, d) = d.split_at(h.typ * 6);
    let (chars, d) = d.split_at(h.chars);
    let leaps = &d[..h.leap * (w + 4)];

    let mut types = Vec::with_capacity(h.typ);
    for t in typ.chunks(6) {
        let seconds = int(t, 4) as i32;
        if seconds.unsigned_abs() > MAX_OFFSET as u32 {
            return Err(bad("an offset is too large"));
        }
        let name = chars.get(t[5] as usize..).ok_or_else(|| bad("a name is out of range"))?;
        let end = name.iter().position(|&c| c == 0).ok_or_else(|| bad("a name does not end"))?;
        if end > 32 || !name[..end].iter().all(|c| c.is_ascii_graphic()) {
            return Err(bad("a name is not text"));
        }
        let name = String::from_utf8_lossy(&name[..end]).into_owned();
        types.push(Offset { seconds, dst: t[4] != 0, name });
    }

    // "right/" zones count leap seconds, which times from 1970 do not: each change moves back by those before it
    let mut leap: Vec<(i64, i64)> = Vec::with_capacity(h.leap);
    for l in leaps.chunks(w + 4) {
        let at = int(l, w);
        if leap.last().is_some_and(|p| p.0 >= at) {
            return Err(bad("its leap seconds are out of order"));
        }
        leap.push((at, int(&l[w..], 4)));
    }
    let mut changes: Vec<(i64, u8)> = Vec::with_capacity(h.time);
    for (t, &i) in times.chunks(w).zip(index) {
        let mut at = int(t, w);
        if let Some(n) = leap.partition_point(|l| l.0 <= at).checked_sub(1) {
            at = at.saturating_sub(leap[n].1);
        }
        if i as usize >= types.len() {
            return Err(bad("a change has no offset"));
        }
        if changes.last().is_some_and(|p| p.0 >= at) {
            return Err(bad("its changes are out of order"));
        }
        changes.push((at, i));
    }
    // The RFC gives the first offset to the times before every change. Files of older systems can have summer time there,
    // for a zone whose first change is to it: the first standard time then, as glibc and Python read them.
    let early = types.iter().position(|t| !t.dst).unwrap_or(0) as u8; // (at most 256 types)
    Ok(Table { changes, types, early, rule })
}
