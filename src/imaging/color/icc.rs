//! Reading and writing ICC profiles (version 2 and 4 headers, matrix/TRC and grey TRC tags).

use super::{Colors, Curve, ProfileInfo, D50, M3};
use crate::imaging::{md5, ImagingError};

/// What `parse` gives.
pub(super) struct Parsed {
    pub size: usize,
    pub name: String,
    pub version: (u8, u8),
    pub colors: Colors,
}

/// A value rounded to the ICC's s15Fixed16 (as written).
pub(super) fn fixed(v: f64) -> f64 {
    (v * 65536.0).round() / 65536.0
}

fn bad(m: impl Into<String>) -> ImagingError {
    ImagingError::format(format!("ICC profile: {}", m.into()))
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn s15(b: &[u8], at: usize) -> Option<f64> {
    be32(b, at).map(|v| v as i32 as f64 / 65536.0)
}

fn sig(b: &[u8], at: usize) -> String {
    b.get(at..at + 4)
        .map(|s| s.iter().map(|&c| if (32..127).contains(&c) { c as char } else { '?' }).collect())
        .unwrap_or_default()
}

/// The header checks every reader needs: the bytes it covers.
fn header(bytes: &[u8]) -> Result<&[u8], ImagingError> {
    if bytes.len() < 132 {
        return Err(bad("shorter than a header and tag count (132 bytes)"));
    }
    let size = be32(bytes, 0).unwrap_or(0) as u64;
    if size < 132 {
        return Err(bad("its size field is under 132 bytes"));
    }
    if size > bytes.len() as u64 {
        return Err(bad(format!("cut short: {} of {size} bytes", bytes.len())));
    }
    if &bytes[36..40] != b"acsp" {
        return Err(bad("no 'acsp' signature"));
    }
    Ok(&bytes[..size as usize])
}

/// One tag's bytes (`None` when the tag is absent); a tag reaching past the profile is an error.
fn tag<'a>(p: &'a [u8], name: &[u8; 4]) -> Result<Option<&'a [u8]>, ImagingError> {
    let count = be32(p, 128).unwrap_or(0) as u64;
    if 132 + count * 12 > p.len() as u64 {
        return Err(bad(format!("{count} tags do not fit in the profile")));
    }
    for i in 0..count as usize {
        let at = 132 + i * 12;
        if &p[at..at + 4] != name {
            continue;
        }
        let (off, len) = (be32(p, at + 4).unwrap_or(0) as u64, be32(p, at + 8).unwrap_or(0) as u64);
        if off + len > p.len() as u64 {
            return Err(bad(format!("tag '{}' reaches past the profile", sig(name, 0))));
        }
        return Ok(Some(&p[off as usize..(off + len) as usize]));
    }
    Ok(None)
}

fn need<'a>(p: &'a [u8], name: &[u8; 4]) -> Result<&'a [u8], ImagingError> {
    tag(p, name)?.ok_or_else(|| bad(format!("no '{}' tag", sig(name, 0))))
}

fn xyz(t: &[u8], name: &[u8; 4]) -> Result<[f64; 3], ImagingError> {
    if t.len() < 20 || &t[..4] != b"XYZ " {
        return Err(bad(format!("tag '{}' is not an XYZ of 20 bytes", sig(name, 0))));
    }
    Ok([0, 1, 2].map(|i| s15(t, 8 + 4 * i).unwrap_or(0.0)))
}

fn curve(t: &[u8], name: &[u8; 4]) -> Result<Curve, ImagingError> {
    let n = sig(name, 0);
    if t.len() < 12 {
        return Err(bad(format!("tag '{n}' is shorter than 12 bytes")));
    }
    match &t[..4] {
        b"curv" => {
            let count = be32(t, 8).unwrap_or(0) as u64;
            if 12 + 2 * count > t.len() as u64 {
                return Err(bad(format!("tag '{n}': {count} samples do not fit")));
            }
            Ok(match count {
                0 => Curve::Identity,
                1 => Curve::Gamma(be16(t, 12).unwrap_or(0) as f64 / 256.0),
                _ => Curve::Sampled(
                    t[12..12 + 2 * count as usize].as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect(),
                ),
            })
        }
        b"para" => {
            let kind = be16(t, 8).unwrap_or(0);
            let np = match kind {
                0 => 1,
                1 => 3,
                2 => 4,
                3 => 5,
                4 => 7,
                k => return Err(bad(format!("tag '{n}': parametric function {k} is not defined"))),
            };
            if 12 + 4 * np > t.len() {
                return Err(bad(format!("tag '{n}': its {np} parameters do not fit")));
            }
            let mut params = [0.0; 7];
            for (i, v) in params.iter_mut().take(np).enumerate() {
                *v = s15(t, 12 + 4 * i).unwrap_or(0.0);
            }
            Ok(if kind == 0 { Curve::Gamma(params[0]) } else { Curve::Parametric { kind: kind as u8, params } })
        }
        _ => Err(bad(format!("tag '{n}' is a '{}', not a curve", sig(t, 0)))),
    }
}

/// The description: a v2 `desc` (ASCII) or v4 `mluc` (its first record, UTF-16BE); empty when unreadable.
fn name(p: &[u8]) -> String {
    let Ok(Some(t)) = tag(p, b"desc") else { return String::new() };
    let s = match t.get(..4) {
        Some(b"desc") => {
            let n = be32(t, 8).unwrap_or(0) as usize;
            let raw = t.get(12..12usize.saturating_add(n).min(t.len())).unwrap_or(&[]);
            let raw = raw.split(|&c| c == 0).next().unwrap_or(&[]);
            raw.iter().map(|&c| if c.is_ascii() { c as char } else { '\u{fffd}' }).collect::<String>()
        }
        Some(b"mluc") => {
            let (count, rec) = (be32(t, 8).unwrap_or(0), be32(t, 12).unwrap_or(0) as usize);
            if count == 0 || rec < 12 {
                return String::new();
            }
            let (len, off) = (be32(t, 20).unwrap_or(0) as usize, be32(t, 24).unwrap_or(0) as usize);
            let raw = t.get(off..off.saturating_add(len).min(t.len())).unwrap_or(&[]);
            let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
            String::from_utf16_lossy(&units).trim_end_matches('\0').to_string()
        }
        _ => String::new(),
    };
    s.chars().filter(|c| !c.is_control()).take(256).collect()
}

/// Why `parse` would refuse a profile of this header (`None` when it reads such profiles).
fn refusal(p: &[u8]) -> Option<String> {
    let major = p[8];
    if !(2..=4).contains(&major) {
        return Some(format!("ICC version {major} is not supported (only 2 and 4)"));
    }
    let class = sig(p, 12);
    match class.as_str() {
        "link" => return Some("device link profiles are not supported".into()),
        "abst" => return Some("abstract profiles are not supported".into()),
        "nmcl" => return Some("named colour profiles are not supported".into()),
        _ => {}
    }
    let space = sig(p, 16);
    if space != "RGB " && space != "GRAY" {
        return Some(format!("'{}' profiles are not supported (only RGB and grey)", space.trim_end()));
    }
    if sig(p, 20) != "XYZ " {
        return Some("profiles with a Lab connection space are not supported (only XYZ)".into());
    }
    let lut = |n: &[u8; 4]| matches!(tag(p, n), Ok(Some(_)));
    let matrix = if space == "GRAY" { lut(b"kTRC") } else { [b"rXYZ", b"rTRC"].iter().all(|n| lut(n)) };
    if !matrix && (lut(b"A2B0") || lut(b"A2B1") || lut(b"B2A0")) {
        return Some("profiles built on lookup tables are not supported (only matrix/TRC)".into());
    }
    None
}

pub(super) fn info(bytes: &[u8]) -> Result<ProfileInfo, ImagingError> {
    let p = header(bytes)?;
    let reason = refusal(p).or_else(|| parse(bytes).err().map(|e| e.message)).unwrap_or_default();
    Ok(ProfileInfo {
        version: (p[8], p[9] >> 4),
        class: sig(p, 12),
        space: sig(p, 16),
        pcs: sig(p, 20),
        name: name(p),
        supported: reason.is_empty(),
        reason,
    })
}

pub(super) fn parse(bytes: &[u8]) -> Result<Parsed, ImagingError> {
    let p = header(bytes)?;
    if let Some(r) = refusal(p) {
        return Err(bad(r));
    }
    let colors = if sig(p, 16) == "GRAY" {
        Colors::Grey { curve: curve(need(p, b"kTRC")?, b"kTRC")? }
    } else {
        let [r, g, b] = [b"rXYZ", b"gXYZ", b"bXYZ"].map(|n| need(p, n).and_then(|t| xyz(t, n)));
        let (r, g, b) = (r?, g?, b?);
        let m = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
        if super::invert(&m).is_none() {
            return Err(bad("its colorant matrix cannot be inverted"));
        }
        let [cr, cg, cb] = [b"rTRC", b"gTRC", b"bTRC"].map(|n| need(p, n).and_then(|t| curve(t, n)));
        Colors::Rgb { m, curves: [cr?, cg?, cb?] }
    };
    Ok(Parsed { size: p.len(), name: name(p), version: (p[8], p[9] >> 4), colors })
}

// ---- writing --------------------------------------------------------------------------------------------------

/// A profile to write.
pub(super) struct Build<'a> {
    pub name: &'a str,
    pub colors: Colors,
    /// The adaptation from the native white to D50 (the `chad` tag).
    pub chad: M3,
}

fn put_s15(out: &mut Vec<u8>, v: f64) -> Result<(), ImagingError> {
    let f = (v * 65536.0).round();
    if !(f >= i32::MIN as f64 && f <= i32::MAX as f64) {
        return Err(ImagingError::invalid(format!("{v} does not fit an ICC 16.16 number")));
    }
    out.extend_from_slice(&(f as i32).to_be_bytes());
    Ok(())
}

fn curve_bytes(c: &Curve) -> Result<Vec<u8>, ImagingError> {
    let mut o = Vec::new();
    match c {
        Curve::Identity => {
            o.extend_from_slice(b"curv\0\0\0\0");
            o.extend_from_slice(&0u32.to_be_bytes());
        }
        Curve::Gamma(g) if (g * 256.0).fract() == 0.0 && (0.0..256.0).contains(g) => {
            o.extend_from_slice(b"curv\0\0\0\0");
            o.extend_from_slice(&1u32.to_be_bytes());
            o.extend_from_slice(&((g * 256.0) as u16).to_be_bytes());
        }
        Curve::Gamma(g) => {
            o.extend_from_slice(b"para\0\0\0\0\0\0\0\0");
            put_s15(&mut o, *g)?;
        }
        Curve::Sampled(s) => {
            if s.len() > 1 << 20 {
                return Err(ImagingError::invalid("a sampled curve of over 2^20 samples"));
            }
            o.extend_from_slice(b"curv\0\0\0\0");
            o.extend_from_slice(&(s.len() as u32).to_be_bytes());
            for v in s.iter() {
                o.extend_from_slice(&v.to_be_bytes());
            }
        }
        Curve::Parametric { kind, params } => {
            let np = match kind {
                0 => 1,
                1 => 3,
                2 => 4,
                3 => 5,
                4 => 7,
                _ => return Err(ImagingError::invalid("a parametric curve's kind is 0 to 4")),
            };
            o.extend_from_slice(b"para\0\0\0\0");
            o.extend_from_slice(&(*kind as u16).to_be_bytes());
            o.extend_from_slice(&[0, 0]);
            for v in &params[..np] {
                put_s15(&mut o, *v)?;
            }
        }
    }
    Ok(o)
}

fn xyz_bytes(v: [f64; 3]) -> Result<Vec<u8>, ImagingError> {
    let mut o = b"XYZ \0\0\0\0".to_vec();
    for c in v {
        put_s15(&mut o, c)?;
    }
    Ok(o)
}

fn mluc(text: &str) -> Vec<u8> {
    let units: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    let mut o = b"mluc\0\0\0\0".to_vec();
    o.extend_from_slice(&1u32.to_be_bytes());
    o.extend_from_slice(&12u32.to_be_bytes());
    o.extend_from_slice(b"enUS");
    o.extend_from_slice(&(units.len() as u32).to_be_bytes());
    o.extend_from_slice(&28u32.to_be_bytes());
    o.extend_from_slice(&units);
    o
}

/// An ICC version 4.4 display profile (`mntr`, XYZ connection space) with its profile ID.
pub(super) fn write(b: &Build<'_>) -> Result<Vec<u8>, ImagingError> {
    let mut tags: Vec<([u8; 4], Vec<u8>)> =
        vec![(*b"desc", mluc(b.name)), (*b"cprt", mluc("No copyright, free to use"))];
    tags.push((*b"wtpt", xyz_bytes(D50)?));
    let space: &[u8; 4] = match &b.colors {
        Colors::Rgb { m, curves } => {
            let mut chad = b"sf32\0\0\0\0".to_vec();
            for v in b.chad.iter().flatten() {
                put_s15(&mut chad, *v)?;
            }
            tags.push((*b"chad", chad));
            for (i, n) in [b"rXYZ", b"gXYZ", b"bXYZ"].into_iter().enumerate() {
                tags.push((*n, xyz_bytes([m[0][i], m[1][i], m[2][i]])?));
            }
            for (c, n) in curves.iter().zip([b"rTRC", b"gTRC", b"bTRC"]) {
                tags.push((*n, curve_bytes(c)?));
            }
            b"RGB "
        }
        Colors::Grey { curve } => {
            tags.push((*b"kTRC", curve_bytes(curve)?));
            b"GRAY"
        }
    };
    let mut table = Vec::new();
    let mut data: Vec<u8> = Vec::new();
    let base = 132 + 12 * tags.len();
    let mut placed: Vec<(usize, usize)> = Vec::new();
    for (i, (n, t)) in tags.iter().enumerate() {
        // Equal tag data (three equal curves) is written once and shared.
        let same = tags[..i].iter().position(|(_, u)| u == t).map(|j| placed[j]);
        let (off, len) = match same {
            Some(p) => p,
            None => {
                let off = base + data.len();
                data.extend_from_slice(t);
                while !data.len().is_multiple_of(4) {
                    data.push(0);
                }
                (off, t.len())
            }
        };
        placed.push((off, len));
        table.extend_from_slice(n);
        table.extend_from_slice(&(off as u32).to_be_bytes());
        table.extend_from_slice(&(len as u32).to_be_bytes());
    }
    let size = base + data.len();
    let mut o = Vec::with_capacity(size);
    o.extend_from_slice(&(size as u32).to_be_bytes());
    o.extend_from_slice(&[0; 4]); // preferred CMM
    o.extend_from_slice(&[4, 0x40, 0, 0]); // version 4.4
    o.extend_from_slice(b"mntr");
    o.extend_from_slice(space);
    o.extend_from_slice(b"XYZ ");
    o.extend_from_slice(&[0; 12]); // date and time
    o.extend_from_slice(b"acsp");
    o.extend_from_slice(&[0; 4]); // platform
    o.extend_from_slice(&[0; 4]); // flags
    o.extend_from_slice(&[0; 8]); // manufacturer and model
    o.extend_from_slice(&[0; 8]); // attributes
    o.extend_from_slice(&[0; 4]); // rendering intent: perceptual
    for v in D50 {
        put_s15(&mut o, v)?;
    }
    o.extend_from_slice(b"bkln");
    o.extend_from_slice(&[0; 16]); // profile ID, filled below
    o.extend_from_slice(&[0; 28]);
    o.extend_from_slice(&(tags.len() as u32).to_be_bytes());
    o.extend_from_slice(&table);
    o.extend_from_slice(&data);
    // The profile ID: MD5 of the profile with its flags, rendering intent and ID zeroed (they are here).
    let id = md5::digest(&o);
    o[84..100].copy_from_slice(&id);
    Ok(o)
}
