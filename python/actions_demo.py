"""Input actions demo: a little game read only through named actions, and a controls screen to rebind them.

    python3 python/actions_demo.py                  # software window, callback loop
    python3 python/actions_demo.py --poll           # game-style polling loop instead
    python3 python/actions_demo.py --gpu            # GPU window (either loop)
    python3 python/actions_demo.py --virtual        # also a virtual pad that plays by itself
    python3 python/actions_demo.py --bindings FILE  # where the controls screen saves and loads (default: your home)

Fly the ship to the gems with the arrows, WASD, the left stick or the d-pad; dash with Space, the left mouse button or
the bottom face button; hold Left Shift or the left trigger to go slowly. Tab or the pad's Menu/Start button opens the
controls screen: pick a row and press what you want to bind (an axis takes a stick, a trigger or two keys/buttons, one
for each way); Backspace or the left face button clears a row. A clash with another action asks whether to move the
input, keep both or cancel. The screen also saves the bindings to a file, loads them back and resets the defaults;
Ctrl+S and Ctrl+O (Cmd on a Mac) save and load too, chords that do not also move the ship down with S.
Keyboard, mouse (click a row) and pads all work. Esc quits from the game. `--frames N` quits after N frames;
`--log-stalls` prints any long pause between frames.

The game never looks at a key code or a pad button: everything goes through `brightkiln.actions`, so a rebinding is
seen everywhere at once. Only the controls screen's mouse clicks use the pointer position. This is a one-player game,
so its actions read every pad; for two players, give each their own `Actions` limited to their pad (`Actions.pad`),
as tutorial section 12 shows.
"""
import math
import os
import random
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import brightkiln as bk
import demo_common as demo
from brightkiln import actions
from brightkiln import gamepad as gp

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
    """The controls screen: a row per rebindable action, then save, load, reset and back."""

    def __init__(self, game):
        self.game, self.ctl = game, game.ctl
        self.sel, self.mode, self.prompt = 0, "browse", ""
        self.wait, self.parts, self.pending = 0.0, [], None

    def close(self):
        self.ctl.cancel_listen()
        self.game.menu = None
        self.game.say("controls screen closed")

    def step(self, dt, clicks):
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
            return
        if self.mode == "confirm":
            if c.pressed("ui_select"):
                self.resolve(True)
            elif c.pressed("ui_clear"):
                self.resolve(False)
            elif c.pressed("ui_back"):
                self.mode, self.prompt, self.pending = "browse", "", None
                self.game.say("not rebound")
            return
        for x, y in clicks:
            row = (y - ROW0) // ROWH
            if PX <= x < W - PX and 0 <= row < len(MENU) and y >= ROW0:
                self.sel = row
                self.activate()
                return
        if c.pressed("ui_back") or c.pressed("controls"):
            self.close()
        elif c.pressed("ui_up"):
            self.sel = (self.sel - 1) % len(MENU)
        elif c.pressed("ui_down"):
            self.sel = (self.sel + 1) % len(MENU)
        elif c.pressed("ui_clear") and MENU[self.sel] in REBINDABLE:
            c.clear_bindings(MENU[self.sel])
            self.game.say(f"{MENU[self.sel]}: cleared")
        elif c.pressed("ui_select"):
            self.activate()
        elif c.pressed("ui_save"):
            self.activate("save")
        elif c.pressed("ui_load"):
            self.activate("load")

    def activate(self, item=None):
        item, g = item or MENU[self.sel], self.game
        if item in REBINDABLE:
            self.parts = []
            self.listen(item)
        elif item == "save":
            try:
                with open(g.path, "w", encoding="utf-8") as f:
                    f.write(self.ctl.save())
                g.say(f"saved to {g.path}")
            except OSError as e:
                g.say(f"could not save: {e}")
        elif item == "load":
            try:
                with open(g.path, encoding="utf-8") as f:
                    self.ctl.load(f.read())  # all or nothing: a bad file changes nothing
                g.say(f"loaded {g.path}")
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
        bk.draw.rect(target, PANEL, (PX - 20, 50, W - 2 * PX + 40, H - 100))
        bk.draw.rect(target, EDGE, (PX - 20, 50, W - 2 * PX + 40, H - 100), 1)
        kind = self.game.pad_kind
        font.draw(target, f"controls   (pad labels: {kind})", (PX, 64), 22, GOLD)
        nav = f"{self.label_of('ui_select')} choose   {self.label_of('ui_clear')} clear   {self.label_of('ui_back')} back"
        font.draw(target, nav, (PX, 92), 14, DIM)
        for i, item in enumerate(MENU):
            y = ROW0 + i * ROWH
            if i == self.sel:
                bk.draw.rect(target, (60, 52, 30) if self.mode == "browse" else (90, 60, 20), (PX - 8, y, W - 2 * PX + 16, ROWH - 4))
            if item in REBINDABLE:
                font.draw(target, f"{item} ({self.ctl.kind(item)})", (PX, y + 6), 17, TEXT)
                shown = ",  ".join(self.ctl.labels(item, kind)) or "(nothing)"
                font.draw(target, shown[:80], (PX + 190, y + 7), 15, HOT if i == self.sel else DIM)
            else:
                font.draw(target, {"save": "Save to file", "load": "Load from file", "reset": "Reset to defaults",
                                   "back": "Back to the game"}[item], (PX, y + 6), 17, TEXT)
        if self.prompt:
            left = f"   ({math.ceil(self.wait)} s, Esc cancels)" if self.mode == "listen" else ""
            font.draw(target, (self.prompt + left)[:120], (PX, ROW0 + len(MENU) * ROWH + 14), 14, GOLD)


class Game:
    """Everything but the window: actions, pads, the game and the controls screen. Tests drive it with made-up
    events and virtual pads."""

    def __init__(self, pads, path=None, seed=1):
        self.pads, self.path = pads, path or default_path()
        self.ctl = actions.Actions(DEFAULTS)
        self.menu, self.running, self.log, self.clicks = None, True, [], []
        self.pad_kind = "unknown"
        self.rng = random.Random(seed)
        self.x, self.y, self.face, self.dash, self.cool, self.score = W / 2, H / 2, (1.0, 0.0), 0.0, 0.0, 0
        self.gems = [self.new_gem() for _ in range(5)]

    def new_gem(self):
        return (self.rng.randrange(40, W - 40), self.rng.randrange(80, H - 40))

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)
        del self.log[:-4]

    def handle(self, e):
        """A window event: to the actions (they ignore what they do not use). Returns False to stop."""
        if e.type == bk.QUIT:
            self.say("close requested (the window's close button)")
            self.running = False
        self.ctl.handle(e)
        if e.type == bk.MOUSEBUTTONDOWN and e.button == 1 and self.menu:
            self.clicks.append(e.pos)  # after the actions saw it, so a click that starts listening is not heard
        return self.running

    def step(self, dt):
        for e in self.pads.update():
            self.ctl.handle(e)
            if e.type in (gp.ADDED, gp.REMOVED):
                self.say(f"{e!r}  {self.pads.info(e.pad) or ''}")
        connected = self.pads.pads()
        self.pad_kind = self.pads.info(connected[0]).kind if connected else "unknown"
        self.ctl.update()  # once a frame, after the frame's events
        clicks, self.clicks = self.clicks, []
        if self.menu:
            self.menu.step(dt, clicks)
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
            n = math.hypot(*self.face) or 1.0
            vx, vy, speed = self.face[0] / n, self.face[1] / n, 1100
        self.x = min(max(self.x + vx * speed * dt, 16), W - 16)
        self.y = min(max(self.y + vy * speed * dt, 60), H - 16)
        for i, (gx, gy) in enumerate(self.gems):
            if math.hypot(gx - self.x, gy - self.y) < 26:
                self.gems[i] = self.new_gem()
                self.score += 1

    def draw(self, target, font):
        target.fill(BG)
        for gx, gy in self.gems:
            bk.draw.polygon(target, (90, 220, 200), [(gx, gy - 10), (gx + 8, gy), (gx, gy + 10), (gx - 8, gy)])
        fx, fy = self.face
        n = math.hypot(fx, fy) or 1.0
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
    font = bk.Font(demo.FONT_PATH)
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
