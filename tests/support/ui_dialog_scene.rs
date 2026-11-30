//! The dialog scene the dialog tests and goldens use: a main panel (a button, a text input, a long scroll box) under
//! a menu bar, and a settings dialog (a label, a text input with a context menu, a checkbox, OK and Cancel) with a
//! shortcut of its own; a global shortcut too.
#![allow(dead_code)]
use brightkiln::actions::Mods;
use brightkiln::keys::{BK_K_D, BK_K_S};
use brightkiln::ui::{Chord, CommandId, Platform, Scope, Size, Ui, WidgetId};
use brightkiln::{Color, Surface};

pub struct DialogScene {
    pub ui: Ui,
    pub bar: WidgetId,
    pub file: WidgetId,
    pub save_button: WidgetId,
    pub name: WidgetId,
    pub list: WidgetId,
    pub dialog: WidgetId,
    pub body: WidgetId,
    pub field: WidgetId,
    pub check: WidgetId,
    pub ok: WidgetId,
    pub cancel: WidgetId,
    pub field_menu: WidgetId,
    pub save: CommandId,
    pub defaults: CommandId,
}

/// The scene at `scale` on a `w` x `h` viewport, platform Other; the dialog is closed.
pub fn dialog_scene(w: u32, h: u32, scale: f32) -> DialogScene {
    let mut ui = Ui::new(w, h);
    ui.set_scale(scale).unwrap();
    ui.set_platform(Platform::Other);
    let col = ui.add_column(ui.root()).unwrap();
    ui.set_size(col, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let bar = ui.add_menu_bar(col).unwrap();
    ui.set_size(bar, Size::Fill(1.0), Size::Fit).unwrap();
    let save = ui.add_command(Some("file.save")).unwrap();
    let defaults = ui.add_command(Some("dialog.defaults")).unwrap();
    let file = ui.add_menu(bar, "&File").unwrap();
    ui.add_menu_item(file, "&Save", Some(save)).unwrap();
    let row = ui.add_row(col).unwrap();
    let save_button = ui.add_button(row, "Save").unwrap();
    let name = ui.add_text_input(row, "untitled").unwrap();
    let list = ui.add_scroll(col).unwrap();
    ui.set_size(list, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    for i in 0..40 {
        ui.add_label(list, &format!("Line {i}")).unwrap();
    }

    let dialog = ui.add_dialog("Settings").unwrap();
    let body = ui.dialog_body(dialog).unwrap();
    ui.add_label(body, "Name of the layer:").unwrap();
    let field = ui.add_text_input(body, "Layer 1").unwrap();
    let check = ui.add_checkbox(body, "Visible", true).unwrap();
    let ok = ui.add_dialog_button(dialog, "OK", 1).unwrap();
    let cancel = ui.add_dialog_button(dialog, "Cancel", 2).unwrap();
    ui.set_dialog_default(dialog, Some(ok)).unwrap();
    ui.set_dialog_cancel(dialog, Some(2)).unwrap();
    let field_menu = ui.add_menu(body, "Field").unwrap();
    ui.add_menu_item(field_menu, "&Defaults", Some(defaults)).unwrap();
    ui.set_context_menu(field, Some(field_menu)).unwrap();
    ui.bind_shortcut(save, Chord::primary(BK_K_S, Mods::NONE), Scope::Global).unwrap();
    ui.bind_shortcut(defaults, Chord::primary(BK_K_D, Mods::NONE), Scope::Widget(dialog)).unwrap();
    DialogScene {
        ui,
        bar,
        file,
        save_button,
        name,
        list,
        dialog,
        body,
        field,
        check,
        ok,
        cancel,
        field_menu,
        save,
        defaults,
    }
}

/// Draw the UI over a dark background.
pub fn shot(ui: &mut Ui) -> Surface {
    let (w, h) = ui.viewport();
    let mut s = Surface::new(w, h);
    s.fill(Color::new(16, 18, 26, 255));
    ui.draw(&mut s);
    s
}
