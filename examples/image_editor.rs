//! image_editor: brightkiln's image editor app, in a window or driven by its demo script (0.34).
//!
//! ```text
//! cargo run --release --example image_editor -- [--settings FOLDER] [FILE ...]     # a window
//! cargo run --release --example image_editor -- --script OUT_FOLDER [--threads N]  # no window
//! ```
//!
//! In a window, the app opens the files given (images, `.bkimage`, OpenRaster, PSD) and keeps its settings (the
//! layout, recent files, the window's size, the tools' choices, the file dialogs' state) in `--settings` (none:
//! nothing is kept). With `--script`, it runs `examples/image_editor.txt` with no window, as a user would: a new
//! picture, a sky gradient, a sun selected, filled and blurred (its preview shown), hills painted and grouped, a
//! hue/saturation adjustment layer, a flip undone, the info panel under the pointer; six screenshots, the
//! document saved as `landscape.bkimage` and exported as `landscape.png`, and the settings folder, all in
//! OUT_FOLDER. `examples/image_editor.c` and `python/image_editor.py` do the same from C and Python, writing the
//! same files.

use brightkiln::editor::{run_script, ScriptOptions, ScriptReport};
use brightkiln::imaging::ImagingError;
use brightkiln::ui::Platform;
use std::path::{Path, PathBuf};

/// The demo script.
pub const SCRIPT: &str = include_str!("image_editor.txt");

/// Runs the demo script into `out` on `threads` threads (0: one per core).
pub fn scripted(out: &Path, threads: usize) -> Result<ScriptReport, ImagingError> {
    let mut o = ScriptOptions { out: out.to_path_buf(), ..Default::default() };
    o.app.platform = Platform::Other;
    o.app.threads = threads;
    o.app.system_places = Some(Vec::new());
    run_script(SCRIPT, &o)
}

const USAGE: &str =
    "usage: image_editor [--settings FOLDER] [FILE ...]\n       image_editor --script OUT_FOLDER [--threads N]";

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut script, mut settings, mut threads, mut files) = (None, None, 0usize, Vec::new());
    while let Some(a) = args.next() {
        match a.as_str() {
            "--script" => script = args.next().map(PathBuf::from),
            "--settings" => settings = args.next().map(PathBuf::from),
            "--threads" => threads = args.next().and_then(|t| t.parse().ok()).unwrap_or(0),
            s if s.starts_with('-') => {
                eprintln!("{USAGE}");
                std::process::exit(2);
            }
            _ => files.push(PathBuf::from(a)),
        }
    }
    match script {
        Some(out) => match scripted(&out, threads) {
            Ok(r) => {
                println!("image_editor: {} lines, {} screenshots, quit {}", r.lines, r.screenshots.len(), r.quit);
            }
            Err(e) => {
                eprintln!("image_editor: {e}");
                std::process::exit(1);
            }
        },
        None => windowed(settings, threads, &files),
    }
}

#[cfg(feature = "window")]
fn windowed(settings: Option<PathBuf>, threads: usize, files: &[PathBuf]) {
    let o = brightkiln::editor::AppOptions { settings, threads, ..Default::default() };
    if let Err(e) = brightkiln::editor::run(o, files) {
        eprintln!("image_editor: {e}");
        std::process::exit(1);
    }
}

#[cfg(not(feature = "window"))]
fn windowed(_settings: Option<PathBuf>, _threads: usize, _files: &[PathBuf]) {
    eprintln!("image_editor: this build has no window support (the `window` feature); try --script OUT_FOLDER");
    std::process::exit(1);
}
