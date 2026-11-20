//! Running a batch's items on several threads: admission in item order under a memory budget ([`Sched`]), the
//! estimate each item takes, and turning panics into errors.

use super::run::Progress;
use std::any::Any;
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Condvar, Mutex, MutexGuard};

/// What a panic said, as text.
pub(crate) fn panic_message(p: &(dyn Any + Send)) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "a panic with no message".to_owned()
    }
}

/// The work queue and the memory budget shared by the workers and the committing thread.
///
/// Items are taken in index order (`seq` counts them) and admitted strictly in that order: item `seq` waits until
/// every earlier one is admitted and its estimate fits in what is left of the budget (or nothing is charged, so an
/// item larger than the whole budget runs alone). Its charge goes back when it is committed or thrown away.
pub(super) struct Sched<T> {
    state: Mutex<State<T>>,
    cv: Condvar,
    budget: u64,
    /// Items taken and not yet released, at most.
    cap: usize,
}

struct State<T> {
    queue: VecDeque<T>,
    /// Items taken so far.
    taken: usize,
    /// Items admitted (or passed over) so far.
    admitted: usize,
    /// Bytes charged now.
    charged: u64,
    /// Items taken and not yet released.
    in_flight: usize,
    /// No more work: take nothing, admit nothing.
    halt: bool,
}

impl<T> Sched<T> {
    /// A queue for items taken `cap` at a time (at least 1): an item counts from when it is taken until it is
    /// released, so a made item waiting for an earlier one's commit still counts.
    pub(super) fn new(queue: VecDeque<T>, budget: u64, cap: usize) -> Sched<T> {
        let state = State { queue, taken: 0, admitted: 0, charged: 0, in_flight: 0, halt: false };
        Sched { state: Mutex::new(state), cv: Condvar::new(), budget, cap: cap.max(1) }
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        // No code that can panic runs while the lock is held, but never panic on a poisoned lock either.
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn wait<'g>(&self, g: MutexGuard<'g, State<T>>) -> MutexGuard<'g, State<T>> {
        self.cv.wait(g).unwrap_or_else(|p| p.into_inner())
    }

    fn show(s: &State<T>, progress: &Progress) {
        progress.in_flight.store(s.in_flight, Ordering::Relaxed);
        progress.bytes_in_flight.store(s.charged, Ordering::Relaxed);
    }

    /// The next item and its turn, once fewer than `cap` items are in flight; `None` when the run is halted or
    /// nothing is left.
    pub(super) fn take(&self, progress: &Progress) -> Option<(usize, T)> {
        let mut s = self.lock();
        loop {
            if s.halt || s.queue.is_empty() {
                return None;
            }
            if s.in_flight < self.cap {
                break;
            }
            s = self.wait(s);
        }
        let item = s.queue.pop_front()?;
        let seq = s.taken;
        s.taken += 1;
        s.in_flight += 1;
        Self::show(&s, progress);
        Some((seq, item))
    }

    /// Waits for turn `seq` and room for `bytes`, then charges them. False when the run halted first.
    pub(super) fn admit(&self, seq: usize, bytes: u64, progress: &Progress) -> bool {
        let mut s = self.lock();
        loop {
            if s.halt {
                return false;
            }
            if s.admitted == seq && (s.charged == 0 || s.charged.saturating_add(bytes) <= self.budget) {
                s.admitted += 1;
                s.charged = s.charged.saturating_add(bytes);
                Self::show(&s, progress);
                self.cv.notify_all();
                return true;
            }
            s = self.wait(s);
        }
    }

    /// Waits for turn `seq` and gives it up without charging anything (an item that failed before admission).
    pub(super) fn pass(&self, seq: usize) {
        let mut s = self.lock();
        loop {
            if s.halt {
                return;
            }
            if s.admitted == seq {
                s.admitted += 1;
                self.cv.notify_all();
                return;
            }
            s = self.wait(s);
        }
    }

    /// Changes an admitted item's charge from `old` to `new` bytes.
    pub(super) fn recharge(&self, old: u64, new: u64, progress: &Progress) {
        let mut s = self.lock();
        s.charged = s.charged.saturating_sub(old).saturating_add(new);
        Self::show(&s, progress);
        self.cv.notify_all();
    }

    /// An item is done with: its charge goes back.
    pub(super) fn release(&self, charge: u64, progress: &Progress) {
        let mut s = self.lock();
        s.charged = s.charged.saturating_sub(charge);
        s.in_flight = s.in_flight.saturating_sub(1);
        Self::show(&s, progress);
        self.cv.notify_all();
    }

    /// Stops the run: nothing more is taken or admitted, and waiting workers give up.
    pub(super) fn halt(&self) {
        self.lock().halt = true;
        self.cv.notify_all();
    }

    /// Ends the run's counts (items thrown away after a halt are not released one by one).
    pub(super) fn clear(&self, progress: &Progress) {
        let mut s = self.lock();
        s.in_flight = 0;
        s.charged = 0;
        Self::show(&s, progress);
    }
}

/// An item's place in the admission order and what it is charged.
pub(super) struct Ticket<'s, T> {
    sched: &'s Sched<T>,
    progress: &'s Progress,
    seq: usize,
    /// The bytes charged now.
    pub(super) charge: u64,
    passed: bool,
}

impl<'s, T> Ticket<'s, T> {
    pub(super) fn new(sched: &'s Sched<T>, progress: &'s Progress, seq: usize) -> Ticket<'s, T> {
        Ticket { sched, progress, seq, charge: 0, passed: false }
    }

    /// The whole budget (what an item whose size cannot be known takes).
    pub(super) fn budget(&self) -> u64 {
        self.sched.budget
    }

    /// Waits for the item's turn and room for `bytes`. False when the run halted first.
    pub(super) fn admit(&mut self, bytes: u64) -> bool {
        if self.passed {
            return true;
        }
        self.passed = true;
        if self.sched.admit(self.seq, bytes, self.progress) {
            self.charge = bytes;
            true
        } else {
            false
        }
    }

    /// Changes the charge to `bytes` (what the item still holds once it is made).
    pub(super) fn recharge(&mut self, bytes: u64) {
        if self.passed && bytes != self.charge {
            self.sched.recharge(self.charge, bytes, self.progress);
            self.charge = bytes;
        }
    }

    /// Gives up the turn if the item never took it (it failed before admission), so later items are not held.
    pub(super) fn finish(&mut self) {
        if !self.passed {
            self.passed = true;
            self.sched.pass(self.seq);
        }
    }
}

/// The frame count in an animated PNG's `acTL` chunk (before the image data), when there is one.
pub(super) fn apng_frames(b: &[u8]) -> Option<u32> {
    let mut pos = 8usize;
    while pos.checked_add(16).is_some_and(|e| e <= b.len()) {
        let len = u32::from_be_bytes([b[pos], b[pos + 1], b[pos + 2], b[pos + 3]]) as usize;
        let name = &b[pos + 4..pos + 8];
        if name == b"acTL" && len == 8 {
            return Some(u32::from_be_bytes([b[pos + 8], b[pos + 9], b[pos + 10], b[pos + 11]]));
        }
        if name == b"IDAT" {
            return None;
        }
        pos = pos.checked_add(len)?.checked_add(12)?;
    }
    None
}

/// Memory estimates: `3 ×` what the decoded picture(s) take.
pub(super) fn three(bytes: u64) -> u64 {
    bytes.saturating_mul(3)
}

/// The bytes of `frames` composed canvases of `w` x `h` (RGBA8, or RGBA16 when `wide`).
pub(super) fn canvases(w: u32, h: u32, frames: u64, wide: bool) -> u64 {
    (w as u64 * h as u64).saturating_mul(if wide { 8 } else { 4 }).saturating_mul(frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn admission_in_order_under_a_budget() {
        let p = Progress::new();
        let s: Sched<u32> = Sched::new((0..4).collect(), 100, 2);
        let (a, b) = (s.take(&p).unwrap(), s.take(&p).unwrap());
        assert_eq!((a.0, b.0), (0, 1));
        assert!(s.admit(0, 150, &p)); // larger than the budget, but nothing is charged: runs alone
        assert_eq!(p.snapshot().bytes_in_flight, 150);
        assert_eq!(p.snapshot().in_flight, 2);
        let s = Arc::new(s);
        let (s2, p2) = (s.clone(), Arc::new(Progress::new()));
        let h = std::thread::spawn(move || s2.admit(1, 10, &p2));
        // Two are in flight: a third waits for one to be released.
        let s3 = s.clone();
        let h3 = std::thread::spawn(move || s3.take(&Progress::new()).map(|t| t.0));
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(!h.is_finished(), "item 1 waits for item 0's bytes");
        assert!(!h3.is_finished(), "the third item waits");
        s.release(150, &p);
        assert!(h.join().unwrap());
        assert_eq!(h3.join().unwrap(), Some(2));
        // Turn 2 is passed over without a charge; turn 3 then fits.
        s.pass(2);
        assert!(s.admit(3, 90, &p));
        s.halt();
        assert!(s.take(&p).is_none());
        assert!(!s.admit(4, 0, &p));
    }

    #[test]
    fn apng_frame_count() {
        let mut f = b"\x89PNG\r\n\x1a\n".to_vec();
        f.extend_from_slice(&13u32.to_be_bytes());
        f.extend_from_slice(b"IHDR");
        f.extend_from_slice(&[0; 17]);
        f.extend_from_slice(&8u32.to_be_bytes());
        f.extend_from_slice(b"acTL");
        f.extend_from_slice(&7u32.to_be_bytes());
        f.extend_from_slice(&[0; 8]);
        assert_eq!(apng_frames(&f), Some(7));
        assert_eq!(apng_frames(&f[..40]), None);
        assert_eq!(apng_frames(b"\x89PNG\r\n\x1a\n\xff\xff\xff\xffIHDR"), None);
    }

    #[test]
    fn panic_text() {
        let e = std::panic::catch_unwind(|| panic!("boom {}", 1)).unwrap_err();
        assert_eq!(panic_message(e.as_ref()), "boom 1");
        let e = std::panic::catch_unwind(|| std::panic::panic_any(5u8)).unwrap_err();
        assert_eq!(panic_message(e.as_ref()), "a panic with no message");
    }
}
