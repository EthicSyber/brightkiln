//! Edge detection: Sobel, Scharr and Laplacian.

use super::work::{around, luma, Work};
use super::{FilterOptions, Light};
use crate::imaging::math::atan2;
use crate::imaging::{ColorSpace, ConvertOptions, Depth, ImagingError, Mode, PixelFormat, Raster};

/// Which gradient operator [`detect_edges`] uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EdgeOperator {
    /// 3 x 3 Sobel (weights 1, 2, 1 across the gradient); the default.
    #[default]
    Sobel,
    /// 3 x 3 Scharr (weights 3, 10, 3): closer to rotation-invariant than Sobel.
    Scharr,
    /// The 4-neighbour Laplacian (second derivative); it has no direction.
    Laplacian,
}

/// Options for [`detect_edges`].
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeDetect {
    /// The operator (default Sobel).
    pub operator: EdgeOperator,
    /// Multiplies the magnitude (default 1, where a full 0 to 1 step edge gives 1).
    pub scale: f32,
    /// Also return the gradient direction (not for the Laplacian).
    pub direction: bool,
    /// Edge, light (stored values under [`Light::Auto`]), dither, threads and cancellation.
    pub base: FilterOptions,
}

impl Default for EdgeDetect {
    fn default() -> Self {
        EdgeDetect { operator: EdgeOperator::Sobel, scale: 1.0, direction: false, base: FilterOptions::default() }
    }
}

/// What [`detect_edges`] returns.
#[derive(Clone, Debug)]
pub struct Edges {
    /// Edge strength as one grey channel at the input's depth (8 bits for indexed input), tagged with the
    /// input's colour space (the values are magnitudes, not encoded light). Integer depths clamp to 0..1.
    pub magnitude: Raster,
    /// When asked: the gradient direction in radians as a grey [`Depth::F32`] raster, in -π..=π, measured from
    /// the +x axis towards +y (down the image), pointing from dark to light; 0 where there is no gradient.
    pub direction: Option<Raster>,
}

/// Finds edges: the gradient magnitude (Sobel, Scharr) or the absolute Laplacian of luminance.
///
/// Luminance (Rec. 709 weights, the value itself for grey) is taken from premultiplied colour, so transparent
/// pixels count as black and their junk colour gives no edges. Works on the stored values under [`Light::Auto`],
/// where edges in dark areas stay visible. The magnitude is scaled so that an ideal step from 0 to 1 gives 1:
/// Sobel's sums are divided by 4, Scharr's by 16.
///
/// ```
/// use brightkiln::imaging::filter::{detect_edges, EdgeDetect};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let img = Raster::from_bytes(4, 1, PixelFormat::GREY8, &[0, 0, 255, 255]).unwrap();
/// let e = detect_edges(&img, &EdgeDetect { direction: true, ..Default::default() }).unwrap();
/// assert_eq!(e.magnitude.to_bytes(), vec![0, 255, 255, 0]);
/// assert_eq!(e.direction.unwrap().get_pixel(1, 0).unwrap()[0], 0.0); // pointing right, towards the light
/// ```
pub fn detect_edges(img: &Raster, o: &EdgeDetect) -> Result<Edges, ImagingError> {
    if !o.scale.is_finite() {
        return Err(ImagingError::invalid("an edge scale is finite"));
    }
    if o.direction && o.operator == EdgeOperator::Laplacian {
        return Err(ImagingError::invalid("the Laplacian has no direction"));
    }
    let wk = Work::new(img, &o.base, o.base.light == Light::Linear)?;
    let f = wk.out_fmt;
    let mag_fmt = PixelFormat { mode: Mode::Grey, depth: f.depth, space: f.space };
    let mag_f32 = PixelFormat { depth: Depth::F32, ..mag_fmt };
    let dir_fmt = PixelFormat { mode: Mode::Grey, depth: Depth::F32, space: ColorSpace::Linear };
    if wk.empty() {
        let dir = if o.direction { Some(Raster::new(img.width(), img.height(), dir_fmt)?) } else { None };
        return Ok(Edges { magnitude: Raster::new(img.width(), img.height(), mag_fmt)?, direction: dir });
    }
    let (nc, alpha) = (wk.nc, wk.alpha);
    let colour = nc - alpha as usize;
    let (side, norm) = match o.operator {
        EdgeOperator::Sobel => (1.0f32, 4.0f32),
        EdgeOperator::Scharr => (3.0, 16.0),
        EdgeOperator::Laplacian => (0.0, 1.0),
    };
    let mid = if o.operator == EdgeOperator::Scharr { 10.0f32 } else { 2.0 };
    let scale = o.scale / norm;
    // luminance of a tile grown by one pixel
    let lum = |r| -> Result<Vec<f32>, ImagingError> {
        let rect = around(r, 1, 1, 1, 1);
        let v = wk.read(img, rect)?;
        Ok(v.chunks_exact(nc).map(|p| luma(&p[..colour])).collect())
    };
    let grad = |l: &[f32], w: usize, x: usize, y: usize| -> (f32, f32) {
        let at = |dx: usize, dy: usize| l[(y + dy) * (w + 2) + x + dx];
        let gx = side * (at(2, 0) - at(0, 0)) + mid * (at(2, 1) - at(0, 1)) + side * (at(2, 2) - at(0, 2));
        let gy = side * (at(0, 2) - at(0, 0)) + mid * (at(1, 2) - at(1, 0)) + side * (at(2, 2) - at(2, 0));
        (gx, gy)
    };
    let lap = o.operator == EdgeOperator::Laplacian;
    let mag = wk.runner().map_tiles(img.width(), img.height(), mag_f32, |r, px| {
        let l = lum(r)?;
        let (w, h) = (r.w as usize, r.h as usize);
        for y in 0..h {
            for x in 0..w {
                let m = if lap {
                    let at = |dx: usize, dy: usize| l[(y + dy) * (w + 2) + x + dx];
                    (at(1, 0) + at(0, 1) + at(2, 1) + at(1, 2) - 4.0 * at(1, 1)).abs()
                } else {
                    let (gx, gy) = grad(&l, w, x, y);
                    (gx * gx + gy * gy).sqrt()
                };
                let i = (y * w + x) * 4;
                px[i..i + 4].copy_from_slice(&(m * scale).to_ne_bytes());
            }
        }
        Ok(())
    })?;
    let magnitude = if f.depth == Depth::F32 {
        mag
    } else {
        let co = ConvertOptions { dither: o.base.dither, threads: o.base.threads, ..ConvertOptions::default() };
        mag.convert(mag_fmt, &co)?
    };
    let direction = if o.direction {
        Some(wk.runner().map_tiles(img.width(), img.height(), dir_fmt, |r, px| {
            let l = lum(r)?;
            let w = r.w as usize;
            for (i, b) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (gx, gy) = grad(&l, w, i % w, i / w);
                b.copy_from_slice(&(atan2(gy as f64, gx as f64) as f32).to_ne_bytes());
            }
            Ok(())
        })?)
    } else {
        None
    };
    Ok(Edges { magnitude, direction })
}
