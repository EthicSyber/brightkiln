use super::*;
use crate::gamepad::{BK_PAD_AXIS_LEFTX, BK_PAD_AXIS_TRIGGERRIGHT, BK_PAD_BUTTON_DPAD_LEFT, BK_PAD_BUTTON_DPAD_RIGHT};
use crate::gamepad::{BK_PAD_BUTTON_EAST, BK_PAD_BUTTON_SOUTH};
use crate::keys::{BK_K_A, BK_K_D, BK_K_LEFT, BK_K_RIGHT, BK_K_SPACE};

fn key(a: &mut Actions, k: i32, down: bool) {
    a.handle(RawInput::Key { key: k, down });
}

fn axis(a: &mut Actions, pad: u32, ax: i32, value: f32) {
    a.handle(RawInput::PadAxis { pad, axis: ax, value });
}

fn edges(a: &Actions, id: ActionId) -> (bool, bool, bool) {
    (a.down(id), a.pressed(id), a.released(id))
}

#[test]
fn names_are_checked_and_unique() {
    let mut a = Actions::new();
    let j = a.add_button("jump").unwrap();
    assert_eq!(a.id("jump"), Some(j));
    assert!(a.add_axis("jump").is_err());
    assert!(a.add_button("").is_err());
    assert!(a.add_button("has space").is_err());
    assert!(a.add_button(&"x".repeat(BK_ACTION_MAX_NAME + 1)).is_err());
    let m = a.add_axis("move.x-2_b").unwrap();
    assert_eq!(a.ids().collect::<Vec<_>>(), vec![j, m]);
    assert_eq!((a.name(m), a.kind(m)), (Some("move.x-2_b"), Some(ActionKind::Axis)));
    assert_eq!(a.name(ActionId(9)), None);
}

#[test]
fn bindings_are_validated() {
    let mut a = Actions::new();
    let j = a.add_button("jump").unwrap();
    let m = a.add_axis("move").unwrap();
    assert!(a.bind(j, Binding::Key(0)).is_err());
    assert!(a.bind(j, Binding::Mouse(0)).is_err());
    assert!(a.bind(j, Binding::Mouse(6)).is_err());
    assert!(a.bind(j, Binding::PadButton(BK_PAD_BUTTON_COUNT)).is_err());
    assert!(a.bind(j, Binding::PadAxis(BK_PAD_AXIS_COUNT, Half::Whole)).is_err());
    assert!(a.bind(j, Binding::Keys(BK_K_A, BK_K_D)).is_err(), "pairs are for axes");
    assert!(a.bind(m, Binding::Keys(BK_K_A, BK_K_A)).is_err());
    a.bind(m, Binding::Keys(BK_K_A, BK_K_D)).unwrap();
    a.bind(m, Binding::Keys(BK_K_A, BK_K_D)).unwrap(); // twice: no duplicate
    assert_eq!(a.bindings(m), &[Binding::Keys(BK_K_A, BK_K_D)]);
    assert!(a.bind(ActionId(7), Binding::Key(BK_K_A)).is_err());
    for k in &crate::keys::KEYS[..BK_ACTION_MAX_BINDINGS - 1] {
        a.bind(m, Binding::Key(k.code)).unwrap();
    }
    assert!(a.bind(m, Binding::Key(crate::keys::KEYS[40].code)).is_err(), "full");
    assert_eq!(a.bindings(m).len(), BK_ACTION_MAX_BINDINGS);
}

#[test]
fn button_edges_follow_events_and_freeze_at_update() {
    let mut a = Actions::new();
    let j = a.add_button("jump").unwrap();
    a.bind(j, Binding::Key(BK_K_SPACE)).unwrap();
    key(&mut a, BK_K_SPACE, true);
    assert_eq!(edges(&a, j), (false, false, false), "nothing until update");
    a.update();
    assert_eq!(edges(&a, j), (true, true, false));
    assert_eq!(a.value(j), 1.0);
    a.update();
    assert_eq!(edges(&a, j), (true, false, false));
    key(&mut a, BK_K_SPACE, false);
    a.update();
    assert_eq!(edges(&a, j), (false, false, true));
    // a tap between two updates
    key(&mut a, BK_K_SPACE, true);
    key(&mut a, BK_K_SPACE, false);
    a.update();
    assert_eq!(edges(&a, j), (false, true, true));
    a.update();
    assert_eq!(edges(&a, j), (false, false, false));
}

#[test]
fn any_binding_holds_a_button() {
    let mut a = Actions::new();
    let j = a.add_button("jump").unwrap();
    a.bind(j, Binding::Key(BK_K_SPACE)).unwrap();
    a.bind(j, Binding::Mouse(1)).unwrap();
    a.bind(j, Binding::PadButton(BK_PAD_BUTTON_SOUTH)).unwrap();
    key(&mut a, BK_K_SPACE, true);
    a.handle(RawInput::Mouse { button: 1, down: true });
    a.handle(RawInput::PadButton { pad: 3, button: BK_PAD_BUTTON_SOUTH, down: true });
    key(&mut a, BK_K_SPACE, false);
    a.handle(RawInput::Mouse { button: 1, down: false });
    a.update();
    assert_eq!(edges(&a, j), (true, true, false), "still held on the pad");
    a.handle(RawInput::PadButton { pad: 3, button: BK_PAD_BUTTON_SOUTH, down: false });
    a.update();
    assert_eq!(edges(&a, j), (false, false, true));
}

#[test]
fn axis_from_keys_stick_and_buttons() {
    let mut a = Actions::new();
    let m = a.add_axis("move").unwrap();
    a.bind(m, Binding::Keys(BK_K_LEFT, BK_K_RIGHT)).unwrap();
    a.bind(m, Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Whole)).unwrap();
    a.bind(m, Binding::PadButtons(BK_PAD_BUTTON_DPAD_LEFT, BK_PAD_BUTTON_DPAD_RIGHT)).unwrap();
    key(&mut a, BK_K_LEFT, true);
    a.update();
    assert_eq!(a.value(m), -1.0);
    key(&mut a, BK_K_RIGHT, true);
    a.update();
    assert_eq!(a.value(m), 0.0, "both keys cancel");
    key(&mut a, BK_K_LEFT, false);
    key(&mut a, BK_K_RIGHT, false);
    axis(&mut a, 1, BK_PAD_AXIS_LEFTX, 0.3);
    a.update();
    assert_eq!(a.value(m), 0.3);
    assert!(!a.down(m), "below the threshold");
    axis(&mut a, 2, BK_PAD_AXIS_LEFTX, -0.7);
    a.update();
    assert_eq!(a.value(m), -0.7, "the pad pushed furthest wins");
    assert_eq!(edges(&a, m), (true, true, false));
    a.handle(RawInput::PadButton { pad: 1, button: BK_PAD_BUTTON_DPAD_RIGHT, down: true });
    a.update();
    assert_eq!(a.value(m), 1.0, "the binding pushed furthest wins");
    a.handle(RawInput::PadRemoved { pad: 1 });
    a.update();
    assert_eq!(a.value(m), -0.7);
    a.handle(RawInput::PadRemoved { pad: 2 });
    a.update();
    assert_eq!(edges(&a, m), (false, false, true));
    assert_eq!(a.value(m), 0.0);
}

#[test]
fn deadzone_and_threshold() {
    let mut a = Actions::new();
    let t = a.add_axis("throttle").unwrap();
    a.bind(t, Binding::PadAxis(BK_PAD_AXIS_TRIGGERRIGHT, Half::Whole)).unwrap();
    assert!(a.set_deadzone(t, 1.0).is_err() && a.set_deadzone(t, -0.1).is_err());
    assert!(
        a.set_threshold(t, 0.0).is_err() && a.set_threshold(t, 1.5).is_err() && a.set_threshold(t, f32::NAN).is_err()
    );
    a.set_deadzone(t, 0.2).unwrap();
    axis(&mut a, 1, BK_PAD_AXIS_TRIGGERRIGHT, 0.2);
    a.update();
    assert_eq!(a.value(t), 0.0);
    axis(&mut a, 1, BK_PAD_AXIS_TRIGGERRIGHT, 0.6);
    a.update();
    assert!((a.value(t) - 0.5).abs() < 1e-6);
    assert!(a.down(t), "0.5 reaches the default threshold");
    a.set_threshold(t, 0.75).unwrap();
    a.update();
    assert_eq!(edges(&a, t), (false, false, false), "settings changes make no edges");
    axis(&mut a, 1, BK_PAD_AXIS_TRIGGERRIGHT, 2.0); // clamped
    a.update();
    assert_eq!(a.value(t), 1.0);
    assert!(a.pressed(t));
    axis(&mut a, 1, BK_PAD_AXIS_TRIGGERRIGHT, f32::NAN);
    a.update();
    assert_eq!(a.value(t), 0.0);
}

#[test]
fn axis_halves_drive_buttons() {
    let mut a = Actions::new();
    let l = a.add_button("left").unwrap();
    let r = a.add_axis("right_amount").unwrap();
    a.bind(l, Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Negative)).unwrap();
    a.bind(r, Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Positive)).unwrap();
    axis(&mut a, 1, BK_PAD_AXIS_LEFTX, -0.4);
    a.update();
    assert!(!a.down(l));
    axis(&mut a, 1, BK_PAD_AXIS_LEFTX, -0.5);
    a.update();
    assert_eq!((a.down(l), a.value(l), a.value(r)), (true, 1.0, 0.0));
    axis(&mut a, 1, BK_PAD_AXIS_LEFTX, 0.8);
    a.update();
    assert_eq!((a.down(l), a.released(l), a.value(r)), (false, true, 0.8));
}

#[test]
fn focus_loss_releases_keys_and_mouse_but_not_pads() {
    let mut a = Actions::new();
    let j = a.add_button("jump").unwrap();
    let f = a.add_button("fire").unwrap();
    a.bind(j, Binding::Key(BK_K_SPACE)).unwrap();
    a.bind(j, Binding::Mouse(3)).unwrap();
    a.bind(f, Binding::PadButton(BK_PAD_BUTTON_EAST)).unwrap();
    key(&mut a, BK_K_SPACE, true);
    a.handle(RawInput::Mouse { button: 3, down: true });
    a.handle(RawInput::PadButton { pad: 1, button: BK_PAD_BUTTON_EAST, down: true });
    a.update();
    a.handle(RawInput::FocusLost);
    a.update();
    assert_eq!(edges(&a, j), (false, false, true));
    assert!(a.down(f));
}

#[test]
fn binding_changes_make_no_edges() {
    let mut a = Actions::new();
    let j = a.add_button("jump").unwrap();
    key(&mut a, BK_K_A, true);
    a.update();
    a.bind(j, Binding::Key(BK_K_A)).unwrap();
    a.update();
    assert_eq!(edges(&a, j), (true, false, false));
    assert!(a.unbind(j, Binding::Key(BK_K_A)));
    assert!(!a.unbind(j, Binding::Key(BK_K_A)));
    a.update();
    assert_eq!(edges(&a, j), (false, false, false));
    a.bind(j, Binding::Key(BK_K_A)).unwrap();
    a.clear_bindings(j);
    key(&mut a, BK_K_A, false);
    a.update();
    assert_eq!(edges(&a, j), (false, false, false));
}

#[test]
fn pad_events_and_vector() {
    let mut a = Actions::new();
    let x = a.add_axis("x").unwrap();
    let y = a.add_axis("y").unwrap();
    a.bind(x, Binding::Keys(BK_K_A, BK_K_D)).unwrap();
    a.bind(y, Binding::PadAxis(crate::gamepad::BK_PAD_AXIS_LEFTY, Half::Whole)).unwrap();
    a.handle_pad(&PadEvent { kind: BK_PAD_EV_ADDED, pad: 4, control: 0, value: 0.0 });
    a.handle_pad(&PadEvent { kind: BK_PAD_EV_AXIS, pad: 4, control: crate::gamepad::BK_PAD_AXIS_LEFTY, value: 1.0 });
    key(&mut a, BK_K_D, true);
    a.update();
    let (vx, vy) = a.vector(x, y);
    assert!((vx - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6 && (vy - vx).abs() < 1e-6);
    a.handle_pad(&PadEvent { kind: BK_PAD_EV_REMOVED, pad: 4, control: 0, value: 0.0 });
    a.handle_pad(&PadEvent { kind: 99, pad: 4, control: 0, value: 0.0 });
    a.update();
    assert_eq!(a.vector(x, y), (1.0, 0.0));
}

#[test]
fn junk_input_is_ignored() {
    let mut a = Actions::new();
    let j = a.add_button("j").unwrap();
    a.bind(j, Binding::Mouse(5)).unwrap();
    for i in [
        RawInput::Key { key: 0, down: true },
        RawInput::Mouse { button: 0, down: true },
        RawInput::Mouse { button: 33, down: true },
        RawInput::PadButton { pad: 1, button: -1, down: true },
        RawInput::PadButton { pad: 1, button: 99, down: true },
        RawInput::PadAxis { pad: 1, axis: 6, value: 1.0 },
    ] {
        a.handle(i);
    }
    a.update();
    assert!(!a.down(j));
    assert!(!a.down(ActionId(5)) && !a.pressed(ActionId(5)) && a.value(ActionId(5)) == 0.0);
}

#[cfg(feature = "window")]
#[test]
fn window_events() {
    use crate::{InputEvent, BK_EV_FOCUSLOST, BK_EV_KEYDOWN, BK_EV_KEYUP, BK_EV_MOUSEDOWN, BK_EV_MOUSEMOTION};
    let ev = |kind, a, c| InputEvent { kind, a, c, ..InputEvent::default() };
    let mut a = Actions::new();
    let j = a.add_button("jump").unwrap();
    a.bind(j, Binding::Key(BK_K_SPACE)).unwrap();
    a.bind(j, Binding::Mouse(2)).unwrap();
    a.handle_event(&ev(BK_EV_KEYDOWN, BK_K_SPACE, 0));
    a.update();
    assert!(a.pressed(j));
    a.handle_event(&ev(BK_EV_KEYDOWN, BK_K_SPACE, 1)); // auto-repeat
    a.handle_event(&ev(BK_EV_MOUSEMOTION, 5, 0));
    a.update();
    assert_eq!(edges(&a, j), (true, false, false));
    a.handle_event(&ev(BK_EV_MOUSEDOWN, 2, 0)); // held throughout: no edges
    a.handle_event(&ev(BK_EV_KEYUP, BK_K_SPACE, 0));
    a.update();
    assert_eq!(edges(&a, j), (true, false, false));
    a.handle_event(&ev(BK_EV_FOCUSLOST, 0, 0));
    a.update();
    assert_eq!(edges(&a, j), (false, false, true));
}
