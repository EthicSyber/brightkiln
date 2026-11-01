//! Checkboxes, sliders, text inputs and viewports: their state, their calls and what the pointer does to them.

use super::{check, contains, intersect, Content, ImageId, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind};
use crate::surface::{Rect, Surface};

/// A slider's range, value and step.
#[derive(Clone, Copy, Debug)]
pub(super) struct SliderState {
    pub min: f32,
    pub max: f32,
    pub value: f32,
    pub step: Option<f32>,
}

impl SliderState {
    /// `v` limited to the range and, with a step, moved to the nearest `min + k * step` that is not above `max`.
    pub fn snap(&self, v: f32) -> f32 {
        let v = v.clamp(self.min, self.max);
        let Some(step) = self.step else { return v };
        let mut top = ((self.max - self.min) / step).floor();
        if self.min + top * step > self.max {
            top -= 1.0;
        }
        let k = ((v - self.min) / step).round().clamp(0.0, top.max(0.0));
        self.min + k * step
    }

    /// The keyboard and gamepad step: the slider's step, or a twentieth of its range.
    fn nudge(&self) -> f32 {
        self.step.unwrap_or((self.max - self.min) / 20.0)
    }
}

/// A text input's text, caret (a byte offset on a character boundary), horizontal scroll (physical pixels, kept by
/// drawing so the caret shows) and length limit (in characters).
#[derive(Clone, Debug, Default)]
pub(super) struct TextState {
    pub text: String,
    pub caret: usize,
    pub scroll: i32,
    pub max_chars: Option<usize>,
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

impl TextState {
    pub fn set(&mut self, s: &str) {
        self.text = clean(s);
        self.caret = self.text.len();
        self.limit();
    }

    /// Cut the text to `max_chars` characters (the caret stays on a character boundary).
    fn limit(&mut self) {
        if let Some((i, _)) = self.max_chars.and_then(|m| self.text.char_indices().nth(m)) {
            self.text.truncate(i);
        }
        self.caret = self.caret.min(self.text.len());
    }

    /// Insert typed text at the caret (control characters dropped, as much as the limit allows).
    fn insert(&mut self, s: &str) -> bool {
        let room = match self.max_chars {
            Some(m) => m.saturating_sub(self.text.chars().count()),
            None => usize::MAX,
        };
        let add: String = clean(s).chars().take(room).collect();
        self.text.insert_str(self.caret, &add);
        self.caret += add.len();
        !add.is_empty()
    }

    fn before(&self) -> Option<char> {
        self.text[..self.caret].chars().next_back()
    }

    fn after(&self) -> Option<char> {
        self.text[self.caret..].chars().next()
    }

    /// Apply an editing key: (the text changed, the caret moved), or `None` for a key that does not edit.
    fn key(&mut self, code: i32) -> Option<(bool, bool)> {
        use crate::keys::{BK_K_BACKSPACE, BK_K_DELETE, BK_K_END, BK_K_HOME, BK_K_LEFT, BK_K_RIGHT};
        let old = self.caret;
        let changed = match code {
            BK_K_BACKSPACE => match self.before() {
                Some(c) => {
                    self.caret -= c.len_utf8();
                    self.text.remove(self.caret);
                    true
                }
                None => false,
            },
            BK_K_DELETE => self.after().map(|_| self.text.remove(self.caret)).is_some(),
            BK_K_LEFT => {
                self.caret -= self.before().map_or(0, char::len_utf8);
                false
            }
            BK_K_RIGHT => {
                self.caret += self.after().map_or(0, char::len_utf8);
                false
            }
            BK_K_HOME => {
                self.caret = 0;
                false
            }
            BK_K_END => {
                self.caret = self.text.len();
                false
            }
            _ => return None,
        };
        Some((changed, changed || self.caret != old))
    }
}

/// A slider's thumb width and how far the thumb travels, in physical pixels, for its content box.
pub(super) fn slider_geometry(cb: Rect) -> (i32, i32) {
    let thumb = (cb.h / 2).max(1);
    (thumb, (cb.w - thumb).max(0))
}

impl Ui {
    /// Add a checkbox: a box, checked or not, followed by `text`. A click (or Enter, Space or the accept action when
    /// it has focus) toggles it and queues [`UiEventKind::Changed`].
    ///
    /// ```
    /// use brightkiln::ui::{Ui, UiEventKind};
    /// let mut ui = Ui::new(200, 100);
    /// let vsync = ui.add_checkbox(ui.root(), "V-sync", true).unwrap();
    /// ui.layout();
    /// let r = ui.rect(vsync).unwrap();
    /// ui.pointer_button(1, true, r.x + 2, r.y + 2);
    /// ui.pointer_button(1, false, r.x + 2, r.y + 2);
    /// assert_eq!(ui.checked(vsync), Some(false));
    /// assert_eq!(ui.poll().map(|e| e.kind), Some(UiEventKind::Changed));
    /// ```
    pub fn add_checkbox(&mut self, parent: WidgetId, text: &str, checked: bool) -> Result<WidgetId, UiError> {
        self.add(parent, Content::Checkbox(text.to_string(), checked))
    }

    /// Whether a checkbox is checked (`None` for other widgets).
    pub fn checked(&self, id: WidgetId) -> Option<bool> {
        match self.node(id).ok()?.content {
            Content::Checkbox(_, c) => Some(c),
            _ => None,
        }
    }

    /// Check or uncheck a checkbox (no event is queued).
    pub fn set_checked(&mut self, id: WidgetId, checked: bool) -> Result<(), UiError> {
        match &mut self.node_mut(id)?.content {
            Content::Checkbox(_, c) => *c = checked,
            _ => return Err(UiError::WrongKind),
        }
        self.draw_dirty = true;
        Ok(())
    }

    /// Add a horizontal slider for a value from `min` to `max` (finite, `min <= max`), starting at `value` (limited to
    /// the range). A press on it jumps there and dragging follows; Left and Right (or the left and right actions) step
    /// it when it has focus. Every change the user makes queues [`UiEventKind::Changed`]. Its `Fit` width is the
    /// theme's `slider_length`.
    ///
    /// ```
    /// use brightkiln::ui::Ui;
    /// let mut ui = Ui::new(300, 100);
    /// let volume = ui.add_slider(ui.root(), 0.0, 10.0, 5.0).unwrap();
    /// ui.set_slider_step(volume, Some(1.0)).unwrap();
    /// ui.set_value(volume, 7.4).unwrap();
    /// assert_eq!(ui.value(volume), Some(7.0)); // on a step
    /// ui.set_value(volume, 99.0).unwrap();
    /// assert_eq!(ui.value(volume), Some(10.0)); // in range
    /// assert!(ui.set_value(volume, f32::NAN).is_err());
    /// ```
    pub fn add_slider(&mut self, parent: WidgetId, min: f32, max: f32, value: f32) -> Result<WidgetId, UiError> {
        check(min.is_finite() && max.is_finite() && min <= max && (max - min).is_finite(), "slider range")?;
        check(value.is_finite(), "slider value must be finite")?;
        let s = SliderState { min, max, value: min, step: None };
        self.add(parent, Content::Slider(SliderState { value: s.snap(value), ..s }))
    }

    fn slider(&self, id: WidgetId) -> Option<SliderState> {
        match self.node(id).ok()?.content {
            Content::Slider(s) => Some(s),
            _ => None,
        }
    }

    fn slider_mut(&mut self, id: WidgetId) -> Result<&mut SliderState, UiError> {
        match &mut self.node_mut(id)?.content {
            Content::Slider(s) => Ok(s),
            _ => Err(UiError::WrongKind),
        }
    }

    /// A slider's value (`None` for other widgets).
    pub fn value(&self, id: WidgetId) -> Option<f32> {
        self.slider(id).map(|s| s.value)
    }

    /// Set a slider's value (finite; limited to the range and moved onto the step). No event is queued.
    pub fn set_value(&mut self, id: WidgetId, value: f32) -> Result<(), UiError> {
        let s = self.slider_mut(id)?;
        check(value.is_finite(), "slider value must be finite")?;
        s.value = s.snap(value);
        self.draw_dirty = true;
        Ok(())
    }

    /// A slider's range, `(min, max)`.
    pub fn slider_range(&self, id: WidgetId) -> Option<(f32, f32)> {
        self.slider(id).map(|s| (s.min, s.max))
    }

    /// Make a slider's values `min + k * step` (above 0, finite), or any value in its range with `None` (the default).
    /// The value moves onto the step at once.
    pub fn set_slider_step(&mut self, id: WidgetId, step: Option<f32>) -> Result<(), UiError> {
        let s = self.slider_mut(id)?;
        check(step.is_none_or(|v| v.is_finite() && v > 0.0), "slider step must be finite and above 0")?;
        s.step = step;
        s.value = s.snap(s.value);
        self.draw_dirty = true;
        Ok(())
    }

    /// A slider's step (`None` without one, or for other widgets).
    pub fn slider_step(&self, id: WidgetId) -> Option<f32> {
        self.slider(id)?.step
    }

    /// Set a slider's value for the user, queueing `Changed` if it changed.
    fn user_value(&mut self, id: WidgetId, value: f32) {
        let Ok(s) = self.slider_mut(id) else { return };
        let v = s.snap(value);
        if v != s.value {
            s.value = v;
            self.draw_dirty = true;
            self.push_event(UiEvent { widget: id, kind: UiEventKind::Changed });
        }
    }

    /// Step a slider up (`dir` 1) or down (-1) for the keyboard or gamepad.
    pub(super) fn nudge_slider(&mut self, id: WidgetId, dir: f32) {
        if let Some(s) = self.slider(id) {
            self.user_value(id, s.value + dir * s.nudge());
        }
    }

    /// Move a pressed or dragged slider's value under the pointer.
    pub(super) fn slider_to_pointer(&mut self, id: WidgetId, x: i32) {
        let Some(s) = self.slider(id) else { return };
        let cb = super::draw::content_box(self, id);
        let (thumb, travel) = slider_geometry(cb);
        let t = if travel > 0 { ((x - cb.x - thumb / 2) as f32 / travel as f32).clamp(0.0, 1.0) } else { 0.0 };
        self.user_value(id, s.min + t * (s.max - s.min));
    }

    /// Add a single-line text input showing `text`. When it has focus, typed text ([`Ui::type_text`], or text input
    /// events) goes in at the caret, and Backspace, Delete, Left, Right, Home and End edit and move; each change queues
    /// [`UiEventKind::Changed`] and Enter queues [`UiEventKind::Submitted`]. A click places the caret. The text
    /// scrolls to keep the caret in view. Its `Fit` width is the theme's `text_input_length`.
    ///
    /// ```
    /// use brightkiln::keys::BK_K_BACKSPACE;
    /// use brightkiln::actions::Mods;
    /// use brightkiln::ui::Ui;
    /// let mut ui = Ui::new(300, 100);
    /// let name = ui.add_text_input(ui.root(), "Ad").unwrap();
    /// ui.focus(name).unwrap();
    /// assert!(ui.type_text("ax"));
    /// ui.key(BK_K_BACKSPACE, true, Mods::NONE);
    /// assert_eq!(ui.text(name), Some("Ada"));
    /// ```
    pub fn add_text_input(&mut self, parent: WidgetId, text: &str) -> Result<WidgetId, UiError> {
        let mut t = TextState::default();
        t.set(text);
        self.add(parent, Content::TextInput(t))
    }

    fn text_state(&mut self, id: WidgetId) -> Option<&mut TextState> {
        match &mut self.node_mut(id).ok()?.content {
            Content::TextInput(t) => Some(t),
            _ => None,
        }
    }

    /// Where a text input's caret is: a byte offset into its text, always on a character boundary.
    pub fn caret(&self, id: WidgetId) -> Option<usize> {
        match &self.node(id).ok()?.content {
            Content::TextInput(t) => Some(t.caret),
            _ => None,
        }
    }

    /// The most characters a text input holds (`None`, the default, for no limit). Longer text is cut at once.
    pub fn set_max_chars(&mut self, id: WidgetId, max: Option<usize>) -> Result<(), UiError> {
        self.node(id)?;
        let t = self.text_state(id).ok_or(UiError::WrongKind)?;
        t.max_chars = max;
        t.limit();
        self.draw_dirty = true;
        Ok(())
    }

    /// The most characters a text input holds (`None` for no limit, or for other widgets).
    pub fn max_chars(&self, id: WidgetId) -> Option<usize> {
        match &self.node(id).ok()?.content {
            Content::TextInput(t) => t.max_chars,
            _ => None,
        }
    }

    /// Type `text` into the focused text input (control characters are dropped). Returns whether a text input has
    /// focus (so the game should not take the text as input).
    pub fn type_text(&mut self, text: &str) -> bool {
        let Some(f) = self.focus.filter(|&f| self.kind(f) == Some(WidgetKind::TextInput)) else { return false };
        let t = self.text_state(f).expect("a text input");
        if t.insert(text) {
            self.draw_dirty = true;
            self.push_event(UiEvent { widget: f, kind: UiEventKind::Changed });
        }
        true
    }

    /// Apply an editing key to a text input; whether the key is one.
    pub(super) fn edit_key(&mut self, id: WidgetId, code: i32) -> bool {
        let Some(t) = self.text_state(id) else { return false };
        let Some((changed, moved)) = t.key(code) else { return false };
        if moved {
            self.draw_dirty = true;
        }
        if changed {
            self.push_event(UiEvent { widget: id, kind: UiEventKind::Changed });
        }
        true
    }

    /// Put a text input's caret at the character boundary nearest to x.
    pub(super) fn caret_to_pointer(&mut self, id: WidgetId, x: i32) {
        let cb = super::draw::content_box(self, id);
        let n = self.node(id).expect("a live widget");
        let px = n.style.unwrap_or(self.theme.text_input).text_px * self.scale;
        let font = n.font;
        let Content::TextInput(t) = &n.content else { return };
        let (text, rel) = (t.text.clone(), x - cb.x + t.scroll);
        let bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
        let f = &mut self.fonts[font.0 as usize - 1];
        let mut width = |i: usize| f.measure(&text[..bounds[i]], px).0;
        // The first boundary at or right of x (widths only grow), then the nearer of it and the one before.
        let (mut lo, mut hi) = (0, bounds.len() - 1);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if width(mid) >= rel {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        if lo > 0 && rel - width(lo - 1) <= width(lo) - rel {
            lo -= 1;
        }
        let caret = bounds[lo];
        self.text_state(id).expect("a text input").caret = caret;
        self.draw_dirty = true;
    }

    /// Click a button, toggle a checkbox, submit a text input or make a split's next bar the active one.
    pub(super) fn activate(&mut self, id: WidgetId) {
        let kind = match self.kind(id) {
            Some(WidgetKind::Button) => {
                self.clicks.push(id);
                UiEventKind::Clicked
            }
            Some(WidgetKind::Checkbox) => {
                if let Ok(Content::Checkbox(_, c)) = self.node_mut(id).map(|n| &mut n.content) {
                    *c = !*c;
                }
                self.draw_dirty = true;
                UiEventKind::Changed
            }
            Some(WidgetKind::TextInput) => {
                self.submits.push(id);
                UiEventKind::Submitted
            }
            Some(WidgetKind::Split) => {
                self.next_bar(id);
                return;
            }
            Some(WidgetKind::List | WidgetKind::Tree | WidgetKind::Table) if self.view_submit(id) => {
                self.submits.push(id);
                UiEventKind::Submitted
            }
            _ => return,
        };
        self.push_event(UiEvent { widget: id, kind });
    }

    /// Add a viewport showing a registered image as a render target, stretched over its content box (its `Fit` size
    /// is the image's size; along a `Fill` axis it asks for nothing, so a render target kept the size of the
    /// viewport's rectangle never holds the layout at an old size). Redraw it each frame: [`Ui::update_image`] for `Ui::draw`, or `Ui::set_gpu_image` with
    /// `Canvas::to_image` for `Ui::draw_canvas`. Pointer input over it is not consumed (it goes on to the game), and
    /// [`Ui::viewport_point`] says where the pointer is in the image. It takes focus like a control, but keys other
    /// than Tab pass through while it has it.
    ///
    /// ```
    /// use brightkiln::ui::{Size, Ui};
    /// use brightkiln::Surface;
    /// let mut ui = Ui::new(400, 300);
    /// let scene = ui.register_image(&Surface::new(320, 240)).unwrap();
    /// let view = ui.add_viewport(ui.root(), scene).unwrap();
    /// ui.set_size(view, Size::Fixed(160.0), Size::Fixed(120.0)).unwrap(); // shown at half size
    /// ui.layout();
    /// assert!(!ui.pointer_button(1, true, 80, 60)); // the game gets the click
    /// assert_eq!(ui.focused(), Some(view));
    /// assert_eq!(ui.viewport_point(view, 80, 60), Some((160.0, 120.0)));
    /// assert_eq!(ui.viewport_point(view, 200, 60), None);
    /// ```
    pub fn add_viewport(&mut self, parent: WidgetId, image: ImageId) -> Result<WidgetId, UiError> {
        self.image(image)?;
        self.add(parent, Content::Viewport(image))
    }

    /// Where window pixel (x, y) falls in a viewport's image, in the image's pixels (`(0.0, 0.0)` is its top-left
    /// corner), as of the last layout; `None` outside the part of the viewport that shows, or for other widgets.
    pub fn viewport_point(&self, id: WidgetId, x: i32, y: i32) -> Option<(f32, f32)> {
        let n = self.node(id).ok().filter(|n| n.shown)?;
        let Content::Viewport(image) = n.content else { return None };
        let cb = super::draw::content_box(self, id);
        if !contains(intersect(cb, n.clip), x, y) {
            return None;
        }
        let img = self.image(image).ok()?;
        let map = |v: i32, at: i32, len: i32, size: u32| (v - at) as f32 * size as f32 / len as f32;
        Some((map(x, cb.x, cb.w, img.width()), map(y, cb.y, cb.h, img.height())))
    }

    /// Replace a registered image's pixels (any size), for example a viewport's software render target each frame.
    pub fn update_image(&mut self, image: ImageId, pixels: &Surface) -> Result<(), UiError> {
        let i = (image.0 as usize).wrapping_sub(1);
        let old = self.images.get_mut(i).ok_or(UiError::NoSuchImage)?;
        if (old.width(), old.height()) != (pixels.width(), pixels.height()) {
            self.layout_dirty = true;
        }
        *old = pixels.clone();
        #[cfg(feature = "gpu")]
        if self.gpu_images[i].as_ref().is_some_and(|g| !g.pinned) {
            self.gpu_images[i] = None; // uploaded again on next use
        }
        self.draw_dirty = true;
        Ok(())
    }

    /// Show `gpu` wherever `draw_canvas` draws a registered image (a viewport's render target, made with
    /// `Canvas::to_image`, which may be redrawn every frame), instead of uploading the image's own pixels. It must be
    /// the registered image's size, and it is used only on canvases of its own GPU context. `Ui::draw` still draws
    /// the registered pixels.
    #[cfg(feature = "gpu")]
    pub fn set_gpu_image(&mut self, image: ImageId, gpu: crate::gpu::GpuImage) -> Result<(), UiError> {
        let img = self.image(image)?;
        check(
            (gpu.width(), gpu.height()) == (img.width(), img.height()),
            "the GPU image must be the registered image's size",
        )?;
        self.gpu_images[image.0 as usize - 1] = Some(super::GpuSlot { image: gpu, pinned: true });
        Ok(())
    }
}
