"""brightkiln.ui thumbnail grids (0.34 3b3) through Python: the grid scene drawn from Python matching the Rust golden
images (scales 1, 1.5, 2; default and custom themes), thumbnails asked for and given late, keys and the pointer giving
the Rust cursor, selection and events, the copies and their budget, a context menu moving the cursor first, the theme's
new settings, and misuse."""
import os

import pytest

import brightkiln as bk
from brightkiln import keys, ui

ROOT_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
CUSTOM = (
    "brightkiln theme 1\n"
    "view.normal.background = 238 234 224\nthumbnail.normal.text = 40 36 30\n"
    "thumbnail.hovered.background = 220 210 190\nthumbnail.hovered.text = 40 36 30\n"
    "thumbnail.pressed.background = 160 120 60\nthumbnail.pressed.border = 90 60 20\n"
    "thumbnail.normal.border = 90 60 20\nthumbnail.border_width = 2\nthumbnail.padding = 10\n"
    "thumbnail.text_px = 12\nplaceholder = 200 190 170\nthumbnail_gap = 0\n"
)


def key_of(i):
    return 7 * i + 1


def index_of(k):
    return (k - 1) // 7


def label_of(i):
    return f"A rather long name for item {i}" if i % 5 == 0 else f"Item {i}"


class Items(ui.RowSource):
    """tests/support/ui_thumb_scene.rs's items."""

    def __init__(self, n, icon):
        self.n, self.icon, self.calls = n, icon, 0

    def count(self, parent):
        return self.n

    def row(self, parent, index, row):
        self.calls += 1
        row.key = key_of(index)
        row.cell(label_of(index))
        if index % 9 == 0:
            row.icon = self.icon

    def key(self, parent, index):
        return key_of(index)

    def find(self, parent, key):
        i = key - 1
        return i // 7 if i >= 0 and i % 7 == 0 and i // 7 < self.n else None


_PICTURES = {}


def picture(i):
    """The scene's picture of item `i` (the same bytes as Rust's)."""
    if i not in _PICTURES:
        w, h = ((160, 100), (90, 150), (64, 64))[i % 3]
        data = bytearray(w * h * 4)
        for y in range(h):
            for x in range(w):
                o = (y * w + x) * 4
                data[o] = ((x * 255) // w + i * 37) % 256
                data[o + 1] = ((y * 255) // h + i * 11) % 256
                data[o + 2] = (x + y + i * 53) % 256
                data[o + 3] = 0 if x < 12 and y < 12 else 255
        _PICTURES[i] = bk.image.frombytes(bytes(data), (w, h))
    return _PICTURES[i]


class Scene:
    def __init__(self, w, h, scale, n):
        u = self.ui = ui.Ui(w, h)
        u.scale = scale
        u.platform = "other"
        self.grid = u.add_thumbnail_grid(u.root)
        u.set_size(self.grid, ui.Size.fill(1), ui.Size.fill(1))
        icon = bk.Surface((8, 8))
        icon.fill((240, 200, 60))
        self.items = Items(n, u.register_image(icon))
        u.set_view_source(self.grid, self.items)


def wanted(u):
    u.layout()
    return [e.key for e in events(u) if e.kind == "thumbnail_wanted"]


def answer(u, grid, keep=lambda i: True):
    for k in wanted(u):
        if keep(index_of(k)):
            u.set_thumbnail(grid, k, picture(index_of(k)))


def shot(u):
    s = bk.Surface(u.viewport)
    s.fill((16, 18, 26))
    u.draw(s)
    return s


def centre(r):
    return (r[0] + r[2] // 2, r[1] + r[3] // 2)


def press(u, key, mods=0):
    used = u.key(key, True, mods)
    u.key(key, False, mods)
    return used


def events(u):
    out = []
    while (e := u.poll()) is not None:
        out.append(e)
    return out


def golden_shot(scale, theme):
    m = Scene(int(420 * scale), int(300 * scale), scale, 30)
    u, g = m.ui, m.grid
    if theme:
        u.theme = theme
    u.set_thumbnail_size(g, 72)
    u.focus(g)
    u.set_scroll_offset(g, (0, 30))
    answer(u, g, lambda i: i not in (6, 9, 13))
    u.set_selection(g, [key_of(2), key_of(3), key_of(7)])
    u.set_view_cursor(g, key_of(7))
    u.layout()
    u.pointer_moved(centre(u.thumbnail_rect(g, key_of(5))))
    return shot(u)


@pytest.mark.parametrize("scale,tag", [(1.0, "1"), (1.5, "1_5"), (2.0, "2")])
@pytest.mark.parametrize("custom", [False, True])
def test_grids_from_python_match_the_rust_golden_images(scale, tag, custom):
    theme = ui.Theme.from_text(CUSTOM) if custom else None
    name = f"ui_thumbs_{'custom_' if custom else ''}{tag}.png"
    got = golden_shot(scale, theme)
    want = bk.image.load(os.path.join(ROOT_DIR, "tests", "golden", name))
    assert got.get_size() == want.get_size()
    assert max(abs(x - y) for x, y in zip(got.to_bytes(), want.to_bytes())) <= 4


def test_only_what_shows_is_asked_for_and_copies_fit_the_box():
    m = Scene(480, 320, 1.0, 100_000)
    u, g = m.ui, m.grid
    assert u.kind(g) == "thumbnails" and u.selection_mode(g) == "multi"
    keys_ = wanted(u)
    assert keys_ == [key_of(i) for i in range(12)]
    assert m.items.calls <= 16 and u.grid_columns(g) == 4
    assert wanted(u) == []                            # asked once while they show
    for k in keys_:
        u.set_thumbnail(g, k, picture(index_of(k)))
    assert u.image_size(u.thumbnail_image(g, key_of(0))) == (96, 60)
    assert u.image_size(u.thumbnail_image(g, key_of(1))) == (58, 96)
    assert u.image_size(u.thumbnail_image(g, key_of(2))) == (64, 64)   # fits: as it is
    assert u.image_pixels(u.thumbnail_image(g, key_of(2))).to_bytes() == picture(2).to_bytes()
    count, nbytes = u.thumbnail_usage(g)
    assert count == 12 and nbytes == sum(w * h * 4 for w, h in
                                         (u.image_size(u.thumbnail_image(g, k)) for k in keys_))
    assert u.owned_image_count() == 12 and u.image_owner(u.thumbnail_image(g, key_of(0))) == g
    r = u.thumbnail_rect(g, key_of(0))
    assert r[2:] == (96, 96) and u.thumbnail_rect(g, key_of(500)) is None
    draws = [c for c in u.draw_list() if c.kind == "image"]
    assert len(draws) == 12
    u.scale = 2.0
    assert len(wanted(u)) > 0 and u.thumbnail_usage(g) == (0, 0)


def test_keys_pointer_and_events():
    m = Scene(480, 320, 1.0, 50)
    u, g = m.ui, m.grid
    u.layout()
    events(u)
    u.focus(g)
    for key, at in [(keys.K_RIGHT, 0), (keys.K_RIGHT, 1), (keys.K_DOWN, 5), (keys.K_PAGEDOWN, 13),
                    (keys.K_END, 49), (keys.K_UP, 45), (keys.K_HOME, 0)]:
        assert press(u, key)
        assert index_of(u.view_cursor(g)) == at, key
    press(u, keys.K_DOWN, bk.KMOD_SHIFT)
    assert u.selection(g) == [key_of(i) for i in range(5)]
    press(u, keys.K_a, bk.KMOD_CTRL)
    assert len(u.selection(g)) == 50
    assert events(u)[-1] == ui.UiEvent(g, "changed")
    u.layout()
    p = centre(u.thumbnail_rect(g, key_of(6)))
    u.set_modifiers(0)
    u.pointer_button(1, True, p)
    u.pointer_button(1, False, p)
    assert u.selection(g) == [key_of(6)]
    menu = u.add_menu(u.root, "Item")
    u.add_menu_item(menu, "Open")
    u.set_context_menu(g, menu)
    p = centre(u.thumbnail_rect(g, key_of(2)))
    u.pointer_button(3, True, p)
    assert u.open_menus() == [menu]
    assert u.view_cursor(g) == key_of(2) and u.selection(g) == [key_of(2)]
    u.pointer_button(3, False, p)
    u.close_menus()
    assert press(u, keys.K_RETURN)
    assert ui.UiEvent(g, "submitted") in events(u)


def test_budget_and_forgetting():
    m = Scene(480, 320, 1.0, 1000)
    u, g = m.ui, m.grid
    answer(u, g)
    shown = u.thumbnail_usage(g)[1]
    assert u.thumbnail_budget(g) == 64 << 20
    for i in range(500, 505):
        u.set_thumbnail(g, key_of(i), picture(i))
    assert u.thumbnail_usage(g)[0] == 17
    u.set_thumbnail_budget(g, 0)
    assert u.thumbnail_budget(g) == 0 and u.thumbnail_usage(g) == (12, shown)
    u.forget_thumbnail(g, key_of(3))
    assert u.thumbnail_image(g, key_of(3)) is None and wanted(u) == [key_of(3)]
    u.forget_thumbnail(g)
    assert u.thumbnail_usage(g) == (0, 0) and len(wanted(u)) == 12
    u.set_thumbnail_size(g, 48)
    assert u.thumbnail_size(g) == 48
    u.remove(g)
    assert u.owned_image_count() == 0


def test_theme_settings():
    t = ui.Theme()
    assert t.thumbnail.padding == ui.Edges(6, 6, 6, 6) and t.thumbnail_gap == 4
    assert t.placeholder == (44, 48, 68, 255)
    c = ui.Theme.from_text(CUSTOM)
    assert c.thumbnail_gap == 0 and c.thumbnail.text_px == 12 and c.placeholder == (200, 190, 170, 255)
    assert ui.Theme.from_text(c.to_text()).to_text() == c.to_text()
    t.thumbnail_gap = 10
    u = ui.Ui(100, 100)
    u.theme = t
    assert u.theme.thumbnail_gap == 10
    t.thumbnail = "no"
    with pytest.raises(TypeError):
        u.theme = t


def test_misuse_raises_cleanly():
    before = ui.live_handles()
    m = Scene(480, 320, 1.0, 10)
    u, g = m.ui, m.grid
    with pytest.raises(ValueError):
        u.set_thumbnail(g, 1, bk.Surface((0, 0)))
    with pytest.raises(TypeError):
        u.set_thumbnail(g, 1, "picture")
    for bad in (float("nan"), 0, 15.5, 2000):
        with pytest.raises((ValueError, TypeError)):
            u.set_thumbnail_size(g, bad)
    with pytest.raises(ValueError):
        u.set_thumbnail(g, -1, picture(0))
    with pytest.raises(ValueError):
        u.set_thumbnail_budget(g, -5)
    lst = u.add_list(u.root)
    for w in (lst, ui.ROOT, 999):
        with pytest.raises(ValueError):
            u.set_thumbnail(w, 1, picture(0))
        with pytest.raises(ValueError):
            u.grid_columns(w)
    u.set_thumbnail(g, 2**64 - 1, bk.Surface((1, 5000)))
    assert u.image_size(u.thumbnail_image(g, 2**64 - 1)) == (1, 96)
    del m, u
    import gc
    gc.collect()
    assert ui.live_handles() == before
