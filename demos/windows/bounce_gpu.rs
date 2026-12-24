//! Bouncing ball on the GPU window.
//!
//!     cargo run --release --features gpu --example bounce_gpu            # callback loop: keeps drawing (macOS)
//!     cargo run --release --features gpu --example bounce_gpu -- --poll  # the polling loop: freezes on macOS while held
//!
//! Arrow keys nudge the ball, a click teleports it, Esc quits. Resize the window freely: the canvas is scaled to fit. See
//! demo_common.rs for `--frames`, `--log-stalls` and `--out FOLDER` (no window: pictures and a log).
//!
//! For the screen test: `--shot [--hold-ms N]` draws one fixed scene and holds it, so that the screen can be captured and
//! compared with the software renderer.

#[path = "../common/ball.rs"]
mod ball;
#[path = "../common/demo_common.rs"]
mod demo_common;

use brightkiln::gpu::{Canvas, GpuContext, GpuDisplay};
use brightkiln::{Rect, BK_EV_QUIT};
use demo_common::{finish, rgba, Golden, Offscreen, Options, Result};
use std::time::{Duration, Instant};

/// A fixed scene, small enough to compare pixel by pixel. Mirrored exactly by the screen test.
fn fixed_scene(cv: &mut Canvas) {
    cv.clear(rgba(20, 24, 40, 255));
    cv.fill_rect(Rect { x: 10, y: 10, w: 100, h: 60 }, rgba(200, 60, 60, 255));
    cv.rect_outline(Rect { x: 120, y: 10, w: 100, h: 60 }, 3, rgba(240, 200, 80, 255));
    cv.fill_circle(60, 140, 40, rgba(80, 200, 140, 255));
    cv.circle_outline(160, 140, 40, rgba(120, 160, 255, 255));
    cv.line(10, 200, 300, 230, rgba(255, 255, 255, 255));
    cv.line_thick(10, 230, 300, 200, 6.0, rgba(200, 120, 255, 255));
    cv.fill_polygon(&[(260, 40), (280, 100), (230, 60), (290, 60), (240, 100)], rgba(255, 160, 40, 255));
    cv.fill_circle(100, 110, 50, rgba(255, 255, 255, 90));
}

/// Shows the fixed scene until `hold` has passed. The test waits for the line about the adapter, printed once the window
/// is open.
fn shot(hold: Duration) -> Result<()> {
    let opened = GpuDisplay::open(320, 240, "brightkiln GPU bounce");
    let mut display = opened.map_err(|e| format!("could not open a GPU window: {e}"))?;
    eprintln!("adapter: {}", display.adapter_name());
    let start = Instant::now();
    while start.elapsed() < hold {
        while let Some(e) = display.poll() {
            if e.kind == BK_EV_QUIT {
                return Ok(());
            }
        }
        fixed_scene(display.canvas());
        display.flip()?;
    }
    Ok(())
}

fn start() -> Result<()> {
    let o = Options { gpu: true, ..Options::read() };
    if o.has("--shot") {
        let ms = o.value("--hold-ms").and_then(|v| v.parse().ok()).unwrap_or(4000);
        return shot(Duration::from_millis(ms));
    }
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        let context = GpuContext::new_headless()?; // no window: a canvas read back into a surface
        ball::play(&mut golden, &mut Offscreen::gpu(&context, ball::W, ball::H)?)?;
        return golden.close();
    }
    ball::window(&o, "brightkiln GPU bounce")
}

fn main() {
    finish(start());
}
