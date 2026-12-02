//! Thumbnails: made from a file's embedded preview or its decoded image, shrunk to a size bucket and made sRGB;
//! kept in memory and on disk; made on worker threads by [`Thumbnailer`].

use super::disk::{DiskCache, Kept, Stamp};
use super::info::{jpeg_exif, ora_size, orientation_of, InfoOptions};
use super::pool::{Pool, Priority};
use super::preview::{self, bkimage_preview, decode_small, exif_thumbnail, ora_entry, psd_thumbnail};
use crate::compress::zip::ZipReader;
use crate::imaging::color::{Profile, Transform};
use crate::imaging::doc::{self, grey_as_rgb, LoadOptions, RenderOptions, BKIMAGE_SIGNATURE};
use crate::imaging::{
    self, jpeg, probe, ErrorKind, Format, ImageMeta, ImagingError, Limits, OpenOptions, Orientation, PixelFormat,
    Raster, Runner,
};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The size buckets: a thumbnail's long side is at most the smallest bucket at least the size asked.
pub(crate) const BUCKETS: [u32; 4] = [128, 256, 512, 1024];

/// The bucket for a thumbnail asked at `side` physical pixels: 128, 256, 512 or 1024 (the largest for anything
/// above 512).
///
/// ```
/// use brightkiln::imaging::browse::bucket;
/// assert_eq!([bucket(1), bucket(128), bucket(129), bucket(192), bucket(600), bucket(5000)], [128, 128, 256, 256, 1024, 1024]);
/// ```
pub fn bucket(side: u32) -> u32 {
    BUCKETS.into_iter().find(|&b| b >= side).unwrap_or(1024)
}

/// When a file's own preview is used instead of decoding its image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Embedded {
    /// Never: the image is always decoded.
    Never,
    /// When its long side is at least the bucket's (the default).
    #[default]
    IfLargeEnough,
    /// Whenever the file has one, whatever its size.
    Always,
}

/// Where a thumbnail came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThumbSource {
    /// The thumbnailer's memory cache.
    Memory,
    /// The disk cache.
    Disk,
    /// The file's own preview (`.bkimage`'s `PREV`, OpenRaster's thumbnail, PSD's thumbnail resource, an EXIF
    /// thumbnail).
    Embedded,
    /// The image decoded (OpenRaster's merged image, a document drawn, any codec's image).
    Decoded,
}

/// How a thumbnail's colours were made sRGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThumbProfile {
    /// The file's ICC profile (or its colour tags) was applied.
    Converted,
    /// The file gives no profile (or the preview carries none): its values are taken as sRGB.
    Assumed,
    /// The file's profile cannot be applied (a lookup-table or CMYK profile): the values are shown as stored.
    Unsupported,
}

/// A thumbnail: 8-bit straight RGBA in sRGB, its long side at most its bucket (never enlarged).
#[derive(Clone, Debug, PartialEq)]
pub struct Thumbnail {
    /// The pixels.
    pub raster: Raster,
    /// The picture's size as shown, when known (a document's canvas, an image turned by its orientation).
    pub size: Option<(u32, u32)>,
    /// Where it came from.
    pub source: ThumbSource,
    /// How its colours were made sRGB.
    pub profile: ThumbProfile,
}

/// How thumbnails are made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThumbOptions {
    /// When a file's own preview is used.
    pub embedded: Embedded,
    /// Files larger than this are not decoded (512 MiB by default); their embedded previews are still read.
    pub max_file_bytes: u64,
    /// Images larger than this are not decoded (100 megapixels by default).
    pub max_pixels: u64,
    /// Draw a document without a preview large enough (default true; else such a document has no thumbnail).
    pub flatten_documents: bool,
}

impl Default for ThumbOptions {
    fn default() -> ThumbOptions {
        ThumbOptions {
            embedded: Embedded::IfLargeEnough,
            max_file_bytes: 512 << 20,
            max_pixels: 100_000_000,
            flatten_documents: true,
        }
    }
}

impl ThumbOptions {
    fn limits(&self) -> Limits {
        Limits { max_pixels: self.max_pixels, ..Limits::default() }
    }
    fn open(&self) -> OpenOptions {
        OpenOptions { limits: self.limits(), max_file_bytes: self.max_file_bytes, threads: 1, ..OpenOptions::default() }
    }
}

/// A file's thumbnail for `side` physical pixels, made at once on this thread (no caches; see [`Thumbnailer`]):
/// from the file's own preview when [`ThumbOptions::embedded`] allows, else from its image, decoded (JPEG at the
/// coarsest DCT scale whose long side still reaches the bucket), turned by its EXIF orientation, shrunk by an area
/// average to the bucket and mapped to sRGB by its profile.
///
/// ```
/// use brightkiln::imaging::browse::{thumbnail, ThumbOptions, ThumbSource};
/// use brightkiln::imaging::{self, EncodeOptions, PixelFormat, Raster};
///
/// let path = std::env::temp_dir().join(format!("bk_thumb_doc_{}.qoi", std::process::id()));
/// let img = Raster::new(600, 300, PixelFormat::RGB8).unwrap();
/// imaging::save(&path, &img, &Default::default(), &EncodeOptions::Qoi).unwrap();
/// let t = thumbnail(&path, 200, &ThumbOptions::default()).unwrap();   // bucket 256
/// assert_eq!((t.raster.width(), t.raster.height(), t.size), (256, 128, Some((600, 300))));
/// assert_eq!(t.source, ThumbSource::Decoded);
/// std::fs::remove_file(&path).unwrap();
/// ```
pub fn thumbnail(path: impl AsRef<Path>, side: u32, o: &ThumbOptions) -> Result<Thumbnail, ImagingError> {
    let path = path.as_ref();
    let f = File::open(path)
        .map_err(|e| ImagingError::new(ErrorKind::Io, format!("cannot open {}: {e}", path.display())))?;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    make(Input::File(f, len), side, o)
        .map_err(|e| ImagingError { message: format!("{}: {}", path.display(), e.message), ..e })
}

/// How many of a folder's pictures its thumbnail shows, and how many files are tried for them.
const FOLDER_PICTURES: usize = 4;
const FOLDER_TRIES: usize = 12;

/// A folder's thumbnail (0.34 4b2c): a folder drawn at the bucket for `side`, holding up to four of its pictures
/// (the first by name that can be made, each shrunk into a quarter of its front) in a 2 x 2 grid; an empty folder
/// shows the folder alone. Hidden files and documents are left out; at most 12 files are tried.
///
/// ```
/// use brightkiln::imaging::browse::{folder_thumbnail, ThumbOptions};
/// use brightkiln::imaging::{self, EncodeOptions, PixelFormat, Raster};
///
/// let dir = std::env::temp_dir().join(format!("bk_folder_thumb_doc_{}", std::process::id()));
/// std::fs::create_dir_all(&dir).unwrap();
/// imaging::save(dir.join("a.qoi"), &Raster::new(60, 40, PixelFormat::RGB8).unwrap(), &Default::default(), &EncodeOptions::Qoi)
///     .unwrap();
/// let t = folder_thumbnail(&dir, 96, &ThumbOptions::default()).unwrap();
/// assert_eq!((t.raster.width(), t.raster.height()), (128, 128));
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub fn folder_thumbnail(path: impl AsRef<Path>, side: u32, o: &ThumbOptions) -> Result<Thumbnail, ImagingError> {
    use super::{EntryKind, Filter, ListOptions, Listing};
    let path = path.as_ref();
    let b = bucket(side);
    let list = Listing::read(path, &ListOptions { filter: Filter::Images, ..ListOptions::default() })?;
    // The folder: a tab, then the body; the pictures go in a 2 x 2 grid on the body, a margin apart.
    let (tab, back, front) = ([200u8, 150, 60, 255], [176u8, 128, 48, 255], [228u8, 188, 98, 255]);
    let body = [b / 16, b / 4, b - b / 16, b - b / 8];
    let m = (b / 32).max(1);
    let cw = (body[2] - body[0]).saturating_sub(3 * m) / 2;
    let ch = (body[3] - body[1]).saturating_sub(3 * m) / 2;
    let cell = cw.min(ch).max(1);
    let mut pics: Vec<Raster> = Vec::new();
    let mut converted = true;
    for e in list.entries().iter().filter(|e| e.kind == EntryKind::File).take(FOLDER_TRIES) {
        if pics.len() == FOLDER_PICTURES {
            break;
        }
        let Ok(t) = thumbnail(list.path().join(&e.name), cell, o) else { continue };
        let px = t.raster.to_bytes();
        let r = match crate::ui::shrink_rgba(t.raster.width(), t.raster.height(), &px, cell) {
            None => t.raster,
            Some((w, h, px)) => Raster::from_bytes(w, h, PixelFormat::RGBA8, &px)?,
        };
        converted &= t.profile == ThumbProfile::Converted;
        pics.push(r);
    }
    let mut out = vec![0u8; (b * b * 4) as usize];
    let mut fill = |x0: u32, y0: u32, x1: u32, y1: u32, c: [u8; 4]| {
        for y in y0..y1.min(b) {
            for x in x0..x1.min(b) {
                let o = ((y * b + x) * 4) as usize;
                out[o..o + 4].copy_from_slice(&c);
            }
        }
    };
    fill(body[0], b * 3 / 16, b * 7 / 16, body[1] + m, tab);
    fill(body[0], body[1], body[2], body[3], back);
    fill(body[0] + m / 2, body[1] + m / 2, body[2] - m / 2, body[3] - m / 2, front);
    for (i, p) in pics.iter().enumerate() {
        let (cx, cy) = (body[0] + m + (i as u32 % 2) * (cw + m), body[1] + m + (i as u32 / 2) * (ch + m));
        let (x0, y0) = (cx + (cw - p.width().min(cw)) / 2, cy + (ch - p.height().min(ch)) / 2);
        let src = p.to_bytes();
        for y in 0..p.height().min(ch) {
            for x in 0..p.width().min(cw) {
                let s = ((y * p.width() + x) * 4) as usize;
                let d = (((y0 + y) * b + x0 + x) * 4) as usize;
                let a = u32::from(src[s + 3]);
                for c in 0..3 {
                    let v = u32::from(src[s + c]) * a + u32::from(out[d + c]) * (255 - a);
                    out[d + c] = ((v + 127) / 255) as u8;
                }
            }
        }
    }
    let raster = Raster::from_bytes(b, b, PixelFormat::RGBA8, &out)?;
    let profile = if converted || pics.is_empty() { ThumbProfile::Converted } else { ThumbProfile::Assumed };
    Ok(Thumbnail { raster, size: None, source: ThumbSource::Decoded, profile })
}

/// [`thumbnail`] of a file in memory.
pub fn thumbnail_of_bytes(bytes: &[u8], side: u32, o: &ThumbOptions) -> Result<Thumbnail, ImagingError> {
    make(Input::Bytes(Cursor::new(bytes)), side, o)
}

enum Input<'a> {
    File(File, u64),
    Bytes(Cursor<&'a [u8]>),
}

impl Input<'_> {
    fn len(&self) -> u64 {
        match self {
            Input::File(_, n) => *n,
            Input::Bytes(c) => c.get_ref().len() as u64,
        }
    }

    /// The first `n` bytes (fewer when the file is shorter).
    fn head(&mut self, n: usize) -> Result<Vec<u8>, ImagingError> {
        let mut b = Vec::new();
        let r = match self {
            Input::File(f, _) => f.rewind().and_then(|_| f.take(n as u64).read_to_end(&mut b)),
            Input::Bytes(c) => c.rewind().and_then(|_| c.take(n as u64).read_to_end(&mut b)),
        };
        r.map_err(|e| ImagingError::new(ErrorKind::Io, format!("cannot read: {e}")))?;
        Ok(b)
    }

    /// The whole file, refused past `max`.
    fn all(&mut self, max: u64) -> Result<Vec<u8>, ImagingError> {
        if self.len() > max {
            return Err(ImagingError::limit("the file is larger than the thumbnail limits allow"));
        }
        self.head(self.len() as usize)
    }

    fn with<T>(&mut self, f: impl FnOnce(&mut dyn ReadSeek) -> T) -> T {
        match self {
            Input::File(x, _) => f(x),
            Input::Bytes(x) => f(x),
        }
    }
}

trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}

/// The embedded preview, decoded, when the options take it at this bucket.
fn take(o: &ThumbOptions, b: u32, found: Option<(Raster, ImageMeta)>) -> Option<(Raster, ImageMeta)> {
    let (r, m) = found?;
    let long = r.width().max(r.height());
    let ok = match o.embedded {
        Embedded::Never => false,
        Embedded::IfLargeEnough => long >= b,
        Embedded::Always => true,
    };
    ok.then_some((r, m))
}

fn make(mut input: Input<'_>, side: u32, o: &ThumbOptions) -> Result<Thumbnail, ImagingError> {
    let b = bucket(side);
    let head = input.head(256 * 1024)?;
    let lim = o.limits();
    let small = Limits { max_pixels: 1 << 24, ..lim };
    let want = o.embedded != Embedded::Never;
    if head.starts_with(&BKIMAGE_SIGNATURE) {
        let (w, h, _) = doc::bkimage_probe(&head)?;
        let size = Some((w, h));
        if want {
            let prev = input.with(|f| bkimage_preview(f))?;
            let found = prev.map(|p| decode_small(&p, false, &small)).transpose()?;
            if let Some((r, _)) = take(o, b, found) {
                return finish(r, None, size, ThumbSource::Embedded, b);
            }
        }
        return document(&mut input, o, b);
    }
    if head.starts_with(b"PK\x03\x04") {
        let mut found = None;
        let mut merged = None;
        let mut size = None;
        input.with(|f| -> Result<(), ImagingError> {
            let mut z = ZipReader::new(f, &preview::zip_limits())
                .map_err(|e| ImagingError::format(format!("not an image file of a known format: {e}")))?;
            size = Some(ora_size(&mut z, &InfoOptions::default())?);
            if want {
                found = ora_entry(&mut z, true)?.map(|p| decode_small(&p, false, &small)).transpose()?;
            }
            if take(o, b, found.clone()).is_none() {
                merged = ora_entry(&mut z, false)?;
            }
            Ok(())
        })?;
        if let Some((r, _)) = take(o, b, found) {
            return finish(r, None, size, ThumbSource::Embedded, b);
        }
        if let Some(m) = merged {
            let (r, meta) = decode_small(&m, false, &lim)?;
            return finish(r, Some(&meta), size, ThumbSource::Decoded, b);
        }
        return document(&mut input, o, b);
    }
    let Some(format) = Format::detect(&head) else {
        return Err(ImagingError::format("not an image file of a known format").at(0));
    };
    // the size shown, and the pixel limit before anything is decoded
    let p = probe(&head).ok();
    let orient = orientation_of(format, &head);
    let shown = p.map(|p| if orient.swaps_size() { (p.height, p.width) } else { (p.width, p.height) });
    if want && format == Format::Psd {
        if let Some((jpg, bgr)) = input.with(|f| psd_thumbnail(f))? {
            let found = decode_small(&jpg, bgr, &small).ok();
            if let Some((r, _)) = take(o, b, found) {
                return finish(r, None, shown, ThumbSource::Embedded, b);
            }
        }
    }
    if want && format == Format::Jpeg {
        if let (Some(t), Some(p)) = (jpeg_exif(&head).and_then(exif_thumbnail), p) {
            let found = decode_small(t, false, &small)
                .ok()
                .filter(|(r, _)| same_shape((r.width(), r.height()), (p.width, p.height)));
            if let Some((r, _)) = take(o, b, found) {
                let r = if orient == Orientation::Normal { r } else { r.orient(orient)? };
                return finish(r, None, shown, ThumbSource::Embedded, b);
            }
        }
    }
    if let Some(p) = p {
        if p.width as u64 * p.height as u64 > o.max_pixels {
            return Err(ImagingError::limit("the image is larger than the thumbnail limits allow"));
        }
    }
    let bytes = input.all(o.max_file_bytes)?;
    let (r, meta) = if format == Format::Jpeg {
        let long = p.map_or(0, |p| p.width.max(p.height));
        let scale = jpeg_scale(long, b);
        let jo = jpeg::DecodeOptions { limits: lim, threads: 1, scale, ..Default::default() };
        let d = jpeg::decode(&bytes, &jo)?;
        (d.raster, d.meta)
    } else {
        let d = imaging::decode(&bytes, &o.open())?;
        (d.raster, d.meta)
    };
    let size = Some(shown.unwrap_or((r.width(), r.height())));
    finish(r, Some(&meta), size, ThumbSource::Decoded, b)
}

/// The coarsest DCT scale whose long side (rounded up) still reaches the bucket.
pub(crate) fn jpeg_scale(long: u32, b: u32) -> jpeg::Scale {
    for (s, d) in [(jpeg::Scale::Eighth, 8), (jpeg::Scale::Quarter, 4), (jpeg::Scale::Half, 2)] {
        if long.div_ceil(d) >= b {
            return s;
        }
    }
    jpeg::Scale::Full
}

/// Whether an EXIF thumbnail has the image's shape: its height within a pixel of the image's ratio at its width.
fn same_shape(t: (u32, u32), img: (u32, u32)) -> bool {
    let (tw, th, w, h) = (t.0 as u64, t.1 as u64, img.0 as u64, img.1 as u64);
    if tw == 0 || w == 0 {
        return false;
    }
    let expect = (tw * h * 2 + w) / (2 * w); // th rounded
    th.abs_diff(expect) <= 1
}

/// A document drawn whole (`.bkimage`, OpenRaster), within the limits.
fn document(input: &mut Input<'_>, o: &ThumbOptions, b: u32) -> Result<Thumbnail, ImagingError> {
    if !o.flatten_documents {
        return Err(ImagingError::new(ErrorKind::Format, "the document has no preview large enough"));
    }
    let bytes = input.all(o.max_file_bytes)?;
    let lo =
        LoadOptions { open: o.open(), max_document_bytes: o.max_pixels.saturating_mul(16), ..LoadOptions::default() };
    let l = doc::load(&bytes, &lo)?;
    let d = l.document;
    let flat = d.flatten(&RenderOptions { threads: 1, ..RenderOptions::default() })?;
    finish(flat, Some(d.meta()), Some((d.width(), d.height())), ThumbSource::Decoded, b)
}

/// 8-bit RGBA, shrunk to the bucket, made sRGB.
fn finish(
    r: Raster,
    meta: Option<&ImageMeta>,
    size: Option<(u32, u32)>,
    source: ThumbSource,
    b: u32,
) -> Result<Thumbnail, ImagingError> {
    let r = r.convert(PixelFormat::RGBA8, &Default::default())?;
    let r = match crate::ui::shrink_rgba(r.width(), r.height(), &r.to_bytes(), b) {
        None => r,
        Some((w, h, px)) => Raster::from_bytes(w, h, PixelFormat::RGBA8, &px)?,
    };
    let (raster, profile) = to_srgb(r, meta)?;
    Ok(Thumbnail { raster, size, source, profile })
}

fn to_srgb(r: Raster, meta: Option<&ImageMeta>) -> Result<(Raster, ThumbProfile), ImagingError> {
    let Some(m) = meta else { return Ok((r, ThumbProfile::Assumed)) };
    let p = match Profile::from_meta(m) {
        Ok(None) => return Ok((r, ThumbProfile::Assumed)),
        Err(_) => return Ok((r, ThumbProfile::Unsupported)),
        Ok(Some(p)) if p.is_grey() => match grey_as_rgb(&p) {
            Ok(p) => p,
            Err(_) => return Ok((r, ThumbProfile::Unsupported)),
        },
        Ok(Some(p)) => p,
    };
    let Ok(t) = Transform::new(&p, &Profile::srgb()) else { return Ok((r, ThumbProfile::Unsupported)) };
    if t.is_identity() {
        return Ok((r, ThumbProfile::Converted));
    }
    Ok((t.apply(&r, &Runner::new(1))?, ThumbProfile::Converted))
}

/// The thumbnailer's memory cache: thumbnails by path, bucket and stamp, least recently used dropped first.
pub(crate) struct Memory {
    max: usize,
    bytes: usize,
    tick: u64,
    map: HashMap<MemKey, (Thumbnail, u64)>,
    lru: BTreeMap<u64, MemKey>,
}

type MemKey = (PathBuf, u32, Stamp);

impl Memory {
    fn new(max: usize) -> Memory {
        Memory { max, bytes: 0, tick: 0, map: HashMap::new(), lru: BTreeMap::new() }
    }

    fn get(&mut self, k: &MemKey) -> Option<Thumbnail> {
        self.tick += 1;
        let tick = self.tick;
        let (t, used) = self.map.get_mut(k)?;
        self.lru.remove(used);
        *used = tick;
        self.lru.insert(tick, k.clone());
        Some(Thumbnail { source: ThumbSource::Memory, ..t.clone() })
    }

    fn put(&mut self, k: MemKey, t: &Thumbnail) {
        let n = size_of(t);
        if n > self.max {
            return;
        }
        self.remove(&k);
        self.tick += 1;
        self.lru.insert(self.tick, k.clone());
        self.map.insert(k, (t.clone(), self.tick));
        self.bytes += n;
        while self.bytes > self.max {
            let Some((_, k)) = self.lru.pop_first() else { break };
            if let Some((t, _)) = self.map.remove(&k) {
                self.bytes -= size_of(&t);
            }
        }
    }

    fn remove(&mut self, k: &MemKey) {
        if let Some((t, used)) = self.map.remove(k) {
            self.lru.remove(&used);
            self.bytes -= size_of(&t);
        }
    }

    fn forget(&mut self, path: &Path) {
        let keys: Vec<MemKey> = self.map.keys().filter(|k| k.0 == path).cloned().collect();
        for k in keys {
            self.remove(&k);
        }
    }
}

fn size_of(t: &Thumbnail) -> usize {
    t.raster.width() as usize * t.raster.height() as usize * 4
}

/// How a [`Thumbnailer`] works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbnailerOptions {
    /// Worker threads (0: one per core, at most 4).
    pub threads: usize,
    /// How thumbnails are made.
    pub thumb: ThumbOptions,
    /// The memory cache's budget in bytes (128 MiB by default).
    pub memory_bytes: usize,
    /// The disk cache's folder ([`DiskCache::default_dir`] by default; `None`: no disk cache).
    pub disk: Option<PathBuf>,
    /// The disk cache's budget in bytes (512 MiB by default).
    pub disk_bytes: u64,
    /// Pictures of fewer bytes are not kept on disk (64 KiB by default: they are about as quick to make again).
    pub disk_min_file: u64,
}

impl Default for ThumbnailerOptions {
    fn default() -> ThumbnailerOptions {
        ThumbnailerOptions {
            threads: 0,
            thumb: ThumbOptions::default(),
            memory_bytes: 128 << 20,
            disk: DiskCache::default_dir(),
            disk_bytes: 512 << 20,
            disk_min_file: 64 * 1024,
        }
    }
}

struct Shared {
    memory: Mutex<Memory>,
    disk: Option<DiskCache>,
    options: ThumbnailerOptions,
    /// The disk cache's folder as the system names it, to leave its own files alone.
    cache_dir: Option<PathBuf>,
    pruning: Mutex<bool>,
}

/// Thumbnails on worker threads, with a memory cache and a disk cache: ask by key, path, stamp and size, poll
/// for the answers (no callbacks). An answer from memory comes at the next poll without a thread; others are made
/// in [`Priority`] order (what shows first), from the disk cache when it holds the picture at this stamp, else by
/// [`thumbnail`], then kept in both caches. The disk cache is pruned when the thumbnailer starts and every 64
/// entries written, on a thread of its own.
///
/// ```
/// use brightkiln::imaging::browse::{Priority, Stamp, Thumbnailer, ThumbnailerOptions, ThumbSource};
/// use brightkiln::imaging::{self, EncodeOptions, PixelFormat, Raster};
/// use std::time::Duration;
///
/// let dir = std::env::temp_dir().join(format!("bk_thumbnailer_doc_{}", std::process::id()));
/// std::fs::create_dir_all(&dir).unwrap();
/// let path = dir.join("a.qoi");
/// imaging::save(&path, &Raster::new(300, 200, PixelFormat::RGB8).unwrap(), &Default::default(), &EncodeOptions::Qoi)
///     .unwrap();
/// let o = ThumbnailerOptions { threads: 1, disk: None, ..Default::default() };
/// let t = Thumbnailer::new(o).unwrap();
/// let stamp = Stamp::read(&path).unwrap();
/// t.request(1, &path, stamp, 96, Priority::Visible);
/// assert!(t.wait(Duration::from_secs(10)));
/// let (key, thumb) = t.poll().remove(0);
/// assert_eq!((key, thumb.unwrap().raster.width()), (1, 128));
/// t.request(1, &path, stamp, 100, Priority::Visible);          // the same bucket: from memory
/// assert_eq!(t.poll()[0].1.as_ref().unwrap().source, ThumbSource::Memory);
/// std::fs::remove_dir_all(&dir).unwrap();
/// ```
pub struct Thumbnailer {
    pool: Pool<Thumbnail>,
    shared: Arc<Shared>,
    ready: Mutex<Vec<(u64, Result<Thumbnail, ImagingError>)>>,
}

impl Thumbnailer {
    /// A thumbnailer (making the disk cache's folder when there is one).
    pub fn new(options: ThumbnailerOptions) -> Result<Thumbnailer, ImagingError> {
        let disk = match &options.disk {
            Some(d) => Some(DiskCache::new(d, options.disk_bytes)?),
            None => None,
        };
        let cache_dir = disk.as_ref().map(|d| std::fs::canonicalize(d.dir()).unwrap_or_else(|_| d.dir().to_path_buf()));
        let shared = Arc::new(Shared {
            memory: Mutex::new(Memory::new(options.memory_bytes)),
            disk,
            cache_dir,
            pruning: Mutex::new(false),
            options,
        });
        let t = Thumbnailer { pool: Pool::new(shared.options.threads)?, shared, ready: Mutex::new(Vec::new()) };
        prune_soon(&t.shared);
        Ok(t)
    }

    /// The disk cache, when there is one.
    pub fn disk(&self) -> Option<&DiskCache> {
        self.shared.disk.as_ref()
    }

    /// Asks for `path`'s thumbnail at `side` physical pixels under `key`; `stamp` is the file's size and date as
    /// listed ([`Stamp::of`]), which the memory cache is looked up by (the workers read the file's own).
    pub fn request(&self, key: u64, path: impl Into<PathBuf>, stamp: Stamp, side: u32, priority: Priority) {
        let path = path.into();
        let b = bucket(side);
        if let Some(t) = lock(&self.shared.memory).get(&(path.clone(), b, stamp)) {
            self.pool.cancel(key);
            lock(&self.ready).push((key, Ok(t)));
            return;
        }
        let sh = Arc::clone(&self.shared);
        self.pool.request(key, priority, false, Box::new(move || work(&sh, &path, side)));
    }

    /// Asks for a folder's thumbnail ([`folder_thumbnail`]) at `side` under `key`, as [`Thumbnailer::request`]
    /// does for a file (kept in memory by the folder's stamp, never on disk: its pictures change without it).
    pub fn request_folder(&self, key: u64, path: impl Into<PathBuf>, stamp: Stamp, side: u32, priority: Priority) {
        let path = path.into();
        let b = bucket(side);
        if let Some(t) = lock(&self.shared.memory).get(&(path.clone(), b, stamp)) {
            self.pool.cancel(key);
            lock(&self.ready).push((key, Ok(t)));
            return;
        }
        let sh = Arc::clone(&self.shared);
        self.pool.request(
            key,
            priority,
            false,
            Box::new(move || {
                let stamp = Stamp::read(&path)?;
                let t = folder_thumbnail(&path, side, &sh.options.thumb)?;
                lock(&sh.memory).put((path.clone(), b, stamp), &t);
                Ok(t)
            }),
        );
    }

    /// Moves keys still waiting to another priority, in the order given (what scrolled into view, say).
    pub fn reprioritize(&self, keys: &[u64], priority: Priority) {
        self.pool.reprioritize(keys, priority);
    }

    /// Drops a key's request.
    pub fn cancel(&self, key: u64) {
        self.pool.cancel(key);
        lock(&self.ready).retain(|r| r.0 != key);
    }

    /// Drops every request and every answer not yet polled (another folder).
    pub fn cancel_all(&self) {
        self.pool.cancel_all();
        lock(&self.ready).clear();
    }

    /// The answers since the last poll: those from memory first, then the workers' in the order they finished.
    pub fn poll(&self) -> Vec<(u64, Result<Thumbnail, ImagingError>)> {
        let mut out = std::mem::take(&mut *lock(&self.ready));
        out.extend(self.pool.poll());
        out
    }

    /// Waits until an answer can be polled (true) or `timeout` passes (false).
    pub fn wait(&self, timeout: Duration) -> bool {
        !lock(&self.ready).is_empty() || self.pool.wait(timeout)
    }

    /// The answers since the last poll whose keys pass `mine`, leaving the others for another poll: for parts of
    /// an app sharing one thumbnailer, each asking under keys of its own (0.34 4b2b).
    pub fn poll_where(&self, mine: impl Fn(u64) -> bool) -> Vec<(u64, Result<Thumbnail, ImagingError>)> {
        let mut out = Vec::new();
        lock(&self.ready).retain(|r| {
            if mine(r.0) {
                out.push(r.clone());
                false
            } else {
                true
            }
        });
        out.extend(self.pool.poll_where(&mine));
        out
    }

    /// Requests waiting or being made.
    pub fn pending(&self) -> usize {
        self.pool.pending()
    }

    /// Drops a picture's thumbnails from memory and disk (it changed).
    pub fn forget(&self, path: &Path) {
        lock(&self.shared.memory).forget(path);
        if let Some(d) = &self.shared.disk {
            d.remove(path);
        }
    }

    /// The memory cache's thumbnails and bytes.
    pub fn memory_usage(&self) -> (usize, usize) {
        let m = lock(&self.shared.memory);
        (m.map.len(), m.bytes)
    }

    /// How long a picture may take before it is answered "not responding" and its worker set aside (10 s).
    pub fn set_stuck_after(&self, d: Duration) {
        self.pool.set_stuck_after(d);
    }

    /// Worker threads alive (set-aside ones too).
    pub fn live_threads(&self) -> usize {
        self.pool.live_threads()
    }

    /// Workers set aside as hanging.
    pub fn hanging(&self) -> usize {
        self.pool.hanging()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// A worker's job: the disk cache, else made; kept in both.
fn work(sh: &Arc<Shared>, path: &Path, side: u32) -> Result<Thumbnail, ImagingError> {
    let b = bucket(side);
    let stamp = Stamp::read(path)?;
    let disk = sh.disk.as_ref().filter(|_| stamp.size >= sh.options.disk_min_file).filter(|_| {
        let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        sh.cache_dir.as_ref().is_none_or(|c| !real.starts_with(c))
    });
    if let Some(d) = disk {
        if let Some((raster, k)) = d.get_kept(path, stamp, b) {
            let profile =
                [ThumbProfile::Converted, ThumbProfile::Assumed, ThumbProfile::Unsupported][k.profile as usize];
            let t = Thumbnail { raster, size: k.size, source: ThumbSource::Disk, profile };
            lock(&sh.memory).put((path.to_path_buf(), b, stamp), &t);
            return Ok(t);
        }
    }
    let t = thumbnail(path, side, &sh.options.thumb)?;
    lock(&sh.memory).put((path.to_path_buf(), b, stamp), &t);
    if let Some(d) = disk {
        let profile = match t.profile {
            ThumbProfile::Converted => 0,
            ThumbProfile::Assumed => 1,
            ThumbProfile::Unsupported => 2,
        };
        // a cache that cannot be written is no cache: the thumbnail is still given
        if d.put_kept(path, stamp, b, &t.raster, Kept { size: t.size, profile }).is_ok()
            && d.writes().is_multiple_of(64)
        {
            prune_soon(sh);
        }
    }
    Ok(t)
}

/// Prunes the disk cache on a thread of its own, unless a pruning is under way.
fn prune_soon(sh: &Arc<Shared>) {
    if sh.disk.is_none() {
        return;
    }
    {
        let mut p = lock(&sh.pruning);
        if *p {
            return;
        }
        *p = true;
    }
    let s = Arc::clone(sh);
    let started = std::thread::Builder::new().name("bk-prune".into()).spawn(move || {
        if let Some(d) = &s.disk {
            d.prune();
        }
        *lock(&s.pruning) = false;
    });
    if started.is_err() {
        *lock(&sh.pruning) = false;
    }
}
