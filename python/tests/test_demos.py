"""The Python demos run end to end in both main loops and exit cleanly after a fixed number of frames.

Needs a display (e.g. xvfb-run). The GPU demo also needs a GPU window. BRIGHTKILN_REQUIRE_DISPLAY turns a
window that cannot open into a failure."""
import json
import math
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
    ("collide_demo.py", []),
    ("collide_demo.py", ["--poll", "--top-down"]),
    ("collide_demo.py", ["--gpu"]),
    ("collide_demo.py", ["--gpu", "--poll", "--top-down"]),
    ("tilemap_demo.py", []),
    ("tilemap_demo.py", ["--poll"]),
    ("tilemap_demo.py", ["--gpu"]),
    ("tilemap_demo.py", ["--gpu", "--poll"]),
    ("particles_demo.py", []),
    ("particles_demo.py", ["--poll"]),
    ("particles_demo.py", ["--gpu"]),
    ("particles_demo.py", ["--gpu", "--poll"]),
    ("ui_demo.py", []),
    ("ui_demo.py", ["--poll"]),
    ("ui_demo.py", ["--gpu"]),
    ("ui_demo.py", ["--gpu", "--poll"]),
    ("editor_demo.py", []),
    ("editor_demo.py", ["--poll"]),
    ("editor_demo.py", ["--gpu"]),
    ("editor_demo.py", ["--gpu", "--poll"]),
    ("editor_demo.py", ["--view"]),
    ("editor_demo.py", ["--poll", "--view"]),
    ("editor_demo.py", ["--gpu", "--view"]),
    ("editor_demo.py", ["--gpu", "--poll", "--view"]),
    ("ecs_demo.py", []),
    ("ecs_demo.py", ["--poll"]),
    ("ecs_demo.py", ["--gpu"]),
    ("ecs_demo.py", ["--gpu", "--poll"]),
    ("window_demo.py", []),
    ("window_demo.py", ["--poll"]),
    ("window_demo.py", ["--gpu"]),
    ("window_demo.py", ["--gpu", "--poll"]),
    ("window_demo.py", ["--second"]),
    ("window_demo.py", ["--gpu", "--poll", "--second"]),
    ("data_demo.py", []),
    ("data_demo.py", ["--poll"]),
    ("data_demo.py", ["--gpu"]),
    ("data_demo.py", ["--gpu", "--poll"]),
    ("audio_demo.py", ["--silent"]),
    ("audio_demo.py", ["--silent", "--poll"]),
    ("audio_demo.py", ["--silent", "--gpu"]),
    ("audio_demo.py", ["--silent", "--gpu", "--poll"]),
]


@pytest.mark.parametrize("script,extra", CASES, ids=lambda v: " ".join(v) if isinstance(v, list) else v)
def test_demo_runs_and_exits_after_a_fixed_number_of_frames(script, extra, tmp_path):
    if (script == "bounce_gpu.py" or "--gpu" in extra) and not (gpu.HAS_WINDOW and gpu.is_available()):
        pytest.skip("libbrightkiln has no GPU window support")
    r = subprocess.run(
        [sys.executable, os.path.join(PYTHON_DIR, script), "--frames", "20", "--log-stalls", *extra,
         *(["--dir", str(tmp_path / "data")] if script in ("data_demo.py", "audio_demo.py") else [])],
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
    if script == "collide_demo.py":
        assert "actions: move_x, move_y, jump, fire, drop, debug, mode, reset, quit" in r.stdout, r.stdout
        mode = "topdown" if "--top-down" in extra else "platformer"
        assert f"mode: {mode}" in r.stdout and f"mode at the end: {mode}, ticks: " in r.stdout, r.stdout
        assert ("virtual demo pad" in r.stdout) == ("--virtual" in extra), r.stdout
    if script == "tilemap_demo.py":
        assert "actions: move_x, jump, zoom_in, zoom_out, snap, background, debug, reset, quit" in r.stdout, r.stdout
        assert "level: 60x22 cells of 32" in r.stdout and "ticks: " in r.stdout, r.stdout
        assert "solid rectangles from the level's tiles" in r.stdout, r.stdout
    if script == "particles_demo.py":
        assert ("actions: move_x, move_y, explode, local, fountain, snow, zoom_in, zoom_out, replay, presets, collide, "
                "reset, quit" in r.stdout), r.stdout
        assert "particles: seed 2027" in r.stdout and "explosions: 0, particles: " in r.stdout, r.stdout
    if script == "ui_demo.py":
        assert ("actions: move_x, move_y, boost, menu, theme, scale, quit, reload, debug, ui_up, ui_down, ui_left, "
                "ui_right, ui_accept, ui_back" in r.stdout), r.stdout
        assert "theme: dark, scale: 1" in r.stdout, r.stdout
    if script == "editor_demo.py":
        assert "panels: outliner, game, objects, notes, props" in r.stdout, r.stdout
        assert "actions: move_x, move_y, next, layout, float, delete, save, load, quit, view" in r.stdout, r.stdout
        # The second view opens before the loop and closes after it, in either loop.
        assert ("view window opened (id " in r.stdout) == ("--view" in extra), r.stdout
        assert ("view window closed" in r.stdout) == ("--view" in extra), r.stdout
        assert "entities: 11, objects: 8, selected: sun, layout: 1" in r.stdout, r.stdout
    if script == "ecs_demo.py":
        assert "actions: move_x, move_y, fire, detach, save, load, reset, quit" in r.stdout, r.stdout
        assert ("systems: steer, patrol, fire, velocity, physics, transforms, hits, deaths, lifetime, flash, sparkle, "
                "score, waves, animation, cleanup, emitters, camera" in r.stdout), r.stdout
        assert "wave 1" in r.stdout and "score: 0, wave: 1, ticks: " in r.stdout, r.stdout
    if script == "window_demo.py":
        assert ("actions: borderless, exclusive, maximize, windowed, back, follow, vsync, second, cursor"
                in r.stdout), r.stdout
        assert "monitors: " in r.stdout and ", video modes: " in r.stdout, r.stdout
        # The second window opens before the loop and closes after it, in either loop.
        assert ("second window opened (id " in r.stdout) == ("--second" in extra), r.stdout
        assert ("second window closed" in r.stdout) == ("--second" in extra), r.stdout
        assert "mode: windowed, follow: on, drops: 0, cursor: auto" in r.stdout, r.stdout
    if script == "data_demo.py":
        assert "actions: prev_file, next_file, formats, stream, bad, world, write, reset, quit" in r.stdout, r.stdout
        assert "files: entities.json, tiles.csv, settings.xml" in r.stdout, r.stdout
        assert "file: entities.json, edits: 0, streamed: 0, errors shown: 0" in r.stdout, r.stdout
        assert sorted(os.listdir(tmp_path / "data")) == ["bad", "entities.json", "settings.xml", "tiles.csv"]
    if script == "audio_demo.py":
        assert "audio: silent output at 48000 Hz, 2 channels" in r.stdout, r.stdout
        assert ("actions: move_x, move_y, jump, music, pause, underwater, echo, hum, louder, quieter, quit"
                in r.stdout), r.stdout
        assert "pads: kick (1), snare (2), hat (3), drone (4)" in r.stdout, r.stdout
        assert "music: playing, coins: 0, jumps: 0, ticks: " in r.stdout, r.stdout
        assert os.listdir(tmp_path / "data") == ["music.wav"]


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

        def click(row, button=1):
            """A whole click (press and release) on a row's button: UI buttons click on release."""
            pos = (demo.PX + 10, demo.ROW0 + row * demo.ROWH + 5)
            for down in (True, False):
                game.handle(bk.Event(bk.MOUSEBUTTONDOWN if down else bk.MOUSEBUTTONUP, button=button, pos=pos))
                game.step(1 / 60)

        click(demo.MENU.index("dash"))
        assert c.listening                                   # the click that started listening is not heard
        assert game.menu.sel == demo.MENU.index("dash")
        click(0, button=3)                                   # heard; a click elsewhere does not pick that row
        assert c.bindings("dash")[-1] == "mouse right" and game.menu.sel == demo.MENU.index("dash")
        assert not c.listening and game.menu.mode == "browse"
        click(demo.MENU.index("move_y"))
        click(0, button=2)
        assert not c.listening and "mouse" not in " ".join(c.bindings("move_y"))
        assert any("cannot steer" in line for line in game.log)
        click(demo.MENU.index("load"))                       # no file yet: a message, nothing changes
        assert any("could not load" in line for line in game.log)
        surface = bk.Surface((demo.W, demo.H))
        game.draw(surface, bk.Font.builtin())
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


# ---- the collision demo's game, without a window: made-up key events and whole 1/60 s steps


def _collide_game(mode="platformer"):
    sys.path.insert(0, PYTHON_DIR)
    try:
        import collide_demo
    finally:
        sys.path.remove(PYTHON_DIR)
    return collide_demo, collide_demo.Game(mode)


def _press(game, *keys, down=True):
    for k in keys:
        game.handle(bk.Event(bk.KEYDOWN if down else bk.KEYUP, key=k, repeat=False))


def _run(game, ticks, keys=(), each=None):
    """Holds `keys` for `ticks` steps, calling `each(game)` after every step."""
    _press(game, *keys)
    for _ in range(ticks):
        game.step(1 / 60)
        if each:
            each(game)
    _press(game, *keys, down=False)
    game.step(0.0)  # takes the key-up edges without a tick


def test_collide_demo_player_lands_and_stops_at_a_wall():
    demo, game = _collide_game()
    with game.world, game.ctl:
        _run(game, 60)
        p = game.shape()
        assert game.grounded and game.on_floor and game.floor_normal == (0.0, -1.0)
        assert 539.9 < p.max[1] < 540.0
        walls = []
        _run(game, 150, [bk.K_LEFT], lambda g: walls.append(g.on_wall))
        p = game.shape()
        assert 20.0 < p.x < 20.05 and any(walls) and game.grounded


def test_collide_demo_climbs_the_gentle_slope_but_not_the_steep_one():
    demo, game = _collide_game()
    with game.world, game.ctl:
        game.place(500, 521)
        _run(game, 10)
        normals, tops = [], []
        _run(game, 300, [bk.K_RIGHT], lambda g: (normals.append(g.floor_normal), tops.append(g.shape().max[1])))
        slope = [n for n in normals if n and abs(n[1] + math.cos(math.radians(30))) < 1e-3]
        assert slope, "never stood on the 30 degree slope"
        assert min(tops) < 440.05, "never reached the plateau"
        p = game.shape()  # then off the plateau and into the 60 degree slope, which stops it
        assert p.max[1] > 539.9 and 849.9 < p.max[0] < 851, p
        assert game.on_floor and game.floor_normal == (0.0, -1.0)


def test_collide_demo_ceiling_stops_a_jump():
    demo, game = _collide_game()
    with game.world, game.ctl:
        game.place(380, 521)  # under the low block, whose bottom is at y 450
        _run(game, 10)
        ceilings, tops = [], []
        _run(game, 30, [bk.K_SPACE], lambda g: (ceilings.append(g.on_ceiling), tops.append(g.shape().y)))
        assert any(ceilings) and min(tops) > 449.98
        _run(game, 60)
        assert game.grounded


def test_collide_demo_rides_the_moving_platform():
    demo, game = _collide_game()
    with game.world, game.ctl:
        plat = game.platform.shape
        game.place(plat.center[0], plat.y - 18.5)
        _run(game, 2)
        assert game.grounded and game.ground_id == game.platform.id
        offset = game.shape().x - game.platform.shape.x
        x0 = game.platform.shape.x
        _run(game, 90)
        assert abs(game.platform.shape.x - x0) > 40
        assert abs(game.shape().x - game.platform.shape.x - offset) < 0.01
        assert game.grounded and game.ground_id == game.platform.id


def test_collide_demo_bullet_hits_the_first_shape_in_its_path():
    demo, game = _collide_game()
    with game.world, game.ctl:
        _run(game, 60)
        _run(game, 1, [bk.K_x])
        _run(game, 60)
        assert game.last_bullet_hit == game.level[6]  # the slope, not anything behind it
        assert not game.bullets


def test_collide_demo_top_down_slides_and_never_ends_inside_anything():
    demo, game = _collide_game("topdown")
    with game.world, game.ctl:
        game.place(40, 300)
        xs = []
        _run(game, 60, [bk.K_LEFT, bk.K_DOWN], lambda g: xs.append(g.shape().center[0]))
        x, y = game.shape().center
        assert all(abs(v - 34) < 0.05 for v in xs[5:]) and y > 330 and game.on_wall  # slid down the left wall

        def check(g):
            assert not g.on_floor and not g.on_ceiling and g.floor_normal is None
            assert g.world.query_shape(g.shape(), ignore=g.player, mask=demo.LEVEL) == []

        route = [([bk.K_RIGHT], 150), ([bk.K_UP], 80), ([bk.K_RIGHT, bk.K_DOWN], 120), ([bk.K_RIGHT], 200),
                 ([bk.K_DOWN, bk.K_LEFT], 160), ([bk.K_LEFT], 200), ([bk.K_UP], 200), ([bk.K_RIGHT, bk.K_UP], 200)]
        for keys, ticks in route:
            _run(game, ticks, keys, check)
        game.place(700, 322)  # the corridor: 44 pixels for a 28 pixel player
        _run(game, 100, [bk.K_RIGHT], check)
        assert game.shape().center[0] > 900


def test_collide_demo_switches_modes_and_debug_view():
    demo, game = _collide_game()
    with game.world, game.ctl:
        old = game.player
        _run(game, 1, [bk.K_F1])
        assert not game.debug
        _run(game, 1, [bk.K_TAB])
        assert game.mode == "topdown" and game.player.id > old.id and old not in game.world and not old.alive
        _run(game, 1, [bk.K_r])
        assert game.mode == "topdown"
        _run(game, 1, [bk.K_TAB])
        assert game.mode == "platformer"


def _overlap(shape, others):
    """The deepest overlap between `shape` and any of `others` (0 when apart or only touching)."""
    return max([k.depth for k in (shape.collide(o) for o in others) if k is not None], default=0.0)


def test_collide_demo_drops_crates_and_balls_that_settle_on_the_level():
    demo, game = _collide_game()
    with game.world, game.ctl:
        for x in (100, 240, 420, 680, 760, 900):
            game.place(x, 100)  # a crate or ball drops from the top above the player
            _run(game, 1, [bk.K_b])
        game.place(40, 521)  # then out of the way
        kinds = [b.data for b in game.dropped]
        assert kinds == [demo.CRATE, demo.BALL] * 3
        assert all(b.kind == "dynamic" and b.restitution > 0 for b in game.dropped)
        _run(game, 420)
        level = [b.shape for b in game.level]
        riders = {k.b for k in game.world.contacts() if k.a == game.platform}
        assert riders, "one landed on the moving platform"
        for b in game.dropped:
            vx, vy = b.velocity
            if b in riders:  # carried along by the platform's friction
                vx -= game.platform.velocity[0]
            assert abs(vx) < 5 and abs(vy) < 5, (b, b.velocity)  # at rest
            assert _overlap(b.shape, level) < 1.0, b  # on the level, not sunk into it
            assert 0 < b.position[0] < demo.W and b.position[1] < 540


def test_collide_demo_player_walks_through_and_pushes_a_crate():
    demo, game = _collide_game()
    with game.world, game.ctl:
        game.place(100, 521)
        _run(game, 10)
        _run(game, 1, [bk.K_b])
        crate = game.dropped[-1]
        crate.position, crate.velocity = (160, 526), (0, 0)
        _run(game, 20)
        x0 = crate.position[0]
        _run(game, 60, [bk.K_RIGHT])
        px = game.shape().center[0]
        assert px > 330, "the crate must not stop the player: its slide only sees the level"
        assert crate.position[0] > x0 + 150 and crate.position[0] > px + 15, (crate.position, px)
        assert crate.position[1] > 500  # pushed along the ground, not launched


def test_collide_demo_collects_a_coin_once_and_it_pushes_nothing():
    demo, game = _collide_game()
    with game.world, game.ctl:
        coin = game.coins[0]
        assert coin.sensor and coin.layers() == (demo.PICKUPS, demo.HERO)
        game.place(130, 411.9)  # standing on the ledge, its head in the coin
        _run(game, 5)
        assert game.score == 1 and not coin.alive and len(game.coins) == 4
        assert abs(game.shape().center[0] - 130) < 1e-3
        _run(game, 30)
        assert game.score == 1


def test_collide_demo_bullets_pass_coins_and_knock_crates():
    demo, game = _collide_game("topdown")
    with game.world, game.ctl:
        game.place(60, 300)
        _run(game, 1, [bk.K_b])
        crate = game.dropped[-1]
        crate.position, crate.velocity = (300, 300), (0, 0)
        coin = game.coins[0]  # at (150, 300): in the bullet's path
        _run(game, 1, [bk.K_x])
        _run(game, 30)
        assert game.last_bullet_hit == crate and coin.alive
        assert crate.position[0] > 320


def test_collide_demo_keeps_at_most_24_dropped_bodies():
    demo, game = _collide_game()
    with game.world, game.ctl:
        before = len(game.world)
        first = []
        for i in range(30):
            _run(game, 1, [bk.K_b])
            b = game.dropped[-1]
            first.append(b)
            b.position = (50 + (i % 10) * 45, 100 + (i // 10) * 40)
        assert len(game.dropped) == demo.MAX_DROPPED and len(game.world) == before + demo.MAX_DROPPED
        assert not any(b.alive for b in first[:6]) and all(b.alive for b in first[6:])
        _run(game, 1, [bk.K_r])
        assert len(game.world) == before and game.dropped == [] and game.score == 0


def test_collide_demo_same_inputs_same_game():
    def play():
        demo, game = _collide_game()
        with game.world, game.ctl:
            for keys, ticks in [([bk.K_b], 1), ([bk.K_RIGHT], 30), ([bk.K_b], 1), ([], 40), ([bk.K_x], 1),
                                ([bk.K_LEFT, bk.K_SPACE], 50), ([bk.K_b], 1), ([], 90)]:
                _run(game, ticks, keys)
            return [(b.id, b.position, b.velocity) for b in game.world], game.score

    assert play() == play()


def test_collide_demo_draws_the_same_on_the_gpu():
    """The debug view (cells, outlines, contacts, hits, a ray, a spark and text) draws the same on a Canvas as on a
    Surface, within 2 per channel."""
    if not (gpu.HAS_GPU and gpu.is_available()):
        pytest.skip("no GPU is available here")
    demo, game = _collide_game()
    font = bk.Font.builtin()
    with game.world, game.ctl:
        game.mouse = (700, 230)
        _run(game, 40, [bk.K_RIGHT])
        _run(game, 1, [bk.K_x])
        _run(game, 1, [bk.K_b])
        _run(game, 12)
        for mode in ("platformer", "topdown"):
            if mode == "topdown":
                _run(game, 1, [bk.K_TAB])
                _run(game, 20, [bk.K_RIGHT, bk.K_DOWN])
            surface = bk.Surface((demo.W, demo.H))
            game.draw(surface, font)
            canvas = gpu.Canvas((demo.W, demo.H))
            game.draw(canvas, font)
            a, b = surface.to_bytes(), canvas.to_bytes()
            worst = max(abs(x - y) for x, y in zip(a, b))
            assert len(a) == len(b) and worst <= 2, f"{mode}: a channel differs by {worst}"


# ---- the tilemap demo's game, without a window


def _tilemap_game():
    sys.path.insert(0, PYTHON_DIR)
    try:
        import tilemap_demo
    finally:
        sys.path.remove(PYTHON_DIR)
    return tilemap_demo, tilemap_demo.Game()


def _settle(game, ticks=30):
    _run(game, ticks)


def test_tilemap_demo_level_is_tile_text_with_turned_tiles():
    from brightkiln import tiles

    demo, game = _tilemap_game()
    try:
        level = game.level
        assert (level.width, level.height, level.tile_size) == (60, 22, (32.0, 32.0))
        ids = level.tiles()
        flagged = {i & ~tiles.FRAME_MASK for i in ids if tiles.tile_frame(i) is not None}
        # plain, mirrored both ways, turned both ways and the corner's four mirrors are all used
        for f in (0, tiles.FLIP_X, tiles.FLIP_Y, tiles.FLIP_X | tiles.FLIP_Y, tiles.FLIP_X | tiles.DIAG,
                  tiles.FLIP_Y | tiles.DIAG):
            assert f in flagged, hex(f)
        assert level.get(21, 20) == 1 | tiles.FLIP_X | tiles.DIAG  # grass on a wall facing right
        again = tiles.TileLayer.from_text(level.to_text())
        assert again.tiles() == ids and again.tile_size == level.tile_size
        again.close()
        with open(demo.LEVEL_PATH, encoding="utf-8") as f:
            assert tiles.TileLayer.from_text(f.read()).tiles() == ids
        # the collider's rectangles cover exactly the solid cells, and are static bodies it owns in the world
        rects = game.walls.rects()
        solid = sum(1 for i in ids if tiles.tile_frame(i) in demo.SOLID)
        assert sum(r.w * r.h for r in rects) == solid * 32 * 32
        assert len(rects) < solid  # merged
        assert len(game.world) == len(rects) + 1  # and the player
        for i, r in zip(game.walls.ids(), rects):
            b = game.world.body(i)
            assert b.kind == "static" and game.walls.owns(i) and b.shape.aabb() == r
        assert not game.walls.owns(game.player.id)
        assert all(r.x // 512 == (r.x + r.w - 1) // 512 for r in rects)  # never across a chunk's edge
        assert game.bg.opacity == 150 and game.bg.get(5, 3) == tiles.tile_id(demo.CLOUD, flip_x=True)
    finally:
        game.close()


def test_tilemap_demo_camera_follows_with_a_dead_zone_inside_the_bounds():
    demo, game = _tilemap_game()
    try:
        cam = game.cam
        _settle(game)
        start = cam.center
        b = game.level.world_bounds
        _run(game, 20, [bk.K_RIGHT])  # a short walk stays inside the dead zone: the camera does not move
        assert cam.center == start
        lags = []

        def check(g):
            seen = g.cam.visible_world
            assert seen.x >= b.x - 1e-3 and seen.max[0] <= b.max[0] + 1e-3  # never past the level
            assert seen.y >= b.y - 1e-3 and seen.max[1] <= b.max[1] + 1e-3
            lags.append(g.player.position[0] - g.cam.center[0])

        _run(game, 140, [bk.K_RIGHT], each=check)  # up to the edge of the crumbling bridge, not onto it
        assert cam.center[0] > start[0] + 100  # it followed
        assert max(lags) > demo.DEAD_ZONE[0] / 2 + 5  # behind the dead zone's edge while catching up
        _run(game, 120)  # standing still: it settles on the dead zone's edge
        lag = game.player.position[0] - cam.center[0]
        assert abs(lag - demo.DEAD_ZONE[0] / 2) < 0.5
    finally:
        game.close()


def test_tilemap_demo_zooms_about_the_mouse_and_clamps():
    demo, game = _tilemap_game()
    try:
        cam = game.cam
        game.place(900, 300)
        _settle(game, 60)
        mouse = (500, 300)
        game.handle(bk.Event(bk.MOUSEMOTION, pos=mouse, rel=(0, 0)))
        under = cam.screen_to_world(mouse)
        _run(game, 1, [bk.K_EQUALS])
        assert abs(cam.zoom - demo.ZOOM_STEP) < 1e-4
        after = cam.screen_to_world(mouse)
        assert abs(after[0] - under[0]) < 1 and abs(after[1] - under[1]) < 1  # within pixel snapping
        game.handle(bk.Event(bk.MOUSEWHEEL, wheel=(0.0, 20.0), precise=False, pos=mouse))
        game.step(0.0)
        assert cam.zoom == demo.ZOOM_MAX
        for _ in range(20):
            _run(game, 1, [bk.K_MINUS])
        assert cam.zoom == demo.ZOOM_MIN
        seen, b = cam.visible_world, game.level.world_bounds
        assert abs(seen.x - b.x) < 1e-3 or seen.w < b.w  # zoomed out, the view is inside or centred on the level
        assert abs(seen.center[1] - b.center[1]) < 1e-3  # the level is shorter than the view: centred
        _run(game, 1, [bk.K_p])
        assert not cam.pixel_snap
    finally:
        game.close()


def test_tilemap_demo_hard_landing_shakes_the_camera_the_same_each_time():
    def drop():
        demo, game = _tilemap_game()
        try:
            game.place(400, 100)  # high above the ground
            offsets = []
            _run(game, 90, each=lambda g: offsets.append(g.cam.shake_offset))
            assert game.landings == 1 and game.grounded
            assert any(o != (0.0, 0.0) for o in offsets)
            assert not game.cam.is_shaking  # it died away
            _run(game, 1, [bk.K_SPACE])  # a hop lands softly: no shake
            _run(game, 60)
            assert game.landings == 1
            return offsets
        finally:
            game.close()

    assert drop() == drop()


def test_tilemap_demo_secret_room_cover_fades_out_and_hides():
    demo, game = _tilemap_game()
    try:
        game.place(1600, 590)
        _settle(game, 30)
        assert game.cover.opacity == 0 and not game.cover.visible
        assert "found the secret room" in " ".join(game.log)
        game.place(1300, 300)
        _run(game, 1)
        assert game.cover.visible and 0 < game.cover.opacity < 255  # fading back in
        _settle(game, 30)
        assert game.cover.opacity == 255
    finally:
        game.close()


def _crumbled(game, cells):
    return all(game.level.get(*c) == 0 for c in cells)


def test_tilemap_demo_crumble_bridge_falls_and_the_chasm_sends_you_back():
    from brightkiln import tiles

    demo, game = _tilemap_game()
    try:
        bridge = [(22, 19), (23, 19), (24, 19)]
        assert all(tiles.tile_frame(game.level.get(*c)) == demo.CRUMBLE for c in bridge)
        before = game.walls.rects()
        ids = game.walls.ids()
        game.place(23 * 32 + 16, 590)  # standing on the middle of the bridge
        _run(game, 8)  # lands; the block starts to crumble
        assert (23, 19) in game.crumbling and game.grounded
        frames = set()
        _run(game, demo.CRUMBLE_TICKS - 8, each=lambda g: frames.add(g.level.get(23, 19)))
        assert frames == {tiles.tile_id(demo.CRUMBLE), tiles.tile_id(demo.CRUMBLE, flip_x=True)}  # it shivers
        assert game.walls.rects() == before  # a shiver changes no rectangle
        _run(game, 6)
        assert _crumbled(game, [(23, 19)]) and (23, 19) in game.gone
        after = game.walls.rects()
        assert after != before
        assert sum(r.w * r.h for r in before) - sum(r.w * r.h for r in after) == 32 * 32
        kept = set(game.walls.ids()) & set(ids)  # only the bridge's chunk was replaced: the others kept their ids
        assert len(kept) >= len(ids) - 8
        _run(game, 60)  # down the chasm and out of the level
        assert game.deaths == 1 and "fell into the chasm! back to the checkpoint" in game.log
        assert abs(game.player.position[0] - demo.START[0]) < 1e-3
        assert all(game.level.get(*c) == tiles.tile_id(demo.CRUMBLE) for c in bridge)  # grown back at once
        assert game.walls.rects() == before and not game.crumbling and not game.gone
    finally:
        game.close()


def test_tilemap_demo_running_over_the_bridge_is_safe():
    demo, game = _tilemap_game()
    try:
        game.place(20 * 32, 590)
        _settle(game, 10)
        _run(game, 50, [bk.K_RIGHT])  # across, faster than it crumbles
        assert game.deaths == 0 and game.player.position[0] > 25 * 32 and game.grounded
        _run(game, demo.CRUMBLE_TICKS + 2)
        assert _crumbled(game, [(23, 19), (24, 19)])  # behind the player
    finally:
        game.close()


def test_tilemap_demo_crumbled_block_regrows_only_when_the_player_is_out_of_the_way():
    from brightkiln import tiles

    demo, game = _tilemap_game()
    try:
        cell, spot = (53, 8), (53 * 32 + 16, 8 * 32 - 14)  # on the attic's roof
        game.place(*spot)
        _run(game, demo.CRUMBLE_TICKS + 3)
        assert _crumbled(game, [cell])
        inside = game.level.cell_rect(*cell).center
        _run(game, demo.REGROW_TICKS + 30, each=lambda g: g.place(*inside))  # held where the block was
        assert _crumbled(game, [cell]) and game.gone[cell] == 0
        game.place(53 * 32 + 16, 10 * 32 + 16)  # down in the attic, out of the way
        _run(game, 1)
        assert game.level.get(*cell) == tiles.tile_id(demo.CRUMBLE) and cell not in game.gone
        assert game.walls.rects() == tiles.TileCollider(game.level, demo.SOLID, demo.CHUNK).rects()  # as if fresh
    finally:
        game.close()


def test_tilemap_demo_crumbling_roof_drops_into_the_hidden_attic():
    demo, game = _tilemap_game()
    try:
        game.place(53 * 32 + 16, 8 * 32 - 14)
        _settle(game, demo.CRUMBLE_TICKS + 40)
        x, y = game.player.position
        assert 9 * 32 < y < 11 * 32 and game.grounded and game.deaths == 0  # in the attic
        assert game.attic_cover.opacity == 0 and "found the hidden attic" in " ".join(game.log)
        assert game.score == 0
        _run(game, 40, [bk.K_RIGHT])  # the coin, then the hole down into the secret room
        _settle(game, 60)
        assert game.score == 1 and game.player.position[1] > 17 * 32 and not game.cover.visible
    finally:
        game.close()


def test_tilemap_demo_spikes_send_you_back_to_the_checkpoint():
    demo, game = _tilemap_game()
    try:
        game.place(26 * 32 + 16, 590)  # at the flag
        _run(game, 2)
        assert game.checkpoint == (26 * 32 + 16, demo.START[1]) and "checkpoint at cell (26, 18)" in game.log
        game.place(29 * 32 + 16, 560)  # over the gap between two stepping stones
        _settle(game, 30)
        assert game.deaths == 1 and "ouch, spikes! back to the checkpoint" in game.log
        assert abs(game.player.position[0] - game.checkpoint[0]) < 1e-3
        game.place(30 * 32 + 16, 590)  # on a stepping stone: it holds, then drops you onto the spikes
        _settle(game, 10)
        assert game.deaths == 1 and game.grounded
        _settle(game, demo.CRUMBLE_TICKS + 20)
        assert game.deaths == 2
        _run(game, 1, [bk.K_r])
        assert game.deaths == 0 and game.checkpoint == demo.START
    finally:
        game.close()


def test_tilemap_demo_parallax_backdrops_scroll_slower():
    demo, game = _tilemap_game()
    try:
        cam = game.cam
        game.place(900, 590)
        _settle(game, 120)
        level_point, far_point, cloud_point = (900.0, 400.0), (300.0, 300.0), demo.DISTANT_CLOUDS[3]

        def screen():
            return (cam.world_to_screen(level_point)[0], game.backdrop(demo.FAR).world_to_screen(far_point)[0],
                    game.backdrop(demo.DISTANT).world_to_screen(cloud_point)[0])

        a = screen()
        cam.scroll((200.0, 0.0))
        b = screen()
        moved = [x - y for x, y in zip(a, b)]
        assert moved == [200.0, 100.0, 50.0], moved
        assert game.far.visible
        _run(game, 1, [bk.K_b])
        assert not game.far.visible and not game.bg.visible
    finally:
        game.close()


def test_tilemap_demo_coins_are_culled_and_collected():
    demo, game = _tilemap_game()
    try:
        surface = bk.Surface((demo.W, demo.H))
        font = bk.Font.builtin()
        game.draw(surface, font)
        assert 0 < game.shown < len(game.coins)  # the far coins were skipped
        game.place(1500, 590)
        _settle(game, 10)
        assert game.score == 1
    finally:
        game.close()


def test_tilemap_demo_click_names_the_tile_and_keys_toggle_layers():
    from brightkiln import tiles

    demo, game = _tilemap_game()
    try:
        _settle(game)
        cell = (21, 20)
        center = game.level.cell_rect(*cell).center
        pos = tuple(int(v) for v in game.cam.world_to_screen(center))
        game.handle(bk.Event(bk.MOUSEBUTTONDOWN, button=1, pos=pos))
        assert game.log[-1] == f"cell {cell}: id {1 | tiles.FLIP_X | tiles.DIAG:#x}, frame 0, flags xd", game.log
        game.handle(bk.Event(bk.MOUSEBUTTONDOWN, button=1, pos=(100, 60)))
        assert game.log[-1].endswith(": empty"), game.log
        _run(game, 1, [bk.K_b])
        assert not game.bg.visible
        _run(game, 1, [bk.K_F1])
        assert game.debug
        _run(game, 1, [bk.K_r])
        assert game.bg.visible and game.cam.zoom == 1.0
    finally:
        game.close()


def test_tilemap_demo_same_inputs_same_game():
    def play():
        demo, game = _tilemap_game()
        try:
            for keys, ticks in [([bk.K_RIGHT], 90), ([bk.K_RIGHT, bk.K_SPACE], 30), ([bk.K_EQUALS], 1), ([], 40),
                                ([bk.K_LEFT], 50)]:
                _run(game, ticks, keys)
            return game.player.position, game.cam.center, game.cam.zoom, game.cam.origin, game.score
        finally:
            game.close()

    assert play() == play()


def test_tilemap_demo_draws_the_same_on_the_gpu():
    """Tile layers (one faded, one fading), parallax backdrops, a shivering block, sprites, the player, the debug view
    and text draw the same on a Canvas as on a Surface, within 2 per channel, snapped and not, at fractional zooms and
    while shaking."""
    if not (gpu.HAS_GPU and gpu.is_available()):
        pytest.skip("no GPU is available here")
    demo, game = _tilemap_game()
    font = bk.Font.builtin()
    try:
        game.debug = True
        scenes = [lambda g: _settle(g), lambda g: (g.place(1400, 590), _settle(g, 4)),
                  lambda g: (_run(g, 1, [bk.K_EQUALS]), _run(g, 1, [bk.K_p])),
                  lambda g: (g.place(500, 100), _run(g, 50)),
                  lambda g: (g.place(23 * 32 + 16, 590), _run(g, 8)),
                  lambda g: (_run(g, 2, [bk.K_MINUS]), g.place(1650, 590), _settle(g, 20))]
        for i, scene in enumerate(scenes):
            scene(game)
            surface = bk.Surface((demo.W, demo.H))
            game.draw(surface, font)
            canvas = gpu.Canvas((demo.W, demo.H))
            game.draw(canvas, font)
            a, b = surface.to_bytes(), canvas.to_bytes()
            worst = max(abs(x - y) for x, y in zip(a, b))
            assert len(a) == len(b) and worst <= 2, f"scene {i}: a channel differs by {worst}"
    finally:
        game.close()


def test_tilemap_demo_landing_puffs_dust_the_same_each_time():
    def drop():
        demo, game = _tilemap_game()
        try:
            game.place(400, 300)
            counts = []
            _run(game, 100, each=lambda g: counts.append(g.dust.particle_count()))
            assert game.grounded and max(counts) >= 20  # a big puff on a hard landing...
            assert counts[-1] == 0 and len(game.dust) == 0  # ...gone by itself
            hop = []
            _run(game, 1, [bk.K_SPACE])  # a hop lands slower: a smaller puff
            _run(game, 100, each=lambda g: hop.append(g.dust.particle_count()))
            assert 0 < max(hop) < max(counts) and hop[-1] == 0
            return counts + hop
        finally:
            game.close()

    assert drop() == drop()


def test_tilemap_demo_crumbling_block_throws_debris_and_coins_sparkle():
    demo, game = _tilemap_game()
    try:
        game.place(23 * 32 + 16, 590)  # on the bridge
        _run(game, 8)  # lands softly: no dust
        assert game.dust.particle_count() == 0
        _run(game, demo.CRUMBLE_TICKS - 2)
        assert (23, 19) in game.gone and game.dust.particle_count() == 14
        assert any(p.pos[1] > 19 * 32 for p in game.dust.particles())  # debris falling out of the cell
        game.place(1500, 590)
        before = len(game.coins)
        _run(game, 1)
        assert len(game.coins) == before - 1 and game.sparkle.particle_count() == 16
        _run(game, 60)
        assert len(game.sparkle) == 0
        _run(game, 1, [bk.K_r])  # a reset starts the effects afresh
        assert game.particle_count() == 0
    finally:
        game.close()


# ---- the particles demo's game, without a window


def _particles_game():
    sys.path.insert(0, PYTHON_DIR)
    try:
        import particles_demo
    finally:
        sys.path.remove(PYTHON_DIR)
    return particles_demo, particles_demo.Game()


def _click(game, pos):
    game.handle(bk.Event(bk.MOUSEBUTTONDOWN, button=1, pos=pos))


def test_particles_demo_flame_is_carried_in_local_space_and_trails_in_world_space():
    demo, game = _particles_game()
    try:
        _run(game, 30)
        _run(game, 40, [bk.K_RIGHT])
        fx, fy = game.flame_spot()
        assert game.fire.count() > 20 and game.space == "local"
        assert all(abs(p.pos[0] - fx) < 40 for p in game.fire.particles())  # carried along
        _run(game, 1, [bk.K_l])
        assert game.space == "world" and "flame in world space" in game.log
        _run(game, 40, [bk.K_RIGHT])
        fx, _ = game.flame_spot()
        assert any(p.pos[0] < fx - 60 for p in game.fire.particles())  # left behind: a trail
        assert game.fire.config.space == "world"
    finally:
        game.close()


def test_particles_demo_explosions_are_one_shots_that_remove_themselves():
    demo, game = _particles_game()
    try:
        _run(game, 2)
        assert game.counts()["one-shots"] == 0
        _run(game, 1, [bk.K_SPACE])
        _click(game, (700, 300))
        _run(game, 1)
        n = game.counts()
        assert game.explosions == 2 and n["one-shots"] == 4 and n["sparks"] > 100 and n["smoke"] == 16
        _run(game, 120)
        n = game.counts()
        assert n["one-shots"] == 0 and n["sparks"] == 0 and n["smoke"] == 0 and n["fire"] > 0
        _click(game, (5, 10))  # on the HUD, outside the view: nothing
        _run(game, 1)
        assert game.explosions == 2
    finally:
        game.close()


def test_particles_demo_fountain_plays_frames_and_toggles():
    demo, game = _particles_game()
    try:
        style, _ = game.look(bk.Surface((1, 1)))
        assert style.frames == 4 and style.image is game.drops and len(style.sheet) == 4
        _run(game, 60)
        assert game.fountain.count() > 50
        _run(game, 1, [bk.K_f])
        assert not game.fountain.is_emitting()
        _run(game, 90)
        assert game.fountain.count() == 0
        _run(game, 1, [bk.K_f])
        assert game.fountain.is_emitting()
    finally:
        game.close()


def test_particles_demo_snow_is_made_above_the_view_and_stays_in_the_world():
    def above_view(g):
        v, (x, y) = g.cam.visible_world, g.snow.position
        return abs(x - v.center[0]) < 1e-3 and abs(y - (v.y - 20)) < 1e-3

    demo, game = _particles_game()
    still = demo.Game()
    try:
        assert game.snow.count() > 100 and above_view(game)  # it starts already snowing
        _run(game, 90, [bk.K_RIGHT])  # the camera scrolls, and the emitter with it...
        _run(still, 90)
        assert game.cam.center[0] > still.cam.center[0] + 50 and above_view(game)
        # ...but flakes already made stay where they are in the world: the oldest are where they are in a game whose
        # camera stood still.
        assert game.snow.particles()[:50] == still.snow.particles()[:50]
        assert game.snow.particles()[-1] != still.snow.particles()[-1]  # new ones come from the moved emitter
        _run(game, 1, [bk.K_n])
        assert not game.snow.is_emitting() and "snow off" in game.log
    finally:
        game.close()
        still.close()


def test_particles_demo_particles_collide_with_the_level_and_c_toggles_it():
    demo, game = _particles_game()
    try:
        assert game.collide_on
        _run(game, 120)
        assert game.hits > 0
        top = demo.BASIN[1]
        fx = demo.FOUNTAIN_AT[0]
        # Drops stay above the basin and the ground; snow rests on top of the ground, never below it.
        assert all(p.pos[1] < demo.GROUND for p in game.snow.particles())
        assert all(p.pos[1] < top or abs(p.pos[0] - fx) > 40 for p in game.fountain.particles())
        game.clicks.append((1080.0, 360.0))  # an explosion just above the ledge (off screen, so not a real click)
        _run(game, 40)
        sparks = [p for p in game.glow.particles() if p.pos[0] > 900]  # not the flame, which is at the torch
        assert sparks and not any(1000 < p.pos[0] < 1160 and 380 < p.pos[1] < 396 for p in sparks)  # none inside it
        _run(game, 1, [bk.K_c])
        assert not game.collide_on and "collision off" in game.log
        _run(game, 240)
        assert any(p.pos[1] > demo.GROUND for p in game.snow.particles())  # now flakes fall through the ground
    finally:
        game.close()


def test_particles_demo_replay_gives_the_same_frame():
    def play(game):
        _run(game, 20, [bk.K_RIGHT, bk.K_UP])
        _run(game, 1, [bk.K_SPACE])
        _click(game, (600, 250))
        _run(game, 10, [bk.K_l])
        _run(game, 1, [bk.K_EQUALS])
        _run(game, 30, [bk.K_LEFT])

    demo, game = _particles_game()
    other = demo.Game()
    try:
        play(game)
        play(other)
        assert game.frame_print() == other.frame_print()  # two games, the same inputs: the same particles
        ticks = len(game.inputs)
        expected = game.frame_print()
        _run(game, 1, [bk.K_t])
        assert game.playback is not None and "replaying" in game.log[-1]
        _run(game, 5, [bk.K_SPACE, bk.K_DOWN])  # live input is ignored during a replay
        _run(game, ticks)
        assert game.playback is None and len(game.inputs) >= ticks
        assert f"replay of {ticks} ticks: the same frame ({expected})" in game.log
        assert game.explosions == 2
    finally:
        game.close()
        other.close()


def test_particles_demo_effects_come_from_preset_files_and_reload(tmp_path):
    import shutil
    from brightkiln import particles as px

    demo, game = _particles_game()
    try:
        for name in demo.PRESET_NAMES:  # every effect is its file, read back exactly
            cfg = px.EmitterConfig.load(os.path.join(demo.PRESETS, name + ".txt"))
            assert px.EmitterConfig.from_text(cfg.to_text()) == cfg
        assert game.fountain.config == game.presets["fountain"]
        assert game.snow.config == game.presets["snow"]
        _run(game, 1, [bk.K_SPACE])
        assert game.explosions == 1
    finally:
        game.close()
    folder = tmp_path / "presets"
    shutil.copytree(demo.PRESETS, folder)
    game = demo.Game(str(folder))
    try:
        (folder / "fountain.txt").write_text("brightkiln particles 1\nrate 5\nspread 90\n")
        _run(game, 10)
        _run(game, 1, [bk.K_p])  # reload: starts over with the new fountain
        assert game.fountain.config.rate == 5 and game.fountain.config.spread == 90
        assert game.ticks <= 1 and "presets reloaded from presets/" in game.log
        (folder / "snow.txt").write_text("brightkiln particles 1\nrate 70\nlife 3 2\n")
        _run(game, 5)
        _run(game, 1, [bk.K_p])  # a broken file: reported with its line, nothing changes
        assert game.ticks > 5 and game.fountain.config.rate == 5
        assert "snow.txt" in game.log[-1] and "line 3" in game.log[-1] and "min above max" in game.log[-1]
        os.remove(folder / "smoke.txt")
        _run(game, 1, [bk.K_p])
        assert "presets not reloaded: smoke.txt" in game.log[-1]
        with pytest.raises(OSError, match="smoke.txt"):
            demo.Game(str(folder))
    finally:
        game.close()


def test_particles_demo_draws_the_same_on_the_gpu():
    """Sprite frames, additive discs, see-through squares and discs, parallax tiles and text draw the same on a
    Canvas as on a Surface, within 2 per channel, at zoom 1 and zoomed in."""
    if not (gpu.HAS_GPU and gpu.is_available()):
        pytest.skip("no GPU is available here")
    demo, game = _particles_game()
    font = bk.Font.builtin()
    try:
        scenes = [lambda g: _run(g, 40, [bk.K_RIGHT]),
                  lambda g: (_run(g, 1, [bk.K_SPACE]), _click(g, (820, 200)), _run(g, 8)),
                  lambda g: (_run(g, 2, [bk.K_EQUALS]), _run(g, 1, [bk.K_l]), _run(g, 30, [bk.K_LEFT]))]
        for i, scene in enumerate(scenes):
            scene(game)
            surface = bk.Surface((demo.W, demo.H))
            game.draw(surface, font)
            canvas = gpu.Canvas((demo.W, demo.H))
            game.draw(canvas, font)
            a, b = surface.to_bytes(), canvas.to_bytes()
            worst = max(abs(x - y) for x, y in zip(a, b))
            assert len(a) == len(b) and worst <= 2, f"scene {i}: a channel differs by {worst}"
    finally:
        game.close()


# ---- the UI demo, without a window: made-up events, virtual pads and whole 1/60 s steps


def _ui_game():
    sys.path.insert(0, PYTHON_DIR)
    try:
        import ui_demo
    finally:
        sys.path.remove(PYTHON_DIR)
    return ui_demo, ui_demo.Game()


def _ui_key(game, key, mods=0):
    for t in (bk.KEYDOWN, bk.KEYUP):
        game.handle(bk.Event(t, key=key, repeat=False, mods=mods))
    game.step(1 / 60)


def _ui_click(game, pos):
    for t in (bk.MOUSEBUTTONDOWN, bk.MOUSEBUTTONUP):
        game.handle(bk.Event(t, button=1, pos=pos))
    game.step(1 / 60)


def _centre(game, widget):
    game.ui.layout()                                          # rect is as of the last layout (a scale change needs one)
    x, y, w, h = game.ui.rect(widget)
    return (x + w // 2, y + h // 2)


def test_ui_demo_keyboard_focus_text_and_sliders():
    demo, game = _ui_game()
    u = game.ui
    try:
        assert u.focused is None
        _ui_key(game, bk.K_TAB)
        assert u.focused == game.view                         # the viewport comes first in tree order
        x0 = game.x
        game.handle(bk.Event(bk.KEYDOWN, key=bk.K_RIGHT, repeat=False, mods=0))
        for _ in range(10):
            game.step(1 / 60)                                 # the viewport lets the arrows through to the game
        game.handle(bk.Event(bk.KEYUP, key=bk.K_RIGHT, repeat=False, mods=0))
        game.step(1 / 60)
        assert game.x > x0
        _ui_key(game, bk.K_TAB)
        assert u.focused == game.name_input
        game.handle(bk.Event(bk.TEXTINPUT, text="Ada"))
        _ui_key(game, bk.K_d)                                 # a text input takes the keys: the ship stays put
        assert game.ctl.value("move_x") == 0
        _ui_key(game, bk.K_RETURN)
        assert game.name == "Ada" and u.text(game.hello) == "Hello, Ada!" and u.focused == game.view
        for _ in range(2):
            _ui_key(game, bk.K_TAB)
        assert u.focused == game.speed_slider
        _ui_key(game, bk.K_RIGHT)
        assert game.speed == 160 and u.value(game.speed_slider) == 160
        _ui_key(game, bk.K_DOWN)                              # to the nearest widget below
        assert u.focused == game.volume_slider
        _ui_key(game, bk.K_DOWN)
        _ui_key(game, bk.K_SPACE)                             # toggles the trail checkbox
        assert u.focused == game.trail_box and not game.trail_on and not u.checked(game.trail_box)
        seen = set()
        for _ in range(16):
            _ui_key(game, bk.K_TAB)
            seen.add(u.focused)
        assert game.hard_box not in seen and game.online_btn not in seen   # disabled widgets take no focus
        assert {game.theme_btn, game.quit_btn, game.reset_btn} <= seen
        _ui_key(game, bk.K_TAB)
        while u.focused == game.view:
            _ui_key(game, bk.K_TAB)
        _ui_key(game, bk.K_ESCAPE)                            # from the panel: back to the game
        assert u.focused == game.view and game.running
        _ui_key(game, bk.K_ESCAPE)                            # from the game: quit
        assert not game.running
    finally:
        game.close()


def test_ui_demo_mouse_buttons_theme_scale_and_viewport_clicks():
    demo, game = _ui_game()
    u = game.ui
    try:
        surface = bk.Surface((demo.W, demo.H))
        game.draw(surface)
        assert game.scene_size == u.rect(game.view)[2:]
        _ui_click(game, _centre(game, game.theme_btn))
        assert game.theme_name == "light" and u.theme == demo.THEMES["light"] and u.text(game.theme_btn) == "Theme: light"
        _ui_key(game, bk.K_F2)
        assert game.theme_name == "dark" and u.theme == demo.THEMES["dark"]
        assert u.style(game.quit_btn).normal.background == (150, 40, 40, 255)  # per-widget styles survive the switch
        _ui_click(game, _centre(game, game.online_btn))      # disabled: nothing happens
        assert u.poll() is None and game.running
        _ui_click(game, _centre(game, game.scale_btn))
        assert u.scale == 1.25 and u.text(game.scale_btn) == "Scale: 1.25x"
        game.draw(surface)
        vx, vy, vw, vh = u.rect(game.view)
        assert game.scene_size == (vw, vh)                    # the render target follows the viewport
        k, ox, oy = demo.Game.fit(vw, vh)
        target = (300.0, 60.0)
        pos = (vx + int(ox + target[0] * k), vy + int(oy + target[1] * k))
        _ui_click(game, pos)                                  # passes through to the game, and focuses the viewport
        assert u.focused == game.view and game.goal is not None
        assert abs(game.goal[0] - target[0]) < 2 and abs(game.goal[1] - target[1]) < 2
        for _ in range(240):
            game.step(1 / 60)
        assert abs(game.x - target[0]) < 6 and abs(game.y - target[1]) < 6 and game.goal is None
        _ui_key(game, bk.K_F3)
        assert u.scale == 1.0
        _ui_click(game, _centre(game, game.quit_btn))
        assert not game.running
    finally:
        game.close()


def test_ui_demo_context_menu_and_shortcut():
    demo, game = _ui_game()
    u = game.ui
    try:
        u.platform = "other"
        game.ui.layout()
        x, y, w, h = u.rect(game.view)
        pos = (x + w // 2, y + h // 2)
        for t in (bk.MOUSEBUTTONDOWN, bk.MOUSEBUTTONUP):
            game.handle(bk.Event(t, button=3, pos=pos))
        game.step(1 / 60)
        assert u.open_menus() == [game.game_menu] and u.menu_target(game.game_menu) == game.view
        _ui_key(game, bk.K_t)                                 # the trail item, by its mnemonic
        assert not game.trail_on and not u.checked(game.trail_box)
        assert u.open_menus() == []
        _ui_click(game, _centre(game, game.trail_box))        # the checkbox and the command stay in step
        assert game.trail_on and u.command_checked(game.cmd_trail)
        game.speed = 300.0
        _ui_key(game, bk.K_r, bk.KMOD_CTRL)                   # the shortcut resets the settings
        assert game.speed == 140.0 and "command game.reset" in game.log[-1]
    finally:
        game.close()


def test_ui_demo_backdrops_come_one_per_frame_and_pick_the_sky():
    demo, game = _ui_game()
    u = game.ui
    try:
        u.platform = "other"
        game.step(1 / 60)                                     # the first layout asks for the backdrops that show
        asked = len(game.thumbs_wanted) + u.thumbnail_usage(game.backdrops)[0]
        assert asked > 4 and u.thumbnail_usage(game.backdrops)[0] == 1     # one made this frame
        for _ in range(asked):
            game.step(1 / 60)
        assert game.thumbs_wanted == [] and u.thumbnail_usage(game.backdrops)[0] == asked
        _ui_click(game, centre_of(u.thumbnail_rect(game.backdrops, 2)))
        assert game.backdrop == 2 and u.selection(game.backdrops) == [2]
        surface = bk.Surface((demo.W, demo.H))
        game.stars_on = False
        game.draw(surface)                                    # the sky is the backdrop's colour
        vx, vy, vw, vh = u.rect(game.view)
        k, ox, oy = demo.Game.fit(vw, vh)
        assert tuple(surface.get_at((vx + int(ox) + 2, vy + int(oy) + 2)))[:3] == demo.BACKDROPS[2]
        _ui_key(game, bk.K_RIGHT)                             # the grid has the focus: the arrows move its cursor
        assert game.backdrop == 3
        pos = centre_of(u.thumbnail_rect(game.backdrops, 1))
        for t in (bk.MOUSEBUTTONDOWN, bk.MOUSEBUTTONUP):
            game.handle(bk.Event(t, button=3, pos=pos))
        game.step(1 / 60)
        assert u.open_menus() == [game.backdrop_menu] and u.view_cursor(game.backdrops) == 1
        _ui_key(game, bk.K_b)                                 # "Use as backdrop", by its mnemonic
        assert game.backdrop == 1 and u.open_menus() == []
    finally:
        game.close()


def centre_of(r):
    return (r[0] + r[2] // 2, r[1] + r[3] // 2)


def test_ui_demo_reset_asks_in_a_dialog():
    demo, game = _ui_game()
    u = game.ui
    try:
        game.ui.layout()
        game.speed = 300.0
        _ui_click(game, _centre(game, game.reset_btn))
        q = game.reset_question
        assert u.dialogs() == [q] and u.text(q) == "Reset"
        _ui_click(game, _centre(game, game.quit_btn))         # outside the dialog: taken
        assert game.running and u.dialogs() == [q]
        _ui_key(game, bk.K_ESCAPE)                            # No
        assert u.dialogs() == [] and game.speed == 300.0 and game.log[-1].endswith("reset cancelled")
        assert u.focused == game.reset_btn                    # the focus came back
        _ui_click(game, _centre(game, game.reset_btn))
        _ui_key(game, bk.K_RETURN)                            # Yes, the default
        assert u.dialogs() == [] and game.speed == 140.0 and game.reset_question is None
    finally:
        game.close()


def test_ui_demo_ship_colour_from_a_colour_dialog():
    demo, game = _ui_game()
    u = game.ui
    try:
        _ui_click(game, _centre(game, game.color_btn))
        d = game.color_dialog
        p = u.dialog_color_picker(d)
        assert u.dialogs() == [d] and u.color_picker_value(p) == (240, 170, 60, 255)
        hex_field = u.color_picker_part(p, "hex")
        u.focus(hex_field)
        u.set_text(hex_field, "#40c0ff")
        _ui_key(game, bk.K_RETURN)                            # the field takes the text, then OK
        assert game.ship_color == (0x40, 0xc0, 0xff) and game.color_dialog is None and not u.contains(d)
        assert u.recent_colors()[0] == (0x4040, 0xc0c0, 0xffff, 65535)
        _ui_click(game, _centre(game, game.color_btn))
        _ui_key(game, bk.K_ESCAPE)                            # Cancel keeps the colour
        assert game.ship_color == (0x40, 0xc0, 0xff) and u.dialogs() == []
    finally:
        game.close()


def test_ui_demo_light_theme_file_reloads(tmp_path):
    demo, game = _ui_game()
    try:
        light = demo.THEMES["light"]
        assert light == demo.ui.Theme.load(demo.LIGHT_THEME_PATH) and light != demo.ui.Theme()
        assert light.button.normal.background == (226, 230, 240, 255) and light.focus == (230, 120, 20, 255)
        game.toggle_theme()
        assert game.ui.theme == light
        bad = tmp_path / "bad.txt"
        bad.write_text("brightkiln theme 1\nbutton.text_px = 0\n")
        assert not game.reload_theme(bad) and demo.THEMES["light"] == light
        assert game.ui.text(game.status).startswith("light.txt: theme line 2")
        assert not game.reload_theme(tmp_path / "missing.txt")
        good = tmp_path / "good.txt"
        good.write_text(light.to_text().replace("focus = 230 120 20", "focus = 0 200 255"))
        try:
            assert game.reload_theme(good) and game.ui.theme.focus == (0, 200, 255, 255)
        finally:
            demo.THEMES["light"] = light
        _ui_key(game, bk.K_F5)                                 # F5 reloads the shipped file
        assert game.ui.text(game.status) == "light theme reloaded" and game.ui.theme == light
    finally:
        game.close()


def test_ui_demo_debug_overlay_is_immediate_style():
    demo, game = _ui_game()
    u = game.ui
    surface = bk.Surface((demo.W, demo.H))
    try:
        assert not u.is_visible(game.debug) and u.children(game.debug) == []
        _ui_key(game, bk.K_F4)
        assert game.debug_on and u.is_visible(game.debug)
        kids = u.children(game.debug)
        assert len(kids) == 1 + 1 + 1 + 5 + 1                 # label, checkbox, orbit row, a row per gem, cheat row
        game.draw(surface)
        game.step(1 / 60)
        assert u.children(game.debug) == kids                 # the same widgets every frame
        assert u.text(kids[0]).startswith(f"tick {game.ticks}")
        # The checkbox freezes the gems (the user's click comes back from the next frame's call).
        _ui_click(game, _centre(game, kids[1]))
        assert game.frozen and u.checked(kids[1])
        g = game.gems()
        game.draw(surface)
        for _ in range(5):
            game.step(1 / 60)
        assert game.gems() == g
        # The game changes the value itself: the widget follows.
        game.frozen = False
        game.step(1 / 60)
        assert not u.checked(kids[1])
        # A gem's Go button sets the goal.
        go = u.children(kids[4])[1]
        game.draw(surface)
        _ui_click(game, _centre(game, go))
        assert game.goal is not None and u.text(game.status) == "going to gem 2"
        game.draw(surface)
        # The orbit slider: the keyboard steps it, the game reads it.
        slider = u.children(kids[2])[1]
        u.focus(slider)
        _ui_key(game, bk.K_RIGHT)
        assert abs(game.orbit - 0.5) < 1e-6
        # A cheat code typed and submitted.
        cheat = u.children(kids[8])[0]
        u.focus(cheat)
        score = game.score
        game.handle(bk.Event(bk.TEXTINPUT, text="gems"))
        _ui_key(game, bk.K_RETURN)
        assert game.score == score + 10 and game.cheats == 1 and game.cheat == ""
        game.draw(surface)
        game.step(1 / 60)
        assert u.text(cheat) == ""                             # it follows the game's emptied value
        teleport = u.children(kids[8])[1]
        game.x = 30.0
        game.draw(surface)
        _ui_click(game, _centre(game, teleport))
        assert game.x == demo.WORLD_W / 2 and u.children(game.debug) == kids
        u.focus(teleport)
        _ui_key(game, bk.K_F4)                                 # hidden: the focus goes back to the game
        assert not game.debug_on and not u.is_visible(game.debug) and u.focused == game.view
    finally:
        game.close()


def test_ui_demo_gamepad_navigates_the_panel_through_actions():
    demo, game = _ui_game()
    u = game.ui
    pads = gamepad.Gamepads(virtual_only=True)
    try:
        with pads:
            vpad = pads.add_virtual("test pad", "xbox")
            game.step(1 / 60, pads)
            y0 = game.y
            vpad.set_stick("left", 0.0, 1.0)
            for _ in range(10):
                game.step(1 / 60, pads)
            assert game.y > y0                                 # nothing focused: the pad drives the ship
            vpad.set_stick("left", 0.0, 0.0)
            game.step(1 / 60, pads)

            def tap(button):
                for down in (True, False):
                    vpad.set_button(button, down)
                    game.step(1 / 60, pads)

            tap(gamepad.BUTTON_START)
            assert u.focused == game.speed_slider and game.in_panel()
            tap(gamepad.BUTTON_DPAD_RIGHT)                     # steps the slider
            assert game.speed == 160
            y1 = game.y
            tap(gamepad.BUTTON_DPAD_DOWN)                      # moves the focus, not the ship
            assert u.focused == game.volume_slider and game.y == y1
            tap(gamepad.BUTTON_DPAD_DOWN)
            tap(gamepad.BUTTON_SOUTH)                          # presses: toggles the checkbox
            assert u.focused == game.trail_box and not game.trail_on
            tap(gamepad.BUTTON_NORTH)                          # the theme shortcut works anywhere
            assert game.theme_name == "light"
            tap(gamepad.BUTTON_EAST)                           # back to the game
            assert u.focused == game.view and not game.in_panel()
            tap(gamepad.BUTTON_WEST)
            assert u.scale == 1.25
            _ui_click(game, _centre(game, game.reset_btn))
            tap(gamepad.BUTTON_SOUTH)                          # Reset asks first (3b2): accept presses Yes
            assert game.speed == 140 and game.trail_on and u.checked(game.trail_box)
    finally:
        game.close()


def test_ui_demo_draws_the_same_on_the_gpu():
    """The UI (both themes, both scales, a hovered and a focused widget) and the game in its viewport draw the same on a
    Canvas as on a Surface, within 2 per channel."""
    if not (gpu.HAS_GPU and gpu.is_available()):
        pytest.skip("no GPU is available here")
    demo, game = _ui_game()
    try:
        scenes = [lambda g: None,
                  lambda g: (_ui_key(g, bk.K_F2), _ui_key(g, bk.K_TAB), _ui_key(g, bk.K_TAB)),
                  lambda g: (_ui_key(g, bk.K_F3), g.handle(bk.Event(bk.MOUSEMOTION, pos=_centre(g, g.quit_btn),
                                                                   rel=(0, 0), mods=0)))]
        for i, scene in enumerate(scenes):
            scene(game)
            for _ in range(30):
                game.step(1 / 60)
            surface = bk.Surface((demo.W, demo.H))
            game.draw(surface)
            canvas = gpu.Canvas((demo.W, demo.H))
            game.draw(canvas)
            a, b = surface.to_bytes(), canvas.to_bytes()
            worst = max(abs(x - y) for x, y in zip(a, b))
            assert len(a) == len(b) and worst <= 2, f"scene {i}: a channel differs by {worst}"
    finally:
        game.close()


def _inside(game, size, *widgets):
    """Each widget's rectangle lies within a surface of `size` (nothing pushed off it)."""
    game.ui.layout()
    for w in widgets:
        x, y, rw, rh = game.ui.rect(w)
        assert x >= 0 and y >= 0 and x + rw <= size[0] and y + rh <= size[1], (w, (x, y, rw, rh), size)


def _motion(game, pos):
    game.handle(bk.Event(bk.MOUSEMOTION, pos=pos, rel=(0, 0), mods=0))
    game.step(1 / 60)


def test_ui_demo_follows_a_high_dpi_window_and_reflows_on_resize():
    """A following surface at scale 2: the UI is drawn at twice the size, sharp, and a resize reflows it (the panel
    stays on the surface instead of being pushed off it)."""
    demo, game = _ui_game()
    u = game.ui
    try:
        game.draw(bk.Surface((demo.W, demo.H)))
        small = game.scene_size
        size = (demo.W * 2, demo.H * 2)
        game.fit_window(size, 2.0)
        assert u.viewport == size and u.scale == 2.0
        game.draw(bk.Surface(size))
        assert abs(game.scene_size[0] - 2 * small[0]) <= 2 and abs(game.scene_size[1] - 2 * small[1]) <= 2
        _inside(game, size, game.side, game.quit_btn, game.view)
        _ui_key(game, bk.K_F3)                                # F3's factor goes on top of the window's scale
        assert u.scale == 2.5 and game.factor == 1.25 and u.text(game.scale_btn) == "Scale: 1.25x"
        _inside(game, size, game.side, game.quit_btn, game.view)
        for new in ((1700, 1000), (3000, 1000)):             # near the smallest, then much wider
            game.handle(bk.Event(bk.VIDEORESIZE, size=new, window_size=(new[0] // 2, new[1] // 2), scale=2.0,
                                 mods=0))
            assert u.viewport == new and u.scale == 2.5
            surface = bk.Surface(new)
            game.draw(surface)
            _inside(game, new, game.side, game.quit_btn, game.view)
            assert game.scene_size == u.rect(game.view)[2:]
        assert u.rect(game.view)[2] > 3000 // 2               # the extra width went to the game
        _ui_key(game, bk.K_F3)
        assert u.scale == 2.0 and game.factor == 1.0
    finally:
        game.close()


def test_ui_demo_cursor_is_the_uis():
    demo, game = _ui_game()
    try:
        game.draw(bk.Surface((demo.W, demo.H)))
        x, y, w, h = game.ui.rect(game.view)
        _motion(game, (x + w // 2, y + h // 2))
        assert game.cursor() == bk.CURSOR_CROSSHAIR           # the viewport's own cursor
        _motion(game, _centre(game, game.name_input))
        assert game.cursor() == bk.CURSOR_TEXT                # a text input's kind
        _motion(game, _centre(game, game.quit_btn))
        assert game.cursor() == bk.CURSOR_ARROW
    finally:
        game.close()


# ---- the editor demo, without a window


def _editor_game(tmp_path=None):
    sys.path.insert(0, PYTHON_DIR)
    try:
        import editor_demo
    finally:
        sys.path.remove(PYTHON_DIR)
    return editor_demo, editor_demo.Game(None if tmp_path is None else str(tmp_path / "world.txt"))


def _row_point(game, view, key):
    """The middle of a view's row, from its index and the row height (rows start under a table's header)."""
    u = game.ui
    u.layout()
    for y in range(u.rect(view)[1], u.rect(view)[1] + u.rect(view)[3]):
        x = u.rect(view)[0] + 40
        if u.view_row_at_point(view, (x, y)) == key:
            return (x, y + 4)
    raise AssertionError(f"row {key} is not shown")


def _named(game, name):
    return next(e for e in game.world.entities() if game.name(e) == name)


def test_editor_demo_level_is_a_world_with_groups():
    demo, game = _editor_game()
    w = game.world
    try:
        assert len(w) == 11 and [game.name(g) for g in w.roots()] == ["Lights", "Props", "Enemies"]
        assert [game.name(e) for e in w.children(_named(game, "Props"))] == ["crate", "barrel", "rock"]
        assert len(game.objects()) == 8 and game.ui.view_row_count(game.tree) == 11
        assert all(w.has(e, game.Bob) == (game.name(w.parent(e)) == "Enemies") for e in game.objects())
    finally:
        game.close()


def test_editor_demo_selection_follows_everywhere():
    demo, game = _editor_game()
    u = game.ui
    sun, rock, slime, crate = (_named(game, n) for n in ("sun", "rock", "slime", "crate"))
    try:
        assert game.selected == sun and u.selection(game.tree) == [sun] and u.selection(game.table) == [sun]
        # A click on a table row selects it in the tree too, and the properties show it.
        _ui_click(game, _row_point(game, game.table, rock))
        assert game.selected == rock and u.selection(game.tree) == [rock]
        game.step(1 / 60)
        texts = [u.text(w) for w in _all_widgets(u, game.p_props) if u.kind(w) in ("label", "text_input")]
        assert "rock" in texts
        # A click on the tree's row.
        _ui_click(game, _row_point(game, game.tree, slime))
        assert game.selected == slime and u.selection(game.table) == [slime]
        # A click on an object in the game's viewport (where it shows, not bobbing: the props are still).
        u.focus(game.view)
        cx, cy = game.world.global_transform(crate).pos
        k, ox, oy = game.fit(*game.scene_size)
        vx, vy, _, _ = u.rect(game.view)
        _ui_click(game, (vx + int(ox + cx * k), vy + int(oy + cy * k)))
        assert game.selected == crate
        # The arrows move it while the game has the focus; the world (and so the table) has the new place.
        game.handle(bk.Event(bk.KEYDOWN, key=bk.K_RIGHT, repeat=False, mods=0))
        for _ in range(10):
            game.step(1 / 60)
        game.handle(bk.Event(bk.KEYUP, key=bk.K_RIGHT, repeat=False, mods=0))
        game.step(1 / 60)
        assert game.world.global_transform(crate).pos[0] > cx
        _ui_key(game, bk.K_n)
        assert game.name(game.selected) == "barrel"
    finally:
        game.close()


def test_editor_demo_moving_a_group_moves_its_objects_and_delete_is_recursive():
    demo, game = _editor_game()
    u, w = game.ui, game.world
    props, crate = _named(game, "Props"), _named(game, "crate")
    try:
        _ui_click(game, _row_point(game, game.tree, props))
        assert game.selected == props and u.selection(game.table) == []
        x0 = w.global_transform(crate).pos[0]
        u.focus(game.view)
        game.handle(bk.Event(bk.KEYDOWN, key=bk.K_DOWN, repeat=False, mods=0))
        for _ in range(5):
            game.step(1 / 60)
        game.handle(bk.Event(bk.KEYUP, key=bk.K_DOWN, repeat=False, mods=0))
        game.step(1 / 60)
        assert w.global_transform(crate).pos[0] == x0 and w.transform(crate).pos[1] < w.global_transform(crate).pos[1]
        _ui_key(game, bk.K_DELETE)
        assert not w.alive(props) and not w.alive(crate) and len(w) == 7 and len(game.objects()) == 5
        assert u.view_row_count(game.table) == 5 and game.name(game.selected) == "bat"
        assert game.ui.view_row_count(game.tree) == 7
    finally:
        game.close()


def test_editor_demo_inspector_edits_change_the_scene():
    demo, game = _editor_game()
    u, w = game.ui, game.world
    sun = _named(game, "sun")
    try:
        # The inspector shows the entity's components: Name, Transform2D, GlobalTransform2D, then Look.
        for _ in range(30):  # the inspector's slide-in
            game.step(1 / 60)
        look_size = (game.Look.id << 32) | (2 << 8)
        size_input = u.inspector_widget(game.insp, look_size)
        assert size_input is not None and u.inspector_widget(game.insp, demo.NAME_KEY) is not None
        surface = bk.Surface((demo.W, demo.H))
        game.draw(surface)
        before = game.scene.to_bytes()
        # Hide it through the Look's visible checkbox: the object is gone from the scene.
        vis = u.inspector_widget(game.insp, (game.Look.id << 32) | (4 << 8))
        _ui_click(game, _centre(game, vis))
        assert not game.look(sun)["visible"]
        game.draw(surface)
        assert game.scene.to_bytes() != before
    finally:
        game.close()


def _all_widgets(u, w):
    out = [w]
    for c in u.children(w):
        out += _all_widgets(u, c)
    return out


def test_editor_demo_sorts_edits_and_rearranges():
    demo, game = _editor_game()
    u = game.ui
    sun = _named(game, "sun")
    try:
        # A header click sorts the table by name; the selection stays with its object.
        u.layout()
        x, y, _, _ = u.rect(game.table)
        _ui_click(game, (x + 20, y + 8))
        assert game.sort == (0, True) and u.sort_indicator(game.table) == (0, True)
        names = sorted(game.name(e) for e in game.objects())
        assert [game.name(u.view_row_at(game.table, i)) for i in range(8)] == names
        assert u.selection(game.table) == [sun]
        # Typing a new name in the inspector (committed by Enter) renames it in the world and the views.
        props = _all_widgets(u, game.p_props)
        name_input = next(w for w in props if u.kind(w) == "text_input")
        assert name_input == u.inspector_widget(game.insp, demo.NAME_KEY)
        u.focus(name_input)
        game.handle(bk.Event(bk.TEXTINPUT, text="2"))
        game.step(1 / 60)
        assert game.name(sun) == "sun"  # not yet committed
        _ui_key(game, bk.K_RETURN)
        game.step(1 / 60)
        assert game.name(sun) == "sun2" and u.view_row_at(game.table, 7) == sun
        # The World page: pausing stops the bobbing; the page's widgets stay while hidden.
        tabs = u.children(game.p_props)[0]
        world = u.children(tabs)[1]
        u.select_tab(world)
        game.step(1 / 60)
        kept = _all_widgets(u, world)
        box = next(w for w in kept if u.kind(w) == "checkbox")
        _ui_click(game, _centre(game, box))
        assert game.paused
        t = game.ticks
        game.step(0.1)
        assert game.ticks == t
        u.select_tab(u.children(tabs)[0])
        game.step(1 / 60)
        assert all(u.contains(w) for w in kept)
        # F2 switches layouts (the properties float), F3 floats the notes; the panels keep their widgets.
        notes = game.notes
        _ui_key(game, bk.K_F2)
        assert game.layout_index == 1 and len(u.dock_floats(game.dock)) == 1
        _ui_key(game, bk.K_F3)
        assert len(u.dock_floats(game.dock)) == 2 and u.contains(notes)
        _ui_key(game, bk.K_F2)
        assert game.layout_index == 0 and u.dock_floats(game.dock) == []
        assert u.text(notes).startswith("Level 1 notes")
        _ui_key(game, bk.K_ESCAPE)
        assert not game.running
    finally:
        game.close()


def test_editor_demo_saves_and_loads_the_world_text(tmp_path):
    demo, game = _editor_game(tmp_path)
    w = game.world
    try:
        _ui_key(game, bk.K_F9)
        assert game.log[-1] == "nothing saved yet"
        _ui_key(game, bk.K_F5)
        text = (tmp_path / "world.txt").read_text()
        assert text == w.to_text() and text.startswith("brightkiln-world 1")
        u = game.ui
        u.focus(game.view)
        _ui_key(game, bk.K_DELETE)  # the sun goes
        assert len(w) == 10
        _ui_key(game, bk.K_F9)
        assert len(w) == 11 and w.to_text() == text and game.name(game.selected) == "sun"
        assert u.view_row_count(game.tree) == 11 and u.view_row_count(game.table) == 8
    finally:
        game.close()


def test_editor_demo_draws_the_same_on_the_gpu():
    """The editor (both layouts, a hovered header) and the level in its viewport draw the same on a Canvas as on a
    Surface, within 2 per channel."""
    if not (gpu.HAS_GPU and gpu.is_available()):
        pytest.skip("no GPU is available here")
    demo, game = _editor_game()
    try:
        for i, scene in enumerate([lambda g: None, lambda g: _ui_key(g, bk.K_F2)]):
            scene(game)
            for _ in range(20):
                game.step(1 / 60)
            surface = bk.Surface((demo.W, demo.H))
            game.draw(surface)
            canvas = gpu.Canvas((demo.W, demo.H))
            game.draw(canvas)
            a, b = surface.to_bytes(), canvas.to_bytes()
            worst = max(abs(x - y) for x, y in zip(a, b))
            assert len(a) == len(b) and worst <= 2, f"scene {i}: a channel differs by {worst}"
    finally:
        game.close()


def test_editor_demo_follows_a_high_dpi_window_and_reflows_on_resize():
    demo, game = _editor_game()
    u = game.ui
    try:
        for size in ((demo.W * 2, demo.H * 2), (1600, 1000), (3200, 1200)):
            game.handle(bk.Event(bk.VIDEORESIZE, size=size, window_size=(size[0] // 2, size[1] // 2), scale=2.0,
                                 mods=0))
            assert u.viewport == size and u.scale == 2.0
            game.step(1 / 60)
            game.draw(bk.Surface(size))
            _inside(game, size, game.dock, game.status, game.tree, game.table, game.view)
            assert game.scene_size == u.rect(game.view)[2:]
    finally:
        game.close()


def _scene_point(game, e):
    """Where entity `e` shows in the main window: through the viewport's rectangle and the scene's fit."""
    game.ui.layout()
    vx, vy, _, _ = game.ui.rect(game.view)
    k, ox, oy = game.fit(*game.scene_size)
    x, y = game.position(e)
    return (vx + int(ox + x * k), vy + int(oy + y * k))


def test_editor_demo_cursor_is_a_hand_over_objects():
    demo, game = _editor_game()
    try:
        game.draw(bk.Surface((demo.W, demo.H)))
        _motion(game, _scene_point(game, _named(game, "crate")))
        assert game.cursor() == bk.CURSOR_HAND
        vx, vy, vw, vh = game.ui.rect(game.view)
        _motion(game, (vx + 1, vy + vh - 2))                   # the letterbox's corner: nothing there
        assert game.cursor() == bk.CURSOR_ARROW
        _ui_key(game, bk.K_F3)                                 # float the notes (they share a stack with the table)
        game.draw(bk.Surface((demo.W, demo.H)))
        _motion(game, _centre(game, game.notes))
        assert game.cursor() == bk.CURSOR_TEXT                 # the UI's own cursor
        game.handle(bk.Event(bk.MOUSELEAVE, pos=(0, 0), mods=0))
        game.step(1 / 60)
        assert game.cursor() == bk.CURSOR_ARROW
    finally:
        game.close()


def _view_point(game, e):
    k, ox, oy = game.view_fit(*game.view_size)
    x, y = game.position(e)
    return (int(ox + x * k), int(oy + y * k))


def test_editor_demo_second_view_follows_the_selection_and_picks():
    demo, game = _editor_game()
    try:
        assert not game.view_wanted
        _ui_key(game, bk.K_F6)
        assert game.view_wanted
        size = (demo.VIEW_W + 60, demo.VIEW_H - 20)
        game.draw_view(bk.Surface(size))
        assert game.view_size == size
        crate, barrel = _named(game, "crate"), _named(game, "barrel")
        game.select(crate)
        cx, cy = _view_point(game, crate)
        assert abs(cx - size[0] // 2) <= 1 and abs(cy - size[1] // 2) <= 1   # centred on the selection
        # A click on another object in the view selects it everywhere (and the view centres on it).
        bx, by = _view_point(game, barrel)
        for t in (bk.MOUSEBUTTONDOWN, bk.MOUSEBUTTONUP):
            assert game.handle_view(bk.Event(t, button=1, pos=(bx, by), mods=0))
        assert game.current() == barrel and game.ui.selection(game.table) == [barrel]
        # The cursor: a hand over an object, the arrow elsewhere.
        game.handle_view(bk.Event(bk.MOUSEMOTION, pos=_view_point(game, barrel), rel=(0, 0), mods=0))
        assert game.view_cursor() == bk.CURSOR_HAND
        for p in ((0, 0), (5, size[1] - 5), (size[0] - 5, 5), (size[0] // 4, size[1] // 4)):
            game.handle_view(bk.Event(bk.MOUSEMOTION, pos=p, rel=(0, 0), mods=0))
            hit = game.entity_at(p, game.view_fit(*size)) is not None
            assert game.view_cursor() == (bk.CURSOR_HAND if hit else bk.CURSOR_ARROW)
        # The wheel zooms, within its limits.
        game.handle_view(bk.Event(bk.MOUSEWHEEL, wheel=(0.0, 1.0), precise=False, pos=(0, 0), mods=0))
        assert game.view_zoom == 2.5
        for _ in range(20):
            game.handle_view(bk.Event(bk.MOUSEWHEEL, wheel=(0.0, 1.0), precise=False, pos=(0, 0), mods=0))
        assert game.view_zoom == demo.ZOOM_MAX
        for _ in range(40):
            game.handle_view(bk.Event(bk.MOUSEWHEEL, wheel=(0.0, -1.0), precise=False, pos=(0, 0), mods=0))
        assert game.view_zoom == demo.ZOOM_MIN
        # Keys in the view drive the same actions: the arrows move the selection.
        x0 = game.world.transform(barrel).pos[0]
        game.handle_view(bk.Event(bk.KEYDOWN, key=bk.K_RIGHT, repeat=False, mods=0))
        for _ in range(10):
            game.step(1 / 60)
        game.handle_view(bk.Event(bk.KEYUP, key=bk.K_RIGHT, repeat=False, mods=0))
        assert game.world.transform(barrel).pos[0] > x0 + 10
        # Its close button: the window should close, and F6 would open it again.
        assert game.handle_view(bk.Event(bk.QUIT, mods=0)) is False
        assert not game.view_wanted and game.running
        _ui_key(game, bk.K_F6)
        assert game.view_wanted
    finally:
        game.close()


def test_editor_demo_second_view_draws_the_same_on_the_gpu():
    if not (gpu.HAS_GPU and gpu.is_available()):
        pytest.skip("no GPU is available here")
    demo, game = _editor_game()
    try:
        for i, zoom in enumerate((1.0, 2.0, 4.5)):
            game.view_zoom = zoom
            game.select(game.objects()[i])
            surface = bk.Surface((demo.VIEW_W, demo.VIEW_H))
            game.draw_view(surface)
            canvas = gpu.Canvas((demo.VIEW_W, demo.VIEW_H))
            game.draw_view(canvas)
            a, b = surface.to_bytes(), canvas.to_bytes()
            worst = max(abs(x - y) for x, y in zip(a, b))
            assert len(a) == len(b) and worst <= 2, f"zoom {zoom}: a channel differs by {worst}"
    finally:
        game.close()


# ---- the ECS demo, without a window


def _ecs_game(tmp_path=None):
    sys.path.insert(0, PYTHON_DIR)
    try:
        import ecs_demo
    finally:
        sys.path.remove(PYTHON_DIR)
    return ecs_demo, ecs_demo.Game(None if tmp_path is None else str(tmp_path / "world.txt"))


def _ecs_run(game, ticks, keys=()):
    for k in keys:
        game.handle(bk.Event(bk.KEYDOWN, key=k, repeat=False, mods=0))
    for _ in range(ticks):
        game.step(1 / 60)
    for k in keys:
        game.handle(bk.Event(bk.KEYUP, key=k, repeat=False, mods=0))


def _ecs_tap(game, key):
    _ecs_run(game, 1, [key])
    game.step(1 / 60)


def _ecs_kill(game, drone, keys=()):
    """Shoot `drone` down (by its Health, as three bullets would) and run one tick."""
    game.world.set(drone, game.Health, hp=0)
    _ecs_run(game, 1, keys)


def test_ecs_demo_first_wave_is_made_by_commands():
    demo, game = _ecs_game()
    w = game.world
    try:
        assert len(game.drones()) == 0 and len(game.coins()) == 0
        game.step(1 / 60)
        drones = game.drones()
        assert len(drones) == demo.DRONES and len(game.coins()) == demo.COINS and game.points()["wave"] == 1
        d = drones[0]
        ring = w.children(d)[0]
        pods = w.children(ring)
        assert game.name(ring) == "ring" and game.name(d) == "drone1"
        assert len(pods) == 2 and all(w.has(p, bk.ecs.Sprite) for p in pods)
        game.step(1 / 60)
        assert all(w.has(e, bk.ecs.Body) for e in drones)  # the physics sync made their bodies, on the next tick
        # The ring spins (the velocity system) and the pods turn with it (propagation).
        a0 = w.global_transform(pods[0]).pos
        game.step(0.25)
        assert w.transform(ring).angle != 0 and w.global_transform(pods[0]).pos != a0
    finally:
        game.close()


def test_ecs_demo_destroy_is_recursive_unless_detach_is_held():
    demo, game = _ecs_game()
    w = game.world
    try:
        game.step(1 / 60)
        d1, d2 = game.drones()[:2]
        ring1, ring2 = w.children(d1)[0], w.children(d2)[0]
        pods1 = w.children(ring1)
        _ecs_kill(game, d1)
        assert not w.alive(d1) and not w.alive(ring1) and not any(w.alive(p) for p in pods1)
        g_ring = w.global_transform(ring2).pos
        w.set(d2, game.Health, hp=0)
        _ecs_run(game, 1, [bk.K_c])
        assert not w.alive(d2) and w.alive(ring2) and w.parent(ring2) is None and ring2 in w.roots()
        # The freed ring keeps its place (only its own spin has moved the pods since).
        gx, gy = w.global_transform(ring2).pos
        assert abs(gx - g_ring[0]) < 3 and abs(gy - g_ring[1]) < 3
        assert len(w.children(ring2)) == 2 and all(w.alive(p) for p in w.children(ring2))
        assert game.points()["kills"] == 2
    finally:
        game.close()


def test_ecs_demo_explosion_plays_once_and_cleans_up():
    demo, game = _ecs_game()
    w = game.world
    try:
        game.step(1 / 60)
        _ecs_kill(game, game.drones()[0])
        booms = [e for e in w.entities() if game.name(e) == "boom"]
        assert len(booms) == 1 and w.has(booms[0], bk.ecs.Emitter)
        game.step(0.2)
        assert w.alive(booms[0]) and w.get_field(booms[0], bk.ecs.Sprite, "frame") > 0
        _ecs_run(game, 20)
        assert not w.alive(booms[0])  # AnimFinished
    finally:
        game.close()


def test_ecs_demo_bullets_flash_drones_and_expire():
    demo, game = _ecs_game()
    w = game.world
    try:
        game.step(1 / 60)
        _ecs_run(game, 1, [bk.K_SPACE])
        bullets = w.query(game.Bullet)
        assert len(bullets) == 1 and w.get_field(bullets[0], bk.ecs.Velocity, "linear")[1] < 0
        _ecs_run(game, 70)
        assert not w.alive(bullets[0])  # out of the arena or out of time
        # A hit: put a bullet on a drone; its Health drops and the change makes it flash.
        d = game.drones()[0]
        x, y = w.global_transform(d).pos
        b = w.spawn()
        w.set_transform(b, bk.ecs.Transform((x, y)))
        w.add(b, game.Bullet, damage=1)
        w.add(b, game.Lifetime, left=1.0)
        game.step(1 / 60)
        assert not w.alive(b) and w.get_field(d, game.Health, "hp") == demo.DRONE_HP - 1
        assert w.has(d, game.Flash) and w.get_field(d, bk.ecs.Sprite, "tint")[1] < 255
        _ecs_run(game, 10)
        assert not w.has(d, game.Flash) and w.get_field(d, bk.ecs.Sprite, "tint") == (255, 255, 255, 255)
    finally:
        game.close()


def test_ecs_demo_collects_a_coin_once_through_contact_events():
    demo, game = _ecs_game()
    w = game.world
    try:
        game.step(1 / 60)
        game.step(1 / 60)
        coin = game.coins()[0]
        assert w.has(coin, bk.ecs.Emitter)  # sparkle: the added query gave it an emitter
        p = game.player()
        w.set_transform(p, bk.ecs.Transform(w.transform(coin).pos))  # a teleport onto it
        _ecs_run(game, 3)
        s = game.points()
        assert not w.alive(coin) and s["coins"] == 1 and s["points"] == 10 and len(game.coins()) == demo.COINS - 1
        _ecs_run(game, 10)
        assert game.points()["coins"] == 1
    finally:
        game.close()


def test_ecs_demo_ship_moves_and_the_camera_follows():
    demo, game = _ecs_game()
    w = game.world
    try:
        game.step(1 / 60)
        p = game.player()
        x0, y0 = w.transform(p).pos
        c0 = game.camera.center
        _ecs_run(game, 30, [bk.K_LEFT])
        x1, y1 = w.transform(p).pos
        assert x1 < x0 - 50 and abs(y1 - y0) < 1 and game.camera.center[0] < c0[0]
        assert w.get_field(p, game.Ship, "facing")[0] < -0.9 and abs(w.transform(p).angle) > 170
    finally:
        game.close()


def _ecs_play(game, script):
    for ticks, keys in script:
        _ecs_run(game, ticks, keys)


SCRIPT = [(20, [bk.K_RIGHT]), (30, [bk.K_SPACE, bk.K_UP]), (40, [bk.K_LEFT, bk.K_SPACE]), (30, [])]


def test_ecs_demo_same_inputs_same_world():
    def play():
        demo, game = _ecs_game()
        try:
            _ecs_play(game, SCRIPT)
            return game.world.to_text()
        finally:
            game.close()

    assert play() == play()


def test_ecs_demo_save_and_load_carry_on_the_same(tmp_path):
    demo, game = _ecs_game(tmp_path)
    try:
        _ecs_play(game, SCRIPT[:2])
        _ecs_tap(game, bk.K_F5)
        text = (tmp_path / "world.txt").read_text()
        assert text.startswith("brightkiln-world 1") and "Score" in text and "Patrol" in text
        n = len(game.world)
        _ecs_play(game, SCRIPT[2:])

        def after_load():
            game.load()
            assert len(game.world) == n and game.world.to_text() == text
            _ecs_play(game, SCRIPT[2:])
            surface = bk.Surface((demo.W, demo.H))
            game.draw(surface, bk.Font.builtin())
            return game.world.to_text(), surface.to_bytes()

        assert after_load() == after_load()
        _ecs_tap(game, bk.K_F9)
        assert f"loaded {n} entities" in game.log
        _ecs_tap(game, bk.K_r)
        assert game.points()["wave"] == 1 and len(game.coins()) == demo.COINS
    finally:
        game.close()


def test_ecs_demo_draws_the_same_on_the_gpu():
    if not (gpu.HAS_GPU and gpu.is_available()):
        pytest.skip("no GPU is available here")
    demo, game = _ecs_game()
    font = bk.Font.builtin()
    try:
        for i, part in enumerate([SCRIPT[:1], SCRIPT[1:3]]):
            _ecs_play(game, part)
            surface = bk.Surface((demo.W, demo.H))
            game.draw(surface, font)
            canvas = gpu.Canvas((demo.W, demo.H))
            game.draw(canvas, font)
            a, b = surface.to_bytes(), canvas.to_bytes()
            worst = max(abs(x - y) for x, y in zip(a, b))
            assert len(a) == len(b) and worst <= 2, f"scene {i}: a channel differs by {worst}"
    finally:
        game.close()


# ---- the data demo's browser, without a window


def _data_game(tmp_path, records=2000):
    sys.path.insert(0, PYTHON_DIR)
    try:
        import data_demo
    finally:
        sys.path.remove(PYTHON_DIR)
    return data_demo, data_demo.Game(str(tmp_path / "level"), records)


def _rows(game):
    """The tree's shown rows as (key, text)."""
    u = game.ui
    u.layout()
    out = []
    for i in range(u.view_row_count(game.tree)):
        k = u.view_row_at(game.tree, i)
        out.append(k)
    return out


def _edit_text(game, key, text):
    """Type `text` over the inspector's editor of property `key` and commit it with Enter."""
    u = game.ui
    w = u.inspector_widget(game.insp, key)
    assert w is not None
    u.focus(w)
    for _ in range(40):
        _ui_key(game, bk.K_BACKSPACE)
    game.handle(bk.Event(bk.TEXTINPUT, text=text))
    _ui_key(game, bk.K_RETURN)
    u.focus(game.view)  # back to the level, so the keys reach the actions
    game.step(1 / 60)


def test_data_demo_reads_three_formats_into_the_tree_and_the_level(tmp_path):
    from brightkiln import data

    demo, game = _data_game(tmp_path)
    u = game.ui
    try:
        names = sorted(os.listdir(tmp_path / "level"))
        assert names == ["bad", "entities.json", "settings.xml", "tiles.csv"], names
        assert sorted(os.listdir(tmp_path / "level" / "bad")) == sorted(demo.BAD_FILES)
        # The level drawn from all three: the classes the mapping layer made.
        lv, s = game.level, game.settings
        assert lv.name == "Crystal Cavern" and lv.spawn == (50.0, 220.0) and len(lv.entities) == 10
        assert lv.entities[3] == demo.Entity("bat 3", "bat", (330.0, 100.0), 35, ["boss"])
        assert (s.version, s.title, s.gravity, s.spawn) == (1, "Crystal Cavern", 980.0, (50.0, 220.0))
        assert s.music == demo.Music(0.8, "cave_theme") and s.difficulty is demo.Difficulty.NORMAL
        assert game.grid == demo.tile_grid() and len(game.grid) == demo.ROWS
        # The entities document: a top row (the root), its entries, the first selected.
        d = game.doc
        rows = _rows(game)
        assert rows[0] == d.root.id and rows[1:] == [n.id for _, n in d.root.items()]
        assert game.selected == d.root["name"].id and u.selection(game.tree) == [game.selected]
        texts = [demo.label(n, k) for k, n in d.root.items()]
        assert texts == ['name: "Crystal Cavern"', "spawn: [2]", "entities: [10]"]
        assert demo.label(d.root["entities"][3]) == '{5} "bat 3"'
        assert demo.node_path(d.root["entities"][3]["hp"]) == "entities[3].hp"
        # Expanding entities shows them; the inspector shows the selection's kind, path and position.
        ents = d.root["entities"]
        u.set_expanded(game.tree, ents.id, True)
        assert len(_rows(game)) == 4 + 10
        game.select(ents[3]["hp"].id)
        props = {p.name: p.value.value for p in game.props.rows}
        assert props == {"kind": "int", "path": "entities[3].hp", "read from": "line 8, column 63", "value": 35.0}
        assert ents[3]["hp"].pos[:2] == (8, 63)
        # Tiles: rows of numbers (typed by infer); settings: the comment and the element with its attributes.
        _ui_key(game, bk.K_PAGEDOWN)
        assert game.index == 1 and game.doc.root.kind == "array" and len(game.doc.root) == demo.ROWS
        assert demo.label(game.doc.root[0][0]) == "1" and game.doc.root[0][0].kind == "int"
        _ui_key(game, bk.K_PAGEDOWN)
        d = game.doc
        assert game.index == 2 and [n.kind for n in d.root] == ["comment", "element"]
        el = d.root[1]
        assert demo.label(el) == '<settings version="1">' and game.selected == el.id
        assert [demo.label(c) for c in el] == ["<title>", "<gravity>", '<spawn x="50" y="220">', '<music volume="0.8">', "<difficulty>"]
        props = [(p.name, p.value.value, p.read_only) for p in game.props.rows]
        assert props[3:] == [("name", "settings", True), ("attributes", None, False), ("version", "1", False)]
        # The world save does not exist yet: nothing to browse; PgUp wraps around.
        _ui_key(game, bk.K_PAGEDOWN)
        assert game.index == 3 and game.doc is None and _rows(game) == []
        _ui_key(game, bk.K_PAGEDOWN)
        assert game.index == 0
        _ui_key(game, bk.K_PAGEUP)
        assert game.index == 3
        _ui_click(game, _centre(game, game.file_buttons[2]))
        assert game.index == 2
        assert isinstance(game.doc, data.Document)
    finally:
        game.close()


def test_data_demo_inspector_edits_change_the_document_and_the_level(tmp_path):
    from brightkiln import data

    demo, game = _data_game(tmp_path)
    u = game.ui
    try:
        ents = game.doc.root["entities"]
        surface = bk.Surface((demo.W, demo.H))
        game.draw(surface)
        before = game.scene.to_bytes()
        # A number: bat 3's hp. Not taken until Enter; then the document, the level and the drawing change.
        game.select(ents[3]["hp"].id)
        _edit_text(game, demo.KEY_VALUE, "90")
        assert ents[3]["hp"].value == 90 and game.level.entities[3].hp == 90 and game.edits == 1
        game.draw(surface)
        assert game.scene.to_bytes() != before
        # A string: its name shows in the tree's row text.
        game.select(ents[3]["name"].id)
        _edit_text(game, demo.KEY_VALUE, "big bat")
        assert game.level.entities[3].name == "big bat" and demo.label(ents[3]["name"], "name") == 'name: "big bat"'
        # A position: an array item; the bat moves.
        game.select(ents[3]["pos"][0].id)
        _edit_text(game, demo.KEY_VALUE, "100")
        assert game.level.entities[3].pos == (100.0, 100.0)
        # A tile in the CSV, then an XML attribute: the music's volume. Text the class cannot read as a number
        # is fine for the document, but the level says why it cannot use it.
        _ui_key(game, bk.K_PAGEDOWN)
        game.select(game.doc.root[2][13].id)
        assert game.grid[2][13] == 0
        _edit_text(game, demo.KEY_VALUE, "3")
        assert game.grid[2][13] == 3
        _ui_key(game, bk.K_PAGEDOWN)
        music = next(c for c in game.doc.root[1] if c.kind == "element" and c.name == "music")
        game.select(music.id)
        _edit_text(game, demo.KEY_ATTR, "0.25")
        assert music.attr("volume") == "0.25" and game.settings.music.volume == 0.25
        _edit_text(game, demo.KEY_ATTR, "loud")
        assert game.problem is not None and "volume" in game.problem and game.settings.music.volume == 0.25
        _edit_text(game, demo.KEY_ATTR, "0.5")
        assert game.problem is None and game.edits == 7
        assert sorted(game.dirty) == ["entities.json", "settings.xml", "tiles.csv"]
        # F5 writes the edits back; the files read back as edited.
        _ui_key(game, bk.K_F5)
        assert not game.dirty
        lv = data.from_json(demo.Level, (tmp_path / "level" / "entities.json").read_text())
        assert lv.entities[3] == demo.Entity("big bat", "bat", (100.0, 100.0), 90, ["boss"])
        assert data.loads_csv((tmp_path / "level" / "tiles.csv").read_text(), infer=True)[2][13] == 3
        s = data.from_xml(demo.Settings, (tmp_path / "level" / "settings.xml").read_text())
        assert s.music == demo.Music(0.5, "cave_theme")
        # F9 starts again from fresh files.
        _ui_key(game, bk.K_F9)
        assert game.edits == 0 and game.level.entities[3].hp == 35 and game.grid[2][13] == 0
        assert game.index == 2 and game.settings.music.volume == 0.8
    finally:
        game.close()


def test_data_demo_writes_every_format_and_reads_it_back(tmp_path):
    demo, game = _data_game(tmp_path)
    try:
        _ui_key(game, bk.K_F1)
        got = {(f, fmt): (size, status) for f, fmt, size, status in game.results}
        out = tmp_path / "level" / "out"
        ok = [(f, fmt) for (f, fmt), (_, st) in got.items() if st == "round trip ok"]
        assert ok == [("entities.json", "json"), ("entities.json", "binary"), ("tiles.csv", "json"),
                      ("tiles.csv", "csv"), ("tiles.csv", "binary"), ("settings.xml", "xml"),
                      ("settings.xml", "binary")]
        for f, fmt in ok:
            size = got[(f, fmt)][0]
            path = out / f"{f.rsplit('.', 1)[0]}.{demo.EXT[fmt]}"
            assert size > 0 and path.stat().st_size == size, (f, fmt)
        refused = {k: st for k, (size, st) in got.items() if size is None}
        assert refused == REFUSED
        assert got[("entities.json", "binary")][0] < got[("entities.json", "json")][0]
        # The world save joins once it exists.
        _ui_key(game, bk.K_F4)
        _ui_key(game, bk.K_F1)
        assert [st for f, fmt, _, st in game.results if f == "save.json" and fmt in ("json", "binary")] == [
            "round trip ok"] * 2
    finally:
        game.close()


REFUSED = {  # the library's own reasons
    ("entities.json", "xml"): "an object cannot be written as XML (from_plain turns it into elements)",
    ("entities.json", "csv"): "CSV is written from an array of rows (arrays or objects)",
    ("tiles.csv", "xml"): "an XML document holds only elements, comments, instructions and a DOCTYPE at the top",
    ("settings.xml", "json"): "a comment node cannot be written as JSON",
    ("settings.xml", "csv"): "row 1: a row must be an array or object",
}


def test_data_demo_streams_a_large_file_a_chunk_at_a_time(tmp_path):
    demo, game = _data_game(tmp_path, records=3000)
    try:
        _ui_key(game, bk.K_F2)
        s = game.stream
        progress, phases = [s["progress"]], [s["phase"]]
        ticks = 0
        while game.stream["phase"] != "done":
            game.step(1 / 60)
            progress.append(s["progress"])
            phases.append(s["phase"])
            ticks += 1
            assert ticks < 500
        assert progress == sorted(progress) and progress[0] < 0.5 and progress[-1] == 1.0
        assert phases.count("write") == 2  # 1 000 records a tick, the first during the key press
        path = tmp_path / "level" / "big.jsonl"
        lines = path.read_text().splitlines()
        assert len(lines) == 3000 and json.loads(lines[7]) == demo.record(7)
        assert s["records"] == 3000 and s["size"] == path.stat().st_size and s["bytes"] == s["size"]
        assert s["hp"] == sum(demo.record(i)["hp"] for i in range(3000))
        assert s["alive"] == sum(1 for i in range(3000) if i % 3)
        assert 0 < s["max_feed"] <= demo.STREAM_CHUNK
        assert phases.count("read") >= s["size"] // demo.STREAM_CHUNK
        assert game.streamed == 1 and game.log[-1].startswith("streamed 3000 records (")
        surface = bk.Surface((demo.W, demo.H))
        game.draw(surface)
    finally:
        game.close()


def test_data_demo_broken_files_show_where_their_error_is(tmp_path):
    demo, game = _data_game(tmp_path)
    try:
        seen = []
        for _ in demo.BAD_FILES:
            _ui_key(game, bk.K_F3)
            name, err, line = game.bad
            seen.append((name, err.line, err.column, err.path, err.message, line))
            assert game.mode == "bad" and game.doc is None and _rows(game) == []
            game.draw(bk.Surface((demo.W, demo.H)))
        assert seen == BAD_SEEN
        assert game.errors_shown == 4
        _ui_key(game, bk.K_F3)
        assert game.bad[0] == demo.BAD_FILES[0]
        _ui_key(game, bk.K_ESCAPE)  # back to browsing, not quitting
        assert game.mode == "browse" and game.running
        _ui_key(game, bk.K_ESCAPE)
        assert not game.running
    finally:
        game.close()


BAD_SEEN = [
    ("missing_comma.json", 4, 3, "", "expected ',' or '}', found '\"'", '  "entities": []'),
    ("mismatched.xml", 3, 15, "", "expected </gravity>, found </weight>", "  <gravity>980</weight>"),
    ("unclosed_quote.csv", 2, 3, "", "a quoted field is not closed", '1,"0,1'),
    ("bad_hp.json", 8, 63, "entities[3].hp", "expected an integer, found a string",
     '    {"name": "bat 3", "kind": "bat", "pos": [330, 100], "hp": "lots", "tags": ["boss"]},'),
]


def test_data_demo_saves_the_world_inside_a_save_document(tmp_path):
    from brightkiln import data, ecs

    demo, game = _data_game(tmp_path)
    try:
        for _ in range(5):
            game.step(1 / 60)
        _ui_key(game, bk.K_F4)
        assert game.world_report == (13, 3, ["Bat"], True)  # 10 entities and each bat's wings
        assert game.index == 3 and game.doc is game.docs["save.json"]
        save = json.loads((tmp_path / "level" / "save.json").read_text())
        assert (save["level"], save["entities"], save["ticks"]) == ("Crystal Cavern", 10, 5)
        assert save["world"]["format"] == "brightkiln-world" and list(save["world"]["prefabs"]) == ["Bat"]
        bats = [e for e in save["world"]["entities"] if e.get("prefab") == "Bat"]
        assert [b["name"] for b in bats] == ["bat 1", "bat 2", "bat 3"]
        assert "Stats" not in bats[0].get("components", {}) and bats[2]["components"]["Stats"] == {"hp": 35}
        # Its tree: the save's keys, the world under them.
        assert [demo.label(n, k) for k, n in game.doc.root.items()][:3] == [
            'level: "Crystal Cavern"', "ticks: 5", "entities: 10"]
        w = ecs.World()
        w.register("Stats", [("hp", "i32"), ("kind", "text")])
        roots = w.load_data(data.Document.load(str(tmp_path / "level" / "save.json")).root["world"])
        assert len(roots) == 10 and len(w) == 13 and w.prefab_names() == ["Bat"]
        w.close()
    finally:
        game.close()


def test_data_demo_same_inputs_same_documents(tmp_path):
    def play(path):
        demo, game = _data_game(path)
        try:
            game.select(game.doc.root["entities"][1]["hp"].id)
            _edit_text(game, demo.KEY_VALUE, "7")
            for key in (bk.K_F1, bk.K_F4, bk.K_PAGEDOWN, bk.K_F3):
                _ui_key(game, key)
            return [game.docs[f].dumps("binary") for f in demo.FILES], game.log[:]
        finally:
            game.close()

    a, b = play(tmp_path / "a"), play(tmp_path / "b")
    assert a[0] == b[0]
    assert [line.replace(str(tmp_path / "a"), "") for line in a[1]] == [
        line.replace(str(tmp_path / "b"), "") for line in b[1]]


def test_data_demo_follows_a_high_dpi_window_and_reflows_on_resize(tmp_path):
    demo, game = _data_game(tmp_path)
    u = game.ui
    try:
        for size in ((demo.W * 2, demo.H * 2), (1600, 1000), (3200, 1200)):
            game.handle(bk.Event(bk.VIDEORESIZE, size=size, window_size=(size[0] // 2, size[1] // 2), scale=2.0,
                                 mods=0))
            assert u.viewport == size and u.scale == 2.0
            game.step(1 / 60)
            game.draw(bk.Surface(size))
            _inside(game, size, game.tree, game.view, game.insp, game.status)
            assert game.scene_size == u.rect(game.view)[2:]
    finally:
        game.close()


def test_data_demo_draws_the_same_on_the_gpu(tmp_path):
    """The browser, the level in its viewport, a broken file and the stream's progress bar draw the same on a Canvas
    as on a Surface, within 2 per channel."""
    if not (gpu.HAS_GPU and gpu.is_available()):
        pytest.skip("no GPU is available here")
    demo, game = _data_game(tmp_path, records=3000)
    try:
        for i, key in enumerate((None, bk.K_F2, bk.K_F3, bk.K_ESCAPE)):
            if key is not None:
                _ui_key(game, key)
            for _ in range(2):
                game.step(1 / 60)
            surface = bk.Surface((demo.W, demo.H))
            game.draw(surface)
            canvas = gpu.Canvas((demo.W, demo.H))
            game.draw(canvas)
            a, b = surface.to_bytes(), canvas.to_bytes()
            worst = max(abs(x - y) for x, y in zip(a, b))
            assert len(a) == len(b) and worst <= 2, f"scene {i}: a channel differs by {worst}"
    finally:
        game.close()


# ---- the audio demo's room, without a window or a sound card


def _audio_game(tmp_path):
    from brightkiln import audio
    sys.path.insert(0, PYTHON_DIR)
    try:
        import audio_demo
    finally:
        sys.path.remove(PYTHON_DIR)
    os.makedirs(tmp_path, exist_ok=True)
    mixer = audio.Mixer(48000, 2)
    return audio_demo, audio_demo.Game(mixer, str(tmp_path)), mixer


def _sound(game, mixer, ticks, keys=(), release=True):
    """Holds `keys` for `ticks` steps, rendering the mixer by hand after each (one tick is 800 frames); returns the
    sound as a list of (left, right) sums of absolute samples, one per tick."""
    _press(game, *keys)
    out = []
    for _ in range(ticks):
        game.step(1 / 60)
        s = mixer.render(800).samples()
        out.append((sum(abs(v) for v in s[0::2]), sum(abs(v) for v in s[1::2])))
    if release:
        _press(game, *keys, down=False)
        game.step(0.0)
    return out


def test_audio_demo_jump_sounds_from_where_the_ball_is(tmp_path):
    demo, game, mixer = _audio_game(tmp_path)
    with mixer:
        mixer.set_bus_muted(game.music_bus, True)
        _sound(game, mixer, 80, [bk.K_LEFT])               # to the left wall
        assert game.pan() < -0.8 and game.bumps == 1
        _sound(game, mixer, 30)                            # let the thud end
        quiet = _sound(game, mixer, 1)
        loud = _sound(game, mixer, 8, [bk.K_SPACE])
        assert game.jumps == 1
        left, right = sum(v[0] for v in loud), sum(v[1] for v in loud)
        assert left > 5 * right > 0 and left > 100 * (quiet[0][0] + 1e-9)
        game.close()


def test_audio_demo_wall_thuds_once_while_pushed_and_coins_ring(tmp_path):
    demo, game, mixer = _audio_game(tmp_path)
    with mixer:
        _sound(game, mixer, 120, [bk.K_RIGHT])
        assert game.bumps == 1 and game.against == {"right"}
        _sound(game, mixer, 60, [bk.K_RIGHT, bk.K_DOWN])    # into the corner: the bottom wall is new
        assert game.bumps == 2 and game.against == {"right", "bottom"}
        cx, cy = demo.COINS[0]
        game.x, game.y = cx + demo.FIELD[0], cy + demo.FIELD[1]
        before = mixer.voice_count
        _sound(game, mixer, 1)
        assert game.coins == 1 and game.coin == 1 and mixer.voice_count == before + 1
        game.close()


def test_audio_demo_music_fades_out_pauses_and_starts_again(tmp_path):
    demo, game, mixer = _audio_game(tmp_path)
    with mixer:
        assert game.music_state() == "playing"
        _sound(game, mixer, 30)
        _sound(game, mixer, 1, [bk.K_p])
        assert game.music_state() == "paused"
        at = mixer.position(game.music)                     # a pause glides to a stop within the tick
        _sound(game, mixer, 30)
        assert mixer.position(game.music) == at
        _sound(game, mixer, 1, [bk.K_p])
        assert game.music_state() == "playing"
        fade = _sound(game, mixer, 1, [bk.K_m]) + _sound(game, mixer, 66)
        assert game.music_state() == "stopped" and "the music has faded out" in game.log
        assert fade[0][0] > fade[50][0] > 0 and fade[-1] == (0.0, 0.0)
        _sound(game, mixer, 1, [bk.K_m])
        assert game.music_state() == "playing"
        assert max(v[0] for v in _sound(game, mixer, 40)) > 0
        game.close()


def test_audio_demo_switches_effects_volume_and_the_hum(tmp_path):
    demo, game, mixer = _audio_game(tmp_path)
    with mixer:
        assert mixer.is_bypassed(game.underwater) and mixer.is_bypassed(game.echo)
        _sound(game, mixer, 1, [bk.K_u, bk.K_e])
        assert not mixer.is_bypassed(game.underwater) and not mixer.is_bypassed(game.echo)
        _sound(game, mixer, 1, [bk.K_MINUS])
        _sound(game, mixer, 1, [bk.K_MINUS])
        assert game.master == 0.8
        _sound(game, mixer, 1, [bk.K_h])
        hum = game.hum
        assert hum is not None and mixer.is_playing(hum)
        mixer.set_bus_muted(game.music_bus, True)
        left = _sound(game, mixer, 50, [bk.K_LEFT])[-1]
        right = _sound(game, mixer, 100, [bk.K_RIGHT])[-1]
        assert left[0] > 3 * left[1] and right[1] > 3 * right[0]   # the hum follows the ball
        _sound(game, mixer, 1, [bk.K_h])
        _sound(game, mixer, 10)
        assert game.hum is None and not mixer.is_playing(hum)
        game.close()


def test_audio_demo_pads_play_from_their_keys_and_hold_pads_follow_the_key(tmp_path):
    demo, game, mixer = _audio_game(tmp_path)
    with mixer:
        _sound(game, mixer, 1, [bk.K_1])
        assert game.board.is_active(0)
        _sound(game, mixer, 30, [bk.K_4], release=False)
        assert game.board.is_active(3)
        _press(game, bk.K_4, down=False)
        _sound(game, mixer, 30)
        assert not game.board.is_active(3)
        _sound(game, mixer, 1, [bk.K_3])
        assert game.board.is_active(2)
        _sound(game, mixer, 1, [bk.K_1])                   # the kick chokes the hi-hat
        _sound(game, mixer, 3)
        assert game.board.is_active(0) and not game.board.is_active(2)
        game.close()


def test_audio_demo_same_inputs_same_sound(tmp_path):
    def play(folder):
        demo, game, mixer = _audio_game(folder)
        with mixer:
            out = []
            for keys, ticks in (([bk.K_h], 1), ([bk.K_RIGHT, bk.K_UP], 40), ([bk.K_SPACE, bk.K_2], 5),
                                ([bk.K_e, bk.K_u], 1), ([bk.K_LEFT], 60), ([bk.K_m], 1), ((), 30), ([bk.K_m], 1),
                                ((), 20)):
                _press(game, *keys)
                for _ in range(ticks):
                    game.step(1 / 60)
                    out.append(mixer.render(800).to_wav("float32"))
                _press(game, *keys, down=False)
                game.step(0.0)
            game.close()
            return out
    a, b = play(tmp_path / "a"), play(tmp_path / "b")
    assert a == b


def test_audio_demo_draws_the_same_on_the_gpu(tmp_path):
    if not (gpu.HAS_GPU and gpu.is_available()):
        pytest.skip("no GPU is available here")
    demo, game, mixer = _audio_game(tmp_path)
    font = bk.Font.builtin()
    with mixer:
        _sound(game, mixer, 1, [bk.K_h, bk.K_e])
        _sound(game, mixer, 20, [bk.K_RIGHT, bk.K_4], release=False)
        surface = bk.Surface((demo.W, demo.H))
        game.draw(surface, font)
        canvas = gpu.Canvas((demo.W, demo.H))
        game.draw(canvas, font)
        a, b = surface.to_bytes(), canvas.to_bytes()
        worst = max(abs(x - y) for x, y in zip(a, b))
        assert len(a) == len(b) and worst <= 2, f"a channel differs by {worst}"
        game.close()
