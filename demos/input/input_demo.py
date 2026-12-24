"""Input tester: shows what the library reports as you use the keyboard, mouse and window.

    python3 demos/input/input_demo.py                 # software window
    python3 demos/input/input_demo.py --gpu           # GPU window
    python3 demos/input/input_demo.py --hide-cursor   # also hide the mouse cursor over the window
    python3 demos/input/input_demo.py --grab confined # grab the cursor (or: locked)
    python3 demos/input/input_demo.py --repeat        # report key auto-repeat as repeated KEYDOWN events

Press keys, move and click the mouse, scroll, type, drag a file onto the window, click away and back. Every key
(Esc included) is for testing: close the window to quit. If a key is shown as "unknown key (0)", it is one the
library does not recognise; its scancode is shown so it can be added. On a Mac, F1 to F12 reach the window only while
you hold Fn (and F11 not at all: the system keeps it), and the media and volume keys never do. `--frames N` quits after
N frames; `--out FOLDER` opens no window and writes pictures and a log of made-up events.
"""
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]
import brightkiln as bk
import demo_common as demo

W, H = 820, 620
NAMES = {getattr(bk, n): n for n in ("QUIT", "KEYDOWN", "KEYUP", "MOUSEMOTION", "MOUSEBUTTONDOWN", "MOUSEBUTTONUP",
                                     "VIDEORESIZE", "MOUSEWHEEL", "MOUSEENTER", "MOUSELEAVE", "FOCUSGAINED",
                                     "FOCUSLOST", "TEXTINPUT", "DROPFILE", "DROPHOVER", "DROPCANCEL")}
MODS = ((bk.KMOD_SHIFT, "SHIFT"), (bk.KMOD_CTRL, "CTRL"), (bk.KMOD_ALT, "ALT"), (bk.KMOD_SUPER, "SUPER"))
YELLOW, WHITE, GREEN, PALE = (255, 220, 120), (255, 255, 255), (140, 220, 160), (190, 200, 230)


def mods_text(m):
    return " ".join(n for bit, n in MODS if m & bit) or "-"


def describe(e):
    """One line describing an event."""
    t = NAMES.get(e.type, str(e.type))
    if e.type in (bk.KEYDOWN, bk.KEYUP):
        scancode = "none" if e.scancode is None else e.scancode
        return (f"{t:<16} {bk.key.name(e.key)} (code {e.key}, scancode {scancode}) text={demo.quoted(e.text)} "
                f"mods={mods_text(e.mods)}{' repeat' if e.repeat else ''}")
    if e.type == bk.TEXTINPUT:
        return f"{t:<16} {demo.quoted(e.text)}"
    if e.type == bk.MOUSEMOTION:
        return f"{t:<16} pos={e.pos} rel={e.rel}"
    if e.type in (bk.MOUSEBUTTONDOWN, bk.MOUSEBUTTONUP):
        return f"{t:<16} button={e.button} pos={e.pos} mods={mods_text(e.mods)}"
    if e.type == bk.MOUSEWHEEL:
        x, y = e.wheel
        return f"{t:<16} wheel=({x:.2f}, {y:.2f}) {'(touchpad) ' if e.precise else ''}pos={e.pos}"
    if e.type in (bk.MOUSEENTER, bk.MOUSELEAVE):
        return f"{t:<16} pos={e.pos}"
    if e.type == bk.VIDEORESIZE:
        return f"{t:<16} size={e.size}"
    if e.type in (bk.DROPFILE, bk.DROPHOVER):
        return f"{t:<16} #{e.index} {e.path}"
    return t


class State:
    """What is held down and where the pointer is: read from the window every frame, or followed from the events when
    there is none."""

    def __init__(self):
        self.held, self.mods, self.pos, self.buttons, self.inside, self.focus = set(), 0, (0, 0), set(), False, True

    def read(self, focus):
        self.held, self.mods = bk.key.get_pressed(), bk.key.get_mods()
        self.pos, self.inside, self.focus = bk.mouse.get_pos(), bk.mouse.in_window(), focus
        self.buttons = {i + 1 for i, down in enumerate(bk.mouse.get_pressed()) if down}

    def follow(self, e):
        self.mods = e.mods or 0
        if e.type == bk.KEYDOWN:
            self.held.add(e.key)
        elif e.type == bk.KEYUP:
            self.held.discard(e.key)
        elif e.type == bk.MOUSEBUTTONDOWN:
            self.buttons.add(e.button)
        elif e.type == bk.MOUSEBUTTONUP:
            self.buttons.discard(e.button)
        elif e.type in (bk.MOUSEENTER, bk.MOUSELEAVE):
            self.inside = e.type == bk.MOUSEENTER
        elif e.type in (bk.FOCUSGAINED, bk.FOCUSLOST):
            self.focus = e.type == bk.FOCUSGAINED
            self.held.clear()
        if e.pos is not None:
            self.pos = e.pos


class Tester:
    """The page: what is held, what was typed and the last events."""

    def __init__(self):
        self.font, self.log, self.typed, self.wheel = bk.Font.builtin(), [], "", [0.0, 0.0]

    def handle(self, e):
        """Notes an event. Returns False when the window is to close."""
        if e.type == bk.QUIT:
            print("close requested (the window's close button)", flush=True)
            return False
        if e.type == bk.TEXTINPUT:
            self.typed = (self.typed + e.text)[-48:]
        if e.type == bk.MOUSEWHEEL:
            self.wheel[0] += e.wheel[0]
            self.wheel[1] += e.wheel[1]
        if e.type == bk.MOUSEMOTION and self.log and self.log[-1][0] == bk.MOUSEMOTION:
            self.log.pop()  # collapse a run of motion events into the latest one
        self.log.append((e.type, describe(e)))
        del self.log[:-16]
        return True

    def draw(self, target, state):
        target.fill((16, 18, 28))
        buttons = " ".join(n for i, n in ((1, "LEFT"), (2, "MIDDLE"), (3, "RIGHT")) if i in state.buttons) or "-"
        lines = [
            ("input tester  (close the window to quit)", YELLOW),
            (f"keys held : {', '.join(bk.key.name(k) for k in sorted(state.held)) or '-'}", WHITE),
            (f"modifiers : {mods_text(state.mods)}", WHITE),
            (f"mouse     : {state.pos}  buttons {buttons}  {'over the window' if state.inside else 'outside'}", WHITE),
            (f"focus     : {'yes' if state.focus else 'no'}      wheel total: ({self.wheel[0]:.1f}, {self.wheel[1]:.1f})", WHITE),
            (f"typed     : {self.typed}", GREEN),
            ("", WHITE),
            ("recent events:", YELLOW),
        ]
        y = 12
        for text, colour in lines:
            self.font.draw(target, text, (14, y), 18, colour)
            y += 26
        for _, text in self.log:
            self.font.draw(target, text, (14, y), 16, PALE)
            y += 22


def play(golden):
    """The run without a window: one of every kind of event, logged and drawn."""
    tester, state, surface = Tester(), State(), bk.Surface((W, H))
    ctrl, shift = bk.KMOD_CTRL, bk.KMOD_SHIFT

    def key(kind, code, scancode, text="", mods=0, repeat=False):
        return bk.Event(kind, key=code, scancode=scancode, text=text, mods=mods, repeat=repeat)

    events = [
        bk.Event(bk.FOCUSGAINED, mods=0), bk.Event(bk.MOUSEENTER, pos=(400, 0), mods=0),
        bk.Event(bk.MOUSEMOTION, pos=(400, 20), rel=(0, 20), mods=0), bk.Event(bk.MOUSEMOTION, pos=(410, 45), rel=(10, 25), mods=0),
        key(bk.KEYDOWN, bk.K_a, 38, "a"), bk.Event(bk.TEXTINPUT, text="a", mods=0), key(bk.KEYDOWN, bk.K_a, 38, "a", repeat=True),
        bk.Event(bk.TEXTINPUT, text="a", mods=0), key(bk.KEYDOWN, bk.K_LSHIFT, 50, mods=shift),
        bk.Event(bk.MOUSEBUTTONDOWN, button=1, pos=(410, 45), mods=shift), "keys",
        key(bk.KEYUP, bk.K_LSHIFT, 50), key(bk.KEYUP, bk.K_a, 38), bk.Event(bk.MOUSEBUTTONUP, button=1, pos=(412, 46), mods=0),
        key(bk.KEYDOWN, bk.K_RETURN, 36, "\r"), key(bk.KEYUP, bk.K_RETURN, 36), key(bk.KEYDOWN, bk.K_QUOTE, None, "'"),
        key(bk.KEYUP, bk.K_QUOTE, None), bk.Event(bk.TEXTINPUT, text="\u00e9 \"\\", mods=0), key(bk.KEYDOWN, 0, 247), key(bk.KEYUP, 0, 247),
        bk.Event(bk.MOUSEWHEEL, wheel=(0.0, -1.0), precise=False, pos=(412, 46), mods=0),
        bk.Event(bk.MOUSEWHEEL, wheel=(0.25, 1.75), precise=True, pos=(412, 46), mods=ctrl), "wheel",
        bk.Event(bk.VIDEORESIZE, size=(1000, 700), mods=0), bk.Event(bk.DROPHOVER, path="/tmp/a file.png", index=0, mods=0),
        bk.Event(bk.DROPCANCEL, mods=0), bk.Event(bk.DROPFILE, path="/tmp/a file.png", index=0, mods=0),
        bk.Event(bk.MOUSEBUTTONDOWN, button=3, pos=(5, 5), mods=0), bk.Event(bk.MOUSELEAVE, pos=(5, 5), mods=0),
        bk.Event(bk.FOCUSLOST, mods=0), "away",
    ]
    for e in events:
        if isinstance(e, str):  # a picture's name
            tester.draw(surface, state)
            golden.shot(e, surface)
        else:
            tester.handle(e)
            state.follow(e)
            golden.log(tester.log[-1][1])


def main():
    argv = sys.argv[1:]
    opts = demo.Options(argv)
    use_gpu = "--gpu" in argv
    if opts.out:
        golden = demo.Golden(opts.out)
        play(golden)
        golden.close()
        return
    stats, tester, state = demo.Stats(opts.log_stalls), Tester(), State()

    def on_frame(target):
        stats.tick()
        state.read(focus())
        tester.draw(target, state)
        return opts.frames is None or stats.frames < opts.frames

    if use_gpu:
        window = bk.gpu.Window((W, H), "brightkiln input tester (GPU)")
        focus = window.has_focus
        print("adapter:", window.adapter)
    else:
        bk.display.set_mode((W, H), "brightkiln input tester")
        window, focus = bk.display, bk.display.has_focus
    if "--repeat" in argv:
        bk.key.set_repeat(True)
    if "--hide-cursor" in argv:
        bk.mouse.set_visible(False)
    if "--grab" in argv:
        mode = argv[argv.index("--grab") + 1]
        try:
            bk.mouse.set_grab(bk.GRAB_LOCKED if mode == "locked" else bk.GRAB_CONFINED)
            print(f"cursor grab {mode}: ok", flush=True)
        except bk.BrightkilnError as e:
            print(f"cursor grab {mode}: not supported here ({e})", flush=True)
    print("loop: callbacks (run)", flush=True)
    window.run(on_frame, tester.handle, fps=60 if not use_gpu else 0)
    print("main loop finished", flush=True)
    window.close() if use_gpu else bk.display.quit()
    print("window closed", flush=True)
    print(stats.summary())


if __name__ == "__main__":
    main()
