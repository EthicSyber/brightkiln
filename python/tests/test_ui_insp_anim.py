"""brightkiln.ui property inspectors and animation through Python: sources build editors and get edits, errors in
callbacks are raised after the call, sources are released, animations move only with `Ui.step` (one step of 2 dt
equals two of dt, a Hypothesis property) and end with events."""
from hypothesis import given, settings
from hypothesis import strategies as st

from brightkiln import keys, ui


class Obj(ui.PropertySource):
    """A group, a slider, a bool, a text, a choice, a colour, a vector and a refused bool (key 8)."""

    def __init__(self):
        self.props = [
            ui.Property(1, "Transform", ui.PropValue.group()),
            ui.Property(2, "Speed", ui.PropValue.number(2.5, 0, 10, 0.5), depth=1),
            ui.Property(3, "Visible", ui.PropValue.bool(True)),
            ui.Property(4, "Name", ui.PropValue.text("hero")),
            ui.Property(5, "Mode", ui.PropValue.choice(0, ["walk", "run"])),
            ui.Property(6, "Tint", ui.PropValue.color((10, 20, 30))),
            ui.Property(7, "Position", ui.PropValue.vector((1, 2, 3))),
            ui.Property(8, "Locked", ui.PropValue.bool(False)),
        ]
        self.edits = []

    def count(self):
        return len(self.props)

    def property(self, index):
        return self.props[index]

    def set(self, key, value):
        self.edits.append((key, value))
        if key == 8:
            return False
        p = next(p for p in self.props if p.key == key)
        if value.kind == "choice":
            value = ui.PropValue.choice(value.value, p.value.options)
        p.value = value
        return True


def events(u):
    out = []
    while (e := u.poll()) is not None:
        out.append(e)
    return out


def click(u, widget):
    x, y, _, _ = u.rect(widget)
    u.pointer_button(1, True, (x + 3, y + 3))
    u.pointer_button(1, False, (x + 3, y + 3))


def inspector(source):
    u = ui.Ui(320, 400)
    insp = u.add_inspector(u.root)
    u.set_size(insp, ui.Size.fill(1), ui.Size.fill(1))
    u.set_inspector_source(insp, source)
    u.layout()
    return u, insp


def test_inspector_edits_go_to_the_source():
    obj = Obj()
    u, insp = inspector(obj)
    assert u.kind(insp) == "inspector"
    click(u, u.inspector_widget(insp, 3))
    click(u, u.inspector_widget(insp, 5))
    click(u, u.inspector_widget(insp, 8))
    click(u, u.inspector_widget(insp, 4))
    u.type_text("!")
    u.key(keys.K_RETURN, True)
    edited = [e.key for e in events(u) if e.kind == "edited"]
    assert edited == [3, 5, 4]
    assert [k for k, _ in obj.edits] == [3, 5, 8, 4]
    assert obj.edits[0][1] == ui.PropValue("bool", False)
    assert obj.edits[1][1].kind == "choice" and obj.edits[1][1].value == 1
    assert obj.props[3].value.kind == "text" and "!" in obj.props[3].value.value
    assert ui.UiEvent(insp, "edited", key=3) == ui.UiEvent(insp, "edited", key=3)
    u.close()


def test_inspector_calls():
    u, insp = inspector(Obj())
    assert u.inspector_expanded(insp, 1) is True
    assert u.inspector_expanded(insp, 3) is None
    u.set_inspector_expanded(insp, 1, False)
    assert u.inspector_expanded(insp, 1) is False
    assert u.inspector_widget(insp, 2) is None  # under the collapsed group
    assert u.inspector_widget(insp, 99) is None
    assert u.inspector_name_width(insp) == 120
    u.set_inspector_name_width(insp, 90)
    assert u.inspector_name_width(insp) == 90
    u.inspector_refresh(insp)
    for bad in (lambda: u.set_inspector_expanded(insp, 3, True), lambda: u.inspector_refresh(u.root),
                lambda: u.set_inspector_name_width(insp, float("nan"))):
        try:
            bad()
            raise AssertionError("no error")
        except ValueError:
            pass
    try:
        u.set_inspector_source(insp, object())
        raise AssertionError("no error")
    except TypeError:
        pass
    u.close()


def test_prop_values_check_their_arguments():
    assert ui.PropValue.vector([1, 2]).value == (1.0, 2.0)
    assert ui.PropValue.color((1, 2, 3)).value == (1, 2, 3, 255)
    for bad, err in ((lambda: ui.PropValue.vector([1]), ValueError), (lambda: ui.PropValue.text(3), TypeError),
                     (lambda: ui.PropValue("nope"), ValueError), (lambda: ui.PropValue.choice(-1, []), ValueError),
                     (lambda: ui.PropValue.number("x"), TypeError)):
        try:
            bad()
            raise AssertionError("no error")
        except err:
            pass


class Broken(ui.PropertySource):
    def __init__(self, what):
        self.what = what

    def count(self):
        return 1

    def property(self, index):
        if self.what == "raise":
            raise KeyError("boom")
        if self.what == "type":
            return "not a property"
        return ui.Property(1, "x", ui.PropValue.number(1), depth=300)


def test_source_errors_are_raised_after_the_call():
    u = ui.Ui(200, 200)
    insp = u.add_inspector(u.root)
    for what, err in (("raise", KeyError), ("type", TypeError), ("depth", ValueError)):
        try:
            u.set_inspector_source(insp, Broken(what))
            raise AssertionError("no error")
        except err:
            pass
    u.close()


def test_sources_are_released():
    from brightkiln import ui as m

    def kept(obj):
        return any(v is obj for v in m._keep.values())

    u = ui.Ui(200, 200)
    insp = u.add_inspector(u.root)
    first, second = Obj(), Obj()
    u.set_inspector_source(insp, first)
    assert kept(first)
    u.set_inspector_source(insp, second)
    assert not kept(first) and kept(second)
    u.set_inspector_source(insp, None)
    assert not kept(second)
    u.set_inspector_source(insp, first)
    u.remove(insp)
    assert not kept(first)
    u.close()


def scene():
    u = ui.Ui(300, 200)
    col = u.add_column(u.root)
    button = u.add_button(col, "Go")
    slider = u.add_slider(col, 0, 10, 2)
    return u, button, slider


def test_animation():
    u, button, slider = scene()
    a = u.animate(button, ui.Anim.offset(12, -4, 0.5).ease("linear"))
    b = u.animate(slider, ui.Anim.value(8, 1).ease("linear").delay(0.5))
    assert (a, b) == (1, 2)
    assert u.animating(button)
    u.step(0.25)
    assert u.anim_value(button, "offset") == (6.0, -2.0, 0.0, 0.0)
    assert u.anim_value(slider, "value") == (2.0, 0.0, 0.0, 0.0)
    assert u.anim_value(button, "scroll") is None
    u.step(0.25)
    assert events(u) == [ui.UiEvent(button, "anim_done", anim=a)]
    u.cancel_anim(slider, "value")
    assert not u.animating(slider)
    u.animate(slider, ui.Anim.value(8, 1))
    u.finish_anims(slider)
    assert [(e.kind, e.anim) for e in events(u)] == [("anim_done", 3)]
    assert u.anim_value(slider, "value") == (8.0, 0.0, 0.0, 0.0)
    for bad, err in ((lambda: u.animate(button, ui.Anim.opacity(2, 1)), ValueError),
                     (lambda: u.animate(button, ui.Anim.value(1, 1)), ValueError),
                     (lambda: u.animate(button, "offset"), TypeError),
                     (lambda: ui.Anim.offset(0, 0, 1).ease("wobbly"), ValueError),
                     (lambda: ui.Anim("size", (1, 2, 3, 4, 5), 1), ValueError),
                     (lambda: u.cancel_anim(button, "spin"), ValueError)):
        try:
            bad()
            raise AssertionError("no error")
        except err:
            pass
    tint = ui.Anim.tint((255, 0, 0), 0.2).delay(0.1)
    assert (tint.to, tint.start_delay, tint.easing) == ((255.0, 0.0, 0.0, 255.0), 0.1, "out_quad")
    u.close()


def test_imm_animate_starts_once():
    u = ui.Ui(200, 100)
    panel = u.add_column(u.root)
    for _ in range(3):
        with u.imm(panel) as im:
            im.button("Play")
            im.animate(ui.Anim.offset(0, 8, 0.2))
            play = im.last
        u.draw_list()
        u.step(0.1)
    assert u.anim_value(play, "offset") == (0.0, 8.0, 0.0, 0.0)
    assert [e.kind for e in events(u)].count("anim_done") == 1
    u.close()


def test_theme_transitions():
    t = ui.Theme()
    assert (t.hover_fade, t.tab_slide, t.float_fade) == (0, 0, 0)
    t.hover_fade = 0.25
    assert "hover_fade = 0.25" in t.to_text()
    assert ui.Theme.from_text(t.to_text()) == t
    u = ui.Ui(100, 100)
    u.theme = t
    t.float_fade = -1
    try:
        u.theme = t
        raise AssertionError("no error")
    except ValueError:
        pass
    u.close()


@settings(max_examples=40, deadline=None)
@given(st.sampled_from(ui.ANIM_PROPS[:4]), st.lists(st.integers(0, 200), min_size=4, max_size=4),
       st.integers(0, 64), st.integers(0, 16), st.sampled_from(ui.EASES), st.integers(1, 32))
def test_one_step_of_2dt_equals_two_of_dt(prop, to, duration, delay, ease, dt):
    to = [v / 200 for v in to] if prop == "opacity" else to
    anim = ui.Anim(prop, to, duration / 64).delay(delay / 64).ease(ease)
    values = []
    for steps in ((2 * dt / 64,), (dt / 64, dt / 64)):
        u, button, _ = scene()
        u.animate(button, anim)
        for s in steps:
            u.step(s)
        values.append((u.anim_value(button, prop), u.animating(button), [e.kind for e in events(u)]))
        u.close()
    assert values[0] == values[1]
