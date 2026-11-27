//! Zip archives: reading from memory or any `Read + Seek` source, and writing stored and deflated entries.
//!
//! Everything here is written in-house and is safe to point at untrusted archives: reading never panics, checks
//! every entry's CRC-32, keeps to its [`ZipLimits`], and refuses archives whose entries overlap one another or the
//! central directory (the trick behind "zip bombs" that pack many entries into the same bytes).
//!
//! - **Names**: with the UTF-8 flag (bit 11) a name is UTF-8; without it, an Info-ZIP Unicode path field (0x7075)
//!   whose CRC matches the stored name gives the name, else the bytes are read as code page 437 (as the zip
//!   specification says, and as Python's `zipfile` does). Comments likewise (0x6375). The writer stores names as
//!   UTF-8, setting the flag only when a name is not ASCII.
//! - **ZIP64** is read wherever it appears and written when an entry, an offset or the entry count needs it
//!   ([`Zip64::Auto`]), or for every entry that asks for it ([`Zip64::Always`], like Info-ZIP's `zip -fz`).
//! - **Data descriptors** (flag bit 3) are read and checked. The writer always writes the sizes and CRC in the
//!   local header and never a descriptor (so the first entry of an OpenRaster or EPUB file is as those formats
//!   need), except when copying an encrypted entry that has one ([`ZipWriter::add_raw`]).
//! - **Kept for later**: every [`Entry`] keeps its method number, flags, version fields, attributes, times, raw
//!   extra fields and comment. Entries of other methods, or encrypted ones, are listed; reading their data fails
//!   with [`ErrorKind::Unsupported`](super::ErrorKind::Unsupported) ("unsupported method 14", "entry 3 is
//!   encrypted"), and they can still be copied whole into another archive with [`ZipReader::raw_data`] and
//!   [`ZipWriter::add_raw`].
//!
//! Names are not checked for safety when reading (an archive may hold `../x` or `/etc/passwd`): before writing an
//! entry to disk, turn its name into a relative path with [`safe_path`].
//!
//! ```
//! use brightkiln::compress::zip::{EntryOptions, Method, ZipLimits, ZipReader, ZipWriter};
//!
//! let mut w = ZipWriter::new(Vec::new());
//! w.add("mimetype", b"image/openraster", &EntryOptions::stored()).unwrap();
//! w.add("notes/hello.txt", "héllo, héllo, héllo".as_bytes(), &EntryOptions::default()).unwrap();
//! let file = w.finish().unwrap();
//!
//! let mut r = ZipReader::from_bytes(&file, &ZipLimits::default()).unwrap();
//! assert_eq!(r.len(), 2);
//! assert_eq!(r.entries()[0].method, Method::Stored);
//! let i = r.index_of("notes/hello.txt").unwrap();
//! assert_eq!(r.read(i).unwrap(), "héllo, héllo, héllo".as_bytes());
//! ```

mod cp437;
mod path;
mod read;
mod write;

pub use path::safe_path;
pub use read::{EntryReader, ZipReader};
pub use write::ZipWriter;

/// How an entry's data is compressed.
///
/// ```
/// use brightkiln::compress::zip::Method;
///
/// assert_eq!(Method::from_number(8), Method::Deflated);
/// assert_eq!(Method::from_number(14), Method::Other(14));
/// assert_eq!(Method::Other(14).number(), 14);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Method {
    /// Method 0: stored as it is.
    Stored,
    /// Method 8: DEFLATE.
    Deflated,
    /// Any other method number (listed and copied, not read).
    Other(u16),
}

impl Method {
    /// The method for a number from an archive.
    pub fn from_number(n: u16) -> Method {
        match n {
            0 => Method::Stored,
            8 => Method::Deflated,
            n => Method::Other(n),
        }
    }

    /// The method's number in an archive.
    pub fn number(self) -> u16 {
        match self {
            Method::Stored => 0,
            Method::Deflated => 8,
            Method::Other(n) => n,
        }
    }
}

/// When the writer uses ZIP64 fields for an entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Zip64 {
    /// Only when the entry's sizes or offset need them (4 GiB or more), and the end records when the archive needs
    /// them (more than 65 534 entries, or a central directory past 4 GiB). An entry streamed with
    /// [`ZipWriter::add_from`] that grows to 4 GiB fails: give it [`Zip64::Always`].
    #[default]
    Auto,
    /// Always, for this entry (in its local header and the central directory), and so the ZIP64 end records too.
    Always,
}

/// A time as a zip archive's DOS fields store it: local time with no zone, to two seconds, from 1980 to 2107.
///
/// The default is 1980-01-01 00:00:00, the earliest the fields can hold, so that the bytes of an archive depend
/// only on what is put in it.
///
/// ```
/// use brightkiln::compress::zip::DosTime;
///
/// let t = DosTime::new(2026, 11, 26, 14, 30, 59).unwrap();
/// assert_eq!(t.parts(), (2026, 11, 26, 14, 30, 58)); // seconds are kept to two
/// assert_eq!(DosTime::default().parts(), (1980, 1, 1, 0, 0, 0));
/// assert!(DosTime::new(1979, 12, 31, 0, 0, 0).is_none());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DosTime {
    /// The date field: day (bits 0 to 4), month (5 to 8), years since 1980 (9 to 15).
    pub date: u16,
    /// The time field: seconds / 2 (bits 0 to 4), minutes (5 to 10), hours (11 to 15).
    pub time: u16,
}

impl Default for DosTime {
    fn default() -> Self {
        DosTime { date: (1 << 5) | 1, time: 0 }
    }
}

impl DosTime {
    /// The fields for a date and time (seconds rounded down to even); `None` outside 1980 to 2107 or for a
    /// month, day, hour, minute or second out of range.
    pub fn new(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Option<DosTime> {
        if !(1980..=2107).contains(&year)
            || !(1..=12).contains(&month)
            || !(1..=31).contains(&day)
            || hour > 23
            || minute > 59
            || second > 59
        {
            return None;
        }
        Some(DosTime {
            date: ((year - 1980) << 9) | ((month as u16) << 5) | day as u16,
            time: ((hour as u16) << 11) | ((minute as u16) << 5) | (second as u16 / 2),
        })
    }

    /// `(year, month, day, hour, minute, second)` as stored (an archive may hold values out of range, such as
    /// month 0: they are given as they are).
    pub fn parts(self) -> (u16, u8, u8, u8, u8, u8) {
        let d = self.date;
        let t = self.time;
        (
            1980 + (d >> 9),
            ((d >> 5) & 15) as u8,
            (d & 31) as u8,
            (t >> 11) as u8,
            ((t >> 5) & 63) as u8,
            ((t & 31) * 2) as u8,
        )
    }
}

/// One entry of an archive, as its central directory and local header describe it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The name, decoded (UTF-8 by the flag or a Unicode path field, else code page 437); invalid UTF-8 under the
    /// flag gives U+FFFD for the bad bytes. Directories end with `/`.
    pub name: String,
    /// The name's bytes as stored in the central directory.
    pub raw_name: Vec<u8>,
    /// The compression method.
    pub method: Method,
    /// The general-purpose flags: bit 0 encrypted, bit 3 data descriptor, bit 6 strong encryption, bit 11 UTF-8.
    pub flags: u16,
    /// "Version made by": the system in the high byte (0 DOS, 3 Unix, ...), the spec version times 10 below.
    pub version_made_by: u16,
    /// "Version needed to extract" (10, 20, 45, ...).
    pub version_needed: u16,
    /// The DOS modification time.
    pub time: DosTime,
    /// The modification time of the extended timestamp field (0x5455) in seconds since 1970 UTC, when there is
    /// one (from the local header's field, else the central directory's).
    pub modified: Option<i64>,
    /// The CRC-32 of the data, from the central directory.
    pub crc32: u32,
    /// The size of the data as stored.
    pub compressed_size: u64,
    /// The size of the data once read.
    pub size: u64,
    /// The internal attributes (bit 0: text).
    pub internal_attributes: u16,
    /// The external attributes: Unix mode in the high 16 bits when made on Unix, DOS attributes in the low byte.
    pub external_attributes: u32,
    /// The local header's extra fields, raw (ZIP64 included).
    pub local_extra: Vec<u8>,
    /// The central directory's extra fields, raw.
    pub central_extra: Vec<u8>,
    /// The comment, decoded as the name is.
    pub comment: String,
    /// The comment's bytes as stored.
    pub raw_comment: Vec<u8>,
    /// Where the local header starts, from the start of the archive.
    pub offset: u64,
    /// Whether the central directory used ZIP64 fields for this entry.
    pub zip64: bool,
    /// Where the data starts (after the local header).
    data_start: u64,
    /// A problem found in the local header, given when the data is read.
    problem: Option<super::CompressError>,
}

impl Entry {
    /// A directory: the name ends with `/` (or the DOS directory attribute is set).
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/') || self.external_attributes & 0x10 != 0
    }

    /// Encrypted (flag bit 0).
    pub fn is_encrypted(&self) -> bool {
        self.flags & 1 != 0
    }

    /// The Unix mode (permission and file type bits) when the entry was made on Unix and has one.
    pub fn unix_mode(&self) -> Option<u32> {
        let m = self.external_attributes >> 16;
        (self.version_made_by >> 8 == 3 && m != 0).then_some(m)
    }
}

/// How [`ZipWriter::add`], [`ZipWriter::add_dir`] and [`ZipWriter::add_from`] write an entry.
///
/// ```
/// use brightkiln::compress::zip::{EntryOptions, Method, Zip64};
///
/// let o = EntryOptions::default();
/// assert_eq!((o.method, o.level, o.zip64), (Method::Deflated, 6, Zip64::Auto));
/// assert_eq!(EntryOptions::stored().method, Method::Stored);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryOptions {
    /// [`Method::Stored`] or [`Method::Deflated`] (the default); other methods cannot be written (copy such
    /// entries with [`ZipWriter::add_raw`]).
    pub method: Method,
    /// The DEFLATE level, 0 to 9 (default 6).
    pub level: u8,
    /// When to use ZIP64 fields (default [`Zip64::Auto`]).
    pub zip64: Zip64,
    /// The DOS modification time (default 1980-01-01 00:00:00).
    pub time: DosTime,
    /// A modification time for an extended timestamp field (0x5455), seconds since 1970 UTC within the 32-bit
    /// range (default none).
    pub modified: Option<i64>,
    /// The external attributes (default: Unix mode 0o100644 for files, 0o40755 and the DOS directory bit for
    /// directories).
    pub external_attributes: Option<u32>,
    /// A comment (default none).
    pub comment: String,
    /// More extra fields for the local header, raw (whole fields: id, length, data; not ZIP64's 0x0001, which the
    /// writer manages, nor 0x5455 together with `modified`).
    pub local_extra: Vec<u8>,
    /// More extra fields for the central directory, raw (as `local_extra`).
    pub central_extra: Vec<u8>,
}

impl Default for EntryOptions {
    fn default() -> Self {
        EntryOptions {
            method: Method::Deflated,
            level: 6,
            zip64: Zip64::Auto,
            time: DosTime::default(),
            modified: None,
            external_attributes: None,
            comment: String::new(),
            local_extra: Vec::new(),
            central_extra: Vec::new(),
        }
    }
}

impl EntryOptions {
    /// The defaults with [`Method::Stored`].
    pub fn stored() -> EntryOptions {
        EntryOptions { method: Method::Stored, ..EntryOptions::default() }
    }
}

/// Limits against hostile or broken archives, for [`ZipReader`].
///
/// ```
/// use brightkiln::compress::zip::ZipLimits;
///
/// let l = ZipLimits::default();
/// assert_eq!((l.max_entries, l.max_entry_size, l.max_total), (65_536, 1 << 30, 4 << 30));
/// assert_eq!(ZipLimits::none().max_total, u64::MAX);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZipLimits {
    /// The most entries an archive may list (default 65 536).
    pub max_entries: u64,
    /// The largest entry that may be read, by its recorded size (default 1 GiB).
    pub max_entry_size: u64,
    /// The most bytes all reads from one reader may give together (default 4 GiB).
    pub max_total: u64,
}

impl Default for ZipLimits {
    fn default() -> Self {
        ZipLimits { max_entries: 1 << 16, max_entry_size: 1 << 30, max_total: 4 << 30 }
    }
}

impl ZipLimits {
    /// No limits at all (for trusted archives).
    pub fn none() -> ZipLimits {
        ZipLimits { max_entries: u64::MAX, max_entry_size: u64::MAX, max_total: u64::MAX }
    }
}

// ---------------------------------------------------------------- shared byte helpers

pub(crate) const LOCAL_SIG: u32 = 0x0403_4b50;
pub(crate) const CENTRAL_SIG: u32 = 0x0201_4b50;
pub(crate) const END_SIG: u32 = 0x0605_4b50;
pub(crate) const END64_SIG: u32 = 0x0606_4b50;
pub(crate) const LOCATOR_SIG: u32 = 0x0706_4b50;
pub(crate) const DESCRIPTOR_SIG: u32 = 0x0807_4b50;
pub(crate) const ZIP64_ID: u16 = 0x0001;
pub(crate) const TIMESTAMP_ID: u16 = 0x5455;
pub(crate) const UNICODE_PATH_ID: u16 = 0x7075;
pub(crate) const UNICODE_COMMENT_ID: u16 = 0x6375;

pub(crate) fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

pub(crate) fn u64_at(b: &[u8], at: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[at..at + 8]);
    u64::from_le_bytes(a)
}

/// The extra fields of `extra` as `(id, data)`, or `None` when they do not fit together exactly.
pub(crate) fn fields(extra: &[u8]) -> Option<Vec<(u16, &[u8])>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < extra.len() {
        if extra.len() - at < 4 {
            return None;
        }
        let id = u16_at(extra, at);
        let n = u16_at(extra, at + 2) as usize;
        let body = extra.get(at + 4..at + 4 + n)?;
        out.push((id, body));
        at += 4 + n;
    }
    Some(out)
}

/// `extra` without the fields of the given ids (fields that do not parse are kept as they are).
pub(crate) fn without(extra: &[u8], ids: &[u16]) -> Vec<u8> {
    let Some(f) = fields(extra) else { return extra.to_vec() };
    let mut out = Vec::with_capacity(extra.len());
    for (id, body) in f {
        if !ids.contains(&id) {
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&(body.len() as u16).to_le_bytes());
            out.extend_from_slice(body);
        }
    }
    out
}

/// Decodes a name or comment: UTF-8 under the flag, else a Unicode field (`id`) whose CRC matches, else code
/// page 437.
pub(crate) fn decode_text(raw: &[u8], utf8: bool, extra: &[&[u8]], id: u16) -> String {
    if utf8 {
        return String::from_utf8_lossy(raw).into_owned();
    }
    for e in extra {
        if let Some(f) = fields(e) {
            for (fid, body) in f {
                if fid == id && body.len() >= 5 && body[0] == 1 && u32_at(body, 1) == super::crc32_update(0, raw) {
                    if let Ok(s) = std::str::from_utf8(&body[5..]) {
                        return s.to_string();
                    }
                }
            }
        }
    }
    cp437::decode(raw)
}
