//! 0.32 piece 5a1: prefabs in world text.
#![allow(clippy::field_reassign_with_default)]

use brightkiln::collide::Vec2;
use brightkiln::ecs::{ComponentId, Entity, FieldDef, FieldKind, Name, Transform2D, Value, World, WorldTextError};
use proptest::prelude::*;

fn kinds() -> Vec<FieldDef> {
    vec![
        FieldDef::new("hp", FieldKind::I32),
        FieldDef::new("speed", FieldKind::F32),
        FieldDef::new("target", FieldKind::Entity),
        FieldDef::new("label", FieldKind::Text),
    ]
}

fn world() -> (World, ComponentId) {
    let mut w = World::new();
    let id = w.register_dynamic("Stats", &kinds()).unwrap();
    w.register_dynamic("Tag", &[FieldDef::new("on", FieldKind::Bool)]).unwrap();
    (w, id)
}

fn named(w: &mut World, name: &str, parent: Option<Entity>) -> Entity {
    let e = w.spawn();
    w.insert(e, Name::new(name));
    if let Some(p) = parent {
        w.set_parent(e, Some(p), usize::MAX).unwrap();
    }
    e
}

fn name_of(w: &World, e: Entity) -> String {
    w.get::<Name>(e).map(|n| n.name.clone()).unwrap_or_default()
}

const SHIP: &str = "brightkiln-world 2
prefab #1 \"Ship\"
  Stats hp=10 speed=2 target=#1 label=\"ship\"
  entity #2 \"Gun\"
    Stats hp=3 target=#1
  entity \"Light\"
    Tag on=true
";

#[test]
fn instances_write_only_what_differs() {
    let (mut w, stats) = world();
    let roots = w.load_text(SHIP).unwrap();
    assert!(roots.is_empty());
    assert_eq!(w.prefab_names(), ["Ship"]);
    let a = w.instantiate("Ship", None).unwrap();
    assert_eq!(name_of(&w, a), "Ship");
    assert_eq!(w.prefab_of(a).as_deref(), Some("Ship"));
    let kids = w.children(a);
    assert_eq!(kids.len(), 2);
    assert_eq!(w.get_field(a, stats, 2), Ok(Value::Entity(a)));
    assert_eq!(w.get_field(kids[0], stats, 2), Ok(Value::Entity(a)));
    // An untouched instance is one line.
    let text = w.to_text();
    assert_eq!(text, format!("{SHIP}entity \"Ship\" from \"Ship\"\n"));
    // Edits.
    w.set_field(a, stats, 0, &Value::I32(99)).unwrap();
    w.set_field(kids[0], stats, 1, &Value::F32(7.5)).unwrap();
    w.insert(kids[0], Name::new("Cannon"));
    w.destroy(kids[1]);
    let extra = named(&mut w, "Flag", Some(a));
    let tag = w.component_named("Tag").unwrap();
    w.add_id(extra, tag).unwrap();
    let other = named(&mut w, "Other", None);
    w.add_id(other, stats).unwrap();
    w.set_field(other, stats, 2, &Value::Entity(kids[0])).unwrap();
    let text = w.to_text();
    let want = format!(
        "{SHIP}entity \"Ship\" from \"Ship\"
  Stats hp=99
  at #1 \"Gun\" \"Cannon\"
    Stats speed=7.5
  - at \"Light\"
  entity \"Flag\"
    Tag on=false
entity \"Other\"
  Stats hp=0 speed=0 target=#1 label=\"\"
"
    );
    assert_eq!(text, want);
    // Reading it back gives the same world.
    let (mut v, _) = world();
    v.load_text(&text).unwrap();
    assert_eq!(v.to_text(), text);
    assert_eq!(v.to_text_flat(), w.to_text_flat());
    assert!(w.to_text_flat().starts_with("brightkiln-world 1\nentity #1 \"Ship\"\n  Stats hp=99 speed=2 target=#1"));
}

#[test]
fn variants_nesting_and_removal() {
    let (mut w, stats) = world();
    let text = format!(
        "{SHIP}prefab \"Big\" from \"Ship\"
  Stats hp=50
  - Stats
  Tag on=true
  entity \"Turret\" from \"Ship\"
    at \"Light\"
      - Tag
entity \"B\" from \"Big\"
"
    );
    let err = w.load_text(&text).unwrap_err();
    assert_eq!(
        err,
        WorldTextError { line: 10, column: 5, message: "component Stats is both given and removed".into() }
    );
    let text = text.replace("  - Stats\n", "");
    let r = w.load_text(&text).unwrap();
    assert_eq!(w.prefab_names(), ["Big", "Ship"]);
    let b = r[0];
    assert_eq!(w.get_field(b, stats, 0), Ok(Value::I32(50)));
    assert_eq!(w.get_field(b, stats, 2), Ok(Value::Entity(b)));
    let kids = w.children(b);
    assert_eq!(kids.iter().map(|&k| name_of(&w, k)).collect::<Vec<_>>(), ["Gun", "Light", "Turret"]);
    let turret_light = w.children(kids[2])[1];
    assert!(!w.has_id(turret_light, w.component_named("Tag").unwrap()));
    assert_eq!(w.prefab_of(b).as_deref(), Some("Big"));
    assert_eq!(w.prefab_of(kids[2]), None, "only the outermost instance is linked");
    let out = w.to_text();
    assert!(out.ends_with("entity \"B\" from \"Big\"\n"), "{out}");
    let (mut v, _) = world();
    v.load_text(&out).unwrap();
    assert_eq!(v.to_text(), out);
    // A prefab that uses itself.
    let cyc = "brightkiln-world 2\nprefab \"A\" from \"B\"\nprefab \"B\"\n  entity from \"A\"\n";
    let (mut c, _) = world();
    assert_eq!(c.load_text(cyc).unwrap_err().to_string(), "line 4, column 15: prefab \"A\" uses itself");
    assert!(c.prefab_names().is_empty());
    // Removal rules.
    assert!(w.remove_prefab("Ship").unwrap_err().message.contains("used by prefab \"Big\""));
    assert!(w.remove_prefab("Big").unwrap());
    assert_eq!(w.prefab_of(b), None);
    assert!(!w.remove_prefab("Big").unwrap());
    assert!(w.remove_prefab("Ship").unwrap());
    assert_eq!(w.to_text(), w.to_text_flat());
}

#[test]
fn redefining_updates_instances_and_keeps_edits() {
    let (mut w, stats) = world();
    w.load_text(SHIP).unwrap();
    let a = w.instantiate("Ship", None).unwrap();
    let b = w.instantiate("Ship", None).unwrap();
    w.set_field(a, stats, 0, &Value::I32(1)).unwrap(); // a's own hp
    let b_light = w.children(b)[1];
    w.destroy(b_light); // b dropped its light
    let v2 = "brightkiln-world 2
prefab #1 \"Ship\"
  Stats hp=20 speed=3 target=#1 label=\"ship\"
  entity \"Radar\"
  entity #2 \"Gun\"
    Stats hp=4 target=#2
  entity \"Light\"
    Tag on=false
";
    w.load_text(v2).unwrap();
    assert_eq!(w.get_field(a, stats, 0), Ok(Value::I32(1)), "kept");
    assert_eq!(w.get_field(a, stats, 1), Ok(Value::F32(3.0)), "updated");
    assert_eq!(w.get_field(b, stats, 0), Ok(Value::I32(20)));
    let names = |w: &World, e: Entity| w.children(e).iter().map(|&k| name_of(w, k)).collect::<Vec<_>>();
    assert_eq!(names(&w, a), ["Radar", "Gun", "Light"]);
    assert_eq!(names(&w, b), ["Radar", "Gun"]);
    let gun = w.children(a)[1];
    assert_eq!(w.get_field(gun, stats, 2), Ok(Value::Entity(gun)));
    assert_eq!(w.get_field(gun, stats, 0), Ok(Value::I32(4)));
    let tag = w.component_named("Tag").unwrap();
    assert_eq!(w.get_field(w.children(a)[2], tag, 0), Ok(Value::Bool(false)));
    let text = w.to_text();
    assert!(
        text.contains("entity \"Ship\" from \"Ship\"\n  Stats hp=1\nentity \"Ship\" from \"Ship\"\n  - at \"Light\"\n"),
        "{text}"
    );
    // Redefining from an edited instance takes its edits as the new prefab.
    w.set_field(b, stats, 0, &Value::I32(77)).unwrap();
    w.define_prefab("Ship", b).unwrap();
    assert_eq!(w.get_field(a, stats, 1), Ok(Value::F32(3.0)));
    assert_eq!(names(&w, a), ["Radar", "Gun"], "the prefab no longer has a light");
    assert_eq!(w.get_field(a, stats, 0), Ok(Value::I32(1)), "a keeps its own hp");
    assert_eq!(w.get_field(b, stats, 0), Ok(Value::I32(77)));
    assert!(w.to_text().ends_with("entity \"Ship\" from \"Ship\"\n  Stats hp=1\nentity \"Ship\" from \"Ship\"\n"));
    let (mut v, _) = world();
    v.load_text(&w.to_text()).unwrap();
    assert_eq!(v.to_text_flat(), w.to_text_flat());
}

#[test]
fn reordered_or_unlinked_instances_are_written_in_full() {
    let (mut w, _) = world();
    w.load_text(SHIP).unwrap();
    let a = w.instantiate("Ship", None).unwrap();
    let gun = w.children(a)[0];
    w.set_parent(gun, Some(a), usize::MAX).unwrap();
    let text = w.to_text();
    assert!(!text.contains("from"), "{text}");
    let b = w.instantiate("Ship", Some(a)).unwrap();
    assert_eq!(w.parent(b), Some(a));
    assert!(w.unlink(b));
    assert!(!w.unlink(b));
    assert_eq!(w.prefab_of(b), None);
    assert_eq!(w.instantiate("Nope", None).unwrap_err().to_string(), "no prefab \"Nope\"");
    let dead = w.spawn();
    w.destroy(dead);
    assert_eq!(w.instantiate("Ship", Some(dead)).unwrap_err().message, "the parent is not alive");
    assert_eq!(w.define_prefab("X", dead).unwrap_err().message, "the entity is not alive");
    assert_eq!(w.define_prefab("", a).unwrap_err().message, "a prefab name cannot be empty");
    let out = w.spawn();
    let inside = w.spawn();
    w.set_parent(inside, Some(a), 0).unwrap();
    let stats = w.component_named("Stats").unwrap();
    w.add_id(inside, stats).unwrap();
    w.set_field(inside, stats, 2, &Value::Entity(out)).unwrap();
    assert_eq!(w.define_prefab("X", a).unwrap_err().message, "a field refers to an entity outside the prefab");
    assert_eq!(w.prefab_names(), ["Ship"]);
}

#[test]
fn errors_have_lines_and_columns_and_change_nothing() {
    let (mut w, _) = world();
    w.load_text(SHIP).unwrap();
    let before = w.to_text();
    let p = "brightkiln-world 2\n";
    let cases: &[(&str, usize, usize, &str)] = &[
        ("brightkiln-world 3\n", 1, 1, "world text of format 3 is newer than this library"),
        ("prefab \"x\"\n", 1, 1, "expected \"brightkiln-world 1\""),
        ("entity \"a\" from \"Nope\"\n", 2, 17, "no prefab \"Nope\""),
        ("entity from\n", 2, 8, "expected a prefab name in quotes after from"),
        ("entity\n  prefab \"x\"\n", 3, 3, "a prefab starts at the left edge, not indented"),
        ("prefab\n", 2, 7, "expected a prefab name in quotes"),
        ("prefab \"\"\n", 2, 8, "a prefab name cannot be empty"),
        ("prefab \"a\"\nprefab \"a\"\n", 3, 8, "prefab \"a\" is given twice"),
        ("entity\n  at \"Gun\"\n", 3, 3, "at needs an entity made from a prefab (one with from)"),
        ("entity\n  - Stats\n", 3, 3, "- needs an entity made from a prefab (one with from)"),
        ("entity from \"Ship\"\n  at \"Nope\"\n", 3, 6, "the prefab has no child \"Nope\""),
        ("entity from \"Ship\"\n  at \"[5]\"\n", 3, 6, "the prefab has no child \"[5]\""),
        ("entity from \"Ship\"\n  at \"Gun//x\"\n", 3, 6, "bad child path \"Gun//x\" (names joined by /, or [index])"),
        ("entity from \"Ship\"\n  at \"Gun\"\n  at \"[0]\"\n", 4, 6, "at \"[0]\" is given twice"),
        ("entity from \"Ship\"\n  - Tag\n", 3, 5, "the prefab gives no Tag to remove"),
        ("entity from \"Ship\"\n  - Name\n", 3, 5, "the prefab gives no Name to remove"),
        ("entity from \"Ship\"\n  - Stats\n  - Stats\n", 4, 5, "component Stats is removed twice"),
        ("entity from \"Ship\"\n  - at \"Gun\"\n    Stats hp=1\n", 4, 5, "a removed child has nothing under it"),
        ("entity from \"Ship\"\n  at #3 \"Gun\"\nentity #3\n", 4, 8, "#3 is used twice"),
        ("entity from \"Ship\"\n  Stats target=#4\n", 3, 16, "#4 is not defined"),
        ("entity from \"Ship\"\n  Stats hp=x\n", 3, 12, "bad value for Stats.hp"),
        ("entity from \"Ship\" x\n", 2, 20, "expected an optional #number and an optional name in quotes"),
    ];
    for &(text, line, column, message) in cases {
        let text = if text.starts_with("brightkiln") || text.starts_with("prefab \"x\"") {
            text.to_string()
        } else {
            format!("{p}{text}")
        };
        let got = w.load_text(&text).unwrap_err();
        assert_eq!(got, WorldTextError { line, column, message: message.into() }, "{text:?}");
    }
    assert_eq!(w.to_text(), before);
    assert_eq!(w.len(), 0);
    let e = WorldTextError { line: 3, column: 0, message: "m".into() };
    assert_eq!(e.to_string(), "line 3: m");
}

#[test]
fn transforms_follow_the_prefab() {
    let mut w = World::new();
    let root = w.spawn();
    w.insert(root, Transform2D::at(Vec2::new(5.0, 0.0)));
    let kid = w.spawn();
    w.insert(kid, Transform2D::at(Vec2::new(1.0, 2.0)));
    w.set_parent(kid, Some(root), 0).unwrap();
    w.define_prefab("T", root).unwrap();
    assert_eq!(w.prefab_of(root).as_deref(), Some("T"));
    let parent = w.spawn();
    w.insert(parent, Transform2D::at(Vec2::new(100.0, 0.0)));
    let i = w.instantiate("T", Some(parent)).unwrap();
    let k = w.children(i)[0];
    let g = w.get::<brightkiln::ecs::GlobalTransform2D>(k).unwrap();
    assert_eq!(g.pos, Vec2::new(106.0, 2.0));
}

// ---- random worlds with prefabs round trip through text ----

#[derive(Clone, Debug)]
enum Edit {
    Hp(usize, i32),
    Speed(usize, f32),
    Target(usize, usize),
    Remove(usize),
    AddTag(usize),
    Destroy(usize),
    Extra(usize),
    Rename(usize, u8),
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        (0..20usize, -5..5i32).prop_map(|(a, b)| Edit::Hp(a, b)),
        (0..20usize, prop_oneof![Just(-0.0f32), Just(0.5f32), Just(f32::NAN), -10.0..10.0f32])
            .prop_map(|(a, b)| Edit::Speed(a, b)),
        (0..20usize, 0..20usize).prop_map(|(a, b)| Edit::Target(a, b)),
        (0..20usize).prop_map(Edit::Remove),
        (0..20usize).prop_map(Edit::AddTag),
        (0..20usize).prop_map(Edit::Destroy),
        (0..20usize).prop_map(Edit::Extra),
        (0..20usize, 0..3u8).prop_map(|(a, b)| Edit::Rename(a, b)),
    ]
}

fn everything(w: &World) -> Vec<Entity> {
    let mut out = Vec::new();
    let mut stack: Vec<Entity> = w.roots().into_iter().rev().collect();
    while let Some(e) = stack.pop() {
        out.push(e);
        stack.extend(w.children(e).into_iter().rev());
    }
    out
}

fn round_trip(shape: Vec<u8>, instances: usize, edits: Vec<Edit>, redefine: bool) {
    let (mut w, stats) = world();
    let tag = w.component_named("Tag").unwrap();
    // A prefab tree from `shape`: each byte adds a child under an earlier node.
    let root = w.spawn();
    w.add_id(root, stats).unwrap();
    let mut nodes = vec![root];
    for (i, b) in shape.iter().enumerate() {
        let parent = nodes[*b as usize % nodes.len()];
        let names = ["A", "B", "A"];
        let c = named(&mut w, names[i % 3], Some(parent));
        if b % 2 == 0 {
            w.add_id(c, stats).unwrap();
            w.set_field(c, stats, 2, &Value::Entity(nodes[*b as usize % nodes.len()])).unwrap();
        }
        nodes.push(c);
    }
    w.define_prefab("P", root).unwrap();
    for _ in 0..instances {
        w.instantiate("P", None).unwrap();
    }
    for ed in &edits {
        let all = everything(&w);
        if all.is_empty() {
            continue;
        }
        let pick = |i: usize| all[i % all.len()];
        match *ed {
            Edit::Hp(i, v) => {
                let _ = w.add_id(pick(i), stats);
                w.set_field(pick(i), stats, 0, &Value::I32(v)).unwrap();
            }
            Edit::Speed(i, v) => {
                let _ = w.add_id(pick(i), stats);
                w.set_field(pick(i), stats, 1, &Value::F32(v)).unwrap();
            }
            Edit::Target(i, j) => {
                let _ = w.add_id(pick(i), stats);
                w.set_field(pick(i), stats, 2, &Value::Entity(pick(j))).unwrap();
            }
            Edit::Remove(i) => {
                let _ = w.remove_id(pick(i), stats);
            }
            Edit::AddTag(i) => {
                let _ = w.add_id(pick(i), tag);
            }
            Edit::Destroy(i) => {
                if all.len() > 3 {
                    w.destroy(pick(i));
                }
            }
            Edit::Extra(i) => {
                named(&mut w, "X", Some(pick(i)));
            }
            Edit::Rename(i, k) => match k {
                0 => {
                    w.remove::<Name>(pick(i));
                }
                _ => {
                    w.insert(pick(i), Name::new(["", "A", "B/C"][k as usize]));
                }
            },
        }
    }
    if redefine {
        if let Some(&r) = w.roots().iter().find(|&&r| w.prefab_of(r).is_some()) {
            let before = w.to_text();
            if w.define_prefab("P", r).is_err() {
                assert_eq!(w.to_text(), before, "a failed define changes nothing");
            }
        }
    }
    let text = w.to_text();
    let (mut v, _) = world();
    v.load_text(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_eq!(v.to_text_flat(), w.to_text_flat(), "{text}");
    assert_eq!(v.to_text(), text);
}

proptest! {
    #[test]
    fn random_prefab_worlds_round_trip(
        shape in proptest::collection::vec(any::<u8>(), 0..6),
        instances in 0..4usize,
        edits in proptest::collection::vec(edit(), 0..12),
        redefine in any::<bool>(),
    ) {
        round_trip(shape, instances, edits, redefine);
    }
}
