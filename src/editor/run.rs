//! The app in a window (0.34, the `window` feature): [`run`].

use super::{App, AppOptions};
use crate::display::{Display, RunEvent, BK_EV_RESIZED};
use crate::imaging::{ErrorKind, ImagingError};
use crate::window_size::{WindowOptions, BK_SURFACE_FOLLOW};
use std::path::PathBuf;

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
            }
            RunEvent::Frame => {
                app.frame(start.elapsed().as_secs_f64());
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
