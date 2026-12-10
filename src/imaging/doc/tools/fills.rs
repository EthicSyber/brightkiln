//! The eyedropper, the paint bucket, the gradient (a session drawn in a step held open, its ends draggable) and
//! the text tool.

use super::{state_of, Gesture, GradientStops, Moved, TextFor, Tool, ToolCursor, ToolEvent, Tools};
use crate::actions::Mods;
use crate::imaging::doc::{
    Command, Content, Document, Fill, Gradient, HandleKind, History, Layer, LayerId, Overlay, OverlayLine, Sample,
    TextFrame, TextLayer, TextLayerFont, View,
};
use crate::imaging::resample::Affine;
use crate::imaging::{Depth, ImagingError};
use crate::text::{DecorationLine, Family, FontStyle, FontWeight, Style};

/// The gradient's line (the bounds' colour).
const LINE: OverlayLine = OverlayLine::Solid([0, 160, 255, 255]);

/// A gradient under way.
#[derive(Clone, Debug)]
pub(super) struct Grad {
    id: LayerId,
    mask: bool,
    /// Canvas points.
    start: (f64, f64),
    end: (f64, f64),
    /// Whether its step is open (it is drawn).
    pub(super) open: bool,
    pub(super) drag: Option<GradDrag>,
    before: (u64, u64, u32, u32),
}

/// What a press on a gradient drags.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grip {
    /// A new gradient: its end.
    New,
    /// Its start.
    Start,
    /// Its end.
    Finish,
}

#[derive(Clone, Debug)]
pub(super) struct GradDrag {
    pub(super) pointer: u32,
    which: Grip,
    /// Logical place of the press.
    press: (f64, f64),
    dragged: bool,
    /// The ends when the drag began.
    ends0: ((f64, f64), (f64, f64)),
}

/// Codes at a depth for a straight colour.
fn codes(c: [f32; 4], depth: Depth) -> [u16; 4] {
    let top = if depth == Depth::U16 { 65535.0 } else { 255.0 };
    c.map(|v| (v.clamp(0.0, 1.0) * top).round() as u16)
}

impl Tools {
    // ------------------------------------------------------------------ eyedropper

    pub(super) fn pick_down(&mut self, hist: &mut History, view: &mut View, pointer: u32, p: (f64, f64)) {
        if !self.settings.options.eyedropper.merged && self.layer.and_then(|id| hist.document().layer(id)).is_none() {
            self.events.push_back(ToolEvent::Refused("no layer to pick from".into()));
            return;
        }
        // Alt picks the background colour, unless Alt is what holds the eyedropper
        let held = matches!(self.temp, Some((_, super::Hold::Alt, _)));
        let background = !held && self.mods.contains(Mods::ALT);
        self.gesture = Some(Gesture::Pick { pointer, background });
        self.pick_at(hist, view, p);
    }

    /// Picks at logical point `p`: a [`ToolEvent::ColorPicked`] when the colour changes.
    pub(super) fn pick_at(&mut self, hist: &History, view: &View, p: (f64, f64)) {
        let Some(Gesture::Pick { background, .. }) = self.gesture else { return };
        let Some(k) = self.picked(hist, view, p) else { return };
        let depth = hist.document().depth();
        let top = if depth == Depth::U16 { 65535.0 } else { 255.0 };
        let exact = k.map(|v| v as f32 / top);
        let slot = usize::from(background);
        if self.colors[slot] != exact {
            self.colors[slot] = exact;
            self.events.push_back(ToolEvent::ColorPicked { color: k, background });
        }
    }

    /// The colour the eyedropper's options pick at logical point `p`, as codes at the document's depth (none off
    /// the canvas, or without a layer to pick from).
    fn picked(&self, hist: &History, view: &View, p: (f64, f64)) -> Option<[u16; 4]> {
        let doc = hist.document();
        let c = view.to_canvas(p.0, p.1);
        let (x, y) = (c.0.floor(), c.1.floor());
        if !(x >= 0.0 && y >= 0.0 && x < doc.width() as f64 && y < doc.height() as f64) {
            return None;
        }
        let o = &self.settings.options.eyedropper;
        let sample = if o.merged { Sample::Merged } else { Sample::Layer(self.layer?) };
        let col = doc.pick(x as i32, y as i32, (o.size.max(1) - 1) / 2, sample).ok()?;
        Some(codes(col, doc.depth()))
    }

    /// The press of [`Tools::sample_once`]: the colour under it for the app.
    pub(super) fn sample_press(&mut self, hist: &History, view: &View, p: (f64, f64)) {
        self.sampling = false;
        match self.picked(hist, view, p) {
            Some(k) => self.events.push_back(ToolEvent::Sampled(k)),
            None => self.events.push_back(ToolEvent::Refused("no colour to sample there".into())),
        }
    }

    /// Makes the next press of the primary button on the view sample a colour for the app instead of doing what
    /// the tool does (0.34: a colour panel's eyedropper button): [`ToolEvent::Sampled`] gives it as codes at the
    /// document's depth, picked as [`EyedropperOptions`](super::EyedropperOptions) say, and the foreground colour
    /// stays as it is (a press off the canvas gives [`ToolEvent::Refused`]). The cursor is the eyedropper's until
    /// then; Escape or [`Tools::cancel`] stops it. A gesture under way is finished first.
    pub fn sample_once(&mut self, hist: &mut History, view: &mut View) {
        self.finish(hist, view);
        self.sampling = true;
        self.refresh(hist, view);
    }

    /// Whether the next press samples a colour for the app ([`Tools::sample_once`]).
    pub fn sampling(&self) -> bool {
        self.sampling
    }

    // ------------------------------------------------------------------ paint bucket

    pub(super) fn fill_click(&mut self, hist: &mut History, view: &mut View, p: (f64, f64)) {
        let id = match self.paint_target(hist.document()) {
            Ok(id) => id,
            Err(e) => {
                self.events.push_back(ToolEvent::Refused(e));
                return;
            }
        };
        let c = view.to_canvas(p.0, p.1);
        let doc = hist.document();
        let (x, y) = (c.0.floor(), c.1.floor());
        if !(x >= 0.0 && y >= 0.0 && x < doc.width() as f64 && y < doc.height() as f64) {
            return;
        }
        let o = &self.settings.options.fill;
        let mut f = Fill::new(id, x as i32, y as i32, self.colors[0]);
        f.mask = self.mask;
        f.tolerance = o.tolerance;
        f.contiguous = o.contiguous;
        f.diagonal = o.diagonal;
        f.sample = if o.merged { Some(Sample::Merged) } else { None };
        f.opacity = o.opacity;
        f.blend = o.blend;
        self.change(hist, "fill", |h| h.apply(Command::Fill(f)).map(|_| ()));
    }

    // ------------------------------------------------------------------ gradient

    pub(super) fn grad_down(&mut self, hist: &mut History, view: &mut View, pointer: u32, p: (f64, f64)) {
        let reach = self.settings.options.general.handle_hit;
        if let Some(Gesture::Gradient(g)) = self.gesture.as_mut() {
            if g.open {
                let near = |c: (f64, f64)| {
                    let s = view.to_screen(c.0, c.1);
                    (s.0 - p.0).hypot(s.1 - p.1)
                };
                let (ds, de) = (near(g.start), near(g.end));
                let which = if de <= reach && de <= ds {
                    Some(Grip::Finish)
                } else if ds <= reach {
                    Some(Grip::Start)
                } else {
                    None
                };
                if let Some(which) = which {
                    g.drag = Some(GradDrag { pointer, which, press: p, dragged: false, ends0: (g.start, g.end) });
                    return;
                }
            }
            // a press away from the ends keeps the gradient and starts a new one
            if let Some(Gesture::Gradient(g)) = self.gesture.take() {
                self.grad_commit(hist, *g);
            }
            if self.active_tool() != Tool::Gradient {
                return;
            }
        }
        let id = match self.paint_target(hist.document()) {
            Ok(id) => id,
            Err(e) => {
                self.events.push_back(ToolEvent::Refused(e));
                return;
            }
        };
        let c = view.to_canvas(p.0, p.1);
        self.gesture = Some(Gesture::Gradient(Box::new(Grad {
            id,
            mask: self.mask,
            start: c,
            end: c,
            open: false,
            drag: Some(GradDrag { pointer, which: Grip::New, press: p, dragged: false, ends0: (c, c) }),
            before: state_of(hist.document()),
        })));
    }

    pub(super) fn grad_drag(&mut self, hist: &mut History, view: &mut View, p: (f64, f64)) {
        let threshold = self.settings.options.general.drag_threshold;
        let snap = self.mods.contains(Mods::SHIFT).then_some(self.settings.options.general.snap_angle);
        let Some(Gesture::Gradient(g)) = self.gesture.as_mut() else { return };
        let Some(d) = g.drag.as_mut() else { return };
        if !d.dragged {
            if (p.0 - d.press.0).hypot(p.1 - d.press.1) < threshold {
                return;
            }
            d.dragged = true;
        }
        // the end dragged, its angle about the other snapped on the screen with Shift
        let fixed = if d.which == Grip::Start { g.end } else { g.start };
        let mut q = p;
        if let Some(step) = snap {
            let f = view.to_screen(fixed.0, fixed.1);
            let (dx, dy) = (p.0 - f.0, p.1 - f.1);
            let len = dx.hypot(dy);
            let a = (dy.atan2(dx).to_degrees() / step).round() * step;
            q = (f.0 + len * a.to_radians().cos(), f.1 + len * a.to_radians().sin());
        }
        let c = view.to_canvas(q.0, q.1);
        if d.which == Grip::Start {
            g.start = c;
        } else {
            g.end = c;
        }
        self.redraw(hist);
    }

    /// Draws the gradient again from the step's start, as the ends and options are now.
    fn redraw(&mut self, hist: &mut History) {
        let o = self.settings.options.gradient.clone();
        let (fg, bg) = (self.colors[0], self.colors[1]);
        let Some(Gesture::Gradient(g)) = self.gesture.as_mut() else { return };
        if g.open {
            let _ = hist.cancel();
            g.open = false;
        }
        if g.start == g.end {
            return;
        }
        let mut a = fg;
        let mut b = match o.stops {
            GradientStops::ForeClear => [fg[0], fg[1], fg[2], 0.0],
            _ => bg,
        };
        if o.reverse {
            std::mem::swap(&mut a, &mut b);
        }
        let f32p = |c: (f64, f64)| [c.0.clamp(-1e9, 1e9) as f32, c.1.clamp(-1e9, 1e9) as f32];
        let mut gr = Gradient::new(g.id, o.kind, f32p(g.start), f32p(g.end), vec![(0.0, a), (1.0, b)]);
        gr.mask = g.mask;
        gr.spread = o.spread;
        gr.opacity = o.opacity;
        gr.blend = o.blend;
        hist.begin("gradient");
        match hist.apply(Command::Gradient(gr)) {
            Ok(_) => g.open = true,
            Err(e) => {
                let _ = hist.cancel();
                self.gesture = None;
                self.events.push_back(ToolEvent::Refused(e.to_string()));
            }
        }
    }

    /// Draws an open gradient again (after its colours or options changed).
    pub(super) fn regrad(&mut self, hist: &mut History) {
        if matches!(&self.gesture, Some(Gesture::Gradient(g)) if g.open) {
            self.redraw(hist);
        }
    }

    /// The drag on a gradient ended: it stays open when drawn.
    pub(super) fn grad_up(&mut self) {
        if let Some(Gesture::Gradient(g)) = self.gesture.as_mut() {
            g.drag = None;
            if !g.open {
                self.gesture = None;
            }
        }
    }

    /// An interrupted drag: a new gradient is dropped, an end goes back where it was.
    pub(super) fn grad_undrag(&mut self, hist: &mut History) {
        let Some(Gesture::Gradient(g)) = self.gesture.as_mut() else { return };
        let Some(d) = g.drag.take() else { return };
        if d.which == Grip::New {
            if g.open {
                let _ = hist.cancel();
            }
            self.gesture = None;
            return;
        }
        (g.start, g.end) = d.ends0;
        self.redraw(hist);
    }

    /// Keeps the gradient: its step ends.
    pub(super) fn grad_commit(&mut self, hist: &mut History, g: Grad) {
        if g.open {
            let _ = hist.end();
            if state_of(hist.document()) != g.before {
                self.events.push_back(ToolEvent::StepMade("gradient".into()));
            }
        }
    }

    pub(super) fn grad_overlay(&self, view: &View) -> Option<Vec<Overlay>> {
        let Some(Gesture::Gradient(g)) = &self.gesture else { return None };
        if g.start == g.end {
            return Some(Vec::new());
        }
        let hot = self.grad_hot(view);
        Some(vec![
            Overlay::Path { points: vec![g.start, g.end], closed: false, line: LINE },
            Overlay::Handle { x: g.start.0, y: g.start.1, kind: HandleKind::Round, hot: hot == Some(Grip::Start) },
            Overlay::Handle {
                x: g.end.0,
                y: g.end.1,
                kind: HandleKind::Round,
                hot: matches!(hot, Some(Grip::Finish | Grip::New)),
            },
        ])
    }

    /// The end dragged, or the one under the pointer.
    fn grad_hot(&self, view: &View) -> Option<Grip> {
        let Some(Gesture::Gradient(g)) = &self.gesture else { return None };
        if let Some(d) = &g.drag {
            return Some(d.which);
        }
        let h = self.hover?;
        let reach = self.settings.options.general.handle_hit;
        let near = |c: (f64, f64)| {
            let s = view.to_screen(c.0, c.1);
            (s.0 - h.0).hypot(s.1 - h.1)
        };
        let (ds, de) = (near(g.start), near(g.end));
        if de <= reach && de <= ds {
            Some(Grip::Finish)
        } else if ds <= reach {
            Some(Grip::Start)
        } else {
            None
        }
    }

    pub(super) fn grad_cursor(&self, view: &View) -> ToolCursor {
        match self.grad_hot(view) {
            Some(Grip::Start | Grip::Finish) => ToolCursor::Move,
            _ => ToolCursor::Crosshair,
        }
    }

    /// The ends of a gradient under way (canvas points), for tests and apps.
    pub fn gradient_ends(&self) -> Option<((f64, f64), (f64, f64))> {
        match &self.gesture {
            Some(Gesture::Gradient(g)) => Some((g.start, g.end)),
            _ => None,
        }
    }

    // ------------------------------------------------------------------ text

    pub(super) fn text_down(&mut self, hist: &mut History, view: &mut View, pointer: u32, p: (f64, f64)) {
        let c = view.to_canvas(p.0, p.1);
        let doc = hist.document();
        let Some(id) = text_at(doc, c) else {
            self.gesture = Some(Gesture::TextBox { pointer, press: p, a: c, b: c, dragged: false });
            return;
        };
        if self.layer != Some(id) {
            self.layer = Some(id);
            self.events.push_back(ToolEvent::LayerChosen(id));
        }
        let locked = doc.layer(id).is_some_and(|l| l.locked);
        if locked {
            // a locked text layer is not moved; its text can still be asked for (setting it is refused)
            self.text_wanted(hist, Some(id), c);
            return;
        }
        self.gesture = Some(Gesture::Moving {
            pointer,
            press: p,
            start: c,
            what: Moved::Layer(id),
            delta: (0, 0),
            open: false,
            dragged: false,
            before: state_of(doc),
            text: true,
            span: None,
        });
    }

    /// The text tool dragged away from text layers: the box follows the pointer.
    pub(super) fn text_box_drag(&mut self, _hist: &History, view: &View, p: (f64, f64)) {
        let threshold = self.settings.options.general.drag_threshold;
        let c = view.to_canvas(p.0, p.1);
        if let Some(Gesture::TextBox { press, b, dragged, .. }) = self.gesture.as_mut() {
            if !*dragged && (p.0 - press.0).hypot(p.1 - press.1) >= threshold {
                *dragged = true;
            }
            *b = c;
        }
    }

    /// The text tool released away from text layers: point text at the press, or area text in the box dragged
    /// (at least a pixel each way).
    pub(super) fn text_box_up(&mut self, hist: &History, a: (f64, f64), b: (f64, f64), dragged: bool) {
        let (x0, y0, x1, y1) = super::select::text_box(a, b);
        if dragged && x1 - x0 >= 1.0 && y1 - y0 >= 1.0 {
            self.text_for = Some(TextFor::NewArea((x0, y0, x1 - x0, y1 - y0)));
            self.events.push_back(ToolEvent::TextWanted { layer: None, at: (x0, y0), text: String::new() });
        } else {
            self.text_wanted(hist, None, a);
        }
    }

    /// Asks the app for text: for the text layer `layer`, or a new one at canvas point `at`.
    pub(super) fn text_wanted(&mut self, hist: &History, layer: Option<LayerId>, at: (f64, f64)) {
        let text = layer
            .and_then(|id| hist.document().layer(id))
            .and_then(|l| match &l.content {
                Content::Text(t) => Some(t.text.text().to_string()),
                _ => None,
            })
            .unwrap_or_default();
        self.text_for = Some(match layer {
            Some(id) => TextFor::Layer(id),
            None => TextFor::New(at),
        });
        self.events.push_back(ToolEvent::TextWanted { layer, at, text });
    }

    /// A new text layer of `text` as the text tool's options and the foreground colour set it: point text with its
    /// origin on the pixel corner nearest `at`, or area text in a box.
    fn new_text(&self, doc: &Document, text: &str, target: TextFor) -> TextLayer {
        let o = &self.settings.options.text;
        let mut t = TextLayer::new(text);
        if !o.family.is_empty() {
            if let Some(f) = doc_font(doc, &o.family) {
                t.fonts = vec![f];
            }
        }
        let mut root = Style::new().size_px(o.size as f32).color(self.colors[0]);
        if let Some(f) = t.fonts.first() {
            root = root.families(vec![Family::Named(f.family.clone())]);
        }
        if o.bold {
            root = root.weight(FontWeight::bold());
        }
        if o.italic {
            root = root.style(FontStyle::Italic);
        }
        if o.underline {
            root = root.decoration(DecorationLine::underline());
        }
        t.text.set_root(root);
        if o.line_spacing != 1.0 {
            t.set_line_spacing(o.line_spacing);
        }
        t.align = o.align;
        t.antialias = o.antialias;
        let r = |v: f64| v.clamp(-1e9, 1e9).round();
        match target {
            TextFor::NewArea((x, y, w, h)) => {
                t.frame = TextFrame::Area { width: w, height: Some(h) };
                t.placement = Affine::translate(r(x), r(y));
            }
            TextFor::New(at) => t.placement = Affine::translate(r(at.0), r(at.1)),
            TextFor::Layer(_) => {}
        }
        t
    }

    /// Gives the text the last [`ToolEvent::TextWanted`] asked for: a new text layer (one step, `"add text"`; set
    /// with the text options and the foreground colour, above the current layer, and made the current layer), or
    /// the text layer's new text (`"edit text"`). Empty text makes no new layer. Later calls change the same layer.
    /// Fails, changing nothing, when no text is wanted, for a text the layer cannot hold (control characters other
    /// than `\n`), or when the layer is gone, locked or no longer text; a gesture under way is finished first.
    pub fn set_text(&mut self, hist: &mut History, view: &mut View, text: &str) -> Result<(), ImagingError> {
        self.finish(hist, view);
        let r = self.put_text(hist, text);
        self.refresh(hist, view);
        r
    }

    fn put_text(&mut self, hist: &mut History, text: &str) -> Result<(), ImagingError> {
        let Some(target) = self.text_for else { return Err(ImagingError::invalid("no text is wanted")) };
        match target {
            TextFor::New(_) | TextFor::NewArea(_) => {
                if text.is_empty() {
                    return Ok(());
                }
                let t = self.new_text(hist.document(), text, target);
                t.check()?;
                let name: String = text.lines().next().unwrap_or("").chars().take(32).collect();
                let doc = hist.document();
                let (parent, index) = match self.layer.and_then(|id| doc.location(id)) {
                    Some((parent, i)) => (parent, i + 1),
                    None => (None, doc.layers().len()),
                };
                let before = state_of(doc);
                let id = hist.insert(parent, index, Layer::text(if name.is_empty() { "text" } else { &name }, t))?;
                if state_of(hist.document()) != before {
                    self.events.push_back(ToolEvent::StepMade("add text".into()));
                }
                self.layer = Some(id);
                self.events.push_back(ToolEvent::LayerChosen(id));
                self.text_for = Some(TextFor::Layer(id));
                Ok(())
            }
            TextFor::Layer(id) => {
                let Some(Content::Text(old)) = hist.document().layer(id).map(|l| &l.content) else {
                    return Err(ImagingError::invalid(format!("layer {} is not a text layer", id.0)));
                };
                if old.text.text() == text {
                    return Ok(());
                }
                let mut t = old.clone();
                t.set_plain_text(text);
                t.check()?;
                hist.set_text(id, t)?;
                self.events.push_back(ToolEvent::StepMade("edit text".into()));
                Ok(())
            }
        }
    }
}

/// The topmost visible text layer whose drawn box holds canvas point `c`.
fn text_at(doc: &Document, c: (f64, f64)) -> Option<LayerId> {
    fn walk(v: &[Layer], c: (f64, f64)) -> Option<LayerId> {
        for l in v.iter().rev() {
            if !l.visible {
                continue;
            }
            match &l.content {
                Content::Group { children, .. } => {
                    if let Some(id) = walk(children, c) {
                        return Some(id);
                    }
                }
                Content::Text(_) => {
                    if let Some((r, x, y)) = l.content.placed() {
                        let (u, v) = (c.0 - x as f64, c.1 - y as f64);
                        if u >= 0.0 && v >= 0.0 && u < r.width() as f64 && v < r.height() as f64 {
                            return Some(l.id());
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }
    walk(doc.layers(), c)
}

/// The font of the document's text layers under `family` (ASCII case-insensitively), the first found.
fn doc_font(doc: &Document, family: &str) -> Option<TextLayerFont> {
    fn walk(v: &[Layer], family: &str) -> Option<TextLayerFont> {
        for l in v {
            if let Content::Text(t) = &l.content {
                if let Some(f) = t.fonts.iter().find(|f| f.family.eq_ignore_ascii_case(family)) {
                    return Some(f.clone());
                }
            }
            if let Some(f) = walk(l.children(), family) {
                return Some(f);
            }
        }
        None
    }
    walk(doc.layers(), family)
}
