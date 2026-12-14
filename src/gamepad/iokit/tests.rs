//! The backend against the fake IOKit, with a real pad's elements and a recording of its controls.

use super::sys::{self, Cmd, FakeDevice, Obj, ONE_AT_A_TIME};
use super::*;
use crate::gamepad::hid::tests::xbox_elements;
use crate::gamepad::*;

fn serial() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner())
}

const COLLECTION: u32 = 513;
const OUTPUT: u32 = 129;

/// The Xbox Wireless Controller (045e:02fd) as IOKit listed it over Bluetooth: the inputs, plus its collections and
/// rumble outputs, plus one made-up output on the Button page to show outputs are not controls.
fn xbox() -> FakeDevice {
    let mut elements = vec![
        (1, COLLECTION, 0x01, 0x05, 0, 0),
        (2, COLLECTION, 0x01, 0x01, 0, 0),
        (3, COLLECTION, 0x01, 0x01, 0, 0),
        (4, COLLECTION, 0x0c, 0x01, 0, 0),
        (5, COLLECTION, 0x0f, 0x21, 0, 0),
        (41, OUTPUT, 0x0f, 0x97, 0, 1),
        (42, OUTPUT, 0x0f, 0x70, 0, 100),
        (46, OUTPUT, 0x09, 16, 0, 1),
    ];
    for e in xbox_elements() {
        let ty = if e.page == 0x09 || e.page == 0x0c { 2 } else { 1 };
        elements.push((e.cookie, ty, e.page, e.usage, e.min, e.max));
    }
    FakeDevice {
        usage: (1, 5),
        vendor: Some(0x045e),
        product: Some(0x02fd),
        name: Some("Xbox Wireless Controller".into()),
        elements,
        report_ids: vec![(41, 3), (42, 3)],
    }
}

fn mouse() -> FakeDevice {
    FakeDevice {
        usage: (1, 2),
        vendor: Some(0x046d),
        product: Some(1),
        name: Some("Mouse".into()),
        elements: vec![],
        report_ids: vec![],
    }
}

fn start(hardware: Vec<FakeDevice>, present: &[usize]) -> Gamepads {
    sys::reset(hardware, present);
    let b = IoKit::start().expect("the backend starts");
    Gamepads::with_backend(Some(Box::new(b)))
}

fn step(g: &mut Gamepads) -> Vec<PadEvent> {
    sys::settle();
    g.update();
    std::iter::from_fn(|| g.poll_event()).collect()
}

/// Everything is let go once the backend is gone.
fn assert_clean() {
    sys::with(|f| {
        assert_eq!(f.held(), Vec::<Obj>::new(), "objects still held");
        assert!(!f.scheduled && !f.opened);
    });
}

/// Recorded on the Mac with `bk_pad_probe --live` (element cookie, value), pressing in order: A, B, X, Y, LB, RB,
/// LT, RT, View, Menu, Xbox, left stick click, right stick click, d-pad up, right, down, left, then each stick left,
/// right, up, down. The probe left out small axis moves.
const RECORDING: &[(u32, i64)] = &[
    (16, 1),
    (16, 0),
    (17, 1),
    (17, 0),
    (19, 1),
    (19, 0),
    (20, 1),
    (20, 0),
    (22, 1),
    (22, 0),
    (23, 1),
    (23, 0),
    (37, 15),
    (37, 144),
    (37, 315),
    (37, 608),
    (37, 1009),
    (37, 1023),
    (37, 367),
    (37, 112),
    (37, 0),
    (38, 249),
    (38, 662),
    (38, 1023),
    (38, 630),
    (38, 284),
    (38, 35),
    (38, 0),
    (31, 1),
    (31, 0),
    (27, 1),
    (27, 0),
    (32, 1),
    (32, 0),
    (34, 31996),
    (33, 35028),
    (29, 1),
    (33, 26332),
    (34, 40511),
    (29, 0),
    (34, 30914),
    (36, 32575),
    (35, 35423),
    (30, 1),
    (30, 0),
    (39, 1),
    (39, 0),
    (39, 3),
    (39, 0),
    (39, 5),
    (39, 0),
    (39, 7),
    (39, 0),
    (33, 10840),
    (33, 0),
    (33, 9861),
    (33, 21681),
    (33, 31608),
    (33, 44408),
    (33, 56783),
    (33, 65535),
    (33, 50873),
    (33, 39445),
    (34, 18836),
    (34, 8402),
    (34, 0),
    (34, 10913),
    (34, 19731),
    (34, 28296),
    (34, 44458),
    (34, 55550),
    (34, 65535),
    (33, 30994),
    (34, 55221),
    (34, 45863),
    (34, 35578),
    (35, 24325),
    (35, 13350),
    (35, 2094),
    (35, 0),
    (35, 15539),
    (35, 27483),
    (35, 35692),
    (35, 44648),
    (35, 54466),
    (35, 64753),
    (35, 65535),
    (35, 43366),
    (36, 20627),
    (35, 35112),
    (36, 12407),
    (36, 3688),
    (36, 0),
    (36, 11751),
    (36, 31565),
    (36, 42753),
    (36, 53566),
    (36, 62285),
    (36, 65535),
    (36, 45628),
    (36, 27721),
];

#[test]
fn the_recorded_xbox_pad_comes_out_in_the_standard_layout() {
    let _s = serial();
    let mut g = start(vec![xbox()], &[0]);
    let first = step(&mut g);
    assert_eq!(first, vec![PadEvent { kind: BK_PAD_EV_ADDED, pad: 1, control: 0, value: 0.0 }]);
    let info = g.info(1).unwrap();
    assert_eq!((info.name.as_str(), info.vendor, info.product), ("Xbox Wireless Controller", 0x045e, 0x02fd));
    assert_eq!((info.kind, info.known), (BK_PAD_KIND_XBOX, true));
    assert_eq!((info.raw_buttons, info.raw_axes, info.raw_hats), (17, 6, 1));
    assert_eq!(g.axis(1, BK_PAD_AXIS_TRIGGERLEFT), 0.0, "a trigger not yet reported rests released");

    let mut events = Vec::new();
    for &(cookie, v) in RECORDING {
        sys::post(Cmd::Value(0, cookie, v));
        events.extend(step(&mut g));
    }
    let downs: Vec<i32> = events.iter().filter(|e| e.kind == BK_PAD_EV_BUTTONDOWN).map(|e| e.control).collect();
    assert_eq!(
        downs,
        [
            BK_PAD_BUTTON_SOUTH,
            BK_PAD_BUTTON_EAST,
            BK_PAD_BUTTON_WEST,
            BK_PAD_BUTTON_NORTH,
            BK_PAD_BUTTON_LEFTSHOULDER,
            BK_PAD_BUTTON_RIGHTSHOULDER,
            BK_PAD_BUTTON_BACK,
            BK_PAD_BUTTON_START,
            BK_PAD_BUTTON_GUIDE,
            BK_PAD_BUTTON_LEFTSTICK,
            BK_PAD_BUTTON_RIGHTSTICK,
            BK_PAD_BUTTON_DPAD_UP,
            BK_PAD_BUTTON_DPAD_RIGHT,
            BK_PAD_BUTTON_DPAD_DOWN,
            BK_PAD_BUTTON_DPAD_LEFT,
        ]
    );
    assert_eq!(g.buttons(1), 0, "every button was released");

    let values = |a: i32| -> Vec<f32> {
        events.iter().filter(|e| e.kind == BK_PAD_EV_AXIS && e.control == a).map(|e| e.value).collect()
    };
    for t in [BK_PAD_AXIS_TRIGGERLEFT, BK_PAD_AXIS_TRIGGERRIGHT] {
        let v = values(t);
        assert!(v.contains(&1.0) && v.last() == Some(&0.0), "trigger {t}: {v:?}");
    }
    // Each stick went left, right, up, down: -1 before +1 on x, then up (-1) before down (+1) on y.
    for a in [BK_PAD_AXIS_LEFTX, BK_PAD_AXIS_LEFTY, BK_PAD_AXIS_RIGHTX, BK_PAD_AXIS_RIGHTY] {
        let v = values(a);
        let lo = v.iter().position(|&x| x < -0.95).unwrap_or_else(|| panic!("axis {a} never low: {v:?}"));
        let hi = v.iter().position(|&x| x > 0.95).unwrap_or_else(|| panic!("axis {a} never high: {v:?}"));
        assert!(lo < hi, "axis {a}: {v:?}");
    }
    // The triggers were pulled before any stick moved, and the left trigger before the right.
    let first_axis = events.iter().find(|e| e.kind == BK_PAD_EV_AXIS).unwrap();
    assert_eq!(first_axis.control, BK_PAD_AXIS_TRIGGERLEFT);
    drop(g);
    assert_clean();
}

#[test]
fn pads_come_and_go_and_only_gamepads_are_asked_for() {
    let _s = serial();
    let mut g = start(vec![mouse(), xbox()], &[0]);
    assert_eq!(step(&mut g), vec![], "a mouse is not matched");
    sys::with(|f| assert_eq!(f.matching, vec![(1, 4), (1, 5), (1, 8)]));

    sys::post(Cmd::Attach(1));
    assert_eq!(step(&mut g)[0].kind, BK_PAD_EV_ADDED);
    sys::post(Cmd::Value(1, 16, 1));
    step(&mut g);
    assert!(g.button_down(1, BK_PAD_BUTTON_SOUTH));
    sys::post(Cmd::Detach(1));
    let ev = step(&mut g);
    assert_eq!(
        ev.iter().map(|e| (e.kind, e.control)).collect::<Vec<_>>(),
        vec![(BK_PAD_EV_BUTTONUP, BK_PAD_BUTTON_SOUTH), (BK_PAD_EV_REMOVED, 0)]
    );
    sys::with(|f| assert!(!f.held().iter().any(|o| matches!(o, Obj::Device(_))), "the device was let go"));
    sys::post(Cmd::Value(1, 16, 1));
    assert_eq!(step(&mut g), vec![], "nothing from a pad that is gone");

    sys::post(Cmd::Attach(1));
    let ev = step(&mut g);
    assert_eq!((ev[0].kind, ev[0].pad, ev[0].control), (BK_PAD_EV_ADDED, 2, 0), "a new id, the free slot");
    drop(g);
    assert_clean();
}

#[test]
fn a_pad_it_does_not_know_gets_a_guess_and_a_default_name() {
    let _s = serial();
    let pad = FakeDevice {
        usage: (1, 4),
        vendor: Some(0x1234),
        product: None,
        name: None,
        elements: (1..=10).map(|u| (u, 2, 0x09, u, 0, 1)).chain([(20, 1, 0x01, 0x30, -127, 127)]).collect(),
        report_ids: vec![],
    };
    let mut g = start(vec![pad], &[0]);
    step(&mut g);
    let info = g.info(1).unwrap();
    assert_eq!((info.name.as_str(), info.vendor, info.product), ("Gamepad", 0x1234, 0));
    assert_eq!((info.known, info.kind, info.raw_buttons, info.raw_axes), (false, BK_PAD_KIND_UNKNOWN, 10, 1));
    sys::post(Cmd::Value(0, 20, -127));
    sys::post(Cmd::Value(0, 2, 1));
    step(&mut g);
    assert_eq!(g.axis(1, BK_PAD_AXIS_LEFTX), -1.0);
    assert!(g.button_down(1, BK_PAD_BUTTON_EAST));
    drop(g);
    assert_clean();
}

#[test]
fn stopping_lets_everything_go_even_with_pads_present() {
    let _s = serial();
    let mut g = start(vec![xbox(), xbox()], &[0, 1]);
    assert_eq!(step(&mut g).len(), 2);
    drop(g);
    sys::with(|f| {
        let order: Vec<_> = f.log.iter().filter(|l| l.starts_with("IOHIDManager")).copied().collect();
        assert_eq!(
            order,
            [
                "IOHIDManagerCreate",
                "IOHIDManagerSetDeviceMatchingMultiple",
                "IOHIDManagerScheduleWithRunLoop",
                "IOHIDManagerOpen",
                "IOHIDManagerUnscheduleFromRunLoop",
                "IOHIDManagerClose"
            ]
        );
    });
    assert_clean();
}

#[test]
fn no_manager_means_no_backend() {
    let _s = serial();
    sys::reset(vec![xbox()], &[0]);
    sys::with(|f| f.fail_create = true);
    assert!(IoKit::start().is_none());
    assert_clean();
}

#[test]
fn a_flood_nobody_polls_stays_bounded_and_keeps_every_press() {
    let _s = serial();
    sys::reset(vec![xbox()], &[0]);
    let mut b = IoKit::start().unwrap();
    for i in 0..20_000i64 {
        sys::post(Cmd::Value(0, 33, i % 65536));
        if i == 5000 {
            sys::post(Cmd::Value(0, 16, 1));
        }
        if i == 15000 {
            sys::post(Cmd::Value(0, 16, 0));
        }
    }
    sys::settle();
    let mut out = Vec::new();
    b.poll(&mut out);
    assert!(out.len() <= 2 * BACKLOG, "{} events waiting", out.len());
    assert!(matches!(out[0], RawEvent::Added(1, _)));
    let presses: Vec<bool> =
        out.iter().filter_map(|e| if let RawEvent::Button(1, 0, d) = *e { Some(d) } else { None }).collect();
    assert_eq!(presses, [true, false]);
    let last_x = out.iter().rev().find_map(|e| if let RawEvent::Axis(1, 0, v) = *e { Some(v) } else { None });
    assert_eq!(last_x, Some(hid::scale(19_999, 0, 65535)));
    drop(b);
    assert_clean();
}

#[test]
fn coalescing_keeps_the_last_of_each_axis_in_place() {
    let mut v = vec![
        RawEvent::Axis(1, 0, 0.1),
        RawEvent::Button(1, 0, true),
        RawEvent::Axis(1, 1, 0.5),
        RawEvent::Axis(1, 0, 0.2),
        RawEvent::Axis(2, 0, 0.3),
        RawEvent::Button(1, 0, false),
    ];
    coalesce_axes(&mut v);
    let s: Vec<String> = v.iter().map(|e| format!("{e:?}")).collect();
    assert_eq!(
        s,
        ["Button(1, 0, true)", "Axis(1, 1, 0.5)", "Axis(1, 0, 0.2)", "Axis(2, 0, 0.3)", "Button(1, 0, false)"]
    );
}

#[test]
fn the_xbox_pad_rumbles_through_its_output_report() {
    let _s = serial();
    let mut g = start(vec![xbox(), xbox()], &[0]);
    step(&mut g);
    g.rumble(1, 0.5, 1.0, 1000).unwrap();
    g.rumble(1, 0.25, 0.0, 15).unwrap();
    g.rumble(1, 0.0, 0.0, 500).unwrap();
    g.rumble(1, 1.0, 1.0, 0).unwrap();
    let sent = sys::with(|f| std::mem::take(&mut f.reports));
    let want: Vec<(usize, u32, isize, Vec<u8>)> = vec![
        (0, 1, 3, vec![3, 3, 0, 0, 50, 100, 100, 0, 0]),
        (0, 1, 3, vec![3, 3, 0, 0, 25, 0, 2, 0, 0]),
        (0, 1, 3, vec![3, 3, 0, 0, 0, 0, 255, 0, 0]),
        (0, 1, 3, vec![3, 3, 0, 0, 0, 0, 255, 0, 0]),
    ];
    assert_eq!(sent, want);
    // A refusal is an error; a pad gone is "no such pad", and nothing is sent to it.
    sys::with(|f| f.report_result = 0xe000_02c0_u32 as i32);
    assert!(g.rumble(1, 1.0, 1.0, 100).unwrap_err().message.contains("0xe00002c0"));
    sys::with(|f| f.report_result = 0);
    sys::post(Cmd::Attach(1));
    sys::post(Cmd::Detach(0));
    step(&mut g);
    assert_eq!(g.rumble(1, 1.0, 1.0, 100).unwrap_err().message, "no such pad");
    g.rumble(2, 1.0, 0.0, 100).unwrap();
    assert_eq!(sys::with(|f| f.reports.last().unwrap().0), 1);
    drop(g);
    assert_clean();
}

#[test]
fn a_long_rumble_is_sent_again_for_what_is_left_and_ends_on_time() {
    let _s = serial();
    let mut g = start(vec![xbox()], &[0]);
    step(&mut g);
    let t0 = Instant::now();
    g.rumble(1, 1.0, 0.5, 4500).unwrap();
    let sent = |f: &mut sys::Fake| f.reports.iter().map(|r| r.3[6]).collect::<Vec<u8>>();
    assert_eq!(sys::with(sent), vec![255], "the first report asks for the longest it can");
    std::thread::sleep(Duration::from_millis(2100));
    g.update();
    let steps = sys::with(sent);
    assert_eq!(steps.len(), 2);
    let left = 4500 - t0.elapsed().as_millis() as i64;
    assert!((steps[1] as i64 * 10 - left).abs() <= 120, "the second asks for what is left: {steps:?}, {left} ms");
    assert_eq!(sys::with(|f| f.reports[1].3[4..6].to_vec()), vec![100, 50]);
    // Nothing more is sent: the pad stops by itself.
    std::thread::sleep(Duration::from_millis(2100));
    g.update();
    assert_eq!(sys::with(sent).len(), 2);
    // A new rumble replaces a long one.
    g.rumble(1, 1.0, 1.0, 10_000).unwrap();
    g.rumble(1, 0.2, 0.2, 100).unwrap();
    std::thread::sleep(Duration::from_millis(2100));
    g.update();
    assert_eq!(sys::with(sent).len(), 4);
    drop(g);
    assert_clean();
}

#[test]
fn other_pads_cannot_rumble() {
    let _s = serial();
    // The Xbox pad without its rumble output, and a pad from another vendor with one.
    let mut bare = xbox();
    bare.elements.retain(|e| e.0 != 41);
    let mut other = xbox();
    other.vendor = Some(0x1234);
    let mut g = start(vec![bare, other], &[0, 1]);
    step(&mut g);
    for pad in [1, 2] {
        assert_eq!(g.rumble(pad, 1.0, 1.0, 100).unwrap_err().message, "this pad cannot rumble");
    }
    assert!(sys::with(|f| f.reports.is_empty()));
    drop(g);
    assert_clean();
}
