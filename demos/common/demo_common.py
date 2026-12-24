"""What the demos with a window share (demo_common.rs and demo_common.h are the same for Rust and C).

The demos have two main loops so you can compare them:
  default   the callback loop, `run()`: the window system calls the demo, so drawing continues while the
            operating system is busy with the window (on macOS, while you hold or drag its edge);
  --poll    the game-style polling loop: `events()`, draw, `flip()`. On macOS this freezes while you hold the
            window, because the OS blocks the loop.

Other options: `--gpu` opens a GPU window; `--frames N` quits after N frames; `--log-stalls` prints any pause between
frames longer than 100 ms, so a freeze shows up as numbers instead of just looking like one; `--fps N` sets the callback
loop's frame rate (0 = as fast as the display allows; default 60 for the software window, 0 for the GPU window).

`--out FOLDER` opens no window: the demo plays its own script on a fixed step and writes what it drew (PNG files) and
what it did (`log.txt`) into the folder. The Rust, C and Python versions write the same files, byte for byte, which is
how the tests compare them; `Golden` does the writing, and `quoted` and `half_up` are the few things the three
languages would do differently.
"""
import math
import os
import time

import brightkiln as bk

W, H = 800, 600


class Options:
    def __init__(self, argv):
        self.poll = "--poll" in argv
        self.log_stalls = "--log-stalls" in argv
        self.frames = int(argv[argv.index("--frames") + 1]) if "--frames" in argv else None
        self.fps = int(argv[argv.index("--fps") + 1]) if "--fps" in argv else None
        self.out = argv[argv.index("--out") + 1] if "--out" in argv else None


class Golden:
    """The files of a run without a window (`--out FOLDER`): pictures, and log.txt's lines."""

    def __init__(self, folder):
        os.makedirs(folder, exist_ok=True)
        self.folder, self.lines = folder, []

    def path(self, name):
        return os.path.join(self.folder, name)

    def shot(self, name, surface):
        """Writes a Surface as `name`.png."""
        bk.image.save(surface, self.path(name + ".png"))

    def log(self, line):
        self.lines.append(line)

    def close(self):
        """Writes log.txt."""
        with open(self.path("log.txt"), "w", encoding="utf-8", newline="\n") as f:
            f.write("".join(line + "\n" for line in self.lines))


def quoted(text):
    """`text` in double quotes, with quotes, backslashes and control characters escaped."""
    names = {'"': '\\"', "\\": "\\\\", "\n": "\\n", "\r": "\\r", "\t": "\\t"}
    return '"' + "".join(names.get(c) or (f"\\x{ord(c):02x}" if ord(c) < 32 or ord(c) == 127 else c) for c in text) + '"'


def half_up(v):
    """The nearest whole number, halves up (`round` would take them to the even one)."""
    return math.floor(v + 0.5)


def length(x, y):
    """How far (x, y) is from the origin (`math.hypot` rounds in a way of its own)."""
    return math.sqrt(x * x + y * y)


class Stats:
    """Frame counter, live fps, window size, and (optionally) a log of stalls."""

    def __init__(self, log_stalls):
        self.log = log_stalls
        self.start = self.last = self.fps_t = time.perf_counter()
        self.frames = self.fps_n = self.resizes = 0
        self.fps, self.longest, self.size = 0.0, 0.0, (W, H)

    def tick(self):
        """Call once per frame; returns the (capped) seconds since the previous frame."""
        now = time.perf_counter()
        gap, self.last = now - self.last, now
        if self.frames:
            self.longest = max(self.longest, gap)
            if self.log and gap > 0.1:
                print(f"stall: {gap * 1000:.0f} ms between frame {self.frames} and {self.frames + 1}", flush=True)
        self.frames += 1
        self.fps_n += 1
        if now - self.fps_t >= 0.25:
            self.fps, self.fps_n, self.fps_t = self.fps_n / (now - self.fps_t), 0, now
        return min(gap, 0.05)

    def label(self):
        return f"fps {self.fps:.0f}   window {self.size[0]}x{self.size[1]}   resizes {self.resizes}"

    def summary(self):
        return f"{self.frames} frames in {time.perf_counter() - self.start:.2f}s, longest gap between frames {self.longest * 1000:.0f} ms"


# ---- playing a script: the input of a run without a window, one file for the three languages

MOD_KEYS = {"shift": (bk.KMOD_SHIFT, bk.K_LSHIFT), "ctrl": (bk.KMOD_CTRL, bk.K_LCTRL), "alt": (bk.KMOD_ALT, bk.K_LALT),
            "super": (bk.KMOD_SUPER, bk.K_LSUPER)}


def play(golden, script, game, size):
    """Plays a script (a text file's lines) on a `game` and writes what comes of it. The game has `handle(event)`,
    `step(dt)`, `draw(surface)`, `state()` (a line of text), `said` (the lines it said since they were last taken, which go
    into the log) and, for words of its own, `word(word, rest)`. A game that drawing moves on (the UI's immediate style
    answers for a click until the next draw) sets `draw_every_frame`. The words every script may use:

        frames N               N steps of 1/60 s
        tap KEY, down KEY, up KEY
                               a key by its name (`left shift`); tap is down, a frame, up, a frame, and may hold modifiers
                               (`tap ctrl+s`)
        type TEXT              the text typed
        move X Y, press B X Y, release B X Y, click B X Y
                               the pointer and its buttons (1 left, 2 middle, 3 right); click is press, a frame, release,
                               a frame
        wheel DX DY X Y        the wheel turned with the pointer at X, Y
        resize W H SCALE       the window's new size in pixels and its scale factor
        shot NAME              a picture of the game
        state                  the game's state, into the log
    """
    codes = {name: code for code, name in bk.KEY_NAMES.items()}
    surface, held = [bk.Surface(size)], [0]

    def send(kind, **fields):
        game.handle(bk.Event(kind, mods=held[0], window=0, **fields))
        take()

    def key(kind, code):
        send(kind, key=code, repeat=False, text="")

    def frames(n):
        for _ in range(n):
            game.step(1 / 60)
            if getattr(game, "draw_every_frame", False):
                game.draw(surface[0])
            take()

    def take():
        for line in game.said:
            golden.log(line)
        game.said.clear()

    def pointer(kind, rest):
        b, x, y = (int(v) for v in rest.split())
        send(kind, button=b, pos=(x, y))

    for line in script.splitlines():
        word, _, rest = line.partition(" ")
        if not word or word.startswith("#"):
            continue
        if word == "frames":
            frames(int(rest))
        elif word == "tap":
            *mods, name = rest.split("+")
            for m in mods:
                held[0] |= MOD_KEYS[m][0]
                key(bk.KEYDOWN, MOD_KEYS[m][1])
            key(bk.KEYDOWN, codes[name])
            frames(1)
            key(bk.KEYUP, codes[name])
            for m in reversed(mods):
                held[0] &= ~MOD_KEYS[m][0]
                key(bk.KEYUP, MOD_KEYS[m][1])
            frames(1)
        elif word in ("down", "up"):
            key(bk.KEYDOWN if word == "down" else bk.KEYUP, codes[rest])
        elif word == "type":
            send(bk.TEXTINPUT, text=rest)
        elif word == "move":
            x, y = (int(v) for v in rest.split())
            send(bk.MOUSEMOTION, pos=(x, y), rel=(0, 0))
        elif word == "press":
            pointer(bk.MOUSEBUTTONDOWN, rest)
        elif word == "release":
            pointer(bk.MOUSEBUTTONUP, rest)
        elif word == "click":
            pointer(bk.MOUSEBUTTONDOWN, rest)
            frames(1)
            pointer(bk.MOUSEBUTTONUP, rest)
            frames(1)
        elif word == "wheel":
            dx, dy, x, y = rest.split()
            send(bk.MOUSEWHEEL, wheel=(float(dx), float(dy)), precise=False, pos=(int(x), int(y)))
        elif word == "resize":
            w, h, scale = rest.split()
            surface[0] = bk.Surface((int(w), int(h)))
            logical = (half_up(int(w) / float(scale)), half_up(int(h) / float(scale)))
            send(bk.VIDEORESIZE, size=(int(w), int(h)), window_size=logical, scale=float(scale))
        elif word == "shot":
            game.draw(surface[0])
            golden.shot(rest, surface[0])
        elif word == "state":
            golden.log(game.state())
        else:
            game.word(word, rest)
            take()


def beside(file, name):
    """The path of a file beside a demo (`__file__`)."""
    return os.path.join(os.path.dirname(os.path.abspath(file)), name)


def read_text(path):
    with open(path, encoding="utf-8") as f:
        return f.read()
