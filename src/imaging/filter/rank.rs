//! The median filter.

use super::shape::{Cells, Shape, Window};
use super::work::{around, gather, Src, Work};
use super::FilterOptions;
use crate::imaging::{Depth, Dither, ImagingError, Raster};
use crate::surface::Rect;
use std::collections::HashSet;

/// The largest median radius (and custom shape reach) for 8- and 16-bit images.
pub const MEDIAN_MAX_RADIUS: u32 = 255;

/// The largest median radius for float images (each result sorts its whole neighbourhood).
pub const MEDIAN_MAX_RADIUS_F32: u32 = 15;

/// Options for [`median`].
#[derive(Clone, Debug, PartialEq)]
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
    let cells: Vec<(i32, i32)> = win
        .rows
        .iter()
        .enumerate()
        .flat_map(|(j, row)| row.iter().map(move |&dx| (dx, j as i32 - win.up as i32)))
        .collect();
    if float {
        // the value of channel c at window cell (dx, dy) of output pixel (x, y)
        return wk.output(|r| {
            let rect = around(r, win.left, win.right, win.up, win.down);
            let src = wk.read_straight(Src::Image(img), rect)?;
            let rw = rect.w as usize;
            let (w, h) = (r.w as usize, r.h as usize);
            let at = |x: usize, y: usize, dx: i32, dy: i32, c: usize| {
                let (bx, by) = ((x + win.left) as i32 + dx, (y + win.up) as i32 + dy);
                src[(by as usize * rw + bx as usize) * nc + c]
            };
            let opaque = |x: usize, y: usize, dx: i32, dy: i32| !alpha || at(x, y, dx, dy, nc - 1) > 0.0;
            let mut out = vec![0.0f32; w * h * nc];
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
            Ok(out)
        });
    }
    let (scale, bits) = match wk.out_fmt.depth {
        Depth::U8 => (255.0f32, 8),
        _ => (65535.0, 16),
    };
    let square3 = o.radius == 1 && o.shape == Shape::Square;
    let steps = Steps::new(&cells);
    wk.output_codes(|r| {
        let rect = around(r, win.left, win.right, win.up, win.down);
        let src = codes(&wk, img, rect, scale)?;
        let ne = nc + 1;
        let rw = rect.w as usize;
        let (w, h) = (r.w as usize, r.h as usize);
        let mut out = vec![0u16; w * h * nc];
        // the pixel at window cell (dx, dy) of output pixel (x, y): its codes, then 1 if its colour counts
        let at = |x: usize, y: usize, dx: i32, dy: i32| {
            let (bx, by) = ((x + win.left) as i32 + dx, (y + win.up) as i32 + dy);
            let i = (by as usize * rw + bx as usize) * ne;
            &src[i..i + ne]
        };
        if square3 {
            // each column of three sorted once per row; the median of nine from three sorted columns
            let mut cols = vec![[0u16; 3]; rw * nc];
            let mut seen = vec![false; rw];
            let mut vals = [0u16; 9];
            for y in 0..h {
                if y % 16 == 0 {
                    wk.check_cancel()?;
                }
                for bx in 0..rw {
                    let p: [&[u16]; 3] = std::array::from_fn(|j| {
                        let i = ((y + j) * rw + bx) * ne;
                        &src[i..i + ne]
                    });
                    for c in 0..nc {
                        cols[bx * nc + c] = sort3(p[0][c], p[1][c], p[2][c]);
                    }
                    seen[bx] = p.iter().all(|q| q[nc] != 0);
                }
                for x in 0..w {
                    let all = seen[x] && seen[x + 1] && seen[x + 2];
                    for c in 0..nc {
                        let colour = alpha && c < nc - 1;
                        let o = &mut out[(y * w + x) * nc + c];
                        if !colour || all {
                            *o = median9_cols(cols[x * nc + c], cols[(x + 1) * nc + c], cols[(x + 2) * nc + c]);
                            continue;
                        }
                        let mut n = 0;
                        for k in 0..9i32 {
                            let p = at(x, y, k % 3 - 1, k / 3 - 1);
                            if p[nc] != 0 {
                                vals[n] = p[c];
                                n += 1;
                            }
                        }
                        *o = if n == 0 {
                            at(x, y, 0, 0)[c]
                        } else {
                            let v = &mut vals[..n];
                            v.sort_unstable();
                            v[(n - 1) / 2]
                        };
                    }
                }
            }
            return Ok(out);
        }
        let mut hists: Vec<Hist> = (0..nc).map(|_| Hist::new(bits)).collect();
        let add = |hists: &mut [Hist], x: usize, y: usize, cells: &[(i32, i32)], sign: bool| {
            for &(dx, dy) in cells {
                let p = at(x, y, dx, dy);
                for (c, hist) in hists.iter_mut().enumerate() {
                    if alpha && c < nc - 1 && p[nc] == 0 {
                        continue;
                    }
                    if sign {
                        hist.add(p[c])
                    } else {
                        hist.remove(p[c])
                    }
                }
            }
        };
        // a serpentine walk: right along even rows, left along odd ones, one step down between them
        add(&mut hists, 0, 0, &cells, true);
        for y in 0..h {
            if y % 16 == 0 {
                wk.check_cancel()?;
            }
            let right = y % 2 == 0;
            if y > 0 {
                let x = if right { 0 } else { w - 1 };
                add(&mut hists, x, y - 1, &steps.down.0, false);
                add(&mut hists, x, y, &steps.down.1, true);
            }
            for k in 0..w {
                let x = if right { k } else { w - 1 - k };
                if k > 0 {
                    let (prev, (gone, new)) = if right { (x - 1, &steps.right) } else { (x + 1, &steps.left) };
                    add(&mut hists, prev, y, gone, false);
                    add(&mut hists, x, y, new, true);
                }
                for (c, hist) in hists.iter().enumerate() {
                    out[(y * w + x) * nc + c] =
                        if hist.total == 0 { at(x, y, 0, 0)[c] } else { hist.kth((hist.total - 1) / 2) };
                }
            }
        }
        Ok(out)
    })
}

/// The cells leaving a window and entering it for one step right, left and down: those leaving relative to the
/// old position, those entering relative to the new one.
struct Steps {
    right: (Cells, Cells),
    left: (Cells, Cells),
    down: (Cells, Cells),
}

impl Steps {
    fn new(cells: &[(i32, i32)]) -> Steps {
        let set: HashSet<(i32, i32)> = cells.iter().copied().collect();
        let step = |(sx, sy): (i32, i32)| {
            let gone = cells.iter().copied().filter(|&(x, y)| !set.contains(&(x - sx, y - sy))).collect();
            let new = cells.iter().copied().filter(|&(x, y)| !set.contains(&(x + sx, y + sy))).collect();
            (gone, new)
        };
        Steps { right: step((1, 0)), left: step((-1, 0)), down: step((0, 1)) }
    }
}

/// Three values in order.
fn sort3(a: u16, b: u16, c: u16) -> [u16; 3] {
    let (lo, hi) = (a.min(b), a.max(b));
    [lo.min(c), lo.max(c).min(hi), hi.max(c)]
}

/// The median of nine values given as three sorted columns: the middle of the largest low, the middle middle and
/// the smallest high.
fn median9_cols(a: [u16; 3], b: [u16; 3], c: [u16; 3]) -> u16 {
    let lo = a[0].max(b[0]).max(c[0]);
    let mid = sort3(a[1], b[1], c[1])[1];
    let hi = a[2].min(b[2]).min(c[2]);
    sort3(lo, mid, hi)[1]
}

/// Reads `rect` of `img` (which may reach outside it) as the codes the 8- and 16-bit median works on: each pixel's
/// channel codes followed by 1 if its colour counts (it is not fully transparent), else 0. Stored values are read
/// as they are; edge colours and converted (indexed, CMYK) pixels are rounded from their working floats.
fn codes(wk: &Work, img: &Raster, rect: Rect, scale: f32) -> Result<Vec<u16>, ImagingError> {
    let (nc, alpha) = (wk.nc, wk.alpha);
    let ne = nc + 1;
    let from_floats = |f: &[f32], o: &mut [u16]| {
        for (p, q) in f.chunks_exact(nc).zip(o.chunks_exact_mut(ne)) {
            for c in 0..nc {
                q[c] = (p[c] * scale).round() as u16;
            }
            q[nc] = (!alpha || p[nc - 1] > 0.0) as u16;
        }
    };
    let mut out = vec![0u16; rect.w as usize * rect.h as usize * ne];
    if !wk.direct() {
        let f = wk.read_straight(Src::Image(img), rect)?;
        from_floats(&f, &mut out);
        return Ok(out);
    }
    let edge = wk.edge_px().map(|e| {
        let mut q = vec![0u16; ne];
        from_floats(e, &mut q);
        q
    });
    let deep = img.format().depth == Depth::U16;
    gather(rect, wk.edge(), (img.width(), img.height()), edge.as_deref(), ne, &mut out, |x, y, o| {
        img.row_runs(x, y, o.len() / ne, |dx, b| {
            let o = &mut o[dx * ne..];
            let n = if deep { b.len() / 2 } else { b.len() } / nc;
            for (k, q) in o.chunks_exact_mut(ne).take(n).enumerate() {
                for (c, v) in q[..nc].iter_mut().enumerate() {
                    let i = k * nc + c;
                    *v = if deep { u16::from_ne_bytes([b[2 * i], b[2 * i + 1]]) } else { b[i] as u16 };
                }
                q[nc] = (!alpha || q[nc - 1] > 0) as u16;
            }
        })
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median9_cols_matches_sorting() {
        let mut s = 0x2545_f491_4f6c_dd1du64;
        for i in 0..200_000 {
            let mut p = [0u16; 9];
            for v in &mut p {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                // few distinct values on some rounds, so ties are common
                *v = if i % 2 == 0 { (s % 4) as u16 } else { s as u16 };
            }
            let mut q = p;
            q.sort_unstable();
            let col = |k: usize| sort3(p[k], p[k + 3], p[k + 6]);
            assert_eq!(median9_cols(col(0), col(1), col(2)), q[4], "{p:?}");
        }
    }

    #[test]
    fn steps_move_the_window() {
        let custom = Shape::Custom { width: 3, height: 2, cells: vec![true, false, true, false, true, true] };
        for shape in [Shape::Square, Shape::Disk, custom] {
            for r in 0..4 {
                let win = Window::new(&shape, r, 10).unwrap();
                let cells: Vec<(i32, i32)> = win
                    .rows
                    .iter()
                    .enumerate()
                    .flat_map(|(j, row)| row.iter().map(move |&dx| (dx, j as i32 - win.up as i32)))
                    .collect();
                let s = Steps::new(&cells);
                for ((dx, dy), (gone, new)) in [((1, 0), &s.right), ((-1, 0), &s.left), ((0, 1), &s.down)] {
                    let old: HashSet<(i32, i32)> = cells.iter().copied().collect();
                    let moved: HashSet<(i32, i32)> = cells.iter().map(|&(x, y)| (x + dx, y + dy)).collect();
                    let g: HashSet<(i32, i32)> = gone.iter().copied().collect();
                    let n: HashSet<(i32, i32)> = new.iter().map(|&(x, y)| (x + dx, y + dy)).collect();
                    assert_eq!(g, old.difference(&moved).copied().collect());
                    assert_eq!(n, moved.difference(&old).copied().collect());
                }
            }
        }
    }
}
