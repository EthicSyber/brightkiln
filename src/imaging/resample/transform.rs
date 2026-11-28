//! Affine transforms: lossless moves, the separable route for axis-aligned scales, nearest picks and the 2D
//! sampler.

use super::affine::{Affine, Footprint};
use super::crop::{copy_region, for_edge};
use super::kernel::Table;
use super::{resize, result_format, Resize, Sampler};
use crate::imaging::convert::encode_color;
use crate::imaging::filter::work::Work;
use crate::imaging::filter::{FilterOptions, Light};
use crate::imaging::{ConvertOptions, Edge, ImagingError, Orientation, Raster, Runner};
use crate::surface::Rect;

/// The most working floats one source read of the 2D sampler holds before its block of outputs is split.
pub(super) const BLOCK: usize = 1 << 20;
/// The most source pixels one output pixel's window may cover.
pub(super) const MAX_WINDOW: f64 = (1u64 << 22) as f64;
/// The farthest a source read may lie from the image.
pub(super) const MAX_COORD: f64 = (1u64 << 30) as f64;
/// How close (in source pixels) a mapped corner centre may come to the image's border before a pick counts as
/// possibly reading outside it.
pub(super) const MARGIN: f64 = 1e-6;

/// The output rectangle of a [`transform`], in output coordinates (where the map puts the source).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Frame {
    /// The whole-pixel bounds of the transformed image ([`Affine::bounds`]; the default).
    #[default]
    Fit,
    /// The source's own size, at the origin.
    Same,
    /// This rectangle.
    Rect(Rect),
}

/// Options for [`transform`] and [`rotate`].
#[derive(Clone, Debug, PartialEq)]
pub struct Transform {
    /// The kernel (default [`Sampler::Lanczos3`]).
    pub sampler: Sampler,
    /// The output rectangle (default [`Frame::Fit`]).
    pub frame: Frame,
    /// The edge (here [`Edge::Transparent`] by default), the light (linear by default), dither, threads and
    /// cancel flag.
    pub base: FilterOptions,
}

impl Default for Transform {
    fn default() -> Transform {
        Transform {
            sampler: Sampler::default(),
            frame: Frame::Fit,
            base: FilterOptions { edge: Edge::Transparent, ..FilterOptions::default() },
        }
    }
}

/// `img` mapped through `m` (source to output) into the output rectangle `t.frame` (see the
/// [module documentation](super) for how pixels are sampled and which maps are exact moves).
///
/// ```
/// use brightkiln::imaging::resample::{transform, Affine, Frame, Transform};
/// use brightkiln::imaging::{Orientation, PixelFormat, Raster};
///
/// let img = Raster::from_bytes(3, 2, PixelFormat::GREY8, &[1, 2, 3, 4, 5, 6]).unwrap();
/// // a quarter turn is a lossless move: the same bytes as orient()
/// let turned = transform(&img, &Affine::rotate(90.0), &Transform::default()).unwrap();
/// assert_eq!(turned.to_bytes(), img.orient(Orientation::Rotate90).unwrap().to_bytes());
/// // a move by half a pixel is resampled; the uncovered edge is transparent (here black, as grey has no alpha)
/// let t = Transform { frame: Frame::Same, ..Default::default() };
/// let moved = transform(&img, &Affine::translate(0.5, 0.0), &t).unwrap();
/// assert_eq!((moved.width(), moved.height()), (3, 2));
/// ```
pub fn transform(img: &Raster, m: &Affine, t: &Transform) -> Result<Raster, ImagingError> {
    if !m.is_finite() {
        return Err(ImagingError::invalid("the transform must be finite"));
    }
    let frame = match t.frame {
        Frame::Fit => m
            .bounds(img.width(), img.height())
            .ok_or_else(|| ImagingError::limit("the transformed image is too large"))?,
        Frame::Same => Rect { x: 0, y: 0, w: img.width() as i32, h: img.height() as i32 },
        Frame::Rect(r) => r,
    };
    run(img, m, frame, t)
}

/// `img` turned by `deg` degrees (clockwise on screen) about its centre. With [`Frame::Fit`] the output is the
/// smallest whole-pixel size that holds the turned image, with the image's centre at its centre (so quarter turns
/// are lossless moves); [`Frame::Same`] keeps the source size, centred; a [`Frame::Rect`] is given in the
/// coordinates of the fitted output.
///
/// ```
/// use brightkiln::imaging::resample::{rotate, Transform};
/// use brightkiln::imaging::{PixelFormat, Raster};
///
/// let mut img = Raster::new(40, 30, PixelFormat::RGBA8).unwrap();
/// img.fill([1.0, 0.5, 0.0, 1.0]);
/// let turned = rotate(&img, 30.0, &Transform::default()).unwrap();
/// assert_eq!((turned.width(), turned.height()), (50, 46));
/// assert_eq!(turned.get_pixel(0, 0).unwrap()[3], 0.0); // a transparent corner
/// assert_eq!(turned.get_pixel(25, 23), img.get_pixel(0, 0)); // the inside keeps its colour
/// ```
pub fn rotate(img: &Raster, deg: f64, t: &Transform) -> Result<Raster, ImagingError> {
    let r = Affine::rotate(deg);
    if !r.is_finite() {
        return Err(ImagingError::invalid("the angle must be finite"));
    }
    let fit = r.bounds(img.width(), img.height()).ok_or_else(|| ImagingError::limit("the image is too large"))?;
    let (w, h) = (img.width() as f64, img.height() as f64);
    let (tw, th, frame) = match t.frame {
        Frame::Fit => (fit.w as f64, fit.h as f64, Rect { x: 0, y: 0, ..fit }),
        Frame::Same => (w, h, Rect { x: 0, y: 0, w: w as i32, h: h as i32 }),
        Frame::Rect(rect) => (fit.w as f64, fit.h as f64, rect),
    };
    let m =
        Affine { c: tw / 2.0 - (r.a * w / 2.0 + r.b * h / 2.0), f: th / 2.0 - (r.d * w / 2.0 + r.e * h / 2.0), ..r };
    run(img, &m, frame, t)
}

impl Raster {
    /// The image turned a quarter turn clockwise (as [`orient`](Raster::orient) with
    /// [`Orientation::Rotate90`]): every format, moved exactly.
    ///
    /// ```
    /// use brightkiln::imaging::{PixelFormat, Raster};
    ///
    /// let img = Raster::from_bytes(2, 1, PixelFormat::GREY8, &[1, 2]).unwrap();
    /// assert_eq!(img.rotate90().unwrap().to_bytes(), [1, 2]); // now one column, top to bottom
    /// assert_eq!(img.rotate270().unwrap().to_bytes(), [2, 1]);
    /// assert_eq!(img.flip_horizontal().unwrap().to_bytes(), [2, 1]);
    /// ```
    pub fn rotate90(&self) -> Result<Raster, ImagingError> {
        self.orient(Orientation::Rotate90)
    }

    /// The image turned half a turn.
    pub fn rotate180(&self) -> Result<Raster, ImagingError> {
        self.orient(Orientation::Rotate180)
    }

    /// The image turned a quarter turn anticlockwise.
    pub fn rotate270(&self) -> Result<Raster, ImagingError> {
        self.orient(Orientation::Rotate270)
    }

    /// The image mirrored left to right.
    pub fn flip_horizontal(&self) -> Result<Raster, ImagingError> {
        self.orient(Orientation::MirrorHorizontal)
    }

    /// The image mirrored top to bottom.
    pub fn flip_vertical(&self) -> Result<Raster, ImagingError> {
        self.orient(Orientation::MirrorVertical)
    }
}

/// How a transform is carried out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Route {
    /// A byte move: the source turned by `o`, its top left at (`x`, `y`) in output coordinates.
    Lossless { o: Orientation, x: i64, y: i64 },
    /// The source turned by `o` (at unit scale, top left at the origin), then scaled by (`sx`, `sy`) and moved
    /// by (`tx`, `ty`): 3b1's separable resize.
    Resize { o: Orientation, sx: f64, sy: f64, tx: f64, ty: f64 },
    /// A nearest pick of the source pixel under each mapped centre.
    Nearest,
    /// The 2D sampler.
    Sample,
}

/// The orientation, scales and offsets of a map whose linear part is a signed permutation times a positive
/// diagonal (`None` for other maps), for a source `w` x `h`.
fn axis_aligned(m: &Affine, w: f64, h: f64) -> Option<Route> {
    let neg = |v: f64| if v < 0.0 { v } else { 0.0 };
    let (o, sx, sy, tx, ty) = if m.b == 0.0 && m.d == 0.0 && m.a != 0.0 && m.e != 0.0 {
        let o = match (m.a > 0.0, m.e > 0.0) {
            (true, true) => Orientation::Normal,
            (false, true) => Orientation::MirrorHorizontal,
            (false, false) => Orientation::Rotate180,
            (true, false) => Orientation::MirrorVertical,
        };
        (o, m.a.abs(), m.e.abs(), m.c + neg(m.a) * w, m.f + neg(m.e) * h)
    } else if m.a == 0.0 && m.e == 0.0 && m.b != 0.0 && m.d != 0.0 {
        let o = match (m.b > 0.0, m.d > 0.0) {
            (true, true) => Orientation::Transpose,
            (false, true) => Orientation::Rotate90,
            (false, false) => Orientation::Transverse,
            (true, false) => Orientation::Rotate270,
        };
        (o, m.b.abs(), m.d.abs(), m.c + neg(m.b) * h, m.f + neg(m.d) * w)
    } else {
        return None;
    };
    Some(Route::Resize { o, sx, sy, tx, ty })
}

/// The route for `m` over a `w` x `h` source into `frame` with `sampler`.
pub(crate) fn route(m: &Affine, (w, h): (u32, u32), frame: Rect, sampler: Sampler) -> Route {
    let near = |v: f64| v.abs() <= MAX_COORD;
    if let Some(Route::Resize { o, sx, sy, tx, ty }) = axis_aligned(m, w as f64, h as f64) {
        if sx == 1.0 && sy == 1.0 && tx == tx.floor() && ty == ty.floor() && near(tx) && near(ty) {
            return Route::Lossless { o, x: tx as i64, y: ty as i64 };
        }
        let win = [(frame.x as f64 - tx) / sx, (frame.y as f64 - ty) / sy, frame.w as f64 / sx, frame.h as f64 / sy];
        let ok = win.iter().all(|v| v.is_finite() && v.abs() <= MAX_COORD / 2.0)
            && (frame.w == 0 || win[2] > 0.0)
            && (frame.h == 0 || win[3] > 0.0);
        if sampler != Sampler::Nearest && ok {
            return Route::Resize { o, sx, sy, tx, ty };
        }
    }
    if sampler == Sampler::Nearest {
        Route::Nearest
    } else {
        Route::Sample
    }
}

fn run(img: &Raster, m: &Affine, frame: Rect, t: &Transform) -> Result<Raster, ImagingError> {
    if frame.w < 0 || frame.h < 0 {
        return Err(ImagingError::invalid("the output rectangle must not have a negative size"));
    }
    let inv = m.inverse().ok_or_else(|| ImagingError::invalid("the transform must not be singular"))?;
    let edge = t.base.edge;
    let colour_edge = matches!(edge, Edge::Transparent | Edge::Constant(_));
    let (fw, fh) = (frame.w as u32, frame.h as u32);
    let (iw, ih) = (img.width(), img.height());
    let picks = t.sampler == Sampler::Nearest;
    let r = route(m, (iw, ih), frame, t.sampler);
    if fw == 0 || fh == 0 || iw == 0 || ih == 0 {
        return empty_frame(img, edge, picks || matches!(r, Route::Lossless { .. }), (fw, fh));
    }
    let mut runner = Runner::new(t.base.threads);
    if let Some(c) = &t.base.cancel {
        runner = runner.with_cancel(c.clone());
    }
    match r {
        Route::Lossless { o, x, y } => {
            let (ow, oh) = if o.swaps_size() { (ih, iw) } else { (iw, ih) };
            let (rx, ry) = (frame.x as i64 - x, frame.y as i64 - y);
            let inside = rx >= 0 && ry >= 0 && rx + fw as i64 <= ow as i64 && ry + fh as i64 <= oh as i64;
            let src = if inside { img.clone() } else { for_edge(img, edge)? };
            let turned = src.orient(o)?;
            copy_region(&turned, (rx, ry), (fw, fh), edge, &runner)
        }
        Route::Resize { o, sx, sy, tx, ty } => {
            let turned = img.orient(o)?;
            let win = [(frame.x as f64 - tx) / sx, (frame.y as f64 - ty) / sy, fw as f64 / sx, fh as f64 / sy];
            resize(&turned, fw, fh, &Resize { sampler: t.sampler, src: Some(win), base: t.base.clone() })
        }
        Route::Nearest => nearest(img, &inv, frame, edge, &runner),
        Route::Sample => {
            let linear = t.base.light != Light::Stored;
            let work = Work::sized(img, &t.base, linear, (fw, fh))?;
            Sampling::new(img, &work, m, inv, frame, t.sampler, colour_edge)?.run()
        }
    }
}

/// The result when the image or the frame has no pixels: `fw` x `fh` of the edge, in the source's format when
/// `keeps` (picks and byte moves), else in the resampled format.
pub(super) fn empty_frame(img: &Raster, edge: Edge, keeps: bool, (fw, fh): (u32, u32)) -> Result<Raster, ImagingError> {
    let src = if keeps && fw > 0 && fh > 0 { for_edge(img, edge)? } else { img.clone() };
    let fmt = if keeps { src.format() } else { result_format(img) };
    let mut out = Raster::new(fw, fh, fmt)?;
    if fmt == img.format() && !img.palette().is_empty() {
        out.set_palette(img.palette().to_vec())?;
    }
    if fw > 0 && fh > 0 {
        match edge {
            Edge::Transparent => {}
            Edge::Constant(c) => out.fill(c),
            _ => return Err(ImagingError::invalid("an empty image has no edge pixels to repeat")),
        }
    }
    Ok(out)
}

/// Whether the centre of some pixel of `frame` maps (through `inv`) outside a `w` x `h` source, or within
/// [`MARGIN`] of its border: the corners decide, as the mapped centres lie in their convex hull.
fn reaches_outside(inv: &Affine, frame: Rect, (w, h): (u32, u32)) -> bool {
    let (x0, y0) = (frame.x as f64 + 0.5, frame.y as f64 + 0.5);
    let (x1, y1) = (x0 + frame.w as f64 - 1.0, y0 + frame.h as f64 - 1.0);
    [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].iter().any(|&(x, y)| {
        let (sx, sy) = inv.apply(x, y);
        !(sx >= MARGIN && sy >= MARGIN && sx <= w as f64 - MARGIN && sy <= h as f64 - MARGIN)
    })
}

/// The source index `v` (any `f64`) as an `i64` index along an axis of `n`, through `edge`.
pub(super) fn pick_index(v: f64, n: u32, edge: Edge) -> Option<u32> {
    let k = v.floor().clamp(-MAX_COORD * 4.0, MAX_COORD * 4.0) as i64;
    edge.map(k, n as i64).map(|k| k as u32)
}

/// Nearest pick: each output pixel is the stored source pixel under its mapped centre, in the source's format
/// (an indexed source is converted only when a pick may fall outside it and the edge is a colour).
fn nearest(img: &Raster, inv: &Affine, frame: Rect, edge: Edge, runner: &Runner) -> Result<Raster, ImagingError> {
    let (w, h) = (img.width(), img.height());
    let outside = reaches_outside(inv, frame, (w, h));
    let src = if outside { for_edge(img, edge)? } else { img.clone() };
    let fmt = src.format();
    let bpp = fmt.bytes_per_pixel();
    let edge_px = match (outside, edge) {
        (true, Edge::Transparent) => Some(vec![0u8; bpp]),
        (true, Edge::Constant(c)) => Some(encode_color(c, fmt, &ConvertOptions::default())?),
        _ => None,
    };
    let out = runner.map_tiles(frame.w as u32, frame.h as u32, fmt, |r, px| {
        let rw = r.w as usize * bpp;
        for (j, row) in px.chunks_exact_mut(rw).enumerate() {
            let oy = frame.y as f64 + (r.y as usize + j) as f64 + 0.5;
            for (i, d) in row.chunks_exact_mut(bpp).enumerate() {
                let ox = frame.x as f64 + (r.x as usize + i) as f64 + 0.5;
                let (sx, sy) = inv.apply(ox, oy);
                match (pick_index(sx, w, edge), pick_index(sy, h, edge), &edge_px) {
                    (Some(x), Some(y), _) => src.raw_row(x, y, d),
                    (_, _, Some(e)) => d.copy_from_slice(e),
                    // within the margin a rounding may land just outside: take the border pixel
                    _ => {
                        let x = pick_index(sx, w, Edge::Clamp).unwrap_or(0);
                        let y = pick_index(sy, h, Edge::Clamp).unwrap_or(0);
                        src.raw_row(x, y, d)
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok(out.with_palette(src.palette().to_vec()))
}

/// One run of the 2D sampler.
struct Sampling<'a> {
    img: &'a Raster,
    work: &'a Work,
    inv: Affine,
    frame: Rect,
    table: Table,
    fp: Footprint,
    /// The window's reach from its centre along x and y.
    reach: (f64, f64),
    colour_edge: bool,
}

/// A block of output pixels of one tile, relative to the tile: (x, y, w, h).
type Block = (usize, usize, usize, usize);

impl<'a> Sampling<'a> {
    fn new(
        img: &'a Raster,
        work: &'a Work,
        m: &Affine,
        inv: Affine,
        frame: Rect,
        sampler: Sampler,
        colour_edge: bool,
    ) -> Result<Sampling<'a>, ImagingError> {
        let fp = Footprint::of(m.linear());
        let reach = fp.reach(sampler.radius());
        let span = |r: f64| 2.0 * r.ceil() + 2.0;
        let taps = span(reach.0) * span(reach.1);
        if taps.is_nan() || taps > MAX_WINDOW {
            return Err(ImagingError::limit("a transformed pixel would read too many source pixels"));
        }
        Ok(Sampling { img, work, inv, frame, table: Table::new(sampler), fp, reach, colour_edge })
    }

    fn run(&self) -> Result<Raster, ImagingError> {
        let nc = self.work.nc;
        self.work.output(|r| {
            let (tw, th) = (r.w as usize, r.h as usize);
            let mut out = vec![0.0f32; tw * th * nc];
            let mut edge = vec![false; tw * th];
            self.block(r, (0, 0, tw, th), &mut out, &mut edge)?;
            self.work.unpremultiply(&mut out);
            if let Some(e) = self.work.edge_px() {
                for (px, _) in out.chunks_exact_mut(nc).zip(&edge).filter(|p| *p.1) {
                    px.copy_from_slice(e);
                }
            }
            Ok(out)
        })
    }

    /// The source centre of output pixel (`x`, `y`) of tile `r`, minus 0.5 (so source pixel `k` lies at `k`).
    fn centre(&self, r: Rect, x: usize, y: usize) -> (f64, f64) {
        let ox = self.frame.x as f64 + (r.x as usize + x) as f64 + 0.5;
        let oy = self.frame.y as f64 + (r.y as usize + y) as f64 + 0.5;
        let (sx, sy) = self.inv.apply(ox, oy);
        (sx - 0.5, sy - 0.5)
    }

    /// The first and last source pixels the window around `c` reaches along an axis (`reach` from it).
    fn window(c: f64, reach: f64) -> (i64, i64) {
        ((c - reach).ceil() as i64, (c + reach).floor() as i64)
    }

    /// Fills block `b` of tile `r` (premultiplied results in `out`, `edge` set where the window lies wholly
    /// outside a colour edge), splitting it while its source read is larger than [`BLOCK`].
    fn block(&self, r: Rect, b: Block, out: &mut [f32], edge: &mut [bool]) -> Result<(), ImagingError> {
        let (bx, by, bw, bh) = b;
        let tw = r.w as usize;
        let nc = self.work.nc;
        let corners = [(bx, by), (bx + bw - 1, by), (bx, by + bh - 1), (bx + bw - 1, by + bh - 1)];
        let cs = corners.map(|(x, y)| self.centre(r, x, y));
        let lo = |f: fn(&(f64, f64)) -> f64| cs.iter().map(f).fold(f64::INFINITY, f64::min);
        let hi = |f: fn(&(f64, f64)) -> f64| cs.iter().map(f).fold(f64::NEG_INFINITY, f64::max);
        let (x0, _) = Self::window(lo(|c| c.0), self.reach.0);
        let (_, x1) = Self::window(hi(|c| c.0), self.reach.0);
        let (y0, _) = Self::window(lo(|c| c.1), self.reach.1);
        let (_, y1) = Self::window(hi(|c| c.1), self.reach.1);
        // one pixel of slack each side: the per-pixel windows are computed from rounded centres
        let (x0, x1, y0, y1) = (x0 - 1, x1 + 1, y0 - 1, y1 + 1);
        let (sw, sh) = (self.img.width() as i64, self.img.height() as i64);
        if self.colour_edge && (x1 < 0 || y1 < 0 || x0 >= sw || y0 >= sh) {
            for y in by..by + bh {
                edge[y * tw + bx..y * tw + bx + bw].iter_mut().for_each(|e| *e = true);
            }
            return Ok(());
        }
        let area = (x1 - x0 + 1) as f64 * (y1 - y0 + 1) as f64 * nc as f64;
        if area > BLOCK as f64 && (bw > 1 || bh > 1) {
            if bw >= bh {
                let h = bw / 2;
                self.block(r, (bx, by, h, bh), out, edge)?;
                return self.block(r, (bx + h, by, bw - h, bh), out, edge);
            }
            let h = bh / 2;
            self.block(r, (bx, by, bw, h), out, edge)?;
            return self.block(r, (bx, by + h, bw, bh - h), out, edge);
        }
        let far = |v: i64| (v as f64).abs() > MAX_COORD;
        if far(x0) || far(x1) || far(y0) || far(y1) {
            return Err(ImagingError::limit("the transform reads too far from the image"));
        }
        self.work.check_cancel()?;
        let rect = Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0 + 1) as i32, h: (y1 - y0 + 1) as i32 };
        let v = self.work.read(self.img, rect)?;
        let src = Src { v: &v, x0, y0, w: rect.w as usize, sw, sh };
        match nc {
            1 => self.pixels::<1>(r, b, &src, out, edge),
            2 => self.pixels::<2>(r, b, &src, out, edge),
            3 => self.pixels::<3>(r, b, &src, out, edge),
            _ => self.pixels::<4>(r, b, &src, out, edge),
        }
        Ok(())
    }

    fn pixels<const N: usize>(&self, r: Rect, b: Block, src: &Src, out: &mut [f32], edge: &mut [bool]) {
        let (bx, by, bw, bh) = b;
        let tw = r.w as usize;
        let mut wx = Vec::new();
        let mut wy = Vec::new();
        for y in by..by + bh {
            for x in bx..bx + bw {
                let (cx, cy) = self.centre(r, x, y);
                let (kx0, kx1) = Self::window(cx, self.reach.0);
                let (ky0, ky1) = Self::window(cy, self.reach.1);
                let i = y * tw + x;
                if self.colour_edge && (kx1 < 0 || ky1 < 0 || kx0 >= src.sw || ky0 >= src.sh) {
                    edge[i] = true;
                    continue;
                }
                let (acc, sum) = match self.fp {
                    Footprint::Axes { bx: fx, by: fy } => {
                        wx.clear();
                        wy.clear();
                        wx.extend((kx0..=kx1).map(|k| self.table.get(fx * (k as f64 - cx))));
                        wy.extend((ky0..=ky1).map(|k| self.table.get(fy * (k as f64 - cy))));
                        let sum = wx.iter().map(|&w| w as f64).sum::<f64>() * wy.iter().map(|&w| w as f64).sum::<f64>();
                        let mut acc = [0.0f64; N];
                        for (l, &wl) in (ky0..=ky1).zip(&wy) {
                            if wl == 0.0 {
                                continue;
                            }
                            let row = src.row::<N>(l, kx0, wx.len());
                            let mut part = [0.0f32; N];
                            for (p, &w) in row.iter().zip(&wx) {
                                for c in 0..N {
                                    part[c] += w * p[c];
                                }
                            }
                            for c in 0..N {
                                acc[c] += wl as f64 * part[c] as f64;
                            }
                        }
                        (acc, sum)
                    }
                    Footprint::General([[b11, b12], [_, b22]]) => {
                        let mut acc = [0.0f64; N];
                        let mut sum = 0.0f64;
                        for l in ky0..=ky1 {
                            let dy = l as f64 - cy;
                            let row = src.row::<N>(l, kx0, (kx1 - kx0 + 1) as usize);
                            let mut part = [0.0f32; N];
                            let mut rsum = 0.0f32;
                            for (k, p) in (kx0..=kx1).zip(row) {
                                let dx = k as f64 - cx;
                                let w = self.table.get(b11 * dx + b12 * dy) * self.table.get(b12 * dx + b22 * dy);
                                rsum += w;
                                for c in 0..N {
                                    part[c] += w * p[c];
                                }
                            }
                            sum += rsum as f64;
                            for c in 0..N {
                                acc[c] += part[c] as f64;
                            }
                        }
                        (acc, sum)
                    }
                };
                let o = &mut out[i * N..i * N + N];
                if sum > 0.0 {
                    for c in 0..N {
                        o[c] = (acc[c] / sum) as f32;
                    }
                } else {
                    // no weight anywhere (a box window between pixels): the pixel under the centre
                    let p = src.row::<N>((cy + 0.5).floor() as i64, (cx + 0.5).floor() as i64, 1)[0];
                    o.copy_from_slice(&p);
                }
            }
        }
    }
}

/// A source read: premultiplied working floats of `w` columns from source column `x0`, rows from `y0`.
struct Src<'a> {
    v: &'a [f32],
    x0: i64,
    y0: i64,
    w: usize,
    sw: i64,
    sh: i64,
}

impl Src<'_> {
    /// `n` pixels of source row `y` from column `x`.
    fn row<const N: usize>(&self, y: i64, x: i64, n: usize) -> &[[f32; N]] {
        let start = ((y - self.y0) as usize * self.w + (x - self.x0) as usize) * N;
        self.v[start..start + n * N].as_chunks::<N>().0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn routes() {
        let s = Sampler::Lanczos3;
        let f = frame(0, 0, 4, 3);
        assert_eq!(route(&Affine::IDENTITY, (4, 3), f, s), Route::Lossless { o: Orientation::Normal, x: 0, y: 0 });
        assert_eq!(
            route(&Affine::rotate(90.0), (4, 3), f, s),
            Route::Lossless { o: Orientation::Rotate90, x: -3, y: 0 }
        );
        assert_eq!(
            route(&Affine::rotate(-90.0).then(&Affine::translate(2.0, 7.0)), (4, 3), f, Sampler::Nearest),
            Route::Lossless { o: Orientation::Rotate270, x: 2, y: 3 }
        );
        let tr = Affine { a: 0.0, b: 1.0, d: 1.0, e: 0.0, ..Affine::IDENTITY };
        assert_eq!(route(&tr, (4, 3), f, s), Route::Lossless { o: Orientation::Transpose, x: 0, y: 0 });
        let tv = Affine { a: 0.0, b: -1.0, d: -1.0, e: 0.0, ..Affine::IDENTITY };
        assert_eq!(route(&tv, (4, 3), f, s), Route::Lossless { o: Orientation::Transverse, x: -3, y: -4 });
        assert!(matches!(route(&Affine::translate(0.5, 0.0), (4, 3), f, s), Route::Resize { .. }));
        assert!(matches!(route(&Affine::scale(-2.0, 0.5), (4, 3), f, s), Route::Resize { .. }));
        assert_eq!(route(&Affine::translate(0.5, 0.0), (4, 3), f, Sampler::Nearest), Route::Nearest);
        assert_eq!(route(&Affine::rotate(17.0), (4, 3), f, s), Route::Sample);
        assert_eq!(route(&Affine::shear(0.25, 0.0), (4, 3), f, Sampler::Nearest), Route::Nearest);
    }

    #[test]
    fn corner_checks_find_picks_outside() {
        let inv = Affine::IDENTITY;
        assert!(!reaches_outside(&inv, frame(0, 0, 4, 3), (4, 3)));
        assert!(reaches_outside(&inv, frame(-1, 0, 4, 3), (4, 3)));
        assert!(reaches_outside(&Affine::rotate(10.0), frame(0, 0, 4, 3), (4, 3)));
    }
}
