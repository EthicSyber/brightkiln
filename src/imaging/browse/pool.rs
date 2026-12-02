//! Worker threads for the browser: jobs by key and priority, generations, cancelling, and workers that hang (a
//! network folder that stops answering) set aside and replaced.

use crate::imaging::{ErrorKind, ImagingError};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How soon a job is wanted: what shows comes first, then what is about to show, then the rest. Jobs of one
/// priority run in the order they were asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// Showing now.
    Visible,
    /// About to show (the next screen).
    Soon,
    /// Wanted some time.
    Later,
}

/// At most this many workers are set aside as hanging at once (each is still a thread, blocked in the system).
pub(crate) const MAX_ABANDONED: usize = 4;

/// A job: its work, run on a worker.
pub(crate) type Work<T> = Box<dyn FnOnce() -> Result<T, ImagingError> + Send>;

/// A finished job: its key and result.
pub(crate) type Finished<T> = (u64, Result<T, ImagingError>);

struct Queued<T> {
    key: u64,
    work: Work<T>,
}

/// A job a worker runs: its key, number, generation and start.
#[derive(Clone, Copy)]
struct Busy {
    key: u64,
    seq: u64,
    gen: u64,
    started: Instant,
}

#[derive(Default)]
struct Slot {
    busy: Option<Busy>,
    /// Set aside as hanging: its job was answered "not responding", its result will be dropped.
    abandoned: bool,
    /// The thread has ended (or never started).
    gone: bool,
}

struct State<T> {
    queue: BTreeMap<(Priority, u64), Queued<T>>,
    /// Where each queued key is in `queue`.
    queued: HashMap<u64, (Priority, u64)>,
    /// Running jobs (by number) whose results are not wanted any more.
    dropped: HashSet<u64>,
    done: Vec<Finished<T>>,
    gen: u64,
    seq: u64,
    slots: Vec<Slot>,
    wanted: usize,
    stop: bool,
    stuck_after: Duration,
}

impl<T> State<T> {
    fn active(&self) -> usize {
        self.slots.iter().filter(|s| !s.gone && !s.abandoned).count()
    }
    fn abandoned(&self) -> usize {
        self.slots.iter().filter(|s| !s.gone && s.abandoned).count()
    }
    fn unqueue(&mut self, key: u64) -> bool {
        match self.queued.remove(&key) {
            Some(at) => self.queue.remove(&at).is_some(),
            None => false,
        }
    }
}

struct Shared<T> {
    state: Mutex<State<T>>,
    /// Workers wait on this for jobs.
    work: Condvar,
    /// Callers wait on this for results.
    done: Condvar,
    live: Arc<AtomicUsize>,
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// A set of worker threads running keyed jobs, polled for results (no callbacks).
pub(crate) struct Pool<T: Send + 'static> {
    shared: Arc<Shared<T>>,
}

impl<T: Send + 'static> Pool<T> {
    /// A pool of `threads` workers (0: one per core, at most 4).
    pub(crate) fn new(threads: usize) -> Result<Pool<T>, ImagingError> {
        let n = match threads {
            0 => std::thread::available_parallelism().map_or(1, |n| n.get()).min(4),
            n => n.min(256),
        };
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                queue: BTreeMap::new(),
                queued: HashMap::new(),
                dropped: HashSet::new(),
                done: Vec::new(),
                gen: 0,
                seq: 0,
                slots: Vec::new(),
                wanted: n,
                stop: false,
                stuck_after: Duration::from_secs(10),
            }),
            work: Condvar::new(),
            done: Condvar::new(),
            live: Arc::new(AtomicUsize::new(0)),
        });
        let pool = Pool { shared };
        {
            let mut st = pool.shared.lock();
            for _ in 0..n {
                spawn(&pool.shared, &mut st);
            }
            if st.active() == 0 {
                return Err(ImagingError::new(ErrorKind::Io, "no worker thread could be started"));
            }
        }
        Ok(pool)
    }

    /// Queues a job for `key` (a job already queued for it is replaced, its priority too). A key whose job is
    /// running in this generation is not run again unless `again`.
    pub(crate) fn request(&self, key: u64, priority: Priority, again: bool, work: Work<T>) {
        let mut st = self.shared.lock();
        self.check(&mut st);
        let gen = st.gen;
        let running = st.slots.iter().filter_map(|s| s.busy.filter(|_| !s.abandoned)).any(|b| {
            b.key == key && b.gen == gen && !st.dropped.contains(&b.seq) // a live job of this generation
        });
        if running && !again {
            st.unqueue(key);
            return;
        }
        st.unqueue(key);
        st.seq += 1;
        let seq = st.seq;
        st.queue.insert((priority, seq), Queued { key, work });
        st.queued.insert(key, (priority, seq));
        self.shared.work.notify_one();
    }

    /// Moves queued jobs to another priority (behind the ones already there, in the order given).
    pub(crate) fn reprioritize(&self, keys: &[u64], priority: Priority) {
        let mut st = self.shared.lock();
        for &k in keys {
            let Some(at) = st.queued.get(&k).copied() else { continue };
            if at.0 == priority {
                continue;
            }
            let Some(q) = st.queue.remove(&at) else { continue };
            st.seq += 1;
            let seq = st.seq;
            st.queue.insert((priority, seq), q);
            st.queued.insert(k, (priority, seq));
        }
    }

    /// Drops `key`'s queued job, and the result of its running one.
    pub(crate) fn cancel(&self, key: u64) {
        let mut st = self.shared.lock();
        st.unqueue(key);
        let seqs: Vec<u64> = st.slots.iter().filter_map(|s| s.busy).filter(|b| b.key == key).map(|b| b.seq).collect();
        st.dropped.extend(seqs);
        st.done.retain(|d| d.0 != key);
    }

    /// Starts a new generation: every queued job is dropped, and so are the results of running ones and those
    /// not yet polled.
    pub(crate) fn cancel_all(&self) {
        let mut st = self.shared.lock();
        st.gen += 1;
        st.queue.clear();
        st.queued.clear();
        st.done.clear();
    }

    /// The results finished since the last poll, in the order they finished.
    pub(crate) fn poll(&self) -> Vec<Finished<T>> {
        let mut st = self.shared.lock();
        self.check(&mut st);
        std::mem::take(&mut st.done)
    }

    /// The results whose keys pass `mine`, the others left for a later poll.
    pub(crate) fn poll_where(&self, mine: &impl Fn(u64) -> bool) -> Vec<Finished<T>> {
        let mut st = self.shared.lock();
        self.check(&mut st);
        let (out, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut st.done).into_iter().partition(|r| mine(r.0));
        st.done = rest;
        out
    }

    /// Waits until a result is ready to poll (true), or `timeout` passes (false).
    pub(crate) fn wait(&self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        let mut st = self.shared.lock();
        loop {
            self.check(&mut st);
            if !st.done.is_empty() {
                return true;
            }
            let now = Instant::now();
            if now >= end {
                return false;
            }
            let slice = (end - now).min(Duration::from_millis(50));
            st = self.shared.done.wait_timeout(st, slice).unwrap_or_else(|p| p.into_inner()).0;
        }
    }

    /// Jobs queued or running whose results are still wanted.
    pub(crate) fn pending(&self) -> usize {
        let st = self.shared.lock();
        let gen = st.gen;
        let running = st
            .slots
            .iter()
            .filter(|s| !s.abandoned)
            .filter_map(|s| s.busy)
            .filter(|b| b.gen == gen && !st.dropped.contains(&b.seq))
            .count();
        st.queue.len() + running
    }

    /// How long a job may run before its worker is set aside as hanging (10 s by default).
    pub(crate) fn set_stuck_after(&self, d: Duration) {
        self.shared.lock().stuck_after = d;
    }

    /// Worker threads still running (set-aside ones too).
    pub(crate) fn live_threads(&self) -> usize {
        self.shared.live.load(Ordering::SeqCst)
    }

    /// The count of live threads, to watch after the pool is dropped.
    #[cfg(test)]
    pub(crate) fn live_handle(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.shared.live)
    }

    /// Workers set aside as hanging, still blocked.
    pub(crate) fn hanging(&self) -> usize {
        self.shared.lock().abandoned()
    }

    /// Sets aside workers whose job has run too long, answering their jobs "not responding", and starts others in
    /// their place (at most [`MAX_ABANDONED`] set aside at once).
    fn check(&self, st: &mut State<T>) {
        let limit = st.stuck_after;
        let now = Instant::now();
        for i in 0..st.slots.len() {
            if st.abandoned() >= MAX_ABANDONED {
                break;
            }
            let s = &st.slots[i];
            let Some(b) = s.busy.filter(|_| !s.abandoned && !s.gone) else { continue };
            if now.duration_since(b.started) < limit {
                continue;
            }
            st.slots[i].abandoned = true;
            if b.gen == st.gen && !st.dropped.remove(&b.seq) {
                let msg = format!("not responding (still reading after {} s)", limit.as_secs_f64());
                st.done.push((b.key, Err(ImagingError::new(ErrorKind::Io, msg))));
                self.shared.done.notify_all();
            }
            st.dropped.insert(b.seq);
            if st.active() < st.wanted {
                spawn(&self.shared, st);
            }
        }
    }
}

impl<T: Send + 'static> Drop for Pool<T> {
    fn drop(&mut self) {
        let mut st = self.shared.lock();
        st.stop = true;
        st.queue.clear();
        st.queued.clear();
        self.shared.work.notify_all();
    }
}

/// Starts one worker in a new slot (the slot stays gone if the thread cannot start).
fn spawn<T: Send + 'static>(shared: &Arc<Shared<T>>, st: &mut State<T>) {
    let id = st.slots.len();
    st.slots.push(Slot::default());
    let sh = Arc::clone(shared);
    shared.live.fetch_add(1, Ordering::SeqCst);
    let started = std::thread::Builder::new().name("bk-browse".into()).spawn(move || worker(sh, id));
    if started.is_err() {
        shared.live.fetch_sub(1, Ordering::SeqCst);
        st.slots[id].gone = true;
    }
}

fn worker<T: Send + 'static>(sh: Arc<Shared<T>>, id: usize) {
    let mut st = sh.lock();
    loop {
        if st.stop || st.slots[id].gone {
            st.slots[id].gone = true;
            break;
        }
        let Some(((_, seq), q)) = st.queue.pop_first() else {
            st = sh.work.wait(st).unwrap_or_else(|p| p.into_inner());
            continue;
        };
        st.queued.remove(&q.key);
        let busy = Busy { key: q.key, seq, gen: st.gen, started: Instant::now() };
        st.slots[id].busy = Some(busy);
        drop(st);
        let work = q.work;
        let r = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| {
            Err(ImagingError::new(ErrorKind::Format, "the file could not be read (an internal error was caught)"))
        });
        st = sh.lock();
        st.slots[id].busy = None;
        let dropped = st.dropped.remove(&seq);
        if st.slots[id].abandoned {
            // answered already; back to work only if the pool is short of workers
            st.slots[id].abandoned = false;
            if st.active() > st.wanted {
                st.slots[id].gone = true;
                break;
            }
            continue;
        }
        if busy.gen == st.gen && !dropped {
            st.done.push((q.key, r));
            sh.done.notify_all();
        }
    }
    drop(st);
    sh.live.fetch_sub(1, Ordering::SeqCst);
}
