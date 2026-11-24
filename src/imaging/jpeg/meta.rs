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

/// The namespace that starts an extended XMP chunk (an APP1 segment).
pub(crate) const XMP_EXT_ID: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
/// The text key extended XMP is kept under.
pub(crate) const XMP_EXT_KEY: &str = "XML:com.adobe.xmp.extended";
/// The bytes before an extended XMP chunk's data: the namespace, the 32-digit GUID, the full length and the
/// chunk's offset (both 32-bit big-endian).
pub(crate) const XMP_EXT_HEAD: usize = 35 + 32 + 8;

/// The GUID a main XMP packet's `xmpNote:HasExtendedXMP` gives (as an attribute or an element), and where it is.
pub(crate) fn extended_guid(xmp: &str) -> Option<(usize, &str)> {
    let at = xmp.find("HasExtendedXMP")? + "HasExtendedXMP".len();
    let rest = &xmp[at..];
    let skip = rest.find(|c: char| c.is_ascii_hexdigit())?;
    // only an `=` with a quote, or the end of an element's start tag, between the name and the value
    if !rest[..skip].chars().all(|c| matches!(c, '=' | '"' | '\'' | '>' | ' ' | '\t' | '\n' | '\r')) {
        return None;
    }
    let start = at + skip;
    let guid = xmp.get(start..start + 32)?;
    guid.bytes().all(|b| b.is_ascii_hexdigit()).then_some((start, guid))
}

/// Puts extended XMP back together (XMP part 3): the APP1 chunks among `segments` whose GUID is the main packet's
/// `xmpNote:HasExtendedXMP`, of one full length, covering it exactly once, whose MD5 is the GUID and which is
/// UTF-8. Returns the text and the indices of the segments used; `None` leaves everything as it is.
pub(crate) fn assemble_extended(main: &str, segments: &[crate::imaging::RawSegment]) -> Option<(String, Vec<usize>)> {
    let (_, guid) = extended_guid(main)?;
    let mut parts: Vec<(usize, u32, u32)> = Vec::new();
    for (i, s) in segments.iter().enumerate() {
        let d = &s.data;
        if s.marker == 0xE1 && d.len() >= XMP_EXT_HEAD && d.starts_with(XMP_EXT_ID) && &d[35..67] == guid.as_bytes() {
            let full = u32::from_be_bytes([d[67], d[68], d[69], d[70]]);
            let off = u32::from_be_bytes([d[71], d[72], d[73], d[74]]);
            parts.push((i, full, off));
        }
    }
    let full = parts.first()?.1;
    if parts.iter().any(|p| p.1 != full) {
        return None;
    }
    let mut order = parts.clone();
    order.sort_by_key(|p| p.2);
    let mut data = Vec::new();
    data.try_reserve_exact(full as usize).ok()?;
    for &(i, _, off) in &order {
        if off as usize != data.len() {
            return None;
        }
        data.extend_from_slice(&segments[i].data[XMP_EXT_HEAD..]);
    }
    if data.len() != full as usize || !super::super::md5::hex_upper(&data).eq_ignore_ascii_case(guid) {
        return None;
    }
    let text = String::from_utf8(data).ok()?;
    Some((text, parts.into_iter().map(|p| p.0).collect()))
}
