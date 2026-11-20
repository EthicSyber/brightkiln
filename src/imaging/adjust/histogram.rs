//! Histograms, and the automatic tools built on them: auto levels, auto contrast and equalization.

use super::engine::{linear, luma3, run, Ch, PointOp};
use super::tone::{levels, Level, Levels};
use super::AdjustOptions;
use crate::imaging::convert::load;
use crate::imaging::filter::work::{srgb_codes, Src, Work};
use crate::imaging::raster::TILE;
use crate::imaging::{
    linear_to_srgb, srgb_to_linear, ColorSpace, ConvertOptions, Depth, ImagingError, Mode, PixelFormat, Raster, Runner,
};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Options for [`histogram`].
#[derive(Clone, Debug)]
pub struct HistogramOptions {
    /// Bins for float images, 1..=16777216 (default 4096); 8- and 16-bit images get one bin per code.
    pub bins: usize,
    /// The range float images are binned over (default `[0, 1]`); values outside count as below or above.
    pub range: [f32; 2],
    /// Leave out pixels whose alpha is 0 (default false).
    pub skip_transparent: bool,
    /// Also count the Rec. 709 luma of the stored colour (default false).
    pub luma: bool,
    /// Threads (0, the default: one per core). Counts never depend on it.
    pub threads: usize,
    /// Checked before each band of rows.
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for HistogramOptions {
    fn default() -> Self {
        HistogramOptions {
            bins: 4096,
            range: [0.0, 1.0],
            skip_transparent: false,
            luma: false,
            threads: 0,
            cancel: None,
        }
    }
}

/// The counts of one channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelCounts {
    /// Counts per bin: per code for 8- and 16-bit images, per equal slice of the range for float images.
    pub bins: Vec<u64>,
    /// Float values below the range.
    pub below: u64,
    /// Float values above the range.
    pub above: u64,
    /// Float NaN values.
    pub nan: u64,
}

impl ChannelCounts {
    fn new(n: usize) -> ChannelCounts {
        ChannelCounts { bins: vec![0; n], below: 0, above: 0, nan: 0 }
    }

    fn add(&mut self, o: &ChannelCounts) {
        for (a, b) in self.bins.iter_mut().zip(&o.bins) {
            *a += b;
        }
        self.below += o.below;
        self.above += o.above;
        self.nan += o.nan;
    }

    /// Every value counted, NaN included.
    pub fn total(&self) -> u64 {
        self.bins.iter().sum::<u64>() + self.below + self.above + self.nan
    }
}

/// A histogram of an image's stored values.
#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    /// The depth counted at (indexed images: 8 bits).
    pub depth: Depth,
    /// The range float images were binned over.
    pub range: [f32; 2],
    /// One entry per stored channel (grey; grey, alpha; red, green, blue (, alpha); cyan, magenta, yellow, black);
    /// indexed images count their palette colours as red, green, blue and alpha.
    pub channels: Vec<ChannelCounts>,
    /// The luma counts, when asked.
    pub luma: Option<ChannelCounts>,
    /// Pixels counted.
    pub pixels: u64,
}

/// Bins a float value.
#[derive(Clone, Copy)]
struct Binner {
    /// Number of bins.
    n: usize,
    /// Codes (8/16 bits: the largest code) or float bins.
    max: Option<f32>,
    lo: f32,
    hi: f32,
}

impl Binner {
    fn put(&self, c: &mut ChannelCounts, v: f32) {
        match self.max {
            Some(m) => c.bins[(v.clamp(0.0, 1.0) * m).round() as usize] += 1,
            None => {
                if v.is_nan() {
                    c.nan += 1;
                } else if v < self.lo {
                    c.below += 1;
                } else if v > self.hi {
                    c.above += 1;
                } else {
                    let k = ((v - self.lo) / (self.hi - self.lo) * self.n as f32) as usize;
                    c.bins[k.min(self.n - 1)] += 1;
                }
            }
        }
    }
}

/// Counts the stored values of every channel. 8- and 16-bit channels are counted per code; float channels in
/// `bins` equal slices of `range` (a value at the top of the range goes in the last bin). The luma, when asked, is
/// the Rec. 709 luma of the stored colour (grey images: the value; CMYK and indexed through the converter's RGB),
/// binned the same way (8/16 bits: rounded to a code). Counts are exact integers, so they never depend on threads.
///
/// ```
/// use brightkiln::imaging::adjust::{histogram, HistogramOptions};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let img = Raster::from_bytes(3, 1, PixelFormat::GREY8, &[0, 7, 7]).unwrap();
/// let h = histogram(&img, &HistogramOptions::default()).unwrap();
/// assert_eq!((h.channels[0].bins[0], h.channels[0].bins[7]), (1, 2));
/// ```
pub fn histogram(img: &Raster, o: &HistogramOptions) -> Result<Histogram, ImagingError> {
    let [lo, hi] = o.range;
    if !((1..=1 << 24).contains(&o.bins) && lo.is_finite() && hi.is_finite() && lo < hi) {
        return Err(ImagingError::invalid("a histogram has 1..=16777216 bins over a finite range"));
    }
    let f = img.format();
    let indexed = f.mode == Mode::Indexed;
    let depth = if indexed { Depth::U8 } else { f.depth };
    let nc = if indexed { 4 } else { f.mode.channels() };
    let (n, max) = match depth {
        Depth::U8 => (256, Some(255.0)),
        Depth::U16 => (65536, Some(65535.0)),
        Depth::F32 => (o.bins, None),
    };
    let bin = Binner { n, max, lo, hi };
    let alpha_at = if indexed {
        Some(3)
    } else if f.mode.has_alpha() {
        Some(nc - 1)
    } else {
        None
    };
    let mut runner = Runner::new(o.threads);
    if let Some(c) = &o.cancel {
        runner = runner.with_cancel(c.clone());
    }
    let (w, h) = (img.width(), img.height());
    // at most 64 bands, so the per-band counts stay small for 16-bit images
    let band = TILE * (h.div_ceil(64 * TILE)).max(1);
    let bpp = f.bytes_per_pixel();
    let pal = img.palette();
    let parts = runner.bands(h, band, |y0, rows| {
        let mut ch: Vec<ChannelCounts> = (0..nc).map(|_| ChannelCounts::new(n)).collect();
        let mut lu = o.luma.then(|| ChannelCounts::new(n));
        let mut pixels = 0u64;
        let mut row = vec![0u8; w as usize * bpp];
        if depth != Depth::F32 {
            count_codes(img, (y0, rows), o, (&mut ch, &mut lu, &mut pixels), &mut row, alpha_at, bin);
            return Ok((ch, lu, pixels));
        }
        let mut vals = vec![0f32; nc];
        for y in y0..y0 + rows {
            img.raw_row(0, y, &mut row);
            for p in row.chunks_exact(bpp) {
                if indexed {
                    let c = pal.get(p[0] as usize).copied().unwrap_or([0; 4]);
                    for (v, b) in vals.iter_mut().zip(c) {
                        *v = b as f32 / 255.0;
                    }
                } else {
                    for (c, v) in vals.iter_mut().enumerate() {
                        *v = match depth {
                            Depth::U8 => p[c] as f32 / 255.0,
                            Depth::U16 => u16::from_ne_bytes([p[2 * c], p[2 * c + 1]]) as f32 / 65535.0,
                            Depth::F32 => f32::from_ne_bytes([p[4 * c], p[4 * c + 1], p[4 * c + 2], p[4 * c + 3]]),
                        };
                    }
                }
                if o.skip_transparent && alpha_at.is_some_and(|a| vals[a] == 0.0) {
                    continue;
                }
                pixels += 1;
                for (c, v) in ch.iter_mut().zip(&vals) {
                    bin.put(c, *v);
                }
                if let Some(l) = &mut lu {
                    let y = match f.mode {
                        Mode::Grey | Mode::GreyAlpha => vals[0],
                        Mode::Rgb | Mode::Rgba => luma3(&vals),
                        _ => luma3(&load(p, f, pal)),
                    };
                    bin.put(l, y);
                }
            }
        }
        Ok((ch, lu, pixels))
    })?;
    let mut out = Histogram {
        depth,
        range: o.range,
        channels: (0..nc).map(|_| ChannelCounts::new(n)).collect(),
        luma: o.luma.then(|| ChannelCounts::new(n)),
        pixels: 0,
    };
    for (ch, lu, p) in parts {
        for (a, b) in out.channels.iter_mut().zip(&ch) {
            a.add(b);
        }
        if let (Some(a), Some(b)) = (&mut out.luma, &lu) {
            a.add(b);
        }
        out.pixels += p;
    }
    Ok(out)
}

/// The counts of one band, its luma counts and its pixel count.
type BandCounts<'a> = (&'a mut [ChannelCounts], &'a mut Option<ChannelCounts>, &'a mut u64);

/// Counts the 8- and 16-bit codes (and indexed pixels' palette colours) of rows `y0..y0 + rows` directly, without
/// floats; only the luma (when asked) is computed in floats, as the general path does.
fn count_codes(
    img: &Raster,
    (y0, rows): (u32, u32),
    o: &HistogramOptions,
    (ch, lu, pixels): BandCounts,
    row: &mut [u8],
    alpha_at: Option<usize>,
    bin: Binner,
) {
    let f = img.format();
    let pal = img.palette();
    if f.mode == Mode::Indexed {
        let mut per = [0u64; 256];
        for y in y0..y0 + rows {
            img.raw_row(0, y, row);
            for &i in row.iter() {
                per[i as usize] += 1;
            }
        }
        for (i, &k) in per.iter().enumerate() {
            let c = pal.get(i).copied().unwrap_or([0; 4]);
            if k == 0 || (o.skip_transparent && c[3] == 0) {
                continue;
            }
            *pixels += k;
            for (cc, v) in ch.iter_mut().zip(c) {
                cc.bins[v as usize] += k;
            }
            if let Some(l) = lu {
                let px = [i as u8];
                let y = luma3(&load(&px, f, pal));
                l.bins[(y.clamp(0.0, 1.0) * 255.0).round() as usize] += k;
            }
        }
        return;
    }
    let nc = f.mode.channels();
    let wide = f.depth == Depth::U16;
    let mut codes = vec![0usize; nc];
    let mut vals = vec![0f32; nc];
    let bpp = f.bytes_per_pixel();
    for y in y0..y0 + rows {
        img.raw_row(0, y, row);
        for p in row.chunks_exact(bpp) {
            for (c, k) in codes.iter_mut().enumerate() {
                *k = if wide { u16::from_ne_bytes([p[2 * c], p[2 * c + 1]]) as usize } else { p[c] as usize };
            }
            if o.skip_transparent && alpha_at.is_some_and(|a| codes[a] == 0) {
                continue;
            }
            *pixels += 1;
            for (cc, &k) in ch.iter_mut().zip(&codes) {
                cc.bins[k] += 1;
            }
            if let Some(l) = lu {
                let m = if wide { 65535.0 } else { 255.0 };
                for (v, &k) in vals.iter_mut().zip(&codes) {
                    *v = k as f32 / m;
                }
                let y = match f.mode {
                    Mode::Grey | Mode::GreyAlpha => vals[0],
                    Mode::Rgb | Mode::Rgba => luma3(&vals),
                    _ => luma3(&load(p, f, pal)),
                };
                bin.put(l, y);
            }
        }
    }
}

/// Options for [`auto_levels`] and [`auto_contrast`].
#[derive(Clone, Debug, PartialEq)]
pub struct AutoLevels {
    /// The share of values allowed to clip at each end, 0..0.5 (default 0.001).
    pub clip: f32,
    /// Light (stored values under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

impl Default for AutoLevels {
    fn default() -> Self {
        AutoLevels { clip: 0.001, base: AdjustOptions::default() }
    }
}

/// CMYK images are worked on as RGB of the same depth.
fn rgb_if_cmyk(img: &Raster) -> Result<Option<Raster>, ImagingError> {
    let f = img.format();
    if f.mode != Mode::Cmyk {
        return Ok(None);
    }
    img.convert(PixelFormat { mode: Mode::Rgb, ..f }, &ConvertOptions::default()).map(Some)
}

fn hist_for(img: &Raster, base: &AdjustOptions) -> Result<Histogram, ImagingError> {
    let o = HistogramOptions {
        skip_transparent: true,
        threads: base.threads,
        cancel: base.cancel.clone(),
        ..Default::default()
    };
    histogram(img, &o)
}

/// The stored value at the start (`end` false) or end of bin `k`.
fn bin_value(h: &Histogram, k: usize, n: usize, end: bool) -> f32 {
    match h.depth {
        Depth::U8 => k as f32 / 255.0,
        Depth::U16 => k as f32 / 65535.0,
        Depth::F32 => {
            let [lo, hi] = h.range;
            lo + (k + end as usize) as f32 * (hi - lo) / n as f32
        }
    }
}

/// The clip points of a channel's counts as stored values (None when they do not span a range).
fn ends(h: &Histogram, c: &ChannelCounts, clip: f32) -> Option<(f32, f32)> {
    let n = c.total() - c.nan;
    if n == 0 {
        return None;
    }
    let lim = (clip as f64 * n as f64).floor() as u64;
    let nb = c.bins.len();
    let [lo, hi] = h.range;
    let mut cum = c.below;
    let low = if cum > lim {
        lo
    } else {
        let k = c.bins.iter().position(|&b| {
            cum += b;
            cum > lim
        })?;
        bin_value(h, k, nb, false)
    };
    let mut cum = c.above;
    let high = if cum > lim {
        hi
    } else {
        let k = nb
            - 1
            - c.bins.iter().rev().position(|&b| {
                cum += b;
                cum > lim
            })?;
        bin_value(h, k, nb, true)
    };
    (high > low).then_some((low, high))
}

fn level_for(r: Option<(f32, f32)>, to_linear: bool) -> Level {
    match r {
        Some((a, b)) => {
            let (a, b) = if to_linear { (srgb_to_linear(a), srgb_to_linear(b)) } else { (a, b) };
            Level { in_black: a, in_white: b, ..Default::default() }
        }
        None => Level::default(),
    }
}

/// The histograms of several rasters of one format, summed (one raster: [`hist_for`] itself).
fn hist_many(imgs: &[&Raster], base: &AdjustOptions) -> Result<Histogram, ImagingError> {
    let mut h = hist_for(imgs[0], base)?;
    for img in &imgs[1..] {
        let o = hist_for(img, base)?;
        for (a, b) in h.channels.iter_mut().zip(&o.channels) {
            a.add(b);
        }
        if let (Some(a), Some(b)) = (h.luma.as_mut(), o.luma.as_ref()) {
            a.add(b);
        }
        h.pixels = h.pixels.saturating_add(o.pixels);
    }
    Ok(h)
}

/// CMYK rasters converted to RGB (others as they are).
fn rgb_all<'a>(imgs: &[&'a Raster]) -> Result<Vec<std::borrow::Cow<'a, Raster>>, ImagingError> {
    imgs.iter()
        .map(|img| Ok(rgb_if_cmyk(img)?.map_or(std::borrow::Cow::Borrowed(*img), std::borrow::Cow::Owned)))
        .collect()
}

/// The automatic levels measured over several rasters of one format together (one raster: the plain settings).
pub(crate) fn auto_many(imgs: &[&Raster], o: &AutoLevels, joint: bool) -> Result<Levels, ImagingError> {
    if !(0.0..0.5).contains(&o.clip) {
        return Err(ImagingError::invalid("the clip share is 0..0.5"));
    }
    if imgs.is_empty() {
        return Err(ImagingError::invalid("no images to measure"));
    }
    let conv = rgb_all(imgs)?;
    let refs: Vec<&Raster> = conv.iter().map(|c| c.as_ref()).collect();
    let img = refs[0];
    let h = hist_many(&refs, &o.base)?;
    let to_lin = linear(&o.base, false) && img.format().space == ColorSpace::Srgb;
    let mut l = Levels { base: o.base.clone(), ..Default::default() };
    let colour = if img.format().mode.has_color() { 3 } else { 1 };
    if colour == 1 || joint {
        let mut all = h.channels[0].clone();
        for c in &h.channels[1..colour] {
            all.add(c);
        }
        l.master = level_for(ends(&h, &all, o.clip), to_lin);
    } else {
        let [r, g, b] = [0, 1, 2].map(|c| level_for(ends(&h, &h.channels[c], o.clip), to_lin));
        (l.red, l.green, l.blue) = (r, g, b);
    }
    Ok(l)
}

fn auto(img: &Raster, o: &AutoLevels, joint: bool) -> Result<Levels, ImagingError> {
    auto_many(&[img], o, joint)
}

/// The levels [`auto_levels`] applies: for each colour channel (grey images: the master), the stored values
/// below which and above which a `clip` share of the counted values lie (fully transparent pixels are not
/// counted; CMYK images are measured as RGB) become its input black and white; a channel whose values do not span
/// a range keeps the identity. In linear light the points are taken to linear values (the share is the same).
pub fn auto_levels_settings(img: &Raster, o: &AutoLevels) -> Result<Levels, ImagingError> {
    auto(img, o, false)
}

/// Auto levels: [`auto_levels_settings`] applied with [`levels`]. Each channel is stretched on its own, which
/// also removes a colour cast.
pub fn auto_levels(img: &Raster, o: &AutoLevels) -> Result<Raster, ImagingError> {
    apply_auto(img, &auto_levels_settings(img, o)?)
}

/// The levels [`auto_contrast`] applies: as [`auto_levels_settings`], with one master range found from the
/// counts of all colour channels together.
pub fn auto_contrast_settings(img: &Raster, o: &AutoLevels) -> Result<Levels, ImagingError> {
    auto(img, o, true)
}

/// Auto contrast: [`auto_contrast_settings`] applied with [`levels`]; every colour channel is stretched alike,
/// so hues are kept.
pub fn auto_contrast(img: &Raster, o: &AutoLevels) -> Result<Raster, ImagingError> {
    apply_auto(img, &auto_contrast_settings(img, o)?)
}

pub(crate) fn apply_auto(img: &Raster, l: &Levels) -> Result<Raster, ImagingError> {
    match rgb_if_cmyk(img)? {
        Some(rgb) if [&l.master, &l.red, &l.green, &l.blue].iter().all(|v| v.is_identity()) => Ok(rgb),
        Some(rgb) => levels(&rgb, l),
        None => levels(img, l),
    }
}

/// What [`equalize`] equalizes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EqualizeBy {
    /// Each colour channel on its own (the default).
    #[default]
    PerChannel,
    /// The luma: each pixel's luma is mapped and the change added to every colour channel, keeping hues.
    Luma,
}

/// Options for [`equalize`].
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Equalize {
    /// Per channel or by luma (default per channel).
    pub by: EqualizeBy,
    /// Light (stored values under [`Light::Auto`](crate::imaging::filter::Light::Auto)), dither, threads, cancel.
    pub base: AdjustOptions,
}

/// The equalized value of each bin, `(cdf(k) − cdf_min)/(n − cdf_min)` where `cdf` counts the values up to the bin
/// (below the range first) and `cdf_min` is its value at the first bin holding any; `None` when every value is in
/// one bin.
fn eq_table(c: &ChannelCounts) -> Option<Vec<f32>> {
    let n = c.total() - c.nan;
    let mut cum = c.below;
    let first = if c.below > 0 { c.below } else { *c.bins.iter().find(|&&b| b > 0)? };
    if n == first {
        return None;
    }
    let d = (n - first) as f64;
    let t = c
        .bins
        .iter()
        .map(|&b| {
            cum += b;
            (cum.saturating_sub(first) as f64 / d) as f32
        })
        .collect();
    Some(t)
}

struct EqChan {
    /// Per colour channel: the table (None: the identity).
    t: Vec<Option<Vec<f32>>>,
    bin: Binner,
    /// Values are linear light of an sRGB image: binned by their stored value.
    lin: bool,
    depth: Depth,
}

impl PointOp for EqChan {
    fn channelwise(&self) -> bool {
        true
    }
    fn chan(&self, ch: Ch, v: f32) -> f32 {
        let i = match ch {
            Ch::Grey | Ch::Red => 0,
            Ch::Green => 1,
            Ch::Blue => 2,
            Ch::Alpha => return v,
        };
        let Some(t) = &self.t[i] else { return v };
        if v.is_nan() {
            return v;
        }
        let k = match (self.bin.max, self.lin) {
            (Some(_), true) => srgb_codes(self.depth).code(v) as usize,
            (Some(m), false) => (v.clamp(0.0, 1.0) * m).round() as usize,
            (None, lin) => {
                let s = if lin { linear_to_srgb(v) } else { v };
                if s < self.bin.lo {
                    return 0.0;
                }
                if s > self.bin.hi {
                    return 1.0;
                }
                (((s - self.bin.lo) / (self.bin.hi - self.bin.lo) * self.bin.n as f32) as usize).min(self.bin.n - 1)
            }
        };
        t[k.min(t.len() - 1)]
    }
}

struct EqLuma {
    t: Vec<f32>,
    n: usize,
}

impl EqLuma {
    fn bin(&self, y: f32) -> usize {
        ((y.clamp(0.0, 1.0) * self.n as f32) as usize).min(self.n - 1)
    }
}

impl PointOp for EqLuma {
    fn pixel(&self, px: &mut [f32], colour: usize, _alpha: bool) {
        let y = if colour == 1 { px[0] } else { luma3(px) };
        if y.is_nan() {
            return;
        }
        let d = self.t[self.bin(y)] - y;
        for c in &mut px[..colour] {
            *c += d;
        }
    }
}

/// Histogram equalization: each value mapped through its channel's cumulative counts, so values spread evenly
/// in the working light. Per channel, the counts are those of [`histogram`] (fully transparent pixels left out;
/// 8/16-bit images per code, float images in 4096 bins of 0..1, values below and above mapping to 0 and 1); a
/// value becomes `(cdf(k) − cdf_min)/(n − cdf_min)` for its bin `k`. By luma, the Rec. 709 luma of each pixel's
/// working colour is counted in 256 bins (8-bit and indexed images) or 4096 bins of 0..1 (others), and the
/// change of the luma is added to every colour channel. A channel whose values all lie in one bin is left as it
/// is. On the stored values by default; alpha is kept.
pub fn equalize(img: &Raster, o: &Equalize) -> Result<Raster, ImagingError> {
    let mut out = equalize_many(&[img], o)?;
    Ok(out.remove(0))
}

/// [`equalize`] over several rasters of one format together: one mapping from their summed counts, applied to
/// each (one raster: [`equalize`] itself).
pub(crate) fn equalize_many(imgs: &[&Raster], o: &Equalize) -> Result<Vec<Raster>, ImagingError> {
    if imgs.is_empty() {
        return Ok(Vec::new());
    }
    let conv = rgb_all(imgs)?;
    let imgs: Vec<&Raster> = conv.iter().map(|c| c.as_ref()).collect();
    let img = imgs[0];
    let lin = linear(&o.base, false) && img.format().space == ColorSpace::Srgb;
    let colour = if img.format().mode.has_color() { 3 } else { 1 };
    match o.by {
        EqualizeBy::PerChannel => {
            let h = hist_many(&imgs, &o.base)?;
            let t: Vec<Option<Vec<f32>>> = (0..colour).map(|c| eq_table(&h.channels[c])).collect();
            let depth = h.depth;
            let (n, max) = match depth {
                Depth::U8 => (256, Some(255.0)),
                Depth::U16 => (65536, Some(65535.0)),
                Depth::F32 => (4096, None),
            };
            let bin = Binner { n, max, lo: 0.0, hi: 1.0 };
            if t.iter().all(|x| x.is_none()) {
                return Ok(imgs.iter().map(|i| (*i).clone()).collect());
            }
            let op = EqChan { t, bin, lin, depth };
            imgs.iter().map(|i| run(i, &o.base, false, &op)).collect()
        }
        EqualizeBy::Luma => {
            let f = img.format();
            let n = if f.depth == Depth::U8 || f.mode == Mode::Indexed { 256 } else { 4096 };
            let wl = linear(&o.base, false);
            let mut all = ChannelCounts::new(n);
            let mut works = Vec::with_capacity(imgs.len());
            for img in &imgs {
                let wk = Work::new(img, &o.base.filter(), wl)?;
                if !wk.empty() {
                    let (nc, alpha) = (wk.nc, wk.alpha);
                    let shell = Raster::shell(img.width(), img.height(), PixelFormat::GREY8)?;
                    let counts = wk.runner().items(shell.tile_count(), |t| {
                        let v = wk.read_straight(Src::Image(img), shell.tile_rect(t))?;
                        let mut c = vec![0u64; n];
                        for px in v.chunks_exact(nc) {
                            if alpha && px[nc - 1] == 0.0 {
                                continue;
                            }
                            let y = if colour == 1 { px[0] } else { luma3(px) };
                            if !y.is_nan() {
                                c[((y.clamp(0.0, 1.0) * n as f32) as usize).min(n - 1)] += 1;
                            }
                        }
                        Ok(c)
                    })?;
                    for c in counts {
                        for (a, b) in all.bins.iter_mut().zip(c) {
                            *a += b;
                        }
                    }
                }
                works.push(wk);
            }
            let t = eq_table(&all);
            let mut out = Vec::with_capacity(imgs.len());
            for (img, wk) in imgs.iter().zip(&works) {
                out.push(match &t {
                    _ if wk.empty() => wk.empty_result()?,
                    None => (*img).clone(),
                    Some(t) => run(img, &o.base, false, &EqLuma { t: t.clone(), n })?,
                });
            }
            Ok(out)
        }
    }
}
