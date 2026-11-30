#![no_main]
//! Colour text (0.34 3b2b): `parse_color_text` never panics, and a colour that reads writes back (as the picker's hex
//! field shows it) to the same codes at both depths; the same text typed into a picker's hex, RGB and HSV fields and
//! the recent colours text never panics, a field that does not read leaves the colour as it was, and recent colours
//! text that reads writes back text that reads the same. The first byte picks the depth and the field.
use brightkiln::actions::Mods;
use brightkiln::keys::BK_K_RETURN;
use brightkiln::ui::{parse_color_text, PickerPart, Ui};
use libfuzzer_sys::fuzz_target;

const FIELDS: [PickerPart; 8] = [
    PickerPart::Red,
    PickerPart::Green,
    PickerPart::Blue,
    PickerPart::Opacity,
    PickerPart::HueField,
    PickerPart::Saturation,
    PickerPart::Value,
    PickerPart::Hex,
];

fuzz_target!(|input: &[u8]| {
    let Some((&first, data)) = input.split_first() else { return };
    let Ok(text) = std::str::from_utf8(data) else { return };
    let bits = if first & 1 == 0 { 8 } else { 16 };
    let mut ui = Ui::new(320, 400);
    let p = ui.add_color_picker(ui.root(), [1, 2, 3, 4], bits).unwrap();
    if let Ok(c) = parse_color_text(text, bits) {
        let hex = ui.color_picker_part(p, PickerPart::Hex).unwrap();
        ui.set_color_picker_value(p, c).unwrap();
        let shown = ui.text(hex).unwrap().to_string();
        assert_eq!(parse_color_text(&shown, bits), Ok(c), "{shown}");
    }
    // Typed into a field: either it reads, or the colour stays.
    ui.set_color_picker_value(p, [1, 2, 3, 4]).unwrap();
    let field = ui.color_picker_part(p, FIELDS[(first >> 1) as usize % FIELDS.len()]).unwrap();
    ui.focus(field).unwrap();
    let _ = ui.set_text(field, text);
    ui.key(BK_K_RETURN, true, Mods::NONE);
    let changed = std::iter::from_fn(|| ui.poll()).count();
    if changed == 0 {
        assert_eq!(ui.color_picker_value(p), Some([1, 2, 3, 4]));
    }
    let max = if bits == 8 { 255 } else { 65535 };
    assert!(ui.color_picker_value(p).unwrap().iter().all(|&v| v <= max));
    let before = ui.recent_colors_text();
    match ui.set_recent_colors_text(text) {
        Err(_) => assert_eq!(ui.recent_colors_text(), before),
        Ok(()) => {
            let written = ui.recent_colors_text();
            let mut v = Ui::new(10, 10);
            v.set_recent_colors_text(&written).expect("written text reads");
            assert_eq!(v.recent_colors(), ui.recent_colors());
        }
    }
    let mut s = brightkiln::Surface::new(32, 32);
    ui.draw(&mut s);
});
