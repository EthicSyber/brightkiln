//! The tool controller through C against Rust (0.34): a scripted session of every tool (selections, a move, a
//! free transform, a crop, a smoothed pen stroke with pressure, the pen's eraser end, an eyedropper pick, a fill, a
//! gradient with an end dragged, text, keys, the wheel, interruptions), commands, options and presets given to
//! `bk_img_tools_*` and to Rust's `Tools` at several scales, zooms, turns and mirrors gives the same documents, view
//! places and overlays, history steps and events; the view's rotation, flip and overlay calls; hostile values fail
//! cleanly; no handles are left.

use brightkiln::actions::Mods;
use brightkiln::imaging::doc::tools::{Button, Device, Input, Sample, Status, Tool, ToolEvent, Tools};
use brightkiln::imaging::doc::{Document, History, Layer, View};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::keys::{BK_K_0, BK_K_ESCAPE, BK_K_RETURN};
use brightkiln::ui::Platform;
use brightkiln::*;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|p| p.into_inner())
}

fn message() -> String {
    let mut buf = vec![0u8; 2048];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn ok(code: i32) {
    assert_eq!(code, BK_OK, "{}", message());
}

unsafe fn take(data: *mut u8, len: usize) -> Vec<u8> {
    let v = std::slice::from_raw_parts(data, len).to_vec();
    bk_buffer_free(data, len);
    v
}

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

fn doc(depth: Depth) -> Document {
    let mut d = Document::new(96, 72, depth).unwrap();
    d.push(Layer::pixels("back", solid(96, 72, [0.6, 0.6, 0.55, 1.0]))).unwrap();
    d.push(Layer::pixels_at("card", picture(40, 30), 20, 16)).unwrap();
    d
}

unsafe fn c_doc(d: &Document) -> *mut BkImgDoc {
    let f = d.to_bkimage(&Default::default()).unwrap();
    let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
    ok(bk_img_doc_load(f.as_ptr(), f.len(), null(), 0, null(), &mut l));
    ok(bk_img_doc_history_on(l.doc, &BkImgHistoryLimits { max_bytes: 1 << 30, max_steps: 100 }));
    l.doc
}

unsafe fn rust_doc(d: *const BkImgDoc) -> Document {
    let (mut data, mut len) = (null_mut(), 0);
    ok(bk_img_doc_to_bkimage(d, null(), 0, null(), &mut data, &mut len));
    brightkiln::imaging::doc::load(&take(data, len), &Default::default()).unwrap().document
}

unsafe fn c_overlay(v: *const BkImgView) -> String {
    let (mut data, mut len) = (null_mut(), 0);
    ok(bk_img_view_overlay(v, &mut data, &mut len));
    String::from_utf8(take(data, len)).unwrap()
}

/// What happens in a session.
#[derive(Clone, Debug)]
enum Act {
    In(Input),
    Command(&'static str),
    Tool(Tool),
    Text(&'static str),
    /// The text wanted, with text put at its start and a span of CSS over the first bytes (0.36).
    Rich(&'static str, usize, &'static str),
    Layer(u64),
    Options(&'static str),
    Colors([f32; 4], [f32; 4]),
}

/// An event in C's form, with the samples it points at.
fn c_input(i: &Input) -> (BkImgToolInput, Vec<BkImgToolSample>) {
    let s = |a: &Sample| BkImgToolSample { x: a.x, y: a.y, time: a.time, pressure: a.pressure, tilt: a.tilt };
    let dev = |d: &Device| match d {
        Device::Pen => BK_IMG_DEVICE_PEN,
        Device::Eraser => BK_IMG_DEVICE_ERASER,
        Device::Touch => BK_IMG_DEVICE_TOUCH,
        _ => BK_IMG_DEVICE_MOUSE,
    };
    let but = |b: &Button| match b {
        Button::Secondary => BK_IMG_BUTTON_SECONDARY,
        Button::Middle => BK_IMG_BUTTON_MIDDLE,
        _ => BK_IMG_BUTTON_PRIMARY,
    };
    // Mods and BK_UI_MOD_* share their bits
    let m = |m: &Mods| m.bits() as u32;
    let mut e = BkImgToolInput {
        kind: 0,
        pointer: 0,
        device: 0,
        button: 0,
        buttons: 0,
        mods: 0,
        samples: null(),
        sample_count: 0,
        dx: 0.0,
        dy: 0.0,
        lines: 0,
        x: 0.0,
        y: 0.0,
        key: 0,
        down: 0,
        repeat: 0,
        time: 0.0,
    };
    let mut v = Vec::new();
    match i {
        Input::Down { pointer, device, button, at, mods } => {
            (e.kind, e.pointer, e.device, e.button, e.mods) =
                (BK_IMG_INPUT_DOWN, *pointer, dev(device), but(button), m(mods));
            v.push(s(at));
        }
        Input::Move { pointer, device, buttons, samples, mods } => {
            (e.kind, e.pointer, e.device, e.buttons, e.mods) =
                (BK_IMG_INPUT_MOVE, *pointer, dev(device), *buttons as u32, m(mods));
            v.extend(samples.iter().map(s));
        }
        Input::Up { pointer, button, at, mods } => {
            (e.kind, e.pointer, e.button, e.mods) = (BK_IMG_INPUT_UP, *pointer, but(button), m(mods));
            v.push(s(at));
        }
        Input::Wheel { dx, dy, lines, x, y, mods } => {
            (e.kind, e.dx, e.dy, e.lines, e.x, e.y, e.mods) =
                (BK_IMG_INPUT_WHEEL, *dx, *dy, *lines as i32, *x, *y, m(mods));
        }
        Input::Key { key, down, repeat, time, mods } => {
            (e.kind, e.key, e.down, e.repeat, e.time, e.mods) =
                (BK_IMG_INPUT_KEY, *key, *down as i32, *repeat as i32, *time, m(mods));
        }
        Input::Mods(mods) => (e.kind, e.mods) = (BK_IMG_INPUT_MODS, m(mods)),
        Input::Leave => e.kind = BK_IMG_INPUT_LEAVE,
        Input::FocusLost => e.kind = BK_IMG_INPUT_FOCUS_LOST,
        Input::Deactivated => e.kind = BK_IMG_INPUT_DEACTIVATED,
        _ => e.kind = BK_IMG_INPUT_MODAL_OPENED,
    }
    (e, v)
}

/// An event in a form both sides give.
fn rust_event(e: &ToolEvent) -> String {
    match e {
        ToolEvent::Status(Status { position, pixel, color, selection, .. }) => {
            format!("status {position:?} {pixel:?} {color:?} {selection:?}")
        }
        ToolEvent::StepMade(n) => format!("step {n}"),
        ToolEvent::ToolChanged { tool, temporary } => format!("tool {} {temporary}", tool.name()),
        ToolEvent::CursorChanged(c) => format!("cursor {}", u32::from(c.shape())),
        ToolEvent::LayerChosen(id) => format!("layer {}", id.get()),
        ToolEvent::GuidesChanged => "guides".into(),
        ToolEvent::ViewChanged => "view".into(),
        ToolEvent::OptionsChanged => "options".into(),
        ToolEvent::Refused(w) => format!("refused {w}"),
        ToolEvent::ColorPicked { color, background } => format!("picked {color:?} {background}"),
        ToolEvent::ColorsChanged => "colors".into(),
        ToolEvent::TextWanted { layer, at, text } => format!("text {:?} {at:?} {text}", layer.map(|l| l.get())),
        _ => "?".into(),
    }
}

unsafe fn c_event(e: &BkImgToolEvent) -> String {
    let text = if e.text.is_null() {
        String::new()
    } else {
        String::from_utf8(std::slice::from_raw_parts(e.text as *const u8, e.text_len).to_vec()).unwrap()
    };
    let opt = |on: i32, v: String| if on == 1 { format!("Some({v})") } else { "None".into() };
    match e.kind {
        BK_IMG_TOOL_EVENT_STATUS => format!(
            "status {} {} {} {}",
            opt(e.has_position, format!("({:?}, {:?})", e.x, e.y)),
            opt(e.has_pixel, format!("({}, {})", e.pixel_x, e.pixel_y)),
            opt(e.has_color, format!("{:?}", e.color)),
            opt(e.has_selection, format!("({}, {}, {}, {})", e.sel_x, e.sel_y, e.sel_w, e.sel_h)),
        ),
        BK_IMG_TOOL_EVENT_STEP_MADE => format!("step {text}"),
        BK_IMG_TOOL_EVENT_TOOL_CHANGED => {
            format!("tool {} {}", Tool::ALL[e.tool as usize].name(), e.temporary == 1)
        }
        BK_IMG_TOOL_EVENT_CURSOR_CHANGED => format!("cursor {}", e.cursor_shape),
        BK_IMG_TOOL_EVENT_LAYER_CHOSEN => format!("layer {}", e.layer),
        BK_IMG_TOOL_EVENT_GUIDES_CHANGED => "guides".into(),
        BK_IMG_TOOL_EVENT_VIEW_CHANGED => "view".into(),
        BK_IMG_TOOL_EVENT_OPTIONS_CHANGED => "options".into(),
        BK_IMG_TOOL_EVENT_REFUSED => format!("refused {text}"),
        BK_IMG_TOOL_EVENT_COLOR_PICKED => format!("picked {:?} {}", e.color, e.background == 1),
        BK_IMG_TOOL_EVENT_COLORS_CHANGED => "colors".into(),
        BK_IMG_TOOL_EVENT_TEXT_WANTED => {
            let l = if e.layer == 0 { None } else { Some(e.layer) };
            format!("text {l:?} ({:?}, {:?}) {text}", e.x, e.y)
        }
        k => format!("unknown {k}"),
    }
}

/// The session, its points given as canvas points mapped through `view`.
fn session(view: &View) -> Vec<Act> {
    let n = Mods::NONE;
    let at = |c: (f64, f64)| view.to_screen(c.0, c.1);
    let mut v = Vec::new();
    let mut t = 0.0;
    let mut tick = || {
        t += 1.0;
        t
    };
    let drag = |v: &mut Vec<Act>, a: (f64, f64), b: (f64, f64), m: Mods, tick: &mut dyn FnMut() -> f64| {
        let p = at(a);
        v.push(Act::In(Input::press(p.0, p.1, tick(), m)));
        for k in 1..=4 {
            let f = k as f64 / 4.0;
            let q = at((a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f));
            v.push(Act::In(Input::drag(q.0, q.1, tick(), true, m)));
        }
        let q = at(b);
        v.push(Act::In(Input::release(q.0, q.1, tick(), m)));
    };
    v.push(Act::Layer(2));
    v.push(Act::Options("brightkiln tools 1\nbrush.size = 6\nbrush.smoothing = 8\npen.pressure = 0 0, 0.5 0.3, 1 1\npreset.big.brush.size = 30\n"));
    v.push(Act::Tool(Tool::Marquee));
    drag(&mut v, (10.0, 10.0), (50.0, 40.0), n, &mut tick);
    drag(&mut v, (30.0, 30.0), (60.0, 50.0), Mods::SHIFT, &mut tick);
    v.push(Act::Command("select.none"));
    v.push(Act::Tool(Tool::Move));
    drag(&mut v, (30.0, 25.0), (40.0, 33.0), n, &mut tick);
    v.push(Act::Command("edit.free_transform"));
    drag(&mut v, (62.0, 48.0), (70.0, 55.0), n, &mut tick);
    v.push(Act::In(Input::key(BK_K_RETURN, true, n)));
    v.push(Act::Layer(2));
    v.push(Act::Tool(Tool::Brush));
    // a smoothed pen stroke with pressure, several samples an event
    let p0 = at((15.0, 50.0));
    v.push(Act::In(Input::Down {
        pointer: 1,
        device: Device::Pen,
        button: Button::Primary,
        at: Sample { pressure: 0.2, ..Sample::at(p0.0, p0.1, tick()) },
        mods: n,
    }));
    for k in 1..=6 {
        let tt = tick();
        let samples = (0..3)
            .map(|j| {
                let f = (k * 3 + j) as f64;
                let q = at((15.0 + f * 3.0, 50.0 + 8.0 * (f * 0.4).sin()));
                Sample { pressure: (f / 21.0) as f32, ..Sample::at(q.0, q.1, tt + j as f64 * 0.01) }
            })
            .collect();
        v.push(Act::In(Input::Move { pointer: 1, device: Device::Pen, buttons: 1, samples, mods: n }));
    }
    let q = at((75.0, 52.0));
    v.push(Act::In(Input::Up { pointer: 1, button: Button::Primary, at: Sample::at(q.0, q.1, tick()), mods: n }));
    // the eraser end
    let e0 = at((20.0, 60.0));
    v.push(Act::In(Input::Down {
        pointer: 1,
        device: Device::Eraser,
        button: Button::Primary,
        at: Sample::at(e0.0, e0.1, tick()),
        mods: n,
    }));
    let e1 = at((50.0, 62.0));
    v.push(Act::In(Input::Move {
        pointer: 1,
        device: Device::Eraser,
        buttons: 1,
        samples: vec![Sample::at(e1.0, e1.1, tick())],
        mods: n,
    }));
    v.push(Act::In(Input::Up { pointer: 1, button: Button::Primary, at: Sample::at(e1.0, e1.1, tick()), mods: n }));
    let h = at((5.0, 5.0));
    v.push(Act::In(Input::Move {
        pointer: 1,
        device: Device::Pen,
        buttons: 0,
        samples: vec![Sample::at(h.0, h.1, tick())],
        mods: n,
    }));
    // number keys, a preset, the colours
    v.push(Act::In(Input::key_at(BK_K_0 + 4, true, 100.0, n)));
    v.push(Act::In(Input::key_at(BK_K_0 + 5, true, 100.2, n)));
    v.push(Act::Command("brush.larger"));
    v.push(Act::Colors([0.1, 0.5, 0.9, 1.0], [1.0, 0.9, 0.2, 1.0]));
    v.push(Act::Tool(Tool::Eyedropper));
    let c = at((35.5, 30.5));
    v.push(Act::In(Input::press(c.0, c.1, tick(), n)));
    v.push(Act::In(Input::release(c.0, c.1, tick(), n)));
    v.push(Act::Command("color.swap"));
    v.push(Act::Tool(Tool::Fill));
    let c = at((90.5, 5.5));
    v.push(Act::In(Input::press(c.0, c.1, tick(), n)));
    v.push(Act::In(Input::release(c.0, c.1, tick(), n)));
    v.push(Act::Tool(Tool::Gradient));
    drag(&mut v, (5.0, 68.0), (60.0, 68.0), n, &mut tick);
    drag(&mut v, (60.0, 68.0), (90.0, 60.0), n, &mut tick);
    v.push(Act::In(Input::key(BK_K_RETURN, true, n)));
    v.push(Act::Tool(Tool::Text));
    let c = at((50.0, 5.0));
    v.push(Act::In(Input::press(c.0, c.1, tick(), n)));
    v.push(Act::In(Input::release(c.0, c.1, tick(), n)));
    v.push(Act::Rich("Hi", 1, "font-weight: bold; font-size: 2em"));
    v.push(Act::Text("Hip"));
    v.push(Act::Rich("Oh ", 2, "text-decoration-line: underline; color: #208040"));
    v.push(Act::Tool(Tool::Crop));
    drag(&mut v, (4.0, 4.0), (92.0, 70.0), n, &mut tick);
    v.push(Act::In(Input::key(BK_K_RETURN, true, n)));
    v.push(Act::In(Input::Wheel { dx: 0.0, dy: -1.0, lines: true, x: 100.0, y: 80.0, mods: Mods::CTRL }));
    v.push(Act::Command("view.flip"));
    v.push(Act::Tool(Tool::Brush));
    let a = at((30.0, 30.0));
    v.push(Act::In(Input::press(a.0, a.1, tick(), n)));
    v.push(Act::In(Input::drag(a.0 + 20.0, a.1, tick(), true, n)));
    v.push(Act::In(Input::FocusLost));
    v.push(Act::In(Input::press(a.0, a.1, tick(), n)));
    v.push(Act::In(Input::drag(a.0, a.1 + 20.0, tick(), true, n)));
    v.push(Act::In(Input::key(BK_K_ESCAPE, true, n)));
    v
}

#[test]
fn a_session_through_c_matches_rust() {
    let _s = serial();
    for (scale, zoom, turn, flip, depth) in
        [(1.0, 2.0, 0.0, false, Depth::U8), (1.5, 3.0, 30.0, false, Depth::U8), (2.0, 2.5, 90.0, true, Depth::U16)]
    {
        let d0 = doc(depth);
        // Rust
        let mut hist = History::new(d0.clone(), Default::default());
        let mut view = View::new((300.0 * scale) as u32, (240.0 * scale) as u32, scale).unwrap();
        view.fit(&d0);
        view.set_zoom(zoom, None).unwrap();
        view.set_rotation(turn).unwrap();
        view.set_flip(flip);
        let mut tools = Tools::new();
        tools.set_platform(Platform::Other);
        let acts = session(&view);
        unsafe {
            let cd = c_doc(&d0);
            let mut cv = null_mut();
            ok(bk_img_view_new((300.0 * scale) as u32, (240.0 * scale) as u32, scale, &mut cv));
            ok(bk_img_view_fit(cv, cd));
            ok(bk_img_view_set_zoom(cv, zoom, null()));
            ok(bk_img_view_set_rotation(cv, turn));
            ok(bk_img_view_set_flip(cv, flip as i32));
            let mut ct = null_mut();
            ok(bk_img_tools_new(&mut ct));
            ok(bk_img_tools_set_platform(ct, BK_UI_PLATFORM_OTHER));
            for (i, a) in acts.iter().enumerate() {
                match a {
                    Act::In(e) => {
                        tools.event(&mut hist, &mut view, e).unwrap();
                        let (ce, samples) = c_input(e);
                        let ce = BkImgToolInput { samples: samples.as_ptr(), sample_count: samples.len(), ..ce };
                        ok(bk_img_tools_event(ct, cd, cv, &ce));
                    }
                    Act::Command(n) => {
                        assert!(tools.run_command(&mut hist, &mut view, n).unwrap());
                        let mut ran = 0;
                        ok(bk_img_tools_run_command(ct, cd, cv, n.as_ptr() as *const c_char, n.len(), &mut ran));
                        assert_eq!(ran, 1);
                    }
                    Act::Tool(t) => {
                        tools.set_tool_with(&mut hist, &mut view, *t);
                        let k = Tool::ALL.iter().position(|x| x == t).unwrap() as u32;
                        ok(bk_img_tools_set_tool(ct, cd, cv, k));
                    }
                    Act::Text(s) => {
                        tools.set_text(&mut hist, &mut view, s).unwrap();
                        ok(bk_img_tools_set_text(ct, cd, cv, s.as_ptr() as *const c_char, s.len()));
                    }
                    Act::Rich(text, n, css) => {
                        let mut rich = tools.wanted_rich_text(&hist).unwrap();
                        rich.replace_range(0..0, text).unwrap();
                        let style = brightkiln::text::Style::from_css(css).unwrap();
                        rich.push_span(0..*n, style).unwrap();
                        tools.set_rich_text(&mut hist, &mut view, &rich).unwrap();
                        let mut cr = null_mut();
                        ok(bk_img_tools_wanted_rich_text(ct, cd, &mut cr));
                        assert!(!cr.is_null());
                        ok(bk_rich_text_replace_range(cr, 0, 0, text.as_ptr() as *const c_char, text.len()));
                        ok(bk_rich_text_push_span(cr, 0, *n, css.as_ptr() as *const c_char, css.len()));
                        ok(bk_img_tools_set_rich_text(ct, cd, cv, cr));
                        ok(bk_rich_text_free(cr));
                    }
                    Act::Layer(id) => {
                        tools.set_layer(hist.document().ids().into_iter().find(|l| l.get() == *id));
                        ok(bk_img_tools_set_layer(ct, *id));
                    }
                    Act::Options(s) => {
                        tools
                            .set_settings(brightkiln::imaging::doc::tools::ToolSettings::from_text(s).unwrap())
                            .unwrap();
                        ok(bk_img_tools_set_options(ct, s.as_ptr() as *const c_char, s.len()));
                    }
                    Act::Colors(f, b) => {
                        tools.set_foreground(*f).unwrap();
                        tools.set_background(*b).unwrap();
                        ok(bk_img_tools_set_colors(ct, f.as_ptr(), b.as_ptr()));
                    }
                }
                // the same events, in order
                let mut want = Vec::new();
                while let Some(e) = tools.poll() {
                    want.push(rust_event(&e));
                }
                let mut got = Vec::new();
                let mut e = std::mem::zeroed::<BkImgToolEvent>();
                while bk_img_tools_poll(ct, &mut e) == 1 {
                    got.push(c_event(&e));
                }
                assert_eq!(got, want, "act {i}: {a:?}");
                // the Rust view's overlay, set on a C view and read back, is the C view's
                let mut tv = null_mut();
                ok(bk_img_view_new(4, 4, 1.0, &mut tv));
                let shapes = overlay_text(&view);
                ok(bk_img_view_set_overlay(tv, shapes.as_ptr() as *const c_char, shapes.len()));
                assert_eq!(c_overlay(cv), c_overlay(tv), "act {i}");
                ok(bk_img_view_free(tv));
                let busy = bk_img_tools_busy(ct);
                assert_eq!(busy == 1, tools.busy(), "act {i}");
            }
            assert!(rust_doc(cd) == *hist.document(), "the documents differ ({scale}, {zoom}, {turn})");
            let mut info = std::mem::zeroed::<BkImgHistoryInfo>();
            ok(bk_img_doc_history_info(cd, &mut info));
            assert_eq!(info.undo_steps, hist.undo_count());
            let mut names = Vec::new();
            for k in 0..hist.undo_count() {
                let mut buf = [0u8; 64];
                let mut len = 0;
                let mut bytes = 0;
                ok(bk_img_doc_history_step(cd, k, buf.as_mut_ptr(), buf.len(), &mut len, &mut bytes));
                names.push(String::from_utf8_lossy(&buf[..len]).into_owned());
            }
            let want: Vec<String> = hist.steps().iter().take(hist.undo_count()).map(|s| s.name.clone()).collect();
            assert_eq!(names, want);
            for s in ["brush", "eraser", "fill", "gradient", "add text", "crop", "free transform", "move"] {
                assert!(want.iter().any(|n| n == s), "no {s} step in {want:?}");
            }
            // the view's place and turn
            let (mut z, mut r) = (0.0, 0.0);
            ok(bk_img_view_zoom(cv, &mut z));
            ok(bk_img_view_rotation(cv, &mut r));
            assert_eq!((z, r, bk_img_view_flipped(cv) == 1), (view.zoom(), view.rotation(), view.flipped()));
            let (mut ox, mut oy) = (0, 0);
            ok(bk_img_view_origin(cv, &mut ox, &mut oy));
            assert_eq!((ox, oy), view.origin());
            // what the tools hold
            let mut fg = [0f32; 4];
            ok(bk_img_tools_colors(ct, fg.as_mut_ptr(), null_mut()));
            assert_eq!(fg, tools.foreground());
            let mut n = 0;
            ok(bk_img_tools_last_stroke(ct, null_mut(), 0, &mut n));
            let mut pts = vec![0f32; 3 * n];
            ok(bk_img_tools_last_stroke(ct, pts.as_mut_ptr(), n, &mut n));
            let want: Vec<f32> = tools.last_stroke().iter().flat_map(|p| [p.x, p.y, p.pressure]).collect();
            assert_eq!(pts, want);
            let (mut cur, mut shape) = (0, 0);
            ok(bk_img_tools_cursor(ct, &mut cur, &mut shape));
            assert_eq!(shape, u32::from(tools.cursor().shape()));
            let (mut data, mut len) = (null_mut(), 0);
            ok(bk_img_tools_options(ct, &mut data, &mut len));
            assert_eq!(String::from_utf8(take(data, len)).unwrap(), tools.settings().to_text());
            let mut applied = 0;
            ok(bk_img_tools_apply_preset(ct, b"big".as_ptr() as *const c_char, 3, &mut applied));
            assert_eq!(applied, 1);
            ok(bk_img_tools_apply_preset(ct, b"none".as_ptr() as *const c_char, 4, &mut applied));
            assert_eq!(applied, 0);
            ok(bk_img_tools_free(ct));
            ok(bk_img_view_free(cv));
            ok(bk_img_doc_free(cd));
        }
    }
    assert_eq!(bk_img_tools_live_handles(), 0);
}

/// A Rust view's overlay written by hand in the C text's form.
fn overlay_text(view: &View) -> String {
    let v: Vec<String> = view.overlay().iter().map(shape_text).collect();
    format!("[{}]", v.join(", "))
}

fn line_text(l: &brightkiln::imaging::doc::OverlayLine) -> String {
    use brightkiln::imaging::doc::OverlayLine;
    match l {
        OverlayLine::Ants => "\"ants\"".into(),
        OverlayLine::Contrast => "\"contrast\"".into(),
        OverlayLine::Solid(c) => format!("{{\"solid\": [{}, {}, {}, {}]}}", c[0], c[1], c[2], c[3]),
        _ => "?".into(),
    }
}

fn pts_text(p: &[(f64, f64)]) -> String {
    let v: Vec<String> = p.iter().map(|q| format!("[{:?}, {:?}]", q.0, q.1)).collect();
    format!("[{}]", v.join(", "))
}

fn shape_text(s: &brightkiln::imaging::doc::Overlay) -> String {
    use brightkiln::imaging::doc::{HandleKind, Overlay};
    match s {
        Overlay::Path { points, closed, line } => {
            format!(
                "{{\"path\": {{\"points\": {}, \"closed\": {closed}, \"line\": {}}}}}",
                pts_text(points),
                line_text(line)
            )
        }
        Overlay::Ellipse { x, y, w, h, line } => {
            format!("{{\"ellipse\": {{\"rect\": [{x:?}, {y:?}, {w:?}, {h:?}], \"line\": {}}}}}", line_text(line))
        }
        Overlay::Handle { x, y, kind, hot } => {
            let k = if *kind == HandleKind::Round { "round" } else { "square" };
            format!("{{\"handle\": {{\"at\": [{x:?}, {y:?}], \"kind\": \"{k}\", \"hot\": {hot}}}}}")
        }
        Overlay::Shade { points } => format!("{{\"shade\": {{\"points\": {}}}}}", pts_text(points)),
        _ => "?".into(),
    }
}

#[test]
fn view_rotation_flip_and_overlay_from_c() {
    let _s = serial();
    unsafe {
        let mut v = null_mut();
        ok(bk_img_view_new(100, 80, 1.0, &mut v));
        ok(bk_img_view_set_rotation(v, 390.0));
        let mut r = 0.0;
        ok(bk_img_view_rotation(v, &mut r));
        assert_eq!(r, 30.0);
        assert_ne!(bk_img_view_set_rotation(v, f64::NAN), BK_OK);
        assert_eq!(bk_img_view_flipped(v), 0);
        ok(bk_img_view_set_flip(v, 1));
        assert_eq!(bk_img_view_flipped(v), 1);
        assert_eq!(c_overlay(v), "[]");
        let t = r#"[{"path": {"points": [[1, 2], [3.5, 4]], "line": {"solid": [1, 2, 3, 4]}}}, {"handle": {"at": [5, 6], "kind": "round", "hot": true}}, {"ellipse": {"rect": [0, 0, 10, 8], "line": "contrast"}}, {"shade": {"points": [[0, 0], [9, 0], [9, 9]]}}]"#;
        ok(bk_img_view_set_overlay(v, t.as_ptr() as *const c_char, t.len()));
        let back = c_overlay(v);
        assert!(
            back.starts_with(r#"[{"path": {"points": [[1.0, 2.0], [3.5, 4.0]], "line": {"solid": [1, 2, 3, 4]}}}"#),
            "{back}"
        );
        ok(bk_img_view_set_overlay(v, back.as_ptr() as *const c_char, back.len()));
        assert_eq!(c_overlay(v), back);
        for bad in [
            "{}",
            "[{\"circle\": {}}]",
            "[{\"path\": {\"points\": [[1, 2]]}}]",
            "[1]",
            "[{\"handle\": {\"at\": [1, 1e999]}}]",
        ] {
            assert_ne!(bk_img_view_set_overlay(v, bad.as_ptr() as *const c_char, bad.len()), BK_OK, "{bad}");
            assert_eq!(c_overlay(v), back, "nothing changes on an error");
        }
        ok(bk_img_view_set_overlay(v, null(), 0));
        assert_eq!(c_overlay(v), "[]");
        ok(bk_img_view_free(v));
    }
}

#[test]
fn hostile_calls_fail_cleanly() {
    let _s = serial();
    unsafe {
        let d0 = doc(Depth::U8);
        let cd = c_doc(&d0);
        let mut cv = null_mut();
        ok(bk_img_view_new(200, 150, 1.0, &mut cv));
        let mut ct = null_mut();
        ok(bk_img_tools_new(&mut ct));
        let s = BkImgToolSample { x: 10.0, y: 10.0, time: 0.0, pressure: 1.0, tilt: [0.0, 0.0] };
        let base = BkImgToolInput {
            kind: BK_IMG_INPUT_DOWN,
            pointer: 0,
            device: BK_IMG_DEVICE_MOUSE,
            button: BK_IMG_BUTTON_PRIMARY,
            buttons: 1,
            mods: 0,
            samples: &s,
            sample_count: 1,
            dx: 0.0,
            dy: 0.0,
            lines: 0,
            x: 0.0,
            y: 0.0,
            key: 0,
            down: 1,
            repeat: 0,
            time: 0.0,
        };
        let nan = BkImgToolSample { x: f64::NAN, ..s };
        let bads = [
            BkImgToolInput { kind: 99, ..base },
            BkImgToolInput { device: 9, ..base },
            BkImgToolInput { button: 9, ..base },
            BkImgToolInput { mods: 99, ..base },
            BkImgToolInput { sample_count: 0, ..base },
            BkImgToolInput { samples: null(), ..base },
            BkImgToolInput { samples: &nan, ..base },
            BkImgToolInput { kind: BK_IMG_INPUT_MOVE, sample_count: 70_000, ..base },
            BkImgToolInput { kind: BK_IMG_INPUT_KEY, time: f64::INFINITY, ..base },
            BkImgToolInput { kind: BK_IMG_INPUT_WHEEL, dx: f64::NAN, ..base },
        ];
        for b in &bads {
            assert_ne!(bk_img_tools_event(ct, cd, cv, b), BK_OK, "{b:?}");
        }
        assert_ne!(bk_img_tools_event(ct, cd, cv, null()), BK_OK);
        assert_ne!(bk_img_tools_event(null_mut(), cd, cv, &base), BK_OK);
        assert_ne!(bk_img_tools_event(ct, null_mut(), cv, &base), BK_OK);
        assert_ne!(bk_img_tools_event(ct, cd, null_mut(), &base), BK_OK);
        assert_ne!(bk_img_tools_set_tool(ct, cd, cv, 14), BK_OK);
        assert_ne!(bk_img_tools_set_platform(ct, 7), BK_OK);
        let bad = "brightkiln tools 1\nbrush.size = -1\n";
        assert_ne!(bk_img_tools_set_options(ct, bad.as_ptr() as *const c_char, bad.len()), BK_OK);
        let nanc = [f32::NAN, 0.0, 0.0, 1.0];
        assert_ne!(bk_img_tools_set_colors(ct, nanc.as_ptr(), null()), BK_OK);
        assert_ne!(bk_img_tools_set_text(ct, cd, cv, b"x".as_ptr() as *const c_char, 1), BK_OK, "no text is wanted");
        // rich text: null when none is wanted, refused then, and bad handles
        let mut rich = std::ptr::dangling_mut::<BkRichText>();
        ok(bk_img_tools_wanted_rich_text(ct, cd, &mut rich));
        assert!(rich.is_null());
        ok(bk_rich_text_new(b"x".as_ptr() as *const c_char, 1, null(), 0, &mut rich));
        assert_ne!(bk_img_tools_set_rich_text(ct, cd, cv, rich), BK_OK, "no text is wanted");
        assert!(message().contains("wanted"), "{}", message());
        assert_ne!(bk_img_tools_set_rich_text(ct, cd, null_mut(), rich), BK_OK);
        ok(bk_rich_text_free(rich));
        assert_ne!(bk_img_tools_set_rich_text(ct, cd, cv, rich), BK_OK, "a freed handle");
        assert_ne!(bk_img_tools_set_rich_text(ct, cd, cv, null()), BK_OK);
        assert_ne!(bk_img_tools_wanted_rich_text(ct, cd, null_mut()), BK_OK);
        assert_ne!(bk_img_tools_wanted_rich_text(null(), cd, &mut rich), BK_OK);
        assert_ne!(bk_img_tools_wanted_rich_text(ct, null(), &mut rich), BK_OK);
        let mut ran = 1;
        ok(bk_img_tools_run_command(ct, cd, cv, b"nope".as_ptr() as *const c_char, 4, &mut ran));
        assert_eq!(ran, 0);
        assert_eq!(bk_img_tools_gradient_ends(ct, null_mut()), 0);
        // a document whose history is off is refused
        ok(bk_img_doc_history_off(cd));
        assert_ne!(bk_img_tools_event(ct, cd, cv, &base), BK_OK);
        assert!(message().contains("history"));
        ok(bk_img_tools_free(ct));
        ok(bk_img_tools_free(null_mut()));
        assert_ne!(bk_img_tools_free(ct), BK_OK, "freed twice");
        ok(bk_img_view_free(cv));
        ok(bk_img_doc_free(cd));
    }
    assert_eq!(bk_img_tools_live_handles(), 0);
}
