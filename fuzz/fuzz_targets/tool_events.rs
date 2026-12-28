#![no_main]
//! The tool controller (0.34: free transform and crop; 3c3: brush, eraser, eyedropper, fill, gradient,
//! text): fuzzed sequences of pointer, pen, wheel, key, modifier and interruption events,
//! commands, tool and option changes, through views of fuzzed scale, zoom, rotation and mirror. Every event is
//! taken (the values are in range), no step is left open between gestures, the overlay draws, a script recorded
//! from the start plays back to the same document, and undoing every step gets the first document back. Documents
//! may be drawn in linear light.
#[path = "../../tests/support/doc_fix.rs"]
mod doc_fix;

use brightkiln::actions::Mods;
use brightkiln::imaging::doc::tools::{Button, Device, Input, PressureCurve, Sample, Tool, Tools};
use brightkiln::imaging::doc::{Guide, History, PlayOptions, View};
use brightkiln::imaging::Depth;
use brightkiln::keys::{BK_K_0, BK_K_BACKSPACE, BK_K_DOWN, BK_K_ESCAPE, BK_K_LEFT, BK_K_RETURN, BK_K_SPACE};
use brightkiln::ui::Platform;
use libfuzzer_sys::fuzz_target;

/// Span styles for the text tool (0.36).
const STYLES: [&str; 5] = [
    "font-weight: bold",
    "font-size: 2em; font-style: italic",
    "font-size: 9px; text-decoration: underline wavy #ff0000",
    "color: #20804080; letter-spacing: 3px",
    "font-family: nowhere, bk_sans; line-height: 2",
];

const COMMANDS: [&str; 39] = [
    "tool.move",
    "tool.marquee",
    "tool.marquee_shape",
    "tool.lasso",
    "tool.lasso_mode",
    "tool.wand",
    "tool.pan",
    "tool.zoom",
    "tool.rotate_view",
    "tool.crop",
    "tool.brush",
    "tool.eraser",
    "tool.eyedropper",
    "tool.fill_group",
    "tool.fill_cycle",
    "tool.fill",
    "tool.gradient",
    "tool.text",
    "brush.smaller",
    "brush.larger",
    "brush.softer",
    "brush.harder",
    "color.swap",
    "color.reset",
    "edit.paint_mask",
    "edit.free_transform",
    "view.zoom_in",
    "view.zoom_out",
    "view.fit",
    "view.actual_size",
    "view.reset_rotation",
    "view.flip",
    "select.all",
    "select.none",
    "select.invert",
    "edit.undo",
    "edit.redo",
    "tool.cancel",
    "tool.finish",
];

fuzz_target!(|data: &[u8]| {
    if data.len() < 12 {
        return;
    }
    let seed = u64::from_le_bytes(data[..8].try_into().unwrap());
    let depth = if data[8] & 1 == 1 { Depth::U16 } else { Depth::U8 };
    let (w, h) = (1 + data[9] as u32 % 60, 1 + data[10] as u32 % 50);
    let mut doc = doc_fix::random_doc(seed, w, h, depth, 1 + (data[11] % 4) as u32);
    doc.set_linear_light(data[11] & 0x80 != 0); // painting in linear light (0.34)
    doc.set_guides(vec![Guide::Vertical(w as f64 / 2.0), Guide::Horizontal(h as f64 / 3.0)]).unwrap();
    let first = doc.clone();
    let mut hist = History::new(doc, Default::default());
    hist.set_threads(1);
    hist.record();
    let scale = [1.0, 1.5, 2.0, 0.75][(data[8] >> 1) as usize % 4];
    let mut view = View::new(40 + data[9] as u32 % 50, 30 + data[10] as u32 % 40, scale).unwrap();
    view.set_cache(hist.render_cache().clone());
    view.set_threads(1);
    view.fit(hist.document());
    view.set_rotation([0.0, 90.0, 33.0, 180.0, 271.5, 0.0, 45.0, 10.0][(data[8] >> 3) as usize % 8]).unwrap();
    view.set_flip(data[8] & 0x40 != 0);
    let mut tools = Tools::new();
    tools.set_platform(if data[8] & 0x80 != 0 { Platform::Mac } else { Platform::Other });
    let ids = hist.document().ids();
    let (lw, lh) = (view.size().0 as f64 / scale, view.size().1 as f64 / scale);
    let mut t = 0.0;
    let mut i = 12;
    let mut ops = 0;
    while i + 4 <= data.len() && ops < 200 {
        let (op, a, b, c) = (data[i], data[i + 1], data[i + 2], data[i + 3]);
        i += 4;
        ops += 1;
        t += (c % 8) as f64 * 0.1;
        let x = (a as f64 - 40.0) * lw / 176.0;
        let y = (b as f64 - 40.0) * lh / 176.0;
        let mods = Mods::from_bits(u32::from(c >> 4)).unwrap_or(Mods::NONE);
        let pointer = (c >> 3) as u32 & 1;
        let device = [Device::Mouse, Device::Pen, Device::Eraser, Device::Touch][(c & 3) as usize];
        let sample =
            Sample { pressure: (c % 11) as f32 / 10.0, tilt: [(a % 181) as f32 - 90.0, 0.0], ..Sample::at(x, y, t) };
        let input = match op % 16 {
            0 | 1 => Input::Down {
                pointer,
                device,
                button: [Button::Primary, Button::Primary, Button::Middle, Button::Secondary][(op >> 4) as usize % 4],
                at: sample,
                mods,
            },
            2..=5 => {
                let n = 1 + (op >> 4) as usize % 4;
                let samples = (0..n)
                    .map(|k| Sample { x: x + k as f64, y: y - k as f64, time: t + k as f64 * 0.004, ..sample })
                    .collect();
                Input::Move { pointer, device, buttons: (op >> 6) | 1, samples, mods }
            }
            6 | 7 => Input::Up {
                pointer,
                button: if op & 0x10 != 0 { Button::Middle } else { Button::Primary },
                at: sample,
                mods,
            },
            8 => Input::Wheel {
                dx: (a as f64 - 128.0) / 16.0,
                dy: (b as f64 - 128.0) / 16.0,
                lines: c & 1 == 1,
                x,
                y,
                mods,
            },
            9 => {
                let key = [BK_K_SPACE, BK_K_ESCAPE, BK_K_RETURN, BK_K_BACKSPACE, BK_K_LEFT, BK_K_DOWN, 0, 300, BK_K_0]
                    [a as usize % 9];
                let key = if key == BK_K_0 { BK_K_0 + (b >> 2) as i32 % 10 } else { key };
                Input::Key { key, down: b & 1 == 1, repeat: b & 2 == 2, time: t, mods }
            }
            10 => Input::Mods(mods),
            11 => [Input::Leave, Input::FocusLost, Input::Deactivated, Input::ModalOpened][a as usize % 4].clone(),
            12 => {
                tools.run_command(&mut hist, &mut view, COMMANDS[a as usize % COMMANDS.len()]).unwrap();
                continue;
            }
            13 => {
                tools.set_tool_with(&mut hist, &mut view, Tool::ALL[a as usize % Tool::ALL.len()]);
                let id = if ids.is_empty() { None } else { Some(ids[b as usize % ids.len()]) };
                tools.set_layer(id);
                tools.set_mask(c & 1 == 1);
                if c & 2 == 2 {
                    tools
                        .set_foreground([a as f32 / 255.0, b as f32 / 255.0, c as f32 / 255.0, (a ^ b) as f32 / 255.0])
                        .unwrap();
                }
                // text the tool asked for (an error when none is wanted, or the layer went away)
                if c & 4 == 4 {
                    let text = ["", "a", "Hi\nthere", "x\u{7}"][(c >> 3) as usize % 4];
                    if a & 128 == 0 {
                        let _ = tools.set_text(&mut hist, &mut view, text);
                    } else if let Some(mut rich) = tools.wanted_rich_text(&hist) {
                        // styled text (0.36): the wanted text with more at its start and a fuzzed span
                        rich.replace_range(0..0, text).unwrap();
                        let n = rich.text().len();
                        // (on characters: the text has letters of several bytes)
                        let on = |i: usize| (0..=i).rev().find(|&i| rich.text().is_char_boundary(i)).unwrap_or(0);
                        let (p, q) = (on(usize::from(b) % (n + 1)), on(usize::from(a & 127) % (n + 1)));
                        let css = STYLES[usize::from(b) % STYLES.len()];
                        let style = brightkiln::text::Style::from_css(css).unwrap();
                        // (refused, changing nothing, when it crosses one of the layer's spans: they must nest)
                        let before = rich.clone();
                        if rich.push_tagged_span(p.min(q)..p.max(q), style, u64::from(b & 3)).is_err() {
                            assert_eq!(rich, before);
                        }
                        if tools.set_rich_text(&mut hist, &mut view, &rich).is_ok() && !rich.text().is_empty() {
                            assert_eq!(tools.wanted_rich_text(&hist).as_ref(), Some(&rich));
                        }
                    } else {
                        assert!(tools.set_text(&mut hist, &mut view, "x").is_err(), "no text is wanted");
                    }
                }
                continue;
            }
            14 => {
                let mut o = tools.options().clone();
                o.moving.auto_select = a & 1 == 1;
                o.moving.groups = a & 2 == 2;
                o.zoom.scrubby = a & 4 == 4;
                o.lasso.polygon = a & 8 == 8;
                o.wand.merged = a & 16 == 16;
                o.wand.tolerance = b as f32;
                o.general.drag_threshold = (c % 8) as f64;
                o.crop.delete = c & 8 == 8;
                o.brush.size = 0.5 + (b % 64) as f32 * 1.5;
                o.brush.smoothing = (a % 5) as f64 * 12.0;
                o.brush.curves = c & 16 == 16;
                o.brush.size_pressure = (c % 3) as f32 / 2.0;
                o.eraser.size = 0.5 + (a % 40) as f32;
                o.eraser.curves = c & 32 == 32;
                o.eyedropper.size = [1, 3, 5][a as usize % 3];
                o.eyedropper.merged = b & 1 == 1;
                o.fill.merged = b & 2 == 2;
                o.fill.contiguous = b & 4 == 4;
                o.gradient.reverse = c & 64 == 64;
                o.pen.pressure = PressureCurve::new(&[(0.0, 0.0), (a as f32 / 256.0, b as f32 / 512.0), (1.0, 1.0)])
                    .unwrap_or_default();
                tools.set_options(o).unwrap();
                continue;
            }
            _ => {
                // draw what the view shows, overlay and all
                view.set_ants_phase(a % 8);
                let shown = tools.shown(&hist).clone();
                view.render(&shown).unwrap();
                continue;
            }
        };
        tools.event(&mut hist, &mut view, &input).unwrap();
        assert!(tools.busy() || !hist.in_step(), "a step left open between gestures");
        while tools.poll().is_some() {}
    }
    tools.cancel(&mut hist, &mut view);
    assert!(!tools.busy() && !hist.in_step());
    // the gestures' commands play back to the same document
    let script = hist.take_script().unwrap();
    let mut again = History::new(first.clone(), Default::default());
    again.set_threads(1);
    script.play(&mut again, &PlayOptions::default()).unwrap();
    assert!(again.document() == hist.document(), "a script played back differently");
    // and undoing every step gives the first document back
    while hist.can_undo() {
        hist.undo().unwrap();
    }
    assert!(hist.document() == &first, "undoing every step did not give the first document back");
});
