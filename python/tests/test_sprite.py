"""Transformed blits (blit's area/scale/angle/flip/pivot/alpha keywords) and clip rectangles, from Python.

The GPU half needs a libbrightkiln built with `--features gpu` and a GPU (a software Vulkan driver works); it is
skipped otherwise, unless BRIGHTKILN_REQUIRE_GPU is set."""
import os

import pytest
from hypothesis import HealthCheck, given, settings, strategies as st

import brightkiln as bk
from brightkiln import gpu

RED, GREEN, BLUE, CLEAR = (255, 0, 0, 255), (0, 255, 0, 255), (0, 0, 255, 255), (0, 0, 0, 0)


def two_tone():
    """4x2: left half red, right half green."""
    s = bk.Surface((4, 2))
    bk.draw.rect(s, RED, (0, 0, 2, 2))
    bk.draw.rect(s, GREEN, (2, 0, 2, 2))
    return s


def picture():
    """A 7x5 opaque image where every pixel differs."""
    s = bk.Surface((7, 5))
    for i in range(35):
        s.set_at((i % 7, i // 7), (i * 7 % 256, 255 - i * 5, i * 31 % 256, 255))
    return s


def test_flip_mirrors():
    d = bk.Surface((8, 8))
    d.blit(two_tone(), (0, 0), flip=(True, False))
    assert d.get_at((0, 0)) == GREEN and d.get_at((3, 1)) == RED


def test_quarter_turn_clockwise_about_the_top_left():
    d = bk.Surface((8, 8))
    d.blit(two_tone(), (4, 0), angle=90)
    assert d.get_at((3, 0)) == RED and d.get_at((2, 3)) == GREEN and d.get_at((1, 0)) == CLEAR


def test_area_scale_alpha():
    d = bk.Surface((8, 8))
    d.blit(two_tone(), (0, 0), (2, 0, 2, 2), scale=(2, 1), alpha=128)
    assert d.get_at((3, 1)) == (0, 128, 0, 128) and d.get_at((4, 0)) == CLEAR


def test_half_turn_about_the_centre_is_a_double_flip():
    src = picture()
    a, b = bk.Surface((20, 20)), bk.Surface((20, 20))
    a.blit(src, (10.5, 10.5), angle=180, pivot="center")  # the pivot on a pixel centre
    b.blit(src, (10.5, 10.5), flip=(True, True), pivot=(3.5, 2.5))
    assert a.to_bytes() == b.to_bytes() and any(a.to_bytes())


def test_center_pivot_uses_the_area_cut_to_the_image():
    src = picture()
    a, b = bk.Surface((20, 20)), bk.Surface((20, 20))
    a.blit(src, (10, 10), (4, 1, 10, 3), scale=2, pivot="center")  # the area is 3 wide after the cut
    b.blit(src, (10, 10), (4, 1, 3, 3), scale=(2, 2), pivot=(1.5, 1.5))
    assert a.to_bytes() == b.to_bytes() and any(a.to_bytes())


def test_default_keywords_match_a_plain_blit():
    src = picture()
    a, b = bk.Surface((12, 12)), bk.Surface((12, 12))
    a.blit(src, (3, 4))
    b.blit(src, (3, 4), angle=0, scale=1, alpha=255, flip=(False, False))
    assert a.to_bytes() == b.to_bytes()


def test_fractional_dest():
    src = picture()
    a, b, c = bk.Surface((12, 12)), bk.Surface((12, 12)), bk.Surface((12, 12))
    a.blit(src, (2.7, 3.2), angle=0)  # with a keyword: nearest pixel
    b.blit(src, (3, 3))
    c.blit(src, (2.7, 3.2))  # without: whole pixels, as before
    assert a.to_bytes() == b.to_bytes() and c.to_bytes() != b.to_bytes()


def test_scales_out_of_range_draw_nothing():
    d = bk.Surface((8, 8))
    d.blit(two_tone(), (0, 0), scale=1e-6)
    d.blit(two_tone(), (0, 0), scale=5000)
    d.blit(two_tone(), (1e12, 0), angle=1)
    assert not any(d.to_bytes())


@pytest.mark.parametrize(
    "kw, exc",
    [
        ({"scale": 0}, ValueError),
        ({"scale": (1, -1)}, ValueError),
        ({"scale": "big"}, TypeError),
        ({"angle": float("nan")}, ValueError),
        ({"angle": True}, TypeError),
        ({"flip": True}, TypeError),
        ({"flip": (1, 0)}, TypeError),
        ({"pivot": "middle"}, ValueError),
        ({"pivot": (1, float("inf"))}, ValueError),
        ({"alpha": 256}, ValueError),
        ({"alpha": 0.5}, ValueError),
        ({"area": (0, 0, 2)}, TypeError),
        ({"area": (0, 0, 2, 2**40)}, OverflowError),
    ],
)
def test_bad_keywords_are_rejected(kw, exc):
    with pytest.raises(exc):
        bk.Surface((4, 4)).blit(two_tone(), (0, 0), **kw)


def test_bad_dest_with_keywords():
    with pytest.raises(ValueError):
        bk.Surface((4, 4)).blit(two_tone(), (float("nan"), 0), angle=10)
    with pytest.raises(TypeError):
        bk.Surface((4, 4)).blit(two_tone(), (0,), angle=10)
    s = bk.Surface((4, 4))
    with pytest.raises(ValueError):
        s.blit(s, (0, 0), angle=10)


def test_clip_limits_drawing_not_reading():
    s = bk.Surface((10, 8))
    assert s.get_clip() == (0, 0, 10, 8)
    s.set_clip((2, -3, 5, 100))
    assert s.get_clip() == (2, 0, 5, 8)
    s.fill(BLUE)
    bk.draw.rect(s, RED, (0, 0, 10, 2))
    s.blit(two_tone(), (6, 6), scale=2)
    assert s.get_at((0, 0)) == CLEAR and s.get_at((2, 0)) == RED and s.get_at((6, 1)) == RED
    assert s.get_at((7, 0)) == CLEAR and s.get_at((3, 5)) == BLUE and s.get_at((6, 7)) == RED
    assert s.get_at((8, 7)) == CLEAR  # the rest falls outside the clip
    s.set_clip((0, 0, 0, 0))
    s.fill(GREEN)
    assert s.get_at((3, 5)) == BLUE and s.get_clip()[2:] == (0, 0)
    s.set_clip(None)
    assert s.get_clip() == (0, 0, 10, 8)
    s.fill(GREEN)
    assert s.get_at((0, 0)) == GREEN
    with pytest.raises(TypeError):
        s.set_clip((1, 2))


# ------------------------------------------------------------------- GPU

REQUIRE = bool(os.environ.get("BRIGHTKILN_REQUIRE_GPU"))


@pytest.fixture(scope="module")
def ctx():
    reason = None
    if not gpu.HAS_GPU:
        reason = "libbrightkiln was built without GPU support"
    else:
        try:
            return gpu.default_context()
        except (bk.BrightkilnError, RuntimeError) as e:
            reason = str(e)
    if REQUIRE:
        pytest.fail(f"GPU required but unavailable: {reason}")
    pytest.skip(reason)


def both(ctx, size, draw):
    """Run `draw(target, image)` on a software surface and a canvas; return both pictures."""
    src = picture()
    soft, cv, img = bk.Surface(size), ctx.canvas(size), ctx.image(src)
    soft.fill((10, 20, 30))
    cv.clear((10, 20, 30))
    draw(soft, src)
    draw(cv, img)
    return soft.to_bytes(), cv.to_bytes()


def test_canvas_blit_matches_surface(ctx):
    def draw(t, img):
        t.set_clip((3, 2, 30, 25))
        t.blit(img, (20.4, 15.7), (1, 0, 6, 4), scale=(3, 2.25), angle=-37, flip=(False, True), pivot="center")
        t.blit(img, (5, 5), angle=90)
        t.set_clip(None)
        t.blit(img, (30, 30), scale=0.5, pivot=(7, 5))

    soft, hard = both(ctx, (40, 36), draw)
    assert soft == hard


def test_canvas_faded_blit_within_2(ctx):
    soft, hard = both(ctx, (24, 24), lambda t, img: t.blit(img, (12, 12), angle=200, alpha=150, pivot="center"))
    assert max(abs(a - b) for a, b in zip(soft, hard)) <= 2


def test_canvas_clip(ctx):
    cv = ctx.canvas((16, 12))
    assert cv.get_clip() == (0, 0, 16, 12)
    cv.clear(BLUE)
    cv.set_clip((4, 4, 100, 2))
    assert cv.get_clip() == (4, 4, 12, 2)
    cv.clear(RED)
    bk.draw.rect(cv, GREEN, (0, 0, 16, 5))
    cv.set_clip(None)
    assert cv.get_clip() == (0, 0, 16, 12)
    s = cv.read()
    assert s.get_at((3, 4)) == BLUE and s.get_at((4, 4)) == GREEN and s.get_at((15, 5)) == RED and s.get_at((4, 6)) == BLUE
    with pytest.raises(TypeError):
        cv.blit(picture(), (0, 0), angle=3)  # a Surface, not a gpu.Image


@settings(max_examples=25, deadline=None, suppress_health_check=[HealthCheck.function_scoped_fixture])
@given(
    x=st.floats(-10, 40),
    y=st.floats(-10, 40),
    angle=st.floats(-720, 720),
    sx=st.floats(0.2, 4),
    sy=st.floats(0.2, 4),
    flip=st.tuples(st.booleans(), st.booleans()),
    pivot=st.tuples(st.floats(-3, 10), st.floats(-3, 8)),
)
def test_canvas_matches_surface_for_any_opaque_transform(ctx, x, y, angle, sx, sy, flip, pivot):
    soft, hard = both(ctx, (32, 32), lambda t, img: t.blit(img, (x, y), scale=(sx, sy), angle=angle, flip=flip, pivot=pivot))
    assert soft == hard, (x, y, angle, sx, sy, flip, pivot)
