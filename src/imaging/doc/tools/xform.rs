//! Sessions that stay open across clicks: free transform (handles, perspective, a live preview) and crop (with
//! straightening), each committed as one step or cancelled.

use super::snap::Axis;
use super::{Gesture, ToolCursor, ToolEvent, Tools};
use crate::actions::Mods;
use crate::imaging::doc::{Document, HandleKind, History, LayerId, Overlay, OverlayLine, Parts, Resampling, View};
use crate::imaging::resample::{Affine, Projective, Sampler};
use crate::imaging::ImagingError;

/// A free transform's box in numbers ([`Tools::transform_numbers`], [`Tools::set_transform_numbers`]; 0.34 5a1).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TransformNumbers {
    /// The box's centre on the canvas (the average of its corners), x.
    pub x: f64,
    /// ... y.
    pub y: f64,
    /// The length of its top edge (from its first corner to its second), in canvas pixels.
    pub width: f64,
    /// The length of its left edge (from its first corner to its fourth); negative when the box is mirrored.
    pub height: f64,
    /// The top edge's turn, in degrees clockwise from level, above -180 up to 180.
    pub angle: f64,
    /// Whether the box is a rectangle (scaled, turned, mirrored; false once skewed or distorted). Ignored by
    /// [`Tools::set_transform_numbers`], which always makes one.
    pub rectangle: bool,
}

impl TransformNumbers {
    /// A rectangle centred at `(x, y)`, `width` x `height`, turned `angle` degrees.
    pub fn new(x: f64, y: f64, width: f64, height: f64, angle: f64) -> TransformNumbers {
        TransformNumbers { x, y, width, height, angle, rectangle: true }
    }
}

/// The outline's colour (the bounds' default).
const LINE: OverlayLine = OverlayLine::Solid([0, 160, 255, 255]);

/// What a press of a session hits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hit {
    /// A corner handle (0 top left, then clockwise).
    Corner(usize),
    /// An edge's middle handle (0 top, 1 right, 2 bottom, 3 left).
    Edge(usize),
    /// The pivot (free transform).
    Pivot,
    /// Inside the box: moves it.
    Inside,
    /// Outside: turns it.
    Outside,
}

/// What a free transform changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum XfTarget {
    Layer(LayerId),
    Selected(LayerId),
}

/// A free transform under way.
#[derive(Clone, Debug)]
pub(super) struct Xf {
    target: XfTarget,
    /// The box transformed: x, y, w, h.
    rect: [f64; 4],
    /// Where its corners go (top left, top right, bottom right, bottom left).
    quad: [(f64, f64); 4],
    pivot: (f64, f64),
    /// The turn so far, in degrees (for Shift's snapping).
    angle: f64,
    pub(super) drag: Option<XfDrag>,
    /// The document with the transform shown (bilinear), when it could be made.
    pub(super) preview: Option<Document>,
}

#[derive(Clone, Debug)]
pub(super) struct XfDrag {
    pub(super) pointer: u32,
    hit: Hit,
    start: (f64, f64),
    quad0: [(f64, f64); 4],
    pivot0: (f64, f64),
    angle0: f64,
    /// The pointer's angle about the pivot at the press.
    a0: f64,
}

/// A crop box under way: centre, size (whole pixels), turn.
#[derive(Clone, Debug)]
pub(super) struct Cropping {
    centre: (f64, f64),
    w: f64,
    h: f64,
    theta: f64,
    pub(super) drag: Option<CropDrag>,
}

#[derive(Clone, Debug)]
pub(super) struct CropDrag {
    pub(super) pointer: u32,
    /// What the press hit; `None` for a new box, the primary modifier's straightening line.
    hit: Option<Hit>,
    straighten: bool,
    start: (f64, f64),
    now: (f64, f64),
    box0: ((f64, f64), f64, f64, f64),
    a0: f64,
}

fn sub(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 - b.0, a.1 - b.1)
}

fn add(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    (a.0 + b.0, a.1 + b.1)
}

fn mul(a: (f64, f64), k: f64) -> (f64, f64) {
    (a.0 * k, a.1 * k)
}

fn turn(p: (f64, f64), about: (f64, f64), deg: f64) -> (f64, f64) {
    let r = Affine::rotate(deg);
    let d = sub(p, about);
    (about.0 + r.a * d.0 + r.b * d.1, about.1 + r.d * d.0 + r.e * d.1)
}

/// `(s, t)` with `p = s·e1 + t·e2`, none when they are parallel.
fn solve(p: (f64, f64), e1: (f64, f64), e2: (f64, f64)) -> Option<(f64, f64)> {
    let det = e1.0 * e2.1 - e1.1 * e2.0;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    Some(((p.0 * e2.1 - p.1 * e2.0) / det, (e1.0 * p.1 - e1.1 * p.0) / det))
}

/// Whether `p` lies inside the convex quad (either winding).
fn inside(q: &[(f64, f64); 4], p: (f64, f64)) -> bool {
    let mut sign = 0.0f64;
    for k in 0..4 {
        let (a, b) = (q[k], q[(k + 1) % 4]);
        let c = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
        if c != 0.0 {
            if sign != 0.0 && c.signum() != sign {
                return false;
            }
            sign = c.signum();
        }
    }
    true
}

/// What logical point `p` hits of a box with corners `q` (canvas), within `reach` logical pixels.
fn hit_box(view: &View, q: &[(f64, f64); 4], pivot: Option<(f64, f64)>, p: (f64, f64), reach: f64) -> Hit {
    let near = |c: (f64, f64)| {
        let s = view.to_screen(c.0, c.1);
        (s.0 - p.0).hypot(s.1 - p.1) <= reach
    };
    if pivot.is_some_and(near) {
        return Hit::Pivot;
    }
    if let Some(k) = (0..4).find(|&k| near(q[k])) {
        return Hit::Corner(k);
    }
    if let Some(k) = (0..4).find(|&k| near(mul(add(q[k], q[(k + 1) % 4]), 0.5))) {
        return Hit::Edge(k);
    }
    if inside(q, view.to_canvas(p.0, p.1)) {
        Hit::Inside
    } else {
        Hit::Outside
    }
}

/// The resize cursor for a handle at `at` of a box centred at `c`, by its direction on the screen.
fn resize_cursor(view: &View, c: (f64, f64), at: (f64, f64)) -> ToolCursor {
    let (a, b) = (view.to_screen(c.0, c.1), view.to_screen(at.0, at.1));
    let deg = (b.1 - a.1).atan2(b.0 - a.0).to_degrees().rem_euclid(180.0);
    match ((deg + 22.5) / 45.0).floor() as i64 % 4 {
        0 => ToolCursor::ResizeEw,
        1 => ToolCursor::ResizeNwse,
        2 => ToolCursor::ResizeNs,
        _ => ToolCursor::ResizeNesw,
    }
}

fn handles(q: &[(f64, f64); 4], hot: Option<Hit>) -> Vec<Overlay> {
    let mut v = Vec::new();
    for k in 0..4 {
        let m = mul(add(q[k], q[(k + 1) % 4]), 0.5);
        v.push(Overlay::Handle { x: m.0, y: m.1, kind: HandleKind::Square, hot: hot == Some(Hit::Edge(k)) });
    }
    for (k, c) in q.iter().enumerate() {
        v.push(Overlay::Handle { x: c.0, y: c.1, kind: HandleKind::Square, hot: hot == Some(Hit::Corner(k)) });
    }
    v
}

impl Xf {
    fn map(&self) -> Option<Projective> {
        let to = self.quad.map(|p| [p.0, p.1]);
        Projective::quad(self.rect, to).ok()
    }

    fn moved(&self) -> bool {
        let [x, y, w, h] = self.rect;
        self.quad != [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
    }
}

impl Cropping {
    fn corners(&self) -> [(f64, f64); 4] {
        let (hw, hh) = (self.w / 2.0, self.h / 2.0);
        [(-hw, -hh), (hw, -hh), (hw, hh), (-hw, hh)].map(|d| turn(add(self.centre, d), self.centre, self.theta))
    }

    /// Puts an unturned box's corners on whole pixels.
    fn snap(&mut self) {
        if self.theta == 0.0 {
            self.centre = (
                (self.centre.0 - self.w / 2.0).round() + self.w / 2.0,
                (self.centre.1 - self.h / 2.0).round() + self.h / 2.0,
            );
        }
    }
}

impl Tools {
    // ------------------------------------------------------------------ free transform

    /// Starts a free transform of the current layer (what is selected of it, for a pixel layer with a selection),
    /// its box the selection's bounds or the layer's content bounds.
    pub(super) fn transform_start(&mut self, hist: &mut History) {
        let doc = hist.document();
        let Some(l) = self.layer.and_then(|id| doc.layer(id)) else {
            self.events.push_back(ToolEvent::Refused("no layer to transform".into()));
            return;
        };
        if l.locked {
            self.events.push_back(ToolEvent::Refused("the layer is locked".into()));
            return;
        }
        let selected = doc.selection().is_some() && matches!(l.content, crate::imaging::doc::Content::Pixels { .. });
        let (target, bounds) = if selected {
            (XfTarget::Selected(l.id()), doc.selection_bounds())
        } else {
            (XfTarget::Layer(l.id()), doc.content_bounds(l.id(), Parts::Both).ok().flatten())
        };
        let Some(b) = bounds.filter(|b| b.w > 0 && b.h > 0) else {
            self.events.push_back(ToolEvent::Refused("nothing to transform".into()));
            return;
        };
        let (x, y, w, h) = (b.x as f64, b.y as f64, b.w as f64, b.h as f64);
        self.gesture = Some(Gesture::Xform(Box::new(Xf {
            target,
            rect: [x, y, w, h],
            quad: [(x, y), (x + w, y), (x + w, y + h), (x, y + h)],
            pivot: (x + w / 2.0, y + h / 2.0),
            angle: 0.0,
            drag: None,
            preview: None,
        })));
    }

    pub(super) fn xf_down(&mut self, hist: &mut History, view: &mut View, pointer: u32, p: (f64, f64), clicks: u32) {
        let reach = self.settings.options.general.handle_hit;
        let Some(Gesture::Xform(xf)) = self.gesture.as_mut() else { return };
        let hit = hit_box(view, &xf.quad, Some(xf.pivot), p, reach);
        if clicks >= 2 && hit == Hit::Inside {
            // a double click inside commits
            self.release(hist, view);
            return;
        }
        let pv = xf.pivot;
        let a0 = (p.1 - view.to_screen(pv.0, pv.1).1).atan2(p.0 - view.to_screen(pv.0, pv.1).0);
        xf.drag = Some(XfDrag {
            pointer,
            hit,
            start: view.to_canvas(p.0, p.1),
            quad0: xf.quad,
            pivot0: xf.pivot,
            angle0: xf.angle,
            a0,
        });
    }

    pub(super) fn xf_drag(&mut self, hist: &History, view: &View, p: (f64, f64)) {
        let (shift, alt, prim) =
            (self.mods.contains(Mods::SHIFT), self.mods.contains(Mods::ALT), self.mods.contains(self.primary()));
        let snap = self.settings.options.general.snap_angle;
        let Some(Gesture::Xform(xf)) = self.gesture.as_ref() else { return };
        let Some(d) = xf.drag.clone() else { return };
        let doc = hist.document();
        let mut c = view.to_canvas(p.0, p.1);
        let q0 = d.quad0;
        // what snaps: a moved box's bounds, a pivot or corner dragged alone, the handles of an upright box
        let upright = q0[0].1 == q0[1].1 && q0[3].1 == q0[2].1 && q0[0].0 == q0[3].0 && q0[1].0 == q0[2].0;
        let mut m_in = sub(c, d.start);
        match d.hit {
            Hit::Inside if !shift => {
                let xs = q0.map(|v| v.0);
                let ys = q0.map(|v| v.1);
                let lo_hi = |a: [f64; 4]| {
                    (a.iter().copied().fold(f64::MAX, f64::min), a.iter().copied().fold(f64::MIN, f64::max))
                };
                m_in.0 = self.snap_span(doc, view, Axis::X, lo_hi(xs), m_in.0);
                m_in.1 = self.snap_span(doc, view, Axis::Y, lo_hi(ys), m_in.1);
            }
            Hit::Pivot => c = self.snap_point(doc, view, c),
            Hit::Corner(_) if prim => c = self.snap_point(doc, view, c),
            Hit::Corner(_) | Hit::Edge(_) if upright => c = self.snap_point(doc, view, c),
            _ => {}
        }
        let Some(Gesture::Xform(xf)) = self.gesture.as_mut() else { return };
        let mut q = q0;
        match d.hit {
            Hit::Inside => {
                let mut m = m_in;
                if shift {
                    if m.0.abs() > m.1.abs() {
                        m.1 = 0.0;
                    } else {
                        m.0 = 0.0;
                    }
                }
                q = q0.map(|v| add(v, m));
                xf.pivot = add(d.pivot0, m);
            }
            Hit::Pivot => xf.pivot = c,
            Hit::Outside => {
                let pv = view.to_screen(xf.pivot.0, xf.pivot.1);
                let a = (p.1 - pv.1).atan2(p.0 - pv.0);
                let sign = if view.flipped() { -1.0 } else { 1.0 };
                let mut deg = d.angle0 + sign * (a - d.a0).to_degrees();
                if shift {
                    deg = (deg / snap).round() * snap;
                }
                xf.angle = deg;
                q = q0.map(|v| turn(v, d.pivot0, deg - d.angle0));
            }
            Hit::Corner(i) if prim => q[i] = c,
            Hit::Corner(i) => {
                let parallelogram = sub(q0[1], q0[0]) == sub(q0[2], q0[3]);
                if !parallelogram {
                    // a distorted box's corners move alone
                    q[i] = c;
                } else {
                    // the box's own axes from the opposite corner (Alt: from the centre, half the edges)
                    let (o, n1, n3) = ((i + 2) % 4, (i + 1) % 4, (i + 3) % 4);
                    let (base, e1, e2) = if alt {
                        let m = mul(add(q0[0], q0[2]), 0.5);
                        (m, mul(sub(q0[n1], q0[o]), 0.5), mul(sub(q0[n3], q0[o]), 0.5))
                    } else {
                        (q0[o], sub(q0[n1], q0[o]), sub(q0[n3], q0[o]))
                    };
                    if let Some((mut s, mut t)) = solve(sub(c, base), e1, e2) {
                        if shift {
                            let m = (s.abs() + t.abs()) / 2.0;
                            (s, t) = (m.copysign(s), m.copysign(t));
                        }
                        for (k, v) in q.iter_mut().enumerate() {
                            let (a, b) = solve(sub(q0[k], base), e1, e2).unwrap_or((0.0, 0.0));
                            *v = add(base, add(mul(e1, a * s), mul(e2, b * t)));
                        }
                    }
                }
            }
            Hit::Edge(j) => {
                // the edge's corners move along the box's other axis; Alt moves the opposite edge too
                let (a, b) = (j, (j + 1) % 4);
                let (oa, ob) = ((j + 3) % 4, (j + 2) % 4);
                let mid = mul(add(q0[a], q0[b]), 0.5);
                let base =
                    if alt { mul(add(mid, mul(add(q0[oa], q0[ob]), 0.5)), 0.5) } else { mul(add(q0[oa], q0[ob]), 0.5) };
                let dir = sub(mid, base);
                let len2 = dir.0 * dir.0 + dir.1 * dir.1;
                if len2 > 0.0 {
                    let s = (sub(c, base).0 * dir.0 + sub(c, base).1 * dir.1) / len2;
                    for k in [a, b] {
                        let o = if k == a { oa } else { ob };
                        let from = if alt { mul(add(q0[k], q0[o]), 0.5) } else { q0[o] };
                        q[k] = add(from, mul(sub(q0[k], from), s));
                        if alt {
                            q[o] = add(from, mul(sub(q0[o], from), s));
                        }
                    }
                }
            }
        }
        if q != xf.quad {
            if !matches!(d.hit, Hit::Pivot | Hit::Inside | Hit::Outside) {
                // the pivot keeps its place in the box
                xf.pivot = carry(d.pivot0, &q0, &q);
            }
            xf.quad = q;
            xf.preview = xf_preview(doc, xf);
        }
    }

    pub(super) fn xf_commit(&mut self, hist: &mut History, xf: Xf) {
        if !xf.moved() {
            return;
        }
        let Some(m) = xf.map() else {
            self.events.push_back(ToolEvent::Refused("the box folds over: it cannot be transformed".into()));
            return;
        };
        let how = Resampling::default();
        self.change(hist, "free transform", |h| match xf.target {
            XfTarget::Layer(id) => h.transform(id, &m, &how, Parts::Both),
            XfTarget::Selected(id) => h.transform_selected(id, false, &m, &how),
        });
    }

    /// Arrows move the box of a session.
    pub(super) fn session_nudge(&mut self, hist: &History, dx: i32, dy: i32) {
        match self.gesture.as_mut() {
            Some(Gesture::Xform(xf)) if xf.drag.is_none() => {
                let m = (dx as f64, dy as f64);
                xf.quad = xf.quad.map(|v| add(v, m));
                xf.pivot = add(xf.pivot, m);
                xf.preview = xf_preview(hist.document(), xf);
            }
            Some(Gesture::Crop(c)) if c.drag.is_none() && c.w > 0.0 => {
                c.centre = add(c.centre, (dx as f64, dy as f64));
            }
            _ => {}
        }
    }

    /// A session's drag put back where it started (the session stays open; a new crop box is dropped).
    pub(super) fn session_undrag(&mut self, hist: &History) {
        match self.gesture.as_mut() {
            Some(Gesture::Xform(xf)) => {
                if let Some(d) = xf.drag.take() {
                    (xf.quad, xf.pivot, xf.angle) = (d.quad0, d.pivot0, d.angle0);
                    xf.preview = xf_preview(hist.document(), xf);
                }
            }
            Some(Gesture::Crop(cr)) => {
                if let Some(d) = cr.drag.take() {
                    (cr.centre, cr.w, cr.h, cr.theta) = d.box0;
                    if cr.w <= 0.0 || cr.h <= 0.0 {
                        self.gesture = None;
                    }
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ crop

    pub(super) fn crop_down(&mut self, hist: &mut History, view: &mut View, pointer: u32, p: (f64, f64), clicks: u32) {
        let reach = self.settings.options.general.handle_hit;
        let prim = self.mods.contains(self.primary());
        let doc = hist.document();
        let c = self.snap_point(doc, view, view.to_canvas(p.0, p.1));
        let (dw, dh) = (doc.width() as f64, doc.height() as f64);
        let g = self.gesture.get_or_insert_with(|| {
            Gesture::Crop(Box::new(Cropping { centre: (dw / 2.0, dh / 2.0), w: 0.0, h: 0.0, theta: 0.0, drag: None }))
        });
        let Gesture::Crop(cr) = g else { return };
        let has_box = cr.w > 0.0 && cr.h > 0.0;
        let hit = if has_box { Some(hit_box(view, &cr.corners(), None, p, reach)) } else { None };
        if clicks >= 2 && hit == Some(Hit::Inside) {
            self.release(hist, view);
            return;
        }
        let Some(Gesture::Crop(cr)) = self.gesture.as_mut() else { return };
        let straighten = prim;
        let hit = if straighten { None } else { hit };
        let a0 = {
            let s = view.to_screen(cr.centre.0, cr.centre.1);
            (p.1 - s.1).atan2(p.0 - s.0)
        };
        cr.drag =
            Some(CropDrag { pointer, hit, straighten, start: c, now: c, box0: (cr.centre, cr.w, cr.h, cr.theta), a0 });
    }

    pub(super) fn crop_drag(&mut self, hist: &History, view: &View, p: (f64, f64)) {
        let (shift, alt) = (self.mods.contains(Mods::SHIFT), self.mods.contains(Mods::ALT));
        let snap = self.settings.options.general.snap_angle;
        let ratio = self.settings.options.crop.ratio;
        let doc = hist.document();
        let Some(Gesture::Crop(cr)) = self.gesture.as_ref() else { return };
        let Some(d) = cr.drag.as_ref() else { return };
        let raw = view.to_canvas(p.0, p.1);
        let (centre0, w0, h0, th0) = d.box0;
        // an upright box's handles and a new box's corner snap; a moved upright box's edges or middle
        let c = if d.straighten || th0 != 0.0 { raw } else { self.snap_point(doc, view, raw) };
        let m_in = {
            let m = sub(raw, d.start);
            if th0 == 0.0 && d.hit == Some(Hit::Inside) {
                let (x0, y0) = (centre0.0 - w0 / 2.0, centre0.1 - h0 / 2.0);
                (
                    self.snap_span(doc, view, Axis::X, (x0, x0 + w0), m.0),
                    self.snap_span(doc, view, Axis::Y, (y0, y0 + h0), m.1),
                )
            } else {
                m
            }
        };
        let Some(Gesture::Crop(cr)) = self.gesture.as_mut() else { return };
        let Some(d) = cr.drag.as_mut() else { return };
        d.now = if d.straighten { raw } else { c };
        if d.straighten {
            return;
        }
        let local = |q: (f64, f64)| turn(q, centre0, -th0);
        match d.hit {
            None => {
                // a new box from the press: whole pixels, Shift square, Alt from the centre
                let (mut dx, mut dy) = (c.0 - d.start.0, c.1 - d.start.1);
                if let Some((rw, rh)) = ratio {
                    // the ratio: the longer side the pointer gives decides
                    if dx.abs() * rh >= dy.abs() * rw {
                        dy = (dx.abs() * rh / rw).copysign(dy);
                    } else {
                        dx = (dy.abs() * rw / rh).copysign(dx);
                    }
                } else if shift {
                    let m = dx.abs().max(dy.abs());
                    (dx, dy) = (m.copysign(dx), m.copysign(dy));
                }
                let (x0, x1, y0, y1) = if alt {
                    (d.start.0 - dx, d.start.0 + dx, d.start.1 - dy, d.start.1 + dy)
                } else {
                    (d.start.0, d.start.0 + dx, d.start.1, d.start.1 + dy)
                };
                let r = |v: f64| v.round().clamp(-1e9, 1e9);
                let (x0, x1, y0, y1) = (r(x0.min(x1)), r(x0.max(x1)), r(y0.min(y1)), r(y0.max(y1)));
                cr.w = x1 - x0;
                cr.h = y1 - y0;
                cr.centre = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
                cr.theta = 0.0;
            }
            Some(Hit::Inside) => {
                let m = m_in;
                cr.centre = add(centre0, (m.0.round(), m.1.round()));
            }
            Some(Hit::Outside) => {
                let s = view.to_screen(centre0.0, centre0.1);
                let a = (p.1 - s.1).atan2(p.0 - s.0);
                let sign = if view.flipped() { -1.0 } else { 1.0 };
                let mut deg = th0 + sign * (a - d.a0).to_degrees();
                if shift {
                    deg = (deg / snap).round() * snap;
                }
                let q = deg.rem_euclid(360.0);
                cr.theta = if q > 180.0 { q - 360.0 } else { q };
            }
            Some(Hit::Corner(i)) | Some(Hit::Edge(i)) => {
                // in the box's own frame: the opposite corner (or edge) stays
                let corner = matches!(d.hit, Some(Hit::Corner(_)));
                let (sx, sy) = if corner {
                    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)][i]
                } else {
                    [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)][i]
                };
                let lp = sub(local(c), centre0);
                let (fx, fy) = (-sx * w0 / 2.0, -sy * h0 / 2.0);
                let (mut w, mut h, mut dx, mut dy) = (w0, h0, 1.0, 1.0);
                if sx != 0.0 {
                    let v = lp.0 - fx;
                    (w, dx) = (v.abs().round().max(1.0), if v < 0.0 { -1.0 } else { 1.0 });
                }
                if sy != 0.0 {
                    let v = lp.1 - fy;
                    (h, dy) = (v.abs().round().max(1.0), if v < 0.0 { -1.0 } else { 1.0 });
                }
                if let Some((rw, rh)) = ratio {
                    // the ratio: a corner grows the shorter side to fit, an edge sets the other side
                    let fit_h = |w: f64| (w * rh / rw).round().max(1.0);
                    let fit_w = |h: f64| (h * rw / rh).round().max(1.0);
                    if corner {
                        if w * rh >= h * rw {
                            h = fit_h(w);
                        } else {
                            w = fit_w(h);
                        }
                    } else if sx != 0.0 {
                        h = fit_h(w);
                    } else {
                        w = fit_w(h);
                    }
                } else if shift && corner && w0 > 0.0 && h0 > 0.0 {
                    // keep the box's proportions
                    let k = (w / w0).max(h / h0);
                    (w, h) = ((w0 * k).round().max(1.0), (h0 * k).round().max(1.0));
                }
                let cx = if sx != 0.0 { fx + dx * w / 2.0 } else { 0.0 };
                let cy = if sy != 0.0 { fy + dy * h / 2.0 } else { 0.0 };
                cr.w = w;
                cr.h = h;
                cr.centre = turn(add(centre0, (cx, cy)), centre0, th0);
            }
            Some(Hit::Pivot) => {}
        }
        cr.snap();
    }

    /// Ends a crop's drag: a straightening line turns the box (a whole-canvas one if there was none).
    pub(super) fn crop_up(&mut self, hist: &History) {
        let Some(Gesture::Crop(cr)) = self.gesture.as_mut() else { return };
        let Some(d) = cr.drag.take() else { return };
        if d.straighten {
            let v = sub(d.now, d.start);
            if v.0 != 0.0 || v.1 != 0.0 {
                let mut a = v.1.atan2(v.0).to_degrees();
                // the nearer axis: the line becomes level or upright
                while a > 45.0 {
                    a -= 90.0;
                }
                while a <= -45.0 {
                    a += 90.0;
                }
                if cr.w <= 0.0 || cr.h <= 0.0 {
                    let doc = hist.document();
                    cr.w = doc.width() as f64;
                    cr.h = doc.height() as f64;
                    cr.centre = (cr.w / 2.0, cr.h / 2.0);
                }
                cr.theta = a;
            }
        }
        if cr.w <= 0.0 || cr.h <= 0.0 {
            // a click without a box: none
            self.gesture = None;
        }
    }

    pub(super) fn crop_commit(&mut self, hist: &mut History, cr: Cropping) {
        if cr.w <= 0.0 || cr.h <= 0.0 {
            return;
        }
        let delete = self.settings.options.crop.delete;
        let (w, h) = (cr.w.round() as i32, cr.h.round() as i32);
        let doc = hist.document();
        let (dw, dh) = (doc.width(), doc.height());
        let theta = cr.theta;
        let centre = cr.centre;
        self.change(hist, "crop", move |hh| {
            let mut c = centre;
            if theta != 0.0 {
                // turn the canvas so the box stands straight; its centre goes where the turn takes it
                let q = (-theta).rem_euclid(360.0);
                let t = Affine::rotate_about(q, dw as f64 / 2.0, dh as f64 / 2.0);
                let b = t.bounds(dw, dh).ok_or_else(|| crate::imaging::ImagingError::limit("image too large"))?;
                c = t.then(&Affine::translate(-(b.x as f64), -(b.y as f64))).apply(c.0, c.1);
                hh.rotate(-theta, &Resampling::default())?;
            }
            let x = (c.0 - w as f64 / 2.0).round();
            let y = (c.1 - h as f64 / 2.0).round();
            let r = crate::surface::Rect { x: x.clamp(-1e9, 1e9) as i32, y: y.clamp(-1e9, 1e9) as i32, w, h };
            hh.crop(r, delete)
        });
    }

    // ------------------------------------------------------------------ what sessions show

    pub(super) fn session_overlay(&self, view: &View) -> Option<Vec<Overlay>> {
        let reach = self.settings.options.general.handle_hit;
        match &self.gesture {
            Some(Gesture::Xform(xf)) => {
                let hot = match &xf.drag {
                    Some(d) => Some(d.hit),
                    None => self.hover.map(|p| hit_box(view, &xf.quad, Some(xf.pivot), p, reach)),
                };
                let mut v = vec![Overlay::Path { points: xf.quad.to_vec(), closed: true, line: LINE }];
                v.extend(handles(&xf.quad, hot));
                v.push(Overlay::Handle {
                    x: xf.pivot.0,
                    y: xf.pivot.1,
                    kind: HandleKind::Round,
                    hot: hot == Some(Hit::Pivot),
                });
                Some(v)
            }
            Some(Gesture::Crop(cr)) => {
                let mut v = Vec::new();
                if cr.w > 0.0 && cr.h > 0.0 {
                    let q = cr.corners();
                    let hot = match &cr.drag {
                        Some(d) => d.hit,
                        None => self.hover.map(|p| hit_box(view, &q, None, p, reach)),
                    };
                    v.push(Overlay::Shade { points: q.to_vec() });
                    v.push(Overlay::Path {
                        points: q.to_vec(),
                        closed: true,
                        line: OverlayLine::Solid([255, 255, 255, 255]),
                    });
                    v.extend(handles(&q, hot));
                }
                if let Some(d) = cr.drag.as_ref().filter(|d| d.straighten) {
                    v.push(Overlay::Path { points: vec![d.start, d.now], closed: false, line: LINE });
                }
                Some(v)
            }
            _ => None,
        }
    }

    pub(super) fn session_cursor(&self, view: &View) -> Option<ToolCursor> {
        let reach = self.settings.options.general.handle_hit;
        let (q, hit) = match &self.gesture {
            Some(Gesture::Xform(xf)) => {
                let hit = match &xf.drag {
                    Some(d) => d.hit,
                    None => hit_box(view, &xf.quad, Some(xf.pivot), self.hover?, reach),
                };
                (xf.quad, hit)
            }
            Some(Gesture::Crop(cr)) if cr.w > 0.0 => {
                let q = cr.corners();
                let hit = match &cr.drag {
                    Some(d) if d.straighten => return Some(ToolCursor::Crosshair),
                    Some(d) => d.hit?,
                    None => hit_box(view, &q, None, self.hover?, reach),
                };
                (q, hit)
            }
            Some(Gesture::Crop(_)) => return Some(ToolCursor::Crosshair),
            _ => return None,
        };
        let c = mul(q.iter().fold((0.0, 0.0), |s, &p| add(s, p)), 0.25);
        Some(match hit {
            Hit::Corner(k) => resize_cursor(view, c, q[k]),
            Hit::Edge(k) => resize_cursor(view, c, mul(add(q[k], q[(k + 1) % 4]), 0.5)),
            Hit::Pivot => ToolCursor::Crosshair,
            Hit::Inside => ToolCursor::Move,
            Hit::Outside => ToolCursor::Rotate,
        })
    }

    /// A free transform's box as it is (top left, top right, bottom right, bottom left), for tests and apps.
    pub fn transform_quad(&self) -> Option<[(f64, f64); 4]> {
        match &self.gesture {
            Some(Gesture::Xform(xf)) => Some(xf.quad),
            _ => None,
        }
    }

    /// A free transform's box in numbers ([`TransformNumbers`]), while one is open (0.34 5a1).
    pub fn transform_numbers(&self) -> Option<TransformNumbers> {
        let Some(Gesture::Xform(xf)) = &self.gesture else { return None };
        let q = xf.quad;
        let e1 = sub(q[1], q[0]);
        let e3 = sub(q[3], q[0]);
        let c = mul(q.iter().fold((0.0, 0.0), |s, &p| add(s, p)), 0.25);
        let cross = e1.0 * e3.1 - e1.1 * e3.0;
        let width = e1.0.hypot(e1.1);
        let height = e3.0.hypot(e3.1) * if cross < 0.0 { -1.0 } else { 1.0 };
        let mut angle = e1.1.atan2(e1.0).to_degrees();
        if angle <= -180.0 {
            angle += 360.0;
        }
        let parallelogram = sub(q[1], q[0]) == sub(q[2], q[3]);
        let dot = e1.0 * e3.0 + e1.1 * e3.1;
        let rectangle = parallelogram && dot.abs() <= 1e-9 * width * height.abs();
        Some(TransformNumbers { x: c.0, y: c.1, width, height, angle, rectangle })
    }

    /// Sets an open free transform's box from numbers (0.34 5a1; an options bar's fields): a rectangle centred at
    /// `(x, y)`, `width` along its top edge turned `angle` degrees clockwise, `height` down its side (negative:
    /// mirrored), replacing any skew or perspective. The pivot keeps its place in the box; the preview follows.
    /// Fails, changing nothing, when no free transform is open, for numbers that are not finite, a centre past 1e9,
    /// a width under 0.01 or past 1e7, or a height whose size is. A drag under way is ended first.
    pub fn set_transform_numbers(
        &mut self,
        hist: &mut History,
        view: &mut View,
        n: TransformNumbers,
    ) -> Result<(), ImagingError> {
        if !matches!(self.gesture, Some(Gesture::Xform(_))) {
            return Err(ImagingError::invalid("no free transform is open"));
        }
        let size = |v: f64| v.is_finite() && (0.01..=1e7).contains(&v);
        if !(n.x.abs() <= 1e9 && n.y.abs() <= 1e9 && size(n.width) && size(n.height.abs()) && n.angle.is_finite()) {
            return Err(ImagingError::invalid(
                "a centre within 1e9, a width and height of 0.01 to 1e7 (the height may be negative) and a finite angle",
            ));
        }
        let Some(Gesture::Xform(xf)) = self.gesture.as_mut() else { unreachable!() };
        xf.drag = None;
        let r = Affine::rotate(n.angle);
        let e1 = (r.a * n.width, r.d * n.width);
        let e2 = (r.b * n.height, r.e * n.height);
        let q0 = sub(sub((n.x, n.y), mul(e1, 0.5)), mul(e2, 0.5));
        let q = [q0, add(q0, e1), add(add(q0, e1), e2), add(q0, e2)];
        xf.pivot = carry(xf.pivot, &xf.quad, &q);
        xf.quad = q;
        xf.angle = n.angle;
        xf.preview = xf_preview(hist.document(), xf);
        self.refresh(hist, view);
        Ok(())
    }

    /// Opens or replaces a crop box from numbers (0.34 5a1; an options bar's fields): centred at `centre`, `width` x
    /// `height` pixels (rounded to whole pixels, at least 1), turned `angle` degrees clockwise (an upright box's
    /// corners on whole pixels). The crop tool must be in use or a crop box open; committed as any crop box is.
    /// Fails, changing nothing, otherwise, or for numbers that are not finite, a centre past 1e9 or a side past
    /// 1e7. A drag under way is ended first.
    pub fn set_crop_box(
        &mut self,
        hist: &mut History,
        view: &mut View,
        centre: (f64, f64),
        width: f64,
        height: f64,
        angle: f64,
    ) -> Result<(), ImagingError> {
        let open = matches!(self.gesture, Some(Gesture::Crop(_)));
        if !open && self.active_tool() != super::Tool::Crop {
            return Err(ImagingError::invalid("the crop tool is not in use"));
        }
        let side = |v: f64| v.is_finite() && (0.0..=1e7).contains(&v);
        if !(centre.0.abs() <= 1e9 && centre.1.abs() <= 1e9 && side(width) && side(height) && angle.is_finite()) {
            return Err(ImagingError::invalid("a centre within 1e9, sides of 0 to 1e7 and a finite angle"));
        }
        if !open {
            self.finish(hist, view);
        }
        let q = angle.rem_euclid(360.0);
        let theta = if q > 180.0 { q - 360.0 } else { q };
        let mut cr = Cropping { centre, w: width.round().max(1.0), h: height.round().max(1.0), theta, drag: None };
        cr.snap();
        self.gesture = Some(Gesture::Crop(Box::new(cr)));
        self.refresh(hist, view);
        Ok(())
    }

    /// A crop box as it is: centre, width, height (whole pixels) and turn in degrees (clockwise).
    pub fn crop_box(&self) -> Option<((f64, f64), u32, u32, f64)> {
        match &self.gesture {
            Some(Gesture::Crop(cr)) if cr.w > 0.0 => Some((cr.centre, cr.w as u32, cr.h as u32, cr.theta)),
            _ => None,
        }
    }
}

/// Point `p` of box `q0` at the same place in box `q` (by the axes from the first corner).
fn carry(p: (f64, f64), q0: &[(f64, f64); 4], q: &[(f64, f64); 4]) -> (f64, f64) {
    match solve(sub(p, q0[0]), sub(q0[1], q0[0]), sub(q0[3], q0[0])) {
        Some((s, t)) => add(q[0], add(mul(sub(q[1], q[0]), s), mul(sub(q[3], q[0]), t))),
        None => p,
    }
}

/// The document with the transform applied bilinearly (none when it cannot be made, a fold, say).
fn xf_preview(doc: &Document, xf: &Xf) -> Option<Document> {
    if !xf.moved() {
        return None;
    }
    let m = xf.map()?;
    let how = Resampling::with(Sampler::Bilinear);
    let mut d = doc.clone();
    let r = match xf.target {
        XfTarget::Layer(id) => d.transform(id, &m, &how, Parts::Both),
        XfTarget::Selected(id) => d.transform_selected(id, false, &m, &how),
    };
    r.ok().map(|_| d)
}
