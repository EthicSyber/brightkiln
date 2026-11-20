//! Kernels and convolution.

use super::line::Line;
use super::work::{around, check_reach, Work, MAX_REACH};
use super::{FilterOptions, Light};
use crate::imaging::{ImagingError, Raster};

/// A convolution kernel: a grid of weights with an anchor, the cell placed over the pixel being computed.
///
/// The kernel is not flipped: the result at (x, y) is the sum of `weight(i, j)` times the input at
/// (x + i - anchor x, y + j - anchor y). A separable kernel (made with [`Kernel::separable`]) is applied as a row
/// pass followed by a column pass, which is much faster for large kernels.
///
/// ```
/// use brightkiln::imaging::filter::Kernel;
/// let k = Kernel::new(3, 1, vec![1.0, 2.0, 1.0]).unwrap().normalized().unwrap();
/// assert_eq!(k.weights(), &[0.25, 0.5, 0.25]);
/// assert_eq!(k.anchor(), (1, 0));
/// let s = Kernel::separable(vec![1.0, 2.0, 1.0], vec![1.0, 0.0, -1.0]).unwrap();
/// assert_eq!((s.width(), s.height(), s.is_separable()), (3, 3, true));
/// assert_eq!(s.weight(0, 2), -1.0);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Kernel {
    w: u32,
    h: u32,
    ax: u32,
    ay: u32,
    weights: Vec<f32>,
    sep: Option<(Vec<f32>, Vec<f32>)>,
}

impl Default for Kernel {
    fn default() -> Self {
        Kernel::identity()
    }
}

fn check_weights(w: &[f32]) -> Result<(), ImagingError> {
    if w.iter().any(|v| !v.is_finite()) {
        return Err(ImagingError::invalid("kernel weights are finite"));
    }
    Ok(())
}

impl Kernel {
    /// A kernel of `w` x `h` weights given row by row, anchored at its centre (`(w - 1) / 2`, `(h - 1) / 2`,
    /// so left of and above the middle for even sizes). Fails unless there are `w * h` finite weights and each
    /// side is 1 to 65537 cells.
    pub fn new(w: u32, h: u32, weights: Vec<f32>) -> Result<Kernel, ImagingError> {
        if w == 0 || h == 0 || w as usize > 2 * MAX_REACH + 1 || h as usize > 2 * MAX_REACH + 1 {
            return Err(ImagingError::invalid("a kernel side is 1 to 65537 cells"));
        }
        if weights.len() as u64 != w as u64 * h as u64 {
            return Err(ImagingError::invalid("a kernel has width x height weights"));
        }
        check_weights(&weights)?;
        Ok(Kernel { w, h, ax: (w - 1) / 2, ay: (h - 1) / 2, weights, sep: None })
    }

    /// A separable kernel: weight (i, j) is `row[i] * col[j]`. Anchored at the centre, as [`Kernel::new`].
    pub fn separable(row: Vec<f32>, col: Vec<f32>) -> Result<Kernel, ImagingError> {
        check_weights(&row)?;
        check_weights(&col)?;
        let weights = col.iter().flat_map(|c| row.iter().map(move |r| r * c)).collect();
        let mut k = Kernel::new(row.len() as u32, col.len() as u32, weights)?;
        k.sep = Some((row, col));
        Ok(k)
    }

    /// The kernel that changes nothing (a single weight of 1).
    pub fn identity() -> Kernel {
        Kernel { w: 1, h: 1, ax: 0, ay: 0, weights: vec![1.0], sep: Some((vec![1.0], vec![1.0])) }
    }

    /// The same weights anchored at cell (`x`, `y`). Fails if that cell is outside the kernel.
    pub fn with_anchor(mut self, x: u32, y: u32) -> Result<Kernel, ImagingError> {
        if x >= self.w || y >= self.h {
            return Err(ImagingError::invalid("a kernel's anchor is one of its cells"));
        }
        self.ax = x;
        self.ay = y;
        Ok(self)
    }

    /// The same kernel scaled so its weights sum to 1. Fails if they sum to 0 (or nearly).
    pub fn normalized(mut self) -> Result<Kernel, ImagingError> {
        let s = self.sum();
        if s.abs() < 1e-12 {
            return Err(ImagingError::invalid("a kernel whose weights sum to 0 cannot be normalized"));
        }
        if let Some((row, col)) = &mut self.sep {
            let (rs, cs): (f64, f64) = (row.iter().map(|&v| v as f64).sum(), col.iter().map(|&v| v as f64).sum());
            row.iter_mut().for_each(|v| *v = (*v as f64 / rs) as f32);
            col.iter_mut().for_each(|v| *v = (*v as f64 / cs) as f32);
            self.weights = col.iter().flat_map(|c| row.iter().map(move |r| r * c)).collect();
        } else {
            self.weights.iter_mut().for_each(|v| *v = (*v as f64 / s) as f32);
        }
        Ok(self)
    }

    /// The row and column of a separable kernel.
    pub(crate) fn parts(&self) -> Option<(&[f32], &[f32])> {
        self.sep.as_ref().map(|(r, c)| (&r[..], &c[..]))
    }

    /// Width in cells.
    pub fn width(&self) -> u32 {
        self.w
    }

    /// Height in cells.
    pub fn height(&self) -> u32 {
        self.h
    }

    /// The anchor cell.
    pub fn anchor(&self) -> (u32, u32) {
        (self.ax, self.ay)
    }

    /// All weights, row by row.
    pub fn weights(&self) -> &[f32] {
        &self.weights
    }

    /// The weight of cell (`x`, `y`) (0 outside the kernel).
    pub fn weight(&self, x: u32, y: u32) -> f32 {
        if x < self.w && y < self.h {
            self.weights[(y * self.w + x) as usize]
        } else {
            0.0
        }
    }

    /// Whether the kernel was made separable (see [`Kernel::separable`]).
    pub fn is_separable(&self) -> bool {
        self.sep.is_some()
    }

    /// The sum of the weights.
    pub fn sum(&self) -> f64 {
        self.weights.iter().map(|&v| v as f64).sum()
    }

    /// Whether the kernel only averages: no negative weight and a sum of 1 (within 1e-4). Such kernels filter
    /// alpha with colour and work in linear light under [`Light::Auto`].
    pub fn is_smoothing(&self) -> bool {
        self.weights.iter().all(|&v| v >= 0.0) && (self.sum() - 1.0).abs() <= 1e-4
    }
}

/// Options for [`convolve`].
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Convolve {
    /// The kernel (default: the identity).
    pub kernel: Kernel,
    /// Added to every colour channel of the result (straight, normalized, in the working space); not to alpha,
    /// and not where the result is fully transparent.
    pub bias: f32,
    /// Edge, light, dither, threads and cancellation.
    pub base: FilterOptions,
}

/// Convolves an image with a kernel.
///
/// Under [`Light::Auto`] a smoothing kernel ([`Kernel::is_smoothing`]) works in linear light and filters alpha
/// along with colour (premultiplied, so transparent pixels' colour never bleeds in). Any other kernel (sharpening,
/// embossing, edge finding) works on the stored values and keeps each pixel's own alpha; in its sums each
/// neighbour counts as its colour mixed over the centre pixel's colour by the neighbour's alpha, so transparent
/// neighbours act as copies of the centre: no junk bleeds in and an opaque edge against transparency is not
/// brightened or darkened.
///
/// ```
/// use brightkiln::imaging::filter::{convolve, Convolve, Kernel};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let img = Raster::from_bytes(3, 1, PixelFormat::GREY8, &[0, 255, 0]).unwrap();
/// let edge = Kernel::new(3, 1, vec![-1.0, 0.0, 1.0]).unwrap();
/// let out = convolve(&img, &Convolve { kernel: edge, bias: 0.5, ..Default::default() }).unwrap();
/// assert_eq!(out.to_bytes(), vec![255, 128, 0]); // clamped edges: (255 - 0) / 255 + 0.5, 0.5, (0 - 255) / 255 + 0.5
/// ```
pub fn convolve(img: &Raster, o: &Convolve) -> Result<Raster, ImagingError> {
    let smooth = o.kernel.is_smoothing();
    let linear = match o.base.light {
        Light::Auto => smooth,
        l => l == Light::Linear,
    };
    convolve_with(img, &o.kernel, o.bias, &o.base, linear)
}

pub(crate) fn convolve_with(
    img: &Raster,
    k: &Kernel,
    bias: f32,
    base: &FilterOptions,
    linear: bool,
) -> Result<Raster, ImagingError> {
    let wk = Work::new(img, base, linear)?;
    if wk.empty() {
        return wk.empty_result();
    }
    let smooth = k.is_smoothing();
    let sum = k.sum() as f32;
    let finish = |r, mut v: Vec<f32>| -> Result<Vec<f32>, ImagingError> {
        if smooth || !wk.alpha {
            wk.unpremultiply(&mut v);
        } else {
            let own = wk.read(img, r)?;
            finish_keep_alpha(&wk, &mut v, &own, sum);
        }
        if bias != 0.0 {
            let colour = wk.nc - wk.alpha as usize;
            for px in v.chunks_exact_mut(wk.nc) {
                if !wk.alpha || px[wk.nc - 1] > 0.0 {
                    px[..colour].iter_mut().for_each(|c| *c += bias);
                }
            }
        }
        Ok(v)
    };
    let (ax, ay) = (k.ax as usize, k.ay as usize);
    let (bx, by) = (k.w as usize - 1 - ax, k.h as usize - 1 - ay);
    if let Some((row, col)) = &k.sep {
        let lx = Line::Taps { taps: row.clone(), anchor: ax };
        let ly = Line::Taps { taps: col.clone(), anchor: ay };
        return wk.separable(img, &lx, &ly, finish);
    }
    check_reach(ax.max(ay).max(bx).max(by))?;
    let nc = wk.nc;
    wk.output(|r| {
        let rect = around(r, ax, bx, ay, by);
        let src = wk.read(img, rect)?;
        let v = conv2d(&src, rect.w as usize, r.w as usize, r.h as usize, nc, k);
        finish(r, v)
    })
}

/// Colour of a non-smoothing kernel's result, where each neighbour counts as its colour mixed over the centre
/// pixel's colour by the neighbour's alpha (so transparent neighbours count as copies of the centre): with `v`
/// the premultiplied sums and `c0` the centre's straight colour, `v + c0 * (sum - v.alpha)`. No division by a
/// filtered alpha, so nothing is amplified. The pixel keeps its own alpha (colour 0 where that is 0).
pub(crate) fn finish_keep_alpha(wk: &Work, v: &mut [f32], own: &[f32], sum: f32) {
    let nc = wk.nc;
    for (px, o) in v.chunks_exact_mut(nc).zip(own.chunks_exact(nc)) {
        let a = o[nc - 1];
        let rest = sum - px[nc - 1];
        for (c, &oc) in px[..nc - 1].iter_mut().zip(&o[..nc - 1]) {
            *c = if a > 0.0 { *c + oc / a * rest } else { 0.0 };
        }
        px[nc - 1] = a;
    }
}

/// Direct 2-D convolution of a tile: rows of `in_w` pixels in, `w` x `h` pixels out; taps summed top to bottom,
/// left to right.
fn conv2d(src: &[f32], in_w: usize, w: usize, h: usize, nc: usize, k: &Kernel) -> Vec<f32> {
    let mut out = vec![0.0f32; w * h * nc];
    for (y, o) in out.chunks_exact_mut(w * nc).enumerate() {
        for j in 0..k.h as usize {
            let row = &src[(y + j) * in_w * nc..(y + j + 1) * in_w * nc];
            for i in 0..k.w as usize {
                let t = k.weights[j * k.w as usize + i];
                if t == 0.0 {
                    continue;
                }
                for (a, &b) in o.iter_mut().zip(&row[i * nc..(i + w) * nc]) {
                    *a += t * b;
                }
            }
        }
    }
    out
}
