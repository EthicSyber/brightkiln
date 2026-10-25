"""The Python demos run end to end in both main loops and exit cleanly after a fixed number of frames.

Needs a display (e.g. xvfb-run). The GPU demo also needs a GPU window. BRIGHTKILN_REQUIRE_DISPLAY turns a
window that cannot open into a failure."""
import os
import subprocess
import sys

import pytest

import brightkiln as bk
from brightkiln import gpu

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
