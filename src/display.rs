//! Window + event queue with a polling API, on winit + softbuffer.
//!
//! The input handling, event-loop reuse and window creation here are shared with the GPU window
//! (`gpu::GpuDisplay`); only the way pixels reach the screen differs.

use crate::actions::{Mods, BK_MOD_ALT, BK_MOD_CTRL, BK_MOD_SHIFT, BK_MOD_SUPER};
use crate::cursor::{to_icon, CursorShape, BK_CURSOR_ARROW};
use crate::imaging::color::Profile;
use crate::keys;
use crate::surface::Surface;
use crate::window_size::{CursorGrab, SurfaceMode, WindowError, WindowMode};
use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::num::NonZeroU32;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{ModifiersState, PhysicalKey};
use winit::platform::pump_events::EventLoopExtPumpEvents;
#[cfg(target_os = "macos")]
use winit::platform::pump_events::PumpStatus;
use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
use winit::platform::scancode::PhysicalKeyExtScancode;
use winit::window::{Window, WindowAttributes, WindowId};

use crate::window_size::{
    check_limits, check_window_mode, follow_size, logical_size, sort_video_modes, MonitorInfo, VideoMode,
    WindowOptions, BK_SURFACE_FOLLOW, BK_WINDOW_BORDERLESS, BK_WINDOW_EXCLUSIVE, BK_WINDOW_MAXIMIZED,
    BK_WINDOW_WINDOWED, NEED_VIDEO_MODE_ERROR, NO_MONITOR_ERROR, UNKNOWN_VIDEO_MODE_ERROR,
};
use winit::monitor::MonitorHandle;
use winit::window::Fullscreen;

/// Event kinds (`InputEvent::kind`): the window was asked to close.
pub const BK_EV_QUIT: u32 = 1;
/// A key was pressed (or repeated).
pub const BK_EV_KEYDOWN: u32 = 2;
/// A key was released.
pub const BK_EV_KEYUP: u32 = 3;
/// The pointer moved.
pub const BK_EV_MOUSEMOTION: u32 = 4;
/// A mouse button was pressed.
pub const BK_EV_MOUSEDOWN: u32 = 5;
/// A mouse button was released.
pub const BK_EV_MOUSEUP: u32 = 6;
/// The window was resized.
pub const BK_EV_RESIZED: u32 = 7;
/// The wheel or touchpad scrolled.
pub const BK_EV_MOUSEWHEEL: u32 = 8;
/// The pointer entered the window.
pub const BK_EV_MOUSEENTER: u32 = 9;
/// The pointer left the window.
pub const BK_EV_MOUSELEAVE: u32 = 10;
/// The window gained keyboard focus.
pub const BK_EV_FOCUSGAINED: u32 = 11;
/// The window lost keyboard focus.
pub const BK_EV_FOCUSLOST: u32 = 12;
/// Text was typed.
pub const BK_EV_TEXTINPUT: u32 = 13;
/// A file was dropped on the window.
pub const BK_EV_DROPFILE: u32 = 14;
// 15 is not a window event: the Python layer's timer events use it.
/// Files are being dragged over the window (one event per file, as the drag comes in).
pub const BK_EV_DROPHOVER: u32 = 16;
/// The files dragged over the window left it, or the drag was given up, without a drop.
pub const BK_EV_DROPCANCEL: u32 = 17;
/// A drag of files out of the window ended ([`Display::drag_files`], 0.36).
pub const BK_EV_DRAGEND: u32 = 18;

/// Size of `InputEvent::text`, including the terminating zero.
pub const BK_TEXT_CAP: usize = 512;
/// Scroll deltas reported in pixels (touchpads) are divided by this to express them in lines.
pub const BK_WHEEL_PIXELS_PER_LINE: f32 = 20.0;

/// Fixed-layout event for the C ABI. Field meaning depends on `kind`:
///
/// - `BK_EV_KEYDOWN`, `BK_EV_KEYUP`: `a` = key code (`BK_K_*`; 0 if unknown), `b` = platform scancode (-1 if
///   there is none; 0 is a real code), `c` = 1 for an auto-repeat, `text` = the text the key produces (may be empty).
/// - `BK_EV_TEXTINPUT`: `text` = the characters typed.
/// - `BK_EV_MOUSEMOTION`: `a`, `b` = x, y; `c`, `d` = movement since the previous motion event.
/// - `BK_EV_MOUSEDOWN`, `BK_EV_MOUSEUP`: `a` = button (1 left, 2 middle, 3 right, 4 back, 5 forward),
///   `b`, `c` = x, y.
/// - `BK_EV_MOUSEWHEEL`: `fx`, `fy` = scroll in lines (positive: right / up), `c` = 1 if the device reports
///   pixels (a touchpad), `a`, `b` = pointer x, y.
/// - `BK_EV_MOUSEENTER`, `BK_EV_MOUSELEAVE`: `a`, `b` = last pointer x, y.
/// - `BK_EV_RESIZED`: `a`, `b` = the new size of the surface (or canvas) if it follows the window
///   (`BK_SURFACE_FOLLOW`), else of the window in screen pixels; `c`, `d` = the window's size in logical pixels;
///   `fx` = the scale factor (screen pixels per logical pixel).
/// - `BK_EV_DROPFILE` (a file dropped on the window), `BK_EV_DROPHOVER` (a file dragged over it): `text` = the
///   path (cut to fit `BK_TEXT_CAP`), `a` = the file's place among the files of this drop or drag (0 for the first),
///   `c` = the path's serial (from 1, per window; the full path stays available by it for the window's last 256
///   paths), `d` = the full path's length in bytes. A drag that hovered ends with its `BK_EV_DROPFILE` events or a
///   `BK_EV_DROPCANCEL`. These events carry no pointer position.
/// - `BK_EV_DRAGEND` (a drag of files out of the window ended, `bk_display_drag_files`): `a` = 1 when another program
///   took the files, else 0. The `BK_EV_MOUSEUP` of the button that dragged comes just before it.
/// - `BK_EV_QUIT`, `BK_EV_FOCUSGAINED`, `BK_EV_FOCUSLOST`: no payload.
///
/// `mods` holds the modifier keys (`BK_MOD_*`) held when the event happened. `window` is the id of the window the
/// event belongs to (from 1, never reused while the program runs; 0 only for events made outside a window).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct InputEvent {
    /// A `BK_EV_*`.
    pub kind: u32,
    /// First integer payload (see above).
    pub a: i32,
    /// Second integer payload.
    pub b: i32,
    /// Third integer payload.
    pub c: i32,
    /// Fourth integer payload.
    pub d: i32,
    /// Modifier keys held (`BK_MOD_*`).
    pub mods: u32,
    /// Horizontal scroll in lines, or the scale factor (`BK_EV_RESIZED`).
    pub fx: f32,
    /// Vertical scroll in lines.
    pub fy: f32,
    /// Text, zero-terminated UTF-8.
    pub text: [u8; BK_TEXT_CAP],
    /// The id of the window the event belongs to.
    pub window: u32,
}

impl Default for InputEvent {
    fn default() -> Self {
        Self { kind: 0, a: 0, b: 0, c: 0, d: 0, mods: 0, fx: 0.0, fy: 0.0, text: [0; BK_TEXT_CAP], window: 0 }
    }
}

impl InputEvent {
    fn new(kind: u32, a: i32, b: i32, c: i32, d: i32, mods: u32) -> Self {
        Self { kind, a, b, c, d, mods, ..Self::default() }
    }

    /// Set `text` (cut at a character boundary if it does not fit).
    fn with_text(mut self, s: &str) -> Self {
        let mut n = s.len().min(BK_TEXT_CAP - 1);
        while !s.is_char_boundary(n) {
            n -= 1;
        }
        self.text[..n].copy_from_slice(&s.as_bytes()[..n]);
        self
    }

    /// `text` as a string (empty if it is not valid UTF-8).
    pub fn text_str(&self) -> &str {
        let end = self.text.iter().position(|&b| b == 0).unwrap_or(BK_TEXT_CAP);
        std::str::from_utf8(&self.text[..end]).unwrap_or("")
    }

    /// The modifier keys held when the event happened: `mods` as [`Mods`], ready for [`Ui::key`](crate::ui::Ui::key).
    pub fn modifiers(&self) -> Mods {
        Mods::known(self.mods)
    }
}

// ------------------------------------------------------------ the shared event-loop session
//
// winit allows one EventLoop per process, and every window belongs to it. The session keeps it (from the first
// window on, for the life of the thread) together with the list of open windows, so that whichever window is
// polled pumps the loop once and every event lands in the queue of the window it belongs to.

/// One open window: where its events go.
struct Entry {
    id: WindowId,
    window: Arc<Window>,
    input: Weak<RefCell<Input>>,
}

#[derive(Default)]
struct Session {
    // None before the first window opens, and while a `run()` loop holds it (`made` tells the two apart).
    event_loop: Option<EventLoop<()>>,
    made: bool,
    // Whether it has been polled since it was made or last run.
    #[cfg(target_os = "macos")]
    polled: bool,
    windows: Vec<Entry>,
}

thread_local! {
    static SESSION: RefCell<Session> = RefCell::new(Session::default());
}

static NEXT_WINDOW_ID: AtomicU32 = AtomicU32::new(1);

/// A new window id: from 1, never reused while the program runs.
pub(crate) fn next_window_id() -> u32 {
    NEXT_WINDOW_ID.fetch_add(1, Ordering::Relaxed)
}

/// Why a window cannot open right now: a `run()` loop holds the event loop.
pub(crate) const OPEN_WHILE_RUNNING_ERROR: &str = "a window cannot be opened while a run() loop is running";

fn build_event_loop() -> Result<EventLoop<()>, String> {
    #[cfg(target_os = "linux")]
    {
        let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
        let wayland = cfg!(feature = "wayland") && (set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET"));
        if set("DISPLAY") && !wayland {
            if let Some(what) = crate::platform::xcb::missing_window_libraries() {
                return Err(what);
            }
        }
    }
    EventLoop::new().map_err(|e| match e {
        winit::error::EventLoopError::NotSupported(_) => {
            "could not connect to the display server (is a display available, and is DISPLAY or WAYLAND_DISPLAY set?)"
                .to_string()
        }
        other => other.to_string(),
    })
}

/// Where a window is made: on the idle event loop, or inside a running `run()` loop.
pub(crate) enum Opener<'a> {
    Idle(&'a EventLoop<()>),
    Running(&'a ActiveEventLoop),
}

impl Opener<'_> {
    // winit would rather have every window made inside a running loop; `Display::open` has none, and programs use the
    // window before they first poll. winit 0.31 has no such call.
    #[allow(deprecated)]
    fn create(&self, a: WindowAttributes) -> Result<Window, winit::error::OsError> {
        match self {
            Opener::Idle(el) => el.create_window(a),
            Opener::Running(el) => el.create_window(a),
        }
    }
}

/// Hands the window system's events to a closure: a window's event, or `None` when the loop is about to wait.
struct Handler<F>(F);

impl<F: FnMut(Option<(WindowId, WindowEvent)>, &ActiveEventLoop)> ApplicationHandler for Handler<F> {
    fn resumed(&mut self, _: &ActiveEventLoop) {}
    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, ev: WindowEvent) {
        (self.0)(Some((id, ev)), el);
    }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        (self.0)(None, el);
    }
}

/// Call `f` with the session's event loop (made on first use), to create a window on it. Inside a running
/// `run()` loop, `f` gets that loop instead, so windows can be opened from its callbacks.
pub(crate) fn with_event_loop<R, E: From<String>>(f: impl FnOnce(&Opener<'_>) -> Result<R, E>) -> Result<R, E> {
    let running = RUNNING_TARGET.with(Cell::get);
    if !running.is_null() {
        // SAFETY: set only while the running loop's callback, which lent it, is on the stack (`TargetGuard`).
        return f(&Opener::Running(unsafe { &*running }));
    }
    SESSION.with(|s| {
        let mut s = s.borrow_mut();
        if s.event_loop.is_none() {
            if s.made {
                return Err(E::from(OPEN_WHILE_RUNNING_ERROR.to_string()));
            }
            s.event_loop = Some(build_event_loop()?);
            s.made = true;
        }
        match s.event_loop.as_ref() {
            Some(el) => f(&Opener::Idle(el)),
            None => Err(E::from(OPEN_WHILE_RUNNING_ERROR.to_string())),
        }
    })
}

/// Add an open window to the session, so its events reach its queue.
pub(crate) fn register_window(window: &Arc<Window>, input: &Rc<RefCell<Input>>) {
    SESSION.with(|s| {
        let mut s = s.borrow_mut();
        s.windows.retain(|e| e.input.strong_count() > 0);
        s.windows.push(Entry { id: window.id(), window: window.clone(), input: Rc::downgrade(input) });
    });
}

/// Remove a closing window from the session (its queued events go with it).
pub(crate) fn unregister_window(id: WindowId) {
    // `try_with`: a window dropped while the thread ends may outlive the thread-local.
    let _ = SESSION.try_with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            s.windows.retain(|e| e.id != id && e.input.strong_count() > 0);
        }
    });
    remove_slot(id); // its frame callback (and a C callback's release) goes too
}

/// Take the event loop for a `run()` loop (give it back with [`return_event_loop`]).
pub(crate) fn take_event_loop() -> Result<EventLoop<()>, WindowError> {
    SESSION
        .with(|s| s.borrow_mut().event_loop.take())
        .ok_or_else(|| WindowError::display("the event loop is already running"))
}

pub(crate) fn return_event_loop(el: EventLoop<()>) {
    SESSION.with(|s| s.borrow_mut().event_loop = Some(el));
}

/// Pump the window system once without blocking, routing every event to its window's queue. Does nothing while a
/// `run()` loop holds the event loop (that loop routes the events itself).
pub(crate) fn pump_events() {
    SESSION.with(|s| {
        let mut s = s.borrow_mut();
        #[cfg(target_os = "macos")]
        {
            s.polled |= s.event_loop.is_some();
        }
        let Session { event_loop, windows, .. } = &mut *s;
        if let Some(el) = event_loop.as_mut() {
            let mut handler = Handler(|ev: Option<(WindowId, WindowEvent)>, _: &ActiveEventLoop| {
                if let Some((id, event)) = ev {
                    route(windows, id, &event);
                }
            });
            let _ = el.pump_app_events(Some(Duration::ZERO), &mut handler);
            for (id, evs) in missed_events(windows) {
                let input = windows.iter().find(|e| e.id == id).and_then(|e| e.input.upgrade());
                let Some(input) = input else { continue };
                let Ok(mut i) = input.try_borrow_mut() else { continue };
                evs.into_iter().for_each(|e| i.enqueue(e));
            }
        }
    });
    advance_modes();
}

/// Whether the window system drops what a window sends while no loop runs. On macOS a size or focus changed by a call
/// between two pumps is told at once, inside that call, and winit (0.30) keeps no event it cannot hand over. X11 and
/// Windows keep theirs, and there a window's state can be ahead of its events: looking would tell them twice.
const DROPS_EVENTS: bool = cfg!(target_os = "macos");

/// What the windows went through without an event since last asked, by window (see [`Input::missed`]). Asked between
/// pumps only: inside one, an event may still be on its way.
fn missed_events(windows: &[Entry]) -> Vec<(WindowId, Vec<InputEvent>)> {
    if !DROPS_EVENTS {
        return Vec::new();
    }
    windows
        .iter()
        .filter_map(|e| {
            let size = e.window.inner_size();
            let now = Told { size: (size.width, size.height), scale: e.window.scale_factor() };
            let ev = e.input.upgrade()?.try_borrow_mut().ok()?.missed(now, e.window.has_focus());
            (!ev.is_empty()).then_some((e.id, ev))
        })
        .collect()
}

/// Route an event for a window that a `run()` loop is not drawing to that window's queue.
pub(crate) fn route_event(id: WindowId, ev: &WindowEvent) {
    SESSION.with(|s| {
        if let Ok(s) = s.try_borrow() {
            route(&s.windows, id, ev);
        }
    });
}

fn route(windows: &[Entry], id: WindowId, ev: &WindowEvent) {
    let Some(input) = windows.iter().find(|e| e.id == id).and_then(|e| e.input.upgrade()) else { return };
    let evs = translated(windows, id, ev);
    let Ok(mut inp) = input.try_borrow_mut() else { return };
    evs.into_iter().for_each(|e| inp.enqueue(e));
}

/// What an event of an open window is to the program (nothing for a window that has just closed).
fn translated(windows: &[Entry], id: WindowId, ev: &WindowEvent) -> Vec<InputEvent> {
    let Some(entry) = windows.iter().find(|e| e.id == id) else { return Vec::new() };
    let Some(input) = entry.input.upgrade() else { return Vec::new() };
    let Ok(mut inp) = input.try_borrow_mut() else { return Vec::new() };
    inp.set_scale(entry.window.scale_factor());
    let size = entry.window.inner_size();
    let shown = inp.shown;
    inp.translate(ev, (size.width, size.height), shown)
}

/// Ends a polling session, for a `run()` loop to follow: on macOS winit counts one as a loop still running until it is
/// told to exit, which would close every open window. Returns the events that came meanwhile.
#[cfg(target_os = "macos")]
fn end_polling(el: &mut EventLoop<()>) -> Result<Vec<(WindowId, Vec<InputEvent>)>, String> {
    let mut came = Vec::new();
    if !SESSION.with(|s| std::mem::take(&mut s.borrow_mut().polled)) {
        return Ok(came);
    }
    let _unlisted = crate::platform::app::Unlisted::new().ok_or("the application's windows cannot be kept open")?;
    SESSION.with(|s| {
        let s = s.borrow();
        let mut leave = Handler(|ev: Option<(WindowId, WindowEvent)>, el: &ActiveEventLoop| {
            if let Some((id, ev)) = ev {
                came.push((id, translated(&s.windows, id, &ev)));
            }
            el.exit();
        });
        // The first ends it; a few more in case the system has the program wait in between.
        let ended = (0..16)
            .any(|_| matches!(el.pump_app_events(Some(Duration::from_millis(50)), &mut leave), PumpStatus::Exit(_)));
        ended.then_some(()).ok_or("the polling loop did not end")
    })?;
    Ok(came)
}

/// A window's next event: its queue first, else pump the window system once (filling every window's queue).
/// `shown` is the size of what the window shows (mouse positions are reported in its coordinates).
pub(crate) fn poll_input(input: &Rc<RefCell<Input>>, shown: (u32, u32)) -> Option<InputEvent> {
    let empty = {
        let mut inp = input.borrow_mut();
        inp.shown = shown;
        for e in inp.drag_end() {
            inp.enqueue(e);
        }
        inp.queue.is_empty()
    };
    if empty {
        pump_events();
    }
    let mut inp = input.borrow_mut();
    let e = inp.queue.pop_front()?;
    inp.deliver(&e);
    Some(e)
}

/// Starts dragging files out of a window (see [`Display::drag_files`]).
pub(crate) fn drag_files(
    w: &Window,
    input: &Rc<RefCell<Input>>,
    files: &[impl AsRef<std::path::Path>],
) -> Result<(), WindowError> {
    {
        let mut i = input.borrow_mut();
        for e in i.drag_end() {
            i.enqueue(e);
        }
        if i.drag.is_some() {
            return Err(WindowError::invalid("files are being dragged already"));
        }
        if i.state.buttons & 1 == 0 {
            return Err(WindowError::invalid("files are dragged while the primary button is held"));
        }
    }
    let slot = crate::platform::drag::start(w, files)?;
    input.borrow_mut().drag = Some(slot);
    Ok(())
}

/// The ends of drags since last asked, by window.
fn drag_ends() -> Vec<(WindowId, Vec<InputEvent>)> {
    SESSION.with(|s| {
        let Ok(s) = s.try_borrow() else { return Vec::new() };
        s.windows
            .iter()
            .filter_map(|e| {
                let ev = e.input.upgrade()?.try_borrow_mut().ok()?.drag_end();
                (!ev.is_empty()).then_some((e.id, ev))
            })
            .collect()
    })
}

/// How many events a window's queue holds before the oldest are dropped (a window nobody polls).
pub(crate) const QUEUE_CAP: usize = 4096;
/// From this many queued events on, mouse motion and size changes in a row are merged into one.
pub(crate) const QUEUE_MERGE_FROM: usize = 1024;
/// How many dropped or hovered paths a window keeps (by serial) for `drop_path`.
pub(crate) const DROP_KEEP: usize = 256;

/// A window's largest size on a side that has no maximum (logical pixels).
const NO_MAX: u32 = 1 << 16;

/// The minimum size to give the window system, if any (0 on a side means no limit there).
pub(crate) fn min_limit(m: (u32, u32)) -> Option<winit::dpi::LogicalSize<u32>> {
    (m != (0, 0)).then(|| winit::dpi::LogicalSize::new(m.0.max(1), m.1.max(1)))
}

/// The maximum size to give the window system, if any (0 on a side means no limit there).
pub(crate) fn max_limit(m: (u32, u32)) -> Option<winit::dpi::LogicalSize<u32>> {
    let side = |v: u32| if v == 0 { NO_MAX } else { v };
    (m != (0, 0)).then(|| winit::dpi::LogicalSize::new(side(m.0), side(m.1)))
}

pub(crate) fn create_window(el: &Opener<'_>, o: &WindowOptions, title: &str) -> Result<Arc<Window>, String> {
    let mut b = WindowAttributes::default()
        .with_title(title)
        .with_inner_size(winit::dpi::LogicalSize::new(o.width, o.height))
        .with_resizable(o.resizable != 0);
    if let Some(s) = min_limit((o.min_width, o.min_height)) {
        b = b.with_min_inner_size(s);
    }
    if let Some(s) = max_limit((o.max_width, o.max_height)) {
        b = b.with_max_inner_size(s);
    }
    match o.window_mode {
        // On macOS borderless is the instant kind (see `ModeTarget::Simple`), entered once the window exists.
        #[cfg(not(target_os = "macos"))]
        BK_WINDOW_BORDERLESS => b = b.with_fullscreen(Some(Fullscreen::Borderless(None))),
        BK_WINDOW_MAXIMIZED => b = b.with_maximized(true),
        _ => {}
    }
    let w = Arc::new(el.create(b).map_err(|e| e.to_string())?);
    #[cfg(target_os = "macos")]
    if o.window_mode == BK_WINDOW_BORDERLESS {
        let _ = mac::enter(&w, None);
    }
    Ok(w)
}

// ------------------------------------------------------------------ window modes and monitors (both windows)

/// The monitors, in the order the system lists them (numbered from 0).
fn monitors(w: &Window) -> Vec<MonitorHandle> {
    w.available_monitors().collect()
}

fn monitor(w: &Window, i: u32) -> Result<MonitorHandle, String> {
    monitors(w).into_iter().nth(i as usize).ok_or_else(|| NO_MONITOR_ERROR.to_string())
}

/// How many monitors there are.
pub(crate) fn monitor_count(w: &Window) -> u32 {
    monitors(w).len() as u32
}

/// The number of the monitor the window is on (mostly), if the system says.
pub(crate) fn current_monitor(w: &Window) -> Option<u32> {
    let cur = w.current_monitor()?;
    monitors(w).iter().position(|m| *m == cur).map(|i| i as u32)
}

pub(crate) fn monitor_info(w: &Window, i: u32) -> Result<MonitorInfo, WindowError> {
    let m = monitor(w, i)?;
    let (p, s) = (m.position(), m.size());
    Ok(MonitorInfo {
        x: p.x,
        y: p.y,
        width: s.width,
        height: s.height,
        refresh_millihertz: m.refresh_rate_millihertz().unwrap_or(0),
        scale: m.scale_factor(),
    })
}

pub(crate) fn monitor_name(w: &Window, i: u32) -> Result<String, WindowError> {
    Ok(monitor(w, i)?.name().unwrap_or_default())
}

/// Monitor `i`'s colour profile, as ICC bytes: `None` when the system has none for it.
pub(crate) fn monitor_profile(w: &Window, i: u32) -> Result<Option<Vec<u8>>, WindowError> {
    let m = monitor(w, i)?;
    let primary = w.primary_monitor().and_then(|p| monitors(w).iter().position(|m| *m == p));
    Ok(crate::platform::monitor::profile(&m, i as usize, primary))
}

/// The profile of the monitor the window is on, parsed.
pub(crate) fn current_profile(w: &Window) -> Result<Option<Profile>, WindowError> {
    let Some(b) = current_monitor(w).and_then(|i| monitor_profile(w, i).ok().flatten()) else { return Ok(None) };
    let e = |e: crate::imaging::ImagingError| {
        WindowError::new(crate::ErrorKind::Unsupported, format!("the monitor's colour profile: {}", e.message))
    };
    Profile::parse(&b).map(Some).map_err(e)
}

fn to_mode(v: &winit::monitor::VideoModeHandle) -> VideoMode {
    let s = v.size();
    VideoMode {
        width: s.width,
        height: s.height,
        bit_depth: v.bit_depth() as u32,
        refresh_millihertz: v.refresh_rate_millihertz(),
    }
}

/// A monitor's video modes, largest first (see [`sort_video_modes`]).
pub(crate) fn video_modes(w: &Window, i: u32) -> Result<Vec<VideoMode>, WindowError> {
    let mut v: Vec<VideoMode> = monitor(w, i)?.video_modes().map(|m| to_mode(&m)).collect();
    sort_video_modes(&mut v);
    Ok(v)
}

/// The window's mode as the system reports it now (the user may have changed it).
pub(crate) fn window_mode(w: &Window) -> u32 {
    #[cfg(target_os = "macos")]
    if mac::is_simple(w) {
        return BK_WINDOW_BORDERLESS;
    }
    match w.fullscreen() {
        Some(Fullscreen::Exclusive(_)) => BK_WINDOW_EXCLUSIVE,
        Some(Fullscreen::Borderless(_)) => BK_WINDOW_BORDERLESS,
        None if w.is_maximized() => BK_WINDOW_MAXIMIZED,
        None => BK_WINDOW_WINDOWED,
    }
}

/// How long a window must go without resizing before a mode change counts as done.
pub(crate) const MODE_QUIET: Duration = Duration::from_millis(250);
/// The least time a change into or out of fullscreen counts as under way: the system may animate it, and changes
/// asked for during the animation would be lost.
pub(crate) const MODE_HOLD: Duration = Duration::from_secs(1);
/// The longest a mode change counts as under way (a window system that ignores it, or a change that resizes nothing).
pub(crate) const MODE_TIMEOUT: Duration = Duration::from_secs(3);
/// How many times the mode asked for last is given again when the window settles in another mode (leaving
/// fullscreen, macOS can put back the maximized state the window had before it).
pub(crate) const MODE_RETRIES: u32 = 2;
/// The longest a change into or out of native (system-animated) fullscreen counts as under way while the window has
/// not reached it (see [`Arrive`]): macOS can take seconds, and reports the new mode before the window gets there.
pub(crate) const NATIVE_TIMEOUT: Duration = Duration::from_secs(8);

/// Whether a window of `size` covers a monitor of `mon` (both in physical pixels) as native fullscreen does: the
/// width within 2 px, the height between 90 % of the monitor's (fullscreen sits below a camera notch) and 2 px more.
pub(crate) fn fits_monitor(size: (u32, u32), mon: (u32, u32)) -> bool {
    let (w, h) = (u64::from(size.0), u64::from(size.1));
    let (mw, mh) = (u64::from(mon.0), u64::from(mon.1));
    w.abs_diff(mw) <= 2 && h * 10 >= mh * 9 && h <= mh + 2
}

/// Where a native fullscreen change ends: entering it (the `BK_WINDOW_*` mode, at the monitor's size) or leaving it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Arrive {
    Enter(u32),
    Leave,
}

/// What a window shows now, to tell whether a native fullscreen change has reached its end (see [`Arrive`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    /// In native fullscreen.
    pub(crate) native: bool,
    /// The `BK_WINDOW_*` mode it reports.
    pub(crate) mode: u32,
    /// Its size in physical pixels.
    pub(crate) size: (u32, u32),
    /// Its monitor's size in physical pixels, if known.
    pub(crate) monitor: Option<(u32, u32)>,
}

impl Arrive {
    /// Whether the window shown by `l` is where this change ends. Readings during a transition (the new mode at the
    /// old size, or a size larger than the monitor) do not count.
    pub(crate) fn reached(self, l: &Look) -> bool {
        match self {
            Arrive::Enter(mode) => l.native && l.mode == mode && l.monitor.is_some_and(|m| fits_monitor(l.size, m)),
            Arrive::Leave => !l.native,
        }
    }
}

/// What a mode change gives the window system: a window with a frame (maximized or not) or fullscreen.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ModeTarget {
    Windowed {
        maximized: bool,
    },
    Full(Fullscreen),
    /// macOS borderless: the window covers its monitor on the current desktop, menu bar and dock hidden, with no
    /// animation and no transition the system can refuse. The monitor, if given, is the one to move the window onto first.
    #[cfg(target_os = "macos")]
    Simple(Option<MonitorHandle>),
}

/// What borderless fullscreen on `mon` gives the window system.
#[cfg(target_os = "macos")]
fn borderless_target(mon: Option<MonitorHandle>) -> ModeTarget {
    ModeTarget::Simple(mon)
}

/// What borderless fullscreen on `mon` gives the window system.
#[cfg(not(target_os = "macos"))]
fn borderless_target(mon: Option<MonitorHandle>) -> ModeTarget {
    ModeTarget::Full(Fullscreen::Borderless(mon))
}

/// The least time between native (system-animated) fullscreen changes of any of the program's windows before a new
/// native entry is given to macOS (see [`native_gate_open`]).
pub(crate) const NATIVE_GAP: Duration = Duration::from_secs(1);

/// Whether a native fullscreen entry may be given to the window system now: no native change of any window is under
/// way (`busy`) and `NATIVE_GAP` has passed since the last one started or ended (`last`, which may lie ahead).
pub(crate) fn native_gate_open(now: Instant, busy: bool, last: Option<Instant>) -> bool {
    !busy && last.is_none_or(|t| t <= now && now.duration_since(t) >= NATIVE_GAP)
}

thread_local! {
    // When a window closed in native fullscreen, plus MODE_HOLD (its exit animation): counts as a native change.
    static CLOSED_NATIVE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Whether any window has a native fullscreen change under way, and when the last one started or ended.
fn native_state() -> (bool, Option<Instant>) {
    let mut busy = false;
    let mut last = CLOSED_NATIVE.try_with(|c| c.get()).ok().flatten();
    let _ = SESSION.try_with(|s| {
        if let Ok(s) = s.try_borrow() {
            for e in &s.windows {
                if let Some(input) = e.input.upgrade() {
                    if let Ok(i) = input.try_borrow() {
                        busy |= i.modes.native_busy();
                        last = last.max(i.modes.native_mark());
                    }
                }
            }
        }
    });
    (busy, last)
}

/// The program's windows that are in simple fullscreen, in the order they entered it: `id` enters (again).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn simple_push<T: PartialEq + Copy>(stack: &mut Vec<T>, id: T) {
    stack.retain(|x| *x != id);
    stack.push(id);
}

/// `id` leaves simple fullscreen: it is removed and the windows that entered after it are returned, in entry order.
/// Each window restores the menu-bar and dock setting it saw when it entered, so those must leave first (latest
/// first) and enter again after `id` has left; they stay at the end of the stack in the same order.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn simple_remove<T: PartialEq + Copy>(stack: &mut Vec<T>, id: T) -> Vec<T> {
    let Some(i) = stack.iter().position(|x| *x == id) else { return Vec::new() };
    let later = stack.split_off(i + 1);
    stack.pop();
    stack.extend(later.iter().copied());
    later
}

/// macOS simple fullscreen (borderless). The macOS-only calls are kept here, small, against winit 0.30's
/// `WindowExtMacOS`.
#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use winit::platform::macos::WindowExtMacOS;

    /// The window could not be put on the monitor asked for (simple fullscreen covers the window's own monitor).
    pub(super) const MONITOR_MOVE_ERROR: &str = "the window could not be moved onto that monitor";

    thread_local! {
        static STACK: RefCell<Vec<WindowId>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn is_simple(w: &Window) -> bool {
        w.simple_fullscreen()
    }

    /// One of the program's windows and its state.
    type Found = (Arc<Window>, Option<Rc<RefCell<Input>>>);

    fn find(id: WindowId) -> Option<Found> {
        SESSION
            .try_with(|s| {
                s.try_borrow()
                    .ok()
                    .and_then(|s| s.windows.iter().find(|e| e.id == id).map(|e| (e.window.clone(), e.input.upgrade())))
            })
            .ok()
            .flatten()
    }

    /// Put `w` in simple fullscreen, on `mon` if given (moving it there first).
    pub(super) fn enter(w: &Window, mon: Option<&MonitorHandle>) -> Result<(), String> {
        if w.simple_fullscreen() {
            if mon.is_none() || w.current_monitor().as_ref() == mon {
                return Ok(());
            }
            leave(w);
        }
        if let Some(m) = mon {
            if w.current_monitor().as_ref() != Some(m) {
                let p = m.position();
                w.set_outer_position(winit::dpi::PhysicalPosition::new(p.x + 64, p.y + 64));
                if w.current_monitor().as_ref() != Some(m) {
                    return Err(MONITOR_MOVE_ERROR.to_string());
                }
            }
        }
        if w.set_simple_fullscreen(true) {
            let _ = STACK.try_with(|s| simple_push(&mut s.borrow_mut(), w.id()));
        }
        Ok(())
    }

    /// Take `w` out of simple fullscreen, re-stacking the windows that entered after it.
    pub(super) fn leave(w: &Window) {
        if !w.simple_fullscreen() {
            return;
        }
        let later = STACK.try_with(|s| simple_remove(&mut s.borrow_mut(), w.id())).unwrap_or_default();
        let others: Vec<_> = later.into_iter().filter_map(find).collect();
        for (o, _) in others.iter().rev() {
            o.set_simple_fullscreen(false);
        }
        w.set_simple_fullscreen(false);
        for (o, input) in &others {
            o.set_simple_fullscreen(true);
            if let Some(Ok(mut i)) = input.as_ref().map(|i| i.try_borrow_mut()) {
                i.modes.restacked(Instant::now());
            }
        }
    }
}

/// A window is closing: leave simple fullscreen (macOS restores the menu bar and dock), and count closing in native
/// fullscreen as a native change (its exit animation) for the app-wide hold.
pub(crate) fn window_closing(w: &Window) {
    if w.fullscreen().is_some() {
        let _ = CLOSED_NATIVE.try_with(|c| c.set(Some(Instant::now() + MODE_HOLD)));
    }
    #[cfg(target_os = "macos")]
    mac::leave(w);
}

/// A mode change: what to give the window system and the `BK_WINDOW_*` mode the window reports once it is done.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ModeReq<R> {
    pub(crate) target: R,
    pub(crate) mode: u32,
}

/// A mode change given to the window system, not yet done (`target` is `None` for a window put back into
/// fullscreen by brightkiln itself, see [`ModeChanger::restacked`]).
struct Flight<R> {
    target: Option<R>,
    started: Instant,
    resized: Option<Instant>,
    hold: bool,
    // Where a native change ends (macOS), and since when the window has been there.
    expect: Option<Arrive>,
    arrived: Option<Instant>,
}

/// A window's mode changes. A change asked for while an earlier one is under way (a fullscreen animation, say) is
/// held and given to the window system once the window has settled, so the window always ends in the mode asked for
/// last. A change is done when the window has resized and then been quiet for `MODE_QUIET` (and, into or out of
/// fullscreen, `MODE_HOLD` has passed since it started), or after `MODE_TIMEOUT` in any case. If the window then
/// reports another mode than the one asked for last, that one is given again, up to `MODE_RETRIES` times.
pub(crate) struct ModeChanger<R> {
    flight: Option<Flight<R>>,
    pending: Option<ModeReq<R>>,
    // The change asked for last, until the window has settled in its mode (or the retries are used up).
    want: Option<ModeReq<R>>,
    retries: u32,
    // When this window's last system-animated (native) fullscreen change started or ended.
    native_mark: Option<Instant>,
    // Whether the window was in native fullscreen when last looked at (to notice changes the user made).
    seen_native: Option<bool>,
    // The window's size when last looked at: a change counts as a resize even if its event never arrives (macOS
    // drops events a window sends between two pumps of a polling loop, such as the resize of instant fullscreen).
    seen_size: Option<(u32, u32)>,
}

impl<R: PartialEq + Clone> ModeChanger<R> {
    pub(crate) fn new() -> Self {
        Self {
            flight: None,
            pending: None,
            want: None,
            retries: 0,
            native_mark: None,
            seen_native: None,
            seen_size: None,
        }
    }

    /// A change asked for: returned to be applied now, or held (`None`) while an earlier one is under way. Only the
    /// last held change is kept, and one asking for what the change under way gives replaces nothing.
    pub(crate) fn request(&mut self, req: ModeReq<R>) -> Option<ModeReq<R>> {
        self.want = Some(req.clone());
        self.retries = 0;
        match &self.flight {
            None => {
                self.pending = None;
                Some(req)
            }
            Some(f) => {
                self.pending = if f.target.as_ref() == Some(&req.target) { None } else { Some(req) };
                None
            }
        }
    }

    /// [`applied_hold`](Self::applied_hold) with the hold of a window system that animates every fullscreen change.
    #[cfg(test)]
    pub(crate) fn applied(&mut self, req: ModeReq<R>, before: u32, now: Instant) {
        let full = |m: u32| m == BK_WINDOW_BORDERLESS || m == BK_WINDOW_EXCLUSIVE;
        let hold = full(before) || full(req.mode);
        self.applied_hold(req, before, hold, now);
    }

    /// `req` is about to be given to a window that reports the mode `before`; `hold` when the system animates the
    /// change (into or out of native fullscreen), so it counts as under way for at least `MODE_HOLD`. A change to the
    /// mode the window is already in is not waited for.
    pub(crate) fn applied_hold(&mut self, req: ModeReq<R>, before: u32, hold: bool, now: Instant) {
        if before == req.mode {
            self.flight = None;
            self.want = None;
            return;
        }
        if hold {
            self.native_mark = Some(now);
        }
        self.flight =
            Some(Flight { target: Some(req.target), started: now, resized: None, hold, expect: None, arrived: None });
    }

    /// Hold `req` to be given once the change under way is done, unless a newer change is already held: the second
    /// step of a change made in two, or a change waiting for another window's fullscreen change.
    pub(crate) fn defer(&mut self, req: ModeReq<R>) {
        if self.pending.is_none() {
            self.pending = Some(req);
        }
    }

    /// A change given to the window system failed at once: nothing is under way or wanted any more.
    pub(crate) fn failed(&mut self) {
        self.flight = None;
        self.pending = None;
        self.want = None;
    }

    /// brightkiln took the window out of fullscreen and put it back (see `mac::leave`): it resizes twice, so it
    /// counts as changing until it has been quiet. Nothing changes when a change is already under way.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn restacked(&mut self, now: Instant) {
        if self.flight.is_none() {
            self.flight =
                Some(Flight { target: None, started: now, resized: None, hold: false, expect: None, arrived: None });
        }
    }

    /// The change under way is native and ends at `a`: it is done only once the window has got there (see
    /// [`look`](Self::look)) and stayed for `MODE_QUIET`, or after `NATIVE_TIMEOUT`.
    pub(crate) fn expect(&mut self, a: Arrive) {
        if let Some(f) = &mut self.flight {
            f.expect = Some(a);
            f.arrived = None;
        }
    }

    /// Whether the change under way waits for the window to reach its end (see [`expect`](Self::expect)).
    pub(crate) fn expecting(&self) -> bool {
        self.flight.as_ref().is_some_and(|f| f.expect.is_some())
    }

    /// The window shows `l` now: note when it reached the end of the change under way (and forget it if it left).
    pub(crate) fn look(&mut self, now: Instant, l: &Look) {
        if let Some(f) = &mut self.flight {
            if let Some(a) = f.expect {
                if !a.reached(l) {
                    f.arrived = None;
                } else if f.arrived.is_none() {
                    f.arrived = Some(now);
                }
            }
        }
    }

    /// The window's size is `size` now: a change since it was last looked at counts as a resize.
    pub(crate) fn size(&mut self, now: Instant, size: (u32, u32)) {
        if self.seen_size.is_some_and(|was| was != size) {
            self.resized(now);
        }
        self.seen_size = Some(size);
    }

    /// Whether a system-animated (native) fullscreen change is under way.
    pub(crate) fn native_busy(&self) -> bool {
        self.flight.as_ref().is_some_and(|f| f.hold)
    }

    /// When the last native fullscreen change started or ended, if any.
    pub(crate) fn native_mark(&self) -> Option<Instant> {
        self.native_mark
    }

    /// The window is (`native`) or is not in native fullscreen now. A change nobody asked for through brightkiln
    /// (the green title-bar button on macOS) counts as a native change starting now.
    pub(crate) fn observe(&mut self, native: bool, now: Instant) {
        if self.seen_native.is_some_and(|was| was != native) && !self.native_busy() {
            self.native_mark = Some(now);
        }
        self.seen_native = Some(native);
    }

    /// The window has resized.
    pub(crate) fn resized(&mut self, now: Instant) {
        if let Some(f) = &mut self.flight {
            f.resized = Some(now);
        }
    }

    /// The change to apply now, if the change under way is done: the held one, or the one asked for last again when
    /// the window reports another mode (`reported`).
    pub(crate) fn poll(&mut self, now: Instant, reported: u32) -> Option<ModeReq<R>> {
        if let Some(f) = &self.flight {
            let since = now.saturating_duration_since(f.started);
            let quiet_since = |t: Instant| now.saturating_duration_since(t) >= MODE_QUIET;
            let done = match f.expect {
                // Native: there for MODE_QUIET, no resize for MODE_QUIET, MODE_HOLD since it started.
                Some(_) => {
                    let there = f.arrived.is_some_and(quiet_since) && f.resized.is_none_or(quiet_since);
                    (there && since >= MODE_HOLD) || since >= NATIVE_TIMEOUT
                }
                None => {
                    let quiet = f.resized.is_some_and(quiet_since);
                    (quiet && (!f.hold || since >= MODE_HOLD)) || since >= MODE_TIMEOUT
                }
            };
            if !done {
                return None;
            }
            if f.hold {
                self.native_mark = Some(now);
            }
            self.flight = None;
        }
        if let Some(p) = self.pending.take() {
            return Some(p);
        }
        let w = self.want.as_ref()?;
        if reported == w.mode || self.retries >= MODE_RETRIES {
            self.want = None;
            return None;
        }
        self.retries += 1;
        Some(w.clone())
    }

    /// Whether a change is under way, held, or not yet seen through.
    pub(crate) fn changing(&self) -> bool {
        self.flight.is_some() || self.pending.is_some() || self.want.is_some()
    }
}

/// Check a mode change and work out what to give the window system. `monitor` (borderless and exclusive) is a
/// monitor number, `None` for the window's own monitor; exclusive fullscreen needs one of that monitor's video modes.
fn resolve_mode(
    w: &Window,
    mode: u32,
    monitor_no: Option<u32>,
    video: Option<&VideoMode>,
) -> Result<ModeReq<ModeTarget>, String> {
    check_window_mode(mode).map_err(|e| e.message)?;
    let mon = match monitor_no {
        Some(i) => Some(monitor(w, i)?),
        None => None,
    };
    let target = match mode {
        BK_WINDOW_WINDOWED | BK_WINDOW_MAXIMIZED => ModeTarget::Windowed { maximized: mode == BK_WINDOW_MAXIMIZED },
        BK_WINDOW_BORDERLESS => borderless_target(mon),
        _ => {
            let want = video.ok_or(NEED_VIDEO_MODE_ERROR)?;
            let mon = mon.or_else(|| w.current_monitor()).ok_or(NO_MONITOR_ERROR)?;
            let found = mon.video_modes().find(|m| to_mode(m) == *want).ok_or(UNKNOWN_VIDEO_MODE_ERROR)?;
            ModeTarget::Full(Fullscreen::Exclusive(found))
        }
    };
    Ok(ModeReq { target, mode })
}

/// Give `t` to the window system. `Ok(true)` when only the first of two steps was taken (macOS: leaving native
/// fullscreen before borderless), so the change must be given again once the window has settled.
fn apply_mode(w: &Window, t: &ModeTarget) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        if let ModeTarget::Simple(mon) = t {
            if w.fullscreen().is_some() {
                w.set_fullscreen(None);
                return Ok(true);
            }
            mac::enter(w, mon.as_ref())?;
            return Ok(false);
        }
        mac::leave(w); // winit ignores other mode changes while a window is in simple fullscreen
    }
    match t {
        ModeTarget::Windowed { maximized } => {
            w.set_fullscreen(None);
            w.set_maximized(*maximized);
        }
        ModeTarget::Full(f) => w.set_fullscreen(Some(f.clone())),
        #[cfg(target_os = "macos")]
        ModeTarget::Simple(_) => {}
    }
    Ok(false)
}

/// Whether native fullscreen entries wait for every window's earlier native changes (see [`native_gate_open`]).
const NATIVE_GATE: bool = cfg!(target_os = "macos");

/// Give a mode change to the window system, noting it first (the system may deliver events while it works). On
/// macOS a native fullscreen entry is held while any window's native change is under way or ended less than
/// `NATIVE_GAP` ago.
fn start_mode(w: &Window, input: &RefCell<Input>, req: ModeReq<ModeTarget>) -> Result<(), String> {
    let target = req.target.clone();
    let entry = matches!(target, ModeTarget::Full(_));
    if NATIVE_GATE && entry {
        let (busy, last) = native_state();
        if !native_gate_open(Instant::now(), busy, last) {
            if let Ok(mut inp) = input.try_borrow_mut() {
                inp.modes.defer(req);
            }
            return Ok(());
        }
    }
    let hold = w.fullscreen().is_some() || entry;
    let mut before = window_mode(w);
    if hold && !entry && before == req.mode {
        // macOS: a window put in native borderless fullscreen by the user, asked for (simple) borderless. Leaving
        // native fullscreen must be waited for before the second step, although the mode reads the same now.
        before = u32::MAX;
    }
    let size = |w: &Window| (w.inner_size().width, w.inner_size().height);
    if let Ok(mut inp) = input.try_borrow_mut() {
        inp.modes.size(Instant::now(), size(w)); // the size before, so a change made at once is noticed below
        inp.modes.applied_hold(req.clone(), before, hold, Instant::now());
        if NATIVE_GATE && hold {
            // macOS reports a native change before the window gets there: wait for it to arrive.
            inp.modes.expect(if entry { Arrive::Enter(req.mode) } else { Arrive::Leave });
        }
    }
    match apply_mode(w, &target) {
        Ok(two_step) => {
            if let Ok(mut inp) = input.try_borrow_mut() {
                inp.modes.size(Instant::now(), size(w));
                if two_step {
                    inp.modes.defer(req);
                }
            }
            Ok(())
        }
        Err(e) => {
            if let Ok(mut inp) = input.try_borrow_mut() {
                inp.modes.failed();
            }
            Err(e)
        }
    }
}

/// Put the window in `mode`. `monitor` (borderless and exclusive) is a monitor number, `None` for the window's own
/// monitor; exclusive fullscreen needs one of that monitor's video modes. Asked for while an earlier change is under
/// way, the change is held until the window has settled (see [`ModeChanger`]).
pub(crate) fn set_window_mode(
    w: &Window,
    input: &RefCell<Input>,
    mode: u32,
    monitor_no: Option<u32>,
    video: Option<&VideoMode>,
) -> Result<(), String> {
    let req = resolve_mode(w, mode, monitor_no, video)?;
    let now = input.borrow_mut().modes.request(req);
    match now {
        Some(req) => start_mode(w, input, req),
        None => Ok(()),
    }
}

/// Whether a mode change is under way or held for the window.
pub(crate) fn mode_changing(input: &RefCell<Input>) -> bool {
    input.try_borrow().is_ok_and(|i| i.modes.changing())
}

/// Give every window whose mode change is done its held change, if any.
pub(crate) fn advance_modes() {
    type Due = (Arc<Window>, Rc<RefCell<Input>>, ModeReq<ModeTarget>);
    let due: Vec<Due> = SESSION.with(|s| {
        let Ok(s) = s.try_borrow() else { return Vec::new() };
        s.windows
            .iter()
            .filter_map(|e| {
                let input = e.input.upgrade()?;
                let mut inp = input.try_borrow_mut().ok()?;
                let now = Instant::now();
                inp.modes.observe(e.window.fullscreen().is_some(), now);
                let sz = e.window.inner_size();
                inp.modes.size(now, (sz.width, sz.height));
                let mode = window_mode(&e.window);
                if inp.modes.expecting() {
                    let monitor = e.window.current_monitor().map(|m| (m.size().width, m.size().height));
                    let native = e.window.fullscreen().is_some();
                    inp.modes.look(now, &Look { native, mode, size: (sz.width, sz.height), monitor });
                }
                let req = inp.modes.poll(now, mode)?;
                drop(inp);
                Some((e.window.clone(), input, req))
            })
            .collect()
    });
    for (w, input, req) in due {
        let _ = start_mode(&w, &input, req); // a held change that fails now has no caller to tell
    }
}

/// What the program has been shown so far: the answers to "is this key down?" and "where is the pointer?".
/// It changes when an event is *delivered* to the program, so it always agrees with the events it has seen.
#[derive(Default)]
struct InputState {
    keys: HashSet<i32>,
    buttons: u32,
    mods: u32,
    pos: (i32, i32),
    focused: bool,
    inside: bool,
}

/// A snapshot of the pointer and modifiers, as of the last event the program was given.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerState {
    /// Pointer x.
    pub x: i32,
    /// Pointer y.
    pub y: i32,
    /// Bit `n - 1` is set while mouse button `n` is held (1 left, 2 middle, 3 right, ...).
    pub buttons: u32,
    /// Modifier keys held (`BK_MOD_*`).
    pub mods: u32,
    /// True while the window has keyboard focus.
    pub focused: bool,
    /// The pointer is over the window.
    pub inside: bool,
}

impl PointerState {
    /// The modifier keys held: `mods` as [`Mods`].
    pub fn modifiers(&self) -> Mods {
        Mods::known(self.mods)
    }
}

fn button_bit(button: i32) -> u32 {
    if (1..=32).contains(&button) {
        1 << (button - 1)
    } else {
        0
    }
}

fn mods_from(state: ModifiersState) -> u32 {
    let mut m = 0;
    for (flag, bit) in [
        (ModifiersState::SHIFT, BK_MOD_SHIFT),
        (ModifiersState::CONTROL, BK_MOD_CTRL),
        (ModifiersState::ALT, BK_MOD_ALT),
        (ModifiersState::SUPER, BK_MOD_SUPER),
    ] {
        if state.contains(flag) {
            m |= bit;
        }
    }
    m
}

/// The modifier bit a modifier key controls (0 for other keys).
fn modifier_bit(key: i32) -> u32 {
    match key {
        keys::BK_K_LSHIFT | keys::BK_K_RSHIFT => BK_MOD_SHIFT,
        keys::BK_K_LCTRL | keys::BK_K_RCTRL => BK_MOD_CTRL,
        keys::BK_K_LALT | keys::BK_K_RALT => BK_MOD_ALT,
        keys::BK_K_LSUPER | keys::BK_K_RSUPER => BK_MOD_SUPER,
        _ => 0,
    }
}

/// Window pixels -> the coordinates of the thing being shown (framebuffer or canvas).
fn to_logical(pos: (f64, f64), phys: (u32, u32), logical: (u32, u32)) -> (i32, i32) {
    let x = pos.0 * logical.0 as f64 / (phys.0.max(1) as f64);
    let y = pos.1 * logical.1 as f64 / (phys.1.max(1) as f64);
    (x.floor() as i32, y.floor() as i32)
}

/// A window's size in physical pixels and its scale factor, as its events have told them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Told {
    pub(crate) size: (u32, u32),
    pub(crate) scale: f64,
}

/// Translates OS events into [`InputEvent`]s and keeps the input state.
pub(crate) struct Input {
    queue: VecDeque<InputEvent>,
    // What the OS has told us so far (used to fill in events as they are translated).
    mouse: (f64, f64), // physical pixels
    last_pos: Option<(i32, i32)>,
    mods: u32,
    held_mod_keys: HashSet<i32>,
    repeat_keys: bool,
    // `Some(high_dpi)` when the surface follows the window's size (see `BK_SURFACE_FOLLOW`).
    follow: Option<bool>,
    // The window's scale factor, as last seen.
    scale: f64,
    // The largest side a following surface may have (a GPU canvas is limited by the device).
    max_side: u32,
    // What the program has been shown (the answers to state queries).
    state: InputState,
    // The window's id (stamped on every event) and the size of what it shows (surface or canvas).
    id: u32,
    pub(crate) shown: (u32, u32),
    // The cursor shape shown over the window (BK_CURSOR_*).
    cursor: u32,
    // The last DROP_KEEP dropped or hovered paths, by serial, and the last serial given.
    drops: VecDeque<(u32, std::path::PathBuf)>,
    drop_serial: u32,
    // The kind of the file event translated last (BK_EV_DROPFILE / BK_EV_DROPHOVER, 0 after any other event) and
    // its place in its drop.
    batch: (u32, i32),
    // A drag of files out of the window, until its end is told.
    drag: Option<std::sync::Arc<crate::platform::drag::Slot>>,
    // Mode changes under way or held.
    pub(crate) modes: ModeChanger<ModeTarget>,
    // The size and scale at the last size event, what that event said, and the focus last told (see `missed`).
    told: Option<Told>,
    told_resized: Option<[i32; 4]>,
    told_focus: bool,
    // After `missed`, the system may still say again what the focus event said: that is not told twice.
    looked_focus: bool,
}

impl Input {
    pub(crate) fn new() -> Self {
        Self {
            queue: VecDeque::new(),
            mouse: (0.0, 0.0),
            last_pos: None,
            mods: 0,
            held_mod_keys: HashSet::new(),
            repeat_keys: false,
            follow: None,
            scale: 1.0,
            max_side: u32::MAX,
            state: InputState::default(),
            id: 0,
            shown: (1, 1),
            cursor: BK_CURSOR_ARROW,
            drops: VecDeque::new(),
            drop_serial: 0,
            batch: (0, 0),
            drag: None,
            modes: ModeChanger::new(),
            told: None,
            told_resized: None,
            told_focus: false,
            looked_focus: false,
        }
    }

    /// The window's id, stamped on every event it gives.
    pub(crate) fn set_id(&mut self, id: u32) {
        self.id = id;
    }

    pub(crate) fn id(&self) -> u32 {
        self.id
    }

    /// Queue an event for the program. A backlog (a window nobody polls) is kept in bounds: from
    /// `QUEUE_MERGE_FROM` events on, motion and size changes in a row merge into one; beyond `QUEUE_CAP` the oldest
    /// event is dropped, but first applied to the input state, so held keys and buttons, the pointer and the focus
    /// stay right. `BK_EV_QUIT`, `BK_EV_RESIZED` (a following surface takes its size from it), `BK_EV_DROPFILE`
    /// and `BK_EV_DRAGEND` (they cannot be had again) are never dropped.
    pub(crate) fn enqueue(&mut self, e: InputEvent) {
        if self.queue.len() >= QUEUE_MERGE_FROM {
            if let Some(last) = self.queue.back_mut() {
                if last.kind == e.kind && last.mods == e.mods && last.window == e.window {
                    if e.kind == BK_EV_MOUSEMOTION {
                        (last.a, last.b) = (e.a, e.b);
                        last.c = last.c.saturating_add(e.c);
                        last.d = last.d.saturating_add(e.d);
                        return;
                    }
                    if e.kind == BK_EV_RESIZED {
                        *last = e;
                        return;
                    }
                }
            }
        }
        self.queue.push_back(e);
        while self.queue.len() > QUEUE_CAP {
            let Some(i) = self
                .queue
                .iter()
                .position(|q| !matches!(q.kind, BK_EV_QUIT | BK_EV_RESIZED | BK_EV_DROPFILE | BK_EV_DRAGEND))
            else {
                break;
            };
            if let Some(old) = self.queue.remove(i) {
                self.deliver(&old);
            }
        }
    }

    /// How many events are waiting.
    #[cfg(test)]
    pub(crate) fn queued(&self) -> usize {
        self.queue.len()
    }

    /// Take the next waiting event, recording that the program has been given it.
    #[cfg(test)]
    pub(crate) fn next(&mut self) -> Option<InputEvent> {
        let e = self.queue.pop_front()?;
        self.deliver(&e);
        Some(e)
    }

    /// Report auto-repeating key presses as repeated `BK_EV_KEYDOWN` events (off by default).
    pub(crate) fn set_repeat(&mut self, on: bool) {
        self.repeat_keys = on;
    }

    /// Make `BK_EV_RESIZED` events and mouse positions follow the window's size (`Some(high_dpi)`) or not (`None`).
    pub(crate) fn set_follow(&mut self, follow: Option<bool>) {
        self.follow = follow;
    }

    /// The largest side a following surface may have: beyond it, the surface keeps its size.
    #[cfg(any(feature = "gpu", test))]
    pub(crate) fn set_max_side(&mut self, side: u32) {
        self.max_side = side;
    }

    /// The size a following surface takes for a window `phys` pixels large, if it follows and can take one.
    pub(crate) fn follow_of(&self, phys: (u32, u32)) -> Option<(u32, u32)> {
        let hd = self.follow?;
        follow_size(phys, self.scale, hd).filter(|&(w, h)| w <= self.max_side && h <= self.max_side)
    }

    /// The window's scale factor (screen pixels per logical pixel).
    pub(crate) fn set_scale(&mut self, scale: f64) {
        self.scale = scale;
    }

    /// Queue an event as if the window system had sent it.
    pub(crate) fn push(&mut self, mut e: InputEvent) {
        e.window = self.id;
        self.enqueue(e);
    }

    /// The size mouse positions are reported in: a following surface's size for a window `phys` pixels large, else
    /// `logical` (the size of what is shown, scaled to the window).
    fn target(&self, phys: (u32, u32), logical: (u32, u32)) -> (u32, u32) {
        self.follow_of(phys).unwrap_or(logical)
    }

    /// The `BK_EV_RESIZED` event for a window `phys` pixels large (none for a following surface while the window
    /// has no area: the surface keeps its size).
    pub(crate) fn resized(&self, phys: (u32, u32)) -> Option<InputEvent> {
        let (a, b) = match self.follow {
            Some(_) => self.follow_of(phys)?,
            None => phys,
        };
        let (lw, lh) = logical_size(phys, self.scale);
        let mut e = InputEvent::new(BK_EV_RESIZED, a as i32, b as i32, lw as i32, lh as i32, self.mods);
        e.fx = self.scale as f32;
        e.window = self.id;
        Some(e)
    }

    pub(crate) fn key_down(&self, key: i32) -> bool {
        self.state.keys.contains(&key)
    }

    /// The keys currently held, in code order.
    pub(crate) fn pressed_keys(&self) -> Vec<i32> {
        let mut v: Vec<i32> = self.state.keys.iter().copied().collect();
        v.sort_unstable();
        v
    }

    pub(crate) fn pointer(&self) -> PointerState {
        let s = &self.state;
        PointerState { x: s.pos.0, y: s.pos.1, buttons: s.buttons, mods: s.mods, focused: s.focused, inside: s.inside }
    }

    /// Record that the program has been given `e`, updating what the state queries answer.
    pub(crate) fn deliver(&mut self, e: &InputEvent) {
        let s = &mut self.state;
        s.mods = e.mods;
        match e.kind {
            BK_EV_KEYDOWN if e.a != 0 => {
                s.keys.insert(e.a);
            }
            BK_EV_KEYUP => {
                s.keys.remove(&e.a);
            }
            BK_EV_MOUSEMOTION => {
                s.pos = (e.a, e.b);
                s.inside = true;
            }
            BK_EV_MOUSEDOWN => {
                s.buttons |= button_bit(e.a);
                s.pos = (e.b, e.c);
            }
            BK_EV_MOUSEUP => {
                s.buttons &= !button_bit(e.a);
                s.pos = (e.b, e.c);
            }
            BK_EV_MOUSEWHEEL | BK_EV_MOUSEENTER => {
                s.pos = (e.a, e.b);
                s.inside = true;
            }
            BK_EV_MOUSELEAVE => s.inside = false,
            BK_EV_FOCUSGAINED => s.focused = true,
            BK_EV_FOCUSLOST => {
                // key-up and button-up events will not arrive while another window has the focus
                s.focused = false;
                s.keys.clear();
                s.buttons = 0;
            }
            _ => {}
        }
    }

    /// The `InputEvent`s for a window event (none if it is not one we report; a key press can give two:
    /// the key and the text it types). `phys` is the window's size in pixels.
    pub(crate) fn translate(&mut self, ev: &WindowEvent, phys: (u32, u32), logical: (u32, u32)) -> Vec<InputEvent> {
        if matches!(ev, WindowEvent::Resized(_)) {
            self.modes.resized(Instant::now());
        }
        let mut v = self.translate_event(ev, phys, logical);
        for e in &mut v {
            e.window = self.id;
        }
        match ev {
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.size_told(&mut v, phys);
            }
            WindowEvent::Focused(gained) => {
                if std::mem::take(&mut self.looked_focus) && self.told_focus == *gained {
                    v.clear();
                }
                self.told_focus = *gained;
            }
            _ => {}
        }
        v
    }

    /// `v` is what a size event, or a change of scale, says of a window `phys` pixels large: notes it, or empties `v` if it
    /// was said already. Systems repeat themselves: after `missed`, after a change of scale (a new window's on a Retina screen,
    /// say), and Windows for a window that got its size while it was being made.
    fn size_told(&mut self, v: &mut Vec<InputEvent>, phys: (u32, u32)) {
        let now = Some(Told { size: phys, scale: self.scale });
        let says = v.last().map(|e| [e.a, e.b, e.c, e.d]);
        if self.told == now && self.told_resized == says {
            v.clear();
        }
        (self.told, self.told_resized) = (now, says);
    }

    /// The events a window's state shows to be missing (see [`DROPS_EVENTS`]): it is `now` large and has the keyboard
    /// focus or not, and no event said so. A window that never had a size event gets its first.
    pub(crate) fn missed(&mut self, now: Told, focused: bool) -> Vec<InputEvent> {
        let mut out = Vec::new();
        if self.told != Some(now) {
            self.scale = now.scale;
            self.modes.resized(Instant::now());
            let e = self.resized(now.size);
            let says = e.as_ref().map(|e| [e.a, e.b, e.c, e.d]);
            if says != self.told_resized || self.told.is_some_and(|t| t.scale != now.scale) {
                out.extend(e);
            }
            (self.told, self.told_resized) = (Some(now), says);
        }
        if self.told_focus != focused {
            (self.told_focus, self.looked_focus) = (focused, true);
            if !focused {
                // (the system tells the modifiers' release to the window that has the focus)
                self.mods = 0;
                self.held_mod_keys.clear();
            }
            let kind = if focused { BK_EV_FOCUSGAINED } else { BK_EV_FOCUSLOST };
            let mut e = InputEvent::new(kind, 0, 0, 0, 0, self.mods);
            e.window = self.id;
            out.push(e);
        }
        out
    }

    /// The cursor shape shown over the window.
    pub(crate) fn cursor(&self) -> u32 {
        self.cursor
    }

    /// The full path of the dropped or hovered file with this serial, if it is still kept.
    pub(crate) fn drop_path(&self, serial: u32) -> Option<std::path::PathBuf> {
        self.drops.iter().find(|(s, _)| *s == serial).map(|(_, p)| p.clone())
    }

    /// A file dropped on (`BK_EV_DROPFILE`) or dragged over (`BK_EV_DROPHOVER`) the window: keep its full path by a
    /// new serial and number it among the files of its drop.
    fn file_event(&mut self, kind: u32, path: &std::path::Path) -> Vec<InputEvent> {
        let at = if self.batch.0 == kind { self.batch.1.saturating_add(1) } else { 0 };
        self.batch = (kind, at);
        let p = path.to_string_lossy();
        // Serials stay positive as an i32 (the event's `c`); after about two billion they start again at 1.
        self.drop_serial = if self.drop_serial >= i32::MAX as u32 { 1 } else { self.drop_serial + 1 };
        let serial = self.drop_serial;
        // `d` is the path's length as `drop_path` gives it (the system's bytes from C).
        let len = i32::try_from(crate::ffi_path::path_out(path).len()).unwrap_or(i32::MAX);
        let e = InputEvent::new(kind, at, 0, serial as i32, len, self.mods).with_text(&p);
        self.drops.push_back((serial, path.to_path_buf()));
        while self.drops.len() > DROP_KEEP {
            self.drops.pop_front();
        }
        vec![e]
    }

    fn translate_event(&mut self, ev: &WindowEvent, phys: (u32, u32), logical: (u32, u32)) -> Vec<InputEvent> {
        if !matches!(ev, WindowEvent::DroppedFile(_) | WindowEvent::HoveredFile(_)) {
            self.batch = (0, 0);
        }
        let m = self.mods;
        let one = |kind: u32, a: i32, b: i32, c: i32, d: i32| vec![InputEvent::new(kind, a, b, c, d, m)];
        match ev {
            WindowEvent::CloseRequested => one(BK_EV_QUIT, 0, 0, 0, 0),
            WindowEvent::Resized(s) => self.resized((s.width, s.height)).into_iter().collect(),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.scale = *scale_factor;
                self.resized(phys).into_iter().collect()
            }
            WindowEvent::Focused(gained) => one(if *gained { BK_EV_FOCUSGAINED } else { BK_EV_FOCUSLOST }, 0, 0, 0, 0),
            WindowEvent::ModifiersChanged(mods) => {
                self.mods = mods_from(mods.state()); // the exact state, as the OS reports it
                Vec::new()
            }
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                // When a window gains focus, the window system makes up a key press for every key it finds held
                // at that moment. If the focus event is handled a little late, that includes a key that was only
                // just pressed, so a program would see a second KEYDOWN for one press (and ahead of the events
                // that really came first). Made-up presses are ignored. Made-up *releases*, which the window
                // system sends when focus is lost, are kept: they are true.
                if *is_synthetic && event.state == ElementState::Pressed {
                    Vec::new()
                } else {
                    self.key_events(event)
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = (position.x, position.y);
                let (x, y) = to_logical(self.mouse, phys, self.target(phys, logical));
                let (dx, dy) = self.last_pos.map_or((0, 0), |(px, py)| (x - px, y - py));
                self.last_pos = Some((x, y));
                one(BK_EV_MOUSEMOTION, x, y, dx, dy)
            }
            WindowEvent::CursorEntered { .. } => {
                let (x, y) = self.last_pos.unwrap_or((0, 0));
                one(BK_EV_MOUSEENTER, x, y, 0, 0)
            }
            WindowEvent::CursorLeft { .. } => {
                let (x, y) = self.last_pos.unwrap_or((0, 0));
                self.last_pos = None; // the next motion has no meaningful "previous" position
                one(BK_EV_MOUSELEAVE, x, y, 0, 0)
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let (x, y) = to_logical(self.mouse, phys, self.target(phys, logical));
                let b = match button {
                    MouseButton::Left => 1,
                    MouseButton::Middle => 2,
                    MouseButton::Right => 3,
                    MouseButton::Back => 4,
                    MouseButton::Forward => 5,
                    MouseButton::Other(n) => 6 + *n as i32,
                };
                let kind = if *state == ElementState::Pressed { BK_EV_MOUSEDOWN } else { BK_EV_MOUSEUP };
                one(kind, b, x, y, 0)
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = to_logical(self.mouse, phys, self.target(phys, logical));
                let (fx, fy, precise) = match delta {
                    MouseScrollDelta::LineDelta(dx, dy) => (*dx, *dy, 0),
                    MouseScrollDelta::PixelDelta(p) => {
                        (p.x as f32 / BK_WHEEL_PIXELS_PER_LINE, p.y as f32 / BK_WHEEL_PIXELS_PER_LINE, 1)
                    }
                };
                let mut e = InputEvent::new(BK_EV_MOUSEWHEEL, x, y, precise, 0, m);
                (e.fx, e.fy) = (fx, fy);
                vec![e]
            }
            WindowEvent::DroppedFile(path) => self.file_event(BK_EV_DROPFILE, path),
            WindowEvent::HoveredFile(path) => self.file_event(BK_EV_DROPHOVER, path),
            WindowEvent::HoveredFileCancelled => one(BK_EV_DROPCANCEL, 0, 0, 0, 0),
            _ => Vec::new(),
        }
    }

    /// The events of a drag of files that has ended since last asked: the release of the button that dragged, which
    /// the system kept, and `BK_EV_DRAGEND`.
    fn drag_end(&mut self) -> Vec<InputEvent> {
        let Some(taken) = self.drag.as_ref().and_then(|d| d.ended()) else { return Vec::new() };
        self.drag = None;
        let mut out = Vec::new();
        // (the window may have heard of the release after all)
        let down = self.queue.iter().rev().find_map(|q| match (q.kind, q.a) {
            (BK_EV_MOUSEDOWN, 1) => Some(true),
            (BK_EV_MOUSEUP, 1) => Some(false),
            _ => None,
        });
        if down.unwrap_or(self.state.buttons & 1 != 0) {
            let (x, y) = self.last_pos.unwrap_or(self.state.pos);
            out.push(InputEvent::new(BK_EV_MOUSEUP, 1, x, y, 0, self.mods));
        }
        out.push(InputEvent::new(BK_EV_DRAGEND, taken.into(), 0, 0, 0, self.mods));
        for e in &mut out {
            e.window = self.id;
        }
        out
    }

    fn key_events(&mut self, e: &KeyEvent) -> Vec<InputEvent> {
        let key = match e.physical_key {
            PhysicalKey::Code(code) => keys::from_winit(code),
            PhysicalKey::Unidentified(_) => 0,
        };
        // -1 means the platform gave none: 0 is a real scancode (it is the A key on macOS)
        let scancode = e.physical_key.to_scancode().map_or(-1, |s| s as i32);
        let text = e.text.as_ref().map_or("", |t| t.as_str());
        self.key_input(e.state == ElementState::Pressed, e.repeat, key, scancode, text)
    }

    /// A key press or release: everything `key_events` does except reading the winit `KeyEvent`.
    pub(crate) fn key_input(
        &mut self,
        pressed: bool,
        repeat: bool,
        key: i32,
        scancode: i32,
        text: &str,
    ) -> Vec<InputEvent> {
        // Keep `mods` right for the modifier keys themselves: the OS may report the change after the key.
        let bit = modifier_bit(key);
        if bit != 0 {
            if pressed {
                self.held_mod_keys.insert(key);
                self.mods |= bit;
            } else {
                self.held_mod_keys.remove(&key);
                if !self.held_mod_keys.iter().any(|k| modifier_bit(*k) == bit) {
                    self.mods &= !bit;
                }
            }
        }
        let m = self.mods;
        let mut out = Vec::new();
        if !pressed {
            out.push(InputEvent::new(BK_EV_KEYUP, key, scancode, 0, 0, m));
            return out;
        }
        if !repeat || self.repeat_keys {
            out.push(InputEvent::new(BK_EV_KEYDOWN, key, scancode, repeat as i32, 0, m).with_text(text));
        }
        // Typed characters (control characters, and shortcuts with Ctrl or Command held, are not text).
        let typed: String = text.chars().filter(|c| !c.is_control()).collect();
        if !typed.is_empty() && m & (BK_MOD_CTRL | BK_MOD_SUPER) == 0 {
            out.push(InputEvent::new(BK_EV_TEXTINPUT, 0, 0, 0, 0, m).with_text(&typed));
        }
        out
    }
}

/// Show a cursor shape over a window (asking the window system only when it changes).
pub(crate) fn set_cursor_shape(window: &Window, input: &RefCell<Input>, shape: CursorShape) {
    let shape = u32::from(shape);
    let changed = {
        let mut inp = input.borrow_mut();
        std::mem::replace(&mut inp.cursor, shape) != shape
    };
    if changed {
        window.set_cursor(to_icon(shape));
    }
}

/// Apply a cursor grab mode to a window.
pub(crate) fn set_grab(window: &Window, mode: CursorGrab) -> Result<(), WindowError> {
    use winit::window::CursorGrabMode;
    let mode = match mode {
        CursorGrab::Free => CursorGrabMode::None,
        CursorGrab::Confined => CursorGrabMode::Confined,
        CursorGrab::Locked => CursorGrabMode::Locked,
    };
    window.set_cursor_grab(mode).map_err(|e| WindowError::display(e.to_string()))
}

/// What a running window hands to your handler.
// An input event is large (it can carry text) and a frame is empty. The event is handed to the handler by value,
// once, so boxing it would only add an allocation to every mouse movement.
#[allow(clippy::large_enum_variant)]
pub enum RunEvent {
    /// Input from the user (including `BK_EV_RESIZED` and `BK_EV_QUIT`).
    Input(InputEvent),
    /// Time to draw the next frame; the loop presents it when the handler returns.
    Frame,
}

/// What the run loop needs from a window (software or GPU).
pub(crate) trait Shown {
    type Error: From<String> + std::fmt::Display;
    fn window_id(&self) -> WindowId;
    fn shown_window(&self) -> &Window;
    fn request_redraw(&self);
    fn translate(&mut self, ev: &WindowEvent) -> Vec<InputEvent>;
    /// Record that the program has been given an event (updates the input state).
    fn deliver(&mut self, e: &InputEvent);
    /// Shows what was drawn. `false`: the system had nothing to show it in (a hidden or minimised window), and said so at
    /// once instead of waiting for the screen.
    fn present(&mut self) -> Result<bool, Self::Error>;
}

// ------------------------------------------------------------------ windows drawn by a run() loop
//
// A window with a frame callback (`set_on_frame`) joins every `run()` loop: the loop calls its callback when a
// frame is due, presents it, and hands its events to the loop's handler (tagged with the window's id). The
// callbacks live in SLOTS, apart from the session, so a callback can open, close, join or leave windows: a
// slot's driver is taken out while it runs and put back afterwards (unless it was replaced or removed
// meanwhile, which `gen` tells), and anything removed is dropped only once no table is borrowed.

/// Why a window's frame callback cannot be set right now.
pub(crate) const BUSY_ERROR: &str = "the window is busy (it is borrowed, for example inside its own frame callback)";
/// Why the window running a `run()` loop cannot be closed from inside that loop.
pub(crate) const CLOSE_RUNNING_ERROR: &str =
    "the window running a run() loop cannot be closed inside that loop: return 0 (False) to stop the loop first";

/// The pace of the other windows while the `run()` window is not being drawn (minimised or covered).
const FALLBACK_FRAME: Duration = Duration::from_micros(16_667);

type Panic = Box<dyn std::any::Any + Send>;

/// What a `run()` loop needs from a window it draws through a frame callback.
pub(crate) trait FrameDriver {
    fn translate(&mut self, ev: &WindowEvent) -> Vec<InputEvent>;
    /// Record that the program is being given `e` (input state, a following surface's size).
    fn deliver(&mut self, e: &InputEvent);
    /// Call the frame callback, then present (unless the window was closed meanwhile). `Ok(false)` stops the loop.
    fn frame(&mut self) -> Result<bool, String>;
}

/// The window a driver draws.
pub(crate) enum Target<D> {
    /// A Rust window, shared so the loop can reach it; a window that is gone or borrowed is skipped.
    Shared(Weak<RefCell<D>>),
    /// A C window (a boxed pointer). Valid while its slot exists: closing the window removes the slot first, and
    /// a window closed inside its own frame callback is freed only after that callback returns.
    Raw(*mut D),
}

/// A window's frame callback: draw, return `false` to stop the loop.
pub(crate) type FrameFn<D> = Box<dyn FnMut(&mut D) -> bool>;

pub(crate) struct Driver<D> {
    target: Target<D>,
    f: FrameFn<D>,
}

impl<D: Shown> Driver<D> {
    pub(crate) fn new(target: Target<D>, f: FrameFn<D>) -> Self {
        Self { target, f }
    }

    fn with<R>(&mut self, g: impl FnOnce(&mut D, &mut FrameFn<D>) -> R) -> Option<R> {
        let Driver { target, f } = self;
        match target {
            Target::Shared(w) => {
                let rc = w.upgrade()?;
                let mut d = rc.try_borrow_mut().ok()?;
                let r = g(&mut d, f);
                Some(r)
            }
            // SAFETY: see `Target::Raw`.
            Target::Raw(p) => Some(g(unsafe { &mut **p }, f)),
        }
    }
}

impl<D: Shown> FrameDriver for Driver<D> {
    fn translate(&mut self, ev: &WindowEvent) -> Vec<InputEvent> {
        self.with(|d, _| d.translate(ev)).unwrap_or_default()
    }
    fn deliver(&mut self, e: &InputEvent) {
        self.with(|d, _| d.deliver(e));
    }
    fn frame(&mut self) -> Result<bool, String> {
        self.with(|d, f| {
            if !f(d) {
                return Ok(false);
            }
            if CLOSED_WHILE_DRAWING.with(Cell::get) {
                return Ok(true); // closed from its own callback: nothing to present
            }
            d.present().map(|_| true).map_err(|e| e.to_string())
        })
        .unwrap_or(Ok(true))
    }
}

/// A C callback's release function, called once when the callback is dropped (replaced, removed, or its window
/// closed).
pub(crate) struct CRelease {
    pub(crate) user: *mut std::ffi::c_void,
    pub(crate) release: Option<unsafe extern "C" fn(user: *mut std::ffi::c_void)>,
}

impl Drop for CRelease {
    fn drop(&mut self) {
        if let Some(r) = self.release {
            // SAFETY: the C caller handed us this function and pointer for exactly this call.
            unsafe { r(self.user) }
        }
    }
}

struct Slot {
    id: WindowId,
    gen: u64,
    // None while its callback runs.
    driver: Option<Box<dyn FrameDriver>>,
    occluded: bool,
    // The tick it was last drawn in, and whether it was resized since (then it is drawn again at once).
    drawn: Option<u64>,
    dirty: bool,
}

thread_local! {
    static SLOTS: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) };
    static NEXT_GEN: Cell<u64> = const { Cell::new(1) };
    static TICK: Cell<u64> = const { Cell::new(1) };
    // While a run() loop is calling us: the running loop's window target (new windows open on it), else null.
    static RUNNING_TARGET: Cell<*const ActiveEventLoop> = const { Cell::new(std::ptr::null()) };
    // The window running a run() loop, and the joined window whose frame callback is running.
    static RUN_WINDOW: Cell<Option<WindowId>> = const { Cell::new(None) };
    static DRAWING: Cell<Option<WindowId>> = const { Cell::new(None) };
    static CLOSED_WHILE_DRAWING: Cell<bool> = const { Cell::new(false) };
    // Windows closed from inside their own frame callback, freed when it returns.
    static CLOSED: RefCell<Vec<Box<dyn std::any::Any>>> = const { RefCell::new(Vec::new()) };
}

fn next_gen() -> u64 {
    NEXT_GEN.with(|g| {
        let n = g.get();
        g.set(n + 1);
        n
    })
}

/// Give window `id` a frame callback, or take it away (`None`). The old one is dropped (its release runs) after
/// the bookkeeping; one that is running is dropped when it returns.
pub(crate) fn set_driver(id: WindowId, driver: Option<Box<dyn FrameDriver>>) {
    let old = SLOTS.with(|s| {
        let mut s = s.borrow_mut();
        let pos = s.iter().position(|x| x.id == id);
        match (pos, driver) {
            (Some(i), None) => s.remove(i).driver,
            (Some(i), Some(d)) => {
                let slot = &mut s[i];
                slot.gen = next_gen();
                slot.dirty = true;
                slot.driver.replace(d)
            }
            (None, Some(d)) => {
                let gen = next_gen();
                s.push(Slot { id, gen, driver: Some(d), occluded: false, drawn: None, dirty: true });
                None
            }
            (None, None) => None,
        }
    });
    drop(old);
}

/// Does window `id` have a frame callback (is it drawn by `run()` loops)?
pub(crate) fn is_joined(id: WindowId) -> bool {
    SLOTS.with(|s| s.try_borrow().is_ok_and(|s| s.iter().any(|x| x.id == id)))
}

fn remove_slot(id: WindowId) {
    let gone = SLOTS
        .try_with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.iter().position(|x| x.id == id).map(|i| s.remove(i))));
    drop(gone);
}

/// Run `g` on window `id`'s driver, taken out of its slot meanwhile (so `g` may change any slot).
fn with_driver<R>(id: WindowId, g: impl FnOnce(&mut dyn FrameDriver) -> R) -> Option<R> {
    let (mut d, gen) = SLOTS.with(|s| {
        let mut s = s.borrow_mut();
        let slot = s.iter_mut().find(|x| x.id == id)?;
        slot.driver.take().map(|d| (d, slot.gen))
    })?;
    let r = g(&mut *d);
    let back = SLOTS.with(|s| {
        let mut s = s.borrow_mut();
        match s.iter_mut().find(|x| x.id == id && x.gen == gen && x.driver.is_none()) {
            Some(slot) => {
                slot.driver = Some(d);
                None
            }
            None => Some(d), // replaced or removed meanwhile
        }
    });
    drop(back);
    Some(r)
}

/// Give a driver for the shared window `this` (see `Display::set_on_frame`).
pub(crate) fn join_shared<D: Shown + 'static>(this: &Rc<RefCell<D>>, f: FrameFn<D>) -> Result<(), WindowError> {
    let id = this.try_borrow().map_err(|_| BUSY_ERROR.to_string())?.window_id();
    set_driver(id, Some(Box::new(Driver::new(Target::Shared(Rc::downgrade(this)), f))));
    Ok(())
}

/// Give a driver for the C window `p`.
///
/// # Safety
/// `p` must be a live window made with `Box::into_raw`, closed only through [`close_raw`].
pub(crate) unsafe fn join_raw<D: Shown + 'static>(p: *mut D, f: FrameFn<D>) {
    let id = (*p).window_id();
    set_driver(id, Some(Box::new(Driver::new(Target::Raw(p), f))));
}

/// Close a C window as the running loop allows: at once, after its own running frame callback returns, or not at
/// all while it runs the loop (`Err`).
///
/// # Safety
/// `p` must be a live window made with `Box::into_raw`; it must not be used once this returns `Ok`.
pub(crate) unsafe fn close_raw<D: Shown + 'static>(p: *mut D) -> Result<(), &'static str> {
    let id = (*p).window_id();
    if RUN_WINDOW.with(Cell::get) == Some(id) {
        return Err(CLOSE_RUNNING_ERROR);
    }
    let b = Box::from_raw(p);
    if DRAWING.with(Cell::get) == Some(id) {
        b.shown_window().set_visible(false);
        CLOSED_WHILE_DRAWING.with(|c| c.set(true));
        set_driver(id, None);
        CLOSED.with(|c| c.borrow_mut().push(b));
    } else {
        drop(b);
    }
    Ok(())
}

fn drain_closed() {
    let v = CLOSED.with(|c| std::mem::take(&mut *c.borrow_mut()));
    drop(v);
}

/// Is a `run()` loop presenting window `id` (so `flip` must not)?
pub(crate) fn presented_by_loop(id: WindowId) -> bool {
    match RUN_WINDOW.with(Cell::get) {
        Some(r) => r == id || is_joined(id),
        None => false,
    }
}

/// Take window `window` (an id from its events) out of the running loop and hide it: what a closed extra window
/// does when the C run call has no event callback.
pub(crate) fn leave_loop(window: u32) -> bool {
    let found = SESSION.with(|s| {
        let s = s.try_borrow().ok()?;
        let e = s
            .windows
            .iter()
            .find(|e| e.input.upgrade().is_some_and(|i| i.try_borrow().is_ok_and(|i| i.id() == window)))?;
        Some((e.id, e.window.clone()))
    });
    let Some((id, w)) = found else { return false };
    w.set_visible(false);
    set_driver(id, None);
    true
}

fn window_of(id: WindowId) -> Option<Arc<Window>> {
    SESSION.with(|s| s.try_borrow().ok()?.windows.iter().find(|e| e.id == id).map(|e| e.window.clone()))
}

fn showing(w: &Window) -> bool {
    w.is_visible() != Some(false) && w.is_minimized() != Some(true)
}

fn joined_ids(except: WindowId) -> Vec<WindowId> {
    SLOTS.with(|s| s.borrow().iter().map(|x| x.id).filter(|&i| i != except).collect())
}

fn set_occluded(id: WindowId, occluded: bool) {
    SLOTS.with(|s| {
        if let Some(x) = s.borrow_mut().iter_mut().find(|x| x.id == id) {
            x.occluded = occluded;
        }
    });
}

fn mark_dirty(id: WindowId) {
    SLOTS.with(|s| {
        if let Some(x) = s.borrow_mut().iter_mut().find(|x| x.id == id) {
            x.dirty = true;
        }
    });
}

/// Is window `id` due to be drawn in tick `tick`? Marks it drawn when so. A hidden, minimised or covered window
/// is skipped (presenting to it can block).
fn take_turn(id: WindowId, tick: u64) -> bool {
    if !window_of(id).is_some_and(|w| showing(&w)) {
        return false;
    }
    SLOTS.with(|s| match s.borrow_mut().iter_mut().find(|x| x.id == id) {
        Some(x) if !x.occluded && (x.drawn != Some(tick) || x.dirty) => {
            x.drawn = Some(tick);
            x.dirty = false;
            true
        }
        _ => false,
    })
}

/// Whose turn it is to be drawn in a `run()` loop with several windows. Windows gives a loop one redraw before it is
/// about to wait again, and picks the window itself: one asked for anew each time can be picked each time, and the others
/// never. So the windows are asked for in rounds, and a new one starts when each has had its redraw.
struct Rounds<T> {
    // Asked for in this round and not drawn yet.
    waiting: Vec<T>,
    // Whether one of them was drawn since the loop was last about to wait.
    came: bool,
}

impl<T: PartialEq> Rounds<T> {
    fn new() -> Rounds<T> {
        Rounds { waiting: Vec::new(), came: false }
    }

    /// A window's redraw has come.
    fn drawn(&mut self, id: T) {
        if let Some(i) = self.waiting.iter().position(|w| *w == id) {
            self.waiting.swap_remove(i);
            self.came = true;
        }
    }

    /// The loop is about to wait: whether to start a new round. A round also ends when none of its windows was drawn
    /// since the last time, as a minimised or covered one may never be.
    fn over(&mut self) -> bool {
        !std::mem::take(&mut self.came) || self.waiting.is_empty()
    }
}

/// Asks for a redraw of every window drawn by the loop but `except`, and returns which.
fn request_joined_redraws(except: WindowId) -> Vec<WindowId> {
    let ids: Vec<(WindowId, bool)> = SLOTS.with(|s| s.borrow().iter().map(|x| (x.id, x.occluded)).collect());
    let mut asked = Vec::new();
    for (id, occluded) in ids {
        if id == except || occluded {
            continue;
        }
        if let Some(w) = window_of(id).filter(|w| showing(w)) {
            w.request_redraw();
            asked.push(id);
        }
    }
    asked
}

/// The events waiting in window `id`'s queue (from before it joined the loop), not yet delivered.
fn take_queued(id: WindowId) -> Vec<InputEvent> {
    let input = SESSION.with(|s| s.try_borrow().ok()?.windows.iter().find(|e| e.id == id)?.input.upgrade());
    match input {
        Some(i) => match i.try_borrow_mut() {
            Ok(mut i) => i.queue.drain(..).collect(),
            Err(_) => Vec::new(),
        },
        None => Vec::new(),
    }
}

enum Drawn {
    Kept,
    Stop,
    Failed(String),
    Panicked(Panic),
}

fn draw_joined(id: WindowId) -> Drawn {
    DRAWING.with(|c| c.set(Some(id)));
    CLOSED_WHILE_DRAWING.with(|c| c.set(false));
    let r = with_driver(id, |drv| catch_unwind(AssertUnwindSafe(|| drv.frame())));
    DRAWING.with(|c| c.set(None));
    CLOSED_WHILE_DRAWING.with(|c| c.set(false));
    drain_closed();
    match r {
        None | Some(Ok(Ok(true))) => Drawn::Kept,
        Some(Ok(Ok(false))) => Drawn::Stop,
        Some(Ok(Err(e))) => Drawn::Failed(e),
        Some(Err(p)) => Drawn::Panicked(p),
    }
}

/// Give a joined window's events to the handler, each delivered to the window first. `true`: stop the loop.
fn feed<D, H: FnMut(&mut D, RunEvent) -> bool>(
    d: &mut D,
    id: WindowId,
    evs: Vec<InputEvent>,
    handler: &mut H,
    panicked: &mut Option<Panic>,
) -> bool {
    for e in evs {
        if with_driver(id, |drv| drv.deliver(&e)).is_none() {
            break; // the window left the loop
        }
        let resized = e.kind == BK_EV_RESIZED;
        let r = catch_unwind(AssertUnwindSafe(|| handler(d, RunEvent::Input(e))));
        drain_closed();
        match r {
            Ok(true) => {
                if resized {
                    mark_dirty(id); // redraw at the new size right away
                    if let Some(w) = window_of(id) {
                        w.request_redraw();
                    }
                }
            }
            Ok(false) => return true,
            Err(p) => {
                *panicked = Some(p);
                return true;
            }
        }
    }
    false
}

/// Gives the running window its own events. `true`: stop the loop.
fn feed_main<D: Shown, H: FnMut(&mut D, RunEvent) -> bool>(
    d: &mut D,
    evs: Vec<InputEvent>,
    handler: &mut H,
    panicked: &mut Option<Panic>,
) -> bool {
    for i in evs {
        d.deliver(&i);
        let resized = i.kind == BK_EV_RESIZED;
        let r = catch_unwind(AssertUnwindSafe(|| handler(d, RunEvent::Input(i))));
        drain_closed();
        match r {
            Ok(true) => {
                if resized {
                    d.request_redraw(); // redraw at the new size right away, even mid-drag
                }
            }
            Ok(false) => return true,
            Err(p) => {
                *panicked = Some(p);
                return true;
            }
        }
    }
    false
}

/// Leaves events in a window's queue (one that is polled).
fn queue_events(id: WindowId, evs: Vec<InputEvent>) {
    let input = SESSION.with(|s| s.try_borrow().ok()?.windows.iter().find(|e| e.id == id)?.input.upgrade());
    let Some(input) = input else { return };
    let _ = input.try_borrow_mut().map(|mut i| evs.into_iter().for_each(|e| i.enqueue(e)));
}

/// Marks the window running a loop (restored on drop, even when unwinding).
struct RunGuard(Option<WindowId>);

impl RunGuard {
    fn enter(id: WindowId) -> Self {
        RunGuard(RUN_WINDOW.with(|c| c.replace(Some(id))))
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        let _ = RUN_WINDOW.try_with(|c| c.set(self.0));
    }
}

/// Makes the running loop's window target available to `with_event_loop` for one callback.
struct TargetGuard(*const ActiveEventLoop);

impl TargetGuard {
    fn enter(t: &ActiveEventLoop) -> Self {
        TargetGuard(RUNNING_TARGET.with(|c| c.replace(t as *const _)))
    }
}

impl Drop for TargetGuard {
    fn drop(&mut self) {
        let _ = RUNNING_TARGET.try_with(|c| c.set(self.0));
    }
}

/// How long a loop without an `fps` waits after a frame begun at `began`. Presenting paces it to the screen; a frame that was not
/// `shown` had nothing to wait for, and without this the loop draws thousands a second that nobody sees.
fn unshown_wait(shown: bool, began: Instant, now: Instant) -> Duration {
    if shown {
        return Duration::ZERO;
    }
    FALLBACK_FRAME.saturating_sub(now.saturating_duration_since(began))
}

/// Ends the running loop once its callback returns. On macOS winit's own way closes every open window (since 0.30.10),
/// and brightkiln's stay open and can be polled after a loop, so there the application's loop is ended directly.
fn end_loop(el: &ActiveEventLoop) {
    #[cfg(target_os = "macos")]
    {
        let _ = el;
        crate::platform::app::stop();
    }
    #[cfg(not(target_os = "macos"))]
    el.exit();
}

/// Run a callback-driven main loop until the handler returns `false`.
///
/// Unlike polling, the window system calls us, so frames keep being drawn while the OS is busy with the
/// window itself (on macOS, dragging an edge to resize it). `fps == 0` draws as fast as presenting allows
/// (GPU windows are paced by vsync); otherwise frames are paced to `fps`. A panic in the handler stops the
/// loop and is re-raised once the window system has been left cleanly.
///
/// Windows with a frame callback are drawn too, at most once per frame of this window (and again at once after
/// they are resized), and their events go to `handler`, each delivered to its window first. While this window is
/// not being drawn, the others keep the same pace (60 per second when `fps` is 0).
pub(crate) fn run_loop<D: Shown>(
    d: &mut D,
    el: &mut EventLoop<()>,
    fps: u32,
    mut handler: impl FnMut(&mut D, RunEvent) -> bool,
) -> Result<(), D::Error> {
    let frame = (fps > 0).then(|| Duration::from_secs_f64(1.0 / fps as f64));
    let fallback = frame.unwrap_or(FALLBACK_FRAME);
    let main_id = d.window_id();
    let _running = RunGuard::enter(main_id);
    let mut next = Instant::now();
    let mut last_main = Instant::now();
    let mut last_tick = Instant::now();
    // Once the handler has asked to stop, deliver nothing more: some platforms (macOS) keep delivering queued
    // events for a while before the loop actually exits, and a callback must not run after returning `false`.
    let stopping = Cell::new(false);
    let mut outcome: Result<(), D::Error> = Ok(());
    let mut panicked: Option<Panic> = None;
    let mut rounds = Rounds::new();
    // What the windows went through before this loop, told before anything in it.
    #[cfg(target_os = "macos")]
    let mut missed = end_polling(el)?;
    #[cfg(not(target_os = "macos"))]
    let mut missed = Vec::new();
    missed.extend(SESSION.with(|s| s.try_borrow().map(|s| missed_events(&s.windows)).unwrap_or_default()));
    let callback = |event: Option<(WindowId, WindowEvent)>, el: &ActiveEventLoop| {
        let _target = TargetGuard::enter(el);
        if stopping.get() {
            if event.is_none() {
                end_loop(el); // still going: ask again
            }
            return;
        }
        if let Some((id, WindowEvent::RedrawRequested)) = &event {
            rounds.drawn(*id);
        }
        let mut stop = false;
        let ends = if event.is_none() { drag_ends() } else { Vec::new() };
        for (id, evs) in std::mem::take(&mut missed).into_iter().chain(ends) {
            stop = stop
                || if id == main_id {
                    feed_main(d, evs, &mut handler, &mut panicked)
                } else if is_joined(id) {
                    feed(d, id, evs, &mut handler, &mut panicked)
                } else {
                    queue_events(id, evs);
                    false
                };
        }
        match event {
            _ if stop => {}
            Some((window_id, event)) if window_id == main_id => match event {
                WindowEvent::RedrawRequested => {
                    let began = Instant::now();
                    let r = catch_unwind(AssertUnwindSafe(|| handler(d, RunEvent::Frame)));
                    drain_closed();
                    match r {
                        Ok(true) => match d.present() {
                            Err(e) => {
                                outcome = Err(e);
                                stop = true;
                            }
                            Ok(shown) => {
                                TICK.with(|t| t.set(t.get() + 1));
                                last_main = Instant::now();
                                last_tick = last_main;
                                if let Some(f) = frame {
                                    // Pace by sleeping the rest of the frame. (A timer-based wait is avoided on
                                    // purpose: timers may not fire while the OS is tracking the window.)
                                    next += f;
                                    let now = Instant::now();
                                    if next > now {
                                        std::thread::sleep(next - now);
                                    } else {
                                        next = now; // running behind: do not try to catch up
                                    }
                                } else {
                                    std::thread::sleep(unshown_wait(shown, began, last_main));
                                }
                            }
                        },
                        Ok(false) => stop = true,
                        Err(p) => {
                            panicked = Some(p);
                            stop = true;
                        }
                    }
                }
                other => {
                    let evs = d.translate(&other);
                    stop = feed_main(d, evs, &mut handler, &mut panicked);
                }
            },
            Some((window_id, event)) if is_joined(window_id) => match event {
                WindowEvent::RedrawRequested => {
                    if take_turn(window_id, TICK.with(Cell::get)) {
                        match draw_joined(window_id) {
                            Drawn::Kept => {}
                            Drawn::Stop => stop = true,
                            Drawn::Failed(e) => {
                                outcome = Err(D::Error::from(e));
                                stop = true;
                            }
                            Drawn::Panicked(p) => {
                                panicked = Some(p);
                                stop = true;
                            }
                        }
                    }
                }
                WindowEvent::Occluded(o) => set_occluded(window_id, o),
                other => {
                    let evs = with_driver(window_id, |drv| drv.translate(&other)).unwrap_or_default();
                    stop = feed(d, window_id, evs, &mut handler, &mut panicked);
                }
            },
            Some((window_id, event)) => route_event(window_id, &event), // a window polled instead
            None => {
                advance_modes();
                // Events that waited in a window's queue from before it joined the loop.
                for id in joined_ids(main_id) {
                    let evs = take_queued(id);
                    if !evs.is_empty() && feed(d, id, evs, &mut handler, &mut panicked) {
                        stop = true;
                        break;
                    }
                }
                if !stop && last_main.elapsed() >= fallback * 2 {
                    // This window is not being drawn: keep the others' pace without spinning.
                    let due = last_tick + fallback;
                    let now = Instant::now();
                    if due > now {
                        std::thread::sleep(due - now);
                    }
                    TICK.with(|t| t.set(t.get() + 1));
                    last_tick = Instant::now();
                }
                if rounds.over() {
                    d.request_redraw();
                    rounds.waiting = request_joined_redraws(main_id);
                    rounds.waiting.push(main_id);
                }
            }
        }
        if stop {
            stopping.set(true);
            end_loop(el);
        }
    };
    // Always poll. On macOS the OS runs its own loop while a window edge or title bar is held; it keeps calling a
    // polling handler, but timer-based waits (`WaitUntil`) may not fire. Set before the loop starts: after a polling loop
    // nothing may be waiting, and the first wait would last for ever.
    el.set_control_flow(ControlFlow::Poll);
    let ended = el.run_app_on_demand(&mut Handler(callback));
    // Back to what polling starts with: `Poll` keeps a timer always due on macOS, and a pump, which takes one thing from the
    // system before it returns, would then take that each time and leave a fullscreen change unfinished.
    el.set_control_flow(ControlFlow::Wait);
    if let Some(p) = panicked {
        std::panic::resume_unwind(p);
    }
    if let Err(e) = ended {
        if outcome.is_ok() {
            outcome = Err(D::Error::from(e.to_string()));
        }
    }
    outcome
}

struct State {
    window: Arc<Window>,
    _context: softbuffer::Context<Arc<Window>>,
    sb: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    framebuffer: Box<Surface>,
    input: Rc<RefCell<Input>>,
    mode: u32,
    high_dpi: bool,
    min: (u32, u32),
    max: (u32, u32),
}

/// A window showing a software [`Surface`]. Several can be open at once: each has its own events (polled with
/// [`poll`](Self::poll), which pumps the window system for all of them) and its own key and pointer state.
pub struct Display {
    st: State,
}

impl Drop for Display {
    fn drop(&mut self) {
        self.st.window.set_visible(false); // vanish at once, even if releasing the rest takes a moment
        window_closing(&self.st.window);
        unregister_window(self.st.window.id());
    }
}

impl Shown for Display {
    type Error = String;
    fn window_id(&self) -> WindowId {
        self.st.window.id()
    }
    fn shown_window(&self) -> &Window {
        &self.st.window
    }
    fn request_redraw(&self) {
        self.st.window.request_redraw();
    }
    fn translate(&mut self, ev: &WindowEvent) -> Vec<InputEvent> {
        let logical = (self.st.framebuffer.width(), self.st.framebuffer.height());
        let size = self.st.window.inner_size();
        let mut inp = self.st.input.borrow_mut();
        inp.set_scale(self.st.window.scale_factor());
        inp.translate(ev, (size.width, size.height), logical)
    }
    fn deliver(&mut self, e: &InputEvent) {
        self.st.input.borrow_mut().deliver(e);
        self.after_delivery(e);
    }
    fn present(&mut self) -> Result<bool, String> {
        self.present_now().map_err(|e| e.message)
    }
}

impl Display {
    /// Open a `w` x `h` window (logical pixels) with a fixed surface of that size, scaled to fill the window.
    ///
    /// ```no_run
    /// use brightkiln::keys::{BK_K_LEFT, BK_K_RIGHT};
    /// use brightkiln::{Color, Display, BK_EV_QUIT};
    ///
    /// let mut d = Display::open(320, 240, "the arrows move it").unwrap();
    /// let mut x = 160;
    /// 'game: loop {
    ///     while let Some(e) = d.poll() {
    ///         if e.kind == BK_EV_QUIT {
    ///             break 'game;
    ///         }
    ///     }
    ///     x += 3 * (i32::from(d.key_down(BK_K_RIGHT)) - i32::from(d.key_down(BK_K_LEFT)));
    ///     d.surface().fill(Color::new(20, 24, 32, 255));
    ///     d.surface().circle(x, 120, 20, Color::new(240, 170, 60, 255));
    ///     d.flip().unwrap();
    ///     std::thread::sleep(std::time::Duration::from_millis(16));
    /// }
    /// ```
    pub fn open(w: u32, h: u32, title: &str) -> Result<Self, WindowError> {
        Self::open_with(&WindowOptions::new(w, h), title)
    }

    /// Open a window as `opts` says. With `BK_SURFACE_FOLLOW` the surface starts at the window's size (in screen
    /// pixels with `high_dpi`, else logical pixels) and is resized whenever you are given a `BK_EV_RESIZED` event.
    /// Must be called on the main thread. More windows can be opened while this one is open (each a `Display`
    /// with its own [`id`](Self::id)), but not while a [`run`](Self::run) loop is running.
    ///
    /// ```no_run
    /// use brightkiln::{Display, WindowOptions, BK_SURFACE_FOLLOW};
    /// let opts = WindowOptions { surface: BK_SURFACE_FOLLOW, ..WindowOptions::new(800, 450) };
    /// let mut d = Display::open_with(&opts, "follows its size").unwrap();
    /// println!("scale {}, surface {}", d.scale_factor(), d.surface().width());
    /// ```
    pub fn open_with(opts: &WindowOptions, title: &str) -> Result<Self, WindowError> {
        opts.validate()?;
        let window = with_event_loop(|el| create_window(el, opts, title)).map_err(WindowError::display)?;
        let made = (|| {
            let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
            let sb = softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
            Ok::<_, String>((context, sb))
        })();
        let (context, sb) = match made {
            Ok(m) => m,
            Err(e) => {
                window.set_visible(false);
                return Err(WindowError::display(e));
            }
        };
        let high_dpi = opts.high_dpi != 0;
        let follow = (opts.surface == BK_SURFACE_FOLLOW).then_some(high_dpi);
        let (phys, scale) = (window.inner_size(), window.scale_factor());
        let (fw, fh) = follow
            .and_then(|hd| follow_size((phys.width, phys.height), scale, hd))
            .unwrap_or((opts.width, opts.height));
        let Some(framebuffer) = Surface::try_new(fw, fh) else {
            window.set_visible(false);
            return Err(WindowError::new(crate::ErrorKind::Limit, "window size too large"));
        };
        let mut input = Input::new();
        input.set_follow(follow);
        input.set_scale(scale);
        input.set_id(next_window_id());
        input.shown = (fw, fh);
        let input = Rc::new(RefCell::new(input));
        register_window(&window, &input);
        Ok(Self {
            st: State {
                window,
                _context: context,
                sb,
                framebuffer: Box::new(framebuffer),
                input,
                mode: opts.surface,
                high_dpi,
                min: (opts.min_width, opts.min_height),
                max: (opts.max_width, opts.max_height),
            },
        })
    }

    /// Whether the surface is fixed or follows the window's size.
    pub fn surface_mode(&self) -> SurfaceMode {
        SurfaceMode::try_from(self.st.mode).unwrap_or_default()
    }

    /// Whether a following surface has one pixel per screen pixel (see [`WindowOptions::high_dpi`]).
    pub fn high_dpi(&self) -> bool {
        self.st.high_dpi
    }

    /// Switch the surface between fixed and following the window's size. Switching to [`SurfaceMode::Follow`] resizes
    /// it at once and queues a `BK_EV_RESIZED` event with its size; switching to [`SurfaceMode::Fixed`] keeps its
    /// current size (scaled to fill the window from then on).
    pub fn set_surface_mode(&mut self, mode: SurfaceMode, high_dpi: bool) -> Result<(), WindowError> {
        let mode = u32::from(mode);
        (self.st.mode, self.st.high_dpi) = (mode, high_dpi);
        let follow = (mode == BK_SURFACE_FOLLOW).then_some(high_dpi);
        self.st.input.borrow_mut().set_follow(follow);
        if follow.is_some() {
            let size = self.st.window.inner_size();
            let resized = {
                let mut inp = self.st.input.borrow_mut();
                inp.set_scale(self.st.window.scale_factor());
                inp.resized((size.width, size.height))
            };
            if let Some(e) = resized {
                self.resize_framebuffer(e.a as u32, e.b as u32);
                self.st.input.borrow_mut().push(e);
            }
        }
        Ok(())
    }

    /// The window's scale factor: screen pixels per logical pixel (2 on most high-DPI screens).
    pub fn scale_factor(&self) -> f64 {
        self.st.window.scale_factor()
    }

    /// The window's inner size in screen (physical) pixels.
    pub fn window_size(&self) -> (u32, u32) {
        let s = self.st.window.inner_size();
        (s.width, s.height)
    }

    /// Let the user resize the window, or not.
    pub fn set_resizable(&self, resizable: bool) {
        self.st.window.set_resizable(resizable);
    }

    /// The smallest size the user can make the window, in logical pixels (0 on a side: no limit there). Fails if
    /// it is larger than the maximum.
    pub fn set_min_size(&mut self, w: u32, h: u32) -> Result<(), WindowError> {
        check_limits((w, h), self.st.max)?;
        self.st.min = (w, h);
        self.st.window.set_min_inner_size(min_limit((w, h)));
        Ok(())
    }

    /// The largest size the user can make the window, in logical pixels (0 on a side: no limit there). Fails if
    /// it is smaller than the minimum.
    pub fn set_max_size(&mut self, w: u32, h: u32) -> Result<(), WindowError> {
        check_limits(self.st.min, (w, h))?;
        self.st.max = (w, h);
        self.st.window.set_max_inner_size(max_limit((w, h)));
        Ok(())
    }

    /// The window's mode now, as the system reports it (the user may have changed it).
    pub fn window_mode(&self) -> WindowMode {
        WindowMode::try_from(window_mode(&self.st.window)).unwrap_or_default()
    }

    /// Change the window's mode. `monitor` picks the monitor for borderless and exclusive fullscreen (`None`: the
    /// window's own); exclusive fullscreen needs one of that monitor's [`video_modes`](Self::video_modes). The
    /// window system answers with a `BK_EV_RESIZED` event once the size has changed. A change asked for while an
    /// earlier one is still under way (a fullscreen animation, say) waits until the window has settled, and only the
    /// last one asked for is kept, so the window ends in the mode asked for last; see
    /// [`mode_changing`](Self::mode_changing).
    pub fn set_window_mode(
        &self,
        mode: WindowMode,
        monitor: Option<u32>,
        video: Option<&VideoMode>,
    ) -> Result<(), WindowError> {
        set_window_mode(&self.st.window, &self.st.input, mode.into(), monitor, video).map_err(WindowError::from)
    }

    /// Whether a mode change from [`set_window_mode`](Self::set_window_mode) is still under way or waiting for an
    /// earlier one. Changes are carried on while the program polls or runs the window.
    pub fn mode_changing(&self) -> bool {
        mode_changing(&self.st.input)
    }

    /// How many monitors there are (numbered from 0, in the order the system lists them).
    pub fn monitor_count(&self) -> u32 {
        monitor_count(&self.st.window)
    }

    /// The number of the monitor the window is on, if the system says.
    pub fn current_monitor(&self) -> Option<u32> {
        current_monitor(&self.st.window)
    }

    /// Where monitor `i` is and how large.
    pub fn monitor_info(&self, i: u32) -> Result<MonitorInfo, WindowError> {
        monitor_info(&self.st.window, i)
    }

    /// Monitor `i`'s name ("" if the system gives none).
    pub fn monitor_name(&self, i: u32) -> Result<String, WindowError> {
        monitor_name(&self.st.window, i)
    }

    /// Monitor `i`'s colour profile as the system keeps it, as ICC bytes (0.36): `None` when it has none.
    pub fn monitor_profile(&self, i: u32) -> Result<Option<Vec<u8>>, WindowError> {
        monitor_profile(&self.st.window, i)
    }

    /// The profile this window's pixels are shown in (0.36): what an app converts its colours to, so that they look
    /// right on the screen the window is on ([`View::set_display_profile`](crate::imaging::doc::View)). On macOS
    /// the system takes a software window's pixels as sRGB and matches them to the screen itself, so it is sRGB
    /// there; on Windows and Linux it is the monitor's. `None` when the system has none (take it as sRGB); an error
    /// of kind [`Unsupported`](crate::ErrorKind::Unsupported) when it is one brightkiln cannot convert to (built on
    /// lookup tables). It changes when the window goes to another monitor or the user picks another profile: ask now
    /// and then.
    pub fn pixel_profile(&self) -> Result<Option<Profile>, WindowError> {
        if cfg!(target_os = "macos") {
            return Ok(Some(Profile::srgb()));
        }
        current_profile(&self.st.window)
    }

    /// Monitor `i`'s video modes for exclusive fullscreen, largest first.
    pub fn video_modes(&self, i: u32) -> Result<Vec<VideoMode>, WindowError> {
        video_modes(&self.st.window, i)
    }

    /// A following surface takes its new size when the program is given the `BK_EV_RESIZED` event, so the two
    /// always agree.
    fn after_delivery(&mut self, e: &InputEvent) {
        if e.kind == BK_EV_RESIZED && self.st.mode == BK_SURFACE_FOLLOW && e.a > 0 && e.b > 0 {
            self.resize_framebuffer(e.a as u32, e.b as u32);
        }
    }

    fn resize_framebuffer(&mut self, w: u32, h: u32) {
        let fb = &mut self.st.framebuffer;
        if (fb.width(), fb.height()) != (w, h) {
            fb.resize(w, h);
        }
        self.st.input.borrow_mut().shown = (fb.width(), fb.height());
    }

    /// This window's id: the `window` field of its events (from 1, never reused while the program runs).
    pub fn id(&self) -> u32 {
        self.st.input.borrow().id()
    }

    /// The drawing surface (what `flip` presents).
    pub fn surface(&mut self) -> &mut Surface {
        &mut self.st.framebuffer
    }

    /// A raw pointer to the drawing surface (for the C API).
    pub fn surface_ptr(&mut self) -> *mut Surface {
        &mut *self.st.framebuffer as *mut Surface
    }

    /// Sets the window's title.
    pub fn set_title(&self, t: &str) {
        self.st.window.set_title(t);
    }

    /// Report auto-repeating key presses as repeated `BK_EV_KEYDOWN` events (off by default). Text input
    /// events always repeat.
    pub fn set_key_repeat(&mut self, on: bool) {
        self.st.input.borrow_mut().set_repeat(on);
    }

    /// Is this key held? Answers as of the last event you were given.
    pub fn key_down(&self, key: i32) -> bool {
        self.st.input.borrow().key_down(key)
    }

    /// The keys currently held, in code order.
    pub fn pressed_keys(&self) -> Vec<i32> {
        self.st.input.borrow().pressed_keys()
    }

    /// Where the pointer is, which buttons are held, which modifiers, and whether the window has focus.
    pub fn pointer_state(&self) -> PointerState {
        self.st.input.borrow().pointer()
    }

    /// Show or hide the mouse cursor while it is over the window. A hidden cursor keeps its shape
    /// ([`set_cursor`](Self::set_cursor)), which shows again when it is shown.
    pub fn set_cursor_visible(&self, visible: bool) {
        self.st.window.set_cursor_visible(visible);
    }

    /// Show the cursor as `shape` while it is over the window. Cheap to call every frame: the window system is
    /// asked only when the shape changes.
    pub fn set_cursor(&self, shape: CursorShape) {
        set_cursor_shape(&self.st.window, &self.st.input, shape)
    }

    /// The cursor shape set for the window ([`CursorShape::Arrow`] until [`set_cursor`](Self::set_cursor)).
    pub fn cursor(&self) -> CursorShape {
        CursorShape::try_from(self.st.input.borrow().cursor()).unwrap_or_default()
    }

    /// The full path of a file dropped on (or dragged over) the window, by the serial in its event's `c`. The
    /// window keeps its last 256 paths; `None` for an older or unknown serial. (The event's text holds the path as
    /// UTF-8, cut to fit, with any bytes that are not UTF-8 replaced.)
    pub fn drop_path(&self, serial: u32) -> Option<std::path::PathBuf> {
        self.st.input.borrow().drop_path(serial)
    }

    /// Free the pointer, confine it to the window or lock it in place. Not every platform supports every mode (an
    /// error of kind `Display`).
    pub fn set_cursor_grab(&self, mode: CursorGrab) -> Result<(), WindowError> {
        set_grab(&self.st.window, mode)
    }

    /// Ask the window system to resize the window to `w` x `h` (logical pixels); it may decline.
    pub fn set_size(&self, w: u32, h: u32) {
        let _ = self.st.window.request_inner_size(winit::dpi::LogicalSize::new(w, h));
    }

    /// Drags files out of the window to another program (0.36): call it when a press on what stands for them becomes a
    /// drag, while the primary button is still held. The system takes over until the button is released: the files
    /// show under the pointer (macOS) or in its shape, and the program they are dropped on is offered a **copy**, never
    /// to move them. A `BK_EV_MOUSEUP` and a [`BK_EV_DRAGEND`] event tell the end. On Windows the call returns
    /// only then; on macOS and X11 at once.
    ///
    /// An error of kind [`Invalid`](crate::ErrorKind::Invalid) without files or with the button up,
    /// [`Io`](crate::ErrorKind::Io) for a file that is not there, [`Limit`](crate::ErrorKind::Limit) for more than
    /// 10 000 files or 1 MiB of paths, [`Unsupported`](crate::ErrorKind::Unsupported) on Wayland.
    ///
    /// ```no_run
    /// use brightkiln::{Display, RunEvent, BK_EV_DRAGEND, BK_EV_MOUSEDOWN, BK_EV_QUIT};
    /// let mut d = Display::open(320, 240, "press to drag a file out").unwrap();
    /// d.run(60, |d, ev| match ev {
    ///     RunEvent::Input(e) if e.kind == BK_EV_MOUSEDOWN => {
    ///         d.drag_files(&["picture.png"]).unwrap_or_else(|e| println!("{e}"));
    ///         true
    ///     }
    ///     RunEvent::Input(e) if e.kind == BK_EV_DRAGEND => {
    ///         println!("{}", if e.a == 1 { "taken" } else { "not taken" });
    ///         true
    ///     }
    ///     RunEvent::Input(e) => e.kind != BK_EV_QUIT,
    ///     RunEvent::Frame => true,
    /// })
    /// .unwrap();
    /// ```
    pub fn drag_files(&self, files: &[impl AsRef<std::path::Path>]) -> Result<(), WindowError> {
        drag_files(&self.st.window, &self.st.input, files)
    }

    /// Run the callback-driven main loop: `handler` gets input events and a `Frame` event each time a frame
    /// is due (draw on `display.surface()`; the loop presents it). Return `false` to stop. `fps` 0 means
    /// as fast as possible. Windows with a frame callback ([`set_on_frame`](Self::set_on_frame)) are drawn by
    /// the loop too, and their events come to `handler` (check `InputEvent::window`); other windows' events wait
    /// in their queues (their `poll` returns them, from the handler or afterwards). Windows can be opened and
    /// closed from the handler. Calling `run` again from inside it fails.
    pub fn run(&mut self, fps: u32, handler: impl FnMut(&mut Display, RunEvent) -> bool) -> Result<(), WindowError> {
        let mut el = take_event_loop()?;
        let res = catch_unwind(AssertUnwindSafe(|| run_loop(self, &mut el, fps, handler)));
        return_event_loop(el);
        match res {
            Ok(r) => r.map_err(WindowError::display),
            Err(p) => std::panic::resume_unwind(p),
        }
    }

    /// Return this window's next event if any. When its queue is empty, the window system is pumped once
    /// without blocking, which also fills the queues of every other open window.
    pub fn poll(&mut self) -> Option<InputEvent> {
        let logical = (self.st.framebuffer.width(), self.st.framebuffer.height());
        let e = poll_input(&self.st.input, logical)?;
        self.after_delivery(&e);
        Some(e)
    }

    /// Present the framebuffer (nearest-neighbour scaled to the window). Inside a `run()` loop this does nothing
    /// for a window the loop presents itself (the one running it, and any with a frame callback).
    pub fn flip(&mut self) -> Result<(), WindowError> {
        if presented_by_loop(self.st.window.id()) {
            return Ok(());
        }
        self.present_now().map(|_| ())
    }

    /// Have every `run()` loop draw this window too: when a frame is due, `f` is called with the window (draw on
    /// its surface; return `false` to stop the loop) and the loop presents it. The window's events then go to
    /// the loop's handler (tagged with its id in `InputEvent::window`) instead of its queue. A window that is
    /// hidden, minimised or covered is not drawn meanwhile, so keep game logic out of `f`. Replaces any earlier
    /// callback. Outside a loop nothing changes: poll and flip it as usual.
    ///
    /// The window is shared so the loop can reach it; give `f` the `&mut Display` it is handed rather than
    /// capturing `this` (a strong capture would keep the window open forever, and borrowing it inside `f`
    /// panics). Fails with a busy error while the window is borrowed.
    ///
    /// ```no_run
    /// use brightkiln::{Color, Display, RunEvent, BK_EV_QUIT};
    /// use std::{cell::RefCell, rc::Rc};
    /// let mut main = Display::open(320, 240, "main").unwrap();
    /// let tool = Rc::new(RefCell::new(Display::open(200, 150, "tool").unwrap()));
    /// Display::set_on_frame(&tool, |w| {
    ///     w.surface().fill(Color::new(40, 90, 160, 255));
    ///     true
    /// })
    /// .unwrap();
    /// let tool_id = tool.borrow().id();
    /// main.run(60, |d, ev| match ev {
    ///     RunEvent::Frame => {
    ///         d.surface().fill(Color::new(20, 20, 20, 255));
    ///         true
    ///     }
    ///     RunEvent::Input(e) if e.kind == BK_EV_QUIT && e.window == tool_id => {
    ///         tool.borrow().clear_on_frame(); // leave the loop; dropping `tool` closes it
    ///         true
    ///     }
    ///     RunEvent::Input(e) => e.kind != BK_EV_QUIT,
    /// })
    /// .unwrap();
    /// ```
    pub fn set_on_frame(
        this: &Rc<RefCell<Display>>,
        f: impl FnMut(&mut Display) -> bool + 'static,
    ) -> Result<(), String> {
        join_shared(this, Box::new(f)).map_err(|e| e.message)
    }

    /// Take away the window's frame callback: `run()` loops leave it alone again (its events queue).
    pub fn clear_on_frame(&self) {
        set_driver(self.st.window.id(), None);
    }

    /// Does the window have a frame callback (see [`set_on_frame`](Self::set_on_frame))?
    pub fn has_on_frame(&self) -> bool {
        is_joined(self.st.window.id())
    }

    pub(crate) fn present_now(&mut self) -> Result<bool, WindowError> {
        let st = &mut self.st;
        let size = st.window.inner_size();
        let (ww, wh) = (size.width, size.height);
        let (Some(nw), Some(nh)) = (NonZeroU32::new(ww), NonZeroU32::new(wh)) else { return Ok(false) };
        st.sb.resize(nw, nh).map_err(|e| e.to_string())?;
        let mut buf = st.sb.buffer_mut().map_err(|e| e.to_string())?;
        crate::present::to_xrgb_scaled(&st.framebuffer, &mut buf, ww as usize);
        buf.present().map(|()| true).map_err(|e| WindowError::display(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    // --- The app-wide hold for native fullscreen, two-step changes, simple-fullscreen stacking ---

    #[test]
    fn native_gate_waits_for_busy_windows_and_the_gap() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        assert!(native_gate_open(t0, false, None));
        assert!(!native_gate_open(t0, true, None));
        assert!(!native_gate_open(at(999), false, Some(t0)));
        assert!(native_gate_open(at(1000), false, Some(t0)));
        assert!(!native_gate_open(at(5000), true, Some(t0)));
        // A mark ahead of now (a window closed in fullscreen, plus its exit animation) keeps the gate shut.
        assert!(!native_gate_open(t0, false, Some(at(1000))));
        assert!(native_gate_open(at(2000), false, Some(at(1000))));
    }

    #[test]
    fn native_marks_at_start_and_end_of_held_changes() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut c: ModeChanger<u32> = ModeChanger::new();
        assert_eq!(c.native_mark(), None);
        let r = c.request(ModeReq { target: 3, mode: BK_WINDOW_EXCLUSIVE }).unwrap();
        c.applied_hold(r, BK_WINDOW_WINDOWED, true, t0);
        assert!(c.native_busy());
        assert_eq!(c.native_mark(), Some(t0));
        c.resized(at(100));
        assert_eq!(c.poll(at(1200), BK_WINDOW_EXCLUSIVE), None);
        assert!(!c.native_busy());
        assert_eq!(c.native_mark(), Some(at(1200)));
        // Without a hold (simple fullscreen) nothing is marked and the change is done once quiet.
        let r = c.request(ModeReq { target: 1, mode: BK_WINDOW_BORDERLESS }).unwrap();
        c.applied_hold(r, BK_WINDOW_WINDOWED, false, at(2000));
        assert!(!c.native_busy());
        c.resized(at(2010));
        assert_eq!(c.poll(at(2300), BK_WINDOW_BORDERLESS), None);
        assert!(!c.changing());
        assert_eq!(c.native_mark(), Some(at(1200)));
    }

    #[test]
    fn observe_marks_native_changes_nobody_asked_for() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut c: ModeChanger<u32> = ModeChanger::new();
        c.observe(false, t0);
        c.observe(false, at(10));
        assert_eq!(c.native_mark(), None);
        c.observe(true, at(20)); // the green title-bar button
        assert_eq!(c.native_mark(), Some(at(20)));
        // During a change brightkiln asked for, the change marks itself.
        let r = c.request(ModeReq { target: 0, mode: BK_WINDOW_WINDOWED }).unwrap();
        c.applied_hold(r, BK_WINDOW_BORDERLESS, true, at(100));
        c.observe(false, at(150));
        assert_eq!(c.native_mark(), Some(at(100)));
    }

    #[test]
    fn deferred_second_step_is_given_after_the_first_and_newer_requests_win() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut c: ModeChanger<u32> = ModeChanger::new();
        // Exclusive to (simple) borderless: leave native fullscreen first, then borderless.
        let r = c.request(ModeReq { target: 1, mode: BK_WINDOW_BORDERLESS }).unwrap();
        c.applied_hold(r.clone(), BK_WINDOW_EXCLUSIVE, true, t0);
        c.defer(r.clone());
        assert!(c.changing());
        c.resized(at(100));
        assert_eq!(c.poll(at(500), BK_WINDOW_WINDOWED), None); // held for MODE_HOLD
        assert_eq!(c.poll(at(1100), BK_WINDOW_WINDOWED), Some(r));
        // A request during the first step replaces the second step.
        let r = c.request(ModeReq { target: 1, mode: BK_WINDOW_BORDERLESS }).unwrap();
        c.applied_hold(r.clone(), BK_WINDOW_EXCLUSIVE, true, at(2000));
        c.defer(r);
        let m = ModeReq { target: 2, mode: BK_WINDOW_MAXIMIZED };
        assert_eq!(c.request(m.clone()), None);
        c.defer(ModeReq { target: 1, mode: BK_WINDOW_BORDERLESS }); // an older step does not replace it
        assert_eq!(c.poll(at(5100), BK_WINDOW_WINDOWED), Some(m));
        // A change held by the app-wide gate (no flight) comes back on every poll until it can be given.
        let mut c: ModeChanger<u32> = ModeChanger::new();
        let r = c.request(ModeReq { target: 3, mode: BK_WINDOW_EXCLUSIVE }).unwrap();
        c.defer(r.clone());
        assert!(c.changing());
        assert_eq!(c.poll(t0, BK_WINDOW_WINDOWED), Some(r));
    }

    #[test]
    fn failed_change_leaves_nothing_under_way() {
        let t0 = Instant::now();
        let mut c: ModeChanger<u32> = ModeChanger::new();
        let r = c.request(ModeReq { target: 1, mode: BK_WINDOW_BORDERLESS }).unwrap();
        c.applied_hold(r, BK_WINDOW_WINDOWED, false, t0);
        c.failed();
        assert!(!c.changing());
        assert_eq!(c.poll(t0 + Duration::from_secs(5), BK_WINDOW_WINDOWED), None);
    }

    #[test]
    fn restacked_window_counts_as_changing_until_quiet() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut c: ModeChanger<u32> = ModeChanger::new();
        c.restacked(t0);
        assert!(c.changing());
        assert!(!c.native_busy());
        c.resized(at(20));
        assert_eq!(c.poll(at(100), BK_WINDOW_BORDERLESS), None);
        assert!(c.changing());
        assert_eq!(c.poll(at(300), BK_WINDOW_BORDERLESS), None);
        assert!(!c.changing());
        // A request during it is held (its target is nobody's), then given.
        c.restacked(at(400));
        let r = ModeReq { target: 0, mode: BK_WINDOW_WINDOWED };
        assert_eq!(c.request(r.clone()), None);
        assert_eq!(c.poll(at(400 + 3100), BK_WINDOW_BORDERLESS), Some(r));
        // It never replaces a change under way.
        let r = c.request(ModeReq { target: 2, mode: BK_WINDOW_MAXIMIZED }).unwrap();
        c.applied_hold(r.clone(), BK_WINDOW_WINDOWED, false, at(4000));
        c.restacked(at(4001));
        assert_eq!(c.request(r), None); // equal to the flight's target: still the real change
    }

    #[test]
    fn size_changes_count_as_resizes_without_events() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut c: ModeChanger<u32> = ModeChanger::new();
        c.size(t0, (800, 600)); // the first look only notes the size
        let r = c.request(ModeReq { target: 1, mode: BK_WINDOW_BORDERLESS }).unwrap();
        c.applied_hold(r, BK_WINDOW_WINDOWED, false, t0);
        c.size(at(10), (800, 600));
        assert_eq!(c.poll(at(400), BK_WINDOW_BORDERLESS), None);
        assert!(c.changing()); // no resize seen: still under way
        c.size(at(500), (1512, 982));
        assert_eq!(c.poll(at(700), BK_WINDOW_BORDERLESS), None);
        assert!(c.changing()); // quiet for only 200 ms
        assert_eq!(c.poll(at(760), BK_WINDOW_BORDERLESS), None);
        assert!(!c.changing());
    }

    #[test]
    fn simple_stack_restacks_windows_that_entered_later() {
        let mut st: Vec<u32> = Vec::new();
        for id in [1, 2, 3, 4] {
            simple_push(&mut st, id);
        }
        simple_push(&mut st, 2); // entering again moves it to the end
        assert_eq!(st, [1, 3, 4, 2]);
        assert_eq!(simple_remove(&mut st, 3), [4, 2]);
        assert_eq!(st, [1, 4, 2]);
        assert_eq!(simple_remove(&mut st, 2), Vec::<u32>::new());
        assert_eq!(st, [1, 4]);
        assert_eq!(simple_remove(&mut st, 9), Vec::<u32>::new());
        assert_eq!(st, [1, 4]);
        assert_eq!(simple_remove(&mut st, 1), [4]);
        assert_eq!(st, [4]);
    }

    #[test]
    fn fits_monitor_allows_a_notch_but_not_a_transition() {
        let mon = (3024, 1964);
        assert!(fits_monitor((3024, 1964), mon));
        assert!(fits_monitor((3024, 1898), mon)); // below a camera notch
        assert!(fits_monitor((3025, 1966), mon));
        assert!(!fits_monitor((6048, 3798), mon)); // mid-transition reading
        assert!(!fits_monitor((480, 320), mon));
        assert!(!fits_monitor((3024, 1700), mon));
        assert!(!fits_monitor((3020, 1964), mon));
        assert!(!fits_monitor((u32::MAX, u32::MAX), (u32::MAX - 3, u32::MAX)));
    }

    fn look(native: bool, mode: u32, size: (u32, u32)) -> Look {
        Look { native, mode, size, monitor: Some((3024, 1964)) }
    }

    #[test]
    fn native_entry_is_done_only_when_the_window_got_there() {
        // The case seen on a Mac: exclusive read at once at the old size, then a size twice the screen, then the
        // screen; windowed asked for meanwhile is given only after that, and leaving waits for the window to leave.
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut c: ModeChanger<u32> = ModeChanger::new();
        let r = c.request(mode_req(BK_WINDOW_EXCLUSIVE)).unwrap();
        c.applied_hold(r, BK_WINDOW_WINDOWED, true, t0);
        c.expect(Arrive::Enter(BK_WINDOW_EXCLUSIVE));
        assert!(c.expecting());
        c.size(t0, (480, 320));
        c.look(at(50), &look(true, BK_WINDOW_EXCLUSIVE, (480, 320)));
        c.size(at(600), (482, 322));
        c.look(at(600), &look(true, BK_WINDOW_EXCLUSIVE, (482, 322)));
        // Quiet, held for MODE_HOLD and reporting the mode: done by the old rule, not here.
        assert_eq!(c.poll(at(1500), BK_WINDOW_EXCLUSIVE), None);
        assert!(c.native_busy());
        let w = mode_req(BK_WINDOW_WINDOWED);
        assert_eq!(c.request(w.clone()), None);
        c.size(at(1600), (6048, 3798));
        c.look(at(1600), &look(true, BK_WINDOW_BORDERLESS, (6048, 3798)));
        assert_eq!(c.poll(at(2000), BK_WINDOW_BORDERLESS), None);
        c.size(at(2100), (3024, 1898));
        c.look(at(2100), &look(true, BK_WINDOW_EXCLUSIVE, (3024, 1898)));
        assert_eq!(c.poll(at(2300), BK_WINDOW_EXCLUSIVE), None); // there for only 200 ms
        c.look(at(2360), &look(true, BK_WINDOW_EXCLUSIVE, (3024, 1898)));
        assert_eq!(c.poll(at(2360), BK_WINDOW_EXCLUSIVE), Some(w.clone()));
        // Leaving: a fullscreen reading does not count; the window out of fullscreen does.
        c.applied_hold(w, BK_WINDOW_EXCLUSIVE, true, at(2400));
        c.expect(Arrive::Leave);
        c.size(at(2500), (6048, 3798));
        c.look(at(2500), &look(true, BK_WINDOW_BORDERLESS, (6048, 3798)));
        assert_eq!(c.poll(at(3600), BK_WINDOW_BORDERLESS), None);
        c.size(at(3700), (960, 640));
        c.look(at(3700), &look(false, BK_WINDOW_WINDOWED, (960, 640)));
        assert_eq!(c.poll(at(3900), BK_WINDOW_WINDOWED), None);
        c.look(at(3960), &look(false, BK_WINDOW_WINDOWED, (960, 640)));
        assert_eq!(c.poll(at(3960), BK_WINDOW_WINDOWED), None);
        assert!(!c.changing());
    }

    #[test]
    fn native_arrival_is_forgotten_when_the_window_moves_on_and_times_out_late() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut c: ModeChanger<u32> = ModeChanger::new();
        let r = c.request(mode_req(BK_WINDOW_EXCLUSIVE)).unwrap();
        c.applied_hold(r, BK_WINDOW_WINDOWED, true, t0);
        c.expect(Arrive::Enter(BK_WINDOW_EXCLUSIVE));
        c.look(at(100), &look(true, BK_WINDOW_EXCLUSIVE, (3024, 1964)));
        c.look(at(900), &look(true, BK_WINDOW_EXCLUSIVE, (6048, 3798))); // a later transition reading
        c.look(at(1200), &look(true, BK_WINDOW_EXCLUSIVE, (3024, 1964)));
        assert_eq!(c.poll(at(1300), BK_WINDOW_EXCLUSIVE), None); // back for only 100 ms
                                                                 // A monitor size not known never counts; MODE_TIMEOUT does not end a native change, NATIVE_TIMEOUT does.
        let mut c: ModeChanger<u32> = ModeChanger::new();
        let r = c.request(mode_req(BK_WINDOW_EXCLUSIVE)).unwrap();
        c.applied_hold(r, BK_WINDOW_WINDOWED, true, t0);
        c.expect(Arrive::Enter(BK_WINDOW_EXCLUSIVE));
        let mut l = look(true, BK_WINDOW_EXCLUSIVE, (3024, 1964));
        l.monitor = None;
        c.look(at(100), &l);
        assert_eq!(c.poll(at(3500), BK_WINDOW_EXCLUSIVE), None);
        assert!(c.changing());
        assert_eq!(c.poll(at(8100), BK_WINDOW_EXCLUSIVE), None);
        assert!(!c.changing());
        // expect() with nothing under way (a change to the current mode) does nothing.
        let mut c: ModeChanger<u32> = ModeChanger::new();
        c.expect(Arrive::Leave);
        assert!(!c.expecting());
        assert!(Arrive::Leave.reached(&look(false, BK_WINDOW_MAXIMIZED, (10, 10))));
        assert!(!Arrive::Enter(BK_WINDOW_EXCLUSIVE).reached(&look(false, BK_WINDOW_EXCLUSIVE, (3024, 1964))));
    }

    // --- Mode changes held during another (ModeChanger) ---

    fn mode_req(m: u32) -> ModeReq<u32> {
        ModeReq { target: m, mode: m }
    }

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn a_mode_change_asked_for_during_another_waits_and_the_last_one_wins() {
        let t0 = Instant::now();
        let mut c: ModeChanger<u32> = ModeChanger::new();
        assert!(!c.changing());
        let r = c.request(mode_req(BK_WINDOW_BORDERLESS)).expect("nothing under way: applied at once");
        c.applied(r, BK_WINDOW_WINDOWED, t0);
        assert!(c.changing());
        assert!(c.request(mode_req(BK_WINDOW_MAXIMIZED)).is_none());
        assert!(c.request(mode_req(BK_WINDOW_WINDOWED)).is_none());
        // Reported and quiet after a resize, but into fullscreen: held for MODE_HOLD.
        c.resized(at(t0, 300));
        assert!(c.poll(at(t0, 700), BK_WINDOW_BORDERLESS).is_none());
        // Still resizing after the hold: it waits for MODE_QUIET.
        c.resized(at(t0, 1100));
        assert!(c.poll(at(t0, 1200), BK_WINDOW_BORDERLESS).is_none());
        assert!(c.changing());
        let r = c.poll(at(t0, 1360), BK_WINDOW_BORDERLESS).expect("settled: the held change is due");
        assert_eq!(r, mode_req(BK_WINDOW_WINDOWED));
        c.applied(r, BK_WINDOW_BORDERLESS, at(t0, 1360));
        assert!(c.changing());
        // No resize: done after MODE_TIMEOUT, and the window reports the mode asked for.
        assert!(c.poll(at(t0, 1360 + 2990), BK_WINDOW_WINDOWED).is_none() && c.changing());
        assert!(c.poll(at(t0, 1360 + 3010), BK_WINDOW_WINDOWED).is_none());
        assert!(!c.changing());
        // Nothing under way: the next change is applied at once.
        assert!(c.request(mode_req(BK_WINDOW_MAXIMIZED)).is_some());
    }

    #[test]
    fn asking_for_what_the_change_under_way_gives_drops_the_held_one() {
        let t0 = Instant::now();
        let mut c: ModeChanger<u32> = ModeChanger::new();
        let r = c.request(mode_req(BK_WINDOW_BORDERLESS)).unwrap();
        c.applied(r, BK_WINDOW_WINDOWED, t0);
        assert!(c.request(mode_req(BK_WINDOW_MAXIMIZED)).is_none());
        assert!(c.request(mode_req(BK_WINDOW_BORDERLESS)).is_none());
        c.resized(at(t0, 100));
        assert!(c.poll(at(t0, 1010), BK_WINDOW_BORDERLESS).is_none());
        assert!(!c.changing());
    }

    #[test]
    fn mode_changes_outside_fullscreen_need_no_hold_but_a_resize() {
        let t0 = Instant::now();
        let mut c: ModeChanger<u32> = ModeChanger::new();
        // The mode the window is already in: nothing to wait for.
        let r = c.request(mode_req(BK_WINDOW_WINDOWED)).unwrap();
        c.applied(r, BK_WINDOW_WINDOWED, t0);
        assert!(!c.changing());
        let r = c.request(mode_req(BK_WINDOW_MAXIMIZED)).unwrap();
        c.applied(r, BK_WINDOW_WINDOWED, t0);
        assert!(c.request(mode_req(BK_WINDOW_WINDOWED)).is_none());
        // Reported, but no resize yet: not done.
        assert!(c.poll(at(t0, 500), BK_WINDOW_MAXIMIZED).is_none() && c.changing());
        c.resized(at(t0, 510));
        assert!(c.poll(at(t0, 700), BK_WINDOW_MAXIMIZED).is_none());
        assert_eq!(c.poll(at(t0, 770), BK_WINDOW_MAXIMIZED), Some(mode_req(BK_WINDOW_WINDOWED)));
        // A resize from before a change started is not counted for it.
        let r = c.request(mode_req(BK_WINDOW_WINDOWED)).unwrap();
        c.applied(r, BK_WINDOW_MAXIMIZED, at(t0, 800));
        assert!(c.poll(at(t0, 1100), BK_WINDOW_WINDOWED).is_none() && c.changing());
    }

    #[test]
    fn a_window_that_settles_in_another_mode_is_asked_again() {
        let t0 = Instant::now();
        let mut c: ModeChanger<u32> = ModeChanger::new();
        let r = c.request(mode_req(BK_WINDOW_WINDOWED)).unwrap();
        c.applied(r, BK_WINDOW_BORDERLESS, t0);
        c.resized(at(t0, 400));
        // Left fullscreen, but the system put back the maximized state: windowed is given again.
        assert_eq!(c.poll(at(t0, 1010), BK_WINDOW_MAXIMIZED), Some(mode_req(BK_WINDOW_WINDOWED)));
        assert!(c.changing());
        for n in 0..MODE_RETRIES {
            let r = mode_req(BK_WINDOW_WINDOWED);
            c.applied(r, BK_WINDOW_MAXIMIZED, at(t0, 2000 + 4000 * n as u64));
            let after = at(t0, 2000 + 4000 * n as u64 + 3010);
            let again = c.poll(after, BK_WINDOW_MAXIMIZED);
            if n + 1 < MODE_RETRIES {
                assert_eq!(again, Some(mode_req(BK_WINDOW_WINDOWED)));
            } else {
                assert!(again.is_none(), "the retries are used up");
            }
        }
        assert!(!c.changing());
        // Settled in the mode asked for: nothing more.
        let r = c.request(mode_req(BK_WINDOW_MAXIMIZED)).unwrap();
        c.applied(r, BK_WINDOW_WINDOWED, t0);
        c.resized(at(t0, 100));
        assert!(c.poll(at(t0, 400), BK_WINDOW_MAXIMIZED).is_none() && !c.changing());
    }

    #[test]
    fn an_input_notes_resizes_for_the_change_under_way() {
        let t0 = Instant::now();
        let mut inp = Input::new();
        let r = inp.modes.request(ModeReq { target: ModeTarget::Windowed { maximized: true }, mode: 2 }).unwrap();
        inp.modes.applied(r, BK_WINDOW_WINDOWED, t0);
        inp.translate(&WindowEvent::Resized(winit::dpi::PhysicalSize::new(300, 200)), (300, 200), (300, 200));
        let later = Instant::now() + MODE_QUIET + Duration::from_millis(10);
        assert!(inp.modes.poll(later, BK_WINDOW_MAXIMIZED).is_none());
        assert!(!inp.modes.changing());
    }

    use super::*;
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, TouchPhase};

    fn dev() -> DeviceId {
        DeviceId::dummy()
    }

    fn kinds(v: &[InputEvent]) -> Vec<u32> {
        v.iter().map(|e| e.kind).collect()
    }

    const WIN: (u32, u32) = (200, 100);
    const FB: (u32, u32) = (100, 50);

    fn resize_to(inp: &mut Input, w: u32, h: u32) -> Vec<InputEvent> {
        inp.translate(&WindowEvent::Resized(winit::dpi::PhysicalSize::new(w, h)), (w, h), FB)
    }

    #[test]
    fn a_fixed_surface_reports_the_window_size_and_scales_the_mouse() {
        let mut inp = Input::new();
        inp.set_scale(2.0);
        let e = resize_to(&mut inp, 200, 100).remove(0);
        assert_eq!((e.kind, e.a, e.b, e.c, e.d, e.fx), (BK_EV_RESIZED, 200, 100, 100, 50, 2.0));
        let m = moved(&mut inp, 150.0, 90.0);
        assert_eq!((m.a, m.b), (75, 45));
        // a window with no area is still reported, as before
        assert_eq!(resize_to(&mut inp, 0, 0).len(), 1);
    }

    #[test]
    fn a_following_surface_keeps_its_size_beyond_the_largest_side() {
        let mut inp = Input::new();
        inp.set_follow(Some(true));
        inp.set_max_side(150);
        assert!(resize_to(&mut inp, 200, 100).is_empty()); // too wide for the device: no event, the size stays
        assert_eq!(inp.target((200, 100), FB), FB);
        let e = resize_to(&mut inp, 150, 100).remove(0);
        assert_eq!((e.a, e.b), (150, 100));
        inp.set_follow(None);
        assert_eq!(resize_to(&mut inp, 200, 100).len(), 1); // a fixed surface is not limited
    }

    #[test]
    fn a_following_surface_reports_its_own_size_and_maps_the_mouse_to_it() {
        let mut inp = Input::new();
        inp.set_scale(2.0);
        inp.set_follow(Some(true));
        let e = resize_to(&mut inp, 200, 100).remove(0);
        assert_eq!((e.a, e.b, e.c, e.d, e.fx), (200, 100, 100, 50, 2.0));
        let m = moved(&mut inp, 150.0, 90.0); // one surface pixel per screen pixel
        assert_eq!((m.a, m.b), (150, 90));
        inp.set_follow(Some(false));
        let e = resize_to(&mut inp, 200, 100).remove(0);
        assert_eq!((e.a, e.b, e.c, e.d), (100, 50, 100, 50));
        let m = moved(&mut inp, 151.0, 91.0); // one surface pixel per logical pixel
        assert_eq!((m.a, m.b), (75, 45));
        assert!(resize_to(&mut inp, 0, 0).is_empty(), "no area: the surface keeps its size");
    }

    #[test]
    fn size_limits_with_zero_sides() {
        use winit::dpi::LogicalSize;
        assert_eq!(min_limit((0, 0)), None);
        assert_eq!(min_limit((0, 50)), Some(LogicalSize::new(1, 50)));
        assert_eq!(max_limit((0, 0)), None);
        assert_eq!(max_limit((300, 0)), Some(LogicalSize::new(300, NO_MAX)));
    }

    fn moved(inp: &mut Input, x: f64, y: f64) -> InputEvent {
        let ev = WindowEvent::CursorMoved { device_id: dev(), position: PhysicalPosition::new(x, y) };
        inp.translate(&ev, WIN, FB).remove(0)
    }

    #[test]
    fn a_typed_key_gives_a_key_event_and_a_text_event() {
        let mut inp = Input::new();
        let ev = inp.key_input(true, false, keys::BK_K_A, 30, "a");
        assert_eq!(kinds(&ev), vec![BK_EV_KEYDOWN, BK_EV_TEXTINPUT]);
        assert_eq!((ev[0].a, ev[0].b, ev[0].c, ev[0].text_str()), (keys::BK_K_A, 30, 0, "a"));
        assert_eq!(ev[1].text_str(), "a");
        let up = inp.key_input(false, false, keys::BK_K_A, 30, "");
        assert_eq!(kinds(&up), vec![BK_EV_KEYUP]);
    }

    #[test]
    fn control_characters_are_keys_but_not_text() {
        let mut inp = Input::new();
        for (key, text) in [
            (keys::BK_K_RETURN, "\r"),
            (keys::BK_K_BACKSPACE, "\u{8}"),
            (keys::BK_K_ESCAPE, "\u{1b}"),
            (keys::BK_K_TAB, "\t"),
        ] {
            assert_eq!(kinds(&inp.key_input(true, false, key, 0, text)), vec![BK_EV_KEYDOWN], "key {key}");
        }
        assert_eq!(kinds(&inp.key_input(true, false, keys::BK_K_F5, 0, "")), vec![BK_EV_KEYDOWN]);
    }

    #[test]
    fn repeats_are_text_but_only_keys_when_asked() {
        let mut inp = Input::new();
        assert_eq!(kinds(&inp.key_input(true, true, keys::BK_K_A, 30, "a")), vec![BK_EV_TEXTINPUT]);
        inp.set_repeat(true);
        let ev = inp.key_input(true, true, keys::BK_K_A, 30, "a");
        assert_eq!(kinds(&ev), vec![BK_EV_KEYDOWN, BK_EV_TEXTINPUT]);
        assert_eq!(ev[0].c, 1, "a repeated key says so");
    }

    #[test]
    fn shortcuts_with_ctrl_or_super_are_not_text_but_alt_and_shift_are() {
        let mut inp = Input::new();
        inp.key_input(true, false, keys::BK_K_LCTRL, 0, "");
        assert_eq!(kinds(&inp.key_input(true, false, keys::BK_K_A, 30, "a")), vec![BK_EV_KEYDOWN]);
        inp.key_input(false, false, keys::BK_K_LCTRL, 0, "");
        inp.key_input(true, false, keys::BK_K_LSUPER, 0, "");
        assert_eq!(kinds(&inp.key_input(true, false, keys::BK_K_A, 30, "a")), vec![BK_EV_KEYDOWN]);
        inp.key_input(false, false, keys::BK_K_LSUPER, 0, "");
        inp.key_input(true, false, keys::BK_K_LALT, 0, "");
        inp.key_input(true, false, keys::BK_K_LSHIFT, 0, "");
        assert_eq!(kinds(&inp.key_input(true, false, keys::BK_K_A, 30, "A")), vec![BK_EV_KEYDOWN, BK_EV_TEXTINPUT]);
    }

    #[test]
    fn modifier_keys_set_and_clear_the_mask_even_with_two_of_a_kind() {
        let mut inp = Input::new();
        assert_eq!(
            inp.key_input(true, false, keys::BK_K_LSHIFT, 0, "")[0].mods,
            BK_MOD_SHIFT,
            "on the key's own event"
        );
        inp.key_input(true, false, keys::BK_K_RSHIFT, 0, "");
        inp.key_input(true, false, keys::BK_K_LCTRL, 0, "");
        assert_eq!(inp.key_input(true, false, keys::BK_K_X, 0, "x")[0].mods, BK_MOD_SHIFT | BK_MOD_CTRL);
        inp.key_input(false, false, keys::BK_K_LSHIFT, 0, "");
        assert_eq!(
            inp.key_input(true, false, keys::BK_K_X, 0, "X")[0].mods,
            BK_MOD_SHIFT | BK_MOD_CTRL,
            "right shift still held"
        );
        inp.key_input(false, false, keys::BK_K_RSHIFT, 0, "");
        assert_eq!(inp.key_input(true, false, keys::BK_K_X, 0, "x")[0].mods, BK_MOD_CTRL);
        // the OS's own report wins
        inp.translate(&WindowEvent::ModifiersChanged(ModifiersState::ALT.into()), WIN, FB);
        assert_eq!(inp.key_input(true, false, keys::BK_K_X, 0, "x")[0].mods, BK_MOD_ALT);
    }

    #[test]
    fn an_unknown_key_is_reported_as_zero_and_not_tracked() {
        let mut inp = Input::new();
        let ev = inp.key_input(true, false, 0, 777, "");
        assert_eq!((ev[0].a, ev[0].b), (0, 777), "the scancode is still there");
        inp.deliver(&ev[0]);
        assert!(inp.pressed_keys().is_empty());
    }

    #[test]
    fn the_state_follows_the_events_the_program_has_been_given() {
        let mut inp = Input::new();
        let down = |k| InputEvent::new(BK_EV_KEYDOWN, k, 0, 0, 0, BK_MOD_SHIFT);
        inp.deliver(&down(keys::BK_K_W));
        inp.deliver(&down(keys::BK_K_A));
        assert!(inp.key_down(keys::BK_K_W) && inp.key_down(keys::BK_K_A) && !inp.key_down(keys::BK_K_S));
        assert_eq!(inp.pressed_keys(), vec![keys::BK_K_A, keys::BK_K_W]);
        inp.deliver(&InputEvent::new(BK_EV_KEYUP, keys::BK_K_W, 0, 0, 0, 0));
        assert_eq!(inp.pressed_keys(), vec![keys::BK_K_A]);
        assert_eq!(inp.pointer().mods, 0, "the mask is that of the latest event");

        inp.deliver(&InputEvent::new(BK_EV_MOUSEMOTION, 40, 30, 1, 1, 0));
        inp.deliver(&InputEvent::new(BK_EV_MOUSEDOWN, 1, 41, 31, 0, 0));
        inp.deliver(&InputEvent::new(BK_EV_MOUSEDOWN, 3, 41, 31, 0, 0));
        let p = inp.pointer();
        assert_eq!((p.x, p.y, p.buttons, p.inside), (41, 31, 0b101, true));
        inp.deliver(&InputEvent::new(BK_EV_MOUSEUP, 1, 42, 32, 0, 0));
        assert_eq!(inp.pointer().buttons, 0b100);
        inp.deliver(&InputEvent::new(BK_EV_MOUSELEAVE, 42, 32, 0, 0, 0));
        assert!(!inp.pointer().inside);
    }

    #[test]
    fn losing_focus_releases_everything_because_the_releases_will_never_arrive() {
        let mut inp = Input::new();
        inp.deliver(&InputEvent::new(BK_EV_FOCUSGAINED, 0, 0, 0, 0, 0));
        assert!(inp.pointer().focused);
        inp.deliver(&InputEvent::new(BK_EV_KEYDOWN, keys::BK_K_W, 0, 0, 0, 0));
        inp.deliver(&InputEvent::new(BK_EV_MOUSEDOWN, 1, 5, 5, 0, 0));
        inp.deliver(&InputEvent::new(BK_EV_FOCUSLOST, 0, 0, 0, 0, 0));
        assert!(inp.pressed_keys().is_empty());
        assert_eq!(inp.pointer().buttons, 0);
        assert!(!inp.pointer().focused);
    }

    #[test]
    fn motion_reports_position_in_window_coordinates_and_movement_since_the_last() {
        let mut inp = Input::new();
        let first = moved(&mut inp, 100.0, 60.0); // the window is twice the framebuffer's size
        assert_eq!(
            (first.a, first.b, first.c, first.d),
            (50, 30, 0, 0),
            "no movement before there is a previous position"
        );
        let second = moved(&mut inp, 110.0, 50.0);
        assert_eq!((second.a, second.b, second.c, second.d), (55, 25, 5, -5));
        inp.translate(&WindowEvent::CursorLeft { device_id: dev() }, WIN, FB);
        let after = moved(&mut inp, 10.0, 10.0);
        assert_eq!((after.c, after.d), (0, 0), "re-entering does not report a jump");
    }

    #[test]
    fn buttons_and_wheel_carry_the_pointer_position() {
        let mut inp = Input::new();
        moved(&mut inp, 100.0, 60.0);
        let click =
            WindowEvent::MouseInput { device_id: dev(), state: ElementState::Pressed, button: MouseButton::Right };
        let e = inp.translate(&click, WIN, FB).remove(0);
        assert_eq!((e.kind, e.a, e.b, e.c), (BK_EV_MOUSEDOWN, 3, 50, 30));
        let other =
            WindowEvent::MouseInput { device_id: dev(), state: ElementState::Released, button: MouseButton::Other(2) };
        assert_eq!(inp.translate(&other, WIN, FB)[0].a, 8, "buttons beyond the five named ones are numbered from 6");

        let lines = WindowEvent::MouseWheel {
            device_id: dev(),
            delta: MouseScrollDelta::LineDelta(0.0, -2.0),
            phase: TouchPhase::Moved,
        };
        let w = inp.translate(&lines, WIN, FB).remove(0);
        assert_eq!((w.kind, w.fx, w.fy, w.c, w.a, w.b), (BK_EV_MOUSEWHEEL, 0.0, -2.0, 0, 50, 30));
        let pixels = WindowEvent::MouseWheel {
            device_id: dev(),
            delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(10.0, 40.0)),
            phase: TouchPhase::Moved,
        };
        let w = inp.translate(&pixels, WIN, FB).remove(0);
        assert_eq!((w.fx, w.fy, w.c), (0.5, 2.0, 1), "pixels become lines, and the event says it was precise");
    }

    #[test]
    fn focus_enter_leave_and_dropped_files() {
        let mut inp = Input::new();
        assert_eq!(kinds(&inp.translate(&WindowEvent::Focused(true), WIN, FB)), vec![BK_EV_FOCUSGAINED]);
        assert_eq!(kinds(&inp.translate(&WindowEvent::Focused(false), WIN, FB)), vec![BK_EV_FOCUSLOST]);
        assert_eq!(
            kinds(&inp.translate(&WindowEvent::CursorEntered { device_id: dev() }, WIN, FB)),
            vec![BK_EV_MOUSEENTER]
        );
        let drop = inp.translate(&WindowEvent::DroppedFile("/tmp/héllo wörld.png".into()), WIN, FB).remove(0);
        assert_eq!((drop.kind, drop.text_str()), (BK_EV_DROPFILE, "/tmp/héllo wörld.png"));
    }

    #[test]
    fn dropped_and_hovered_files_are_numbered_in_their_drop_and_keep_their_full_path() {
        let mut inp = Input::new();
        let file = |inp: &mut Input, ev: WindowEvent| inp.translate(&ev, WIN, FB).remove(0);
        let h0 = file(&mut inp, WindowEvent::HoveredFile("/a/one.png".into()));
        let h1 = file(&mut inp, WindowEvent::HoveredFile("/a/two.png".into()));
        assert_eq!((h0.kind, h0.a, h0.c, h0.d, h0.text_str()), (BK_EV_DROPHOVER, 0, 1, 10, "/a/one.png"));
        assert_eq!((h1.kind, h1.a, h1.c), (BK_EV_DROPHOVER, 1, 2));
        let d0 = file(&mut inp, WindowEvent::DroppedFile("/a/one.png".into()));
        let d1 = file(&mut inp, WindowEvent::DroppedFile("/a/two.png".into()));
        assert_eq!((d0.kind, d0.a, d0.c), (BK_EV_DROPFILE, 0, 3), "a drop after a hover starts again at 0");
        assert_eq!((d1.a, d1.c), (1, 4));
        assert_eq!(inp.drop_path(4).as_deref(), Some(std::path::Path::new("/a/two.png")));
        // Any other event ends the drop: the next file starts a new one.
        assert!(inp.translate(&WindowEvent::Focused(true), WIN, FB).len() == 1);
        let d2 = file(&mut inp, WindowEvent::DroppedFile("/b".into()));
        assert_eq!((d2.a, d2.c), (0, 5));
        let cancel = inp.translate(&WindowEvent::HoveredFileCancelled, WIN, FB);
        assert_eq!(kinds(&cancel), vec![BK_EV_DROPCANCEL]);
        assert_eq!((cancel[0].a, cancel[0].c, cancel[0].d), (0, 0, 0));
    }

    /// A window system that hands out one redraw before each wait, and to the first of `order` that is asked for.
    #[test]
    fn every_window_gets_its_turn_whichever_the_system_picks() {
        for order in [[1, 2, 3], [3, 2, 1], [2, 3, 1]] {
            let (mut rounds, mut asked, mut drawn) = (Rounds::new(), Vec::new(), [0; 4]);
            for _ in 0..30 {
                if rounds.over() {
                    rounds.waiting = vec![1, 2, 3];
                    asked = vec![1, 2, 3];
                }
                let id = *order.iter().find(|&id| asked.contains(id)).expect("a round always asks for one");
                asked.retain(|&a| a != id);
                rounds.drawn(id);
                drawn[id] += 1;
            }
            assert_eq!(drawn, [0, 10, 10, 10], "{order:?}");
        }
    }

    #[test]
    fn a_window_that_is_never_drawn_does_not_hold_up_the_round() {
        let mut rounds = Rounds::new();
        assert!(rounds.over());
        rounds.waiting = vec![1, 2];
        rounds.drawn(1);
        assert!(!rounds.over(), "the other may still come");
        assert!(rounds.over(), "it did not");
        rounds.waiting = vec![1, 2];
        rounds.drawn(3); // not asked for: a system redraw of a window the loop does not draw
        assert!(rounds.over());
    }

    #[test]
    fn a_frame_that_was_not_shown_waits_for_the_rest_of_its_time() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(unshown_wait(true, t0, t0), Duration::ZERO);
        assert_eq!(unshown_wait(false, t0, t0), FALLBACK_FRAME);
        assert_eq!(unshown_wait(false, t0, t0 + ms(6)), FALLBACK_FRAME - ms(6));
        // one that took its time already, waiting in vain for the screen
        assert_eq!(unshown_wait(false, t0, t0 + ms(1000)), Duration::ZERO);
        assert_eq!(unshown_wait(false, t0 + ms(5), t0), FALLBACK_FRAME);
    }

    #[test]
    fn a_change_no_event_told_is_told_once() {
        let mut inp = Input::new();
        inp.set_id(7);
        let at = |w, h, scale| Told { size: (w, h), scale };
        // a new window: its first size, and the focus it opened with
        let v = inp.missed(at(200, 100, 2.0), true);
        assert_eq!(kinds(&v), vec![BK_EV_RESIZED, BK_EV_FOCUSGAINED]);
        assert_eq!((v[0].a, v[0].b, v[0].c, v[0].d, v[0].fx, v[0].window), (200, 100, 100, 50, 2.0, 7));
        assert!(inp.missed(at(200, 100, 2.0), true).is_empty());
        // told by an event: nothing is missing
        assert_eq!(size_event(&mut inp, 300, 200).len(), 1);
        assert!(inp.missed(at(300, 200, 2.0), true).is_empty());
        assert_eq!(kinds(&inp.translate(&WindowEvent::Focused(false), WIN, FB)), vec![BK_EV_FOCUSLOST]);
        assert!(inp.missed(at(300, 200, 2.0), false).is_empty());
        // each alone: the scale (at the same size), the size, the focus
        let v = inp.missed(at(300, 200, 1.0), false);
        assert_eq!((kinds(&v), v[0].fx, v[0].c), (vec![BK_EV_RESIZED], 1.0, 300));
        assert_eq!(kinds(&inp.missed(at(320, 200, 1.0), false)), vec![BK_EV_RESIZED]);
        assert_eq!(kinds(&inp.missed(at(320, 200, 1.0), true)), vec![BK_EV_FOCUSGAINED]);
        assert!(inp.missed(at(320, 200, 1.0), true).is_empty());
    }

    #[test]
    fn a_size_told_before_the_window_had_it_is_not_told_again() {
        let mut inp = Input::new();
        let ev = WindowEvent::Resized(winit::dpi::PhysicalSize::new(300, 200));
        assert_eq!(inp.translate(&ev, (200, 100), FB).len(), 1); // the window still says its old size
        assert!(inp.missed(Told { size: (300, 200), scale: 1.0 }, false).is_empty());
        assert_eq!(inp.missed(Told { size: (200, 100), scale: 1.0 }, false).len(), 1);
    }

    #[test]
    fn an_event_that_comes_after_all_is_not_told_again() {
        let mut inp = Input::new();
        assert_eq!(inp.missed(Told { size: (300, 200), scale: 1.0 }, true).len(), 2);
        assert!(size_event(&mut inp, 300, 200).is_empty());
        assert!(inp.translate(&WindowEvent::Focused(true), WIN, FB).is_empty());
        // a size is never told twice in a row, and of the focus only the one that was late is left out
        assert!(size_event(&mut inp, 300, 200).is_empty());
        assert_eq!(inp.translate(&WindowEvent::Focused(true), WIN, FB).len(), 1);
        // and another one is news
        assert_eq!(inp.missed(Told { size: (310, 200), scale: 1.0 }, false).len(), 2);
        assert_eq!(size_event(&mut inp, 320, 200).len(), 1);
        assert_eq!(inp.translate(&WindowEvent::Focused(true), WIN, FB).len(), 1);
    }

    #[test]
    fn a_new_windows_size_said_twice_is_told_once() {
        // Windows: the size winit makes the window with, the size asked for, and that again once the window is made
        let mut inp = Input::new();
        assert_eq!(size_event(&mut inp, 952, 734).len(), 1);
        assert_eq!(size_event(&mut inp, 480, 160).len(), 1);
        assert!(size_event(&mut inp, 480, 160).is_empty());
        assert_eq!(size_event(&mut inp, 500, 180).len(), 1);
        assert_eq!(size_event(&mut inp, 480, 160).len(), 1, "a size had before is news again");
    }

    #[test]
    fn a_scale_and_the_size_it_comes_with_are_told_once() {
        // (a change of scale cannot be built outside winit: this is what `translate` does for one)
        let scale_event = |inp: &mut Input, scale: f64, w: u32, h: u32| {
            inp.set_scale(scale);
            let mut v: Vec<InputEvent> = inp.resized((w, h)).into_iter().collect();
            inp.size_told(&mut v, (w, h));
            v
        };
        // the system's pair for a new window, then a size of its own
        let mut inp = Input::new();
        assert_eq!(scale_event(&mut inp, 2.0, 960, 320).len(), 1);
        assert!(size_event(&mut inp, 960, 320).is_empty());
        assert_eq!(size_event(&mut inp, 1000, 360).len(), 1);
        // the pair after `missed` has told both
        let mut inp = Input::new();
        assert_eq!(inp.missed(Told { size: (960, 320), scale: 2.0 }, false).len(), 1);
        assert!(scale_event(&mut inp, 2.0, 960, 320).is_empty());
        assert!(size_event(&mut inp, 960, 320).is_empty());
        // another scale is news, and so is the size when the window keeps its logical one
        assert_eq!(scale_event(&mut inp, 1.0, 960, 320).len(), 1);
        assert_eq!(size_event(&mut inp, 480, 160).len(), 1);
        assert!(inp.missed(Told { size: (480, 160), scale: 1.0 }, false).is_empty());
    }

    #[test]
    fn a_missed_loss_of_focus_lets_the_modifiers_go() {
        let mut inp = Input::new();
        assert!(inp.missed(Told { size: WIN, scale: 1.0 }, true).len() == 2);
        inp.key_input(true, false, keys::BK_K_LSHIFT, 0, "");
        let v = inp.missed(Told { size: WIN, scale: 1.0 }, false);
        assert_eq!((kinds(&v), v[0].mods), (vec![BK_EV_FOCUSLOST], 0));
        let v = inp.key_input(true, false, keys::BK_K_A, 0, "a");
        assert_eq!(v[0].mods, 0);
    }

    fn size_event(inp: &mut Input, w: u32, h: u32) -> Vec<InputEvent> {
        inp.translate(&WindowEvent::Resized(winit::dpi::PhysicalSize::new(w, h)), (w, h), FB)
    }

    #[test]
    fn a_long_dropped_path_is_cut_in_the_event_but_kept_whole_by_serial() {
        let mut inp = Input::new();
        let long = format!("/{}/end.txt", "dé".repeat(400)); // 1209 bytes
        let e = inp.translate(&WindowEvent::DroppedFile(long.clone().into()), WIN, FB).remove(0);
        assert_eq!(e.d as usize, long.len());
        assert!(e.text_str().len() < BK_TEXT_CAP && long.starts_with(e.text_str()));
        assert_eq!(inp.drop_path(e.c as u32), Some(long.into()));
        assert_eq!(inp.drop_path(0), None);
        assert_eq!(inp.drop_path(2), None);
    }

    #[test]
    fn only_the_last_paths_are_kept() {
        let mut inp = Input::new();
        for i in 0..DROP_KEEP + 10 {
            inp.translate(&WindowEvent::DroppedFile(format!("/f{i}").into()), WIN, FB);
        }
        assert_eq!(inp.drop_path(10), None, "the oldest are forgotten");
        assert_eq!(inp.drop_path(11).as_deref(), Some(std::path::Path::new("/f10")));
        assert_eq!(inp.drop_path((DROP_KEEP + 10) as u32), Some(format!("/f{}", DROP_KEEP + 9).into()));
    }

    #[cfg(unix)]
    #[test]
    fn a_dropped_path_that_is_not_utf8_is_kept_as_its_bytes() {
        use std::os::unix::ffi::OsStrExt;
        let mut inp = Input::new();
        let raw = std::path::Path::new(std::ffi::OsStr::from_bytes(b"/tmp/caf\xe9.png"));
        let e = inp.translate(&WindowEvent::DroppedFile(raw.to_path_buf()), WIN, FB).remove(0);
        assert_eq!(e.d, 13, "the length C gets: the bytes");
        assert_eq!(e.text_str(), "/tmp/caf\u{FFFD}.png", "the event's text is UTF-8");
        assert_eq!(inp.drop_path(e.c as u32).as_deref(), Some(raw));
    }

    #[test]
    fn drop_serials_start_again_before_they_turn_negative() {
        let mut inp = Input::new();
        inp.drop_serial = i32::MAX as u32 - 1;
        let a = inp.translate(&WindowEvent::DroppedFile("/a".into()), WIN, FB).remove(0);
        let b = inp.translate(&WindowEvent::DroppedFile("/b".into()), WIN, FB).remove(0);
        assert_eq!((a.c, b.c), (i32::MAX, 1));
        assert_eq!(inp.drop_path(1).as_deref(), Some(std::path::Path::new("/b")));
    }

    #[test]
    fn text_is_cut_at_a_character_boundary_not_in_the_middle_of_one() {
        let long = "é".repeat(400); // 800 bytes
        let e = InputEvent::default().with_text(&long);
        let s = e.text_str();
        assert!(s.len() < BK_TEXT_CAP && s.len() >= BK_TEXT_CAP - 2, "kept as much as fits: {}", s.len());
        assert!(s.chars().all(|c| c == 'é'), "no broken character at the end");
    }

    #[test]
    fn every_event_carries_its_window_id() {
        let mut inp = Input::new();
        inp.set_id(7);
        let moved = moved(&mut inp, 10.0, 10.0);
        assert_eq!(moved.window, 7);
        let resized = resize_to(&mut inp, 300, 200);
        assert!(resized.iter().all(|e| e.window == 7), "{resized:?}");
        inp.push(InputEvent::new(BK_EV_QUIT, 0, 0, 0, 0, 0));
        assert_eq!(inp.next().map(|e| (e.kind, e.window)), Some((BK_EV_QUIT, 7)));
        assert_eq!(InputEvent::default().window, 0);
    }

    fn key(kind: u32, k: i32, mods: u32) -> InputEvent {
        InputEvent::new(kind, k, 0, 0, 0, mods)
    }

    #[test]
    fn a_short_queue_keeps_every_motion_event() {
        let mut inp = Input::new();
        for x in 0..10 {
            inp.enqueue(InputEvent::new(BK_EV_MOUSEMOTION, x, 0, 1, 0, 0));
        }
        assert_eq!(inp.queued(), 10, "a program polling every frame sees every point (a paint stroke needs them)");
    }

    #[test]
    fn a_backlog_merges_motion_and_size_changes_in_a_row() {
        let mut inp = Input::new();
        for _ in 0..QUEUE_MERGE_FROM {
            inp.enqueue(key(BK_EV_TEXTINPUT, 0, 0));
        }
        for x in 1..=10 {
            inp.enqueue(InputEvent::new(BK_EV_MOUSEMOTION, x, 2 * x, 1, 2, 0));
        }
        assert_eq!(inp.queued(), QUEUE_MERGE_FROM + 1);
        inp.enqueue(InputEvent::new(BK_EV_MOUSEMOTION, 50, 50, 1, 1, BK_MOD_SHIFT)); // other mods: not merged
        inp.enqueue(InputEvent::new(BK_EV_RESIZED, 300, 200, 300, 200, BK_MOD_SHIFT));
        inp.enqueue(InputEvent::new(BK_EV_RESIZED, 320, 240, 320, 240, BK_MOD_SHIFT));
        assert_eq!(inp.queued(), QUEUE_MERGE_FROM + 3);
        let all: Vec<InputEvent> = std::iter::from_fn(|| inp.next()).collect();
        let m = all[QUEUE_MERGE_FROM];
        assert_eq!((m.kind, m.a, m.b, m.c, m.d), (BK_EV_MOUSEMOTION, 10, 20, 10, 20), "last position, summed movement");
        let r = all[QUEUE_MERGE_FROM + 2];
        assert_eq!((r.kind, r.a, r.b), (BK_EV_RESIZED, 320, 240), "the last size");
        assert_eq!(inp.pointer().x, 50);
    }

    #[test]
    fn a_full_queue_drops_the_oldest_but_keeps_the_state_right_and_never_drops_quit_or_resized() {
        let mut inp = Input::new();
        inp.enqueue(key(BK_EV_KEYDOWN, keys::BK_K_X, 0));
        assert!(inp.next().is_some());
        assert!(inp.key_down(keys::BK_K_X));
        inp.enqueue(key(BK_EV_QUIT, 0, 0));
        inp.enqueue(InputEvent::new(BK_EV_RESIZED, 64, 48, 64, 48, 0));
        inp.enqueue(key(BK_EV_KEYUP, keys::BK_K_X, 0)); // will be dropped, but must still release X
        inp.enqueue(key(BK_EV_KEYDOWN, keys::BK_K_Y, 0)); // dropped: Y counts as held
        inp.enqueue(InputEvent::new(BK_EV_DROPFILE, 0, 0, 1, 2, 0)); // never dropped
        for i in 0..QUEUE_CAP as i32 {
            // alternating mods, so nothing merges
            inp.enqueue(InputEvent::new(BK_EV_MOUSEMOTION, i, i, 1, 1, (i as u32) & 1));
        }
        assert_eq!(inp.queued(), QUEUE_CAP);
        assert!(!inp.key_down(keys::BK_K_X), "the dropped release still released the key");
        assert!(inp.key_down(keys::BK_K_Y), "the dropped press still counts");
        let all: Vec<InputEvent> = std::iter::from_fn(|| inp.next()).collect();
        assert_eq!((all[0].kind, all[1].kind, all[2].kind), (BK_EV_QUIT, BK_EV_RESIZED, BK_EV_DROPFILE), "kept");
        assert_eq!(all.last().map(|e| e.a), Some(QUEUE_CAP as i32 - 1), "the newest events are kept");
        assert!(all.iter().all(|e| e.kind != BK_EV_KEYUP && e.kind != BK_EV_KEYDOWN));
    }

    #[test]
    fn window_ids_are_new_each_time() {
        let a = next_window_id();
        let b = next_window_id();
        assert!(a >= 1 && b > a);
    }

    // ---------------------------------------------------------------- frame-callback bookkeeping

    struct Counting {
        frames: Rc<Cell<u32>>,
        dropped: Rc<Cell<u32>>,
        answer: bool,
    }

    impl FrameDriver for Counting {
        fn translate(&mut self, _ev: &WindowEvent) -> Vec<InputEvent> {
            Vec::new()
        }
        fn deliver(&mut self, _e: &InputEvent) {}
        fn frame(&mut self) -> Result<bool, String> {
            self.frames.set(self.frames.get() + 1);
            Ok(self.answer)
        }
    }

    impl Drop for Counting {
        fn drop(&mut self) {
            self.dropped.set(self.dropped.get() + 1);
        }
    }

    type Counted = (Box<dyn FrameDriver>, Rc<Cell<u32>>, Rc<Cell<u32>>);

    fn counting(answer: bool) -> Counted {
        let (frames, dropped) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        (Box::new(Counting { frames: frames.clone(), dropped: dropped.clone(), answer }), frames, dropped)
    }

    #[test]
    fn a_frame_callback_is_dropped_once_when_replaced_cleared_or_its_window_goes() {
        let id = WindowId::from(9_000_001);
        let (a, _, a_dropped) = counting(true);
        let (b, _, b_dropped) = counting(true);
        assert!(!is_joined(id));
        set_driver(id, Some(a));
        assert!(is_joined(id));
        set_driver(id, Some(b));
        assert_eq!((a_dropped.get(), b_dropped.get()), (1, 0));
        set_driver(id, None);
        assert!(!is_joined(id));
        assert_eq!(b_dropped.get(), 1);
        set_driver(id, None); // nothing to clear
        let (c, _, c_dropped) = counting(true);
        set_driver(id, Some(c));
        unregister_window(id); // the window closes
        assert!(!is_joined(id));
        assert_eq!(c_dropped.get(), 1);
    }

    #[test]
    fn a_running_callback_replaced_or_cleared_from_inside_is_dropped_when_it_returns() {
        let id = WindowId::from(9_000_002);
        let (a, a_frames, a_dropped) = counting(true);
        set_driver(id, Some(a));
        let (b, b_frames, b_dropped) = counting(true);
        let seen = with_driver(id, |d| {
            assert!(d.frame().unwrap());
            set_driver(id, Some(b)); // replaced while running
            assert!(is_joined(id));
            a_dropped.get()
        });
        assert_eq!(seen, Some(0)); // not dropped while it ran
        assert_eq!((a_frames.get(), a_dropped.get()), (1, 1));
        assert_eq!(draw_joined_kind(id), "kept");
        assert_eq!((b_frames.get(), b_dropped.get()), (1, 0)); // the new one stayed
        with_driver(id, |_| set_driver(id, None));
        assert!(!is_joined(id));
        assert_eq!(b_dropped.get(), 1);
        assert!(with_driver(id, |_| ()).is_none());
    }

    fn draw_joined_kind(id: WindowId) -> &'static str {
        match draw_joined(id) {
            Drawn::Kept => "kept",
            Drawn::Stop => "stop",
            Drawn::Failed(_) => "failed",
            Drawn::Panicked(_) => "panicked",
        }
    }

    struct Panicking;

    impl FrameDriver for Panicking {
        fn translate(&mut self, _ev: &WindowEvent) -> Vec<InputEvent> {
            Vec::new()
        }
        fn deliver(&mut self, _e: &InputEvent) {}
        fn frame(&mut self) -> Result<bool, String> {
            panic!("a frame callback panicked");
        }
    }

    #[test]
    fn drawing_a_joined_window_reports_stop_and_panics_and_clears_the_drawing_marks() {
        let id = WindowId::from(9_000_003);
        let (stop, frames, _) = counting(false);
        set_driver(id, Some(stop));
        assert_eq!(draw_joined_kind(id), "stop");
        assert_eq!(frames.get(), 1);
        assert_eq!(DRAWING.with(Cell::get), None);
        set_driver(id, Some(Box::new(Panicking)));
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let kind = draw_joined_kind(id);
        std::panic::set_hook(hook);
        assert_eq!(kind, "panicked");
        assert!(is_joined(id)); // the loop stops; the window keeps its callback
        set_driver(id, None);
        assert_eq!(draw_joined_kind(id), "kept"); // a window that left: nothing to draw
        assert!(!presented_by_loop(id)); // no loop is running
    }

    static RELEASED: AtomicU32 = AtomicU32::new(0);

    unsafe extern "C" fn count_release(user: *mut std::ffi::c_void) {
        assert_eq!(user as usize, 7);
        RELEASED.fetch_add(1, Ordering::Relaxed);
    }

    #[test]
    fn a_c_release_runs_once_and_a_null_one_is_fine() {
        let before = RELEASED.load(Ordering::Relaxed);
        drop(CRelease { user: 7 as *mut std::ffi::c_void, release: Some(count_release) });
        assert!(RELEASED.load(Ordering::Relaxed) > before);
        drop(CRelease { user: std::ptr::null_mut(), release: None });
    }
}
