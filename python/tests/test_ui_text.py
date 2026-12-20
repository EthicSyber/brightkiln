"""The UI's text from Python (0.35): labels that wrap, align, cut with an ellipsis or keep to a number of lines, rich
labels, placeholders, the window's focus, the UI's font set, and "layout" lines' glyphs drawn from their bitmaps
giving what `Ui.draw_layout_to` draws (as tests/ffi_ui_text.rs checks from Rust)."""
import os

import pytest

import brightkiln as bk
from brightkiln import text, ui
from brightkiln.text import RichText, Style

HERE = os.path.dirname(os.path.abspath(__file__))
DEJAVU = os.path.join(HERE, "..", "..", "tests", "assets", "DejaVuSans.ttf")
LONG = "A label long enough to wrap onto several lines\nand a hard break"
RICH = "Rich text: red, underlined and plain"


def rich():
    r = RichText(RICH)
    r.push_span(11, 14, Style(color=(0.9, 0.1, 0.1, 0.8)))
    r.push_span(16, 26, Style(text_decoration_line="underline"))
    return r


def build():
    u = ui.Ui(240, 200)
    col = u.add_column(u.root)
    a = u.add_label(col, LONG)
    u.set_wrap_width(a, 110)
    u.set_text_align(a, "center")
    b = u.add_rich_label(col, rich())
    u.set_wrap_width(b, 120)
    c = u.add_label(col, "A cut label that is far too long")
    u.set_wrap_width(c, 60)
    u.set_max_lines(c, 1)
    u.set_text_overflow(c, "ellipsis")
    return u, a, b, c


def test_label_settings():
    u, a, b, c = build()
    u.draw_list()
    assert u.is_truncated(c) and not u.is_truncated(a) and not u.is_truncated(999)
    assert (u.wrap_width(a), u.text_align(a), u.text_overflow(c), u.max_lines(c)) == (110, "center", "ellipsis", 1)
    assert (u.text_overflow(a), u.max_lines(a)) == ("clip", None)
    u.set_wrap_width(a, None)
    u.set_max_lines(c, None)
    assert (u.wrap_width(a), u.max_lines(c)) == (None, None)
    btn = u.add_button(u.root, "Go")
    for call in (lambda: u.set_wrap_width(btn, 50), lambda: u.text_overflow(btn), lambda: u.max_lines(btn),
                 lambda: u.set_text_align(a, "middle"), lambda: u.set_text_overflow(c, "fade"),
                 lambda: u.set_wrap_width(a, 0), lambda: u.set_max_lines(c, 0), lambda: u.set_wrap_width(a, 0.5)):
        with pytest.raises(ValueError):
            call()
    with pytest.raises(ui.NoSuchWidget):
        u.max_lines(999)
    with pytest.raises(TypeError):
        u.set_max_lines(c, 1.5)


def test_rich_labels():
    u, a, b, c = build()
    r = u.rich_text(b)
    assert r.text == RICH and [(s.start, s.end) for s in r.spans] == [(11, 14), (16, 26)]
    assert u.rich_text(a) is None
    u.set_rich_text(a, r)
    assert u.text(a) == RICH and u.rich_text(a).spans[1].style.to_css() == "text-decoration-line: underline"
    with pytest.raises(TypeError):
        u.add_rich_label(u.root, RICH)
    with pytest.raises(ValueError):
        u.set_rich_text(u.add_button(u.root, "Go"), r)


def mul255(a, b):
    t = a * b + 128
    return (t + (t >> 8)) >> 8


def test_layout_lines_drawn_from_glyph_bitmaps():
    u, a, b, c = build()
    cmds = u.draw_list()
    lines = [i for i, cmd in enumerate(cmds) if cmd.kind == "layout"]
    assert len(lines) >= 5
    underlined = 0
    for i in lines:
        glyphs = u.draw_layout_glyphs(i)
        decorations = u.draw_layout_decorations(i)
        underlined += len(decorations)
        s1, s2 = bk.Surface((240, 200)), bk.Surface((240, 200))
        s1.fill((30, 30, 40))
        s2.fill((30, 30, 40))
        u.draw_layout_to(i, s1)
        for g in glyphs:
            bm = u.glyph_bitmap(g)
            col = [round(v * 255) for v in g.color]
            for row in range(bm.height):
                for x in range(bm.width):
                    v = bm.coverage[row * bm.width + x]
                    if v:
                        s2.set_at((g.pen_x + bm.left + x, g.pen_y - bm.top + row),
                                  (col[0], col[1], col[2], mul255(v, col[3])))
        if not decorations:
            assert s1.to_bytes() == s2.to_bytes(), i
    assert underlined
    red = [g for i in lines for g in u.draw_layout_glyphs(i) if g.color[0] > 0.85 and g.color[1] < 0.15]
    assert red, "the red span keeps its colour"
    other = next(i for i, cmd in enumerate(cmds) if cmd.kind != "layout")
    with pytest.raises(ValueError, match="not a BK_UI_DRAW_LAYOUT"):
        u.draw_layout_glyphs(other)
    with pytest.raises(TypeError):
        u.glyph_bitmap("g")


def test_placeholders_focus_and_font_sets():
    u = ui.Ui(200, 80)
    f = u.add_text_input(u.root, "")
    u.set_placeholder(f, "Type here")
    assert u.placeholder(f) == "Type here"
    lab = u.add_label(u.root, "")
    with pytest.raises(ValueError):
        u.set_placeholder(lab, "x")
    u.focus(f)
    n = len(u.draw_list())
    u.set_window_focus(False)
    assert len(u.draw_list()) == n - 1, "the caret goes"
    u.set_window_focus(True)
    assert len(u.draw_list()) == n
    u.register_font(bk.Font(DEJAVU))
    fonts = u.font_set()
    assert isinstance(fonts, text.FontSet) and len(fonts.families) == 2


def test_find_and_replace():
    u = ui.Ui(300, 200)
    area = u.add_text_area(u.root, "\U0001f600 Stra\u00dfe, STRASSE\ncaf\u00e9 cafe\u0301 cafes")
    assert u.find_query(area) is None and u.find_status(area) == (0, 0) and u.find_next(area) is False
    u.set_find(area, "strasse")
    assert u.find_query(area) == ("strasse", False, False)
    u.set_text_selection(area, 0, 0)
    assert u.find_next(area) is True and u.selected_text(area) == "Stra\u00dfe"
    assert u.text_selection(area) == (2, 8) and u.find_status(area) == (1, 2)
    assert u.find_next(area, forward=False) and u.selected_text(area) == "STRASSE"
    u.set_find(area, "STRASSE", match_case=True, whole_word=True)
    assert u.find_query(area) == ("STRASSE", True, True) and u.find_status(area) == (1, 1)
    u.set_find(area, "CAF\u00c9")
    assert u.find_status(area) == (0, 2)
    assert u.replace_match(area, "tea") is False  # only goes to the first
    assert u.replace_match(area, "tea") is True and u.selected_text(area) == "cafe\u0301"
    assert u.replace_all(area, "\u00e9") == 1
    assert u.text(area) == "\U0001f600 Stra\u00dfe, STRASSE\ntea \u00e9 cafes"
    assert u.undo(area) and u.find_status(area)[1] == 1
    u.set_find(area, "a")
    u.set_text_selection(area, 0, 8)
    assert u.replace_all(area, "o", in_selection=True) == 1 and u.selected_text(area) == "\U0001f600 Stro\u00dfe"
    u.set_find(area, "")
    assert u.find_query(area) is None
    th = u.theme
    assert th.find_match == (255, 196, 64, 72) and th.find_current == (255, 140, 0, 168)
    th.find_match = (1, 2, 3, 4)
    assert ui.Theme.from_text(th.to_text()).find_match == (1, 2, 3, 4)
    label = u.add_label(u.root, "x")
    for call in (lambda: u.set_find(label, "x"), lambda: u.find_next(label), lambda: u.find_status(label),
                 lambda: u.replace_match(label, "x"), lambda: u.replace_all(label, "x")):
        with pytest.raises(ValueError):
            call()
    with pytest.raises(TypeError):
        u.set_find(area, "x", match_case="yes")
    with pytest.raises(ValueError):
        u.find_query(label)


def test_find_bar():
    u = ui.Ui(400, 300)
    area = u.add_text_area(u.root, "\u00e9t\u00e9 one \u00e9t\u00e9")
    bar = u.add_find_bar(u.root, area)
    assert u.kind(bar) == "find_bar" and not u.is_find_bar_open(bar)
    u.set_text_selection(area, 0, 3)
    u.focus(area)
    u.key(bk.K_f, True, bk.KMOD_CTRL)
    assert u.is_find_bar_open(bar)
    parts = {p: u.find_bar_part(bar, p) for p in ui.FIND_BAR_PARTS}
    assert len(set(parts.values())) == 11
    u.draw(bk.Surface((400, 300)))
    assert u.text(parts["query"]) == "\u00e9t\u00e9" and u.text(parts["count"]) == "1 / 2"
    u.key(bk.K_RETURN, True)
    assert u.text_selection(area) == (8, 11)
    u.set_text(parts["match_case"], "Groß/klein")
    u.open_find_bar(bar, replace=True)
    u.set_text(parts["replacement"], "summer")
    u.focus(parts["replacement"])
    u.key(bk.K_RETURN, True)
    assert u.text(area) == "\u00e9t\u00e9 one summer"
    e = u.poll()
    assert (e.widget, e.kind) == (area, "changed") and u.poll() is None
    u.close_find_bar(bar)
    assert not u.is_find_bar_open(bar) and u.focused == area
    with pytest.raises(ValueError):
        u.add_find_bar(u.root, area)
    with pytest.raises(ValueError):
        u.find_bar_part(bar, "nothing")
    with pytest.raises(ValueError):
        u.open_find_bar(area)
