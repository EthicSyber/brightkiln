//! A timer scheduler that holds no callbacks.
//!
//! It tracks which timers exist and when they are due, and when asked it hands back the ids of the ones that are.
//! What an id *means* (which function to call, which event to post) is the caller's business, so the same core
//! serves every language: the C interface needs no function pointers, and Python keeps its own table of callbacks.
//!
//! - A timer is *one-shot* or *repeating*. Timers that are due together come back in the order they were created.
//! - A repeating timer that falls behind (the program was busy for several of its intervals) fires **once**, and
//!   its next tick stays on its original rhythm; the missed ticks are skipped, not replayed in a burst.
//! - The clock is either the real monotonic clock, or a *manual* one that only moves when `advance` is called,
//!   which makes timing exactly testable and lets a game run a simulation at any speed.
//! - Not thread-safe: use one scheduler from one thread.
//!
//! ```
//! use brightkiln::Timers;
//!
//! let mut timers = Timers::new(true); // a manual clock
//! let once = timers.add(100, 0).unwrap();
//! let tick = timers.add(50, 50).unwrap();
//! timers.advance(100).unwrap(); // `tick` fell behind: it fires once, not twice
//! assert_eq!(timers.poll(10), [tick, once]);
//! ```

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::time::Instant;

/// The most timers that can exist at once.
pub const BK_MAX_TIMERS: usize = 100_000;

enum Clock {
    Real(Instant),
    Manual(u64),
}

struct Entry {
    due: u64,
    /// 0 for a one-shot timer, otherwise the milliseconds between repeats.
    interval: u64,
}

/// A timer scheduler (see the module docs).
pub struct Timers {
    clock: Clock,
    next_id: u32,
    entries: HashMap<u32, Entry>,
    // (due, id), smallest first. Cancelling leaves stale items behind; they are recognised (the entry is gone or
    // has a different due time) and skipped, and the heap is rebuilt when it fills with them.
    heap: BinaryHeap<Reverse<(u64, u32)>>,
}

impl Timers {
    /// A scheduler on the real monotonic clock, or (`manual`) on a clock that moves only with `advance`.
    pub fn new(manual: bool) -> Self {
        Self {
            clock: if manual { Clock::Manual(0) } else { Clock::Real(Instant::now()) },
            next_id: 1,
            entries: HashMap::new(),
            heap: BinaryHeap::new(),
        }
    }

    /// Milliseconds on this scheduler's clock.
    pub fn now_ms(&self) -> u64 {
        match &self.clock {
            Clock::Real(start) => start.elapsed().as_millis().min(u64::MAX as u128) as u64,
            Clock::Manual(ms) => *ms,
        }
    }

    /// Move a manual clock forward. An error for a real clock.
    pub fn advance(&mut self, ms: u64) -> Result<(), TimersError> {
        match &mut self.clock {
            Clock::Manual(now) => {
                *now = now.saturating_add(ms);
                Ok(())
            }
            Clock::Real(_) => Err("this scheduler uses the real clock; only a manual one can be advanced".into()),
        }
    }

    /// Start a timer that is first due `delay_ms` from now, and then, if `repeat_ms` is not 0, every `repeat_ms`.
    /// Returns its id (never reused by this scheduler).
    pub fn add(&mut self, delay_ms: u64, repeat_ms: u64) -> Result<u32, TimersError> {
        if self.entries.len() >= BK_MAX_TIMERS {
            return Err(TimersError::new(
                crate::ErrorKind::Limit,
                format!("too many timers (the limit is {BK_MAX_TIMERS})"),
            ));
        }
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or_else(|| TimersError::new(crate::ErrorKind::Limit, "the scheduler has run out of timer ids"))?;
        let due = self.now_ms().saturating_add(delay_ms);
        self.entries.insert(id, Entry { due, interval: repeat_ms });
        self.heap.push(Reverse((due, id)));
        Ok(id)
    }

    /// Stop a timer. True if it was active.
    pub fn cancel(&mut self, id: u32) -> bool {
        let was = self.entries.remove(&id).is_some();
        self.compact_if_needed();
        was
    }

    /// Does a timer with this id exist?
    pub fn is_active(&self, id: u32) -> bool {
        self.entries.contains_key(&id)
    }

    /// How many timers are active.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when there are no timers.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Cancel every timer.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.heap.clear();
    }

    /// Take up to `max` timers that are due now, earliest first, and reschedule the repeating ones.
    /// Each timer appears at most once per call.
    pub fn poll(&mut self, max: usize) -> Vec<u32> {
        let now = self.now_ms();
        let mut fired = Vec::new();
        while fired.len() < max {
            let Some(&Reverse((due, id))) = self.heap.peek() else { break };
            if due > now {
                break;
            }
            self.heap.pop();
            match self.entries.get_mut(&id) {
                Some(e) if e.due == due => {
                    fired.push(id);
                    // how many whole intervals were missed (None for a one-shot timer, whose interval is 0)
                    match (now - due).checked_div(e.interval) {
                        None => {
                            self.entries.remove(&id);
                        }
                        Some(skipped) => {
                            // keep the rhythm; skip the ticks that were missed
                            let next = due.saturating_add(e.interval.saturating_mul(skipped.saturating_add(1)));
                            if next <= now {
                                // Only possible at the very end of the clock's range, where the sum saturates: the
                                // timer can never be due again, and keeping it would fire it on every poll.
                                self.entries.remove(&id);
                            } else {
                                e.due = next;
                                self.heap.push(Reverse((next, id)));
                            }
                        }
                    }
                }
                _ => {} // a stale heap item
            }
        }
        fired
    }

    /// Milliseconds until the next timer is due (0 if one is due now); None if there are no timers.
    pub fn next_due_in_ms(&mut self) -> Option<u64> {
        while let Some(&Reverse((due, id))) = self.heap.peek() {
            if self.entries.get(&id).is_some_and(|e| e.due == due) {
                return Some(due.saturating_sub(self.now_ms()));
            }
            self.heap.pop();
        }
        None
    }

    fn compact_if_needed(&mut self) {
        if self.heap.len() > 4 * self.entries.len() + 64 {
            let entries = &self.entries;
            let live: Vec<_> =
                self.heap.drain().filter(|Reverse((due, id))| entries.get(id).is_some_and(|e| e.due == *due)).collect();
            self.heap = live.into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manual() -> Timers {
        Timers::new(true)
    }

    #[test]
    fn a_one_shot_timer_fires_once_at_its_time() {
        let mut t = manual();
        let id = t.add(10, 0).unwrap();
        assert!(t.poll(8).is_empty());
        t.advance(9).unwrap();
        assert!(t.poll(8).is_empty(), "not yet: 9 of 10 ms");
        t.advance(1).unwrap();
        assert_eq!(t.poll(8), vec![id]);
        assert!(!t.is_active(id), "a one-shot timer is gone once it has fired");
        t.advance(100).unwrap();
        assert!(t.poll(8).is_empty());
    }

    #[test]
    fn a_zero_delay_fires_on_the_next_poll() {
        let mut t = manual();
        let id = t.add(0, 0).unwrap();
        assert_eq!(t.poll(8), vec![id]);
    }

    #[test]
    fn a_repeating_timer_keeps_its_rhythm() {
        let mut t = manual();
        let id = t.add(100, 100).unwrap();
        let mut fired_at = Vec::new();
        for _ in 0..40 {
            t.advance(25).unwrap();
            if t.poll(8) == vec![id] {
                fired_at.push(t.now_ms());
            }
        }
        assert_eq!(fired_at, vec![100, 200, 300, 400, 500, 600, 700, 800, 900, 1000]);
    }

    #[test]
    fn a_late_repeating_timer_fires_once_and_skips_the_ticks_it_missed() {
        let mut t = manual();
        let id = t.add(100, 100).unwrap();
        t.advance(450).unwrap(); // ticks were due at 100, 200, 300 and 400
        assert_eq!(t.poll(8), vec![id], "once, not four times");
        assert!(t.poll(8).is_empty(), "and not again until the next tick");
        assert_eq!(t.next_due_in_ms(), Some(50), "the next tick is at 500, on the original rhythm");
        t.advance(50).unwrap();
        assert_eq!(t.poll(8), vec![id]);
    }

    #[test]
    fn a_timer_first_due_later_than_its_interval() {
        let mut t = manual();
        let id = t.add(250, 100).unwrap(); // first at 250, then 350, 450...
        t.advance(249).unwrap();
        assert!(t.poll(8).is_empty());
        t.advance(1).unwrap();
        assert_eq!(t.poll(8), vec![id]);
        assert_eq!(t.next_due_in_ms(), Some(100));
    }

    #[test]
    fn timers_due_together_come_back_in_the_order_they_were_made() {
        let mut t = manual();
        let (a, b, c) = (t.add(10, 0).unwrap(), t.add(5, 0).unwrap(), t.add(10, 0).unwrap());
        t.advance(10).unwrap();
        assert_eq!(t.poll(8), vec![b, a, c], "earliest due first, then by creation order");
    }

    #[test]
    fn cancelling_stops_a_timer_and_reports_whether_it_was_active() {
        let mut t = manual();
        let (a, b) = (t.add(10, 0).unwrap(), t.add(10, 10).unwrap());
        assert!(t.cancel(a) && t.cancel(b));
        assert!(!t.cancel(a), "already cancelled");
        assert!(!t.cancel(999), "never existed");
        t.advance(100).unwrap();
        assert!(t.poll(8).is_empty());
        assert!(t.is_empty());
    }

    #[test]
    fn poll_returns_at_most_the_number_asked_for_and_leaves_the_rest_due() {
        let mut t = manual();
        let ids: Vec<u32> = (0..5).map(|_| t.add(1, 0).unwrap()).collect();
        t.advance(1).unwrap();
        assert_eq!(t.poll(2), ids[..2]);
        assert_eq!(t.poll(2), ids[2..4]);
        assert_eq!(t.poll(2), ids[4..]);
        assert!(t.poll(2).is_empty());
    }

    #[test]
    fn ids_are_never_reused() {
        let mut t = manual();
        let a = t.add(1, 0).unwrap();
        t.cancel(a);
        let b = t.add(1, 0).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn next_due_counts_down_and_ignores_cancelled_timers() {
        let mut t = manual();
        assert_eq!(t.next_due_in_ms(), None);
        let early = t.add(10, 0).unwrap();
        t.add(30, 0).unwrap();
        assert_eq!(t.next_due_in_ms(), Some(10));
        t.advance(4).unwrap();
        assert_eq!(t.next_due_in_ms(), Some(6));
        t.cancel(early);
        assert_eq!(t.next_due_in_ms(), Some(26));
        t.advance(100).unwrap();
        assert_eq!(t.next_due_in_ms(), Some(0), "overdue means due now");
    }

    #[test]
    fn huge_delays_do_not_overflow() {
        let mut t = manual();
        let id = t.add(u64::MAX, 0).unwrap();
        t.advance(u64::MAX).unwrap();
        t.advance(u64::MAX).unwrap(); // the clock saturates too
        assert_eq!(t.poll(8), vec![id]);
        let r = t.add(1, u64::MAX).unwrap();
        t.advance(1).unwrap();
        assert_eq!(t.poll(8), vec![r], "a timer appears at most once per poll, even when the clock is at its limit");
        assert!(t.poll(8).is_empty());
        assert!(!t.is_active(r), "and one that can never be due again is dropped");
    }

    #[test]
    fn there_is_a_limit_and_it_is_an_error_not_a_crash() {
        let mut t = manual();
        for _ in 0..BK_MAX_TIMERS {
            t.add(1000, 0).unwrap();
        }
        assert!(t.add(1, 0).unwrap_err().message.contains("too many timers"));
        t.clear();
        assert!(t.is_empty());
        t.add(1, 0).unwrap();
    }

    #[test]
    fn only_a_manual_clock_can_be_advanced() {
        assert!(Timers::new(false).advance(5).is_err());
        assert!(manual().advance(5).is_ok());
    }

    #[test]
    fn the_real_clock_runs_and_a_short_timer_fires() {
        let mut t = Timers::new(false);
        let id = t.add(15, 0).unwrap();
        assert!(t.poll(8).is_empty());
        std::thread::sleep(std::time::Duration::from_millis(40));
        assert!(t.now_ms() >= 40);
        assert_eq!(t.poll(8), vec![id]);
    }

    #[test]
    fn cancelling_many_timers_does_not_let_the_heap_grow_without_bound() {
        let mut t = manual();
        for _ in 0..10_000 {
            let id = t.add(1_000_000, 0).unwrap();
            t.cancel(id);
        }
        assert!(t.heap.len() < 1000, "the heap holds {} stale items", t.heap.len());
    }
}

crate::error::area_error!(
    /// What went wrong in a [`Timers`] call (0.36: was a `String`): a [`kind`](crate::ErrorKind) and a message.
    /// Too many timers is [`Limit`](crate::ErrorKind::Limit); advancing a real clock is
    /// [`Invalid`](crate::ErrorKind::Invalid).
    TimersError
);
