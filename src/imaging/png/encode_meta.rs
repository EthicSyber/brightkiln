//! Writing [`ImageMeta`] as PNG chunks: validation, colour tags, text, EXIF, and the conversion of significant
//! bits and background colours to the colour type being written.

use super::{ColorType, EncodeOptions};
use crate::compress::{deflate, Format};
use crate::imaging::meta::{exif_orientation, exif_set_orientation};
use crate::imaging::{
    Background, ChunkPlace, ColorSpace, DensityUnit, ImageMeta, ImagingError, Orientation, RenderingIntent, TextKind,
};

/// A chunk's name and contents.
pub(super) type Chunk = ([u8; 4], Vec<u8>);

/// The chunks that do not depend on how the pixels are written, already checked.
#[derive(Default)]
pub(super) struct Fixed {
    /// cHRM, gAMA, iCCP and sRGB.
    pub(super) color: Vec<Chunk>,
    /// Unknown chunks before the palette.
    pub(super) before_plte: Vec<Chunk>,
    /// pHYs, eXIf, tIME and text, after the palette.
    pub(super) mid: Vec<Chunk>,
    /// Unknown chunks after the palette, before the image data.
    pub(super) before_idat: Vec<Chunk>,
    /// Unknown chunks after the image data.
    pub(super) after_idat: Vec<Chunk>,
}

/// Chunks with their own meaning, which [`ImageMeta::png_chunks`] may not hold.
const KNOWN: [&[u8; 4]; 20] = [
    b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"sBIT", b"bKGD", b"pHYs",
    b"tIME", b"tEXt", b"zTXt", b"iTXt", b"eXIf", b"acTL", b"fcTL", b"fdAT",
];

fn zlib(b: &[u8]) -> Vec<u8> {
    deflate(b, Format::Zlib, 9).expect("level 9 is valid")
}

fn name_str(n: &[u8]) -> String {
    n.iter().map(|&c| c as char).collect()
}

/// Checks a keyword (text key, profile name): 1 to 79 printable Latin-1 characters with no leading, trailing or
/// double spaces. Returns its bytes.
fn keyword(s: &str, what: &str) -> Result<Vec<u8>, ImagingError> {
    let ok_char = |c: char| (' '..='~').contains(&c) || ('\u{a1}'..='\u{ff}').contains(&c);
    let n = s.chars().count();
    if !(1..=79).contains(&n) || !s.chars().all(ok_char) || s.starts_with(' ') || s.ends_with(' ') || s.contains("  ") {
        return Err(ImagingError::invalid(format!(
            "the {what} '{s}' must be 1 to 79 printable Latin-1 characters with no leading, trailing or double spaces"
        )));
    }
    Ok(s.chars().map(|c| c as u8).collect())
}

/// EXIF data holding only an orientation tag.
fn minimal_exif(o: Orientation) -> Vec<u8> {
    let mut b = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
    b.extend_from_slice(&o.exif().to_be_bytes());
    b.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    b
}

/// Checks `meta` and makes the chunks that do not depend on the pixels, for a raster written in `space`.
pub(super) fn fixed(meta: &ImageMeta, space: ColorSpace, o: &EncodeOptions) -> Result<Fixed, ImagingError> {
    let mut f = Fixed::default();
    if let Some(c) = meta.chromaticities {
        let v: Vec<u8> = [c.white, c.red, c.green, c.blue].iter().flatten().flat_map(|v| v.to_be_bytes()).collect();
        f.color.push((*b"cHRM", v));
    }
    if meta.gamma == Some(0) {
        return Err(ImagingError::invalid("the gamma must be above zero"));
    }
    match space {
        ColorSpace::Linear => {
            if o.write_color_tag || meta.gamma == Some(100_000) {
                f.color.push((*b"gAMA", 100_000u32.to_be_bytes().to_vec()));
            }
        }
        ColorSpace::Srgb => {
            let srgb = meta.srgb_intent;
            let icc = if srgb.is_none() { meta.icc.as_ref() } else { None };
            // a gamma of 1.0 alone would make the file read as linear light
            let gamma = meta.gamma.filter(|&g| g != 100_000 || srgb.is_some() || icc.is_some());
            if let Some(g) = gamma {
                f.color.push((*b"gAMA", g.to_be_bytes().to_vec()));
            }
            if let Some(p) = icc {
                let mut v = keyword(&p.name, "ICC profile name")?;
                v.extend_from_slice(&[0, 0]);
                v.extend(zlib(&p.data));
                f.color.push((*b"iCCP", v));
            }
            if let Some(i) = srgb {
                let code = match i {
                    RenderingIntent::Perceptual => 0,
                    RenderingIntent::RelativeColorimetric => 1,
                    RenderingIntent::Saturation => 2,
                    RenderingIntent::AbsoluteColorimetric => 3,
                };
                f.color.push((*b"sRGB", vec![code]));
            }
            if srgb.is_none() && icc.is_none() && gamma.is_none() && o.write_color_tag {
                f.color.push((*b"sRGB", vec![0]));
            }
        }
    }
    if let Some(d) = meta.density {
        // pHYs holds pixels per metre or an aspect ratio: inches are converted to metres, as BMP does.
        let (x, y, unit) = match d.unit {
            DensityUnit::Meter => (d.x, d.y, 1),
            DensityUnit::Inch => ((d.x as f64 / 0.0254).round() as u32, (d.y as f64 / 0.0254).round() as u32, 1),
            DensityUnit::Unknown => (d.x, d.y, 0),
        };
        let mut v = Vec::with_capacity(9);
        v.extend_from_slice(&x.to_be_bytes());
        v.extend_from_slice(&y.to_be_bytes());
        v.push(unit);
        f.mid.push((*b"pHYs", v));
    }
    let mut exif = meta.exif.clone();
    if meta.orientation != Orientation::Normal {
        match &mut exif {
            Some(e) => {
                if let Some((_, pos, big)) = exif_orientation(e) {
                    exif_set_orientation(e, pos, big, meta.orientation);
                }
            }
            None => exif = Some(minimal_exif(meta.orientation)),
        }
    }
    if let Some(e) = exif {
        f.mid.push((*b"eXIf", e));
    }
    if let Some(t) = meta.modified {
        let ok = (1..=12).contains(&t.month)
            && (1..=31).contains(&t.day)
            && t.hour <= 23
            && t.minute <= 59
            && t.second <= 60;
        if !ok {
            return Err(ImagingError::invalid("the modified time is out of range"));
        }
        let mut v = t.year.to_be_bytes().to_vec();
        v.extend_from_slice(&[t.month, t.day, t.hour, t.minute, t.second]);
        f.mid.push((*b"tIME", v));
    }
    for t in &meta.text {
        let mut v = keyword(&t.key, "text key")?;
        v.push(0);
        if t.value.contains('\0') {
            return Err(ImagingError::invalid(format!("the text of key '{}' cannot hold a zero character", t.key)));
        }
        let international = t.kind == TextKind::Utf8 || !t.language.is_empty() || !t.translated_key.is_empty();
        if !international {
            if let Some(c) = t.value.chars().find(|&c| c as u32 > 255) {
                return Err(ImagingError::invalid(format!("Latin-1 text of key '{}' cannot hold '{}'", t.key, c)));
            }
            let bytes: Vec<u8> = t.value.chars().map(|c| c as u8).collect();
            if t.compressed {
                v.push(0);
                v.extend(zlib(&bytes));
                f.mid.push((*b"zTXt", v));
            } else {
                v.extend(bytes);
                f.mid.push((*b"tEXt", v));
            }
            continue;
        }
        if !t.language.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(ImagingError::invalid(format!(
                "the language tag '{}' must be ASCII letters, digits and hyphens",
                t.language
            )));
        }
        if t.translated_key.contains('\0') {
            return Err(ImagingError::invalid(format!(
                "the translated key of key '{}' cannot hold a zero character",
                t.key
            )));
        }
        v.extend_from_slice(&[t.compressed as u8, 0]);
        v.extend_from_slice(t.language.as_bytes());
        v.push(0);
        v.extend_from_slice(t.translated_key.as_bytes());
        v.push(0);
        if t.compressed {
            v.extend(zlib(t.value.as_bytes()));
        } else {
            v.extend_from_slice(t.value.as_bytes());
        }
        f.mid.push((*b"iTXt", v));
    }
    for c in &meta.png_chunks {
        let n = name_str(&c.name);
        if !c.name.iter().all(u8::is_ascii_alphabetic) {
            return Err(ImagingError::invalid(format!("the chunk name '{n}' must be four ASCII letters")));
        }
        if KNOWN.contains(&&c.name) {
            return Err(ImagingError::invalid(format!("png_chunks cannot hold the known chunk '{n}'")));
        }
        if c.name[0].is_ascii_uppercase() {
            return Err(ImagingError::invalid(format!("png_chunks cannot hold the critical chunk '{n}'")));
        }
        if c.data.len() > i32::MAX as usize {
            return Err(ImagingError::invalid(format!("chunk '{n}' is larger than a PNG chunk can be")));
        }
        if !c.safe_to_copy() && !o.keep_unsafe_chunks {
            continue;
        }
        let to = match c.place {
            ChunkPlace::BeforePlte => &mut f.before_plte,
            ChunkPlace::BeforeIdat => &mut f.before_idat,
            ChunkPlace::AfterIdat => &mut f.after_idat,
        };
        to.push((c.name, c.data.clone()));
    }
    Ok(f)
}

/// The sBIT chunk for the colour type and bit depth written, or `None` when it cannot be written.
pub(super) fn sbit(sb: [u8; 4], ct: ColorType, bits: u8) -> Option<Vec<u8>> {
    let depth = if ct == ColorType::Indexed { 8 } else { bits };
    let [r, g, b] = [sb[0].min(depth), sb[1].min(depth), sb[2].min(depth)];
    let grey = r.max(g).max(b);
    let a = if sb[3] == 0 { depth } else { sb[3].min(depth) };
    let v = match ct {
        ColorType::Grey => vec![grey],
        ColorType::GreyAlpha => vec![grey, a],
        ColorType::Rgb | ColorType::Indexed => vec![r, g, b],
        ColorType::Rgba => vec![r, g, b, a],
    };
    if v.contains(&0) {
        None
    } else {
        Some(v)
    }
}

/// What converting a background colour needs to know.
pub(super) struct BgCtx<'a> {
    /// The metadata's values are on a 16-bit scale (the raster given was 16-bit or float).
    pub(super) scale16: bool,
    /// The depth was lowered by conversion, so values may be rounded.
    pub(super) rounded: bool,
    /// The palette of the raster given, for [`Background::Index`].
    pub(super) src_palette: &'a [[u8; 4]],
    pub(super) ct: ColorType,
    pub(super) bits: u8,
    /// The palette written.
    pub(super) palette: &'a [[u8; 4]],
    /// The raster's own indices are written.
    pub(super) pass_index: bool,
}

/// The bKGD chunk for the colour type and bit depth written, or `None` when the colour cannot be written exactly.
pub(super) fn bkgd(bg: Background, x: &BgCtx) -> Option<Vec<u8>> {
    let (rgb, in16) = match bg {
        Background::Index(i) => {
            if x.pass_index && (i as usize) < x.palette.len() {
                return Some(vec![i]);
            }
            let c = x.src_palette.get(i as usize)?;
            ([c[0] as u16, c[1] as u16, c[2] as u16], false)
        }
        Background::Grey(v) => ([v, v, v], x.scale16),
        Background::Rgb(c) => (c, x.scale16),
    };
    let out16 = x.ct != ColorType::Indexed && x.bits == 16;
    let conv = |v: u16| -> Option<u16> {
        match (in16, out16) {
            (false, _) if v > 255 => None,
            (false, false) | (true, true) => Some(v),
            (false, true) => Some(v * 257),
            (true, false) if v.is_multiple_of(257) => Some(v / 257),
            (true, false) if x.rounded => Some(((v as u32 + 128) / 257) as u16),
            (true, false) => None,
        }
    };
    let c = [conv(rgb[0])?, conv(rgb[1])?, conv(rgb[2])?];
    match x.ct {
        ColorType::Indexed => x
            .palette
            .iter()
            .position(|p| p[3] == 255 && [p[0] as u16, p[1] as u16, p[2] as u16] == c)
            .map(|i| vec![i as u8]),
        ColorType::Grey | ColorType::GreyAlpha => {
            if c[0] != c[1] || c[1] != c[2] {
                return None;
            }
            let mut v = c[0];
            if x.bits < 8 {
                let step = 255 / ((1u16 << x.bits) - 1);
                if !v.is_multiple_of(step) {
                    return None;
                }
                v /= step;
            }
            Some(v.to_be_bytes().to_vec())
        }
        ColorType::Rgb | ColorType::Rgba => Some(c.iter().flat_map(|v| v.to_be_bytes()).collect()),
    }
}
