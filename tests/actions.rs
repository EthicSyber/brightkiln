//! Input actions against a plain model (any sequence of input, updates, binding changes and pad assignments, with
//! Ctrl chords), and fed from virtual gamepads end to end.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::actions::{ActionId, ActionKind, Actions, Binding, Mods, RawInput};
use brightkiln::gamepad::{self, Gamepads, Half};
use brightkiln::keys::{BK_K_A, BK_K_D, BK_K_LCTRL, BK_K_LEFT, BK_K_RCTRL, BK_K_RIGHT, BK_K_SPACE};
use proptest::prelude::*;

const KEYS: [i32; 5] = [BK_K_A, BK_K_D, BK_K_SPACE, BK_K_LEFT, BK_K_RIGHT];
const CTRLS: [i32; 2] = [BK_K_LCTRL, BK_K_RCTRL];
const PADS: u32 = 3;

// ---- the model: plain state, everything recomputed from scratch ----

struct MAction {
    kind: ActionKind,
    bindings: Vec<Binding>,
    deadzone: f32,
    threshold: f32,
    live: bool,
    saw_press: bool,
    saw_release: bool,
    shown: (bool, bool, bool, f32),
}

#[derive(Default)]
struct Model {
    keys: Vec<(i32, bool)>, // each held key, and whether a Ctrl was held when it went down
    mouse: [Option<bool>; 32],
    pads: Vec<(u32, [bool; 21], [f32; 6])>, // kept sorted by id
    only: Option<u32>,
    lost: bool,
    actions: Vec<MAction>,
}

impl Model {
    /// Is there a Ctrl chord on this key (or mouse button) in any action?
    fn chord_on(&self, chord: Binding) -> bool {
        self.actions.iter().any(|a| a.bindings.contains(&chord))
    }
    /// A key read by a plain binding (`ctrl` false) or its Ctrl chord: only Ctrl chords exist here, so a press made
    /// with Ctrl held goes to the chord if there is one, and otherwise to the plain bindings.
    fn held(&self, k: i32, ctrl: bool) -> f32 {
        let fired = match self.keys.iter().find(|x| x.0 == k) {
            Some(&(_, c)) if ctrl => c,
            Some(&(_, c)) => !(c && self.chord_on(Binding::KeyChord(Mods::CTRL, k))),
            None => false,
        };
        fired as i32 as f32
    }
    fn clicked(&self, m: i32, ctrl: bool) -> f32 {
        let fired = match self.mouse[m as usize] {
            Some(c) if ctrl => c,
            Some(c) => !(c && self.chord_on(Binding::MouseChord(Mods::CTRL, m))),
            None => false,
        };
        fired as i32 as f32
    }
    fn my_pads(&self) -> impl Iterator<Item = &(u32, [bool; 21], [f32; 6])> {
        self.pads.iter().filter(|p| self.only.is_none() || self.only == Some(p.0))
    }
    fn pad_held(&self, b: i32) -> f32 {
        self.my_pads().any(|p| p.1[b as usize]) as i32 as f32
    }
    fn reading(&self, b: &Binding) -> f32 {
        match *b {
            Binding::Key(k) => self.held(k, false),
            Binding::KeyChord(_, k) => self.held(k, true),
            Binding::Mouse(m) => self.clicked(m, false),
            Binding::MouseChord(_, m) => self.clicked(m, true),
            Binding::PadButton(x) => self.pad_held(x),
            Binding::PadAxis(ax, half) => {
                let mut best = 0.0f32;
                for p in self.my_pads() {
                    let v = p.2[ax as usize];
                    let v = match half {
                        Half::Whole => v,
                        Half::Positive => v.max(0.0),
                        Half::Negative => (-v).max(0.0),
                    };
                    if v.abs() > best.abs() {
                        best = v;
                    }
                }
                best
            }
            Binding::Keys(n, p) => self.held(p, false) - self.held(n, false),
            Binding::PadButtons(n, p) => self.pad_held(p) - self.pad_held(n),
        }
    }
    fn eval(&self, i: usize) -> (bool, f32) {
        let a = &self.actions[i];
        let mut raw = 0.0f32;
        for b in &a.bindings {
            let v = self.reading(b);
            if v.abs() > raw.abs() {
                raw = v;
            }
        }
        if a.kind == ActionKind::Button {
            let d = raw.abs() >= a.threshold;
            return (d, if d { 1.0 } else { 0.0 });
        }
        let v = if raw.abs() <= a.deadzone {
            0.0
        } else {
            (raw.signum() * (raw.abs() - a.deadzone) / (1.0 - a.deadzone)).clamp(-1.0, 1.0)
        };
        (v.abs() >= a.threshold, v)
    }
    fn pad(&mut self, id: u32) -> &mut (u32, [bool; 21], [f32; 6]) {
        let i = match self.pads.binary_search_by_key(&id, |p| p.0) {
            Ok(i) => i,
            Err(i) => {
                self.pads.insert(i, (id, [false; 21], [0.0; 6]));
                i
            }
        };
        &mut self.pads[i]
    }
    fn input(&mut self, r: RawInput) {
        match r {
            RawInput::Key { key, down } => {
                let ctrl = self.keys.iter().any(|k| CTRLS.contains(&k.0));
                if !down {
                    self.keys.retain(|k| k.0 != key);
                } else if !self.keys.iter().any(|k| k.0 == key) {
                    self.keys.push((key, ctrl));
                }
            }
            RawInput::Mouse { button, down } => {
                let ctrl = self.keys.iter().any(|k| CTRLS.contains(&k.0));
                let m = &mut self.mouse[button as usize];
                *m = if !down { None } else { Some(m.unwrap_or(ctrl)) };
            }
            RawInput::PadButton { pad, button, down } => self.pad(pad).1[button as usize] = down,
            RawInput::PadAxis { pad, axis, value } => self.pad(pad).2[axis as usize] = value.clamp(-1.0, 1.0),
            RawInput::PadAdded { pad } => {
                self.pad(pad);
            }
            RawInput::PadRemoved { pad } => {
                self.lost |= self.only == Some(pad);
                self.pads.retain(|p| p.0 != pad)
            }
            RawInput::FocusLost => {
                self.keys.clear();
                self.mouse = [None; 32];
            }
        }
        for i in 0..self.actions.len() {
            let (d, _) = self.eval(i);
            let a = &mut self.actions[i];
            a.saw_press |= d && !a.live;
            a.saw_release |= !d && a.live;
            a.live = d;
        }
    }
    /// After a change of bindings or settings: every action, as a chord changes what other actions' keys read.
    fn settle(&mut self) {
        for i in 0..self.actions.len() {
            self.actions[i].live = self.eval(i).0;
        }
    }
    fn update(&mut self) {
        for i in 0..self.actions.len() {
            let (d, v) = self.eval(i);
            let a = &mut self.actions[i];
            a.shown = (d, std::mem::take(&mut a.saw_press), std::mem::take(&mut a.saw_release), v);
        }
    }
}

// ---- strategies ----

#[derive(Clone, Debug)]
enum Step {
    Input(RawInput),
    Update,
    Bind(usize, Binding),
    Unbind(usize, usize),
    Deadzone(usize, f32),
    SetPad(Option<u32>),
}

fn key() -> impl Strategy<Value = i32> {
    prop::sample::select(KEYS.to_vec())
}

fn axis_value() -> impl Strategy<Value = f32> {
    prop_oneof![prop::sample::select(vec![-1.0f32, -0.5, -0.25, 0.0, 0.25, 0.5, 1.0]), -1.5f32..1.5]
}

fn input() -> impl Strategy<Value = RawInput> {
    prop_oneof![
        4 => (key(), any::<bool>()).prop_map(|(key, down)| RawInput::Key { key, down }),
        2 => (prop::sample::select(CTRLS.to_vec()), any::<bool>()).prop_map(|(key, down)| RawInput::Key { key, down }),
        2 => (1..=3i32, any::<bool>()).prop_map(|(button, down)| RawInput::Mouse { button, down }),
        3 => (1..=PADS, 0..4i32, any::<bool>()).prop_map(|(pad, button, down)| RawInput::PadButton { pad, button, down }),
        3 => (1..=PADS, 0..3i32, axis_value()).prop_map(|(pad, axis, value)| RawInput::PadAxis { pad, axis, value }),
        1 => (1..=PADS).prop_map(|pad| RawInput::PadAdded { pad }),
        1 => (1..=PADS).prop_map(|pad| RawInput::PadRemoved { pad }),
        1 => Just(RawInput::FocusLost),
    ]
}

fn binding() -> impl Strategy<Value = Binding> {
    let half = prop::sample::select(vec![Half::Whole, Half::Positive, Half::Negative]);
    prop_oneof![
        key().prop_map(Binding::Key),
        prop::sample::select(CTRLS.to_vec()).prop_map(Binding::Key),
        key().prop_map(|k| Binding::KeyChord(Mods::CTRL, k)),
        (1..=3i32).prop_map(Binding::Mouse),
        (1..=3i32).prop_map(|m| Binding::MouseChord(Mods::CTRL, m)),
        (0..4i32).prop_map(Binding::PadButton),
        (0..3i32, half).prop_map(|(a, h)| Binding::PadAxis(a, h)),
        (key(), key()).prop_filter("distinct", |(a, b)| a != b).prop_map(|(a, b)| Binding::Keys(a, b)),
        (0..4i32, 0..4i32).prop_filter("distinct", |(a, b)| a != b).prop_map(|(a, b)| Binding::PadButtons(a, b)),
    ]
}

fn step(n: usize) -> impl Strategy<Value = Step> {
    prop_oneof![
        8 => input().prop_map(Step::Input),
        3 => Just(Step::Update),
        1 => (0..n, binding()).prop_map(|(i, b)| Step::Bind(i, b)),
        1 => (0..n, 0..4usize).prop_map(|(i, j)| Step::Unbind(i, j)),
        1 => (0..n, prop::sample::select(vec![0.0f32, 0.2, 0.5])).prop_map(|(i, d)| Step::Deadzone(i, d)),
        1 => prop::option::of(1..=PADS).prop_map(Step::SetPad),
    ]
}

type Setup = Vec<(bool, f32, Vec<Binding>)>; // (is axis, threshold, bindings)

fn setup() -> impl Strategy<Value = Setup> {
    prop::collection::vec(
        (any::<bool>(), prop::sample::select(vec![0.5f32, 0.25, 1.0]), prop::collection::vec(binding(), 0..4)),
        1..5,
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 400, ..ProptestConfig::default() })]

    #[test]
    fn actions_match_the_model(acts in setup(), steps in prop::collection::vec(step(4), 0..80)) {
        let mut real = Actions::new();
        let mut model = Model::default();
        let mut ids: Vec<ActionId> = Vec::new();
        for (i, (is_axis, thr, binds)) in acts.iter().enumerate() {
            let name = format!("a{i}");
            let id = if *is_axis { real.add_axis(&name) } else { real.add_button(&name) }.unwrap();
            real.set_threshold(id, *thr).unwrap();
            let kind = if *is_axis { ActionKind::Axis } else { ActionKind::Button };
            model.actions.push(MAction {
                kind, bindings: Vec::new(), deadzone: 0.0, threshold: *thr,
                live: false, saw_press: false, saw_release: false, shown: (false, false, false, 0.0),
            });
            ids.push(id);
            for b in binds {
                let ok = real.bind(id, *b).is_ok();
                prop_assert_eq!(ok, !b.is_pair() || *is_axis);
                if ok && !model.actions[i].bindings.contains(b) {
                    model.actions[i].bindings.push(*b);
                }
            }
        }
        for s in steps {
            match s {
                Step::Input(r) => {
                    real.handle(r);
                    model.input(r);
                    prop_assert_eq!(real.pad_lost(), model.lost);
                }
                Step::Update => {
                    real.update();
                    model.update();
                    for (i, &id) in ids.iter().enumerate() {
                        let (d, p, r, v) = model.actions[i].shown;
                        prop_assert_eq!((real.down(id), real.pressed(id), real.released(id)), (d, p, r), "action {}", i);
                        prop_assert!((real.value(id) - v).abs() < 1e-6, "action {} value {} != {}", i, real.value(id), v);
                    }
                }
                Step::Bind(i, b) if i < ids.len() => {
                    if real.bind(ids[i], b).is_ok() && !model.actions[i].bindings.contains(&b) {
                        model.actions[i].bindings.push(b);
                        model.settle();
                    }
                }
                Step::Unbind(i, j) if i < ids.len() => {
                    if let Some(&b) = model.actions[i].bindings.get(j) {
                        prop_assert!(real.unbind(ids[i], b));
                        model.actions[i].bindings.remove(j);
                        model.settle();
                    }
                }
                Step::Deadzone(i, d) if i < ids.len() => {
                    real.set_deadzone(ids[i], d).unwrap();
                    model.actions[i].deadzone = d;
                    model.settle();
                }
                Step::SetPad(p) => {
                    real.set_pad(p);
                    model.only = p;
                    model.lost = false;
                    model.settle();
                }
                _ => {}
            }
        }
    }
}

// ---- end to end with virtual pads ----

fn pump(g: &mut Gamepads, a: &mut Actions) {
    g.update();
    while let Some(e) = g.poll_event() {
        a.handle_pad(&e);
    }
    a.update();
}

#[test]
fn virtual_pads_drive_actions() {
    let mut g = Gamepads::virtual_only();
    let mut a = Actions::new();
    let jump = a.add_button("jump").unwrap();
    let steer = a.add_axis("steer").unwrap();
    let gas = a.add_axis("gas").unwrap();
    a.bind(jump, Binding::PadButton(gamepad::BK_PAD_BUTTON_SOUTH)).unwrap();
    a.bind(steer, Binding::PadAxis(gamepad::BK_PAD_AXIS_LEFTX, Half::Whole)).unwrap();
    a.bind(gas, Binding::PadAxis(gamepad::BK_PAD_AXIS_TRIGGERRIGHT, Half::Whole)).unwrap();
    let p1 = g.add_virtual("one", gamepad::BK_PAD_KIND_XBOX);
    let p2 = g.add_virtual("two", gamepad::BK_PAD_KIND_XBOX);
    pump(&mut g, &mut a);

    g.virtual_button(p2, gamepad::BK_PAD_BUTTON_SOUTH, true).unwrap();
    g.virtual_axis(p1, gamepad::BK_PAD_AXIS_LEFTX, -1.0).unwrap();
    g.virtual_axis(p1, gamepad::BK_PAD_AXIS_TRIGGERRIGHT, 1.0).unwrap();
    pump(&mut g, &mut a);
    assert!(a.pressed(jump) && a.down(jump));
    assert_eq!((a.value(steer), a.value(gas)), (-1.0, 1.0));

    // a stick inside the pad's own deadzone reads 0
    g.virtual_axis(p1, gamepad::BK_PAD_AXIS_LEFTX, 0.1).unwrap();
    pump(&mut g, &mut a);
    assert_eq!(a.value(steer), 0.0);
    assert!(!a.pressed(jump) && a.down(jump));

    // unplugging the pad that holds the button releases it
    g.remove_virtual(p2).unwrap();
    pump(&mut g, &mut a);
    assert!(a.released(jump) && !a.down(jump));
    assert_eq!(a.value(gas), 1.0);
}

#[cfg(feature = "window")]
#[test]
fn window_and_pad_events_together() {
    use brightkiln::{InputEvent, BK_EV_KEYDOWN, BK_EV_KEYUP};
    let mut g = Gamepads::virtual_only();
    let mut a = Actions::new();
    let mv = a.add_axis("move").unwrap();
    a.bind(mv, Binding::Keys(BK_K_LEFT, BK_K_RIGHT)).unwrap();
    a.bind(mv, Binding::PadButtons(gamepad::BK_PAD_BUTTON_DPAD_LEFT, gamepad::BK_PAD_BUTTON_DPAD_RIGHT)).unwrap();
    let p = g.add_virtual("pad", gamepad::BK_PAD_KIND_XBOX);
    a.handle_event(&InputEvent { kind: BK_EV_KEYDOWN, a: BK_K_RIGHT, ..InputEvent::default() });
    pump(&mut g, &mut a);
    assert_eq!(a.value(mv), 1.0);
    g.virtual_button(p, gamepad::BK_PAD_BUTTON_DPAD_LEFT, true).unwrap();
    a.handle_event(&InputEvent { kind: BK_EV_KEYUP, a: BK_K_RIGHT, ..InputEvent::default() });
    pump(&mut g, &mut a);
    assert_eq!(a.value(mv), -1.0);
}

// ---- rebinding ----

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Any text either loads or changes nothing, and what loads saves back to text that loads the same.
    #[test]
    fn any_text_loads_or_changes_nothing(text in "(button|axis|key|keys|pad|pads|mouse|space|a|d|south|left_x[+-]?|none|left|\\(deadzone 0\\.[0-9]\\)|\\(threshold 1\\)|[ =,;#\\n]|x){0,40}") {
        let mut a = Actions::new();
        a.load("button x = key a\naxis y = pad left_x").unwrap();
        let before = a.save();
        match a.load(&text) {
            Ok(()) => {
                let saved = a.save();
                let mut b = Actions::new();
                b.load(&saved).unwrap();
                prop_assert_eq!(b.save(), saved);
            }
            Err(e) => {
                prop_assert!(e.message.starts_with("bindings text, line "), "{}", e);
                prop_assert_eq!(a.save(), before);
            }
        }
    }
}

#[test]
fn a_rebinding_screen_with_virtual_pads() {
    let mut g = Gamepads::virtual_only();
    let mut a = Actions::new();
    a.load("button jump = key space, pad south\naxis steer = pad left_x").unwrap();
    let (jump, steer) = (a.id("jump").unwrap(), a.id("steer").unwrap());
    let p = g.add_virtual("pad", gamepad::BK_PAD_KIND_XBOX);
    pump(&mut g, &mut a);

    // rebind jump to the east button, moving it off any action that had it
    a.listen();
    g.virtual_button(p, gamepad::BK_PAD_BUTTON_EAST, true).unwrap();
    pump(&mut g, &mut a);
    let heard = a.take_listened().unwrap();
    assert_eq!(heard, Binding::PadButton(gamepad::BK_PAD_BUTTON_EAST));
    assert!(a.conflicts(heard).is_empty());
    a.unbind(jump, Binding::PadButton(gamepad::BK_PAD_BUTTON_SOUTH));
    a.bind(jump, heard).unwrap();
    assert!(!a.pressed(jump), "the press that was heard does not jump");
    g.virtual_button(p, gamepad::BK_PAD_BUTTON_EAST, false).unwrap();
    pump(&mut g, &mut a);
    assert!(!a.released(jump));
    g.virtual_button(p, gamepad::BK_PAD_BUTTON_EAST, true).unwrap();
    pump(&mut g, &mut a);
    assert!(a.pressed(jump));

    // rebind steer to the right stick, pushed left: widened to the whole axis
    a.listen();
    g.virtual_axis(p, gamepad::BK_PAD_AXIS_RIGHTX, -1.0).unwrap();
    pump(&mut g, &mut a);
    let heard = a.take_listened().unwrap();
    assert_eq!(heard, Binding::PadAxis(gamepad::BK_PAD_AXIS_RIGHTX, Half::Negative));
    a.clear_bindings(steer);
    a.bind(steer, heard.whole()).unwrap();
    assert_eq!(a.value(steer), 0.0);
    g.virtual_axis(p, gamepad::BK_PAD_AXIS_RIGHTX, 0.0).unwrap();
    pump(&mut g, &mut a);
    g.virtual_axis(p, gamepad::BK_PAD_AXIS_RIGHTX, -1.0).unwrap();
    pump(&mut g, &mut a);
    assert_eq!(a.value(steer), -1.0);

    // saved and loaded into a fresh set
    let text = a.save();
    assert_eq!(text, "button jump = key space, pad east\naxis steer = pad right_x\n");
    let mut b = Actions::new();
    b.load(&text).unwrap();
    assert_eq!(b.save(), text);
}
