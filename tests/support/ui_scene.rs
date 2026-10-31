//! The scene the UI golden images show, shared by the software and GPU tests.
use brightkiln::ui::{Align, Anchor, Edges, Size, Ui};
use brightkiln::{Color, Surface};

pub const W: u32 = 560;
pub const H: u32 = 520;

/// A menu panel (title, a row of buttons in their normal, pressed and disabled looks, a form grid with an image, a
/// button whose text is cut off, sliders, checkboxes and text inputs in normal, focused and disabled looks), two HUD
/// labels and a viewport, at scale 1.5.
pub fn scene() -> Ui {
    let mut ui = Ui::new(W, H);
    ui.set_scale(1.5).unwrap();
    let root = ui.root();
    ui.set_padding(root, Some(Edges::all(4.0))).unwrap();
    let score = ui.add_label(root, "Score 1200").unwrap();
    ui.set_anchor(score, Anchor::TopRight, (0.0, 0.0)).unwrap();
    let version = ui.add_label(root, "v0.28 {ok}").unwrap();
    ui.set_anchor(version, Anchor::BottomLeft, (0.0, 0.0)).unwrap();

    let panel = ui.add_column(root).unwrap();
    ui.set_anchor(panel, Anchor::Center, (0.0, 0.0)).unwrap();
    ui.set_padding(panel, Some(Edges::all(6.0))).unwrap();
    ui.set_gap(panel, 4.0).unwrap();
    let mut style = ui.style(panel).unwrap();
    style.normal.background = Color::new(24, 28, 44, 230);
    style.normal.border = Color::new(120, 130, 180, 255);
    style.border_width = 1.0;
    ui.set_style(panel, Some(style)).unwrap();
    let title = ui.add_label(panel, "brightkiln UI").unwrap();
    let mut big = ui.style(title).unwrap();
    big.text_px = 20.0;
    ui.set_style(title, Some(big)).unwrap();

    let buttons = ui.add_row(panel).unwrap();
    ui.set_gap(buttons, 4.0).unwrap();
    ui.add_button(buttons, "Play").unwrap();
    let options = ui.add_button(buttons, "Options").unwrap();
    let quit = ui.add_button(buttons, "Quit").unwrap();
    ui.set_enabled(quit, false).unwrap();

    let form = ui.add_grid(panel, &[Size::Fit, Size::Fill(1.0)]).unwrap();
    ui.set_gap(form, 4.0).unwrap();
    ui.set_align(form, Align::Center).unwrap();
    ui.add_label(form, "Volume").unwrap();
    let mut checker = Surface::new(8, 4);
    for y in 0..4 {
        for x in 0..8 {
            let on = (x + y) % 2 == 0;
            checker.set(x, y, if on { Color::new(240, 180, 60, 255) } else { Color::new(60, 140, 220, 255) });
        }
    }
    let img = ui.register_image(&checker).unwrap();
    let bar = ui.add_image(form, img).unwrap();
    ui.set_size(bar, Size::Fixed(48.0), Size::Fixed(12.0)).unwrap();
    ui.add_label(form, "Cut").unwrap();
    let cut = ui.add_button(form, "Overflowing text").unwrap();
    ui.set_size(cut, Size::Fixed(60.0), Size::Fit).unwrap();
    ui.add_label(form, "Music").unwrap();
    let music = ui.add_slider(form, 0.0, 10.0, 6.0).unwrap();
    ui.set_slider_step(music, Some(1.0)).unwrap();
    ui.add_label(form, "Speed").unwrap();
    let speed = ui.add_slider(form, 0.0, 1.0, 0.25).unwrap();
    ui.set_enabled(speed, false).unwrap();
    ui.add_label(form, "Sound").unwrap();
    let checks = ui.add_row(form).unwrap();
    ui.set_gap(checks, 8.0).unwrap();
    let on = ui.add_checkbox(checks, "On", true).unwrap();
    ui.add_checkbox(checks, "Mono", false).unwrap();
    let locked = ui.add_checkbox(checks, "Lock", true).unwrap();
    ui.set_enabled(locked, false).unwrap();
    ui.add_label(form, "Name").unwrap();
    let name = ui.add_text_input(form, "Ada Lovelace, Countess").unwrap();
    ui.add_label(form, "Seed").unwrap();
    let seed = ui.add_text_input(form, "1234").unwrap();
    ui.set_enabled(seed, false).unwrap();

    // A viewport in the HUD, showing a small render target.
    let mut target = Surface::new(16, 12);
    for y in 0..12 {
        for x in 0..16 {
            target.set(x, y, Color::new(20 + x as u8 * 14, 40 + y as u8 * 16, 120, 255));
        }
    }
    let target = ui.register_image(&target).unwrap();
    let view = ui.add_viewport(root, target).unwrap();
    ui.set_size(view, Size::Fixed(64.0), Size::Fixed(48.0)).unwrap();
    ui.set_anchor(view, Anchor::BottomRight, (0.0, 0.0)).unwrap();

    // Hold the Options button down.
    ui.layout();
    let r = ui.rect(options).unwrap();
    assert!(ui.pointer_button(1, true, r.x + 3, r.y + 3));
    // The name field has focus (its caret at the end, scrolled), and the On checkbox would be next.
    ui.focus(name).unwrap();
    assert!(ui.contains(on));
    ui
}
