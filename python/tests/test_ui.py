"""brightkiln.ui: the widget tree, layout, looks, controls, focus, input and drawing through Python, plus Hypothesis
properties (random trees lay out inside their parents and the same way twice, Tab cycles, slider values, text input
edits) and the golden scene drawn from Python matching the Rust golden image."""
import os

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

import brightkiln as bk
from brightkiln import actions, gpu, ui

ROOT_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
GOLDEN = os.path.join(ROOT_DIR, "tests", "golden", "ui.png")
W, H = 560, 520


def max_diff(a, b):
    """The largest difference in any channel of two same-size surfaces."""
    assert a.get_size() == b.get_size()
    return max(abs(x - y) for x, y in zip(a.to_bytes(), b.to_bytes()))


# ---------------------------------------------------------------- the golden scene, as tests/support/ui_scene.rs


def scene():
    u = ui.Ui(W, H)
    u.scale = 1.5
    u.set_padding(u.root, 4)
    score = u.add_label(u.root, "Score 1200")
    u.set_anchor(score, "top_right")
    version = u.add_label(u.root, "v0.28 {ok}")
    u.set_anchor(version, "bottom_left", (0, 0))
    panel = u.add_column(u.root)
    u.set_anchor(panel, "center")
    u.set_padding(panel, ui.Edges.all(6))
    u.set_gap(panel, 4)
    style = u.style(panel)
    style.normal.background = (24, 28, 44, 230)
    style.normal.border = (120, 130, 180, 255)
    style.border_width = 1.0
    u.set_style(panel, style)
    title = u.add_label(panel, "brightkiln UI")
    big = u.style(title)
    big.text_px = 20
    u.set_style(title, big)
    buttons = u.add_row(panel)
    u.set_gap(buttons, 4)
    u.add_button(buttons, "Play")
    options = u.add_button(buttons, "Options")
    quit_ = u.add_button(buttons, "Quit")
    u.set_enabled(quit_, False)
    form = u.add_grid(panel, [ui.FIT, ui.Size.fill(1)])
    u.set_gap(form, 4)
    u.set_align(form, "center")
    u.add_label(form, "Volume")
    checker = bk.Surface((8, 4))
    for y in range(4):
        for x in range(8):
            checker.set_at((x, y), (240, 180, 60) if (x + y) % 2 == 0 else (60, 140, 220))
    img = u.register_image(checker)
    bar = u.add_image(form, img)
    u.set_size(bar, 48, 12)
    u.add_label(form, "Cut")
    cut = u.add_button(form, "Overflowing text")
    u.set_size(cut, ui.Size.fixed(60), ui.FIT)
    u.add_label(form, "Music")
    music = u.add_slider(form, 0, 10, 6)
    u.set_slider_step(music, 1)
    u.add_label(form, "Speed")
    speed = u.add_slider(form, 0, 1, 0.25)
    u.set_enabled(speed, False)
    u.add_label(form, "Sound")
    checks = u.add_row(form)
    u.set_gap(checks, 8)
    u.add_checkbox(checks, "On", True)
    u.add_checkbox(checks, "Mono", False)
    locked = u.add_checkbox(checks, "Lock", True)
    u.set_enabled(locked, False)
    u.add_label(form, "Name")
    name = u.add_text_input(form, "Ada Lovelace, Countess")
    u.add_label(form, "Seed")
    seed = u.add_text_input(form, "1234")
    u.set_enabled(seed, False)
    target = bk.Surface((16, 12))
    for y in range(12):
        for x in range(16):
            target.set_at((x, y), (20 + x * 14, 40 + y * 16, 120))
    target_id = u.register_image(target)
    view = u.add_viewport(u.root, target_id)
    u.set_size(view, 64, 48)
    u.set_anchor(view, "bottom_right")
    u.layout()
    x, y, _, _ = u.rect(options)
    assert u.pointer_button(1, True, (x + 3, y + 3))
    u.focus(name)
    return u


def test_the_golden_scene_from_python_matches_the_rust_golden_image():
    u = scene()
    screen = bk.Surface((W, H))
    screen.fill((40, 70, 60))
    u.draw(screen)
    assert max_diff(screen, bk.image.load(GOLDEN)) <= 4


@pytest.mark.skipif(not (gpu.HAS_GPU and gpu.is_available()), reason="no GPU")
def test_the_gpu_draws_the_scene_like_the_software_renderer():
    u = scene()
    soft = bk.Surface((W, H))
    soft.fill((40, 70, 60))
    u.draw(soft)
    canvas = gpu.Canvas((W, H))
    canvas.clear((40, 70, 60))
    u.draw_canvas(canvas)
    assert max_diff(canvas.read(), soft) <= 2
    # A pinned GPU image replaces the viewport's pixels on the GPU.
    red = bk.Surface((16, 12))
    red.fill((255, 0, 0))
    u.set_gpu_image(2, gpu.Image(red))
    canvas.clear((0, 0, 0))
    u.draw_canvas(canvas)
    assert canvas.read().get_at((W - 6 - 48, H - 6 - 36))[:3] == (255, 0, 0)
    with pytest.raises(ValueError):
        u.set_gpu_image(2, gpu.Image(bk.Surface((3, 3))))
    with pytest.raises(TypeError):
        u.draw_canvas(soft)


# ---------------------------------------------------------------- the tree


def test_widgets_tree_and_text():
    before = ui.live_handles()
    u = ui.Ui(320, 240)
    assert ui.live_handles() == before + 1
    assert u.root == ui.ROOT == 1 and u.viewport == (320, 240)
    col = u.add_column(u.root)
    label = u.add_label(col, "Hi")
    row = u.add_row(col)
    grid = u.add_grid(col, [40, "fit", ui.Size.fill(2)])
    box = u.add_anchor_box(col)
    b = u.add_button(row, "OK")
    assert u.children(col) == [label, row, grid, box]
    assert u.children(label) == []
    assert u.parent(b) == row and u.parent(u.root) is None
    assert [u.kind(w) for w in (u.root, col, row, grid, box, label, b)] == [
        "anchor_box", "column", "row", "grid", "anchor_box", "label", "button"]
    assert u.text(label) == "Hi"
    u.set_text(label, "héllo")
    assert u.text(label) == "héllo"
    with pytest.raises(ValueError):
        u.text(col)  # a column has no text
    with pytest.raises(ValueError):
        u.add_row(label)  # not a container
    with pytest.raises(ValueError):
        u.add_grid(col, [])
    with pytest.raises(TypeError):
        u.add_label(col, 5)
    with pytest.raises(TypeError):
        u.add_row("root")
    with pytest.raises(TypeError):
        u.add_row(True)
    u.remove(row)
    assert not u.contains(row) and not u.contains(b)
    with pytest.raises(ui.NoSuchWidget):
        u.text(b)
    with pytest.raises(ui.NoSuchWidget):
        u.remove(row)
    with pytest.raises(ui.NoSuchWidget):
        u.add_row(2**40)
    assert isinstance(ui.NoSuchWidget("x"), ValueError)
    with pytest.raises(ValueError):
        u.remove(u.root)
    assert not u.contains(0) and not u.contains(-1)
    assert u.add_row(u.root) > b  # ids are never reused
    u.close()
    assert ui.live_handles() == before
    with pytest.raises(bk.BrightkilnError):
        u.layout()


def test_layout_settings_and_rects():
    u = ui.Ui(200, 100)
    row = u.add_row(u.root)
    a = u.add_button(row, "A")
    u.set_size(a, ui.Size.fixed(50), ui.Size.fill(2))
    assert u.size(a) == (ui.Size.fixed(50), ui.Size.fill(2))
    assert u.size(row) == (ui.FIT, ui.FIT)
    u.set_size(a, "fit", 20)
    assert u.size(a) == (ui.FIT, ui.Size.fixed(20))
    for bad in (-1, float("nan"), ui.Size.fill(0)):
        with pytest.raises(ValueError):
            u.set_size(a, bad, 1)
    with pytest.raises(TypeError):
        u.set_size(a, None, 1)
    with pytest.raises(ValueError):
        ui.Size("huge", 1)
    with pytest.raises(ValueError):
        u.set_size(u.root, 1, 1)
    u.set_min_max(a, (10, 10), (float("inf"), 40))
    with pytest.raises(ValueError):
        u.set_min_max(a, (-1, 0))
    u.set_padding(a, 2)
    u.set_padding(a, (1, 2))
    u.set_padding(a, ui.Edges(1, 2, 3, 4))
    u.set_padding(a, None)
    with pytest.raises(ValueError):
        u.set_padding(a, (1, 2, 3))
    u.set_margin(a, ui.Edges.xy(1, 0))
    with pytest.raises(ValueError):
        u.set_margin(a, -1)
    u.set_gap(row, 3)
    with pytest.raises(ValueError):
        u.set_gap(a, 3)
    for al in ui.ALIGNS:
        u.set_align(row, al)
    with pytest.raises(ValueError):
        u.set_align(row, "middle")
    for an in ui.ANCHORS:
        u.set_anchor(row, an, (-5, 5))
    with pytest.raises(ValueError):
        u.set_anchor(row, "north")
    u.set_anchor(row, "bottom_right")
    assert u.rect(a) is None or isinstance(u.rect(a), tuple)
    u.layout()
    x, y, w, h = u.rect(row)
    assert (x + w, y + h) == (200, 100)
    u.set_visible(a, False)
    assert not u.is_visible(a)
    u.layout()
    assert u.rect(a) is None
    u.set_visible(a, True)
    u.set_enabled(a, False)
    assert not u.is_enabled(a)
    u.set_enabled(a, True)
    grid = u.add_grid(u.root, [ui.FIT])
    u.set_columns(grid, [10, ui.FIT])
    with pytest.raises(ValueError):
        u.set_columns(row, [10])
    u.scale = 2
    assert u.scale == 2.0
    with pytest.raises(ValueError):
        u.scale = 0.1
    u.viewport = (300, 120)
    assert u.viewport == (300, 120)
    with pytest.raises(TypeError):
        u.viewport = 5


def test_styles_themes_fonts_and_images():
    u = ui.Ui(200, 100)
    t = u.theme
    assert t == ui.Theme()
    assert isinstance(t.button, ui.WidgetStyle) and len(t.focus) == 4
    t.button.normal.background = (200, 10, 10, 255)
    t.focus = (1, 2, 3)
    t.text_input_length = 99
    u.theme = t
    assert u.theme == t and u.theme.focus == (1, 2, 3, 255)
    bad = u.theme
    bad.slider_length = -1
    with pytest.raises(ValueError):
        u.theme = bad
    bad = u.theme
    bad.label.text_px = 0
    with pytest.raises(ValueError):
        u.theme = bad
    with pytest.raises(TypeError):
        u.theme = "dark"
    assert u.theme == t
    b = u.add_button(u.root, "Go")
    s = u.style(b)
    assert s == t.button
    s.hovered.text = (9, 9, 9)
    s.text_px = 30
    u.set_style(b, s)
    assert u.style(b) == s
    s.border_width = 65
    with pytest.raises(ValueError):
        u.set_style(b, s)
    u.set_style(b, None)
    assert u.style(b) == t.button
    with pytest.raises(TypeError):
        u.set_style(b, t)
    f = u.register_font(bk.Font.builtin())
    assert f == 2
    u.set_font(b, f)
    assert any(c.kind == "text" and c.font == 2 and c.text == "Go" for c in u.draw_list())
    u.set_font(b, ui.BUILTIN_FONT)
    with pytest.raises(ValueError):
        u.set_font(b, 3)
    with pytest.raises(TypeError):
        u.register_font("font.ttf")
    img = u.register_image(bk.Surface((4, 2)))
    iw = u.add_image(u.root, img)
    u.set_tint(iw, (255, 0, 0, 128))
    with pytest.raises(ValueError):
        u.set_tint(b, (0, 0, 0))
    u.update_image(img, bk.Surface((10, 6)))
    with pytest.raises(ValueError):
        u.set_image(iw, 9)
    with pytest.raises(TypeError):
        u.register_image(None)
    cmds = u.draw_list()
    assert any(c.kind == "image" and c.tint == (255, 0, 0, 128) and c.src == (0, 0, 10, 6) for c in cmds)
    assert repr(ui.FIT) == "ui.FIT" and "Edges" in repr(ui.Edges.all(1))


def test_controls():
    u = ui.Ui(300, 200)
    col = u.add_column(u.root)
    cb = u.add_checkbox(col, "Sound", True)
    assert u.checked(cb)
    u.set_checked(cb, False)
    assert not u.checked(cb)
    with pytest.raises(ValueError):
        u.checked(col)
    sl = u.add_slider(col, 0, 10, 4.4)
    assert abs(u.value(sl) - 4.4) < 1e-6 and u.slider_range(sl) == (0, 10)
    assert u.slider_step(sl) is None
    u.set_slider_step(sl, 2)
    assert u.slider_step(sl) == 2 and u.value(sl) == 4
    u.set_value(sl, 99)
    assert u.value(sl) == 10
    for bad in (0, -1, float("nan")):
        with pytest.raises(ValueError):
            u.set_slider_step(sl, bad)
    u.set_slider_step(sl, None)
    with pytest.raises(ValueError):
        u.add_slider(col, 1, 0, 0)
    with pytest.raises(ValueError):
        u.set_value(cb, 1)
    ti = u.add_text_input(col, "héllo\n")
    assert u.text(ti) == "héllo" and u.caret(ti) == 5
    assert u.max_chars(ti) is None
    u.set_max_chars(ti, 3)
    assert u.max_chars(ti) == 3 and u.text(ti) == "hél"
    u.set_max_chars(ti, None)
    with pytest.raises(ValueError):
        u.set_max_chars(ti, -1)
    with pytest.raises(ValueError):
        u.caret(sl)
    assert not u.type_text("xy")
    u.focus(ti)
    assert u.type_text("xy") and u.text(ti) == "hélxy"
    assert u.poll() == ui.UiEvent(ti, "changed")
    assert u.key(bk.K_RETURN, True)
    assert u.poll() == ui.UiEvent(ti, "submitted") and u.poll() is None
    target = u.register_image(bk.Surface((16, 8)))
    vp = u.add_viewport(u.root, target)
    u.set_size(vp, 32, 16)
    u.set_padding(vp, 0)
    u.set_anchor(vp, "bottom_right")
    u.layout()
    x, y, w, h = u.rect(vp)
    assert u.viewport_point(vp, (x + 2, y + 4)) == (1, 2)
    assert u.viewport_point(vp, (0, 0)) is None
    with pytest.raises(ValueError):
        u.viewport_point(ti, (0, 0))
    assert not u.pointer_button(1, True, (x + 2, y + 2))  # passes through, but focuses
    assert u.focused == vp


def test_an_events_mods_go_straight_into_key():
    """For every combination of modifiers, `key` does what `handle_event` does with the event."""
    seen = set()
    for mods in range(16):
        for code in (bk.K_LEFT, bk.K_a, bk.K_BACKSPACE):
            event = bk.Event(bk.KEYDOWN, key=code, mods=mods)
            got = []
            for press in (lambda u: u.handle_event(event), lambda u: u.key(event.key, True, event.mods)):
                u = ui.Ui(300, 200)
                u.platform = "other"
                field = u.add_text_input(u.root, "one two")
                u.focus(field)
                took = press(u)
                u.type_text("X")
                got.append((took, u.text(field)))
            assert got[0] == got[1], (mods, code)
            seen.add((code, got[0]))
    assert len(seen) > 5, "the modifiers must make a difference"


def test_focus_keys_pointer_and_events():
    u = ui.Ui(300, 200)
    col = u.add_column(u.root)
    a, b = u.add_button(col, "A"), u.add_button(col, "B")
    label = u.add_label(col, "L")
    assert u.focused is None
    with pytest.raises(ValueError):
        u.focus(label)
    assert u.key(bk.K_TAB, True) and u.key(bk.K_TAB, False)
    assert u.focused == a
    assert u.key(bk.K_TAB, True, bk.KMOD_SHIFT)
    assert u.focused == b
    with pytest.raises(ValueError):
        u.key(bk.K_TAB, True, 16)
    assert u.key(bk.K_SPACE, True, bk.KMOD_CTRL | bk.KMOD_ALT)
    assert u.clicked(b) and not u.clicked(a)
    assert u.key(bk.K_ESCAPE, True)
    assert [u.poll(), u.poll(), u.poll()] == [ui.UiEvent(b, "clicked"), ui.UiEvent(b, "back"), None]
    u.clear_focus()
    assert u.focused is None and u.key_nav
    u.key_nav = False
    assert not u.key(bk.K_TAB, True)
    u.key_nav = True
    u.layout()
    x, y, w, h = u.rect(a)
    assert u.pointer_moved((x + 2, y + 2)) and u.is_hovered(a)
    assert u.pointer_button(1, True, (x + 2, y + 2)) and u.is_pressed(a)
    assert u.pointer_button(1, False, (x + 2, y + 2)) and u.clicked(a)
    u.draw(bk.Surface((300, 200)))
    assert not u.clicked(a)
    u.pointer_left()
    assert not u.is_hovered(a)
    with pytest.raises(TypeError):
        u.pointer_moved((1.5, 2))
    with pytest.raises(TypeError):
        u.draw(None)


def test_window_events():
    u = ui.Ui(300, 200)
    ti = u.add_text_input(u.root, "")
    u.focus(ti)
    assert u.handle_event(bk.Event(bk.TEXTINPUT, text="hi"))
    assert u.handle_event(bk.Event(bk.KEYDOWN, key=bk.K_BACKSPACE, mods=0))
    assert u.text(ti) == "h"
    u.layout()
    x, y, w, h = u.rect(ti)
    assert u.handle_event(bk.Event(bk.MOUSEBUTTONDOWN, button=1, pos=(x + 1, y + 1)))
    assert u.handle_event(bk.Event(bk.MOUSEMOTION, pos=(x + 1, y + 1), rel=(0, 0)))
    assert not u.handle_event(bk.Event(bk.MOUSEBUTTONDOWN, button=1, pos=(299, 199)))
    assert not u.handle_event(bk.Event(bk.MOUSELEAVE, pos=(0, 0)))
    assert u.handle_event(bk.Event(bk.MOUSEWHEEL, pos=(x + 1, y + 1), wheel=(0.0, 1.0)))
    assert not u.handle_event(bk.Event(bk.QUIT))
    with pytest.raises(TypeError):
        u.handle_event("keydown")


def test_actions_navigate():
    u = ui.Ui(300, 200)
    col = u.add_column(u.root)
    a = u.add_button(col, "A")
    u.add_button(col, "B")
    acts = actions.Actions()
    for name, key in (("up", "key up"), ("down", "key down"), ("left", "key left"), ("right", "key right"),
                      ("ok", "key return"), ("back", "key escape")):
        acts.add_button(name)
        acts.bind(name, key)
    nav = ui.UiNav("up", "down", "left", "right", "ok", "back")
    acts.update()
    assert not u.handle_actions(acts, nav)
    acts.handle(bk.Event(bk.KEYDOWN, key=bk.K_DOWN))
    acts.update()
    assert u.handle_actions(acts, nav) and u.focused == a
    acts.handle(bk.Event(bk.KEYUP, key=bk.K_DOWN))
    acts.handle(bk.Event(bk.KEYDOWN, key=bk.K_RETURN))
    acts.update()
    assert u.handle_actions(acts, ui.UiNav(0, 1, 2, 3, 4, 5)) and u.clicked(a)
    with pytest.raises(KeyError):
        u.handle_actions(acts, ui.UiNav("up", "down", "left", "right", "ok", "nope"))
    with pytest.raises(TypeError):
        u.handle_actions(acts, ("up",))
    with pytest.raises(TypeError):
        u.handle_actions(nav, nav)


def test_draw_list():
    u = ui.Ui(100, 40)
    b = u.add_button(u.root, "OK")
    cmds = u.draw_list()
    assert [c.kind for c in cmds if c.kind == "text"] == ["text"]
    text = next(c for c in cmds if c.kind == "text")
    assert text.text == "OK" and text.font == ui.BUILTIN_FONT and text.px > 0
    rect = next(c for c in cmds if c.kind == "rect")
    assert rect.rect == u.rect(b) and rect.color == u.style(b).normal.background
    assert set(ui.DRAW_KINDS) >= {c.kind for c in cmds}
    assert cmds == u.draw_list()


def test_wrapping_label_lines():
    # A label that wraps (0.35) comes as one "layout" command per line.
    u = ui.Ui(300, 200)
    col = u.add_column(u.root)
    u.set_size(col, ui.Size.fixed(90), ui.FIT)
    label = u.add_label(col, "A label long enough to wrap onto lines")
    u.set_wrap(label, True)
    assert u.wrap(label)
    lines = [c for c in u.draw_list() if c.kind == "layout"]
    assert len(lines) >= 3
    assert "".join(c.text for c in lines) == "A label long enough to wrap onto lines"
    assert all(b.pos[1] > a.pos[1] for a, b in zip(lines, lines[1:]))
    assert all(c.font == ui.BUILTIN_FONT and c.px > 0 for c in lines)
    assert u.rect(label)[3] >= len(lines) * 10


# ---------------------------------------------------------------- random trees


def leaf_size():
    return st.one_of(st.floats(0, 30, width=32).map(ui.Size.fixed), st.just(ui.FIT),
                     st.floats(0.5, 3, width=32).map(ui.Size.fill))


box_size = st.one_of(st.just(ui.FIT), st.floats(0.5, 3, width=32).map(ui.Size.fill))
leaf = st.tuples(st.integers(0, 4), st.booleans(), st.text(alphabet="abc XY", max_size=5), leaf_size(),
                 leaf_size(), st.floats(0, 4, width=32), st.booleans())
tree = st.recursive(
    leaf,
    lambda kids: st.tuples(st.integers(0, 3), st.lists(box_size, min_size=1, max_size=3), box_size, box_size,
                           st.floats(0, 8, width=32), st.sampled_from(ui.ALIGNS), st.sampled_from(ui.ANCHORS),
                           st.lists(kids, max_size=4)),
    max_leaves=20,
)


def build(u, parent, spec):
    if len(spec) == 7:
        kind, enabled, text, w, h, margin, visible = spec
        add = [u.add_label, u.add_button, lambda p, t: u.add_checkbox(p, t, len(t) % 2 == 0),
               lambda p, t: u.add_slider(p, 0, 1, 0.5), u.add_text_input][kind]
        w_id = add(parent, text)
        u.set_enabled(w_id, enabled)
        u.set_size(w_id, w, h)
        u.set_margin(w_id, margin)
        u.set_visible(w_id, visible or kind == 1)
        return
    kind, cols, w, h, gap, align, anchor, kids = spec
    w_id = [u.add_row, u.add_column, lambda p: u.add_grid(p, cols), u.add_anchor_box][kind](parent)
    u.set_size(w_id, w, h)
    u.set_gap(w_id, gap)
    u.set_padding(w_id, gap / 2)
    u.set_align(w_id, align)
    for k in kids:
        build(u, w_id, k)
    for k in u.children(w_id):
        u.set_anchor(k, anchor)


def all_ids(u):
    out, stack = [], [u.root]
    while stack:
        w = stack.pop()
        out.append(w)
        stack.extend(reversed(u.children(w)))
    return out


def inside(c, p):
    return c[0] >= p[0] and c[1] >= p[1] and c[0] + c[2] <= p[0] + p[2] and c[1] + c[3] <= p[1] + p[3]


@settings(max_examples=60, deadline=None)
@given(tree, st.floats(0.5, 3, width=32))
def test_random_trees_lay_out_inside_their_parents_and_the_same_way_twice(spec, scale):
    uis = []
    for _ in range(2):
        u = ui.Ui(12000, 12000)
        u.scale = scale
        build(u, u.root, spec)
        u.layout()
        uis.append(u)
    a, b = uis
    for w in all_ids(a):
        r = a.rect(w)
        assert r == b.rect(w)
        p = a.parent(w)
        if r is not None and p is not None:
            assert inside(r, a.rect(p)), (w, r, a.rect(p))
        if r is not None and a.kind(w) in ("row", "column"):
            axis = 0 if a.kind(w) == "row" else 1
            shown = [a.rect(k) for k in a.children(w) if a.rect(k) is not None]
            for c, d in zip(shown, shown[1:]):
                assert c[axis] + c[axis + 2] <= d[axis]
    assert a.draw_list() == b.draw_list()


def focusable(u):
    return [w for w in all_ids(u) if u.kind(w) in ("button", "checkbox", "slider", "text_input")
            and u.rect(w) is not None and all(u.is_enabled(x) for x in chain(u, w))]


def chain(u, w):
    while w is not None:
        yield w
        w = u.parent(w)


@settings(max_examples=60, deadline=None)
@given(tree, st.booleans())
def test_tab_visits_every_focusable_widget_once_per_cycle(spec, back):
    u = ui.Ui(12000, 12000)
    build(u, u.root, spec)
    u.layout()
    order = focusable(u)
    seen = []
    for _ in range(2 * len(order)):
        u.key(bk.K_TAB, True, bk.KMOD_SHIFT if back else 0)
        u.key(bk.K_TAB, False)
        seen.append(u.focused)
    want = list(reversed(order)) if back else order
    assert seen == want * 2


@settings(max_examples=100, deadline=None)
@given(st.floats(-100, 100, width=32), st.floats(0, 100, width=32), st.one_of(st.none(), st.floats(2.0 ** -7, 50, width=32)),
       st.lists(st.one_of(st.floats(-1000, 1000, width=32), st.sampled_from(["left", "right"])), max_size=20))
def test_slider_values_stay_in_range_and_on_step(lo, span, step, moves):
    u = ui.Ui(400, 100)
    hi = lo + span
    s = u.add_slider(u.root, lo, hi, lo)
    lo, hi = u.slider_range(s)  # as f32
    u.set_slider_step(s, step)
    u.focus(s)
    for m in moves:
        if isinstance(m, str):
            u.key(bk.K_LEFT if m == "left" else bk.K_RIGHT, True)
        else:
            u.set_value(s, m)
        v = u.value(s)
        assert lo <= v <= hi
        if step is not None:
            k = (v - lo) / step
            assert abs(k - round(k)) < 1e-3 or v == hi


@settings(max_examples=100, deadline=None)
@given(st.lists(st.one_of(st.text(alphabet="aé漢\n\t ", max_size=4),
                          st.sampled_from([bk.K_BACKSPACE, bk.K_DELETE, bk.K_LEFT, bk.K_RIGHT, bk.K_HOME, bk.K_END])),
                max_size=30), st.one_of(st.none(), st.integers(0, 6)))
def test_text_input_edits(edits, limit):
    u = ui.Ui(400, 100)
    t = u.add_text_input(u.root, "")
    u.set_max_chars(t, limit)
    u.focus(t)
    model, caret = "", 0  # in characters
    for e in edits:
        if isinstance(e, str):
            assert u.type_text(e)
            add = "".join(c for c in e if c.isprintable())
            if limit is not None:
                add = add[: max(0, limit - len(model))]
            model = model[:caret] + add + model[caret:]
            caret += len(add)
        else:
            assert u.key(e, True)
            u.key(e, False)
            if e == bk.K_BACKSPACE and caret > 0:
                model, caret = model[: caret - 1] + model[caret:], caret - 1
            elif e == bk.K_DELETE:
                model = model[:caret] + model[caret + 1:]
            elif e == bk.K_LEFT:
                caret = max(0, caret - 1)
            elif e == bk.K_RIGHT:
                caret = min(len(model), caret + 1)
            elif e == bk.K_HOME:
                caret = 0
            elif e == bk.K_END:
                caret = len(model)
        assert u.text(t) == model
        assert u.caret(t) == caret


def test_theme_text_round_trip_and_files(tmp_path):
    t = ui.Theme()
    text = t.to_text()
    assert text.startswith("brightkiln theme 1\n") and "\nbutton.padding = 12 6\n" in text
    assert ui.Theme.from_text(text) == t
    t.button.text_px = 18.5
    t.focus = (1, 2, 3, 4)
    t.label.padding = ui.Edges(1, 2, 3, 4)
    back = ui.Theme.from_text(t.to_text())
    assert back == t and back.to_text() == t.to_text()
    assert "\nfocus = 1 2 3 4\n" in t.to_text() and "\nlabel.padding = 1 2 3 4\n" in t.to_text()
    p = tmp_path / "t.txt"
    t.save(p)
    assert ui.Theme.load(p) == t and ui.Theme.load(str(p)) == t
    assert p.read_text() == t.to_text()
    u = ui.Ui(100, 100)
    u.theme = ui.Theme.load(p)
    assert u.theme == t
    with pytest.raises(OSError):
        ui.Theme.load(tmp_path / "missing.txt")
    with pytest.raises(OSError):
        t.save(tmp_path / "no" / "dir.txt")


def test_theme_text_errors():
    with pytest.raises(ui.ThemeParseError) as e:
        ui.Theme.from_text("brightkiln theme 1\n# c\nbutton.text_px = 900\n")
    assert e.value.line == 3 and "text_px" in str(e.value) and isinstance(e.value, ValueError)
    with pytest.raises(ui.ThemeParseError) as e:
        ui.Theme.from_text("")
    assert e.value.line == 1
    with pytest.raises(ui.ThemeParseError) as e:
        ui.Theme.from_text("brightkiln theme 1\nfocus = 1 2 3\nfocus = 1 2 3\n")
    assert e.value.line == 3 and "twice" in str(e.value)
    bad = ui.Theme()
    bad.slider_length = -1
    with pytest.raises(ValueError):
        bad.to_text()
    with pytest.raises(ValueError):
        bad.save("never_written.txt")
    with pytest.raises(TypeError):
        ui.Theme.from_text(b"brightkiln theme 1\n")
    with pytest.raises(TypeError):
        ui.Theme.load(3)


_TOKENS = ("brightkiln theme 1\n", "\n", "#", " = ", "=", " ", "button", ".", "normal", "hovered", "background",
           "text_px", "padding", "focus", "slider_length", "1", "255", "300", "-1", "0.5", "nan", "\t")


@settings(max_examples=150, deadline=None)
@given(st.lists(st.sampled_from(_TOKENS), max_size=60), st.text(max_size=100))
def test_theme_text_random_never_crashes(tokens, junk):
    for text in ("".join(tokens), junk):
        try:
            t = ui.Theme.from_text(text)
        except ui.ThemeParseError as e:
            assert e.line >= 1
        else:
            assert ui.Theme.from_text(t.to_text()) == t


@settings(max_examples=60, deadline=None)
@given(st.lists(st.integers(0, 255), min_size=4, max_size=4),
       st.floats(1, 512, width=32), st.floats(0, 1e6, width=32), st.floats(0, 64, width=32))
def test_theme_text_random_round_trip(rgba, px, length, border):
    t = ui.Theme()
    t.checkbox.hovered.border = tuple(rgba)
    t.slider.text_px = px
    t.text_input_length = length
    t.button.border_width = border
    t.panel.padding = ui.Edges(length, px, border, 0)
    assert ui.Theme.from_text(t.to_text()) == t


def _click(u, w):
    u.layout()
    x, y, rw, rh = u.rect(w)
    u.pointer_button(1, True, (x + rw // 2, y + rh // 2))
    u.pointer_button(1, False, (x + rw // 2, y + rh // 2))


def test_immediate_style():
    u = ui.Ui(320, 240)
    panel = u.add_column(u.root)
    state = {"on": False, "vol": 0.5, "name": "ab", "items": ["x", "y"]}

    def frame():
        out = {}
        with u.imm(panel) as im:
            assert u.imm_active
            out["title"] = im.label("Settings")
            out["created"] = im.created
            with im.row() as row:
                out["row"] = row
                state["on"] = im.checkbox("Sound", state["on"])
                out["on_changed"] = im.changed
                state["vol"] = im.slider(0, 1, state["vol"])
            state["name"] = im.text_input(state["name"])
            out["name_changed"], out["submitted"] = im.changed, im.submitted
            out["text"] = im.last
            for it in state["items"]:
                out[it] = im.button(it, id=it)
                out["id_" + it] = im.last
            with im.grid([ui.FIT, ui.Size.fill()]):
                im.label("k")
        assert not u.imm_active
        return out

    a = frame()
    assert a["created"] and not a["x"] and u.children(panel)[0] == a["title"]
    b = frame()
    assert not b["created"] and (b["title"], b["row"], b["id_x"]) == (a["title"], a["row"], a["id_x"])
    _click(u, b["id_y"])
    cb = u.children(b["row"])[0]
    _click(u, cb)
    c = frame()
    assert c["y"] and not c["x"] and c["on_changed"] and state["on"] is True
    u.draw(bk.Surface((320, 240)))
    assert not frame()["y"]
    # The app changes its values; the user types and submits.
    state["vol"] = 0.25
    state["items"] = ["y"]
    d = frame()
    assert u.value(u.children(d["row"])[1]) == 0.25 and not u.contains(a["id_x"]) and d["id_y"] == a["id_y"]
    u.focus(d["text"])
    u.type_text("!")
    u.key(bk.K_RETURN, True)
    e = frame()
    assert e["name_changed"] and e["submitted"] and state["name"] == "ab!" and u.submitted(e["text"])
    # Misuse.
    im = u.imm(panel)
    with pytest.raises(ValueError):
        im.label("outside a frame")
    with pytest.raises(ValueError):
        im.end()
    with pytest.raises(TypeError):
        im.begin() or im.label(3)
    with pytest.raises(ValueError):
        im.button("a", id="d") or im.button("b", id="d")
    with pytest.raises(ValueError):
        im.slider(0, 1, float("nan"))
    im.end()
    with pytest.raises(ValueError):
        u.imm(u.add_label(u.root, "no")).begin()
    with pytest.raises(ui.NoSuchWidget):
        u.imm(9999).begin()
    with pytest.raises(TypeError):
        ui.Imm("not a ui", panel)
    u.close()


# ---------------------------------------------------------------- 0.29: panels, docking, views, text editing


def test_panels():
    u = ui.Ui(400, 300)
    split = u.add_split(u.root, "vertical")
    u.set_size(split, ui.Size.fill(), ui.Size.fill())
    assert u.kind(split) == "split" and u.split_orientation(split) == "vertical"
    tabs, scroll = u.add_tabs(split), u.add_scroll(split)
    u.set_pane_weight(tabs, 2)
    assert u.pane_weight(tabs) == 2
    with pytest.raises(ValueError):
        u.set_pane_weight(tabs, -1)
    with pytest.raises(ValueError):
        u.add_split(u.root, "diagonal")
    pages = [u.add_column(tabs) for _ in range(3)]
    for p, t in zip(pages, "abc"):
        u.set_tab_title(p, t)
    assert [u.tab_title(p) for p in pages] == ["a", "b", "c"]
    u.select_tab(pages[2])
    assert u.selected_tab(tabs) == pages[2]
    assert u.selected_tab(u.add_tabs(u.root)) is None
    for i in range(40):
        u.add_label(scroll, f"line {i}")
    u.set_scroll_axes(scroll, False, True)
    assert u.scroll_axes(scroll) == (False, True)
    with pytest.raises(ValueError):
        u.set_scroll_axes(tabs, True, True)
    u.layout()
    assert u.tab_rect(pages[0])[2] > 0
    x, y, _, _ = u.rect(scroll)
    assert u.pointer_wheel(0, -2, (x + 3, y + 3))
    assert u.poll() == ui.UiEvent(scroll, "scrolled")
    assert u.scroll_offset(scroll) == (0, 80)
    assert u.scroll_content_size(scroll)[1] > 300
    u.set_scroll_offset(scroll, (0, 0))
    u.scroll_into_view(u.children(scroll)[-1])
    u.layout()
    assert u.scroll_offset(scroll)[1] > 0


def test_docking(tmp_path):
    u = ui.Ui(600, 400)
    dock = u.add_dock(u.root)
    u.set_size(dock, ui.Size.fill(), ui.Size.fill())
    a, b, c = (u.add_dock_panel(dock, n, n.upper()) for n in ("a", "b", "c"))
    assert u.dock_panels(dock) == [a, b, c] and u.dock_panel(dock, "b") == b and u.dock_panel(dock, "z") is None
    assert u.dock_panel_name(c) == "c"
    with pytest.raises(ValueError):
        u.add_dock_panel(dock, "bad name", "x")
    u.dock_move(b, ui.DockTarget.split(u.dock_root(dock), "right"))
    u.dock_move(c, ui.DockTarget.float((10, 20, 150, 100)))
    floats = u.dock_floats(dock)
    assert len(floats) == 1 and u.kind(floats[0]) == "float" and u.dock_of(floats[0]) == dock
    assert u.dock_of(u.root) is None
    u.set_float_rect(floats[0], (5, 6, 120, 90))
    assert u.float_rect(floats[0]) == (5, 6, 120, 90)
    u.raise_float(floats[0])
    with pytest.raises(TypeError):
        u.dock_move(c, "left")
    with pytest.raises(ValueError):
        u.dock_move(c, ui.DockTarget.split(dock, "up"))
    text = u.dock_layout_text(dock)
    path = tmp_path / "layout.txt"
    u.save_dock_layout(dock, path)
    assert path.read_text() == text
    u.dock_move(c, ui.DockTarget.tab(u.parent(a), 0))
    assert u.dock_layout_text(dock) != text
    u.load_dock_layout(dock, str(path))
    assert u.dock_layout_text(dock) == text
    with pytest.raises(ui.DockLayoutError) as e:
        u.set_dock_layout_text(dock, "brightkiln dock 1\nnonsense\n")
    assert e.value.line == 2 and u.dock_layout_text(dock) == text
    with pytest.raises(OSError):
        u.load_dock_layout(dock, tmp_path / "missing.txt")


class Numbers(ui.RowSource):
    """`n` top-level rows (keys 1000 + i); every third has 4 children (key * 10 + j)."""

    def __init__(self, n):
        self.n, self.calls = n, 0

    def count(self, parent):
        self.calls += 1
        if parent is None:
            return self.n
        return 4 if parent < 10000 and (parent - 1000) % 3 == 0 else 0

    def row(self, parent, index, row):
        key = 1000 + index if parent is None else parent * 10 + index
        row.key = key
        row.cell(f"row {key}").cell(str(key % 7))
        row.check = key % 2 == 0 if key < 10000 else None
        row.has_children = self.count(key) > 0

    def parent(self, key):
        return key // 10 if key >= 10000 else None


def test_views():
    u = ui.Ui(360, 300)
    table = u.add_table(u.root)
    assert u.kind(table) == "table"
    u.set_size(table, ui.Size.fill(), ui.Size.fill())
    assert u.add_table_column(table, "Name") == 0
    assert u.add_table_column(table, "Mod", 60) == 1
    assert u.table_column_count(table) == 2 and u.column_title(table, 1) == "Mod"
    u.set_column_title(table, 1, "Mod 7")
    u.set_column_width(table, 1, ui.Size.fixed(70))
    assert u.column_size(table, 1) == ui.Size.fixed(70)
    with pytest.raises(ValueError):
        u.column_title(table, 9)
    src = Numbers(30)
    u.set_view_source(table, src)
    assert u.view_row_count(table) == 30 and u.view_row_at(table, 2) == 1002 and u.view_row_at(table, 99) is None
    u.set_expanded(table, 1003, True)
    assert u.is_expanded(table, 1003) and u.view_row_count(table) == 34 and u.view_row_index(table, 10031) == 5
    u.set_selection_mode(table, "multi")
    assert u.selection_mode(table) == "multi"
    u.set_selection(table, [1005, 1001])
    assert u.selection(table) == [1001, 1005] and u.is_selected(table, 1005)
    with pytest.raises(ValueError):
        u.set_selection_mode(table, "some")
    u.set_view_cursor(table, 1006)
    assert u.view_cursor(table) == 1006
    assert u.scroll_to_row(table, 1029)
    u.set_sort_indicator(table, 1, ascending=False)
    assert u.sort_indicator(table) == (1, False)
    u.set_sort_indicator(table, None)
    assert u.sort_indicator(table) is None
    u.layout()
    assert u.column_width(table, 1) == 70
    # events with data: Right expands, Left collapses
    u.focus(table)
    u.key(bk.K_RIGHT, True)
    u.key(bk.K_LEFT, True)
    got = []
    while (e := u.poll()) is not None:
        got.append(e)
    assert ui.UiEvent(table, "expanded", key=1006) in got and ui.UiEvent(table, "collapsed", key=1006) in got
    # a header click sorts
    x, y, _, _ = u.rect(table)
    u.pointer_button(1, True, (x + 20, y + 8))
    u.pointer_button(1, False, (x + 20, y + 8))
    assert u.poll() == ui.UiEvent(table, "sorted", column=0, ascending=True)
    assert u.view_row_at_point(table, (x + 30, y + 40)) is not None
    u.step(0.5)
    assert u.time == 0.5
    u.set_modifiers(bk.KMOD_CTRL)
    u.view_invalidate(table)
    u.set_view_source(table, None)
    assert u.view_row_count(table) == 0


def test_row_source_errors_are_raised_after_the_call():
    class Broken(ui.RowSource):
        def count(self, parent):
            return 3

        def row(self, parent, index, row):
            if index == 1:
                raise KeyError("no such row")
            row.cell("ok")

    class BadKey(Broken):
        def row(self, parent, index, row):
            row.key = -1

    u = ui.Ui(200, 200)
    lst = u.add_list(u.root)
    assert u.kind(lst) == "list"
    u.set_view_source(lst, Broken())
    with pytest.raises(KeyError):
        u.layout()
    u.layout()  # nothing left pending once raised... until the row is asked for again
    u.set_view_source(lst, BadKey())
    with pytest.raises(ValueError):
        u.view_row_at(lst, 0)
    with pytest.raises(TypeError):
        u.set_view_source(lst, object())
    tree = u.add_tree(u.root)
    assert u.kind(tree) == "tree"
    with pytest.raises(ValueError):
        u.set_view_source(u.root, Broken())


def test_row_sources_are_released():
    from brightkiln import ui as m

    def kept(obj):
        return any(v is obj for v in m._keep.values())

    u = ui.Ui(200, 200)
    lst = u.add_list(u.root)
    first, second = Numbers(3), Numbers(4)
    u.set_view_source(lst, first)
    assert kept(first)
    u.set_view_source(lst, second)
    assert not kept(first) and kept(second)
    u.remove(lst)
    assert not kept(second)
    getter = lambda: None  # noqa: E731
    u.set_clipboard(get=getter)
    assert any(getattr(v, "get", None) is getter for v in m._keep.values())
    u.close()
    assert not any(getattr(v, "get", None) is getter for v in m._keep.values())


def test_text_area_and_clipboard():
    u = ui.Ui(300, 200)
    board = []
    u.set_clipboard(get=lambda: board[-1] if board else None, set=board.append)
    area = u.add_text_area(u.root, "one two\nthree")
    assert u.kind(area) == "text_area" and u.text_len(area) == 13 and u.text_line_count(area) == 2
    u.set_text_selection(area, 4, 7)
    assert u.selected_text(area) == "two" and u.text_selection(area) == (4, 7)
    with pytest.raises(ValueError):
        u.set_text_selection(area, 99, 0)
    u.focus(area)
    assert u.ime_wanted()
    u.key(bk.K_x, True, bk.KMOD_CTRL)
    assert board == ["two"] and u.text(area) == "one \nthree"
    u.set_text_selection(area, 0, 0)
    u.key(bk.K_v, True, bk.KMOD_CTRL)
    assert u.text(area) == "twoone \nthree"
    assert u.undo(area) and u.can_redo(area) and u.redo(area)
    u.replace_range(area, 0, 3, "ONE")
    assert u.text(area).startswith("ONEone")
    # str indices whatever the text (C counts bytes since 0.36)
    u.replace_range(area, 0, 0, "é😀")
    u.set_text_selection(area, 1, 2)
    assert u.selected_text(area) == "😀" and u.text_selection(area) == (1, 2) and u.caret(area) == 2
    u.replace_range(area, 0, 2, "")
    u.set_text_selection(area, 3, 3)
    with pytest.raises(ValueError):
        u.replace_range(area, 5, 2, "x")
    u.set_wrap(area, True)
    assert u.wrap(area)
    u.set_undo_limit(area, 3)
    assert u.undo_limit(area) == 3
    assert u.ime_preedit("かな", (0, 2))
    u.draw(bk.Surface((300, 200)))
    assert u.ime_rect() is not None
    assert u.ime_commit("かな") and "かな" in u.text(area)
    assert u.ime_cancel()
    inp = u.add_text_input(u.root, "x")
    with pytest.raises(ValueError):
        u.set_wrap(inp, True)
    # an exception in the clipboard is raised after the call
    u.set_clipboard(get=lambda: 1 / 0)
    with pytest.raises(ZeroDivisionError):
        u.key(bk.K_v, True, bk.KMOD_CTRL)
    u.set_clipboard()
    u.set_text_selection(area, 0, 3)
    u.key(bk.K_c, True, bk.KMOD_CTRL)
    u.set_text_selection(area, 0, 0)
    u.key(bk.K_v, True, bk.KMOD_CTRL)
    assert u.text(area).startswith("ONEONE")
    with pytest.raises(TypeError):
        u.set_clipboard(get=5)


def test_theme_has_the_panel_styles():
    t = ui.Theme()
    assert t.split_width == 6 and t.scrollbar_width == 10 and t.tree_indent == 16
    assert t.selection == (66, 120, 220, 128)
    assert t.selection_inactive == (128, 128, 136, 96)
    t.selection_inactive = (1, 2, 3, 4)
    assert ui.Theme.from_text(t.to_text()).selection_inactive == (1, 2, 3, 4)
    t.row = ui.WidgetStyle(text_px=13)
    t.split_width = 9
    back = ui.Theme.from_text(t.to_text())
    assert back == t and back.row.text_px == 13
    assert "split_width = 9" in t.to_text()


@settings(max_examples=40, deadline=None)
@given(st.lists(st.tuples(st.sampled_from(["type", "replace", "undo", "redo", "select"]), st.integers(0, 30),
                          st.integers(0, 30), st.text(alphabet="aé😀 \n", max_size=4)), max_size=30))
def test_text_area_edits_keep_counts(ops):
    # Positions are str indices (C counts bytes since 0.36; the binding converts), so slicing works on any text.
    u = ui.Ui(300, 200)
    area = u.add_text_area(u.root, "start")
    u.focus(area)
    for op, a, b, t in ops:
        n = u.text_len(area)
        if op == "type":
            u.type_text(t)
        elif op == "replace":
            lo, hi = sorted((min(a, n), min(b, n)))
            u.replace_range(area, lo, hi, t)
        elif op == "undo":
            u.undo(area)
        elif op == "redo":
            u.redo(area)
        else:
            u.set_text_selection(area, min(a, n), min(b, n))
        text = u.text(area)
        assert u.text_len(area) == len(text)
        assert u.text_line_count(area) == text.count("\n") + 1
        anchor, caret = u.text_selection(area)
        assert max(anchor, caret) <= len(text)
        assert u.selected_text(area) == text[min(anchor, caret):max(anchor, caret)]
        assert u.caret(area) == caret
    while u.undo(area):
        pass
    assert u.text(area) == "start"


def test_immediate_panels():
    u = ui.Ui(480, 240)
    panel = u.add_column(u.root)
    u.set_size(panel, ui.Size.fill(), ui.Size.fill())
    names = ["a", "b", "c"]

    def frame(orientation="horizontal"):
        out = {"shown": []}
        with u.imm(panel) as im:
            with im.split(orientation) as split:
                out["split"] = split
                if im.created:
                    u.set_size(split, ui.Size.fill(), ui.Size.fill())
                with im.scroll() as box:
                    im.pane_weight(1)
                    out["box"] = box
                    for i in range(30):
                        im.label("line %d" % i)
                with im.tabs() as tabs:
                    im.pane_weight(3)
                    out["tabs"] = tabs
                    for n in names:
                        with im.tab("Page " + n, id=n) as shown:
                            out["shown"].append(shown)
                            im.label(n)
        return out

    a = frame()
    assert a["shown"] == [True, False, False]
    assert u.pane_weight(a["box"]) == 1 and u.pane_weight(a["tabs"]) == 3
    pages = u.children(a["tabs"])
    assert [u.tab_title(p) for p in pages] == ["Page a", "Page b", "Page c"]
    # Drag the first tab past the last; the order persists, as do the user's weights and scrolling.
    u.layout()
    h0, h2 = u.tab_rect(pages[0]), u.tab_rect(pages[2])
    y = h0[1] + 4
    u.pointer_button(1, True, (h0[0] + 4, y))
    u.pointer_moved((h2[0], y))
    u.pointer_moved((h2[0] + h2[2] - 2, y))
    u.pointer_button(1, False, (h2[0] + h2[2] - 2, y))
    moved = [pages[1], pages[2], pages[0]]
    assert u.children(a["tabs"]) == moved
    u.set_pane_weight(a["tabs"], 1)
    r = u.rect(a["box"])
    u.pointer_moved((r[0] + 10, r[1] + 10))
    assert u.pointer_wheel(0, -2, (r[0] + 10, r[1] + 10))
    off = u.scroll_offset(a["box"])
    assert off[1] > 0
    u.select_tab(pages[1])
    b = frame()
    assert (b["split"], b["box"], b["tabs"]) == (a["split"], a["box"], a["tabs"])
    assert u.children(a["tabs"]) == moved and b["shown"] == [False, True, False]
    assert u.pane_weight(a["tabs"]) == 1
    u.layout()
    assert u.scroll_offset(a["box"]) == off
    frame("vertical")
    assert u.split_orientation(a["split"]) == "vertical"
    # A new page goes at the end; one not called goes.
    names[:] = ["d", "a"]
    frame()
    kids = u.children(a["tabs"])
    assert kids[0] == pages[0] and len(kids) == 2 and not u.contains(pages[1])
    with u.imm(panel) as im:
        with pytest.raises(ValueError):
            im.tab("x")
        with pytest.raises(ValueError):
            im.split("diagonal")
        with pytest.raises(ValueError):
            im.pane_weight(1)
        with im.split("horizontal"):
            im.label("pane")
            with pytest.raises(ValueError):
                im.pane_weight(0)
            im.pane_weight(2)
            assert u.pane_weight(im.last) == 2


def test_immediate_dock_panels():
    u = ui.Ui(480, 320)
    dock = u.add_dock(u.root)
    u.set_size(dock, ui.Size.fill(), ui.Size.fill())
    a, b = u.add_dock_panel(dock, "a", "A"), u.add_dock_panel(dock, "b", "B")
    with pytest.raises(ValueError):
        u.imm(dock).begin()

    def frame():
        with u.imm(a) as im:
            im.label("in a")
        with u.imm(b) as im:
            im.button("in b")
        return u.children(a), u.children(b)

    first = frame()
    u.dock_move(b, ui.DockTarget.float((40, 40, 200, 120)))
    assert frame() == first


def test_label_links():
    # 0.36: a rich label's tagged spans are links: hovered (the hand cursor), opened by a click or by Enter.
    from brightkiln import text
    u = ui.Ui(400, 100)
    rich = text.RichText("Read the guide or the FAQ.")
    rich.push_span(9, 14, "", tag=10)
    rich.push_span(22, 25, "", tag=20)
    label = u.add_rich_label(u.root, rich)
    after = u.add_button(u.root, "After")
    s = bk.Surface((400, 100))
    u.draw(s)
    r = u.rect(label)
    hit = None
    for x in range(r[0], r[0] + r[2]):
        u.pointer_moved((x, r[1] + r[3] // 2))
        if u.hovered_link() == (label, 10):
            hit = x
            break
    assert hit is not None and u.cursor() == bk.CURSOR_HAND
    u.pointer_button(1, True, (hit, r[1] + r[3] // 2))
    u.pointer_button(1, False, (hit, r[1] + r[3] // 2))
    e = u.poll()
    assert (e.widget, e.kind, e.tag) == (label, "link", 10)
    u.key(bk.K_TAB, True, 0)
    u.key(bk.K_RETURN, True, 0)
    assert [(e.kind, e.tag) for e in iter(u.poll, None)] == [("link", 20)]
    u.key(bk.K_TAB, True, 0)
    assert u.focused == after
    t = ui.Theme()
    assert t.link == (110, 168, 255, 255) and t.link_hover == (166, 204, 255, 255)
    t.link = (1, 2, 3, 4)
    assert ui.Theme.from_text(t.to_text()).link == (1, 2, 3, 4)


def test_rich_text_areas():
    # 0.36: text areas holding rich text as flat runs, styling a range or the selection, the style of a range,
    # undo, and reading back flat; positions are str indices.
    from brightkiln import text
    u = ui.Ui(400, 200)
    rich = text.RichText("plain bold wörds")
    rich.push_span(6, 16, text.Style(font_weight="bold"))
    rich.push_span(11, 16, text.Style(font_style="italic"))
    a = u.add_rich_text_area(u.root, rich)
    back = u.rich_text(a)
    assert back.text == "plain bold wörds"
    assert [(s.start, s.end) for s in back.spans] == [(6, 11), (11, 16)]  # flat: no span inside another
    assert back.spans[1].style.weight == 700.0 and back.spans[1].style.font_style == "italic"
    u.apply_text_style(a, 0, 5, text.Style(color=(1, 0, 0, 1)))
    st = u.text_style_at(a, 0, 5)
    assert st.color == (1.0, 0.0, 0.0, 1.0) and st.weight == 400.0
    mixed = u.text_style_at(a, 0, 16)
    assert mixed.font_weight is None and mixed.font_family is not None
    u.clear_text_style(a, 0, 16, ["color", "font-style"])
    assert u.text_style_at(a, 11, 16).font_style == "normal"
    with pytest.raises(ValueError):
        u.clear_text_style(a, 0, 1, ["colour"])
    u.set_text_link(a, 11, 16, 7)
    assert [(s.start, s.end, s.tag) for s in u.rich_text(a).spans if s.tag] == [(11, 16, 7)]
    # Typing at the end of "wörds" (a link's end) takes its style but not the link.
    u.focus(a)
    u.set_text_selection(a, 16, 16)
    u.type_text("!")
    assert u.text_style_at(a, 16, 17).weight == 700.0
    assert [(s.start, s.end) for s in u.rich_text(a).spans if s.tag] == [(11, 16)]
    # Undo takes back the typing, the link and the clearing.
    for _ in range(3):
        assert u.undo(a)
    assert u.text_style_at(a, 11, 16).font_style == "italic"
    # Nothing selected: the style waits for typed text.
    u.set_text_selection(a, 5, 5)
    u.style_selection(a, text.Style(text_decoration="underline"))
    u.type_text("X")
    assert u.text_style_at(a, 5, 6).text_decoration_line == "underline"
    t = u.add_text_input(u.root, "in")
    with pytest.raises(ValueError):
        u.apply_text_style(t, 0, 1, text.Style(font_weight="bold"))
    assert u.rich_text(u.add_text_area(u.root, "plain")) is None


def test_rich_text_area_links_and_clipboard():
    # 0.36: a rich area's links open with Ctrl+Enter (and Ctrl+click), and copying carries styles between
    # rich areas.
    from brightkiln import text
    u = ui.Ui(400, 200)
    rich = text.RichText("see the guide")
    rich.push_span(8, 13, "", tag=9)
    a = u.add_rich_text_area(u.root, rich)
    b = u.add_rich_text_area(u.root, text.RichText(""))
    u.focus(a)
    u.set_text_selection(a, 10, 10)
    u.key(bk.K_RETURN, True, bk.KMOD_CTRL)
    e = u.poll()
    assert (e.widget, e.kind, e.tag) == (a, "link", 9)
    u.set_text_selection(a, 4, 13)
    u.key(bk.K_c, True, bk.KMOD_CTRL)
    u.focus(b)
    u.key(bk.K_v, True, bk.KMOD_CTRL)
    assert u.text(b) == "the guide"
    assert [(s.start, s.end, s.tag) for s in u.rich_text(b).spans if s.tag] == [(4, 9, 9)]
