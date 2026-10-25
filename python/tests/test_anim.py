"""Sprite sheets, frame animations and render to texture (gpu.Canvas.to_image), from Python.

The GPU tests need a libbrightkiln built with `--features gpu` and a GPU (a software Vulkan driver works); they are
skipped otherwise, unless BRIGHTKILN_REQUIRE_GPU is set."""
import os

import pytest
from hypothesis import given, settings, strategies as st

import brightkiln as bk
from brightkiln import gpu

from test_sprite import ctx, picture  # noqa: F401  (ctx is a fixture)


def test_sheet_grid_and_gaps():
    s = bk.SpriteSheet((100, 70), (32, 32))
    assert (s.columns, s.rows, len(s)) == (3, 2, 6)
    assert s[0] == (0, 0, 32, 32) and s[4] == (32, 32, 32, 32) and s[-1] == (64, 32, 32, 32)
    assert list(s)[1] == (32, 0, 32, 32)
    g = bk.SpriteSheet(bk.Surface((54, 20)), (16, 16), margin=2, spacing=1)
    assert len(g) == 3 and g[2] == (36, 2, 16, 16) and g.frame_size == (16, 16)
    assert len(bk.SpriteSheet((10, 100), (16, 16))) == 0
    with pytest.raises(IndexError):
        s[6]
    with pytest.raises(TypeError):
        s[1.0]
    for bad in ({"frame_size": (0, 4)}, {"frame_size": (4, 4), "margin": -1}, {"frame_size": (4, 4), "spacing": 1.5}):
        with pytest.raises((ValueError, bk.BrightkilnError)):
            bk.SpriteSheet((10, 10), **bad)


def steps(a, dt, n):
    out = []
    for _ in range(n):
        out.append(a.frame)
        a.update(dt)
    return out


def test_animation_modes():
    assert steps(bk.Animation([7, 8, 9], 0.1), 0.05, 8) == [7, 7, 8, 8, 9, 9, 7, 7]
    once = bk.Animation([7, 8, 9], 0.1, "once")
    assert steps(once, 0.1, 5) == [7, 8, 9, 9, 9] and once.finished
    once.restart()
    assert not once.finished and once.frame == 7 and once.time == 0
    assert steps(bk.Animation(range(4), 0.1, "pingpong"), 0.1, 9) == [0, 1, 2, 3, 2, 1, 0, 1, 2]
    a = bk.Animation([0, 1, 2], [0.1, 0.3, 0.2])
    a.time = 0.35
    assert (a.frame, a.step) == (1, 1) and a.time == pytest.approx(0.35)
    assert a.update(0.1) == 2
    assert bk.Animation(bk.SpriteSheet((64, 16), (16, 16)), 0.1).update(0.35) == 3


def test_animation_ignores_bad_updates_and_rejects_bad_input():
    a = bk.Animation([1, 2], 0.5)
    for dt in (-1, float("nan"), float("inf"), 0):
        a.update(dt)
    assert a.time == 0
    with pytest.raises(TypeError):
        a.update("1")
    for args in (([], 0.1), ([1], 0), ([1], -1), ([1], float("nan")), ([1, 2], [0.1]), ([-1], 0.1),
                 ([1], 0.1, "bounce"), ([True], 0.1)):
        with pytest.raises((ValueError, TypeError)):
            bk.Animation(*args)


@settings(max_examples=50, deadline=None)
@given(st.lists(st.integers(1, 400), min_size=1, max_size=6), st.sampled_from(["loop", "once", "pingpong"]),
       st.lists(st.integers(0, 900), max_size=30))
def test_animation_matches_a_model(ms, mode, updates):
    """Durations and updates in whole milliseconds: the frame follows from the total time alone."""
    a = bk.Animation(list(range(len(ms))), [m / 1000 for m in ms], mode)
    seq = list(range(len(ms)))
    if mode == "pingpong" and len(ms) > 2:
        seq += list(range(len(ms) - 2, 0, -1))
    t = 0
    for u in updates:
        a.update(u / 1000)
        t += u
    period = sum(ms[i] for i in seq)
    if mode == "once" and t >= sum(ms):
        want = len(ms) - 1
    else:
        r = t if mode == "once" else t % period
        for want in seq:
            if r < ms[want]:
                break
            r -= ms[want]
    assert a.frame == want
    assert a.finished == (mode == "once" and t >= sum(ms))


def test_to_image_draws_like_read(ctx):  # noqa: F811
    src = ctx.canvas((20, 14))
    src.clear((0, 0, 0, 0))
    bk.draw.circle(src, (240, 120, 40, 180), (10, 7), 6)
    src.blit(ctx.image(picture()), (2, 2), angle=20)
    snap = src.to_image()
    assert isinstance(snap, gpu.Image) and snap.get_size() == (20, 14)
    uploaded = ctx.image(src.read())
    src.clear((255, 0, 255))  # does not change the copy

    def scene(img):
        cv = ctx.canvas((64, 48))
        cv.clear((10, 20, 30))
        cv.blit(img, (1, 1))
        cv.blit(img, (40.5, 30.25), pivot="center", angle=-30, scale=(2, 1.5), alpha=200)
        return cv.to_bytes()

    assert scene(snap) == scene(uploaded)
    src.blit(src.to_image(), (0, 0))  # onto its own canvas: fine


@pytest.mark.skipif(not os.environ.get("DISPLAY") or not gpu.HAS_WINDOW,
                    reason="needs DISPLAY and a libbrightkiln built with GPU window support (try xvfb-run)")
def test_window_context_offscreen_canvas():
    try:
        win = gpu.Window((32, 24), "to_image")
    except (bk.BrightkilnError, RuntimeError) as e:
        pytest.skip(f"no GPU window here: {e}")
    with win:
        off = win.context.canvas((8, 8))
        off.clear((0, 200, 100))
        win.canvas.clear((0, 0, 0))
        win.canvas.blit(off.to_image(), (4, 4), scale=2)
        assert win.canvas.get_at((5, 5)) == (0, 200, 100, 255) and win.canvas.get_at((19, 19)) == (0, 200, 100, 255)
        assert win.canvas.get_at((2, 2)) == (0, 0, 0, 255)
        assert win.context is win.context
        win.flip()
