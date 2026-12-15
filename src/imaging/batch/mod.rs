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
//!
//! # The text form
//!
//! Pipelines and batches read from and write to documents through [`brightkiln::data`](crate::data):
//! [`Pipeline::from_text`], [`Pipeline::load`], [`Pipeline::to_text`], [`Pipeline::save`] and the same on
//! [`Batch`]; `from_data` / `to_data` work on a [`Document`](crate::data::Document) tree, so the binary form
//! holds them too. A pipeline is a `brightkiln_pipeline` document, a batch a `brightkiln_batch` one, both
//! version 1:
//!
//! ```json
//! {
//!   "format": "brightkiln_batch",
//!   "version": 1,
//!   "inputs": [{"folder": {"path": "photos", "select": {"extensions": ["jpg", "png"]}}}],
//!   "steps": [
//!     {"auto_orient": {}},
//!     {"resize": {"long_edge": 1200, "only_shrink": true}},
//!     {"overlay": {"image": "logo.png", "anchor": "bottom_right", "margin": [16, 16], "opacity": 0.8}},
//!     {"meta": {"keep_only": ["icc"]}}
//!   ],
//!   "output": {"folder": {"path": "web", "template": "{stem}_{width}.{ext}", "keep_structure": true}},
//!   "output_format": {"by_input": {"map": {"png": "qoi"}, "fallback": {"webp": {"effort": 4}}}},
//!   "existing": "skip_up_to_date"
//! }
//! ```
//!
//! **Rules.**
//! - Keys are the Rust field names; names of enum values are their variants in snake case. A variant without
//!   data is a string (`"mirror"`); a variant with data is an object with one key (`{"constant": [0, 0, 0, 1]}`),
//!   and every field inside it must be given.
//! - Each step is an object with one key, its name ([`Step::name`]), holding an object of its options: the
//!   options struct's fields, with the `base` options (`edge`, `light`, `dither`) in the same object.
//!   `threads` and `cancel` are not written anywhere (the run sets them), nor are
//!   [`OpenOptions`](crate::imaging::OpenOptions)'s
//!   `apply_orientation` and `threads`; they read as their defaults.
//! - A value equal to its default is left out when writing (compared bit for bit: `-0.0` is written); a step
//!   with nothing set is `{}`. The defaults are the `Default` of the type holding the field: `rotate`'s `edge`
//!   is `transparent` because [`Transform`](super::resample::Transform)'s is. Keys marked **required** below have
//!   no default.
//! - Reading is strict: an unknown key, a key given twice, a wrong type, a whole number outside its field's type,
//!   a float outside `f32` or not finite, an unknown name, a missing or unknown `format` or `version`, and a
//!   value outside the range its operation accepts (a negative sigma, posterize levels below 2) are errors with
//!   the line and column of the value and the path to it: `line 7, column 19: steps[2].resize.fit[1]: expected a
//!   whole number from 0 to 4294967295, found -3`. Ranges that depend on the image are still checked when the
//!   step runs. JSON and the binary form read the same tree; XML and CSV do not hold this shape.
//! - Writing puts keys in field order and each value on one line when it fits in 100 columns. Floats are
//!   written in their shortest form that reads back to the same bits (an `f32` as its shortest `f32` decimal),
//!   so reading the text and writing it again gives the same text.
//! - Paths: reading joins every relative path to [`LoadOptions::base`] ([`Pipeline::load`] and [`Batch::load`]
//!   use the document's folder when it is empty); writing makes paths relative to the folder given, by their
//!   parts (`../art/logo.png`), and leaves them absolute when that cannot be done. The pictures and files steps
//!   name are read when the document is read ([`LoadOptions::files`]) and recorded in [`Pipeline::sources`];
//!   writing a step whose picture was made or changed in code is an error, as are steps and inputs with no text
//!   form: [`Step::Custom`], [`Input::Bytes`], [`Input::Image`], [`Input::Animation`] and [`Output::Sink`].
//!
//! **Shared values.**
//!
//! | Value | Form |
//! |---|---|
//! | colour | `[r, g, b, a]`, floats (`[1, 1, 1, 1]` is white) |
//! | palette entry | `[r, g, b, a]`, 0 to 255 |
//! | rectangle | `[x, y, w, h]` |
//! | `edge` | `"clamp"`, `"wrap"`, `"mirror"`, `"reflect"`, `"transparent"` or `{"constant": colour}` |
//! | `light` | `"auto"`, `"linear"` or `"stored"` |
//! | `dither` | `"none"`, `{"ordered": {"size": 2/4/8/16, "amount"?: f}}` or `{"diffusion": {"kernel": "floyd_steinberg" / "jarvis_judice_ninke" / "stucki" / "burkes" / "sierra" / "sierra_lite" / "atkinson", "serpentine": bool}}` |
//! | `anchor` | `"top_left"`, `"top"`, `"top_right"`, `"left"`, `"centre"`, `"right"`, `"bottom_left"`, `"bottom"`, `"bottom_right"` |
//! | `sampler` | `"nearest"`, `"bilinear"`, `"catmull_rom"`, `"mitchell"`, `"lanczos3"`, `"box"` |
//! | pixel format | `{"mode": "grey"/"grey_alpha"/"rgb"/"rgba"/"indexed"/"cmyk", "depth": "u8"/"u16"/"f32", "space"?: "srgb"/"linear"}`; `space` defaults to what [`PixelFormat::new`] picks |
//! | `shape` | `"square"`, `"disk"` or `{"custom": [".#.", "###", ".#."]}` (rows, `#` in) |
//!
//! Filter steps also take `edge`, `light` and `dither`; adjustment steps (and `overlay`) `light` and `dither`.
//!
//! **Steps** (keys with their defaults):
//!
//! | Step | Keys |
//! |---|---|
//! | `auto_orient` | none |
//! | `orient` | `orientation` **required**: `"normal"`, `"mirror_horizontal"`, `"rotate180"`, `"mirror_vertical"`, `"transpose"`, `"rotate90"`, `"transverse"`, `"rotate270"` |
//! | `rotate` | `degrees` **required**, `sampler` (`"lanczos3"`), `frame` (`"fit"`, `"same"` or `{"rect": rectangle}`), `edge` (`"transparent"`) |
//! | `crop` | one of `rect` (rectangle), `fraction` (`[x, y, w, h]` of the size) or `aspect` (`{"w", "h", "anchor" ("centre")}`) |
//! | `pad` | `left`, `top`, `right`, `bottom` (0), `edge` (`"clamp"`) |
//! | `pad_to` | `width`, `height` **required**, `anchor` (`"centre"`), `edge` (`"clamp"`) |
//! | `resize` | one size: `exact` `[w, h]`, `width` n, `height` n, `fit` `[w, h]`, `fill` `[w, h]`, `long_edge` n, `short_edge` n, `scale` f; then `only_shrink` (false), `sampler` (`"lanczos3"`), `src` (`[x, y, w, h]`, none) |
//! | `gaussian_blur` | `sigma_x`, `sigma_y` (1), `method` (`"auto"`, `"exact"`, `"boxes"`) |
//! | `box_blur` | `radius_x`, `radius_y` (0) |
//! | `sharpen` | `amount` (1) |
//! | `unsharp_mask` | `amount` (1), `sigma` (1), `threshold` (0) |
//! | `convolve` | `kernel` (identity: `{"width", "height", "weights"}` or a separable `{"row", "col"}`, with `"anchor": [x, y]` when not the centre), `bias` (0) |
//! | `median` | `radius` (1), `shape` (`"square"`) |
//! | `morphology` | `op` (`"dilate"`, `"erode"`, `"open"`, `"close"`), `radius` (1), `shape` (`"square"`), `channels` (`"all"`, `"colour"`, `"alpha"` or `{"mask": bits}`) |
//! | `add_noise` | `kind` (`{"gaussian": {"sigma": 0.05}}`, `{"uniform": {"amount"}}` or `{"salt_and_pepper": {"density"}}`), `seed` (0), `monochrome`, `alpha` (false) |
//! | `detect_edges` | `operator` (`"sobel"`, `"scharr"`, `"laplacian"`), `scale` (1), `direction` (false) |
//! | `brightness_contrast` | `brightness` (0), `contrast` (1), `pivot` (0.5) |
//! | `exposure` | `stops`, `offset` (0) |
//! | `gamma` | `gamma` (1) |
//! | `levels` | `master`, `red`, `green`, `blue`, `alpha` (each `{"in_black": 0, "in_white": 1, "gamma": 1, "out_black": 0, "out_white": 1}`), `clip` (true) |
//! | `curves` | `master`, `red`, `green`, `blue`, `alpha` (each points `[[x, y], ...]`, `[[0, 0], [1, 1]]`) |
//! | `invert` | none |
//! | `posterize` | `levels` (4) |
//! | `threshold` | `level` (0.5), `per_channel` (false) |
//! | `hsl` | `hue` (0), `saturation` (1), `lightness` (0) |
//! | `vibrance` | `amount` (0) |
//! | `color_balance` | `shadows`, `midtones`, `highlights` (`[0, 0, 0]`), `preserve_luminosity` (true) |
//! | `white_balance` | `temperature`, `target` (6504), `tint` (0), `gains` (`[r, g, b]`, none) |
//! | `greyscale` | `weights` (`[0.2126, 0.7152, 0.0722]`) |
//! | `channel_mixer` | `matrix` (4 rows of 5, identity) |
//! | `auto_levels`, `auto_contrast` | `clip` (0.001) |
//! | `equalize` | `by` (`"per_channel"`, `"luma"`) |
//! | `set_alpha` | `value` **required** |
//! | `multiply_alpha` | `factor` **required** |
//! | `overlay` | `image` **required** (a path), `anchor` (`"centre"`), `margin` (`[0, 0]`), `scale` (`"none"`, `{"width": fraction}` or `{"fixed": [w, h]}`), `x`, `y` (0), `op` (`"over"`; `"clear"`, `"source"`, `"destination"`, `"destination_over"`, `"in"`, `"destination_in"`, `"out"`, `"destination_out"`, `"atop"`, `"destination_atop"`, `"xor"`, `"lighter"`), `blend` (`"normal"`; `"multiply"`, `"screen"`, `"overlay"`, `"darken"`, `"lighten"`, `"color_dodge"`, `"color_burn"`, `"hard_light"`, `"soft_light"`, `"difference"`, `"exclusion"`, `"add"`, `"subtract"`, `"divide"`, `"hue"`, `"saturation"`, `"color"`, `"luminosity"`), `opacity` (1), `mask` (`{"image" required, "offset": [x, y], "channel": "auto"/"grey"/"alpha"/"luma"}`, none), `luma_weights` (Rec. 709) |
//! | `convert` | `format` **required** (a pixel format), `background` (colour, none), `luma_weights` (Rec. 709), `luma_linear` (false), `palette` (entries, none), `dither` (`"none"`) |
//! | `quantize` | `colors` (256), `refine` (3), `reserve` (`[]`), `dither` (`"none"`) |
//! | `transform` | one map: `matrix` (`[a, b, c, d, e, f]`: x' = a·x + b·y + c, y' = d·x + e·y + f) or `moves` (a list of `{"translate": [x, y]}`, `{"scale": [x, y]}`, `{"rotate": degrees}`, `{"rotate_about": [degrees, x, y]}`, `{"shear": [x, y]}`, `{"flip_h": width}`, `{"flip_v": height}`, applied in order and written back as the matrix); then `sampler` (`"lanczos3"`), `frame` (`"fit"`), `edge` (`"transparent"`) |
//! | `project` | one map: `matrix` (`[a, b, c, d, e, f, g, h, i]`: x' = (a·x + b·y + c) / w, y' = (d·x + e·y + f) / w, w = g·x + h·y + i) or `quad` (`{"rect": [x, y, w, h], "to": [[x, y], ...]}`: the rectangle's top-left, top-right, bottom-right and bottom-left corners onto four points, written back as the matrix); then `sampler` (`"lanczos3"`), `frame` (`"fit"`), `edge` (`"transparent"`). A pipeline holding it is written as version 2 |
//! | `resize_by` | `sx`, `sy` **required**, `sampler` (`"lanczos3"`), `src` (`[x, y, w, h]`, none) |
//! | `crop_subpixel` | `x`, `y`, `width`, `height` **required**, `sampler` (`"lanczos3"`) |
//! | `alpha_to_grey` | none |
//! | `alpha_from_grey` | `grey` **required** (a path: an image of the same size) |
//! | `meta` | not an object of options but one edit: `"strip_all"`, `{"strip": groups}`, `{"keep_only": groups}`, `{"set_text": {"key", "value"}}`, `{"remove_text": key}`, `{"set_density": {"x", "y", "unit": "unknown"/"meter"/"inch"}}`, `{"set_icc": {"file" required (a path), "name" ("")}}`, `{"set_modified": "YYYY-MM-DDTHH:MM:SS"}`; groups are a list of `"icc"`, `"exif"`, `"text"`, `"density"`, `"modified"`, `"colour"`, `"raw"`, `"other"` |
//!
//! **A batch document** has `format` and `version`, then:
//!
//! | Key | Value (default) |
//! |---|---|
//! | `inputs` | a list (`[]`) of `{"file": path}`, `{"files": [paths]}` or `{"folder": {"path" required, "recursive" (true), "select" (`"detected"`, `"all"` or `{"extensions": ["jpg", ...]}`), "hidden" (false), "links" (false)}}` |
//! | `steps` | **required**: the pipeline's steps |
//! | `output` | **required**: `"memory"` or `{"folder": {"path" required, "template" ("{stem}.{ext}"), "keep_structure" (false)}}` |
//! | `output_format` | (`{"same_as_input": {}}`) `{"fixed": format}`, `{"same_as_input": {"options": [formats], "fallback": format}}` or `{"by_input": {"map": {"jpeg": format, ...}, "fallback": format}}` (fallback `{"png": {}}`) |
//! | `existing` | `"error"`, `"skip"`, `"replace"`, `"skip_up_to_date"` |
//! | `animation_in` | `"keep"`, `"first_frame"` |
//! | `animation_out` | `"first_frame"`, `"error"`, `"frames"` |
//! | `open` | `{"limits": {"max_width", "max_height", "max_pixels", "max_chunk", "max_metadata", "max_frames", "max_animation_bytes"}, "keep_metadata" (true), "strict", "allow_partial", "expand_palette" (false), "max_file_bytes" (1 GiB), "page" (0)}`; the steps' pictures are read with these too (page 0) |
//!
//! A format (`fixed`, `fallback`, the entries of `options` and `map`) is `"pnm"`, `"pfm"`, `"qoi"` or one of:
//!
//! | Format | Keys (default) |
//! |---|---|
//! | `png` | `depth` (`"auto"`, `"eight"`, `"sixteen"`), `space` (`"srgb"`/`"linear"`, none), `dither` (`"none"`), `reduce` (true), `filter` (`"adaptive"`; `"none"`, `"sub"`, `"up"`, `"average"`, `"paeth"`), `compression` (`"default"`; `"fast"`, `"small"`, `{"custom": {"level": 0-9, "strategy": "default"/"huffman_only"/"rle"}}`), `interlace` (false), `idat_size` (65536), `keep_unsafe_chunks` (false), `write_color_tag` (true), `default_image` (`"auto"`, `"first_frame"`), `frame_layout` (`"optimized"`, `"as_given"`) |
//! | `jpeg` | `quality` (75; 1-100), `chroma_quality` (1-100, none: the quality), `tables` (`{"luma": [64 values], "chroma": [64 values]}`, row order, 1-255; none: from the quality), `subsampling` (`"4:2:0"`; `"4:4:4"`, `"4:2:2"`, `"4:4:0"`, `"4:1:1"`), `color` (`"grey"`/`"ycbcr"`/`"rgb"`/`"cmyk"`/`"ycck"`, none: chosen), `progressive` (false), `optimize` (true), `restart` (`"none"`, `{"rows": n}`, `{"mcus": n}`), `alpha` (`{"flatten": [255, 255, 255]}`, `"ignore"`, `"error"`), `write_jfif`, `write_icc`, `write_exif`, `write_xmp`, `write_comments`, `write_segments` (true) |
//! | `bmp` | `bits` (`"auto"`, `"palette"`, `"rgb"`, `"rgba"`) |
//! | `tiff` | `compression` (`"lzw"`; `"none"`, `"pack_bits"`, `"deflate"`, `"group4"`), `deflate_level` (6), `predictor` (`"none"`/`"horizontal"`/`"float"`, none: chosen), `layout` (`"strips"`, `{"strip_rows": n}`, `{"tiles": {"width", "height"}}`), `big_endian` (false), `big_tiff` (`"auto"`, `"always"`, `"never"`), `reduce` (true) |
//! | `webp` | `effort` (6), `exact` (false), `reduce` (true), `write_icc`, `write_exif`, `write_xmp` (true), `lossy` (none: lossless; `{"quality" (75; 0-100), "effort" (4; 0-6), "filter_strength" (60; 0-100), "strong_filter" (true), "sharpness" (0; 0-7), "auto_filter" (false), "segments" (4; 1-4), "sns" (50; 0-100), "partitions" (0; 0-3), "alpha": {"quality" (100; 0-100), "filter" (`"fast"`; `"none"`, `"best"`), "effort" (1; 0-1)}, "target" (`"none"`, `{"size": bytes}`, `{"psnr": dB}`), "passes" (6; 1-10)}`), `frames` (`"as_still"`, `"smaller"`, `{"each": ["lossless"/"lossy", ...]}`), `frame_layout` (`"optimized"`, `"as_given"`) |
//! | `gif` | `quantize` (`{"colors", "refine", "reserve", "dither"}`, dithered `{"ordered": {"size": 8}}` by default), `tables` (`"auto"`, `"global"`, `"local"`), `interlace` (false) |

mod geometry;
mod input;
mod report;
mod run;
mod sched;
mod step;
mod template;
pub(crate) mod text;

pub use geometry::{Anchor, Region, Size};
pub use input::{FolderInput, Input, Select};
pub use report::{ItemOutput, ItemResult, ItemStatus, Report, SkipReason, Totals};
pub use run::{
    AnimationIn, AnimationOut, Batch, DryRun, Existing, OnItemFn, Output, OutputFolder, OutputFormat, Progress,
    ProgressSnapshot, RunOptions, SinkFn,
};
pub(crate) use step::run as run_step;
pub use step::{CustomFn, CustomStep, MetaEdit, MetaParts, Overlay, OverlayScale, ProfileConversion, Step};
pub use template::{Template, TemplateError};
pub(crate) use text::doc as text_doc;
pub(crate) use text::edit as text_edit;
pub(crate) use text::options as text_options;
pub(crate) use text::view as text_view;
pub(crate) use text::STEP_NAMES;
pub use text::{FileFn, LoadOptions, Sources};

use super::adjust::histogram::{apply_auto, auto_many, equalize_many};
use super::quantize::quantize_pixels_on;
use super::{
    AnimatedRaster, ComposeOptions, ConvertOptions, Depth, ErrorKind, ImageMeta, ImagingError, Limits, Mode,
    PixelFormat, QuantizeOptions, Raster, Runner,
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

    /// A runner on the run's threads, stopping when its cancel flag is set.
    pub(crate) fn runner(&self) -> Runner {
        let r = Runner::new(self.threads);
        match &self.cancel {
            Some(c) => r.with_cancel(c.clone()),
            None => r,
        }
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
    /// Where the pictures and files the steps hold came from, for the text form ([`Pipeline::to_text`]).
    /// Filled by reading a document; record them yourself for a pipeline built in code.
    pub sources: Sources,
}

/// Equal when the steps are ([`Pipeline::sources`] is bookkeeping for writing and is left out).
impl PartialEq for Pipeline {
    fn eq(&self, o: &Pipeline) -> bool {
        self.steps == o.steps
    }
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

    /// Runs the steps on one image without metadata (0.34's filters): add-noise steps as if the image's
    /// top-left pixel were at `origin` of a larger image, so a part of an image gets that part's noise. An error
    /// names its step as [`Pipeline::apply`]'s do.
    pub(crate) fn run_at(&self, r: &Raster, origin: (u32, u32), o: &ApplyOptions) -> Result<Raster, ImagingError> {
        let mut r = r.clone();
        for (i, s) in self.steps.iter().enumerate() {
            if o.cancelled() {
                return Err(ImagingError::cancelled());
            }
            let out = match s {
                Step::AddNoise(v) => super::filter::add_noise_at(&r, &step::with_base!(v, o, fo), origin),
                _ => step::run(s, r, ImageMeta::default(), o).map(|(r, _)| r),
            };
            r = out.map_err(|e| step_error(&self.steps, i, None, e))?;
        }
        Ok(r)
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
                    let run = o.runner();
                    let pixels = |k: usize| Ok(canv[k].convert_on(PixelFormat::RGBA8, &rgba, &run)?.to_bytes());
                    let pal = quantize_pixels_on(canv.len(), pixels, &q, &run).map_err(joint)?;
                    let co = ConvertOptions {
                        palette: Some(pal),
                        dither: q.dither,
                        threads: o.threads,
                        ..ConvertOptions::default()
                    };
                    let ix = PixelFormat::new(Mode::Indexed, Depth::U8);
                    for (k, c) in canv.iter_mut().enumerate() {
                        *c = c.convert_on(ix, &co, &run).map_err(|e| (i, Some(k), e))?;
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
