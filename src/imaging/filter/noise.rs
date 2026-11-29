//! Seeded noise.

use super::work::{Src, Work};
use super::{FilterOptions, Light};
use crate::imaging::math::{cos_turns, ln};
use crate::imaging::ImagingError;
use crate::imaging::Raster;

/// The kind of noise [`add_noise`] adds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NoiseKind {
    /// Normally distributed, with this standard deviation (normalized units).
    Gaussian {
        /// Standard deviation.
        sigma: f32,
    },
    /// Evenly distributed in `-amount..amount`.
    Uniform {
        /// Half the spread.
        amount: f32,
    },
    /// Each value (or pixel, with [`AddNoise::monochrome`]) becomes 0 or 1 with probability `density`, either
    /// equally likely.
    SaltAndPepper {
        /// Share of values hit, 0..=1.
        density: f32,
    },
}

/// Options for [`add_noise`].
#[derive(Clone, Debug, PartialEq)]
pub struct AddNoise {
    /// The noise (default Gaussian with sigma 0.05).
    pub kind: NoiseKind,
    /// The seed: the same seed gives the same noise.
    pub seed: u64,
    /// One noise value per pixel for all colour channels (grain without colour) instead of one per channel.
    pub monochrome: bool,
    /// Add noise to alpha too (default: alpha is left alone).
    pub alpha: bool,
    /// Edge (unused), light (stored values under [`Light::Auto`]), dither, threads and cancellation.
    pub base: FilterOptions,
}

impl Default for AddNoise {
    fn default() -> Self {
        AddNoise {
            kind: NoiseKind::Gaussian { sigma: 0.05 },
            seed: 0,
            monochrome: false,
            alpha: false,
            base: FilterOptions::default(),
        }
    }
}

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A uniform value in 0..1 (53 bits) for one draw: it depends only on the seed, the pixel, the channel and the
/// draw number, never on tiles or threads.
pub(crate) fn uniform(seed: u64, x: u32, y: u32, channel: u32, draw: u32) -> f64 {
    let mut h = mix(seed.wrapping_add(0x9e37_79b9_7f4a_7c15));
    h = mix(h ^ ((y as u64) << 32 | x as u64));
    h = mix(h ^ ((channel as u64) << 32 | draw as u64));
    (h >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
}

/// Adds seeded noise. Each value is a pure function of the seed, the pixel's position and the channel, so the
/// result does not depend on tiles or threads, and a seed gives the same noise in later versions too.
///
/// Works on the stored values under [`Light::Auto`] (the usual look of grain). Fully transparent pixels are left
/// alone. Integer results clamp to 0..1; float results keep any value.
///
/// The generator is part of the format: for a draw, the 64-bit value is `mix(mix(mix(seed + 0x9e3779b97f4a7c15)
/// ^ (y << 32 | x)) ^ (channel << 32 | draw))` with SplitMix64's finalizer as `mix`, and its top 53 bits give
/// `u` in 0..1. Gaussian noise uses Box-Muller: `sqrt(-2 ln(1 - u0)) cos(2π u1)`. Uniform noise is
/// `(2 u0 - 1) amount`. Salt and pepper hits when `u0 < density` and gives 1 when `u1 < 0.5`. The channel is 0
/// for every colour channel when monochrome, and alpha is channel 3.
///
/// ```
/// use brightkiln::imaging::filter::{add_noise, AddNoise};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let mut img = Raster::new(32, 32, PixelFormat::RGB8).unwrap();
/// img.fill([0.5, 0.5, 0.5, 1.0]);
/// let a = add_noise(&img, &AddNoise { seed: 7, ..Default::default() }).unwrap();
/// let b = add_noise(&img, &AddNoise { seed: 7, ..Default::default() }).unwrap();
/// assert_eq!(a.to_bytes(), b.to_bytes());
/// assert_ne!(a.to_bytes(), img.to_bytes());
/// ```
pub fn add_noise(img: &Raster, o: &AddNoise) -> Result<Raster, ImagingError> {
    add_noise_at(img, o, (0, 0))
}

/// [`add_noise`] as if the image's top-left pixel were at `origin` of a larger image (the noise of each pixel is
/// that position's): what a filter run on part of a layer uses (0.34 2e). Origin `(0, 0)` is [`add_noise`].
pub(crate) fn add_noise_at(img: &Raster, o: &AddNoise, origin: (u32, u32)) -> Result<Raster, ImagingError> {
    let ok = match o.kind {
        NoiseKind::Gaussian { sigma } => sigma.is_finite() && sigma >= 0.0,
        NoiseKind::Uniform { amount } => amount.is_finite() && amount >= 0.0,
        NoiseKind::SaltAndPepper { density } => (0.0..=1.0).contains(&density),
    };
    if !ok {
        return Err(ImagingError::invalid("noise amounts are finite and not negative (density 0..=1)"));
    }
    let wk = Work::new(img, &o.base, o.base.light == Light::Linear)?;
    if wk.empty() {
        return wk.empty_result();
    }
    let (nc, alpha) = (wk.nc, wk.alpha);
    let colour = nc - alpha as usize;
    let seed = o.seed;
    wk.output(|r| {
        let mut v = wk.read_straight(Src::Image(img), r)?;
        for (i, px) in v.chunks_exact_mut(nc).enumerate() {
            let (x, y) = (r.x as u32 + (i % r.w as usize) as u32, r.y as u32 + (i / r.w as usize) as u32);
            let (x, y) = (x.wrapping_add(origin.0), y.wrapping_add(origin.1));
            if alpha && px[nc - 1] == 0.0 {
                continue;
            }
            for (c, val) in px.iter_mut().enumerate() {
                let is_alpha = alpha && c == colour;
                if is_alpha && !o.alpha {
                    continue;
                }
                let ch = if is_alpha {
                    3
                } else if o.monochrome {
                    0
                } else {
                    c as u32
                };
                let u0 = uniform(seed, x, y, ch, 0);
                match o.kind {
                    NoiseKind::Gaussian { sigma } => {
                        let u1 = uniform(seed, x, y, ch, 1);
                        let z = (-2.0 * ln(1.0 - u0)).sqrt() * cos_turns(u1);
                        *val += (z * sigma as f64) as f32;
                    }
                    NoiseKind::Uniform { amount } => *val += ((2.0 * u0 - 1.0) * amount as f64) as f32,
                    NoiseKind::SaltAndPepper { density } => {
                        if u0 < density as f64 {
                            *val = if uniform(seed, x, y, ch, 1) < 0.5 { 1.0 } else { 0.0 };
                        }
                    }
                }
            }
        }
        Ok(v)
    })
}
