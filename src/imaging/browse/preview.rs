//! Pictures a file holds besides its image: `.bkimage`'s preview, OpenRaster's thumbnail and merged image, PSD's
//! thumbnail resource and an EXIF thumbnail, each read by seeking to it.

use crate::compress::crc32_update;
use crate::compress::zip::{ZipLimits, ZipReader};
use crate::imaging::doc::BKIMAGE_SIGNATURE;
use crate::imaging::{jpeg, png, ErrorKind, ImageMeta, ImagingError, Limits, PixelFormat, Raster};
use std::io::{Read, Seek, SeekFrom};

/// The largest embedded preview chunk, resource or entry read (64 MiB).
pub(crate) const MAX_EMBEDDED: u64 = 64 << 20;

fn io(e: std::io::Error) -> ImagingError {
    ImagingError::new(ErrorKind::Io, format!("cannot read: {e}"))
}

fn read_exact_at<R: Read + Seek + ?Sized>(f: &mut R, at: u64, n: usize) -> Result<Vec<u8>, ImagingError> {
    f.seek(SeekFrom::Start(at)).map_err(io)?;
    let mut b = Vec::new();
    f.take(n as u64).read_to_end(&mut b).map_err(io)?;
    if b.len() < n {
        return Err(ImagingError::format("the file ends early").at(at));
    }
    Ok(b)
}

/// A `.bkimage` file's `PREV` chunk as a PNG file's bytes (`None` when it has none), found by seeking from chunk
/// header to chunk header (its CRC checked).
pub(crate) fn bkimage_preview<R: Read + Seek + ?Sized>(f: &mut R) -> Result<Option<Vec<u8>>, ImagingError> {
    let sig = read_exact_at(f, 0, 8)?;
    if sig != BKIMAGE_SIGNATURE {
        return Err(ImagingError::format("not a .bkimage file").at(0));
    }
    let mut at = 8u64;
    for _ in 0..1 << 20 {
        let mut hdr = [0u8; 12];
        f.seek(SeekFrom::Start(at)).map_err(io)?;
        if f.read_exact(&mut hdr).is_err() {
            return Ok(None); // cut: no preview found before the end
        }
        let len = u32::from_le_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]) as u64;
        match &hdr[..4] {
            b"PREV" => {
                if len > MAX_EMBEDDED {
                    return Err(ImagingError::limit("the preview is larger than the limits allow").at(at));
                }
                let rest = read_exact_at(f, at + 12, len as usize + 4)?;
                let (body, crc) = rest.split_at(len as usize);
                let want = u32::from_le_bytes([crc[0], crc[1], crc[2], crc[3]]);
                let got = crc32_update(crc32_update(0, &hdr), body);
                if got != want {
                    return Err(ImagingError::format("chunk PREV is damaged (its CRC does not match)").at(at + 12));
                }
                return Ok(Some(body.to_vec()));
            }
            b"END " | b"TILE" | b"SELN" => return Ok(None), // previews come before the pixels
            _ => at += 16 + len,
        }
    }
    Ok(None)
}

/// An OpenRaster file's `Thumbnails/thumbnail.png` (when `thumb`) or `mergedimage.png`, as a PNG file's bytes.
pub(crate) fn ora_entry<R: Read + Seek>(z: &mut ZipReader<R>, thumb: bool) -> Result<Option<Vec<u8>>, ImagingError> {
    let name = if thumb { "Thumbnails/thumbnail.png" } else { "mergedimage.png" };
    let Some(i) = z.index_of(name) else { return Ok(None) };
    if z.entries()[i].size > MAX_EMBEDDED {
        return Err(ImagingError::limit(format!("{name} is larger than the limits allow")));
    }
    z.read(i).map(Some).map_err(|e| ImagingError::format(format!("{name}: {e}")))
}

/// The zip limits for reading previews: a few entries' worth, every entry under [`MAX_EMBEDDED`].
pub(crate) fn zip_limits() -> ZipLimits {
    ZipLimits { max_entry_size: MAX_EMBEDDED, ..ZipLimits::default() }
}

/// A PSD file's thumbnail resource: 1036 (RGB), else 1033 (Photoshop 4's, BGR), as (JPEG bytes, BGR).
pub(crate) fn psd_thumbnail<R: Read + Seek + ?Sized>(f: &mut R) -> Result<Option<(Vec<u8>, bool)>, ImagingError> {
    let h = read_exact_at(f, 0, 30)?;
    if &h[..4] != b"8BPS" {
        return Err(ImagingError::format("not a PSD file").at(0));
    }
    let u32at = |b: &[u8], i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let mode_len = u32at(&h, 26) as u64;
    let at = 30 + mode_len;
    let n = u32at(&read_exact_at(f, at, 4)?, 0) as u64;
    if n > MAX_EMBEDDED {
        return Err(ImagingError::limit("the image resources are larger than the limits allow").at(at));
    }
    let res = read_exact_at(f, at + 4, n as usize)?;
    let (mut i, mut found) = (0usize, None);
    while i + 12 <= res.len() {
        if &res[i..i + 4] != b"8BIM" {
            break;
        }
        let id = u16::from_be_bytes([res[i + 4], res[i + 5]]);
        let nl = res[i + 6] as usize;
        let j = i + 6 + nl + 1 + (nl + 1) % 2; // the Pascal name, padded to even
        let Some(sz) = res.get(j..j + 4).map(|s| u32at(s, 0) as usize) else { break };
        let Some(data) = res.get(j + 4..(j + 4).saturating_add(sz)) else { break };
        if (id == 1036 || (id == 1033 && found.is_none())) && data.len() > 28 && u32at(data, 0) == 1 {
            found = Some((data[28..].to_vec(), id == 1033));
            if id == 1036 {
                break;
            }
        }
        i = j + 4 + sz + (sz & 1);
    }
    Ok(found)
}

/// The JPEG thumbnail in EXIF data's second directory (IFD1: `JPEGInterchangeFormat` and its length).
pub(crate) fn exif_thumbnail(exif: &[u8]) -> Option<&[u8]> {
    let t = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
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
    let ifd0 = r32(4)? as usize;
    let n0 = r16(ifd0)? as usize;
    let ifd1 = r32(ifd0.checked_add(2 + 12 * n0)?)? as usize;
    if ifd1 == 0 {
        return None;
    }
    let n1 = r16(ifd1)? as usize;
    let (mut off, mut len) = (None, None);
    for k in 0..n1.min(256) {
        let e = ifd1.checked_add(2 + 12 * k)?;
        let value = || match r16(e + 2)? {
            3 => r16(e + 8).map(u32::from),
            4 => r32(e + 8),
            _ => None,
        };
        match r16(e)? {
            0x0201 => off = value(),
            0x0202 => len = value(),
            _ => {}
        }
    }
    let (off, len) = (off? as usize, len? as usize);
    let j = t.get(off..off.checked_add(len)?)?;
    j.starts_with(&[0xFF, 0xD8]).then_some(j)
}

/// A small embedded PNG or JPEG decoded as 8-bit RGBA under `limits` (the metadata too: an ORA merged image's
/// profile, say). `bgr` swaps red and blue (PSD's resource 1033).
pub(crate) fn decode_small(bytes: &[u8], bgr: bool, limits: &Limits) -> Result<(Raster, ImageMeta), ImagingError> {
    let (r, meta) = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let d = png::decode(bytes, &png::DecodeOptions { limits: *limits, ..Default::default() })?;
        (d.raster, d.meta)
    } else {
        let o = jpeg::DecodeOptions { limits: *limits, threads: 1, ..Default::default() };
        let d = jpeg::decode(bytes, &o)?;
        (d.raster, d.meta)
    };
    let mut r = r.convert(PixelFormat::RGBA8, &Default::default())?;
    if bgr {
        let mut px = r.to_bytes();
        for p in px.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        r = Raster::from_bytes(r.width(), r.height(), PixelFormat::RGBA8, &px)?;
    }
    Ok((r, meta))
}
