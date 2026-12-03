//! Photoshop files (PSD, and PSB, its large form), read: the structure ([`parse`]), the channels' samples
//! ([`pixels`]) and the flattened image, which is what [`imaging::decode`](crate::imaging::decode) gives for
//! [`Format::Psd`](crate::imaging::Format::Psd). The layers are read into a document by `imaging::doc`.
//!
//! The flattened image: greyscale, RGB, CMYK (as [`Mode::Cmyk`](crate::imaging::Mode::Cmyk)), indexed and
//! bitmap files at 1, 8 and 16 bits; Lab, multichannel and 32-bit files are refused. Photoshop stores the
//! flattened colour of RGB and greyscale files with transparency already composited onto white, which is undone
//! here. A file saved without its flattened image (Photoshop's "maximize compatibility" off) is drawn from its
//! layers instead, by brightkiln's own rules, with a warning.

pub(crate) mod parse;
pub(crate) mod pixels;
#[cfg(test)]
mod tests;

use crate::imaging::raster::alloc_zeroed;
use crate::imaging::{
    Density, DensityUnit, Depth, IccProfile, ImageMeta, ImagingError, Mode, OpenOptions, PixelFormat, Raster,
    TextEntry, TextKind,
};
use parse::{File, Header, ParseOptions, BITMAP, CMYK, DUOTONE, GREY, INDEXED, LAB, MULTICHANNEL, RGB};

pub(crate) type Warnings = Vec<ImagingError>;

/// The XMP text entry's key.
pub(crate) const XMP_KEY: &str = "XML:com.adobe.xmp";

/// Image resources brightkiln reads.
pub(crate) const RES_RESOLUTION: u16 = 1005;
pub(crate) const RES_IPTC: u16 = 1028;
/// Grid and guides (0.34 5a1: documents read and write their guides here).
pub(crate) const RES_GRID_GUIDES: u16 = 1032;
pub(crate) const RES_ICC: u16 = 1039;
pub(crate) const RES_TRANSPARENT_INDEX: u16 = 1047;
pub(crate) const RES_ALPHA_IDS: u16 = 1053;
pub(crate) const RES_VERSION: u16 = 1057;
pub(crate) const RES_EXIF: u16 = 1058;
pub(crate) const RES_XMP: u16 = 1060;

/// A problem that loses nothing: a warning, or under `strict` an error.
pub(crate) fn soft(strict: bool, w: &mut Warnings, e: ImagingError) -> Result<(), ImagingError> {
    if strict {
        return Err(e);
    }
    w.push(e);
    Ok(())
}

/// Damage that loses samples: a warning with `allow_partial`, else an error.
pub(crate) fn damage(partial: bool, w: &mut Warnings, e: ImagingError) -> Result<(), ImagingError> {
    if !partial {
        return Err(e);
    }
    w.push(e);
    Ok(())
}

/// What `probe` gives: the size and the decoded bytes per pixel.
pub(crate) fn probe(bytes: &[u8]) -> Result<(u32, u32, u32), ImagingError> {
    let h = parse::header(bytes, false, &mut Vec::new())?;
    let sb = if h.depth == 16 {
        2
    } else if h.depth == 32 {
        4
    } else {
        1
    };
    let n = match h.mode {
        INDEXED | BITMAP => 1,
        CMYK => 4,
        _ => (h.colour_channels() as u32 + (h.channels > h.colour_channels()) as u32).min(4),
    };
    Ok((h.width, h.height, n * sb))
}

/// The bytes of `n` pixels of `fmt`, checked against the limits.
fn check_size(w: u32, h: u32, o: &OpenOptions) -> Result<(), ImagingError> {
    let l = &o.limits;
    if w > l.max_width || h > l.max_height || w as u64 * h as u64 > l.max_pixels {
        return Err(ImagingError::limit(format!("{w} x {h} pixels is larger than the limits allow")));
    }
    Ok(())
}

/// Whether the file says it holds a real flattened image (the version info resource; true when absent).
pub(crate) fn has_merged(f: &File<'_>) -> bool {
    f.resource(RES_VERSION).is_none_or(|r| r.data.data.get(4).is_none_or(|&b| b != 0))
}

/// Which extra channel of the flattened image is its transparency, if any (by the layer count's sign, the merged
/// transparency blocks, the alpha identifiers, or a file without layers).
fn transparency(f: &File<'_>) -> Option<u16> {
    let h = &f.header;
    let colour = h.colour_channels();
    if h.channels <= colour || matches!(h.mode, INDEXED | BITMAP) {
        return None;
    }
    if f.layer_count < 0 || f.blocks.iter().any(|b| matches!(&b.key, b"Mtrn" | b"Mt16" | b"Mt32")) {
        return Some(colour);
    }
    if let Some(r) = f.resource(RES_ALPHA_IDS) {
        let ids: Vec<u32> = r
            .data
            .data
            .chunks(4)
            .filter(|c| c.len() == 4)
            .map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        if !ids.is_empty() {
            return ids
                .iter()
                .position(|&i| i == 0)
                .and_then(|k| (h.channels as usize).checked_sub(ids.len() - k))
                .map(|c| c as u16)
                .filter(|&c| c >= colour);
        }
    }
    (f.layer_count == 0).then_some(colour)
}

/// The metadata the image resources hold: the ICC profile, the resolution, EXIF and XMP.
pub(crate) fn meta(f: &File<'_>, o: &OpenOptions, w: &mut Warnings) -> Result<ImageMeta, ImagingError> {
    let mut m = ImageMeta::default();
    if !o.keep_metadata {
        return Ok(m);
    }
    let mut used = 0u64;
    let mut budget = |n: usize, at: usize| {
        used = used.saturating_add(n as u64);
        if used > o.limits.max_metadata {
            return Err(ImagingError::limit("the file's metadata is more than the limits allow").at(at as u64));
        }
        Ok(())
    };
    for r in &f.resources {
        let d = r.data.data;
        match r.id {
            RES_ICC if m.icc.is_none() && !d.is_empty() => {
                budget(d.len(), r.data.at)?;
                m.icc = Some(IccProfile { name: String::new(), data: d.to_vec() });
            }
            RES_RESOLUTION if m.density.is_none() => {
                if d.len() < 16 {
                    soft(o.strict, w, ImagingError::format("the resolution resource is short").at(r.data.at as u64))?;
                    continue;
                }
                let fx = |i: usize| u32::from_be_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
                let px = |v: u32| ((v as u64 + 0x8000) >> 16) as u32;
                let (x, y) = (px(fx(0)), px(fx(8)));
                if x > 0 && y > 0 {
                    m.density = Some(Density { x, y, unit: DensityUnit::Inch });
                }
            }
            RES_EXIF if m.exif.is_none() && !d.is_empty() => {
                budget(d.len(), r.data.at)?;
                m.exif = Some(d.to_vec());
            }
            RES_XMP if !d.is_empty() => {
                budget(d.len(), r.data.at)?;
                let mut v = d;
                while let Some(s) = v.strip_suffix(&[0]) {
                    v = s;
                }
                match std::str::from_utf8(v) {
                    Ok(s) if !m.text.iter().any(|t| t.key == XMP_KEY) => {
                        m.text.push(TextEntry { kind: TextKind::Utf8, ..TextEntry::new(XMP_KEY, s) })
                    }
                    Ok(_) => {}
                    Err(_) => {
                        soft(o.strict, w, ImagingError::format("the XMP packet is not UTF-8").at(r.data.at as u64))?
                    }
                }
            }
            RES_IPTC => {
                w.push(ImagingError::format("IPTC data (image resource 1028) is not kept").at(r.data.at as u64))
            }
            _ => {}
        }
    }
    Ok(m)
}

/// Reads the flattened image (see the [module documentation](self)).
pub(crate) fn decode(bytes: &[u8], o: &OpenOptions) -> Result<(Raster, ImageMeta, Warnings), ImagingError> {
    let mut w = Vec::new();
    let po = ParseOptions { strict: o.strict, allow_partial: o.allow_partial, max_layers: usize::MAX, layers: false };
    let f = parse::parse(bytes, &po, &mut w)?;
    let h = f.header;
    check_size(h.width, h.height, o)?;
    match (h.mode, h.depth) {
        (LAB | MULTICHANNEL, _) => {
            return Err(ImagingError::format(format!("{} PSD files are not supported", parse::mode_name(h.mode))))
        }
        (_, 32) => return Err(ImagingError::format("32-bit PSD files are not supported")),
        _ => {}
    }
    let meta = meta(&f, o, &mut w)?;
    if !has_merged(&f) {
        if matches!(h.mode, RGB | GREY) {
            let (r, mut lw) = crate::imaging::doc::psd_flatten(bytes, o)?;
            lw.insert(
                0,
                ImagingError::format(
                    "the file was saved without its flattened image: drawn from its layers by brightkiln's rules",
                ),
            );
            w.extend(lw);
            return Ok((r, meta, w));
        }
        w.push(ImagingError::format("the file was saved without its flattened image: what it holds is given"));
    }
    let raster = composite(&f, o, &mut w)?;
    Ok((raster, meta, w))
}

/// The flattened image's pixels.
pub(crate) fn composite(f: &File<'_>, o: &OpenOptions, w: &mut Warnings) -> Result<Raster, ImagingError> {
    let h = &f.header;
    let colour = h.colour_channels();
    let alpha = transparency(f);
    let need = alpha.map_or(colour, |a| a + 1);
    let extra = h.channels - colour - alpha.is_some() as u16;
    if extra > 0 && h.mode != INDEXED && h.mode != BITMAP {
        w.push(ImagingError::format(format!("{extra} alpha or spot channels (saved selections) are not kept")));
    }
    if h.mode == DUOTONE {
        w.push(ImagingError::format("a duotone image is read as its greyscale channel"));
    }
    let Some(img) = f.image else {
        return Err(ImagingError::format("the file holds no flattened image data"));
    };
    let plane = pixels::decode(
        img.data,
        img.at,
        h.width,
        (h.height * need as u32, h.height * h.channels as u32),
        h.depth,
        h.psb(),
    )?;
    if let Some(e) = plane.damage {
        damage(o.allow_partial, w, e)?;
    }
    if let Some(e) = plane.soft {
        soft(o.strict, w, e)?;
    }
    let data = plane.data;
    let (wd, ht) = (h.width as usize, h.height as usize);
    let rb = pixels::row_bytes(h.width, h.depth) as usize;
    let psize = rb * ht;
    let p = |c: u16| &data[c as usize * psize..(c as usize + 1) * psize];
    let depth = if h.depth == 16 { Depth::U16 } else { Depth::U8 };
    let wide = depth == Depth::U16;
    let sample = |pl: &[u8], i: usize| -> u32 {
        if wide {
            u16::from_be_bytes([pl[2 * i], pl[2 * i + 1]]) as u32
        } else {
            pl[i] as u32
        }
    };
    let full: u32 = if wide { 65535 } else { 255 };
    match h.mode {
        BITMAP => {
            let pl = p(0);
            let mut out = alloc_zeroed(wd * ht)?;
            for y in 0..ht {
                for x in 0..wd {
                    let bit = pl[y * rb + x / 8] >> (7 - x % 8) & 1;
                    out[y * wd + x] = if bit == 1 { 0 } else { 255 };
                }
            }
            Raster::from_bytes(h.width, h.height, PixelFormat::GREY8, &out)
        }
        INDEXED => {
            let cd = f.colour_data.data;
            if cd.len() < 768 {
                return Err(
                    ImagingError::format("an indexed file without its 768-byte palette").at(f.colour_data.at as u64)
                );
            }
            let trans = f.resource(RES_TRANSPARENT_INDEX).and_then(|r| {
                let d = r.data.data;
                (d.len() >= 2).then(|| u16::from_be_bytes([d[0], d[1]]) as usize)
            });
            let pal: Vec<[u8; 4]> =
                (0..256).map(|i| [cd[i], cd[256 + i], cd[512 + i], if trans == Some(i) { 0 } else { 255 }]).collect();
            let mut r = Raster::from_bytes(h.width, h.height, PixelFormat::new(Mode::Indexed, Depth::U8), p(0))?;
            r.set_palette(pal)?;
            if o.expand_palette {
                r = r.convert(PixelFormat::RGBA8, &Default::default())?;
            }
            Ok(r)
        }
        _ => {
            // grey, duotone, RGB, CMYK: interleave, native-endian samples
            let ncol = if h.mode == RGB {
                3
            } else if h.mode == CMYK {
                4
            } else {
                1
            };
            let n = ncol + alpha.is_some() as usize;
            let sb = if wide { 2 } else { 1 };
            let mut out = alloc_zeroed(wd * ht * n * sb)?;
            let planes: Vec<&[u8]> = (0..ncol as u16).map(p).chain(alpha.map(p)).collect();
            let unmatte = alpha.is_some() && matches!(h.mode, RGB | GREY | DUOTONE);
            for i in 0..wd * ht {
                let a = if alpha.is_some() { sample(planes[ncol], i) } else { full };
                for (c, pl) in planes.iter().enumerate() {
                    let mut v = sample(pl, i);
                    if c < ncol {
                        if h.mode == CMYK {
                            v = full - v;
                        } else if unmatte && a > 0 && a < full {
                            // stored = colour·a + (1 − a), in codes: undo it, rounding
                            let num = (v as i64 + a as i64 - full as i64).max(0) * full as i64;
                            v = ((num + a as i64 / 2) / a as i64).min(full as i64) as u32;
                        }
                    }
                    let at = (i * n + c) * sb;
                    if wide {
                        out[at..at + 2].copy_from_slice(&(v as u16).to_ne_bytes());
                    } else {
                        out[at] = v as u8;
                    }
                }
            }
            let mode = match (h.mode, alpha.is_some()) {
                (RGB, false) => Mode::Rgb,
                (RGB, true) => Mode::Rgba,
                (CMYK, _) => Mode::Cmyk,
                (_, false) => Mode::Grey,
                (_, true) => Mode::GreyAlpha,
            };
            if h.mode == CMYK && alpha.is_some() {
                // CMYK has no alpha here: to RGBA by the plain ink formula, then the transparency
                let mut cm = alloc_zeroed(wd * ht * 4 * sb)?;
                for i in 0..wd * ht {
                    cm[i * 4 * sb..(i + 1) * 4 * sb].copy_from_slice(&out[i * 5 * sb..i * 5 * sb + 4 * sb]);
                }
                let r = Raster::from_bytes(h.width, h.height, PixelFormat::new(Mode::Cmyk, depth), &cm)?;
                let mut rgba = r.convert(PixelFormat::new(Mode::Rgba, depth), &Default::default())?.to_bytes();
                for i in 0..wd * ht {
                    let (s, d) = (i * 5 * sb + 4 * sb, i * 4 * sb + 3 * sb);
                    rgba[d..d + sb].copy_from_slice(&out[s..s + sb]);
                }
                w.push(ImagingError::format("a CMYK image with transparency is read as RGBA (the plain ink formula)"));
                return Raster::from_bytes(h.width, h.height, PixelFormat::new(Mode::Rgba, depth), &rgba);
            }
            Raster::from_bytes(h.width, h.height, PixelFormat::new(mode, depth), &out)
        }
    }
}

/// Whether the header is one a document can be read from: RGB or greyscale, 8 or 16 bits.
pub(crate) fn layered(h: &Header) -> bool {
    matches!(h.mode, RGB | GREY) && matches!(h.depth, 8 | 16)
}
