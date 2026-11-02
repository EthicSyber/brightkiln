"""Editor demo: a small level editor built from brightkiln.ui's tool panels, all drawn by brightkiln itself.

    python3 python/editor_demo.py              # software window, callback loop
    python3 python/editor_demo.py --poll       # game-style polling loop instead
    python3 python/editor_demo.py --gpu        # GPU window (either loop)

A dock holds five panels: an outliner (a tree of the level's objects by group), the game (a viewport showing the
level), an objects table (sortable by a click on a header), notes (a text area with undo and the clipboard) and the
properties of the selected object (an inspector, inside an immediate-style panel). Pick an object in the tree, the table or the game (a
click on it); the selection follows everywhere. The arrows, WASD or the left stick move the selected object while the
game has the focus (or nothing does); N or the bottom face button picks the next one. Drag tab headers to rearrange the
panels (onto a stack, beside one, or out into a floating window); F2 (or the top face button) switches between the two
built-in layouts, F3 (or the left face button) floats the notes. Tab moves the focus through the panels; Esc goes back
to the game, and quits from there. `--frames N` quits after N frames; `--log-stalls` prints any long pause.

How it is built (see the tutorial's UI chapter):

- The root holds a column: the dock (`add_dock`, filling the window) over a status line. The panels are named dock
  panels (`add_dock_panel`); their arrangement comes from layout text (`set_dock_layout_text`), which is also what F2
  switches between, so a saved layout is just a string.
- The outliner and the table are views over the same objects through two small `RowSource` classes: they hand out only
  the rows shown, and `view_invalidate` refreshes them after an edit. Object rows are keyed by the object's id, so the
  selection survives sorting and renaming; a ``"sorted"`` event re-sorts the table's rows.
- The properties panel is immediate style: `properties` describes it as code every frame (``with im.tabs():`` and
  ``with im.tab("Object") as shown:`` pages, a ``with im.split(...)`` and a ``with im.scroll()`` log); the dock stays
  retained around it. The "Object" page holds a property inspector (`add_inspector`, a retained widget added inside
  the immediate column, so it stays) over `ObjectProps`, a `PropertySource` reading the selected object: edits change
  the object, and `inspector_refresh` reads it again when it changes elsewhere (moved, selected, reset).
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

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import brightkiln as bk
import demo_common as demo
from brightkiln import actions
from brightkiln import gamepad as gp
from brightkiln import gpu
from brightkiln import ui

W, H = 1100, 700
STEP = 1 / 60
WORLD_W, WORLD_H = 480.0, 320.0
BG, FLOOR, GRID = (14, 16, 24), (34, 40, 56), (44, 52, 72)
GROUPS = ("Lights", "Props", "Enemies")
GROUP_COLORS = {"Lights": (250, 220, 120), "Props": (170, 130, 90), "Enemies": (220, 90, 110)}
COLUMNS = ("Name", "Group", "X", "Y")

DEFAULTS = """\
axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x
axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y
button next = key n, pad south
button layout = key f2, pad north
button float = key f3, pad west
button quit = key escape
"""

LAYOUTS = (
    """brightkiln dock 1
split horizontal
  1 tabs *outliner
  3 split vertical
    2 tabs *game
    1 tabs *objects notes
  1.2 tabs *props
""",
    """brightkiln dock 1
split horizontal
  1 tabs *outliner objects notes
  4 tabs *game
float 700 60 320 380
  tabs *props
""",
)


class Obj:
    """One object of the level."""

    def __init__(self, oid, name, group, x, y, size):
        self.oid, self.name, self.group, self.x, self.y, self.size = oid, name, group, x, y, size
        self.visible, self.bob = True, group == "Enemies"
        self.color = GROUP_COLORS[group] + (255,)

    @property
    def key(self):
        return 1000 + self.oid


def level():
    rows = [("sun", "Lights", 60, 50, 16), ("lamp", "Lights", 380, 70, 10), ("crate", "Props", 140, 230, 14),
            ("barrel", "Props", 200, 250, 11), ("rock", "Props", 330, 240, 18), ("bat", "Enemies", 260, 110, 9),
            ("slime", "Enemies", 100, 150, 12), ("ghost", "Enemies", 410, 180, 13)]
    return [Obj(i, *r) for i, r in enumerate(rows)]


class ObjectProps(ui.PropertySource):
    """The inspector's rows: the selected object's properties, in two groups. Edits change the object."""

    def __init__(self, game):
        self.game = game

    def count(self):
        return 0 if self.game.current() is None else 10

    def property(self, index):
        o, P = self.game.current(), ui.PropValue
        return (
            ui.Property(1, "Object", P.group()),
            ui.Property(2, "Name", P.text(o.name), depth=1),
            ui.Property(3, "Id", P.text(str(o.oid)), depth=1, read_only=True),
            ui.Property(4, "Group", P.choice(GROUPS.index(o.group), GROUPS), depth=1),
            ui.Property(5, "Colour", P.color(o.color), depth=1),
            ui.Property(6, "Visible", P.bool(o.visible), depth=1),
            ui.Property(7, "Place", P.group()),
            ui.Property(8, "X", P.number(o.x, 0, WORLD_W), depth=1),
            ui.Property(9, "Y", P.number(o.y, 0, WORLD_H), depth=1),
            ui.Property(10, "Size", P.number(o.size, 4, 40, 1), depth=1),
        )[index]

    def set(self, key, value):
        o, v = self.game.current(), value.value
        if o is None:
            return False
        if key == 2:
            if not v.strip():
                return False  # refused: the input goes back to the name
            o.name = v.strip()
        elif key == 4:
            if o.color == GROUP_COLORS[o.group] + (255,):  # an unchanged colour follows the group
                o.color = GROUP_COLORS[GROUPS[v]] + (255,)
            o.group = GROUPS[v]
        elif key == 5:
            o.color = tuple(v)
        elif key == 6:
            o.visible = v
        elif key == 8:
            o.x = v
        elif key == 9:
            o.y = v
        elif key == 10:
            o.size = v
        else:
            return False
        return True


class Outline(ui.RowSource):
    """The tree: groups at the top (keys 1..3), their objects under them (key 1000 + id)."""

    def __init__(self, game):
        self.game = game

    def members(self, g):
        return [o for o in self.game.objects if o.group == GROUPS[g]]

    def count(self, parent):
        return len(GROUPS) if parent is None else len(self.members(parent - 1))

    def row(self, parent, index, row):
        if parent is None:
            row.key, row.has_children = index + 1, True
            row.cell(f"{GROUPS[index]} ({len(self.members(index))})")
        else:
            o = self.members(parent - 1)[index]
            row.key, row.check = o.key, o.visible
            row.cell(o.name)

    def parent(self, key):
        return None if key < 1000 else GROUPS.index(self.game.by_key(key).group) + 1


class Table(ui.RowSource):
    """The table: every object, in the game's sort order, one cell per column."""

    def __init__(self, game):
        self.game = game

    def count(self, parent):
        return 0 if parent is not None else len(self.game.objects)

    def row(self, parent, index, row):
        o = self.game.sorted_objects()[index]
        row.key = o.key
        for c in (o.name, o.group, f"{o.x:.0f}", f"{o.y:.0f}"):
            row.cell(c)


class Game:
    """Everything but the window: the editor's UI, the actions and the level. Tests drive it with made-up events,
    virtual pads and `step`."""

    def __init__(self):
        self.ctl = actions.Actions(DEFAULTS)
        self.ui = u = ui.Ui(W, H)
        self.running, self.log, self.clicks = True, [], []
        self.acc, self.ticks = 0.0, 0
        self.objects = level()
        self.selected = None          # an object's id
        self.sort = (None, True)      # (column, ascending)
        self.layout_index = 0
        self.paused, self.grid_on, self.bob_speed, self.counts = False, True, 1.0, None
        self.scene = self.gpu_scene = self.scene_size = None
        self.insp = self.hiding = None  # the inspector (made by `properties`) and the jump before its slide-in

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
        u.set_view_source(self.tree, Outline(self))
        for g in range(len(GROUPS)):
            u.set_expanded(self.tree, g + 1, True)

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
        self.select(0)
        self.fit_target()

    # ---- the level

    def by_key(self, key):
        return self.objects[key - 1000]

    def current(self):
        return None if self.selected is None else self.objects[self.selected]

    def sorted_objects(self):
        col, up = self.sort
        if col is None:
            return list(self.objects)
        keys = (lambda o: o.name, lambda o: o.group, lambda o: o.x, lambda o: o.y)[col]
        return sorted(self.objects, key=lambda o: (keys(o), o.oid), reverse=not up)

    def select(self, oid):
        """Select an object (by id) everywhere: the tree, the table and the properties follow."""
        u = self.ui
        self.selected = oid
        key = self.objects[oid].key
        u.set_selection(self.tree, [key])
        u.set_view_cursor(self.tree, key)
        u.set_selection(self.table, [key])
        u.set_view_cursor(self.table, key)
        u.scroll_to_row(self.tree, key)
        u.scroll_to_row(self.table, key)
        if self.insp is not None:
            u.inspector_refresh(self.insp)
            # Jump out of sight (zero durations land on the next step); "anim_done" starts the slide back in.
            self.hiding = u.animate(self.insp, ui.Anim.opacity(0.0, 0.0))
            u.animate(self.insp, ui.Anim.offset(-24, 0, 0.0))
        self.say(f"selected {self.objects[oid].name}")

    def edited(self):
        """The objects changed: the views and the inspector read them again."""
        self.ui.view_invalidate(self.tree)
        self.ui.view_invalidate(self.table)
        if self.insp is not None:
            self.ui.inspector_refresh(self.insp)

    def position(self, o, t=None):
        """Where an object shows: enemies bob up and down."""
        t = self.ticks if t is None else t
        dy = math.sin(t * STEP * 2.0 * self.bob_speed + o.oid) * 6.0 if o.bob else 0.0
        return o.x, o.y + dy

    # ---- frames

    def close(self):
        self.ctl.close()
        self.ui.close()

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)
        del self.log[:-40]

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
            self.ui.viewport = e.size
        used = self.ui.handle_event(e)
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
            self.select(((self.selected or 0) + 1) % len(self.objects))
        if c.pressed("layout"):
            self.switch_layout()
        if c.pressed("float"):
            self.float_notes()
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
        o = self.current()
        name = o.name if o else "nothing"
        u.set_text(self.status, f"{name} selected   notes: {u.text_line_count(self.notes)} lines   "
                                f"F2: layout   F3: float the notes   N: next   Esc: back / quit")

    def tick(self, held):
        self.ui.step(STEP)
        if not self.paused:
            self.ticks += 1
        o = self.current()
        if o is not None and (held[0] or held[1]):
            o.x = min(max(o.x + held[0] * 2.0, 0.0), WORLD_W)
            o.y = min(max(o.y + held[1] * 2.0, 0.0), WORLD_H)
            self.ui.view_invalidate(self.table)
            self.ui.inspector_refresh(self.insp)

    def on_ui(self, ev):
        u, w, kind = self.ui, ev.widget, ev.kind
        if kind == "changed" and w in (self.tree, self.table):
            keys = [k for k in u.selection(w) if k >= 1000]
            if keys and keys[0] - 1000 != self.selected:
                self.select(keys[0] - 1000)
        elif kind == "toggled" and w == self.tree and ev.key >= 1000:
            o = self.by_key(ev.key)
            o.visible = not o.visible
            self.edited()
            self.say(f"{o.name} {'shown' if o.visible else 'hidden'}")
        elif kind == "sorted" and w == self.table:
            self.sort = (ev.column, ev.ascending)
            u.set_sort_indicator(self.table, ev.column, ascending=ev.ascending)
            u.view_invalidate(self.table)
            self.say(f"sorted by {COLUMNS[ev.column]} ({'up' if ev.ascending else 'down'})")
        elif kind == "edited" and w == self.insp:
            self.edited()
            self.say(f"{self.current().name} edited")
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
        k, ox, oy = self.fit(*self.scene_size)
        wx, wy = (p[0] - ox) / k, (p[1] - oy) / k
        best = None
        for o in self.objects:
            x, y = self.position(o)
            d = math.hypot(x - wx, y - wy)
            if o.visible and d <= o.size + 4 and (best is None or d < best[0]):
                best = (d, o.oid)
        if best is not None:
            self.select(best[1])

    def switch_layout(self):
        self.layout_index = (self.layout_index + 1) % len(LAYOUTS)
        self.ui.set_dock_layout_text(self.dock, LAYOUTS[self.layout_index])
        self.say(f"layout {self.layout_index + 1}")

    def float_notes(self):
        self.ui.dock_move(self.p_notes, ui.DockTarget.float((420, 300, 360, 240)))
        self.say("notes float")

    def properties(self):
        """Describe the properties panel from the selected object; runs every frame (after input, before drawing)."""
        im, u, o = self.imm, self.ui, self.current()
        changed = False
        with im:
            with im.tabs() as tabs:
                if im.created:
                    u.set_size(tabs, ui.Size.fill(), ui.Size.fill())
                with im.tab("Object"):
                    with im.column() as col:
                        if im.created:
                            u.set_size(col, ui.Size.fill(), ui.Size.fill())
                            u.set_padding(col, 6)
                            # A retained widget inside an immediate scope: the scope keeps what it did not make.
                            self.insp = u.add_inspector(col)
                            u.set_size(self.insp, ui.Size.fill(), ui.Size.fill())
                            u.set_inspector_name_width(self.insp, 84)
                            u.set_inspector_source(self.insp, ObjectProps(self))
                        if o is None:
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
                            if im.button("Reset the level"):
                                self.objects = level()
                                changed = True
                                self.say("level reset")
                        with im.scroll():
                            im.pane_weight(2)
                            # Counting is the "expensive" update: done only while the page shows (the label is
                            # still called when hidden, with the last text, so it stays).
                            if shown or self.counts is None:
                                n = {g: sum(1 for o in self.objects if o.group == g and o.visible) for g in GROUPS}
                                self.counts = "   ".join(f"{g}: {n[g]}" for g in GROUPS)
                            im.label(self.counts)
                            for i, line in enumerate(self.log[-12:]):
                                im.label(line, id=f"log{i}")
        if changed:
            self.edited()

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

    def paint_scene(self, target, w, h):
        """Draw the level on a Surface or a gpu.Canvas of w x h pixels; the calls are the same."""
        k, ox, oy = self.fit(w, h)

        def at(x, y):
            return (int(ox + x * k), int(oy + y * k))

        bk.draw.rect(target, BG, (0, 0, w, h))
        bk.draw.rect(target, FLOOR, (int(ox), int(oy), int(WORLD_W * k), int(WORLD_H * k)))
        if self.grid_on:
            for gx in range(0, int(WORLD_W) + 1, 40):
                bk.draw.line(target, GRID, at(gx, 0), at(gx, WORLD_H))
            for gy in range(0, int(WORLD_H) + 1, 40):
                bk.draw.line(target, GRID, at(0, gy), at(WORLD_W, gy))
        for o in self.objects:
            if not o.visible:
                continue
            c = at(*self.position(o))
            r = max(2, int(o.size * k))
            if o.group == "Props":
                bk.draw.rect(target, o.color, (c[0] - r, c[1] - r, 2 * r, 2 * r))
            else:
                bk.draw.circle(target, o.color, c, r)
            if o.oid == self.selected:
                bk.draw.circle(target, (255, 255, 255, 200), c, r + max(3, int(4 * k)), 2)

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
    stats = demo.Stats(opts.log_stalls)
    pads = gp.Gamepads()
    game = Game()
    print(f"actions: {', '.join(game.ctl.names())}", flush=True)
    print(f"panels: {', '.join(game.ui.dock_panel_name(p) for p in game.ui.dock_panels(game.dock))}", flush=True)

    def frame(target):
        game.step(stats.tick(), pads)
        game.draw(target)
        return game.running and (opts.frames is None or stats.frames < opts.frames)

    def loop(events, flip, target, run, fps):
        print("loop:", "polling" if opts.poll else "callbacks (run)", flush=True)
        if opts.poll:
            running, pace = True, (None if use_gpu else bk.Clock())
            while running:
                for e in events():
                    running = game.handle(e) and running
                running = frame(target()) and running
                flip()
                if pace:
                    pace.tick(60)
        else:
            run(frame, game.handle, fps=fps)
        print("main loop finished", flush=True)

    if use_gpu:
        with bk.gpu.Window((W, H), "brightkiln editor (GPU)") as win:
            loop(win.events, win.flip, lambda: win.canvas, win.run, 0 if opts.fps is None else opts.fps)
    else:
        bk.display.set_mode((W, H), "brightkiln editor")
        loop(bk.event.get, bk.display.flip, bk.display.get_surface, bk.display.run, 60 if opts.fps is None else opts.fps)
        bk.display.quit()
    print("window closed", flush=True)
    o = game.current()
    print(f"objects: {len(game.objects)}, selected: {o.name if o else None}, layout: {game.layout_index + 1}",
          flush=True)
    game.close()
    pads.close()
    print(stats.summary())


if __name__ == "__main__":
    main()
