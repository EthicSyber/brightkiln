"""brightkiln.ui's 0.34 4b2a view features through Python: type-ahead find in a list (`type_text`), rows marked
`movable` dragged among their siblings (``"row_moved"`` with `key` and `index`), rubber bands from empty space (Shift,
Escape), a thumbnail grid's display transform, and the band's golden image drawn from Python matching Rust's."""
import os

import pytest

import brightkiln as bk
from brightkiln import imaging as im
from brightkiln import keys, ui

ROOT_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
NAMES = ["Apple", "apricot", "Banana", "blueberry", "Cherry", "banana split", "Date"]


class Names(ui.RowSource):
    def __init__(self, movable=False):
        self.movable = movable

    def count(self, parent):
        return len(NAMES)

    def row(self, parent, index, row):
        row.key = 100 + index
        row.cell(NAMES[index])
        row.movable = self.movable


def events(u):
    out = []
    while (e := u.poll()) is not None:
        out.append(e)
    return out


def list_scene(multi=False, movable=False):
    u = ui.Ui(320, 240)
    u.platform = "other"
    lst = u.add_list(u.root)
    u.set_size(lst, ui.Size.fill(1), ui.Size.fill(1))
    if multi:
        u.set_selection_mode(lst, "multi")
    u.set_view_source(lst, Names(movable))
    u.focus(lst)
    u.layout()
    events(u)
    return u, lst


def rows(u, view, first):
    """The first row's top and the row height (physical)."""
    x, y, w, h = u.rect(view)
    y0 = next(yy for yy in range(y, y + h) if u.view_row_at_point(view, (x + 2, yy)) == first)
    y1 = next(yy for yy in range(y0, y + h) if u.view_row_at_point(view, (x + 2, yy)) != first)
    return y0, y1 - y0


def drag(u, a, b, mods=0):
    u.set_modifiers(mods)
    u.pointer_button(1, True, a)
    u.pointer_moved(((a[0] + b[0]) // 2, (a[1] + b[1]) // 2))
    u.pointer_moved(b)
    u.pointer_button(1, False, b)
    u.set_modifiers(0)


def test_type_ahead_moves_the_cursor():
    u, lst = list_scene()
    assert u.type_text("b")
    assert u.view_cursor(lst) == 102
    u.type_text("b")
    assert u.view_cursor(lst) == 103
    u.step(1.5)
    u.type_text("CH")
    assert u.view_cursor(lst) == 104
    assert [e.kind for e in events(u)] == ["changed"] * 3
    u.clear_focus()
    assert not u.type_text("d")


def test_movable_rows_give_row_moved():
    u, lst = list_scene(movable=True)
    y0, h = rows(u, lst, 100)
    x = u.rect(lst)[0] + 20
    drag(u, (x, y0 + h + h // 2), (x, y0 + 4 * h + 1))
    moved = [e for e in events(u) if e.kind == "row_moved"]
    assert moved == [ui.UiEvent(lst, "row_moved", key=101, index=3)]
    assert "index=3" in repr(moved[0])
    r = ui.ViewRow(4)
    assert r.movable is False and "movable=False" in repr(r)


def test_bands_select_and_escape_puts_back():
    u, lst = list_scene(multi=True)
    y0, h = rows(u, lst, 100)
    x, y, w, hh = u.rect(lst)
    empty = (x + 10, y + hh - 4)
    assert u.view_row_at_point(lst, empty) is None
    drag(u, empty, (x + 10, y0 + 5 * h + 1))
    assert u.selection(lst) == [105, 106]
    drag(u, empty, (x + 10, y0 + 3 * h + 1), mods=bk.KMOD_SHIFT)
    assert u.selection(lst) == [103, 104, 105, 106]
    u.pointer_button(1, True, empty)
    u.pointer_moved((x + 10, y0 + 1))
    assert u.selection(lst) == list(range(100, 107))
    assert u.key(keys.K_ESCAPE, True)
    assert u.selection(lst) == [103, 104, 105, 106]
    u.pointer_button(1, False, (x + 10, y0 + 1))


def test_tab_completes_in_a_text_input():
    u = ui.Ui(320, 120)
    t = u.add_text_input(u.root, "/ho")
    assert not u.tab_completes(t)
    u.set_tab_completes(t, True)
    assert u.tab_completes(t)
    u.layout()
    u.focus(t)
    events(u)
    assert u.key(keys.K_TAB, True)
    assert events(u) == [ui.UiEvent(t, "complete")]
    with pytest.raises(ValueError):
        u.set_tab_completes(u.root, True)


def test_a_grid_maps_its_thumbnails():
    u = ui.Ui(480, 320)
    g = u.add_thumbnail_grid(u.root)
    pic = bk.Surface((40, 30))
    pic.fill((200, 40, 30))
    u.set_thumbnail(g, 1, pic)
    plain = u.image_pixels(u.thumbnail_image(g, 1)).to_bytes()
    u.set_thumbnail_display(g, im.Transform(im.Profile.srgb(), "display_p3"))
    assert u.thumbnail_usage(g)[0] == 0
    u.set_thumbnail(g, 1, pic)
    mapped = u.image_pixels(u.thumbnail_image(g, 1)).to_bytes()
    assert mapped != plain
    u.set_thumbnail_display(g, None)
    with pytest.raises(TypeError):
        u.set_thumbnail_display(g, "display_p3")


def key_of(i):
    return 7 * i + 1


class Items(ui.RowSource):
    """tests/support/ui_thumb_scene.rs's items."""

    def __init__(self, n, icon):
        self.n, self.icon = n, icon

    def count(self, parent):
        return self.n

    def row(self, parent, index, row):
        row.key = key_of(index)
        row.cell(f"A rather long name for item {index}" if index % 5 == 0 else f"Item {index}")
        if index % 9 == 0:
            row.icon = self.icon


def picture(i):
    w, h = ((160, 100), (90, 150), (64, 64))[i % 3]
    data = bytearray(w * h * 4)
    for y in range(h):
        for x in range(w):
            o = (y * w + x) * 4
            data[o] = ((x * 255) // w + i * 37) % 256
            data[o + 1] = ((y * 255) // h + i * 11) % 256
            data[o + 2] = (x + y + i * 53) % 256
            data[o + 3] = 0 if x < 12 and y < 12 else 255
    return bk.image.frombytes(bytes(data), (w, h))


@pytest.mark.parametrize("scale,tag", [(1.0, "1"), (2.0, "2")])
def test_the_band_matches_the_rust_golden_image(scale, tag):
    u = ui.Ui(int(420 * scale), int(300 * scale))
    u.scale = scale
    u.platform = "other"
    g = u.add_thumbnail_grid(u.root)
    u.set_size(g, ui.Size.fill(1), ui.Size.fill(1))
    icon = bk.Surface((8, 8))
    icon.fill((240, 200, 60))
    u.set_view_source(g, Items(6, u.register_image(icon)))
    u.set_thumbnail_size(g, 72)
    u.focus(g)
    u.layout()
    for e in events(u):
        if e.kind == "thumbnail_wanted":
            u.set_thumbnail(g, e.key, picture((e.key - 1) // 7))
    u.layout()
    x, y, w, h = u.rect(g)
    r = u.thumbnail_rect(g, key_of(5))
    u.pointer_button(1, True, (x + int(3 * scale), y + h - int(6 * scale)))
    u.pointer_moved((r[0] + r[2] // 2, r[1] + r[3] // 2))
    s = bk.Surface(u.viewport)
    s.fill((16, 18, 26))
    u.draw(s)
    want = bk.image.load(os.path.join(ROOT_DIR, "tests", "golden", f"ui_gestures_band_{tag}.png"))
    assert s.get_size() == want.get_size()
    assert max(abs(a - b) for a, b in zip(s.to_bytes(), want.to_bytes())) <= 4


class Folders(ui.RowSource):
    """Two folders (keys 1, 2) holding fruit (10, 11) and veg (20): every row movable, folders holding rows,
    the fruit's undone step dimmed (0.34 5a3)."""

    KIDS = {None: [1, 2], 1: [10, 11], 2: [20]}

    def count(self, parent):
        return len(self.KIDS.get(parent, []))

    def row(self, parent, index, row):
        k = self.KIDS[parent][index]
        row.key = k
        row.cell({1: "Fruit", 2: "Veg", 10: "Kiwi", 11: "Lime", 20: "Leek"}[k])
        row.has_children = k in self.KIDS
        row.holds_rows = k < 10
        row.movable = True
        row.dim = k == 11

    def parent(self, key):
        return None if key < 10 else key // 10

    def find(self, parent, key):
        kids = self.KIDS.get(parent, [])
        return kids.index(key) if key in kids else None


def test_rows_move_anywhere_into_other_parents():
    u = ui.Ui(320, 240)
    u.platform = "other"
    tree = u.add_tree(u.root)
    u.set_size(tree, ui.Size.fill(1), ui.Size.fill(1))
    u.set_view_source(tree, Folders())
    u.set_expanded(tree, 1, True)
    u.set_rows_move_anywhere(tree)
    u.layout()
    events(u)
    # shown: Fruit, Kiwi, Lime, Veg
    y0, h = rows(u, tree, 1)
    x = u.rect(tree)[0] + 60
    drag(u, (x, y0 + h + h // 2), (x, y0 + 3 * h + h // 2))
    moved = [e for e in events(u) if e.kind in ("row_moved", "row_moved_to")]
    assert moved == [ui.UiEvent(tree, "row_moved_to", key=10, index=0, parent=2)]
    drag(u, (x, y0 + h + h // 2), (x, y0 + 3 * h + 1))
    moved = [e for e in events(u) if e.kind in ("row_moved", "row_moved_to")]
    assert moved == [ui.UiEvent(tree, "row_moved_to", key=10, index=1, parent=None)]
    with pytest.raises(ValueError):
        u.set_rows_move_anywhere(u.add_list(u.root))
