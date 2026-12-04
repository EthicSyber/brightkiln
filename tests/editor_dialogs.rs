//! The editor app's Image, Layer and Filter menus and their dialogs (0.34 5a3b).

use brightkiln::editor::{App, AppOptions, DocId};
use brightkiln::imaging::doc::{Content, Document, Layer, LayerId, Sample, SelectOp};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::keys::BK_K_RETURN;
use brightkiln::ui::{Platform, UiEventKind, WidgetId};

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

/// A 64 x 32 document: a gradient background and a red square.
fn app() -> (App, DocId) {
    let mut a = App::new(options()).unwrap();
    let mut d = Document::new(64, 32, Depth::U8).unwrap();
    let px: Vec<u8> = (0..64 * 32).flat_map(|i| [(i % 64 * 4) as u8, 90, 160, 255]).collect();
    d.push(Layer::pixels("Background", Raster::from_bytes(64, 32, PixelFormat::RGBA8, &px).unwrap())).unwrap();
    let mut red = Raster::new(8, 8, PixelFormat::RGBA8).unwrap();
    red.fill([1.0, 0.0, 0.0, 1.0]);
    d.push(Layer::pixels_at("Red", red, 4, 4)).unwrap();
    let id = a.add_document(d, "doc").unwrap();
    frames(&mut a, 3);
    (a, id)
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

thread_local! {
    static CLOCK: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn w(a: &App, name: &str) -> WidgetId {
    a.widget_named(name).unwrap_or_else(|| panic!("no widget {name}"))
}

fn click(a: &mut App, name: &str) {
    let r = a.ui().rect(w(a, name)).unwrap_or_else(|| panic!("{name} not laid out"));
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    a.pointer_moved(x, y);
    a.pointer_button(1, true, x, y);
    a.pointer_button(1, false, x, y);
    frames(a, 1);
}

/// Sets a field's text.
fn set(a: &mut App, name: &str, text: &str) {
    let f = w(a, name);
    a.ui_mut().set_text(f, text).unwrap();
}

/// Types into a field (its text replaced), without Enter (which presses the dialog's OK).
fn enter(a: &mut App, name: &str, text: &str) {
    let f = w(a, name);
    a.ui_mut().focus(f).unwrap();
    a.ui_mut().set_text(f, "").unwrap();
    a.type_text(text);
    frames(a, 1);
}

/// Presses Enter: the focused field is submitted and the dialog's default button pressed.
fn press_enter(a: &mut App) {
    a.key(BK_K_RETURN, true, false, Default::default());
    a.key(BK_K_RETURN, false, false, Default::default());
    frames(a, 2);
}

/// Closes the open dialog with a result.
fn answer(a: &mut App, result: u32) {
    let d = w(a, "dialog.dialog");
    a.ui_mut().close_dialog(d, result).unwrap();
    frames(a, 2);
}

fn doc(a: &App, id: DocId) -> &Document {
    a.history(id).unwrap().document()
}

fn layer_named(a: &App, id: DocId, name: &str) -> LayerId {
    let d = doc(a, id);
    d.ids().into_iter().find(|l| d.layer(*l).unwrap().name == name).unwrap()
}

/// Frames until the step dialog's status says the preview is done.
fn preview_done(a: &mut App) {
    for _ in 0..400 {
        frames(a, 1);
        if a.ui().text(w(a, "dialog.status")) == Some("Preview: done") {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the preview did not finish: {:?}", a.ui().text(w(a, "dialog.status")));
}

#[test]
fn every_image_layer_and_filter_command_is_in_a_menu() {
    let (a, _) = app();
    let ui = a.ui();
    let mut found = std::collections::HashSet::new();
    fn walk(ui: &brightkiln::ui::Ui, w: WidgetId, found: &mut std::collections::HashSet<String>) {
        if let Some(c) = ui.menu_item_command(w).and_then(|c| ui.command_name(c)) {
            found.insert(c.to_string());
        }
        for &k in ui.children(w).unwrap_or(&[]) {
            walk(ui, k, found);
        }
    }
    walk(ui, a.parts().menu_bar, &mut found);
    for n in [
        "image.size",
        "image.canvas_size",
        "image.rotate",
        "image.rotate_cw",
        "image.flip_vertical",
        "image.crop_to_selection",
        "image.depth_16",
        "image.linear_light",
        "image.assign_display_p3",
        "image.convert_srgb",
        "adjust.levels",
        "adjust.curves",
        "adjust.threshold",
        "filter.gaussian_blur",
        "filter.detect_edges",
        "layer.new",
        "layer.adjustment.hsl",
        "layer.mask_apply",
        "layer.merge_visible",
        "layer.flatten",
        "layer.properties",
    ] {
        assert!(found.contains(n), "{n} is in no menu");
    }
    let titles: Vec<String> =
        ui.children(a.parts().menu_bar).unwrap().iter().filter_map(|&m| ui.text(m).map(str::to_string)).collect();
    assert_eq!(titles, ["&File", "&Edit", "&Image", "&Layer", "&Select", "F&ilter", "&View", "&Tools", "&Window"]);
}

#[test]
fn image_size_keeps_proportions_and_resizes() {
    let (mut a, id) = app();
    a.run_command("image.size").unwrap();
    frames(&mut a, 1);
    assert_eq!(a.ui().text(w(&a, "dialog.width")), Some("64"));
    assert_eq!(a.ui().checked(w(&a, "dialog.keep")), Some(true));
    let f = w(&a, "dialog.width");
    a.ui_mut().focus(f).unwrap();
    a.ui_mut().set_text(f, "").unwrap();
    a.type_text("128");
    frames(&mut a, 1);
    assert_eq!(a.ui().text(w(&a, "dialog.height")), Some("64"));
    click(&mut a, "dialog.choice");
    assert_eq!(a.ui().text(w(&a, "dialog.choice")), Some("Mitchell"));
    answer(&mut a, 1);
    assert_eq!((doc(&a, id).width(), doc(&a, id).height()), (128, 64));
    assert_eq!(a.history(id).unwrap().undo_name(), Some("image size"));
    // a wrong number is a message, and nothing changes
    a.run_command("image.size").unwrap();
    frames(&mut a, 1);
    set(&mut a, "dialog.width", "0");
    answer(&mut a, 1);
    assert_eq!(a.ui().dialogs().len(), 1, "a message");
    let m = a.ui().dialogs()[0];
    a.ui_mut().close_dialog(m, 1).unwrap();
    frames(&mut a, 1);
    assert_eq!(doc(&a, id).width(), 128);
}

#[test]
fn canvas_size_rotate_flip_and_crop() {
    let (mut a, id) = app();
    a.run_command("image.canvas_size").unwrap();
    frames(&mut a, 1);
    set(&mut a, "dialog.width", "80");
    click(&mut a, "dialog.choice");
    assert_eq!(a.ui().text(w(&a, "dialog.choice")), Some("Top left"));
    answer(&mut a, 1);
    assert_eq!((doc(&a, id).width(), doc(&a, id).height()), (80, 32));
    a.run_command("edit.undo").unwrap();

    let red = layer_named(&a, id, "Red");
    a.run_command("image.rotate_cw").unwrap();
    assert_eq!((doc(&a, id).width(), doc(&a, id).height()), (32, 64));
    // the red square at (4..12, 4..12) turns clockwise to (20..28, 4..12)
    assert_eq!(doc(&a, id).pick(24, 8, 0, Sample::Layer(red)).unwrap(), [1.0, 0.0, 0.0, 1.0]);
    a.run_command("image.rotate_ccw").unwrap();
    a.run_command("image.flip_horizontal").unwrap();
    assert_eq!(doc(&a, id).pick(55, 8, 0, Sample::Layer(red)).unwrap(), [1.0, 0.0, 0.0, 1.0]);
    a.run_command("image.flip_horizontal").unwrap();

    a.run_command("image.rotate").unwrap();
    frames(&mut a, 1);
    set(&mut a, "dialog.angle", "45");
    answer(&mut a, 1);
    assert!(doc(&a, id).width() > 64);
    assert_eq!(a.history(id).unwrap().undo_name(), Some("rotate canvas"));
    a.run_command("edit.undo").unwrap();

    // crop: refused without a selection
    assert!(a.run_command("image.crop_to_selection").is_err());
    let sel = SelectOp::Rect { x: 2.0, y: 2.0, w: 20.0, h: 10.0, antialias: false };
    a.history_mut(id).unwrap().select(sel, Default::default()).unwrap();
    a.run_command("image.crop_to_selection").unwrap();
    assert_eq!((doc(&a, id).width(), doc(&a, id).height()), (20, 10));
}

#[test]
fn mode_sets_depth_linear_light_and_profiles() {
    let (mut a, id) = app();
    let c16 = a.ui().command("image.depth_16").unwrap();
    let c8 = a.ui().command("image.depth_8").unwrap();
    let lin = a.ui().command("image.linear_light").unwrap();
    assert_eq!(a.ui().command_checked(c8), Ok(true));
    a.run_command("image.depth_16").unwrap();
    frames(&mut a, 1);
    assert_eq!(doc(&a, id).depth(), Depth::U16);
    assert_eq!(a.ui().command_checked(c16), Ok(true));
    assert_eq!(a.ui().command_checked(c8), Ok(false));
    a.run_command("image.linear_light").unwrap();
    frames(&mut a, 1);
    assert!(doc(&a, id).linear_light());
    assert_eq!(a.ui().command_checked(lin), Ok(true));
    a.run_command("image.assign_display_p3").unwrap();
    assert_eq!(doc(&a, id).profile().unwrap(), brightkiln::imaging::color::Profile::display_p3());
    a.run_command("image.convert_srgb").unwrap();
    assert_eq!(a.history(id).unwrap().undo_name(), Some("convert to profile"));
    a.run_command("image.assign_none").unwrap();
    assert_eq!(a.history(id).unwrap().undo_name(), Some("assign profile"));
}

#[test]
fn a_filter_dialog_previews_and_applies_or_cancels() {
    let (mut a, id) = app();
    let bg = layer_named(&a, id, "Background");
    a.run_command("filter.gaussian_blur").unwrap_or_else(|e| panic!("{e:?}"));
    frames(&mut a, 1);
    // the target is Red; the dialog filters it
    assert_eq!(a.step_dialog_text().as_deref(), Some(r#"{"gaussian_blur": {"sigma_x": 2.0, "sigma_y": 2.0}}"#));
    preview_done(&mut a);
    let before = doc(&a, id).clone();
    answer(&mut a, 2);
    assert_eq!(*doc(&a, id), before, "cancel changes nothing");
    assert!(a.ui().dialogs().is_empty());

    // a number entered, the preview off, OK
    a.run_command("filter.box_blur").unwrap();
    frames(&mut a, 1);
    enter(&mut a, "dialog.radius_x.text", "3");
    assert_eq!(a.ui().value(w(&a, "dialog.radius_x")), Some(3.0));
    click(&mut a, "dialog.preview");
    assert_eq!(a.ui().checked(w(&a, "dialog.preview")), Some(false));
    // typed without an event (as a script may set it) still counts; Enter is OK
    set(&mut a, "dialog.radius_y.text", "1");
    press_enter(&mut a);
    assert!(a.ui().dialogs().is_empty());
    assert_eq!(a.history(id).unwrap().undo_name(), Some("box blur"));
    assert_eq!(doc(&a, id).layer(bg).unwrap(), before.layer(bg).unwrap(), "only the target is filtered");
}

#[test]
fn adjustments_on_a_layer_apply_through_the_preview() {
    let (mut a, id) = app();
    let red = layer_named(&a, id, "Red");
    a.run_command("adjust.invert").unwrap();
    frames(&mut a, 1);
    preview_done(&mut a);
    answer(&mut a, 1);
    assert_eq!(a.history(id).unwrap().undo_name(), Some("invert"));
    assert_eq!(doc(&a, id).pick(6, 6, 0, Sample::Layer(red)).unwrap(), [0.0, 1.0, 1.0, 1.0]);
}

#[test]
fn an_adjustment_layer_is_edited_live_and_cancel_removes_a_new_one() {
    let (mut a, id) = app();
    let n = doc(&a, id).ids().len();
    a.run_command("layer.adjustment.levels").unwrap();
    frames(&mut a, 1);
    assert!(a.widget_named("dialog.graph").is_some());
    enter(&mut a, "dialog.master.gamma.text", "2");
    let t = a.tools(id).unwrap().layer().unwrap();
    match &doc(&a, id).layer(t).unwrap().content {
        Content::Adjustment(s) => assert_eq!(s.name(), "levels"),
        _ => panic!("an adjustment layer"),
    }
    let shown = a.step_dialog_text().unwrap();
    assert!(shown.contains("\"gamma\": 2.0"), "{shown}");
    answer(&mut a, 2);
    assert_eq!(doc(&a, id).ids().len(), n, "cancel removes the new layer");

    a.run_command("layer.adjustment.hsl").unwrap();
    frames(&mut a, 1);
    enter(&mut a, "dialog.saturation.text", "0");
    answer(&mut a, 1);
    assert_eq!(doc(&a, id).ids().len(), n + 1);
    assert_eq!(a.history(id).unwrap().undo_name(), Some("new hue/saturation layer"));
    // its properties open its dialog again with its values; a change there is one step
    a.run_command("layer.properties").unwrap();
    frames(&mut a, 1);
    assert_eq!(a.ui().text(w(&a, "dialog.saturation.text")), Some("0"));
    enter(&mut a, "dialog.lightness.text", "0.25");
    answer(&mut a, 1);
    assert_eq!(a.history(id).unwrap().undo_name(), Some("adjustment"));
    // rename still names it
    a.run_command("layer.rename").unwrap();
    frames(&mut a, 1);
    assert!(a.widget_named("dialog.name").is_some());
    answer(&mut a, 2);
}

#[test]
fn curves_points_are_added_and_dragged_on_the_graph() {
    let (mut a, id) = app();
    // on the background's gradient (the red square's pure red would not change)
    a.run_command("layer.delete").unwrap();
    frames(&mut a, 1);
    a.run_command("adjust.curves").unwrap();
    frames(&mut a, 2);
    let g = a.ui().rect(w(&a, "dialog.graph")).unwrap();
    // a press at the middle adds a point; dragging it up raises it
    let (x, y) = (g.x + g.w / 2, g.y + g.h / 2);
    a.pointer_moved(x, y);
    a.pointer_button(1, true, x, y);
    a.pointer_moved(x, g.y + g.h / 4);
    a.pointer_button(1, false, x, g.y + g.h / 4);
    frames(&mut a, 1);
    let t = a.step_dialog_text().unwrap();
    assert!(t.contains("\"master\": [[0.0, 0.0], [0.5"), "{t}");
    // the channel button moves to red; a point there
    click(&mut a, "dialog.channel");
    assert_eq!(a.ui().text(w(&a, "dialog.channel")), Some("Channel: red"));
    preview_done(&mut a);
    answer(&mut a, 1);
    assert_eq!(a.history(id).unwrap().undo_name(), Some("curves"));
    let _ = UiEventKind::Changed;
}

#[test]
fn choice_fields_cycle_and_checks_toggle() {
    let (mut a, _) = app();
    a.run_command("filter.morphology").unwrap();
    frames(&mut a, 1);
    assert_eq!(a.ui().text(w(&a, "dialog.op")), Some("dilate"));
    click(&mut a, "dialog.op");
    assert_eq!(a.ui().text(w(&a, "dialog.op")), Some("erode"));
    assert!(a.step_dialog_text().unwrap().contains("\"op\": \"erode\""));
    answer(&mut a, 2);
    a.run_command("filter.detect_edges").unwrap();
    frames(&mut a, 1);
    click(&mut a, "dialog.direction");
    assert!(a.step_dialog_text().unwrap().contains("\"direction\": true"));
    answer(&mut a, 2);
}
