//! GPU-rendered demo.
//!
//!     cargo run --release --features gpu --example gpu_bounce
//!
//! Arrow keys nudge the ball, a click teleports it, Esc quits. Resize the window freely: the canvas
//! is scaled to fit.
//!
//! Hooks used by the tests: `--frames N` quits after N frames; `--shot [--hold-ms N]` draws one fixed
//! scene and holds it so the screen can be captured and compared with the software renderer.

use brightkiln::gpu::{Canvas, GpuDisplay};
use brightkiln::{Color, Rect, BK_EV_KEYDOWN, BK_EV_MOUSEDOWN, BK_EV_QUIT};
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let shot = args.iter().any(|a| a == "--shot");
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

    let (wf, hf) = (w as f32, h as f32);
    let (mut x, mut y, mut vx, mut vy, r) = (wf / 2.0, hf / 2.0, 220.0f32, 170.0f32, 26.0f32);
    let mut trail: Vec<(f32, f32)> = Vec::new();
    let (start, mut last, mut frames) = (Instant::now(), Instant::now(), 0u64);
    let mut running = true;

    while running {
        let now = Instant::now();
        let dt = (now - last).as_secs_f32().min(0.05);
        last = now;

        while let Some(e) = display.poll() {
            match e.kind {
                BK_EV_QUIT => running = false,
                BK_EV_KEYDOWN => match e.a {
                    27 => running = false, // Esc
                    273 => vy -= 90.0,     // up
                    274 => vy += 90.0,     // down
                    275 => vx += 90.0,     // right
                    276 => vx -= 90.0,     // left
                    _ => {}
                },
                BK_EV_MOUSEDOWN => {
                    x = e.b as f32;
                    y = e.c as f32;
                }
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
            x += vx * dt;
            y += vy * dt;
            if x < r || x > wf - r {
                vx = -vx;
                x = x.clamp(r, wf - r);
            }
            if y < r || y > hf - r {
                vy = -vy;
                y = y.clamp(r, hf - r);
            }
            trail.push((x, y));
            if trail.len() > 36 {
                trail.remove(0);
            }

            cv.clear(c(16, 18, 28, 255));
            let t = start.elapsed().as_secs_f32();
            let (cx, cy) = (wf / 2.0, hf / 2.0);
            let star: Vec<(i32, i32)> = (0..5)
                .map(|k| {
                    let a = t * 0.6 + k as f32 * 4.0 * std::f32::consts::PI / 5.0;
                    ((cx + 150.0 * a.cos()) as i32, (cy + 150.0 * a.sin()) as i32)
                })
                .collect();
            cv.fill_polygon(&star, c(70, 120, 200, 90));
            for (i, &(tx, ty)) in trail.iter().enumerate() {
                let a = (i as f32 / trail.len() as f32 * 120.0) as u8;
                cv.fill_circle(tx as i32, ty as i32, (r * 0.5) as i32, c(240, 170, 60, a));
            }
            cv.line_thick(cx as i32, cy as i32, x as i32, y as i32, 3.0, c(255, 255, 255, 70));
            cv.fill_circle(x as i32, y as i32, r as i32, c(240, 170, 60, 255));
            cv.circle_outline(x as i32, y as i32, r as i32 + 4, c(255, 255, 255, 255));
            cv.rect_outline(Rect { x: 0, y: 0, w: w as i32, h: h as i32 }, 2, c(90, 90, 120, 255));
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
