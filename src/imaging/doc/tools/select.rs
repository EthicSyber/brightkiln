//! The selection tools: marquee, lasso (freehand and polygonal), magic wand; and what gestures show.

use super::MarqueeShape;
use super::{selected_at, Gesture, Moved, Tool, Tools};
use crate::actions::Mods;
use crate::imaging::doc::{Combine, HandleKind, History, Overlay, OverlayLine, Sample, SelectOp, View, Wand};

/// The most points a freehand lasso keeps.
const MAX_POINTS: usize = 1 << 20;

impl Tools {
    /// Whether a press inside the selection moves its outline with the tool in use.
    pub(super) fn tool_for_outline(&self) -> bool {
        match self.active_tool() {
            Tool::Marquee | Tool::Wand => true,
            Tool::Lasso => !self.settings.options.lasso.polygon,
            _ => false,
        }
    }

    pub(super) fn select_down(
        &mut self,
        hist: &mut History,
        view: &mut View,
        pointer: u32,
        p: (f64, f64),
        clicks: u32,
    ) {
        let c = view.to_canvas(p.0, p.1);
        let hit = self.settings.options.general.handle_hit;
        if let Some(Gesture::Polygon { points, .. }) = &mut self.gesture {
            // a double click, or a click on the first corner, closes the polygon
            let f = view.to_screen(points[0].0, points[0].1);
            if clicks >= 2 || (points.len() >= 3 && (f.0 - p.0).hypot(f.1 - p.1) <= hit) {
                self.release(hist, view);
            } else if points.len() < MAX_POINTS {
                points.push(c);
            }
            return;
        }
        let combine = self.combine();
        let before = super::state_of(hist.document());
        if combine == Combine::Replace && self.tool_for_outline() && selected_at(hist.document(), c) {
            self.gesture = Some(Gesture::Moving {
                pointer,
                press: p,
                start: c,
                what: Moved::Outline,
                delta: (0, 0),
                open: false,
                dragged: false,
                before,
                text: false,
                span: None,
            });
            return;
        }
        match self.active_tool() {
            Tool::Marquee => {
                let c = self.snap_point(hist.document(), view, c);
                self.gesture =
                    Some(Gesture::Marquee { pointer, press: p, a: c, b: c, last: c, combine, dragged: false });
            }
            Tool::Lasso if self.settings.options.lasso.polygon => {
                self.gesture = Some(Gesture::Polygon { points: vec![c], hover: Some(c), combine });
            }
            Tool::Lasso => {
                self.gesture = Some(Gesture::Lasso { pointer, press: p, points: vec![c], combine, dragged: false });
            }
            Tool::Wand => self.wand(hist, c, combine),
            _ => {}
        }
    }

    /// A magic wand's click at canvas point `c`.
    pub(super) fn wand(&mut self, hist: &mut History, c: (f64, f64), combine: Combine) {
        let d = hist.document();
        let (x, y) = (c.0.floor(), c.1.floor());
        if x < 0.0 || y < 0.0 || x >= d.width() as f64 || y >= d.height() as f64 {
            self.events.push_back(super::ToolEvent::Refused("the magic wand needs a pixel on the canvas".into()));
            return;
        }
        let o = &self.settings.options.wand;
        let mut w = Wand::at(x as i32, y as i32);
        w.tolerance = o.tolerance;
        w.contiguous = o.contiguous;
        w.diagonal = o.diagonal;
        w.sample = match self.layer.filter(|id| !o.merged && d.layer(*id).is_some()) {
            Some(id) => Sample::Layer(id),
            None => Sample::Merged,
        };
        let op = SelectOp::Wand(w);
        self.change(hist, op.name(), |h| h.select(op, combine));
    }

    pub(super) fn select_drag(&mut self, hist: &History, view: &mut View, p: (f64, f64)) {
        let threshold = self.settings.options.general.drag_threshold;
        let c = view.to_canvas(p.0, p.1);
        // a marquee's corner snaps (not while Space moves it)
        let corner = if self.space { c } else { self.snap_point(hist.document(), view, c) };
        let space = self.space;
        let min = 0.5 / (view.zoom() * view.scale());
        match self.gesture.as_mut() {
            Some(Gesture::Marquee { press, a, b, last, dragged, .. }) => {
                if !*dragged && (p.0 - press.0).hypot(p.1 - press.1) >= threshold {
                    *dragged = true;
                }
                if space {
                    // Space held: the marquee moves with the pointer
                    *a = (a.0 + c.0 - last.0, a.1 + c.1 - last.1);
                    *b = c;
                } else {
                    *b = corner;
                }
                *last = c;
            }
            Some(Gesture::Lasso { press, points, dragged, .. }) => {
                if !*dragged && (p.0 - press.0).hypot(p.1 - press.1) >= threshold {
                    *dragged = true;
                }
                let l = points[points.len() - 1];
                if (c.0 - l.0).hypot(c.1 - l.1) >= min && points.len() < MAX_POINTS {
                    points.push(c);
                }
            }
            Some(Gesture::Polygon { hover, .. }) => *hover = Some(c),
            _ => {}
        }
    }

    /// The marquee's canvas box from corner `a` to `b` as the modifiers make it (Shift square, Alt from the
    /// centre), on whole pixels: (x0, y0, x1, y1).
    fn marquee_rect(&self, a: (f64, f64), b: (f64, f64)) -> (f64, f64, f64, f64) {
        let (mut dx, mut dy) = (b.0 - a.0, b.1 - a.1);
        if self.mods.contains(Mods::SHIFT) {
            let m = dx.abs().max(dy.abs());
            (dx, dy) = (m.copysign(dx), m.copysign(dy));
        }
        let (x0, x1, y0, y1) = if self.mods.contains(Mods::ALT) {
            (a.0 - dx, a.0 + dx, a.1 - dy, a.1 + dy)
        } else {
            (a.0, a.0 + dx, a.1, a.1 + dy)
        };
        let r = |v: f64| v.round().clamp(-1e9, 1e9);
        (r(x0.min(x1)), r(y0.min(y1)), r(x0.max(x1)), r(y0.max(y1)))
    }

    /// The box a marquee being dragged covers, for the status.
    pub(super) fn marquee_box(&self, _view: &View) -> Option<(i64, i64, u32, u32)> {
        match &self.gesture {
            Some(Gesture::Marquee { a, b, dragged: true, .. }) => {
                let (x0, y0, x1, y1) = self.marquee_rect(*a, *b);
                Some((x0 as i64, y0 as i64, (x1 - x0) as u32, (y1 - y0) as u32))
            }
            _ => None,
        }
    }

    pub(super) fn select_up(&mut self, hist: &mut History, _view: &mut View, g: Gesture) {
        match g {
            Gesture::Marquee { a, b, combine, dragged, .. } => {
                if !dragged {
                    self.click_off(hist, combine);
                    return;
                }
                let (x0, y0, x1, y1) = self.marquee_rect(a, b);
                if x1 <= x0 || y1 <= y0 {
                    return;
                }
                let m = &self.settings.options.marquee;
                let (x, y, w, h) = (x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32);
                let op = match m.shape {
                    MarqueeShape::Ellipse => SelectOp::Ellipse { x, y, w, h, antialias: m.antialias },
                    _ => SelectOp::Rect { x, y, w, h, antialias: false },
                };
                self.change(hist, op.name(), |h| h.select(op, combine));
            }
            Gesture::Lasso { points, combine, dragged, .. } => {
                if !dragged || points.len() < 3 {
                    self.click_off(hist, combine);
                    return;
                }
                let points = points.iter().map(|p| [p.0 as f32, p.1 as f32]).collect();
                let op = SelectOp::Lasso { points, antialias: self.settings.options.lasso.antialias };
                self.change(hist, op.name(), |h| h.select(op, combine));
            }
            Gesture::Polygon { points, combine, .. } => {
                if points.len() < 3 {
                    return;
                }
                let points = points.iter().map(|p| [p.0 as f32, p.1 as f32]).collect();
                let op = SelectOp::Polygon { points, antialias: self.settings.options.lasso.antialias };
                self.change(hist, op.name(), |h| h.select(op, combine));
            }
            _ => {}
        }
    }

    /// A click (no drag) of a selection tool: deselects when replacing.
    pub(super) fn click_off(&mut self, hist: &mut History, combine: Combine) {
        if combine == Combine::Replace && hist.document().selection().is_some() {
            self.change(hist, "deselect", |h| h.select(SelectOp::None, Combine::Replace));
        }
    }

    /// What a gesture shows over the canvas.
    pub(super) fn gesture_overlay(&self, view: &View, g: &Gesture) -> Vec<Overlay> {
        let ants = OverlayLine::Ants;
        match g {
            Gesture::Marquee { a, b, dragged: true, .. } => {
                let (x0, y0, x1, y1) = self.marquee_rect(*a, *b);
                match self.settings.options.marquee.shape {
                    MarqueeShape::Ellipse => {
                        vec![Overlay::Ellipse { x: x0, y: y0, w: x1 - x0, h: y1 - y0, line: ants }]
                    }
                    _ => vec![Overlay::Path {
                        points: vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)],
                        closed: true,
                        line: ants,
                    }],
                }
            }
            Gesture::Lasso { points, dragged: true, .. } => {
                vec![Overlay::Path { points: points.clone(), closed: true, line: ants }]
            }
            Gesture::TextBox { a, b, dragged: true, .. } => {
                let (x0, y0, x1, y1) = text_box(*a, *b);
                vec![Overlay::Path { points: vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)], closed: true, line: ants }]
            }
            Gesture::Polygon { points, hover, .. } => {
                let mut pts = points.clone();
                pts.extend(*hover);
                let first = points[0];
                let hot = hover.is_some_and(|h| {
                    let (a, b) = (view.to_screen(first.0, first.1), view.to_screen(h.0, h.1));
                    points.len() >= 3 && (a.0 - b.0).hypot(a.1 - b.1) <= self.settings.options.general.handle_hit
                });
                vec![
                    Overlay::Path { points: pts, closed: false, line: ants },
                    Overlay::Handle { x: first.0, y: first.1, kind: HandleKind::Square, hot },
                ]
            }
            Gesture::Zoom { press, at, dragged: true, .. } if !self.settings.options.zoom.scrubby => {
                let c = [(press.0, press.1), (at.0, press.1), (at.0, at.1), (press.0, at.1)];
                vec![Overlay::Path {
                    points: c.iter().map(|q| view.to_canvas(q.0, q.1)).collect(),
                    closed: true,
                    line: ants,
                }]
            }
            _ => Vec::new(),
        }
    }
}

/// The box of a text area dragged from `a` to `b` on the canvas, on whole pixels: (x0, y0, x1, y1).
pub(super) fn text_box(a: (f64, f64), b: (f64, f64)) -> (f64, f64, f64, f64) {
    let r = |v: f64| v.round().clamp(-1e9, 1e9);
    (r(a.0.min(b.0)), r(a.1.min(b.1)), r(a.0.max(b.0)), r(a.1.max(b.1)))
}
