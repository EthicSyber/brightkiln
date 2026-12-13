//! The ECS C API against the Rust one: random entity and component changes made through C give the same entities,
//! fields and query results as in Rust; systems, commands, events, the hierarchy, transforms and world text work
//! from C; and every call checks its handles, entities, ids and values.

use brightkiln::collide::Vec2;
use brightkiln::ecs::{ComponentId, FieldDef, FieldKind, GlobalTransform2D, Query, Transform2D, Value, World};
use brightkiln::*;
use proptest::prelude::*;
use std::os::raw::{c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A handle number no object has (far past any the tests make).
const DEAD_HANDLE: usize = 1 << 40;

fn s(t: &str) -> (*const c_char, usize) {
    (t.as_ptr() as *const c_char, t.len())
}

fn message() -> String {
    let mut buf = vec![0u8; 512];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

fn world() -> *mut BkEcsWorld {
    let mut w = null_mut();
    assert_eq!(unsafe { bk_ecs_world_new(&mut w) }, BK_OK);
    w
}

fn spawn(w: *mut BkEcsWorld) -> u64 {
    let mut e = 0;
    assert_eq!(unsafe { bk_ecs_spawn(w, &mut e) }, BK_OK);
    e
}

fn def(name: &'static str, kind: u32, options: &'static str) -> BkEcsFieldDef {
    BkEcsFieldDef {
        name: name.as_ptr() as *const c_char,
        name_len: name.len(),
        kind,
        options: options.as_ptr() as *const c_char,
        options_len: options.len(),
    }
}

fn value(kind: u32) -> BkEcsValue {
    BkEcsValue {
        kind,
        i: 0,
        u: 0,
        f: 0.0,
        v: BkVec2 { x: 0.0, y: 0.0 },
        color: 0,
        entity: 0,
        text: null(),
        text_len: 0,
    }
}

fn i32v(i: i32) -> BkEcsValue {
    BkEcsValue { i, ..value(BK_ECS_FIELD_I32) }
}

fn text_of(f: impl Fn(*mut u8, usize, *mut usize) -> i32) -> String {
    let mut len = 0;
    assert_eq!(f(null_mut(), 0, &mut len), BK_OK);
    let mut buf = vec![0u8; len];
    assert_eq!(f(buf.as_mut_ptr(), len, &mut len), BK_OK);
    String::from_utf8(buf).unwrap()
}

fn list_of<T: Copy + Default>(f: impl Fn(*mut T, usize, *mut usize) -> i32) -> Vec<T> {
    let mut n = 0;
    assert_eq!(f(null_mut(), 0, &mut n), BK_OK);
    let mut v = vec![T::default(); n];
    assert_eq!(f(v.as_mut_ptr(), n, &mut n), BK_OK);
    v
}

/// A component "Stats { hp: i32, mode: enum(calm, angry), tag: text, home: vec2 }" in a C world.
fn stats(w: *mut BkEcsWorld) -> u32 {
    let defs = [
        def("hp", BK_ECS_FIELD_I32, ""),
        def("mode", BK_ECS_FIELD_ENUM, "calm\nangry"),
        def("tag", BK_ECS_FIELD_TEXT, ""),
        def("home", BK_ECS_FIELD_VEC2, ""),
    ];
    let (n, l) = s("Stats");
    let mut id = 0;
    assert_eq!(unsafe { bk_ecs_register(w, n, l, defs.as_ptr(), defs.len(), &mut id) }, BK_OK);
    id
}

#[test]
fn components_fields_and_bytes() {
    let w = world();
    let id = stats(w);
    assert_eq!(id, 11, "user components start after the built-ins");
    let e = spawn(w);
    unsafe {
        assert_eq!(bk_ecs_add_id(w, e, id), 1);
        assert_eq!(bk_ecs_add_id(w, e, id), 0);
        assert_eq!(bk_ecs_has_id(w, e, id), 1);
        assert_eq!(bk_ecs_set_field(w, e, id, 0, &i32v(-7)), BK_OK);
        let mode = BkEcsValue { u: 1, ..value(BK_ECS_FIELD_ENUM) };
        assert_eq!(bk_ecs_set_field(w, e, id, 1, &mode), BK_OK);
        let (t, tl) = s("héro");
        let tag = BkEcsValue { text: t, text_len: tl, ..value(BK_ECS_FIELD_TEXT) };
        assert_eq!(bk_ecs_set_field(w, e, id, 2, &tag), BK_OK);
        let mut v = value(0);
        assert_eq!(bk_ecs_get_field(w, e, id, 0, &mut v), BK_OK);
        assert_eq!((v.kind, v.i), (BK_ECS_FIELD_I32, -7));
        assert_eq!(bk_ecs_get_field(w, e, id, 2, &mut v), BK_OK);
        assert_eq!((v.kind, v.text_len, v.text.is_null()), (BK_ECS_FIELD_TEXT, "héro".len(), true));
        assert_eq!(text_of(|b, c, l| bk_ecs_get_text(w, e, id, 2, b, c, l)), "héro");
        // wrong kind, unknown field, text through get_text only
        assert_eq!(bk_ecs_set_field(w, e, id, 0, &BkEcsValue { u: 1, ..value(BK_ECS_FIELD_U32) }), BK_ERR_INVALID);
        assert_eq!(message(), "the value does not fit the field");
        assert_eq!(bk_ecs_get_field(w, e, id, 9, &mut v), BK_ERR_INVALID);
        assert_eq!(message(), "the component has no such field");
        let mut len = 0;
        assert_eq!(bk_ecs_get_text(w, e, id, 0, null_mut(), 0, &mut len), BK_ERR_INVALID);
        assert_eq!(bk_ecs_set_field(w, e, id, 0, &BkEcsValue { kind: 99, ..i32v(0) }), BK_ERR_INVALID);
        assert_eq!(bk_ecs_set_field(w, e, id, 1, &BkEcsValue { u: 2, ..value(BK_ECS_FIELD_ENUM) }), BK_ERR_INVALID);
        // bytes: i32, u32 enum, then vec2 (text kept apart)
        let b = list_of(|p, c, n| bk_ecs_bytes(w, e, id, p, c, n));
        let mut want = (-7i32).to_le_bytes().to_vec();
        want.extend(1u32.to_le_bytes());
        want.extend([0u8; 8]);
        assert_eq!(b, want);
        let mut info = BkEcsTypeInfo::default();
        assert_eq!(bk_ecs_component_info(w, id, &mut info), BK_OK);
        assert_eq!((info.field_count, info.size, info.is_rust), (4, 16, 0));
        let mut fi = BkEcsFieldInfo::default();
        assert_eq!(bk_ecs_component_field(w, id, 1, &mut fi), BK_OK);
        assert_eq!((fi.kind, fi.option_count, fi.offset), (BK_ECS_FIELD_ENUM, 2, 4));
        assert_eq!(bk_ecs_component_field(w, id, 2, &mut fi), BK_OK);
        assert_eq!(fi.offset, usize::MAX);
        assert_eq!(text_of(|p, c, l| bk_ecs_component_option_name(w, id, 1, 1, p, c, l)), "angry");
        assert_eq!(text_of(|p, c, l| bk_ecs_component_name(w, id, p, c, l)), "Stats");
        let (n, l) = s("home");
        let mut idx = 0;
        assert_eq!(bk_ecs_field_index(w, id, n, l, &mut idx), 1);
        assert_eq!(idx, 3);
        let mut b2 = b.clone();
        b2[8..12].copy_from_slice(&2.5f32.to_le_bytes());
        assert_eq!(bk_ecs_set_bytes(w, e, id, b2.as_ptr(), b2.len()), BK_OK);
        assert_eq!(bk_ecs_get_field(w, e, id, 3, &mut v), BK_OK);
        assert_eq!((v.v.x, v.v.y), (2.5, 0.0));
        assert_eq!(bk_ecs_set_bytes(w, e, id, b2.as_ptr(), 3), BK_ERR_INVALID);
        // the built-ins by id, and a Rust component's bytes
        let (n, l) = s("Transform2D");
        let mut t = 0;
        assert_eq!(bk_ecs_component_named(w, n, l, &mut t), 1);
        assert_eq!(t, BK_ECS_C_TRANSFORM2D);
        assert_eq!(bk_ecs_add_id(w, e, BK_ECS_C_TRANSFORM2D), 1);
        assert_eq!(bk_ecs_get_field(w, e, BK_ECS_C_TRANSFORM2D, 2, &mut v), BK_OK);
        assert_eq!((v.kind, v.v.x, v.v.y), (BK_ECS_FIELD_VEC2, 1.0, 1.0));
        assert_eq!(bk_ecs_bytes(w, e, BK_ECS_C_TRANSFORM2D, null_mut(), 0, &mut len), BK_ERR_INVALID);
        assert_eq!(list_of(|p, c, n| bk_ecs_components_of(w, e, p, c, n)), [BK_ECS_C_TRANSFORM2D, id]);
        // a second registration of the name fails
        let (n, l) = s("Stats");
        assert_eq!(bk_ecs_register(w, n, l, null(), 0, &mut t), BK_ERR_INVALID);
        assert_eq!(message(), "component name \"Stats\" is already used");
        let bad = [def("x", BK_ECS_FIELD_I32, "a")];
        let (n, l) = s("Other");
        assert_eq!(bk_ecs_register(w, n, l, bad.as_ptr(), 1, &mut t), BK_ERR_INVALID);
        assert_eq!(bk_ecs_free_check(w), BK_OK);
    }
}

unsafe fn bk_ecs_free_check(w: *mut BkEcsWorld) -> i32 {
    let r = bk_ecs_world_free(w);
    assert_eq!(bk_ecs_world_free(w), BK_ERR_HANDLE);
    r
}

#[test]
fn handles_entities_and_ids_are_checked() {
    unsafe {
        let mut e = 0;
        assert_eq!(bk_ecs_spawn(null_mut(), &mut e), BK_ERR_NULL);
        assert_eq!(bk_ecs_spawn(DEAD_HANDLE as *mut BkEcsWorld, &mut e), BK_ERR_HANDLE);
        assert_eq!(bk_ecs_world_free(null_mut()), BK_OK);
        let w = world();
        assert_eq!(bk_ecs_spawn(w, null_mut()), BK_ERR_NULL);
        let a = spawn(w);
        assert_eq!(bk_ecs_destroy(w, a), 1);
        assert_eq!(bk_ecs_destroy(w, a), 0);
        assert_eq!(bk_ecs_alive(w, a), 0);
        assert_eq!(bk_ecs_alive(w, 0), 0);
        assert_eq!(bk_ecs_add_id(w, a, BK_ECS_C_NAME), BK_ERR_INVALID);
        assert_eq!(message(), "the entity is not alive");
        let b = spawn(w);
        assert_ne!(a, b, "a reused slot gets a new generation");
        assert_eq!(b & 0xFFFF_FFFF, a & 0xFFFF_FFFF);
        assert_eq!(bk_ecs_add_id(w, b, 999), BK_ERR_INVALID);
        assert_eq!(message(), "no such component");
        let mut parent = 0;
        assert_eq!(bk_ecs_parent(w, a, &mut parent), BK_ERR_INVALID);
        let mut tick = 0;
        assert_eq!(bk_ecs_tick(w, &mut tick), BK_OK);
        assert_eq!(tick, 1);
        assert_eq!(bk_ecs_advance_tick(w, null_mut()), BK_OK);
        assert_eq!(bk_ecs_tick(w, &mut tick), BK_OK);
        assert_eq!(tick, 2);
        let mut s = null_mut();
        assert_eq!(bk_ecs_schedule_new(&mut s), BK_OK);
        assert_eq!(bk_ecs_schedule_run(s, w, f32::NAN), BK_ERR_INVALID);
        assert_eq!(bk_ecs_schedule_run(s, w, -1.0), BK_ERR_INVALID);
        assert_eq!(bk_ecs_schedule_run(s, w, 0.5), BK_OK);
        assert_eq!(bk_ecs_schedule_free(s), BK_OK);
        assert_eq!(bk_ecs_schedule_free(s), BK_ERR_HANDLE);
        let mut c = null_mut();
        assert_eq!(bk_ecs_commands_new(w, &mut c), BK_OK);
        assert_eq!(bk_ecs_commands_free(c), BK_OK);
        assert_eq!(bk_ecs_cmd_destroy(c, b), BK_ERR_HANDLE);
        assert_eq!(bk_ecs_world_free(w), BK_OK);
        assert_eq!(bk_ecs_alive(w, b), BK_ERR_HANDLE);
    }
}

#[derive(Clone, Debug)]
enum Op {
    Spawn,
    Destroy(usize),
    Add(usize, usize),
    Remove(usize, usize),
    Set(usize, usize, i32),
    Tick,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => Just(Op::Spawn),
        1 => (0..16usize).prop_map(Op::Destroy),
        3 => (0..16usize, 0..3usize).prop_map(|(e, c)| Op::Add(e, c)),
        1 => (0..16usize, 0..3usize).prop_map(|(e, c)| Op::Remove(e, c)),
        2 => (0..16usize, 0..3usize, any::<i32>()).prop_map(|(e, c, v)| Op::Set(e, c, v)),
        1 => Just(Op::Tick),
    ]
}

fn run_ops(ops: &[Op]) {
    let w = world();
    let mut rw = World::new();
    let mut ids = Vec::new();
    for n in ["A", "B", "C"] {
        let d = [def("v", BK_ECS_FIELD_I32, "")];
        let (p, l) = s(n);
        let mut id = 0;
        assert_eq!(unsafe { bk_ecs_register(w, p, l, d.as_ptr(), 1, &mut id) }, BK_OK);
        let rid = rw.register_dynamic(n, &[FieldDef::new("v", FieldKind::I32)]).unwrap();
        assert_eq!(rid.0, id);
        ids.push(id);
    }
    let mut ents: Vec<u64> = Vec::new();
    let pick = |ents: &Vec<u64>, i: usize| if ents.is_empty() { 0 } else { ents[i % ents.len()] };
    for o in ops {
        unsafe {
            match *o {
                Op::Spawn => {
                    let e = spawn(w);
                    assert_eq!(rw.spawn().to_bits(), e);
                    ents.push(e);
                }
                Op::Destroy(i) => {
                    let e = pick(&ents, i);
                    assert_eq!(bk_ecs_destroy(w, e) == 1, rw.destroy(ecs::Entity::from_bits(e)));
                }
                Op::Add(i, c) => {
                    let e = pick(&ents, i);
                    let r = rw.add_id(ecs::Entity::from_bits(e), ComponentId(ids[c]));
                    let cr = bk_ecs_add_id(w, e, ids[c]);
                    assert_eq!(cr, r.map_or(BK_ERR_INVALID, i32::from));
                }
                Op::Remove(i, c) => {
                    let e = pick(&ents, i);
                    let r = rw.remove_id(ecs::Entity::from_bits(e), ComponentId(ids[c]));
                    assert_eq!(bk_ecs_remove_id(w, e, ids[c]), r.map_or(BK_ERR_INVALID, i32::from));
                }
                Op::Set(i, c, v) => {
                    let e = pick(&ents, i);
                    let r = rw.set_field(ecs::Entity::from_bits(e), ComponentId(ids[c]), 0, &Value::I32(v));
                    let cr = bk_ecs_set_field(w, e, ids[c], 0, &i32v(v));
                    assert_eq!(cr == BK_OK, r.is_ok());
                }
                Op::Tick => {
                    rw.advance_tick();
                    assert_eq!(bk_ecs_advance_tick(w, null_mut()), BK_OK);
                }
            }
        }
    }
    let alive: Vec<u64> = rw.entities().iter().map(|e| e.to_bits()).collect();
    assert_eq!(list_of(|p, c, n| unsafe { bk_ecs_entities(w, p, c, n) }), alive);
    for &e in &alive {
        for &id in &ids {
            let mut v = value(0);
            let r = rw.get_field(ecs::Entity::from_bits(e), ComponentId(id), 0);
            let cr = unsafe { bk_ecs_get_field(w, e, id, 0, &mut v) };
            match r {
                Ok(Value::I32(x)) => assert_eq!((cr, v.i), (BK_OK, x)),
                _ => assert_eq!(cr, BK_ERR_INVALID),
            }
        }
    }
    for mask in 0..27u32 {
        let (mut with, mut without, mut changed) = (Vec::new(), Vec::new(), Vec::new());
        for (k, &id) in ids.iter().enumerate() {
            match mask / 3u32.pow(k as u32) % 3 {
                1 => with.push(id),
                2 => without.push(id),
                _ => {}
            }
        }
        if mask % 2 == 1 {
            changed.push(BkEcsSince { component: ids[0], tick: 2 });
        }
        let q = BkEcsQuery {
            with: with.as_ptr(),
            with_count: with.len(),
            without: without.as_ptr(),
            without_count: without.len(),
            changed: changed.as_ptr(),
            changed_count: changed.len(),
            added: null(),
            added_count: 0,
        };
        let rq = Query {
            with: with.iter().map(|&c| ComponentId(c)).collect(),
            without: without.iter().map(|&c| ComponentId(c)).collect(),
            changed: changed.iter().map(|c| (ComponentId(c.component), c.tick)).collect(),
            added: Vec::new(),
        };
        let want: Vec<u64> = rw.query_entities(&rq).iter().map(|e| e.to_bits()).collect();
        assert_eq!(list_of(|p, c, n| unsafe { bk_ecs_query(w, &q, p, c, n) }), want);
    }
    assert_eq!(unsafe { bk_ecs_world_free(w) }, BK_OK);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]
    #[test]
    fn c_changes_match_rust(ops in proptest::collection::vec(op(), 0..60)) {
        run_ops(&ops);
    }
}

// ------------------------------------------------------------------ systems

struct Probe {
    world: *mut BkEcsWorld,
    sched: *mut BkEcsSchedule,
    kind: u32,
    runs: usize,
    seen: Vec<u64>,
    dts: Vec<f32>,
    ticks: Vec<(u64, u64)>,
    errors: Vec<i32>,
    stale_ctx: usize,
    spawned: Vec<u64>,
}

static RELEASED: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn release(_user: *mut c_void) {
    RELEASED.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn probe_run(user: *mut c_void, w: *mut BkEcsWorld, ctx: *mut BkEcsSystemCtx) {
    let p = &mut *(user as *mut Probe);
    assert_eq!(w, p.world);
    p.runs += 1;
    let mut dt = 0.0;
    assert_eq!(bk_ecs_ctx_dt(ctx, &mut dt), BK_OK);
    p.dts.push(dt);
    let (mut a, mut b) = (0, 0);
    assert_eq!(bk_ecs_ctx_ticks(ctx, &mut a, &mut b), BK_OK);
    p.ticks.push((a, b));
    // the world is usable from the system
    let e = spawn(w);
    let mut seq = 0;
    let v = [BkEcsValue { entity: e, ..value(BK_ECS_FIELD_ENTITY) }];
    assert_eq!(bk_ecs_send_event(w, p.kind, v.as_ptr(), 1, &mut seq), BK_OK);
    // events read through the context, once each
    let mut buf = [0u64; 1];
    let mut n = 0;
    assert_eq!(bk_ecs_ctx_read_events(ctx, p.kind, buf.as_mut_ptr(), 0, &mut n), BK_OK);
    let total = n;
    let mut all = vec![0u64; total];
    assert_eq!(bk_ecs_ctx_read_events(ctx, p.kind, all.as_mut_ptr(), total, &mut n), BK_OK);
    assert_eq!(n, total);
    p.seen.extend(all);
    assert_eq!(bk_ecs_ctx_read_events(ctx, p.kind, buf.as_mut_ptr(), 1, &mut n), BK_OK);
    assert_eq!(n, 0);
    // commands
    let mut cmds = null_mut();
    assert_eq!(bk_ecs_ctx_commands(ctx, &mut cmds), BK_OK);
    let mut c = 0;
    assert_eq!(bk_ecs_cmd_spawn(cmds, &mut c), BK_OK);
    assert_eq!(bk_ecs_cmd_add_id(cmds, c, BK_ECS_C_TRANSFORM2D), BK_OK);
    p.spawned.push(c);
    // what is refused
    p.errors.push(bk_ecs_schedule_run(p.sched, w, 0.1));
    let mut other = null_mut();
    assert_eq!(bk_ecs_schedule_new(&mut other), BK_OK);
    p.errors.push(bk_ecs_schedule_run(other, w, 0.1));
    assert_eq!(bk_ecs_schedule_free(other), BK_OK);
    p.errors.push(bk_ecs_world_free(w));
    let mut len = 0;
    p.errors.push(bk_ecs_schedule_len(p.sched, &mut len));
    p.errors.push(bk_ecs_commands_free(cmds));
    p.stale_ctx = ctx as usize;
}

#[test]
fn c_systems_use_the_world_commands_and_events() {
    let w = world();
    let mut sched = null_mut();
    assert_eq!(unsafe { bk_ecs_schedule_new(&mut sched) }, BK_OK);
    let d = [def("who", BK_ECS_FIELD_ENTITY, "")];
    let (n, l) = s("Ping");
    let mut kind = 0;
    assert_eq!(unsafe { bk_ecs_register_event(w, n, l, d.as_ptr(), 1, &mut kind) }, BK_OK);
    let mut probe = Probe {
        world: w,
        sched,
        kind,
        runs: 0,
        seen: Vec::new(),
        dts: Vec::new(),
        ticks: Vec::new(),
        errors: Vec::new(),
        stale_ctx: 0,
        spawned: Vec::new(),
    };
    let sys =
        BkEcsSystem { user: &mut probe as *mut Probe as *mut c_void, run: Some(probe_run), release: Some(release) };
    let before = RELEASED.load(Ordering::SeqCst);
    unsafe {
        let (n, l) = s("probe");
        assert_eq!(bk_ecs_schedule_add(sched, n, l, &sys), BK_OK);
        assert_eq!(bk_ecs_schedule_add(sched, n, l, &sys), BK_ERR_INVALID);
        assert_eq!(message(), "system name \"probe\" is already used");
        assert_eq!(bk_ecs_schedule_run(sched, w, 0.25), BK_OK);
        assert_eq!(bk_ecs_schedule_run(sched, w, 0.5), BK_OK);
        let mut t = 0;
        assert_eq!(bk_ecs_schedule_last_run(sched, n, l, &mut t), 1);
        assert_eq!(t, 3);
        assert_eq!(text_of(|b, c, l| bk_ecs_schedule_name(sched, 0, b, c, l)), "probe");
    }
    assert_eq!(probe.runs, 2);
    assert_eq!(probe.dts, [0.25, 0.5]);
    assert_eq!(probe.ticks, [(0, 2), (2, 3)], "the tick advances before each system");
    assert_eq!(probe.seen.len(), 2, "each run reads the event it sent, once");
    let invalid = [BK_ERR_INVALID; 5];
    assert_eq!(probe.errors[..5], invalid[..]);
    assert_eq!(probe.errors[5..], invalid[..]);
    unsafe {
        for &c in &probe.spawned {
            assert_eq!(bk_ecs_has_id(w, c, BK_ECS_C_TRANSFORM2D), 1, "commands were applied");
        }
        let mut dt = 0.0;
        assert_eq!(bk_ecs_ctx_dt(probe.stale_ctx as *mut BkEcsSystemCtx, &mut dt), BK_ERR_HANDLE);
        let (n, l) = s("probe");
        assert_eq!(bk_ecs_schedule_remove(sched, n, l), 1);
        assert_eq!(bk_ecs_schedule_remove(sched, n, l), 0);
        assert!(RELEASED.load(Ordering::SeqCst) >= before + 2, "the refused duplicate and the removed one");
        let nameless = BkEcsSystem { user: null_mut(), run: None, release: None };
        assert_eq!(bk_ecs_schedule_add(sched, n, l, &nameless), BK_ERR_NULL);
        assert_eq!(bk_ecs_schedule_free(sched), BK_OK);
        assert_eq!(bk_ecs_world_free(w), BK_OK);
    }
}

unsafe extern "C" fn tag_run(user: *mut c_void, w: *mut BkEcsWorld) {
    let e = *(user as *const u64);
    assert_eq!(bk_ecs_add_id(w, e, BK_ECS_C_NAME), 1);
    let (t, l) = s("tagged");
    let v = BkEcsValue { text: t, text_len: l, ..value(BK_ECS_FIELD_TEXT) };
    assert_eq!(bk_ecs_set_field(w, e, BK_ECS_C_NAME, 0, &v), BK_OK);
}

#[test]
fn commands_record_and_apply_in_order() {
    let w = world();
    let id = stats(w);
    unsafe {
        let mut c = null_mut();
        assert_eq!(bk_ecs_commands_new(w, &mut c), BK_OK);
        let mut e = 0;
        assert_eq!(bk_ecs_cmd_spawn(c, &mut e), BK_OK);
        assert_eq!(bk_ecs_alive(w, e), 1, "spawned at once");
        assert_eq!(bk_ecs_cmd_add_id(c, e, id), BK_OK);
        assert_eq!(bk_ecs_cmd_set_field(c, e, id, 0, &i32v(42)), BK_OK);
        let mut ee = Box::new(e);
        let f =
            BkEcsCommandFn { user: &mut *ee as *mut u64 as *mut c_void, run: Some(tag_run), release: Some(release) };
        let before = RELEASED.load(Ordering::SeqCst);
        assert_eq!(bk_ecs_cmd_push(c, &f), BK_OK);
        let child = spawn(w);
        assert_eq!(bk_ecs_cmd_set_parent(c, child, e, 0), BK_OK);
        let mut n = 0;
        assert_eq!(bk_ecs_commands_len(c, &mut n), BK_OK);
        assert_eq!(n, 4);
        assert_eq!(bk_ecs_has_id(w, e, id), 0);
        assert_eq!(bk_ecs_apply(w, c), BK_OK);
        assert!(RELEASED.load(Ordering::SeqCst) > before);
        let mut v = value(0);
        assert_eq!(bk_ecs_get_field(w, e, id, 0, &mut v), BK_OK);
        assert_eq!(v.i, 42);
        assert_eq!(text_of(|b, cap, l| bk_ecs_get_text(w, e, BK_ECS_C_NAME, 0, b, cap, l)), "tagged");
        assert_eq!(list_of(|p, cap, n| bk_ecs_children(w, e, p, cap, n)), [child]);
        assert_eq!(bk_ecs_commands_len(c, &mut n), BK_OK);
        assert_eq!(n, 0);
        // commands of another world
        let w2 = world();
        assert_eq!(bk_ecs_cmd_destroy(c, e), BK_OK);
        assert_eq!(bk_ecs_apply(w2, c), BK_ERR_INVALID);
        assert_eq!(message(), "the commands belong to another world");
        assert_eq!(bk_ecs_commands_free(c), BK_OK);
        assert_eq!(bk_ecs_world_free(w2), BK_OK);
        assert_eq!(bk_ecs_world_free(w), BK_OK);
    }
}

#[test]
fn events_hierarchy_transforms_and_text() {
    let w = world();
    unsafe {
        // events
        let d = [def("n", BK_ECS_FIELD_I32, ""), def("label", BK_ECS_FIELD_TEXT, "")];
        let (n, l) = s("Hit");
        let mut kind = 0;
        assert_eq!(bk_ecs_register_event(w, n, l, d.as_ptr(), 2, &mut kind), BK_OK);
        assert_eq!(kind, 7);
        let mut cursor = BkEcsEventCursor::default();
        let mut seqs = Vec::new();
        for i in 0..3 {
            let (t, tl) = s("ow");
            let v = [i32v(i), BkEcsValue { text: t, text_len: tl, ..value(BK_ECS_FIELD_TEXT) }];
            let mut seq = 0;
            assert_eq!(bk_ecs_send_event(w, kind, v.as_ptr(), 2, &mut seq), BK_OK);
            seqs.push(seq);
        }
        let mut arr = [0u64; 2];
        let mut count = 0;
        assert_eq!(bk_ecs_read_events(w, kind, &mut cursor, arr.as_mut_ptr(), 2, &mut count), BK_OK);
        assert_eq!((count, cursor.next), (3, 0), "nothing is marked read when the list is cut");
        let mut arr = [0u64; 3];
        assert_eq!(bk_ecs_read_events(w, kind, &mut cursor, arr.as_mut_ptr(), 3, &mut count), BK_OK);
        assert_eq!(arr.to_vec(), seqs);
        assert_eq!(bk_ecs_read_events(w, kind, &mut cursor, arr.as_mut_ptr(), 3, &mut count), BK_OK);
        assert_eq!(count, 0);
        let mut v = value(0);
        assert_eq!(bk_ecs_event_value(w, kind, seqs[2], 0, &mut v), BK_OK);
        assert_eq!(v.i, 2);
        assert_eq!(text_of(|b, c, l| bk_ecs_event_text(w, kind, seqs[1], 1, b, c, l)), "ow");
        let mut spawned_cursor = BkEcsEventCursor::default();
        let a = spawn(w);
        assert_eq!(
            bk_ecs_read_events(w, BK_ECS_EV_SPAWNED, &mut spawned_cursor, arr.as_mut_ptr(), 3, &mut count),
            BK_OK
        );
        assert_eq!(count, 1);
        assert_eq!(bk_ecs_event_value(w, BK_ECS_EV_SPAWNED, arr[0], 0, &mut v), BK_OK);
        assert_eq!(v.entity, a);
        assert_eq!(bk_ecs_update_events(w), BK_OK);
        assert_eq!(bk_ecs_update_events(w), BK_OK);
        assert_eq!(bk_ecs_event_value(w, kind, seqs[0], 0, &mut v), BK_ERR_INVALID, "dropped after two steps");
        // hierarchy and transforms, against Rust
        let b = spawn(w);
        let c = spawn(w);
        let ta = BkEcsTransform { pos: BkVec2 { x: 10.0, y: 5.0 }, angle: 30.0, scale: BkVec2 { x: 2.0, y: 1.0 } };
        let tb = BkEcsTransform { pos: BkVec2 { x: 3.0, y: -4.0 }, angle: 15.0, scale: BkVec2 { x: 1.0, y: 1.0 } };
        assert_eq!(bk_ecs_set_transform(w, a, &ta), BK_OK);
        assert_eq!(bk_ecs_set_transform(w, b, &tb), BK_OK);
        assert_eq!(bk_ecs_set_parent(w, b, a, usize::MAX), BK_OK);
        assert_eq!(bk_ecs_set_parent(w, c, b, 0), BK_OK);
        assert_eq!(bk_ecs_set_parent(w, a, c, 0), BK_ERR_INVALID);
        assert_eq!(message(), "an entity cannot become a child of itself or of its descendants");
        assert_eq!(list_of(|p, cap, n| bk_ecs_descendants(w, a, p, cap, n)), [b, c]);
        assert_eq!(list_of(|p, cap, n| bk_ecs_roots(w, p, cap, n)), [a]);
        let mut parent = 0;
        assert_eq!(bk_ecs_parent(w, c, &mut parent), 1);
        assert_eq!(parent, b);
        assert_eq!(bk_ecs_parent(w, a, &mut parent), 0);
        assert_eq!(bk_ecs_propagate_transforms(w), BK_OK);
        let mut g = BkEcsTransform::default();
        assert_eq!(bk_ecs_get_global_transform(w, b, &mut g), 1);
        let rt = |t: &BkEcsTransform| Transform2D {
            pos: Vec2::new(t.pos.x, t.pos.y),
            angle: t.angle,
            scale: Vec2::new(t.scale.x, t.scale.y),
        };
        let want = GlobalTransform2D::from(rt(&ta)).compose(&rt(&tb));
        assert_eq!((g.pos.x, g.pos.y, g.angle, g.scale.x), (want.pos.x, want.pos.y, want.angle, want.scale.x));
        let mut composed = BkEcsTransform::default();
        assert_eq!(bk_ecs_transform_compose(&ta, &tb, &mut composed), BK_OK);
        assert_eq!((composed.pos.x, composed.pos.y), (g.pos.x, g.pos.y));
        let mut local = BkEcsTransform::default();
        assert_eq!(bk_ecs_transform_local_of(&ta, &g, &mut local), BK_OK);
        let back = GlobalTransform2D::from(rt(&ta)).local_of(&want);
        assert_eq!((local.pos.x, local.pos.y), (back.pos.x, back.pos.y));
        let mut p = BkVec2 { x: 0.0, y: 0.0 };
        assert_eq!(bk_ecs_transform_apply(&g, BkVec2 { x: 1.0, y: 0.0 }, &mut p), BK_OK);
        let q = want.apply(Vec2::new(1.0, 0.0));
        assert_eq!((p.x, p.y), (q.x, q.y));
        let nan = BkEcsTransform { angle: f32::NAN, ..ta };
        assert_eq!(bk_ecs_set_transform(w, a, &nan), BK_ERR_INVALID);
        assert_eq!(bk_ecs_set_parent_keep_global(w, b, 0, 0), BK_OK);
        assert_eq!(bk_ecs_get_transform(w, b, &mut local), 1);
        assert!((local.pos.x - g.pos.x).abs() < 1e-4 && (local.pos.y - g.pos.y).abs() < 1e-4);
        assert_eq!(bk_ecs_sibling_index(w, b, &mut count), BK_OK);
        assert_eq!(count, 0);
        // world text
        let text = text_of(|buf, cap, l| bk_ecs_world_to_text(w, buf, cap, l));
        assert!(text.starts_with("brightkiln-world 1\n"), "{text}");
        let w2 = world();
        let (t, tl) = s(&text);
        let mut line = 7;
        let mut roots = [0u64; 8];
        let mut nroots = 0;
        assert_eq!(bk_ecs_world_load_text(w2, t, tl, roots.as_mut_ptr(), 8, &mut nroots, &mut line), BK_OK);
        assert_eq!((line, nroots), (0, 2));
        assert_eq!(text_of(|buf, cap, l| bk_ecs_world_to_text(w2, buf, cap, l)), text);
        let (t, tl) = s("brightkiln-world 1\nentity #1\n  Nope x=1\n");
        assert_eq!(bk_ecs_world_load_text(w2, t, tl, null_mut(), 0, &mut nroots, &mut line), BK_ERR_INVALID);
        assert_eq!(line, 3);
        let (p, pl) = s("/nonexistent-dir/x.world");
        assert_eq!(bk_ecs_world_load(w2, p, pl, null_mut(), 0, &mut nroots, &mut line), BK_ERR_IO);
        assert_eq!(line, 0);
        assert_eq!(bk_ecs_world_save(w2, p, pl), BK_ERR_IO);
        assert_eq!(bk_ecs_world_free(w2), BK_OK);
        assert_eq!(bk_ecs_clear(w), BK_OK);
        let mut len = 0;
        assert_eq!(bk_ecs_len(w, &mut len), BK_OK);
        assert_eq!(len, 0);
        assert_eq!(bk_ecs_world_free(w), BK_OK);
    }
}

#[test]
fn built_in_ids_match_rust() {
    let w = World::new();
    assert_eq!(w.component_id::<ecs::Name>().unwrap().0, BK_ECS_C_NAME);
    assert_eq!(w.component_id::<Transform2D>().unwrap().0, BK_ECS_C_TRANSFORM2D);
    assert_eq!(w.component_id::<GlobalTransform2D>().unwrap().0, BK_ECS_C_GLOBAL_TRANSFORM2D);
    assert_eq!(w.component_id::<ecs::Velocity>().unwrap().0, BK_ECS_C_VELOCITY);
    assert_eq!(w.component_id::<ecs::Sprite>().unwrap().0, BK_ECS_C_SPRITE);
    assert_eq!(w.component_id::<ecs::SpriteAnim>().unwrap().0, BK_ECS_C_SPRITE_ANIM);
    assert_eq!(w.component_id::<ecs::Body>().unwrap().0, BK_ECS_C_BODY);
    assert_eq!(w.component_id::<ecs::Collider>().unwrap().0, BK_ECS_C_COLLIDER);
    assert_eq!(w.component_id::<ecs::Emitter>().unwrap().0, BK_ECS_C_EMITTER);
    assert_eq!(w.component_id::<ecs::CameraFollow>().unwrap().0, BK_ECS_C_CAMERA_FOLLOW);
    assert_eq!(w.event_kind::<ecs::Spawned>().unwrap().0, BK_ECS_EV_SPAWNED);
    assert_eq!(w.event_kind::<ecs::Destroyed>().unwrap().0, BK_ECS_EV_DESTROYED);
    assert_eq!(w.event_kind::<ecs::ComponentAdded>().unwrap().0, BK_ECS_EV_COMPONENT_ADDED);
    assert_eq!(w.event_kind::<ecs::ComponentRemoved>().unwrap().0, BK_ECS_EV_COMPONENT_REMOVED);
    assert_eq!(w.event_kind::<ecs::Contact>().unwrap().0, BK_ECS_EV_CONTACT);
    assert_eq!(w.event_kind::<ecs::AnimFinished>().unwrap().0, BK_ECS_EV_ANIM_FINISHED);
}
