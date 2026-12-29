//! Window tests for the GPU window: open it, draw, present, run the callback main loop (including a resize
//! while it runs), and reopen. Needs a display and a GPU adapter that can present to it; on Linux CI that
//! is Xvfb plus a software Vulkan driver.
//!
//! This test has no harness because winit must run on the main thread. Set BRIGHTKILN_REQUIRE_DISPLAY=1 to
//! fail, instead of skip, when no window can be opened.
#![cfg(all(feature = "gpu", feature = "window"))]

use brightkiln::gpu::GpuDisplay;
use brightkiln::{Color, Rect, RunEvent, BK_EV_RESIZED};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

fn scene(d: &mut GpuDisplay, i: i32) {
    let cv = d.canvas();
    cv.clear(Color::new(10, 20, 30, 255));
    cv.fill_rect(Rect { x: 10 + i % 60, y: 10, w: 40, h: 30 }, Color::new(200, 60, 60, 255));
    cv.fill_circle(80, 70, 25, Color::new(60, 200, 120, 200));
    cv.line(0, 0, 159, 119, Color::new(255, 255, 255, 255));
}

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

    // 1. Polling: draw, present, pump events.
    for i in 0..8 {
        scene(&mut d, i);
        d.flip().expect("flip");
        while d.poll().is_some() {}
        std::thread::sleep(Duration::from_millis(15));
    }

    // 2. The callback loop keeps delivering frames, and reports a resize requested while it runs.
    let (mut frames, mut resized, mut after_resize) = (0, false, 0);
    d.run(0, |d, step| match step {
        RunEvent::Frame => {
            frames += 1;
            scene(d, frames);
            if frames == 5 {
                d.set_size(220, 140);
            }
            if resized {
                after_resize += 1;
            }
            after_resize < 15 && frames < 400
        }
        RunEvent::Input(e) => {
            resized |= e.kind == BK_EV_RESIZED;
            true
        }
    })
    .expect("run");
    assert!(resized, "the loop must report a resize requested while it runs");
    assert!(after_resize >= 15, "frames must keep coming after the resize (got {after_resize})");

    // 3. Frame pacing: about 20 frames in a second. Frames are counted up to the moment the handler first asks to
    //    stop; after that no callback may run at all (some platforms keep delivering queued events for a while).
    let (start, mut paced, mut stopped, mut calls_after_stop) = (Instant::now(), 0, false, 0);
    d.run(20, |_, step| {
        if stopped {
            calls_after_stop += 1;
            return false;
        }
        if let RunEvent::Frame = step {
            paced += 1;
        }
        if start.elapsed() >= Duration::from_millis(1000) {
            stopped = true;
            return false;
        }
        true
    })
    .expect("paced run");
    assert!(
        (8..=32).contains(&paced),
        "20 fps should give roughly 20 frames in a second, got {paced} before the stop request"
    );
    assert_eq!(calls_after_stop, 0, "the handler was called {calls_after_stop} more times after it returned false");

    // 4. A panic in the handler propagates, and the loop can be used again afterwards.
    std::panic::set_hook(Box::new(|_| {}));
    let panicked = catch_unwind(AssertUnwindSafe(|| d.run(0, |_, _| panic!("boom"))));
    let _ = std::panic::take_hook();
    assert!(panicked.is_err(), "a panic in the handler must propagate");
    d.run(0, |_, _| false).expect("the loop is usable after a panic");

    // 5. Running a loop inside a loop is refused, not deadlocked.
    let mut nested = None;
    d.run(0, |d, step| {
        // (an event, such as the pointer passing over the window, can come before the first frame)
        if let RunEvent::Frame = step {
            nested = Some(d.run(0, |_, _| false).is_err());
        }
        nested.is_none()
    })
    .expect("outer run");
    assert_eq!(nested, Some(true), "a nested run must return an error");

    // 6. Polling still works after running a loop.
    scene(&mut d, 1);
    d.flip().expect("flip after run");
    while d.poll().is_some() {}
    drop(d);

    // 7. The window system allows one event loop per process; a second window must still work.
    let mut d2 = GpuDisplay::open(64, 64, "second window").expect("reopen after closing the first window");
    d2.canvas().clear(Color::new(1, 2, 3, 255));
    d2.flip().expect("flip second window");
    println!("ok");
}
