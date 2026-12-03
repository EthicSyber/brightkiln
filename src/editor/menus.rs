//! The app's commands, menus and shortcuts (0.34 5a2): the app's own commands, bound everywhere, beside the
//! tools' ([`Tools::install`](crate::imaging::doc::tools::Tools::install), bound in the document area).

use super::canvas::TOOLBOX;
use super::MAX_RECENT;
use crate::imaging::doc::tools::Tools;
use crate::ui::{Chord, CommandCheck, CommandId, Scope, Ui, UiError, WidgetId};
use std::path::PathBuf;

/// The app's commands and their default shortcuts (`primary` is Cmd on the Mac, Ctrl elsewhere).
pub(super) const APP_COMMANDS: &[(&str, &str)] = &[
    ("file.new", "primary+n"),
    ("file.open", "primary+o"),
    ("file.save", "primary+s"),
    ("file.save_as", "primary+shift+s"),
    ("file.export", "primary+shift+e"),
    ("file.close", "primary+w"),
    ("file.recent_clear", ""),
    ("app.quit", "primary+q"),
    ("window.next", "ctrl+tab"),
    ("window.previous", "ctrl+shift+tab"),
    ("view.rulers", "primary+r"),
    ("view.snap", "primary+shift+semicolon"),
    ("view.clear_guides", ""),
    ("view.units_pixels", ""),
    ("view.units_inches", ""),
    ("view.units_centimeters", ""),
    ("view.units_millimeters", ""),
];

/// Tools' commands that also get a shortcut everywhere (undo and redo with the focus in a panel, say).
const GLOBAL_TOOL_SHORTCUTS: &[(&str, &str)] = &[("edit.undo", "primary+z"), ("edit.redo", "primary+shift+z")];

/// What the menus need to keep.
pub(super) struct Menus {
    /// Commands that need an active document.
    with_doc: Vec<CommandId>,
    undo: CommandId,
    redo: CommandId,
    next: CommandId,
    previous: CommandId,
    /// Open Recent: its items and their commands, the "no recent files" row, Clear Recent.
    recent: Vec<(WidgetId, CommandId)>,
    recent_none: WidgetId,
    recent_clear: CommandId,
    /// The states last set, so a frame changes nothing when nothing changed.
    last: Option<(bool, bool, bool, bool)>,
}

fn command(ui: &mut Ui, name: &str) -> Result<CommandId, UiError> {
    match ui.command(name) {
        Some(c) => Ok(c),
        None => ui.add_command(Some(name)),
    }
}

/// Menu text for a file's name (`&` doubled, so it is no mnemonic).
pub(super) fn item_text(path: &std::path::Path) -> String {
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    name.replace('&', "&&")
}

impl Menus {
    /// Makes the app's commands (bound globally) and the menus: File, Edit, View and Window.
    pub(super) fn new(ui: &mut Ui, bar: WidgetId) -> Result<Menus, UiError> {
        for &(name, keys) in APP_COMMANDS.iter().chain(GLOBAL_TOOL_SHORTCUTS) {
            let c = command(ui, name)?;
            if !keys.is_empty() {
                let chord = Chord::parse(keys).map_err(UiError::Shortcut)?;
                if !ui.shortcuts(c)?.iter().any(|&(k, s)| k == chord && s == Scope::Global) {
                    ui.bind_shortcut(c, chord, Scope::Global)?;
                }
            }
        }
        let c = |ui: &Ui, n: &str| ui.command(n).ok_or(UiError::InvalidValue("a command the app made is gone"));

        let file = ui.add_menu(bar, "&File")?;
        ui.add_menu_item(file, "&New...", Some(c(ui, "file.new")?))?;
        ui.add_menu_item(file, "&Open...", Some(c(ui, "file.open")?))?;
        let recent_menu = ui.add_menu(file, "Open &Recent")?;
        let mut recent = Vec::with_capacity(MAX_RECENT);
        for _ in 0..MAX_RECENT {
            let item = ui.add_menu_item(recent_menu, "", None)?;
            let cmd = ui.menu_item_command(item).ok_or(UiError::WrongKind)?;
            ui.set_visible(item, false)?;
            recent.push((item, cmd));
        }
        let recent_none = ui.add_menu_item(recent_menu, "No recent files", None)?;
        let none_cmd = ui.menu_item_command(recent_none).ok_or(UiError::WrongKind)?;
        ui.set_command_enabled(none_cmd, false)?;
        ui.add_menu_separator(recent_menu)?;
        let recent_clear = c(ui, "file.recent_clear")?;
        ui.add_menu_item(recent_menu, "&Clear Recent", Some(recent_clear))?;
        ui.add_menu_separator(file)?;
        ui.add_menu_item(file, "&Save", Some(c(ui, "file.save")?))?;
        ui.add_menu_item(file, "Save &As...", Some(c(ui, "file.save_as")?))?;
        ui.add_menu_item(file, "&Export...", Some(c(ui, "file.export")?))?;
        ui.add_menu_separator(file)?;
        ui.add_menu_item(file, "&Close", Some(c(ui, "file.close")?))?;
        ui.add_menu_separator(file)?;
        ui.add_menu_item(file, "&Quit", Some(c(ui, "app.quit")?))?;

        let items = |ui: &mut Ui, menu: WidgetId, list: &[(&str, &str)]| -> Result<(), UiError> {
            for &(text, name) in list {
                if name.is_empty() {
                    ui.add_menu_separator(menu)?;
                } else {
                    let cmd = c(ui, name)?;
                    ui.add_menu_item(menu, text, Some(cmd))?;
                }
            }
            Ok(())
        };
        let edit = ui.add_menu(bar, "&Edit")?;
        items(
            ui,
            edit,
            &[
                ("&Undo", "edit.undo"),
                ("&Redo", "edit.redo"),
                ("", ""),
                ("Free &Transform", "edit.free_transform"),
                ("Paint on &Mask", "edit.paint_mask"),
            ],
        )?;
        let select = ui.add_menu(bar, "&Select")?;
        items(ui, select, &[("&All", "select.all"), ("&None", "select.none"), ("&Invert", "select.invert")])?;

        let view = ui.add_menu(bar, "&View")?;
        items(
            ui,
            view,
            &[
                ("Zoom &In", "view.zoom_in"),
                ("Zoom &Out", "view.zoom_out"),
                ("&Fit on Screen", "view.fit"),
                ("&Actual Size", "view.actual_size"),
                ("", ""),
                ("&Reset Rotation", "view.reset_rotation"),
                ("Fl&ip", "view.flip"),
                ("", ""),
                ("R&ulers", "view.rulers"),
            ],
        )?;
        let units = ui.add_menu(view, "Ruler U&nits")?;
        items(
            ui,
            units,
            &[
                ("&Pixels", "view.units_pixels"),
                ("&Inches", "view.units_inches"),
                ("&Centimeters", "view.units_centimeters"),
                ("&Millimeters", "view.units_millimeters"),
            ],
        )?;
        items(ui, view, &[("&Snap", "view.snap"), ("&Clear Guides", "view.clear_guides")])?;
        for n in ["view.rulers", "view.snap"] {
            ui.set_command_check(c(ui, n)?, CommandCheck::Check)?;
        }
        for n in ["pixels", "inches", "centimeters", "millimeters"] {
            ui.set_command_check(c(ui, &format!("view.units_{n}"))?, CommandCheck::Radio(2))?;
        }

        let tools = ui.add_menu(bar, "&Tools")?;
        for (tool, label) in TOOLBOX {
            let cmd = c(ui, &format!("tool.{}", tool.name()))?;
            ui.set_command_check(cmd, CommandCheck::Radio(1))?;
            ui.add_menu_item(tools, label, Some(cmd))?;
        }
        items(
            ui,
            tools,
            &[
                ("", ""),
                ("Marquee &Shape", "tool.marquee_shape"),
                ("Lasso &Mode", "tool.lasso_mode"),
                ("", ""),
                ("Brush S&maller", "brush.smaller"),
                ("Brush &Larger", "brush.larger"),
                ("Brush So&fter", "brush.softer"),
                ("Brush &Harder", "brush.harder"),
                ("", ""),
                ("S&wap Colours", "color.swap"),
                ("&Default Colours", "color.reset"),
            ],
        )?;

        let window = ui.add_menu(bar, "&Window")?;
        let next = c(ui, "window.next")?;
        let previous = c(ui, "window.previous")?;
        ui.add_menu_item(window, "&Next Document", Some(next))?;
        ui.add_menu_item(window, "&Previous Document", Some(previous))?;

        let mut with_doc = Vec::new();
        for n in ["file.save", "file.save_as", "file.export", "file.close", "view.clear_guides"] {
            with_doc.push(c(ui, n)?);
        }
        for (n, _) in Tools::commands() {
            if n != "edit.undo" && n != "edit.redo" {
                with_doc.push(c(ui, n)?);
            }
        }
        Ok(Menus {
            with_doc,
            undo: c(ui, "edit.undo")?,
            redo: c(ui, "edit.redo")?,
            next,
            previous,
            recent,
            recent_none,
            recent_clear,
            last: None,
        })
    }

    /// Enables the commands by what is open: an active document, its undo and redo, several documents.
    pub(super) fn enable(&mut self, ui: &mut Ui, doc: bool, undo: bool, redo: bool, several: bool) {
        let now = (doc, undo, redo, several);
        if self.last == Some(now) {
            return;
        }
        self.last = Some(now);
        for &c in &self.with_doc {
            let _ = ui.set_command_enabled(c, doc);
        }
        let _ = ui.set_command_enabled(self.undo, undo);
        let _ = ui.set_command_enabled(self.redo, redo);
        let _ = ui.set_command_enabled(self.next, several);
        let _ = ui.set_command_enabled(self.previous, several);
    }

    /// Shows the recent files in Open Recent, newest first.
    pub(super) fn set_recent(&mut self, ui: &mut Ui, files: &[PathBuf]) -> Result<(), UiError> {
        for (i, &(item, _)) in self.recent.iter().enumerate() {
            match files.get(i) {
                Some(p) => {
                    ui.set_text(item, &item_text(p))?;
                    ui.set_visible(item, true)?;
                }
                None => ui.set_visible(item, false)?,
            }
        }
        ui.set_visible(self.recent_none, files.is_empty())?;
        ui.set_command_enabled(self.recent_clear, !files.is_empty())?;
        Ok(())
    }

    /// The recent file a command opens (its index), if it is one of Open Recent's.
    pub(super) fn recent_index(&self, c: CommandId) -> Option<usize> {
        self.recent.iter().position(|&(_, rc)| rc == c)
    }
}
