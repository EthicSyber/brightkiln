"""The Python demos run end to end in both main loops and exit cleanly after a fixed number of frames.

Needs a display (e.g. xvfb-run). The GPU demo also needs a GPU window. BRIGHTKILN_REQUIRE_DISPLAY turns a
window that cannot open into a failure."""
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
    if script == "collide_demo.py":
        assert "actions: move_x, move_y, jump, fire, drop, debug, mode, reset, quit" in r.stdout, r.stdout
        mode = "topdown" if "--top-down" in extra else "platformer"
        assert f"mode: {mode}" in r.stdout and f"mode at the end: {mode}, ticks: " in r.stdout, r.stdout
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
    font = bk.Font(os.path.join(PYTHON_DIR, "..", "tests", "assets", "DejaVuSans.ttf"))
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
