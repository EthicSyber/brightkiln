//! The scene the UI golden images show, shared by the software and GPU tests.
use brightkiln::ui::{Align, Anchor, Edges, Size, Ui};
use brightkiln::{Color, Surface};

pub const W: u32 = 420;
pub const H: u32 = 300;

/// A menu panel (title, a row of buttons in their normal, pressed and disabled looks, a form grid with an image, a
/// button whose text is cut off) and two HUD labels, at scale 1.5.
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
    ui.add_label(form, "Name").unwrap();
    let cut = ui.add_button(form, "Overflowing text").unwrap();
    ui.set_size(cut, Size::Fixed(60.0), Size::Fit).unwrap();

    // Hold the Options button down.
    ui.layout();
    let r = ui.rect(options).unwrap();
    assert!(ui.pointer_button(1, true, r.x + 3, r.y + 3));
    ui
}
