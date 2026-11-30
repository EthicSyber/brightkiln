//! The view tools: pan, zoom, rotate, and the wheel.

use super::{Gesture, ToolEvent, Tools, ViewAt};
use crate::actions::Mods;
use crate::imaging::doc::{History, View};
use crate::imaging::ImagingError;

/// Logical pixels of a scrubby drag that double the zoom.
const SCRUB: f64 = 100.0;
/// Logical pixels of a trackpad's scroll that double the zoom.
const PINCH: f64 = 200.0;

impl Tools {
    pub(super) fn zoom_down(&mut self, view: &mut View, pointer: u32, p: (f64, f64)) {
        self.gesture = Some(Gesture::Zoom { pointer, press: p, at: p, dragged: false, start: ViewAt::of(view) });
    }

    pub(super) fn zoom_drag(&mut self, view: &mut View, p: (f64, f64)) {
        let threshold = self.settings.options.general.drag_threshold;
        let scrubby = self.settings.options.zoom.scrubby;
        let Some(Gesture::Zoom { press, at, dragged, start, .. }) = self.gesture.as_mut() else { return };
        *at = p;
        if !*dragged && (p.0 - press.0).hypot(p.1 - press.1) < threshold {
            return;
        }
        *dragged = true;
        if scrubby {
            // from the zoom at the press, about the point pressed
            let z = start.zoom * 2f64.powf((p.0 - press.0) / SCRUB);
            let (s, q) = (*start, *press);
            s.restore(view);
            if view.set_zoom(z, Some(q)).is_ok() {
                self.events.push_back(ToolEvent::ViewChanged);
            }
        }
    }

    pub(super) fn zoom_up(&mut self, hist: &mut History, view: &mut View, g: Gesture) {
        let Gesture::Zoom { press, at, dragged, .. } = g else { return };
        if !dragged {
            let n = if self.mods.contains(Mods::ALT) { -1 } else { 1 };
            if view.zoom_step(n, Some(press)).is_ok() {
                self.events.push_back(ToolEvent::ViewChanged);
            }
        } else if !self.settings.options.zoom.scrubby {
            // the canvas box under the box drawn on the screen
            let c =
                [(press.0, press.1), (at.0, press.1), (press.0, at.1), (at.0, at.1)].map(|(x, y)| view.to_canvas(x, y));
            // whole pixels around it (a hair of rounding error does not take one more)
            let x0 = (c.iter().map(|p| p.0).fold(f64::INFINITY, f64::min) + 1e-6).floor();
            let x1 = (c.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max) - 1e-6).ceil();
            let y0 = (c.iter().map(|p| p.1).fold(f64::INFINITY, f64::min) + 1e-6).floor();
            let y1 = (c.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max) - 1e-6).ceil();
            let lim = |v: f64| v.clamp(-1e9, 1e9) as i32;
            let r = crate::surface::Rect { x: lim(x0), y: lim(y0), w: lim(x1 - x0).max(1), h: lim(y1 - y0).max(1) };
            if view.fit_rect(hist.document(), r).is_ok() {
                self.events.push_back(ToolEvent::ViewChanged);
            }
        }
    }

    /// The view's centre (it turns about it), in logical pixels.
    fn centre_of(view: &View) -> (f64, f64) {
        let (w, h) = view.size();
        ((w / 2) as f64 / view.scale(), (h / 2) as f64 / view.scale())
    }

    pub(super) fn rotate_down(
        &mut self,
        _hist: &mut History,
        view: &mut View,
        pointer: u32,
        p: (f64, f64),
        clicks: u32,
    ) {
        if clicks >= 2 {
            // a double click puts the view straight
            if view.set_rotation(0.0).is_ok() {
                self.events.push_back(ToolEvent::ViewChanged);
            }
            return;
        }
        let c = Tools::centre_of(view);
        let angle0 = (p.1 - c.1).atan2(p.0 - c.0);
        self.gesture = Some(Gesture::Rotate { pointer, angle0, start: ViewAt::of(view) });
    }

    pub(super) fn rotate_drag(&mut self, view: &mut View, p: (f64, f64)) {
        let snap = self.settings.options.general.snap_angle;
        let shift = self.mods.contains(Mods::SHIFT);
        let Some(Gesture::Rotate { angle0, start, .. }) = &self.gesture else { return };
        let c = Tools::centre_of(view);
        if (p.0 - c.0).hypot(p.1 - c.1) < 1e-9 {
            return;
        }
        let a = (p.1 - c.1).atan2(p.0 - c.0);
        // a mirrored view turns the other way on the screen
        let sign = if view.flipped() { -1.0 } else { 1.0 };
        let mut deg = start.rotation + sign * (a - angle0).to_degrees();
        if shift {
            deg = (deg / snap).round() * snap;
        }
        if view.set_rotation(deg).is_ok() {
            self.events.push_back(ToolEvent::ViewChanged);
        }
    }

    /// The wheel: scrolls (Shift: sideways), or with the primary modifier zooms about the pointer.
    pub(super) fn wheel(
        &mut self,
        view: &mut View,
        dx: f64,
        dy: f64,
        lines: bool,
        at: (f64, f64),
    ) -> Result<(), ImagingError> {
        if self.mods.contains(self.primary()) {
            if lines {
                let mut n = (-dy).round();
                if n == 0.0 && dy != 0.0 {
                    n = -dy.signum();
                }
                if n != 0.0 {
                    view.zoom_step(n.clamp(-64.0, 64.0) as i32, Some(at))?;
                }
            } else {
                let f = 2f64.powf((-dy / PINCH).clamp(-64.0, 64.0));
                view.set_zoom(view.zoom() * f, Some(at))?;
            }
        } else {
            let k = if lines { self.settings.options.general.wheel_line } else { 1.0 };
            let (mut px, mut py) = (-dx * k, -dy * k);
            if self.mods.contains(Mods::SHIFT) && dx == 0.0 {
                (px, py) = (py, 0.0);
            }
            view.pan_by(px, py)?;
        }
        self.events.push_back(ToolEvent::ViewChanged);
        Ok(())
    }
}
