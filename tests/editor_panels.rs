//! The editor app's panels (0.34): layers, history, colours, navigator and info, and the layer commands.

use brightkiln::editor::{App, AppOptions, DocId};
use brightkiln::imaging::composite::BlendMode;
use brightkiln::imaging::doc::{Content, Document, Layer, LayerId, SelectOp};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::keys::{BK_K_DOWN, BK_K_RETURN};
use brightkiln::ui::{Platform, UiEventKind, WidgetId};
use brightkiln::Rect;
use std::path::PathBuf;

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bk_editor_panels_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn options() -> AppOptions {
    AppOptions {
        width: 1280,
        height: 800,
        platform: Platform::Other,
        threads: 2,
        system_places: Some(Vec::new()),
        ..Default::default()
    }
}

fn px(w: u32, h: u32, c: [f32; 4]) -> Raster {
    let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
    r.fill(c);
    r
}

/// An app with a 200 x 100 document of a white background and a red square.
fn app() -> (App, DocId) {
    let mut a = App::new(options()).unwrap();
    let mut d = Document::new(200, 100, Depth::U8).unwrap();
    d.push(Layer::pixels("Background", px(200, 100, [1.0, 1.0, 1.0, 1.0]))).unwrap();
    d.push(Layer::pixels_at("Red", px(40, 40, [1.0, 0.0, 0.0, 1.0]), 20, 20)).unwrap();
    let id = a.add_document(d, "doc").unwrap();
    frames(&mut a, 4);
    (a, id)
}

thread_local! {
    static CLOCK: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn frames(a: &mut App, n: usize) {
    for _ in 0..n {
        let t = CLOCK.with(|c| {
            let v = c.get() + 0.5;
            c.set(v);
            v
        });
        a.frame(t);
    }
}

fn w(a: &App, name: &str) -> WidgetId {
    a.widget_named(name).unwrap_or_else(|| panic!("no widget {name}"))
}

fn rect(a: &App, name: &str) -> Rect {
    a.ui().rect(w(a, name)).unwrap_or_else(|| panic!("{name} not laid out"))
}

fn click_at(a: &mut App, x: i32, y: i32) {
    a.pointer_moved(x, y);
    a.pointer_button(1, true, x, y);
    a.pointer_button(1, false, x, y);
    frames(a, 1);
}

fn click(a: &mut App, name: &str) {
    let r = rect(a, name);
    click_at(a, r.x + r.w / 2, r.y + r.h / 2);
}

/// Shows a panel (selects its tab).
fn show(a: &mut App, panel: &str) {
    let p = w(a, &format!("panel.{panel}"));
    a.ui_mut().select_tab(p).unwrap();
    frames(a, 2);
}

fn names(a: &App, id: DocId) -> Vec<String> {
    let d = a.history(id).unwrap().document();
    d.layers().iter().rev().map(|l| l.name.clone()).collect()
}

fn target(a: &App, id: DocId) -> LayerId {
    a.tools(id).unwrap().layer().unwrap()
}

fn layer_by_name(a: &App, id: DocId, name: &str) -> LayerId {
    let d = a.history(id).unwrap().document();
    d.ids().into_iter().find(|l| d.layer(*l).unwrap().name == name).unwrap()
}

/// A point on the row with this key of a list or tree (its first pixels down, the middle across).
fn row_point(a: &mut App, view: WidgetId, key: u64) -> (i32, i32) {
    frames(a, 1);
    let r = a.ui().rect(view).unwrap();
    for y in r.y..r.y + r.h {
        if a.ui().view_row_at_point(view, r.x + r.w / 2, y) == Some(key) {
            return (r.x + r.w / 2, y + 4);
        }
    }
    panic!("row {key} not found");
}

/// A point on the tree's row at shown position `i` (top first).
fn tree_row(a: &mut App, i: usize) -> (i32, i32) {
    let tree = w(a, "layers.tree");
    frames(a, 1);
    let key = a.ui_mut().view_row_at(tree, i).unwrap();
    row_point(a, tree, key)
}

/// The open dialogs' texts, closing them.
fn messages(a: &mut App) -> Vec<String> {
    let mut out = Vec::new();
    for d in a.ui().dialogs() {
        let body = a.ui().dialog_body(d).unwrap();
        let mut t = vec![a.ui().text(d).unwrap_or("").to_string()];
        for &c in a.ui().children(body).unwrap_or(&[]) {
            if let Some(s) = a.ui().text(c) {
                t.push(s.to_string());
            }
        }
        out.push(t.join(" | "));
    }
    for d in a.ui().dialogs() {
        a.ui_mut().close_dialog(d, 2).unwrap();
    }
    frames(a, 1);
    out
}

#[test]
fn the_panels_are_in_the_default_layout_and_named() {
    let (a, _) = app();
    for p in ["layers", "history", "colors", "navigator", "info", "tools", "documents"] {
        assert!(a.widget_named(&format!("panel.{p}")).is_some(), "{p}");
    }
    let layout = a.ui().dock_layout_text(a.parts().dock).unwrap();
    for p in ["layers", "history", "colors", "navigator", "info"] {
        assert!(layout.contains(p), "{layout}");
    }
    let names = a.widget_names();
    assert!(names.contains(&"layers.tree".to_string()) && names.contains(&"tools.brush".to_string()));
    for n in names {
        assert!(a.widget_named(&n).is_some(), "{n}");
    }
    assert!(a.widget_named("nothing").is_none());
}

#[test]
fn a_layout_saved_before_the_panels_gives_the_default_with_a_note() {
    let dir = temp("layout");
    std::fs::write(
        dir.join("layout.txt"),
        "brightkiln dock 1\nsplit horizontal\n  1 tabs *tools\n  10 tabs *documents\n",
    )
    .unwrap();
    let mut a = App::new(AppOptions { settings: Some(dir.clone()), ..options() }).unwrap();
    let notes = a.take_notes();
    assert!(notes.iter().any(|n| n.contains("layers") && n.contains("default layout")), "{notes:?}");
    let layout = a.ui().dock_layout_text(a.parts().dock).unwrap();
    assert!(layout.contains("navigator"), "{layout}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_tree_shows_the_layers_top_first_and_its_cursor_is_the_target() {
    let (mut a, id) = app();
    let tree = w(&a, "layers.tree");
    assert_eq!(a.ui_mut().view_row_count(tree), Some(2));
    let top = a.ui_mut().view_row_at(tree, 0).unwrap();
    assert_eq!(LayerId::from_u64(top), layer_by_name(&a, id, "Red"));
    assert_eq!(target(&a, id), layer_by_name(&a, id, "Red"));
    // a click on the background's row makes it the target
    let (x, y) = tree_row(&mut a, 1);
    click_at(&mut a, x, y);
    assert_eq!(target(&a, id), layer_by_name(&a, id, "Background"));
    // the tools' target moving elsewhere moves the cursor
    let red = layer_by_name(&a, id, "Red");
    a.run_command("layer.new").unwrap();
    frames(&mut a, 2);
    assert_eq!(names(&a, id), ["Red", "Layer 1", "Background"]);
    let t = target(&a, id);
    assert_eq!(a.ui_mut().view_cursor(tree), Some(t.get()));
    assert_ne!(t, red);
}

#[test]
fn rows_toggle_visibility_and_move_by_dragging() {
    let (mut a, id) = app();
    let tree = w(&a, "layers.tree");
    let red = layer_by_name(&a, id, "Red");
    let _ = UiEventKind::Changed;
    // the row's check box: after the expander's room, about 26 to 44 pixels in with the default theme
    let (_, y) = tree_row(&mut a, 0);
    let r = a.ui().rect(tree).unwrap();
    click_at(&mut a, r.x + 35, y);
    assert!(!a.history(id).unwrap().document().layer(red).unwrap().visible, "the check box hides the layer");
    assert_eq!(a.history(id).unwrap().undo_name(), Some("layer visibility"));
    a.run_command("edit.undo").unwrap();
    frames(&mut a, 2);
    // drag Red below Background
    let (x0, y0) = tree_row(&mut a, 0);
    let (_, y1) = tree_row(&mut a, 1);
    let h = y1 - y0;
    a.pointer_moved(x0, y0);
    a.pointer_button(1, true, x0, y0);
    a.pointer_moved(x0, y0 + 10);
    a.pointer_moved(x0, y1 + h / 2);
    a.pointer_button(1, false, x0, y1 + h / 2);
    frames(&mut a, 2);
    assert_eq!(names(&a, id), ["Background", "Red"]);
    assert_eq!(a.ui_mut().view_row_at(tree, 1), Some(red.get()));
}

#[test]
fn layers_move_into_groups_by_dragging() {
    let (mut a, id) = app();
    let bg = layer_by_name(&a, id, "Background");
    a.run_command("layer.new_group").unwrap();
    frames(&mut a, 2);
    assert_eq!(names(&a, id), ["Group 1", "Red", "Background"]);
    let g = layer_by_name(&a, id, "Group 1");
    // Background onto the middle of the group's row
    let (x, y0) = tree_row(&mut a, 0);
    let (_, y2) = tree_row(&mut a, 2);
    let (_, y1) = tree_row(&mut a, 1);
    let h = y1 - y0;
    let mid = y0 - 4 + h / 2;
    a.pointer_moved(x, y2);
    a.pointer_button(1, true, x, y2);
    a.pointer_moved(x, y2 - 10);
    a.pointer_moved(x, mid);
    a.pointer_button(1, false, x, mid);
    frames(&mut a, 2);
    let doc = a.history(id).unwrap().document();
    assert_eq!(doc.location(bg), Some((Some(g), 0)));
}

#[test]
fn the_controls_set_blend_opacity_lock_clip_and_pass_through() {
    let (mut a, id) = app();
    let red = layer_by_name(&a, id, "Red");
    let layer = |a: &App| a.history(id).unwrap().document().layer(red).unwrap().clone();
    // the opacity field
    let t = w(&a, "layers.opacity_text");
    click(&mut a, "layers.opacity_text");
    a.ui_mut().set_text(t, "40").unwrap();
    a.key(BK_K_RETURN, true, false, Default::default());
    a.key(BK_K_RETURN, false, false, Default::default());
    frames(&mut a, 2);
    assert!((layer(&a).opacity - 0.4).abs() < 1e-6);
    assert_eq!(a.ui().value(w(&a, "layers.opacity")), Some(40.0));
    // the blend button opens a menu of modes
    click(&mut a, "layers.blend");
    assert!(!a.ui().open_menus().is_empty(), "the blend menu");
    // Down to the first mode, Down to Multiply, Enter
    for k in [BK_K_DOWN, BK_K_DOWN, BK_K_RETURN] {
        a.key(k, true, false, Default::default());
        a.key(k, false, false, Default::default());
    }
    frames(&mut a, 2);
    assert_eq!(layer(&a).blend, BlendMode::Multiply);
    assert_eq!(a.ui().text(w(&a, "layers.blend")), Some("Multiply"));
    // lock and clip
    click(&mut a, "layers.lock");
    click(&mut a, "layers.clip");
    assert!(layer(&a).locked && layer(&a).clip);
    let steps: Vec<String> = a.history(id).unwrap().steps().into_iter().map(|s| s.name).collect();
    assert_eq!(steps, ["layer opacity", "blend mode", "layer lock", "clipping"]);
    // pass through is for groups only
    assert!(!a.ui().is_enabled(w(&a, "layers.pass_through")));
    a.run_command("layer.new_group").unwrap();
    frames(&mut a, 2);
    assert!(a.ui().is_enabled(w(&a, "layers.pass_through")));
    assert_eq!(a.ui().checked(w(&a, "layers.pass_through")), Some(true));
    click(&mut a, "layers.pass_through");
    let g = target(&a, id);
    let doc = a.history(id).unwrap().document();
    assert!(matches!(doc.layer(g).unwrap().content, Content::Group { pass_through: false, .. }));
}

#[test]
fn buttons_and_commands_make_group_merge_and_delete_layers() {
    let (mut a, id) = app();
    click(&mut a, "layers.new");
    assert_eq!(names(&a, id), ["Layer 1", "Red", "Background"]);
    // choose Layer 1 and Red, group them
    let tree = w(&a, "layers.tree");
    let l1 = layer_by_name(&a, id, "Layer 1");
    let red = layer_by_name(&a, id, "Red");
    a.ui_mut().set_selection(tree, &[l1.get(), red.get()]).unwrap();
    click(&mut a, "layers.group");
    assert_eq!(names(&a, id), ["Group 1", "Background"]);
    let g = target(&a, id);
    assert_eq!(a.history(id).unwrap().document().layer(g).unwrap().children().len(), 2);
    a.run_command("layer.ungroup").unwrap();
    frames(&mut a, 2);
    assert_eq!(names(&a, id), ["Layer 1", "Red", "Background"]);
    // merge down from Red
    a.ui_mut().set_selection(tree, &[]).unwrap();
    a.history_mut(id).unwrap();
    let mut chosen = false;
    for i in 0..3 {
        if a.ui_mut().view_row_at(tree, i) == Some(red.get()) {
            let (x, y) = tree_row(&mut a, i);
            click_at(&mut a, x, y);
            chosen = true;
        }
    }
    assert!(chosen);
    assert_eq!(target(&a, id), red);
    a.run_command("layer.merge_down").unwrap();
    frames(&mut a, 2);
    assert_eq!(names(&a, id), ["Layer 1", "Background"]);
    // duplicate, then delete
    a.run_command("layer.duplicate").unwrap();
    frames(&mut a, 2);
    assert_eq!(names(&a, id), ["Layer 1", "Background", "Background"]);
    click(&mut a, "layers.delete");
    assert_eq!(names(&a, id), ["Layer 1", "Background"]);
    // merging one layer is refused with a message
    a.run_command("layer.merge").unwrap_err();
    a.run_command("layer.flatten").unwrap();
    frames(&mut a, 2);
    assert_eq!(names(&a, id), ["Background"]);
    let _ = messages(&mut a);
}

#[test]
fn masks_come_from_the_selection_or_reveal_and_apply() {
    let (mut a, id) = app();
    let red = layer_by_name(&a, id, "Red");
    // without a selection, Mask reveals all
    click(&mut a, "layers.mask");
    let m = a.history(id).unwrap().document().layer(red).unwrap().mask.clone().unwrap();
    assert!(m.reveal_outside && m.enabled);
    a.run_command("layer.mask_toggle").unwrap();
    assert!(!a.history(id).unwrap().document().layer(red).unwrap().mask.as_ref().unwrap().enabled);
    a.run_command("layer.mask_delete").unwrap();
    assert!(a.history(id).unwrap().document().layer(red).unwrap().mask.is_none());
    // with one, from the selection; applying it cuts the layer
    let sel = SelectOp::Rect { x: 20.0, y: 20.0, w: 10.0, h: 40.0, antialias: false };
    a.history_mut(id).unwrap().select(sel, Default::default()).unwrap();
    frames(&mut a, 1);
    a.run_command("layer.mask_add").unwrap();
    a.run_command("layer.mask_apply").unwrap();
    frames(&mut a, 2);
    let doc = a.history(id).unwrap().document();
    let l = doc.layer(red).unwrap();
    assert!(l.mask.is_none());
    assert_eq!(doc.pick(25, 30, 0, brightkiln::imaging::doc::Sample::Layer(red)).unwrap()[3], 1.0);
    assert_eq!(doc.pick(45, 30, 0, brightkiln::imaging::doc::Sample::Layer(red)).unwrap()[3], 0.0);
    assert_eq!(a.history(id).unwrap().undo_name(), Some("apply mask"));
}

#[test]
fn adjustment_layers_come_from_the_adjust_menu() {
    let (mut a, id) = app();
    click(&mut a, "layers.adjust");
    assert!(!a.ui().open_menus().is_empty());
    a.ui_mut().close_menus();
    for name in [
        "brightness_contrast",
        "levels",
        "curves",
        "exposure",
        "gamma",
        "hsl",
        "vibrance",
        "color_balance",
        "white_balance",
        "greyscale",
        "channel_mixer",
        "invert",
        "posterize",
        "threshold",
    ] {
        assert!(a.run_command(&format!("layer.adjustment.{name}")).unwrap(), "{name}");
        // its dialog: OK keeps the layer (Cancel would remove it)
        let d = a.ui().dialogs().last().copied().expect("the adjustment's dialog");
        a.ui_mut().close_dialog(d, 1).unwrap();
        frames(&mut a, 1);
        let t = target(&a, id);
        let doc = a.history(id).unwrap().document();
        assert!(matches!(doc.layer(t).unwrap().content, Content::Adjustment(_)), "{name}");
    }
}

#[test]
fn renaming_a_layer_asks_for_its_name() {
    let (mut a, id) = app();
    a.run_command("layer.rename").unwrap();
    frames(&mut a, 1);
    let d = a.ui().dialogs().last().copied().expect("the name dialog");
    let field = a.ui().focused().unwrap();
    a.ui_mut().set_text(field, "Square").unwrap();
    a.ui_mut().close_dialog(d, 1).unwrap();
    frames(&mut a, 2);
    assert_eq!(names(&a, id), ["Square", "Background"]);
    assert_eq!(a.history(id).unwrap().undo_name(), Some("rename layer"));
}

#[test]
fn the_history_list_goes_back_and_forth() {
    let (mut a, id) = app();
    show(&mut a, "history");
    for _ in 0..3 {
        a.run_command("layer.new").unwrap();
    }
    frames(&mut a, 2);
    let list = w(&a, "history.list");
    assert_eq!(a.ui_mut().view_row_count(list), Some(4));
    assert_eq!(a.ui().selection(list), Some(vec![3]));
    // click "Start"
    let (x, y) = row_point(&mut a, list, 0);
    click_at(&mut a, x, y);
    assert_eq!(a.history(id).unwrap().undo_count(), 0);
    assert_eq!(names(&a, id), ["Red", "Background"]);
    // the last step again
    let (x, y) = row_point(&mut a, list, 3);
    click_at(&mut a, x, y);
    assert_eq!(a.history(id).unwrap().undo_count(), 3);
}

#[test]
fn the_colour_panel_picks_swaps_and_resets() {
    let (mut a, id) = app();
    show(&mut a, "colors");
    click(&mut a, "colors.foreground");
    let d = a.ui().dialogs().last().copied().expect("a colour dialog");
    let p = a.ui().dialog_color_picker(d).unwrap();
    a.ui_mut().set_color_picker_value(p, [0, 128, 255, 255]).unwrap();
    a.ui_mut().close_dialog(d, 1).unwrap();
    frames(&mut a, 2);
    assert!(a.ui().dialogs().is_empty());
    let fg = a.tools(id).unwrap().foreground();
    assert_eq!(fg.map(|v| (v * 255.0).round() as u8), [0, 128, 255, 255]);
    click(&mut a, "colors.swap");
    assert_eq!(a.tools(id).unwrap().background(), fg);
    click(&mut a, "colors.default");
    assert_eq!(a.tools(id).unwrap().foreground(), [0.0, 0.0, 0.0, 1.0]);
    // a cancelled dialog changes nothing
    click(&mut a, "colors.background");
    let d = a.ui().dialogs().last().copied().unwrap();
    a.ui_mut().close_dialog(d, 2).unwrap();
    frames(&mut a, 2);
    assert_eq!(a.tools(id).unwrap().background(), [1.0, 1.0, 1.0, 1.0]);
    // Pick: the next press on the canvas samples the foreground (the red square), and the tool stays as it was
    let tool = a.tools(id).unwrap().tool();
    click(&mut a, "colors.pick");
    let (x, y) = a.canvas_to_window(id, 40.0, 40.0).unwrap();
    click_at(&mut a, x, y);
    frames(&mut a, 2);
    assert_eq!(a.tools(id).unwrap().foreground(), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(a.tools(id).unwrap().tool(), tool);
    assert_eq!(names(&a, id), ["Red", "Background"], "nothing painted");
}

#[test]
fn the_navigator_pans_and_zooms_the_view() {
    let (mut a, id) = app();
    show(&mut a, "navigator");
    a.run_command("view.actual_size").unwrap();
    for _ in 0..3 {
        a.run_command("view.zoom_in").unwrap();
    }
    frames(&mut a, 2);
    let z = a.view(id).unwrap().zoom();
    assert!(z > 2.0);
    // a press near the picture's left edge shows the canvas's left part
    let r = rect(&a, "navigator.picture");
    let o0 = a.view(id).unwrap().origin();
    click_at(&mut a, r.x + r.w / 2 - r.w / 4, r.y + r.h / 2);
    let o1 = a.view(id).unwrap().origin();
    assert!(o1.0 > o0.0, "{o0:?} {o1:?}");
    // the slider sets the zoom (log2)
    let s = w(&a, "navigator.zoom");
    assert!((a.ui().value(s).unwrap() as f64 - z.log2()).abs() < 1e-3);
    a.ui_mut().set_value(s, 0.0).unwrap();
    a.ui_mut().set_value(s, 0.0).unwrap();
    // the slider queues Changed only from the user: drive the change as the app would
    let r = rect(&a, "navigator.zoom");
    click_at(&mut a, r.x + r.w / 2, r.y + r.h / 2);
    assert!((a.view(id).unwrap().zoom() - 1.0).abs() < 0.2, "{}", a.view(id).unwrap().zoom());
    assert!(a.ui().text(w(&a, "navigator.percent")).unwrap().ends_with('%'));
}

#[test]
fn the_info_panel_shows_the_pointer_colour_and_selection() {
    let (mut a, id) = app();
    show(&mut a, "info");
    let (_, vp) = a.document_widgets(id).unwrap();
    let r = a.ui().rect(vp).unwrap();
    // over the red square's middle: canvas (40, 40)
    let v = a.view(id).unwrap();
    let (sx, sy) = v.to_screen(40.5, 40.5);
    let s = a.ui().scale() as f64;
    let (x, y) = (r.x + (sx * s) as i32, r.y + (sy * s) as i32);
    a.pointer_moved(x, y);
    frames(&mut a, 1);
    let pos = a.ui().text(w(&a, "info.position")).unwrap().to_string();
    assert!(pos.starts_with("X 40") && pos.contains("Y 40") && pos.ends_with("px"), "{pos}");
    assert_eq!(a.ui().text(w(&a, "info.color")), Some("R 255 G 0 B 0 A 255"));
    assert_eq!(a.ui().text(w(&a, "info.selection")), Some("Canvas 200 x 100 px"));
    let sel = SelectOp::Rect { x: 0.0, y: 0.0, w: 50.0, h: 25.0, antialias: false };
    a.history_mut(id).unwrap().select(sel, Default::default()).unwrap();
    a.run_command("view.units_inches").unwrap();
    frames(&mut a, 1);
    assert_eq!(a.ui().text(w(&a, "info.selection")), Some("Selection 0.69 x 0.35 in"));
    a.pointer_left();
    frames(&mut a, 1);
    assert_eq!(a.ui().text(w(&a, "info.position")), Some(""));
}
