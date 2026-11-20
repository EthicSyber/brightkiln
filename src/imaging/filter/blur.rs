//! Gaussian and box blurs.

use super::line::Line;
use super::work::{check_reach, Work};
use super::{FilterOptions, Light};
use crate::imaging::math::exp;
use crate::imaging::{ImagingError, Raster};

/// The largest standard deviation (in pixels) blurred with an exact Gaussian kernel by [`BlurMethod::Auto`];
/// larger ones use a cascade of three extended box filters.
///
/// The exact kernel reaches ⌈3σ⌉ pixels each way (49 taps at the threshold). The cascade costs the same at any σ
/// and matches σ² exactly, but its shape differs slightly from a Gaussian (a peak error of about 1% of the
/// largest weight), so a blur whose σ crosses the threshold changes by a small, visible step; use
/// [`BlurMethod::Exact`] where that matters.
pub const GAUSSIAN_EXACT_MAX_SIGMA: f32 = 8.0;

/// How [`gaussian_blur`] filters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlurMethod {
    /// Exact up to [`GAUSSIAN_EXACT_MAX_SIGMA`], box cascade above it (the default).
    #[default]
    Auto,
    /// Always the exact Gaussian kernel (cost grows with σ).
    Exact,
    /// Always the box cascade.
    Boxes,
}

/// Options for [`gaussian_blur`].
#[derive(Clone, Debug, PartialEq)]
pub struct GaussianBlur {
    /// Standard deviation across, in pixels (0: no blur across). Default 1.
    pub sigma_x: f32,
    /// Standard deviation down, in pixels (0: no blur down). Default 1.
    pub sigma_y: f32,
    /// Exact kernel or box cascade.
    pub method: BlurMethod,
    /// Edge, light, dither, threads and cancellation.
    pub base: FilterOptions,
}

impl Default for GaussianBlur {
    fn default() -> Self {
        GaussianBlur::new(1.0)
    }
}

impl GaussianBlur {
    /// The same `sigma` both ways, other options at their defaults.
    pub fn new(sigma: f32) -> GaussianBlur {
        GaussianBlur { sigma_x: sigma, sigma_y: sigma, method: BlurMethod::Auto, base: FilterOptions::default() }
    }
}

/// Options for [`box_blur`].
#[derive(Clone, Debug, PartialEq, Default)]
pub struct BoxBlur {
    /// Radius across: each result averages `2 * radius_x + 1` pixels (0: no blur across).
    pub radius_x: u32,
    /// Radius down (0: no blur down).
    pub radius_y: u32,
    /// Edge, light, dither, threads and cancellation.
    pub base: FilterOptions,
}

fn linear(base: &FilterOptions) -> bool {
    base.light != Light::Stored
}

/// Blurs an image with a Gaussian of the given standard deviations, in linear light by default.
///
/// Alpha is filtered with colour, premultiplied, so the colour of transparent pixels never bleeds into their
/// neighbours. See [`GAUSSIAN_EXACT_MAX_SIGMA`] for how the filter is computed.
///
/// ```
/// use brightkiln::imaging::filter::{gaussian_blur, GaussianBlur};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let mut img = Raster::new(9, 9, PixelFormat::GREY8).unwrap();
/// img.set_pixel(4, 4, [1.0, 1.0, 1.0, 1.0]);
/// let out = gaussian_blur(&img, &GaussianBlur::new(1.0)).unwrap();
/// let px = out.to_bytes();
/// assert!(px[4 * 9 + 4] < 255 && px[4 * 9 + 3] > 0); // the dot spreads out
/// assert_eq!(px[4 * 9 + 3], px[4 * 9 + 5]); // evenly
/// ```
pub fn gaussian_blur(img: &Raster, o: &GaussianBlur) -> Result<Raster, ImagingError> {
    let lx = gaussian_line(o.sigma_x, o.method)?;
    let ly = gaussian_line(o.sigma_y, o.method)?;
    smooth(img, &lx, &ly, &o.base)
}

/// Blurs an image with a box (a plain average over a rectangle), in linear light by default.
///
/// ```
/// use brightkiln::imaging::filter::{box_blur, BoxBlur, FilterOptions, Light};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let img = Raster::from_bytes(5, 1, PixelFormat::GREY8, &[0, 0, 90, 0, 0]).unwrap();
/// let base = FilterOptions { light: Light::Stored, ..Default::default() };
/// let out = box_blur(&img, &BoxBlur { radius_x: 1, radius_y: 0, base }).unwrap();
/// assert_eq!(out.to_bytes(), vec![0, 30, 30, 30, 0]);
/// ```
pub fn box_blur(img: &Raster, o: &BoxBlur) -> Result<Raster, ImagingError> {
    let line = |r: u32| if r == 0 { Line::identity() } else { Line::Boxes { r: r as usize, alpha: 0.0, n: 1 } };
    smooth(img, &line(o.radius_x), &line(o.radius_y), &o.base)
}

/// A separable smoothing filter: alpha filtered with colour, colour divided by the filtered alpha.
pub(crate) fn smooth(img: &Raster, lx: &Line, ly: &Line, base: &FilterOptions) -> Result<Raster, ImagingError> {
    let wk = Work::new(img, base, linear(base))?;
    if wk.empty() {
        return wk.empty_result();
    }
    wk.separable(img, lx, ly, |_, mut v| {
        wk.unpremultiply(&mut v);
        Ok(v)
    })
}

/// The one-dimensional pass of a Gaussian blur with standard deviation `sigma`.
pub(crate) fn gaussian_line(sigma: f32, method: BlurMethod) -> Result<Line, ImagingError> {
    if !(sigma.is_finite() && sigma >= 0.0) {
        return Err(ImagingError::invalid("a blur's sigma is finite and not negative"));
    }
    if sigma == 0.0 {
        return Ok(Line::identity());
    }
    let s = sigma as f64;
    let exact = match method {
        BlurMethod::Exact => true,
        BlurMethod::Boxes => false,
        BlurMethod::Auto => sigma <= GAUSSIAN_EXACT_MAX_SIGMA,
    };
    if exact {
        let r = ((3.0 * s).ceil() as usize).max(1);
        check_reach(r)?;
        let w: Vec<f64> = (0..=2 * r)
            .map(|i| {
                let k = i as f64 - r as f64;
                exp(-(k * k) / (2.0 * s * s))
            })
            .collect();
        let sum: f64 = w.iter().sum();
        let taps = w.iter().map(|v| (v / sum) as f32).collect();
        return Ok(Line::Taps { taps, anchor: r });
    }
    let (r, alpha) = extended_box(s * s / 3.0);
    check_reach(3 * (r + 1))?;
    Ok(Line::Boxes { r, alpha, n: 3 })
}

/// The extended box (radius and end-tap weight) whose variance is exactly `v`.
pub(crate) fn extended_box(v: f64) -> (usize, f64) {
    let var = |r: usize| (r * (r + 1)) as f64 / 3.0;
    let mut r = ((0.5 * (12.0 * v + 1.0).sqrt() - 0.5).max(0.0)) as usize;
    while var(r + 1) <= v {
        r += 1;
    }
    while r > 0 && var(r) > v {
        r -= 1;
    }
    let rf = r as f64;
    let alpha = (2.0 * rf + 1.0) * (rf * (rf + 1.0) - 3.0 * v) / (6.0 * (v - (rf + 1.0) * (rf + 1.0)));
    (r, alpha.clamp(0.0, 1.0))
}
