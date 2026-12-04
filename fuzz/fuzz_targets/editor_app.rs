#![no_main]
//! The editor app (0.34 5a3, 5b1): fuzzed sequences of what a user does (commands of every menu but the file
//! dialogs', pointer presses, drags and wheels anywhere in the window, keys, typed text, dialog answers, the
//! panels' widgets clicked, fields set), or a fuzzed app script run with no window. Nothing panics, every frame
//! draws, and quitting answers every question.
use brightkiln::editor::{run_script, App, AppOptions, ScriptOptions, SCRIPT_HEADER};
use brightkiln::imaging::doc::Document;
use brightkiln::imaging::Depth;
use brightkiln::ui::Platform;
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

fn app() -> App {
    let o = AppOptions {
        width: 480,
        height: 320,
        platform: Platform::Other,
        threads: 1,
        system_places: Some(Vec::new()),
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
                let k = [brightkiln::keys::BK_K_RETURN, brightkiln::keys::BK_K_ESCAPE, brightkiln::keys::BK_K_TAB,
                    brightkiln::keys::BK_K_A, brightkiln::keys::BK_K_Z, brightkiln::keys::BK_K_SPACE][b(1) as usize % 6];
                let mods = brightkiln::actions::Mods::from_bits(b(2) & 0xF).unwrap_or(brightkiln::actions::Mods::NONE);
                a.key(k, b(3) & 1 == 0, false, mods);
            }
            5 => {
                let s: String = c[1..].iter().map(|&v| char::from(b'0' + v % 10)).collect();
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
            9 => a.focus_lost(),
            10 => {
                let _ = a.resize(200 + b(1) as u32 * 4, 160 + b(2) as u32 * 3, 1.0 + (b(3) % 3) as f32 * 0.5);
            }
            _ => {}
        }
        t += 0.05;
        a.frame(t);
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
