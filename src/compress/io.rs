//! `std::io` adapters.

use std::io::{self, Read};

use super::{CompressError, Format, GzipHeader, InflateOptions, Inflater, Status};

fn io_err(e: CompressError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}

/// Reads decompressed bytes from a reader of compressed ones.
///
/// Errors in the data come back as [`io::ErrorKind::InvalidData`] wrapping the [`CompressError`] (reach it with
/// `get_ref` and `downcast_ref`). Compressed bytes after the end of the stream may be read ahead into the
/// adapter's buffer and are then not left in the inner reader.
///
/// ```
/// use std::io::Read;
/// use brightkiln::compress::{Format, InflateOptions, InflateReader};
///
/// let z: &[u8] = &[0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x06, 0x2c, 0x02, 0x15];
/// let mut r = InflateReader::new(z, &InflateOptions::new(Format::Zlib));
/// let mut s = String::new();
/// r.read_to_string(&mut s).unwrap();
/// assert_eq!(s, "hello");
/// ```
pub struct InflateReader<R: Read> {
    inner: R,
    inf: Inflater,
    buf: Vec<u8>,
    at: usize,
    end: usize,
    eof: bool,
    multi: bool,
}

impl<R: Read> InflateReader<R> {
    /// Wraps `inner`.
    pub fn new(inner: R, opts: &InflateOptions) -> InflateReader<R> {
        let multi = opts.all_members && matches!(opts.format, Format::Gzip | Format::Auto);
        InflateReader { inner, inf: Inflater::new(opts), buf: vec![0; 1 << 16], at: 0, end: 0, eof: false, multi }
    }

    /// The first gzip member's header, once it has been read.
    pub fn header(&self) -> Option<&GzipHeader> {
        self.inf.header()
    }

    /// The decoder, for its totals.
    pub fn inflater(&self) -> &Inflater {
        &self.inf
    }

    /// The inner reader back.
    pub fn into_inner(self) -> R {
        self.inner
    }

    fn refill(&mut self) -> io::Result<()> {
        if self.at == self.end && !self.eof {
            self.at = 0;
            self.end = loop {
                match self.inner.read(&mut self.buf) {
                    Ok(n) => break n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            };
            self.eof = self.end == 0;
        }
        Ok(())
    }
}

impl<R: Read> Read for InflateReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        loop {
            self.refill()?;
            let p = self.inf.decompress(&self.buf[self.at..self.end], out).map_err(io_err)?;
            self.at += p.consumed;
            if p.written > 0 {
                return Ok(p.written);
            }
            match p.status {
                Status::Done => {
                    // a gzip stream may hold more members: look for more input before calling it the end
                    if !self.multi || self.eof || self.inf.fmt_is_raw_or_zlib() {
                        return Ok(0);
                    }
                    if self.at == self.end {
                        self.refill()?;
                        if self.eof {
                            return Ok(0);
                        }
                    }
                }
                Status::NeedInput => {
                    if self.eof {
                        self.inf.finish().map_err(io_err)?;
                        return Ok(0);
                    }
                }
                Status::OutputFull => {}
            }
        }
    }
}
