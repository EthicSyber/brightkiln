//! Smoke test for the GPU window: open it, draw, present several frames, pump events, then close it
//! and open another (the event loop must be reusable). Needs a display and a GPU adapter that can
//! present to it; on Linux CI that is Xvfb plus a software Vulkan driver.
//!
//! This test has no harness because winit must run on the main thread. Set
//! BRIGHTKILN_REQUIRE_DISPLAY=1 to fail, instead of skip, when no window can be opened.
#![cfg(all(feature = "gpu", feature = "window"))]

use brightkiln::gpu::GpuDisplay;
use brightkiln::{Color, Rect};
use std::time::Duration;

fn main() {
    let require = std::env::var("BRIGHTKILN_REQUIRE_DISPLAY").is_ok();
    let mut d = match GpuDisplay::open(160, 120, "brightkiln gpu window test") {
        Ok(d) => d,
        Err(e) => {
            if require {
                eprintln!("FAIL: could not open a GPU window: {e}");
                std::process::exit(1);
            }
            println!("SKIP: no display or GPU adapter that can present ({e})");
            return;
        }
    };
    println!("adapter: {}", d.adapter_name());
    for i in 0..8u8 {
        let cv = d.canvas();
        cv.clear(Color::new(10, 20, 30, 255));
        cv.fill_rect(Rect { x: 10 + i as i32 * 4, y: 10, w: 40, h: 30 }, Color::new(200, 60, 60, 255));
        cv.fill_circle(80, 70, 25, Color::new(60, 200, 120, 200));
        cv.line(0, 0, 159, 119, Color::new(255, 255, 255, 255));
        d.flip().expect("flip");
        while d.poll().is_some() {}
        std::thread::sleep(Duration::from_millis(15));
    }
    drop(d);

    // The window system allows one event loop per process; a second window must still work.
    let mut d2 = GpuDisplay::open(64, 64, "second window").expect("reopen after closing the first window");
    d2.canvas().clear(Color::new(1, 2, 3, 255));
    d2.flip().expect("flip second window");
    println!("ok");
}
