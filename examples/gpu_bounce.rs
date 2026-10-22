//! GPU-rendered demo.
//!
//!     cargo run --release --features gpu --example gpu_bounce
//!     cargo run --release --features gpu --example gpu_bounce -- --run
//!
//! Arrow keys nudge the ball, a click teleports it, Esc quits. Resize the window freely: the canvas is
//! scaled to fit.
//!
//! `--run` uses the callback main loop instead of polling and shows a live frames-per-second counter. Drag a
//! window edge while it runs: on macOS the counter and the ball keep moving (a polling loop freezes there
//! until you let go).
//!
//! Hooks used by the tests: `--frames N` quits after N frames; `--shot [--hold-ms N]` draws one fixed
//! scene and holds it so the screen can be captured and compared with the software renderer.

use brightkiln::gpu::{Canvas, GpuDisplay};
use brightkiln::{Color, Font, Rect, RunEvent, BK_EV_KEYDOWN, BK_EV_MOUSEDOWN, BK_EV_QUIT, BK_EV_RESIZED};
use std::time::{Duration, Instant};

const fn c(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::new(r, g, b, a)
}

/// A fixed scene, small enough to compare pixel by pixel. Mirrored exactly by the screen test.
fn fixed_scene(cv: &mut Canvas) {
    cv.clear(c(20, 24, 40, 255));
    cv.fill_rect(Rect { x: 10, y: 10, w: 100, h: 60 }, c(200, 60, 60, 255));
    cv.rect_outline(Rect { x: 120, y: 10, w: 100, h: 60 }, 3, c(240, 200, 80, 255));
    cv.fill_circle(60, 140, 40, c(80, 200, 140, 255));
    cv.circle_outline(160, 140, 40, c(120, 160, 255, 255));
    cv.line(10, 200, 300, 230, c(255, 255, 255, 255));
    cv.line_thick(10, 230, 300, 200, 6.0, c(200, 120, 255, 255));
    cv.fill_polygon(&[(260, 40), (280, 100), (230, 60), (290, 60), (240, 100)], c(255, 160, 40, 255));
    cv.fill_circle(100, 110, 50, c(255, 255, 255, 90));
}

fn arg_value(args: &[String], name: &str) -> Option<u64> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok())
}

/// The bouncing ball and its trail.
struct World {
    w: f32,
    h: f32,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    r: f32,
    trail: Vec<(f32, f32)>,
}

impl World {
    fn new(w: u32, h: u32) -> Self {
        let (w, h) = (w as f32, h as f32);
        Self { w, h, x: w / 2.0, y: h / 2.0, vx: 220.0, vy: 170.0, r: 26.0, trail: Vec::new() }
    }

    fn step(&mut self, dt: f32) {
        self.x += self.vx * dt;
        self.y += self.vy * dt;
        if self.x < self.r || self.x > self.w - self.r {
            self.vx = -self.vx;
            self.x = self.x.clamp(self.r, self.w - self.r);
        }
        if self.y < self.r || self.y > self.h - self.r {
            self.vy = -self.vy;
            self.y = self.y.clamp(self.r, self.h - self.r);
        }
        self.trail.push((self.x, self.y));
        if self.trail.len() > 36 {
            self.trail.remove(0);
        }
    }

    fn key(&mut self, key: i32) {
        match key {
            273 => self.vy -= 90.0, // up
            274 => self.vy += 90.0, // down
            275 => self.vx += 90.0, // right
            276 => self.vx -= 90.0, // left
            _ => {}
        }
    }

    fn draw(&self, cv: &mut Canvas, t: f32) {
        cv.clear(c(16, 18, 28, 255));
        let (cx, cy) = (self.w / 2.0, self.h / 2.0);
        let star: Vec<(i32, i32)> = (0..5)
            .map(|k| {
                let a = t * 0.6 + k as f32 * 4.0 * std::f32::consts::PI / 5.0;
                ((cx + 150.0 * a.cos()) as i32, (cy + 150.0 * a.sin()) as i32)
            })
            .collect();
        cv.fill_polygon(&star, c(70, 120, 200, 90));
        for (i, &(tx, ty)) in self.trail.iter().enumerate() {
            let a = (i as f32 / self.trail.len() as f32 * 120.0) as u8;
            cv.fill_circle(tx as i32, ty as i32, (self.r * 0.5) as i32, c(240, 170, 60, a));
        }
        cv.line_thick(cx as i32, cy as i32, self.x as i32, self.y as i32, 3.0, c(255, 255, 255, 70));
        cv.fill_circle(self.x as i32, self.y as i32, self.r as i32, c(240, 170, 60, 255));
        cv.circle_outline(self.x as i32, self.y as i32, self.r as i32 + 4, c(255, 255, 255, 255));
        cv.rect_outline(Rect { x: 0, y: 0, w: self.w as i32, h: self.h as i32 }, 2, c(90, 90, 120, 255));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let shot = args.iter().any(|a| a == "--shot");
    let run_mode = args.iter().any(|a| a == "--run");
    let max_frames = arg_value(&args, "--frames");
    let hold = Duration::from_millis(arg_value(&args, "--hold-ms").unwrap_or(4000));

    let (w, h) = if shot { (320, 240) } else { (800, 600) };
    let mut display = match GpuDisplay::open(w, h, "brightkiln GPU bounce") {
        Ok(d) => d,
        Err(e) => {
            eprintln!("could not open a GPU window: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("adapter: {}", display.adapter_name());

    let mut world = World::new(w, h);
    let start = Instant::now();
    let mut frames = 0u64;

    if run_mode {
        // Callback main loop: the window system calls us, so frames keep coming during a live resize.
        let mut font = Font::from_bytes(include_bytes!("../tests/assets/DejaVuSans.ttf")).expect("font");
        let (mut last, mut fps_t, mut fps_n, mut fps) = (Instant::now(), Instant::now(), 0u32, 0.0f32);
        let (mut resizes, mut win_size) = (0u32, (w, h));
        let result = display.run(0, |d, step| match step {
            RunEvent::Input(e) => {
                match e.kind {
                    BK_EV_QUIT => return false,
                    BK_EV_RESIZED => {
                        resizes += 1;
                        win_size = (e.a as u32, e.b as u32);
                    }
                    BK_EV_KEYDOWN if e.a == 27 => return false,
                    BK_EV_KEYDOWN => world.key(e.a),
                    BK_EV_MOUSEDOWN => (world.x, world.y) = (e.b as f32, e.c as f32),
                    _ => {}
                }
                true
            }
            RunEvent::Frame => {
                let now = Instant::now();
                world.step((now - last).as_secs_f32().min(0.05));
                last = now;
                fps_n += 1;
                if fps_t.elapsed() >= Duration::from_millis(250) {
                    fps = fps_n as f32 / fps_t.elapsed().as_secs_f32();
                    (fps_t, fps_n) = (Instant::now(), 0);
                }
                let cv = d.canvas();
                world.draw(cv, start.elapsed().as_secs_f32());
                let label = format!("fps {fps:.0}   window {}x{}   resizes {resizes}", win_size.0, win_size.1);
                cv.draw_text(&mut font, &label, 12, 10, 22.0, c(255, 255, 255, 255));
                frames += 1;
                max_frames.is_none_or(|n| frames < n)
            }
        });
        if let Err(e) = result {
            eprintln!("run failed: {e}");
            std::process::exit(1);
        }
        eprintln!("{frames} frames in {:.2}s", start.elapsed().as_secs_f32());
        return;
    }

    // Polling main loop (the pygame-style one).
    let (mut last, mut running) = (Instant::now(), true);
    while running {
        let now = Instant::now();
        let dt = (now - last).as_secs_f32().min(0.05);
        last = now;

        while let Some(e) = display.poll() {
            match e.kind {
                BK_EV_QUIT => running = false,
                BK_EV_KEYDOWN if e.a == 27 => running = false,
                BK_EV_KEYDOWN => world.key(e.a),
                BK_EV_MOUSEDOWN => (world.x, world.y) = (e.b as f32, e.c as f32),
                _ => {}
            }
        }

        let cv = display.canvas();
        if shot {
            fixed_scene(cv);
            if start.elapsed() > hold {
                running = false;
            }
        } else {
            world.step(dt);
            world.draw(cv, start.elapsed().as_secs_f32());
        }

        if let Err(e) = display.flip() {
            eprintln!("flip failed: {e}");
            std::process::exit(1);
        }
        frames += 1;
        if max_frames.is_some_and(|n| frames >= n) {
            running = false;
        }
    }
    eprintln!("{frames} frames in {:.2}s", start.elapsed().as_secs_f32());
}
