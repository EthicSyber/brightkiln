//! The tool controller: pointer, pen, wheel and key events in view coordinates turned into document commands
//! ([`Tools`]), headless, the base of the editor app.

mod brush;
mod fills;
mod moving;
mod nav;
mod options;
mod select;
mod smooth;
mod snap;
mod xform;

pub use options::{
    BrushOptions, CropOptions, EyedropperOptions, FillOptions, GeneralOptions, GradientOptions, GradientStops,
    LassoOptions, MarqueeOptions, MarqueeShape, MoveOptions, PenOptions, Preset, PressureCurve, TextOptions,
    ToolOptions, ToolSettings, WandOptions, ZoomOptions,
};
pub use xform::TransformNumbers;

use super::{Combine, Document, History, LayerId, Overlay, View};
use crate::actions::Mods;
use crate::cursor::{
    BK_CURSOR_ARROW, BK_CURSOR_CROSSHAIR, BK_CURSOR_GRAB, BK_CURSOR_GRABBING, BK_CURSOR_MOVE, BK_CURSOR_NOT_ALLOWED,
    BK_CURSOR_RESIZE_EW, BK_CURSOR_RESIZE_NESW, BK_CURSOR_RESIZE_NS, BK_CURSOR_RESIZE_NWSE, BK_CURSOR_TEXT,
};
use crate::imaging::ImagingError;
use crate::keys::{
    BK_K_0, BK_K_1, BK_K_9, BK_K_A, BK_K_B, BK_K_BACKSPACE, BK_K_C, BK_K_D, BK_K_DELETE, BK_K_DOWN, BK_K_E,
    BK_K_EQUALS, BK_K_ESCAPE, BK_K_G, BK_K_H, BK_K_I, BK_K_KP_ENTER, BK_K_L, BK_K_LEFT, BK_K_LEFTBRACKET, BK_K_M,
    BK_K_MINUS, BK_K_R, BK_K_RETURN, BK_K_RIGHT, BK_K_RIGHTBRACKET, BK_K_SPACE, BK_K_T, BK_K_UP, BK_K_V, BK_K_W,
    BK_K_X, BK_K_Z,
};
use crate::ui::{Chord, Platform, Scope, Ui, UiError};
use std::collections::VecDeque;

/// The most samples one event may carry.
const MAX_SAMPLES: usize = 1 << 16;
/// Coordinates past this (logical pixels) are refused.
const FAR: f64 = 1e9;

/// A tool ([`Tools::set_tool`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Tool {
    /// Moves the current layer (or what is selected of it) and drags guides; arrows nudge it.
    Move,
    /// Selects a rectangle or an ellipse.
    Marquee,
    /// Selects a freehand or polygonal outline.
    Lasso,
    /// Selects by colour from a pixel ([`Wand`](super::Wand)).
    Wand,
    /// Moves the view.
    Pan,
    /// Zooms the view.
    Zoom,
    /// Turns the view.
    RotateView,
    /// Crops the canvas to a box, turned to straighten it if need be.
    Crop,
    /// Paints with the foreground colour ([`BrushOptions`]).
    Brush,
    /// Erases (paints transparency, or 0 on a mask).
    Eraser,
    /// Picks the foreground colour from the canvas (Alt: the background colour).
    Eyedropper,
    /// Fills the region of a colour with the foreground colour (the paint bucket).
    Fill,
    /// Draws a gradient from the colours along a line dragged.
    Gradient,
    /// Places a text layer, or picks one to edit or move.
    Text,
}

impl Tool {
    /// The tool's name in text and events: `move`, `marquee`, `lasso`, `wand`, `pan`, `zoom`, `rotate_view`,
    /// `crop`, `brush`, `eraser`, `eyedropper`, `fill`, `gradient`, `text`.
    pub fn name(self) -> &'static str {
        match self {
            Tool::Move => "move",
            Tool::Marquee => "marquee",
            Tool::Lasso => "lasso",
            Tool::Wand => "wand",
            Tool::Pan => "pan",
            Tool::Zoom => "zoom",
            Tool::RotateView => "rotate_view",
            Tool::Crop => "crop",
            Tool::Brush => "brush",
            Tool::Eraser => "eraser",
            Tool::Eyedropper => "eyedropper",
            Tool::Fill => "fill",
            Tool::Gradient => "gradient",
            Tool::Text => "text",
        }
    }

    /// The tool of this name.
    pub fn from_name(name: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.name() == name)
    }

    /// Every tool.
    pub const ALL: [Tool; 14] = [
        Tool::Move,
        Tool::Marquee,
        Tool::Lasso,
        Tool::Wand,
        Tool::Pan,
        Tool::Zoom,
        Tool::RotateView,
        Tool::Crop,
        Tool::Brush,
        Tool::Eraser,
        Tool::Eyedropper,
        Tool::Fill,
        Tool::Gradient,
        Tool::Text,
    ];

    fn selects(self) -> bool {
        matches!(self, Tool::Marquee | Tool::Lasso | Tool::Wand)
    }

    /// The tools Alt turns into the eyedropper while held.
    fn paints(self) -> bool {
        matches!(self, Tool::Brush | Tool::Eraser | Tool::Fill | Tool::Gradient)
    }
}

/// What made an event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Device {
    /// A mouse or a trackpad (pressure 1).
    #[default]
    Mouse,
    /// A pen's tip (its pressure goes through [`PenOptions::pressure`]).
    Pen,
    /// A pen's eraser end: the eraser is the tool while events come from it.
    Eraser,
    /// A finger.
    Touch,
}

/// A pointer button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Button {
    /// The left button, a pen's tip, a finger.
    #[default]
    Primary,
    /// The right button.
    Secondary,
    /// The middle button (pans, whatever the tool).
    Middle,
}

impl Button {
    /// The button's bit in [`Input::Move`]'s `buttons`.
    pub fn bit(self) -> u8 {
        match self {
            Button::Primary => 1,
            Button::Secondary => 2,
            Button::Middle => 4,
        }
    }
}

/// Where a pointer was, and when: one sample of a move (several when the platform coalesces high-rate input).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// The position in logical pixels of the view (sub-pixel), its top-left corner at (0, 0).
    pub x: f64,
    /// See [`Sample::x`].
    pub y: f64,
    /// The time in seconds, on the caller's clock (only differences matter: double clicks).
    pub time: f64,
    /// Pen pressure from 0 to 1 (read only from pens; mice and fingers press fully).
    pub pressure: f32,
    /// A pen's tilt in degrees along x and y (-90 to 90; 0 upright). Carried, not read by any tool yet.
    pub tilt: [f32; 2],
}

impl Sample {
    /// A sample at `(x, y)` at `time`, full pressure, upright.
    pub fn at(x: f64, y: f64, time: f64) -> Sample {
        Sample { x, y, time, pressure: 1.0, tilt: [0.0, 0.0] }
    }

    fn check(&self) -> Result<(), ImagingError> {
        let ok = self.x.is_finite()
            && self.y.is_finite()
            && self.x.abs() <= FAR
            && self.y.abs() <= FAR
            && self.time.is_finite()
            && (0.0..=1.0).contains(&self.pressure)
            && self.tilt.iter().all(|t| (-90.0..=90.0).contains(t));
        if ok {
            Ok(())
        } else {
            Err(ImagingError::invalid(
                "a sample needs finite coordinates (at most 1e9) and time, pressure 0 to 1 and tilt -90 to 90",
            ))
        }
    }
}

/// An event given to [`Tools::event`]. Positions are logical pixels of the view; every event that has them carries
/// the modifiers held, which the controller follows (so a missed key release does not stick).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Input {
    /// A button went down.
    Down {
        /// Which pointer (a mouse is 0; touches and pens their own numbers).
        pointer: u32,
        /// What it is.
        device: Device,
        /// The button.
        button: Button,
        /// Where and when.
        at: Sample,
        /// The modifiers held.
        mods: Mods,
    },
    /// The pointer moved (with or without buttons held).
    Move {
        /// Which pointer.
        pointer: u32,
        /// What it is.
        device: Device,
        /// The buttons held ([`Button::bit`]s): a gesture whose button is no longer held ends as if released.
        buttons: u8,
        /// The samples since the last event, oldest first (at least one).
        samples: Vec<Sample>,
        /// The modifiers held.
        mods: Mods,
    },
    /// A button went up.
    Up {
        /// Which pointer.
        pointer: u32,
        /// The button.
        button: Button,
        /// Where and when.
        at: Sample,
        /// The modifiers held.
        mods: Mods,
    },
    /// The wheel turned: by lines (`lines`, a mouse's notches) or by logical pixels (a trackpad).
    Wheel {
        /// Right is positive.
        dx: f64,
        /// Down is positive.
        dy: f64,
        /// Whether the amounts are lines.
        lines: bool,
        /// Where the pointer is.
        x: f64,
        /// See `x`.
        y: f64,
        /// The modifiers held.
        mods: Mods,
    },
    /// A key went down (or repeated) or up: `BK_K_*` codes. Keys bound as shortcuts reach the controller as
    /// commands ([`Tools::run_command`]); these are the keys held or used inside a gesture (Space, Escape, Enter,
    /// arrows, Backspace) and the number keys (opacity: two within [`GeneralOptions::digit_time`] make one value).
    Key {
        /// The key.
        key: i32,
        /// Down (true) or up.
        down: bool,
        /// A repeat of a key held down.
        repeat: bool,
        /// The time in seconds, on the clock of the pointer's samples.
        time: f64,
        /// The modifiers held.
        mods: Mods,
    },
    /// The modifiers changed (and nothing else).
    Mods(Mods),
    /// The pointer left the view.
    Leave,
    /// The view lost the keyboard focus.
    FocusLost,
    /// The window was deactivated.
    Deactivated,
    /// A modal dialog opened over the view.
    ModalOpened,
}

impl Input {
    /// A mouse's primary button down at `(x, y)`.
    pub fn press(x: f64, y: f64, time: f64, mods: Mods) -> Input {
        Input::Down { pointer: 0, device: Device::Mouse, button: Button::Primary, at: Sample::at(x, y, time), mods }
    }

    /// A mouse moving to `(x, y)` with its primary button held (`held`) or not.
    pub fn drag(x: f64, y: f64, time: f64, held: bool, mods: Mods) -> Input {
        Input::Move {
            pointer: 0,
            device: Device::Mouse,
            buttons: if held { 1 } else { 0 },
            samples: vec![Sample::at(x, y, time)],
            mods,
        }
    }

    /// A mouse's primary button up at `(x, y)`.
    pub fn release(x: f64, y: f64, time: f64, mods: Mods) -> Input {
        Input::Up { pointer: 0, button: Button::Primary, at: Sample::at(x, y, time), mods }
    }

    /// A key down (`down`) or up, at time 0.
    pub fn key(key: i32, down: bool, mods: Mods) -> Input {
        Input::Key { key, down, repeat: false, time: 0.0, mods }
    }

    /// A key down (`down`) or up at `time`.
    pub fn key_at(key: i32, down: bool, time: f64, mods: Mods) -> Input {
        Input::Key { key, down, repeat: false, time, mods }
    }

    fn check(&self) -> Result<(), ImagingError> {
        match self {
            Input::Down { at, .. } | Input::Up { at, .. } => at.check(),
            Input::Move { samples, .. } => {
                if samples.is_empty() || samples.len() > MAX_SAMPLES {
                    return Err(ImagingError::invalid("a move holds 1 to 65536 samples"));
                }
                samples.iter().try_for_each(Sample::check)
            }
            Input::Wheel { dx, dy, x, y, .. } => {
                if [dx, dy, x, y].iter().all(|v| v.is_finite() && v.abs() <= FAR) {
                    Ok(())
                } else {
                    Err(ImagingError::invalid("a wheel event needs finite amounts and position (at most 1e9)"))
                }
            }
            Input::Key { time, .. } if !time.is_finite() => Err(ImagingError::invalid("a key's time must be finite")),
            _ => Ok(()),
        }
    }

    fn mods(&self) -> Option<Mods> {
        match self {
            Input::Down { mods, .. }
            | Input::Move { mods, .. }
            | Input::Up { mods, .. }
            | Input::Wheel { mods, .. }
            | Input::Key { mods, .. }
            | Input::Mods(mods) => Some(*mods),
            _ => None,
        }
    }
}

/// The cursor a tool wants: data the app maps to its own pictures ([`ToolCursor::shape`] gives the nearest
/// `BK_CURSOR_*` shape).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ToolCursor {
    /// The usual arrow.
    Arrow,
    /// A thin cross (selecting, picking).
    Crosshair,
    /// A cross with a plus: adding to the selection.
    CrosshairAdd,
    /// With a minus: subtracting.
    CrosshairSubtract,
    /// With an x: intersecting.
    CrosshairIntersect,
    /// Moving a layer, a selection or its outline.
    Move,
    /// An open hand (the view can be dragged).
    Grab,
    /// A closed hand (it is).
    Grabbing,
    /// A magnifier with a plus.
    ZoomIn,
    /// With a minus.
    ZoomOut,
    /// Turning the view.
    Rotate,
    /// A vertical guide can be dragged left and right.
    ResizeEw,
    /// A horizontal guide up and down.
    ResizeNs,
    /// A handle along the top-left to bottom-right diagonal.
    ResizeNwse,
    /// A handle along the top-right to bottom-left diagonal.
    ResizeNesw,
    /// Nothing can be done here (a locked layer, say).
    NotAllowed,
    /// A painting tool: a small cross (the brush's outline is drawn as an overlay).
    Brush,
    /// The eyedropper.
    Eyedropper,
    /// The paint bucket.
    Fill,
    /// Placing text.
    Text,
}

impl ToolCursor {
    /// The nearest of brightkiln's standard shapes (`BK_CURSOR_*`), for apps without pictures of their own.
    pub fn shape(self) -> u32 {
        match self {
            ToolCursor::Arrow => BK_CURSOR_ARROW,
            ToolCursor::Crosshair
            | ToolCursor::Brush
            | ToolCursor::Eyedropper
            | ToolCursor::Fill
            | ToolCursor::CrosshairAdd
            | ToolCursor::CrosshairSubtract
            | ToolCursor::CrosshairIntersect
            | ToolCursor::ZoomIn
            | ToolCursor::ZoomOut => BK_CURSOR_CROSSHAIR,
            ToolCursor::Move => BK_CURSOR_MOVE,
            ToolCursor::Grab | ToolCursor::Rotate => BK_CURSOR_GRAB,
            ToolCursor::Grabbing => BK_CURSOR_GRABBING,
            ToolCursor::ResizeEw => BK_CURSOR_RESIZE_EW,
            ToolCursor::ResizeNs => BK_CURSOR_RESIZE_NS,
            ToolCursor::ResizeNwse => BK_CURSOR_RESIZE_NWSE,
            ToolCursor::ResizeNesw => BK_CURSOR_RESIZE_NESW,
            ToolCursor::NotAllowed => BK_CURSOR_NOT_ALLOWED,
            ToolCursor::Text => BK_CURSOR_TEXT,
        }
    }
}

/// What the status bar shows ([`ToolEvent::Status`]).
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Status {
    /// The canvas point under the pointer (none when the pointer is not over the view).
    pub position: Option<(f64, f64)>,
    /// The canvas pixel under it (it may lie off the canvas).
    pub pixel: Option<(i64, i64)>,
    /// The merged image's colour there, as codes at the document's depth (0 to 255 or 65535), when the pixel is
    /// on the canvas.
    pub color: Option<[u16; 4]>,
    /// The selection's bounds (none when nothing is selected), or the box being drawn while a marquee is dragged.
    pub selection: Option<(i64, i64, u32, u32)>,
}

/// What the controller tells the app ([`Tools::poll`]).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ToolEvent {
    /// What the status bar shows changed.
    Status(Status),
    /// A gesture made a history step of this name (the document or its selection changed).
    StepMade(String),
    /// The tool in use changed (`temporary`: held by a key, and back when it is released).
    ToolChanged {
        /// The tool now in use.
        tool: Tool,
        /// Whether a held key chose it.
        temporary: bool,
    },
    /// The cursor changed.
    CursorChanged(ToolCursor),
    /// The current layer changed (the move tool picked one).
    LayerChosen(LayerId),
    /// The view's guides changed (one was dragged or removed).
    GuidesChanged,
    /// The view's zoom, origin, rotation or flip changed.
    ViewChanged,
    /// The options changed (from a command or a preset).
    OptionsChanged,
    /// A gesture could not be done (a locked layer, no layer, ...): why.
    Refused(String),
    /// The eyedropper picked a colour: codes at the document's depth (0 to 255 or 65535), now the foreground
    /// colour, or the background colour (`background`).
    ColorPicked {
        /// The colour's codes.
        color: [u16; 4],
        /// Whether it went to the background colour.
        background: bool,
    },
    /// The foreground or background colour changed otherwise (swapped, reset, set).
    ColorsChanged,
    /// The press [`Tools::sample_once`] asked for sampled this colour: codes at the document's depth (0 to 255 or
    /// 65535); the foreground colour is unchanged (0.34).
    Sampled([u16; 4]),
    /// The text tool wants text from the app's field: for a new text layer at canvas point `at` (`layer` none), or
    /// for the text layer `layer` (its text now `text`). The app gives it with [`Tools::set_text`].
    TextWanted {
        /// The text layer clicked, or none for a new one.
        layer: Option<LayerId>,
        /// The canvas point clicked (a new layer's origin: the top of its first line, at its alignment point).
        at: (f64, f64),
        /// The layer's text now (empty for a new one).
        text: String,
    },
}

/// A box on the canvas: left, top, width, height.
type Bounds = (i64, i64, u32, u32);

/// A gesture under way.
#[derive(Clone, Debug)]
enum Gesture {
    /// The view dragged (the pan tool, Space, the middle button).
    Pan { pointer: u32, button: Button, last: (f64, f64), start: ViewAt },
    /// The zoom tool pressed.
    Zoom { pointer: u32, press: (f64, f64), at: (f64, f64), dragged: bool, start: ViewAt },
    /// The view turned.
    Rotate { pointer: u32, angle0: f64, start: ViewAt },
    /// A marquee drawn.
    Marquee {
        pointer: u32,
        press: (f64, f64),
        a: (f64, f64),
        b: (f64, f64),
        last: (f64, f64),
        combine: Combine,
        dragged: bool,
    },
    /// A freehand lasso drawn.
    Lasso { pointer: u32, press: (f64, f64), points: Vec<(f64, f64)>, combine: Combine, dragged: bool },
    /// A polygonal lasso: corners so far (no button held between clicks).
    Polygon { points: Vec<(f64, f64)>, hover: Option<(f64, f64)>, combine: Combine },
    /// A layer (or what is selected of it) or the selection's outline moved.
    Moving {
        pointer: u32,
        press: (f64, f64),
        start: (f64, f64),
        what: Moved,
        delta: (i32, i32),
        open: bool,
        dragged: bool,
        before: (u64, u64, u32, u32),
        /// A text layer pressed with the text tool: a click without a drag asks for its text.
        text: bool,
        /// What moves, on the canvas before the move (x0, y0, x1, y1), found at the first drag, for snapping.
        span: Option<Option<[f64; 4]>>,
    },
    /// A guide of the document dragged: the one at `index` of the guides as they were (`before`), or a new one
    /// from a ruler (`index` none); `open` while its step is held open.
    Guide { pointer: u32, index: Option<usize>, vertical: bool, before: Vec<super::Guide>, open: bool },
    /// A free transform (open until committed or cancelled).
    Xform(Box<xform::Xf>),
    /// A crop box (open until committed or cancelled).
    Crop(Box<xform::Cropping>),
    /// A brush or eraser stroke, live on the history.
    Stroke(Box<brush::Live>),
    /// The eyedropper held down.
    Pick { pointer: u32, background: bool },
    /// A gradient: drawn in a step held open, its ends draggable until committed or cancelled.
    Gradient(Box<fills::Grad>),
    /// The text tool pressed away from text layers: a click asks for point text there, a drag for area text in
    /// the box dragged (canvas corners `a` and `b`).
    TextBox { pointer: u32, press: (f64, f64), a: (f64, f64), b: (f64, f64), dragged: bool },
}

/// What a move moves.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Moved {
    Layer(LayerId),
    Selected(LayerId),
    Outline,
}

/// A view's place, to put back when a view gesture is cancelled.
#[derive(Clone, Copy, Debug)]
struct ViewAt {
    zoom: f64,
    origin: (i64, i64),
    rotation: f64,
}

impl ViewAt {
    fn of(v: &View) -> ViewAt {
        ViewAt { zoom: v.zoom(), origin: v.origin(), rotation: v.rotation() }
    }

    fn restore(&self, v: &mut View) {
        let _ = v.set_rotation(self.rotation);
        let _ = v.set_zoom(self.zoom, None);
        v.set_origin(self.origin.0, self.origin.1);
    }
}

/// A held key choosing a temporary tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    Space,
    Primary,
    /// Alt with a painting tool: the eyedropper.
    Alt,
    /// A pen's eraser end: the eraser.
    PenEraser,
}

/// What the text tool's field is for ([`Tools::set_text`]): point text at a canvas point, area text in a canvas
/// box (x, y, width, height), or a text layer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TextFor {
    New((f64, f64)),
    NewArea((f64, f64, f64, f64)),
    Layer(LayerId),
}

/// The tool controller: turns pointer, pen, wheel and key events in view coordinates into document commands on a
/// [`History`] and changes of a [`View`], headless.
///
/// The controller holds no document and no view: each call takes the history it changes and the view the events
/// happened in (positions are the view's logical pixels, mapped through its zoom, pan, rotation and flip with
/// [`View::to_canvas`]). It sets the view's overlay ([`View::set_overlay`]) to what the gesture shows (rubber bands,
/// outlines being drawn, a box to zoom to); the app updates and draws the view as usual. What it tells the app is
/// polled ([`Tools::poll`]): the status bar's contents, steps made, tool and cursor changes.
///
/// **Gestures and history.** Each gesture makes at most one history step, named after what it did (`"move"`,
/// `"move selection"`, `"select rectangle"`, ...). A move changes the document live: while it is dragged the
/// controller holds a step open, cancelling it and doing the move again from the gesture's start at each new place
/// (so the step, and a script recording it, holds only the final command). Selection tools change nothing until
/// their gesture ends. Escape cancels a gesture (the step is cancelled, the view put back); Enter finishes a
/// polygonal lasso. Call [`Tools::finish`] or [`Tools::cancel`] before changing the history yourself in the middle of
/// a gesture (an open gradient holds a step open).
///
/// **Sessions.** A free transform (`edit.free_transform`) and a crop box stay open across clicks until Enter, a
/// double click inside, a tool chosen or [`Tools::finish`] commits them (one step: `"free transform"`, `"crop"`) or
/// Escape cancels them (nothing changes). A free transform's box has handles at its corners and edges' middles and a
/// pivot: a corner scales with the opposite corner fixed (Shift keeps the proportions, Alt scales about the centre,
/// the primary modifier moves the corner alone: a perspective), an edge moves along the box's other axis, a press
/// inside moves the box, outside turns it about the pivot (Shift snaps to [`GeneralOptions::snap_angle`]); arrows
/// move it. While it is open, [`Tools::shown`] is a preview (the layer transformed bilinearly); the commit uses the
/// document's sampler. A crop box is drawn on whole pixels and changed by its handles (Shift keeps the proportions),
/// moved from inside, turned from outside; the primary modifier draws a line to straighten (the box turns so the
/// line becomes level or upright; a whole-canvas box when there was none). Committed, a turned box turns the
/// canvas the other way ([`History::rotate`]) and crops to the box ([`History::crop`], dropping what falls outside
/// unless [`CropOptions::delete`] is off). An interruption puts back a session's drag and keeps it open.
///
/// **Painting.** The brush and the eraser paint the current layer's pixels (or its mask, [`Tools::set_mask`]) as a
/// live stroke ([`History::stroke_begin`]): each event's points are painted at once (only the canvas tiles they
/// touch change, so a view redraws only the chunks over them), and the release makes one step (`"brush"`,
/// `"eraser"`) holding the stroke's points, which a script plays back to the same pixels. The pointer's samples go
/// through a stabiliser (a string [`BrushOptions::smoothing`] logical pixels long pulled by the pointer) and
/// centripetal Catmull-Rom curves between its points (cut into steps of at most a quarter of the brush's size; one
/// point of lag, the tail drawn to the pointer's last place on release); the points depend on the events alone.
/// A pen's pressure goes through [`PenOptions::pressure`] (mice and fingers press fully); a pen's eraser end is the
/// eraser, with its own options, while its events come. Shift+click draws a straight line on from where the last
/// stroke on the layer ended. The view's overlay shows the brush's outline at the pointer. The eyedropper picks the
/// foreground colour (Alt: the background) from the merged image or the current layer, averaging 1, 3 or 5 pixels
/// a side ([`ToolEvent::ColorPicked`], codes at the document's depth); Alt held with a painting tool is the
/// eyedropper. The paint bucket fills from the pixel clicked (`"fill"`). A gradient is drawn as it is dragged, in a
/// step held open and drawn again from the start at each change; once released its two ends stay as handles to
/// drag (Shift snaps the angle), and it is kept (`"gradient"`) by Enter, a press away from its ends (which starts
/// another), a tool chosen or [`Tools::finish`], dropped by Escape or undo. The text tool asks the app for text
/// ([`ToolEvent::TextWanted`], answered with [`Tools::set_text`]): a click on a text layer for its text (a drag
/// moves it), elsewhere for a new layer at the point. [`Tools::foreground`] and [`Tools::background`] are the
/// colours; number keys set the active painting tool's opacity (two quickly for an exact percent).
///
/// **Interruptions.** Focus lost, the window deactivated, a modal dialog opening or a second pointer pressing cancel
/// the gesture under way (and release keys held for temporary tools), except a stroke, which is kept as painted so
/// far; the pointer leaving the view does not (a drag goes on with positions outside it). A move whose `buttons` no
/// longer hold the gesture's button ends the gesture as a release where it was last.
///
/// **Modifiers.** Selection tools combine by the modifiers held at the press (Shift adds, Alt subtracts, both
/// intersect); during a marquee's drag Shift makes it square (a circle) and Alt draws it from its centre, and holding
/// Space moves it. A move constrained by Shift goes along an axis or a diagonal. With a selection tool and no
/// modifier, a press inside the selection moves its outline. Temporary tools: Space held chooses the pan tool (with
/// the primary modifier, the zoom tool), the primary modifier (Cmd on a Mac, Ctrl elsewhere; [`Platform`]) held with
/// a selection tool the move tool; they end when the key is released (after the gesture under way). The middle
/// button pans with any tool; the wheel scrolls (Shift: sideways) or, with the primary modifier, zooms about the
/// pointer.
///
/// **Keys and commands.** [`Tools::commands`] lists the commands with their default shortcuts (tool keys, zoom,
/// selection, undo); [`Tools::install`] adds them to a [`Ui`] and [`Tools::run_command`] runs one by name. Arrows
/// nudge the current layer (or what is selected of it) with the move tool, the selection's outline with a selection
/// tool: one step a press, [`GeneralOptions::nudge`] canvas pixels (Shift: [`GeneralOptions::big_nudge`]).
///
/// ```
/// use brightkiln::actions::Mods;
/// use brightkiln::imaging::doc::tools::{Input, Tool, ToolEvent, Tools};
/// use brightkiln::imaging::doc::{Document, History, View};
/// use brightkiln::imaging::Depth;
/// let doc = Document::new(100, 80, Depth::U8).unwrap();
/// let mut hist = History::new(doc, Default::default());
/// let mut view = View::new(400, 300, 1.0).unwrap();
/// view.set_zoom(2.0, None).unwrap();
/// view.set_origin(0, 0);
/// let mut tools = Tools::new();
/// tools.set_tool(Tool::Marquee);
/// let n = Mods::NONE;
/// for e in [Input::press(20.0, 20.0, 0.0, n), Input::drag(60.0, 40.0, 0.1, true, n), Input::release(60.0, 40.0, 0.2, n)] {
///     tools.event(&mut hist, &mut view, &e).unwrap();
/// }
/// // the canvas rectangle from (10, 10) to (30, 20) is selected, in one step
/// assert_eq!(hist.document().selection_bounds(), Some(brightkiln::Rect { x: 10, y: 10, w: 20, h: 10 }));
/// assert!(std::iter::from_fn(|| tools.poll()).any(|e| e == ToolEvent::StepMade("select rectangle".into())));
/// ```
#[derive(Debug)]
pub struct Tools {
    tool: Tool,
    /// A temporary tool, what holds it, and whether its key was released while its gesture went on.
    temp: Option<(Tool, Hold, bool)>,
    settings: ToolSettings,
    platform: Platform,
    layer: Option<LayerId>,
    mods: Mods,
    space: bool,
    gesture: Option<Gesture>,
    /// The pointer's last place over the view (logical), none once it left.
    hover: Option<(f64, f64)>,
    /// The last press: time, place, button, count.
    last_down: Option<(f64, (f64, f64), Button, u32)>,
    events: VecDeque<ToolEvent>,
    cursor: ToolCursor,
    status: Status,
    /// The selection's bounds, by selection stamp.
    sel_bounds: Option<(u64, Option<Bounds>)>,
    /// The overlay last set on the view.
    shown: Vec<Overlay>,
    /// The foreground and background colours, straight RGBA 0 to 1.
    colors: [[f32; 4]; 2],
    /// Painting tools work on the current layer's mask.
    mask: bool,
    /// Where the last stroke ended (layer, mask, canvas point), for Shift+click lines.
    stroke_end: Option<(LayerId, bool, (f32, f32))>,
    /// The points of the last stroke painted.
    last_points: Vec<super::StrokePoint>,
    /// A number key waiting for a second: digit, time, tool.
    digit: Option<(u32, f64, Tool)>,
    /// The fill tool G chooses (fill or gradient, the last chosen).
    fill_group: Tool,
    /// What the text field is for.
    text_for: Option<TextFor>,
    /// The pressure of the last sample (after the curve).
    pressure: f32,
    /// The next press samples a colour for the app ([`Tools::sample_once`]).
    sampling: bool,
}

impl Default for Tools {
    fn default() -> Tools {
        Tools::new()
    }
}

/// The commands [`Tools::commands`] lists: name, key, modifiers, primary modifier.
const COMMANDS: [(&str, i32, Mods, bool); 39] = [
    ("tool.move", BK_K_V, Mods::NONE, false),
    ("tool.marquee", BK_K_M, Mods::NONE, false),
    ("tool.marquee_shape", BK_K_M, Mods::SHIFT, false),
    ("tool.lasso", BK_K_L, Mods::NONE, false),
    ("tool.lasso_mode", BK_K_L, Mods::SHIFT, false),
    ("tool.wand", BK_K_W, Mods::NONE, false),
    ("tool.pan", BK_K_H, Mods::NONE, false),
    ("tool.zoom", BK_K_Z, Mods::NONE, false),
    ("tool.rotate_view", BK_K_R, Mods::NONE, false),
    ("tool.crop", BK_K_C, Mods::NONE, false),
    ("tool.brush", BK_K_B, Mods::NONE, false),
    ("tool.eraser", BK_K_E, Mods::NONE, false),
    ("tool.eyedropper", BK_K_I, Mods::NONE, false),
    ("tool.fill_group", BK_K_G, Mods::NONE, false),
    ("tool.fill_cycle", BK_K_G, Mods::SHIFT, false),
    ("tool.fill", 0, Mods::NONE, false),
    ("tool.gradient", 0, Mods::NONE, false),
    ("tool.text", BK_K_T, Mods::NONE, false),
    ("brush.smaller", BK_K_LEFTBRACKET, Mods::NONE, false),
    ("brush.larger", BK_K_RIGHTBRACKET, Mods::NONE, false),
    ("brush.softer", BK_K_LEFTBRACKET, Mods::SHIFT, false),
    ("brush.harder", BK_K_RIGHTBRACKET, Mods::SHIFT, false),
    ("color.swap", BK_K_X, Mods::NONE, false),
    ("color.reset", BK_K_D, Mods::NONE, false),
    ("edit.paint_mask", 0, Mods::NONE, false),
    ("edit.free_transform", BK_K_T, Mods::NONE, true),
    ("view.zoom_in", BK_K_EQUALS, Mods::NONE, true),
    ("view.zoom_out", BK_K_MINUS, Mods::NONE, true),
    ("view.fit", BK_K_0, Mods::NONE, true),
    ("view.actual_size", BK_K_1, Mods::NONE, true),
    ("view.reset_rotation", BK_K_R, Mods::SHIFT, false),
    ("view.flip", 0, Mods::NONE, false),
    ("select.all", BK_K_A, Mods::NONE, true),
    ("select.none", BK_K_D, Mods::NONE, true),
    ("select.invert", BK_K_I, Mods::SHIFT, true),
    ("edit.undo", BK_K_Z, Mods::NONE, true),
    ("edit.redo", BK_K_Z, Mods::SHIFT, true),
    ("tool.cancel", 0, Mods::NONE, false),
    ("tool.finish", 0, Mods::NONE, false),
];

impl Tools {
    /// A controller with the move tool, default options, no current layer, on the native [`Platform`].
    pub fn new() -> Tools {
        Tools {
            tool: Tool::Move,
            temp: None,
            settings: ToolSettings::default(),
            platform: Platform::native(),
            layer: None,
            mods: Mods::NONE,
            space: false,
            gesture: None,
            hover: None,
            last_down: None,
            events: VecDeque::new(),
            cursor: ToolCursor::Move,
            status: Status::default(),
            sel_bounds: None,
            shown: Vec::new(),
            colors: [[0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]],
            mask: false,
            stroke_end: None,
            last_points: Vec::new(),
            digit: None,
            fill_group: Tool::Fill,
            text_for: None,
            sampling: false,
            pressure: 1.0,
        }
    }

    // ------------------------------------------------------------------ settings

    /// The platform whose primary modifier (Cmd on a Mac, Ctrl elsewhere) the controller follows.
    pub fn platform(&self) -> Platform {
        self.platform
    }

    /// Sets the platform (tests and demos set it; the native one by default).
    pub fn set_platform(&mut self, p: Platform) {
        self.platform = p;
    }

    /// The tool chosen (a temporary tool held by a key is [`Tools::active_tool`]).
    pub fn tool(&self) -> Tool {
        self.tool
    }

    /// The tool in use: a temporary one while its key is held, else the one chosen.
    pub fn active_tool(&self) -> Tool {
        self.temp.map_or(self.tool, |t| t.0)
    }

    /// Chooses a tool; a gesture under way is finished first (with the history the gesture uses: see
    /// [`Tools::set_tool_with`]; this call only works between gestures, else it does nothing).
    pub fn set_tool(&mut self, tool: Tool) {
        if self.gesture.is_none() && self.tool != tool {
            self.tool = tool;
            if matches!(tool, Tool::Fill | Tool::Gradient) {
                self.fill_group = tool;
            }
            self.temp = None;
            self.events.push_back(ToolEvent::ToolChanged { tool, temporary: false });
        }
    }

    /// Chooses a tool, finishing a gesture under way first.
    pub fn set_tool_with(&mut self, hist: &mut History, view: &mut View, tool: Tool) {
        self.finish(hist, view);
        self.set_tool(tool);
        self.refresh(hist, view);
    }

    /// The options.
    pub fn options(&self) -> &ToolOptions {
        &self.settings.options
    }

    /// Sets the options (checked; nothing changes on an error).
    pub fn set_options(&mut self, o: ToolOptions) -> Result<(), ImagingError> {
        o.check()?;
        if o != self.settings.options {
            self.settings.options = o;
            self.events.push_back(ToolEvent::OptionsChanged);
        }
        Ok(())
    }

    /// The options and presets.
    pub fn settings(&self) -> &ToolSettings {
        &self.settings
    }

    /// Sets the options and presets (checked: options within their limits, preset names valid and unique, each
    /// for a tool with options).
    pub fn set_settings(&mut self, s: ToolSettings) -> Result<(), ImagingError> {
        // the text form checks everything; settings read back from it are the normalized ones
        let back = ToolSettings::from_text(&s.to_text())?;
        if back.presets.len() != s.presets.len() || back != s.normalized() {
            return Err(ImagingError::invalid(
                "tool settings: preset names must be unique, each for a tool with options",
            ));
        }
        self.settings = back;
        self.events.push_back(ToolEvent::OptionsChanged);
        Ok(())
    }

    /// Applies a preset: its tool's options are set from it, and that tool is chosen. False when there is no
    /// preset of that name.
    pub fn apply_preset(&mut self, name: &str) -> bool {
        let Some(p) = self.settings.presets.iter().find(|p| p.name == name).cloned() else { return false };
        let o = &mut self.settings.options;
        match p.tool {
            Tool::Move => o.moving = p.options.moving,
            Tool::Marquee => o.marquee = p.options.marquee,
            Tool::Lasso => o.lasso = p.options.lasso,
            Tool::Wand => o.wand = p.options.wand,
            Tool::Zoom => o.zoom = p.options.zoom,
            Tool::Crop => o.crop = p.options.crop,
            Tool::Brush => o.brush = p.options.brush,
            Tool::Eraser => o.eraser = p.options.eraser,
            Tool::Eyedropper => o.eyedropper = p.options.eyedropper,
            Tool::Fill => o.fill = p.options.fill,
            Tool::Gradient => o.gradient = p.options.gradient,
            Tool::Text => o.text = p.options.text,
            _ => return false,
        }
        self.events.push_back(ToolEvent::OptionsChanged);
        self.set_tool(p.tool);
        true
    }

    /// The current layer: what the move tool moves, the magic wand samples (unless merged).
    pub fn layer(&self) -> Option<LayerId> {
        self.layer
    }

    /// Sets the current layer (an app's layers panel does).
    pub fn set_layer(&mut self, id: Option<LayerId>) {
        self.layer = id;
    }

    /// The cursor the tool wants now.
    pub fn cursor(&self) -> ToolCursor {
        self.cursor
    }

    /// Whether a gesture is under way.
    pub fn busy(&self) -> bool {
        self.gesture.is_some()
    }

    /// The next event for the app, oldest first.
    pub fn poll(&mut self) -> Option<ToolEvent> {
        self.events.pop_front()
    }

    /// The document the view should show: a free transform's preview while one is under way (the layer
    /// transformed bilinearly; the commit uses the document's sampler), else the history's.
    pub fn shown<'a>(&'a self, hist: &'a History) -> &'a Document {
        match &self.gesture {
            Some(Gesture::Xform(xf)) => xf.preview.as_ref().unwrap_or(hist.document()),
            _ => hist.document(),
        }
    }

    /// The foreground colour, straight RGBA from 0 to 1 (default opaque black): what the brush, the paint bucket,
    /// new text and gradients use.
    pub fn foreground(&self) -> [f32; 4] {
        self.colors[0]
    }

    /// The background colour (default opaque white): where gradients end.
    pub fn background(&self) -> [f32; 4] {
        self.colors[1]
    }

    /// Sets the foreground colour (values clamped to 0 to 1; not finite ones refused).
    pub fn set_foreground(&mut self, c: [f32; 4]) -> Result<(), ImagingError> {
        self.set_color(0, c)
    }

    /// Sets the background colour.
    pub fn set_background(&mut self, c: [f32; 4]) -> Result<(), ImagingError> {
        self.set_color(1, c)
    }

    fn set_color(&mut self, k: usize, c: [f32; 4]) -> Result<(), ImagingError> {
        if !c.iter().all(|v| v.is_finite()) {
            return Err(ImagingError::invalid("a colour's values must be finite"));
        }
        let c = c.map(|v| v.clamp(0.0, 1.0));
        if self.colors[k] != c {
            self.colors[k] = c;
            self.events.push_back(ToolEvent::ColorsChanged);
        }
        Ok(())
    }

    /// Whether the painting tools (brush, eraser, paint bucket, gradient) work on the current layer's mask.
    pub fn mask(&self) -> bool {
        self.mask
    }

    /// Makes the painting tools work on the current layer's mask (`true`, as when an app's layers panel picks the
    /// mask) or its pixels.
    pub fn set_mask(&mut self, on: bool) {
        self.mask = on;
    }

    /// The points of the last stroke the brush or eraser painted, in canvas coordinates with their pressure (as the
    /// history and a script hold them).
    pub fn last_stroke(&self) -> &[super::StrokePoint] {
        &self.last_points
    }

    // ------------------------------------------------------------------ commands

    /// The commands the controller runs, with their default shortcuts (none for `view.flip`, `tool.fill`,
    /// `tool.gradient`, `edit.paint_mask`, `tool.cancel` and `tool.finish`): `tool.move` V, `tool.marquee` M,
    /// `tool.marquee_shape` Shift+M (rectangle or ellipse), `tool.lasso` L, `tool.lasso_mode` Shift+L (freehand or
    /// polygonal), `tool.wand` W, `tool.pan` H, `tool.zoom` Z, `tool.rotate_view` R, `tool.crop` C, `tool.brush` B,
    /// `tool.eraser` E, `tool.eyedropper` I, `tool.fill_group` G (the paint bucket or the gradient, whichever was
    /// chosen last), `tool.fill_cycle` Shift+G (the other of the two), `tool.fill`, `tool.gradient`, `tool.text` T,
    /// `brush.smaller` [, `brush.larger` ] (the brush's or the eraser's size: steps of 1, 2, 5, 10 and 20 pixels as
    /// it grows), `brush.softer` Shift+[, `brush.harder` Shift+] (hardness by a quarter), `color.swap` X,
    /// `color.reset` D (black and white), `edit.paint_mask` (painting on the mask or the pixels),
    /// `edit.free_transform` primary+T, `view.zoom_in` primary+=, `view.zoom_out` primary+-, `view.fit` primary+0,
    /// `view.actual_size` primary+1, `view.reset_rotation` Shift+R (also leaves the mirror), `view.flip`,
    /// `select.all` primary+A, `select.none` primary+D, `select.invert` Shift+primary+I, `edit.undo` primary+Z,
    /// `edit.redo` Shift+primary+Z, `tool.cancel`, `tool.finish`. The number keys are not commands: they come as
    /// [`Input::Key`] events (they need the time).
    pub fn commands() -> Vec<(&'static str, Option<Chord>)> {
        COMMANDS
            .iter()
            .map(|&(n, k, m, p)| {
                let chord = (k != 0).then(|| if p { Chord::primary(k, m) } else { Chord::new(k, m) });
                (n, chord)
            })
            .collect()
    }

    /// Adds the commands to `ui` (named as [`Tools::commands`] lists; ones it already has are kept) and binds the
    /// default shortcuts of those that have none in `scope` (the canvas's viewport, say). The app gives each
    /// [`UiEventKind::Command`](crate::ui::UiEventKind::Command) of these to [`Tools::run_command`] by
    /// [`Ui::command_name`].
    pub fn install(ui: &mut Ui, scope: Scope) -> Result<(), UiError> {
        for (name, chord) in Tools::commands() {
            let id = match ui.command(name) {
                Some(id) => id,
                None => ui.add_command(Some(name))?,
            };
            if let Some(c) = chord {
                if ui.shortcuts(id)?.iter().all(|&(_, s)| s != scope) {
                    ui.bind_shortcut(id, c, scope)?;
                }
            }
        }
        Ok(())
    }

    /// Runs a command by name ([`Tools::commands`]); false for a name it does not know. Tool commands finish a
    /// gesture under way; `edit.undo` while a gesture is under way cancels it instead of undoing.
    pub fn run_command(&mut self, hist: &mut History, view: &mut View, name: &str) -> Result<bool, ImagingError> {
        let tool = |t: Tool| Some(t);
        let pick = match name {
            "tool.move" => tool(Tool::Move),
            "tool.marquee" => tool(Tool::Marquee),
            "tool.lasso" => tool(Tool::Lasso),
            "tool.wand" => tool(Tool::Wand),
            "tool.pan" => tool(Tool::Pan),
            "tool.zoom" => tool(Tool::Zoom),
            "tool.rotate_view" => tool(Tool::RotateView),
            "tool.crop" => tool(Tool::Crop),
            "tool.brush" => tool(Tool::Brush),
            "tool.eraser" => tool(Tool::Eraser),
            "tool.eyedropper" => tool(Tool::Eyedropper),
            "tool.fill" => tool(Tool::Fill),
            "tool.gradient" => tool(Tool::Gradient),
            "tool.fill_group" => tool(self.fill_group),
            "tool.fill_cycle" => tool(if self.tool == Tool::Fill { Tool::Gradient } else { Tool::Fill }),
            "tool.text" => tool(Tool::Text),
            _ => None,
        };
        if let Some(t) = pick {
            self.set_tool_with(hist, view, t);
            return Ok(true);
        }
        match name {
            "tool.marquee_shape" => {
                self.finish(hist, view);
                let m = &mut self.settings.options.marquee;
                m.shape = if m.shape == MarqueeShape::Rect { MarqueeShape::Ellipse } else { MarqueeShape::Rect };
                self.events.push_back(ToolEvent::OptionsChanged);
                self.set_tool(Tool::Marquee);
            }
            "tool.lasso_mode" => {
                self.finish(hist, view);
                let l = &mut self.settings.options.lasso;
                l.polygon = !l.polygon;
                self.events.push_back(ToolEvent::OptionsChanged);
                self.set_tool(Tool::Lasso);
            }
            "view.zoom_in" | "view.zoom_out" => {
                let anchor = self.hover;
                view.zoom_step(if name == "view.zoom_in" { 1 } else { -1 }, anchor)?;
                self.events.push_back(ToolEvent::ViewChanged);
            }
            "view.fit" => {
                view.fit(hist.document());
                self.events.push_back(ToolEvent::ViewChanged);
            }
            "view.actual_size" => {
                view.actual_size(self.hover)?;
                self.events.push_back(ToolEvent::ViewChanged);
            }
            "view.reset_rotation" => {
                view.set_rotation(0.0)?;
                view.set_flip(false);
                self.events.push_back(ToolEvent::ViewChanged);
            }
            "view.flip" => {
                view.set_flip(!view.flipped());
                self.events.push_back(ToolEvent::ViewChanged);
            }
            "select.all" | "select.none" | "select.invert" => {
                self.finish(hist, view);
                let op = match name {
                    "select.all" => super::SelectOp::All,
                    "select.none" => super::SelectOp::None,
                    _ => super::SelectOp::Invert,
                };
                let name = op.name();
                self.change(hist, name, |h| h.select(op, Combine::Replace));
            }
            "edit.undo" => {
                if self.gesture.is_some() {
                    self.cancel(hist, view);
                } else if hist.can_undo() {
                    hist.undo()?;
                }
            }
            "edit.redo" => {
                if self.gesture.is_none() && hist.can_redo() {
                    hist.redo()?;
                }
            }
            "edit.free_transform" => {
                self.finish(hist, view);
                self.transform_start(hist);
            }
            "brush.smaller" | "brush.larger" | "brush.softer" | "brush.harder" => {
                let eraser = self.active_tool() == Tool::Eraser;
                let o = if eraser { &mut self.settings.options.eraser } else { &mut self.settings.options.brush };
                match name {
                    "brush.smaller" => o.size = brush::size_step(o.size, false),
                    "brush.larger" => o.size = brush::size_step(o.size, true),
                    "brush.softer" => o.hardness = (o.hardness - 0.25).max(0.0),
                    _ => o.hardness = (o.hardness + 0.25).min(1.0),
                }
                self.events.push_back(ToolEvent::OptionsChanged);
            }
            "color.swap" => {
                self.colors.swap(0, 1);
                self.events.push_back(ToolEvent::ColorsChanged);
                self.regrad(hist);
            }
            "color.reset" => {
                let c = [[0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]];
                if self.colors != c {
                    self.colors = c;
                    self.events.push_back(ToolEvent::ColorsChanged);
                    self.regrad(hist);
                }
            }
            "edit.paint_mask" => {
                self.finish(hist, view);
                self.mask = !self.mask;
                self.events.push_back(ToolEvent::OptionsChanged);
            }
            "tool.cancel" => self.cancel(hist, view),
            "tool.finish" => self.finish(hist, view),
            _ => return Ok(false),
        }
        self.refresh(hist, view);
        Ok(true)
    }

    // ------------------------------------------------------------------ events

    /// Handles one event: what it does to the history and the view, the overlay set on the view, and events queued
    /// for [`Tools::poll`]. Fails, changing nothing, for values that are not finite or out of range (positions past
    /// 1e9, pressures outside 0 to 1, more than 65536 samples); what a tool cannot do is not an error but a
    /// [`ToolEvent::Refused`].
    pub fn event(&mut self, hist: &mut History, view: &mut View, input: &Input) -> Result<(), ImagingError> {
        input.check()?;
        if let Some(m) = input.mods() {
            self.mods_changed(hist, view, m);
        }
        // a pen's eraser end chooses the eraser while it is used
        match input {
            Input::Down { device, .. } | Input::Move { device, .. } => self.device(*device),
            Input::Leave => self.device(Device::Mouse),
            _ => {}
        }
        match input {
            Input::Down { pointer, device, button, at, .. } => {
                self.pressure = self.pressure_of(*device, at.pressure);
                self.down(hist, view, *pointer, *button, at)
            }
            Input::Move { pointer, device, buttons, samples, .. } => {
                self.moved(hist, view, *pointer, *device, *buttons, samples);
            }
            Input::Up { pointer, button, at, .. } => {
                self.hover = Some((at.x, at.y));
                if self.holds(*pointer, *button) {
                    self.drag_to(hist, view, (at.x, at.y));
                    self.drag_end(hist, view);
                }
            }
            Input::Wheel { dx, dy, lines, x, y, .. } => self.wheel(view, *dx, *dy, *lines, (*x, *y))?,
            Input::Key { key, down, repeat, time, .. } => self.key(hist, view, *key, *down, *repeat, *time)?,
            Input::Mods(_) => {}
            Input::Leave => {
                self.hover = None;
            }
            Input::FocusLost | Input::Deactivated | Input::ModalOpened => {
                self.interrupt(hist, view);
                self.space = false;
                self.mods = Mods::NONE;
                self.end_temp(true);
            }
        }
        self.refresh(hist, view);
        Ok(())
    }

    /// Ends the gesture under way as if it finished where it was (a drag released, a polygon closed).
    pub fn finish(&mut self, hist: &mut History, view: &mut View) {
        if self.gesture.is_some() {
            self.release(hist, view);
            self.refresh(hist, view);
        }
    }

    /// Cancels the gesture under way: its step cancelled, the view or guide put back, nothing selected.
    pub fn cancel(&mut self, hist: &mut History, view: &mut View) {
        if self.sampling {
            self.sampling = false;
            self.refresh(hist, view);
        }
        let Some(g) = self.gesture.take() else { return };
        match g {
            Gesture::Pan { start, .. } | Gesture::Zoom { start, .. } | Gesture::Rotate { start, .. } => {
                start.restore(view);
                self.events.push_back(ToolEvent::ViewChanged);
            }
            Gesture::Moving { open, .. } => {
                if open {
                    let _ = hist.cancel();
                }
            }
            Gesture::Xform(_) | Gesture::Crop(_) | Gesture::Pick { .. } => {}
            Gesture::Stroke(_) => {
                let _ = hist.stroke_cancel();
            }
            Gesture::Gradient(g) => {
                if g.open {
                    let _ = hist.cancel();
                }
            }
            Gesture::Guide { open: true, .. } => {
                let _ = hist.cancel();
                view.take_guides(hist.document());
                self.events.push_back(ToolEvent::GuidesChanged);
            }
            _ => {}
        }
        if self.temp.is_some_and(|t| t.2) {
            self.end_temp(true);
        }
        self.refresh(hist, view);
    }

    /// Ends the drag under way: a session's drag (the session stays open), else the gesture.
    fn drag_end(&mut self, hist: &mut History, view: &mut View) {
        match self.gesture.as_mut() {
            Some(Gesture::Xform(xf)) => xf.drag = None,
            Some(Gesture::Crop(_)) => self.crop_up(hist),
            Some(Gesture::Gradient(_)) => self.grad_up(),
            _ => self.release(hist, view),
        }
        if self.gesture.is_none() && self.temp.is_some_and(|t| t.2) {
            self.end_temp(true);
        }
    }

    /// Interrupted (focus lost, deactivated, a modal dialog, a second pointer): a stroke is kept as painted so
    /// far; a session's drag goes back to where it started (the session stays open); any other gesture is
    /// cancelled.
    fn interrupt(&mut self, hist: &mut History, view: &mut View) {
        match self.gesture.as_mut() {
            Some(Gesture::Stroke(_)) => self.release(hist, view),
            Some(Gesture::Gradient(_)) => {
                self.grad_undrag(hist);
                if self.temp.is_some_and(|t| t.2) {
                    self.end_temp(true);
                }
            }
            Some(Gesture::Xform(_)) | Some(Gesture::Crop(_)) => {
                self.session_undrag(hist);
                if self.temp.is_some_and(|t| t.2) {
                    self.end_temp(true);
                }
            }
            _ => self.cancel(hist, view),
        }
    }

    /// The pointer and button the gesture under way is held by.
    fn holds(&self, pointer: u32, button: Button) -> bool {
        match &self.gesture {
            Some(Gesture::Pan { pointer: p, button: b, .. }) => *p == pointer && *b == button,
            Some(g) => g.pointer() == Some(pointer) && button == Button::Primary,
            None => false,
        }
    }

    fn down(&mut self, hist: &mut History, view: &mut View, pointer: u32, button: Button, at: &Sample) {
        let p = (at.x, at.y);
        if let Some(g) = &self.gesture {
            match g.pointer() {
                // a press of another pointer interrupts
                Some(q) if q != pointer => {
                    self.interrupt(hist, view);
                    return;
                }
                // a second press of the same pointer: the release was missed
                Some(_) => {
                    self.drag_end(hist, view);
                }
                None => {}
            }
        }
        self.hover = Some(p);
        // count clicks
        let g = &self.settings.options.general;
        let clicks = match self.last_down {
            Some((t, q, b, n))
                if b == button
                    && at.time - t <= g.double_click_time
                    && at.time >= t
                    && (p.0 - q.0).hypot(p.1 - q.1) <= g.double_click_distance =>
            {
                n + 1
            }
            _ => 1,
        };
        self.last_down = Some((at.time, p, button, clicks));
        if button == Button::Middle {
            if self.gesture.is_none() {
                self.gesture = Some(Gesture::Pan { pointer, button, last: p, start: ViewAt::of(view) });
            }
            return;
        }
        if button != Button::Primary {
            return;
        }
        if self.sampling {
            return self.sample_press(hist, view, p);
        }
        match &self.gesture {
            Some(Gesture::Xform(_)) => return self.xf_down(hist, view, pointer, p, clicks),
            Some(Gesture::Crop(_)) => return self.crop_down(hist, view, pointer, p, clicks),
            Some(Gesture::Gradient(_)) => return self.grad_down(hist, view, pointer, p),
            _ => {}
        }
        match self.active_tool() {
            Tool::Pan => {
                self.gesture = Some(Gesture::Pan { pointer, button, last: p, start: ViewAt::of(view) });
            }
            Tool::Zoom => self.zoom_down(view, pointer, p),
            Tool::RotateView => self.rotate_down(hist, view, pointer, p, clicks),
            Tool::Move => self.move_down(hist, view, pointer, p),
            Tool::Marquee | Tool::Lasso | Tool::Wand => self.select_down(hist, view, pointer, p, clicks),
            Tool::Crop => self.crop_down(hist, view, pointer, p, clicks),
            Tool::Brush | Tool::Eraser => self.stroke_down(hist, view, pointer, p),
            Tool::Eyedropper => self.pick_down(hist, view, pointer, p),
            Tool::Fill => self.fill_click(hist, view, p),
            Tool::Gradient => self.grad_down(hist, view, pointer, p),
            Tool::Text => self.text_down(hist, view, pointer, p),
        }
    }

    fn moved(
        &mut self,
        hist: &mut History,
        view: &mut View,
        pointer: u32,
        device: Device,
        buttons: u8,
        samples: &[Sample],
    ) {
        let last = samples[samples.len() - 1];
        if self.gesture.as_ref().and_then(Gesture::pointer).is_some_and(|q| q != pointer) {
            return;
        }
        self.hover = Some((last.x, last.y));
        let Some(g) = &self.gesture else { return };
        let bit = match g {
            Gesture::Pan { button, .. } => button.bit(),
            _ => Button::Primary.bit(),
        };
        if g.pointer().is_some() && buttons & bit == 0 {
            // the release was missed: end where the pointer was last held
            self.drag_end(hist, view);
            return;
        }
        if matches!(g, Gesture::Stroke(_)) {
            // a stroke takes every sample at once, painted in one call
            let pts: Vec<((f64, f64), f32)> =
                samples.iter().map(|s| ((s.x, s.y), self.pressure_of(device, s.pressure))).collect();
            if let Some(&(_, p)) = pts.last() {
                self.pressure = p;
            }
            self.stroke_to(hist, view, &pts);
            return;
        }
        for s in samples {
            self.pressure = self.pressure_of(device, s.pressure);
            self.drag_to(hist, view, (s.x, s.y));
        }
    }

    /// Follows the pointer to `p` (logical) in the gesture under way.
    fn drag_to(&mut self, hist: &mut History, view: &mut View, p: (f64, f64)) {
        let Some(g) = self.gesture.as_mut() else {
            return;
        };
        match g {
            Gesture::Pan { last, .. } => {
                let (dx, dy) = (p.0 - last.0, p.1 - last.1);
                *last = p;
                if (dx != 0.0 || dy != 0.0) && view.pan_by(dx, dy).is_ok() {
                    self.events.push_back(ToolEvent::ViewChanged);
                }
            }
            Gesture::Zoom { .. } => self.zoom_drag(view, p),
            Gesture::Rotate { .. } => self.rotate_drag(view, p),
            Gesture::Marquee { .. } | Gesture::Lasso { .. } | Gesture::Polygon { .. } => {
                self.select_drag(hist, view, p)
            }
            Gesture::Moving { .. } => self.move_drag(hist, view, p),
            Gesture::Guide { .. } => self.guide_drag(hist, view, p),
            Gesture::Xform(_) => self.xf_drag(hist, view, p),
            Gesture::Crop(_) => self.crop_drag(hist, view, p),
            Gesture::Stroke(_) => {
                let pr = self.pressure;
                self.stroke_to(hist, view, &[(p, pr)]);
            }
            Gesture::Pick { .. } => self.pick_at(hist, view, p),
            Gesture::Gradient(_) => self.grad_drag(hist, view, p),
            Gesture::TextBox { .. } => self.text_box_drag(hist, view, p),
        }
    }

    /// Ends the gesture under way where it is.
    fn release(&mut self, hist: &mut History, view: &mut View) {
        let Some(g) = self.gesture.take() else { return };
        match g {
            Gesture::Pan { .. } | Gesture::Rotate { .. } => {}
            Gesture::Zoom { .. } => self.zoom_up(hist, view, g),
            Gesture::Marquee { .. } | Gesture::Lasso { .. } | Gesture::Polygon { .. } => self.select_up(hist, view, g),
            Gesture::Moving { .. } => self.move_up(hist, g),
            Gesture::Guide { .. } => self.guide_up(hist, view, g),
            Gesture::Xform(xf) => self.xf_commit(hist, *xf),
            Gesture::Crop(cr) => self.crop_commit(hist, *cr),
            Gesture::Stroke(live) => self.stroke_up(hist, view, *live),
            Gesture::Pick { .. } => {}
            Gesture::Gradient(g) => self.grad_commit(hist, *g),
            Gesture::TextBox { a, b, dragged, .. } => self.text_box_up(hist, a, b, dragged),
        }
        if self.temp.is_some_and(|t| t.2) {
            self.end_temp(true);
        }
    }

    // ------------------------------------------------------------------ keys and modifiers

    /// The primary modifier on this platform.
    fn primary(&self) -> Mods {
        if self.platform == Platform::Mac {
            Mods::SUPER
        } else {
            Mods::CTRL
        }
    }

    fn mods_changed(&mut self, hist: &mut History, view: &mut View, m: Mods) {
        if m == self.mods {
            return;
        }
        self.mods = m;
        let prim = m.contains(self.primary());
        let alt = m.contains(Mods::ALT);
        match self.temp {
            Some((_, Hold::Primary, _)) if !prim => self.end_temp(self.gesture.is_none()),
            Some((_, Hold::Alt, _)) if !alt => self.end_temp(self.gesture.is_none()),
            None if prim && self.gesture.is_none() && self.tool.selects() => self.begin_temp(Tool::Move, Hold::Primary),
            None if alt && !prim && self.gesture.is_none() && self.tool.paints() => {
                self.begin_temp(Tool::Eyedropper, Hold::Alt)
            }
            _ => {}
        }
        // a drag follows the new modifiers at once
        if let Some(p) = self.hover.filter(|_| self.gesture.is_some()) {
            self.drag_to(hist, view, p);
        }
    }

    fn begin_temp(&mut self, t: Tool, hold: Hold) {
        if self.active_tool() != t {
            self.temp = Some((t, hold, false));
            self.events.push_back(ToolEvent::ToolChanged { tool: t, temporary: true });
        }
    }

    /// Ends the temporary tool now (`now`), or once the gesture under way ends.
    fn end_temp(&mut self, now: bool) {
        let Some(t) = self.temp.as_mut() else { return };
        if now {
            self.temp = None;
            self.events.push_back(ToolEvent::ToolChanged { tool: self.tool, temporary: false });
        } else {
            t.2 = true;
        }
    }

    fn key(
        &mut self,
        hist: &mut History,
        view: &mut View,
        key: i32,
        down: bool,
        repeat: bool,
        time: f64,
    ) -> Result<(), ImagingError> {
        match key {
            BK_K_0..=BK_K_9 if down && !repeat && self.mods.is_empty() => {
                self.digit_key(hist, (key - BK_K_0) as u32, time);
            }
            BK_K_SPACE => {
                if down && !repeat && !self.space {
                    self.space = true;
                    // during a marquee's drag Space moves it (see select_drag); else a temporary tool
                    if self.gesture.is_none() {
                        let t = if self.mods.contains(self.primary()) { Tool::Zoom } else { Tool::Pan };
                        self.begin_temp(t, Hold::Space);
                    }
                } else if !down {
                    self.space = false;
                    if matches!(self.temp, Some((_, Hold::Space, _))) {
                        self.end_temp(self.gesture.is_none());
                    }
                }
            }
            BK_K_ESCAPE if down => self.cancel(hist, view),
            BK_K_RETURN | BK_K_KP_ENTER if down => {
                let session = |g: &Gesture| match g {
                    Gesture::Polygon { .. } => true,
                    Gesture::Xform(x) => x.drag.is_none(),
                    Gesture::Crop(c) => c.drag.is_none(),
                    Gesture::Gradient(g) => g.drag.is_none(),
                    _ => false,
                };
                if self.gesture.as_ref().is_some_and(session) {
                    self.finish(hist, view);
                }
            }
            BK_K_BACKSPACE | BK_K_DELETE if down => {
                if let Some(Gesture::Polygon { points, .. }) = &mut self.gesture {
                    points.pop();
                    if points.is_empty() {
                        self.gesture = None;
                    }
                }
            }
            BK_K_LEFT | BK_K_RIGHT | BK_K_UP | BK_K_DOWN
                if down && matches!(self.gesture, None | Some(Gesture::Xform(_)) | Some(Gesture::Crop(_))) =>
            {
                let g = &self.settings.options.general;
                let n = if self.mods.contains(Mods::SHIFT) { g.big_nudge } else { g.nudge } as i32;
                let (dx, dy) = match key {
                    BK_K_LEFT => (-n, 0),
                    BK_K_RIGHT => (n, 0),
                    BK_K_UP => (0, -n),
                    _ => (0, n),
                };
                if self.gesture.is_some() {
                    self.session_nudge(hist, dx, dy);
                } else {
                    self.nudge(hist, dx, dy);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// A number key: the active painting tool's opacity (1 is 10%, ..., 0 is 100%; two within the digit time an
    /// exact percent, `00` none).
    fn digit_key(&mut self, hist: &mut History, n: u32, time: f64) {
        let tool = self.active_tool();
        if !tool.paints() {
            self.digit = None;
            return;
        }
        let quick = self.settings.options.general.digit_time;
        let value = match self.digit.take() {
            Some((d, t, t0)) if t0 == tool && time >= t && time - t <= quick => (10 * d + n) as f32 / 100.0,
            _ => {
                self.digit = Some((n, time, tool));
                if n == 0 {
                    1.0
                } else {
                    n as f32 / 10.0
                }
            }
        };
        let o = &mut self.settings.options;
        let slot = match tool {
            Tool::Brush => &mut o.brush.opacity,
            Tool::Eraser => &mut o.eraser.opacity,
            Tool::Fill => &mut o.fill.opacity,
            _ => &mut o.gradient.opacity,
        };
        if *slot != value {
            *slot = value;
            self.events.push_back(ToolEvent::OptionsChanged);
            self.regrad(hist);
        }
    }

    /// Events from `device`: a pen's eraser end makes the eraser the tool while it is used.
    fn device(&mut self, device: Device) {
        let pen_eraser = matches!(self.temp, Some((_, Hold::PenEraser, _)));
        if device == Device::Eraser {
            if !pen_eraser && self.gesture.is_none() && self.temp.is_none_or(|t| t.1 == Hold::Alt) {
                self.temp = None;
                self.begin_temp(Tool::Eraser, Hold::PenEraser);
            }
        } else if pen_eraser {
            self.end_temp(self.gesture.is_none());
        }
    }

    /// The pressure a tool uses for a sample's: through the pen's curve for pens, full for the rest.
    fn pressure_of(&self, device: Device, p: f32) -> f32 {
        match device {
            Device::Pen | Device::Eraser => self.settings.options.pen.pressure.apply(p),
            _ => 1.0,
        }
    }

    /// The layer the painting tools paint (its pixels, or its mask with [`Tools::set_mask`]), or why not.
    fn paint_target(&self, doc: &Document) -> Result<LayerId, String> {
        let Some(l) = self.layer.and_then(|id| doc.layer(id)) else { return Err("no layer to paint on".into()) };
        if l.locked {
            return Err("the layer is locked".into());
        }
        if self.mask {
            if l.mask.is_none() {
                return Err("the layer has no mask".into());
            }
        } else if !matches!(l.content, super::Content::Pixels { .. }) {
            return Err("the layer holds no pixels to paint (rasterize text first)".into());
        }
        Ok(l.id())
    }

    /// Runs one change as one step named `name` (however many commands it makes): a [`ToolEvent::StepMade`] when it
    /// changed the document or the selection, a [`ToolEvent::Refused`] (and nothing changed) when it failed.
    fn change(&mut self, hist: &mut History, name: &str, f: impl FnOnce(&mut History) -> Result<(), ImagingError>) {
        let before = state_of(hist.document());
        hist.begin(name);
        match f(hist) {
            Ok(()) => {
                let _ = hist.end();
                if state_of(hist.document()) != before {
                    self.events.push_back(ToolEvent::StepMade(name.to_string()));
                }
            }
            Err(e) => {
                let _ = hist.cancel();
                self.events.push_back(ToolEvent::Refused(e.to_string()));
            }
        }
    }

    // ------------------------------------------------------------------ what is shown

    /// The modifiers' combine at a press.
    fn combine(&self) -> Combine {
        let (s, a) = (self.mods.contains(Mods::SHIFT), self.mods.contains(Mods::ALT));
        match (s, a) {
            (true, true) => Combine::Intersect,
            (true, false) => Combine::Add,
            (false, true) => Combine::Subtract,
            _ => Combine::Replace,
        }
    }

    /// Sets the overlay, the cursor and the status from the state now.
    fn refresh(&mut self, hist: &mut History, view: &mut View) {
        let o = self.overlay(view);
        if o != self.shown {
            if view.set_overlay(o.clone()).is_ok() {
                self.shown = o;
            }
        } else if view.overlay() != self.shown.as_slice() {
            let _ = view.set_overlay(o);
        }
        let c = self.want_cursor(hist, view);
        if c != self.cursor {
            self.cursor = c;
            self.events.push_back(ToolEvent::CursorChanged(c));
        }
        let s = self.status_now(hist, view);
        if s != self.status {
            self.status = s.clone();
            self.events.push_back(ToolEvent::Status(s));
        }
    }

    fn overlay(&self, view: &View) -> Vec<Overlay> {
        if let Some(v) = self.session_overlay(view) {
            return v;
        }
        if let Some(v) = self.grad_overlay(view) {
            return v;
        }
        match &self.gesture {
            None | Some(Gesture::Stroke(_)) => self.brush_overlay(view),
            Some(g) => self.gesture_overlay(view, g),
        }
    }

    fn want_cursor(&self, hist: &History, view: &View) -> ToolCursor {
        if self.sampling {
            return ToolCursor::Eyedropper;
        }
        if let Some(c) = self.session_cursor(view) {
            return c;
        }
        match &self.gesture {
            Some(Gesture::Pan { .. }) => return ToolCursor::Grabbing,
            Some(Gesture::Moving { .. }) => return ToolCursor::Move,
            Some(Gesture::Guide { vertical: true, .. }) => return ToolCursor::ResizeEw,
            Some(Gesture::Guide { .. }) => return ToolCursor::ResizeNs,
            Some(Gesture::Stroke(_)) => return ToolCursor::Brush,
            Some(Gesture::Pick { .. }) => return ToolCursor::Eyedropper,
            Some(Gesture::Gradient(_)) => return self.grad_cursor(view),
            _ => {}
        }
        let alt = self.mods.contains(Mods::ALT);
        match self.active_tool() {
            Tool::Pan => ToolCursor::Grab,
            Tool::Zoom => {
                if alt {
                    ToolCursor::ZoomOut
                } else {
                    ToolCursor::ZoomIn
                }
            }
            Tool::RotateView => ToolCursor::Rotate,
            Tool::Crop => ToolCursor::Crosshair,
            Tool::Brush | Tool::Eraser | Tool::Fill | Tool::Gradient => {
                if self.paint_target(hist.document()).is_err() {
                    ToolCursor::NotAllowed
                } else if self.active_tool() == Tool::Fill {
                    ToolCursor::Fill
                } else if self.active_tool() == Tool::Gradient {
                    ToolCursor::Crosshair
                } else {
                    ToolCursor::Brush
                }
            }
            Tool::Eyedropper => ToolCursor::Eyedropper,
            Tool::Text => ToolCursor::Text,
            Tool::Move => {
                let doc = hist.document();
                if let Some(g) = self.hover.and_then(|p| self.guide_at(doc, view, p)) {
                    return match doc.guides()[g] {
                        super::Guide::Vertical(_) => ToolCursor::ResizeEw,
                        super::Guide::Horizontal(_) => ToolCursor::ResizeNs,
                    };
                }
                let locked = self.layer.and_then(|id| hist.document().layer(id)).is_some_and(|l| l.locked);
                if locked && !self.settings.options.moving.auto_select {
                    ToolCursor::NotAllowed
                } else {
                    ToolCursor::Move
                }
            }
            Tool::Marquee | Tool::Lasso | Tool::Wand => match self.combine() {
                Combine::Add => ToolCursor::CrosshairAdd,
                Combine::Subtract => ToolCursor::CrosshairSubtract,
                Combine::Intersect => ToolCursor::CrosshairIntersect,
                _ => {
                    let inside = self.gesture.is_none()
                        && self.tool_for_outline()
                        && self.hover.is_some_and(|p| selected_at(hist.document(), view.to_canvas(p.0, p.1)));
                    if inside {
                        ToolCursor::Move
                    } else {
                        ToolCursor::Crosshair
                    }
                }
            },
        }
    }

    fn status_now(&mut self, hist: &History, view: &View) -> Status {
        let doc = hist.document();
        let mut s = Status::default();
        if let Some((x, y)) = self.hover {
            let c = view.to_canvas(x, y);
            let px = (c.0.floor().clamp(-1e18, 1e18) as i64, c.1.floor().clamp(-1e18, 1e18) as i64);
            s.position = Some(c);
            s.pixel = Some(px);
            if px.0 >= 0 && px.1 >= 0 && px.0 < doc.width() as i64 && px.1 < doc.height() as i64 {
                s.color = color_at(doc, px.0 as i32, px.1 as i32);
            }
        }
        s.selection = match self.marquee_box(view) {
            Some(b) => Some(b),
            None => {
                let stamp = doc.selection_stamp();
                match self.sel_bounds {
                    Some((st, b)) if st == stamp => b,
                    _ => {
                        let b = doc.selection_bounds().map(|r| (r.x as i64, r.y as i64, r.w as u32, r.h as u32));
                        self.sel_bounds = Some((stamp, b));
                        b
                    }
                }
            }
        };
        s
    }
}

impl Gesture {
    /// The pointer holding the gesture (none for a polygon between clicks).
    fn pointer(&self) -> Option<u32> {
        match self {
            Gesture::Pan { pointer, .. }
            | Gesture::Zoom { pointer, .. }
            | Gesture::Rotate { pointer, .. }
            | Gesture::Marquee { pointer, .. }
            | Gesture::Lasso { pointer, .. }
            | Gesture::Moving { pointer, .. }
            | Gesture::Pick { pointer, .. }
            | Gesture::TextBox { pointer, .. }
            | Gesture::Guide { pointer, .. } => Some(*pointer),
            Gesture::Stroke(l) => Some(l.pointer),
            Gesture::Polygon { .. } => None,
            Gesture::Xform(x) => x.drag.as_ref().map(|d| d.pointer),
            Gesture::Crop(c) => c.drag.as_ref().map(|d| d.pointer),
            Gesture::Gradient(g) => g.drag.as_ref().map(|d| d.pointer),
        }
    }
}

/// What a step changes: the newest change stamp, the selection's stamp, the canvas size.
fn state_of(d: &Document) -> (u64, u64, u32, u32) {
    (d.stamp(), d.selection_stamp(), d.width(), d.height())
}

/// Whether the selection's value at canvas point `c` is at least half.
fn selected_at(d: &Document, c: (f64, f64)) -> bool {
    let Some(s) = d.selection() else { return false };
    let (x, y) = (c.0.floor(), c.1.floor());
    if x < 0.0 || y < 0.0 || x >= d.width() as f64 || y >= d.height() as f64 {
        return false;
    }
    s.get_pixel(x as u32, y as u32).is_some_and(|v| v[0] >= 0.5)
}

/// The merged image's codes at a canvas pixel.
fn color_at(d: &Document, x: i32, y: i32) -> Option<[u16; 4]> {
    let r = d.merged(crate::surface::Rect { x, y, w: 1, h: 1 }, &super::RenderOptions::default()).ok()?;
    let v = r.get_pixel(0, 0)?;
    let top = if d.depth() == crate::imaging::Depth::U16 { 65535.0 } else { 255.0 };
    Some(v.map(|c| (c.clamp(0.0, 1.0) * top).round() as u16))
}
