"""The tool controller from Python (0.34): `imaging.Tools` driving a `Document`'s history and a `View` (selections,
the brush with a pen, the eraser end, the eyedropper, the paint bucket, a gradient with an end dragged, text, a free
transform and a crop, keys, commands, options and presets), its `ToolEvent`s, the view's rotation, flip and overlay,
hostile values and closed handles. The same session from Rust and C is checked against Rust in
`tests/ffi_imaging_doc_tools.rs`, and the three languages' demos byte for byte in `test_editor_lab.py`."""
import gc

import pytest

from brightkiln import imaging, text, ui
from brightkiln.data import DataError
from brightkiln.imaging import Document, ImagingError, ToolEvent, Tools, View


def picture(w, h):
    px = bytearray()
    for y in range(h):
        for x in range(w):
            px += bytes(((x * 7 + y * 3) % 256, ((x * 13) ^ (y * 5)) % 256, (y * 11 + 40) % 256, 255))
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(px))


def solid(w, h, c):
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(c) * (w * h))


def setup(zoom=2.0, rotation=0.0, flipped=False):
    doc = Document.new(96, 72)
    back = doc.add_pixels(solid(96, 72, (150, 150, 140, 255)), name="back")
    card = doc.add_pixels(picture(40, 30), name="card", x=20, y=16)
    doc.history_on()
    view = View(300, 240)
    view.fit(doc)
    view.set_zoom(zoom)
    view.rotation = rotation
    view.flipped = flipped
    tools = Tools(platform="other")
    return doc, view, tools, back, card


def at(view, x, y):
    return view.to_screen(x, y)


def drag(tools, doc, view, a, b, mods=0, t=0.0):
    p = at(view, *a)
    tools.press(doc, view, p[0], p[1], t, mods)
    for k in range(1, 5):
        f = k / 4
        q = at(view, a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f)
        tools.move(doc, view, (q[0], q[1], t + k * 0.1), mods=mods)
    q = at(view, *b)
    tools.release(doc, view, q[0], q[1], t + 0.5, mods)


def steps(tools):
    return [e.text for e in tools.events() if e.kind == "step_made"]


def test_a_marquee_selects_in_one_step():
    for look in [(2.0, 0.0, False), (3.0, 30.0, False), (1.5, 90.0, True)]:
        doc, view, tools, _back, _card = setup(*look)
        tools.set_tool(doc, view, "marquee")
        drag(tools, doc, view, (10, 10), (50, 40))
        assert steps(tools) == ["select rectangle"]
        assert doc.selection_bounds == (10, 10, 40, 30)
        assert tools.tool == "marquee" and not tools.busy


def test_the_brush_with_a_pen_and_the_eraser_end():
    doc, view, tools, back, _card = setup()
    tools.layer = back
    tools.configure(brush_smoothing=0, brush_curves=False, pen_pressure="0 0, 0.5 0.25, 1 1")
    tools.set_tool(doc, view, "brush")
    before = doc.copy()
    p = at(view, 10, 50)
    tools.press(doc, view, p[0], p[1], 1.0, device="pen", pressure=0.5)
    q = at(view, 60, 50)
    r = at(view, 80, 60)
    tools.move(doc, view, [(q[0], q[1], 1.1, 1.0), (r[0], r[1], 1.2, 0.8)], device="pen")
    tools.release(doc, view, r[0], r[1], 1.3)
    assert steps(tools) == ["brush"]
    pts = tools.last_stroke
    assert len(pts) == 3 and abs(pts[0][2] - 0.25) < 1e-6 and pts[1][2] == 1.0
    # the same points through the document's own stroke give the same pixels
    again = before.copy()
    again.history_on()
    again.stroke(back.id, pts, size=20, size_pressure=1)
    assert again == doc
    # the eraser end
    tools.press(doc, view, p[0], p[1], 2.0, device="eraser")
    tools.release(doc, view, q[0], q[1], 2.1)
    ev = tools.events()
    assert ToolEvent("tool_changed", tool="eraser", temporary=True) in ev
    assert [e.text for e in ev if e.kind == "step_made"] == ["eraser"]
    assert tools.active_tool == "eraser"
    tools.move(doc, view, (5.0, 5.0, 3.0), buttons=0, device="pen")
    assert tools.active_tool == "brush"
    doc.undo()
    doc.undo()
    assert doc == before


def test_the_eyedropper_colours_and_number_keys():
    doc, view, tools, _back, card = setup()
    tools.set_tool(doc, view, "eyedropper")
    p = at(view, 30.5, 25.5)
    tools.press(doc, view, p[0], p[1], 1.0)
    tools.release(doc, view, p[0], p[1], 1.1)
    c = doc.pick(30, 25)
    want = tuple(round(v * 255) for v in c)
    picked = [e for e in tools.events() if e.kind == "color_picked"]
    assert picked == [ToolEvent("color_picked", color=want, background=False)]
    assert tuple(round(v * 255) for v in tools.foreground) == want
    assert tools.run_command(doc, view, "color.swap")
    assert tuple(round(v * 255) for v in tools.background) == want
    assert tools.run_command(doc, view, "color.reset")
    assert tools.foreground == (0.0, 0.0, 0.0, 1.0) and tools.background == (1.0, 1.0, 1.0, 1.0)
    tools.foreground = (0.25, 0.5, 2.0, 1.0)
    assert tools.foreground == (0.25, 0.5, 1.0, 1.0)
    tools.set_tool(doc, view, "brush")
    tools.key(doc, view, 52, time=10.0)  # 4
    tools.key(doc, view, 53, time=10.2)  # 5, quickly: 45%
    opacity = [line for line in tools.options.splitlines() if line.startswith("brush.opacity = ")]
    assert opacity and abs(float(opacity[0].split("=")[1]) - 0.45) < 1e-6
    assert not tools.run_command(doc, view, "no.such")


def test_fill_gradient_and_text():
    doc, view, tools, back, _card = setup()
    tools.layer = back
    tools.set_tool(doc, view, "fill")
    p = at(view, 90.5, 5.5)
    tools.press(doc, view, p[0], p[1], 1.0)
    tools.release(doc, view, p[0], p[1], 1.1)
    assert steps(tools) == ["fill"]
    tools.set_tool(doc, view, "gradient")
    drag(tools, doc, view, (5, 68), (60, 68), t=2.0)
    assert tools.busy and steps(tools) == []
    (a, b) = tools.gradient_ends
    drag(tools, doc, view, b, (90, 60), t=3.0)
    assert abs(tools.gradient_ends[1][0] - 90) < 1e-6
    tools.key(doc, view, 13)  # Enter
    assert not tools.busy and steps(tools) == ["gradient"]
    tools.set_tool(doc, view, "text")
    p = at(view, 50, 5)
    tools.press(doc, view, p[0], p[1], 4.0)
    tools.release(doc, view, p[0], p[1], 4.1)
    wanted = [e for e in tools.events() if e.kind == "text_wanted"]
    assert len(wanted) == 1 and wanted[0].layer is None and abs(wanted[0].at[0] - 50) < 1e-6
    tools.set_text(doc, view, "Hi")
    assert steps(tools) == ["add text"]
    lid = tools.layer
    assert doc.text(lid) == "Hi"
    with pytest.raises(ImagingError):
        tools.set_text(doc, view, "bad\x07")
    tools.set_text(doc, view, "Hello")
    assert doc.text(lid) == "Hello"
    # styled text (0.36): the layer's own taken, given back with a span
    rich = tools.wanted_rich_text(doc)
    assert rich.text == "Hello" and rich.spans == []
    rich.push_span(1, 3, text.Style(font_weight=700), tag=5)
    tools.set_rich_text(doc, view, rich)
    back = tools.wanted_rich_text(doc)
    assert back.spans == rich.spans and back.root == rich.root
    tools.set_rich_text(doc, view, back)  # the same again: no step
    assert steps(tools) == ["edit text", "edit text"]


def test_styled_text_for_a_new_layer():
    doc, view, tools, _back, _card = setup()
    assert tools.wanted_rich_text(doc) is None
    with pytest.raises(ImagingError):
        tools.set_rich_text(doc, view, text.RichText("x"))
    with pytest.raises(TypeError):
        tools.set_rich_text(doc, view, "x")
    with pytest.raises(TypeError):
        tools.wanted_rich_text(view)
    tools.configure(text_size=20, text_bold=True)
    tools.set_tool(doc, view, "text")
    p = at(view, 50, 5)
    tools.press(doc, view, p[0], p[1], 4.0)
    tools.release(doc, view, p[0], p[1], 4.1)
    rich = tools.wanted_rich_text(doc)
    assert rich.text == "" and rich.root.font_size == "20px" and rich.root.font_weight == "700"
    rich = text.RichText("ä kiln", rich.root)
    rich.push_span(2, 6, "color: #ff0000")
    tools.set_rich_text(doc, view, rich)
    assert "add text" in steps(tools)
    got = tools.wanted_rich_text(doc)
    assert got.text == "ä kiln" and got.spans == rich.spans


def test_free_transform_and_crop_sessions():
    doc, view, tools, _back, card = setup()
    tools.layer = card
    assert tools.run_command(doc, view, "edit.free_transform")
    quad = tools.transform_quad
    assert quad[0] == (20.0, 16.0) and quad[2] == (60.0, 46.0)
    drag(tools, doc, view, (28, 24), (38, 24))  # inside the box, away from the pivot at its centre
    assert tools.busy
    tools.update_view(doc, view)
    view.wait()
    tools.key(doc, view, 13)
    assert steps(tools) == ["free transform"]
    tools.set_tool(doc, view, "crop")
    drag(tools, doc, view, (4, 4), (92, 70), t=5.0)
    assert tools.crop_box == ((48.0, 37.0), 88, 66, 0.0)
    tools.key(doc, view, 13)
    assert steps(tools) == ["crop"] and doc.size == (88, 66)


def test_options_presets_and_commands():
    doc, view, tools, _back, _card = setup()
    text = tools.options
    assert text.startswith("brightkiln tools 1\n") and "brush.size = 20\n" in text
    tools.options = "brightkiln tools 1\nbrush.size = 8\npreset.big.brush.size = 40\n"
    assert "brush.size = 8\n" in tools.options
    assert tools.apply_preset("big") and tools.tool == "brush"
    assert "brush.size = 40\n" in tools.options
    assert not tools.apply_preset("nope")
    with pytest.raises(ImagingError):
        tools.options = "brightkiln tools 1\nbrush.size = 0\n"
    with pytest.raises(ValueError):
        tools.configure(brush_nothing=1)
    assert tools.run_command(doc, view, "tool.fill_group") and tools.tool == "fill"
    assert tools.run_command(doc, view, "tool.fill_cycle") and tools.tool == "gradient"
    assert tools.run_command(doc, view, "edit.paint_mask") and tools.mask
    tools.mask = False
    u = ui.Ui(320, 200)
    Tools.install(u)
    assert tools.cursor[0] in imaging.TOOL_CURSORS


def test_view_rotation_flip_and_overlay():
    with View(100, 80) as v:
        v.rotation = 390
        assert v.rotation == 30.0
        with pytest.raises(ImagingError):
            v.rotation = float("nan")
        v.flipped = True
        assert v.flipped
        assert v.overlay == []
        shapes = [{"path": {"points": [[1.0, 2.0], [3.5, 4.0]], "closed": True, "line": "ants"}},
                  {"ellipse": {"rect": [0.0, 0.0, 10.0, 8.0], "line": {"solid": [1, 2, 3, 4]}}},
                  {"handle": {"at": [5.0, 6.0], "kind": "round", "hot": True}},
                  {"shade": {"points": [[0.0, 0.0], [9.0, 0.0], [9.0, 9.0]]}}]
        v.overlay = shapes
        assert v.overlay == shapes
        for bad in [[{"circle": {}}], [{"path": {"points": [[1, 2]]}}], [1]]:
            with pytest.raises((ImagingError, DataError)):
                v.overlay = bad
            assert v.overlay == shapes
        with pytest.raises(TypeError):
            v.overlay = "[]"
        v.overlay = []
        assert v.overlay == []


def test_the_tools_set_the_views_overlay():
    doc, view, tools, back, _card = setup()
    tools.set_tool(doc, view, "brush")
    p = at(view, 40, 30)
    tools.move(doc, view, (p[0], p[1], 1.0), buttons=0)
    assert view.overlay == [{"ellipse": {"rect": [30.0, 20.0, 20.0, 20.0], "line": "contrast"}}]


def test_hostile_values_and_closed_handles():
    doc, view, tools, _back, _card = setup()
    p = at(view, 10, 10)
    for kw in [dict(kind="nope"), dict(kind="down", device="stylus"), dict(kind="down", button="fourth"),
               dict(kind="down", mods=99)]:
        with pytest.raises(ValueError):
            tools.event(doc, view, **{"samples": [(p[0], p[1], 0.0)], **kw})
    with pytest.raises(ImagingError):
        tools.event(doc, view, "down", samples=[])
    with pytest.raises(ImagingError):
        tools.press(doc, view, float("nan"), 0.0)
    with pytest.raises(ImagingError):
        tools.press(doc, view, 0.0, 0.0, pressure=2.0)
    with pytest.raises(ImagingError):
        tools.key(doc, view, 48, time=float("inf"))
    with pytest.raises(ImagingError):
        tools.set_text(doc, view, "x")
    with pytest.raises(ValueError):
        tools.set_tool(doc, view, "pencil")
    with pytest.raises(TypeError):
        tools.press("doc", view, 0, 0)
    with pytest.raises(ValueError):
        tools.set_platform("amiga")
    doc.history_off()
    with pytest.raises(ImagingError, match="history"):
        tools.press(doc, view, p[0], p[1])
    tools.close()
    tools.close()
    with pytest.raises(ValueError):
        tools.busy
    view.close()
    del tools
    gc.collect()
    assert Tools.live_handles() == 0
