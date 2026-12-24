"""Editor demo: a small level editor over a `brightkiln.ecs.World`, built from brightkiln.ui's tool panels.

    python3 demos/ui/editor_demo.py              # software window, callback loop
    python3 demos/ui/editor_demo.py --poll       # game-style polling loop instead
    python3 demos/ui/editor_demo.py --gpu        # GPU window (either loop)
    python3 demos/ui/editor_demo.py --view       # with the second view window open from the start

The level is a world: three group entities (Lights, Props, Enemies), each the parent of its objects. A dock holds five
panels: an outliner (the world's hierarchy), the game (a viewport showing the level), an objects table (sortable by a
click on a header), notes (a text area with undo and the clipboard) and the properties of the selected entity (an
entity inspector, inside an immediate-style panel). Pick an entity in the tree, the table or the game (a click on it);
the selection follows everywhere. The arrows, WASD or the left stick move the selected entity while the game has the
focus (or nothing does): moving a group moves its objects. N or the bottom face button picks the next object, Delete
removes the selection (a group with everything in it). F5 saves the world as text and F9 loads it back (`--save PATH`
picks the file; default: editor_demo_world.txt in the temp directory). Drag tab headers to rearrange the panels (onto
a stack, beside one, or out into a floating window); F2 (or the top face button) switches between the two built-in
layouts, F3 (or the left face button) floats the notes. F6 opens a second window, "view 2": the level alone,
zoomed in on the selection (the mouse wheel zooms, a click there picks); F6 again or its close button closes it.
Tab moves the focus through the panels; Esc goes back to the game, and quits from there. `--frames N` quits after N
frames; `--log-stalls` prints any long pause; `--out FOLDER` opens no window: it plays editor_demo.txt, a script of
keys, clicks and window sizes, and writes pictures, a log and the world it saved.

How it is built (see the tutorial's UI chapter and its chapter on entities and systems):

- The window's surface follows its size (`follow=True`) in screen pixels: `fit_window` gives the UI the surface's
  size as its viewport and the window's scale factor as its scale, once after opening and on every `VIDEORESIZE`, so
  the dock reflows when the window is resized and is sharp on a high-DPI screen. The cursor is the UI's
  (`Ui.cursor`: resize arrows over split bars, a text bar in the notes, ...) or a hand over an object in the game,
  applied with the window's `set_cursor` every frame.
- The second view is a second window of the same kind (a GPU one shares the main window's GPU context). It shows the
  same `Game`: `draw_view` paints the level into it at its own size, `handle_view` takes its events (its keys go to
  the same actions, so the arrows move the selection from either window). With the callback loop it joins the main
  window's `run()` through `set_on_frame`; with polling, the loop reads its `events()` and flips it too. The game asks
  for it (`view_wanted`) and the loop opens or closes it.
- The root holds a column: the dock (`add_dock`, filling the window) over a status line. The panels are named dock
  panels (`add_dock_panel`); their arrangement comes from layout text (`set_dock_layout_text`), which is also what F2
  switches between, so a saved layout is just a string.
- Objects are entities with a `Name`, a `Transform2D` (relative to their group) and a runtime `Look` component (shape,
  size, colour, visible); enemies also have a `Bob`. Where an object shows is its `GlobalTransform2D`, which
  `World.propagate_transforms` works out every tick.
- The outliner is `ecs.Outliner(world)`: rows keyed by entity, so the selection survives edits. The table is a small
  `RowSource` over a query (every entity with a `Look`), also keyed by entity; a ``"sorted"`` event re-sorts its rows.
  `view_invalidate` refreshes them after an edit.
- The properties panel is immediate style: `properties` describes it as code every frame (``with im.tabs():`` and
  ``with im.tab("Entity") as shown:`` pages, a ``with im.split(...)`` and a ``with im.scroll()`` log); the dock stays
  retained around it. The "Entity" page holds a property inspector (`add_inspector`, a retained widget added inside
  the immediate column, so it stays) over an `ecs.EntityInspector`: it shows every component of the selected entity,
  edits change the world (and so the scene), and `inspector_refresh` reads it again when it changes elsewhere.
- When the selection changes, the inspector jumps out of sight (opacity 0 and an offset, zero-duration animations
  that land on the next `Ui.step`) and its ``"anim_done"`` event starts the slide and fade back in.
- The game is drawn into a render target the size of the viewport, as in ui_demo.py: a `Surface` with `update_image`
  in software, a GPU `Canvas` with `to_image` and `set_gpu_image` on the GPU.
- Input goes to the UI first (`handle_event`); what it does not consume goes to the actions. Everything runs on a fixed
  1/60 s step (`Ui.step` included), so the tests drive the editor without a window.
"""
import math
import os
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]
import brightkiln as bk
import demo_common as demo
from brightkiln import actions
from brightkiln import ecs
from brightkiln import gamepad as gp
from brightkiln import gpu
from brightkiln import ui

W, H = 1100, 700
STEP = 1 / 60
WORLD_W, WORLD_H = 480.0, 320.0
VIEW_W, VIEW_H = 640, 420  # the second view window's first size
ZOOM_MIN, ZOOM_MAX = 1.0, 6.0
BG, FLOOR, GRID = (14, 16, 24), (34, 40, 56), (44, 52, 72)
GROUPS = ("Lights", "Props", "Enemies")
GROUP_COLORS = {"Lights": (250, 220, 120), "Props": (170, 130, 90), "Enemies": (220, 90, 110)}
COLUMNS = ("Name", "Group", "X", "Y")
NAME_KEY = (1 << 32) | (1 << 8)  # the inspector's key of Name.name (component 1, field 0)

DEFAULTS = """\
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
"""

LAYOUTS = (
    """brightkiln dock 1
split horizontal
  1 tabs *outliner
  3 split vertical
    2 tabs *game
    1 tabs *objects notes
  2 tabs *props
""",
    """brightkiln dock 1
split horizontal
  1 tabs *outliner objects notes
  4 tabs *game
float 700 60 320 380
  tabs *props
""",
)



ROWS = [("sun", "Lights", 60, 50, 16), ("lamp", "Lights", 380, 70, 10), ("crate", "Props", 140, 230, 14),
        ("barrel", "Props", 200, 250, 11), ("rock", "Props", 330, 240, 18), ("bat", "Enemies", 260, 110, 9),
        ("slime", "Enemies", 100, 150, 12), ("ghost", "Enemies", 410, 180, 13)]


class Table(ui.RowSource):
    """The table: every object (entity with a Look), in the game's sort order, one cell per column."""

    def __init__(self, game):
        self.game = game

    def count(self, parent):
        return 0 if parent is not None else len(self.game.objects())

    def row(self, parent, index, row):
        g, e = self.game, self.game.sorted_objects()[index]
        row.key = e
        x, y = g.world.global_transform(e).pos
        for c in (g.name(e), g.name(g.world.parent(e)), f"{x:.0f}", f"{y:.0f}"):
            row.cell(c)


class Game:
    """Everything but the window: the editor's UI, the actions and the world. Tests drive it with made-up events,
    virtual pads and `step`."""

    draw_every_frame = True  # for a script: a click on the World page's buttons is answered until the next draw

    def __init__(self, save_path=None):
        self.ctl = actions.Actions(DEFAULTS)
        self.ui = u = ui.Ui(W, H)
        self.save_path = save_path or os.path.join(tempfile.gettempdir(), "editor_demo_world.txt")
        self.running, self.log, self.said, self.clicks = True, [], [], []
        self.acc, self.ticks = 0.0, 0
        self.world = w = ecs.World()
        self.Look = w.register("Look", [("shape", "enum", ["round", "box"]), ("size", "f32"), ("color", "color"),
                                        ("visible", "bool")])
        self.Bob = w.register("Bob", [("speed", "f32"), ("height", "f32")])
        self.source = ecs.EntityInspector(w)
        self.selected = None          # an entity
        self.sort = (None, True)      # (column, ascending)
        self.layout_index = 0
        self.paused, self.grid_on, self.bob_speed, self.counts = False, True, 1.0, None
        self.scene = self.gpu_scene = self.scene_size = None
        self.insp = self.hiding = None  # the inspector (made by `properties`) and the jump before its slide-in
        self.base_scale, self.mouse = 1.0, None  # the window's scale factor; the pointer when no widget took it
        self.view_wanted, self.view_zoom, self.view_size, self.view_mouse = False, 2.0, (VIEW_W, VIEW_H), None
        self.shots = []  # a script's pictures of the second view

        main = u.add_column(u.root)
        u.set_size(main, ui.Size.fill(), ui.Size.fill())
        self.dock = dock = u.add_dock(main)
        u.set_size(dock, ui.Size.fill(), ui.Size.fill())
        self.status = u.add_label(main, "")
        u.set_margin(self.status, (8, 4))

        self.p_outliner = u.add_dock_panel(dock, "outliner", "Outliner")
        self.p_game = u.add_dock_panel(dock, "game", "Game")
        self.p_objects = u.add_dock_panel(dock, "objects", "Objects")
        self.p_notes = u.add_dock_panel(dock, "notes", "Notes")
        self.p_props = u.add_dock_panel(dock, "props", "Properties")
        u.set_dock_layout_text(dock, LAYOUTS[0])

        self.tree = u.add_tree(self.p_outliner)
        u.set_size(self.tree, ui.Size.fill(), ui.Size.fill())
        u.set_view_source(self.tree, ecs.Outliner(w))

        self.scene_img = u.register_image(bk.Surface((1, 1)))
        self.view = u.add_viewport(self.p_game, self.scene_img)
        u.set_size(self.view, ui.Size.fill(), ui.Size.fill())

        self.table = u.add_table(self.p_objects)
        u.set_size(self.table, ui.Size.fill(), ui.Size.fill())
        for i, title in enumerate(COLUMNS):
            u.add_table_column(self.table, title, None if i == 0 else 70)
        u.set_view_source(self.table, Table(self))

        self.notes = u.add_text_area(self.p_notes, "Level 1 notes\n- the ghost guards the lamp\n- move the crate?\n")
        u.set_size(self.notes, ui.Size.fill(), ui.Size.fill())
        u.set_wrap(self.notes, True)

        self.imm = u.imm(self.p_props)
        self.properties()
        self.new_level()
        self.fit_target()

    # ---- the world

    def new_level(self):
        """Fill the emptied world with the level: a group entity per group, its objects as children."""
        w = self.world
        w.clear()
        groups = {}
        for g in GROUPS:
            e = groups[g] = w.spawn()
            w.add(e, ecs.Name, name=g)
            w.set_transform(e, ecs.Transform())
        for i, (name, g, x, y, size) in enumerate(ROWS):
            e = w.spawn()
            w.add(e, ecs.Name, name=name)
            w.set_transform(e, ecs.Transform((x, y)))
            w.add(e, self.Look, shape="box" if g == "Props" else "round", size=size,
                  color=GROUP_COLORS[g] + (255,), visible=True)
            if g == "Enemies":
                w.add(e, self.Bob, speed=2.0, height=6.0)
            w.set_parent(e, groups[g])
        self.world_changed()

    def world_changed(self):
        """A new world (new level, or loaded): transforms, views and the selection start again."""
        self.world.propagate_transforms()
        for g in self.world.roots():
            self.ui.set_expanded(self.tree, g, True)
        self.selected, self.counts = None, None
        self.edited()
        objs = self.objects()
        if objs:
            self.select(objs[0])

    def objects(self):
        return self.world.query(self.Look)

    def name(self, e):
        if e is None or not self.world.has(e, ecs.Name):
            return ""
        return self.world.get_field(e, ecs.Name, "name")

    def look(self, e):
        return self.world.get(e, self.Look)

    def current(self):
        return self.selected if self.selected is not None and self.world.alive(self.selected) else None

    def sorted_objects(self):
        col, up = self.sort
        objs = self.objects()
        if col is None:
            return objs
        keys = (lambda e: self.name(e), lambda e: self.name(self.world.parent(e)),
                lambda e: self.world.global_transform(e).pos[0], lambda e: self.world.global_transform(e).pos[1])[col]
        return sorted(objs, key=lambda e: (keys(e), e), reverse=not up)

    def select(self, e):
        """Select an entity everywhere: the tree, the table and the properties follow."""
        u = self.ui
        self.selected = e
        u.set_selection(self.tree, [e])
        u.set_view_cursor(self.tree, e)
        u.scroll_to_row(self.tree, e)
        is_obj = self.world.has(e, self.Look)
        u.set_selection(self.table, [e] if is_obj else [])
        if is_obj:
            u.set_view_cursor(self.table, e)
            u.scroll_to_row(self.table, e)
        self.source.entity = e
        if self.insp is not None:
            u.inspector_refresh(self.insp)
            # Jump out of sight (zero durations land on the next step); "anim_done" starts the slide back in.
            self.hiding = u.animate(self.insp, ui.Anim.opacity(0.0, 0.0))
            u.animate(self.insp, ui.Anim.offset(-24, 0, 0.0))
        self.say(f"selected {self.name(e)}")

    def edited(self):
        """The world changed: the views and the inspector read it again."""
        self.world.propagate_transforms()
        self.ui.view_invalidate(self.tree)
        self.ui.view_invalidate(self.table)
        if self.insp is not None:
            self.ui.inspector_refresh(self.insp)

    def position(self, e, t=None):
        """Where an object shows: its global position, bobbing up and down with a Bob."""
        t = self.ticks if t is None else t
        x, y = self.world.global_transform(e).pos
        if self.world.has(e, self.Bob):
            b = self.world.get(e, self.Bob)
            y += math.sin(t * STEP * b["speed"] * self.bob_speed + (e & 0xFFFFFFFF)) * b["height"]
        return x, y

    def delete(self):
        e = self.current()
        if e is None:
            return
        # The next object after it and everything under it, in entity order.
        last = max([e, *self.world.descendants(e)], key=lambda x: x & 0xFFFFFFFF) & 0xFFFFFFFF
        name, objs = self.name(e), self.objects()
        later = sorted((o for o in objs if o & 0xFFFFFFFF > last), key=lambda x: x & 0xFFFFFFFF)
        self.world.destroy(e)  # recursive: a group takes its objects with it
        self.selected = None
        self.source.entity = None
        self.edited()
        self.say(f"deleted {name}")
        rest = self.objects()
        if rest:
            self.select(later[0] if later else rest[0])

    def save(self):
        self.world.save(self.save_path)
        self.say(f"saved {len(self.world)} entities")

    def load(self):
        if not os.path.exists(self.save_path):
            self.say("nothing saved yet")
            return
        self.world.clear()
        self.world.load(self.save_path)
        self.world_changed()
        self.say(f"loaded {len(self.world)} entities")

    # ---- frames

    def close(self):
        self.source.close()
        self.ctl.close()
        self.ui.close()
        self.world.close()

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)
        del self.log[:-40]
        self.said.append(line)

    def in_panel(self):
        """Whether a panel widget (not the game's viewport) has the focus."""
        f = self.ui.focused
        return f is not None and f != self.view

    def handle(self, e):
        """A window event: to the UI first, then (if the UI did not consume it) to the actions. Returns False to stop."""
        if e.type == bk.QUIT:
            self.say("close requested (the window's close button)")
            self.running = False
            return False
        if e.type == bk.VIDEORESIZE:
            self.fit_window(e.size, e.scale or self.base_scale)  # the new surface size, in screen pixels
        used = self.ui.handle_event(e)
        if e.type in (bk.MOUSEMOTION, bk.MOUSEBUTTONDOWN, bk.MOUSELEAVE):
            # Where the pointer is, unless a widget took it (a panel or floating window over the game, say).
            self.mouse = e.pos if e.type != bk.MOUSELEAVE and not used else None
        if not used or e.type in (bk.KEYUP, bk.MOUSEBUTTONUP):  # releases always reach the actions
            self.ctl.handle(e)
        if e.type == bk.MOUSEBUTTONDOWN and e.button == 1 and not used:
            p = self.ui.viewport_point(self.view, e.pos)  # where in the render target, in its pixels
            if p is not None:
                self.clicks.append(p)
        return self.running

    def step(self, dt, pads=None):
        """Read this frame's input, then advance by `dt` seconds of real time in whole 1/60 s ticks."""
        for e in pads.update() if pads else ():
            self.ctl.handle(e)
        self.ctl.update()
        c, u = self.ctl, self.ui
        panel = self.in_panel()
        if c.pressed("next") and not panel:
            objs = self.objects()
            if objs:
                cur = self.current()
                self.select(objs[(objs.index(cur) + 1) % len(objs)] if cur in objs else objs[0])
        if c.pressed("delete") and not panel:
            self.delete()
        if c.pressed("save"):
            self.save()
        if c.pressed("load"):
            self.load()
        if c.pressed("layout"):
            self.switch_layout()
        if c.pressed("float"):
            self.float_notes()
        if c.pressed("view"):
            self.view_wanted = not self.view_wanted
            self.say("view 2 open" if self.view_wanted else "view 2 closed")
        if c.pressed("quit") and not panel:
            self.say("quit pressed")
            self.running = False
        while (ev := u.poll()) is not None:
            self.on_ui(ev)
        for p in self.clicks:
            self.pick(p)
        self.clicks = []
        held = (0.0, 0.0) if panel else (c.value("move_x"), c.value("move_y"))
        self.acc = min(self.acc + dt, 0.25)
        while self.acc >= STEP - 1e-9:
            self.acc -= STEP
            self.tick(held)
        self.properties()  # after input and the ticks, before drawing
        e = self.current()
        name = self.name(e) if e is not None else "nothing"
        u.set_text(self.status, f"{name} selected   notes: {u.text_line_count(self.notes)} lines   F2: layout   "
                                f"F3: float the notes   F6: view 2   N: next   Del: delete   F5/F9: save/load   "
                                f"Esc: back / quit")

    def tick(self, held):
        self.ui.step(STEP)
        if not self.paused:
            self.ticks += 1
        e = self.current()
        if e is not None and (held[0] or held[1]):
            x, y = self.world.transform(e).pos
            t = self.world.transform(e)
            self.world.set_transform(e, ecs.Transform((min(max(x + held[0] * 2.0, -WORLD_W), WORLD_W),
                                                       min(max(y + held[1] * 2.0, -WORLD_H), WORLD_H)),
                                                      t.angle, t.scale))
            self.world.propagate_transforms()
            self.ui.view_invalidate(self.table)
            self.ui.inspector_refresh(self.insp)

    def on_ui(self, ev):
        u, w, kind = self.ui, ev.widget, ev.kind
        if kind == "changed" and w in (self.tree, self.table):
            keys = u.selection(w)
            if keys and keys[0] != self.selected:
                self.select(keys[0])
        elif kind == "sorted" and w == self.table:
            self.sort = (ev.column, ev.ascending)
            u.set_sort_indicator(self.table, ev.column, ascending=ev.ascending)
            u.view_invalidate(self.table)
            self.say(f"sorted by {COLUMNS[ev.column]} ({'up' if ev.ascending else 'down'})")
        elif kind == "edited" and w == self.insp:
            self.edited()
            self.say(f"{self.name(self.current())} edited")
        elif kind == "anim_done" and ev.anim == self.hiding:
            self.hiding = None
            u.animate(w, ui.Anim.opacity(1.0, 0.25).ease("linear"))
            u.animate(w, ui.Anim.offset(0, 0, 0.25))  # out_quad: fast, then settling
        elif kind == "docked":
            self.say("panels rearranged")
        elif kind == "back" and w != self.view:
            u.focus(self.view)

    def pick(self, p):
        """A click in the game's render target: select the nearest object under it."""
        e = self.entity_at(p, self.fit(*self.scene_size))
        if e is not None:
            self.select(e)

    def entity_at(self, p, fit):
        """The visible object nearest to point `p` of a target drawn with `fit` = (k, ox, oy), if one is under it."""
        k, ox, oy = fit
        wx, wy = (p[0] - ox) / k, (p[1] - oy) / k
        best = None
        for e in self.objects():
            lk = self.look(e)
            x, y = self.position(e)
            d = demo.length(x - wx, y - wy)
            if lk["visible"] and d <= lk["size"] + 4 and (best is None or d < best[0]):
                best = (d, e)
        return None if best is None else best[1]

    # ---- the window, the cursor and the second view

    def fit_window(self, size, scale):
        """Fit the UI to a following surface of `size` pixels on a window with scale factor `scale`."""
        self.ui.viewport = size
        self.ui.scale = self.base_scale = scale

    def cursor(self):
        """The main window's cursor shape now: the UI's, or a hand over an object in the game's viewport."""
        c = self.ui.cursor()
        if c == bk.CURSOR_ARROW and self.mouse is not None and self.scene_size:
            p = self.ui.viewport_point(self.view, self.mouse)
            if p is not None and self.entity_at(p, self.fit(*self.scene_size)) is not None:
                return bk.CURSOR_HAND
        return c

    def view_fit(self, w, h):
        """The second view's scale and offset for a w x h target: zoomed in, centred on the selection (on the
        level's middle when nothing is selected)."""
        k = min(w / WORLD_W, h / WORLD_H) * self.view_zoom
        e = self.current()
        cx, cy = self.position(e) if e is not None else (WORLD_W / 2, WORLD_H / 2)
        return k, w / 2 - cx * k, h / 2 - cy * k

    def handle_view(self, e):
        """An event of the second view's window. Returns False when that window should close (its close button)."""
        if e.type == bk.QUIT:
            self.view_wanted = False
            self.view_mouse = None
            self.say("view 2 closed (its close button)")
            return False
        if e.type == bk.MOUSEMOTION:
            self.view_mouse = e.pos
        elif e.type == bk.MOUSELEAVE:
            self.view_mouse = None
        elif e.type == bk.MOUSEBUTTONDOWN and e.button == 1:
            self.view_mouse = e.pos
            hit = self.entity_at(e.pos, self.view_fit(*self.view_size))
            if hit is not None:
                self.select(hit)
        elif e.type == bk.MOUSEWHEEL and e.wheel[1]:
            z = self.view_zoom * (1.25 if e.wheel[1] > 0 else 0.8)
            self.view_zoom = min(max(z, ZOOM_MIN), ZOOM_MAX)
        elif e.type in (bk.KEYDOWN, bk.KEYUP):
            self.ctl.handle(e)  # the same actions as the main window: the arrows move the selection from here too
        return True

    def view_cursor(self):
        """The second view's cursor shape now: a hand over an object, else the arrow."""
        if self.view_mouse is not None and self.entity_at(self.view_mouse, self.view_fit(*self.view_size)):
            return bk.CURSOR_HAND
        return bk.CURSOR_ARROW

    def draw_view(self, target):
        """Draw the second view on a Surface or a gpu.Canvas: the level alone at the target's size."""
        w, h = self.view_size = target.get_size()
        self.paint_scene(target, w, h, self.view_fit(w, h))

    def switch_layout(self):
        self.layout_index = (self.layout_index + 1) % len(LAYOUTS)
        self.ui.set_dock_layout_text(self.dock, LAYOUTS[self.layout_index])
        self.say(f"layout {self.layout_index + 1}")

    def float_notes(self):
        self.ui.dock_move(self.p_notes, ui.DockTarget.float((420, 300, 360, 240)))
        self.say("notes float")

    def properties(self):
        """Describe the properties panel from the selection; runs every frame (after input, before drawing)."""
        im, u, e = self.imm, self.ui, self.current()
        with im:
            with im.tabs() as tabs:
                if im.created:
                    u.set_size(tabs, ui.Size.fill(), ui.Size.fill())
                with im.tab("Entity"):
                    with im.column() as col:
                        if im.created:
                            u.set_size(col, ui.Size.fill(), ui.Size.fill())
                            u.set_padding(col, 6)
                            # A retained widget inside an immediate scope: the scope keeps what it did not make.
                            self.insp = u.add_inspector(col)
                            u.set_size(self.insp, ui.Size.fill(), ui.Size.fill())
                            u.set_inspector_name_width(self.insp, 130)
                            u.set_inspector_source(self.insp, self.source)
                        if e is None:
                            im.label("Nothing selected")
                with im.tab("World") as shown:
                    with im.split("vertical") as split:
                        if im.created:
                            u.set_size(split, ui.Size.fill(), ui.Size.fill())
                        with im.column() as col:
                            im.pane_weight(1)
                            if im.created:
                                u.set_padding(col, 8)
                                u.set_gap(col, 6)
                            self.paused = im.checkbox("Pause the level", self.paused)
                            self.grid_on = im.checkbox("Show the grid", self.grid_on)
                            with im.row():
                                im.label("Bob speed")
                                self.bob_speed = im.slider(0, 3, self.bob_speed)
                            with im.row():
                                if im.button("Save"):
                                    self.save()
                                if im.button("Load"):
                                    self.load()
                            if im.button("Reset the level"):
                                self.new_level()
                                self.say("level reset")
                        with im.scroll():
                            im.pane_weight(2)
                            # Counting is the "expensive" update: done only while the page shows (the label is
                            # still called when hidden, with the last text, so it stays).
                            if shown or self.counts is None:
                                parts = []
                                for g in self.world.roots():
                                    n = sum(1 for o in self.world.descendants(g)
                                            if self.world.has(o, self.Look) and self.look(o)["visible"])
                                    parts.append(f"{self.name(g)}: {n}")
                                self.counts = "   ".join(parts)
                            im.label(self.counts)
                            for i, line in enumerate(self.log[-12:]):
                                im.label(line, id=f"log{i}")


    # ---- drawing

    def fit_target(self):
        """Keep the registered render target the size of the viewport's rectangle. Returns that size."""
        self.ui.layout()
        r = self.ui.rect(self.view)
        w, h = (r[2], r[3]) if r else (1, 1)
        size = (max(w, 1), max(h, 1))
        if size != self.scene_size:
            self.scene_size = size
            self.scene = bk.Surface(size)
            self.gpu_scene = None
            self.ui.update_image(self.scene_img, self.scene)
        return size

    @staticmethod
    def fit(w, h):
        """The world's scale and offset inside a w x h render target (letterboxed)."""
        k = min(w / WORLD_W, h / WORLD_H)
        return k, (w - WORLD_W * k) / 2, (h - WORLD_H * k) / 2

    def paint_scene(self, target, w, h, fit=None):
        """Draw the level on a Surface or a gpu.Canvas of w x h pixels (the calls are the same), placed by `fit` =
        (k, ox, oy); None letterboxes it (`Game.fit`)."""
        k, ox, oy = fit or self.fit(w, h)

        def at(x, y):
            return (int(ox + x * k), int(oy + y * k))

        bk.draw.rect(target, BG, (0, 0, w, h))
        bk.draw.rect(target, FLOOR, (int(ox), int(oy), int(WORLD_W * k), int(WORLD_H * k)))
        if self.grid_on:
            for gx in range(0, int(WORLD_W) + 1, 40):
                bk.draw.line(target, GRID, at(gx, 0), at(gx, WORLD_H))
            for gy in range(0, int(WORLD_H) + 1, 40):
                bk.draw.line(target, GRID, at(0, gy), at(WORLD_W, gy))
        for e in self.objects():
            lk = self.look(e)
            if not lk["visible"]:
                continue
            c = at(*self.position(e))
            r = max(2, int(lk["size"] * k))
            if lk["shape"] == "box":
                bk.draw.rect(target, lk["color"], (c[0] - r, c[1] - r, 2 * r, 2 * r))
            else:
                bk.draw.circle(target, lk["color"], c, r)
            if e == self.selected:
                bk.draw.circle(target, (255, 255, 255, 200), c, r + max(3, int(4 * k)), 2)

    def state(self):
        """Where everything is, for a script's log."""
        w, u, e = self.world, self.ui, self.current()
        objects = []
        for o in self.sorted_objects():
            (x, y), look = w.global_transform(o).pos, self.look(o)
            objects.append(f"{self.name(o)} {x:.1f},{y:.1f} {look['shape']} {look['size']:.1f}"
                           + ("" if look["visible"] else " hidden"))
        where = "the start" if self.sort[0] is None else COLUMNS[self.sort[0]]
        on = " ".join(name for name, yes in (("paused", self.paused), ("grid", self.grid_on), ("view", self.view_wanted))
                      if yes)
        return (f"tick {self.ticks}: {len(w)} entities, selected {self.name(e) or 'nothing'}, by {where} "
                f"{'up' if self.sort[1] else 'down'}: {'; '.join(objects)}. on [{on}], bob {self.bob_speed:.2f}, layout "
                f"{self.layout_index + 1} with {len(u.dock_floats(self.dock))} floating, notes "
                f"{u.text_line_count(self.notes)} lines, zoom {self.view_zoom:.3f}, focus {u.focused or 0}, scene "
                f"{self.scene_size[0]}x{self.scene_size[1]}, running: {'yes' if self.running else 'no'}")

    def word(self, word, rest):
        """The script's own word, `view`: `view click X Y`, `view move X Y`, `view wheel N` and `view close` are events of
        the second view's window, and `view shot NAME W H` is its picture at that size (`shots` keeps it)."""
        what, _, rest = rest.partition(" ")
        if word != "view" or what not in ("click", "move", "wheel", "close", "shot"):
            raise ValueError(f"the script has a word this demo does not know: {word} {what}")
        if what == "shot":
            name, w, h = rest.split()
            target = bk.Surface((int(w), int(h)))
            self.draw_view(target)
            self.shots.append((name, target))
        elif what == "close":
            self.handle_view(bk.Event(bk.QUIT))
        elif what == "wheel":
            self.handle_view(bk.Event(bk.MOUSEWHEEL, wheel=(0.0, float(rest)), precise=False, pos=(0, 0)))
        else:
            x, y = (int(v) for v in rest.split())
            if what == "click":
                self.handle_view(bk.Event(bk.MOUSEBUTTONDOWN, button=1, pos=(x, y)))
            else:
                self.handle_view(bk.Event(bk.MOUSEMOTION, pos=(x, y), rel=(0, 0)))
                self.say(f"view 2's cursor: {'a hand' if self.view_cursor() == bk.CURSOR_HAND else 'an arrow'}")

    def draw(self, target):
        """Draw a frame on a Surface (software) or a gpu.Canvas (GPU): the level into its render target, then the UI."""
        u = self.ui
        w, h = self.fit_target()
        bk.draw.rect(target, BG, (0, 0, *target.get_size()))
        if isinstance(target, bk.Surface):
            self.paint_scene(self.scene, w, h)
            u.update_image(self.scene_img, self.scene)
            u.draw(target)
        else:
            ctx = target.context
            if self.gpu_scene is None or self.gpu_scene.context is not ctx:
                self.gpu_scene = gpu.Canvas((w, h), ctx)
            self.paint_scene(self.gpu_scene, w, h)
            u.set_gpu_image(self.scene_img, self.gpu_scene.to_image())
            u.draw_canvas(target)


def main():
    argv = sys.argv[1:]
    opts, use_gpu = demo.Options(argv), "--gpu" in argv
    if opts.out:
        golden = demo.Golden(opts.out)
        game = Game(golden.path("world.txt"))
        demo.play(golden, demo.read_text(demo.beside(__file__, "editor_demo.txt")), game, (W, H))
        for name, surface in game.shots:
            golden.shot(name, surface)
        game.close()
        golden.close()
        return
    stats = demo.Stats(opts.log_stalls)
    pads = gp.Gamepads()
    game = Game(argv[argv.index("--save") + 1] if "--save" in argv else None)
    print(f"actions: {', '.join(game.ctl.names())}", flush=True)
    print(f"panels: {', '.join(game.ui.dock_panel_name(p) for p in game.ui.dock_panels(game.dock))}", flush=True)
    print(f"save file: {game.save_path}", flush=True)

    game.view_wanted = "--view" in argv
    win = view = None  # the main window (display or a gpu.Window) and the second view's window, while open

    def view_target():
        return view.canvas if use_gpu else view.get_surface()

    def view_frame(target):
        game.draw_view(target)
        view.set_cursor(game.view_cursor())
        return True

    def open_view():
        nonlocal view
        if use_gpu:  # shares the main window's GPU context; with polling it must not wait for vsync a second time
            view = gpu.Window((VIEW_W, VIEW_H), "brightkiln editor: view 2 (GPU)", follow=True,
                              vsync=gpu.VSYNC_IMMEDIATE if opts.poll else gpu.VSYNC_FIFO)
        else:
            view = bk.Window((VIEW_W, VIEW_H), "brightkiln editor: view 2", follow=True)
        if not opts.poll:
            view.set_on_frame(view_frame)  # joins the running loop
        print(f"view window opened (id {view.id})", flush=True)

    def close_view():
        nonlocal view
        view.close()
        view = None
        print("view window closed", flush=True)

    def sync_view():
        """Open or close the second view's window as the game asks."""
        if game.view_wanted and view is None:
            open_view()
        elif not game.view_wanted and view is not None:
            close_view()

    def on_event(e):
        if view is not None and e.window == view.id:
            if not game.handle_view(e):
                close_view()
            return game.running
        return game.handle(e)

    def frame(target):
        game.step(stats.tick(), pads)
        game.said.clear()
        sync_view()
        win.set_cursor(game.cursor())  # after input, so it is the cursor for where the pointer is now
        game.draw(target)
        return game.running and (opts.frames is None or stats.frames < opts.frames)

    def loop(events, flip, target, run, fps):
        print("loop:", "polling" if opts.poll else "callbacks (run)", flush=True)
        sync_view()
        if opts.poll:
            running, pace = True, (None if use_gpu else bk.Clock())
            while running:
                for e in events():
                    running = game.handle(e) and running
                for e in view.events() if view is not None else ():
                    if not game.handle_view(e):
                        close_view()
                        break
                running = frame(target()) and running
                flip()
                if view is not None:
                    view_frame(view_target())
                    view.flip()
                if pace:
                    pace.tick(60)
        else:
            run(frame, on_event, fps=fps)
        print("main loop finished", flush=True)
        if view is not None:
            close_view()

    if use_gpu:
        with bk.gpu.Window((W, H), "brightkiln editor (GPU)", follow=True) as win:
            game.fit_window(win.canvas.get_size(), win.get_scale())
            loop(win.events, win.flip, lambda: win.canvas, win.run, 0 if opts.fps is None else opts.fps)
    else:
        bk.display.set_mode((W, H), "brightkiln editor", follow=True)
        win = bk.display
        game.fit_window(bk.display.get_surface().get_size(), bk.display.get_scale())
        loop(bk.event.get, bk.display.flip, bk.display.get_surface, bk.display.run, 60 if opts.fps is None else opts.fps)
        bk.display.quit()
    print("window closed", flush=True)
    e = game.current()
    print(f"entities: {len(game.world)}, objects: {len(game.objects())}, selected: {game.name(e) if e else None}, "
          f"layout: {game.layout_index + 1}", flush=True)
    game.close()
    pads.close()
    print(stats.summary())


if __name__ == "__main__":
    main()
