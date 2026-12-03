//! Guides, rulers, snapping and numbers (0.34 5a1): guides kept in the document and moved with the canvas (each
//! geometry step undone and redone), their files (`.bkimage` version 4, PSD's resource 1032, OpenRaster's warning),
//! session scripts, the rulers' marks, and the tool controller's snapping, numbers, crop ratio and sampling.

use brightkiln::actions::Mods;
use brightkiln::imaging::batch::Anchor;
use brightkiln::imaging::doc::tools::{Input, Tool, ToolEvent, ToolSettings, Tools, TransformNumbers};
use brightkiln::imaging::doc::{
    self, Document, Guide, History, Layer, LoadOptions, Parts, Resampling, RulerUnits, Script, View, MAX_GUIDES,
};
use brightkiln::imaging::{Depth, Orientation, PixelFormat, Raster};
use brightkiln::ui::Platform;
use brightkiln::Rect;

const N: Mods = Mods::NONE;

fn solid(w: u32, h: u32, c: [f32; 4]) -> Raster {
    let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
    r.fill(c);
    r
}

/// 120 x 90 with an opaque back and a card at (20, 20), 40 x 30.
fn doc() -> Document {
    let mut d = Document::new(120, 90, Depth::U8).unwrap();
    d.push(Layer::pixels("back", solid(120, 90, [0.5, 0.5, 0.5, 1.0]))).unwrap();
    d.push(Layer::pixels_at("card", solid(40, 30, [1.0, 0.2, 0.1, 1.0]), 20, 20)).unwrap();
    d
}

fn guides() -> Vec<Guide> {
    vec![Guide::Vertical(30.0), Guide::Horizontal(10.5), Guide::Vertical(-4.0), Guide::Horizontal(100.0)]
}

/// Applies `f` as a step, checks the guides it gives, then undoes (the guides back exactly) and redoes.
#[track_caller]
fn step(h: &mut History, f: impl FnOnce(&mut History), want: &[Guide]) {
    let before = h.document().clone();
    f(h);
    assert_eq!(h.document().guides(), want);
    let after = h.document().clone();
    h.undo().unwrap();
    assert!(*h.document() == before, "undo put the document back");
    assert_eq!(h.document().guides(), before.guides());
    h.redo().unwrap();
    assert!(*h.document() == after, "redo did it again");
}

#[test]
fn guides_are_kept_checked_and_undone() {
    let mut d = doc();
    assert!(d.guides().is_empty());
    assert!(d.set_guides(vec![Guide::Vertical(f64::INFINITY)]).is_err());
    assert!(d.set_guides(vec![Guide::Horizontal(-1.5e9)]).is_err());
    assert!(d.set_guides(vec![Guide::Vertical(0.0); MAX_GUIDES + 1]).is_err());
    d.set_guides(vec![Guide::Vertical(0.0); MAX_GUIDES]).unwrap();
    let mut h = History::new(doc(), Default::default());
    let stamp = h.document().stamp();
    step(&mut h, |h| h.set_guides(guides()).unwrap(), &guides());
    assert_eq!(h.document().stamp(), stamp, "guides mark no tile");
    assert_eq!(h.steps().last().unwrap().name, "guides");
    // the same guides again: no step
    let n = h.undo_count();
    h.set_guides(guides()).unwrap();
    assert_eq!(h.undo_count(), n);
    // a document with other guides is another document
    let mut other = h.document().clone();
    other.set_guides(Vec::new()).unwrap();
    assert!(other != *h.document());
}

#[test]
fn guides_move_with_the_canvas() {
    let mut h = History::new(doc(), Default::default());
    h.set_guides(guides()).unwrap();
    // a crop moves them by the crop's corner, with or without deleting
    for delete in [false, true] {
        let want = [Guide::Vertical(20.0), Guide::Horizontal(5.5), Guide::Vertical(-14.0), Guide::Horizontal(95.0)];
        step(&mut h, |h| h.crop(Rect { x: 10, y: 5, w: 50, h: 40 }, delete).unwrap(), &want);
        h.undo().unwrap();
    }
    // a canvas size by where the old canvas goes
    let want = [Guide::Vertical(40.0), Guide::Horizontal(20.5), Guide::Vertical(6.0), Guide::Horizontal(110.0)];
    step(&mut h, |h| h.canvas_size(140, 110, Anchor::Centre, false).unwrap(), &want);
    h.undo().unwrap();
    // an image size scales them
    let want = [Guide::Vertical(60.0), Guide::Horizontal(15.75), Guide::Vertical(-8.0), Guide::Horizontal(150.0)];
    step(&mut h, |h| h.image_size(240, 135, &Resampling::default()).unwrap(), &want);
    h.undo().unwrap();
    // quarter turns and mirrors map them (a vertical guide becomes horizontal when the size swaps)
    for o in [
        Orientation::MirrorHorizontal,
        Orientation::Rotate180,
        Orientation::MirrorVertical,
        Orientation::Transpose,
        Orientation::Rotate90,
        Orientation::Transverse,
        Orientation::Rotate270,
    ] {
        let (w, hh) = (120.0, 90.0);
        let want: Vec<Guide> = guides()
            .iter()
            .map(|g| {
                let (x, y) = match *g {
                    Guide::Vertical(v) => (v, 0.0),
                    Guide::Horizontal(v) => (0.0, v),
                };
                // where the line's point goes, and which coordinate stays fixed along the turned line
                let (u, v) = match o {
                    Orientation::MirrorHorizontal => (w - x, y),
                    Orientation::Rotate180 => (w - x, hh - y),
                    Orientation::MirrorVertical => (x, hh - y),
                    Orientation::Transpose => (y, x),
                    Orientation::Rotate90 => (hh - y, x),
                    Orientation::Transverse => (hh - y, w - x),
                    _ => (y, w - x),
                };
                match (g.is_vertical(), o.swaps_size()) {
                    (true, false) => Guide::Vertical(u),
                    (true, true) => Guide::Horizontal(v),
                    (false, false) => Guide::Horizontal(v),
                    (false, true) => Guide::Vertical(u),
                }
            })
            .collect();
        step(&mut h, |h| h.orient(o).unwrap(), &want);
        h.undo().unwrap();
        // a quarter rotation is an orientation
        if o == Orientation::Rotate90 {
            step(&mut h, |h| h.rotate(90.0, &Resampling::default()).unwrap(), &want);
            h.undo().unwrap();
        }
    }
    // any other turn leaves them where they are
    step(&mut h, |h| h.rotate(10.0, &Resampling::default()).unwrap(), &guides());
    h.undo().unwrap();
    // layer moves leave them alone
    let id = h.document().ids()[1];
    step(&mut h, |h| h.translate(id, 5, 5, Parts::Both).unwrap(), &guides());
}

#[test]
fn bkimage_keeps_guides_as_version_4() {
    let mut d = doc();
    let plain = d.to_bkimage(&Default::default()).unwrap();
    d.set_guides(guides()).unwrap();
    let bytes = d.to_bkimage(&Default::default()).unwrap();
    // version in HEAD: after the signature (8) and the chunk header (12)
    assert_eq!(u16::from_le_bytes([plain[20], plain[21]]), 1);
    assert_eq!(u16::from_le_bytes([bytes[20], bytes[21]]), 4);
    let back = doc::load(&bytes, &LoadOptions::default()).unwrap();
    assert!(back.warnings.is_empty());
    assert!(back.document == d);
    assert_eq!(back.document.guides(), &guides()[..]);
    // a GUID chunk in a file that says it is older is refused
    let at = find(&bytes, b"MANI");
    let mut old = bytes.clone();
    let mani_len = u32::from_le_bytes(old[at + 8..at + 12].try_into().unwrap()) as usize;
    let body = String::from_utf8(old[at + 12..at + 12 + mani_len].to_vec()).unwrap();
    assert!(body.contains("\"version\": 4"), "{body}");
    let patched = body.replace("\"version\": 4", "\"version\": 3");
    old.splice(at + 12..at + 12 + mani_len, patched.bytes());
    fix_crc(&mut old, at, mani_len);
    old[20] = 3;
    let head_len = u32::from_le_bytes(old[16..20].try_into().unwrap()) as usize;
    fix_crc(&mut old, 8, head_len);
    let e = doc::load(&old, &LoadOptions::default()).unwrap_err();
    assert!(e.message.contains("guides in a file of version 1 to 3"), "{}", e.message);
    // a damaged GUID chunk is an error
    let g = find(&bytes, b"GUID");
    let mut bad = bytes.clone();
    bad[g + 13] ^= 0xff;
    assert!(doc::load(&bad, &LoadOptions::default()).is_err());
}

/// The offset of the first chunk of type `kind`.
fn find(b: &[u8], kind: &[u8; 4]) -> usize {
    let mut at = 8;
    loop {
        if &b[at..at + 4] == kind {
            return at;
        }
        let len = u32::from_le_bytes(b[at + 8..at + 12].try_into().unwrap()) as usize;
        at += 12 + len + 4;
    }
}

/// Writes the CRC of the chunk at `at` with a body of `len` bytes.
fn fix_crc(b: &mut [u8], at: usize, len: usize) {
    let crc = brightkiln::compress::crc32_update(0, &b[at..at + 12 + len]);
    b[at + 12 + len..at + 16 + len].copy_from_slice(&crc.to_le_bytes());
}

#[test]
fn psd_keeps_guides_to_a_32nd_and_openraster_warns() {
    let mut d = doc();
    d.set_guides(guides()).unwrap();
    let f = d.to_psd(&Default::default()).unwrap();
    assert!(!f.warnings.iter().any(|w| w.message.contains("guides")), "{:?}", f.warnings);
    let back = doc::load(&f.data, &LoadOptions::default()).unwrap();
    assert_eq!(back.document.guides(), &guides()[..]);
    d.set_guides(vec![Guide::Vertical(1.0 / 3.0), Guide::Horizontal(2.03125)]).unwrap();
    let f = d.to_psd(&Default::default()).unwrap();
    assert!(f.warnings.iter().any(|w| w.message.contains("1/32")));
    let back = doc::load(&f.data, &LoadOptions::default()).unwrap();
    assert_eq!(back.document.guides(), &[Guide::Vertical(11.0 / 32.0), Guide::Horizontal(2.03125)]);
    let o = d.to_ora(&Default::default()).unwrap();
    assert!(o.warnings.iter().any(|w| w.message.contains("guides")));
    let back = doc::load(&o.data, &LoadOptions::default()).unwrap();
    assert!(back.document.guides().is_empty());
}

#[test]
fn scripts_record_and_play_guides() {
    let start = doc();
    let mut h = History::new(start.clone(), Default::default());
    h.record();
    h.set_guides(guides()).unwrap();
    h.crop(Rect { x: 3, y: 4, w: 100, h: 70 }, false).unwrap();
    h.set_guides(vec![Guide::Horizontal(7.25)]).unwrap();
    let s = h.take_script().unwrap();
    let text = s.to_text().unwrap();
    assert!(text.contains("\"guides\""), "{text}");
    let s = Script::from_text(&text, &Default::default()).unwrap();
    let mut again = History::new(start, Default::default());
    s.play(&mut again, &Default::default()).unwrap();
    assert!(again.document() == h.document());
    assert!(Script::from_text(&text.replace("7.25", "2e9"), &Default::default()).is_err());
}

// ------------------------------------------------------------------ rulers

#[test]
fn rulers_follow_the_view() {
    let d = Document::new(1000, 600, Depth::U8).unwrap();
    let mut v = View::new(300, 200, 2.0).unwrap();
    v.update(&d);
    v.set_zoom(0.5, None).unwrap();
    v.set_origin(-200, 0); // physical pixels: canvas x 200 at the left edge
    let m = v.ruler_marks(&d, false, RulerUnits::Pixels);
    // 0.5 logical pixels per canvas pixel: majors every 200, minors every 50 (25 logical pixels)
    let majors: Vec<(f64, String)> = m.iter().filter(|k| k.major).map(|k| (k.at, k.label.clone().unwrap())).collect();
    assert_eq!(majors, [(0.0, "200".to_string()), (100.0, "400".into())]);
    assert!(m.windows(2).all(|w| w[1].value - w[0].value == 50.0));
    assert!(m.first().unwrap().at <= 0.0 && m.last().unwrap().at >= 150.0);
    // mirrored: the values run the other way
    v.set_flip(true);
    let f = v.ruler_marks(&d, false, RulerUnits::Pixels);
    assert!(f.windows(2).all(|w| w[1].at < w[0].at));
    for k in &f {
        assert_eq!(v.to_screen(k.value, 0.0).0, k.at);
    }
    v.set_flip(false);
    // the vertical ruler measures y
    let y = v.ruler_marks(&d, true, RulerUnits::Centimeters);
    assert!(y.iter().all(|k| (v.to_screen(0.0, k.value * 72.0 / 2.54).1 - k.at).abs() < 1e-9));
    assert_eq!(RulerUnits::from_name("millimeters"), Some(RulerUnits::Millimeters));
    assert_eq!(RulerUnits::Inches.name(), "inches");
}

// ------------------------------------------------------------------ the tool controller

struct Rig {
    tools: Tools,
    hist: History,
    view: View,
    t: f64,
}

impl Rig {
    fn new(snap: bool) -> Rig {
        let d = doc();
        let mut view = View::new(480, 360, 1.0).unwrap();
        view.update(&d);
        view.set_zoom(2.0, None).unwrap();
        view.set_origin(60, 40);
        let mut tools = Tools::new();
        tools.set_platform(Platform::Other);
        let text = format!("brightkiln tools 1\ngeneral.snap = {snap}\nmove.auto_select = false\n");
        tools.set_settings(ToolSettings::from_text(&text).unwrap()).unwrap();
        Rig { tools, hist: History::new(d, Default::default()), view, t: 0.0 }
    }

    fn send(&mut self, e: Input) {
        self.tools.event(&mut self.hist, &mut self.view, &e).unwrap();
    }

    fn at(&self, c: (f64, f64)) -> (f64, f64) {
        self.view.to_screen(c.0, c.1)
    }

    fn tick(&mut self) -> f64 {
        self.t += 1.0;
        self.t
    }

    fn drag(&mut self, a: (f64, f64), b: (f64, f64)) {
        let (p, t) = (self.at(a), self.tick());
        self.send(Input::press(p.0, p.1, t, N));
        for k in 1..=4 {
            let f = k as f64 / 4.0;
            let (q, t) = (self.at((a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f)), self.tick());
            self.send(Input::drag(q.0, q.1, t, true, N));
        }
        let (q, t) = (self.at(b), self.tick());
        self.send(Input::release(q.0, q.1, t, N));
    }

    fn events(&mut self) -> Vec<ToolEvent> {
        std::iter::from_fn(|| self.tools.poll()).collect()
    }

    fn enter(&mut self) {
        self.send(Input::key(brightkiln::keys::BK_K_RETURN, true, N));
    }
}

#[test]
fn snapping_is_off_by_default_and_reaches_six_logical_pixels() {
    assert!(!Tools::new().settings().options.general.snap);
    // a marquee's corners land on a guide and the canvas's edge, 2.5 canvas pixels away (5 logical)
    for snap in [false, true] {
        let mut r = Rig::new(snap);
        r.hist.set_guides(vec![Guide::Vertical(30.0)]).unwrap();
        r.tools.set_tool(Tool::Marquee);
        r.drag((32.5, 10.0), (117.5, 50.0));
        let b = r.hist.document().selection_bounds().unwrap();
        if snap {
            assert_eq!(b, Rect { x: 30, y: 10, w: 90, h: 40 });
        } else {
            assert_eq!(b, Rect { x: 33, y: 10, w: 85, h: 40 }); // rounded halves up... to whole pixels
        }
    }
    // 3.5 canvas pixels (7 logical) is out of reach
    let mut r = Rig::new(true);
    r.hist.set_guides(vec![Guide::Vertical(30.0)]).unwrap();
    r.tools.set_tool(Tool::Marquee);
    r.drag((33.5, 10.0), (80.0, 50.0));
    assert_eq!(r.hist.document().selection_bounds().unwrap().x, 34);
}

#[test]
fn moves_and_boxes_snap() {
    // the card (20..60 x 20..50) dragged so its right edge comes within reach of the guide at 70
    let mut r = Rig::new(true);
    r.hist.set_guides(vec![Guide::Vertical(70.0), Guide::Horizontal(80.0)]).unwrap();
    let card = r.hist.document().ids()[1];
    r.tools.set_tool(Tool::Move);
    r.tools.set_layer(Some(card));
    r.drag((30.0, 30.0), (38.0, 30.4));
    let b = r.hist.document().content_bounds(card, Parts::Both).unwrap().unwrap();
    assert_eq!((b.x, b.y), (30, 20), "the right edge on the guide, y unchanged");
    // a crop box's new corner snaps; moved, its edges do
    r.tools.set_tool(Tool::Crop);
    r.drag((5.0, 5.0), (68.0, 58.0));
    assert_eq!(r.tools.crop_box().unwrap(), ((37.5, 31.5), 65, 53, 0.0));
    r.drag((30.0, 30.0), (31.5, 50.5));
    let (c, w, h, _) = r.tools.crop_box().unwrap();
    assert_eq!((c.0 - w as f64 / 2.0, c.1 - h as f64 / 2.0), (5.0, 27.0), "{c:?}");
    assert_eq!((c.0 + w as f64 / 2.0, c.1 + h as f64 / 2.0), (70.0, 80.0), "{c:?}");
    r.tools.cancel(&mut r.hist, &mut r.view);
    // a free transform's box: its middle onto the canvas's centre line
    r.tools.set_tool(Tool::Move);
    r.tools.run_command(&mut r.hist, &mut r.view, "edit.free_transform").unwrap();
    let q = r.tools.transform_quad().unwrap();
    assert_eq!((q[0].0, q[1].0), (30.0, 70.0));
    r.drag((40.0, 30.0), (48.0, 30.0));
    let q2 = r.tools.transform_quad().unwrap();
    assert_eq!((q2[0].0, q2[1].0, q2[0].1), (40.0, 80.0, 20.0), "{q:?} -> {q2:?}");
}

#[test]
fn transforms_and_crops_take_numbers() {
    let mut r = Rig::new(false);
    let card = r.hist.document().ids()[1];
    r.tools.set_layer(Some(card));
    assert!(r.tools.transform_numbers().is_none());
    let n = TransformNumbers::new(1.0, 1.0, 10.0, 10.0, 0.0);
    assert!(r.tools.set_transform_numbers(&mut r.hist, &mut r.view, n).is_err());
    r.tools.run_command(&mut r.hist, &mut r.view, "edit.free_transform").unwrap();
    let n = r.tools.transform_numbers().unwrap();
    assert_eq!((n.x, n.y, n.width, n.height, n.angle, n.rectangle), (40.0, 35.0, 40.0, 30.0, 0.0, true));
    // turned a quarter and mirrored: the corners where the numbers put them
    let set = TransformNumbers::new(50.0, 40.0, 30.0, -40.0, 90.0);
    r.tools.set_transform_numbers(&mut r.hist, &mut r.view, set).unwrap();
    let q = r.tools.transform_quad().unwrap();
    assert_eq!(q, [(30.0, 25.0), (30.0, 55.0), (70.0, 55.0), (70.0, 25.0)]);
    let n = r.tools.transform_numbers().unwrap();
    assert_eq!((n.x, n.y, n.width, n.height, n.angle, n.rectangle), (50.0, 40.0, 30.0, -40.0, 90.0, true));
    for bad in [
        TransformNumbers::new(f64::NAN, 0.0, 1.0, 1.0, 0.0),
        TransformNumbers::new(0.0, 0.0, 0.0, 1.0, 0.0),
        TransformNumbers::new(0.0, 0.0, 1.0, 2e7, 0.0),
        TransformNumbers::new(2e9, 0.0, 1.0, 1.0, 0.0),
    ] {
        assert!(r.tools.set_transform_numbers(&mut r.hist, &mut r.view, bad).is_err());
    }
    assert_eq!(r.tools.transform_quad().unwrap(), q, "nothing changed");
    r.enter();
    assert!(r.events().contains(&ToolEvent::StepMade("free transform".into())));
    let b = r.hist.document().content_bounds(card, Parts::Both).unwrap().unwrap();
    assert_eq!(b, Rect { x: 30, y: 25, w: 40, h: 30 });

    // a crop box by numbers: only with the crop tool or a box open
    assert!(r.tools.set_crop_box(&mut r.hist, &mut r.view, (60.0, 45.0), 50.0, 40.0, 0.0).is_err());
    r.tools.set_tool(Tool::Crop);
    r.tools.set_crop_box(&mut r.hist, &mut r.view, (60.2, 45.0), 50.4, 40.0, 0.0).unwrap();
    assert_eq!(r.tools.crop_box().unwrap(), ((60.0, 45.0), 50, 40, 0.0));
    assert!(r.tools.set_crop_box(&mut r.hist, &mut r.view, (0.0, 0.0), 2e7, 4.0, 0.0).is_err());
    r.tools.set_crop_box(&mut r.hist, &mut r.view, (60.0, 45.0), 50.0, 40.0, 370.0).unwrap();
    assert_eq!(r.tools.crop_box().unwrap().3, 10.0);
    r.tools.set_crop_box(&mut r.hist, &mut r.view, (60.0, 45.0), 50.0, 40.0, 0.0).unwrap();
    r.enter();
    assert_eq!((r.hist.document().width(), r.hist.document().height()), (50, 40));
}

#[test]
fn a_crop_ratio_holds() {
    let mut r = Rig::new(false);
    let mut s = r.tools.settings().clone();
    s.options.crop.ratio = Some((3.0, 2.0));
    r.tools.set_settings(s).unwrap();
    assert!(r.tools.settings().to_text().contains("crop.ratio = 3:2"));
    r.tools.set_tool(Tool::Crop);
    // a new box: the longer side the pointer gives decides
    r.drag((10.0, 10.0), (70.0, 20.0));
    assert_eq!(r.tools.crop_box().unwrap(), ((40.0, 30.0), 60, 40, 0.0));
    // a corner grows the shorter side to fit; an edge sets the other side about the box's middle
    r.drag((70.0, 50.0), (70.0, 70.0));
    let (c, w, h, _) = r.tools.crop_box().unwrap();
    assert_eq!((w, h), (90, 60));
    assert_eq!((c.0 - w as f64 / 2.0, c.1 - h as f64 / 2.0), (10.0, 10.0), "the opposite corner stays");
    r.drag((100.0, 40.0), (85.0, 40.0)); // the right edge's handle
    let (c, w, h, _) = r.tools.crop_box().unwrap();
    assert_eq!((w, h), (75, 50));
    assert_eq!((c.0 - w as f64 / 2.0, c.1), (10.0, 40.0));
    let mut bad = ToolSettings::default();
    for t in ["crop.ratio = 3", "crop.ratio = 0:2", "crop.ratio = 1:1e9", "crop.ratio = a:b"] {
        assert!(ToolSettings::from_text(&format!("brightkiln tools 1\n{t}\n")).is_err(), "{t}");
    }
    bad.options.crop.ratio = Some((0.0, 1.0));
    assert!(r.tools.set_settings(bad).is_err());
}

#[test]
fn a_colour_is_sampled_once_for_the_app() {
    let mut r = Rig::new(false);
    r.tools.set_tool(Tool::Brush);
    let fg = r.tools.foreground();
    let n = r.hist.undo_count();
    r.tools.sample_once(&mut r.hist, &mut r.view);
    assert!(r.tools.sampling());
    assert_eq!(r.tools.cursor(), brightkiln::imaging::doc::tools::ToolCursor::Eyedropper);
    r.drag((30.0, 30.0), (60.0, 30.0)); // a press samples; the drag paints nothing
    let ev = r.events();
    assert!(ev.iter().any(|e| matches!(e, ToolEvent::Sampled([255, 51, _, 255]))), "{ev:?}");
    assert!(!r.tools.sampling());
    assert_eq!(r.tools.foreground(), fg);
    assert_eq!(r.hist.undo_count(), n);
    // off the canvas: refused; Escape stops it
    r.tools.sample_once(&mut r.hist, &mut r.view);
    r.drag((-20.0, -10.0), (-20.0, -10.0));
    assert!(r.events().iter().any(|e| matches!(e, ToolEvent::Refused(_))));
    r.tools.sample_once(&mut r.hist, &mut r.view);
    r.send(Input::key(brightkiln::keys::BK_K_ESCAPE, true, N));
    assert!(!r.tools.sampling());
    assert_ne!(r.tools.cursor(), brightkiln::imaging::doc::tools::ToolCursor::Eyedropper);
}

#[test]
fn snap_options_have_text_and_limits() {
    let s = ToolSettings::from_text(
        "brightkiln tools 1\ngeneral.snap = true\ngeneral.snap_to_guides = false\ngeneral.snap_distance = 12\n",
    )
    .unwrap();
    let g = &s.options.general;
    assert!(g.snap && !g.snap_to_guides && g.snap_to_canvas);
    assert_eq!(g.snap_distance, 12.0);
    let back = ToolSettings::from_text(&s.to_text()).unwrap();
    assert_eq!(back, s);
    for t in ["general.snap_distance = 0.5", "general.snap_distance = 101", "general.snap = maybe"] {
        assert!(ToolSettings::from_text(&format!("brightkiln tools 1\n{t}\n")).is_err(), "{t}");
    }
}
