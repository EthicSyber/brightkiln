//! The text of the editing tools' options (0.34): the magic wand and colour range settings, selection ops
//! and combines, read by session scripts and, on their own, by the C and Python calls (one JSON object each).

use super::io::{payload, put_one, same_by_value, text_names, variant, Ctx, Obj, Text};
use super::options::read_obj;
use crate::data::DataError;
use crate::data::{Node, Value};
use crate::imaging::batch::Anchor;
use crate::imaging::composite::BlendMode;
use crate::imaging::doc::{
    check_brush, Brush, ColorRange, Combine, Fill, Gradient, GradientKind, LayerId, LayerSource, Parts, Resampling,
    Sample, Shape, ShapeKind, Spread, StrokeTool, TextAlign, TextFrame, TextLayer, TextLayout, Wand,
};
use crate::imaging::path::{Cap, Join, LineStyle};
use crate::imaging::resample::{Affine, Sampler};
use crate::text::{Align, LayoutOptions, RichText, Style};

text_names!(Combine, "combine", {
    Combine::Replace => "replace",
    Combine::Add => "add",
    Combine::Subtract => "subtract",
    Combine::Intersect => "intersect",
});

text_names!(LayerSource, "layer source", {
    LayerSource::Alpha => "alpha",
    LayerSource::Mask => "mask",
});

/// A sample as its layer's id (`layer`, 0 or left out: the merged image).
pub(crate) fn sample_field(o: &mut Obj<'_, '_, '_>, s: &mut Sample) {
    let mut layer = match s {
        Sample::Layer(id) => id.get(),
        _ => 0,
    };
    o.opt("layer", &mut layer, &0);
    *s = if layer == 0 { Sample::Merged } else { Sample::Layer(LayerId::from_u64(layer)) };
}

/// The wand's settings besides its pixel.
pub(crate) fn wand_opts(o: &mut Obj<'_, '_, '_>, v: &mut Wand) {
    let d = Wand::default();
    o.opt("tolerance", &mut v.tolerance, &d.tolerance);
    o.opt("contiguous", &mut v.contiguous, &d.contiguous);
    o.opt("diagonal", &mut v.diagonal, &d.diagonal);
    sample_field(o, &mut v.sample);
    let t = v.tolerance;
    o.check("tolerance", t.is_finite() && (0.0..=255.0).contains(&t), "a tolerance is 0 to 255");
}

/// The wand with its pixel.
pub(crate) fn wand_fields(o: &mut Obj<'_, '_, '_>, v: &mut Wand) {
    o.req("x", &mut v.x);
    o.req("y", &mut v.y);
    wand_opts(o, v);
}

/// A colour range's settings.
pub(crate) fn range_fields(o: &mut Obj<'_, '_, '_>, v: &mut ColorRange) {
    let d = ColorRange::default();
    o.req("color", &mut v.color);
    o.opt("tolerance", &mut v.tolerance, &d.tolerance);
    o.opt("softness", &mut v.softness, &d.softness);
    sample_field(o, &mut v.sample);
    let ok = v.color.iter().all(|c| c.is_finite() && (0.0..=1.0).contains(c));
    o.check("color", ok, "a colour's samples are 0 to 1");
    for (k, t) in [("tolerance", v.tolerance), ("softness", v.softness)] {
        o.check(k, t.is_finite() && (0.0..=255.0).contains(&t), "0 to 255");
    }
}

super::io::text_struct!(Wand, wand_fields);
super::io::text_struct!(ColorRange, range_fields);

/// The wand's settings from option text (its pixel given apart).
pub(crate) fn wand_from_text(text: &str, x: i32, y: i32) -> Result<Wand, DataError> {
    read_obj(text, Wand { x, y, ..Wand::default() }, wand_opts)
}

/// A colour range from option text.
pub(crate) fn range_from_text(text: &str) -> Result<ColorRange, DataError> {
    read_obj(text, ColorRange::default(), range_fields)
}

// ------------------------------------------------------------------ painting (2c1)

/// A stroke's tool, by name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ToolK {
    #[default]
    Brush,
    Eraser,
    Clone,
}

text_names!(ToolK, "tool", {
    ToolK::Brush => "brush",
    ToolK::Eraser => "eraser",
    ToolK::Clone => "clone",
});

/// A brush's values (its tip apart: scripts write it beside them, C and Python give it as a raster).
pub(crate) fn brush_fields(o: &mut Obj<'_, '_, '_>, b: &mut Brush) {
    let d = Brush::default();
    o.opt("size", &mut b.size, &d.size);
    o.opt("hardness", &mut b.hardness, &d.hardness);
    o.opt("opacity", &mut b.opacity, &d.opacity);
    o.opt("flow", &mut b.flow, &d.flow);
    o.opt("spacing", &mut b.spacing, &d.spacing);
    o.opt("size_pressure", &mut b.size_pressure, &d.size_pressure);
    o.opt("opacity_pressure", &mut b.opacity_pressure, &d.opacity_pressure);
    if o.reading() {
        let e = check_brush(b).err().map(|e| e.message).unwrap_or_default();
        o.check_all(e.is_empty(), &e);
    }
}

super::io::text_struct!(Brush, brush_fields);

/// A stroke's settings besides its layer, points and tip.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct StrokeSet {
    pub(crate) mask: bool,
    pub(crate) tool: StrokeTool,
    pub(crate) brush: Brush,
}

fn color_ok(c: &[f32; 4]) -> bool {
    c.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v))
}

/// A stroke's settings: `mask`, `tool` (`brush`, `eraser`, `clone`), the brush's `color` and `blend`, the clone's
/// `layer` (0 or left out: the merged image), `dx`, `dy` and `blend`, and `brush` (an object of the brush's values).
pub(crate) fn stroke_fields(o: &mut Obj<'_, '_, '_>, v: &mut StrokeSet) {
    o.opt("mask", &mut v.mask, &false);
    let black = [0.0, 0.0, 0.0, 1.0];
    let (mut k, mut color, mut blend, mut sample, mut dx, mut dy) = match &v.tool {
        StrokeTool::Paint { color, blend } => (ToolK::Brush, *color, *blend, Sample::Merged, 0, 0),
        StrokeTool::Erase => (ToolK::Eraser, black, BlendMode::Normal, Sample::Merged, 0, 0),
        StrokeTool::Clone { source, dx, dy, blend } => (ToolK::Clone, black, *blend, *source, *dx, *dy),
    };
    o.opt("tool", &mut k, &ToolK::Brush);
    match k {
        ToolK::Brush => {
            o.opt("color", &mut color, &black);
            o.opt("blend", &mut blend, &BlendMode::Normal);
            o.check("color", color_ok(&color), "a colour's samples are 0 to 1");
        }
        ToolK::Eraser => {}
        ToolK::Clone => {
            sample_field(o, &mut sample);
            o.opt("dx", &mut dx, &0);
            o.opt("dy", &mut dy, &0);
            o.opt("blend", &mut blend, &BlendMode::Normal);
        }
    }
    o.opt("brush", &mut v.brush, &Brush::default());
    v.tool = match k {
        ToolK::Brush => StrokeTool::Paint { color, blend },
        ToolK::Eraser => StrokeTool::Erase,
        ToolK::Clone => StrokeTool::Clone { source: sample, dx, dy, blend },
    };
}

/// A stroke's settings from option text.
pub(crate) fn stroke_from_text(text: &str) -> Result<StrokeSet, DataError> {
    read_obj(text, StrokeSet::default(), stroke_fields)
}

/// A pick's settings: `radius` (default 0) and `layer` (0 or left out: the merged image).
pub(crate) fn pick_from_text(text: &str) -> Result<(u32, Sample), DataError> {
    fn fields(o: &mut Obj<'_, '_, '_>, v: &mut (u32, Sample)) {
        o.opt("radius", &mut v.0, &0);
        sample_field(o, &mut v.1);
        o.check("radius", v.0 <= 500, "a pick's radius is at most 500");
    }
    read_obj(text, (0, Sample::Merged), fields)
}

// ------------------------------------------------------------------ fills, gradients and shapes (2c2)

/// Where a fill matches colours, by name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SampleK {
    #[default]
    Target,
    Merged,
    Layer,
}

text_names!(SampleK, "sample", {
    SampleK::Target => "target",
    SampleK::Merged => "merged",
    SampleK::Layer => "layer",
});

text_names!(GradientKind, "gradient kind", {
    GradientKind::Linear => "linear",
    GradientKind::Radial => "radial",
});

text_names!(Spread, "spread", {
    Spread::Pad => "pad",
    Spread::Repeat => "repeat",
    Spread::Reflect => "reflect",
});

text_names!(Cap, "cap", {
    Cap::Butt => "butt",
    Cap::Round => "round",
    Cap::Square => "square",
});

/// A join, by name (its miter limit apart).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum JoinK {
    #[default]
    Miter,
    Round,
    Bevel,
}

text_names!(JoinK, "join", {
    JoinK::Miter => "miter",
    JoinK::Round => "round",
    JoinK::Bevel => "bevel",
});

/// A shape's kind, by name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ShapeK {
    #[default]
    Rect,
    Ellipse,
    Polygon,
    Line,
}

text_names!(ShapeK, "shape", {
    ShapeK::Rect => "rect",
    ShapeK::Ellipse => "ellipse",
    ShapeK::Polygon => "polygon",
    ShapeK::Line => "line",
});

const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

fn opacity_field(o: &mut Obj<'_, '_, '_>, v: &mut f32) {
    o.opt("opacity", v, &1.0);
    let ok = v.is_finite() && (0.0..=1.0).contains(v);
    o.check("opacity", ok, "an opacity is 0 to 1");
}

/// A fill's settings besides its layer and pixel: `mask`, `color`, `tolerance`, `contiguous`, `diagonal`, `sample`
/// (`target`, the default; `merged`; `layer`, with `layer` its id), `opacity` and `blend`.
pub(crate) fn fill_fields(o: &mut Obj<'_, '_, '_>, v: &mut Fill) {
    let d = Fill::new(LayerId::from_u64(1), 0, 0, BLACK);
    o.opt("mask", &mut v.mask, &false);
    o.opt("color", &mut v.color, &BLACK);
    o.check("color", color_ok(&v.color), "a colour's samples are 0 to 1");
    o.opt("tolerance", &mut v.tolerance, &d.tolerance);
    let t = v.tolerance;
    o.check("tolerance", t.is_finite() && (0.0..=255.0).contains(&t), "a tolerance is 0 to 255");
    o.opt("contiguous", &mut v.contiguous, &d.contiguous);
    o.opt("diagonal", &mut v.diagonal, &d.diagonal);
    let (mut k, mut layer) = match v.sample {
        None => (SampleK::Target, 0u64),
        Some(Sample::Layer(id)) => (SampleK::Layer, id.get()),
        Some(_) => (SampleK::Merged, 0),
    };
    o.opt("sample", &mut k, &SampleK::Target);
    if k == SampleK::Layer {
        o.req("layer", &mut layer);
        o.check("layer", layer != 0, "a layer id is at least 1");
    }
    v.sample = match k {
        SampleK::Target => None,
        SampleK::Merged => Some(Sample::Merged),
        SampleK::Layer => Some(Sample::Layer(LayerId::from_u64(layer))),
    };
    opacity_field(o, &mut v.opacity);
    o.opt("blend", &mut v.blend, &BlendMode::Normal);
}

/// A fill from option text (its layer and pixel given apart).
pub(crate) fn fill_from_text(text: &str, id: LayerId, x: i32, y: i32) -> Result<Fill, DataError> {
    read_obj(text, Fill::new(id, x, y, BLACK), fill_fields)
}

/// A gradient's settings besides its layer: `mask`, `kind` (`linear`, `radial`), `start`, `end` (`[x, y]`),
/// `stops` (`[[position, [r, g, b, a]], ...]`), `spread` (`pad`, `repeat`, `reflect`), `opacity` and `blend`.
pub(crate) fn gradient_fields(o: &mut Obj<'_, '_, '_>, v: &mut Gradient) {
    o.opt("mask", &mut v.mask, &false);
    o.opt("kind", &mut v.kind, &GradientKind::Linear);
    o.req("start", &mut v.start);
    o.req("end", &mut v.end);
    o.req("stops", &mut v.stops);
    let n = v.stops.len();
    o.check("stops", (1..=256).contains(&n), "a gradient has 1 to 256 stops");
    let mut last = 0.0f32;
    let mut ok = true;
    for (p, c) in &v.stops {
        ok &= p.is_finite() && (0.0..=1.0).contains(p) && *p >= last && color_ok(c);
        last = *p;
    }
    o.check("stops", ok, "a gradient's stops are positions 0 to 1, in order, with colours of samples 0 to 1");
    o.opt("spread", &mut v.spread, &Spread::Pad);
    opacity_field(o, &mut v.opacity);
    o.opt("blend", &mut v.blend, &BlendMode::Normal);
}

/// A gradient from option text (its layer given apart).
pub(crate) fn gradient_from_text(text: &str, id: LayerId) -> Result<Gradient, DataError> {
    read_obj(text, Gradient::new(id, GradientKind::Linear, [0.0; 2], [0.0; 2], Vec::new()), gradient_fields)
}

/// A shape's settings, with whether its points come from elsewhere (C's point array).
#[derive(Clone, Debug)]
pub(crate) struct ShapeSet {
    pub(crate) shape: Shape,
    pub(crate) points_given: bool,
}

/// A shape's settings besides its layer: `mask`, `shape` (`rect`, `ellipse` with `x`, `y`, `w`, `h`; `polygon`,
/// `line` with `points`, `[[x, y], ...]`), `fill`, `stroke` (colours; left out: none), `width` (default 1), `join`
/// (`miter`, the default; `round`; `bevel`), `miter_limit` (default 4), `cap` (`butt`, the default; `round`;
/// `square`), `antialias` (default true), `opacity` and `blend`.
pub(crate) fn shape_fields(o: &mut Obj<'_, '_, '_>, v: &mut ShapeSet) {
    let s = &mut v.shape;
    o.opt("mask", &mut s.mask, &false);
    let (mut k, mut r, mut pts) = match &s.kind {
        ShapeKind::Rect { x, y, w, h } => (ShapeK::Rect, [*x, *y, *w, *h], Vec::new()),
        ShapeKind::Ellipse { x, y, w, h } => (ShapeK::Ellipse, [*x, *y, *w, *h], Vec::new()),
        ShapeKind::Polygon(p) => (ShapeK::Polygon, [0.0; 4], p.clone()),
        ShapeKind::Line(p) => (ShapeK::Line, [0.0; 4], p.clone()),
    };
    o.req("shape", &mut k);
    match k {
        ShapeK::Rect | ShapeK::Ellipse => {
            o.req("x", &mut r[0]);
            o.req("y", &mut r[1]);
            o.req("w", &mut r[2]);
            o.req("h", &mut r[3]);
        }
        _ if v.points_given => {}
        _ => o.req("points", &mut pts),
    }
    s.kind = match k {
        ShapeK::Rect => ShapeKind::Rect { x: r[0], y: r[1], w: r[2], h: r[3] },
        ShapeK::Ellipse => ShapeKind::Ellipse { x: r[0], y: r[1], w: r[2], h: r[3] },
        ShapeK::Polygon => ShapeKind::Polygon(pts),
        ShapeK::Line => ShapeKind::Line(pts),
    };
    o.some("fill", &mut s.fill);
    o.some("stroke", &mut s.stroke);
    let ok = s.fill.iter().chain(s.stroke.iter()).all(color_ok);
    o.check_all(ok, "a colour's samples are 0 to 1");
    let d = LineStyle::default();
    let mut l = s.line;
    o.opt("width", &mut l.width, &d.width);
    let (mut jk, mut limit) = match l.join {
        Join::Round => (JoinK::Round, 4.0),
        Join::Bevel => (JoinK::Bevel, 4.0),
        Join::Miter(m) => (JoinK::Miter, m),
    };
    o.opt("join", &mut jk, &JoinK::Miter);
    if jk == JoinK::Miter {
        o.opt("miter_limit", &mut limit, &4.0);
    }
    l.join = match jk {
        JoinK::Miter => Join::Miter(limit),
        JoinK::Round => Join::Round,
        JoinK::Bevel => Join::Bevel,
    };
    o.opt("cap", &mut l.cap, &Cap::Butt);
    let e = l.check().err().map(|e| e.message).unwrap_or_default();
    o.check_all(e.is_empty(), &e);
    s.line = l;
    o.opt("antialias", &mut s.antialias, &true);
    opacity_field(o, &mut s.opacity);
    o.opt("blend", &mut s.blend, &BlendMode::Normal);
}

/// A shape from option text (its layer given apart; with `points`, those are a polygon's or a line's points).
pub(crate) fn shape_from_text(text: &str, id: LayerId, points: Option<Vec<[f32; 2]>>) -> Result<Shape, DataError> {
    let given = points.is_some();
    let kind = ShapeKind::Polygon(points.unwrap_or_default());
    let v = read_obj(text, ShapeSet { shape: Shape::new(id, kind), points_given: given }, shape_fields)?;
    Ok(v.shape)
}

// ------------------------------------------------------------------ geometry (2d1)

/// A canvas size's settings: where the old canvas goes, and whether pixels outside are dropped.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct CanvasSet {
    pub(crate) anchor: Anchor,
    pub(crate) delete: bool,
}

fn canvas_fields(o: &mut Obj<'_, '_, '_>, v: &mut CanvasSet) {
    o.opt("anchor", &mut v.anchor, &Anchor::Centre);
    o.opt("delete", &mut v.delete, &false);
}

/// A canvas size's settings from option text (`{"anchor": "top_left", "delete": true}`).
pub(crate) fn canvas_from_text(text: &str) -> Result<CanvasSet, DataError> {
    read_obj(text, CanvasSet::default(), canvas_fields)
}

fn resampling_fields(o: &mut Obj<'_, '_, '_>, v: &mut Resampling) {
    o.opt("sampler", &mut v.sampler, &Sampler::Lanczos3);
}

/// How a geometry operation resamples, from option text (`{"sampler": "bilinear"}`).
pub(crate) fn resampling_from_text(text: &str) -> Result<Resampling, DataError> {
    read_obj(text, Resampling::default(), resampling_fields)
}

text_names!(Parts, "parts", { Parts::Both => "both", Parts::Content => "content", Parts::Mask => "mask" });

/// A layer transform's settings: the sampler and the parts it changes.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct XformSet {
    pub(crate) how: Resampling,
    pub(crate) parts: Parts,
}

fn xform_fields(o: &mut Obj<'_, '_, '_>, v: &mut XformSet) {
    o.opt("sampler", &mut v.how.sampler, &Sampler::Lanczos3);
    o.opt("parts", &mut v.parts, &Parts::Both);
}

/// A layer transform's settings from option text (`{"sampler": "bilinear", "parts": "mask"}`; both optional).
pub(crate) fn xform_from_text(text: &str) -> Result<XformSet, DataError> {
    read_obj(text, XformSet::default(), xform_fields)
}

text_names!(TextAlign, "alignment", {
    TextAlign::Left => "left",
    TextAlign::Centre => "centre",
    TextAlign::Right => "right",
    TextAlign::Justify => "justify",
});

/// A style as CSS declaration text ([`Style::to_css`], [`Style::from_css`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Css(pub(crate) Style);

impl Text for Css {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<Css> {
        let Some(t) = n.as_str() else {
            c.expected(n, "a style as CSS declarations (\"font-weight: bold; color: #c00\")");
            return None;
        };
        match Style::from_css(t) {
            Ok(s) => Some(Css(s)),
            Err(e) => {
                c.fail(n, format!("the style: {}", e.message()));
                None
            }
        }
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        if !self.0.is_valid() {
            c.fail_plain("a style holds values out of range (see Style::from_css)");
            return None;
        }
        Some(Value::String(self.0.to_css()))
    }
    fn same(&self, o: &Css) -> bool {
        self.0.to_css() == o.0.to_css()
    }
}

/// A span of a text layer's text: its byte range and style.
#[derive(Clone, Debug, Default)]
struct SpanT {
    start: u64,
    end: u64,
    style: Css,
}

fn span_fields(o: &mut Obj<'_, '_, '_>, v: &mut SpanT) {
    o.req("start", &mut v.start);
    o.req("end", &mut v.end);
    o.req("style", &mut v.style);
}

super::io::text_struct!(SpanT, span_fields);

/// The area of area text.
#[derive(Clone, Copy, Debug, Default)]
struct AreaT {
    width: f64,
    height: Option<f64>,
}

fn area_fields(o: &mut Obj<'_, '_, '_>, v: &mut AreaT) {
    o.req("width", &mut v.width);
    o.some("height", &mut v.height);
}

super::io::text_struct!(AreaT, area_fields);

/// Point or area text: `"point"`, or `{"area": {"width": w, "height": h}}` (`height` optional).
impl Text for TextFrame {
    fn get(c: &mut Ctx<'_>, n: Node<'_>) -> Option<TextFrame> {
        match variant(c, n, "frame", &["point"], &["area"])? {
            ("point", _) => Some(TextFrame::Point),
            (k, v) => payload::<AreaT>(c, k, v).map(|a| TextFrame::Area { width: a.width, height: a.height }),
        }
    }
    fn put(&self, c: &mut Ctx<'_>) -> Option<Value> {
        match *self {
            TextFrame::Area { width, height } => put_one(c, "area", &AreaT { width, height }),
            _ => Some(Value::String("point".into())),
        }
    }
    fn same(&self, o: &TextFrame) -> bool {
        same_by_value(self, o)
    }
}

/// A text layer's settings besides its text and fonts: `style` (the root style as CSS declarations, default
/// `font-size: 32px`), `spans` (`[{"start", "end", "style"}]`, byte ranges of the text that nest), `frame`
/// (`"point"` or `{"area": {"width", "height"}}`), `align` (`left`, `centre`, `right`, `justify`), `placement`
/// (`[a, b, c, d, e, f]`: x' = a·x + b·y + c, y' = d·x + e·y + f) and `antialias`, each optional (the value held
/// stays).
pub(crate) fn text_settings_fields(o: &mut Obj<'_, '_, '_>, v: &mut TextLayer) {
    let d = TextLayer::new("");
    let mut root = Css(v.text.root().clone());
    o.opt("style", &mut root, &Css(d.text.root().clone()));
    let mut spans: Vec<SpanT> = v
        .text
        .spans()
        .iter()
        .map(|s| SpanT { start: s.range.start as u64, end: s.range.end as u64, style: Css(s.style.clone()) })
        .collect();
    o.opt("spans", &mut spans, &Vec::new());
    if o.reading() {
        let mut t = RichText::new(v.text.text(), root.0);
        let mut why = None;
        for s in &spans {
            let r = s.start.min(usize::MAX as u64) as usize..s.end.min(usize::MAX as u64) as usize;
            if let Err(e) = t.push_span(r, s.style.0.clone()) {
                why = Some(e.message().to_string());
                break;
            }
        }
        o.check("spans", why.is_none(), why.as_deref().unwrap_or(""));
        v.text = t;
    }
    o.opt("frame", &mut v.frame, &d.frame);
    o.opt("align", &mut v.align, &d.align);
    let p = v.placement;
    let mut m = [p.a, p.b, p.c, p.d, p.e, p.f];
    o.opt("placement", &mut m, &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    v.placement = Affine { a: m[0], b: m[1], c: m[2], d: m[3], e: m[4], f: m[5] };
    o.opt("antialias", &mut v.antialias, &d.antialias);
}

/// 0.34's settings, read only (never written): `size` (the root's font size in pixels), `color` (its colour) and
/// `line_spacing` (its line height as a factor of the main font's: `normal` for 1, else pixels), applied after
/// the other settings.
pub(crate) fn text_shorthand_fields(o: &mut Obj<'_, '_, '_>, v: &mut TextLayer) {
    let (mut size, mut color, mut spacing) = (None::<f64>, None::<[f32; 4]>, None::<f64>);
    o.some("size", &mut size);
    o.some("color", &mut color);
    o.some("line_spacing", &mut spacing);
    if o.reading() {
        if let Some(z) = size {
            o.check("size", z.is_finite() && (0.5..=4096.0).contains(&z), "a text layer's size is 0.5 to 4096 pixels");
            v.set_size(z as f32);
        }
        if let Some(c) = color {
            o.check("color", color_ok(&c), "a colour's samples are 0 to 1");
            v.set_color(c);
        }
        if let Some(l) = spacing {
            o.check(
                "line_spacing",
                l.is_finite() && (0.0..=16.0).contains(&l),
                "a text layer's line spacing is 0 to 16",
            );
            v.set_line_spacing(l);
        }
    }
}

/// A text layer's text and settings: `text`, the settings of [`text_settings_fields`] and 0.34's
/// ([`text_shorthand_fields`]), each optional. New text without `spans` keeps the spans where they still fit
/// ([`TextLayer::set_plain_text`]).
fn text_all_fields(o: &mut Obj<'_, '_, '_>, v: &mut TextLayer) {
    let mut s = v.text.text().to_string();
    o.opt("text", &mut s, &String::new());
    if o.reading() && s != v.text.text() {
        v.set_plain_text(&s);
    }
    text_settings_fields(o, v);
    text_shorthand_fields(o, v);
}

/// A text layer's text and settings from option text, starting from `v` (keys left out keep its values; the fonts
/// stay).
pub(crate) fn text_from_text(text: &str, v: TextLayer) -> Result<TextLayer, DataError> {
    read_obj(text, v, text_all_fields)
}

/// A text layer's text and settings as option text (those at their defaults left out).
pub(crate) fn text_to_text(v: &TextLayer) -> Result<String, DataError> {
    super::doc::write_obj(v, text_all_fields)
}

/// A text layout's line, as text.
#[derive(Clone, Debug, Default)]
struct LineT {
    start: u64,
    end: u64,
    top: f64,
    height: f64,
    baseline: f64,
    x: f64,
    width: f64,
    offsets: Vec<u64>,
    carets: Vec<f64>,
}

#[derive(Clone, Debug, Default)]
struct LayoutT {
    width: f64,
    height: f64,
    shown: u64,
    lines: Vec<LineT>,
}

fn line_fields(o: &mut Obj<'_, '_, '_>, v: &mut LineT) {
    o.req("start", &mut v.start);
    o.req("end", &mut v.end);
    o.req("top", &mut v.top);
    o.req("height", &mut v.height);
    o.req("baseline", &mut v.baseline);
    o.req("x", &mut v.x);
    o.req("width", &mut v.width);
    o.req("offsets", &mut v.offsets);
    o.req("carets", &mut v.carets);
}

fn layout_fields(o: &mut Obj<'_, '_, '_>, v: &mut LayoutT) {
    o.req("width", &mut v.width);
    o.req("height", &mut v.height);
    o.req("shown", &mut v.shown);
    o.req("lines", &mut v.lines);
}

super::io::text_struct!(LineT, line_fields);
super::io::text_struct!(LayoutT, layout_fields);

/// A text layout as text, in text space: `{"width", "height", "shown", "lines": [{"start", "end", "top",
/// "height", "baseline", "x", "width", "offsets", "carets"}]}` (each line's bytes without its line break, its box,
/// its first cluster's x and width, and a caret's x at each grapheme cluster boundary from its start to its end).
pub(crate) fn layout_to_text(l: &TextLayout) -> Result<String, DataError> {
    let (ox, oy) = l.offset;
    let carets = crate::imaging::doc::text_line_carets(l);
    let (w, h) = l.layout.size();
    let v = LayoutT {
        width: f64::from(w),
        height: f64::from(h),
        shown: l.shown as u64,
        lines: l
            .layout
            .lines()
            .iter()
            .zip(carets)
            .map(|(n, c)| LineT {
                start: c.start as u64,
                end: c.end as u64,
                top: oy + f64::from(n.top),
                height: f64::from(n.height),
                baseline: oy + f64::from(n.baseline),
                x: ox + f64::from(n.x),
                width: f64::from(n.width),
                offsets: c.offsets.into_iter().map(|o| o as u64).collect(),
                carets: c.xs,
            })
            .collect(),
    };
    super::doc::write_obj(&v, layout_fields)
}

/// A text engine layout's options (the C API's options text, 0.35 6b1): `width` (pixels lines wrap at, 0 to 1e9;
/// left out for no wrapping), `align` (CSS's `text-align` keywords: `start` or `left`, `end` or `right`, `center`,
/// `justify`) and `tab_size` (spaces, 0 to 1000), each optional, starting from `v` (keys left out keep its values).
fn layout_options_fields(o: &mut Obj<'_, '_, '_>, v: &mut LayoutOptions) {
    let mut width = v.width.map(f64::from);
    if o.reading() && o.node_of("width").is_none() {
        o.know(&["width"]); // left out: kept
    } else {
        o.some("width", &mut width);
    }
    let mut align = match v.align {
        Align::Start => "start",
        Align::End => "end",
        Align::Center => "center",
        Align::Justify => "justify",
    }
    .to_string();
    o.opt("align", &mut align, &"start".to_string());
    let mut tab = f64::from(v.tab_size);
    o.opt("tab_size", &mut tab, &8.0);
    if o.reading() {
        let a = match align.as_str() {
            "start" | "left" => Some(Align::Start),
            "end" | "right" => Some(Align::End),
            "center" => Some(Align::Center),
            "justify" => Some(Align::Justify),
            _ => None,
        };
        o.check(
            "width",
            width.is_none_or(|w| w.is_finite() && (0.0..=1e9).contains(&w)),
            "a layout's width is 0 to 1e9 pixels",
        );
        o.check("align", a.is_some(), "a layout's align is start, end, left, right, center or justify");
        o.check(
            "tab_size",
            tab.is_finite() && (0.0..=1000.0).contains(&tab),
            "a layout's tab_size is 0 to 1000 spaces",
        );
        v.width = width.map(|w| w as f32);
        v.align = a.unwrap_or_default();
        v.tab_size = tab as f32;
    }
}

/// Layout options from option text, starting from `v` (keys left out keep its values).
pub(crate) fn layout_options_from_text(text: &str, v: LayoutOptions) -> Result<LayoutOptions, DataError> {
    read_obj(text, v, layout_options_fields)
}
