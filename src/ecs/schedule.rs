//! Systems: an ordered, named list run once per fixed step.

use super::layout::valid_name;
use super::{Commands, Component, EcsError, EventCursor, EventKind, World};
use std::collections::BTreeMap;
use std::fmt;

/// What a system gets besides the world on each run.
pub struct SystemCtx {
    /// The step length in seconds.
    pub dt: f32,
    /// The tick of this system's previous run (0 on its first): ask queries for changes after it.
    pub last_run: u64,
    /// The tick of this run (the world's current tick).
    pub this_run: u64,
    /// Structural changes to make after the system returns.
    pub commands: Commands,
    cursors: BTreeMap<EventKind, EventCursor>,
}

impl SystemCtx {
    /// The events of type `E` sent since this system last read them (each one once, if the system runs at least
    /// every other step).
    pub fn read<'w, E: Component>(&mut self, world: &'w World) -> Vec<&'w E> {
        match world.event_kind::<E>() {
            Some(kind) => world.read_events(self.cursors.entry(kind).or_default()),
            None => Vec::new(),
        }
    }

    /// This system's cursor for `kind` (for the C interface).
    pub(crate) fn cursor(&self, kind: EventKind) -> EventCursor {
        self.cursors.get(&kind).copied().unwrap_or_default()
    }

    pub(crate) fn set_cursor(&mut self, kind: EventKind, cursor: EventCursor) {
        self.cursors.insert(kind, cursor);
    }

    /// Like [`SystemCtx::read`] for any kind, giving sequence numbers for [`World::event_field`].
    pub fn read_seqs(&mut self, world: &World, kind: EventKind) -> Result<Vec<u64>, EcsError> {
        let mut cursor = self.cursors.get(&kind).copied().unwrap_or_default();
        let seqs = world.read_event_seqs(kind, &mut cursor)?;
        self.cursors.insert(kind, cursor);
        Ok(seqs)
    }
}

/// A system: anything run with the world and a [`SystemCtx`]. Closures taking `(&mut World, &mut SystemCtx)` are
/// systems.
pub trait System: Send {
    /// Do one step's work.
    fn run(&mut self, world: &mut World, ctx: &mut SystemCtx);
}

impl<F: FnMut(&mut World, &mut SystemCtx) + Send> System for F {
    fn run(&mut self, world: &mut World, ctx: &mut SystemCtx) {
        self(world, ctx)
    }
}

struct Entry {
    name: String,
    system: Box<dyn System>,
    last_run: u64,
    cursors: BTreeMap<EventKind, EventCursor>,
}

/// Named systems run in order, once per fixed step, on one thread.
///
/// [`Schedule::run`] starts a new step for events ([`World::update_events`]), then for each system advances the
/// world's tick, runs it and applies the commands it recorded. Changes are stamped with the running system's tick,
/// so a system asking for changes after its `last_run` sees what everything else did since it last ran.
///
/// ```
/// use brightkiln::bk_component;
/// use brightkiln::ecs::{Schedule, Spawned, SystemCtx, World};
///
/// bk_component! {
///     #[derive(Clone, Copy, Debug, Default, PartialEq)]
///     pub struct Fuel { pub left: f32 }
/// }
///
/// let mut schedule = Schedule::new();
/// schedule
///     .add("burn", |w: &mut World, ctx: &mut SystemCtx| {
///         for (e, mut f) in w.query_mut::<&mut Fuel>() {
///             f.left -= ctx.dt;
///             if f.left <= 0.0 {
///                 ctx.commands.destroy(e);
///             }
///         }
///     })
///     .unwrap();
/// schedule
///     .add_before("burn", "refuel", |w: &mut World, ctx: &mut SystemCtx| {
///         let new: Vec<_> = ctx.read::<Spawned>(w).iter().map(|s| s.entity).collect();
///         for e in new {
///             w.insert(e, Fuel { left: 0.5 });
///         }
///     })
///     .unwrap();
/// assert_eq!(schedule.names(), ["refuel", "burn"]);
///
/// let mut world = World::new();
/// let rocket = world.spawn();
/// for _ in 0..2 {
///     schedule.run(&mut world, 0.25).unwrap();
/// }
/// assert!(!world.alive(rocket));
/// ```
#[derive(Default)]
pub struct Schedule {
    systems: Vec<Entry>,
}

impl fmt::Debug for Schedule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Schedule").field("systems", &self.names()).finish()
    }
}

impl Schedule {
    /// An empty schedule.
    pub fn new() -> Schedule {
        Schedule::default()
    }

    fn position(&self, name: &str) -> Option<usize> {
        self.systems.iter().position(|s| s.name == name)
    }

    fn put(&mut self, at: usize, name: &str, system: Box<dyn System>) -> Result<&mut Schedule, EcsError> {
        if !valid_name(name) {
            return Err(EcsError::BadName(name.to_string()));
        }
        if self.position(name).is_some() {
            return Err(EcsError::SystemNameTaken(name.to_string()));
        }
        let entry = Entry { name: name.to_string(), system, last_run: 0, cursors: BTreeMap::new() };
        self.systems.insert(at, entry);
        Ok(self)
    }

    fn anchor(&self, name: &str) -> Result<usize, EcsError> {
        self.position(name).ok_or_else(|| EcsError::UnknownSystem(name.to_string()))
    }

    /// Add a system at the end. Names follow the component name rules and are unique in a schedule.
    pub fn add(&mut self, name: &str, system: impl System + 'static) -> Result<&mut Schedule, EcsError> {
        self.put(self.systems.len(), name, Box::new(system))
    }

    /// Add a system just before the one named `anchor`.
    pub fn add_before(
        &mut self,
        anchor: &str,
        name: &str,
        system: impl System + 'static,
    ) -> Result<&mut Schedule, EcsError> {
        let at = self.anchor(anchor)?;
        self.put(at, name, Box::new(system))
    }

    /// Add a system just after the one named `anchor`.
    pub fn add_after(
        &mut self,
        anchor: &str,
        name: &str,
        system: impl System + 'static,
    ) -> Result<&mut Schedule, EcsError> {
        let at = self.anchor(anchor)? + 1;
        self.put(at, name, Box::new(system))
    }

    /// Remove a system; false when there is none of that name.
    pub fn remove(&mut self, name: &str) -> bool {
        match self.position(name) {
            Some(i) => {
                self.systems.remove(i);
                true
            }
            None => false,
        }
    }

    /// True when a system has this name.
    pub fn contains(&self, name: &str) -> bool {
        self.position(name).is_some()
    }

    /// The systems' names in run order.
    pub fn names(&self) -> Vec<String> {
        self.systems.iter().map(|s| s.name.clone()).collect()
    }

    /// How many systems there are.
    pub fn len(&self) -> usize {
        self.systems.len()
    }

    /// True when there is no system.
    pub fn is_empty(&self) -> bool {
        self.systems.is_empty()
    }

    /// The tick of a system's last run (0 before its first).
    pub fn last_run(&self, name: &str) -> Option<u64> {
        self.systems.get(self.position(name)?).map(|s| s.last_run)
    }

    /// Run one step of `dt` seconds (see [`Schedule`]). Every system runs; the first error applying commands
    /// (only possible when a system swapped in another world's commands) is returned at the end.
    pub fn run(&mut self, world: &mut World, dt: f32) -> Result<(), EcsError> {
        world.update_events();
        let mut first = Ok(());
        for entry in &mut self.systems {
            let this_run = world.advance_tick();
            let mut ctx = SystemCtx {
                dt,
                last_run: entry.last_run,
                this_run,
                commands: world.commands(),
                cursors: std::mem::take(&mut entry.cursors),
            };
            entry.system.run(world, &mut ctx);
            if let Err(e) = world.apply(&mut ctx.commands) {
                if first.is_ok() {
                    first = Err(e);
                }
            }
            entry.cursors = ctx.cursors;
            entry.last_run = this_run;
        }
        first
    }
}
