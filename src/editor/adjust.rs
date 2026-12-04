//! The adjustment and filter dialogs (0.34 5a3b): one dialog per step, built from a table of its options
//! (sliders with number fields, check boxes, choice buttons), with Curves' curve drawn and dragged and Levels'
//! histogram. A dialog either filters the target layer (or its mask), showing a threaded preview with its
//! progress and cancel, or edits an adjustment layer's step live inside an open history step.

use super::{App, DocId};
use crate::imaging::adjust::Curve;
use crate::imaging::batch::{Pipeline, Sources, Step};
use crate::imaging::doc::{Command, Content, Filter, FilterPreview, Layer, LayerId, PreviewState, Renderer};
use crate::imaging::{ImagingError, PixelFormat};
use crate::surface::Rect;
use crate::ui::{ImageId, Size, Ui, UiError, UiEventKind, WidgetId};
use crate::{Color, Surface};

/// An open step dialog's widgets: the dialog, each field's main widget and number field, the preview check box and
/// the status line.
pub(super) type StepParts = (WidgetId, Vec<(WidgetId, Option<WidgetId>)>, Option<WidgetId>, WidgetId);

/// What a field holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    /// A number from `min` to `max`, starting at `default`.
    Num { min: f64, max: f64, default: f64 },
    /// A whole number.
    Int { min: i64, max: i64, default: i64 },
    /// On or off.
    Bool(bool),
    /// One of these names (the first is the default).
    Choice(&'static [&'static str]),
}

/// One option of a step: its path in the step's text (`master.gamma`, `shadows.0`), label and kind.
#[derive(Clone, Copy, Debug)]
pub(super) struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: Kind,
}

const fn num(key: &'static str, label: &'static str, min: f64, max: f64, default: f64) -> Field {
    Field { key, label, kind: Kind::Num { min, max, default } }
}

const fn int(key: &'static str, label: &'static str, min: i64, max: i64, default: i64) -> Field {
    Field { key, label, kind: Kind::Int { min, max, default } }
}

const fn check(key: &'static str, label: &'static str, default: bool) -> Field {
    Field { key, label, kind: Kind::Bool(default) }
}

const fn choice(key: &'static str, label: &'static str, names: &'static [&'static str]) -> Field {
    Field { key, label, kind: Kind::Choice(names) }
}

/// What a dialog draws besides its fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Graph {
    None,
    /// The curve, dragged (the step's `master`, `red`, `green`, `blue` points).
    Curves,
    /// The histogram under the levels.
    Levels,
}

/// A step the dialogs offer: its name, the dialog's title, its fields and its graph.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spec {
    pub name: &'static str,
    pub title: &'static str,
    pub fields: &'static [Field],
    pub graph: Graph,
}

/// The adjustments (Image > Adjustments, and adjustment layers).
pub(super) const ADJUST_SPECS: &[Spec] = &[
    Spec {
        name: "brightness_contrast",
        title: "Brightness/Contrast",
        fields: &[num("brightness", "Brightness", -1.0, 1.0, 0.0), num("contrast", "Contrast", 0.0, 3.0, 1.0)],
        graph: Graph::None,
    },
    Spec {
        name: "levels",
        title: "Levels",
        fields: &[
            num("master.in_black", "Input black", 0.0, 1.0, 0.0),
            num("master.gamma", "Gamma", 0.1, 10.0, 1.0),
            num("master.in_white", "Input white", 0.0, 1.0, 1.0),
            num("master.out_black", "Output black", 0.0, 1.0, 0.0),
            num("master.out_white", "Output white", 0.0, 1.0, 1.0),
        ],
        graph: Graph::Levels,
    },
    Spec { name: "curves", title: "Curves", fields: &[], graph: Graph::Curves },
    Spec {
        name: "exposure",
        title: "Exposure",
        fields: &[num("stops", "Stops", -5.0, 5.0, 0.0), num("offset", "Offset", -0.5, 0.5, 0.0)],
        graph: Graph::None,
    },
    Spec { name: "gamma", title: "Gamma", fields: &[num("gamma", "Gamma", 0.1, 5.0, 1.0)], graph: Graph::None },
    Spec {
        name: "hsl",
        title: "Hue/Saturation",
        fields: &[
            num("hue", "Hue", -180.0, 180.0, 0.0),
            num("saturation", "Saturation", 0.0, 3.0, 1.0),
            num("lightness", "Lightness", -1.0, 1.0, 0.0),
        ],
        graph: Graph::None,
    },
    Spec {
        name: "vibrance",
        title: "Vibrance",
        fields: &[num("amount", "Amount", -1.0, 1.0, 0.0)],
        graph: Graph::None,
    },
    Spec {
        name: "color_balance",
        title: "Color Balance",
        fields: &[
            num("shadows.0", "Shadows cyan/red", -1.0, 1.0, 0.0),
            num("shadows.1", "Shadows magenta/green", -1.0, 1.0, 0.0),
            num("shadows.2", "Shadows yellow/blue", -1.0, 1.0, 0.0),
            num("midtones.0", "Midtones cyan/red", -1.0, 1.0, 0.0),
            num("midtones.1", "Midtones magenta/green", -1.0, 1.0, 0.0),
            num("midtones.2", "Midtones yellow/blue", -1.0, 1.0, 0.0),
            num("highlights.0", "Highlights cyan/red", -1.0, 1.0, 0.0),
            num("highlights.1", "Highlights magenta/green", -1.0, 1.0, 0.0),
            num("highlights.2", "Highlights yellow/blue", -1.0, 1.0, 0.0),
            check("preserve_luminosity", "Preserve luminosity", true),
        ],
        graph: Graph::None,
    },
    Spec {
        name: "white_balance",
        title: "White Balance",
        fields: &[
            num("temperature", "Temperature (K)", 2000.0, 12000.0, 6504.0),
            num("target", "Target (K)", 2000.0, 12000.0, 6504.0),
            num("tint", "Tint", -1.0, 1.0, 0.0),
        ],
        graph: Graph::None,
    },
    Spec {
        name: "greyscale",
        title: "Black & White",
        fields: &[
            num("weights.0", "Red", -1.0, 2.0, 0.2126),
            num("weights.1", "Green", -1.0, 2.0, 0.7152),
            num("weights.2", "Blue", -1.0, 2.0, 0.0722),
        ],
        graph: Graph::None,
    },
    Spec {
        name: "channel_mixer",
        title: "Channel Mixer",
        fields: &[
            num("matrix.0.0", "Red from red", -2.0, 2.0, 1.0),
            num("matrix.0.1", "Red from green", -2.0, 2.0, 0.0),
            num("matrix.0.2", "Red from blue", -2.0, 2.0, 0.0),
            num("matrix.1.0", "Green from red", -2.0, 2.0, 0.0),
            num("matrix.1.1", "Green from green", -2.0, 2.0, 1.0),
            num("matrix.1.2", "Green from blue", -2.0, 2.0, 0.0),
            num("matrix.2.0", "Blue from red", -2.0, 2.0, 0.0),
            num("matrix.2.1", "Blue from green", -2.0, 2.0, 0.0),
            num("matrix.2.2", "Blue from blue", -2.0, 2.0, 1.0),
        ],
        graph: Graph::None,
    },
    Spec { name: "invert", title: "Invert", fields: &[], graph: Graph::None },
    Spec { name: "posterize", title: "Posterize", fields: &[int("levels", "Levels", 2, 64, 4)], graph: Graph::None },
    Spec {
        name: "threshold",
        title: "Threshold",
        fields: &[num("level", "Level", 0.0, 1.0, 0.5), check("per_channel", "Per channel", false)],
        graph: Graph::None,
    },
];

/// The filters (the Filter menu).
pub(super) const FILTER_SPECS: &[Spec] = &[
    Spec {
        name: "gaussian_blur",
        title: "Gaussian Blur",
        fields: &[num("sigma_x", "Sigma across", 0.1, 100.0, 2.0), num("sigma_y", "Sigma down", 0.1, 100.0, 2.0)],
        graph: Graph::None,
    },
    Spec {
        name: "box_blur",
        title: "Box Blur",
        fields: &[int("radius_x", "Radius across", 0, 200, 2), int("radius_y", "Radius down", 0, 200, 2)],
        graph: Graph::None,
    },
    Spec { name: "sharpen", title: "Sharpen", fields: &[num("amount", "Amount", 0.0, 5.0, 1.0)], graph: Graph::None },
    Spec {
        name: "unsharp_mask",
        title: "Unsharp Mask",
        fields: &[
            num("amount", "Amount", 0.0, 5.0, 1.0),
            num("sigma", "Sigma", 0.1, 50.0, 1.0),
            num("threshold", "Threshold", 0.0, 1.0, 0.0),
        ],
        graph: Graph::None,
    },
    Spec {
        name: "median",
        title: "Median",
        fields: &[int("radius", "Radius", 1, 50, 1), choice("shape", "Shape", &["square", "disk"])],
        graph: Graph::None,
    },
    Spec {
        name: "morphology",
        title: "Minimum/Maximum",
        fields: &[
            choice("op", "Operation", &["dilate", "erode", "open", "close"]),
            int("radius", "Radius", 1, 50, 1),
            choice("shape", "Shape", &["square", "disk"]),
        ],
        graph: Graph::None,
    },
    Spec {
        name: "add_noise",
        title: "Add Noise",
        fields: &[
            num("kind.gaussian.sigma", "Amount", 0.0, 1.0, 0.05),
            check("monochrome", "Monochrome", false),
            int("seed", "Seed", 0, 1_000_000, 0),
        ],
        graph: Graph::None,
    },
    Spec {
        name: "detect_edges",
        title: "Find Edges",
        fields: &[
            choice("operator", "Operator", &["sobel", "scharr", "laplacian"]),
            num("scale", "Scale", 0.1, 10.0, 1.0),
            check("direction", "Direction", false),
        ],
        graph: Graph::None,
    },
];

/// The spec of a step by name.
pub(super) fn spec_of(name: &str) -> Option<&'static Spec> {
    ADJUST_SPECS.iter().chain(FILTER_SPECS).find(|s| s.name == name)
}

/// A field's value.
#[derive(Clone, Debug, PartialEq)]
enum Value {
    Num(f64),
    Int(i64),
    Bool(bool),
    Choice(usize),
}

fn default_value(k: Kind) -> Value {
    match k {
        Kind::Num { default, .. } => Value::Num(default),
        Kind::Int { default, .. } => Value::Int(default),
        Kind::Bool(b) => Value::Bool(b),
        Kind::Choice(_) => Value::Choice(0),
    }
}

/// A number as JSON text (a float always written with a point or exponent).
fn float_text(v: f64) -> String {
    let t = format!("{v}");
    if t.contains('.') || t.contains('e') || t.contains("inf") || t.contains("NaN") {
        t
    } else {
        format!("{t}.0")
    }
}

/// A number as a field shows it.
fn shown(v: f64) -> String {
    let t = format!("{v:.3}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" {
        "0".into()
    } else {
        t.into()
    }
}

/// The JSON a set of paths and values make: objects for names, arrays for numbers (an array's items must all
/// be given, as the specs give them).
#[derive(Debug, Default)]
struct Tree {
    leaf: Option<String>,
    kids: Vec<(String, Tree)>,
}

impl Tree {
    fn put(&mut self, path: &[&str], v: String) {
        match path.split_first() {
            None => self.leaf = Some(v),
            Some((k, rest)) => {
                let i = match self.kids.iter().position(|(n, _)| n == k) {
                    Some(i) => i,
                    None => {
                        self.kids.push((k.to_string(), Tree::default()));
                        self.kids.len() - 1
                    }
                };
                self.kids[i].1.put(rest, v);
            }
        }
    }

    fn text(&self) -> String {
        if let Some(l) = &self.leaf {
            return l.clone();
        }
        let array = !self.kids.is_empty() && self.kids.iter().all(|(k, _)| k.parse::<usize>().is_ok());
        if array {
            let mut kids: Vec<&(String, Tree)> = self.kids.iter().collect();
            kids.sort_by_key(|(k, _)| k.parse::<usize>().unwrap_or(0));
            format!("[{}]", kids.iter().map(|(_, t)| t.text()).collect::<Vec<_>>().join(", "))
        } else {
            let parts: Vec<String> = self.kids.iter().map(|(k, t)| format!("\"{k}\": {}", t.text())).collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// Where a step's text holds a value (`a.b.0`), as a number, bool or string.
fn lookup(text: &str, path: &str) -> Option<crate::data::Value> {
    let doc = crate::data::Document::read_json(text.as_bytes(), &Default::default()).ok()?;
    let mut n = doc.node(doc.root())?;
    // the step's own object
    n = n.at(0)?;
    for part in path.split('.') {
        n = match part.parse::<usize>() {
            Ok(i) if n.get(part).is_none() => n.at(i)?,
            _ => n.get(part)?,
        };
    }
    Some(n.to_value())
}

/// The channels Curves edits.
const CURVE_CHANNELS: [&str; 4] = ["master", "red", "green", "blue"];

/// The graph's state.
struct GraphState {
    widget: WidgetId,
    image: ImageId,
    /// Curves: the channel shown, each channel's points, the point dragged.
    channel: usize,
    channel_button: Option<WidgetId>,
    points: [Vec<[f32; 2]>; 4],
    drag: Option<usize>,
    /// Levels: the histogram of what is under the dialog (luminance, 256 bins).
    histogram: Option<Vec<u32>>,
    drawn: Option<String>,
}

/// What a step dialog changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// Filters a layer's pixels (or its mask) of a document, previewing.
    Filter { doc: DocId, layer: LayerId, mask: bool },
    /// Edits an adjustment layer's step inside an open history step.
    Layer { doc: DocId, layer: LayerId },
}

/// An open step dialog.
pub(super) struct StepDialog {
    pub dialog: WidgetId,
    spec: &'static Spec,
    /// Each field's widgets (a slider or check box or choice button, and the number field) and value.
    widgets: Vec<(WidgetId, Option<WidgetId>)>,
    values: Vec<Value>,
    pub preview_box: Option<WidgetId>,
    pub status: WidgetId,
    graph: Option<GraphState>,
    target: Target,
    preview: Option<FilterPreview>,
    /// The step's text last made, and whether what shows is current.
    last: Option<String>,
    shown_done: bool,
}

const GRAPH: f32 = 220.0;

impl StepDialog {
    fn build(
        ui: &mut Ui,
        spec: &'static Spec,
        values: Vec<Value>,
        points: [Vec<[f32; 2]>; 4],
        filter: bool,
        target: Target,
    ) -> Result<StepDialog, UiError> {
        let d = ui.add_dialog(spec.title)?;
        let body = ui.dialog_body(d).ok_or(UiError::WrongKind)?;
        let mut graph = None;
        if spec.graph != Graph::None {
            let image = ui.register_image(&Surface::new(1, 1))?;
            let widget = ui.add_image(body, image)?;
            ui.set_size(widget, Size::Fixed(GRAPH), Size::Fixed(GRAPH))?;
            let channel_button = if spec.graph == Graph::Curves {
                let b = ui.add_button(body, "Channel: master")?;
                Some(b)
            } else {
                None
            };
            graph = Some(GraphState {
                widget,
                image,
                channel: 0,
                channel_button,
                points,
                drag: None,
                histogram: None,
                drawn: None,
            });
        }
        let grid = ui.add_grid(body, &[Size::Fit, Size::Fixed(180.0), Size::Fixed(64.0)])?;
        ui.set_gap(grid, 6.0)?;
        let mut widgets = Vec::new();
        for (f, v) in spec.fields.iter().zip(&values) {
            ui.add_label(grid, f.label)?;
            match (f.kind, v) {
                (Kind::Num { min, max, .. }, Value::Num(x)) => {
                    let s = ui.add_slider(grid, min as f32, max as f32, x.clamp(min, max) as f32)?;
                    let t = ui.add_text_input(grid, &shown(*x))?;
                    ui.set_max_chars(t, Some(12))?;
                    widgets.push((s, Some(t)));
                }
                (Kind::Int { min, max, .. }, Value::Int(x)) => {
                    let s = ui.add_slider(grid, min as f32, max as f32, (*x).clamp(min, max) as f32)?;
                    ui.set_slider_step(s, Some(1.0))?;
                    let t = ui.add_text_input(grid, &x.to_string())?;
                    ui.set_max_chars(t, Some(12))?;
                    widgets.push((s, Some(t)));
                }
                (Kind::Bool(_), Value::Bool(b)) => {
                    let c = ui.add_checkbox(grid, "", *b)?;
                    ui.add_label(grid, "")?;
                    widgets.push((c, None));
                }
                (Kind::Choice(names), Value::Choice(i)) => {
                    let b = ui.add_button(grid, names.get(*i).copied().unwrap_or(""))?;
                    ui.add_label(grid, "")?;
                    widgets.push((b, None));
                }
                _ => return Err(UiError::InvalidValue("a field's value does not fit its kind")),
            }
        }
        let preview_box = if filter { Some(ui.add_checkbox(body, "Preview", true)?) } else { None };
        let status = ui.add_label(body, "")?;
        ui.set_size(status, Size::Fixed(300.0), Size::Fit)?;
        let ok = ui.add_dialog_button(d, "OK", 1)?;
        ui.add_dialog_button(d, "Cancel", 2)?;
        ui.set_dialog_default(d, Some(ok))?;
        ui.set_dialog_cancel(d, Some(2))?;
        Ok(StepDialog {
            dialog: d,
            spec,
            widgets,
            values,
            preview_box,
            status,
            graph,
            target,
            preview: None,
            last: None,
            shown_done: false,
        })
    }

    /// The step's text from the values (and the curve's points).
    fn text(&self) -> String {
        let mut t = Tree::default();
        for (f, v) in self.spec.fields.iter().zip(&self.values) {
            let path: Vec<&str> = f.key.split('.').collect();
            let s = match (f.kind, v) {
                (_, Value::Num(x)) => float_text(*x),
                (_, Value::Int(x)) => x.to_string(),
                (_, Value::Bool(b)) => b.to_string(),
                (Kind::Choice(names), Value::Choice(i)) => format!("\"{}\"", names.get(*i).copied().unwrap_or("")),
                _ => continue,
            };
            t.put(&path, s);
        }
        if let (Graph::Curves, Some(g)) = (self.spec.graph, &self.graph) {
            for (c, pts) in CURVE_CHANNELS.iter().zip(&g.points) {
                let p: Vec<String> =
                    pts.iter().map(|q| format!("[{}, {}]", float_text(q[0] as f64), float_text(q[1] as f64))).collect();
                t.put(&[c], format!("[{}]", p.join(", ")));
            }
        }
        let inner = if t.kids.is_empty() { "{}".to_string() } else { t.text() };
        format!("{{\"{}\": {inner}}}", self.spec.name)
    }

    /// The step the values make.
    fn step(&self) -> Result<Step, ImagingError> {
        Step::from_text(&self.text(), &Default::default(), &mut Sources::default())
            .map_err(|e| ImagingError::invalid(e.to_string()))
    }
}

/// The values a step's text holds for a spec's fields (defaults where it holds none), and its curves.
fn values_of(spec: &Spec, step: Option<&Step>) -> (Vec<Value>, [Vec<[f32; 2]>; 4]) {
    let text = step.and_then(|s| s.to_text("".as_ref(), &Sources::default()).ok());
    let mut values = Vec::new();
    for f in spec.fields {
        let found = text.as_deref().and_then(|t| lookup(t, f.key));
        use crate::data::Value as J;
        let v = match (f.kind, found) {
            (Kind::Num { .. }, Some(J::Float(x))) => Value::Num(x),
            (Kind::Num { .. }, Some(J::Int(x))) => Value::Num(x as f64),
            (Kind::Int { .. }, Some(J::Int(x))) => Value::Int(x),
            (Kind::Bool(_), Some(J::Bool(b))) => Value::Bool(b),
            (Kind::Choice(names), Some(J::String(s))) => Value::Choice(names.iter().position(|n| *n == s).unwrap_or(0)),
            (k, _) => default_value(k),
        };
        values.push(v);
    }
    let mut points: [Vec<[f32; 2]>; 4] = Default::default();
    for p in &mut points {
        *p = Curve::default().points;
    }
    if let Some(Step::Curves(c)) = step {
        points = [c.master.points.clone(), c.red.points.clone(), c.green.points.clone(), c.blue.points.clone()];
    }
    (values, points)
}

/// The luminance histogram (256 bins) of a document drawn small.
fn histogram(doc: &crate::imaging::doc::Document, cache: &crate::imaging::doc::RenderCache) -> Option<Vec<u32>> {
    let mut level = 0;
    while let Some((w, h)) = Renderer::level_size(doc, level + 1) {
        if (w as u64) * (h as u64) < 256 * 256 {
            break;
        }
        level += 1;
    }
    let (w, h) = Renderer::level_size(doc, level)?;
    let mut r = Renderer::with_cache(cache.clone());
    let pic = r.render_level(doc, level, Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, &Default::default()).ok()?;
    let px = pic.convert(PixelFormat::RGBA8, &Default::default()).ok()?.to_bytes();
    let mut bins = vec![0u32; 256];
    for p in px.as_chunks::<4>().0 {
        if p[3] == 0 {
            continue;
        }
        let y = (2126 * p[0] as u32 + 7152 * p[1] as u32 + 722 * p[2] as u32 + 5000) / 10000;
        bins[y.min(255) as usize] += 1;
    }
    Some(bins)
}

/// Draws the graph: the histogram, the grid and the curve or the levels' marks, `n` physical pixels square.
fn draw_graph(g: &GraphState, graph: Graph, levels: Option<[f64; 3]>, n: u32) -> Surface {
    let n = n.max(16);
    let mut s = Surface::new(n, n);
    s.fill(Color::new(24, 26, 32, 255));
    let nf = (n - 1) as f32;
    if let Some(h) = &g.histogram {
        let top = h.iter().copied().max().unwrap_or(1).max(1) as f32;
        for x in 0..n {
            let b = ((x as f32 / nf) * 255.0).round() as usize;
            let v = (h[b.min(255)] as f32 / top).sqrt();
            let hgt = (v * nf).round() as i32;
            s.rect(crate::Rect { x: x as i32, y: n as i32 - hgt, w: 1, h: hgt }, Color::new(70, 74, 88, 255));
        }
    }
    for i in 1..4 {
        let p = (nf * i as f32 / 4.0).round() as i32;
        s.line(p, 0, p, n as i32 - 1, Color::new(50, 54, 64, 255));
        s.line(0, p, n as i32 - 1, p, Color::new(50, 54, 64, 255));
    }
    match graph {
        Graph::Curves => {
            s.line(0, n as i32 - 1, n as i32 - 1, 0, Color::new(60, 64, 76, 255));
            let colors = [
                Color::new(230, 230, 230, 255),
                Color::new(230, 80, 80, 255),
                Color::new(80, 200, 80, 255),
                Color::new(90, 130, 240, 255),
            ];
            let c = Curve::new(g.points[g.channel].clone());
            let mut last = None;
            for x in 0..n {
                let v = c.eval(x as f32 / nf).unwrap_or(0.0).clamp(0.0, 1.0);
                let y = ((1.0 - v) * nf).round() as i32;
                if let Some((lx, ly)) = last {
                    s.line_thick(lx, ly, x as i32, y, 2.0, colors[g.channel]);
                }
                last = Some((x as i32, y));
            }
            for p in &g.points[g.channel] {
                let (x, y) = ((p[0] * nf).round() as i32, ((1.0 - p[1]) * nf).round() as i32);
                s.rect_outline(crate::Rect { x: x - 4, y: y - 4, w: 9, h: 9 }, 1, Color::new(255, 255, 255, 255));
            }
        }
        Graph::Levels => {
            if let Some([b, gamma, w]) = levels {
                let xb = (b as f32 * nf).round() as i32;
                let xw = (w as f32 * nf).round() as i32;
                // the grey point: where the gamma puts the middle grey
                let mid = b + (w - b) * 0.5f64.powf(1.0 / gamma.max(0.01));
                let xm = (mid as f32 * nf).round() as i32;
                s.line_thick(xb, 0, xb, n as i32 - 1, 2.0, Color::new(10, 10, 10, 255));
                s.line_thick(xm, 0, xm, n as i32 - 1, 2.0, Color::new(140, 140, 140, 255));
                s.line_thick(xw, 0, xw, n as i32 - 1, 2.0, Color::new(250, 250, 250, 255));
            }
        }
        Graph::None => {}
    }
    s
}

impl App {
    /// Opens the dialog of an adjustment or filter on the target layer (filtering it, its mask when painting on
    /// the mask), with a preview.
    pub(super) fn ask_filter(&mut self, name: &str) -> Result<(), ImagingError> {
        let spec = spec_of(name).ok_or_else(|| ImagingError::invalid(format!("no filter {name}")))?;
        let Some((doc, layer)) = self.target_layer() else {
            return Err(ImagingError::invalid("choose a layer to filter first"));
        };
        let mask = self.doc(doc).is_some_and(|d| d.tools.mask());
        if let Some(d) = self.doc_mut(doc) {
            let (h, v) = (&mut d.hist, &mut d.view);
            d.tools.finish(h, v);
        }
        let (values, points) = values_of(spec, None);
        self.open_step_dialog(spec, values, points, Target::Filter { doc, layer, mask })
    }

    /// Opens an adjustment layer's settings: false when the layer is no adjustment layer.
    pub(super) fn open_adjustment_layer(&mut self, id: DocId, l: LayerId) -> Result<bool, ImagingError> {
        let step = match self.doc(id).and_then(|d| d.hist.document().layer(l)).map(|l| &l.content) {
            Some(Content::Adjustment(s)) => s.clone(),
            _ => return Ok(false),
        };
        let Some(spec) = spec_of(step.name()) else { return Ok(false) };
        if let Some(d) = self.doc_mut(id) {
            let (h, v) = (&mut d.hist, &mut d.view);
            d.tools.finish(h, v);
            d.hist.begin("adjustment");
        }
        let (values, points) = values_of(spec, Some(&step));
        if let Err(e) = self.open_step_dialog(spec, values, points, Target::Layer { doc: id, layer: l }) {
            if let Some(d) = self.doc_mut(id) {
                let _ = d.hist.cancel();
            }
            return Err(e);
        }
        Ok(true)
    }

    /// Makes a new adjustment layer above the target in one step that its dialog ends (Cancel removes it).
    pub(super) fn new_adjustment_layer(&mut self, kind: &str, label: &str) -> Result<(), ImagingError> {
        let step = super::layers::default_step(kind)?;
        let Some(id) = self.active else { return Ok(()) };
        let target = self.target_layer().map(|t| t.1);
        let Some(spec) = spec_of(kind) else { return Ok(()) };
        let Some(d) = self.doc_mut(id) else { return Ok(()) };
        let (h, v) = (&mut d.hist, &mut d.view);
        d.tools.finish(h, v);
        let doc = d.hist.document();
        let (parent, index) = match target.and_then(|t| doc.location(t)) {
            Some((p, i)) => (p, i + 1),
            None => (None, doc.layers().len()),
        };
        d.hist.begin(&format!("new {} layer", label.to_lowercase()));
        let made = match d.hist.apply(Command::Insert { parent, index, layer: Layer::adjustment(label, step.clone()) })
        {
            Ok(Some(l)) => l,
            Ok(None) => {
                let _ = d.hist.cancel();
                return Ok(());
            }
            Err(e) => {
                let _ = d.hist.cancel();
                return Err(e);
            }
        };
        d.tools.set_layer(Some(made));
        d.dirty = true;
        let (values, points) = values_of(spec, Some(&step));
        if let Err(e) = self.open_step_dialog(spec, values, points, Target::Layer { doc: id, layer: made }) {
            if let Some(d) = self.doc_mut(id) {
                let _ = d.hist.cancel();
            }
            return Err(e);
        }
        Ok(())
    }

    fn open_step_dialog(
        &mut self,
        spec: &'static Spec,
        values: Vec<Value>,
        points: [Vec<[f32; 2]>; 4],
        target: Target,
    ) -> Result<(), ImagingError> {
        if let Some(old) = self.step_dialog.take() {
            let _ = self.ui.remove(old.dialog);
        }
        let filter = matches!(target, Target::Filter { .. });
        let mut sd = StepDialog::build(&mut self.ui, spec, values, points, filter, target).map_err(super::ui_err)?;
        if let Some(g) = &mut sd.graph {
            if spec.graph == Graph::Levels {
                let doc_id = match target {
                    Target::Filter { doc, .. } | Target::Layer { doc, .. } => doc,
                };
                if let Some(d) = self.docs.iter().find(|d| d.id == doc_id) {
                    g.histogram = histogram(d.hist.document(), d.hist.render_cache());
                }
            }
        }
        self.modal_opening();
        self.ui.open_dialog(sd.dialog).map_err(super::ui_err)?;
        self.step_dialog = Some(sd);
        self.step_changed();
        Ok(())
    }

    /// The step dialog's values changed: the preview starts again, or the adjustment layer takes the step.
    fn step_changed(&mut self) {
        let Some(sd) = &self.step_dialog else { return };
        let text = sd.text();
        if sd.last.as_deref() == Some(text.as_str()) {
            return;
        }
        let target = sd.target;
        let on = sd.preview_box.is_none_or(|b| self.ui.checked(b).unwrap_or(true));
        let step = sd.step();
        let status = sd.status;
        if let Some(sd) = &mut self.step_dialog {
            sd.last = Some(text);
            sd.shown_done = false;
        }
        let step = match step {
            Ok(s) => s,
            Err(e) => {
                let _ = self.ui.set_text(status, &e.message);
                return;
            }
        };
        match target {
            Target::Layer { doc, layer } => {
                let r = match self.doc_mut(doc) {
                    Some(d) => {
                        let r = d.hist.apply(Command::SetStep { id: layer, step });
                        d.dirty = true;
                        r
                    }
                    None => Ok(None),
                };
                let msg = r.err().map(|e| e.message).unwrap_or_default();
                let _ = self.ui.set_text(status, &msg);
            }
            Target::Filter { doc, layer, mask } => {
                if !on {
                    self.stop_preview();
                    return;
                }
                let region = self.doc(doc).map(visible_rect);
                let Some(d) = self.doc_mut(doc) else { return };
                let mut f = Filter::new(layer, Pipeline { steps: vec![step], ..Pipeline::default() });
                f.mask = mask;
                let started = d.hist.preview(f, region.flatten());
                let msg = match started {
                    Ok(p) => {
                        if let Some(sd) = &mut self.step_dialog {
                            sd.preview = Some(p);
                        }
                        "Preview: working".to_string()
                    }
                    Err(e) => e.message,
                };
                let _ = self.ui.set_text(status, &msg);
            }
        }
    }

    /// Stops the preview and shows the document as it is.
    fn stop_preview(&mut self) {
        let Some(sd) = &mut self.step_dialog else { return };
        if let Some(p) = sd.preview.take() {
            p.cancel();
        }
        sd.shown_done = false;
        let (status, target) = (sd.status, sd.target);
        let _ = self.ui.set_text(status, "");
        if let Target::Filter { doc, .. } = target {
            if let Some(d) = self.doc_mut(doc) {
                d.preview = None;
                d.dirty = true;
            }
        }
    }

    /// Each frame while a step dialog is open: the preview's progress, and its pixels shown once done; the graph.
    pub(super) fn refresh_step_dialog(&mut self) {
        let Some(sd) = &self.step_dialog else { return };
        let (status, target, dialog) = (sd.status, sd.target, sd.dialog);
        if let (Some(p), false) = (&sd.preview, sd.shown_done) {
            let state = p.state();
            let (done, total) = p.progress();
            let text = match state {
                PreviewState::Running if total > 0 => format!("Preview: {}%", done * 100 / total),
                PreviewState::Running => "Preview: working".into(),
                PreviewState::Done => "Preview: done".into(),
                PreviewState::Failed => p.error().map_or("Preview failed".into(), |e| e.message),
                _ => "Preview: cancelled".into(),
            };
            let _ = self.ui.set_text(status, &text);
            if state == PreviewState::Done {
                if let Target::Filter { doc, .. } = target {
                    let shown = self.doc(doc).and_then(|d| p.document(d.hist.document()).ok());
                    if let Some(d) = self.doc_mut(doc) {
                        d.preview = shown;
                        d.dirty = true;
                    }
                }
                if let Some(sd) = &mut self.step_dialog {
                    sd.shown_done = true;
                }
            }
        }
        self.draw_step_graph();
        let _ = dialog;
    }

    fn draw_step_graph(&mut self) {
        let scale = self.ui.scale();
        let Some(sd) = &mut self.step_dialog else { return };
        let levels = if sd.spec.graph == Graph::Levels {
            let v = |i: usize| match sd.values.get(i) {
                Some(Value::Num(x)) => *x,
                _ => 0.0,
            };
            Some([v(0), v(1), v(2)])
        } else {
            None
        };
        let graph = sd.spec.graph;
        let Some(g) = &mut sd.graph else { return };
        let n = (GRAPH * scale).round() as u32;
        let key = format!("{:?} {} {:?} {n}", g.points, g.channel, levels);
        if g.drawn.as_deref() == Some(key.as_str()) {
            return;
        }
        let s = draw_graph(g, graph, levels, n);
        let _ = self.ui.update_image(g.image, &s);
        g.drawn = Some(key);
    }

    /// An event for the step dialog: whether it was one of its widgets'.
    pub(super) fn step_dialog_event(&mut self, e: &crate::ui::UiEvent) -> bool {
        let Some(sd) = &self.step_dialog else { return false };
        if e.widget == sd.dialog {
            if let UiEventKind::DialogClosed { result } = e.kind {
                self.step_dialog_closed(result);
                return true;
            }
            return false;
        }
        if Some(e.widget) == sd.preview_box && e.kind == UiEventKind::Changed {
            if let Some(sd) = &mut self.step_dialog {
                sd.last = None;
            }
            self.step_changed();
            return true;
        }
        if let Some(g) = &sd.graph {
            if Some(e.widget) == g.channel_button && e.kind == UiEventKind::Clicked {
                if let Some(g) = self.step_dialog.as_mut().and_then(|s| s.graph.as_mut()) {
                    g.channel = (g.channel + 1) % CURVE_CHANNELS.len();
                    if let Some(b) = g.channel_button {
                        let _ = self.ui.set_text(b, &format!("Channel: {}", CURVE_CHANNELS[g.channel]));
                    }
                }
                return true;
            }
        }
        let Some(i) = sd.widgets.iter().position(|(a, b)| *a == e.widget || *b == Some(e.widget)) else { return false };
        let (main, field) = sd.widgets[i];
        let f = sd.spec.fields[i];
        let mut v = sd.values[i].clone();
        match (f.kind, e.kind) {
            (Kind::Num { min, max, .. }, UiEventKind::Changed) if e.widget == main => {
                let x = self.ui.value(main).unwrap_or(0.0) as f64;
                v = Value::Num(x.clamp(min, max));
            }
            (Kind::Int { min, max, .. }, UiEventKind::Changed) if e.widget == main => {
                let x = self.ui.value(main).unwrap_or(0.0).round() as i64;
                v = Value::Int(x.clamp(min, max));
            }
            (Kind::Num { min, max, .. }, UiEventKind::Changed) if Some(e.widget) == field => {
                // a number as it is typed (a partial one waits)
                let t = self.ui.text(e.widget).unwrap_or("").trim().to_string();
                match t.parse::<f64>() {
                    Ok(x) if x.is_finite() => {
                        v = Value::Num(x);
                        let _ = self.ui.set_value(main, x.clamp(min, max) as f32);
                    }
                    _ => return true,
                }
            }
            (Kind::Int { min, max, .. }, UiEventKind::Changed) if Some(e.widget) == field => {
                let t = self.ui.text(e.widget).unwrap_or("").trim().to_string();
                match t.parse::<i64>() {
                    Ok(x) => {
                        v = Value::Int(x);
                        let _ = self.ui.set_value(main, x.clamp(min, max) as f32);
                    }
                    _ => return true,
                }
            }
            (Kind::Num { min, max, .. }, UiEventKind::Submitted) => {
                let t = field.and_then(|w| self.ui.text(w)).unwrap_or("").trim().to_string();
                if let Ok(x) = t.parse::<f64>() {
                    if x.is_finite() {
                        // typed numbers may go past the slider's range only within the step's own limits
                        v = Value::Num(x);
                        let _ = self.ui.set_value(main, x.clamp(min, max) as f32);
                    }
                }
            }
            (Kind::Int { min, max, .. }, UiEventKind::Submitted) => {
                let t = field.and_then(|w| self.ui.text(w)).unwrap_or("").trim().to_string();
                if let Ok(x) = t.parse::<i64>() {
                    v = Value::Int(x);
                    let _ = self.ui.set_value(main, x.clamp(min, max) as f32);
                }
            }
            (Kind::Bool(_), UiEventKind::Changed) => v = Value::Bool(self.ui.checked(main).unwrap_or(false)),
            (Kind::Choice(names), UiEventKind::Clicked) => {
                if let Value::Choice(c) = v {
                    let n = (c + 1) % names.len().max(1);
                    let _ = self.ui.set_text(main, names.get(n).copied().unwrap_or(""));
                    v = Value::Choice(n);
                }
            }
            _ => return true,
        }
        // the number field follows the slider
        if let (Some(t), true) = (field, e.widget == main) {
            let text = match &v {
                Value::Num(x) => shown(*x),
                Value::Int(x) => x.to_string(),
                _ => String::new(),
            };
            let _ = self.ui.set_text(t, &text);
        }
        if let Some(sd) = &mut self.step_dialog {
            sd.values[i] = v;
        }
        self.step_changed();
        true
    }

    /// The step dialog closed: OK applies (the preview's pixels, or the filter computed now) or ends the
    /// adjustment layer's step; Cancel puts everything back.
    fn step_dialog_closed(&mut self, result: u32) {
        // numbers typed but not entered count
        if result == 1 {
            self.sync_typed();
        }
        let Some(mut sd) = self.step_dialog.take() else { return };
        let preview = sd.preview.take();
        let step = sd.step();
        let r: Result<(), ImagingError> = match sd.target {
            Target::Filter { doc, layer, mask } => {
                if let Some(d) = self.doc_mut(doc) {
                    d.preview = None;
                    d.dirty = true;
                }
                if result != 1 {
                    if let Some(p) = &preview {
                        p.cancel();
                    }
                    Ok(())
                } else {
                    match step {
                        Err(e) => Err(e),
                        Ok(step) => {
                            let mut f = Filter::new(layer, Pipeline { steps: vec![step], ..Pipeline::default() });
                            f.mask = mask;
                            match self.doc_mut(doc) {
                                None => Ok(()),
                                Some(d) => {
                                    let usable = preview.as_ref().filter(|p| {
                                        p.filter() == &f
                                            && p.state() != PreviewState::Failed
                                            && p.state() != PreviewState::Cancelled
                                            && p.is_current(d.hist.document())
                                    });
                                    let r = match usable {
                                        Some(p) => {
                                            p.wait();
                                            d.hist.apply_preview(p)
                                        }
                                        None => d.hist.filter(f),
                                    };
                                    d.dirty = true;
                                    r
                                }
                            }
                        }
                    }
                }
            }
            Target::Layer { doc, .. } => match self.doc_mut(doc) {
                None => Ok(()),
                Some(d) => {
                    d.dirty = true;
                    if result == 1 {
                        d.hist.end()
                    } else {
                        d.hist.cancel()
                    }
                }
            },
        };
        if let Some(g) = &sd.graph {
            self.free_images.push(g.image);
        }
        let _ = self.ui.remove(sd.dialog);
        self.refresh_commands();
        if let Err(e) = r {
            self.error(sd.spec.title, &e.message);
        }
    }

    /// Takes the numbers typed in the step dialog's fields (entered or not) into its values.
    fn sync_typed(&mut self) {
        let Some(sd) = &self.step_dialog else { return };
        let mut changed = Vec::new();
        for (i, (f, (_, t))) in sd.spec.fields.iter().zip(&sd.widgets).enumerate() {
            let Some(t) = t else { continue };
            let text = self.ui.text(*t).unwrap_or("").trim();
            let v = match f.kind {
                Kind::Num { .. } => text.parse::<f64>().ok().filter(|x| x.is_finite()).map(Value::Num),
                Kind::Int { .. } => text.parse::<i64>().ok().map(Value::Int),
                _ => None,
            };
            if let Some(v) = v.filter(|v| *v != sd.values[i]) {
                changed.push((i, v));
            }
        }
        if let Some(sd) = &mut self.step_dialog {
            for (i, v) in changed {
                sd.values[i] = v;
            }
        }
        self.step_changed();
    }

    /// Whether (x, y) is on the step dialog's graph.
    pub(super) fn on_step_graph(&self, x: i32, y: i32) -> bool {
        let Some(g) = self.step_dialog.as_ref().and_then(|s| s.graph.as_ref()) else { return false };
        self.ui.rect(g.widget).is_some_and(|r| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h)
    }

    /// The pointer on Curves' graph: a press picks the nearest point (or adds one), moves drag it, a release
    /// ends; a point dragged well outside the graph (not an end point) is removed.
    pub(super) fn step_graph_pointer(&mut self, kind: u8, x: i32, y: i32) {
        let Some(sd) = &mut self.step_dialog else { return };
        if sd.spec.graph != Graph::Curves {
            return;
        }
        let Some(g) = &mut sd.graph else { return };
        let Some(r) = self.ui.rect(g.widget) else { return };
        let (w, h) = ((r.w - 1).max(1) as f32, (r.h - 1).max(1) as f32);
        let px = ((x - r.x) as f32 / w).clamp(0.0, 1.0);
        let py = (1.0 - (y - r.y) as f32 / h).clamp(0.0, 1.0);
        let outside = y < r.y - r.h / 8 || y > r.y + r.h + r.h / 8;
        let pts = &mut g.points[g.channel];
        let reach = 8.0 * self.ui.scale();
        match kind {
            0 => {
                let near = pts
                    .iter()
                    .enumerate()
                    .map(|(i, p)| (i, ((p[0] - px) * w).hypot((p[1] - py) * h)))
                    .filter(|&(_, d)| d <= reach)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i);
                g.drag = match near {
                    Some(i) => Some(i),
                    None => {
                        let i = pts.partition_point(|p| p[0] < px);
                        let clash = pts.get(i).is_some_and(|p| (p[0] - px).abs() < 1.0 / 255.0)
                            || i.checked_sub(1)
                                .and_then(|j| pts.get(j))
                                .is_some_and(|p| (p[0] - px).abs() < 1.0 / 255.0);
                        if clash {
                            None
                        } else {
                            pts.insert(i, [px, py]);
                            Some(i)
                        }
                    }
                };
            }
            1 => {
                let Some(i) = g.drag else { return };
                let n = pts.len();
                if outside && i > 0 && i + 1 < n && n > 2 {
                    pts.remove(i);
                    g.drag = None;
                } else if let Some(i) = g.drag {
                    let lo = if i == 0 { 0.0 } else { pts[i - 1][0] + 1.0 / 255.0 };
                    let hi = if i + 1 == n { 1.0 } else { pts[i + 1][0] - 1.0 / 255.0 };
                    let nx = if lo <= hi { px.clamp(lo, hi) } else { pts[i][0] };
                    pts[i] = [nx, py];
                }
            }
            _ => g.drag = None,
        }
        self.step_changed();
    }

    /// Whether the step dialog's preview is still computing.
    pub(super) fn step_previewing(&self) -> bool {
        self.step_dialog
            .as_ref()
            .and_then(|s| s.preview.as_ref().filter(|_| !s.shown_done))
            .is_some_and(|p| p.state() == PreviewState::Running || p.state() == PreviewState::Done)
    }

    /// Whether the curve's point is being dragged.
    pub(super) fn step_graph_dragging(&self) -> bool {
        self.step_dialog.as_ref().and_then(|s| s.graph.as_ref()).is_some_and(|g| g.drag.is_some())
    }

    /// The open step dialog's widgets, for tests and scripts: the dialog, each field's slider (or check box or
    /// choice button) and number field, the preview check box and the status line.
    pub(super) fn step_dialog_parts(&self) -> Option<StepParts> {
        let sd = self.step_dialog.as_ref()?;
        Some((sd.dialog, sd.widgets.clone(), sd.preview_box, sd.status))
    }

    /// The text of the step the adjustment or filter dialog open makes (`{"levels": {...}}`), if one is open.
    pub fn step_dialog_text(&self) -> Option<String> {
        self.step_dialog.as_ref().map(StepDialog::text)
    }

    /// The open step dialog's field keys, in order.
    pub(super) fn step_dialog_fields(&self) -> Vec<&'static str> {
        self.step_dialog.as_ref().map_or(Vec::new(), |s| s.spec.fields.iter().map(|f| f.key).collect())
    }

    /// The open step dialog's graph, or its channel button.
    pub(super) fn step_graph_widget(&self, channel: bool) -> Option<WidgetId> {
        let g = self.step_dialog.as_ref()?.graph.as_ref()?;
        if channel {
            g.channel_button
        } else {
            Some(g.widget)
        }
    }
}

/// The canvas rectangle a document's view shows (a little more, so blurs near the edges have their
/// neighbours), or `None` when it shows nothing yet.
fn visible_rect(d: &super::Doc) -> Option<Rect> {
    let v = &d.view;
    let (w, h) = v.size();
    if w == 0 || h == 0 {
        return None;
    }
    let s = v.scale();
    let corners = [(0.0, 0.0), (w as f64 / s, 0.0), (w as f64 / s, h as f64 / s), (0.0, h as f64 / s)]
        .map(|(x, y)| v.to_canvas(x, y));
    let x0 = corners.iter().map(|c| c.0).fold(f64::INFINITY, f64::min).floor();
    let y0 = corners.iter().map(|c| c.1).fold(f64::INFINITY, f64::min).floor();
    let x1 = corners.iter().map(|c| c.0).fold(f64::NEG_INFINITY, f64::max).ceil();
    let y1 = corners.iter().map(|c| c.1).fold(f64::NEG_INFINITY, f64::max).ceil();
    let doc = d.hist.document();
    let (cw, ch) = (doc.width() as f64, doc.height() as f64);
    let (x0, y0, x1, y1) = (x0.max(0.0), y0.max(0.0), x1.min(cw), y1.min(ch));
    if !(x1 > x0 && y1 > y0) {
        return None;
    }
    Some(Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 })
}
