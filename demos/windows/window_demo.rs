//! Window demo: everything a window can do, from one panel that reflows as the window changes.
//!
//!     cargo run --release --example window_demo                          # software window, callback loop
//!     cargo run --release --example window_demo -- --poll                # game-style polling loop instead
//!     cargo run --release --features gpu --example window_demo -- --gpu  # GPU window (either loop)
//!     cargo run --release --example window_demo -- --second              # open the second window from the start
//!     cargo run --release --example window_demo -- --tour                # a run through every mode, window and cursor
//!
//! Keys: F11 toggles borderless fullscreen; Shift+F11 exclusive fullscreen at the video mode picked in the list; M
//! toggles maximized; W goes back to windowed, and so does Esc (Esc in a window that is already windowed quits); F
//! toggles whether the surface follows the window's size; V cycles the vsync modes the GPU window offers; N opens or
//! closes a second window, which shows its own id, size and events; C cycles a forced cursor shape (after the last one,
//! "auto" gives the cursor back to the UI). Tab moves the keyboard focus to the video-mode list, where the arrows move
//! and Enter or a click picks a mode. Drag files from your file manager onto either window: the drop area lists the
//! last 8 hover, drop and cancel events with their window, index and full path. On a pad: Start toggles borderless,
//! the right face button goes back, the top one opens the second window and the left one cycles the cursor.
//! `--frames N` quits after N frames, `--log-stalls` prints any long pause between frames, and `--tour-frames N` sets
//! how many frames each step of `--tour` lasts (60 by default; a step that changes the window mode or following also
//! waits until the window reports the change and has stopped resizing for 1 s, going on after 5 s); `--no-exclusive`
//! leaves exclusive fullscreen out of the tour. `--out FOLDER` opens no window: a made-up one does what the demo asks
//! while window_demo.txt plays, a script of keys, clicks, drops and resizes, and pictures and a log are written.
//!
//! How it is built (see the tutorial's "Opening a window" chapter):
//!
//! - The window's surface follows its size (`SurfaceMode::Follow`) in screen pixels, so it is sharp on a high-DPI screen:
//!   `fit_window` gives the UI the surface's size as its viewport and the window's scale factor as its scale, after
//!   opening and on every `BK_EV_RESIZED`. With following off (F) the surface keeps its size and is scaled to the window,
//!   so the UI keeps its viewport.
//! - The `Panel` never touches the window. Each frame the `App` hands it a `WindowInfo` (mode, sizes, scale, follow,
//!   vsync, monitors, video modes) and applies the `Request`s it queued. So a script can drive it with made-up events and
//!   check its requests without a window.
//! - The video modes are a list view (`add_list` with a `RowSource`); the picked one starts as the monitor's own size at
//!   its highest refresh rate, so exclusive fullscreen does not change the screen's resolution unless you pick another.
//! - The cursor grid has one cell per cursor shape, each with `set_widget_cursor`, so hovering a cell shows its shape; the
//!   window's cursor is `Panel::cursor` every frame: the UI's (`Ui::cursor`), unless C forced one.
//! - Keys go to the UI first (`handle_event`), then to the actions; Shift+F11 is a chord (`key shift+f11`), so it does
//!   not also fire plain F11.
//! - The second window is another `Display` (or a `GpuDisplay` sharing the main one's GPU context) drawn with plain
//!   drawing calls. In the callback loop it joins the running loop through `set_on_frame`; when polling, the `App` reads
//!   its events and flips it after the main window.
//! - The monitor and video-mode lists are slow to ask for on some systems, so the `App` reads them only at the start,
//!   after it changed the window, and when the window's monitor changes, never once per frame or per resize.

#[path = "../common/demo_common.rs"]
mod demo_common;

use brightkiln::actions::Actions;
use brightkiln::gamepad::Gamepads;
#[cfg(feature = "gpu")]
use brightkiln::gpu::GpuDisplay;
use brightkiln::keys::BK_K_ESCAPE;
use brightkiln::ui::{Edges, RowSource, Size, StateColors, Ui, UiEventKind, ViewRow, WidgetId};
use brightkiln::*;
use demo_common::{
    beside, cut, draw_ui, drop_path, event, finish, half_up, key_code, key_name, on_win, play, quoted, rect, rgb, run,
    with_text, Demo, Golden, Lines, Options, Result, Stats, Target, Win,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

const W: u32 = 980;
const H: u32 = 700;
/// Everything still fits at scale 1.
const MIN_SIZE: (u32, u32) = (820, 660);
const SECOND: (u32, u32) = (420, 300);
const DROPS_KEPT: usize = 8;
const EVENTS_KEPT: usize = 8;
const TOUR_FRAMES: u64 = 60;
// A tour step that changes the window waits in seconds of real time, not frames (a window being animated can run at
// thousands of frames a second): until the window reports the change, the library says no mode change is under way
// (`mode_changing`: a change asked for during another is held until the window settles) and the window has not resized for
// TOUR_SETTLE s. It goes on with a note after TOUR_WAIT s.
const TOUR_SETTLE: f64 = 1.0;
const TOUR_WAIT: f64 = 5.0;

const DEFAULTS: &str = "\
button borderless = key f11, pad start
button exclusive = key shift+f11
button maximize = key m
button windowed = key w
button back = key escape, pad east
button follow = key f
button vsync = key v
button second = key n, pad north
button cursor = key c, pad west
";

const CURSORS: [(CursorShape, &str); 13] = [
    (CursorShape::Arrow, "arrow"),
    (CursorShape::Text, "text"),
    (CursorShape::Hand, "hand"),
    (CursorShape::Crosshair, "crosshair"),
    (CursorShape::Wait, "wait"),
    (CursorShape::ResizeEw, "resize_ew"),
    (CursorShape::ResizeNs, "resize_ns"),
    (CursorShape::ResizeNwse, "resize_nwse"),
    (CursorShape::ResizeNesw, "resize_nesw"),
    (CursorShape::Move, "move"),
    (CursorShape::NotAllowed, "not_allowed"),
    (CursorShape::Grab, "grab"),
    (CursorShape::Grabbing, "grabbing"),
];
const STATUS: [&str; 11] =
    ["Mode", "Window", "Surface", "Scale", "Follow", "Vsync", "Monitors", "Monitor", "Screen", "Second", "Cursor"];

const TITLE: Color = rgb(255, 200, 80);
const CELL: StateColors = colours(rgb(40, 46, 66), rgb(86, 96, 130), rgb(225, 230, 245));
const CELL_HOT: StateColors = colours(rgb(60, 70, 100), rgb(150, 170, 220), rgb(255, 255, 255));
const BOX: StateColors = colours(rgb(30, 34, 50), rgb(70, 80, 110), rgb(220, 225, 240));

const fn colours(background: Color, border: Color, text: Color) -> StateColors {
    StateColors { background, border, text }
}

fn mode_name(m: WindowMode) -> &'static str {
    match m {
        WindowMode::Windowed => "windowed",
        WindowMode::Borderless => "borderless",
        WindowMode::Maximized => "maximized",
        WindowMode::Exclusive => "exclusive",
    }
}

fn vsync_name(v: VsyncMode) -> &'static str {
    match v {
        VsyncMode::Fifo => "FIFO",
        VsyncMode::Mailbox => "MAILBOX",
        VsyncMode::Immediate => "IMMEDIATE",
    }
}

/// A number with as few decimals as it needs (a scale factor: 1, 1.25).
fn short(v: f64) -> String {
    format!("{v:.5}").trim_end_matches('0').trim_end_matches('.').to_string()
}

fn cursor_name(shape: CursorShape) -> &'static str {
    CURSORS.iter().find(|c| c.0 == shape).map_or("auto", |c| c.1)
}

/// What the `App` reads from a window for the panel.
#[derive(Clone)]
struct WindowInfo {
    mode: WindowMode,
    /// A mode change is still under way.
    changing: bool,
    /// In logical pixels.
    window_size: (i32, i32),
    /// In surface pixels.
    surface_size: (u32, u32),
    scale: f64,
    follow: bool,
    /// None for a software window.
    vsync: Option<VsyncMode>,
    vsync_modes: Vec<VsyncMode>,
    screens: Screens,
}

/// The monitors, the window's own and its video modes.
#[derive(Clone, Default)]
struct Screens {
    monitors: Vec<(String, MonitorInfo)>,
    monitor: Option<u32>,
    modes: Vec<VideoMode>,
}

impl Default for WindowInfo {
    fn default() -> WindowInfo {
        WindowInfo {
            mode: WindowMode::Windowed,
            changing: false,
            window_size: (W as i32, H as i32),
            surface_size: (W, H),
            scale: 1.0,
            follow: true,
            vsync: None,
            vsync_modes: Vec::new(),
            screens: Screens::default(),
        }
    }
}

/// What the panel asks of the window.
#[derive(Clone, Copy)]
enum Request {
    Mode(WindowMode),
    Exclusive(VideoMode),
    Follow(bool),
    Vsync(VsyncMode),
    Second(bool),
}

/// The index of the mode to pick first: the monitor's own size at the highest refresh rate (the list is sorted largest
/// first, then highest refresh), else the first one; None if there are none.
fn default_mode(modes: &[VideoMode], monitor: Option<&MonitorInfo>) -> Option<usize> {
    let own = monitor.and_then(|m| modes.iter().position(|v| (v.width, v.height) == (m.width, m.height)));
    own.or(if modes.is_empty() { None } else { Some(0) })
}

fn rate_text(millihertz: u32) -> String {
    if millihertz == 0 {
        "rate unknown".to_string()
    } else {
        format!("{:.2} Hz", f64::from(millihertz) / 1000.0)
    }
}

fn mode_text(m: &VideoMode) -> String {
    format!("{} x {}  {}  {}-bit", m.width, m.height, rate_text(m.refresh_millihertz), m.bit_depth)
}

/// The end of a long path (the file name matters most), for a label.
fn short_path(path: &str) -> String {
    let n = path.chars().count();
    if n <= 44 {
        path.to_string()
    } else {
        format!("...{}", path.chars().skip(n - 41).collect::<String>())
    }
}

/// The video-mode list's rows: the current monitor's modes, shared with the panel (the UI owns its row source).
struct Modes(Arc<Mutex<Vec<VideoMode>>>);

impl RowSource for Modes {
    fn count(&mut self, parent: Option<u64>) -> usize {
        if parent.is_some() {
            return 0;
        }
        self.0.lock().map_or(0, |m| m.len())
    }

    fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
        if let Some(m) = self.0.lock().ok().and_then(|m| m.get(index).copied()) {
            row.cell(&mode_text(&m));
        }
    }
}

/// A drop, hover or cancel, as the drop area lists it.
struct Drop {
    kind: &'static str,
    window: u32,
    index: i32,
    path: String,
}

impl Drop {
    fn text(&self) -> String {
        if self.kind == "cancel" {
            return format!("window {}: cancel", self.window);
        }
        format!("window {}: {} #{}  {}", self.window, self.kind, self.index, short_path(&self.path))
    }
}

/// The second window's page: its id, its size and its last events. Shared with the window's frame callback.
struct SecondPage {
    id: u32,
    events: Vec<String>,
    cursor: CursorShape,
    font: Font,
}

impl SecondPage {
    fn draw(&mut self, target: &mut Target, scale: f64) {
        let (w, h) = target.size();
        let k = scale.max(1.0);
        let px = |v: f64| (v * k) as i32;
        target.rect(rect(0, 0, w as i32, h as i32), rgb(18, 30, 40));
        target.rect_outline(rect(0, 0, w as i32, h as i32), px(2.0).max(1), rgb(80, 140, 170));
        let (x, mut y, size) = (px(14.0), px(12.0), px(16.0) as f32);
        let pale = rgb(220, 230, 240);
        let font = &mut self.font;
        target.text(font, &format!("second window, id {}", self.id), (x, y), px(22.0) as f32, TITLE);
        y += px(32.0);
        let logical = (half_up(f64::from(w) / scale), half_up(f64::from(h) / scale));
        target.text(font, &format!("window {} x {} (logical)", logical.0, logical.1), (x, y), size, pale);
        y += px(22.0);
        target.text(font, &format!("surface {w} x {h} px, scale {}", short(scale)), (x, y), size, pale);
        y += px(26.0);
        target.text(font, "events (Esc or the close button closes it):", (x, y), size, rgb(160, 200, 220));
        for line in &self.events {
            y += px(20.0);
            target.text(font, cut(line, 48), (x, y), px(14.0) as f32, pale);
        }
    }
}

/// The steps of the tour.
#[derive(Clone, Copy)]
enum Step {
    Mode(WindowMode),
    Exclusive,
    Follow(bool),
    Vsync(u32),
    Second(bool),
    Cursor(usize),
}

impl Step {
    fn name(self) -> String {
        match self {
            Step::Mode(m) => mode_name(m).to_string(),
            Step::Exclusive => "exclusive".to_string(),
            Step::Follow(on) => format!("follow {}", if on { "on" } else { "off" }),
            Step::Vsync(i) => format!("vsync {i}"),
            Step::Second(on) => format!("second window{}", if on { "" } else { " closed" }),
            Step::Cursor(i) => format!("cursor {i}"),
        }
    }

    /// Whether the window has done what the step asked.
    fn reached(self, info: &WindowInfo) -> bool {
        match self {
            Step::Mode(m) => info.mode == m,
            Step::Exclusive => info.mode == WindowMode::Exclusive,
            Step::Follow(on) => info.follow == on,
            _ => true,
        }
    }
}

/// The scripted run, one step every `frames` frames.
struct Tour {
    steps: Vec<Step>,
    frames: u64,
    at: usize,
    next: u64,
    /// The step waited for and since when.
    waiting: Option<(Step, f64)>,
}

impl Tour {
    fn new(frames: u64, exclusive: bool) -> Tour {
        let mut steps = vec![Step::Mode(WindowMode::Borderless), Step::Mode(WindowMode::Maximized)];
        if exclusive {
            steps.push(Step::Exclusive);
        }
        steps.extend([Step::Mode(WindowMode::Windowed), Step::Follow(false), Step::Follow(true)]);
        steps.extend((1..=3).map(Step::Vsync));
        steps.push(Step::Second(true));
        steps.extend((1..=CURSORS.len() + 1).map(Step::Cursor));
        steps.extend([Step::Second(false), Step::Mode(WindowMode::Windowed)]);
        let frames = frames.max(1);
        Tour { steps, frames, at: 0, next: frames, waiting: None }
    }
}

/// The panel's widgets.
struct Parts {
    status: Vec<WidgetId>,
    drop_lines: Vec<WidgetId>,
    said: WidgetId,
    list: WidgetId,
    picked_label: WidgetId,
    cells: Vec<WidgetId>,
}

/// Everything but the window: the panel, the actions and what the demo asks of the window. A script drives it with
/// made-up events, `set_info` and `step`, and reads the requests it queues.
struct Panel {
    ctl: Actions,
    ui: Ui,
    parts: Parts,
    lines: Lines,
    requests: Vec<Request>,
    running: bool,
    frames: u64,
    /// Seconds of real time stepped so far, and the clock at the window's latest resize.
    clock: f64,
    last_resize: f64,
    info: WindowInfo,
    modes: Arc<Mutex<Vec<VideoMode>>>,
    base_scale: f64,
    /// Index into the info's modes.
    picked: Option<usize>,
    /// A forced cursor shape, or None for the UI's.
    forced: Option<CursorShape>,
    /// Newest last.
    drops: Vec<Drop>,
    second_wanted: bool,
    second: Rc<RefCell<SecondPage>>,
    tour: Option<Tour>,
}

impl Panel {
    fn new(tour: Option<Tour>) -> Result<Panel> {
        let mut ctl = Actions::new();
        ctl.load(DEFAULTS)?;
        let mut u = Ui::new(W, H);
        let (fit, fill) = (Size::Fit, Size::Fill(1.0));
        let root = u.root();
        let main = u.add_row(root)?;
        u.set_size(main, fill, fill)?;
        u.set_padding(main, Some(Edges::all(12.0)))?;
        u.set_gap(main, 12.0)?;

        // Left: the window's state, the drop area and the keys.
        let left = u.add_column(main)?;
        u.set_size(left, fill, fill)?;
        u.set_gap(left, 6.0)?;
        let title = u.add_label(left, "Window")?;
        let grid = u.add_grid(left, &[fit, fill])?;
        u.set_gap(grid, 4.0)?;
        let mut status = Vec::new();
        for name in STATUS {
            u.add_label(grid, name)?;
            status.push(u.add_label(grid, "")?);
        }
        let drop_title = u.add_label(left, "Drops (drag files onto either window)")?;
        let drop_box = u.add_column(left)?;
        u.set_size(drop_box, fill, fit)?;
        u.set_padding(drop_box, Some(Edges::all(6.0)))?;
        u.set_gap(drop_box, 2.0)?;
        let mut drop_lines = Vec::new();
        for _ in 0..DROPS_KEPT {
            drop_lines.push(u.add_label(drop_box, "")?);
        }
        let spacer = u.add_column(left)?;
        u.set_size(spacer, fit, fill)?;
        let hints = [
            u.add_label(left, "F11 borderless   Shift+F11 exclusive   M maximized   W windowed")?,
            u.add_label(left, "F follow   V vsync   N second window   C cursor   Esc back / quit")?,
        ];
        let said = u.add_label(left, "")?;

        // Right: the video modes and the cursor grid.
        let side = u.add_column(main)?;
        u.set_size(side, Size::Fixed(300.0), fill)?;
        u.set_padding(side, Some(Edges::all(10.0)))?;
        u.set_gap(side, 6.0)?;
        let modes_title = u.add_label(side, "Video modes")?;
        let list = u.add_list(side)?;
        u.set_size(list, fill, fill)?;
        let modes = Arc::new(Mutex::new(Vec::new()));
        u.set_view_source(list, Box::new(Modes(modes.clone())))?;
        let picked_label = u.add_label(side, "")?;
        let cursor_title = u.add_label(side, "Cursors (hover a cell)")?;
        let cell_grid = u.add_grid(side, &[fill, fill, fill])?;
        u.set_gap(cell_grid, 4.0)?;
        let (mut cells, mut small) = (Vec::new(), [&drop_lines[..], &hints[..]].concat());
        for (shape, name) in CURSORS {
            let cell = u.add_column(cell_grid)?;
            u.set_size(cell, fill, fit)?;
            u.set_padding(cell, Some(Edges::xy(4.0, 3.0)))?;
            u.set_widget_cursor(cell, Some(shape))?; // hovering the cell (or its label) shows this shape
            small.push(u.add_label(cell, name)?);
            cells.push(cell);
        }

        // The look.
        let mut look = u.style(title).ok_or("a label's style")?;
        (look.text_px, look.normal.text) = (24.0, TITLE);
        u.set_style(title, Some(look))?;
        for id in [drop_title, modes_title, cursor_title] {
            let mut look = u.style(id).ok_or("a label's style")?;
            look.normal.text = TITLE;
            u.set_style(id, Some(look))?;
        }
        for id in [side, drop_box] {
            set_box(&mut u, id, BOX)?;
        }
        for id in small {
            let mut look = u.style(id).ok_or("a label's style")?;
            look.text_px = 13.0;
            u.set_style(id, Some(look))?;
        }
        let page = SecondPage { id: 0, events: Vec::new(), cursor: CursorShape::Arrow, font: Font::builtin() };
        let mut panel = Panel {
            ctl,
            ui: u,
            parts: Parts { status, drop_lines, said, list, picked_label, cells },
            lines: Lines::default(),
            requests: Vec::new(),
            running: true,
            frames: 0,
            clock: 0.0,
            last_resize: 0.0,
            info: WindowInfo::default(),
            modes,
            base_scale: 1.0,
            picked: None,
            forced: None,
            drops: Vec::new(),
            second_wanted: false,
            second: Rc::new(RefCell::new(page)),
            tour,
        };
        panel.show_cells()?;
        panel.show_status()?;
        Ok(panel)
    }

    /// Says a line, and shows it under the keys.
    fn say(&mut self, line: impl Into<String>) -> Result<()> {
        let line = line.into();
        self.ui.set_text(self.parts.said, cut(&line, 70))?;
        self.lines.say(line, 4);
        Ok(())
    }

    fn pressed(&self, action: &str) -> bool {
        self.ctl.id(action).is_some_and(|id| self.ctl.pressed(id))
    }

    // ---- what the App calls

    /// The window's state now. A new mode list keeps the pick if the same mode is in it.
    fn set_info(&mut self, info: WindowInfo) -> Result<()> {
        let old = self.picked.and_then(|i| self.info.screens.modes.get(i).copied());
        let changed = info.screens.modes != self.info.screens.modes;
        self.info = info;
        if changed {
            let modes = &self.info.screens.modes;
            if let Ok(mut shared) = self.modes.lock() {
                shared.clone_from(modes);
            }
            let same = old.and_then(|m| modes.iter().position(|v| *v == m));
            self.picked = same.or(default_mode(modes, self.monitor().map(|m| &m.1)));
            self.ui.view_invalidate(self.parts.list)?;
            if let Some(i) = self.picked {
                self.ui.set_selection(self.parts.list, &[i as u64])?;
            }
        }
        self.show_status()
    }

    /// Fits the UI to a following surface of `size` pixels on a window with scale factor `scale`.
    fn fit_window(&mut self, size: (u32, u32), scale: f64) -> Result<()> {
        self.ui.set_viewport(size.0, size.1);
        self.base_scale = scale;
        self.ui.set_scale(scale as f32)?;
        Ok(())
    }

    /// The mouse cursor shape to show now: the forced one, else the one the UI asks for.
    fn cursor(&self) -> CursorShape {
        self.forced.unwrap_or_else(|| self.ui.cursor())
    }

    // ---- the look

    /// The cell of the forced cursor is lit.
    fn show_cells(&mut self) -> Result<()> {
        for (&cell, (shape, _)) in self.parts.cells.iter().zip(CURSORS) {
            set_box(&mut self.ui, cell, if self.forced == Some(shape) { CELL_HOT } else { CELL })?;
        }
        Ok(())
    }

    fn monitor(&self) -> Option<&(String, MonitorInfo)> {
        let s = &self.info.screens;
        s.monitor.and_then(|i| s.monitors.get(i as usize))
    }

    /// The status rows' texts, in the order of `STATUS`.
    fn status_lines(&self) -> [String; 11] {
        let i = &self.info;
        let vsync = match i.vsync {
            None => "set by the system (software window)".to_string(),
            Some(v) => {
                let offered: Vec<&str> = i.vsync_modes.iter().map(|&v| vsync_name(v)).collect();
                format!("{} (offers {})", vsync_name(v), offered.join(", "))
            }
        };
        let (mut monitor, mut screen) = ("unknown".to_string(), String::new());
        if let Some((name, m)) = self.monitor() {
            let name = if name.is_empty() { "unnamed" } else { name };
            monitor = format!("{}: {name}", i.screens.monitor.unwrap_or(0));
            let hz = f64::from(m.refresh_millihertz) / 1000.0;
            let (w, h, x, y) = (m.width, m.height, m.x, m.y);
            screen = format!("{w} x {h} at {x}, {y}, {hz:.0} Hz, scale {}", short(m.scale));
        }
        let id = self.second.borrow().id;
        let second = match (id, self.second_wanted) {
            (0, true) => "opening".to_string(),
            (0, false) => "closed".to_string(),
            _ => format!("open, id {id}"),
        };
        let cursor = match self.forced {
            None => format!("auto (the UI's: {})", cursor_name(self.ui.cursor())),
            Some(shape) => format!("forced: {}", cursor_name(shape)),
        };
        [
            mode_name(i.mode).to_string(),
            format!("{} x {} (logical)", i.window_size.0, i.window_size.1),
            format!("{} x {} px", i.surface_size.0, i.surface_size.1),
            short(i.scale),
            if i.follow { "on" } else { "off (scaled to the window)" }.to_string(),
            vsync,
            i.screens.monitors.len().to_string(),
            monitor,
            screen,
            second,
            cursor,
        ]
    }

    fn picked_text(&self) -> String {
        match self.picked.and_then(|i| self.info.screens.modes.get(i)) {
            None => "picked: none (no video modes)".to_string(),
            Some(m) => format!("picked: {} x {} at {}", m.width, m.height, rate_text(m.refresh_millihertz)),
        }
    }

    fn show_status(&mut self) -> Result<()> {
        for (label, text) in self.parts.status.iter().zip(self.status_lines()) {
            self.ui.set_text(*label, cut(&text, 40))?;
        }
        let texts = self.drops.iter().rev().map(Drop::text).chain(std::iter::repeat(String::new()));
        for (label, text) in self.parts.drop_lines.iter().zip(texts) {
            self.ui.set_text(*label, &text)?;
        }
        self.ui.set_text(self.parts.picked_label, &self.picked_text())?;
        Ok(())
    }

    // ---- input

    fn note_drop(&mut self, e: &InputEvent, win: Option<&Win>) -> Result<()> {
        let kind = match e.kind {
            BK_EV_DROPHOVER => "hover",
            BK_EV_DROPFILE => "drop",
            _ => "cancel",
        };
        let path = if kind == "cancel" { String::new() } else { drop_path(e, win) };
        let drop = Drop { kind, window: e.window, index: e.a, path };
        if kind == "cancel" {
            self.say(drop.text())?;
        } else {
            self.say(format!("window {}: {kind} #{} {}", drop.window, drop.index, drop.path))?;
        }
        self.drops.push(drop);
        if self.drops.len() > DROPS_KEPT {
            self.drops.remove(0);
        }
        Ok(())
    }

    /// A main-window event: to the UI first, then (if the UI did not consume it) to the actions. Gives false to stop.
    fn handle(&mut self, e: &InputEvent, win: Option<&Win>) -> Result<bool> {
        match e.kind {
            BK_EV_QUIT => {
                self.say("close requested (the window's close button)")?;
                self.running = false;
                return Ok(false);
            }
            BK_EV_DROPHOVER | BK_EV_DROPFILE | BK_EV_DROPCANCEL => {
                self.note_drop(e, win)?;
                return Ok(self.running);
            }
            BK_EV_RESIZED => {
                self.last_resize = self.clock;
                // A following surface's new size; a fixed one keeps its size (the event then gives the window's).
                let size = if self.info.follow { (e.a as u32, e.b as u32) } else { self.ui.viewport() };
                self.fit_window(size, f64::from(e.fx))?;
            }
            _ => {}
        }
        let used = self.ui.handle_event(e);
        if !used || matches!(e.kind, BK_EV_KEYUP | BK_EV_MOUSEUP) {
            self.ctl.handle_event(e); // releases always reach the actions
        }
        Ok(self.running)
    }

    /// A second-window event: logged, drops listed. Gives false when it asks to close.
    fn handle_second(&mut self, e: &InputEvent, win: Option<&Win>) -> Result<bool> {
        if matches!(e.kind, BK_EV_DROPHOVER | BK_EV_DROPFILE | BK_EV_DROPCANCEL) {
            self.note_drop(e, win)?;
        }
        let page = self.second.clone();
        let events = &mut page.borrow_mut().events;
        if e.kind == BK_EV_MOUSEMOTION && events.last().is_some_and(|l| l.starts_with("motion")) {
            events.pop(); // one line for a run of motion
        }
        events.push(event_text(e, win));
        if events.len() > EVENTS_KEPT {
            events.remove(0);
        }
        let closes = e.kind == BK_EV_QUIT || (e.kind == BK_EV_KEYDOWN && e.a == BK_K_ESCAPE);
        if closes && self.second_wanted {
            self.second_wanted = false;
            self.requests.push(Request::Second(false));
        }
        Ok(!closes)
    }

    // ---- the requests

    fn set_mode(&mut self, mode: WindowMode) -> Result<()> {
        self.requests.push(Request::Mode(mode));
        self.say(format!("mode: {}", mode_name(mode)))
    }

    fn toggle_mode(&mut self, mode: WindowMode) -> Result<()> {
        self.set_mode(if self.info.mode == mode { WindowMode::Windowed } else { mode })
    }

    fn exclusive(&mut self) -> Result<()> {
        if self.info.mode == WindowMode::Exclusive {
            return self.set_mode(WindowMode::Windowed);
        }
        let Some(m) = self.picked.and_then(|i| self.info.screens.modes.get(i).copied()) else {
            return self.say("exclusive fullscreen: this monitor lists no video modes");
        };
        self.requests.push(Request::Exclusive(m));
        self.say(format!("mode: exclusive at {}", mode_text(&m)))
    }

    fn back(&mut self) -> Result<()> {
        if self.info.mode != WindowMode::Windowed {
            return self.set_mode(WindowMode::Windowed);
        }
        self.running = false;
        self.say("Esc pressed")
    }

    fn set_follow(&mut self, on: bool) -> Result<()> {
        self.requests.push(Request::Follow(on));
        self.say(format!("follow: {}", if on { "on" } else { "off" }))
    }

    fn next_vsync(&mut self) -> Result<()> {
        let offered = &self.info.vsync_modes;
        let Some(now) = self.info.vsync.filter(|_| !offered.is_empty()) else {
            return self.say("vsync: a software window has no vsync control");
        };
        let i = offered.iter().position(|&v| v == now).map_or(0, |i| i + 1);
        let v = offered[i % offered.len()];
        self.requests.push(Request::Vsync(v));
        self.say(format!("vsync: {}", vsync_name(v)))
    }

    fn set_second(&mut self, on: bool) {
        if on != self.second_wanted {
            self.second_wanted = on;
            self.requests.push(Request::Second(on));
        }
    }

    /// Forces the next shape; after the last one the UI has the cursor back.
    fn next_cursor(&mut self) -> Result<()> {
        let next = match self.forced {
            None => 0,
            Some(shape) => CURSORS.iter().position(|c| c.0 == shape).map_or(0, |i| i + 1),
        };
        self.forced = CURSORS.get(next).map(|c| c.0);
        self.second.borrow_mut().cursor = self.forced.unwrap_or(CursorShape::Arrow);
        self.show_cells()?;
        self.say(format!("cursor: {}", self.forced.map_or("auto", cursor_name)))
    }

    fn pick(&mut self, index: Option<u64>) -> Result<()> {
        let Some(i) = index.map(|i| i as usize) else { return Ok(()) };
        let Some(m) = self.info.screens.modes.get(i) else { return Ok(()) };
        let text = format!("picked {}", mode_text(m));
        self.picked = Some(i);
        self.say(text)
    }

    // ---- the frame

    /// Reads this frame's input and does what it asks.
    fn step(&mut self, dt: f64, pads: Option<&mut Gamepads>) -> Result<()> {
        if let Some(pads) = pads {
            pads.update();
            while let Some(e) = pads.poll_event() {
                self.ctl.handle_pad(&e);
            }
        }
        self.ctl.update();
        if self.pressed("exclusive") {
            self.exclusive()?;
        }
        if self.pressed("borderless") {
            self.toggle_mode(WindowMode::Borderless)?;
        }
        if self.pressed("maximize") {
            self.toggle_mode(WindowMode::Maximized)?;
        }
        if self.pressed("windowed") {
            self.set_mode(WindowMode::Windowed)?;
        }
        if self.pressed("back") {
            self.back()?;
        }
        if self.pressed("follow") {
            self.set_follow(!self.info.follow)?;
        }
        if self.pressed("vsync") {
            self.next_vsync()?;
        }
        if self.pressed("second") {
            self.set_second(!self.second_wanted);
            self.say(format!("second window: {}", if self.second_wanted { "open" } else { "closed" }))?;
        }
        if self.pressed("cursor") {
            self.next_cursor()?;
        }
        let list = self.parts.list;
        while let Some(e) = self.ui.poll() {
            match e.kind {
                UiEventKind::Back => self.back()?, // Esc while the list has the focus: the UI took it
                UiEventKind::Changed if e.widget == list => {
                    let first = self.ui.selection(list).and_then(|k| k.first().copied());
                    self.pick(first)?;
                }
                UiEventKind::Submitted if e.widget == list => {
                    let at = self.ui.view_cursor(list);
                    self.pick(at)?;
                }
                _ => {}
            }
        }
        self.frames += 1;
        self.clock += dt;
        if let Some(mut tour) = self.tour.take() {
            self.tour_step(&mut tour)?;
            self.tour = Some(tour);
        }
        self.show_status()
    }

    // ---- the tour

    fn tour_step(&mut self, tour: &mut Tour) -> Result<()> {
        if let Some((step, since)) = tour.waiting {
            let waited = self.clock - since;
            let done = step.reached(&self.info) && !self.info.changing;
            if done && self.clock - since.max(self.last_resize) >= TOUR_SETTLE {
                println!("tour: {} reached after {waited:.1} s", step.name());
            } else if waited >= TOUR_WAIT {
                let mode = mode_name(self.info.mode);
                println!("tour: {} not reported after {TOUR_WAIT} s (mode: {mode}); going on", step.name());
            } else {
                return Ok(());
            }
            tour.waiting = None;
            tour.next = self.frames + tour.frames;
            return Ok(());
        }
        if self.frames < tour.next {
            return Ok(());
        }
        let Some(&step) = tour.steps.get(tour.at) else {
            self.running = false;
            return self.say("tour done");
        };
        tour.at += 1;
        println!("tour: {}", step.name());
        let asked = self.requests.len();
        match step {
            Step::Mode(m) => self.set_mode(m)?,
            Step::Exclusive if self.info.mode != WindowMode::Exclusive => self.exclusive()?,
            Step::Exclusive => {}
            Step::Follow(on) => self.set_follow(on)?,
            Step::Vsync(_) => self.next_vsync()?,
            Step::Second(on) => self.set_second(on),
            Step::Cursor(_) => self.next_cursor()?,
        }
        if matches!(step, Step::Mode(_) | Step::Exclusive | Step::Follow(_)) && self.requests.len() > asked {
            tour.waiting = Some((step, self.clock));
        } else {
            tour.next = self.frames + tour.frames;
        }
        Ok(())
    }

    /// Draws a frame on a software surface or a GPU canvas.
    fn draw(&mut self, target: &mut Target) {
        let (w, h) = target.size();
        if (w, h) != self.ui.viewport() {
            self.ui.set_viewport(w, h); // a fixed surface keeps its size whatever the window does
        }
        target.rect(rect(0, 0, w as i32, h as i32), rgb(22, 25, 36));
        draw_ui(&mut self.ui, target);
    }
}

/// One look for a box in every state but disabled.
fn set_box(u: &mut Ui, id: WidgetId, c: StateColors) -> Result<()> {
    let mut look = u.style(id).ok_or("a box's style")?;
    (look.normal, look.hovered, look.pressed, look.border_width) = (c, c, c, 1.0);
    u.set_style(id, Some(look))?;
    Ok(())
}

/// A line for an event of the second window.
fn event_text(e: &InputEvent, win: Option<&Win>) -> String {
    match e.kind {
        BK_EV_KEYDOWN => format!("key down {}", key_name(e.a)),
        BK_EV_KEYUP => format!("key up {}", key_name(e.a)),
        BK_EV_MOUSEMOTION => format!("motion at {}, {}", e.a, e.b),
        BK_EV_MOUSEDOWN => format!("button down at {}, {}", e.b, e.c),
        BK_EV_MOUSEUP => format!("button up at {}, {}", e.b, e.c),
        BK_EV_MOUSEWHEEL => format!("wheel at {}, {}", e.a, e.b),
        BK_EV_MOUSEENTER => format!("mouse enter at {}, {}", e.a, e.b),
        BK_EV_MOUSELEAVE => format!("mouse leave at {}, {}", e.a, e.b),
        BK_EV_RESIZED => format!("resized {} x {} px, scale {}", e.a, e.b, short(f64::from(e.fx))),
        BK_EV_TEXTINPUT => format!("text {}", quoted(e.text_str())),
        BK_EV_DROPFILE | BK_EV_DROPHOVER => {
            let path = drop_path(e, win);
            let name = path.rsplit('/').next().unwrap_or_default();
            format!("{} #{} {name}", if e.kind == BK_EV_DROPFILE { "drop" } else { "hover" }, e.a)
        }
        BK_EV_DROPCANCEL => "drop cancel".to_string(),
        BK_EV_FOCUSGAINED => "focus gained".to_string(),
        BK_EV_FOCUSLOST => "focus lost".to_string(),
        BK_EV_QUIT => "close".to_string(),
        kind => format!("event {kind}"),
    }
}

// ---- without a window

/// The panel with a made-up window that does what it asks at once: what window_demo.txt plays.
struct Scripted {
    panel: Panel,
    info: WindowInfo,
    next_id: u32,
    shots: Vec<(String, Surface)>,
}

impl Scripted {
    fn new() -> Result<Scripted> {
        let mode =
            |width, height, bit_depth, refresh_millihertz| VideoMode { width, height, bit_depth, refresh_millihertz };
        let modes = vec![
            mode(2560, 1440, 32, 60000),
            mode(1920, 1080, 32, 120000),
            mode(1920, 1080, 32, 59940),
            mode(1280, 720, 24, 0),
        ];
        let screen = MonitorInfo { x: 0, y: 0, width: 1920, height: 1080, refresh_millihertz: 120000, scale: 1.0 };
        let monitors = vec![("made-up screen".to_string(), screen)];
        let info = WindowInfo { screens: Screens { monitors, monitor: Some(0), modes }, ..WindowInfo::default() };
        let mut panel = Panel::new(None)?;
        panel.set_info(info.clone())?;
        Ok(Scripted { panel, info, next_id: 2, shots: Vec::new() })
    }

    /// Does what the panel asked of the window, and logs it.
    fn obey(&mut self) -> Result<()> {
        for request in std::mem::take(&mut self.panel.requests) {
            let line = match request {
                Request::Mode(m) => {
                    self.info.mode = m;
                    format!("mode {}", mode_name(m))
                }
                Request::Exclusive(m) => {
                    self.info.mode = WindowMode::Exclusive;
                    format!("exclusive {}", mode_text(&m))
                }
                Request::Follow(on) => {
                    self.info.follow = on;
                    format!("follow {}", if on { "on" } else { "off" })
                }
                Request::Vsync(v) => {
                    self.info.vsync = Some(v);
                    format!("vsync {}", vsync_name(v))
                }
                Request::Second(on) => {
                    self.panel.second.borrow_mut().id = if on { self.next_id } else { 0 };
                    self.next_id += u32::from(on);
                    format!("second {}", if on { "open" } else { "closed" })
                }
            };
            self.panel.lines.said.push(format!("asked: {line}"));
        }
        self.panel.set_info(self.info.clone())
    }

    fn stop(&mut self, r: Result<()>) {
        if let Err(e) = r {
            self.panel.lines.say(format!("the demo stopped: {e}"), 4);
            self.panel.running = false;
        }
    }
}

impl demo_common::Game for Scripted {
    fn handle(&mut self, e: &InputEvent) -> bool {
        if e.kind == BK_EV_RESIZED {
            (self.info.window_size, self.info.scale) = ((e.c, e.d), f64::from(e.fx));
            if self.info.follow {
                self.info.surface_size = (e.a as u32, e.b as u32);
            }
        }
        let r = self.panel.handle(e, None).map(|_| ());
        self.stop(r);
        self.panel.running
    }

    fn step(&mut self, dt: f64) {
        let r = self.panel.step(dt, None).and_then(|()| self.obey());
        self.stop(r);
    }

    fn draw(&mut self, target: &mut Target) {
        self.panel.draw(target);
    }

    fn running(&self) -> bool {
        self.panel.running
    }

    fn said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.panel.lines.said)
    }

    fn state(&mut self) -> String {
        let rows: Vec<String> =
            STATUS.iter().zip(self.panel.status_lines()).map(|(n, t)| format!("{n}: {t}")).collect();
        let running = if self.panel.running { "yes" } else { "no" };
        format!("{}; picked {}; running: {running}", rows.join("; "), self.panel.picked_text())
    }

    /// The script's own words: `drop KIND WINDOW INDEX PATH` (KIND: hover, drop or cancel), `vsync MODE...` (a GPU
    /// window's: the first is on, all are offered), `modes none`, `second EVENT ...` (key NAME, motion X Y, resize W H
    /// SCALE, text TEXT or close) and `second-shot NAME W H SCALE`.
    fn word(&mut self, word: &str, rest: &str) -> Result<()> {
        let args: Vec<&str> = rest.split(' ').collect();
        let arg = |i: usize| args.get(i).copied().ok_or("a word is not whole");
        let int = |i: usize| -> Result<i32> { Ok(arg(i)?.parse()?) };
        match word {
            "drop" => {
                let kind = match arg(0)? {
                    "hover" => BK_EV_DROPHOVER,
                    "drop" => BK_EV_DROPFILE,
                    _ => BK_EV_DROPCANCEL,
                };
                let e = with_text(event(kind, int(2)?, 0, 0, 0), &args[3..].join(" "));
                let e = InputEvent { window: int(1)? as u32, ..e };
                if e.window == 1 {
                    self.panel.handle(&e, None)?;
                } else {
                    self.panel.handle_second(&e, None)?;
                }
            }
            "vsync" => {
                let all = [VsyncMode::Fifo, VsyncMode::Mailbox, VsyncMode::Immediate];
                let named = |n: &&str| all.into_iter().find(|&v| vsync_name(v) == *n);
                self.info.vsync_modes = args.iter().filter_map(named).collect();
                self.info.vsync = self.info.vsync_modes.first().copied();
            }
            "modes" => self.info.screens.modes.clear(),
            "second" => {
                let e = match arg(0)? {
                    "key" => event(BK_EV_KEYDOWN, key_code(&args[1..].join(" ")).ok_or("no such key")?, 0, 0, 0),
                    "motion" => event(BK_EV_MOUSEMOTION, int(1)?, int(2)?, 0, 0),
                    "resize" => InputEvent { fx: arg(3)?.parse()?, ..event(BK_EV_RESIZED, int(1)?, int(2)?, 0, 0) },
                    "text" => with_text(event(BK_EV_TEXTINPUT, 0, 0, 0, 0), &args[1..].join(" ")),
                    _ => event(BK_EV_QUIT, 0, 0, 0, 0),
                };
                let open = if self.panel.handle_second(&InputEvent { window: 2, ..e }, None)? { "yes" } else { "no" };
                let last = self.panel.second.borrow().events.last().cloned().unwrap_or_default();
                self.panel.lines.said.push(format!("second: {last}, stays open: {open}"));
            }
            "second-shot" => {
                let mut surface = Surface::new(int(1)? as u32, int(2)? as u32);
                let page = &self.panel.second;
                page.borrow_mut().draw(&mut Target::Surface(&mut surface), arg(3)?.parse()?);
                self.shots.push((arg(0)?.to_string(), surface));
            }
            _ => return Err(format!("the script has a word this demo does not know: {word}").into()),
        }
        self.obey()
    }
}

// ---- in a window

/// The second window, while it is open.
enum Second {
    Software(Rc<RefCell<Display>>),
    #[cfg(feature = "gpu")]
    Gpu(Rc<RefCell<GpuDisplay>>),
}

impl Second {
    /// The same call on either kind.
    fn with<T>(&self, f: impl FnOnce(&mut Win) -> T) -> T {
        match self {
            Second::Software(d) => f(&mut Win::Software(&mut d.borrow_mut())),
            #[cfg(feature = "gpu")]
            Second::Gpu(d) => f(&mut Win::Gpu(&mut d.borrow_mut())),
        }
    }
}

fn draw_second(page: &Rc<RefCell<SecondPage>>, win: &mut Win) {
    let scale = win.scale();
    let mut page = page.borrow_mut();
    page.draw(&mut win.target(), scale);
    win.set_cursor(page.cursor);
}

struct App {
    panel: Panel,
    stats: Stats,
    pads: Gamepads,
    second: Option<Second>,
    second_id: u32,
    /// The monitor and mode lists, read again only when stale.
    screens: Screens,
    stale: bool,
    frames: Option<u64>,
    poll: bool,
}

impl App {
    /// Hands the panel the window's state. The monitor and mode lists can be slow to read (tens of milliseconds on some
    /// systems), so they are read again only after a change the demo made, or when the window is on another monitor
    /// (checked twice a second).
    fn refresh(&mut self, win: &mut Win) -> Result<()> {
        if !self.stale && self.stats.frames.is_multiple_of(30) {
            self.stale = on_win!(win, w => w.current_monitor()) != self.screens.monitor;
        }
        if self.stale {
            let count = on_win!(win, w => w.monitor_count());
            let mut monitors = Vec::new();
            for i in 0..count {
                let name = on_win!(win, w => w.monitor_name(i)).unwrap_or_default();
                monitors.push((name, on_win!(win, w => w.monitor_info(i))?));
            }
            let monitor = on_win!(win, w => w.current_monitor());
            let modes = on_win!(win, w => w.video_modes(monitor.unwrap_or(0))).unwrap_or_default();
            (self.screens, self.stale) = (Screens { monitors, monitor, modes }, false);
        }
        let scale = win.scale();
        let (w, h) = on_win!(win, w => w.window_size());
        let (vsync, vsync_modes) = match win {
            Win::Software(_) => (None, Vec::new()),
            #[cfg(feature = "gpu")]
            Win::Gpu(d) => (Some(d.vsync()), d.vsync_modes()),
        };
        let info = WindowInfo {
            mode: on_win!(win, w => w.window_mode()),
            changing: on_win!(win, w => w.mode_changing()),
            window_size: (half_up(f64::from(w) / scale), half_up(f64::from(h) / scale)),
            surface_size: win.target().size(),
            scale,
            follow: on_win!(win, w => w.surface_mode()) == SurfaceMode::Follow,
            vsync,
            vsync_modes,
            screens: self.screens.clone(),
        };
        self.panel.set_info(info)
    }

    fn open_second(&mut self, win: &Win) -> Result<()> {
        let mut o = WindowOptions::new(SECOND.0, SECOND.1);
        o.surface = BK_SURFACE_FOLLOW;
        let title = "brightkiln window demo: second";
        let page = self.panel.second.clone();
        let second = match win {
            Win::Software(_) => {
                let d = Rc::new(RefCell::new(Display::open_with(&o, title)?));
                if !self.poll {
                    Display::set_on_frame(&d, move |d| {
                        draw_second(&page, &mut Win::Software(d)); // joins the running loop
                        true
                    })?;
                }
                Second::Software(d)
            }
            #[cfg(feature = "gpu")]
            Win::Gpu(main) => {
                // shares the main window's GPU context; with polling it must not wait for vsync a second time
                o.vsync = if self.poll { BK_VSYNC_IMMEDIATE } else { BK_VSYNC_FIFO };
                let d = Rc::new(RefCell::new(GpuDisplay::open_on(&o, title, main.context())?));
                if !self.poll {
                    GpuDisplay::set_on_frame(&d, move |d| {
                        draw_second(&page, &mut Win::Gpu(d));
                        true
                    })?;
                }
                Second::Gpu(d)
            }
        };
        self.second_id = second.with(|w| on_win!(w, w => w.id()));
        self.panel.second.borrow_mut().id = self.second_id;
        self.second = Some(second);
        println!("second window opened (id {})", self.second_id);
        Ok(())
    }

    fn close_second(&mut self) {
        if self.second.take().is_some() {
            self.second_id = 0;
            self.panel.second.borrow_mut().id = 0;
            println!("second window closed");
        }
    }

    /// Does what the panel asked of the window.
    fn apply(&mut self, win: &mut Win) -> Result<()> {
        for request in std::mem::take(&mut self.panel.requests) {
            let done = match request {
                Request::Mode(m) => on_win!(win, w => w.set_window_mode(m, None, None)).map_err(Into::into),
                Request::Exclusive(m) => {
                    let monitor = self.panel.info.screens.monitor;
                    on_win!(win, w => w.set_window_mode(WindowMode::Exclusive, monitor, Some(&m))).map_err(Into::into)
                }
                Request::Follow(on) => {
                    let mode = if on { SurfaceMode::Follow } else { SurfaceMode::Fixed };
                    on_win!(win, w => w.set_surface_mode(mode, true).map_err(Into::into))
                }
                Request::Vsync(_v) => match win {
                    Win::Software(_) => Ok(()),
                    #[cfg(feature = "gpu")]
                    Win::Gpu(d) => {
                        d.set_vsync(_v);
                        Ok(())
                    }
                },
                Request::Second(true) if self.second.is_none() => self.open_second(win),
                Request::Second(true) => Ok(()),
                Request::Second(false) => {
                    self.close_second();
                    Ok(())
                }
            };
            let done: Result<()> = done;
            if let Err(e) = done {
                self.panel.say(e.to_string())?;
            }
            self.stale |= matches!(request, Request::Mode(_) | Request::Exclusive(_));
        }
        Ok(())
    }

    fn second_event(&mut self, e: &InputEvent) -> Result<()> {
        let Some(second) = &self.second else { return Ok(()) };
        if !second.with(|win| self.panel.handle_second(e, Some(win)))? {
            self.close_second();
        }
        Ok(())
    }

    fn move_on(&mut self, win: &mut Win) -> Result<()> {
        self.panel.step(self.stats.tick(), Some(&mut self.pads))?;
        self.panel.lines.said.clear(); // (printed already)
        self.apply(win)?;
        self.refresh(win)?;
        win.set_cursor(self.panel.cursor()); // after input, so it is the cursor for where the pointer is now
        self.panel.draw(&mut win.target()); // following may have been switched on or off just now
        Ok(())
    }
}

/// Goes on unless something failed, which is printed.
fn go_on(r: Result<bool>) -> bool {
    r.unwrap_or_else(|e| {
        eprintln!("{e}");
        false
    })
}

impl Demo for App {
    fn opened(&mut self, win: &mut Win) -> Result<()> {
        let size = win.target().size();
        self.panel.fit_window(size, win.scale())?;
        self.refresh(win)?;
        let i = &self.panel.info;
        let (monitors, modes) = (i.screens.monitors.len(), i.screens.modes.len());
        println!("monitors: {monitors}, video modes: {modes}, scale: {}", short(i.scale));
        self.apply(win)
    }

    fn event(&mut self, e: &InputEvent, win: &mut Win) -> bool {
        if self.second.is_some() && e.window == self.second_id {
            let r = self.second_event(e);
            return go_on(r.map(|()| self.panel.running));
        }
        go_on(self.panel.handle(e, Some(win)))
    }

    fn frame(&mut self, win: &mut Win) -> bool {
        let r = self.move_on(win).map(|()| self.panel.running);
        go_on(r) && (self.panel.tour.is_some() || self.frames.is_none_or(|n| self.stats.frames < n))
    }

    fn finished(&mut self) {
        self.close_second();
    }

    /// The polling loop's second window: its events, then its frame.
    fn flipped(&mut self) -> bool {
        while let Some(e) = self.second.as_ref().and_then(|s| s.with(|w| on_win!(w, w => w.poll()))) {
            if let Err(e) = self.second_event(&e) {
                eprintln!("{e}");
                return false;
            }
        }
        let page = &self.panel.second;
        let shown = self.second.as_ref().map(|s| {
            s.with(|w| -> Result<()> {
                draw_second(page, w);
                on_win!(w, w => w.flip().map_err(Into::into))
            })
        });
        go_on(shown.unwrap_or(Ok(())).map(|()| true))
    }
}

fn start() -> Result<()> {
    let o = Options::read();
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        let mut scripted = Scripted::new()?;
        play(&mut golden, &std::fs::read_to_string(beside("windows", "window_demo.txt"))?, &mut scripted, (W, H))?;
        for (name, surface) in &scripted.shots {
            golden.shot(name, surface)?;
        }
        return golden.close();
    }
    let frames = o.value("--tour-frames").and_then(|v| v.parse().ok()).unwrap_or(TOUR_FRAMES);
    let tour = o.has("--tour").then(|| Tour::new(frames, !o.has("--no-exclusive")));
    let mut panel = Panel::new(tour)?;
    let names: Vec<&str> = panel.ctl.ids().filter_map(|id| panel.ctl.name(id)).collect();
    println!("actions: {}", names.join(", "));
    if let Some(t) = &panel.tour {
        println!("tour: {} steps of {} frames", t.steps.len(), t.frames);
    }
    panel.set_second(o.has("--second"));
    let mut app = App {
        panel,
        stats: Stats::new(o.log_stalls, (W, H)),
        pads: Gamepads::new(),
        second: None,
        second_id: 0,
        screens: Screens::default(),
        stale: true,
        frames: o.frames,
        poll: o.poll,
    };
    let mut options = WindowOptions::new(W, H);
    options.surface = BK_SURFACE_FOLLOW;
    (options.min_width, options.min_height) = MIN_SIZE;
    run(&o, "brightkiln window demo", &options, &mut app)?;
    let (panel, follow) = (&app.panel, if app.panel.info.follow { "on" } else { "off" });
    let cursor = panel.forced.map_or("auto", cursor_name);
    println!("mode: {}, follow: {follow}, drops: {}, cursor: {cursor}", mode_name(panel.info.mode), panel.drops.len());
    println!("{}", app.stats.summary());
    Ok(())
}

fn main() {
    finish(start());
}
