"""The text engine from Python (0.35): styles as CSS and keywords, font sets, rich text edited as Rust edits it,
layouts with the Rust tests' numbers, hit testing in str indices, glyph bitmaps drawing what `Layout.draw` draws,
and bad values."""
import copy
import os

import pytest

import brightkiln as bk
from brightkiln import text
from brightkiln.text import Affinity, Align, FontSet, RichText, Style, TextError

HERE = os.path.dirname(os.path.abspath(__file__))
DEJAVU = os.path.join(HERE, "..", "..", "tests", "assets", "DejaVuSans.ttf")
PAIR = os.path.join(HERE, "..", "..", "tests", "assets", "fonts", "pair.ttc")


def test_styles_from_keywords_and_css():
    s = Style(font_size=24, font_weight="bold", color=(0.8, 0, 0))
    assert s.to_css() == "font-size: 24px; font-weight: 700; color: #cc0000"
    assert (s.font_size, s.font_weight, s.size_px, s.weight, s.color) == ("24px", "700", 24.0, 700.0,
                                                                          (0.8, 0.0, 0.0, 1.0))
    assert s.get("font-size") == s.get("font_size") == "24px" and s.font_style is None
    assert Style.from_css(s.to_css()) == s and hash(Style.from_css(s.to_css())) == hash(s)
    # The Rust doc example's text.
    f = Style(font_family=["Inter", "sans-serif"], font_size=24, font_weight=700, color="#c00")
    assert f.to_css() == 'font-family: "Inter", sans-serif; font-size: 24px; font-weight: 700; color: #cc0000'
    assert f.families == ["Inter", "sans-serif"]
    assert Style(font_family=['A "quoted"; name']).families == ['A "quoted"; name']
    assert Style(text_decoration="underline wavy red").to_css() == (
        "text-decoration-line: underline; text-decoration-color: #ff0000; text-decoration-style: wavy; "
        "text-decoration-thickness: auto")  # the shorthand sets every longhand
    assert Style(line_height=1.5, letter_spacing=2, font_stretch=75, font_style="oblique 10deg").to_css() == (
        "font-style: oblique 10deg; font-stretch: 75%; line-height: 1.5; letter-spacing: 2px")
    assert Style(color=(0.1, 0.2, 0.3, 0.5)).color == pytest.approx((0.1, 0.2, 0.3, 0.5))
    assert Style().to_css() == "" and not Style() and Style(font_size=None) == Style()
    r = s.replace(font_size=None, font_style="italic")
    assert r.to_css() == "font-weight: 700; font-style: italic; color: #cc0000" and s.font_size == "24px"
    assert Style(font_size="1.5em").size_px is None and Style(font_weight="bolder").weight is None
    with pytest.raises(TextError, match="font-size"):
        Style.from_css("font-size: big")
    with pytest.raises(TextError):
        Style(font_size=-3)
    with pytest.raises(TypeError, match="no property"):
        Style(size=3)
    with pytest.raises(TypeError):
        Style(font_size=True)
    with pytest.raises(AttributeError):
        s.font_size = "3px"


def test_font_sets():
    fonts = FontSet()
    assert fonts.families == ["bk_sans"]
    assert fonts.add(DEJAVU) == [1]
    assert fonts.add(open(PAIR, "rb").read(), family="Pair") == [2, 3]
    assert fonts.families == ["bk_sans", "DejaVu Sans", "Pair"]
    fonts.set_generic("serif", "pair")
    fonts.set_default_family("DejaVu Sans")
    fonts.push_fallback("Pair")
    c = fonts.copy()
    c.add(DEJAVU, family="Other")
    assert len(fonts.families) == 3 and len(c.families) == 4
    with pytest.raises(TextError, match="no family"):
        fonts.set_default_family("Nope")
    with pytest.raises(TextError, match="generic"):
        fonts.set_generic("fancy", "Pair")
    with pytest.raises(ValueError, match="font"):
        fonts.add(b"\0" * 64)
    with pytest.raises(ValueError, match="empty"):
        fonts.add(DEJAVU, family="")
    with pytest.raises(TypeError):
        fonts.add(12)
    assert len(fonts.families) == 3
    c.close()
    with pytest.raises(ValueError, match="closed"):
        c.families


def test_rich_text_edits_carry_spans():
    # The Rust replace_range example, in str indices.
    t = RichText("one two")
    t.push_span(0, 3, Style(font_weight="bold"))
    t.replace_range(3, 3, "ly")
    assert (t.text, [(s.start, s.end) for s in t.spans]) == ("onely two", [(0, 5)])
    t.replace_range(0, 5, "")
    assert t.spans == []
    # Non-ASCII text: indices are code points.
    r = RichText("añb 日本 x", Style(font_size=20))
    r.push_span(1, 2, "color: #c02020")
    r.push_span(4, 6, Style(font_weight="bold"))
    assert [(s.start, s.end, s.style.to_css()) for s in r.spans] == [(1, 2, "color: #c02020"), (4, 6, "font-weight: 700")]
    r.replace_range(0, 1, "ÄÄ")
    assert r.text == "ÄÄñb 日本 x" and [(s.start, s.end) for s in r.spans] == [(2, 3), (5, 7)]
    assert r.root == Style(font_size=20)
    r.set_root("font-size: 30px")
    assert r.root.size_px == 30
    with pytest.raises(TextError, match="nest"):
        r.push_span(4, 6, Style())  # crosses the 日本 span (5 to 7)
    with pytest.raises(ValueError, match="outside"):
        r.push_span(0, 99, Style())
    with pytest.raises(ValueError, match="surrogate"):
        RichText("a\ud800")
    with pytest.raises(TextError):
        r.push_span(0, 1, "font-size: big")
    c = copy.copy(r)
    c.replace_range(0, 2, "")
    assert r.text == "ÄÄñb 日本 x" and c.text == "ñb 日本 x"


def test_layouts_give_the_rust_numbers():
    fonts = FontSet()
    # The Layout doc example: bk_sans at 10 px, 'a' 5.75, 'b' 5.8, ' ' 2.6, 'c' 5.4, 'd' 5.75.
    l = fonts.layout(RichText("ab cd", Style(font_size=10)), width=14)
    lines = l.lines()
    assert len(lines) == 2 and (lines[0].start, lines[0].end, lines[0].ends) == (0, 3, "wrap")
    assert lines[0].width == pytest.approx(11.55, abs=1e-4) and lines[0].hanging == pytest.approx(2.6, abs=1e-4)
    assert (l.first_baseline, lines[1].top, lines[1].ends) == (9.0, 11.5, "end")
    assert l.offset_at(100, 5) == (3, Affinity.UPSTREAM)
    assert l.caret(3, Affinity.DOWNSTREAM).y == 11.5
    l.relayout(width=None)
    assert len(l.lines()) == 1
    l.set_width(14)
    assert len(l.lines()) == 2
    l.relayout(align="right")
    assert len(l.lines()) == 2 and l.lines()[1].x > 0, "the width is kept"
    assert l.text == "ab cd"


def test_str_indices_in_layouts():
    fonts = FontSet()
    s = "Ünïcödé 日本語 and 👍🏽 text that wraps"
    l = fonts.layout(s, width=80, style=Style(font_size=14))
    lines = l.lines()
    assert lines[0].start == 0 and lines[-1].end == len(s)
    assert all(a.end == b.start for a, b in zip(lines, lines[1:]))
    for g in l.glyphs():
        assert 0 <= g.cluster < len(s)
    for i in range(len(s) + 1):
        r = l.caret(i)
        at, aff = l.offset_at(r.x + 0.1, r.y + r.h / 2)
        assert 0 <= at <= len(s)
    rects = l.selection_rects(2, len(s) - 3)
    assert len(rects) == len(lines)
    with pytest.raises(ValueError):
        l.caret(len(s) + 1)


def test_glyph_bitmaps_draw_what_the_layout_draws():
    fonts = FontSet()
    fonts.add(DEJAVU, family="DejaVu")
    rich = RichText("Glyphs ΑΒΓ Жж", Style(font_family="DejaVu", font_size=17.3, color=(0.12, 0.3, 0.6)))
    rich.push_span(0, 6, Style(font_weight="bold", font_style="italic"))
    l = fonts.layout(rich, width=150)
    glyphs = l.glyphs()
    assert any(g.quarter for g in glyphs) and any(g.bold for g in glyphs)
    a, b = bk.Surface((160, 30)), bk.Surface((160, 30))
    a.fill((250, 240, 230))
    b.fill((250, 240, 230))
    l.draw(a, 0, 0)
    for g in glyphs:
        bm = l.glyph_bitmap(g)
        c = [round(min(max(v, 0.0), 1.0) * 255) for v in g.color]
        for row in range(bm.height):
            for col in range(bm.width):
                v = bm.coverage[row * bm.width + col]
                if v:
                    t = v * c[3] + 128
                    b.set_at((g.pen_x + bm.left + col, g.pen_y - bm.top + row), (c[0], c[1], c[2], (t + (t >> 8)) >> 8))
    assert a.to_bytes() == b.to_bytes()
    with pytest.raises(TextError, match="face"):
        l.glyph_bitmap(text.Glyph(99, 1, 0, 10, 0, False, 0, 0, 0, 0, 0, 0, 0, (0, 0, 0, 1)))


def test_decorations_and_alignment():
    fonts = FontSet()
    rich = RichText("Under and through", Style(font_size=16))
    rich.push_span(0, 5, Style(text_decoration="underline dotted"))
    rich.push_span(10, 17, Style(text_decoration_line="line-through"))
    l = fonts.layout(rich, width=300, align=Align.CENTER)
    d = l.decorations()
    assert [(x.kind, x.style) for x in d] == [("underline", "dotted"), ("line-through", "solid")]
    assert l.lines()[0].x > 0
    for a in (Align.START, Align.END, Align.JUSTIFY, "left", "right", "center"):
        fonts.layout(rich, width=60, align=a)
    with pytest.raises(ValueError, match="alignment"):
        fonts.layout(rich, align="middle")
    with pytest.raises(ValueError, match="width"):
        fonts.layout(rich, width=-1)
    with pytest.raises(ValueError, match="tab_size"):
        fonts.layout(rich, tab_size=2000)


def test_layouts_outlive_their_sources():
    fonts = FontSet()
    rich = RichText("kept", Style(font_size=12))
    l = fonts.layout(rich)
    fonts.close()
    rich.close()
    assert l.text == "kept" and l.size[0] > 0
    with pytest.raises(TypeError):
        l.draw("not a surface")


def test_layouts_draw_on_gpu_canvases():
    from brightkiln import gpu

    if not (gpu.HAS_GPU and gpu.is_available()):
        pytest.skip("no GPU is available here")
    layout = FontSet().layout("GPU", style=Style(font_size=20))
    canvas = gpu.Canvas((64, 32))
    canvas.clear((255, 255, 255))
    layout.draw(canvas, 2, 2)
    assert any(p < 100 for p in canvas.read().to_bytes()[0::4]), "the text shows"


def test_span_tags_and_hit_testing():
    # 0.36 2b1: a tag rides on a span; layout ignores it; span_at reports the innermost tagged span under a point.
    t = RichText("ñ ab ab\nab", Style.from_css("font-size: 10px"))
    t.push_span(2, 4, Style(), tag=1)
    t.push_span(5, 10, "", tag=2**64 - 1)
    t.push_span(5, 7, "")
    assert [s.tag for s in t.spans] == [1, 2**64 - 1, 0]
    with pytest.raises(ValueError):
        t.push_span(0, 1, "", tag=-1)
    with pytest.raises(TypeError):
        t.push_span(0, 1, "", tag="x")
    layout = FontSet().layout(t)
    c = layout.caret(3)
    hit = layout.span_at(c.x + 0.5, c.y + c.h / 2)
    assert hit == text.TaggedSpan(1, 2, 4)
    c = layout.caret(8)
    assert layout.span_at(c.x + 0.5, c.y + c.h / 2) == text.TaggedSpan(2**64 - 1, 5, 10), "str indices, next line"
    assert layout.span_at(0.5, c.y + c.h / 2 - 11.5) is None, "untagged"
    assert layout.span_at(500, 5) is None and layout.span_at(1, -3) is None
    with pytest.raises(TextError):
        layout.span_at(float("nan"), 1)
