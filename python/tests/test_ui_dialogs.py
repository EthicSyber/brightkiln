"""brightkiln.ui modal dialogs (0.34 3b2a) through Python: the dialog scene drawn from Python matching the Rust golden
images (scales 1, 1.5, 2; default and custom themes), keyboard and pointer sequences giving the Rust events (focus
inside and given back, Enter and Escape, the pointer outside taken, stacked and holding dialogs, shortcuts and context
menus inside), the built-in dialogs, and misuse."""
import gc
import os

import pytest

import brightkiln as bk
from brightkiln import keys, ui

ROOT_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
CUSTOM = (
    "brightkiln theme 1\n"
    "dialog.normal.background = 250 248 240\ndialog.normal.border = 140 120 90\ndialog.normal.text = 30 30 30\n"
    "dialog.padding = 16 10\ndialog.border_width = 3\n"
    "dialog_title.normal.background = 160 120 60\ndialog_title.normal.text = 255 255 255\n"
    "dialog_title.padding = 8 4\ndialog_title.text_px = 14\n"
    "label.normal.text = 40 36 30\ncheckbox.normal.text = 40 36 30\ncheckbox.normal.background = 230 226 214\n"
    "dim = 250 240 220 64\n"
)


class Scene:
    """tests/support/ui_dialog_scene.rs, from Python."""

    def __init__(self, w, h, scale):
        u = self.ui = ui.Ui(w, h)
        u.scale = scale
        u.platform = "other"
        col = u.add_column(u.root)
        u.set_size(col, ui.Size.fill(1), ui.Size.fill(1))
        self.bar = u.add_menu_bar(col)
        u.set_size(self.bar, ui.Size.fill(1), ui.FIT)
        self.save = u.add_command("file.save")
        self.defaults = u.add_command("dialog.defaults")
        self.file = u.add_menu(self.bar, "&File")
        u.add_menu_item(self.file, "&Save", self.save)
        row = u.add_row(col)
        self.save_button = u.add_button(row, "Save")
        self.name = u.add_text_input(row, "untitled")
        self.list = u.add_scroll(col)
        u.set_size(self.list, ui.Size.fill(1), ui.Size.fill(1))
        for i in range(40):
            u.add_label(self.list, f"Line {i}")
        self.dialog = u.add_dialog("Settings")
        self.body = u.dialog_body(self.dialog)
        u.add_label(self.body, "Name of the layer:")
        self.field = u.add_text_input(self.body, "Layer 1")
        self.check = u.add_checkbox(self.body, "Visible", True)
        self.ok = u.add_dialog_button(self.dialog, "OK", 1)
        self.cancel = u.add_dialog_button(self.dialog, "Cancel", 2)
        u.set_dialog_default(self.dialog, self.ok)
        u.set_dialog_cancel(self.dialog, 2)
        self.field_menu = u.add_menu(self.body, "Field")
        u.add_menu_item(self.field_menu, "&Defaults", self.defaults)
        u.set_context_menu(self.field, self.field_menu)
        u.bind_shortcut(self.save, "primary+s")
        u.bind_shortcut(self.defaults, "primary+d", self.dialog)


def shot(u):
    s = bk.Surface(u.viewport)
    s.fill((16, 18, 26))
    u.draw(s)
    return s


def centre(r):
    return (r[0] + r[2] // 2, r[1] + r[3] // 2)


def click(u, p):
    u.pointer_moved(p)
    a = u.pointer_button(1, True, p)
    b = u.pointer_button(1, False, p)
    return a and b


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
    w, h = int(340 * scale), int(270 * scale)

    def make():
        m = Scene(w, h, scale)
        if theme:
            m.ui.theme = theme
        m.ui.open_dialog(m.dialog)
        return m

    m = make()
    m.ui.question_dialog("Reset", "Reset everything?", "yes_no")
    a = shot(m.ui)
    m = make()
    m.ui.focus(m.ok)
    m.ui.pointer_moved(centre(m.ui.rect(m.cancel)))
    b = shot(m.ui)
    out = bk.Surface((w * 2, h))
    out.blit(a, (0, 0))
    out.blit(b, (w, 0))
    return out


@pytest.mark.parametrize("scale,tag", [(1.0, "1"), (1.5, "1_5"), (2.0, "2")])
@pytest.mark.parametrize("custom", [False, True])
def test_dialogs_from_python_match_the_rust_golden_images(scale, tag, custom):
    theme = ui.Theme.from_text(CUSTOM) if custom else None
    name = f"ui_dialogs_{'custom_' if custom else ''}{tag}.png"
    got = golden_shot(scale, theme)
    want = bk.image.load(os.path.join(ROOT_DIR, "tests", "golden", name))
    assert got.get_size() == want.get_size()
    assert max(abs(x - y) for x, y in zip(got.to_bytes(), want.to_bytes())) <= 4


def test_focus_enter_and_escape():
    m = Scene(640, 400, 1.0)
    u = m.ui
    u.focus(m.name)
    u.open_dialog(m.dialog)
    assert u.dialogs() == [m.dialog] and u.is_dialog_open(m.dialog)
    assert u.focused == m.field
    for want in (m.check, m.ok, m.cancel, m.field):
        assert press(u, keys.K_TAB)
        assert u.focused == want
    with pytest.raises(ValueError):
        u.focus(m.save_button)
    assert press(u, keys.K_RETURN)
    assert events(u) == [ui.UiEvent(m.field, "submitted"), ui.UiEvent(m.ok, "clicked"),
                         ui.UiEvent(m.dialog, "dialog_closed", result=1)]
    assert u.focused == m.name and u.dialogs() == []
    u.open_dialog(m.dialog)
    assert press(u, keys.K_ESCAPE)
    assert events(u) == [ui.UiEvent(m.dialog, "dialog_closed", result=2)]


def test_pointer_outside_is_taken_and_buttons_answer():
    m = Scene(640, 400, 1.0)
    u = m.ui
    u.layout()
    save = centre(u.rect(m.save_button))
    u.open_dialog(m.dialog)
    assert click(u, save)
    assert not u.clicked(m.save_button)
    assert click(u, centre(u.menu_title_rect(m.file)))
    assert u.open_menus() == []
    assert events(u) == []
    assert click(u, centre(u.rect(m.cancel)))
    assert events(u) == [ui.UiEvent(m.cancel, "clicked"), ui.UiEvent(m.dialog, "dialog_closed", result=2)]
    assert click(u, save) and u.clicked(m.save_button)


def test_stacked_holding_and_built_in_dialogs():
    m = Scene(640, 400, 1.0)
    u = m.ui
    u.focus(m.save_button)
    u.open_dialog(m.dialog)
    u.focus(m.check)
    q = u.question_dialog("Reset", "Reset every setting?\nThis cannot be undone.", "yes_no")
    assert u.dialogs() == [m.dialog, q]
    assert u.focused == u.dialog_default(q)
    assert u.text(u.dialog_default(q)) == "Yes"
    assert len(u.children(u.dialog_body(q))) == 2
    press(u, keys.K_ESCAPE)
    assert events(u) == [ui.UiEvent(q, "dialog_closed", result=ui.ANSWER_NO)]
    assert not u.contains(q) and u.focused == m.check
    u.set_dialog_hold(m.dialog, True)
    assert u.dialog_hold(m.dialog)
    press(u, keys.K_ESCAPE)
    assert events(u) == [ui.UiEvent(m.dialog, "dialog_response", result=2)]
    u.close_dialog(m.dialog, 5)
    assert events(u) == [ui.UiEvent(m.dialog, "dialog_closed", result=5)]
    assert u.focused == m.save_button
    msg = u.message_dialog("Done", "Saved.")
    press(u, keys.K_RETURN)
    assert events(u)[-1] == ui.UiEvent(msg, "dialog_closed", result=ui.ANSWER_OK)
    for buttons, labels in [("ok", ["OK"]), ("ok_cancel", ["OK", "Cancel"]), ("yes_no", ["Yes", "No"]),
                            ("yes_no_cancel", ["Yes", "No", "Cancel"])]:
        d = u.question_dialog("Q", "?", buttons)
        assert [u.text(b) for b in u.children(u.dialog_button_row(d))] == labels
        assert [u.dialog_button_result(b) for b in u.children(u.dialog_button_row(d))] == [
            {"OK": ui.ANSWER_OK, "Cancel": ui.ANSWER_CANCEL, "Yes": ui.ANSWER_YES, "No": ui.ANSWER_NO}[t]
            for t in labels]
        u.close_dialog(d, 0)
    assert u.dialogs() == []


def test_shortcuts_and_context_menus_inside():
    m = Scene(640, 400, 1.0)
    u = m.ui
    u.open_dialog(m.dialog)
    u.focus(m.check)
    press(u, keys.K_s, bk.KMOD_CTRL)
    press(u, keys.K_d, bk.KMOD_CTRL)
    assert events(u) == [ui.UiEvent(m.check, "command", command=m.defaults)]
    assert u.pointer_button(3, True, centre(u.rect(m.field)))
    assert u.open_menus() == [m.field_menu] and u.menu_target(m.field_menu) == m.field
    press(u, keys.K_ESCAPE)
    assert u.open_menus() == [] and u.dialogs() == [m.dialog]


def test_theme_and_dialog_settings():
    t = ui.Theme()
    assert t.dim == (0, 0, 0, 102)
    assert t.dialog.padding.left == 12
    assert "\ndim = 0 0 0 102\n" in t.to_text()
    c = ui.Theme.from_text(CUSTOM)
    assert c.dim == (250, 240, 220, 64) and c.dialog.border_width == 3
    u = ui.Ui(300, 200)
    u.theme = c
    assert u.theme.dim == (250, 240, 220, 64)
    d = u.add_dialog("T")
    assert u.kind(d) == "dialog" and u.text(d) == "T"
    assert u.dialog_default(d) is None and u.dialog_cancel(d) is None and not u.dialog_hold(d)
    b = u.add_dialog_button(d, "Go", 2**32 - 1)
    assert u.dialog_button_result(b) == 2**32 - 1
    u.set_dialog_cancel(d, 0)
    assert u.dialog_cancel(d) == 0
    u.set_dialog_cancel(d, None)
    assert u.dialog_cancel(d) is None


def test_misuse_raises_cleanly():
    gc.collect()  # handles of earlier tests' Ui objects go now, not in the middle of this test
    before = ui.live_handles()
    u = ui.Ui(200, 150)
    d = u.add_dialog("x")
    with pytest.raises(TypeError):
        u.add_dialog(5)
    with pytest.raises(ValueError):
        u.add_dialog_button(d, "x", -1)
    with pytest.raises(ValueError):
        u.add_dialog_button(d, "x", 2**32)
    with pytest.raises(TypeError):
        u.add_dialog_button(d, "x", 1.5)
    with pytest.raises(ValueError):
        u.add_dialog_button(u.root, "x", 1)
    with pytest.raises(ValueError):
        u.dialog_body(u.root)
    with pytest.raises(ui.NoSuchWidget):
        u.open_dialog(999)
    with pytest.raises(ValueError):
        u.close_dialog(d, 1)
    with pytest.raises(ValueError):
        u.question_dialog("x", "y", "maybe")
    with pytest.raises(ValueError):
        u.set_dialog_default(d, u.root)
    with pytest.raises(ValueError):
        u.remove(u.dialog_body(d))
    u.open_dialog(d)
    u.remove(d)
    assert u.dialogs() == [] and events(u) == []
    q = u.question_dialog("W" * 100000, "x\n" * 1000, "ok")
    u.draw_list()
    u.close_dialog(q, 0)
    u.close()
    with pytest.raises(bk.BrightkilnError):
        u.dialogs()
    assert ui.live_handles() == before
