"""The key table and the input API that needs no window."""
import os
import re
import subprocess
import sys

import pytest

import brightkiln as bk

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


def test_the_generated_key_files_match_the_library():
    """python/brightkiln/keys.py and docs/keys.md are generated from the library's own key table."""
    env = dict(os.environ, BRIGHTKILN_LIB=bk._L._name)
    r = subprocess.run([sys.executable, os.path.join(ROOT, "scripts", "gen_keys.py"), "--check"], capture_output=True, text=True, env=env)
    assert r.returncode == 0, r.stdout + r.stderr


def test_the_rust_key_table_matches_its_generator():
    r = subprocess.run([sys.executable, os.path.join(ROOT, "scripts", "gen_keys_rs.py"), "--check"], capture_output=True, text=True)
    assert r.returncode == 0, r.stdout + r.stderr


def test_every_key_has_a_distinct_code_and_name_and_round_trips():
    constants = {n: v for n, v in vars(bk).items() if n.startswith("K_") and isinstance(v, int)}
    assert len(constants) == len(bk.KEY_NAMES) == 194
    assert len(set(constants.values())) == len(constants), "two constants share a code"
    assert len(set(bk.KEY_NAMES.values())) == len(bk.KEY_NAMES), "two keys share a name"
    for name, code in constants.items():
        assert bk.key.code(name) == code
        assert bk.key.code(name.lower()) == code or name.startswith("K_")  # constant names match regardless of case
        assert bk.key.code(bk.key.name(code)) == code
    assert bk.key.name(bk.K_SPACE) == "space" and bk.key.code("Left Shift") == bk.K_LSHIFT
    assert bk.key.name(12345) == "unknown key (12345)"
    with pytest.raises(ValueError):
        bk.key.code("no such key")


def test_the_classic_codes_have_not_moved():
    assert (bk.K_a, bk.K_z, bk.K_0, bk.K_9) == (97, 122, 48, 57)
    assert (bk.K_SPACE, bk.K_RETURN, bk.K_ESCAPE, bk.K_TAB, bk.K_BACKSPACE, bk.K_DELETE) == (32, 13, 27, 9, 8, 127)
    assert (bk.K_UP, bk.K_DOWN, bk.K_RIGHT, bk.K_LEFT) == (273, 274, 275, 276)
    assert (bk.K_RSHIFT, bk.K_LSHIFT, bk.K_RCTRL, bk.K_LCTRL, bk.K_RALT, bk.K_LALT) == (303, 304, 305, 306, 307, 308)
    assert bk.K_F1 == 282 and bk.K_F12 == 293 and bk.K_KP0 == 256 and bk.K_KP_ENTER == 271


def test_event_types_modifiers_and_buttons_are_distinct():
    types = [bk.QUIT, bk.KEYDOWN, bk.KEYUP, bk.MOUSEMOTION, bk.MOUSEBUTTONDOWN, bk.MOUSEBUTTONUP, bk.VIDEORESIZE,
             bk.MOUSEWHEEL, bk.MOUSEENTER, bk.MOUSELEAVE, bk.FOCUSGAINED, bk.FOCUSLOST, bk.TEXTINPUT, bk.DROPFILE]
    assert types == list(range(1, 15))
    mods = [bk.KMOD_SHIFT, bk.KMOD_CTRL, bk.KMOD_ALT, bk.KMOD_SUPER]
    assert all(m & (m - 1) == 0 for m in mods) and len(set(mods)) == 4 and bk.KMOD_NONE == 0
    assert (bk.BUTTON_LEFT, bk.BUTTON_MIDDLE, bk.BUTTON_RIGHT, bk.BUTTON_BACK, bk.BUTTON_FORWARD) == (1, 2, 3, 4, 5)



def test_the_modifier_bits_are_the_c_headers():
    """One set of modifier bits (0.37): Python's KMOD_* are C's BK_MOD_*, which every call takes."""
    header = open(os.path.join(ROOT, "include", "brightkiln.h"), encoding="utf-8").read()
    c = {n: int(v) for n, v in re.findall(r"^#define BK_MOD_(\w+) (\d+)$", header, re.M)}
    assert c == {"SHIFT": bk.KMOD_SHIFT, "CTRL": bk.KMOD_CTRL, "ALT": bk.KMOD_ALT, "SUPER": bk.KMOD_SUPER}


def test_an_event_has_every_field_and_unused_ones_are_none():
    e = bk.Event(bk.KEYDOWN, key=bk.K_a)
    assert (e.type, e.key, e.pos, e.button, e.size, e.mods, e.text, e.rel, e.wheel, e.precise, e.repeat, e.scancode, e.path) == (
        bk.KEYDOWN, bk.K_a, None, None, None, None, None, None, None, None, None, None, None,
    )
    assert e.timer is None
    assert "key" in repr(e) and "pos" not in repr(e)


def test_input_state_without_a_window_is_a_clear_error():
    bk.display.quit()
    for call in (bk.key.get_pressed, bk.key.get_mods, bk.mouse.get_pos, bk.mouse.get_pressed, bk.mouse.in_window, lambda: bk.key.is_down(bk.K_a),
                 lambda: bk.mouse.set_visible(True), lambda: bk.mouse.set_grab(bk.GRAB_NONE), lambda: bk.key.set_repeat(True)):
        with pytest.raises(RuntimeError, match="no window is open"):
            call()


def test_bad_arguments_are_rejected_before_anything_is_sent():
    for bad in (0, 33, -1, True, 1.5, "1"):
        with pytest.raises(ValueError):
            bk.mouse.is_down(bad)  # validation happens before the window is consulted
    with pytest.raises(ValueError):
        bk.mouse.set_grab(5)


def test_a_missing_scancode_is_none_but_zero_is_a_real_scancode():
    """macOS numbers the A key 0, so 'no scancode' must be told apart from it."""
    def key_event(scancode):
        raw = bk._CEvent()
        raw.kind, raw.a, raw.b = bk.KEYDOWN, bk.K_a, scancode
        return bk._convert(raw)

    assert key_event(-1).scancode is None
    assert key_event(0).scancode == 0
    assert key_event(30).scancode == 30
