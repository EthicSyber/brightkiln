"""brightkiln.ui commands, menus, context menus and shortcuts (0.34 3b1) through Python: the menu scene drawn from
Python matching the Rust golden images (scales 1, 1.5, 2; default and custom themes), keyboard and pointer sequences
giving the Rust events, shortcuts in and out of text inputs, shortcuts text, and misuse."""
import os

import pytest

import brightkiln as bk
from brightkiln import keys, ui

ROOT_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
CUSTOM = (
    "brightkiln theme 1\n"
    "menu_bar.normal.background = 230 226 214\nmenu_bar.normal.text = 40 36 30\n"
    "menu_bar.hovered.background = 210 200 180\nmenu_bar.hovered.text = 40 36 30\n"
    "menu_bar.pressed.background = 160 120 60\nmenu_bar.pressed.text = 255 255 255\nmenu_bar.padding = 2 1\n"
    "menu.normal.background = 250 248 240\nmenu.normal.border = 140 120 90\nmenu.padding = 2\nmenu.border_width = 2\n"
    "menu_item.normal.text = 30 30 30\nmenu_item.hovered.background = 160 120 60\n"
    "menu_item.hovered.text = 255 255 255\nmenu_item.disabled.text = 170 165 150\nmenu_item.padding = 12 4\n"
    "menu_item.text_px = 14\n"
)


class Scene:
    """tests/support/ui_menu_scene.rs, from Python."""

    def __init__(self, w, h, scale):
        u = self.ui = ui.Ui(w, h)
        u.scale = scale
        u.platform = "other"
        col = u.add_column(u.root)
        u.set_size(col, ui.Size.fill(1), ui.Size.fill(1))
        self.bar = u.add_menu_bar(col)
        u.set_size(self.bar, ui.Size.fill(1), ui.FIT)
        icon = bk.Surface((8, 8))
        icon.fill((250, 200, 60))
        icon = u.register_image(icon)
        cs = bk.Surface((16, 16))
        cs.fill((60, 90, 80))
        self.canvas = u.add_viewport(col, u.register_image(cs))
        u.set_size(self.canvas, ui.Size.fill(1), ui.Size.fill(1))
        names = ["file.new", "file.open", "file.save", "file.quit", "edit.undo", "edit.redo", "view.grid", "view.fit",
                 "view.actual"]
        c = {n: u.add_command(n) for n in names}
        self.c = c
        u.set_command_check(c["view.grid"], "check")
        u.set_command_checked(c["view.grid"], True)
        u.set_command_check(c["view.fit"], "radio", 1)
        u.set_command_check(c["view.actual"], "radio", 1)
        u.set_command_checked(c["view.fit"], True)
        u.set_command_enabled(c["edit.redo"], False)
        for n, k in [("file.new", "primary+n"), ("file.open", "primary+o"), ("file.save", "primary+s"),
                     ("edit.undo", "primary+z"), ("edit.redo", "primary+shift+z"), ("edit.redo", "primary+y")]:
            u.bind_shortcut(c[n], k)
        self.file = u.add_menu(self.bar, "&File")
        it = u.add_menu_item(self.file, "&New", c["file.new"])
        u.set_menu_icon(it, icon)
        u.add_menu_item(self.file, "&Open...", c["file.open"])
        self.save_item = u.add_menu_item(self.file, "&Save", c["file.save"])
        u.add_menu_separator(self.file)
        u.add_menu_item(self.file, "&Quit", c["file.quit"])
        self.edit = u.add_menu(self.bar, "&Edit")
        u.add_menu_item(self.edit, "&Undo", c["edit.undo"])
        u.add_menu_item(self.edit, "&Redo", c["edit.redo"])
        self.view = u.add_menu(self.bar, "&View")
        u.add_menu_item(self.view, "Show &grid", c["view.grid"])
        self.zoom = u.add_menu(self.view, "&Zoom")
        u.add_menu_item(self.zoom, "&Fit", c["view.fit"])
        u.add_menu_item(self.zoom, "&Actual size", c["view.actual"])
        u.add_menu_separator(self.view)
        off = u.add_menu_item(self.view, "Rulers")
        u.set_enabled(off, False)
        self.context = u.add_menu(col, "Canvas")
        u.add_menu_item(self.context, "&Undo", c["edit.undo"])
        u.add_menu_separator(self.context)
        u.add_menu_item(self.context, "Show &grid", c["view.grid"])
        u.set_context_menu(self.canvas, self.context)


def shot(u):
    s = bk.Surface(u.viewport)
    s.fill((16, 18, 26))
    u.draw(s)
    return s


def centre(r):
    return (r[0] + r[2] // 2, r[1] + r[3] // 2)


def click(u, p):
    u.pointer_moved(p)
    u.pointer_button(1, True, p)
    u.pointer_button(1, False, p)


def events(u):
    out = []
    while (e := u.poll()) is not None:
        out.append(e)
    return out


def golden_shot(scale, theme):
    w, h = int(300 * scale), int(190 * scale)
    m = Scene(w, h, scale)
    if theme:
        m.ui.theme = theme
    m.ui.layout()
    click(m.ui, centre(m.ui.menu_title_rect(m.file)))
    m.ui.pointer_moved(centre(m.ui.menu_row_rect(m.save_item)))
    a = shot(m.ui)
    m = Scene(w, h, scale)
    if theme:
        m.ui.theme = theme
    m.ui.key(keys.K_v, True, bk.KMOD_ALT)
    m.ui.key(keys.K_DOWN, True)
    m.ui.key(keys.K_RIGHT, True)
    b = shot(m.ui)
    out = bk.Surface((w * 2, h))
    out.blit(a, (0, 0))
    out.blit(b, (w, 0))
    return out


@pytest.mark.parametrize("scale,tag", [(1.0, "1"), (1.5, "1_5"), (2.0, "2")])
@pytest.mark.parametrize("custom", [False, True])
def test_menus_from_python_match_the_rust_golden_images(scale, tag, custom):
    theme = ui.Theme.from_text(CUSTOM) if custom else None
    name = f"ui_menus_{'custom_' if custom else ''}{tag}.png"
    got = golden_shot(scale, theme)
    want = bk.image.load(os.path.join(ROOT_DIR, "tests", "golden", name))
    assert got.get_size() == want.get_size()
    assert max(abs(x - y) for x, y in zip(got.to_bytes(), want.to_bytes())) <= 4


def test_keyboard_sequence_gives_the_rust_events():
    m = Scene(600, 400, 1.0)
    u = m.ui
    b = u.add_button(u.root, "Focus me")
    u.focus(b)
    assert u.key(keys.K_F10, True)
    assert u.menus_active() and u.open_menus() == []
    u.key(keys.K_RIGHT, True)
    u.key(keys.K_DOWN, True)
    assert u.open_menus() == [m.edit]
    u.key(keys.K_RIGHT, True)
    u.key(keys.K_DOWN, True)
    assert u.menu_highlight() == m.zoom
    u.key(keys.K_RIGHT, True)
    assert u.open_menus() == [m.view, m.zoom]
    events(u)
    u.key(keys.K_a, True)
    assert u.open_menus() == []
    assert u.command_checked(m.c["view.actual"]) and not u.command_checked(m.c["view.fit"])
    assert u.focused == b
    ev = events(u)
    assert ev[0] == ui.UiEvent(m.zoom, "menu_closed")
    assert ev[1] == ui.UiEvent(m.view, "menu_closed")
    assert ev[2].kind == "command" and ev[2].command == m.c["view.actual"]


def test_context_menu_and_pointer():
    m = Scene(300, 200, 1.0)
    u = m.ui
    u.layout()
    assert u.pointer_button(3, True, (290, 190))
    assert u.pointer_button(3, False, (290, 190))
    assert u.open_menus() == [m.context]
    assert u.menu_target(m.context) == m.canvas
    x, y, w, h = u.menu_popup_rect(m.context)
    assert (x + w, y + h) == (290, 190)
    u.close_menus()
    assert u.open_menus() == [] and not u.menus_active()
    u.open_menu(m.context, 10, 20)
    assert u.menu_popup_rect(m.context)[:2] == (10, 20)
    assert u.menu_target(m.context) is None


def test_shortcuts_and_text():
    u = ui.Ui(300, 200)
    u.platform = "other"
    assert u.platform == "other"
    inp = u.add_text_input(u.root, "")
    save = u.add_command("file.save")
    brush = u.add_command("tool.brush")
    anon = u.add_command()
    assert (save, brush, anon) == (1, 2, 3)
    assert u.command("tool.brush") == brush and u.command("nope") is None
    assert u.command_name(anon) is None and u.command_count() == 3
    u.bind_shortcut(save, "primary+s")
    u.bind_shortcut(brush, "b")
    with pytest.raises(ValueError, match="file.save"):
        u.bind_shortcut(brush, "ctrl+s")
    u.focus(inp)
    u.key(keys.K_b, True)
    u.type_text("b")
    assert u.key(keys.K_s, True, bk.KMOD_CTRL)
    assert u.text(inp) == "b"
    assert [e.command for e in events(u) if e.kind == "command"] == [save]
    u.clear_focus()
    assert u.key(keys.K_b, True)
    assert events(u)[0] == ui.UiEvent(u.root, "command", command=brush)
    assert u.shortcut_label("primary+shift+z") == "Ctrl+Shift+Z"
    u.platform = "mac"
    assert u.shortcut_label("primary+shift+z") == "Shift+Cmd+Z"
    assert u.shortcuts(save) == [("primary+s", None)]
    u.set_scope_name(inp, "field")
    assert u.scope_name(inp) == "field"
    u.bind_shortcut(brush, "f2", inp)
    text = u.shortcuts_text()
    assert text == "brightkiln shortcuts 1\nfile.save = primary+s\ntool.brush = b\n[field] tool.brush = f2\n"
    u.set_shortcuts_text("brightkiln shortcuts 1\nfile.save = f5\n")
    assert u.shortcuts(save) == [("f5", None)]
    with pytest.raises(ui.ShortcutParseError) as e:
        u.set_shortcuts_text("brightkiln shortcuts 1\n# x\nnope = f5\n")
    assert e.value.line == 3
    assert u.unbind_shortcut(save, "f5") and not u.unbind_shortcut(save, "f5")
    u.clear_shortcuts(brush)
    assert u.shortcuts(brush) == []
    u.set_command_check(brush, "radio", 4)
    assert u.command_check(brush) == ("radio", 4)
    u.set_command_enabled(brush, False)
    assert not u.command_enabled(brush)


def test_misuse_raises_cleanly():
    before = ui.live_handles()
    u = ui.Ui(100, 100)
    m = u.add_menu(u.root, "M")
    with pytest.raises(TypeError):
        u.add_command(5)
    with pytest.raises(TypeError):
        u.bind_shortcut("1", "f1")
    with pytest.raises(ValueError):
        u.bind_shortcut(1, "f1")  # no command 1 yet
    c = u.add_command("c")
    with pytest.raises(ValueError):
        u.bind_shortcut(c, "ctrl+nokey")
    with pytest.raises(ValueError):
        u.set_command_check(c, "sometimes")
    with pytest.raises(ValueError):
        u.platform = "amiga"
    with pytest.raises(ValueError):
        u.add_menu_item(u.root, "x")
    with pytest.raises(ui.NoSuchWidget):
        u.add_menu_item(999, "x")
    with pytest.raises(ValueError):
        u.set_context_menu(u.root, u.root)
    with pytest.raises(ValueError):
        u.open_menu(u.root, 0, 0)
    with pytest.raises(TypeError):
        u.open_menu(m, 0.5, 0)
    item = u.add_menu_item(m, "x")
    assert u.menu_item_command(item) == 2
    assert u.menu_icon(item) is None
    assert u.menu_row_rect(item) is None and u.menu_popup_rect(m) is None and u.menu_title_rect(m) is None
    big = "brightkiln shortcuts 1\n" + "c = f2\n" * 20000
    with pytest.raises(ui.ShortcutParseError):
        u.set_shortcuts_text(big)
    u.close()
    with pytest.raises(bk.BrightkilnError):
        u.menus_active()
    assert ui.live_handles() == before
