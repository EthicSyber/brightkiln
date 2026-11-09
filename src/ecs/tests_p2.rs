//! Piece 2: hierarchy, events, schedule, transforms and world text.

use super::*;
use crate::collide::Vec2;
use crate::Color;

crate::bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Hp { pub v: i32 }
}
crate::bk_component! {
    #[derive(Clone, Debug, PartialEq)]
    pub struct Every { pub b: bool, pub i: i32, pub u: u32, pub f: f32, pub p: Vec2, pub c: Color, pub e: Entity, pub t: String }
}
impl Default for Every {
    fn default() -> Self {
        let c = Color { r: 0, g: 0, b: 0, a: 0 };
        Every { b: false, i: 0, u: 0, f: 0.0, p: Vec2::default(), c, e: Entity::default(), t: String::new() }
    }
}
crate::bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Boom { pub at: Entity, pub power: i32 }
}

type Log = std::sync::Arc<std::sync::Mutex<Vec<(String, u64, u64)>>>;

fn spawned(w: &World, cur: &mut EventCursor) -> Vec<Entity> {
    w.read_events::<Spawned>(cur).iter().map(|s| s.entity).collect()
}

#[test]
fn builtins_registered_first() {
    let w = World::new();
    assert_eq!(w.component_id::<Name>(), Some(ComponentId(1)));
    assert_eq!(w.component_id::<Transform2D>(), Some(ComponentId(2)));
    assert_eq!(w.component_id::<GlobalTransform2D>(), Some(ComponentId(3)));
    assert_eq!(w.event_kind::<Spawned>(), Some(EventKind(1)));
    assert_eq!(w.event_kind::<Destroyed>(), Some(EventKind(2)));
    assert_eq!(w.event_kind::<ComponentAdded>(), Some(EventKind(3)));
    assert_eq!(w.event_kind::<ComponentRemoved>(), Some(EventKind(4)));
    assert_eq!(w.event_kind_named("Spawned"), Some(EventKind(1)));
    assert_eq!(w.event_kinds().len(), 6);
    assert_eq!(Transform2D::default().scale, Vec2::new(1.0, 1.0));
}

#[test]
fn hierarchy_order_and_errors() {
    let mut w = World::new();
    let [a, b, c, d] = [w.spawn(), w.spawn(), w.spawn(), w.spawn()];
    assert_eq!(w.roots(), [a, b, c, d]);
    w.set_parent(b, Some(a), 0).unwrap();
    w.set_parent(c, Some(a), 0).unwrap();
    w.set_parent(d, Some(a), 1).unwrap();
    assert_eq!(w.children(a), [c, d, b]);
    assert_eq!(w.child_count(a), 3);
    assert_eq!(w.roots(), [a]);
    // within the same parent the index counts after removal
    w.set_parent(c, Some(a), 2).unwrap();
    assert_eq!(w.children(a), [d, b, c]);
    w.set_parent(c, Some(a), 99).unwrap();
    assert_eq!(w.children(a), [d, b, c]);
    assert_eq!(w.sibling_index(b), Some(1));
    w.set_parent(b, Some(d), usize::MAX).unwrap();
    assert_eq!(w.parent(b), Some(d));
    assert_eq!(w.descendants(a), [d, b, c]);
    assert_eq!(w.set_parent(a, Some(b), 0), Err(EcsError::Cycle));
    assert_eq!(w.set_parent(a, Some(a), 0), Err(EcsError::Cycle));
    w.set_parent(d, None, 0).unwrap();
    assert_eq!(w.roots(), [d, a]);
    assert_eq!(w.parent(d), None);
    let gone = w.spawn();
    w.destroy(gone);
    assert_eq!(w.set_parent(gone, None, 0), Err(EcsError::DeadEntity));
    assert_eq!(w.set_parent(a, Some(gone), 0), Err(EcsError::DeadEntity));
    assert_eq!(w.parent(gone), None);
    assert!(w.children(gone).is_empty());
    assert_eq!(w.sibling_index(gone), None);
}

#[test]
fn destroy_is_recursive_with_events_in_order() {
    let mut w = World::new();
    let mut cur = EventCursor::new();
    let [a, b, c, d] = [w.spawn(), w.spawn(), w.spawn(), w.spawn()];
    w.set_parent(b, Some(a), usize::MAX).unwrap();
    w.set_parent(c, Some(b), usize::MAX).unwrap();
    w.set_parent(d, Some(a), usize::MAX).unwrap();
    w.insert(b, Hp { v: 1 });
    let hp = w.component_id::<Hp>().unwrap();
    let _ = w.read_events::<Destroyed>(&mut cur);
    let mut rc = cur;
    assert!(w.destroy(a));
    assert!(!w.destroy(a));
    assert!(w.is_empty() && w.roots().is_empty());
    let order: Vec<Entity> = w.read_events::<Destroyed>(&mut cur).iter().map(|x| x.entity).collect();
    assert_eq!(order, [c, b, d, a]);
    let removed: Vec<_> = w.read_events::<ComponentRemoved>(&mut rc).iter().map(|x| (x.entity, x.component)).collect();
    assert_eq!(removed, [(b, hp.0)]);
    // slots come back first-in first-out in destruction order
    assert_eq!(w.spawn().index(), c.index());
}

#[test]
fn destroy_keep_children_keeps_place_and_global() {
    let mut w = World::new();
    let [x, p, y] = [w.spawn(), w.spawn(), w.spawn()];
    let (c1, c2) = (w.spawn(), w.spawn());
    w.insert(p, Transform2D { pos: Vec2::new(10.0, 5.0), angle: 90.0, scale: Vec2::new(2.0, 2.0) });
    w.insert(c1, Transform2D::at(Vec2::new(1.0, 0.0)));
    w.set_parent(c1, Some(p), usize::MAX).unwrap();
    w.set_parent(c2, Some(p), usize::MAX).unwrap();
    propagate_transforms(&mut w);
    let g = *w.get::<GlobalTransform2D>(c1).unwrap();
    assert_eq!(g.pos, Vec2::new(10.0, 7.0));
    assert!(w.destroy_keep_children(p));
    assert_eq!(w.roots(), [x, c1, c2, y]);
    let t = *w.get::<Transform2D>(c1).unwrap();
    assert_eq!((t.pos, t.angle, t.scale), (Vec2::new(10.0, 7.0), 90.0, Vec2::new(2.0, 2.0)));
    assert!(!w.has::<Transform2D>(c2));
    assert!(!w.destroy_keep_children(p));
}

#[test]
fn keep_global_under_rotated_scaled_parent() {
    let mut w = World::new();
    let [p, q, c] = [w.spawn(), w.spawn(), w.spawn()];
    w.insert(p, Transform2D { pos: Vec2::new(3.0, -4.0), angle: 30.0, scale: Vec2::new(2.0, 0.5) });
    w.insert(q, Transform2D { pos: Vec2::new(-7.0, 2.0), angle: -45.0, scale: Vec2::new(1.5, 3.0) });
    w.insert(c, Transform2D { pos: Vec2::new(4.0, 1.0), angle: 10.0, scale: Vec2::new(1.0, 2.0) });
    w.set_parent(c, Some(p), 0).unwrap();
    propagate_transforms(&mut w);
    let before = *w.get::<GlobalTransform2D>(c).unwrap();
    w.set_parent_keep_global(c, Some(q), 0).unwrap();
    propagate_transforms(&mut w);
    let after = *w.get::<GlobalTransform2D>(c).unwrap();
    let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
    assert!(close(before.pos.x, after.pos.x) && close(before.pos.y, after.pos.y), "{before:?} {after:?}");
    assert!(close(before.angle, after.angle));
    assert!(close(before.scale.x, after.scale.x) && close(before.scale.y, after.scale.y));
    // zero parent scale: position 0 along that axis, scale kept from the global
    let z = GlobalTransform2D { pos: Vec2::default(), angle: 0.0, scale: Vec2::new(0.0, 1.0) };
    let l = z.local_of(&before);
    assert_eq!((l.pos.x, l.scale.x), (0.0, before.scale.x));
}

#[test]
fn propagate_passes_through_and_keeps_ticks() {
    let mut w = World::new();
    let [a, mid, leaf] = [w.spawn(), w.spawn(), w.spawn()];
    w.insert(a, Transform2D::at(Vec2::new(5.0, 0.0)));
    w.insert(leaf, Transform2D::at(Vec2::new(0.0, 1.0)));
    w.set_parent(mid, Some(a), 0).unwrap();
    w.set_parent(leaf, Some(mid), 0).unwrap();
    propagate_transforms(&mut w);
    assert!(!w.has::<GlobalTransform2D>(mid));
    assert_eq!(w.get::<GlobalTransform2D>(leaf).unwrap().pos, Vec2::new(5.0, 1.0));
    let gid = w.component_id::<GlobalTransform2D>().unwrap();
    let t0 = w.changed_tick(leaf, gid).unwrap();
    w.advance_tick();
    propagate_transforms(&mut w);
    assert_eq!(w.changed_tick(leaf, gid), Some(t0));
    w.get_mut::<Transform2D>(a).unwrap().pos.x = 6.0;
    propagate_transforms(&mut w);
    assert_eq!(w.changed_tick(leaf, gid), Some(w.tick()));
    assert_eq!(w.get::<GlobalTransform2D>(leaf).unwrap().pos, Vec2::new(6.0, 1.0));
    assert_eq!(w.get::<GlobalTransform2D>(a).unwrap().apply(Vec2::new(1.0, 1.0)), Vec2::new(7.0, 1.0));
}

#[test]
fn events_are_kept_two_steps_and_read_once() {
    let mut w = World::new();
    let mut late = EventCursor::new();
    let mut cur = EventCursor::new();
    let a = w.spawn();
    assert_eq!(spawned(&w, &mut cur), [a]);
    assert!(spawned(&w, &mut cur).is_empty());
    w.update_events();
    let b = w.spawn();
    assert_eq!(spawned(&w, &mut cur), [b]);
    w.update_events();
    // a reader that never read sees what is still held: b (a was dropped)
    assert_eq!(spawned(&w, &mut late), [b]);
    w.update_events();
    assert!(spawned(&w, &mut EventCursor::new()).is_empty());
    // typed events and access by kind
    let seq = w.send_event(Boom { at: a, power: 3 });
    let kind = w.event_kind::<Boom>().unwrap();
    assert_eq!(w.read_event_seqs(kind, &mut EventCursor::new()), Ok(vec![seq]));
    assert_eq!(w.event_field(kind, seq, 1), Ok(Value::I32(3)));
    assert_eq!(w.event_field(kind, seq, 2), Err(EcsError::UnknownField));
    assert_eq!(w.event_field(kind, seq + 1, 0), Err(EcsError::Missing));
    assert_eq!(w.event_field(EventKind(99), seq, 0), Err(EcsError::UnknownEvent));
    assert_eq!(w.send_event_values(kind, &[Value::Entity(a)]).map(|_| ()), Ok(()));
    assert_eq!(w.send_event_values(kind, &[Value::I32(1)]), Err(EcsError::WrongKind));
    let all: Vec<_> = w.read_events::<Boom>(&mut EventCursor::new()).into_iter().copied().collect();
    assert_eq!(all, [Boom { at: a, power: 3 }, Boom { at: a, power: 0 }]);
}

#[test]
fn dynamic_events() {
    let mut w = World::new();
    let fields = [FieldDef::new("n", FieldKind::U32), FieldDef::new("label", FieldKind::Text)];
    let k = w.register_event_dynamic("Score", &fields).unwrap();
    assert_eq!(w.register_event_dynamic("Score", &[]), Err(EcsError::NameTaken("Score".into())));
    assert_eq!(w.event_info(k).unwrap().name(), "Score");
    let s1 = w.send_event_values(k, &[Value::U32(7)]).unwrap();
    let s2 = w.send_event_values(k, &[Value::U32(8), Value::Text("hi".into())]).unwrap();
    assert_eq!(w.send_event_values(k, &[Value::Bool(true)]), Err(EcsError::WrongKind));
    let three = [Value::U32(1), Value::Text(String::new()), Value::U32(1)];
    assert_eq!(w.send_event_values(k, &three), Err(EcsError::UnknownField));
    let mut cur = EventCursor::new();
    assert_eq!(w.read_event_seqs(k, &mut cur), Ok(vec![s1, s2]));
    assert_eq!(w.event_field(k, s1, 1), Ok(Value::Text(String::new())));
    assert_eq!(w.event_field(k, s2, 1), Ok(Value::Text("hi".into())));
    assert!(w.read_events::<Spawned>(&mut cur).is_empty());
}

#[test]
fn component_events_and_command_spawns() {
    let mut w = World::new();
    let mut add = EventCursor::new();
    let mut sp = EventCursor::new();
    let e = w.spawn();
    w.insert(e, Hp { v: 1 });
    w.insert(e, Hp { v: 2 }); // replacing sends nothing
    let unit = w.register_dynamic("Unit", &[]).unwrap();
    w.add_id(e, unit).unwrap();
    w.add_id(e, unit).unwrap();
    let hp = w.component_id::<Hp>().unwrap();
    let got: Vec<_> = w.read_events::<ComponentAdded>(&mut add).iter().map(|x| x.component).collect();
    assert_eq!(got, [hp.0, unit.0]);
    let _ = spawned(&w, &mut sp);
    let mut cmd = w.commands();
    let n = cmd.spawn();
    assert!(cmd.is_empty());
    assert_eq!(cmd.len(), 0);
    assert!(w.alive(n) && w.roots().contains(&n));
    cmd.insert(n, Hp { v: 5 });
    cmd.set_parent(n, Some(e), 0);
    cmd.send_event(Boom { at: n, power: 1 });
    assert_eq!(cmd.len(), 3);
    assert!(spawned(&w, &mut sp).is_empty());
    w.apply(&mut cmd).unwrap();
    assert_eq!(spawned(&w, &mut sp), [n]);
    assert_eq!(w.children(e), [n]);
    assert_eq!(w.read_events::<Boom>(&mut EventCursor::new()).len(), 1);
    let mut cmd = w.commands();
    cmd.destroy_keep_children(e);
    w.apply(&mut cmd).unwrap();
    assert_eq!(w.roots(), [n]);
}

#[test]
fn schedule_order_ticks_and_commands() {
    use std::sync::Arc;
    let log: Log = Arc::default();
    let mut s = Schedule::new();
    let sys = |name: &'static str, log: &Log| {
        let log = Arc::clone(log);
        move |_: &mut World, ctx: &mut SystemCtx| log.lock().unwrap().push((name.into(), ctx.last_run, ctx.this_run))
    };
    s.add("b", sys("b", &log)).unwrap();
    s.add_before("b", "a", sys("a", &log)).unwrap();
    s.add_after("a", "m", sys("m", &log)).unwrap();
    assert_eq!(s.names(), ["a", "m", "b"]);
    assert_eq!(s.add("a", sys("x", &log)).err(), Some(EcsError::SystemNameTaken("a".into())));
    assert_eq!(s.add_after("zz", "q", sys("q", &log)).err(), Some(EcsError::UnknownSystem("zz".into())));
    assert_eq!(s.add("bad name", sys("q", &log)).err(), Some(EcsError::BadName("bad name".into())));
    let mut w = World::new();
    s.run(&mut w, 1.0 / 60.0).unwrap();
    s.run(&mut w, 1.0 / 60.0).unwrap();
    let got = log.lock().unwrap().clone();
    let want: Vec<(String, u64, u64)> = [("a", 0, 2), ("m", 0, 3), ("b", 0, 4), ("a", 2, 5), ("m", 3, 6), ("b", 4, 7)]
        .iter()
        .map(|&(n, l, t)| (n.to_string(), l, t))
        .collect();
    assert_eq!(got, want);
    assert_eq!(s.last_run("b"), Some(7));
    assert!(s.remove("m") && !s.remove("m"));
    assert!(!s.contains("m") && s.len() == 2 && !s.is_empty());
    assert!(format!("{s:?}").contains("\"a\""));
}

#[test]
fn schedule_change_detection_and_events_once() {
    use std::sync::{Arc, Mutex};
    let seen: Arc<Mutex<Vec<(usize, usize)>>> = Arc::default();
    let mut s = Schedule::new();
    s.add("spawner", |w: &mut World, ctx: &mut SystemCtx| {
        if w.len() < 2 {
            let e = ctx.commands.spawn();
            ctx.commands.insert(e, Hp { v: 0 });
        }
        for (_, mut h) in w.query_mut::<&mut Hp>() {
            h.v += 1;
        }
    })
    .unwrap();
    let seen2 = Arc::clone(&seen);
    s.add("watch", move |w: &mut World, ctx: &mut SystemCtx| {
        let changed = w.query::<&Hp>().changed::<Hp>(ctx.last_run).into_iter().count();
        let new = ctx.read::<Spawned>(w).len();
        seen2.lock().unwrap().push((changed, new));
    })
    .unwrap();
    let mut w = World::new();
    for _ in 0..3 {
        s.run(&mut w, 0.1).unwrap();
    }
    assert_eq!(*seen.lock().unwrap(), [(1, 1), (2, 1), (2, 0)]);
}

#[test]
fn text_round_trip_every_kind() {
    let mut w = World::new();
    let a = w.spawn();
    w.insert(a, Name::new("A \"quoted\"\\\n"));
    let b = w.spawn();
    w.set_parent(b, Some(a), 0).unwrap();
    let c = w.spawn();
    let every = Every {
        b: true,
        i: -3,
        u: 4_000_000_000,
        f: -0.0,
        p: Vec2::new(f32::NAN, 1e-7),
        c: Color { r: 1, g: 0xab, b: 255, a: 0 },
        e: b,
        t: "tab\there".into(),
    };
    w.insert(c, every.clone());
    w.insert(c, Transform2D { pos: Vec2::new(0.1, -2.5), angle: 33.3, scale: Vec2::new(f32::INFINITY, 1.0) });
    let modes = vec!["walk".to_string(), "fly".to_string()];
    let unit = w.register_dynamic("Unit", &[FieldDef::new("mode", FieldKind::Enum(modes))]).unwrap();
    w.add_id(b, unit).unwrap();
    w.set_field(b, unit, 0, &Value::Enum(1)).unwrap();
    let text = w.to_text();
    assert!(text.contains("entity #1\n"), "{text}");
    assert!(text.contains(" e=#1 "), "{text}");
    assert!(text.contains("Unit mode=fly"), "{text}");
    assert!(text.contains("f=-0 "), "{text}");
    assert!(text.contains("c=#01abff00"), "{text}");

    let mut v = World::new();
    v.register::<Every>().unwrap();
    v.register_dynamic("Unit", &[FieldDef::new("mode", FieldKind::Enum(vec!["walk".into(), "fly".into()]))]).unwrap();
    let pre = v.spawn();
    let roots = v.load_text(&text).unwrap();
    assert_eq!(v.roots()[0], pre);
    assert_eq!(roots.len(), 2);
    assert_eq!(v.to_text().replace("entity\n", ""), format!("{}entity\n", text).replace("entity\n", ""));
    let (na, nc) = (roots[0], roots[1]);
    let nb = v.children(na)[0];
    let got = v.get::<Every>(nc).unwrap();
    assert_eq!(got.e, nb);
    assert_eq!(got.f.to_bits(), (-0.0f32).to_bits());
    assert!(got.p.x.is_nan() && got.p.y == 1e-7);
    assert_eq!((got.t.as_str(), got.c, got.u), ("tab\there", every.c, every.u));
    assert_eq!(v.get::<Name>(na).unwrap().name, "A \"quoted\"\\\n");
    assert!(v.has::<GlobalTransform2D>(nc));
}

#[test]
fn text_dead_references_and_defaults() {
    let mut w = World::new();
    let e = w.spawn();
    let gone = w.spawn();
    w.insert(e, Boom { at: gone, power: 2 });
    w.destroy(gone);
    let text = w.to_text();
    assert_eq!(text, "brightkiln-world 1\nentity\n  Boom at=none power=2\n");
    let mut v = World::new();
    v.register::<Boom>().unwrap();
    let r = v.load_text("brightkiln-world 1\n\nentity \"x\"\n  Boom power=4\n  Transform2D\n").unwrap();
    assert_eq!(v.get::<Boom>(r[0]), Some(&Boom { at: Entity::default(), power: 4 }));
    assert_eq!(v.get::<Transform2D>(r[0]), Some(&Transform2D::default()));
}

#[test]
fn text_errors_have_lines_and_change_nothing() {
    let mut w = World::new();
    w.register::<Boom>().unwrap();
    let cases: &[(&str, usize, &str)] = &[
        ("", 1, "expected \"brightkiln-world 1\""),
        ("entity\n", 1, "expected \"brightkiln-world 1\""),
        ("brightkiln-world 1\n  entity\n", 2, "entity indented more than one level under the one before"),
        ("brightkiln-world 1\nentity\n    entity\n", 3, "entity indented more than one level under the one before"),
        ("brightkiln-world 1\nentity\n Boom\n", 3, "indent by two spaces per level"),
        ("brightkiln-world 1\nentity\n\tBoom\n", 3, "indent with spaces, not tabs"),
        ("brightkiln-world 1\nBoom\n", 2, "component Boom must be indented one level under its entity"),
        ("brightkiln-world 1\nentity\n  Nope\n", 3, "unknown component Nope"),
        ("brightkiln-world 1\nentity\n  Boom pow=1\n", 3, "Boom has no field pow"),
        ("brightkiln-world 1\nentity\n  Boom power=x\n", 3, "bad value for Boom.power"),
        ("brightkiln-world 1\nentity\n  Boom power=1 2\n", 3, "bad value for Boom.power"),
        ("brightkiln-world 1\nentity\n  Boom power=1 power=2\n", 3, "field power is given twice"),
        ("brightkiln-world 1\nentity\n  Boom\n  Boom\n", 4, "component Boom is given twice"),
        ("brightkiln-world 1\nentity\n  Boom at=#2\nentity #1\n", 3, "#2 is not defined"),
        ("brightkiln-world 1\nentity #1\nentity #1\n", 3, "#1 is used twice"),
        ("brightkiln-world 1\nentity x\n", 2, "expected #number, not \"x\""),
        ("brightkiln-world 1\nentity \"a\" \"b\"\n", 2, "expected an optional #number and an optional name in quotes"),
        ("brightkiln-world 1\nentity \"a\n", 2, "unterminated text"),
        ("brightkiln-world 1\nentity \"a\\q\"\n", 2, "unknown escape in text"),
        ("brightkiln-world 1\nentity\n  Boom power\n", 3, "expected field=value"),
    ];
    for &(text, line, message) in cases {
        let got = w.load_text(text).unwrap_err();
        assert_eq!((got.line, got.message.as_str()), (line, message), "{text:?}");
    }
    assert!(w.is_empty());
    assert_eq!(WorldTextError { line: 3, column: 0, message: "m".into() }.to_string(), "line 3: m");
    let dir = std::env::temp_dir().join(format!("bk_world_{}.txt", std::process::id()));
    let e = w.spawn();
    w.insert(e, Name::new("saved"));
    w.save(&dir).unwrap();
    let mut v = World::new();
    v.load(&dir).unwrap();
    assert_eq!(v.to_text(), w.to_text());
    let _ = std::fs::remove_file(&dir);
    assert_eq!(v.load(&dir).unwrap_err().line, 0);
}

#[test]
fn clear_destroys_everything() {
    let mut w = World::new();
    let a = w.spawn();
    let b = w.spawn();
    w.set_parent(b, Some(a), 0).unwrap();
    w.spawn();
    w.clear();
    assert!(w.is_empty() && w.roots().is_empty());
}
