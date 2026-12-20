//! The C API for the tool controller (`bk_img_tools_*`), 0.34: pointer, pen, wheel and key events in a view's
//! logical pixels turned into document commands on a document's history and changes of a view, headless.
//!
//! A `BkImgTools` holds no document and no view: each call that needs them takes both handles (the document's
//! history must be on, `bk_img_doc_history_on`, since gestures cancel and redo their steps). The controller's
//! events are polled (`bk_img_tools_poll`); options and presets are text (`brightkiln tools 1`); the overlay it
//! sets is on the view (`bk_img_view_overlay`).
#![allow(clippy::missing_safety_doc)]

use crate::actions::Mods;
use crate::ffi_collide::{fail, list, lock, out, put, yes};
use crate::ffi_ecs::{add, find, table, Table};
use crate::ffi_imaging::{bad, free_keep, ierr, irun, opt_text};
use crate::ffi_imaging_doc::{BkImgDoc, DOCS};
use crate::ffi_imaging_doc_view::{BkImgView, VIEWS};
use crate::ffi_text::{new_rich, rich_of, BkRichText};
use crate::imaging::doc::tools::{
    Button, Device, Input, Sample, Status, Tool, ToolCursor, ToolEvent, ToolSettings, Tools, TransformNumbers,
};
use crate::imaging::doc::{History, LayerId, View};
use crate::ui::Platform;
use crate::{BK_ERR_NULL, BK_OK};
use std::os::raw::c_char;
use std::sync::Mutex;

/// `bk_img_tools_set_tool`: the move tool (moves the current layer, what is selected of it, or guides).
pub const BK_IMG_TOOL_MOVE: u32 = 0;
/// The marquee (rectangles and ellipses).
pub const BK_IMG_TOOL_MARQUEE: u32 = 1;
/// The lasso (freehand or polygonal).
pub const BK_IMG_TOOL_LASSO: u32 = 2;
/// The magic wand.
pub const BK_IMG_TOOL_WAND: u32 = 3;
/// Pans the view.
pub const BK_IMG_TOOL_PAN: u32 = 4;
/// Zooms the view.
pub const BK_IMG_TOOL_ZOOM: u32 = 5;
/// Turns the view.
pub const BK_IMG_TOOL_ROTATE_VIEW: u32 = 6;
/// Crops the canvas.
pub const BK_IMG_TOOL_CROP: u32 = 7;
/// Paints with the foreground colour.
pub const BK_IMG_TOOL_BRUSH: u32 = 8;
/// Erases.
pub const BK_IMG_TOOL_ERASER: u32 = 9;
/// Picks colours.
pub const BK_IMG_TOOL_EYEDROPPER: u32 = 10;
/// The paint bucket.
pub const BK_IMG_TOOL_FILL: u32 = 11;
/// Gradients.
pub const BK_IMG_TOOL_GRADIENT: u32 = 12;
/// Text layers.
pub const BK_IMG_TOOL_TEXT: u32 = 13;

/// `BkImgToolInput::kind`: a button went down (`samples[0]` where and when).
pub const BK_IMG_INPUT_DOWN: u32 = 1;
/// The pointer moved (`samples`, oldest first; `buttons` held).
pub const BK_IMG_INPUT_MOVE: u32 = 2;
/// A button went up (`samples[0]`).
pub const BK_IMG_INPUT_UP: u32 = 3;
/// The wheel turned (`dx`, `dy`, `lines`, at `x`, `y`).
pub const BK_IMG_INPUT_WHEEL: u32 = 4;
/// A key went down or up (`key`, `down`, `repeat`, `time`).
pub const BK_IMG_INPUT_KEY: u32 = 5;
/// The modifiers changed (and nothing else).
pub const BK_IMG_INPUT_MODS: u32 = 6;
/// The pointer left the view.
pub const BK_IMG_INPUT_LEAVE: u32 = 7;
/// The view lost the keyboard focus.
pub const BK_IMG_INPUT_FOCUS_LOST: u32 = 8;
/// The window was deactivated.
pub const BK_IMG_INPUT_DEACTIVATED: u32 = 9;
/// A modal dialog opened over the view.
pub const BK_IMG_INPUT_MODAL_OPENED: u32 = 10;

/// `BkImgToolInput::device`: a mouse or trackpad (pressure 1).
pub const BK_IMG_DEVICE_MOUSE: u32 = 0;
/// A pen's tip.
pub const BK_IMG_DEVICE_PEN: u32 = 1;
/// A pen's eraser end.
pub const BK_IMG_DEVICE_ERASER: u32 = 2;
/// A finger.
pub const BK_IMG_DEVICE_TOUCH: u32 = 3;

/// `BkImgToolInput::button`: the left button, a pen's tip, a finger (bit 1 in `buttons`).
pub const BK_IMG_BUTTON_PRIMARY: u32 = 0;
/// The right button (bit 2).
pub const BK_IMG_BUTTON_SECONDARY: u32 = 1;
/// The middle button (bit 4; pans with any tool).
pub const BK_IMG_BUTTON_MIDDLE: u32 = 2;

/// `BkImgToolEvent::kind`: what the status bar shows changed (the `has_*` fields and their values).
pub const BK_IMG_TOOL_EVENT_STATUS: u32 = 1;
/// A gesture made a history step named `text`.
pub const BK_IMG_TOOL_EVENT_STEP_MADE: u32 = 2;
/// The tool in use changed (`tool`, `temporary`).
pub const BK_IMG_TOOL_EVENT_TOOL_CHANGED: u32 = 3;
/// The cursor changed (`cursor`, `cursor_shape`).
pub const BK_IMG_TOOL_EVENT_CURSOR_CHANGED: u32 = 4;
/// The current layer changed (`layer`).
pub const BK_IMG_TOOL_EVENT_LAYER_CHOSEN: u32 = 5;
/// The document's guides changed (one was dragged, added or removed).
pub const BK_IMG_TOOL_EVENT_GUIDES_CHANGED: u32 = 6;
/// The view's zoom, origin, rotation or flip changed.
pub const BK_IMG_TOOL_EVENT_VIEW_CHANGED: u32 = 7;
/// The options changed.
pub const BK_IMG_TOOL_EVENT_OPTIONS_CHANGED: u32 = 8;
/// A gesture could not be done: why in `text`.
pub const BK_IMG_TOOL_EVENT_REFUSED: u32 = 9;
/// The eyedropper picked `color` (codes at the document's depth), for the background colour when `background`.
pub const BK_IMG_TOOL_EVENT_COLOR_PICKED: u32 = 10;
/// The foreground or background colour changed otherwise.
pub const BK_IMG_TOOL_EVENT_COLORS_CHANGED: u32 = 11;
/// The text tool wants text (`bk_img_tools_set_text` or `bk_img_tools_set_rich_text`): for text layer `layer` (its
/// text now in `text`), or a new one at canvas point (`x`, `y`) when `layer` is 0.
pub const BK_IMG_TOOL_EVENT_TEXT_WANTED: u32 = 12;
/// The press `bk_img_tools_sample_once` asked for sampled `color` (codes at the document's depth); the colours are
/// unchanged.
pub const BK_IMG_TOOL_EVENT_SAMPLED: u32 = 13;

/// `bk_img_tools_cursor`: the usual arrow.
pub const BK_IMG_TOOL_CURSOR_ARROW: u32 = 0;
/// A thin cross.
pub const BK_IMG_TOOL_CURSOR_CROSSHAIR: u32 = 1;
/// A cross with a plus (adding to the selection).
pub const BK_IMG_TOOL_CURSOR_CROSSHAIR_ADD: u32 = 2;
/// With a minus.
pub const BK_IMG_TOOL_CURSOR_CROSSHAIR_SUBTRACT: u32 = 3;
/// With an x.
pub const BK_IMG_TOOL_CURSOR_CROSSHAIR_INTERSECT: u32 = 4;
/// Moving.
pub const BK_IMG_TOOL_CURSOR_MOVE: u32 = 5;
/// An open hand.
pub const BK_IMG_TOOL_CURSOR_GRAB: u32 = 6;
/// A closed hand.
pub const BK_IMG_TOOL_CURSOR_GRABBING: u32 = 7;
/// A magnifier with a plus.
pub const BK_IMG_TOOL_CURSOR_ZOOM_IN: u32 = 8;
/// With a minus.
pub const BK_IMG_TOOL_CURSOR_ZOOM_OUT: u32 = 9;
/// Turning the view.
pub const BK_IMG_TOOL_CURSOR_ROTATE: u32 = 10;
/// Left and right.
pub const BK_IMG_TOOL_CURSOR_RESIZE_EW: u32 = 11;
/// Up and down.
pub const BK_IMG_TOOL_CURSOR_RESIZE_NS: u32 = 12;
/// Along the top-left to bottom-right diagonal.
pub const BK_IMG_TOOL_CURSOR_RESIZE_NWSE: u32 = 13;
/// Along the top-right to bottom-left diagonal.
pub const BK_IMG_TOOL_CURSOR_RESIZE_NESW: u32 = 14;
/// Nothing can be done here.
pub const BK_IMG_TOOL_CURSOR_NOT_ALLOWED: u32 = 15;
/// A painting tool (its outline is drawn as an overlay).
pub const BK_IMG_TOOL_CURSOR_BRUSH: u32 = 16;
/// The eyedropper.
pub const BK_IMG_TOOL_CURSOR_EYEDROPPER: u32 = 17;
/// The paint bucket.
pub const BK_IMG_TOOL_CURSOR_FILL: u32 = 18;
/// Placing text.
pub const BK_IMG_TOOL_CURSOR_TEXT: u32 = 19;

/// A tool controller. Free with `bk_img_tools_free`.
#[allow(dead_code)]
pub struct BkImgTools {
    _private: [u8; 0],
}

/// Where a pointer was, and when.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgToolSample {
    /// Logical pixels of the view (sub-pixel), its top-left corner at (0, 0).
    pub x: f64,
    /// See `x`.
    pub y: f64,
    /// Seconds on the caller's clock.
    pub time: f64,
    /// Pen pressure, 0 to 1 (read from pens only).
    pub pressure: f32,
    /// Tilt in degrees along x and y (-90 to 90).
    pub tilt: [f32; 2],
}

/// An event for `bk_img_tools_event`: `kind` (`BK_IMG_INPUT_*`) says which fields are read.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgToolInput {
    /// `BK_IMG_INPUT_*`.
    pub kind: u32,
    /// Which pointer (a mouse is 0).
    pub pointer: u32,
    /// `BK_IMG_DEVICE_*` (down and move).
    pub device: u32,
    /// `BK_IMG_BUTTON_*` (down and up).
    pub button: u32,
    /// The buttons held, bits 1, 2 and 4 (move).
    pub buttons: u32,
    /// `BK_UI_MOD_*` bits held (every kind but leave and the interruptions).
    pub mods: u32,
    /// The samples: one for down and up, 1 to 65536 for a move.
    pub samples: *const BkImgToolSample,
    /// How many.
    pub sample_count: usize,
    /// The wheel's amounts (right and down positive).
    pub dx: f64,
    /// See `dx`.
    pub dy: f64,
    /// 1 if the amounts are lines (a mouse's notches), 0 for logical pixels.
    pub lines: i32,
    /// Where the pointer is for the wheel (logical pixels).
    pub x: f64,
    /// See `x`.
    pub y: f64,
    /// `BK_K_*` for a key.
    pub key: i32,
    /// 1 down, 0 up.
    pub down: i32,
    /// 1 for a repeat of a key held down.
    pub repeat: i32,
    /// The key's time, on the samples' clock (number keys need it).
    pub time: f64,
}

/// An event from `bk_img_tools_poll`: `kind` (`BK_IMG_TOOL_EVENT_*`) says which fields are set; the rest are 0.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkImgToolEvent {
    /// `BK_IMG_TOOL_EVENT_*`.
    pub kind: u32,
    /// The tool now in use (`BK_IMG_TOOL_*`).
    pub tool: u32,
    /// 1 if a held key chose it.
    pub temporary: i32,
    /// The cursor (`BK_IMG_TOOL_CURSOR_*`).
    pub cursor: u32,
    /// The nearest `BK_CURSOR_*` shape.
    pub cursor_shape: u32,
    /// A layer id (0: none).
    pub layer: u64,
    /// A colour's codes (picked, or the status's).
    pub color: [u16; 4],
    /// 1 if the colour picked went to the background colour.
    pub background: i32,
    /// A canvas point: the status's position, the text's place.
    pub x: f64,
    /// See `x`.
    pub y: f64,
    /// UTF-8 text (a step's name, a refusal's reason, a text layer's text), `text_len` bytes and a NUL; valid until
    /// the next poll or the controller is freed.
    pub text: *const c_char,
    /// Its length in bytes.
    pub text_len: usize,
    /// The status: 1 when `x`, `y` hold the canvas point under the pointer.
    pub has_position: i32,
    /// 1 when `pixel_x`, `pixel_y` hold the canvas pixel under it.
    pub has_pixel: i32,
    /// See `has_pixel`.
    pub pixel_x: i64,
    /// See `has_pixel`.
    pub pixel_y: i64,
    /// 1 when `color` holds the merged image's codes there.
    pub has_color: i32,
    /// 1 when `sel_*` hold the selection's bounds (or the marquee's box).
    pub has_selection: i32,
    /// See `has_selection`.
    pub sel_x: i64,
    /// See `has_selection`.
    pub sel_y: i64,
    /// See `has_selection`.
    pub sel_w: u32,
    /// See `has_selection`.
    pub sel_h: u32,
}

/// A controller and the text of the event last polled.
struct Held {
    tools: Tools,
    text: Vec<u8>,
}

static TOOLS: Mutex<Option<Table<Held>>> = Mutex::new(None);

// ------------------------------------------------------------------ helpers

fn with_tools(h: *const BkImgTools, f: impl FnOnce(&mut Held) -> Result<i32, i32>) -> i32 {
    irun(|| {
        let s = find(&TOOLS, h as usize, "tools")?;
        let mut t = lock(&s);
        f(&mut t)
    })
}

/// The controller, the document's history (which must be on) and the view, locked in that order.
fn with_all(
    h: *const BkImgTools,
    doc: *const BkImgDoc,
    view: *const BkImgView,
    f: impl FnOnce(&mut Tools, &mut History, &mut View) -> Result<i32, i32>,
) -> i32 {
    irun(|| {
        let ts = find(&TOOLS, h as usize, "tools")?;
        let ds = find(&DOCS, doc as usize, "document")?;
        let vs = find(&VIEWS, view as usize, "view")?;
        let mut t = lock(&ts);
        let mut d = lock(&ds);
        if !d.tracking() {
            return Err(bad("the document's history is off: the tools need it on (bk_img_doc_history_on)"));
        }
        let mut v = lock(&vs);
        f(&mut t.tools, &mut d, &mut v)
    })
}

fn tool_in(t: u32) -> Result<Tool, i32> {
    Tool::ALL.get(t as usize).copied().ok_or_else(|| bad(format!("{t} is not a BK_IMG_TOOL_* value")))
}

fn tool_num(t: Tool) -> u32 {
    Tool::ALL.iter().position(|&x| x == t).unwrap_or(0) as u32
}

const CURSORS: [ToolCursor; 20] = [
    ToolCursor::Arrow,
    ToolCursor::Crosshair,
    ToolCursor::CrosshairAdd,
    ToolCursor::CrosshairSubtract,
    ToolCursor::CrosshairIntersect,
    ToolCursor::Move,
    ToolCursor::Grab,
    ToolCursor::Grabbing,
    ToolCursor::ZoomIn,
    ToolCursor::ZoomOut,
    ToolCursor::Rotate,
    ToolCursor::ResizeEw,
    ToolCursor::ResizeNs,
    ToolCursor::ResizeNwse,
    ToolCursor::ResizeNesw,
    ToolCursor::NotAllowed,
    ToolCursor::Brush,
    ToolCursor::Eyedropper,
    ToolCursor::Fill,
    ToolCursor::Text,
];

fn cursor_num(c: ToolCursor) -> u32 {
    CURSORS.iter().position(|&x| x == c).unwrap_or(0) as u32
}

fn mods_in(m: u32) -> Result<Mods, i32> {
    u8::try_from(m)
        .ok()
        .and_then(Mods::from_bits)
        .ok_or_else(|| bad(format!("{m:#x} is not a set of BK_UI_MOD_* bits")))
}

fn device_in(d: u32) -> Result<Device, i32> {
    Ok(match d {
        BK_IMG_DEVICE_MOUSE => Device::Mouse,
        BK_IMG_DEVICE_PEN => Device::Pen,
        BK_IMG_DEVICE_ERASER => Device::Eraser,
        BK_IMG_DEVICE_TOUCH => Device::Touch,
        _ => return Err(bad(format!("{d} is not a BK_IMG_DEVICE_* value"))),
    })
}

fn button_in(b: u32) -> Result<Button, i32> {
    Ok(match b {
        BK_IMG_BUTTON_PRIMARY => Button::Primary,
        BK_IMG_BUTTON_SECONDARY => Button::Secondary,
        BK_IMG_BUTTON_MIDDLE => Button::Middle,
        _ => return Err(bad(format!("{b} is not a BK_IMG_BUTTON_* value"))),
    })
}

fn sample_of(s: &BkImgToolSample) -> Sample {
    Sample { x: s.x, y: s.y, time: s.time, pressure: s.pressure, tilt: s.tilt }
}

/// The input a C event describes.
fn input_of(e: &BkImgToolInput) -> Result<Input, i32> {
    let samples = || -> Result<&[BkImgToolSample], i32> {
        if e.sample_count == 0 {
            return Err(bad("the event holds no samples"));
        }
        if e.sample_count > 1 << 16 {
            return Err(bad("a move holds 1 to 65536 samples"));
        }
        if e.samples.is_null() {
            return Err(fail(BK_ERR_NULL, "the samples are null"));
        }
        // SAFETY: the caller promises `sample_count` readable samples at a non-null pointer.
        Ok(unsafe { std::slice::from_raw_parts(e.samples, e.sample_count) })
    };
    let mods = || mods_in(e.mods);
    Ok(match e.kind {
        BK_IMG_INPUT_DOWN => Input::Down {
            pointer: e.pointer,
            device: device_in(e.device)?,
            button: button_in(e.button)?,
            at: sample_of(&samples()?[0]),
            mods: mods()?,
        },
        BK_IMG_INPUT_MOVE => Input::Move {
            pointer: e.pointer,
            device: device_in(e.device)?,
            buttons: (e.buttons & 7) as u8,
            samples: samples()?.iter().map(sample_of).collect(),
            mods: mods()?,
        },
        BK_IMG_INPUT_UP => {
            Input::Up { pointer: e.pointer, button: button_in(e.button)?, at: sample_of(&samples()?[0]), mods: mods()? }
        }
        BK_IMG_INPUT_WHEEL => Input::Wheel { dx: e.dx, dy: e.dy, lines: e.lines != 0, x: e.x, y: e.y, mods: mods()? },
        BK_IMG_INPUT_KEY => {
            Input::Key { key: e.key, down: e.down != 0, repeat: e.repeat != 0, time: e.time, mods: mods()? }
        }
        BK_IMG_INPUT_MODS => Input::Mods(mods()?),
        BK_IMG_INPUT_LEAVE => Input::Leave,
        BK_IMG_INPUT_FOCUS_LOST => Input::FocusLost,
        BK_IMG_INPUT_DEACTIVATED => Input::Deactivated,
        BK_IMG_INPUT_MODAL_OPENED => Input::ModalOpened,
        k => return Err(bad(format!("{k} is not a BK_IMG_INPUT_* value"))),
    })
}

fn blank() -> BkImgToolEvent {
    BkImgToolEvent {
        kind: 0,
        tool: 0,
        temporary: 0,
        cursor: 0,
        cursor_shape: 0,
        layer: 0,
        color: [0; 4],
        background: 0,
        x: 0.0,
        y: 0.0,
        text: std::ptr::null(),
        text_len: 0,
        has_position: 0,
        has_pixel: 0,
        pixel_x: 0,
        pixel_y: 0,
        has_color: 0,
        has_selection: 0,
        sel_x: 0,
        sel_y: 0,
        sel_w: 0,
        sel_h: 0,
    }
}

fn status_into(o: &mut BkImgToolEvent, s: &Status) {
    if let Some((x, y)) = s.position {
        (o.has_position, o.x, o.y) = (1, x, y);
    }
    if let Some((x, y)) = s.pixel {
        (o.has_pixel, o.pixel_x, o.pixel_y) = (1, x, y);
    }
    if let Some(c) = s.color {
        (o.has_color, o.color) = (1, c);
    }
    if let Some((x, y, w, h)) = s.selection {
        (o.has_selection, o.sel_x, o.sel_y, o.sel_w, o.sel_h) = (1, x, y, w, h);
    }
}

/// The C form of an event; its text goes into `text` (with a NUL), which the event points at.
fn event_of(e: ToolEvent, text: &mut Vec<u8>) -> BkImgToolEvent {
    let mut o = blank();
    let mut words = |s: &str, o: &mut BkImgToolEvent| {
        text.clear();
        text.extend_from_slice(s.as_bytes());
        text.push(0);
        o.text = text.as_ptr() as *const c_char;
        o.text_len = s.len();
    };
    match e {
        ToolEvent::Status(s) => {
            o.kind = BK_IMG_TOOL_EVENT_STATUS;
            status_into(&mut o, &s);
        }
        ToolEvent::StepMade(n) => {
            o.kind = BK_IMG_TOOL_EVENT_STEP_MADE;
            words(&n, &mut o);
        }
        ToolEvent::ToolChanged { tool, temporary } => {
            (o.kind, o.tool, o.temporary) = (BK_IMG_TOOL_EVENT_TOOL_CHANGED, tool_num(tool), yes(temporary));
        }
        ToolEvent::CursorChanged(c) => {
            (o.kind, o.cursor, o.cursor_shape) = (BK_IMG_TOOL_EVENT_CURSOR_CHANGED, cursor_num(c), c.shape().into());
        }
        ToolEvent::LayerChosen(id) => (o.kind, o.layer) = (BK_IMG_TOOL_EVENT_LAYER_CHOSEN, id.get()),
        ToolEvent::GuidesChanged => o.kind = BK_IMG_TOOL_EVENT_GUIDES_CHANGED,
        ToolEvent::ViewChanged => o.kind = BK_IMG_TOOL_EVENT_VIEW_CHANGED,
        ToolEvent::OptionsChanged => o.kind = BK_IMG_TOOL_EVENT_OPTIONS_CHANGED,
        ToolEvent::Refused(why) => {
            o.kind = BK_IMG_TOOL_EVENT_REFUSED;
            words(&why, &mut o);
        }
        ToolEvent::ColorPicked { color, background } => {
            (o.kind, o.color, o.background) = (BK_IMG_TOOL_EVENT_COLOR_PICKED, color, yes(background));
        }
        ToolEvent::ColorsChanged => o.kind = BK_IMG_TOOL_EVENT_COLORS_CHANGED,
        ToolEvent::Sampled(color) => (o.kind, o.color) = (BK_IMG_TOOL_EVENT_SAMPLED, color),
        ToolEvent::TextWanted { layer, at, text: t } => {
            o.kind = BK_IMG_TOOL_EVENT_TEXT_WANTED;
            o.layer = layer.map_or(0, LayerId::get);
            (o.x, o.y) = at;
            words(&t, &mut o);
        }
    }
    o
}

fn bytes_out(b: Vec<u8>, data: *mut *mut u8, len: *mut usize) -> Result<i32, i32> {
    crate::ffi_handle::bytes_out(b, data, len)
}

fn colour_in(p: *const f32) -> Option<[f32; 4]> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller promises four readable floats at a non-null pointer.
    let s = unsafe { std::slice::from_raw_parts(p, 4) };
    Some([s[0], s[1], s[2], s[3]])
}

// ------------------------------------------------------------------ the controller

/// Makes a controller: the move tool, default options, no current layer, black on white, the native platform. Free
/// with `bk_img_tools_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_new(out_tools: *mut *mut BkImgTools) -> i32 {
    irun(|| {
        let o = out(out_tools, "the new controller")?;
        *o = add(&TOOLS, Held { tools: Tools::new(), text: Vec::new() }) as *mut BkImgTools;
        Ok(BK_OK)
    })
}

/// Frees a controller (null is fine). A gesture under way is left as it is (finish or cancel it first).
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_free(tools: *mut BkImgTools) -> i32 {
    if tools.is_null() {
        return BK_OK;
    }
    free_keep(&TOOLS, tools as usize, "tools")
}

/// How many controller handles are live (for leak checks).
#[no_mangle]
pub extern "C" fn bk_img_tools_live_handles() -> usize {
    table(&TOOLS, |t| t.len())
}

/// Sets the platform whose primary modifier the controller follows (`BK_UI_PLATFORM_*`).
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_set_platform(tools: *mut BkImgTools, platform: u32) -> i32 {
    with_tools(tools, |t| {
        let p = match platform {
            crate::ffi_ui_menus::BK_UI_PLATFORM_MAC => Platform::Mac,
            crate::ffi_ui_menus::BK_UI_PLATFORM_OTHER => Platform::Other,
            _ => return Err(bad(format!("{platform} is not a BK_UI_PLATFORM_* value"))),
        };
        t.tools.set_platform(p);
        Ok(BK_OK)
    })
}

/// Handles one event: what it does to the document's history and the view, the overlay set on the view, and
/// events queued for `bk_img_tools_poll`. Fails, changing nothing, for values out of range (positions past 1e9,
/// pressures outside 0 to 1, more than 65536 samples, unknown kinds) or a document whose history is off; what a tool
/// cannot do is a `BK_IMG_TOOL_EVENT_REFUSED`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_event(
    tools: *mut BkImgTools,
    doc: *mut BkImgDoc,
    view: *mut BkImgView,
    input: *const BkImgToolInput,
) -> i32 {
    // SAFETY: the caller promises a non-null pointer is valid for reads.
    let e = unsafe { input.as_ref() };
    with_all(tools, doc, view, |t, h, v| {
        let e = e.ok_or_else(|| fail(BK_ERR_NULL, "the event is null"))?;
        let i = input_of(e)?;
        t.event(h, v, &i).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// The next event: 1 with it in `*event` (its text valid until the next poll), or 0 when there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_poll(tools: *mut BkImgTools, event: *mut BkImgToolEvent) -> i32 {
    with_tools(tools, |t| {
        let o = out(event, "the event")?;
        match t.tools.poll() {
            Some(e) => {
                *o = event_of(e, &mut t.text);
                Ok(1)
            }
            None => Ok(0),
        }
    })
}

/// The tool chosen (`tool`) and the tool in use (`active`, a temporary one while its key is held); nulls skipped.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_tool(tools: *const BkImgTools, tool: *mut u32, active: *mut u32) -> i32 {
    with_tools(tools, |t| {
        put(tool, tool_num(t.tools.tool()));
        put(active, tool_num(t.tools.active_tool()));
        Ok(BK_OK)
    })
}

/// Chooses a tool (`BK_IMG_TOOL_*`), finishing a gesture under way first.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_set_tool(
    tools: *mut BkImgTools,
    doc: *mut BkImgDoc,
    view: *mut BkImgView,
    tool: u32,
) -> i32 {
    with_all(tools, doc, view, |t, h, v| {
        let tool = tool_in(tool)?;
        t.set_tool_with(h, v, tool);
        Ok(BK_OK)
    })
}

/// Ends the gesture under way as if it finished where it was (a session committed, a gradient kept).
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_finish(tools: *mut BkImgTools, doc: *mut BkImgDoc, view: *mut BkImgView) -> i32 {
    with_all(tools, doc, view, |t, h, v| {
        t.finish(h, v);
        Ok(BK_OK)
    })
}

/// Cancels the gesture under way (its step cancelled, the view put back).
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_cancel(tools: *mut BkImgTools, doc: *mut BkImgDoc, view: *mut BkImgView) -> i32 {
    with_all(tools, doc, view, |t, h, v| {
        t.cancel(h, v);
        Ok(BK_OK)
    })
}

/// 1 if a gesture is under way (a step may be open), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_busy(tools: *const BkImgTools) -> i32 {
    with_tools(tools, |t| Ok(yes(t.tools.busy())))
}

/// Runs a command by name (`len` bytes: `"tool.brush"`, `"view.fit"`, ...; the list is `Tools::commands`'s in
/// `docs/editor.md`): 1 in `*ran`, or 0 for a name it does not know.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_run_command(
    tools: *mut BkImgTools,
    doc: *mut BkImgDoc,
    view: *mut BkImgView,
    name: *const c_char,
    len: usize,
    ran: *mut i32,
) -> i32 {
    with_all(tools, doc, view, |t, h, v| {
        let o = out(ran, "the answer")?;
        let n = opt_text(name, len, "command name")?.unwrap_or("");
        *o = yes(t.run_command(h, v, n).map_err(ierr)?);
        Ok(BK_OK)
    })
}

/// Adds the controller's commands to `ui` (ones it already has are kept) and binds their default shortcuts in the
/// scope of widget `scope_widget` (0: global) to those that have none there.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_install(ui: *mut crate::ffi_ui::BkUi, scope_widget: u32) -> i32 {
    crate::ffi_ui::with(ui, |u| {
        let s = crate::ffi_ui_menus::scope(u, scope_widget)?;
        Tools::install(u, s).map_err(crate::ffi_ui::err)?;
        Ok(BK_OK)
    })
}

/// The options and presets as text (`brightkiln tools 1`, one `group.key = value` a line), in a buffer to free with
/// `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_options(tools: *const BkImgTools, data: *mut *mut u8, len: *mut usize) -> i32 {
    with_tools(tools, |t| bytes_out(t.tools.settings().to_text().into_bytes(), data, len))
}

/// Sets the options and presets from text (`len` bytes; keys left out take their defaults). All or nothing: an
/// error names the line.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_set_options(tools: *mut BkImgTools, text: *const c_char, len: usize) -> i32 {
    with_tools(tools, |t| {
        let s = opt_text(text, len, "options text")?.unwrap_or("");
        let s = ToolSettings::from_text(s).map_err(ierr)?;
        t.tools.set_settings(s).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Applies the preset named by `len` bytes (its tool's options set, that tool chosen): 1 in `*applied`, or 0 when
/// there is no such preset.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_apply_preset(
    tools: *mut BkImgTools,
    name: *const c_char,
    len: usize,
    applied: *mut i32,
) -> i32 {
    with_tools(tools, |t| {
        let o = out(applied, "the answer")?;
        let n = opt_text(name, len, "preset name")?.unwrap_or("");
        *o = yes(t.tools.apply_preset(n));
        Ok(BK_OK)
    })
}

/// The current layer's id (0: none).
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_layer(tools: *const BkImgTools, layer: *mut u64) -> i32 {
    with_tools(tools, |t| {
        *out(layer, "the layer id")? = t.tools.layer().map_or(0, LayerId::get);
        Ok(BK_OK)
    })
}

/// Sets the current layer (0: none).
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_set_layer(tools: *mut BkImgTools, layer: u64) -> i32 {
    with_tools(tools, |t| {
        t.tools.set_layer((layer != 0).then(|| LayerId::from_u64(layer)));
        Ok(BK_OK)
    })
}

/// 1 if the painting tools work on the current layer's mask, else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_mask(tools: *const BkImgTools) -> i32 {
    with_tools(tools, |t| Ok(yes(t.tools.mask())))
}

/// Makes the painting tools work on the current layer's mask (not 0) or its pixels.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_set_mask(tools: *mut BkImgTools, on: i32) -> i32 {
    with_tools(tools, |t| {
        t.tools.set_mask(on != 0);
        Ok(BK_OK)
    })
}

/// The foreground and background colours, straight RGBA from 0 to 1 (four floats each; nulls skipped).
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_colors(tools: *const BkImgTools, fg: *mut f32, bg: *mut f32) -> i32 {
    with_tools(tools, |t| {
        for (p, c) in [(fg, t.tools.foreground()), (bg, t.tools.background())] {
            if !p.is_null() {
                // SAFETY: the caller promises four writable floats at a non-null pointer.
                unsafe { std::slice::from_raw_parts_mut(p, 4) }.copy_from_slice(&c);
            }
        }
        Ok(BK_OK)
    })
}

/// Sets the foreground and background colours (four floats each, clamped to 0 to 1; null keeps one). Nothing
/// changes when a value is not finite.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_set_colors(tools: *mut BkImgTools, fg: *const f32, bg: *const f32) -> i32 {
    with_tools(tools, |t| {
        let (f, b) = (colour_in(fg), colour_in(bg));
        if [f, b].iter().flatten().any(|c| !c.iter().all(|v| v.is_finite())) {
            return Err(bad("a colour's values must be finite"));
        }
        if let Some(c) = f {
            t.tools.set_foreground(c).map_err(ierr)?;
        }
        if let Some(c) = b {
            t.tools.set_background(c).map_err(ierr)?;
        }
        Ok(BK_OK)
    })
}

/// Gives the text the last `BK_IMG_TOOL_EVENT_TEXT_WANTED` asked for (`len` bytes of UTF-8): a new text layer, or
/// the text layer's new text. Fails when no text is wanted or the text cannot be held (control characters other
/// than `\n` and `\t`). `bk_img_tools_set_rich_text` gives styled text.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_set_text(
    tools: *mut BkImgTools,
    doc: *mut BkImgDoc,
    view: *mut BkImgView,
    text: *const c_char,
    len: usize,
) -> i32 {
    with_all(tools, doc, view, |t, h, v| {
        let s = opt_text(text, len, "text")?.unwrap_or("");
        t.set_text(h, v, s).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Gives styled text (copied) for the last `BK_IMG_TOOL_EVENT_TEXT_WANTED` (0.36), as `bk_img_tools_set_text` gives
/// plain text: the layer's rich text becomes `rich` as it is, root style, spans and tags. Start from
/// `bk_img_tools_wanted_rich_text`. A family the styles name that the layer has no font for is taken from the
/// document's other text layers. Fails as `bk_img_tools_set_text` does, and for styles out of range.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_set_rich_text(
    tools: *mut BkImgTools,
    doc: *mut BkImgDoc,
    view: *mut BkImgView,
    rich: *const BkRichText,
) -> i32 {
    let mut r = None;
    let code = crate::ffi_text::trun(|| {
        r = Some(lock(&*rich_of(rich)?).clone());
        Ok(BK_OK)
    });
    let Some(r) = r else { return code };
    with_all(tools, doc, view, |t, h, v| {
        t.set_rich_text(h, v, &r).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// The rich text of what the last `BK_IMG_TOOL_EVENT_TEXT_WANTED` asked for (0.36), to edit and give back with
/// `bk_img_tools_set_rich_text`: the text layer's as it is now, or for a new layer no text under the root style the
/// text options and the foreground colour give; a new handle to `*out_rich` (free with `bk_rich_text_free`), or
/// null when no text is wanted or the layer is gone.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_wanted_rich_text(
    tools: *const BkImgTools,
    doc: *const BkImgDoc,
    out_rich: *mut *mut BkRichText,
) -> i32 {
    irun(|| {
        let o = out(out_rich, "the rich text")?;
        let ts = find(&TOOLS, tools as usize, "tools")?;
        let ds = find(&DOCS, doc as usize, "document")?;
        let t = lock(&ts);
        let d = lock(&ds);
        *o = t.tools.wanted_rich_text(&d).map_or(std::ptr::null_mut(), new_rich);
        Ok(BK_OK)
    })
}

/// The cursor the tool wants (`BK_IMG_TOOL_CURSOR_*`) and its nearest `BK_CURSOR_*` shape (nulls skipped).
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_cursor(tools: *const BkImgTools, cursor: *mut u32, shape: *mut u32) -> i32 {
    with_tools(tools, |t| {
        let c = t.tools.cursor();
        put(cursor, cursor_num(c));
        put(shape, u32::from(c.shape()));
        Ok(BK_OK)
    })
}

/// Starts drawing what the view should show of the document: a free transform's preview while one is under way,
/// else the document (as `bk_img_view_update` does).
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_update_view(
    tools: *const BkImgTools,
    doc: *const BkImgDoc,
    view: *mut BkImgView,
) -> i32 {
    with_all(tools, doc, view, |t, h, v| {
        let shown = t.shown(h).clone();
        v.update(&shown);
        Ok(BK_OK)
    })
}

/// The points of the last stroke the brush or eraser painted, as `x, y, pressure` floats: at most `cap` points into
/// `points` (`3 · cap` floats), and how many there are in `count` (`cap` 0 to count them).
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_last_stroke(
    tools: *const BkImgTools,
    points: *mut f32,
    cap: usize,
    count: *mut usize,
) -> i32 {
    with_tools(tools, |t| {
        let v: Vec<[f32; 3]> = t.tools.last_stroke().iter().map(|p| [p.x, p.y, p.pressure]).collect();
        list(&v, points as *mut [f32; 3], cap, count)
    })
}

/// A gradient under way: 1 with its ends (`x0, y0, x1, y1`, canvas) in `ends`, or 0 when there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_gradient_ends(tools: *const BkImgTools, ends: *mut f64) -> i32 {
    with_tools(tools, |t| {
        let Some((a, b)) = t.tools.gradient_ends() else { return Ok(0) };
        if ends.is_null() {
            return Err(fail(BK_ERR_NULL, "the ends are null"));
        }
        // SAFETY: the caller promises four writable doubles at a non-null pointer.
        unsafe { std::slice::from_raw_parts_mut(ends, 4) }.copy_from_slice(&[a.0, a.1, b.0, b.1]);
        Ok(1)
    })
}

/// A free transform under way: 1 with its box's corners (top left, then clockwise: eight doubles) in `quad`, or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_transform_quad(tools: *const BkImgTools, quad: *mut f64) -> i32 {
    with_tools(tools, |t| {
        let Some(q) = t.tools.transform_quad() else { return Ok(0) };
        if quad.is_null() {
            return Err(fail(BK_ERR_NULL, "the quad is null"));
        }
        let v: Vec<f64> = q.iter().flat_map(|p| [p.0, p.1]).collect();
        // SAFETY: the caller promises eight writable doubles at a non-null pointer.
        unsafe { std::slice::from_raw_parts_mut(quad, 8) }.copy_from_slice(&v);
        Ok(1)
    })
}

/// A crop box under way: 1 with its centre, width, height and turn (degrees) in `crop` (five doubles), or 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_crop_box(tools: *const BkImgTools, crop: *mut f64) -> i32 {
    with_tools(tools, |t| {
        let Some((c, w, h, a)) = t.tools.crop_box() else { return Ok(0) };
        if crop.is_null() {
            return Err(fail(BK_ERR_NULL, "the box is null"));
        }
        // SAFETY: the caller promises five writable doubles at a non-null pointer.
        unsafe { std::slice::from_raw_parts_mut(crop, 5) }.copy_from_slice(&[c.0, c.1, w as f64, h as f64, a]);
        Ok(1)
    })
}

/// A free transform's box in numbers (`bk_img_tools_transform_numbers`; 0.34).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkImgTransformNumbers {
    /// The box's centre on the canvas (the average of its corners), x.
    pub x: f64,
    /// ... y.
    pub y: f64,
    /// The length of its top edge, canvas pixels.
    pub width: f64,
    /// The length of its left edge; negative when the box is mirrored.
    pub height: f64,
    /// The top edge's turn, degrees clockwise, above -180 up to 180.
    pub angle: f64,
    /// 1 when the box is a rectangle (scaled, turned, mirrored), 0 once skewed or distorted (ignored when set).
    pub rectangle: u8,
}

/// A free transform under way: 1 with its box in numbers in `*numbers`, or 0 when there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_transform_numbers(
    tools: *const BkImgTools,
    numbers: *mut BkImgTransformNumbers,
) -> i32 {
    with_tools(tools, |t| {
        let Some(n) = t.tools.transform_numbers() else { return Ok(0) };
        *out(numbers, "the numbers")? = BkImgTransformNumbers {
            x: n.x,
            y: n.y,
            width: n.width,
            height: n.height,
            angle: n.angle,
            rectangle: n.rectangle as u8,
        };
        Ok(1)
    })
}

/// Sets an open free transform's box from numbers: a rectangle centred at (`x`, `y`), `width` along its top edge
/// turned `angle` degrees clockwise, `height` down its side (negative: mirrored). Fails, changing nothing, when no
/// free transform is open, for numbers that are not finite, a centre past 1e9, or a width or height size under 0.01
/// or past 1e7.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_set_transform_numbers(
    tools: *mut BkImgTools,
    doc: *mut BkImgDoc,
    view: *mut BkImgView,
    numbers: *const BkImgTransformNumbers,
) -> i32 {
    // SAFETY: the caller promises a non-null pointer is valid for reads.
    let n = unsafe { numbers.as_ref() }.copied();
    with_all(tools, doc, view, |t, h, v| {
        let n = n.ok_or_else(|| fail(BK_ERR_NULL, "the numbers are null"))?;
        let tn = TransformNumbers::new(n.x, n.y, n.width, n.height, n.angle);
        t.set_transform_numbers(h, v, tn).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Opens or replaces a crop box from five doubles in `crop` (as `bk_img_tools_crop_box` gives them): centre x, y,
/// width, height (rounded to whole pixels, at least 1) and turn in degrees. The crop tool must be in use or a crop
/// box open. Fails, changing nothing, otherwise or for numbers out of range (a centre past 1e9, a side past 1e7).
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_set_crop_box(
    tools: *mut BkImgTools,
    doc: *mut BkImgDoc,
    view: *mut BkImgView,
    crop: *const f64,
) -> i32 {
    let c = if crop.is_null() {
        None
    } else {
        // SAFETY: the caller promises five readable doubles at a non-null pointer.
        let s = unsafe { std::slice::from_raw_parts(crop, 5) };
        Some([s[0], s[1], s[2], s[3], s[4]])
    };
    with_all(tools, doc, view, |t, h, v| {
        let c = c.ok_or_else(|| fail(BK_ERR_NULL, "the box is null"))?;
        t.set_crop_box(h, v, (c[0], c[1]), c[2], c[3], c[4]).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Starts dragging a new guide out of a ruler: `vertical` 1 for a vertical guide (from the ruler along the left
/// edge), 0 for a horizontal one (from the top); `pointer` the pointer that pressed it, at (`x`, `y`) logical
/// (usually just outside the view). The guide follows the pointer's moves (`bk_img_tools_event`) on whole pixels
/// and is added as one step (`"add guide"`) where it is released over the view; released outside it, it is not
/// made. A gesture under way is finished first.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_guide_from_ruler(
    tools: *mut BkImgTools,
    doc: *mut BkImgDoc,
    view: *mut BkImgView,
    pointer: u32,
    vertical: u8,
    x: f64,
    y: f64,
) -> i32 {
    with_all(tools, doc, view, |t, h, v| {
        if vertical > 1 {
            return Err(bad(format!("vertical is 0 or 1, not {vertical}")));
        }
        t.guide_from_ruler(h, v, pointer, vertical == 1, (x, y)).map_err(ierr)?;
        Ok(BK_OK)
    })
}

/// Makes the next press of the primary button sample a colour for the app (`BK_IMG_TOOL_EVENT_SAMPLED`) instead of
/// doing what the tool does; the colours are unchanged. Escape or `bk_img_tools_cancel` stops it.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_sample_once(
    tools: *mut BkImgTools,
    doc: *mut BkImgDoc,
    view: *mut BkImgView,
) -> i32 {
    with_all(tools, doc, view, |t, h, v| {
        t.sample_once(h, v);
        Ok(BK_OK)
    })
}

/// 1 while the next press samples a colour for the app (`bk_img_tools_sample_once`), else 0.
#[no_mangle]
pub unsafe extern "C" fn bk_img_tools_sampling(tools: *const BkImgTools) -> i32 {
    with_tools(tools, |t| Ok(yes(t.tools.sampling())))
}
