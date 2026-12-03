//! Writing a document as a PSD file: the layers (baked where PSD cannot hold an adjustment exactly) as layer
//! records bottom first, groups between a bounding divider and their own record; each channel compressed on its
//! own (run-length rows, raw, or ZIP with prediction); 16-bit layer info in an `Lr16` block, as Photoshop writes
//! it; the flattened document as the composite (over white where it is transparent, as Photoshop stores it);
//! metadata as image resources.

use super::{Baker, PsdCompression, PsdFile, PsdGrey, PsdOptions, BLEND_KEYS};
use crate::compress::{deflate_with, DeflateOptions, Format as Wrap};
use crate::imaging::adjust::{Curve, Level};
use crate::imaging::batch::Step;
use crate::imaging::composite::BlendMode;
use crate::imaging::doc::{Content, Document, Layer, RenderOptions};
use crate::imaging::filter::Light;
use crate::imaging::psd::{RES_EXIF, RES_ICC, RES_RESOLUTION, RES_VERSION, RES_XMP, XMP_KEY};
use crate::imaging::tiff::pack_rows;
use crate::imaging::{DensityUnit, Depth, ErrorKind, ImagingError, Mode, PixelFormat, Raster, Runner};

/// PSD's largest side.
const MAX_SIDE: u32 = 30_000;

fn about(name: &str, what: impl AsRef<str>) -> ImagingError {
    ImagingError::new(ErrorKind::Format, format!("layer \"{name}\": {}", what.as_ref()))
}

/// `v` as `k / n` exactly, `k` in `lo..=hi`.
fn grid(v: f32, n: f32, lo: i32, hi: i32) -> Option<i32> {
    let k = (v * n).round();
    (k.is_finite() && k / n == v && (lo as f32..=hi as f32).contains(&k)).then_some(k as i32)
}

fn plain(light: Light, dither: bool) -> bool {
    matches!(light, Light::Auto | Light::Stored) && !dither
}

fn level_codes(l: &Level) -> Option<[u16; 5]> {
    let c = |v| grid(v, 255.0, 0, 255).map(|k| k as u16);
    let (ib, iw, ob, ow) = (c(l.in_black)?, c(l.in_white)?, c(l.out_black)?, c(l.out_white)?);
    let g = grid(l.gamma, 100.0, 10, 999)? as u16;
    (ib <= 253 && iw >= 2).then_some([ib, iw, ob, ow, g])
}

fn curve_codes(c: &Curve) -> Option<Vec<(u16, u16)>> {
    if !(2..=19).contains(&c.points.len()) {
        return None;
    }
    c.points.iter().map(|p| Some((grid(p[1], 255.0, 0, 255)? as u16, grid(p[0], 255.0, 0, 255)? as u16))).collect()
}

fn mixer_codes(m: &[[f32; 5]; 4]) -> Option<[[i16; 4]; 3]> {
    if m[3] != [0.0, 0.0, 0.0, 1.0, 0.0] || (0..3).any(|r| m[r][3] != 0.0) {
        return None;
    }
    let mut out = [[0i16; 4]; 3];
    for r in 0..3 {
        for (k, c) in [0usize, 1, 2, 4].into_iter().enumerate() {
            out[r][k] = grid(m[r][c], 100.0, -200, 200)? as i16;
        }
    }
    Some(out)
}

/// Whether PSD holds `s` exactly; `grey` asks it to act on grey alike (a greyscale file has one channel).
pub(super) fn holds(s: &Step, grey: bool) -> bool {
    let dith = |b: &crate::imaging::adjust::AdjustOptions| b.dither != Default::default();
    match s {
        Step::Invert(b) => plain(b.light, dith(b)),
        Step::Posterize(p) => plain(p.base.light, dith(&p.base)) && (2..=255).contains(&p.levels),
        Step::Threshold(t) => {
            plain(t.base.light, dith(&t.base)) && !t.per_channel && grid(t.level, 255.0, 1, 255).is_some()
        }
        Step::Levels(l) => {
            plain(l.base.light, dith(&l.base))
                && l.clip
                && l.alpha.is_identity()
                && [&l.master, &l.red, &l.green, &l.blue].iter().all(|x| level_codes(x).is_some())
                && (!grey || [&l.red, &l.green, &l.blue].iter().all(|x| x.is_identity()))
        }
        Step::Curves(c) => {
            plain(c.base.light, dith(&c.base))
                && c.alpha.is_identity()
                && [&c.master, &c.red, &c.green, &c.blue].iter().all(|x| curve_codes(x).is_some())
                && (!grey || [&c.red, &c.green, &c.blue].iter().all(|x| x.is_identity()))
        }
        Step::ChannelMixer(m) => {
            plain(m.base.light, dith(&m.base))
                && mixer_codes(&m.matrix).is_some()
                && (!grey
                    || (m.matrix[0] == m.matrix[1]
                        && m.matrix[1] == m.matrix[2]
                        && m.matrix[0][1] == 0.0
                        && m.matrix[0][2] == 0.0))
        }
        _ => false,
    }
}

/// The adjustment's tagged block, and a note when Photoshop draws it its own way.
fn adjustment_block(s: &Step, grey: bool) -> Option<([u8; 4], Vec<u8>, Option<String>)> {
    Some(match s {
        Step::Invert(_) => (*b"nvrt", Vec::new(), None),
        Step::Posterize(p) => {
            let note = (p.levels > 2).then(|| {
                format!("posterize to {} levels: Photoshop's bands are equal steps (they differ above 2)", p.levels)
            });
            (*b"post", [(p.levels as u16).to_be_bytes(), [0, 0]].concat(), note)
        }
        Step::Threshold(t) => {
            let k = grid(t.level, 255.0, 1, 255)? as u16;
            let note = (!grey).then(|| "threshold: Photoshop weighs the colour channels its own way".to_string());
            (*b"thrs", [k.to_be_bytes(), [0, 0]].concat(), note)
        }
        Step::Levels(l) => {
            let mut d = 2u16.to_be_bytes().to_vec();
            let id = [0u16, 255, 0, 255, 100];
            let recs = [level_codes(&l.master)?, level_codes(&l.red)?, level_codes(&l.green)?, level_codes(&l.blue)?];
            for i in 0..29 {
                for v in recs.get(i).copied().unwrap_or(id) {
                    d.extend(v.to_be_bytes());
                }
            }
            (*b"levl", d, None)
        }
        Step::Curves(c) => {
            let all = [(0u16, &c.master), (1, &c.red), (2, &c.green), (3, &c.blue)];
            let mut used: Vec<(u16, Vec<(u16, u16)>)> = Vec::new();
            for (id, cv) in all {
                if id == 0 || !cv.is_identity() {
                    used.push((id, curve_codes(cv)?));
                }
            }
            let mut map = 0u32;
            for (id, _) in &used {
                map |= 1 << id;
            }
            let mut d = vec![0];
            d.extend(1u16.to_be_bytes());
            d.extend(map.to_be_bytes());
            let pts = |d: &mut Vec<u8>, p: &[(u16, u16)]| {
                d.extend((p.len() as u16).to_be_bytes());
                for (o, i) in p {
                    d.extend(o.to_be_bytes());
                    d.extend(i.to_be_bytes());
                }
            };
            for (_, p) in &used {
                pts(&mut d, p);
            }
            // the extra section naming each curve's channel (what psd-tools reads)
            d.extend(b"Crv ");
            d.extend(4u16.to_be_bytes());
            d.extend((used.len() as u32).to_be_bytes());
            for (id, p) in &used {
                d.extend(id.to_be_bytes());
                pts(&mut d, p);
            }
            let note = used
                .iter()
                .any(|(_, p)| p.len() > 2)
                .then(|| "curves of more than two points: Photoshop draws its own spline through them".to_string());
            (*b"curv", d, note)
        }
        Step::ChannelMixer(m) => {
            let rows = mixer_codes(&m.matrix)?;
            let mut d = 1u16.to_be_bytes().to_vec();
            d.extend(0u16.to_be_bytes());
            for r in rows.iter().copied().chain([[0i16; 4]]) {
                for v in [r[0], r[1], r[2], 0, r[3]] {
                    d.extend(v.to_be_bytes());
                }
            }
            (*b"mixr", d, None)
        }
        _ => return None,
    })
}

/// The Pascal name: MacRoman, other characters as `?`, at most 255 bytes.
fn pascal(name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for c in name.chars() {
        if out.len() == 255 {
            break;
        }
        let b = if c.is_ascii() {
            c as u8
        } else {
            super::read::MAC_ROMAN.iter().position(|&m| m == c).map_or(b'?', |i| 128 + i as u8)
        };
        out.push(b);
    }
    out
}

fn unicode(name: &str) -> Vec<u8> {
    let units: Vec<u16> = name.encode_utf16().collect();
    let mut d = (units.len() as u32).to_be_bytes().to_vec();
    for u in units {
        d.extend(u.to_be_bytes());
    }
    if !d.len().is_multiple_of(4) {
        d.extend([0, 0]);
    }
    d
}

/// A channel to write: its id, size and samples (big-endian planes).
struct Chan {
    id: i16,
    w: u32,
    h: u32,
    plane: Vec<u8>,
}

/// A layer record to write.
struct Rec {
    name: String,
    /// Top, left, bottom, right.
    rect: [i32; 4],
    chans: Vec<Chan>,
    blend: [u8; 4],
    opacity: u8,
    clip: bool,
    flags: u8,
    mask: Option<([i32; 4], u8, u8)>,
    blocks: Vec<([u8; 4], Vec<u8>)>,
}

struct Ctx<'o> {
    grey: bool,
    depth: Depth,
    o: &'o PsdOptions,
    warnings: Vec<ImagingError>,
}

impl Ctx<'_> {
    fn sb(&self) -> usize {
        if self.depth == Depth::U16 {
            2
        } else {
            1
        }
    }

    /// The big-endian plane of sample `c` of the interleaved native-endian `px` (`n` samples a pixel).
    fn plane(&self, px: &[u8], n: usize, c: usize) -> Vec<u8> {
        let sb = self.sb();
        let count = px.len() / (n * sb);
        let mut out = Vec::with_capacity(count * sb);
        for i in 0..count {
            let at = (i * n + c) * sb;
            if sb == 2 {
                out.extend(u16::from_ne_bytes([px[at], px[at + 1]]).to_be_bytes());
            } else {
                out.push(px[at]);
            }
        }
        out
    }

    fn opacity(&mut self, l: &Layer) -> u8 {
        let k = (l.opacity.clamp(0.0, 1.0) * 255.0).round();
        if k / 255.0 != l.opacity {
            self.warnings.push(about(&l.name, format!("opacity {} rounded to {k}/255", l.opacity)));
        }
        k as u8
    }

    fn rect(name: &str, x: i32, y: i32, w: u32, h: u32) -> Result<[i32; 4], ImagingError> {
        let r = x as i64 + w as i64;
        let b = y as i64 + h as i64;
        if r > i32::MAX as i64 || b > i32::MAX as i64 {
            return Err(ImagingError::limit(format!("layer \"{name}\" reaches past where PSD can place it")));
        }
        Ok([y, x, b as i32, r as i32])
    }

    fn common(&mut self, l: &Layer, rec: &mut Rec) -> Result<(), ImagingError> {
        rec.opacity = self.opacity(l);
        rec.clip = l.clip;
        if !l.visible {
            rec.flags |= 2;
        }
        rec.blocks.push((*b"luni", unicode(&l.name)));
        if l.locked {
            rec.blocks.push((*b"lspf", 0x8000_0000u32.to_be_bytes().to_vec()));
        }
        if let Some(m) = &l.mask {
            let r = &m.raster;
            let rect = Ctx::rect(&l.name, m.x, m.y, r.width(), r.height())?;
            let px = r.convert(PixelFormat::new(Mode::Grey, self.depth), &Default::default())?.to_bytes();
            rec.chans.push(Chan { id: -2, w: r.width(), h: r.height(), plane: self.plane(&px, 1, 0) });
            rec.mask = Some((rect, if m.reveal_outside { 255 } else { 0 }, if m.enabled { 0 } else { 2 }));
        }
        Ok(())
    }

    fn empty_chans(&self) -> Vec<Chan> {
        let ids: &[i16] = if self.grey { &[-1, 0] } else { &[-1, 0, 1, 2] };
        ids.iter().map(|&id| Chan { id, w: 0, h: 0, plane: Vec::new() }).collect()
    }

    fn new_rec(&self, name: &str) -> Rec {
        Rec {
            name: name.to_string(),
            rect: [0; 4],
            chans: Vec::new(),
            blend: *b"norm",
            opacity: 255,
            clip: false,
            flags: 8,
            mask: None,
            blocks: Vec::new(),
        }
    }

    /// The records of `s`, bottom first.
    fn records(&mut self, s: &[Layer], out: &mut Vec<Rec>) -> Result<(), ImagingError> {
        for (i, l) in s.iter().enumerate() {
            if let Some(c) = &self.o.cancel {
                if c.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(ImagingError::new(ErrorKind::Cancelled, "cancelled"));
                }
            }
            match &l.content {
                Content::Group { children, pass_through } => {
                    let mut d = self.new_rec("</Layer group>");
                    d.flags = 0x18;
                    d.chans = self.empty_chans();
                    d.blocks.push((*b"luni", unicode("</Layer group>")));
                    d.blocks.push((*b"lsct", 3u32.to_be_bytes().to_vec()));
                    out.push(d);
                    self.records(children, out)?;
                    let mut g = self.new_rec(&l.name);
                    g.flags = 0x18;
                    g.chans = self.empty_chans();
                    self.common(l, &mut g)?;
                    // clipped, or the base of visible clipped layers, a pass-through group is drawn isolated with its
                    // blend mode: written isolated, so that the mode is kept
                    let isolated = l.clip || s[i + 1..].iter().take_while(|c| c.clip).any(|c| c.visible);
                    let pass = *pass_through && (l.blend == BlendMode::Normal || !isolated);
                    if *pass_through && !pass {
                        self.warnings.push(about(
                            &l.name,
                            "a pass-through group drawn isolated (clipped, or a clipping base): written isolated, \
                             keeping its blend mode",
                        ));
                    }
                    let key = if pass { *b"pass" } else { blend_key(l.blend) };
                    g.blend = key;
                    let mut lsct = 1u32.to_be_bytes().to_vec();
                    lsct.extend(b"8BIM");
                    lsct.extend(key);
                    g.blocks.push((*b"lsct", lsct));
                    out.push(g);
                }
                Content::Adjustment(step) => {
                    let mut r = self.new_rec(&l.name);
                    r.chans = self.empty_chans();
                    r.blend = blend_key(l.blend);
                    self.common(l, &mut r)?;
                    let Some((key, data, note)) = adjustment_block(step, self.grey) else {
                        return Err(ImagingError::new(ErrorKind::Format, "an adjustment left unbaked"));
                    };
                    if let Some(n) = note {
                        self.warnings.push(about(&l.name, n));
                    }
                    r.blocks.push((key, data));
                    out.push(r);
                }
                // baked into pixels first
                Content::Text(_) => {}
                Content::Pixels { raster, x, y } => {
                    let mut r = self.new_rec(&l.name);
                    r.rect = Ctx::rect(&l.name, *x, *y, raster.width(), raster.height())?;
                    r.blend = blend_key(l.blend);
                    let (w, h) = (raster.width(), raster.height());
                    let px = raster.to_bytes();
                    let n = 4;
                    r.chans.push(Chan { id: -1, w, h, plane: self.plane(&px, n, 3) });
                    if self.grey {
                        let grey = grey_plane(raster, self.depth)?;
                        if grey.1 {
                            self.warnings.push(about(&l.name, "colour pixels made grey (Rec. 709 luma)"));
                        }
                        r.chans.push(Chan { id: 0, w, h, plane: self.plane(&grey.0, 1, 0) });
                    } else {
                        for c in 0..3 {
                            r.chans.push(Chan { id: c as i16, w, h, plane: self.plane(&px, n, c) });
                        }
                    }
                    self.common(l, &mut r)?;
                    out.push(r);
                }
            }
        }
        Ok(())
    }
}

fn blend_key(b: BlendMode) -> [u8; 4] {
    BLEND_KEYS.iter().find(|(m, _)| *m == b).map_or(*b"norm", |(_, k)| **k)
}

/// The grey samples of an RGBA raster (native-endian), and whether any pixel was not grey.
fn grey_plane(r: &Raster, depth: Depth) -> Result<(Vec<u8>, bool), ImagingError> {
    let px = r.to_bytes();
    let sb = if depth == Depth::U16 { 2 } else { 1 };
    let n = px.len() / (4 * sb);
    let s = |i: usize| -> u16 {
        if sb == 2 {
            u16::from_ne_bytes([px[2 * i], px[2 * i + 1]])
        } else {
            px[i] as u16
        }
    };
    let coloured = (0..n).any(|i| s(i * 4) != s(i * 4 + 1) || s(i * 4) != s(i * 4 + 2));
    if !coloured {
        let mut out = Vec::with_capacity(n * sb);
        for i in 0..n {
            if sb == 2 {
                out.extend(s(i * 4).to_ne_bytes());
            } else {
                out.push(s(i * 4) as u8);
            }
        }
        return Ok((out, false));
    }
    let g = r.convert(PixelFormat::new(Mode::GreyAlpha, depth), &Default::default())?.to_bytes();
    let mut out = Vec::with_capacity(n * sb);
    for i in 0..n {
        out.extend_from_slice(&g[i * 2 * sb..i * 2 * sb + sb]);
    }
    Ok((out, true))
}

/// Whether every pixel of `s` is grey and every adjustment acts on grey alike.
fn all_grey(s: &[Layer], depth: Depth) -> Result<bool, ImagingError> {
    for l in s {
        let ok = match &l.content {
            Content::Pixels { raster, .. } => !grey_plane(raster, depth)?.1,
            Content::Adjustment(st) => !holds(st, false) || holds(st, true),
            Content::Group { children, .. } => all_grey(children, depth)?,
            Content::Text(t) => t.drawn().map_or(Ok(true), |(r, _, _)| grey_plane(r, depth).map(|g| !g.1))?,
        };
        if !ok {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A channel's bytes: the compression field, then the samples.
fn encode(c: &Chan, depth: Depth, comp: PsdCompression) -> Vec<u8> {
    let rb = c.w as usize * if depth == Depth::U16 { 2 } else { 1 };
    if c.plane.is_empty() || rb == 0 {
        return 0u16.to_be_bytes().to_vec();
    }
    match comp {
        PsdCompression::Raw => [&0u16.to_be_bytes()[..], &c.plane].concat(),
        PsdCompression::Zip => {
            let mut d = c.plane.clone();
            for row in d.chunks_mut(rb) {
                if depth == Depth::U16 {
                    let mut prev = 0u16;
                    for s in row.as_chunks_mut::<2>().0 {
                        let v = u16::from_be_bytes(*s);
                        *s = v.wrapping_sub(prev).to_be_bytes();
                        prev = v;
                    }
                } else {
                    for i in (1..row.len()).rev() {
                        row[i] = row[i].wrapping_sub(row[i - 1]);
                    }
                }
            }
            let z = deflate_with(&d, &DeflateOptions::new(Wrap::Zlib)).unwrap_or_default();
            [&3u16.to_be_bytes()[..], &z].concat()
        }
        PsdCompression::Rle => {
            rle(&[&c.plane], rb, c.h as usize).unwrap_or_else(|| [&0u16.to_be_bytes()[..], &c.plane].concat())
        }
    }
}

/// Run-length rows of planes one after another (the counts first); `None` when a row does not fit its count.
fn rle(planes: &[&[u8]], rb: usize, rows: usize) -> Option<Vec<u8>> {
    let mut counts = Vec::with_capacity(planes.len() * rows * 2);
    let mut body = Vec::new();
    let mut row = Vec::new();
    for p in planes {
        for y in 0..rows {
            row.clear();
            pack_rows(&p[y * rb..(y + 1) * rb], rb, &mut row);
            counts.extend(u16::try_from(row.len()).ok()?.to_be_bytes());
            body.extend_from_slice(&row);
        }
    }
    Some([&1u16.to_be_bytes()[..], &counts, &body].concat())
}

fn u32len(n: usize, what: &str) -> Result<[u8; 4], ImagingError> {
    u32::try_from(n)
        .map(u32::to_be_bytes)
        .map_err(|_| ImagingError::limit(format!("{what} is larger than PSD's 4-byte lengths can hold")))
}

/// The layer info: the count (negative: the composite's extra channel is its transparency), the records, the
/// channels' data.
fn layer_info(recs: &[Rec], data: &[Vec<Vec<u8>>]) -> Result<Vec<u8>, ImagingError> {
    let n =
        i16::try_from(recs.len()).map_err(|_| ImagingError::limit("more layers than PSD holds (32 767 records)"))?;
    let mut out = (-n).to_be_bytes().to_vec();
    for (r, chans) in recs.iter().zip(data) {
        for v in r.rect {
            out.extend(v.to_be_bytes());
        }
        out.extend((r.chans.len() as u16).to_be_bytes());
        for (c, d) in r.chans.iter().zip(chans) {
            out.extend(c.id.to_be_bytes());
            out.extend(u32len(d.len(), "a channel")?);
        }
        out.extend(b"8BIM");
        out.extend(r.blend);
        out.extend([r.opacity, r.clip as u8, r.flags, 0]);
        let mut extra = Vec::new();
        match &r.mask {
            None => extra.extend(0u32.to_be_bytes()),
            Some((rect, default, flags)) => {
                extra.extend(20u32.to_be_bytes());
                for v in rect {
                    extra.extend(v.to_be_bytes());
                }
                extra.extend([*default, *flags, 0, 0]);
            }
        }
        // the default blending ranges: grey, then each colour channel
        let ranges = r.chans.iter().filter(|c| c.id >= 0).count() + 1;
        extra.extend(((ranges * 8) as u32).to_be_bytes());
        for _ in 0..ranges {
            extra.extend([0, 0, 255, 255, 0, 0, 255, 255]);
        }
        let p = pascal(&r.name);
        extra.push(p.len() as u8);
        extra.extend(&p);
        extra.extend(std::iter::repeat_n(0, (4 - (1 + p.len()) % 4) % 4));
        for (k, d) in &r.blocks {
            extra.extend(b"8BIM");
            extra.extend(k);
            let pad = d.len() % 2;
            extra.extend(u32len(d.len() + pad, "a tagged block")?);
            extra.extend(d);
            extra.extend(std::iter::repeat_n(0, pad));
        }
        out.extend(u32len(extra.len(), "a layer record")?);
        out.extend(extra);
    }
    for chans in data {
        for d in chans {
            out.extend(d);
        }
    }
    if out.len() % 2 == 1 {
        out.push(0);
    }
    Ok(out)
}

fn resource(out: &mut Vec<u8>, id: u16, d: &[u8]) -> Result<(), ImagingError> {
    out.extend(b"8BIM");
    out.extend(id.to_be_bytes());
    out.extend([0, 0]);
    out.extend(u32len(d.len(), "an image resource")?);
    out.extend(d);
    if d.len() % 2 == 1 {
        out.push(0);
    }
    Ok(())
}

/// The image resources: version info (a real composite), then the metadata PSD holds; warnings for the rest.
fn resources(doc: &Document, w: &mut Vec<ImagingError>) -> Result<Vec<u8>, ImagingError> {
    let m = doc.meta();
    let mut out = Vec::new();
    let mut vi = 1u32.to_be_bytes().to_vec();
    vi.push(1);
    for name in ["brightkiln", "brightkiln"] {
        // writer and reader: a count of UTF-16 units, then the units
        vi.extend((name.len() as u32).to_be_bytes());
        vi.extend(name.encode_utf16().flat_map(u16::to_be_bytes));
    }
    vi.extend(1u32.to_be_bytes());
    resource(&mut out, RES_VERSION, &vi)?;
    if !doc.guides().is_empty() {
        // version 1, Photoshop's grid cycle (a quarter inch at 72 ppi, in 1/32 pixel), then the guides
        let mut g = 1u32.to_be_bytes().to_vec();
        g.extend(576u32.to_be_bytes());
        g.extend(576u32.to_be_bytes());
        let mut kept = Vec::new();
        let (mut rounded, mut far) = (false, false);
        for d in doc.guides() {
            let v = (d.position() * 32.0).round();
            if v.abs() > i32::MAX as f64 {
                far = true;
                continue;
            }
            rounded |= v / 32.0 != d.position();
            kept.push((v as i32, u8::from(!d.is_vertical())));
        }
        g.extend((kept.len() as u32).to_be_bytes());
        for (v, dir) in kept {
            g.extend(v.to_be_bytes());
            g.push(dir);
        }
        resource(&mut out, crate::imaging::psd::RES_GRID_GUIDES, &g)?;
        if rounded {
            w.push(ImagingError::format("guides are rounded to 1/32 pixel (PSD keeps no finer)"));
        }
        if far {
            w.push(ImagingError::format("guides farther than 67 million pixels from the origin are not kept"));
        }
    }
    if let Some(d) = &m.density {
        // pixels per inch as 16.16 fixed point; the unit only says how Photoshop shows it
        let k = match d.unit {
            DensityUnit::Inch => Some((1.0, 1u16)),
            DensityUnit::Meter => Some((0.0254, 2u16)),
            _ => None,
        };
        match k {
            Some((f, unit)) => {
                let fx = |v: u32| ((v as f64 * f * 65536.0).round().min(u32::MAX as f64) as u32).to_be_bytes();
                let mut r = Vec::new();
                for v in [d.x, d.y] {
                    r.extend(fx(v));
                    r.extend([0, 1]);
                    r.extend(unit.to_be_bytes());
                }
                resource(&mut out, RES_RESOLUTION, &r)?;
            }
            None => w.push(ImagingError::format("a density without a unit (an aspect ratio) is not kept")),
        }
    }
    if let Some(icc) = &m.icc {
        resource(&mut out, RES_ICC, &icc.data)?;
    }
    if let Some(e) = &m.exif {
        resource(&mut out, RES_EXIF, e)?;
    }
    for t in &m.text {
        if t.key == XMP_KEY {
            resource(&mut out, RES_XMP, t.value.as_bytes())?;
        } else {
            w.push(ImagingError::format(format!("the text entry \"{}\" is not kept (PSD holds XMP only)", t.key)));
        }
    }
    let mut lost = |b: bool, what: &str| {
        if b {
            w.push(ImagingError::format(format!("{what} is not kept (PSD has no place for it)")));
        }
    };
    lost(m.gamma.is_some(), "the gamma");
    lost(m.chromaticities.is_some(), "the chromaticities");
    lost(m.srgb_intent.is_some(), "the sRGB rendering intent");
    lost(m.modified.is_some(), "the modification time");
    lost(m.significant_bits.is_some(), "the significant bits");
    lost(m.background.is_some(), "the background colour");
    lost(!m.png_chunks.is_empty(), "the PNG chunks");
    lost(!m.jpeg_segments.is_empty(), "the JPEG segments");
    Ok(out)
}

pub(super) fn write(doc: &Document, o: &PsdOptions) -> Result<PsdFile, ImagingError> {
    let (width, height) = (doc.width(), doc.height());
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(ImagingError::limit(format!(
            "{width} x {height} pixels is larger than PSD holds ({MAX_SIDE} pixels a side; PSB is not written)"
        )));
    }
    let depth = doc.depth();
    let ro = RenderOptions { threads: o.threads, cancel: o.cancel.clone() };
    let grey = match o.grey {
        PsdGrey::Rgb => false,
        PsdGrey::Grey => true,
        PsdGrey::Auto => all_grey(doc.layers(), depth)?,
    };
    let held = move |s: &Step| holds(s, grey);
    let mut baker = Baker::for_psd(doc, ro.clone(), &held);
    let layers = baker.bake()?;
    let mut ctx = Ctx { grey, depth, o, warnings: std::mem::take(&mut baker.warnings) };
    if doc.linear_light() {
        let w = "linear light: not kept (other apps blend the layers on stored values; the composite is drawn in it)";
        ctx.warnings.insert(0, ImagingError::new(ErrorKind::Format, w));
    }
    let mut recs = Vec::new();
    ctx.records(&layers, &mut recs)?;

    // the channels, compressed on threads
    let runner = match &o.cancel {
        Some(c) => Runner::new(o.threads).with_cancel(c.clone()),
        None => Runner::new(o.threads),
    };
    let data: Vec<Vec<Vec<u8>>> = runner.items(recs.len(), |i| {
        Ok::<_, ImagingError>(recs[i].chans.iter().map(|c| encode(c, depth, o.compression)).collect())
    })?;

    // the composite: the document drawn, over white where it is transparent
    let flat = doc.flatten(&ro)?;
    let full: u32 = if depth == Depth::U16 { 65535 } else { 255 };
    let sb = if depth == Depth::U16 { 2 } else { 1 };
    let px = flat.to_bytes();
    let n = (width * height) as usize;
    let colours = if grey { grey_plane(&flat, depth)?.0 } else { Vec::new() };
    let ncol = if grey { 1 } else { 3 };
    let mut planes = vec![Vec::with_capacity(n * sb); ncol + 1];
    let s = |b: &[u8], i: usize| -> u32 {
        if sb == 2 {
            u16::from_ne_bytes([b[2 * i], b[2 * i + 1]]) as u32
        } else {
            b[i] as u32
        }
    };
    for i in 0..n {
        let a = s(&px, i * 4 + 3);
        for (c, p) in planes.iter_mut().enumerate().take(ncol) {
            let v = if grey { s(&colours, i) } else { s(&px, i * 4 + c) };
            let m = (v * a + full * (full - a) + full / 2) / full;
            if sb == 2 {
                p.extend((m as u16).to_be_bytes());
            } else {
                p.push(m as u8);
            }
        }
        if sb == 2 {
            planes[ncol].extend((a as u16).to_be_bytes());
        } else {
            planes[ncol].push(a as u8);
        }
    }
    let rb = width as usize * sb;
    let refs: Vec<&[u8]> = planes.iter().map(|p| p.as_slice()).collect();
    let image = match o.compression {
        PsdCompression::Raw => None,
        _ => rle(&refs, rb, height as usize),
    }
    .unwrap_or_else(|| [&0u16.to_be_bytes()[..], &planes.concat()].concat());

    // the file
    let mut out = b"8BPS".to_vec();
    out.extend(1u16.to_be_bytes());
    out.extend([0; 6]);
    out.extend((ncol as u16 + 1).to_be_bytes());
    out.extend(height.to_be_bytes());
    out.extend(width.to_be_bytes());
    out.extend((if depth == Depth::U16 { 16u16 } else { 8 }).to_be_bytes());
    out.extend((if grey { 1u16 } else { 3 }).to_be_bytes());
    out.extend(0u32.to_be_bytes());
    let res = resources(doc, &mut ctx.warnings)?;
    out.extend(u32len(res.len(), "the image resources")?);
    out.extend(res);
    // an empty document still has its layer info (a count of 0): a file without one is a flat image
    let info = if recs.is_empty() { vec![0, 0] } else { layer_info(&recs, &data)? };
    let mut lm = Vec::new();
    if depth == Depth::U16 && !recs.is_empty() {
        lm.extend(0u32.to_be_bytes());
        lm.extend(0u32.to_be_bytes()); // the global layer mask info
        lm.extend(b"8BIMLr16");
        let mut info = info;
        while !info.len().is_multiple_of(4) {
            info.push(0);
        }
        lm.extend(u32len(info.len(), "the layer info")?);
        lm.extend(info);
    } else {
        lm.extend(u32len(info.len(), "the layer info")?);
        lm.extend(info);
        lm.extend(0u32.to_be_bytes());
    }
    out.extend(u32len(lm.len(), "the layer and mask information")?);
    out.extend(lm);
    out.extend(image);
    Ok(PsdFile { data: out, warnings: ctx.warnings })
}
