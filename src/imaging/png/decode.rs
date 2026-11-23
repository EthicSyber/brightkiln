//! The streaming PNG decoder.

#[path = "apng_dec.rs"]
pub(crate) mod apng;

use super::filter::unfilter;
use super::{ColorType, DecodeOptions, Decoded, PngHeader, PNG_SIGNATURE};
use crate::compress::{self, crc32_update, CompressError, Format, InflateOptions, Inflater, Status};
use crate::imaging::meta::{exif_orientation, exif_set_orientation};
use crate::imaging::{
    Background, Chromaticities, ChunkPlace, ColorSpace, Density, DensityUnit, Depth, IccProfile, ImageMeta,
    ImagingError, Mode, Orientation, PixelFormat, Raster, RawChunk, RenderingIntent, TextEntry, TextKind, Timestamp,
};

/// The seven Adam7 passes: first column, first row, column step, row step.
const ADAM7: [(u32, u32, u32, u32); 7] =
    [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];

/// Ancillary chunks that may appear only once.
const ONCE: [&[u8; 4]; 11] =
    [b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"sBIT", b"bKGD", b"tRNS", b"pHYs", b"tIME", b"eXIf", b"acTL"];

/// Checks an IHDR chunk's 13 bytes.
pub(crate) fn parse_ihdr(b: &[u8]) -> Result<PngHeader, String> {
    let w = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let h = u32::from_be_bytes([b[4], b[5], b[6], b[7]]);
    if w == 0 || h == 0 || w > 0x7FFF_FFFF || h > 0x7FFF_FFFF {
        return Err("bad image size in IHDR".into());
    }
    let ct = ColorType::from_code(b[9]).ok_or("bad colour type in IHDR")?;
    if !ct.allows_depth(b[8]) {
        return Err("bad bit depth for the colour type in IHDR".into());
    }
    if b[10] != 0 {
        return Err("unknown compression method in IHDR".into());
    }
    if b[11] != 0 {
        return Err("unknown filter method in IHDR".into());
    }
    if b[12] > 1 {
        return Err("unknown interlace method in IHDR".into());
    }
    Ok(PngHeader { width: w, height: h, color_type: ct, bit_depth: b[8], interlaced: b[12] == 1, animated: false })
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

fn name_str(n: &[u8; 4]) -> String {
    latin1(n)
}

/// Splits a keyword (1 to 79 bytes) off the front of a text-like chunk.
fn keyword(b: &[u8]) -> Result<(String, &[u8]), String> {
    let z = b.iter().position(|&c| c == 0).ok_or("keyword has no end")?;
    if z == 0 || z > 79 {
        return Err("keyword must be 1 to 79 bytes".into());
    }
    Ok((latin1(&b[..z]), &b[z + 1..]))
}

/// A problem in a chunk: soft ones are warnings unless strict, hard ones are always errors.
enum Bad {
    Soft(String),
    Hard(ImagingError),
}

impl From<String> for Bad {
    fn from(s: String) -> Bad {
        Bad::Soft(s)
    }
}

impl From<&str> for Bad {
    fn from(s: &str) -> Bad {
        Bad::Soft(s.into())
    }
}

/// How file rows become raster pixels.
struct Layout {
    ct: ColorType,
    depth: u8,
    key: Option<[u16; 3]>,
    palette: Vec<[u8; 4]>,
    expand: bool,
    out_bpp: usize,
}

impl Layout {
    /// Converts one unfiltered row of `w` pixels into raster pixels.
    fn convert(&self, raw: &[u8], w: usize, out: &mut [u8]) -> Result<(), String> {
        let d = self.depth as usize;
        let ob = self.out_bpp;
        let pal = |v: usize, out: &mut [u8]| -> Result<(), String> {
            let c = self.palette.get(v).ok_or_else(|| format!("palette index {} is past the end of the palette", v))?;
            if self.expand {
                out[..4].copy_from_slice(c);
            } else {
                out[0] = v as u8;
            }
            Ok(())
        };
        if d < 8 {
            let mask = (1u16 << d) - 1;
            let scale = (255 / mask) as u8;
            for i in 0..w {
                let bit = i * d;
                let v = (raw[bit / 8] >> (8 - d - bit % 8)) as u16 & mask;
                let o = &mut out[i * ob..(i + 1) * ob];
                if self.ct == ColorType::Indexed {
                    pal(v as usize, o)?;
                } else {
                    o[0] = v as u8 * scale;
                    if let Some(k) = self.key {
                        o[1] = if v == k[0] { 0 } else { 255 };
                    }
                }
            }
            return Ok(());
        }
        let ch = self.ct.channels();
        if d == 8 {
            match (self.ct, self.key) {
                (ColorType::Indexed, _) => {
                    for i in 0..w {
                        pal(raw[i] as usize, &mut out[i * ob..(i + 1) * ob])?;
                    }
                }
                (_, Some(k)) => {
                    for i in 0..w {
                        let s = &raw[i * ch..(i + 1) * ch];
                        let o = &mut out[i * ob..(i + 1) * ob];
                        o[..ch].copy_from_slice(s);
                        let hit = s.iter().zip(k).all(|(&a, b)| a as u16 == b);
                        o[ch] = if hit { 0 } else { 255 };
                    }
                }
                _ => out[..w * ob].copy_from_slice(&raw[..w * ob]),
            }
            return Ok(());
        }
        for i in 0..w {
            let s = &raw[i * ch * 2..(i + 1) * ch * 2];
            let o = &mut out[i * ob..(i + 1) * ob];
            let mut hit = true;
            for c in 0..ch {
                let v = be16(&s[c * 2..]);
                o[c * 2..c * 2 + 2].copy_from_slice(&v.to_ne_bytes());
                if let Some(k) = self.key {
                    hit &= v == k[c];
                }
            }
            if self.key.is_some() {
                let a: u16 = if hit { 0 } else { 65535 };
                o[ch * 2..ch * 2 + 2].copy_from_slice(&a.to_ne_bytes());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Pass {
    x0: u32,
    y0: u32,
    dx: u32,
    dy: u32,
    w: u32,
    h: u32,
}

/// The image being decoded: the raster, the decompressor and where the rows are.
struct Rows {
    raster: Raster,
    z: Inflater,
    layout: Layout,
    passes: Vec<Pass>,
    interlaced: bool,
    pass: usize,
    row: u32,
    cur: Vec<u8>,
    prev: Vec<u8>,
    filled: usize,
    pix: Vec<u8>,
    filter_bpp: usize,
    bits_pp: u64,
    done: bool,
    z_done: bool,
    skip: bool,
}

/// A decompression error: its message and its offset in the compressed stream.
type ZErr = (String, Option<u64>);

fn zerr(e: CompressError) -> ZErr {
    (format!("bad image data: {}", e.message), Some(e.offset))
}

impl Rows {
    fn row_len(&self, w: u32) -> usize {
        1 + (w as u64 * self.bits_pp).div_ceil(8) as usize
    }

    fn start_pass(&mut self) {
        let n = self.row_len(self.passes[self.pass].w);
        self.cur.clear();
        self.cur.resize(n, 0);
        self.prev.clear();
        self.prev.resize(n - 1, 0);
        self.filled = 0;
        self.row = 0;
    }

    /// Feeds compressed bytes. Returns whether data beyond the image was seen (then the rest is skipped).
    fn feed(&mut self, mut inp: &[u8]) -> Result<bool, ZErr> {
        let mut extra = false;
        while !inp.is_empty() && !self.skip {
            if self.z_done {
                extra = true;
                self.skip = true;
                break;
            }
            if self.done {
                // one input byte and one output byte at a time, so data past the image is noticed before anything
                // later in the stream is checked, however the input is cut into pieces
                let mut scratch = [0u8; 1];
                let p = self.z.decompress(&inp[..1], &mut scratch).map_err(zerr)?;
                inp = &inp[p.consumed..];
                if p.written > 0 {
                    extra = true;
                    self.skip = true;
                } else if p.status == Status::Done {
                    self.z_done = true;
                } else if p.consumed == 0 {
                    break;
                }
                continue;
            }
            let p = self.z.decompress(inp, &mut self.cur[self.filled..]).map_err(zerr)?;
            inp = &inp[p.consumed..];
            self.filled += p.written;
            if self.filled == self.cur.len() {
                self.finish_row().map_err(|m| (m, None))?;
            }
            if p.status == Status::Done {
                self.z_done = true;
            } else if p.consumed == 0 && p.written == 0 {
                break;
            }
        }
        // an error found after the bytes just used (the rows they completed were checked first) is reported now,
        // before anything later in the file, as when the data comes in smaller pieces
        if let Some(e) = self.z.error() {
            return Err(zerr(e.clone()));
        }
        Ok(extra)
    }

    fn finish_row(&mut self) -> Result<(), String> {
        let p = self.passes[self.pass];
        let ft = self.cur[0];
        if !unfilter(ft, self.filter_bpp, &mut self.cur[1..], &self.prev) {
            return Err(format!("bad filter type {} in a row of image data", ft));
        }
        let ob = self.layout.out_bpp;
        self.layout.convert(&self.cur[1..], p.w as usize, &mut self.pix[..p.w as usize * ob])?;
        let y = p.y0 + self.row * p.dy;
        if self.interlaced {
            for i in 0..p.w {
                let i = i as usize;
                self.raster.put_pixel_raw(p.x0 + i as u32 * p.dx, y, &self.pix[i * ob..(i + 1) * ob]);
            }
        } else {
            self.raster.put_row(0, y, &self.pix[..p.w as usize * ob]);
        }
        self.prev.copy_from_slice(&self.cur[1..]);
        self.filled = 0;
        self.row += 1;
        if self.row == p.h {
            self.pass += 1;
            if self.pass < self.passes.len() {
                self.start_pass();
            } else {
                self.done = true;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Sig,
    Head,
    Body,
    Idat,
    Crc,
    End,
}

/// A PNG decoder that takes the file in pieces of any size.
///
/// ```
/// use brightkiln::imaging::png::{self, DecodeOptions, EncodeOptions, PngDecoder};
/// use brightkiln::imaging::Raster;
/// use brightkiln::{Color, Surface};
///
/// let mut s = Surface::new(9, 7);
/// s.fill(Color::new(1, 2, 3, 255));
/// // written as RGBA (not reduced to a palette), so it reads back in the surface's layout
/// let o = EncodeOptions { reduce: false, ..EncodeOptions::default() };
/// let file = png::encode(&Raster::from_surface(&s).unwrap(), &o).unwrap();
///
/// let mut dec = PngDecoder::new(&DecodeOptions::default());
/// for piece in file.chunks(5) {
///     dec.feed(piece).unwrap();
/// }
/// assert!(dec.is_done());
/// assert_eq!(dec.header().unwrap().width, 9);
/// let d = dec.finish().unwrap();
/// assert_eq!(d.raster.to_bytes(), s.as_bytes());
/// ```
pub struct PngDecoder {
    opts: DecodeOptions,
    state: State,
    buf: Vec<u8>,
    pos: u64,
    chunk_start: u64,
    chunk_len: u32,
    chunk_name: [u8; 4],
    chunk_left: u32,
    crc: u32,
    failed: Option<ImagingError>,
    header: Option<PngHeader>,
    plte_seen: bool,
    idat_started: bool,
    idat_ended: bool,
    seen: Vec<[u8; 4]>,
    palette: Vec<[u8; 4]>,
    trns: Option<Vec<u8>>,
    key: Option<[u16; 3]>,
    has_srgb: bool,
    has_iccp: bool,
    exif: Option<Vec<u8>>,
    meta: ImageMeta,
    meta_bytes: u64,
    warnings: Vec<ImagingError>,
    rows: Option<Rows>,
    idat_total: u64,
    segments: Vec<(u64, u64)>,
    iend_end: u64,
    trailing: u64,
    extra_warned: bool,
    pending_body: Option<Vec<u8>>,
    /// Set for animated reads ([`PngDecoder::new_animated`]).
    anim: Option<Box<apng::Apng>>,
}

impl PngDecoder {
    /// A decoder with these options.
    pub fn new(opts: &DecodeOptions) -> PngDecoder {
        PngDecoder {
            opts: *opts,
            state: State::Sig,
            buf: Vec::new(),
            pos: 0,
            chunk_start: 0,
            chunk_len: 0,
            chunk_name: [0; 4],
            chunk_left: 0,
            crc: 0,
            failed: None,
            header: None,
            plte_seen: false,
            idat_started: false,
            idat_ended: false,
            seen: Vec::new(),
            palette: Vec::new(),
            trns: None,
            key: None,
            has_srgb: false,
            has_iccp: false,
            exif: None,
            meta: ImageMeta::default(),
            meta_bytes: 0,
            warnings: Vec::new(),
            rows: None,
            idat_total: 0,
            segments: Vec::new(),
            iend_end: 0,
            trailing: 0,
            extra_warned: false,
            pending_body: None,
            anim: None,
        }
    }

    /// The header, once the IHDR chunk has been read.
    pub fn header(&self) -> Option<&PngHeader> {
        self.header.as_ref()
    }

    /// Whether the IEND chunk has been read (anything fed after it is counted as trailing bytes).
    pub fn is_done(&self) -> bool {
        self.state == State::End
    }

    /// Takes the next piece of the file. Once an error is returned, every later call returns it again.
    pub fn feed(&mut self, data: &[u8]) -> Result<(), ImagingError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        let r = self.feed_inner(data);
        if let Err(e) = &r {
            self.failed = Some(e.clone());
        }
        r
    }

    fn feed_inner(&mut self, mut data: &[u8]) -> Result<(), ImagingError> {
        while !data.is_empty() {
            match self.state {
                State::End => {
                    self.trailing += data.len() as u64;
                    self.pos += data.len() as u64;
                    return Ok(());
                }
                State::Idat => {
                    let n = (self.chunk_left as usize).min(data.len());
                    let (piece, rest) = data.split_at(n);
                    self.crc = crc32_update(self.crc, piece);
                    self.pos += n as u64;
                    self.chunk_left -= n as u32;
                    data = rest;
                    self.idat_data(piece)?;
                    if self.chunk_left == 0 {
                        self.state = State::Crc;
                    }
                }
                _ => {
                    let need = match self.state {
                        State::Body => self.chunk_len as usize,
                        State::Crc => 4,
                        _ => 8,
                    };
                    let n = (need - self.buf.len()).min(data.len());
                    self.buf.extend_from_slice(&data[..n]);
                    data = &data[n..];
                    self.pos += n as u64;
                    if self.buf.len() == need {
                        self.step()?;
                    }
                }
            }
        }
        Ok(())
    }

    fn err(&self, msg: impl Into<String>) -> ImagingError {
        ImagingError::format(msg).at(self.chunk_start)
    }

    /// A problem outside the image: a warning, or an error when strict.
    fn soft(&mut self, msg: impl Into<String>, at: u64) -> Result<(), ImagingError> {
        let e = ImagingError::format(msg).at(at);
        if self.opts.strict {
            return Err(e);
        }
        self.warnings.push(e);
        Ok(())
    }

    fn step(&mut self) -> Result<(), ImagingError> {
        match self.state {
            State::Sig => {
                if self.buf[..] != PNG_SIGNATURE {
                    return Err(ImagingError::format("not a PNG file").at(0));
                }
                self.buf.clear();
                self.state = State::Head;
            }
            State::Head => {
                self.chunk_start = self.pos - 8;
                let len = be32(&self.buf);
                let name = [self.buf[4], self.buf[5], self.buf[6], self.buf[7]];
                self.buf.clear();
                if !name.iter().all(|c| c.is_ascii_alphabetic()) {
                    return Err(self.err("bad chunk name"));
                }
                if len > 0x7FFF_FFFF {
                    return Err(self.err(format!("chunk {} is too long", name_str(&name))));
                }
                self.chunk_len = len;
                self.chunk_name = name;
                self.crc = crc32_update(0, &name);
                self.begin_chunk()?;
            }
            State::Body => {
                self.crc = crc32_update(self.crc, &self.buf);
                self.state = State::Crc;
                let body = std::mem::take(&mut self.buf);
                self.pending_body = Some(body);
            }
            State::Crc => {
                let got = be32(&self.buf);
                self.buf.clear();
                let name = self.chunk_name;
                let body = self.pending_body.take().unwrap_or_default();
                self.state = State::Head;
                if got != self.crc {
                    let msg = format!("bad CRC in chunk {}", name_str(&name));
                    if name[0].is_ascii_uppercase() {
                        return Err(self.err(msg));
                    }
                    return self.soft(msg, self.chunk_start);
                }
                self.end_chunk(&name, body)?;
            }
            _ => {}
        }
        Ok(())
    }
}

impl PngDecoder {
    /// Order checks made as a chunk starts, before its data.
    fn begin_chunk(&mut self) -> Result<(), ImagingError> {
        let name = self.chunk_name;
        let len = self.chunk_len;
        if self.header.is_none() && &name != b"IHDR" {
            return Err(self.err("the first chunk is not IHDR"));
        }
        if &name == b"IDAT" {
            if self.idat_ended {
                return Err(self.err("IDAT chunks are not consecutive"));
            }
            if !self.idat_started {
                self.start_image()?;
            }
            self.segments.push((self.idat_total, self.pos));
            self.idat_total += len as u64;
            self.chunk_left = len;
            self.state = if len == 0 { State::Crc } else { State::Idat };
            return Ok(());
        }
        if self.idat_started {
            self.idat_ended = true;
        }
        if len > self.opts.limits.max_chunk {
            return Err(ImagingError::limit(format!("chunk {} is larger than the limits allow", name_str(&name)))
                .at(self.chunk_start));
        }
        self.pending_body = Some(Vec::new());
        self.state = if len == 0 { State::Crc } else { State::Body };
        Ok(())
    }

    /// Sets up the raster and the decompressor at the first IDAT chunk.
    fn start_image(&mut self) -> Result<(), ImagingError> {
        let h = self.header.expect("IHDR is first");
        if h.color_type == ColorType::Indexed && !self.plte_seen {
            return Err(self.err("palette image has no PLTE chunk"));
        }
        self.idat_started = true;
        let rows = self.make_rows(h.width, h.height)?;
        self.rows = Some(rows);
        Ok(())
    }

    /// The row decoder for a `w` x `h` image in the file's format (the image, or an animation frame).
    fn make_rows(&self, w: u32, hgt: u32) -> Result<Rows, ImagingError> {
        let h = PngHeader { width: w, height: hgt, ..self.header.expect("IHDR is first") };
        let mut palette = self.palette.clone();
        if let Some(t) = &self.trns {
            for (c, &a) in palette.iter_mut().zip(t) {
                c[3] = a;
            }
        }
        let expand = self.opts.expand_palette && h.color_type == ColorType::Indexed;
        let key = self.key;
        let mode = match h.color_type {
            ColorType::Grey if key.is_some() => Mode::GreyAlpha,
            ColorType::Grey => Mode::Grey,
            ColorType::Rgb if key.is_some() => Mode::Rgba,
            ColorType::Rgb => Mode::Rgb,
            ColorType::Indexed if expand => Mode::Rgba,
            ColorType::Indexed => Mode::Indexed,
            ColorType::GreyAlpha => Mode::GreyAlpha,
            ColorType::Rgba => Mode::Rgba,
        };
        let depth = if h.bit_depth == 16 { Depth::U16 } else { Depth::U8 };
        let linear = self.meta.gamma == Some(100_000) && !self.has_srgb && !self.has_iccp;
        let space = if linear && mode != Mode::Indexed { ColorSpace::Linear } else { ColorSpace::Srgb };
        let fmt = PixelFormat::new(mode, depth).with_space(space);
        let mut raster = Raster::new(h.width, h.height, fmt).map_err(|e| e.at(self.chunk_start))?;
        if mode == Mode::Indexed {
            raster.set_palette(palette.clone()).map_err(|e| e.at(self.chunk_start))?;
        }
        let passes: Vec<Pass> = if h.interlaced {
            ADAM7
                .iter()
                .map(|&(x0, y0, dx, dy)| Pass {
                    x0,
                    y0,
                    dx,
                    dy,
                    w: if x0 >= h.width { 0 } else { (h.width - x0).div_ceil(dx) },
                    h: if y0 >= h.height { 0 } else { (h.height - y0).div_ceil(dy) },
                })
                .filter(|p| p.w > 0 && p.h > 0)
                .collect()
        } else {
            vec![Pass { x0: 0, y0: 0, dx: 1, dy: 1, w: h.width, h: h.height }]
        };
        let bits_pp = h.color_type.channels() as u64 * h.bit_depth as u64;
        let out_bpp = fmt.bytes_per_pixel();
        let pix =
            crate::imaging::raster::alloc_zeroed(h.width as usize * out_bpp).map_err(|e| e.at(self.chunk_start))?;
        let zopts = InflateOptions { limits: compress::Limits::none(), ..InflateOptions::new(Format::Zlib) };
        let mut rows = Rows {
            raster,
            z: Inflater::new(&zopts),
            layout: Layout { ct: h.color_type, depth: h.bit_depth, key, palette, expand, out_bpp },
            passes,
            interlaced: h.interlaced,
            pass: 0,
            row: 0,
            cur: Vec::new(),
            prev: Vec::new(),
            filled: 0,
            pix,
            filter_bpp: (bits_pp as usize / 8).max(1),
            bits_pp,
            done: false,
            z_done: false,
            skip: false,
        };
        rows.start_pass();
        Ok(rows)
    }

    fn idat_data(&mut self, piece: &[u8]) -> Result<(), ImagingError> {
        let rows = self.rows.as_mut().expect("rows exist inside IDAT");
        match rows.feed(piece) {
            Ok(false) => Ok(()),
            Ok(true) => {
                if self.extra_warned {
                    return Ok(());
                }
                self.extra_warned = true;
                self.soft("too much image data in chunk IDAT", self.chunk_start)
            }
            Err((msg, off)) => {
                let at = match off {
                    Some(o) => {
                        let (s, f) = self.segments.iter().rev().find(|s| s.0 <= o).copied().unwrap_or((0, 0));
                        f + (o - s)
                    }
                    None => self.chunk_start,
                };
                Err(ImagingError::format(msg).at(at))
            }
        }
    }

    /// Handles a complete chunk whose CRC was right.
    fn end_chunk(&mut self, name: &[u8; 4], body: Vec<u8>) -> Result<(), ImagingError> {
        match name {
            b"IHDR" => {
                if self.header.is_some() {
                    return Err(self.err("more than one IHDR chunk"));
                }
                if body.len() != 13 {
                    return Err(self.err("IHDR chunk has the wrong length"));
                }
                let h = parse_ihdr(&body).map_err(|m| self.err(m))?;
                self.opts.limits.check(h.width as u64, h.height as u64).map_err(|e| e.at(self.chunk_start))?;
                self.header = Some(h);
            }
            b"PLTE" => self.plte(&body)?,
            b"IDAT" => {}
            b"IEND" => {
                if !self.idat_started {
                    return Err(self.err("the file has no image data (IDAT)"));
                }
                self.state = State::End;
                self.iend_end = self.pos;
                if !body.is_empty() {
                    self.soft("IEND chunk is not empty", self.chunk_start)?;
                }
            }
            _ if name[0].is_ascii_uppercase() => {
                return Err(self.err(format!("unknown critical chunk '{}'", name_str(name))));
            }
            _ => {
                if let Err(b) = self.ancillary(name, body) {
                    match b {
                        Bad::Hard(e) => return Err(e),
                        Bad::Soft(m) => self.soft(m, self.chunk_start)?,
                    }
                }
            }
        }
        Ok(())
    }

    fn plte(&mut self, body: &[u8]) -> Result<(), ImagingError> {
        let h = self.header.expect("IHDR is first");
        if self.plte_seen {
            return Err(self.err("more than one PLTE chunk"));
        }
        if self.idat_started {
            return Err(self.err("PLTE comes after the image data"));
        }
        if body.is_empty() || !body.len().is_multiple_of(3) || body.len() > 768 {
            return Err(self.err("PLTE chunk has a bad length"));
        }
        self.plte_seen = true;
        match h.color_type {
            ColorType::Grey | ColorType::GreyAlpha => {
                return self.soft("PLTE is not allowed for grey images", self.chunk_start);
            }
            ColorType::Indexed => {
                if body.len() / 3 > 1 << h.bit_depth {
                    return Err(self.err("palette has more entries than the bit depth allows"));
                }
                self.palette = body.chunks_exact(3).map(|c| [c[0], c[1], c[2], 255]).collect();
            }
            _ => {} // a suggested palette for true colour: not needed
        }
        Ok(())
    }

    /// Counts kept metadata against the limit.
    fn budget(&mut self, n: usize) -> Result<(), Bad> {
        self.meta_bytes += n as u64;
        if self.meta_bytes > self.opts.limits.max_metadata {
            return Err(Bad::Hard(
                ImagingError::limit("metadata is larger than the limits allow").at(self.chunk_start),
            ));
        }
        Ok(())
    }

    fn zinflate(&self, data: &[u8]) -> Result<Vec<u8>, Bad> {
        let room = self.opts.limits.max_metadata.saturating_sub(self.meta_bytes);
        let opts = InflateOptions {
            limits: compress::Limits { max_output: room, ..compress::Limits::default() },
            ..InflateOptions::new(Format::Zlib)
        };
        compress::inflate_with(data, &opts).map_err(|e| {
            if e.kind == compress::ErrorKind::Limit {
                Bad::Hard(ImagingError::limit("metadata is larger than the limits allow").at(self.chunk_start))
            } else {
                Bad::Soft(format!("bad compressed data in chunk {}: {}", name_str(&self.chunk_name), e.message))
            }
        })
    }

    fn ancillary(&mut self, name: &[u8; 4], body: Vec<u8>) -> Result<(), Bad> {
        let h = self.header.expect("IHDR is first");
        let n = name_str(name);
        if ONCE.contains(&name) {
            if self.seen.contains(name) {
                return Err(format!("more than one {} chunk", n).into());
            }
            self.seen.push(*name);
        }
        let before_plte = !self.plte_seen && !self.idat_started;
        let placed = match name {
            b"gAMA" | b"cHRM" | b"iCCP" | b"sRGB" | b"sBIT" => before_plte,
            b"bKGD" | b"tRNS" => !self.idat_started && (h.color_type != ColorType::Indexed || self.plte_seen),
            b"pHYs" | b"acTL" => !self.idat_started,
            _ => true,
        };
        if !placed {
            return Err(format!("chunk {} is in the wrong place", n).into());
        }
        let len_is = |want: usize| -> Result<(), Bad> {
            if body.len() == want {
                Ok(())
            } else {
                Err(format!("chunk {} has the wrong length", n).into())
            }
        };
        let keep = self.opts.keep_metadata;
        let scale = |v: u16| -> Result<u16, Bad> {
            if h.bit_depth < 8 {
                let mask = (1u16 << h.bit_depth) - 1;
                if v > mask {
                    return Err(format!("chunk {} has a value too large for the bit depth", n).into());
                }
                Ok(v * (255 / mask))
            } else if h.bit_depth == 8 && v > 255 {
                Err(format!("chunk {} has a value too large for the bit depth", n).into())
            } else {
                Ok(v)
            }
        };
        match name {
            b"gAMA" => {
                len_is(4)?;
                let g = be32(&body);
                if g == 0 {
                    return Err("gAMA is zero".into());
                }
                self.meta.gamma = Some(g);
            }
            b"cHRM" => {
                len_is(32)?;
                let v: Vec<u32> = body.chunks_exact(4).map(be32).collect();
                self.meta.chromaticities = Some(Chromaticities {
                    white: [v[0], v[1]],
                    red: [v[2], v[3]],
                    green: [v[4], v[5]],
                    blue: [v[6], v[7]],
                });
            }
            b"sRGB" => {
                len_is(1)?;
                let intent = match body[0] {
                    0 => RenderingIntent::Perceptual,
                    1 => RenderingIntent::RelativeColorimetric,
                    2 => RenderingIntent::Saturation,
                    3 => RenderingIntent::AbsoluteColorimetric,
                    _ => return Err("sRGB has an unknown rendering intent".into()),
                };
                self.has_srgb = true;
                self.meta.srgb_intent = Some(intent);
            }
            b"iCCP" => {
                let (pname, rest) = keyword(&body)?;
                if rest.first() != Some(&0) {
                    return Err("iCCP has an unknown compression method".into());
                }
                self.has_iccp = true;
                if keep {
                    let data = self.zinflate(&rest[1..])?;
                    self.budget(data.len() + pname.len())?;
                    self.meta.icc = Some(IccProfile { name: pname, data });
                }
            }
            b"tEXt" => {
                let (key, rest) = keyword(&body)?;
                if keep {
                    self.budget(body.len())?;
                    let mut t = TextEntry::new(key, latin1(rest));
                    t.kind = TextKind::Latin1;
                    self.meta.text.push(t);
                }
            }
            b"zTXt" => {
                let (key, rest) = keyword(&body)?;
                if rest.first() != Some(&0) {
                    return Err("zTXt has an unknown compression method".into());
                }
                if keep {
                    let v = self.zinflate(&rest[1..])?;
                    self.budget(key.len() + v.len())?;
                    let mut t = TextEntry::new(key, latin1(&v));
                    t.kind = TextKind::Latin1;
                    t.compressed = true;
                    self.meta.text.push(t);
                }
            }
            b"iTXt" => {
                let (key, rest) = keyword(&body)?;
                if rest.len() < 2 || rest[0] > 1 || rest[1] != 0 {
                    return Err("iTXt has a bad compression flag or method".into());
                }
                let compressed = rest[0] == 1;
                let rest = &rest[2..];
                let z1 = rest.iter().position(|&c| c == 0).ok_or("iTXt language has no end")?;
                let lang = &rest[..z1];
                let rest = &rest[z1 + 1..];
                let z2 = rest.iter().position(|&c| c == 0).ok_or("iTXt translated key has no end")?;
                if keep {
                    let utf = |b: &[u8]| String::from_utf8(b.to_vec()).map_err(|_| Bad::from("iTXt is not UTF-8"));
                    let tkey = utf(&rest[..z2])?;
                    let raw = &rest[z2 + 1..];
                    let v = if compressed { self.zinflate(raw)? } else { raw.to_vec() };
                    let value = utf(&v)?;
                    self.budget(key.len() + lang.len() + tkey.len() + value.len())?;
                    self.meta.text.push(TextEntry {
                        key,
                        value,
                        language: latin1(lang),
                        translated_key: tkey,
                        kind: TextKind::Utf8,
                        compressed,
                    });
                }
            }
            b"pHYs" => {
                len_is(9)?;
                let unit = match body[8] {
                    0 => DensityUnit::Unknown,
                    1 => DensityUnit::Meter,
                    _ => return Err("pHYs has an unknown unit".into()),
                };
                self.meta.density = Some(Density { x: be32(&body), y: be32(&body[4..]), unit });
            }
            b"tIME" => {
                len_is(7)?;
                let t = Timestamp {
                    year: be16(&body),
                    month: body[2],
                    day: body[3],
                    hour: body[4],
                    minute: body[5],
                    second: body[6],
                };
                let ok = (1..=12).contains(&t.month)
                    && (1..=31).contains(&t.day)
                    && t.hour <= 23
                    && t.minute <= 59
                    && t.second <= 60;
                if !ok {
                    return Err("tIME has a date or time out of range".into());
                }
                self.meta.modified = Some(t);
            }
            b"sBIT" => {
                let max = if h.color_type == ColorType::Indexed { 8 } else { h.bit_depth };
                len_is(match h.color_type {
                    ColorType::Grey => 1,
                    ColorType::GreyAlpha => 2,
                    ColorType::Rgba => 4,
                    _ => 3,
                })?;
                if body.iter().any(|&b| b == 0 || b > max) {
                    return Err("sBIT has a value out of range".into());
                }
                self.meta.significant_bits = Some(match h.color_type {
                    ColorType::Grey => [body[0], body[0], body[0], 0],
                    ColorType::GreyAlpha => [body[0], body[0], body[0], body[1]],
                    ColorType::Rgba => [body[0], body[1], body[2], body[3]],
                    _ => [body[0], body[1], body[2], 0],
                });
            }
            b"bKGD" => {
                let bg = match h.color_type {
                    ColorType::Indexed => {
                        len_is(1)?;
                        if body[0] as usize >= self.palette.len() {
                            return Err("bKGD index is past the end of the palette".into());
                        }
                        Background::Index(body[0])
                    }
                    ColorType::Grey | ColorType::GreyAlpha => {
                        len_is(2)?;
                        Background::Grey(scale(be16(&body))?)
                    }
                    _ => {
                        len_is(6)?;
                        Background::Rgb([scale(be16(&body))?, scale(be16(&body[2..]))?, scale(be16(&body[4..]))?])
                    }
                };
                self.meta.background = Some(bg);
            }
            b"tRNS" => match h.color_type {
                ColorType::Indexed => {
                    if body.len() > self.palette.len() {
                        return Err("tRNS has more entries than the palette".into());
                    }
                    self.trns = Some(body);
                }
                ColorType::Grey => {
                    len_is(2)?;
                    self.key = Some([be16(&body), 0, 0]);
                }
                ColorType::Rgb => {
                    len_is(6)?;
                    self.key = Some([be16(&body), be16(&body[2..]), be16(&body[4..])]);
                }
                _ => return Err("tRNS is not allowed for images with alpha".into()),
            },
            b"eXIf" => {
                self.budget(body.len())?;
                self.exif = Some(body);
            }
            b"acTL" if self.anim.is_some() => self.apng_actl(&body)?,
            b"acTL" => {
                if let Some(hd) = self.header.as_mut() {
                    hd.animated = true;
                }
                self.warnings
                    .push(ImagingError::format("animated PNG: only the default image was read").at(self.chunk_start));
            }
            b"fcTL" | b"fdAT" => self.apng_chunk(name, body)?,
            _ => {
                if keep {
                    self.budget(body.len())?;
                    let place = if self.idat_started {
                        ChunkPlace::AfterIdat
                    } else if self.plte_seen {
                        ChunkPlace::BeforeIdat
                    } else {
                        ChunkPlace::BeforePlte
                    };
                    self.meta.png_chunks.push(RawChunk { name: *name, data: body, place });
                }
            }
        }
        Ok(())
    }

    /// Ends the file: checks that it was complete and returns the image.
    pub fn finish(self) -> Result<Decoded, ImagingError> {
        Ok(self.finish_animated()?.0)
    }

    /// Ends the file as [`PngDecoder::finish`] does, and also gives what an animated read gathered.
    pub(crate) fn finish_animated(mut self) -> Result<(Decoded, Option<Box<apng::Apng>>), ImagingError> {
        if let Some(e) = self.failed.take() {
            return Err(e);
        }
        if let Err(b) = self.end_frame() {
            match b {
                Bad::Hard(e) => return Err(e),
                Bad::Soft(m) => self.soft(m, self.pos)?,
            }
        }
        let anim = self.anim.take();
        let end = self.pos;
        let header = match self.header {
            Some(h) => h,
            None if self.state == State::Sig => return Err(ImagingError::format("not a PNG file").at(0)),
            None => return Err(ImagingError::format("file ends before the IHDR chunk").at(end)),
        };
        let truncated = match self.state {
            State::End => None,
            State::Head if self.buf.is_empty() => Some("file ends without an IEND chunk".to_string()),
            State::Head => Some("file ends inside a chunk header".to_string()),
            _ => Some(format!("file ends inside chunk {}", name_str(&self.chunk_name))),
        };
        let rows = match self.rows.take() {
            Some(r) => r,
            None => return Err(ImagingError::format("the file has no image data (IDAT)").at(end)),
        };
        if !rows.done {
            let msg = truncated.clone().unwrap_or_else(|| "image data ends early".to_string());
            if !self.opts.allow_partial {
                return Err(ImagingError::format(msg).at(end));
            }
            self.warnings.push(ImagingError::format(format!("{}; the missing rows are zero", msg)).at(end));
        } else {
            if let Some(m) = truncated {
                self.soft(m, end)?;
            }
            if !rows.z_done && !rows.z.is_done() && !rows.skip {
                self.soft("the image data stream does not end properly", end)?;
            }
        }
        if self.trailing > 0 {
            self.soft("data after the IEND chunk", self.iend_end)?;
        }
        let mut raster = rows.raster;
        let mut meta = std::mem::take(&mut self.meta);
        if let Some(mut exif) = self.exif.take() {
            if let Some((o, at, big)) = exif_orientation(&exif) {
                if self.opts.apply_orientation && o != Orientation::Normal {
                    raster = raster.orient(o)?;
                    exif_set_orientation(&mut exif, at, big, Orientation::Normal);
                } else {
                    meta.orientation = o;
                }
            }
            if self.opts.keep_metadata {
                meta.exif = Some(exif);
            }
        }
        Ok((Decoded { raster, meta, header, warnings: self.warnings, trailing_bytes: self.trailing }, anim))
    }
}
