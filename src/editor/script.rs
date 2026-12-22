//! The app's scripted mode (0.34): an [`App`] driven by lines of text with no window, as a user would drive it
//! (commands, keys, pointer events on named widgets or canvas points, typed text, dialog answers), with
//! screenshots drawn by the software renderer. Document edits by number belong to session scripts
//! ([`Script`](crate::imaging::doc::Script)); these drive the app itself.
//!
//! The script's lines are described at [`run_script`].

use super::{App, AppOptions};
use crate::actions::Mods;
use crate::imaging::{ImagingError, PixelFormat, Raster};
use crate::ui::{Chord, Platform, WidgetId};
use std::path::{Path, PathBuf};

/// How [`run_script`] runs.
#[derive(Clone, Debug)]
pub struct ScriptOptions {
    /// The app's options (its settings folder `None`: `settings` inside `out`).
    pub app: AppOptions,
    /// The output folder: screenshots, files answered to file dialogs and the settings folder go here (made if
    /// missing).
    pub out: PathBuf,
    /// The folder `open` paths are relative to (default: the current folder).
    pub base: PathBuf,
    /// The most frames `wait` and `quit` run before giving up (default 6000).
    pub max_frames: u32,
}

impl Default for ScriptOptions {
    fn default() -> ScriptOptions {
        ScriptOptions {
            app: AppOptions { platform: Platform::Other, ..Default::default() },
            out: PathBuf::from("."),
            base: PathBuf::new(),
            max_frames: 6000,
        }
    }
}

/// What [`run_script`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptReport {
    /// The lines run (comments and blank lines not counted).
    pub lines: usize,
    /// The screenshots written, in order.
    pub screenshots: Vec<PathBuf>,
    /// The app's notes ([`App::take_notes`]) and the messages its dialogs showed, in order.
    pub notes: Vec<String>,
    /// Whether the app finished quitting.
    pub quit: bool,
}

/// The first line every app script starts with.
pub const SCRIPT_HEADER: &str = "brightkiln editor script 1";

/// Splits a line into words: bare words, and strings in double quotes with JSON's escapes.
fn words(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut it = line.char_indices().peekable();
    while let Some(&(i, c)) = it.peek() {
        if c.is_whitespace() {
            it.next();
            continue;
        }
        if c == '#' {
            break;
        }
        if c == '"' {
            // find the closing quote, skipping escapes, then read it as JSON
            let mut end = None;
            let mut esc = false;
            it.next();
            for (j, d) in it.by_ref() {
                if esc {
                    esc = false;
                } else if d == '\\' {
                    esc = true;
                } else if d == '"' {
                    end = Some(j);
                    break;
                }
            }
            let Some(j) = end else { return Err("a string is not closed".into()) };
            let doc = crate::data::Document::read_json(&line.as_bytes()[i..=j], &Default::default())
                .map_err(|e| format!("a string: {e}"))?;
            let s = doc.node(doc.root()).and_then(|n| n.as_str().map(str::to_string));
            out.push(s.ok_or("a string")?);
            continue;
        }
        let start = i;
        let mut end = line.len();
        while let Some(&(j, d)) = it.peek() {
            if d.is_whitespace() {
                end = j;
                break;
            }
            it.next();
        }
        out.push(line[start..end].to_string());
    }
    Ok(out)
}

fn number<T: std::str::FromStr>(w: Option<&String>, what: &str) -> Result<T, String> {
    let w = w.ok_or_else(|| format!("{what} is missing"))?;
    w.parse::<T>().map_err(|_| format!("{what} \"{w}\" is not a number"))
}

fn button(w: Option<&String>) -> Result<i32, String> {
    match w.map(String::as_str) {
        Some("left") => Ok(1),
        Some("middle") => Ok(2),
        Some("right") => Ok(3),
        Some(o) => Err(format!("no button \"{o}\" (left, middle or right)")),
        None => Err("the button is missing".into()),
    }
}

fn io_err(e: std::io::Error, p: &Path) -> ImagingError {
    ImagingError::new(crate::imaging::ErrorKind::Io, format!("{}: {e}", p.display()))
}

/// Writes a surface as PNG.
fn write_png(s: &crate::Surface, path: &Path) -> Result<(), ImagingError> {
    let r = Raster::from_bytes(s.width(), s.height(), PixelFormat::RGBA8, s.as_bytes())?;
    let o = crate::imaging::EncodeOptions::for_format(crate::imaging::Format::Png)?;
    let bytes = crate::imaging::encode(&r, &Default::default(), &o)?;
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| io_err(e, p))?;
    }
    std::fs::write(path, bytes).map_err(|e| io_err(e, path))
}

/// The texts of the open message dialogs' labels (for the report).
fn dialog_texts(a: &App) -> Vec<String> {
    let ui = a.ui();
    let mut out = Vec::new();
    for d in ui.dialogs() {
        let mut t = vec![ui.text(d).unwrap_or("").to_string()];
        if let Some(body) = ui.dialog_body(d) {
            for &c in ui.children(body).unwrap_or(&[]) {
                if ui.kind(c) == Some(crate::ui::WidgetKind::Label) {
                    if let Some(s) = ui.text(c) {
                        t.push(s.to_string());
                    }
                }
            }
        }
        out.push(t.join(" | "));
    }
    out
}

/// Runs an app script with no window: each line is done in turn, a frame after each, and at the end the settings
/// are written into the settings folder. Errors name the line (from 1). A script's first line is
/// [`SCRIPT_HEADER`]; then one action a line (`#` starts a comment, strings are in double quotes with JSON's
/// escapes):
///
/// ```text
/// brightkiln editor script 1
/// # a comment
/// size 1280 800 1            # the window: physical width, height, scale
/// open "photo.png"           # files to open (relative to the script's folder)
/// command file.new           # a command by name (the menus' and shortcuts')
/// set dialog.width "640"     # a field's text, a check box (true, false), a slider (a number) or a colour
///                            # picker ("#rrggbb", or with alpha; dialog.picker in a colour dialog)
/// answer 1                   # the top dialog closed with this result (1: OK, Create, Save)
/// answer file "out.bkimage"  # the open file dialog answered with this file (in the output folder)
/// key primary+z              # a chord pressed and let go ("key down space" and "key up space" hold one)
/// type "Hello"               # text typed to the focused field
/// click layers.new           # the middle of a named widget (App::widget_named); "double" clicks twice
/// click canvas 120 80        # a canvas point of the active document
/// press left canvas 10 10    # a button held (left, middle, right) at a target ...
/// move canvas 60 40          # ... the pointer moved ...
/// release left canvas 60 40  # ... and let go; targets are a widget (and an offset), "canvas X Y" or "at X Y"
/// wheel 0 -3 canvas 50 50    # the wheel turned by lines over a target
/// show history               # a panel's tab chosen (panel.history)
/// frames 5                   # frames, a sixtieth of a second each
/// wait                       # frames until the views and previews have finished
/// screenshot "step1.png"     # the window drawn (views finished first), into the output folder
/// quit                       # Quit (questions still need answers)
/// ```
///
/// ```
/// use brightkiln::editor::{run_script, ScriptOptions};
/// let out = std::env::temp_dir().join(format!("bk_app_script_doc_{}", std::process::id()));
/// let text = "brightkiln editor script 1\n\
///             size 640 400\n\
///             command file.new\n\
///             set dialog.width \"64\"\n\
///             set dialog.height \"48\"\n\
///             answer 1\n\
///             command layer.new\n\
///             screenshot \"new.png\"\n";
/// let r = run_script(text, &ScriptOptions { out: out.clone(), ..Default::default() }).unwrap();
/// assert_eq!(r.lines, 7);
/// assert!(out.join("new.png").is_file() && out.join("settings/settings.txt").is_file());
/// # std::fs::remove_dir_all(&out).unwrap();
/// ```
pub fn run_script(text: &str, o: &ScriptOptions) -> Result<ScriptReport, ImagingError> {
    std::fs::create_dir_all(&o.out).map_err(|e| io_err(e, &o.out))?;
    let mut ao = o.app.clone();
    if ao.settings.is_none() {
        ao.settings = Some(o.out.join("settings"));
    }
    // (a script draws the same wherever it runs)
    ao.utc_offset = ao.utc_offset.or(Some(0));
    let mut app = App::new(ao)?;
    let mut report = ScriptReport::default();
    let mut clock = 0.0f64;
    let mut header = false;
    let mut shown_messages: Vec<String> = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = |e: String| ImagingError::invalid(format!("line {}: {e}", n + 1));
        if !header {
            if line != SCRIPT_HEADER {
                return Err(at(format!("an app script starts with \"{SCRIPT_HEADER}\"")));
            }
            header = true;
            continue;
        }
        let w = words(line).map_err(at)?;
        if w.is_empty() {
            continue;
        }
        report.lines += 1;
        step(&mut app, &w, o, &mut report, &mut clock).map_err(at)?;
        clock += 1.0 / 60.0;
        app.frame(clock);
        report.notes.extend(app.take_notes());
        for m in dialog_texts(&app) {
            if !shown_messages.contains(&m) {
                shown_messages.push(m.clone());
                report.notes.push(m);
            }
        }
    }
    if !header {
        return Err(ImagingError::invalid(format!("an app script starts with \"{SCRIPT_HEADER}\"")));
    }
    report.quit = app.is_done();
    if !report.quit {
        app.save_settings()?;
    }
    report.notes.extend(app.take_notes());
    Ok(report)
}

/// A target's point in the window's physical pixels.
fn target(app: &mut App, w: &[String]) -> Result<((i32, i32), usize), String> {
    let first = w.first().ok_or("the target is missing")?;
    match first.as_str() {
        "canvas" => {
            let x: f64 = number(w.get(1), "x")?;
            let y: f64 = number(w.get(2), "y")?;
            let id = app.active().ok_or("no document is open")?;
            let p = app.canvas_to_window(id, x, y).ok_or("the canvas does not show")?;
            Ok((p, 3))
        }
        "at" => Ok(((number(w.get(1), "x")?, number(w.get(2), "y")?), 3)),
        name => {
            let id = app.widget_named(name).ok_or_else(|| format!("no widget named \"{name}\""))?;
            app.frame_layout();
            let r = app.ui().rect(id).ok_or_else(|| format!("\"{name}\" is not shown"))?;
            let s = app.ui().scale();
            let dx: Option<f32> = w.get(1).and_then(|v| v.parse().ok());
            let dy: Option<f32> = w.get(2).and_then(|v| v.parse().ok());
            match (dx, dy) {
                (Some(dx), Some(dy)) => Ok(((r.x + (dx * s).round() as i32, r.y + (dy * s).round() as i32), 3)),
                _ => Ok(((r.x + r.w / 2, r.y + r.h / 2), 1)),
            }
        }
    }
}

/// A chord's key and modifiers on the app's platform.
fn chord(app: &App, w: Option<&String>) -> Result<(i32, Mods), String> {
    let c = Chord::parse(w.ok_or("the key is missing")?).map_err(|e| e.to_string())?;
    Ok(c.resolve(app.ui().platform()))
}

fn widget(app: &App, w: Option<&String>) -> Result<WidgetId, String> {
    let name = w.ok_or("the widget is missing")?;
    app.widget_named(name).ok_or_else(|| format!("no widget named \"{name}\""))
}

fn step(
    app: &mut App,
    w: &[String],
    o: &ScriptOptions,
    report: &mut ScriptReport,
    clock: &mut f64,
) -> Result<(), String> {
    let err = |e: ImagingError| e.message;
    let mut frames = |app: &mut App, n: u32| {
        for _ in 0..n {
            *clock += 1.0 / 60.0;
            app.frame(*clock);
        }
    };
    match w[0].as_str() {
        "size" => {
            let (pw, ph): (u32, u32) = (number(w.get(1), "the width")?, number(w.get(2), "the height")?);
            let s: f32 = match w.get(3) {
                Some(v) => v.parse().map_err(|_| format!("the scale \"{v}\" is not a number"))?,
                None => app.ui().scale(),
            };
            if !(1..=16384).contains(&pw) || !(1..=16384).contains(&ph) {
                return Err("the window is 1 to 16384 pixels each way".into());
            }
            app.resize(pw, ph, s).map_err(err)?;
        }
        "open" => {
            let paths: Vec<PathBuf> = w[1..].iter().map(|p| o.base.join(p)).collect();
            if paths.is_empty() {
                return Err("no file to open".into());
            }
            app.open_files(&paths);
        }
        "command" => {
            let name = w.get(1).ok_or("the command is missing")?;
            if !app.run_command(name).map_err(err)? {
                return Err(format!("no command \"{name}\""));
            }
        }
        "key" => {
            let (which, rest) = match w.get(1).map(String::as_str) {
                Some("down") => (Some(true), 2),
                Some("up") => (Some(false), 2),
                _ => (None, 1),
            };
            let (k, mods) = chord(app, w.get(rest))?;
            match which {
                Some(d) => {
                    app.key(k, d, false, mods);
                }
                None => {
                    app.key(k, true, false, mods);
                    app.key(k, false, false, mods);
                }
            }
        }
        "type" => {
            let t = w.get(1).ok_or("the text is missing")?;
            app.type_text(t);
        }
        "click" | "double" => {
            let ((x, y), _) = target(app, &w[1..])?;
            app.pointer_moved(x, y);
            let n = if w[0] == "double" { 2 } else { 1 };
            for _ in 0..n {
                app.pointer_button(1, true, x, y);
                app.pointer_button(1, false, x, y);
            }
        }
        "press" | "release" => {
            let b = button(w.get(1))?;
            let ((x, y), _) = target(app, &w[2..])?;
            app.pointer_moved(x, y);
            app.pointer_button(b, w[0] == "press", x, y);
        }
        "move" => {
            let ((x, y), _) = target(app, &w[1..])?;
            app.pointer_moved(x, y);
        }
        "wheel" => {
            let (dx, dy): (f32, f32) = (number(w.get(1), "dx")?, number(w.get(2), "dy")?);
            let ((x, y), _) = target(app, &w[3..])?;
            app.pointer_moved(x, y);
            app.pointer_wheel(dx, dy, true, x, y);
        }
        "set" => {
            let id = widget(app, w.get(1))?;
            let v = w.get(2).ok_or("the value is missing")?;
            let ui = app.ui_mut();
            match ui.kind(id) {
                Some(crate::ui::WidgetKind::Checkbox) => {
                    let on = match v.as_str() {
                        "true" => true,
                        "false" => false,
                        _ => return Err(format!("a check box is true or false, not \"{v}\"")),
                    };
                    ui.set_checked(id, on).map_err(|e| e.to_string())?;
                }
                Some(crate::ui::WidgetKind::Slider) => {
                    let x: f32 = v.parse().map_err(|_| format!("\"{v}\" is not a number"))?;
                    ui.set_value(id, x).map_err(|e| e.to_string())?;
                }
                Some(crate::ui::WidgetKind::ColorPicker) => {
                    let bits = ui.color_picker_depth(id).unwrap_or(8);
                    let c = crate::ui::parse_color_text(v, bits).map_err(|e| e.to_string())?;
                    ui.set_color_picker_value(id, c).map_err(|e| e.to_string())?;
                }
                _ => ui.set_text(id, v).map_err(|e| e.to_string())?,
            }
        }
        "answer" => match w.get(1).map(String::as_str) {
            Some("file") => {
                let p = w.get(2).ok_or("the file is missing")?;
                if !app.answer_file_dialog(&o.out.join(p)).map_err(err)? {
                    return Err("no file dialog is open".into());
                }
            }
            Some(r) => {
                let r: u32 = r.parse().map_err(|_| format!("the answer \"{r}\" is not a number"))?;
                let d = *app.ui().dialogs().last().ok_or("no dialog is open")?;
                app.ui_mut().close_dialog(d, r).map_err(|e| e.to_string())?;
            }
            None => return Err("the answer is missing".into()),
        },
        "show" => {
            let name = w.get(1).ok_or("the panel is missing")?;
            let id = app.widget_named(&format!("panel.{name}")).ok_or_else(|| format!("no panel \"{name}\""))?;
            app.ui_mut().select_tab(id).map_err(|e| e.to_string())?;
            app.frame_layout();
        }
        "frames" => {
            let n: u32 = number(w.get(1), "the count")?;
            frames(app, n.min(o.max_frames));
        }
        "wait" => {
            let mut n = 0;
            while app.busy() && n < o.max_frames {
                frames(app, 1);
                std::thread::sleep(std::time::Duration::from_millis(1));
                n += 1;
            }
            if app.busy() {
                return Err("still busy after the most frames".into());
            }
        }
        "screenshot" => {
            let p = w.get(1).ok_or("the file name is missing")?;
            let path = o.out.join(p);
            let s = app.screenshot();
            write_png(&s, &path).map_err(err)?;
            report.screenshots.push(path);
        }
        "quit" => {
            app.quit();
            frames(app, 1);
        }
        other => return Err(format!("no script word \"{other}\"")),
    }
    Ok(())
}
