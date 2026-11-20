//! Colour adjustments: hue / saturation / lightness, vibrance, colour balance, white balance, greyscale and the
//! channel mixer.

use super::engine::{luma3, run, Ch, PointOp, W709};
use super::{finite, AdjustOptions};
use crate::imaging::{ImagingError, Raster};

/// Options for [`hsl`].
#[derive(Clone, Debug, PartialEq)]
pub struct Hsl {
    /// Hue rotation in degrees (default 0; positive turns red towards yellow).
    pub hue: f32,
    /// Saturation factor, at least 0 (default 1; 0 gives grey).
    pub saturation: f32,
    /// Lightness, −1..=1 (default 0): below 0 scales lightness towards black, above 0 moves it towards white.
    pub lightness: f32,
    /// Light (stored values under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

impl Default for Hsl {
    fn default() -> Self {
        Hsl { hue: 0.0, saturation: 1.0, lightness: 0.0, base: AdjustOptions::default() }
    }
}

/// Hexcone HSL of colour in 0..1: hue in 0..1 (turns), saturation, lightness.
pub(crate) fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

/// Colour from hexcone HSL (hue in turns, 0..1).
pub(crate) fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h * 6.0;
    let x = c * (1.0 - ((hp - 2.0 * (hp / 2.0).floor()) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (hp.floor() as i32).clamp(0, 5) {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

fn lighten(l: f32, by: f32) -> f32 {
    if by < 0.0 {
        l * (1.0 + by)
    } else {
        l + (1.0 - l) * by
    }
}

struct HslOp {
    turn: f32,
    sat: f32,
    light: f32,
}

impl PointOp for HslOp {
    fn pixel(&self, px: &mut [f32], colour: usize, _alpha: bool) {
        if colour == 1 {
            px[0] = lighten(px[0].clamp(0.0, 1.0), self.light);
            return;
        }
        let (h, s, l) = rgb_to_hsl(px[0].clamp(0.0, 1.0), px[1].clamp(0.0, 1.0), px[2].clamp(0.0, 1.0));
        let h = (h + self.turn).rem_euclid(1.0);
        let s = (s * self.sat).clamp(0.0, 1.0);
        let l = lighten(l, self.light);
        px[..3].copy_from_slice(&hsl_to_rgb(h, s, l));
    }
}

/// Hue, saturation and lightness in the hexcone HSL model, on the stored values by default. Colour is clamped to
/// 0..1 first; hue turns by `hue/360` (wrapping), saturation is multiplied by `saturation` (clamped to 0..1) and
/// lightness moves as [`Hsl::lightness`] says. Grey images take only the lightness. Alpha is kept. Hue 0 (or a
/// whole number of turns), saturation 1 and lightness 0 give an exact copy.
///
/// ```
/// use brightkiln::imaging::adjust::{hsl, Hsl};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let img = Raster::from_bytes(1, 1, PixelFormat::RGB8, &[255, 0, 0]).unwrap();
/// let out = hsl(&img, &Hsl { hue: 120.0, ..Default::default() }).unwrap();
/// assert_eq!(out.to_bytes(), vec![0, 255, 0]);
/// ```
pub fn hsl(img: &Raster, o: &Hsl) -> Result<Raster, ImagingError> {
    if !finite(&[o.hue, o.saturation, o.lightness]) || o.saturation < 0.0 || !(-1.0..=1.0).contains(&o.lightness) {
        return Err(ImagingError::invalid("hue is finite, saturation at least 0 and lightness -1..=1"));
    }
    let turn = (o.hue as f64 / 360.0).rem_euclid(1.0) as f32;
    if turn == 0.0 && o.saturation == 1.0 && o.lightness == 0.0 {
        return Ok(img.clone());
    }
    run(img, &o.base, false, &HslOp { turn, sat: o.saturation, light: o.lightness })
}

/// Options for [`vibrance`].
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Vibrance {
    /// −1..=1 (default 0): how much to raise (or lower) the saturation of colours that are not yet saturated.
    pub amount: f32,
    /// Light (stored values under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

struct VibranceOp(f32);

impl PointOp for VibranceOp {
    fn pixel(&self, px: &mut [f32], colour: usize, _alpha: bool) {
        if colour == 1 {
            return;
        }
        let y = luma3(px);
        let s = (px[0].max(px[1]).max(px[2]) - px[0].min(px[1]).min(px[2])).clamp(0.0, 1.0);
        let k = 1.0 + self.0 * (1.0 - s);
        for c in &mut px[..3] {
            *c = y + (*c - y) * k;
        }
    }
}

/// Vibrance: saturation scaled more for muted colours. With `Y` the Rec. 709 luma and `S = max − min` of the
/// colour (clamped to 0..1), `k = 1 + amount·(1 − S)` and `C' = Y + (C − Y)·k`. On the stored values by default.
/// Grey images and amount 0 give an exact copy. Alpha is kept.
pub fn vibrance(img: &Raster, o: &Vibrance) -> Result<Raster, ImagingError> {
    if !(-1.0..=1.0).contains(&o.amount) {
        return Err(ImagingError::invalid("vibrance is -1..=1"));
    }
    if o.amount == 0.0 || !img.format().mode.has_color() {
        return Ok(img.clone());
    }
    run(img, &o.base, false, &VibranceOp(o.amount))
}

/// Options for [`color_balance`]. Each shift is `[red, green, blue]`, each −1..=1: positive red is away from cyan,
/// positive green from magenta, positive blue from yellow.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorBalance {
    /// Shift of the shadows (default 0).
    pub shadows: [f32; 3],
    /// Shift of the midtones (default 0).
    pub midtones: [f32; 3],
    /// Shift of the highlights (default 0).
    pub highlights: [f32; 3],
    /// Keep each pixel's Rec. 709 luma (default true).
    pub preserve_luminosity: bool,
    /// Light (stored values under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

impl Default for ColorBalance {
    fn default() -> Self {
        ColorBalance {
            shadows: [0.0; 3],
            midtones: [0.0; 3],
            highlights: [0.0; 3],
            preserve_luminosity: true,
            base: AdjustOptions::default(),
        }
    }
}

struct BalanceOp<'a>(&'a ColorBalance);

impl PointOp for BalanceOp<'_> {
    fn pixel(&self, px: &mut [f32], colour: usize, _alpha: bool) {
        let o = self.0;
        let y = if colour == 1 { px[0] } else { luma3(px) };
        let t = y.clamp(0.0, 1.0);
        let (ws, wh) = ((1.0 - t) * (1.0 - t), t * t);
        let wm = 2.0 * t * (1.0 - t);
        let shift: [f32; 3] = std::array::from_fn(|c| ws * o.shadows[c] + wm * o.midtones[c] + wh * o.highlights[c]);
        if colour == 1 {
            if !o.preserve_luminosity {
                px[0] += luma3(&shift);
            }
            return;
        }
        for (c, s) in px[..3].iter_mut().zip(shift) {
            *c += s;
        }
        if o.preserve_luminosity {
            let d = y - luma3(px);
            for c in &mut px[..3] {
                *c += d;
            }
        }
    }
}

/// Colour balance: with `t` the pixel's Rec. 709 luma clamped to 0..1, the weights `(1 − t)²` (shadows),
/// `2t(1 − t)` (midtones) and `t²` (highlights) mix the three shifts, which are added to the colour; with
/// `preserve_luminosity` the luma lost or gained is then added back to every channel. Grey images take the luma
/// of the shift (none with `preserve_luminosity`). On the stored values by default; zero shifts give an exact
/// copy. Alpha is kept.
pub fn color_balance(img: &Raster, o: &ColorBalance) -> Result<Raster, ImagingError> {
    let all: Vec<f32> = o.shadows.iter().chain(&o.midtones).chain(&o.highlights).copied().collect();
    if !all.iter().all(|v| (-1.0..=1.0).contains(v)) {
        return Err(ImagingError::invalid("colour balance shifts are -1..=1"));
    }
    if all.iter().all(|&v| v == 0.0) || (!img.format().mode.has_color() && o.preserve_luminosity) {
        return Ok(img.clone());
    }
    run(img, &o.base, false, &BalanceOp(o))
}

/// Options for [`white_balance`].
#[derive(Clone, Debug, PartialEq)]
pub struct WhiteBalance {
    /// The colour temperature of the light the image was taken under, in kelvin, 1667..=25000 (default 6504).
    pub temperature: f32,
    /// The temperature it is corrected to (default 6504, close to D65).
    pub target: f32,
    /// Tint, −1..=1 (default 0): above 0 takes green out (towards magenta), below 0 adds it.
    pub tint: f32,
    /// Gains on linear red, green and blue to use instead of the temperatures (default none), for example from a
    /// picked grey: `gains = grey / grey's luma`.
    pub gains: Option<[f32; 3]>,
    /// Light (linear light under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

impl Default for WhiteBalance {
    fn default() -> Self {
        WhiteBalance { temperature: 6504.0, target: 6504.0, tint: 0.0, gains: None, base: AdjustOptions::default() }
    }
}

/// The CIE 1931 chromaticity of a Planckian light at `t` kelvin (Kim et al.'s cubic fit, 1667–25000 K).
pub fn planckian_xy(t: f64) -> [f64; 2] {
    let (t2, t3) = (t * t, t * t * t);
    let x = if t <= 4000.0 {
        -0.2661239e9 / t3 - 0.2343589e6 / t2 + 0.8776956e3 / t + 0.179910
    } else {
        -3.0258469e9 / t3 + 2.1070379e6 / t2 + 0.2226347e3 / t + 0.240390
    };
    let (x2, x3) = (x * x, x * x * x);
    let y = if t <= 2222.0 {
        -1.1063814 * x3 - 1.34811020 * x2 + 2.18555832 * x - 0.20219683
    } else if t <= 4000.0 {
        -0.9549476 * x3 - 1.37418593 * x2 + 2.09137015 * x - 0.16748867
    } else {
        3.0817580 * x3 - 5.87338670 * x2 + 3.75112997 * x - 0.37001483
    };
    [x, y]
}

/// Linear sRGB of the white with chromaticity `xy` and luminance 1.
fn white_rgb([x, y]: [f64; 2]) -> [f64; 3] {
    let (xx, yy, zz) = (x / y, 1.0, (1.0 - x - y) / y);
    [
        3.2404542 * xx - 1.5371385 * yy - 0.4985314 * zz,
        -0.9692660 * xx + 1.8760108 * yy + 0.0415560 * zz,
        0.0556434 * xx - 0.2040259 * yy + 1.0572252 * zz,
    ]
}

impl WhiteBalance {
    /// The gains [`white_balance`] applies to linear red, green and blue.
    pub fn effective_gains(&self) -> Result<[f32; 3], ImagingError> {
        let range = 1667.0..=25000.0;
        if !(range.contains(&self.temperature) && range.contains(&self.target) && (-1.0..=1.0).contains(&self.tint)) {
            return Err(ImagingError::invalid("white balance temperatures are 1667..=25000 K and tint -1..=1"));
        }
        let mut g = match self.gains {
            Some(g) if finite(&g) && g.iter().all(|&v| v >= 0.0) => g.map(|v| v as f64),
            Some(_) => return Err(ImagingError::invalid("white balance gains are finite and not negative")),
            None if self.temperature == self.target => [1.0; 3],
            None => {
                let s = white_rgb(planckian_xy(self.temperature as f64));
                let t = white_rgb(planckian_xy(self.target as f64));
                let g: [f64; 3] = std::array::from_fn(|c| t[c] / s[c]);
                let y: f64 = (0..3).map(|c| W709[c] as f64 * g[c]).sum();
                g.map(|v| v / y)
            }
        };
        g[1] *= 1.0 - 0.5 * self.tint as f64;
        Ok(g.map(|v| v as f32))
    }
}

struct Gains([f32; 3], f32);

impl PointOp for Gains {
    fn channelwise(&self) -> bool {
        true
    }
    fn chan(&self, ch: Ch, v: f32) -> f32 {
        match ch {
            Ch::Grey => v * self.1,
            Ch::Red => v * self.0[0],
            Ch::Green => v * self.0[1],
            Ch::Blue => v * self.0[2],
            Ch::Alpha => v,
        }
    }
}

/// White balance: colour multiplied by per-channel gains, in linear light by default (light mixes linearly).
/// Without [`WhiteBalance::gains`], each temperature's white is found on the Planckian locus
/// ([`planckian_xy`]), taken to linear sRGB (XYZ with Y = 1 through the sRGB matrix), and the gains are
/// `target / scene`, divided by their Rec. 709 luma so brightness is kept; the tint then scales green by
/// `1 − tint/2`. Grey images are multiplied by the gains' luma. Equal temperatures (or unit gains) with no tint give
/// an exact copy. Alpha is kept.
///
/// ```
/// use brightkiln::imaging::adjust::{white_balance, WhiteBalance};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let mut img = Raster::new(1, 1, PixelFormat::RGBA_F32).unwrap();
/// img.fill([0.5, 0.5, 0.5, 1.0]);
/// // taken under tungsten light: the correction cools it
/// let out = white_balance(&img, &WhiteBalance { temperature: 3200.0, ..Default::default() }).unwrap();
/// let p = out.get_pixel(0, 0).unwrap();
/// assert!(p[2] > p[0]);
/// ```
pub fn white_balance(img: &Raster, o: &WhiteBalance) -> Result<Raster, ImagingError> {
    let g = o.effective_gains()?;
    if g == [1.0; 3] {
        return Ok(img.clone());
    }
    run(img, &o.base, true, &Gains(g, luma3(&g)))
}

/// Options for [`greyscale`].
#[derive(Clone, Debug, PartialEq)]
pub struct Greyscale {
    /// Weights of red, green and blue (default Rec. 709: 0.2126, 0.7152, 0.0722).
    pub weights: [f32; 3],
    /// Light (stored values under [`Light::Auto`](crate::imaging::filter::Light::Auto), as
    /// [`Raster::convert`] makes grey), dither, threads, cancel.
    pub base: AdjustOptions,
}

impl Default for Greyscale {
    fn default() -> Self {
        Greyscale { weights: W709, base: AdjustOptions::default() }
    }
}

struct GreyOp([f32; 3]);

impl PointOp for GreyOp {
    fn pixel(&self, px: &mut [f32], colour: usize, _alpha: bool) {
        if colour == 3 {
            let w = self.0;
            let y = w[0] * px[0] + w[1] * px[1] + w[2] * px[2];
            px[..3].fill(y);
        }
    }
}

/// Greyscale: every colour channel becomes `w_r·R + w_g·G + w_b·B`; the format is kept (use
/// [`Raster::convert`] for a grey mode). On the stored values by default. Grey images give an exact copy.
/// Alpha is kept.
pub fn greyscale(img: &Raster, o: &Greyscale) -> Result<Raster, ImagingError> {
    if !finite(&o.weights) {
        return Err(ImagingError::invalid("greyscale weights are finite"));
    }
    if !img.format().mode.has_color() {
        return Ok(img.clone());
    }
    run(img, &o.base, false, &GreyOp(o.weights))
}

/// Options for [`channel_mixer`].
#[derive(Clone, Debug, PartialEq)]
pub struct ChannelMixer {
    /// Rows give red, green, blue and alpha; columns weigh red, green, blue, alpha and a constant 1 (default the
    /// identity).
    pub matrix: [[f32; 5]; 4],
    /// Light (stored values under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

/// The identity mix.
fn identity_mix() -> [[f32; 5]; 4] {
    std::array::from_fn(|r| std::array::from_fn(|c| if r == c { 1.0 } else { 0.0 }))
}

impl Default for ChannelMixer {
    fn default() -> Self {
        ChannelMixer { matrix: identity_mix(), base: AdjustOptions::default() }
    }
}

struct MixOp([[f32; 5]; 4]);

impl MixOp {
    fn row(&self, r: usize, i: [f32; 4]) -> f32 {
        let m = &self.0[r];
        m[0] * i[0] + m[1] * i[1] + m[2] * i[2] + m[3] * i[3] + m[4]
    }
}

impl PointOp for MixOp {
    fn pixel(&self, px: &mut [f32], colour: usize, alpha: bool) {
        let a = if alpha { px[colour] } else { 1.0 };
        let i = if colour == 1 { [px[0], px[0], px[0], a] } else { [px[0], px[1], px[2], a] };
        let rgb = [self.row(0, i), self.row(1, i), self.row(2, i)];
        if colour == 1 {
            px[0] = luma3(&rgb);
        } else {
            px[..3].copy_from_slice(&rgb);
        }
        if alpha {
            px[colour] = self.row(3, i);
        }
    }
}

/// Channel mixer: `[R', G', B', A'] = M·[R, G, B, A, 1]`. Alpha reads as 1 in images without it (and the alpha row
/// is then unused); grey images read as `R = G = B = grey` and take the Rec. 709 luma of the mixed colour. On the
/// stored values by default. The identity matrix gives an exact copy.
pub fn channel_mixer(img: &Raster, o: &ChannelMixer) -> Result<Raster, ImagingError> {
    if !o.matrix.iter().all(|r| finite(r)) {
        return Err(ImagingError::invalid("channel mixer weights are finite"));
    }
    if o.matrix == identity_mix() {
        return Ok(img.clone());
    }
    run(img, &o.base, false, &MixOp(o.matrix))
}
