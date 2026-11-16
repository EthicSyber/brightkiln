//! The `ALPH` chunk: its header byte, raw or VP8L-compressed alpha (the stream's green channel), and the
//! horizontal, vertical and gradient unfilters as libwebp applies them. The pre-processing bits only say how
//! the encoder quantized the levels; they change nothing here.

use super::riff::Chunk;
use super::transform;
use super::vp8::alloc;
use super::vp8l;
use crate::imaging::{ImagingError, Limits};

/// A decoded alpha plane.
pub(crate) struct Alpha {
    /// `width * height` levels; rows not decoded (after damage) are opaque.
    pub(crate) plane: Vec<u8>,
    /// The damage that stopped decoding, if any.
    pub(crate) damage: Option<ImagingError>,
}

/// Decodes the alpha of a `w` x `h` image. A bad header byte is an error; damage in the levels is returned in
/// [`Alpha::damage`], with the rows decoded before it kept.
pub(crate) fn decode(
    c: &Chunk,
    w: u32,
    h: u32,
    limits: &Limits,
    strict: bool,
    warnings: &mut Vec<ImagingError>,
) -> Result<Alpha, ImagingError> {
    let d = c.data;
    let at = c.data_at();
    if d.len() <= 1 {
        return Err(ImagingError::format("ALPH chunk is too short").at(at));
    }
    let method = d[0] & 3;
    let filter = (d[0] >> 2) & 3;
    let pre = (d[0] >> 4) & 3;
    if method > 1 || pre > 1 || d[0] >> 6 != 0 {
        return Err(ImagingError::format(format!("ALPH header byte {:#04X} is not valid", d[0])).at(at));
    }
    let (wu, n) = (w as usize, w as usize * h as usize);
    let (mut plane, rows, damage) = if method == 0 {
        let mut plane = alloc(n, at)?;
        let have = (d.len() - 1).min(n) / wu;
        plane[..have * wu].copy_from_slice(&d[1..1 + have * wu]);
        let damage = if d.len() - 1 < n {
            Some(ImagingError::format("ALPH data ends early").at(at + d.len() as u64))
        } else {
            None
        };
        (plane, have, damage)
    } else {
        let mut img = match vp8l::stream(&d[1..], at + 1, w, h, limits, strict, warnings) {
            Ok(img) => img,
            Err(e) if e.kind == crate::imaging::ErrorKind::Format => {
                return Ok(Alpha { plane: opaque(n, at)?, damage: Some(e) });
            }
            Err(e) => return Err(e),
        };
        let damage = img.damage.take();
        let (plane, rows) = transform::plane(img)?;
        (plane, rows as usize, damage)
    };
    unfilter(&mut plane, wu, rows, filter);
    plane[rows * wu..].fill(255);
    Ok(Alpha { plane, damage })
}

fn opaque(n: usize, at: u64) -> Result<Vec<u8>, ImagingError> {
    let mut v = alloc(n, at)?;
    v.fill(255);
    Ok(v)
}

/// libwebp's gradient predictor.
fn gradient(a: u8, b: u8, c: u8) -> u8 {
    (a as i32 + b as i32 - c as i32).clamp(0, 255) as u8
}

/// Undoes the filter on the first `rows` rows, in place.
fn unfilter(p: &mut [u8], w: usize, rows: usize, filter: u8) {
    if filter == 0 || rows == 0 {
        return;
    }
    // the first row: horizontal from 0 for every filter
    let mut pred = 0u8;
    for v in &mut p[..w] {
        *v = v.wrapping_add(pred);
        pred = *v;
    }
    for y in 1..rows {
        let (done, cur) = p.split_at_mut(y * w);
        let prev = &done[(y - 1) * w..];
        let cur = &mut cur[..w];
        match filter {
            1 => {
                let mut pred = prev[0];
                for v in cur.iter_mut() {
                    *v = v.wrapping_add(pred);
                    pred = *v;
                }
            }
            2 => {
                for (v, &t) in cur.iter_mut().zip(prev) {
                    *v = v.wrapping_add(t);
                }
            }
            _ => {
                let (mut left, mut top_left) = (prev[0], prev[0]);
                for (v, &top) in cur.iter_mut().zip(prev) {
                    left = v.wrapping_add(gradient(left, top, top_left));
                    top_left = top;
                    *v = left;
                }
            }
        }
    }
}
