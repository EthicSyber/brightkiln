"""Keyboard, mouse and focus input, tested with real synthetic input on real windows.

Every test runs on the software window and on the GPU window. Needs an X display (e.g. xvfb-run) and
xdotool; the GPU window also needs GPU support. BRIGHTKILN_REQUIRE_DISPLAY turns a window that cannot open
into a failure instead of a skip."""
import os
import shutil
import subprocess
import time

import pytest

import brightkiln as bk
from brightkiln import gpu
from screen_helpers import window_origin

pytestmark = pytest.mark.skipif(
    not os.environ.get("DISPLAY") or not shutil.which("xdotool"), reason="needs an X display and xdotool (try xvfb-run)"
)
REQUIRE = bool(os.environ.get("BRIGHTKILN_REQUIRE_DISPLAY"))


def xdo(*args):
    subprocess.run(["xdotool", *map(str, args)], check=True)


class Win:
    def __init__(self, kind, window, events, wid, origin):
        self.kind, self.window, self.events, self.wid, self.origin = kind, window, events, wid, origin

    def collect(self, seconds=0.4, until=None):
        """Run the window's event handling for `seconds` and return the events seen. With `until`, stop as soon
        as `until(events)` is true, so a test waits for what it expects instead of guessing how long it takes
        (and a slow machine only makes it slower, not wrong)."""
        out, end = [], time.time() + seconds
        while time.time() < end:
            out += self.events()
            if until is not None and until(out):
                break
            time.sleep(0.02)
        return out

    def focus(self):
        xdo("windowfocus", "--sync", self.wid)
        self.collect(0.2)

    def move(self, x, y):
        xdo("mousemove", "--window", self.wid, x, y)

    def move_outside(self):
        ox, oy = self.origin
        xdo("mousemove", ox + 700, oy + 600)


@pytest.fixture(params=["software", "gpu"])
def win(request):
    kind = request.param
    if kind == "gpu" and not (gpu.HAS_GPU and gpu.HAS_WINDOW and gpu.is_available()):
        pytest.skip("no GPU window support here")
    caption = f"bk-input-{kind}"
    try:
        if kind == "software":
            bk.display.set_mode((200, 100), caption)
            window, events = bk.display, bk.event.get
        else:
            window = gpu.Window((200, 100), caption)
            events = window.events
    except (RuntimeError, bk.BrightkilnError) as e:
        if REQUIRE:
            pytest.fail(f"could not open a window: {e}")
        pytest.skip(f"no window available here: {e}")
    try:
        found = None
        for _ in range(100):
            events()
            if kind == "software":
                bk.display.flip()
            try:
                found = window_origin(caption)
                break
            except Exception:  # not mapped yet
                time.sleep(0.03)
        assert found, "the window never appeared"
        wid, ox, oy = found
        w = Win(kind, window, events, wid, (ox, oy))
        w.focus()
        w.move(100, 50)
        w.collect(0.2)
        yield w
    finally:
        bk.display.quit() if kind == "software" else window.close()


def downs(events):
    return [e for e in events if e.type == bk.KEYDOWN]


# Keysyms (X names) for the keys on a standard keyboard, and the key each must be reported as.
LETTERS = {c: getattr(bk, f"K_{c}") for c in "abcdefghijklmnopqrstuvwxyz"}
DIGITS = {c: getattr(bk, f"K_{c}") for c in "0123456789"}
PUNCTUATION = {
    "minus": bk.K_MINUS, "equal": bk.K_EQUALS, "bracketleft": bk.K_LEFTBRACKET, "bracketright": bk.K_RIGHTBRACKET,
    "backslash": bk.K_BACKSLASH, "semicolon": bk.K_SEMICOLON, "apostrophe": bk.K_QUOTE, "grave": bk.K_BACKQUOTE,
    "comma": bk.K_COMMA, "period": bk.K_PERIOD, "slash": bk.K_SLASH,
}
EDITING = {
    "space": bk.K_SPACE, "Return": bk.K_RETURN, "Escape": bk.K_ESCAPE, "Tab": bk.K_TAB, "BackSpace": bk.K_BACKSPACE,
    "Delete": bk.K_DELETE, "Insert": bk.K_INSERT, "Home": bk.K_HOME, "End": bk.K_END, "Prior": bk.K_PAGEUP,
    "Next": bk.K_PAGEDOWN, "Up": bk.K_UP, "Down": bk.K_DOWN, "Left": bk.K_LEFT, "Right": bk.K_RIGHT,
    "Menu": bk.K_MENU, "Print": bk.K_PRINTSCREEN, "Pause": bk.K_PAUSE,
}
FUNCTION = {f"F{i}": getattr(bk, f"K_F{i}") for i in range(1, 13)}
KEYPAD = {f"KP_{i}": getattr(bk, f"K_KP{i}") for i in range(10)}
KEYPAD.update({"KP_Add": bk.K_KP_PLUS, "KP_Subtract": bk.K_KP_MINUS, "KP_Multiply": bk.K_KP_MULTIPLY,
               "KP_Divide": bk.K_KP_DIVIDE, "KP_Enter": bk.K_KP_ENTER, "KP_Decimal": bk.K_KP_PERIOD})
MODIFIERS = {"Shift_L": bk.K_LSHIFT, "Shift_R": bk.K_RSHIFT, "Control_L": bk.K_LCTRL, "Control_R": bk.K_RCTRL,
             "Alt_L": bk.K_LALT, "Alt_R": bk.K_RALT, "Super_L": bk.K_LSUPER, "Super_R": bk.K_RSUPER}
GROUPS = {"letters": LETTERS, "digits": DIGITS, "punctuation": PUNCTUATION, "editing": EDITING,
          "function": FUNCTION, "keypad": KEYPAD, "modifiers": MODIFIERS}


@pytest.mark.parametrize("group", GROUPS)
def test_every_key_in_the_group_is_reported_held_then_released(win, group):
    keys = GROUPS[group]
    wanted = set(keys.values())
    xdo(*[a for k in keys for a in ("keydown", k)])
    events = win.collect(5, until=lambda ev: wanted <= {e.key for e in downs(ev)})
    seen = {e.key for e in downs(events)}
    missing = {k: bk.key.name(c) for k, c in keys.items() if c not in seen}
    assert not missing, f"no KEYDOWN with the right code for {missing}; saw {sorted(bk.key.name(c) for c in seen)}"
    held = bk.key.get_pressed()
    assert set(keys.values()) <= held, f"not reported held: {sorted(bk.key.name(c) for c in set(keys.values()) - held)}"
    assert all(bk.key.is_down(c) for c in keys.values())
    xdo(*[a for k in keys for a in ("keyup", k)])
    ups = {e.key for e in win.collect(5, until=lambda ev: wanted <= {e.key for e in ev if e.type == bk.KEYUP})}
    assert wanted <= ups
    assert not set(keys.values()) & bk.key.get_pressed(), "released keys must not stay held"


def test_lock_keys_are_reported(win):
    for keysym, code in (("Caps_Lock", bk.K_CAPSLOCK), ("Num_Lock", bk.K_NUMLOCK), ("Scroll_Lock", bk.K_SCROLLLOCK)):
        xdo("key", keysym)
        xdo("key", keysym)  # press twice so the lock ends up as it began
        events = win.collect(5, until=lambda ev: [e.key for e in downs(ev)].count(code) == 2)
        assert [e.key for e in downs(events)].count(code) == 2, keysym


def test_scancodes_are_reported_and_text_comes_with_the_key(win):
    xdo("key", "a")
    events = win.collect(5, until=lambda ev: any(e.type == bk.TEXTINPUT for e in ev))
    down = downs(events)[0]
    assert down.key == bk.K_a and down.scancode == 30 and down.text == "a" and down.repeat is False
    assert [e.text for e in events if e.type == bk.TEXTINPUT] == ["a"]


def test_modifiers_are_on_events_and_in_the_state(win):
    assert bk.key.get_mods() == bk.KMOD_NONE
    xdo("keydown", "Shift_L", "keydown", "Control_L")
    both = bk.KMOD_SHIFT | bk.KMOD_CTRL
    events = win.collect(5, until=lambda ev: bk.key.get_mods() == both)
    assert bk.key.get_mods() == both
    assert downs(events)[0].mods & bk.KMOD_SHIFT, "a modifier key's own event already shows it"
    xdo("keyup", "Control_L")
    win.collect(5, until=lambda ev: bk.key.get_mods() == bk.KMOD_SHIFT)
    assert bk.key.get_mods() == bk.KMOD_SHIFT
    xdo("keyup", "Shift_L")
    win.collect(5, until=lambda ev: bk.key.get_mods() == bk.KMOD_NONE)
    assert bk.key.get_mods() == bk.KMOD_NONE
    xdo("keydown", "Alt_L", "keydown", "Super_L")
    win.collect(5, until=lambda ev: bk.key.get_mods() == bk.KMOD_ALT | bk.KMOD_SUPER)
    assert bk.key.get_mods() == bk.KMOD_ALT | bk.KMOD_SUPER
    xdo("keyup", "Alt_L", "keyup", "Super_L")
    win.collect(5, until=lambda ev: bk.key.get_mods() == bk.KMOD_NONE)


def test_typed_text_arrives_as_text_events_with_the_right_characters(win):
    xdo("type", "--delay", "30", "Hello, World 123!")
    want = "Hello, World 123!"
    events = win.collect(5, until=lambda ev: len("".join(e.text for e in ev if e.type == bk.TEXTINPUT)) >= len(want))
    assert "".join(e.text for e in events if e.type == bk.TEXTINPUT) == want


def test_shortcuts_and_control_keys_are_not_text(win):
    xdo("key", "ctrl+a")
    xdo("key", "Return")
    xdo("key", "BackSpace")
    wanted = {bk.K_a, bk.K_RETURN, bk.K_BACKSPACE}
    events = win.collect(5, until=lambda ev: wanted <= {e.key for e in downs(ev)})
    win.collect(0.3)  # and a moment longer, in case text events trail the keys
    assert wanted <= {e.key for e in downs(events)}
    assert not [e for e in events if e.type == bk.TEXTINPUT], [e for e in events if e.type == bk.TEXTINPUT]


def test_auto_repeat_is_text_always_and_keys_only_when_asked(win):
    def hold_a():
        xdo("keydown", "a")
        events = win.collect(1.6)
        xdo("keyup", "a")
        win.collect(0.3)
        return events

    events = hold_a()
    texts = [e for e in events if e.type == bk.TEXTINPUT]
    if len(texts) < 3:
        pytest.skip("this X server does not auto-repeat synthetic key presses")
    assert len(downs(events)) == 1, "by default a held key gives one KEYDOWN"
    bk.key.set_repeat(True)
    events = hold_a()
    keydowns = downs(events)
    assert len(keydowns) >= 3 and keydowns[0].repeat is False and all(e.repeat for e in keydowns[1:])
    bk.key.set_repeat(False)


def test_pointer_motion_position_and_relative_movement(win):
    win.move(30, 40)
    win.collect(5, until=lambda ev: bk.mouse.get_pos() == (30, 40))
    win.move(50, 70)
    motion = [e for e in win.collect(5, until=lambda ev: bk.mouse.get_pos() == (50, 70)) if e.type == bk.MOUSEMOTION]
    assert motion[-1].pos == (50, 70) and motion[-1].rel == (20, 30)
    assert bk.mouse.get_pos() == (50, 70) and bk.mouse.in_window()


def test_mouse_buttons_events_and_state(win):
    win.move(60, 20)
    win.collect(5, until=lambda ev: bk.mouse.get_pos() == (60, 20))
    xdo("mousedown", 1)
    events = win.collect(5, until=lambda ev: bk.mouse.is_down(1))
    down = [e for e in events if e.type == bk.MOUSEBUTTONDOWN][0]
    assert (down.button, down.pos) == (bk.BUTTON_LEFT, (60, 20))
    assert bk.mouse.get_pressed() == (True, False, False) and bk.mouse.is_down(1) and not bk.mouse.is_down(3)
    xdo("mousedown", 3, "mousedown", 2)
    win.collect(5, until=lambda ev: bk.mouse.get_pressed() == (True, True, True))
    assert bk.mouse.get_pressed() == (True, True, True)
    xdo("mouseup", 1)
    ups = [e for e in win.collect(5, until=lambda ev: not bk.mouse.is_down(1)) if e.type == bk.MOUSEBUTTONUP]
    assert ups[0].button == 1 and bk.mouse.get_pressed() == (False, True, True)
    xdo("mouseup", 2, "mouseup", 3)
    win.collect(5, until=lambda ev: bk.mouse.get_pressed() == (False, False, False))
    assert bk.mouse.get_pressed() == (False, False, False) and bk.mouse.get_pressed(5) == (False,) * 5


def test_the_pointer_entering_and_leaving_the_window(win):
    win.move_outside()
    events = win.collect(5, until=lambda ev: bk.MOUSELEAVE in [e.type for e in ev])
    assert bk.MOUSELEAVE in [e.type for e in events]
    assert not bk.mouse.in_window()
    win.move(100, 50)
    assert bk.MOUSEENTER in [e.type for e in win.collect(5, until=lambda ev: bk.MOUSEENTER in [e.type for e in ev])]
    assert bk.mouse.in_window()


def test_the_wheel_reports_direction_and_pointer_position(win):
    win.move(40, 40)
    win.collect(5, until=lambda ev: bk.mouse.get_pos() == (40, 40))
    wheel = lambda ev: any(e.type == bk.MOUSEWHEEL for e in ev)  # noqa: E731
    xdo("click", 4)
    up = [e for e in win.collect(5, until=wheel) if e.type == bk.MOUSEWHEEL]
    xdo("click", 5)
    down = [e for e in win.collect(5, until=wheel) if e.type == bk.MOUSEWHEEL]
    assert up and down
    assert all(e.wheel[1] > 0 and e.wheel[0] == 0 and e.pos == (40, 40) and e.precise is False for e in up)
    assert all(e.wheel[1] < 0 for e in down)


def test_losing_focus_is_reported_and_releases_held_keys(win):
    from Xlib import X, display as xdisplay

    d = xdisplay.Display()
    root = d.screen().root
    other = root.create_window(700, 500, 60, 60, 0, d.screen().root_depth, X.InputOutput, X.CopyFromParent)
    other.map()
    d.sync()
    try:
        assert win.window.has_focus(), "the window was focused by the fixture"
        xdo("keydown", "w")
        win.collect(5, until=lambda ev: bk.key.is_down(bk.K_w))
        assert bk.key.is_down(bk.K_w)
        xdo("windowfocus", "--sync", other.id)
        events = win.collect(5, until=lambda ev: bk.FOCUSLOST in [e.type for e in ev])
        assert bk.FOCUSLOST in [e.type for e in events]
        assert not win.window.has_focus()
        assert not bk.key.is_down(bk.K_w) and bk.key.get_pressed() == frozenset(), "a key can never be 'held' in a window that lost focus"
        xdo("keyup", "w")
        xdo("windowfocus", "--sync", win.wid)
        events = win.collect(5, until=lambda ev: bk.FOCUSGAINED in [e.type for e in ev])
        assert bk.FOCUSGAINED in [e.type for e in events] and win.window.has_focus()
    finally:
        other.destroy()
        d.sync()
        d.close()


def test_a_key_held_when_the_window_gains_focus_is_not_reported_as_a_new_key_down(win):
    """The window system makes up key presses for keys already held when a window gains focus. A program would
    see a second KEYDOWN for a key that went down once, with no release between, so the library ignores them."""
    from Xlib import X, display as xdisplay

    d = xdisplay.Display()
    other = d.screen().root.create_window(700, 500, 60, 60, 0, d.screen().root_depth, X.InputOutput, X.CopyFromParent)
    other.map()
    d.sync()
    try:
        xdo("windowfocus", "--sync", other.id)  # the focus is elsewhere...
        win.collect(5, until=lambda ev: not win.window.has_focus())
        xdo("keydown", "a")  # ...while a key goes down...
        xdo("windowfocus", "--sync", win.wid)  # ...and then the focus comes to the window
        events = win.collect(5, until=lambda ev: bk.FOCUSGAINED in [e.type for e in ev])
        events += win.collect(0.5)
        assert bk.FOCUSGAINED in [e.type for e in events]
        assert not [e for e in downs(events) if e.key == bk.K_a], "a phantom KEYDOWN for a key that was already held"
        xdo("keyup", "a")
        win.collect(0.3)
        assert bk.K_a not in bk.key.get_pressed()
    finally:
        xdo("keyup", "a")
        other.destroy()
        d.sync()
        d.close()


def test_cursor_visibility_and_grab_can_be_asked_for(win):
    bk.mouse.set_visible(False)
    bk.mouse.set_visible(True)
    bk.mouse.set_grab(bk.GRAB_NONE)
    try:
        bk.mouse.set_grab(bk.GRAB_CONFINED)
    except bk.BrightkilnError as e:  # a platform may decline; it must say so
        assert str(e)
    finally:
        bk.mouse.set_grab(False)
    try:
        bk.mouse.set_grab(bk.GRAB_LOCKED)
    except bk.BrightkilnError as e:  # X11 has no locked mode: the error must explain, not crash
        assert str(e)
    finally:
        bk.mouse.set_grab(bk.GRAB_NONE)


def test_state_is_current_inside_run_callbacks(win):
    """In a run() loop the state is updated before your on_event is called, so it agrees with the event."""
    seen = {}
    frames = [0]

    def on_frame(target):
        frames[0] += 1
        if frames[0] % 25 == 3:
            subprocess.Popen(["xdotool", "keydown", "a"])
        if frames[0] % 25 == 12:
            subprocess.Popen(["xdotool", "keyup", "a"])
        return frames[0] < 400

    def on_event(e):
        if e.type == bk.KEYDOWN and e.key == bk.K_a:
            seen["down"] = (bk.key.is_down(bk.K_a), bk.key.get_pressed())
        if e.type == bk.KEYUP and e.key == bk.K_a:
            seen["up"] = (bk.key.is_down(bk.K_a), bk.key.get_pressed())
            return False

    win.window.run(on_frame, on_event, fps=60)
    assert seen["down"] == (True, frozenset({bk.K_a})), seen
    assert seen["up"] == (False, frozenset()), seen
