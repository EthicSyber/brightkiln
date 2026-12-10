//! Tool options and presets, and their text form (`brightkiln tools 1`).

use super::Tool;
use crate::imaging::composite::BlendMode;
use crate::imaging::doc::{GradientKind, Spread, TextAlign};
use crate::imaging::ImagingError;

/// The shape the marquee draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum MarqueeShape {
    /// A rectangle.
    #[default]
    Rect,
    /// An ellipse.
    Ellipse,
}

/// The marquee's options.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct MarqueeOptions {
    /// Its shape (default a rectangle).
    pub shape: MarqueeShape,
    /// Whether an ellipse's edge is antialiased (default true; rectangles on whole pixels are sharp anyway).
    pub antialias: bool,
}

impl Default for MarqueeOptions {
    fn default() -> MarqueeOptions {
        MarqueeOptions { shape: MarqueeShape::Rect, antialias: true }
    }
}

/// The lasso's options.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct LassoOptions {
    /// Polygonal (a click per corner) instead of freehand (default false).
    pub polygon: bool,
    /// Whether the edge is antialiased (default true).
    pub antialias: bool,
}

impl Default for LassoOptions {
    fn default() -> LassoOptions {
        LassoOptions { polygon: false, antialias: true }
    }
}

/// The magic wand's options (see [`Wand`](crate::imaging::doc::Wand)).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct WandOptions {
    /// The tolerance, in 8-bit units (0 to 255; default 32).
    pub tolerance: f32,
    /// Only pixels connected to the one clicked (default true).
    pub contiguous: bool,
    /// Connected through corners too (default false).
    pub diagonal: bool,
    /// Sample the merged image (default true) rather than the current layer.
    pub merged: bool,
}

impl Default for WandOptions {
    fn default() -> WandOptions {
        WandOptions { tolerance: 32.0, contiguous: true, diagonal: false, merged: true }
    }
}

/// The move tool's options.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct MoveOptions {
    /// A press picks the topmost layer showing pixels under the pointer (default true).
    pub auto_select: bool,
    /// Picking takes the outermost group holding that layer instead (default false).
    pub groups: bool,
}

impl Default for MoveOptions {
    fn default() -> MoveOptions {
        MoveOptions { auto_select: true, groups: false }
    }
}

/// The zoom tool's options.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ZoomOptions {
    /// Dragging zooms continuously, right to zoom in (default true); else a drag zooms to the box drawn.
    pub scrubby: bool,
}

impl Default for ZoomOptions {
    fn default() -> ZoomOptions {
        ZoomOptions { scrubby: true }
    }
}

/// The crop tool's options.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct CropOptions {
    /// Drop what falls outside the crop (default true); else layers keep it, outside the canvas.
    pub delete: bool,
    /// A width to height ratio new boxes and their handles keep (default none: free; each side from 0.001 to
    /// 1000; text `"free"` or `"w:h"`, as `"16:9"`). Boxes stay on whole pixels, so the ratio is kept to within a
    /// pixel (0.34).
    pub ratio: Option<(f64, f64)>,
}

impl Default for CropOptions {
    fn default() -> CropOptions {
        CropOptions { delete: true, ratio: None }
    }
}

/// The brush's or the eraser's options (a round tip; see [`Brush`](crate::imaging::doc::Brush)).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct BrushOptions {
    /// The diameter in canvas pixels (default 20; 0.5 to 4096).
    pub size: f32,
    /// How hard the edge is (default 1; 0 to 1).
    pub hardness: f32,
    /// The most a stroke covers (default 1; 0 to 1).
    pub opacity: f32,
    /// How much each dab adds (default 1; 0 to 1).
    pub flow: f32,
    /// The distance between dabs as a fraction of the diameter (default 0.25; 0.01 to 10).
    pub spacing: f32,
    /// How much a pen's pressure changes the diameter (default 1; 0 to 1). A mouse presses fully.
    pub size_pressure: f32,
    /// How much a pen's pressure changes the opacity (default 0; 0 to 1).
    pub opacity_pressure: f32,
    /// The brush's blend mode (default normal; the eraser has none).
    pub blend: BlendMode,
    /// The stabiliser's string, in logical pixels of the view (default 10; 0 to 100: none).
    pub smoothing: f64,
    /// Curves between the stabilised points (default true); with no smoothing and no curves the stroke goes
    /// straight between the pointer's samples, with no lag.
    pub curves: bool,
}

impl Default for BrushOptions {
    fn default() -> BrushOptions {
        BrushOptions {
            size: 20.0,
            hardness: 1.0,
            opacity: 1.0,
            flow: 1.0,
            spacing: 0.25,
            size_pressure: 1.0,
            opacity_pressure: 0.0,
            blend: BlendMode::Normal,
            smoothing: 10.0,
            curves: true,
        }
    }
}

/// The eyedropper's options.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct EyedropperOptions {
    /// The square averaged: 1, 3 or 5 pixels a side (default 1).
    pub size: u32,
    /// Reads the merged image (default true) rather than the current layer's own pixels.
    pub merged: bool,
}

impl Default for EyedropperOptions {
    fn default() -> EyedropperOptions {
        EyedropperOptions { size: 1, merged: true }
    }
}

/// The paint bucket's options (see [`Fill`](crate::imaging::doc::Fill)).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct FillOptions {
    /// The tolerance in 8-bit units (default 32; 0 to 255).
    pub tolerance: f32,
    /// Only pixels connected to the one clicked (default true).
    pub contiguous: bool,
    /// Connected through corners too (default false).
    pub diagonal: bool,
    /// Matches colours in the merged image (default false) rather than in the layer.
    pub merged: bool,
    /// The opacity (default 1; 0 to 1).
    pub opacity: f32,
    /// The blend mode (default normal).
    pub blend: BlendMode,
}

impl Default for FillOptions {
    fn default() -> FillOptions {
        FillOptions {
            tolerance: 32.0,
            contiguous: true,
            diagonal: false,
            merged: false,
            opacity: 1.0,
            blend: BlendMode::Normal,
        }
    }
}

/// The colours a gradient goes through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum GradientStops {
    /// From the foreground colour to the background colour.
    #[default]
    ForeBack,
    /// From the foreground colour to the same colour transparent.
    ForeClear,
}

/// The gradient tool's options (see [`Gradient`](crate::imaging::doc::Gradient)).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GradientOptions {
    /// Linear (default) or radial.
    pub kind: GradientKind,
    /// What it does past its ends (default pad).
    pub spread: Spread,
    /// Its colours (default foreground to background).
    pub stops: GradientStops,
    /// The colours the other way round (default false).
    pub reverse: bool,
    /// The opacity (default 1; 0 to 1).
    pub opacity: f32,
    /// The blend mode (default normal).
    pub blend: BlendMode,
}

impl Default for GradientOptions {
    fn default() -> GradientOptions {
        GradientOptions {
            kind: GradientKind::Linear,
            spread: Spread::Pad,
            stops: GradientStops::ForeBack,
            reverse: false,
            opacity: 1.0,
            blend: BlendMode::Normal,
        }
    }
}

/// The text tool's options: how new text layers are set (and the foreground colour, their colour).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextOptions {
    /// The family: one of the document's text layers' font families, else (and when empty, the default) bk_sans.
    /// At most 256 bytes, without `#` or control characters.
    pub family: String,
    /// The size in pixels per em (default 32; 0.5 to 4096).
    pub size: f64,
    /// Bold (`font-weight: 700`; synthesized where the family has no bold face; default false).
    pub bold: bool,
    /// Italic (synthesized where the family has no italic face; default false).
    pub italic: bool,
    /// Underlined (default false).
    pub underline: bool,
    /// How lines align: about the point clicked, or in the box dragged (default left).
    pub align: TextAlign,
    /// The line height as a factor of the font's (default 1; 0 to 16).
    pub line_spacing: f64,
    /// Antialiased (default true).
    pub antialias: bool,
}

impl Default for TextOptions {
    fn default() -> TextOptions {
        TextOptions {
            family: String::new(),
            size: 32.0,
            bold: false,
            italic: false,
            underline: false,
            align: TextAlign::Left,
            line_spacing: 1.0,
            antialias: true,
        }
    }
}

/// How a pen's pressure is read: a monotone curve through 2 to 8 points (Fritsch-Carlson's tangents), from the
/// pressure given (x) to the pressure used (y). The points' x go strictly up from 0 to 1 and their y (0 to 1) never
/// go down. The default is the identity: (0, 0) and (1, 1).
#[derive(Clone, Debug, PartialEq)]
pub struct PressureCurve {
    points: Vec<(f32, f32)>,
}

impl Default for PressureCurve {
    fn default() -> PressureCurve {
        PressureCurve { points: vec![(0.0, 0.0), (1.0, 1.0)] }
    }
}

impl PressureCurve {
    /// A curve through these points (checked as the type says).
    pub fn new(points: &[(f32, f32)]) -> Result<PressureCurve, ImagingError> {
        let ok = (2..=8).contains(&points.len())
            && points.first().is_some_and(|p| p.0 == 0.0)
            && points.last().is_some_and(|p| p.0 == 1.0)
            && points.iter().all(|p| p.0.is_finite() && p.1.is_finite() && (0.0..=1.0).contains(&p.1))
            && points.windows(2).all(|w| w[1].0 > w[0].0 && w[1].1 >= w[0].1);
        if !ok {
            return Err(ImagingError::invalid(
                "a pressure curve has 2 to 8 points, x strictly up from 0 to 1, y from 0 to 1 never going down",
            ));
        }
        Ok(PressureCurve { points: points.to_vec() })
    }

    /// Its points.
    pub fn points(&self) -> &[(f32, f32)] {
        &self.points
    }

    /// The pressure used for a pressure given (clamped to 0 to 1).
    pub fn apply(&self, pressure: f32) -> f32 {
        super::smooth::monotone(&self.points, pressure)
    }
}

/// A pen's options.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct PenOptions {
    /// The pressure curve (default the identity).
    pub pressure: PressureCurve,
}

/// Options every tool shares. Distances are in logical pixels, times in the seconds of the events' clock.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GeneralOptions {
    /// Canvas pixels an arrow key moves (default 1; 1 to 1000).
    pub nudge: u32,
    /// With Shift (default 10; 1 to 1000).
    pub big_nudge: u32,
    /// Two presses this close in time make a double click (default 0.5; 0 to 10).
    pub double_click_time: f64,
    /// ... and this close in place (default 4; 0 to 100).
    pub double_click_distance: f64,
    /// A press becomes a drag once the pointer is this far from it (default 3; 0 to 100).
    pub drag_threshold: f64,
    /// A handle or a first point is hit within this distance of its centre (default 6; 1 to 100).
    pub handle_hit: f64,
    /// A guide is hit within this distance (default 4; 1 to 100).
    pub guide_hit: f64,
    /// A wheel's line (default 40; 1 to 1000).
    pub wheel_line: f64,
    /// The angles Shift snaps turns to, in degrees (default 15; 1 to 90).
    pub snap_angle: f64,
    /// Two number keys this close in time set an exact opacity (default 0.6; 0 to 10).
    pub digit_time: f64,
    /// Points, edges and guides dragged snap to the lines below (default false: an app turns it on, as the editor
    /// app does; 0.34).
    pub snap: bool,
    /// ... to the document's guides (default true).
    pub snap_to_guides: bool,
    /// ... to the canvas's edges and centre (default true).
    pub snap_to_canvas: bool,
    /// ... when within this distance (default 6; 1 to 100).
    pub snap_distance: f64,
}

impl Default for GeneralOptions {
    fn default() -> GeneralOptions {
        GeneralOptions {
            nudge: 1,
            big_nudge: 10,
            double_click_time: 0.5,
            double_click_distance: 4.0,
            drag_threshold: 3.0,
            handle_hit: 6.0,
            guide_hit: 4.0,
            wheel_line: 40.0,
            snap_angle: 15.0,
            digit_time: 0.6,
            snap: false,
            snap_to_guides: true,
            snap_to_canvas: true,
            snap_distance: 6.0,
        }
    }
}

/// Every tool's options ([`Tools::options`](super::Tools::options)).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ToolOptions {
    /// The marquee's.
    pub marquee: MarqueeOptions,
    /// The lasso's.
    pub lasso: LassoOptions,
    /// The magic wand's.
    pub wand: WandOptions,
    /// The move tool's.
    pub moving: MoveOptions,
    /// The zoom tool's.
    pub zoom: ZoomOptions,
    /// The crop tool's.
    pub crop: CropOptions,
    /// The brush's.
    pub brush: BrushOptions,
    /// The eraser's (its `blend` is not used).
    pub eraser: BrushOptions,
    /// The eyedropper's.
    pub eyedropper: EyedropperOptions,
    /// The paint bucket's.
    pub fill: FillOptions,
    /// The gradient tool's.
    pub gradient: GradientOptions,
    /// The text tool's.
    pub text: TextOptions,
    /// A pen's.
    pub pen: PenOptions,
    /// Every tool's.
    pub general: GeneralOptions,
}

/// A named set of one tool's options ([`Tools::apply_preset`](super::Tools::apply_preset)).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Preset {
    /// Its name: 1 to 64 ASCII letters, digits, `_` or `-`, unique among the presets.
    pub name: String,
    /// The tool it is for (one with options: every tool but pan and rotate view).
    pub tool: Tool,
    /// The options; only the tool's own are used.
    pub options: ToolOptions,
}

impl Preset {
    /// A preset of `tool`'s options as `options` holds them.
    pub fn new(name: &str, tool: Tool, options: &ToolOptions) -> Preset {
        Preset { name: name.to_string(), tool, options: options.clone() }
    }
}

/// Options and presets together, as kept with an app's layout ([`ToolSettings::to_text`]).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ToolSettings {
    /// The options.
    pub options: ToolOptions,
    /// The presets, in order.
    pub presets: Vec<Preset>,
}

const HEADER: &str = "brightkiln tools 1";

/// The group of keys a tool's options are written under.
pub(super) fn group(tool: Tool) -> Option<&'static str> {
    match tool {
        Tool::Move => Some("move"),
        Tool::Marquee => Some("marquee"),
        Tool::Lasso => Some("lasso"),
        Tool::Wand => Some("wand"),
        Tool::Zoom => Some("zoom"),
        Tool::Crop => Some("crop"),
        Tool::Brush => Some("brush"),
        Tool::Eraser => Some("eraser"),
        Tool::Eyedropper => Some("eyedropper"),
        Tool::Fill => Some("fill"),
        Tool::Gradient => Some("gradient"),
        Tool::Text => Some("text"),
        _ => None,
    }
}

fn tool_of(group: &str) -> Option<Tool> {
    Tool::ALL.into_iter().find(|&t| self::group(t) == Some(group))
}

/// Blend modes by name, as the session text writes them.
const BLENDS: [(BlendMode, &str); 19] = [
    (BlendMode::Normal, "normal"),
    (BlendMode::Multiply, "multiply"),
    (BlendMode::Screen, "screen"),
    (BlendMode::Overlay, "overlay"),
    (BlendMode::Darken, "darken"),
    (BlendMode::Lighten, "lighten"),
    (BlendMode::ColorDodge, "color_dodge"),
    (BlendMode::ColorBurn, "color_burn"),
    (BlendMode::HardLight, "hard_light"),
    (BlendMode::SoftLight, "soft_light"),
    (BlendMode::Difference, "difference"),
    (BlendMode::Exclusion, "exclusion"),
    (BlendMode::Add, "add"),
    (BlendMode::Subtract, "subtract"),
    (BlendMode::Divide, "divide"),
    (BlendMode::Hue, "hue"),
    (BlendMode::Saturation, "saturation"),
    (BlendMode::Color, "color"),
    (BlendMode::Luminosity, "luminosity"),
];

fn blend_name(b: BlendMode) -> String {
    BLENDS.iter().find(|e| e.0 == b).map_or("normal", |e| e.1).to_string()
}

fn blend(v: &str) -> Result<BlendMode, String> {
    BLENDS.iter().find(|e| e.1 == v).map(|e| e.0).ok_or_else(|| format!("'{v}' is not a blend mode"))
}

/// Names of a few enums in the text.
fn pick<T: Copy + PartialEq>(table: &[(T, &'static str)], v: &str, what: &str) -> Result<T, String> {
    table.iter().find(|e| e.1 == v).map(|e| e.0).ok_or_else(|| {
        let names: Vec<&str> = table.iter().map(|e| e.1).collect();
        format!("'{v}' is not {what} ({})", names.join(", "))
    })
}

fn name_of<T: Copy + PartialEq>(table: &[(T, &'static str)], v: T) -> String {
    table.iter().find(|e| e.0 == v).map_or("", |e| e.1).to_string()
}

const KINDS: [(GradientKind, &str); 2] = [(GradientKind::Linear, "linear"), (GradientKind::Radial, "radial")];
const SPREADS: [(Spread, &str); 3] = [(Spread::Pad, "pad"), (Spread::Repeat, "repeat"), (Spread::Reflect, "reflect")];
const STOPS: [(GradientStops, &str); 2] = [(GradientStops::ForeBack, "fg_bg"), (GradientStops::ForeClear, "fg_clear")];
const ALIGNS: [(TextAlign, &str); 4] = [
    (TextAlign::Left, "left"),
    (TextAlign::Centre, "centre"),
    (TextAlign::Right, "right"),
    (TextAlign::Justify, "justify"),
];

fn curve_text(c: &PressureCurve) -> String {
    let v: Vec<String> = c.points.iter().map(|p| format!("{} {}", p.0, p.1)).collect();
    v.join(", ")
}

fn curve(v: &str) -> Result<PressureCurve, String> {
    let mut pts = Vec::new();
    for part in v.split(',') {
        let xy: Vec<&str> = part.split_whitespace().collect();
        let [x, y] = xy.as_slice() else { return Err(format!("'{}' is not a point 'x y'", part.trim())) };
        let n = |s: &str| s.parse::<f32>().map_err(|_| format!("'{s}' is not a number"));
        pts.push((n(x)?, n(y)?));
        if pts.len() > 8 {
            break;
        }
    }
    PressureCurve::new(&pts).map_err(|e| e.to_string())
}

fn brush_keys(o: &BrushOptions, eraser: bool) -> Vec<(&'static str, String)> {
    let b = |v: bool| if v { "true".to_string() } else { "false".to_string() };
    let mut v = vec![
        ("size", num(o.size as f64)),
        ("hardness", num(o.hardness as f64)),
        ("opacity", num(o.opacity as f64)),
        ("flow", num(o.flow as f64)),
        ("spacing", num(o.spacing as f64)),
        ("size_pressure", num(o.size_pressure as f64)),
        ("opacity_pressure", num(o.opacity_pressure as f64)),
    ];
    if !eraser {
        v.push(("blend", blend_name(o.blend)));
    }
    v.push(("smoothing", num(o.smoothing)));
    v.push(("curves", b(o.curves)));
    v
}

fn set_brush(o: &mut BrushOptions, eraser: bool, key: &str, v: &str) -> Result<(), String> {
    match key {
        "size" => o.size = number32(v, 0.5, 4096.0)?,
        "hardness" => o.hardness = number32(v, 0.0, 1.0)?,
        "opacity" => o.opacity = number32(v, 0.0, 1.0)?,
        "flow" => o.flow = number32(v, 0.0, 1.0)?,
        "spacing" => o.spacing = number32(v, 0.01, 10.0)?,
        "size_pressure" => o.size_pressure = number32(v, 0.0, 1.0)?,
        "opacity_pressure" => o.opacity_pressure = number32(v, 0.0, 1.0)?,
        "blend" if !eraser => o.blend = blend(v)?,
        "smoothing" => o.smoothing = number(v, 0.0, 100.0)?,
        "curves" => o.curves = boolean(v)?,
        _ => return Err(format!("unknown setting '{}.{key}'", if eraser { "eraser" } else { "brush" })),
    }
    Ok(())
}

fn name_ok(n: &str) -> bool {
    (1..=64).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn num(v: f64) -> String {
    format!("{v}")
}

fn ratio_text(r: Option<(f64, f64)>) -> String {
    match r {
        None => "free".into(),
        Some((w, h)) => format!("{w}:{h}"),
    }
}

fn ratio(v: &str) -> Result<Option<(f64, f64)>, String> {
    if v == "free" {
        return Ok(None);
    }
    let bad = || format!("'{v}' is not a ratio 'w:h' or 'free'");
    let (a, b) = v.split_once(':').ok_or_else(bad)?;
    let n = |s: &str| s.trim().parse::<f64>().map_err(|_| bad());
    let (w, h) = (n(a)?, n(b)?);
    let ok = |x: f64| (0.001..=1000.0).contains(&x);
    if !(ok(w) && ok(h)) {
        return Err(format!("a ratio's sides are from 0.001 to 1000, not '{v}'"));
    }
    Ok(Some((w, h)))
}

/// Each key of a group, written in order.
fn keys(o: &ToolOptions, g: &str) -> Vec<(&'static str, String)> {
    let b = |v: bool| if v { "true".to_string() } else { "false".to_string() };
    match g {
        "marquee" => vec![
            ("shape", if o.marquee.shape == MarqueeShape::Ellipse { "ellipse" } else { "rect" }.into()),
            ("antialias", b(o.marquee.antialias)),
        ],
        "lasso" => vec![("polygon", b(o.lasso.polygon)), ("antialias", b(o.lasso.antialias))],
        "wand" => vec![
            ("tolerance", num(o.wand.tolerance as f64)),
            ("contiguous", b(o.wand.contiguous)),
            ("diagonal", b(o.wand.diagonal)),
            ("merged", b(o.wand.merged)),
        ],
        "move" => vec![("auto_select", b(o.moving.auto_select)), ("groups", b(o.moving.groups))],
        "zoom" => vec![("scrubby", b(o.zoom.scrubby))],
        "crop" => vec![("delete", b(o.crop.delete)), ("ratio", ratio_text(o.crop.ratio))],
        "brush" => brush_keys(&o.brush, false),
        "eraser" => brush_keys(&o.eraser, true),
        "eyedropper" => vec![("size", o.eyedropper.size.to_string()), ("merged", b(o.eyedropper.merged))],
        "fill" => vec![
            ("tolerance", num(o.fill.tolerance as f64)),
            ("contiguous", b(o.fill.contiguous)),
            ("diagonal", b(o.fill.diagonal)),
            ("merged", b(o.fill.merged)),
            ("opacity", num(o.fill.opacity as f64)),
            ("blend", blend_name(o.fill.blend)),
        ],
        "gradient" => vec![
            ("kind", name_of(&KINDS, o.gradient.kind)),
            ("spread", name_of(&SPREADS, o.gradient.spread)),
            ("stops", name_of(&STOPS, o.gradient.stops)),
            ("reverse", b(o.gradient.reverse)),
            ("opacity", num(o.gradient.opacity as f64)),
            ("blend", blend_name(o.gradient.blend)),
        ],
        "text" => vec![
            ("family", o.text.family.clone()),
            ("size", num(o.text.size)),
            ("bold", b(o.text.bold)),
            ("italic", b(o.text.italic)),
            ("underline", b(o.text.underline)),
            ("align", name_of(&ALIGNS, o.text.align)),
            ("line_spacing", num(o.text.line_spacing)),
            ("antialias", b(o.text.antialias)),
        ],
        "pen" => vec![("pressure", curve_text(&o.pen.pressure))],
        "general" => {
            let g = &o.general;
            vec![
                ("nudge", g.nudge.to_string()),
                ("big_nudge", g.big_nudge.to_string()),
                ("double_click_time", num(g.double_click_time)),
                ("double_click_distance", num(g.double_click_distance)),
                ("drag_threshold", num(g.drag_threshold)),
                ("handle_hit", num(g.handle_hit)),
                ("guide_hit", num(g.guide_hit)),
                ("wheel_line", num(g.wheel_line)),
                ("snap_angle", num(g.snap_angle)),
                ("digit_time", num(g.digit_time)),
                ("snap", b(g.snap)),
                ("snap_to_guides", b(g.snap_to_guides)),
                ("snap_to_canvas", b(g.snap_to_canvas)),
                ("snap_distance", num(g.snap_distance)),
            ]
        }
        _ => Vec::new(),
    }
}

const GROUPS: [&str; 14] = [
    "move",
    "marquee",
    "lasso",
    "wand",
    "zoom",
    "crop",
    "brush",
    "eraser",
    "eyedropper",
    "fill",
    "gradient",
    "text",
    "pen",
    "general",
];

fn boolean(v: &str) -> Result<bool, String> {
    match v {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("'{v}' is not true or false")),
    }
}

fn number(v: &str, lo: f64, hi: f64) -> Result<f64, String> {
    let x: f64 = v.parse().map_err(|_| format!("'{v}' is not a number"))?;
    if !(x.is_finite() && (lo..=hi).contains(&x)) {
        return Err(format!("{v} is not from {lo} to {hi}"));
    }
    Ok(x)
}

/// A number for an `f32` field, its limits compared in `f32` (so `0.01` reads back within `0.01` to 10).
fn number32(v: &str, lo: f64, hi: f64) -> Result<f32, String> {
    let x: f64 = v.parse().map_err(|_| format!("'{v}' is not a number"))?;
    let y = x as f32;
    if !(y.is_finite() && (lo as f32..=hi as f32).contains(&y)) {
        return Err(format!("{v} is not from {lo} to {hi}"));
    }
    Ok(y)
}

fn whole(v: &str, lo: u32, hi: u32) -> Result<u32, String> {
    let x: u32 = v.parse().map_err(|_| format!("'{v}' is not a whole number"))?;
    if !(lo..=hi).contains(&x) {
        return Err(format!("{v} is not from {lo} to {hi}"));
    }
    Ok(x)
}

/// Sets one key of a group.
fn set(o: &mut ToolOptions, g: &str, key: &str, v: &str) -> Result<(), String> {
    match (g, key) {
        ("marquee", "shape") => {
            o.marquee.shape = match v {
                "rect" => MarqueeShape::Rect,
                "ellipse" => MarqueeShape::Ellipse,
                _ => return Err(format!("'{v}' is not rect or ellipse")),
            }
        }
        ("marquee", "antialias") => o.marquee.antialias = boolean(v)?,
        ("lasso", "polygon") => o.lasso.polygon = boolean(v)?,
        ("lasso", "antialias") => o.lasso.antialias = boolean(v)?,
        ("wand", "tolerance") => o.wand.tolerance = number32(v, 0.0, 255.0)?,
        ("wand", "contiguous") => o.wand.contiguous = boolean(v)?,
        ("wand", "diagonal") => o.wand.diagonal = boolean(v)?,
        ("wand", "merged") => o.wand.merged = boolean(v)?,
        ("move", "auto_select") => o.moving.auto_select = boolean(v)?,
        ("move", "groups") => o.moving.groups = boolean(v)?,
        ("zoom", "scrubby") => o.zoom.scrubby = boolean(v)?,
        ("crop", "delete") => o.crop.delete = boolean(v)?,
        ("crop", "ratio") => o.crop.ratio = ratio(v)?,
        ("brush", k) => set_brush(&mut o.brush, false, k, v)?,
        ("eraser", k) => set_brush(&mut o.eraser, true, k, v)?,
        ("eyedropper", "size") => {
            o.eyedropper.size = match v {
                "1" => 1,
                "3" => 3,
                "5" => 5,
                _ => return Err(format!("'{v}' is not 1, 3 or 5")),
            }
        }
        ("eyedropper", "merged") => o.eyedropper.merged = boolean(v)?,
        ("fill", "tolerance") => o.fill.tolerance = number32(v, 0.0, 255.0)?,
        ("fill", "contiguous") => o.fill.contiguous = boolean(v)?,
        ("fill", "diagonal") => o.fill.diagonal = boolean(v)?,
        ("fill", "merged") => o.fill.merged = boolean(v)?,
        ("fill", "opacity") => o.fill.opacity = number32(v, 0.0, 1.0)?,
        ("fill", "blend") => o.fill.blend = blend(v)?,
        ("gradient", "kind") => o.gradient.kind = pick(&KINDS, v, "a gradient kind")?,
        ("gradient", "spread") => o.gradient.spread = pick(&SPREADS, v, "a spread")?,
        ("gradient", "stops") => o.gradient.stops = pick(&STOPS, v, "a set of stops")?,
        ("gradient", "reverse") => o.gradient.reverse = boolean(v)?,
        ("gradient", "opacity") => o.gradient.opacity = number32(v, 0.0, 1.0)?,
        ("gradient", "blend") => o.gradient.blend = blend(v)?,
        ("text", "family") => {
            if v.len() > 256 || v.contains('#') || v.chars().any(char::is_control) {
                return Err("a family name is at most 256 bytes, without # or control characters".into());
            }
            o.text.family = v.to_string();
        }
        ("text", "size") => o.text.size = number(v, 0.5, 4096.0)?,
        ("text", "bold") => o.text.bold = boolean(v)?,
        ("text", "italic") => o.text.italic = boolean(v)?,
        ("text", "underline") => o.text.underline = boolean(v)?,
        ("text", "align") => o.text.align = pick(&ALIGNS, v, "an alignment")?,
        ("text", "line_spacing") => o.text.line_spacing = number(v, 0.0, 16.0)?,
        ("text", "antialias") => o.text.antialias = boolean(v)?,
        ("pen", "pressure") => o.pen.pressure = curve(v)?,
        ("general", "nudge") => o.general.nudge = whole(v, 1, 1000)?,
        ("general", "big_nudge") => o.general.big_nudge = whole(v, 1, 1000)?,
        ("general", "double_click_time") => o.general.double_click_time = number(v, 0.0, 10.0)?,
        ("general", "double_click_distance") => o.general.double_click_distance = number(v, 0.0, 100.0)?,
        ("general", "drag_threshold") => o.general.drag_threshold = number(v, 0.0, 100.0)?,
        ("general", "handle_hit") => o.general.handle_hit = number(v, 1.0, 100.0)?,
        ("general", "guide_hit") => o.general.guide_hit = number(v, 1.0, 100.0)?,
        ("general", "wheel_line") => o.general.wheel_line = number(v, 1.0, 1000.0)?,
        ("general", "snap_angle") => o.general.snap_angle = number(v, 1.0, 90.0)?,
        ("general", "digit_time") => o.general.digit_time = number(v, 0.0, 10.0)?,
        ("general", "snap") => o.general.snap = boolean(v)?,
        ("general", "snap_to_guides") => o.general.snap_to_guides = boolean(v)?,
        ("general", "snap_to_canvas") => o.general.snap_to_canvas = boolean(v)?,
        ("general", "snap_distance") => o.general.snap_distance = number(v, 1.0, 100.0)?,
        _ => return Err(format!("unknown setting '{g}.{key}'")),
    }
    Ok(())
}

impl ToolOptions {
    /// Checks every value is within its limits (as the text form's are).
    pub fn check(&self) -> Result<(), ImagingError> {
        let mut o = ToolOptions::default();
        for g in GROUPS {
            for (k, v) in keys(self, g) {
                set(&mut o, g, k, &v).map_err(|e| ImagingError::invalid(format!("tool options: {g}.{k}: {e}")))?;
            }
        }
        Ok(())
    }
}

impl ToolSettings {
    /// Writes every option and preset, one `group.key = value` per line after the `brightkiln tools 1` line;
    /// presets as `preset.NAME.group.key = value` (the tool's group only). Reads back equal.
    ///
    /// ```
    /// use brightkiln::imaging::doc::tools::{MarqueeShape, Preset, Tool, ToolSettings};
    /// let mut s = ToolSettings::default();
    /// s.options.wand.tolerance = 12.0;
    /// let mut round = s.options.clone();
    /// round.marquee.shape = MarqueeShape::Ellipse;
    /// s.presets.push(Preset::new("round", Tool::Marquee, &round));
    /// let text = s.to_text();
    /// assert!(text.contains("wand.tolerance = 12\n"));
    /// assert!(text.contains("preset.round.marquee.shape = ellipse\n"));
    /// let back = ToolSettings::from_text(&text).unwrap();
    /// assert_eq!(back, s.normalized()); // a preset keeps only its own tool's options
    /// assert_eq!(back.presets[0].options.marquee.shape, MarqueeShape::Ellipse);
    /// ```
    pub fn to_text(&self) -> String {
        let mut out = format!("{HEADER}\n");
        for g in GROUPS {
            for (k, v) in keys(&self.options, g) {
                out += &format!("{g}.{k} = {v}\n");
            }
        }
        for p in &self.presets {
            if let Some(g) = group(p.tool) {
                for (k, v) in keys(&p.options, g) {
                    out += &format!("preset.{}.{g}.{k} = {v}\n", p.name);
                }
            }
        }
        out
    }

    /// The settings as their text reads back: each preset keeps only its tool's options (the others default).
    pub fn normalized(&self) -> ToolSettings {
        let mut s = self.clone();
        for p in &mut s.presets {
            let mut o = ToolOptions::default();
            if let Some(g) = group(p.tool) {
                for (k, v) in keys(&p.options, g) {
                    let _ = set(&mut o, g, k, &v);
                }
            }
            p.options = o;
        }
        s
    }

    /// Reads settings written by [`ToolSettings::to_text`] (or by hand): blank lines and `#` comments are skipped;
    /// options left out keep their defaults; a preset's keys must all be of one tool's group, and the keys it leaves
    /// out are that tool's defaults. All or nothing: an error names the line (from 1) and what is wrong.
    pub fn from_text(text: &str) -> Result<ToolSettings, ImagingError> {
        let err = |n: usize, m: String| ImagingError::invalid(format!("tool settings, line {n}: {m}"));
        let mut s = ToolSettings::default();
        let mut seen = std::collections::HashSet::new();
        let mut header = false;
        for (i, raw) in text.lines().enumerate() {
            let n = i + 1;
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if !header {
                if line != HEADER {
                    return Err(err(n, format!("the first line must be '{HEADER}'")));
                }
                header = true;
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { return Err(err(n, "a line is 'name = value'".into())) };
            let (k, v) = (k.trim(), v.trim());
            if !seen.insert(k.to_string()) {
                return Err(err(n, format!("'{k}' is given twice")));
            }
            let parts: Vec<&str> = k.split('.').collect();
            match parts.as_slice() {
                ["preset", name, g, key] => {
                    if !name_ok(name) {
                        return Err(err(n, format!("'{name}' is not a preset name (1 to 64 letters, digits, _ or -)")));
                    }
                    let Some(tool) = tool_of(g) else { return Err(err(n, format!("presets have no group '{g}'"))) };
                    let p = match s.presets.iter_mut().find(|p| p.name == *name) {
                        Some(p) => p,
                        None => {
                            if s.presets.len() >= 1024 {
                                return Err(err(n, "at most 1024 presets".into()));
                            }
                            s.presets.push(Preset::new(name, tool, &ToolOptions::default()));
                            s.presets.last_mut().expect("pushed")
                        }
                    };
                    if p.tool != tool {
                        return Err(err(n, format!("preset '{name}' mixes two tools' options")));
                    }
                    set(&mut p.options, g, key, v).map_err(|m| err(n, m))?;
                }
                [g, key] => set(&mut s.options, g, key, v).map_err(|m| err(n, m))?,
                _ => return Err(err(n, format!("unknown setting '{k}'"))),
            }
        }
        if !header {
            return Err(err(1, format!("the first line must be '{HEADER}'")));
        }
        Ok(s)
    }
}
