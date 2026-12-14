//! The backend against the fake `/dev/input`, with devices described as the kernel's drivers present them.

use super::sys::{self, Node, DIR, ONE_AT_A_TIME};
use super::*;
use crate::gamepad::*;

fn serial() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner())
}

fn absinfo(min: i32, max: i32) -> AbsInfo {
    AbsInfo { value: 0, minimum: min, maximum: max, fuzz: 0, flat: 0, resolution: 0 }
}

fn id(vendor: u16, product: u16) -> InputId {
    InputId { bustype: 3, vendor, product, version: 1 }
}

/// An Xbox One S pad over USB, as `xpad` presents it: the X button as `BTN_X` (0x133), sticks on X/Y and RX/RY,
/// triggers on Z/RZ, the d-pad as hat 0.
fn xpad() -> Caps {
    let stick = absinfo(-32768, 32767);
    Caps {
        name: "Microsoft X-Box One S pad".into(),
        id: id(0x045e, 0x02ea),
        keys: vec![0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e],
        abs: vec![
            (ABS_X, stick),
            (ABS_Y, stick),
            (ABS_Z, absinfo(0, 1023)),
            (ABS_RX, stick),
            (ABS_RY, stick),
            (ABS_RZ, absinfo(0, 1023)),
            (0x10, absinfo(-1, 1)),
            (0x11, absinfo(-1, 1)),
        ],
        rumble: true,
    }
}

/// An Xbox Wireless Controller over Bluetooth through the HID driver: Button page 1-15 as 0x130-0x13e, View, Xbox and
/// Share as `KEY_BACK`, `KEY_HOMEPAGE` and `KEY_RECORD`, the right stick on Z/RZ and the triggers on brake/gas.
fn xbox_bluetooth() -> Caps {
    let stick = absinfo(0, 65535);
    Caps {
        name: "Xbox Wireless Controller".into(),
        id: InputId { bustype: 5, vendor: 0x045e, product: 0x0b13, version: 0x0509 },
        keys: (0x130..=0x13e).chain([KEY_BACK, KEY_RECORD, KEY_HOMEPAGE]).collect(),
        abs: vec![
            (ABS_X, stick),
            (ABS_Y, stick),
            (ABS_Z, stick),
            (ABS_RZ, stick),
            (ABS_GAS, absinfo(0, 1023)),
            (ABS_BRAKE, absinfo(0, 1023)),
            (0x10, absinfo(-1, 1)),
            (0x11, absinfo(-1, 1)),
        ],
        rumble: true,
    }
}

/// A DualSense through `hid-playstation`, which follows the kernel's gamepad layout (BTN_NORTH is triangle).
fn dualsense() -> Caps {
    let stick = absinfo(0, 255);
    Caps {
        name: "Sony Interactive Entertainment DualSense Wireless Controller".into(),
        id: id(0x054c, 0x0ce6),
        keys: vec![0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x138, 0x139, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e],
        abs: vec![
            (ABS_X, stick),
            (ABS_Y, stick),
            (ABS_Z, stick),
            (ABS_RX, stick),
            (ABS_RY, stick),
            (ABS_RZ, stick),
            (0x10, absinfo(-1, 1)),
            (0x11, absinfo(-1, 1)),
        ],
        rumble: false,
    }
}

fn keyboard() -> Caps {
    Caps {
        name: "AT Translated Set 2 keyboard".into(),
        id: id(1, 1),
        keys: (1..=0x7f).collect(),
        abs: vec![],
        rumble: false,
    }
}

/// The DualSense's motion sensors: axes but no buttons, so not a pad.
fn sensors() -> Caps {
    let a = absinfo(-32768, 32767);
    Caps {
        name: "Sony Interactive Entertainment DualSense Wireless Controller Motion Sensors".into(),
        id: id(0x054c, 0x0ce6),
        keys: vec![],
        abs: vec![(ABS_X, a), (ABS_Y, a), (ABS_Z, a), (ABS_RX, a), (ABS_RY, a), (ABS_RZ, a)],
        rumble: false,
    }
}

fn start(nodes: Vec<Node>) -> Gamepads {
    sys::reset(nodes);
    Gamepads::with_backend(Some(Box::new(Evdev::watching(DIR))))
}

fn step(g: &mut Gamepads) -> Vec<PadEvent> {
    g.update();
    std::iter::from_fn(|| g.poll_event()).collect()
}

fn kinds(evs: &[PadEvent]) -> Vec<u32> {
    evs.iter().map(|e| e.kind).collect()
}

const SYN: (u16, u16, i32) = (EV_SYN, SYN_REPORT, 0);

fn assert_clean() {
    sys::with(|f| assert_eq!(f.open_files(), 0, "files still open"));
}

#[test]
fn request_numbers_match_the_kernels() {
    assert_eq!(std::mem::size_of::<InputId>(), 8);
    assert_eq!(std::mem::size_of::<AbsInfo>(), 24);
    assert_eq!(std::mem::size_of::<PollFd>(), 8);
    // The same numbers are checked against linux/input.h by scripts/check_evdev_decls.sh (64-bit, generic _IOC).
    if cfg!(all(not(windows), target_pointer_width = "64", any(target_arch = "x86_64", target_arch = "aarch64"))) {
        assert_eq!(std::mem::size_of::<InputEvent>(), 24);
        assert_eq!(std::mem::size_of::<FfEffect>(), 48);
        assert_eq!(eviocgid(), 0x8008_4502);
        assert_eq!(eviocgname(256), 0x8100_4506);
        assert_eq!(eviocgkey(96), 0x8060_4518);
        assert_eq!(eviocgbit(0, 4), 0x8004_4520);
        assert_eq!(eviocgbit(EV_KEY, 96), 0x8060_4521);
        assert_eq!(eviocgbit(EV_ABS, 8), 0x8008_4523);
        assert_eq!(eviocgbit(EV_FF, 16), 0x8010_4535);
        assert_eq!(eviocgabs(ABS_Y), 0x8018_4541);
        assert_eq!(eviocsff(), 0x4030_4580);
    }
}

#[test]
fn layouts_put_gamepad_buttons_first_and_pair_the_hats() {
    let l = Layout::new(&xbox_bluetooth());
    assert_eq!((l.buttons, l.axes, l.hats), (18, 6, 1));
    assert_eq!(l.button(0x130), Some(0));
    assert_eq!(l.button(0x13e), Some(14));
    assert_eq!(l.button(KEY_BACK), Some(15), "keyboard-style keys after the buttons");
    assert_eq!(l.axis(ABS_X), Some(0));
    assert_eq!(l.axis(ABS_BRAKE), Some(5));
    assert_eq!(l.axis(0x10), None, "a hat is not an axis");
    assert_eq!(l.hat(0), Some(0));
    assert!(!keyboard().is_pad() && !sensors().is_pad() && xpad().is_pad());
    // A hat with only a Y axis still counts; an empty range does not.
    let c = Caps { abs: vec![(0x13, absinfo(-1, 1)), (ABS_X, absinfo(5, 5))], ..xpad() };
    let l = Layout::new(&c);
    assert_eq!((l.axes, l.hats), (0, 1));
}

#[test]
fn hats_read_from_the_middle_of_their_range() {
    assert_eq!(side(-1, -1, 1), -1);
    assert_eq!(side(0, -1, 1), 0);
    assert_eq!(side(1, -1, 1), 1);
    assert_eq!(side(0, 0, 2), -1);
    assert_eq!(side(1, 0, 2), 0);
    assert_eq!(hat_bits(1, -1), BK_PAD_HAT_RIGHT | BK_PAD_HAT_UP);
    assert_eq!(hat_bits(0, 0), 0);
}

#[test]
fn mappings_follow_each_drivers_layout() {
    let (m, known) = mapping_for(0x045e, 0x02ea, &Layout::new(&xpad()));
    assert!(!known, "not checked on a real pad yet");
    assert_eq!(m.kind, BK_PAD_KIND_XBOX);
    // 11 buttons + 4 sticks + 2 triggers + 4 hat directions
    assert_eq!(m.binds.len(), 21);
    let (m, _) = mapping_for(0x054c, 0x0ce6, &Layout::new(&dualsense()));
    assert_eq!(m.kind, BK_PAD_KIND_PLAYSTATION);
    // BTN_NORTH (0x133, raw 2) is north here, where an Xbox pad's 0x133 is its X (west) button
    assert!(m.binds.contains(&(Source::Button(2), Target::Button(BK_PAD_BUTTON_NORTH))));
    // L2's analog axis is the trigger; its button (set early in the pull) is not used.
    assert!(!m.binds.iter().any(|b| b.0 == Source::Button(6)), "L2's button");
    let z = Source::Axis { index: 2, half: Half::Whole, invert: false };
    assert!(m.binds.contains(&(z, Target::Axis(BK_PAD_AXIS_TRIGGERLEFT))));
    // A Switch Pro Controller through hid-nintendo: digital ZL/ZR are the triggers.
    let pro = Caps {
        name: "Nintendo Switch Pro Controller".into(),
        id: id(0x057e, 0x2009),
        keys: vec![0x130, 0x131, 0x133, 0x134, 0x136, 0x137, 0x138, 0x139, 0x13a, 0x13b, 0x13c, 0x13d, 0x13e],
        abs: vec![
            (ABS_X, absinfo(-32767, 32767)),
            (ABS_Y, absinfo(-32767, 32767)),
            (ABS_RX, absinfo(-32767, 32767)),
            (ABS_RY, absinfo(-32767, 32767)),
        ],
        rumble: true,
    };
    let (m, known) = mapping_for(0x057e, 0x2009, &Layout::new(&pro));
    assert!(!known);
    assert_eq!(m.kind, BK_PAD_KIND_NINTENDO);
    assert!(m.binds.contains(&(Source::Button(6), Target::Axis(BK_PAD_AXIS_TRIGGERLEFT))));
    assert!(m.binds.contains(&(Source::Button(7), Target::Axis(BK_PAD_AXIS_TRIGGERRIGHT))));
    assert!(m.binds.contains(&(Source::Button(0), Target::Button(BK_PAD_BUTTON_SOUTH))));
    // A joystick: buttons by order.
    let stick = Caps {
        name: "Arcade stick".into(),
        id: id(0x1234, 1),
        keys: (0x120..0x12c).collect(),
        abs: vec![(ABS_X, absinfo(0, 255)), (ABS_Y, absinfo(0, 255))],
        rumble: false,
    };
    let (m, known) = mapping_for(0x1234, 1, &Layout::new(&stick));
    assert!(!known);
    assert!(m.binds.contains(&(Source::Button(0), Target::Button(BK_PAD_BUTTON_SOUTH))));
    assert!(m.binds.contains(&(Source::Button(10), Target::Button(BK_PAD_BUTTON_GUIDE))));
    assert_eq!(m.binds.len(), 13);
}

#[test]
fn pads_present_at_the_start_appear_and_other_devices_are_closed() {
    let _s = serial();
    let mut g = start(vec![
        Node::new("event0", keyboard()),
        Node::new("event3", xpad()),
        Node::new("event12", sensors()),
        Node::new("event11", dualsense()),
    ]);
    let evs = step(&mut g);
    assert_eq!(kinds(&evs).iter().filter(|&&k| k == BK_PAD_EV_ADDED).count(), 2);
    let pads = g.pads();
    let a = g.info(pads[0]).unwrap();
    assert_eq!((a.name.as_str(), a.vendor, a.product, a.kind), ("Microsoft X-Box One S pad", 0x045e, 0x02ea, 1));
    assert_eq!((a.raw_buttons, a.raw_axes, a.raw_hats, a.known, a.slot), (11, 6, 1, false, 0));
    assert_eq!(g.info(pads[1]).unwrap().kind, BK_PAD_KIND_PLAYSTATION);
    // Triggers read released, sticks centred, nothing held.
    assert_eq!(g.axis(pads[0], BK_PAD_AXIS_TRIGGERLEFT), 0.0);
    assert_eq!(g.buttons(pads[0]), 0);
    sys::with(|f| {
        assert_eq!(f.open_nodes(), vec!["event11", "event3"], "only pads stay open");
        assert!(f.opens.iter().all(|o| o.1), "opened for writing, for rumble");
    });
    // Nothing new: the directory is not looked at again.
    let scans = sys::with(|f| f.scans);
    assert!(step(&mut g).is_empty());
    assert_eq!(sys::with(|f| f.scans), scans);
    drop(g);
    assert_clean();
}

#[test]
fn every_xpad_control_reaches_the_standard_layout() {
    let _s = serial();
    let mut g = start(vec![Node::new("event3", xpad())]);
    step(&mut g);
    let pad = g.pads()[0];
    let buttons = [
        (0x130, BK_PAD_BUTTON_SOUTH),
        (0x131, BK_PAD_BUTTON_EAST),
        (0x133, BK_PAD_BUTTON_WEST),
        (0x134, BK_PAD_BUTTON_NORTH),
        (0x136, BK_PAD_BUTTON_LEFTSHOULDER),
        (0x137, BK_PAD_BUTTON_RIGHTSHOULDER),
        (0x13a, BK_PAD_BUTTON_BACK),
        (0x13b, BK_PAD_BUTTON_START),
        (0x13c, BK_PAD_BUTTON_GUIDE),
        (0x13d, BK_PAD_BUTTON_LEFTSTICK),
        (0x13e, BK_PAD_BUTTON_RIGHTSTICK),
    ];
    for (code, b) in buttons {
        sys::with(|f| f.send("event3", &[(EV_KEY, code, 1), SYN]));
        let evs = step(&mut g);
        assert_eq!(evs, vec![PadEvent { kind: BK_PAD_EV_BUTTONDOWN, pad, control: b, value: 0.0 }], "{code:#x}");
        // autorepeat (value 2) is not a press
        sys::with(|f| f.send("event3", &[(EV_KEY, code, 2), SYN, (EV_KEY, code, 0), SYN]));
        assert_eq!(kinds(&step(&mut g)), vec![BK_PAD_EV_BUTTONUP]);
    }
    // Sticks: y down is positive, as the kernel reports it.
    sys::with(|f| f.send("event3", &[(EV_ABS, ABS_X, -32768), (EV_ABS, ABS_RY, 32767), SYN]));
    step(&mut g);
    assert_eq!(g.axis(pad, BK_PAD_AXIS_LEFTX), -1.0);
    assert_eq!(g.axis(pad, BK_PAD_AXIS_RIGHTY), 1.0);
    sys::with(|f| f.send("event3", &[(EV_ABS, ABS_Z, 1023), (EV_ABS, ABS_RZ, 512), SYN]));
    step(&mut g);
    assert_eq!(g.axis(pad, BK_PAD_AXIS_TRIGGERLEFT), 1.0);
    assert!((g.axis(pad, BK_PAD_AXIS_TRIGGERRIGHT) - 0.474).abs() < 0.01);
    // The hat: up and left together, then down.
    sys::with(|f| f.send("event3", &[(EV_ABS, 0x10, -1), (EV_ABS, 0x11, -1), SYN]));
    step(&mut g);
    assert!(g.button_down(pad, BK_PAD_BUTTON_DPAD_UP) && g.button_down(pad, BK_PAD_BUTTON_DPAD_LEFT));
    assert_eq!(g.raw_hat(pad, 0), Some(BK_PAD_HAT_UP | BK_PAD_HAT_LEFT));
    sys::with(|f| f.send("event3", &[(EV_ABS, 0x10, 0), (EV_ABS, 0x11, 1), SYN]));
    step(&mut g);
    assert_eq!(g.buttons(pad), 1 << BK_PAD_BUTTON_DPAD_DOWN);
    drop(g);
    assert_clean();
}

#[test]
fn the_bluetooth_xbox_layout_uses_its_own_codes() {
    let _s = serial();
    let mut g = start(vec![Node::new("event20", xbox_bluetooth())]);
    step(&mut g);
    let pad = g.pads()[0];
    for (code, b) in [
        (KEY_BACK, BK_PAD_BUTTON_BACK),
        (KEY_HOMEPAGE, BK_PAD_BUTTON_GUIDE),
        (KEY_RECORD, BK_PAD_BUTTON_MISC1),
        (0x13b, BK_PAD_BUTTON_START),
        (0x133, BK_PAD_BUTTON_WEST),
        (0x137, BK_PAD_BUTTON_RIGHTSHOULDER),
    ] {
        sys::with(|f| f.send("event20", &[(EV_KEY, code, 1), SYN]));
        step(&mut g);
        assert_eq!(g.buttons(pad), 1 << b, "{code:#x}");
        sys::with(|f| f.send("event20", &[(EV_KEY, code, 0), SYN]));
        step(&mut g);
    }
    sys::with(|f| {
        f.send("event20", &[(EV_ABS, ABS_Z, 65535), (EV_ABS, ABS_RZ, 32768), (EV_ABS, ABS_BRAKE, 1023), SYN])
    });
    step(&mut g);
    assert_eq!(g.axis(pad, BK_PAD_AXIS_RIGHTX), 1.0);
    assert!(g.axis(pad, BK_PAD_AXIS_RIGHTY).abs() < 1e-3);
    sys::with(|f| f.send("event20", &[(EV_ABS, ABS_Z, 32768), (EV_ABS, ABS_RZ, 0), SYN]));
    step(&mut g);
    assert_eq!(g.axis(pad, BK_PAD_AXIS_RIGHTY), -1.0);
    assert_eq!(g.axis(pad, BK_PAD_AXIS_TRIGGERLEFT), 1.0);
    assert_eq!(g.axis(pad, BK_PAD_AXIS_TRIGGERRIGHT), 0.0);
}

#[test]
fn a_pad_opened_mid_press_reports_what_is_held() {
    let _s = serial();
    let mut n = Node::new("event3", xpad());
    n.held.insert(0x130);
    n.caps.abs[0].1.value = 32767; // left stick right
    n.caps.abs[2].1.value = 1023; // left trigger pulled
    n.caps.abs[6].1.value = 1; // hat right
    let mut g = start(vec![n]);
    step(&mut g);
    let pad = g.pads()[0];
    assert!(g.button_down(pad, BK_PAD_BUTTON_SOUTH));
    assert!(g.button_down(pad, BK_PAD_BUTTON_DPAD_RIGHT));
    assert_eq!(g.axis(pad, BK_PAD_AXIS_LEFTX), 1.0);
    assert_eq!(g.axis(pad, BK_PAD_AXIS_TRIGGERLEFT), 1.0);
}

#[test]
fn hot_plug_comes_and_goes_through_inotify() {
    let _s = serial();
    let mut g = start(vec![Node::new("event0", keyboard())]);
    assert!(step(&mut g).is_empty());
    sys::with(|f| f.plug(Node::new("event5", xpad())));
    let evs = step(&mut g);
    assert_eq!(kinds(&evs), vec![BK_PAD_EV_ADDED]);
    let first = g.pads()[0];
    sys::with(|f| f.send("event5", &[(EV_KEY, 0x130, 1), (EV_ABS, ABS_X, 32767), SYN]));
    step(&mut g);
    // Unplugged mid-press: the press is let go, then the pad goes.
    sys::with(|f| f.unplug("event5"));
    let k = kinds(&step(&mut g));
    assert_eq!((k[0], k[k.len() - 1]), (BK_PAD_EV_BUTTONUP, BK_PAD_EV_REMOVED));
    assert!(k[1..k.len() - 1].iter().all(|&e| e == BK_PAD_EV_AXIS));
    assert!(g.pads().is_empty());
    // The same node name again is a new pad, in the same slot.
    sys::with(|f| f.plug(Node::new("event5", xpad())));
    step(&mut g);
    let second = g.pads()[0];
    assert!(second > first);
    assert_eq!(g.info(second).unwrap().slot, 0);
    // The keyboard was looked at once only.
    assert_eq!(sys::with(|f| f.opens.iter().filter(|o| o.0 == "event0").count()), 1);
    drop(g);
    assert_clean();
}

#[test]
fn a_node_appears_when_udev_grants_access() {
    let _s = serial();
    let mut g = start(vec![]);
    step(&mut g);
    let mut n = Node::new("event7", xpad());
    (n.readable, n.writable) = (false, false);
    sys::with(|f| f.plug(n));
    assert!(step(&mut g).is_empty(), "not openable yet");
    assert!(step(&mut g).is_empty(), "and not tried again until it changes");
    sys::with(|f| f.chmod("event7", true, false));
    assert_eq!(kinds(&step(&mut g)), vec![BK_PAD_EV_ADDED]);
    let pad = g.pads()[0];
    // Read only: it works, but cannot rumble.
    assert!(g.rumble(pad, 1.0, 1.0, 100).unwrap_err().message.contains("cannot rumble"));
    assert_eq!(sys::with(|f| f.opens.clone()), vec![("event7".to_string(), false)]);
}

#[test]
fn without_inotify_the_directory_is_looked_at_again_now_and_then() {
    let _s = serial();
    sys::reset(vec![]);
    sys::with(|f| f.inotify_fails = true);
    let mut g = Gamepads::with_backend(Some(Box::new(Evdev::watching(DIR))));
    step(&mut g);
    sys::with(|f| f.plug(Node::new("event2", dualsense())));
    let deadline = Instant::now() + Duration::from_secs(5);
    while g.pads().is_empty() {
        assert!(Instant::now() < deadline, "the new pad never appeared");
        std::thread::sleep(Duration::from_millis(10));
        step(&mut g);
    }
    drop(g);
    assert_clean();
}

#[test]
fn dropped_events_are_made_up_by_reading_the_state() {
    let _s = serial();
    let mut g = start(vec![Node::new("event3", xpad())]);
    step(&mut g);
    let pad = g.pads()[0];
    sys::with(|f| f.send("event3", &[(EV_KEY, 0x130, 1), SYN]));
    step(&mut g);
    // The kernel's buffer overflowed while A was let go and B pressed and the stick moved.
    sys::with(|f| {
        f.overflow("event3", &[(EV_KEY, 0x130, 0), (EV_KEY, 0x131, 1), (EV_ABS, ABS_Y, 32767)]);
        // the rest of that frame is incomplete and skipped, then a full report follows
        f.send("event3", &[(EV_KEY, 0x134, 1), SYN]);
    });
    step(&mut g);
    assert_eq!(g.buttons(pad), (1 << BK_PAD_BUTTON_EAST) | (1 << BK_PAD_BUTTON_NORTH));
    assert_eq!(g.axis(pad, BK_PAD_AXIS_LEFTY), 1.0);
}

#[test]
fn rumble_uploads_one_effect_and_plays_it_for_its_time() {
    let _s = serial();
    let mut g = start(vec![Node::new("event3", xpad()), Node::new("event11", dualsense())]);
    step(&mut g);
    let (pad, other) = (g.pads()[0], g.pads()[1]);
    g.rumble(pad, 1.0, 0.5, 40).unwrap();
    sys::with(|f| {
        assert_eq!(f.effects[&("event3".to_string(), 0)], (65535, 32768, 40));
        assert_eq!(f.plays, vec![("event3".to_string(), 0, true)]);
    });
    // A new call changes the same effect.
    g.rumble(pad, 0.25, 0.0, 100_000).unwrap();
    sys::with(|f| {
        assert_eq!(f.effects.len(), 1);
        assert_eq!(f.effects[&("event3".to_string(), 0)], (16384, 0, 65535), "the kernel's longest");
    });
    g.rumble(pad, 0.0, 0.0, 0).unwrap();
    assert_eq!(sys::with(|f| f.plays.last().cloned()), Some(("event3".to_string(), 0, false)));
    // Stopped by the backend at its time, too.
    g.rumble(pad, 0.5, 0.5, 20).unwrap();
    std::thread::sleep(Duration::from_millis(40));
    step(&mut g);
    assert_eq!(sys::with(|f| f.plays.last().cloned()), Some(("event3".to_string(), 0, false)));
    assert!(g.rumble(other, 1.0, 1.0, 100).unwrap_err().message.contains("cannot rumble"), "no force feedback");
    assert!(g.rumble(pad, 2.0, 0.0, 10).is_err());
    // Still rumbling when dropped: stopped, and every file closed (which frees the effect).
    g.rumble(pad, 1.0, 1.0, 10_000).unwrap();
    drop(g);
    sys::with(|f| {
        assert_eq!(f.plays.last().cloned(), Some(("event3".to_string(), 0, false)));
        assert!(f.effects.is_empty());
    });
    assert_clean();
}

#[test]
fn a_pad_that_hangs_up_mid_rumble_is_removed_cleanly() {
    let _s = serial();
    let mut g = start(vec![Node::new("event3", xpad())]);
    step(&mut g);
    let pad = g.pads()[0];
    g.rumble(pad, 1.0, 1.0, 10_000).unwrap();
    sys::with(|f| f.unplug("event3"));
    assert_eq!(kinds(&step(&mut g)), vec![BK_PAD_EV_REMOVED]);
    assert!(g.rumble(pad, 1.0, 1.0, 10).is_err());
    drop(g);
    assert_clean();
}
