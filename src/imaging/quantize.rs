//! Choosing palettes: the colour quantizer and fixed palettes.

use super::convert::ConvertOptions;
use super::{Depth, Dither, ImagingError, Mode, PixelFormat, Raster, Runner};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Options for [`quantize`] and [`Raster::to_indexed`].
#[derive(Clone, Debug, PartialEq)]
pub struct QuantizeOptions {
    /// Most colours in the palette, 1 to 256 (default 256), reserved entries included.
    pub colors: u16,
    /// Refinement passes (k-means) after the median cut (default 3); 0 keeps the median cut's colours.
    pub refine: u32,
    /// Entries always in the palette, first and in this order (a transparent entry, a game's fixed colours, ...).
    pub reserve: Vec<[u8; 4]>,
    /// Dithering when [`Raster::to_indexed`] maps pixels onto the palette (default none).
    pub dither: Dither,
    /// Threads for converting and mapping pixels (0, the default: one per core). Results never depend on it.
    pub threads: usize,
}

impl Default for QuantizeOptions {
    fn default() -> Self {
        QuantizeOptions { colors: 256, refine: 3, reserve: Vec::new(), dither: Dither::None, threads: 0 }
    }
}

/// A hasher for packed RGBA keys (deterministic, in-house).
#[derive(Default)]
pub(crate) struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }
    fn write_u32(&mut self, n: u32) {
        // the high half folded down: the table picks buckets by the low bits, which of the product alone depend
        // only on the key's low byte (alpha, 255 for every opaque colour)
        let h = (n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.0 = h ^ (h >> 32);
    }
}

/// A map keyed by a colour's bytes as a `u32`, with a quick hash (also the GIF writer's colour lookups).
pub(crate) type KeyMap<V> = HashMap<u32, V, BuildHasherDefault<KeyHasher>>;

/// A colour in the quantizer's space: premultiplied red, green, blue (x alpha, 0..=65025) and alpha x 255, the
/// space in which palette distances are measured.
type Point = [f64; 4];

fn point(c: [u8; 4]) -> Point {
    let a = c[3] as f64;
    [c[0] as f64 * a, c[1] as f64 * a, c[2] as f64 * a, a * 255.0]
}

fn colour(p: Point) -> [u8; 4] {
    let a = p[3] / 255.0;
    if a <= 0.0 {
        return [0; 4];
    }
    let ch = |v: f64| (v / a).round().clamp(0.0, 255.0) as u8;
    [ch(p[0]), ch(p[1]), ch(p[2]), a.round().clamp(1.0, 255.0) as u8]
}

fn dist(a: &Point, b: &Point) -> f64 {
    let mut d = 0.0;
    for (x, y) in a.iter().zip(b) {
        d += (x - y) * (x - y);
    }
    d
}

fn nearest(pal: &[Point], p: &Point) -> usize {
    let mut best = (f64::INFINITY, 0);
    for (i, q) in pal.iter().enumerate() {
        let d = dist(p, q);
        if d < best.0 {
            best = (d, i);
        }
    }
    best.1
}

/// A weighted sample for the median cut: position, weight (pixels) and colour key (for stable ordering).
struct Sample {
    p: Point,
    w: f64,
    key: u32,
}

/// Squared error of a group of samples around its weighted mean, per axis.
fn spread(s: &[Sample]) -> [f64; 4] {
    let (mut sw, mut sx, mut sxx) = (0.0, [0.0; 4], [0.0; 4]);
    for v in s {
        sw += v.w;
        for ((a, aa), p) in sx.iter_mut().zip(sxx.iter_mut()).zip(v.p) {
            *a += v.w * p;
            *aa += v.w * p * p;
        }
    }
    let mut out = [0.0; 4];
    for ((o, a), aa) in out.iter_mut().zip(sx).zip(sxx) {
        *o = (aa - a * a / sw).max(0.0);
    }
    out
}

fn mean(s: &[Sample]) -> Point {
    let (mut sw, mut sx) = (0.0, [0.0; 4]);
    for v in s {
        sw += v.w;
        for (a, p) in sx.iter_mut().zip(v.p) {
            *a += v.w * p;
        }
    }
    sx.map(|x| x / sw)
}

/// Median cut: splits the samples into at most `k` groups and returns each group's mean.
fn median_cut(s: &mut [Sample], k: usize) -> Vec<Point> {
    if k == 0 || s.is_empty() {
        return Vec::new();
    }
    let mut boxes: Vec<(usize, usize, f64)> = vec![(0, s.len(), spread(s).iter().sum())];
    while boxes.len() < k {
        let mut pick = None;
        for (i, b) in boxes.iter().enumerate() {
            if b.1 - b.0 > 1 && b.2 > 0.0 && pick.is_none_or(|j: usize| b.2 > boxes[j].2) {
                pick = Some(i);
            }
        }
        let Some(i) = pick else { break };
        let (lo, hi, _) = boxes[i];
        let part = &mut s[lo..hi];
        let sp = spread(part);
        let mut axis = 0;
        for k in 1..4 {
            if sp[k] > sp[axis] {
                axis = k;
            }
        }
        part.sort_by(|a, b| a.p[axis].total_cmp(&b.p[axis]).then(a.key.cmp(&b.key)));
        let total: f64 = part.iter().map(|v| v.w).sum();
        let mut acc = 0.0;
        let mut cut = part.len() - 1;
        for (j, v) in part.iter().enumerate() {
            acc += v.w;
            if acc * 2.0 >= total {
                cut = j + 1;
                break;
            }
        }
        let cut = lo + cut.clamp(1, part.len() - 1);
        boxes[i] = (lo, cut, spread(&s[lo..cut]).iter().sum());
        boxes.push((cut, hi, spread(&s[cut..hi]).iter().sum()));
    }
    boxes.iter().map(|b| mean(&s[b.0..b.1])).collect()
}

/// Above this many distinct colours, the median cut and refinement work on colours merged to 5 bits per channel.
const MERGE_ABOVE: usize = 32768;

/// Chooses a palette of at most [`QuantizeOptions::colors`] entries for an image (any format; deeper images are
/// read at 8 bits). Deterministic, and independent of the thread count.
///
/// - Reserved entries come first, as given.
/// - If the image's other colours fit, they are kept exactly: non-opaque colours first, then opaque ones, each in
///   order of first appearance (rows from the top left), so adding pixels of colours already present never
///   changes an existing index.
/// - Otherwise a median cut followed by refinement passes chooses the colours: non-opaque first, then opaque,
///   each by descending pixel count (ties by RGBA value).
///
/// Colours are compared with premultiplied alpha, so the colour of a fully transparent pixel does not matter: all
/// such pixels share one entry, `[0, 0, 0, 0]`, placed first among the non-opaque entries (unless a reserved entry
/// is fully transparent).
///
/// ```
/// use brightkiln::imaging::{quantize, PixelFormat, QuantizeOptions, Raster};
/// let px = [255, 0, 0, 255, 0, 0, 255, 255, 9, 9, 9, 0, 255, 0, 0, 255];
/// let img = Raster::from_bytes(4, 1, PixelFormat::RGBA8, &px).unwrap();
/// let pal = quantize(&img, &QuantizeOptions::default()).unwrap();
/// assert_eq!(pal, vec![[0, 0, 0, 0], [255, 0, 0, 255], [0, 0, 255, 255]]);
/// ```
pub fn quantize(img: &Raster, opts: &QuantizeOptions) -> Result<Vec<[u8; 4]>, ImagingError> {
    quantize_on(img, opts, &Runner::new(opts.threads))
}

/// [`quantize`] on `run`'s threads, stopping with an error of kind
/// [`ErrorKind::Cancelled`](super::ErrorKind::Cancelled) when its cancel flag is set (between refinement passes; the
/// palette is the same as without a flag).
///
/// ```
/// use brightkiln::imaging::{quantize, quantize_on, PixelFormat, QuantizeOptions, Raster};
/// use brightkiln::Runner;
/// let px = [255, 0, 0, 255, 0, 0, 255, 255];
/// let img = Raster::from_bytes(2, 1, PixelFormat::RGBA8, &px).unwrap();
/// let o = QuantizeOptions::default();
/// assert_eq!(quantize_on(&img, &o, &Runner::new(1)).unwrap(), quantize(&img, &o).unwrap());
/// ```
pub fn quantize_on(img: &Raster, opts: &QuantizeOptions, run: &Runner) -> Result<Vec<[u8; 4]>, ImagingError> {
    quantize_all_on(std::slice::from_ref(img), opts, run)
}

/// One palette for several rasters together (the frames of an animation), as [`quantize`] chooses one for one
/// raster: colours are counted over every raster, in order. Each raster is converted to 8-bit RGBA in turn, so
/// only one converted copy is held at a time.
///
/// ```
/// use brightkiln::imaging::{quantize_all, PixelFormat, QuantizeOptions, Raster};
/// let a = Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[255, 0, 0, 255]).unwrap();
/// let b = Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[0, 0, 255, 255]).unwrap();
/// let pal = quantize_all(&[a, b], &QuantizeOptions::default()).unwrap();
/// assert_eq!(pal, vec![[255, 0, 0, 255], [0, 0, 255, 255]]);
/// ```
pub fn quantize_all(rasters: &[Raster], opts: &QuantizeOptions) -> Result<Vec<[u8; 4]>, ImagingError> {
    quantize_all_on(rasters, opts, &Runner::new(opts.threads))
}

/// [`quantize_all`] on `run`'s threads, stopping with an error of kind
/// [`ErrorKind::Cancelled`](super::ErrorKind::Cancelled) between rasters and refinement passes when its cancel flag is
/// set (the palette is the same as without a flag).
pub fn quantize_all_on(rasters: &[Raster], opts: &QuantizeOptions, run: &Runner) -> Result<Vec<[u8; 4]>, ImagingError> {
    let co = ConvertOptions { threads: opts.threads, ..ConvertOptions::default() };
    let pixels = |k: usize| Ok(rasters[k].convert_on(PixelFormat::RGBA8, &co, run)?.to_bytes());
    quantize_pixels_on(rasters.len(), pixels, opts, run)
}

/// [`quantize`] over the pixels of several images together (one palette for all of them, as for the frames of an
/// animation): `pixels(i)` gives image `i` as 8-bit RGBA bytes, so only one is held at a time.
pub(crate) fn quantize_with(
    count: usize,
    pixels: impl FnMut(usize) -> Result<Vec<u8>, ImagingError>,
    opts: &QuantizeOptions,
) -> Result<Vec<[u8; 4]>, ImagingError> {
    quantize_pixels_on(count, pixels, opts, &Runner::new(1))
}

/// [`quantize_with`], stopping with an error of kind [`ErrorKind::Cancelled`](super::ErrorKind::Cancelled) between
/// images and refinement passes when `run`'s cancel flag is set (the palette is the same as without a flag).
pub(crate) fn quantize_pixels_on(
    count: usize,
    mut pixels: impl FnMut(usize) -> Result<Vec<u8>, ImagingError>,
    opts: &QuantizeOptions,
    run: &Runner,
) -> Result<Vec<[u8; 4]>, ImagingError> {
    let stop = || if run.cancelled() { Err(ImagingError::cancelled()) } else { Ok(()) };
    let limit = opts.colors as usize;
    if !(1..=256).contains(&limit) {
        return Err(ImagingError::invalid("a palette holds 1 to 256 colours"));
    }
    if opts.reserve.len() > limit {
        return Err(ImagingError::invalid("more reserved colours than the palette holds"));
    }
    // Distinct colours in order of first appearance, with their pixel counts.
    let mut index: KeyMap<usize> = KeyMap::default();
    let mut seen: Vec<([u8; 4], u64)> = Vec::new();
    for i in 0..count {
        stop()?;
        let px = pixels(i)?;
        for &c in px.as_chunks::<4>().0 {
            let c = if c[3] == 0 { [0; 4] } else { c };
            let n = seen.len();
            let i = *index.entry(u32::from_be_bytes(c)).or_insert(n);
            if i == n {
                seen.push((c, 0));
            }
            seen[i].1 += 1;
        }
    }
    let reserve = &opts.reserve;
    let budget = limit - reserve.len();
    let rest: Vec<([u8; 4], u64)> = seen.iter().copied().filter(|(c, _)| !reserve.contains(c)).collect();
    let mut pal = reserve.clone();
    if rest.len() <= budget {
        let clear = rest.iter().filter(|(c, _)| *c == [0; 4]);
        let translucent = rest.iter().filter(|(c, _)| c[3] < 255 && *c != [0; 4]);
        let opaque = rest.iter().filter(|(c, _)| c[3] == 255);
        pal.extend(clear.chain(translucent).chain(opaque).map(|(c, _)| *c));
        return Ok(pal);
    }
    let clear_entry = rest.iter().any(|(c, _)| *c == [0; 4]) && !reserve.iter().any(|r| r[3] == 0);
    let k = budget - clear_entry as usize;
    let mut samples = samples(rest.iter().filter(|(c, _)| *c != [0; 4]).copied());
    let mut fixed: Vec<Point> = reserve.iter().map(|&c| point(c)).collect();
    if clear_entry {
        fixed.push(point([0; 4]));
    }
    let mut found: Vec<[u8; 4]> = median_cut(&mut samples, k).into_iter().map(colour).collect();
    for _ in 0..opts.refine {
        stop()?;
        let all: Vec<Point> = fixed.iter().copied().chain(found.iter().map(|&c| point(c))).collect();
        let mut sums = vec![(0.0f64, [0.0f64; 4]); found.len()];
        for s in &samples {
            let j = nearest(&all, &s.p);
            if j >= fixed.len() {
                let e = &mut sums[j - fixed.len()];
                e.0 += s.w;
                for (a, p) in e.1.iter_mut().zip(s.p) {
                    *a += s.w * p;
                }
            }
        }
        for (f, (w, sx)) in found.iter_mut().zip(sums) {
            if w > 0.0 {
                *f = colour(sx.map(|x| x / w));
            }
        }
    }
    stop()?;
    // Drop duplicates of earlier entries, then order by use.
    let mut taken: Vec<[u8; 4]> = fixed.iter().map(|&p| colour(p)).collect();
    taken.truncate(reserve.len());
    let mut uniq: Vec<[u8; 4]> = Vec::new();
    for c in found {
        let dup = taken.contains(&c) || uniq.contains(&c) || (clear_entry && c == [0; 4]);
        if !dup {
            uniq.push(c);
        }
    }
    let all: Vec<Point> = fixed.iter().copied().chain(uniq.iter().map(|&c| point(c))).collect();
    let mut counts = vec![0.0f64; uniq.len()];
    for s in &samples {
        let j = nearest(&all, &s.p);
        if j >= fixed.len() {
            counts[j - fixed.len()] += s.w;
        }
    }
    let mut order: Vec<(bool, f64, [u8; 4])> = uniq.iter().zip(counts).map(|(&c, n)| (c[3] == 255, n, c)).collect();
    order.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)).then(a.2.cmp(&b.2)));
    if clear_entry {
        pal.push([0; 4]);
    }
    pal.extend(order.into_iter().map(|(_, _, c)| c));
    Ok(pal)
}

/// Weighted samples of the distinct colours, merged to 5 bits per channel when there are very many.
fn samples(colours: impl Iterator<Item = ([u8; 4], u64)>) -> Vec<Sample> {
    let list: Vec<([u8; 4], u64)> = colours.collect();
    if list.len() <= MERGE_ABOVE {
        return list.iter().map(|&(c, n)| Sample { p: point(c), w: n as f64, key: u32::from_be_bytes(c) }).collect();
    }
    let mut index: KeyMap<usize> = KeyMap::default();
    let mut merged: Vec<Sample> = Vec::new();
    for (c, n) in list {
        let key = u32::from_be_bytes(c.map(|v| v >> 3));
        let len = merged.len();
        let i = *index.entry(key).or_insert(len);
        if i == len {
            merged.push(Sample { p: [0.0; 4], w: 0.0, key });
        }
        let (s, w, p) = (&mut merged[i], n as f64, point(c));
        s.w += w;
        for (a, v) in s.p.iter_mut().zip(p) {
            *a += w * v;
        }
    }
    for s in &mut merged {
        let w = s.w;
        s.p = s.p.map(|v| v / w);
    }
    merged
}

impl Raster {
    /// An indexed copy of this raster: chooses a palette with [`quantize`] and maps every pixel to its nearest
    /// entry (with [`QuantizeOptions::dither`]).
    ///
    /// ```
    /// use brightkiln::imaging::{Mode, PixelFormat, QuantizeOptions, Raster};
    /// let px = [200, 10, 10, 255, 10, 200, 10, 255, 200, 10, 10, 255];
    /// let img = Raster::from_bytes(3, 1, PixelFormat::RGBA8, &px).unwrap();
    /// let ix = img.to_indexed(&QuantizeOptions::default()).unwrap();
    /// assert_eq!(ix.format().mode, Mode::Indexed);
    /// assert_eq!(ix.to_bytes(), vec![0, 1, 0]);
    /// assert_eq!(ix.palette(), &[[200, 10, 10, 255], [10, 200, 10, 255]]);
    /// ```
    pub fn to_indexed(&self, opts: &QuantizeOptions) -> Result<Raster, ImagingError> {
        self.to_indexed_on(opts, &Runner::new(opts.threads))
    }

    /// [`Raster::to_indexed`] on `run`'s threads, stopping with an error of kind
    /// [`ErrorKind::Cancelled`](super::ErrorKind::Cancelled) when its cancel flag is set (the result is the same as
    /// without a flag).
    pub fn to_indexed_on(&self, opts: &QuantizeOptions, run: &Runner) -> Result<Raster, ImagingError> {
        let pal = quantize_on(self, opts, run)?;
        let co = ConvertOptions {
            palette: Some(pal),
            dither: opts.dither,
            threads: opts.threads,
            ..ConvertOptions::default()
        };
        self.convert_on(PixelFormat::new(Mode::Indexed, Depth::U8), &co, run)
    }
}

/// A palette of evenly spaced levels per channel (`r` x `g` x `b` opaque colours, at most 256), red changing
/// slowest. A channel with one level is 0.
///
/// ```
/// use brightkiln::imaging::uniform_palette;
/// let p = uniform_palette(6, 6, 6).unwrap(); // the 216 "web-safe" colours
/// assert_eq!(p.len(), 216);
/// assert_eq!((p[0], p[1], p[215]), ([0, 0, 0, 255], [0, 0, 51, 255], [255, 255, 255, 255]));
/// assert!(uniform_palette(8, 8, 8).is_err());
/// ```
pub fn uniform_palette(r: u8, g: u8, b: u8) -> Result<Vec<[u8; 4]>, ImagingError> {
    if r == 0 || g == 0 || b == 0 || r as u32 * g as u32 * b as u32 > 256 {
        return Err(ImagingError::invalid("a uniform palette needs 1 or more levels per channel, 256 colours at most"));
    }
    let (lr, lg, lb) = (levels(r as u16), levels(g as u16), levels(b as u16));
    let mut out = Vec::new();
    for &rv in &lr {
        for &gv in &lg {
            for &bv in &lb {
                out.push([rv, gv, bv, 255]);
            }
        }
    }
    Ok(out)
}

/// A palette of `n` evenly spaced opaque greys (1 to 256) from black to white (a single grey is black).
///
/// ```
/// use brightkiln::imaging::grey_palette;
/// assert_eq!(grey_palette(3).unwrap(), vec![[0, 0, 0, 255], [128, 128, 128, 255], [255, 255, 255, 255]]);
/// ```
pub fn grey_palette(n: u16) -> Result<Vec<[u8; 4]>, ImagingError> {
    if !(1..=256).contains(&n) {
        return Err(ImagingError::invalid("a grey palette has 1 to 256 entries"));
    }
    Ok(levels(n).into_iter().map(|v| [v, v, v, 255]).collect())
}

fn levels(n: u16) -> Vec<u8> {
    if n == 1 {
        return vec![0];
    }
    let d = n as u32 - 1;
    (0..n as u32).map(|i| ((i * 255 + d / 2) / d) as u8).collect()
}
