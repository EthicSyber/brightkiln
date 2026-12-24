//! Editor demo: a small level editor over an `ecs::World`, built from the tool panels of `brightkiln::ui`.
//!
//!     cargo run --release --example editor_demo                          # software window, callback loop
//!     cargo run --release --example editor_demo -- --poll                # game-style polling loop instead
//!     cargo run --release --features gpu --example editor_demo -- --gpu  # GPU window (either loop)
//!     cargo run --release --example editor_demo -- --view                # with the second view window open at the start
//!
//! The level is a world: three group entities (Lights, Props, Enemies), each the parent of its objects. A dock holds five
//! panels: an outliner (the world's hierarchy), the game (a viewport showing the level), an objects table (sortable by a
//! click on a header), notes (a text area with undo and the clipboard) and the properties of the selected entity (an
//! entity inspector, inside an immediate-style panel). Pick an entity in the tree, the table or the game (a click on it);
//! the selection follows everywhere. The arrows, WASD or the left stick move the selected entity while the game has the
//! focus (or nothing does): moving a group moves its objects. N or the bottom face button picks the next object, Delete
//! removes the selection (a group with everything in it). F5 saves the world as text and F9 loads it back (`--save PATH`
//! picks the file; default: editor_demo_world.txt in the temp directory). Drag tab headers to rearrange the panels (onto
//! a stack, beside one, or out into a floating window); F2 (or the top face button) switches between the two built-in
//! layouts, F3 (or the left face button) floats the notes. F6 opens a second window, "view 2": the level alone, zoomed in
//! on the selection (the mouse wheel zooms, a click there picks); F6 again or its close button closes it. Tab moves the
//! focus through the panels; Esc goes back to the game, and quits from there. `--frames N` quits after N frames;
//! `--log-stalls` prints any long pause; `--out FOLDER` opens no window: it plays editor_demo.txt, a script of keys,
//! clicks and window sizes, and writes pictures, a log and the world it saved.
//!
//! How it is built (see the tutorial's UI chapter and its chapter on entities and systems):
//!
//! - The window's surface follows its size (`BK_SURFACE_FOLLOW`) in screen pixels: `fit_window` gives the UI the
//!   surface's size as its viewport and the window's scale factor as its scale, once after opening and on every
//!   `BK_EV_RESIZED`, so the dock reflows when the window is resized and is sharp on a high-DPI screen. The cursor is the
//!   UI's (`Ui::cursor`: resize arrows over split bars, a text bar in the notes, ...) or a hand over an object in the
//!   game, applied to the window every frame.
//! - The second view is a second window of the same kind (a GPU one shares the main window's GPU context). It shows the
//!   same `Game`: `draw_view` paints the level into it at its own size, `handle_view` takes its events (its keys go to
//!   the same actions, so the arrows move the selection from either window). With the callback loop it joins the main
//!   window's `run` through `set_on_frame`; with polling, the loop polls and flips it too. The game asks for it
//!   (`view_wanted`) and the `App` around it opens or closes it.
//! - The root holds a column: the dock (`add_dock`, filling the window) over a status line. The panels are named dock
//!   panels (`add_dock_panel`); their arrangement comes from layout text (`set_dock_layout_text`), which is also what F2
//!   switches between, so a saved layout is just a string.
//! - Objects are entities with a `Name`, a `Transform2D` (relative to their group) and a `Look` component of the demo's own
//!   (shape, size, colour, visible); enemies also have a `Bob`. Where an object shows is its `GlobalTransform2D`, which
//!   `propagate_transforms` works out every tick.
//! - The world is shared as an `Arc<Mutex<World>>`: the UI's sources read it while they lay out, so the game holds the lock
//!   only while it works on the world, never while it calls the UI.
//! - The outliner is an `ecs::Outliner`: rows keyed by entity, so the selection survives edits. The table is a small
//!   [`RowSource`] over a query (every entity with a `Look`), also keyed by entity; a `Sorted` event re-sorts its rows.
//!   `view_invalidate` refreshes them after an edit.
//! - The properties panel is immediate style: `properties` describes it as code every frame (`imm_begin_tabs` and
//!   `imm_begin_tab` pages, an `imm_begin_split` and an `imm_begin_scroll` log); the dock stays retained around it. The
//!   "Entity" page holds a property inspector (`add_inspector`, a retained widget added inside the immediate column, so
//!   it stays) over an `ecs::EntityInspector`: it shows every component of the selected entity, edits change the world
//!   (and so the scene), and `inspector_refresh` reads it again when it changes elsewhere.
//! - When the selection changes, the inspector jumps out of sight (opacity 0 and an offset, zero-duration animations that
//!   land on the next `Ui::step`) and its `AnimDone` event starts the slide and fade back in.
//! - The game is drawn into a render target the size of the viewport, as in ui_demo.rs.
//! - Input goes to the UI first (`handle_event`); what it does not consume goes to the actions. Everything runs on a fixed
//!   1/60 s step (`Ui::step` included).

#[path = "../common/demo_common.rs"]
mod demo_common;

use brightkiln::actions::Actions;
use brightkiln::collide::Vec2;
use brightkiln::ecs::{propagate_transforms, FieldKind, FieldType, GlobalTransform2D, Name, Query, Transform2D, Value};
use brightkiln::ecs::{Entity, EntityInspector, Outliner, World};
use brightkiln::gamepad::Gamepads;
use brightkiln::ui::{
    Anim, AnimId, DockTarget, Ease, Edges, ImageId, Orientation, RowSource, Size, Ui, UiEvent, UiEventKind, ViewRow,
    WidgetId,
};
use brightkiln::{bk_component, Color, CursorShape, Display, InputEvent, Surface, WindowOptions, BK_SURFACE_FOLLOW};
#[cfg(feature = "gpu")]
use brightkiln::{gpu::GpuDisplay, BK_VSYNC_FIFO, BK_VSYNC_IMMEDIATE};
use brightkiln::{BK_EV_KEYDOWN, BK_EV_KEYUP, BK_EV_MOUSEDOWN, BK_EV_MOUSELEAVE, BK_EV_MOUSEMOTION, BK_EV_MOUSEUP};
use brightkiln::{BK_EV_MOUSEWHEEL, BK_EV_QUIT, BK_EV_RESIZED};
use demo_common::{
    beside, draw_ui, event, finish, length, on_win, play, rect, rgb, rgba, run, show_scene, Demo, Golden, Lines,
    Offscreen, Options, Result, Stats, Target, Win,
};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const W: u32 = 1100;
const H: u32 = 700;
const STEP: f64 = 1.0 / 60.0;
const WORLD_W: f64 = 480.0;
const WORLD_H: f64 = 320.0;
/// The second view window's first size.
const VIEW: (u32, u32) = (640, 420);
const ZOOM_MIN: f64 = 1.0;
const ZOOM_MAX: f64 = 6.0;
const BG: Color = rgb(14, 16, 24);
const GRID: Color = rgb(44, 52, 72);
const COLUMNS: [&str; 4] = ["Name", "Group", "X", "Y"];

const DEFAULTS: &str = "\
axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x
axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y
button next = key n, pad south
button layout = key f2, pad north
button float = key f3, pad west
button delete = key delete
button save = key f5
button load = key f9
button quit = key escape
button view = key f6
";

const LAYOUTS: [&str; 2] = [
    "brightkiln dock 1
split horizontal
  1 tabs *outliner
  3 split vertical
    2 tabs *game
    1 tabs *objects notes
  2 tabs *props
",
    "brightkiln dock 1
split horizontal
  1 tabs *outliner objects notes
  4 tabs *game
float 700 60 320 380
  tabs *props
",
];

const GROUPS: [(&str, Color); 3] =
    [("Lights", rgb(250, 220, 120)), ("Props", rgb(170, 130, 90)), ("Enemies", rgb(220, 90, 110))];

/// The level's objects: name, group (its number), place and size.
const ROWS: [(&str, usize, f32, f32, f32); 8] = [
    ("sun", 0, 60.0, 50.0, 16.0),
    ("lamp", 0, 380.0, 70.0, 10.0),
    ("crate", 1, 140.0, 230.0, 14.0),
    ("barrel", 1, 200.0, 250.0, 11.0),
    ("rock", 1, 330.0, 240.0, 18.0),
    ("bat", 2, 260.0, 110.0, 9.0),
    ("slime", 2, 100.0, 150.0, 12.0),
    ("ghost", 2, 410.0, 180.0, 13.0),
];

type P = (f64, f64);

/// A `Look`'s shape, a choice in the inspector.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum LookShape {
    #[default]
    Round,
    Box,
}

impl FieldType for LookShape {
    fn kind() -> FieldKind {
        FieldKind::Enum(vec!["round".into(), "box".into()])
    }

    fn to_value(&self) -> Value {
        Value::Enum(*self as u32)
    }

    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::Enum(0) => Some(LookShape::Round),
            Value::Enum(1) => Some(LookShape::Box),
            _ => None,
        }
    }
}

bk_component! {
    /// How an object shows.
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Look {
        shape: LookShape,
        size: f32,
        color: Color,
        visible: bool,
    }
}

impl Default for Look {
    fn default() -> Look {
        Look { shape: LookShape::Round, size: 0.0, color: rgba(0, 0, 0, 0), visible: false }
    }
}

bk_component! {
    /// An object that floats up and down.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Bob {
        speed: f32,
        height: f32,
    }
}

type SharedWorld = Arc<Mutex<World>>;
/// The table's order: the column (none: as they are in the world) and whether it goes up.
type Sort = (Option<usize>, bool);

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- reading the world

/// Every object: the entities with a `Look`.
fn objects(world: &World) -> Vec<Entity> {
    let looks = world.component_id::<Look>().map(|id| Query::new().with(id));
    looks.map_or(Vec::new(), |q| world.query_entities(&q))
}

fn name(world: &World, e: Option<Entity>) -> String {
    e.and_then(|e| world.get::<Name>(e)).map_or(String::new(), |n| n.name.clone())
}

fn place(world: &World, e: Entity) -> P {
    world.get::<GlobalTransform2D>(e).map_or((0.0, 0.0), |t| (f64::from(t.pos.x), f64::from(t.pos.y)))
}

fn sorted_objects(world: &World, (column, up): Sort) -> Vec<Entity> {
    let mut all = objects(world);
    match column {
        None => return all,
        Some(0) => all.sort_by_key(|&e| (name(world, Some(e)), e)),
        Some(1) => all.sort_by_key(|&e| (name(world, world.parent(e)), e)),
        Some(axis) => {
            let key = |e: Entity| if axis == 2 { place(world, e).0 } else { place(world, e).1 };
            all.sort_by(|&a, &b| key(a).total_cmp(&key(b)).then(a.cmp(&b)));
        }
    }
    if !up {
        all.reverse();
    }
    all
}

/// The table: every object in the game's sort order, one cell per column.
struct Table {
    world: SharedWorld,
    sort: Arc<Mutex<Sort>>,
}

impl RowSource for Table {
    fn count(&mut self, parent: Option<u64>) -> usize {
        if parent.is_some() {
            0
        } else {
            objects(&lock(&self.world)).len()
        }
    }

    fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
        let world = lock(&self.world);
        let e = sorted_objects(&world, *lock(&self.sort))[index];
        let (x, y) = place(&world, e);
        row.key = e.to_bits();
        row.cell(&name(&world, Some(e))).cell(&name(&world, world.parent(e)));
        row.cell(&format!("{x:.0}")).cell(&format!("{y:.0}"));
    }
}

/// A target's scale and offset.
#[derive(Clone, Copy)]
struct Fit {
    k: f64,
    x: f64,
    y: f64,
}

/// The world's scale and offset inside a render target of this size (letterboxed).
fn fit((w, h): (u32, u32)) -> Fit {
    let (w, h) = (f64::from(w), f64::from(h));
    let k = (w / WORLD_W).min(h / WORLD_H);
    Fit { k, x: (w - WORLD_W * k) / 2.0, y: (h - WORLD_H * k) / 2.0 }
}

struct Parts {
    dock: WidgetId,
    status: WidgetId,
    tree: WidgetId,
    scene: ImageId,
    view: WidgetId,
    table: WidgetId,
    notes_panel: WidgetId,
    notes: WidgetId,
    props: WidgetId,
}

fn build(u: &mut Ui, world: &SharedWorld, sort: &Arc<Mutex<Sort>>) -> Result<Parts> {
    let fill = Size::Fill(1.0);
    let main = u.add_column(u.root())?;
    u.set_size(main, fill, fill)?;
    let dock = u.add_dock(main)?;
    u.set_size(dock, fill, fill)?;
    let status = u.add_label(main, "")?;
    u.set_margin(status, Edges::xy(8.0, 4.0))?;

    let outliner = u.add_dock_panel(dock, "outliner", "Outliner")?;
    let game = u.add_dock_panel(dock, "game", "Game")?;
    let objects = u.add_dock_panel(dock, "objects", "Objects")?;
    let notes_panel = u.add_dock_panel(dock, "notes", "Notes")?;
    let props = u.add_dock_panel(dock, "props", "Properties")?;
    u.set_dock_layout_text(dock, LAYOUTS[0])?;

    let tree = u.add_tree(outliner)?;
    u.set_size(tree, fill, fill)?;
    u.set_view_source(tree, Box::new(Outliner::new(world.clone())))?;

    let scene = u.register_image(&Surface::new(1, 1))?;
    let view = u.add_viewport(game, scene)?;
    u.set_size(view, fill, fill)?;

    let table = u.add_table(objects)?;
    u.set_size(table, fill, fill)?;
    for (i, title) in COLUMNS.iter().enumerate() {
        u.add_table_column(table, title, if i == 0 { Size::Fit } else { Size::Fixed(70.0) })?;
    }
    u.set_view_source(table, Box::new(Table { world: world.clone(), sort: sort.clone() }))?;

    let notes = u.add_text_area(notes_panel, "Level 1 notes\n- the ghost guards the lamp\n- move the crate?\n")?;
    u.set_size(notes, fill, fill)?;
    u.set_wrap(notes, true)?;
    Ok(Parts { dock, status, tree, scene, view, table, notes_panel, notes, props })
}

/// Everything but the window: the editor's UI, the actions and the world.
struct Game {
    ctl: Actions,
    ui: Ui,
    parts: Parts,
    world: SharedWorld,
    sort: Arc<Mutex<Sort>>,
    save_path: PathBuf,
    lines: Lines,
    running: bool,
    clicks: Vec<(f32, f32)>,
    acc: f64,
    ticks: u64,
    selected: Option<Entity>,
    /// The inspector (made by `properties`) and the jump before its slide-in.
    inspector: Option<WidgetId>,
    hiding: Option<AnimId>,
    layout: usize,
    paused: bool,
    grid_on: bool,
    bob_speed: f64,
    /// The World page's line of counts, once made.
    counts: Option<String>,
    scene_size: (u32, u32),
    /// The render target, made for the kind of window at its first frame and again for a new size.
    scene: Option<Offscreen>,
    base_scale: f64,
    /// The pointer, when no widget took it.
    mouse: Option<(i32, i32)>,
    view_wanted: bool,
    view_zoom: f64,
    view_size: (u32, u32),
    view_mouse: Option<(i32, i32)>,
    /// A script's pictures of the second view.
    shots: Vec<(String, Surface)>,
}

impl Game {
    fn new(save_path: PathBuf) -> Result<Game> {
        let mut ctl = Actions::new();
        ctl.load(DEFAULTS)?;
        let mut world = World::new();
        world.register::<Look>()?;
        world.register::<Bob>()?;
        let (world, sort) = (Arc::new(Mutex::new(world)), Arc::new(Mutex::new((None, true))));
        let mut ui = Ui::new(W, H);
        let parts = build(&mut ui, &world, &sort)?;
        let mut game = Game {
            ctl,
            ui,
            parts,
            world,
            sort,
            save_path,
            lines: Lines::default(),
            running: true,
            clicks: Vec::new(),
            acc: 0.0,
            ticks: 0,
            selected: None,
            inspector: None,
            hiding: None,
            layout: 0,
            paused: false,
            grid_on: true,
            bob_speed: 1.0,
            counts: None,
            scene_size: (0, 0),
            scene: None,
            base_scale: 1.0,
            mouse: None,
            view_wanted: false,
            view_zoom: 2.0,
            view_size: VIEW,
            view_mouse: None,
            shots: Vec::new(),
        };
        game.properties()?;
        game.new_level()?;
        game.fit_target()?;
        Ok(game)
    }

    fn say(&mut self, line: impl Into<String>) {
        self.lines.say(line, 40);
    }

    // ---- the world

    /// Fills the emptied world with the level: a group entity per group, its objects as children.
    fn new_level(&mut self) -> Result<()> {
        {
            let mut w = lock(&self.world);
            w.clear();
            let groups = GROUPS.map(|(name, _)| {
                let e = w.spawn();
                w.insert(e, Name::new(name));
                w.insert(e, Transform2D::default());
                e
            });
            for (name, g, x, y, size) in ROWS {
                let e = w.spawn();
                w.insert(e, Name::new(name));
                w.insert(e, Transform2D::at(Vec2::new(x, y)));
                let shape = if g == 1 { LookShape::Box } else { LookShape::Round };
                w.insert(e, Look { shape, size, color: GROUPS[g].1, visible: true });
                if g == 2 {
                    w.insert(e, Bob { speed: 2.0, height: 6.0 });
                }
                w.set_parent(e, Some(groups[g]), usize::MAX)?;
            }
        }
        self.world_changed()
    }

    /// A new world (new level, or loaded): transforms, views and the selection start again.
    fn world_changed(&mut self) -> Result<()> {
        let roots = {
            let mut w = lock(&self.world);
            propagate_transforms(&mut w);
            w.roots()
        };
        for group in roots {
            self.ui.set_expanded(self.parts.tree, group.to_bits(), true)?;
        }
        (self.selected, self.counts) = (None, None);
        self.edited()?;
        let first = objects(&lock(&self.world)).first().copied();
        first.map_or(Ok(()), |e| self.select(e))
    }

    /// The selected entity, while it is alive.
    fn current(&self) -> Option<Entity> {
        self.selected.filter(|&e| lock(&self.world).alive(e))
    }

    fn name_of(&self, e: Option<Entity>) -> String {
        name(&lock(&self.world), e)
    }

    /// Gives the inspector an entity to show (or none).
    fn inspect(&mut self, e: Entity) -> Result<()> {
        if let Some(inspector) = self.inspector {
            let source = EntityInspector::new(self.world.clone(), e);
            self.ui.set_inspector_source(inspector, Some(Box::new(source)))?;
        }
        Ok(())
    }

    /// Selects an entity everywhere: the tree, the table and the properties follow.
    fn select(&mut self, e: Entity) -> Result<()> {
        self.selected = Some(e);
        let (key, tree, table) = (e.to_bits(), self.parts.tree, self.parts.table);
        let is_object = lock(&self.world).has::<Look>(e);
        self.ui.set_selection(tree, &[key])?;
        self.ui.set_view_cursor(tree, key)?;
        self.ui.scroll_to_row(tree, key)?;
        self.ui.set_selection(table, if is_object { std::slice::from_ref(&key) } else { &[] })?;
        if is_object {
            self.ui.set_view_cursor(table, key)?;
            self.ui.scroll_to_row(table, key)?;
        }
        self.inspect(e)?;
        if let Some(inspector) = self.inspector {
            // Jump out of sight (zero durations land on the next step); its AnimDone event starts the slide back in.
            self.hiding = Some(self.ui.animate(inspector, Anim::opacity(0.0, 0.0))?);
            self.ui.animate(inspector, Anim::offset(-24.0, 0.0, 0.0))?;
        }
        let line = format!("selected {}", self.name_of(Some(e)));
        self.say(line);
        Ok(())
    }

    /// The world changed: the views and the inspector read it again.
    fn edited(&mut self) -> Result<()> {
        propagate_transforms(&mut lock(&self.world));
        self.ui.view_invalidate(self.parts.tree)?;
        self.ui.view_invalidate(self.parts.table)?;
        if let Some(inspector) = self.inspector {
            self.ui.inspector_refresh(inspector)?;
        }
        Ok(())
    }

    /// Where an object shows: its global position, bobbing up and down with a `Bob`.
    fn position(&self, world: &World, e: Entity) -> P {
        let (x, y) = place(world, e);
        let bob = world.get::<Bob>(e).map_or(0.0, |b| {
            let own = f64::from(e.to_bits() as u32); // (each at its own moment)
            let angle = self.ticks as f64 * STEP * f64::from(b.speed) * self.bob_speed + own;
            angle.sin() * f64::from(b.height)
        });
        (x, y + bob)
    }

    fn delete(&mut self) -> Result<()> {
        let Some(e) = self.current() else { return Ok(()) };
        let (deleted, next) = {
            let mut w = lock(&self.world);
            // The next object after it and everything under it, in entity order.
            let last = w.descendants(e).iter().map(|d| d.index()).fold(e.index(), u32::max);
            let next = objects(&w).into_iter().filter(|o| o.index() > last).min_by_key(|o| o.index());
            let deleted = name(&w, Some(e));
            w.destroy(e); // recursive: a group takes its objects with it
            (deleted, next.or_else(|| objects(&w).first().copied()))
        };
        self.selected = None;
        self.inspect(Entity::default())?;
        self.edited()?;
        self.say(format!("deleted {deleted}"));
        next.map_or(Ok(()), |e| self.select(e))
    }

    fn save(&mut self) -> Result<()> {
        let count = {
            let w = lock(&self.world);
            w.save(&self.save_path)?;
            w.len()
        };
        self.say(format!("saved {count} entities"));
        Ok(())
    }

    fn load(&mut self) -> Result<()> {
        if !self.save_path.exists() {
            self.say("nothing saved yet");
            return Ok(());
        }
        let count = {
            let mut w = lock(&self.world);
            w.clear();
            w.load(&self.save_path)?;
            w.len()
        };
        self.world_changed()?;
        self.say(format!("loaded {count} entities"));
        Ok(())
    }

    // ---- frames

    /// Whether a panel widget (not the game's viewport) has the focus.
    fn in_panel(&self) -> bool {
        self.ui.focused().is_some_and(|f| f != self.parts.view)
    }

    /// A window event: to the UI first, then (if the UI did not consume it) to the actions.
    fn event(&mut self, e: &InputEvent) -> Result<()> {
        if e.kind == BK_EV_QUIT {
            self.say("close requested (the window's close button)");
            self.running = false;
            return Ok(());
        }
        if e.kind == BK_EV_RESIZED {
            // the new surface size, in screen pixels
            let scale = if e.fx > 0.0 { f64::from(e.fx) } else { self.base_scale };
            self.fit_window((e.a as u32, e.b as u32), scale)?;
        }
        let used = self.ui.handle_event(e);
        // Where the pointer is, unless a widget took it (a panel or floating window over the game, say).
        match e.kind {
            BK_EV_MOUSEMOTION => self.mouse = (!used).then_some((e.a, e.b)),
            BK_EV_MOUSEDOWN => self.mouse = (!used).then_some((e.b, e.c)),
            BK_EV_MOUSELEAVE => self.mouse = None,
            _ => {}
        }
        if !used || matches!(e.kind, BK_EV_KEYUP | BK_EV_MOUSEUP) {
            self.ctl.handle_event(e); // releases always reach the actions
        }
        if e.kind == BK_EV_MOUSEDOWN && e.a == 1 && !used {
            // where in the render target, in its pixels
            self.clicks.extend(self.ui.viewport_point(self.parts.view, e.b, e.c));
        }
        Ok(())
    }

    /// Reads this frame's input, then advances by `dt` seconds of real time in whole 1/60 s ticks.
    fn advance(&mut self, dt: f64) -> Result<()> {
        self.ctl.update();
        let id = |name: &str| self.ctl.id(name).expect("an action of DEFAULTS");
        let pressed = |name: &str| self.ctl.pressed(id(name));
        let (next, delete, save, load) = (pressed("next"), pressed("delete"), pressed("save"), pressed("load"));
        let (layout, float, view, quit) = (pressed("layout"), pressed("float"), pressed("view"), pressed("quit"));
        let live = (f64::from(self.ctl.value(id("move_x"))), f64::from(self.ctl.value(id("move_y"))));
        let panel = self.in_panel();
        if next && !panel {
            self.select_next()?;
        }
        if delete && !panel {
            self.delete()?;
        }
        if save {
            self.save()?;
        }
        if load {
            self.load()?;
        }
        if layout {
            self.switch_layout()?;
        }
        if float {
            self.ui.dock_move(self.parts.notes_panel, DockTarget::Float { rect: (420.0, 300.0, 360.0, 240.0) })?;
            self.say("notes float");
        }
        if view {
            self.view_wanted = !self.view_wanted;
            self.say(if self.view_wanted { "view 2 open" } else { "view 2 closed" });
        }
        if quit && !panel {
            self.say("quit pressed");
            self.running = false;
        }
        while let Some(e) = self.ui.poll() {
            self.on_ui(e)?;
        }
        for (x, y) in std::mem::take(&mut self.clicks) {
            // a click in the game's render target selects the nearest object under it
            if let Some(e) = self.entity_at((f64::from(x), f64::from(y)), fit(self.scene_size)) {
                self.select(e)?;
            }
        }
        let held = if panel { (0.0, 0.0) } else { live };
        self.acc = (self.acc + dt).min(0.25);
        while self.acc >= STEP - 1e-9 {
            self.acc -= STEP;
            self.tick(held)?;
        }
        self.properties()?; // after input and the ticks, before drawing
        let selected = self.current().map_or("nothing".to_string(), |e| self.name_of(Some(e)));
        let lines = self.ui.text_line_count(self.parts.notes).unwrap_or(0);
        let status = format!(
            "{selected} selected   notes: {lines} lines   F2: layout   F3: float the notes   F6: view 2   N: next   \
             Del: delete   F5/F9: save/load   Esc: back / quit"
        );
        Ok(self.ui.set_text(self.parts.status, &status)?)
    }

    fn select_next(&mut self) -> Result<()> {
        let all = objects(&lock(&self.world));
        let at = self.current().and_then(|e| all.iter().position(|&o| o == e));
        let next = all.get(at.map_or(0, |i| (i + 1) % all.len()));
        next.map_or(Ok(()), |&e| self.select(e))
    }

    fn tick(&mut self, held: P) -> Result<()> {
        self.ui.step(STEP as f32)?;
        self.ticks += u64::from(!self.paused);
        let Some(e) = self.current().filter(|_| held != (0.0, 0.0)) else { return Ok(()) };
        {
            let mut w = lock(&self.world);
            let t = w.get::<Transform2D>(e).copied().unwrap_or_default();
            let x = (f64::from(t.pos.x) + held.0 * 2.0).clamp(-WORLD_W, WORLD_W);
            let y = (f64::from(t.pos.y) + held.1 * 2.0).clamp(-WORLD_H, WORLD_H);
            w.insert(e, Transform2D { pos: Vec2::new(x as f32, y as f32), ..t });
            propagate_transforms(&mut w);
        }
        self.ui.view_invalidate(self.parts.table)?;
        self.inspector.map_or(Ok(()), |i| Ok(self.ui.inspector_refresh(i)?))
    }

    fn on_ui(&mut self, e: UiEvent) -> Result<()> {
        let w = e.widget;
        match e.kind {
            UiEventKind::Changed if w == self.parts.tree || w == self.parts.table => {
                let first = self.ui.selection(w).and_then(|keys| keys.first().map(|&k| Entity::from_bits(k)));
                if let Some(e) = first.filter(|&e| Some(e) != self.selected) {
                    self.select(e)?;
                }
            }
            UiEventKind::Sorted { column, ascending } if w == self.parts.table => {
                let column = column as usize;
                *lock(&self.sort) = (Some(column), ascending);
                self.ui.set_sort_indicator(w, Some((column, ascending)))?;
                self.ui.view_invalidate(w)?;
                self.say(format!("sorted by {} ({})", COLUMNS[column], if ascending { "up" } else { "down" }));
            }
            UiEventKind::Edited { .. } if Some(w) == self.inspector => {
                self.edited()?;
                let name = self.name_of(self.current());
                self.say(format!("{name} edited"));
            }
            UiEventKind::AnimDone { anim } if Some(anim) == self.hiding => {
                self.hiding = None;
                self.ui.animate(w, Anim::opacity(1.0, 0.25).ease(Ease::Linear))?;
                self.ui.animate(w, Anim::offset(0.0, 0.0, 0.25))?; // (OutQuad: fast, then settling)
            }
            UiEventKind::Docked => self.say("panels rearranged"),
            UiEventKind::Back if w != self.parts.view => self.ui.focus(self.parts.view)?,
            _ => {}
        }
        Ok(())
    }

    /// The visible object nearest to a point of a target drawn with this fit, if one is under it.
    fn entity_at(&self, at: P, f: Fit) -> Option<Entity> {
        let (wx, wy) = ((at.0 - f.x) / f.k, (at.1 - f.y) / f.k);
        let world = lock(&self.world);
        let mut best: Option<(f64, Entity)> = None;
        for e in objects(&world) {
            let Some(look) = world.get::<Look>(e).filter(|l| l.visible) else { continue };
            let (x, y) = self.position(&world, e);
            let d = length(x - wx, y - wy);
            if d <= f64::from(look.size) + 4.0 && best.is_none_or(|(b, _)| d < b) {
                best = Some((d, e));
            }
        }
        best.map(|(_, e)| e)
    }

    // ---- the window, the cursor and the second view

    /// Fits the UI to a following surface on a window with scale factor `scale`.
    fn fit_window(&mut self, size: (u32, u32), scale: f64) -> Result<()> {
        self.ui.set_viewport(size.0, size.1);
        self.base_scale = scale;
        Ok(self.ui.set_scale(scale as f32)?)
    }

    /// The main window's cursor shape now: the UI's, or a hand over an object in the game's viewport.
    fn cursor(&self) -> CursorShape {
        let shape = self.ui.cursor();
        let at = self.mouse.and_then(|(x, y)| self.ui.viewport_point(self.parts.view, x, y));
        let over = at.and_then(|(x, y)| self.entity_at((f64::from(x), f64::from(y)), fit(self.scene_size)));
        if shape == CursorShape::Arrow && over.is_some() {
            CursorShape::Hand
        } else {
            shape
        }
    }

    /// The second view's scale and offset for a target of this size: zoomed in, centred on the selection (on the level's
    /// middle when nothing is selected).
    fn view_fit(&self, size: (u32, u32)) -> Fit {
        let (w, h) = (f64::from(size.0), f64::from(size.1));
        let k = (w / WORLD_W).min(h / WORLD_H) * self.view_zoom;
        let middle = (WORLD_W / 2.0, WORLD_H / 2.0);
        let (cx, cy) = self.current().map_or(middle, |e| self.position(&lock(&self.world), e));
        Fit { k, x: w / 2.0 - cx * k, y: h / 2.0 - cy * k }
    }

    fn view_entity_at(&self, (x, y): (i32, i32)) -> Option<Entity> {
        self.entity_at((f64::from(x), f64::from(y)), self.view_fit(self.view_size))
    }

    /// An event of the second view's window. Gives false when that window should close (its close button).
    fn handle_view(&mut self, e: &InputEvent) -> Result<bool> {
        match e.kind {
            BK_EV_QUIT => {
                (self.view_wanted, self.view_mouse) = (false, None);
                self.say("view 2 closed (its close button)");
                return Ok(false);
            }
            BK_EV_MOUSEMOTION => self.view_mouse = Some((e.a, e.b)),
            BK_EV_MOUSELEAVE => self.view_mouse = None,
            BK_EV_MOUSEDOWN if e.a == 1 => {
                self.view_mouse = Some((e.b, e.c));
                if let Some(hit) = self.view_entity_at((e.b, e.c)) {
                    self.select(hit)?;
                }
            }
            BK_EV_MOUSEWHEEL if e.fy != 0.0 => {
                let zoom = self.view_zoom * if e.fy > 0.0 { 1.25 } else { 0.8 };
                self.view_zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
            }
            BK_EV_KEYDOWN | BK_EV_KEYUP => {
                self.ctl.handle_event(e); // the same actions: the arrows move the selection from here too
            }
            _ => {}
        }
        Ok(true)
    }

    /// The second view's cursor shape now: a hand over an object, else the arrow.
    fn view_cursor(&self) -> CursorShape {
        match self.view_mouse.and_then(|at| self.view_entity_at(at)) {
            Some(_) => CursorShape::Hand,
            None => CursorShape::Arrow,
        }
    }

    /// Draws the second view: the level alone at the target's size.
    fn draw_view(&mut self, target: &mut Target) {
        self.view_size = target.size();
        self.paint(target, self.view_fit(self.view_size));
    }

    fn switch_layout(&mut self) -> Result<()> {
        self.layout = (self.layout + 1) % LAYOUTS.len();
        self.ui.set_dock_layout_text(self.parts.dock, LAYOUTS[self.layout])?;
        self.say(format!("layout {}", self.layout + 1));
        Ok(())
    }

    // ---- the properties, in the immediate style

    /// Makes the widget of the last call fill its place, the first time.
    fn fill_new(&mut self, id: WidgetId) -> Result<bool> {
        let new = self.ui.imm_created();
        if new {
            self.ui.set_size(id, Size::Fill(1.0), Size::Fill(1.0))?;
        }
        Ok(new)
    }

    /// Describes the properties panel from the selection; runs every frame (after input, before drawing).
    fn properties(&mut self) -> Result<()> {
        self.ui.imm_begin(self.parts.props)?;
        let tabs = self.ui.imm_begin_tabs()?;
        self.fill_new(tabs)?;
        self.ui.imm_begin_tab("Entity")?;
        let column = self.ui.imm_begin_column()?;
        if self.fill_new(column)? {
            self.ui.set_padding(column, Some(Edges::all(6.0)))?;
            // A retained widget inside an immediate scope: the scope keeps what it did not make.
            let inspector = self.ui.add_inspector(column)?;
            self.ui.set_size(inspector, Size::Fill(1.0), Size::Fill(1.0))?;
            self.ui.set_inspector_name_width(inspector, 130.0)?;
            self.inspector = Some(inspector);
            self.inspect(self.selected.unwrap_or_default())?;
        }
        if self.current().is_none() {
            self.ui.imm_label("Nothing selected")?;
        }
        self.ui.imm_end_scope()?;
        self.ui.imm_end_scope()?;
        let shown = self.ui.imm_begin_tab("World")?;
        self.world_page(shown)?;
        self.ui.imm_end_scope()?;
        self.ui.imm_end_scope()?;
        Ok(self.ui.imm_end()?)
    }

    fn world_page(&mut self, shown: bool) -> Result<()> {
        let split = self.ui.imm_begin_split(Orientation::Vertical)?;
        self.fill_new(split)?;
        let column = self.ui.imm_begin_column()?;
        let new = self.ui.imm_created();
        self.ui.imm_pane_weight(1.0)?;
        if new {
            self.ui.set_padding(column, Some(Edges::all(8.0)))?;
            self.ui.set_gap(column, 6.0)?;
        }
        self.ui.imm_checkbox("Pause the level", &mut self.paused)?;
        self.ui.imm_checkbox("Show the grid", &mut self.grid_on)?;
        self.ui.imm_begin_row()?;
        self.ui.imm_label("Bob speed")?;
        let mut speed = self.bob_speed as f32;
        self.ui.imm_slider(0.0, 3.0, &mut speed)?;
        self.bob_speed = f64::from(speed);
        self.ui.imm_end_scope()?;
        self.ui.imm_begin_row()?;
        if self.ui.imm_button("Save")? {
            self.save()?;
        }
        if self.ui.imm_button("Load")? {
            self.load()?;
        }
        self.ui.imm_end_scope()?;
        if self.ui.imm_button("Reset the level")? {
            self.new_level()?;
            self.say("level reset");
        }
        self.ui.imm_end_scope()?;
        self.ui.imm_begin_scroll()?;
        self.ui.imm_pane_weight(2.0)?;
        // Counting is the "expensive" update: done only while the page shows (the label is still called when hidden, with
        // the last text, so it stays).
        let counts = self.counts.take().filter(|_| !shown).unwrap_or_else(|| count_visible(&lock(&self.world)));
        self.ui.imm_label(&counts)?;
        self.counts = Some(counts);
        let first = self.lines.last.len().saturating_sub(12);
        for (i, line) in self.lines.last[first..].iter().enumerate() {
            self.ui.imm_id(&format!("log{i}"))?;
            self.ui.imm_label(line)?;
        }
        self.ui.imm_end_scope()?;
        Ok(self.ui.imm_end_scope()?)
    }

    // ---- drawing

    /// Keeps the registered image the size of the viewport's rectangle.
    fn fit_target(&mut self) -> Result<()> {
        self.ui.layout();
        let r = self.ui.rect(self.parts.view).unwrap_or(rect(0, 0, 1, 1));
        let size = (r.w.max(1) as u32, r.h.max(1) as u32);
        if size != self.scene_size {
            self.scene_size = size;
            self.scene = None;
            self.ui.update_image(self.parts.scene, &Surface::new(size.0, size.1))?;
        }
        Ok(())
    }

    /// Draws the level on a target of either kind (the calls are the same), placed by a fit.
    fn paint(&self, target: &mut Target, f: Fit) {
        let k = f.k;
        let at = |(x, y): P| ((f.x + x * k) as i32, (f.y + y * k) as i32);
        let (w, h) = target.size();
        target.rect(rect(0, 0, w as i32, h as i32), BG);
        let floor = rect(f.x as i32, f.y as i32, (WORLD_W * k) as i32, (WORLD_H * k) as i32);
        target.rect(floor, rgb(34, 40, 56));
        if self.grid_on {
            for x in (0..=WORLD_W as i32).step_by(40).map(f64::from) {
                target.line(at((x, 0.0)), at((x, WORLD_H)), 1.0, GRID);
            }
            for y in (0..=WORLD_H as i32).step_by(40).map(f64::from) {
                target.line(at((0.0, y)), at((WORLD_W, y)), 1.0, GRID);
            }
        }
        let world = lock(&self.world);
        for e in objects(&world) {
            let Some(look) = world.get::<Look>(e).filter(|l| l.visible) else { continue };
            let c = at(self.position(&world, e));
            let r = ((f64::from(look.size) * k) as i32).max(2);
            match look.shape {
                LookShape::Box => target.rect(rect(c.0 - r, c.1 - r, 2 * r, 2 * r), look.color),
                LookShape::Round => target.circle(c, r, look.color),
            }
            if Some(e) == self.selected {
                target.ring(c, r + ((4.0 * k) as i32).max(3), 2, rgba(255, 255, 255, 200));
            }
        }
    }

    /// Draws a frame: the level into its render target, then the UI.
    fn draw_on(&mut self, target: &mut Target) -> Result<()> {
        self.fit_target()?;
        let (w, h) = target.size();
        target.rect(rect(0, 0, w as i32, h as i32), BG);
        let mut scene = match self.scene.take() {
            Some(scene) => scene,
            None => target.offscreen(self.scene_size.0, self.scene_size.1)?,
        };
        self.paint(&mut scene.target(), fit(self.scene_size));
        show_scene(&mut self.ui, self.parts.scene, &mut scene)?;
        self.scene = Some(scene);
        draw_ui(&mut self.ui, target);
        Ok(())
    }

    /// Reports what went wrong and stops.
    fn stop_on(&mut self, r: Result<()>) {
        if let Err(e) = r {
            self.say(format!("the demo stopped: {e}"));
            self.running = false;
        }
    }
}

/// How many objects show in each group.
fn count_visible(world: &World) -> String {
    let count = |g: Entity| {
        let visible = |&&o: &&Entity| world.get::<Look>(o).is_some_and(|l| l.visible);
        world.descendants(g).iter().filter(visible).count()
    };
    let parts: Vec<String> =
        world.roots().into_iter().map(|g| format!("{}: {}", name(world, Some(g)), count(g))).collect();
    parts.join("   ")
}

impl demo_common::Game for Game {
    fn handle(&mut self, e: &InputEvent) -> bool {
        let done = self.event(e);
        self.stop_on(done);
        self.running
    }

    fn step(&mut self, dt: f64) {
        let done = self.advance(dt);
        self.stop_on(done);
    }

    fn running(&self) -> bool {
        self.running
    }

    /// (A click on the World page's buttons is answered until the next draw.)
    fn draw_every_frame(&self) -> bool {
        true
    }

    fn said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines.said)
    }

    /// Where everything is, for a script's log.
    fn state(&mut self) -> String {
        let (sort, selected) = (*lock(&self.sort), self.current());
        let world = lock(&self.world);
        let about = |&e: &Entity| {
            let ((x, y), look) = (place(&world, e), world.get::<Look>(e).copied().unwrap_or_default());
            let shape = if look.shape == LookShape::Box { "box" } else { "round" };
            let hidden = if look.visible { "" } else { " hidden" };
            format!("{} {x:.1},{y:.1} {shape} {:.1}{hidden}", name(&world, Some(e)), look.size)
        };
        let all: Vec<String> = sorted_objects(&world, sort).iter().map(about).collect();
        let flags = [("paused", self.paused), ("grid", self.grid_on), ("view", self.view_wanted)];
        let on: Vec<&str> = flags.iter().filter(|(_, yes)| *yes).map(|(name, _)| *name).collect();
        format!(
            "tick {}: {} entities, selected {}, by {} {}: {}. on [{}], bob {:.2}, layout {} with {} floating, notes {} \
             lines, zoom {:.3}, focus {}, scene {}x{}, running: {}",
            self.ticks,
            world.len(),
            selected.map_or("nothing".to_string(), |e| name(&world, Some(e))),
            sort.0.map_or("the start", |c| COLUMNS[c]),
            if sort.1 { "up" } else { "down" },
            all.join("; "),
            on.join(" "),
            self.bob_speed,
            self.layout + 1,
            self.ui.dock_floats(self.parts.dock).len(),
            self.ui.text_line_count(self.parts.notes).unwrap_or(0),
            self.view_zoom,
            self.ui.focused().map_or(0, |f| f.0),
            self.scene_size.0,
            self.scene_size.1,
            if self.running { "yes" } else { "no" }
        )
    }

    /// The script's own word, `view`: `view click X Y`, `view move X Y`, `view wheel N` and `view close` are events of the
    /// second view's window, and `view shot NAME W H` is its picture at that size (`shots` keeps it).
    fn word(&mut self, word: &str, rest: &str) -> Result<()> {
        let words: Vec<&str> = rest.split(' ').collect();
        match (word, words.as_slice()) {
            ("view", ["shot", name, w, h]) => {
                let mut surface = Surface::new(w.parse()?, h.parse()?);
                self.draw_view(&mut Target::Surface(&mut surface));
                self.shots.push((name.to_string(), surface));
            }
            ("view", ["close"]) => {
                self.handle_view(&event(BK_EV_QUIT, 0, 0, 0, 0))?;
            }
            ("view", ["wheel", n]) => {
                self.handle_view(&InputEvent { fy: n.parse()?, ..event(BK_EV_MOUSEWHEEL, 0, 0, 0, 0) })?;
            }
            ("view", ["click", x, y]) => {
                self.handle_view(&event(BK_EV_MOUSEDOWN, 1, x.parse()?, y.parse()?, 0))?;
            }
            ("view", ["move", x, y]) => {
                self.handle_view(&event(BK_EV_MOUSEMOTION, x.parse()?, y.parse()?, 0, 0))?;
                let hand = self.view_cursor() == CursorShape::Hand;
                self.say(format!("view 2's cursor: {}", if hand { "a hand" } else { "an arrow" }));
            }
            _ => return Err(format!("the script has a word this demo does not know: {word} {rest}").into()),
        }
        Ok(())
    }

    fn draw(&mut self, target: &mut Target) {
        let done = self.draw_on(target);
        self.stop_on(done);
    }
}

// ---- the windows

/// The second view's window.
enum View {
    Software(Rc<RefCell<Display>>),
    #[cfg(feature = "gpu")]
    Gpu(Rc<RefCell<GpuDisplay>>),
}

impl View {
    fn with<T>(&self, f: impl FnOnce(&mut Win) -> T) -> T {
        match self {
            View::Software(d) => f(&mut Win::Software(&mut d.borrow_mut())),
            #[cfg(feature = "gpu")]
            View::Gpu(d) => f(&mut Win::Gpu(&mut d.borrow_mut())),
        }
    }
}

fn view_frame(game: &RefCell<Game>, win: &mut Win) {
    let mut game = game.borrow_mut();
    game.draw_view(&mut win.target());
    win.set_cursor(game.view_cursor());
}

/// The game in its window, with the second view's beside it while that is open.
struct App {
    game: Rc<RefCell<Game>>,
    stats: Stats,
    pads: Gamepads,
    frames: Option<u64>,
    poll: bool,
    view: Option<View>,
    view_id: u32,
}

impl App {
    fn open_view(&mut self, win: &Win) -> Result<()> {
        let mut o = WindowOptions::new(VIEW.0, VIEW.1);
        o.surface = BK_SURFACE_FOLLOW;
        let title = "brightkiln editor: view 2";
        let game = self.game.clone();
        let view = match win {
            Win::Software(_) => {
                let d = Rc::new(RefCell::new(Display::open_with(&o, title)?));
                if !self.poll {
                    Display::set_on_frame(&d, move |d| {
                        view_frame(&game, &mut Win::Software(d)); // joins the running loop
                        true
                    })?;
                }
                View::Software(d)
            }
            #[cfg(feature = "gpu")]
            Win::Gpu(main) => {
                // shares the main window's GPU context; with polling it must not wait for vsync a second time
                o.vsync = if self.poll { BK_VSYNC_IMMEDIATE } else { BK_VSYNC_FIFO };
                let d = Rc::new(RefCell::new(GpuDisplay::open_on(&o, title, main.context())?));
                if !self.poll {
                    GpuDisplay::set_on_frame(&d, move |d| {
                        view_frame(&game, &mut Win::Gpu(d));
                        true
                    })?;
                }
                View::Gpu(d)
            }
        };
        self.view_id = view.with(|w| on_win!(w, w => w.id()));
        self.view = Some(view);
        println!("view window opened (id {})", self.view_id);
        Ok(())
    }

    fn close_view(&mut self) {
        if self.view.take().is_some() {
            println!("view window closed");
        }
    }

    /// Opens or closes the second view's window as the game asks.
    fn sync_view(&mut self, win: &Win) -> Result<()> {
        let wanted = self.game.borrow().view_wanted;
        if wanted && self.view.is_none() {
            self.open_view(win)?;
        } else if !wanted {
            self.close_view();
        }
        Ok(())
    }

    fn view_event(&mut self, e: &InputEvent) -> Result<()> {
        let stays = self.game.borrow_mut().handle_view(e)?;
        if !stays {
            self.close_view();
        }
        Ok(())
    }

    fn move_on(&mut self, win: &mut Win) -> Result<bool> {
        self.pads.update();
        {
            let mut game = self.game.borrow_mut();
            while let Some(e) = self.pads.poll_event() {
                game.ctl.handle_pad(&e);
            }
            game.advance(self.stats.tick())?;
            game.lines.said.clear(); // (printed already)
        }
        self.sync_view(win)?;
        let mut game = self.game.borrow_mut();
        win.set_cursor(game.cursor()); // after input, so it is the cursor for where the pointer is now
        game.draw_on(&mut win.target())?;
        Ok(game.running && self.frames.is_none_or(|n| self.stats.frames < n))
    }

    /// The polling loop's second window: its events, then its frame.
    fn poll_view(&mut self) -> Result<()> {
        while let Some(e) = self.view.as_ref().and_then(|v| v.with(|w| on_win!(w, w => w.poll()))) {
            self.view_event(&e)?;
        }
        let Some(view) = &self.view else { return Ok(()) };
        view.with(|w| {
            view_frame(&self.game, w);
            on_win!(w, w => w.flip().map_err(Into::into))
        })
    }
}

/// Goes on unless something failed, which is printed.
fn go_on(r: Result<bool>) -> bool {
    r.unwrap_or_else(|e| {
        eprintln!("{e}");
        false
    })
}

impl Demo for App {
    fn opened(&mut self, win: &mut Win) -> Result<()> {
        let size = win.target().size();
        self.game.borrow_mut().fit_window(size, win.scale())?;
        self.sync_view(win)
    }

    fn event(&mut self, e: &InputEvent, _: &mut Win) -> bool {
        let done = if self.view.is_some() && e.window == self.view_id {
            self.view_event(e)
        } else {
            self.game.borrow_mut().event(e)
        };
        go_on(done.map(|()| self.game.borrow().running))
    }

    fn frame(&mut self, win: &mut Win) -> bool {
        go_on(self.move_on(win))
    }

    fn flipped(&mut self) -> bool {
        go_on(self.poll_view().map(|()| true))
    }

    fn finished(&mut self) {
        self.close_view();
    }
}

fn start() -> Result<()> {
    let o = Options::read();
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        let mut game = Game::new(golden.path("world.txt"))?;
        play(&mut golden, &std::fs::read_to_string(beside("ui", "editor_demo.txt"))?, &mut game, (W, H))?;
        for (name, surface) in &game.shots {
            golden.shot(name, surface)?;
        }
        return golden.close();
    }
    let path = o.value("--save").map_or_else(|| std::env::temp_dir().join("editor_demo_world.txt"), PathBuf::from);
    let mut game = Game::new(path)?;
    let names: Vec<&str> = game.ctl.ids().filter_map(|id| game.ctl.name(id)).collect();
    println!("actions: {}", names.join(", "));
    let panels = game.ui.dock_panels(game.parts.dock);
    let panels: Vec<&str> = panels.iter().filter_map(|&p| game.ui.dock_panel_name(p)).collect();
    println!("panels: {}", panels.join(", "));
    println!("save file: {}", game.save_path.display());
    game.view_wanted = o.has("--view");
    let mut app = App {
        game: Rc::new(RefCell::new(game)),
        stats: Stats::new(o.log_stalls, (W, H)),
        pads: Gamepads::new(),
        frames: o.frames,
        poll: o.poll,
        view: None,
        view_id: 0,
    };
    let mut options = WindowOptions::new(W, H);
    options.surface = BK_SURFACE_FOLLOW;
    run(&o, "brightkiln editor", &options, &mut app)?;
    let game = app.game.borrow();
    let selected = game.current().map_or("None".to_string(), |e| game.name_of(Some(e)));
    let world = lock(&game.world);
    let (entities, count) = (world.len(), objects(&world).len());
    println!("entities: {entities}, objects: {count}, selected: {selected}, layout: {}", game.layout + 1);
    println!("{}", app.stats.summary());
    Ok(())
}

fn main() {
    finish(start());
}
