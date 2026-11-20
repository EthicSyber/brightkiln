//! Morphology: dilate, erode, open and close.

use super::shape::{Shape, Window};
use super::work::{around, Src, Work};
use super::FilterOptions;
use crate::imaging::{Dither, ImagingError, Raster};
use crate::surface::Rect;
use std::cmp::Ordering;

/// The largest morphology radius (and custom shape reach).
pub const MORPHOLOGY_MAX_RADIUS: u32 = 4096;

/// Which morphology operation to run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MorphOp {
    /// The largest value over the neighbourhood: light areas grow (the default).
    #[default]
    Dilate,
    /// The smallest value: light areas shrink.
    Erode,
    /// Erode, then dilate: removes light specks and thin light lines.
    Open,
    /// Dilate, then erode: fills dark specks and small gaps.
    Close,
}

/// Which channels an operation changes; the others are copied unchanged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Channels {
    /// Every channel (the default).
    #[default]
    All,
    /// Grey or red, green and blue; not alpha.
    Colour,
    /// Only alpha (for selection masks kept in alpha). An image without alpha is returned unchanged.
    Alpha,
    /// The channels whose bits are set, by index in the result's channel order (grey or red = bit 0, then green,
    /// blue, and alpha last).
    Mask(u8),
}

impl Channels {
    fn has(self, c: usize, nc: usize, alpha: bool) -> bool {
        let is_alpha = alpha && c == nc - 1;
        match self {
            Channels::All => true,
            Channels::Colour => !is_alpha,
            Channels::Alpha => is_alpha,
            Channels::Mask(m) => m >> c & 1 == 1,
        }
    }
}

/// Options for [`morphology`].
#[derive(Clone, Debug, PartialEq)]
pub struct Morphology {
    /// The operation (default dilate).
    pub op: MorphOp,
    /// Neighbourhood radius (default 1).
    pub radius: u32,
    /// Neighbourhood shape (default square).
    pub shape: Shape,
    /// The channels to change (default all).
    pub channels: Channels,
    /// Edge, threads and cancellation; light and dither are not used (results are input values).
    pub base: FilterOptions,
}

impl Default for Morphology {
    fn default() -> Self {
        Morphology {
            op: MorphOp::Dilate,
            radius: 1,
            shape: Shape::Square,
            channels: Channels::All,
            base: FilterOptions::default(),
        }
    }
}

/// Grey-level morphology on any channels: dilate (maximum over the neighbourhood), erode (minimum), open and
/// close.
///
/// Works on the stored values, so results are exactly values of the input; floats compare in IEEE total order
/// (NaN above everything). For images with alpha, colour takes its maximum or minimum only over neighbours that
/// are not fully transparent (so their junk colour never counts; with none, the pixel keeps its colour), while
/// alpha uses every neighbour. Square neighbourhoods cost about the same at any radius; disks grow with the radius.
///
/// ```
/// use brightkiln::imaging::filter::{morphology, MorphOp, Morphology};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let img = Raster::from_bytes(6, 1, PixelFormat::GREY8, &[0, 0, 200, 0, 0, 0]).unwrap();
/// let grown = morphology(&img, &Morphology::default()).unwrap();
/// assert_eq!(grown.to_bytes(), vec![0, 200, 200, 200, 0, 0]);
/// let opened = morphology(&img, &Morphology { op: MorphOp::Open, ..Default::default() }).unwrap();
/// assert_eq!(opened.to_bytes(), vec![0; 6]); // the one-pixel speck is removed
/// ```
pub fn morphology(img: &Raster, o: &Morphology) -> Result<Raster, ImagingError> {
    let base = FilterOptions { dither: Dither::None, ..o.base.clone() };
    let wk = Work::new(img, &base, false)?;
    let win = Window::new(&o.shape, o.radius, MORPHOLOGY_MAX_RADIUS)?;
    if wk.empty() {
        return wk.empty_result();
    }
    let pass = |src: Src, dilate: bool, r: Rect| one(&wk, &win, o, src, dilate, r);
    match o.op {
        MorphOp::Dilate => wk.output(|r| pass(Src::Image(img), true, r)),
        MorphOp::Erode => wk.output(|r| pass(Src::Image(img), false, r)),
        MorphOp::Open | MorphOp::Close => {
            let first = o.op == MorphOp::Close;
            let mid = wk.build_floats(img.height(), |r| pass(Src::Image(img), first, r))?;
            wk.output(|r| pass(Src::Floats(&mid), !first, r))
        }
    }
}

/// Is `a` before `b` for this operation (the winner of a comparison)?
fn wins(a: f32, b: f32, dilate: bool) -> bool {
    let o = a.total_cmp(&b);
    if dilate {
        o == Ordering::Greater
    } else {
        o == Ordering::Less
    }
}

/// One dilation or erosion of a tile.
fn one(wk: &Work, win: &Window, o: &Morphology, src: Src, dilate: bool, r: Rect) -> Result<Vec<f32>, ImagingError> {
    let rect = around(r, win.left, win.right, win.up, win.down);
    let mut v = wk.read_straight(src, rect)?;
    let (nc, alpha) = (wk.nc, wk.alpha);
    let (rw, rh) = (rect.w as usize, rect.h as usize);
    let (w, h) = (r.w as usize, r.h as usize);
    let none = if dilate { f32::NEG_INFINITY } else { f32::INFINITY };
    // own values, kept for channels not changed and for colour with no visible neighbour
    let own: Vec<f32> = (0..h)
        .flat_map(|y| {
            let s = ((y + win.up) * rw + win.left) * nc;
            v[s..s + w * nc].to_vec()
        })
        .collect();
    if alpha {
        // transparent cells drop out of the colour comparisons
        for px in v.chunks_exact_mut(nc) {
            if px[nc - 1] <= 0.0 {
                px[..nc - 1].iter_mut().for_each(|c| *c = none);
            }
        }
    }
    let mut out = own.clone();
    let square = win.rows.iter().all(|row| row.len() == win.left + win.right + 1);
    for c in (0..nc).filter(|&c| o.channels.has(c, nc, alpha)) {
        wk.check_cancel()?;
        let plane: Vec<f32> = v.iter().skip(c).step_by(nc).copied().collect();
        let res = if square || matches!(o.shape, Shape::Disk) {
            spans(&plane, rw, rh, w, h, win, dilate)
        } else {
            direct(&plane, rw, w, h, win, dilate)
        };
        for (i, x) in res.into_iter().enumerate() {
            let colour = alpha && c < nc - 1;
            out[i * nc + c] = if colour && x == none { own[i * nc + c] } else { x };
        }
    }
    Ok(out)
}

/// Every window row is one span (square and disk): sliding maxima of each needed span width along the rows, then
/// the best of the rows for each result.
fn spans(p: &[f32], rw: usize, rh: usize, w: usize, h: usize, win: &Window, dilate: bool) -> Vec<f32> {
    let mut widths: Vec<(i32, i32)> = win.rows.iter().map(|r| (r[0], *r.last().unwrap())).collect();
    widths.sort_unstable();
    widths.dedup();
    // per distinct span (lo, hi): for every buffer row, the best over [x + lo, x + hi] for output columns x
    let mut tables = Vec::with_capacity(widths.len());
    for &(lo, hi) in &widths {
        let k = (hi - lo + 1) as usize;
        let start = (win.left as i32 + lo) as usize;
        let mut t = vec![0.0f32; rh * w];
        let (mut g, mut hh) = (vec![0.0f32; rw], vec![0.0f32; rw]);
        for y in 0..rh {
            let row = &p[y * rw..(y + 1) * rw];
            // van Herk / Gil-Werman: running best from each block start (g) and to each block end (hh)
            for i in 0..rw {
                g[i] = if i % k == 0 || wins(row[i], g[i - 1], dilate) { row[i] } else { g[i - 1] };
            }
            for i in (0..rw).rev() {
                hh[i] =
                    if i % k == k - 1 || i == rw - 1 || wins(row[i], hh[i + 1], dilate) { row[i] } else { hh[i + 1] };
            }
            for x in 0..w {
                let s = start + x;
                let (a, b) = (hh[s], g[s + k - 1]);
                t[y * w + x] = if wins(b, a, dilate) { b } else { a };
            }
        }
        tables.push(t);
    }
    let row_table: Vec<usize> =
        win.rows.iter().map(|r| widths.binary_search(&(r[0], *r.last().unwrap())).unwrap()).collect();
    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        let o = &mut out[y * w..(y + 1) * w];
        for (j, &ti) in row_table.iter().enumerate() {
            let src = &tables[ti][(y + j) * w..(y + j + 1) * w];
            if j == 0 {
                o.copy_from_slice(src);
            } else {
                for (a, &b) in o.iter_mut().zip(src) {
                    if wins(b, *a, dilate) {
                        *a = b;
                    }
                }
            }
        }
    }
    out
}

/// Any shape: the best over every cell.
fn direct(p: &[f32], rw: usize, w: usize, h: usize, win: &Window, dilate: bool) -> Vec<f32> {
    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut best: Option<f32> = None;
            for (j, row) in win.rows.iter().enumerate() {
                for &dx in row {
                    let v = p[(y + j) * rw + (x as i32 + win.left as i32 + dx) as usize];
                    if best.is_none_or(|b| wins(v, b, dilate)) {
                        best = Some(v);
                    }
                }
            }
            out[y * w + x] = best.unwrap_or(0.0);
        }
    }
    out
}
