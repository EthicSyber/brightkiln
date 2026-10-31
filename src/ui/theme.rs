//! How widgets look: a [`Theme`] holds one [`WidgetStyle`] per kind of widget, and any widget can have its own.

use super::{check, Edges, UiError, WidgetKind};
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
    /// Under the pointer (buttons).
    pub hovered: StateColors,
    /// Held down (buttons).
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

/// One style per kind of widget. `Default` is a dark theme. Containers use `panel`, which has no background by
/// default, so rows and columns are invisible and let the pointer through until given one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Rows, columns, grids and anchor boxes.
    pub panel: WidgetStyle,
    pub label: WidgetStyle,
    pub button: WidgetStyle,
    pub image: WidgetStyle,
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
        Self {
            panel: plain(text, Edges::ZERO),
            label: plain(text, Edges::xy(2.0, 2.0)),
            button,
            image: plain(text, Edges::ZERO),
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
            WidgetKind::Row | WidgetKind::Column | WidgetKind::Grid | WidgetKind::AnchorBox => &self.panel,
        }
    }
}
