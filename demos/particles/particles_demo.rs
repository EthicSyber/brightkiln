//! Particles demo: a fountain, a carried torch, explosions on demand and snow, drawn through a following camera.
//!
//!     cargo run --release --example particles_demo                          # software window, callback loop
//!     cargo run --release --example particles_demo -- --poll                # game-style polling loop instead
//!     cargo run --release --features gpu --example particles_demo -- --gpu  # GPU window (either loop)
//!
//! Carry the torch with the arrows, WASD, the left stick or the d-pad. Space (or the bottom face button) sets off an
//! explosion at the torch and a left click sets one off under the mouse. L switches the torch's flame between local
//! space (the flame moves with the torch) and world space (it leaves a trail), F turns the fountain on and off and N the
//! snow. C turns particle collision on and off. Zoom with = and - (or the shoulder buttons). P reads the preset files
//! again and starts over with them (edit one while the demo runs to tune an effect; a broken file is reported with its
//! line and the old presets stay). T replays everything since the last reset from the same seed and checks that the last
//! frame comes out the same; R resets; Esc quits. `--frames N` quits after N frames; `--log-stalls` prints any long pause
//! between frames; `--out FOLDER` opens no window: it plays particles_demo.txt, a script of keys and clicks, and writes
//! pictures and a log.
//!
//! How it is built: every effect is an [`EmitterConfig`], read from a particle preset file in demos/particles/presets/
//! (fountain.txt, flame.txt, sparks.txt, smoke.txt, snow.txt) with [`EmitterConfig::load`].
//!
//! - The fountain is an [`Emitter`] of its own, drawn with the frames of a sprite sheet: each droplet plays four (a drop
//!   that flattens into a splash) once over its life, scaled by its size, turned by its angle and tinted by its colour,
//!   which fades from white to clear blue.
//! - The torch's flame is an emitter added to a [`ParticleSet`] (`add`); `get_mut` gives it back inside the set, where the
//!   demo moves it with the torch every tick and changes its config to switch spaces (the preset's `space` is only the
//!   starting one). The flame and the explosions' sparks are drawn with `BlendMode::Add`, so they glow where they
//!   overlap.
//! - An explosion is two one-shot effects made with `ParticleSet::spawn`: sparks (additive discs) and smoke (see-through
//!   squares that grow and drift up). They remove themselves once their particles have died. Each explosion's spark
//!   colours replace the preset's, picked with a seeded [`Rng`].
//! - The snow is a world-space emitter with a wide spawn rectangle, kept just above the camera's view, so the flakes stay
//!   where they are in the world as the view scrolls. Behind it, a row of hills is a tile layer drawn through
//!   `Camera2D::parallax`.
//! - The ground, the fountain's basin, a ledge, a block and a ramp (a segment with no thickness) are shapes in a
//!   [`SpatialGrid`]. The sparks, fountain and snow presets set `collision`: sparks bounce off them (keeping some speed,
//!   losing some to friction), the fountain's drops splash down and settle in the basin (a low restitution and high
//!   friction), and snowflakes settle where they land. The demo calls `update_colliding` with the grid while collision is
//!   on (C) and `update` otherwise: then they all fall through. Every particle's move is cast through the grid, so even
//!   the fastest sparks never pass through the thin ramp. The HUD counts the hits (`Emitter::hits`).
//! - Everything is drawn through the camera, which maps world to screen, scales with the zoom and keeps inside its
//!   viewport. The same calls draw on a surface and on a GPU canvas.
//!
//! The game runs on a fixed 1/60 s step and keeps every input it read since the last reset. Every random number comes from
//! seeds, so replaying those inputs from the same seeds gives the same particles, bit for bit: T shows that.

#[path = "../common/demo_common.rs"]
mod demo_common;

use brightkiln::actions::Actions;
use brightkiln::camera::Camera2D;
use brightkiln::collide::{Aabb, Shape, SpatialGrid, Vec2};
use brightkiln::gamepad::Gamepads;
use brightkiln::particles::{Emitter, EmitterConfig, Particle, ParticleSet, ParticleShape, Space};
use brightkiln::rng::Rng;
use brightkiln::tiles::{tile_id, TileLayer};
use brightkiln::{BlendMode, Color, Font, InputEvent, Rect, Surface, WindowOptions};
use brightkiln::{BK_EV_MOUSEDOWN, BK_EV_QUIT};
use demo_common::{
    beside, cut, finish, half_up, play, rect, rgb, rgba, run_game, Golden, Lines, Options, Result, Target, Tiles,
};

const W: i32 = 960;
const H: i32 = 600;
const HUD: i32 = 44;
const VIEWPORT: Rect = rect(0, HUD, W, H - HUD);
const STEP: f64 = 1.0 / 60.0;
const SEED: u32 = 2027;
// The world's size; the ground's top.
const WORLD_W: f64 = 2400.0;
const WORLD_H: f64 = (H - HUD) as f64;
const GROUND: f64 = 470.0;
const TORCH_SIZE: P = (10.0, 30.0);
const TORCH_SPEED: f64 = 260.0;
const START: P = (300.0, 400.0);
/// The fountain's basin: x, y, width, height. The drops start just above its middle.
const BASIN: [f64; 4] = [720.0, GROUND - 14.0, 80.0, 14.0];
/// A ledge and a block.
const ROCKS: [[f64; 4]; 2] = [[1000.0, 380.0, 160.0, 16.0], [1300.0, 410.0, 60.0, 60.0]];
/// A slope, as a segment with no thickness.
const RAMP: [P; 2] = [(1500.0, GROUND), (1700.0, 390.0)];
const ZOOM_STEP: f64 = 1.25;
const ZOOM_MIN: f64 = 0.75;
const ZOOM_MAX: f64 = 3.0;
/// The hills' parallax factor.
const HILLS: f32 = 0.4;
/// The hill tiles are 16 x 16, stretched to 32 x 32 cells.
const FRAME: u32 = 16;
/// The fountain's frames are 8 x 8.
const DROP: i32 = 8;

const GROUND_COLOR: Color = rgb(58, 52, 70);
const DIM: Color = rgb(150, 160, 190);
const GOLD: Color = rgb(255, 220, 90);

const DEFAULTS: &str = "\
axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down
button explode = key space, pad south
button local = key l, pad west
button fountain = key f, pad north
button snow = key n, pad east
button zoom_in = key equals, key kp_plus, pad right_shoulder
button zoom_out = key minus, key kp_minus, pad left_shoulder
button replay = key t
button presets = key p
button collide = key c
button reset = key r, pad start
button quit = key escape
";

/// The explosions' colours, picked with the game's Rng: sparks from hot to clear.
const PALETTES: [[Color; 3]; 3] = [
    [rgb(255, 250, 200), rgb(255, 200, 60), rgba(255, 80, 20, 0)],
    [rgb(220, 240, 255), rgb(120, 180, 255), rgba(60, 60, 255, 0)],
    [rgb(230, 255, 200), rgb(120, 255, 90), rgba(20, 140, 40, 0)],
];

/// A point or a direction in the demo's own arithmetic (the library's are `f32`).
type P = (f64, f64);

fn v(p: P) -> Vec2 {
    Vec2::new(p.0 as f32, p.1 as f32)
}

fn p(v: Vec2) -> P {
    (f64::from(v.x), f64::from(v.y))
}

fn block([x, y, w, h]: [f64; 4]) -> Shape {
    Shape::rect(x as f32, y as f32, w as f32, h as f32)
}

/// Every effect, read from its particle preset file.
struct Presets {
    fountain: EmitterConfig,
    flame: EmitterConfig,
    sparks: EmitterConfig,
    smoke: EmitterConfig,
    snow: EmitterConfig,
}

impl Presets {
    /// Reads the files in presets/, beside this one; an error names the file (and a broken file's line).
    fn load() -> Result<Presets> {
        let read = |name: &str| {
            let path = beside("particles", &format!("presets/{name}.txt"));
            EmitterConfig::load(path).map_err(|e| format!("{name}.txt: {e}"))
        };
        Ok(Presets {
            fountain: read("fountain")?,
            flame: read("flame")?,
            sparks: read("sparks")?,
            smoke: read("smoke")?,
            snow: read("snow")?,
        })
    }
}

/// The fountain's sheet: four 8 x 8 frames in a row, from a round drop to a flat splash. White, so the particles' colours
/// tint it.
fn make_drops() -> Surface {
    let mut s = Surface::new(4 * DROP as u32, DROP as u32);
    for (i, (w, h)) in (0..).zip([(4, 6), (6, 5), (7, 3), (8, 2)]) {
        let (x, y) = (i * DROP + (DROP - w) / 2, (DROP - h) / 2);
        s.rect(rect(x, y, w, h), rgb(255, 255, 255));
        s.rect(rect(x, y + h - 1, w, 1), rgb(200, 200, 200)); // a darker underside
    }
    s
}

fn make_hill_sheet() -> Surface {
    let mut s = Surface::new(2 * FRAME, FRAME);
    let far = rgb(40, 52, 90);
    s.rect(rect(0, 8, 16, 8), far); // frame 0: a rounded top
    s.rect(rect(3, 4, 10, 4), far);
    s.rect(rect(6, 2, 4, 2), rgb(58, 72, 112));
    s.rect(rect(16, 0, 16, 16), far); // frame 1: plain hill
    s
}

/// A row of hills drawn through a parallax camera; wide enough to fill the view at every zoom.
fn hills() -> Result<TileLayer> {
    let (top, hill) = (tile_id(0, false, false, false), tile_id(1, false, false, false));
    let (top, hill) = top.zip(hill).ok_or("no tile ids")?;
    let mut layer = TileLayer::new(60, 8, 32.0, 32.0)?;
    layer.set_offset(Vec2::new(-400.0, 200.0))?;
    for x in 0..60_u32 {
        let h = 3 + ((x % 10).abs_diff(5) + ((x * 7 + 2) % 6).abs_diff(3)) / 2;
        layer.fill_rect(x, 8 - h + 1, 1, h - 1, hill);
        layer.set(x, 8 - h, top)?;
    }
    Ok(layer)
}

/// The solid things particles meet: the ground, the fountain's basin, the rocks and the ramp, in a grid.
fn level_shapes() -> Result<SpatialGrid> {
    let mut grid = SpatialGrid::new(64.0)?;
    // The ground is wider than the world, as snow falls past its edges too.
    grid.insert(block([-1000.0, GROUND, WORLD_W + 2000.0, WORLD_H - GROUND]), 0)?;
    grid.insert(block(BASIN), 0)?;
    for r in ROCKS {
        grid.insert(block(r), 0)?;
    }
    grid.insert(Shape::segment(v(RAMP[0]), v(RAMP[1])), 0)?;
    Ok(grid)
}

/// A hash (64-bit FNV-1a) of every particle's position, size, angle and colour: the same frame gives the same text, in C
/// and Python too.
fn fingerprint<'a>(particles: impl Iterator<Item = &'a Particle>) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut add = |bytes: [u8; 4]| {
        for b in bytes {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for p in particles {
        for value in [p.pos.x, p.pos.y, p.size, p.angle] {
            add(value.to_le_bytes());
        }
        add([p.color.r, p.color.g, p.color.b, p.color.a]);
    }
    format!("{h:016x}")
}

/// Everything one tick reads: the stick, the buttons pressed and the clicks in world coordinates.
#[derive(Clone, Default)]
struct Held {
    x: f64,
    y: f64,
    explode: bool,
    local: bool,
    fountain: bool,
    snow: bool,
    collide: bool,
    zoom: i32,
    clicks: Vec<Vec2>,
}

/// A replay: the inputs to play again and the last frame they gave.
struct Replay {
    inputs: Vec<Held>,
    goal: String,
}

/// The live particles of each effect, and how many one-shot emitters are playing.
struct Counts {
    fire: usize,
    fountain: usize,
    snow: usize,
    sparks: usize,
    smoke: usize,
    one_shots: usize,
}

impl Counts {
    fn total(&self) -> usize {
        self.fire + self.fountain + self.snow + self.sparks + self.smoke
    }

    fn text(&self, between: &str) -> String {
        let all = [
            ("fire", self.fire),
            ("fountain", self.fountain),
            ("snow", self.snow),
            ("sparks", self.sparks),
            ("smoke", self.smoke),
            ("one-shots", self.one_shots),
        ];
        all.map(|(name, n)| format!("{name} {n}")).join(between)
    }
}

/// The effects, all made from the demo's seed.
struct Effects {
    fountain: Emitter,
    snow: Emitter,
    /// The flame and the sparks: drawn additive.
    glow: ParticleSet,
    /// The explosions' smoke: drawn see-through.
    smoke: ParticleSet,
    /// The flame's id in `glow`.
    flame: u32,
}

impl Effects {
    fn new(presets: &Presets, torch: P) -> Result<Effects> {
        let mut fountain = Emitter::new(presets.fountain, SEED + 1)?;
        fountain.set_position(v((BASIN[0] + BASIN[2] / 2.0, BASIN[1] - 1.0)))?;
        fountain.start();
        let mut snow = Emitter::new(presets.snow, SEED + 2)?;
        snow.start();
        let mut glow = ParticleSet::new(SEED + 3);
        let mut flame = Emitter::new(EmitterConfig { space: Space::Local, ..presets.flame }, SEED + 5)?;
        flame.set_position(v(flame_spot(torch)))?;
        flame.start();
        let flame = glow.add(flame)?;
        Ok(Effects { fountain, snow, glow, smoke: ParticleSet::new(SEED + 4), flame })
    }

    /// The torch's flame, inside its set.
    fn flame(&mut self) -> &mut Emitter {
        self.glow.get_mut(self.flame).expect("the flame is never removed")
    }

    fn print(&self) -> String {
        let (one, two) = (self.fountain.particles().iter(), self.snow.particles().iter());
        fingerprint(one.chain(two).chain(self.glow.particles()).chain(self.smoke.particles()))
    }

    fn counts(&self) -> Counts {
        let fire = self.glow.get(self.flame).map_or(0, Emitter::count);
        Counts {
            fire,
            fountain: self.fountain.count(),
            snow: self.snow.count(),
            sparks: self.glow.particle_count() - fire,
            smoke: self.smoke.particle_count(),
            one_shots: self.glow.len() - 1 + self.smoke.len(),
        }
    }
}

fn flame_spot(torch: P) -> P {
    (torch.0, torch.1 - TORCH_SIZE.1 / 2.0 - 2.0)
}

/// The fountain's frames and the hills' tiles made for a kind of target.
struct Looks {
    drops: Tiles,
    hills: Tiles,
}

/// Everything but the window: the effects, the camera and the torch.
struct Game {
    ctl: Actions,
    pads: Option<Gamepads>,
    font: Font,
    presets: Presets,
    effects: Effects,
    cam: Camera2D,
    far: TileLayer,
    level: SpatialGrid,
    looks: Option<Looks>,
    lines: Lines,
    running: bool,
    clicks: Vec<Vec2>,
    acc: f64,
    ticks: u64,
    explosions: u32,
    hits: u64,
    inputs: Vec<Held>,
    replay: Option<Replay>,
    rng: Rng,
    torch: P,
    space: Space,
    fountain_on: bool,
    snow_on: bool,
    collide_on: bool,
}

impl Game {
    fn new(pads: Option<Gamepads>) -> Result<Game> {
        let mut ctl = Actions::new();
        ctl.load(DEFAULTS)?;
        let presets = Presets::load()?;
        let mut game = Game {
            ctl,
            pads,
            font: Font::builtin(),
            effects: Effects::new(&presets, START)?,
            presets,
            cam: Camera2D::new(VIEWPORT)?,
            far: hills()?,
            level: level_shapes()?,
            looks: None,
            lines: Lines::default(),
            running: true,
            clicks: Vec::new(),
            acc: 0.0,
            ticks: 0,
            explosions: 0,
            hits: 0,
            inputs: Vec::new(),
            replay: None,
            rng: Rng::new(SEED),
            torch: START,
            space: Space::Local,
            fountain_on: true,
            snow_on: true,
            collide_on: true,
        };
        game.reset(false)?;
        Ok(game)
    }

    fn say(&mut self, line: impl Into<String>) {
        self.lines.say(line, 3);
    }

    /// Everything back to the start, from the same seeds.
    fn reset(&mut self, replaying: bool) -> Result<()> {
        (self.ticks, self.explosions, self.hits) = (0, 0, 0);
        self.inputs.clear();
        self.rng = Rng::new(SEED);
        self.torch = START;
        self.space = Space::Local;
        (self.fountain_on, self.snow_on, self.collide_on) = (true, true, true);
        let cam = &mut self.cam;
        cam.set_bounds(Some(block([0.0, 0.0, WORLD_W, WORLD_H]).aabb()))?;
        cam.set_dead_zone(Vec2::new(160.0, 100.0))?;
        cam.set_follow_speed(5.0)?;
        cam.set_zoom(1.0)?;
        cam.set_center(v((f64::from(W) / 2.0, WORLD_H / 2.0)))?;
        self.effects = Effects::new(&self.presets, self.torch)?;
        self.move_snow()?;
        for _ in 0..240 {
            self.effects.snow.update_colliding(STEP as f32, &self.level); // four seconds of snow, for a sky not empty
        }
        if !replaying {
            self.replay = None;
            self.say(format!("particles: seed {SEED}"));
        }
        Ok(())
    }

    /// The snow is made just above the camera's view (it is in world space, so made flakes stay put).
    fn move_snow(&mut self) -> Result<()> {
        let seen = self.cam.visible_world();
        let at = (f64::from(seen.center().x), f64::from(seen.min.y) - 20.0);
        Ok(self.effects.snow.set_position(v(at))?)
    }

    // ---- input and the fixed step

    /// Advances by `dt` seconds of real time in whole 1/60 s ticks.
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
        let live = Held {
            x: f64::from(self.ctl.value(id("move_x"))),
            y: f64::from(self.ctl.value(id("move_y"))),
            explode: pressed("explode"),
            local: pressed("local"),
            fountain: pressed("fountain"),
            snow: pressed("snow"),
            collide: pressed("collide"),
            zoom: i32::from(pressed("zoom_in")) - i32::from(pressed("zoom_out")),
            clicks: std::mem::take(&mut self.clicks),
        };
        let (quit, reset, presets, replay) = (pressed("quit"), pressed("reset"), pressed("presets"), pressed("replay"));
        self.running &= !quit;
        if reset {
            self.reset(false)?;
        }
        if presets {
            self.reload_presets()?;
        }
        if replay {
            self.start_replay()?;
        }
        let later = Held { x: live.x, y: live.y, ..Held::default() };
        let mut next = live;
        self.acc = (self.acc + dt).min(0.25);
        while self.acc >= STEP - 1e-9 {
            self.acc -= STEP;
            // live input is ignored while replaying
            let recorded = self.replay.as_ref().map(|r| r.inputs[self.inputs.len()].clone());
            self.tick(recorded.unwrap_or_else(|| next.clone()))?;
            next.clone_from(&later); // a press or a click counts once, in the first tick
            if self.replay.as_ref().is_some_and(|r| r.inputs.len() == self.inputs.len()) {
                self.finish_replay();
            }
        }
        Ok(())
    }

    /// Reads the preset files again and starts over with them; a broken file is reported and the old presets stay.
    fn reload_presets(&mut self) -> Result<()> {
        match Presets::load() {
            Err(e) => self.say(format!("presets not reloaded: {e}")),
            Ok(presets) => {
                self.presets = presets;
                self.reset(false)?;
                self.say("presets reloaded from presets/");
            }
        }
        Ok(())
    }

    fn start_replay(&mut self) -> Result<()> {
        if self.replay.is_some() || self.inputs.is_empty() {
            return Ok(());
        }
        let goal = self.effects.print();
        let inputs = std::mem::take(&mut self.inputs);
        self.reset(true)?;
        self.say(format!("replaying {} ticks from seed {SEED}", inputs.len()));
        self.replay = Some(Replay { inputs, goal });
        Ok(())
    }

    fn finish_replay(&mut self) {
        let Some(Replay { inputs, goal }) = self.replay.take() else { return };
        let got = self.effects.print();
        let same = if got == goal { "the same frame" } else { "a DIFFERENT frame" };
        self.say(format!("replay of {} ticks: {same} ({got})", inputs.len()));
    }

    /// One fixed step, reading only `held`.
    fn tick(&mut self, held: Held) -> Result<()> {
        self.ticks += 1;
        if held.local {
            self.space = if self.space == Space::Local { Space::World } else { Space::Local };
            let space = self.space;
            let flame = self.effects.flame();
            flame.set_config(EmitterConfig { space, ..*flame.config() })?; // live particles keep going as they were
            self.say(format!("flame in {} space", space_name(space)));
        }
        if held.fountain {
            self.fountain_on = !self.fountain_on;
            switch(&mut self.effects.fountain, self.fountain_on);
            self.say(format!("fountain {}", on(self.fountain_on)));
        }
        if held.snow {
            self.snow_on = !self.snow_on;
            switch(&mut self.effects.snow, self.snow_on);
            self.say(format!("snow {}", on(self.snow_on)));
        }
        if held.collide {
            self.collide_on = !self.collide_on;
            self.say(format!("collision {}", on(self.collide_on)));
        }
        if held.zoom != 0 {
            let z = (f64::from(self.cam.zoom()) * ZOOM_STEP.powi(held.zoom)).clamp(ZOOM_MIN, ZOOM_MAX);
            self.cam.zoom_about(self.cam.world_to_screen(v(self.torch)), z as f32)?;
        }
        let (half_w, half_h) = (TORCH_SIZE.0 / 2.0, TORCH_SIZE.1 / 2.0);
        self.torch = (
            (self.torch.0 + held.x * TORCH_SPEED * STEP).clamp(half_w, WORLD_W - half_w),
            (self.torch.1 + held.y * TORCH_SPEED * STEP).clamp(60.0, GROUND - half_h),
        );
        let spot = v(flame_spot(self.torch));
        self.effects.flame().set_position(spot)?; // in local space this carries the live flame along
        if held.explode {
            self.explode(spot)?;
        }
        for &at in &held.clicks {
            self.explode(at)?;
        }
        self.inputs.push(held);
        self.cam.follow(v(self.torch))?;
        self.cam.update(STEP as f32);
        self.move_snow()?;
        let (dt, all) = (STEP as f32, &mut self.effects);
        if self.collide_on {
            all.fountain.update_colliding(dt, &self.level);
            all.snow.update_colliding(dt, &self.level);
            all.glow.update_colliding(dt, &self.level); // the sparks bounce; the flame's preset has no collision
            self.hits = all.fountain.hits() + all.snow.hits();
        } else {
            all.fountain.update(dt); // nothing collides
            all.snow.update(dt);
            all.glow.update(dt);
        }
        all.smoke.update(dt);
        Ok(())
    }

    /// Two one-shot effects; the palette comes from the seeded Rng, so a replay picks the same ones.
    fn explode(&mut self, at: Vec2) -> Result<()> {
        let palette = PALETTES[self.rng.below(PALETTES.len() as u32) as usize];
        let mut sparks = self.presets.sparks;
        sparks.colors[..palette.len()].copy_from_slice(&palette);
        sparks.color_count = palette.len() as u8;
        self.effects.smoke.spawn(self.presets.smoke, at)?;
        self.effects.glow.spawn(sparks, at)?;
        self.explosions += 1;
        Ok(())
    }

    // ---- drawing (the same calls on a surface or a GPU canvas)

    fn draw_on(&mut self, target: &mut Target) -> Result<()> {
        if self.looks.is_none() {
            self.looks = Some(Looks {
                drops: target.tile_set(&make_drops(), DROP as u32, DROP as u32)?,
                hills: target.tile_set(&make_hill_sheet(), FRAME, FRAME)?,
            });
        }
        let Some(looks) = &self.looks else { return Ok(()) };
        let (cam, all) = (&self.cam, &self.effects);
        let place = |area: Aabb| cam.world_rect_to_screen(area);
        target.set_clip(None);
        target.fill(rgb(12, 12, 20));
        target.set_clip(Some(cam.viewport()));
        target.fill(rgb(24, 30, 58));
        target.tiles(&self.far, &looks.hills, &cam.parallax(HILLS, HILLS)?);
        target.rect(place(block([0.0, GROUND, WORLD_W, WORLD_H - GROUND]).aabb()), GROUND_COLOR);
        target.rect(place(block(BASIN).aabb()), rgb(90, 90, 110));
        for r in ROCKS {
            target.rect(place(block(r).aabb()), GROUND_COLOR);
        }
        let [a, b] = RAMP.map(|at| {
            let (x, y) = p(cam.world_to_screen(v(at)));
            (half_up(x), half_up(y))
        });
        target.line(a, b, half_up(3.0 * f64::from(cam.zoom())).max(2) as f32, rgb(150, 140, 170));
        target.sprite_particles(all.fountain.particles(), &looks.drops, 4, cam);
        target.particles(all.smoke.particles(), ParticleShape::Square, BlendMode::Alpha, cam);
        let ((x, y), (w, h)) = (self.torch, TORCH_SIZE);
        target.rect(place(block([x - w / 2.0, y - h / 2.0, w, h]).aabb()), rgb(120, 80, 50));
        target.particles(all.glow.particles(), ParticleShape::Disc, BlendMode::Add, cam);
        target.particles(all.snow.particles(), ParticleShape::Disc, BlendMode::Alpha, cam);
        target.set_clip(None);
        self.draw_hud(target);
        Ok(())
    }

    fn draw_hud(&mut self, target: &mut Target) {
        let help = "move: arrows/WASD   explode: Space/click   flame space: L   fountain: F   snow: N   collide: C   \
                    zoom: = -   replay: T   reset: R   presets: P";
        let counts = self.effects.counts();
        let mut status = format!(
            "{}  total {}  flame {}  zoom {:.2}  collision {} ({} fountain/snow hits)",
            counts.text("  "),
            counts.total(),
            space_name(self.space),
            self.cam.zoom(),
            on(self.collide_on),
            self.hits
        );
        if let Some(replay) = &self.replay {
            status += &format!("  REPLAY {}/{}", self.inputs.len(), replay.inputs.len());
        }
        target.text(&mut self.font, help, (12, 6), 13.0, GOLD);
        target.text(&mut self.font, &status, (12, 25), 13.0, DIM);
        if let Some(line) = self.lines.last.last() {
            target.text(&mut self.font, cut(line, 80), (12, HUD + 6), 13.0, rgb(235, 235, 245));
        }
    }
}

fn on(yes: bool) -> &'static str {
    if yes {
        "on"
    } else {
        "off"
    }
}

fn space_name(space: Space) -> &'static str {
    match space {
        Space::Local => "local",
        Space::World => "world",
    }
}

fn switch(emitter: &mut Emitter, on: bool) {
    if on {
        emitter.start();
    } else {
        emitter.stop();
    }
}

impl demo_common::Game for Game {
    fn handle(&mut self, e: &InputEvent) -> bool {
        match e.kind {
            BK_EV_QUIT => self.running = false,
            BK_EV_MOUSEDOWN if e.a == 1 => {
                let r = VIEWPORT;
                if (r.x..r.x + r.w).contains(&e.b) && (r.y..r.y + r.h).contains(&e.c) {
                    let at = v((f64::from(e.b), f64::from(e.c)));
                    self.clicks.push(self.cam.screen_to_world(at));
                }
            }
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

    /// Where everything is, for a script's log; the fingerprint stands for every particle.
    fn state(&mut self) -> String {
        let ((x, y), (cx, cy)) = (self.torch, p(self.cam.center()));
        let mut flags = String::new();
        for (name, yes) in [('f', self.fountain_on), ('s', self.snow_on), ('c', self.collide_on)] {
            if yes {
                flags.push(name);
            }
        }
        format!(
            "tick {}: torch {x:.3}, {y:.3}, camera {cx:.3}, {cy:.3} zoom {:.4}, {}, flame {}, on [{flags}], hits {}, \
             explosions {}, frame {}, running: {}",
            self.ticks,
            self.cam.zoom(),
            self.effects.counts().text(" "),
            space_name(self.space),
            self.hits,
            self.explosions,
            self.effects.print(),
            if self.running { "yes" } else { "no" }
        )
    }

    fn draw(&mut self, target: &mut Target) {
        if let Err(e) = self.draw_on(target) {
            self.say(format!("the drawing stopped: {e}"));
            self.running = false;
        }
    }
}

fn start() -> Result<()> {
    let o = Options::read();
    let size = (W as u32, H as u32);
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        let mut game = Game::new(None)?;
        play(&mut golden, &std::fs::read_to_string(beside("particles", "particles_demo.txt"))?, &mut game, size)?;
        return golden.close();
    }
    let mut game = Game::new(Some(Gamepads::new()))?;
    let names: Vec<&str> = game.ctl.ids().filter_map(|id| game.ctl.name(id)).collect();
    println!("actions: {}", names.join(", "));
    let stats = run_game(&o, "brightkiln particles", &WindowOptions::new(size.0, size.1), &mut game)?;
    let particles = game.effects.counts().total();
    println!("ticks: {}, explosions: {}, particles: {particles}", game.ticks, game.explosions);
    println!("{}", stats.summary());
    Ok(())
}

fn main() {
    finish(start());
}
