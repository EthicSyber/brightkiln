//! The tool controller's painting tools (`imaging::doc::tools`, 0.34): the brush and the eraser through live
//! strokes, pen pressure through the curve, the stabiliser and curves against a reference of their rule, the pen's
//! eraser end, Shift+click lines, interruptions and Escape; the eyedropper, the colours, the paint bucket, the
//! gradient (held open, its ends dragged), text; keys, commands, options text and presets; scripts played back;
//! hostile values. Each tool is driven by scripted events at device scales 1, 1.5 and 2 with zooms, turns and a
//! mirror, against the commands it should make on a second history.

use brightkiln::actions::Mods;
use brightkiln::imaging::doc::tools::{
    BrushOptions, Device, GradientStops, Input, Preset, PressureCurve, Sample, Tool, ToolCursor, ToolEvent,
    ToolSettings, Tools,
};
use brightkiln::imaging::doc::{
    Brush, Command, Content, Document, Fill, Gradient, GradientKind, History, Layer, LayerId, LayerMask, Overlay,
    OverlayLine, PlayOptions, Sample as Src, Stroke, StrokePoint, StrokeTool, View,
};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::keys::{BK_K_0, BK_K_ESCAPE, BK_K_RETURN};
use brightkiln::ui::{Chord, Platform};

const N: Mods = Mods::NONE;

fn solid(w: u32, h: u32, c: [f32; 4]) -> Raster {
    let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
    r.fill(c);
    r
}

fn picture(w: u32, h: u32) -> Raster {
    let mut v = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            v.extend_from_slice(&[(x * 7 + y * 3) as u8, ((x * 13) ^ (y * 5)) as u8, (y * 11 + 40) as u8, 255]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &v).unwrap()
}

/// 120 x 90: an opaque back, a picture card at (20, 20) with a mask, a locked layer.
fn doc(depth: Depth) -> (Document, [LayerId; 3]) {
    let mut d = Document::new(120, 90, depth).unwrap();
    let back = d.push(Layer::pixels("back", solid(120, 90, [0.5, 0.5, 0.5, 1.0]))).unwrap();
    let mut card = Layer::pixels_at("card", picture(40, 30), 20, 20);
    let mut m = Raster::new(40, 30, PixelFormat::GREY8).unwrap();
    m.fill([0.75, 0.75, 0.75, 1.0]);
    card.mask = Some(LayerMask::new(m, 20, 20));
    let card = d.push(card).unwrap();
    let mut locked = Layer::pixels_at("locked", solid(10, 10, [0.0, 0.0, 1.0, 1.0]), 100, 70);
    locked.locked = true;
    let locked = d.push(locked).unwrap();
    if depth == Depth::U16 {
        d.set_depth(Depth::U16).unwrap();
    }
    (d, [back, card, locked])
}

struct Rig {
    tools: Tools,
    hist: History,
    want: History,
    view: View,
    t: f64,
    ids: [LayerId; 3],
    /// The canvas points the pointer was at (as the view maps them back), with their pressures.
    sent: Vec<(f64, f64, f32)>,
}

const LOOKS: [(f64, f64, f64, bool); 6] = [
    (1.0, 1.0, 0.0, false),
    (1.5, 2.0, 0.0, false),
    (2.0, 3.0, 0.0, false),
    (1.0, 2.0, 30.0, false),
    (2.0, 1.5, 90.0, true),
    (1.5, 2.5, 200.0, false),
];

impl Rig {
    fn new(look: (f64, f64, f64, bool)) -> Rig {
        Rig::with(look, Depth::U8)
    }

    fn with((scale, zoom, turn, flip): (f64, f64, f64, bool), depth: Depth) -> Rig {
        let (d, ids) = doc(depth);
        let mut view = View::new((420.0 * scale) as u32, (300.0 * scale) as u32, scale).unwrap();
        view.fit(&d);
        view.set_zoom(zoom, None).unwrap();
        view.set_rotation(turn).unwrap();
        view.set_flip(flip);
        let mut tools = Tools::new();
        tools.set_platform(Platform::Other);
        tools.set_layer(Some(ids[0]));
        Rig {
            tools,
            hist: History::new(d.clone(), Default::default()),
            want: History::new(d, Default::default()),
            view,
            t: 0.0,
            ids,
            sent: Vec::new(),
        }
    }

    fn send(&mut self, e: Input) {
        self.tools.event(&mut self.hist, &mut self.view, &e).unwrap();
        assert!(self.tools.busy() || !self.hist.in_step(), "a step left open");
    }

    fn at(&self, c: (f64, f64)) -> (f64, f64) {
        self.view.to_screen(c.0, c.1)
    }

    fn tick(&mut self) -> f64 {
        self.t += 1.0;
        self.t
    }

    fn note(&mut self, p: (f64, f64), pressure: f32) {
        let c = self.view.to_canvas(p.0, p.1);
        self.sent.push((c.0, c.1, pressure));
    }

    fn press(&mut self, c: (f64, f64), m: Mods) {
        let (p, t) = (self.at(c), self.tick());
        self.note(p, 1.0);
        self.send(Input::press(p.0, p.1, t, m));
    }

    fn move_to(&mut self, c: (f64, f64), m: Mods) {
        let (p, t) = (self.at(c), self.tick());
        self.note(p, 1.0);
        self.send(Input::drag(p.0, p.1, t, true, m));
    }

    fn release(&mut self, c: (f64, f64), m: Mods) {
        let (p, t) = (self.at(c), self.tick());
        self.send(Input::release(p.0, p.1, t, m));
    }

    /// A pen (or its eraser end) pressing, moving through `pts` with their pressures, and lifting.
    fn pen(&mut self, device: Device, pts: &[((f64, f64), f32)]) {
        let (p0, t) = (self.at(pts[0].0), self.tick());
        self.note(p0, pts[0].1);
        let at = Sample { pressure: pts[0].1, ..Sample::at(p0.0, p0.1, t) };
        self.send(Input::Down { pointer: 1, device, button: Default::default(), at, mods: N });
        for &(c, pr) in &pts[1..] {
            let (p, t) = (self.at(c), self.tick());
            self.note(p, pr);
            let s = Sample { pressure: pr, ..Sample::at(p.0, p.1, t) };
            self.send(Input::Move { pointer: 1, device, buttons: 1, samples: vec![s], mods: N });
        }
        let last = pts[pts.len() - 1].0;
        let (p, t) = (self.at(last), self.tick());
        let s = Sample { pressure: 0.0, ..Sample::at(p.0, p.1, t) };
        self.send(Input::Up { pointer: 1, button: Default::default(), at: s, mods: N });
    }

    fn drag(&mut self, a: (f64, f64), b: (f64, f64), m: Mods) {
        self.press(a, m);
        for k in 1..=4 {
            let f = k as f64 / 4.0;
            self.move_to((a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f), m);
        }
        self.release(b, m);
    }

    fn click(&mut self, c: (f64, f64), m: Mods) {
        self.press(c, m);
        self.release(c, m);
    }

    fn key(&mut self, k: i32, m: Mods) {
        self.send(Input::key(k, true, m));
        self.send(Input::key(k, false, m));
    }

    fn command(&mut self, name: &str) {
        assert!(self.tools.run_command(&mut self.hist, &mut self.view, name).unwrap(), "{name}");
    }

    fn events(&mut self) -> Vec<ToolEvent> {
        std::iter::from_fn(|| self.tools.poll()).collect()
    }

    fn steps(&mut self) -> Vec<String> {
        self.events().into_iter().filter_map(|e| if let ToolEvent::StepMade(n) = e { Some(n) } else { None }).collect()
    }

    /// The canvas units one logical pixel spans.
    fn k(&self) -> f64 {
        let (a, b) = (self.view.to_canvas(0.0, 0.0), self.view.to_canvas(1.0, 0.0));
        (b.0 - a.0).hypot(b.1 - a.1)
    }

    #[track_caller]
    fn check(&mut self) {
        assert!(self.hist.document() == self.want.document(), "the documents differ");
        if self.hist.can_undo() {
            let n = self.hist.undo_count();
            self.hist.undo().unwrap();
            self.hist.redo().unwrap();
            assert_eq!(self.hist.undo_count(), n);
            assert!(self.hist.document() == self.want.document(), "undo and redo changed the document");
        }
    }

    /// The stroke the controller made, given to the expected history.
    fn want_stroke(&mut self, id: LayerId, mask: bool, tool: StrokeTool, o: &BrushOptions) {
        let mut s = Stroke::new(id, tool, brush_of(o), self.tools.last_stroke().to_vec());
        s.mask = mask;
        self.want.stroke(s).unwrap();
    }
}

fn each_look(f: impl Fn(&mut Rig)) {
    for look in LOOKS {
        let mut r = Rig::new(look);
        f(&mut r);
    }
}

fn brush_of(o: &BrushOptions) -> Brush {
    let mut b = Brush::round(o.size);
    b.hardness = o.hardness;
    b.opacity = o.opacity;
    b.flow = o.flow;
    b.spacing = o.spacing;
    b.size_pressure = o.size_pressure;
    b.opacity_pressure = o.opacity_pressure;
    b
}

fn straight(r: &mut Rig) {
    let mut o = r.tools.options().clone();
    o.brush.smoothing = 0.0;
    o.brush.curves = false;
    o.eraser.smoothing = 0.0;
    o.eraser.curves = false;
    r.tools.set_options(o).unwrap();
}

#[track_caller]
fn close(got: &[StrokePoint], want: &[(f64, f64, f32)], eps: f64) {
    assert_eq!(got.len(), want.len(), "{got:?}\n{want:?}");
    for (g, w) in got.iter().zip(want) {
        assert!(
            (g.x as f64 - w.0).abs() <= eps && (g.y as f64 - w.1).abs() <= eps && (g.pressure - w.2).abs() <= 1e-5,
            "{g:?} vs {w:?}"
        );
    }
}

// ------------------------------------------------------------------ the rule, written again

/// The stabiliser and curves as documented, from the pointer's canvas samples (the last is the release).
fn reference(samples: &[(f64, f64, f32)], r: f64, curves: bool, step: f64) -> Vec<(f64, f64, f32)> {
    let mut ctrl = vec![samples[0]];
    let mut s = samples[0];
    for &q in &samples[1..] {
        let d = (q.0 - s.0).hypot(q.1 - s.1);
        if d > r && d > 0.0 {
            let n = (q.0 + (s.0 - q.0) * r / d, q.1 + (s.1 - q.1) * r / d, q.2);
            if (n.0, n.1) != (s.0, s.1) {
                s = n;
                ctrl.push(n);
            }
        }
    }
    let end = *samples.last().unwrap();
    let last = *ctrl.last().unwrap();
    if (last.0, last.1) != (end.0, end.1) {
        ctrl.push(end);
    }
    if !curves {
        return ctrl;
    }
    let mut out = vec![ctrl[0]];
    let step = step.max(0.25);
    for j in 0..ctrl.len().saturating_sub(1) {
        let (p1, p2) = (ctrl[j], ctrl[j + 1]);
        let p0 = if j == 0 { (2.0 * p1.0 - p2.0, 2.0 * p1.1 - p2.1, p1.2) } else { ctrl[j - 1] };
        let p3 = if j + 2 < ctrl.len() { ctrl[j + 2] } else { (2.0 * p2.0 - p1.0, 2.0 * p2.1 - p1.1, p2.2) };
        let len = (p2.0 - p1.0).hypot(p2.1 - p1.1);
        let n = ((len / step).ceil() as usize).clamp(1, 1024);
        // knots by the square root of the distance; the curve by Neville's interpolation of the four points
        let t1 = (p1.0 - p0.0).hypot(p1.1 - p0.1).sqrt();
        let t2 = t1 + len.sqrt();
        let t3 = t2 + (p3.0 - p2.0).hypot(p3.1 - p2.1).sqrt();
        let ts = [0.0, t1, t2, t3];
        let ps = [(p0.0, p0.1), (p1.0, p1.1), (p2.0, p2.1), (p3.0, p3.1)];
        for k in 1..=n {
            let f = k as f64 / n as f64;
            if k == n {
                out.push(p2);
                continue;
            }
            let t = t1 + (t2 - t1) * f;
            let mix = |a: (f64, f64), b: (f64, f64), ta: f64, tb: f64| {
                let w = (t - ta) / (tb - ta);
                (a.0 + (b.0 - a.0) * w, a.1 + (b.1 - a.1) * w)
            };
            let a = [mix(ps[0], ps[1], ts[0], ts[1]), mix(ps[1], ps[2], ts[1], ts[2]), mix(ps[2], ps[3], ts[2], ts[3])];
            let b = [mix(a[0], a[1], ts[0], ts[2]), mix(a[1], a[2], ts[1], ts[3])];
            let c = mix(b[0], b[1], ts[1], ts[2]);
            out.push((c.0, c.1, p1.2 + (p2.2 - p1.2) * f as f32));
        }
    }
    out
}

/// Fritsch and Carlson's monotone cubic, written again.
fn fc(points: &[(f32, f32)], x: f32) -> f32 {
    let n = points.len();
    let (xs, ys): (Vec<f64>, Vec<f64>) = points.iter().map(|p| (p.0 as f64, p.1 as f64)).unzip();
    let delta: Vec<f64> = (0..n - 1).map(|k| (ys[k + 1] - ys[k]) / (xs[k + 1] - xs[k])).collect();
    let mut m: Vec<f64> = (0..n)
        .map(|k| match k {
            0 => delta[0],
            k if k == n - 1 => delta[n - 2],
            k if delta[k - 1] * delta[k] <= 0.0 => 0.0,
            k => (delta[k - 1] + delta[k]) / 2.0,
        })
        .collect();
    for k in 0..n - 1 {
        if delta[k] == 0.0 {
            m[k] = 0.0;
            m[k + 1] = 0.0;
            continue;
        }
        let (a, b) = (m[k] / delta[k], m[k + 1] / delta[k]);
        if a.hypot(b) > 3.0 {
            let tau = 3.0 / a.hypot(b);
            m[k] = tau * a * delta[k];
            m[k + 1] = tau * b * delta[k];
        }
    }
    let x = x as f64;
    let k = (0..n - 1).find(|&k| x <= xs[k + 1]).unwrap();
    let h = xs[k + 1] - xs[k];
    let t = (x - xs[k]) / h;
    let y = ys[k] * (1.0 + 2.0 * t) * (1.0 - t).powi(2)
        + h * m[k] * t * (1.0 - t).powi(2)
        + ys[k + 1] * t * t * (3.0 - 2.0 * t)
        + h * m[k + 1] * t * t * (t - 1.0);
    y.clamp(0.0, 1.0) as f32
}

// ------------------------------------------------------------------ brush and eraser

#[test]
fn a_brush_drag_paints_one_stroke_through_the_samples() {
    each_look(|r| {
        straight(r);
        r.tools.set_tool(Tool::Brush);
        r.tools.set_foreground([1.0, 0.0, 0.0, 1.0]).unwrap();
        r.sent.clear();
        r.drag((30.0, 30.0), (80.0, 60.0), N);
        assert_eq!(r.steps(), vec!["brush"]);
        close(r.tools.last_stroke(), &r.sent, 1e-4);
        let o = r.tools.options().brush.clone();
        let id = r.ids[0];
        r.want_stroke(id, false, StrokeTool::paint([1.0, 0.0, 0.0, 1.0]), &o);
        r.check();
    });
}

#[test]
fn strokes_are_smoothed_by_the_rule() {
    for (smoothing, curves) in [(0.0, true), (10.0, false), (10.0, true), (40.0, true)] {
        each_look(|r| {
            let mut o = r.tools.options().clone();
            o.brush.smoothing = smoothing;
            o.brush.curves = curves;
            o.brush.size = 6.0;
            r.tools.set_options(o).unwrap();
            r.tools.set_tool(Tool::Brush);
            r.sent.clear();
            r.press((20.0, 20.0), N);
            for i in 1..=24 {
                let f = i as f64;
                r.move_to((20.0 + f * 3.0, 20.0 + 15.0 * (f * 0.5).sin() + f), N);
            }
            let end = (20.0 + 72.0, 20.0 + 15.0 * 12f64.sin() + 24.0);
            r.release(end, N);
            let want = reference(&r.sent, smoothing * r.k(), curves, 6.0 / 4.0);
            close(r.tools.last_stroke(), &want, 1e-3);
            let o = r.tools.options().brush.clone();
            let id = r.ids[0];
            r.want_stroke(id, false, StrokeTool::paint([0.0, 0.0, 0.0, 1.0]), &o);
            r.check();
        });
    }
}

#[test]
fn curves_lag_one_point_until_released() {
    let mut r = Rig::new(LOOKS[0]);
    let mut o = r.tools.options().clone();
    o.brush.smoothing = 0.0;
    r.tools.set_options(o).unwrap();
    r.tools.set_tool(Tool::Brush);
    r.press((20.0, 20.0), N);
    r.move_to((30.0, 20.0), N);
    assert!(r.hist.stroke_active());
    // the segment to (30, 20) waits for the point after it
    r.move_to((40.0, 30.0), N);
    r.release((40.0, 30.0), N);
    let s = r.tools.last_stroke();
    assert_eq!((s[0].x, s[0].y), (20.0, 20.0));
    assert_eq!((s[s.len() - 1].x, s[s.len() - 1].y), (40.0, 30.0));
    assert!(s.iter().any(|p| (p.x, p.y) == (30.0, 20.0)));
}

#[test]
fn pen_pressure_goes_through_the_curve() {
    let pts = [(0.0f32, 0.0f32), (0.4, 0.1), (0.7, 0.8), (1.0, 1.0)];
    each_look(|r| {
        straight(r);
        let mut o = r.tools.options().clone();
        o.pen.pressure = PressureCurve::new(&pts).unwrap();
        o.brush.opacity_pressure = 1.0;
        r.tools.set_options(o).unwrap();
        r.tools.set_tool(Tool::Brush);
        r.sent.clear();
        let path: Vec<((f64, f64), f32)> =
            (0..8).map(|i| ((25.0 + i as f64 * 8.0, 40.0 + (i % 3) as f64 * 5.0), i as f32 / 7.0)).collect();
        r.pen(Device::Pen, &path);
        let s = r.tools.last_stroke().to_vec();
        assert_eq!(s.len(), 8);
        for (p, &(_, given)) in s.iter().zip(&path) {
            assert!((p.pressure - fc(&pts, given)).abs() < 1e-5, "{} vs {}", p.pressure, fc(&pts, given));
        }
        let o = r.tools.options().brush.clone();
        let id = r.ids[0];
        r.want_stroke(id, false, StrokeTool::paint([0.0, 0.0, 0.0, 1.0]), &o);
        r.check();
    });
    // a mouse presses fully, whatever its samples say
    let mut r = Rig::new(LOOKS[0]);
    straight(&mut r);
    r.tools.set_tool(Tool::Brush);
    r.pen(Device::Mouse, &[((30.0, 30.0), 0.2), ((60.0, 30.0), 0.3)]);
    assert!(r.tools.last_stroke().iter().all(|p| p.pressure == 1.0));
}

#[test]
fn the_pressure_curve_is_checked_and_monotone() {
    for bad in [
        vec![(0.0, 0.0)],
        vec![(0.1, 0.0), (1.0, 1.0)],
        vec![(0.0, 0.0), (0.9, 1.0)],
        vec![(0.0, 0.5), (0.5, 0.4), (1.0, 1.0)],
        vec![(0.0, 0.0), (0.5, 0.5), (0.5, 0.6), (1.0, 1.0)],
        vec![(0.0, 0.0), (1.0, f32::NAN)],
        vec![(0.0, 0.0), (1.0, 1.5)],
        (0..9).map(|i| (i as f32 / 8.0, i as f32 / 8.0)).collect(),
    ] {
        assert!(PressureCurve::new(&bad).is_err(), "{bad:?}");
    }
    let c = PressureCurve::new(&[(0.0, 0.2), (0.2, 0.25), (0.25, 0.9), (1.0, 0.95)]).unwrap();
    let mut last = 0.0;
    for i in 0..=2000 {
        let x = i as f32 / 2000.0;
        let y = c.apply(x);
        assert!(y + 1e-7 >= last && (0.0..=1.0).contains(&y));
        assert!((y - fc(c.points(), x)).abs() < 1e-6);
        last = y;
    }
    assert_eq!(PressureCurve::default().apply(0.3), 0.3);
    assert_eq!(c.apply(f32::NAN), c.apply(0.0));
}

#[test]
fn the_pens_eraser_end_erases_with_its_own_options_and_goes_back() {
    each_look(|r| {
        straight(r);
        let mut o = r.tools.options().clone();
        o.eraser.size = 7.0;
        o.eraser.size_pressure = 0.0;
        r.tools.set_options(o).unwrap();
        r.tools.set_tool(Tool::Brush);
        r.events();
        r.pen(Device::Eraser, &[((30.0, 30.0), 0.5), ((70.0, 50.0), 0.9)]);
        let ev = r.events();
        assert!(ev.contains(&ToolEvent::ToolChanged { tool: Tool::Eraser, temporary: true }));
        assert!(ev.contains(&ToolEvent::StepMade("eraser".into())));
        assert_eq!(r.tools.active_tool(), Tool::Eraser, "still the eraser while the pen's eraser end is used");
        let o = r.tools.options().eraser.clone();
        let id = r.ids[0];
        r.want_stroke(id, false, StrokeTool::Erase, &o);
        r.check();
        // the pen's tip back
        let p = r.at((10.0, 10.0));
        r.send(Input::Move {
            pointer: 1,
            device: Device::Pen,
            buttons: 0,
            samples: vec![Sample::at(p.0, p.1, 99.0)],
            mods: N,
        });
        assert_eq!(r.tools.active_tool(), Tool::Brush);
        assert!(r.events().contains(&ToolEvent::ToolChanged { tool: Tool::Brush, temporary: false }));
    });
}

#[test]
fn shift_click_draws_a_line_from_the_last_stroke() {
    each_look(|r| {
        straight(r);
        r.tools.set_tool(Tool::Brush);
        r.click((30.0, 30.0), N);
        let first = r.tools.last_stroke()[0];
        let o = r.tools.options().brush.clone();
        let id = r.ids[0];
        r.want_stroke(id, false, StrokeTool::paint([0.0, 0.0, 0.0, 1.0]), &o);
        r.click((80.0, 50.0), Mods::SHIFT);
        let s = r.tools.last_stroke().to_vec();
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].x, s[0].y), (first.x, first.y));
        r.want_stroke(id, false, StrokeTool::paint([0.0, 0.0, 0.0, 1.0]), &o);
        r.check();
        // not from another layer's stroke
        r.tools.set_layer(Some(r.ids[1]));
        r.click((40.0, 40.0), Mods::SHIFT);
        assert_eq!(r.tools.last_stroke().len(), 1);
    });
}

#[test]
fn interruptions_keep_a_stroke_and_escape_drops_it() {
    for how in 0..5 {
        let mut r = Rig::new(LOOKS[3]);
        straight(&mut r);
        r.tools.set_tool(Tool::Brush);
        r.press((30.0, 30.0), N);
        r.move_to((50.0, 40.0), N);
        r.move_to((70.0, 40.0), N);
        match how {
            0 => r.send(Input::FocusLost),
            1 => r.send(Input::Deactivated),
            2 => r.send(Input::ModalOpened),
            3 => {
                let p = r.at((10.0, 10.0));
                r.send(Input::Down {
                    pointer: 7,
                    device: Device::Touch,
                    button: Default::default(),
                    at: Sample::at(p.0, p.1, 50.0),
                    mods: N,
                })
            }
            _ => {
                // the release missed: a move with no button held ends it where it was
                let p = r.at((90.0, 40.0));
                r.send(Input::drag(p.0, p.1, 60.0, false, N));
            }
        }
        assert!(!r.tools.busy() && !r.hist.stroke_active(), "{how}");
        assert_eq!(r.steps(), vec!["brush"], "{how}");
        let o = r.tools.options().brush.clone();
        let id = r.ids[0];
        r.want_stroke(id, false, StrokeTool::paint([0.0, 0.0, 0.0, 1.0]), &o);
        r.check();
    }
    let mut r = Rig::new(LOOKS[1]);
    r.tools.set_tool(Tool::Eraser);
    r.press((30.0, 30.0), N);
    r.move_to((60.0, 30.0), N);
    r.key(BK_K_ESCAPE, N);
    assert!(!r.tools.busy() && !r.hist.stroke_active() && !r.hist.can_undo());
    assert!(r.steps().is_empty());
    r.check();
}

#[test]
fn masks_locked_and_missing_layers() {
    each_look(|r| {
        straight(r);
        r.tools.set_tool(Tool::Brush);
        r.tools.set_mask(true);
        // the back has no mask
        r.click((30.0, 30.0), N);
        assert!(r.events().iter().any(|e| matches!(e, ToolEvent::Refused(_))));
        r.tools.set_layer(Some(r.ids[1]));
        r.drag((25.0, 25.0), (50.0, 40.0), N);
        let o = r.tools.options().brush.clone();
        let id = r.ids[1];
        r.want_stroke(id, true, StrokeTool::paint([0.0, 0.0, 0.0, 1.0]), &o);
        r.check();
        r.tools.set_mask(false);
        r.tools.set_layer(Some(r.ids[2]));
        r.click((105.0, 75.0), N);
        assert!(r.events().iter().any(|e| matches!(e, ToolEvent::Refused(_))));
        let p = r.at((50.0, 50.0));
        r.send(Input::drag(p.0, p.1, 99.0, false, N));
        assert_eq!(r.tools.cursor(), ToolCursor::NotAllowed);
        r.tools.set_layer(None);
        r.click((50.0, 50.0), N);
        assert!(r.events().iter().any(|e| matches!(e, ToolEvent::Refused(_))));
        r.check();
    });
}

#[test]
fn the_brush_outline_follows_the_pointer_at_its_size() {
    let mut r = Rig::new(LOOKS[2]);
    r.tools.set_tool(Tool::Brush);
    let p = r.at((50.0, 40.0));
    r.send(Input::drag(p.0, p.1, 1.0, false, N));
    let c = r.view.to_canvas(p.0, p.1);
    let size = r.tools.options().brush.size as f64;
    assert_eq!(
        r.view.overlay(),
        &[Overlay::Ellipse { x: c.0 - size / 2.0, y: c.1 - size / 2.0, w: size, h: size, line: OverlayLine::Contrast }]
    );
    assert_eq!(r.tools.cursor(), ToolCursor::Brush);
    // too small to see: a cross
    let mut o = r.tools.options().clone();
    o.brush.size = 1.0;
    r.tools.set_options(o).unwrap();
    r.send(Input::drag(p.0 + 1.0, p.1, 2.0, false, N));
    assert_eq!(r.view.overlay().len(), 2);
    r.send(Input::Leave);
    assert!(r.view.overlay().is_empty());
}

// ------------------------------------------------------------------ eyedropper and colours

#[test]
fn the_eyedropper_picks_codes_at_the_documents_depth() {
    for depth in [Depth::U8, Depth::U16] {
        for look in LOOKS {
            let mut r = Rig::with(look, depth);
            r.tools.set_tool(Tool::Eyedropper);
            let top = if depth == Depth::U16 { 65535.0 } else { 255.0 };
            let codes = |c: [f32; 4]| c.map(|v| (v * top).round() as u16);
            for (size, merged, at) in [(1, true, (30.5, 25.5)), (3, true, (45.5, 33.5)), (5, false, (21.5, 21.5))] {
                let mut o = r.tools.options().clone();
                o.eyedropper.size = size;
                o.eyedropper.merged = merged;
                r.tools.set_options(o).unwrap();
                r.tools.set_layer(Some(r.ids[1]));
                r.events();
                r.click(at, N);
                let from = if merged { Src::Merged } else { Src::Layer(r.ids[1]) };
                let want = codes(r.hist.document().pick(at.0 as i32, at.1 as i32, (size - 1) / 2, from).unwrap());
                let ev = r.events();
                assert!(ev.contains(&ToolEvent::ColorPicked { color: want, background: false }), "{ev:?}");
                assert_eq!(codes(r.tools.foreground()), want);
            }
            // Alt picks the background colour
            r.click((70.5, 70.5), Mods::ALT);
            let want = codes(r.hist.document().pick(70, 70, 2, Src::Layer(r.ids[1])).unwrap());
            assert!(r.events().contains(&ToolEvent::ColorPicked { color: want, background: true }));
            assert_eq!(codes(r.tools.background()), want);
            // off the canvas: nothing
            r.click((-5.0, -5.0), N);
            assert!(!r.events().iter().any(|e| matches!(e, ToolEvent::ColorPicked { .. })));
            assert!(!r.hist.can_undo());
        }
    }
}

#[test]
fn alt_with_a_painting_tool_is_the_eyedropper() {
    let mut r = Rig::new(LOOKS[4]);
    r.tools.set_tool(Tool::Brush);
    r.send(Input::Mods(Mods::ALT));
    assert_eq!(r.tools.active_tool(), Tool::Eyedropper);
    r.click((30.5, 25.5), Mods::ALT);
    let c = r.hist.document().pick(30, 25, 0, Src::Merged).unwrap();
    let want = c.map(|v| (v * 255.0).round() as u16);
    assert!(r.events().contains(&ToolEvent::ColorPicked { color: want, background: false }));
    r.send(Input::Mods(N));
    assert_eq!(r.tools.active_tool(), Tool::Brush);
    assert!(!r.hist.can_undo());
}

#[test]
fn colours_swap_and_reset() {
    let mut r = Rig::new(LOOKS[0]);
    r.tools.set_foreground([0.2, 0.4, 0.6, 1.0]).unwrap();
    r.events();
    r.command("color.swap");
    assert_eq!(r.tools.background(), [0.2, 0.4, 0.6, 1.0]);
    assert_eq!(r.tools.foreground(), [1.0, 1.0, 1.0, 1.0]);
    assert!(r.events().contains(&ToolEvent::ColorsChanged));
    r.command("color.reset");
    assert_eq!((r.tools.foreground(), r.tools.background()), ([0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]));
    assert!(r.tools.set_foreground([f32::NAN, 0.0, 0.0, 1.0]).is_err());
    r.tools.set_background([2.0, -1.0, 0.5, 1.0]).unwrap();
    assert_eq!(r.tools.background(), [1.0, 0.0, 0.5, 1.0]);
}

// ------------------------------------------------------------------ paint bucket and gradient

#[test]
fn the_paint_bucket_fills_from_the_pixel_clicked() {
    each_look(|r| {
        r.tools.set_tool(Tool::Fill);
        r.tools.set_foreground([0.0, 0.5, 1.0, 1.0]).unwrap();
        let mut o = r.tools.options().clone();
        o.fill.tolerance = 10.0;
        o.fill.opacity = 0.75;
        r.tools.set_options(o).unwrap();
        r.click((5.5, 5.5), N);
        assert_eq!(r.steps(), vec!["fill"]);
        let mut f = Fill::new(r.ids[0], 5, 5, [0.0, 0.5, 1.0, 1.0]);
        f.tolerance = 10.0;
        f.opacity = 0.75;
        r.want.apply(Command::Fill(f)).unwrap();
        r.check();
        // the card's mask, sampling the merged image
        let mut o = r.tools.options().clone();
        o.fill.merged = true;
        r.tools.set_options(o).unwrap();
        r.tools.set_layer(Some(r.ids[1]));
        r.tools.set_mask(true);
        r.click((30.5, 30.5), N);
        let mut f = Fill::new(r.ids[1], 30, 30, [0.0, 0.5, 1.0, 1.0]);
        (f.tolerance, f.opacity, f.mask, f.sample) = (10.0, 0.75, true, Some(Src::Merged));
        r.want.apply(Command::Fill(f)).unwrap();
        r.check();
    });
}

fn want_gradient(r: &mut Rig, a: (f64, f64), b: (f64, f64), stops: Vec<(f32, [f32; 4])>) {
    let g = Gradient::new(r.ids[0], GradientKind::Linear, [a.0 as f32, a.1 as f32], [b.0 as f32, b.1 as f32], stops);
    r.want.apply(Command::Gradient(g)).unwrap();
}

#[test]
fn a_gradient_stays_open_with_its_ends_draggable() {
    each_look(|r| {
        r.tools.set_tool(Tool::Gradient);
        r.drag((10.0, 10.0), (100.0, 60.0), N);
        assert!(r.tools.busy() && r.hist.in_step(), "drawn in a step held open");
        assert!(r.steps().is_empty());
        let (a, b) = r.tools.gradient_ends().unwrap();
        // the end dragged elsewhere: drawn again from the start
        r.drag(b, (60.0, 80.0), N);
        let (a2, b2) = r.tools.gradient_ends().unwrap();
        assert_eq!(a2, a);
        assert!((b2.0 - 60.0).abs() < 1e-6 && (b2.1 - 80.0).abs() < 1e-6);
        // the colours swapped while it is open
        r.command("color.swap");
        r.key(BK_K_RETURN, N);
        assert!(!r.tools.busy() && !r.hist.in_step());
        assert_eq!(r.steps(), vec!["gradient"]);
        want_gradient(r, a2, b2, vec![(0.0, [1.0, 1.0, 1.0, 1.0]), (1.0, [0.0, 0.0, 0.0, 1.0])]);
        r.check();
        assert_eq!(r.hist.undo_count(), 1);
    });
}

#[test]
fn gradients_end_by_a_press_away_escape_or_an_interruption() {
    let mut r = Rig::new(LOOKS[1]);
    r.tools.set_tool(Tool::Gradient);
    let mut o = r.tools.options().clone();
    o.gradient.stops = GradientStops::ForeClear;
    o.gradient.reverse = true;
    r.tools.set_options(o).unwrap();
    r.drag((10.0, 10.0), (50.0, 10.0), N);
    let (a, b) = r.tools.gradient_ends().unwrap();
    // a press away keeps it and starts another
    r.drag((10.0, 80.0), (90.0, 80.0), N);
    assert_eq!(r.steps(), vec!["gradient"]);
    want_gradient(&mut r, a, b, vec![(0.0, [0.0, 0.0, 0.0, 0.0]), (1.0, [0.0, 0.0, 0.0, 1.0])]);
    let (c, d) = r.tools.gradient_ends().unwrap();
    // an interruption mid-drag puts the end back, the gradient stays
    r.press(d, N);
    r.move_to((90.0, 20.0), N);
    r.send(Input::FocusLost);
    assert_eq!(r.tools.gradient_ends(), Some((c, d)));
    // Escape drops it
    r.key(BK_K_ESCAPE, N);
    assert!(!r.tools.busy() && !r.hist.in_step());
    assert!(r.steps().is_empty());
    r.check();
    // a tool chosen keeps one
    r.drag((10.0, 40.0), (90.0, 40.0), N);
    let (e, f) = r.tools.gradient_ends().unwrap();
    r.command("tool.brush");
    assert_eq!(r.steps(), vec!["gradient"]);
    want_gradient(&mut r, e, f, vec![(0.0, [0.0, 0.0, 0.0, 0.0]), (1.0, [0.0, 0.0, 0.0, 1.0])]);
    r.check();
    // undo while one is open drops it
    r.command("tool.gradient");
    r.drag((10.0, 40.0), (90.0, 70.0), N);
    r.command("edit.undo");
    assert!(!r.tools.busy());
    r.check();
    // a click without a drag draws nothing
    r.click((40.0, 40.0), N);
    assert!(!r.tools.busy() && !r.hist.in_step());
    r.check();
}

#[test]
fn shift_snaps_a_gradients_angle_on_the_screen() {
    let mut r = Rig::new(LOOKS[3]);
    r.tools.set_tool(Tool::Gradient);
    let a = r.at((20.0, 20.0));
    r.send(Input::press(a.0, a.1, 1.0, N));
    r.send(Input::drag(a.0 + 100.0, a.1 + 7.0, 2.0, true, Mods::SHIFT));
    let (s, e) = r.tools.gradient_ends().unwrap();
    let (s, e) = (r.view.to_screen(s.0, s.1), r.view.to_screen(e.0, e.1));
    assert!((e.1 - s.1).abs() < 1e-6, "level on the screen");
    r.send(Input::release(a.0 + 100.0, a.1 + 7.0, 3.0, Mods::SHIFT));
    r.key(BK_K_ESCAPE, N);
}

// ------------------------------------------------------------------ text

#[test]
fn text_is_asked_for_placed_edited_and_moved() {
    each_look(|r| {
        r.tools.set_tool(Tool::Text);
        r.tools.set_layer(Some(r.ids[0]));
        r.tools.set_foreground([0.0, 0.0, 1.0, 1.0]).unwrap();
        r.click((30.2, 40.7), N);
        let ev = r.events();
        let at = ev
            .iter()
            .find_map(|e| match e {
                ToolEvent::TextWanted { layer: None, at, text } if text.is_empty() => Some(*at),
                _ => None,
            })
            .expect("text wanted");
        assert!((at.0 - 30.2).abs() < 1e-6 && (at.1 - 40.7).abs() < 1e-6);
        assert!(!r.hist.can_undo(), "no layer until there is text");
        r.tools.set_text(&mut r.hist, &mut r.view, "").unwrap();
        assert!(!r.hist.can_undo());
        assert!(r.tools.set_text(&mut r.hist, &mut r.view, "bad\u{7}").is_err());
        r.tools.set_text(&mut r.hist, &mut r.view, "Hi").unwrap();
        let ev = r.events();
        assert!(ev.contains(&ToolEvent::StepMade("add text".into())));
        let id = r.tools.layer().unwrap();
        assert!(ev.contains(&ToolEvent::LayerChosen(id)));
        assert_eq!(r.hist.document().location(id), Some((None, 1)), "above the current layer");
        let mut t = brightkiln::imaging::doc::TextLayer::new("Hi");
        t.set_color([0.0, 0.0, 1.0, 1.0]);
        t.placement = brightkiln::imaging::resample::Affine::translate(30.0, 41.0);
        r.want.insert(None, 1, Layer::text("Hi", t)).unwrap();
        r.check();
        // a click on it asks for its text; a new text edits it
        let Some(Content::Text(_)) = r.hist.document().layer(id).map(|l| &l.content) else { panic!() };
        let b = r.hist.document().content_bounds(id, brightkiln::imaging::doc::Parts::Both).unwrap().unwrap();
        let mid = ((b.x * 2 + b.w) as f64 / 2.0 + 0.25, (b.y * 2 + b.h) as f64 / 2.0 + 0.25);
        r.click(mid, N);
        let ev = r.events();
        assert!(
            ev.iter()
                .any(|e| matches!(e, ToolEvent::TextWanted { layer: Some(l), text, .. } if *l == id && text == "Hi")),
            "{ev:?}"
        );
        r.tools.set_text(&mut r.hist, &mut r.view, "Hello").unwrap();
        assert!(r.events().contains(&ToolEvent::StepMade("edit text".into())));
        let wid = r.want.document().ids()[1];
        let Some(Content::Text(mut t)) = r.want.document().layer(wid).map(|l| l.content.clone()) else { panic!() };
        t.set_plain_text("Hello");
        r.want.set_text(wid, t).unwrap();
        r.check();
        // a drag on it moves it
        r.drag(mid, (mid.0 + 20.0, mid.1 + 10.0), N);
        assert_eq!(r.steps(), vec!["move"]);
        r.want.translate(wid, 20, 10, brightkiln::imaging::doc::Parts::Both).unwrap();
        r.check();
        // a drag away from text asks for area text in the box dragged
        r.drag((2.0, 60.0), (52.5, 90.25), N);
        let ev = r.events();
        assert!(
            ev.iter().any(|e| matches!(e, ToolEvent::TextWanted { layer: None, at, .. } if *at == (2.0, 60.0))),
            "{ev:?}"
        );
        r.tools.set_text(&mut r.hist, &mut r.view, "Area text that wraps").unwrap();
        let aid = r.tools.layer().unwrap();
        let mut a = brightkiln::imaging::doc::TextLayer::new("Area text that wraps");
        a.set_color([0.0, 0.0, 1.0, 1.0]);
        a.frame = brightkiln::imaging::doc::TextFrame::Area { width: 51.0, height: Some(30.0) };
        a.placement = brightkiln::imaging::resample::Affine::translate(2.0, 60.0);
        let Some(Content::Text(got)) = r.hist.document().layer(aid).map(|l| &l.content) else { panic!() };
        assert_eq!(*got, a);
        assert!(got.layout().unwrap().layout.lines().len() > 1, "it wraps");
    });
}

#[test]
fn styled_text_is_given_and_taken_back() {
    use brightkiln::imaging::doc::{TextFont, TextLayer, TextLayerFont};
    use brightkiln::text::{DecorationLine, Family, FontSize, FontWeight, RichText, Style};
    let font = |f: &str| {
        let p = format!("{}/tests/assets/{f}", env!("CARGO_MANIFEST_DIR"));
        TextFont::from_bytes(&std::fs::read(p).unwrap(), 0).unwrap()
    };
    each_look(|r| {
        r.tools.set_tool(Tool::Text);
        r.tools.set_layer(Some(r.ids[0]));
        assert!(r.tools.wanted_rich_text(&r.hist).is_none());
        let plain = RichText::plain("x");
        assert!(r.tools.set_rich_text(&mut r.hist, &mut r.view, &plain).is_err(), "no text is wanted");
        // a new layer: no text under the options' style
        let mut o = r.tools.options().clone();
        (o.text.size, o.text.underline) = (20.0, true);
        r.tools.set_options(o).unwrap();
        r.tools.set_foreground([1.0, 0.0, 0.0, 1.0]).unwrap();
        r.click((30.0, 40.0), N);
        let mut rich = r.tools.wanted_rich_text(&r.hist).unwrap();
        assert_eq!(rich.text(), "");
        assert_eq!(rich.root().font_size, Some(FontSize::Px(20.0)));
        assert_eq!(rich.root().color, Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(rich.root().text_decoration_line, Some(DecorationLine::underline()));
        r.tools.set_rich_text(&mut r.hist, &mut r.view, &rich).unwrap();
        assert!(!r.hist.can_undo(), "no text, no layer");
        rich.replace_range(0..0, "Kiln fire").unwrap();
        rich.push_tagged_span(0..4, Style::new().weight(FontWeight::bold()), 9).unwrap();
        r.tools.set_rich_text(&mut r.hist, &mut r.view, &rich).unwrap();
        assert!(r.events().contains(&ToolEvent::StepMade("add text".into())));
        let id = r.tools.layer().unwrap();
        let text = |r: &Rig| match r.hist.document().layer(id).map(|l| &l.content) {
            Some(Content::Text(t)) => t.clone(),
            _ => panic!("a text layer"),
        };
        assert_eq!(text(r).text, rich, "root, spans and tags as given");
        assert_eq!(r.hist.document().layer(id).unwrap().name, "Kiln fire");
        assert_eq!(r.tools.wanted_rich_text(&r.hist).unwrap(), rich);
        // the same again: no step; other styles alone: one, undone whole
        let n = r.hist.undo_count();
        r.tools.set_rich_text(&mut r.hist, &mut r.view, &rich).unwrap();
        assert_eq!(r.hist.undo_count(), n);
        let mut other = rich.clone();
        other.push_span(5..9, Style::new().size_px(30.0)).unwrap();
        r.tools.set_rich_text(&mut r.hist, &mut r.view, &other).unwrap();
        assert!(r.events().contains(&ToolEvent::StepMade("edit text".into())));
        assert_eq!((r.hist.undo_count(), text(r).text), (n + 1, other.clone()));
        // plain text keeps the styles where they fit
        r.tools.set_text(&mut r.hist, &mut r.view, "Kiln fires").unwrap();
        assert_eq!(text(r).text.spans()[0], other.spans()[0]);
        r.hist.undo().unwrap();
        r.hist.undo().unwrap();
        assert_eq!(text(r).text, rich);
        // refused, changing nothing: control characters, styles out of range, a locked layer
        let before = text(r);
        assert!(r.tools.set_rich_text(&mut r.hist, &mut r.view, &RichText::plain("a\u{7}")).is_err());
        let wild = RichText::new("a", Style::new().size_px(f32::NAN));
        assert!(r.tools.set_rich_text(&mut r.hist, &mut r.view, &wild).is_err());
        assert_eq!(text(r), before);
        // a family only another layer has a font for: every face of it comes along
        let mut t = TextLayer::new("other");
        let faces = [font("DejaVuSans.ttf"), font("fonts/dejavu_cff.otf")];
        t.fonts = faces.iter().map(|f| TextLayerFont::new("Two Faces", f.clone())).collect();
        t.fonts.push(TextLayerFont::new("Unused", faces[0].clone()));
        r.hist.insert(None, 0, Layer::text("other", t.clone())).unwrap();
        let mut named = rich.clone();
        let css = "two faces, no such font, bk_sans";
        named.push_span(0..4, Style::new().family(css)).unwrap();
        r.tools.set_rich_text(&mut r.hist, &mut r.view, &named).unwrap();
        assert_eq!(text(r).fonts, t.fonts[..2]);
        r.tools.set_rich_text(&mut r.hist, &mut r.view, &named).unwrap();
        assert_eq!(text(r).fonts.len(), 2, "not taken twice");
        // a new layer takes the fonts its styles name, not the options' family's
        let mut o = r.tools.options().clone();
        o.text.family = "Two Faces".into();
        r.tools.set_options(o).unwrap();
        r.tools.set_tool(Tool::Text);
        r.drag((2.0, 60.0), (52.0, 88.0), N);
        let mut area = r.tools.wanted_rich_text(&r.hist).unwrap();
        assert_eq!(area.root().font_family, Some(vec![Family::Named("Two Faces".into())]));
        area.set_root(Style::new().family("Unused"));
        area.replace_range(0..0, "area").unwrap();
        r.tools.set_rich_text(&mut r.hist, &mut r.view, &area).unwrap();
        let aid = r.tools.layer().unwrap();
        assert_ne!(aid, id);
        let Some(Content::Text(a)) = r.hist.document().layer(aid).map(|l| &l.content) else { panic!() };
        assert_eq!(a.fonts, t.fonts[2..]);
        assert!(matches!(a.frame, brightkiln::imaging::doc::TextFrame::Area { .. }));
        // the layer gone: nothing is wanted of it
        r.hist.undo().unwrap();
        assert!(r.tools.wanted_rich_text(&r.hist).is_none());
        assert!(r.tools.set_rich_text(&mut r.hist, &mut r.view, &area).is_err());
    });
}

// ------------------------------------------------------------------ keys, commands, options

#[test]
fn brackets_and_number_keys_change_the_brush() {
    let mut r = Rig::new(LOOKS[0]);
    r.tools.set_tool(Tool::Brush);
    r.command("brush.larger");
    assert_eq!(r.tools.options().brush.size, 25.0);
    r.command("brush.smaller");
    r.command("brush.smaller");
    assert_eq!(r.tools.options().brush.size, 18.0);
    r.command("brush.softer");
    assert_eq!(r.tools.options().brush.hardness, 0.75);
    r.command("brush.harder");
    r.command("brush.harder");
    assert_eq!(r.tools.options().brush.hardness, 1.0);
    let digit = |r: &mut Rig, d: i32, t: f64| {
        r.send(Input::key_at(BK_K_0 + d, true, t, N));
        r.send(Input::key_at(BK_K_0 + d, false, t + 0.05, N));
    };
    digit(&mut r, 5, 10.0);
    assert_eq!(r.tools.options().brush.opacity, 0.5);
    digit(&mut r, 4, 20.0);
    digit(&mut r, 5, 20.3);
    assert_eq!(r.tools.options().brush.opacity, 0.45);
    digit(&mut r, 4, 30.0);
    digit(&mut r, 5, 31.0);
    assert_eq!(r.tools.options().brush.opacity, 0.5, "too slow: two values");
    digit(&mut r, 0, 40.0);
    assert_eq!(r.tools.options().brush.opacity, 1.0);
    digit(&mut r, 0, 40.2);
    assert_eq!(r.tools.options().brush.opacity, 0.0);
    // the eraser has its own; the zoom tool takes none
    r.command("tool.eraser");
    digit(&mut r, 3, 50.0);
    assert_eq!(r.tools.options().eraser.opacity, 0.3);
    r.command("brush.larger");
    assert_eq!(r.tools.options().eraser.size, 25.0);
    r.command("tool.zoom");
    digit(&mut r, 7, 60.0);
    assert_eq!(r.tools.options().eraser.opacity, 0.3);
    // with a modifier the digit is not the opacity's
    r.command("tool.fill");
    r.send(Input::key_at(BK_K_0 + 2, true, 70.0, Mods::CTRL));
    assert_eq!(r.tools.options().fill.opacity, 1.0);
    digit(&mut r, 2, 71.0);
    assert_eq!(r.tools.options().fill.opacity, 0.2);
}

#[test]
fn tool_commands_and_shortcuts() {
    let mut r = Rig::new(LOOKS[0]);
    let cmds = Tools::commands();
    let key = |n: &str| cmds.iter().find(|c| c.0 == n).unwrap().1;
    use brightkiln::keys::{BK_K_B, BK_K_D, BK_K_E, BK_K_G, BK_K_I, BK_K_LEFTBRACKET, BK_K_T, BK_K_X};
    assert_eq!(key("tool.brush"), Some(Chord::new(BK_K_B, N)));
    assert_eq!(key("tool.eraser"), Some(Chord::new(BK_K_E, N)));
    assert_eq!(key("tool.eyedropper"), Some(Chord::new(BK_K_I, N)));
    assert_eq!(key("tool.fill_group"), Some(Chord::new(BK_K_G, N)));
    assert_eq!(key("tool.fill_cycle"), Some(Chord::new(BK_K_G, Mods::SHIFT)));
    assert_eq!(key("tool.text"), Some(Chord::new(BK_K_T, N)));
    assert_eq!(key("brush.softer"), Some(Chord::new(BK_K_LEFTBRACKET, Mods::SHIFT)));
    assert_eq!(key("color.swap"), Some(Chord::new(BK_K_X, N)));
    assert_eq!(key("color.reset"), Some(Chord::new(BK_K_D, N)));
    assert_eq!(key("tool.gradient"), None);
    // no two commands share a chord
    let chords: Vec<Chord> = cmds.iter().filter_map(|c| c.1).collect();
    for (i, a) in chords.iter().enumerate() {
        assert!(!chords[i + 1..].contains(a), "{a:?} twice");
    }
    let mut ui = brightkiln::ui::Ui::new(200, 100);
    Tools::install(&mut ui, brightkiln::ui::Scope::Global).unwrap();
    // G: the paint bucket, then whichever of the two was chosen last; Shift+G the other
    r.command("tool.fill_group");
    assert_eq!(r.tools.tool(), Tool::Fill);
    r.command("tool.fill_cycle");
    assert_eq!(r.tools.tool(), Tool::Gradient);
    r.command("tool.brush");
    r.command("tool.fill_group");
    assert_eq!(r.tools.tool(), Tool::Gradient);
    r.command("edit.paint_mask");
    assert!(r.tools.mask());
    for t in [Tool::Brush, Tool::Eraser, Tool::Eyedropper, Tool::Fill, Tool::Gradient, Tool::Text] {
        assert_eq!(Tool::from_name(t.name()), Some(t));
    }
}

#[test]
fn painting_options_and_presets_as_text() {
    let mut s = ToolSettings::default();
    s.options.brush.size = 12.5;
    s.options.brush.blend = brightkiln::imaging::composite::BlendMode::Multiply;
    s.options.eraser.smoothing = 30.0;
    s.options.eyedropper.size = 5;
    s.options.fill.merged = true;
    s.options.gradient.kind = GradientKind::Radial;
    s.options.gradient.stops = GradientStops::ForeClear;
    s.options.text.align = brightkiln::imaging::doc::TextAlign::Centre;
    s.options.pen.pressure = PressureCurve::new(&[(0.0, 0.1), (0.5, 0.3), (1.0, 1.0)]).unwrap();
    s.options.general.digit_time = 1.5;
    let mut soft = s.options.clone();
    soft.brush.hardness = 0.0;
    s.presets.push(Preset::new("soft", Tool::Brush, &soft));
    s.presets.push(Preset::new("wide", Tool::Gradient, &s.options));
    let mut keep = s.options.clone();
    keep.crop.delete = false;
    s.presets.push(Preset::new("keep", Tool::Crop, &keep));
    let text = s.to_text();
    for line in [
        "brush.size = 12.5\n",
        "brush.blend = multiply\n",
        "eraser.smoothing = 30\n",
        "eyedropper.size = 5\n",
        "gradient.kind = radial\n",
        "gradient.stops = fg_clear\n",
        "text.align = centre\n",
        "pen.pressure = 0 0.1, 0.5 0.3, 1 1\n",
        "general.digit_time = 1.5\n",
        "preset.soft.brush.hardness = 0\n",
    ] {
        assert!(text.contains(line), "{line}");
    }
    assert!(!text.contains("eraser.blend"));
    let back = ToolSettings::from_text(&text).unwrap();
    assert_eq!(back, s.normalized());
    let mut r = Rig::new(LOOKS[0]);
    r.tools.set_settings(back).unwrap();
    assert!(r.tools.apply_preset("soft"));
    assert_eq!((r.tools.tool(), r.tools.options().brush.hardness), (Tool::Brush, 0.0));
    // a crop preset applies (it did nothing before 3c3)
    assert!(r.tools.apply_preset("keep"));
    assert_eq!((r.tools.tool(), r.tools.options().crop.delete), (Tool::Crop, false));
    for bad in [
        "brightkiln tools 1\neraser.blend = normal\n",
        "brightkiln tools 1\neyedropper.size = 2\n",
        "brightkiln tools 1\nbrush.size = 0\n",
        "brightkiln tools 1\nbrush.smoothing = 101\n",
        "brightkiln tools 1\npen.pressure = 0 0, 0.5\n",
        "brightkiln tools 1\npen.pressure = 0 1, 1 0\n",
        "brightkiln tools 1\ngradient.kind = conical\n",
        "brightkiln tools 1\nfill.blend = mix\n",
    ] {
        assert!(ToolSettings::from_text(bad).is_err(), "{bad}");
    }
}

// ------------------------------------------------------------------ scripts and hostile values

#[test]
fn painting_gestures_play_back_from_a_script() {
    for look in LOOKS {
        let mut r = Rig::new(look);
        let first = r.hist.document().clone();
        r.hist.record();
        r.tools.set_tool(Tool::Brush);
        r.pen(Device::Pen, &[((20.0, 20.0), 0.3), ((40.0, 30.0), 0.8), ((70.0, 25.0), 0.5)]);
        r.pen(Device::Eraser, &[((30.0, 30.0), 1.0), ((60.0, 50.0), 1.0)]);
        r.tools.set_tool(Tool::Fill);
        r.click((100.5, 10.5), N);
        r.tools.set_tool(Tool::Gradient);
        r.drag((10.0, 60.0), (60.0, 85.0), N);
        let (_, b) = r.tools.gradient_ends().unwrap();
        r.drag(b, (90.0, 85.0), N);
        r.key(BK_K_RETURN, N);
        r.tools.set_tool(Tool::Text);
        r.click((50.0, 10.0), N);
        r.tools.set_text(&mut r.hist, &mut r.view, "a\nb").unwrap();
        let script = r.hist.take_script().unwrap();
        let mut again = History::new(first.clone(), Default::default());
        script.play(&mut again, &PlayOptions::default()).unwrap();
        assert!(again.document() == r.hist.document(), "played back differently");
        assert_eq!(r.hist.undo_count(), 5);
        while r.hist.can_undo() {
            r.hist.undo().unwrap();
        }
        assert!(r.hist.document() == &first);
    }
}

#[test]
fn hostile_values_end_a_stroke_cleanly() {
    let mut r = Rig::new(LOOKS[0]);
    r.tools.set_tool(Tool::Brush);
    r.press((30.0, 30.0), N);
    // far but finite: the history refuses the points, the stroke ends with what it painted
    r.send(Input::drag(1e9, -1e9, 5.0, true, N));
    r.send(Input::drag(-1e9, 1e9, 6.0, true, N));
    r.send(Input::release(-1e9, 1e9, 7.0, N));
    assert!(!r.tools.busy() && !r.hist.stroke_active() && !r.hist.in_step());
    let mut r = Rig::new(LOOKS[5]);
    r.tools.set_tool(Tool::Brush);
    let mut o = r.tools.options().clone();
    o.brush.size = 0.5;
    o.brush.spacing = 0.01;
    r.tools.set_options(o).unwrap();
    r.press((1.0, 1.0), N);
    let far: Vec<Sample> = (0..2000).map(|i| Sample::at(i as f64 * 1000.0, (i % 7) as f64 * 3000.0, 1.0)).collect();
    r.send(Input::Move { pointer: 0, device: Device::Pen, buttons: 1, samples: far, mods: N });
    r.send(Input::release(5.0, 5.0, 2.0, N));
    assert!(!r.tools.busy() && !r.hist.stroke_active() && !r.hist.in_step());
    for bad in [
        Input::Key { key: BK_K_0, down: true, repeat: false, time: f64::NAN, mods: N },
        Input::Key { key: BK_K_0, down: true, repeat: false, time: f64::INFINITY, mods: N },
    ] {
        assert!(r.tools.event(&mut r.hist, &mut r.view, &bad).is_err());
    }
    let mut o = r.tools.options().clone();
    o.brush.size = f32::NAN;
    assert!(r.tools.set_options(o).is_err());
    let mut o = r.tools.options().clone();
    o.eyedropper.size = 2;
    assert!(r.tools.set_options(o).is_err());
    assert!(r.tools.set_text(&mut r.hist, &mut r.view, "x").is_err(), "no text is wanted");
}
