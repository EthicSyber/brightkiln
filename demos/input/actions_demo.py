"""Input actions demo: a little game read only through named actions, and a controls screen to rebind them.

    python3 demos/input/actions_demo.py                  # software window, callback loop
    python3 demos/input/actions_demo.py --poll           # game-style polling loop instead
    python3 demos/input/actions_demo.py --gpu            # GPU window (either loop)
    python3 demos/input/actions_demo.py --virtual        # also a virtual pad that plays by itself
    python3 demos/input/actions_demo.py --bindings FILE  # where the controls screen saves and loads (default: your home)

Fly the ship to the gems with the arrows, WASD, the left stick or the d-pad; dash with Space, the left mouse button or
the bottom face button; hold Left Shift or the left trigger to go slowly. Tab or the pad's Menu/Start button opens the
controls screen: pick a row and press what you want to bind (an axis takes a stick, a trigger or two keys/buttons, one
for each way); Backspace or the left face button clears a row. A clash with another action asks whether to move the
input, keep both or cancel. The screen also saves the bindings to a file, loads them back and resets the defaults;
Ctrl+S and Ctrl+O (Cmd on a Mac) save and load too, chords that do not also move the ship down with S.
Keyboard, mouse (click a row) and pads all work. Esc quits from the game. `--frames N` quits after N frames;
`--log-stalls` prints any long pause between frames; `--out FOLDER` opens no window: it plays actions_demo.txt, a script of
keys, clicks and pad buttons, and writes pictures and a log.

The game never looks at a key code or a pad button: everything goes through `brightkiln.actions`, so a rebinding is
seen everywhere at once. The controls screen is built from `brightkiln.ui` widgets: its focus is the selection,
moved by the menu actions through `Ui.handle_actions` (so keys and pads work alike), and only its mouse clicks use the
pointer position. This is a one-player game,
so its actions read every pad; for two players, give each their own `Actions` limited to their pad (`Actions.pad`),
as tutorial section 12 shows.
"""
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]
import brightkiln as bk
import demo_common as demo
from brightkiln import actions
from brightkiln import gamepad as gp
from brightkiln import particles, ui

W, H = 900, 600
BG, PANEL, EDGE, TEXT, DIM, HOT, GOLD = (14, 16, 26), (28, 32, 48), (70, 80, 110), (235, 235, 245), (140, 150, 180), (250, 190, 70), (255, 220, 90)

DEFAULTS = """\
# The game: these are what the controls screen rebinds.
axis move_x (deadzone 0.15) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
axis move_y (deadzone 0.15) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down
button dash = key space, mouse left, pad south
button slow = key lshift, pad trigger_left
# Fixed: quitting and the controls screen. These may share inputs with the game, as menus usually do.
button quit = key escape
button controls = key tab, pad start
button ui_up = key up, key w, pad dpad_up, pad left_y-
button ui_down = key down, key s, pad dpad_down, pad left_y+
button ui_left = key left, pad dpad_left, pad left_x-
button ui_right = key right, pad dpad_right, pad left_x+
button ui_select = key return, key space, pad south
button ui_back = key escape, pad east
button ui_clear = key backspace, key delete, pad west
button ui_save = key ctrl+s, key super+s
button ui_load = key ctrl+o, key super+o
"""
REBINDABLE = ("move_x", "move_y", "dash", "slow")
MENU = REBINDABLE + ("save", "load", "reset", "back")
LISTEN_SECONDS = 6.0
ROW0, ROWH, PX = 120, 34, 60
ITEM_TEXT = {"save": "Save to file", "load": "Load from file", "reset": "Reset to defaults", "back": "Back to the game"}
NAV = ui.UiNav("ui_up", "ui_down", "ui_left", "ui_right", "ui_select", "ui_back")


def default_path():
    return os.path.join(os.path.expanduser("~"), ".brightkiln_actions_demo.txt")


def overlaps(a, b):
    """Do two bindings read any input in common? Asked of a scratch set of actions, the way `conflicts` sees it."""
    with actions.Actions() as scratch:
        scratch.add_axis("x")
        scratch.bind("x", a)
        return bool(scratch.conflicts(b))


def is_pad_axis(binding):
    return binding.startswith("pad ") and binding[4:].rstrip("+-") in gp.AXIS_NAMES


class Controls:
    """The controls screen, built from `brightkiln.ui` widgets: a button per rebindable action with a label showing its
    bindings, then save, load, reset and back. The focus is the selection: the menu actions move it through
    `Ui.handle_actions` (keys and pads alike), and a click on a button picks it too."""

    def __init__(self, game):
        self.game, self.ctl = game, game.ctl
        self.mode, self.prompt = "browse", ""
        self.wait, self.parts, self.pending = 0.0, [], None
        self.ui = u = ui.Ui(W, H)
        panel = u.add_anchor_box(u.root)
        u.set_size(panel, W - 2 * PX + 40, H - 100)
        u.set_anchor(panel, "top_left", (PX - 20, 50))
        look = u.style(panel)
        look.normal = ui.StateColors(PANEL, EDGE)
        look.border_width = 1
        u.set_style(panel, look)
        self.title = self.text(u.root, (PX, 60), 22, GOLD)
        self.nav = self.text(u.root, (PX, 92), 14, DIM)
        rows = u.add_column(u.root)
        u.set_anchor(rows, "top_left", (PX - 8, ROW0))
        u.set_gap(rows, 4)
        self.buttons, self.shown = [], []
        for item in MENU:
            row = u.add_row(rows)
            u.set_size(row, ui.FIT, ROWH - 4)  # a row every ROWH pixels, as the mouse test expects
            u.set_gap(row, 16)
            u.set_align(row, "center")
            name = f"{item} ({self.ctl.kind(item)})" if item in REBINDABLE else ITEM_TEXT[item]
            b = u.add_button(row, name)
            u.set_size(b, 200, ui.Size.fill())
            self.buttons.append(b)
            self.shown.append(self.text(row, None, 15, DIM) if item in REBINDABLE else None)
        self.prompt_label = self.text(u.root, (PX, ROW0 + len(MENU) * ROWH + 10), 14, GOLD)
        self.normal_button = u.style(self.buttons[0])
        self.hot_button = u.style(self.buttons[0])
        self.hot_button.normal = ui.StateColors((90, 60, 20), HOT, TEXT)
        u.focus(self.buttons[0])
        self.sel, self.modal = 0, None
        self.refresh()

    def text(self, parent, pos, px, colour):
        """A label with its own text size and colour, pinned at `pos` in an anchor box (None inside a row)."""
        label = self.ui.add_label(parent, "")
        if pos is not None:
            self.ui.set_anchor(label, "top_left", pos)
        look = self.ui.style(label)
        look.text_px, look.normal.text = px, colour + (255,)
        self.ui.set_style(label, look)
        return label

    def set_text(self, label, text):
        if self.ui.text(label) != text:
            self.ui.set_text(label, text)

    def close(self):
        self.ctl.cancel_listen()
        self.ui.close()
        self.game.menu = None
        self.game.say("controls screen closed")

    def pointer(self, e):
        """A mouse event from the window. Picking needs the screen in its browse mode; releases always go through, so
        a press is never left held."""
        if e.type in (bk.MOUSEBUTTONUP, bk.MOUSELEAVE, bk.FOCUSLOST) or (self.mode == "browse" and e.type in (
                bk.MOUSEMOTION, bk.MOUSEBUTTONDOWN)):
            self.ui.handle_event(e)

    def step(self, dt):
        c = self.ctl
        if self.mode == "listen":
            heard = c.take_listened()
            self.wait -= dt
            if heard == "key escape" or (heard is None and self.wait <= 0):
                c.cancel_listen()
                self.mode, self.prompt = "browse", ""
                self.game.say("not rebound" if heard else "not rebound: nothing was pressed")
            elif heard is not None:
                self.heard(heard)
        elif self.mode == "confirm":
            if c.pressed("ui_select"):
                self.resolve(True)
            elif c.pressed("ui_clear"):
                self.resolve(False)
            elif c.pressed("ui_back"):
                self.mode, self.prompt, self.pending = "browse", "", None
                self.game.say("not rebound")
        else:
            self.browse()
        if self.game.menu is self:
            self.refresh()

    def browse(self):
        c, u = self.ctl, self.ui
        before = u.focused
        u.handle_actions(c, NAV)  # up and down move the focus, ui_select clicks, ui_back queues "back"
        first, last = self.buttons[0], self.buttons[-1]
        if c.pressed("ui_up") and before == first == u.focused:
            u.focus(last)  # wrap around, as the list used to
        elif c.pressed("ui_down") and before == last == u.focused:
            u.focus(first)
        if u.focused in self.buttons:
            self.sel = self.buttons.index(u.focused)
        while (ev := u.poll()) is not None:
            if ev.kind == "clicked" and ev.widget in self.buttons:
                self.sel = self.buttons.index(ev.widget)
                self.activate()
                return
            if ev.kind == "back":
                self.close()
                return
        if c.pressed("controls"):
            self.close()
        elif c.pressed("ui_clear") and MENU[self.sel] in REBINDABLE:
            c.clear_bindings(MENU[self.sel])
            self.game.say(f"{MENU[self.sel]}: cleared")
        elif c.pressed("ui_save"):
            self.activate("save")
        elif c.pressed("ui_load"):
            self.activate("load")

    def refresh(self):
        """Bring the widgets up to date: binding labels, the prompt, and while listening or asking, the picked row
        shown hot and the others disabled."""
        u, kind = self.ui, self.game.pad_kind
        if u.focused is None:
            u.focus(self.buttons[self.sel])  # a click on empty space keeps the selection
        self.set_text(self.title, f"controls   (pad labels: {kind})")
        nav = f"{self.label_of('ui_select')} choose   {self.label_of('ui_clear')} clear   {self.label_of('ui_back')} back"
        self.set_text(self.nav, nav)
        for i, item in enumerate(MENU):
            if self.shown[i] is not None:
                self.set_text(self.shown[i], (",  ".join(self.ctl.labels(item, kind)) or "(nothing)")[:70])
                look = u.style(self.shown[i])
                colour = HOT + (255,) if i == self.sel else DIM + (255,)
                if look.normal.text != colour:
                    look.normal.text = colour
                    u.set_style(self.shown[i], look)
        modal = self.sel if self.mode != "browse" else None
        if modal != self.modal:
            for i, b in enumerate(self.buttons):
                u.set_enabled(b, modal is None or i == modal)
                u.set_style(b, self.hot_button if i == modal else self.normal_button)
            self.modal = modal
        left = f"   ({math.ceil(self.wait)} s, Esc cancels)" if self.mode == "listen" else ""
        self.set_text(self.prompt_label, (self.prompt + left)[:120] if self.prompt else "")

    def activate(self, item=None):
        item, g = item or MENU[self.sel], self.game
        if item in REBINDABLE:
            self.parts = []
            self.listen(item)
        elif item == "save":
            try:
                with open(g.path, "w", encoding="utf-8") as f:
                    f.write(self.ctl.save())
                g.say(f"saved to {g.shown_path}")
            except OSError as e:
                g.say(f"could not save: {e}")
        elif item == "load":
            try:
                with open(g.path, encoding="utf-8") as f:
                    self.ctl.load(f.read())  # all or nothing: a bad file changes nothing
                g.say(f"loaded {g.shown_path}")
            except (OSError, ValueError) as e:
                g.say(f"could not load: {e}")
        elif item == "reset":
            self.ctl.load(DEFAULTS)
            g.say("bindings reset to the defaults")
        else:
            self.close()

    def listen(self, action):
        self.ctl.listen(action)  # suits the action: an axis action hears a stick as the whole axis
        self.mode, self.wait = "listen", LISTEN_SECONDS
        if self.ctl.kind(action) == "button":
            self.prompt = f"{action}: press a key, mouse button or pad button, or push a stick or trigger"
        elif not self.parts:
            self.prompt = f"{action}: move a stick or trigger, or press the key or button for the minus way (left/up)"
        else:
            self.prompt = f"{action}: now the key or button for the plus way (right/down)"

    def heard(self, binding):
        action = MENU[self.sel]
        if self.ctl.kind(action) == "axis" and not is_pad_axis(binding):
            if binding.startswith("mouse"):
                self.mode, self.prompt = "browse", ""
                self.game.say(f"{action}: a mouse button cannot steer; use keys, pad buttons, a stick or a trigger")
                return
            if binding.startswith("key ") and "+" in binding:
                self.mode, self.prompt = "browse", ""
                self.game.say(f"{action}: a chord ({actions.label(binding)}) cannot be one way of an axis")
                return
            self.parts.append(binding)
            if len(self.parts) == 1:
                self.listen(action)
                return
            (k1, n1), (k2, n2) = (p.split(" ", 1) for p in self.parts)
            if k1 != k2:
                self.mode, self.prompt = "browse", ""
                self.game.say(f"{action}: the two ways must be two keys or two pad buttons")
                return
            binding = f"{'keys' if k1 == 'key' else 'pads'} {n1} {n2}"
        self.mode, self.prompt = "browse", ""
        clashes = [n for n in self.ctl.conflicts(binding) if n in REBINDABLE and n != action]
        if clashes:
            self.pending = (action, binding, clashes)
            self.mode = "confirm"
            self.prompt = (f"{actions.label(binding, self.game.pad_kind)} is already used by {', '.join(clashes)}.   "
                           f"{self.label_of('ui_select')}: move it to {action}   {self.label_of('ui_clear')}: keep both   "
                           f"{self.label_of('ui_back')}: cancel")
            self.game.say(f"clash: {binding} is used by {', '.join(clashes)}")
            return
        self.bind(action, binding)

    def label_of(self, action):
        """The action's first binding, and its first pad binding too, as the player sees them ("Return / A")."""
        bindings = self.ctl.bindings(action)
        shown = bindings[:1] + [b for b in bindings[1:] if b.startswith("pad")][:1]
        return " / ".join(actions.label(b, self.game.pad_kind) for b in shown) or action

    def bind(self, action, binding):
        try:
            self.ctl.bind(action, binding)
            self.game.say(f"{action}: added {binding}")
        except ValueError as e:
            self.game.say(f"{action}: {e}")

    def resolve(self, move):
        action, binding, clashes = self.pending
        self.mode, self.prompt, self.pending = "browse", "", None
        if move:
            for other in clashes:
                for b in self.ctl.bindings(other):
                    if overlaps(b, binding):
                        self.ctl.unbind(other, b)
                        self.game.say(f"{other}: removed {b}")
        self.bind(action, binding)

    def draw(self, target, font):
        """The UI draws itself on a Surface or a gpu.Canvas."""
        if isinstance(target, bk.Surface):
            self.ui.draw(target)
        else:
            self.ui.draw_canvas(target)


class Game:
    """Everything but the window: actions, pads, the game and the controls screen. Tests drive it with made-up
    events and virtual pads."""

    def __init__(self, pads, path=None, seed=1):
        self.pads, self.path = pads, path or default_path()
        self.shown_path = self.path
        self.ctl = actions.Actions(DEFAULTS)
        self.menu, self.running, self.log, self.said = None, True, [], []
        self.pad_kind, self.vpad, self.font = "unknown", None, bk.Font.builtin()
        self.rng = particles.Rng(seed)
        self.x, self.y, self.face, self.dash, self.cool, self.score = W / 2, H / 2, (1.0, 0.0), 0.0, 0.0, 0
        self.gems = [self.new_gem() for _ in range(5)]

    def new_gem(self):
        return (40 + self.rng.below(W - 80), 80 + self.rng.below(H - 120))

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)
        del self.log[:-4]
        self.said.append(line)

    def handle(self, e):
        """A window event: to the actions (they ignore what they do not use). Returns False to stop."""
        if e.type == bk.QUIT:
            self.say("close requested (the window's close button)")
            self.running = False
        self.ctl.handle(e)
        if self.menu:
            self.menu.pointer(e)  # its buttons click on release, after the actions saw the press: not heard
        return self.running

    def step(self, dt):
        for e in self.pads.update():
            self.ctl.handle(e)
            if e.type in (gp.ADDED, gp.REMOVED):
                self.say(f"{e!r}  {self.pads.info(e.pad) or ''}")
        connected = self.pads.pads()
        self.pad_kind = self.pads.info(connected[0]).kind if connected else "unknown"
        self.ctl.update()  # once a frame, after the frame's events
        if self.menu:
            self.menu.step(dt)
            return
        c = self.ctl
        if c.pressed("quit"):
            self.say("quit pressed")
            self.running = False
        if c.pressed("controls"):
            self.menu = Controls(self)
            self.say("controls screen opened")
            return
        vx, vy = c.vector("move_x", "move_y")
        if vx or vy:
            self.face = (vx, vy)
        self.cool = max(0.0, self.cool - dt)
        if c.pressed("dash") and self.cool == 0:
            self.dash, self.cool = 0.15, 0.5
        self.dash = max(0.0, self.dash - dt)
        speed = 280 * (0.35 if c.down("slow") else 1.0)
        if self.dash:
            n = demo.length(*self.face) or 1.0
            vx, vy, speed = self.face[0] / n, self.face[1] / n, 1100
        self.x = min(max(self.x + vx * speed * dt, 16), W - 16)
        self.y = min(max(self.y + vy * speed * dt, 60), H - 16)
        for i, (gx, gy) in enumerate(self.gems):
            if demo.length(gx - self.x, gy - self.y) < 26:
                self.gems[i] = self.new_gem()
                self.score += 1

    def state(self):
        rows = "; ".join(f"{n}: {', '.join(self.ctl.bindings(n)) or 'none'}" for n in REBINDABLE)
        return f"at {self.x:.3f}, {self.y:.3f}, gems {self.score}, pad {self.pad_kind}; {rows}"

    def word(self, word, rest):
        """The script's own word, `pad`: `pad add KIND NAME`, `pad stick X Y` (the left one) and `pad tap BUTTON`."""
        what, _, rest = rest.partition(" ")
        if (word, what) == ("pad", "add"):
            kind, _, name = rest.partition(" ")
            self.vpad = self.pads.add_virtual(name, kind)
        elif (word, what) == ("pad", "stick"):
            x, y = rest.split()
            self.vpad.set_stick("left", float(x), float(y))
        elif (word, what) == ("pad", "tap"):
            for down in (True, False):
                self.vpad.set_button(gp.BUTTON_NAMES.index(rest), down)
                self.step(1 / 60)
        else:
            raise ValueError(f"the script has a word this demo does not know: {word} {what}")

    def draw(self, target, font=None):
        font = font or self.font
        target.fill(BG)
        for gx, gy in self.gems:
            bk.draw.polygon(target, (90, 220, 200), [(gx, gy - 10), (gx + 8, gy), (gx, gy + 10), (gx - 8, gy)])
        fx, fy = self.face
        n = demo.length(fx, fy) or 1.0
        fx, fy = fx / n, fy / n
        x, y = int(self.x), int(self.y)
        colour = (255, 255, 255) if self.dash else (240, 170, 60)
        bk.draw.polygon(target, colour, [(int(x + fx * 18), int(y + fy * 18)), (int(x - fx * 12 - fy * 11), int(y - fy * 12 + fx * 11)),
                                         (int(x - fx * 12 + fy * 11), int(y - fy * 12 - fx * 11))])
        lab = lambda a: " / ".join(self.ctl.labels(a, self.pad_kind)[:3]) or "(unbound)"  # noqa: E731
        font.draw(target, f"gems {self.score}   dash: {lab('dash')}   slow: {lab('slow')}   controls: {lab('controls')}",
                  (14, 12), 16, GOLD)
        font.draw(target, f"move: {lab('move_x')}  and  {lab('move_y')}"[:110], (14, 34), 13, DIM)
        if self.menu:
            self.menu.draw(target, font)
        for i, line in enumerate(self.log):
            font.draw(target, line[:120], (14, H - 76 + i * 17), 13, (190, 200, 230))


class Bot:
    """A virtual pad that plays by itself: the left stick in slow circles and a dash now and then."""

    def __init__(self, pads):
        self.pad = pads.add_virtual("virtual demo pad", "xbox")
        self.t = 0.0

    def step(self, dt):
        self.t += dt
        self.pad.set_stick("left", math.cos(self.t * 0.9), math.sin(self.t * 1.3))
        self.pad.set_button(gp.BUTTON_SOUTH, int(self.t * 2) % 5 == 0)


def main():
    argv = sys.argv[1:]
    opts, use_gpu = demo.Options(argv), "--gpu" in argv
    path = argv[argv.index("--bindings") + 1] if "--bindings" in argv else None
    if opts.out:
        golden = demo.Golden(opts.out)
        with gp.Gamepads(virtual_only=True) as pads:
            game = Game(pads, golden.path("controls.txt"))
            game.shown_path = "controls.txt"
            demo.play(golden, demo.read_text(demo.beside(__file__, "actions_demo.txt")), game, (W, H))
            game.ctl.close()
        golden.close()
        return
    font = bk.Font.builtin()
    stats = demo.Stats(opts.log_stalls)
    pads = gp.Gamepads()
    game = Game(pads, path)
    bot = Bot(pads) if "--virtual" in argv else None
    print(f"actions: {', '.join(game.ctl.names())}", flush=True)
    print(f"bindings file: {game.path}", flush=True)

    def frame(target):
        dt = stats.tick()
        if bot:
            bot.step(dt)
        game.step(dt)
        game.said.clear()
        game.draw(target, font)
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
        with bk.gpu.Window((W, H), "brightkiln actions (GPU)") as win:
            loop(win.events, win.flip, lambda: win.canvas, win.run, 0 if opts.fps is None else opts.fps)
    else:
        bk.display.set_mode((W, H), "brightkiln actions")
        loop(bk.event.get, bk.display.flip, bk.display.get_surface, bk.display.run, 60 if opts.fps is None else opts.fps)
        bk.display.quit()
    print("window closed", flush=True)
    game.ctl.close()
    pads.close()
    print(f"gems collected: {game.score}")
    print(stats.summary())


if __name__ == "__main__":
    main()
