//! Small readers for JPEG metadata: EXIF resolution, text decoding.

use crate::imaging::{Density, DensityUnit};

/// Whether `b` starts like TIFF-structured EXIF data.
pub(crate) fn exif_ok(b: &[u8]) -> bool {
    b.starts_with(&[b'I', b'I', 42, 0]) || b.starts_with(&[b'M', b'M', 0, 42])
}

/// The resolution in IFD0 of EXIF data (no "Exif" prefix): XResolution, YResolution and ResolutionUnit (2 inch,
/// the default; 3 centimetre; 1 no unit). Rationals are rounded to whole numbers; centimetres become metres.
pub(crate) fn exif_density(t: &[u8]) -> Option<Density> {
    let big = match t.get(0..4)? {
        [b'I', b'I', 42, 0] => false,
        [b'M', b'M', 0, 42] => true,
        _ => return None,
    };
    let r16 = |o: usize| -> Option<u16> {
        let s = t.get(o..o.checked_add(2)?)?;
        Some(if big { u16::from_be_bytes([s[0], s[1]]) } else { u16::from_le_bytes([s[0], s[1]]) })
    };
    let r32 = |o: usize| -> Option<u32> {
        let s = t.get(o..o.checked_add(4)?)?;
        let a = [s[0], s[1], s[2], s[3]];
        Some(if big { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) })
    };
    let ifd = r32(4)? as usize;
    let n = r16(ifd)? as usize;
    let (mut x, mut y, mut unit) = (None, None, 2u16);
    for i in 0..n {
        let e = ifd.checked_add(2 + 12 * i)?;
        let (tag, typ, count) = (r16(e)?, r16(e + 2)?, r32(e + 4)?);
        match tag {
            0x011A | 0x011B if typ == 5 && count == 1 => {
                let at = r32(e + 8)? as usize;
                let (num, den) = (r32(at)? as u64, r32(at.checked_add(4)?)? as u64);
                if den == 0 {
                    return None;
                }
                let v = (num, den);
                if tag == 0x011A {
                    x = Some(v);
                } else {
                    y = Some(v);
                }
            }
            0x0128 if typ == 3 && count == 1 => unit = r16(e + 8)?,
            _ => {}
        }
    }
    let (x, y) = (x?, y?);
    let (mul, unit) = match unit {
        1 => (1, DensityUnit::Unknown),
        2 => (1, DensityUnit::Inch),
        3 => (100, DensityUnit::Meter),
        _ => return None,
    };
    let round = |(num, den): (u64, u64)| (num * mul + den / 2) / den;
    let (dx, dy) = (round(x), round(y));
    if dx == 0 || dy == 0 || dx > u32::MAX as u64 || dy > u32::MAX as u64 {
        return None;
    }
    Some(Density { x: dx as u32, y: dy as u32, unit })
}

/// Text from bytes: UTF-8 when valid, otherwise Latin-1. A trailing zero byte is dropped.
pub(crate) fn text(b: &[u8]) -> String {
    let b = b.strip_suffix(&[0]).unwrap_or(b);
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}
