//! Window + event queue with a polling API, on winit + softbuffer.
//!
//! The input handling, event-loop reuse and window creation here are shared with the GPU window
//! (`gpu::GpuDisplay`); only the way pixels reach the screen differs.

use crate::surface::Surface;
use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::error::EventLoopError;
use winit::event::{ElementState, Event, MouseButton, WindowEvent};
use winit::event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopWindowTarget};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::platform::pump_events::{EventLoopExtPumpEvents, PumpStatus};
use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
use winit::window::{Window, WindowBuilder, WindowId};

pub const BK_EV_QUIT: u32 = 1;
pub const BK_EV_KEYDOWN: u32 = 2;
pub const BK_EV_KEYUP: u32 = 3;
pub const BK_EV_MOUSEMOTION: u32 = 4;
pub const BK_EV_MOUSEDOWN: u32 = 5;
pub const BK_EV_MOUSEUP: u32 = 6;
pub const BK_EV_RESIZED: u32 = 7;

/// Fixed-layout event for the C ABI. Field meaning depends on `kind`:
/// KEY*: a=key; MOUSEMOTION: a=x, b=y; MOUSE{DOWN,UP}: a=button, b=x, c=y; RESIZED: a=w, b=h.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct InputEvent {
    pub kind: u32,
    pub a: i32,
    pub b: i32,
    pub c: i32,
}

thread_local! {
    static PARKED_LOOP: std::cell::RefCell<Option<EventLoop<()>>> = const { std::cell::RefCell::new(None) };
}

/// winit allows one EventLoop per process, so it is parked in a thread-local between windows.
pub(crate) fn take_event_loop() -> Result<EventLoop<()>, String> {
    match PARKED_LOOP.with(|p| p.borrow_mut().take()) {
        Some(el) => Ok(el),
        None => EventLoopBuilder::new().build().map_err(|e| match e {
            winit::error::EventLoopError::NotSupported(_) => {
                "could not connect to the display server (is a display available, and is DISPLAY or WAYLAND_DISPLAY set?)"
                    .to_string()
            }
            other => other.to_string(),
        }),
    }
}

pub(crate) fn park_event_loop(el: EventLoop<()>) {
    PARKED_LOOP.with(|p| *p.borrow_mut() = Some(el));
}

pub(crate) fn create_window(el: &EventLoop<()>, w: u32, h: u32, title: &str) -> Result<Arc<Window>, String> {
    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(winit::dpi::LogicalSize::new(w, h))
        .build(el)
        .map_err(|e| e.to_string())?;
    Ok(Arc::new(window))
}

/// Translates OS events into [`InputEvent`]s and tracks the mouse position.
pub(crate) struct Input {
    queue: VecDeque<InputEvent>,
    mouse: (f64, f64), // physical pixels
}

impl Input {
    pub(crate) fn new() -> Self {
        Self { queue: VecDeque::new(), mouse: (0.0, 0.0) }
    }

    /// Pump OS events without blocking, then return the next queued event if any.
    /// `logical` is the size of the thing being shown (framebuffer or canvas): mouse positions
    /// are reported in its coordinates, however the window is scaled.
    pub(crate) fn poll(&mut self, el: &mut EventLoop<()>, window: &Window, logical: (u32, u32)) -> Option<InputEvent> {
        if self.queue.is_empty() {
            let _ = el.pump_events(Some(Duration::ZERO), |ev, _| self.handle(ev, window, logical));
        }
        self.queue.pop_front()
    }

    fn handle(&mut self, ev: Event<()>, window: &Window, logical: (u32, u32)) {
        if let Event::WindowEvent { event, .. } = ev {
            if let Some(e) = self.translate(&event, window, logical) {
                self.queue.push_back(e);
            }
        }
    }

    /// The `InputEvent` for a window event, if it is one we report.
    pub(crate) fn translate(&mut self, ev: &WindowEvent, window: &Window, logical: (u32, u32)) -> Option<InputEvent> {
        let ie = |kind: u32, a: i32, b: i32, c: i32| Some(InputEvent { kind, a, b, c });
        match ev {
            WindowEvent::CloseRequested => ie(BK_EV_QUIT, 0, 0, 0),
            WindowEvent::Resized(s) => ie(BK_EV_RESIZED, s.width as i32, s.height as i32, 0),
            WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
                let PhysicalKey::Code(code) = event.physical_key else { return None };
                let kind = if event.state == ElementState::Pressed { BK_EV_KEYDOWN } else { BK_EV_KEYUP };
                ie(kind, key_code(code), 0, 0)
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = (position.x, position.y);
                let (x, y) = self.to_logical(window, logical);
                ie(BK_EV_MOUSEMOTION, x, y, 0)
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let (x, y) = self.to_logical(window, logical);
                let b = match button {
                    MouseButton::Left => 1,
                    MouseButton::Middle => 2,
                    MouseButton::Right => 3,
                    MouseButton::Back => 4,
                    MouseButton::Forward => 5,
                    MouseButton::Other(n) => 6 + *n as i32,
                };
                let kind = if *state == ElementState::Pressed { BK_EV_MOUSEDOWN } else { BK_EV_MOUSEUP };
                ie(kind, b, x, y)
            }
            _ => None,
        }
    }

    /// Window pixels -> logical coordinates.
    fn to_logical(&self, window: &Window, logical: (u32, u32)) -> (i32, i32) {
        let s = window.inner_size();
        let x = self.mouse.0 * logical.0 as f64 / (s.width.max(1) as f64);
        let y = self.mouse.1 * logical.1 as f64 / (s.height.max(1) as f64);
        (x.floor() as i32, y.floor() as i32)
    }
}

/// What a running window hands to your handler.
pub enum RunEvent {
    /// Input from the user (including `BK_EV_RESIZED` and `BK_EV_QUIT`).
    Input(InputEvent),
    /// Time to draw the next frame; the loop presents it when the handler returns.
    Frame,
}

/// What the run loop needs from a window (software or GPU).
pub(crate) trait Shown {
    type Error: From<String>;
    fn window_id(&self) -> WindowId;
    fn request_redraw(&self);
    fn translate(&mut self, ev: &WindowEvent) -> Option<InputEvent>;
    fn present(&mut self) -> Result<(), Self::Error>;
}

/// Run a callback-driven main loop until the handler returns `false`.
///
/// Unlike polling, the window system calls us, so frames keep being drawn while the OS is busy with the
/// window itself (on macOS, dragging an edge to resize it). `fps == 0` draws as fast as presenting allows
/// (GPU windows are paced by vsync); otherwise frames are paced to `fps`. A panic in the handler stops the
/// loop and is re-raised once the window system has been left cleanly.
pub(crate) fn run_loop<D: Shown>(
    d: &mut D,
    el: &mut EventLoop<()>,
    fps: u32,
    mut handler: impl FnMut(&mut D, RunEvent) -> bool,
) -> Result<(), D::Error> {
    let frame = (fps > 0).then(|| Duration::from_secs_f64(1.0 / fps as f64));
    let mut next = Instant::now();
    // Once the handler has asked to stop, deliver nothing more: some platforms (macOS) keep delivering queued
    // events for a while before the loop actually exits, and a callback must not run after returning `false`.
    let mut stopping = false;
    let mut outcome: Result<(), D::Error> = Ok(());
    let mut panicked: Option<Box<dyn std::any::Any + Send>> = None;
    let mut callback = |event: Event<()>, elwt: &EventLoopWindowTarget<()>| {
        if stopping {
            elwt.exit();
            return;
        }
        let mut stop = false;
        match event {
            Event::WindowEvent { window_id, event } if window_id == d.window_id() => match event {
                WindowEvent::RedrawRequested => match catch_unwind(AssertUnwindSafe(|| handler(d, RunEvent::Frame))) {
                    Ok(true) => {
                        if let Err(e) = d.present() {
                            outcome = Err(e);
                            stop = true;
                        } else if let Some(f) = frame {
                            // Pace by sleeping the rest of the frame. (A timer-based wait is avoided on
                            // purpose: timers may not fire while the OS is tracking the window.)
                            next += f;
                            let now = Instant::now();
                            if next > now {
                                std::thread::sleep(next - now);
                            } else {
                                next = now; // running behind: do not try to catch up
                            }
                        }
                    }
                    Ok(false) => stop = true,
                    Err(p) => {
                        panicked = Some(p);
                        stop = true;
                    }
                },
                other => {
                    if let Some(i) = d.translate(&other) {
                        let resized = i.kind == BK_EV_RESIZED;
                        match catch_unwind(AssertUnwindSafe(|| handler(d, RunEvent::Input(i)))) {
                            Ok(true) => {
                                if resized {
                                    d.request_redraw(); // redraw at the new size right away, even mid-drag
                                }
                            }
                            Ok(false) => stop = true,
                            Err(p) => {
                                panicked = Some(p);
                                stop = true;
                            }
                        }
                    }
                }
            },
            Event::AboutToWait => {
                // Always poll. On macOS the OS runs its own loop while a window edge or title bar is held;
                // it keeps calling a polling handler, but timer-based waits (`WaitUntil`) may not fire.
                elwt.set_control_flow(ControlFlow::Poll);
                d.request_redraw();
            }
            _ => {}
        }
        if stop {
            stopping = true;
            elwt.exit();
        }
    };
    let mut status = el.run_on_demand(&mut callback);
    if matches!(status, Err(EventLoopError::AlreadyRunning)) {
        // The loop was being polled (`pump_events`), which counts as running. End that session, then run.
        // A pump only calls its callback when there is an event, so wake the loop with a user event; the
        // callback then asks to exit. Repeat until winit reports that the session has ended.
        let proxy = el.create_proxy();
        for _ in 0..16 {
            let _ = proxy.send_event(());
            if let PumpStatus::Exit(_) = el.pump_events(Some(Duration::from_millis(50)), |_, elwt| elwt.exit()) {
                break;
            }
        }
        status = el.run_on_demand(&mut callback);
    }
    if let Some(p) = panicked {
        std::panic::resume_unwind(p);
    }
    if let Err(e) = status {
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
    input: Input,
}

pub struct Display {
    event_loop: Option<EventLoop<()>>,
    st: State,
}

impl Drop for Display {
    fn drop(&mut self) {
        self.st.window.set_visible(false); // vanish at once, even if releasing the rest takes a moment
        if let Some(el) = self.event_loop.take() {
            park_event_loop(el);
        }
    }
}

impl Shown for Display {
    type Error = String;
    fn window_id(&self) -> WindowId {
        self.st.window.id()
    }
    fn request_redraw(&self) {
        self.st.window.request_redraw();
    }
    fn translate(&mut self, ev: &WindowEvent) -> Option<InputEvent> {
        let logical = (self.st.framebuffer.width(), self.st.framebuffer.height());
        self.st.input.translate(ev, &self.st.window, logical)
    }
    fn present(&mut self) -> Result<(), String> {
        self.flip()
    }
}

impl Display {
    pub fn open(w: u32, h: u32, title: &str) -> Result<Self, String> {
        let event_loop = take_event_loop()?;
        let window = create_window(&event_loop, w, h, title)?;
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let sb = softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        Ok(Self {
            event_loop: Some(event_loop),
            st: State {
                window,
                _context: context,
                sb,
                framebuffer: Box::new(Surface::try_new(w, h).ok_or("window size too large")?),
                input: Input::new(),
            },
        })
    }

    /// The drawing surface (what `flip` presents).
    pub fn surface(&mut self) -> &mut Surface {
        &mut self.st.framebuffer
    }

    pub fn surface_ptr(&mut self) -> *mut Surface {
        &mut *self.st.framebuffer as *mut Surface
    }

    pub fn set_title(&self, t: &str) {
        self.st.window.set_title(t);
    }

    /// Ask the window system to resize the window to `w` x `h` (logical pixels); it may decline.
    pub fn set_size(&self, w: u32, h: u32) {
        let _ = self.st.window.request_inner_size(winit::dpi::LogicalSize::new(w, h));
    }

    /// Run the callback-driven main loop: `handler` gets input events and a `Frame` event each time a frame
    /// is due (draw on `display.surface()`; the loop presents it). Return `false` to stop. `fps` 0 means
    /// as fast as possible. Do not call `flip` from the handler.
    pub fn run(&mut self, fps: u32, handler: impl FnMut(&mut Display, RunEvent) -> bool) -> Result<(), String> {
        let mut el = self.event_loop.take().ok_or("the event loop is already running")?;
        let res = catch_unwind(AssertUnwindSafe(|| run_loop(self, &mut el, fps, handler)));
        self.event_loop = Some(el);
        match res {
            Ok(r) => r,
            Err(p) => std::panic::resume_unwind(p),
        }
    }

    /// Pump OS events without blocking, then return the next queued event if any.
    pub fn poll(&mut self) -> Option<InputEvent> {
        let logical = (self.st.framebuffer.width(), self.st.framebuffer.height());
        let el = self.event_loop.as_mut()?;
        self.st.input.poll(el, &self.st.window, logical)
    }

    /// Present the framebuffer (nearest-neighbour scaled to the window).
    pub fn flip(&mut self) -> Result<(), String> {
        let st = &mut self.st;
        let size = st.window.inner_size();
        let (ww, wh) = (size.width, size.height);
        let (Some(nw), Some(nh)) = (NonZeroU32::new(ww), NonZeroU32::new(wh)) else { return Ok(()) };
        st.sb.resize(nw, nh).map_err(|e| e.to_string())?;
        let mut buf = st.sb.buffer_mut().map_err(|e| e.to_string())?;
        crate::present::to_xrgb_scaled(&st.framebuffer, &mut buf, ww as usize);
        buf.present().map_err(|e| e.to_string())
    }
}

/// Key values for common keys; letters and digits are lowercase ASCII.
fn key_code(k: KeyCode) -> i32 {
    use KeyCode::*;
    match k {
        KeyA => 97,
        KeyB => 98,
        KeyC => 99,
        KeyD => 100,
        KeyE => 101,
        KeyF => 102,
        KeyG => 103,
        KeyH => 104,
        KeyI => 105,
        KeyJ => 106,
        KeyK => 107,
        KeyL => 108,
        KeyM => 109,
        KeyN => 110,
        KeyO => 111,
        KeyP => 112,
        KeyQ => 113,
        KeyR => 114,
        KeyS => 115,
        KeyT => 116,
        KeyU => 117,
        KeyV => 118,
        KeyW => 119,
        KeyX => 120,
        KeyY => 121,
        KeyZ => 122,
        Digit0 => 48,
        Digit1 => 49,
        Digit2 => 50,
        Digit3 => 51,
        Digit4 => 52,
        Digit5 => 53,
        Digit6 => 54,
        Digit7 => 55,
        Digit8 => 56,
        Digit9 => 57,
        Space => 32,
        Enter => 13,
        Escape => 27,
        Backspace => 8,
        Tab => 9,
        ArrowUp => 273,
        ArrowDown => 274,
        ArrowRight => 275,
        ArrowLeft => 276,
        ShiftLeft => 304,
        ShiftRight => 303,
        ControlLeft => 306,
        ControlRight => 305,
        _ => 0,
    }
}
