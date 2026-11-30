//! Tool options and presets, and their text form (`brightkiln tools 1`).

use super::Tool;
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
}

impl Default for CropOptions {
    fn default() -> CropOptions {
        CropOptions { delete: true }
    }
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
    /// Every tool's.
    pub general: GeneralOptions,
}

/// A named set of one tool's options ([`Tools::apply_preset`](super::Tools::apply_preset)).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Preset {
    /// Its name: 1 to 64 ASCII letters, digits, `_` or `-`, unique among the presets.
    pub name: String,
    /// The tool it is for (one with options: the move tool, marquee, lasso, magic wand, zoom or crop).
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
        _ => None,
    }
}

fn tool_of(group: &str) -> Option<Tool> {
    [Tool::Move, Tool::Marquee, Tool::Lasso, Tool::Wand, Tool::Zoom, Tool::Crop]
        .into_iter()
        .find(|&t| self::group(t) == Some(group))
}

fn name_ok(n: &str) -> bool {
    (1..=64).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn num(v: f64) -> String {
    format!("{v}")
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
        "crop" => vec![("delete", b(o.crop.delete))],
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
            ]
        }
        _ => Vec::new(),
    }
}

const GROUPS: [&str; 7] = ["move", "marquee", "lasso", "wand", "zoom", "crop", "general"];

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
        ("wand", "tolerance") => o.wand.tolerance = number(v, 0.0, 255.0)? as f32,
        ("wand", "contiguous") => o.wand.contiguous = boolean(v)?,
        ("wand", "diagonal") => o.wand.diagonal = boolean(v)?,
        ("wand", "merged") => o.wand.merged = boolean(v)?,
        ("move", "auto_select") => o.moving.auto_select = boolean(v)?,
        ("move", "groups") => o.moving.groups = boolean(v)?,
        ("zoom", "scrubby") => o.zoom.scrubby = boolean(v)?,
        ("crop", "delete") => o.crop.delete = boolean(v)?,
        ("general", "nudge") => o.general.nudge = whole(v, 1, 1000)?,
        ("general", "big_nudge") => o.general.big_nudge = whole(v, 1, 1000)?,
        ("general", "double_click_time") => o.general.double_click_time = number(v, 0.0, 10.0)?,
        ("general", "double_click_distance") => o.general.double_click_distance = number(v, 0.0, 100.0)?,
        ("general", "drag_threshold") => o.general.drag_threshold = number(v, 0.0, 100.0)?,
        ("general", "handle_hit") => o.general.handle_hit = number(v, 1.0, 100.0)?,
        ("general", "guide_hit") => o.general.guide_hit = number(v, 1.0, 100.0)?,
        ("general", "wheel_line") => o.general.wheel_line = number(v, 1.0, 1000.0)?,
        ("general", "snap_angle") => o.general.snap_angle = number(v, 1.0, 90.0)?,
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
