//! The steps of a [`Pipeline`](super::Pipeline) and how one step changes one image.

use super::geometry::{Anchor, Region, Size};
use super::ApplyOptions;
use crate::imaging::adjust::{
    self, AdjustOptions, AutoLevels, BrightnessContrast, ChannelMixer, ColorBalance, Curves, Equalize, Exposure, Gamma,
    Greyscale, Hsl, Levels, Posterize, Threshold, Vibrance, WhiteBalance,
};
use crate::imaging::color::{self, Profile};
use crate::imaging::composite::{self, Composite};
use crate::imaging::filter::{
    self, AddNoise, BoxBlur, Convolve, EdgeDetect, FilterOptions, GaussianBlur, Median, Morphology, Sharpen,
    UnsharpMask,
};
use crate::imaging::resample::{self, crop::copy_region, Affine, Projective, Transform};
use crate::imaging::{
    auto_orient, ConvertOptions, Density, Edge, IccProfile, ImageMeta, ImagingError, Orientation, PixelFormat,
    QuantizeOptions, Raster, Runner, TextEntry, Timestamp,
};
use std::fmt;
use std::sync::Arc;

/// One step of a [`Pipeline`](super::Pipeline): an existing operation with its own options.
///
/// Each step does exactly what calling its operation by hand does (the hand call is named on each variant); the
/// `threads` and `cancel` fields inside a step's options are replaced by the run's ([`ApplyOptions`]), which never
/// changes a result. Steps that resolve something against the image (a [`Size`], a [`Region`], an [`Anchor`]) do
/// it with the public `resolve` / `place` methods, so a loop written by hand can do the same.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Turns the image as its metadata's orientation says: [`auto_orient`](crate::imaging::auto_orient).
    AutoOrient,
    /// A lossless quarter turn, half turn or mirror: [`Raster::orient`].
    Orient(Orientation),
    /// A turn by any angle, positive clockwise: [`resample::rotate`].
    Rotate {
        /// The angle in degrees.
        degrees: f64,
        /// The sampler, output frame, edge and light.
        transform: Transform,
    },
    /// Keeps a part of the image: [`Raster::crop`] with [`Region::resolve`].
    Crop(Region),
    /// Adds borders: [`Raster::pad`].
    Pad {
        /// Pixels added on the left.
        left: u32,
        /// Pixels added on top.
        top: u32,
        /// Pixels added on the right.
        right: u32,
        /// Pixels added at the bottom.
        bottom: u32,
        /// What the new pixels are.
        edge: Edge,
    },
    /// Makes the image exactly `width` x `height`, the old image placed by `anchor` ([`Anchor::place`]): parts
    /// outside are cut and new parts come from `edge`. The same as [`Raster::pad`] by the uncovered sides, then
    /// [`Raster::crop`] to the size.
    PadTo {
        /// The new width.
        width: u32,
        /// The new height.
        height: u32,
        /// Where the old image sits.
        anchor: Anchor,
        /// What the new pixels are.
        edge: Edge,
    },
    /// Resizes to [`Size::resolve`] with [`resample::resize`]; with `only_shrink`, an image the size would make
    /// wider or taller is left as it is.
    Resize {
        /// The target size.
        size: Size,
        /// Never make an image larger.
        only_shrink: bool,
        /// The sampler, source window, edge and light.
        options: resample::Resize,
    },
    /// [`filter::gaussian_blur`].
    GaussianBlur(GaussianBlur),
    /// [`filter::box_blur`].
    BoxBlur(BoxBlur),
    /// [`filter::sharpen`].
    Sharpen(Sharpen),
    /// [`filter::unsharp_mask`].
    UnsharpMask(UnsharpMask),
    /// [`filter::convolve`].
    Convolve(Convolve),
    /// [`filter::median`].
    Median(Median),
    /// [`filter::morphology`].
    Morphology(Morphology),
    /// [`filter::add_noise`].
    AddNoise(AddNoise),
    /// [`filter::detect_edges`]; the image becomes the edge magnitude (a direction is not kept).
    DetectEdges(EdgeDetect),
    /// [`adjust::brightness_contrast`].
    BrightnessContrast(BrightnessContrast),
    /// [`adjust::exposure`].
    Exposure(Exposure),
    /// [`adjust::gamma`].
    Gamma(Gamma),
    /// [`adjust::levels`].
    Levels(Levels),
    /// [`adjust::curves`].
    Curves(Curves),
    /// [`adjust::invert`].
    Invert(AdjustOptions),
    /// [`adjust::posterize`].
    Posterize(Posterize),
    /// [`adjust::threshold`].
    Threshold(Threshold),
    /// [`adjust::hsl`].
    Hsl(Hsl),
    /// [`adjust::vibrance`].
    Vibrance(Vibrance),
    /// [`adjust::color_balance`].
    ColorBalance(ColorBalance),
    /// [`adjust::white_balance`].
    WhiteBalance(WhiteBalance),
    /// [`adjust::greyscale`].
    Greyscale(Greyscale),
    /// [`adjust::channel_mixer`].
    ChannelMixer(ChannelMixer),
    /// [`adjust::auto_levels`] (on an animation, measured over every frame together).
    AutoLevels(AutoLevels),
    /// [`adjust::auto_contrast`] (on an animation, measured over every frame together).
    AutoContrast(AutoLevels),
    /// [`adjust::equalize`] (on an animation, counted over every frame together).
    Equalize(Equalize),
    /// [`adjust::set_alpha`].
    SetAlpha {
        /// The new alpha, 0..=1.
        value: f32,
        /// Light, dither, threads and cancel flag.
        base: AdjustOptions,
    },
    /// [`adjust::multiply_alpha`].
    MultiplyAlpha {
        /// The factor.
        factor: f32,
        /// Light, dither, threads and cancel flag.
        base: AdjustOptions,
    },
    /// Draws another image on top (a watermark, a frame, a logo): see [`Overlay`].
    Overlay(Box<Overlay>),
    /// Changes the pixel format: [`Raster::convert`].
    Convert {
        /// The new format.
        format: PixelFormat,
        /// Background, grey weights, palette and dither.
        options: ConvertOptions,
    },
    /// Makes the image indexed: [`Raster::to_indexed`] (on an animation, one palette for every frame).
    Quantize(QuantizeOptions),
    /// Maps the image through an affine map (moves, scales, turns, shears; source to output):
    /// [`resample::transform`].
    Transform {
        /// The map.
        matrix: Affine,
        /// The sampler, output frame, edge and light.
        transform: Transform,
    },
    /// Scales the image by factors, the size rounded to whole pixels: [`resample::resize_by`].
    ResizeBy {
        /// The horizontal factor (finite, above 0).
        sx: f64,
        /// The vertical factor (finite, above 0).
        sy: f64,
        /// The sampler, source window, edge and light.
        options: resample::Resize,
    },
    /// A region at a sub-pixel position, resampled: [`resample::crop_subpixel`].
    CropSubpixel {
        /// The region's left edge, in source pixels.
        x: f64,
        /// The region's top edge, in source pixels.
        y: f64,
        /// The width.
        width: u32,
        /// The height.
        height: u32,
        /// The sampler, edge and light (the source window is the region).
        options: resample::Resize,
    },
    /// The image's alpha as a grey image: [`adjust::alpha_to_grey`].
    AlphaToGrey,
    /// Takes alpha from a grey image of the same size: [`adjust::alpha_from_grey`].
    AlphaFromGrey {
        /// The grey image (cloning a raster shares its tiles).
        grey: Raster,
        /// Light, dither, threads and cancel flag.
        base: AdjustOptions,
    },
    /// Changes the metadata: see [`MetaEdit`].
    Meta(MetaEdit),
    /// Maps the image through a projective map (a perspective; source to output): [`resample::project`]. A
    /// pipeline holding it is written as version 2 (0.34 2d2).
    Project {
        /// The map.
        matrix: Projective,
        /// The sampler, output frame, edge and light.
        transform: Transform,
    },
    /// Converts the colours from the image's profile to another: see [`ProfileConversion`]. A pipeline holding it
    /// is written as version 3 (0.34 4a1).
    ConvertProfile(ProfileConversion),
    /// Code of your own: see [`CustomStep`].
    Custom(CustomStep),
}

impl Step {
    /// The step's name in snake case (`"auto_orient"`, `"gaussian_blur"`, ...), as error messages give it.
    ///
    /// ```
    /// use brightkiln::imaging::batch::Step;
    /// assert_eq!(Step::AutoOrient.name(), "auto_orient");
    /// ```
    pub fn name(&self) -> &str {
        match self {
            Step::AutoOrient => "auto_orient",
            Step::Orient(_) => "orient",
            Step::Rotate { .. } => "rotate",
            Step::Crop(_) => "crop",
            Step::Pad { .. } => "pad",
            Step::PadTo { .. } => "pad_to",
            Step::Resize { .. } => "resize",
            Step::GaussianBlur(_) => "gaussian_blur",
            Step::BoxBlur(_) => "box_blur",
            Step::Sharpen(_) => "sharpen",
            Step::UnsharpMask(_) => "unsharp_mask",
            Step::Convolve(_) => "convolve",
            Step::Median(_) => "median",
            Step::Morphology(_) => "morphology",
            Step::AddNoise(_) => "add_noise",
            Step::DetectEdges(_) => "detect_edges",
            Step::BrightnessContrast(_) => "brightness_contrast",
            Step::Exposure(_) => "exposure",
            Step::Gamma(_) => "gamma",
            Step::Levels(_) => "levels",
            Step::Curves(_) => "curves",
            Step::Invert(_) => "invert",
            Step::Posterize(_) => "posterize",
            Step::Threshold(_) => "threshold",
            Step::Hsl(_) => "hsl",
            Step::Vibrance(_) => "vibrance",
            Step::ColorBalance(_) => "color_balance",
            Step::WhiteBalance(_) => "white_balance",
            Step::Greyscale(_) => "greyscale",
            Step::ChannelMixer(_) => "channel_mixer",
            Step::AutoLevels(_) => "auto_levels",
            Step::AutoContrast(_) => "auto_contrast",
            Step::Equalize(_) => "equalize",
            Step::SetAlpha { .. } => "set_alpha",
            Step::MultiplyAlpha { .. } => "multiply_alpha",
            Step::Overlay(_) => "overlay",
            Step::Convert { .. } => "convert",
            Step::Quantize(_) => "quantize",
            Step::Transform { .. } => "transform",
            Step::ResizeBy { .. } => "resize_by",
            Step::CropSubpixel { .. } => "crop_subpixel",
            Step::AlphaToGrey => "alpha_to_grey",
            Step::AlphaFromGrey { .. } => "alpha_from_grey",
            Step::Meta(_) => "meta",
            Step::Project { .. } => "project",
            Step::ConvertProfile(_) => "convert_profile",
            Step::Custom(c) => &c.name,
        }
    }
}

/// How an [`Overlay`]'s image is sized against each image it is drawn on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum OverlayScale {
    /// As it is (the default).
    #[default]
    None,
    /// Its width this fraction of the image's width (finite and above 0), its height keeping its aspect (both
    /// rounded half away from zero, at least 1), resized with [`resample::resize`] and default options.
    Width(f64),
    /// Exactly this size, resized with [`resample::resize`] and default options.
    Fixed(u32, u32),
}

/// [`Step::Overlay`]: another image drawn on top of each image, placed by an anchor.
///
/// The overlay is sized by [`OverlayScale`], placed with [`Anchor::place`], moved `margin` pixels inwards from
/// the anchored edges (not at all along a middle), moved by `composite.x` and `composite.y`, and drawn with
/// [`composite::composite`] and the rest of `composite`.
///
/// ```
/// use brightkiln::imaging::batch::{Anchor, Overlay, Pipeline, Step};
/// use brightkiln::imaging::{PixelFormat, Raster};
///
/// let mut logo = Raster::new(2, 2, PixelFormat::RGBA8).unwrap();
/// logo.fill([1.0, 1.0, 1.0, 1.0]);
/// let p = Pipeline::new().then(Step::Overlay(Box::new(Overlay { margin: (1, 1), ..Overlay::new(logo, Anchor::BottomRight) })));
/// let photo = Raster::new(6, 5, PixelFormat::RGB8).unwrap();
/// let out = p.apply(&photo, &Default::default(), &Default::default()).unwrap().raster;
/// assert_eq!(out.get_pixel(3, 2), Some([1.0, 1.0, 1.0, 1.0])); // 2 x 2 at (3, 2): 1 px from the corner
/// assert_eq!(out.get_pixel(5, 4), Some([0.0, 0.0, 0.0, 1.0]));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    /// The image drawn (cloning a raster shares its tiles).
    pub image: Raster,
    /// Where it sits.
    pub anchor: Anchor,
    /// Pixels inwards from the anchored edges, horizontally and vertically (may be negative).
    pub margin: (i32, i32),
    /// Its size against each image.
    pub scale: OverlayScale,
    /// The operator, blend mode, opacity and mask; `x` and `y` are added to the anchored place.
    pub composite: Composite,
}

impl Overlay {
    /// `image` at `anchor`, no margin, as it is, drawn over with the default [`Composite`].
    pub fn new(image: Raster, anchor: Anchor) -> Overlay {
        Overlay { image, anchor, margin: (0, 0), scale: OverlayScale::None, composite: Composite::default() }
    }

    /// The overlay sized for an image of `w` x `h`, and its top-left corner there.
    ///
    /// ```
    /// use brightkiln::imaging::batch::{Anchor, Overlay, OverlayScale};
    /// use brightkiln::imaging::{PixelFormat, Raster};
    /// let o = Overlay { scale: OverlayScale::Width(0.25), ..Overlay::new(Raster::new(40, 10, PixelFormat::RGBA8).unwrap(), Anchor::Bottom) };
    /// let (img, x, y) = o.place(400, 300, &Default::default()).unwrap();
    /// assert_eq!((img.width(), img.height(), x, y), (100, 25, 150, 275));
    /// ```
    pub fn place(&self, w: u32, h: u32, base: &FilterOptions) -> Result<(Raster, i32, i32), ImagingError> {
        let (ow, oh) = (self.image.width(), self.image.height());
        let size = match self.scale {
            OverlayScale::None => None,
            OverlayScale::Width(f) => {
                if !(f.is_finite() && f > 0.0) {
                    return Err(ImagingError::invalid("an overlay's width fraction is finite and above 0"));
                }
                let nw = Size::Scale(f).resolve(w, 1)?.0;
                Some(Size::Width(nw).resolve(ow, oh)?)
            }
            OverlayScale::Fixed(a, b) => Some(Size::Exact(a, b).resolve(ow.max(1), oh.max(1))?),
        };
        let img = match size {
            None => self.image.clone(),
            Some((a, b)) => {
                let o = resample::Resize { base: base.clone(), ..Default::default() };
                resample::resize(&self.image, a, b, &o)?
            }
        };
        let (ax, ay) = self.anchor.place((w, h), (img.width(), img.height()));
        let (hp, vp) = self.anchor.parts();
        let inward = |part: u8, m: i32| match part {
            0 => m,
            1 => 0,
            _ => m.saturating_neg(),
        };
        let x = ax.saturating_add(inward(hp, self.margin.0)).saturating_add(self.composite.x);
        let y = ay.saturating_add(inward(vp, self.margin.1)).saturating_add(self.composite.y);
        Ok((img, x, y))
    }
}

/// Groups of [`ImageMeta`] fields, for [`MetaEdit::Strip`] and [`MetaEdit::KeepOnly`].
///
/// The default is no group; [`MetaParts::all`] is every group. [`ImageMeta::orientation`] (the turn still to
/// apply) is never stripped: it is not stored data but what the pixels still need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MetaParts {
    /// The ICC profile.
    pub icc: bool,
    /// The EXIF data.
    pub exif: bool,
    /// Text entries (XMP included).
    pub text: bool,
    /// The pixel density.
    pub density: bool,
    /// The modification time.
    pub modified: bool,
    /// Gamma, chromaticities and the sRGB intent.
    pub colour: bool,
    /// Unknown PNG chunks and JPEG application segments.
    pub raw: bool,
    /// Significant bits and the suggested background.
    pub other: bool,
}

impl MetaParts {
    /// Every group.
    pub fn all() -> MetaParts {
        MetaParts {
            icc: true,
            exif: true,
            text: true,
            density: true,
            modified: true,
            colour: true,
            raw: true,
            other: true,
        }
    }

    /// The groups not in `self`.
    pub fn complement(self) -> MetaParts {
        MetaParts {
            icc: !self.icc,
            exif: !self.exif,
            text: !self.text,
            density: !self.density,
            modified: !self.modified,
            colour: !self.colour,
            raw: !self.raw,
            other: !self.other,
        }
    }

    /// Clears these groups in `meta`.
    pub fn strip(self, meta: &mut ImageMeta) {
        if self.icc {
            meta.icc = None;
        }
        if self.exif {
            meta.exif = None;
        }
        if self.text {
            meta.text.clear();
        }
        if self.density {
            meta.density = None;
        }
        if self.modified {
            meta.modified = None;
        }
        if self.colour {
            meta.gamma = None;
            meta.chromaticities = None;
            meta.srgb_intent = None;
        }
        if self.raw {
            meta.png_chunks.clear();
            meta.jpeg_segments.clear();
        }
        if self.other {
            meta.significant_bits = None;
            meta.background = None;
        }
    }
}

/// [`Step::Meta`]: a change to the metadata (the pixels are left alone).
///
/// ```
/// use brightkiln::imaging::batch::{MetaEdit, MetaParts};
/// use brightkiln::imaging::{ImageMeta, TextEntry};
/// let mut m = ImageMeta { exif: Some(vec![1, 2]), ..ImageMeta::default() };
/// m.text.push(TextEntry::new("Title", "old"));
/// MetaEdit::SetText { key: "Title".into(), value: "new".into() }.apply(&mut m);
/// assert_eq!(m.text_value("Title"), Some("new"));
/// MetaEdit::Strip(MetaParts { exif: true, ..MetaParts::default() }).apply(&mut m);
/// assert!(m.exif.is_none() && m.text.len() == 1);
/// ```
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetaEdit {
    /// Clears every group ([`MetaParts::all`]).
    StripAll,
    /// Clears these groups.
    Strip(MetaParts),
    /// Clears every group but these.
    KeepOnly(MetaParts),
    /// Sets a text entry: the first entry with this key gets the value and later ones are removed; with none, a
    /// plain entry is added at the end.
    SetText {
        /// The key.
        key: String,
        /// The value.
        value: String,
    },
    /// Removes every text entry with this key.
    RemoveText(String),
    /// Sets the pixel density.
    SetDensity(Density),
    /// Sets the ICC profile.
    SetIcc(IccProfile),
    /// Sets the modification time (there is no "now": results never depend on the clock).
    SetModified(Timestamp),
}

impl MetaEdit {
    /// Makes the change.
    pub fn apply(&self, meta: &mut ImageMeta) {
        match self {
            MetaEdit::StripAll => MetaParts::all().strip(meta),
            MetaEdit::Strip(p) => p.strip(meta),
            MetaEdit::KeepOnly(p) => p.complement().strip(meta),
            MetaEdit::SetText { key, value } => match meta.text.iter().position(|t| &t.key == key) {
                Some(i) => {
                    meta.text[i].value = value.clone();
                    let mut k = 0;
                    meta.text.retain(|t| {
                        k += 1;
                        k - 1 <= i || &t.key != key
                    });
                }
                None => meta.text.push(TextEntry::new(key.clone(), value.clone())),
            },
            MetaEdit::RemoveText(key) => meta.text.retain(|t| &t.key != key),
            MetaEdit::SetDensity(d) => meta.density = Some(*d),
            MetaEdit::SetIcc(p) => meta.icc = Some(p.clone()),
            MetaEdit::SetModified(t) => meta.modified = Some(*t),
        }
    }
}

/// The function a [`CustomStep`] runs.
pub type CustomFn = dyn Fn(Raster, ImageMeta) -> Result<(Raster, ImageMeta), ImagingError> + Send + Sync;

/// [`Step::ConvertProfile`]: the image's colours converted to another profile with
/// [`color::Transform`].
///
/// The source profile is `source` when given, else the image's own ([`Profile::from_meta`]), else `assume` (sRGB by
/// default). With `embed` (the default) the metadata then holds `to` as its ICC profile, and its gamma,
/// chromaticities and sRGB intent are cleared. An image whose own profile cannot be applied (malformed, or of a
/// kind brightkiln does not apply: lookup tables, CMYK, ...) fails the step, or is left as it is with
/// `keep_unsupported`.
///
/// ```
/// use brightkiln::imaging::batch::{Pipeline, ProfileConversion, Step};
/// use brightkiln::imaging::color::Profile;
/// use brightkiln::imaging::{ImageMeta, PixelFormat, Raster};
///
/// let p = Pipeline::new().then(Step::ConvertProfile(ProfileConversion::to(Profile::display_p3())));
/// let red = Raster::from_bytes(1, 1, PixelFormat::RGB8, &[255, 0, 0]).unwrap();
/// let out = p.apply(&red, &ImageMeta::default(), &Default::default()).unwrap(); // no profile: sRGB assumed
/// assert_eq!(out.raster.to_bytes(), vec![234, 51, 35]);
/// assert_eq!(out.meta.icc.unwrap().name, "Display P3");
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileConversion {
    /// The profile converted to.
    pub to: Profile,
    /// The source profile, in place of the image's own.
    pub source: Option<Profile>,
    /// The source profile of an image that has none.
    pub assume: Profile,
    /// Whether the metadata then carries `to`.
    pub embed: bool,
    /// Whether an image whose own profile cannot be applied is left as it is (else the step fails).
    pub keep_unsupported: bool,
}

impl ProfileConversion {
    /// To `to`, from the image's own profile (sRGB assumed), embedding `to`.
    pub fn to(to: Profile) -> ProfileConversion {
        ProfileConversion { to, source: None, assume: Profile::srgb(), embed: true, keep_unsupported: false }
    }

    /// Converts one image and its metadata.
    pub fn apply(&self, r: &Raster, meta: &mut ImageMeta, runner: &Runner) -> Result<Raster, ImagingError> {
        let src = match &self.source {
            Some(p) => p.clone(),
            None => match Profile::from_meta(meta) {
                Ok(p) => p.unwrap_or_else(|| self.assume.clone()),
                Err(e) if self.keep_unsupported && e.kind == crate::imaging::ErrorKind::Format => return Ok(r.clone()),
                Err(e) => return Err(e),
            },
        };
        let out = color::Transform::new(&src, &self.to)?.apply(r, runner)?;
        if self.embed {
            meta.icc = Some(self.to.to_meta());
            meta.gamma = None;
            meta.chromaticities = None;
            meta.srgb_intent = None;
        }
        Ok(out)
    }
}

/// [`Step::Custom`]: code of your own, given each image and its metadata. It has no text form.
///
/// A batch run may call it on several threads at once, for different images. A panic in it is caught and becomes
/// the step's error (`panicked: <message>`), except in builds made with `panic = "abort"`; the panic hook still
/// prints the message as usual.
///
/// ```
/// use brightkiln::imaging::batch::{CustomStep, Pipeline, Step};
/// use brightkiln::imaging::{PixelFormat, Raster};
/// let half = CustomStep::new("half", |r: Raster, m| Ok((r.crop(brightkiln::Rect { x: 0, y: 0, w: 1, h: 1 })?, m)));
/// let p = Pipeline::new().then(Step::Custom(half));
/// let out = p.apply(&Raster::new(2, 2, PixelFormat::GREY8).unwrap(), &Default::default(), &Default::default()).unwrap();
/// assert_eq!(out.raster.width(), 1);
/// assert_eq!(p.steps[0].name(), "half");
/// ```
#[derive(Clone)]
pub struct CustomStep {
    /// The step's name, for messages.
    pub name: String,
    /// The code.
    pub run: Arc<CustomFn>,
}

impl CustomStep {
    /// A step named `name` running `f`.
    pub fn new(
        name: impl Into<String>,
        f: impl Fn(Raster, ImageMeta) -> Result<(Raster, ImageMeta), ImagingError> + Send + Sync + 'static,
    ) -> CustomStep {
        CustomStep { name: name.into(), run: Arc::new(f) }
    }
}

/// Equal when the names are and both run the same function (the same `Arc`).
impl PartialEq for CustomStep {
    fn eq(&self, o: &CustomStep) -> bool {
        self.name == o.name && Arc::ptr_eq(&self.run, &o.run)
    }
}

impl fmt::Debug for CustomStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomStep").field("name", &self.name).finish_non_exhaustive()
    }
}

/// Filter options with the run's threads and cancel flag.
pub(crate) fn fo(b: &FilterOptions, o: &ApplyOptions) -> FilterOptions {
    FilterOptions { threads: o.threads, cancel: o.cancel.clone(), ..b.clone() }
}

/// Adjustment options with the run's threads and cancel flag.
pub(crate) fn ao(b: &AdjustOptions, o: &ApplyOptions) -> AdjustOptions {
    AdjustOptions { threads: o.threads, cancel: o.cancel.clone(), ..b.clone() }
}

macro_rules! with_base {
    ($v:expr, $o:expr, fo) => {{
        let mut v = $v.clone();
        v.base = $crate::imaging::batch::step::fo(&v.base, $o);
        v
    }};
    ($v:expr, $o:expr, ao) => {{
        let mut v = $v.clone();
        v.base = $crate::imaging::batch::step::ao(&v.base, $o);
        v
    }};
}
pub(crate) use with_base;

/// Runs one step on one image.
pub(crate) fn run(
    step: &Step,
    r: Raster,
    mut meta: ImageMeta,
    o: &ApplyOptions,
) -> Result<(Raster, ImageMeta), ImagingError> {
    let out = match step {
        Step::AutoOrient => return auto_orient(&r, &meta),
        Step::Orient(or) => r.orient(*or)?,
        Step::Rotate { degrees, transform } => {
            let t = Transform { base: fo(&transform.base, o), ..transform.clone() };
            resample::rotate(&r, *degrees, &t)?
        }
        Step::Crop(region) => r.crop(region.resolve(r.width(), r.height())?)?,
        Step::Pad { left, top, right, bottom, edge } => r.pad(*left, *top, *right, *bottom, *edge)?,
        Step::PadTo { width, height, anchor, edge } => pad_to(&r, *width, *height, *anchor, *edge)?,
        Step::Resize { size, only_shrink, options } => {
            let (w, h) = size.resolve(r.width(), r.height())?;
            if *only_shrink && (w > r.width() || h > r.height()) {
                r
            } else {
                let opts = resample::Resize { base: fo(&options.base, o), ..options.clone() };
                resample::resize(&r, w, h, &opts)?
            }
        }
        Step::GaussianBlur(v) => filter::gaussian_blur(&r, &with_base!(v, o, fo))?,
        Step::BoxBlur(v) => filter::box_blur(&r, &with_base!(v, o, fo))?,
        Step::Sharpen(v) => filter::sharpen(&r, &with_base!(v, o, fo))?,
        Step::UnsharpMask(v) => filter::unsharp_mask(&r, &with_base!(v, o, fo))?,
        Step::Convolve(v) => filter::convolve(&r, &with_base!(v, o, fo))?,
        Step::Median(v) => filter::median(&r, &with_base!(v, o, fo))?,
        Step::Morphology(v) => filter::morphology(&r, &with_base!(v, o, fo))?,
        Step::AddNoise(v) => filter::add_noise(&r, &with_base!(v, o, fo))?,
        Step::DetectEdges(v) => filter::detect_edges(&r, &with_base!(v, o, fo))?.magnitude,
        Step::BrightnessContrast(v) => adjust::brightness_contrast(&r, &with_base!(v, o, ao))?,
        Step::Exposure(v) => adjust::exposure(&r, &with_base!(v, o, ao))?,
        Step::Gamma(v) => adjust::gamma(&r, &with_base!(v, o, ao))?,
        Step::Levels(v) => adjust::levels(&r, &with_base!(v, o, ao))?,
        Step::Curves(v) => adjust::curves(&r, &with_base!(v, o, ao))?,
        Step::Invert(b) => adjust::invert(&r, &ao(b, o))?,
        Step::Posterize(v) => adjust::posterize(&r, &with_base!(v, o, ao))?,
        Step::Threshold(v) => adjust::threshold(&r, &with_base!(v, o, ao))?,
        Step::Hsl(v) => adjust::hsl(&r, &with_base!(v, o, ao))?,
        Step::Vibrance(v) => adjust::vibrance(&r, &with_base!(v, o, ao))?,
        Step::ColorBalance(v) => adjust::color_balance(&r, &with_base!(v, o, ao))?,
        Step::WhiteBalance(v) => adjust::white_balance(&r, &with_base!(v, o, ao))?,
        Step::Greyscale(v) => adjust::greyscale(&r, &with_base!(v, o, ao))?,
        Step::ChannelMixer(v) => adjust::channel_mixer(&r, &with_base!(v, o, ao))?,
        Step::AutoLevels(v) => adjust::auto_levels(&r, &with_base!(v, o, ao))?,
        Step::AutoContrast(v) => adjust::auto_contrast(&r, &with_base!(v, o, ao))?,
        Step::Equalize(v) => adjust::equalize(&r, &with_base!(v, o, ao))?,
        Step::SetAlpha { value, base } => adjust::set_alpha(&r, *value, &ao(base, o))?,
        Step::MultiplyAlpha { factor, base } => adjust::multiply_alpha(&r, *factor, &ao(base, o))?,
        Step::Overlay(ov) => {
            let (img, x, y) = ov.place(r.width(), r.height(), &fo(&FilterOptions::default(), o))?;
            let c = Composite { x, y, base: ao(&ov.composite.base, o), ..ov.composite.clone() };
            composite::composite(&r, &img, &c)?
        }
        Step::Convert { format, options } => {
            r.convert_on(*format, &ConvertOptions { threads: o.threads, ..options.clone() }, &o.runner())?
        }
        Step::Quantize(q) => r.to_indexed_on(&QuantizeOptions { threads: o.threads, ..q.clone() }, &o.runner())?,
        Step::Transform { matrix, transform } => {
            let t = Transform { base: fo(&transform.base, o), ..transform.clone() };
            resample::transform(&r, matrix, &t)?
        }
        Step::ResizeBy { sx, sy, options } => {
            let opts = resample::Resize { base: fo(&options.base, o), ..options.clone() };
            resample::resize_by(&r, *sx, *sy, &opts)?
        }
        Step::CropSubpixel { x, y, width, height, options } => {
            let opts = resample::Resize { base: fo(&options.base, o), ..options.clone() };
            resample::crop_subpixel(&r, *x, *y, *width, *height, &opts)?
        }
        Step::AlphaToGrey => adjust::alpha_to_grey(&r)?,
        Step::AlphaFromGrey { grey, base } => adjust::alpha_from_grey(&r, grey, &ao(base, o))?,
        Step::Meta(e) => {
            e.apply(&mut meta);
            r
        }
        Step::Project { matrix, transform } => {
            let t = Transform { base: fo(&transform.base, o), ..transform.clone() };
            resample::project(&r, matrix, &t)?
        }
        Step::ConvertProfile(pc) => pc.apply(&r, &mut meta, &o.runner())?,
        Step::Custom(c) => {
            // Code of the caller's own: a panic in it is the step's error, so a batch run never panics.
            return match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (c.run)(r, meta))) {
                Ok(r) => r,
                Err(p) => Err(ImagingError::invalid(format!("panicked: {}", super::sched::panic_message(p.as_ref())))),
            };
        }
    };
    Ok((out, meta))
}

/// [`Step::PadTo`].
fn pad_to(r: &Raster, width: u32, height: u32, anchor: Anchor, edge: Edge) -> Result<Raster, ImagingError> {
    if width == 0 || height == 0 {
        return Err(ImagingError::invalid("a target size is at least 1 x 1"));
    }
    if (r.width() == 0 || r.height() == 0) && !matches!(edge, Edge::Transparent | Edge::Constant(_)) {
        return Err(ImagingError::invalid("an empty image has no edge pixels to repeat"));
    }
    let (x, y) = anchor.place((width, height), (r.width(), r.height()));
    let src = resample::crop::for_edge(r, edge)?;
    copy_region(&src, (-(x as i64), -(y as i64)), (width, height), edge, &Runner::new(0))
}
