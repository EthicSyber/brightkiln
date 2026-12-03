//! The app's settings folder: four text files read when the app starts and written when it quits (0.34 5a2).
//!
//! - `layout.txt`: the main dock's arrangement, in the dock's own form ([`Ui::dock_layout_text`](crate::ui::Ui)).
//! - `settings.txt`: one line of JSON, [`AppSettings::to_text`].
//! - `browser.txt`: the file dialogs' [`BrowserState`] as its text.
//! - `places.txt`: the file dialogs' [`UserPlaces`] (bookmarks, recent folders) as its text.
//!
//! A file that is missing or cannot be read gives the defaults and a warning; nothing is written without a folder.

use crate::data::DataError;
use crate::imaging::batch::text::doc::{read_obj, write_obj};
use crate::imaging::batch::text::io::{text_names, Obj};
use crate::imaging::browse::{BrowserState, UserPlaces};
use crate::imaging::doc::RulerUnits;
use crate::imaging::ImagingError;
use std::path::{Path, PathBuf};

/// The most recent files kept.
pub(crate) const MAX_RECENT: usize = 10;

/// The file names in the settings folder.
pub(super) const LAYOUT: &str = "layout.txt";
pub(super) const SETTINGS: &str = "settings.txt";
pub(super) const BROWSER: &str = "browser.txt";
pub(super) const PLACES: &str = "places.txt";

/// A new document's background ([`AppSettings::new_background`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NewBackground {
    /// A white background layer (the default).
    #[default]
    White,
    /// A transparent background layer.
    Transparent,
}

text_names!(NewBackground, "a background", {
    NewBackground::White => "white",
    NewBackground::Transparent => "transparent",
});
text_names!(RulerUnits, "ruler units", {
    RulerUnits::Pixels => "pixels",
    RulerUnits::Inches => "inches",
    RulerUnits::Centimeters => "centimeters",
    RulerUnits::Millimeters => "millimeters",
});

/// What the app keeps between runs besides its layout and the file dialogs' state: `settings.txt`.
///
/// ```
/// use brightkiln::editor::AppSettings;
/// use brightkiln::imaging::doc::RulerUnits;
///
/// let s = AppSettings::from_text(r#"{"recent": ["/pictures/a.png"], "ruler_units": "millimeters"}"#).unwrap();
/// assert_eq!((s.recent.len(), s.ruler_units, s.window), (1, RulerUnits::Millimeters, [1280, 800]));
/// assert_eq!(AppSettings::from_text(&s.to_text().unwrap()).unwrap(), s);
/// assert_eq!(AppSettings::default().to_text().unwrap(), "{}");
/// assert!(AppSettings::from_text(r#"{"window": [0, 10]}"#).is_err());
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct AppSettings {
    /// Recent files, newest first (at most 10; more are cut when read).
    pub recent: Vec<PathBuf>,
    /// The window's size in logical pixels (default 1280 x 800; 200 to 32768 a side).
    pub window: [u32; 2],
    /// An ICC profile file for the monitor: every view shows its document through it (default none: sRGB).
    pub display_profile: Option<PathBuf>,
    /// Whether the rulers show (default true).
    pub rulers: bool,
    /// The rulers' units (default pixels).
    pub ruler_units: RulerUnits,
    /// The last new document's size (default 1920 x 1080; 1 to 65535 a side).
    pub new_size: [u32; 2],
    /// Its bits per channel: 8 (the default) or 16.
    pub new_bits: u32,
    /// Its resolution in pixels per inch (default 72; 1 to 65535).
    pub new_ppi: u32,
    /// Its background (default white).
    pub new_background: NewBackground,
    /// The tools' options and presets, as [`ToolSettings::to_text`](crate::imaging::doc::tools::ToolSettings)
    /// writes them (default empty: the tools' defaults, with snapping on).
    pub tools: String,
    /// The tool chosen, by name (default `"brush"`).
    pub tool: String,
    /// The foreground colour (straight RGBA, 0 to 1; default black).
    pub foreground: [f32; 4],
    /// The background colour (default white).
    pub background: [f32; 4],
}

impl Default for AppSettings {
    fn default() -> AppSettings {
        AppSettings {
            recent: Vec::new(),
            window: [1280, 800],
            display_profile: None,
            rulers: true,
            ruler_units: RulerUnits::Pixels,
            new_size: [1920, 1080],
            new_bits: 8,
            new_ppi: 72,
            new_background: NewBackground::White,
            tools: String::new(),
            tool: "brush".into(),
            foreground: [0.0, 0.0, 0.0, 1.0],
            background: [1.0, 1.0, 1.0, 1.0],
        }
    }
}

fn fields(o: &mut Obj<'_, '_, '_>, v: &mut AppSettings) {
    let d = AppSettings::default();
    o.opt("recent", &mut v.recent, &d.recent);
    o.opt("window", &mut v.window, &d.window);
    o.some("display_profile", &mut v.display_profile);
    o.opt("rulers", &mut v.rulers, &d.rulers);
    o.opt("ruler_units", &mut v.ruler_units, &d.ruler_units);
    o.opt("new_size", &mut v.new_size, &d.new_size);
    o.opt("new_bits", &mut v.new_bits, &d.new_bits);
    o.opt("new_ppi", &mut v.new_ppi, &d.new_ppi);
    o.opt("new_background", &mut v.new_background, &d.new_background);
    o.opt("tools", &mut v.tools, &d.tools);
    o.opt("tool", &mut v.tool, &d.tool);
    o.opt("foreground", &mut v.foreground, &d.foreground);
    o.opt("background", &mut v.background, &d.background);
    o.check("window", v.window.iter().all(|s| (200..=32768).contains(s)), "a window is 200 to 32768 pixels a side");
    o.check("new_size", v.new_size.iter().all(|s| (1..=65535).contains(s)), "a size is 1 to 65535 pixels a side");
    o.check("new_bits", v.new_bits == 8 || v.new_bits == 16, "bits per channel are 8 or 16");
    o.check("new_ppi", (1..=65535).contains(&v.new_ppi), "a resolution is 1 to 65535 pixels per inch");
    let colour = |c: &[f32; 4]| c.iter().all(|x| x.is_finite() && (0.0..=1.0).contains(x));
    o.check("foreground", colour(&v.foreground), "colour channels are 0 to 1");
    o.check("background", colour(&v.background), "colour channels are 0 to 1");
}

impl AppSettings {
    /// Reads the settings from JSON text: `recent` (paths, newest first), `window` (`[w, h]`), `display_profile`
    /// (an ICC file's path), `rulers`, `ruler_units` (`"pixels"`, `"inches"`, `"centimeters"` or `"millimeters"`),
    /// `new_size`, `new_bits`, `new_ppi`, `new_background` (`"white"` or `"transparent"`), `tools` (the tools' text),
    /// `tool`, `foreground` and `background` (`[r, g, b, a]`); keys left out take their defaults.
    pub fn from_text(text: &str) -> Result<AppSettings, DataError> {
        let mut s = read_obj(text, AppSettings::default(), fields)?;
        s.recent.truncate(MAX_RECENT);
        Ok(s)
    }

    /// The settings as one line of JSON (values equal to their defaults left out). A path that is not UTF-8 cannot
    /// be written (an error).
    pub fn to_text(&self) -> Result<String, DataError> {
        write_obj(self, fields)
    }
}

/// What the settings folder held: each part `None` when its file was missing or bad (a warning says which).
#[derive(Default)]
pub(super) struct Loaded {
    pub settings: AppSettings,
    pub layout: Option<String>,
    pub browser: Option<BrowserState>,
    pub places: Option<UserPlaces>,
    pub warnings: Vec<String>,
}

fn read_text(dir: &Path, name: &str, warnings: &mut Vec<String>) -> Option<String> {
    let path = dir.join(name);
    match std::fs::read(&path) {
        Ok(b) => match String::from_utf8(b) {
            Ok(s) => Some(s),
            Err(_) => {
                warnings.push(format!("{}: not UTF-8 text; the defaults are used", path.display()));
                None
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            warnings.push(format!("{}: missing; the defaults are used", path.display()));
            None
        }
        Err(e) => {
            warnings.push(format!("{}: {e}; the defaults are used", path.display()));
            None
        }
    }
}

/// Reads the four files of a settings folder.
pub(super) fn load(dir: &Path) -> Loaded {
    let mut l = Loaded::default();
    let w = &mut l.warnings;
    if let Some(t) = read_text(dir, SETTINGS, w) {
        match AppSettings::from_text(&t) {
            Ok(s) => l.settings = s,
            Err(e) => w.push(format!("{}: {e}; the defaults are used", dir.join(SETTINGS).display())),
        }
    }
    l.layout = read_text(dir, LAYOUT, w);
    if let Some(t) = read_text(dir, BROWSER, w) {
        match BrowserState::from_text(&t) {
            Ok(s) => l.browser = Some(s),
            Err(e) => w.push(format!("{}: {e}; the defaults are used", dir.join(BROWSER).display())),
        }
    }
    if let Some(t) = read_text(dir, PLACES, w) {
        match UserPlaces::from_text(&t) {
            Ok(s) => l.places = Some(s),
            Err(e) => w.push(format!("{}: {e}; the defaults are used", dir.join(PLACES).display())),
        }
    }
    l
}

/// Writes one file of the folder (made if missing) beside its name, then renames it onto it.
pub(super) fn write(dir: &Path, name: &str, text: &str) -> Result<(), ImagingError> {
    let io =
        |e: std::io::Error, p: &Path| ImagingError::new(crate::imaging::ErrorKind::Io, format!("{}: {e}", p.display()));
    std::fs::create_dir_all(dir).map_err(|e| io(e, dir))?;
    let path = dir.join(name);
    let tmp = dir.join(format!(".{name}.tmp"));
    let mut t = text.to_string();
    if !t.ends_with('\n') {
        t.push('\n');
    }
    std::fs::write(&tmp, t).map_err(|e| io(e, &tmp))?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io(e, &path)
    })
}
