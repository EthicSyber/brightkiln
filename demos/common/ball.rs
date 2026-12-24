//! The bouncing ball of bounce.rs (a software window) and bounce_gpu.rs (a GPU window).

use super::demo_common::{event, rect, rgb, rgba, run, Demo, Golden, Offscreen, Options, Result, Stats, Target, Win};
use brightkiln::keys::{BK_K_DOWN, BK_K_ESCAPE, BK_K_LEFT, BK_K_RIGHT, BK_K_UP};
use brightkiln::{Font, InputEvent, WindowOptions, BK_EV_KEYDOWN, BK_EV_MOUSEDOWN, BK_EV_QUIT, BK_EV_RESIZED};

pub const W: u32 = 800;
pub const H: u32 = 600;

pub struct Ball {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    r: f64,
    trail: Vec<(i32, i32)>,
}

impl Ball {
    pub fn new() -> Ball {
        Ball { x: f64::from(W) / 2.0, y: f64::from(H) / 2.0, vx: 220.0, vy: 170.0, r: 26.0, trail: Vec::new() }
    }

    pub fn step(&mut self, dt: f64) {
        let (w, h) = (f64::from(W), f64::from(H));
        self.x += self.vx * dt;
        self.y += self.vy * dt;
        if self.x < self.r || self.x > w - self.r {
            (self.vx, self.x) = (-self.vx, self.x.clamp(self.r, w - self.r));
        }
        if self.y < self.r || self.y > h - self.r {
            (self.vy, self.y) = (-self.vy, self.y.clamp(self.r, h - self.r));
        }
        self.trail.push((self.x as i32, self.y as i32));
        if self.trail.len() > 36 {
            self.trail.remove(0);
        }
    }

    pub fn key(&mut self, key: i32) {
        match key {
            BK_K_LEFT => self.vx -= 90.0,
            BK_K_RIGHT => self.vx += 90.0,
            BK_K_UP => self.vy -= 90.0,
            BK_K_DOWN => self.vy += 90.0,
            _ => {}
        }
    }

    /// Draws on a software surface or a GPU canvas; the calls are the same.
    pub fn draw(&self, target: &mut Target, t: f64) {
        target.fill(rgb(16, 18, 28));
        let (a0, centre) = (t * 0.6, (W as i32 / 2, H as i32 / 2));
        let star: Vec<(i32, i32)> = (0..5)
            .map(|k| {
                let a = a0 + f64::from(k * 4) * std::f64::consts::PI / 5.0;
                ((f64::from(centre.0) + 150.0 * a.cos()) as i32, (f64::from(centre.1) + 150.0 * a.sin()) as i32)
            })
            .collect();
        target.polygon(&star, rgba(70, 120, 200, 90));
        for (i, &p) in self.trail.iter().enumerate() {
            let a = (i as f64 / self.trail.len() as f64 * 120.0) as u8;
            target.circle(p, self.r as i32 / 2, rgba(240, 170, 60, a));
        }
        let here = (self.x as i32, self.y as i32);
        target.line(centre, here, 3.0, rgba(255, 255, 255, 70));
        target.circle(here, self.r as i32, rgb(240, 170, 60));
        target.ring(here, self.r as i32 + 4, 1, rgb(255, 255, 255));
        target.rect_outline(rect(0, 0, W as i32, H as i32), 2, rgb(90, 90, 120));
    }
}

/// Events for a ball and its counters; false to stop.
pub fn handle(e: &InputEvent, ball: &mut Ball, stats: &mut Stats) -> bool {
    match e.kind {
        BK_EV_QUIT => {
            println!("close requested (the window's close button)");
            return false;
        }
        BK_EV_KEYDOWN if e.a == BK_K_ESCAPE => {
            println!("Esc pressed");
            return false;
        }
        BK_EV_KEYDOWN => ball.key(e.a),
        BK_EV_MOUSEDOWN => (ball.x, ball.y) = (f64::from(e.b), f64::from(e.c)),
        BK_EV_RESIZED => stats.resized(e.a, e.b),
        _ => {}
    }
    true
}

/// The ball's run without a window: 240 frames at 60 a second, the arrows, a click and a resize on the way.
pub fn play(golden: &mut Golden, screen: &mut Offscreen) -> Result<()> {
    let mut font = Font::builtin();
    let (mut ball, mut stats) = (Ball::new(), Stats::new(false, (W, H)));
    let events = [
        (30, event(BK_EV_KEYDOWN, BK_K_LEFT, 0, 0, 0)),
        (60, event(BK_EV_KEYDOWN, BK_K_UP, 0, 0, 0)),
        (100, event(BK_EV_MOUSEDOWN, 1, 120, 90, 0)),
        (150, event(BK_EV_RESIZED, 1024, 768, 0, 0)),
        (200, event(BK_EV_KEYDOWN, BK_K_ESCAPE, 0, 0, 0)),
    ];
    for i in 1..=240u32 {
        if let Some((_, e)) = events.iter().find(|e| e.0 == i) {
            let go_on = handle(e, &mut ball, &mut stats);
            golden.log(format!("frame {i}: event {}, goes on {}", e.kind, if go_on { "yes" } else { "no" }));
        }
        ball.step(1.0 / 60.0);
        if i.is_multiple_of(60) {
            let target = &mut screen.target();
            ball.draw(target, f64::from(i) / 60.0);
            let label = format!("window {}x{}   resizes {}", stats.size.0, stats.size.1, stats.resizes);
            target.text(&mut font, &label, (12, 10), 22.0, rgb(255, 255, 255));
            golden.shot(&format!("frame-{i:03}"), &screen.read()?)?;
            golden.log(format!("frame {i}: at {:.3}, {:.3} moving {:.3}, {:.3}", ball.x, ball.y, ball.vx, ball.vy));
        }
    }
    Ok(())
}

struct App {
    ball: Ball,
    stats: Stats,
    font: Font,
    frames: Option<u64>,
}

impl Demo for App {
    fn event(&mut self, e: &InputEvent, _: &mut Win) -> bool {
        handle(e, &mut self.ball, &mut self.stats)
    }

    fn frame(&mut self, win: &mut Win) -> bool {
        self.ball.step(self.stats.tick());
        let target = &mut win.target();
        self.ball.draw(target, self.stats.time());
        target.text(&mut self.font, &self.stats.label(), (12, 10), 22.0, rgb(255, 255, 255));
        self.frames.is_none_or(|n| self.stats.frames < n)
    }
}

/// The ball in a window, with the loop the options ask for.
pub fn window(o: &Options, title: &str) -> Result<()> {
    let stats = Stats::new(o.log_stalls, (W, H));
    let mut app = App { ball: Ball::new(), stats, font: Font::builtin(), frames: o.frames };
    run(o, title, &WindowOptions::new(W, H), &mut app)?;
    println!("{}", app.stats.summary());
    Ok(())
}
