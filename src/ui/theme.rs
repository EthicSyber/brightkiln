//! How widgets look: a [`Theme`] holds one [`WidgetStyle`] per kind of widget, and any widget can have its own.

use super::{check, len_ok, Edges, UiError, WidgetKind};
use crate::surface::Color;

/// The colours of a widget in one state. Fully transparent parts are not drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateColors {
    /// Background colour.
    pub background: Color,
    /// Border colour.
    pub border: Color,
    /// Text colour.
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
    /// At rest.
    pub normal: StateColors,
    /// Under the pointer (buttons, checkboxes, sliders and text inputs).
    pub hovered: StateColors,
    /// Held down (buttons and checkboxes) or dragged (sliders).
    pub pressed: StateColors,
    /// Disabled.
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
/// in the text colour. A split draws only its bars, each in the `split` style's background and border (hovered and
/// pressed while the pointer is over or drags it). Tab headers fill and outline themselves in the `tab` style, the
/// selected one in its `pressed` colours, with a line of that background under the header bar. A scrollbar draws its
/// track in the `scrollbar` background and its thumb in the `scrollbar` text colour (hovered and pressed colours
/// while the pointer is over or drags it), inset by the style's padding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Rows, columns, grids and anchor boxes.
    pub panel: WidgetStyle,
    /// Labels.
    pub label: WidgetStyle,
    /// Buttons.
    pub button: WidgetStyle,
    /// Images.
    pub image: WidgetStyle,
    /// Checkboxes.
    pub checkbox: WidgetStyle,
    /// Sliders.
    pub slider: WidgetStyle,
    /// Text inputs and text areas.
    pub text_input: WidgetStyle,
    /// Viewports.
    pub viewport: WidgetStyle,
    /// A split's bars (the split itself draws no background).
    pub split: WidgetStyle,
    /// Tabs (the widget around the header bar and the page).
    pub tabs: WidgetStyle,
    /// Tab headers; padding is around each title.
    pub tab: WidgetStyle,
    /// Scroll boxes.
    pub scroll: WidgetStyle,
    /// Scrollbars: the track and the thumb.
    pub scrollbar: WidgetStyle,
    /// Docks (behind their tree, where it shows).
    pub dock: WidgetStyle,
    /// A dock's floating windows: the frame in the background colour, the outline and title bar in the border
    /// colour, the title in the text colour, the frame as thick as the padding (the title bar uses the top and
    /// bottom padding around its text). The topmost floating window uses the `pressed` colours.
    pub float: WidgetStyle,
    /// While a dock drag is on: drop targets in the `normal` colours (the one under the pointer `hovered`), with a
    /// mark in the text colour showing where they put the panel; the preview of where it lands in `pressed`.
    pub dock_preview: WidgetStyle,
    /// Lists, trees and tables (behind their rows).
    pub view: WidgetStyle,
    /// A view's rows: selected rows in the `pressed` colours, the row under the pointer `hovered`; the padding is
    /// around each row's content (its top and bottom set the row height with the text), and the cursor's row is
    /// outlined `border_width` thick in its state's border colour while the view has focus.
    pub row: WidgetStyle,
    /// A table's column headers (the sorted column `pressed`), outlined in the border colour; padding is around
    /// each title.
    pub column_header: WidgetStyle,
    /// Menu bars: the bar's background and border, and each title's colours (`hovered` under the pointer, `pressed`
    /// while its menu is open or the keyboard is on it).
    pub menu_bar: WidgetStyle,
    /// Open menus: their background, border (also the separators' colour) and padding.
    pub menu: WidgetStyle,
    /// Menu rows (and the padding of menu bar titles): `hovered` for the highlighted row, `disabled` for rows that
    /// cannot be chosen.
    pub menu_item: WidgetStyle,
    /// Dialogs: their background, border and padding (around the body and buttons, under the title bar).
    pub dialog: WidgetStyle,
    /// A dialog's title bar: its background (`normal`, or `disabled` for a disabled dialog), text and padding.
    pub dialog_title: WidgetStyle,
    /// Colour pickers: their background and padding; `normal.border` frames the square and strips and
    /// `normal.text` is the markers' colour (with a black edge).
    pub color_picker: WidgetStyle,
    /// A thumbnail grid's items: selected items in the `pressed` colours, the item under the pointer `hovered`, the
    /// cursor's item outlined `border_width` thick in its state's border colour while the grid has focus; the
    /// padding is around each item's thumbnail and under its label, the text size is the labels'.
    pub thumbnail: WidgetStyle,
    /// The outline drawn on the focused widget (transparent: none).
    pub focus: Color,
    /// A slider's `Fit` width in logical pixels, padding not included (0 to 1e6).
    pub slider_length: f32,
    /// A text input's `Fit` width in logical pixels, padding not included (0 to 1e6).
    pub text_input_length: f32,
    /// How thick a split's bars are, in logical pixels (0 to 1e6).
    pub split_width: f32,
    /// How thick scrollbars are, in logical pixels (0 to 1e6).
    pub scrollbar_width: f32,
    /// How far (logical pixels) a dock's tab header is dragged out of its strip before it tears off.
    pub dock_tear: f32,
    /// How thick (logical pixels) the edges are that resize a floating window.
    pub float_border: f32,
    /// The side of a dock drop target square (logical pixels).
    pub dock_target: f32,
    /// How far (logical pixels) each level of a tree is indented.
    pub tree_indent: f32,
    /// What selected text in text inputs and text areas is underlaid with.
    pub selection: Color,
    /// What the selection is underlaid with while the window does not have the keyboard focus
    /// ([`Ui::set_window_focus`](super::Ui::set_window_focus); 0.36), as macOS greys it.
    pub selection_inactive: Color,
    /// What the matches of [`Ui::set_find`](super::Ui::set_find) are underlaid with (0.36).
    pub find_match: Color,
    /// What the match selected is underlaid with, in place of the selection's colour (0.36).
    pub find_current: Color,
    /// The colour of links in rich labels ([`Ui::hovered_link`](super::Ui::hovered_link); 0.36) whose own style
    /// leaves the colour unset.
    pub link: Color,
    /// A link's colour while the pointer is over it.
    pub link_hover: Color,
    /// Seconds a widget's colours take to blend into its new state's (normal, hovered, pressed, disabled); 0 (the
    /// default) switches at once. Runs on [`Ui::step`](super::Ui::step).
    pub hover_fade: f32,
    /// Seconds a newly shown tab page (tabs and dock stacks) takes to slide in from the side; 0: none.
    pub tab_slide: f32,
    /// Seconds a new floating window takes to fade in; 0: none.
    pub float_fade: f32,
    /// What is drawn over everything under the top open dialog (transparent: nothing).
    pub dim: Color,
    /// What fills a thumbnail grid's box for an item whose thumbnail has not come (transparent: nothing).
    pub placeholder: Color,
    /// The space between a thumbnail grid's items, across and down, in logical pixels (0 to 1e6).
    pub thumbnail_gap: f32,
    /// Seconds per phase of a focused text input's or text area's blinking caret (0 to 1e6; 0: steady). The caret
    /// shows for half a second after typing or moving, then hides and shows for this long each; it blinks on
    /// [`Ui::step`](super::Ui::step)'s clock (a UI never stepped shows it steadily), and hides while the window is
    /// unfocused ([`Ui::set_window_focus`](super::Ui::set_window_focus)).
    pub caret_blink: f32,
    /// The caret's width in logical pixels (0.25 to 64), at least one physical pixel.
    pub caret_width: f32,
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
        let split = WidgetStyle {
            normal: StateColors { background: rgba(40, 44, 62, 255), border: CLEAR, text },
            hovered: StateColors { background: rgba(80, 92, 132, 255), border: CLEAR, text },
            pressed: StateColors { background: accent, border: CLEAR, text },
            disabled: StateColors { background: rgba(36, 38, 48, 255), border: CLEAR, text },
            padding: Edges::ZERO,
            text_px: 16.0,
            border_width: 0.0,
        };
        let tab = WidgetStyle {
            normal: StateColors {
                background: rgba(36, 40, 58, 255),
                border: rgba(64, 70, 100, 255),
                text: rgba(170, 176, 196, 255),
            },
            hovered: StateColors { background: rgba(52, 58, 82, 255), border: rgba(96, 106, 146, 255), text },
            pressed: StateColors { background: rgba(70, 80, 116, 255), border: rgba(140, 152, 204, 255), text },
            disabled: StateColors {
                background: rgba(32, 34, 44, 255),
                border: rgba(52, 56, 70, 255),
                text: rgba(100, 104, 120, 255),
            },
            padding: Edges::xy(12.0, 5.0),
            text_px: 16.0,
            border_width: 1.0,
        };
        let scrollbar = WidgetStyle {
            normal: StateColors { background: rgba(30, 34, 50, 255), border: CLEAR, text: rgba(84, 94, 130, 255) },
            hovered: StateColors { background: rgba(30, 34, 50, 255), border: CLEAR, text: rgba(120, 132, 178, 255) },
            pressed: StateColors { background: rgba(30, 34, 50, 255), border: CLEAR, text: accent },
            disabled: StateColors { background: rgba(30, 32, 40, 255), border: CLEAR, text: rgba(56, 60, 74, 255) },
            padding: Edges::all(2.0),
            text_px: 16.0,
            border_width: 0.0,
        };
        let float = WidgetStyle {
            normal: StateColors {
                background: rgba(28, 31, 46, 255),
                border: rgba(52, 58, 82, 255),
                text: rgba(170, 176, 196, 255),
            },
            hovered: StateColors {
                background: rgba(28, 31, 46, 255),
                border: rgba(52, 58, 82, 255),
                text: rgba(170, 176, 196, 255),
            },
            pressed: StateColors { background: rgba(28, 31, 46, 255), border: rgba(70, 80, 116, 255), text },
            disabled: StateColors {
                background: rgba(28, 30, 40, 255),
                border: rgba(44, 46, 56, 255),
                text: rgba(100, 104, 120, 255),
            },
            padding: Edges::all(4.0),
            text_px: 16.0,
            border_width: 1.0,
        };
        let target = StateColors { background: rgba(36, 40, 58, 230), border: accent, text: accent };
        let dock_preview = WidgetStyle {
            normal: target,
            hovered: StateColors {
                background: rgba(70, 80, 116, 240),
                border: rgba(240, 244, 255, 255),
                text: rgba(240, 244, 255, 255),
            },
            pressed: StateColors { background: rgba(110, 160, 255, 72), border: accent, text: CLEAR },
            disabled: target,
            padding: Edges::ZERO,
            text_px: 16.0,
            border_width: 2.0,
        };
        let view = WidgetStyle {
            normal: StateColors { background: rgba(24, 27, 40, 255), border: rgba(52, 58, 82, 255), text },
            hovered: StateColors { background: rgba(24, 27, 40, 255), border: rgba(52, 58, 82, 255), text },
            pressed: StateColors { background: rgba(24, 27, 40, 255), border: rgba(52, 58, 82, 255), text },
            disabled: StateColors {
                background: rgba(26, 28, 36, 255),
                border: rgba(44, 46, 56, 255),
                text: rgba(100, 104, 120, 255),
            },
            padding: Edges::all(1.0),
            text_px: 16.0,
            border_width: 1.0,
        };
        let row = WidgetStyle {
            normal: StateColors { background: CLEAR, border: rgba(110, 124, 170, 255), text },
            hovered: StateColors { background: rgba(40, 45, 66, 255), border: rgba(110, 124, 170, 255), text },
            pressed: StateColors { background: rgba(58, 72, 120, 255), border: rgba(170, 184, 230, 255), text },
            disabled: StateColors { background: CLEAR, border: CLEAR, text: rgba(100, 104, 120, 255) },
            padding: Edges::xy(6.0, 2.0),
            text_px: 16.0,
            border_width: 1.0,
        };
        let thumbnail = WidgetStyle { padding: Edges::all(6.0), text_px: 14.0, ..row };
        let column_header = WidgetStyle {
            normal: StateColors {
                background: rgba(36, 40, 58, 255),
                border: rgba(56, 62, 88, 255),
                text: rgba(170, 176, 196, 255),
            },
            hovered: StateColors { background: rgba(52, 58, 82, 255), border: rgba(56, 62, 88, 255), text },
            pressed: StateColors { background: rgba(46, 52, 76, 255), border: rgba(56, 62, 88, 255), text },
            disabled: StateColors {
                background: rgba(32, 34, 44, 255),
                border: rgba(44, 46, 56, 255),
                text: rgba(100, 104, 120, 255),
            },
            padding: Edges::xy(6.0, 3.0),
            text_px: 16.0,
            border_width: 1.0,
        };
        let menu_bar = WidgetStyle {
            normal: StateColors { background: rgba(30, 34, 50, 255), border: CLEAR, text },
            hovered: StateColors { background: rgba(52, 58, 82, 255), border: CLEAR, text },
            pressed: StateColors { background: rgba(70, 80, 116, 255), border: CLEAR, text },
            disabled: StateColors { background: rgba(30, 34, 50, 255), border: CLEAR, text: rgba(100, 104, 120, 255) },
            padding: Edges::xy(4.0, 2.0),
            text_px: 16.0,
            border_width: 0.0,
        };
        let menu_colors = StateColors { background: rgba(28, 31, 46, 255), border: rgba(70, 80, 116, 255), text };
        let menu = WidgetStyle {
            normal: menu_colors,
            hovered: menu_colors,
            pressed: menu_colors,
            disabled: menu_colors,
            padding: Edges::all(4.0),
            text_px: 16.0,
            border_width: 1.0,
        };
        let hot = StateColors { background: rgba(58, 72, 120, 255), border: CLEAR, text };
        let menu_item = WidgetStyle {
            normal: StateColors { background: CLEAR, border: CLEAR, text },
            hovered: hot,
            pressed: hot,
            disabled: StateColors { background: CLEAR, border: CLEAR, text: rgba(100, 104, 120, 255) },
            padding: Edges::xy(8.0, 3.0),
            text_px: 16.0,
            border_width: 0.0,
        };
        let dialog_colors = StateColors { background: rgba(28, 31, 46, 255), border: rgba(70, 80, 116, 255), text };
        let dialog = WidgetStyle {
            normal: dialog_colors,
            hovered: dialog_colors,
            pressed: dialog_colors,
            disabled: dialog_colors,
            padding: Edges::all(12.0),
            text_px: 16.0,
            border_width: 1.0,
        };
        let title_colors = StateColors { background: rgba(40, 45, 66, 255), border: CLEAR, text };
        let dialog_title = WidgetStyle {
            normal: title_colors,
            hovered: title_colors,
            pressed: title_colors,
            disabled: StateColors { text: rgba(120, 124, 140, 255), ..title_colors },
            padding: Edges::xy(12.0, 6.0),
            text_px: 16.0,
            border_width: 0.0,
        };
        let picker_colors =
            StateColors { background: CLEAR, border: rgba(96, 106, 146, 255), text: rgba(255, 255, 255, 255) };
        let color_picker = WidgetStyle {
            normal: picker_colors,
            hovered: picker_colors,
            pressed: picker_colors,
            disabled: picker_colors,
            padding: Edges::all(4.0),
            text_px: 16.0,
            border_width: 0.0,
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
            split,
            tabs: plain(text, Edges::ZERO),
            tab,
            scroll: plain(text, Edges::ZERO),
            scrollbar,
            dock: plain(text, Edges::ZERO),
            float,
            dock_preview,
            view,
            row,
            column_header,
            menu_bar,
            menu,
            menu_item,
            dialog,
            dialog_title,
            color_picker,
            focus: rgba(255, 196, 64, 255),
            slider_length: 120.0,
            text_input_length: 160.0,
            split_width: 6.0,
            scrollbar_width: 10.0,
            dock_tear: 16.0,
            float_border: 4.0,
            dock_target: 32.0,
            tree_indent: 16.0,
            selection: rgba(66, 120, 220, 128),
            selection_inactive: rgba(128, 128, 136, 96),
            find_match: rgba(255, 196, 64, 72),
            find_current: rgba(255, 140, 0, 168),
            link: rgba(110, 168, 255, 255),
            link_hover: rgba(166, 204, 255, 255),
            hover_fade: 0.0,
            tab_slide: 0.0,
            float_fade: 0.0,
            dim: rgba(0, 0, 0, 102),
            thumbnail,
            placeholder: rgba(44, 48, 68, 255),
            thumbnail_gap: 4.0,
            caret_blink: 0.5,
            caret_width: 1.0,
        }
    }
}

impl Theme {
    /// The style for a kind of widget.
    pub fn for_kind(&self, kind: WidgetKind) -> &WidgetStyle {
        match kind {
            WidgetKind::Label => &self.label,
            WidgetKind::Button => &self.button,
            WidgetKind::Image | WidgetKind::Chart => &self.image,
            WidgetKind::Checkbox => &self.checkbox,
            WidgetKind::Slider => &self.slider,
            WidgetKind::TextInput | WidgetKind::TextArea => &self.text_input,
            WidgetKind::Viewport => &self.viewport,
            WidgetKind::Split => &self.split,
            WidgetKind::Tabs => &self.tabs,
            WidgetKind::Scroll => &self.scroll,
            WidgetKind::Dock => &self.dock,
            WidgetKind::Float => &self.float,
            WidgetKind::List | WidgetKind::Tree | WidgetKind::Table | WidgetKind::Thumbnails => &self.view,
            WidgetKind::Row | WidgetKind::Column | WidgetKind::Grid | WidgetKind::AnchorBox => &self.panel,
            WidgetKind::Inspector | WidgetKind::FindBar => &self.panel,
            WidgetKind::MenuBar => &self.menu_bar,
            WidgetKind::Menu => &self.menu,
            WidgetKind::MenuItem | WidgetKind::MenuSeparator => &self.menu_item,
            WidgetKind::Dialog => &self.dialog,
            WidgetKind::ColorPicker => &self.color_picker,
        }
    }

    pub(crate) fn check(&self) -> Result<(), UiError> {
        let styles = [&self.panel, &self.label, &self.button, &self.image];
        let more = [&self.checkbox, &self.slider, &self.text_input, &self.viewport];
        let panels = [&self.split, &self.tabs, &self.tab, &self.scroll, &self.scrollbar];
        let docks = [&self.dock, &self.float, &self.dock_preview];
        let views = [&self.view, &self.row, &self.column_header];
        let menus = [&self.menu_bar, &self.menu, &self.menu_item, &self.dialog, &self.dialog_title, &self.color_picker];
        let menus = menus.into_iter().chain([&self.thumbnail]);
        for s in styles.into_iter().chain(more).chain(panels).chain(docks).chain(views).chain(menus) {
            s.check()?;
        }
        let lengths = [
            self.slider_length,
            self.text_input_length,
            self.split_width,
            self.scrollbar_width,
            self.dock_tear,
            self.float_border,
            self.dock_target,
            self.tree_indent,
            self.thumbnail_gap,
        ];
        check(lengths.iter().all(|&v| len_ok(v)), "control lengths and widths from 0 to 1e6")?;
        let times = [self.hover_fade, self.tab_slide, self.float_fade];
        check(times.iter().all(|&v| len_ok(v)), "transition durations from 0 to 1e6 seconds")?;
        check(len_ok(self.caret_blink), "caret_blink from 0 to 1e6 seconds")?;
        check((0.25..=64.0).contains(&self.caret_width), "caret_width from 0.25 to 64")
    }
}
