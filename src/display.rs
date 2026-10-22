//! Window + event queue with a polling API, on winit + softbuffer.
//!
//! The input handling, event-loop reuse and window creation here are shared with the GPU window
//! (`gpu::GpuDisplay`); only the way pixels reach the screen differs.

use crate::surface::Surface;
use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;
use winit::event::{ElementState, Event, MouseButton, WindowEvent};
use winit::event_loop::{EventLoop, EventLoopBuilder};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::platform::pump_events::EventLoopExtPumpEvents;
use winit::window::{Window, WindowBuilder};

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
        let Event::WindowEvent { event, .. } = ev else { return };
        let push = |q: &mut VecDeque<InputEvent>, kind, a, b, c| q.push_back(InputEvent { kind, a, b, c });
        match event {
            WindowEvent::CloseRequested => push(&mut self.queue, BK_EV_QUIT, 0, 0, 0),
            WindowEvent::Resized(s) => push(&mut self.queue, BK_EV_RESIZED, s.width as i32, s.height as i32, 0),
            WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    let kind = if event.state == ElementState::Pressed { BK_EV_KEYDOWN } else { BK_EV_KEYUP };
                    push(&mut self.queue, kind, key_code(code), 0, 0);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = (position.x, position.y);
                let (x, y) = self.to_logical(window, logical);
                push(&mut self.queue, BK_EV_MOUSEMOTION, x, y, 0);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let (x, y) = self.to_logical(window, logical);
                let b = match button {
                    MouseButton::Left => 1,
                    MouseButton::Middle => 2,
                    MouseButton::Right => 3,
                    MouseButton::Back => 4,
                    MouseButton::Forward => 5,
                    MouseButton::Other(n) => 6 + n as i32,
                };
                let kind = if state == ElementState::Pressed { BK_EV_MOUSEDOWN } else { BK_EV_MOUSEUP };
                push(&mut self.queue, kind, b, x, y);
            }
            _ => {}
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
        if let Some(el) = self.event_loop.take() {
            park_event_loop(el);
        }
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

    pub fn surface_ptr(&mut self) -> *mut Surface {
        &mut *self.st.framebuffer as *mut Surface
    }

    pub fn set_title(&self, t: &str) {
        self.st.window.set_title(t);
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
