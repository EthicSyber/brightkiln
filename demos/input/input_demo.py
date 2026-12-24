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
N frames.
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
                                     "FOCUSLOST", "TEXTINPUT", "DROPFILE")}
MODS = ((bk.KMOD_SHIFT, "SHIFT"), (bk.KMOD_CTRL, "CTRL"), (bk.KMOD_ALT, "ALT"), (bk.KMOD_SUPER, "SUPER"))


def mods_text(m):
    return " ".join(n for bit, n in MODS if m & bit) or "-"


def describe(e):
    """One line describing an event."""
    t = NAMES.get(e.type, str(e.type))
    if e.type in (bk.KEYDOWN, bk.KEYUP):
        extra = f" repeat" if e.repeat else ""
        return f"{t:<16} {bk.key.name(e.key)} (code {e.key}, scancode {e.scancode}) text={e.text!r} mods={mods_text(e.mods)}{extra}"
    if e.type == bk.TEXTINPUT:
        return f"{t:<16} {e.text!r}"
    if e.type == bk.MOUSEMOTION:
        return f"{t:<16} pos={e.pos} rel={e.rel}"
    if e.type in (bk.MOUSEBUTTONDOWN, bk.MOUSEBUTTONUP):
        return f"{t:<16} button={e.button} pos={e.pos} mods={mods_text(e.mods)}"
    if e.type == bk.MOUSEWHEEL:
        return f"{t:<16} wheel={e.wheel} {'(touchpad) ' if e.precise else ''}pos={e.pos}"
    if e.type in (bk.MOUSEENTER, bk.MOUSELEAVE):
        return f"{t:<16} pos={e.pos}"
    if e.type == bk.VIDEORESIZE:
        return f"{t:<16} size={e.size}"
    if e.type == bk.DROPFILE:
        return f"{t:<16} {e.path}"
    return t


def main():
    argv = sys.argv[1:]
    opts = demo.Options(argv)
    use_gpu = "--gpu" in argv
    font = bk.Font.builtin()
    stats = demo.Stats(opts.log_stalls)
    log, typed, wheel = [], "", [0.0, 0.0]

    def on_event(e):
        nonlocal typed
        if e.type == bk.QUIT:
            print("close requested (the window's close button)", flush=True)
            return False
        if e.type == bk.TEXTINPUT:
            typed = (typed + e.text)[-48:]
        if e.type == bk.MOUSEWHEEL:
            wheel[0] += e.wheel[0]
            wheel[1] += e.wheel[1]
        if e.type != bk.MOUSEMOTION or not log or log[-1][0] != bk.MOUSEMOTION:
            log.append((e.type, describe(e)))
        else:
            log[-1] = (e.type, describe(e))  # collapse a run of motion events into the latest one
        del log[:-16]
        return True

    def on_frame(target):
        stats.tick()
        target.fill((16, 18, 28))
        held = sorted(bk.key.get_pressed())
        left, middle, right = bk.mouse.get_pressed()
        buttons = " ".join(n for n, down in (("LEFT", left), ("MIDDLE", middle), ("RIGHT", right)) if down) or "-"
        lines = [
            ("input tester  (close the window to quit)", (255, 220, 120)),
            (f"keys held : {', '.join(bk.key.name(k) for k in held) or '-'}", (255, 255, 255)),
            (f"modifiers : {mods_text(bk.key.get_mods())}", (255, 255, 255)),
            (f"mouse     : {bk.mouse.get_pos()}  buttons {buttons}  {'over the window' if bk.mouse.in_window() else 'outside'}", (255, 255, 255)),
            (f"focus     : {'yes' if focus() else 'no'}      wheel total: ({wheel[0]:.1f}, {wheel[1]:.1f})", (255, 255, 255)),
            (f"typed     : {typed}", (140, 220, 160)),
            ("", (0, 0, 0)),
            ("recent events:", (255, 220, 120)),
        ]
        y = 12
        for text, colour in lines:
            font.draw(target, text, (14, y), 18, colour)
            y += 26
        for _, text in log:
            font.draw(target, text, (14, y), 16, (190, 200, 230))
            y += 22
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
    window.run(on_frame, on_event, fps=60 if not use_gpu else 0)
    print("main loop finished", flush=True)
    window.close() if use_gpu else bk.display.quit()
    print("window closed", flush=True)
    print(stats.summary())


if __name__ == "__main__":
    main()
