//! Blend modes and Porter–Duff compositing: one raster placed over (or under, into, …) another.
//!
//! [`composite`] puts a source raster at a whole-pixel offset over a destination and returns a new raster in the
//! destination's format (indexed images come back as 8-bit RGB, or RGBA when the palette has transparency; CMYK as
//! RGB). Only the source's rectangle changes: tiles it does not touch are the destination's own tiles, shared
//! copy-on-write, and every operator (even [`PorterDuff::Clear`] and [`PorterDuff::Source`]) is bounded to it.
//!
//! **The formula.** With straight colours `Cs`, `Cb` and alphas `αs` (times the opacity), `αb`, the source is first
//! blended with the backdrop: `cs' = αs·((1 − αb)·Cs + αb·B(Cb, Cs))` (premultiplied), where `B` is the
//! [`BlendMode`]. The operator's factors `Fa`, `Fb` then give `co = Fa·cs' + Fb·αb·Cb` and `αo = Fa·αs + Fb·αb`
//! ([`PorterDuff::Lighter`] caps `αo` at 1), and `Co = co / αo`. Normal over is the usual "source over". A mask of
//! coverage `m` mixes the result with the destination: `m·result + (1 − m)·destination`, premultiplied (for over the
//! same as multiplying `αs` by `m`).
//!
//! **Light and formats.** Blending works on the stored values by default ([`Light::Auto`](super::filter::Light) and
//! [`Light::Stored`](super::filter::Light)); [`Light::Linear`](super::filter::Light) decodes sRGB first. The source
//! region is converted exactly as converting it to the destination's working format would: grey broadcast to
//! colour, colour to grey by the converter's Rec. 709 luma, sRGB to and from linear, indexed and CMYK decoded. A
//! destination without alpha has `αb = 1`; where an operator leaves `αo < 1` (clear, source, in, out, xor, …) the
//! result is stored as its premultiplied colour, that is over black (convert to a format with alpha first to keep
//! the transparency). Results go through the same rounding and dithering as filters.
//!
//! **Exactness.** Pixels whose mask is 0, or whose source alpha is 0 under over, atop, destination over, xor and
//! lighter, keep the destination's bytes exactly (also under a dither); opaque pixels under normal over (or
//! source) with opacity 1 and mask 1 get the source's converted codes exactly (its raw bytes when the formats
//! match). Everything else is computed in float32 and rounded to the nearest code. No maths library calls apart
//! from the correctly rounded square root: results are bit-identical for every thread count.
//!
//! ```
//! use brightkiln::imaging::composite::{composite, BlendMode, Composite};
//! use brightkiln::imaging::{PixelFormat, Raster};
//!
//! let dst = Raster::from_bytes(2, 1, PixelFormat::RGBA8, &[200, 100, 50, 255, 200, 100, 50, 255]).unwrap();
//! let src = Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[0, 0, 255, 255]).unwrap();
//! let o = Composite { x: 1, ..Default::default() };
//! let out = composite(&dst, &src, &o).unwrap();
//! assert_eq!(out.to_bytes(), [200, 100, 50, 255, 0, 0, 255, 255]);
//! // multiply by mid grey (code 128 = 0.50196): 200 · 0.50196 = 100.4 → 100
//! let grey = Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[128, 128, 128, 255]).unwrap();
//! let m = composite(&dst, &grey, &Composite { blend: BlendMode::Multiply, ..Default::default() }).unwrap();
//! assert_eq!(&m.to_bytes()[..4], [100, 50, 25, 255]);
//! ```

mod blend;
#[cfg(test)]
mod tests;

use super::adjust::engine::linear;
use super::adjust::AdjustOptions;
use super::filter::work::{to_f32, Src, Work};
use super::resample::result_format;
use super::{ConvertOptions, Depth, Dither, ImagingError, Mode, PixelFormat, Raster};
use crate::surface::Rect;
use blend::{Px, COPY, GENERAL, KEEP};
use std::sync::Arc;

/// Rec. 709 luma weights (the default for the non-separable blend modes, as in the rest of the crate).
pub const LUMA_709: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// The luma weights of the W3C compositing definitions, which browsers (CSS `mix-blend-mode`), SVG and PDF use.
pub const LUMA_W3C: [f32; 3] = [0.3, 0.59, 0.11];

/// How the source's colour is combined with the colour behind it (`B(Cb, Cs)`, `Cb` the backdrop, `Cs` the
/// source, straight colour).
///
/// The separable modes work on each channel alone. Overlay, colour dodge, colour burn, hard light, soft light and
/// divide (defined only on 0..1) clamp their inputs to 0..1; the others run unclamped on float images. The
/// non-separable modes (hue, saturation, colour, luminosity) use the W3C SetLum / SetSat / ClipColor definitions
/// with [`Composite::luma_weights`], on inputs clamped to 0..1; on grey images hue, saturation and colour give the
/// backdrop and luminosity the source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlendMode {
    /// `Cs`.
    #[default]
    Normal,
    /// `Cb·Cs`.
    Multiply,
    /// `Cb + Cs − Cb·Cs`.
    Screen,
    /// Hard light with the arguments swapped.
    Overlay,
    /// `min(Cb, Cs)`.
    Darken,
    /// `max(Cb, Cs)`.
    Lighten,
    /// 0 if `Cb = 0`; else 1 if `Cs = 1`; else `min(1, Cb / (1 − Cs))`.
    ColorDodge,
    /// 1 if `Cb = 1`; else 0 if `Cs = 0`; else `1 − min(1, (1 − Cb) / Cs)`.
    ColorBurn,
    /// Multiply by `2Cs` when `Cs ≤ 0.5`, else screen with `2Cs − 1`.
    HardLight,
    /// W3C soft light: `Cb − (1 − 2Cs)·Cb·(1 − Cb)` when `Cs ≤ 0.5`, else `Cb + (2Cs − 1)·(D(Cb) − Cb)` with
    /// `D(x) = ((16x − 12)x + 4)x` for `x ≤ 0.25` and `√x` above.
    SoftLight,
    /// `|Cb − Cs|`.
    Difference,
    /// `Cb + Cs − 2·Cb·Cs`.
    Exclusion,
    /// `Cb + Cs`.
    Add,
    /// `Cb − Cs`.
    Subtract,
    /// `min(1, Cb / Cs)`; `Cs = 0` gives 1 if `Cb > 0`, else 0.
    Divide,
    /// The source's hue with the backdrop's saturation and luminosity.
    Hue,
    /// The source's saturation with the backdrop's hue and luminosity.
    Saturation,
    /// The source's hue and saturation with the backdrop's luminosity.
    Color,
    /// The source's luminosity with the backdrop's hue and saturation.
    Luminosity,
}

impl BlendMode {
    /// Every mode, in declaration order.
    pub const ALL: [BlendMode; 19] = all_modes();
}

/// A Porter–Duff operator: the factors `Fa` (of the blended source) and `Fb` (of the destination), with `αs`, `αb`
/// the source and destination alphas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PorterDuff {
    /// Fa = 0, Fb = 0: transparent (black without alpha).
    Clear,
    /// Fa = 1, Fb = 0.
    Source,
    /// Fa = 0, Fb = 1: the destination unchanged.
    Destination,
    /// Fa = 1, Fb = 1 − αs.
    #[default]
    Over,
    /// Fa = 1 − αb, Fb = 1.
    DestinationOver,
    /// Fa = αb, Fb = 0.
    In,
    /// Fa = 0, Fb = αs.
    DestinationIn,
    /// Fa = 1 − αb, Fb = 0.
    Out,
    /// Fa = 0, Fb = 1 − αs.
    DestinationOut,
    /// Fa = αb, Fb = 1 − αs.
    Atop,
    /// Fa = 1 − αb, Fb = αs.
    DestinationAtop,
    /// Fa = 1 − αb, Fb = 1 − αs.
    Xor,
    /// Fa = 1, Fb = 1, with `αo` capped at 1 (colour is not capped: float images keep values above 1).
    Lighter,
}

impl PorterDuff {
    /// Every operator, in declaration order.
    pub const ALL: [PorterDuff; 13] = all_ops();
}

const fn all_modes() -> [BlendMode; 19] {
    use BlendMode::*;
    [
        Normal, Multiply, Screen, Overlay, Darken, Lighten, ColorDodge, ColorBurn, HardLight, SoftLight, Difference,
        Exclusion, Add, Subtract, Divide, Hue, Saturation, Color, Luminosity,
    ]
}

const fn all_ops() -> [PorterDuff; 13] {
    use PorterDuff::*;
    [
        Clear,
        Source,
        Destination,
        Over,
        DestinationOver,
        In,
        DestinationIn,
        Out,
        DestinationOut,
        Atop,
        DestinationAtop,
        Xor,
        Lighter,
    ]
}

/// Which values of a mask raster are its coverage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MaskChannel {
    /// Alpha when the mask has it (indexed: when its palette has transparency), grey otherwise.
    #[default]
    Auto,
    /// The grey value (colour masks: the converter's Rec. 709 grey of the stored values).
    Grey,
    /// The alpha channel (an error for masks without alpha).
    Alpha,
    /// The luma of the stored colour by [`Composite::luma_weights`] (grey masks: the value).
    Luma,
}

/// A coverage mask: 0 leaves the destination, 1 applies the operation fully. Values are the stored values (never
/// sRGB-decoded), float values clamped to 0..1 and NaN read as 0. Pixels the mask raster does not cover have
/// coverage 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    /// The mask image (cloning a raster shares its tiles).
    pub raster: Raster,
    /// The mask's top-left corner in the destination (default `None`: the source's offset).
    pub offset: Option<(i32, i32)>,
    /// Which values are the coverage.
    pub channel: MaskChannel,
}

impl Mask {
    /// A mask over the source (at its offset), coverage by [`MaskChannel::Auto`].
    pub fn new(raster: Raster) -> Mask {
        Mask { raster, offset: None, channel: MaskChannel::Auto }
    }
}

/// Settings for [`composite`].
#[derive(Clone, Debug, PartialEq)]
pub struct Composite {
    /// Where the source's top-left pixel goes in the destination (may be negative or outside it).
    pub x: i32,
    /// See [`Composite::x`].
    pub y: i32,
    /// The Porter–Duff operator (default [`PorterDuff::Over`]).
    pub op: PorterDuff,
    /// The blend mode (default [`BlendMode::Normal`]).
    pub blend: BlendMode,
    /// Multiplies the source's alpha, 0..=1 (default 1).
    pub opacity: f32,
    /// An optional coverage mask.
    pub mask: Option<Mask>,
    /// Red, green and blue weights of luminosity for the non-separable modes and [`MaskChannel::Luma`]: finite and
    /// not negative (default [`LUMA_709`]; [`LUMA_W3C`] matches browsers).
    pub luma_weights: [f32; 3],
    /// Light ([`Light::Auto`](super::filter::Light): stored values), dither, threads and cancel flag.
    pub base: AdjustOptions,
}

impl Default for Composite {
    fn default() -> Self {
        Composite {
            x: 0,
            y: 0,
            op: PorterDuff::Over,
            blend: BlendMode::Normal,
            opacity: 1.0,
            mask: None,
            luma_weights: LUMA_709,
            base: AdjustOptions::default(),
        }
    }
}

/// Blends `src` over `dst` (the same size) with `mode`: [`composite`] at offset 0 with [`PorterDuff::Over`],
/// opacity 1 and no mask.
///
/// ```
/// use brightkiln::imaging::adjust::AdjustOptions;
/// use brightkiln::imaging::composite::{blend, BlendMode};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let a = Raster::from_bytes(1, 1, PixelFormat::RGB8, &[100, 200, 0]).unwrap();
/// let b = Raster::from_bytes(1, 1, PixelFormat::RGB8, &[200, 100, 0]).unwrap();
/// let d = blend(&a, &b, BlendMode::Difference, &AdjustOptions::default()).unwrap();
/// assert_eq!(d.to_bytes(), [100, 100, 0]);
/// ```
pub fn blend(dst: &Raster, src: &Raster, mode: BlendMode, base: &AdjustOptions) -> Result<Raster, ImagingError> {
    if (dst.width(), dst.height()) != (src.width(), src.height()) {
        return Err(ImagingError::invalid("blend needs two images of the same size"));
    }
    composite(dst, src, &Composite { blend: mode, base: base.clone(), ..Composite::default() })
}

/// The intersection of two rectangles (empty: zero width or height).
fn intersect(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x as i64 + a.w as i64).min(b.x as i64 + b.w as i64);
    let y1 = (a.y as i64 + a.h as i64).min(b.y as i64 + b.h as i64);
    if x1 <= x0 as i64 || y1 <= y0 as i64 {
        return Rect { x: 0, y: 0, w: 0, h: 0 };
    }
    Rect { x: x0, y: y0, w: (x1 - x0 as i64) as i32, h: (y1 - y0 as i64) as i32 }
}

fn shift(r: Rect, dx: i64, dy: i64) -> Rect {
    Rect { x: (r.x as i64 - dx) as i32, y: (r.y as i64 - dy) as i32, w: r.w, h: r.h }
}

/// A rectangle given by a corner at `(x, y)` (64-bit) and a size, cut to `i32` coordinates around `clip`.
fn placed(x: i64, y: i64, w: u32, h: u32, clip: Rect) -> Rect {
    let x0 = x.max(clip.x as i64);
    let y0 = y.max(clip.y as i64);
    let x1 = (x + w as i64).min(clip.x as i64 + clip.w as i64);
    let y1 = (y + h as i64).min(clip.y as i64 + clip.h as i64);
    if x1 <= x0 || y1 <= y0 {
        return Rect { x: 0, y: 0, w: 0, h: 0 };
    }
    Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 }
}

#[cfg(test)]
thread_local! {
    /// Pixels of each class (general, kept, copied) seen by [`composite`] runs on this thread (for tests).
    pub(crate) static CLASSES: std::cell::Cell<[u64; 3]> = const { std::cell::Cell::new([0; 3]) };
}

fn note_classes(_cls: &[u8]) {
    #[cfg(test)]
    CLASSES.with(|c| {
        let mut v = c.get();
        for &k in _cls {
            v[k as usize] += 1;
        }
        c.set(v);
    });
}

/// Reads 8- and 16-bit pixels as working floats through per-code tables made by the converter itself, so the
/// floats are exactly what a conversion gives (for conversions where each channel depends only on its own code:
/// not indexed, CMYK or colour to grey).
struct Decoder {
    /// Colour channels of the stored pixel (1 or 3), and whether it has alpha.
    colour: usize,
    alpha: bool,
    /// Colour channels of the result (1 or 3; the result always has alpha).
    out_colour: usize,
    wide: bool,
    /// The float for each code: colour, alpha.
    tc: Vec<f32>,
    ta: Vec<f32>,
}

impl Decoder {
    fn new(src: PixelFormat, out: PixelFormat) -> Result<Option<Decoder>, ImagingError> {
        let m = src.mode;
        if matches!(m, Mode::Indexed | Mode::Cmyk)
            || src.depth == Depth::F32
            || (m.has_color() && !out.mode.has_color())
        {
            return Ok(None);
        }
        let full = PixelFormat { mode: if m.has_color() { Mode::Rgba } else { Mode::GreyAlpha }, ..src };
        let n = if src.depth == Depth::U8 { 256 } else { 65536 };
        let nf = full.mode.channels();
        let mut bytes = Vec::with_capacity(n * full.bytes_per_pixel());
        for k in 0..n {
            for _ in 0..nf {
                if n == 256 {
                    bytes.push(k as u8);
                } else {
                    bytes.extend_from_slice(&(k as u16).to_ne_bytes());
                }
            }
        }
        let codes = Raster::from_bytes(n as u32, 1, full, &bytes)?;
        let onc = out.mode.channels();
        let mut fl = vec![0u8; n * onc * 4];
        codes.read_rect(codes.bounds(), out, &mut fl, n * onc * 4)?;
        let v = to_f32(&fl);
        Ok(Some(Decoder {
            colour: m.channels() - m.has_alpha() as usize,
            alpha: m.has_alpha(),
            out_colour: onc - 1,
            wide: n > 256,
            tc: v.iter().step_by(onc).copied().collect(),
            ta: v.iter().skip(onc - 1).step_by(onc).copied().collect(),
        }))
    }

    /// Decodes `out.len() / (out_colour + 1)` pixels of row `y` of `img` from `x` on.
    fn row(&self, img: &Raster, x: u32, y: u32, buf: &mut Vec<u8>, out: &mut [f32]) {
        let onc = self.out_colour + 1;
        let n = out.len() / onc;
        let snc = self.colour + self.alpha as usize;
        buf.resize(n * snc * (1 + self.wide as usize), 0);
        img.raw_row(x, y, buf);
        let code = |i: usize| -> usize {
            if self.wide {
                u16::from_ne_bytes([buf[2 * i], buf[2 * i + 1]]) as usize
            } else {
                buf[i] as usize
            }
        };
        if !self.wide && self.alpha && self.colour == 3 && self.out_colour == 3 {
            // the common case: 8-bit RGBA
            let (tc, ta) = (&self.tc[..256], &self.ta[..256]);
            for (o, p) in out.as_chunks_mut::<4>().0.iter_mut().zip(buf.as_chunks::<4>().0) {
                *o = [tc[p[0] as usize], tc[p[1] as usize], tc[p[2] as usize], ta[p[3] as usize]];
            }
            return;
        }
        for (i, o) in out.chunks_exact_mut(onc).enumerate() {
            let p = i * snc;
            if self.colour == self.out_colour {
                for (c, v) in o[..self.colour].iter_mut().enumerate() {
                    *v = self.tc[code(p + c)];
                }
            } else {
                let g = self.tc[code(p)];
                o[..3].fill(g);
            }
            o[self.out_colour] = if self.alpha { self.ta[code(p + self.colour)] } else { 1.0 };
        }
    }
}

/// Reads rectangles of an image as working floats in `fmt` (which has alpha), through a [`Decoder`] when one
/// applies and the general converter otherwise.
struct Reader<'a> {
    img: &'a Raster,
    fmt: PixelFormat,
    dec: Option<Decoder>,
}

impl<'a> Reader<'a> {
    fn new(img: &'a Raster, fmt: PixelFormat) -> Result<Reader<'a>, ImagingError> {
        Ok(Reader { img, fmt, dec: Decoder::new(img.format(), fmt)? })
    }

    /// `r` (inside the image) as floats.
    fn read(&self, r: Rect) -> Result<Vec<f32>, ImagingError> {
        let nc = self.fmt.mode.channels();
        if let Some(d) = &self.dec {
            let w = r.w as usize * nc;
            let mut out = vec![0.0f32; w * r.h as usize];
            let mut buf = Vec::new();
            for (j, o) in out.chunks_exact_mut(w).enumerate() {
                d.row(self.img, r.x as u32, r.y as u32 + j as u32, &mut buf, o);
            }
            return Ok(out);
        }
        let row = r.w as usize * nc * 4;
        let mut bytes = vec![0u8; row * r.h as usize];
        self.img.read_rect(r, self.fmt, &mut bytes, row)?;
        Ok(to_f32(&bytes))
    }
}

/// One composite run.
struct Job<'a> {
    base: &'a Raster,
    src: Reader<'a>,
    wk: Work,
    px: Px,
    /// Source offset.
    sx: i64,
    sy: i64,
    /// The mask: its reader (grey + alpha, or RGBA for luma, as stored floats), offset and channel.
    mask: Option<(Reader<'a>, i64, i64, MaskChannel)>,
}

impl Job<'_> {
    /// The coverage of `r` (destination coordinates), one value per pixel.
    fn coverage(&self, r: Rect) -> Result<Vec<f32>, ImagingError> {
        let n = r.w as usize * r.h as usize;
        let Some((m, mx, my, ch)) = &self.mask else { return Ok(vec![1.0; n]) };
        let mut out = vec![0.0f32; n];
        let mr = placed(*mx, *my, m.img.width(), m.img.height(), r);
        if mr.w == 0 {
            return Ok(out);
        }
        let v = m.read(shift(mr, *mx, *my))?;
        let nc = m.fmt.mode.channels();
        let w = self.px.weights;
        for j in 0..mr.h as usize {
            let o0 = ((mr.y - r.y) as usize + j) * r.w as usize + (mr.x - r.x) as usize;
            let src = &v[j * mr.w as usize * nc..(j + 1) * mr.w as usize * nc];
            for (o, p) in out[o0..o0 + mr.w as usize].iter_mut().zip(src.chunks_exact(nc)) {
                let c = match ch {
                    MaskChannel::Alpha => p[1],
                    MaskChannel::Grey => p[0],
                    _ => w[0] * p[0] + w[1] * p[1] + w[2] * p[2],
                };
                *o = if c.is_nan() { 0.0 } else { c.clamp(0.0, 1.0) };
            }
        }
        Ok(out)
    }

    /// The source's codes in the output format over `r`.
    fn source_codes(&self, r: Rect) -> Result<Vec<u8>, ImagingError> {
        let fmt = self.wk.out_fmt;
        let row = r.w as usize * fmt.bytes_per_pixel();
        let mut bytes = vec![0u8; row * r.h as usize];
        self.src.img.read_rect(shift(r, self.sx, self.sy), fmt, &mut bytes, row)?;
        Ok(bytes)
    }

    /// Each pixel's class over `r`, and the result's straight working floats (`None` when no pixel is general and
    /// `all` is not set; with `all`, every pixel is computed).
    fn eval(&self, r: Rect, all: bool) -> Result<(Option<Vec<f32>>, Vec<u8>), ImagingError> {
        let nc = self.wk.nc;
        let colour = self.px.colour;
        let s = self.src.read(shift(r, self.sx, self.sy))?;
        let m = self.coverage(r)?;
        let needs_b = all || self.px.op == PorterDuff::DestinationOver;
        let mut b = if needs_b { Some(self.wk.read_straight(Src::Image(self.base), r)?) } else { None };
        let cls: Vec<u8> = (0..m.len())
            .map(|i| {
                let ab = match (&b, self.px.dst_alpha) {
                    (Some(b), true) => b[i * nc + colour],
                    _ => 1.0,
                };
                self.px.class(s[i * (colour + 1) + colour], ab, m[i])
            })
            .collect();
        note_classes(&cls);
        if !all && !cls.contains(&GENERAL) {
            return Ok((None, cls));
        }
        if b.is_none() {
            b = Some(self.wk.read_straight(Src::Image(self.base), r)?);
        }
        let mut b = b.expect("read above");
        self.px.run_all(&mut b, &s, &m, &cls, all);
        Ok((Some(b), cls))
    }

    /// Writes the pixels of `r` into a tile's bytes (`t`: the tile), taking general pixels from `gen` (codes over
    /// `r`) and copied pixels from the source's codes, run by run.
    fn place(&self, t: Rect, tile: &mut [u8], r: Rect, cls: &[u8], gen: &[u8]) -> Result<(), ImagingError> {
        let bpp = self.wk.out_fmt.bytes_per_pixel();
        let copy = if cls.contains(&COPY) { Some(self.source_codes(r)?) } else { None };
        let w = r.w as usize;
        for (j, row) in cls.chunks_exact(w).enumerate() {
            let t0 = ((r.y - t.y) as usize + j) * t.w as usize + (r.x - t.x) as usize;
            let mut i = 0;
            while i < w {
                let k = row[i];
                let n = row[i..].iter().take_while(|&&c| c == k).count();
                let from = match k {
                    KEEP => None,
                    COPY => copy.as_deref(),
                    _ => Some(gen),
                };
                if let Some(f) = from {
                    let s0 = (j * w + i) * bpp;
                    tile[(t0 + i) * bpp..(t0 + i + n) * bpp].copy_from_slice(&f[s0..s0 + n * bpp]);
                }
                i += n;
            }
        }
        Ok(())
    }
}

/// Composites `src` onto `dst` as `o` says (see the [module documentation](self)) and returns the result in
/// `dst`'s format (indexed as 8-bit RGB or RGBA, CMYK as RGB). The source is clipped to the destination; tiles it
/// does not touch are shared with `dst` (when its format is kept) rather than copied.
///
/// Fails if the opacity is not in 0..=1, a luma weight is negative or not finite, or [`MaskChannel::Alpha`] is
/// asked of a mask without alpha.
///
/// ```
/// use brightkiln::imaging::composite::{composite, Composite, Mask, PorterDuff};
/// use brightkiln::imaging::{PixelFormat, Raster};
///
/// let dst = Raster::from_bytes(2, 1, PixelFormat::GREY8, &[10, 10]).unwrap();
/// let src = Raster::from_bytes(2, 1, PixelFormat::GREY8, &[250, 250]).unwrap();
/// // a mask over the second pixel only
/// let mask = Raster::from_bytes(2, 1, PixelFormat::GREY8, &[0, 255]).unwrap();
/// let o = Composite { mask: Some(Mask::new(mask)), ..Default::default() };
/// assert_eq!(composite(&dst, &src, &o).unwrap().to_bytes(), [10, 250]);
/// // clear is bounded: only the source's rectangle is cleared
/// let one = Raster::from_bytes(1, 1, PixelFormat::GREY8, &[99]).unwrap();
/// let c = Composite { op: PorterDuff::Clear, x: 1, ..Default::default() };
/// assert_eq!(composite(&dst, &one, &c).unwrap().to_bytes(), [10, 0]);
/// ```
pub fn composite(dst: &Raster, src: &Raster, o: &Composite) -> Result<Raster, ImagingError> {
    if !(o.opacity.is_finite() && (0.0..=1.0).contains(&o.opacity)) {
        return Err(ImagingError::invalid("opacity is a number in 0..=1"));
    }
    if !o.luma_weights.iter().all(|w| w.is_finite() && *w >= 0.0) {
        return Err(ImagingError::invalid("luma weights are finite and not negative"));
    }
    let mask = match &o.mask {
        None => None,
        Some(m) => {
            let f = m.raster.format();
            let has_alpha =
                f.mode.has_alpha() || (f.mode == Mode::Indexed && m.raster.palette().iter().any(|c| c[3] != 255));
            let ch = match m.channel {
                MaskChannel::Auto if has_alpha => MaskChannel::Alpha,
                MaskChannel::Auto => MaskChannel::Grey,
                MaskChannel::Alpha if !has_alpha => {
                    return Err(ImagingError::invalid("the mask has no alpha channel"));
                }
                c => c,
            };
            let (mx, my) = m.offset.unwrap_or((o.x, o.y));
            let mode = if ch == MaskChannel::Luma { Mode::Rgba } else { Mode::GreyAlpha };
            let fmt = PixelFormat { mode, depth: Depth::F32, space: f.space };
            Some((Reader::new(&m.raster, fmt)?, mx as i64, my as i64, ch))
        }
    };
    let out_fmt = result_format(dst);
    let base = if dst.format() == out_fmt {
        dst.clone()
    } else {
        dst.convert(out_fmt, &ConvertOptions { threads: o.base.threads, ..ConvertOptions::default() })?
    };
    let r = placed(o.x as i64, o.y as i64, src.width(), src.height(), base.bounds());
    if r.w == 0 || o.op == PorterDuff::Destination {
        return Ok(base);
    }
    let lin = linear(&o.base, false);
    let fo = o.base.filter();
    let wk = Work::new(&base, &fo, lin)?;
    let mode = out_fmt.mode;
    let colour = mode.channels() - mode.has_alpha() as usize;
    let src_mode = if colour == 1 { Mode::GreyAlpha } else { Mode::Rgba };
    let src_fmt = PixelFormat { mode: src_mode, ..wk.work_fmt };
    let px = Px {
        op: o.op,
        mode: o.blend,
        opacity: o.opacity,
        weights: o.luma_weights,
        colour,
        dst_alpha: mode.has_alpha(),
    };
    let job = Job { base: &base, src: Reader::new(src, src_fmt)?, wk, px, sx: o.x as i64, sy: o.y as i64, mask };
    let shell = Raster::shell(base.width(), base.height(), out_fmt)?;
    let runner = job.wk.runner();
    let bpp = out_fmt.bytes_per_pixel();
    if let Dither::Diffusion { .. } = o.base.dither {
        // the general pixels of the whole region diffused together, on one thread
        let (v, cls) = job.eval(r, true)?;
        let v = v.expect("computed for every pixel");
        let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_ne_bytes()).collect();
        let fl = Raster::from_bytes(r.w as u32, r.h as u32, job.wk.work_fmt, &bytes)?;
        let co = ConvertOptions { dither: o.base.dither, threads: o.base.threads, ..ConvertOptions::default() };
        let gen = fl.convert(out_fmt, &co)?.to_bytes();
        let tiles = runner.items(shell.tile_count(), |t| {
            let tr = shell.tile_rect(t);
            let i = intersect(tr, r);
            if i.w == 0 {
                return Ok(base.tile(t).clone());
            }
            let mut tile = (**base.tile(t)).clone();
            let mut c = Vec::with_capacity(i.w as usize * i.h as usize);
            let mut g = Vec::with_capacity(c.capacity() * bpp);
            for j in 0..i.h as usize {
                let k0 = ((i.y - r.y) as usize + j) * r.w as usize + (i.x - r.x) as usize;
                c.extend_from_slice(&cls[k0..k0 + i.w as usize]);
                g.extend_from_slice(&gen[k0 * bpp..(k0 + i.w as usize) * bpp]);
            }
            job.place(tr, &mut tile, i, &c, &g)?;
            Ok(Arc::new(tile))
        })?;
        return Ok(shell.with_tiles(tiles));
    }
    let tiles = runner.items(shell.tile_count(), |t| {
        let tr = shell.tile_rect(t);
        let i = intersect(tr, r);
        if i.w == 0 {
            return Ok(base.tile(t).clone());
        }
        let (v, cls) = job.eval(i, false)?;
        let mut gen = Vec::new();
        if let Some(v) = v {
            gen = vec![0u8; i.w as usize * i.h as usize * bpp];
            job.wk.encode(&v, &mut gen, i);
        }
        let mut tile = (**base.tile(t)).clone();
        job.place(tr, &mut tile, i, &cls, &gen)?;
        Ok(Arc::new(tile))
    })?;
    Ok(shell.with_tiles(tiles))
}
