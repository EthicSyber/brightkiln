//! Reading a PSD or PSB file's layers into a document.
//!
//! The records come bottom first; a group is a bounding divider record (`lsct` type 3), its layers, then the
//! group's own record (type 1 or 2) holding its name, blend mode, opacity and mask. Pixels are the colour channels
//! with the transparency channel (-1); a layer's mask is its user mask (-2), or the real user mask (-3, the user
//! and vector masks as Photoshop drew them together) when there is one.

use super::{BLEND_KEYS, OTHER_BLEND_KEYS};
use crate::imaging::adjust::{ChannelMixer, Curve, Curves, Level, Levels, Posterize, Threshold};
use crate::imaging::batch::Step;
use crate::imaging::composite::BlendMode;
use crate::imaging::convert::ConvertOptions;
use crate::imaging::doc::{
    check_step, Content, DocFormat, Document, Guide, Layer, LayerMask, LoadOptions, Loaded, MAX_DEPTH,
};
use crate::imaging::psd::parse::{self, Header, ParseOptions, Record, GREY};
use crate::imaging::psd::{self as codec, damage, pixels, soft};
use crate::imaging::{Depth, ErrorKind, ImagingError, Mode, PixelFormat, Raster, Runner};

fn about(name: &str, what: impl AsRef<str>) -> ImagingError {
    ImagingError::new(ErrorKind::Format, format!("layer \"{name}\": {}", what.as_ref()))
}

/// MacRoman's upper half (0x80 to 0xFF), the encoding of Pascal layer names on the Mac and in psd-tools.
pub(super) const MAC_ROMAN: [char; 128] = [
    'Ä', 'Å', 'Ç', 'É', 'Ñ', 'Ö', 'Ü', 'á', 'à', 'â', 'ä', 'ã', 'å', 'ç', 'é', 'è', 'ê', 'ë', 'í', 'ì', 'î', 'ï', 'ñ',
    'ó', 'ò', 'ô', 'ö', 'õ', 'ú', 'ù', 'û', 'ü', '†', '°', '¢', '£', '§', '•', '¶', 'ß', '®', '©', '™', '´', '¨', '≠',
    'Æ', 'Ø', '∞', '±', '≤', '≥', '¥', 'µ', '∂', '∑', '∏', 'π', '∫', 'ª', 'º', 'Ω', 'æ', 'ø', '¿', '¡', '¬', '√', 'ƒ',
    '≈', '∆', '«', '»', '…', ' ', 'À', 'Ã', 'Õ', 'Œ', 'œ', '–', '—', '“', '”', '‘', '’', '÷', '◊', 'ÿ', 'Ÿ', '⁄', '€',
    '‹', '›', 'ﬁ', 'ﬂ', '‡', '·', '‚', '„', '‰', 'Â', 'Ê', 'Á', 'Ë', 'È', 'Í', 'Î', 'Ï', 'Ì', 'Ó', 'Ô', '', 'Ò', 'Ú',
    'Û', 'Ù', 'ı', 'ˆ', '˜', '¯', '˘', '˙', '˚', '¸', '˝', '˛', 'ˇ',
];

/// A record's name: its Unicode name (`luni`) when it has one, else the Pascal name (ASCII as it is, other bytes
/// as MacRoman).
fn name_of(r: &Record<'_>) -> String {
    if let Some(b) = r.block(b"luni") {
        let d = b.data.data;
        if d.len() >= 4 {
            let n = u32::from_be_bytes([d[0], d[1], d[2], d[3]]) as usize;
            let units: Vec<u16> =
                d[4..].chunks(2).filter(|c| c.len() == 2).take(n).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            let mut s = String::from_utf16_lossy(&units);
            while s.ends_with('\0') {
                s.pop();
            }
            return s;
        }
    }
    r.name.iter().map(|&b| if b < 128 { b as char } else { MAC_ROMAN[b as usize - 128] }).collect()
}

/// The section divider type: 0 a layer, 1 or 2 a group's own record, 3 the bottom of a group.
fn divider(r: &Record<'_>) -> (u32, Option<[u8; 4]>) {
    let b = r.block(b"lsct").or_else(|| r.block(b"lsdk"));
    let Some(b) = b else { return (0, None) };
    let d = b.data.data;
    if d.len() < 4 {
        return (0, None);
    }
    let t = u32::from_be_bytes([d[0], d[1], d[2], d[3]]);
    let key = (d.len() >= 12 && &d[4..8] == b"8BIM").then(|| [d[8], d[9], d[10], d[11]]);
    (t, key)
}

fn blend_of(key: &[u8; 4]) -> Result<BlendMode, String> {
    if let Some((b, _)) = BLEND_KEYS.iter().find(|(_, k)| *k == key) {
        return Ok(*b);
    }
    if let Some((_, n)) = OTHER_BLEND_KEYS.iter().find(|(k, _)| *k == key) {
        return Err(format!("the {n} blend mode is not one brightkiln draws: read as normal"));
    }
    Err(format!("the blend mode \"{}\" is unknown: read as normal", String::from_utf8_lossy(key)))
}

fn u16at(d: &[u8], i: usize) -> Option<u16> {
    d.get(i..i + 2).map(|s| u16::from_be_bytes([s[0], s[1]]))
}

/// Adjustment keys brightkiln does not map, with their names.
const DROPPED: [(&[u8; 4], &str); 12] = [
    (b"brit", "brightness/contrast"),
    (b"hue ", "hue/saturation"),
    (b"hue2", "hue/saturation"),
    (b"blnc", "colour balance"),
    (b"blwh", "black & white"),
    (b"phfl", "photo filter"),
    (b"expA", "exposure"),
    (b"vibA", "vibrance"),
    (b"selc", "selective colour"),
    (b"grdm", "gradient map"),
    (b"clrL", "colour lookup"),
    (b"CgEd", "brightness/contrast"),
];

/// What an adjustment record maps to: a step (with warnings), or why it is dropped.
enum Adj {
    None,
    Step(Step, Vec<String>),
    Dropped(String),
}

fn level(d: &[u8], i: usize) -> Option<Level> {
    let at = 2 + i * 10;
    let v = |k: usize| u16at(d, at + 2 * k).map(|x| x as f32);
    Some(Level {
        in_black: v(0)? / 255.0,
        in_white: v(1)? / 255.0,
        out_black: v(2)? / 255.0,
        out_white: v(3)? / 255.0,
        gamma: v(4)? / 100.0,
    })
}

/// A curve's points `(output, input)` read from `d` at `at`: the curve and where the next begins.
fn curve_at(d: &[u8], at: usize) -> Option<(Vec<[f32; 2]>, usize)> {
    let n = u16at(d, at)? as usize;
    if !(2..=19).contains(&n) {
        return None;
    }
    let mut pts = Vec::with_capacity(n);
    for k in 0..n {
        let o = u16at(d, at + 2 + 4 * k)? as f32;
        let i = u16at(d, at + 4 + 4 * k)? as f32;
        pts.push([i / 255.0, o / 255.0]);
    }
    Some((pts, at + 2 + 4 * n))
}

/// The curves by channel (0 the master, 1 to 3 red, green, blue): the extra `Crv ` section when there is one
/// (it names each curve's channel), else the main records.
fn curves(d: &[u8]) -> Option<Vec<(u16, Vec<[f32; 2]>)>> {
    if d.len() < 7 || d[0] != 0 {
        return None;
    }
    let version = u16at(d, 1)?;
    let count_map = u32::from_be_bytes([d[3], d[4], d[5], d[6]]);
    let (ids, count): (Vec<u16>, usize) = match version {
        1 => {
            let ids: Vec<u16> = (0..32).filter(|b| count_map >> b & 1 == 1).collect();
            let n = ids.len();
            (ids, n)
        }
        4 => ((0..count_map.min(64) as u16).collect(), count_map.min(64) as usize),
        _ => return None,
    };
    let mut at = 7;
    let mut main = Vec::with_capacity(count);
    for id in ids.iter().take(count) {
        let (pts, next) = curve_at(d, at)?;
        main.push((*id, pts));
        at = next;
    }
    if d.get(at..at + 4) == Some(b"Crv ") {
        let n = d.get(at + 6..at + 10).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))? as usize;
        let mut pos = at + 10;
        let mut extra = Vec::new();
        for _ in 0..n.min(64) {
            let id = u16at(d, pos)?;
            let (pts, next) = curve_at(d, pos + 2)?;
            extra.push((id, pts));
            pos = next;
        }
        return Some(extra);
    }
    Some(main)
}

fn adjustment(r: &Record<'_>, h: &Header) -> Adj {
    let grey = h.mode == GREY;
    if r.block(b"nvrt").is_some() {
        return Adj::Step(Step::Invert(Default::default()), Vec::new());
    }
    if let Some(b) = r.block(b"post") {
        return match u16at(b.data.data, 0) {
            Some(n @ 2..=255) => {
                let w = if n > 2 {
                    vec![format!(
                        "posterize to {n} levels: Photoshop's bands are equal steps, brightkiln rounds to the \
                         nearest level (they differ above 2 levels)"
                    )]
                } else {
                    Vec::new()
                };
                Adj::Step(Step::Posterize(Posterize { levels: n as u32, ..Default::default() }), w)
            }
            _ => Adj::Dropped("a posterize adjustment with no level count in 2..255".into()),
        };
    }
    if let Some(b) = r.block(b"thrs") {
        return match u16at(b.data.data, 0) {
            Some(n @ 1..=255) => {
                let w = if grey {
                    Vec::new()
                } else {
                    vec!["threshold: Photoshop weighs the colour channels differently from Rec. 709 luma".into()]
                };
                Adj::Step(Step::Threshold(Threshold { level: n as f32 / 255.0, ..Default::default() }), w)
            }
            _ => Adj::Dropped("a threshold adjustment with no level in 1..255".into()),
        };
    }
    if let Some(b) = r.block(b"levl") {
        let d = b.data.data;
        let master = level(d, 0);
        let Some(master) = master else { return Adj::Dropped("a levels adjustment cut short".into()) };
        let mut l = Levels { master, ..Default::default() };
        let mut w = Vec::new();
        if !grey {
            match (level(d, 1), level(d, 2), level(d, 3)) {
                (Some(r), Some(g), Some(b)) => (l.red, l.green, l.blue) = (r, g, b),
                _ => return Adj::Dropped("a levels adjustment cut short".into()),
            }
        }
        if (4..29).any(|i| level(d, i).is_some_and(|x| !x.is_identity())) {
            w.push("levels of other channels are not kept".into());
        }
        return Adj::Step(Step::Levels(l), w);
    }
    if let Some(b) = r.block(b"curv") {
        let Some(list) = curves(b.data.data) else {
            return Adj::Dropped("a curves adjustment brightkiln cannot read (cut short, or stored as a map)".into());
        };
        let mut c = Curves::default();
        let mut w = Vec::new();
        let mut spline = false;
        for (id, pts) in list {
            spline |= pts.len() > 2;
            let slot = match (id, grey) {
                (0, _) => &mut c.master,
                (1, false) => &mut c.red,
                (2, false) => &mut c.green,
                (3, false) => &mut c.blue,
                _ => {
                    if !w.iter().any(|x: &String| x.starts_with("curves of other")) {
                        w.push("curves of other channels are not kept".into());
                    }
                    continue;
                }
            };
            *slot = Curve::new(pts);
        }
        if spline {
            w.push(
                "curves of more than two points: Photoshop draws its own spline through them, brightkiln a \
                 monotone one (they may differ slightly)"
                    .into(),
            );
        }
        return Adj::Step(Step::Curves(c), w);
    }
    if let Some(b) = r.block(b"mixr") {
        let d = b.data.data;
        let mono = u16at(d, 2).unwrap_or(0) != 0;
        let rec = |k: usize| -> Option<[f32; 5]> {
            let at = 4 + k * 10;
            let v = |i: usize| u16at(d, at + 2 * i).map(|x| x as i16 as f32 / 100.0);
            Some([v(0)?, v(1)?, v(2)?, 0.0, v(4)?])
        };
        let rows = if mono || grey {
            rec(0).map(|r| [r, r, r])
        } else {
            match (rec(0), rec(1), rec(2)) {
                (Some(a), Some(b), Some(c)) => Some([a, b, c]),
                _ => None,
            }
        };
        let Some(mut rows) = rows else { return Adj::Dropped("a channel mixer adjustment cut short".into()) };
        if grey {
            // a grey image's one channel: its weight on red (red = green = blue in the document)
            for r in &mut rows {
                *r = [r[0], 0.0, 0.0, 0.0, r[4]];
            }
        }
        let m = [rows[0], rows[1], rows[2], [0.0, 0.0, 0.0, 1.0, 0.0]];
        return Adj::Step(Step::ChannelMixer(ChannelMixer { matrix: m, ..Default::default() }), Vec::new());
    }
    for (k, n) in DROPPED {
        if r.block(k).is_some() {
            return Adj::Dropped(format!("a {n} adjustment layer is not kept"));
        }
    }
    Adj::None
}

/// The decoded pixels and mask of one record.
#[derive(Default)]
struct Px {
    raster: Option<Raster>,
    mask: Option<LayerMask>,
    warnings: Vec<ImagingError>,
}

/// What a record needs decoded.
#[derive(Clone, Copy)]
struct Need {
    pixels: bool,
}

struct Ctx<'o> {
    h: Header,
    o: &'o LoadOptions,
}

impl Ctx<'_> {
    fn depth(&self) -> Depth {
        if self.h.depth == 16 {
            Depth::U16
        } else {
            Depth::U8
        }
    }

    fn check_dims(&self, w: u64, h: u64, what: &str) -> Result<(), ImagingError> {
        let l = &self.o.open.limits;
        if w > l.max_width as u64 || h > l.max_height as u64 || w * h > l.max_pixels {
            return Err(ImagingError::limit(format!("{what} of {w} x {h} pixels is larger than the limits allow")));
        }
        Ok(())
    }

    /// One channel's plane (big-endian samples), damage reported through `w`.
    fn plane(
        &self,
        c: &parse::Channel<'_>,
        w: u32,
        h: u32,
        warn: &mut Vec<ImagingError>,
    ) -> Result<Vec<u8>, ImagingError> {
        let p = pixels::decode(c.data.data, c.data.at, w, (h, h), self.h.depth, self.h.psb())?;
        if let Some(e) = p.damage {
            damage(self.o.open.allow_partial, warn, e)?;
        }
        if let Some(e) = p.soft {
            soft(self.o.open.strict, warn, e)?;
        }
        Ok(p.data)
    }

    fn decode(&self, r: &Record<'_>, need: Need, name: &str) -> Result<Px, ImagingError> {
        let mut px = Px::default();
        let wide = self.h.depth == 16;
        let sb = if wide { 2 } else { 1 };
        let ncol: i16 = if self.h.mode == GREY { 1 } else { 3 };
        if need.pixels {
            let (w, h) = ((r.rect[3] as i64 - r.rect[1] as i64) as u64, (r.rect[2] as i64 - r.rect[0] as i64) as u64);
            self.check_dims(w, h, "a layer")?;
            let (w, h) = (w as u32, h as u32);
            let n = w as usize * h as usize;
            let get = |id: i16, warn: &mut Vec<ImagingError>| -> Result<Option<Vec<u8>>, ImagingError> {
                match r.channels.iter().find(|c| c.id == id) {
                    Some(c) => self.plane(c, w, h, warn).map(Some),
                    None => Ok(None),
                }
            };
            let mut planes = Vec::with_capacity(4);
            let mut missing = false;
            for id in 0..ncol {
                let p = get(id, &mut px.warnings)?;
                missing |= p.is_none() && n > 0;
                planes.push(p);
            }
            if missing {
                px.warnings.push(about(name, "a colour channel is missing: read as 0"));
            }
            let alpha = get(-1, &mut px.warnings)?;
            let mut out = crate::imaging::raster::alloc_zeroed(n * 4 * sb)?;
            let full: u16 = if wide { 65535 } else { 255 };
            for i in 0..n {
                let s = |p: &Option<Vec<u8>>| -> u16 {
                    match p {
                        Some(p) if wide => u16::from_be_bytes([p[2 * i], p[2 * i + 1]]),
                        Some(p) => p[i] as u16,
                        None => 0,
                    }
                };
                let a = if alpha.is_some() { s(&alpha) } else { full };
                let rgb = if ncol == 1 { [s(&planes[0]); 3] } else { [s(&planes[0]), s(&planes[1]), s(&planes[2])] };
                for (c, v) in rgb.into_iter().chain([a]).enumerate() {
                    if wide {
                        out[(i * 4 + c) * 2..(i * 4 + c) * 2 + 2].copy_from_slice(&v.to_ne_bytes());
                    } else {
                        out[i * 4 + c] = v as u8;
                    }
                }
            }
            px.raster = Some(Raster::from_bytes(w, h, PixelFormat::new(Mode::Rgba, self.depth()), &out)?);
        }
        // the mask: the real user mask when there is one, else the user mask
        if let Some(m) = &r.mask {
            let real = r.channels.iter().find(|c| c.id == -3);
            let (ch, rect, default, flags) = match (real, m.real) {
                (Some(c), Some((f, b, rc))) => (Some(c), rc, b, f),
                _ => (r.channels.iter().find(|c| c.id == -2), m.rect, m.default, m.flags),
            };
            if let Some(ch) = ch {
                let (w, h) = ((rect[3] as i64 - rect[1] as i64), (rect[2] as i64 - rect[0] as i64));
                if w < 0 || h < 0 {
                    px.warnings.push(about(name, "its mask's rectangle is upside down: the mask is not kept"));
                } else {
                    self.check_dims(w as u64, h as u64, "a layer mask")?;
                    let (w, h) = (w as u32, h as u32);
                    let mut p = self.plane(ch, w, h, &mut px.warnings)?;
                    let invert = flags & 4 != 0;
                    let mut def = default;
                    if invert {
                        for b in p.iter_mut() {
                            *b = !*b;
                        }
                        def = 255 - def;
                    }
                    if let Some(d) = m.density.filter(|&d| d < 255) {
                        // coverage' = 1 − density·(1 − coverage)
                        let full = if wide { 65535u32 } else { 255 };
                        let apply = |v: u32| full - (d as u32 * (full - v) + 127) / 255;
                        if wide {
                            for s in p.as_chunks_mut::<2>().0 {
                                let v = apply(u16::from_be_bytes(*s) as u32) as u16;
                                *s = v.to_be_bytes();
                            }
                        } else {
                            for b in p.iter_mut() {
                                *b = apply(*b as u32) as u8;
                            }
                        }
                        if def == 0 {
                            px.warnings.push(about(name, "its mask's density outside the mask is not kept"));
                        }
                    }
                    if m.feather.is_some_and(|f| f != 0.0) {
                        px.warnings.push(about(name, "its mask's feather is not kept"));
                    }
                    if def != 0 && def != 255 {
                        px.warnings.push(about(
                            name,
                            format!(
                                "its mask's colour outside it is {def}: read as {}",
                                if def >= 128 { 255 } else { 0 }
                            ),
                        ));
                    }
                    if wide {
                        for s in p.as_chunks_mut::<2>().0 {
                            *s = u16::from_be_bytes(*s).to_ne_bytes();
                        }
                    }
                    let raster = Raster::from_bytes(w, h, PixelFormat::new(Mode::Grey, self.depth()), &p)?;
                    let mut lm = LayerMask::new(raster, rect[1], rect[0]);
                    lm.reveal_outside = def >= 128;
                    lm.enabled = flags & 2 == 0;
                    px.mask = Some(lm);
                }
            }
        }
        Ok(px)
    }
}

/// The settings every kind of layer takes from its record.
fn settings(l: &mut Layer, r: &Record<'_>, group: bool, w: &mut Vec<ImagingError>) {
    let name = l.name.clone();
    l.visible = r.flags & 2 == 0;
    l.opacity = r.opacity as f32 / 255.0;
    l.clip = r.clipping != 0;
    if !group {
        match blend_of(&r.blend) {
            Ok(b) => l.blend = b,
            Err(_) if &r.blend == b"pass" => {
                w.push(about(&name, "pass-through on a layer that is not a group: read as normal"))
            }
            Err(m) => w.push(about(&name, m)),
        }
    }
    if let Some(b) = r.block(b"lspf") {
        let d = b.data.data;
        if d.len() >= 4 {
            let f = u32::from_be_bytes([d[0], d[1], d[2], d[3]]);
            l.locked = f & 0x8000_0000 != 0 || f & 6 == 6;
        }
    }
    if let Some(b) = r.block(b"iOpa") {
        if let Some(&f) = b.data.data.first() {
            if f != 255 {
                l.opacity *= f as f32 / 255.0;
                w.push(about(&name, format!("fill opacity {f} is folded into the opacity")));
            }
        }
    }
    if r.block(b"clbl").and_then(|b| b.data.data.first().copied()) == Some(0) {
        w.push(about(&name, "\"blend clipped layers as group\" off: drawn as on"));
    }
    if r.block(b"infx").and_then(|b| b.data.data.first().copied()).is_some_and(|v| v != 0) {
        w.push(about(&name, "\"blend interior effects as group\" is not kept"));
    }
    if r.block(b"knko").and_then(|b| b.data.data.first().copied()).is_some_and(|v| v != 0) {
        w.push(about(&name, "knockout is not kept"));
    }
    let ranges = r.ranges;
    if !ranges.is_empty() && !ranges.chunks(4).all(|c| c == [0u8, 0, 255, 255]) {
        w.push(about(&name, "its blend-if ranges are not kept"));
    }
    for (k, what) in [
        (b"lfx2", "its layer effects are not drawn"),
        (b"lmfx", "its layer effects are not drawn"),
        (b"TySh", "a text layer: read as its pixels"),
        (b"tySh", "a text layer: read as its pixels"),
        (b"SoLd", "a smart object: read as its pixels"),
        (b"SoLE", "a smart object: read as its pixels"),
        (b"PlLd", "a smart object: read as its pixels"),
        (b"SoCo", "a fill layer: read as its pixels"),
        (b"GdFl", "a fill layer: read as its pixels"),
        (b"PtFl", "a fill layer: read as its pixels"),
        (b"vstk", "its vector stroke is not kept"),
        (b"artb", "an artboard: read as a group"),
    ] {
        if r.block(k).is_some() && !w.iter().any(|x| x.message == about(&name, what).message) {
            w.push(about(&name, what));
        }
    }
    if r.block(b"lrFX").is_some() && r.block(b"lfx2").is_none() {
        w.push(about(&name, "its layer effects are not drawn"));
    }
    if r.block(b"vmsk").is_some() || r.block(b"vsms").is_some() {
        let real = r.channels.iter().any(|c| c.id == -3) && r.mask.is_some_and(|m| m.real.is_some());
        w.push(about(
            &name,
            if real {
                "its vector mask is read as pixels, merged into its layer mask"
            } else {
                "its vector mask is not kept"
            },
        ));
    }
}

pub(super) fn read(bytes: &[u8], o: &LoadOptions) -> Result<Loaded, ImagingError> {
    let mut w = Vec::new();
    let po = ParseOptions {
        strict: o.open.strict,
        allow_partial: o.open.allow_partial,
        max_layers: o.max_layers,
        layers: true,
    };
    let f = parse::parse(bytes, &po, &mut w)?;
    let h = f.header;
    let ctx = Ctx { h, o };
    ctx.check_dims(h.width as u64, h.height as u64, "the canvas")?;
    let meta = codec::meta(&f, &o.open, &mut w)?;
    let fmt = DocFormat::Psd;

    // layer info with no records (as brightkiln writes an empty document): an empty document
    if codec::layered(&h) && f.layers.is_some() && !f.has_layers() {
        let mut doc = Document::new(h.width, h.height, ctx.depth())?;
        doc.set_meta(meta);
        put_guides(&f, &mut doc, &mut w);
        return Ok(Loaded { document: doc, format: fmt, warnings: w });
    }
    // files whose layers are not read: the flattened image as one layer
    if !codec::layered(&h) || !f.has_layers() {
        if !codec::layered(&h) && f.has_layers() {
            w.push(ImagingError::format(format!(
                "the layers of a {}-bit {} file are not read: its flattened image is",
                h.depth,
                parse::mode_name(h.mode)
            )));
        }
        match (h.mode, h.depth) {
            (parse::LAB | parse::MULTICHANNEL, _) => {
                return Err(ImagingError::format(format!("{} PSD files are not supported", parse::mode_name(h.mode))))
            }
            (_, 32) => return Err(ImagingError::format("32-bit PSD files are not supported")),
            _ => {}
        }
        let r = codec::composite(&f, &o.open, &mut w)?;
        let depth = if r.format().depth == Depth::U16 { Depth::U16 } else { Depth::U8 };
        let mut doc = Document::new(h.width, h.height, depth)?;
        doc.set_meta(meta);
        let r = r.convert(doc.format(), &ConvertOptions::default())?;
        doc.push(Layer::pixels("Background", r))?;
        put_guides(&f, &mut doc, &mut w);
        return Ok(Loaded { document: doc, format: fmt, warnings: w });
    }

    let records = f.layers.as_ref().map(|l| &l.records[..]).unwrap_or(&[]);
    let mut doc = Document::new(h.width, h.height, ctx.depth())?;
    doc.set_meta(meta);

    // what each record needs, and the document's bytes before decoding
    let mut adj = Vec::with_capacity(records.len());
    let mut needs = Vec::with_capacity(records.len());
    let mut bytes_total = 0u64;
    let bpp = doc.format().bytes_per_pixel() as u64;
    for r in records {
        let (t, _) = divider(r);
        let a = if t == 0 { adjustment(r, &h) } else { Adj::None };
        let pixels = t == 0 && matches!(a, Adj::None);
        let area =
            |rc: [i32; 4]| (rc[3] as i64 - rc[1] as i64).max(0) as u64 * (rc[2] as i64 - rc[0] as i64).max(0) as u64;
        if pixels {
            bytes_total = bytes_total.saturating_add(area(r.rect).saturating_mul(bpp));
        }
        if let Some(m) = &r.mask {
            bytes_total = bytes_total.saturating_add(area(m.rect).saturating_mul(bpp / 4));
        }
        if bytes_total > o.max_document_bytes {
            return Err(ImagingError::limit("the document's pixels are more than the limits allow"));
        }
        adj.push(a);
        needs.push(Need { pixels });
    }

    // the channels, decoded on threads
    let runner = match &o.cancel {
        Some(c) => Runner::new(o.open.threads).with_cancel(c.clone()),
        None => Runner::new(o.open.threads),
    };
    let names: Vec<String> = records.iter().map(name_of).collect();
    let mut px = runner.items(records.len(), |i| ctx.decode(&records[i], needs[i], &names[i]))?;

    // the tree, bottom up
    let mut stack: Vec<Vec<Layer>> = vec![Vec::new()];
    for (i, r) in records.iter().enumerate() {
        let p = std::mem::take(&mut px[i]);
        w.extend(p.warnings);
        let name = names[i].clone();
        let (t, key) = divider(r);
        match t {
            3 => {
                if stack.len() >= MAX_DEPTH {
                    return Err(ImagingError::limit(format!("groups nest more than {MAX_DEPTH} deep")).at(r.at as u64));
                }
                stack.push(Vec::new());
                continue;
            }
            1 | 2 => {
                let children = if stack.len() > 1 {
                    stack.pop().unwrap_or_default()
                } else {
                    w.push(about(&name, "a group's record without the start of the group: read as an empty group"));
                    Vec::new()
                };
                let key = key.unwrap_or(r.blend);
                let mut l = Layer::group(&name);
                let pass = &key == b"pass";
                l.content = Content::Group { children, pass_through: pass };
                settings(&mut l, r, true, &mut w);
                if !pass {
                    match blend_of(&key) {
                        Ok(b) => l.blend = b,
                        Err(m) => w.push(about(&name, m)),
                    }
                }
                l.mask = p.mask;
                stack.last_mut().expect("the root stack").push(l);
                continue;
            }
            0 => {}
            t => w.push(about(&name, format!("an unknown section type {t}: read as a layer"))),
        }
        let mut l = match std::mem::replace(&mut adj[i], Adj::None) {
            Adj::Step(step, notes) => {
                if let Err(e) = check_step(&step) {
                    w.push(about(&name, format!("an adjustment brightkiln cannot draw ({}): not kept", e.message)));
                    continue;
                }
                for n in notes {
                    w.push(about(&name, n));
                }
                Layer::adjustment(&name, step)
            }
            Adj::Dropped(why) => {
                w.push(about(&name, why));
                continue;
            }
            Adj::None => {
                let raster = match p.raster {
                    Some(r) => r,
                    None => Raster::new(0, 0, doc.format())?,
                };
                Layer::pixels_at(&name, raster, r.rect[1], r.rect[0])
            }
        };
        settings(&mut l, r, false, &mut w);
        l.mask = p.mask;
        stack.last_mut().expect("the root stack").push(l);
    }
    while stack.len() > 1 {
        let inner = stack.pop().unwrap_or_default();
        w.push(ImagingError::format("a group is not closed: its layers are read into the stack holding it"));
        stack.last_mut().expect("the root stack").extend(inner);
    }
    for l in stack.pop().unwrap_or_default() {
        doc.push(l)?;
    }
    if f.header.channels > h.colour_channels() + 1 {
        w.push(ImagingError::format("alpha or spot channels (saved selections) are not kept"));
    }
    put_guides(&f, &mut doc, &mut w);
    Ok(Loaded { document: doc, format: fmt, warnings: w })
}

/// The guides of the grid and guides resource (1032; positions in 1/32 pixel), put in the document. A resource
/// that cannot be read is a warning (the guides are left out).
fn put_guides(f: &parse::File<'_>, doc: &mut Document, w: &mut Vec<ImagingError>) {
    let Some(r) = f.resource(crate::imaging::psd::RES_GRID_GUIDES) else { return };
    let d = r.data.data;
    let be = |k: usize| d.get(k..k + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    let read = || -> Option<Vec<Guide>> {
        let n = be(12)? as usize;
        if n > crate::imaging::doc::MAX_GUIDES || d.len() < 16 + 5 * n {
            return None;
        }
        (0..n)
            .map(|k| {
                let at = be(16 + 5 * k)? as i32 as f64 / 32.0;
                match d[16 + 5 * k + 4] {
                    0 => Some(Guide::Vertical(at)),
                    1 => Some(Guide::Horizontal(at)),
                    _ => None,
                }
            })
            .collect()
    };
    match read() {
        Some(g) => {
            if doc.set_guides(g).is_err() {
                w.push(ImagingError::format("the guides could not be kept"));
            }
        }
        None => w.push(ImagingError::format("the grid and guides resource cannot be read: its guides are not kept")),
    }
}
