#![forbid(unsafe_code)]
//! Sprite sheets and frame animations: the bookkeeping around transformed blits.
//!
//! A [`SpriteSheet`] cuts an image into a grid of equal frames and gives each frame's rectangle, for
//! the `area` of a [`crate::BlitOptions`]. An [`Animation`] is a sequence of frame numbers, each shown
//! for its own time, played once, looped or back and forth; you feed it the time that passed and ask
//! which frame to show. Neither holds an image, so both work the same with a software `Surface` and a
//! GPU image.
//!
//! ```
//! use brightkiln::{Animation, BlitOptions, Playback, SpriteSheet, Surface};
//!
//! let image = Surface::new(128, 32); // four 32 x 32 frames side by side
//! let sheet = SpriteSheet::grid(128, 32, 32, 32).unwrap();
//! let mut walk = Animation::new(&[0, 1, 2, 3], 0.125, Playback::Loop).unwrap();
//! let mut screen = Surface::new(320, 240);
//! walk.update(0.3); // 0.3 s after the start: the third frame
//! assert_eq!(walk.frame(), 2);
//! let opts = BlitOptions { area: sheet.frame(walk.frame()), ..Default::default() };
//! screen.blit_ex(&image, 100.0, 100.0, &opts);
//! ```

use crate::surface::Rect;

/// A grid of equal frames on an image: `columns` x `rows` frames of `frame_w` x `frame_h`, `margin`
/// pixels in from the image's edges and `spacing` pixels apart. Frames are numbered left to right,
/// then top to bottom, from 0.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpriteSheet {
    /// Width of one frame in pixels.
    pub frame_w: u32,
    /// Height of one frame in pixels.
    pub frame_h: u32,
    /// Pixels between the image's edges and the frames.
    pub margin: u32,
    /// Pixels between neighbouring frames.
    pub spacing: u32,
    /// Frames across.
    pub columns: u32,
    /// Frames down.
    pub rows: u32,
}

impl SpriteSheet {
    /// As many `frame_w` x `frame_h` frames as fit on an `image_w` x `image_h` image, with no gaps.
    /// `None` if a frame size is 0.
    pub fn grid(image_w: u32, image_h: u32, frame_w: u32, frame_h: u32) -> Option<Self> {
        Self::with_gaps(image_w, image_h, frame_w, frame_h, 0, 0)
    }

    /// Like [`SpriteSheet::grid`], with a `margin` around the edges of the image and `spacing` between
    /// frames. Only whole frames count; a sheet where none fits has no frames.
    pub fn with_gaps(
        image_w: u32,
        image_h: u32,
        frame_w: u32,
        frame_h: u32,
        margin: u32,
        spacing: u32,
    ) -> Option<Self> {
        if frame_w == 0 || frame_h == 0 {
            return None;
        }
        let fit = |size: u32, frame: u32| {
            let room = (size as u64).saturating_sub(2 * margin as u64);
            ((room + spacing as u64) / (frame as u64 + spacing as u64)) as u32
        };
        let (columns, rows) = (fit(image_w, frame_w), fit(image_h, frame_h));
        let (columns, rows) = if columns == 0 || rows == 0 { (0, 0) } else { (columns, rows) };
        Some(Self { frame_w, frame_h, margin, spacing, columns, rows })
    }

    /// How many frames the sheet has.
    pub fn len(&self) -> u32 {
        self.columns.saturating_mul(self.rows)
    }

    /// True when the sheet has no frames.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The rectangle of frame `index`, or `None` if there is no such frame (or, for a sheet built by
    /// hand, if it lies beyond the range of `i32`).
    pub fn frame(&self, index: u32) -> Option<Rect> {
        if index >= self.len() || self.frame_w == 0 || self.frame_h == 0 {
            return None;
        }
        let (col, row) = ((index % self.columns) as i64, (index / self.columns) as i64);
        let at = |n: i64, frame: u32| self.margin as i64 + n * (frame as i64 + self.spacing as i64);
        let r = (at(col, self.frame_w), at(row, self.frame_h), self.frame_w as i64, self.frame_h as i64);
        let fits = |v: i64| i32::try_from(v).is_ok();
        (fits(r.0 + r.2) && fits(r.1 + r.3)).then_some(Rect {
            x: r.0 as i32,
            y: r.1 as i32,
            w: r.2 as i32,
            h: r.3 as i32,
        })
    }
}

/// How an [`Animation`] carries on after its last frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Playback {
    /// Start again from the first frame.
    #[default]
    Loop,
    /// Stop on the last frame (see [`Animation::is_finished`]).
    Once,
    /// Play backwards to the first frame, then forwards again, without showing the end frames twice.
    PingPong,
}

/// The longest time one frame may be shown: a million seconds.
pub const BK_MAX_FRAME_TIME: f64 = 1_000_000.0;

/// A sequence of frame numbers (usually [`SpriteSheet`] frames), each shown for its own time.
///
/// Time is kept as a whole number of microseconds, so an animation fed the same updates always shows
/// the same frames, however long it runs. Each update's time is rounded to the nearest microsecond.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Animation {
    frames: Vec<u32>,
    /// `ends[i]`: the time, in microseconds from the start, at which step `i` ends.
    ends: Vec<u64>,
    playback: Playback,
    elapsed: u64,
}

fn micros(seconds: f64) -> Option<u64> {
    (seconds.is_finite() && seconds > 0.0 && seconds <= BK_MAX_FRAME_TIME)
        .then(|| ((seconds * 1e6).round() as u64).max(1))
}

impl Animation {
    /// Show each of `frames` for `frame_time` seconds. `None` if `frames` is empty or the time is not
    /// above 0 and at most [`BK_MAX_FRAME_TIME`].
    pub fn new(frames: &[u32], frame_time: f64, playback: Playback) -> Option<Self> {
        let timed: Vec<(u32, f64)> = frames.iter().map(|&f| (f, frame_time)).collect();
        Self::with_times(&timed, playback)
    }

    /// Show each `(frame, seconds)` pair for its own time. `None` as for [`Animation::new`].
    pub fn with_times(steps: &[(u32, f64)], playback: Playback) -> Option<Self> {
        if steps.is_empty() {
            return None;
        }
        let mut ends = Vec::with_capacity(steps.len());
        let mut total = 0u64;
        for &(_, t) in steps {
            total += micros(t)?; // at most 2^32 steps of 10^12 microseconds: no overflow
            ends.push(total);
        }
        Some(Self { frames: steps.iter().map(|s| s.0).collect(), ends, playback, elapsed: 0 })
    }

    /// Let `seconds` pass. Negative, zero and non-finite times are ignored.
    pub fn update(&mut self, seconds: f64) {
        if seconds.is_finite() && seconds > 0.0 {
            let us = (seconds * 1e6).round();
            self.elapsed = self.elapsed.saturating_add(if us >= u64::MAX as f64 { u64::MAX } else { us as u64 });
        }
    }

    /// Go back to the start.
    pub fn restart(&mut self) {
        self.elapsed = 0;
    }

    /// Seconds since the start (the sum of the updates since the last restart).
    pub fn time(&self) -> f64 {
        self.elapsed as f64 / 1e6
    }

    /// Jump to `seconds` after the start (negative or non-finite means the start).
    pub fn set_time(&mut self, seconds: f64) {
        self.elapsed = 0;
        self.update(seconds);
    }

    /// Seconds one pass through the sequence takes.
    pub fn duration(&self) -> f64 {
        self.total() as f64 / 1e6
    }

    /// How the animation plays (once, looping, ...).
    pub fn playback(&self) -> Playback {
        self.playback
    }

    /// The frame numbers, in order.
    pub fn frames(&self) -> &[u32] {
        &self.frames
    }

    fn total(&self) -> u64 {
        *self.ends.last().expect("an animation has at least one step")
    }

    /// The step at `t` microseconds into one forward pass (`t < total`).
    fn step_at(&self, t: u64) -> usize {
        self.ends.partition_point(|&end| end <= t)
    }

    /// Which step of the sequence is showing now (0 is the first).
    pub fn step(&self) -> usize {
        let (n, total) = (self.ends.len(), self.total());
        match self.playback {
            Playback::Loop => self.step_at(self.elapsed % total),
            Playback::Once if self.elapsed >= total => n - 1,
            Playback::Once => self.step_at(self.elapsed),
            Playback::PingPong => {
                if n <= 2 {
                    return self.step_at(self.elapsed % total);
                }
                // Forward through every step, then back through the middle ones (n-2 down to 1).
                let back = self.ends[n - 2] - self.ends[0];
                let t = self.elapsed % (total + back);
                if t < total {
                    self.step_at(t)
                } else {
                    // Mirror the backward pass onto the middle steps' forward times.
                    let into = t - total; // 0..back, counting from the end of step n-2
                    self.step_at(self.ends[n - 2] - 1 - into)
                }
            }
        }
    }

    /// The frame number to show now.
    pub fn frame(&self) -> u32 {
        self.frames[self.step()]
    }

    /// True once a [`Playback::Once`] animation has reached the end of its last frame; never for the others.
    pub fn is_finished(&self) -> bool {
        self.playback == Playback::Once && self.elapsed >= self.total()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_frames() {
        let s = SpriteSheet::grid(100, 70, 32, 32).unwrap();
        assert_eq!((s.columns, s.rows, s.len()), (3, 2, 6));
        assert_eq!(s.frame(0), Some(Rect { x: 0, y: 0, w: 32, h: 32 }));
        assert_eq!(s.frame(4), Some(Rect { x: 32, y: 32, w: 32, h: 32 }));
        assert_eq!(s.frame(6), None);
        let g = SpriteSheet::with_gaps(2 + 3 * 16 + 2 + 2, 2 + 16 + 2, 16, 16, 2, 1).unwrap();
        assert_eq!((g.columns, g.rows), (3, 1));
        assert_eq!(g.frame(2), Some(Rect { x: 2 + 2 * 17, y: 2, w: 16, h: 16 }));
        assert_eq!(SpriteSheet::with_gaps(56, 20, 16, 16, 2, 1).unwrap().columns, 3); // a spare pixel is fine
        assert_eq!(SpriteSheet::with_gaps(53, 20, 16, 16, 2, 1).unwrap().columns, 2);
        assert!(SpriteSheet::grid(10, 10, 0, 5).is_none());
        let none = SpriteSheet::grid(10, 100, 16, 16).unwrap();
        assert!(none.is_empty() && none.frame(0).is_none());
        let huge = SpriteSheet { frame_w: u32::MAX, frame_h: 1, margin: 0, spacing: 0, columns: 2, rows: 1 };
        assert_eq!(huge.frame(1), None);
    }

    fn steps(a: &mut Animation, dt: f64, n: usize) -> Vec<usize> {
        (0..n)
            .map(|_| {
                let s = a.step();
                a.update(dt);
                s
            })
            .collect()
    }

    #[test]
    fn playback_modes() {
        let mut l = Animation::new(&[7, 8, 9], 0.1, Playback::Loop).unwrap();
        assert_eq!(steps(&mut l, 0.05, 8), [0, 0, 1, 1, 2, 2, 0, 0]);
        let mut o = Animation::new(&[7, 8, 9], 0.1, Playback::Once).unwrap();
        assert_eq!(steps(&mut o, 0.1, 5), [0, 1, 2, 2, 2]);
        assert!(o.is_finished() && o.frame() == 9);
        o.restart();
        assert!(!o.is_finished() && o.frame() == 7);
        let mut p = Animation::new(&[0, 1, 2, 3], 0.1, Playback::PingPong).unwrap();
        assert_eq!(steps(&mut p, 0.1, 13), [0, 1, 2, 3, 2, 1, 0, 1, 2, 3, 2, 1, 0]);
        let mut p2 = Animation::new(&[0, 1], 0.1, Playback::PingPong).unwrap();
        assert_eq!(steps(&mut p2, 0.1, 4), [0, 1, 0, 1]);
        let mut p1 = Animation::new(&[5], 0.1, Playback::PingPong).unwrap();
        assert_eq!(steps(&mut p1, 0.1, 3), [0, 0, 0]);
    }

    #[test]
    fn uneven_times_and_pingpong_holds_each_frame_its_own_time() {
        let a = Animation::with_times(&[(0, 0.1), (1, 0.3), (2, 0.2), (3, 0.05)], Playback::PingPong).unwrap();
        let at = |ms: u64| {
            let mut b = a.clone();
            b.set_time(ms as f64 / 1000.0);
            b.step()
        };
        // Forward: 0..100 step 0, ..400 step 1, ..600 step 2, ..650 step 3; back: ..850 step 2, ..1150 step 1.
        for (ms, want) in [(0, 0), (99, 0), (100, 1), (399, 1), (400, 2), (649, 3), (650, 2), (849, 2), (850, 1)] {
            assert_eq!(at(ms), want, "{ms} ms");
        }
        assert_eq!(at(1149), 1);
        assert_eq!(at(1150), 0); // the next cycle
    }

    #[test]
    fn rejects_bad_input_and_ignores_bad_updates() {
        assert!(Animation::new(&[], 0.1, Playback::Loop).is_none());
        for t in [0.0, -1.0, f64::NAN, f64::INFINITY, 2e6] {
            assert!(Animation::new(&[1], t, Playback::Loop).is_none(), "{t}");
        }
        let mut a = Animation::new(&[1, 2], 0.5, Playback::Loop).unwrap();
        for t in [-1.0, f64::NAN, f64::NEG_INFINITY, 0.0] {
            a.update(t);
        }
        assert_eq!(a.time(), 0.0);
        a.update(f64::INFINITY);
        assert_eq!(a.time(), 0.0);
        a.update(1e300); // saturates, keeps working
        let _ = (a.frame(), a.step());
        assert_eq!(Animation::new(&[1], 1e-9, Playback::Loop).unwrap().duration(), 1e-6);
        // at least a microsecond
    }

    #[test]
    fn many_small_updates_land_like_one_big_one() {
        let mut a = Animation::new(&[0, 1, 2, 3, 4], 1.0 / 12.0, Playback::Loop).unwrap();
        for _ in 0..6000 {
            a.update(0.001);
        }
        let mut b = a.clone();
        b.set_time(6.0);
        assert_eq!((a.time(), a.step()), (b.time(), b.step()));
    }
}
