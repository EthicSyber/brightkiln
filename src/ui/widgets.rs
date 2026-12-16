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
            Some(WidgetKind::TextInput | WidgetKind::TextArea) => {
                self.submits.push(id);
                UiEventKind::Submitted
            }
            Some(WidgetKind::Split) => {
                self.next_bar(id);
                return;
            }
            Some(WidgetKind::Image) => {
                self.picker_click(id);
                return;
            }
            Some(WidgetKind::Label) => match self.focused_link_tag(id) {
                Some(tag) => UiEventKind::LinkActivated { tag },
                None => return,
            },
            Some(k) if k.is_view() && self.view_submit(id) => {
                self.submits.push(id);
                UiEventKind::Submitted
            }
            _ => return,
        };
        self.push_event(UiEvent { widget: id, kind });
        if kind == UiEventKind::Clicked {
            self.dialog_button_pressed(id);
        }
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
        if image.0 >= super::OWNED_BASE {
            return Err(UiError::InvalidValue("the UI owns that image (its widget redraws it)"));
        }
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
        if image.0 >= super::OWNED_BASE {
            return Err(UiError::InvalidValue("the UI owns that image (its widget redraws it)"));
        }
        let img = self.image(image)?;
        check(
            (gpu.width(), gpu.height()) == (img.width(), img.height()),
            "the GPU image must be the registered image's size",
        )?;
        self.gpu_images[image.0 as usize - 1] = Some(super::GpuSlot { image: gpu, pinned: true });
        Ok(())
    }
}
