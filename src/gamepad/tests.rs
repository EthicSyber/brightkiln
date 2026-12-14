use super::*;

fn drain(g: &mut Gamepads) -> Vec<PadEvent> {
    std::iter::from_fn(|| g.poll_event()).collect()
}

fn ev(kind: u32, pad: u32, control: i32, value: f32) -> PadEvent {
    PadEvent { kind, pad, control, value }
}

/// A virtual-only set with one pad added and its ADDED event delivered. Returns (gamepads, handle, pad id).
fn one_pad() -> (Gamepads, u64, u32) {
    let mut g = Gamepads::virtual_only();
    let h = g.add_virtual("Test pad", BK_PAD_KIND_XBOX);
    g.update();
    let e = drain(&mut g);
    assert_eq!(e, vec![ev(BK_PAD_EV_ADDED, 1, 0, 0.0)]);
    (g, h, 1)
}

#[test]
fn a_new_pad_appears_only_when_its_event_is_delivered() {
    let mut g = Gamepads::virtual_only();
    g.add_virtual("Pad", BK_PAD_KIND_PLAYSTATION);
    assert!(g.pads().is_empty());
    g.update();
    assert!(g.pads().is_empty(), "queued but not yet delivered");
    assert_eq!(g.poll_event().unwrap().kind, BK_PAD_EV_ADDED);
    assert_eq!(g.pads(), vec![1]);
    let info = g.info(1).unwrap();
    assert_eq!((info.name.as_str(), info.kind, info.slot, info.known), ("Pad", BK_PAD_KIND_PLAYSTATION, 0, true));
}

#[test]
fn buttons_follow_delivery_not_the_hardware() {
    let (mut g, h, p) = one_pad();
    g.virtual_button(h, BK_PAD_BUTTON_SOUTH, true).unwrap();
    g.update();
    assert!(!g.button_down(p, BK_PAD_BUTTON_SOUTH));
    assert_eq!(drain(&mut g), vec![ev(BK_PAD_EV_BUTTONDOWN, p, BK_PAD_BUTTON_SOUTH, 0.0)]);
    assert!(g.button_down(p, BK_PAD_BUTTON_SOUTH));
    assert_eq!(g.buttons(p), 1);
}

#[test]
fn a_tap_between_two_updates_is_not_lost() {
    let (mut g, h, p) = one_pad();
    g.virtual_button(h, BK_PAD_BUTTON_EAST, true).unwrap();
    g.virtual_button(h, BK_PAD_BUTTON_EAST, false).unwrap();
    g.virtual_button(h, BK_PAD_BUTTON_NORTH, true).unwrap();
    g.update();
    assert_eq!(
        drain(&mut g),
        vec![
            ev(BK_PAD_EV_BUTTONDOWN, p, BK_PAD_BUTTON_EAST, 0.0),
            ev(BK_PAD_EV_BUTTONUP, p, BK_PAD_BUTTON_EAST, 0.0),
            ev(BK_PAD_EV_BUTTONDOWN, p, BK_PAD_BUTTON_NORTH, 0.0),
        ]
    );
}

#[test]
fn a_repeated_state_makes_no_event() {
    let (mut g, h, _) = one_pad();
    g.virtual_button(h, 0, true).unwrap();
    g.virtual_button(h, 0, true).unwrap();
    g.update();
    assert_eq!(drain(&mut g).len(), 1);
}

#[test]
fn axis_moves_are_coalesced_to_one_event_per_update() {
    let (mut g, h, p) = one_pad();
    for v in [0.3, 0.6, 1.0] {
        g.virtual_axis(h, BK_PAD_AXIS_LEFTX, v).unwrap();
    }
    g.update();
    assert_eq!(drain(&mut g), vec![ev(BK_PAD_EV_AXIS, p, BK_PAD_AXIS_LEFTX, 1.0)]);
    assert_eq!(g.axis(p, BK_PAD_AXIS_LEFTX), 1.0);
    g.update();
    assert!(drain(&mut g).is_empty(), "no change, no event");
}

#[test]
fn a_move_that_returns_before_the_update_makes_no_event() {
    let (mut g, h, _) = one_pad();
    g.virtual_axis(h, BK_PAD_AXIS_RIGHTY, 0.9).unwrap();
    g.virtual_axis(h, BK_PAD_AXIS_RIGHTY, 0.0).unwrap();
    g.update();
    assert!(drain(&mut g).is_empty());
}

#[test]
fn stick_deadzone_is_radial_and_rescaled() {
    assert_eq!(stick_deadzone(0.1, 0.1, 0.15), (0.0, 0.0));
    let (x, y) = stick_deadzone(1.0, 0.0, 0.15);
    assert!((x - 1.0).abs() < 1e-6 && y == 0.0);
    // Just past the edge is just above zero (no jump).
    let (x, _) = stick_deadzone(0.16, 0.0, 0.15);
    assert!(x > 0.0 && x < 0.02);
    // The direction is kept.
    let (x, y) = stick_deadzone(0.5, -0.5, 0.15);
    assert!((x + y).abs() < 1e-6 && x > 0.0);
    // A corner beyond the unit circle is limited to it.
    let (x, y) = stick_deadzone(1.0, 1.0, 0.15);
    assert!(((x * x + y * y).sqrt() - 1.0).abs() < 1e-5);
    assert_eq!(stick_deadzone(0.0, 0.0, 0.0), (0.0, 0.0));
}

#[test]
fn trigger_deadzone_starts_at_zero_and_ends_at_one() {
    assert_eq!(trigger_deadzone(0.04, 0.05), 0.0);
    assert_eq!(trigger_deadzone(1.0, 0.05), 1.0);
    assert!((trigger_deadzone(0.525, 0.05) - 0.5).abs() < 1e-6);
}

#[test]
fn deadzones_apply_to_events_and_can_be_changed_per_pad() {
    let (mut g, h, p) = one_pad();
    g.virtual_axis(h, BK_PAD_AXIS_LEFTX, 0.1).unwrap();
    g.virtual_axis(h, BK_PAD_AXIS_TRIGGERLEFT, 0.03).unwrap();
    g.update();
    assert!(drain(&mut g).is_empty(), "inside the default deadzones");
    g.set_deadzone(p, 0.0, 0.0).unwrap();
    assert_eq!(g.deadzone(p), Some((0.0, 0.0)));
    g.update();
    let e = drain(&mut g);
    assert_eq!(e.len(), 2);
    assert!((g.axis(p, BK_PAD_AXIS_LEFTX) - 0.1).abs() < 1e-6);
    assert!((g.axis(p, BK_PAD_AXIS_TRIGGERLEFT) - 0.03).abs() < 1e-6);
    for bad in [-0.1, 1.0, f32::NAN] {
        assert!(g.set_deadzone(p, bad, 0.0).is_err());
        assert!(g.set_deadzone(p, 0.0, bad).is_err());
    }
    assert!(g.set_deadzone(99, 0.1, 0.1).is_err());
}

#[test]
fn removing_a_pad_releases_what_it_held_first() {
    let (mut g, h, p) = one_pad();
    g.virtual_button(h, BK_PAD_BUTTON_START, true).unwrap();
    g.virtual_axis(h, BK_PAD_AXIS_TRIGGERRIGHT, 1.0).unwrap();
    g.update();
    drain(&mut g);
    g.remove_virtual(h).unwrap();
    g.update();
    assert_eq!(
        drain(&mut g),
        vec![
            ev(BK_PAD_EV_BUTTONUP, p, BK_PAD_BUTTON_START, 0.0),
            ev(BK_PAD_EV_AXIS, p, BK_PAD_AXIS_TRIGGERRIGHT, 0.0),
            ev(BK_PAD_EV_REMOVED, p, 0, 0.0),
        ]
    );
    assert!(g.pads().is_empty() && g.info(p).is_none() && !g.button_down(p, BK_PAD_BUTTON_START));
    assert!(g.virtual_button(h, 0, true).is_err(), "the handle is gone");
}

#[test]
fn ids_are_never_reused_and_slots_are_the_lowest_free() {
    let mut g = Gamepads::virtual_only();
    let a = g.add_virtual("a", 0);
    let _b = g.add_virtual("b", 0);
    g.update();
    drain(&mut g);
    assert_eq!((g.info(1).unwrap().slot, g.info(2).unwrap().slot), (0, 1));
    g.remove_virtual(a).unwrap();
    g.add_virtual("c", 0);
    g.update();
    drain(&mut g);
    assert_eq!(g.pads(), vec![2, 3]);
    assert_eq!(g.info(3).unwrap().slot, 0, "slot 0 was free again");
}

#[test]
fn a_pad_added_and_removed_before_delivery_still_shows_its_info_in_between() {
    let mut g = Gamepads::virtual_only();
    let h = g.add_virtual("brief", 0);
    g.update();
    g.remove_virtual(h).unwrap();
    g.update();
    assert_eq!(g.poll_event().unwrap().kind, BK_PAD_EV_ADDED);
    assert_eq!(g.info(1).unwrap().name, "brief");
    assert_eq!(g.poll_event().unwrap().kind, BK_PAD_EV_REMOVED);
    assert!(g.info(1).is_none());
}

#[test]
fn there_is_a_limit_on_pads() {
    let mut g = Gamepads::virtual_only();
    for i in 0..BK_MAX_PADS + 2 {
        g.add_virtual(&format!("p{i}"), 0);
    }
    g.update();
    drain(&mut g);
    assert_eq!(g.pads().len(), BK_MAX_PADS);
}

#[test]
fn a_full_queue_skips_the_oldest_but_the_state_stays_right() {
    let (mut g, h, p) = one_pad();
    for i in 0..BK_PAD_QUEUE_CAP + 10 {
        g.virtual_button(h, BK_PAD_BUTTON_SOUTH, i % 2 == 0).unwrap();
    }
    g.virtual_button(h, BK_PAD_BUTTON_WEST, true).unwrap();
    g.update();
    assert_eq!(g.pending(), BK_PAD_QUEUE_CAP);
    assert_eq!(g.dropped_events(), 11);
    let last = drain(&mut g).pop().unwrap();
    assert_eq!(last, ev(BK_PAD_EV_BUTTONDOWN, p, BK_PAD_BUTTON_WEST, 0.0));
    // 1034 changes of SOUTH: the last left it up.
    assert!(!g.button_down(p, BK_PAD_BUTTON_SOUTH));
    assert!(g.button_down(p, BK_PAD_BUTTON_WEST));
}

#[test]
fn bad_virtual_input_is_an_error_and_values_are_limited() {
    let (mut g, h, p) = one_pad();
    assert!(g.virtual_button(h, BK_PAD_BUTTON_COUNT, true).is_err());
    assert!(g.virtual_button(h, -1, true).is_err());
    assert!(g.virtual_axis(h, BK_PAD_AXIS_COUNT, 0.5).is_err());
    assert!(g.virtual_axis(h, 0, f32::NAN).is_err());
    assert!(g.virtual_axis(999, 0, 0.5).is_err());
    g.set_deadzone(p, 0.0, 0.0).unwrap();
    g.virtual_axis(h, BK_PAD_AXIS_LEFTY, -7.0).unwrap();
    g.virtual_axis(h, BK_PAD_AXIS_TRIGGERLEFT, -1.0).unwrap();
    g.update();
    drain(&mut g);
    assert_eq!(g.axis(p, BK_PAD_AXIS_LEFTY), -1.0);
    assert_eq!(g.axis(p, BK_PAD_AXIS_TRIGGERLEFT), 0.0);
    assert_eq!(g.axis(p, 99), 0.0);
    assert!(!g.button_down(p, 99) && !g.button_down(p, -1));
}

#[test]
fn rumble_reaches_a_virtual_pad_and_is_checked() {
    let (mut g, h, p) = one_pad();
    assert_eq!(g.virtual_rumble(h), None);
    g.rumble(p, 0.25, 1.0, 200).unwrap();
    assert_eq!(g.virtual_rumble(h), Some((0.25, 1.0, 200)));
    assert!(g.rumble(p, 1.5, 0.0, 10).is_err());
    assert!(g.rumble(p, f32::NAN, 0.0, 10).is_err());
    assert!(g.rumble(42, 0.5, 0.5, 10).is_err());
}

#[test]
fn raw_controls_are_readable() {
    let (mut g, h, p) = one_pad();
    g.virtual_axis(h, BK_PAD_AXIS_RIGHTX, 0.05).unwrap();
    g.virtual_button(h, BK_PAD_BUTTON_GUIDE, true).unwrap();
    g.update();
    assert_eq!(g.raw_axis(p, BK_PAD_AXIS_RIGHTX as u32), Some(0.05), "raw values skip the deadzone");
    assert_eq!(g.raw_button(p, BK_PAD_BUTTON_GUIDE as u32), Some(true));
    assert_eq!(g.raw_hat(p, 0), None, "virtual pads have no hats");
    assert_eq!(g.raw_axis(p, 64), None);
    let i = g.info(p).unwrap();
    assert_eq!((i.raw_buttons, i.raw_axes, i.raw_hats), (21, 6, 0));
}

// ---- mappings, through a fake system backend ----

/// A backend fed by hand, standing in for an operating system's.
struct Fake(std::sync::Arc<std::sync::Mutex<Vec<RawEvent>>>);

impl Backend for Fake {
    fn poll(&mut self, out: &mut Vec<RawEvent>) {
        out.append(&mut self.0.lock().unwrap());
    }
}

fn fake(desc: DeviceDesc) -> (Gamepads, std::sync::Arc<std::sync::Mutex<Vec<RawEvent>>>) {
    let q = std::sync::Arc::new(std::sync::Mutex::new(vec![RawEvent::Added(7, desc)]));
    let mut g = Gamepads::with_backend(Some(Box::new(Fake(q.clone()))));
    g.update();
    drain(&mut g);
    g.set_deadzone(1, 0.0, 0.0).unwrap();
    (g, q)
}

fn desc(buttons: usize, axes: usize, hats: usize, binds: Vec<(Source, Target)>) -> DeviceDesc {
    DeviceDesc {
        name: "HID pad".into(),
        vendor: 0x045e,
        product: 0x0b13,
        buttons,
        axes,
        hats,
        mapping: Mapping { kind: kind_for_vendor(0x045e), binds },
        known: false,
    }
}

#[test]
fn a_hat_drives_the_dpad_including_diagonals() {
    let binds = vec![
        (Source::Hat { index: 0, mask: BK_PAD_HAT_UP }, Target::Button(BK_PAD_BUTTON_DPAD_UP)),
        (Source::Hat { index: 0, mask: BK_PAD_HAT_RIGHT }, Target::Button(BK_PAD_BUTTON_DPAD_RIGHT)),
    ];
    let (mut g, q) = fake(desc(0, 0, 1, binds));
    q.lock().unwrap().push(RawEvent::Hat(7, 0, BK_PAD_HAT_UP | BK_PAD_HAT_RIGHT));
    q.lock().unwrap().push(RawEvent::Hat(7, 0, 0));
    g.update();
    let e = drain(&mut g);
    assert_eq!(
        e,
        vec![
            ev(BK_PAD_EV_BUTTONDOWN, 1, BK_PAD_BUTTON_DPAD_UP, 0.0),
            ev(BK_PAD_EV_BUTTONDOWN, 1, BK_PAD_BUTTON_DPAD_RIGHT, 0.0),
            ev(BK_PAD_EV_BUTTONUP, 1, BK_PAD_BUTTON_DPAD_UP, 0.0),
            ev(BK_PAD_EV_BUTTONUP, 1, BK_PAD_BUTTON_DPAD_RIGHT, 0.0),
        ]
    );
    assert_eq!(g.info(1).unwrap().kind, BK_PAD_KIND_XBOX);
}

#[test]
fn a_whole_range_trigger_reads_zero_released_and_one_pulled() {
    let binds =
        vec![(Source::Axis { index: 0, half: Half::Whole, invert: false }, Target::Axis(BK_PAD_AXIS_TRIGGERLEFT))];
    let (mut g, q) = fake(desc(0, 1, 0, binds));
    q.lock().unwrap().push(RawEvent::Axis(7, 0, -1.0));
    g.update();
    drain(&mut g);
    assert_eq!(g.axis(1, BK_PAD_AXIS_TRIGGERLEFT), 0.0);
    q.lock().unwrap().push(RawEvent::Axis(7, 0, 1.0));
    g.update();
    drain(&mut g);
    assert_eq!(g.axis(1, BK_PAD_AXIS_TRIGGERLEFT), 1.0);
}

#[test]
fn one_axis_can_carry_both_triggers() {
    let binds = vec![
        (Source::Axis { index: 2, half: Half::Positive, invert: false }, Target::Axis(BK_PAD_AXIS_TRIGGERLEFT)),
        (Source::Axis { index: 2, half: Half::Negative, invert: false }, Target::Axis(BK_PAD_AXIS_TRIGGERRIGHT)),
    ];
    let (mut g, q) = fake(desc(0, 3, 0, binds));
    q.lock().unwrap().push(RawEvent::Axis(7, 2, -0.5));
    g.update();
    drain(&mut g);
    assert_eq!((g.axis(1, BK_PAD_AXIS_TRIGGERLEFT), g.axis(1, BK_PAD_AXIS_TRIGGERRIGHT)), (0.0, 0.5));
}

#[test]
fn an_inverted_axis_and_a_trigger_as_a_button() {
    let binds = vec![
        (Source::Axis { index: 1, half: Half::Whole, invert: true }, Target::Axis(BK_PAD_AXIS_LEFTY)),
        (Source::Axis { index: 3, half: Half::Positive, invert: false }, Target::Button(BK_PAD_BUTTON_RIGHTSHOULDER)),
    ];
    let (mut g, q) = fake(desc(0, 4, 0, binds));
    q.lock().unwrap().push(RawEvent::Axis(7, 1, 0.75));
    q.lock().unwrap().push(RawEvent::Axis(7, 3, 0.6));
    g.update();
    let e = drain(&mut g);
    assert_eq!(
        e[0],
        ev(BK_PAD_EV_BUTTONDOWN, 1, BK_PAD_BUTTON_RIGHTSHOULDER, 0.0),
        "buttons come before coalesced axes"
    );
    assert_eq!(g.axis(1, BK_PAD_AXIS_LEFTY), -0.75);
    assert!(g.button_down(1, BK_PAD_BUTTON_RIGHTSHOULDER));
}

#[test]
fn raw_events_out_of_range_or_for_unknown_devices_are_ignored() {
    let binds = vec![(Source::Button(0), Target::Button(BK_PAD_BUTTON_SOUTH))];
    let (mut g, q) = fake(desc(1, 1, 0, binds));
    q.lock().unwrap().extend([
        RawEvent::Button(7, 5, true),
        RawEvent::Axis(7, 9, 1.0),
        RawEvent::Axis(7, 0, f32::NAN),
        RawEvent::Hat(7, 0, 1),
        RawEvent::Button(8, 0, true),
        RawEvent::Removed(8),
    ]);
    g.update();
    assert!(drain(&mut g).is_empty());
    assert_eq!(g.raw_axis(1, 0), Some(0.0));
}

#[test]
fn a_device_with_too_many_controls_is_cut_to_the_limit() {
    let (g, _) = fake(desc(500, 500, 500, vec![]));
    let i = g.info(1).unwrap();
    assert_eq!((i.raw_buttons, i.raw_axes, i.raw_hats), (64, 64, 64));
    assert!(!i.known);
}

#[test]
fn a_system_pad_cannot_rumble_unless_its_backend_says_so() {
    let (mut g, _) = fake(desc(0, 0, 0, vec![]));
    assert!(g.rumble(1, 0.5, 0.5, 100).is_err());
}

#[test]
fn the_standard_mapping_covers_every_control() {
    let m = Mapping::standard(0);
    assert_eq!(m.binds.len(), (BK_PAD_BUTTON_COUNT + BK_PAD_AXIS_COUNT) as usize);
    let mut raw = Raw::new(21, 6, 0);
    raw.buttons[20] = true;
    raw.axes[5] = 0.5;
    raw.axes[0] = -0.25;
    let (b, a) = m.apply(&raw);
    assert_eq!(b, 1 << 20);
    assert_eq!((a[0], a[5]), (-0.25, 0.5));
}

#[test]
fn vendors_suggest_kinds() {
    assert_eq!(kind_for_vendor(0x045e), BK_PAD_KIND_XBOX);
    assert_eq!(kind_for_vendor(0x054c), BK_PAD_KIND_PLAYSTATION);
    assert_eq!(kind_for_vendor(0x057e), BK_PAD_KIND_NINTENDO);
    assert_eq!(kind_for_vendor(0x1234), BK_PAD_KIND_UNKNOWN);
}

#[test]
fn gamepads_can_move_between_threads() {
    fn send<T: Send>() {}
    send::<Gamepads>(); // the C API keeps them in a table shared by every thread
}

#[test]
fn a_user_mapping_remaps_a_connected_pad_at_once_with_events() {
    let binds = vec![(Source::Button(0), Target::Button(BK_PAD_BUTTON_SOUTH))];
    let (mut g, q) = fake(desc(4, 2, 0, binds));
    q.lock().unwrap().push(RawEvent::Button(7, 0, true));
    g.update();
    drain(&mut g);
    assert!(g.button_down(1, BK_PAD_BUTTON_SOUTH));
    assert!(!g.info(1).unwrap().known);
    // Raw button 0 becomes east, and axis 1 flipped is left_y.
    q.lock().unwrap().push(RawEvent::Axis(7, 1, 0.5));
    g.update();
    drain(&mut g);
    let n = g.add_mappings("pad 045e:0b13 playstation\neast = b0\nleft_y = ~a1").unwrap();
    assert_eq!(n, 1);
    assert_eq!(
        drain(&mut g),
        vec![
            ev(BK_PAD_EV_BUTTONUP, 1, BK_PAD_BUTTON_SOUTH, 0.0),
            ev(BK_PAD_EV_BUTTONDOWN, 1, BK_PAD_BUTTON_EAST, 0.0),
            ev(BK_PAD_EV_AXIS, 1, BK_PAD_AXIS_LEFTY, -0.5),
        ]
    );
    let info = g.info(1).unwrap();
    assert_eq!((info.kind, info.known), (BK_PAD_KIND_PLAYSTATION, true));
    assert_eq!(g.mapping_text(1).unwrap(), "pad 045e:0b13 playstation\neast = b0\nleft_y = ~a1\n");
    // keep starts again from the built-in mapping, not the last user one.
    g.add_mappings("pad 045e:0b13 keep; west = b1").unwrap();
    assert_eq!(g.mapping_text(1).unwrap(), "pad 045e:0b13 xbox\nsouth = b0\nwest = b1\n");
}

#[test]
fn a_user_mapping_applies_to_pads_that_come_later_and_errors_change_nothing() {
    let mut g = Gamepads::with_backend(Some(Box::new(Fake(Default::default()))));
    assert!(g.add_mappings("pad 045e:0b13\nsouth = b0\nbogus = b1").unwrap_err().message.contains("line 3"));
    assert!(g.user.is_empty(), "an error adds no entry");
    g.add_mappings("pad 1234:0001 nintendo; south = b2").unwrap();
    let mut d = desc(4, 0, 0, vec![]);
    (d.vendor, d.product) = (0x1234, 1);
    let (mut g2, q) = fake(d.clone());
    assert_eq!(g2.mapping_text(1).unwrap(), "pad 1234:0001 xbox\n", "another set's mappings do not apply");
    g2.add_mappings("pad 045e:0b13 keep").unwrap();
    q.lock().unwrap().push(RawEvent::Added(8, desc(4, 0, 0, vec![(Source::Button(3), Target::Button(1))])));
    g2.add_mappings("pad 045e:0b13 nintendo\nsouth = b1").unwrap();
    g2.update();
    drain(&mut g2);
    assert_eq!(g2.mapping_text(2).unwrap(), "pad 045e:0b13 nintendo\nsouth = b1\n");
    assert!(g2.info(2).unwrap().known);
    // Virtual pads keep the standard mapping.
    let h = g2.add_virtual("v", BK_PAD_KIND_XBOX);
    g2.add_mappings("pad 0000:0001; south = b5").unwrap();
    g2.update();
    drain(&mut g2);
    assert!(g2.mapping_text(3).unwrap().contains("south = b0\n"));
    assert!(g2.is_virtual(h));
    assert_eq!(g.mapping_text(1), None);
}
