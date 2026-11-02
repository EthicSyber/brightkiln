//! The mid-animation scene the `ui_anim` golden image shows, shared by the software and GPU tests.

use brightkiln::ui::{Anim, Ease, Size, Ui};
use brightkiln::Color;

pub const W: u32 = 240;
pub const H: u32 = 150;

/// Buttons moved, faded and tinted, a column faded with its children, a slider and a size on their way: each
/// animation is halfway (linear, 1 s, stepped 0.5 s in steps of 1/8 s).
pub fn scene() -> Ui {
    let mut ui = Ui::new(W, H);
    let col = ui.add_column(ui.root()).unwrap();
    ui.set_size(col, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    ui.set_gap(col, 4.0).unwrap();
    let row = ui.add_row(col).unwrap();
    ui.set_gap(row, 4.0).unwrap();
    let moved = ui.add_button(row, "Moved").unwrap();
    let faded = ui.add_button(row, "Faded").unwrap();
    let tinted = ui.add_button(row, "Tinted").unwrap();
    let group = ui.add_column(col).unwrap();
    ui.set_padding(group, Some(brightkiln::ui::Edges::new(4.0, 4.0, 4.0, 4.0))).unwrap();
    let style = ui.theme().button;
    ui.set_style(group, Some(style)).unwrap();
    ui.add_label(group, "Group fading out").unwrap();
    ui.add_checkbox(group, "Checked", true).unwrap();
    let slider = ui.add_slider(col, 0.0, 10.0, 0.0).unwrap();
    let grow = ui.add_button(col, "Grow").unwrap();
    let lin = |a: Anim| a.ease(Ease::Linear);
    ui.animate(moved, lin(Anim::offset(8.0, 12.0, 1.0))).unwrap();
    ui.animate(faded, lin(Anim::opacity(0.0, 1.0))).unwrap();
    ui.animate(tinted, lin(Anim::tint(Color::new(220, 40, 40, 255), 1.0))).unwrap();
    ui.animate(group, lin(Anim::opacity(0.2, 1.0))).unwrap();
    ui.animate(slider, lin(Anim::value(10.0, 1.0))).unwrap();
    ui.animate(grow, lin(Anim::size(200.0, 30.0, 1.0))).unwrap();
    for _ in 0..4 {
        ui.step(0.125).unwrap();
    }
    ui
}
