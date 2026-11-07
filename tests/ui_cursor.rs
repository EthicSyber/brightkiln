//! The mouse cursor a UI reports: drags first, then the widget under the pointer, its parts and its own cursor.

use brightkiln::cursor::{
    BK_CURSOR_ARROW, BK_CURSOR_AUTO, BK_CURSOR_CROSSHAIR, BK_CURSOR_GRABBING, BK_CURSOR_HAND, BK_CURSOR_MOVE,
    BK_CURSOR_RESIZE_EW, BK_CURSOR_RESIZE_NESW, BK_CURSOR_RESIZE_NS, BK_CURSOR_RESIZE_NWSE, BK_CURSOR_TEXT,
    BK_CURSOR_WAIT,
};
use brightkiln::ui::{DockTarget, Orientation, Size, Ui, UiError, WidgetId};
use brightkiln::{Color, Surface};

const FILL: Size = Size::Fill(1.0);

fn fixed(ui: &mut Ui, id: WidgetId, w: f32, h: f32) {
    ui.set_size(id, Size::Fixed(w), Size::Fixed(h)).unwrap();
}

#[test]
fn text_fields_show_an_i_beam_unless_disabled() {
    let mut ui = Ui::new(300, 200);
    let col = ui.add_column(ui.root()).unwrap();
    let input = ui.add_text_input(col, "name").unwrap();
    fixed(&mut ui, input, 200.0, 30.0);
    let area = ui.add_text_area(col, "a\nb").unwrap();
    fixed(&mut ui, area, 200.0, 80.0);
    ui.layout();
    assert_eq!(ui.cursor(), BK_CURSOR_ARROW, "no pointer yet");
    let (ri, ra) = (ui.rect(input).unwrap(), ui.rect(area).unwrap());
    ui.pointer_moved(ri.x + 5, ri.y + 5);
    assert_eq!(ui.cursor(), BK_CURSOR_TEXT);
    ui.pointer_moved(ra.x + 5, ra.y + 5);
    assert_eq!(ui.cursor(), BK_CURSOR_TEXT);
    ui.pointer_moved(290, 190);
    assert_eq!(ui.cursor(), BK_CURSOR_ARROW);
    ui.set_enabled(input, false).unwrap();
    ui.pointer_moved(ri.x + 5, ri.y + 5);
    assert_eq!(ui.cursor(), BK_CURSOR_ARROW, "a disabled field");
    ui.set_enabled(input, true).unwrap();
    ui.set_enabled(col, false).unwrap();
    ui.pointer_moved(ri.x + 6, ri.y + 5);
    assert_eq!(ui.cursor(), BK_CURSOR_ARROW, "a field in a disabled column");
    ui.set_enabled(col, true).unwrap();
    // Selecting text keeps the I-beam even off the field.
    ui.pointer_button(1, true, ri.x + 5, ri.y + 5);
    ui.pointer_moved(290, 190);
    assert_eq!(ui.cursor(), BK_CURSOR_TEXT);
    ui.pointer_button(1, false, 290, 190);
    ui.pointer_moved(291, 190);
    assert_eq!(ui.cursor(), BK_CURSOR_ARROW);
    ui.pointer_moved(ri.x + 5, ri.y + 5);
    ui.pointer_left();
    assert_eq!(ui.cursor(), BK_CURSOR_ARROW, "the pointer left");
}

#[test]
fn split_bars_show_a_resize_arrow_along_their_axis() {
    for (dir, want) in [(Orientation::Horizontal, BK_CURSOR_RESIZE_EW), (Orientation::Vertical, BK_CURSOR_RESIZE_NS)] {
        let mut ui = Ui::new(400, 400);
        let split = ui.add_split(ui.root(), dir).unwrap();
        ui.set_size(split, FILL, FILL).unwrap();
        let a = ui.add_column(split).unwrap();
        ui.add_column(split).unwrap();
        ui.layout();
        let r = ui.rect(a).unwrap();
        let bar = match dir {
            Orientation::Horizontal => (r.x + r.w + 3, 200),
            Orientation::Vertical => (200, r.y + r.h + 3),
        };
        ui.pointer_moved(bar.0, bar.1);
        assert_eq!(ui.cursor(), want, "{dir:?} over the bar");
        ui.pointer_moved(10, 10);
        assert_eq!(ui.cursor(), BK_CURSOR_ARROW, "{dir:?} over a pane");
        // While dragged, the arrow stays wherever the pointer goes.
        ui.pointer_button(1, true, bar.0, bar.1);
        ui.pointer_moved(5, 5);
        assert_eq!(ui.cursor(), want, "{dir:?} dragging");
        ui.pointer_button(1, false, 5, 5);
        ui.pointer_moved(350, 350); // the bar is near (5, 5) now: well away from it
        assert_eq!(ui.cursor(), BK_CURSOR_ARROW);
    }
}

#[test]
fn floating_windows_show_resize_arrows_by_edge_and_move_when_dragged() {
    let mut ui = Ui::new(600, 400);
    let dock = ui.add_dock(ui.root()).unwrap();
    ui.set_size(dock, FILL, FILL).unwrap();
    ui.add_dock_panel(dock, "a", "A").unwrap();
    let b = ui.add_dock_panel(dock, "b", "B").unwrap();
    ui.dock_move(b, DockTarget::Float { rect: (100.0, 100.0, 200.0, 150.0) }).unwrap();
    ui.layout();
    let f = ui.dock_floats(dock)[0];
    let r = ui.rect(f).unwrap();
    let (right, bottom) = (r.x + r.w - 1, r.y + r.h - 1);
    for (at, want) in [
        ((right, r.y + r.h / 2), BK_CURSOR_RESIZE_EW),
        ((r.x, r.y + r.h / 2), BK_CURSOR_RESIZE_EW),
        ((r.x + r.w / 2, bottom), BK_CURSOR_RESIZE_NS),
        ((r.x + 1, r.y + 1), BK_CURSOR_RESIZE_NWSE),
        ((right, bottom), BK_CURSOR_RESIZE_NWSE),
        ((right, r.y + 1), BK_CURSOR_RESIZE_NESW),
        ((r.x + 1, bottom), BK_CURSOR_RESIZE_NESW),
    ] {
        ui.pointer_moved(at.0, at.1);
        assert_eq!(ui.cursor(), want, "at {at:?}");
    }
    // Resizing keeps its arrow; moving by the title shows the move cursor.
    ui.pointer_button(1, true, right, r.y + r.h / 2);
    ui.pointer_moved(right + 30, r.y + 10);
    assert_eq!(ui.cursor(), BK_CURSOR_RESIZE_EW);
    ui.pointer_button(1, false, right + 30, r.y + 10);
    ui.layout();
    let r = ui.rect(f).unwrap();
    let title = (r.x + r.w / 2, r.y + 6);
    ui.pointer_button(1, true, title.0, title.1);
    ui.pointer_moved(title.0 + 20, title.1 + 20);
    ui.pointer_moved(title.0 + 40, title.1 + 40);
    assert_eq!(ui.cursor(), BK_CURSOR_MOVE);
    ui.pointer_button(1, false, title.0 + 40, title.1 + 40);
}

#[test]
fn panning_a_scroll_box_shows_a_closed_hand() {
    let mut ui = Ui::new(200, 200);
    let scroll = ui.add_scroll(ui.root()).unwrap();
    ui.set_size(scroll, FILL, FILL).unwrap();
    let tall = ui.add_column(scroll).unwrap();
    fixed(&mut ui, tall, 150.0, 1000.0);
    ui.layout();
    ui.pointer_moved(50, 50);
    assert_eq!(ui.cursor(), BK_CURSOR_ARROW);
    ui.pointer_button(2, true, 50, 50);
    ui.pointer_moved(50, 30);
    assert_eq!(ui.cursor(), BK_CURSOR_GRABBING);
    ui.pointer_button(2, false, 50, 30);
    assert_eq!(ui.cursor(), BK_CURSOR_ARROW);
}

#[test]
fn widgets_own_cursors_apply_to_them_and_their_descendants() {
    let mut ui = Ui::new(300, 200);
    let mut img = Surface::new(32, 32);
    img.fill(Color::new(0, 0, 0, 255));
    let image = ui.register_image(&img).unwrap();
    let col = ui.add_column(ui.root()).unwrap();
    let view = ui.add_viewport(col, image).unwrap();
    fixed(&mut ui, view, 100.0, 50.0);
    let button = ui.add_button(col, "Go").unwrap();
    fixed(&mut ui, button, 100.0, 30.0);
    let input = ui.add_text_input(col, "x").unwrap();
    fixed(&mut ui, input, 100.0, 30.0);
    ui.layout();
    assert_eq!(ui.widget_cursor(view), Ok(BK_CURSOR_AUTO));
    ui.set_widget_cursor(view, BK_CURSOR_CROSSHAIR).unwrap();
    ui.set_widget_cursor(button, BK_CURSOR_HAND).unwrap();
    assert_eq!(ui.widget_cursor(view), Ok(BK_CURSOR_CROSSHAIR));
    let at = |ui: &Ui, w: WidgetId| {
        let r = ui.rect(w).unwrap();
        (r.x + 5, r.y + 5)
    };
    let (v, b, t) = (at(&ui, view), at(&ui, button), at(&ui, input));
    ui.pointer_moved(v.0, v.1);
    assert_eq!(ui.cursor(), BK_CURSOR_CROSSHAIR);
    ui.pointer_moved(b.0, b.1);
    assert_eq!(ui.cursor(), BK_CURSOR_HAND);
    // A pressed button keeps its cursor while the pointer is dragged off it.
    ui.pointer_button(1, true, b.0, b.1);
    ui.pointer_moved(290, 190);
    assert_eq!(ui.cursor(), BK_CURSOR_HAND);
    ui.pointer_button(1, false, 290, 190);
    // A busy column: its children without their own (or their kind's) cursor show it; the text input keeps its own.
    ui.set_widget_cursor(col, BK_CURSOR_WAIT).unwrap();
    ui.set_widget_cursor(view, BK_CURSOR_AUTO).unwrap();
    ui.pointer_moved(v.0, v.1);
    assert_eq!(ui.cursor(), BK_CURSOR_WAIT);
    ui.pointer_moved(t.0, t.1);
    assert_eq!(ui.cursor(), BK_CURSOR_TEXT);
    ui.set_widget_cursor(input, BK_CURSOR_WAIT).unwrap();
    assert_eq!(ui.cursor(), BK_CURSOR_WAIT, "its own beats its kind's");
    // Errors, and removal forgets the cursor.
    assert!(matches!(ui.set_widget_cursor(view, 13), Err(UiError::InvalidValue(_))));
    assert!(matches!(ui.set_widget_cursor(view, 254), Err(UiError::InvalidValue(_))));
    ui.remove(button).unwrap();
    assert_eq!(ui.widget_cursor(button), Err(UiError::NoSuchWidget));
    assert_eq!(ui.set_widget_cursor(button, BK_CURSOR_HAND), Err(UiError::NoSuchWidget));
}

#[test]
fn a_widget_removed_since_the_last_layout_is_not_hit() {
    let mut ui = Ui::new(300, 200);
    let col = ui.add_column(ui.root()).unwrap();
    let field = ui.add_text_input(col, "x").unwrap();
    fixed(&mut ui, field, 200.0, 30.0);
    let r = ui.rect(field).unwrap_or_else(|| {
        ui.layout();
        ui.rect(field).unwrap()
    });
    ui.pointer_moved(r.x + 5, r.y + 5);
    assert_eq!(ui.cursor(), BK_CURSOR_TEXT);
    // Removed with no layout since (as an immediate-style panel does between input and drawing): no panic.
    ui.remove(field).unwrap();
    assert_eq!(ui.cursor(), BK_CURSOR_ARROW);
    let again = ui.add_text_input(col, "y").unwrap();
    ui.remove(col).unwrap();
    assert_eq!(ui.cursor(), BK_CURSOR_ARROW);
    assert!(ui.rect(again).is_none());
}
