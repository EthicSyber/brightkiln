//! Where a stream's bytes come from: a file read piece by piece, or bytes already in memory. The decoders that stream
//! read through a [`Window`]: the part of the file they are working on, read in as they need it and let go of once
//! they are past it, so memory use does not grow with the length of the file.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// Something that can be read at any position.
pub(crate) trait Source: Send {
    /// The length in bytes.
    fn len(&self) -> u64;
    /// Reads from `pos` into `buf`; returns how many bytes were read (fewer only at the end, or after an error).
    fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> Result<usize, String>;
}

/// A file on disk. Its length is taken when it is opened.
#[derive(Debug)]
pub(crate) struct FileSource {
    file: File,
    len: u64,
    path: String,
    /// Where the file's own position is, so reading on from there needs no seek.
    at: u64,
}

impl FileSource {
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<FileSource, String> {
        let p = path.as_ref();
        let path = p.display().to_string();
        let file = match File::open(p) {
            Ok(f) => f,
            // Windows does not open a folder, and says only "Access is denied"
            Err(_) if p.is_dir() => return Err(format!("{path} is not a file")),
            Err(e) => return Err(format!("could not open {path}: {e}")),
        };
        let meta = file.metadata().map_err(|e| format!("could not read {path}: {e}"))?;
        if !meta.is_file() {
            return Err(format!("{path} is not a file"));
        }
        Ok(FileSource { file, len: meta.len(), path, at: 0 })
    }
}

impl Source for FileSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> Result<usize, String> {
        if pos >= self.len || buf.is_empty() {
            return Ok(0);
        }
        if self.at != pos {
            self.file.seek(SeekFrom::Start(pos)).map_err(|e| format!("could not read {}: {e}", self.path))?;
            self.at = pos;
        }
        let want = ((self.len - pos).min(buf.len() as u64)) as usize;
        let mut got = 0;
        while got < want {
            match self.file.read(&mut buf[got..want]) {
                Ok(0) => break, // the file got shorter while it was being read
                Ok(n) => got += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.at = u64::MAX;
                    return Err(format!("could not read {}: {e}", self.path));
                }
            }
        }
        self.at = pos + got as u64;
        Ok(got)
    }
}

/// Bytes in memory.
pub(crate) struct MemSource(pub Vec<u8>);

impl Source for MemSource {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> Result<usize, String> {
        if pos >= self.0.len() as u64 {
            return Ok(0);
        }
        let from = &self.0[pos as usize..];
        let n = from.len().min(buf.len());
        buf[..n].copy_from_slice(&from[..n]);
        Ok(n)
    }
}

/// A slice of bytes (used by the whole-file decoders, which share the streaming code).
pub(crate) struct SliceSource<'a>(pub &'a [u8]);

impl Source for SliceSource<'_> {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> Result<usize, String> {
        if pos >= self.0.len() as u64 {
            return Ok(0);
        }
        let from = &self.0[pos as usize..];
        let n = from.len().min(buf.len());
        buf[..n].copy_from_slice(&from[..n]);
        Ok(n)
    }
}

/// The part of a source a decoder is working on: bytes `start .. start + (buf.len() - head)`, kept in
/// `buf[head..]`.
pub(crate) struct Window<S: Source> {
    pub src: S,
    start: u64,
    head: usize,
    buf: Vec<u8>,
}

/// Bytes read from a file at a time (at least).
const READ_CHUNK: usize = 64 * 1024;

impl<S: Source> Window<S> {
    pub fn new(src: S) -> Self {
        Window { src, start: 0, head: 0, buf: Vec::new() }
    }

    pub fn len(&self) -> u64 {
        self.src.len()
    }

    fn held(&self) -> u64 {
        (self.buf.len() - self.head) as u64
    }

    /// Up to `n` bytes from `pos` (fewer only at the end of the source). Bytes before `pos` are let go of.
    pub fn get(&mut self, pos: u64, n: usize) -> Result<&[u8], String> {
        let end = pos.saturating_add(n as u64).min(self.src.len());
        if pos < self.start || pos > self.start + self.held() {
            self.start = pos;
            self.head = 0;
            self.buf.clear();
        } else {
            self.head += (pos - self.start) as usize;
            self.start = pos;
            if self.head > READ_CHUNK && self.head * 2 > self.buf.len() {
                self.buf.drain(..self.head);
                self.head = 0;
            }
        }
        let have_end = self.start + self.held();
        if end > have_end {
            let want = (end - have_end) as usize;
            let read = want.max(READ_CHUNK).min((self.src.len() - have_end) as usize);
            let old = self.buf.len();
            self.buf.resize(old + read, 0);
            let got = self.src.read_at(have_end, &mut self.buf[old..]);
            let got = match got {
                Ok(g) => g,
                Err(e) => {
                    self.buf.truncate(old);
                    return Err(e);
                }
            };
            self.buf.truncate(old + got);
        }
        let avail = ((self.start + self.held()).min(end).saturating_sub(pos)) as usize;
        Ok(&self.buf[self.head..self.head + avail])
    }

    /// Exactly `n` bytes from `pos`, or None if the source ends first.
    pub fn exact(&mut self, pos: u64, n: usize) -> Result<Option<Vec<u8>>, String> {
        let b = self.get(pos, n)?;
        Ok(if b.len() == n { Some(b.to_vec()) } else { None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_gives_what_is_asked_for_and_stops_at_the_end() {
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let mut w = Window::new(MemSource(data.clone()));
        assert_eq!(w.get(10, 5).unwrap(), &data[10..15]);
        assert_eq!(w.get(100_000, 70_000).unwrap(), &data[100_000..170_000]);
        assert_eq!(w.get(199_990, 100).unwrap(), &data[199_990..]);
        assert_eq!(w.get(5, 3).unwrap(), &data[5..8], "going back reads again");
        assert!(w.get(300_000, 4).unwrap().is_empty());
        assert_eq!(w.exact(199_999, 2).unwrap(), None);
    }

    #[test]
    fn a_file_reads_the_same_as_memory() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/tone.flac");
        let data = std::fs::read(path).unwrap();
        let mut f = Window::new(FileSource::open(path).unwrap());
        for (pos, n) in [(0u64, 100usize), (4000, 3000), (50, 10), (data.len() as u64 - 7, 100)] {
            let p = pos as usize;
            assert_eq!(f.get(pos, n).unwrap(), &data[p..(p + n).min(data.len())]);
        }
        assert!(FileSource::open("/no/such/file").unwrap_err().contains("/no/such/file"));
        assert!(FileSource::open(env!("CARGO_MANIFEST_DIR")).unwrap_err().contains("not a file"));
    }
}
