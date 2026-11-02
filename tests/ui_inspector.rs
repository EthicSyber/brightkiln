//! Property inspectors: rows reused across refreshes, edits by keys and pointer for every editor, refused edits,
//! groups, guards, a proptest of random edits and refreshes against a model, and the software golden image.
//! Regenerate the image with `BRIGHTKILN_UPDATE_GOLDEN=1 cargo test --test ui_inspector -- golden`.
#![allow(clippy::field_reassign_with_default)]

use brightkiln::actions::Mods;
use brightkiln::keys::{BK_K_LEFT, BK_K_RETURN, BK_K_RIGHT, BK_K_SPACE};
use brightkiln::ui::{
    PropValue, Property, PropertySource, Size, Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind,
};
use brightkiln::{imageio, Color, Surface};
use proptest::prelude::*;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// The data behind a test source, shared with the test.
#[derive(Default)]
struct Data {
    props: Vec<Property>,
    refuse: BTreeSet<u64>,
    sets: usize,
}

type Shared = Arc<Mutex<Data>>;

struct Source {
    data: Shared,
    drops: Arc<AtomicUsize>,
}

impl Drop for Source {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

impl PropertySource for Source {
    fn count(&self) -> usize {
        self.data.lock().unwrap().props.len()
    }
    fn property(&self, index: usize, out: &mut Property) {
        *out = self.data.lock().unwrap().props[index].clone();
    }
    fn set(&mut self, key: u64, value: &PropValue) -> bool {
        let mut d = self.data.lock().unwrap();
        d.sets += 1;
        if d.refuse.contains(&key) {
            return false;
        }
        match d.props.iter_mut().find(|p| p.key == key) {
            Some(p) => {
                p.value = value.clone();
                true
            }
            None => false,
        }
    }
}

fn prop(key: u64, name: &str, depth: u8, value: PropValue) -> Property {
    Property { depth, ..Property::new(key, name, value) }
}

fn sample() -> Vec<Property> {
    vec![
        prop(1, "Transform", 0, PropValue::Group),
        prop(
            2,
            "Position",
            1,
            PropValue::Vector { values: [1.0, 2.0, 3.0, 0.0], len: 3, min: -10.0, max: 10.0, step: 0.0 },
        ),
        prop(3, "Scale", 1, PropValue::number(1.0, 0.0, 4.0, 0.25)),
        prop(4, "Mass", 1, PropValue::number(5.0, 0.0, f32::INFINITY, 0.0)),
        prop(10, "Look", 0, PropValue::Group),
        prop(11, "Visible", 1, PropValue::Bool(true)),
        prop(12, "Name", 1, PropValue::Text("crate".into())),
        prop(13, "Shape", 1, PropValue::choice(1, &["box", "ball", "cone"])),
        prop(14, "Tint", 1, PropValue::Color(Color::new(255, 128, 0, 255))),
        Property { read_only: true, ..prop(15, "Id", 1, PropValue::Text("7".into())) },
    ]
}

struct Fixture {
    ui: Ui,
    insp: WidgetId,
    data: Shared,
    drops: Arc<AtomicUsize>,
}

fn fixture(props: Vec<Property>) -> Fixture {
    let mut ui = Ui::new(480, 400);
    let insp = ui.add_inspector(ui.root()).unwrap();
    ui.set_size(insp, Size::Fill(1.0), Size::Fit).unwrap();
    let data: Shared = Arc::new(Mutex::new(Data { props, ..Data::default() }));
    let drops = Arc::new(AtomicUsize::new(0));
    let source = Source { data: data.clone(), drops: drops.clone() };
    ui.set_inspector_source(insp, Some(Box::new(source))).unwrap();
    ui.layout();
    Fixture { ui, insp, data, drops }
}

impl Fixture {
    fn w(&self, key: u64) -> WidgetId {
        self.ui.inspector_widget(self.insp, key).unwrap()
    }
    fn value(&self, key: u64) -> PropValue {
        self.data.lock().unwrap().props.iter().find(|p| p.key == key).unwrap().value.clone()
    }
    fn set_data(&self, key: u64, value: PropValue) {
        let mut d = self.data.lock().unwrap();
        d.props.iter_mut().find(|p| p.key == key).unwrap().value = value;
    }
    fn events(&mut self) -> Vec<UiEvent> {
        std::iter::from_fn(|| self.ui.poll()).collect()
    }
    fn press(&mut self, code: i32) {
        self.ui.key(code, true, Mods::NONE);
        self.ui.key(code, false, Mods::NONE);
    }
    /// Type `text` into an input (replacing what it holds) and press Enter.
    fn enter(&mut self, input: WidgetId, text: &str) {
        self.ui.focus(input).unwrap();
        self.ui.set_text(input, text).unwrap();
        self.press(BK_K_RETURN);
    }
    fn click(&mut self, w: WidgetId) {
        self.ui.layout();
        let r = self.ui.rect(w).unwrap();
        let (x, y) = (r.x + 4, r.y + r.h / 2);
        self.ui.pointer_moved(x, y);
        self.ui.pointer_button(1, true, x, y);
        self.ui.pointer_button(1, false, x, y);
    }
    fn edited(&self, key: u64) -> UiEvent {
        UiEvent { widget: self.insp, kind: UiEventKind::Edited { key } }
    }
}

#[test]
fn rows_are_built_and_reused_across_refreshes() {
    let mut f = fixture(sample());
    let ui = &f.ui;
    assert_eq!(ui.kind(f.insp), Some(WidgetKind::Inspector));
    assert_eq!(ui.children(f.insp).unwrap().len(), 20); // a name and an editor per row
    assert_eq!(ui.kind(f.w(1)), Some(WidgetKind::Checkbox)); // a group's header
    assert_eq!(ui.kind(f.w(2)), Some(WidgetKind::Row));
    assert_eq!(ui.children(f.w(2)).unwrap().len(), 3);
    assert_eq!(ui.kind(f.w(3)), Some(WidgetKind::Slider));
    assert_eq!(ui.value(f.w(3)), Some(1.0));
    assert_eq!(ui.kind(f.w(4)), Some(WidgetKind::TextInput));
    assert_eq!(ui.text(f.w(4)), Some("5"));
    assert_eq!(ui.checked(f.w(11)), Some(true));
    assert_eq!(ui.text(f.w(13)), Some("ball"));
    let tint = ui.children(f.w(14)).unwrap()[1];
    assert_eq!(ui.text(tint), Some("#ff8000ff"));
    assert!(!ui.is_enabled(f.w(15)));
    let name_label = ui.children(f.insp).unwrap()[2];
    assert_eq!(ui.text(name_label), Some("Position"));
    assert_eq!(ui.inspector_name_width(f.insp), Some(120.0));

    let before: Vec<WidgetId> = f.ui.children(f.insp).unwrap().to_vec();
    f.set_data(4, PropValue::number(6.5, 0.0, f32::INFINITY, 0.0));
    f.set_data(3, PropValue::number(2.0, 0.0, 4.0, 0.25));
    f.ui.inspector_refresh(f.insp).unwrap();
    assert_eq!(f.ui.children(f.insp).unwrap(), &before[..]); // same widgets
    assert_eq!(f.ui.text(f.w(4)), Some("6.5"));
    assert_eq!(f.ui.value(f.w(3)), Some(2.0));

    // A value that changes its kind of editor gets a new one; a removed property's widgets go.
    let old = f.w(12);
    f.set_data(12, PropValue::Bool(false));
    f.data.lock().unwrap().props.retain(|p| p.key != 4);
    f.ui.inspector_refresh(f.insp).unwrap();
    assert!(!f.ui.contains(old));
    assert_eq!(f.ui.kind(f.w(12)), Some(WidgetKind::Checkbox));
    assert!(!f.ui.contains(before[7]));
    assert_eq!(f.ui.inspector_widget(f.insp, 4), None);
    assert_eq!(f.ui.children(f.insp).unwrap().len(), 18);
    assert!(f.events().is_empty()); // refreshing queues nothing
}

#[test]
fn every_editor_edits_by_keys() {
    let mut f = fixture(sample());
    // Bool: Space.
    f.ui.focus(f.w(11)).unwrap();
    f.press(BK_K_SPACE);
    assert_eq!(f.value(11), PropValue::Bool(false));
    assert_eq!(f.events(), vec![f.edited(11)]);
    // Slider: Right steps by the step.
    f.ui.focus(f.w(3)).unwrap();
    f.press(BK_K_RIGHT);
    assert!(matches!(f.value(3), PropValue::Number { value, .. } if value > 1.0));
    assert_eq!(f.events(), vec![f.edited(3)]);
    // Unbounded number: limited to its range, and shown as read back.
    f.enter(f.w(4), " -3 ");
    assert_eq!(f.value(4), PropValue::number(0.0, 0.0, f32::INFINITY, 0.0));
    assert_eq!(f.ui.text(f.w(4)), Some("0"));
    assert_eq!(f.events(), vec![f.edited(4)]);
    f.enter(f.w(4), "12.5");
    assert_eq!(f.value(4), PropValue::number(12.5, 0.0, f32::INFINITY, 0.0));
    f.events();
    // Text that is not a number goes back, without calling the source.
    let sets = f.data.lock().unwrap().sets;
    f.enter(f.w(4), "lots");
    assert_eq!(f.ui.text(f.w(4)), Some("12.5"));
    assert_eq!(f.data.lock().unwrap().sets, sets);
    assert!(f.events().is_empty());
    // Text.
    f.enter(f.w(12), "barrel");
    assert_eq!(f.value(12), PropValue::Text("barrel".into()));
    assert_eq!(f.events(), vec![f.edited(12)]);
    // Unchanged text calls nothing.
    f.enter(f.w(12), "barrel");
    assert!(f.events().is_empty());
    // Choice: Enter and Right go forward, Left back, wrapping.
    f.ui.focus(f.w(13)).unwrap();
    f.press(BK_K_RETURN);
    assert_eq!(f.value(13), PropValue::choice(2, &["box", "ball", "cone"]));
    f.press(BK_K_RIGHT);
    assert_eq!(f.value(13), PropValue::choice(0, &["box", "ball", "cone"]));
    assert_eq!(f.ui.text(f.w(13)), Some("box"));
    f.press(BK_K_LEFT);
    assert_eq!(f.value(13), PropValue::choice(2, &["box", "ball", "cone"]));
    assert_eq!(f.events(), vec![f.edited(13); 3]);
    // Colour: with or without alpha; bad text goes back.
    let tint = f.ui.children(f.w(14)).unwrap()[1];
    f.enter(tint, "#102030");
    assert_eq!(f.value(14), PropValue::Color(Color::new(16, 32, 48, 255)));
    assert_eq!(f.ui.text(tint), Some("#102030ff"));
    f.enter(tint, "1020304");
    assert_eq!(f.ui.text(tint), Some("#102030ff"));
    let swatch = f.ui.children(f.w(14)).unwrap()[0];
    assert_eq!(f.ui.style(swatch).unwrap().normal.background, Color::new(16, 32, 48, 255));
    // Vector: one component at a time, limited to the range.
    let y = f.ui.children(f.w(2)).unwrap()[1];
    f.enter(y, "99");
    let v = PropValue::Vector { values: [1.0, 10.0, 3.0, 0.0], len: 3, min: -10.0, max: 10.0, step: 0.0 };
    assert_eq!(f.value(2), v);
    assert_eq!(f.ui.text(y), Some("10"));
    assert_eq!(f.events(), vec![f.edited(14), f.edited(2)]);
}

#[test]
fn leaving_a_text_input_commits_it() {
    let mut f = fixture(sample());
    f.ui.focus(f.w(12)).unwrap();
    f.ui.type_text("s");
    f.ui.focus(f.w(11)).unwrap();
    assert_eq!(f.events(), vec![f.edited(12)]);
    assert_eq!(f.value(12), PropValue::Text("crates".into()));
    // Typing survives a refresh that leaves the value as it was.
    f.ui.focus(f.w(4)).unwrap();
    f.ui.set_text(f.w(4), "8").unwrap();
    f.ui.inspector_refresh(f.insp).unwrap();
    assert_eq!(f.ui.text(f.w(4)), Some("8"));
    f.ui.clear_focus();
    f.ui.layout();
    assert_eq!(f.value(4), PropValue::number(8.0, 0.0, f32::INFINITY, 0.0));
    assert_eq!(f.events(), vec![f.edited(4)]);
}

#[test]
fn refused_edits_show_the_value_again() {
    let mut f = fixture(sample());
    f.data.lock().unwrap().refuse.extend([11, 12, 13]);
    f.ui.focus(f.w(11)).unwrap();
    f.press(BK_K_SPACE);
    assert_eq!(f.ui.checked(f.w(11)), Some(true));
    f.enter(f.w(12), "nope");
    assert_eq!(f.ui.text(f.w(12)), Some("crate"));
    f.ui.focus(f.w(13)).unwrap();
    f.press(BK_K_RIGHT);
    assert_eq!(f.ui.text(f.w(13)), Some("ball"));
    assert!(f.events().is_empty());
    assert_eq!(f.data.lock().unwrap().sets, 3);
    // A source that changes what it gives (here: normalizes) is shown as it gives it.
    f.data.lock().unwrap().refuse.clear();
    f.enter(f.w(12), "Mixed");
    f.set_data(12, PropValue::Text("mixed".into()));
    f.ui.inspector_refresh(f.insp).unwrap();
    assert_eq!(f.ui.text(f.w(12)), Some("mixed"));
}

#[test]
fn groups_fold_and_unfold() {
    let mut f = fixture(sample());
    let header = f.w(1);
    f.click(header);
    assert_eq!(f.events(), vec![UiEvent { widget: f.insp, kind: UiEventKind::Collapsed { key: 1 } }]);
    assert_eq!(f.ui.inspector_expanded(f.insp, 1), Some(false));
    for k in [2, 3, 4] {
        assert_eq!(f.ui.inspector_widget(f.insp, k), None); // not built
    }
    assert_eq!(f.ui.children(f.insp).unwrap().len(), 14);
    assert_eq!(f.w(1), header);
    assert_eq!(f.ui.checked(header), Some(false));
    // Refreshing keeps it folded; Right on the focused header expands it.
    f.ui.inspector_refresh(f.insp).unwrap();
    assert_eq!(f.ui.inspector_widget(f.insp, 3), None);
    f.ui.focus(header).unwrap();
    f.press(BK_K_RIGHT);
    assert_eq!(f.events(), vec![UiEvent { widget: f.insp, kind: UiEventKind::Expanded { key: 1 } }]);
    assert!(f.ui.inspector_widget(f.insp, 3).is_some());
    f.press(BK_K_RIGHT); // already expanded: nothing
    assert!(f.events().is_empty());
    // From code: no event.
    f.ui.set_inspector_expanded(f.insp, 10, false).unwrap();
    assert!(f.events().is_empty());
    assert_eq!(f.ui.inspector_widget(f.insp, 14), None);
    assert!(f.ui.set_inspector_expanded(f.insp, 11, false).is_err()); // not a group
    assert_eq!(f.ui.inspector_expanded(f.insp, 99), None);
    // Nested groups: folding the outer one hides the inner one's rows too.
    let mut f = fixture(vec![
        prop(1, "A", 0, PropValue::Group),
        prop(2, "B", 1, PropValue::Group),
        prop(3, "x", 2, PropValue::Bool(true)),
        prop(4, "y", 1, PropValue::Bool(true)),
        prop(5, "z", 0, PropValue::Bool(true)),
    ]);
    f.ui.set_inspector_expanded(f.insp, 1, false).unwrap();
    let shown: Vec<u64> = (1..=5).filter(|&k| f.ui.inspector_widget(f.insp, k).is_some()).collect();
    assert_eq!(shown, [1, 5]);
}

#[test]
fn every_editor_edits_by_pointer() {
    let mut f = fixture(sample());
    f.click(f.w(11));
    assert_eq!(f.value(11), PropValue::Bool(false));
    f.click(f.w(13));
    assert_eq!(f.value(13), PropValue::choice(2, &["box", "ball", "cone"]));
    // A slider follows a drag (one set per change).
    let r = f.ui.rect(f.w(3)).unwrap();
    let y = r.y + r.h / 2;
    f.ui.pointer_moved(r.x + 1, y);
    f.ui.pointer_button(1, true, r.x + 1, y);
    f.ui.pointer_moved(r.x + r.w - 1, y);
    f.ui.pointer_button(1, false, r.x + r.w - 1, y);
    assert_eq!(f.value(3), PropValue::number(4.0, 0.0, 4.0, 0.25));
    assert_eq!(f.events(), vec![f.edited(11), f.edited(13), f.edited(3), f.edited(3)]);
    // A click into a text input, typing, and a click elsewhere commits it.
    f.click(f.w(12));
    f.ui.type_text("!");
    f.click(f.w(11));
    assert!(matches!(f.value(12), PropValue::Text(t) if t.contains('!')));
    // Read-only rows cannot be focused or edited.
    f.click(f.w(15));
    assert_ne!(f.ui.focused(), Some(f.w(15)));
}

#[test]
fn users_cannot_change_the_rows_and_the_source_is_dropped_with_it() {
    let mut f = fixture(sample());
    assert_eq!(f.ui.add_label(f.insp, "x"), Err(UiError::NotAContainer));
    assert_eq!(f.ui.add_label(f.w(2), "x"), Err(UiError::NotAContainer));
    assert_eq!(f.ui.remove(f.w(11)), Err(UiError::WrongKind));
    let y = f.ui.children(f.w(2)).unwrap()[1];
    assert_eq!(f.ui.remove(y), Err(UiError::WrongKind));
    assert_eq!(f.ui.imm_begin(f.insp), Err(UiError::NotAContainer));
    assert_eq!(f.ui.inspector_refresh(f.ui.root()), Err(UiError::WrongKind));
    assert!(f.ui.set_inspector_name_width(f.insp, -1.0).is_err());
    let x = f.ui.rect(f.w(11)).unwrap().x;
    f.ui.set_inspector_name_width(f.insp, 80.0).unwrap();
    f.ui.layout();
    assert_eq!(f.ui.rect(f.w(11)).unwrap().x, x - 40); // the editor column moved with the name column
                                                       // Taking the source empties it; giving it back fills it again.
    let source = f.ui.take_inspector_source(f.insp).unwrap().unwrap();
    assert!(f.ui.children(f.insp).unwrap().is_empty());
    f.ui.set_inspector_source(f.insp, Some(source)).unwrap();
    assert_eq!(f.ui.children(f.insp).unwrap().len(), 20);
    assert_eq!(f.drops.load(Ordering::SeqCst), 0);
    let child = f.w(11);
    f.ui.remove(f.insp).unwrap();
    assert_eq!(f.drops.load(Ordering::SeqCst), 1);
    assert!(!f.ui.contains(child));
    // Repeated keys: the first wins.
    let f = fixture(vec![prop(1, "a", 0, PropValue::Bool(true)), prop(1, "b", 0, PropValue::Bool(false))]);
    assert_eq!(f.ui.children(f.insp).unwrap().len(), 2);
}

/// What the model expects each shown row's editor to say.
fn shown_value(ui: &Ui, w: WidgetId, v: &PropValue) -> bool {
    match v {
        PropValue::Group => ui.kind(w) == Some(WidgetKind::Checkbox),
        PropValue::Bool(b) => ui.checked(w) == Some(*b),
        PropValue::Number { value, .. } => ui.text(w) == Some(&format!("{value}")),
        PropValue::Choice { index, options } => ui.text(w) == Some(&options[*index]),
        _ => false,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Random user edits, folds, data changes and refreshes: the rows always show the model's data (what is not
    /// folded away), and each accepted edit queues exactly one `Edited`.
    #[test]
    fn random_edits_and_refreshes_match_a_model(ops in prop::collection::vec((0u8..6, 0u8..12, 0u16..1000), 1..40)) {
        run_ops(ops)?;
    }
}

/// Keys 1..=12: every fourth a group at depth 0, the rest at depth 1 under it.
fn model_props() -> Vec<Property> {
    (1..=12u64)
        .map(|k| {
            let v = match k % 4 {
                1 => PropValue::Group,
                2 => PropValue::Bool(k.is_multiple_of(3)),
                3 => PropValue::number(k as f32, f32::NEG_INFINITY, f32::INFINITY, 0.0),
                _ => PropValue::choice(0, &["a", "b", "c"]),
            };
            prop(k, &format!("p{k}"), u8::from(k % 4 != 1), v)
        })
        .collect()
}

/// A user edit of a shown row through the keyboard; the events it should queue.
fn user_edit(f: &mut Fixture, folded: &mut BTreeSet<u64>, key: u64, w: WidgetId, op: u8, n: u16) -> Vec<UiEvent> {
    let refused = n.is_multiple_of(5);
    {
        let mut d = f.data.lock().unwrap();
        if refused {
            d.refuse.insert(key);
        } else {
            d.refuse.remove(&key);
        }
    }
    let accepted = |f: &Fixture, yes: bool| if yes { vec![f.edited(key)] } else { Vec::new() };
    match f.value(key) {
        PropValue::Group => {
            f.ui.focus(w).unwrap();
            let open = !folded.contains(&key);
            f.press(BK_K_SPACE);
            let kind = if open {
                folded.insert(key);
                UiEventKind::Collapsed { key }
            } else {
                folded.remove(&key);
                UiEventKind::Expanded { key }
            };
            vec![UiEvent { widget: f.insp, kind }]
        }
        PropValue::Bool(_) => {
            f.ui.focus(w).unwrap();
            f.press(BK_K_SPACE);
            accepted(f, !refused)
        }
        PropValue::Number { value, .. } => {
            let new = f32::from(n) / 4.0;
            f.enter(w, &format!("{new}"));
            accepted(f, !refused && new != value)
        }
        _ => {
            f.ui.focus(w).unwrap();
            f.press(if op == 0 { BK_K_LEFT } else { BK_K_RIGHT });
            accepted(f, !refused)
        }
    }
}

fn run_ops(ops: Vec<(u8, u8, u16)>) -> Result<(), TestCaseError> {
    let mut f = fixture(model_props());
    let mut folded = BTreeSet::new();
    for (op, k, n) in ops {
        let key = u64::from(k) + 1;
        let shown = f.ui.inspector_widget(f.insp, key);
        let mut expect = Vec::new();
        match (op, shown) {
            (0 | 1, Some(w)) => expect = user_edit(&mut f, &mut folded, key, w, op, n),
            (2, _) => {
                // The game changes a value and refreshes.
                let v = match f.value(key) {
                    PropValue::Bool(b) => PropValue::Bool(!b),
                    PropValue::Number { .. } => PropValue::number(f32::from(n), f32::NEG_INFINITY, f32::INFINITY, 0.0),
                    PropValue::Choice { options, .. } => PropValue::Choice { index: usize::from(n % 3), options },
                    g => g,
                };
                f.set_data(key, v);
                f.ui.inspector_refresh(f.insp).unwrap();
            }
            (3, _) if key % 4 == 1 => {
                let open = n.is_multiple_of(2);
                f.ui.set_inspector_expanded(f.insp, key, open).unwrap();
                if open {
                    folded.remove(&key);
                } else {
                    folded.insert(key);
                }
            }
            (4, _) => f.ui.inspector_refresh(f.insp).unwrap(),
            _ => f.ui.layout(),
        }
        f.ui.clear_focus();
        prop_assert_eq!(f.events(), expect);
        // What is shown matches the data and the folds.
        let props = f.data.lock().unwrap().props.clone();
        for p in &props {
            let group = (p.key - 1) / 4 * 4 + 1;
            let visible = p.depth == 0 || !folded.contains(&group);
            let w = f.ui.inspector_widget(f.insp, p.key);
            prop_assert_eq!(w.is_some(), visible, "key {}", p.key);
            if let Some(w) = w {
                prop_assert!(shown_value(&f.ui, w, &p.value), "key {}: {:?} for {:?}", p.key, f.ui.text(w), p.value);
            }
        }
    }
    Ok(())
}

fn golden_scene() -> Ui {
    let mut ui = Ui::new(320, 345);
    let insp = ui.add_inspector(ui.root()).unwrap();
    ui.set_size(insp, Size::Fill(1.0), Size::Fit).unwrap();
    ui.set_inspector_name_width(insp, 110.0).unwrap();
    let mut props = sample();
    props.push(prop(20, "Physics", 0, PropValue::Group));
    props.push(prop(21, "Gravity", 1, PropValue::Bool(true)));
    let data: Shared = Arc::new(Mutex::new(Data { props, ..Data::default() }));
    let source = Source { data, drops: Arc::new(AtomicUsize::new(0)) };
    ui.set_inspector_source(insp, Some(Box::new(source))).unwrap();
    ui.set_inspector_expanded(insp, 20, false).unwrap();
    let name = ui.inspector_widget(insp, 12).unwrap();
    ui.focus(name).unwrap();
    ui.layout();
    let r = ui.rect(ui.inspector_widget(insp, 13).unwrap()).unwrap();
    ui.pointer_moved(r.x + 4, r.y + 4); // hover the choice
    ui
}

#[test]
fn golden_image() {
    let mut ui = golden_scene();
    let mut s = Surface::new(320, 345);
    s.fill(Color::new(40, 70, 60, 255));
    ui.draw(&mut s);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/ui_inspector.png");
    if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, imageio::encode_png(&s).unwrap()).unwrap();
        return;
    }
    let expected = imageio::decode(&std::fs::read(&path).expect("missing tests/golden/ui_inspector.png")).unwrap();
    match s.diff(&expected) {
        Some((max, _)) if max <= 4 => {}
        other => {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&out).ok();
            std::fs::write(out.join("ui_inspector.png"), imageio::encode_png(&s).unwrap()).ok();
            panic!("golden mismatch for ui_inspector: {other:?}; actual saved to target/golden-failures");
        }
    }
}
