//! The native file format, `.bkimage`: one chunked binary file holding every part of a [`Document`].
//!
//! The layout is described in `docs/editor.md` ("The native file"); in short: an 8-byte signature, then chunks of
//! `type[4] flags[1] reserved[3] length[u32] body crc[u32]` (little-endian; the CRC-32 covers everything from the
//! type to the end of the body). Flags bit 0 says a reader that does not know the type must refuse the file.
//! Chunks: `HEAD` (first: version, size, depth), `MANI` (the JSON manifest: layer tree, metadata fields, raster
//! sizes), `PREV` (optional: a flattened PNG), `BLOB` (byte strings of the metadata, by index), `TILE` (one
//! 256-pixel tile of one raster: PNG row filters, then raw DEFLATE; tiles all zero are left out), `SELN` (optional,
//! only when the document has a selection: its tiles that are not all zero, each `tile[u32] length[u32]` and the
//! tile as a `TILE` holds it, scheme byte first), `GUID` (only when the document has guides, from version 4:
//! `count[u32]`, then per guide `kind[u8]` (0 vertical, 1 horizontal) and `position[f64]`) and `END ` (last).

use super::{
    Content, Document, Layer, LayerId, LayerMask, LoadOptions, Preview, SaveOptions, TextFont, TextLayer, TextLayerFont,
};
use crate::compress::{self, crc32_update, InflateOptions};
use crate::imaging::batch::text_doc::{
    self as rec, BackgroundRec, ChunkRec, DensityRec, FontRec, GroupRec, IccRec, KindRec, LayerRec, Manifest, MaskRec,
    MetaRec, PixelsRec, SegmentRec, TextKindRec, TextRec,
};
use crate::imaging::meta::{
    Background, Chromaticities, Density, IccProfile, RawChunk, RawSegment, TextEntry, Timestamp,
};
use crate::imaging::png::filter::{filter_row, unfilter};
use crate::imaging::resample::{self, Resize, Sampler};
use crate::imaging::{png, Depth, ImageMeta, ImagingError, OpenOptions, PixelFormat, Raster, Runner};
use std::collections::HashMap;
use std::sync::Arc;

/// The file's first bytes.
pub(crate) const SIGNATURE: [u8; 8] = [0x89, b'B', b'K', b'I', 0x0D, 0x0A, 0x1A, 0x0A];

/// The newest format version this brightkiln reads, and the one it writes for documents with text layers: rich
/// text layers (0.35).
const VERSION: u16 = 5;

/// The version of documents with guides, without text layers (what every brightkiln from 0.34's 4a reads).
const VERSION_4: u16 = 4;

/// The version of documents drawn in linear light, without guides or text layers (what every brightkiln from 0.34
/// reads).
const VERSION_3: u16 = 3;

/// The version of documents without text layers, guides or linear light (what every brightkiln reads; 0.34's text
/// layers were version 2).
const VERSION_1: u16 = 1;

/// The manifest's `format` value.
const FORMAT_NAME: &str = "brightkiln_image";

const REQUIRED: u8 = 1;

/// Filtered rows (a PNG filter byte before each row), then DEFLATE.
const SCHEME_FILTERED: u8 = 1;

/// A chunk found in a file.
#[derive(Clone, Copy, Debug)]
struct Chunk<'a> {
    kind: [u8; 4],
    flags: u8,
    body: &'a [u8],
    /// The body's offset in the file.
    at: u64,
    crc_ok: bool,
}

fn name(kind: &[u8; 4]) -> String {
    kind.iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '?' }).collect()
}

// ------------------------------------------------------------------ writing

fn put_chunk(out: &mut Vec<u8>, kind: &[u8; 4], flags: u8, body: &[u8]) -> Result<(), ImagingError> {
    let len = u32::try_from(body.len()).map_err(|_| ImagingError::limit("a chunk is larger than 4 GiB"))?;
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(&[flags, 0, 0, 0]);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(body);
    let crc = crc32_update(0, &out[start..]);
    out.extend_from_slice(&crc.to_le_bytes());
    Ok(())
}

/// A raster the file holds, as the manifest numbers them.
struct Held<'d> {
    raster: &'d Raster,
}

/// Writes the metadata's fields as records and its byte strings as blobs.
pub(crate) fn meta_rec(m: &ImageMeta, blobs: &mut Vec<Vec<u8>>) -> MetaRec {
    let ImageMeta {
        gamma,
        chromaticities,
        srgb_intent,
        icc,
        text,
        density,
        modified,
        exif,
        orientation,
        significant_bits,
        background,
        png_chunks,
        jpeg_segments,
    } = m;
    let mut blob = |b: &[u8]| {
        blobs.push(b.to_vec());
        (blobs.len() - 1) as u32
    };
    MetaRec {
        gamma: *gamma,
        chromaticities: chromaticities.map(|c| [c.white, c.red, c.green, c.blue]),
        srgb_intent: *srgb_intent,
        icc: icc.as_ref().map(|p| IccRec { name: p.name.clone(), blob: blob(&p.data) }),
        text: text
            .iter()
            .map(|t| TextRec {
                key: t.key.clone(),
                value: t.value.clone(),
                language: t.language.clone(),
                translated_key: t.translated_key.clone(),
                kind: t.kind,
                compressed: t.compressed,
            })
            .collect(),
        density: density.map(|d| DensityRec { x: d.x, y: d.y, unit: d.unit }),
        modified: modified
            .map(|t| [t.year, t.month as u16, t.day as u16, t.hour as u16, t.minute as u16, t.second as u16]),
        exif: exif.as_ref().map(|e| blob(e)),
        orientation: *orientation,
        significant_bits: *significant_bits,
        background: background.map(|b| match b {
            Background::Index(i) => BackgroundRec { index: Some(i), ..Default::default() },
            Background::Grey(g) => BackgroundRec { grey: Some(g), ..Default::default() },
            Background::Rgb(c) => BackgroundRec { rgb: Some(c), ..Default::default() },
        }),
        png_chunks: png_chunks.iter().map(|c| ChunkRec { name: c.name, place: c.place, blob: blob(&c.data) }).collect(),
        jpeg_segments: jpeg_segments.iter().map(|s| SegmentRec { marker: s.marker, blob: blob(&s.data) }).collect(),
    }
}

/// The fonts written as blobs: each font's blob, by its bytes' address.
type Fonts = HashMap<usize, u32>;

fn layer_rec<'d>(l: &'d Layer, held: &mut Vec<Held<'d>>, blobs: &mut Vec<Vec<u8>>, fonts: &mut Fonts) -> LayerRec {
    let mut add = |r: &'d Raster| {
        held.push(Held { raster: r });
        (held.len() - 1) as u32
    };
    let kind = match &l.content {
        Content::Pixels { raster, x, y } => KindRec::Pixels(PixelsRec { raster: add(raster), x: *x, y: *y }),
        Content::Group { pass_through, .. } => KindRec::Group(GroupRec { pass_through: *pass_through, layers: vec![] }),
        Content::Adjustment(s) => KindRec::Adjustment(s.clone()),
        Content::Text(t) => {
            let recs = t
                .fonts
                .iter()
                .map(|lf| {
                    let family = Some(lf.family.clone());
                    if lf.font.is_builtin() {
                        FontRec { family, builtin: Some("bk_sans".into()), blob: None, face: 0 }
                    } else {
                        let key = Arc::as_ptr(lf.font.shared()).cast::<u8>() as usize;
                        let b = *fonts.entry(key).or_insert_with(|| {
                            blobs.push(lf.font.data().to_vec());
                            (blobs.len() - 1) as u32
                        });
                        FontRec { family, builtin: None, blob: Some(b), face: lf.font.face() }
                    }
                })
                .collect();
            KindRec::Text(Box::new(TextKindRec { layer: t.clone(), fonts: recs, v4: None }))
        }
    };
    let mask = l.mask.as_ref().map(|m| MaskRec {
        raster: add(&m.raster),
        x: m.x,
        y: m.y,
        reveal_outside: m.reveal_outside,
        enabled: m.enabled,
    });
    let mut r = LayerRec {
        id: l.id.0,
        name: l.name.clone(),
        visible: l.visible,
        locked: l.locked,
        opacity: l.opacity,
        blend: l.blend,
        clip: l.clip,
        mask,
        kind,
    };
    if let (KindRec::Group(g), Content::Group { children, .. }) = (&mut r.kind, &l.content) {
        g.layers = children.iter().map(|c| layer_rec(c, held, blobs, fonts)).collect();
    }
    r
}

/// The stored bytes of a tile in the file's byte order (little-endian samples).
fn le_bytes(tile: &[u8], depth: Depth) -> std::borrow::Cow<'_, [u8]> {
    if cfg!(target_endian = "big") && depth == Depth::U16 {
        let mut v = tile.to_vec();
        for p in v.as_chunks_mut::<2>().0 {
            p.swap(0, 1);
        }
        std::borrow::Cow::Owned(v)
    } else {
        std::borrow::Cow::Borrowed(tile)
    }
}

/// Filters a tile's rows (each prefixed with its filter byte; the filter with the smallest sum of absolute
/// signed bytes, as libpng chooses).
fn filter_tile(data: &[u8], row: usize, bpp: usize) -> Vec<u8> {
    let rows = data.len().checked_div(row).unwrap_or(0);
    let mut out = Vec::with_capacity(rows * (row + 1));
    let zero = vec![0u8; row];
    let mut cand = vec![0u8; row];
    let mut best = vec![0u8; row];
    for y in 0..rows {
        let cur = &data[y * row..(y + 1) * row];
        let prev = if y == 0 { &zero[..] } else { &data[(y - 1) * row..y * row] };
        let mut best_ft = 0u8;
        let mut best_cost = u64::MAX;
        for ft in 0..5u8 {
            filter_row(ft, bpp, cur, prev, &mut cand);
            let cost: u64 = cand.iter().map(|&b| (b as i8).unsigned_abs() as u64).sum();
            if cost < best_cost {
                best_cost = cost;
                best_ft = ft;
                std::mem::swap(&mut best, &mut cand);
            }
        }
        out.push(best_ft);
        out.extend_from_slice(&best);
    }
    out
}

/// The preview's raster: the flattened document as 8-bit RGBA, shrunk to fit a thumbnail when asked.
fn preview(doc: &Document, o: &SaveOptions) -> Result<Option<Raster>, ImagingError> {
    let side = match o.preview {
        Preview::None => return Ok(None),
        Preview::Full => None,
        Preview::Thumbnail(s) => Some(s.max(1)),
    };
    let ro = super::RenderOptions { threads: o.threads, cancel: o.cancel.clone() };
    let flat = doc.flatten(&ro)?;
    Ok(Some(shrink(flat, side, o.threads)?))
}

/// A flattened document as 8-bit RGBA, shrunk (never grown) to fit `side` pixels on its longest side when given,
/// averaging the pixels each one covers.
pub(super) fn shrink(mut flat: Raster, side: Option<u32>, threads: usize) -> Result<Raster, ImagingError> {
    if let Some(s) = side {
        let (w, h) = (flat.width() as u64, flat.height() as u64);
        let long = w.max(h);
        if long > s as u64 {
            let tw = ((w * s as u64 + long / 2) / long).max(1) as u32;
            let th = ((h * s as u64 + long / 2) / long).max(1) as u32;
            let mut rs = Resize { sampler: Sampler::Box, ..Resize::default() };
            rs.base.threads = threads;
            flat = resample::resize(&flat, tw, th, &rs)?;
        }
    }
    if flat.format() != PixelFormat::RGBA8 {
        flat = flat.convert(PixelFormat::RGBA8, &Default::default())?;
    }
    Ok(flat)
}

/// The document as a `.bkimage` file.
pub(crate) fn write(doc: &Document, o: &SaveOptions) -> Result<Vec<u8>, ImagingError> {
    if o.level > 9 {
        return Err(ImagingError::invalid("the DEFLATE level is 0 to 9"));
    }
    let mut held = Vec::new();
    let mut blobs = Vec::new();
    let meta = meta_rec(&doc.meta, &mut blobs);
    let mut fonts = Fonts::new();
    let layers: Vec<LayerRec> = doc.layers.iter().map(|l| layer_rec(l, &mut held, &mut blobs, &mut fonts)).collect();
    let mut texts = Vec::new();
    super::text::texts_in(&doc.layers, &mut texts);
    let version = if !texts.is_empty() {
        VERSION
    } else if !doc.guides.is_empty() {
        VERSION_4
    } else if doc.linear {
        VERSION_3
    } else {
        VERSION_1
    };
    let m = Manifest {
        format: FORMAT_NAME.to_string(),
        version: version as u32,
        width: doc.w,
        height: doc.h,
        depth: if doc.depth == Depth::U16 { 16 } else { 8 },
        next_id: doc.next_id,
        linear_light: doc.linear,
        meta,
        rasters: held.iter().map(|h| [h.raster.width(), h.raster.height()]).collect(),
        layers,
    };
    let text = rec::write_manifest(&m).map_err(|e| ImagingError::invalid(format!("the manifest: {e}")))?;

    let runner = match &o.cancel {
        Some(c) => Runner::new(o.threads).with_cancel(c.clone()),
        None => Runner::new(o.threads),
    };
    // every (raster, tile) holding a byte that is not zero, then each compressed on the runner
    let mut jobs: Vec<(u32, u32)> = Vec::new();
    for (ri, h) in held.iter().enumerate() {
        for t in 0..h.raster.tile_count() {
            if h.raster.tile(t).iter().any(|&b| b != 0) {
                jobs.push((ri as u32, t as u32));
            }
        }
    }
    let depth = doc.depth;
    let bodies = runner.items(jobs.len(), |i| {
        let (ri, t) = jobs[i];
        let r = held[ri as usize].raster;
        let z = pack(r, t as usize, depth, o.level)?;
        let mut body = Vec::with_capacity(z.len() + 8);
        body.extend_from_slice(&ri.to_le_bytes());
        body.extend_from_slice(&t.to_le_bytes());
        body.extend_from_slice(&z);
        Ok(body)
    })?;
    // the selection's tiles, the same way
    let sel_jobs: Vec<u32> = match &doc.sel {
        Some(r) => (0..r.tile_count()).filter(|&t| r.tile(t).iter().any(|&b| b != 0)).map(|t| t as u32).collect(),
        None => Vec::new(),
    };
    let sel_bodies = runner.items(sel_jobs.len(), |i| {
        let r = doc.sel.as_ref().expect("a selection");
        pack(r, sel_jobs[i] as usize, depth, o.level)
    })?;
    let prev = match preview(doc, o)? {
        Some(r) => Some(png::encode(&r, &png::EncodeOptions::default())?),
        None => None,
    };

    let mut out = Vec::new();
    out.extend_from_slice(&SIGNATURE);
    let mut head = Vec::with_capacity(16);
    head.extend_from_slice(&version.to_le_bytes());
    head.extend_from_slice(&[0, 0]);
    head.extend_from_slice(&doc.w.to_le_bytes());
    head.extend_from_slice(&doc.h.to_le_bytes());
    head.extend_from_slice(&[m.depth, 0, 0, 0]);
    put_chunk(&mut out, b"HEAD", REQUIRED, &head)?;
    put_chunk(&mut out, b"MANI", REQUIRED, text.as_bytes())?;
    if let Some(p) = prev {
        put_chunk(&mut out, b"PREV", 0, &p)?;
    }
    for (i, b) in blobs.iter().enumerate() {
        let mut body = Vec::with_capacity(b.len() + 4);
        body.extend_from_slice(&(i as u32).to_le_bytes());
        body.extend_from_slice(b);
        put_chunk(&mut out, b"BLOB", REQUIRED, &body)?;
    }
    for b in &bodies {
        put_chunk(&mut out, b"TILE", REQUIRED, b)?;
    }
    if doc.sel.is_some() {
        let mut body = Vec::new();
        for (t, b) in sel_jobs.iter().zip(&sel_bodies) {
            body.extend_from_slice(&t.to_le_bytes());
            body.extend_from_slice(&(b.len() as u32).to_le_bytes());
            body.extend_from_slice(b);
        }
        put_chunk(&mut out, b"SELN", 0, &body)?;
    }
    if !doc.guides.is_empty() {
        let mut body = (doc.guides.len() as u32).to_le_bytes().to_vec();
        for g in &doc.guides {
            body.push(if g.is_vertical() { 0 } else { 1 });
            body.extend_from_slice(&g.position().to_le_bytes());
        }
        put_chunk(&mut out, b"GUID", REQUIRED, &body)?;
    }
    put_chunk(&mut out, b"END ", REQUIRED, &[])?;
    Ok(out)
}

/// A tile as `TILE` and `SELN` hold it: the scheme byte (and three zeros), then its filtered rows deflated.
fn pack(r: &Raster, t: usize, depth: Depth, level: u8) -> Result<Vec<u8>, ImagingError> {
    let rect = r.tile_rect(t);
    let bpp = r.format().bytes_per_pixel();
    let data = le_bytes(r.tile(t), depth);
    let filtered = filter_tile(&data, rect.w as usize * bpp, bpp);
    let z = compress::deflate(&filtered, compress::Format::Raw, level)
        .map_err(|e| ImagingError::invalid(format!("compressing a tile: {e}")))?;
    let mut body = Vec::with_capacity(z.len() + 4);
    body.extend_from_slice(&[SCHEME_FILTERED, 0, 0, 0]);
    body.extend_from_slice(&z);
    Ok(body)
}

/// A tile's pixels from what [`pack`] made (`what` names it in errors).
fn unpack(shell: &Raster, t: usize, body: &[u8], depth: Depth, what: &str, at: u64) -> Result<Vec<u8>, ImagingError> {
    let bad = |msg: String| ImagingError::format(msg).at(at);
    if body.len() < 4 {
        return Err(bad(format!("{what} is too short")));
    }
    if body[0] != SCHEME_FILTERED {
        return Err(bad(format!("{what}: tile scheme {} is for a newer brightkiln", body[0])));
    }
    let rect = shell.tile_rect(t);
    let bpp = shell.format().bytes_per_pixel();
    let row = rect.w as usize * bpp;
    let want = rect.h as usize * (row + 1);
    let io = InflateOptions {
        limits: compress::Limits { max_output: want as u64, ..compress::Limits::default() },
        ..InflateOptions::new(compress::Format::Raw)
    };
    let data = compress::inflate_with(&body[4..], &io).map_err(|e| bad(format!("{what}: {e}")))?;
    if data.len() != want {
        return Err(bad(format!("{what}: {} bytes where {want} were expected", data.len())));
    }
    let mut px = Vec::new();
    px.try_reserve_exact(rect.h as usize * row).map_err(|_| ImagingError::limit("not enough memory"))?;
    let mut prev = vec![0u8; row];
    for y in 0..rect.h as usize {
        let line = &data[y * (row + 1)..(y + 1) * (row + 1)];
        let mut cur = line[1..].to_vec();
        if !unfilter(line[0], bpp, &mut cur, &prev) {
            return Err(bad(format!("{what}: unknown row filter {}", line[0])));
        }
        px.extend_from_slice(&cur);
        prev = cur;
    }
    if cfg!(target_endian = "big") && depth == Depth::U16 {
        for p in px.as_chunks_mut::<2>().0 {
            p.swap(0, 1);
        }
    }
    Ok(px)
}

/// The selection a `SELN` chunk holds.
fn selection_of(c: &Chunk<'_>, w: u32, h: u32, depth: Depth, threads: usize) -> Result<Raster, ImagingError> {
    let shell = Raster::shell(w, h, doc_mask_format(depth))?;
    let b = c.body;
    let mut recs: Vec<(usize, &[u8])> = Vec::new();
    let mut seen = vec![false; shell.tile_count()];
    let mut i = 0usize;
    while i < b.len() {
        if b.len() - i < 8 {
            return Err(ImagingError::format("the SELN chunk is cut short").at(c.at + i as u64));
        }
        let (t, n) = (u32_at(b, i) as usize, u32_at(b, i + 4) as usize);
        if t >= seen.len() || seen[t] {
            return Err(
                ImagingError::format(format!("the selection has no tile {t}, or holds it twice")).at(c.at + i as u64)
            );
        }
        seen[t] = true;
        if b.len() - i - 8 < n {
            return Err(ImagingError::format("the SELN chunk is cut short").at(c.at + i as u64));
        }
        recs.push((t, &b[i + 8..i + 8 + n]));
        i += 8 + n;
    }
    let decoded = Runner::new(threads).items(recs.len(), |k| {
        let (t, body) = recs[k];
        unpack(&shell, t, body, depth, &format!("tile {t} of the selection"), c.at)
    })?;
    let mut data: Vec<Option<Vec<u8>>> = vec![None; shell.tile_count()];
    for ((t, _), px) in recs.iter().zip(decoded) {
        data[*t] = Some(px);
    }
    let bpp = shell.format().bytes_per_pixel();
    let mut zeros: HashMap<usize, Arc<Vec<u8>>> = HashMap::new();
    let mut ts = Vec::with_capacity(data.len());
    for (t, d) in data.into_iter().enumerate() {
        ts.push(match d {
            Some(px) => Arc::new(px),
            None => {
                let r = shell.tile_rect(t);
                let n = r.w as usize * r.h as usize * bpp;
                match zeros.get(&n) {
                    Some(z) => z.clone(),
                    None => {
                        let z = Arc::new(crate::imaging::raster::alloc_zeroed(n)?);
                        zeros.insert(n, z.clone());
                        z
                    }
                }
            }
        });
    }
    Ok(shell.with_tiles(ts))
}

// ------------------------------------------------------------------ reading

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// Every chunk of the file, in order, framing and CRCs checked. A file cut short or framed wrongly after its
/// first chunks gives the chunks before the damage and a warning (with `allow_partial`) or an error.
fn chunks<'a>(
    bytes: &'a [u8],
    o: &OpenOptions,
    warnings: &mut Vec<ImagingError>,
) -> Result<Vec<Chunk<'a>>, ImagingError> {
    if !bytes.starts_with(&SIGNATURE) {
        return Err(ImagingError::format("not a .bkimage file").at(0));
    }
    let mut at = SIGNATURE.len();
    let mut out = Vec::new();
    let mut ended = false;
    while at < bytes.len() {
        if ended {
            let e = ImagingError::format("data after the END chunk").at(at as u64);
            if o.strict {
                return Err(e);
            }
            warnings.push(e);
            break;
        }
        let damaged = |msg: &str, at: usize| ImagingError::format(msg.to_string()).at(at as u64);
        if bytes.len() - at < 12 {
            return cut(out, damaged("the file ends inside a chunk header", at), o, warnings);
        }
        let mut kind = [0u8; 4];
        kind.copy_from_slice(&bytes[at..at + 4]);
        let flags = bytes[at + 4];
        let len = u32_at(bytes, at + 8);
        if len > o.limits.max_chunk {
            return Err(
                ImagingError::limit(format!("chunk {} is larger than the limits allow", name(&kind))).at(at as u64)
            );
        }
        let len = len as usize;
        if bytes.len() - at - 12 < len.saturating_add(4) {
            return cut(out, damaged("the file ends inside a chunk", at), o, warnings);
        }
        let body = &bytes[at + 12..at + 12 + len];
        let stored = u32_at(bytes, at + 12 + len);
        let crc_ok = crc32_update(0, &bytes[at..at + 12 + len]) == stored;
        if &kind == b"END " {
            ended = true;
        }
        out.push(Chunk { kind, flags, body, at: (at + 12) as u64, crc_ok });
        at += 16 + len;
    }
    if !ended {
        return cut(out, ImagingError::format("the file has no END chunk").at(bytes.len() as u64), o, warnings);
    }
    Ok(out)
}

fn cut<'a>(
    out: Vec<Chunk<'a>>,
    e: ImagingError,
    o: &OpenOptions,
    warnings: &mut Vec<ImagingError>,
) -> Result<Vec<Chunk<'a>>, ImagingError> {
    if o.allow_partial && !o.strict && !out.is_empty() {
        warnings.push(e);
        Ok(out)
    } else {
        Err(e)
    }
}

/// A chunk's CRC: damage in a tile or the preview is a warning with `allow_partial` (the tile is left clear),
/// else an error.
fn crc_check(c: &Chunk<'_>, o: &OpenOptions, warnings: &mut Vec<ImagingError>) -> Result<bool, ImagingError> {
    if c.crc_ok {
        return Ok(true);
    }
    let e = ImagingError::format(format!("chunk {} is damaged (its CRC does not match)", name(&c.kind))).at(c.at);
    let soft = matches!(&c.kind, b"TILE" | b"PREV" | b"SELN");
    if soft && o.allow_partial && !o.strict {
        warnings.push(e);
        Ok(false)
    } else {
        Err(e)
    }
}

/// The canvas size and depth from the first chunk alone (`HEAD`, its CRC checked): the bytes may stop after it.
pub(crate) fn probe(bytes: &[u8]) -> Result<(u32, u32, Depth), ImagingError> {
    if !bytes.starts_with(&SIGNATURE) {
        return Err(ImagingError::format("not a .bkimage file").at(0));
    }
    let at = SIGNATURE.len();
    let short = || ImagingError::format("the file ends inside its HEAD chunk").at(at as u64);
    let hdr = bytes.get(at..at + 12).ok_or_else(short)?;
    let len = u32_at(hdr, 8) as usize;
    if len > 4096 {
        return Err(ImagingError::format("the HEAD chunk is too long").at(at as u64));
    }
    let end = at + 12 + len;
    let all = bytes.get(at..end + 4).ok_or_else(short)?;
    let mut kind = [0u8; 4];
    kind.copy_from_slice(&hdr[..4]);
    let crc_ok = crc32_update(0, &all[..12 + len]) == u32_at(all, 12 + len);
    let c = Chunk { kind, flags: hdr[4], body: &all[12..12 + len], at: (at + 12) as u64, crc_ok };
    if !c.crc_ok {
        return Err(ImagingError::format("chunk HEAD is damaged (its CRC does not match)").at(c.at));
    }
    head(&c)
}

/// The header: version, width, height, depth.
fn head(c: &Chunk<'_>) -> Result<(u32, u32, Depth), ImagingError> {
    let b = c.body;
    if &c.kind != b"HEAD" {
        return Err(ImagingError::format("the file does not start with a HEAD chunk").at(c.at));
    }
    if b.len() < 16 {
        return Err(ImagingError::format("the HEAD chunk is too short").at(c.at));
    }
    let v = u16::from_le_bytes([b[0], b[1]]);
    if v > VERSION {
        return Err(newer(&format!("version {v}")).at(c.at));
    }
    if v == 0 {
        return Err(ImagingError::format("the file's version is 0").at(c.at));
    }
    let depth = match b[12] {
        8 => Depth::U8,
        16 => Depth::U16,
        d => return Err(ImagingError::format(format!("a document is 8 or 16 bits deep, not {d}")).at(c.at)),
    };
    Ok((u32_at(b, 4), u32_at(b, 8), depth))
}

fn newer(what: &str) -> ImagingError {
    ImagingError::format(format!("the file was made by a newer brightkiln ({what}): it cannot be read here"))
}

/// Reads the preview only (`None` when the file has none).
pub(crate) fn read_preview(bytes: &[u8], o: &OpenOptions) -> Result<Option<Raster>, ImagingError> {
    let mut warnings = Vec::new();
    let all = chunks(bytes, &OpenOptions { allow_partial: true, strict: false, ..*o }, &mut warnings)?;
    let Some(first) = all.first() else { return Err(ImagingError::format("the file holds no chunks").at(8)) };
    head(first)?;
    for c in &all {
        if &c.kind == b"PREV" {
            if !c.crc_ok {
                return Err(ImagingError::format("chunk PREV is damaged (its CRC does not match)").at(c.at));
            }
            let po = png::DecodeOptions { limits: o.limits, ..Default::default() };
            let d = png::decode(c.body, &po).map_err(|e| shift(e, c.at))?;
            // the PNG encoder may have written a palette or grey: give 8-bit RGBA whatever it chose
            return Ok(Some(d.raster.convert(PixelFormat::RGBA8, &Default::default())?));
        }
    }
    Ok(None)
}

/// An error inside a chunk's body, its offset moved to the file's.
fn shift(mut e: ImagingError, base: u64) -> ImagingError {
    e.offset = Some(base + e.offset.unwrap_or(0));
    e
}

/// A raster being read: its size and role, and its tiles as they arrive.
struct Slot {
    w: u32,
    h: u32,
    /// `Some(true)`: a mask; `Some(false)`: pixels; `None`: not referenced yet.
    mask: Option<bool>,
}

/// Reads a `.bkimage` file.
pub(crate) fn read(bytes: &[u8], lo: &LoadOptions) -> Result<(Document, Vec<ImagingError>), ImagingError> {
    let o = &lo.open;
    let mut warnings = Vec::new();
    let all = chunks(bytes, o, &mut warnings)?;
    let Some(first) = all.first() else { return Err(ImagingError::format("the file holds no chunks").at(8)) };
    let (w, h, depth) = head(first)?;
    crc_check(first, o, &mut warnings)?;
    o.limits.check(w as u64, h as u64)?;

    let mut manifest: Option<&Chunk<'_>> = None;
    let mut blobs: HashMap<u32, &[u8]> = HashMap::new();
    let mut blob_bytes = 0u64;
    let mut tiles: Vec<&Chunk<'_>> = Vec::new();
    let mut sel: Option<&Chunk<'_>> = None;
    let mut guides: Option<&Chunk<'_>> = None;
    for c in &all[1..] {
        match &c.kind {
            b"HEAD" => return Err(ImagingError::format("a second HEAD chunk").at(c.at)),
            b"MANI" => {
                crc_check(c, o, &mut warnings)?;
                if manifest.is_some() {
                    return Err(ImagingError::format("a second MANI chunk").at(c.at));
                }
                if c.body.len() as u64 > o.limits.max_metadata {
                    return Err(ImagingError::limit("the manifest is larger than the limits allow").at(c.at));
                }
                manifest = Some(c);
            }
            b"BLOB" => {
                crc_check(c, o, &mut warnings)?;
                if c.body.len() < 4 {
                    return Err(ImagingError::format("a BLOB chunk is too short").at(c.at));
                }
                blob_bytes += c.body.len() as u64 - 4;
                if blob_bytes > o.limits.max_metadata {
                    return Err(ImagingError::limit("the metadata is larger than the limits allow").at(c.at));
                }
                if blobs.insert(u32_at(c.body, 0), &c.body[4..]).is_some() {
                    return Err(ImagingError::format(format!("blob {} is given twice", u32_at(c.body, 0))).at(c.at));
                }
            }
            b"TILE" => {
                if crc_check(c, o, &mut warnings)? {
                    tiles.push(c);
                }
            }
            b"PREV" => {
                if !c.crc_ok {
                    let e = ImagingError::format("chunk PREV is damaged (its CRC does not match)").at(c.at);
                    if o.strict {
                        return Err(e);
                    }
                    warnings.push(e);
                }
            }
            b"END " => {
                crc_check(c, o, &mut warnings)?;
            }
            b"SELN" => {
                if sel.is_some() {
                    return Err(ImagingError::format("a second SELN chunk").at(c.at));
                }
                if crc_check(c, o, &mut warnings)? {
                    sel = Some(c);
                }
            }
            b"GUID" => {
                if guides.is_some() {
                    return Err(ImagingError::format("a second GUID chunk").at(c.at));
                }
                crc_check(c, o, &mut warnings)?;
                guides = Some(c);
            }
            k => {
                if c.flags & REQUIRED != 0 {
                    return Err(newer(&format!("chunk {}", name(k))).at(c.at - 12));
                }
                let e = ImagingError::format(format!("unknown chunk {} skipped", name(k))).at(c.at - 12);
                if o.strict {
                    return Err(e);
                }
                warnings.push(e);
            }
        }
    }
    let Some(mc) = manifest else { return Err(ImagingError::format("the file has no MANI chunk").at(8)) };
    let m = manifest_of(mc)?;
    if (m.width, m.height) != (w, h) || m.depth != if depth == Depth::U16 { 16 } else { 8 } {
        return Err(ImagingError::format("the manifest's size or depth differs from the header's").at(mc.at));
    }

    // the rasters: sizes checked against the limits before anything is allocated
    let bpp = if depth == Depth::U16 { 2 } else { 1 };
    let mut slots = Vec::with_capacity(m.rasters.len().min(1 << 16));
    for [rw, rh] in &m.rasters {
        o.limits.check(*rw as u64, *rh as u64).map_err(|e| e.at(mc.at))?;
        slots.push(Slot { w: *rw, h: *rh, mask: None });
    }
    let mut count = 0usize;
    let mut ids = Vec::new();
    for l in &m.layers {
        claim(l, &mut slots, &mut count, &mut ids, 1, lo, mc.at)?;
    }
    for (i, s) in slots.iter().enumerate() {
        if s.mask.is_none() {
            return Err(ImagingError::format(format!("raster {i} belongs to no layer")).at(mc.at));
        }
    }
    let total: u64 = slots
        .iter()
        .map(|s| s.w as u64 * s.h as u64 * bpp * if s.mask == Some(true) { 1 } else { 4 })
        .fold(0u64, u64::saturating_add);
    if total > lo.max_document_bytes {
        return Err(ImagingError::limit("the document's pixels are more than the limits allow").at(mc.at));
    }
    ids.sort_unstable();
    if ids.windows(2).any(|p| p[0] == p[1]) {
        return Err(ImagingError::format("two layers have the same id").at(mc.at));
    }
    if ids.first() == Some(&0) || ids.last().is_some_and(|&l| l >= m.next_id) {
        return Err(ImagingError::format("a layer id is 0 or not below next_id").at(mc.at));
    }

    // the tiles, decompressed on the runner
    let fmt_of = |mask: bool| if mask { doc_mask_format(depth) } else { doc_format(depth) };
    let shells: Vec<Raster> =
        slots.iter().map(|s| Raster::shell(s.w, s.h, fmt_of(s.mask == Some(true)))).collect::<Result<_, _>>()?;
    let mut seen: HashMap<(u32, u32), ()> = HashMap::new();
    let mut jobs: Vec<(u32, u32, &Chunk<'_>)> = Vec::with_capacity(tiles.len());
    for c in &tiles {
        if c.body.len() < 12 {
            return Err(ImagingError::format("a TILE chunk is too short").at(c.at));
        }
        let (ri, t) = (u32_at(c.body, 0), u32_at(c.body, 4));
        let Some(s) = shells.get(ri as usize) else {
            return Err(
                ImagingError::format(format!("a tile of raster {ri}, which the manifest does not list")).at(c.at)
            );
        };
        if t as usize >= s.tile_count() {
            return Err(ImagingError::format(format!("raster {ri} has no tile {t}")).at(c.at));
        }
        if seen.insert((ri, t), ()).is_some() {
            return Err(ImagingError::format(format!("tile {t} of raster {ri} is given twice")).at(c.at));
        }
        if c.body[8] != SCHEME_FILTERED {
            return Err(newer(&format!("tile scheme {}", c.body[8])).at(c.at));
        }
        jobs.push((ri, t, c));
    }
    let runner = match &lo.cancel {
        Some(f) => Runner::new(o.threads).with_cancel(f.clone()),
        None => Runner::new(o.threads),
    };
    let decoded = runner.items(jobs.len(), |i| {
        let (ri, t, c) = jobs[i];
        let s = &shells[ri as usize];
        unpack(s, t as usize, &c.body[8..], depth, &format!("tile {t} of raster {ri}"), c.at)
    })?;
    let mut tile_data: Vec<Vec<Option<Vec<u8>>>> = shells.iter().map(|s| vec![None; s.tile_count()]).collect();
    for ((ri, t, _), px) in jobs.iter().zip(decoded) {
        tile_data[*ri as usize][*t as usize] = Some(px);
    }
    // tiles left out are zero; equal sizes share one buffer (copy on write)
    let mut zeros: HashMap<usize, Arc<Vec<u8>>> = HashMap::new();
    let mut rasters: Vec<Option<Raster>> = Vec::with_capacity(shells.len());
    for (shell, data) in shells.into_iter().zip(tile_data) {
        let bpp = shell.format().bytes_per_pixel();
        let mut ts = Vec::with_capacity(data.len());
        for (t, d) in data.into_iter().enumerate() {
            ts.push(match d {
                Some(px) => Arc::new(px),
                None => {
                    let r = shell.tile_rect(t);
                    let n = r.w as usize * r.h as usize * bpp;
                    match zeros.get(&n) {
                        Some(z) => z.clone(),
                        None => {
                            let z = Arc::new(crate::imaging::raster::alloc_zeroed(n)?);
                            zeros.insert(n, z.clone());
                            z
                        }
                    }
                }
            });
        }
        rasters.push(Some(shell.with_tiles(ts)));
    }

    let meta = meta_of(&m.meta, &blobs).map_err(|e| e.at(mc.at))?;
    let mut layers = Vec::with_capacity(m.layers.len());
    let mut fonts = FontSource { blobs: &blobs, read: HashMap::new(), version: m.version };
    for l in &m.layers {
        layers.push(layer_of(l, &mut rasters, &mut fonts, mc.at)?);
    }
    let mut doc = Document::assemble(w, h, depth, meta, layers, m.next_id).map_err(|e| e.at(mc.at))?;
    if m.linear_light {
        if m.version < 3 {
            return Err(ImagingError::format("linear light in a version 1 or 2 file").at(mc.at));
        }
        if doc.profile().is_err() {
            let e = "the working profile cannot be applied: linear light reads it with sRGB's curve";
            warnings.push(ImagingError::format(e).at(mc.at));
        }
        doc.set_linear_light(true);
    }
    if let Some(c) = sel {
        doc.set_selection(Some(selection_of(c, w, h, depth, o.threads)?));
    }
    if let Some(c) = guides {
        if m.version < 4 {
            return Err(ImagingError::format("guides in a file of version 1 to 3").at(c.at));
        }
        doc.set_guides(guides_of(c)?).map_err(|e| ImagingError::format(e.message).at(c.at))?;
    }
    Ok((doc, warnings))
}

/// The guides a `GUID` chunk holds.
fn guides_of(c: &Chunk<'_>) -> Result<Vec<super::Guide>, ImagingError> {
    let b = c.body;
    let bad = |what: &str| ImagingError::format(format!("the GUID chunk {what}")).at(c.at);
    if b.len() < 4 {
        return Err(bad("is cut short"));
    }
    let n = u32_at(b, 0) as usize;
    if n > super::MAX_GUIDES {
        return Err(bad(&format!("holds more than {} guides", super::MAX_GUIDES)));
    }
    if b.len() != 4 + 9 * n {
        return Err(bad("is not as long as its count says"));
    }
    let mut v = Vec::with_capacity(n);
    for k in 0..n {
        let p = &b[4 + 9 * k..4 + 9 * (k + 1)];
        let mut f = [0u8; 8];
        f.copy_from_slice(&p[1..]);
        let at = f64::from_le_bytes(f);
        v.push(match p[0] {
            0 => super::Guide::Vertical(at),
            1 => super::Guide::Horizontal(at),
            k => return Err(bad(&format!("names a guide of kind {k}"))),
        });
    }
    Ok(v)
}

fn doc_format(depth: Depth) -> PixelFormat {
    PixelFormat::new(crate::imaging::Mode::Rgba, depth)
}

fn doc_mask_format(depth: Depth) -> PixelFormat {
    PixelFormat::new(crate::imaging::Mode::Grey, depth)
}

/// Reads the manifest: its format name and version first, so a newer file says so instead of naming a key.
fn manifest_of(c: &Chunk<'_>) -> Result<Manifest, ImagingError> {
    match rec::manifest_version(c.body) {
        Some((f, _)) if f != FORMAT_NAME => {
            return Err(ImagingError::format(format!("the manifest's format is \"{f}\", not {FORMAT_NAME}")).at(c.at))
        }
        Some((_, v)) if v > VERSION as i64 => return Err(newer(&format!("manifest version {v}")).at(c.at)),
        Some((_, v)) if v < 1 => {
            return Err(ImagingError::format(format!("the manifest's version is {v}")).at(c.at));
        }
        _ => {}
    }
    rec::read_manifest(c.body).map_err(|e| ImagingError::format(format!("the manifest: {e}")).at(c.at))
}

/// Walks the layer records: counts layers, checks nesting, collects ids and gives each raster its role (each raster
/// belongs to exactly one layer).
fn claim(
    l: &LayerRec,
    slots: &mut [Slot],
    count: &mut usize,
    ids: &mut Vec<u64>,
    depth: usize,
    lo: &LoadOptions,
    at: u64,
) -> Result<(), ImagingError> {
    *count += 1;
    if *count > lo.max_layers {
        return Err(ImagingError::limit("the document has more layers than the limits allow").at(at));
    }
    if depth > super::MAX_DEPTH {
        return Err(ImagingError::format(format!("groups nest more than {} deep", super::MAX_DEPTH)).at(at));
    }
    ids.push(l.id);
    let mut take = |r: u32, mask: bool| -> Result<(), ImagingError> {
        let s = slots.get_mut(r as usize).ok_or_else(|| {
            ImagingError::format(format!("layer {} names raster {r}, which is not listed", l.id)).at(at)
        })?;
        if s.mask.is_some() {
            return Err(ImagingError::format(format!("raster {r} belongs to two layers")).at(at));
        }
        s.mask = Some(mask);
        Ok(())
    };
    if let KindRec::Pixels(p) = &l.kind {
        take(p.raster, false)?;
    }
    if let Some(m) = &l.mask {
        take(m.raster, true)?;
    }
    if let KindRec::Group(g) = &l.kind {
        for c in &g.layers {
            claim(c, slots, count, ids, depth + 1, lo, at)?;
        }
    }
    Ok(())
}

/// What reading a file's text layers needs: its blobs, the fonts read from them (by blob and face), and the
/// manifest's version (text from 2; 0.34's records to 4, rich ones from 5).
struct FontSource<'a> {
    blobs: &'a HashMap<u32, &'a [u8]>,
    read: HashMap<(u32, u32), TextFont>,
    version: u32,
}

impl FontSource<'_> {
    fn font(&mut self, f: &FontRec, at: u64) -> Result<TextFont, ImagingError> {
        if self.version < 2 {
            return Err(ImagingError::format("a text layer in a version 1 file").at(at));
        }
        match (&f.builtin, f.blob) {
            (Some(n), None) if n == "bk_sans" => Ok(TextFont::builtin()),
            (Some(n), None) => Err(ImagingError::format(format!("no built-in font \"{n}\"")).at(at)),
            (None, Some(b)) => {
                if let Some(t) = self.read.get(&(b, f.face)) {
                    return Ok(t.clone());
                }
                let bytes = self.blobs.get(&b).ok_or_else(|| ImagingError::format(format!("blob {b} is missing")))?;
                let t = TextFont::from_document(bytes, f.face)
                    .map_err(|e| ImagingError::format(format!("the font of blob {b}: {}", e.message)).at(at))?;
                self.read.insert((b, f.face), t.clone());
                Ok(t)
            }
            _ => Err(ImagingError::format("a font is built in or a blob").at(at)),
        }
    }

    /// A text layer from its record: 0.34's (versions 2 to 4) drawn where 0.34 drew it, or a rich one (from 5).
    fn layer(&mut self, t: &TextKindRec, at: u64) -> Result<TextLayer, ImagingError> {
        match &t.v4 {
            Some(r) => {
                if self.version >= 5 {
                    return Err(
                        ImagingError::format("a text layer of version 4 (one \"font\") in a version 5 file").at(at)
                    );
                }
                if r.font.family.is_some() {
                    return Err(ImagingError::format("a version 4 text layer's font has no family").at(at));
                }
                let font = self.font(&r.font, at)?;
                let ok = r.size.is_finite() && (0.5..=4096.0).contains(&r.size);
                let ok = ok && r.line_spacing.is_finite() && (0.0..=16.0).contains(&r.line_spacing);
                if !ok || !r.color.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)) {
                    return Err(ImagingError::format(
                        "a version 4 text layer's size, colour or line spacing is out of range",
                    )
                    .at(at));
                }
                let l = &t.layer;
                Ok(TextLayer::from_v4(
                    l.text.text(),
                    font,
                    r.size,
                    r.color,
                    r.line_spacing,
                    l.align,
                    l.placement,
                    l.antialias,
                ))
            }
            None => {
                if self.version < 5 {
                    return Err(
                        ImagingError::format(format!("a rich text layer in a version {} file", self.version)).at(at)
                    );
                }
                let mut layer = t.layer.clone();
                layer.fonts = Vec::with_capacity(t.fonts.len());
                for f in &t.fonts {
                    let Some(family) = &f.family else {
                        return Err(ImagingError::format("a text layer's font has no family").at(at));
                    };
                    layer.fonts.push(TextLayerFont::new(family, self.font(f, at)?));
                }
                Ok(layer)
            }
        }
    }
}

fn layer_of(
    l: &LayerRec,
    rasters: &mut [Option<Raster>],
    fonts: &mut FontSource<'_>,
    at: u64,
) -> Result<Layer, ImagingError> {
    let mut take = |r: u32| rasters[r as usize].take().expect("each raster claimed once");
    let content = match &l.kind {
        KindRec::Pixels(p) => Content::Pixels { raster: take(p.raster), x: p.x, y: p.y },
        KindRec::Group(g) => Content::Group { children: Vec::new(), pass_through: g.pass_through },
        KindRec::Adjustment(s) => Content::Adjustment(s.clone()),
        KindRec::Text(t) => Content::Text(fonts.layer(t, at)?),
    };
    let mask = l.mask.as_ref().map(|m| LayerMask {
        raster: take(m.raster),
        x: m.x,
        y: m.y,
        reveal_outside: m.reveal_outside,
        enabled: m.enabled,
    });
    let mut layer = Layer::with(&l.name, content);
    layer.id = LayerId(l.id);
    layer.visible = l.visible;
    layer.locked = l.locked;
    layer.opacity = l.opacity;
    layer.blend = l.blend;
    layer.clip = l.clip;
    layer.mask = mask;
    if let (KindRec::Group(g), Content::Group { children, .. }) = (&l.kind, &mut layer.content) {
        for c in &g.layers {
            children.push(layer_of(c, rasters, fonts, at)?);
        }
    }
    Ok(layer)
}

pub(crate) fn meta_of(m: &MetaRec, blobs: &HashMap<u32, &[u8]>) -> Result<ImageMeta, ImagingError> {
    let blob = |i: u32| -> Result<Vec<u8>, ImagingError> {
        blobs.get(&i).map(|b| b.to_vec()).ok_or_else(|| ImagingError::format(format!("blob {i} is missing")))
    };
    let modified = match m.modified {
        Some([y, mo, d, h, mi, s]) => {
            let small = |v: u16| u8::try_from(v).map_err(|_| ImagingError::format("a date field is out of range"));
            Some(Timestamp {
                year: y,
                month: small(mo)?,
                day: small(d)?,
                hour: small(h)?,
                minute: small(mi)?,
                second: small(s)?,
            })
        }
        None => None,
    };
    let background = match &m.background {
        Some(b) => Some(match (b.index, b.grey, b.rgb) {
            (Some(i), None, None) => Background::Index(i),
            (None, Some(g), None) => Background::Grey(g),
            (None, None, Some(c)) => Background::Rgb(c),
            _ => return Err(ImagingError::format("a background is one of an index, a grey level or an RGB colour")),
        }),
        None => None,
    };
    Ok(ImageMeta {
        gamma: m.gamma,
        chromaticities: m.chromaticities.map(|[white, red, green, blue]| Chromaticities { white, red, green, blue }),
        srgb_intent: m.srgb_intent,
        icc: match &m.icc {
            Some(p) => Some(IccProfile { name: p.name.clone(), data: blob(p.blob)? }),
            None => None,
        },
        text: m
            .text
            .iter()
            .map(|t| TextEntry {
                key: t.key.clone(),
                value: t.value.clone(),
                language: t.language.clone(),
                translated_key: t.translated_key.clone(),
                kind: t.kind,
                compressed: t.compressed,
            })
            .collect(),
        density: m.density.as_ref().map(|d| Density { x: d.x, y: d.y, unit: d.unit }),
        modified,
        exif: match m.exif {
            Some(i) => Some(blob(i)?),
            None => None,
        },
        orientation: m.orientation,
        significant_bits: m.significant_bits,
        background,
        png_chunks: m
            .png_chunks
            .iter()
            .map(|c| Ok(RawChunk { name: c.name, data: blob(c.blob)?, place: c.place }))
            .collect::<Result<_, ImagingError>>()?,
        jpeg_segments: m
            .jpeg_segments
            .iter()
            .map(|s| Ok(RawSegment { marker: s.marker, data: blob(s.blob)? }))
            .collect::<Result<_, ImagingError>>()?,
    })
}
