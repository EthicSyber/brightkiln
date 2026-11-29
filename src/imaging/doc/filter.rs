//! Filters on a layer inside the selection, and their previews on a thread (0.34 2e). See [`Filter`] and
//! [`FilterPreview`], and the editor guide's "Filters" and "Previews".

use super::paint::{grow_to, region, sel_codes, Painter, Placed};
use super::*;
use crate::imaging::adjust::AdjustOptions;
use crate::imaging::batch::{ApplyOptions, Pipeline};
use crate::imaging::composite::{composite, Composite, Mask, MaskChannel, PorterDuff};
use crate::imaging::filter::{
    gaussian_reach, window_reach, BlurMethod, FilterOptions, MorphOp, MEDIAN_MAX_RADIUS, MORPHOLOGY_MAX_RADIUS,
};
use crate::imaging::{ColorSpace, Dither, Edge, ErrorKind, Runner};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// 0.33's steps applied to a layer's pixels or mask inside the selection: one step of the history.
///
/// **The rule.** The steps run, in order, on the layer's whole image `E`: the target (the layer's pixels, or its
/// mask) over the union of its rectangle and the canvas, transparent where it has no pixels (a mask's outside
/// value). So neighbours a blur or a median reads are the old pixels, inside the selection or not, and past the
/// target's own raster they are what the layer shows there; the step's own edge option ([`Edge`]) applies only
/// past `E`. A mask is filtered as linear grey values (its values are coverage, so [`Light::Auto`] keeps them as
/// stored), the target's pixels in the document's sRGB format as 0.33 filters any image. The result, converted
/// back to the target's format with the default conversion if a step changed it (detect edges gives grey), is
/// then mixed with the old pixels by the selection inside the canvas: where the selection's code is 0 the old
/// bytes stay, where it is the top code the filtered bytes are taken, and between them `composite(old,
/// filtered)` with [`PorterDuff::Source`] under the selection's codes as coverage (premultiplied `m · new + (1 −
/// m) · old`). With nothing selected the whole canvas is taken. Parts of the layer outside the canvas never
/// change, and the target grows by whole tiles of its own grid (within the canvas) wherever the result differs
/// from what it was.
///
/// **Steps.** Every step that keeps the image's size and reads no pictures: the blurs, sharpen, unsharp mask,
/// convolve, median, morphology, add noise, detect edges, every adjustment (auto levels, auto contrast and equalize
/// measure the whole of `E`), set and multiply alpha, alpha to grey. Geometry steps, convert, quantize, metadata,
/// overlay, alpha from grey and custom steps are refused.
///
/// **Refused layers.** Pixels need a pixel layer (groups and adjustment layers have none; a text layer's are
/// refused until rasterized); a mask can be filtered on any layer that has one. Locked layers are refused.
///
/// [`Light::Auto`]: crate::imaging::filter::Light::Auto
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Filter {
    /// The layer.
    pub id: LayerId,
    /// Filters the layer's mask instead of its pixels.
    pub mask: bool,
    /// The steps, in order (at least one).
    pub steps: Pipeline,
}

impl Filter {
    /// A filter of layer `id`'s pixels with these steps.
    pub fn new(id: LayerId, steps: Pipeline) -> Filter {
        Filter { id, mask: false, steps }
    }

    /// A filter of layer `id`'s pixels with one step.
    ///
    /// ```
    /// use brightkiln::imaging::batch::Step;
    /// use brightkiln::imaging::doc::{Filter, LayerId};
    /// use brightkiln::imaging::filter::GaussianBlur;
    /// let f = Filter::step(LayerId::from_u64(1), Step::GaussianBlur(GaussianBlur::new(2.0)));
    /// assert_eq!(f.name(), "gaussian blur");
    /// ```
    pub fn step(id: LayerId, step: crate::imaging::batch::Step) -> Filter {
        Filter::new(id, Pipeline { steps: vec![step], ..Pipeline::default() })
    }

    /// The name of the step it makes: its one step's name in words (`"gaussian blur"`), or `"filter"` for
    /// several.
    pub fn name(&self) -> &'static str {
        match self.steps.steps.as_slice() {
            [s] => step_name(s),
            _ => "filter",
        }
    }
}

/// A step's name in words, as a filter step is named.
fn step_name(s: &Step) -> &'static str {
    const NAMES: [(&str, &str); 30] = [
        ("gaussian_blur", "gaussian blur"),
        ("box_blur", "box blur"),
        ("sharpen", "sharpen"),
        ("unsharp_mask", "unsharp mask"),
        ("convolve", "convolve"),
        ("median", "median"),
        ("morphology", "morphology"),
        ("add_noise", "add noise"),
        ("detect_edges", "detect edges"),
        ("brightness_contrast", "brightness and contrast"),
        ("exposure", "exposure"),
        ("gamma", "gamma"),
        ("levels", "levels"),
        ("curves", "curves"),
        ("invert", "invert"),
        ("posterize", "posterize"),
        ("threshold", "threshold"),
        ("hsl", "hue and saturation"),
        ("vibrance", "vibrance"),
        ("color_balance", "colour balance"),
        ("white_balance", "white balance"),
        ("greyscale", "greyscale"),
        ("channel_mixer", "channel mixer"),
        ("auto_levels", "auto levels"),
        ("auto_contrast", "auto contrast"),
        ("equalize", "equalize"),
        ("set_alpha", "set alpha"),
        ("multiply_alpha", "multiply alpha"),
        ("alpha_to_grey", "alpha to grey"),
        ("alpha_from_grey", "alpha from grey"),
    ];
    let n = s.name();
    NAMES.iter().find(|(k, _)| *k == n).map_or("filter", |(_, v)| v)
}

/// How far a pipeline's result reaches around a pixel: so many pixels on every side, or the whole image (steps
/// that measure the image, diffusion dithers, wrapping edges).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    Local(usize),
    Whole,
}

fn diffusion(d: &Dither) -> bool {
    matches!(d, Dither::Diffusion { .. })
}

/// A step's reach, or why it cannot filter a layer.
fn step_reach(s: &Step) -> Result<Reach, ImagingError> {
    use Reach::*;
    let f = |b: &FilterOptions, r: Option<usize>| {
        if matches!(b.edge, Edge::Wrap) || diffusion(&b.dither) {
            Whole
        } else {
            // settings the step refuses: it runs whole, and fails as it fails
            r.map_or(Whole, Local)
        }
    };
    let a = |b: &AdjustOptions| if diffusion(&b.dither) { Whole } else { Local(0) };
    Ok(match s {
        Step::GaussianBlur(v) => {
            let r = gaussian_reach(v.sigma_x, v.method).zip(gaussian_reach(v.sigma_y, v.method));
            f(&v.base, r.map(|(x, y)| x.max(y)))
        }
        Step::BoxBlur(v) => f(&v.base, Some(v.radius_x.max(v.radius_y) as usize)),
        Step::Sharpen(v) => f(&v.base, Some(1)),
        Step::UnsharpMask(v) => f(&v.base, gaussian_reach(v.sigma, BlurMethod::Auto)),
        Step::Convolve(v) => f(&v.base, Some(v.kernel.width().max(v.kernel.height()) as usize)),
        Step::Median(v) => f(&v.base, window_reach(&v.shape, v.radius, MEDIAN_MAX_RADIUS)),
        Step::Morphology(v) => {
            let twice = matches!(v.op, MorphOp::Open | MorphOp::Close);
            let r = window_reach(&v.shape, v.radius, MORPHOLOGY_MAX_RADIUS);
            f(&v.base, r.map(|r| if twice { 2 * r } else { r }))
        }
        Step::AddNoise(v) => f(&v.base, Some(0)),
        Step::DetectEdges(v) => f(&v.base, Some(1)),
        Step::BrightnessContrast(v) => a(&v.base),
        Step::Exposure(v) => a(&v.base),
        Step::Gamma(v) => a(&v.base),
        Step::Levels(v) => a(&v.base),
        Step::Curves(v) => a(&v.base),
        Step::Invert(b) => a(b),
        Step::Posterize(v) => a(&v.base),
        Step::Threshold(v) => a(&v.base),
        Step::Hsl(v) => a(&v.base),
        Step::Vibrance(v) => a(&v.base),
        Step::ColorBalance(v) => a(&v.base),
        Step::WhiteBalance(v) => a(&v.base),
        Step::Greyscale(v) => a(&v.base),
        Step::ChannelMixer(v) => a(&v.base),
        Step::SetAlpha { base, .. } | Step::MultiplyAlpha { base, .. } => a(base),
        Step::AlphaToGrey => Local(0),
        Step::AutoLevels(_) | Step::AutoContrast(_) | Step::Equalize(_) => Whole,
        other => {
            return Err(ImagingError::invalid(format!(
                "the {} step cannot filter a layer (it changes the image's size or format, or needs pictures)",
                other.name()
            )))
        }
    })
}

/// A pipeline's reach (the sum of its steps'), or why it cannot filter a layer.
fn reach_of(p: &Pipeline) -> Result<Reach, ImagingError> {
    if p.steps.is_empty() {
        return Err(ImagingError::invalid("a filter has at least one step"));
    }
    let mut sum = 0usize;
    let mut whole = false;
    for s in &p.steps {
        match step_reach(s)? {
            Reach::Local(r) => sum = sum.saturating_add(r),
            Reach::Whole => whole = true,
        }
    }
    // a reach past any filter's own limit: the steps run whole and fail as they do
    Ok(if whole || sum > crate::imaging::filter::work::MAX_REACH { Reach::Whole } else { Reach::Local(sum) })
}

/// The same pixels under another format of the same layout (a mask's grey as linear and back).
fn retag(r: &Raster, fmt: PixelFormat) -> Result<Raster, ImagingError> {
    if r.format() == fmt {
        return Ok(r.clone());
    }
    let tiles = (0..r.tile_count()).map(|t| r.tile(t).clone()).collect();
    Ok(Raster::shell(r.width(), r.height(), fmt)?.with_tiles(tiles))
}

#[cfg(test)]
pub(crate) static BANDED: AtomicU64 = AtomicU64::new(0);

/// What a filter's pixels were computed from: the target as it was, the selection, the canvas (a later
/// document holding the same is one the computed pixels still fit).
#[derive(Clone, Debug)]
pub(super) struct Key {
    base: Placed,
    sel: Option<Raster>,
    canvas: (u32, u32),
    fmt: PixelFormat,
}

impl Key {
    fn same(&self, o: &Key) -> bool {
        let sel = match (&self.sel, &o.sel) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same_storage(b),
            _ => false,
        };
        sel && self.canvas == o.canvas
            && self.fmt == o.fmt
            && (self.base.1, self.base.2) == (o.base.1, o.base.2)
            && self.base.0.same_storage(&o.base.0)
    }
}

/// The pixels computed so far: the target with the changed tiles written, which canvas tiles are done, and the
/// rectangles of those that changed.
#[derive(Clone, Debug)]
pub(super) struct Done {
    target: Placed,
    tiles: BTreeSet<usize>,
    marks: Vec<Rect>,
}

/// A finished computation, for [`History::apply_preview`] to take as the step.
#[derive(Clone, Debug)]
pub(super) struct Ready {
    pub(super) filter: Filter,
    key: Key,
    done: Done,
}

/// One filter of one document state: the target, the image the steps run on, and how to cut it.
#[derive(Clone, Debug)]
pub(super) struct Job {
    p: Painter,
    /// The sel the painter read.
    sel: Option<Raster>,
    canvas: (u32, u32),
    /// `E`'s corners on the canvas.
    e: (i64, i64, i64, i64),
    steps: Pipeline,
    reach: Reach,
    /// The format the steps run in (a mask's grey tagged linear).
    run_fmt: PixelFormat,
}

impl Job {
    /// The filter `f` of `doc` (checked: the layer, its kind and lock, the steps).
    pub(super) fn new(doc: &Document, f: &Filter, threads: usize) -> Result<Job, ImagingError> {
        let reach = reach_of(&f.steps)?;
        let p = Painter::new(doc, f.id, f.mask, threads)?;
        let canvas = (doc.width(), doc.height());
        let (b, bx, by) = &p.base;
        let mut e = (0i64, 0i64, canvas.0 as i64, canvas.1 as i64);
        if b.width() > 0 && b.height() > 0 {
            let (x, y) = (*bx as i64, *by as i64);
            e = (e.0.min(x), e.1.min(y), e.2.max(x + b.width() as i64), e.3.max(y + b.height() as i64));
        }
        let (w, h) = (e.2 - e.0, e.3 - e.1);
        let fits = |v: i64| i32::try_from(v).is_ok();
        if !(fits(e.0) && fits(e.1) && fits(e.2) && fits(e.3) && fits(w) && fits(h))
            || w as u64 * h as u64 > crate::BK_MAX_PIXELS
        {
            return Err(ImagingError::limit("the layer is too large to filter"));
        }
        let run_fmt = if f.mask { PixelFormat { space: ColorSpace::Linear, ..p.fmt } } else { p.fmt };
        let sel = doc.selection().cloned();
        Ok(Job { p, sel, canvas, e, steps: f.steps.clone(), reach, run_fmt })
    }

    fn key(&self) -> Key {
        Key { base: self.p.base.clone(), sel: self.sel.clone(), canvas: self.canvas, fmt: self.p.fmt }
    }

    /// Nothing computed yet.
    fn start(&self) -> Done {
        Done { target: self.p.base.clone(), tiles: BTreeSet::new(), marks: Vec::new() }
    }

    /// The canvas tiles to compute: those where something is selected, meeting `region` when one is given.
    fn needed(&self, region: Option<Rect>) -> Result<Vec<usize>, ImagingError> {
        let mut ks = self.p.selected_tiles()?;
        if let Some(r) = region {
            let r = Rect64::of(r);
            ks.retain(|&k| !Rect64::of(self.p.tile_rect(k)).meet(&r).is_empty());
        }
        Ok(ks)
    }

    /// The tiles cut into bands of whole canvas tile rows (one band when the steps read the whole image).
    fn bands(&self, tiles: &[usize]) -> Vec<Vec<usize>> {
        if tiles.is_empty() {
            return Vec::new();
        }
        let Reach::Local(r) = self.reach else { return vec![tiles.to_vec()] };
        let tx = self.canvas.0.div_ceil(TILE) as usize;
        let rows = (2 * r.div_ceil(TILE as usize)).max(1);
        let mut out: Vec<Vec<usize>> = Vec::new();
        let mut last = usize::MAX;
        for &k in tiles {
            let band = k / tx / rows;
            if band != last {
                out.push(Vec::new());
                last = band;
            }
            if let Some(b) = out.last_mut() {
                b.push(k);
            }
        }
        out
    }

    /// The filtered (not yet mixed) pixels of each tile of a band, in the target's format.
    fn run_band(&self, band: &[usize], o: &ApplyOptions) -> Result<Vec<(usize, Raster)>, ImagingError> {
        let (ex0, ey0, ex1, ey1) = self.e;
        let rects: Vec<Rect> = band.iter().map(|&k| self.p.tile_rect(k)).collect();
        let c = match self.reach {
            Reach::Whole => self.e,
            Reach::Local(r) => {
                let r = r as i64;
                let (mut n0, mut n1) = ((i64::MAX, i64::MAX), (i64::MIN, i64::MIN));
                for a in &rects {
                    n0 = (n0.0.min(a.x as i64), n0.1.min(a.y as i64));
                    n1 = (n1.0.max((a.x + a.w) as i64), n1.1.max((a.y + a.h) as i64));
                }
                // the crop's corner on E's own tile grid, so the steps cut it into the tiles they cut E into
                let t = TILE as i64;
                let down = |e0: i64, v: i64| (e0 + (v - e0).div_euclid(t) * t).max(e0);
                (down(ex0, n0.0 - r), down(ey0, n0.1 - r), (n1.0 + r).min(ex1), (n1.1 + r).min(ey1))
            }
        };
        #[cfg(test)]
        if c != self.e {
            BANDED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let cr = Rect { x: c.0 as i32, y: c.1 as i32, w: (c.2 - c.0) as i32, h: (c.3 - c.1) as i32 };
        let (b, bx, by) = &self.p.base;
        let fmt = self.p.fmt;
        let crop = retag(&region(b, *bx, *by, cr, &self.p.fill, fmt)?, self.run_fmt)?;
        let origin = ((c.0 - ex0) as u32, (c.1 - ey0) as u32);
        let mut out = self.steps.run_at(&crop, origin, o)?;
        if (out.width(), out.height()) != (crop.width(), crop.height()) {
            return Err(ImagingError::invalid("a filter's steps changed the image's size"));
        }
        if out.format() != self.run_fmt {
            out = out.convert(self.run_fmt, &ConvertOptions::default())?;
        }
        let out = retag(&out, fmt)?;
        let mut got = Vec::with_capacity(band.len());
        for (&k, a) in band.iter().zip(&rects) {
            let rc = Rect { x: a.x - cr.x, y: a.y - cr.y, w: a.w, h: a.h };
            got.push((k, out.crop(rc)?));
        }
        Ok(got)
    }

    /// Tile `k`'s filtered pixels `fr` mixed with the old ones by the selection (none when nothing changes there).
    fn mix(&self, k: usize, fr: &Raster) -> Result<Option<Raster>, ImagingError> {
        let a = self.p.tile_rect(k);
        let fmt = self.p.fmt;
        let (b, bx, by) = &self.p.base;
        let old = region(b, *bx, *by, a, &self.p.fill, fmt)?;
        let (ob, fb) = (old.to_bytes(), fr.to_bytes());
        let Some(s) = &self.sel else { return Ok((ob != fb).then(|| fr.clone())) };
        let bpp = fmt.bytes_per_pixel();
        let codes = sel_codes(s, a)?;
        let differs = |i: usize| ob[i * bpp..(i + 1) * bpp] != fb[i * bpp..(i + 1) * bpp];
        if !codes.iter().enumerate().any(|(i, &c)| c != 0 && differs(i)) {
            return Ok(None);
        }
        let top: u16 = if fmt.depth == Depth::U16 { 65535 } else { 255 };
        if codes.iter().all(|&c| c == top) {
            return Ok(Some(fr.clone()));
        }
        let mut vals = Vec::new();
        vals.try_reserve_exact(codes.len() * 4).map_err(|_| ImagingError::limit("not enough memory to filter"))?;
        for &c in &codes {
            vals.extend_from_slice(&(c as f32 / top as f32).to_ne_bytes());
        }
        let cf = PixelFormat { mode: Mode::Grey, depth: Depth::F32, space: ColorSpace::Linear };
        let m = Raster::from_bytes(a.w as u32, a.h as u32, cf, &vals)?;
        let o = Composite {
            op: PorterDuff::Source,
            mask: Some(Mask { raster: m, offset: Some((0, 0)), channel: MaskChannel::Grey }),
            base: AdjustOptions { threads: 1, ..AdjustOptions::default() },
            ..Composite::default()
        };
        let mut bytes = composite(&old, fr, &o)?.to_bytes();
        for (i, &c) in codes.iter().enumerate() {
            if c == top {
                bytes[i * bpp..(i + 1) * bpp].copy_from_slice(&fb[i * bpp..(i + 1) * bpp]);
            }
        }
        Ok(Some(Raster::from_bytes(a.w as u32, a.h as u32, fmt, &bytes)?))
    }

    /// Computes the tiles `done` lacks (those meeting `region` when one is given), band by band, adding each band's
    /// tile count to `progress`.
    fn run(
        &self,
        mut done: Done,
        region: Option<Rect>,
        o: &ApplyOptions,
        progress: Option<&AtomicU64>,
    ) -> Result<Done, ImagingError> {
        let need: Vec<usize> = self.needed(region)?.into_iter().filter(|k| !done.tiles.contains(k)).collect();
        let runner = match &o.cancel {
            Some(c) => Runner::new(o.threads).with_cancel(c.clone()),
            None => Runner::new(o.threads),
        };
        for band in self.bands(&need) {
            let got = self.run_band(&band, o)?;
            let mixed = runner.items(got.len(), |i| self.mix(got[i].0, &got[i].1))?;
            for (&k, px) in band.iter().zip(mixed) {
                if let Some(px) = px {
                    let a = self.p.tile_rect(k);
                    let n = (a.x as i64, a.y as i64, (a.x + a.w) as i64, (a.y + a.h) as i64);
                    // against the target as it was, so the growth does not depend on the order tiles come in
                    let (t, tx, ty) = (&self.p.base.0, self.p.base.1 as i64, self.p.base.2 as i64);
                    let inside = t.width() > 0
                        && t.height() > 0
                        && tx <= n.0
                        && ty <= n.1
                        && tx + t.width() as i64 >= n.2
                        && ty + t.height() as i64 >= n.3;
                    if !inside {
                        // only a tile reaching past the old raster grows it (by whole tiles of its own grid)
                        grow_to(&mut done.target, self.p.fmt, &self.p.fill, n)?;
                    }
                    let (tx, ty) = (done.target.1, done.target.2);
                    let rect = Rect { x: a.x - tx, y: a.y - ty, w: a.w, h: a.h };
                    let stride = a.w as usize * self.p.fmt.bytes_per_pixel();
                    done.target.0.write_rect(rect, self.p.fmt, &px.to_bytes(), stride)?;
                    done.marks.push(a);
                }
                done.tiles.insert(k);
            }
            if let Some(p) = progress {
                p.fetch_add(band.len() as u64, std::sync::atomic::Ordering::Relaxed);
            }
        }
        Ok(done)
    }

    /// The painted target and its marks, when it changed.
    fn result(&self, d: Done) -> Option<(Placed, Vec<Rect>)> {
        self.p.changed(&d.target).then_some((d.target, d.marks))
    }
}

/// The filter `f` of `doc` on `threads` threads (`pre`: pixels already computed, used when they fit), as the
/// history's `exec` applies it: the painted target and its marks, none when nothing changes.
pub(super) fn filter(
    doc: &Document,
    f: &Filter,
    threads: usize,
    pre: Option<Box<Ready>>,
) -> Result<Option<(Placed, Vec<Rect>)>, ImagingError> {
    let job = Job::new(doc, f, threads)?;
    let start = match pre {
        Some(r) if r.filter == *f && r.key.same(&job.key()) => r.done,
        _ => job.start(),
    };
    let o = ApplyOptions { threads, ..ApplyOptions::default() };
    Ok(job.result(job.run(start, None, &o, None)?))
}

// ------------------------------------------------------------------ previews

/// Where a [`FilterPreview`] stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PreviewState {
    /// Still computing.
    Running,
    /// Finished: its pixels can be shown ([`FilterPreview::document`]) or applied ([`History::apply_preview`]).
    Done,
    /// Stopped by an error ([`FilterPreview::error`]).
    Failed,
    /// Cancelled before it finished.
    Cancelled,
}

#[derive(Debug, Default)]
struct Shared {
    cancel: Arc<AtomicBool>,
    done: AtomicU64,
    total: AtomicU64,
    out: Mutex<Option<Result<Ready, ImagingError>>>,
    cv: Condvar,
}

impl Shared {
    fn state(&self) -> PreviewState {
        match &*self.out.lock().unwrap_or_else(|e| e.into_inner()) {
            None => PreviewState::Running,
            Some(Ok(_)) => PreviewState::Done,
            Some(Err(e)) if e.kind == ErrorKind::Cancelled => PreviewState::Cancelled,
            Some(Err(_)) => PreviewState::Failed,
        }
    }
}

/// A filter's pixels computed off the calling thread, for a view to show while the user picks the settings.
///
/// [`FilterPreview::start`] (or [`History::preview`], which also cancels the history's previous preview) checks
/// the filter at once and computes on a thread of its own, which runs the steps on `threads` threads; the
/// calling thread can poll [`progress`](Self::progress) (canvas tiles done of the tiles to do: rising, ending at
/// the total), [`cancel`](Self::cancel), or [`wait`](Self::wait). Only the canvas tiles meeting `region` (the
/// view) are computed, or every tile the filter changes when there is none.
///
/// A finished preview holds the target with the computed tiles filtered: [`document`](Self::document) gives a
/// copy of a document with them in (only those tiles marked, so a [`Renderer`] draws again only them; blend
/// modes, masks and clipping draw as they will), and [`History::apply_preview`] makes it the filter's step,
/// computing only the tiles it lacks. Its pixels are the step's, on every thread count. Both refuse a preview of
/// a document whose target (pixels and place), selection or canvas changed since it started; changes elsewhere
/// (other layers, settings) do not matter. Dropping a preview cancels it and waits for its thread.
///
/// ```
/// use brightkiln::imaging::batch::Step;
/// use brightkiln::imaging::doc::{Document, Filter, History, Layer, PreviewState};
/// use brightkiln::imaging::filter::GaussianBlur;
/// use brightkiln::imaging::{Depth, PixelFormat, Raster};
///
/// let mut doc = Document::new(64, 32, Depth::U8).unwrap();
/// let px: Vec<u8> = (0..64 * 32).flat_map(|i| [(i % 64 * 4) as u8, 90, 160, 255]).collect();
/// let id = doc.push(Layer::pixels("photo", Raster::from_bytes(64, 32, PixelFormat::RGBA8, &px).unwrap())).unwrap();
/// let mut h = History::new(doc, Default::default());
/// let f = Filter::step(id, Step::GaussianBlur(GaussianBlur::new(3.0)));
/// let p = h.preview(f.clone(), None).unwrap();
/// assert_eq!(p.wait(), PreviewState::Done);
/// assert_eq!(p.progress(), (1, 1)); // one canvas tile
/// let shown = p.document(h.document()).unwrap();
/// h.apply_preview(&p).unwrap();
/// assert_eq!(h.undo_name(), Some("gaussian blur"));
/// assert_eq!(h.document(), &shown);
///
/// let mut again = h.clone();
/// again.undo().unwrap();
/// again.filter(f).unwrap(); // the same pixels, computed in one go
/// assert_eq!(again.document(), h.document());
/// ```
#[derive(Debug)]
pub struct FilterPreview {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    filter: Filter,
    region: Option<Rect>,
    key: Key,
}

impl FilterPreview {
    /// Starts computing filter `f` of `doc` (only the canvas tiles meeting `region`, when one is given) on a thread,
    /// the steps on `threads` threads (0: one per core). Fails at once for what the filter refuses.
    pub fn start(
        doc: &Document,
        f: &Filter,
        region: Option<Rect>,
        threads: usize,
    ) -> Result<FilterPreview, ImagingError> {
        let job = Job::new(doc, f, threads)?;
        let key = job.key();
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        let filter = f.clone();
        let fc = f.clone();
        let thread = std::thread::Builder::new()
            .name("bk-filter-preview".into())
            .spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let need = job.needed(region)?;
                    s.total.store(need.len() as u64, std::sync::atomic::Ordering::Relaxed);
                    let o = ApplyOptions { threads, cancel: Some(s.cancel.clone()), ..ApplyOptions::default() };
                    let done = job.run(job.start(), region, &o, Some(&s.done))?;
                    Ok(Ready { filter: fc, key: job.key(), done })
                }))
                .unwrap_or_else(|_| Err(ImagingError::invalid("a filter preview panicked")));
                let r = if s.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    Err(ImagingError::cancelled())
                } else {
                    r
                };
                *s.out.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                s.cv.notify_all();
            })
            .map_err(|_| ImagingError::limit("could not start a thread for the preview"))?;
        Ok(FilterPreview { shared, thread: Some(thread), filter, region, key })
    }

    /// The filter previewed.
    pub fn filter(&self) -> &Filter {
        &self.filter
    }

    /// The canvas rectangle computed (`None`: every tile the filter changes).
    pub fn region(&self) -> Option<Rect> {
        self.region
    }

    /// Canvas tiles done, and the tiles to do (0 until the thread has counted them).
    pub fn progress(&self) -> (u64, u64) {
        let o = std::sync::atomic::Ordering::Relaxed;
        (self.shared.done.load(o), self.shared.total.load(o))
    }

    /// Where it stands.
    pub fn state(&self) -> PreviewState {
        self.shared.state()
    }

    /// Asks the thread to stop (it does at the next tile of a step); the preview then ends
    /// [`PreviewState::Cancelled`] unless it had finished.
    pub fn cancel(&self) {
        self.shared.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Waits until it ends, and gives how.
    pub fn wait(&self) -> PreviewState {
        let mut g = self.shared.out.lock().unwrap_or_else(|e| e.into_inner());
        while g.is_none() {
            g = self.shared.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
        drop(g);
        self.state()
    }

    /// Waits at most `limit` for it to end, and gives where it stands then.
    pub fn wait_for(&self, limit: Duration) -> PreviewState {
        let end = Instant::now().checked_add(limit);
        let mut g = self.shared.out.lock().unwrap_or_else(|e| e.into_inner());
        while g.is_none() {
            let left = match end {
                Some(e) => e.saturating_duration_since(Instant::now()),
                None => Duration::from_secs(3600),
            };
            if left.is_zero() {
                break;
            }
            g = self.shared.cv.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        drop(g);
        self.state()
    }

    /// The error that stopped it ([`PreviewState::Failed`], or the cancellation).
    pub fn error(&self) -> Option<ImagingError> {
        match &*self.shared.out.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(Err(e)) => Some(e.clone()),
            _ => None,
        }
    }

    /// Whether its pixels fit `doc`: the target, the selection and the canvas are those it is computed from (and
    /// the layer can still be filtered). Running or not.
    pub fn is_current(&self, doc: &Document) -> bool {
        Job::new(doc, &self.filter, 1).is_ok_and(|j| self.key.same(&j.key()))
    }

    /// A finished preview's result (waits for it); an error for one cancelled or failed.
    fn ready(&self) -> Result<Ready, ImagingError> {
        self.wait();
        match &*self.shared.out.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(Ok(r)) => Ok(r.clone()),
            Some(Err(e)) => Err(e.clone()),
            None => Err(ImagingError::invalid("the preview has not finished")),
        }
    }

    /// The preview's result checked against `doc`.
    fn ready_for(&self, doc: &Document) -> Result<(Ready, Job), ImagingError> {
        let r = self.ready()?;
        let job = Job::new(doc, &self.filter, 1)?;
        if !r.key.same(&job.key()) {
            return Err(ImagingError::invalid("the document changed since the preview started"));
        }
        Ok((r, job))
    }

    /// A copy of `base` showing the preview: the target with the computed tiles filtered, only those tiles marked
    /// changed. Waits for it to finish; fails for one cancelled or failed, or when `base` no longer fits it
    /// ([`is_current`](Self::is_current)).
    pub fn document(&self, base: &Document) -> Result<Document, ImagingError> {
        let (r, job) = self.ready_for(base)?;
        let mut d = base.clone();
        if let Some((t, marks)) = job.result(r.done) {
            d.put_target(self.filter.id, self.filter.mask, t, &marks)?;
        }
        Ok(d)
    }

    /// The finished result for `doc`'s history (see [`History::apply_preview`]).
    pub(super) fn take(&self, doc: &Document) -> Result<Box<Ready>, ImagingError> {
        Ok(Box::new(self.ready_for(doc)?.0))
    }

    /// The cancel flag (for the history, to cancel it when a newer one starts).
    pub(crate) fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.shared.cancel.clone()
    }
}

impl Drop for FilterPreview {
    fn drop(&mut self) {
        self.cancel();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging::filter::{AddNoise, BoxBlur, Convolve, GaussianBlur, Kernel, Median, Morphology, Sharpen};
    use crate::imaging::filter::{EdgeDetect, UnsharpMask};

    fn noisy(w: u32, h: u32, depth: Depth, seed: u64) -> Raster {
        let fmt = PixelFormat { mode: Mode::Rgba, depth, space: ColorSpace::Srgb };
        let mut s = seed;
        let mut next = || {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 33) as u32
        };
        let mut r = Raster::new(w, h, fmt).unwrap();
        for y in 0..h {
            for x in 0..w {
                let a = if (x / 37 + y / 23) % 4 == 0 { 0.0 } else { (next() % 256) as f32 / 255.0 };
                let v = [(next() % 256) as f32 / 255.0, ((x + y) % 256) as f32 / 255.0, (next() % 7) as f32 / 6.0, a];
                r.set_pixel(x, y, v);
            }
        }
        r
    }

    /// Every local step run in bands gives the pixels of running it on the whole image, and the bands were used.
    #[test]
    fn bands_give_the_whole_images_pixels() {
        let edges = [Edge::Clamp, Edge::Mirror, Edge::Reflect, Edge::Transparent, Edge::Constant([0.1, 0.5, 0.9, 1.0])];
        let fo = |k: usize| FilterOptions {
            edge: edges[k % edges.len()],
            dither: if k.is_multiple_of(3) { Dither::Ordered { size: 8, amount: None } } else { Dither::None },
            ..FilterOptions::default()
        };
        let steps: Vec<Step> = vec![
            Step::GaussianBlur(GaussianBlur { base: fo(0), ..GaussianBlur::new(3.5) }),
            Step::GaussianBlur(GaussianBlur { base: fo(1), ..GaussianBlur::new(40.0) }),
            Step::BoxBlur(BoxBlur { radius_x: 7, radius_y: 2, base: fo(2) }),
            Step::Sharpen(Sharpen { amount: 1.5, base: fo(3) }),
            Step::UnsharpMask(UnsharpMask { amount: 1.0, sigma: 6.0, threshold: 0.0, base: fo(4) }),
            Step::Convolve(Convolve {
                kernel: Kernel::new(5, 3, (0..15).map(|i| i as f32 - 7.0).collect()).unwrap(),
                bias: 0.1,
                base: fo(5),
            }),
            Step::Median(Median { radius: 3, base: fo(6), ..Median::default() }),
            Step::Morphology(Morphology { op: MorphOp::Close, radius: 4, base: fo(7), ..Morphology::default() }),
            Step::AddNoise(AddNoise { seed: 9, alpha: true, base: fo(8), ..AddNoise::default() }),
            Step::DetectEdges(EdgeDetect { base: fo(9), ..EdgeDetect::default() }),
            Step::Invert(AdjustOptions { dither: Dither::Ordered { size: 4, amount: None }, ..Default::default() }),
        ];
        let before = BANDED.load(std::sync::atomic::Ordering::Relaxed);
        for (k, s) in steps.iter().enumerate() {
            for (depth, mask) in [(Depth::U8, false), (Depth::U16, false), (Depth::U8, true)] {
                let mut doc = Document::new(700, 620, depth).unwrap();
                let id = doc.push(Layer::pixels_at("p", noisy(560, 650, depth, k as u64), -40, 30)).unwrap();
                if mask {
                    let g = noisy(300, 500, depth, 7).convert(doc.mask_format(), &ConvertOptions::default()).unwrap();
                    doc.edit(id, |l| l.mask = Some(LayerMask::new(g, 100, -20))).unwrap();
                }
                let mut f = Filter::step(id, s.clone());
                f.mask = mask;
                // a second step to sum reaches
                if k % 2 == 0 {
                    f.steps.steps.push(Step::BoxBlur(BoxBlur { radius_x: 2, radius_y: 5, base: fo(k + 1) }));
                }
                let job = Job::new(&doc, &f, 3).unwrap();
                assert!(matches!(job.reach, Reach::Local(_)), "{s:?}");
                let mut whole = job.clone();
                whole.reach = Reach::Whole;
                let o = ApplyOptions { threads: 2, ..ApplyOptions::default() };
                let a = job.run(job.start(), None, &o, None).unwrap();
                let b = whole.run(whole.start(), None, &o, None).unwrap();
                assert_eq!((a.target.1, a.target.2), (b.target.1, b.target.2), "{s:?}");
                assert!(a.target.0.to_bytes() == b.target.0.to_bytes(), "step {k} {s:?} depth {depth:?} mask {mask}");
                assert_eq!(a.marks, b.marks, "{s:?}");
                // a region alone, then the rest, gives the same again
                let part = Rect { x: 300, y: 260, w: 10, h: 300 };
                let p = job.run(job.start(), Some(part), &o, None).unwrap();
                assert!(p.tiles.len() < a.tiles.len());
                let rest = job.run(p, None, &o, None).unwrap();
                assert!(rest.target.0.to_bytes() == a.target.0.to_bytes(), "{s:?} in two parts");
            }
        }
        assert!(BANDED.load(std::sync::atomic::Ordering::Relaxed) > before + 20, "bands were not used");
    }

    #[test]
    fn reaches() {
        let g = Step::GaussianBlur(GaussianBlur::new(2.0));
        let Reach::Local(r) = step_reach(&g).unwrap() else { panic!() };
        assert!((6..=12).contains(&r), "{r}");
        let wrap = FilterOptions { edge: Edge::Wrap, ..FilterOptions::default() };
        assert_eq!(step_reach(&Step::Sharpen(Sharpen { amount: 1.0, base: wrap })).unwrap(), Reach::Whole);
        assert_eq!(step_reach(&Step::AutoLevels(Default::default())).unwrap(), Reach::Whole);
        assert!(step_reach(&Step::AutoOrient).is_err());
        let huge = Step::BoxBlur(BoxBlur { radius_x: u32::MAX, ..BoxBlur::default() });
        assert_eq!(reach_of(&Pipeline { steps: vec![huge], ..Pipeline::default() }).unwrap(), Reach::Whole);
    }
}
