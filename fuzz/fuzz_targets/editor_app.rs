#![no_main]
//! The editor app (0.34): fuzzed sequences of what a user does (commands of every menu but the file
//! dialogs', pointer presses, drags and wheels anywhere in the window, keys, typed text, dialog answers, the
//! panels' widgets clicked, fields set), or a fuzzed app script run with no window. Nothing panics, every frame
//! draws, and quitting answers every question. 4c2b2 adds a panel of its own in the app's window: a label that
//! wraps at the width it is given, one at a fixed width with an ellipsis, a rich label and a wrapping text area,
//! their texts and widths changed, arrow keys with modifiers into the focused field, the window's focus coming
//! back; after every frame the focused text field and the area check themselves (`Ui::check_text_field`).
use brightkiln::editor::{run_script, App, AppOptions, ScriptOptions, SCRIPT_HEADER};
use brightkiln::imaging::doc::Document;
use brightkiln::imaging::Depth;
use brightkiln::keys::*;
use brightkiln::text::{RichText, Style};
use brightkiln::ui::{Platform, Size, TextOverflow, Ui, WidgetId};
use libfuzzer_sys::fuzz_target;

const COMMANDS: [&str; 40] = [
    "file.new",
    "file.close",
    "layer.new",
    "layer.new_group",
    "layer.duplicate",
    "layer.delete",
    "layer.group",
    "layer.ungroup",
    "layer.merge_down",
    "layer.merge",
    "layer.merge_visible",
    "layer.flatten",
    "layer.lock",
    "layer.clip",
    "layer.mask_add",
    "layer.mask_hide",
    "layer.mask_apply",
    "layer.mask_toggle",
    "layer.rasterize",
    "layer.properties",
    "layer.adjustment.levels",
    "layer.adjustment.curves",
    "image.rotate_cw",
    "image.flip_vertical",
    "image.crop_to_selection",
    "image.depth_16",
    "image.linear_light",
    "image.size",
    "image.canvas_size",
    "image.rotate",
    "adjust.hsl",
    "adjust.invert",
    "filter.gaussian_blur",
    "filter.morphology",
    "select.all",
    "select.none",
    "tool.brush",
    "tool.marquee",
    "edit.undo",
    "edit.redo",
];

const TEXTS: [&str; 4] = [
    "A label of several words that wraps",
    "",
    "e\u{301}👍🏽 don't\nAverylongwordwithoutanyspacesatall 3.14\n\tx",
    "क्षि 中文字",
];

/// The fuzz target's own widgets: a column with two labels, a rich label and a text area.
fn extra(ui: &mut Ui) -> Option<[WidgetId; 5]> {
    let col = ui.add_column(ui.root()).ok()?;
    ui.set_size(col, Size::Fixed(120.0), Size::Fit).ok()?;
    let wrap = ui.add_label(col, TEXTS[0]).ok()?;
    ui.set_wrap(wrap, true).ok()?;
    let fixed = ui.add_label(col, TEXTS[2]).ok()?;
    ui.set_wrap_width(fixed, Some(60.0)).ok()?;
    ui.set_text_overflow(fixed, TextOverflow::Ellipsis).ok()?;
    let mut rt = RichText::new(TEXTS[0], Style::new());
    rt.push_span(0..5, Style::new().size_px(20.0)).ok()?;
    let rich = ui.add_rich_label(col, &rt).ok()?;
    ui.set_wrap(rich, true).ok()?;
    let area = ui.add_text_area(col, TEXTS[2]).ok()?;
    ui.set_wrap(area, true).ok()?;
    ui.set_size(area, Size::Fill(1.0), Size::Fixed(50.0)).ok()?;
    ui.set_placeholder(area, "Notes").ok()?;
    Some([col, wrap, fixed, rich, area])
}

/// The one folder the app's file dialogs may show (clicks can make and rename folders there): never the user's.
/// Emptied for every input, so folders made by earlier inputs do not pile up and slow the dialogs down.
fn files() -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("bk_fuzz_editor_files_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::create_dir_all(&d);
    d
}

/// A settings folder whose New dialog starts at 64 by 48 pixels: under the fuzzer's instrumentation a 1920 by
/// 1080 picture (the default) made and flattened took 25 s, so runs did little but replay slow inputs (a release
/// build does both in under 60 ms). Written again for every input, since the app keeps the last size made.
fn small_settings() -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("bk_fuzz_editor_settings_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::create_dir_all(&d);
    let s = brightkiln::editor::AppSettings { new_size: [64, 48], ..Default::default() };
    let _ = std::fs::write(d.join("settings.txt"), s.to_text().expect("settings text"));
    d
}

fn app() -> App {
    let o = AppOptions {
        width: 480,
        height: 320,
        platform: Platform::Other,
        threads: 1,
        system_places: Some(Vec::new()),
        files_root: Some(files()),
        settings: Some(small_settings()),
        ..Default::default()
    };
    App::new(o).expect("an app")
}

fuzz_target!(|data: &[u8]| {
    if data.first() == Some(&0) {
        // an app script: lines that write files or open dialogs on folders are left out
        let text = String::from_utf8_lossy(&data[1..]);
        let body: Vec<&str> = text
            .lines()
            .take(48)
            .filter(|l| {
                let w = l.trim_start();
                !(w.starts_with("screenshot") || w.starts_with("open") || w.starts_with("answer file"))
                    && !w.contains("file.")
            })
            .collect();
        let script = format!("{SCRIPT_HEADER}\nsize 480 320\n{}\n", body.join("\n"));
        let out = std::env::temp_dir().join(format!("bk_fuzz_editor_app_{}", std::process::id()));
        let mut o = ScriptOptions { out, max_frames: 30, ..Default::default() };
        o.app.threads = 1;
        o.app.system_places = Some(Vec::new());
        o.app.files_root = Some(files());
        o.app.settings = Some(small_settings());
        let _ = run_script(&script, &o);
        return;
    }
    let mut a = app();
    let mut d = Document::new(40, 30, Depth::U8).expect("a document");
    let mut r = brightkiln::imaging::Raster::new(40, 30, brightkiln::imaging::PixelFormat::RGBA8).expect("pixels");
    r.fill([1.0, 1.0, 1.0, 1.0]);
    let _ = d.push(brightkiln::imaging::doc::Layer::pixels("bg", r));
    let _ = a.add_document(d, "fuzz");
    let names = a.widget_names();
    let mut own: Option<[WidgetId; 5]> = None;
    let mut t = 0.0;
    for c in data.chunks(4).take(200) {
        let b = |i: usize| c.get(i).copied().unwrap_or(0);
        let (x, y) = (b(1) as i32 * 480 / 256, b(2) as i32 * 320 / 256);
        match b(0) % 12 {
            0 => {
                let _ = a.run_command(COMMANDS[b(1) as usize % COMMANDS.len()]);
            }
            1 => {
                a.pointer_moved(x, y);
            }
            2 => {
                a.pointer_button(1 + (b(3) % 3) as i32, b(3) & 4 != 0, x, y);
            }
            3 => {
                a.pointer_wheel(0.0, b(3) as f32 / 32.0 - 4.0, true, x, y);
            }
            4 => {
                let k = [
                    brightkiln::keys::BK_K_RETURN,
                    brightkiln::keys::BK_K_ESCAPE,
                    brightkiln::keys::BK_K_TAB,
                    brightkiln::keys::BK_K_A,
                    brightkiln::keys::BK_K_Z,
                    brightkiln::keys::BK_K_SPACE,
                ][b(1) as usize % 6];
                let mods = brightkiln::actions::Mods::from_bits(b(2) & 0xF).unwrap_or(brightkiln::actions::Mods::NONE);
                a.key(k, b(3) & 1 == 0, false, mods);
            }
            5 => {
                // In a dialog, numbers of up to 3 digits: the New dialog's width and height typed as 6 digits made
                // an 8000-pixel picture that took 16 s and 250 MB to make under the fuzzer, and an input making
                // and flattening such pictures ran out of the fuzzer's 2 GB. Other fields take any text.
                let ui = a.ui();
                let in_dialog = !ui.dialogs().is_empty();
                let room = ui.focused().filter(|_| in_dialog).map_or(3, |f| {
                    let len = ui.text_len(f).unwrap_or(0);
                    let sel = ui.text_selection(f).map_or(0, |(x, y)| x.abs_diff(y));
                    3usize.saturating_sub(len - sel.min(len))
                });
                let s: String = c[1..].iter().take(room).map(|&v| char::from(b'0' + v % 10)).collect();
                a.type_text(&s);
            }
            6 => {
                if let Some(&dlg) = a.ui().dialogs().last() {
                    let _ = a.ui_mut().close_dialog(dlg, 1 + (b(1) % 3) as u32);
                }
            }
            7 => {
                if let Some(w) = names.get(b(1) as usize % names.len().max(1)).and_then(|n| a.widget_named(n)) {
                    if let Some(rect) = a.ui().rect(w) {
                        let (cx, cy) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
                        a.pointer_moved(cx, cy);
                        a.pointer_button(1, true, cx, cy);
                        a.pointer_button(1, false, cx, cy);
                    }
                }
            }
            8 => {
                for n in ["dialog.width", "dialog.height", "dialog.angle", "dialog.gamma.text", "dialog.name"] {
                    if let Some(w) = a.widget_named(n) {
                        let _ = a.ui_mut().set_text(w, &format!("{}", b(1) as i32 - 20));
                    }
                }
            }
            9 if b(1) & 1 == 0 => a.focus_lost(),
            9 => a.focus_gained(),
            10 => {
                let _ = a.resize(200 + b(1) as u32 * 4, 160 + b(2) as u32 * 3, 1.0 + (b(3) % 3) as f32 * 0.5);
            }
            _ => {
                let ui = a.ui_mut();
                if own.is_none() {
                    own = extra(ui);
                }
                if let Some(w) = own {
                    match b(1) % 5 {
                        0 => {
                            let _ = ui.set_text(w[1 + b(2) as usize % 4], TEXTS[b(3) as usize % TEXTS.len()]);
                        }
                        1 => {
                            let _ = ui.set_size(w[0], Size::Fixed(f32::from(b(2)) * 2.0), Size::Fit);
                        }
                        2 => {
                            let _ = ui.focus(w[4]);
                        }
                        3 => {
                            let k = [BK_K_LEFT, BK_K_RIGHT, BK_K_UP, BK_K_DOWN, BK_K_HOME, BK_K_END, BK_K_BACKSPACE]
                                [b(2) as usize % 7];
                            let mods = brightkiln::actions::Mods::from_bits(b(3) & 0xF).unwrap();
                            a.key(k, true, false, mods);
                            a.key(k, false, false, mods);
                        }
                        _ => {
                            let _ = ui.set_wrap(w[4], b(2) & 1 == 0);
                        }
                    }
                }
            }
        }
        t += 0.05;
        a.frame(t);
        let ui = a.ui_mut();
        for w in ui.focused().into_iter().chain(own.map(|w| w[4])) {
            if let Err(e) = ui.check_text_field(w) {
                panic!("text field {w:?}: {e}");
            }
        }
    }
    let _ = a.screenshot();
    a.quit();
    for i in 0..8 {
        // Don't Save for every question
        if let Some(&dlg) = a.ui().dialogs().last() {
            let _ = a.ui_mut().close_dialog(dlg, 2);
        }
        a.frame(t + i as f64);
    }
});
