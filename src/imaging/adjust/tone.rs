//! Tone adjustments: brightness and contrast, exposure, gamma, levels, curves, invert, threshold and posterize.

use super::engine::{luma3, run, Ch, PointOp};
use super::{finite, AdjustOptions};
use crate::imaging::math::{exp, pow};
use crate::imaging::{ImagingError, Raster};

/// `sign(v)·|v|^p`, `p` a finite exponent.
pub(crate) fn spow(v: f32, p: f64) -> f32 {
    if p == 1.0 || v.is_nan() {
        return v;
    }
    let m = pow(v.abs() as f64, p) as f32;
    if v < 0.0 {
        -m
    } else {
        m
    }
}

/// Options for [`brightness_contrast`].
#[derive(Clone, Debug, PartialEq)]
pub struct BrightnessContrast {
    /// Added to every colour value (default 0).
    pub brightness: f32,
    /// Factor on the distance from `pivot` (default 1; 0 gives flat `pivot` grey, 2 doubles contrast).
    pub contrast: f32,
    /// The value contrast turns around (default 0.5).
    pub pivot: f32,
    /// Light (stored values under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

impl Default for BrightnessContrast {
    fn default() -> Self {
        BrightnessContrast { brightness: 0.0, contrast: 1.0, pivot: 0.5, base: AdjustOptions::default() }
    }
}

struct Bc(f32, f32, f32);

impl PointOp for Bc {
    fn channelwise(&self) -> bool {
        true
    }
    fn chan(&self, ch: Ch, v: f32) -> f32 {
        if ch == Ch::Alpha {
            v
        } else {
            (v - self.2) * self.1 + self.2 + self.0
        }
    }
}

/// Brightness and contrast: `v' = (v − pivot)·contrast + pivot + brightness` on each colour value, on the stored
/// values by default. Alpha is kept. Brightness 0 with contrast 1 gives an exact copy.
///
/// ```
/// use brightkiln::imaging::adjust::{brightness_contrast, BrightnessContrast};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let img = Raster::from_bytes(1, 1, PixelFormat::RGB8, &[51, 102, 204]).unwrap();
/// let o = BrightnessContrast { contrast: 2.0, brightness: 0.1, ..Default::default() };
/// // (0.2 − 0.5)·2 + 0.5 + 0.1 = 0, (0.4 − 0.5)·2 + 0.6 = 0.4, (0.8 − 0.5)·2 + 0.6 = 1.2 (clamped)
/// assert_eq!(brightness_contrast(&img, &o).unwrap().to_bytes(), vec![0, 102, 255]);
/// ```
pub fn brightness_contrast(img: &Raster, o: &BrightnessContrast) -> Result<Raster, ImagingError> {
    if !finite(&[o.brightness, o.contrast, o.pivot]) {
        return Err(ImagingError::invalid("brightness, contrast and pivot are finite"));
    }
    if o.brightness == 0.0 && o.contrast == 1.0 {
        return Ok(img.clone());
    }
    run(img, &o.base, false, &Bc(o.brightness, o.contrast, o.pivot))
}

/// Options for [`exposure`].
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Exposure {
    /// Stops: each one doubles the light (default 0).
    pub stops: f32,
    /// Added after scaling (default 0), in the working light.
    pub offset: f32,
    /// Light (linear light under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

struct Scale(f32, f32);

impl PointOp for Scale {
    fn channelwise(&self) -> bool {
        true
    }
    fn chan(&self, ch: Ch, v: f32) -> f32 {
        if ch == Ch::Alpha {
            v
        } else {
            v * self.0 + self.1
        }
    }
}

/// Exposure: `v' = v·2^stops + offset` on each colour value, in linear light by default (as a camera's
/// exposure works). `2^stops` is computed once, in f64, by the crate's own deterministic `exp`. Zero stops and
/// offset give an exact copy.
///
/// ```
/// use brightkiln::imaging::adjust::{exposure, Exposure};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let mut img = Raster::new(2, 2, PixelFormat::RGBA_F32).unwrap();
/// img.fill([0.1, 0.2, 0.4, 1.0]);
/// let out = exposure(&img, &Exposure { stops: 1.0, ..Default::default() }).unwrap();
/// assert_eq!(out.get_pixel(0, 0).unwrap(), [0.2, 0.4, 0.8, 1.0]);
/// ```
pub fn exposure(img: &Raster, o: &Exposure) -> Result<Raster, ImagingError> {
    if !finite(&[o.stops, o.offset]) {
        return Err(ImagingError::invalid("exposure stops and offset are finite"));
    }
    if o.stops == 0.0 && o.offset == 0.0 {
        return Ok(img.clone());
    }
    let k = exp(o.stops as f64 * std::f64::consts::LN_2) as f32;
    run(img, &o.base, true, &Scale(k, o.offset))
}

/// Options for [`gamma`].
#[derive(Clone, Debug, PartialEq)]
pub struct Gamma {
    /// The gamma, above 0 (default 1). Above 1 brightens the midtones.
    pub gamma: f32,
    /// Light (stored values under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

impl Default for Gamma {
    fn default() -> Self {
        Gamma { gamma: 1.0, base: AdjustOptions::default() }
    }
}

struct Pow(f64);

impl PointOp for Pow {
    fn channelwise(&self) -> bool {
        true
    }
    fn chan(&self, ch: Ch, v: f32) -> f32 {
        if ch == Ch::Alpha {
            v
        } else {
            spow(v, self.0)
        }
    }
}

/// Gamma: `v' = sign(v)·|v|^(1/gamma)` on each colour value, on the stored values by default. Gamma 1 gives an
/// exact copy.
pub fn gamma(img: &Raster, o: &Gamma) -> Result<Raster, ImagingError> {
    if !(o.gamma.is_finite() && o.gamma > 0.0) {
        return Err(ImagingError::invalid("gamma is finite and above 0"));
    }
    if o.gamma == 1.0 {
        return Ok(img.clone());
    }
    run(img, &o.base, false, &Pow(1.0 / o.gamma as f64))
}

/// One channel's levels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    /// The input value that becomes `out_black` (default 0).
    pub in_black: f32,
    /// The input value that becomes `out_white` (default 1).
    pub in_white: f32,
    /// The midtone gamma (default 1; above 1 brightens).
    pub gamma: f32,
    /// The output for `in_black` (default 0).
    pub out_black: f32,
    /// The output for `in_white` (default 1).
    pub out_white: f32,
}

impl Default for Level {
    fn default() -> Self {
        Level { in_black: 0.0, in_white: 1.0, gamma: 1.0, out_black: 0.0, out_white: 1.0 }
    }
}

impl Level {
    /// Whether this level changes nothing (the default).
    pub fn is_identity(&self) -> bool {
        *self == Level::default()
    }

    pub(crate) fn valid(&self) -> bool {
        finite(&[self.in_black, self.in_white, self.gamma, self.out_black, self.out_white])
            && self.in_black != self.in_white
            && self.gamma > 0.0
    }

    fn apply(&self, v: f32, clip: bool) -> f32 {
        if self.is_identity() {
            return v;
        }
        let mut t = (v - self.in_black) / (self.in_white - self.in_black);
        if clip {
            t = t.clamp(0.0, 1.0);
        }
        t = spow(t, 1.0 / self.gamma as f64);
        self.out_black + t * (self.out_white - self.out_black)
    }
}

/// Options for [`levels`].
#[derive(Clone, Debug, PartialEq)]
pub struct Levels {
    /// Applied to every colour channel, after its own level (default identity).
    pub master: Level,
    /// Red (colour images only; default identity).
    pub red: Level,
    /// Green (colour images only; default identity).
    pub green: Level,
    /// Blue (colour images only; default identity).
    pub blue: Level,
    /// Alpha (default identity).
    pub alpha: Level,
    /// Clamp the normalized input to 0..1 before the gamma (default true), as levels usually do; without it, values
    /// outside the input range extend the line.
    pub clip: bool,
    /// Light (stored values under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

impl Default for Levels {
    fn default() -> Self {
        Levels {
            master: Level::default(),
            red: Level::default(),
            green: Level::default(),
            blue: Level::default(),
            alpha: Level::default(),
            clip: true,
            base: AdjustOptions::default(),
        }
    }
}

impl Levels {
    fn all(&self) -> [&Level; 5] {
        [&self.master, &self.red, &self.green, &self.blue, &self.alpha]
    }
}

struct LevelsOp<'a>(&'a Levels);

impl PointOp for LevelsOp<'_> {
    fn channelwise(&self) -> bool {
        true
    }
    fn chan(&self, ch: Ch, v: f32) -> f32 {
        let l = self.0;
        let own = match ch {
            Ch::Grey => None,
            Ch::Red => Some(&l.red),
            Ch::Green => Some(&l.green),
            Ch::Blue => Some(&l.blue),
            Ch::Alpha => return l.alpha.apply(v, l.clip),
        };
        let v = own.map_or(v, |o| o.apply(v, l.clip));
        l.master.apply(v, l.clip)
    }
}

/// Levels: for each colour value its channel's level (colour images), then the master level; alpha through the
/// alpha level. A level maps `t = (v − in_black)/(in_white − in_black)`, clamped to 0..1 when `clip`, then
/// `t = sign(t)·|t|^(1/gamma)` and `v' = out_black + t·(out_white − out_black)`. A level left at the identity
/// is skipped, so identity levels (all five) give an exact copy, without clipping. On the stored values by
/// default.
///
/// ```
/// use brightkiln::imaging::adjust::{levels, Level, Levels};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let mut img = Raster::new(2, 1, PixelFormat::GREY8).unwrap();
/// img.set_pixel(0, 0, [0.2, 0.2, 0.2, 1.0]);
/// img.set_pixel(1, 0, [0.6, 0.6, 0.6, 1.0]);
/// let o = Levels { master: Level { in_black: 0.2, in_white: 0.6, ..Default::default() }, ..Default::default() };
/// assert_eq!(levels(&img, &o).unwrap().to_bytes(), vec![0, 255]);
/// ```
pub fn levels(img: &Raster, o: &Levels) -> Result<Raster, ImagingError> {
    if !o.all().iter().all(|l| l.valid()) {
        return Err(ImagingError::invalid("levels are finite, in_black differs from in_white and gamma is above 0"));
    }
    if o.all().iter().all(|l| l.is_identity()) {
        return Ok(img.clone());
    }
    run(img, &o.base, false, &LevelsOp(o))
}

/// A monotone curve through control points.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    /// Control points `[x, y]`, at least two, x strictly increasing (default `[[0, 0], [1, 1]]`, the identity).
    pub points: Vec<[f32; 2]>,
}

impl Default for Curve {
    fn default() -> Self {
        Curve { points: vec![[0.0, 0.0], [1.0, 1.0]] }
    }
}

impl Curve {
    /// A curve through `points`.
    pub fn new(points: Vec<[f32; 2]>) -> Curve {
        Curve { points }
    }

    /// Whether the curve is the identity: every point has `x == y`.
    pub fn is_identity(&self) -> bool {
        self.points.iter().all(|p| p[0] == p[1])
    }

    pub(crate) fn valid(&self) -> bool {
        self.points.len() >= 2
            && self.points.iter().all(|p| p[0].is_finite() && p[1].is_finite())
            && self.points.windows(2).all(|w| w[0][0] < w[1][0])
    }

    /// The curve's value at `x` (the definition [`curves`] applies).
    pub fn eval(&self, x: f32) -> Result<f32, ImagingError> {
        if !self.valid() {
            return Err(curve_error());
        }
        Ok(Spline::new(self).eval(x))
    }
}

fn curve_error() -> ImagingError {
    ImagingError::invalid("a curve has at least two finite points with x strictly increasing")
}

/// A prepared monotone cubic (Fritsch–Carlson tangents), in f64.
pub(crate) struct Spline {
    x: Vec<f64>,
    y: Vec<f64>,
    m: Vec<f64>,
    identity: bool,
}

impl Spline {
    pub(crate) fn new(c: &Curve) -> Spline {
        let x: Vec<f64> = c.points.iter().map(|p| p[0] as f64).collect();
        let y: Vec<f64> = c.points.iter().map(|p| p[1] as f64).collect();
        let n = x.len();
        let d: Vec<f64> = (0..n - 1).map(|k| (y[k + 1] - y[k]) / (x[k + 1] - x[k])).collect();
        let mut m = vec![0.0; n];
        m[0] = d[0];
        m[n - 1] = d[n - 2];
        for k in 1..n - 1 {
            m[k] = if d[k - 1] * d[k] <= 0.0 { 0.0 } else { (d[k - 1] + d[k]) / 2.0 };
        }
        for (k, &dk) in d.iter().enumerate() {
            if dk == 0.0 {
                m[k] = 0.0;
                m[k + 1] = 0.0;
                continue;
            }
            let (a, b) = (m[k] / dk, m[k + 1] / dk);
            let s = a * a + b * b;
            if s > 9.0 {
                let t = 3.0 / s.sqrt();
                m[k] = t * a * dk;
                m[k + 1] = t * b * dk;
            }
        }
        Spline { x, y, m, identity: c.is_identity() }
    }

    pub(crate) fn eval(&self, v: f32) -> f32 {
        if self.identity || v.is_nan() {
            return v;
        }
        let (x, y, m) = (&self.x, &self.y, &self.m);
        let n = x.len();
        let t = v as f64;
        if t <= x[0] {
            return (y[0] + m[0] * (t - x[0])) as f32;
        }
        if t >= x[n - 1] {
            return (y[n - 1] + m[n - 1] * (t - x[n - 1])) as f32;
        }
        let k = x.partition_point(|&xk| xk <= t) - 1;
        let h = x[k + 1] - x[k];
        let s = (t - x[k]) / h;
        let (s2, s3) = (s * s, s * s * s);
        let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
        let h10 = s3 - 2.0 * s2 + s;
        let h01 = -2.0 * s3 + 3.0 * s2;
        let h11 = s3 - s2;
        (h00 * y[k] + h10 * h * m[k] + h01 * y[k + 1] + h11 * h * m[k + 1]) as f32
    }
}

/// Options for [`curves`].
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Curves {
    /// Applied to every colour channel, after its own curve (default identity).
    pub master: Curve,
    /// Red (colour images only).
    pub red: Curve,
    /// Green (colour images only).
    pub green: Curve,
    /// Blue (colour images only).
    pub blue: Curve,
    /// Alpha.
    pub alpha: Curve,
    /// Light (stored values under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

struct CurvesOp([Spline; 5]);

impl PointOp for CurvesOp {
    fn channelwise(&self) -> bool {
        true
    }
    fn chan(&self, ch: Ch, v: f32) -> f32 {
        let s = &self.0;
        let v = match ch {
            Ch::Grey => v,
            Ch::Red => s[1].eval(v),
            Ch::Green => s[2].eval(v),
            Ch::Blue => s[3].eval(v),
            Ch::Alpha => return s[4].eval(v),
        };
        s[0].eval(v)
    }
}

/// Curves: for each colour value its channel's curve (colour images), then the master curve; alpha through the
/// alpha curve. A curve is the monotone cubic Hermite spline through its points with Fritsch–Carlson tangents
/// (secant `d_k` between points; end tangents the end secants; inner tangents 0 where the secants change sign,
/// otherwise their mean; then where `a = m_k/d_k`, `b = m_k+1/d_k` give `a² + b² > 9`, both scaled by
/// `3/√(a² + b²)`; a flat segment gets flat tangents), continued as straight lines along the end tangents
/// beyond the first and last points. Evaluated in f64. On the stored values by default; 8- and 16-bit images use
/// exact per-code tables. Identity curves (every point on `y = x`) give an exact copy.
///
/// ```
/// use brightkiln::imaging::adjust::{curves, Curve, Curves};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let img = Raster::from_bytes(3, 1, PixelFormat::GREY8, &[0, 51, 255]).unwrap();
/// let o = Curves { master: Curve::new(vec![[0.0, 0.0], [0.2, 0.4], [1.0, 1.0]]), ..Default::default() };
/// assert_eq!(curves(&img, &o).unwrap().to_bytes(), vec![0, 102, 255]); // the points are kept
/// ```
pub fn curves(img: &Raster, o: &Curves) -> Result<Raster, ImagingError> {
    let all = [&o.master, &o.red, &o.green, &o.blue, &o.alpha];
    if !all.iter().all(|c| c.valid()) {
        return Err(curve_error());
    }
    if all.iter().all(|c| c.is_identity()) {
        return Ok(img.clone());
    }
    let op = CurvesOp(all.map(Spline::new));
    run(img, &o.base, false, &op)
}

struct InvertOp;

impl PointOp for InvertOp {
    fn channelwise(&self) -> bool {
        true
    }
    fn chan(&self, ch: Ch, v: f32) -> f32 {
        if ch == Ch::Alpha {
            v
        } else {
            1.0 - v
        }
    }
}

/// Inverts colour: `v' = 1 − v`, on the stored values by default (a negative as the eye sees it). Alpha is kept.
/// On the stored values of 8- and 16-bit images inverting twice gives the input back exactly.
pub fn invert(img: &Raster, base: &AdjustOptions) -> Result<Raster, ImagingError> {
    run(img, base, false, &InvertOp)
}

/// Options for [`threshold`].
#[derive(Clone, Debug, PartialEq)]
pub struct Threshold {
    /// Values at or above it become 1, below it 0 (default 0.5).
    pub level: f32,
    /// Threshold each colour channel on its own (default false: the pixel's Rec. 709 luma decides, and every
    /// colour channel becomes 0 or 1 together).
    pub per_channel: bool,
    /// Light (stored values under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

impl Default for Threshold {
    fn default() -> Self {
        Threshold { level: 0.5, per_channel: false, base: AdjustOptions::default() }
    }
}

struct ThresholdOp(f32, bool);

impl PointOp for ThresholdOp {
    fn channelwise(&self) -> bool {
        self.1
    }
    fn chan(&self, ch: Ch, v: f32) -> f32 {
        if ch == Ch::Alpha {
            v
        } else if v >= self.0 {
            1.0
        } else {
            0.0
        }
    }
    fn pixel(&self, px: &mut [f32], colour: usize, alpha: bool) {
        if self.1 || colour == 1 {
            for v in &mut px[..colour] {
                *v = self.chan(Ch::Red, *v);
            }
            let _ = alpha;
            return;
        }
        let y = if luma3(px) >= self.0 { 1.0 } else { 0.0 };
        px[..3].fill(y);
    }
}

/// Threshold: colour becomes 1 where the value (or, unless `per_channel`, the Rec. 709 luma of the pixel's
/// colour) is at or above `level`, otherwise 0 (NaN gives 0). On the stored values by default. Alpha is kept.
pub fn threshold(img: &Raster, o: &Threshold) -> Result<Raster, ImagingError> {
    if !o.level.is_finite() {
        return Err(ImagingError::invalid("the threshold level is finite"));
    }
    run(img, &o.base, false, &ThresholdOp(o.level, o.per_channel))
}

/// Options for [`posterize`].
#[derive(Clone, Debug, PartialEq)]
pub struct Posterize {
    /// Levels per channel, 2..=65536 (default 4).
    pub levels: u32,
    /// Light (stored values under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

impl Default for Posterize {
    fn default() -> Self {
        Posterize { levels: 4, base: AdjustOptions::default() }
    }
}

struct PosterizeOp(f32);

impl PointOp for PosterizeOp {
    fn channelwise(&self) -> bool {
        true
    }
    fn chan(&self, ch: Ch, v: f32) -> f32 {
        if ch == Ch::Alpha || v.is_nan() {
            v
        } else {
            (v.clamp(0.0, 1.0) * self.0 + 0.5).floor() / self.0
        }
    }
}

/// Posterize: each colour value to the nearest of `levels` evenly spaced values,
/// `v' = floor(clamp(v, 0, 1)·(n − 1) + 0.5)/(n − 1)`. On the stored values by default. Alpha is kept.
pub fn posterize(img: &Raster, o: &Posterize) -> Result<Raster, ImagingError> {
    if !(2..=65536).contains(&o.levels) {
        return Err(ImagingError::invalid("posterize levels are 2..=65536"));
    }
    run(img, &o.base, false, &PosterizeOp((o.levels - 1) as f32))
}
