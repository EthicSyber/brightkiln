//! Systems keeping objects outside the world in step with built-in components: physics bodies, particle emitters,
//! the camera and sprite animation.

use super::builtins::{AnimFinished, Body, CameraFollow, Collider, Contact, Emitter, Sprite, SpriteAnim, Velocity};
use super::transform::{global_of, GlobalTransform2D, Globals, Transform2D};
use super::{Component, Entity, System, SystemCtx, World};
use crate::anim::{Animation, Playback};
use crate::camera::Camera2D;
use crate::collide::{BodyId, BodyKind, ShapeId, Vec2};
use crate::particles::{EmitterConfig, ParticleError, ParticleSet};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn changed_after<T: Component>(world: &World, e: Entity, since: u64) -> bool {
    world.component_id::<T>().and_then(|id| world.changed_tick(e, id)).is_some_and(|t| t > since)
}

/// Keeps bodies in a [`collide::World`](crate::collide::World) (which owns them) in step with [`Collider`]s, steps
/// it and forwards its contacts as [`Contact`] events. As a [`System`] it locks the shared physics world and runs
/// [`PhysicsSync::update`] with the step time.
///
/// [`PhysicsSync::push`] removes the bodies of entities that are gone or lost their `Collider`, makes bodies for new
/// colliders (giving the entity a [`Body`]), applies changed colliders, and moves bodies whose entity's world
/// position changed since the last pull (a teleport: the body keeps its velocity unless the [`Velocity`] changed
/// too). [`PhysicsSync::pull`] writes kinematic and dynamic bodies' positions back to the
/// [`Transform2D`] (relative to the parent) and velocities to the `Velocity`, then sends the contacts. Changes to
/// colliders and velocities are found by tick: outside a [`Schedule`](super::Schedule), call
/// [`World::advance_tick`] before writing them.
///
/// ```
/// use brightkiln::collide::{BodyKind, Vec2, World as Physics};
/// use brightkiln::ecs::{Collider, Contact, EventCursor, PhysicsSync, Schedule, Transform2D, World};
/// use std::sync::{Arc, Mutex};
///
/// let mut physics = Physics::new(64.0).unwrap();
/// physics.set_gravity(Vec2::new(0.0, 600.0));
/// let physics = Arc::new(Mutex::new(physics));
/// let mut world = World::new();
/// let ground = world.spawn();
/// world.insert(ground, Transform2D::at(Vec2::new(0.0, 100.0)));
/// world.insert(ground, Collider::rect(BodyKind::Static, 200.0, 20.0));
/// let ball = world.spawn();
/// world.insert(ball, Transform2D::at(Vec2::new(0.0, 0.0)));
/// world.insert(ball, Collider::circle(BodyKind::Dynamic, 8.0));
///
/// let mut schedule = Schedule::new();
/// schedule.add("physics", PhysicsSync::new(physics.clone())).unwrap();
/// let mut cursor = EventCursor::new();
/// let mut hits = 0;
/// for _ in 0..120 {
///     schedule.run(&mut world, 1.0 / 60.0).unwrap();
///     hits += world.read_events::<Contact>(&mut cursor).iter().filter(|c| c.begin).count();
/// }
/// assert!(hits >= 1);
/// let y = world.get::<Transform2D>(ball).unwrap().pos.y;
/// assert!(y > 70.0 && y < 83.0); // resting on the ground (its top is at 90)
/// ```
pub struct PhysicsSync {
    physics: Arc<Mutex<crate::collide::World>>,
    // body id -> (entity, the entity's world position when the body was last placed or read)
    bodies: BTreeMap<u32, (Entity, Vec2)>,
    seen: u64,
}

impl PhysicsSync {
    /// A sync for this shared physics world.
    pub fn new(physics: Arc<Mutex<crate::collide::World>>) -> PhysicsSync {
        PhysicsSync { physics, bodies: BTreeMap::new(), seen: 0 }
    }

    /// The shared physics world.
    pub fn physics(&self) -> &Arc<Mutex<crate::collide::World>> {
        &self.physics
    }

    /// The entity whose body this is, if the sync made it.
    pub fn entity_of(&self, body: BodyId) -> Option<Entity> {
        self.bodies.get(&body.0).map(|b| b.0)
    }

    /// The ids of the bodies the sync made, smallest first, with their entities.
    pub fn bodies(&self) -> Vec<(BodyId, Entity)> {
        self.bodies.iter().map(|(&id, &(e, _))| (ShapeId(id), e)).collect()
    }

    fn body_of(&self, world: &World, e: Entity, physics: &crate::collide::World) -> Option<u32> {
        let id = world.get::<Body>(e)?.id;
        (self.bodies.get(&id).map(|b| b.0) == Some(e) && physics.contains(ShapeId(id))).then_some(id)
    }

    fn add_body(
        &mut self,
        world: &mut World,
        physics: &mut crate::collide::World,
        globals: &mut Globals,
        e: Entity,
        c: &Collider,
    ) {
        let pos = globals.get(world, e).unwrap_or_default().pos;
        let v = world.get::<Velocity>(e).map_or(Vec2::ZERO, |v| v.linear);
        match physics.add(&c.body_def(pos, v, e.to_bits())) {
            Ok(id) => {
                self.bodies.insert(id.0, (e, pos));
                world.insert(e, Body { id: id.0 });
            }
            Err(_) => {
                world.remove::<Body>(e);
            }
        }
    }

    /// Bring the bodies up to date with the world (see the [type docs](PhysicsSync)).
    pub fn push(&mut self, world: &mut World, physics: &mut crate::collide::World) {
        let made: Vec<(u32, Entity)> = self.bodies.iter().map(|(&id, &(e, _))| (id, e)).collect();
        for (id, e) in made {
            let linked = world.alive(e)
                && world.has::<Collider>(e)
                && world.get::<Body>(e).map(|b| b.id) == Some(id)
                && physics.contains(ShapeId(id));
            if !linked {
                physics.remove(ShapeId(id));
                self.bodies.remove(&id);
                if world.get::<Body>(e).map(|b| b.id) == Some(id) {
                    world.remove::<Body>(e);
                }
            }
        }
        let colliders: Vec<(Entity, Collider)> = world.query::<&Collider>().into_iter().map(|(e, c)| (e, *c)).collect();
        // Nothing here writes a Transform2D, so one cache serves the whole pass.
        let mut globals = Globals::new();
        for (e, c) in colliders {
            let Some(id) = self.body_of(world, e, physics) else {
                self.add_body(world, physics, &mut globals, e, &c);
                continue;
            };
            let bid = ShapeId(id);
            let seen = self.seen;
            if changed_after::<Collider>(world, e, seen) {
                if physics.kind(bid) != Some(c.kind) {
                    physics.remove(bid);
                    self.bodies.remove(&id);
                    self.add_body(world, physics, &mut globals, e, &c);
                    continue;
                }
                let pos = globals.get(world, e).unwrap_or_default().pos;
                self.bodies.insert(id, (e, pos));
                physics.set_shape(bid, c.shape_at(pos));
                physics.set_material(bid, c.restitution, c.friction);
                physics.set_gravity_scale(bid, c.gravity_scale);
                physics.set_layers(bid, c.layer, c.mask);
                physics.set_sensor(bid, c.sensor);
                if c.kind == BodyKind::Dynamic {
                    physics.set_mass(bid, c.body_mass());
                }
            } else {
                let pos = globals.get(world, e).unwrap_or_default().pos;
                if self.bodies.get(&id).is_some_and(|b| b.1 != pos) {
                    self.bodies.insert(id, (e, pos));
                    physics.set_position(bid, pos + c.anchor());
                }
            }
            if changed_after::<Velocity>(world, e, seen) {
                if let Some(v) = world.get::<Velocity>(e) {
                    physics.set_velocity(bid, v.linear);
                }
            }
        }
    }

    /// Step the physics world by `dt` seconds (see [`collide::World::step`](crate::collide::World::step)); returns
    /// the number of fixed steps run.
    pub fn step(&mut self, physics: &mut crate::collide::World, dt: f32) -> u32 {
        physics.step(dt)
    }

    /// Bring the world up to date with the bodies and send the contacts (see the [type docs](PhysicsSync)).
    pub fn pull(&mut self, world: &mut World, physics: &crate::collide::World) {
        let made: Vec<(u32, Entity)> = self.bodies.iter().map(|(&id, &(e, _))| (id, e)).collect();
        // A body's Transform2D written here drops its cached subtree; bodies stay in id order as before.
        let mut globals = Globals::new();
        for (id, e) in made {
            let bid = ShapeId(id);
            if matches!(physics.kind(bid), None | Some(BodyKind::Static)) || !world.alive(e) {
                continue;
            }
            let (Some(center), Some(c)) = (physics.position(bid), world.get::<Collider>(e).copied()) else {
                continue;
            };
            let gpos = center - c.anchor();
            let cur = globals.get(world, e).unwrap_or_default();
            if cur.pos != gpos {
                let pos = match world.parent(e) {
                    Some(p) => {
                        globals.get(world, p).unwrap_or_default().local_of(&GlobalTransform2D { pos: gpos, ..cur }).pos
                    }
                    None => gpos,
                };
                match world.get_mut::<Transform2D>(e) {
                    Some(mut t) => t.pos = pos,
                    None => {
                        world.insert(e, Transform2D::at(pos));
                    }
                }
                globals.forget(world, e);
                let now = globals.get(world, e).unwrap_or_default();
                if world.get::<GlobalTransform2D>(e).is_some_and(|g| !g.same_bits(&now)) {
                    world.insert(e, now);
                }
                self.bodies.insert(id, (e, now.pos));
            }
            if let (Some(v), Some(bv)) = (world.get::<Velocity>(e), physics.velocity(bid)) {
                if v.linear != bv {
                    if let Some(mut v) = world.get_mut::<Velocity>(e) {
                        v.linear = bv;
                    }
                }
            }
        }
        for ev in physics.events() {
            let a = self.bodies.get(&ev.a.0).map_or(Entity::default(), |b| b.0);
            let b = self.bodies.get(&ev.b.0).map_or(Entity::default(), |b| b.0);
            if !(a.is_none() && b.is_none()) {
                world.send_event(Contact { a, b, begin: ev.begin });
            }
        }
        self.seen = world.tick();
    }

    /// [`push`](Self::push), [`step`](Self::step), then [`pull`](Self::pull).
    pub fn update(&mut self, world: &mut World, physics: &mut crate::collide::World, dt: f32) {
        self.push(world, physics);
        self.step(physics, dt);
        self.pull(world, physics);
    }
}

impl System for PhysicsSync {
    fn run(&mut self, world: &mut World, ctx: &mut SystemCtx) {
        let shared = self.physics.clone();
        let mut physics = lock(&shared);
        self.update(world, &mut physics, ctx.dt);
    }
}

/// Plays [`SpriteAnim`]s: holds the clips by name and, each step, advances every playing one and sets the entity's
/// [`Sprite::frame`]. A looping clip's time wraps to stay within its length.
///
/// ```
/// use brightkiln::anim::{Animation, Playback};
/// use brightkiln::ecs::{AnimFinished, AnimSync, EventCursor, Sprite, SpriteAnim, World};
///
/// let mut anims = AnimSync::new();
/// anims.add_clip("pop", Animation::new(&[4, 5, 6], 0.1, Playback::Once).unwrap());
/// let mut world = World::new();
/// let e = world.spawn();
/// world.insert(e, Sprite::new(1));
/// world.insert(e, SpriteAnim::new("pop"));
/// let mut cursor = EventCursor::new();
/// anims.update(&mut world, 0.15);
/// assert_eq!(world.get::<Sprite>(e).unwrap().frame, 5);
/// anims.update(&mut world, 0.2);
/// assert_eq!(world.get::<Sprite>(e).unwrap().frame, 6);
/// assert!(!world.get::<SpriteAnim>(e).unwrap().playing);
/// assert_eq!(world.read_events::<AnimFinished>(&mut cursor).len(), 1);
/// ```
#[derive(Debug, Default)]
pub struct AnimSync {
    clips: BTreeMap<String, Animation>,
}

impl AnimSync {
    /// No clips.
    pub fn new() -> AnimSync {
        AnimSync::default()
    }

    /// Add or replace the clip named `name` (its own time is not used).
    pub fn add_clip(&mut self, name: &str, clip: Animation) {
        self.clips.insert(name.to_string(), clip);
    }

    /// Take out the clip named `name`.
    pub fn remove_clip(&mut self, name: &str) -> Option<Animation> {
        self.clips.remove(name)
    }

    /// The clip named `name`.
    pub fn clip(&self, name: &str) -> Option<&Animation> {
        self.clips.get(name)
    }

    /// The clip names in order.
    pub fn clip_names(&self) -> Vec<&str> {
        self.clips.keys().map(|s| s.as_str()).collect()
    }

    /// Advance every [`SpriteAnim`] whose clip exists by `dt` seconds (not a finite number counts as 0).
    pub fn update(&mut self, world: &mut World, dt: f32) {
        let dt = if dt.is_finite() { dt } else { 0.0 };
        let anims: Vec<(Entity, SpriteAnim)> =
            world.query::<&SpriteAnim>().into_iter().map(|(e, a)| (e, a.clone())).collect();
        for (e, a) in anims {
            let Some(clip) = self.clips.get_mut(&a.clip) else {
                continue;
            };
            let mut time = a.time;
            let mut playing = a.playing;
            if playing {
                time += dt * a.speed;
                if time.is_nan() || time < 0.0 {
                    time = 0.0;
                }
                let d = clip.duration() as f32;
                if clip.playback() == Playback::Loop && d > 0.0 && time >= d {
                    time = (time - d * (time / d).floor()).max(0.0);
                }
            }
            clip.set_time(time as f64);
            let finished = playing && clip.playback() == Playback::Once && clip.is_finished();
            if finished {
                playing = false;
            }
            let frame = clip.frame();
            if time.to_bits() != a.time.to_bits() || playing != a.playing {
                if let Some(mut s) = world.get_mut::<SpriteAnim>(e) {
                    s.time = time;
                    s.playing = playing;
                }
            }
            if world.get::<Sprite>(e).is_some_and(|s| s.frame != frame) {
                if let Some(mut s) = world.get_mut::<Sprite>(e) {
                    s.frame = frame;
                }
            }
            if finished {
                world.send_event(AnimFinished { entity: e });
            }
        }
    }
}

impl System for AnimSync {
    fn run(&mut self, world: &mut World, ctx: &mut SystemCtx) {
        self.update(world, ctx.dt);
    }
}

/// Keeps a shared [`ParticleSet`]'s emitters in step with [`Emitter`] components: makes an emitter from the named
/// preset for each component without one, moves it with the entity, stops or removes it when the entity or the
/// component goes, then updates the set. As a [`System`] it locks the set.
///
/// ```
/// use brightkiln::collide::Vec2;
/// use brightkiln::ecs::{Emitter, EmitterSync, Transform2D, World};
/// use brightkiln::particles::{EmitterConfig, ParticleSet};
/// use std::sync::{Arc, Mutex};
///
/// let set = Arc::new(Mutex::new(ParticleSet::new(7)));
/// let mut sync = EmitterSync::new(set.clone());
/// sync.add_preset("smoke", EmitterConfig::default()).unwrap();
/// let mut world = World::new();
/// let chimney = world.spawn();
/// world.insert(chimney, Transform2D::at(Vec2::new(40.0, 10.0)));
/// world.insert(chimney, Emitter::new("smoke"));
/// for _ in 0..30 {
///     sync.update(&mut world, &mut set.lock().unwrap(), 1.0 / 60.0);
/// }
/// let id = world.get::<Emitter>(chimney).unwrap().id;
/// assert_eq!(set.lock().unwrap().get(id).unwrap().position(), Vec2::new(40.0, 10.0));
/// assert!(set.lock().unwrap().particle_count() > 0);
/// ```
pub struct EmitterSync {
    set: Arc<Mutex<ParticleSet>>,
    presets: BTreeMap<String, EmitterConfig>,
    owners: BTreeMap<u32, (Entity, bool)>,
}

impl EmitterSync {
    /// A sync for this shared set, without presets.
    pub fn new(set: Arc<Mutex<ParticleSet>>) -> EmitterSync {
        EmitterSync { set, presets: BTreeMap::new(), owners: BTreeMap::new() }
    }

    /// The shared particle set.
    pub fn particles(&self) -> &Arc<Mutex<ParticleSet>> {
        &self.set
    }

    /// Add or replace the preset named `name`; an invalid config is refused.
    pub fn add_preset(&mut self, name: &str, config: EmitterConfig) -> Result<(), ParticleError> {
        config.validate()?;
        self.presets.insert(name.to_string(), config);
        Ok(())
    }

    /// Take out the preset named `name` (emitters made from it carry on).
    pub fn remove_preset(&mut self, name: &str) -> Option<EmitterConfig> {
        self.presets.remove(name)
    }

    /// The preset named `name`.
    pub fn preset(&self, name: &str) -> Option<&EmitterConfig> {
        self.presets.get(name)
    }

    /// The preset names in order.
    pub fn preset_names(&self) -> Vec<&str> {
        self.presets.keys().map(|s| s.as_str()).collect()
    }

    /// The entity whose emitter this is, if the sync made it for an entity that still has it.
    pub fn entity_of(&self, emitter: u32) -> Option<Entity> {
        self.owners.get(&emitter).map(|o| o.0)
    }

    /// Bring the emitters up to date with the world, then update the set by `dt` seconds.
    pub fn update(&mut self, world: &mut World, set: &mut ParticleSet, dt: f32) {
        let owned: Vec<(u32, Entity, bool)> = self.owners.iter().map(|(&id, &(e, l))| (id, e, l)).collect();
        for (id, e, linger) in owned {
            if world.alive(e) && world.get::<Emitter>(e).map(|m| m.id) == Some(id) {
                continue;
            }
            if linger {
                if let Some(em) = set.get_mut(id) {
                    em.stop();
                }
            } else {
                set.remove(id);
            }
            self.owners.remove(&id);
        }
        let emitters: Vec<(Entity, Emitter)> =
            world.query::<&Emitter>().into_iter().map(|(e, m)| (e, m.clone())).collect();
        // Nothing here writes a Transform2D, so one cache serves the whole pass.
        let mut globals = Globals::new();
        for (e, m) in emitters {
            let g = globals.get(world, e).unwrap_or_default();
            let (pos, angle) =
                if m.follow_angle { (g.apply(m.offset), Some(g.angle)) } else { (g.pos + m.offset, None) };
            let linked = m.id != 0 && self.owners.get(&m.id).map(|o| o.0) == Some(e);
            if linked {
                self.owners.insert(m.id, (e, m.linger));
                if let Some(em) = set.get_mut(m.id) {
                    if em.position() != pos {
                        let _ = em.set_position(pos);
                    }
                    if let Some(a) = angle.filter(|&a| a != em.angle()) {
                        let _ = em.set_angle(a);
                    }
                }
                continue;
            }
            let Some(config) = self.presets.get(&m.preset).copied() else {
                continue;
            };
            let Ok(id) = set.spawn(config, pos) else {
                continue;
            };
            if let Some(a) = angle {
                if let Some(em) = set.get_mut(id) {
                    let _ = em.set_angle(a);
                }
            }
            self.owners.insert(id, (e, m.linger));
            if let Some(mut c) = world.get_mut::<Emitter>(e) {
                c.id = id;
            }
        }
        set.update(dt);
    }
}

impl System for EmitterSync {
    fn run(&mut self, world: &mut World, ctx: &mut SystemCtx) {
        let shared = self.set.clone();
        let mut set = lock(&shared);
        self.update(world, &mut set, ctx.dt);
    }
}

/// Points a shared [`Camera2D`] at the entity with the winning [`CameraFollow`] (see there), then updates the
/// camera. When none is active any more, the camera stops following (a target set by the app with no follower is
/// left alone).
///
/// ```
/// use brightkiln::camera::Camera2D;
/// use brightkiln::collide::Vec2;
/// use brightkiln::ecs::{CameraFollow, CameraSync, Transform2D, World};
/// use brightkiln::Rect;
/// use std::sync::{Arc, Mutex};
///
/// let camera = Arc::new(Mutex::new(Camera2D::new(Rect { x: 0, y: 0, w: 320, h: 180 }).unwrap()));
/// let mut sync = CameraSync::new(camera.clone());
/// let mut world = World::new();
/// let hero = world.spawn();
/// world.insert(hero, Transform2D::at(Vec2::new(500.0, 40.0)));
/// world.insert(hero, CameraFollow::default());
/// assert_eq!(sync.update(&mut world, &mut camera.lock().unwrap(), 1.0 / 60.0), Some(hero));
/// assert_eq!(camera.lock().unwrap().center(), Vec2::new(500.0, 40.0));
/// ```
pub struct CameraSync {
    camera: Arc<Mutex<Camera2D>>,
    following: bool,
}

impl CameraSync {
    /// A sync for this shared camera.
    pub fn new(camera: Arc<Mutex<Camera2D>>) -> CameraSync {
        CameraSync { camera, following: false }
    }

    /// The shared camera.
    pub fn camera(&self) -> &Arc<Mutex<Camera2D>> {
        &self.camera
    }

    /// The entity the camera should follow now, if any.
    pub fn target(world: &World) -> Option<Entity> {
        let mut best: Option<(Entity, i32)> = None;
        for (e, f) in world.query::<&CameraFollow>() {
            if f.active && best.is_none_or(|(_, p)| f.priority > p) {
                best = Some((e, f.priority));
            }
        }
        best.map(|b| b.0)
    }

    /// Follow the target (or stop following), update the camera by `dt` seconds, and return the target.
    pub fn update(&mut self, world: &mut World, camera: &mut Camera2D, dt: f32) -> Option<Entity> {
        let target = CameraSync::target(world);
        match target {
            Some(e) => {
                let offset = world.get::<CameraFollow>(e).map_or(Vec2::ZERO, |f| f.offset);
                self.following = camera.follow(global_of(world, e).pos + offset).is_ok();
            }
            None if self.following => {
                camera.unfollow();
                self.following = false;
            }
            None => {}
        }
        camera.update(dt);
        target
    }
}

impl System for CameraSync {
    fn run(&mut self, world: &mut World, ctx: &mut SystemCtx) {
        let shared = self.camera.clone();
        let mut camera = lock(&shared);
        self.update(world, &mut camera, ctx.dt);
    }
}
