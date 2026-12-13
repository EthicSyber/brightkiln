//! Reading archives: the end records, the central directory, the local headers and the entries' data.

use super::{
    decode_text, fields, u16_at, u32_at, u64_at, DosTime, Entry, Method, ZipLimits, CENTRAL_SIG, DESCRIPTOR_SIG,
    END64_SIG, END_SIG, LOCAL_SIG, LOCATOR_SIG, TIMESTAMP_ID, UNICODE_COMMENT_ID, UNICODE_PATH_ID, ZIP64_ID,
};
use crate::compress::{crc32_update, CompressError, ErrorKind, Format, InflateOptions, Inflater, Limits, Status};
use crate::imaging::Runner;
use std::fs::File;
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;

/// The longest end record: 22 bytes and a 65 535-byte comment.
const END_MAX: u64 = 22 + 65_535;
/// Compressed bytes read at a time.
const CHUNK: usize = 64 << 10;

fn err(kind: ErrorKind, at: u64, msg: impl Into<String>) -> CompressError {
    CompressError::new(kind, at, msg)
}

fn cancelled(at: u64) -> CompressError {
    err(ErrorKind::Cancelled, at, "cancelled")
}

fn io_err(e: io::Error, at: u64) -> CompressError {
    if e.kind() == io::ErrorKind::UnexpectedEof {
        err(ErrorKind::Truncated, at, "the archive ends early")
    } else {
        err(ErrorKind::Io, at, format!("reading the archive failed: {e}"))
    }
}

/// Reads `n` bytes at `at`.
fn read_at<R: Read + Seek>(src: &mut R, at: u64, n: u64) -> Result<Vec<u8>, CompressError> {
    let mut b = Vec::new();
    let n = usize::try_from(n).map_err(|_| err(ErrorKind::Limit, at, "a part of the archive is too large"))?;
    b.try_reserve_exact(n).map_err(|_| err(ErrorKind::Limit, at, "out of memory reading the archive"))?;
    b.resize(n, 0);
    src.seek(SeekFrom::Start(at)).map_err(|e| io_err(e, at))?;
    src.read_exact(&mut b).map_err(|e| io_err(e, at))?;
    Ok(b)
}

/// A zip archive open for reading: its entries listed from the central directory, their data read on demand.
///
/// Opening reads the end records, the whole central directory and every local header (to check that no two
/// entries share bytes); data is read only by [`ZipReader::read`], [`ZipReader::reader`] and
/// [`ZipReader::raw_data`]. A problem in one entry's local header (a name or method that differs from the
/// central directory's, a header cut off) is given when that entry's data is read; the others stay readable.
///
/// ```
/// use brightkiln::compress::zip::{EntryOptions, ZipLimits, ZipReader, ZipWriter};
/// use std::io::Read;
///
/// let mut w = ZipWriter::new(Vec::new());
/// w.add("a.txt", &[b'a'; 1000], &EntryOptions::default()).unwrap();
/// let file = w.finish().unwrap();
/// let mut r = ZipReader::from_bytes(&file, &ZipLimits::default()).unwrap();
/// let e = &r.entries()[0];
/// assert_eq!((e.size, e.crc32), (1000, brightkiln::compress::crc32_update(0, &[b'a'; 1000])));
/// assert!(e.compressed_size < 20);
/// // a piece at a time
/// let mut part = [0u8; 300];
/// let mut s = r.reader(0).unwrap();
/// s.read_exact(&mut part).unwrap();
/// assert_eq!(part, [b'a'; 300]);
/// ```
#[derive(Debug)]
pub struct ZipReader<R> {
    src: R,
    len: u64,
    entries: Vec<Entry>,
    comment: Vec<u8>,
    limits: ZipLimits,
    given: u64,
    zip64: bool,
    shift: u64,
}

impl<'a> ZipReader<Cursor<&'a [u8]>> {
    /// Opens an archive in memory.
    pub fn from_bytes(bytes: &'a [u8], limits: &ZipLimits) -> Result<ZipReader<Cursor<&'a [u8]>>, CompressError> {
        ZipReader::new(Cursor::new(bytes), limits)
    }
}

impl ZipReader<BufReader<File>> {
    /// Opens the archive at `path`.
    pub fn open(path: impl AsRef<Path>, limits: &ZipLimits) -> Result<ZipReader<BufReader<File>>, CompressError> {
        let f = File::open(path.as_ref())
            .map_err(|e| err(ErrorKind::Io, 0, format!("cannot open {}: {e}", path.as_ref().display())))?;
        ZipReader::new(BufReader::new(f), limits)
    }

    /// [`ZipReader::open`] with a [`Runner`]'s cancel flag (its threads are not used): listing the entries stops
    /// with [`ErrorKind::Cancelled`] once the flag is set.
    pub fn open_on(
        path: impl AsRef<Path>,
        limits: &ZipLimits,
        runner: &Runner,
    ) -> Result<ZipReader<BufReader<File>>, CompressError> {
        if runner.cancelled() {
            return Err(cancelled(0));
        }
        let f = File::open(path.as_ref())
            .map_err(|e| err(ErrorKind::Io, 0, format!("cannot open {}: {e}", path.as_ref().display())))?;
        ZipReader::new_on(BufReader::new(f), limits, runner)
    }
}

impl<R: Read + Seek> ZipReader<R> {
    /// Opens an archive from any seekable source (the archive is everything up to the source's end; bytes before
    /// it, as in a self-extracting program, are allowed).
    pub fn new(src: R, limits: &ZipLimits) -> Result<ZipReader<R>, CompressError> {
        ZipReader::new_on(src, limits, &Runner::default())
    }

    /// [`ZipReader::new`] with a [`Runner`]'s cancel flag (its threads are not used), checked every 1024 entries
    /// of the central directory: once it is set, the call stops with [`ErrorKind::Cancelled`].
    pub fn new_on(mut src: R, limits: &ZipLimits, runner: &Runner) -> Result<ZipReader<R>, CompressError> {
        if runner.cancelled() {
            return Err(cancelled(0));
        }
        let len = src.seek(SeekFrom::End(0)).map_err(|e| io_err(e, 0))?;
        if len < 22 {
            return Err(err(ErrorKind::Format, 0, "not a zip archive: too short for an end record"));
        }
        let tail_at = len - len.min(END_MAX);
        let tail = read_at(&mut src, tail_at, len - tail_at)?;
        let Some(i) = (0..=tail.len() - 22)
            .rev()
            .find(|&i| u32_at(&tail, i) == END_SIG && i + 22 + u16_at(&tail, i + 20) as usize <= tail.len())
        else {
            return Err(err(ErrorKind::Format, 0, "not a zip archive: no end of central directory record"));
        };
        let end_at = tail_at + i as u64;
        let e = &tail[i..];
        let comment = e[22..22 + u16_at(e, 20) as usize].to_vec();
        let (mut disk, mut cd_disk) = (u16_at(e, 4) as u32, u16_at(e, 6) as u32);
        let (mut on_disk, mut count) = (u16_at(e, 8) as u64, u16_at(e, 10) as u64);
        let (mut cd_size, mut cd_off) = (u32_at(e, 12) as u64, u32_at(e, 16) as u64);
        // ZIP64: a locator just before the end record, and the ZIP64 end record before that.
        let mut cd_end = end_at;
        let mut zip64 = false;
        if end_at >= 20 + 56 {
            let loc = read_at(&mut src, end_at - 20, 20)?;
            if u32_at(&loc, 0) == LOCATOR_SIG {
                if u32_at(&loc, 16) > 1 {
                    return Err(err(ErrorKind::Unsupported, end_at - 20, "archives split over several disks"));
                }
                let recorded = u64_at(&loc, 8);
                let mut at = end_at - 20 - 56;
                let mut r = read_at(&mut src, at, 56)?;
                if u32_at(&r, 0) != END64_SIG && recorded < end_at - 20 {
                    at = recorded;
                    r = read_at(&mut src, at, 56)?;
                }
                if u32_at(&r, 0) != END64_SIG {
                    return Err(err(ErrorKind::Format, end_at - 20, "the ZIP64 end record is missing"));
                }
                zip64 = true;
                cd_end = at;
                (disk, cd_disk) = (u32_at(&r, 16), u32_at(&r, 20));
                (on_disk, count) = (u64_at(&r, 24), u64_at(&r, 32));
                (cd_size, cd_off) = (u64_at(&r, 40), u64_at(&r, 48));
            }
        }
        if disk != 0 || cd_disk != 0 || on_disk != count {
            return Err(err(ErrorKind::Unsupported, end_at, "archives split over several disks"));
        }
        if count > limits.max_entries {
            return Err(err(
                ErrorKind::Limit,
                end_at,
                format!("the archive lists {count} entries; the limit is {}", limits.max_entries),
            ));
        }
        let Some(cd_at) = cd_end.checked_sub(cd_size) else {
            return Err(err(ErrorKind::Format, end_at, "the central directory is larger than the archive"));
        };
        let Some(shift) = cd_at.checked_sub(cd_off) else {
            return Err(err(ErrorKind::Format, end_at, "the central directory's offset is past where it ends"));
        };
        let cd = read_at(&mut src, cd_at, cd_size)?;
        let mut entries = Vec::new();
        let mut p = 0usize;
        for k in 0..count {
            let at = cd_at + p as u64;
            if k.is_multiple_of(1024) && runner.cancelled() {
                return Err(cancelled(at));
            }
            if cd.len() - p < 46 {
                return Err(err(ErrorKind::Truncated, at, format!("the central directory ends before entry {k}")));
            }
            let h = &cd[p..];
            if u32_at(h, 0) != CENTRAL_SIG {
                return Err(err(ErrorKind::Format, at, format!("entry {k}: not a central directory header")));
            }
            let (n, m, c) = (u16_at(h, 28) as usize, u16_at(h, 30) as usize, u16_at(h, 32) as usize);
            if h.len() < 46 + n + m + c {
                return Err(err(ErrorKind::Truncated, at, format!("entry {k}: the central directory ends inside it")));
            }
            let raw_name = h[46..46 + n].to_vec();
            let extra = h[46 + n..46 + n + m].to_vec();
            let raw_comment = h[46 + n + m..46 + n + m + c].to_vec();
            let flags = u16_at(h, 8);
            let (mut size, mut csize, mut off) = (u32_at(h, 24) as u64, u32_at(h, 20) as u64, u32_at(h, 42) as u64);
            let mut edisk = u16_at(h, 34) as u32;
            let mut used64 = false;
            if size == 0xFFFF_FFFF || csize == 0xFFFF_FFFF || off == 0xFFFF_FFFF || edisk == 0xFFFF {
                let body = fields(&extra).and_then(|f| f.into_iter().find(|(id, _)| *id == ZIP64_ID).map(|(_, b)| b));
                let Some(body) = body else {
                    return Err(err(ErrorKind::Format, at, format!("entry {k}: its ZIP64 field is missing")));
                };
                let mut q = 0;
                let mut take = |w: usize| -> Result<u64, CompressError> {
                    let v = match w {
                        8 if body.len() >= q + 8 => u64_at(body, q),
                        4 if body.len() >= q + 4 => u32_at(body, q) as u64,
                        _ => return Err(err(ErrorKind::Format, at, format!("entry {k}: its ZIP64 field is short"))),
                    };
                    q += w;
                    Ok(v)
                };
                if size == 0xFFFF_FFFF {
                    size = take(8)?;
                }
                if csize == 0xFFFF_FFFF {
                    csize = take(8)?;
                }
                if off == 0xFFFF_FFFF {
                    off = take(8)?;
                }
                if edisk == 0xFFFF {
                    edisk = take(4)? as u32;
                }
                used64 = true;
            }
            if edisk != 0 {
                return Err(err(ErrorKind::Unsupported, at, "archives split over several disks"));
            }
            let Some(offset) = off.checked_add(shift) else {
                return Err(err(ErrorKind::Format, at, format!("entry {k}: its offset is out of range")));
            };
            let utf8 = flags & (1 << 11) != 0;
            let name = decode_text(&raw_name, utf8, &[&extra], UNICODE_PATH_ID);
            let comment = decode_text(&raw_comment, utf8, &[&extra], UNICODE_COMMENT_ID);
            entries.push(Entry {
                name,
                raw_name,
                method: Method::from_number(u16_at(h, 10)),
                flags,
                version_made_by: u16_at(h, 4),
                version_needed: u16_at(h, 6),
                time: DosTime { time: u16_at(h, 12), date: u16_at(h, 14) },
                modified: mtime(&extra),
                crc32: u32_at(h, 16),
                compressed_size: csize,
                size,
                internal_attributes: u16_at(h, 36),
                external_attributes: u32_at(h, 38),
                local_extra: Vec::new(),
                central_extra: extra,
                comment,
                raw_comment,
                offset,
                zip64: used64,
                data_start: 0,
                problem: None,
            });
            p += 46 + n + m + c;
        }
        let mut z = ZipReader { src, len, entries, comment, limits: *limits, given: 0, zip64, shift };
        z.local_headers(cd_at)?;
        Ok(z)
    }

    /// Reads every local header, then checks that no two entries (header and data) share bytes and none reaches
    /// into the central directory.
    fn local_headers(&mut self, cd_at: u64) -> Result<(), CompressError> {
        let mut spans = Vec::with_capacity(self.entries.len());
        for k in 0..self.entries.len() {
            let at = self.entries[k].offset;
            let end = match self.local(k) {
                Ok(end) => end,
                Err(e) => {
                    self.entries[k].problem = Some(e);
                    at.saturating_add(30)
                }
            };
            spans.push((at, end, k));
        }
        spans.sort_unstable();
        for w in spans.windows(2) {
            if w[0].1 > w[1].0 {
                return Err(err(
                    ErrorKind::Format,
                    w[1].0,
                    format!("entries {} and {} overlap (they share bytes)", w[0].2, w[1].2),
                ));
            }
        }
        if let Some(&(_, end, k)) = spans.last() {
            if end > cd_at {
                return Err(err(ErrorKind::Format, cd_at, format!("entry {k} overlaps the central directory")));
            }
        }
        Ok(())
    }

    /// Reads entry `k`'s local header; gives where its data ends.
    fn local(&mut self, k: usize) -> Result<u64, CompressError> {
        let at = self.entries[k].offset;
        if at.saturating_add(30) > self.len {
            return Err(err(
                ErrorKind::Truncated,
                at,
                format!("entry {k}: its local header is past the archive's end"),
            ));
        }
        let h = read_at(&mut self.src, at, 30)?;
        if u32_at(&h, 0) != LOCAL_SIG {
            return Err(err(ErrorKind::Format, at, format!("entry {k}: no local header where it should start")));
        }
        let (n, m) = (u16_at(&h, 26) as u64, u16_at(&h, 28) as u64);
        if at + 30 + n + m > self.len {
            return Err(err(ErrorKind::Truncated, at, format!("entry {k}: its local header is cut off")));
        }
        let rest = read_at(&mut self.src, at + 30, n + m)?;
        let e = &mut self.entries[k];
        e.local_extra = rest[n as usize..].to_vec();
        if let Some(t) = mtime(&e.local_extra) {
            e.modified = Some(t);
        }
        e.data_start = at + 30 + n + m;
        let end = e.data_start.saturating_add(e.compressed_size);
        if rest[..n as usize] != e.raw_name[..] {
            return Err(err(ErrorKind::Format, at, format!("entry {k}: the local header's name differs")));
        }
        if u16_at(&h, 8) != e.method.number() || (u16_at(&h, 6) ^ e.flags) & 1 != 0 {
            return Err(err(ErrorKind::Format, at, format!("entry {k}: the local header's method or flags differ")));
        }
        if end > self.len {
            return Err(err(ErrorKind::Truncated, e.data_start, format!("entry {k}: its data is cut off")));
        }
        Ok(end)
    }

    /// The entries, in the central directory's order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// How many entries there are.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// No entries at all.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The index of the entry named `name` (decoded name; the last one when several share it, as other tools
    /// do).
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.entries.iter().rposition(|e| e.name == name)
    }

    /// The archive's comment, raw.
    pub fn comment(&self) -> &[u8] {
        &self.comment
    }

    /// Whether the archive has ZIP64 end records.
    pub fn is_zip64(&self) -> bool {
        self.zip64
    }

    /// How many bytes come before the archive (0 unless something, such as a self-extracting program, was put
    /// in front of it).
    pub fn prefix_len(&self) -> u64 {
        self.shift
    }

    /// The source back.
    pub fn into_inner(self) -> R {
        self.src
    }

    fn entry_checked(&self, i: usize) -> Result<&Entry, CompressError> {
        let Some(e) = self.entries.get(i) else {
            return Err(err(ErrorKind::Invalid, 0, format!("no entry {i} (there are {})", self.entries.len())));
        };
        if let Some(p) = &e.problem {
            return Err(p.clone());
        }
        Ok(e)
    }

    fn take(&mut self, n: u64, at: u64) -> Result<(), CompressError> {
        self.given = self.given.saturating_add(n);
        if self.given > self.limits.max_total {
            return Err(err(ErrorKind::Limit, at, "the archive gives more bytes than the limits allow"));
        }
        Ok(())
    }

    /// Entry `i`'s data, inflated and checked (its size and CRC-32, and a data descriptor's CRC when there is
    /// one).
    pub fn read(&mut self, i: usize) -> Result<Vec<u8>, CompressError> {
        self.read_on(i, &Runner::default())
    }

    /// [`ZipReader::read`] with a [`Runner`]'s cancel flag (its threads are not used): with a flag, the entry is
    /// inflated in steps of at most 256 KiB, and once the flag is set the call stops with
    /// [`ErrorKind::Cancelled`]. The data is the same as [`ZipReader::read`]'s.
    ///
    /// ```
    /// use brightkiln::compress::zip::{EntryOptions, ZipLimits, ZipReader, ZipWriter};
    /// use brightkiln::compress::ErrorKind;
    /// use brightkiln::Runner;
    /// use std::sync::{atomic::{AtomicBool, Ordering}, Arc};
    ///
    /// let mut w = ZipWriter::new(Vec::new());
    /// w.add("a.txt", &[b'a'; 300_000], &EntryOptions::default()).unwrap();
    /// let zip = w.finish().unwrap();
    /// let mut r = ZipReader::from_bytes(&zip, &ZipLimits::default()).unwrap();
    /// let stop = Arc::new(AtomicBool::new(false));
    /// let run = Runner::new(1).with_cancel(stop.clone());
    /// assert_eq!(r.read_on(0, &run).unwrap(), [b'a'; 300_000]);
    /// stop.store(true, Ordering::Relaxed);
    /// assert_eq!(r.read_on(0, &run).unwrap_err().kind, ErrorKind::Cancelled);
    /// ```
    pub fn read_on(&mut self, i: usize, runner: &Runner) -> Result<Vec<u8>, CompressError> {
        if runner.cancelled() {
            return Err(cancelled(0));
        }
        let step = if runner.has_cancel() { 256 << 10 } else { usize::MAX };
        let mut r = self.reader(i)?;
        let size = usize::try_from(r.size).map_err(|_| err(ErrorKind::Limit, 0, "the entry is too large"))?;
        // grow as the data comes (a recorded size is only a claim), doubling from 64 KiB
        let mut out: Vec<u8> = Vec::new();
        loop {
            let len = out.len();
            if runner.cancelled() {
                return Err(cancelled(r.pos));
            }
            let room = (size - len).max(1).min(len.max(64 << 10)).min(step);
            out.try_reserve_exact(room).map_err(|_| err(ErrorKind::Limit, 0, "out of memory for the entry"))?;
            out.resize(len + room, 0);
            let n = r.fill(&mut out[len..])?;
            out.truncate(len + n);
            if n == 0 {
                return Ok(out);
            }
        }
    }

    /// The data of the last entry named `name` (see [`ZipReader::index_of`] and [`ZipReader::read`]).
    pub fn read_name(&mut self, name: &str) -> Result<Vec<u8>, CompressError> {
        match self.index_of(name) {
            Some(i) => self.read(i),
            None => Err(err(ErrorKind::Invalid, 0, format!("no entry named {name:?}"))),
        }
    }

    /// Entry `i`'s data as stored (compressed, perhaps encrypted), for copying with
    /// [`ZipWriter::add_raw`](super::ZipWriter::add_raw). Not checked: its CRC is of the data once read.
    pub fn raw_data(&mut self, i: usize) -> Result<Vec<u8>, CompressError> {
        let e = self.entry_checked(i)?;
        let (at, n) = (e.data_start, e.compressed_size);
        if n > self.limits.max_entry_size {
            return Err(err(ErrorKind::Limit, at, "the entry is larger than the limits allow"));
        }
        self.take(n, at)?;
        read_at(&mut self.src, at, n)
    }

    /// A reader of entry `i`'s data, inflating a piece at a time; its size and CRC-32 are checked when it reaches
    /// the end (a [`Read`] error then holds the [`CompressError`]).
    pub fn reader(&mut self, i: usize) -> Result<EntryReader<'_, R>, CompressError> {
        let e = self.entry_checked(i)?;
        let at = e.data_start;
        if e.is_encrypted() {
            return Err(err(ErrorKind::Unsupported, at, format!("entry {i} is encrypted")));
        }
        let inf = match e.method {
            Method::Stored => {
                if e.compressed_size != e.size {
                    return Err(err(ErrorKind::Format, at, format!("entry {i}: stored, but its two sizes differ")));
                }
                None
            }
            Method::Deflated => {
                let limits = Limits { max_output: e.size, ..Limits::default() };
                Some(Inflater::new(&InflateOptions { limits, ..InflateOptions::new(Format::Raw) }))
            }
            Method::Other(n) => return Err(err(ErrorKind::Unsupported, at, format!("unsupported method {n}"))),
        };
        if e.size > self.limits.max_entry_size {
            return Err(err(ErrorKind::Limit, at, "the entry is larger than the limits allow"));
        }
        if self.given.saturating_add(e.size) > self.limits.max_total {
            return Err(err(ErrorKind::Limit, at, "the archive gives more bytes than the limits allow"));
        }
        let (left, size) = (e.compressed_size, e.size);
        Ok(EntryReader {
            zr: self,
            index: i,
            pos: at,
            left,
            inf,
            inbuf: Vec::new(),
            in_at: 0,
            out: 0,
            size,
            crc: 0,
            done: false,
            failed: None,
        })
    }
}

/// The modification time of an extended timestamp field.
fn mtime(extra: &[u8]) -> Option<i64> {
    let f = fields(extra)?;
    let (_, b) = f.into_iter().find(|(id, _)| *id == TIMESTAMP_ID)?;
    (b.len() >= 5 && b[0] & 1 != 0).then(|| u32_at(b, 1) as i32 as i64)
}

/// The data of one entry, read a piece at a time (made by [`ZipReader::reader`]).
pub struct EntryReader<'a, R> {
    zr: &'a mut ZipReader<R>,
    index: usize,
    pos: u64,
    left: u64,
    inf: Option<Inflater>,
    inbuf: Vec<u8>,
    in_at: usize,
    out: u64,
    size: u64,
    crc: u32,
    done: bool,
    failed: Option<CompressError>,
}

impl<R: Read + Seek> EntryReader<'_, R> {
    /// The entry's size once read.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Fills `buf` with the next bytes; 0 at the end (after the checks).
    pub fn fill(&mut self, buf: &mut [u8]) -> Result<usize, CompressError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        let r = self.step(buf);
        if let Err(e) = &r {
            self.failed = Some(e.clone());
        }
        r
    }

    fn step(&mut self, buf: &mut [u8]) -> Result<usize, CompressError> {
        if self.inf.is_none() {
            let n = (buf.len() as u64).min(self.left) as usize;
            if n == 0 {
                self.finish()?;
                return Ok(0);
            }
            let src = &mut self.zr.src;
            src.seek(SeekFrom::Start(self.pos)).map_err(|e| io_err(e, self.pos))?;
            src.read_exact(&mut buf[..n]).map_err(|e| io_err(e, self.pos))?;
            self.pos += n as u64;
            self.left -= n as u64;
            return self.got(&buf[..n]);
        }
        loop {
            if self.in_at == self.inbuf.len() && self.left > 0 {
                let n = self.left.min(CHUNK as u64);
                self.inbuf = read_at(&mut self.zr.src, self.pos, n)?;
                self.in_at = 0;
                self.pos += n;
                self.left -= n;
            }
            let at = self.pos - (self.inbuf.len() - self.in_at) as u64;
            let index = self.index;
            let Some(inf) = self.inf.as_mut() else { return Ok(0) };
            let p = inf.decompress(&self.inbuf[self.in_at..], buf).map_err(|mut e| {
                e.offset = at;
                if e.kind == ErrorKind::Limit {
                    e.kind = ErrorKind::Format;
                    e.message = format!("entry {index}: more data than its recorded size");
                }
                e
            })?;
            self.in_at += p.consumed;
            if p.status == Status::Done {
                self.done = true;
            } else if p.status == Status::NeedInput && self.left == 0 && self.in_at == self.inbuf.len() {
                return Err(err(
                    ErrorKind::Truncated,
                    self.pos,
                    format!("entry {}: its DEFLATE data ends early", self.index),
                ));
            }
            if p.written > 0 {
                let w = p.written;
                let r = self.got_more(&buf[..w])?;
                if self.done {
                    self.finish()?;
                }
                return Ok(r);
            }
            if self.done {
                self.finish()?;
                return Ok(0);
            }
        }
    }

    fn got(&mut self, b: &[u8]) -> Result<usize, CompressError> {
        let n = self.got_more(b)?;
        if self.left == 0 {
            self.finish()?;
        }
        Ok(n)
    }

    fn got_more(&mut self, b: &[u8]) -> Result<usize, CompressError> {
        self.crc = crc32_update(self.crc, b);
        self.out += b.len() as u64;
        self.zr.take(b.len() as u64, self.pos)?;
        Ok(b.len())
    }

    /// The checks at the end: size, CRC, data descriptor.
    fn finish(&mut self) -> Result<(), CompressError> {
        self.done = true;
        let k = self.index;
        let e = &self.zr.entries[k];
        let end = e.data_start + e.compressed_size;
        if self.out != self.size {
            return Err(err(ErrorKind::Format, end, format!("entry {k}: shorter than its recorded size")));
        }
        if self.crc != e.crc32 {
            return Err(err(ErrorKind::Checksum, end, format!("entry {k}: its CRC-32 does not match its data")));
        }
        if e.flags & 8 != 0 {
            let n = self.zr.len.saturating_sub(end).min(24);
            let crc = e.crc32;
            let d = read_at(&mut self.zr.src, end, n)?;
            let skip = if d.len() >= 4 && u32_at(&d, 0) == DESCRIPTOR_SIG { 4 } else { 0 };
            if d.len() < skip + 12 {
                return Err(err(ErrorKind::Truncated, end, format!("entry {k}: its data descriptor is cut off")));
            }
            if u32_at(&d, skip) != crc {
                return Err(err(ErrorKind::Checksum, end, format!("entry {k}: its data descriptor's CRC-32 differs")));
            }
        }
        Ok(())
    }
}

impl<R: Read + Seek> Read for EntryReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.fill(buf).map_err(|e| {
            let kind = if e.kind == ErrorKind::Io { io::ErrorKind::Other } else { io::ErrorKind::InvalidData };
            io::Error::new(kind, e)
        })
    }
}
