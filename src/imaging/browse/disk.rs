//! The thumbnail cache on disk: brightkiln's own PNG files, named by the MD5 of the picture's path and size bucket,
//! with the path, size, date and bucket as text keys checked on reading.

use crate::imaging::md5;
use crate::imaging::{png, ErrorKind, ImageMeta, ImagingError, Limits, PixelFormat, Raster, TextEntry};
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// The version of the thumbnail rule: a cache file of another version is made again.
pub(crate) const RULE_VERSION: u32 = 1;

/// What tells one state of a file from another: its size and date (a file written again is a new picture).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stamp {
    /// The size in bytes.
    pub size: u64,
    /// When it was last changed, when the system says.
    pub modified: Option<SystemTime>,
}

impl Stamp {
    /// A listed entry's stamp.
    pub fn of(e: &super::Entry) -> Stamp {
        Stamp { size: e.size, modified: e.modified }
    }

    /// A file's stamp now.
    pub fn read(path: &Path) -> Result<Stamp, ImagingError> {
        let m = std::fs::metadata(path)
            .map_err(|e| ImagingError::new(ErrorKind::Io, format!("cannot read {}: {e}", path.display())))?;
        Ok(Stamp { size: m.len(), modified: m.modified().ok() })
    }

    /// The date as text: nanoseconds from 1970 (negative before), or `none`.
    fn date_text(&self) -> String {
        match self.modified.map(|t| t.duration_since(SystemTime::UNIX_EPOCH)) {
            None => "none".into(),
            Some(Ok(d)) => d.as_nanos().to_string(),
            Some(Err(e)) => format!("-{}", e.duration().as_nanos()),
        }
    }
}

/// A path as text: itself when it is UTF-8 (with `/` between components on Windows too, so a cache's file names and
/// keys are the same on every system; Windows reads `/` back as a separator), else `hex:` and its bytes in hex.
pub(crate) fn path_text(p: &Path) -> String {
    match p.to_str() {
        Some(s) if cfg!(windows) => s.replace('\\', "/"),
        Some(s) => s.to_string(),
        None => format!("hex:{}", hex(p.as_os_str().as_encoded_bytes())),
    }
}

/// Bytes as lower-case hex digits.
fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// What a thumbnail kept on disk says about its picture besides the pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Kept {
    /// The picture's size as shown, when known.
    pub(crate) size: Option<(u32, u32)>,
    /// How its colours were made sRGB (0 converted, 1 assumed, 2 unsupported).
    pub(crate) profile: u8,
}

/// The browser's thumbnail cache on disk: one PNG file per picture and size bucket, keyed by the picture's path
/// (as given: use absolute paths), size and date, so a file written again is made again. Entries are 8-bit RGBA
/// sRGB thumbnails; the cache holds at most [`DiskCache::max_bytes`], pruned to 90% of it, oldest used first
/// ([`DiskCache::prune`]), and pruning also drops entries whose pictures are gone. On Unix the folder is made
/// readable by its owner only (0700) and its files too (0600): thumbnails show private pictures.
#[derive(Debug)]
pub struct DiskCache {
    dir: PathBuf,
    max_bytes: u64,
    writes: AtomicU64,
}

/// What [`DiskCache::prune`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    /// Entries dropped for room.
    pub old: usize,
    /// Entries dropped because their pictures are gone.
    pub gone: usize,
    /// Leftover temporary files dropped (from writes cut short).
    pub temporary: usize,
    /// Entries left.
    pub files: usize,
    /// Their bytes.
    pub bytes: u64,
}

static TMP: AtomicU64 = AtomicU64::new(0);

impl DiskCache {
    /// A cache in `dir` (made if missing) of at most `max_bytes`.
    pub fn new(dir: impl Into<PathBuf>, max_bytes: u64) -> Result<DiskCache, ImagingError> {
        let dir = dir.into();
        make_dir(&dir).map_err(|e| ImagingError::new(ErrorKind::Io, format!("cannot make {}: {e}", dir.display())))?;
        Ok(DiskCache { dir, max_bytes, writes: AtomicU64::new(0) })
    }

    /// The usual place for brightkiln's thumbnails: `~/Library/Caches/brightkiln/thumbnails` on a Mac,
    /// `$XDG_CACHE_HOME/brightkiln/thumbnails` (else `~/.cache/...`) on other Unix systems,
    /// `%LOCALAPPDATA%\brightkiln\thumbnails` on Windows; `None` when the system gives no home.
    pub fn default_dir() -> Option<PathBuf> {
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let base = if cfg!(windows) {
            var("LOCALAPPDATA")?
        } else if cfg!(target_os = "macos") {
            var("HOME")?.join("Library").join("Caches")
        } else {
            var("XDG_CACHE_HOME").or_else(|| var("HOME").map(|h| h.join(".cache")))?
        };
        Some(base.join("brightkiln").join("thumbnails"))
    }

    /// The cache's folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The most bytes kept.
    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    /// The file an entry is kept in: the MD5 of the path's text, a 0 byte and the bucket, in hex.
    pub fn file_for(&self, path: &Path, bucket: u32) -> PathBuf {
        let mut key = path_text(path).into_bytes();
        key.push(0);
        key.extend_from_slice(bucket.to_string().as_bytes());
        let name = hex(&md5::digest(&key));
        self.dir.join(format!("{name}.png"))
    }

    /// The thumbnail kept for this picture, stamp and bucket, when there is one that matches (a damaged or
    /// stale file is left for [`DiskCache::put`] to replace). A hit marks the entry used now.
    pub fn get(&self, path: &Path, stamp: Stamp, bucket: u32) -> Option<Raster> {
        self.get_kept(path, stamp, bucket).map(|(r, _)| r)
    }

    pub(crate) fn get_kept(&self, path: &Path, stamp: Stamp, bucket: u32) -> Option<(Raster, Kept)> {
        let file = self.file_for(path, bucket);
        let bytes = read_capped(&file, 32 << 20)?;
        let limits = Limits { max_width: bucket, max_height: bucket, ..Limits::default() };
        let d = png::decode(&bytes, &png::DecodeOptions { limits, ..Default::default() }).ok()?;
        let m = &d.meta;
        let want = [
            ("bk:version", RULE_VERSION.to_string()),
            ("bk:path", path_text(path)),
            ("bk:size", stamp.size.to_string()),
            ("bk:mtime", stamp.date_text()),
            ("bk:bucket", bucket.to_string()),
        ];
        if want.iter().any(|(k, v)| m.text_value(k) != Some(v.as_str())) {
            return None;
        }
        let r = d.raster.convert(PixelFormat::RGBA8, &Default::default()).ok()?;
        let size = m.text_value("bk:shown").and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        });
        let profile = m.text_value("bk:profile").and_then(|p| p.parse().ok()).filter(|p| *p <= 2)?;
        // used now (a cache on a read-only disk is still read)
        if let Ok(f) = std::fs::File::options().write(true).open(&file) {
            let _ = f.set_modified(SystemTime::now());
        }
        Some((r, Kept { size, profile }))
    }

    /// Keeps a thumbnail for this picture, stamp and bucket (8-bit RGBA, at most the bucket on each side),
    /// replacing what was kept.
    pub fn put(&self, path: &Path, stamp: Stamp, bucket: u32, thumb: &Raster) -> Result<(), ImagingError> {
        self.put_kept(path, stamp, bucket, thumb, Kept { size: None, profile: 0 })
    }

    pub(crate) fn put_kept(
        &self,
        path: &Path,
        stamp: Stamp,
        bucket: u32,
        thumb: &Raster,
        kept: Kept,
    ) -> Result<(), ImagingError> {
        if thumb.format() != PixelFormat::RGBA8 || thumb.width() > bucket || thumb.height() > bucket {
            return Err(ImagingError::invalid("a cached thumbnail is 8-bit RGBA within its bucket"));
        }
        let mut text = vec![
            TextEntry::new("bk:version", RULE_VERSION.to_string()),
            TextEntry::new("bk:path", path_text(path)),
            TextEntry::new("bk:size", stamp.size.to_string()),
            TextEntry::new("bk:mtime", stamp.date_text()),
            TextEntry::new("bk:bucket", bucket.to_string()),
            TextEntry::new("bk:profile", kept.profile.to_string()),
        ];
        if let Some((w, h)) = kept.size {
            text.push(TextEntry::new("bk:shown", format!("{w}x{h}")));
        }
        let meta = ImageMeta { text, ..Default::default() };
        let o = png::EncodeOptions { reduce: false, ..Default::default() };
        let bytes = png::encode_with(thumb, &meta, &o)?;
        write_private(&self.file_for(path, bucket), &bytes)
            .map_err(|e| ImagingError::new(ErrorKind::Io, format!("cannot write a cached thumbnail: {e}")))?;
        self.writes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// Writes counted since the cache was made (the thumbnailer prunes every 64).
    pub(crate) fn writes(&self) -> u64 {
        self.writes.load(Ordering::Relaxed)
    }

    /// Drops what is kept for a picture, in every bucket.
    pub fn remove(&self, path: &Path) {
        for b in super::thumb::BUCKETS {
            let _ = std::fs::remove_file(self.file_for(path, b));
        }
    }

    /// The entries kept and their bytes.
    pub fn usage(&self) -> (usize, u64) {
        let e = self.entries();
        (e.len(), e.iter().map(|x| x.1).sum())
    }

    /// Drops every entry.
    pub fn clear(&self) {
        for (p, ..) in self.entries() {
            let _ = std::fs::remove_file(p);
        }
    }

    /// (file, bytes, last used) of every entry.
    fn entries(&self) -> Vec<(PathBuf, u64, SystemTime)> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        rd.filter_map(|e| e.ok())
            .filter(|e| is_entry_name(&e.file_name()))
            .filter_map(|e| {
                let m = e.metadata().ok()?;
                m.is_file().then(|| (e.path(), m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)))
            })
            .collect()
    }

    /// Drops entries whose pictures are gone and temporary files over an hour old, then, when over
    /// [`DiskCache::max_bytes`], the least recently used entries until the rest fit in 90% of it.
    pub fn prune(&self) -> Pruned {
        let mut out = Pruned::default();
        let now = SystemTime::now();
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            for e in rd.filter_map(|e| e.ok()) {
                let n = e.file_name();
                let stale = |e: &std::fs::DirEntry| {
                    e.metadata()
                        .and_then(|m| m.modified())
                        .is_ok_and(|t| now.duration_since(t).unwrap_or_default() > Duration::from_secs(3600))
                };
                let b = n.as_encoded_bytes();
                if b.ends_with(b".tmp") && b.starts_with(b".") && stale(&e) && std::fs::remove_file(e.path()).is_ok() {
                    out.temporary += 1;
                }
            }
        }
        let mut entries = Vec::new();
        for (p, n, t) in self.entries() {
            match source_of(&p) {
                Some(src) if !src.exists() => {
                    if std::fs::remove_file(&p).is_ok() {
                        out.gone += 1;
                    }
                }
                _ => entries.push((p, n, t)),
            }
        }
        let mut total: u64 = entries.iter().map(|e| e.1).sum();
        if total > self.max_bytes {
            entries.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
            let goal = self.max_bytes / 10 * 9;
            let mut keep = Vec::new();
            for e in entries {
                if total > goal && std::fs::remove_file(&e.0).is_ok() {
                    total -= e.1;
                    out.old += 1;
                } else {
                    keep.push(e);
                }
            }
            entries = keep;
        }
        out.files = entries.len();
        out.bytes = total;
        out
    }
}

/// An entry's name: 32 hex digits and `.png`.
fn is_entry_name(n: &OsString) -> bool {
    let b = n.as_encoded_bytes();
    b.len() == 36 && b.ends_with(b".png") && b[..32].iter().all(|c| c.is_ascii_hexdigit())
}

/// The picture an entry was made from: its `bk:path` key, read from the text chunks before the image data.
fn source_of(file: &Path) -> Option<PathBuf> {
    let b = read_capped(file, 64 * 1024).or_else(|| {
        let mut v = Vec::new();
        std::fs::File::open(file).ok()?.take(64 * 1024).read_to_end(&mut v).ok()?;
        Some(v)
    })?;
    let mut at = 8;
    while let Some(len) = b.get(at..at + 4).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize) {
        let kind = b.get(at + 4..at + 8)?;
        let body = b.get(at + 8..(at + 8).checked_add(len)?)?;
        let text = match kind {
            b"tEXt" => body.strip_prefix(b"bk:path\0").map(|v| v.iter().map(|&c| c as char).collect::<String>()),
            // keyword, compression flag and method (0, 0: plain), language and translated key (empty)
            b"iTXt" => {
                body.strip_prefix(b"bk:path\0\0\0\0\0").and_then(|v| std::str::from_utf8(v).ok().map(String::from))
            }
            b"IDAT" | b"IEND" => return None,
            _ => None,
        };
        if let Some(t) = text {
            return path_of_text(&t);
        }
        at = at.checked_add(len.checked_add(12)?)?;
    }
    None
}

/// The path written by [`path_text`].
fn path_of_text(t: &str) -> Option<PathBuf> {
    let Some(hex) = t.strip_prefix("hex:") else { return Some(PathBuf::from(t)) };
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    let bytes: Option<Vec<u8>> =
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()).collect();
    bytes_path(bytes?)
}

#[cfg(unix)]
fn bytes_path(b: Vec<u8>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(OsString::from_vec(b)))
}

#[cfg(not(unix))]
fn bytes_path(_: Vec<u8>) -> Option<PathBuf> {
    None // other systems' paths are not raw bytes: such an entry is kept until pruned for room
}

/// A whole small file, `None` when missing, unreadable or larger than `cap`.
fn read_capped(p: &Path, cap: u64) -> Option<Vec<u8>> {
    let f = std::fs::File::open(p).ok()?;
    if f.metadata().ok()?.len() > cap {
        return None;
    }
    let mut v = Vec::new();
    f.take(cap).read_to_end(&mut v).ok()?;
    Some(v)
}

#[cfg(unix)]
fn make_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

#[cfg(not(unix))]
fn make_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

/// Writes a file readable by its owner only, through a temporary file renamed over it (no sync: a cache entry
/// cut short is made again).
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let n = TMP.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".{name}.{}-{n}.tmp", std::process::id()));
    let mut o = std::fs::File::options();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let r = (|| {
        let mut f = o.open(&tmp)?;
        f.write_all(bytes)?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}
