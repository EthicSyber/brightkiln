//! Tests for piece 3: built-in game components, their syncs, sprite drawing and the editor views.

use super::*;
use crate::anim::{Animation, Playback, SpriteSheet};
use crate::camera::Camera2D;
use crate::collide::{BodyKind, ShapeId, Vec2, World as Physics};
use crate::particles::{EmitterConfig, ParticleSet};
use crate::ui::{PropValue, Property, PropertySource, RowSource, ViewRow};
use crate::{Color, Rect, Surface};
use std::sync::{Arc, Mutex};

const DT: f32 = 1.0 / 60.0;

fn physics() -> Arc<Mutex<Physics>> {
    let mut p = Physics::new(64.0).unwrap();
    p.set_gravity(Vec2::new(0.0, 600.0));
    Arc::new(Mutex::new(p))
}

#[test]
fn builtin_ids_are_fixed() {
    let mut w = World::new();
    assert_eq!(w.component_id::<Velocity>(), Some(ComponentId(4)));
    assert_eq!(w.component_id::<Sprite>(), Some(ComponentId(5)));
    assert_eq!(w.component_id::<SpriteAnim>(), Some(ComponentId(6)));
    assert_eq!(w.component_id::<Body>(), Some(ComponentId(7)));
    assert_eq!(w.component_id::<Collider>(), Some(ComponentId(8)));
    assert_eq!(w.component_id::<Emitter>(), Some(ComponentId(9)));
    assert_eq!(w.component_id::<CameraFollow>(), Some(ComponentId(10)));
    assert_eq!(w.register_dynamic("Mine", &[]), Ok(ComponentId(11)));
    assert_eq!(w.event_kind::<Contact>(), Some(EventKind(5)));
    assert_eq!(w.event_kind::<AnimFinished>(), Some(EventKind(6)));
    let info = w.component_info(ComponentId(8)).unwrap();
    assert_eq!(info.fields()[0].kind, FieldKind::Enum(vec!["rect".into(), "circle".into(), "segment".into()]));
    assert_eq!(info.fields()[3].kind, FieldKind::Enum(vec!["static".into(), "kinematic".into(), "dynamic".into()]));
}

#[test]
fn velocity_moves_entities_without_bodies() {
    let mut w = World::new();
    let a = w.spawn();
    w.insert(a, Transform2D::at(Vec2::new(1.0, 1.0)));
    w.insert(a, Velocity { linear: Vec2::new(2.0, -4.0), angular: 300.0 });
    let b = w.spawn();
    w.insert(b, Transform2D::default());
    w.insert(b, Velocity { linear: Vec2::new(5.0, 0.0), angular: 0.0 });
    w.insert(b, Body { id: 99 });
    integrate_velocity(&mut w, 0.5);
    integrate_velocity(&mut w, 0.5);
    let t = *w.get::<Transform2D>(a).unwrap();
    assert_eq!((t.pos, t.angle), (Vec2::new(3.0, -3.0), 300.0));
    integrate_velocity(&mut w, 0.5);
    let t = *w.get::<Transform2D>(a).unwrap();
    assert_eq!((t.pos, t.angle), (Vec2::new(4.0, -5.0), 90.0));
    assert_eq!(w.get::<Transform2D>(b).unwrap().pos, Vec2::ZERO);
    integrate_velocity(&mut w, f32::NAN);
    assert_eq!(w.get::<Transform2D>(a).unwrap().pos, Vec2::new(4.0, -5.0));
}

fn drop_scene() -> (World, Entity, Entity) {
    let mut w = World::new();
    let ground = w.spawn();
    w.insert(ground, Transform2D::at(Vec2::new(0.0, 100.0)));
    w.insert(ground, Collider::rect(BodyKind::Static, 200.0, 20.0));
    let ball = w.spawn();
    w.insert(ball, Transform2D::at(Vec2::new(0.0, 0.0)));
    w.insert(ball, Collider::circle(BodyKind::Dynamic, 8.0));
    w.insert(ball, Velocity::default());
    (w, ground, ball)
}

#[test]
fn physics_sync_makes_bodies_drops_and_reports_contacts() {
    let p = physics();
    let (mut w, ground, ball) = drop_scene();
    let mut sched = Schedule::new();
    sched.add("physics", PhysicsSync::new(p.clone())).unwrap();
    let mut cursor = EventCursor::new();
    let mut begins = Vec::new();
    for _ in 0..120 {
        sched.run(&mut w, DT).unwrap();
        for c in w.read_events::<Contact>(&mut cursor) {
            begins.push((c.a, c.b, c.begin));
        }
    }
    assert_eq!(begins.first(), Some(&(ground, ball, true)));
    let bid = w.get::<Body>(ball).unwrap().body_id();
    let phys = p.lock().unwrap();
    assert_eq!(phys.len(), 2);
    assert_eq!(phys.user_data(bid), Some(ball.to_bits()));
    let y = w.get::<Transform2D>(ball).unwrap().pos.y;
    assert!(y > 80.0 && y < 83.0, "{y}");
    assert_eq!(phys.position(bid).unwrap().y, y);
    assert_eq!(w.get::<Velocity>(ball).unwrap().linear, phys.velocity(bid).unwrap());
}

#[test]
fn physics_sync_follows_removals_and_changes() {
    let p = physics();
    let (mut w, ground, ball) = drop_scene();
    let mut sync = PhysicsSync::new(p.clone());
    let mut phys = p.lock().unwrap();
    sync.update(&mut w, &mut phys, DT);
    let gid = w.get::<Body>(ground).unwrap().body_id();
    assert_eq!(sync.entity_of(gid), Some(ground));
    assert_eq!(sync.bodies().len(), 2);

    // a teleport, then a velocity write
    w.advance_tick();
    w.get_mut::<Transform2D>(ball).unwrap().pos = Vec2::new(50.0, -20.0);
    w.get_mut::<Velocity>(ball).unwrap().linear = Vec2::new(30.0, 0.0);
    sync.push(&mut w, &mut phys);
    let bid = w.get::<Body>(ball).unwrap().body_id();
    assert_eq!(phys.position(bid), Some(Vec2::new(50.0, -20.0)));
    assert_eq!(phys.velocity(bid), Some(Vec2::new(30.0, 0.0)));

    // a collider change of kind remakes the body
    w.advance_tick();
    w.get_mut::<Collider>(ball).unwrap().kind = BodyKind::Kinematic;
    sync.push(&mut w, &mut phys);
    let nid = w.get::<Body>(ball).unwrap().body_id();
    assert_ne!(nid, bid);
    assert!(!phys.contains(bid));
    assert_eq!(phys.kind(nid), Some(BodyKind::Kinematic));
    assert_eq!(phys.velocity(nid), Some(Vec2::new(30.0, 0.0)));

    // a size change reshapes it
    w.advance_tick();
    w.get_mut::<Collider>(ball).unwrap().size = Vec2::new(4.0, 0.0);
    sync.push(&mut w, &mut phys);
    let bb = phys.shape(nid).unwrap().aabb();
    assert_eq!(bb.max.x - bb.min.x, 8.0);

    // losing the collider or the entity removes the body
    w.remove::<Collider>(ball);
    w.destroy(ground);
    sync.push(&mut w, &mut phys);
    assert!(phys.is_empty());
    assert!(!w.has::<Body>(ball));
    assert!(sync.bodies().is_empty());

    // a body removed behind the sync's back is remade
    w.insert(ball, Collider::circle(BodyKind::Dynamic, 8.0));
    sync.push(&mut w, &mut phys);
    let id = w.get::<Body>(ball).unwrap().body_id();
    phys.remove(id);
    sync.push(&mut w, &mut phys);
    assert!(phys.contains(w.get::<Body>(ball).unwrap().body_id()));
    assert_eq!(phys.len(), 1);
}

#[test]
fn physics_sync_writes_children_relative_to_their_parent() {
    let p = physics();
    let mut w = World::new();
    let holder = w.spawn();
    w.insert(holder, Transform2D { pos: Vec2::new(100.0, 0.0), angle: 0.0, scale: Vec2::new(2.0, 2.0) });
    let rock = w.spawn();
    w.insert(rock, Transform2D::at(Vec2::new(10.0, 0.0)));
    w.insert(rock, Collider::rect(BodyKind::Dynamic, 4.0, 4.0));
    w.set_parent(rock, Some(holder), 0).unwrap();
    let mut sync = PhysicsSync::new(p.clone());
    let mut phys = p.lock().unwrap();
    sync.push(&mut w, &mut phys);
    let id = w.get::<Body>(rock).unwrap().body_id();
    assert_eq!(phys.position(id), Some(Vec2::new(120.0, 0.0)));
    phys.set_velocity(id, Vec2::new(0.0, 0.0));
    phys.set_gravity(Vec2::new(0.0, 0.0));
    phys.set_position(id, Vec2::new(140.0, 8.0));
    sync.pull(&mut w, &phys);
    assert_eq!(w.get::<Transform2D>(rock).unwrap().pos, Vec2::new(20.0, 4.0));
    // nothing moved since: the next push leaves the body alone
    sync.push(&mut w, &mut phys);
    assert_eq!(phys.position(id), Some(Vec2::new(140.0, 8.0)));
    // the parent moving moves the body
    w.get_mut::<Transform2D>(holder).unwrap().pos = Vec2::new(0.0, 0.0);
    sync.push(&mut w, &mut phys);
    assert_eq!(phys.position(id), Some(Vec2::new(40.0, 8.0)));
}

fn run_bounces(seed: u32) -> Vec<u32> {
    let p = physics();
    let mut w = World::new();
    let floor = w.spawn();
    w.insert(floor, Transform2D::at(Vec2::new(0.0, 200.0)));
    w.insert(floor, Collider::rect(BodyKind::Static, 400.0, 20.0));
    let mut rng = crate::rng::Rng::new(seed);
    for i in 0..12 {
        let e = w.spawn();
        w.insert(e, Transform2D::at(Vec2::new(rng.range(-150.0, 150.0), -(i as f32) * 15.0)));
        let mut c = Collider::circle(BodyKind::Dynamic, rng.range(3.0, 9.0));
        c.restitution = 0.5;
        w.insert(e, c);
    }
    let mut sched = Schedule::new();
    sched.add("physics", PhysicsSync::new(p)).unwrap();
    sched.add("transforms", |w: &mut World, _: &mut SystemCtx| propagate_transforms(w)).unwrap();
    for _ in 0..150 {
        sched.run(&mut w, DT).unwrap();
    }
    w.query::<&GlobalTransform2D>().into_iter().flat_map(|(_, g)| [g.pos.x.to_bits(), g.pos.y.to_bits()]).collect()
}

#[test]
fn physics_sync_is_deterministic() {
    assert_eq!(run_bounces(3), run_bounces(3));
}

#[test]
fn bodies_are_not_saved_and_come_back_after_loading() {
    let p = physics();
    let (mut w, _, ball) = drop_scene();
    let mut sync = PhysicsSync::new(p.clone());
    sync.update(&mut w, &mut p.lock().unwrap(), DT);
    assert!(w.has::<Body>(ball));
    let text = w.to_text();
    assert!(!text.contains("Body"), "{text}");
    assert!(text.contains("Collider shape=circle"), "{text}");
    let mut w2 = World::new();
    let roots = w2.load_text(&text).unwrap();
    let p2 = physics();
    PhysicsSync::new(p2.clone()).update(&mut w2, &mut p2.lock().unwrap(), DT);
    assert!(w2.has::<Body>(roots[1]));
    assert_eq!(p2.lock().unwrap().len(), 2);
}

#[test]
fn anim_sync_loops_finishes_and_skips_unknown_clips() {
    let mut anims = AnimSync::new();
    anims.add_clip("walk", Animation::new(&[0, 1, 2], 0.25, Playback::Loop).unwrap());
    anims.add_clip("die", Animation::new(&[7, 8], 0.5, Playback::Once).unwrap());
    assert_eq!(anims.clip_names(), ["die", "walk"]);
    let mut w = World::new();
    let walker = w.spawn();
    w.insert(walker, Sprite::new(1));
    w.insert(walker, SpriteAnim::new("walk"));
    let dier = w.spawn();
    w.insert(dier, Sprite::new(1));
    w.insert(dier, SpriteAnim { speed: 2.0, ..SpriteAnim::new("die") });
    let lost = w.spawn();
    w.insert(lost, Sprite { frame: 3, ..Sprite::new(1) });
    w.insert(lost, SpriteAnim::new("nope"));
    let mut cursor = EventCursor::new();
    let mut finished = 0;
    for _ in 0..70 {
        anims.update(&mut w, 1.0 / 32.0);
        finished += w.read_events::<AnimFinished>(&mut cursor).len();
        w.update_events();
    }
    let a = w.get::<SpriteAnim>(walker).unwrap();
    assert!(a.time < 0.75 && a.playing);
    assert_eq!(w.get::<Sprite>(walker).unwrap().frame, [0, 1, 2][(a.time / 0.25) as usize]);
    assert_eq!(finished, 1);
    assert!(!w.get::<SpriteAnim>(dier).unwrap().playing);
    assert_eq!(w.get::<Sprite>(dier).unwrap().frame, 8);
    assert_eq!(w.get::<Sprite>(lost).unwrap().frame, 3);
    // replaying from the start
    w.get_mut::<SpriteAnim>(dier).unwrap().playing = true;
    w.get_mut::<SpriteAnim>(dier).unwrap().time = 0.0;
    anims.update(&mut w, 0.1);
    assert_eq!(w.get::<Sprite>(dier).unwrap().frame, 7);
}

fn smoke() -> EmitterConfig {
    EmitterConfig { rate: 30.0, ..EmitterConfig::default() }
}

#[test]
fn emitter_sync_makes_moves_and_retires_emitters() {
    let set = Arc::new(Mutex::new(ParticleSet::new(5)));
    let mut sync = EmitterSync::new(set.clone());
    sync.add_preset("smoke", smoke()).unwrap();
    assert!(sync.add_preset("bad", EmitterConfig { rate: -1.0, ..EmitterConfig::default() }).is_err());
    let mut w = World::new();
    let ship = w.spawn();
    w.insert(ship, Transform2D { pos: Vec2::new(10.0, 0.0), angle: 90.0, scale: Vec2::new(1.0, 1.0) });
    w.insert(ship, Emitter { offset: Vec2::new(5.0, 0.0), follow_angle: true, ..Emitter::new("smoke") });
    let quick = w.spawn();
    w.insert(quick, Emitter { linger: false, ..Emitter::new("smoke") });
    let unknown = w.spawn();
    w.insert(unknown, Emitter::new("nope"));
    let mut s = set.lock().unwrap();
    for _ in 0..20 {
        sync.update(&mut w, &mut s, DT);
    }
    let id = w.get::<Emitter>(ship).unwrap().id;
    let qid = w.get::<Emitter>(quick).unwrap().id;
    assert_ne!(id, 0);
    assert_eq!(w.get::<Emitter>(unknown).unwrap().id, 0);
    assert_eq!(sync.entity_of(id), Some(ship));
    let em = s.get(id).unwrap();
    assert_eq!((em.position(), em.angle()), (Vec2::new(10.0, 5.0), 90.0));
    w.get_mut::<Transform2D>(ship).unwrap().pos = Vec2::new(0.0, 0.0);
    sync.update(&mut w, &mut s, DT);
    assert_eq!(s.get(id).unwrap().position(), Vec2::new(0.0, 5.0));

    w.destroy(quick);
    w.destroy(ship);
    sync.update(&mut w, &mut s, DT);
    assert!(s.get(qid).is_none());
    assert!(!s.get(id).unwrap().is_emitting());
    assert!(s.get(id).unwrap().count() > 0);
    assert_eq!(sync.entity_of(id), None);
    for _ in 0..600 {
        sync.update(&mut w, &mut s, DT);
    }
    assert!(s.get(id).is_none());
}

#[test]
fn emitter_ids_from_elsewhere_are_remade() {
    let set = Arc::new(Mutex::new(ParticleSet::new(5)));
    let mut sync = EmitterSync::new(set.clone());
    sync.add_preset("smoke", smoke()).unwrap();
    let mut w = World::new();
    let e = w.spawn();
    w.insert(e, Emitter { id: 40, ..Emitter::new("smoke") });
    let mut s = set.lock().unwrap();
    for _ in 0..30 {
        sync.update(&mut w, &mut s, DT);
    }
    let id = w.get::<Emitter>(e).unwrap().id;
    assert_ne!(id, 40);
    w.get_mut::<Emitter>(e).unwrap().id = 0;
    sync.update(&mut w, &mut s, DT);
    let again = w.get::<Emitter>(e).unwrap().id;
    assert_ne!(again, id);
    assert_eq!(s.len(), 2); // the first lingers, stopped
    assert!(!s.get(id).unwrap().is_emitting());
}

#[test]
fn camera_sync_picks_the_highest_priority_and_lets_go() {
    let cam = Arc::new(Mutex::new(Camera2D::new(Rect { x: 0, y: 0, w: 100, h: 100 }).unwrap()));
    let mut sync = CameraSync::new(cam.clone());
    let mut w = World::new();
    let a = w.spawn();
    w.insert(a, Transform2D::at(Vec2::new(10.0, 10.0)));
    w.insert(a, CameraFollow::default());
    let b = w.spawn();
    w.insert(b, Transform2D::at(Vec2::new(300.0, 10.0)));
    w.insert(b, CameraFollow { offset: Vec2::new(0.0, 5.0), ..CameraFollow::default() });
    let mut c = cam.lock().unwrap();
    assert_eq!(sync.update(&mut w, &mut c, DT), Some(a));
    w.get_mut::<CameraFollow>(b).unwrap().priority = 1;
    assert_eq!(sync.update(&mut w, &mut c, DT), Some(b));
    assert_eq!(c.center(), Vec2::new(300.0, 15.0));
    w.destroy(a);
    w.destroy(b);
    assert_eq!(sync.update(&mut w, &mut c, DT), None);
    assert_eq!(c.target(), None);
    c.follow(Vec2::new(1.0, 2.0)).unwrap();
    sync.update(&mut w, &mut c, DT);
    assert_eq!(c.target(), Some(Vec2::new(1.0, 2.0)));
}

#[test]
fn sprite_draws_sort_by_z_then_hierarchy() {
    let mut w = World::new();
    let mut ents = Vec::new();
    for (img, z) in [(1, 0), (2, -1), (3, 0), (4, 2), (5, 0)] {
        let e = w.spawn();
        w.insert(e, Sprite { z, ..Sprite::new(img) });
        ents.push(e);
    }
    w.set_parent(ents[4], Some(ents[0]), 0).unwrap();
    w.get_mut::<Sprite>(ents[2]).unwrap().visible = false;
    let order: Vec<u32> = sprite_draws(&w).iter().map(|d| d.image).collect();
    assert_eq!(order, [2, 1, 5, 4]);
}

#[test]
fn draw_sprites_uses_sheet_frames_and_the_camera() {
    let mut sheet_img = Surface::new(8, 4);
    sheet_img.rect(Rect { x: 0, y: 0, w: 4, h: 4 }, Color::new(255, 0, 0, 255));
    sheet_img.rect(Rect { x: 4, y: 0, w: 4, h: 4 }, Color::new(0, 0, 255, 255));
    let sheet = SpriteSheet::grid(8, 4, 4, 4).unwrap();
    let mut w = World::new();
    let e = w.spawn();
    w.insert(e, Transform2D::at(Vec2::new(10.0, 10.0)));
    w.insert(e, Sprite { frame: 1, pivot: Vec2::new(2.0, 2.0), ..Sprite::new(1) });
    let missing = w.spawn();
    w.insert(missing, Sprite { frame: 9, ..Sprite::new(1) });
    let draws = sprite_draws(&w);
    let images = |i: u32| (i == 1).then_some((&sheet_img, Some(&sheet)));
    let mut plain = Surface::new(20, 20);
    draw_sprites(&mut plain, &draws, None, &images);
    assert_eq!(plain.get(8, 8), Some(Color::new(0, 0, 255, 255)));
    assert_eq!(plain.get(12, 12), Some(Color::new(0, 0, 0, 0)));
    let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 20, h: 20 }).unwrap();
    cam.set_center(Vec2::new(10.0, 10.0)).unwrap();
    cam.set_zoom(2.0).unwrap();
    let mut zoomed = Surface::new(20, 20);
    draw_sprites(&mut zoomed, &draws, Some(&cam), &images);
    assert_eq!(zoomed.get(6, 6), Some(Color::new(0, 0, 255, 255)));
    assert_eq!(zoomed.get(13, 13), Some(Color::new(0, 0, 255, 255)));
    assert_eq!(zoomed.get(14, 14), Some(Color::new(0, 0, 0, 0)));
}

fn rows(src: &dyn PropertySource) -> Vec<Property> {
    (0..src.count())
        .map(|i| {
            let mut p = Property::default();
            src.property(i, &mut p);
            p
        })
        .collect()
}

#[test]
fn entity_inspector_shows_and_edits_fields() {
    let mut w = World::new();
    let parent = w.spawn();
    w.insert(parent, Name::new("P"));
    w.insert(parent, Transform2D::default());
    w.insert(parent, Collider::default());
    let child = w.spawn();
    w.insert(child, Transform2D::at(Vec2::new(1.0, 0.0)));
    w.set_parent(child, Some(parent), 0).unwrap();
    propagate_transforms(&mut w);
    let dynid = w
        .register_dynamic("Tag", &[FieldDef::new("who", FieldKind::Entity), FieldDef::new("n", FieldKind::I32)])
        .unwrap();
    w.add_id(parent, dynid).unwrap();
    w.set_field(parent, dynid, 0, &Value::Entity(child)).unwrap();
    let world = Arc::new(Mutex::new(w));
    let mut insp = EntityInspector::new(world.clone(), parent);
    let r = rows(&insp);
    let names: Vec<&str> = r.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names[..5], ["Name", "name", "Transform2D", "pos", "angle"]);
    let cid = ComponentId(8);
    let gi = r.iter().position(|p| p.key == inspector_group_key(cid)).unwrap();
    assert_eq!((r[gi].name.as_str(), r[gi].depth, &r[gi].value), ("Collider", 0, &PropValue::Group));
    let shape = &r[gi + 1];
    assert_eq!(shape.key, inspector_field_key(cid, 0));
    assert_eq!(shape.value, PropValue::choice(0, &["rect", "circle", "segment"]));
    let layer = r.iter().find(|p| p.key == inspector_field_key(cid, 9)).unwrap();
    assert_eq!(layer.value, PropValue::Text("1".into()));
    let who = r.iter().find(|p| p.key == inspector_field_key(dynid, 0)).unwrap();
    assert_eq!((who.value.clone(), who.read_only), (PropValue::Text(format!("#{child}")), true));
    let globals: Vec<&Property> = r.iter().filter(|p| p.key >> 32 == 3 && p.depth == 1).collect();
    assert!(globals.iter().all(|p| p.read_only) && globals.len() == 3);

    assert!(insp.set(inspector_field_key(cid, 9), &PropValue::Text(" 4294967295 ".into())));
    assert!(!insp.set(inspector_field_key(cid, 9), &PropValue::Text("-1".into())));
    assert!(!insp.set(inspector_field_key(dynid, 1), &PropValue::Text("1.5".into())));
    assert!(insp.set(inspector_field_key(dynid, 1), &PropValue::Text("-7".into())));
    assert!(insp.set(inspector_field_key(cid, 0), &PropValue::choice(1, &[])));
    assert!(!insp.set(inspector_field_key(cid, 0), &PropValue::choice(3, &[])));
    assert!(!insp.set(inspector_field_key(dynid, 0), &PropValue::Text("none".into())));
    assert!(!insp.set(inspector_field_key(ComponentId(3), 0), &PropValue::vector(&[1.0, 1.0])));
    assert!(!insp.set(inspector_group_key(cid), &PropValue::Group));
    assert!(!insp.set(inspector_field_key(cid, 99), &PropValue::Bool(true)));
    assert!(!insp.set(inspector_field_key(cid, 1), &PropValue::vector(&[f32::NAN, 1.0])));
    assert!(insp.set(inspector_field_key(ComponentId(2), 0), &PropValue::vector(&[10.0, 20.0])));
    assert!(insp.set(inspector_field_key(ComponentId(1), 0), &PropValue::Text("Q".into())));
    {
        let w = world.lock().unwrap();
        let c = w.get::<Collider>(parent).unwrap();
        assert_eq!((c.layer, c.shape), (u32::MAX, ColliderShape::Circle));
        assert_eq!(w.get_field(parent, dynid, 1), Ok(Value::I32(-7)));
        assert_eq!(w.get::<GlobalTransform2D>(child).unwrap().pos, Vec2::new(11.0, 20.0));
        assert_eq!(w.get::<Name>(parent).unwrap().name, "Q");
    }
    world.lock().unwrap().destroy(parent);
    assert_eq!(insp.count(), 0);
    insp.set_entity(child);
    assert_eq!(insp.entity(), child);
    assert_eq!(insp.count(), 0); // destroyed with its parent
}

#[test]
fn outliner_walks_the_hierarchy() {
    let mut w = World::new();
    let a = w.spawn();
    let b = w.spawn();
    w.insert(b, Name::new("Bee"));
    let c = w.spawn();
    w.set_parent(c, Some(b), 0).unwrap();
    let world = Arc::new(Mutex::new(w));
    let mut o = Outliner::new(world.clone());
    assert_eq!(o.count(None), 2);
    assert_eq!(o.count(Some(b.to_bits())), 1);
    assert_eq!(o.count(Some(a.to_bits())), 0);
    let mut row = ViewRow::default();
    o.row(None, 1, &mut row);
    assert_eq!((row.key, row.cells.clone(), row.has_children), (b.to_bits(), vec!["Bee".to_string()], true));
    o.row(None, 0, &mut row);
    assert_eq!((row.cells.clone(), row.has_children), (vec![format!("#{a}")], false));
    assert_eq!(o.key(Some(b.to_bits()), 0), c.to_bits());
    assert_eq!(o.parent(c.to_bits()), Some(b.to_bits()));
    assert_eq!(o.parent(b.to_bits()), None);
    assert_eq!(o.find(Some(b.to_bits()), c.to_bits()), Some(0));
    assert_eq!(o.find(None, b.to_bits()), Some(1));
    assert_eq!(o.find(None, c.to_bits()), None);
    world.lock().unwrap().destroy(b);
    assert_eq!(o.count(None), 1);
    assert_eq!(o.find(None, b.to_bits()), None);
}

#[test]
fn shared_world_is_send() {
    fn send<T: Send>() {}
    send::<World>();
    send::<PhysicsSync>();
    send::<EmitterSync>();
    send::<CameraSync>();
    send::<AnimSync>();
    let _ = ShapeId(0);
}
