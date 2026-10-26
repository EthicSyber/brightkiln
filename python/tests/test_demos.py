"""The Python demos run end to end in both main loops and exit cleanly after a fixed number of frames.

Needs a display (e.g. xvfb-run). The GPU demo also needs a GPU window. BRIGHTKILN_REQUIRE_DISPLAY turns a
window that cannot open into a failure."""
import os
import subprocess
import sys

import pytest

import brightkiln as bk
from brightkiln import gamepad, gpu

PYTHON_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
REQUIRE = bool(os.environ.get("BRIGHTKILN_REQUIRE_DISPLAY"))

pytestmark = pytest.mark.skipif(not os.environ.get("DISPLAY") and sys.platform != "darwin", reason="needs a display (try xvfb-run)")

CASES = [
    ("bounce.py", []),
    ("bounce.py", ["--poll"]),
    ("bounce.py", ["--fps", "0"]),
    ("bounce_gpu.py", []),
    ("bounce_gpu.py", ["--poll"]),
    ("bounce_gpu.py", ["--fps", "30"]),
    ("input_demo.py", []),
    ("input_demo.py", ["--gpu"]),
    ("sprite_demo.py", []),
    ("sprite_demo.py", ["--poll"]),
    ("sprite_demo.py", ["--gpu"]),
    ("sprite_demo.py", ["--gpu", "--poll"]),
    ("actions_demo.py", []),
    ("actions_demo.py", ["--poll"]),
    ("actions_demo.py", ["--gpu"]),
    ("actions_demo.py", ["--gpu", "--poll", "--virtual"]),
]


@pytest.mark.parametrize("script,extra", CASES, ids=lambda v: " ".join(v) if isinstance(v, list) else v)
def test_demo_runs_and_exits_after_a_fixed_number_of_frames(script, extra):
    if (script == "bounce_gpu.py" or "--gpu" in extra) and not (gpu.HAS_WINDOW and gpu.is_available()):
        pytest.skip("libbrightkiln has no GPU window support")
    r = subprocess.run(
        [sys.executable, os.path.join(PYTHON_DIR, script), "--frames", "20", "--log-stalls", *extra],
        capture_output=True,
        text=True,
        timeout=120,
    )
    if r.returncode != 0 and "could not open" in r.stderr and not REQUIRE:
        pytest.skip(f"no window available here: {r.stderr.strip().splitlines()[-1]}")
    assert r.returncode == 0, r.stderr
    assert "Traceback" not in r.stderr, r.stderr
    assert "20 frames in" in r.stdout, r.stdout
    assert "main loop finished" in r.stdout and "window closed" in r.stdout, r.stdout
    assert ("polling" in r.stdout) == ("--poll" in extra), r.stdout
    if script == "sprite_demo.py":
        assert "sprite sheet: 4 frames of 32x32" in r.stdout, r.stdout
    if script == "actions_demo.py":
        assert "actions: move_x, move_y, dash, slow, quit, controls" in r.stdout, r.stdout
        # A real pad may be connected too, so only the virtual pad's own name says --virtual worked.
        assert ("virtual demo pad" in r.stdout) == ("--virtual" in extra), r.stdout


def test_gamepad_demo_shows_a_virtual_pad():
    r = subprocess.run(
        [sys.executable, os.path.join(PYTHON_DIR, "gamepad_demo.py"), "--virtual", "--frames", "20", "--log-stalls"],
        capture_output=True,
        text=True,
        timeout=120,
    )
    if r.returncode != 0 and "could not open" in r.stderr and not REQUIRE:
        pytest.skip(f"no window available here: {r.stderr.strip().splitlines()[-1]}")
    assert r.returncode == 0, r.stderr
    assert "Traceback" not in r.stderr, r.stderr
    assert "game-style polling" in r.stdout and "PadEvent(ADDED" in r.stdout and "virtual demo pad" in r.stdout, r.stdout
    assert "20 frames in" in r.stdout and "window closed" in r.stdout, r.stdout


def test_sprite_demo_draws_the_same_scene_on_the_gpu():
    """The sprite demo's scene (every kind of transform, faded copies and a clip) draws the same on a Canvas as on a
    Surface, within the usual 2 per channel for faded pixels."""
    if not (gpu.HAS_GPU and gpu.is_available()):
        pytest.skip("no GPU is available here")
    sys.path.insert(0, PYTHON_DIR)
    try:
        import sprite_demo
    finally:
        sys.path.remove(PYTHON_DIR)
    sheet = sprite_demo.make_sheet()
    for t, upside_down, direction in ((0.0, False, 1), (1.37, True, -1), (5.9, False, -1)):
        scene = sprite_demo.Scene()
        scene.upside_down, scene.dir, scene.x = upside_down, direction, 300.25 + t * 17
        surface = bk.Surface((sprite_demo.W, sprite_demo.H))
        scene.draw(surface, sheet, t)
        canvas = gpu.Canvas((sprite_demo.W, sprite_demo.H))
        scene.draw(canvas, gpu.default_context().image(sheet), t)
        a, b = surface.to_bytes(), canvas.to_bytes()
        assert len(a) == len(b)
        worst = max(abs(x - y) for x, y in zip(a, b))
        assert worst <= 2, f"t={t}: a channel differs by {worst}"
        assert canvas.get_clip() == (0, 0, sprite_demo.W, sprite_demo.H)


# ---- the actions demo's game and controls screen, without a window: made-up events and virtual pads


def _actions_game(tmp_path):
    sys.path.insert(0, PYTHON_DIR)
    try:
        import actions_demo
    finally:
        sys.path.remove(PYTHON_DIR)
    pads = gamepad.Gamepads(virtual_only=True)
    return actions_demo, actions_demo.Game(pads, str(tmp_path / "controls.txt")), pads


def _key(game, key, down=True):
    game.handle(bk.Event(bk.KEYDOWN if down else bk.KEYUP, key=key, repeat=False))
    game.step(1 / 60)


def _tap(game, *keys):
    for k in keys:
        _key(game, k)
        _key(game, k, down=False)


def _pad(game, vpad, button, down=True):
    vpad.set_button(button, down)
    game.step(1 / 60)


def _pad_tap(game, vpad, *buttons):
    for b in buttons:
        _pad(game, vpad, b)
        _pad(game, vpad, b, down=False)


def test_actions_demo_game_reads_keys_and_pads_through_actions(tmp_path):
    demo, game, pads = _actions_game(tmp_path)
    with pads, game.ctl:
        x0 = game.x
        _key(game, bk.K_d)
        for _ in range(10):
            game.step(1 / 60)
        assert game.x > x0
        _key(game, bk.K_d, down=False)
        vpad = pads.add_virtual("test pad", "playstation")
        vpad.set_stick("left", 0.0, 1.0)
        y0 = game.y
        for _ in range(10):
            game.step(1 / 60)
        assert game.y > y0 and game.pad_kind == "playstation"
        vpad.set_stick("left", 0.0, 0.0)
        _pad(game, vpad, gamepad.BUTTON_SOUTH)
        assert game.dash > 0
        _pad(game, vpad, gamepad.BUTTON_SOUTH, down=False)
        _pad_tap(game, vpad, gamepad.BUTTON_START)
        assert game.menu is not None
        _pad_tap(game, vpad, gamepad.BUTTON_EAST)
        assert game.menu is None and game.running
        _tap(game, bk.K_ESCAPE)
        assert not game.running


def test_actions_demo_controls_screen_rebinds_by_listening(tmp_path):
    demo, game, pads = _actions_game(tmp_path)
    c = game.ctl
    with pads, c:
        vpad = pads.add_virtual("test pad", "xbox")
        _tap(game, bk.K_TAB)
        menu = game.menu
        assert menu is not None and menu.sel == 0
        _tap(game, bk.K_DOWN, bk.K_DOWN)
        assert demo.MENU[menu.sel] == "dash"
        _tap(game, bk.K_RETURN)
        assert c.listening and menu.mode == "listen"
        _tap(game, bk.K_k)                                    # fresh: heard, and it fires nothing
        assert not c.listening and c.bindings("dash")[-1] == "key k" and menu.mode == "browse"
        assert "K" in c.labels("dash", "xbox") and "A" in c.labels("dash", "xbox")

        # A clash, moved: "a" leaves move_x's pair for dash.
        _tap(game, bk.K_RETURN, bk.K_a)
        assert menu.mode == "confirm" and menu.pending[2] == ["move_x"]
        _tap(game, bk.K_RETURN)
        assert "keys a d" not in c.bindings("move_x") and "key a" in c.bindings("dash")
        # Kept both, then cancelled.
        _tap(game, bk.K_RETURN, bk.K_w, bk.K_BACKSPACE)
        assert "keys w s" in c.bindings("move_y") and "key w" in c.bindings("dash")
        _tap(game, bk.K_RETURN, bk.K_s, bk.K_ESCAPE)
        assert menu.mode == "browse" and "key s" not in c.bindings("dash") and game.running
        # Esc while listening cancels.
        _tap(game, bk.K_RETURN, bk.K_ESCAPE)
        assert not c.listening and menu.mode == "browse" and game.menu is menu

        # An axis from a stick (the whole axis), from two pad buttons and from two keys.
        _tap(game, bk.K_UP, bk.K_UP)
        assert demo.MENU[menu.sel] == "move_x"
        _tap(game, bk.K_RETURN)
        vpad.set_stick("right", 0.9, 0.0)
        game.step(1 / 60)
        assert c.bindings("move_x")[-1] == "pad right_x"
        vpad.set_stick("right", 0.0, 0.0)
        _tap(game, bk.K_RETURN)
        _pad_tap(game, vpad, gamepad.BUTTON_WEST)            # held back while listening: does not clear the row
        assert c.listening and c.bindings("move_x")
        _pad_tap(game, vpad, gamepad.BUTTON_NORTH)
        assert c.bindings("move_x")[-1] == "pads west north"
        _tap(game, bk.K_RETURN, bk.K_j, bk.K_l)
        assert c.bindings("move_x")[-1] == "keys j l"
        _tap(game, bk.K_RETURN, bk.K_i)
        _pad_tap(game, vpad, gamepad.BUTTON_SOUTH)           # a key and a pad button do not make a pair
        assert menu.mode == "browse" and "must be two keys or two pad buttons" in game.log[-1]
        assert c.bindings("move_x")[-1] == "keys j l"

        # Clear a row with the pad, save, reset, load.
        _pad_tap(game, vpad, gamepad.BUTTON_WEST)
        assert c.bindings("move_x") == []
        saved_dash = c.bindings("dash")
        _pad_tap(game, vpad, *[gamepad.BUTTON_DPAD_DOWN] * 4)
        assert demo.MENU[menu.sel] == "save"
        _pad_tap(game, vpad, gamepad.BUTTON_SOUTH)
        text = (tmp_path / "controls.txt").read_text(encoding="utf-8")
        assert "axis move_x (deadzone 0.15) = none" in text
        _pad_tap(game, vpad, gamepad.BUTTON_DPAD_DOWN, gamepad.BUTTON_DPAD_DOWN, gamepad.BUTTON_SOUTH)
        assert c.bindings("dash") == ["key space", "mouse left", "pad south"] and c.bindings("move_x")
        _pad_tap(game, vpad, gamepad.BUTTON_DPAD_UP, gamepad.BUTTON_SOUTH)
        assert c.bindings("dash") == saved_dash and c.bindings("move_x") == []
        _pad_tap(game, vpad, gamepad.BUTTON_DPAD_DOWN, gamepad.BUTTON_DPAD_DOWN, gamepad.BUTTON_SOUTH)  # back
        assert game.menu is None


def test_actions_demo_controls_screen_works_with_the_mouse(tmp_path):
    demo, game, pads = _actions_game(tmp_path)
    c = game.ctl
    with pads, c:
        _tap(game, bk.K_TAB)

        def click(row, button=1, down=True):
            pos = (demo.PX + 10, demo.ROW0 + row * demo.ROWH + 5)
            game.handle(bk.Event(bk.MOUSEBUTTONDOWN if down else bk.MOUSEBUTTONUP, button=button, pos=pos))
            game.step(1 / 60)

        click(demo.MENU.index("dash"))
        assert c.listening                                   # the click that started listening is not heard
        click(demo.MENU.index("dash"), down=False)
        assert c.listening
        click(0, button=3)
        click(0, button=3, down=False)
        assert c.bindings("dash")[-1] == "mouse right" and game.menu.sel == demo.MENU.index("dash")
        click(demo.MENU.index("move_y"))
        click(demo.MENU.index("move_y"), down=False)
        click(0, button=2)
        click(0, button=2, down=False)
        assert not c.listening and "mouse" not in " ".join(c.bindings("move_y"))
        assert any("cannot steer" in line for line in game.log)
        click(demo.MENU.index("load"))                       # no file yet: a message, nothing changes
        assert any("could not load" in line for line in game.log)
        surface = bk.Surface((demo.W, demo.H))
        game.draw(surface, bk.Font(os.path.join(PYTHON_DIR, "..", "tests", "assets", "DejaVuSans.ttf")))
        click(demo.MENU.index("back"))
        assert game.menu is None


def test_actions_demo_chords_save_and_load(tmp_path):
    demo, game, pads = _actions_game(tmp_path)
    c = game.ctl
    with pads, c:
        _tap(game, bk.K_TAB)
        menu = game.menu
        _key(game, bk.K_LCTRL)
        _tap(game, bk.K_s)                                    # Ctrl+S saves, and does not also move down (S)
        assert menu.sel == 0 and (tmp_path / "controls.txt").exists()
        c.clear_bindings("dash")
        _tap(game, bk.K_o)                                    # Ctrl+O loads
        _key(game, bk.K_LCTRL, down=False)
        assert c.bindings("dash") == ["key space", "mouse left", "pad south"]
        # A chord cannot be one way of an axis; a lone modifier is heard when let go.
        _tap(game, bk.K_RETURN)
        _key(game, bk.K_LCTRL)
        _tap(game, bk.K_j)
        _key(game, bk.K_LCTRL, down=False)
        assert menu.mode == "browse" and "cannot be one way of an axis" in game.log[-1]
        _tap(game, bk.K_DOWN, bk.K_DOWN, bk.K_DOWN, bk.K_RETURN)
        assert demo.MENU[menu.sel] == "slow" and c.listening
        _tap(game, bk.K_RSHIFT)
        assert c.bindings("slow")[-1] == "key rshift"
