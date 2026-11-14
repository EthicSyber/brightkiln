//! Reading regions that reach past the image's edges.

use super::convert::{self, ConvertOptions};
use super::raster::{check_buffer, Raster};
use super::{Dither, ImagingError, Mode, PixelFormat};
use crate::surface::Rect;

/// What a region read gives for pixels outside the image. Filters read their input through this, with a margin
/// (halo) around the area they produce; see [`grow`].
///
/// For an image 4 pixels wide (columns 0 1 2 3), columns -2, -1 and 4, 5 read as:
///
/// | edge | -2 | -1 | 4 | 5 |
/// |---|---|---|---|---|
/// | `Clamp` | 0 | 0 | 3 | 3 |
/// | `Wrap` | 2 | 3 | 0 | 1 |
/// | `Mirror` | 2 | 1 | 2 | 1 |
/// | `Reflect` | 1 | 0 | 3 | 2 |
///
/// `Wrap`, `Mirror` and `Reflect` work at any distance from the image.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Edge {
    /// Repeat the nearest edge pixel (the default).
    #[default]
    Clamp,
    /// Tile the image.
    Wrap,
    /// Mirror around the edge pixel, which is not repeated (… 2 1 | 0 1 2 …).
    Mirror,
    /// Mirror between pixels: the edge pixel is repeated (… 1 0 | 0 1 …), as half-pixel sampling expects.
    Reflect,
    /// All zero bytes: transparent black, or black where there is no alpha.
    Transparent,
    /// One colour: straight, normalized RGBA in the read format's colour space.
    Constant([f32; 4]),
}

impl Edge {
    /// The source coordinate for `v` in an axis of `n` pixels, or `None` for the edge colour.
    pub(crate) fn map(self, v: i64, n: i64) -> Option<i64> {
        match self {
            Edge::Clamp => Some(v.clamp(0, n - 1)),
            Edge::Wrap => Some(v.rem_euclid(n)),
            Edge::Mirror => {
                if n == 1 {
                    return Some(0);
                }
                let p = 2 * (n - 1);
                let m = v.rem_euclid(p);
                Some(if m >= n { p - m } else { m })
            }
            Edge::Reflect => {
                let p = 2 * n;
                let m = v.rem_euclid(p);
                Some(if m >= n { p - 1 - m } else { m })
            }
            Edge::Transparent | Edge::Constant(_) => (0..n).contains(&v).then_some(v),
        }
    }
}

/// `rect` grown by `halo` pixels on every side: the region a filter reaching `halo` pixels must read to produce
/// `rect`. Coordinates saturate instead of overflowing.
///
/// ```
/// use brightkiln::{imaging::grow, Rect};
/// assert_eq!(grow(Rect { x: 0, y: 10, w: 4, h: 4 }, 2), Rect { x: -2, y: 8, w: 8, h: 8 });
/// ```
pub fn grow(rect: Rect, halo: u32) -> Rect {
    let h = halo.min(i32::MAX as u32) as i32;
    let twice = h.saturating_mul(2);
    Rect {
        x: rect.x.saturating_sub(h),
        y: rect.y.saturating_sub(h),
        w: rect.w.saturating_add(twice),
        h: rect.h.saturating_add(twice),
    }
}

impl Raster {
    /// Copies out a rectangle that may lie partly or wholly outside the image, in format `fmt` (as
    /// [`read_rect`](Self::read_rect)); pixels outside come from `edge`. Row `i` starts at `out[i * stride]`.
    ///
    /// Fails if the image is empty and `edge` repeats image pixels, or if indices are read with an edge colour.
    ///
    /// ```
    /// use brightkiln::{imaging::{Edge, PixelFormat, Raster}, Rect};
    /// let img = Raster::from_bytes(4, 1, PixelFormat::GREY8, &[10, 20, 30, 40]).unwrap();
    /// let mut out = [0u8; 8];
    /// let r = Rect { x: -2, y: 0, w: 8, h: 1 };
    /// img.read_region(r, Edge::Mirror, PixelFormat::GREY8, &mut out, 8).unwrap();
    /// assert_eq!(out, [30, 20, 10, 20, 30, 40, 30, 20]);
    /// img.read_region(r, Edge::Constant([1.0, 1.0, 1.0, 1.0]), PixelFormat::GREY8, &mut out, 8).unwrap();
    /// assert_eq!(out, [255, 255, 10, 20, 30, 40, 255, 255]);
    /// ```
    pub fn read_region(
        &self,
        rect: Rect,
        edge: Edge,
        fmt: PixelFormat,
        out: &mut [u8],
        stride: usize,
    ) -> Result<(), ImagingError> {
        self.read_region_with(rect, edge, fmt, out, stride, &ConvertOptions::default())
    }

    /// [`read_region`](Self::read_region) with conversion options. Error diffusion
    /// ([`Dither::Diffusion`]) is only available for a region inside the image.
    pub fn read_region_with(
        &self,
        rect: Rect,
        edge: Edge,
        fmt: PixelFormat,
        out: &mut [u8],
        stride: usize,
        opts: &ConvertOptions,
    ) -> Result<(), ImagingError> {
        fmt.validate()?;
        if rect.w < 0 || rect.h < 0 {
            return Err(ImagingError::invalid("rectangle has a negative size"));
        }
        let bpp = fmt.bytes_per_pixel();
        check_buffer(rect, rect.w as usize * bpp, out.len(), stride)?;
        if rect.w == 0 || rect.h == 0 {
            return Ok(());
        }
        let (w, h) = (self.width() as i64, self.height() as i64);
        let inside =
            rect.x >= 0 && rect.y >= 0 && rect.x as i64 + rect.w as i64 <= w && rect.y as i64 + rect.h as i64 <= h;
        if inside {
            return self.read_rect_with(rect, fmt, out, stride, opts);
        }
        if matches!(opts.dither, Dither::Diffusion { .. }) {
            return Err(ImagingError::invalid("error diffusion needs a region inside the image"));
        }
        if fmt.mode == Mode::Indexed && matches!(edge, Edge::Transparent | Edge::Constant(_)) {
            return Err(ImagingError::invalid("indices are read without an edge colour"));
        }
        let colour = match edge {
            Edge::Transparent => Some(vec![0u8; bpp]),
            Edge::Constant(c) => Some(convert::encode_color(c, fmt, opts)?),
            _ => None,
        };
        if colour.is_none() && (w == 0 || h == 0) {
            return Err(ImagingError::invalid("an empty image has no edge pixels to repeat"));
        }
        let xs: Vec<Option<i64>> = (0..rect.w as i64).map(|i| edge.map(rect.x as i64 + i, w)).collect();
        let lo = xs.iter().flatten().min().copied();
        let hi = xs.iter().flatten().max().copied();
        let mut row = Vec::new();
        for j in 0..rect.h as usize {
            let dst = &mut out[j * stride..j * stride + rect.w as usize * bpp];
            let sy = edge.map(rect.y as i64 + j as i64, h);
            if let (Some(sy), Some(lo), Some(hi)) = (sy, lo, hi) {
                let span = (hi - lo + 1) as usize;
                row.resize(span * bpp, 0);
                let r = Rect { x: lo as i32, y: sy as i32, w: span as i32, h: 1 };
                self.read_rect_with(r, fmt, &mut row, span * bpp, opts)?;
            }
            for (px, sx) in dst.chunks_exact_mut(bpp).zip(&xs) {
                match (sy, sx, &colour) {
                    (Some(_), Some(sx), _) => {
                        let s = (*sx - lo.unwrap_or(0)) as usize * bpp;
                        px.copy_from_slice(&row[s..s + bpp]);
                    }
                    (_, _, Some(c)) => px.copy_from_slice(c),
                    _ => unreachable!("repeating edges always map inside a non-empty image"),
                }
            }
        }
        Ok(())
    }
}
