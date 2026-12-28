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

// ---- bindings text ----

#[test]
fn bindings_text_reads_the_proposed_shape() {
    let mut a = Actions::new();
    let text = "# controls\nbutton jump = key space, pad south, mouse left  # trailing\n\
                axis move_x (deadzone 0.2) = keys a d, pad left_x, pads dpad_left dpad_right\n\n\
                axis throttle = pad trigger_right; button menu (threshold 0.7, deadzone 0.1) = pad left_y-, key kp_enter\n\
                button idle = none";
    a.load(text).unwrap();
    let id = |n| a.id(n).unwrap();
    assert_eq!(
        a.bindings(id("jump")),
        &[Binding::Key(BK_K_SPACE), Binding::PadButton(BK_PAD_BUTTON_SOUTH), Binding::Mouse(1)]
    );
    assert_eq!(
        a.bindings(id("move_x")),
        &[
            Binding::Keys(BK_K_A, BK_K_D),
            Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Whole),
            Binding::PadButtons(BK_PAD_BUTTON_DPAD_LEFT, BK_PAD_BUTTON_DPAD_RIGHT)
        ]
    );
    assert_eq!((a.kind(id("move_x")), a.deadzone(id("move_x"))), (Some(ActionKind::Axis), Some(0.2)));
    assert_eq!(a.bindings(id("throttle")), &[Binding::PadAxis(BK_PAD_AXIS_TRIGGERRIGHT, Half::Whole)]);
    let m = id("menu");
    assert_eq!((a.threshold(m), a.deadzone(m)), (Some(0.7), Some(0.1)));
    assert_eq!(a.bindings(m), &[Binding::PadAxis(1, Half::Negative), Binding::Key(crate::keys::BK_K_KP_ENTER)]);
    assert!(a.bindings(id("idle")).is_empty());
    assert_eq!(
        a.save(),
        "button jump = key space, pad south, mouse left\n\
         axis move_x (deadzone 0.2) = keys a d, pad left_x, pads dpad_left dpad_right\n\
         axis throttle = pad trigger_right\n\
         button menu (deadzone 0.1, threshold 0.7) = pad left_y-, key kp_enter\n\
         button idle = none\n"
    );
}

#[test]
fn loading_replaces_listed_actions_and_keeps_the_rest() {
    let mut a = Actions::new();
    let j = a.add_button("jump").unwrap();
    let f = a.add_button("fire").unwrap();
    a.bind(j, Binding::Key(BK_K_A)).unwrap();
    a.bind(f, Binding::Key(BK_K_D)).unwrap();
    a.set_deadzone(j, 0.3).unwrap();
    key(&mut a, BK_K_SPACE, true);
    a.update();
    a.load("button jump = key space\naxis new = keys left right").unwrap();
    assert_eq!(a.bindings(j), &[Binding::Key(BK_K_SPACE)]);
    assert_eq!(a.deadzone(j), Some(0.0), "unlisted settings go back to the defaults");
    assert_eq!(a.bindings(f), &[Binding::Key(BK_K_D)], "fire is not listed");
    assert_eq!(a.id("new"), Some(ActionId(2)));
    a.update();
    assert_eq!(edges(&a, j), (true, false, false), "loading makes no edge");
    // a kind clash, or any error, changes nothing
    let before = a.save();
    assert!(a
        .load("button other = key a\naxis fire = keys a d")
        .unwrap_err()
        .message
        .contains("line 2: \"fire\" is a button"));
    assert_eq!(a.save(), before);
    assert_eq!(a.id("other"), None);
}

#[test]
fn bindings_text_errors_name_the_line() {
    let cases = [
        ("jump = key a", "line 1: \"jump\" does not start"),
        ("buttons jump = key a", "line 1: \"buttons jump\" does not start"),
        ("button jump key a", "line 1: \"button jump key a\" is not"),
        ("button = key a", "line 1: an action name must be"),
        ("button ju mp = key a", "line 1: action name \"ju mp\""),
        ("\nbutton jump = key spacebar", "line 2: \"spacebar\" is not a key name"),
        ("button jump = key SPACE", "line 1: \"SPACE\" is not a key name"),
        ("button jump = key", "line 1: \"key\" is not \"key NAME\""),
        ("button jump = key a,", "line 1: \"\" is not a binding"),
        ("button jump = mouse wheel", "line 1: \"wheel\" is not a mouse button"),
        ("button jump = pad left_z", "line 1: \"left_z\" is not a standard pad button or axis"),
        ("button jump = pad south+", "line 1: \"south+\" is not"),
        ("button jump = joy 1", "line 1: \"joy 1\" is not a binding"),
        ("button jump = keys a d", "line 1: \"jump\" is a button action"),
        ("axis x = keys a a", "line 1: the two keys of a pair must differ"),
        ("axis x = pads south left_x", "line 1: \"left_x\" is not a standard pad button"),
        ("axis x (deadzone 1) = none", "line 1: \"1\" is not a deadzone"),
        ("axis x (threshold 0) = none", "line 1: \"0\" is not a threshold"),
        ("axis x (threshold nan) = none", "line 1: \"nan\" is not a threshold"),
        ("axis x (deadzone 0.1, deadzone 0.2) = none", "line 1: \"deadzone 0.2\" is not a setting"),
        ("axis x (speed 2) = none", "line 1: \"speed 2\" is not a setting"),
        ("axis x (deadzone 0.1 = none", "has no closing"),
        ("axis x = none; button x = none", "line 2: \"x\" is listed twice"),
    ];
    for (text, want) in cases {
        let e = Actions::new().load(text).unwrap_err();
        assert!(e.message.contains(want) && e.message.starts_with("bindings text, line"), "{text:?} gave {e:?}");
    }
    let many: Vec<String> = crate::keys::KEYS[..BK_ACTION_MAX_BINDINGS + 1]
        .iter()
        .map(|k| format!("key {}", key_name(k.code).unwrap()))
        .collect();
    let e = Actions::new().load(&format!("button b = {}", many.join(", "))).unwrap_err();
    assert!(e.message.contains("at most"), "{e}");
    // repeats count once
    Actions::new().load("button b = key a, key a").unwrap();
}

#[test]
fn every_input_has_a_name_that_reads_back() {
    let mut all: Vec<Binding> = crate::keys::KEYS.iter().map(|k| Binding::Key(k.code)).collect();
    all.extend((1..=BK_ACTION_MAX_MOUSE_BUTTON).map(Binding::Mouse));
    all.extend((0..BK_PAD_BUTTON_COUNT).map(Binding::PadButton));
    for ax in 0..BK_PAD_AXIS_COUNT {
        all.extend([Half::Whole, Half::Positive, Half::Negative].map(|h| Binding::PadAxis(ax, h)));
    }
    all.push(Binding::Keys(BK_K_LEFT, BK_K_RIGHT));
    all.push(Binding::PadButtons(BK_PAD_BUTTON_EAST, BK_PAD_BUTTON_SOUTH));
    for b in all {
        let text = b.to_string();
        assert_eq!(text.parse::<Binding>(), Ok(b), "{text}");
        assert!(!text.contains([',', ';', '#', '=']), "{text}");
    }
    assert_eq!(Binding::Key(9999).to_string(), "key #9999");
    assert!("key #9999".parse::<Binding>().is_err());
}

#[test]
fn saved_text_round_trips() {
    let mut rng = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |n: u64| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng % n
    };
    let keys = crate::keys::KEYS;
    for _ in 0..300 {
        let mut a = Actions::new();
        for i in 0..next(6) {
            let axis = next(2) == 1;
            let id = if axis { a.add_axis(&format!("a.{i}-x")) } else { a.add_button(&format!("b_{i}")) }.unwrap();
            if next(2) == 1 {
                a.set_deadzone(id, next(1000) as f32 / 1000.0 * 0.999).unwrap();
            }
            if next(2) == 1 {
                a.set_threshold(id, (1 + next(1000)) as f32 / 1000.0).unwrap();
            }
            for _ in 0..next(8) {
                let b = match next(6) {
                    0 => Binding::Key(keys[next(keys.len() as u64) as usize].code),
                    1 => Binding::Mouse(1 + next(5) as i32),
                    2 => Binding::PadButton(next(BK_PAD_BUTTON_COUNT as u64) as i32),
                    3 => Binding::PadAxis(
                        next(BK_PAD_AXIS_COUNT as u64) as i32,
                        [Half::Whole, Half::Positive, Half::Negative][next(3) as usize],
                    ),
                    4 => Binding::Keys(keys[next(10) as usize].code, keys[10 + next(10) as usize].code),
                    _ => Binding::PadButtons(next(10) as i32, 10 + next(10) as i32),
                };
                let _ = a.bind(id, b);
            }
        }
        let text = a.save();
        let mut b = Actions::new();
        b.load(&text).unwrap();
        assert_eq!(b.save(), text);
        for id in a.ids() {
            assert_eq!(a.bindings(id), b.bindings(id));
            assert_eq!((a.kind(id), a.deadzone(id), a.threshold(id)), (b.kind(id), b.deadzone(id), b.threshold(id)));
        }
        // loading into the actions it came from changes nothing
        a.load(&text).unwrap();
        assert_eq!(a.save(), text);
    }
}

// ---- conflicts ----

#[test]
fn conflicts_find_shared_inputs() {
    let mut a = Actions::new();
    a.load("button jump = key space, pad south\naxis move = keys a d, pad left_x\nbutton up = pad left_y-\nbutton right = pad left_x+")
        .unwrap();
    let id = |n| a.id(n).unwrap();
    assert_eq!(a.conflicts(Binding::Key(BK_K_SPACE)), vec![id("jump")]);
    assert_eq!(a.conflicts(Binding::Key(BK_K_D)), vec![id("move")], "half of a pair");
    assert_eq!(a.conflicts(Binding::Keys(BK_K_SPACE, BK_K_A)), vec![id("jump"), id("move")]);
    assert_eq!(a.conflicts(Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Negative)), vec![id("move")]);
    assert_eq!(a.conflicts(Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Positive)), vec![id("move"), id("right")]);
    assert_eq!(a.conflicts(Binding::PadAxis(1, Half::Positive)), vec![], "the other half");
    assert_eq!(a.conflicts(Binding::PadAxis(1, Half::Whole)), vec![id("up")]);
    assert_eq!(a.conflicts(Binding::Mouse(1)), vec![]);
}

// ---- listen ----

#[test]
fn listen_hears_a_fresh_key_and_swallows_it() {
    let mut a = Actions::new();
    let j = a.add_button("jump").unwrap();
    a.bind(j, Binding::Key(BK_K_A)).unwrap();
    key(&mut a, BK_K_D, true); // held before listening
    a.listen();
    assert!(a.listening());
    key(&mut a, BK_K_D, true); // a repeat of a held key is not fresh
    assert!(a.listening());
    key(&mut a, BK_K_A, true);
    assert!(!a.listening());
    a.update();
    assert_eq!(edges(&a, j), (false, false, false), "the key heard fires nothing");
    assert_eq!(a.take_listened(), Some(Binding::Key(BK_K_A)));
    assert_eq!(a.take_listened(), None);
    key(&mut a, BK_K_SPACE, true); // not listening any more: nothing heard
    assert_eq!(a.take_listened(), None);
    // bind what was heard while it is still held: still no edge, and none when let go
    a.bind(j, Binding::Key(BK_K_SPACE)).unwrap();
    key(&mut a, BK_K_A, false);
    a.update();
    assert_eq!(edges(&a, j), (true, false, false), "space is held; a is let go without a release");
    key(&mut a, BK_K_SPACE, false);
    a.update();
    assert_eq!(edges(&a, j), (false, false, true));
    // the key held from before can be heard once pressed again
    key(&mut a, BK_K_D, false);
    a.listen();
    key(&mut a, BK_K_D, true);
    assert_eq!(a.take_listened(), Some(Binding::Key(BK_K_D)));
    // after that, the key works normally
    key(&mut a, BK_K_D, false);
    a.bind(j, Binding::Key(BK_K_D)).unwrap();
    key(&mut a, BK_K_D, true);
    a.update();
    assert_eq!(edges(&a, j), (true, true, false));
}

#[test]
fn listen_hears_mouse_and_pad_buttons_and_can_be_cancelled() {
    let mut a = Actions::new();
    a.listen();
    a.handle(RawInput::Mouse { button: 6, down: true }); // not bindable: goes through
    assert!(a.listening());
    a.handle(RawInput::Mouse { button: 3, down: true });
    assert_eq!(a.take_listened(), Some(Binding::Mouse(3)));

    a.handle(RawInput::PadButton { pad: 1, button: BK_PAD_BUTTON_SOUTH, down: true });
    a.listen();
    a.handle(RawInput::PadButton { pad: 1, button: BK_PAD_BUTTON_SOUTH, down: true }); // held on that pad
    assert!(a.listening());
    a.handle(RawInput::PadButton { pad: 2, button: BK_PAD_BUTTON_SOUTH, down: true }); // fresh on another
    assert_eq!(a.take_listened(), Some(Binding::PadButton(BK_PAD_BUTTON_SOUTH)));

    a.listen();
    a.cancel_listen();
    assert!(!a.listening());
    key(&mut a, BK_K_A, true);
    assert_eq!(a.take_listened(), None);
    // listening again forgets an untaken result
    a.listen();
    key(&mut a, BK_K_D, true);
    a.listen();
    assert_eq!(a.take_listened(), None);
}

#[test]
fn listen_hears_axis_pushes() {
    let mut a = Actions::new();
    let s = a.add_axis("steer").unwrap();
    a.bind(s, Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Whole)).unwrap();
    axis(&mut a, 0, BK_PAD_AXIS_LEFTX, 0.4);
    a.update();
    a.listen();
    axis(&mut a, 0, BK_PAD_AXIS_LEFTX, 0.45); // not far enough
    assert!(a.listening());
    axis(&mut a, 0, BK_PAD_AXIS_LEFTX, -0.8);
    assert_eq!(a.take_listened(), Some(Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Negative)));
    assert_eq!(Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Negative).whole(), Binding::PadAxis(0, Half::Whole));
    a.update();
    assert_eq!(a.value(s), 0.0, "the axis heard reads as at rest");
    axis(&mut a, 0, BK_PAD_AXIS_LEFTX, -1.0);
    a.update();
    assert_eq!(a.value(s), 0.0, "until let go");
    axis(&mut a, 0, BK_PAD_AXIS_LEFTX, -0.2);
    a.update();
    assert_eq!(a.value(s), -0.2);

    // pushed past the mark one way already: only a push the other way is fresh
    axis(&mut a, 0, BK_PAD_AXIS_LEFTX, 0.9);
    a.listen();
    axis(&mut a, 0, BK_PAD_AXIS_LEFTX, 1.0);
    assert!(a.listening());
    axis(&mut a, 0, BK_PAD_AXIS_LEFTX, -0.9);
    assert_eq!(a.take_listened(), Some(Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Negative)));

    // a trigger is heard whole; removing the pad lets go of it
    a.listen();
    axis(&mut a, 3, BK_PAD_AXIS_TRIGGERRIGHT, 0.7);
    assert_eq!(a.take_listened(), Some(Binding::PadAxis(BK_PAD_AXIS_TRIGGERRIGHT, Half::Whole)));
    a.handle(RawInput::PadRemoved { pad: 3 });
    let t = a.add_axis("gas").unwrap();
    a.bind(t, Binding::PadAxis(BK_PAD_AXIS_TRIGGERRIGHT, Half::Whole)).unwrap();
    axis(&mut a, 3, BK_PAD_AXIS_TRIGGERRIGHT, 0.7);
    a.update();
    assert_eq!(a.value(t), 0.7);
}

#[test]
fn focus_loss_lets_go_of_a_held_back_key() {
    let mut a = Actions::new();
    let j = a.add_button("jump").unwrap();
    a.bind(j, Binding::Key(BK_K_A)).unwrap();
    a.listen();
    key(&mut a, BK_K_A, true);
    a.handle(RawInput::FocusLost); // the release will not arrive
    key(&mut a, BK_K_A, true);
    a.update();
    assert_eq!(edges(&a, j), (true, true, false));
}

#[test]
fn listen_for_suits_the_action() {
    let mut a = Actions::new();
    let steer = a.add_axis("steer").unwrap();
    let left = a.add_button("left").unwrap();
    assert!(a.listen_for(ActionId(9)).is_err());
    assert!(!a.listening(), "an unknown id starts nothing");

    // an axis action hears the whole stick axis
    a.listen_for(steer).unwrap();
    axis(&mut a, 0, BK_PAD_AXIS_LEFTX, -0.9);
    assert_eq!(a.take_listened(), Some(Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Whole)));
    axis(&mut a, 0, BK_PAD_AXIS_LEFTX, 0.0);

    // a button action hears the half pushed along
    a.listen_for(left).unwrap();
    axis(&mut a, 0, BK_PAD_AXIS_LEFTX, -0.9);
    assert_eq!(a.take_listened(), Some(Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Negative)));
    axis(&mut a, 0, BK_PAD_AXIS_LEFTX, 0.0);

    // plain listen afterwards forgets the action: halves again; keys and triggers are heard the same either way
    a.listen_for(steer).unwrap();
    a.listen();
    axis(&mut a, 0, BK_PAD_AXIS_LEFTX, 0.9);
    assert_eq!(a.take_listened(), Some(Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Positive)));
    a.listen_for(steer).unwrap();
    axis(&mut a, 0, BK_PAD_AXIS_TRIGGERRIGHT, 0.9);
    assert_eq!(a.take_listened(), Some(Binding::PadAxis(BK_PAD_AXIS_TRIGGERRIGHT, Half::Whole)));
    a.listen_for(left).unwrap();
    key(&mut a, BK_K_SPACE, true);
    assert_eq!(a.take_listened(), Some(Binding::Key(BK_K_SPACE)));

    // what was heard binds at once without an edge
    a.bind(steer, Binding::PadAxis(BK_PAD_AXIS_TRIGGERRIGHT, Half::Whole)).unwrap();
    a.update();
    assert_eq!((a.value(steer), a.pressed(steer)), (0.0, false));
}

#[test]
fn labels_for_players() {
    use crate::gamepad::{BK_PAD_KIND_NINTENDO, BK_PAD_KIND_PLAYSTATION, BK_PAD_KIND_XBOX};
    use crate::keys::{BK_K_F2, BK_K_LSHIFT, BK_K_PAGEUP};
    let l = |b: Binding| b.label();
    assert_eq!(l(Binding::Key(BK_K_SPACE)), "Space");
    assert_eq!(l(Binding::Key(BK_K_PAGEUP)), "Page Up");
    assert_eq!(l(Binding::Key(BK_K_LSHIFT)), "Left Shift");
    assert_eq!(l(Binding::Key(BK_K_F2)), "F2");
    assert_eq!(l(Binding::Keys(BK_K_A, BK_K_D)), "A / D");
    assert_eq!(l(Binding::Mouse(1)), "Mouse Left");
    assert_eq!(l(Binding::Mouse(5)), "Mouse Forward");
    assert_eq!(l(Binding::PadAxis(BK_PAD_AXIS_LEFTX, Half::Negative)), "Left Stick ←");
    assert_eq!(l(Binding::PadAxis(1, Half::Negative)), "Left Stick ↑");
    assert_eq!(l(Binding::PadAxis(3, Half::Whole)), "Right Stick Y");
    assert_eq!(l(Binding::PadAxis(BK_PAD_AXIS_TRIGGERRIGHT, Half::Whole)), "Right Trigger");
    assert_eq!(l(Binding::PadButton(BK_PAD_BUTTON_SOUTH)), "South Button");
    assert_eq!(l(Binding::PadButtons(BK_PAD_BUTTON_DPAD_LEFT, BK_PAD_BUTTON_DPAD_RIGHT)), "D-pad Left / D-pad Right");
    let south = Binding::PadButton(BK_PAD_BUTTON_SOUTH);
    assert_eq!(south.label_for(BK_PAD_KIND_XBOX), "A");
    assert_eq!(south.label_for(BK_PAD_KIND_PLAYSTATION), "Cross");
    assert_eq!(south.label_for(BK_PAD_KIND_NINTENDO), "B");
    assert_eq!(Binding::PadAxis(BK_PAD_AXIS_TRIGGERRIGHT, Half::Whole).label_for(BK_PAD_KIND_PLAYSTATION), "R2");
    assert_eq!(Binding::PadButton(BK_PAD_BUTTON_DPAD_LEFT).label_for(BK_PAD_KIND_XBOX), "D-pad Left");
    // every input has a non-empty label, and different inputs of one kind get different labels
    let mut seen = std::collections::HashSet::new();
    for k in crate::keys::KEYS {
        let s = l(Binding::Key(k.code));
        assert!(!s.is_empty() && !s.starts_with("Key #"), "{s}");
    }
    for kind in 0..4 {
        seen.clear();
        for b in 0..BK_PAD_BUTTON_COUNT {
            assert!(seen.insert(Binding::PadButton(b).label_for(kind)), "kind {kind} button {b}");
        }
        for ax in 0..BK_PAD_AXIS_COUNT {
            for h in [Half::Whole, Half::Positive, Half::Negative] {
                let s = Binding::PadAxis(ax, h).label_for(kind);
                if ax < 4 || h != Half::Positive {
                    assert!(seen.insert(s), "kind {kind} axis {ax} {h:?}");
                }
            }
        }
    }
    assert_eq!(l(Binding::Key(-5)), "Key #-5");
}

// ---- chords

use crate::keys::{BK_K_LCTRL, BK_K_LSHIFT, BK_K_LSUPER, BK_K_RCTRL, BK_K_S, BK_K_W};

fn chords() -> (Actions, ActionId, ActionId, ActionId) {
    let mut a = Actions::new();
    a.load("button down = key s; button save = key ctrl+s; button save_as = key ctrl+shift+s").unwrap();
    let ids = (a.id("down").unwrap(), a.id("save").unwrap(), a.id("save_as").unwrap());
    (a, ids.0, ids.1, ids.2)
}

fn held(a: &Actions, ids: &[ActionId]) -> Vec<bool> {
    ids.iter().map(|&i| a.down(i)).collect()
}

#[test]
fn chords_in_bindings_text() {
    let b: Binding = "key ctrl+s".parse().unwrap();
    assert_eq!(b, Binding::KeyChord(Mods::CTRL, BK_K_S));
    let b: Binding = "key super+shift+ctrl+s".parse().unwrap();
    assert_eq!(b.to_string(), "key ctrl+shift+super+s", "saved in one order");
    let b: Binding = "mouse alt+left".parse().unwrap();
    assert_eq!(b, Binding::MouseChord(Mods::ALT, 1));
    assert_eq!(b.to_string(), "mouse alt+left");
    for bad in ["key ctrl+ctrl+s", "key ctrl+", "key hyper+s", "key ctrl+lshift", "keys ctrl+a d", "pad ctrl+south"] {
        assert!(bad.parse::<Binding>().is_err(), "{bad}");
    }
    assert!(Binding::KeyChord(Mods::NONE, BK_K_S).validate().is_err());
    assert!(Binding::MouseChord(Mods::SHIFT, 6).validate().is_err());
    assert_eq!(Mods::from_bits(16), None);
    assert_eq!(Mods::from_bits(1 << 31), None);
    let bits = [Mods::SHIFT, Mods::CTRL, Mods::ALT, Mods::SUPER].map(Mods::bits);
    assert_eq!(bits, [crate::BK_MOD_SHIFT, crate::BK_MOD_CTRL, crate::BK_MOD_ALT, crate::BK_MOD_SUPER]);
    assert_eq!(bits, [1, 2, 4, 8]);
    assert_eq!(Mods::from_bits(3), Some(Mods::CTRL | Mods::SHIFT));
    let (a, ..) = chords();
    let text = a.save();
    assert!(text.contains("button save_as = key ctrl+shift+s"), "{text}");
    let mut again = Actions::new();
    again.load(&text).unwrap();
    assert_eq!(again.save(), text);
}

#[test]
fn the_most_specific_chord_wins() {
    let (mut a, d, s, sa) = chords();
    let all = [d, s, sa];
    key(&mut a, BK_K_S, true);
    a.update();
    assert_eq!(held(&a, &all), [true, false, false], "plain S");
    key(&mut a, BK_K_S, false);
    key(&mut a, BK_K_RCTRL, true);
    key(&mut a, BK_K_S, true);
    a.update();
    assert_eq!(held(&a, &all), [false, true, false], "Ctrl+S, from either Ctrl, outranks S");
    key(&mut a, BK_K_S, false);
    key(&mut a, BK_K_LSHIFT, true);
    key(&mut a, BK_K_S, true);
    a.update();
    assert_eq!(held(&a, &all), [false, false, true], "Ctrl+Shift+S outranks both");
    key(&mut a, BK_K_S, false);
    key(&mut a, BK_K_RCTRL, false);
    key(&mut a, BK_K_S, true);
    a.update();
    assert_eq!(held(&a, &all), [true, false, false], "nothing bound to Shift+S: plain S still fires");
}

#[test]
fn a_press_stays_as_decided() {
    let (mut a, d, s, _) = chords();
    key(&mut a, BK_K_S, true);
    key(&mut a, BK_K_LCTRL, true);
    a.update();
    assert_eq!(held(&a, &[d, s]), [true, false], "Ctrl after S does not make Ctrl+S");
    key(&mut a, BK_K_S, false);
    key(&mut a, BK_K_S, true);
    a.update();
    assert_eq!(held(&a, &[d, s]), [false, true]);
    key(&mut a, BK_K_LCTRL, false);
    a.update();
    assert_eq!(edges(&a, s), (true, false, false), "letting go of Ctrl first keeps it");
    key(&mut a, BK_K_S, false);
    a.update();
    assert_eq!(edges(&a, s), (false, false, true));
}

#[test]
fn chords_outrank_pairs_and_mouse_chords_work() {
    let mut a = Actions::new();
    a.load("axis move = keys a d; button dash = key ctrl+d; button pick = mouse left; button add = mouse shift+left")
        .unwrap();
    let (m, dash, pick, add) =
        (a.id("move").unwrap(), a.id("dash").unwrap(), a.id("pick").unwrap(), a.id("add").unwrap());
    key(&mut a, BK_K_LCTRL, true);
    key(&mut a, BK_K_D, true);
    a.update();
    assert_eq!((a.value(m), a.down(dash)), (0.0, true));
    key(&mut a, BK_K_LCTRL, false);
    key(&mut a, BK_K_LSHIFT, true);
    a.handle(RawInput::Mouse { button: 1, down: true });
    a.update();
    assert_eq!(held(&a, &[pick, add]), [false, true]);
    a.handle(RawInput::FocusLost);
    a.update();
    assert_eq!(held(&a, &[m, dash, pick, add]), [false; 4]);
}

#[test]
fn binding_a_chord_rereads_other_actions_without_edges() {
    let mut a = Actions::new();
    let d = a.add_button("down").unwrap();
    let s = a.add_button("save").unwrap();
    a.bind(d, Binding::Key(BK_K_S)).unwrap();
    key(&mut a, BK_K_LCTRL, true);
    key(&mut a, BK_K_S, true);
    a.update();
    assert!(a.down(d), "nothing outranks S yet");
    a.bind(s, Binding::KeyChord(Mods::CTRL, BK_K_S)).unwrap();
    a.update();
    assert_eq!((edges(&a, d), edges(&a, s)), ((false, false, false), (true, false, false)));
}

#[test]
fn chord_conflicts_and_labels() {
    let (a, d, s, _) = chords();
    assert_eq!(a.conflicts(Binding::KeyChord(Mods::CTRL, BK_K_S)), [s]);
    assert_eq!(a.conflicts(Binding::Key(BK_K_S)), [d]);
    assert_eq!(Binding::KeyChord(Mods::CTRL | Mods::SHIFT, BK_K_S).label(), "Ctrl+Shift+S");
    assert_eq!(Binding::MouseChord(Mods::ALT, 3).label(), "Alt+Mouse Right");
    let sup = if cfg!(target_os = "macos") { "Cmd+W" } else { "Super+W" };
    assert_eq!(Binding::KeyChord(Mods::SUPER, BK_K_W).label(), sup);
}

#[test]
fn listen_hears_chords_and_lone_modifiers() {
    let mut a = Actions::new();
    a.load("button run = key lshift").unwrap();
    let run = a.id("run").unwrap();
    // A modifier pressed while listening is held back, and heard as part of a chord.
    a.listen();
    key(&mut a, BK_K_LCTRL, true);
    assert!(a.listening());
    key(&mut a, BK_K_S, true);
    assert_eq!(a.take_listened(), Some(Binding::KeyChord(Mods::CTRL, BK_K_S)));
    key(&mut a, BK_K_S, false);
    key(&mut a, BK_K_LCTRL, false);
    // A modifier on its own is heard when let go, and fires nothing.
    a.listen();
    key(&mut a, BK_K_LSHIFT, true);
    a.update();
    assert!(!a.down(run) && a.take_listened().is_none());
    key(&mut a, BK_K_LSHIFT, false);
    a.update();
    assert_eq!(a.take_listened(), Some(Binding::Key(BK_K_LSHIFT)));
    assert_eq!(edges(&a, run), (false, false, false));
    // A modifier held before listening counts too, and the mouse makes chords.
    key(&mut a, BK_K_LSUPER, true);
    a.listen();
    a.handle(RawInput::Mouse { button: 1, down: true });
    assert_eq!(a.take_listened(), Some(Binding::MouseChord(Mods::SUPER, 1)));
}

// ---- one pad per player

#[test]
fn a_set_can_read_one_pad() {
    let mut p1 = Actions::new();
    let mut p2 = Actions::new();
    for p in [&mut p1, &mut p2] {
        p.load("button jump = pad south, key space; axis x = pad left_x").unwrap();
    }
    let (j, x) = (p1.id("jump").unwrap(), p1.id("x").unwrap());
    p1.set_pad(Some(1));
    p2.set_pad(Some(2));
    assert_eq!((p1.pad(), p2.pad()), (Some(1), Some(2)));
    let feed = |sets: &mut [&mut Actions], i: RawInput| {
        for s in sets.iter_mut() {
            s.handle(i);
            s.update();
        }
    };
    let mut both = [&mut p1, &mut p2];
    feed(&mut both, RawInput::PadButton { pad: 2, button: BK_PAD_BUTTON_SOUTH, down: true });
    feed(&mut both, RawInput::PadAxis { pad: 1, axis: BK_PAD_AXIS_LEFTX, value: -0.8 });
    assert_eq!((both[0].down(j), both[1].down(j)), (false, true));
    assert_eq!((both[0].value(x), both[1].value(x)), (-0.8, 0.0));
    feed(&mut both, RawInput::Key { key: BK_K_SPACE, down: true });
    assert!(both[0].down(j), "the keyboard is read as usual");
    feed(&mut both, RawInput::Key { key: BK_K_SPACE, down: false });
    // Listening hears only the set's own pad.
    both[0].listen();
    feed(&mut both, RawInput::PadButton { pad: 2, button: BK_PAD_BUTTON_EAST, down: true });
    assert!(both[0].listening());
    feed(&mut both, RawInput::PadButton { pad: 1, button: BK_PAD_BUTTON_EAST, down: true });
    assert_eq!(both[0].take_listened(), Some(Binding::PadButton(BK_PAD_BUTTON_EAST)));
    // The pad goes away: released, lost, and no other pad takes its place.
    feed(&mut both, RawInput::PadRemoved { pad: 2 });
    assert_eq!(
        (both[1].down(j), both[1].released(j), both[1].pad_lost(), both[0].pad_lost()),
        (false, true, true, false)
    );
    feed(&mut both, RawInput::PadAdded { pad: 3 });
    feed(&mut both, RawInput::PadButton { pad: 3, button: BK_PAD_BUTTON_SOUTH, down: true });
    assert!(!both[1].down(j));
    // Assigning again (or every pad) reads it at once, without an edge.
    both[1].set_pad(Some(3));
    both[1].update();
    assert_eq!((edges(both[1], j), both[1].pad_lost()), ((true, false, false), false));
    both[0].set_pad(None);
    both[0].update();
    assert!(both[0].down(j), "every pad again");
    assert_eq!(both[0].pad(), None);
}
