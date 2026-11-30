//! The menu scene the menu tests and goldens use: a menu bar (File, Edit, View) over a viewport with a context
//! menu, commands with shortcuts, checkable and radio commands, a submenu, a disabled item, separators and an icon.
#![allow(dead_code)]
use brightkiln::actions::Mods;
use brightkiln::keys::{BK_K_N, BK_K_O, BK_K_S, BK_K_Y, BK_K_Z};
use brightkiln::ui::{Chord, CommandCheck, CommandId, Platform, Scope, Size, Ui, WidgetId};
use brightkiln::{Color, Surface};

pub struct MenuScene {
    pub ui: Ui,
    pub bar: WidgetId,
    pub file: WidgetId,
    pub edit: WidgetId,
    pub view: WidgetId,
    pub zoom: WidgetId,
    pub context: WidgetId,
    pub canvas: WidgetId,
    pub new: CommandId,
    pub open: CommandId,
    pub save: CommandId,
    pub undo: CommandId,
    pub redo: CommandId,
    pub grid: CommandId,
    pub fit: CommandId,
    pub actual: CommandId,
    pub quit: CommandId,
}

/// The scene at `scale` on a `w` x `h` viewport, platform Other.
pub fn menu_scene(w: u32, h: u32, scale: f32) -> MenuScene {
    let mut ui = Ui::new(w, h);
    ui.set_scale(scale).unwrap();
    ui.set_platform(Platform::Other);
    let root = ui.root();
    let col = ui.add_column(root).unwrap();
    ui.set_size(col, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    let bar = ui.add_menu_bar(col).unwrap();
    ui.set_size(bar, Size::Fill(1.0), Size::Fit).unwrap();
    let mut icon = Surface::new(8, 8);
    icon.fill(Color::new(250, 200, 60, 255));
    let icon = ui.register_image(&icon).unwrap();
    let canvas_img = {
        let mut s = Surface::new(16, 16);
        s.fill(Color::new(60, 90, 80, 255));
        ui.register_image(&s).unwrap()
    };
    let canvas = ui.add_viewport(col, canvas_img).unwrap();
    ui.set_size(canvas, Size::Fill(1.0), Size::Fill(1.0)).unwrap();

    let new = ui.add_command(Some("file.new")).unwrap();
    let open = ui.add_command(Some("file.open")).unwrap();
    let save = ui.add_command(Some("file.save")).unwrap();
    let quit = ui.add_command(Some("file.quit")).unwrap();
    let undo = ui.add_command(Some("edit.undo")).unwrap();
    let redo = ui.add_command(Some("edit.redo")).unwrap();
    let grid = ui.add_command(Some("view.grid")).unwrap();
    let fit = ui.add_command(Some("view.fit")).unwrap();
    let actual = ui.add_command(Some("view.actual")).unwrap();
    ui.set_command_check(grid, CommandCheck::Check).unwrap();
    ui.set_command_checked(grid, true).unwrap();
    ui.set_command_check(fit, CommandCheck::Radio(1)).unwrap();
    ui.set_command_check(actual, CommandCheck::Radio(1)).unwrap();
    ui.set_command_checked(fit, true).unwrap();
    ui.set_command_enabled(redo, false).unwrap();
    ui.bind_shortcut(new, Chord::primary(BK_K_N, Mods::NONE), Scope::Global).unwrap();
    ui.bind_shortcut(open, Chord::primary(BK_K_O, Mods::NONE), Scope::Global).unwrap();
    ui.bind_shortcut(save, Chord::primary(BK_K_S, Mods::NONE), Scope::Global).unwrap();
    ui.bind_shortcut(undo, Chord::primary(BK_K_Z, Mods::NONE), Scope::Global).unwrap();
    ui.bind_shortcut(redo, Chord::primary(BK_K_Z, Mods::SHIFT), Scope::Global).unwrap();
    ui.bind_shortcut(redo, Chord::primary(BK_K_Y, Mods::NONE), Scope::Global).unwrap();

    let file = ui.add_menu(bar, "&File").unwrap();
    let it = ui.add_menu_item(file, "&New", Some(new)).unwrap();
    ui.set_menu_icon(it, Some(icon)).unwrap();
    ui.add_menu_item(file, "&Open...", Some(open)).unwrap();
    ui.add_menu_item(file, "&Save", Some(save)).unwrap();
    ui.add_menu_separator(file).unwrap();
    ui.add_menu_item(file, "&Quit", Some(quit)).unwrap();
    let edit = ui.add_menu(bar, "&Edit").unwrap();
    ui.add_menu_item(edit, "&Undo", Some(undo)).unwrap();
    ui.add_menu_item(edit, "&Redo", Some(redo)).unwrap();
    let view = ui.add_menu(bar, "&View").unwrap();
    ui.add_menu_item(view, "Show &grid", Some(grid)).unwrap();
    let zoom = ui.add_menu(view, "&Zoom").unwrap();
    ui.add_menu_item(zoom, "&Fit", Some(fit)).unwrap();
    ui.add_menu_item(zoom, "&Actual size", Some(actual)).unwrap();
    ui.add_menu_separator(view).unwrap();
    let off = ui.add_menu_item(view, "Rulers", None).unwrap();
    ui.set_enabled(off, false).unwrap();

    let context = ui.add_menu(col, "Canvas").unwrap();
    ui.add_menu_item(context, "&Undo", Some(undo)).unwrap();
    ui.add_menu_separator(context).unwrap();
    ui.add_menu_item(context, "Show &grid", Some(grid)).unwrap();
    ui.set_context_menu(canvas, Some(context)).unwrap();
    MenuScene { ui, bar, file, edit, view, zoom, context, canvas, new, open, save, undo, redo, grid, fit, actual, quit }
}

/// Draw the UI over a dark background.
pub fn shot(ui: &mut Ui) -> Surface {
    let (w, h) = ui.viewport();
    let mut s = Surface::new(w, h);
    s.fill(Color::new(16, 18, 26, 255));
    ui.draw(&mut s);
    s
}
