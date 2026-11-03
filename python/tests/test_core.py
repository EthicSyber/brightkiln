import os
import pytest
from hypothesis import given, settings, strategies as st
import brightkiln as bk

FONT = os.path.join(os.path.dirname(__file__), "..", "..", "tests", "assets", "DejaVuSans.ttf")
RED = (255, 0, 0, 255)
i32 = st.integers(-(2**31), 2**31 - 1)
chan = st.integers(0, 255)
color = st.tuples(chan, chan, chan) | st.tuples(chan, chan, chan, chan)


def test_basic_drawing():
    s = bk.Surface((32, 32))
    s.fill((10, 20, 30))
    bk.draw.rect(s, RED, (4, 4, 8, 8))
    bk.draw.circle(s, (0, 255, 0), (24, 24), 5)
    bk.draw.line(s, (255, 255, 255), (0, 31), (31, 31))
    bk.draw.polygon(s, (0, 0, 255), [(16, 2), (30, 2), (23, 14)])
    assert s.get_at((6, 6)) == RED
    assert s.get_at((24, 24)) == (0, 255, 0, 255)
    assert s.get_at((0, 0)) == (10, 20, 30, 255)
    assert s.get_at((23, 6)) == (0, 0, 255, 255)


def test_outline_widths():
    s = bk.Surface((40, 40))
    bk.draw.rect(s, RED, (5, 5, 30, 30), 2)
    assert s.get_at((5, 5)) == RED and s.get_at((20, 20)) == (0, 0, 0, 0)
    bk.draw.circle(s, RED, (20, 20), 10, 1)
    assert s.get_at((30, 20)) == RED


@pytest.mark.parametrize("bad", [(256, 0, 0), (-1, 0, 0), (1, 2), (1, 2, 3, 4, 5), (1.5, 0, 0), ("a", 0, 0), None, 5])
def test_bad_colors_are_rejected(bad):
    s = bk.Surface((4, 4))
    with pytest.raises((ValueError, TypeError)):
        s.fill(bad)


@pytest.mark.parametrize("v", [2**31, -(2**31) - 1, 2**63, 10**30])
def test_out_of_range_ints_raise_instead_of_wrapping(v):
    s = bk.Surface((4, 4))
    with pytest.raises(OverflowError):
        bk.draw.rect(s, RED, (v, 0, 1, 1))
    with pytest.raises(OverflowError):
        s.set_at((0, v), RED)


@pytest.mark.parametrize("v", [float("nan"), float("inf")])
def test_non_finite_floats_rejected(v):
    with pytest.raises(ValueError):
        bk.draw.circle(bk.Surface((4, 4)), RED, (v, 0), 3)


def test_type_errors():
    s = bk.Surface((4, 4))
    with pytest.raises(TypeError):
        s.blit("not a surface")
    with pytest.raises(TypeError):
        bk.draw.line(s, RED, 5, (1, 1))
    with pytest.raises(TypeError):
        bk.draw.rect(s, RED, (True, 0, 1, 1))


def test_surface_size_limits_and_empty():
    with pytest.raises(MemoryError):
        bk.Surface((2**31, 2**31))
    with pytest.raises(ValueError):
        bk.Surface((-1, 5))
    e = bk.Surface((0, 0))
    bk.draw.rect(e, RED, (0, 0, 10, 10))
    assert e.to_bytes() == b"" and e.get_size() == (0, 0)


def test_get_at_bounds_and_self_blit():
    s = bk.Surface((4, 4))
    with pytest.raises(IndexError):
        s.get_at((4, 0))
    with pytest.raises(ValueError):
        s.blit(s)
    c = s.copy(); c.fill(RED); s.blit(c, (1, 1)); assert s.get_at((3, 3)) == RED


def test_png_roundtrip_via_files(tmp_path):
    s = bk.Surface((9, 7))
    s.fill((1, 2, 3)); s.set_at((4, 3), (250, 100, 5, 128))
    p = tmp_path / "t.png"
    bk.image.save(s, p)
    assert bk.image.load(p).to_bytes() == s.to_bytes()
    assert bk.image.frombytes(s.to_bytes(), (9, 7)).to_bytes() == s.to_bytes()


@pytest.mark.parametrize("data", [b"", b"x", b"\x89PNG\r\n\x1a\n", os.urandom(300)])
def test_garbage_images_raise_valueerror(data):
    with pytest.raises(ValueError):
        bk.image.loads(data)


def test_frombytes_length_mismatch():
    with pytest.raises(ValueError):
        bk.image.frombytes(b"\0" * 15, (2, 2))


def test_fonts():
    f = bk.Font(FONT)
    w, h = f.size("Hello", 20)
    assert w > 30 and h >= 20
    s = f.render("Hi", 24, (255, 255, 255))
    assert any(s.to_bytes()[3::4])  # some non-transparent pixel
    for bad in (0, -3, 513, float("nan"), True, "16"):
        with pytest.raises(ValueError):
            f.size("x", bad)
    with pytest.raises(ValueError):
        bk.Font(data=b"not a font")
    with pytest.raises(TypeError):
        bk.Font()


def test_the_builtin_font():
    f = bk.Font.builtin()
    assert f.size("", 16) == (0, 19)  # one line at 16 px
    w, h = f.size("Hello", 20)
    assert w > 30 and h >= 20
    data = bk.Font.builtin_data()
    assert data[:4] == b"\x00\x01\x00\x00" and data == bk.Font.builtin_data()
    loaded = bk.Font(data=data)
    for text in ["Hi there", "Move: \u2190 \u2191 \u2192 \u2193", "\u22121 +1"]:
        assert f.render(text, 22).to_bytes() == loaded.render(text, 22).to_bytes()
    # The arrows and the minus sign have glyphs of their own, not the placeholder box.
    box = f.render("\u0100", 30).to_bytes()
    marks = [f.render(ch, 30).to_bytes() for ch in "\u2190\u2191\u2192\u2193\u2212"]
    assert box not in marks and len(set(marks)) == 5
    assert f.size("\u2212", 30) == f.size("+", 30)
    assert bk.Font.builtin() is not f
    for bad in (0, 513):
        with pytest.raises(ValueError):
            f.size("x", bad)


def test_unicode_text_does_not_crash():
    f = bk.Font(FONT)
    f.render("héllo wörld ✓ 日本語 \U0001F600\nline two", 18)


@settings(max_examples=150, deadline=None)
@given(a=i32, b=i32, c=i32, d=i32, col=color, w=st.integers(0, 2**31 - 1))
def test_any_valid_args_never_crash(a, b, c, d, col, w):
    s = bk.Surface((24, 24))
    bk.draw.rect(s, col, (a, b, c, d), min(w, 5))
    bk.draw.line(s, col, (a, b), (c, d), min(w, 9))
    bk.draw.circle(s, col, (a, b), c, min(w, 3))
    bk.draw.polygon(s, col, [(a, b), (c, d), (b, c)])
    s.set_at((a, b), col)
    assert len(s.to_bytes()) == 24 * 24 * 4


@settings(max_examples=60, deadline=None)
@given(w=st.integers(1, 16), h=st.integers(1, 16), data=st.binary(min_size=0, max_size=1024))
def test_frombytes_roundtrips_or_rejects(w, h, data):
    if len(data) == w * h * 4:
        assert bk.image.frombytes(data, (w, h)).to_bytes() == data
    else:
        with pytest.raises(ValueError):
            bk.image.frombytes(data, (w, h))


def test_python_and_native_versions_agree():
    v = bk._L.bk_version()
    assert f"{v >> 16}.{(v >> 8) & 255}.{v & 255}" == bk.__version__


def test_surface_resize_keeps_pixels_and_checks_sizes():
    s = bk.Surface((3, 2))
    s.fill((1, 2, 3))
    s.set_clip((1, 1, 1, 1))
    s.resize((4, 4))
    assert s.get_size() == (4, 4)
    assert s.get_clip() == (0, 0, 4, 4)
    assert s.get_at((2, 1)) == (1, 2, 3, 255) and s.get_at((3, 1)) == (0, 0, 0, 0) and s.get_at((0, 3)) == (0, 0, 0, 0)
    with pytest.raises(ValueError):
        s.resize((1 << 20, 1 << 20))
    with pytest.raises(TypeError):
        s.resize(5)
    assert s.get_size() == (4, 4)


def test_window_options_are_checked_before_a_window_opens():
    if not hasattr(bk._L, "bk_display_open_ex"):
        pytest.skip("no window support")
    with pytest.raises(ValueError, match="at least 1 x 1"):
        bk.display.set_mode((0, 10), follow=True)
    with pytest.raises(ValueError, match="larger than the maximum"):
        bk.display.set_mode((100, 100), min_size=(200, 0), max_size=(150, 150))
    with pytest.raises(TypeError):
        bk.display.set_mode((100, 100), follow="yes")
    with pytest.raises(TypeError):
        bk.display.set_mode((100, 100), resizable=1)
    with pytest.raises(TypeError):
        bk.display.set_mode((100, 100), min_size=7)
