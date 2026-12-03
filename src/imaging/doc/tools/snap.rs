//! Snapping (0.34 5a1): points, edges and guides drawn or dragged near a guide or the canvas's edges and centre
//! land on it, within [`GeneralOptions::snap_distance`](super::GeneralOptions::snap_distance) logical pixels.

use super::Tools;
use crate::imaging::doc::{Document, View};

/// Which canvas axis a value runs along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Axis {
    X,
    Y,
}

impl Tools {
    /// The lines along `axis` things snap to: the guides across it (unless `guides` is false) and the canvas's
    /// edges and centre, as the options allow.
    fn snap_lines(&self, doc: &Document, axis: Axis, guides: bool) -> Vec<f64> {
        let g = &self.settings.options.general;
        let mut v = Vec::new();
        if !g.snap {
            return v;
        }
        if guides && g.snap_to_guides {
            v.extend(doc.guides().iter().filter(|d| d.is_vertical() == (axis == Axis::X)).map(|d| d.position()));
        }
        if g.snap_to_canvas {
            let len = if axis == Axis::X { doc.width() } else { doc.height() } as f64;
            v.extend([0.0, len / 2.0, len]);
        }
        v
    }

    /// How far snapping reaches, in canvas pixels.
    fn snap_reach(&self, view: &View) -> f64 {
        self.settings.options.general.snap_distance / view.zoom()
    }

    /// `v` (a canvas coordinate along `axis`) moved onto the nearest line within reach, if any (the first given
    /// when two are as near).
    pub(super) fn snap_value(&self, doc: &Document, view: &View, axis: Axis, v: f64, guides: bool) -> f64 {
        let reach = self.snap_reach(view);
        let mut best: Option<(f64, f64)> = None;
        for l in self.snap_lines(doc, axis, guides) {
            let d = (l - v).abs();
            if d <= reach && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, l));
            }
        }
        best.map_or(v, |(_, l)| l)
    }

    /// A canvas point snapped along both axes.
    pub(super) fn snap_point(&self, doc: &Document, view: &View, c: (f64, f64)) -> (f64, f64) {
        (self.snap_value(doc, view, Axis::X, c.0, true), self.snap_value(doc, view, Axis::Y, c.1, true))
    }

    /// The move `d` along `axis` of a span from `lo` to `hi` changed so the nearest of its two ends and its middle
    /// within reach of a line lands on it (unchanged when none is).
    pub(super) fn snap_span(&self, doc: &Document, view: &View, axis: Axis, (lo, hi): (f64, f64), d: f64) -> f64 {
        let reach = self.snap_reach(view);
        let mut best: Option<(f64, f64)> = None;
        let lines = self.snap_lines(doc, axis, true);
        for p in [lo, hi, (lo + hi) / 2.0] {
            for &l in &lines {
                let e = l - (p + d);
                if e.abs() <= reach && best.is_none_or(|(be, _)| e.abs() < be) {
                    best = Some((e.abs(), l - p));
                }
            }
        }
        best.map_or(d, |(_, nd)| nd)
    }
}
