//! Turning and mirroring a raster by an EXIF [`Orientation`].

use super::meta::{exif_orientation, exif_set_orientation};
use super::raster::alloc_zeroed;
use super::{ImageMeta, ImagingError, Orientation, Raster, Runner};
use std::sync::Arc;

/// The stored pixel shown at display position (`dx`, `dy`) of an image stored `w` x `h`.
fn source(o: Orientation, dx: u32, dy: u32, w: u32, h: u32) -> (u32, u32) {
    match o {
        Orientation::Normal => (dx, dy),
        Orientation::MirrorHorizontal => (w - 1 - dx, dy),
        Orientation::Rotate180 => (w - 1 - dx, h - 1 - dy),
        Orientation::MirrorVertical => (dx, h - 1 - dy),
        Orientation::Transpose => (dy, dx),
        Orientation::Rotate90 => (dy, h - 1 - dx),
        Orientation::Transverse => (w - 1 - dy, h - 1 - dx),
        Orientation::Rotate270 => (w - 1 - dy, dx),
    }
}

impl Raster {
    /// The image turned and mirrored as orientation `o` says it should be shown (width and height swap for
    /// [`Orientation::swaps_size`]). Every format, indexed included, is moved exactly.
    ///
    /// ```
    /// use brightkiln::imaging::{Orientation, PixelFormat, Raster};
    ///
    /// let mut img = Raster::new(3, 2, PixelFormat::GREY8).unwrap();
    /// img.set_pixel(0, 0, [1.0, 1.0, 1.0, 1.0]); // top left
    /// let turned = img.orient(Orientation::Rotate90).unwrap(); // a quarter turn clockwise
    /// assert_eq!((turned.width(), turned.height()), (2, 3));
    /// assert_eq!(turned.get_pixel(1, 0), Some([1.0, 1.0, 1.0, 1.0])); // now top right
    /// ```
    pub fn orient(&self, o: Orientation) -> Result<Raster, ImagingError> {
        if o == Orientation::Normal {
            return Ok(self.clone());
        }
        let (w, h) = (self.width(), self.height());
        let (dw, dh) = if o.swaps_size() { (h, w) } else { (w, h) };
        let shell = Raster::shell(dw, dh, self.format())?;
        let bpp = self.format().bytes_per_pixel();
        let tiles = Runner::new(0).items(shell.tile_count(), |t| {
            let r = shell.tile_rect(t);
            let (x0, y0, x1, y1) = (r.x as u32, r.y as u32, (r.x + r.w) as u32 - 1, (r.y + r.h) as u32 - 1);
            let (ax, ay) = source(o, x0, y0, w, h);
            let (bx, by) = source(o, x1, y1, w, h);
            let (sx0, sy0) = (ax.min(bx), ay.min(by));
            let (sw, sh) = ((ax.max(bx) - sx0 + 1) as usize, (ay.max(by) - sy0 + 1) as usize);
            let mut src = alloc_zeroed(sw * sh * bpp)?;
            for (j, row) in src.chunks_exact_mut(sw * bpp).enumerate() {
                self.raw_row(sx0, sy0 + j as u32, row);
            }
            let mut d = alloc_zeroed(r.w as usize * r.h as usize * bpp)?;
            for (j, row) in d.chunks_exact_mut(r.w as usize * bpp).enumerate() {
                for (i, px) in row.chunks_exact_mut(bpp).enumerate() {
                    let (sx, sy) = source(o, x0 + i as u32, y0 + j as u32, w, h);
                    let s = ((sy - sy0) as usize * sw + (sx - sx0) as usize) * bpp;
                    px.copy_from_slice(&src[s..s + bpp]);
                }
            }
            Ok(Arc::new(d))
        })?;
        Ok(shell.with_tiles(tiles).with_palette(self.palette().to_vec()))
    }
}

/// The image turned as its metadata's orientation says, with metadata that says it is turned: the
/// [`ImageMeta::orientation`] still to apply is done and set to [`Orientation::Normal`], and an orientation tag in
/// the EXIF data is set to 1. That is what loading with `apply_orientation` does, for an image loaded without it
/// (an image already turned comes back as it is).
///
/// ```
/// use brightkiln::imaging::{auto_orient, ImageMeta, Orientation, PixelFormat, Raster};
///
/// let img = Raster::new(3, 2, PixelFormat::GREY8).unwrap();
/// let meta = ImageMeta { orientation: Orientation::Rotate90, ..ImageMeta::default() };
/// let (turned, m) = auto_orient(&img, &meta).unwrap();
/// assert_eq!((turned.width(), turned.height(), m.orientation), (2, 3, Orientation::Normal));
/// ```
pub fn auto_orient(r: &Raster, meta: &ImageMeta) -> Result<(Raster, ImageMeta), ImagingError> {
    let mut m = meta.clone();
    let out = r.orient(m.orientation)?;
    m.orientation = Orientation::Normal;
    if let Some(exif) = m.exif.as_mut() {
        if let Some((o, at, big)) = exif_orientation(exif) {
            if o != Orientation::Normal {
                exif_set_orientation(exif, at, big, Orientation::Normal);
            }
        }
    }
    Ok((out, m))
}
