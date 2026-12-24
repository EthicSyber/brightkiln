//! Bouncing ball on the software window.
//!
//!     cargo run --release --example bounce            # callback loop: keeps drawing while you hold the window (macOS)
//!     cargo run --release --example bounce -- --poll  # the polling loop, for comparison: freezes on macOS meanwhile
//!
//! Arrow keys nudge the ball, a click teleports it, Esc quits. See demo_common.rs for `--frames`, `--log-stalls` and
//! `--out FOLDER` (no window: pictures and a log).

#[path = "../common/ball.rs"]
mod ball;
#[path = "../common/demo_common.rs"]
mod demo_common;

use brightkiln::Surface;
use demo_common::{finish, Golden, Offscreen, Options, Result};

fn start() -> Result<()> {
    let o = Options { gpu: false, ..Options::read() };
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        ball::play(&mut golden, &mut Offscreen::Surface(Surface::new(ball::W, ball::H)))?;
        return golden.close();
    }
    ball::window(&o, "brightkiln bounce")
}

fn main() {
    finish(start());
}
