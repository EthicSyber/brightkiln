//! `std::io` adapters.

use std::io::{self, Read, Write};

use super::{CompressError, DeflateOptions, Deflater, Flush, Format, GzipHeader, InflateOptions, Inflater, Status};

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

/// Writes compressed bytes to a writer as uncompressed ones are written to it.
///
/// [`flush`](Write::flush) makes a sync flush ([`Flush::Sync`]) and flushes the inner writer, so everything written
/// so far can be decoded. [`finish`](DeflateWriter::finish) ends the stream and gives the inner writer back; call
/// it to see errors. Dropping the adapter unfinished finishes the stream as well as it can, ignoring errors.
///
/// ```
/// use std::io::Write;
/// use brightkiln::compress::{inflate, DeflateOptions, DeflateWriter, Format};
///
/// let mut w = DeflateWriter::new(Vec::new(), &DeflateOptions::new(Format::Gzip)).unwrap();
/// for i in 0..100 {
///     writeln!(w, "line {i}").unwrap();
/// }
/// let gz = w.finish().unwrap();
/// let text = String::from_utf8(inflate(&gz, Format::Gzip).unwrap()).unwrap();
/// assert!(text.starts_with("line 0\nline 1\n") && text.ends_with("line 99\n"));
/// ```
pub struct DeflateWriter<W: Write> {
    inner: Option<W>,
    def: Deflater,
    buf: Vec<u8>,
}

impl<W: Write> DeflateWriter<W> {
    /// Wraps `inner`; fails like [`Deflater::new`] for bad options.
    pub fn new(inner: W, opts: &DeflateOptions) -> Result<DeflateWriter<W>, CompressError> {
        Ok(DeflateWriter { inner: Some(inner), def: Deflater::new(opts)?, buf: vec![0; 32 * 1024] })
    }

    /// The compressor (for its totals).
    ///
    /// ```
    /// use std::io::Write;
    /// use brightkiln::compress::{DeflateOptions, DeflateWriter, Format};
    ///
    /// let mut w = DeflateWriter::new(Vec::new(), &DeflateOptions::new(Format::Raw)).unwrap();
    /// w.write_all(b"12345").unwrap();
    /// assert_eq!(w.deflater().total_in(), 5);
    /// ```
    pub fn deflater(&self) -> &Deflater {
        &self.def
    }

    /// The inner writer.
    ///
    /// ```
    /// use brightkiln::compress::{DeflateOptions, DeflateWriter, Format};
    ///
    /// let w = DeflateWriter::new(Vec::new(), &DeflateOptions::new(Format::Zlib)).unwrap();
    /// assert!(w.get_ref().len() <= 2); // at most the zlib header so far
    /// ```
    pub fn get_ref(&self) -> &W {
        self.inner.as_ref().expect("the inner writer is there until finish")
    }

    fn run(&mut self, mut data: &[u8], flush: Flush) -> io::Result<()> {
        let inner = self.inner.as_mut().expect("the inner writer is there until finish");
        loop {
            let p = self.def.compress(data, &mut self.buf, flush).map_err(io_err)?;
            data = &data[p.consumed..];
            inner.write_all(&self.buf[..p.written])?;
            if p.status != Status::OutputFull {
                return Ok(());
            }
        }
    }

    /// Ends the stream (final block and trailer), flushes the inner writer and returns it.
    ///
    /// ```
    /// use std::io::Write;
    /// use brightkiln::compress::{inflate, DeflateOptions, DeflateWriter, Format};
    ///
    /// let mut w = DeflateWriter::new(Vec::new(), &DeflateOptions::new(Format::Zlib)).unwrap();
    /// w.write_all(b"kiln").unwrap();
    /// assert_eq!(inflate(&w.finish().unwrap(), Format::Zlib).unwrap(), b"kiln");
    /// ```
    pub fn finish(mut self) -> io::Result<W> {
        self.run(&[], Flush::Finish)?;
        let mut inner = self.inner.take().expect("the inner writer is there until finish");
        inner.flush()?;
        Ok(inner)
    }
}

impl<W: Write> Write for DeflateWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.run(data, Flush::None)?;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.run(&[], Flush::Sync)?;
        self.inner.as_mut().expect("the inner writer is there until finish").flush()
    }
}

impl<W: Write> Drop for DeflateWriter<W> {
    fn drop(&mut self) {
        if self.inner.is_some() && !self.def.is_done() {
            let _ = self.run(&[], Flush::Finish);
            if let Some(w) = self.inner.as_mut() {
                let _ = w.flush();
            }
        }
    }
}
