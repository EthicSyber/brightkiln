//! The move tool: layers, what is selected of them, the selection's outline, guides, arrow nudges.

use super::{state_of, Gesture, Moved, Tool, ToolEvent, Tools};
use crate::actions::Mods;
use crate::imaging::doc::{Combine, Content, Document, Guide, History, Layer, LayerId, Parts, SelectOp, View};
use crate::imaging::ImagingError;

impl Tools {
    pub(super) fn move_down(&mut self, hist: &mut History, view: &mut View, pointer: u32, p: (f64, f64)) {
        if let Some(index) = self.guide_at(view, p) {
            let old = view.guides()[index];
            self.gesture = Some(Gesture::Guide { pointer, index, old });
            return;
        }
        let c = view.to_canvas(p.0, p.1);
        let doc = hist.document();
        if self.settings.options.moving.auto_select {
            if let Some(id) = pick_layer(doc, c, self.settings.options.moving.groups) {
                if self.layer != Some(id) {
                    self.layer = Some(id);
                    self.events.push_back(ToolEvent::LayerChosen(id));
                }
            }
        }
        let Some(l) = self.layer.and_then(|id| doc.layer(id)) else {
            self.events.push_back(ToolEvent::Refused("no layer to move".into()));
            return;
        };
        if l.locked {
            self.events.push_back(ToolEvent::Refused("the layer is locked".into()));
            return;
        }
        let what = what_moves(doc, l);
        self.gesture = Some(Gesture::Moving {
            pointer,
            press: p,
            start: c,
            what,
            delta: (0, 0),
            open: false,
            dragged: false,
            before: state_of(doc),
            text: false,
        });
    }

    pub(super) fn move_drag(&mut self, hist: &mut History, view: &mut View, p: (f64, f64)) {
        let threshold = self.settings.options.general.drag_threshold;
        let shift = self.mods.contains(Mods::SHIFT);
        let Some(Gesture::Moving { press, start, what, delta, open, dragged, .. }) = self.gesture.as_mut() else {
            return;
        };
        if !*dragged {
            if (p.0 - press.0).hypot(p.1 - press.1) < threshold {
                return;
            }
            *dragged = true;
        }
        let c = view.to_canvas(p.0, p.1);
        let (mut dx, mut dy) = (c.0 - start.0, c.1 - start.1);
        if shift {
            // along an axis, or a diagonal
            if dx.abs() > 2.0 * dy.abs() {
                dy = 0.0;
            } else if dy.abs() > 2.0 * dx.abs() {
                dx = 0.0;
            } else {
                let m = (dx.abs() + dy.abs()) / 2.0;
                (dx, dy) = (m.copysign(dx), m.copysign(dy));
            }
        }
        let r = |v: f64| v.round().clamp(-1e9, 1e9) as i32;
        let d = (r(dx), r(dy));
        if d == *delta {
            return;
        }
        // the move again from the gesture's start, in a step held open
        if *open {
            let _ = hist.cancel();
            *open = false;
        }
        *delta = d;
        if d == (0, 0) {
            return;
        }
        let what = *what;
        hist.begin(name_of(what));
        match apply(hist, what, d.0, d.1) {
            Ok(()) => {
                if let Some(Gesture::Moving { open, .. }) = self.gesture.as_mut() {
                    *open = true;
                }
            }
            Err(e) => {
                let _ = hist.cancel();
                self.gesture = None;
                self.events.push_back(ToolEvent::Refused(e.to_string()));
            }
        }
    }

    pub(super) fn move_up(&mut self, hist: &mut History, g: Gesture) {
        let Gesture::Moving { start, what, open, dragged, before, text, .. } = g else { return };
        if text && !dragged {
            // the text tool's click on a text layer: its text is wanted
            if let Moved::Layer(id) = what {
                self.text_wanted(hist, Some(id), start);
            }
            return;
        }
        if open {
            let _ = hist.end();
            if state_of(hist.document()) != before {
                self.events.push_back(ToolEvent::StepMade(name_of(what).to_string()));
            }
        } else if !dragged && what == Moved::Outline {
            // a click inside the selection: the wand selects anew, the others deselect
            if self.active_tool() == Tool::Wand {
                self.wand(hist, start, Combine::Replace);
            } else {
                self.click_off(hist, Combine::Replace);
            }
        }
    }

    /// Arrow keys: the current layer (or what is selected of it) with the move tool, the outline with a selection
    /// tool.
    pub(super) fn nudge(&mut self, hist: &mut History, dx: i32, dy: i32) {
        let doc = hist.document();
        let what = match self.active_tool() {
            Tool::Move => {
                let Some(l) = self.layer.and_then(|id| doc.layer(id)) else {
                    self.events.push_back(ToolEvent::Refused("no layer to move".into()));
                    return;
                };
                if l.locked {
                    self.events.push_back(ToolEvent::Refused("the layer is locked".into()));
                    return;
                }
                what_moves(doc, l)
            }
            Tool::Marquee | Tool::Lasso | Tool::Wand if doc.selection().is_some() => Moved::Outline,
            _ => return,
        };
        self.change(hist, name_of(what), |h| apply(h, what, dx, dy));
    }

    /// The guide within reach of logical point `p`, the nearest (the last given when two are as near).
    pub(super) fn guide_at(&self, view: &View, p: (f64, f64)) -> Option<usize> {
        let reach = self.settings.options.general.guide_hit;
        let mut best: Option<(f64, usize)> = None;
        for (i, g) in view.guides().iter().enumerate() {
            // the guide's line on the screen, through two of its points
            let (a, b) = match *g {
                Guide::Vertical(x) => ((x, 0.0), (x, 1.0)),
                Guide::Horizontal(y) => ((0.0, y), (1.0, y)),
            };
            let (a, b) = (view.to_screen(a.0, a.1), view.to_screen(b.0, b.1));
            let (ux, uy) = (b.0 - a.0, b.1 - a.1);
            let len = ux.hypot(uy);
            if len == 0.0 || !len.is_finite() {
                continue;
            }
            let d = ((p.0 - a.0) * uy - (p.1 - a.1) * ux).abs() / len;
            if d <= reach && best.is_none_or(|(bd, _)| d <= bd) {
                best = Some((d, i));
            }
        }
        best.map(|(_, i)| i)
    }

    pub(super) fn guide_drag(&mut self, view: &mut View, p: (f64, f64)) {
        let Some(Gesture::Guide { index, old, .. }) = &self.gesture else { return };
        let c = view.to_canvas(p.0, p.1);
        let new = match old {
            Guide::Vertical(_) => Guide::Vertical(c.0.round()),
            Guide::Horizontal(_) => Guide::Horizontal(c.1.round()),
        };
        let mut g = view.guides().to_vec();
        if let Some(slot) = g.get_mut(*index) {
            if *slot != new {
                *slot = new;
                if view.set_guides(g).is_ok() {
                    self.events.push_back(ToolEvent::GuidesChanged);
                }
            }
        }
    }

    pub(super) fn guide_up(&mut self, view: &mut View, g: Gesture) {
        let Gesture::Guide { index, .. } = g else { return };
        let (w, h) = view.size();
        let (w, h) = (w as f64 / view.scale(), h as f64 / view.scale());
        let outside = self.hover.is_none_or(|p| p.0 < 0.0 || p.1 < 0.0 || p.0 >= w || p.1 >= h);
        if outside {
            // a guide dropped off the view goes away
            let mut v = view.guides().to_vec();
            if index < v.len() {
                v.remove(index);
                if view.set_guides(v).is_ok() {
                    self.events.push_back(ToolEvent::GuidesChanged);
                }
            }
        }
    }
}

/// What the move tool moves of a layer: what is selected of a pixel layer when something is selected, else the
/// layer.
fn what_moves(doc: &Document, l: &Layer) -> Moved {
    if doc.selection().is_some() && matches!(l.content, Content::Pixels { .. }) {
        Moved::Selected(l.id())
    } else {
        Moved::Layer(l.id())
    }
}

fn name_of(what: Moved) -> &'static str {
    match what {
        Moved::Layer(_) => "move",
        Moved::Selected(_) => "move selected",
        Moved::Outline => "move selection",
    }
}

fn apply(h: &mut History, what: Moved, dx: i32, dy: i32) -> Result<(), ImagingError> {
    match what {
        Moved::Layer(id) => h.translate(id, dx, dy, Parts::Both),
        Moved::Selected(id) => h.move_selected(id, false, dx, dy),
        Moved::Outline => h.select(SelectOp::Translate { dx, dy }, Combine::Replace),
    }
}

/// The topmost visible layer showing a pixel (alpha above 0, under its mask) at canvas point `c`; with `groups`
/// the outermost group holding it instead.
pub(super) fn pick_layer(doc: &Document, c: (f64, f64), groups: bool) -> Option<LayerId> {
    let (x, y) = (c.0.floor(), c.1.floor());
    if !(x.abs() < 1e9 && y.abs() < 1e9) {
        return None;
    }
    let (x, y) = (x as i64, y as i64);
    for l in doc.layers().iter().rev() {
        if let Some(hit) = shows(l, x, y) {
            return Some(if groups && matches!(l.content, Content::Group { .. }) { l.id() } else { hit });
        }
    }
    None
}

/// The layer of `l`'s subtree (`l` itself, or one inside it) showing a pixel at `(x, y)`.
fn shows(l: &Layer, x: i64, y: i64) -> Option<LayerId> {
    if !l.visible || l.opacity <= 0.0 {
        return None;
    }
    if let Some(m) = l.mask.as_ref().filter(|m| m.enabled) {
        let (u, v) = (x - m.x as i64, y - m.y as i64);
        let inside = u >= 0 && v >= 0 && u < m.raster.width() as i64 && v < m.raster.height() as i64;
        let cov = if inside {
            m.raster.get_pixel(u as u32, v as u32).map_or(0.0, |p| p[0])
        } else if m.reveal_outside {
            1.0
        } else {
            0.0
        };
        if cov <= 0.0 {
            return None;
        }
    }
    match &l.content {
        Content::Group { children, .. } => children.iter().rev().find_map(|c| shows(c, x, y)),
        Content::Adjustment(_) => None,
        other => {
            let (r, ox, oy) = other.placed()?;
            let (u, v) = (x - ox as i64, y - oy as i64);
            if u < 0 || v < 0 || u >= r.width() as i64 || v >= r.height() as i64 {
                return None;
            }
            r.get_pixel(u as u32, v as u32).filter(|p| p[3] > 0.0).map(|_| l.id())
        }
    }
}
