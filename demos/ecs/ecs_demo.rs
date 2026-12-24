//! ECS demo: a small arena game whose every object is an entity in an `ecs::World`.
//!
//!     cargo run --release --example ecs_demo                          # software window, callback loop
//!     cargo run --release --example ecs_demo -- --poll                # game-style polling loop instead
//!     cargo run --release --features gpu --example ecs_demo -- --gpu  # GPU window (either loop)
//!
//! Fly the ship with the arrows, WASD or the left stick; Space, X or the bottom face button fires. Collect the coins and
//! shoot the drones (three hits each). A drone carries a spinning ring of two pods: destroying it normally takes the ring
//! and pods with it, but while C (or the left face button) is held the pods are set free and keep turning where they
//! were. F5 saves the world as text, F9 loads it back, R (or the top face button) starts again, Esc quits. `--save PATH`
//! picks the save file (default: ecs_demo_world.txt in the temp directory); `--frames N` quits after N frames;
//! `--log-stalls` prints any long pause; `--out FOLDER` opens no window: it plays ecs_demo.txt, a script of keys, and
//! writes pictures, a log and the world it saved.
//!
//! How it is built (see the tutorial's chapter on entities and systems):
//!
//! - Everything is an entity: the walls, the ship, the drones with their ring and pods (a three-level hierarchy, each
//!   with a `Transform2D` relative to its parent), coins, bullets, explosions, and one "game" entity holding the `Score`.
//!   So the world text holds the whole game: saving and loading needs nothing else. The game keeps no entity ids of its
//!   own; it finds things with queries.
//! - The demo's own components (`bk_component!`): `Ship`, `Health` (with an enum team), `Patrol`, `Bullet`, `Lifetime`,
//!   `Flash`, `Pickup`, `Wall` (a colour) and `Score`; and one event, `Collected`.
//! - One [`Schedule`] runs every 1/60 s tick: steer, patrol and fire (input to `Velocity`; bullets spawned through
//!   `Commands`), `integrate_velocity` (bullets and the rings' spin), the physics sync (bodies from the `Collider`
//!   components; contacts come back as `Contact` events), transform propagation, then hits (bullets against drones,
//!   `Contact` events for coins and bumps), deaths (`Commands`: an explosion entity, then a recursive or keep-children
//!   destroy), lifetime, flash (a `changed` query on `Health`), sparkle (an `added` query on `Pickup` gives each new coin
//!   an emitter), score (reads `Collected`), waves (new coins and drones through `Commands`), the animation sync, cleanup
//!   (`AnimFinished` destroys the finished explosions), the emitter sync and the camera sync (the ship's `CameraFollow`).
//! - A system is a function of the world and its [`SystemCtx`]; what a system needs from outside the world (the keys held,
//!   the lines to say) is shared with it through an `Arc<Mutex<...>>`, as the syncs share the camera and the particles.
//! - Drawing: walls as rectangles, the particles, then `ecs::draw_sprites` with `ecs::sprite_draws` through the camera, on a
//!   surface or a GPU canvas. The sprite sheets are drawn in code.

#[path = "../common/demo_common.rs"]
mod demo_common;

use brightkiln::actions::Actions;
use brightkiln::collide::{self, Aabb, BodyKind, Vec2};
use brightkiln::ecs::{self, AnimFinished, AnimSync, CameraFollow, CameraSync, Collider, Contact, Emitter};
use brightkiln::ecs::{EmitterSync, Entity, FieldKind, FieldType, GlobalTransform2D, Name, PhysicsSync, Query};
use brightkiln::ecs::{Schedule, Sprite, SpriteAnim, SystemCtx, Transform2D, Value, Velocity, World};
use brightkiln::gamepad::Gamepads;
use brightkiln::particles::{EmitterConfig, ParticleSet, ParticleShape};
use brightkiln::{bk_component, Animation, BlendMode, Camera2D, Color, Font, InputEvent, Playback, Rect, SpriteSheet};
use brightkiln::{Surface, WindowOptions, BK_EV_QUIT};
use demo_common::{
    beside, cut, finish, length, on_target, play, rect, rgb, rgba, run_game, Golden, Lines, Options, Picture, Result,
    Target,
};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const W: i32 = 960;
const H: i32 = 600;
const HUD: i32 = 40;
const VIEWPORT: Rect = rect(0, HUD, W, H - HUD);
const STEP: f64 = 1.0 / 60.0;
const ARENA_W: f64 = 1400.0;
const ARENA_H: f64 = 900.0;
const WALL: f64 = 24.0;
const START: P = (ARENA_W / 2.0, ARENA_H - 120.0);
const SHIP_SPEED: f64 = 230.0;
const BULLET_SPEED: f64 = 560.0;
const BULLET_LIFE: f32 = 0.9;
/// Ticks between two shots.
const FIRE_EVERY: i32 = 9;
const SHIP_HP: i32 = 5;
const DRONE_HP: i32 = 3;
const DRONES: usize = 4;
const COINS: usize = 6;
// Collision layers.
const LEVEL: u32 = 1;
const HERO: u32 = 2;
const DRONE: u32 = 4;
const PICKUPS: u32 = 8;
// Image keys of the Sprite components.
const SHIP_IMAGE: u32 = 1;
const DRONE_IMAGE: u32 = 2;
const POD_IMAGE: u32 = 3;
const COIN_IMAGE: u32 = 4;
const BULLET_IMAGE: u32 = 5;
const BOOM_IMAGE: u32 = 6;
const WHITE: Color = rgb(255, 255, 255);

type P = (f64, f64);
const WAYPOINTS: [P; 6] =
    [(300.0, 220.0), (1100.0, 200.0), (1150.0, 700.0), (700.0, 450.0), (250.0, 680.0), (700.0, 160.0)];
/// The walls, x, y, width and height: four around the arena, three inside.
const WALLS: [[f64; 4]; 7] = [
    [0.0, 0.0, ARENA_W, WALL],
    [0.0, ARENA_H - WALL, ARENA_W, WALL],
    [0.0, 0.0, WALL, ARENA_H],
    [ARENA_W - WALL, 0.0, WALL, ARENA_H],
    [560.0, 330.0, 280.0, 40.0],
    [300.0, 520.0, 40.0, 200.0],
    [1000.0, 420.0, 40.0, 220.0],
];
const COIN_SPOTS: [P; 8] = [
    (180.0, 120.0),
    (420.0, 420.0),
    (900.0, 120.0),
    (1250.0, 300.0),
    (1240.0, 800.0),
    (620.0, 780.0),
    (900.0, 560.0),
    (160.0, 820.0),
];

const DEFAULTS: &str = "\
axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down
button fire = key space, key x, pad south
button detach = key c, pad west
button save = key f5
button load = key f9
button reset = key r, pad north
button quit = key escape
";

const SPARKLE: &str = "brightkiln particles 1
rate 6
life 0.4 0.8
speed 10 30
spread 360
size_start 3
size_end 1
colors fff8b4ff ffd23c00
";
const BOOM_SPARKS: &str = "brightkiln particles 1
rate 0
burst 50
duration 0.05
life 0.3 0.7
speed 60 240
spread 360
drag 2
size_start 3 5
size_end 1
colors fffac8ff ffc83cff ff501400
";

// ---- the demo's own components

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Team {
    #[default]
    Player,
    Drone,
}

impl FieldType for Team {
    fn kind() -> FieldKind {
        FieldKind::Enum(vec!["player".into(), "drone".into()])
    }

    fn to_value(&self) -> Value {
        Value::Enum(*self as u32)
    }

    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Enum(0) => Some(Team::Player),
            Value::Enum(1) => Some(Team::Drone),
            _ => None,
        }
    }
}

bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Ship { facing: Vec2, cooldown: i32 }
}

bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Health { hp: i32, team: Team }
}

bk_component! {
    /// A drone's way round the waypoints: the one it flies to, and its speed.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Patrol { leg: i32, speed: f32 }
}

bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Bullet { damage: i32 }
}

bk_component! {
    /// Destroyed when its seconds are up.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Lifetime { left: f32 }
}

bk_component! {
    /// Tinted red for so many ticks more.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Flash { left: i32 }
}

bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Pickup { value: i32 }
}

bk_component! {
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Wall { color: Color }
}

impl Default for Wall {
    fn default() -> Wall {
        Wall { color: rgba(0, 0, 0, 0) }
    }
}

bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Score { points: i32, coins: i32, wave: i32, kills: i32 }
}

bk_component! {
    /// An event: the ship took a coin.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Collected { entity: Entity, value: i32 }
}

// ---- small helpers

type Shared<T> = Arc<Mutex<T>>;

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn v(p: P) -> Vec2 {
    Vec2::new(p.0 as f32, p.1 as f32)
}

fn p(v: Vec2) -> P {
    (f64::from(v.x), f64::from(v.y))
}

/// The entities with a component.
fn with<T: ecs::Component>(world: &World) -> Vec<Entity> {
    world.component_id::<T>().map_or(Vec::new(), |id| world.query_entities(&Query::new().with(id)))
}

/// Where an entity shows.
fn place(world: &World, e: Entity) -> P {
    world.get::<GlobalTransform2D>(e).map_or((0.0, 0.0), |t| p(t.pos))
}

/// Changes a component the entity has.
fn change<T: ecs::Component>(world: &mut World, e: Entity, f: impl FnOnce(&mut T)) {
    if let Some(mut c) = world.get_mut::<T>(e) {
        f(&mut c);
    }
}

fn change_score(world: &mut World, f: impl FnOnce(&mut Score)) {
    if let Some(&e) = with::<Score>(world).first() {
        change(world, e, f);
    }
}

fn score_of(world: &World) -> Score {
    with::<Score>(world).first().and_then(|&e| world.get::<Score>(e)).copied().unwrap_or_default()
}

/// The ship where it starts, facing up.
fn start_place() -> Transform2D {
    Transform2D { angle: -90.0, ..Transform2D::at(v(START)) }
}

// ---- the systems: each is a function of the world and its context

/// What the player holds down.
#[derive(Clone, Copy, Default)]
struct Held {
    x: f64,
    y: f64,
    fire: bool,
    detach: bool,
}

fn steer(world: &mut World, held: Held) {
    let n = length(held.x, held.y);
    let moving = n > 0.01;
    let speed = if moving { (held.x / n * SHIP_SPEED, held.y / n * SHIP_SPEED) } else { (0.0, 0.0) };
    for e in with::<Ship>(world) {
        if moving {
            change::<Ship>(world, e, |s| s.facing = v((held.x / n, held.y / n)));
            change::<Transform2D>(world, e, |t| {
                *t = Transform2D { angle: (held.y.atan2(held.x) * (180.0 / PI)) as f32, ..Transform2D::at(t.pos) };
            });
        }
        // Only when it differs: a write sets the body's velocity, which it otherwise keeps from what it bumped into.
        if world.get::<Velocity>(e).is_some_and(|now| p(now.linear) != speed) {
            change::<Velocity>(world, e, |now| now.linear = v(speed));
        }
        change::<SpriteAnim>(world, e, |a| a.speed = if moving { 1.0 } else { 0.0 });
    }
}

fn patrol(world: &mut World, _: &mut SystemCtx) {
    for e in with::<Patrol>(world) {
        let Some(&Patrol { leg, speed }) = world.get::<Patrol>(e) else { continue };
        let target = WAYPOINTS[leg as usize % WAYPOINTS.len()];
        let (x, y) = world.get::<Transform2D>(e).map_or((0.0, 0.0), |t| p(t.pos));
        let (dx, dy) = (target.0 - x, target.1 - y);
        let d = length(dx, dy);
        if d < 24.0 {
            change::<Patrol>(world, e, |p| p.leg += 1);
        } else {
            let speed = f64::from(speed);
            change::<Velocity>(world, e, |now| now.linear = v((dx / d * speed, dy / d * speed)));
        }
    }
}

fn fire(world: &mut World, ctx: &mut SystemCtx, held: Held) {
    for e in with::<Ship>(world) {
        let Some(&ship) = world.get::<Ship>(e) else { continue };
        if ship.cooldown > 0 {
            change::<Ship>(world, e, |s| s.cooldown -= 1);
        } else if held.fire {
            change::<Ship>(world, e, |s| s.cooldown = FIRE_EVERY);
            let ((fx, fy), (x, y)) = (p(ship.facing), world.get::<Transform2D>(e).map_or(START, |t| p(t.pos)));
            let b = ctx.commands.spawn();
            ctx.commands.insert(b, Name::new("bullet"));
            ctx.commands.insert(b, Transform2D::at(v((x + fx * 16.0, y + fy * 16.0))));
            let linear = v((fx * BULLET_SPEED, fy * BULLET_SPEED));
            ctx.commands.insert(b, Velocity { linear, ..Velocity::default() });
            ctx.commands.insert(b, Sprite { pivot: Vec2::new(3.0, 3.0), z: 2, ..Sprite::new(BULLET_IMAGE) });
            ctx.commands.insert(b, Bullet { damage: 1 });
            ctx.commands.insert(b, Lifetime { left: BULLET_LIFE });
        }
    }
}

fn hits(world: &mut World, ctx: &mut SystemCtx) {
    let drones: Vec<(Entity, P)> = with::<Patrol>(world).into_iter().map(|d| (d, place(world, d))).collect();
    for b in with::<Bullet>(world) {
        let (x, y) = place(world, b);
        if !(WALL < x && x < ARENA_W - WALL && WALL < y && y < ARENA_H - WALL) {
            ctx.commands.destroy(b);
            continue;
        }
        if let Some(&(drone, _)) = drones.iter().find(|(_, at)| length(x - at.0, y - at.1) < 16.0) {
            let damage = world.get::<Bullet>(b).map_or(0, |b| b.damage);
            change::<Health>(world, drone, |h| h.hp -= damage);
            ctx.commands.destroy(b);
        }
    }
    let mut taken = BTreeSet::new();
    let contacts: Vec<Contact> = ctx.read::<Contact>(world).into_iter().copied().filter(|c| c.begin).collect();
    for c in contacts {
        for (me, other) in [(c.a, c.b), (c.b, c.a)] {
            if !(world.alive(me) && world.alive(other) && world.has::<Ship>(me)) {
                continue;
            }
            let value = world.get::<Pickup>(other).map(|p| p.value);
            if let Some(value) = value.filter(|_| !taken.contains(&other)) {
                taken.insert(other);
                ctx.commands.send_event(Collected { entity: other, value });
                ctx.commands.destroy(other);
            } else if world.has::<Patrol>(other) {
                change::<Health>(world, me, |h| h.hp -= 1);
            }
        }
    }
}

fn deaths(world: &mut World, ctx: &mut SystemCtx, held: Held) {
    for e in with::<Health>(world) {
        let Some(&Health { team, .. }) = world.get::<Health>(e).filter(|h| h.hp <= 0) else { continue };
        if team == Team::Player {
            change::<Health>(world, e, |h| h.hp = SHIP_HP);
            change::<Transform2D>(world, e, |t| *t = start_place());
            change::<Ship>(world, e, |s| s.facing = Vec2::new(0.0, -1.0));
            change_score(world, |s| s.points /= 2);
            continue;
        }
        let boom = ctx.commands.spawn();
        ctx.commands.insert(boom, Name::new("boom"));
        ctx.commands.insert(boom, Transform2D::at(v(place(world, e))));
        ctx.commands.insert(boom, Sprite { pivot: Vec2::new(16.0, 16.0), z: 4, ..Sprite::new(BOOM_IMAGE) });
        ctx.commands.insert(boom, SpriteAnim::new("boom"));
        ctx.commands.insert(boom, Emitter::new("boom"));
        if held.detach {
            ctx.commands.destroy_keep_children(e); // the ring (and its pods) become a root where they were
        } else {
            ctx.commands.destroy(e); // recursive: the ring and pods go too
        }
        change_score(world, |s| s.kills += 1);
    }
}

fn lifetime(world: &mut World, ctx: &mut SystemCtx) {
    for e in with::<Lifetime>(world) {
        let left = world.get::<Lifetime>(e).map_or(0.0, |l| f64::from(l.left)) - f64::from(ctx.dt);
        if left <= 0.0 {
            ctx.commands.destroy(e);
        } else {
            change::<Lifetime>(world, e, |l| l.left = left as f32);
        }
    }
}

fn flash(world: &mut World, ctx: &mut SystemCtx) {
    let ids = world.component_id::<Health>().zip(world.component_id::<Sprite>());
    if let Some((health, sprite)) = ids.filter(|_| ctx.last_run > 0) {
        // (on a schedule's first run everything counts as changed)
        let hurt = Query::new().with(health).with(sprite).changed(health, ctx.last_run);
        for e in world.query_entities(&hurt) {
            world.insert(e, Flash { left: 8 });
            change::<Sprite>(world, e, |s| s.tint = rgb(255, 90, 90));
        }
    }
    for e in with::<Flash>(world) {
        let left = world.get::<Flash>(e).map_or(0, |f| f.left) - 1;
        if left > 0 {
            change::<Flash>(world, e, |f| f.left = left);
        } else {
            world.remove::<Flash>(e);
            change::<Sprite>(world, e, |s| s.tint = WHITE);
        }
    }
}

fn sparkle(world: &mut World, ctx: &mut SystemCtx) {
    let ids = world.component_id::<Pickup>().zip(world.component_id::<Emitter>());
    let Some((pickup, emitter)) = ids else { return };
    let new = Query::new().with(pickup).without(emitter).added(pickup, ctx.last_run);
    for e in world.query_entities(&new) {
        world.insert(e, Emitter::new("sparkle"));
    }
}

fn score(world: &mut World, ctx: &mut SystemCtx) {
    let taken: Vec<i32> = ctx.read::<Collected>(world).iter().map(|c| c.value).collect();
    for value in taken {
        change_score(world, |s| {
            s.points += value;
            s.coins += 1;
        });
    }
}

fn waves(world: &mut World, ctx: &mut SystemCtx, news: &Mutex<Vec<String>>) {
    let now = score_of(world);
    if with::<Pickup>(world).is_empty() {
        for i in 0..COINS {
            let at = COIN_SPOTS[(i + now.coins as usize) % COIN_SPOTS.len()];
            let c = ctx.commands.spawn();
            ctx.commands.insert(c, Name::new(&format!("coin{}", i + 1)));
            ctx.commands.insert(c, Transform2D::at(v(at)));
            let body = Collider::circle(BodyKind::Static, 9.0);
            ctx.commands.insert(c, Collider { sensor: true, layer: PICKUPS, mask: HERO, ..body });
            ctx.commands.insert(c, Sprite { pivot: Vec2::new(8.0, 8.0), z: 1, ..Sprite::new(COIN_IMAGE) });
            ctx.commands.insert(c, SpriteAnim { time: (0.03 * i as f64) as f32, ..SpriteAnim::new("spin") });
            ctx.commands.insert(c, Pickup { value: 10 });
        }
    }
    if with::<Patrol>(world).is_empty() {
        let wave = now.wave + 1;
        change_score(world, |s| s.wave = wave);
        for i in 0..DRONES {
            spawn_drone(ctx, i, wave);
        }
        lock(news).push(format!("wave {wave}"));
    }
}

/// Drone `i` of a wave with its ring of two pods, through the system's commands.
fn spawn_drone(ctx: &mut SystemCtx, i: usize, wave: i32) {
    let first = i * 2 + wave as usize;
    let d = ctx.commands.spawn();
    ctx.commands.insert(d, Name::new(&format!("drone{}", i + 1)));
    ctx.commands.insert(d, Transform2D::at(v(WAYPOINTS[first % WAYPOINTS.len()])));
    ctx.commands.insert(d, Velocity::default());
    let body = Collider::circle(BodyKind::Dynamic, 13.0);
    ctx.commands.insert(d, Collider { layer: DRONE, mask: LEVEL | HERO | DRONE, restitution: 0.5, ..body });
    ctx.commands.insert(d, Sprite { pivot: Vec2::new(14.0, 14.0), z: 2, ..Sprite::new(DRONE_IMAGE) });
    ctx.commands.insert(d, Health { hp: DRONE_HP, team: Team::Drone });
    let speed = 70.0 + 15.0 * i as f32 + 10.0 * wave as f32;
    ctx.commands.insert(d, Patrol { leg: first as i32 + 1, speed });
    let ring = ctx.commands.spawn();
    ctx.commands.insert(ring, Name::new("ring"));
    ctx.commands.insert(ring, Transform2D::default());
    let angular = if i.is_multiple_of(2) { 120.0 } else { -120.0 };
    ctx.commands.insert(ring, Velocity { angular, ..Velocity::default() });
    ctx.commands.set_parent(ring, Some(d), usize::MAX);
    for side in [-1.0, 1.0] {
        let pod = ctx.commands.spawn();
        ctx.commands.insert(pod, Name::new("pod"));
        ctx.commands.insert(pod, Transform2D::at(Vec2::new(22.0 * side, 0.0)));
        ctx.commands.insert(pod, Sprite { pivot: Vec2::new(5.0, 5.0), z: 2, ..Sprite::new(POD_IMAGE) });
        ctx.commands.set_parent(pod, Some(ring), usize::MAX);
    }
}

fn cleanup(world: &mut World, ctx: &mut SystemCtx) {
    let finished: Vec<Entity> = ctx.read::<AnimFinished>(world).iter().map(|a| a.entity).collect();
    for e in finished {
        if world.alive(e) && world.has::<Emitter>(e) {
            ctx.commands.destroy(e); // the explosions
        }
    }
}

// ---- the pictures

/// The sprite pictures, drawn in code, with how each is cut into frames (if it is).
fn sheets() -> Vec<(u32, Surface, Option<SpriteSheet>)> {
    let mut ship = Surface::new(48, 24);
    for f in 0..2 {
        let x = f * 24;
        ship.polygon(&[(x + 22, 12), (x + 3, 3), (x + 7, 12), (x + 3, 21)], rgb(240, 170, 60));
        ship.rect(rect(x + 12, 10, 5, 4), rgb(255, 240, 200));
        if f == 1 {
            ship.rect(rect(x, 10, 4, 4), rgb(255, 110, 50)); // the thrust frame
        }
    }
    let mut drone = Surface::new(28, 28);
    drone.circle(14, 14, 12, rgb(200, 80, 110));
    drone.circle(14, 14, 5, rgb(40, 20, 30));
    let mut pod = Surface::new(10, 10);
    pod.rect(rect(1, 1, 8, 8), rgb(120, 200, 230));
    let mut coin = Surface::new(64, 16);
    for (f, w) in (0..).zip([7, 5, 2, 5]) {
        coin.rect(rect(f * 16 + 8 - w, 1, 2 * w, 14), rgb(255, 210, 70));
        coin.rect(rect(f * 16 + 8 - w / 2, 3, (w / 2).max(1), 4), rgb(255, 245, 180));
    }
    let mut bullet = Surface::new(6, 6);
    bullet.fill(rgb(255, 255, 200));
    let mut boom = Surface::new(128, 32);
    for f in 0..4_u8 {
        let c = rgba(255, 200 - 40 * f, 80, 255 - 50 * f);
        boom.circle(i32::from(f) * 32 + 16, 16, 6 + 3 * i32::from(f), c);
    }
    vec![
        (SHIP_IMAGE, ship, SpriteSheet::grid(48, 24, 24, 24)),
        (DRONE_IMAGE, drone, None),
        (POD_IMAGE, pod, None),
        (COIN_IMAGE, coin, SpriteSheet::grid(64, 16, 16, 16)),
        (BULLET_IMAGE, bullet, None),
        (BOOM_IMAGE, boom, SpriteSheet::grid(128, 32, 32, 32)),
    ]
}

/// Everything but the window: the world, its schedule and what the syncs drive, the input.
struct Game {
    ctl: Actions,
    pads: Option<Gamepads>,
    font: Font,
    save_path: PathBuf,
    lines: Lines,
    running: bool,
    acc: f64,
    ticks: u64,
    /// What the systems need from outside the world: the keys held, and what they want said.
    held: Shared<Held>,
    news: Shared<Vec<String>>,
    world: World,
    schedule: Schedule,
    particles: Shared<ParticleSet>,
    camera: Shared<Camera2D>,
    /// The pictures made for the kind of target drawn on, by image key.
    looks: BTreeMap<u32, (Picture, Option<SpriteSheet>)>,
}

impl Game {
    fn new(save_path: PathBuf, pads: Option<Gamepads>) -> Result<Game> {
        let mut ctl = Actions::new();
        ctl.load(DEFAULTS)?;
        let mut world = World::new();
        world.register::<Ship>()?;
        world.register::<Health>()?;
        world.register::<Patrol>()?;
        world.register::<Bullet>()?;
        world.register::<Lifetime>()?;
        world.register::<Flash>()?;
        world.register::<Pickup>()?;
        world.register::<Wall>()?;
        world.register::<Score>()?;
        world.register_event::<Collected>()?;
        let mut game = Game {
            ctl,
            pads,
            font: Font::builtin(),
            save_path,
            lines: Lines::default(),
            running: true,
            acc: 0.0,
            ticks: 0,
            held: Shared::default(),
            news: Shared::default(),
            world,
            schedule: Schedule::new(),
            particles: Arc::new(Mutex::new(ParticleSet::new(0))),
            camera: Arc::new(Mutex::new(Camera2D::new(VIEWPORT)?)),
            looks: BTreeMap::new(),
        };
        game.reset()?;
        Ok(game)
    }

    // ---- setting up

    /// A fresh physics world, particle set, camera, syncs and schedule (on start, reset and load).
    fn build_syncs(&mut self) -> Result<()> {
        let mut physics = collide::World::new(64.0)?;
        physics.set_gravity(Vec2::ZERO);
        let mut camera = Camera2D::new(VIEWPORT)?;
        camera.set_bounds(Some(Aabb { min: Vec2::ZERO, max: v((ARENA_W, ARENA_H)) }))?;
        self.particles = Arc::new(Mutex::new(ParticleSet::new(2030)));
        self.camera = Arc::new(Mutex::new(camera));
        let clip = |frames: &[u32], seconds, how| Animation::new(frames, seconds, how).ok_or("a clip without frames");
        let mut anims = AnimSync::new();
        anims.add_clip("ship", clip(&[0, 1], 0.15, Playback::Loop)?);
        anims.add_clip("spin", clip(&[0, 1, 2, 3], 0.12, Playback::Loop)?);
        anims.add_clip("boom", clip(&[0, 1, 2, 3], 0.08, Playback::Once)?);
        let mut emitters = EmitterSync::new(self.particles.clone());
        emitters.add_preset("sparkle", EmitterConfig::from_text(SPARKLE)?)?;
        emitters.add_preset("boom", EmitterConfig::from_text(BOOM_SPARKS)?)?;
        let (steers, fires, frees) = (self.held.clone(), self.held.clone(), self.held.clone());
        let news = self.news.clone();
        let mut s = Schedule::new();
        s.add("steer", move |w: &mut World, _: &mut SystemCtx| steer(w, *lock(&steers)))?;
        s.add("patrol", patrol)?;
        s.add("fire", move |w: &mut World, ctx: &mut SystemCtx| fire(w, ctx, *lock(&fires)))?;
        s.add("velocity", |w: &mut World, ctx: &mut SystemCtx| ecs::integrate_velocity(w, ctx.dt))?;
        s.add("physics", PhysicsSync::new(Arc::new(Mutex::new(physics))))?;
        s.add("transforms", |w: &mut World, _: &mut SystemCtx| ecs::propagate_transforms(w))?;
        s.add("hits", hits)?;
        s.add("deaths", move |w: &mut World, ctx: &mut SystemCtx| deaths(w, ctx, *lock(&frees)))?;
        s.add("lifetime", lifetime)?;
        s.add("flash", flash)?;
        s.add("sparkle", sparkle)?;
        s.add("score", score)?;
        s.add("waves", move |w: &mut World, ctx: &mut SystemCtx| waves(w, ctx, &news))?;
        s.add("animation", anims)?;
        s.add("cleanup", cleanup)?;
        s.add("emitters", emitters)?;
        s.add("camera", CameraSync::new(self.camera.clone()))?;
        self.schedule = s;
        Ok(())
    }

    /// Starts again: the walls, the ship and the game entity; the first wave comes on the first tick.
    fn reset(&mut self) -> Result<()> {
        let w = &mut self.world;
        w.clear();
        for (i, [x, y, ww, hh]) in WALLS.into_iter().enumerate() {
            let e = w.spawn();
            w.insert(e, Name::new(&format!("wall{}", i + 1)));
            w.insert(e, Transform2D::at(v((x + ww / 2.0, y + hh / 2.0))));
            w.insert(e, Collider { size: v((ww, hh)), layer: LEVEL, ..Collider::default() });
            w.insert(e, Wall { color: if i < 4 { rgb(56, 66, 96) } else { rgb(70, 110, 120) } });
        }
        let ship = w.spawn();
        w.insert(ship, Name::new("ship"));
        w.insert(ship, start_place());
        w.insert(ship, Velocity::default());
        let body = Collider::circle(BodyKind::Dynamic, 11.0);
        w.insert(ship, Collider { layer: HERO, restitution: 0.3, ..body });
        w.insert(ship, Sprite { pivot: Vec2::new(12.0, 12.0), z: 3, ..Sprite::new(SHIP_IMAGE) });
        w.insert(ship, SpriteAnim::new("ship"));
        w.insert(ship, CameraFollow::default());
        w.insert(ship, Ship { facing: Vec2::new(0.0, -1.0), cooldown: 0 });
        w.insert(ship, Health { hp: SHIP_HP, team: Team::Player });
        let game = w.spawn();
        w.insert(game, Name::new("game"));
        w.insert(game, Score::default());
        ecs::propagate_transforms(w); // global transforms before the first tick (a frame may be drawn before it)
        self.build_syncs()?;
        lock(&self.camera).set_center(v(START))?;
        self.say("new game");
        Ok(())
    }

    fn save(&mut self) -> Result<()> {
        self.world.save(&self.save_path)?;
        self.say(format!("saved {} entities", self.world.len()));
        Ok(())
    }

    /// Loads the save file into an emptied world, with fresh syncs (they make the bodies and emitters again).
    fn load(&mut self) -> Result<()> {
        if !self.save_path.exists() {
            self.say("nothing saved yet");
            return Ok(());
        }
        self.world.clear();
        self.world.load(&self.save_path)?;
        ecs::propagate_transforms(&mut self.world);
        self.build_syncs()?;
        lock(&self.camera).set_center(self.ship().1.pos)?;
        self.say(format!("loaded {} entities", self.world.len()));
        Ok(())
    }

    fn say(&mut self, line: impl Into<String>) {
        self.lines.say(line, 3);
    }

    /// The ship's health and place.
    fn ship(&self) -> (Health, Transform2D) {
        let ship = with::<Ship>(&self.world).first().copied().unwrap_or_default();
        let health = self.world.get::<Health>(ship).copied().unwrap_or_default();
        (health, self.world.get::<Transform2D>(ship).copied().unwrap_or_default())
    }

    // ---- input and the fixed step

    /// Reads this frame's input, then advances by `dt` seconds of real time in whole 1/60 s ticks.
    fn advance(&mut self, dt: f64) -> Result<()> {
        if let Some(pads) = &mut self.pads {
            pads.update();
            while let Some(e) = pads.poll_event() {
                self.ctl.handle_pad(&e);
            }
        }
        self.ctl.update();
        let id = |name: &str| self.ctl.id(name).expect("an action of DEFAULTS");
        let pressed = |name: &str| self.ctl.pressed(id(name));
        let (quit, reset, save, load) = (pressed("quit"), pressed("reset"), pressed("save"), pressed("load"));
        *lock(&self.held) = Held {
            x: f64::from(self.ctl.value(id("move_x"))),
            y: f64::from(self.ctl.value(id("move_y"))),
            fire: self.ctl.down(id("fire")),
            detach: self.ctl.down(id("detach")),
        };
        self.running &= !quit;
        if reset {
            self.reset()?;
        }
        if save {
            self.save()?;
        }
        if load {
            self.load()?;
        }
        self.acc = (self.acc + dt).min(0.25);
        while self.acc >= STEP - 1e-9 {
            self.acc -= STEP;
            self.ticks += 1;
            self.schedule.run(&mut self.world, STEP as f32)?;
            let news = std::mem::take(&mut *lock(&self.news));
            news.into_iter().for_each(|line| self.say(line));
        }
        Ok(())
    }

    // ---- drawing (the same calls on a surface or a GPU canvas)

    fn draw_on(&mut self, target: &mut Target) -> Result<()> {
        if self.looks.is_empty() {
            for (key, picture, sheet) in sheets() {
                self.looks.insert(key, (target.picture(&picture)?, sheet));
            }
        }
        let (world, cam) = (&self.world, lock(&self.camera));
        let place_box = |x: f64, y: f64, w: f64, h: f64| {
            cam.world_rect_to_screen(collide::Shape::rect(x as f32, y as f32, w as f32, h as f32).aabb())
        };
        target.set_clip(None);
        target.fill(rgb(12, 14, 22));
        target.set_clip(Some(cam.viewport()));
        target.rect(place_box(0.0, 0.0, ARENA_W, ARENA_H), rgb(26, 30, 44));
        for e in with::<Wall>(world) {
            let (Some(wall), Some(body)) = (world.get::<Wall>(e), world.get::<Collider>(e)) else { continue };
            let ((x, y), (w, h)) = (place(world, e), p(body.size));
            target.rect(place_box(x - w / 2.0, y - h / 2.0, w, h), wall.color);
        }
        target.particles(lock(&self.particles).particles(), ParticleShape::Disc, BlendMode::Add, &cam);
        let (draws, looks) = (ecs::sprite_draws(world), &self.looks);
        on_target!(target,
        s => ecs::draw_sprites(s, &draws, Some(&cam), &|key| match looks.get(&key) {
            Some((Picture::Surface(p), sheet)) => Some((p, sheet.as_ref())),
            _ => None,
        }),
        c => ecs::draw_sprites_gpu(c, &draws, Some(&cam), &|key| match looks.get(&key) {
            Some((Picture::Image(p), sheet)) => Some((p, sheet.as_ref())),
            _ => None,
        }));
        target.set_clip(None);
        drop(cam);
        self.draw_hud(target);
        Ok(())
    }

    fn draw_hud(&mut self, target: &mut Target) {
        let (s, hp) = (score_of(&self.world), self.ship().0.hp);
        let line = format!(
            "score {}   coins {}   wave {}   kills {}   hp {hp}   entities {}",
            s.points,
            s.coins,
            s.wave,
            s.kills,
            self.world.len()
        );
        let help = "move: arrows/WASD   fire: Space   hold C: free the pods   F5 save   F9 load   R reset";
        let text = rgb(235, 235, 245);
        target.text(&mut self.font, &line, (12, 4), 15.0, text);
        target.text(&mut self.font, help, (12, 22), 12.0, rgb(140, 150, 180));
        if let Some(line) = self.lines.last.last() {
            target.text(&mut self.font, cut(line, 40), (W - 260, 4), 13.0, text);
        }
    }

    /// Reports what went wrong and stops.
    fn stop_on(&mut self, r: Result<()>) {
        if let Err(e) = r {
            self.say(format!("the demo stopped: {e}"));
            self.running = false;
        }
    }
}

impl demo_common::Game for Game {
    fn handle(&mut self, e: &InputEvent) -> bool {
        self.running &= e.kind != BK_EV_QUIT;
        self.ctl.handle_event(e);
        self.running
    }

    fn step(&mut self, dt: f64) {
        let done = self.advance(dt);
        self.stop_on(done);
    }

    fn running(&self) -> bool {
        self.running
    }

    fn said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines.said)
    }

    /// Where everything is, for a script's log; the number at its end stands for the whole world's text.
    fn state(&mut self) -> String {
        let (w, s, (_, ship)) = (&self.world, score_of(&self.world), self.ship());
        let ((x, y), (cx, cy)) = (p(ship.pos), p(lock(&self.camera).center()));
        let health: Vec<String> =
            with::<Health>(w).iter().filter_map(|&e| Some(w.get::<Health>(e)?.hp.to_string())).collect();
        // 64-bit FNV-1a
        let hash = |h: u64, b: &u8| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        let text = w.to_text().as_bytes().iter().fold(0xcbf2_9ce4_8422_2325, hash);
        format!(
            "tick {}: ship {x:.3}, {y:.3} at {:.2}, camera {cx:.3}, {cy:.3}, score {}, coins {}, wave {}, kills {}, \
             health {}, entities {}, sprites {}, particles {}, world {text:016x}, running: {}",
            self.ticks,
            ship.angle,
            s.points,
            s.coins,
            s.wave,
            s.kills,
            health.join(" "),
            w.len(),
            ecs::sprite_draws(w).len(),
            lock(&self.particles).particle_count(),
            if self.running { "yes" } else { "no" }
        )
    }

    fn draw(&mut self, target: &mut Target) {
        let done = self.draw_on(target);
        self.stop_on(done);
    }
}

fn start() -> Result<()> {
    let o = Options::read();
    let size = (W as u32, H as u32);
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        let mut game = Game::new(golden.path("world.txt"), None)?;
        play(&mut golden, &std::fs::read_to_string(beside("ecs", "ecs_demo.txt"))?, &mut game, size)?;
        return golden.close();
    }
    let path = o.value("--save").map_or_else(|| std::env::temp_dir().join("ecs_demo_world.txt"), PathBuf::from);
    let mut game = Game::new(path, Some(Gamepads::new()))?;
    let names: Vec<&str> = game.ctl.ids().filter_map(|id| game.ctl.name(id)).collect();
    println!("actions: {}", names.join(", "));
    println!("systems: {}", game.schedule.names().join(", "));
    println!("save file: {}", game.save_path.display());
    let stats = run_game(&o, "brightkiln ECS", &WindowOptions::new(size.0, size.1), &mut game)?;
    let s = score_of(&game.world);
    println!("entities: {}, score: {}, wave: {}, ticks: {}", game.world.len(), s.points, s.wave, game.ticks);
    println!("{}", stats.summary());
    Ok(())
}

fn main() {
    finish(start());
}
