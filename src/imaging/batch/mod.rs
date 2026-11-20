//! Pipelines: a list of [`Step`]s, each an existing operation with its options, run over images.
//!
//! A [`Pipeline`] is built in code ([`Pipeline::new`], [`Pipeline::then`]) and run on one image with
//! [`Pipeline::apply`] or on an animation with [`Pipeline::apply_animated`]. Every step does exactly what calling
//! its operation by hand does, so a pipeline gives bit-identical results to the same calls written out; steps
//! that depend on the image's size resolve it with public helpers ([`Size::resolve`], [`Region::resolve`],
//! [`Anchor::place`], [`Overlay::place`]) that a hand-written loop can call too.
//!
//! On an animation the steps work on composed canvases: each frame is composed onto the canvas
//! ([`AnimatedRaster::canvases`]), every step runs on every canvas, and the frames are rebuilt from the results
//! with [`AnimatedRaster::from_canvases`] (each frame cut to what changed), keeping the delays, play count,
//! background and metadata. That is exact for every step: running a blur or an adjustment on stored frames would
//! not be, because frames are drawn over one another. [`Step::AutoLevels`], [`Step::AutoContrast`] and
//! [`Step::Equalize`] measure over all canvases together and apply the same mapping to each (no flicker between
//! frames), and [`Step::Quantize`] makes one palette for every frame. A pipeline of [`Step::Meta`] steps only
//! leaves the frames as they are.
//!
//! ```
//! use brightkiln::imaging::batch::{Pipeline, Size, Step};
//! use brightkiln::imaging::filter::Sharpen;
//! use brightkiln::imaging::{resample, PixelFormat, Raster};
//!
//! let p = Pipeline::new()
//!     .then(Step::AutoOrient)
//!     .then(Step::Resize { size: Size::LongEdge(64), only_shrink: true, options: Default::default() })
//!     .then(Step::Sharpen(Sharpen::default()));
//! let photo = Raster::new(256, 128, PixelFormat::RGB8).unwrap();
//! let out = p.apply(&photo, &Default::default(), &Default::default()).unwrap();
//! assert_eq!((out.raster.width(), out.raster.height()), (64, 32));
//!
//! // the same calls by hand give the same pixels
//! let by_hand = resample::resize(&photo, 64, 32, &Default::default()).unwrap();
//! let by_hand = brightkiln::imaging::filter::sharpen(&by_hand, &Sharpen::default()).unwrap();
//! assert_eq!(out.raster, by_hand);
//! ```
//!
//! # Batch runs
//!
//! A [`Batch`] runs a pipeline over many inputs ([`Input`]: files, folders, bytes, images, animations) and writes
//! the results ([`Output`]: a folder, named by a [`Template`]; memory; or a sink called in item order), in the
//! format [`OutputFormat`] picks for each input. [`Batch::run`] never panics: it gives a [`Report`] with an
//! [`ItemResult`] per item, in order. Before anything is decoded the run plans every item: its format, its output
//! name, names that would collide (ASCII case ignored), files that exist ([`Existing`]) and outputs that would
//! write over an input. Files are written under a temporary name in their folder and renamed when done, so a
//! failure or a cancel never leaves a partial file. Files open without turning ([`Step::AutoOrient`] turns them),
//! and an animation written to a format that cannot hold one gives its first image ([`AnimationOut`]).
//!
//! ```
//! use brightkiln::imaging::batch::{Batch, Input, Output, OutputFolder, Pipeline, Size, Step, Template};
//! use brightkiln::imaging::{self, EncodeOptions, PixelFormat, Raster};
//!
//! let dir = std::env::temp_dir().join(format!("bk_batch_doc_{}", std::process::id()));
//! let photo = imaging::encode(&Raster::new(300, 200, PixelFormat::RGB8).unwrap(), &Default::default(),
//!     &EncodeOptions::Qoi).unwrap();
//! let pipeline = Pipeline::new()
//!     .then(Step::AutoOrient)
//!     .then(Step::Resize { size: Size::LongEdge(60), only_shrink: true, options: Default::default() });
//! let out = OutputFolder { template: Template::parse("thumbs/{stem}_{width}.{ext}").unwrap(), ..OutputFolder::new(&dir) };
//! let batch = Batch::new(pipeline, Output::Folder(out))
//!     .input(Input::Bytes { name: "beach.qoi".into(), bytes: photo });
//! let report = batch.run(&Default::default());
//! assert_eq!(report.summary(), "1 item: 1 done");
//! assert!(dir.join("thumbs/beach_60.qoi").exists());
//! std::fs::remove_dir_all(&dir).unwrap();
//! ```

mod geometry;
mod input;
mod report;
mod run;
mod sched;
mod step;
mod template;

pub use geometry::{Anchor, Region, Size};
pub use input::{FolderInput, Input, Select};
pub use report::{ItemOutput, ItemResult, ItemStatus, Report, SkipReason, Totals};
pub use run::{
    AnimationIn, AnimationOut, Batch, DryRun, Existing, OnItemFn, Output, OutputFolder, OutputFormat, Progress,
    ProgressSnapshot, RunOptions, SinkFn,
};
pub use step::{CustomFn, CustomStep, MetaEdit, MetaParts, Overlay, OverlayScale, Step};
pub use template::{Template, TemplateError};

use super::adjust::histogram::{apply_auto, auto_many, equalize_many};
use super::quantize::quantize_with;
use super::{
    AnimatedRaster, ComposeOptions, ConvertOptions, Depth, ErrorKind, ImageMeta, ImagingError, Limits, Mode,
    PixelFormat, QuantizeOptions, Raster,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// How a pipeline runs.
#[derive(Clone, Debug, Default)]
pub struct ApplyOptions {
    /// Threads for each operation (0, the default: one per core). Results never depend on it.
    pub threads: usize,
    /// Checked before each step and inside the operations: once set, the run stops with
    /// [`ErrorKind::Cancelled`].
    pub cancel: Option<Arc<AtomicBool>>,
    /// For animations: [`Limits::max_animation_bytes`] bounds the composed canvases held at once (all frames).
    pub limits: Limits,
    /// For animations: how frames are composed into canvases. `None` (the default): 16-bit RGBA when any frame is
    /// deeper than 8 bits, else 8-bit RGBA, on a transparent background with the default arithmetic.
    pub compose: Option<ComposeOptions>,
}

impl ApplyOptions {
    fn cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }
}

/// An image a pipeline made.
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    /// The pixels.
    pub raster: Raster,
    /// The metadata.
    pub meta: ImageMeta,
}

/// Steps run one after another on each image (see the [module documentation](self)).
#[derive(Clone, Debug, Default)]
pub struct Pipeline {
    /// The steps, in order.
    pub steps: Vec<Step>,
}

/// A step's error, with which step (and frame) it came from in its message.
fn step_error(steps: &[Step], i: usize, frame: Option<usize>, e: ImagingError) -> ImagingError {
    if e.kind == ErrorKind::Cancelled || i >= steps.len() {
        return e;
    }
    let at = match frame {
        Some(f) => format!("step {i} ({}), frame {f}", steps[i].name()),
        None => format!("step {i} ({})", steps[i].name()),
    };
    ImagingError { message: format!("{at}: {}", e.message), ..e }
}

impl Pipeline {
    /// A pipeline with no steps (it gives its input back).
    pub fn new() -> Pipeline {
        Pipeline::default()
    }

    /// The pipeline with `step` added at the end.
    pub fn then(mut self, step: Step) -> Pipeline {
        self.steps.push(step);
        self
    }

    /// Adds `step` at the end.
    pub fn push(&mut self, step: Step) {
        self.steps.push(step);
    }

    /// Runs every step on one image. An error names the step: `step 2 (resize): ...` (a cancelled run's error
    /// is left as it is).
    ///
    /// ```
    /// use brightkiln::imaging::batch::{Pipeline, Region, Step};
    /// use brightkiln::imaging::{PixelFormat, Raster};
    /// use brightkiln::Rect;
    /// let p = Pipeline::new().then(Step::Crop(Region::Rect(Rect { x: 50, y: 0, w: 5, h: 5 })));
    /// let e = p.apply(&Raster::new(10, 10, PixelFormat::RGB8).unwrap(), &Default::default(), &Default::default());
    /// assert_eq!(e.unwrap_err().message, "step 0 (crop): the crop region holds no part of the image");
    /// ```
    pub fn apply(&self, r: &Raster, meta: &ImageMeta, o: &ApplyOptions) -> Result<Applied, ImagingError> {
        self.apply_at(r, meta, o).map_err(|(i, e)| step_error(&self.steps, i, None, e))
    }

    /// [`Pipeline::apply`], an error coming with the index of its step.
    pub(crate) fn apply_at(
        &self,
        r: &Raster,
        meta: &ImageMeta,
        o: &ApplyOptions,
    ) -> Result<Applied, (usize, ImagingError)> {
        let (mut r, mut m) = (r.clone(), meta.clone());
        for (i, s) in self.steps.iter().enumerate() {
            if o.cancelled() {
                return Err((i, ImagingError::cancelled()));
            }
            (r, m) = step::run(s, r, m, o).map_err(|e| (i, e))?;
        }
        Ok(Applied { raster: r, meta: m })
    }

    /// Runs every step on an animation's composed canvases and rebuilds its frames (see the
    /// [module documentation](self)). The default image of an animated PNG that is not part of the animation
    /// ([`AnimatedRaster::still`]) goes through [`Pipeline::apply`] on its own. An error names the step and, for
    /// steps run frame by frame, the frame: `step 1 (custom), frame 3: ...`.
    ///
    /// ```
    /// use brightkiln::imaging::batch::{Pipeline, Size, Step};
    /// use brightkiln::imaging::{AnimFrame, AnimatedRaster, Delay, PixelFormat, Raster};
    ///
    /// let mut anim = AnimatedRaster::new(8, 8);
    /// for v in [0.0, 1.0] {
    ///     let mut f = Raster::new(8, 8, PixelFormat::RGBA8).unwrap();
    ///     f.fill([v, 0.0, 0.0, 1.0]);
    ///     anim.frames.push(AnimFrame::new(f, Delay::from_ms(50)));
    /// }
    /// let p = Pipeline::new().then(Step::Resize { size: Size::Exact(4, 4), only_shrink: false, options: Default::default() });
    /// let out = p.apply_animated(&anim, &Default::default()).unwrap();
    /// assert_eq!((out.width, out.height, out.frames.len()), (4, 4, 2));
    /// assert_eq!(out.frames[1].delay, Delay::from_ms(50));
    /// ```
    pub fn apply_animated(&self, anim: &AnimatedRaster, o: &ApplyOptions) -> Result<AnimatedRaster, ImagingError> {
        self.apply_animated_at(anim, o).map_err(|(i, f, e)| step_error(&self.steps, i, f, e))
    }

    /// [`Pipeline::apply_animated`], an error coming with its step (`usize::MAX`: none) and frame.
    pub(crate) fn apply_animated_at(
        &self,
        anim: &AnimatedRaster,
        o: &ApplyOptions,
    ) -> Result<AnimatedRaster, (usize, Option<usize>, ImagingError)> {
        let bad = |e: ImagingError| (usize::MAX, None, e);
        anim.validate().map_err(bad)?;
        if self.steps.iter().all(|s| matches!(s, Step::Meta(_))) {
            let mut out = anim.clone();
            for (i, s) in self.steps.iter().enumerate() {
                if o.cancelled() {
                    return Err((i, None, ImagingError::cancelled()));
                }
                if let Step::Meta(e) = s {
                    e.apply(&mut out.meta);
                }
            }
            return Ok(out);
        }
        let co = o.compose.unwrap_or_else(|| {
            let deep = anim.frames.iter().any(|f| f.raster.format().depth != Depth::U8);
            let format = if deep { PixelFormat::RGBA16 } else { PixelFormat::RGBA8 };
            ComposeOptions { format, ..ComposeOptions::default() }
        });
        let mut canv = Vec::with_capacity(anim.frames.len());
        let mut bytes = 0u64;
        for c in anim.canvases(&co).map_err(bad)? {
            let c = c.map_err(bad)?;
            bytes = bytes.saturating_add(c.byte_size());
            if bytes > o.limits.max_animation_bytes {
                return Err(bad(ImagingError::limit("the composed frames are larger than the animation limit")));
            }
            canv.push(c);
        }
        let mut meta = anim.meta.clone();
        for (i, s) in self.steps.iter().enumerate() {
            if o.cancelled() {
                return Err((i, None, ImagingError::cancelled()));
            }
            let joint = |e: ImagingError| (i, None, e);
            match s {
                Step::Meta(e) => e.apply(&mut meta),
                Step::AutoLevels(v) | Step::AutoContrast(v) => {
                    let v = step::with_base!(v, o, ao);
                    let refs: Vec<&Raster> = canv.iter().collect();
                    let l = auto_many(&refs, &v, matches!(s, Step::AutoContrast(_))).map_err(joint)?;
                    canv = canv.iter().map(|c| apply_auto(c, &l)).collect::<Result<_, _>>().map_err(joint)?;
                }
                Step::Equalize(v) => {
                    let refs: Vec<&Raster> = canv.iter().collect();
                    canv = equalize_many(&refs, &step::with_base!(v, o, ao)).map_err(joint)?;
                }
                Step::Quantize(q) => {
                    let q = QuantizeOptions { threads: o.threads, ..q.clone() };
                    let rgba = ConvertOptions { threads: o.threads, ..ConvertOptions::default() };
                    let pal =
                        quantize_with(canv.len(), |k| Ok(canv[k].convert(PixelFormat::RGBA8, &rgba)?.to_bytes()), &q)
                            .map_err(joint)?;
                    let co = ConvertOptions {
                        palette: Some(pal),
                        dither: q.dither,
                        threads: o.threads,
                        ..ConvertOptions::default()
                    };
                    let ix = PixelFormat::new(Mode::Indexed, Depth::U8);
                    for (k, c) in canv.iter_mut().enumerate() {
                        *c = c.convert(ix, &co).map_err(|e| (i, Some(k), e))?;
                    }
                }
                _ => {
                    let mut first = None;
                    for (k, c) in canv.iter_mut().enumerate() {
                        if o.cancelled() {
                            return Err((i, None, ImagingError::cancelled()));
                        }
                        let (r, m) = step::run(s, c.clone(), meta.clone(), o).map_err(|e| (i, Some(k), e))?;
                        *c = r;
                        first.get_or_insert(m);
                    }
                    if let Some(m) = first {
                        meta = m;
                    }
                }
            }
        }
        let still = match &anim.still {
            Some(r) => Some(self.apply_at(r, &anim.meta, o).map_err(|(i, e)| (i, None, e))?.raster),
            None => None,
        };
        let delays = anim.frames.iter().map(|f| f.delay);
        let mut out = AnimatedRaster::from_canvases(canv.into_iter().zip(delays), true).map_err(|e| {
            let m = format!("the steps gave frames of different sizes or formats ({})", e.message);
            bad(ImagingError::invalid(m))
        })?;
        out.plays = anim.plays;
        out.background = anim.background;
        out.still = still;
        out.meta = meta;
        Ok(out)
    }
}
