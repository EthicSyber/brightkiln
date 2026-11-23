//! The PNM family: PBM (`P1`, `P4`), PGM (`P2`, `P5`), PPM (`P3`, `P6`), PAM (`P7`) and the float PFM (`Pf`, `PF`).
//!
//! Decoding reads every variant, plain (text) and raw (binary), with any maximum value: samples are scaled to 8
//! bits when the maximum is 255 or less and to 16 bits otherwise. PFM files load as linear 32-bit float rasters.
//! [`encode`] writes PGM, PPM or PAM (binary); [`encode_pfm`] writes PFM.
//!
//! ```
//! use brightkiln::imaging::{pnm, Limits, PixelFormat, Raster};
//!
//! let mut img = Raster::new(4, 3, PixelFormat::RGBA16).unwrap();
//! img.fill([0.25, 0.5, 0.75, 0.5]);
//! let bytes = pnm::encode(&img).unwrap(); // PAM, RGB_ALPHA, 16 bits
//! assert!(bytes.starts_with(b"P7\n"));
//! assert_eq!(pnm::decode(&bytes, &Limits::default()).unwrap(), img);
//! ```

use super::{ColorSpace, ConvertOptions, Depth, ImagingError, Limits, Mode, PixelFormat, Raster};

struct Cursor<'a> {
    b: &'a [u8],
    i: usize,
}

impl Cursor<'_> {
    /// Skips whitespace and `#` comments.
    fn skip_space(&mut self) {
        while self.i < self.b.len() {
            match self.b[self.i] {
                b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c => self.i += 1,
                b'#' => {
                    while self.i < self.b.len() && self.b[self.i] != b'\n' && self.b[self.i] != b'\r' {
                        self.i += 1;
                    }
                }
                _ => break,
            }
        }
    }

    fn token(&mut self) -> Result<&[u8], ImagingError> {
        self.skip_space();
        let start = self.i;
        while self.i < self.b.len() && !self.b[self.i].is_ascii_whitespace() && self.b[self.i] != b'#' {
            self.i += 1;
        }
        if start == self.i {
            return Err(ImagingError::format("PNM header ends early"));
        }
        Ok(&self.b[start..self.i])
    }

    fn number(&mut self) -> Result<u64, ImagingError> {
        let t = self.token()?;
        if t.len() > 12 || !t.iter().all(|c| c.is_ascii_digit()) {
            return Err(ImagingError::format("PNM header has a bad number"));
        }
        Ok(t.iter().fold(0u64, |a, &c| a * 10 + (c - b'0') as u64))
    }

    /// Steps over the single whitespace byte that ends a binary header.
    fn end_header(&mut self) -> Result<(), ImagingError> {
        match self.b.get(self.i) {
            Some(c) if c.is_ascii_whitespace() => {
                self.i += 1;
                Ok(())
            }
            _ => Err(ImagingError::format("PNM header ends early")),
        }
    }
}

/// The size, channels and bytes per sample of a PNM or PFM file, from its header alone.
/// An image with no pixels (a width or height of 0) is an error, as in the other formats.
fn no_pixels(w: u64, h: u64) -> Result<(), ImagingError> {
    if w == 0 || h == 0 {
        return Err(ImagingError::format("PNM image has no pixels"));
    }
    Ok(())
}

pub(crate) fn header(bytes: &[u8]) -> Result<(u64, u64, usize, usize), ImagingError> {
    if bytes.len() < 2 || bytes[0] != b'P' {
        return Err(ImagingError::format("not a PNM file"));
    }
    let kind = bytes[1];
    let mut c = Cursor { b: bytes, i: 2 };
    let size = |maxval: u64| if maxval > 255 { 2 } else { 1 };
    match kind {
        b'1'..=b'6' => {
            let w = c.number()?;
            let h = c.number()?;
            let bitmap = kind == b'1' || kind == b'4';
            let maxval = if bitmap { 1 } else { c.number()? };
            let channels = if matches!(kind, b'3' | b'6') { 3 } else { 1 };
            no_pixels(w, h)?;
            Ok((w, h, channels, size(maxval)))
        }
        b'7' => {
            let (mut w, mut h, mut depth, mut maxval) = (None, None, None, None);
            loop {
                match c.token()? {
                    b"ENDHDR" => break,
                    b"WIDTH" => w = Some(c.number()?),
                    b"HEIGHT" => h = Some(c.number()?),
                    b"DEPTH" => depth = Some(c.number()?),
                    b"MAXVAL" => maxval = Some(c.number()?),
                    b"TUPLTYPE" => {
                        while c.i < c.b.len() && c.b[c.i] != b'\n' {
                            c.i += 1;
                        }
                    }
                    _ => return Err(ImagingError::format("PAM header has an unknown field")),
                }
            }
            let (Some(w), Some(h), Some(depth), Some(maxval)) = (w, h, depth, maxval) else {
                return Err(ImagingError::format("PAM header misses WIDTH, HEIGHT, DEPTH or MAXVAL"));
            };
            if !(1..=4).contains(&depth) {
                return Err(ImagingError::format("unsupported PAM depth"));
            }
            no_pixels(w, h)?;
            Ok((w, h, depth as usize, size(maxval)))
        }
        b'f' | b'F' => {
            let w = c.number()?;
            let h = c.number()?;
            no_pixels(w, h)?;
            Ok((w, h, if kind == b'F' { 3 } else { 1 }, 4))
        }
        _ => Err(ImagingError::format("not a PNM file")),
    }
}

/// Reads a PNM or PFM file.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Raster, ImagingError> {
    if bytes.len() < 2 || bytes[0] != b'P' {
        return Err(ImagingError::format("not a PNM file"));
    }
    let kind = bytes[1];
    let mut c = Cursor { b: bytes, i: 2 };
    match kind {
        b'1'..=b'6' => {
            let w = c.number()?;
            let h = c.number()?;
            let bitmap = kind == b'1' || kind == b'4';
            let maxval = if bitmap { 1 } else { c.number()? };
            let channels = match kind {
                b'1' | b'4' | b'2' | b'5' => 1,
                _ => 3,
            };
            let plain = kind <= b'3';
            decode_samples(&mut c, w, h, channels, maxval, plain, bitmap, limits)
        }
        b'7' => {
            let (mut w, mut h, mut depth, mut maxval) = (None, None, None, None);
            loop {
                let key = c.token()?;
                match key {
                    b"ENDHDR" => break,
                    b"WIDTH" => w = Some(c.number()?),
                    b"HEIGHT" => h = Some(c.number()?),
                    b"DEPTH" => depth = Some(c.number()?),
                    b"MAXVAL" => maxval = Some(c.number()?),
                    b"TUPLTYPE" => {
                        // informational only: the channel count decides the mode
                        while c.i < c.b.len() && c.b[c.i] != b'\n' {
                            c.i += 1;
                        }
                    }
                    _ => return Err(ImagingError::format("PAM header has an unknown field")),
                }
            }
            let (Some(w), Some(h), Some(depth), Some(maxval)) = (w, h, depth, maxval) else {
                return Err(ImagingError::format("PAM header misses WIDTH, HEIGHT, DEPTH or MAXVAL"));
            };
            if !(1..=4).contains(&depth) {
                return Err(ImagingError::format("unsupported PAM depth"));
            }
            decode_samples(&mut c, w, h, depth as usize, maxval, false, false, limits)
        }
        b'f' | b'F' => decode_pfm(&mut c, kind == b'F', limits),
        _ => Err(ImagingError::format("not a PNM file")),
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_samples(
    c: &mut Cursor<'_>,
    w: u64,
    h: u64,
    channels: usize,
    maxval: u64,
    plain: bool,
    bitmap: bool,
    limits: &Limits,
) -> Result<Raster, ImagingError> {
    if !(1..=65535).contains(&maxval) {
        return Err(ImagingError::format("PNM maximum value must be 1 to 65535"));
    }
    no_pixels(w, h)?;
    limits.check(w, h)?;
    let n = w * h * channels as u64;
    let wide = maxval > 255;
    let mode = match channels {
        1 => Mode::Grey,
        2 => Mode::GreyAlpha,
        3 => Mode::Rgb,
        _ => Mode::Rgba,
    };
    let depth = if wide { Depth::U16 } else { Depth::U8 };
    let fmt = PixelFormat::new(mode, depth);
    let target = if wide { 65535u64 } else { 255 };
    let scale = |v: u64| -> Result<u64, ImagingError> {
        if v > maxval {
            return Err(ImagingError::format("PNM sample is larger than the maximum value"));
        }
        Ok(if maxval == target { v } else { (v * target * 2 + maxval) / (2 * maxval) })
    };
    // every sample takes at least one byte (binary bitmaps: one bit), so the file bounds the allocation
    if !plain {
        c.end_header()?;
    }
    let rest = (c.b.len() - c.i) as u64;
    let need_min = if bitmap && !plain { h * w.div_ceil(8) } else { n };
    if rest < need_min {
        return Err(ImagingError::format("PNM file is cut short"));
    }
    let mut data = super::raster::alloc_zeroed((n * depth.bytes() as u64) as usize)?;
    let put = |data: &mut [u8], i: usize, v: u64| {
        if wide {
            data[2 * i..2 * i + 2].copy_from_slice(&(v as u16).to_ne_bytes());
        } else {
            data[i] = v as u8;
        }
    };
    if bitmap {
        // 1 is black in PBM
        let row = w.div_ceil(8) as usize;
        for y in 0..h as usize {
            for x in 0..w as usize {
                let bit = if plain {
                    c.skip_space();
                    match c.b.get(c.i) {
                        Some(b'0') => 0,
                        Some(b'1') => 1,
                        _ => return Err(ImagingError::format("PBM file has a bad pixel")),
                    }
                } else {
                    (c.b[c.i + y * row + x / 8] >> (7 - x % 8)) & 1
                };
                if plain {
                    c.i += 1;
                }
                data[y * w as usize + x] = if bit == 1 { 0 } else { 255 };
            }
        }
    } else if plain {
        for i in 0..n as usize {
            let v = c.number()?;
            put(&mut data, i, scale(v)?);
        }
    } else {
        let bps = if wide { 2 } else { 1 };
        if rest < n * bps {
            return Err(ImagingError::format("PNM file is cut short"));
        }
        let src = &c.b[c.i..];
        for i in 0..n as usize {
            let v = if wide { u16::from_be_bytes([src[2 * i], src[2 * i + 1]]) as u64 } else { src[i] as u64 };
            put(&mut data, i, scale(v)?);
        }
    }
    Raster::from_bytes(w as u32, h as u32, fmt, &data)
}

fn decode_pfm(c: &mut Cursor<'_>, color: bool, limits: &Limits) -> Result<Raster, ImagingError> {
    let w = c.number()?;
    let h = c.number()?;
    let t = c.token()?;
    let scale: f64 = std::str::from_utf8(t)
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|v: &f64| v.is_finite() && *v != 0.0)
        .ok_or_else(|| ImagingError::format("PFM header has a bad scale"))?;
    c.end_header()?;
    no_pixels(w, h)?;
    limits.check(w, h)?;
    let ch = if color { 3 } else { 1 };
    let n = (w * h * ch) as usize;
    let rest = &c.b[c.i..];
    if (rest.len() as u64) < n as u64 * 4 {
        return Err(ImagingError::format("PFM file is cut short"));
    }
    let mut data = super::raster::alloc_zeroed(n * 4)?;
    let row = w as usize * ch as usize;
    for y in 0..h as usize {
        // rows are stored bottom to top
        let sy = h as usize - 1 - y;
        for i in 0..row {
            let s = &rest[(sy * row + i) * 4..(sy * row + i) * 4 + 4];
            let b = [s[0], s[1], s[2], s[3]];
            let v = if scale < 0.0 { f32::from_le_bytes(b) } else { f32::from_be_bytes(b) };
            data[(y * row + i) * 4..(y * row + i) * 4 + 4].copy_from_slice(&v.to_ne_bytes());
        }
    }
    let mode = if color { Mode::Rgb } else { Mode::Grey };
    Raster::from_bytes(w as u32, h as u32, PixelFormat::new(mode, Depth::F32), &data)
}

/// Writes a raster as binary PGM (grey), PPM (RGB) or PAM (with alpha). 8-bit rasters are written with maximum
/// value 255, others with 65535; samples are converted to sRGB first (floats become 16-bit), and indexed rasters
/// are expanded to RGB, or RGBA when the palette has translucent colours; ink ([`Mode::Cmyk`]) rasters become RGB.
pub fn encode(img: &Raster) -> Result<Vec<u8>, ImagingError> {
    let f = img.format();
    let mode = match f.mode {
        Mode::Indexed => {
            if img.palette().iter().any(|c| c[3] != 255) {
                Mode::Rgba
            } else {
                Mode::Rgb
            }
        }
        Mode::Cmyk => Mode::Rgb,
        m => m,
    };
    let depth = if f.depth == Depth::U8 { Depth::U8 } else { Depth::U16 };
    let fmt = PixelFormat { mode, depth, space: ColorSpace::Srgb };
    let raw = img.convert(fmt, &ConvertOptions::default())?.to_bytes();
    let maxval = if depth == Depth::U8 { 255 } else { 65535 };
    let mut out = match mode {
        Mode::Grey => format!("P5\n{} {}\n{}\n", img.width(), img.height(), maxval),
        Mode::Rgb => format!("P6\n{} {}\n{}\n", img.width(), img.height(), maxval),
        _ => format!(
            "P7\nWIDTH {}\nHEIGHT {}\nDEPTH {}\nMAXVAL {}\nTUPLTYPE {}\nENDHDR\n",
            img.width(),
            img.height(),
            mode.channels(),
            maxval,
            if mode == Mode::GreyAlpha { "GRAYSCALE_ALPHA" } else { "RGB_ALPHA" }
        ),
    }
    .into_bytes();
    out.reserve(raw.len());
    if depth == Depth::U8 {
        out.extend_from_slice(&raw);
    } else {
        for p in raw.chunks_exact(2) {
            out.extend_from_slice(&u16::from_ne_bytes([p[0], p[1]]).to_be_bytes());
        }
    }
    Ok(out)
}

/// Writes a raster as PFM (little-endian 32-bit floats in linear light): grey rasters as `Pf`, the rest as `PF`
/// (alpha is dropped).
pub fn encode_pfm(img: &Raster) -> Result<Vec<u8>, ImagingError> {
    let mode = if img.format().mode.has_color() { Mode::Rgb } else { Mode::Grey };
    let fmt = PixelFormat::new(mode, Depth::F32);
    let raw = img.convert(fmt, &ConvertOptions::default())?.to_bytes();
    let tag = if mode == Mode::Rgb { "PF" } else { "Pf" };
    let mut out = format!("{tag}\n{} {}\n-1.0\n", img.width(), img.height()).into_bytes();
    let row = img.width() as usize * mode.channels() * 4;
    for y in (0..img.height() as usize).rev() {
        for s in raw[y * row..(y + 1) * row].chunks_exact(4) {
            out.extend_from_slice(&f32::from_ne_bytes([s[0], s[1], s[2], s[3]]).to_le_bytes());
        }
    }
    Ok(out)
}
