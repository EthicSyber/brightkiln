//! Writing archives: local headers with their sizes up front, the central directory and the end records.

use super::{
    fields, without, Entry, EntryOptions, Method, Zip64, CENTRAL_SIG, DESCRIPTOR_SIG, END64_SIG, END_SIG, LOCAL_SIG,
    LOCATOR_SIG, TIMESTAMP_ID, UNICODE_COMMENT_ID, UNICODE_PATH_ID, ZIP64_ID,
};
use crate::compress::{
    crc32_update, deflate_on, CompressError, DeflateOptions, Deflater, ErrorKind, Flush, Format, Status,
};
use crate::imaging::Runner;
use std::collections::HashSet;
use std::io::{self, Read, Seek, SeekFrom, Write};

const MAX32: u64 = 0xFFFF_FFFF;
/// "Version made by": Unix, spec 4.5.
const MADE_BY: u16 = (3 << 8) | 45;

fn err(kind: ErrorKind, msg: impl Into<String>) -> CompressError {
    CompressError::new(kind, 0, msg)
}

fn io_err(e: io::Error) -> CompressError {
    err(ErrorKind::Io, format!("writing the archive failed: {e}"))
}

/// What the central directory needs of an entry written.
#[derive(Debug)]
struct Rec {
    name: Vec<u8>,
    flags: u16,
    method: u16,
    made_by: u16,
    needed: u16,
    time: u16,
    date: u16,
    crc: u32,
    csize: u64,
    size: u64,
    internal: u16,
    external: u32,
    offset: u64,
    /// Central extra fields other than ZIP64's.
    extra: Vec<u8>,
    comment: Vec<u8>,
    zip64: bool,
}

/// An entry's data as [`ZipWriter::add`] and [`ZipWriter::add_dir`] write it.
struct Body<'a> {
    method: u16,
    dir: bool,
    crc: u32,
    size: u64,
    stored: &'a [u8],
}

/// Writes a zip archive: entries one after another, then [`ZipWriter::finish`] writes the central directory.
///
/// Each entry's local header carries its CRC-32 and sizes (no data descriptors), so whole data is compressed in
/// memory first ([`ZipWriter::add`]); [`ZipWriter::add_from`] streams instead, seeking back to fill the header in.
/// Names must be unique, at most 65 535 bytes, and are stored as UTF-8 (the UTF-8 flag set when one is not ASCII).
/// The bytes written depend only on the entries and their options.
///
/// ```
/// use brightkiln::compress::zip::{DosTime, EntryOptions, Zip64, ZipLimits, ZipReader, ZipWriter};
///
/// let mut w = ZipWriter::new(Vec::new());
/// let o = EntryOptions { time: DosTime::new(2026, 11, 26, 9, 0, 0).unwrap(), ..EntryOptions::default() };
/// w.add("ünïcode.txt", b"text", &o).unwrap();
/// w.add_dir("empty", &EntryOptions::default()).unwrap();
/// w.add("big.bin", &[0; 10], &EntryOptions { zip64: Zip64::Always, ..EntryOptions::default() }).unwrap();
/// assert!(w.add("big.bin", b"again", &EntryOptions::default()).is_err()); // names are unique
/// w.set_comment(b"made by brightkiln").unwrap();
/// let file = w.finish().unwrap();
///
/// let r = ZipReader::from_bytes(&file, &ZipLimits::default()).unwrap();
/// let names: Vec<&str> = r.entries().iter().map(|e| e.name.as_str()).collect();
/// assert_eq!(names, ["ünïcode.txt", "empty/", "big.bin"]);
/// assert_eq!(r.entries()[0].flags & (1 << 11), 1 << 11);
/// assert!(r.entries()[2].zip64 && r.is_zip64());
/// assert_eq!(r.comment(), b"made by brightkiln");
/// ```
#[derive(Debug)]
pub struct ZipWriter<W: Write> {
    w: W,
    pos: u64,
    recs: Vec<Rec>,
    names: HashSet<Vec<u8>>,
    comment: Vec<u8>,
    failed: bool,
}

impl<W: Write> ZipWriter<W> {
    /// A writer putting the archive into `w` (offsets count from where `w` is now).
    pub fn new(w: W) -> ZipWriter<W> {
        ZipWriter { w, pos: 0, recs: Vec::new(), names: HashSet::new(), comment: Vec::new(), failed: false }
    }

    /// How many entries have been added.
    pub fn len(&self) -> usize {
        self.recs.len()
    }

    /// No entries added yet.
    pub fn is_empty(&self) -> bool {
        self.recs.is_empty()
    }

    /// Bytes written so far.
    pub fn written(&self) -> u64 {
        self.pos
    }

    /// Sets the archive's comment (at most 65 535 bytes).
    pub fn set_comment(&mut self, comment: &[u8]) -> Result<(), CompressError> {
        if comment.len() > 0xFFFF {
            return Err(err(ErrorKind::Invalid, "the archive comment is longer than 65 535 bytes"));
        }
        self.comment = comment.to_vec();
        Ok(())
    }

    fn put(&mut self, b: &[u8]) -> Result<(), CompressError> {
        if let Err(e) = self.w.write_all(b) {
            self.failed = true;
            return Err(io_err(e));
        }
        self.pos += b.len() as u64;
        Ok(())
    }

    fn ready(&self, name: &[u8]) -> Result<(), CompressError> {
        if self.failed {
            return Err(err(ErrorKind::Invalid, "the writer failed earlier; the archive is incomplete"));
        }
        if name.is_empty() || name.len() > 0xFFFF {
            return Err(err(ErrorKind::Invalid, "an entry name is 1 to 65 535 bytes"));
        }
        if self.names.contains(name) {
            return Err(err(
                ErrorKind::Invalid,
                format!("the archive already holds an entry named {:?}", String::from_utf8_lossy(name)),
            ));
        }
        Ok(())
    }

    /// Adds an entry holding `data`, compressed in memory as `o` says.
    pub fn add(&mut self, name: &str, data: &[u8], o: &EntryOptions) -> Result<(), CompressError> {
        self.add_on(name, data, o, &Runner::default())
    }

    /// [`ZipWriter::add`] with a [`Runner`]'s cancel flag (its threads are not used): compressing the data stops
    /// with [`ErrorKind::Cancelled`] once the flag is set (see [`deflate_on`](crate::compress::deflate_on)), and
    /// then nothing is written: the archive is as before and the writer can go on.
    pub fn add_on(&mut self, name: &str, data: &[u8], o: &EntryOptions, runner: &Runner) -> Result<(), CompressError> {
        if runner.cancelled() {
            return Err(err(ErrorKind::Cancelled, "cancelled"));
        }
        let (method, body) = match o.method {
            Method::Stored => (0, None),
            Method::Deflated => {
                if o.level > 9 {
                    return Err(err(ErrorKind::Invalid, "the DEFLATE level is 0 to 9"));
                }
                self.ready(name.as_bytes())?;
                let d =
                    deflate_on(data, &DeflateOptions { level: o.level, ..DeflateOptions::new(Format::Raw) }, runner)?;
                (8, Some(d))
            }
            Method::Other(n) => return Err(err(ErrorKind::Unsupported, format!("cannot write method {n}"))),
        };
        let stored = body.as_deref().unwrap_or(data);
        let crc = crc32_update(0, data);
        self.entry(name, o, Body { method, dir: false, crc, size: data.len() as u64, stored })
    }

    /// Adds a directory (`/` is added to the name when it does not end with one), stored with no data.
    pub fn add_dir(&mut self, name: &str, o: &EntryOptions) -> Result<(), CompressError> {
        let name = if name.ends_with('/') { name.to_string() } else { format!("{name}/") };
        self.entry(&name, o, Body { method: 0, dir: true, crc: 0, size: 0, stored: &[] })
    }

    fn entry(&mut self, name: &str, o: &EntryOptions, b: Body<'_>) -> Result<(), CompressError> {
        let Body { method, dir, crc, size, stored } = b;
        self.ready(name.as_bytes())?;
        let (local_extra, central_extra) = extras(o)?;
        let comment = o.comment.as_bytes().to_vec();
        if comment.len() > 0xFFFF {
            return Err(err(ErrorKind::Invalid, "an entry comment is at most 65 535 bytes"));
        }
        let csize = stored.len() as u64;
        let local64 = o.zip64 == Zip64::Always || size >= MAX32 || csize >= MAX32;
        let central64 = local64 || self.pos >= MAX32;
        let flags = if name.is_ascii() && o.comment.is_ascii() { 0 } else { 1 << 11 };
        let needed = if local64 || central64 {
            45
        } else if method == 8 || dir {
            20
        } else {
            10
        };
        let external = o.external_attributes.unwrap_or(if dir { (0o40755 << 16) | 0x10 } else { 0o100644 << 16 });
        let rec = Rec {
            name: name.as_bytes().to_vec(),
            flags,
            method,
            made_by: MADE_BY,
            needed,
            time: o.time.time,
            date: o.time.date,
            crc,
            csize,
            size,
            internal: 0,
            external,
            offset: self.pos,
            extra: central_extra,
            comment,
            zip64: central64 || o.zip64 == Zip64::Always,
        };
        let head = local_header(&rec, local64.then_some((size, csize)), &local_extra, false)?;
        self.put(&head)?;
        self.put(stored)?;
        self.names.insert(rec.name.clone());
        self.recs.push(rec);
        Ok(())
    }

    /// Adds an entry copied from another archive without recompressing it: `raw` is the entry's data as stored
    /// ([`ZipReader::raw_data`](super::ZipReader::raw_data)), and everything about it is kept (method, flags,
    /// versions, times, attributes, comment, extra fields), so entries this module cannot read (other methods,
    /// encrypted) can be carried over. ZIP64 fields are written again as needed; an entry with a data descriptor
    /// loses it (the sizes go in the local header) unless it is encrypted (old zip encryption checks a byte that
    /// depends on the flag). With `name`, the entry is renamed (UTF-8, and any Unicode path field dropped).
    pub fn add_raw(&mut self, e: &Entry, raw: &[u8], name: Option<&str>) -> Result<(), CompressError> {
        if raw.len() as u64 != e.compressed_size {
            return Err(err(ErrorKind::Invalid, "the raw data's length is not the entry's compressed size"));
        }
        let mut flags = e.flags;
        let mut local = without(&e.local_extra, &[ZIP64_ID]);
        let mut central = without(&e.central_extra, &[ZIP64_ID]);
        let raw_name = match name {
            Some(n) => {
                flags = (flags & !(1 << 11)) | if n.is_ascii() { 0 } else { 1 << 11 };
                local = without(&local, &[UNICODE_PATH_ID]);
                central = without(&central, &[UNICODE_PATH_ID]);
                if flags & (1 << 11) != 0 && !e.raw_comment.is_ascii() {
                    // the comment would be read as UTF-8 under the flag: keep it readable through its field
                    central = without(&central, &[UNICODE_COMMENT_ID]);
                }
                n.as_bytes().to_vec()
            }
            None => e.raw_name.clone(),
        };
        self.ready(&raw_name)?;
        let descriptor = flags & 8 != 0 && e.is_encrypted();
        if !descriptor {
            flags &= !8;
        }
        if local.len() > 0xFFFF - 20 || central.len() > 0xFFFF - 28 {
            return Err(err(ErrorKind::Invalid, "the entry's extra fields are too long"));
        }
        let (size, csize) = (e.size, e.compressed_size);
        let local64 = e.zip64 || size >= MAX32 || csize >= MAX32;
        let central64 = local64 || self.pos >= MAX32;
        let needed = if central64 { e.version_needed.max(45) } else { e.version_needed };
        let rec = Rec {
            name: raw_name,
            flags,
            method: e.method.number(),
            made_by: e.version_made_by,
            needed,
            time: e.time.time,
            date: e.time.date,
            crc: e.crc32,
            csize,
            size,
            internal: e.internal_attributes,
            external: e.external_attributes,
            offset: self.pos,
            extra: central,
            comment: e.raw_comment.clone(),
            zip64: central64,
        };
        let head = local_header(&rec, local64.then_some((size, csize)), &local, descriptor)?;
        self.put(&head)?;
        self.put(raw)?;
        if descriptor {
            let mut d = Vec::with_capacity(24);
            d.extend_from_slice(&DESCRIPTOR_SIG.to_le_bytes());
            d.extend_from_slice(&rec.crc.to_le_bytes());
            if local64 {
                d.extend_from_slice(&csize.to_le_bytes());
                d.extend_from_slice(&size.to_le_bytes());
            } else {
                d.extend_from_slice(&(csize as u32).to_le_bytes());
                d.extend_from_slice(&(size as u32).to_le_bytes());
            }
            self.put(&d)?;
        }
        self.names.insert(rec.name.clone());
        self.recs.push(rec);
        Ok(())
    }

    /// Writes the central directory and the end records (ZIP64 ones when needed), and gives the destination back.
    pub fn finish(self) -> Result<W, CompressError> {
        self.finish_on(&Runner::default())
    }

    /// [`ZipWriter::finish`] with a [`Runner`]'s cancel flag (its threads are not used), checked every 1024
    /// entries of the central directory: once it is set, the call stops with [`ErrorKind::Cancelled`] and the
    /// archive is left unfinished.
    pub fn finish_on(mut self, runner: &Runner) -> Result<W, CompressError> {
        if self.failed {
            return Err(err(ErrorKind::Invalid, "the writer failed earlier; the archive is incomplete"));
        }
        let cd_at = self.pos;
        let mut any64 = false;
        let recs = std::mem::take(&mut self.recs);
        for (k, r) in recs.iter().enumerate() {
            if k.is_multiple_of(1024) && runner.cancelled() {
                return Err(err(ErrorKind::Cancelled, "cancelled"));
            }
            let mut z = Vec::new();
            if r.zip64 {
                z.extend_from_slice(&r.size.to_le_bytes());
                z.extend_from_slice(&r.csize.to_le_bytes());
                z.extend_from_slice(&r.offset.to_le_bytes());
                any64 = true;
            }
            let mut extra = Vec::new();
            if !z.is_empty() {
                extra.extend_from_slice(&ZIP64_ID.to_le_bytes());
                extra.extend_from_slice(&(z.len() as u16).to_le_bytes());
                extra.extend_from_slice(&z);
            }
            extra.extend_from_slice(&r.extra);
            if extra.len() > 0xFFFF {
                return Err(err(ErrorKind::Invalid, "an entry's central extra fields are too long"));
            }
            let cap = |v: u64| if r.zip64 { u32::MAX } else { v as u32 };
            let mut h = Vec::with_capacity(46 + r.name.len() + extra.len() + r.comment.len());
            h.extend_from_slice(&CENTRAL_SIG.to_le_bytes());
            for v in [r.made_by, r.needed, r.flags, r.method, r.time, r.date] {
                h.extend_from_slice(&v.to_le_bytes());
            }
            h.extend_from_slice(&r.crc.to_le_bytes());
            h.extend_from_slice(&cap(r.csize).to_le_bytes());
            h.extend_from_slice(&cap(r.size).to_le_bytes());
            for v in [r.name.len() as u16, extra.len() as u16, r.comment.len() as u16, 0, r.internal] {
                h.extend_from_slice(&v.to_le_bytes());
            }
            h.extend_from_slice(&r.external.to_le_bytes());
            h.extend_from_slice(&cap(r.offset).to_le_bytes());
            h.extend_from_slice(&r.name);
            h.extend_from_slice(&extra);
            h.extend_from_slice(&r.comment);
            self.put(&h)?;
        }
        let cd_size = self.pos - cd_at;
        let count = recs.len() as u64;
        if any64 || count >= 0xFFFF || cd_size >= MAX32 || cd_at >= MAX32 {
            let end64_at = self.pos;
            let mut e = Vec::with_capacity(76);
            e.extend_from_slice(&END64_SIG.to_le_bytes());
            e.extend_from_slice(&44u64.to_le_bytes());
            e.extend_from_slice(&MADE_BY.to_le_bytes());
            e.extend_from_slice(&45u16.to_le_bytes());
            e.extend_from_slice(&0u32.to_le_bytes());
            e.extend_from_slice(&0u32.to_le_bytes());
            for v in [count, count, cd_size, cd_at] {
                e.extend_from_slice(&v.to_le_bytes());
            }
            e.extend_from_slice(&LOCATOR_SIG.to_le_bytes());
            e.extend_from_slice(&0u32.to_le_bytes());
            e.extend_from_slice(&end64_at.to_le_bytes());
            e.extend_from_slice(&1u32.to_le_bytes());
            self.put(&e)?;
        }
        let n16 = count.min(0xFFFF) as u16;
        let mut e = Vec::with_capacity(22 + self.comment.len());
        e.extend_from_slice(&END_SIG.to_le_bytes());
        for v in [0u16, 0, n16, n16] {
            e.extend_from_slice(&v.to_le_bytes());
        }
        e.extend_from_slice(&(cd_size.min(MAX32) as u32).to_le_bytes());
        e.extend_from_slice(&(cd_at.min(MAX32) as u32).to_le_bytes());
        e.extend_from_slice(&(self.comment.len() as u16).to_le_bytes());
        let c = std::mem::take(&mut self.comment);
        e.extend_from_slice(&c);
        self.put(&e)?;
        self.w.flush().map_err(io_err)?;
        Ok(self.w)
    }
}

impl<W: Write + Seek> ZipWriter<W> {
    /// Adds an entry whose data is read from `data` to its end, compressed on the way: the local header is
    /// written first, then the data, then the writer seeks back to put the CRC-32 and sizes in the header. With
    /// [`Zip64::Auto`] the entry must stay under 4 GiB (larger fails, leaving the archive unfinished): give a
    /// larger one [`Zip64::Always`].
    pub fn add_from(&mut self, name: &str, data: &mut impl Read, o: &EntryOptions) -> Result<(), CompressError> {
        let method = match o.method {
            Method::Stored => 0,
            Method::Deflated if o.level <= 9 => 8,
            Method::Deflated => return Err(err(ErrorKind::Invalid, "the DEFLATE level is 0 to 9")),
            Method::Other(n) => return Err(err(ErrorKind::Unsupported, format!("cannot write method {n}"))),
        };
        self.ready(name.as_bytes())?;
        let (local_extra, central_extra) = extras(o)?;
        if o.comment.len() > 0xFFFF {
            return Err(err(ErrorKind::Invalid, "an entry comment is at most 65 535 bytes"));
        }
        let start = self.w.stream_position().map_err(io_err)?;
        let always = o.zip64 == Zip64::Always;
        let mut rec = Rec {
            name: name.as_bytes().to_vec(),
            flags: if name.is_ascii() && o.comment.is_ascii() { 0 } else { 1 << 11 },
            method,
            made_by: MADE_BY,
            needed: if always || self.pos >= MAX32 {
                45
            } else if method == 8 {
                20
            } else {
                10
            },
            time: o.time.time,
            date: o.time.date,
            crc: 0,
            csize: 0,
            size: 0,
            internal: 0,
            external: o.external_attributes.unwrap_or(0o100644 << 16),
            offset: self.pos,
            extra: central_extra,
            comment: o.comment.as_bytes().to_vec(),
            zip64: always || self.pos >= MAX32,
        };
        let head = local_header(&rec, always.then_some((0, 0)), &local_extra, false)?;
        self.put(&head)?;
        let (crc, size, csize) = self.stream(data, method, o.level)?;
        if !always && (size >= MAX32 || csize >= MAX32) {
            self.failed = true;
            return Err(err(ErrorKind::Limit, "the entry reached 4 GiB: add it with zip64 \"always\""));
        }
        (rec.crc, rec.size, rec.csize) = (crc, size, csize);
        let end = self.w.stream_position().map_err(io_err)?;
        let mut fix = Vec::with_capacity(12);
        fix.extend_from_slice(&crc.to_le_bytes());
        let cap = |v: u64| if always { u32::MAX } else { v as u32 };
        fix.extend_from_slice(&cap(csize).to_le_bytes());
        fix.extend_from_slice(&cap(size).to_le_bytes());
        let r = (|| {
            self.w.seek(SeekFrom::Start(start + 14))?;
            self.w.write_all(&fix)?;
            if always {
                // the ZIP64 field comes first in the extra fields: id, length, then the two sizes
                self.w.seek(SeekFrom::Start(start + 30 + rec.name.len() as u64 + 4))?;
                self.w.write_all(&size.to_le_bytes())?;
                self.w.write_all(&csize.to_le_bytes())?;
            }
            self.w.seek(SeekFrom::Start(end)).map(|_| ())
        })();
        if let Err(e) = r {
            self.failed = true;
            return Err(io_err(e));
        }
        self.names.insert(rec.name.clone());
        self.recs.push(rec);
        Ok(())
    }

    fn stream(&mut self, data: &mut impl Read, method: u16, level: u8) -> Result<(u32, u64, u64), CompressError> {
        let mut inbuf = vec![0u8; 64 << 10];
        let mut outbuf = vec![0u8; 64 << 10];
        let (mut crc, mut size, mut csize) = (0u32, 0u64, 0u64);
        let mut d = if method == 8 {
            Some(Deflater::new(&DeflateOptions { level, ..DeflateOptions::new(Format::Raw) })?)
        } else {
            None
        };
        loop {
            let n = match data.read(&mut inbuf) {
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.failed = true;
                    return Err(err(ErrorKind::Io, format!("reading the entry's data failed: {e}")));
                }
            };
            crc = crc32_update(crc, &inbuf[..n]);
            size += n as u64;
            let Some(d) = d.as_mut() else {
                if n == 0 {
                    break;
                }
                self.put(&inbuf[..n])?;
                csize += n as u64;
                continue;
            };
            let flush = if n == 0 { Flush::Finish } else { Flush::None };
            let mut at = 0;
            loop {
                let p = d.compress(&inbuf[at..n], &mut outbuf, flush)?;
                at += p.consumed;
                if p.written > 0 {
                    let w = p.written;
                    if let Err(e) = self.w.write_all(&outbuf[..w]) {
                        self.failed = true;
                        return Err(io_err(e));
                    }
                    self.pos += w as u64;
                    csize += w as u64;
                }
                if p.status == Status::Done || (p.status == Status::NeedInput && at == n) {
                    break;
                }
            }
            if n == 0 {
                break;
            }
        }
        Ok((crc, size, csize))
    }
}

/// The local and central extra fields of an entry (besides ZIP64's): the extended timestamp when asked for, then
/// the caller's.
fn extras(o: &EntryOptions) -> Result<(Vec<u8>, Vec<u8>), CompressError> {
    for e in [&o.local_extra, &o.central_extra] {
        let Some(f) = fields(e) else {
            return Err(err(ErrorKind::Invalid, "extra fields must be whole fields (id, length, data)"));
        };
        if f.iter().any(|(id, _)| *id == ZIP64_ID) {
            return Err(err(ErrorKind::Invalid, "the ZIP64 extra field is the writer's own"));
        }
        if o.modified.is_some() && f.iter().any(|(id, _)| *id == TIMESTAMP_ID) {
            return Err(err(ErrorKind::Invalid, "a timestamp field together with `modified`"));
        }
    }
    let mut local = Vec::new();
    let mut central = Vec::new();
    if let Some(t) = o.modified {
        let Ok(t) = i32::try_from(t) else {
            return Err(err(ErrorKind::Invalid, "`modified` is outside the 32-bit range of the timestamp field"));
        };
        for x in [&mut local, &mut central] {
            x.extend_from_slice(&TIMESTAMP_ID.to_le_bytes());
            x.extend_from_slice(&5u16.to_le_bytes());
            x.push(1);
            x.extend_from_slice(&t.to_le_bytes());
        }
    }
    local.extend_from_slice(&o.local_extra);
    central.extend_from_slice(&o.central_extra);
    if local.len() > 0xFFFF - 20 || central.len() > 0xFFFF - 28 {
        return Err(err(ErrorKind::Invalid, "the extra fields are too long"));
    }
    Ok((local, central))
}

/// A local header; `zip64` gives the sizes for its ZIP64 field (written first among the extra fields).
fn local_header(r: &Rec, zip64: Option<(u64, u64)>, extra: &[u8], descriptor: bool) -> Result<Vec<u8>, CompressError> {
    let mut x = Vec::new();
    if let Some((size, csize)) = zip64 {
        let (size, csize) = if descriptor { (0, 0) } else { (size, csize) };
        x.extend_from_slice(&ZIP64_ID.to_le_bytes());
        x.extend_from_slice(&16u16.to_le_bytes());
        x.extend_from_slice(&size.to_le_bytes());
        x.extend_from_slice(&csize.to_le_bytes());
    }
    x.extend_from_slice(extra);
    if x.len() > 0xFFFF {
        return Err(err(ErrorKind::Invalid, "an entry's local extra fields are too long"));
    }
    let (crc, csize, size) = if descriptor {
        (0, 0, 0)
    } else if zip64.is_some() {
        (r.crc, u32::MAX, u32::MAX)
    } else {
        (r.crc, r.csize as u32, r.size as u32)
    };
    let mut h = Vec::with_capacity(30 + r.name.len() + x.len());
    h.extend_from_slice(&LOCAL_SIG.to_le_bytes());
    for v in [r.needed, r.flags, r.method, r.time, r.date] {
        h.extend_from_slice(&v.to_le_bytes());
    }
    h.extend_from_slice(&crc.to_le_bytes());
    h.extend_from_slice(&csize.to_le_bytes());
    h.extend_from_slice(&size.to_le_bytes());
    h.extend_from_slice(&(r.name.len() as u16).to_le_bytes());
    h.extend_from_slice(&(x.len() as u16).to_le_bytes());
    h.extend_from_slice(&r.name);
    h.extend_from_slice(&x);
    Ok(h)
}
