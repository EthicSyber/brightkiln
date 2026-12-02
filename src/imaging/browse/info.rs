//! What a file is: its format and size, read from as little of it as the answer needs.

use super::pool::{Pool, Priority};
use crate::compress::crc32_update;
use crate::compress::zip::{ZipLimits, ZipReader};
use crate::data;
use crate::imaging::doc::{bkimage_probe, DocFormat, BKIMAGE_SIGNATURE, ORA_MIMETYPE};
use crate::imaging::jpeg::meta::exif_ok;
use crate::imaging::meta::exif_orientation;
use crate::imaging::{probe, ErrorKind, Format, ImagingError, Orientation};
use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What [`file_info`] found: the file's format and the picture's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileInfo {
    /// The format, from the content (a document's, or an image codec's).
    pub format: DocFormat,
    /// The width and height as stored.
    pub stored: (u32, u32),
    /// The EXIF orientation the picture is shown with (JPEG, PNG, TIFF and WebP; [`Orientation::Normal`] for the
    /// others, as their readers apply none).
    pub orientation: Orientation,
    /// Whether the file holds an animation.
    pub animated: bool,
    /// The number of frames, when the file says (GIF and animated WebP).
    pub frames: Option<u32>,
    /// Whether the name's extension is one of the format's (a `.png` holding a JPEG gives false).
    pub extension_matches: bool,
}

impl FileInfo {
    /// The picture's size as shown (turned by its orientation), what decoding or loading it gives.
    pub fn size(&self) -> (u32, u32) {
        let (w, h) = self.stored;
        if self.orientation.swaps_size() {
            (h, w)
        } else {
            (w, h)
        }
    }
}

/// How [`file_info`] reads a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InfoOptions {
    /// The bytes read from the file's start (default 256 KiB).
    pub head: usize,
    /// A file whose header goes past `head` (a GIF's frames, metadata before a JPEG's frame header) is read whole
    /// when it is no larger than this (default 16 MiB); else what `head` holds is what is known.
    pub whole: u64,
    /// The limits for OpenRaster archives (read by seeking: only the central directory, `mimetype` and
    /// `stack.xml`).
    pub zip: ZipLimits,
    /// The largest `stack.xml` read (default 1 MiB).
    pub max_xml: u64,
}

impl Default for InfoOptions {
    fn default() -> InfoOptions {
        InfoOptions { head: 256 * 1024, whole: 16 << 20, zip: ZipLimits::default(), max_xml: 1 << 20 }
    }
}

/// What a file is: a `.bkimage` file (its header), an OpenRaster file (`stack.xml`), a PSD file or an image of any
/// codec (its header, through [`probe`](crate::imaging::probe)), and the EXIF orientation it is shown with. Only
/// the file's first bytes are read (see [`InfoOptions`]); the pixels never are, so a file that gives an answer may
/// still fail to decode.
///
/// ```
/// use brightkiln::imaging::browse::{file_info, InfoOptions};
/// use brightkiln::imaging::doc::DocFormat;
/// use brightkiln::imaging::{self, EncodeOptions, Format, PixelFormat, Raster};
///
/// let path = std::env::temp_dir().join(format!("bk_info_doc_{}.qoi", std::process::id()));
/// imaging::save(&path, &Raster::new(30, 20, PixelFormat::RGB8).unwrap(), &Default::default(), &EncodeOptions::Qoi)
///     .unwrap();
/// let i = file_info(&path, &InfoOptions::default()).unwrap();
/// assert_eq!((i.format, i.size(), i.extension_matches), (DocFormat::Image(Format::Qoi), (30, 20), true));
/// std::fs::remove_file(&path).unwrap();
/// ```
pub fn file_info(path: impl AsRef<Path>, o: &InfoOptions) -> Result<FileInfo, ImagingError> {
    let path = path.as_ref();
    let io =
        |what: &str, e: std::io::Error| ImagingError::new(ErrorKind::Io, format!("{what} {}: {e}", path.display()));
    let mut f = File::open(path).map_err(|e| io("cannot open", e))?;
    let len = f.metadata().map_err(|e| io("cannot read", e))?.len();
    let mut head = Vec::new();
    (&mut f).take(o.head as u64).read_to_end(&mut head).map_err(|e| io("cannot read", e))?;
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    let whole_ok = len <= o.whole;
    let mut src = Src { head, len, file: Some(f), whole_ok };
    let r = info(&mut src, o, ext.as_deref());
    r.map_err(|e| ImagingError { message: format!("{}: {}", path.display(), e.message), ..e })
}

/// [`file_info`] of a file in memory (all of it is read, whatever [`InfoOptions::head`] says); `ext` is the name's
/// extension, for [`FileInfo::extension_matches`].
pub fn info_of_bytes(bytes: &[u8], ext: Option<&str>, o: &InfoOptions) -> Result<FileInfo, ImagingError> {
    let mut src = Src { head: bytes.to_vec(), len: bytes.len() as u64, file: None, whole_ok: true };
    info(&mut src, o, ext.map(|e| e.to_lowercase()).as_deref())
}

/// The bytes known of a file, and the way to more.
struct Src {
    head: Vec<u8>,
    len: u64,
    file: Option<File>,
    whole_ok: bool,
}

impl Src {
    /// Whether `head` holds the whole file.
    fn complete(&self) -> bool {
        self.head.len() as u64 >= self.len
    }

    /// Reads the whole file into `head`, when allowed and not done.
    fn grow(&mut self) -> Result<bool, ImagingError> {
        if self.complete() || !self.whole_ok {
            return Ok(false);
        }
        let Some(f) = self.file.as_mut() else { return Ok(false) };
        let io = |e: std::io::Error| ImagingError::new(ErrorKind::Io, format!("cannot read: {e}"));
        f.rewind().map_err(io)?;
        let mut all = Vec::new();
        f.take(self.len).read_to_end(&mut all).map_err(io)?;
        self.head = all;
        Ok(true)
    }
}

fn info(src: &mut Src, o: &InfoOptions, ext: Option<&str>) -> Result<FileInfo, ImagingError> {
    let (format, stored, orientation, animated, frames) = if src.head.starts_with(&BKIMAGE_SIGNATURE) {
        let (w, h, _) = bkimage_probe(&src.head)?;
        (DocFormat::BkImage, (w, h), Orientation::Normal, false, None)
    } else if src.head.starts_with(b"PK\x03\x04") {
        let (w, h) = match src.file.as_mut() {
            Some(f) => {
                f.rewind().map_err(|e| ImagingError::new(ErrorKind::Io, format!("cannot read: {e}")))?;
                ora_size(&mut ZipReader::new(f, &o.zip).map_err(zip_err)?, o)?
            }
            None => ora_size(&mut ZipReader::from_bytes(&src.head, &o.zip).map_err(zip_err)?, o)?,
        };
        (DocFormat::OpenRaster, (w, h), Orientation::Normal, false, None)
    } else {
        let p = match probe(&src.head) {
            Ok(p) if p.format == Format::Gif && !src.complete() && src.grow()? => probe(&src.head)?,
            Ok(p) => p,
            Err(e) if e.kind != ErrorKind::Limit && src.grow()? => probe(&src.head)?,
            Err(e) => return Err(e),
        };
        let format = if p.format == Format::Psd { DocFormat::Psd } else { DocFormat::Image(p.format) };
        let orientation = orientation_of(p.format, &src.head);
        (format, (p.width, p.height), orientation, p.animated, p.frames)
    };
    Ok(FileInfo { format, stored, orientation, animated, frames, extension_matches: ext_matches(ext, format) })
}

fn zip_err(e: crate::compress::CompressError) -> ImagingError {
    let kind = if e.kind == crate::compress::ErrorKind::Limit { ErrorKind::Limit } else { ErrorKind::Format };
    ImagingError::new(kind, format!("not an image file of a known format: {e}"))
}

/// An OpenRaster file's canvas size (an archive that is not one is an error).
pub(crate) fn ora_size<R: Read + Seek>(z: &mut ZipReader<R>, o: &InfoOptions) -> Result<(u32, u32), ImagingError> {
    let not = || ImagingError::format("a zip archive, not an OpenRaster file");
    let m = z.index_of("mimetype").ok_or_else(not)?;
    if z.entries()[m].size > 64 || z.read(m).map_err(zip_err)?.trim_ascii() != ORA_MIMETYPE {
        return Err(not());
    }
    let s = z.index_of("stack.xml").ok_or_else(|| ImagingError::format("the OpenRaster file has no stack.xml"))?;
    if z.entries()[s].size > o.max_xml {
        return Err(ImagingError::limit("stack.xml is larger than the limits allow"));
    }
    let text = z.read(s).map_err(zip_err)?;
    let mut ro = data::ReadOptions::default();
    ro.limits.max_input = o.max_xml;
    let xml = data::Document::read_xml(&text, &ro).map_err(|e| ImagingError::format(format!("stack.xml: {e}")))?;
    let root = xml.xml_element().and_then(|id| xml.node(id));
    let Some(image) = root.filter(|n| n.name() == Some("image")) else {
        return Err(ImagingError::format("stack.xml: the root element is not <image>"));
    };
    let dim = |k: &str| match image.attr(k).map(|v| v.trim().parse::<u32>()) {
        Some(Ok(v)) if v > 0 => Ok(v),
        _ => Err(ImagingError::format(format!("stack.xml: <image> needs {k}, a whole number above 0"))),
    };
    Ok((dim("w")?, dim("h")?))
}

fn ext_matches(ext: Option<&str>, f: DocFormat) -> bool {
    let Some(e) = ext else { return false };
    match f {
        DocFormat::BkImage => e == "bkimage",
        DocFormat::OpenRaster => e == "ora",
        DocFormat::Psd => e == "psd" || e == "psb",
        DocFormat::Image(f) => Format::from_extension(e) == Some(f),
    }
}

/// The EXIF orientation of an image file, found where its reader finds it.
pub(crate) fn orientation_of(f: Format, b: &[u8]) -> Orientation {
    let exif = match f {
        Format::Jpeg => jpeg_exif(b),
        Format::Png => png_exif(b),
        Format::WebP => webp_exif(b),
        Format::Tiff => Some(b),
        _ => None,
    };
    exif.and_then(exif_orientation).map_or(Orientation::Normal, |(o, _, _)| o)
}

/// The EXIF data the JPEG reader keeps: the first APP1 segment starting `Exif\0` whose data (after its 6 bytes)
/// starts as TIFF does, markers found as the reader finds them (bytes between segments and stuffed bytes passed
/// over), to the end of the image. The data is given without the `Exif\0\0` prefix.
pub(crate) fn jpeg_exif(b: &[u8]) -> Option<&[u8]> {
    if !b.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut i = 2;
    loop {
        let at = find_marker(b, i)?;
        let code = b[at + 1];
        match code {
            0xD9 => return None,
            0x01 | 0xD0..=0xD8 => i = at + 2,
            _ => {
                let len = u16::from_be_bytes([*b.get(at + 2)?, *b.get(at + 3)?]) as usize;
                if len < 2 {
                    return None;
                }
                let body = b.get(at + 4..at + 2 + len)?;
                if code == 0xE1 && body.len() >= 6 && body.starts_with(b"Exif\0") && exif_ok(&body[6..]) {
                    return Some(&body[6..]);
                }
                i = at + 2 + len;
            }
        }
    }
}

/// The next marker at or after `i` (the JPEG reader's rule: other bytes, `FF 00` and fill `FF`s passed over).
fn find_marker(buf: &[u8], mut i: usize) -> Option<usize> {
    loop {
        if *buf.get(i)? != 0xFF {
            i += 1;
            continue;
        }
        match *buf.get(i + 1)? {
            0xFF => i += 1,
            0x00 => i += 2,
            _ => return Some(i),
        }
    }
}

/// The first `eXIf` chunk whose CRC holds (a damaged one is passed over, as the reader does).
fn png_exif(b: &[u8]) -> Option<&[u8]> {
    let mut at = 8;
    loop {
        let len = u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize;
        let kind = b.get(at + 4..at + 8)?;
        let body = b.get(at + 8..(at + 8).checked_add(len)?)?;
        let crc = u32::from_be_bytes(b.get(at + 8 + len..at + 12 + len)?.try_into().ok()?);
        if kind == b"eXIf" && crc32_update(0, &b[at + 4..at + 8 + len]) == crc {
            return exif_ok(body).then_some(body);
        }
        if kind == b"IEND" {
            return None;
        }
        at = at.checked_add(len.checked_add(12)?)?;
    }
}

/// The first `EXIF` chunk of a RIFF WebP file.
fn webp_exif(b: &[u8]) -> Option<&[u8]> {
    let mut at = 12;
    loop {
        let kind = b.get(at..at + 4)?;
        let len = u32::from_le_bytes(b.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        let body = b.get(at + 8..(at + 8).checked_add(len)?)?;
        if kind == b"EXIF" {
            let d = body.strip_prefix(b"Exif\0\0").unwrap_or(body);
            return exif_ok(d).then_some(d);
        }
        at = at.checked_add(len.checked_add(8 + (len & 1))?)?;
    }
}

/// [`file_info`] on worker threads: ask by key and path, poll for the answers (no callbacks).
///
/// ```
/// use brightkiln::imaging::browse::{InfoOptions, Infos, Priority};
/// use std::time::Duration;
///
/// let infos = Infos::new(1, InfoOptions::default()).unwrap();
/// infos.request(7, "/no/such/file.png", Priority::Visible);
/// assert!(infos.wait(Duration::from_secs(10)));
/// let done = infos.poll();
/// assert_eq!(done.len(), 1);
/// assert!(matches!(&done[0], (7, Err(_))));
/// ```
pub struct Infos {
    pool: Pool<FileInfo>,
    options: InfoOptions,
}

impl Infos {
    /// Worker threads for file details (`threads` 0: one per core, at most 4).
    pub fn new(threads: usize, options: InfoOptions) -> Result<Infos, ImagingError> {
        Ok(Infos { pool: Pool::new(threads)?, options })
    }

    /// Asks for a file's details under `key` (asking again before the answer moves it to `priority`; a key being
    /// read is not read twice).
    pub fn request(&self, key: u64, path: impl Into<PathBuf>, priority: Priority) {
        let (path, o) = (path.into(), self.options);
        self.pool.request(key, priority, false, Box::new(move || file_info(&path, &o)));
    }

    /// Moves keys still waiting to another priority, in the order given.
    pub fn reprioritize(&self, keys: &[u64], priority: Priority) {
        self.pool.reprioritize(keys, priority);
    }

    /// Drops a key's request (its answer is not given, even if being read).
    pub fn cancel(&self, key: u64) {
        self.pool.cancel(key);
    }

    /// Drops every request, and answers not yet polled (for another folder).
    pub fn cancel_all(&self) {
        self.pool.cancel_all();
    }

    /// The answers since the last poll, in the order they came. A file still being read after the time
    /// [`Infos::set_stuck_after`] gives is answered with an error ("not responding"), and its worker is set aside
    /// and replaced (at most 4 set aside at once).
    pub fn poll(&self) -> Vec<(u64, Result<FileInfo, ImagingError>)> {
        self.pool.poll()
    }

    /// Waits until an answer can be polled (true) or `timeout` passes (false).
    pub fn wait(&self, timeout: Duration) -> bool {
        self.pool.wait(timeout)
    }

    /// Requests waiting or being read.
    pub fn pending(&self) -> usize {
        self.pool.pending()
    }

    /// How long a file may take before it is answered "not responding" (10 s by default).
    pub fn set_stuck_after(&self, d: Duration) {
        self.pool.set_stuck_after(d);
    }

    /// Worker threads alive (set-aside ones too).
    pub fn live_threads(&self) -> usize {
        self.pool.live_threads()
    }

    /// Workers set aside as hanging, still blocked in the system.
    pub fn hanging(&self) -> usize {
        self.pool.hanging()
    }
}
