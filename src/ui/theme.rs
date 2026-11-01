//! How widgets look: a [`Theme`] holds one [`WidgetStyle`] per kind of widget, and any widget can have its own.

use super::{check, len_ok, Edges, UiError, WidgetKind};
use crate::surface::Color;

/// The colours of a widget in one state. Fully transparent parts are not drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateColors {
    pub background: Color,
    pub border: Color,
    pub text: Color,
}

/// How one kind of widget (or one widget) looks.
///
/// ```
/// use brightkiln::ui::Ui;
/// use brightkiln::Color;
///
/// let mut ui = Ui::new(200, 100);
/// let quit = ui.add_button(ui.root(), "Quit").unwrap();
/// let mut style = ui.style(quit).unwrap(); // the theme's button style
/// style.normal.background = Color::new(160, 40, 40, 255);
/// style.hovered.background = Color::new(200, 60, 60, 255);
/// style.text_px = 20.0;
/// ui.set_style(quit, Some(style)).unwrap(); // just this button
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidgetStyle {
    pub normal: StateColors,
    /// Under the pointer (buttons, checkboxes, sliders and text inputs).
    pub hovered: StateColors,
    /// Held down (buttons and checkboxes) or dragged (sliders).
    pub pressed: StateColors,
    pub disabled: StateColors,
    /// Used when the widget has no padding of its own.
    pub padding: Edges,
    /// Text size in logical pixels, 1 to 512.
    pub text_px: f32,
    /// Border thickness in logical pixels (drawn inward, at least 1 physical pixel when above 0), 0 to 64.
    pub border_width: f32,
}

impl WidgetStyle {
    pub(super) fn check(&self) -> Result<(), UiError> {
        check((1.0..=512.0).contains(&self.text_px), "text_px from 1 to 512")?;
        check((0.0..=64.0).contains(&self.border_width), "border_width from 0 to 64")?;
        check(self.padding.valid(), "padding from 0 to 1e6")
    }

    /// The colours for a state: disabled wins, then pressed, then hovered.
    pub fn colors(&self, enabled: bool, pressed: bool, hovered: bool) -> &StateColors {
        if !enabled {
            &self.disabled
        } else if pressed {
            &self.pressed
        } else if hovered {
            &self.hovered
        } else {
            &self.normal
        }
    }
}

/// One style per kind of widget, plus the focus colour and the default control lengths. `Default` is a dark theme.
/// Containers use `panel`, which has no background by default, so rows and columns are invisible and let the pointer
/// through until given one.
///
/// Most widgets fill their rectangle with the background colour and outline it with the border. A checkbox draws them
/// on its box (its check mark and label in the text colour); a slider draws its track in the background colour and its
/// filled part and thumb in the text colour, the thumb outlined in the border colour; a text input draws its caret
/// in the text colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Rows, columns, grids and anchor boxes.
    pub panel: WidgetStyle,
    pub label: WidgetStyle,
    pub button: WidgetStyle,
    pub image: WidgetStyle,
    pub checkbox: WidgetStyle,
    pub slider: WidgetStyle,
    pub text_input: WidgetStyle,
    pub viewport: WidgetStyle,
    /// The outline drawn on the focused widget (transparent: none).
    pub focus: Color,
    /// A slider's `Fit` width in logical pixels, padding not included (0 to 1e6).
    pub slider_length: f32,
    /// A text input's `Fit` width in logical pixels, padding not included (0 to 1e6).
    pub text_input_length: f32,
}

const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::new(r, g, b, a)
}

const CLEAR: Color = rgba(0, 0, 0, 0);

impl Default for Theme {
    fn default() -> Self {
        let plain = |text: Color, padding: Edges| {
            let normal = StateColors { background: CLEAR, border: CLEAR, text };
            WidgetStyle {
                normal,
                hovered: normal,
                pressed: normal,
                disabled: StateColors { text: rgba(text.r, text.g, text.b, text.a / 2), ..normal },
                padding,
                text_px: 16.0,
                border_width: 0.0,
            }
        };
        let text = rgba(230, 232, 240, 255);
        let button = WidgetStyle {
            normal: StateColors { background: rgba(52, 58, 82, 255), border: rgba(96, 106, 146, 255), text },
            hovered: StateColors { background: rgba(70, 80, 116, 255), border: rgba(140, 152, 204, 255), text },
            pressed: StateColors { background: rgba(36, 40, 60, 255), border: rgba(140, 152, 204, 255), text },
            disabled: StateColors {
                background: rgba(44, 46, 56, 255),
                border: rgba(64, 68, 84, 255),
                text: rgba(120, 124, 140, 255),
            },
            padding: Edges::xy(12.0, 6.0),
            text_px: 16.0,
            border_width: 1.0,
        };
        let checkbox = WidgetStyle {
            normal: StateColors { background: rgba(30, 34, 50, 255), border: rgba(96, 106, 146, 255), text },
            hovered: StateColors { background: rgba(40, 46, 68, 255), border: rgba(140, 152, 204, 255), text },
            pressed: StateColors { background: rgba(24, 26, 40, 255), border: rgba(140, 152, 204, 255), text },
            padding: Edges::xy(2.0, 2.0),
            ..button
        };
        let accent = rgba(110, 160, 255, 255);
        let slider = WidgetStyle {
            normal: StateColors { background: rgba(64, 72, 104, 255), border: rgba(200, 210, 240, 255), text: accent },
            hovered: StateColors {
                background: rgba(76, 86, 124, 255),
                border: rgba(240, 244, 255, 255),
                text: rgba(140, 184, 255, 255),
            },
            pressed: StateColors {
                background: rgba(76, 86, 124, 255),
                border: rgba(240, 244, 255, 255),
                text: rgba(170, 204, 255, 255),
            },
            disabled: StateColors {
                background: rgba(40, 42, 52, 255),
                border: rgba(84, 88, 104, 255),
                text: rgba(84, 92, 116, 255),
            },
            padding: Edges::xy(0.0, 2.0),
            ..button
        };
        let text_input = WidgetStyle {
            normal: StateColors { background: rgba(18, 20, 30, 255), border: rgba(96, 106, 146, 255), text },
            hovered: StateColors { background: rgba(22, 25, 38, 255), border: rgba(140, 152, 204, 255), text },
            pressed: StateColors { background: rgba(22, 25, 38, 255), border: rgba(140, 152, 204, 255), text },
            padding: Edges::xy(6.0, 4.0),
            ..button
        };
        Self {
            panel: plain(text, Edges::ZERO),
            label: plain(text, Edges::xy(2.0, 2.0)),
            button,
            image: plain(text, Edges::ZERO),
            checkbox,
            slider,
            text_input,
            viewport: plain(text, Edges::ZERO),
            focus: rgba(255, 196, 64, 255),
            slider_length: 120.0,
            text_input_length: 160.0,
        }
    }
}

impl Theme {
    /// The style for a kind of widget.
    pub fn for_kind(&self, kind: WidgetKind) -> &WidgetStyle {
        match kind {
            WidgetKind::Label => &self.label,
            WidgetKind::Button => &self.button,
            WidgetKind::Image => &self.image,
            WidgetKind::Checkbox => &self.checkbox,
            WidgetKind::Slider => &self.slider,
            WidgetKind::TextInput => &self.text_input,
            WidgetKind::Viewport => &self.viewport,
            WidgetKind::Row | WidgetKind::Column | WidgetKind::Grid | WidgetKind::AnchorBox => &self.panel,
        }
    }

    pub(crate) fn check(&self) -> Result<(), UiError> {
        let styles = [&self.panel, &self.label, &self.button, &self.image];
        for s in styles.into_iter().chain([&self.checkbox, &self.slider, &self.text_input, &self.viewport]) {
            s.check()?;
        }
        check(len_ok(self.slider_length) && len_ok(self.text_input_length), "control lengths from 0 to 1e6")
    }
}
