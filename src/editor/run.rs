//! The app in a window (0.34, the `window` feature): [`run`].

use super::{App, AppOptions};
use crate::display::{Display, RunEvent, BK_EV_RESIZED};
use crate::imaging::{ErrorKind, ImagingError};
use crate::window_size::{WindowOptions, BK_SURFACE_FOLLOW};
use std::path::PathBuf;

/// How often the window's monitor is looked at (its profile a tenth as often).
const PROFILE_EVERY: std::time::Duration = std::time::Duration::from_millis(300);

/// Opens the editor in a window and runs it until it quits (the window's close button is Quit; unsaved documents
/// are asked about first), then writes its settings. The window opens at the size the settings remember (logical
/// pixels; `o.width` and `o.height` are not used), drawn by the software renderer at the screen's pixels;
/// `open` are opened as documents at start (a file that fails gives an error dialog). Must be called on the main
/// thread. Fails when the window cannot be opened.
///
/// ```no_run
/// use brightkiln::editor::{run, AppOptions};
/// let settings = dirs_next_or_your_own_folder();
/// # fn dirs_next_or_your_own_folder() -> std::path::PathBuf { std::path::PathBuf::from("editor-settings") }
/// run(AppOptions { settings: Some(settings), ..Default::default() }, &[]).unwrap();
/// ```
pub fn run(o: AppOptions, open: &[PathBuf]) -> Result<(), ImagingError> {
    let mut app = App::new(o)?;
    let [w, h] = app.window_size();
    let wo = WindowOptions { surface: BK_SURFACE_FOLLOW, min_width: 480, min_height: 320, ..WindowOptions::new(w, h) };
    let win = |e: crate::WindowError| ImagingError::new(ErrorKind::Io, format!("the window: {e}"));
    let mut d = Display::open_with(&wo, "brightkiln image editor").map_err(win)?;
    // The profile the window's pixels are shown in, asked again when the window goes to another monitor and every few
    // seconds (the user may pick another). One that cannot be used is noted once, and the pixels go as sRGB.
    let mut told = String::new();
    let mut profile = |d: &Display, app: &mut App| match d.pixel_profile() {
        Ok(p) => app.set_monitor_profile(p),
        Err(e) => {
            app.set_monitor_profile(None);
            if e.message != told {
                app.note(format!("{e}; sRGB is shown"));
                told = e.message;
            }
        }
    };
    profile(&d, &mut app);
    let (mut on, mut looked, mut looks) = (d.current_monitor(), std::time::Instant::now(), 0u32);
    // files dragged out of a file dialog (on Windows this returns when the drag is over)
    let drag = |d: &mut Display, app: &mut App| {
        let files = app.take_drag();
        if !files.is_empty() {
            if let Err(e) = d.drag_files(&files) {
                // (a button let go in the meantime is no drag, and nothing to tell of)
                if e.kind != crate::ErrorKind::Invalid {
                    app.note(format!("dragging files out: {e}"));
                }
            }
        }
    };
    let fit = |d: &mut Display, app: &mut App| {
        let (sw, sh) = (d.surface().width(), d.surface().height());
        let _ = app.resize(sw, sh, d.scale_factor() as f32);
    };
    fit(&mut d, &mut app);
    if !open.is_empty() {
        app.open_files(open);
    }
    let start = std::time::Instant::now();
    let mut title = String::new();
    let mut shape = None;
    d.run(60, |d, ev| {
        match ev {
            RunEvent::Input(e) => {
                if e.kind == BK_EV_RESIZED {
                    fit(d, &mut app);
                } else {
                    app.handle_event(&e);
                }
                drag(d, &mut app);
            }
            RunEvent::Frame => {
                if looked.elapsed() >= PROFILE_EVERY {
                    looks += 1;
                    looked = std::time::Instant::now();
                    let now = d.current_monitor();
                    if now != on || looks.is_multiple_of(10) {
                        profile(d, &mut app);
                        on = now;
                    }
                }
                app.frame(start.elapsed().as_secs_f64());
                drag(d, &mut app);
                let t = match app.active().and_then(|id| app.title(id)) {
                    Some(t) => format!("{t} - brightkiln image editor"),
                    None => "brightkiln image editor".to_string(),
                };
                if t != title {
                    d.set_title(&t);
                    title = t;
                }
                let c = app.cursor();
                if Some(c) != shape {
                    d.set_cursor(c);
                    shape = Some(c);
                }
                app.draw_frame(d.surface());
            }
        }
        !app.is_done()
    })
    .map_err(win)?;
    if !app.is_done() {
        app.save_settings()?;
    }
    Ok(())
}
