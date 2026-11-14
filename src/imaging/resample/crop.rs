//! Whole-pixel crops and padding: plain copies.

use super::result_format;
use crate::imaging::{ConvertOptions, Edge, ImagingError, Mode, Raster, Runner};
use crate::surface::Rect;

/// The largest coordinate a copied region may reach.
const MAX_COORD: i64 = 1 << 30;

/// A copy of the `w` x `h` region of `src` at (`x`, `y`), which may reach outside it (`edge` decides those
/// pixels), in `src`'s format (an indexed `src` must not be read with an edge colour).
pub(crate) fn copy_region(
    src: &Raster,
    (x, y): (i64, i64),
    (w, h): (u32, u32),
    edge: Edge,
    runner: &Runner,
) -> Result<Raster, ImagingError> {
    let far = |v: i64, n: u32| v.abs() > MAX_COORD || (v + n as i64).abs() > MAX_COORD;
    if far(x, w) || far(y, h) {
        return Err(ImagingError::invalid("the region is too far from the image"));
    }
    let fmt = src.format();
    let bpp = fmt.bytes_per_pixel();
    let out = runner.map_tiles(w, h, fmt, |r, px| {
        let rect = Rect { x: (x + r.x as i64) as i32, y: (y + r.y as i64) as i32, w: r.w, h: r.h };
        src.read_region(rect, edge, fmt, px, r.w as usize * bpp)
    })?;
    Ok(out.with_palette(src.palette().to_vec()))
}

/// `img`, converted to its resampled format when it is indexed and `edge` is a colour (which has no index).
pub(crate) fn for_edge(img: &Raster, edge: Edge) -> Result<Raster, ImagingError> {
    if img.format().mode == Mode::Indexed && matches!(edge, Edge::Transparent | Edge::Constant(_)) {
        img.convert(result_format(img), &ConvertOptions::default())
    } else {
        Ok(img.clone())
    }
}

impl Raster {
    /// A copy of the rectangle `r`, which must lie inside the image, in the same format (and palette).
    ///
    /// ```
    /// use brightkiln::imaging::{PixelFormat, Raster};
    /// use brightkiln::Rect;
    ///
    /// let img = Raster::from_bytes(4, 2, PixelFormat::GREY8, &[0, 1, 2, 3, 4, 5, 6, 7]).unwrap();
    /// let part = img.crop(Rect { x: 1, y: 0, w: 2, h: 2 }).unwrap();
    /// assert_eq!(part.to_bytes(), [1, 2, 5, 6]);
    /// ```
    pub fn crop(&self, r: Rect) -> Result<Raster, ImagingError> {
        let inside = r.x >= 0
            && r.y >= 0
            && r.w >= 0
            && r.h >= 0
            && r.x as i64 + r.w as i64 <= self.width() as i64
            && r.y as i64 + r.h as i64 <= self.height() as i64;
        if !inside {
            return Err(ImagingError::invalid("rectangle is outside the image"));
        }
        copy_region(self, (r.x as i64, r.y as i64), (r.w as u32, r.h as u32), Edge::Clamp, &Runner::new(0))
    }

    /// The image with `left`, `top`, `right` and `bottom` pixels added around it, read through `edge` (a colour
    /// edge is given in the image's own colour space). The format is kept, except that an indexed image padded
    /// with a [`Transparent`](Edge::Transparent) or [`Constant`](Edge::Constant) edge comes back as RGB, or RGBA
    /// when its palette has transparency. Without alpha, a transparent edge is black.
    ///
    /// ```
    /// use brightkiln::imaging::{Edge, PixelFormat, Raster};
    ///
    /// let img = Raster::from_bytes(2, 1, PixelFormat::GREY8, &[10, 20]).unwrap();
    /// assert_eq!(img.pad(1, 0, 2, 0, Edge::Reflect).unwrap().to_bytes(), [10, 10, 20, 20, 10]);
    /// assert_eq!(img.pad(0, 1, 0, 0, Edge::Constant([1.0; 4])).unwrap().to_bytes(), [255, 255, 10, 20]);
    /// ```
    pub fn pad(&self, left: u32, top: u32, right: u32, bottom: u32, edge: Edge) -> Result<Raster, ImagingError> {
        let w = self.width().checked_add(left).and_then(|v| v.checked_add(right));
        let h = self.height().checked_add(top).and_then(|v| v.checked_add(bottom));
        let (Some(w), Some(h)) = (w, h) else {
            return Err(ImagingError::limit("the padded image is too large"));
        };
        if (self.width() == 0 || self.height() == 0) && !matches!(edge, Edge::Transparent | Edge::Constant(_)) {
            return Err(ImagingError::invalid("an empty image has no edge pixels to repeat"));
        }
        let src = for_edge(self, edge)?;
        copy_region(&src, (-(left as i64), -(top as i64)), (w, h), edge, &Runner::new(0))
    }
}
