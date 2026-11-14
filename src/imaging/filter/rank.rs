//! The median filter.

use super::shape::{Shape, Window};
use super::work::{around, Work};
use super::FilterOptions;
use crate::imaging::{Depth, Dither, ImagingError, Raster};

/// The largest median radius (and custom shape reach) for 8- and 16-bit images.
pub const MEDIAN_MAX_RADIUS: u32 = 255;

/// The largest median radius for float images (each result sorts its whole neighbourhood).
pub const MEDIAN_MAX_RADIUS_F32: u32 = 15;

/// Options for [`median`].
#[derive(Clone, Debug)]
pub struct Median {
    /// Neighbourhood radius (default 1: 3 x 3).
    pub radius: u32,
    /// Neighbourhood shape (default square).
    pub shape: Shape,
    /// Edge, threads and cancellation; light and dither are not used (results are input values).
    pub base: FilterOptions,
}

impl Default for Median {
    fn default() -> Self {
        Median { radius: 1, shape: Shape::Square, base: FilterOptions::default() }
    }
}

/// A two-level histogram of codes.
struct Hist {
    fine: Vec<u32>,
    coarse: Vec<u32>,
    shift: u32,
    total: u32,
}

impl Hist {
    fn new(bits: u32) -> Hist {
        let shift = if bits <= 8 { 4 } else { 8 };
        Hist { fine: vec![0; 1 << bits], coarse: vec![0; 1 << (bits - shift)], shift, total: 0 }
    }

    fn add(&mut self, v: u16) {
        self.fine[v as usize] += 1;
        self.coarse[(v >> self.shift) as usize] += 1;
        self.total += 1;
    }

    fn remove(&mut self, v: u16) {
        self.fine[v as usize] -= 1;
        self.coarse[(v >> self.shift) as usize] -= 1;
        self.total -= 1;
    }

    /// The `k`th smallest code (0-based); `k < total`.
    fn kth(&self, mut k: u32) -> u16 {
        let mut b = 0;
        while k >= self.coarse[b] {
            k -= self.coarse[b];
            b += 1;
        }
        let mut v = b << self.shift;
        while k >= self.fine[v] {
            k -= self.fine[v];
            v += 1;
        }
        v as u16
    }
}

/// The median of each channel over a neighbourhood: the lower middle value when the count is even.
///
/// Works on the stored values: the sRGB curve does not change which value is in the middle, so results are
/// exactly values of the input (8- and 16-bit use exact histograms; floats sort in IEEE total order, NaN last).
/// For images with alpha, alpha is the median of all the neighbourhood's alphas, while colour is the median over
/// the neighbours that are not fully transparent (so their junk colour never counts); with none, the pixel keeps
/// its colour.
///
/// The radius is at most [`MEDIAN_MAX_RADIUS`], or [`MEDIAN_MAX_RADIUS_F32`] for float images.
///
/// ```
/// use brightkiln::imaging::filter::{median, Median};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let img = Raster::from_bytes(5, 1, PixelFormat::GREY8, &[10, 10, 255, 10, 0]).unwrap();
/// let out = median(&img, &Median { radius: 1, ..Default::default() }).unwrap();
/// assert_eq!(out.to_bytes(), vec![10, 10, 10, 10, 0]); // the speck is gone
/// ```
pub fn median(img: &Raster, o: &Median) -> Result<Raster, ImagingError> {
    let base = FilterOptions { dither: Dither::None, ..o.base.clone() };
    let wk = Work::new(img, &base, false)?;
    let float = wk.out_fmt.depth == Depth::F32;
    let max = if float { MEDIAN_MAX_RADIUS_F32 } else { MEDIAN_MAX_RADIUS };
    let win = Window::new(&o.shape, o.radius, max)?;
    if wk.empty() {
        return wk.empty_result();
    }
    let (nc, alpha) = (wk.nc, wk.alpha);
    let (out_cells, in_cells) = win.steps();
    let cells: Vec<(i32, i32)> = win
        .rows
        .iter()
        .enumerate()
        .flat_map(|(j, row)| row.iter().map(move |&dx| (dx, j as i32 - win.up as i32)))
        .collect();
    let (scale, bits) = match wk.out_fmt.depth {
        Depth::U8 => (255.0f32, 8),
        _ => (65535.0, 16),
    };
    wk.output(|r| {
        let rect = around(r, win.left, win.right, win.up, win.down);
        let src = wk.read_straight(img, rect)?;
        let rw = rect.w as usize;
        let (w, h) = (r.w as usize, r.h as usize);
        // the value of channel c at window cell (dx, dy) of output pixel (x, y)
        let at = |x: usize, y: usize, dx: i32, dy: i32, c: usize| {
            let (bx, by) = ((x + win.left) as i32 + dx, (y + win.up) as i32 + dy);
            src[(by as usize * rw + bx as usize) * nc + c]
        };
        let opaque = |x: usize, y: usize, dx: i32, dy: i32| !alpha || at(x, y, dx, dy, nc - 1) > 0.0;
        let mut out = vec![0.0f32; w * h * nc];
        if float {
            let mut vals = Vec::with_capacity(cells.len());
            for y in 0..h {
                if y % 16 == 0 {
                    wk.check_cancel()?;
                }
                for x in 0..w {
                    for c in 0..nc {
                        let colour = alpha && c < nc - 1;
                        vals.clear();
                        vals.extend(
                            cells
                                .iter()
                                .filter(|&&(dx, dy)| !colour || opaque(x, y, dx, dy))
                                .map(|&(dx, dy)| at(x, y, dx, dy, c)),
                        );
                        out[(y * w + x) * nc + c] = if vals.is_empty() {
                            at(x, y, 0, 0, c)
                        } else {
                            let k = (vals.len() - 1) / 2;
                            *vals.select_nth_unstable_by(k, |a, b| a.total_cmp(b)).1
                        };
                    }
                }
            }
            return Ok(out);
        }
        let code = |v: f32| (v * scale).round() as u16;
        let mut hists: Vec<Hist> = (0..nc).map(|_| Hist::new(bits)).collect();
        for y in 0..h {
            if y % 16 == 0 {
                wk.check_cancel()?;
            }
            let add = |hists: &mut [Hist], x: usize, dx: i32, dy: i32, sign: bool| {
                let op = opaque(x, y, dx, dy);
                for (c, hist) in hists.iter_mut().enumerate() {
                    if alpha && c < nc - 1 && !op {
                        continue;
                    }
                    let v = code(at(x, y, dx, dy, c));
                    if sign {
                        hist.add(v)
                    } else {
                        hist.remove(v)
                    }
                }
            };
            for &(dx, dy) in &cells {
                add(&mut hists, 0, dx, dy, true);
            }
            for x in 0..w {
                if x > 0 {
                    for &(dx, dy) in &out_cells {
                        add(&mut hists, x - 1, dx, dy, false);
                    }
                    for &(dx, dy) in &in_cells {
                        add(&mut hists, x - 1, dx, dy, true);
                    }
                }
                for (c, hist) in hists.iter().enumerate() {
                    out[(y * w + x) * nc + c] =
                        if hist.total == 0 { at(x, y, 0, 0, c) } else { hist.kth((hist.total - 1) / 2) as f32 / scale };
                }
            }
            for &(dx, dy) in &cells {
                add(&mut hists, w - 1, dx, dy, false);
            }
        }
        Ok(out)
    })
}
