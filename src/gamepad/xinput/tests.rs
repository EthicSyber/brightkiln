//! The backend against the fake XInput.

use super::sys::{self, ONE_AT_A_TIME};
use super::*;
use crate::gamepad::*;

fn serial() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner())
}

fn start() -> Gamepads {
    Gamepads::with_backend(Some(Box::new(XInput::start().expect("the fake library loads"))))
}

fn step(g: &mut Gamepads) -> Vec<PadEvent> {
    g.update();
    std::iter::from_fn(|| g.poll_event()).collect()
}

fn kinds(evs: &[PadEvent]) -> Vec<u32> {
    evs.iter().map(|e| e.kind).collect()
}

/// Update until the empty slots have been asked again.
fn wait_for_empty_check(g: &mut Gamepads) -> Vec<PadEvent> {
    std::thread::sleep(EMPTY_CHECK + Duration::from_millis(10));
    step(g)
}

#[test]
fn the_declarations_have_xinputs_sizes() {
    assert_eq!(std::mem::size_of::<XInputGamepad>(), 12);
    assert_eq!(std::mem::size_of::<XInputState>(), 16);
    assert_eq!(std::mem::size_of::<XInputVibration>(), 4);
    assert_eq!(std::mem::offset_of!(XInputState, gamepad), 4);
    assert_eq!(std::mem::offset_of!(XInputGamepad, thumb_lx), 4);
    assert_eq!(ERROR_DEVICE_NOT_CONNECTED, 1167);
}

#[test]
fn no_library_means_no_backend() {
    let _s = serial();
    sys::reset();
    sys::with(|f| f.missing = true);
    assert!(XInput::start().is_none());
}

#[test]
fn connected_slots_appear_with_xinputs_layout() {
    let _s = serial();
    sys::reset();
    sys::with(|f| {
        f.connect(1, XInputGamepad::default());
        f.connect(3, XInputGamepad { buttons: XINPUT_GAMEPAD_A, left_trigger: 255, ..Default::default() });
    });
    let mut g = start();
    let evs = step(&mut g);
    assert_eq!(kinds(&evs).iter().filter(|&&k| k == BK_PAD_EV_ADDED).count(), 2);
    let pads = g.pads();
    let a = g.info(pads[0]).unwrap();
    assert_eq!(a.name, "XInput controller (user 2)");
    assert_eq!((a.vendor, a.product, a.kind, a.known), (0, 0, BK_PAD_KIND_XBOX, true));
    assert_eq!((a.raw_buttons, a.raw_axes, a.raw_hats, a.slot), (14, 6, 0, 0));
    assert_eq!(g.info(pads[1]).unwrap().name, "XInput controller (user 4)");
    // What the second pad held when it was found is reported; the first reads released.
    assert!(g.button_down(pads[1], BK_PAD_BUTTON_SOUTH));
    assert_eq!(g.axis(pads[1], BK_PAD_AXIS_TRIGGERLEFT), 1.0);
    assert_eq!(g.axis(pads[0], BK_PAD_AXIS_TRIGGERLEFT), 0.0);
    drop(g);
    assert_eq!(sys::with(|f| f.loaded), 0, "the library is let go");
}

#[test]
fn every_control_reaches_the_standard_layout() {
    let _s = serial();
    sys::reset();
    sys::with(|f| f.connect(0, XInputGamepad::default()));
    let mut g = start();
    step(&mut g);
    let pad = g.pads()[0];
    for &(bit, b) in &BUTTONS {
        sys::with(|f| f.set(0, |p| p.buttons = bit));
        assert_eq!(step(&mut g), vec![PadEvent { kind: BK_PAD_EV_BUTTONDOWN, pad, control: b, value: 0.0 }]);
        sys::with(|f| f.set(0, |p| p.buttons = 0));
        assert_eq!(kinds(&step(&mut g)), vec![BK_PAD_EV_BUTTONUP]);
    }
    // XInput's y is up; the standard layout's is down.
    sys::with(|f| f.set(0, |p| (p.thumb_lx, p.thumb_ry, p.right_trigger) = (-32768, -32768, 255)));
    step(&mut g);
    assert_eq!(g.axis(pad, BK_PAD_AXIS_LEFTX), -1.0);
    assert_eq!(g.axis(pad, BK_PAD_AXIS_RIGHTY), 1.0);
    assert_eq!(g.axis(pad, BK_PAD_AXIS_TRIGGERRIGHT), 1.0);
    sys::with(|f| f.set(0, |p| (p.thumb_lx, p.thumb_ly, p.thumb_rx, p.thumb_ry) = (0, 32767, 32767, 0)));
    step(&mut g);
    assert_eq!(g.axis(pad, BK_PAD_AXIS_LEFTY), -1.0);
    assert_eq!(g.axis(pad, BK_PAD_AXIS_RIGHTX), 1.0);
    assert_eq!(g.raw_axis(pad, 1), Some(1.0), "the raw value is XInput's own");
    // Nothing new (the packet number did not move): no events.
    assert!(step(&mut g).is_empty());
}

#[test]
fn empty_slots_are_asked_now_and_then_and_pads_come_and_go() {
    let _s = serial();
    sys::reset();
    sys::with(|f| f.connect(0, XInputGamepad::default()));
    let mut g = start();
    step(&mut g);
    let first = g.pads()[0];
    let before = sys::with(|f| f.gets);
    step(&mut g);
    step(&mut g);
    let after = sys::with(|f| f.gets);
    assert_eq!(after[0], before[0] + 2, "a connected slot is asked every update");
    assert_eq!(after[1..], before[1..], "empty slots are not, so soon");
    // A pad in slot 2 shows up at the next check of the empty slots.
    sys::with(|f| f.connect(2, XInputGamepad::default()));
    assert_eq!(kinds(&wait_for_empty_check(&mut g)), vec![BK_PAD_EV_ADDED]);
    assert_eq!(g.pads().len(), 2);
    // The first goes away mid-press: released, then removed at once (its slot is asked every update).
    sys::with(|f| f.set(0, |p| p.buttons = XINPUT_GAMEPAD_B));
    step(&mut g);
    sys::with(|f| f.disconnect(0));
    assert_eq!(kinds(&step(&mut g)), vec![BK_PAD_EV_BUTTONUP, BK_PAD_EV_REMOVED]);
    // Back again: a new pad, in the free player slot.
    sys::with(|f| f.connect(0, XInputGamepad::default()));
    wait_for_empty_check(&mut g);
    let again = *g.pads().last().unwrap();
    assert!(again > first);
    assert_eq!(g.info(again).unwrap().slot, 0);
}

#[test]
fn rumble_sets_the_motors_and_stops_them_on_time() {
    let _s = serial();
    sys::reset();
    sys::with(|f| f.connect(1, XInputGamepad::default()));
    let mut g = start();
    step(&mut g);
    let pad = g.pads()[0];
    g.rumble(pad, 1.0, 0.5, 30).unwrap();
    assert_eq!(sys::with(|f| f.sets.clone()), vec![(1, 65535, 32768)], "left is the low-frequency motor");
    step(&mut g);
    assert_eq!(sys::with(|f| f.sets.len()), 1, "still running");
    std::thread::sleep(Duration::from_millis(40));
    step(&mut g);
    assert_eq!(sys::with(|f| f.sets.last().copied()), Some((1, 0, 0)), "stopped when the time is up");
    step(&mut g);
    assert_eq!(sys::with(|f| f.sets.len()), 2, "and only once");
    g.rumble(pad, 0.5, 0.5, 0).unwrap();
    assert_eq!(sys::with(|f| f.sets.last().copied()), Some((1, 0, 0)), "0 ms stops");
    // A pad gone between updates: XInput's error.
    sys::with(|f| f.disconnect(1));
    assert!(g.rumble(pad, 1.0, 1.0, 10).unwrap_err().message.contains("1167"));
    sys::with(|f| f.connect(1, XInputGamepad::default()));
    // Dropped while rumbling: stopped.
    g.rumble(pad, 0.2, 0.2, 60_000).unwrap();
    drop(g);
    sys::with(|f| {
        assert_eq!(f.sets.last().copied(), Some((1, 0, 0)));
        assert_eq!(f.loaded, 0);
    });
}
