//! Collision and physics demo: a platformer and a top-down room in a `brightkiln::collide::World`, with a debug view.
//!
//!     cargo run --release --example collide_demo                          # software window, callback loop, platformer
//!     cargo run --release --example collide_demo -- --poll                # game-style polling loop instead
//!     cargo run --release --features gpu --example collide_demo -- --gpu  # GPU window (either loop)
//!     cargo run --release --example collide_demo -- --top-down            # start in the top-down room
//!
//! Platformer: walk with the arrows, A/D, the left stick or the d-pad; jump with Space, Z or the bottom face button; the
//! 30 degree slope can be climbed, the 60 degree one cannot; the low block is a ceiling; ride the moving platform.
//! Top-down: move in eight directions and slide along walls, round pillars and angled blocks, and through the corridor.
//! In both: fire a bullet (a swept cast) with X or the left face button; the mouse casts a ray from the player; F1 or
//! the pad's View/Back button turns the debug view on and off; Tab or Menu/Start switches between the two; R resets;
//! Esc quits. `--frames N` quits after N frames; `--log-stalls` prints any long pause between frames; `--out FOLDER`
//! opens no window: it plays collide_demo.txt, a script of keys and clicks, and writes pictures and a log.
//! Physics: B or the right face button drops a crate or a ball (in turn) that falls, bounces and stacks; walk into
//! them to push them, shoot them to knock them about. Collect the coins: they are sensors, which report the player
//! touching them but push nothing.
//!
//! How it is built: the level is static bodies (the moving platform a kinematic one) in a World, and crates and balls
//! are dynamic bodies. The player is a kinematic body moved with move-and-slide, as a character should be, then given
//! the velocity of that move so the World's solver pushes the crates it walks into. Layers keep things apart: the
//! player's slide only sees the level layer, so it walks through crates and coins; coins only notice the player; bullets
//! see the level and crates, not coins or the player.
//!
//! The debug view shows the grid cells in use, every shape's outline (gold while the player touches it), contacts
//! between overlapping level shapes (normal arrow and depth), the World's contacts between bodies (blue arrows), what
//! the player's last move hit (point and normal), the ray and the bullets' hits, and the player's floor, wall and
//! ceiling flags. The game runs on a fixed 1/60 s step, so the same inputs give the same game.

#[path = "../common/demo_common.rs"]
mod demo_common;

use brightkiln::actions::{ActionId, Actions};
use brightkiln::collide::{
    collide, BodyDef, BodyId, BodyKind, CastHit, Contact, Polygon, QueryFilter, RayHit, Shape, SlideHit, SlideOptions,
    SlideResult, Vec2, World,
};
use brightkiln::gamepad::Gamepads;
use brightkiln::{Color, Font, InputEvent, WindowOptions, BK_EV_MOUSEMOTION, BK_EV_QUIT};
use demo_common::{
    beside, cut, finish, half_up, length, play, rect, rgb, rgba, run_game, Golden, Lines, Options, Result, Target,
};
use std::collections::BTreeSet;

const W: f64 = 960.0;
const H: f64 = 600.0;
const STEP: f64 = 1.0 / 60.0;
const CELL: f64 = 64.0;
const DIM: Color = rgb(140, 150, 180);
const GOLD: Color = rgb(255, 220, 90);
const HOT: Color = rgb(250, 120, 70);
// What each body is, kept as its number of yours (`BodyDef::user_data`).
const SOLID: u64 = 1;
const PLATFORM: u64 = 2;
const ROCK: u64 = 3;
const PLAYER: u64 = 4;
const CRATE: u64 = 5;
const BALL: u64 = 6;
const COIN: u64 = 7;
// Collision layers (one bit each): who meets whom is decided by each body's layer and mask.
const LEVEL: u32 = 1;
const HERO: u32 = 2;
const CRATES: u32 = 4;
const PICKUPS: u32 = 8;

// Platformer tuning, in pixels and seconds.
const RUN: f64 = 260.0;
const GRAVITY: f64 = 1500.0;
const FALL_MAX: f64 = 900.0;
const JUMP: f64 = 640.0;
const JUMP_CUT: f64 = 260.0;
const COYOTE: f64 = 0.08;
const SNAP: f64 = 8.0;
/// Top-down speed.
const WALK: f64 = 240.0;
const BULLET_SPEED: f64 = 900.0;
const BULLET_R: f64 = 4.0;
const BULLET_LIFE: f64 = 1.5;
/// The speed a bullet knocks into a crate or ball.
const BULLET_PUSH: f64 = 260.0;
const MAX_DROPPED: usize = 24;
const DROP_SIZE: f64 = 14.0;
const TOP_DOWN_DRAG: f64 = 0.94;

const DEFAULTS: &str = "\
axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down
button jump = key space, key z, pad south
button fire = key x, mouse left, pad west
button drop = key b, pad east
button debug = key f1, pad back
button mode = key tab, pad start
button reset = key r, pad north
button quit = key escape
";

/// A point or a direction in the demo's own arithmetic (the library's are `f32`).
type P = (f64, f64);

fn v(p: P) -> Vec2 {
    Vec2::new(p.0 as f32, p.1 as f32)
}

fn p(v: Vec2) -> P {
    (f64::from(v.x), f64::from(v.y))
}

/// A point rounded to whole pixels, for drawing.
fn ip(p: P) -> (i32, i32) {
    (half_up(p.0), half_up(p.1))
}

fn fill_of(kind: u64) -> Color {
    match kind {
        SOLID => rgb(56, 66, 96),
        PLATFORM => rgb(60, 130, 120),
        ROCK => rgb(110, 90, 120),
        PLAYER => rgb(240, 170, 60),
        CRATE => rgb(170, 110, 60),
        BALL => rgb(90, 170, 220),
        _ => GOLD,
    }
}

fn circle(x: f64, y: f64, r: f64) -> Shape {
    Shape::circle(v((x, y)), r as f32)
}

fn polygon(points: &[(f32, f32)]) -> Result<Shape> {
    let points: Vec<Vec2> = points.iter().map(|&p| p.into()).collect();
    Ok(Shape::polygon(&points)?)
}

fn regular(center: (f32, f32), radius: f32, sides: usize, degrees: f32) -> Result<Shape> {
    Ok(Shape::Polygon(Polygon::regular(center.into(), radius, sides, degrees)?))
}

/// (shape, kind) pairs; the moving platform comes first.
fn platformer_level() -> Result<Vec<(Shape, u64)>> {
    Ok(vec![
        (Shape::rect(180.0, 330.0, 110.0, 18.0), PLATFORM),
        (Shape::rect(0.0, 540.0, 960.0, 60.0), SOLID),   // ground
        (Shape::rect(0.0, 0.0, 20.0, 540.0), SOLID),     // left wall
        (Shape::rect(940.0, 0.0, 20.0, 540.0), SOLID),   // right wall
        (Shape::rect(60.0, 430.0, 140.0, 18.0), SOLID),  // ledge
        (Shape::rect(300.0, 430.0, 160.0, 20.0), SOLID), // low block: a ceiling for whoever stands under it
        // 30 degree slope and a plateau
        (polygon(&[(560.0, 540.0), (733.0, 440.0), (813.0, 440.0), (813.0, 540.0)])?, SOLID),
        // 60 degree slope: too steep
        (polygon(&[(850.0, 540.0), (908.0, 440.0), (940.0, 440.0), (940.0, 540.0)])?, SOLID),
        (circle(380.0, 410.0, 22.0), ROCK), // a boulder sunk into the low block: a contact with depth
        (regular((520.0, 250.0), 30.0, 6, 15.0)?, ROCK),
        (Shape::segment(Vec2::new(600.0, 200.0), Vec2::new(760.0, 250.0)), SOLID), // a beam with no thickness
    ])
}

fn topdown_level() -> Result<Vec<(Shape, u64)>> {
    let angled = Polygon::rotated_rect(Vec2::new(480.0, 300.0), Vec2::new(120.0, 40.0), 30.0)?;
    Ok(vec![
        (Shape::rect(600.0, 150.0, 60.0, 60.0), PLATFORM), // the moving block
        (Shape::rect(0.0, 0.0, 960.0, 20.0), SOLID),
        (Shape::rect(0.0, 580.0, 960.0, 20.0), SOLID),
        (Shape::rect(0.0, 20.0, 20.0, 560.0), SOLID), // the side walls only touch the others: contacts of depth 0
        (Shape::rect(940.0, 20.0, 20.0, 560.0), SOLID),
        (circle(250.0, 180.0, 34.0), ROCK),
        (circle(330.0, 420.0, 26.0), ROCK),
        (Shape::Polygon(angled), SOLID),
        (regular((270.0, 430.0), 40.0, 6, 0.0)?, ROCK), // sunk into the pillar beside it
        (Shape::rect(720.0, 260.0, 220.0, 40.0), SOLID), // the corridor: these two walls, 44 px apart
        (Shape::rect(720.0, 344.0, 220.0, 40.0), SOLID),
        (polygon(&[(560.0, 470.0), (660.0, 430.0), (700.0, 520.0), (600.0, 560.0)])?, SOLID),
        (Shape::segment(Vec2::new(80.0, 80.0), Vec2::new(200.0, 120.0)), SOLID),
    ])
}

/// Where the coins are: in the open, each reachable.
fn coin_places(mode: Mode) -> [P; 5] {
    match mode {
        Mode::Platformer => [(130.0, 400.0), (250.0, 290.0), (690.0, 410.0), (924.0, 410.0), (680.0, 190.0)],
        Mode::TopDown => [(150.0, 300.0), (450.0, 150.0), (830.0, 322.0), (450.0, 500.0), (820.0, 500.0)],
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Platformer,
    TopDown,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Platformer => "platformer",
            Mode::TopDown => "topdown",
        }
    }
}

struct Bullet {
    at: P,
    velocity: P,
    life: f64,
}

/// Where a bullet hit, the surface's normal and how long the mark still shows.
struct Spark {
    at: P,
    normal: P,
    life: f64,
}

/// The actions of a tick, pressed since the last one.
#[derive(Clone, Copy, Default)]
struct Edges {
    jump: bool,
    cut: bool,
    fire: bool,
    drop: bool,
}

/// The player and what its last move touched.
struct Player {
    id: BodyId,
    vel: P,
    facing: P,
    grounded: bool,
    ground_id: Option<BodyId>,
    coyote: f64,
    on_floor: bool,
    on_wall: bool,
    on_ceiling: bool,
    floor_normal: Option<Vec2>,
    hits: Vec<SlideHit>,
    touching: BTreeSet<BodyId>,
}

/// Everything but the window: the World, the player, bullets and the debug view.
struct Game {
    ctl: Actions,
    pads: Option<Gamepads>,
    font: Font,
    world: World,
    lines: Lines,
    running: bool,
    debug: bool,
    mouse: Option<P>,
    acc: f64,
    ticks: u64,
    mode: Mode,
    level: Vec<BodyId>,
    platform: BodyId,
    plat_t: f64,
    plat_delta: P,
    player: Player,
    coins: Vec<BodyId>,
    score: usize,
    dropped: Vec<BodyId>,
    drops: u32,
    bullets: Vec<Bullet>,
    sparks: Vec<Spark>,
}

impl Game {
    fn new(mode: Mode, pads: Option<Gamepads>) -> Result<Game> {
        let mut ctl = Actions::new();
        ctl.load(DEFAULTS)?;
        let mut world = World::new(CELL as f32)?;
        let nobody = world.add(&BodyDef::new(BodyKind::Static, circle(0.0, 0.0, 1.0)))?; // (load takes it out again)
        let player = Player {
            id: nobody,
            vel: (0.0, 0.0),
            facing: (1.0, 0.0),
            grounded: false,
            ground_id: None,
            coyote: 0.0,
            on_floor: false,
            on_wall: false,
            on_ceiling: false,
            floor_normal: None,
            hits: Vec::new(),
            touching: BTreeSet::new(),
        };
        let mut game = Game {
            ctl,
            pads,
            font: Font::builtin(),
            world,
            lines: Lines::default(),
            running: true,
            debug: true,
            mouse: None,
            acc: 0.0,
            ticks: 0,
            mode,
            level: Vec::new(),
            platform: nobody,
            plat_t: 0.0,
            plat_delta: (0.0, 0.0),
            player,
            coins: Vec::new(),
            score: 0,
            dropped: Vec::new(),
            drops: 0,
            bullets: Vec::new(),
            sparks: Vec::new(),
        };
        game.world = World::new(CELL as f32)?;
        game.load(mode)?;
        Ok(game)
    }

    fn say(&mut self, line: impl Into<String>) {
        self.lines.say(line, 3);
    }

    // ---- setting up

    fn load(&mut self, mode: Mode) -> Result<()> {
        self.mode = mode;
        let w = &mut self.world;
        w.clear(); // ids keep counting up: an old id never names a new body
        let platformer = mode == Mode::Platformer;
        // Seen from above nothing falls.
        w.set_gravity(Vec2::new(0.0, if platformer { 980.0 } else { 0.0 }));
        // The level is static bodies; the moving platform is kinematic: it moves by the velocity we give it and
        // carries (and shoves) crates, but nothing pushes it back.
        self.level.clear();
        for (shape, kind) in if platformer { platformer_level()? } else { topdown_level()? } {
            let body = if kind == PLATFORM { BodyKind::Kinematic } else { BodyKind::Static };
            self.level.push(w.add(&BodyDef { layer: LEVEL, user_data: kind, ..BodyDef::new(body, shape) })?);
        }
        (self.platform, self.plat_t, self.plat_delta) = (self.level[0], 0.0, (0.0, 0.0));
        // The player is kinematic too: moved by move-and-slide, never by the solver. It is on its own layer and meets
        // everything (crates and coins see it), but its slide asks only for LEVEL, so it walks through crates.
        let shape = if platformer { Shape::rect(288.0, 480.0, 24.0, 36.0) } else { circle(90.0, 300.0, 14.0) };
        let hero = BodyDef { layer: HERO, user_data: PLAYER, ..BodyDef::new(BodyKind::Kinematic, shape) };
        self.player.id = w.add(&hero)?;
        // Coins are sensors on their own layer that only notice the player: they report it touching and push nothing.
        self.coins.clear();
        for (x, y) in coin_places(mode) {
            let def = BodyDef::new(BodyKind::Static, circle(x, y, 10.0));
            self.coins.push(w.add(&BodyDef { sensor: true, layer: PICKUPS, mask: HERO, user_data: COIN, ..def })?);
        }
        (self.score, self.drops) = (0, 0);
        self.dropped.clear();
        self.bullets.clear();
        self.sparks.clear();
        let player = &mut self.player;
        (player.vel, player.facing) = ((0.0, 0.0), (1.0, 0.0));
        (player.grounded, player.ground_id, player.coyote) = (false, None, 0.0);
        (player.on_floor, player.on_wall, player.on_ceiling, player.floor_normal) = (false, false, false, None);
        player.hits.clear();
        player.touching.clear();
        self.say(format!("mode: {}", mode.name()));
        Ok(())
    }

    fn position(&self, id: BodyId) -> P {
        p(self.world.position(id).unwrap_or(Vec2::ZERO))
    }

    fn player_shape(&self) -> Shape {
        *self.world.shape(self.player.id).expect("the player is always in the world")
    }

    fn center(&self) -> P {
        p(self.player_shape().center())
    }

    fn move_player(&mut self, d: P) {
        let (x, y) = self.position(self.player.id);
        self.world.set_position(self.player.id, v((x + d.0, y + d.1)));
    }

    // ---- the fixed step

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
        let mut edges = Edges {
            jump: pressed("jump"),
            cut: self.ctl.released(id("jump")),
            fire: pressed("fire"),
            drop: pressed("drop"),
        };
        let (quit, debug, mode, reset) = (pressed("quit"), pressed("debug"), pressed("mode"), pressed("reset"));
        self.running &= !quit;
        if debug {
            self.debug = !self.debug;
            self.say(format!("debug view {}", if self.debug { "on" } else { "off" }));
        }
        if mode {
            self.load(if self.mode == Mode::Platformer { Mode::TopDown } else { Mode::Platformer })?;
        }
        if reset {
            self.load(self.mode)?;
        }
        self.acc = (self.acc + dt).min(0.25);
        while self.acc >= STEP - 1e-9 {
            self.acc -= STEP;
            self.tick(edges)?;
            edges = Edges::default(); // an edge counts once, in the first tick
        }
        Ok(())
    }

    fn tick(&mut self, edges: Edges) -> Result<()> {
        self.ticks += 1;
        let (plat0, player0) = (self.position(self.platform), self.position(self.player.id));
        self.move_platform();
        self.player.hits.clear();
        self.player.touching.clear();
        match self.mode {
            Mode::Platformer => self.tick_platformer(edges.jump, edges.cut),
            Mode::TopDown => self.tick_topdown(),
        }
        if edges.drop {
            self.drop_something()?;
        }
        self.step_world([(self.platform, plat0), (self.player.id, player0)]);
        if edges.fire {
            self.fire();
        }
        self.tick_bullets();
        self.sparks.retain_mut(|s| {
            let stays = s.life > STEP;
            s.life -= STEP;
            stays
        });
        Ok(())
    }

    // ---- the World: crates, balls and coins

    /// One fixed step of the World. The kinematic bodies were already moved to where the game wants them; for the step
    /// they go back to where they started and get the velocity of that move, so the solver sees them coming and pushes
    /// crates out of their way. Afterwards they are put exactly where the game moved them.
    fn step_world(&mut self, moved: [(BodyId, P); 2]) {
        let ends = moved.map(|(body, start)| {
            let end = self.position(body);
            self.world.set_position(body, v(start));
            self.world.set_velocity(body, v(((end.0 - start.0) / STEP, (end.1 - start.1) / STEP)));
            (body, end)
        });
        self.world.step_once();
        for (body, end) in ends {
            self.world.set_position(body, v(end));
        }
        for e in self.world.events().to_vec() {
            let other = match self.player.id {
                me if me == e.a => e.b,
                me if me == e.b => e.a,
                _ => continue,
            };
            if e.begin && self.world.user_data(other) == Some(COIN) {
                self.world.remove(other);
                self.coins.retain(|&c| c != other);
                self.score += 1;
                self.say(format!("coin! {} of {}", self.score, self.score + self.coins.len()));
            }
        }
        for b in std::mem::take(&mut self.dropped) {
            if self.position(b).1 > H + 200.0 {
                self.world.remove(b); // pushed out of the level somehow: let it go
                continue;
            }
            if self.mode == Mode::TopDown {
                // nothing slows things seen from above, so the demo adds some drag
                let (vx, vy) = p(self.world.velocity(b).unwrap_or(Vec2::ZERO));
                let moving = vx * vx + vy * vy > 1.0;
                let slower = if moving { (vx * TOP_DOWN_DRAG, vy * TOP_DOWN_DRAG) } else { (0.0, 0.0) };
                self.world.set_velocity(b, v(slower));
            }
            self.dropped.push(b);
        }
    }

    /// Drops a crate or a ball (in turn): from the top above the player, or thrown ahead of it seen from above.
    fn drop_something(&mut self) -> Result<()> {
        let (x, y) = self.position(self.player.id);
        let ball = self.drops % 2 == 1;
        let (fx, fy) = self.player.facing;
        let (at, velocity) = match self.mode {
            Mode::Platformer => ((x.clamp(40.0, W - 40.0), 40.0), (0.0, 0.0)),
            Mode::TopDown => ((x + fx * 36.0, y + fy * 36.0), (fx * 320.0, fy * 320.0)),
        };
        let s = DROP_SIZE;
        let shape = if ball {
            circle(at.0, at.1, s)
        } else {
            Shape::rect((at.0 - s) as f32, (at.1 - s) as f32, (2.0 * s) as f32, (2.0 * s) as f32)
        };
        let filter = QueryFilter::new().with_mask(LEVEL | CRATES);
        if !self.world.grid().query_shape_with(&shape, &filter).is_empty() {
            self.say("no room to drop anything there");
            return Ok(());
        }
        if self.dropped.len() >= MAX_DROPPED {
            self.world.remove(self.dropped.remove(0)); // the oldest goes
        }
        self.dropped.push(self.world.add(&BodyDef {
            velocity: v(velocity),
            restitution: if ball { 0.6 } else { 0.2 },
            friction: if ball { 0.2 } else { 0.6 },
            layer: CRATES,
            mask: LEVEL | HERO | CRATES,
            user_data: if ball { BALL } else { CRATE },
            ..BodyDef::new(BodyKind::Dynamic, shape)
        })?);
        self.drops += 1;
        let what = if ball { "ball" } else { "crate" };
        self.say(format!("dropped a {what} ({} about)", self.dropped.len()));
        Ok(())
    }

    /// The moving platform (or block) goes to and fro on a sine; whoever stands on it is carried below.
    fn move_platform(&mut self) {
        self.plat_t += STEP;
        let corner = p(self.world.shape(self.platform).map_or(Vec2::ZERO, |s| s.aabb().min));
        let d = match self.mode {
            Mode::Platformer => (180.0 + 145.0 * (1.0 - (self.plat_t * 0.9).cos()) - corner.0, 0.0),
            Mode::TopDown => (0.0, 150.0 + 100.0 * (1.0 - (self.plat_t * 1.1).cos()) - corner.1),
        };
        let (px, py) = self.position(self.platform);
        self.world.set_position(self.platform, v((px + d.0, py + d.1)));
        self.plat_delta = d;
    }

    /// The level alone, for the player's own moves.
    fn level_filter(&self) -> QueryFilter {
        QueryFilter::new().ignoring(self.player.id).with_mask(LEVEL)
    }

    /// One move and slide of the player against the level only, remembering what it hit; the body is moved here, not by
    /// the slide.
    fn slide(&mut self, motion: P) -> SlideResult {
        let (shape, filter) = (self.player_shape(), self.level_filter());
        let r = self.world.grid().move_and_slide_with(&shape, v(motion), &SlideOptions::default(), &filter);
        self.move_player(p(r.delta));
        self.player.hits.extend(r.hits.iter().copied());
        self.player.touching.extend(r.hits.iter().map(|h| h.id));
        r
    }

    fn cast(&self, shape: &Shape, motion: P, filter: &QueryFilter) -> Option<(BodyId, CastHit)> {
        self.world.grid().cast_with(shape, v(motion), filter)
    }

    fn axis(&self, name: &str) -> ActionId {
        self.ctl.id(name).expect("an action of DEFAULTS")
    }

    fn tick_platformer(&mut self, jump: bool, cut: bool) {
        let vx = f64::from(self.ctl.value(self.axis("move_x"))) * RUN;
        if vx != 0.0 {
            self.player.facing = (if vx > 0.0 { 1.0 } else { -1.0 }, 0.0);
        }
        let mut vy = self.player.vel.1;
        if self.player.grounded && self.player.ground_id == Some(self.platform) && self.plat_delta != (0.0, 0.0) {
            self.slide(self.plat_delta); // ride the platform (a wall in the way stops the ride)
        }
        self.player.coyote = if self.player.grounded { COYOTE } else { (self.player.coyote - STEP).max(0.0) };
        if jump && self.player.coyote > 0.0 {
            (vy, self.player.grounded, self.player.coyote) = (-JUMP, false, 0.0);
            self.say("jump");
        }
        if cut && vy < -JUMP_CUT {
            vy = -JUMP_CUT; // let go early for a short hop
        }
        let (mut floor, mut ceiling, mut wall, mut normal) = (false, false, false, None);
        if !self.player.grounded {
            // In the air, the fall moves on its own, so on a slope too steep to stand on it slides down the slope.
            vy = (vy + GRAVITY * STEP).min(FALL_MAX);
            let r = self.slide((0.0, vy * STEP));
            vy = f64::from(r.clip(v((0.0, vy))).y);
            (floor, ceiling, wall, normal) = (r.on_floor, r.on_ceiling, r.on_wall, r.floor_normal);
            if floor && vy >= 0.0 {
                (self.player.grounded, vy) = (true, 0.0);
                self.player.ground_id = r.hits.iter().find(|h| Some(h.normal) == normal).map(|h| h.id);
            }
            if ceiling {
                self.say("bumped a ceiling");
            }
        }
        // The walk: a slide may carry the player up a slope it counts as floor; up anything steeper it stops dead.
        let before = self.player_shape();
        let r = self.slide((vx * STEP, 0.0));
        if r.delta.y < 0.0 && !r.on_floor {
            self.world.set_shape(self.player.id, before);
            self.stop_at((vx * STEP, 0.0));
        }
        wall |= r.on_wall;
        if self.player.grounded {
            // Keep to the ground: a cast straight down, so standing on a slope never creeps down it, and walking down
            // one follows it.
            let floor_cos = (45.0 * (std::f64::consts::PI / 180.0)).cos(); // the slide's default floor_max_angle
            let below = self.cast(&self.player_shape(), (0.0, SNAP), &self.level_filter());
            match below.filter(|(_, h)| f64::from(h.normal.y) <= -floor_cos && !h.start_overlap) {
                Some((id, h)) => {
                    self.move_player((0.0, (SNAP * f64::from(h.t) - 0.01).max(0.0)));
                    (floor, normal, self.player.ground_id) = (true, Some(h.normal), Some(id));
                    self.player.touching.insert(id);
                    vy = 0.0;
                }
                None => (self.player.grounded, floor, normal) = (false, false, None), // walked off an edge
            }
        }
        let player = &mut self.player;
        player.vel = (vx, vy);
        (player.on_floor, player.on_wall, player.on_ceiling, player.floor_normal) = (floor, wall, ceiling, normal);
    }

    /// Moves the player along `motion` until it would touch something, without sliding.
    fn stop_at(&mut self, motion: P) {
        let Some((id, hit)) = self.cast(&self.player_shape(), motion, &self.level_filter()) else {
            self.move_player(motion);
            return;
        };
        let n = length(motion.0, motion.1);
        let t = if n > 0.0 { (f64::from(hit.t) - 0.01 / n).max(0.0) } else { 0.0 };
        self.move_player((motion.0 * t, motion.1 * t));
        self.player.touching.insert(id);
    }

    fn tick_topdown(&mut self) {
        let (mx, my) = self.ctl.vector(self.axis("move_x"), self.axis("move_y"));
        let (mut mx, mut my) = (f64::from(mx), f64::from(my));
        let n = length(mx, my);
        if n > 0.0 {
            self.player.facing = (mx / n, my / n);
        }
        if n > 1.0 {
            (mx, my) = (mx / n, my / n); // a diagonal is no faster
        }
        self.player.vel = (mx * WALK, my * WALK);
        // Seen from above there is no floor or ceiling: every hit is a wall, whatever its direction.
        let r = self.slide((mx * WALK * STEP, my * WALK * STEP));
        let player = &mut self.player;
        (player.on_floor, player.on_ceiling) = (false, false);
        (player.on_wall, player.floor_normal) = (!r.hits.is_empty(), None);
    }

    // ---- bullets: swept casts, so a fast bullet never skips through a thin wall; their mask leaves out coins and the
    // player, so they fly through both

    fn fire(&mut self) {
        if self.bullets.len() >= 8 {
            return;
        }
        let (fx, fy) = self.player.facing;
        let n = length(fx, fy);
        let velocity = (fx / n * BULLET_SPEED, fy / n * BULLET_SPEED);
        self.bullets.push(Bullet { at: self.center(), velocity, life: BULLET_LIFE });
    }

    fn tick_bullets(&mut self) {
        let filter = QueryFilter::new().with_mask(LEVEL | CRATES);
        for b in std::mem::take(&mut self.bullets) {
            let motion = (b.velocity.0 * STEP, b.velocity.1 * STEP);
            if let Some((id, h)) = self.cast(&circle(b.at.0, b.at.1, BULLET_R), motion, &filter) {
                self.sparks.push(Spark { at: p(h.point), normal: p(h.normal), life: 0.5 });
                if self.world.kind(id) == Some(BodyKind::Dynamic) {
                    // knock it along the bullet's path, the same for light or heavy
                    let s = BULLET_PUSH * f64::from(self.world.mass(id).unwrap_or(0.0)) / BULLET_SPEED;
                    self.world.apply_impulse(id, v((b.velocity.0 * s, b.velocity.1 * s)));
                }
                self.say(format!("bullet hit body {} at t={:.2}", id.get(), h.t));
            } else if b.life > STEP {
                let at = (b.at.0 + motion.0, b.at.1 + motion.1);
                self.bullets.push(Bullet { at, life: b.life - STEP, ..b });
            }
        }
    }

    /// What the ray from the player to the mouse meets.
    fn ray(&self, end: P) -> Option<RayHit> {
        let filter = QueryFilter::new().with_mask(LEVEL | CRATES);
        self.world.grid().raycast_with(v(self.center()), v(end), &filter).map(|(_, hit)| hit)
    }

    // ---- drawing (the same calls on a surface or a GPU canvas)

    /// Each grid cell a body's box reaches.
    fn draw_cells(&self, target: &mut Target) {
        let mut cells = BTreeSet::new();
        for id in self.world.ids() {
            let Some(shape) = self.world.shape(id) else { continue };
            let (min, max) = (p(shape.aabb().min), p(shape.aabb().max));
            for cx in (min.0 / CELL).floor() as i32..=(max.0 / CELL).floor() as i32 {
                for cy in (min.1 / CELL).floor() as i32..=(max.1 / CELL).floor() as i32 {
                    cells.insert((cx, cy));
                }
            }
        }
        let size = CELL as i32;
        for (cx, cy) in cells {
            target.rect_outline(rect(cx * size, cy * size, size, size), 1, rgb(34, 40, 60));
        }
    }

    fn draw_debug(&mut self, target: &mut Target) {
        for id in self.world.ids() {
            let hot = self.player.touching.contains(&id);
            if let Some(shape) = self.world.shape(id) {
                draw_shape(target, shape, if hot { GOLD } else { rgb(150, 160, 200) }, if hot { 2 } else { 1 });
            }
        }
        // what the World's last step found touching (crates, balls, the player)
        for k in self.world.contacts().iter().filter(|k| !k.sensor) {
            for &at in k.contact.points() {
                arrow(target, rgb(110, 190, 255), p(at), p(k.contact.normal), 16.0);
            }
        }
        // level shapes overlapping each other (the player never does)
        for (a, b, k) in self.level_contacts() {
            for &at in k.points() {
                target.circle(ip(p(at)), 3, HOT);
                arrow(target, HOT, p(at), p(k.normal), 20.0);
            }
            if k.depth > 0.0 {
                // touching shapes (depth 0) just get their arrows
                let (x, y) = p(k.points[0]);
                let text = format!("{}-{} depth {:.1}", a.get(), b.get(), k.depth);
                target.text(&mut self.font, &text, ip((x + 6.0, y - 20.0)), 12.0, HOT);
            }
        }
        let green = rgb(120, 230, 140);
        for h in &self.player.hits {
            target.circle(ip(p(h.point)), 3, green);
            arrow(target, green, p(h.point), p(h.normal), 22.0);
        }
        if let Some(end) = self.mouse {
            let (start, violet) = (self.center(), rgb(200, 120, 240));
            if let Some(hit) = self.ray(end) {
                target.line(ip(start), ip(p(hit.point)), 1.0, violet);
                target.circle(ip(p(hit.point)), 4, violet);
                arrow(target, violet, p(hit.point), p(hit.normal), 20.0);
            } else {
                target.line(ip(start), ip(end), 1.0, rgb(110, 80, 140));
            }
        }
        let player = &self.player;
        let on = i32::from;
        let flags = if self.mode == Mode::Platformer {
            let normal = match player.floor_normal {
                None => "-".to_string(),
                Some(n) => format!("({:.2}, {:.2})", n.x + 0.0, n.y + 0.0),
            };
            let (f, w, c) = (on(player.on_floor), on(player.on_wall), on(player.on_ceiling));
            format!("floor {f}  wall {w}  ceiling {c}  floor normal {normal}")
        } else {
            format!("wall {}  (seen from above every hit is a wall)", on(player.on_wall))
        };
        let ((x, y), bodies, hits) = (self.center(), self.world.len(), player.hits.len());
        let line = format!("player ({x:.1}, {y:.1})   {flags}   bodies {bodies}   hits {hits}");
        target.text(&mut self.font, &line, (28, 46), 13.0, DIM);
    }

    /// Level shapes overlapping each other. The World skips pairs of static bodies, so the debug view asks the shapes
    /// directly.
    fn level_contacts(&self) -> Vec<(BodyId, BodyId, Contact)> {
        let shapes: Vec<(BodyId, &Shape)> =
            self.level.iter().filter_map(|&id| Some((id, self.world.shape(id)?))).collect();
        let mut found = Vec::new();
        for (i, &(a, sa)) in shapes.iter().enumerate() {
            for &(b, sb) in &shapes[i + 1..] {
                found.extend(collide(sa, sb).map(|k| (a, b, k)));
            }
        }
        found
    }
}

/// Draws a shape filled (width 0) or as an outline.
fn draw_shape(target: &mut Target, s: &Shape, c: Color, width: i32) {
    match s {
        Shape::Rect(r) => {
            let ((x0, y0), (x1, y1)) = (ip(p(r.min)), ip(p(r.max)));
            let r = rect(x0, y0, x1 - x0, y1 - y0);
            if width == 0 {
                target.rect(r, c);
            } else {
                target.rect_outline(r, width, c);
            }
        }
        Shape::Circle(k) => {
            let r = (f64::from(k.radius) + 0.5) as i32;
            if width == 0 {
                target.circle(ip(p(k.center)), r, c);
            } else {
                target.ring(ip(p(k.center)), r, width, c);
            }
        }
        Shape::Polygon(g) => {
            let points: Vec<(i32, i32)> = g.points().iter().map(|&q| ip(p(q))).collect();
            if width == 0 {
                target.polygon(&points, c);
            } else {
                target.polygon_outline(&points, width as f32, c);
            }
        }
        Shape::Segment(l) => target.line(ip(p(l.a)), ip(p(l.b)), width.max(3) as f32, c),
    }
}

fn arrow(target: &mut Target, c: Color, at: P, n: P, size: f64) {
    let tip = (at.0 + n.0 * size, at.1 + n.1 * size);
    target.line(ip(at), ip(tip), 1.0, c);
    let side = (-n.1 * 4.0, n.0 * 4.0);
    let back = (tip.0 - n.0 * 6.0, tip.1 - n.1 * 6.0);
    target.line(ip(tip), ip((back.0 + side.0, back.1 + side.1)), 1.0, c);
    target.line(ip(tip), ip((back.0 - side.0, back.1 - side.1)), 1.0, c);
}

impl demo_common::Game for Game {
    fn handle(&mut self, e: &InputEvent) -> bool {
        match e.kind {
            BK_EV_QUIT => self.running = false,
            BK_EV_MOUSEMOTION => self.mouse = Some((f64::from(e.a), f64::from(e.b))),
            _ => {}
        }
        self.ctl.handle_event(e);
        self.running
    }

    fn step(&mut self, dt: f64) {
        if let Err(e) = self.advance(dt) {
            self.say(format!("the demo stopped: {e}"));
            self.running = false;
        }
    }

    fn running(&self) -> bool {
        self.running
    }

    fn said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines.said)
    }

    /// Where everything is, for a script's log.
    fn state(&mut self) -> String {
        let player = &self.player;
        let ((x, y), (vx, vy)) = (self.position(player.id), player.vel);
        let about: Vec<String> = self
            .dropped
            .iter()
            .map(|&b| {
                let (x, y) = self.position(b);
                format!("{x:.2},{y:.2}")
            })
            .collect();
        let mut flags = String::new();
        for (name, on) in [("f", player.on_floor), ("w", player.on_wall), ("c", player.on_ceiling)] {
            flags += if on { name } else { "" };
        }
        format!(
            "tick {} {}: player {x:.3}, {y:.3} moving {vx:.2}, {vy:.2} touching [{flags}] hits {}, coins {}, bodies \
             {}, dropped [{}], running: {}",
            self.ticks,
            self.mode.name(),
            player.hits.len(),
            self.score,
            self.world.len(),
            about.join(" "),
            if self.running { "yes" } else { "no" }
        )
    }

    fn draw(&mut self, target: &mut Target) {
        target.fill(rgb(14, 16, 26));
        if self.debug {
            self.draw_cells(target);
        }
        for id in self.world.ids() {
            if let (Some(shape), Some(kind)) = (self.world.shape(id), self.world.user_data(id)) {
                draw_shape(target, shape, fill_of(kind), 0);
            }
        }
        for b in &self.bullets {
            target.circle(ip(b.at), BULLET_R as i32, rgb(255, 250, 220));
        }
        for s in &self.sparks {
            let c = rgba(255, 200, 90, (255.0 * (s.life * 2.0).min(1.0)) as u8);
            target.ring(ip(s.at), 6, 2, c);
            target.line(ip(s.at), ip((s.at.0 + s.normal.0 * 18.0, s.at.1 + s.normal.1 * 18.0)), 2.0, c);
        }
        if self.debug {
            self.draw_debug(target);
        }
        let keys = match self.mode {
            Mode::Platformer => "platformer   move   jump: Space/Z/A",
            Mode::TopDown => "top-down   move",
        };
        let help = format!("{keys}   fire: X/click   drop: B   ray: mouse   debug: F1   switch: Tab   reset: R");
        target.text(&mut self.font, &help, (28, 26), 14.0, GOLD);
        let coins = format!("coins {}/{}", self.score, self.score + self.coins.len());
        target.text(&mut self.font, &coins, (W as i32 - 120, 26), 14.0, GOLD);
        for (i, line) in (0..).zip(&self.lines.last) {
            let at = (W as i32 - 330, 64 + i * 16);
            target.text(&mut self.font, cut(line, 60), at, 13.0, rgb(190, 200, 230));
        }
    }
}

fn start() -> Result<()> {
    let o = Options::read();
    let size = (W as u32, H as u32);
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        let mut game = Game::new(Mode::Platformer, None)?;
        play(&mut golden, &std::fs::read_to_string(beside("collision", "collide_demo.txt"))?, &mut game, size)?;
        return golden.close();
    }
    let mode = if o.has("--top-down") { Mode::TopDown } else { Mode::Platformer };
    let mut game = Game::new(mode, Some(Gamepads::new()))?;
    let names: Vec<&str> = game.ctl.ids().filter_map(|id| game.ctl.name(id)).collect();
    println!("actions: {}", names.join(", "));
    let stats = run_game(&o, "brightkiln collide", &WindowOptions::new(size.0, size.1), &mut game)?;
    println!("mode at the end: {}, ticks: {}", game.mode.name(), game.ticks);
    println!("{}", stats.summary());
    Ok(())
}

fn main() {
    finish(start());
}
