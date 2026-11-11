//! The tiled raster.

use super::convert::{self, ConvertOptions};
use super::{ImagingError, Mode, PixelFormat};
use crate::surface::Rect;
use std::fmt;
use std::sync::Arc;

/// The side of a tile in pixels. Tiles on the right and bottom edges are cut to the image.
pub const TILE: u32 = 256;

/// An image in any [`PixelFormat`], stored as copy-on-write tiles. Cloning is cheap: the clone shares every tile
/// until one of the two is written.
#[derive(Clone)]
pub struct Raster {
    w: u32,
    h: u32,
    fmt: PixelFormat,
    tiles_x: u32,
    tiles: Vec<Arc<Vec<u8>>>,
    palette: Vec<[u8; 4]>,
}

pub(crate) fn alloc_zeroed(n: usize) -> Result<Vec<u8>, ImagingError> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| ImagingError::limit("not enough memory for the image"))?;
    v.resize(n, 0);
    Ok(v)
}

fn check_buffer(rect: Rect, row_bytes: usize, len: usize, stride: usize) -> Result<(), ImagingError> {
    if rect.h == 0 || rect.w == 0 {
        return Ok(());
    }
    if stride < row_bytes {
        return Err(ImagingError::invalid("stride is smaller than a row of the rectangle"));
    }
    let need = (rect.h as u128 - 1) * stride as u128 + row_bytes as u128;
    if (len as u128) < need {
        return Err(ImagingError::invalid("buffer is too small for the rectangle"));
    }
    Ok(())
}

impl Raster {
    /// A raster of `w` x `h` pixels, all zero (transparent black, black where there is no alpha, or index 0).
    /// Fails if the format is invalid or the image would have more than [`BK_MAX_PIXELS`](crate::BK_MAX_PIXELS)
    /// pixels or not fit in memory.
    pub fn new(w: u32, h: u32, fmt: PixelFormat) -> Result<Raster, ImagingError> {
        fmt.validate()?;
        if w as u64 * h as u64 > crate::BK_MAX_PIXELS {
            return Err(ImagingError::limit("image too large"));
        }
        let tiles_x = w.div_ceil(TILE);
        let tiles_y = h.div_ceil(TILE);
        let bpp = fmt.bytes_per_pixel();
        let mut tiles = Vec::new();
        tiles
            .try_reserve_exact((tiles_x * tiles_y) as usize)
            .map_err(|_| ImagingError::limit("not enough memory for the image"))?;
        for ty in 0..tiles_y {
            for tx in 0..tiles_x {
                let tw = (w - tx * TILE).min(TILE) as usize;
                let th = (h - ty * TILE).min(TILE) as usize;
                tiles.push(Arc::new(alloc_zeroed(tw * th * bpp)?));
            }
        }
        Ok(Raster { w, h, fmt, tiles_x, tiles, palette: Vec::new() })
    }

    /// A raster made from tightly packed pixels (rows of `w` pixels in `fmt`, no padding).
    pub fn from_bytes(w: u32, h: u32, fmt: PixelFormat, data: &[u8]) -> Result<Raster, ImagingError> {
        let mut r = Raster::new(w, h, fmt)?;
        let row = w as usize * fmt.bytes_per_pixel();
        if data.len() as u128 != row as u128 * h as u128 {
            return Err(ImagingError::invalid("data length does not match the image size"));
        }
        r.write_rect(r.bounds(), fmt, data, row)?;
        Ok(r)
    }

    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.w
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.h
    }

    /// The pixel format.
    pub fn format(&self) -> PixelFormat {
        self.fmt
    }

    /// The whole image as a rectangle.
    pub fn bounds(&self) -> Rect {
        Rect { x: 0, y: 0, w: self.w as i32, h: self.h as i32 }
    }

    /// The size of the pixel data in bytes.
    pub fn byte_size(&self) -> u64 {
        self.w as u64 * self.h as u64 * self.fmt.bytes_per_pixel() as u64
    }

    /// The palette of an indexed raster (empty otherwise). Indices past its end read as transparent black.
    pub fn palette(&self) -> &[[u8; 4]] {
        &self.palette
    }

    /// Sets the palette of an indexed raster (up to 256 straight-alpha RGBA colours in the raster's colour space).
    pub fn set_palette(&mut self, palette: Vec<[u8; 4]>) -> Result<(), ImagingError> {
        if self.fmt.mode != Mode::Indexed {
            return Err(ImagingError::invalid("only indexed images have a palette"));
        }
        if palette.len() > 256 {
            return Err(ImagingError::invalid("a palette holds at most 256 colours"));
        }
        self.palette = palette;
        Ok(())
    }

    /// How many tiles `self` and `other` share (the same storage, not merely equal pixels).
    pub fn shared_tiles(&self, other: &Raster) -> usize {
        self.tiles.iter().zip(other.tiles.iter()).filter(|(a, b)| Arc::ptr_eq(a, b)).count()
    }

    /// The number of tiles.
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    fn check_rect(&self, rect: Rect) -> Result<(), ImagingError> {
        let inside = rect.x >= 0
            && rect.y >= 0
            && rect.w >= 0
            && rect.h >= 0
            && rect.x as i64 + rect.w as i64 <= self.w as i64
            && rect.y as i64 + rect.h as i64 <= self.h as i64;
        if inside {
            Ok(())
        } else {
            Err(ImagingError::invalid("rectangle is outside the image"))
        }
    }

    /// Calls `f(x0, y, tile, offset, n)` for every run of a rectangle's row that lies in one tile.
    fn runs(&self, rect: Rect, mut f: impl FnMut(usize, u32, usize, usize, usize)) {
        let bpp = self.fmt.bytes_per_pixel();
        for y in rect.y as u32..(rect.y + rect.h) as u32 {
            let ty = y / TILE;
            let ly = (y % TILE) as usize;
            let mut x = rect.x as u32;
            let end = (rect.x + rect.w) as u32;
            while x < end {
                let tx = x / TILE;
                let tw = (self.w - tx * TILE).min(TILE) as usize;
                let n = (end.min((tx + 1) * TILE) - x) as usize;
                let off = (ly * tw + (x % TILE) as usize) * bpp;
                f((x - rect.x as u32) as usize, y, (ty * self.tiles_x + tx) as usize, off, n);
                x += n as u32;
            }
        }
    }

    /// Copies a rectangle out in format `fmt`, converting with the default [`ConvertOptions`]. Row `i` of the
    /// rectangle starts at `out[i * stride]`. Reading indices (`fmt` indexed) needs an indexed raster.
    pub fn read_rect(&self, rect: Rect, fmt: PixelFormat, out: &mut [u8], stride: usize) -> Result<(), ImagingError> {
        self.read_rect_with(rect, fmt, out, stride, &ConvertOptions::default())
    }

    /// [`read_rect`](Self::read_rect) with conversion options.
    pub fn read_rect_with(
        &self,
        rect: Rect,
        fmt: PixelFormat,
        out: &mut [u8],
        stride: usize,
        opts: &ConvertOptions,
    ) -> Result<(), ImagingError> {
        fmt.validate()?;
        self.check_rect(rect)?;
        let dbpp = fmt.bytes_per_pixel();
        check_buffer(rect, rect.w as usize * dbpp, out.len(), stride)?;
        let conv = convert::Converter::new(self.fmt, &self.palette, fmt, opts)?;
        let top = rect.y as u32;
        self.runs(rect, |dx, y, t, off, n| {
            let src = &self.tiles[t][off..off + n * self.fmt.bytes_per_pixel()];
            let d0 = (y - top) as usize * stride + dx * dbpp;
            conv.run(src, &mut out[d0..d0 + n * dbpp]);
        });
        Ok(())
    }

    /// Copies pixels in format `fmt` into a rectangle, converting with the default [`ConvertOptions`] (into an
    /// indexed raster, colours map to the nearest palette entry; indices are copied as they are).
    pub fn write_rect(&mut self, rect: Rect, fmt: PixelFormat, data: &[u8], stride: usize) -> Result<(), ImagingError> {
        self.write_rect_with(rect, fmt, data, stride, &ConvertOptions::default())
    }

    /// [`write_rect`](Self::write_rect) with conversion options.
    pub fn write_rect_with(
        &mut self,
        rect: Rect,
        fmt: PixelFormat,
        data: &[u8],
        stride: usize,
        opts: &ConvertOptions,
    ) -> Result<(), ImagingError> {
        fmt.validate()?;
        self.check_rect(rect)?;
        let sbpp = fmt.bytes_per_pixel();
        check_buffer(rect, rect.w as usize * sbpp, data.len(), stride)?;
        if fmt.mode == Mode::Indexed && self.fmt.mode != Mode::Indexed {
            return Err(ImagingError::invalid("only indexed images take indices"));
        }
        let mut o = opts.clone();
        if self.fmt.mode == Mode::Indexed && fmt.mode != Mode::Indexed {
            o.palette = Some(self.palette.clone());
        }
        let conv = convert::Converter::new(fmt, &[], self.fmt, &o)?;
        let dbpp = self.fmt.bytes_per_pixel();
        let top = rect.y as u32;
        let mut jobs = Vec::new();
        self.runs(rect, |dx, y, t, off, n| jobs.push((dx, y, t, off, n)));
        for (dx, y, t, off, n) in jobs {
            let s0 = (y - top) as usize * stride + dx * sbpp;
            let tile = Arc::make_mut(&mut self.tiles[t]);
            conv.run(&data[s0..s0 + n * sbpp], &mut tile[off..off + n * dbpp]);
        }
        Ok(())
    }

    /// All pixels, tightly packed, in the raster's own format.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![0u8; self.byte_size() as usize];
        let row = self.w as usize * self.fmt.bytes_per_pixel();
        self.read_rect(self.bounds(), self.fmt, &mut out, row).expect("own format always reads");
        out
    }

    /// One pixel as normalized RGBA (0.0..=1.0 for 8 and 16 bits; floats as stored; grey copied to red, green and
    /// blue; alpha 1.0 where there is none; indexed pixels give their palette colour). `None` outside the image.
    pub fn get_pixel(&self, x: u32, y: u32) -> Option<[f32; 4]> {
        if x >= self.w || y >= self.h {
            return None;
        }
        let (t, off) = self.locate(x, y);
        let bpp = self.fmt.bytes_per_pixel();
        Some(convert::load(&self.tiles[t][off..off + bpp], self.fmt, &self.palette))
    }

    /// Sets one pixel from normalized RGBA in the raster's colour space (grey rasters take Rec. 709 luma; indexed
    /// rasters take the nearest palette entry). Returns false outside the image.
    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [f32; 4]) -> bool {
        if x >= self.w || y >= self.h {
            return false;
        }
        let mut px = [0u8; 16];
        for (i, v) in rgba.iter().enumerate() {
            px[i * 4..i * 4 + 4].copy_from_slice(&v.to_ne_bytes());
        }
        let src = PixelFormat { mode: Mode::Rgba, depth: super::Depth::F32, space: self.fmt.space };
        self.write_rect(Rect { x: x as i32, y: y as i32, w: 1, h: 1 }, src, &px, 16).is_ok()
    }

    /// Sets every pixel to one colour (as [`set_pixel`](Self::set_pixel)).
    pub fn fill(&mut self, rgba: [f32; 4]) {
        if self.w == 0 || self.h == 0 {
            return;
        }
        let mut one = Raster::new(1, 1, self.fmt).expect("1x1");
        one.palette = self.palette.clone();
        one.set_pixel(0, 0, rgba);
        let px = one.tiles[0].as_ref().clone();
        for t in self.tiles.iter_mut() {
            let tile = Arc::make_mut(t);
            for c in tile.chunks_exact_mut(px.len()) {
                c.copy_from_slice(&px);
            }
        }
    }

    /// A copy in another format. Converting to an indexed format needs [`ConvertOptions::palette`] unless the
    /// raster is already indexed (then its palette is kept).
    pub fn convert(&self, fmt: PixelFormat, opts: &ConvertOptions) -> Result<Raster, ImagingError> {
        fmt.validate()?;
        if fmt == self.fmt && (fmt.mode != Mode::Indexed || opts.palette.is_none()) {
            return Ok(self.clone());
        }
        let mut out = Raster::new(self.w, self.h, fmt)?;
        if fmt.mode == Mode::Indexed {
            out.palette = match (&opts.palette, self.fmt.mode) {
                (Some(p), _) => p.clone(),
                (None, Mode::Indexed) => self.palette.clone(),
                (None, _) => return Err(ImagingError::invalid("converting to indexed pixels needs a palette")),
            };
            if out.palette.len() > 256 {
                return Err(ImagingError::invalid("a palette holds at most 256 colours"));
            }
        }
        let conv = convert::Converter::new(self.fmt, &self.palette, fmt, opts)?;
        let (sbpp, dbpp) = (self.fmt.bytes_per_pixel(), fmt.bytes_per_pixel());
        for (s, d) in self.tiles.iter().zip(out.tiles.iter_mut()) {
            let d = Arc::make_mut(d);
            let n = d.len() / dbpp;
            conv.run(&s[..n * sbpp], d);
        }
        Ok(out)
    }

    fn locate(&self, x: u32, y: u32) -> (usize, usize) {
        let (tx, ty) = (x / TILE, y / TILE);
        let tw = (self.w - tx * TILE).min(TILE) as usize;
        let off = ((y % TILE) as usize * tw + (x % TILE) as usize) * self.fmt.bytes_per_pixel();
        ((ty * self.tiles_x + tx) as usize, off)
    }
}

impl PartialEq for Raster {
    /// Equal when size, format, palette and every stored byte match.
    fn eq(&self, other: &Raster) -> bool {
        self.w == other.w
            && self.h == other.h
            && self.fmt == other.fmt
            && self.palette == other.palette
            && self.tiles.iter().zip(other.tiles.iter()).all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
    }
}

impl fmt::Debug for Raster {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Raster({}x{}, {:?}", self.w, self.h, self.fmt)?;
        if self.fmt.mode == Mode::Indexed {
            write!(f, ", {} colours", self.palette.len())?;
        }
        write!(f, ")")
    }
}
