//! The colour picker scene the picker tests and goldens use: a panel with a picker (16-bit, presets) beside a
//! button, and a colour dialog opened over it (8-bit) with recent colours.
#![allow(dead_code)]
use brightkiln::ui::{Platform, Size, Ui, WidgetId};
use brightkiln::{Color, Surface};

pub struct PickerScene {
    pub ui: Ui,
    pub row: WidgetId,
    pub picker: WidgetId,
    pub button: WidgetId,
}

pub const PRESETS: [Color; 6] = [
    Color::new(230, 60, 50, 255),
    Color::new(240, 170, 40, 255),
    Color::new(60, 170, 90, 255),
    Color::new(50, 120, 220, 255),
    Color::new(150, 80, 200, 128),
    Color::new(20, 20, 20, 255),
];

pub const RECENT: [[u16; 4]; 3] = [[65535, 0, 32768, 65535], [0x1234, 0x5678, 0x9abc, 0xdef0], [0, 0, 0, 0]];

/// The scene at `scale` on a `w` x `h` viewport, platform Other: a picker at 16 bits holding an orange, half
/// transparent, with the presets; the recent colours set; no dialog open.
pub fn picker_scene(w: u32, h: u32, scale: f32) -> PickerScene {
    let mut ui = Ui::new(w, h);
    ui.set_scale(scale).unwrap();
    ui.set_platform(Platform::Other);
    let row = ui.add_row(ui.root()).unwrap();
    ui.set_size(row, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    ui.set_gap(row, 12.0).unwrap();
    ui.set_align(row, brightkiln::ui::Align::Start).unwrap();
    let picker = ui.add_color_picker(row, [65535, 32768, 0, 49152], 16).unwrap();
    ui.set_color_picker_swatches(picker, &PRESETS).unwrap();
    let button = ui.add_button(row, "Pick...").unwrap();
    ui.set_recent_colors(&RECENT).unwrap();
    PickerScene { ui, row, picker, button }
}

/// Draw the UI over a dark background.
pub fn shot(ui: &mut Ui) -> Surface {
    let (w, h) = ui.viewport();
    let mut s = Surface::new(w, h);
    s.fill(Color::new(16, 18, 26, 255));
    ui.draw(&mut s);
    s
}
