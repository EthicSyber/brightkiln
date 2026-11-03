"""Python GPU API: the same bk.draw calls must give the same pixels on a software Surface and a GPU Canvas.

Needs a libbrightkiln built with `--features gpu` and a GPU (a software Vulkan driver works). Skipped
otherwise, unless BRIGHTKILN_REQUIRE_GPU is set, in which case a missing GPU is a failure."""
import os

import pytest
from hypothesis import HealthCheck, given, settings, strategies as st

import brightkiln as bk
from brightkiln import gpu

REQUIRE = bool(os.environ.get("BRIGHTKILN_REQUIRE_GPU"))


def _unavailable(reason):
    if REQUIRE:
        pytest.fail(f"GPU required but unavailable: {reason}")
    pytest.skip(reason)


@pytest.fixture(scope="module")
def ctx():
    if not gpu.HAS_GPU:
        _unavailable("libbrightkiln was built without GPU support")
    try:
        return gpu.default_context()
    except (bk.BrightkilnError, RuntimeError) as e:
        _unavailable(str(e))


def sprite(opaque=True):
    s = bk.Surface((24, 20))
    a = 255 if opaque else 160
    s.fill((30, 60, 200, a))
    bk.draw.circle(s, (255, 220, 80, a), (12, 10), 9)
    bk.draw.rect(s, (10, 200, 90, a), (0, 0, 6, 6))
    bk.draw.rect(s, (200, 30, 30, 90 if not opaque else 255), (18, 14, 6, 6))
    return s


def worst(a, b):
    assert len(a) == len(b)
    return max((abs(x - y) for x, y in zip(a, b)), default=0)


def both(ctx, size, draw, *, tol=0, bg=(10, 12, 20)):
    """Run `draw(target)` on a fresh Surface and a fresh Canvas and compare every byte."""
    cv, sw = gpu.Canvas(size, ctx), bk.Surface(size)
    cv.clear(bg)
    sw.fill(bg)
    draw(cv)
    draw(sw)
    got, want = cv.read().to_bytes(), sw.to_bytes()
    assert worst(got, want) <= tol, f"largest byte difference {worst(got, want)} (tolerance {tol})"


def test_the_adapter_has_a_name(ctx):
    assert isinstance(ctx.adapter, str) and len(ctx.adapter) > 3


def test_a_new_canvas_is_transparent_like_a_new_surface(ctx):
    assert gpu.Canvas((13, 7), ctx).read().to_bytes() == bytes(13 * 7 * 4)


def test_clear_matches_fill_for_awkward_widths(ctx):
    for size in [(1, 1), (37, 23), (65, 3), (300, 5)]:
        both(ctx, size, lambda t: t.fill((1, 2, 3)))


STAR = [(50, 5), (66, 40), (30, 15), (70, 15), (34, 40)]
SCENES = {
    "rect": lambda t: bk.draw.rect(t, (200, 60, 60), (5, 5, 30, 20)),
    "rect_outline": lambda t: bk.draw.rect(t, (240, 200, 80), (4, 4, 40, 30), 3),
    "rect_off_canvas": lambda t: bk.draw.rect(t, (1, 2, 3), (-10, -10, 30, 30)),
    "circle": lambda t: bk.draw.circle(t, (80, 200, 140), (40, 30), 18),
    "ring_width_1": lambda t: bk.draw.circle(t, (120, 160, 255), (40, 30), 22, 1),
    "ring_width_4": lambda t: bk.draw.circle(t, (120, 160, 255), (40, 30), 22, 4),
    "circle_partly_off": lambda t: bk.draw.circle(t, (9, 99, 199), (2, 2), 30),
    "line": lambda t: bk.draw.line(t, (255, 255, 255), (2, 3), (70, 55)),
    "thick_line": lambda t: bk.draw.line(t, (200, 120, 255), (2, 55), (75, 5), 6),
    "polygon": lambda t: bk.draw.polygon(t, (255, 160, 40), STAR),
    "polygon_outline": lambda t: bk.draw.polygon(t, (255, 160, 40), STAR, 2),
    "extreme_coordinates": lambda t: [
        bk.draw.line(t, (255, 0, 0), (-(2**31), -(2**31)), (2**31 - 1, 2**31 - 1)),
        bk.draw.circle(t, (0, 255, 0), (2**31 - 1, -(2**31)), 2**31 - 1),
        bk.draw.circle(t, (0, 0, 255), (40, 30), 2**31 - 1, 1),
        bk.draw.polygon(t, (9, 9, 9), [(-(2**31), -(2**31)), (2**31 - 1, 0), (0, 2**31 - 1)]),
        bk.draw.rect(t, (7, 7, 7), (2**31 - 2, 0, 2**31 - 1, 5), 3),
    ],
}


@pytest.mark.parametrize("name", sorted(SCENES))
def test_every_primitive_draws_the_same_pixels_on_gpu_and_software(ctx, name):
    both(ctx, (80, 60), SCENES[name])


def test_translucent_blending_agrees_within_rounding(ctx):
    def draw(t):
        bk.draw.rect(t, (255, 0, 0, 128), (5, 5, 40, 30))
        bk.draw.circle(t, (0, 255, 0, 90), (40, 30), 22)

    both(ctx, (80, 60), draw, tol=3)


def test_images_blit_like_surfaces(ctx):
    for opaque, tol in [(True, 0), (False, 2)]:
        s = sprite(opaque)
        img = gpu.Image(s, ctx)
        assert img.get_size() == (24, 20)
        cv, sw = gpu.Canvas((60, 45), ctx), bk.Surface((60, 45))
        cv.clear((40, 40, 60))
        sw.fill((40, 40, 60))
        for pos in [(5, 5), (30, 20), (-12, -10), (50, 35), (500, 500)]:
            cv.blit(img, pos)
            sw.blit(s, pos)
        assert worst(cv.read().to_bytes(), sw.to_bytes()) <= tol


def test_draw_rejects_bad_arguments_on_a_canvas_exactly_like_on_a_surface(ctx):
    cv = gpu.Canvas((8, 8), ctx)
    for bad_color in [(256, 0, 0), (-1, 0, 0), (1, 2), (1.5, 0, 0), None]:
        with pytest.raises((ValueError, TypeError)):
            bk.draw.rect(cv, bad_color, (0, 0, 1, 1))
    for v in [2**31, -(2**31) - 1, 10**30]:
        with pytest.raises(OverflowError):
            bk.draw.rect(cv, (1, 2, 3), (v, 0, 1, 1))
    with pytest.raises(ValueError):
        bk.draw.circle(cv, (1, 2, 3), (float("nan"), 0), 3)
    with pytest.raises(TypeError):
        bk.draw.rect(object(), (1, 2, 3), (0, 0, 1, 1))  # not a Surface or Canvas


def test_blit_needs_an_image_not_a_surface(ctx):
    with pytest.raises(TypeError, match="gpu.Image"):
        gpu.Canvas((8, 8), ctx).blit(sprite())


def test_an_image_from_another_context_is_refused_with_a_clear_message(ctx):
    other = gpu.Context()
    img = gpu.Image(sprite(), other)
    with pytest.raises(bk.BrightkilnError, match="different GPU contexts"):
        gpu.Canvas((8, 8), ctx).blit(img)


@pytest.mark.parametrize("size", [(0, 5), (5, 0), (2**31, 1), (2**32 - 1, 2**32 - 1)])
def test_bad_canvas_sizes_raise_instead_of_crashing(ctx, size):
    with pytest.raises(bk.BrightkilnError):
        gpu.Canvas(size, ctx)


def test_negative_or_non_integer_sizes_are_rejected_before_reaching_native_code(ctx):
    for size in [(-1, 5), (1.5, 2), "ab", None]:
        with pytest.raises((ValueError, TypeError)):
            gpu.Canvas(size, ctx)


def test_canvases_and_images_outlive_their_context(ctx):
    c = gpu.Context()
    cv, img = c.canvas((16, 16)), c.image(sprite())
    c.close()
    with pytest.raises(ValueError):
        c.canvas((4, 4))  # a closed context makes nothing new...
    cv.clear((1, 2, 3))
    cv.blit(img, (2, 2))  # ...but what it already made keeps working
    assert cv.read().get_at((0, 0)) == (1, 2, 3, 255)


def test_image_must_come_from_a_surface(ctx):
    with pytest.raises(TypeError):
        gpu.Image("not a surface", ctx)


# --------------------------------------------------------------------------- random scenes
COORD = st.integers(-40, 110)
COLOR = st.tuples(*[st.integers(0, 255)] * 3)
OPS = st.one_of(
    st.tuples(st.just("rect"), COLOR, st.tuples(COORD, COORD, st.integers(-5, 70), st.integers(-5, 70)), st.integers(0, 6)),
    st.tuples(st.just("line"), COLOR, st.tuples(COORD, COORD), st.tuples(COORD, COORD), st.integers(0, 9)),
    st.tuples(st.just("circle"), COLOR, st.tuples(COORD, COORD), st.integers(-2, 45), st.integers(0, 4)),
    st.tuples(st.just("polygon"), COLOR, st.lists(st.tuples(COORD, COORD), max_size=7), st.integers(0, 3)),
    st.tuples(st.just("blit"), st.just(None), st.tuples(COORD, COORD)),
)


@settings(max_examples=40, deadline=None, suppress_health_check=[HealthCheck.function_scoped_fixture])
@given(ops=st.lists(OPS, min_size=1, max_size=20))
def test_random_opaque_scenes_are_pixel_identical(ctx, ops):
    s = sprite(opaque=True)
    img = gpu.Image(s, ctx)

    def draw(t):
        for op in ops:
            kind = op[0]
            if kind == "rect":
                bk.draw.rect(t, op[1], op[2], op[3])
            elif kind == "line":
                bk.draw.line(t, op[1], op[2], op[3], op[4])
            elif kind == "circle":
                bk.draw.circle(t, op[1], op[2], op[3], op[4])
            elif kind == "polygon":
                bk.draw.polygon(t, op[1], op[2], op[3])
            else:
                if isinstance(t, gpu.Canvas):
                    t.blit(img, op[2])
                else:
                    t.blit(s, op[2])

    both(ctx, (67, 53), draw)


# ------------------------------------------------------------------------------------------ text
FONT = os.path.join(os.path.dirname(__file__), "..", "..", "tests", "assets", "DejaVuSans.ttf")


@pytest.mark.parametrize("builtin", [True, False])
@pytest.mark.parametrize("size", [8, 14.5, 24, 60])
def test_font_draw_puts_the_same_glyphs_on_gpu_and_software(ctx, size, builtin):
    font = bk.Font.builtin() if builtin else bk.Font(FONT)
    both(ctx, (260, 120), lambda t: font.draw(t, "Hello, brightkiln!\nsecond line", (6, 4), size, (240, 120, 60)), tol=2)


def test_font_draw_clips_and_handles_unicode_on_both(ctx):
    font = bk.Font(FONT)

    def draw(t):
        font.draw(t, "Wörld ✓ 日本語", (-20, -4), 22, (255, 255, 255))
        font.draw(t, "edge", (170, 60), 22, (255, 200, 0, 140))
        font.draw(t, "gone", (5000, 5000), 22)

    both(ctx, (200, 80), draw, tol=3)


def test_builtin_font_marks_match_on_gpu_and_software(ctx):
    font = bk.Font.builtin()
    both(ctx, (220, 40), lambda t: font.draw(t, "\u2190 \u2191 \u2192 \u2193  \u22121", (4, 6), 24, (120, 240, 160)), tol=2)


def test_font_draw_rejects_bad_arguments_on_a_canvas(ctx):
    font, cv = bk.Font.builtin(), gpu.Canvas((20, 20), ctx)
    for bad_size in [0, -3, 513, float("nan"), True, "16"]:
        with pytest.raises(ValueError):
            font.draw(cv, "x", (0, 0), bad_size)
    with pytest.raises(TypeError):
        font.draw(object(), "x", (0, 0), 16)
    with pytest.raises(OverflowError):
        font.draw(cv, "x", (2**31, 0), 16)
    with pytest.raises(ValueError):
        font.draw(cv, "x", (0, 0), 16, (300, 0, 0))


def test_a_resized_canvas_keeps_its_top_left_pixels_like_a_surface(ctx):
    for size in [(20, 6), (7, 13), (3, 3)]:
        cv, s = ctx.canvas((16, 12)), bk.Surface((16, 12))
        for t in (cv, s):
            bk.draw.rect(t, (200, 40, 90, 255), (1, 1, 9, 5))
            bk.draw.rect(t, (20, 140, 90, 255), (6, 3, 8, 8))
            t.set_clip((2, 2, 3, 3))
            t.resize(size)
            assert t.get_clip() == (0, 0) + size
            bk.draw.rect(t, (9, 9, 9), (0, 0, 2, 2))
        assert cv.get_size() == size
        assert cv.to_bytes() == s.to_bytes(), size
    cv = ctx.canvas((4, 4))
    with pytest.raises(ValueError):
        cv.resize((1 << 20, 1))
    assert cv.get_size() == (4, 4)
