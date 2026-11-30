//! The colour picker and the images the UI owns (0.34 3b2b): layout and the golden images at scales 1, 1.5 and 2 in
//! the default theme and a custom one, the square, strips and swatches by the pointer and the keys, the fields (RGB,
//! HSV and hex) round tripping 8- and 16-bit codes exactly, the colour dialog and recent colours, depth changes, the
//! owned images (ids, owner, pixels, freed with their widget) and hostile values. Regenerate the images with
//! `BRIGHTKILN_UPDATE_GOLDEN=1`.
#[path = "support/ui_picker_scene.rs"]
mod scene;

use brightkiln::actions::Mods;
use brightkiln::imageio;
use brightkiln::keys::*;
use brightkiln::ui::{
    parse_color_text, DrawCmd, ImageId, PickerPart, Theme, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind,
};
use brightkiln::{Color, Rect, Surface};
use scene::{picker_scene, shot, PRESETS, RECENT};
use std::path::PathBuf;

fn centre(r: Rect) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

fn click(ui: &mut Ui, (x, y): (i32, i32)) {
    ui.pointer_moved(x, y);
    ui.pointer_button(1, true, x, y);
    ui.pointer_button(1, false, x, y);
}

fn events(ui: &mut Ui) -> Vec<UiEvent> {
    std::iter::from_fn(|| ui.poll()).collect()
}

fn press(ui: &mut Ui, key: i32, mods: Mods) -> bool {
    let used = ui.key(key, true, mods);
    ui.key(key, false, mods);
    used
}

fn part(ui: &Ui, p: WidgetId, which: PickerPart) -> WidgetId {
    ui.color_picker_part(p, which).unwrap()
}

fn click_on(ui: &mut Ui, w: WidgetId) {
    ui.layout();
    let p = centre(ui.rect(w).unwrap());
    click(ui, p);
}

fn click_part(ui: &mut Ui, p: WidgetId, which: PickerPart) {
    let w = part(ui, p, which);
    click_on(ui, w);
}

fn type_part(ui: &mut Ui, p: WidgetId, which: PickerPart, text: &str) {
    let w = part(ui, p, which);
    type_into(ui, w, text);
}

/// Type `text` into a field and press Enter.
fn type_into(ui: &mut Ui, field: WidgetId, text: &str) {
    ui.focus(field).unwrap();
    press(ui, BK_K_A, Mods::CTRL);
    ui.type_text(text);
    press(ui, BK_K_RETURN, Mods::NONE);
}

#[test]
fn the_square_and_strips_are_their_logical_size_at_every_scale() {
    for scale in [1.0f32, 1.5, 2.0] {
        let mut s = picker_scene((700.0 * scale) as u32, (420.0 * scale) as u32, scale);
        s.ui.layout();
        assert_eq!(s.ui.kind(s.picker), Some(WidgetKind::ColorPicker));
        let sq = s.ui.rect(part(&s.ui, s.picker, PickerPart::Square)).unwrap();
        let hue = s.ui.rect(part(&s.ui, s.picker, PickerPart::Hue)).unwrap();
        let alpha = s.ui.rect(part(&s.ui, s.picker, PickerPart::Alpha)).unwrap();
        let side = (160.0 * scale).round() as i32;
        assert!((sq.w - side).abs() <= 1 && (sq.h - side).abs() <= 1, "{sq:?} at {scale}");
        assert!(sq.x + sq.w < hue.x && hue.x + hue.w < alpha.x, "side by side");
        assert_eq!((hue.y, hue.h), (sq.y, sq.h));
        let hex = s.ui.rect(part(&s.ui, s.picker, PickerPart::Hex)).unwrap();
        assert!(hex.y > sq.y + sq.h, "the fields under the square");
        // The owned images are drawn at the parts' physical size.
        let images: Vec<(ImageId, Rect)> =
            s.ui.draw_list()
                .iter()
                .filter_map(|c| match c {
                    DrawCmd::Image { image, rect, .. } if image.0 >= 0x8000_0000 => Some((*image, *rect)),
                    _ => None,
                })
                .collect();
        assert!(images.len() >= 5 + PRESETS.len() + RECENT.len(), "{}", images.len());
        for (image, rect) in images {
            let px = s.ui.image_pixels(image).unwrap();
            assert_eq!((px.width() as i32, px.height() as i32), (rect.w, rect.h), "drawn 1:1 at {scale}");
            assert_eq!(s.ui.image_owner(image), Some(s.picker));
        }
    }
}

#[test]
fn the_fields_show_and_take_the_colour() {
    let mut s = picker_scene(700, 420, 1.0);
    let p = s.picker;
    let f = |ui: &Ui, which| ui.text(part(ui, p, which)).unwrap().to_string();
    assert_eq!(s.ui.color_picker_value(p), Some([65535, 32768, 0, 49152]));
    assert_eq!(s.ui.color_picker_depth(p), Some(16));
    assert_eq!(
        [PickerPart::Red, PickerPart::Green, PickerPart::Blue, PickerPart::Opacity].map(|w| f(&s.ui, w)),
        ["65535", "32768", "0", "49152"]
    );
    assert_eq!(f(&s.ui, PickerPart::Hex), "#ffff80000000c000");
    assert_eq!(f(&s.ui, PickerPart::HueField), "30.0005");
    assert_eq!(f(&s.ui, PickerPart::Saturation), "100.0000");
    assert_eq!(f(&s.ui, PickerPart::Value), "100.0000");
    // RGB: a code; HSV: degrees and percent; hex at either depth.
    type_part(&mut s.ui, p, PickerPart::Green, "0");
    assert_eq!(s.ui.color_picker_value(p), Some([65535, 0, 0, 49152]));
    type_part(&mut s.ui, p, PickerPart::HueField, "240");
    assert_eq!(s.ui.color_picker_value(p), Some([0, 0, 65535, 49152]));
    type_part(&mut s.ui, p, PickerPart::Value, "50%");
    assert_eq!(s.ui.color_picker_value(p), Some([0, 0, 32768, 49152]));
    type_part(&mut s.ui, p, PickerPart::Hex, "#10203040");
    assert_eq!(s.ui.color_picker_value(p), Some([0x1010, 0x2020, 0x3030, 0x4040]));
    let ev = events(&mut s.ui);
    assert_eq!(ev.len(), 4);
    assert!(ev.iter().all(|e| e.widget == p && e.kind == UiEventKind::Changed), "only the picker's events");
    // Text that does not read goes back; the same text changes nothing.
    for bad in ["70000", "-1", "1.5", "red", ""] {
        type_part(&mut s.ui, p, PickerPart::Red, bad);
        assert_eq!(f(&s.ui, PickerPart::Red), "4112", "{bad:?}");
    }
    type_part(&mut s.ui, p, PickerPart::HueField, "400");
    type_part(&mut s.ui, p, PickerPart::Hex, "#zzzzzz");
    let hue = f(&s.ui, PickerPart::HueField);
    type_part(&mut s.ui, p, PickerPart::HueField, &hue);
    assert_eq!(s.ui.color_picker_value(p), Some([0x1010, 0x2020, 0x3030, 0x4040]));
    assert!(events(&mut s.ui).is_empty());
    // A field takes its text when the focus leaves it too.
    let blue = part(&s.ui, p, PickerPart::Blue);
    s.ui.focus(blue).unwrap();
    s.ui.set_text(blue, "1").unwrap();
    press(&mut s.ui, BK_K_TAB, Mods::NONE);
    assert_eq!(s.ui.color_picker_value(p).unwrap()[2], 1);
}

#[test]
fn colours_typed_into_the_hsv_fields_of_another_picker_come_out_exactly() {
    // A fresh picker of another colour takes H, then S, then V as another picker shows them.
    let mut seed = 0x1234_5678_9abc_def0u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for bits in [8u8, 16] {
        let mut ui = Ui::new(600, 400);
        let a = ui.add_color_picker(ui.root(), [0, 0, 0, 0], bits).unwrap();
        let b = ui.add_color_picker(ui.root(), [0, 0, 0, 0], bits).unwrap();
        let max = if bits == 8 { 255u64 } else { 65535 };
        for _ in 0..300 {
            let x = next();
            let c = [x % (max + 1), (x >> 16) % (max + 1), (x >> 32) % (max + 1), max].map(|v| v as u16);
            ui.set_color_picker_value(a, c).unwrap();
            ui.set_color_picker_value(b, [(x >> 48) as u16 & max as u16, 0, 7, max as u16]).unwrap();
            for which in [PickerPart::HueField, PickerPart::Saturation, PickerPart::Value] {
                let t = ui.text(part(&ui, a, which)).unwrap().to_string();
                type_part(&mut ui, b, which, &t);
            }
            assert_eq!(ui.color_picker_value(b), Some(c), "{bits} bits");
            let hex = ui.text(part(&ui, a, PickerPart::Hex)).unwrap().to_string();
            ui.set_color_picker_value(b, [0, 0, 0, 0]).unwrap();
            type_part(&mut ui, b, PickerPart::Hex, &hex);
            assert_eq!(ui.color_picker_value(b), Some(c));
        }
    }
}

#[test]
fn the_square_strips_and_swatches_take_the_pointer() {
    let mut s = picker_scene(700, 420, 1.0);
    let p = s.picker;
    s.ui.set_color_picker_depth(p, 8).unwrap();
    assert_eq!(s.ui.color_picker_value(p), Some([255, 128, 0, 191]));
    s.ui.layout();
    let hue0 = s.ui.color_picker_hsv(p).unwrap()[0];
    let sq = s.ui.rect(part(&s.ui, p, PickerPart::Square)).unwrap();
    // The bottom-left corner is black; the top-right the pure hue.
    click(&mut s.ui, (sq.x, sq.y + sq.h - 1));
    assert_eq!(s.ui.color_picker_value(p), Some([0, 0, 0, 191]));
    click(&mut s.ui, (sq.x + sq.w - 1, sq.y));
    let hue = s.ui.color_picker_hsv(p).unwrap()[0];
    assert_eq!(hue, hue0, "the hue kept through black");
    assert_eq!(s.ui.color_picker_value(p), Some([255, 128, 0, 191]));
    // A drag along the hue strip: the top is red, the middle cyan.
    let hr = s.ui.rect(part(&s.ui, p, PickerPart::Hue)).unwrap();
    s.ui.pointer_moved(hr.x + 2, hr.y);
    s.ui.pointer_button(1, true, hr.x + 2, hr.y);
    assert_eq!(s.ui.color_picker_value(p), Some([255, 0, 0, 191]));
    s.ui.pointer_moved(hr.x + 2, hr.y + (hr.h - 1) / 2);
    s.ui.pointer_button(1, false, hr.x + 2, hr.y + (hr.h - 1) / 2);
    let c = s.ui.color_picker_value(p).unwrap();
    assert!(c[0] < 3 && c[1] == 255 && c[2] >= 250, "{c:?}");
    // The alpha strip: transparent at the bottom; a drag past the end stays at 0.
    let ar = s.ui.rect(part(&s.ui, p, PickerPart::Alpha)).unwrap();
    s.ui.pointer_moved(ar.x + 2, ar.y + ar.h - 1);
    s.ui.pointer_button(1, true, ar.x + 2, ar.y + ar.h - 1);
    s.ui.pointer_moved(ar.x + 2, ar.y + ar.h + 50);
    s.ui.pointer_button(1, false, ar.x + 2, ar.y + ar.h + 50);
    assert_eq!(s.ui.color_picker_value(p).unwrap()[3], 0);
    // A preset, a recent colour (16-bit codes rounded to 8 bits), then the old colour back.
    let sw = s.ui.color_picker_swatch_widgets(p).unwrap();
    assert_eq!(sw.len(), PRESETS.len() + RECENT.len());
    click_on(&mut s.ui, sw[4]);
    assert_eq!(s.ui.color_picker_value(p), Some([150, 80, 200, 128]));
    click_on(&mut s.ui, sw[PRESETS.len() + 1]);
    assert_eq!(s.ui.color_picker_value(p), Some([0x12, 0x56, 0x9a, 0xde]));
    click_part(&mut s.ui, p, PickerPart::Old);
    assert_eq!(s.ui.color_picker_value(p), Some([255, 128, 0, 191]));
    // A click on the new swatch changes nothing.
    events(&mut s.ui);
    click_part(&mut s.ui, p, PickerPart::New);
    assert!(events(&mut s.ui).is_empty());
}

#[test]
fn the_keys_step_the_square_and_strips_and_tab_goes_through_the_parts() {
    let mut s = picker_scene(700, 420, 1.0);
    let p = s.picker;
    s.ui.set_color_picker_value(p, [32768, 32768, 32768, 65535]).unwrap(); // grey: saturation 0
    let square = part(&s.ui, p, PickerPart::Square);
    s.ui.focus(square).unwrap();
    assert!(press(&mut s.ui, BK_K_RIGHT, Mods::NONE));
    assert!((s.ui.color_picker_hsv(p).unwrap()[1] - 0.01).abs() < 1e-12);
    press(&mut s.ui, BK_K_UP, Mods::SHIFT);
    let v = s.ui.color_picker_hsv(p).unwrap()[2];
    assert!((v - (32768.0 / 65535.0 + 0.1)).abs() < 1e-12, "{v}");
    let hue = part(&s.ui, p, PickerPart::Hue);
    s.ui.focus(hue).unwrap();
    let h0 = s.ui.color_picker_hsv(p).unwrap()[0]; // the grey kept the orange's hue
    press(&mut s.ui, BK_K_DOWN, Mods::SHIFT);
    assert_eq!(s.ui.color_picker_hsv(p).unwrap()[0], h0 + 10.0);
    for _ in 0..5 {
        press(&mut s.ui, BK_K_UP, Mods::SHIFT);
    }
    assert_eq!(s.ui.color_picker_hsv(p).unwrap()[0], 0.0, "kept at 0");
    let alpha = part(&s.ui, p, PickerPart::Alpha);
    s.ui.focus(alpha).unwrap();
    press(&mut s.ui, BK_K_DOWN, Mods::NONE);
    assert_eq!(s.ui.color_picker_value(p).unwrap()[3], 64880);
    // Tab: square, hue, alpha, then the fields row by row (R, H, G, S, B, V, A, #).
    s.ui.focus(square).unwrap();
    let order = [
        PickerPart::Hue,
        PickerPart::Alpha,
        PickerPart::Red,
        PickerPart::HueField,
        PickerPart::Green,
        PickerPart::Saturation,
        PickerPart::Blue,
        PickerPart::Value,
        PickerPart::Opacity,
        PickerPart::Hex,
    ];
    for want in order {
        press(&mut s.ui, BK_K_TAB, Mods::NONE);
        assert_eq!(s.ui.focused(), Some(part(&s.ui, p, want)), "{want:?}");
    }
    // Swatches and the old and new colours do not take the focus.
    assert_eq!(s.ui.focus(part(&s.ui, p, PickerPart::Old)), Err(UiError::WrongKind));
}

#[test]
fn the_colour_dialog_answers_and_remembers_recent_colours() {
    let mut s = picker_scene(700, 420, 1.0);
    s.ui.set_recent_colors(&[]).unwrap();
    s.ui.focus(s.button).unwrap();
    let d = s.ui.color_dialog("Fill colour", [10, 20, 30, 255], 8).unwrap();
    let p = s.ui.dialog_color_picker(d).unwrap();
    assert_eq!(s.ui.dialogs(), vec![d]);
    assert_eq!(s.ui.focused(), Some(part(&s.ui, p, PickerPart::Square)), "the square takes the focus");
    // The hex field and Enter: the field takes the text, then OK closes the dialog.
    let hex = part(&s.ui, p, PickerPart::Hex);
    s.ui.focus(hex).unwrap();
    press(&mut s.ui, BK_K_A, Mods::CTRL);
    s.ui.type_text("#336699");
    press(&mut s.ui, BK_K_RETURN, Mods::NONE);
    let ev: Vec<(WidgetId, UiEventKind)> = events(&mut s.ui).into_iter().map(|e| (e.widget, e.kind)).collect();
    let ok = s.ui.dialog_default(d).unwrap();
    assert_eq!(
        ev,
        vec![(p, UiEventKind::Changed), (ok, UiEventKind::Clicked), (d, UiEventKind::DialogClosed { result: 1 })]
    );
    assert_eq!(s.ui.color_picker_value(p), Some([0x33, 0x66, 0x99, 255]), "readable after it closed");
    assert_eq!(s.ui.recent_colors(), &[[0x3333, 0x6666, 0x9999, 65535]]);
    assert_eq!(s.ui.focused(), Some(s.button));
    // The scene's picker shows the new recent colour.
    s.ui.layout();
    assert_eq!(s.ui.color_picker_swatch_widgets(s.picker).unwrap().len(), PRESETS.len() + 1);
    // Opened again and cancelled: no new recent colour; the dialog stays until removed.
    s.ui.open_dialog(d).unwrap();
    press(&mut s.ui, BK_K_ESCAPE, Mods::NONE);
    assert_eq!(events(&mut s.ui).last().unwrap().kind, UiEventKind::DialogClosed { result: 2 });
    assert_eq!(s.ui.recent_colors().len(), 1);
    s.ui.remove(d).unwrap();
    assert!(!s.ui.contains(p));
    // Recent colours: newest first, no repeats, at most 16; as text.
    for i in 0..20u16 {
        s.ui.add_recent_color([i, i, i, 65535]);
    }
    s.ui.add_recent_color([5, 5, 5, 65535]);
    let r = s.ui.recent_colors().to_vec();
    assert_eq!(r.len(), 16);
    assert_eq!(r[0], [5, 5, 5, 65535]);
    assert_eq!(r[1], [19, 19, 19, 65535]);
    let text = s.ui.recent_colors_text();
    assert!(text.starts_with("#000500050005\n#001300130013\n"), "{text}");
    s.ui.set_recent_colors_text("#ff0000\n\n  #00ff0080 \n").unwrap();
    assert_eq!(s.ui.recent_colors(), &[[65535, 0, 0, 65535], [0, 65535, 0, 0x8080]]);
    assert!(s.ui.set_recent_colors_text("#ff0000\nnope\n").is_err());
    assert_eq!(s.ui.recent_colors().len(), 2, "all or nothing");
    assert!(s.ui.set_recent_colors(&[[0; 4]; 17]).is_err());
}

#[test]
fn depth_changes_and_f32_values() {
    let mut ui = Ui::new(500, 400);
    let p = ui.add_color_picker(ui.root(), [255, 128, 1, 0], 8).unwrap();
    assert_eq!(ui.color_picker_f32(p), Some([1.0, 128.0 / 255.0, 1.0 / 255.0, 0.0]));
    ui.set_color_picker_depth(p, 16).unwrap();
    assert_eq!(ui.color_picker_value(p), Some([65535, 32896, 257, 0]), "8 to 16 bits is exact");
    assert_eq!(ui.text(ui.color_picker_part(p, PickerPart::Hex).unwrap()), Some("#ffff808001010000"));
    ui.set_color_picker_value(p, [0x8080, 0x7f7f, 0x80, 65535]).unwrap();
    ui.set_color_picker_depth(p, 8).unwrap();
    assert_eq!(ui.color_picker_value(p), Some([128, 127, 0, 255]), "16 to 8 bits rounds");
    ui.set_color_picker_f32(p, [0.5, 1.5, -1.0, 0.25]).unwrap();
    assert_eq!(ui.color_picker_value(p), Some([128, 255, 0, 64]));
    // Every 16-bit code survives the f32 round trip.
    ui.set_color_picker_depth(p, 16).unwrap();
    for v in (0..=65535u16).step_by(97).chain([65535]) {
        ui.set_color_picker_value(p, [v, 65535 - v, v / 3, v]).unwrap();
        let f = ui.color_picker_f32(p).unwrap();
        ui.set_color_picker_f32(p, f).unwrap();
        assert_eq!(ui.color_picker_value(p), Some([v, 65535 - v, v / 3, v]));
    }
    assert!(ui.set_color_picker_f32(p, [f32::NAN, 0.0, 0.0, 1.0]).is_err());
    assert!(ui.set_color_picker_f32(p, [f32::INFINITY, 0.0, 0.0, 1.0]).is_err());
}

#[test]
fn owned_images_are_numbered_from_the_top_half_and_freed_with_their_widget() {
    let mut ui = Ui::new(500, 400);
    let reg = ui.register_image(&Surface::new(2, 2)).unwrap();
    assert_eq!(reg.0, 1);
    assert_eq!(ui.owned_image_count(), 0);
    let a = ui.add_color_picker(ui.root(), [0, 0, 0, 255], 8).unwrap();
    let n = ui.owned_image_count();
    assert_eq!(n, 5, "square, two strips, old and new");
    let first = ImageId(0x8000_0000);
    assert_eq!(ui.image_owner(first), Some(a));
    assert_eq!(ui.image_owner(reg), None);
    assert!(ui.image_pixels(first).is_some() && ui.image_pixels(reg).is_some());
    assert!(matches!(ui.update_image(first, &Surface::new(1, 1)), Err(UiError::InvalidValue(_))));
    let b = ui.add_color_picker(ui.root(), [0, 0, 0, 255], 8).unwrap();
    assert_eq!(ui.owned_image_count(), 10);
    ui.remove(a).unwrap();
    assert_eq!(ui.owned_image_count(), 5);
    assert_eq!(ui.image_pixels(first), None, "freed");
    assert_eq!(ui.image_owner(ImageId(0x8000_0005)), Some(b));
    // The lowest free ids are given out again.
    let c = ui.add_color_picker(ui.root(), [0, 0, 0, 255], 8).unwrap();
    assert_eq!(ui.image_owner(first), Some(c));
    ui.set_color_picker_swatches(c, &[Color::new(1, 2, 3, 255); 16]).unwrap();
    assert_eq!(ui.owned_image_count(), 26);
    ui.set_color_picker_swatches(c, &[]).unwrap();
    assert_eq!(ui.owned_image_count(), 10);
    ui.remove(b).unwrap();
    ui.remove(c).unwrap();
    assert_eq!(ui.owned_image_count(), 0);
    // A widget given an owned image that goes away draws nothing for it.
    assert_eq!(ui.image_pixels(ImageId(u32::MAX)), None);
    assert_eq!(ui.image_owner(ImageId(u32::MAX)), None);
}

#[test]
fn wrong_calls_fail_cleanly() {
    let mut ui = Ui::new(400, 300);
    let root = ui.root();
    assert!(matches!(ui.add_color_picker(root, [256, 0, 0, 0], 8), Err(UiError::InvalidValue(_))));
    assert!(matches!(ui.add_color_picker(root, [0; 4], 12), Err(UiError::InvalidValue(_))));
    let p = ui.add_color_picker(root, [0; 4], 8).unwrap();
    assert!(ui.set_color_picker_value(p, [0, 0, 300, 0]).is_err());
    assert!(ui.set_color_picker_depth(p, 0).is_err());
    assert!(ui.set_color_picker_swatches(p, &[Color::new(0, 0, 0, 0); 17]).is_err());
    assert_eq!(ui.set_color_picker_value(root, [0; 4]), Err(UiError::WrongKind));
    assert_eq!(ui.color_picker_value(root), None);
    assert_eq!(ui.color_picker_part(root, PickerPart::Hex), None);
    // Its parts cannot be removed or added to; the picker itself takes no children.
    let square = ui.color_picker_part(p, PickerPart::Square).unwrap();
    let row = ui.parent(square).unwrap();
    assert_eq!(ui.remove(square), Err(UiError::WrongKind));
    assert_eq!(ui.add_button(row, "x"), Err(UiError::NotAContainer));
    assert_eq!(ui.add_button(p, "x"), Err(UiError::NotAContainer));
    // Hostile sizes and scales draw without trouble.
    for (w, h, scale) in [(0, 0, 1.0), (1, 1, 16.0), (4000, 30, 0.25), (300, 3000, 3.0)] {
        ui.set_viewport(w, h);
        ui.set_scale(scale).unwrap();
        let mut s = Surface::new(w.clamp(1, 512), h.clamp(1, 512));
        ui.draw(&mut s);
    }
    assert!(parse_color_text("#12345", 8).is_err());
}

#[test]
fn the_picker_through_the_theme_text() {
    let t = Theme::default();
    let text = t.to_text();
    assert!(text.contains("\ncolor_picker.normal.border = 96 106 146\n"));
    assert!(text.contains("\ncolor_picker.normal.text = 255 255 255\n"));
    assert_eq!(Theme::from_text(&text), Ok(t));
}

// ---- goldens ----

fn custom_theme() -> Theme {
    Theme::from_text(
        "brightkiln theme 1\n\
         color_picker.normal.background = 238 234 224\n\
         color_picker.normal.border = 120 100 70\n\
         color_picker.normal.text = 255 230 120\n\
         color_picker.padding = 8\n\
         label.normal.text = 40 36 30\n\
         dialog.normal.background = 250 248 240\n\
         dialog_title.normal.background = 160 120 60\n\
         dim = 250 240 220 64\n",
    )
    .unwrap()
}

/// The panel's picker with its hue strip focused, and a colour dialog over it (8 bits) with the pointer on a preset.
fn golden_shot(scale: f32, theme: Option<&Theme>) -> Surface {
    let (w, h) = ((460.0 * scale) as u32, (560.0 * scale) as u32);
    let mut s = picker_scene(w, h, scale);
    if let Some(t) = theme {
        s.ui.set_theme(*t).unwrap();
    }
    let hue = part(&s.ui, s.picker, PickerPart::Hue);
    s.ui.focus(hue).unwrap();
    let a = shot(&mut s.ui);
    let d = s.ui.color_dialog("Fill colour", [40, 120, 200, 200], 8).unwrap();
    let p = s.ui.dialog_color_picker(d).unwrap();
    s.ui.set_color_picker_swatches(p, &PRESETS[..3]).unwrap();
    let b = shot(&mut s.ui);
    let mut out = Surface::new(w * 2, h);
    out.blit(&a, 0, 0);
    out.blit(&b, w as i32, 0);
    out
}

fn compare_golden(name: &str, s: &Surface) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.png"));
    if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, imageio::encode_png(s).unwrap()).unwrap();
        return;
    }
    let expected =
        imageio::decode(&std::fs::read(&path).unwrap_or_else(|_| panic!("missing {}", path.display()))).unwrap();
    match s.diff(&expected) {
        Some((max, _)) if max <= 4 => {}
        other => {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&out).ok();
            std::fs::write(out.join(format!("{name}.png")), imageio::encode_png(s).unwrap()).ok();
            panic!("golden mismatch for {name}: {other:?}; actual saved to target/golden-failures");
        }
    }
}

#[test]
fn golden_picker() {
    let custom = custom_theme();
    for (scale, tag) in [(1.0f32, "1"), (1.5, "1_5"), (2.0, "2")] {
        compare_golden(&format!("ui_picker_{tag}"), &golden_shot(scale, None));
        compare_golden(&format!("ui_picker_custom_{tag}"), &golden_shot(scale, Some(&custom)));
    }
}
