//! Themes as text: [`Theme::to_text`], [`Theme::from_text`], [`Theme::load`] and [`Theme::save`]. The format is
//! described in the UI guide (`ui/mod.rs`, "Themes as text").

use super::{Edges, Theme, WidgetStyle};
use crate::Color;
use std::fmt;
use std::path::Path;

const HEADER: &str = "brightkiln theme 1";
const STYLES: [&str; 26] = [
    "panel",
    "label",
    "button",
    "image",
    "checkbox",
    "slider",
    "text_input",
    "viewport",
    "split",
    "tabs",
    "tab",
    "scroll",
    "scrollbar",
    "dock",
    "float",
    "dock_preview",
    "view",
    "row",
    "column_header",
    "menu_bar",
    "menu",
    "menu_item",
    "dialog",
    "dialog_title",
    "color_picker",
    "thumbnail",
];
const STATES: [&str; 4] = ["normal", "hovered", "pressed", "disabled"];
const PARTS: [&str; 3] = ["background", "border", "text"];

/// Why theme text could not be read or written.
///
/// ```
/// use brightkiln::ui::{Theme, ThemeError};
/// let text = "brightkiln theme 1\nbutton.text_px = 18\nbutton.text_px = 900\n";
/// match Theme::from_text(text) {
///     Err(ThemeError::Parse { line, message }) => {
///         assert_eq!(line, 3);
///         assert!(message.contains("set twice"));
///     }
///     other => panic!("{other:?}"),
/// }
/// assert!(matches!(Theme::load("/no/such/dir/theme.txt"), Err(ThemeError::Io(_))));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeError {
    /// Text that is not a valid theme: the line (from 1) and what is wrong.
    Parse {
        /// The line, from 1.
        line: usize,
        /// What is wrong.
        message: String,
    },
    /// A file could not be read or written.
    Io(String),
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ThemeError::Parse { line, message } => write!(f, "theme line {line}: {message}"),
            ThemeError::Io(e) => write!(f, "theme file: {e}"),
        }
    }
}

impl std::error::Error for ThemeError {}

/// The shortest decimal that reads back to the same `f32`.
pub(super) fn num(v: f32) -> String {
    format!("{v}")
}

fn color_text(c: Color) -> String {
    if c.a == 255 {
        format!("{} {} {}", c.r, c.g, c.b)
    } else {
        format!("{} {} {} {}", c.r, c.g, c.b, c.a)
    }
}

fn edges_text(e: Edges) -> String {
    let same = |a: f32, b: f32| a.to_bits() == b.to_bits();
    if same(e.left, e.right) && same(e.top, e.bottom) {
        if same(e.left, e.top) {
            num(e.left)
        } else {
            format!("{} {}", num(e.left), num(e.top))
        }
    } else {
        format!("{} {} {} {}", num(e.left), num(e.top), num(e.right), num(e.bottom))
    }
}

pub(super) fn parse_num(w: &str) -> Result<f32, String> {
    let ok = !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b));
    match w.parse::<f32>() {
        Ok(v) if ok && v.is_finite() => Ok(v),
        _ => Err(format!("\"{w}\" is not a finite number")),
    }
}

fn one(name: &str, args: &[&str]) -> Result<f32, String> {
    match args {
        [w] => parse_num(w),
        _ => Err(format!("{name} takes one number")),
    }
}

fn color_of(name: &str, args: &[&str]) -> Result<Color, String> {
    if !(3..=4).contains(&args.len()) {
        return Err(format!("{name} takes a colour: R G B or R G B A"));
    }
    let mut v = [255u8; 4];
    for (slot, w) in v.iter_mut().zip(args) {
        *slot = match w.parse::<u8>() {
            Ok(n) if w.bytes().all(|b| b.is_ascii_digit()) => n,
            _ => return Err(format!("\"{w}\" is not a whole number from 0 to 255")),
        };
    }
    Ok(Color::new(v[0], v[1], v[2], v[3]))
}

fn edges_of(name: &str, args: &[&str]) -> Result<Edges, String> {
    let n = args.iter().map(|w| parse_num(w)).collect::<Result<Vec<_>, _>>()?;
    match n[..] {
        [a] => Ok(Edges::all(a)),
        [x, y] => Ok(Edges::xy(x, y)),
        [left, top, right, bottom] => Ok(Edges { left, top, right, bottom }),
        _ => Err(format!("{name} takes 1, 2 or 4 numbers")),
    }
}

fn style_mut<'a>(t: &'a mut Theme, name: &str) -> Option<&'a mut WidgetStyle> {
    Some(match name {
        "panel" => &mut t.panel,
        "label" => &mut t.label,
        "button" => &mut t.button,
        "image" => &mut t.image,
        "checkbox" => &mut t.checkbox,
        "slider" => &mut t.slider,
        "text_input" => &mut t.text_input,
        "viewport" => &mut t.viewport,
        "split" => &mut t.split,
        "tabs" => &mut t.tabs,
        "tab" => &mut t.tab,
        "scroll" => &mut t.scroll,
        "scrollbar" => &mut t.scrollbar,
        "dock" => &mut t.dock,
        "float" => &mut t.float,
        "dock_preview" => &mut t.dock_preview,
        "view" => &mut t.view,
        "row" => &mut t.row,
        "column_header" => &mut t.column_header,
        "menu_bar" => &mut t.menu_bar,
        "menu" => &mut t.menu,
        "menu_item" => &mut t.menu_item,
        "dialog" => &mut t.dialog,
        "dialog_title" => &mut t.dialog_title,
        "color_picker" => &mut t.color_picker,
        "thumbnail" => &mut t.thumbnail,
        _ => return None,
    })
}

fn style_of<'a>(t: &'a Theme, name: &str) -> &'a WidgetStyle {
    match name {
        "panel" => &t.panel,
        "label" => &t.label,
        "button" => &t.button,
        "image" => &t.image,
        "checkbox" => &t.checkbox,
        "slider" => &t.slider,
        "text_input" => &t.text_input,
        "split" => &t.split,
        "tabs" => &t.tabs,
        "tab" => &t.tab,
        "scroll" => &t.scroll,
        "scrollbar" => &t.scrollbar,
        "dock" => &t.dock,
        "float" => &t.float,
        "dock_preview" => &t.dock_preview,
        "view" => &t.view,
        "row" => &t.row,
        "column_header" => &t.column_header,
        "menu_bar" => &t.menu_bar,
        "menu" => &t.menu,
        "menu_item" => &t.menu_item,
        "dialog" => &t.dialog,
        "dialog_title" => &t.dialog_title,
        "color_picker" => &t.color_picker,
        "thumbnail" => &t.thumbnail,
        _ => &t.viewport,
    }
}

fn state_index(s: &WidgetStyle, state: usize) -> &super::StateColors {
    [&s.normal, &s.hovered, &s.pressed, &s.disabled][state]
}

/// Sets one setting (names already split on '.').
fn apply(t: &mut Theme, name: &str, args: &[&str]) -> Result<(), String> {
    match name {
        "focus" => t.focus = color_of(name, args)?,
        "slider_length" => t.slider_length = one(name, args)?,
        "text_input_length" => t.text_input_length = one(name, args)?,
        "split_width" => t.split_width = one(name, args)?,
        "scrollbar_width" => t.scrollbar_width = one(name, args)?,
        "dock_tear" => t.dock_tear = one(name, args)?,
        "float_border" => t.float_border = one(name, args)?,
        "dock_target" => t.dock_target = one(name, args)?,
        "tree_indent" => t.tree_indent = one(name, args)?,
        "selection" => t.selection = color_of(name, args)?,
        "selection_inactive" => t.selection_inactive = color_of(name, args)?,
        "link" => t.link = color_of(name, args)?,
        "find_match" => t.find_match = color_of(name, args)?,
        "find_current" => t.find_current = color_of(name, args)?,
        "link_hover" => t.link_hover = color_of(name, args)?,
        "hover_fade" => t.hover_fade = one(name, args)?,
        "tab_slide" => t.tab_slide = one(name, args)?,
        "float_fade" => t.float_fade = one(name, args)?,
        "dim" => t.dim = color_of(name, args)?,
        "placeholder" => t.placeholder = color_of(name, args)?,
        "thumbnail_gap" => t.thumbnail_gap = one(name, args)?,
        "caret_blink" => t.caret_blink = one(name, args)?,
        "caret_width" => t.caret_width = one(name, args)?,
        _ => {
            let parts: Vec<&str> = name.split('.').collect();
            let unknown = || format!("unknown setting \"{name}\"");
            let style = style_mut(t, parts[0]).ok_or_else(unknown)?;
            match parts[1..] {
                ["padding"] => style.padding = edges_of(name, args)?,
                ["text_px"] => style.text_px = one(name, args)?,
                ["border_width"] => style.border_width = one(name, args)?,
                [state, part] => {
                    let colors = match state {
                        "normal" => &mut style.normal,
                        "hovered" => &mut style.hovered,
                        "pressed" => &mut style.pressed,
                        "disabled" => &mut style.disabled,
                        _ => return Err(unknown()),
                    };
                    let slot = match part {
                        "background" => &mut colors.background,
                        "border" => &mut colors.border,
                        "text" => &mut colors.text,
                        _ => return Err(unknown()),
                    };
                    *slot = color_of(name, args)?;
                }
                _ => return Err(unknown()),
            }
        }
    }
    Ok(())
}

impl Theme {
    /// The theme as text (the format is in the [UI guide](super)): every setting, one per line,
    /// in a fixed order, with numbers that read back exactly, so `Theme::from_text(&t.to_text()) == Ok(t)` for any
    /// valid theme.
    ///
    /// ```
    /// use brightkiln::ui::Theme;
    /// let mut t = Theme::default();
    /// t.button.text_px = 18.5;
    /// let text = t.to_text();
    /// assert!(text.starts_with("brightkiln theme 1\n"));
    /// assert!(text.contains("\nbutton.text_px = 18.5\n"));
    /// assert!(text.contains("\nbutton.hovered.background = 70 80 116\n"));
    /// assert_eq!(Theme::from_text(&text), Ok(t));
    /// ```
    pub fn to_text(&self) -> String {
        let mut out = format!("{HEADER}\n");
        for name in STYLES {
            let s = style_of(self, name);
            for (i, state) in STATES.iter().enumerate() {
                let c = state_index(s, i);
                for (part, color) in PARTS.iter().zip([c.background, c.border, c.text]) {
                    out += &format!("{name}.{state}.{part} = {}\n", color_text(color));
                }
            }
            out += &format!("{name}.padding = {}\n", edges_text(s.padding));
            out += &format!("{name}.text_px = {}\n", num(s.text_px));
            out += &format!("{name}.border_width = {}\n", num(s.border_width));
        }
        out += &format!("focus = {}\n", color_text(self.focus));
        out += &format!("slider_length = {}\n", num(self.slider_length));
        out += &format!("text_input_length = {}\n", num(self.text_input_length));
        out += &format!("split_width = {}\n", num(self.split_width));
        out += &format!("scrollbar_width = {}\n", num(self.scrollbar_width));
        out += &format!("dock_tear = {}\n", num(self.dock_tear));
        out += &format!("float_border = {}\n", num(self.float_border));
        out += &format!("dock_target = {}\n", num(self.dock_target));
        out += &format!("tree_indent = {}\n", num(self.tree_indent));
        out += &format!("selection = {}\n", color_text(self.selection));
        out += &format!("selection_inactive = {}\n", color_text(self.selection_inactive));
        out += &format!("find_match = {}\n", color_text(self.find_match));
        out += &format!("find_current = {}\n", color_text(self.find_current));
        out += &format!("link = {}\n", color_text(self.link));
        out += &format!("link_hover = {}\n", color_text(self.link_hover));
        out += &format!("dim = {}\n", color_text(self.dim));
        out += &format!("placeholder = {}\n", color_text(self.placeholder));
        out += &format!("thumbnail_gap = {}\n", num(self.thumbnail_gap));
        out += &format!("hover_fade = {}\n", num(self.hover_fade));
        out += &format!("tab_slide = {}\n", num(self.tab_slide));
        out += &format!("float_fade = {}\n", num(self.float_fade));
        out += &format!("caret_blink = {}\n", num(self.caret_blink));
        out += &format!("caret_width = {}\n", num(self.caret_width));
        out
    }

    /// Reads a theme from text: settings left out keep the default theme's values. All or nothing: a wrong line
    /// is an error naming it, and nothing is read.
    ///
    /// ```
    /// use brightkiln::ui::{Theme, ThemeError};
    /// use brightkiln::Color;
    /// let text = "brightkiln theme 1\n# A light button\nbutton.normal.background = 220 222 230\nbutton.padding = 10\n";
    /// let t = Theme::from_text(text).unwrap();
    /// assert_eq!(t.button.normal.background, Color::new(220, 222, 230, 255));
    /// assert_eq!(t.button.padding.top, 10.0);
    /// assert_eq!(t.slider, Theme::default().slider); // left out: the default
    ///
    /// let bad = Theme::from_text("brightkiln theme 1\nbutton.text_px = 900\n");
    /// assert!(matches!(bad, Err(ThemeError::Parse { line: 2, .. })));
    /// ```
    pub fn from_text(text: &str) -> Result<Theme, ThemeError> {
        let err = |line: usize, message: String| ThemeError::Parse { line, message };
        let mut lines = text
            .lines()
            .enumerate()
            .map(|(i, l)| (i + 1, l.split('#').next().unwrap_or("").trim()))
            .filter(|(_, l)| !l.is_empty());
        match lines.next() {
            Some((_, l)) if l.split_whitespace().eq(HEADER.split_whitespace()) => {}
            Some((n, l)) => {
                let w: Vec<&str> = l.split_whitespace().collect();
                if w.len() == 3 && w[..2] == ["brightkiln", "theme"] {
                    return Err(err(n, format!("version {} is not supported (expected \"{HEADER}\")", w[2])));
                }
                return Err(err(n, format!("expected \"{HEADER}\"")));
            }
            None => return Err(err(1, format!("empty text (expected \"{HEADER}\")"))),
        }
        let mut theme = Theme::default();
        let mut seen: Vec<(String, usize)> = Vec::new();
        for (n, l) in lines {
            let Some((name, value)) = l.split_once('=') else {
                return Err(err(n, "expected \"name = value\"".into()));
            };
            let name = name.trim();
            if name.is_empty() || name.contains(char::is_whitespace) {
                return Err(err(n, format!("\"{name}\" is not a setting name")));
            }
            if let Some((_, first)) = seen.iter().find(|(s, _)| s == name) {
                return Err(err(n, format!("{name} is set twice (first on line {first})")));
            }
            let args: Vec<&str> = value.split_whitespace().collect();
            apply(&mut theme, name, &args).map_err(|m| err(n, m))?;
            if let Err(e) = theme.check() {
                return Err(err(n, format!("{name}: {e}")));
            }
            seen.push((name.to_string(), n));
        }
        Ok(theme)
    }

    /// Reads a theme from a text file (see [`from_text`](Self::from_text)).
    ///
    /// ```
    /// use brightkiln::ui::{Theme, ThemeError};
    /// let path = std::env::temp_dir().join(format!("brightkiln_doc_theme_load_{}.txt", std::process::id()));
    /// std::fs::write(&path, "brightkiln theme 1\nslider_length = 200\n").unwrap();
    /// assert_eq!(Theme::load(&path).unwrap().slider_length, 200.0);
    /// std::fs::remove_file(&path).unwrap();
    /// assert!(matches!(Theme::load(&path), Err(ThemeError::Io(_))));
    /// ```
    pub fn load(path: impl AsRef<Path>) -> Result<Theme, ThemeError> {
        let text = std::fs::read_to_string(path).map_err(|e| ThemeError::Io(e.to_string()))?;
        Self::from_text(&text)
    }

    /// Writes the theme to a text file (see [`to_text`](Self::to_text)).
    ///
    /// ```
    /// use brightkiln::ui::Theme;
    /// let path = std::env::temp_dir().join(format!("brightkiln_doc_theme_save_{}.txt", std::process::id()));
    /// let mut t = Theme::default();
    /// t.focus = brightkiln::Color::new(0, 200, 255, 255);
    /// t.save(&path).unwrap();
    /// assert_eq!(Theme::load(&path).unwrap(), t);
    /// std::fs::remove_file(&path).unwrap();
    /// ```
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ThemeError> {
        std::fs::write(path, self.to_text()).map_err(|e| ThemeError::Io(e.to_string()))
    }
}
