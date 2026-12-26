"""The gamepad module with virtual pads only, so it runs without hardware."""
import ctypes
import gc
import os
import re
import threading

import pytest

import brightkiln as bk
from brightkiln import gamepad as gp

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


@pytest.fixture
def pads():
    with gp.Gamepads(virtual_only=True) as p:
        yield p


def join(pads, name="bot", kind="xbox"):
    v = pads.add_virtual(name, kind)
    (e,) = pads.update()
    assert e.type == gp.ADDED
    return v, e.pad


def test_constants_match_the_c_header():
    header = open(os.path.join(ROOT, "include", "brightkiln.h"), encoding="utf-8").read()
    defined = dict(re.findall(r"#define BK_PAD_((?:BUTTON|AXIS|EV|HAT|KIND)_\w+) (\d+)", header))
    assert len(defined) > 30
    for name, value in defined.items():
        py = name.replace("EV_", "")
        py = {"KIND_UNKNOWN": None, "KIND_XBOX": None, "KIND_PLAYSTATION": None, "KIND_NINTENDO": None}.get(py, py)
        if py is not None:
            assert getattr(gp, py) == int(value), name
        else:
            assert gp.KINDS[name[5:].lower()] == int(value), name
    assert len(gp.BUTTON_NAMES) == gp.BUTTON_COUNT and len(gp.AXIS_NAMES) == gp.AXIS_COUNT


def test_names_match_the_librarys():
    def named(call, number):
        n, buf = ctypes.c_size_t(), ctypes.create_string_buffer(64)
        code = call(ctypes.c_int32(number), buf, ctypes.c_size_t(64), ctypes.byref(n))
        return buf.raw[:n.value].decode() if code == 0 else code

    for call, names in (
        (gp._L.bk_gamepad_button_name, gp.BUTTON_NAMES), (gp._L.bk_gamepad_axis_name, gp.AXIS_NAMES)
    ):
        assert tuple(named(call, i) for i in range(len(names))) == names
        assert named(call, len(names)) == named(call, -1) == -4  # BK_ERR_INVALID


def test_a_virtual_pad_appears_at_the_next_update(pads):
    v = pads.add_virtual("Player bot", "playstation")
    assert pads.pads() == []
    events = pads.update()
    assert events == [gp.PadEvent(gp.ADDED, events[0].pad, slot=0)]
    pad = events[0].pad
    assert pad >= 1 and pads.pads() == [pad]
    info = pads.info(pad)
    assert (info.id, info.slot, info.name, info.kind, info.known) == (pad, 0, "Player bot", "playstation", True)
    assert (info.raw_buttons, info.raw_axes, info.raw_hats) == (gp.BUTTON_COUNT, gp.AXIS_COUNT, 0)
    assert pads.info(pad + 100) is None
    assert "Player bot" in repr(info) and "VirtualPad" in repr(v)


def test_buttons_by_number_or_name_and_quick_taps_are_kept(pads):
    v, pad = join(pads)
    v.press("east")
    v.release(gp.BUTTON_EAST)
    v.press(gp.BUTTON_START)
    events = pads.update()
    assert [(e.type, e.button) for e in events] == [
        (gp.BUTTONDOWN, gp.BUTTON_EAST), (gp.BUTTONUP, gp.BUTTON_EAST), (gp.BUTTONDOWN, gp.BUTTON_START)]
    assert pads.button_down(pad, "start") and not pads.button_down(pad, "east")
    assert pads.buttons(pad) == [gp.BUTTON_START]
    assert pads.raw_button(pad, gp.BUTTON_START) is True and pads.raw_button(pad, 99) is None
    assert pads.update() == [] and pads.button_down(pad, "start")  # held until released
    assert "BUTTONDOWN" in repr(events[0]) and "east" in repr(events[0])


def test_sticks_triggers_and_deadzones(pads):
    v, pad = join(pads)
    assert pads.deadzone(pad) == pytest.approx((gp.DEFAULT_STICK_DEADZONE, gp.DEFAULT_TRIGGER_DEADZONE))
    v.set_stick("left", 0.1, 0.05)  # inside the radial deadzone
    v.set_axis("trigger_right", 0.3)
    v.set_axis("trigger_right", 1.0)  # coalesced: one event with the latest value
    events = pads.update()
    assert [(e.type, e.axis, e.value) for e in events] == [(gp.AXIS, gp.AXIS_TRIGGERRIGHT, 1.0)]
    assert pads.stick(pad, "left") == (0.0, 0.0)
    assert pads.raw_axis(pad, gp.AXIS_LEFTX) == pytest.approx(0.1)
    pads.set_deadzone(pad, stick=0)
    pads.update()
    assert pads.stick(pad, "left") == pytest.approx((0.1, 0.05))
    assert pads.deadzone(pad) == pytest.approx((0.0, gp.DEFAULT_TRIGGER_DEADZONE))
    v.set_stick("right", 5, 0)  # limited to the range
    v.set_axis("trigger_left", -1)  # triggers start at 0
    pads.update()
    assert pads.stick(pad, "right") == (1.0, 0.0)
    assert pads.axis(pad, "trigger_left") == 0.0


def test_a_pad_that_is_not_connected_reads_as_at_rest(pads):
    assert not pads.button_down(42, "south")
    assert pads.axis(42, "left_y") == 0.0 and pads.buttons(42) == []
    assert pads.deadzone(42) is None and pads.raw_hat(42, 0) is None


def test_removal_releases_held_controls_first(pads):
    v, pad = join(pads)
    v.press("north")
    v.set_axis("left_x", -1)
    pads.update()
    v.remove()
    events = pads.update()
    assert [(e.type, e.pad) for e in events] == [(gp.BUTTONUP, pad), (gp.AXIS, pad), (gp.REMOVED, pad)]
    assert events[1].value == 0.0
    assert pads.pads() == [] and pads.info(pad) is None
    with pytest.raises(bk.BrightkilnError, match="no such virtual pad"):
        v.press("south")
    with pytest.raises(bk.BrightkilnError, match="no such virtual pad"):
        v.remove()


def test_ids_are_never_reused_and_slots_are(pads):
    a, pa = join(pads, "a")
    b, pb = join(pads, "b")
    assert pads.info(pb).slot == 1
    a.remove()
    pads.update()
    c, pc = join(pads, "c")
    assert pc > pb and pads.info(pc).slot == 0
    assert pads.pads() == [pb, pc]


def test_rumble(pads):
    v, pad = join(pads)
    assert v.rumble is None
    assert pads.rumble(pad, 0.25, 0.75, 300) is True
    assert v.rumble == pytest.approx((0.25, 0.75, 300))
    pads.rumble(pad, 0, 0, 0)
    assert v.rumble == (0.0, 0.0, 0)
    with pytest.raises(ValueError):
        pads.rumble(pad, 1.5, 0, 10)
    with pytest.raises(bk.BrightkilnError, match="no pad"):
        pads.rumble(pad + 50, 0.5, 0.5, 10)


def test_a_full_queue_keeps_the_state_right(pads):
    v, pad = join(pads)
    for _ in range(700):
        v.press("west")
        v.release("west")
    v.press("south")
    events = pads.update()
    assert len(events) == gp.QUEUE_CAP and pads.dropped_events == 1401 - gp.QUEUE_CAP
    assert pads.buttons(pad) == [gp.BUTTON_SOUTH]


def test_arguments_are_checked_in_python(pads):
    v, pad = join(pads)
    with pytest.raises(ValueError):
        pads.button_down(pad, "jump")
    with pytest.raises(ValueError):
        pads.axis(pad, gp.AXIS_COUNT)
    with pytest.raises(TypeError):
        pads.button_down(pad, True)
    with pytest.raises(ValueError):
        pads.info(-1)
    with pytest.raises(ValueError):
        pads.stick(pad, "middle")
    with pytest.raises(ValueError):
        v.set_axis("left_x", float("nan"))
    with pytest.raises(ValueError):
        pads.set_deadzone(pad, stick=1.0)
    with pytest.raises(ValueError):
        pads.add_virtual("x", kind="sega")
    with pytest.raises(bk.BrightkilnError):
        pads.set_deadzone(pad + 9, 0.1)
    assert gp.button_name(0) == "south" and gp.axis_name("left_y") == "left_y"


def test_closing_and_leaks():
    before = gp.live_handles()
    p = gp.Gamepads(virtual_only=True)
    assert gp.live_handles() == before + 1
    p.close()
    p.close()  # harmless
    assert gp.live_handles() == before
    with pytest.raises(bk.BrightkilnError, match="closed"):
        p.update()
    q = gp.Gamepads(virtual_only=True)
    handle = q._h
    del q
    gc.collect()
    assert bk.gamepad._L.bk_gamepads_update(handle) == -7  # this test's own handle is gone


def test_the_system_backend_starts_and_stops():
    with gp.Gamepads() as p:
        for _ in range(3):
            p.update()  # no pads here, or whatever is plugged in
        p.add_virtual()
        assert any(e.type == gp.ADDED for e in p.update())


def test_one_object_from_several_threads(pads):
    v, pad = join(pads)
    errors = []

    def work():
        try:
            for i in range(300):
                v.set_button("south", i % 2 == 0)
                pads.update()
                pads.button_down(pad, "south")
        except Exception as e:  # noqa: BLE001
            errors.append(e)

    threads = [threading.Thread(target=work) for _ in range(4)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    assert not errors


def test_mapping_text(pads):
    v = pads.add_virtual("Pad", "playstation")
    pad = pads.update()[0].pad
    text = pads.mapping(pad)
    assert text.startswith("pad 0000:0000 playstation\nsouth = b0\n")
    assert "trigger_right = a5+\n" in text
    assert pads.mapping(pad + 50) is None
    assert pads.add_mappings("# two pads\npad 054c:09cc playstation\nsouth = b1; pad 057e:2009 keep") == 2
    assert pads.add_mappings("") == 0
    with pytest.raises(ValueError, match=r'line 2: "jump" is not a standard button'):
        pads.add_mappings("pad 054c:09cc\njump = b1")
    with pytest.raises(TypeError):
        pads.add_mappings(b"pad 054c:09cc")
    assert pads.mapping(pad) == text, "virtual pads keep the standard mapping"
    v.remove()


def test_errors_are_input_errors():
    """0.36: `InputError` (a `BrightkilnError`) with a kind; invalid text is an `InvalidInputError`, a ValueError
    too."""
    g = gp.Gamepads()
    with pytest.raises(bk.InvalidInputError) as e:
        g.add_mappings("pad 045e:0b13\nbogus = b1")
    assert isinstance(e.value, ValueError) and isinstance(e.value, bk.InputError)
    assert (e.value.kind, e.value.code) == ("invalid", -4)
    g.close()
