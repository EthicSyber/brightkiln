//! A page's metadata: ICC, XMP, text, date, resolution, orientation and the EXIF and GPS directories (rebuilt as
//! a standalone EXIF block).

use super::super::{
    Density, DensityUnit, IccProfile, ImageMeta, ImagingError, Orientation, Raster, TextEntry, Timestamp,
};
use super::ifd::{self, tag, Bytes, Entry, Ifd};
use super::{soft, DecodeOptions};

/// The text key XMP is kept under (as for PNG and JPEG).
const XMP_KEY: &str = "XML:com.adobe.xmp";

/// Reads the metadata and turns the raster as the orientation says (when asked).
pub(super) fn read(
    r: &Bytes,
    d: &Ifd,
    mut raster: Raster,
    opts: &DecodeOptions,
    warnings: &mut Vec<ImagingError>,
) -> Result<(Raster, ImageMeta), ImagingError> {
    let mut m = ImageMeta::default();
    let mut used = 0u64;
    let mut budget = |n: usize, at: u64| -> Result<(), ImagingError> {
        used += n as u64;
        if used > opts.limits.max_metadata {
            return Err(ImagingError::limit("metadata is larger than the limits allow").at(at));
        }
        Ok(())
    };

    // the resolution: small, always kept
    if let (Some(xe), Some(ye)) = (d.get(tag::X_RES), d.get(tag::Y_RES)) {
        match (r.rational(xe), r.rational(ye)) {
            (Ok(x), Ok(y)) => {
                let unit = match d.get(tag::RES_UNIT).map(|e| r.uint(e)) {
                    None => Ok(2),
                    Some(v) => v,
                };
                m.density = density(x, y, unit.unwrap_or(0));
                if m.density.is_none() {
                    soft(opts.strict, warnings, ImagingError::format("TIFF resolution is not usable").at(xe.at))?;
                }
            }
            (Err(e), _) | (_, Err(e)) => soft(opts.strict, warnings, e)?,
        }
    }

    // orientation
    let mut orientation = Orientation::Normal;
    if let Some(e) = d.get(tag::ORIENTATION) {
        match r.uint(e).ok().and_then(|v| u16::try_from(v).ok()).and_then(Orientation::from_exif) {
            Some(o) => orientation = o,
            None => soft(opts.strict, warnings, ImagingError::format("TIFF Orientation value is not 1 to 8").at(e.at))?,
        }
    }
    let applied = opts.apply_orientation && orientation != Orientation::Normal;
    if applied {
        raster = raster.orient(orientation)?;
        m.orientation = Orientation::Normal;
    } else {
        m.orientation = orientation;
    }

    if !opts.keep_metadata {
        return Ok((raster, m));
    }

    if let Some(e) = d.get(tag::ICC) {
        match r.value(e) {
            Ok(v) if !v.is_empty() => {
                budget(v.len(), e.at)?;
                m.icc = Some(IccProfile { name: String::new(), data: v.to_vec() });
            }
            Ok(_) => {}
            Err(e) => soft(opts.strict, warnings, e)?,
        }
    }
    for (t, key) in [
        (tag::DESCRIPTION, "Description"),
        (tag::ARTIST, "Author"),
        (tag::SOFTWARE, "Software"),
        (tag::COPYRIGHT, "Copyright"),
    ] {
        let Some(e) = d.get(t) else { continue };
        match r.value(e) {
            Ok(v) => {
                let s = text(v);
                if !s.is_empty() {
                    budget(s.len(), e.at)?;
                    m.text.push(TextEntry::new(key, s));
                }
            }
            Err(e) => soft(opts.strict, warnings, e)?,
        }
    }
    if let Some(e) = d.get(tag::XMP) {
        match r.value(e) {
            Ok(v) => {
                budget(v.len(), e.at)?;
                let v = v.strip_suffix(&[0]).unwrap_or(v);
                match std::str::from_utf8(v) {
                    Ok(s) => {
                        let mut t = TextEntry::new(XMP_KEY, s);
                        t.kind = super::super::TextKind::Utf8;
                        m.text.push(t);
                    }
                    Err(_) => {
                        soft(opts.strict, warnings, ImagingError::format("TIFF XMP packet is not UTF-8").at(e.at))?
                    }
                }
            }
            Err(e) => soft(opts.strict, warnings, e)?,
        }
    }
    if let Some(e) = d.get(tag::DATE_TIME) {
        match r.value(e).ok().and_then(|v| timestamp(&text(v))) {
            Some(t) => m.modified = Some(t),
            None => soft(opts.strict, warnings, ImagingError::format("TIFF DateTime is not a date").at(e.at))?,
        }
    }
    if d.get(tag::EXIF_IFD).is_some() || d.get(tag::GPS_IFD).is_some() {
        match exif(r, d, if applied { Orientation::Normal } else { orientation }) {
            Ok(b) => {
                budget(b.len(), d.offset)?;
                m.exif = Some(b);
            }
            Err(e) => soft(opts.strict, warnings, e)?,
        }
    }
    Ok((raster, m))
}

/// The density for a resolution pair and unit (1 none, 2 inch, 3 centimetre).
fn density(x: (u32, u32), y: (u32, u32), unit: u64) -> Option<Density> {
    if x.1 == 0 || y.1 == 0 || x.0 == 0 || y.0 == 0 {
        return None;
    }
    let (fx, fy) = (x.0 as f64 / x.1 as f64, y.0 as f64 / y.1 as f64);
    let (fx, fy, unit) = match unit {
        2 => (fx, fy, DensityUnit::Inch),
        3 => (fx * 100.0, fy * 100.0, DensityUnit::Meter),
        1 => {
            // only the ratio matters: scale so the smaller is at least 1 and both are integers near the ratio
            let k = if fx.min(fy) < 1.0 { 1.0 / fx.min(fy) } else { 1.0 };
            (fx * k, fy * k, DensityUnit::Unknown)
        }
        _ => return None,
    };
    let round = |v: f64| if v.is_finite() && v >= 0.5 && v < u32::MAX as f64 { Some(v.round() as u32) } else { None };
    Some(Density { x: round(fx)?, y: round(fy)?, unit })
}

/// An ASCII field as text: NUL-separated strings joined by new lines, UTF-8 when it is valid and Latin-1
/// otherwise.
fn text(v: &[u8]) -> String {
    let parts: Vec<&[u8]> = v.split(|&b| b == 0).filter(|p| !p.is_empty()).collect();
    let joined = parts.join(&b'\n');
    match String::from_utf8(joined) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|&b| b as char).collect(),
    }
}

/// "YYYY:MM:DD HH:MM:SS".
fn timestamp(s: &str) -> Option<Timestamp> {
    let b = s.trim().as_bytes();
    if b.len() < 19 {
        return None;
    }
    let num = |a: usize, n: usize| -> Option<u32> {
        let t = std::str::from_utf8(&b[a..a + n]).ok()?;
        if !t.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        t.parse().ok()
    };
    if !matches!(b[4], b':' | b'-') || !matches!(b[7], b':' | b'-') || !matches!(b[10], b' ' | b'T') {
        return None;
    }
    if b[13] != b':' || b[16] != b':' {
        return None;
    }
    let t = Timestamp {
        year: num(0, 4)? as u16,
        month: num(5, 2)? as u8,
        day: num(8, 2)? as u8,
        hour: num(11, 2)? as u8,
        minute: num(14, 2)? as u8,
        second: num(17, 2)? as u8,
    };
    let ok = (1..=12).contains(&t.month) && (1..=31).contains(&t.day) && t.hour < 24 && t.minute < 60 && t.second <= 60;
    ok.then_some(t)
}

/// A directory to write: entries as (tag, type, count, value bytes in the file's byte order), plus the tags that
/// point to other directories.
struct OutIfd {
    entries: Vec<(u16, u16, u64, Vec<u8>)>,
}

/// Copies a directory's entries of the classic types (pointer tags in `pointers` left out).
fn copy_ifd(r: &Bytes, offset: u64, pointers: &[u16], budget: &mut u64) -> Result<(OutIfd, Ifd), ImagingError> {
    let d = ifd::read_ifd(r, offset, budget)?;
    let mut entries = Vec::new();
    for e in &d.entries {
        if pointers.contains(&e.tag) || !matches!(e.typ, 1..=12) {
            continue;
        }
        if e.count > u32::MAX as u64 {
            continue;
        }
        if let Ok(v) = r.value(e) {
            entries.push((e.tag, e.typ, e.count, v.to_vec()));
        }
    }
    Ok((OutIfd { entries }, d))
}

fn pointer(r: &Bytes, d: &Ifd, t: u16) -> Option<(u64, u64)> {
    let e: &Entry = d.get(t)?;
    let v = r.uint(e).ok()?;
    (v != 0).then_some((v, e.at))
}

/// Rebuilds the EXIF block: a classic TIFF in the file's byte order whose first directory holds the orientation,
/// Make and Model, and points to copies of the EXIF (with its interoperability directory) and GPS directories.
fn exif(r: &Bytes, d: &Ifd, orientation: Orientation) -> Result<Vec<u8>, ImagingError> {
    let mut budget = r.len() / 12 + 1;
    let mut ifd0 = OutIfd { entries: Vec::new() };
    let short = |v: u16| if r.big_endian { v.to_be_bytes().to_vec() } else { v.to_le_bytes().to_vec() };
    ifd0.entries.push((tag::ORIENTATION, 3, 1, short(orientation.exif())));
    for t in [tag::MAKE, tag::MODEL] {
        if let Some(e) = d.get(t) {
            if e.typ == 2 && e.count <= u32::MAX as u64 {
                if let Ok(v) = r.value(e) {
                    ifd0.entries.push((t, 2, e.count, v.to_vec()));
                }
            }
        }
    }
    let mut exif = None;
    let mut interop = None;
    if let Some((at, _)) = pointer(r, d, tag::EXIF_IFD) {
        let (o, src) = copy_ifd(r, at, &[tag::INTEROP_IFD], &mut budget)?;
        if let Some((ia, _)) = pointer(r, &src, tag::INTEROP_IFD) {
            // a damaged interoperability directory is left out
            interop = copy_ifd(r, ia, &[], &mut budget).ok().map(|x| x.0);
        }
        exif = Some(o);
    }
    let gps = match pointer(r, d, tag::GPS_IFD) {
        Some((at, _)) => Some(copy_ifd(r, at, &[], &mut budget)?.0),
        None => None,
    };
    // layout: header, IFD0, EXIF IFD, interop IFD, GPS IFD, each followed by its out-of-line values
    let be = r.big_endian;
    let u16b = |v: u16| if be { v.to_be_bytes() } else { v.to_le_bytes() };
    let u32b = |v: u32| if be { v.to_be_bytes() } else { v.to_le_bytes() };
    let size_of = |o: &OutIfd, extra: usize| -> usize {
        let n = o.entries.len() + extra;
        let values: usize =
            o.entries.iter().map(|e| if e.3.len() > 4 { e.3.len().next_multiple_of(2) } else { 0 }).sum();
        2 + n * 12 + 4 + values
    };
    let n0_extra = exif.is_some() as usize + gps.is_some() as usize;
    let exif_extra = interop.is_some() as usize;
    let at0 = 8usize;
    let at_exif = at0 + size_of(&ifd0, n0_extra);
    let at_interop = at_exif + exif.as_ref().map_or(0, |o| size_of(o, exif_extra));
    let at_gps = at_interop + interop.as_ref().map_or(0, |o| size_of(o, 0));
    let total = at_gps + gps.as_ref().map_or(0, |o| size_of(o, 0));
    if total > u32::MAX as usize {
        return Err(ImagingError::limit("TIFF EXIF data is too large to rebuild").at(d.offset));
    }
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(if be { b"MM\0*" } else { b"II*\0" });
    out.extend_from_slice(&u32b(8));
    let write = |out: &mut Vec<u8>, o: &OutIfd, ptrs: &[(u16, usize)]| {
        let start = out.len();
        let mut all: Vec<(u16, u16, u64, Vec<u8>)> = o.entries.clone();
        for &(t, at) in ptrs {
            all.push((t, 4, 1, u32b(at as u32).to_vec()));
        }
        all.sort_by_key(|e| e.0);
        let n = all.len();
        let mut values_at = start + 2 + n * 12 + 4;
        out.extend_from_slice(&u16b(n as u16));
        let mut values = Vec::new();
        for (t, typ, count, v) in &all {
            out.extend_from_slice(&u16b(*t));
            out.extend_from_slice(&u16b(*typ));
            out.extend_from_slice(&u32b(*count as u32));
            if v.len() <= 4 {
                let mut f = [0u8; 4];
                f[..v.len()].copy_from_slice(v);
                out.extend_from_slice(&f);
            } else {
                out.extend_from_slice(&u32b(values_at as u32));
                values.extend_from_slice(v);
                if !v.len().is_multiple_of(2) {
                    values.push(0);
                }
                values_at += v.len().next_multiple_of(2);
            }
        }
        out.extend_from_slice(&u32b(0));
        out.extend_from_slice(&values);
    };
    let mut p0 = Vec::new();
    if exif.is_some() {
        p0.push((tag::EXIF_IFD, at_exif));
    }
    if gps.is_some() {
        p0.push((tag::GPS_IFD, at_gps));
    }
    write(&mut out, &ifd0, &p0);
    if let Some(o) = &exif {
        let p: Vec<(u16, usize)> = if interop.is_some() { vec![(tag::INTEROP_IFD, at_interop)] } else { vec![] };
        write(&mut out, o, &p);
    }
    if let Some(o) = &interop {
        write(&mut out, o, &[]);
    }
    if let Some(o) = &gps {
        write(&mut out, o, &[]);
    }
    debug_assert_eq!(out.len(), total);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_dates() {
        assert_eq!(text(b"a\0b\0\0"), "a\nb");
        assert_eq!(text(&[0xE9, 0]), "\u{e9}");
        assert_eq!(text("é".as_bytes()), "é");
        let t = timestamp("2026:11:15 02:30:59").unwrap();
        assert_eq!((t.year, t.month, t.day, t.hour, t.minute, t.second), (2026, 11, 15, 2, 30, 59));
        assert!(timestamp("2026:13:15 02:30:59").is_none());
        assert!(timestamp("    :  :     :  :  ").is_none());
    }

    #[test]
    fn densities() {
        assert_eq!(density((300, 1), (300, 1), 2), Some(Density { x: 300, y: 300, unit: DensityUnit::Inch }));
        assert_eq!(density((118, 1), (59, 1), 3), Some(Density { x: 11800, y: 5900, unit: DensityUnit::Meter }));
        assert_eq!(density((1, 2), (1, 1), 1), Some(Density { x: 1, y: 2, unit: DensityUnit::Unknown }));
        assert_eq!(density((1, 0), (1, 1), 2), None);
    }
}
