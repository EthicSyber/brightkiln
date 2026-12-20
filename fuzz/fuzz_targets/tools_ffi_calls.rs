#![no_main]
//! The tool controller through C (0.34): fuzzed `bk_img_tools_*` calls (events of every kind with fuzzed fields,
//! commands, tools, layers, options and presets text, colours, text, finish and cancel, polls) and the view's
//! rotation, flip and overlay text, made on C handles and the same calls on Rust's `Tools`, `History` and `View`.
//! Every result code agrees; the documents, the events polled, the overlays and the views' turns end equal; fuzzed
//! text and values are refused or read without harm, and no handle is left.
#[path = "../../tests/support/doc_fix.rs"]
mod doc_fix;

use brightkiln::actions::Mods;
use brightkiln::imaging::doc::tools::{Button, Device, Input, Sample, Tool, ToolSettings, Tools};
use brightkiln::imaging::doc::{Document, History, View};
use brightkiln::imaging::Depth;
use brightkiln::ui::Platform;
use brightkiln::*;
use libfuzzer_sys::fuzz_target;
use std::os::raw::c_char;
use std::ptr::{null, null_mut};

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn get(&mut self) -> u8 {
        match self.0.split_first() {
            Some((&b, rest)) => {
                self.0 = rest;
                b
            }
            None => 0,
        }
    }
    fn coord(&mut self, span: f64) -> f64 {
        (self.get() as f64 - 40.0) * span / 176.0
    }
}

const COMMANDS: [&str; 12] = [
    "tool.brush",
    "tool.gradient",
    "edit.free_transform",
    "select.all",
    "select.none",
    "edit.undo",
    "edit.redo",
    "color.swap",
    "brush.larger",
    "view.flip",
    "tool.finish",
    "nope",
];

const OPTIONS: [&str; 4] = [
    "brightkiln tools 1\nbrush.size = 4\nbrush.smoothing = 0\nbrush.curves = false\n",
    "brightkiln tools 1\nbrush.size = 30\npen.pressure = 0 0, 0.5 0.1, 1 1\npreset.p.eraser.size = 9\n",
    "brightkiln tools 1\nbrush.size = 0\n",
    "not tools text",
];

const OVERLAYS: [&str; 4] = [
    "[]",
    r#"[{"path": {"points": [[1, 2], [30, 40]], "closed": true, "line": "ants"}}, {"handle": {"at": [5, 5]}}]"#,
    r#"[{"circle": {}}]"#,
    r#"[{"shade": {"points": [[0, 0], [9, 0], [9, 9]]}}, {"ellipse": {"rect": [1, 1, 8, 6], "line": "contrast"}}]"#,
];

unsafe fn c_doc(d: &Document) -> *mut BkImgDoc {
    let f = d.to_bkimage(&Default::default()).unwrap();
    let mut l = BkImgLoaded { doc: null_mut(), kind: 0, image_format: 0 };
    assert_eq!(bk_img_doc_load(f.as_ptr(), f.len(), null(), 0, null(), &mut l), BK_OK);
    assert_eq!(bk_img_doc_history_on(l.doc, &BkImgHistoryLimits { max_bytes: 1 << 30, max_steps: 100 }), BK_OK);
    l.doc
}

unsafe fn rust_doc(d: *const BkImgDoc) -> Document {
    let (mut data, mut len) = (null_mut(), 0);
    assert_eq!(bk_img_doc_to_bkimage(d, null(), 0, null(), &mut data, &mut len), BK_OK);
    let v = std::slice::from_raw_parts(data, len).to_vec();
    bk_buffer_free(data, len);
    brightkiln::imaging::doc::load(&v, &Default::default()).unwrap().document
}

unsafe fn c_text(
    f: unsafe extern "C" fn(*const BkImgView, *mut *mut u8, *mut usize) -> i32,
    v: *const BkImgView,
) -> String {
    let (mut data, mut len) = (null_mut(), 0);
    assert_eq!(f(v, &mut data, &mut len), BK_OK);
    let s = String::from_utf8(std::slice::from_raw_parts(data, len).to_vec()).unwrap();
    bk_buffer_free(data, len);
    s
}

fn code<T>(r: Result<T, brightkiln::imaging::ImagingError>) -> bool {
    r.is_ok()
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 12 {
        return;
    }
    let seed = u64::from_le_bytes(data[..8].try_into().unwrap());
    let depth = if data[8] & 1 == 1 { Depth::U16 } else { Depth::U8 };
    let (w, h) = (1 + data[9] as u32 % 48, 1 + data[10] as u32 % 40);
    let d0 = doc_fix::random_doc(seed, w, h, depth, 1 + (data[11] % 3) as u32);
    let mut hist = History::new(d0.clone(), Default::default());
    hist.set_threads(1);
    let scale = [1.0, 1.5, 2.0][(data[8] >> 1) as usize % 3];
    let (vw, vh) = (40 + data[9] as u32 % 40, 30 + data[10] as u32 % 30);
    let mut view = View::new(vw, vh, scale).unwrap();
    view.set_threads(1);
    view.fit(&d0);
    let mut tools = Tools::new();
    tools.set_platform(Platform::Other);
    let ids = d0.ids();
    let (lw, lh) = (vw as f64 / scale, vh as f64 / scale);
    let mut b = Bytes(&data[12..]);
    unsafe {
        let cd = c_doc(&d0);
        assert_eq!(bk_img_doc_set_threads(cd, 1), BK_OK);
        let mut cv = null_mut();
        assert_eq!(bk_img_view_new(vw, vh, scale, &mut cv), BK_OK);
        assert_eq!(bk_img_view_set_threads(cv, 1), BK_OK);
        assert_eq!(bk_img_view_fit(cv, cd), BK_OK);
        let mut ct = null_mut();
        assert_eq!(bk_img_tools_new(&mut ct), BK_OK);
        assert_eq!(bk_img_tools_set_platform(ct, BK_UI_PLATFORM_OTHER), BK_OK);
        let mut t = 0.0;
        for _ in 0..80 {
            if b.0.is_empty() {
                break;
            }
            let op = b.get();
            match op % 12 {
                0..=4 => {
                    // an event with fuzzed fields
                    let kind = 1 + (op >> 4) as u32 % 11; // 11: not a kind
                    let device = b.get() as u32 % 5; // 4: not a device
                    let button = b.get() as u32 % 4;
                    let mods = b.get() as u32 % 20;
                    let n = 1 + (b.get() % 4) as usize;
                    t += 0.1;
                    let samples: Vec<BkImgToolSample> = (0..n)
                        .map(|k| BkImgToolSample {
                            x: b.coord(lw),
                            y: b.coord(lh),
                            time: t + k as f64 * 0.01,
                            pressure: (b.get() % 12) as f32 / 10.0, // past 1: refused
                            tilt: [0.0, 0.0],
                        })
                        .collect();
                    let key = [0x20, 27, 13, 8, 0x30 + (op as i32 % 10), 1073741904][b.get() as usize % 6];
                    let e = BkImgToolInput {
                        kind,
                        pointer: (op >> 3) as u32 & 1,
                        device,
                        button,
                        buttons: (b.get() % 8) as u32,
                        mods,
                        samples: samples.as_ptr(),
                        sample_count: samples.len(),
                        dx: b.coord(10.0),
                        dy: b.coord(10.0),
                        lines: (op & 1) as i32,
                        x: b.coord(lw),
                        y: b.coord(lh),
                        key,
                        down: (op & 2 != 0) as i32,
                        repeat: 0,
                        time: t,
                    };
                    let c = bk_img_tools_event(ct, cd, cv, &e);
                    // the same event in Rust, when it is one
                    let dev = [Some(Device::Mouse), Some(Device::Pen), Some(Device::Eraser), Some(Device::Touch), None]
                        [device as usize];
                    let but =
                        [Some(Button::Primary), Some(Button::Secondary), Some(Button::Middle), None][button as usize];
                    let m = u8::try_from(mods).ok().and_then(Mods::from_bits);
                    let s = |k: usize| {
                        let a = &samples[k];
                        Sample { x: a.x, y: a.y, time: a.time, pressure: a.pressure, tilt: a.tilt }
                    };
                    let input = match (kind, dev, but, m) {
                        (7, ..) => Some(Input::Leave),
                        (8, ..) => Some(Input::FocusLost),
                        (9, ..) => Some(Input::Deactivated),
                        (10, ..) => Some(Input::ModalOpened),
                        (_, _, _, None) => None,
                        (1, Some(device), Some(button), Some(mods)) => {
                            Some(Input::Down { pointer: e.pointer, device, button, at: s(0), mods })
                        }
                        (2, Some(device), _, Some(mods)) => Some(Input::Move {
                            pointer: e.pointer,
                            device,
                            buttons: (e.buttons & 7) as u8,
                            samples: (0..n).map(s).collect(),
                            mods,
                        }),
                        (3, _, Some(button), Some(mods)) => {
                            Some(Input::Up { pointer: e.pointer, button, at: s(0), mods })
                        }
                        (4, _, _, Some(mods)) => {
                            Some(Input::Wheel { dx: e.dx, dy: e.dy, lines: e.lines != 0, x: e.x, y: e.y, mods })
                        }
                        (5, _, _, Some(mods)) => {
                            Some(Input::Key { key, down: e.down != 0, repeat: false, time: t, mods })
                        }
                        (6, _, _, Some(mods)) => Some(Input::Mods(mods)),
                        _ => None,
                    };
                    match input {
                        Some(i) => {
                            let r = tools.event(&mut hist, &mut view, &i);
                            assert_eq!(c == BK_OK, code(r), "{i:?}");
                        }
                        None => assert_ne!(c, BK_OK),
                    }
                }
                5 => {
                    let n = COMMANDS[b.get() as usize % COMMANDS.len()];
                    let mut ran = 0;
                    let c = bk_img_tools_run_command(ct, cd, cv, n.as_ptr() as *const c_char, n.len(), &mut ran);
                    let r = tools.run_command(&mut hist, &mut view, n);
                    assert_eq!(c == BK_OK, r.is_ok());
                    if let Ok(known) = r {
                        assert_eq!(ran == 1, known);
                    }
                }
                6 => {
                    let k = b.get() as u32 % 15; // 14: not a tool
                    let c = bk_img_tools_set_tool(ct, cd, cv, k);
                    match Tool::ALL.get(k as usize) {
                        Some(&tool) => {
                            assert_eq!(c, BK_OK);
                            tools.set_tool_with(&mut hist, &mut view, tool);
                        }
                        None => assert_ne!(c, BK_OK),
                    }
                    let id = if ids.is_empty() { None } else { Some(ids[b.get() as usize % ids.len()]) };
                    tools.set_layer(id);
                    assert_eq!(bk_img_tools_set_layer(ct, id.map_or(0, |l| l.get())), BK_OK);
                    let on = b.get() & 1 == 1;
                    tools.set_mask(on);
                    assert_eq!(bk_img_tools_set_mask(ct, on as i32), BK_OK);
                }
                7 => {
                    let s = OPTIONS[b.get() as usize % OPTIONS.len()];
                    let c = bk_img_tools_set_options(ct, s.as_ptr() as *const c_char, s.len());
                    let r = ToolSettings::from_text(s).and_then(|v| tools.set_settings(v));
                    assert_eq!(c == BK_OK, r.is_ok());
                    let mut applied = 0;
                    assert_eq!(bk_img_tools_apply_preset(ct, b"p".as_ptr() as *const c_char, 1, &mut applied), BK_OK);
                    assert_eq!(applied == 1, tools.apply_preset("p"));
                }
                8 => {
                    let f = [b.get() as f32 / 200.0, b.get() as f32 / 255.0, 0.5, 1.0];
                    assert_eq!(bk_img_tools_set_colors(ct, f.as_ptr(), null()), BK_OK);
                    tools.set_foreground(f).unwrap();
                    let pick = b.get();
                    let text = ["", "a", "Hi\nthere", "x\u{7}"][pick as usize % 4];
                    if pick & 128 != 0 {
                        // styled text (0.36): what is wanted, in both, then with more text and a span
                        let mut cr = null_mut();
                        assert_eq!(bk_img_tools_wanted_rich_text(ct, cd, &mut cr), BK_OK);
                        let want = tools.wanted_rich_text(&hist);
                        assert_eq!(cr.is_null(), want.is_none());
                        let Some(mut rich) = want else {
                            assert_ne!(bk_img_tools_set_rich_text(ct, cd, cv, null()), BK_OK);
                            continue;
                        };
                        rich.replace_range(0..0, text).unwrap();
                        let p = text.as_ptr() as *const c_char;
                        assert_eq!(bk_rich_text_replace_range(cr, 0, 0, p, text.len()), BK_OK);
                        let end = usize::from(pick >> 2 & 31) % (rich.text().len() + 1);
                        let css = ["font-weight: bold", "font-size: 2em; color: #ff0000"][usize::from(pick >> 6 & 1)];
                        let style = brightkiln::text::Style::from_css(css).unwrap();
                        let r = rich.push_span(0..end, style);
                        let c = bk_rich_text_push_span(cr, 0, end, css.as_ptr() as *const c_char, css.len());
                        assert_eq!(c == BK_OK, r.is_ok());
                        let c = bk_img_tools_set_rich_text(ct, cd, cv, cr);
                        let r = tools.set_rich_text(&mut hist, &mut view, &rich);
                        assert_eq!(c == BK_OK, r.is_ok());
                        assert_eq!(bk_rich_text_free(cr), BK_OK);
                        continue;
                    }
                    let c = bk_img_tools_set_text(ct, cd, cv, text.as_ptr() as *const c_char, text.len());
                    let r = tools.set_text(&mut hist, &mut view, text);
                    assert_eq!(c == BK_OK, r.is_ok());
                }
                9 => {
                    if op & 16 != 0 {
                        assert_eq!(bk_img_tools_finish(ct, cd, cv), BK_OK);
                        tools.finish(&mut hist, &mut view);
                    } else {
                        assert_eq!(bk_img_tools_cancel(ct, cd, cv), BK_OK);
                        tools.cancel(&mut hist, &mut view);
                    }
                }
                10 => {
                    let deg = [0.0, 90.0, 33.0, 271.5][b.get() as usize % 4];
                    assert_eq!(bk_img_view_set_rotation(cv, deg), BK_OK);
                    view.set_rotation(deg).unwrap();
                    let fl = b.get() & 1 == 1;
                    assert_eq!(bk_img_view_set_flip(cv, fl as i32), BK_OK);
                    view.set_flip(fl);
                }
                _ => {
                    // overlay text on a spare view: refused or read back the same
                    let s = OVERLAYS[b.get() as usize % OVERLAYS.len()];
                    let mut sv = null_mut();
                    assert_eq!(bk_img_view_new(8, 8, 1.0, &mut sv), BK_OK);
                    if bk_img_view_set_overlay(sv, s.as_ptr() as *const c_char, s.len()) == BK_OK {
                        let back = c_text(bk_img_view_overlay, sv);
                        assert_eq!(bk_img_view_set_overlay(sv, back.as_ptr() as *const c_char, back.len()), BK_OK);
                        assert_eq!(c_text(bk_img_view_overlay, sv), back);
                    } else {
                        assert_eq!(c_text(bk_img_view_overlay, sv), "[]");
                    }
                    assert_eq!(bk_img_view_free(sv), BK_OK);
                }
            }
            // the same events, in order, and the same busy state
            let mut e = std::mem::zeroed::<BkImgToolEvent>();
            let mut got = 0;
            while bk_img_tools_poll(ct, &mut e) == 1 {
                got += 1;
            }
            let want = std::iter::from_fn(|| tools.poll()).count();
            assert_eq!(got, want);
            assert_eq!(bk_img_tools_busy(ct) == 1, tools.busy());
        }
        assert_eq!(bk_img_tools_cancel(ct, cd, cv), BK_OK);
        tools.cancel(&mut hist, &mut view);
        assert!(rust_doc(cd) == *hist.document(), "the documents differ");
        let mut r = 0.0;
        assert_eq!(bk_img_view_rotation(cv, &mut r), BK_OK);
        assert_eq!((r, bk_img_view_flipped(cv) == 1), (view.rotation(), view.flipped()));
        assert_eq!(bk_img_tools_free(ct), BK_OK);
        assert_eq!(bk_img_view_free(cv), BK_OK);
        assert_eq!(bk_img_doc_free(cd), BK_OK);
    }
    assert_eq!(bk_img_tools_live_handles(), 0);
});
