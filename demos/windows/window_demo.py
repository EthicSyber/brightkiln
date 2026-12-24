"""Window demo: everything a window can do, from one panel that reflows as the window changes.

    python3 demos/windows/window_demo.py              # software window, callback loop
    python3 demos/windows/window_demo.py --poll       # game-style polling loop instead
    python3 demos/windows/window_demo.py --gpu        # GPU window (either loop)
    python3 demos/windows/window_demo.py --second     # open the second window from the start
    python3 demos/windows/window_demo.py --tour       # a scripted run through every mode, vsync, window and cursor

Keys: F11 toggles borderless fullscreen; Shift+F11 exclusive fullscreen at the video mode picked in the list; M
toggles maximized; W goes back to windowed, and so does Esc (Esc in a window that is already windowed quits); F
toggles whether the surface follows the window's size; V cycles the vsync modes the GPU window offers; N opens or
closes a second window, which shows its own id, size and events; C cycles a forced cursor shape (after the last one,
"auto" gives the cursor back to the UI). Tab moves the keyboard focus to the video-mode list, where the arrows move
and Enter or a click picks a mode. Drag files from your file manager onto either window: the drop area lists the
last 8 hover, drop and cancel events with their window, index and full path. On a pad: Start toggles borderless,
the right face button goes back, the top one opens the second window and the left one cycles the cursor.
`--frames N` quits after N frames, `--log-stalls` prints any long pause between frames, and `--tour-frames N` sets
how many frames each step of `--tour` lasts (60 by default; a step that changes the window mode or following also
waits until the window reports the change and has stopped resizing for 1 s, asking again after 2 s and going on
after 5 s); `--no-exclusive` leaves exclusive fullscreen out of the tour. `--out FOLDER` opens no window: a made-up one
does what the demo asks while window_demo.txt plays, a script of keys, clicks, drops and resizes, and pictures and a log
are written.

How it is built (see the tutorial's "Windows and the display" chapter):

- The window's surface follows its size (`follow=True`) in screen pixels, so it is sharp on a high-DPI screen:
  `fit_window` gives the UI the surface's size as its viewport and the window's scale factor as its scale, after
  opening and on every `VIDEORESIZE`. With following off (F) the surface keeps its size and is scaled to the window,
  so the UI keeps its viewport.
- The `Game` never touches the window. Each frame `main` hands it a `WindowInfo` (mode, sizes, scale, follow, vsync,
  monitors, video modes) and applies the requests it queued: ``("mode", WINDOWED | BORDERLESS | MAXIMIZED)``,
  ``("exclusive", VideoMode)``, ``("follow", bool)``, ``("vsync", mode)`` and ``("second", bool)``. So the tests drive
  it with made-up events and check its requests without a window.
- The video modes are a list view (`add_list` with a `RowSource`); the picked one starts as the monitor's own size at
  its highest refresh rate, so exclusive fullscreen does not change the screen's resolution unless you pick another.
- The cursor grid has one cell per cursor shape, each with `set_widget_cursor`, so hovering a cell shows its shape;
  the window's cursor is `Game.cursor()` every frame: the UI's (`Ui.cursor`), unless C forced one.
- Keys go to the UI first (`handle_event`), then to the actions; Shift+F11 is a chord (`key shift+f11`), so it does
  not also fire plain F11.
- The second window is a `bk.Window` (or a `gpu.Window` sharing the main one's GPU context) drawn with plain drawing
  calls. In the callback loop it joins the running loop through `set_on_frame`; when polling, `main` reads its
  `events()` and flips it after the main window.
- The monitor and video-mode lists are slow to ask for on some systems, so `main` reads them only at the start,
  after it changed the window, and when the window's monitor changes, never once per frame or per resize.
- Everything is on a fixed 1/60 s step driven by the actions; `--tour` is a list of steps run every N frames, each
  waiting for the window to report the change it asked for (mode changes can take a moment, such as a fullscreen
  animation).
"""
import copy
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]
import brightkiln as bk
import demo_common as demo
from brightkiln import actions
from brightkiln import gamepad as gp
from brightkiln import gpu
from brightkiln import ui

W, H = 980, 700
MIN_SIZE = (820, 660)  # everything still fits at scale 1
SECOND_W, SECOND_H = 420, 300
STEP = 1 / 60
DROPS_KEPT = 8
EVENTS_KEPT = 8
TOUR_FRAMES = 60
# A tour step that changes the window waits in seconds of real time, not frames (a window being animated can run at
# thousands of frames a second): until the window reports the change, the library says no mode change is under way
# (is_mode_changing: a change asked for during another is held until the window settles) and the window has not
# resized for TOUR_SETTLE s. It goes on with a note after TOUR_WAIT s.
TOUR_SETTLE = 1.0
TOUR_WAIT = 5.0

DEFAULTS = """\
button borderless = key f11, pad start
button exclusive = key shift+f11
button maximize = key m
button windowed = key w
button back = key escape, pad east
button follow = key f
button vsync = key v
button second = key n, pad north
button cursor = key c, pad west
"""

MODE_NAMES = {bk.WINDOWED: "windowed", bk.BORDERLESS: "borderless", bk.MAXIMIZED: "maximized",
              bk.EXCLUSIVE: "exclusive"}
VSYNC_NAMES = {gpu.VSYNC_FIFO: "FIFO", gpu.VSYNC_MAILBOX: "MAILBOX", gpu.VSYNC_IMMEDIATE: "IMMEDIATE"}
CURSOR_NAMES = ["ARROW", "TEXT", "HAND", "CROSSHAIR", "WAIT", "RESIZE_EW", "RESIZE_NS", "RESIZE_NWSE", "RESIZE_NESW",
                "MOVE", "NOT_ALLOWED", "GRAB", "GRABBING"]
CURSORS = [getattr(bk, "CURSOR_" + n) for n in CURSOR_NAMES]
DROP_KINDS = {bk.DROPHOVER: "hover", bk.DROPFILE: "drop", bk.DROPCANCEL: "cancel"}

BG = (22, 25, 36)
CELL = ((40, 46, 66), (86, 96, 130), (225, 230, 245))
CELL_HOT = ((60, 70, 100), (150, 170, 220), (255, 255, 255))
BOX = ((30, 34, 50), (70, 80, 110), (220, 225, 240))
TITLE = (255, 200, 80)


class WindowInfo:
    """What `main` reads from a window for the Game: `mode` (a `WINDOWED`... constant), `changing` (a mode change is
    still under way: `is_mode_changing`), `window_size` (logical
    pixels), `surface_size` (surface pixels), `scale`, `follow`, `vsync` and `vsync_modes` (None and [] for a software
    window), `monitors` (a list of `bk.Monitor`), `monitor` (the number of the window's, or None) and `modes` (its
    video modes, a list of `bk.VideoMode`)."""

    __slots__ = ("mode", "window_size", "surface_size", "scale", "follow", "vsync", "vsync_modes", "monitors",
                 "monitor", "modes", "changing")

    def __init__(self, mode=bk.WINDOWED, window_size=(W, H), surface_size=(W, H), scale=1.0, follow=True, vsync=None,
                 vsync_modes=(), monitors=(), monitor=None, modes=(), changing=False):
        self.mode, self.window_size, self.surface_size, self.scale = mode, window_size, surface_size, scale
        self.follow, self.vsync, self.vsync_modes = follow, vsync, list(vsync_modes)
        self.monitors, self.monitor, self.modes = list(monitors), monitor, list(modes)
        self.changing = changing


def read_info(win, target_size, monitors=None, monitor=None, modes=None):
    """A `WindowInfo` for an open window (display or a gpu.Window). The monitor and mode lists are slow to ask for,
    so they can be passed in from an earlier read."""
    scale = win.get_scale()
    ww, wh = win.get_window_size()
    is_gpu = hasattr(win, "get_vsync")
    if monitors is None:
        monitors, monitor = win.get_monitors(), win.get_current_monitor()
        modes = win.list_modes()
    return WindowInfo(win.get_window_mode(), (demo.half_up(ww / scale), demo.half_up(wh / scale)), target_size, scale,
                      win.get_follow(), win.get_vsync() if is_gpu else None, win.get_vsync_modes() if is_gpu else [],
                      monitors, monitor, modes, win.is_mode_changing())


def default_mode(modes, monitor):
    """The index of the mode to pick first: the monitor's own size at the highest refresh rate (the list is sorted
    largest first, then highest refresh), else the first one; None if there are none."""
    if not modes:
        return None
    if monitor is not None:
        for i, m in enumerate(modes):
            if m.size == monitor.size:
                return i
    return 0


def rate_text(millihertz):
    return f"{millihertz / 1000:.2f} Hz" if millihertz else "rate unknown"


def mode_text(m):
    return f"{m.size[0]} x {m.size[1]}  {rate_text(m.refresh_millihertz)}  {m.bit_depth}-bit"


def short_path(path, n=44):
    """The end of a long path (the file name matters most), for a label."""
    return path if len(path) <= n else "..." + path[-(n - 3):]


class Modes(ui.RowSource):
    """The video-mode list's rows: the current monitor's modes."""

    def __init__(self, game):
        self.game = game

    def count(self, parent):
        return 0 if parent is not None else len(self.game.info.modes)

    def row(self, parent, index, row):
        row.cell(mode_text(self.game.info.modes[index]))


class Game:
    """Everything but the window: the panel, the actions and what the demo asks of the window. Tests drive it with
    made-up events, `set_info` and `step`, and read the requests it queues."""

    def __init__(self, tour=False, tour_frames=TOUR_FRAMES, exclusive=True):
        self.ctl = actions.Actions(DEFAULTS)
        self.ui = u = ui.Ui(W, H)
        self.running, self.log, self.said_lines, self.requests = True, [], [], []
        self.acc, self.ticks, self.frames = 0.0, 0, 0
        self.info, self.base_scale = WindowInfo(), 1.0
        self.picked = None  # index into info.modes
        self.forced = bk.CURSOR_AUTO  # a forced cursor shape, or AUTO for the UI's
        self.drops = []  # (kind name, window, index, path), newest last
        self.second_wanted, self.second_id, self.second_size, self.second_events = False, 0, None, []
        self.tour = self.tour_steps(exclusive) if tour else None
        self.tour_frames, self.tour_at, self.tour_next = max(1, tour_frames), 0, max(1, tour_frames)
        self.tour_wait = None  # (what it waits for, a test of the WindowInfo, start)
        self.clock = 0.0  # seconds of real time stepped so far
        self.last_resize = 0.0  # the clock at the main window's latest VIDEORESIZE
        self.font = bk.Font.builtin()

        main = u.add_row(u.root)
        u.set_size(main, ui.Size.fill(), ui.Size.fill())
        u.set_padding(main, 12)
        u.set_gap(main, 12)

        # Left: the window's state, the drop area and the keys.
        left = u.add_column(main)
        u.set_size(left, ui.Size.fill(), ui.Size.fill())
        u.set_gap(left, 6)
        self.title = u.add_label(left, "Window")
        grid = u.add_grid(left, [ui.FIT, ui.Size.fill()])
        u.set_gap(grid, 4)
        self.status = {}
        for name in ("Mode", "Window", "Surface", "Scale", "Follow", "Vsync", "Monitors", "Monitor", "Screen",
                     "Second", "Cursor"):
            u.add_label(grid, name)
            self.status[name] = u.add_label(grid, "")
        self.drop_title = u.add_label(left, "Drops (drag files onto either window)")
        self.drop_box = u.add_column(left)
        u.set_size(self.drop_box, ui.Size.fill(), ui.FIT)
        u.set_padding(self.drop_box, 6)
        u.set_gap(self.drop_box, 2)
        self.drop_lines = [u.add_label(self.drop_box, "") for _ in range(DROPS_KEPT)]
        spacer = u.add_column(left)
        u.set_size(spacer, ui.FIT, ui.Size.fill())
        self.hint_lines = [u.add_label(left, "F11 borderless   Shift+F11 exclusive   M maximized   W windowed"),
                           u.add_label(left, "F follow   V vsync   N second window   C cursor   Esc back / quit")]
        self.said = u.add_label(left, "")

        # Right: the video modes and the cursor grid.
        self.side = side = u.add_column(main)
        u.set_size(side, 300, ui.Size.fill())
        u.set_padding(side, 10)
        u.set_gap(side, 6)
        self.modes_title = u.add_label(side, "Video modes")
        self.list = u.add_list(side)
        u.set_size(self.list, ui.Size.fill(), ui.Size.fill())
        self.source = Modes(self)
        u.set_view_source(self.list, self.source)
        self.picked_label = u.add_label(side, "")
        self.cursor_title = u.add_label(side, "Cursors (hover a cell)")
        cells = u.add_grid(side, [ui.Size.fill(), ui.Size.fill(), ui.Size.fill()])
        u.set_gap(cells, 4)
        self.cells = []
        for shape, name in zip(CURSORS, CURSOR_NAMES):
            cell = u.add_column(cells)
            u.set_size(cell, ui.Size.fill(), ui.FIT)
            u.set_padding(cell, (4, 3))
            u.set_widget_cursor(cell, shape)  # hovering the cell (or its label) shows this shape
            self.cells.append((cell, u.add_label(cell, name.lower())))
        self.apply_look()
        self.show_status()

    # ---- what main calls

    def set_info(self, info):
        """The window's state now (from `read_info`). A new mode list keeps the pick if the same mode is in it."""
        old = self.info.modes[self.picked] if self.picked is not None and self.picked < len(self.info.modes) else None
        changed = info.modes != self.info.modes
        self.info = info
        if changed:
            self.ui.view_invalidate(self.list)
            self.picked = info.modes.index(old) if old in info.modes else default_mode(info.modes, self.monitor())
            if self.picked is not None:
                self.ui.set_selection(self.list, [self.picked])
        self.show_status()

    def fit_window(self, size, scale):
        """Fit the UI to a following surface of `size` pixels on a window with scale factor `scale`."""
        self.ui.viewport = size
        self.base_scale = scale
        self.ui.scale = scale

    def take_requests(self):
        """The window changes asked for since the last call, oldest first, as (name, value) tuples."""
        out, self.requests = self.requests, []
        return out

    def cursor(self):
        """The mouse cursor shape to show now: the forced one, else the one the UI asks for."""
        return self.ui.cursor() if self.forced == bk.CURSOR_AUTO else self.forced

    def second_cursor(self):
        """The second window's cursor: the forced one, else an arrow."""
        return bk.CURSOR_ARROW if self.forced == bk.CURSOR_AUTO else self.forced

    def close(self):
        self.ctl.close()
        self.ui.close()

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)
        del self.log[:-4]
        self.said_lines.append(line)
        self.ui.set_text(self.said, line[:70])

    # ---- the look

    def apply_look(self):
        u = self.ui
        title = u.style(self.title)
        title.text_px = 24
        title.normal.text = TITLE + (255,)
        u.set_style(self.title, title)
        for label in (self.drop_title, self.modes_title, self.cursor_title):
            s = u.style(label)
            s.normal.text = TITLE + (255,)
            u.set_style(label, s)
        for box in (self.side, self.drop_box):
            s = u.style(box)
            s.normal = s.hovered = s.pressed = ui.StateColors(*BOX)
            s.border_width = 1
            u.set_style(box, s)
        for label in (*self.drop_lines, *self.hint_lines, *(lab for _, lab in self.cells)):
            s = u.style(label)
            s.text_px = 13
            u.set_style(label, s)
        self.show_cells()

    def show_cells(self):
        """The cell of the forced cursor is lit."""
        u = self.ui
        for (cell, _), shape in zip(self.cells, CURSORS):
            s = u.style(cell)
            s.normal = s.hovered = s.pressed = ui.StateColors(*(CELL_HOT if shape == self.forced else CELL))
            s.border_width = 1
            u.set_style(cell, s)

    def monitor(self):
        i = self.info
        return i.monitors[i.monitor] if i.monitor is not None and i.monitor < len(i.monitors) else None

    def status_lines(self):
        """The status rows as (name, text) pairs."""
        i, m = self.info, self.monitor()
        mode = MODE_NAMES.get(i.mode, str(i.mode))
        if i.vsync is None:
            vsync = "set by the system (software window)"
        else:
            offered = ", ".join(VSYNC_NAMES.get(v, str(v)) for v in i.vsync_modes)
            vsync = f"{VSYNC_NAMES.get(i.vsync, i.vsync)} (offers {offered})"
        if m is None:
            mon, screen = "unknown", ""
        else:
            mon = f"{i.monitor}: {m.name or 'unnamed'}"
            screen = (f"{m.size[0]} x {m.size[1]} at {m.position[0]}, {m.position[1]}, "
                      f"{m.refresh_millihertz / 1000:.0f} Hz, scale {m.scale:g}")
        second = f"open, id {self.second_id}" if self.second_id else ("opening" if self.second_wanted else "closed")
        if self.forced == bk.CURSOR_AUTO:
            cursor = f"auto (the UI's: {CURSOR_NAMES[self.ui.cursor()].lower()})"
        else:
            cursor = f"forced: {CURSOR_NAMES[self.forced].lower()}"
        return [("Mode", mode), ("Window", f"{i.window_size[0]} x {i.window_size[1]} (logical)"),
                ("Surface", f"{i.surface_size[0]} x {i.surface_size[1]} px"), ("Scale", f"{i.scale:g}"),
                ("Follow", "on" if i.follow else "off (scaled to the window)"), ("Vsync", vsync),
                ("Monitors", str(len(i.monitors))), ("Monitor", mon), ("Screen", screen), ("Second", second), ("Cursor", cursor)]

    def show_status(self):
        u = self.ui
        for name, text in self.status_lines():
            u.set_text(self.status[name], text[:40])
        for label, d in zip(self.drop_lines, list(reversed(self.drops)) + [None] * DROPS_KEPT):
            u.set_text(label, "" if d is None else self.drop_text(d))
        if self.picked is None:
            u.set_text(self.picked_label, "picked: none (no video modes)")
        else:
            m = self.info.modes[self.picked]
            u.set_text(self.picked_label, f"picked: {m.size[0]} x {m.size[1]} at {rate_text(m.refresh_millihertz)}")

    @staticmethod
    def drop_text(d):
        kind, window, index, path = d
        if kind == "cancel":
            return f"window {window}: cancel"
        return f"window {window}: {kind} #{index}  {short_path(path)}"

    # ---- input

    def note_drop(self, e):
        kind = DROP_KINDS[e.type]
        self.drops.append((kind, e.window or 0, e.index if kind != "cancel" else None, e.path or ""))
        del self.drops[:-DROPS_KEPT]
        self.say(self.drop_text(self.drops[-1]) if kind == "cancel" else f"window {e.window or 0}: {kind} #{e.index} "
                 f"{e.path}")

    def handle(self, e):
        """A main-window event: to the UI first, then (if the UI did not consume it) to the actions. Returns False to
        stop."""
        if e.type == bk.QUIT:
            self.say("close requested (the window's close button)")
            self.running = False
            return False
        if e.type in DROP_KINDS:
            self.note_drop(e)
            return self.running
        if e.type == bk.VIDEORESIZE:
            self.last_resize = self.clock
            # A following surface's new size; a fixed one keeps its size (VIDEORESIZE then gives the window's).
            self.fit_window(e.size if self.info.follow else self.ui.viewport, e.scale or self.base_scale)
        used = self.ui.handle_event(e)
        if not used or e.type in (bk.KEYUP, bk.MOUSEBUTTONUP):  # releases always reach the actions
            self.ctl.handle(e)
        return self.running

    def handle_second(self, e):
        """A second-window event: logged, drops listed. Returns False when it asks to close."""
        if e.type in DROP_KINDS:
            self.note_drop(e)
        if e.type != bk.MOUSEMOTION or not self.second_events or not self.second_events[-1].startswith("motion"):
            self.second_events.append(self.event_text(e))
        else:
            self.second_events[-1] = self.event_text(e)  # one line for a run of motion
        del self.second_events[:-EVENTS_KEPT]
        if e.type == bk.QUIT:
            self.set_second(False)
            return False
        if e.type == bk.KEYDOWN and e.key == bk.K_ESCAPE:
            self.set_second(False)
            return False
        return True

    @staticmethod
    def event_text(e):
        name = {bk.KEYDOWN: "key down", bk.KEYUP: "key up", bk.MOUSEMOTION: "motion", bk.MOUSEBUTTONDOWN: "button down",
                bk.MOUSEBUTTONUP: "button up", bk.MOUSEWHEEL: "wheel", bk.VIDEORESIZE: "resized",
                bk.MOUSEENTER: "mouse enter", bk.MOUSELEAVE: "mouse leave", bk.FOCUSGAINED: "focus gained",
                bk.FOCUSLOST: "focus lost", bk.TEXTINPUT: "text", bk.QUIT: "close", bk.DROPFILE: "drop",
                bk.DROPHOVER: "hover", bk.DROPCANCEL: "drop cancel"}.get(e.type, f"event {e.type}")
        if e.type in (bk.KEYDOWN, bk.KEYUP):
            return f"{name} {bk.key.name(e.key)}"
        if e.type == bk.VIDEORESIZE:
            return f"{name} {e.size[0]} x {e.size[1]} px, scale {e.scale:g}"
        if e.type == bk.TEXTINPUT:
            return f"{name} {demo.quoted(e.text)}"
        if e.type in (bk.DROPFILE, bk.DROPHOVER):
            return f"{name} #{e.index} {os.path.basename(e.path or '')}"
        if e.pos is not None:
            return f"{name} at {e.pos[0]}, {e.pos[1]}"
        return name

    # ---- the requests

    def set_mode(self, mode):
        self.requests.append(("mode", mode))
        self.say(f"mode: {MODE_NAMES[mode]}")

    def toggle_mode(self, mode):
        self.set_mode(bk.WINDOWED if self.info.mode == mode else mode)

    def exclusive(self):
        if self.info.mode == bk.EXCLUSIVE:
            self.set_mode(bk.WINDOWED)
        elif self.picked is None:
            self.say("exclusive fullscreen: this monitor lists no video modes")
        else:
            m = self.info.modes[self.picked]
            self.requests.append(("exclusive", m))
            self.say("mode: exclusive at " + mode_text(m))

    def back(self):
        if self.info.mode != bk.WINDOWED:
            self.set_mode(bk.WINDOWED)
        else:
            self.say("Esc pressed")
            self.running = False

    def set_follow(self, on):
        self.requests.append(("follow", on))
        self.say("follow: " + ("on" if on else "off"))

    def next_vsync(self):
        offered = self.info.vsync_modes
        if self.info.vsync is None or not offered:
            self.say("vsync: a software window has no vsync control")
            return
        i = offered.index(self.info.vsync) if self.info.vsync in offered else -1
        v = offered[(i + 1) % len(offered)]
        self.requests.append(("vsync", v))
        self.say(f"vsync: {VSYNC_NAMES.get(v, v)}")

    def set_second(self, on):
        if on != self.second_wanted:
            self.second_wanted = on
            self.requests.append(("second", on))
        if not on:
            self.second_id, self.second_size = 0, None

    def next_cursor(self):
        """Force the next shape; after the last one, AUTO gives the cursor back to the UI."""
        if self.forced == bk.CURSOR_AUTO:
            self.forced = CURSORS[0]
        elif self.forced == CURSORS[-1]:
            self.forced = bk.CURSOR_AUTO
        else:
            self.forced = CURSORS[CURSORS.index(self.forced) + 1]
        self.show_cells()
        self.say("cursor: " + ("auto" if self.forced == bk.CURSOR_AUTO else CURSOR_NAMES[self.forced].lower()))

    def pick(self, index):
        if index is not None and 0 <= index < len(self.info.modes):
            self.picked = index
            self.say("picked " + mode_text(self.info.modes[index]))

    # ---- the frame

    def step(self, dt, pads=None):
        """Read this frame's input, then advance by `dt` seconds in whole 1/60 s ticks."""
        for e in pads.update() if pads else ():
            self.ctl.handle(e)
        self.ctl.update()
        c, u = self.ctl, self.ui
        if c.pressed("exclusive"):
            self.exclusive()
        if c.pressed("borderless"):
            self.toggle_mode(bk.BORDERLESS)
        if c.pressed("maximize"):
            self.toggle_mode(bk.MAXIMIZED)
        if c.pressed("windowed"):
            self.set_mode(bk.WINDOWED)
        if c.pressed("back"):
            self.back()
        if c.pressed("follow"):
            self.set_follow(not self.info.follow)
        if c.pressed("vsync"):
            self.next_vsync()
        if c.pressed("second"):
            self.set_second(not self.second_wanted)
            self.say("second window: " + ("open" if self.second_wanted else "closed"))
        if c.pressed("cursor"):
            self.next_cursor()
        while (ev := u.poll()) is not None:
            if ev.kind == "back":  # Esc while the list has the focus: the UI took it
                self.back()
            elif ev.widget == self.list and ev.kind == "changed":
                keys = u.selection(self.list)
                if keys:
                    self.pick(keys[0])
            elif ev.widget == self.list and ev.kind == "submitted":
                self.pick(u.view_cursor(self.list))
        self.acc = min(self.acc + dt, 0.25)
        while self.acc >= STEP - 1e-9:
            self.acc -= STEP
            self.ticks += 1
        self.frames += 1
        self.clock += dt
        if self.tour is not None:
            self.tour_step()
        self.show_status()

    # ---- the tour

    def tour_steps(self, exclusive=True):
        """The scripted run: (what it does, a function) pairs, one every `tour_frames` frames. A function may return
        a test of the `WindowInfo`: the tour then waits (see `TOUR_SETTLE`) until the window passes it."""
        def mode(m):
            def go():
                self.set_mode(m)
                return lambda i: i.mode == m
            return go

        def exclusive_step():
            if self.info.mode == bk.EXCLUSIVE:
                return None
            asked = len(self.requests)
            self.exclusive()
            return (lambda i: i.mode == bk.EXCLUSIVE) if len(self.requests) > asked else None

        def follow(on):
            def go():
                self.set_follow(on)
                return lambda i: i.follow == on
            return go

        steps = [("borderless", mode(bk.BORDERLESS)), ("maximized", mode(bk.MAXIMIZED))]
        if exclusive:
            steps.append(("exclusive", exclusive_step))
        steps += [("windowed", mode(bk.WINDOWED)), ("follow off", follow(False)), ("follow on", follow(True))]
        steps += [(f"vsync {i + 1}", self.next_vsync) for i in range(3)]
        steps.append(("second window", lambda: self.set_second(True)))
        steps += [(f"cursor {i + 1}", self.next_cursor) for i in range(len(CURSORS) + 1)]
        steps.append(("second window closed", lambda: self.set_second(False)))
        steps.append(("windowed", mode(bk.WINDOWED)))
        return steps

    def tour_step(self):
        if self.tour_wait is not None:
            name, test, since = self.tour_wait
            waited = self.clock - since
            done = test(self.info) and not self.info.changing
            if done and self.clock - max(since, self.last_resize) >= TOUR_SETTLE:
                print(f"tour: {name} reached after {waited:.1f} s", flush=True)
            elif waited >= TOUR_WAIT:
                print(f"tour: {name} not reported after {TOUR_WAIT:g} s (mode: "
                      f"{MODE_NAMES.get(self.info.mode, self.info.mode)}); going on", flush=True)
            else:
                return
            self.tour_wait = None
            self.tour_next = self.frames + self.tour_frames
            return
        if self.frames < self.tour_next:
            return
        if self.tour_at < len(self.tour):
            name, fn = self.tour[self.tour_at]
            self.tour_at += 1
            print(f"tour: {name}", flush=True)
            test = fn()
            if callable(test):
                self.tour_wait = (name, test, self.clock)
            else:
                self.tour_next = self.frames + self.tour_frames
        else:
            self.say("tour done")
            self.running = False

    # ---- drawing

    def draw(self, target):
        """Draw a frame on a Surface (software) or a gpu.Canvas (GPU)."""
        size = target.get_size()
        if size != self.ui.viewport:
            self.ui.viewport = size  # a fixed surface keeps its size whatever the window does
        bk.draw.rect(target, BG, (0, 0, *size))
        if isinstance(target, bk.Surface):
            self.ui.draw(target)
        else:
            self.ui.draw_canvas(target)

    def draw_second(self, target, scale=1.0):
        """Draw the second window on a Surface or a gpu.Canvas: its id, size and its last events."""
        w, h = size = target.get_size()
        self.second_size = size
        k = max(scale, 1.0)
        bk.draw.rect(target, (18, 30, 40), (0, 0, w, h))
        bk.draw.rect(target, (80, 140, 170), (0, 0, w, h), max(1, int(2 * k)))
        f, x, y, px = self.font, int(14 * k), int(12 * k), int(16 * k)
        f.draw(target, f"second window, id {self.second_id}", (x, y), int(22 * k), TITLE)
        y += int(32 * k)
        f.draw(target, f"window {demo.half_up(w / scale)} x {demo.half_up(h / scale)} (logical)", (x, y), px, (220, 230, 240))
        y += int(22 * k)
        f.draw(target, f"surface {w} x {h} px, scale {scale:g}", (x, y), px, (220, 230, 240))
        y += int(26 * k)
        f.draw(target, "events (Esc or the close button closes it):", (x, y), px, (160, 200, 220))
        for line in self.second_events:
            y += int(20 * k)
            f.draw(target, line[:48], (x, y), int(14 * k), (220, 230, 240))


class Scripted:
    """The Game with a made-up window that does what it asks at once: what window_demo.txt plays."""

    def __init__(self, golden):
        self.golden, self.game, self.next_id = golden, Game(), 2
        self.monitor = bk.Monitor("made-up screen", (0, 0), (1920, 1080), 120000, 1.0)
        modes = [bk.VideoMode((2560, 1440), 32, 60000), bk.VideoMode((1920, 1080), 32, 120000),
                 bk.VideoMode((1920, 1080), 32, 59940), bk.VideoMode((1280, 720), 24, 0)]
        self.info = WindowInfo(monitors=[self.monitor], monitor=0, modes=modes)
        self.game.set_info(copy.copy(self.info))

    @property
    def said(self):
        return self.game.said_lines

    def handle(self, e):
        if e.type == bk.VIDEORESIZE:
            self.info.window_size, self.info.scale = e.window_size, e.scale
            if self.info.follow:
                self.info.surface_size = e.size
        return self.game.handle(e)

    def step(self, dt):
        self.game.step(dt)
        self.obey()

    def obey(self):
        """Does what the game asked of the window, and logs it."""
        info, game = self.info, self.game
        for name, value in game.take_requests():
            if name == "mode":
                info.mode, shown = value, MODE_NAMES[value]
            elif name == "exclusive":
                info.mode, shown = bk.EXCLUSIVE, mode_text(value)
            elif name == "follow":
                info.follow, shown = value, "on" if value else "off"
            elif name == "vsync":
                info.vsync, shown = value, VSYNC_NAMES[value]
            else:
                shown = "open" if value else "closed"
                game.second_id = self.next_id if value else 0
                self.next_id += value
            game.said_lines.append(f"asked: {name} {shown}")
        game.set_info(copy.copy(info))  # (the game compares it with the one before)

    def state(self):
        rows = "; ".join(f"{name}: {text}" for name, text in self.game.status_lines())
        return f"{rows}; picked {self.game.ui.text(self.game.picked_label)}; running: {'yes' if self.game.running else 'no'}"

    def draw(self, target):
        self.game.draw(target)

    def word(self, word, rest):
        """The script's own words: `drop KIND WINDOW INDEX PATH` (KIND: hover, drop or cancel), `vsync MODE...` (a GPU
        window's: the first is on, all are offered), `modes none`, `second EVENT ...` (key NAME, motion X Y, resize W H
        SCALE, text TEXT or close) and `second-shot NAME W H SCALE`."""
        game, args = self.game, rest.split(" ")
        if word == "drop":
            kind = {"hover": bk.DROPHOVER, "drop": bk.DROPFILE, "cancel": bk.DROPCANCEL}[args[0]]
            path = None if args[0] == "cancel" else " ".join(args[3:])
            e = bk.Event(kind, window=int(args[1]), index=int(args[2]), path=path)
            game.handle(e) if e.window == 1 else game.handle_second(e)
        elif word == "vsync":
            by_name = {n: v for v, n in VSYNC_NAMES.items()}
            self.info.vsync, self.info.vsync_modes = by_name[args[0]], [by_name[a] for a in args]
        elif word == "modes":
            self.info.modes = []
        elif word == "second":
            what = args[0]
            if what == "key":
                code = next(c for c, n in bk.KEY_NAMES.items() if n == " ".join(args[1:]))
                e = bk.Event(bk.KEYDOWN, key=code, window=2, mods=0)
            elif what == "motion":
                e = bk.Event(bk.MOUSEMOTION, pos=(int(args[1]), int(args[2])), window=2)
            elif what == "resize":
                e = bk.Event(bk.VIDEORESIZE, size=(int(args[1]), int(args[2])), scale=float(args[3]), window=2)
            elif what == "text":
                e = bk.Event(bk.TEXTINPUT, text=" ".join(args[1:]), window=2)
            else:
                e = bk.Event(bk.QUIT, window=2)
            go_on = game.handle_second(e)
            game.said_lines.append(f"second: {game.second_events[-1]}, stays open: {'yes' if go_on else 'no'}")
        elif word == "second-shot":
            surface = bk.Surface((int(args[1]), int(args[2])))
            game.draw_second(surface, float(args[3]))
            self.golden.shot(args[0], surface)
        else:
            raise ValueError(f"the script has a word this demo does not know: {word}")
        self.obey()


def main():
    argv = sys.argv[1:]
    opts, use_gpu = demo.Options(argv), "--gpu" in argv
    if opts.out:
        golden = demo.Golden(opts.out)
        scripted = Scripted(golden)
        demo.play(golden, demo.read_text(demo.beside(__file__, "window_demo.txt")), scripted, (W, H))
        scripted.game.close()
        golden.close()
        return
    tour_frames = int(argv[argv.index("--tour-frames") + 1]) if "--tour-frames" in argv else TOUR_FRAMES
    stats = demo.Stats(opts.log_stalls)
    pads = gp.Gamepads()
    game = Game(tour="--tour" in argv, tour_frames=tour_frames, exclusive="--no-exclusive" not in argv)
    print(f"actions: {', '.join(game.ctl.names())}", flush=True)
    if game.tour is not None:
        print(f"tour: {len(game.tour)} steps of {game.tour_frames} frames", flush=True)
    game.set_second("--second" in argv)

    win = second = None  # the main window (display or a gpu.Window) and the second window, while open
    lists = {"stale": True, "monitors": None, "monitor": None, "modes": None}  # read again only when stale
    target_of = (lambda w: w.canvas) if use_gpu else (lambda w: w.get_surface())

    def refresh():
        """Hand the Game the window's state. The monitor and mode lists can be slow to read (tens of milliseconds
        on some systems), so they are read again only after a change the demo made, or when the window is on
        another monitor (checked twice a second)."""
        if not lists["stale"] and stats.frames % 30 == 0 and win.get_current_monitor() != lists["monitor"]:
            lists["stale"] = True
        if lists["stale"]:
            lists["monitors"], lists["monitor"] = win.get_monitors(), win.get_current_monitor()
            lists["modes"], lists["stale"] = win.list_modes(lists["monitor"] or 0), False
        game.set_info(read_info(win, target_of(win).get_size(), lists["monitors"], lists["monitor"], lists["modes"]))

    def second_frame(target):
        game.draw_second(target, second.get_scale())
        second.set_cursor(game.second_cursor())
        return True

    def open_second():
        nonlocal second
        if use_gpu:  # shares the main window's GPU context; with polling it must not wait for vsync a second time
            second = gpu.Window((SECOND_W, SECOND_H), "brightkiln window demo: second (GPU)", follow=True,
                                vsync=gpu.VSYNC_IMMEDIATE if opts.poll else gpu.VSYNC_FIFO)
        else:
            second = bk.Window((SECOND_W, SECOND_H), "brightkiln window demo: second", follow=True)
        game.second_id = second.id
        if not opts.poll:
            second.set_on_frame(second_frame)  # joins the running loop
        print(f"second window opened (id {second.id})", flush=True)

    def close_second():
        nonlocal second
        second.close()
        second = None
        game.second_id = 0
        print("second window closed", flush=True)

    def apply(requests):
        for name, value in requests:
            try:
                if name == "mode":
                    win.set_window_mode(value)
                elif name == "exclusive":
                    win.set_window_mode(bk.EXCLUSIVE, game.info.monitor, value)
                elif name == "follow":
                    win.set_follow(value)
                elif name == "vsync":
                    win.set_vsync(value)
                elif name == "second":
                    if value and second is None:
                        open_second()
                    elif not value and second is not None:
                        close_second()
            except (ValueError, RuntimeError, OSError) as err:
                game.say(f"{name}: {err}")
            if name in ("mode", "exclusive"):
                lists["stale"] = True

    def on_event(e):
        if second is not None and e.window == second.id:
            if not game.handle_second(e):
                close_second()
            return game.running
        return game.handle(e)

    def frame(target):
        game.step(stats.tick(), pads)
        game.said_lines.clear()
        apply(game.take_requests())
        refresh()
        win.set_cursor(game.cursor())  # after input, so it is the cursor for where the pointer is now
        game.draw(target_of(win))  # the target itself: following may have been switched on or off just now
        if game.tour is not None:
            return game.running
        return game.running and (opts.frames is None or stats.frames < opts.frames)

    def loop(events, flip, target, run, fps):
        print("loop:", "polling" if opts.poll else "callbacks (run)", flush=True)
        refresh()
        i = game.info
        print(f"monitors: {len(i.monitors)}, video modes: {len(i.modes)}, scale: {i.scale:g}", flush=True)
        apply(game.take_requests())
        if opts.poll:
            running, pace = True, (None if use_gpu else bk.Clock())
            while running:
                for e in events():
                    running = on_event(e) and running
                for e in second.events() if second is not None else ():
                    if not game.handle_second(e):
                        close_second()
                        break
                running = frame(target()) and running
                flip()
                if second is not None:
                    second_frame(target_of(second))
                    second.flip()
                if pace:
                    pace.tick(60)
        else:
            run(frame, on_event, fps=fps)
        print("main loop finished", flush=True)
        if second is not None:
            close_second()

    if use_gpu:
        with bk.gpu.Window((W, H), "brightkiln window demo (GPU)", follow=True, min_size=MIN_SIZE) as win:
            game.fit_window(win.canvas.get_size(), win.get_scale())
            loop(win.events, win.flip, lambda: win.canvas, win.run, 0 if opts.fps is None else opts.fps)
    else:
        bk.display.set_mode((W, H), "brightkiln window demo", follow=True, min_size=MIN_SIZE)
        win = bk.display
        game.fit_window(bk.display.get_surface().get_size(), bk.display.get_scale())
        loop(bk.event.get, bk.display.flip, bk.display.get_surface, bk.display.run,
             60 if opts.fps is None else opts.fps)
        bk.display.quit()
    print("window closed", flush=True)
    i = game.info
    print(f"mode: {MODE_NAMES.get(i.mode, i.mode)}, follow: {'on' if i.follow else 'off'}, drops: {len(game.drops)}, "
          f"cursor: {'auto' if game.forced == bk.CURSOR_AUTO else CURSOR_NAMES[game.forced].lower()}", flush=True)
    game.close()
    pads.close()
    print(stats.summary())


if __name__ == "__main__":
    main()
