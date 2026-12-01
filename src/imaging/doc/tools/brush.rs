//! The brush and the eraser: live strokes through the pen's pressure curve and the smoother, Shift+click lines,
//! and the brush's outline.

use super::smooth::Smoother;
use super::{state_of, Gesture, Tool, ToolEvent, Tools};
use crate::actions::Mods;
use crate::imaging::doc::{Brush, History, LayerId, Overlay, OverlayLine, StrokePoint, StrokeTool, Tip, View};

/// A stroke being painted.
#[derive(Clone, Debug)]
pub(super) struct Live {
    pub(super) pointer: u32,
    sm: Smoother,
    id: LayerId,
    mask: bool,
    eraser: bool,
    /// The pointer's last place on the canvas, with its pressure.
    last: (f64, f64, f32),
    /// The points given to the history so far.
    points: Vec<StrokePoint>,
    before: (u64, u64, u32, u32),
}

/// Canvas pixels one logical pixel of the view spans.
pub(super) fn canvas_per_logical(view: &View) -> f64 {
    let (a, b) = (view.to_canvas(0.0, 0.0), view.to_canvas(1.0, 0.0));
    let k = (b.0 - a.0).hypot(b.1 - a.1);
    if k.is_finite() && k > 0.0 {
        k
    } else {
        1.0
    }
}

/// The next brush size up or down: steps of 1 below 10 pixels, 2 below 20, 5 below 50, 10 below 100, 20 below 200,
/// 50 below 500, then 100 (0.5 to 4096).
pub(super) fn size_step(size: f32, up: bool) -> f32 {
    let step = |s: f32| match s {
        s if s < 10.0 => 1.0,
        s if s < 20.0 => 2.0,
        s if s < 50.0 => 5.0,
        s if s < 100.0 => 10.0,
        s if s < 200.0 => 20.0,
        s if s < 500.0 => 50.0,
        _ => 100.0,
    };
    let n = if up { size + step(size) } else { size - step(size - 1e-3) };
    n.clamp(0.5, 4096.0)
}

impl Tools {
    pub(super) fn stroke_down(&mut self, hist: &mut History, view: &mut View, pointer: u32, p: (f64, f64)) {
        let eraser = self.active_tool() == Tool::Eraser;
        let id = match self.paint_target(hist.document()) {
            Ok(id) => id,
            Err(e) => {
                self.events.push_back(ToolEvent::Refused(e));
                return;
            }
        };
        let o = if eraser { &self.settings.options.eraser } else { &self.settings.options.brush };
        let brush = Brush {
            size: o.size,
            hardness: o.hardness,
            opacity: o.opacity,
            flow: o.flow,
            spacing: o.spacing,
            tip: Tip::Round,
            size_pressure: o.size_pressure,
            opacity_pressure: o.opacity_pressure,
        };
        let tool = if eraser { StrokeTool::Erase } else { StrokeTool::Paint { color: self.colors[0], blend: o.blend } };
        let k = canvas_per_logical(view);
        let sm = Smoother::new(o.smoothing * k, o.curves, o.size as f64 / 4.0);
        let before = state_of(hist.document());
        if let Err(e) = hist.stroke_begin(id, self.mask, tool, brush) {
            self.events.push_back(ToolEvent::Refused(e.to_string()));
            return;
        }
        let c = view.to_canvas(p.0, p.1);
        let q = (c.0, c.1, self.pressure);
        let mut live = Live { pointer, sm, id, mask: self.mask, eraser, last: q, points: Vec::new(), before };
        let mut first = Vec::new();
        // Shift+click: a straight line on from where the last stroke on this layer ended
        if self.mods.contains(Mods::SHIFT) {
            if let Some((lid, lmask, e)) = self.stroke_end {
                if lid == id && lmask == self.mask {
                    first.push(StrokePoint::with_pressure(e.0, e.1, self.pressure));
                }
            }
        }
        first.extend(live.sm.add(q));
        self.gesture = Some(Gesture::Stroke(Box::new(live)));
        self.paint(hist, first);
    }

    /// Gives `pts` to the live stroke; when the history refuses them the stroke ends with what it painted.
    fn paint(&mut self, hist: &mut History, pts: Vec<StrokePoint>) {
        if pts.is_empty() {
            return;
        }
        match hist.stroke_add(&pts) {
            Ok(()) => {
                if let Some(Gesture::Stroke(l)) = self.gesture.as_mut() {
                    l.points.extend(pts);
                }
            }
            Err(e) => {
                self.events.push_back(ToolEvent::Refused(e.to_string()));
                if let Some(Gesture::Stroke(l)) = self.gesture.take() {
                    self.stroke_done(hist, *l);
                }
            }
        }
    }

    /// The pointer moved to these logical points (with their pressures after the curve).
    pub(super) fn stroke_to(&mut self, hist: &mut History, view: &View, pts: &[((f64, f64), f32)]) {
        let Some(Gesture::Stroke(l)) = self.gesture.as_mut() else { return };
        let mut out = Vec::new();
        for &((x, y), pr) in pts {
            let c = view.to_canvas(x, y);
            l.last = (c.0, c.1, pr);
            out.extend(l.sm.add(l.last));
        }
        self.paint(hist, out);
    }

    /// The stroke released: its tail to the pointer's last place, then one step.
    pub(super) fn stroke_up(&mut self, hist: &mut History, _view: &View, mut l: Live) {
        let tail = l.sm.finish(l.last);
        self.gesture = Some(Gesture::Stroke(Box::new(l)));
        self.paint(hist, tail);
        if let Some(Gesture::Stroke(l)) = self.gesture.take() {
            self.stroke_done(hist, *l);
        }
    }

    /// Ends the live stroke as painted so far.
    fn stroke_done(&mut self, hist: &mut History, l: Live) {
        if hist.stroke_end().is_err() {
            return;
        }
        if state_of(hist.document()) != l.before {
            let name = if l.eraser { "eraser" } else { "brush" };
            self.events.push_back(ToolEvent::StepMade(name.into()));
        }
        if let Some(e) = l.points.last() {
            self.stroke_end = Some((l.id, l.mask, (e.x, e.y)));
        }
        self.last_points = l.points;
    }

    /// The brush's outline at the pointer (a small cross when it is under 4 logical pixels across).
    pub(super) fn brush_overlay(&self, view: &View) -> Vec<Overlay> {
        let t = self.active_tool();
        let Some(h) = self.hover.filter(|_| matches!(t, Tool::Brush | Tool::Eraser)) else { return Vec::new() };
        let o = if t == Tool::Eraser { &self.settings.options.eraser } else { &self.settings.options.brush };
        let size = o.size as f64;
        let k = canvas_per_logical(view);
        if size / k < 4.0 {
            let a = |dx: f64, dy: f64| view.to_canvas(h.0 + dx, h.1 + dy);
            let line = OverlayLine::Contrast;
            return vec![
                Overlay::Path { points: vec![a(-4.0, 0.0), a(4.0, 0.0)], closed: false, line },
                Overlay::Path { points: vec![a(0.0, -4.0), a(0.0, 4.0)], closed: false, line },
            ];
        }
        let c = view.to_canvas(h.0, h.1);
        vec![Overlay::Ellipse {
            x: c.0 - size / 2.0,
            y: c.1 - size / 2.0,
            w: size,
            h: size,
            line: OverlayLine::Contrast,
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::size_step;

    #[test]
    fn sizes_step_up_and_back() {
        let mut s = 1.0f32;
        let mut seen = vec![s];
        while s < 4000.0 {
            s = size_step(s, true);
            seen.push(s);
        }
        assert_eq!(&seen[..12], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 12.0, 14.0]);
        for w in seen.windows(2) {
            assert_eq!(size_step(w[1], false), w[0], "{} down", w[1]);
        }
        assert_eq!(size_step(1.0, false), 0.5);
        assert_eq!(size_step(4096.0, true), 4096.0);
    }
}
