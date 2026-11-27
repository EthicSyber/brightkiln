//! A channel's samples: raw, run-length (PackBits rows), ZIP, or ZIP with each row's differences (8 and 16 bits).
//! Planes come out as the file stores samples (big-endian), `row_bytes` per row.

use crate::compress::{Format as Wrap, InflateOptions, Inflater, Limits, Status};
use crate::imaging::raster::alloc_zeroed;
use crate::imaging::tiff::packbits;
use crate::imaging::ImagingError;

/// Bytes per row of `w` samples of `depth` bits.
pub(crate) fn row_bytes(w: u32, depth: u16) -> u64 {
    match depth {
        1 => (w as u64).div_ceil(8),
        d => w as u64 * (d as u64 / 8),
    }
}

/// A decoded plane, and the damage found (the plane then holds what was read, the rest zero).
pub(crate) struct Plane {
    pub(crate) data: Vec<u8>,
    pub(crate) damage: Option<ImagingError>,
    /// Problems that do not lose samples (data longer than needed): warnings, or errors under `strict`.
    pub(crate) soft: Option<ImagingError>,
}

fn damaged(data: Vec<u8>, msg: &str, at: usize) -> Plane {
    Plane { data, damage: Some(ImagingError::format(msg.to_string()).at(at as u64)), soft: None }
}

/// Decodes the first `rows` of the `total` rows of `w` samples in `d` (its compression field first, at file offset
/// `at`; the flattened image's channels are one after another, so it may need only the first few). `psb` makes
/// run-length row counts 4 bytes.
pub(crate) fn decode(
    d: &[u8],
    at: usize,
    w: u32,
    (rows, total): (u32, u32),
    depth: u16,
    psb: bool,
) -> Result<Plane, ImagingError> {
    let whole = rows == total;
    let rb = row_bytes(w, depth);
    let size = rb * rows as u64;
    let size = usize::try_from(size).map_err(|_| ImagingError::limit("a channel is too large"))?;
    let mut out = alloc_zeroed(size)?;
    if size == 0 {
        return Ok(Plane { data: out, damage: None, soft: None });
    }
    if d.len() < 2 {
        return Ok(damaged(out, "a channel's data is missing", at));
    }
    let comp = u16::from_be_bytes([d[0], d[1]]);
    let body = &d[2..];
    let at = at + 2;
    let rb = rb as usize;
    match comp {
        0 => {
            let n = body.len().min(size);
            out[..n].copy_from_slice(&body[..n]);
            if n < size {
                return Ok(damaged(out, "a channel's raw data is cut short", at + n));
            }
            let soft = (whole && body.len() > size)
                .then(|| ImagingError::format("a channel's raw data is longer than its pixels").at((at + size) as u64));
            Ok(Plane { data: out, damage: None, soft })
        }
        1 => Ok(rle(body, at, out, rb, (rows, total), psb)),
        2 | 3 => {
            let mut p = zip(body, at, &mut out);
            if !whole && matches!(p, Some(Ok(_))) {
                p = None;
            }
            if comp == 3 && p.is_none() {
                match depth {
                    8 => {
                        for row in out.chunks_mut(rb) {
                            for i in 1..row.len() {
                                row[i] = row[i].wrapping_add(row[i - 1]);
                            }
                        }
                    }
                    16 => {
                        for row in out.chunks_mut(rb) {
                            let mut prev = 0u16;
                            for s in row.as_chunks_mut::<2>().0 {
                                let v = u16::from_be_bytes([s[0], s[1]]).wrapping_add(prev);
                                s.copy_from_slice(&v.to_be_bytes());
                                prev = v;
                            }
                        }
                    }
                    _ => {
                        p = Some(Err(ImagingError::format(format!(
                            "ZIP with prediction at {depth} bits per sample is not supported"
                        ))
                        .at(at as u64 - 2)))
                    }
                }
            }
            match p {
                None => Ok(Plane { data: out, damage: None, soft: None }),
                Some(Ok(soft)) => Ok(Plane { data: out, damage: None, soft: Some(soft) }),
                Some(Err(e)) if e.kind == crate::imaging::ErrorKind::Limit => Err(e),
                Some(Err(e)) => Ok(Plane { data: out, damage: Some(e), soft: None }),
            }
        }
        c => Err(ImagingError::format(format!("unknown channel compression {c}")).at(at as u64 - 2)),
    }
}

/// Run-length rows: the byte count of every row, then the rows.
fn rle(body: &[u8], at: usize, out: Vec<u8>, rb: usize, (rows, total): (u32, u32), psb: bool) -> Plane {
    let cw = if psb { 4 } else { 2 };
    let head = total as usize * cw;
    if body.len() < head {
        return damaged(out, "a channel's run-length row counts are cut short", at);
    }
    let mut out = out;
    let mut pos = head;
    let mut soft = None;
    for y in 0..rows as usize {
        let c = &body[y * cw..y * cw + cw];
        let n = if psb {
            u32::from_be_bytes([c[0], c[1], c[2], c[3]]) as usize
        } else {
            u16::from_be_bytes([c[0], c[1]]) as usize
        };
        let row = &mut out[y * rb..(y + 1) * rb];
        let avail = body.len() - pos;
        let src = &body[pos..pos + n.min(avail)];
        let (written, err) = packbits(src, row);
        if let Some((msg, i)) = err {
            return damaged(out, &msg, at + pos + i);
        }
        if written < rb {
            let what = if n > avail { "a channel's run-length data is cut short" } else { "a run-length row is short" };
            return damaged(out, what, at + pos);
        }
        if soft.is_none() && !fits(src, rb) {
            soft = Some(ImagingError::format("a run-length row holds more than its pixels").at((at + pos) as u64));
        }
        pos += n.min(avail);
    }
    if soft.is_none() && rows == total && pos < body.len() {
        soft = Some(ImagingError::format("a channel's run-length data is longer than its rows").at((at + pos) as u64));
    }
    Plane { data: out, damage: None, soft }
}

/// Whether PackBits data decodes to exactly `n` bytes using all of it.
fn fits(src: &[u8], n: usize) -> bool {
    let (mut i, mut o) = (0, 0);
    while i < src.len() {
        let c = src[i] as i8;
        i += 1;
        if c >= 0 {
            i += c as usize + 1;
            o += c as usize + 1;
        } else if c != -128 {
            i += 1;
            o += (1 - c as isize) as usize;
        }
    }
    i == src.len() && o == n
}

/// Inflates a zlib stream into exactly `out`; `None` when it fits exactly, `Some(Ok(warning))` for data past the
/// pixels, `Some(Err(damage))` otherwise.
fn zip(body: &[u8], at: usize, out: &mut [u8]) -> Option<Result<ImagingError, ImagingError>> {
    let opts = InflateOptions {
        limits: Limits { max_output: out.len() as u64 + 1, ..Limits::default() },
        ..InflateOptions::new(Wrap::Zlib)
    };
    let mut inf = Inflater::new(&opts);
    let p = match inf.decompress(body, out) {
        Ok(p) => p,
        Err(e) => return Some(Err(ImagingError::format(format!("a channel's ZIP data: {}", e.message)).at(at as u64))),
    };
    match p.status {
        Status::Done if p.written == out.len() => (p.consumed < body.len())
            .then(|| Ok(ImagingError::format("bytes after a channel's ZIP data").at(at as u64))),
        Status::Done | Status::NeedInput => {
            Some(Err(ImagingError::format("a channel's ZIP data is cut short").at((at + p.consumed) as u64)))
        }
        Status::OutputFull => {
            let mut one = [0u8; 1];
            match inf.decompress(&body[p.consumed..], &mut one) {
                Ok(q) if q.written > 0 => {
                    Some(Ok(ImagingError::format("a channel's ZIP data holds more than its pixels").at(at as u64)))
                }
                Ok(q) if q.status == Status::Done => None,
                Ok(_) => Some(Err(ImagingError::format("a channel's ZIP data is cut short").at(at as u64))),
                Err(e) => Some(Err(ImagingError::format(format!("a channel's ZIP data: {}", e.message)).at(at as u64))),
            }
        }
    }
}
