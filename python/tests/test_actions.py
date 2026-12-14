"""The actions module: named actions fed by window events (made up here) and virtual pads, so it runs anywhere."""
import gc
import os
import re

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

import brightkiln as bk
from brightkiln import actions
from brightkiln import gamepad as gp

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
needs_events = pytest.mark.skipif(not actions._HAS_EVENTS, reason="library built without windows")


def key(a, k, down=True, repeat=False):
    a.handle(bk.Event(bk.KEYDOWN if down else bk.KEYUP, key=k, repeat=repeat))


def edges(a, action):
    return a.down(action), a.pressed(action), a.released(action)


@pytest.fixture
def pads():
    with gp.Gamepads(virtual_only=True) as p:
        yield p


def join(a, pads):
    """A virtual pad with no deadzone of its own, so the values the actions see are the ones set."""
    v = pads.add_virtual()
    (e,) = pads.update()
    a.handle(e)
    pads.set_deadzone(e.pad, 0, 0)
    return v


def feed(a, pads):
    for e in pads.update():
        a.handle(e)


def test_constants_match_the_c_header():
    header = open(os.path.join(ROOT, "include", "brightkiln.h"), encoding="utf-8").read()
    defined = dict(re.findall(r"#define BK_ACTION_(\w+) ([\d.]+)\n", header))
    for name in ("DEFAULT_THRESHOLD", "MAX_NAME", "MAX_BINDINGS", "MAX_MOUSE_BUTTON", "LISTEN_PUSH"):
        assert getattr(actions, name) == float(defined[name]), name


def test_adding_and_naming():
    with actions.Actions() as a:
        assert a.add_button("jump") == 0 and a.add_axis("move_x") == 1
        assert len(a) == 2 and a.names() == ["jump", "move_x"]
        assert a.id("move_x") == 1 and a.id("nope") is None
        assert (a.kind("jump"), a.kind(1), a.name(1)) == ("button", "axis", "move_x")
        with pytest.raises(ValueError, match="already"):
            a.add_axis("jump")
        with pytest.raises(ValueError):
            a.add_button("has space")
        with pytest.raises(KeyError):
            a.down("nope")
        with pytest.raises(KeyError):
            a.down(5)
        with pytest.raises(TypeError):
            a.down(1.5)
        assert repr(a) == "Actions(jump, move_x)"


def test_bindings_as_text():
    a = actions.Actions()
    a.add_button("jump")
    a.add_axis("move")
    a.bind("jump", "key space")
    a.bind("jump", "pad south")
    a.bind("jump", "key space")  # again: no duplicate
    a.bind("move", "keys a d")
    assert a.bindings("jump") == ["key space", "pad south"]
    with pytest.raises(ValueError, match="button action"):
        a.bind("jump", "keys a d")
    with pytest.raises(ValueError, match="nosuchkey"):
        a.bind("jump", "key nosuchkey")
    with pytest.raises(TypeError):
        a.bind("jump", 32)
    assert a.unbind("jump", "pad south") and not a.unbind("jump", "pad south")
    a.clear_bindings("move")
    assert a.bindings("move") == []
    assert a.deadzone("move") == 0.0 and a.threshold("move") == actions.DEFAULT_THRESHOLD
    a.set_deadzone("move", 0.25)
    a.set_threshold("move", 0.75)
    assert (a.deadzone("move"), a.threshold("move")) == (0.25, 0.75)
    with pytest.raises(ValueError):
        a.set_deadzone("move", 1.0)
    with pytest.raises(ValueError):
        a.set_threshold("move", 0)
    a.close()
    a.close()
    with pytest.raises(bk.BrightkilnError, match="closed"):
        a.update()


@needs_events
def test_window_events_make_edges():
    a = actions.Actions("button jump = key space, mouse right; axis move = keys left right")
    key(a, bk.K_SPACE)
    a.update()
    assert edges(a, "jump") == (True, True, False) and a.value("jump") == 1.0
    key(a, bk.K_SPACE, repeat=True)  # auto-repeat: ignored
    a.update()
    assert edges(a, "jump") == (True, False, False)
    key(a, bk.K_SPACE, down=False)
    a.handle(bk.Event(bk.MOUSEBUTTONDOWN, button=bk.BUTTON_RIGHT, pos=(1, 2)))
    a.handle(bk.Event(bk.MOUSEBUTTONUP, button=bk.BUTTON_RIGHT, pos=(1, 2)))
    a.update()
    assert edges(a, "jump") == (False, True, True), "a click between two updates still shows"
    key(a, bk.K_LEFT)
    a.handle(bk.Event(bk.MOUSEMOTION, pos=(3, 4), rel=(1, 1)))  # other events are ignored
    a.update()
    assert a.value("move") == -1.0 and a.pressed("move")
    a.handle(bk.Event(bk.FOCUSLOST))
    a.update()
    assert a.value("move") == 0.0 and a.released("move")
    with pytest.raises(TypeError):
        a.handle("space")


def test_pad_events_and_vector(pads):
    a = actions.Actions()
    a.load("axis x (deadzone 0.2) = pad left_x; axis y = pad left_y; button fire = pad right_shoulder, pad trigger_right")
    v = join(a, pads)
    v.set_stick("left", -0.6, 0.8)
    v.press("right_shoulder")
    feed(a, pads)
    a.update()
    assert a.value("x") == pytest.approx(-0.5) and a.value("y") == pytest.approx(0.8)
    assert a.vector("x", "y") == pytest.approx((-0.5, 0.8))
    assert edges(a, "fire") == (True, True, False)
    v.release("right_shoulder")
    v.set_axis("trigger_right", 0.4)  # under the threshold
    feed(a, pads)
    a.update()
    assert edges(a, "fire") == (False, False, True)
    v.remove()
    feed(a, pads)
    a.update()
    assert a.vector("x", "y") == (0.0, 0.0)


def test_save_load_and_errors():
    text = "button jump = key space, pad south\naxis move_x (deadzone 0.2) = keys a d, pad left_x\n"
    a = actions.Actions(text)
    assert a.save() == text
    with pytest.raises(ValueError, match="line 2"):
        a.load("button jump = key q\naxis move_x = key nope")
    assert a.save() == text, "a bad text changes nothing"
    with pytest.raises(ValueError, match="axis action"):
        a.load("button move_x = key q")
    a.load("button jump = key q  # comment\nbutton fire = mouse left")
    assert a.names() == ["jump", "move_x", "fire"] and a.bindings("jump") == ["key q"]
    assert a.down("fire") is False  # the cache of names picks up actions added by load
    b = actions.Actions(a.save())
    assert b.save() == a.save()


@settings(max_examples=60, deadline=None)
@given(st.text(alphabet="buttonaxiskeypad smle_xyrg=,;#()+-0.123\n", max_size=60))
def test_any_text_loads_or_changes_nothing(text):
    with actions.Actions("button jump = key space") as a:
        before = a.save()
        try:
            a.load(text)
        except ValueError as e:
            assert str(e).startswith("bindings text, line ")
            assert a.save() == before


def test_conflicts():
    a = actions.Actions("button jump = key space, pad south; axis move = keys a d, pad left_x; button left = pad left_x-")
    assert a.conflicts("key d") == ["move"]
    assert a.conflicts("pad left_x-") == ["move", "left"]
    assert a.conflicts("keys space q") == ["jump"]
    assert a.conflicts("key z") == []
    with pytest.raises(ValueError):
        a.conflicts("key")


def test_listening_rebinds_without_an_edge(pads):
    a = actions.Actions("axis steer = none; button turn = none")
    v = join(a, pads)
    assert not a.listening and a.take_listened() is None
    a.listen()
    assert a.listening
    v.set_axis("left_x", -0.9)
    feed(a, pads)
    assert not a.listening
    assert a.take_listened() == "pad left_x-" and a.take_listened() is None
    v.set_axis("left_x", 0.0)
    feed(a, pads)

    a.listen("steer")  # for an axis action: the whole axis
    v.set_axis("left_x", 0.9)
    feed(a, pads)
    heard = a.take_listened()
    assert heard == "pad left_x"
    a.bind("steer", heard)
    a.update()
    assert (a.value("steer"), a.pressed("steer")) == (0.0, False), "held back until let go"
    v.set_axis("left_x", 0.3)
    feed(a, pads)
    a.update()
    assert a.value("steer") == pytest.approx(0.3)

    a.listen("turn")  # for a button action: the half
    v.set_axis("left_x", -0.9)
    feed(a, pads)
    assert a.take_listened() == "pad left_x-"
    a.listen()
    a.cancel_listen()
    assert not a.listening and a.take_listened() is None


@needs_events
def test_listening_hears_keys_and_mouse():
    a = actions.Actions("button jump = key space")
    key(a, bk.K_q)  # held before listening: does not count
    a.listen("jump")
    key(a, bk.K_q, repeat=True)
    assert a.listening
    a.handle(bk.Event(bk.MOUSEBUTTONDOWN, button=bk.BUTTON_BACK, pos=(0, 0)))
    assert a.take_listened() == "mouse back"
    a.listen()
    key(a, bk.K_PAGEUP)
    assert actions.label(a.take_listened()) == "Page Up"


def test_labels():
    assert actions.label("key space") == "Space"
    assert actions.label("keys a d") == "A / D"
    assert actions.label("mouse left") == "Mouse Left"
    assert actions.label("pad left_y-") == "Left Stick ↑"
    assert actions.label("pad trigger_right") == "Right Trigger"
    assert actions.label("pad south") == "South Button"
    assert actions.label("pad south", "xbox") == "A"
    assert actions.label("pad south", "playstation") == "Cross"
    assert actions.label("pad south", "nintendo") == "B"
    assert actions.label("pads dpad_left dpad_right", "xbox") == "D-pad Left / D-pad Right"
    with pytest.raises(ValueError):
        actions.label("pad south", "sega")
    with pytest.raises(ValueError):
        actions.label("pad nope")
    a = actions.Actions("button jump = key space, pad south")
    assert a.labels("jump", "playstation") == ["Space", "Cross"]


def test_handles_are_freed():
    gc.collect()  # earlier tests' objects, else collected mid-test (dev/sandbox.md)
    before = actions.live_handles()
    a = actions.Actions()
    assert actions.live_handles() == before + 1
    del a
    gc.collect()
    assert actions.live_handles() == before


def test_chords():
    a = actions.Actions("button down = key s; button save = key ctrl+s; button add = mouse shift+left")
    assert a.bindings("save") == ["key ctrl+s"]
    a.bind("save", "key super+ctrl+s")
    assert a.bindings("save") == ["key ctrl+s", "key ctrl+super+s"]
    with pytest.raises(ValueError, match="modifier"):
        a.bind("save", "key ctrl+lshift")
    assert actions.label("key ctrl+shift+s") == "Ctrl+Shift+S"
    assert a.conflicts("key ctrl+s") == ["save"] and a.conflicts("key s") == ["down"]


@needs_events
def test_the_most_specific_chord_wins():
    a = actions.Actions("button down = key s; button save = key ctrl+s; button walk = key w")
    key(a, bk.K_LCTRL)
    key(a, bk.K_s)
    key(a, bk.K_w)
    a.update()
    assert (a.down("down"), a.down("save"), a.down("walk")) == (False, True, True)
    key(a, bk.K_LCTRL, False)
    a.update()
    assert a.down("save"), "kept until S is let go"
    a.listen()
    key(a, bk.K_RSHIFT)
    key(a, bk.K_x)
    assert a.take_listened() == "key shift+x"


def test_one_pad_per_player(pads):
    p1, p2 = actions.Actions("button jump = pad south"), actions.Actions("button jump = pad south")
    assert p1.pad is None
    v1, v2 = pads.add_virtual(), pads.add_virtual()
    ids = []
    for e in pads.update():
        ids.append(e.pad)
        p1.handle(e)
        p2.handle(e)
    p1.pad, p2.pad = ids
    assert (p1.pad, p2.pad) == tuple(ids)
    with pytest.raises(ValueError):
        p1.pad = 0

    def step():
        for e in pads.update():
            p1.handle(e)
            p2.handle(e)
        p1.update()
        p2.update()

    v2.press("south")
    step()
    assert (p1.down("jump"), p2.down("jump")) == (False, True)
    v2.remove()
    step()
    assert (p2.down("jump"), p2.released("jump"), p2.pad_lost, p1.pad_lost) == (False, True, True, False)
    v1.press("south")
    step()
    assert (p1.down("jump"), p2.down("jump")) == (True, False), "no other pad takes the lost one's place"
    p2.pad = None
    p2.update()
    assert p2.down("jump") and not p2.pad_lost


def test_errors_are_input_errors():
    """0.36: an invalid argument is an `InvalidInputError`: a ValueError (as before) and a `BrightkilnError`."""
    a = actions.Actions()
    with pytest.raises(bk.InvalidInputError) as e:
        a.load("nonsense")
    assert isinstance(e.value, ValueError) and isinstance(e.value, bk.InputError)
    assert e.value.kind == "invalid"
    a.close()
