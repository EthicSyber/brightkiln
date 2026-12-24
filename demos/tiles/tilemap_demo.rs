//! Camera and tilemap demo: a scrolling platformer drawn from tile layers through a `Camera2D`.
//!
//!     cargo run --release --example tilemap_demo                          # software window, callback loop
//!     cargo run --release --example tilemap_demo -- --poll                # game-style polling loop instead
//!     cargo run --release --features gpu --example tilemap_demo -- --gpu  # GPU window (either loop)
//!
//! Walk with the arrows, A/D, the left stick or the d-pad; jump with Space, Z or the bottom face button. Zoom with =
//! and - (or the shoulder buttons, or the mouse wheel): the zoom keeps the point under the mouse where it is. P turns pixel
//! snapping on and off, B shows or hides the backgrounds, F1 (or the pad's View/Back button) the debug view (collision
//! rectangles and chunk edges), and a left click names the tile under the mouse. R resets; Esc quits. `--frames N` quits
//! after N frames; `--log-stalls` prints any long pause between frames; `--out FOLDER` opens no window: it plays
//! tilemap_demo.txt, a script of keys and clicks, and writes pictures and a log.
//!
//! Cracked blocks crumble a moment after you stand on them and grow back a few seconds later (once you are out of the
//! way). Three sets of them: a bridge over a bottomless chasm, stepping stones over spikes, and part of a roof that drops
//! you into a hidden attic. Falling out of the level or touching spikes sends you back to the last checkpoint flag, and
//! every crumbled block grows back. A floating ledge near the start leads up to the platforms and over the rooftops.
//!
//! How it is built: the level is a tile layer loaded from tile text (`tilemap_level.txt`, beside this file), with
//! flipped and turned tiles: grass underneath platforms (flipped top to bottom), grass on walls (quarter turns), corner
//! tiles mirrored four ways and one sign pointing four ways. A background layer (clouds and bushes) is built in code and
//! drawn faded, and cover layers hide the secret room and the attic until the player is inside, when they fade out and
//! are hidden. The tile set's sheet is drawn by the demo, so no image files are needed; its 16 x 16 frames stretch to
//! fill 32 x 32 cells.
//!
//! The camera follows the player with a dead zone and a follow speed, is kept inside the level's `world_bounds`, zooms
//! about the mouse with `zoom_about`, and shakes when the player lands hard or dies (with a fixed seed, so the same
//! inputs give the same shake). Coins are sprites placed with `Camera2D::place`, which also says which ones are off
//! screen and can be skipped. Behind the level, a far layer of hills is drawn through `Camera2D::parallax` at (0.5, 0.5)
//! and distant clouds are placed through one at (0.25, 0.25), so they scroll slower than the level.
//!
//! The level's solid tiles (crumbling blocks included) are kept in a `collide::World` as static rectangles by a
//! `TileCollider`, which merges them chunk by chunk. When a block crumbles or grows back the demo changes the cell,
//! calls `invalidate` and `sync_world`, and only that chunk's rectangles are replaced. While a block is about to fall it
//! shivers by flipping its tile, which leaves the cell just as solid, so the collider needs no rebuild for that. `owns`
//! tells whether the floor under the player is the level. The player is a kinematic body moved with move-and-slide, and
//! the game runs on a fixed 1/60 s step.
//!
//! Particles (`brightkiln::particles`) add three one-shot effects, each made with `ParticleSet::spawn` and gone by itself
//! once its particles have died: dust puffs up from the player's feet on a landing (more the faster the fall), debris
//! tumbles out of a block as it crumbles and bounces on the tiles below (its config has `Collision::Bounce`, and the
//! dust set is updated with the grid of the level's `World`), and a collected coin sparkles. Dust and debris are
//! see-through squares; the sparkle is drawn additive, so it glows. The sets are seeded from the demo's seed and made
//! afresh on a reset, so the same inputs give the same particles.

#[path = "../common/demo_common.rs"]
mod demo_common;

use brightkiln::actions::Actions;
use brightkiln::camera::Camera2D;
use brightkiln::collide::{overlaps, Aabb, BodyDef, BodyId, BodyKind, QueryFilter, Shape, SlideOptions, SlideResult};
use brightkiln::collide::{Vec2, World};
use brightkiln::gamepad::Gamepads;
use brightkiln::particles::{Collision, EmitterConfig, ParticleSet, ParticleShape, SpawnShape, BK_MAX_COLOR_STOPS};
use brightkiln::tiles::{
    tile_frame, tile_id, SolidTiles, TileBodyOptions, TileCollider, TileLayer, BK_TILE_DIAG, BK_TILE_FLIP_X,
    BK_TILE_FLIP_Y,
};
use brightkiln::{BlendMode, BlitOptions, Color, Font, InputEvent, Rect, Surface, WindowOptions};
use brightkiln::{BK_EV_MOUSEDOWN, BK_EV_MOUSEMOTION, BK_EV_MOUSEWHEEL, BK_EV_QUIT};
use demo_common::{
    beside, cut, finish, half_up, play, rect, rgb, rgba, run_game, Golden, Lines, Options, Picture, Result, Target,
    Tiles,
};
use std::collections::BTreeMap;

const W: i32 = 960;
const H: i32 = 600;
const HUD: i32 = 44;
const VIEWPORT: Rect = rect(0, HUD, W, H - HUD);
const STEP: f64 = 1.0 / 60.0;
const FRAME: i32 = 16; // tile frames in the sheet are 16 x 16 pixels...
const TILE: f64 = 32.0; // ...and stretch to fill the level's 32 x 32 cells

// Frame numbers (tile id = frame + 1).
const GRASS: u32 = 0;
const DIRT: u32 = 1;
const BRICK: u32 = 2;
const CORNER: u32 = 3;
const SIGN: u32 = 4;
const BUSH: u32 = 5;
const CLOUD: u32 = 6;
const COVER: u32 = 7;
const CRUMBLE: u32 = 8;
const SPIKES: u32 = 9;
const FLAG: u32 = 10;
const HILL_TOP: u32 = 11;
const HILL: u32 = 12;
const SOLID: [u32; 5] = [GRASS, DIRT, BRICK, CORNER, CRUMBLE];

const DIM: Color = rgb(150, 160, 190);
const GOLD: Color = rgb(255, 220, 90);
const HOT: Color = rgb(250, 120, 70);
const DISTANT_CLOUD: Color = rgb(214, 230, 246);

const RUN: f64 = 230.0;
const GRAVITY: f64 = 1500.0;
const FALL_MAX: f64 = 900.0;
const JUMP: f64 = 600.0;
const JUMP_CUT: f64 = 240.0;
const COYOTE: f64 = 0.08;
/// Falling faster than this shakes the camera.
const HARD_LANDING: f64 = 650.0;
/// Landing faster than this puffs up dust.
const DUST_SPEED: f64 = 300.0;
const PLAYER_SIZE: (f64, f64) = (20.0, 28.0);
const START: P = (80.0, 590.0);
const ZOOM_STEP: f64 = 1.25;
const ZOOM_MIN: f64 = 0.5;
const ZOOM_MAX: f64 = 4.0;
const SHAKE_SEED: u32 = 2026;
/// The secret room's cells: x, y, width, height.
const SECRET: [u32; 4] = [46, 12, 13, 7];
/// The hidden attic's cells, under the crumbling part of its roof.
const ATTIC: [u32; 4] = [50, 9, 8, 2];
/// A cover's opacity per tick.
const FADE: u8 = 15;
/// The collider's chunk size in cells.
const CHUNK: u32 = 16;
/// A block stood on falls this many ticks later (0.35 s)...
const CRUMBLE_TICKS: u32 = 21;
/// ...and grows back this many ticks after that (3 s), once nothing is in the way.
const REGROW_TICKS: u32 = 180;
/// A crumbling block flips its tile every so many ticks.
const SHIVER: u32 = 3;
// Parallax factors: the hills, the distant clouds.
const FAR: f32 = 0.5;
const DISTANT: f32 = 0.25;
const DISTANT_CLOUDS: [P; 7] =
    [(-260.0, -60.0), (-40.0, 10.0), (180.0, -90.0), (420.0, -20.0), (640.0, -70.0), (860.0, 0.0), (1080.0, -50.0)];
const COINS: [P; 13] = [
    (160.0, 365.0),
    (380.0, 460.0),
    (620.0, 365.0),
    (900.0, 270.0),
    (1120.0, 365.0),
    (1280.0, 430.0),
    (736.0, 655.0),
    (976.0, 560.0),
    (1500.0, 590.0),
    (1600.0, 590.0),
    (1700.0, 590.0),
    (1800.0, 590.0),
    (1776.0, 336.0),
];

const DEFAULTS: &str = "\
axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
button jump = key space, key z, pad south
button zoom_in = key equals, key kp_plus, pad right_shoulder
button zoom_out = key minus, key kp_minus, pad left_shoulder
button snap = key p
button background = key b
button debug = key f1, pad back
button reset = key r, pad start
button quit = key escape
";

/// A point or a direction in the demo's own arithmetic (the library's are `f32`).
type P = (f64, f64);
type Cell = (u32, u32);

fn v(p: P) -> Vec2 {
    Vec2::new(p.0 as f32, p.1 as f32)
}

fn p(v: Vec2) -> P {
    (f64::from(v.x), f64::from(v.y))
}

fn block(x: f64, y: f64, w: f64, h: f64) -> Shape {
    Shape::rect(x as f32, y as f32, w as f32, h as f32)
}

/// A box's corner and size.
fn xywh(b: Aabb) -> (f64, f64, f64, f64) {
    let ((x0, y0), (x1, y1)) = (p(b.min), p(b.max));
    (x0, y0, x1 - x0, y1 - y0)
}

/// The id of a frame drawn as it is.
fn plain(frame: u32) -> u32 {
    tile_id(frame, false, false, false).expect("frames are small numbers")
}

fn mirrored(frame: u32, on: bool) -> u32 {
    tile_id(frame, on, false, false).expect("frames are small numbers")
}

/// The tile set's image: thirteen 16 x 16 frames in a 4 x 4 grid, drawn here. Each tile is lopsided on purpose, so
/// flipped and turned copies look different.
fn make_sheet() -> Surface {
    let mut s = Surface::new(4 * FRAME as u32, 4 * FRAME as u32);
    let mut at = |frame: u32, x: i32, y: i32, w: i32, h: i32, color: Color| {
        let (fx, fy) = ((frame % 4) as i32 * FRAME, (frame / 4) as i32 * FRAME);
        s.rect(rect(fx + x, fy + y, w, h), color);
    };
    let (brown, dark, green, light) = (rgb(130, 84, 50), rgb(98, 62, 38), rgb(70, 170, 70), rgb(130, 210, 110));
    at(GRASS, 0, 0, 16, 16, brown); // grass on top of dirt
    at(GRASS, 0, 0, 16, 5, green);
    for x in [1, 6, 11] {
        at(GRASS, x, 5, 2, 2, green);
        at(GRASS, x + 2, 0, 2, 2, light);
    }
    at(DIRT, 0, 0, 16, 16, brown);
    for (x, y) in [(2, 3), (9, 2), (5, 9), (12, 11), (3, 13)] {
        at(DIRT, x, y, 2, 2, dark);
    }
    let mortar = rgb(80, 80, 92);
    at(BRICK, 0, 0, 16, 16, rgb(120, 120, 132));
    at(BRICK, 0, 0, 16, 1, mortar);
    at(BRICK, 0, 8, 16, 1, mortar);
    at(BRICK, 4, 1, 1, 7, mortar);
    at(BRICK, 12, 9, 1, 7, mortar);
    at(CORNER, 0, 0, 16, 16, brown); // grass along the top and the left: a top-left corner
    at(CORNER, 0, 0, 16, 5, green);
    at(CORNER, 0, 0, 5, 16, green);
    at(CORNER, 1, 1, 3, 3, light);
    let arrow = rgb(240, 200, 70);
    at(SIGN, 7, 9, 2, 7, rgb(110, 80, 50)); // a sign on a post, its arrow pointing right
    at(SIGN, 2, 3, 9, 4, arrow);
    at(SIGN, 11, 1, 2, 8, arrow);
    at(SIGN, 13, 3, 2, 4, arrow);
    at(BUSH, 2, 8, 12, 8, rgb(50, 120, 60));
    at(BUSH, 4, 5, 8, 4, rgb(60, 140, 70));
    at(CLOUD, 1, 7, 14, 6, rgb(245, 248, 255));
    at(CLOUD, 4, 4, 7, 4, rgb(245, 248, 255));
    at(COVER, 0, 0, 16, 16, rgb(70, 66, 80));
    at(COVER, 0, 0, 16, 1, rgb(52, 48, 60));
    at(COVER, 0, 8, 16, 1, rgb(52, 48, 60));
    at(CRUMBLE, 0, 0, 16, 16, rgb(150, 112, 78)); // a cracked block, lopsided so its flips show as a shiver
    at(CRUMBLE, 0, 0, 16, 2, rgb(180, 140, 100));
    for (x, y, w, h) in [(3, 2, 1, 6), (4, 7, 4, 1), (8, 7, 1, 5), (12, 3, 1, 4), (2, 11, 3, 1)] {
        at(CRUMBLE, x, y, w, h, rgb(92, 64, 44));
    }
    for x in [0, 4, 8, 12] {
        // spikes along the bottom half
        at(SPIKES, x + 1, 12, 2, 4, rgb(200, 200, 214));
        at(SPIKES, x + 1, 9, 1, 3, rgb(230, 230, 240));
        at(SPIKES, x + 2, 9, 1, 3, rgb(150, 150, 166));
    }
    at(FLAG, 2, 1, 2, 15, rgb(90, 70, 50)); // a pole and a pennant
    at(FLAG, 4, 2, 9, 5, rgb(230, 70, 80));
    at(FLAG, 4, 7, 5, 2, rgb(230, 70, 80));
    let (far, top) = (rgb(88, 132, 168), rgb(104, 150, 182));
    at(HILL_TOP, 0, 8, 16, 8, far); // a rounded hill top, then plain hill below it
    at(HILL_TOP, 3, 4, 10, 4, far);
    at(HILL_TOP, 6, 2, 4, 2, far);
    at(HILL_TOP, 6, 2, 4, 1, top);
    at(HILL, 0, 0, 16, 16, far);
    s
}

fn make_coin() -> Surface {
    let mut s = Surface::new(12, 12);
    s.circle(6, 6, 6, rgb(230, 170, 40));
    s.circle(6, 6, 4, GOLD);
    s
}

fn make_distant_cloud() -> Surface {
    let mut s = Surface::new(64, 22);
    for (x, y, r) in [(14, 14, 8), (28, 10, 10), (44, 12, 9), (54, 15, 7)] {
        s.circle(x, y, r, DISTANT_CLOUD);
    }
    s.rect(rect(8, 14, 50, 8), DISTANT_CLOUD);
    s
}

/// An effect's colours over a particle's life (the last ones left as they are).
fn stops(colors: &[Color]) -> ([Color; BK_MAX_COLOR_STOPS], u8) {
    let mut all = EmitterConfig::default().colors;
    all[..colors.len()].copy_from_slice(colors);
    (all, colors.len() as u8)
}

/// A puff of dust at the feet: more, and faster, the harder the landing.
fn dust_config(speed: f64) -> EmitterConfig {
    let (colors, color_count) = stops(&[rgba(214, 200, 176, 210), rgba(170, 156, 136, 0)]);
    EmitterConfig {
        shape: SpawnShape::Rect { w: PLAYER_SIZE.0 as f32, h: 2.0 },
        rate: 0.0,
        burst: 30.min(6 + ((speed - DUST_SPEED) / 25.0) as u32),
        duration: 0.02,
        direction: 270.0,
        spread: 150.0,
        speed: (30.0, (40.0 + speed / 8.0) as f32),
        gravity: Vec2::new(0.0, 260.0),
        drag: 3.0,
        life: (0.3, 0.6),
        size_start: (3.0, 5.0),
        size_end: (1.0, 2.0),
        colors,
        color_count,
        ..EmitterConfig::default()
    }
}

/// Bits of a crumbling block, from anywhere in its cell, falling away and bouncing on whatever is below.
fn debris_config(size: f64) -> EmitterConfig {
    let (colors, color_count) = stops(&[rgb(180, 140, 100), rgb(150, 112, 78), rgba(92, 64, 44, 0)]);
    EmitterConfig {
        shape: SpawnShape::Rect { w: size as f32, h: size as f32 },
        rate: 0.0,
        burst: 14,
        duration: 0.02,
        direction: 270.0,
        spread: 120.0,
        speed: (40.0, 140.0),
        gravity: Vec2::new(0.0, 900.0),
        life: (0.6, 1.0),
        size_start: (4.0, 7.0),
        size_end: (3.0, 5.0),
        colors,
        color_count,
        collision: Collision::Bounce,
        restitution: 0.35,
        friction: 0.4,
        ..EmitterConfig::default()
    }
}

/// A ring of gold glints where a coin was.
fn sparkle_config() -> EmitterConfig {
    let (colors, color_count) = stops(&[rgb(255, 245, 170), rgba(255, 200, 60, 0)]);
    EmitterConfig {
        shape: SpawnShape::Ring { r: 8.0 },
        rate: 0.0,
        burst: 16,
        duration: 0.02,
        spread: 360.0,
        speed: (20.0, 60.0),
        drag: 2.0,
        life: (0.3, 0.6),
        size_start: (3.0, 4.0),
        size_end: (1.0, 1.0),
        colors,
        color_count,
        ..EmitterConfig::default()
    }
}

/// An empty layer the size of the level.
fn layer_like(level: &TileLayer) -> Result<TileLayer> {
    let (tw, th) = level.tile_size();
    Ok(TileLayer::new(level.width(), level.height(), tw, th)?)
}

/// A layer of clouds and bushes the size of the level, drawn behind it at reduced opacity.
fn background(level: &TileLayer) -> Result<TileLayer> {
    let mut bg = layer_like(level)?;
    for (x, y) in [(4, 3), (13, 2), (21, 5), (33, 3), (41, 6), (50, 2), (56, 4)] {
        bg.fill_rect(x, y, 2, 1, plain(CLOUD));
        bg.set(x + 1, y, mirrored(CLOUD, true))?; // the cloud's right half: its left half mirrored
    }
    for x in [2, 7, 15, 30, 31, 44] {
        bg.set(x, 18, plain(BUSH))?;
    }
    bg.set_opacity(150);
    Ok(bg)
}

/// The far layer: a row of hills, drawn through a parallax camera at `FAR`. It starts left of world x 0 and runs past the
/// level's width, so the hills fill the view at every zoom (a parallax view covers less of the world).
fn hills(level: &TileLayer) -> Result<TileLayer> {
    let (tw, th) = level.tile_size();
    let mut layer = TileLayer::new(64, 10, tw, th)?;
    layer.set_offset(Vec2::new(-512.0, 192.0))?;
    for x in 0..64_u32 {
        let h = 4 + ((x % 12).abs_diff(6) + ((x * 5 + 3) % 8).abs_diff(4)) / 3; // 4 to 7 cells tall, bumpy
        layer.fill_rect(x, 10 - h + 1, 1, h - 1, plain(HILL));
        layer.set(x, 10 - h, plain(HILL_TOP))?;
    }
    Ok(layer)
}

/// A room hidden by a cover layer until the player is inside.
struct Room {
    area: Shape,
    cover: TileLayer,
    found: &'static str,
}

impl Room {
    fn new(level: &TileLayer, [x, y, w, h]: [u32; 4], found: &'static str) -> Result<Room> {
        let mut cover = layer_like(level)?;
        cover.fill_rect(x, y, w, h, plain(COVER));
        let (x, y, w, h) = (f64::from(x), f64::from(y), f64::from(w), f64::from(h));
        Ok(Room { area: block(x * TILE, y * TILE, w * TILE, h * TILE), cover, found })
    }
}

fn flags(id: u32) -> String {
    let mut names = String::new();
    for (name, bit) in [('x', BK_TILE_FLIP_X), ('y', BK_TILE_FLIP_Y), ('d', BK_TILE_DIAG)] {
        if id & bit != 0 {
            names.push(name);
        }
    }
    if names.is_empty() {
        "none".into()
    } else {
        names
    }
}

/// The tile set and sprites made for a kind of target.
struct Looks {
    tiles: Tiles,
    coin: Picture,
    cloud: Picture,
}

/// Everything but the window: the layers, the camera, the World, the collider and the player.
struct Game {
    ctl: Actions,
    pads: Option<Gamepads>,
    font: Font,
    world: World,
    cam: Camera2D,
    sheet: Surface,
    coin_image: Surface,
    cloud_image: Surface,
    looks: Option<Looks>,
    lines: Lines,
    running: bool,
    debug: bool,
    mouse: Option<(i32, i32)>,
    wheel: f64,
    acc: f64,
    ticks: u64,
    level: TileLayer,
    bg: TileLayer,
    far: TileLayer,
    rooms: [Room; 2],
    walls: TileCollider,
    dust: ParticleSet,
    sparkle: ParticleSet,
    /// Every crumbling block of the level, with its tile id.
    crumbles: BTreeMap<Cell, u32>,
    /// Ticks left until a block falls, and until it grows back.
    crumbling: BTreeMap<Cell, u32>,
    gone: BTreeMap<Cell, u32>,
    player: BodyId,
    vel: P,
    grounded: bool,
    coyote: f64,
    checkpoint: P,
    deaths: u32,
    coins: Vec<P>,
    score: usize,
    shown: usize,
}

impl Game {
    fn new(pads: Option<Gamepads>) -> Result<Game> {
        let mut ctl = Actions::new();
        ctl.load(DEFAULTS)?;
        let level = TileLayer::load(beside("tiles", "tilemap_level.txt"))?;
        let mut lines = Lines::default();
        lines.say(format!("level: {}x{} cells of {:.0}", level.width(), level.height(), level.tile_size().0), 3);
        let crumbles = (0..)
            .zip(level.tiles())
            .filter(|(_, &id)| tile_frame(id) == Some(CRUMBLE))
            .map(|(i, &id)| ((i % level.width(), i / level.width()), id))
            .collect();
        let mut world = World::new(128.0)?;
        let hero = block(0.0, 0.0, PLAYER_SIZE.0, PLAYER_SIZE.1);
        let mut game = Game {
            ctl,
            pads,
            font: Font::builtin(),
            player: world.add(&BodyDef::new(BodyKind::Kinematic, hero))?, // (reset makes another)
            world,
            cam: Camera2D::new(VIEWPORT)?,
            sheet: make_sheet(),
            coin_image: make_coin(),
            cloud_image: make_distant_cloud(),
            looks: None,
            lines,
            running: true,
            debug: false,
            mouse: None,
            wheel: 0.0,
            acc: 0.0,
            ticks: 0,
            bg: background(&level)?,
            far: hills(&level)?,
            rooms: [
                Room::new(&level, SECRET, "found the secret room")?,
                Room::new(&level, ATTIC, "found the hidden attic")?,
            ],
            walls: TileCollider::new(&level, SolidTiles::frames(&SOLID), CHUNK)?,
            level,
            dust: ParticleSet::new(SHAKE_SEED),
            sparkle: ParticleSet::new(SHAKE_SEED + 1),
            crumbles,
            crumbling: BTreeMap::new(),
            gone: BTreeMap::new(),
            vel: (0.0, 0.0),
            grounded: false,
            coyote: 0.0,
            checkpoint: START,
            deaths: 0,
            coins: Vec::new(),
            score: 0,
            shown: 0,
        };
        game.reset()?;
        Ok(game)
    }

    fn say(&mut self, line: impl Into<String>) {
        self.lines.say(line, 3);
    }

    fn reset(&mut self) -> Result<()> {
        for (&(x, y), &id) in &self.crumbles {
            self.level.set(x, y, id)?;
        }
        self.crumbling.clear();
        self.gone.clear();
        self.world.clear(); // this also removes the old collider's bodies, so a new collider starts afresh
        self.walls = TileCollider::new(&self.level, SolidTiles::frames(&SOLID), CHUNK)?;
        self.sync()?;
        self.dust = ParticleSet::new(SHAKE_SEED); // dust and debris: see-through squares
        self.sparkle = ParticleSet::new(SHAKE_SEED + 1); // coin glints: additive discs
        let (w, h) = PLAYER_SIZE;
        let shape = block(START.0 - w / 2.0, START.1 - h / 2.0, w, h);
        self.player = self.world.add(&BodyDef::new(BodyKind::Kinematic, shape))?;
        (self.vel, self.grounded, self.coyote) = ((0.0, 0.0), false, 0.0);
        (self.checkpoint, self.deaths, self.score, self.shown) = (START, 0, 0, 0);
        self.coins = COINS.to_vec();
        let start = v(self.position());
        let cam = &mut self.cam;
        cam.set_bounds(Some(self.level.world_bounds()))?; // the view never leaves the level
        cam.set_dead_zone(Vec2::new(120.0, 80.0))?;
        cam.set_follow_speed(6.0)?;
        cam.set_shake_seed(SHAKE_SEED); // the same inputs give the same shake
        cam.stop_shake();
        cam.set_zoom(1.0)?;
        cam.set_pixel_snap(true);
        cam.set_center(start)?; // on the player, at once
        for room in &mut self.rooms {
            room.cover.set_opacity(255);
            room.cover.set_visible(true);
        }
        self.show_backgrounds(true);
        self.say(format!("start: {} solid rectangles from the level's tiles", self.walls.rects().len()));
        Ok(())
    }

    /// Brings the World's rectangles up to date with the level's tiles.
    fn sync(&mut self) -> Result<()> {
        Ok(self.walls.sync_world(&self.level, &mut self.world, &TileBodyOptions::default())?)
    }

    fn position(&self) -> P {
        p(self.world.position(self.player).unwrap_or(Vec2::ZERO))
    }

    fn body(&self) -> Shape {
        *self.world.shape(self.player).expect("the player is always in the world")
    }

    /// Puts the player's centre at `at`, standing still.
    fn place(&mut self, at: P) {
        self.world.set_position(self.player, v(at));
        (self.vel, self.grounded, self.coyote) = ((0.0, 0.0), false, 0.0);
    }

    fn show_backgrounds(&mut self, shown: bool) {
        self.bg.set_visible(shown);
        self.far.set_visible(shown);
    }

    // ---- input and the fixed step

    /// Names the tile under a screen point.
    fn inspect(&mut self, (x, y): (i32, i32)) {
        let at = v((f64::from(x), f64::from(y)));
        let view = VIEWPORT;
        let shown = block(f64::from(view.x), f64::from(view.y), f64::from(view.w), f64::from(view.h));
        if !shown.contains_point(at) {
            return;
        }
        let Some((x, y)) = self.level.cell_at(self.cam.screen_to_world(at)) else {
            self.say("outside the level");
            return;
        };
        let id = self.level.get(x, y).unwrap_or(0);
        match tile_frame(id) {
            None => self.say(format!("cell ({x}, {y}): empty")),
            Some(frame) => self.say(format!("cell ({x}, {y}): id {id:#x}, frame {frame}, flags {}", flags(id))),
        }
    }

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
        let (debug, snap, background, reset) =
            (pressed("debug"), pressed("snap"), pressed("background"), pressed("reset"));
        let notches = self.wheel + f64::from(u8::from(pressed("zoom_in"))) - f64::from(u8::from(pressed("zoom_out")));
        let (mut jump, mut cut) = (pressed("jump"), self.ctl.released(id("jump")));
        self.running &= !pressed("quit");
        if debug {
            self.debug = !self.debug;
            self.say(format!("debug view {}", on(self.debug)));
        }
        if snap {
            self.cam.set_pixel_snap(!self.cam.pixel_snap());
            self.say(format!("pixel snap {}", on(self.cam.pixel_snap())));
        }
        if background {
            self.show_backgrounds(!self.bg.visible());
            self.say(format!("backgrounds {}", if self.bg.visible() { "shown" } else { "hidden" }));
        }
        if reset {
            self.reset()?;
        }
        self.wheel = 0.0;
        if notches != 0.0 {
            self.zoom_by(ZOOM_STEP.powf(notches))?;
        }
        self.acc = (self.acc + dt).min(0.25);
        while self.acc >= STEP - 1e-9 {
            self.acc -= STEP;
            self.tick(jump, cut)?;
            (jump, cut) = (false, false); // an edge counts once, in the first tick
        }
        Ok(())
    }

    /// Zooms about the mouse when it is over the view, else about the player.
    fn zoom_by(&mut self, factor: f64) -> Result<()> {
        let r = VIEWPORT;
        let over = self.mouse.filter(|m| (r.x..r.x + r.w).contains(&m.0) && (r.y..r.y + r.h).contains(&m.1));
        let anchor = match over {
            Some((x, y)) => (f64::from(x), f64::from(y)),
            None => p(self.cam.world_to_screen(v(self.position()))),
        };
        let z = (f64::from(self.cam.zoom()) * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        self.cam.zoom_about(v(anchor), z as f32)?;
        self.say(format!("zoom {z:.2} about ({:.0}, {:.0})", anchor.0, anchor.1));
        Ok(())
    }

    fn tick(&mut self, jump: bool, cut: bool) -> Result<()> {
        self.ticks += 1;
        let move_x = self.ctl.id("move_x").expect("an action of DEFAULTS");
        let vx = f64::from(self.ctl.value(move_x)) * RUN;
        let mut vy = self.vel.1;
        self.coyote = if self.grounded { COYOTE } else { (self.coyote - STEP).max(0.0) };
        if jump && self.coyote > 0.0 {
            (vy, self.grounded, self.coyote) = (-JUMP, false, 0.0);
        }
        if cut && vy < -JUMP_CUT {
            vy = -JUMP_CUT; // let go early for a short hop
        }
        vy = (vy + GRAVITY * STEP).min(FALL_MAX);
        let r = self.slide((0.0, vy * STEP));
        if r.on_floor && vy > 0.0 {
            if !self.grounded && vy > HARD_LANDING {
                self.land(vy)?;
            }
            if !self.grounded && vy > DUST_SPEED {
                self.puff(vy)?;
            }
            (self.grounded, vy) = (true, 0.0);
            if r.hits.iter().any(|h| self.walls.owns(h.id)) {
                self.stand(); // on the level, not on something else
            }
        } else {
            self.grounded = false;
        }
        if r.on_ceiling && vy < 0.0 {
            vy = 0.0;
        }
        self.slide((vx * STEP, 0.0));
        self.vel = (vx, vy);
        self.collect()?;
        self.crumble()?;
        self.hazards()?;
        self.fade_covers();
        self.cam.follow(v(self.position()))?;
        self.cam.update(STEP as f32);
        // debris bounces on the level's tiles (and the player); dust passes through
        self.dust.update_colliding(STEP as f32, self.world.grid());
        self.sparkle.update(STEP as f32);
        Ok(())
    }

    /// Dust from the player's feet on a landing.
    fn puff(&mut self, speed: f64) -> Result<()> {
        let (x, y, w, h) = xywh(self.body().aabb());
        self.dust.spawn(dust_config(speed), v((x + w / 2.0, y + h)))?;
        Ok(())
    }

    fn particle_count(&self) -> usize {
        self.dust.particle_count() + self.sparkle.particle_count()
    }

    fn slide(&mut self, motion: P) -> SlideResult {
        let filter = QueryFilter::new().ignoring(self.player);
        let r = self.world.grid().move_and_slide_with(&self.body(), v(motion), &SlideOptions::default(), &filter);
        let ((x, y), (dx, dy)) = (self.position(), p(r.delta));
        self.world.set_position(self.player, v((x + dx, y + dy)));
        r
    }

    /// The cells that a world rectangle overlaps, inside the level.
    fn cells_touching(&self, r: Aabb) -> Vec<Cell> {
        let (x, y, w, h) = xywh(r);
        let first = |at: f64| (at / TILE).floor().max(0.0) as u32;
        let last = |at: f64, n: u32| ((at / TILE).ceil().max(0.0) as u32).min(n);
        let (x1, y1) = (last(x + w, self.level.width()), last(y + h, self.level.height()));
        (first(y)..y1).flat_map(|cy| (first(x)..x1).map(move |cx| (cx, cy))).collect()
    }

    /// Starts the crumbling blocks under the player's feet.
    fn stand(&mut self) {
        let (x, y, w, h) = xywh(self.body().aabb());
        for cell in self.cells_touching(block(x + 0.5, y + h, w - 1.0, 1.0).aabb()) {
            if self.crumbles.contains_key(&cell) && !self.gone.contains_key(&cell) {
                self.crumbling.entry(cell).or_insert(CRUMBLE_TICKS);
            }
        }
    }

    fn cell_shape(&self, (x, y): Cell) -> Shape {
        Shape::Rect(self.level.cell_rect(x, y).expect("a cell of the level"))
    }

    /// Counts down the crumbling and fallen blocks; changed cells are invalidated and synced, once per tick.
    fn crumble(&mut self) -> Result<()> {
        let mut changed = false;
        for ((x, y), left) in std::mem::take(&mut self.crumbling) {
            let left = left - 1;
            if left > 0 {
                self.crumbling.insert((x, y), left);
                // a shiver: the tile flips, which changes how it looks but not that it is solid, so no invalidate
                self.level.set(x, y, mirrored(CRUMBLE, left / SHIVER % 2 == 1))?;
                continue;
            }
            self.level.set(x, y, 0)?;
            self.walls.invalidate(x, y, 1, 1);
            self.gone.insert((x, y), REGROW_TICKS);
            self.dust.spawn(debris_config(TILE), self.cell_shape((x, y)).center())?;
            changed = true;
        }
        let body = self.body();
        for ((x, y), left) in std::mem::take(&mut self.gone) {
            let left = left.saturating_sub(1);
            if left > 0 || overlaps(&self.cell_shape((x, y)), &body) {
                self.gone.insert((x, y), left); // it waits for the player to move away
                continue;
            }
            self.grow_back((x, y))?;
            changed = true;
        }
        if changed {
            self.sync()?;
        }
        Ok(())
    }

    fn grow_back(&mut self, (x, y): Cell) -> Result<()> {
        self.level.set(x, y, self.crumbles[&(x, y)])?;
        self.walls.invalidate(x, y, 1, 1);
        Ok(())
    }

    /// Falling out of the level or touching spikes means a respawn; a flag is a checkpoint.
    fn hazards(&mut self) -> Result<()> {
        let body = self.body();
        if body.aabb().min.y > self.level.world_bounds().max.y {
            return self.die("fell into the chasm");
        }
        for (x, y) in self.cells_touching(body.aabb()) {
            let frame = tile_frame(self.level.get(x, y).unwrap_or(0));
            let (left, top) = (f64::from(x) * TILE, f64::from(y) * TILE);
            let points = block(left, top + TILE / 2.0, TILE, TILE / 2.0);
            if frame == Some(SPIKES) && overlaps(&points, &body) {
                return self.die("ouch, spikes");
            }
            let spot = ((f64::from(x) + 0.5) * TILE, START.1);
            if frame == Some(FLAG) && spot != self.checkpoint {
                self.checkpoint = spot;
                self.say(format!("checkpoint at cell ({x}, {y})"));
            }
        }
        Ok(())
    }

    /// Back to the last checkpoint, with every crumbled block grown back.
    fn die(&mut self, why: &str) -> Result<()> {
        self.deaths += 1;
        self.say(format!("{why}! back to the checkpoint"));
        let mut blocks = std::mem::take(&mut self.crumbling);
        blocks.append(&mut self.gone);
        for cell in blocks.into_keys() {
            self.grow_back(cell)?;
        }
        self.sync()?;
        self.place(self.checkpoint);
        self.cam.set_center(v(self.checkpoint))?;
        self.cam.shake(6.0, 0.3, 24.0)?;
        Ok(())
    }

    /// A hard landing: the harder, the bigger the shake.
    fn land(&mut self, speed: f64) -> Result<()> {
        let amplitude = ((speed - HARD_LANDING) / 25.0 + 3.0).min(12.0);
        self.cam.shake(amplitude as f32, 0.35, 24.0)?;
        self.say(format!("thump! landed at {speed:.0} px/s, shake {amplitude:.1} px"));
        Ok(())
    }

    fn collect(&mut self) -> Result<()> {
        let body = self.body();
        let (taken, kept): (Vec<P>, Vec<P>) =
            self.coins.iter().partition(|&&c| overlaps(&body, &Shape::circle(v(c), 6.0)));
        for &c in &taken {
            self.sparkle.spawn(sparkle_config(), v(c))?;
        }
        if !taken.is_empty() {
            self.score += taken.len();
            self.coins = kept;
            self.say(format!("coin! {} of {}", self.score, self.score + self.coins.len()));
        }
        Ok(())
    }

    /// A cover fades out while the player is in its room, then is hidden; it comes back outside.
    fn fade_covers(&mut self) {
        let at = v(self.position());
        for room in &mut self.rooms {
            let a = room.cover.opacity();
            let a = if room.area.contains_point(at) { a.saturating_sub(FADE) } else { a.saturating_add(FADE) };
            room.cover.set_opacity(a);
            if room.cover.visible() != (a > 0) {
                room.cover.set_visible(a > 0);
                if a == 0 {
                    self.lines.say(room.found, 3);
                }
            }
        }
    }

    // ---- drawing (the same calls on a surface or a GPU canvas)

    /// Draws a picture with its middle at a world point, unless it is off screen; gives whether it was drawn.
    fn sprite(target: &mut Target, camera: &Camera2D, picture: &Picture, image: &Surface, at: P, scale: P) -> bool {
        let (w, h) = (image.width(), image.height());
        let options = BlitOptions {
            pivot: (w as f32 / 2.0, h as f32 / 2.0),
            scale: (scale.0 as f32, scale.1 as f32),
            ..BlitOptions::default()
        };
        let placed = camera.place((w, h), v(at), &options);
        if let Some((x, y, options)) = &placed {
            target.blit(picture, *x, *y, options);
        }
        placed.is_some()
    }

    fn draw_on(&mut self, target: &mut Target) -> Result<()> {
        if self.looks.is_none() {
            self.looks = Some(Looks {
                tiles: target.tile_set(&self.sheet, FRAME as u32, FRAME as u32)?,
                coin: target.picture(&self.coin_image)?,
                cloud: target.picture(&self.cloud_image)?,
            });
        }
        let Some(looks) = &self.looks else { return Ok(()) };
        let cam = &self.cam;
        target.set_clip(None);
        target.fill(rgb(14, 16, 26));
        target.set_clip(Some(cam.viewport())); // everything seen through the camera stays in its viewport
        target.fill(rgb(110, 170, 230));
        if self.far.visible() {
            let distant = cam.parallax(DISTANT, DISTANT)?; // sprites placed through a parallax camera
            for c in DISTANT_CLOUDS {
                Self::sprite(target, &distant, &looks.cloud, &self.cloud_image, c, (1.0, 1.0));
            }
            target.tiles(&self.far, &looks.tiles, &cam.parallax(FAR, FAR)?);
        }
        target.tiles(&self.bg, &looks.tiles, cam);
        target.tiles(&self.level, &looks.tiles, cam);
        target.particles(self.dust.particles(), ParticleShape::Square, BlendMode::Alpha, cam);
        let t = self.ticks as f64 * STEP;
        self.shown = 0;
        for &c in &self.coins {
            // sprites: skipped when off screen
            let spin = (t * 3.0 + c.0 * 0.01).cos().abs().max(0.15);
            self.shown += usize::from(Self::sprite(target, cam, &looks.coin, &self.coin_image, c, (spin, 1.0)));
        }
        let hero = cam.world_rect_to_screen(self.body().aabb());
        target.rect(hero, rgb(240, 120, 60));
        target.rect_outline(hero, 2, rgb(60, 30, 20));
        target.particles(self.sparkle.particles(), ParticleShape::Disc, BlendMode::Add, cam);
        for room in &self.rooms {
            target.tiles(&room.cover, &looks.tiles, cam);
        }
        if self.debug {
            self.draw_debug(target);
        }
        target.set_clip(None);
        self.draw_hud(target);
        Ok(())
    }

    fn draw_debug(&self, target: &mut Target) {
        let cam = &self.cam;
        let seen = Shape::Rect(cam.visible_world());
        let size = f64::from(CHUNK) * TILE;
        let bounds = self.level.world_bounds();
        let ip = |at: P| {
            let (x, y) = p(cam.world_to_screen(v(at)));
            (half_up(x), half_up(y))
        };
        let (left, top, w, h) = xywh(bounds);
        let mut x = size;
        while x < w {
            // the collider's chunk edges: rectangles never cross them
            target.line(ip((left + x, top)), ip((left + x, top + h)), 1.0, DIM);
            x += size;
        }
        for r in self.walls.rects() {
            if overlaps(&Shape::Rect(r), &seen) {
                target.rect_outline(cam.world_rect_to_screen(r), 1, HOT);
            }
        }
        let ((cx, cy), (dw, dh)) = (p(cam.center()), p(cam.dead_zone()));
        let zone = block(cx - dw / 2.0, cy - dh / 2.0, dw, dh).aabb();
        target.rect_outline(cam.world_rect_to_screen(zone), 1, GOLD);
        let (tx, ty) = p(cam.world_to_screen(cam.target().unwrap_or(cam.center())));
        target.circle((tx as i32, ty as i32), 3, GOLD);
    }

    fn draw_hud(&mut self, target: &mut Target) {
        let help = "move: arrows/A/D   jump: Space/Z   zoom: = - wheel   snap: P   backgrounds: B   debug: F1   \
                    inspect: click   reset: R";
        let cam = &self.cam;
        let (x0, y0, x1, y1) = self.level.cells_in(cam.visible_world());
        let (cx, cy) = p(cam.center());
        let status = format!(
            "zoom {:.2}  snap {}  centre ({cx:.0}, {cy:.0})  cells {}x{}  coins {}/{} ({} on screen)  deaths {}  \
             particles {}  {}",
            cam.zoom(),
            on(cam.pixel_snap()),
            x1 - x0,
            y1 - y0,
            self.score,
            self.score + self.coins.len(),
            self.shown,
            self.deaths,
            self.particle_count(),
            if cam.is_shaking() { "shaking" } else { "" }
        );
        let font = &mut self.font;
        target.text(font, help, (12, 6), 13.0, GOLD);
        target.text(font, &status, (12, 25), 13.0, DIM);
        if let Some(line) = self.lines.last.last() {
            target.text(font, cut(line, 48), (W - 330, 25), 13.0, rgb(235, 235, 245));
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

impl demo_common::Game for Game {
    fn handle(&mut self, e: &InputEvent) -> bool {
        match e.kind {
            BK_EV_QUIT => self.running = false,
            BK_EV_MOUSEMOTION => self.mouse = Some((e.a, e.b)),
            BK_EV_MOUSEWHEEL => {
                self.mouse = Some((e.a, e.b));
                self.wheel += f64::from(e.fy);
            }
            BK_EV_MOUSEDOWN if e.a == 1 => self.inspect((e.b, e.c)),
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
        let ((x, y), (cx, cy), (ox, oy)) = (self.position(), p(self.cam.center()), p(self.cam.origin()));
        let mut blocks = self.crumbling.clone();
        blocks.extend(&self.gone);
        let blocks: Vec<String> = blocks.iter().map(|((x, y), left)| format!("{x},{y}:{left}")).collect();
        let [secret, attic] = &self.rooms;
        format!(
            "tick {}: player {x:.3}, {y:.3} moving {:.2}, {:.2} {}, camera {cx:.3}, {cy:.3} from {ox:.3}, {oy:.3} zoom \
             {:.4}, coins {}, deaths {}, blocks [{}], covers {}, {}, particles {}, solids {}, running: {}",
            self.ticks,
            self.vel.0,
            self.vel.1,
            if self.grounded { "on the ground" } else { "in the air" },
            self.cam.zoom(),
            self.score,
            self.deaths,
            blocks.join(" "),
            secret.cover.opacity(),
            attic.cover.opacity(),
            self.particle_count(),
            self.walls.rects().len(),
            if self.running { "yes" } else { "no" }
        )
    }

    /// The script's own word, `place X Y`: puts the player there, and the camera with it.
    fn word(&mut self, word: &str, rest: &str) -> Result<()> {
        let (x, y) = rest.split_once(' ').filter(|_| word == "place").ok_or("a word this demo does not know")?;
        self.place((x.parse()?, y.parse()?));
        Ok(self.cam.set_center(v(self.position()))?)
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
        play(&mut golden, &std::fs::read_to_string(beside("tiles", "tilemap_demo.txt"))?, &mut game, size)?;
        return golden.close();
    }
    let mut game = Game::new(Some(Gamepads::new()))?;
    let names: Vec<&str> = game.ctl.ids().filter_map(|id| game.ctl.name(id)).collect();
    println!("actions: {}", names.join(", "));
    let stats = run_game(&o, "brightkiln tilemap", &WindowOptions::new(size.0, size.1), &mut game)?;
    println!("ticks: {}, coins: {}", game.ticks, game.score);
    println!("{}", stats.summary());
    Ok(())
}

fn main() {
    finish(start());
}
