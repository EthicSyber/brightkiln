use super::*;
use crate::ffi_collide::{bk_collide_circle, bk_collide_rect, BK_COLLIDE_ALL_LAYERS, BK_COLLIDE_DEFAULT_LAYER};
use crate::BK_ERR_INVALID;
use std::ptr::{null, null_mut};

fn rect(x: f32, y: f32, w: f32, h: f32) -> BkCollideShape {
    let mut s = BkCollideShape::default();
    assert_eq!(unsafe { bk_collide_rect(x, y, w, h, &mut s) }, BK_OK);
    s
}

fn circle(x: f32, y: f32, r: f32) -> BkCollideShape {
    let mut s = BkCollideShape::default();
    assert_eq!(unsafe { bk_collide_circle(BkVec2 { x, y }, r, &mut s) }, BK_OK);
    s
}

fn def(kind: u32, s: BkCollideShape) -> BkBodyDef {
    let mut d = BkBodyDef::default();
    assert_eq!(unsafe { bk_body_def_defaults(&mut d, kind, &s) }, BK_OK);
    d
}

fn world() -> *mut BkPhysicsWorld {
    let mut w = null_mut();
    assert_eq!(unsafe { bk_physics_world_new(64.0, &mut w) }, BK_OK);
    w
}

fn add(w: *mut BkPhysicsWorld, d: &BkBodyDef) -> u32 {
    let mut id = 0;
    assert_eq!(unsafe { bk_physics_world_add(w, d, &mut id) }, BK_OK);
    id
}

fn pos(w: *mut BkPhysicsWorld, id: u32) -> BkVec2 {
    let mut p = BkVec2::default();
    assert_eq!(unsafe { bk_physics_world_position(w, id, &mut p) }, 1);
    p
}

#[test]
fn defaults_match_rust() {
    let d = def(BK_BODY_DYNAMIC, circle(0.0, 0.0, 5.0));
    assert_eq!((d.mass, d.density, d.restitution, d.friction, d.gravity_scale), (0.0, 1.0, 0.0, 0.5, 1.0));
    assert_eq!((d.layer, d.mask, d.sensor, d.user_data), (BK_COLLIDE_DEFAULT_LAYER, BK_COLLIDE_ALL_LAYERS, 0, 0));
    let mut bad = BkBodyDef::default();
    assert_eq!(unsafe { bk_body_def_defaults(&mut bad, 7, &circle(0.0, 0.0, 5.0)) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_body_def_defaults(null_mut(), 0, &circle(0.0, 0.0, 5.0)) }, BK_ERR_NULL);
}

#[test]
fn a_ball_falls_onto_the_floor_and_rests() {
    let w = world();
    let floor = add(w, &def(BK_BODY_STATIC, rect(0.0, 100.0, 200.0, 20.0)));
    let ball = add(w, &def(BK_BODY_DYNAMIC, circle(100.0, 0.0, 10.0)));
    assert!(floor < ball);
    let mut n = 0;
    for _ in 0..120 {
        assert_eq!(unsafe { bk_physics_world_step(w, 1.0 / 60.0, &mut n) }, BK_OK);
    }
    assert!((pos(w, ball).y - 90.0).abs() < 1.0, "{:?}", pos(w, ball));
    let mut count = 0;
    assert_eq!(unsafe { bk_physics_world_contacts(w, null_mut(), 0, &mut count) }, BK_OK);
    assert_eq!(count, 1);
    let mut k = [BkBodyContact::default(); 1];
    assert_eq!(unsafe { bk_physics_world_contacts(w, k.as_mut_ptr(), 1, &mut count) }, BK_OK);
    assert_eq!((k[0].a, k[0].b, k[0].sensor), (floor, ball, 0));
    assert!(k[0].normal_impulse > 0.0);
    unsafe { bk_physics_world_free(w) };
}

#[test]
fn events_begin_once() {
    let w = world();
    add(w, &def(BK_BODY_STATIC, rect(0.0, 100.0, 200.0, 20.0)));
    let mut d = def(BK_BODY_DYNAMIC, circle(100.0, 95.0, 10.0));
    d.sensor = 1;
    d.gravity_scale = 0.0;
    let s = add(w, &d);
    unsafe { bk_physics_world_step_once(w) };
    let mut ev = [BkContactEvent::default(); 2];
    let mut count = 0;
    assert_eq!(unsafe { bk_physics_world_events(w, ev.as_mut_ptr(), 2, &mut count) }, BK_OK);
    assert_eq!((count, ev[0].b, ev[0].begin), (1, s, 1));
    unsafe { bk_physics_world_step_once(w) };
    assert_eq!(unsafe { bk_physics_world_events(w, ev.as_mut_ptr(), 2, &mut count) }, BK_OK);
    assert_eq!(count, 0);
    let mut sensor = 0;
    assert_eq!(unsafe { bk_physics_world_sensor(w, s, &mut sensor) }, 1);
    assert_eq!(sensor, 1);
    unsafe { bk_physics_world_free(w) };
}

#[test]
fn accessors_answer_zero_for_unknown_ids_and_wrong_kinds() {
    let w = world();
    let wall = add(w, &def(BK_BODY_STATIC, rect(0.0, 0.0, 10.0, 10.0)));
    let k = add(w, &def(BK_BODY_KINEMATIC, rect(20.0, 0.0, 10.0, 10.0)));
    let v = BkVec2 { x: 1.0, y: 0.0 };
    unsafe {
        assert_eq!(bk_physics_world_set_velocity(w, wall, v), 0);
        assert_eq!(bk_physics_world_set_velocity(w, k, v), 1);
        assert_eq!(bk_physics_world_apply_impulse(w, k, v), 0);
        assert_eq!(bk_physics_world_set_mass(w, k, 2.0), 0);
        assert_eq!(bk_physics_world_set_mass(w, k, 0.0), BK_ERR_INVALID);
        assert_eq!(bk_physics_world_position(w, 99, null_mut()), 0);
        assert_eq!(bk_physics_world_set_position(w, 99, v), 0);
        assert_eq!(bk_physics_world_set_position(w, k, BkVec2 { x: f32::NAN, y: 0.0 }), BK_ERR_INVALID);
        assert_eq!(bk_physics_world_set_material(w, k, -1.0, 0.0), BK_ERR_INVALID);
        let mut kind = 9;
        assert_eq!(bk_physics_world_kind(w, k, &mut kind), 1);
        assert_eq!(kind, BK_BODY_KINEMATIC);
        assert_eq!(bk_physics_world_contains(w, wall), 1);
        assert_eq!(bk_physics_world_remove(w, wall, null_mut()), 1);
        assert_eq!(bk_physics_world_remove(w, wall, null_mut()), 0);
        let (mut ids, mut n) = ([0u32; 4], 0);
        assert_eq!(bk_physics_world_ids(w, ids.as_mut_ptr(), 4, &mut n), BK_OK);
        assert_eq!(&ids[..n], &[k]);
        bk_physics_world_free(w);
    }
}

#[test]
fn bad_definitions_are_invalid() {
    let w = world();
    let mut d = def(BK_BODY_DYNAMIC, rect(0.0, 0.0, 10.0, 10.0));
    d.velocity.x = f32::INFINITY;
    let mut id = 0;
    assert_eq!(unsafe { bk_physics_world_add(w, &d, &mut id) }, BK_ERR_INVALID);
    d.velocity.x = 0.0;
    d.friction = -1.0;
    assert_eq!(unsafe { bk_physics_world_add(w, &d, &mut id) }, BK_ERR_INVALID);
    d.friction = 0.5;
    d.kind = 5;
    assert_eq!(unsafe { bk_physics_world_add(w, &d, &mut id) }, BK_ERR_INVALID);
    assert_eq!(unsafe { bk_physics_world_add(w, null(), &mut id) }, BK_ERR_NULL);
    let mut len = 9;
    assert_eq!(unsafe { bk_physics_world_len(w, &mut len) }, BK_OK);
    assert_eq!(len, 0);
    unsafe { bk_physics_world_free(w) };
}

#[test]
fn settings_change_all_or_nothing() {
    let w = world();
    let mut s = BkPhysicsSettings::default();
    unsafe {
        assert_eq!(bk_physics_world_settings(w, &mut s), BK_OK);
        assert_eq!((s.gravity, s.max_substeps, s.iterations), (BkVec2 { x: 0.0, y: 980.0 }, 8, 8));
        let mut bad = s;
        bad.gravity.x = 5.0;
        bad.fixed_step = 0.0;
        assert_eq!(bk_physics_world_set_settings(w, &bad), BK_ERR_INVALID);
        let mut now = BkPhysicsSettings::default();
        bk_physics_world_settings(w, &mut now);
        assert_eq!(now, s);
        s.fixed_step = 0.01;
        s.max_substeps = 0;
        assert_eq!(bk_physics_world_set_settings(w, &s), BK_OK);
        bk_physics_world_settings(w, &mut now);
        assert_eq!((now.fixed_step, now.max_substeps), (0.01, 1));
        assert_eq!(bk_physics_world_set_gravity(w, BkVec2 { x: 0.0, y: f32::NAN }), BK_ERR_INVALID);
        bk_physics_world_free(w);
    }
}

#[test]
fn slide_and_queries_skip_the_body_itself() {
    let w = world();
    let floor = add(w, &def(BK_BODY_STATIC, rect(0.0, 100.0, 200.0, 20.0)));
    let me = add(w, &def(BK_BODY_KINEMATIC, rect(50.0, 50.0, 20.0, 20.0)));
    let (mut r, mut hits, mut n) = (BkSlideResult::default(), [BkSlideHit::default(); 4], 0usize);
    let down = BkVec2 { x: 0.0, y: 100.0 };
    unsafe {
        let got = bk_physics_world_move_and_slide(w, me, down, null(), u32::MAX, &mut r, hits.as_mut_ptr(), 4, &mut n);
        assert_eq!(got, 1);
        assert_eq!((r.on_floor, n, hits[0].id), (1, 1, floor));
        assert!((r.delta.y - 30.0).abs() < 0.1);
        let none = bk_physics_world_move_and_slide(w, 77, down, null(), u32::MAX, &mut r, hits.as_mut_ptr(), 4, &mut n);
        assert_eq!(none, 0);
        let (mut id, mut hit) = (0, BkCollideRayHit::default());
        let from = BkVec2 { x: 60.0, y: 0.0 };
        let to = BkVec2 { x: 60.0, y: 200.0 };
        assert_eq!(bk_physics_world_raycast(w, from, to, me, u32::MAX, &mut id, &mut hit), 1);
        assert_eq!(id, floor);
        let mut ids = [0u32; 4];
        assert_eq!(
            bk_physics_world_query_point(w, BkVec2 { x: 60.0, y: 60.0 }, 0, u32::MAX, ids.as_mut_ptr(), 4, &mut n),
            0
        );
        assert_eq!(&ids[..n], &[me]);
        bk_physics_world_free(w);
    }
}

#[test]
fn handles_are_checked() {
    let w = world();
    unsafe {
        assert_eq!(bk_physics_world_free(w), BK_OK);
        assert_eq!(bk_physics_world_free(w), BK_ERR_HANDLE);
        assert_eq!(bk_physics_world_step_once(w), BK_ERR_HANDLE);
        assert_eq!(bk_physics_world_step_once(null_mut()), BK_ERR_NULL);
        assert_eq!(bk_physics_world_free(null_mut()), BK_OK);
        let mut g = null_mut();
        assert_eq!(crate::ffi_collide::bk_collide_grid_new(8.0, &mut g), BK_OK);
        assert_eq!(bk_physics_world_step_once(g as *mut BkPhysicsWorld), BK_ERR_HANDLE);
        crate::ffi_collide::bk_collide_grid_free(g);
        let mut bad = null_mut();
        assert_eq!(bk_physics_world_new(0.0, &mut bad), BK_ERR_INVALID);
    }
}
