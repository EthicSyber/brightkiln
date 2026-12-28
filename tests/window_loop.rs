//! What a polling loop and `run()` promise of each other, on software windows: `run()` starts when nothing is waiting,
//! windows stay open and shown after it, and a change is told once, whichever of the two is running.
//!
//! This test has no harness because winit must run on the main thread. Set BRIGHTKILN_REQUIRE_DISPLAY=1 to
//! fail, instead of skip, when no window can be opened.
#![cfg(feature = "window")]

use brightkiln::{
    Color, Display, InputEvent, RunEvent, BK_EV_FOCUSGAINED, BK_EV_FOCUSLOST, BK_EV_MOUSEMOTION, BK_EV_RESIZED,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

type Shared = Rc<RefCell<Display>>;

static STEP: AtomicU64 = AtomicU64::new(0);
/// The longest a step may take: a loop that waits for ever fails the test instead of hanging it.
const LIMIT: Duration = Duration::from_secs(60);

fn step(name: &str) {
    println!("{name}");
    STEP.fetch_add(1, Ordering::SeqCst);
}

fn watch() {
    std::thread::spawn(|| {
        let (mut seen, mut since) = (0, Instant::now());
        loop {
            std::thread::sleep(Duration::from_millis(200));
            let now = STEP.load(Ordering::SeqCst);
            if now != seen {
                (seen, since) = (now, Instant::now());
            } else if since.elapsed() > LIMIT {
                eprintln!("FAIL: the last step above did not end in {LIMIT:?}");
                std::process::exit(1);
            }
        }
    });
}

/// Polls until no window has had an event for `quiet`.
fn settle(windows: &[&Shared], quiet: Duration) -> Vec<InputEvent> {
    let (mut out, mut last, start) = (Vec::new(), Instant::now(), Instant::now());
    while last.elapsed() < quiet && start.elapsed() < Duration::from_secs(20) {
        for w in windows {
            while let Some(e) = w.borrow_mut().poll() {
                if e.kind != BK_EV_MOUSEMOTION {
                    last = Instant::now();
                }
                out.push(e);
            }
            w.borrow_mut().flip().expect("flip");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    out
}

/// Runs `main`'s loop for `frames` frames with `joined` drawn by it: the events, and how often `joined` was drawn.
fn run(main: &Shared, joined: &Shared, frames: u32) -> (Vec<InputEvent>, u32) {
    let drawn = Rc::new(Cell::new(0));
    let count = drawn.clone();
    Display::set_on_frame(joined, move |d| {
        d.surface().fill(Color::new(0, 90, 0, 255));
        count.set(count.get() + 1);
        true
    })
    .expect("set_on_frame");
    let (mut n, mut events) = (0, Vec::new());
    main.borrow_mut()
        .run(60, |d, ev| match ev {
            RunEvent::Frame => {
                d.surface().fill(Color::new(90, 0, 0, 255));
                n += 1;
                n < frames
            }
            RunEvent::Input(e) => {
                events.push(e);
                true
            }
        })
        .expect("run");
    joined.borrow().clear_on_frame();
    (events, drawn.get())
}

/// The size events of a window, as what they say.
fn sizes(evs: &[InputEvent], window: u32) -> Vec<(i32, i32)> {
    evs.iter().filter(|e| e.kind == BK_EV_RESIZED && e.window == window).map(|e| (e.c, e.d)).collect()
}

/// All that a window's size events say, for a failure's message: physical and logical size, and the scale.
fn full(evs: &[InputEvent], window: u32) -> Vec<(i32, i32, i32, i32, f32)> {
    let of = evs.iter().filter(|e| e.kind == BK_EV_RESIZED && e.window == window);
    of.map(|e| (e.a, e.b, e.c, e.d, e.fx)).collect()
}

/// No size or focus told twice in a row to a window.
fn nothing_twice(evs: &[InputEvent], windows: &[u32]) {
    for &w in windows {
        let s = sizes(evs, w);
        assert!(
            s.windows(2).all(|p| p[0] != p[1]),
            "a size told twice to window {w}: {s:?}, in full {:?}",
            full(evs, w)
        );
        let f: Vec<u32> = evs
            .iter()
            .filter(|e| e.window == w && matches!(e.kind, BK_EV_FOCUSGAINED | BK_EV_FOCUSLOST))
            .map(|e| e.kind)
            .collect();
        assert!(f.windows(2).all(|p| p[0] != p[1]), "a focus change told twice to window {w}: {f:?}");
    }
}

fn main() {
    let require = std::env::var("BRIGHTKILN_REQUIRE_DISPLAY").is_ok();
    // Neither covers the other, wherever the system puts them: a covered window is not drawn by a loop.
    let wide = match Display::open(480, 160, "brightkiln window loop, wide") {
        Ok(d) => Rc::new(RefCell::new(d)),
        Err(e) if require => {
            eprintln!("FAIL: could not open a window: {e}");
            std::process::exit(1);
        }
        Err(e) => {
            println!("SKIP: no window can be opened here ({e})");
            return;
        }
    };
    watch();
    let tall = Rc::new(RefCell::new(Display::open(200, 400, "brightkiln window loop, tall").expect("a second window")));
    let ids = [wide.borrow().id(), tall.borrow().id()];
    let quiet = Duration::from_millis(500);

    step("the screens can be listed");
    let n = wide.borrow().monitor_count();
    assert!((0..n).all(|i| wide.borrow().monitor_info(i).is_ok() && wide.borrow().video_modes(i).is_ok()));

    step("polled until nothing is waiting");
    let mut told = settle(&[&wide, &tall], quiet);

    step("a loop starts when nothing is waiting, and draws both");
    let (evs, drawn) = run(&wide, &tall, 20);
    told.extend(evs);
    assert!(drawn > 0, "the joined window was not drawn");

    step("both windows are still shown after it");
    let (evs, drawn) = run(&tall, &wide, 20);
    told.extend(evs);
    assert!(drawn > 0, "the first loop's window is gone after it");
    let (evs, drawn) = run(&wide, &tall, 20);
    told.extend(evs);
    assert!(drawn > 0, "the second loop's window is gone after it");
    told.extend(settle(&[&wide, &tall], quiet));

    step("a size set between two polls is told once");
    tall.borrow().set_size(220, 420);
    let evs = settle(&[&wide, &tall], quiet);
    assert_eq!(sizes(&evs, ids[1]).last(), Some(&(220, 420)));
    told.extend(evs);

    step("a size set just before a loop is told once, in it or after it");
    wide.borrow().set_size(500, 180);
    let (mut evs, _) = run(&wide, &tall, 30);
    evs.extend(settle(&[&wide, &tall], quiet));
    assert_eq!(sizes(&evs, ids[0]).last(), Some(&(500, 180)));
    told.extend(evs);

    step("a size set in a loop's last frame is told by the next loop or poll");
    wide.borrow_mut()
        .run(60, |d, ev| match ev {
            RunEvent::Frame => {
                d.set_size(460, 170);
                false
            }
            RunEvent::Input(e) => {
                told.push(e);
                true
            }
        })
        .expect("run");
    let evs = settle(&[&wide, &tall], quiet);
    assert_eq!(sizes(&evs, ids[0]).last(), Some(&(460, 170)));
    told.extend(evs);

    step("and by a loop straight after it");
    wide.borrow_mut()
        .run(60, |d, ev| {
            d.set_size(470, 175);
            matches!(ev, RunEvent::Input(_))
        })
        .expect("run");
    let (mut evs, _) = run(&wide, &tall, 20);
    evs.extend(settle(&[&wide, &tall], quiet));
    assert_eq!(sizes(&evs, ids[0]).last(), Some(&(470, 175)));
    told.extend(evs);

    step("nothing was told twice");
    nothing_twice(&told, &ids);

    step("a window opened after a loop is drawn by the next");
    let late = Rc::new(RefCell::new(Display::open(240, 300, "brightkiln window loop, late").expect("a third window")));
    let (_, drawn) = run(&wide, &late, 20);
    assert!(drawn > 0, "the late window was not drawn");
    println!("ok");
}
