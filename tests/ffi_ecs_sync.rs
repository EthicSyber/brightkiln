//! The ECS built-ins, sync systems, sprite drawing and editor views through C: typed component calls agree with
//! field access, every sync works as a schedule system and through its plain calls (giving the same results),
//! drawing matches blitting by hand, and the inspector and outliner sources answer from the world (or, while it is
//! busy on another thread, from what they last read).

use brightkiln::ecs::Entity;
use brightkiln::ui::{PropValue, Property, ViewRow};
use brightkiln::*;
use std::os::raw::{c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
#[path = "support/old_api.rs"]
mod old_api;
#[allow(unused_imports)]
use old_api::{bk_animation_frame, bk_animation_new, bk_surface_new, surface_copy, surface_handle};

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

fn v2(x: f32, y: f32) -> BkVec2 {
    BkVec2 { x, y }
}

fn at(w: *mut BkEcsWorld, e: u64, x: f32, y: f32) {
    let t = BkEcsTransform { pos: v2(x, y), angle: 0.0, scale: v2(1.0, 1.0) };
    assert_eq!(unsafe { bk_ecs_set_transform(w, e, &t) }, BK_OK);
}

fn pos(w: *mut BkEcsWorld, e: u64) -> (f32, f32) {
    let mut t = BkEcsTransform::default();
    assert_eq!(unsafe { bk_ecs_get_transform(w, e, &mut t) }, 1);
    (t.pos.x, t.pos.y)
}

fn field(w: *mut BkEcsWorld, e: u64, comp: u32, f: u32) -> BkEcsValue {
    let mut v =
        BkEcsValue { kind: 0, i: 0, u: 0, f: 0.0, v: v2(0.0, 0.0), color: 0, entity: 0, text: null(), text_len: 0 };
    assert_eq!(unsafe { bk_ecs_get_field(w, e, comp, f, &mut v) }, BK_OK, "{}", message());
    v
}

fn set_text(w: *mut BkEcsWorld, e: u64, comp: u32, f: u32, t: &str) {
    let mut v = field(w, e, comp, f);
    v.text = t.as_ptr() as *const c_char;
    v.text_len = t.len();
    assert_eq!(unsafe { bk_ecs_set_field(w, e, comp, f, &v) }, BK_OK, "{}", message());
}

fn schedule_with(name: &str, sys: BkEcsSystem) -> *mut BkEcsSchedule {
    let mut sc = null_mut();
    assert_eq!(unsafe { bk_ecs_schedule_new(&mut sc) }, BK_OK);
    let (n, l) = s(name);
    assert_eq!(unsafe { bk_ecs_schedule_add(sc, n, l, &sys) }, BK_OK, "{}", message());
    sc
}

fn empty_system() -> BkEcsSystem {
    BkEcsSystem { user: null_mut(), run: None, release: None }
}

#[test]
fn typed_built_ins_agree_with_field_access() {
    let w = world();
    let e = spawn(w);
    unsafe {
        let v = BkEcsVelocity { linear: v2(3.0, -4.0), angular: 90.0 };
        let mut back = BkEcsVelocity::default();
        assert_eq!(bk_ecs_get_velocity(w, e, &mut back), 0);
        assert_eq!(bk_ecs_set_velocity(w, e, &v), BK_OK);
        assert_eq!(bk_ecs_get_velocity(w, e, &mut back), 1);
        assert_eq!(back, v);
        assert_eq!(field(w, e, BK_ECS_C_VELOCITY, 0).v, v.linear);
        assert_eq!(field(w, e, BK_ECS_C_VELOCITY, 1).f, 90.0);

        let mut sp = BkEcsSprite::default();
        assert_eq!(bk_ecs_sprite_init(&mut sp, 7), BK_OK);
        assert_eq!((sp.image, sp.tint, sp.visible), (7, 0xFFFF_FFFF, 1));
        sp.frame = 3;
        sp.pivot = v2(8.0, 16.0);
        sp.tint = 0x11223344;
        sp.flip_y = 1;
        sp.z = -2;
        assert_eq!(bk_ecs_set_sprite(w, e, &sp), BK_OK);
        let mut sb = BkEcsSprite::default();
        assert_eq!(bk_ecs_get_sprite(w, e, &mut sb), 1);
        assert_eq!(sb, sp);
        let fs: Vec<BkEcsValue> = (0..8).map(|i| field(w, e, BK_ECS_C_SPRITE, i)).collect();
        assert_eq!((fs[0].u, fs[1].u, fs[2].v, fs[3].color), (7, 3, sp.pivot, 0x11223344));
        assert_eq!((fs[4].i, fs[5].i, fs[6].i, fs[7].i), (0, 1, -2, 1));

        let mut k = BkEcsCollider::default();
        assert_eq!(bk_ecs_collider_init(&mut k), BK_OK);
        assert_eq!((k.shape, k.size, k.kind), (BK_ECS_COLLIDER_RECT, v2(16.0, 16.0), BK_BODY_STATIC));
        assert_eq!(bk_ecs_collider_circle(&mut k, BK_BODY_DYNAMIC, 5.0), BK_OK);
        assert_eq!((k.shape, k.size.x, k.kind), (BK_ECS_COLLIDER_CIRCLE, 5.0, BK_BODY_DYNAMIC));
        assert_eq!(bk_ecs_collider_rect(&mut k, BK_BODY_KINEMATIC, 4.0, 6.0), BK_OK);
        k.sensor = 1;
        k.layer = 4;
        assert_eq!(bk_ecs_set_collider(w, e, &k), BK_OK);
        let mut kb = BkEcsCollider::default();
        assert_eq!(bk_ecs_get_collider(w, e, &mut kb), 1);
        assert_eq!(kb, k);
        assert_eq!(field(w, e, BK_ECS_C_COLLIDER, 0).u, BK_ECS_COLLIDER_RECT);
        assert_eq!(field(w, e, BK_ECS_C_COLLIDER, 3).u, BK_BODY_KINEMATIC);
        assert_eq!(field(w, e, BK_ECS_C_COLLIDER, 9).u, 4);
        assert_eq!(field(w, e, BK_ECS_C_COLLIDER, 11).i, 1);
        k.shape = 9;
        assert_eq!(bk_ecs_set_collider(w, e, &k), BK_ERR_INVALID);
        assert_eq!(message(), "9 is not a BK_ECS_COLLIDER_* value");
        k.shape = 0;
        k.kind = 7;
        assert_eq!(bk_ecs_set_collider(w, e, &k), BK_ERR_INVALID);
        assert_eq!(message(), "7 is not a BK_BODY_* value");
        let bad = BkEcsVelocity { linear: v2(f32::NAN, 0.0), angular: 0.0 };
        assert_eq!(bk_ecs_set_velocity(w, e, &bad), BK_ERR_INVALID);

        let mut f = BkEcsCameraFollow::default();
        assert_eq!(bk_ecs_camera_follow_init(&mut f), BK_OK);
        assert_eq!(f.active, 1);
        f.priority = 5;
        assert_eq!(bk_ecs_set_camera_follow(w, e, &f), BK_OK);
        let mut fb = BkEcsCameraFollow::default();
        assert_eq!(bk_ecs_get_camera_follow(w, e, &mut fb), 1);
        assert_eq!(fb, f);
        assert_eq!(field(w, e, BK_ECS_C_CAMERA_FOLLOW, 1).i, 5);

        let mut len = 0;
        assert_eq!(bk_ecs_get_name(w, e, null_mut(), 0, &mut len), 0);
        let (n, l) = s("hero");
        assert_eq!(bk_ecs_set_name(w, e, n, l), BK_OK);
        let mut buf = [0u8; 16];
        assert_eq!(bk_ecs_get_name(w, e, buf.as_mut_ptr(), buf.len(), &mut len), 1);
        assert_eq!(&buf[..len], b"hero");
        let mut id = 0;
        assert_eq!(bk_ecs_get_body(w, e, &mut id), 0);

        assert_eq!(bk_ecs_destroy(w, e), 1);
        assert_eq!(bk_ecs_get_velocity(w, e, &mut back), BK_ERR_INVALID);
        assert_eq!(bk_ecs_world_free(w), BK_OK);
    }
}

#[test]
fn velocity_integrates_by_call_and_by_system() {
    let a = world();
    let b = world();
    let (ea, eb) = (spawn(a), spawn(b));
    let v = BkEcsVelocity { linear: v2(60.0, -30.0), angular: 720.0 };
    unsafe {
        for (w, e) in [(a, ea), (b, eb)] {
            at(w, e, 10.0, 20.0);
            assert_eq!(bk_ecs_set_velocity(w, e, &v), BK_OK);
        }
        let mut sys = empty_system();
        assert_eq!(bk_ecs_velocity_system(&mut sys), BK_OK);
        let sc = schedule_with("velocity", sys);
        let mut prop = empty_system();
        assert_eq!(bk_ecs_propagate_system(&mut prop), BK_OK);
        let (n, l) = s("propagate");
        assert_eq!(bk_ecs_schedule_add(sc, n, l, &prop), BK_OK);
        for _ in 0..30 {
            assert_eq!(bk_ecs_integrate_velocity(a, 1.0 / 60.0), BK_OK);
            assert_eq!(bk_ecs_schedule_run(sc, b, 1.0 / 60.0), BK_OK);
        }
        assert_eq!(pos(a, ea), pos(b, eb));
        assert!((pos(a, ea).0 - 40.0).abs() < 1e-3);
        let mut g = BkEcsTransform::default();
        assert_eq!(bk_ecs_get_global_transform(b, eb, &mut g), 1);
        assert_eq!((g.pos.x, g.pos.y), pos(b, eb));
        assert_eq!(bk_ecs_integrate_velocity(a, -1.0), BK_ERR_INVALID);
        assert_eq!(message(), "dt must be finite and not negative");
        bk_ecs_schedule_free(sc);
        bk_ecs_world_free(a);
        bk_ecs_world_free(b);
    }
}

fn physics() -> *mut BkPhysicsWorld {
    let mut p = null_mut();
    assert_eq!(unsafe { bk_physics_world_new(64.0, &mut p) }, BK_OK);
    assert_eq!(unsafe { bk_physics_world_set_gravity(p, v2(0.0, 400.0)) }, BK_OK);
    p
}

fn faller(w: *mut BkEcsWorld) -> u64 {
    let e = spawn(w);
    at(w, e, 50.0, 10.0);
    let mut k = BkEcsCollider::default();
    unsafe {
        assert_eq!(bk_ecs_collider_rect(&mut k, BK_BODY_DYNAMIC, 8.0, 8.0), BK_OK);
        assert_eq!(bk_ecs_set_collider(w, e, &k), BK_OK);
    }
    e
}

#[test]
fn physics_sync_by_system_and_by_calls_agree() {
    unsafe {
        let (pa, pb) = (physics(), physics());
        let (wa, wb) = (world(), world());
        let (ea, eb) = (faller(wa), faller(wb));
        let (mut sa, mut sb) = (null_mut(), null_mut());
        assert_eq!(bk_ecs_physics_sync_new(pa, &mut sa), BK_OK);
        assert_eq!(bk_ecs_physics_sync_new(pb, &mut sb), BK_OK);
        let mut sys = empty_system();
        assert_eq!(bk_ecs_physics_sync_system(sa, &mut sys), BK_OK);
        let sc = schedule_with("physics", sys);
        // The schedule keeps the sync: freeing the handle does not stop it.
        assert_eq!(bk_ecs_physics_sync_free(sa), BK_OK);
        assert_eq!(bk_ecs_physics_sync_push(sa, wa), BK_ERR_HANDLE);
        for i in 0..20 {
            assert_eq!(bk_ecs_schedule_run(sc, wa, 1.0 / 60.0), BK_OK);
            if i % 2 == 0 {
                assert_eq!(bk_ecs_physics_sync_update(sb, wb, 1.0 / 60.0), BK_OK);
            } else {
                assert_eq!(bk_ecs_physics_sync_push(sb, wb), BK_OK);
                let mut steps = 0;
                assert_eq!(bk_ecs_physics_sync_step(sb, 1.0 / 60.0, &mut steps), BK_OK);
                assert_eq!(bk_ecs_physics_sync_pull(sb, wb), BK_OK);
            }
        }
        assert_eq!(pos(wa, ea), pos(wb, eb));
        assert!(pos(wb, eb).1 > 10.0, "it fell: {:?}", pos(wb, eb));
        let mut body = 0;
        assert_eq!(bk_ecs_get_body(wb, eb, &mut body), 1);
        let mut e = 0;
        assert_eq!(bk_ecs_physics_sync_entity_of(sb, body, &mut e), 1);
        assert_eq!(e, eb);
        assert_eq!(bk_ecs_physics_sync_entity_of(sb, body + 100, &mut e), 0);
        let mut n = 0;
        let mut bodies = [BkEcsBody::default(); 4];
        assert_eq!(bk_ecs_physics_sync_bodies(sb, bodies.as_mut_ptr(), 4, &mut n), BK_OK);
        assert_eq!((n, bodies[0]), (1, BkEcsBody { body, entity: eb }));
        // Removing the collider removes the body at the next push.
        assert_eq!(bk_ecs_remove_id(wb, eb, BK_ECS_C_COLLIDER), 1);
        assert_eq!(bk_ecs_physics_sync_push(sb, wb), BK_OK);
        assert_eq!(bk_physics_world_contains(pb, body), 0);
        assert_eq!(bk_ecs_physics_sync_step(sb, f32::NAN, null_mut()), BK_ERR_INVALID);
        bk_ecs_schedule_free(sc);
        bk_ecs_physics_sync_free(sb);
        bk_ecs_world_free(wa);
        bk_ecs_world_free(wb);
        bk_physics_world_free(pa);
        bk_physics_world_free(pb);
    }
}

unsafe extern "C" fn push_from_system(user: *mut c_void, w: *mut BkEcsWorld, _ctx: *mut BkEcsSystemCtx) {
    // A plain sync call on the lent world from inside another system: no deadlock.
    let r = unsafe { bk_ecs_physics_sync_push(user as *mut BkEcsPhysicsSync, w) };
    assert_eq!(r, BK_OK);
}

#[test]
fn sync_calls_work_from_inside_a_system() {
    unsafe {
        let p = physics();
        let w = world();
        let e = faller(w);
        let mut sy = null_mut();
        assert_eq!(bk_ecs_physics_sync_new(p, &mut sy), BK_OK);
        let sys = BkEcsSystem { user: sy as *mut c_void, run: Some(push_from_system), release: None };
        let sc = schedule_with("push", sys);
        assert_eq!(bk_ecs_schedule_run(sc, w, 1.0 / 60.0), BK_OK);
        let mut body = 0;
        assert_eq!(bk_ecs_get_body(w, e, &mut body), 1);
        bk_ecs_schedule_free(sc);
        bk_ecs_physics_sync_free(sy);
        bk_ecs_world_free(w);
        bk_physics_world_free(p);
    }
}

#[test]
fn anim_sync_plays_clips() {
    unsafe {
        let frames = [4u32, 5, 6];
        let times = [0.1f64; 3];
        let clip = bk_animation_new(frames.as_ptr(), times.as_ptr(), 3, BK_ANIM_ONCE);
        assert!(!clip.is_null());
        let mut a = null_mut();
        assert_eq!(bk_ecs_anim_sync_new(&mut a), BK_OK);
        let (n, l) = s("walk");
        assert_eq!(bk_ecs_anim_sync_add_clip(a, n, l, clip), BK_OK);
        bk_animation_free(clip);
        let (n2, l2) = s("idle");
        let idle = bk_animation_new(frames.as_ptr(), times.as_ptr(), 1, BK_ANIM_LOOP);
        assert_eq!(bk_ecs_anim_sync_add_clip(a, n2, l2, idle), BK_OK);
        bk_animation_free(idle);
        let mut count = 0;
        assert_eq!(bk_ecs_anim_sync_clip_count(a, &mut count), BK_OK);
        assert_eq!(count, 2);
        let mut buf = [0u8; 8];
        let mut len = 0;
        assert_eq!(bk_ecs_anim_sync_clip_name(a, 0, buf.as_mut_ptr(), 8, &mut len), BK_OK);
        assert_eq!(&buf[..len], b"idle");
        assert_eq!(bk_ecs_anim_sync_clip_name(a, 2, buf.as_mut_ptr(), 8, &mut len), BK_ERR_INVALID);
        let mut copy = null_mut();
        assert_eq!(bk_ecs_anim_sync_clip(a, n, l, &mut copy), 1);
        assert_eq!(bk_animation_frame(copy), 4);
        bk_animation_free(copy);

        let w = world();
        let e = spawn(w);
        let mut sp = BkEcsSprite::default();
        bk_ecs_sprite_init(&mut sp, 1);
        assert_eq!(bk_ecs_set_sprite(w, e, &sp), BK_OK);
        assert_eq!(bk_ecs_add_id(w, e, BK_ECS_C_SPRITE_ANIM), 1);
        set_text(w, e, BK_ECS_C_SPRITE_ANIM, 0, "walk");
        let mut sys = empty_system();
        assert_eq!(bk_ecs_anim_sync_system(a, &mut sys), BK_OK);
        let sc = schedule_with("anim", sys);
        for _ in 0..7 {
            assert_eq!(bk_ecs_schedule_run(sc, w, 1.0 / 60.0), BK_OK);
        }
        assert_eq!(bk_ecs_get_sprite(w, e, &mut sp), 1);
        assert_eq!(sp.frame, 5);
        assert_eq!(bk_ecs_anim_sync_update(a, w, 1.0), BK_OK);
        assert_eq!(bk_ecs_get_sprite(w, e, &mut sp), 1);
        assert_eq!(sp.frame, 6);
        assert_eq!(field(w, e, BK_ECS_C_SPRITE_ANIM, 3).i, 0, "a once clip stops");
        assert_eq!(bk_ecs_anim_sync_remove_clip(a, n, l), 1);
        assert_eq!(bk_ecs_anim_sync_remove_clip(a, n, l), 0);
        assert_eq!(bk_ecs_anim_sync_clip(a, n, l, &mut copy), 0);
        assert!(copy.is_null());
        bk_ecs_schedule_free(sc);
        bk_ecs_anim_sync_free(a);
        bk_ecs_world_free(w);
    }
}

#[test]
fn emitter_and_camera_syncs() {
    unsafe {
        let mut set = null_mut();
        assert_eq!(bk_particle_set_new(7, &mut set), BK_OK);
        let mut es = null_mut();
        assert_eq!(bk_ecs_emitter_sync_new(set, &mut es), BK_OK);
        let mut cfg = std::mem::zeroed::<BkEmitterConfig>();
        assert_eq!(bk_emitter_config_init(&mut cfg), BK_OK);
        let (n, l) = s("smoke");
        assert_eq!(bk_ecs_emitter_sync_add_preset(es, n, l, &cfg), BK_OK);
        let mut back = std::mem::zeroed::<BkEmitterConfig>();
        assert_eq!(bk_ecs_emitter_sync_preset(es, n, l, &mut back), 1);
        let mut count = 0;
        assert_eq!(bk_ecs_emitter_sync_preset_count(es, &mut count), BK_OK);
        assert_eq!(count, 1);

        let w = world();
        let e = spawn(w);
        at(w, e, 100.0, 50.0);
        assert_eq!(bk_ecs_add_id(w, e, BK_ECS_C_EMITTER), 1);
        set_text(w, e, BK_ECS_C_EMITTER, 0, "smoke");
        assert_eq!(bk_ecs_emitter_sync_update(es, w, 1.0 / 60.0), BK_OK);
        let id = field(w, e, BK_ECS_C_EMITTER, 1).u;
        assert_ne!(id, 0);
        let mut owner = 0;
        assert_eq!(bk_ecs_emitter_sync_entity_of(es, id, &mut owner), 1);
        assert_eq!(owner, e);
        assert_eq!(bk_ecs_emitter_sync_remove_preset(es, n, l), 1);
        assert_eq!(bk_ecs_emitter_sync_preset(es, n, l, &mut back), 0);

        let mut cam = null_mut();
        assert_eq!(bk_camera_new(BkRect { x: 0, y: 0, w: 320, h: 240 }, &mut cam), BK_OK);
        let mut cs = null_mut();
        assert_eq!(bk_ecs_camera_sync_new(cam, &mut cs), BK_OK);
        let mut target = 0;
        assert_eq!(bk_ecs_camera_target(w, &mut target), 0);
        let mut f = BkEcsCameraFollow::default();
        bk_ecs_camera_follow_init(&mut f);
        assert_eq!(bk_ecs_set_camera_follow(w, e, &f), BK_OK);
        let e2 = spawn(w);
        at(w, e2, 0.0, 0.0);
        f.priority = 3;
        assert_eq!(bk_ecs_set_camera_follow(w, e2, &f), BK_OK);
        assert_eq!(bk_ecs_propagate_transforms(w), BK_OK);
        assert_eq!(bk_ecs_camera_target(w, &mut target), 1);
        assert_eq!(target, e2);
        let mut followed = 0;
        assert_eq!(bk_ecs_camera_sync_update(cs, w, 1.0 / 60.0, &mut followed), 1);
        assert_eq!(followed, e2);
        let mut t = v2(0.0, 0.0);
        assert_eq!(bk_camera_target(cam, &mut t), 1);
        bk_ecs_destroy(w, e2);
        assert_eq!(bk_ecs_camera_sync_update(cs, w, 1.0 / 60.0, &mut followed), 1);
        assert_eq!(followed, e);

        let mut sys = empty_system();
        assert_eq!(bk_ecs_camera_sync_system(cs, &mut sys), BK_OK);
        let sc = schedule_with("camera", sys);
        let mut sys2 = empty_system();
        assert_eq!(bk_ecs_emitter_sync_system(es, &mut sys2), BK_OK);
        let (n3, l3) = s("emitters");
        assert_eq!(bk_ecs_schedule_add(sc, n3, l3, &sys2), BK_OK);
        assert_eq!(bk_ecs_schedule_run(sc, w, 1.0 / 60.0), BK_OK);
        bk_ecs_schedule_free(sc);
        bk_ecs_camera_sync_free(cs);
        bk_ecs_emitter_sync_free(es);
        bk_ecs_world_free(w);
        bk_camera_free(cam);
        bk_particle_set_free(set);
    }
}

fn picture(w: u32, h: u32, seed: u8) -> Surface {
    let data: Vec<u8> = (0..w * h * 4).map(|i| (i as u8).wrapping_mul(37).wrapping_add(seed) | 0x80).collect();
    Surface::from_rgba(w, h, data).unwrap()
}

fn pixels(s: &Surface) -> Vec<Option<Color>> {
    let (w, h) = (s.width() as i32, s.height() as i32);
    (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| s.get(x, y)).collect()
}

#[test]
fn sprites_draw_like_blitting_by_hand() {
    unsafe {
        let w = world();
        let a = spawn(w);
        let b = spawn(w);
        let mut sp = BkEcsSprite::default();
        bk_ecs_sprite_init(&mut sp, 1);
        sp.z = 2;
        sp.frame = 1;
        assert_eq!(bk_ecs_set_sprite(w, a, &sp), BK_OK);
        at(w, a, 20.0, 12.0);
        bk_ecs_sprite_init(&mut sp, 2);
        sp.pivot = v2(4.0, 4.0);
        sp.tint = 0xFF8080FF;
        assert_eq!(bk_ecs_set_sprite(w, b, &sp), BK_OK);
        let t = BkEcsTransform { pos: v2(10.0, 10.0), angle: 30.0, scale: v2(2.0, 1.0) };
        assert_eq!(bk_ecs_set_transform(w, b, &t), BK_OK);
        let ghost = spawn(w);
        bk_ecs_sprite_init(&mut sp, 9);
        assert_eq!(bk_ecs_set_sprite(w, ghost, &sp), BK_OK);

        let mut n = 0;
        let mut draws: Vec<BkEcsSpriteDraw> = Vec::with_capacity(4);
        assert_eq!(bk_ecs_sprite_draws(w, null_mut(), 0, &mut n), BK_OK);
        assert_eq!(n, 3);
        assert_eq!(bk_ecs_sprite_draws(w, draws.as_mut_ptr(), 4, &mut n), BK_OK);
        draws.set_len(n);
        assert_eq!(draws.iter().map(|d| d.entity).collect::<Vec<_>>(), [b, ghost, a]);

        let sheet_img = surface_handle(&picture(16, 8, 1));
        let mut sheet = std::mem::zeroed::<SpriteSheet>();
        assert_eq!(bk_sprite_sheet_init(&mut sheet, 16, 8, 8, 8, 0, 0), BK_OK);
        let small = surface_handle(&picture(8, 8, 2));
        let images = [
            BkEcsSpriteImage { key: 1, surface: sheet_img, sheet: &sheet },
            BkEcsSpriteImage { key: 2, surface: small, sheet: null() },
        ];
        let mut cam = null_mut();
        assert_eq!(bk_camera_new(BkRect { x: 0, y: 0, w: 48, h: 32 }, &mut cam), BK_OK);
        assert_eq!(bk_camera_set_center(cam, v2(20.0, 14.0)), BK_OK);
        let got = bk_surface_new(48, 32);
        let r = bk_ecs_draw_sprites(got, draws.as_ptr(), n, cam, images.as_ptr(), 2);
        assert_eq!(r, BK_OK, "{}", message());
        let want = bk_surface_new(48, 32);
        for d in &draws {
            let Some(img) = images.iter().find(|i| i.key == d.image) else { continue };
            let src = img.surface;
            let (mut x, mut y) = (0.0, 0.0);
            let mut o = d.opts;
            let (sw, sh) = (bk_surface_width(src), bk_surface_height(src));
            if bk_ecs_place_sprite(d, sw, sh, img.sheet, cam, &mut x, &mut y, &mut o) == 1 {
                assert_eq!(bk_surface_blit_ex(want, src, x, y, &o), BK_OK);
            }
        }
        let (got_s, want_s) = (surface_copy(got), surface_copy(want));
        assert_eq!(pixels(&got_s), pixels(&want_s));
        assert!(pixels(&got_s).iter().any(|p| p.is_some_and(|c| c.to_u32() != 0)));

        let dup = [images[0], images[0]];
        assert_eq!(bk_ecs_draw_sprites(got, draws.as_ptr(), n, null(), dup.as_ptr(), 2), BK_ERR_INVALID);
        assert_eq!(message(), "image key 1 is given twice");
        let self_draw = [BkEcsSpriteImage { key: 1, surface: got, sheet: null() }];
        assert_eq!(bk_ecs_draw_sprites(got, draws.as_ptr(), n, null(), self_draw.as_ptr(), 1), BK_ERR_INVALID);
        for s in [got, want, sheet_img, small] {
            assert_eq!(bk_surface_free(s), BK_OK);
        }
        bk_camera_free(cam);
        bk_ecs_world_free(w);
    }
}

fn read_props(src: &BkUiPropertySource) -> Vec<Property> {
    let n = unsafe { (src.count.unwrap())(src.user) };
    (0..n)
        .map(|i| {
            let mut p = Property::default();
            unsafe { (src.property.unwrap())(src.user, i, &mut p as *mut Property as *mut BkUiProperty) };
            p
        })
        .collect()
}

fn vector(x: f32, y: f32) -> BkUiPropValue {
    BkUiPropValue {
        kind: BK_UI_PROP_VECTOR,
        number: 0.0,
        min: f32::NEG_INFINITY,
        max: f32::INFINITY,
        step: 0.0,
        text: null(),
        text_len: 0,
        index: 0,
        color: 0,
        values: [x, y, 0.0, 0.0],
        len: 2,
    }
}

static IN_SYSTEM: AtomicBool = AtomicBool::new(false);
static LET_GO: AtomicBool = AtomicBool::new(false);

unsafe extern "C" fn hold_world(_u: *mut c_void, _w: *mut BkEcsWorld, _c: *mut BkEcsSystemCtx) {
    IN_SYSTEM.store(true, Ordering::SeqCst);
    let start = Instant::now();
    while !LET_GO.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(600) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn inspector_source_reads_edits_and_waits_out_a_busy_world() {
    unsafe {
        let w = world();
        let parent = spawn(w);
        let e = spawn(w);
        at(w, parent, 100.0, 0.0);
        at(w, e, 5.0, 6.0);
        assert_eq!(bk_ecs_set_parent(w, e, parent, usize::MAX), BK_OK);
        assert_eq!(bk_ecs_propagate_transforms(w), BK_OK);
        let mut insp = null_mut();
        assert_eq!(bk_ecs_inspector_new(w, e, &mut insp), BK_OK);
        let mut src = std::mem::zeroed::<BkUiPropertySource>();
        assert_eq!(bk_ecs_inspector_source(insp, &mut src), BK_OK);
        let props = read_props(&src);
        let names: Vec<&str> = props.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Transform2D", "pos", "angle", "scale", "GlobalTransform2D", "pos", "angle", "scale"]);
        assert_eq!(props[1].value, PropValue::vector(&[5.0, 6.0]));
        assert!(props[5].read_only && !props[1].read_only);

        let key = props[1].key;
        let edit = vector(7.0, 8.0);
        assert_eq!((src.set.unwrap())(src.user, key, &edit), 1);
        assert_eq!(pos(w, e), (7.0, 8.0));
        let mut g = BkEcsTransform::default();
        bk_ecs_get_global_transform(w, e, &mut g);
        assert_eq!(g.pos.x, 107.0, "the subtree is propagated after a transform edit");
        assert_eq!((src.set.unwrap())(src.user, props[5].key, &edit), 0, "read-only");

        // Busy on another thread: the last rows, edits refused.
        IN_SYSTEM.store(false, Ordering::SeqCst);
        LET_GO.store(false, Ordering::SeqCst);
        let wh = w as usize;
        let runner = std::thread::spawn(move || {
            let sys = BkEcsSystem { user: null_mut(), run: Some(hold_world), release: None };
            let sc = schedule_with("hold", sys);
            let r = bk_ecs_schedule_run(sc, wh as *mut BkEcsWorld, 0.0);
            bk_ecs_schedule_free(sc);
            r
        });
        let start = Instant::now();
        while !IN_SYSTEM.load(Ordering::SeqCst) {
            assert!(start.elapsed() < Duration::from_secs(600), "the system never started");
            std::thread::sleep(Duration::from_millis(1));
        }
        let busy = read_props(&src);
        assert_eq!(busy.len(), props.len());
        assert_eq!(busy[1].value, PropValue::vector(&[7.0, 8.0]));
        assert_eq!((src.set.unwrap())(src.user, key, &vector(1.0, 1.0)), 0);
        LET_GO.store(true, Ordering::SeqCst);
        assert_eq!(runner.join().unwrap(), BK_OK);
        assert_eq!(pos(w, e), (7.0, 8.0));

        let mut shown = 0;
        assert_eq!(bk_ecs_inspector_set_entity(insp, parent), BK_OK);
        assert_eq!(bk_ecs_inspector_entity(insp, &mut shown), BK_OK);
        assert_eq!(shown, parent);
        assert_eq!(read_props(&src).len(), 8);
        assert_eq!(bk_ecs_inspector_set_entity(insp, 0), BK_OK);
        assert!(read_props(&src).is_empty());
        // The source outlives the handle and the world.
        assert_eq!(bk_ecs_inspector_free(insp), BK_OK);
        assert_eq!(bk_ecs_inspector_set_entity(insp, e), BK_ERR_HANDLE);
        assert_eq!(bk_ecs_world_free(w), BK_OK);
        assert!(read_props(&src).is_empty());
        (src.release.unwrap())(src.user);
    }
}

#[test]
fn outliner_source_shows_the_hierarchy() {
    unsafe {
        let w = world();
        let root = spawn(w);
        let kid = spawn(w);
        let other = spawn(w);
        let (n, l) = s("Root");
        bk_ecs_set_name(w, root, n, l);
        assert_eq!(bk_ecs_set_parent(w, kid, root, usize::MAX), BK_OK);
        let mut src = std::mem::zeroed::<BkUiRowSource>();
        assert_eq!(bk_ecs_outliner_source(w, &mut src), BK_OK);
        let u = src.user;
        assert_eq!((src.count.unwrap())(u, 0, 0), 2);
        assert_eq!((src.count.unwrap())(u, 1, root), 1);
        let mut row = ViewRow::default();
        (src.row.unwrap())(u, 0, 0, 0, &mut row as *mut ViewRow as *mut BkUiRow);
        assert_eq!((row.key, row.cells.clone(), row.has_children), (root, vec!["Root".to_string()], true));
        (src.row.unwrap())(u, 1, root, 0, &mut row as *mut ViewRow as *mut BkUiRow);
        assert_eq!(row.cells, [format!("#{}", Entity::from_bits(kid))]);
        assert_eq!((src.key.unwrap())(u, 0, 0, 1), other);
        let mut p = 0;
        assert_eq!((src.parent.unwrap())(u, kid, &mut p), 1);
        assert_eq!(p, root);
        assert_eq!((src.parent.unwrap())(u, root, &mut p), 0);
        let mut i = 9;
        assert_eq!((src.find.unwrap())(u, 0, 0, other, &mut i), 1);
        assert_eq!(i, 1);
        assert_eq!((src.find.unwrap())(u, 0, 0, kid, &mut i), 0);
        (src.release.unwrap())(u);
        let dead = DEAD_HANDLE as *mut BkEcsWorld;
        assert_eq!(bk_ecs_outliner_source(dead, &mut src), BK_ERR_HANDLE);
        bk_ecs_world_free(w);
    }
}

#[test]
fn sources_plug_into_a_ui() {
    unsafe {
        let w = world();
        let e = spawn(w);
        at(w, e, 1.0, 2.0);
        let mut ui = null_mut();
        assert_eq!(bk_ui_new(320, 240, &mut ui), BK_OK);
        let root = BK_UI_ROOT;
        let mut insp_w = 0;
        assert_eq!(bk_ui_add_inspector(ui, root, &mut insp_w), BK_OK);
        let mut insp = null_mut();
        assert_eq!(bk_ecs_inspector_new(w, e, &mut insp), BK_OK);
        let mut src = std::mem::zeroed::<BkUiPropertySource>();
        assert_eq!(bk_ecs_inspector_source(insp, &mut src), BK_OK);
        assert_eq!(bk_ui_set_inspector_source(ui, insp_w, &src), BK_OK, "{}", message());
        let mut widget = 0;
        let key = (u64::from(BK_ECS_C_TRANSFORM2D) << 32) | (1 << 8);
        assert_eq!(bk_ui_inspector_widget(ui, insp_w, key, &mut widget), 1, "{}", message());
        assert_ne!(widget, 0);
        let mut tree = 0;
        assert_eq!(bk_ui_add_tree(ui, root, &mut tree), BK_OK);
        let mut rows = std::mem::zeroed::<BkUiRowSource>();
        assert_eq!(bk_ecs_outliner_source(w, &mut rows), BK_OK);
        assert_eq!(bk_ui_set_view_source(ui, tree, &rows), BK_OK, "{}", message());
        let mut count = 0;
        assert_eq!(bk_ui_view_row_count(ui, tree, &mut count), BK_OK);
        assert_eq!(count, 1);
        assert_eq!(bk_ui_free(ui), BK_OK);
        bk_ecs_inspector_free(insp);
        bk_ecs_world_free(w);
    }
}
