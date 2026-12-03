//! The tool controller (`imaging::doc::tools`, 0.34 3c1) and what it needs of the view: a turned or mirrored view's
//! pixels against the plane of an unturned one; mapping, zooming, panning and fitting a turned view; overlays (sizes
//! on the screen, lines, ants, shading, bad values); every tool driven by scripted event sequences at device scales
//! 1, 1.5 and 2, zooms and turns, against the commands it should make on a second history; modifiers changed in the
//! middle of a gesture; gestures interrupted and cancelled; undo and redo after each; temporary tools; commands and
//! shortcuts; scripts recorded from gestures played back; options text; hostile values.

use brightkiln::actions::Mods;
use brightkiln::imaging::doc::tools::{
    Button, Device, Input, MarqueeShape, Preset, Sample, Tool, ToolCursor, ToolEvent, ToolSettings, Tools,
};
use brightkiln::imaging::doc::{
    Combine, Document, Guide, HandleKind, History, Layer, Overlay, OverlayLine, Parts, PlayOptions, SelectOp, View,
    Wand,
};
use brightkiln::imaging::resample::Affine;
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::keys::{BK_K_BACKSPACE, BK_K_ESCAPE, BK_K_LEFT, BK_K_RETURN, BK_K_SPACE, BK_K_UP};
use brightkiln::ui::{Platform, Scope, Ui, UiEventKind};
use brightkiln::Rect;

const N: Mods = Mods::NONE;

fn solid(w: u32, h: u32, c: [f32; 4]) -> Raster {
    let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
    r.fill(c);
    r
}

/// A picture with something different in every pixel.
fn picture(w: u32, h: u32) -> Raster {
    let mut v = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            v.extend_from_slice(&[(x * 7 + y * 3) as u8, ((x * 13) ^ (y * 5)) as u8, (y * 11 + 40) as u8, 255]);
        }
    }
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &v).unwrap()
}

/// 120 x 90: an opaque back, a picture card at (20, 20), a group holding a badge at (70, 50).
fn doc() -> (Document, [brightkiln::imaging::doc::LayerId; 4]) {
    let mut d = Document::new(120, 90, Depth::U8).unwrap();
    let back = d.push(Layer::pixels("back", solid(120, 90, [0.5, 0.5, 0.5, 1.0]))).unwrap();
    let card = d.push(Layer::pixels_at("card", picture(40, 30), 20, 20)).unwrap();
    let group = d.push(Layer::group("group")).unwrap();
    let badge =
        d.insert(Some(group), 0, Layer::pixels_at("badge", solid(20, 20, [1.0, 0.0, 0.0, 1.0]), 70, 50)).unwrap();
    (d, [back, card, group, badge])
}

/// A controller, a history and a view, and a second history the expected commands go to.
struct Rig {
    tools: Tools,
    hist: History,
    want: History,
    view: View,
    t: f64,
    ids: [brightkiln::imaging::doc::LayerId; 4],
}

/// The views the tools are driven through: scale, zoom, rotation, mirror.
const LOOKS: [(f64, f64, f64, bool); 6] = [
    (1.0, 1.0, 0.0, false),
    (1.5, 2.0, 0.0, false),
    (2.0, 3.0, 0.0, false),
    (1.0, 2.0, 30.0, false),
    (2.0, 1.5, 90.0, true),
    (1.5, 2.5, 200.0, false),
];

impl Rig {
    fn new((scale, zoom, turn, flip): (f64, f64, f64, bool)) -> Rig {
        let (d, ids) = doc();
        let mut view = View::new((420.0 * scale) as u32, (300.0 * scale) as u32, scale).unwrap();
        view.fit(&d);
        view.set_zoom(zoom, None).unwrap();
        view.set_rotation(turn).unwrap();
        view.set_flip(flip);
        let mut tools = Tools::new();
        tools.set_platform(Platform::Other);
        Rig {
            tools,
            hist: History::new(d.clone(), Default::default()),
            want: History::new(d, Default::default()),
            view,
            t: 0.0,
            ids,
        }
    }

    fn send(&mut self, e: Input) {
        self.tools.event(&mut self.hist, &mut self.view, &e).unwrap();
        // the controller never leaves a step open between gestures
        assert!(self.tools.busy() || !self.hist.in_step(), "a step left open");
    }

    /// The logical point showing canvas point `c`.
    fn at(&self, c: (f64, f64)) -> (f64, f64) {
        self.view.to_screen(c.0, c.1)
    }

    fn tick(&mut self) -> f64 {
        self.t += 1.0; // far apart: no double clicks unless asked
        self.t
    }

    fn press(&mut self, c: (f64, f64), m: Mods) {
        let (p, t) = (self.at(c), self.tick());
        self.send(Input::press(p.0, p.1, t, m));
    }

    fn move_to(&mut self, c: (f64, f64), m: Mods) {
        let (p, t) = (self.at(c), self.tick());
        self.send(Input::drag(p.0, p.1, t, true, m));
    }

    fn release(&mut self, c: (f64, f64), m: Mods) {
        let (p, t) = (self.at(c), self.tick());
        self.send(Input::release(p.0, p.1, t, m));
    }

    /// A drag from `a` to `b` in canvas coordinates, in four moves.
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

    fn events(&mut self) -> Vec<ToolEvent> {
        std::iter::from_fn(|| self.tools.poll()).collect()
    }

    fn steps(&mut self) -> Vec<String> {
        self.events().into_iter().filter_map(|e| if let ToolEvent::StepMade(n) = e { Some(n) } else { None }).collect()
    }

    /// The document matches the expected one; undo then redo gets back to it.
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
}

fn each_look(f: impl Fn(&mut Rig)) {
    for look in LOOKS {
        let mut r = Rig::new(look);
        f(&mut r);
    }
}

// ------------------------------------------------------------------ the view turned

/// An unturned view showing the plane of `v` with a margin `m` around it (plane pixel q is its pixel q + m).
fn plane_of(v: &View, d: &Document, m: i64) -> (Raster, i64) {
    let (w, h) = v.size();
    let mut p = View::new(w + 2 * m as u32, h + 2 * m as u32, v.scale()).unwrap();
    p.set_settings(v.settings().clone()).unwrap();
    p.fit(d);
    p.set_zoom(v.zoom(), None).unwrap();
    p.set_origin(v.origin().0 + m, v.origin().1 + m);
    assert_eq!(p.origin(), (v.origin().0 + m, v.origin().1 + m), "the plane view was clamped");
    (p.render(d).unwrap(), m)
}

/// What the view's documented rule gives at view pixel `(x, y)` from the plane.
fn turned_px(v: &View, plane: &Raster, m: i64, x: u32, y: u32) -> [u8; 3] {
    let (w, h) = v.size();
    let (cx, cy) = ((w / 2) as f64, (h / 2) as f64);
    let r = Affine::rotate(-v.rotation());
    let (dx, dy) = (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy);
    let (mut px, py) = (r.a * dx + r.b * dy, r.d * dx + r.e * dy);
    if v.flipped() {
        px = -px;
    }
    let (u, w2) = (cx + px - 0.5 + m as f64, cy + py - 0.5 + m as f64);
    let (fu, fv) = (u.floor(), w2.floor());
    let (wx, wy) = (((u - fu) * 256.0).round() as u32, ((w2 - fv) * 256.0).round() as u32);
    let b = plane.to_bytes();
    let pw = plane.width() as i64;
    let at = |i: i64, j: i64, c: usize| {
        let (i, j) = (i.clamp(0, pw - 1), j.clamp(0, plane.height() as i64 - 1));
        b[((j * pw + i) * 4) as usize + c] as u32
    };
    let (i, j) = (fu as i64, fv as i64);
    let mut out = [0u8; 3];
    for (c, o) in out.iter_mut().enumerate() {
        let top = at(i, j, c) * (256 - wx) + at(i + 1, j, c) * wx;
        let bot = at(i, j + 1, c) * (256 - wx) + at(i + 1, j + 1, c) * wx;
        *o = ((top * (256 - wy) + bot * wy + 32768) >> 16) as u8;
    }
    out
}

#[test]
fn turned_views_show_the_plane_by_the_rule() {
    let (mut d, _) = doc();
    d.select(SelectOp::Ellipse { x: 30.0, y: 25.0, w: 50.0, h: 40.0, antialias: true }, Combine::Replace).unwrap();
    for (turn, flip, scale, zoom) in [
        (90.0, false, 1.0, 2.0),
        (180.0, false, 1.5, 1.0),
        (270.0, true, 2.0, 0.75),
        (0.0, true, 1.0, 3.0),
        (33.0, false, 1.0, 2.0),
        (-47.5, true, 1.5, 0.4),
    ] {
        let mut v = View::new(181, 140, scale).unwrap();
        v.fit(&d);
        v.set_zoom(zoom, None).unwrap();
        v.set_rotation(turn).unwrap();
        v.set_flip(flip);
        let shown = v.render(&d).unwrap();
        let (plane, m) = plane_of(&v, &d, 200);
        let b = shown.to_bytes();
        for y in 0..shown.height() {
            for x in 0..shown.width() {
                let want = turned_px(&v, &plane, m, x, y);
                let k = ((y * shown.width() + x) * 4) as usize;
                assert_eq!(&b[k..k + 3], &want, "turn {turn} flip {flip} at ({x}, {y})");
            }
        }
    }
}

#[test]
fn turned_views_map_zoom_pan_and_fit() {
    let (d, _) = doc();
    for (turn, flip) in [(0.0, false), (30.0, false), (90.0, true), (215.0, false), (0.0, true)] {
        let mut v = View::new(300, 200, 1.5).unwrap();
        v.fit(&d);
        v.set_rotation(turn).unwrap();
        v.set_flip(flip);
        assert_eq!(v.rotation(), turn);
        assert_eq!(v.flipped(), flip);
        for &(x, y) in &[(0.0, 0.0), (37.5, 81.25), (199.0, 133.0)] {
            let (cx, cy) = v.to_canvas(x, y);
            let (sx, sy) = v.to_screen(cx, cy);
            assert!((sx - x).abs() < 1e-9 && (sy - y).abs() < 1e-9, "round trip {turn} {flip}");
            let (px, py) = v.pixel_at((x * 1.5) as i64, (y * 1.5) as i64);
            let (qx, qy) = v.to_canvas_px((x * 1.5).floor() + 0.5, (y * 1.5).floor() + 0.5);
            assert_eq!((px, py), (qx.floor() as i64, qy.floor() as i64));
        }
        // zooming about a point keeps the canvas point under it (to a physical pixel)
        let a = (120.0, 70.0);
        let c0 = v.to_canvas(a.0, a.1);
        v.set_zoom(3.0, Some(a)).unwrap();
        let s = v.to_screen(c0.0, c0.1);
        assert!((s.0 - a.0).hypot(s.1 - a.1) <= 1.0 / 1.5 + 1e-9, "zoom anchor {turn} {flip}: {s:?}");
        // panning moves the canvas with the pointer on the screen
        let c1 = v.to_canvas(100.0, 100.0);
        v.pan_by(10.0, -6.0).unwrap();
        let s = v.to_screen(c1.0, c1.1);
        assert!((s.0 - 110.0).hypot(s.1 - 94.0) <= 1.0, "pan {turn} {flip}: {s:?}");
        // fitting puts the turned canvas inside the view, centred
        v.fit(&d);
        for c in [(0.0, 0.0), (120.0, 0.0), (0.0, 90.0), (120.0, 90.0)] {
            let s = v.to_screen(c.0, c.1);
            assert!(s.0 >= -1.0 && s.1 >= -1.0 && s.0 <= 201.0 && s.1 <= 134.0, "fit {turn} {flip}: {s:?}");
        }
        let m = v.to_screen(60.0, 45.0);
        assert!((m.0 - 100.0).abs() <= 1.0 && (m.1 - 200.0 / 3.0).abs() <= 1.0, "fit centre {m:?}");
        assert!(v.set_rotation(f64::NAN).is_err());
    }
    let mut v = View::new(100, 100, 1.0).unwrap();
    v.set_rotation(-90.0).unwrap();
    assert_eq!(v.rotation(), 270.0);
    v.set_rotation(720.0).unwrap();
    assert_eq!(v.rotation(), 0.0);
}

#[test]
fn turning_draws_no_chunk_again() {
    let (d, _) = doc();
    let mut v = View::new(256, 256, 1.0).unwrap();
    v.fit(&d);
    v.set_rotation(90.0).unwrap();
    v.render(&d).unwrap();
    v.set_rotation(270.0).unwrap();
    v.update(&d);
    v.wait();
    // turning a square view by a half turn shows the same plane: no chunk is drawn again
    assert_eq!(v.progress(), (0, 0));
}

// ------------------------------------------------------------------ overlays

fn changed(a: &Raster, b: &Raster) -> Vec<(u32, u32)> {
    let (x, y) = (a.to_bytes(), b.to_bytes());
    (0..a.width() * a.height())
        .filter(|&k| x[k as usize * 4..k as usize * 4 + 4] != y[k as usize * 4..k as usize * 4 + 4])
        .map(|k| (k % a.width(), k / a.width()))
        .collect()
}

#[test]
fn handles_keep_their_size_on_the_screen() {
    let (d, _) = doc();
    for scale in [1.0, 1.5, 2.0] {
        let mut sizes = Vec::new();
        for (zoom, turn) in [(1.0, 0.0), (8.0, 0.0), (0.25, 0.0), (2.0, 45.0)] {
            let mut v = View::new(200, 200, scale).unwrap();
            v.fit(&d);
            v.set_zoom(zoom, None).unwrap();
            v.set_rotation(turn).unwrap();
            let before = v.render(&d).unwrap();
            let c = v.to_canvas(50.0, 50.0);
            v.set_overlay(vec![Overlay::Handle { x: c.0, y: c.1, kind: HandleKind::Square, hot: false }]).unwrap();
            let after = v.render(&d).unwrap();
            let ch = changed(&before, &after);
            let (x0, x1) = (ch.iter().map(|p| p.0).min().unwrap(), ch.iter().map(|p| p.0).max().unwrap());
            let (y0, y1) = (ch.iter().map(|p| p.1).min().unwrap(), ch.iter().map(|p| p.1).max().unwrap());
            sizes.push((x1 - x0 + 1, y1 - y0 + 1));
            // a black border and a white inside, square on the screen
            let b = after.to_bytes();
            let k = |x: u32, y: u32| ((y * 200 + x) * 4) as usize;
            assert_eq!(&b[k(x0, y0)..k(x0, y0) + 3], &[0, 0, 0]);
            let (mx, my) = ((x0 + x1) / 2, (y0 + y1) / 2);
            assert_eq!(&b[k(mx, my)..k(mx, my) + 3], &[255, 255, 255]);
        }
        let side = (7.0 * scale).round() as u32 | 1;
        assert!(sizes.iter().all(|&s| s == (side, side)), "scale {scale}: {sizes:?}");
    }
}

#[test]
fn overlay_lines_ants_and_shading() {
    let (d, _) = doc();
    let mut v = View::new(200, 160, 1.0).unwrap();
    v.fit(&d);
    v.set_zoom(1.0, None).unwrap();
    v.set_origin(10, 10);
    let before = v.render(&d).unwrap();
    // a solid line along a row: one sharp row of its colour
    v.set_overlay(vec![Overlay::Path {
        points: vec![(5.0, 30.0), (95.0, 30.0)],
        closed: false,
        line: OverlayLine::Solid([255, 0, 0, 255]),
    }])
    .unwrap();
    let after = v.render(&d).unwrap();
    let ch = changed(&before, &after);
    assert!(ch.iter().all(|p| p.1 == 40), "one row: {:?}", &ch[..4.min(ch.len())]);
    assert_eq!(ch.len(), 91); // pixel centres 15 to 105 (square ends)
    let b = after.to_bytes();
    assert!(ch.iter().all(|&(x, y)| b[((y * 200 + x) * 4) as usize..][..3] == [255, 0, 0]));
    // ants: black and white dashes of four pixels, moving with the phase
    v.set_overlay(vec![Overlay::Path {
        points: vec![(5.0, 30.0), (95.0, 30.0)],
        closed: false,
        line: OverlayLine::Ants,
    }])
    .unwrap();
    let a0 = v.render(&d).unwrap().to_bytes();
    let row = |b: &[u8]| (15..105u32).map(|x| b[((40 * 200 + x) * 4) as usize]).collect::<Vec<u8>>();
    let r0 = row(&a0);
    assert_eq!(&r0[..9], &[0, 0, 0, 0, 255, 255, 255, 255, 0]);
    v.set_ants_phase(1);
    let r1 = row(&v.render(&d).unwrap().to_bytes());
    assert_eq!(&r1[..9], &[0, 0, 0, 255, 255, 255, 255, 0, 0]);
    // shading: outside the polygon darkened by half, inside untouched
    v.set_ants_phase(0);
    v.set_overlay(vec![Overlay::Shade { points: vec![(20.0, 20.0), (60.0, 20.0), (60.0, 50.0), (20.0, 50.0)] }])
        .unwrap();
    let s = v.render(&d).unwrap().to_bytes();
    let o = before.to_bytes();
    let k = |x: u32, y: u32| ((y * 200 + x) * 4) as usize;
    assert_eq!(s[k(50, 50)], o[k(50, 50)]);
    assert_eq!(s[k(5, 5)] as u32, (o[k(5, 5)] as u32 * 128 + 128) >> 8);
    // bad values change nothing
    assert!(v.set_overlay(vec![Overlay::Handle { x: f64::NAN, y: 0.0, kind: HandleKind::Round, hot: true }]).is_err());
    assert_eq!(v.overlay().len(), 1);
    assert!(v
        .set_overlay(vec![Overlay::Path {
            points: vec![(0.0, 0.0); (1 << 20) + 1],
            closed: false,
            line: OverlayLine::Ants
        }])
        .is_err());
    // far points and huge shapes are cut, not drawn for ever
    v.set_overlay(vec![
        Overlay::Path { points: vec![(-1e12, -1e12), (1e12, 1e12)], closed: true, line: OverlayLine::Contrast },
        Overlay::Ellipse { x: -1e9, y: -1e9, w: 2e9, h: 2e9, line: OverlayLine::Ants },
        Overlay::Handle { x: 1e15, y: 0.0, kind: HandleKind::Round, hot: false },
    ])
    .unwrap();
    v.render(&d).unwrap();
}

// ------------------------------------------------------------------ the selection tools

#[test]
fn marquee_selects_the_box_drawn() {
    each_look(|r| {
        r.tools.set_tool(Tool::Marquee);
        r.drag((10.3, 12.6), (40.2, 30.9), N);
        r.want
            .select(SelectOp::Rect { x: 10.0, y: 13.0, w: 30.0, h: 18.0, antialias: false }, Combine::Replace)
            .unwrap();
        assert_eq!(r.steps(), ["select rectangle"]);
        r.check();
        // the overlay showed while dragging and is gone
        assert!(r.view.overlay().is_empty());
        // Shift at the press adds; Shift held makes it square
        r.drag((60.2, 50.1), (80.4, 55.3), Mods::SHIFT);
        r.want.select(SelectOp::Rect { x: 60.0, y: 50.0, w: 20.0, h: 20.0, antialias: false }, Combine::Add).unwrap();
        r.check();
        // Alt at the press subtracts; Alt held draws from the centre
        r.drag((30.0, 25.0), (34.0, 28.0), Mods::ALT);
        r.want
            .select(SelectOp::Rect { x: 26.0, y: 22.0, w: 8.0, h: 6.0, antialias: false }, Combine::Subtract)
            .unwrap();
        r.check();
        // both intersect
        r.drag((0.0, 0.0), (70.0, 70.0), Mods::SHIFT | Mods::ALT);
        r.want
            .select(SelectOp::Rect { x: -70.0, y: -70.0, w: 140.0, h: 140.0, antialias: false }, Combine::Intersect)
            .unwrap();
        r.check();
        // a click deselects
        r.click((100.0, 80.0), N);
        r.want.select(SelectOp::None, Combine::Replace).unwrap();
        assert_eq!(r.steps(), ["select rectangle", "select rectangle", "select rectangle", "deselect"]);
        r.check();
    });
}

#[test]
fn marquee_modifiers_change_midway() {
    each_look(|r| {
        r.tools.set_tool(Tool::Marquee);
        r.press((20.0, 20.0), N);
        r.move_to((30.0, 40.0), N);
        r.move_to((32.0, 44.0), Mods::SHIFT); // square from here
        assert!(r.events().iter().any(|e| matches!(e, ToolEvent::Status(_))));
        r.move_to((32.0, 44.0), Mods::SHIFT | Mods::ALT); // and from the centre
        r.release((32.0, 44.0), Mods::SHIFT | Mods::ALT);
        r.want
            .select(SelectOp::Rect { x: -4.0, y: -4.0, w: 48.0, h: 48.0, antialias: false }, Combine::Replace)
            .unwrap();
        r.check();
        // Space held moves the marquee
        r.press((50.0, 50.0), N);
        r.move_to((60.0, 58.0), N);
        r.send(Input::key(BK_K_SPACE, true, N));
        r.move_to((70.0, 60.0), N);
        r.send(Input::key(BK_K_SPACE, false, N));
        r.move_to((75.0, 66.0), N);
        r.release((75.0, 66.0), N);
        // the start moved by (10, 2): the box from (60, 52) to (75, 66)
        r.want
            .select(SelectOp::Rect { x: 60.0, y: 52.0, w: 15.0, h: 14.0, antialias: false }, Combine::Replace)
            .unwrap();
        r.check();
        assert_eq!(r.tools.active_tool(), Tool::Marquee, "Space in a drag chose no tool");
        // ellipses
        let mut o = r.tools.options().clone();
        o.marquee.shape = MarqueeShape::Ellipse;
        r.tools.set_options(o).unwrap();
        r.drag((10.0, 10.0), (50.0, 40.0), N);
        r.want
            .select(SelectOp::Ellipse { x: 10.0, y: 10.0, w: 40.0, h: 30.0, antialias: true }, Combine::Replace)
            .unwrap();
        r.check();
    });
}

#[test]
fn lassos_select_what_was_drawn() {
    each_look(|r| {
        r.tools.set_tool(Tool::Lasso);
        let pts = [(10.0, 10.0), (50.0, 12.0), (55.0, 40.0), (30.0, 55.0), (12.0, 35.0)];
        r.press(pts[0], N);
        for &p in &pts[1..] {
            r.move_to(p, N);
        }
        assert!(!r.view.overlay().is_empty());
        r.release(pts[4], N);
        // the points the controller took: the canvas points under the screen points sent
        let got: Vec<[f32; 2]> = pts
            .iter()
            .map(|&c| {
                let s = r.at(c);
                let q = r.view.to_canvas(s.0, s.1);
                [q.0 as f32, q.1 as f32]
            })
            .collect();
        r.want.select(SelectOp::Lasso { points: got, antialias: true }, Combine::Replace).unwrap();
        assert_eq!(r.steps(), ["lasso"]);
        r.check();
        // polygonal: clicks, Backspace takes one back, a click on the first corner closes
        r.tools.run_command(&mut r.hist, &mut r.view, "tool.lasso_mode").unwrap();
        assert!(r.tools.options().lasso.polygon);
        for p in [(20.0, 20.0), (80.0, 22.0), (99.0, 99.0)] {
            r.click(p, Mods::SHIFT);
        }
        r.key(BK_K_BACKSPACE, N);
        r.click((60.0, 70.0), N);
        assert!(r.tools.busy());
        r.click((20.0, 20.0), N);
        assert!(!r.tools.busy());
        let q = |r: &Rig, c: (f64, f64)| {
            let s = r.at(c);
            let q = r.view.to_canvas(s.0, s.1);
            [q.0 as f32, q.1 as f32]
        };
        let poly = vec![q(r, (20.0, 20.0)), q(r, (80.0, 22.0)), q(r, (60.0, 70.0))];
        r.want.select(SelectOp::Polygon { points: poly.clone(), antialias: true }, Combine::Add).unwrap();
        r.check();
        // Enter closes, Escape cancels
        for p in [(5.0, 5.0), (15.0, 5.0), (15.0, 15.0)] {
            r.click(p, N);
        }
        r.key(BK_K_RETURN, N);
        let poly = vec![q(r, (5.0, 5.0)), q(r, (15.0, 5.0)), q(r, (15.0, 15.0))];
        r.want.select(SelectOp::Polygon { points: poly, antialias: true }, Combine::Replace).unwrap();
        r.check();
        for p in [(100.0, 5.0), (110.0, 5.0), (110.0, 15.0)] {
            r.click(p, N);
        }
        r.key(BK_K_ESCAPE, N);
        assert!(!r.tools.busy());
        r.check();
    });
}

#[test]
fn the_wand_and_moving_the_outline() {
    each_look(|r| {
        r.tools.set_tool(Tool::Wand);
        r.click((30.5, 30.5), N);
        r.want.select(SelectOp::Wand(Wand::at(30, 30)), Combine::Replace).unwrap();
        assert_eq!(r.steps(), ["magic wand"]);
        r.check();
        // the current layer, not merged
        let mut o = r.tools.options().clone();
        o.wand.merged = false;
        o.wand.tolerance = 0.0;
        r.tools.set_options(o).unwrap();
        r.tools.set_layer(Some(r.ids[1]));
        r.click((5.5, 5.5), Mods::SHIFT);
        let mut w = Wand::at(5, 5);
        w.tolerance = 0.0;
        w.sample = brightkiln::imaging::doc::Sample::Layer(r.ids[1]);
        r.want.select(SelectOp::Wand(w), Combine::Add).unwrap();
        r.check();
        // a drag inside the selection moves its outline (one step), a click inside selects again
        r.drag((30.5, 30.5), (42.5, 23.5), N);
        r.want.select(SelectOp::Translate { dx: 12, dy: -7 }, Combine::Replace).unwrap();
        assert_eq!(r.steps(), ["magic wand", "move selection"]);
        r.check();
        // the wand off the canvas is refused
        r.click((-5.0, 10.0), N);
        assert!(r.events().iter().any(|e| matches!(e, ToolEvent::Refused(_))));
        r.check();
    });
}

#[test]
fn arrows_nudge_the_outline_and_the_layer() {
    each_look(|r| {
        r.tools.set_tool(Tool::Marquee);
        r.drag((10.0, 10.0), (30.0, 30.0), N);
        r.want
            .select(SelectOp::Rect { x: 10.0, y: 10.0, w: 20.0, h: 20.0, antialias: false }, Combine::Replace)
            .unwrap();
        r.key(BK_K_LEFT, N);
        r.key(BK_K_UP, Mods::SHIFT);
        r.want.select(SelectOp::Translate { dx: -1, dy: 0 }, Combine::Replace).unwrap();
        r.want.select(SelectOp::Translate { dx: 0, dy: -10 }, Combine::Replace).unwrap();
        assert_eq!(r.steps(), ["select rectangle", "move selection", "move selection"]);
        r.check();
        // the move tool nudges what is selected of the current layer
        r.tools.set_tool(Tool::Move);
        r.tools.set_layer(Some(r.ids[1]));
        r.key(BK_K_LEFT, N);
        r.want.move_selected(r.ids[1], false, -1, 0).unwrap();
        r.select_none();
        r.key(BK_K_UP, Mods::SHIFT);
        r.want.translate(r.ids[1], 0, -10, Parts::Both).unwrap();
        assert_eq!(r.steps(), ["move selected", "deselect", "move"]);
        r.check();
    });
}

impl Rig {
    fn select_none(&mut self) {
        self.tools.run_command(&mut self.hist, &mut self.view, "select.none").unwrap();
        self.want.select(SelectOp::None, Combine::Replace).unwrap();
    }
}

// ------------------------------------------------------------------ the move tool

#[test]
fn the_move_tool_picks_and_moves() {
    each_look(|r| {
        r.tools.set_tool(Tool::Move);
        // auto-select picks the card under the press
        r.drag((30.2, 30.2), (47.2, 18.2), N);
        assert_eq!(r.tools.layer(), Some(r.ids[1]));
        r.want.translate(r.ids[1], 17, -12, Parts::Both).unwrap();
        let ev = r.events();
        assert!(ev.contains(&ToolEvent::LayerChosen(r.ids[1])));
        assert!(ev.contains(&ToolEvent::StepMade("move".into())));
        assert_eq!(r.hist.undo_name(), Some("move"));
        r.check();
        // the badge, or its group
        r.drag((75.0, 55.0), (75.0, 75.0), N);
        r.want.translate(r.ids[3], 0, 20, Parts::Both).unwrap();
        r.check();
        let mut o = r.tools.options().clone();
        o.moving.groups = true;
        r.tools.set_options(o).unwrap();
        r.drag((75.0, 75.0), (95.0, 75.0), N);
        r.want.translate(r.ids[2], 20, 0, Parts::Both).unwrap();
        assert_eq!(r.tools.layer(), Some(r.ids[2]));
        r.check();
        // Shift keeps a move along an axis (changed midway)
        r.press((5.0, 5.0), N);
        r.move_to((25.0, 8.0), N);
        r.move_to((25.0, 9.0), Mods::SHIFT);
        r.release((25.0, 9.0), Mods::SHIFT);
        r.want.translate(r.ids[0], 20, 0, Parts::Both).unwrap();
        r.check();
        // a move of what is selected
        r.tools.set_tool(Tool::Marquee);
        r.drag((30.0, 30.0), (40.0, 40.0), N);
        r.want
            .select(SelectOp::Rect { x: 30.0, y: 30.0, w: 10.0, h: 10.0, antialias: false }, Combine::Replace)
            .unwrap();
        r.tools.set_tool(Tool::Move);
        let mut o = r.tools.options().clone();
        o.moving.auto_select = false;
        r.tools.set_options(o).unwrap();
        r.tools.set_layer(Some(r.ids[0]));
        r.drag((35.0, 35.0), (45.0, 50.0), N);
        r.want.move_selected(r.ids[0], false, 10, 15).unwrap();
        r.check();
    });
}

#[test]
fn cancelled_and_interrupted_moves_leave_the_document() {
    each_look(|r| {
        r.tools.set_tool(Tool::Move);
        let n = r.hist.undo_count();
        for how in 0..5 {
            r.press((30.0, 30.0), N);
            r.move_to((50.0, 50.0), N);
            // the document follows the drag live
            assert!(r.hist.document() != r.want.document());
            match how {
                0 => r.key(BK_K_ESCAPE, N),
                1 => r.send(Input::FocusLost),
                2 => r.send(Input::Deactivated),
                3 => r.send(Input::ModalOpened),
                _ => {
                    // a second pointer
                    let p = r.at((60.0, 60.0));
                    r.send(Input::Down {
                        pointer: 7,
                        device: Device::Touch,
                        button: Button::Primary,
                        at: Sample::at(p.0, p.1, 0.0),
                        mods: N,
                    });
                }
            }
            assert!(!r.tools.busy());
            assert!(!r.hist.in_step());
            assert_eq!(r.hist.undo_count(), n);
            r.check();
            // a release after it does nothing
            r.release((50.0, 50.0), N);
            r.check();
        }
        // leaving the view goes on; a move without the button held ends the drag there
        r.press((30.0, 30.0), N);
        r.move_to((40.0, 30.0), N);
        r.send(Input::Leave);
        r.move_to((50.0, 30.0), N);
        let p = r.at((60.0, 30.0));
        r.send(Input::drag(p.0, p.1, 99.0, false, N));
        assert!(!r.tools.busy());
        r.want.translate(r.ids[1], 20, 0, Parts::Both).unwrap();
        r.check();
        // undo, then redo
        r.tools.run_command(&mut r.hist, &mut r.view, "edit.undo").unwrap();
        assert!(r.hist.document() != r.want.document());
        r.tools.run_command(&mut r.hist, &mut r.view, "edit.redo").unwrap();
        r.check();
    });
}

#[test]
fn locked_and_missing_layers_are_refused() {
    let mut r = Rig::new(LOOKS[0]);
    r.tools.set_tool(Tool::Move);
    let mut o = r.tools.options().clone();
    o.moving.auto_select = false;
    r.tools.set_options(o).unwrap();
    r.drag((30.0, 30.0), (40.0, 40.0), N);
    assert!(r.events().iter().any(|e| matches!(e, ToolEvent::Refused(_))));
    r.hist.edit(r.ids[1], |l| l.locked = true).unwrap();
    r.want.edit(r.ids[1], |l| l.locked = true).unwrap();
    r.tools.set_layer(Some(r.ids[1]));
    r.drag((30.0, 30.0), (40.0, 40.0), N);
    r.key(BK_K_LEFT, N);
    let ev = r.events();
    assert_eq!(ev.iter().filter(|e| matches!(e, ToolEvent::Refused(_))).count(), 2);
    r.check();
    assert_eq!(r.tools.cursor(), ToolCursor::NotAllowed);
}

#[test]
fn guides_are_dragged_and_dropped() {
    each_look(|r| {
        let g0 = vec![Guide::Vertical(40.0), Guide::Horizontal(60.0)];
        r.hist.set_guides(g0.clone()).unwrap();
        r.want.set_guides(g0).unwrap();
        r.view.update(r.hist.document());
        r.events();
        r.tools.set_tool(Tool::Move);
        r.drag((40.0, 10.0), (52.3, 30.0), N);
        let moved = vec![Guide::Vertical(52.0), Guide::Horizontal(60.0)];
        assert_eq!(r.hist.document().guides(), &moved[..]);
        assert_eq!(r.view.guides(), &moved[..]);
        let ev = r.events();
        assert!(ev.contains(&ToolEvent::GuidesChanged));
        assert!(ev.contains(&ToolEvent::StepMade("move guide".into())));
        r.want.set_guides(moved).unwrap();
        r.check(); // one step, the layers untouched
                   // Escape puts it back, no step
        let n = r.hist.undo_count();
        r.press((10.0, 60.0), N);
        r.move_to((10.0, 70.0), N);
        assert_eq!(r.hist.document().guides()[1], Guide::Horizontal(70.0));
        r.key(BK_K_ESCAPE, N);
        assert_eq!(r.hist.document().guides()[1], Guide::Horizontal(60.0));
        assert_eq!(r.view.guides()[1], Guide::Horizontal(60.0));
        assert_eq!(r.hist.undo_count(), n);
        // dropped off the view, it goes
        r.press((10.0, 60.0), N);
        r.move_to((10.0, 65.0), N);
        r.send(Input::release(-50.0, -50.0, 1e3, N));
        assert_eq!(r.hist.document().guides(), &[Guide::Vertical(52.0)]);
        assert!(r.steps().contains(&"remove guide".to_string()));
        r.want.set_guides(vec![Guide::Vertical(52.0)]).unwrap();
        r.check();
        // undone, it comes back
        r.hist.undo().unwrap();
        assert_eq!(r.hist.document().guides().len(), 2);
        r.hist.redo().unwrap();
    });
}

#[test]
fn guides_come_out_of_rulers_and_snap() {
    each_look(|r| {
        let mut s = r.tools.settings().clone();
        s.options.general.snap = true;
        r.tools.set_settings(s).unwrap();
        r.events();
        // a vertical guide out of the left ruler: nothing until it moves, then on whole pixels
        let p = r.at((-30.0, 40.0));
        r.tools.guide_from_ruler(&mut r.hist, &mut r.view, 0, true, p).unwrap();
        assert!(r.hist.document().guides().is_empty());
        r.move_to((33.4, 40.0), N);
        assert_eq!(r.hist.document().guides(), &[Guide::Vertical(33.0)]);
        // near the canvas's centre (x 60) it snaps there
        let reach = 6.0 / r.view.zoom();
        r.move_to((60.0 + reach * 0.8, 40.0), N);
        assert_eq!(r.hist.document().guides(), &[Guide::Vertical(60.0)]);
        r.release((60.0 + reach * 0.8, 40.0), N);
        assert!(r.steps().contains(&"add guide".to_string()));
        r.want.set_guides(vec![Guide::Vertical(60.0)]).unwrap();
        r.check();
        // released outside the view: no guide, no step
        let n = r.hist.undo_count();
        let p = r.at((10.0, -30.0));
        r.tools.guide_from_ruler(&mut r.hist, &mut r.view, 0, false, p).unwrap();
        r.move_to((10.0, 20.0), N);
        assert_eq!(r.hist.document().guides().len(), 2);
        r.send(Input::release(-50.0, -50.0, 1e3, N));
        assert_eq!(r.hist.document().guides(), &[Guide::Vertical(60.0)]);
        assert_eq!(r.hist.undo_count(), n);
        assert!(r.tools.guide_from_ruler(&mut r.hist, &mut r.view, 0, true, (f64::NAN, 0.0)).is_err());
    });
}

// ------------------------------------------------------------------ the view tools

#[test]
fn pan_zoom_and_rotate_tools() {
    each_look(|r| {
        let s = r.view.scale();
        r.tools.set_tool(Tool::Pan);
        let o = r.view.origin();
        let p = (100.0, 100.0);
        r.send(Input::press(p.0, p.1, 0.0, N));
        r.send(Input::drag(p.0 + 20.0, p.1 - 10.0, 0.1, true, N));
        r.send(Input::release(p.0 + 20.0, p.1 - 10.0, 0.2, N));
        if r.view.rotation() == 0.0 && !r.view.flipped() {
            assert_eq!(r.view.origin(), (o.0 + (20.0 * s).round() as i64, o.1 - (10.0 * s).round() as i64));
        }
        assert!(r.events().contains(&ToolEvent::ViewChanged));
        // Escape mid-drag puts the view back
        let o = r.view.origin();
        r.send(Input::press(p.0, p.1, 1.0, N));
        r.send(Input::drag(p.0 + 50.0, p.1, 1.1, true, N));
        r.key(BK_K_ESCAPE, N);
        assert_eq!(r.view.origin(), o);
        // the zoom tool: a click zooms in a step about the point, Alt out
        r.tools.set_tool(Tool::Zoom);
        let z = r.view.zoom();
        let c = r.view.to_canvas(150.0, 120.0);
        r.send(Input::press(150.0, 120.0, 2.0, N));
        r.send(Input::release(150.0, 120.0, 2.05, N));
        assert!(r.view.zoom() > z);
        let q = r.view.to_screen(c.0, c.1);
        assert!((q.0 - 150.0).hypot(q.1 - 120.0) <= 1.0 / s + 1e-9);
        let zin = r.view.zoom();
        r.send(Input::press(150.0, 120.0, 4.0, Mods::ALT));
        r.send(Input::release(150.0, 120.0, 4.05, Mods::ALT));
        assert!(r.view.zoom() < zin);
        // scrubby: 100 logical pixels right doubles the zoom
        let z = r.view.zoom();
        r.send(Input::press(150.0, 120.0, 6.0, N));
        r.send(Input::drag(250.0, 120.0, 6.1, true, N));
        r.send(Input::release(250.0, 120.0, 6.2, N));
        assert!((r.view.zoom() / z - 2.0).abs() < 1e-9);
        // a box (scrubby off)
        let mut op = r.tools.options().clone();
        op.zoom.scrubby = false;
        r.tools.set_options(op).unwrap();
        let (a, b) = (r.at((10.0, 10.0)), r.at((30.0, 25.0)));
        r.send(Input::press(a.0, a.1, 8.0, N));
        r.send(Input::drag(b.0, b.1, 8.1, true, N));
        assert!(!r.view.overlay().is_empty());
        r.send(Input::release(b.0, b.1, 8.2, N));
        let m = r.view.to_screen(20.0, 17.5);
        let (w, h) = r.view.size();
        assert!((m.0 - (w / 2) as f64 / s).abs() <= 2.0 && (m.1 - (h / 2) as f64 / s).abs() <= 2.0, "{m:?}");
        // the rotate tool: a quarter turn around the centre, Shift snaps; a double click straightens
        r.tools.set_tool(Tool::RotateView);
        let rot = r.view.rotation();
        let (cx, cy) = ((w / 2) as f64 / s, (h / 2) as f64 / s);
        r.send(Input::press(cx + 100.0, cy, 10.0, N));
        r.send(Input::drag(cx, cy + 100.0, 10.1, true, N));
        r.send(Input::drag(cx - 3.0, cy + 100.0, 10.2, true, Mods::SHIFT));
        r.send(Input::release(cx - 3.0, cy + 100.0, 10.3, Mods::SHIFT));
        let sign = if r.view.flipped() { -1.0 } else { 1.0 };
        let a = 100f64.atan2(-3.0).to_degrees();
        let want = (((rot + sign * a) / 15.0).round() * 15.0).rem_euclid(360.0);
        assert!((r.view.rotation() - want).abs() < 1e-9, "{} {want}", r.view.rotation());
        r.send(Input::press(10.0, 10.0, 20.0, N));
        r.send(Input::release(10.0, 10.0, 20.1, N));
        r.send(Input::press(10.0, 10.0, 20.2, N));
        r.send(Input::release(10.0, 10.0, 20.3, N));
        assert_eq!(r.view.rotation(), 0.0);
        r.check();
    });
}

#[test]
fn the_wheel_and_temporary_tools() {
    let mut r = Rig::new(LOOKS[1]);
    let z = r.view.zoom();
    r.send(Input::Wheel { dx: 0.0, dy: -1.0, lines: true, x: 100.0, y: 80.0, mods: Mods::CTRL });
    assert!(r.view.zoom() > z);
    let o = r.view.origin();
    r.send(Input::Wheel { dx: 0.0, dy: 2.0, lines: true, x: 100.0, y: 80.0, mods: N });
    assert_eq!(r.view.origin(), (o.0, o.1 - (2.0 * 40.0 * 1.5) as i64));
    r.send(Input::Wheel { dx: 0.0, dy: 2.0, lines: false, x: 100.0, y: 80.0, mods: Mods::SHIFT });
    assert_eq!(r.view.origin(), (o.0 - 3, o.1 - 120));
    // Space holds the pan tool, the primary modifier the move tool for selection tools
    r.tools.set_tool(Tool::Marquee);
    r.events();
    r.send(Input::key(BK_K_SPACE, true, N));
    assert_eq!(r.tools.active_tool(), Tool::Pan);
    r.send(Input::Key { key: BK_K_SPACE, down: true, repeat: true, time: 0.0, mods: N });
    assert_eq!(r.tools.cursor(), ToolCursor::Grab);
    // released during a drag: back once the drag ends
    r.send(Input::press(100.0, 100.0, 0.0, N));
    r.send(Input::key(BK_K_SPACE, false, N));
    assert_eq!(r.tools.active_tool(), Tool::Pan);
    r.send(Input::release(110.0, 100.0, 0.1, N));
    assert_eq!(r.tools.active_tool(), Tool::Marquee);
    r.send(Input::Mods(Mods::CTRL));
    assert_eq!(r.tools.active_tool(), Tool::Move);
    r.send(Input::Mods(N));
    assert_eq!(r.tools.active_tool(), Tool::Marquee);
    // a Mac's primary is Cmd
    r.tools.set_platform(Platform::Mac);
    r.send(Input::Mods(Mods::CTRL));
    assert_eq!(r.tools.active_tool(), Tool::Marquee);
    r.send(Input::Mods(Mods::SUPER));
    assert_eq!(r.tools.active_tool(), Tool::Move);
    // focus lost lets go of held keys
    r.send(Input::FocusLost);
    assert_eq!(r.tools.active_tool(), Tool::Marquee);
    let changes: Vec<ToolEvent> =
        r.events().into_iter().filter(|e| matches!(e, ToolEvent::ToolChanged { .. })).collect();
    assert_eq!(
        changes,
        [
            ToolEvent::ToolChanged { tool: Tool::Pan, temporary: true },
            ToolEvent::ToolChanged { tool: Tool::Marquee, temporary: false },
            ToolEvent::ToolChanged { tool: Tool::Move, temporary: true },
            ToolEvent::ToolChanged { tool: Tool::Marquee, temporary: false },
            ToolEvent::ToolChanged { tool: Tool::Move, temporary: true },
            ToolEvent::ToolChanged { tool: Tool::Marquee, temporary: false },
        ]
    );
    // the middle button pans with any tool
    let o = r.view.origin();
    r.send(Input::Down {
        pointer: 0,
        device: Device::Mouse,
        button: Button::Middle,
        at: Sample::at(50.0, 50.0, 30.0),
        mods: N,
    });
    r.send(Input::Move {
        pointer: 0,
        device: Device::Mouse,
        buttons: 4,
        samples: vec![Sample::at(60.0, 50.0, 30.1)],
        mods: N,
    });
    r.send(Input::Up { pointer: 0, button: Button::Middle, at: Sample::at(60.0, 50.0, 30.2), mods: N });
    assert_eq!(r.view.origin(), (o.0 + 15, o.1));
    r.check();
}

// ------------------------------------------------------------------ commands, status, scripts, options

#[test]
fn commands_reach_the_tools_through_a_ui() {
    let mut ui = Ui::new(400, 300);
    ui.set_platform(Platform::Other);
    Tools::install(&mut ui, Scope::Global).unwrap();
    Tools::install(&mut ui, Scope::Global).unwrap(); // twice changes nothing
    assert_eq!(ui.command_count(), Tools::commands().len());
    let mut r = Rig::new(LOOKS[0]);
    let run = |r: &mut Rig, ui: &mut Ui, key: i32, mods: Mods| {
        assert!(ui.key(key, true, mods));
        while let Some(e) = ui.poll() {
            if let UiEventKind::Command { command } = e.kind {
                let name = ui.command_name(command).unwrap().to_string();
                assert!(r.tools.run_command(&mut r.hist, &mut r.view, &name).unwrap());
            }
        }
    };
    use brightkiln::keys::{BK_K_0, BK_K_A, BK_K_EQUALS, BK_K_L, BK_K_M, BK_K_W, BK_K_Z};
    run(&mut r, &mut ui, BK_K_M, N);
    assert_eq!(r.tools.tool(), Tool::Marquee);
    run(&mut r, &mut ui, BK_K_M, Mods::SHIFT);
    assert_eq!(r.tools.options().marquee.shape, MarqueeShape::Ellipse);
    run(&mut r, &mut ui, BK_K_W, N);
    assert_eq!(r.tools.tool(), Tool::Wand);
    run(&mut r, &mut ui, BK_K_L, N);
    assert_eq!(r.tools.tool(), Tool::Lasso);
    let z = r.view.zoom();
    run(&mut r, &mut ui, BK_K_EQUALS, Mods::CTRL);
    assert!(r.view.zoom() > z);
    run(&mut r, &mut ui, BK_K_0, Mods::CTRL);
    run(&mut r, &mut ui, BK_K_A, Mods::CTRL);
    r.want.select(SelectOp::All, Combine::Replace).unwrap();
    r.check();
    run(&mut r, &mut ui, BK_K_Z, Mods::CTRL);
    r.want.undo().unwrap();
    r.check();
    run(&mut r, &mut ui, BK_K_Z, Mods::CTRL | Mods::SHIFT);
    r.want.redo().unwrap();
    r.check();
    for name in [
        "select.invert",
        "view.flip",
        "view.reset_rotation",
        "view.actual_size",
        "view.zoom_out",
        "tool.cancel",
        "tool.finish",
    ] {
        assert!(r.tools.run_command(&mut r.hist, &mut r.view, name).unwrap());
    }
    r.want.select(SelectOp::Invert, Combine::Replace).unwrap();
    r.check();
    assert!(!r.tools.run_command(&mut r.hist, &mut r.view, "nothing").unwrap());
    // every tool has its command
    for t in Tool::ALL {
        assert!(r.tools.run_command(&mut r.hist, &mut r.view, &format!("tool.{}", t.name())).unwrap());
        assert_eq!(r.tools.tool(), t);
        assert_eq!(Tool::from_name(t.name()), Some(t));
    }
    // undo while a gesture is under way cancels it
    r.select_none();
    r.tools.set_tool(Tool::Move);
    r.press((30.0, 30.0), N);
    r.move_to((40.0, 40.0), N);
    r.tools.run_command(&mut r.hist, &mut r.view, "edit.undo").unwrap();
    assert!(!r.tools.busy());
    r.check();
}

#[test]
fn the_status_follows_the_pointer() {
    let mut r = Rig::new(LOOKS[2]);
    let p = r.at((30.5, 25.5));
    r.send(Input::drag(p.0, p.1, 0.0, false, N));
    let st: Vec<_> =
        r.events().into_iter().filter_map(|e| if let ToolEvent::Status(s) = e { Some(s) } else { None }).collect();
    let s = st.last().unwrap();
    assert_eq!(s.pixel, Some((30, 25)));
    let px = picture(40, 30).get_pixel(10, 5).unwrap().map(|v| (v * 255.0).round() as u16);
    assert_eq!(s.color, Some(px));
    assert_eq!(s.selection, None);
    // a marquee being drawn shows its box
    r.tools.set_tool(Tool::Marquee);
    r.press((10.0, 10.0), N);
    r.move_to((25.0, 40.0), N);
    let st: Vec<_> =
        r.events().into_iter().filter_map(|e| if let ToolEvent::Status(s) = e { Some(s) } else { None }).collect();
    assert_eq!(st.last().unwrap().selection, Some((10, 10, 15, 30)));
    r.release((25.0, 40.0), N);
    r.send(Input::Leave);
    let st: Vec<_> =
        r.events().into_iter().filter_map(|e| if let ToolEvent::Status(s) = e { Some(s) } else { None }).collect();
    let s = st.last().unwrap();
    assert_eq!((s.position, s.color, s.selection), (None, None, Some((10, 10, 15, 30))));
    // the cursors
    r.send(Input::drag(p.0, p.1, 5.0, false, Mods::SHIFT));
    assert_eq!(r.tools.cursor(), ToolCursor::CrosshairAdd);
    let q = r.at((15.0, 15.0));
    r.send(Input::drag(q.0, q.1, 6.0, false, N));
    assert_eq!(r.tools.cursor(), ToolCursor::Move);
    assert_eq!(ToolCursor::Move.shape(), brightkiln::cursor::BK_CURSOR_MOVE);
}

#[test]
fn scripts_recorded_from_gestures_play_back() {
    for look in LOOKS {
        let mut r = Rig::new(look);
        r.hist.record();
        r.tools.set_tool(Tool::Marquee);
        r.drag((10.0, 10.0), (60.0, 50.0), N);
        r.tools.set_tool(Tool::Move);
        // a drag that passes through many places makes one command
        r.press((30.0, 30.0), N);
        for k in 0..20 {
            r.move_to((30.0 + k as f64, 30.0 + (k % 7) as f64), N);
        }
        r.release((45.0, 33.0), N);
        r.press((50.0, 50.0), N);
        r.move_to((70.0, 70.0), N);
        r.key(BK_K_ESCAPE, N);
        r.tools.set_tool(Tool::Lasso);
        r.drag((70.0, 10.0), (100.0, 40.0), Mods::SHIFT);
        r.key(BK_K_LEFT, N);
        let script = r.hist.take_script().unwrap();
        let text = script.to_text().unwrap();
        assert_eq!(text.matches("\"move_selected\"").count(), 1, "{text}");
        let (d, _) = doc();
        let mut fresh = History::new(d, Default::default());
        script.play(&mut fresh, &PlayOptions::default()).unwrap();
        assert!(fresh.document() == r.hist.document(), "played back differently");
        assert_eq!(fresh.undo_count(), r.hist.undo_count());
    }
}

#[test]
fn options_and_presets_as_text() {
    let mut s = ToolSettings::default();
    s.options.general.nudge = 2;
    s.options.lasso.polygon = true;
    let mut w = s.options.clone();
    w.wand.tolerance = 5.5;
    w.wand.contiguous = false;
    s.presets.push(Preset::new("exact", Tool::Wand, &w));
    let text = s.to_text();
    let back = ToolSettings::from_text(&text).unwrap();
    assert_eq!(back, s.normalized());
    assert_eq!(back.to_text(), text);
    let mut t = Tools::new();
    t.set_settings(s.clone()).unwrap();
    assert!(t.apply_preset("exact"));
    assert_eq!((t.options().wand.tolerance, t.options().wand.contiguous, t.tool()), (5.5, false, Tool::Wand));
    assert!(!t.apply_preset("none"));
    let bad = [
        ("brightkiln tool 1\n", 1),
        ("brightkiln tools 1\nwand.tolerance = 300\n", 2),
        ("brightkiln tools 1\n# c\n\nwand.nothing = 1\n", 4),
        ("brightkiln tools 1\nmarquee.shape = star\n", 2),
        ("brightkiln tools 1\nzoom.scrubby = true\nzoom.scrubby = false\n", 3),
        ("brightkiln tools 1\npreset.a.wand.merged = true\npreset.a.zoom.scrubby = true\n", 3),
        ("brightkiln tools 1\npreset.a b.wand.merged = true\n", 2),
        ("brightkiln tools 1\npreset.p.general.nudge = 2\n", 2),
        ("brightkiln tools 1\njust words\n", 2),
        ("", 1),
    ];
    for (text, line) in bad {
        let e = ToolSettings::from_text(text).unwrap_err().to_string();
        assert!(e.contains(&format!("line {line}:")), "{text:?}: {e}");
    }
    let mut o = t.options().clone();
    o.general.snap_angle = 0.0;
    assert!(t.set_options(o).is_err());
    let mut s2 = s.clone();
    s2.presets.push(Preset::new("exact", Tool::Zoom, &w));
    assert!(t.set_settings(s2).is_err());
    let mut s3 = s;
    s3.presets.push(Preset::new("pan", Tool::Pan, &w));
    assert!(t.set_settings(s3).is_err());
}

#[test]
fn hostile_values_change_nothing() {
    let mut r = Rig::new(LOOKS[3]);
    r.tools.set_tool(Tool::Marquee);
    r.press((10.0, 10.0), N);
    let bad = [
        Input::press(f64::NAN, 1.0, 0.0, N),
        Input::press(1.0, f64::INFINITY, 0.0, N),
        Input::press(1e10, 1.0, 0.0, N),
        Input::press(1.0, 1.0, f64::NAN, N),
        Input::Move { pointer: 0, device: Device::Pen, buttons: 1, samples: vec![], mods: N },
        Input::Move {
            pointer: 0,
            device: Device::Pen,
            buttons: 1,
            samples: vec![Sample { pressure: 1.5, ..Sample::at(1.0, 1.0, 0.0) }],
            mods: N,
        },
        Input::Move {
            pointer: 0,
            device: Device::Pen,
            buttons: 1,
            samples: vec![Sample { tilt: [100.0, 0.0], ..Sample::at(1.0, 1.0, 0.0) }],
            mods: N,
        },
        Input::Move {
            pointer: 0,
            device: Device::Mouse,
            buttons: 1,
            samples: vec![Sample::at(1.0, 1.0, 0.0); 70000],
            mods: N,
        },
        Input::Wheel { dx: f64::NAN, dy: 0.0, lines: true, x: 0.0, y: 0.0, mods: N },
    ];
    for e in &bad {
        assert!(r.tools.event(&mut r.hist, &mut r.view, e).is_err());
        assert!(r.tools.busy());
    }
    // far but finite places are fine
    for e in [
        Input::drag(1e9, -1e9, 1.0, true, N),
        Input::drag(-1e9, 1e9, 1.0, true, Mods::SHIFT | Mods::ALT),
        Input::release(1e9, 1e9, 2.0, N),
        Input::Wheel { dx: 1e9, dy: -1e9, lines: true, x: 1e9, y: 0.0, mods: Mods::CTRL },
        Input::Wheel { dx: 1e9, dy: -1e9, lines: false, x: 1e9, y: 0.0, mods: Mods::CTRL },
        Input::Key { key: -5, down: true, repeat: false, time: 0.0, mods: Mods::ALL },
    ] {
        r.send(e);
    }
    // a selection 2e9 wide is clipped to the canvas
    assert!(r.hist.document().selection().is_some() || r.events().iter().any(|e| matches!(e, ToolEvent::Refused(_))));
}

#[test]
fn the_overlay_follows_the_gesture() {
    let mut r = Rig::new(LOOKS[0]);
    r.tools.set_tool(Tool::Marquee);
    r.press((10.0, 10.0), N);
    assert!(r.view.overlay().is_empty(), "nothing before the drag starts");
    r.move_to((40.0, 30.0), N);
    assert_eq!(
        r.view.overlay(),
        &[Overlay::Path {
            points: vec![(10.0, 10.0), (40.0, 10.0), (40.0, 30.0), (10.0, 30.0)],
            closed: true,
            line: OverlayLine::Ants
        }]
    );
    r.release((40.0, 30.0), N);
    assert!(r.view.overlay().is_empty());
    // the view draws it
    let (d, _) = doc();
    let mut v = View::new(200, 150, 1.0).unwrap();
    v.fit(&d);
    let plain = v.render(&d).unwrap();
    v.set_overlay(vec![Overlay::Ellipse { x: 10.0, y: 10.0, w: 50.0, h: 30.0, line: OverlayLine::Contrast }]).unwrap();
    assert!(!changed(&plain, &v.render(&d).unwrap()).is_empty());
    let _ = Rect { x: 0, y: 0, w: 1, h: 1 };
}

// ------------------------------------------------------------------ free transform (3c2)

use brightkiln::imaging::doc::Resampling;
use brightkiln::imaging::resample::{Projective, Sampler};

fn quad_map(rect: [f64; 4], q: [(f64, f64); 4]) -> Projective {
    Projective::quad(rect, q.map(|p| [p.0, p.1])).unwrap()
}

fn near(a: [(f64, f64); 4], b: [(f64, f64); 4]) -> bool {
    a.iter().zip(&b).all(|(p, q)| (p.0 - q.0).abs() < 1e-6 && (p.1 - q.1).abs() < 1e-6)
}

impl Rig {
    fn command(&mut self, name: &str) {
        assert!(self.tools.run_command(&mut self.hist, &mut self.view, name).unwrap(), "{name}");
    }

    /// Starts a free transform of the card.
    fn transform_card(&mut self) {
        self.tools.set_layer(Some(self.ids[1]));
        self.command("edit.free_transform");
        assert_eq!(self.tools.transform_quad(), Some([(20.0, 20.0), (60.0, 20.0), (60.0, 50.0), (20.0, 50.0)]));
    }

    /// Commits the transform with Enter and expects the card mapped from its box to `q`.
    fn commit_card(&mut self, want: [(f64, f64); 4]) {
        let q = self.tools.transform_quad().unwrap();
        assert!(near(q, want), "{q:?} {want:?}");
        // the preview: the card mapped bilinearly
        let mut pv = self.hist.document().clone();
        pv.transform(
            self.ids[1],
            &quad_map([20.0, 20.0, 40.0, 30.0], q),
            &Resampling::with(Sampler::Bilinear),
            Parts::Both,
        )
        .unwrap();
        assert!(self.tools.shown(&self.hist) == &pv, "the preview differs");
        self.key(BK_K_RETURN, N);
        assert!(!self.tools.busy());
        self.want
            .transform(self.ids[1], &quad_map([20.0, 20.0, 40.0, 30.0], q), &Resampling::default(), Parts::Both)
            .unwrap();
        assert_eq!(self.steps(), ["free transform"]);
        self.check();
    }
}

#[test]
fn free_transform_scales_by_its_handles() {
    each_look(|r| {
        r.transform_card();
        assert!(!r.view.overlay().is_empty());
        // a corner: the opposite one stays
        r.drag((60.0, 50.0), (80.0, 65.0), N);
        assert!(r.tools.busy(), "the transform stays open after a drag");
        r.commit_card([(20.0, 20.0), (80.0, 20.0), (80.0, 65.0), (20.0, 65.0)]);
        // Alt from the centre, then Shift keeping the proportions too, changed midway
        r.transform_card_again([(20.0, 20.0), (80.0, 20.0), (80.0, 65.0), (20.0, 65.0)]);
    });
}

impl Rig {
    fn transform_card_again(&mut self, _: [(f64, f64); 4]) {
        // the card is now 60 x 45 at (20, 20): a fresh transform's box is its content
        self.tools.set_layer(Some(self.ids[1]));
        self.command("edit.free_transform");
        let q0 = self.tools.transform_quad().unwrap();
        let (x0, y0, x1, y1) = (q0[0].0, q0[0].1, q0[2].0, q0[2].1);
        let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        self.press((x1, y0), Mods::ALT);
        self.move_to((x1 + 10.0, y0 - 5.0), Mods::ALT);
        let (hw, hh) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
        let (s, t) = ((hw + 10.0) / hw, (hh + 5.0) / hh);
        let q = self.tools.transform_quad().unwrap();
        assert!(near(
            q,
            [
                (mx - s * hw, my - t * hh),
                (mx + s * hw, my - t * hh),
                (mx + s * hw, my + t * hh),
                (mx - s * hw, my + t * hh)
            ]
        ));
        self.move_to((x1 + 10.0, y0 - 5.0), Mods::ALT | Mods::SHIFT);
        self.release((x1 + 10.0, y0 - 5.0), Mods::ALT | Mods::SHIFT);
        let m = (s + t) / 2.0;
        let want = [
            (mx - m * hw, my - m * hh),
            (mx + m * hw, my - m * hh),
            (mx + m * hw, my + m * hh),
            (mx - m * hw, my + m * hh),
        ];
        let q = self.tools.transform_quad().unwrap();
        assert!(near(q, want), "{q:?}");
        self.key(BK_K_RETURN, N);
        self.want
            .transform(self.ids[1], &quad_map([x0, y0, x1 - x0, y1 - y0], q), &Resampling::default(), Parts::Both)
            .unwrap();
        self.check();
    }
}

#[test]
fn free_transform_moves_turns_and_distorts() {
    each_look(|r| {
        // inside moves; arrows too
        r.transform_card();
        r.drag((30.0, 30.0), (45.0, 40.0), N);
        r.key(brightkiln::keys::BK_K_RIGHT, N);
        r.key(brightkiln::keys::BK_K_RIGHT, Mods::SHIFT);
        r.commit_card([(46.0, 30.0), (86.0, 30.0), (86.0, 60.0), (46.0, 60.0)]);
        r.hist.undo().unwrap();
        r.want.undo().unwrap();
        // outside turns about the pivot, Shift snaps
        r.transform_card();
        r.press((80.0, 35.0), N);
        r.move_to((40.0, 74.0), N);
        r.move_to((41.0, 75.0), Mods::SHIFT);
        r.release((41.0, 75.0), Mods::SHIFT);
        let t = |p: (f64, f64)| {
            let a = Affine::rotate_about(90.0, 40.0, 35.0);
            a.apply(p.0, p.1)
        };
        r.commit_card([t((20.0, 20.0)), t((60.0, 20.0)), t((60.0, 50.0)), t((20.0, 50.0))]);
        r.hist.undo().unwrap();
        r.want.undo().unwrap();
        // the pivot moved first, then a turn about it
        r.transform_card();
        r.drag((40.0, 35.0), (20.0, 20.0), N);
        r.press((80.0, 20.0), N);
        r.move_to((20.0, 80.0), Mods::SHIFT);
        r.release((20.0, 80.0), Mods::SHIFT);
        let t = |p: (f64, f64)| Affine::rotate_about(90.0, 20.0, 20.0).apply(p.0, p.1);
        r.commit_card([t((20.0, 20.0)), t((60.0, 20.0)), t((60.0, 50.0)), t((20.0, 50.0))]);
        r.hist.undo().unwrap();
        r.want.undo().unwrap();
        // the primary modifier distorts a corner alone: a perspective
        r.transform_card();
        r.drag((20.0, 50.0), (10.0, 62.0), Mods::CTRL);
        r.drag((60.0, 50.0), (66.0, 58.0), N); // a distorted box's corners move alone
        r.commit_card([(20.0, 20.0), (60.0, 20.0), (66.0, 58.0), (10.0, 62.0)]);
        // edges
        r.hist.undo().unwrap();
        r.want.undo().unwrap();
        r.transform_card();
        r.drag((60.0, 35.0), (70.0, 37.0), N);
        r.drag((45.0, 20.0), (46.0, 25.0), Mods::ALT);
        r.commit_card([(20.0, 25.0), (70.0, 25.0), (70.0, 45.0), (20.0, 45.0)]);
    });
}

#[test]
fn free_transform_is_cancelled_interrupted_and_committed() {
    each_look(|r| {
        // Escape: nothing changed
        r.transform_card();
        r.drag((60.0, 50.0), (90.0, 70.0), N);
        assert!(r.tools.shown(&r.hist) != r.hist.document());
        r.key(BK_K_ESCAPE, N);
        assert!(!r.tools.busy());
        assert!(r.tools.shown(&r.hist) == r.hist.document());
        assert!(r.steps().is_empty());
        r.check();
        // an interruption puts back the drag, the transform stays open
        r.transform_card();
        r.drag((60.0, 50.0), (70.0, 60.0), N);
        r.press((30.0, 30.0), N);
        r.move_to((50.0, 50.0), N);
        r.send(Input::FocusLost);
        assert!(r.tools.busy());
        let p = r.at((70.0, 40.0));
        r.send(Input::Down {
            pointer: 3,
            device: Device::Pen,
            button: Button::Primary,
            at: Sample::at(p.0, p.1, 0.0),
            mods: N,
        });
        // a tool chosen commits it
        r.command("tool.marquee");
        assert!(!r.tools.busy());
        r.want
            .transform(
                r.ids[1],
                &quad_map([20.0, 20.0, 40.0, 30.0], [(20.0, 20.0), (70.0, 20.0), (70.0, 60.0), (20.0, 60.0)]),
                &Resampling::default(),
                Parts::Both,
            )
            .unwrap();
        r.check();
        // undo with a transform open cancels it
        r.transform_card_at();
        r.command("edit.undo");
        assert!(!r.tools.busy());
        r.check();
        // what is selected of a pixel layer
        r.tools.set_tool(Tool::Marquee);
        r.drag((25.0, 25.0), (45.0, 40.0), N);
        r.want
            .select(SelectOp::Rect { x: 25.0, y: 25.0, w: 20.0, h: 15.0, antialias: false }, Combine::Replace)
            .unwrap();
        r.tools.set_layer(Some(r.ids[0]));
        r.command("edit.free_transform");
        assert_eq!(r.tools.transform_quad(), Some([(25.0, 25.0), (45.0, 25.0), (45.0, 40.0), (25.0, 40.0)]));
        r.drag((45.0, 40.0), (55.0, 45.0), N);
        // a double click inside commits
        let (p, t) = (r.at((30.0, 30.0)), r.tick());
        for k in 0..2 {
            r.send(Input::press(p.0, p.1, t + k as f64 * 0.1, N));
            r.send(Input::release(p.0, p.1, t + k as f64 * 0.1 + 0.05, N));
        }
        assert!(!r.tools.busy());
        let m = quad_map([25.0, 25.0, 20.0, 15.0], [(25.0, 25.0), (55.0, 25.0), (55.0, 45.0), (25.0, 45.0)]);
        r.want.transform_selected(r.ids[0], false, &m, &Resampling::default()).unwrap();
        r.check();
        // nothing to transform, or no layer
        r.tools.set_layer(None);
        r.command("edit.free_transform");
        assert!(r.events().iter().any(|e| matches!(e, ToolEvent::Refused(_))));
        assert!(!r.tools.busy());
    });
}

impl Rig {
    fn transform_card_at(&mut self) {
        self.tools.set_layer(Some(self.ids[1]));
        self.command("edit.free_transform");
        assert!(self.tools.busy());
        let q = self.tools.transform_quad().unwrap();
        let c = ((q[0].0 + q[2].0) / 2.0, (q[0].1 + q[2].1) / 2.0);
        self.drag(c, (c.0 + 10.0, c.1), N);
    }
}

// ------------------------------------------------------------------ crop (3c2)

/// What a crop of a box (centre, size, turn) does, as the documentation says.
fn crop_cmds(h: &mut History, centre: (f64, f64), w: u32, hh: u32, theta: f64, delete: bool) {
    h.begin("crop");
    let mut c = centre;
    if theta != 0.0 {
        let (dw, dh) = (h.document().width(), h.document().height());
        let t = Affine::rotate_about((-theta).rem_euclid(360.0), dw as f64 / 2.0, dh as f64 / 2.0);
        let b = t.bounds(dw, dh).unwrap();
        c = t.then(&Affine::translate(-(b.x as f64), -(b.y as f64))).apply(c.0, c.1);
        h.rotate(-theta, &Resampling::default()).unwrap();
    }
    let r = Rect {
        x: (c.0 - w as f64 / 2.0).round() as i32,
        y: (c.1 - hh as f64 / 2.0).round() as i32,
        w: w as i32,
        h: hh as i32,
    };
    h.crop(r, delete).unwrap();
    h.end().unwrap();
}

#[test]
fn crop_boxes_are_drawn_changed_and_committed() {
    each_look(|r| {
        r.tools.set_tool(Tool::Crop);
        r.drag((10.4, 10.2), (70.6, 50.4), N);
        assert_eq!(r.tools.crop_box(), Some(((40.5, 30.0), 61, 40, 0.0)));
        assert!(r.view.overlay().iter().any(|o| matches!(o, Overlay::Shade { .. })));
        // a corner, then Shift keeping the proportions; inside moves on whole pixels
        r.drag((71.0, 50.0), (81.2, 60.3), N);
        assert_eq!(r.tools.crop_box(), Some(((45.5, 35.0), 71, 50, 0.0)));
        // 81 x 52 kept at the proportions of 71 x 50: the larger factor, 81 / 71
        r.drag((81.0, 60.0), (91.0, 62.0), Mods::SHIFT);
        assert_eq!(r.tools.crop_box(), Some(((50.5, 38.5), 81, 57, 0.0)));
        r.drag((50.0, 40.0), (47.4, 38.6), N);
        assert_eq!(r.tools.crop_box(), Some(((47.5, 37.5), 81, 57, 0.0)));
        // an edge
        r.drag((47.5, 9.0), (47.5, 5.0), N);
        assert_eq!(r.tools.crop_box(), Some(((47.5, 35.5), 81, 61, 0.0)));
        r.key(BK_K_RETURN, N);
        crop_cmds(&mut r.want, (47.5, 35.5), 81, 61, 0.0, true);
        assert_eq!(r.steps(), ["crop"]);
        r.check();
        r.hist.undo().unwrap();
        r.want.undo().unwrap();
        // Escape drops the box; a click without one makes none
        r.drag((10.0, 10.0), (50.0, 50.0), N);
        r.key(BK_K_ESCAPE, N);
        assert!(!r.tools.busy());
        r.click((30.0, 30.0), N);
        assert!(!r.tools.busy());
        r.check();
        // kept pixels, a double click inside
        let mut o = r.tools.options().clone();
        o.crop.delete = false;
        r.tools.set_options(o).unwrap();
        r.drag((20.0, 20.0), (100.0, 80.0), N);
        let (p, t) = (r.at((50.0, 50.0)), r.tick());
        for k in 0..2 {
            r.send(Input::press(p.0, p.1, t + k as f64 * 0.1, N));
            r.send(Input::release(p.0, p.1, t + k as f64 * 0.1 + 0.05, N));
        }
        crop_cmds(&mut r.want, (60.0, 50.0), 80, 60, 0.0, false);
        r.check();
    });
}

#[test]
fn crop_boxes_turn_and_straighten() {
    each_look(|r| {
        r.tools.set_tool(Tool::Crop);
        r.drag((20.0, 20.0), (100.0, 70.0), N);
        // outside turns about the box's centre, Shift snaps
        let c = (60.0, 45.0);
        let a = Affine::rotate_about(-20.0, c.0, c.1).apply(110.0, 45.0);
        r.press((110.0, 45.0), N);
        r.move_to(a, N);
        r.move_to(a, Mods::SHIFT);
        r.release(a, Mods::SHIFT);
        let (centre, w, h, theta) = r.tools.crop_box().unwrap();
        assert_eq!((centre, w, h), (c, 80, 50));
        assert!((theta + 15.0).abs() < 1e-9, "{theta}");
        r.key(BK_K_RETURN, N);
        crop_cmds(&mut r.want, c, 80, 50, theta, true);
        r.check();
        r.hist.undo().unwrap();
        r.want.undo().unwrap();
        // the primary modifier draws a line to straighten: a level line, the box the whole canvas
        r.drag((10.0, 10.0), (60.0, 20.0), Mods::CTRL);
        let (centre, w, h, theta) = r.tools.crop_box().unwrap();
        assert_eq!((centre, w, h), ((60.0, 45.0), 120, 90));
        assert!((theta - 10f64.atan2(50.0).to_degrees()).abs() < 1e-6);
        assert!(r.view.overlay().iter().all(|o| !matches!(o, Overlay::Path { closed: false, .. })));
        // an upright line straightens to vertical
        r.drag((30.0, 10.0), (36.0, 80.0), Mods::CTRL);
        let (_, _, _, theta2) = r.tools.crop_box().unwrap();
        assert!((theta2 - (70f64.atan2(6.0).to_degrees() - 90.0)).abs() < 1e-6, "{theta2}");
        r.command("tool.finish");
        crop_cmds(&mut r.want, (60.0, 45.0), 120, 90, theta2, true);
        r.check();
    });
}
