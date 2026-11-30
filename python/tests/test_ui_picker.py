"""brightkiln.ui colour picker and the images the UI owns (0.34 3b2b) through Python: the picker scene drawn from
Python matching the Rust golden images (scales 1, 1.5, 2; default and custom themes), fields, pointer and keys giving
the Rust colours and events, 8- and 16-bit codes exact through the fields, the colour dialog and recent colours, owned
images read back, and misuse."""
import gc
import os

import pytest

import brightkiln as bk
from brightkiln import keys, ui

ROOT_DIR = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
CUSTOM = (
    "brightkiln theme 1\n"
    "color_picker.normal.background = 238 234 224\ncolor_picker.normal.border = 120 100 70\n"
    "color_picker.normal.text = 255 230 120\ncolor_picker.padding = 8\nlabel.normal.text = 40 36 30\n"
    "dialog.normal.background = 250 248 240\ndialog_title.normal.background = 160 120 60\ndim = 250 240 220 64\n"
)
PRESETS = [(230, 60, 50, 255), (240, 170, 40, 255), (60, 170, 90, 255), (50, 120, 220, 255), (150, 80, 200, 128),
           (20, 20, 20, 255)]
RECENT = [(65535, 0, 32768, 65535), (0x1234, 0x5678, 0x9abc, 0xdef0), (0, 0, 0, 0)]


class Scene:
    """tests/support/ui_picker_scene.rs, from Python."""

    def __init__(self, w, h, scale):
        u = self.ui = ui.Ui(w, h)
        u.scale = scale
        u.platform = "other"
        self.row = u.add_row(u.root)
        u.set_size(self.row, ui.Size.fill(1), ui.Size.fill(1))
        u.set_gap(self.row, 12)
        u.set_align(self.row, "start")
        self.picker = u.add_color_picker(self.row, (65535, 32768, 0, 49152), 16)
        u.set_color_picker_swatches(self.picker, PRESETS)
        self.button = u.add_button(self.row, "Pick...")
        u.set_recent_colors(RECENT)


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


def press(u, key, mods=0):
    used = u.key(key, True, mods)
    u.key(key, False, mods)
    return used


def type_into(u, field, text):
    u.focus(field)
    press(u, keys.K_a, bk.KMOD_CTRL)
    u.type_text(text)
    press(u, keys.K_RETURN)


def events(u):
    out = []
    while (e := u.poll()) is not None:
        out.append(e)
    return out


def golden_shot(scale, theme):
    w, h = int(460 * scale), int(560 * scale)
    m = Scene(w, h, scale)
    if theme:
        m.ui.theme = theme
    m.ui.focus(m.ui.color_picker_part(m.picker, "hue"))
    a = shot(m.ui)
    d = m.ui.color_dialog("Fill colour", (40, 120, 200, 200), 8)
    m.ui.set_color_picker_swatches(m.ui.dialog_color_picker(d), PRESETS[:3])
    b = shot(m.ui)
    out = bk.Surface((w * 2, h))
    out.blit(a, (0, 0))
    out.blit(b, (w, 0))
    return out


@pytest.mark.parametrize("scale,tag", [(1.0, "1"), (1.5, "1_5"), (2.0, "2")])
@pytest.mark.parametrize("custom", [False, True])
def test_pickers_from_python_match_the_rust_golden_images(scale, tag, custom):
    theme = ui.Theme.from_text(CUSTOM) if custom else None
    name = f"ui_picker_{'custom_' if custom else ''}{tag}.png"
    got = golden_shot(scale, theme)
    want = bk.image.load(os.path.join(ROOT_DIR, "tests", "golden", name))
    assert got.get_size() == want.get_size()
    assert max(abs(x - y) for x, y in zip(got.to_bytes(), want.to_bytes())) <= 4


def test_fields_pointer_and_keys():
    m = Scene(700, 420, 1.0)
    u, p = m.ui, m.picker
    assert u.kind(p) == "color_picker" and u.color_picker_depth(p) == 16
    assert u.color_picker_value(p) == (65535, 32768, 0, 49152)
    assert u.text(u.color_picker_part(p, "hex")) == "#ffff80000000c000"
    assert u.text(u.color_picker_part(p, "hue_field")) == "30.0005"
    type_into(u, u.color_picker_part(p, "green"), "0")
    type_into(u, u.color_picker_part(p, "hue_field"), "240")
    type_into(u, u.color_picker_part(p, "value"), "50%")
    assert u.color_picker_value(p) == (0, 0, 32768, 49152)
    type_into(u, u.color_picker_part(p, "red"), "70000")         # does not read: goes back
    assert u.text(u.color_picker_part(p, "red")) == "0"
    assert events(u) == [ui.UiEvent(p, "changed")] * 3
    u.set_color_picker_depth(p, 8)
    u.layout()
    sq = u.rect(u.color_picker_part(p, "square"))
    click(u, (sq[0], sq[1] + sq[3] - 1))
    assert u.color_picker_value(p) == (0, 0, 0, 191)
    hue = u.color_picker_part(p, "hue")
    u.focus(hue)
    h0 = u.color_picker_hsv(p)[0]
    press(u, keys.K_DOWN, bk.KMOD_SHIFT)
    assert u.color_picker_hsv(p)[0] == h0 + 10
    u.set_color_picker_float(p, (1.0, 0.5, 0.0, 1.0))
    assert u.color_picker_value(p) == (255, 128, 0, 255)
    assert u.color_picker_float(p) == (1.0, 128 / 255, 0.0, 1.0) or u.color_picker_float(p)[1] == pytest.approx(
        128 / 255)
    swatches = u.children(u.parent(u.color_picker_part(p, "new")))
    assert len(swatches) == 3


def test_codes_round_trip_through_the_fields():
    u = ui.Ui(600, 400)
    for depth, top in ((8, 255), (16, 65535)):
        a = u.add_color_picker(u.root, (0, 0, 0, 0), depth)
        b = u.add_color_picker(u.root, (0, 0, 0, 0), depth)
        for i in range(60):
            c = ((i * 7919) % (top + 1), (i * 104729) % (top + 1), (i * 1299709) % (top + 1), top)
            u.set_color_picker_value(a, c)
            u.set_color_picker_value(b, (i % (top + 1), 0, 7, top))
            for part in ("hue_field", "saturation", "value"):
                type_into(u, u.color_picker_part(b, part), u.text(u.color_picker_part(a, part)))
            assert u.color_picker_value(b) == c
            u.set_color_picker_value(b, (0, 0, 0, 0))
            type_into(u, u.color_picker_part(b, "hex"), u.text(u.color_picker_part(a, "hex")))
            assert u.color_picker_value(b) == c
    assert ui.parse_color("#ff8000", 16) == (65535, 32896, 0, 65535)
    assert ui.parse_color("ffff800000007fff", 8) == (255, 128, 0, 127)
    with pytest.raises(ValueError):
        ui.parse_color("#ff80")


def test_colour_dialog_recent_colours_and_owned_images():
    m = Scene(700, 480, 1.0)
    u = m.ui
    u.set_recent_colors([])
    u.focus(m.button)
    d = u.color_dialog("Fill", (10, 20, 30, 255), 8)
    p = u.dialog_color_picker(d)
    assert u.dialog_color_picker(m.button) is None
    type_into(u, u.color_picker_part(p, "hex"), "#336699")
    ev = events(u)
    assert ev[-1] == ui.UiEvent(d, "dialog_closed", result=1)
    assert u.color_picker_value(p) == (0x33, 0x66, 0x99, 255)
    assert u.recent_colors() == [(0x3333, 0x6666, 0x9999, 65535)]
    assert u.focused == m.button
    u.add_recent_color((1, 2, 3, 4))
    assert u.recent_colors()[0] == (1, 2, 3, 4)
    assert u.recent_colors_text().startswith("#0001000200030004\n")
    u.set_recent_colors_text("#ff0000\n")
    assert u.recent_colors() == [(65535, 0, 0, 65535)]
    with pytest.raises(ValueError):
        u.set_recent_colors_text("nope")
    u.draw_list()
    first = 0x80000000
    assert u.image_owner(first) == m.picker
    assert u.image_size(first) == (160, 160)
    px = u.image_pixels(first)
    assert px.get_size() == (160, 160)
    assert u.owned_image_count() >= 10
    with pytest.raises(ValueError):
        u.update_image(first, px)
    u.remove(m.picker)
    assert u.image_owner(first) is None


def test_misuse_raises_cleanly():
    gc.collect()  # handles of earlier tests' Ui objects go now, not in the middle of this test
    before = ui.live_handles()
    u = ui.Ui(200, 150)
    with pytest.raises(ValueError):
        u.add_color_picker(u.root, (256, 0, 0, 0), 8)
    with pytest.raises(ValueError):
        u.add_color_picker(u.root, (0, 0, 0, 0), 12)
    with pytest.raises(TypeError):
        u.add_color_picker(u.root, (0, 0, 0), 8)
    with pytest.raises(TypeError):
        u.add_color_picker(u.root, (0, 0, 0, 1.5), 8)
    p = u.add_color_picker(u.root)
    with pytest.raises(ValueError):
        u.set_color_picker_float(p, (float("nan"), 0, 0, 1))
    with pytest.raises(ValueError):
        u.color_picker_part(p, "wheel")
    with pytest.raises(ValueError):
        u.set_color_picker_swatches(p, [(0, 0, 0)] * 17)
    with pytest.raises(ValueError):
        u.set_recent_colors([(0, 0, 0, 0)] * 17)
    with pytest.raises(ValueError):
        u.color_picker_value(u.root)
    with pytest.raises(ValueError):
        u.remove(u.color_picker_part(p, "square"))
    with pytest.raises(ValueError):
        u.image_size(0x8fffffff)
    u.close()
    assert ui.live_handles() == before
