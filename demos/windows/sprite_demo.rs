//! Sprites and transforms: an animated sprite-sheet character, walking, flipping, spinning and fading.
//!
//!     cargo run --release --example sprite_demo                     # software window, callback loop
//!     cargo run --release --features gpu --example sprite_demo -- --gpu
//!     cargo run --release --example sprite_demo -- --poll           # the game-style polling loop (either window)
//!
//! The character is a 4-frame walk cycle on one sprite sheet, drawn in code at start-up. A `SpriteSheet` gives each
//! frame's rectangle for `area` and an `Animation` picks the frame from the time; `flip_x` turns the walker round at the
//! edges, `pivot` keeps its feet on the ground as it scales, `angle` and `scale` spin and pulse a copy, `alpha` fades a
//! ring of copies, and `set_clip` keeps a scrolling strip inside its panel. A radar badge is drawn offscreen each frame
//! and then used as an image (render to texture: `Canvas::to_image` on the GPU, a plain surface in software). The same
//! `Scene::draw` draws on a software surface or a GPU canvas, with the same pixels.
//!
//! Left/Right turn the walker, Up/Down make it bigger or smaller, Space turns it upside down, a click moves it there,
//! Esc quits. See demo_common.rs for `--frames`, `--log-stalls`, `--fps` and `--out FOLDER` (no window: pictures and a
//! log).

#[path = "../common/demo_common.rs"]
mod demo_common;

use brightkiln::keys::{BK_K_DOWN, BK_K_ESCAPE, BK_K_LEFT, BK_K_RIGHT, BK_K_SPACE, BK_K_UP};
use brightkiln::{Animation, BlitOptions, Font, InputEvent, Playback, Rect, SpriteSheet, Surface, WindowOptions};
use brightkiln::{BK_EV_KEYDOWN, BK_EV_MOUSEDOWN, BK_EV_QUIT, BK_EV_RESIZED};
use demo_common::{
    event, finish, half_up, rect, rgb, rgba, run, Demo, Golden, Offscreen, Options, Picture, Result, Stats, Target, Win,
};

const W: i32 = 800;
const H: i32 = 600;
/// The sheet is FRAMES cells of CELL x CELL, side by side.
const CELL: i32 = 32;
const FRAMES: i32 = 4;
const GROUND: i32 = 470;

/// A FRAMES-cell walk cycle facing right, drawn with the drawing calls (no image files needed).
fn make_sheet() -> Surface {
    let mut surface = Surface::new((CELL * FRAMES) as u32, CELL as u32);
    let sheet = &mut Target::Surface(&mut surface);
    // how far the front leg reaches in each frame; the back leg mirrors it
    for (i, s) in (0..).zip([-5, 0, 5, 0]) {
        let (ox, bob) = (i * CELL, i32::from(s != 0));
        sheet.line((ox + 16, 22), (ox + 16 + s, 31), 3.0, rgb(60, 70, 120)); // legs
        sheet.line((ox + 16, 22), (ox + 16 - s, 31), 3.0, rgb(80, 90, 150));
        sheet.rect(rect(ox + 10, 11 + bob, 12, 12), rgb(230, 120, 60)); // body
        sheet.line((ox + 16, 15 + bob), (ox + 16 - s, 22 + bob), 2.0, rgb(240, 200, 150)); // arm
        sheet.circle((ox + 16, 7 + bob), 6, rgb(240, 200, 150)); // head
        sheet.circle((ox + 19, 6 + bob), 1, rgb(20, 20, 30)); // eye: faces right
        sheet.rect(rect(ox + 10, 1 + bob, 12, 3), rgb(200, 50, 60)); // cap
        sheet.rect(rect(ox + 20, 3 + bob, 5, 2), rgb(200, 50, 60)); // its peak, also facing right
    }
    surface
}

/// Everything the demo draws, as a function of time.
struct Scene {
    x: f64,
    /// 1 right, -1 left.
    dir: i32,
    size: f64,
    upside_down: bool,
    cells: SpriteSheet,
    walk: Animation,
    badge: Option<Offscreen>,
}

impl Scene {
    fn new() -> Scene {
        let cells =
            SpriteSheet::grid((CELL * FRAMES) as u32, CELL as u32, CELL as u32, CELL as u32).expect("the sheet");
        let frames: Vec<u32> = (0..cells.len()).collect();
        // every frame of the sheet, eight a second, looping
        let walk = Animation::new(&frames, 0.125, Playback::Loop).expect("the walk cycle");
        Scene { x: f64::from(W) / 3.0, dir: 1, size: 3.0, upside_down: false, cells, walk, badge: None }
    }

    /// The area of the sheet holding `frame` (counting on round the walk cycle).
    fn cell(&self, frame: i32) -> Option<Rect> {
        self.cells.frame(frame as u32 % self.cells.len())
    }

    fn step(&mut self, dt: f64) {
        self.x += f64::from(self.dir) * 140.0 * dt;
        let edge = f64::from(W) - 40.0;
        if self.x < 40.0 || self.x > edge {
            (self.x, self.dir) = (self.x.clamp(40.0, edge), -self.dir);
        }
    }

    fn key(&mut self, key: i32) {
        match key {
            BK_K_LEFT => self.dir = -1,
            BK_K_RIGHT => self.dir = 1,
            BK_K_UP => self.size = (self.size + 0.5).min(6.0),
            BK_K_DOWN => self.size = (self.size - 0.5).max(1.0),
            BK_K_SPACE => self.upside_down = !self.upside_down,
            _ => {}
        }
    }

    /// Event handling. Gives false to stop the demo.
    fn handle(&mut self, e: &InputEvent, stats: &mut Stats) -> bool {
        match e.kind {
            BK_EV_QUIT => {
                println!("close requested (the window's close button)");
                return false;
            }
            BK_EV_KEYDOWN if e.a == BK_K_ESCAPE => {
                println!("Esc pressed");
                return false;
            }
            BK_EV_KEYDOWN => self.key(e.a),
            BK_EV_MOUSEDOWN => self.x = f64::from(e.b.clamp(40, W - 40)),
            BK_EV_RESIZED => stats.resized(e.a, e.b),
            _ => {}
        }
        true
    }

    /// Render to texture: draws a radar badge offscreen, then gives it as something `target` can draw.
    fn draw_badge(&mut self, target: &Target, t: f64) -> Result<Picture> {
        if self.badge.is_none() {
            self.badge = Some(target.offscreen(48, 48)?);
        }
        let badge = self.badge.as_mut().expect("made above");
        let off = &mut badge.target();
        off.fill(rgba(0, 0, 0, 0));
        off.circle((24, 24), 23, rgb(20, 50, 30));
        off.ring((24, 24), 23, 2, rgb(60, 200, 90));
        let a = t * 2.0;
        let hand = (half_up(24.0 + 19.0 * a.cos()), half_up(24.0 + 19.0 * a.sin()));
        off.line((24, 24), hand, 3.0, rgb(120, 255, 150));
        off.circle((34, 16), 3, rgb(240, 220, 80));
        badge.picture()
    }

    fn draw(&mut self, target: &mut Target, sheet: &Picture, t: f64) -> Result<()> {
        self.walk.set_time(t);
        let frame = self.walk.frame() as i32;
        let half = CELL as f32 / 2.0;
        let centre = (half, half);
        target.fill(rgb(22, 26, 40));
        target.rect(rect(0, GROUND, W, H - GROUND), rgb(40, 60, 50));

        // The walker: feet on the ground (pivot at the bottom middle of the cell), facing where it walks.
        let size = self.size as f32;
        let walker = BlitOptions {
            area: self.cell(frame),
            pivot: (half, if self.upside_down { 0.0 } else { CELL as f32 }),
            scale: (size, size),
            flip_x: self.dir < 0,
            flip_y: self.upside_down,
            ..BlitOptions::default()
        };
        target.blit(sheet, self.x as f32, GROUND as f32, &walker);

        // A spinning, pulsing copy, turning about its middle.
        let pulse = (3.0 + 1.5 * (t * 2.0).sin()) as f32;
        let spin = BlitOptions {
            area: self.cell(frame),
            pivot: centre,
            scale: (pulse, pulse),
            angle: (t * 90.0) as f32,
            ..BlitOptions::default()
        };
        target.blit(sheet, 620.0, 170.0, &spin);

        // A ring of eight copies orbiting a point, each turned to face along the ring and fading round it.
        for k in 0..8 {
            let a = t * 0.8 + f64::from(k) * std::f64::consts::PI / 4.0;
            let (x, y) = (190.0 + 110.0 * a.cos(), 190.0 + 110.0 * a.sin());
            let copy = BlitOptions {
                area: self.cell(frame + k),
                pivot: centre,
                scale: (1.5, 1.5),
                angle: (a * (180.0 / std::f64::consts::PI) + 90.0) as f32,
                alpha: (255 - k * 28) as u8,
                ..BlitOptions::default()
            };
            target.blit(sheet, x as f32, y as f32, &copy);
        }

        // A panel whose clip keeps a scrolling parade of walkers inside it.
        let panel = rect(440, 300, 320, 120);
        target.set_clip(Some(panel));
        target.rect(panel, rgb(30, 34, 56));
        for k in 0..7 {
            let x = f64::from(panel.x) - 60.0 + (t * 60.0 + f64::from(k * 64)) % f64::from(panel.w + 120);
            let one = BlitOptions {
                area: self.cell(frame + k),
                pivot: (half, CELL as f32),
                scale: (2.0, 2.0),
                ..BlitOptions::default()
            };
            target.blit(sheet, x as f32, (panel.y + 100) as f32, &one);
        }
        target.set_clip(None);
        target.rect_outline(rect(panel.x - 2, panel.y - 2, panel.w + 4, panel.h + 4), 2, rgb(120, 130, 180));

        // The whole sheet, plain, with the current frame outlined.
        target.blit(sheet, 16.0, 530.0, &BlitOptions::default());
        let f = self.cell(frame).expect("a frame of the sheet");
        target.rect_outline(rect(16 + f.x, 530 + f.y, f.w, f.h), 1, rgb(255, 220, 120));

        // The radar badge, drawn offscreen this frame, placed twice: tilted and big, and small and faded.
        let badge = self.draw_badge(target, t)?;
        let big = BlitOptions { pivot: (24.0, 24.0), angle: -15.0, scale: (1.5, 1.5), ..BlitOptions::default() };
        target.blit(&badge, 720.0, 520.0, &big);
        let small = BlitOptions { pivot: (24.0, 24.0), scale: (0.75, 0.75), alpha: 150, ..BlitOptions::default() };
        target.blit(&badge, 630.0, 530.0, &small);
        Ok(())
    }
}

/// The run without a window: five seconds at 60 frames a second, with the keys and a click on the way.
fn play(golden: &mut Golden) -> Result<()> {
    let (mut scene, mut stats) = (Scene::new(), Stats::new(false, (W as u32, H as u32)));
    let sheet = make_sheet();
    golden.shot("sheet", &sheet)?;
    let mut surface = Surface::new(W as u32, H as u32);
    let sheet = Picture::Surface(sheet);
    let key = |k| event(BK_EV_KEYDOWN, k, 0, 0, 0);
    let events = [
        (40, key(BK_K_UP)),
        (70, key(BK_K_LEFT)),
        (110, key(BK_K_SPACE)),
        (170, event(BK_EV_MOUSEDOWN, 1, 700, 300, 0)),
        (200, key(BK_K_DOWN)),
        (210, key(BK_K_RIGHT)),
        (220, key(BK_K_SPACE)),
        (299, key(BK_K_ESCAPE)),
    ];
    for i in 1..=300u32 {
        if let Some((_, e)) = events.iter().find(|e| e.0 == i) {
            let go_on = scene.handle(e, &mut stats);
            golden.log(format!("frame {i}: event {}, goes on {}", e.kind, if go_on { "yes" } else { "no" }));
        }
        scene.step(1.0 / 60.0);
        if i.is_multiple_of(60) {
            scene.draw(&mut Target::Surface(&mut surface), &sheet, f64::from(i) / 60.0)?;
            golden.shot(&format!("frame-{i:03}"), &surface)?;
            golden.log(format!(
                "frame {i}: at {:.3} going {}, size {:.1}, {}, cell {}",
                scene.x,
                if scene.dir < 0 { "left" } else { "right" },
                scene.size,
                if scene.upside_down { "upside down" } else { "upright" },
                scene.walk.frame()
            ));
        }
    }
    Ok(())
}

struct App {
    scene: Scene,
    stats: Stats,
    clock: f64,
    font: Font,
    sheet: Option<Picture>,
    frames: Option<u64>,
}

impl Demo for App {
    fn opened(&mut self, win: &mut Win) -> Result<()> {
        self.sheet = Some(win.target().picture(&make_sheet())?); // upload once, draw as often as you like
        Ok(())
    }

    fn event(&mut self, e: &InputEvent, _: &mut Win) -> bool {
        self.scene.handle(e, &mut self.stats)
    }

    fn frame(&mut self, win: &mut Win) -> bool {
        let dt = self.stats.tick();
        self.clock += dt;
        self.scene.step(dt);
        let target = &mut win.target();
        if let Some(sheet) = &self.sheet {
            if let Err(e) = self.scene.draw(target, sheet, self.clock) {
                eprintln!("{e}");
                return false;
            }
        }
        target.text(&mut self.font, &self.stats.label(), (12, 10), 20.0, rgb(255, 255, 255));
        let help = "Left/Right turn   Up/Down size   Space upside down   click: move   Esc quits";
        target.text(&mut self.font, help, (12, 36), 16.0, rgb(190, 200, 230));
        self.frames.is_none_or(|n| self.stats.frames < n)
    }
}

fn start() -> Result<()> {
    let o = Options::read();
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        play(&mut golden)?;
        return golden.close();
    }
    println!("sprite sheet: {FRAMES} frames of {CELL}x{CELL}");
    let size = (W as u32, H as u32);
    let stats = Stats::new(o.log_stalls, size);
    let (scene, font) = (Scene::new(), Font::builtin());
    let mut app = App { scene, stats, clock: 0.0, font, sheet: None, frames: o.frames };
    run(&o, "brightkiln sprites", &WindowOptions::new(size.0, size.1), &mut app)?;
    println!("{}", app.stats.summary());
    Ok(())
}

fn main() {
    finish(start());
}
