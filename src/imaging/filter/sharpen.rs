//! Sharpening.

use super::blur::{gaussian_line, BlurMethod};
use super::kernel::{convolve_with, Kernel};
use super::work::{luma, Work};
use super::{FilterOptions, Light};
use crate::imaging::{ImagingError, Raster};

/// Options for [`sharpen`].
#[derive(Clone, Debug, PartialEq)]
pub struct Sharpen {
    /// Strength: the centre weight is `1 + 4 * amount` and each of the four direct neighbours `-amount`.
    /// Default 1.
    pub amount: f32,
    /// Edge, light, dither, threads and cancellation.
    pub base: FilterOptions,
}

impl Default for Sharpen {
    fn default() -> Self {
        Sharpen { amount: 1.0, base: FilterOptions::default() }
    }
}

/// Options for [`unsharp_mask`].
#[derive(Clone, Debug, PartialEq)]
pub struct UnsharpMask {
    /// How much of the difference from the blurred image is added (1 = 100%, the default).
    pub amount: f32,
    /// The blur's standard deviation in pixels (default 1).
    pub sigma: f32,
    /// Pixels whose luminance differs from the blurred image's by no more than this (normalized, in the working
    /// space: linear light by default) are left alone, which keeps noise in flat areas from being sharpened.
    /// Default 0 (sharpen everywhere).
    pub threshold: f32,
    /// Edge, light, dither, threads and cancellation.
    pub base: FilterOptions,
}

impl Default for UnsharpMask {
    fn default() -> Self {
        UnsharpMask { amount: 1.0, sigma: 1.0, threshold: 0.0, base: FilterOptions::default() }
    }
}

/// Sharpens with a 3 x 3 kernel, in linear light by default. Each pixel keeps its alpha.
///
/// ```
/// use brightkiln::imaging::filter::{sharpen, Sharpen};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let img = Raster::from_bytes(3, 1, PixelFormat::GREY8, &[100, 150, 100]).unwrap();
/// let out = sharpen(&img, &Sharpen::default()).unwrap().to_bytes();
/// assert!(out[1] > 150 && out[0] < 100);
/// ```
pub fn sharpen(img: &Raster, o: &Sharpen) -> Result<Raster, ImagingError> {
    let a = o.amount;
    if !a.is_finite() {
        return Err(ImagingError::invalid("a sharpening amount is finite"));
    }
    let k = Kernel::new(3, 3, vec![0.0, -a, 0.0, -a, 1.0 + 4.0 * a, -a, 0.0, -a, 0.0])?;
    convolve_with(img, &k, 0.0, &o.base, o.base.light != Light::Stored)
}

/// Unsharp masking: adds `amount` times the difference between the image and a Gaussian blur of it, where that
/// difference's luminance exceeds `threshold`. Linear light by default; each pixel keeps its alpha, and in the
/// blur, transparent neighbours count as copies of the pixel (partly transparent ones in proportion), so edges
/// against transparency get no rim.
///
/// ```
/// use brightkiln::imaging::filter::{unsharp_mask, UnsharpMask};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let img = Raster::from_bytes(4, 1, PixelFormat::GREY8, &[60, 60, 200, 200]).unwrap();
/// let out = unsharp_mask(&img, &UnsharpMask::default()).unwrap().to_bytes();
/// assert!(out[1] < 60 && out[2] > 200); // the step gets a dark and a light rim
/// let calm = UnsharpMask { threshold: 1.0, ..Default::default() };
/// assert_eq!(unsharp_mask(&img, &calm).unwrap().to_bytes(), vec![60, 60, 200, 200]);
/// ```
pub fn unsharp_mask(img: &Raster, o: &UnsharpMask) -> Result<Raster, ImagingError> {
    if !(o.amount.is_finite() && o.threshold.is_finite()) {
        return Err(ImagingError::invalid("an unsharp mask's amount and threshold are finite"));
    }
    let line = gaussian_line(o.sigma, BlurMethod::Auto)?;
    let wk = Work::new(img, &o.base, o.base.light != Light::Stored)?;
    if wk.empty() {
        return wk.empty_result();
    }
    let (nc, alpha, amt, th) = (wk.nc, wk.alpha, o.amount, o.threshold);
    let colour = nc - alpha as usize;
    wk.separable(img, &line, &line, |r, mut blur| {
        let src = wk.read(img, r)?;
        for (px, s) in blur.chunks_exact_mut(nc).zip(src.chunks_exact(nc)) {
            let a = if alpha { s[nc - 1] } else { 1.0 };
            if a <= 0.0 {
                px.iter_mut().for_each(|v| *v = 0.0);
                continue;
            }
            // the blur with transparent neighbours counting as copies of this pixel: b + c0 * (1 - b.alpha)
            let rest = if alpha { 1.0 - px[nc - 1] } else { 0.0 };
            let mut c0 = [0.0f32; 3];
            let mut bl = [0.0f32; 3];
            for c in 0..colour {
                c0[c] = s[c] / a;
                bl[c] = px[c] + c0[c] * rest;
            }
            let apply = th <= 0.0 || (luma(&c0[..colour]) - luma(&bl[..colour])).abs() > th;
            for c in 0..colour {
                px[c] = if apply { c0[c] + amt * (c0[c] - bl[c]) } else { c0[c] };
            }
            if alpha {
                px[nc - 1] = a;
            }
        }
        Ok(blur)
    })
}
