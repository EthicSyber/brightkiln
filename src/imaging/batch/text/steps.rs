//! The text form of every [`Step`] and the options it holds. Each options type has one field visitor used for
//! reading and writing alike, so the keys, defaults and checks cannot drift apart.

use super::io::{
    name, one, payload, put_one, same_by_value, text_names, text_struct, variant, Ctx, FileBytes, Obj, Picture, Text,
};
use crate::data::{Kind, Node, Value};
use crate::imaging::adjust::{
    AdjustOptions, AutoLevels, BrightnessContrast, ChannelMixer, ColorBalance, Curve, Curves, Equalize, EqualizeBy,
    Exposure, Gamma, Greyscale, Hsl, Level, Levels, Posterize, Threshold, Vibrance, WhiteBalance,
};
use crate::imaging::batch::{
    Anchor, MetaEdit, MetaParts, Overlay, OverlayScale, ProfileConversion, Region, Size, Step,
};
use crate::imaging::color::Profile;
use crate::imaging::composite::{BlendMode, Composite, Mask, MaskChannel, PorterDuff};
use crate::imaging::filter::{
    AddNoise, BlurMethod, BoxBlur, Channels, Convolve, EdgeDetect, EdgeOperator, FilterOptions, GaussianBlur, Kernel,
    Light, Median, MorphOp, Morphology, NoiseKind, Shape, Sharpen, UnsharpMask, MEDIAN_MAX_RADIUS,
    MORPHOLOGY_MAX_RADIUS,
};
use crate::imaging::resample::{self, Affine, Frame, Projective, Sampler, Transform};
use crate::imaging::{
    ColorSpace, ConvertOptions, Density, DensityUnit, Depth, DiffusionKernel, Dither, Edge, IccProfile, Mode,
    Orientation, PixelFormat, QuantizeOptions, Raster, Timestamp,
};
use crate::surface::Rect;

/// Every step name, in the order of [`Step`]'s variants.
pub(crate) const STEP_NAMES: &[&str] = &[
    "auto_orient",
    "orient",
    "rotate",
    "crop",
    "pad",
    "pad_to",
    "resize",
    "gaussian_blur",
    "box_blur",
    "sharpen",
    "unsharp_mask",
    "convolve",
    "median",
    "morphology",
    "add_noise",
    "detect_edges",
    "brightness_contrast",
    "exposure",
    "gamma",
    "levels",
    "curves",
    "invert",
    "posterize",
    "threshold",
    "hsl",
    "vibrance",
    "color_balance",
    "white_balance",
    "greyscale",
    "channel_mixer",
    "auto_levels",
    "auto_contrast",
    "equalize",
    "set_alpha",
    "multiply_alpha",
    "overlay",
    "convert",
    "quantize",
    "transform",
    "resize_by",
    "crop_subpixel",
    "alpha_to_grey",
    "alpha_from_grey",
    "meta",
    "project",
    "convert_profile",
];

// ---- names ----

text_names!(Light, "light", { Light::Auto => "auto", Light::Linear => "linear", Light::Stored => "stored" });
text_names!(Orientation, "orientation", {
    Orientation::Normal => "normal",
    Orientation::MirrorHorizontal => "mirror_horizontal",
    Orientation::Rotate180 => "rotate180",
    Orientation::MirrorVertical => "mirror_vertical",
    Orientation::Transpose => "transpose",
    Orientation::Rotate90 => "rotate90",
    Orientation::Transverse => "transverse",
    Orientation::Rotate270 => "rotate270",
});
text_names!(Anchor, "anchor", {
    Anchor::TopLeft => "top_left",
    Anchor::Top => "top",
    Anchor::TopRight => "top_right",
    Anchor::Left => "left",
    Anchor::Centre => "centre",
    Anchor::Right => "right",
    Anchor::BottomLeft => "bottom_left",
    Anchor::Bottom => "bottom",
    Anchor::BottomRight => "bottom_right",
});
text_names!(Sampler, "sampler", {
    Sampler::Nearest => "nearest",
    Sampler::Bilinear => "bilinear",
    Sampler::CatmullRom => "catmull_rom",
    Sampler::Mitchell => "mitchell",
    Sampler::Lanczos3 => "lanczos3",
    Sampler::Box => "box",
});
text_names!(BlurMethod, "blur method", {
    BlurMethod::Auto => "auto",
    BlurMethod::Exact => "exact",
    BlurMethod::Boxes => "boxes",
});
text_names!(MorphOp, "morphology operation", {
    MorphOp::Dilate => "dilate",
    MorphOp::Erode => "erode",
    MorphOp::Open => "open",
    MorphOp::Close => "close",
});
text_names!(EdgeOperator, "edge operator", {
    EdgeOperator::Sobel => "sobel",
    EdgeOperator::Scharr => "scharr",
    EdgeOperator::Laplacian => "laplacian",
});
text_names!(EqualizeBy, "equalize mode", { EqualizeBy::PerChannel => "per_channel", EqualizeBy::Luma => "luma" });
text_names!(DiffusionKernel, "diffusion kernel", {
    DiffusionKernel::FloydSteinberg => "floyd_steinberg",
    DiffusionKernel::JarvisJudiceNinke => "jarvis_judice_ninke",
    DiffusionKernel::Stucki => "stucki",
    DiffusionKernel::Burkes => "burkes",
    DiffusionKernel::Sierra => "sierra",
    DiffusionKernel::SierraLite => "sierra_lite",
    DiffusionKernel::Atkinson => "atkinson",
});
text_names!(PorterDuff, "operator", {
    PorterDuff::Clear => "clear",
    PorterDuff::Source => "source",
    PorterDuff::Destination => "destination",
    PorterDuff::Over => "over",
    PorterDuff::DestinationOver => "destination_over",
    PorterDuff::In => "in",
    PorterDuff::DestinationIn => "destination_in",
    PorterDuff::Out => "out",
    PorterDuff::DestinationOut => "destination_out",
    PorterDuff::Atop => "atop",
    PorterDuff::DestinationAtop => "destination_atop",
    PorterDuff::Xor => "xor",
    PorterDuff::Lighter => "lighter",
});
text_names!(BlendMode, "blend mode", {
    BlendMode::Normal => "normal",
    BlendMode::Multiply => "multiply",
    BlendMode::Screen => "screen",
    BlendMode::Overlay => "overlay",
    BlendMode::Darken => "darken",
    BlendMode::Lighten => "lighten",
    BlendMode::ColorDodge => "color_dodge",
    BlendMode::ColorBurn => "color_burn",
    BlendMode::HardLight => "hard_light",
    BlendMode::SoftLight => "soft_light",
    BlendMode::Difference => "difference",
    BlendMode::Exclusion => "exclusion",
    BlendMode::Add => "add",
    BlendMode::Subtract => "subtract",
    BlendMode::Divide => "divide",
    BlendMode::Hue => "hue",
    BlendMode::Saturation => "saturation",
    BlendMode::Color => "color",
    BlendMode::Luminosity => "luminosity",
});
text_names!(MaskChannel, "mask channel", {
    MaskChannel::Auto => "auto",
    MaskChannel::Grey => "grey",
    MaskChannel::Alpha => "alpha",
    MaskChannel::Luma => "luma",
});
text_names!(Mode, "mode", {
    Mode::Grey => "grey",
    Mode::GreyAlpha => "grey_alpha",
    Mode::Rgb => "rgb",
    Mode::Rgba => "rgba",
    Mode::Indexed => "indexed",
    Mode::Cmyk => "cmyk",
});
text_names!(Depth, "depth", { Depth::U8 => "u8", Depth::U16 => "u16", Depth::F32 => "f32" });
text_names!(ColorSpace, "colour space", { ColorSpace::Srgb => "srgb", ColorSpace::Linear => "linear" });
text_names!(DensityUnit, "density unit", {
    DensityUnit::Unknown => "unknown",
    DensityUnit::Meter => "meter",
    DensityUnit::Inch => "inch",
});

/// A name as a value.
pub(crate) fn s(v: &str) -> Value {
    Value::String(v.to_string())
}

/// A payload object visited by `f`: read from `n` (reading) or written (writing), with `key` on the path.
pub(crate) fn sub(
    c: &mut Ctx<'_>,
    key: &str,
    n: Option<Node<'_>>,
    f: impl FnOnce(&mut Obj<'_, '_, '_>),
) -> Option<Value> {
    if c.reading() && n.is_none() {
        return None;
    }
    c.key(key, |c| {
        let mut o = Obj::new(c, n)?;
        f(&mut o);
        o.finish()
    })
}

// ---- shared shapes ----

impl Text for Rect {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Rect> {
        let [x, y, w, h] = <[i32; 4]>::get(c, n)?;
        Some(Rect { x, y, w, h })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        [self.x, self.y, self.w, self.h].put(c)
    }
    fn same(&self, o: &Rect) -> bool {
        self == o
    }
}

impl Text for Edge {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Edge> {
        let (k, p) = variant(c, n, "edge", &["clamp", "wrap", "mirror", "reflect", "transparent"], &["constant"])?;
        Some(match k {
            "clamp" => Edge::Clamp,
            "wrap" => Edge::Wrap,
            "mirror" => Edge::Mirror,
            "reflect" => Edge::Reflect,
            "transparent" => Edge::Transparent,
            _ => Edge::Constant(payload(c, k, p)?),
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match self {
            Edge::Clamp => s("clamp"),
            Edge::Wrap => s("wrap"),
            Edge::Mirror => s("mirror"),
            Edge::Reflect => s("reflect"),
            Edge::Transparent => s("transparent"),
            Edge::Constant(v) => put_one(c, "constant", v)?,
        })
    }
    fn same(&self, o: &Edge) -> bool {
        same_by_value(self, o)
    }
}

fn ordered(o: &mut Obj<'_, '_, '_>, size: &mut u32, amount: &mut Option<f32>) {
    o.req("size", size);
    o.some("amount", amount);
    o.check("size", matches!(*size, 2 | 4 | 8 | 16), "an ordered dither's size is 2, 4, 8 or 16");
    o.check("amount", amount.is_none_or(|a| a >= 0.0), "a dither amount is finite and not negative");
}

fn diffusion(o: &mut Obj<'_, '_, '_>, kernel: &mut DiffusionKernel, serpentine: &mut bool) {
    o.req("kernel", kernel);
    o.req("serpentine", serpentine);
}

impl Text for Dither {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Dither> {
        let (k, p) = variant(c, n, "dither", &["none"], &["ordered", "diffusion"])?;
        Some(match k {
            "none" => Dither::None,
            "ordered" => {
                let (mut size, mut amount) = (0, None);
                sub(c, k, p, |o| ordered(o, &mut size, &mut amount))?;
                Dither::Ordered { size, amount }
            }
            _ => {
                let (mut kernel, mut serpentine) = (DiffusionKernel::FloydSteinberg, false);
                sub(c, k, p, |o| diffusion(o, &mut kernel, &mut serpentine))?;
                Dither::Diffusion { kernel, serpentine }
            }
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match *self {
            Dither::None => s("none"),
            Dither::Ordered { mut size, mut amount } => {
                one("ordered", sub(c, "ordered", None, |o| ordered(o, &mut size, &mut amount))?)
            }
            Dither::Diffusion { mut kernel, mut serpentine } => {
                one("diffusion", sub(c, "diffusion", None, |o| diffusion(o, &mut kernel, &mut serpentine))?)
            }
        })
    }
    fn same(&self, o: &Dither) -> bool {
        same_by_value(self, o)
    }
}

/// [`FilterOptions`] written inside the step: `edge`, `light`, `dither` (threads and the cancel flag are the
/// run's).
pub(crate) fn filter_base(o: &mut Obj<'_, '_, '_>, v: &mut FilterOptions, d: &FilterOptions) {
    o.opt("edge", &mut v.edge, &d.edge);
    o.opt("light", &mut v.light, &d.light);
    o.opt("dither", &mut v.dither, &d.dither);
}

/// [`AdjustOptions`] written inside the step: `light`, `dither`.
pub(crate) fn adjust_base(o: &mut Obj<'_, '_, '_>, v: &mut AdjustOptions) {
    let d = AdjustOptions::default();
    o.opt("light", &mut v.light, &d.light);
    o.opt("dither", &mut v.dither, &d.dither);
}

impl Text for Frame {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Frame> {
        let (k, p) = variant(c, n, "frame", &["fit", "same"], &["rect"])?;
        Some(match k {
            "fit" => Frame::Fit,
            "same" => Frame::Same,
            _ => {
                let r: Rect = payload(c, k, p)?;
                if r.w < 0 || r.h < 0 {
                    c.key(k, |c| c.fail(p.unwrap_or(n), "the output rectangle must not have a negative size"));
                    return None;
                }
                Frame::Rect(r)
            }
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match self {
            Frame::Fit => s("fit"),
            Frame::Same => s("same"),
            Frame::Rect(r) => {
                if r.w < 0 || r.h < 0 {
                    c.key("rect", |c| c.fail_plain("the output rectangle must not have a negative size"));
                    return None;
                }
                put_one(c, "rect", r)?
            }
        })
    }
    fn same(&self, o: &Frame) -> bool {
        self == o
    }
}

/// `size` of a [`Step::Resize`], written as one of its keys inside the step.
fn size(o: &mut Obj<'_, '_, '_>, v: &mut Size) {
    const KEYS: &[&str] = &["exact", "width", "height", "fit", "fill", "long_edge", "short_edge", "scale"];
    const ONE: &str = "a target size is at least 1 x 1";
    if o.reading() {
        let Some(k) = o.pick(KEYS, "size") else { return };
        let mut pair = [1u32, 1];
        let mut n = 1u32;
        let mut f = 1.0f64;
        match k {
            "exact" | "fit" | "fill" => {
                o.req(k, &mut pair);
                o.check(k, pair[0] >= 1 && pair[1] >= 1, ONE);
            }
            "scale" => {
                o.req(k, &mut f);
                o.check(k, f > 0.0, "a scale factor is finite and above 0");
            }
            _ => {
                o.req(k, &mut n);
                o.check(k, n >= 1, ONE);
            }
        }
        *v = match k {
            "exact" => Size::Exact(pair[0], pair[1]),
            "fit" => Size::Fit(pair[0], pair[1]),
            "fill" => Size::Fill(pair[0], pair[1]),
            "width" => Size::Width(n),
            "height" => Size::Height(n),
            "long_edge" => Size::LongEdge(n),
            "short_edge" => Size::ShortEdge(n),
            _ => Size::Scale(f),
        };
    } else {
        o.know(KEYS);
        let (k, pair, n, f) = match *v {
            Size::Exact(a, b) => ("exact", Some([a, b]), None, None),
            Size::Fit(a, b) => ("fit", Some([a, b]), None, None),
            Size::Fill(a, b) => ("fill", Some([a, b]), None, None),
            Size::Width(n) => ("width", None, Some(n), None),
            Size::Height(n) => ("height", None, Some(n), None),
            Size::LongEdge(n) => ("long_edge", None, Some(n), None),
            Size::ShortEdge(n) => ("short_edge", None, Some(n), None),
            Size::Scale(f) => ("scale", None, None, Some(f)),
        };
        if let Some(mut p) = pair {
            o.check(k, p[0] >= 1 && p[1] >= 1, ONE);
            o.req(k, &mut p);
        } else if let Some(mut n) = n {
            o.check(k, n >= 1, ONE);
            o.req(k, &mut n);
        } else if let Some(mut f) = f {
            o.check(k, f.is_finite() && f > 0.0, "a scale factor is finite and above 0");
            o.req(k, &mut f);
        }
    }
}

fn aspect(o: &mut Obj<'_, '_, '_>, w: &mut u32, h: &mut u32, anchor: &mut Anchor) {
    o.req("w", w);
    o.req("h", h);
    o.opt("anchor", anchor, &Anchor::default());
    o.check_all(*w >= 1 && *h >= 1, "an aspect's parts are at least 1");
}

/// The region of a [`Step::Crop`], written as one of its keys inside the step.
fn region(o: &mut Obj<'_, '_, '_>, v: &mut Region) {
    const KEYS: &[&str] = &["rect", "fraction", "aspect"];
    const EMPTY: &str = "the crop region holds no part of the image";
    if o.reading() {
        let Some(k) = o.pick(KEYS, "region") else { return };
        match k {
            "rect" => {
                let mut r = Rect { x: 0, y: 0, w: 1, h: 1 };
                o.req(k, &mut r);
                o.check(k, r.w > 0 && r.h > 0, EMPTY);
                *v = Region::Rect(r);
            }
            "fraction" => {
                let mut f = [0.0f64; 4];
                o.req(k, &mut f);
                *v = Region::Fraction(f);
            }
            _ => {
                let (mut w, mut h, mut anchor) = (1, 1, Anchor::default());
                let n = o.node_of(k);
                sub(o.c, k, n, |o| aspect(o, &mut w, &mut h, &mut anchor));
                *v = Region::Aspect { w, h, anchor };
            }
        }
    } else {
        o.know(KEYS);
        match *v {
            Region::Rect(mut r) => {
                o.check("rect", r.w > 0 && r.h > 0, EMPTY);
                o.req("rect", &mut r);
            }
            Region::Fraction(mut f) => o.req("fraction", &mut f),
            Region::Aspect { mut w, mut h, mut anchor } => {
                if let Some(x) = sub(o.c, "aspect", None, |o| aspect(o, &mut w, &mut h, &mut anchor)) {
                    o.put_value("aspect", x);
                }
            }
        }
    }
}

/// A [`resample::Resize`] written inside a step: `sampler`, `src`, `edge`, `light`, `dither`.
fn resize_options(o: &mut Obj<'_, '_, '_>, options: &mut resample::Resize, d: &resample::Resize) {
    o.opt("sampler", &mut options.sampler, &d.sampler);
    o.some("src", &mut options.src);
    let src_ok = options.src.is_none_or(|[x, y, w, h]| {
        let near = |v: f64| v.is_finite() && v.abs() <= (1u64 << 30) as f64;
        near(x) && near(y) && near(x + w) && near(y + h) && w > 0.0 && h > 0.0
    });
    o.check("src", src_ok, "the source window must be finite, near the image and of a positive size");
    filter_base(o, &mut options.base, &d.base);
}

/// The names of the moves an affine map can be written as, in a step's `"moves"`.
const MOVES: &[&str] = &["translate", "scale", "rotate", "rotate_about", "shear", "flip_h", "flip_v"];

/// One move of a `"moves"` list, as its map.
#[derive(Clone)]
struct Move(Affine);

impl Text for Move {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Move> {
        let (k, p) = variant(c, n, "move", &[], MOVES)?;
        Some(Move(match k {
            "translate" => {
                let [x, y]: [f64; 2] = payload(c, k, p)?;
                Affine::translate(x, y)
            }
            "scale" => {
                let [x, y]: [f64; 2] = payload(c, k, p)?;
                Affine::scale(x, y)
            }
            "rotate" => Affine::rotate(payload(c, k, p)?),
            "rotate_about" => {
                let [deg, x, y]: [f64; 3] = payload(c, k, p)?;
                Affine::rotate_about(deg, x, y)
            }
            "shear" => {
                let [x, y]: [f64; 2] = payload(c, k, p)?;
                Affine::shear(x, y)
            }
            "flip_h" => Affine::flip_h(payload(c, k, p)?),
            _ => Affine::flip_v(payload(c, k, p)?),
        }))
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        // maps are written as their matrix; a move is never written on its own
        c.fail_plain("a move is written as part of a matrix");
        None
    }
    fn same(&self, o: &Move) -> bool {
        self.0 == o.0
    }
}

/// The map of a [`Step::Transform`]: `"matrix"` (`[a, b, c, d, e, f]`: x' = a·x + b·y + c, y' = d·x + e·y + f)
/// or `"moves"` (maps applied in order, combined with [`Affine::then`]); always written as the matrix.
fn affine(o: &mut Obj<'_, '_, '_>, m: &mut Affine) {
    const FINITE: &str = "the transform must be finite";
    if o.reading() {
        let Some(k) = o.pick(&["matrix", "moves"], "map") else { return };
        if k == "matrix" {
            let mut v = [1.0f64, 0.0, 0.0, 0.0, 1.0, 0.0];
            o.req(k, &mut v);
            let [a, b, c, d, e, f] = v;
            *m = Affine { a, b, c, d, e, f };
        } else {
            let mut moves: Vec<Move> = Vec::new();
            o.req(k, &mut moves);
            *m = moves.iter().fold(Affine::IDENTITY, |acc, x| acc.then(&x.0));
        }
        o.check(k, m.is_finite(), FINITE);
    } else {
        o.know(&["matrix", "moves"]);
        o.check("matrix", m.is_finite(), FINITE);
        let mut v = [m.a, m.b, m.c, m.d, m.e, m.f];
        o.req("matrix", &mut v);
    }
}

/// A [`Step::Project`]'s quad: a rectangle and the four points its corners go to.
#[derive(Clone, Debug, Default, PartialEq)]
struct QuadT {
    rect: [f64; 4],
    to: [[f64; 2]; 4],
}

fn quad_fields(o: &mut Obj<'_, '_, '_>, q: &mut QuadT) {
    o.req("rect", &mut q.rect);
    o.req("to", &mut q.to);
}
text_struct!(QuadT, quad_fields);

/// The map of a [`Step::Project`]: `"matrix"` (`[a, b, c, d, e, f, g, h, i]`) or `"quad"` (`{"rect": [x, y, w, h],
/// "to": [[x, y] x 4]}`, [`Projective::quad`]); always written as the matrix.
pub(crate) fn projective(o: &mut Obj<'_, '_, '_>, m: &mut Projective) {
    const FINITE: &str = "the map must be finite";
    if o.reading() {
        let Some(k) = o.pick(&["matrix", "quad"], "map") else { return };
        if k == "matrix" {
            let mut v = [1.0f64, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
            o.req(k, &mut v);
            let [a, b, c, d, e, f, g, h, i] = v;
            *m = Projective { a, b, c, d, e, f, g, h, i };
            o.check(k, m.is_finite(), FINITE);
        } else {
            let mut q = QuadT::default();
            o.req(k, &mut q);
            match Projective::quad(q.rect, q.to) {
                Ok(p) => *m = p,
                Err(e) => o.check(k, false, &e.message),
            }
        }
    } else {
        o.know(&["matrix", "quad"]);
        o.check("matrix", m.is_finite(), FINITE);
        let mut v = [m.a, m.b, m.c, m.d, m.e, m.f, m.g, m.h, m.i];
        o.req("matrix", &mut v);
    }
}

// ---- filters ----

fn gaussian(o: &mut Obj<'_, '_, '_>, v: &mut GaussianBlur) {
    let d = GaussianBlur::default();
    o.opt("sigma_x", &mut v.sigma_x, &d.sigma_x);
    o.opt("sigma_y", &mut v.sigma_y, &d.sigma_y);
    o.check("sigma_x", v.sigma_x >= 0.0, "a blur's sigma is finite and not negative");
    o.check("sigma_y", v.sigma_y >= 0.0, "a blur's sigma is finite and not negative");
    o.opt("method", &mut v.method, &d.method);
    filter_base(o, &mut v.base, &d.base);
}

fn box_blur(o: &mut Obj<'_, '_, '_>, v: &mut BoxBlur) {
    let d = BoxBlur::default();
    o.opt("radius_x", &mut v.radius_x, &d.radius_x);
    o.opt("radius_y", &mut v.radius_y, &d.radius_y);
    filter_base(o, &mut v.base, &d.base);
}

fn sharpen(o: &mut Obj<'_, '_, '_>, v: &mut Sharpen) {
    let d = Sharpen::default();
    o.opt("amount", &mut v.amount, &d.amount);
    filter_base(o, &mut v.base, &d.base);
}

fn unsharp(o: &mut Obj<'_, '_, '_>, v: &mut UnsharpMask) {
    let d = UnsharpMask::default();
    o.opt("amount", &mut v.amount, &d.amount);
    o.opt("sigma", &mut v.sigma, &d.sigma);
    o.check("sigma", v.sigma >= 0.0, "a blur's sigma is finite and not negative");
    o.opt("threshold", &mut v.threshold, &d.threshold);
    filter_base(o, &mut v.base, &d.base);
}

fn kernel(o: &mut Obj<'_, '_, '_>, v: &mut Kernel) {
    let anchor_of = |w: u32, h: u32| [(w.max(1) - 1) / 2, (h.max(1) - 1) / 2];
    if o.reading() {
        o.know(&["width", "height", "weights", "row", "col", "anchor"]);
        let sep = o.node_of("row").is_some() || o.node_of("col").is_some();
        let made = if sep {
            let (mut row, mut col) = (Vec::<f32>::new(), Vec::<f32>::new());
            o.req("row", &mut row);
            o.req("col", &mut col);
            o.check_all(
                o.node_of("width").is_none() && o.node_of("height").is_none() && o.node_of("weights").is_none(),
                "a separable kernel has row and col, not width, height and weights",
            );
            if o.c.failed() {
                return;
            }
            Kernel::separable(row, col)
        } else {
            let (mut w, mut h, mut weights) = (1u32, 1u32, Vec::<f32>::new());
            o.req("width", &mut w);
            o.req("height", &mut h);
            o.req("weights", &mut weights);
            if o.c.failed() {
                return;
            }
            Kernel::new(w, h, weights)
        };
        let k = match made {
            Ok(k) => k,
            Err(e) => {
                o.check_all(false, &e.message);
                return;
            }
        };
        let mut a = anchor_of(k.width(), k.height());
        let def = a;
        o.opt("anchor", &mut a, &def);
        if o.c.failed() {
            return;
        }
        match k.with_anchor(a[0], a[1]) {
            Ok(k) => *v = k,
            Err(e) => o.check("anchor", false, &e.message),
        }
    } else {
        o.know(&["width", "height", "weights", "row", "col"]);
        match v.parts() {
            Some((row, col)) => {
                o.put("row", &row.to_vec());
                o.put("col", &col.to_vec());
            }
            None => {
                o.put("width", &v.width());
                o.put("height", &v.height());
                o.put("weights", &v.weights().to_vec());
            }
        }
        let (ax, ay) = v.anchor();
        let mut a = [ax, ay];
        o.opt("anchor", &mut a, &anchor_of(v.width(), v.height()));
    }
}
text_struct!(Kernel, kernel);

fn convolve(o: &mut Obj<'_, '_, '_>, v: &mut Convolve) {
    let d = Convolve::default();
    o.opt("kernel", &mut v.kernel, &d.kernel);
    o.opt("bias", &mut v.bias, &d.bias);
    filter_base(o, &mut v.base, &d.base);
}

impl Text for Shape {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Shape> {
        let (k, p) = variant(c, n, "shape", &["square", "disk"], &["custom"])?;
        Some(match k {
            "square" => Shape::Square,
            "disk" => Shape::Disk,
            _ => {
                let rows: Vec<String> = payload(c, k, p)?;
                let p = p?;
                let width = rows.first().map_or(0, |r| r.chars().count());
                let mut cells = Vec::new();
                for (i, r) in rows.iter().enumerate() {
                    if r.chars().count() != width || r.is_empty() {
                        c.key(k, |c| {
                            c.index(i, |c| {
                                c.fail(p.at(i).unwrap_or(p), "a custom shape's rows are the same length, at least 1")
                            })
                        });
                        return None;
                    }
                    for ch in r.chars() {
                        match ch {
                            '#' => cells.push(true),
                            '.' => cells.push(false),
                            _ => {
                                c.key(k, |c| {
                                    c.index(i, |c| {
                                        c.fail(
                                            p.at(i).unwrap_or(p),
                                            "a custom shape's rows hold only # (in) and . (out)",
                                        )
                                    })
                                });
                                return None;
                            }
                        }
                    }
                }
                if rows.is_empty() {
                    c.key(k, |c| c.fail(p, "a custom shape has at least one row"));
                    return None;
                }
                Shape::Custom { width: width as u32, height: rows.len() as u32, cells }
            }
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match self {
            Shape::Square => s("square"),
            Shape::Disk => s("disk"),
            Shape::Custom { width, height, cells } => {
                let w = *width as usize;
                if w == 0 || *height == 0 || cells.len() as u64 != *width as u64 * *height as u64 {
                    c.key("custom", |c| c.fail_plain("a custom shape has width x height cells"));
                    return None;
                }
                let rows: Vec<String> =
                    cells.chunks(w).map(|r| r.iter().map(|&b| if b { '#' } else { '.' }).collect()).collect();
                put_one(c, "custom", &rows)?
            }
        })
    }
    fn same(&self, o: &Shape) -> bool {
        self == o
    }
}

/// A window check shared with the filters.
fn window_check(o: &mut Obj<'_, '_, '_>, shape: &Shape, radius: u32, max: u32) {
    if o.c.failed() {
        return;
    }
    if let Err(e) = crate::imaging::filter::window_check(shape, radius, max) {
        let key = if matches!(shape, Shape::Custom { .. }) { "shape" } else { "radius" };
        o.check(key, false, &e.message);
    }
}

fn median(o: &mut Obj<'_, '_, '_>, v: &mut Median) {
    let d = Median::default();
    o.opt("radius", &mut v.radius, &d.radius);
    o.opt("shape", &mut v.shape, &d.shape);
    window_check(o, &v.shape, v.radius, MEDIAN_MAX_RADIUS);
    filter_base(o, &mut v.base, &d.base);
}

impl Text for Channels {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Channels> {
        let (k, p) = variant(c, n, "channels", &["all", "colour", "alpha"], &["mask"])?;
        Some(match k {
            "all" => Channels::All,
            "colour" => Channels::Colour,
            "alpha" => Channels::Alpha,
            _ => Channels::Mask(payload(c, k, p)?),
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match self {
            Channels::All => s("all"),
            Channels::Colour => s("colour"),
            Channels::Alpha => s("alpha"),
            Channels::Mask(m) => put_one(c, "mask", m)?,
        })
    }
    fn same(&self, o: &Channels) -> bool {
        self == o
    }
}

fn morphology(o: &mut Obj<'_, '_, '_>, v: &mut Morphology) {
    let d = Morphology::default();
    o.opt("op", &mut v.op, &d.op);
    o.opt("radius", &mut v.radius, &d.radius);
    o.opt("shape", &mut v.shape, &d.shape);
    window_check(o, &v.shape, v.radius, MORPHOLOGY_MAX_RADIUS);
    o.opt("channels", &mut v.channels, &d.channels);
    filter_base(o, &mut v.base, &d.base);
}

fn noise_amount(o: &mut Obj<'_, '_, '_>, key: &'static str, v: &mut f32, unit: bool) {
    o.req(key, v);
    let ok = if unit { (0.0..=1.0).contains(v) } else { *v >= 0.0 };
    o.check(key, ok, "noise amounts are finite and not negative (density 0..=1)");
}

impl Text for NoiseKind {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<NoiseKind> {
        let (k, p) = variant(c, n, "noise kind", &[], &["gaussian", "uniform", "salt_and_pepper"])?;
        let mut v = 0.0f32;
        Some(match k {
            "gaussian" => {
                sub(c, k, p, |o| noise_amount(o, "sigma", &mut v, false))?;
                NoiseKind::Gaussian { sigma: v }
            }
            "uniform" => {
                sub(c, k, p, |o| noise_amount(o, "amount", &mut v, false))?;
                NoiseKind::Uniform { amount: v }
            }
            _ => {
                sub(c, k, p, |o| noise_amount(o, "density", &mut v, true))?;
                NoiseKind::SaltAndPepper { density: v }
            }
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let (k, key, mut v, unit) = match *self {
            NoiseKind::Gaussian { sigma } => ("gaussian", "sigma", sigma, false),
            NoiseKind::Uniform { amount } => ("uniform", "amount", amount, false),
            NoiseKind::SaltAndPepper { density } => ("salt_and_pepper", "density", density, true),
        };
        Some(one(k, sub(c, k, None, |o| noise_amount(o, key, &mut v, unit))?))
    }
    fn same(&self, o: &NoiseKind) -> bool {
        same_by_value(self, o)
    }
}

fn add_noise(o: &mut Obj<'_, '_, '_>, v: &mut AddNoise) {
    let d = AddNoise::default();
    o.opt("kind", &mut v.kind, &d.kind);
    o.opt("seed", &mut v.seed, &d.seed);
    o.opt("monochrome", &mut v.monochrome, &d.monochrome);
    o.opt("alpha", &mut v.alpha, &d.alpha);
    filter_base(o, &mut v.base, &d.base);
}

pub(crate) fn detect_edges(o: &mut Obj<'_, '_, '_>, v: &mut EdgeDetect) {
    let d = EdgeDetect::default();
    o.opt("operator", &mut v.operator, &d.operator);
    o.opt("scale", &mut v.scale, &d.scale);
    o.opt("direction", &mut v.direction, &d.direction);
    o.check("direction", !(v.direction && v.operator == EdgeOperator::Laplacian), "the Laplacian has no direction");
    filter_base(o, &mut v.base, &d.base);
}

// ---- adjustments ----

fn brightness_contrast(o: &mut Obj<'_, '_, '_>, v: &mut BrightnessContrast) {
    let d = BrightnessContrast::default();
    o.opt("brightness", &mut v.brightness, &d.brightness);
    o.opt("contrast", &mut v.contrast, &d.contrast);
    o.opt("pivot", &mut v.pivot, &d.pivot);
    adjust_base(o, &mut v.base);
}

fn exposure(o: &mut Obj<'_, '_, '_>, v: &mut Exposure) {
    let d = Exposure::default();
    o.opt("stops", &mut v.stops, &d.stops);
    o.opt("offset", &mut v.offset, &d.offset);
    adjust_base(o, &mut v.base);
}

fn gamma(o: &mut Obj<'_, '_, '_>, v: &mut Gamma) {
    let d = Gamma::default();
    o.opt("gamma", &mut v.gamma, &d.gamma);
    o.check("gamma", v.gamma > 0.0, "gamma is finite and above 0");
    adjust_base(o, &mut v.base);
}

fn level(o: &mut Obj<'_, '_, '_>, v: &mut Level) {
    let d = Level::default();
    o.opt("in_black", &mut v.in_black, &d.in_black);
    o.opt("in_white", &mut v.in_white, &d.in_white);
    o.opt("gamma", &mut v.gamma, &d.gamma);
    o.opt("out_black", &mut v.out_black, &d.out_black);
    o.opt("out_white", &mut v.out_white, &d.out_white);
    o.check_all(v.valid(), "levels are finite, in_black differs from in_white and gamma is above 0");
}
text_struct!(Level, level);

fn levels(o: &mut Obj<'_, '_, '_>, v: &mut Levels) {
    let d = Levels::default();
    o.opt("master", &mut v.master, &d.master);
    o.opt("red", &mut v.red, &d.red);
    o.opt("green", &mut v.green, &d.green);
    o.opt("blue", &mut v.blue, &d.blue);
    o.opt("alpha", &mut v.alpha, &d.alpha);
    o.opt("clip", &mut v.clip, &d.clip);
    adjust_base(o, &mut v.base);
}

impl Text for Curve {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Curve> {
        let points: Vec<[f32; 2]> = Vec::get(c, n)?;
        let v = Curve { points };
        if !v.valid() {
            c.fail(n, "a curve has at least two finite points with x strictly increasing");
            return None;
        }
        Some(v)
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        if !self.valid() {
            c.fail_plain("a curve has at least two finite points with x strictly increasing");
            return None;
        }
        self.points.put(c)
    }
    fn same(&self, o: &Curve) -> bool {
        self.points.same(&o.points)
    }
}

fn curves(o: &mut Obj<'_, '_, '_>, v: &mut Curves) {
    let d = Curves::default();
    o.opt("master", &mut v.master, &d.master);
    o.opt("red", &mut v.red, &d.red);
    o.opt("green", &mut v.green, &d.green);
    o.opt("blue", &mut v.blue, &d.blue);
    o.opt("alpha", &mut v.alpha, &d.alpha);
    adjust_base(o, &mut v.base);
}

fn posterize(o: &mut Obj<'_, '_, '_>, v: &mut Posterize) {
    let d = Posterize::default();
    o.opt("levels", &mut v.levels, &d.levels);
    o.check("levels", (2..=65536).contains(&v.levels), "posterize levels are 2..=65536");
    adjust_base(o, &mut v.base);
}

fn threshold(o: &mut Obj<'_, '_, '_>, v: &mut Threshold) {
    let d = Threshold::default();
    o.opt("level", &mut v.level, &d.level);
    o.opt("per_channel", &mut v.per_channel, &d.per_channel);
    adjust_base(o, &mut v.base);
}

fn hsl(o: &mut Obj<'_, '_, '_>, v: &mut Hsl) {
    let d = Hsl::default();
    const MSG: &str = "hue is finite, saturation at least 0 and lightness -1..=1";
    o.opt("hue", &mut v.hue, &d.hue);
    o.opt("saturation", &mut v.saturation, &d.saturation);
    o.check("saturation", v.saturation >= 0.0, MSG);
    o.opt("lightness", &mut v.lightness, &d.lightness);
    o.check("lightness", (-1.0..=1.0).contains(&v.lightness), MSG);
    adjust_base(o, &mut v.base);
}

fn vibrance(o: &mut Obj<'_, '_, '_>, v: &mut Vibrance) {
    let d = Vibrance::default();
    o.opt("amount", &mut v.amount, &d.amount);
    o.check("amount", (-1.0..=1.0).contains(&v.amount), "vibrance is -1..=1");
    adjust_base(o, &mut v.base);
}

fn color_balance(o: &mut Obj<'_, '_, '_>, v: &mut ColorBalance) {
    let d = ColorBalance::default();
    const MSG: &str = "colour balance shifts are -1..=1";
    let ok = |a: &[f32; 3]| a.iter().all(|x| (-1.0..=1.0).contains(x));
    o.opt("shadows", &mut v.shadows, &d.shadows);
    o.check("shadows", ok(&v.shadows), MSG);
    o.opt("midtones", &mut v.midtones, &d.midtones);
    o.check("midtones", ok(&v.midtones), MSG);
    o.opt("highlights", &mut v.highlights, &d.highlights);
    o.check("highlights", ok(&v.highlights), MSG);
    o.opt("preserve_luminosity", &mut v.preserve_luminosity, &d.preserve_luminosity);
    adjust_base(o, &mut v.base);
}

fn white_balance(o: &mut Obj<'_, '_, '_>, v: &mut WhiteBalance) {
    let d = WhiteBalance::default();
    const MSG: &str = "white balance temperatures are 1667..=25000 K and tint -1..=1";
    let k = |t: f32| (1667.0..=25000.0).contains(&t);
    o.opt("temperature", &mut v.temperature, &d.temperature);
    o.check("temperature", k(v.temperature), MSG);
    o.opt("target", &mut v.target, &d.target);
    o.check("target", k(v.target), MSG);
    o.opt("tint", &mut v.tint, &d.tint);
    o.check("tint", (-1.0..=1.0).contains(&v.tint), MSG);
    o.some("gains", &mut v.gains);
    let gains_ok = v.gains.is_none_or(|g| g.iter().all(|&x| x >= 0.0));
    o.check("gains", gains_ok, "white balance gains are finite and not negative");
    adjust_base(o, &mut v.base);
}

fn greyscale(o: &mut Obj<'_, '_, '_>, v: &mut Greyscale) {
    let d = Greyscale::default();
    o.opt("weights", &mut v.weights, &d.weights);
    adjust_base(o, &mut v.base);
}

fn channel_mixer(o: &mut Obj<'_, '_, '_>, v: &mut ChannelMixer) {
    let d = ChannelMixer::default();
    o.opt("matrix", &mut v.matrix, &d.matrix);
    adjust_base(o, &mut v.base);
}

pub(crate) fn auto_levels(o: &mut Obj<'_, '_, '_>, v: &mut AutoLevels) {
    let d = AutoLevels::default();
    o.opt("clip", &mut v.clip, &d.clip);
    o.check("clip", (0.0..0.5).contains(&v.clip), "the clip share is 0..0.5");
    adjust_base(o, &mut v.base);
}

fn equalize(o: &mut Obj<'_, '_, '_>, v: &mut Equalize) {
    let d = Equalize::default();
    o.opt("by", &mut v.by, &d.by);
    adjust_base(o, &mut v.base);
}

// ---- overlay ----

impl Text for OverlayScale {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<OverlayScale> {
        let (k, p) = variant(c, n, "overlay scale", &["none"], &["width", "fixed"])?;
        Some(match k {
            "none" => OverlayScale::None,
            "width" => {
                let f: f64 = payload(c, k, p)?;
                if f <= 0.0 {
                    c.key(k, |c| c.fail(p.unwrap_or(n), "an overlay's width fraction is finite and above 0"));
                    return None;
                }
                OverlayScale::Width(f)
            }
            _ => {
                let [a, b]: [u32; 2] = payload(c, k, p)?;
                if a == 0 || b == 0 {
                    c.key(k, |c| c.fail(p.unwrap_or(n), "a target size is at least 1 x 1"));
                    return None;
                }
                OverlayScale::Fixed(a, b)
            }
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match *self {
            OverlayScale::None => s("none"),
            OverlayScale::Width(f) => {
                if !(f.is_finite() && f > 0.0) {
                    c.key("width", |c| c.fail_plain("an overlay's width fraction is finite and above 0"));
                    return None;
                }
                put_one(c, "width", &f)?
            }
            OverlayScale::Fixed(a, b) => {
                if a == 0 || b == 0 {
                    c.key("fixed", |c| c.fail_plain("a target size is at least 1 x 1"));
                    return None;
                }
                put_one(c, "fixed", &[a, b])?
            }
        })
    }
    fn same(&self, o: &OverlayScale) -> bool {
        same_by_value(self, o)
    }
}

fn mask(o: &mut Obj<'_, '_, '_>, v: &mut Mask) {
    let mut pic = Picture(v.raster.clone());
    o.req("image", &mut pic);
    v.raster = pic.0;
    o.some("offset", &mut v.offset);
    o.opt("channel", &mut v.channel, &MaskChannel::default());
    let ok = v.channel != MaskChannel::Alpha || v.raster.format().mode.has_alpha();
    o.check("channel", ok, "the mask has no alpha channel");
}

impl Text for Mask {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Mask> {
        let mut v = Mask::new(placeholder());
        let mut o = Obj::new(c, Some(n))?;
        mask(&mut o, &mut v);
        o.finish()?;
        Some(v)
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let mut v = self.clone();
        let mut o = Obj::new(c, None)?;
        mask(&mut o, &mut v);
        o.finish()
    }
    fn same(&self, o: &Mask) -> bool {
        self == o
    }
}

/// A 1 x 1 image standing in until a required image is read.
fn placeholder() -> Raster {
    Raster::new(1, 1, PixelFormat::RGBA8).unwrap_or_else(|_| unreachable_raster())
}

#[cold]
fn unreachable_raster() -> Raster {
    // Raster::new(1, 1, RGBA8) cannot fail; this keeps the code free of panics anyway
    Raster::new(0, 0, PixelFormat::GREY8).unwrap_or_else(|_| unreachable_raster())
}

/// [`Composite`] written inside the overlay step.
pub(crate) fn composite(o: &mut Obj<'_, '_, '_>, v: &mut Composite) {
    let d = Composite::default();
    o.opt("x", &mut v.x, &d.x);
    o.opt("y", &mut v.y, &d.y);
    o.opt("op", &mut v.op, &d.op);
    o.opt("blend", &mut v.blend, &d.blend);
    o.opt("opacity", &mut v.opacity, &d.opacity);
    o.check("opacity", (0.0..=1.0).contains(&v.opacity), "opacity is a number in 0..=1");
    o.some("mask", &mut v.mask);
    o.opt("luma_weights", &mut v.luma_weights, &d.luma_weights);
    o.check("luma_weights", v.luma_weights.iter().all(|w| *w >= 0.0), "luma weights are finite and not negative");
    adjust_base(o, &mut v.base);
}

fn overlay(o: &mut Obj<'_, '_, '_>, v: &mut Overlay) {
    let mut pic = Picture(v.image.clone());
    o.req("image", &mut pic);
    v.image = pic.0;
    o.opt("anchor", &mut v.anchor, &Anchor::default());
    o.opt("margin", &mut v.margin, &(0, 0));
    o.opt("scale", &mut v.scale, &OverlayScale::None);
    composite(o, &mut v.composite);
}

// ---- formats ----

impl Text for PixelFormat {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<PixelFormat> {
        let (mut mode, mut depth) = (Mode::Rgba, Depth::U8);
        let mut space = None;
        let mut o = Obj::new(c, Some(n))?;
        o.req("mode", &mut mode);
        o.req("depth", &mut depth);
        o.some("space", &mut space);
        o.finish()?;
        let f = PixelFormat::new(mode, depth);
        let f = space.map_or(f, |s| f.with_space(s));
        if let Err(e) = f.validate() {
            c.fail(n, e.message);
            return None;
        }
        Some(f)
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        if let Err(e) = self.validate() {
            c.fail_plain(e.message);
            return None;
        }
        let (mut mode, mut depth) = (self.mode, self.depth);
        let mut o = Obj::new(c, None)?;
        o.req("mode", &mut mode);
        o.req("depth", &mut depth);
        let mut space = self.space;
        o.opt("space", &mut space, &PixelFormat::new(mode, depth).space);
        o.finish()
    }
    fn same(&self, o: &PixelFormat) -> bool {
        self == o
    }
}

/// [`ConvertOptions`] written inside a convert step.
pub(super) fn convert_options(o: &mut Obj<'_, '_, '_>, v: &mut ConvertOptions) {
    let d = ConvertOptions::default();
    o.some("background", &mut v.background);
    o.opt("luma_weights", &mut v.luma_weights, &d.luma_weights);
    o.opt("luma_linear", &mut v.luma_linear, &d.luma_linear);
    o.some("palette", &mut v.palette);
    o.opt("dither", &mut v.dither, &d.dither);
}

/// [`QuantizeOptions`], with `def` the defaults of where it sits (the GIF encoder dithers by default).
pub(crate) fn quantize(o: &mut Obj<'_, '_, '_>, v: &mut QuantizeOptions, def: &QuantizeOptions) {
    o.opt("colors", &mut v.colors, &def.colors);
    o.check("colors", (1..=256).contains(&v.colors), "a palette holds 1 to 256 colours");
    o.opt("refine", &mut v.refine, &def.refine);
    o.opt("reserve", &mut v.reserve, &def.reserve);
    o.check("reserve", v.reserve.len() <= v.colors as usize, "more reserved colours than the palette holds");
    o.opt("dither", &mut v.dither, &def.dither);
}

pub(crate) fn quantize_step(o: &mut Obj<'_, '_, '_>, v: &mut QuantizeOptions) {
    quantize(o, v, &QuantizeOptions::default());
}
text_struct!(QuantizeOptions, quantize_step);

// ---- metadata ----

const GROUPS: &[&str] = &["icc", "exif", "text", "density", "modified", "colour", "raw", "other"];

fn groups(p: &MetaParts) -> [bool; 8] {
    [p.icc, p.exif, p.text, p.density, p.modified, p.colour, p.raw, p.other]
}

impl Text for MetaParts {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<MetaParts> {
        if n.kind() != Kind::Array {
            c.expected(n, &format!("an array of metadata groups ({})", super::io::list(GROUPS)));
            return None;
        }
        let mut on = [false; 8];
        for (i, x) in n.items().enumerate() {
            let g = c.index(i, |c| name(c, x, "metadata group", GROUPS))?;
            let k = GROUPS.iter().position(|&s| s == g).unwrap_or(0);
            if on[k] {
                c.index(i, |c| c.fail(x, format!("the group \"{g}\" is given twice")));
                return None;
            }
            on[k] = true;
        }
        let [icc, exif, text, density, modified, colour, raw, other] = on;
        Some(MetaParts { icc, exif, text, density, modified, colour, raw, other })
    }
    fn put(&self, _: &mut Ctx<'_>) -> Option<Value> {
        let v = groups(self).iter().zip(GROUPS).filter(|(on, _)| **on).map(|(_, g)| s(g)).collect();
        Some(Value::Array(v))
    }
    fn same(&self, o: &MetaParts) -> bool {
        self == o
    }
}

impl Text for Timestamp {
    /// `YYYY-MM-DDTHH:MM:SS`.
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Timestamp> {
        let t = String::get(c, n)?;
        match parse_time(&t) {
            Some(v) => Some(v),
            None => {
                c.fail(n, "expected a time as YYYY-MM-DDTHH:MM:SS (month 1-12, day 1-31, hour 0-23, minute 0-59, second 0-60)");
                None
            }
        }
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        let t = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        );
        if parse_time(&t) != Some(*self) {
            c.fail_plain("the time is not a valid YYYY-MM-DDTHH:MM:SS (year 0-9999)");
            return None;
        }
        Some(Value::String(t))
    }
    fn same(&self, o: &Timestamp) -> bool {
        self == o
    }
}

fn parse_time(t: &str) -> Option<Timestamp> {
    let b = t.as_bytes();
    if b.len() != 19 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |a: usize, z: usize| -> Option<u16> {
        let s = &t[a..z];
        if !s.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    };
    let v = Timestamp {
        year: num(0, 4)?,
        month: num(5, 7)? as u8,
        day: num(8, 10)? as u8,
        hour: num(11, 13)? as u8,
        minute: num(14, 16)? as u8,
        second: num(17, 19)? as u8,
    };
    let ok = (1..=12).contains(&v.month) && (1..=31).contains(&v.day) && v.hour < 24 && v.minute < 60 && v.second <= 60;
    ok.then_some(v)
}

fn set_text(o: &mut Obj<'_, '_, '_>, key: &mut String, value: &mut String) {
    o.req("key", key);
    o.req("value", value);
}

fn density(o: &mut Obj<'_, '_, '_>, v: &mut Density) {
    o.req("x", &mut v.x);
    o.req("y", &mut v.y);
    o.req("unit", &mut v.unit);
}

fn set_icc(o: &mut Obj<'_, '_, '_>, v: &mut IccProfile) {
    let mut f = FileBytes(std::mem::take(&mut v.data));
    o.req("file", &mut f);
    v.data = f.0;
    o.opt("name", &mut v.name, &String::new());
}

impl Text for MetaEdit {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<MetaEdit> {
        const DATAS: &[&str] =
            &["strip", "keep_only", "set_text", "remove_text", "set_density", "set_icc", "set_modified"];
        let (k, p) = variant(c, n, "metadata edit", &["strip_all"], DATAS)?;
        Some(match k {
            "strip_all" => MetaEdit::StripAll,
            "strip" => MetaEdit::Strip(payload(c, k, p)?),
            "keep_only" => MetaEdit::KeepOnly(payload(c, k, p)?),
            "set_text" => {
                let (mut key, mut value) = (String::new(), String::new());
                sub(c, k, p, |o| set_text(o, &mut key, &mut value))?;
                MetaEdit::SetText { key, value }
            }
            "remove_text" => MetaEdit::RemoveText(payload(c, k, p)?),
            "set_density" => {
                let mut d = Density { x: 1, y: 1, unit: DensityUnit::Unknown };
                sub(c, k, p, |o| density(o, &mut d))?;
                MetaEdit::SetDensity(d)
            }
            "set_icc" => {
                let mut v = IccProfile { name: String::new(), data: Vec::new() };
                sub(c, k, p, |o| set_icc(o, &mut v))?;
                MetaEdit::SetIcc(v)
            }
            _ => MetaEdit::SetModified(payload(c, k, p)?),
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        Some(match self {
            MetaEdit::StripAll => s("strip_all"),
            MetaEdit::Strip(p) => put_one(c, "strip", p)?,
            MetaEdit::KeepOnly(p) => put_one(c, "keep_only", p)?,
            MetaEdit::SetText { key, value } => {
                let (mut key, mut value) = (key.clone(), value.clone());
                one("set_text", sub(c, "set_text", None, |o| set_text(o, &mut key, &mut value))?)
            }
            MetaEdit::RemoveText(k) => put_one(c, "remove_text", k)?,
            MetaEdit::SetDensity(d) => {
                let mut d = *d;
                one("set_density", sub(c, "set_density", None, |o| density(o, &mut d))?)
            }
            MetaEdit::SetIcc(v) => {
                let mut v = v.clone();
                one("set_icc", sub(c, "set_icc", None, |o| set_icc(o, &mut v))?)
            }
            MetaEdit::SetModified(t) => put_one(c, "set_modified", t)?,
        })
    }
    fn same(&self, o: &MetaEdit) -> bool {
        self == o
    }
}

// ---- steps ----

/// A step of this name with its defaults (required values are placeholders until read).
fn blank(name: &str) -> Option<Step> {
    Some(match name {
        "auto_orient" => Step::AutoOrient,
        "orient" => Step::Orient(Orientation::Normal),
        "rotate" => Step::Rotate { degrees: 0.0, transform: Transform::default() },
        "crop" => Step::Crop(Region::Fraction([0.0, 0.0, 1.0, 1.0])),
        "pad" => Step::Pad { left: 0, top: 0, right: 0, bottom: 0, edge: Edge::default() },
        "pad_to" => Step::PadTo { width: 1, height: 1, anchor: Anchor::default(), edge: Edge::default() },
        "resize" => Step::Resize { size: Size::Scale(1.0), only_shrink: false, options: resample::Resize::default() },
        "gaussian_blur" => Step::GaussianBlur(GaussianBlur::default()),
        "box_blur" => Step::BoxBlur(BoxBlur::default()),
        "sharpen" => Step::Sharpen(Sharpen::default()),
        "unsharp_mask" => Step::UnsharpMask(UnsharpMask::default()),
        "convolve" => Step::Convolve(Convolve::default()),
        "median" => Step::Median(Median::default()),
        "morphology" => Step::Morphology(Morphology::default()),
        "add_noise" => Step::AddNoise(AddNoise::default()),
        "detect_edges" => Step::DetectEdges(EdgeDetect::default()),
        "brightness_contrast" => Step::BrightnessContrast(BrightnessContrast::default()),
        "exposure" => Step::Exposure(Exposure::default()),
        "gamma" => Step::Gamma(Gamma::default()),
        "levels" => Step::Levels(Levels::default()),
        "curves" => Step::Curves(Curves::default()),
        "invert" => Step::Invert(AdjustOptions::default()),
        "posterize" => Step::Posterize(Posterize::default()),
        "threshold" => Step::Threshold(Threshold::default()),
        "hsl" => Step::Hsl(Hsl::default()),
        "vibrance" => Step::Vibrance(Vibrance::default()),
        "color_balance" => Step::ColorBalance(ColorBalance::default()),
        "white_balance" => Step::WhiteBalance(WhiteBalance::default()),
        "greyscale" => Step::Greyscale(Greyscale::default()),
        "channel_mixer" => Step::ChannelMixer(ChannelMixer::default()),
        "auto_levels" => Step::AutoLevels(AutoLevels::default()),
        "auto_contrast" => Step::AutoContrast(AutoLevels::default()),
        "equalize" => Step::Equalize(Equalize::default()),
        "set_alpha" => Step::SetAlpha { value: 0.0, base: AdjustOptions::default() },
        "multiply_alpha" => Step::MultiplyAlpha { factor: 1.0, base: AdjustOptions::default() },
        "overlay" => Step::Overlay(Box::new(Overlay::new(placeholder(), Anchor::default()))),
        "convert" => Step::Convert { format: PixelFormat::RGBA8, options: ConvertOptions::default() },
        "quantize" => Step::Quantize(QuantizeOptions::default()),
        "transform" => Step::Transform { matrix: Affine::IDENTITY, transform: Transform::default() },
        "resize_by" => Step::ResizeBy { sx: 1.0, sy: 1.0, options: resample::Resize::default() },
        "crop_subpixel" => {
            Step::CropSubpixel { x: 0.0, y: 0.0, width: 1, height: 1, options: resample::Resize::default() }
        }
        "alpha_to_grey" => Step::AlphaToGrey,
        "alpha_from_grey" => Step::AlphaFromGrey { grey: placeholder(), base: AdjustOptions::default() },
        "project" => Step::Project { matrix: Projective::IDENTITY, transform: Transform::default() },
        "convert_profile" => Step::ConvertProfile(ProfileConversion::to(Profile::srgb())),
        _ => return None,
    })
}

/// A step's keys, read or written. `Meta` and `Custom` are handled by the caller.
fn step_fields(o: &mut Obj<'_, '_, '_>, st: &mut Step) {
    match st {
        Step::AutoOrient => {}
        Step::Orient(v) => o.req("orientation", v),
        Step::Rotate { degrees, transform } => {
            let d = Transform::default();
            o.req("degrees", degrees);
            o.opt("sampler", &mut transform.sampler, &d.sampler);
            o.opt("frame", &mut transform.frame, &d.frame);
            filter_base(o, &mut transform.base, &d.base);
        }
        Step::Crop(r) => region(o, r),
        Step::Pad { left, top, right, bottom, edge } => {
            o.opt("left", left, &0);
            o.opt("top", top, &0);
            o.opt("right", right, &0);
            o.opt("bottom", bottom, &0);
            o.opt("edge", edge, &Edge::default());
        }
        Step::PadTo { width, height, anchor, edge } => {
            o.req("width", width);
            o.req("height", height);
            o.check_all(*width >= 1 && *height >= 1, "a target size is at least 1 x 1");
            o.opt("anchor", anchor, &Anchor::default());
            o.opt("edge", edge, &Edge::default());
        }
        Step::Resize { size: sz, only_shrink, options } => {
            let d = resample::Resize::default();
            size(o, sz);
            o.opt("only_shrink", only_shrink, &false);
            resize_options(o, options, &d);
        }
        Step::GaussianBlur(v) => gaussian(o, v),
        Step::BoxBlur(v) => box_blur(o, v),
        Step::Sharpen(v) => sharpen(o, v),
        Step::UnsharpMask(v) => unsharp(o, v),
        Step::Convolve(v) => convolve(o, v),
        Step::Median(v) => median(o, v),
        Step::Morphology(v) => morphology(o, v),
        Step::AddNoise(v) => add_noise(o, v),
        Step::DetectEdges(v) => detect_edges(o, v),
        Step::BrightnessContrast(v) => brightness_contrast(o, v),
        Step::Exposure(v) => exposure(o, v),
        Step::Gamma(v) => gamma(o, v),
        Step::Levels(v) => levels(o, v),
        Step::Curves(v) => curves(o, v),
        Step::Invert(b) => adjust_base(o, b),
        Step::Posterize(v) => posterize(o, v),
        Step::Threshold(v) => threshold(o, v),
        Step::Hsl(v) => hsl(o, v),
        Step::Vibrance(v) => vibrance(o, v),
        Step::ColorBalance(v) => color_balance(o, v),
        Step::WhiteBalance(v) => white_balance(o, v),
        Step::Greyscale(v) => greyscale(o, v),
        Step::ChannelMixer(v) => channel_mixer(o, v),
        Step::AutoLevels(v) | Step::AutoContrast(v) => auto_levels(o, v),
        Step::Equalize(v) => equalize(o, v),
        Step::SetAlpha { value, base } => {
            o.req("value", value);
            adjust_base(o, base);
        }
        Step::MultiplyAlpha { factor, base } => {
            o.req("factor", factor);
            adjust_base(o, base);
        }
        Step::Overlay(v) => overlay(o, v),
        Step::Convert { format, options } => {
            o.req("format", format);
            convert_options(o, options);
        }
        Step::Quantize(v) => quantize_step(o, v),
        Step::Transform { matrix, transform } => {
            let d = Transform::default();
            affine(o, matrix);
            o.opt("sampler", &mut transform.sampler, &d.sampler);
            o.opt("frame", &mut transform.frame, &d.frame);
            filter_base(o, &mut transform.base, &d.base);
        }
        Step::Project { matrix, transform } => {
            let d = Transform::default();
            projective(o, matrix);
            o.opt("sampler", &mut transform.sampler, &d.sampler);
            o.opt("frame", &mut transform.frame, &d.frame);
            filter_base(o, &mut transform.base, &d.base);
        }
        Step::ResizeBy { sx, sy, options } => {
            const MSG: &str = "scale factors must be finite and positive";
            o.req("sx", sx);
            o.check("sx", *sx > 0.0, MSG);
            o.req("sy", sy);
            o.check("sy", *sy > 0.0, MSG);
            resize_options(o, options, &resample::Resize::default());
        }
        Step::CropSubpixel { x, y, width, height, options } => {
            let d = resample::Resize::default();
            o.req("x", x);
            o.req("y", y);
            o.req("width", width);
            o.req("height", height);
            let near = |v: f64| v.is_finite() && v.abs() <= (1u64 << 30) as f64;
            let (w, h) = (*width as f64, *height as f64);
            let ok = *width == 0 || *height == 0 || (near(*x) && near(*y) && near(*x + w) && near(*y + h));
            o.check_all(ok, "the source window must be finite and near the image");
            o.opt("sampler", &mut options.sampler, &d.sampler);
            filter_base(o, &mut options.base, &d.base);
        }
        Step::AlphaToGrey => {}
        Step::AlphaFromGrey { grey, base } => {
            let mut pic = Picture(grey.clone());
            o.req("grey", &mut pic);
            *grey = pic.0;
            adjust_base(o, base);
        }
        Step::ConvertProfile(v) => {
            o.req("to", &mut v.to);
            o.some("source", &mut v.source);
            o.opt("assume", &mut v.assume, &Profile::srgb());
            o.opt("embed", &mut v.embed, &true);
            o.opt("keep_unsupported", &mut v.keep_unsupported, &false);
        }
        Step::Meta(_) | Step::Custom(_) => {}
    }
}

/// A colour profile: a built-in one by name (`"srgb"`, `"linear_srgb"`, `"display_p3"`), an ICC file
/// (`{"file": "path"}`, read as `set_icc`'s file is) or the ICC bytes inline (`{"icc": base64}`). Written by name
/// when built in, as the file it was read from when the sources record one, else inline.
impl Text for Profile {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Profile> {
        let (k, p) = variant(c, n, "colour profile", &["srgb", "linear_srgb", "display_p3"], &["file", "icc"])?;
        Some(match k {
            "srgb" => Profile::srgb(),
            "linear_srgb" => Profile::linear_srgb(),
            "display_p3" => Profile::display_p3(),
            _ => {
                let bytes = if k == "file" {
                    let f: FileBytes = payload(c, k, p)?;
                    f.0
                } else {
                    let s: String = payload(c, k, p)?;
                    match crate::data::base64_decode(&s) {
                        Ok(b) => b,
                        Err(e) => {
                            c.fail(n, e.message);
                            return None;
                        }
                    }
                };
                match Profile::parse(&bytes) {
                    Ok(pr) => pr,
                    Err(e) => {
                        c.fail(n, e.message);
                        return None;
                    }
                }
            }
        })
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        for (name, b) in
            [("srgb", Profile::srgb()), ("linear_srgb", Profile::linear_srgb()), ("display_p3", Profile::display_p3())]
        {
            if b.icc() == self.icc() {
                return Some(s(name));
            }
        }
        let recorded = c.write_env().and_then(|w| w.sources).and_then(|s| s.bytes_path(self.icc())).is_some();
        if recorded {
            put_one(c, "file", &FileBytes(self.icc().to_vec()))
        } else {
            Some(one("icc", Value::String(crate::data::base64_encode(self.icc()))))
        }
    }
    fn same(&self, o: &Profile) -> bool {
        self.icc() == o.icc()
    }
}

impl Text for Step {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Step> {
        if n.kind() != Kind::Object || n.len() != 1 {
            let found =
                if n.kind() == Kind::Object { format!("an object with {} keys", n.len()) } else { String::new() };
            if found.is_empty() {
                c.expected(n, "a step: an object with one key, the step's name");
            } else {
                c.fail(n, format!("expected a step: an object with one key, the step's name, found {found}"));
            }
            return None;
        }
        let k = n.key_at(0).unwrap_or("");
        let p = n.at(0)?;
        if k == "meta" {
            return Some(Step::Meta(payload(c, k, Some(p))?));
        }
        let Some(mut st) = blank(k) else {
            c.fail(n, format!("unknown step \"{k}\""));
            return None;
        };
        sub(c, k, Some(p), |o| step_fields(o, &mut st))?;
        Some(st)
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match self {
            Step::Meta(e) => put_one(c, "meta", e),
            Step::Custom(cs) => {
                c.fail_plain(format!("custom step \"{}\" has no text form", cs.name));
                None
            }
            _ => {
                let mut st = self.clone();
                let name = step_name(self);
                Some(one(name, sub(c, name, None, |o| step_fields(o, &mut st))?))
            }
        }
    }
    fn same(&self, o: &Step) -> bool {
        self == o
    }
}

/// The name of a step that has a text form.
fn step_name(s: &Step) -> &'static str {
    STEP_NAMES.iter().copied().find(|n| *n == s.name()).unwrap_or("custom")
}
