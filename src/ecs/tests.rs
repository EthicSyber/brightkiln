use super::*;
use crate::collide::Vec2;
use crate::Color;

crate::bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Pos { pub x: f32, pub y: f32 }
}
crate::bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Vel { pub v: Vec2 }
}
crate::bk_component! {
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Tag {}
}
crate::bk_component! {
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Label { pub text: String, pub on: bool, pub target: Entity }
}

#[derive(Default)]
struct BadName;
impl Component for BadName {
    fn name() -> &'static str {
        "9bad"
    }
}

#[derive(Default)]
struct SameName;
impl Component for SameName {
    fn name() -> &'static str {
        "Pos"
    }
}

#[test]
fn ids_bits_and_display() {
    let e = Entity::new(3, 7);
    assert_eq!(e.index(), 3);
    assert_eq!(e.generation(), 7);
    assert_eq!(Entity::from_bits(e.to_bits()), e);
    assert_eq!(e.to_bits(), (7 << 32) | 4);
    assert_eq!(e.to_string(), "3v7");
    assert!(Entity::default().is_none());
    assert_eq!(Entity::default().to_string(), "none");
    assert!(!World::new().alive(Entity::default()));
}

#[test]
fn ids_reuse_first_in_first_out() {
    let mut w = World::new();
    let a = w.spawn();
    let b = w.spawn();
    let c = w.spawn();
    assert_eq!((a.index(), b.index(), c.index()), (0, 1, 2));
    assert!(w.destroy(c));
    assert!(w.destroy(a));
    assert!(!w.destroy(a));
    assert_eq!(w.len(), 1);
    let d = w.spawn();
    let e = w.spawn();
    assert_eq!((d.index(), d.generation()), (2, 1));
    assert_eq!((e.index(), e.generation()), (0, 1));
    assert!(!w.alive(a) && !w.alive(c));
    assert_eq!(w.entities(), [e, b, d]);
    assert_eq!(w.spawn().index(), 3);
}

#[test]
fn slot_at_last_generation_is_retired() {
    let mut w = World::new();
    let a = w.spawn();
    w.ents().set_generation(0, u32::MAX);
    assert!(!w.alive(a));
    let last = Entity::new(0, u32::MAX);
    assert!(w.alive(last));
    assert!(w.destroy(last));
    assert_eq!(w.spawn().index(), 1);
    assert_eq!(w.spawn().index(), 2);
}

#[test]
fn typed_components() {
    let mut w = World::new();
    let e = w.spawn();
    assert!(w.insert(e, Pos { x: 1.0, y: 2.0 }));
    assert!(w.has::<Pos>(e));
    assert_eq!(w.get::<Pos>(e), Some(&Pos { x: 1.0, y: 2.0 }));
    w.get_mut::<Pos>(e).unwrap().x = 5.0;
    assert_eq!(w.get::<Pos>(e).unwrap().x, 5.0);
    assert_eq!(w.remove::<Pos>(e), Some(Pos { x: 5.0, y: 2.0 }));
    assert!(!w.has::<Pos>(e));
    assert_eq!(w.remove::<Pos>(e), None);
    w.destroy(e);
    assert!(!w.insert(e, Pos::default()));
    assert!(w.get::<Vel>(e).is_none());
}

#[test]
fn destroy_removes_components() {
    let mut w = World::new();
    let e = w.spawn();
    w.insert(e, Pos::default());
    w.insert(e, Tag {});
    let pos = w.component_id::<Pos>().unwrap();
    let tag = w.component_id::<Tag>().unwrap();
    assert_eq!(w.components_of(e), [pos, tag]);
    w.destroy(e);
    let f = w.spawn();
    assert_eq!(f.index(), e.index());
    assert!(w.components_of(f).is_empty());
    assert!(w.query::<&Pos>().into_iter().next().is_none());
}

#[test]
fn change_ticks() {
    let mut w = World::new();
    let a = w.spawn();
    let b = w.spawn();
    w.insert(a, Pos::default());
    w.insert(b, Pos::default());
    let id = w.component_id::<Pos>().unwrap();
    let t0 = w.tick();
    assert_eq!(w.advance_tick(), t0 + 1);
    // Reading through Mut does not mark a change; writing does.
    let _ = w.get_mut::<Pos>(a).unwrap().x;
    w.get_mut::<Pos>(b).unwrap().y = 1.0;
    assert_eq!(w.changed_tick(a, id), Some(t0));
    assert_eq!(w.changed_tick(b, id), Some(t0 + 1));
    let changed: Vec<Entity> = w.query::<&Pos>().changed::<Pos>(t0).into_iter().map(|(e, _)| e).collect();
    assert_eq!(changed, [b]);
    // Replacing keeps the added tick.
    w.advance_tick();
    w.insert(a, Pos::default());
    assert_eq!(w.added_tick(a, id), Some(t0));
    assert_eq!(w.changed_tick(a, id), Some(t0 + 2));
    let c = w.spawn();
    w.insert(c, Pos::default());
    let added: Vec<Entity> = w.query::<&Pos>().added::<Pos>(t0 + 1).into_iter().map(|(e, _)| e).collect();
    assert_eq!(added, [c]);
    // Query writes mark only what they touch.
    w.advance_tick();
    let t = w.tick() - 1;
    for (e, mut p) in w.query_mut::<&mut Pos>() {
        if e == c {
            p.x = 3.0;
        }
    }
    assert_eq!(w.query_entities(&Query::new().changed(id, t)), [c]);
}

#[test]
fn typed_queries_and_order() {
    let mut w = World::new();
    let es: Vec<Entity> = (0..5).map(|_| w.spawn()).collect();
    for (i, &e) in es.iter().enumerate() {
        w.insert(e, Pos { x: i as f32, y: 0.0 });
        if i % 2 == 0 {
            w.insert(e, Vel { v: Vec2::new(1.0, 0.0) });
        }
    }
    w.insert(es[4], Tag {});
    // Driven by the smaller set (Vel: 0, 2, 4).
    let got: Vec<Entity> = w.query::<(&Pos, &Vel)>().into_iter().map(|(e, _)| e).collect();
    assert_eq!(got, [es[0], es[2], es[4]]);
    let got: Vec<Entity> = w.query::<&Pos>().with::<Vel>().without::<Tag>().into_iter().map(|(e, _)| e).collect();
    assert_eq!(got, [es[0], es[2]]);
    let opt: Vec<bool> = w.query::<(&Pos, Option<&Vel>)>().into_iter().map(|(_, (_, v))| v.is_some()).collect();
    assert_eq!(opt, [true, false, true, false, true]);
    // Swap-removal moves the last row into the hole.
    w.remove::<Pos>(es[1]);
    let got: Vec<Entity> = w.query::<&Pos>().into_iter().map(|(e, _)| e).collect();
    assert_eq!(got, [es[0], es[4], es[2], es[3]]);
    for (_, (mut p, v, ov)) in w.query_mut::<(&mut Pos, &Vel, Option<&mut Tag>)>() {
        p.x += v.v.x;
        if let Some(mut t) = ov {
            *t = Tag {};
        }
    }
    assert_eq!(w.get::<Pos>(es[4]).unwrap().x, 5.0);
    // Unregistered types: required ones match nothing, optional ones give None, `without` ignores them.
    assert_eq!(w.query::<&Label>().into_iter().count(), 0);
    assert_eq!(w.query::<&Pos>().with::<Label>().into_iter().count(), 0);
    assert_eq!(w.query::<&Pos>().without::<Label>().into_iter().count(), 4);
    assert_eq!(w.query::<(&Pos, Option<&Label>)>().into_iter().filter(|(_, (_, l))| l.is_none()).count(), 4);
    assert_eq!(w.query::<(&Pos, &Pos)>().into_iter().len(), 4);
}

#[test]
#[should_panic(expected = "query names component Pos twice, once with &mut")]
fn query_naming_a_mut_component_twice_panics() {
    let mut w = World::new();
    let e = w.spawn();
    w.insert(e, Pos::default());
    let _ = w.query_mut::<(&mut Pos, &Pos)>().into_iter().count();
}

#[test]
#[should_panic(expected = "cannot register component 9bad")]
fn insert_with_bad_name_panics() {
    let mut w = World::new();
    let e = w.spawn();
    w.insert(e, BadName);
}

#[test]
fn registration_errors() {
    let mut w = World::new();
    let pos = w.register::<Pos>().unwrap();
    assert_eq!(w.register::<Pos>(), Ok(pos));
    assert_eq!(w.register::<SameName>(), Err(EcsError::NameTaken("Pos".into())));
    assert_eq!(w.register_dynamic("Pos", &[]), Err(EcsError::NameTaken("Pos".into())));
    assert_eq!(w.register_dynamic("", &[]), Err(EcsError::BadName("".into())));
    assert_eq!(w.register_dynamic("a-b", &[]), Err(EcsError::BadName("a-b".into())));
    assert!(w.register_dynamic(&"x".repeat(65), &[]).is_err());
    assert!(w.register_dynamic(&"x".repeat(64), &[]).is_ok());
    let dup = [FieldDef::new("a", FieldKind::I32), FieldDef::new("a", FieldKind::F32)];
    assert_eq!(w.register_dynamic("D", &dup), Err(EcsError::DuplicateName("a".into())));
    assert_eq!(w.register_dynamic("E", &[FieldDef::new("e", FieldKind::Enum(vec![]))]), Err(EcsError::BadLayout));
    let opts = FieldKind::Enum(vec!["a".into(), "a".into()]);
    assert_eq!(w.register_dynamic("E", &[FieldDef::new("e", opts)]), Err(EcsError::DuplicateName("a".into())));
    let many: Vec<FieldDef> = (0..256).map(|i| FieldDef::new(&format!("f{i}"), FieldKind::Bool)).collect();
    assert_eq!(w.register_dynamic("M", &many), Err(EcsError::BadLayout));
    assert_eq!(w.component_named("Pos"), Some(pos));
    assert_eq!(w.component_ids().len(), 12);
    let info = w.component_info(pos).unwrap();
    assert!(info.is_rust());
    assert_eq!(info.field("y"), Some(1));
    assert_eq!(info.offset(0), None);
    assert_eq!(info.size(), 0);
    assert!(w.component_info(ComponentId(0)).is_none());
    assert!(w.component_info(ComponentId(99)).is_none());
}

#[test]
fn runtime_layout_and_bytes() {
    let mut w = World::new();
    let fields = [
        FieldDef::new("flag", FieldKind::Bool),
        FieldDef::new("speed", FieldKind::F32),
        FieldDef::new("target", FieldKind::Entity),
        FieldDef::new("tint", FieldKind::Color),
        FieldDef::new("name", FieldKind::Text),
        FieldDef::new("mode", FieldKind::Enum(vec!["a".into(), "b".into()])),
        FieldDef::new("at", FieldKind::Vec2),
    ];
    let id = w.register_dynamic("Thing", &fields).unwrap();
    let info = w.component_info(id).unwrap().clone();
    let offs: Vec<Option<usize>> = (0..7).map(|i| info.offset(i)).collect();
    assert_eq!(offs, [Some(0), Some(4), Some(8), Some(16), None, Some(20), Some(24)]);
    assert_eq!(info.size(), 32);
    assert!(!info.is_rust());
    let e = w.spawn();
    assert_eq!(w.bytes(e, id), Err(EcsError::Missing));
    assert_eq!(w.add_id(e, id), Ok(true));
    assert_eq!(w.add_id(e, id), Ok(false));
    assert_eq!(w.bytes(e, id).unwrap(), [0u8; 32]);
    let t = Entity::new(2, 1);
    w.set_field(e, id, 0, &Value::Bool(true)).unwrap();
    w.set_field(e, id, 1, &Value::F32(1.5)).unwrap();
    w.set_field(e, id, 2, &Value::Entity(t)).unwrap();
    w.set_field(e, id, 3, &Value::Color(Color::new(1, 2, 3, 4))).unwrap();
    w.set_field(e, id, 4, &Value::Text("hi".into())).unwrap();
    w.set_field(e, id, 5, &Value::Enum(1)).unwrap();
    w.set_field(e, id, 6, &Value::Vec2(Vec2::new(-1.0, 2.0))).unwrap();
    assert_eq!(w.set_field(e, id, 5, &Value::Enum(2)), Err(EcsError::WrongKind));
    assert_eq!(w.set_field(e, id, 1, &Value::I32(2)), Err(EcsError::WrongKind));
    assert_eq!(w.set_field(e, id, 4, &Value::I32(2)), Err(EcsError::WrongKind));
    assert_eq!(w.set_field(e, id, 7, &Value::I32(2)), Err(EcsError::UnknownField));
    let b = w.bytes(e, id).unwrap().to_vec();
    assert_eq!(b[0], 1);
    assert_eq!(b[4..8], 1.5f32.to_le_bytes());
    assert_eq!(b[8..16], t.to_bits().to_le_bytes());
    assert_eq!(b[16..20], [1, 2, 3, 4]);
    assert_eq!(b[20..24], 1u32.to_le_bytes());
    assert_eq!(w.get_field(e, id, 4), Ok(Value::Text("hi".into())));
    assert_eq!(w.get_field(e, id, 6), Ok(Value::Vec2(Vec2::new(-1.0, 2.0))));
    // Bytes round-trip; padding is zeroed; bad bools, enums and lengths are refused.
    let mut raw = b.clone();
    raw[1] = 9;
    w.set_bytes(e, id, &raw).unwrap();
    assert_eq!(w.bytes(e, id).unwrap(), &b[..]);
    raw[0] = 2;
    assert_eq!(w.set_bytes(e, id, &raw), Err(EcsError::BadBytes));
    raw[0] = 0;
    raw[20] = 2;
    assert_eq!(w.set_bytes(e, id, &raw), Err(EcsError::BadBytes));
    assert_eq!(w.set_bytes(e, id, &raw[..31]), Err(EcsError::BadBytes));
    assert_eq!(w.get_field(e, id, 4), Ok(Value::Text("hi".into())));
    // Raw bytes are not for Rust components.
    w.insert(e, Pos::default());
    let pos = w.component_id::<Pos>().unwrap();
    assert_eq!(w.bytes(e, pos), Err(EcsError::RustComponent));
    assert_eq!(w.set_bytes(e, pos, &[]), Err(EcsError::RustComponent));
    // Removing and dead entities.
    assert_eq!(w.remove_id(e, id), Ok(true));
    assert_eq!(w.remove_id(e, id), Ok(false));
    w.destroy(e);
    assert_eq!(w.add_id(e, id), Err(EcsError::DeadEntity));
    assert_eq!(w.get_field(e, pos, 0), Err(EcsError::DeadEntity));
    assert_eq!(w.add_id(e, ComponentId(50)), Err(EcsError::UnknownComponent));
}

#[test]
fn rust_fields_by_index() {
    let mut w = World::new();
    let e = w.spawn();
    let f = w.spawn();
    w.insert(e, Label::default());
    let id = w.component_id::<Label>().unwrap();
    let names: Vec<&str> = w.component_info(id).unwrap().fields().iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["text", "on", "target"]);
    w.set_field(e, id, 0, &Value::Text("door".into())).unwrap();
    w.set_field(e, id, 1, &Value::Bool(true)).unwrap();
    w.set_field(e, id, 2, &Value::Entity(f)).unwrap();
    assert_eq!(w.get::<Label>(e), Some(&Label { text: "door".into(), on: true, target: f }));
    assert_eq!(w.get_field(e, id, 2), Ok(Value::Entity(f)));
    assert_eq!(w.set_field(e, id, 1, &Value::I32(1)), Err(EcsError::WrongKind));
    assert_eq!(w.get_field(f, id, 0), Err(EcsError::Missing));
    let tag = w.register::<Tag>().unwrap();
    assert_eq!(w.add_id(f, tag), Ok(true));
    assert!(w.has::<Tag>(f) && w.has_id(f, tag));
    assert_eq!(Tag::fields(), []);
}

#[test]
fn commands_apply_in_order() {
    let mut w = World::new();
    let a = w.spawn();
    let mut cmd = w.commands();
    let s = cmd.spawn();
    assert!(w.alive(s));
    cmd.insert(s, Pos { x: 1.0, y: 0.0 });
    cmd.insert(a, Tag {});
    cmd.remove::<Tag>(a);
    cmd.insert(a, Vel::default());
    cmd.destroy(a);
    cmd.insert(a, Tag {}); // dead by then: skipped
    let id = w.register_dynamic("N", &[FieldDef::new("n", FieldKind::I32)]).unwrap();
    cmd.add_id(s, id);
    cmd.set_field(s, id, 0, Value::I32(4));
    cmd.set_field(s, id, 0, Value::F32(1.0)); // does not fit: skipped
    cmd.push(|w: &mut World| {
        w.spawn();
    });
    assert_eq!(cmd.len(), 10);
    assert!(!w.has::<Pos>(s));
    w.apply(&mut cmd).unwrap();
    assert!(cmd.is_empty());
    assert!(!w.alive(a));
    assert_eq!(w.get::<Pos>(s).unwrap().x, 1.0);
    assert_eq!(w.get_field(s, id, 0), Ok(Value::I32(4)));
    assert_eq!(w.len(), 2);
    cmd.remove_id(s, id);
    let mut other = World::new();
    assert_eq!(other.apply(&mut cmd), Err(EcsError::OtherWorld));
    assert_eq!(cmd.len(), 1);
    w.apply(&mut cmd).unwrap();
    assert!(!w.has_id(s, id));
}

#[test]
fn query_entities_by_id() {
    let mut w = World::new();
    let a = w.spawn();
    let b = w.spawn();
    let c = w.spawn();
    w.insert(b, Tag {});
    let tag = w.component_id::<Tag>().unwrap();
    assert_eq!(w.query_entities(&Query::new()), [a, b, c]);
    assert_eq!(w.query_entities(&Query::new().without(tag)), [a, c]);
    assert_eq!(w.query_entities(&Query::new().with(tag)), [b]);
    assert!(w.query_entities(&Query::new().with(ComponentId(9))).is_empty());
    assert_eq!(w.query_entities(&Query::new().without(ComponentId(9))), [a, b, c]);
    assert!(w.query_entities(&Query::new().added(tag, w.tick())).is_empty());
}

#[test]
fn world_and_commands_are_send() {
    fn send<T: Send>() {}
    send::<World>();
    send::<Commands>();
    let w = World::new();
    assert!(format!("{w:?}").contains("World"));
}
