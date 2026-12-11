"""Text layers from Python (0.34): `Document.add_text`, `set_text`, `set_text_font`, `text`, `text_settings`,
`text_font`, `text_layout` and `rasterize`, with the history, layer transforms, files, scripts and bad values."""
import os

import pytest

from brightkiln import imaging
from brightkiln.data import DataError
from brightkiln.imaging import Document, Script

HERE = os.path.dirname(os.path.abspath(__file__))
BK_SANS = os.path.join(HERE, "..", "..", "assets", "fonts", "bk_sans.ttf")


def alpha_box(raster):
    w, h = raster.size
    b = raster.tobytes()
    xs = [i % w for i in range(w * h) if b[i * 4 + 3]]
    ys = [i // w for i in range(w * h) if b[i * 4 + 3]]
    return (min(xs), min(ys), max(xs) + 1, max(ys) + 1) if xs else None


def test_a_text_layer_is_added_drawn_and_read_back():
    doc = Document.new(120, 60)
    t = doc.add_text("Hello,\nkiln", size=20, color=(0.9, 0.2, 0.1, 1), align="centre",
                     placement=(1, 0, 60, 0, 1, 4), name="title")
    assert t.kind == "text"
    assert doc.text(t) == "Hello,\nkiln"
    s = doc.text_settings(t)
    assert "font-size: 20px" in s["style"] and s["align"] == "centre" and s["placement"] == [1, 0, 60, 0, 1, 4]
    data, face, builtin = doc.text_font(t)
    assert builtin and face == 0 and data[:4] == b"\0\1\0\0"
    layout = doc.text_layout(t)
    assert len(layout["lines"]) == 2 and layout["lines"][1]["start"] == 7
    for line in layout["lines"]:
        assert abs(line["x"] + line["width"] / 2) < 1e-4
        assert len(line["carets"]) == len(line["offsets"]) == line["end"] - line["start"] + 1
    assert layout["shown"] == 2 and layout["lines"][1]["top"] > layout["lines"][0]["top"]
    box = alpha_box(doc.flatten())
    assert box is not None and box[1] >= 4 and box[0] < 60 < box[2]
    # the drawn pixels, as a pixel layer would show them
    assert t.size == (t.size[0], t.size[1]) and t.size[0] > 0


def test_steps_undo_and_the_font_given_as_a_file_or_bytes():
    doc = Document.new(100, 50)
    doc.history_on()
    t = doc.add_text("Ax o", size=18)
    doc.set_text(t, text="Ax o\nnew", line_spacing=1.5)
    doc.set_text(t, text="Ax o\nnew")  # nothing changes: no step
    with open(BK_SANS, "rb") as f:
        data = f.read()
    doc.set_text_font(t, BK_SANS)
    assert doc.text_font(t)[2]  # bk_sans's own bytes are the built-in font
    doc.translate_layer(t, 3, 2)
    doc.flip_layer_horizontal(t)
    doc.rasterize(t)
    assert t.kind == "pixels"
    names = [s.name for s in doc.history.steps]
    # (bk_sans's bytes are the font the layer already has: no step)
    assert names == ["add text", "edit text", "move", "flip layer horizontal", "rasterize"]
    while doc.history.undo_steps:
        doc.undo()
    assert len(doc.layers) == 0
    u = doc.add_text("o", font=data)
    assert doc.text_font(u)[2]


def test_files_and_scripts_keep_text():
    doc = Document.new(80, 40)
    doc.add_text("Hello", size=24, placement=(1, 0.2, 4, 0, 1, 2))
    b = doc.to_bkimage()
    assert int.from_bytes(b[20:22], "little") == 5
    back = imaging.load_document(b).document
    assert back.layers[0].kind == "text" and back.text(back.layers[0]) == "Hello"
    assert back == doc
    ora = doc.to_ora()
    assert any("text layer" in str(w) for w in ora.warnings)
    doc.history_on()
    doc.start_recording()
    t2 = doc.add_text("kiln", align="right", placement=(1, 0, 70, 0, 1, 20))
    doc.set_text(t2, size=12)
    script = doc.take_script()
    text = script.to_text()
    assert '"set_text"' in text
    d2 = Document.new(80, 40)
    d2.add_text("Hello", size=24, placement=(1, 0.2, 4, 0, 1, 2))
    Script.from_text(text).play(d2)
    assert d2 == doc


def test_bad_values_fail_cleanly():
    doc = Document.new(40, 30)
    t = doc.add_text("hi")
    g = doc.add_group("g")
    for kw in ({"size": 0}, {"size": 5000}, {"color": (2, 0, 0, 1)}, {"align": "middle"},
               {"placement": (0, 0, 0, 0, 0, 0)}, {"text": "bell\a"}, {"line_spacing": -1}):
        with pytest.raises((imaging.ImagingError, DataError)):
            doc.set_text(t, **kw)
        with pytest.raises((imaging.ImagingError, DataError)):
            doc.add_text(**{"text": "x", **kw})
    with pytest.raises(ValueError):
        doc.set_text(t, placement=(1, 0))
    with pytest.raises(imaging.ImagingError):
        doc.set_text_font(t, b"\0" * 64)
    for f in (lambda: doc.set_text(g, size=3), lambda: doc.rasterize(g), lambda: doc.text(g)):
        with pytest.raises(imaging.ImagingError):
            f()
    assert doc.text(t) == "hi" and len(doc.layers) == 2


DEJAVU = os.path.join(HERE, "..", "..", "tests", "assets", "DejaVuSans.ttf")


def test_rich_text_layers_with_styles_spans_frames_and_fonts():
    """0.35: styles, spans in str indices, area frames, fonts by family and the layout as a `text.Layout`."""
    from brightkiln import text

    doc = Document.new(160, 80)
    t = doc.add_text("Ünïcode text in DejaVu that wraps", style=text.Style(font_size=14, color=(0.1, 0.2, 0.3)),
                     spans=[(0, 7, "font-weight: bold"), text.Span(16, 22, text.Style(font_family="DejaVu"))],
                     frame=(80, None), placement=(1, 0, 5, 0, 1, 7))
    s = doc.text_settings(t)
    assert s["style"] == "font-size: 14px; color: color(srgb 0.1 0.2 0.3)" and s["frame"] == {"area": {"width": 80}}
    assert [(sp["start"], sp["end"]) for sp in s["spans"]] == [(0, 7), (16, 22)]
    doc.add_text_font(t, "DejaVu", DEJAVU)
    fonts = doc.text_fonts(t)
    assert [(f.family, f.face, f.stand_in) for f in fonts] == [("DejaVu", 0, False)]
    assert fonts[0].data == open(DEJAVU, "rb").read()
    info = doc.text_layout_object(t)
    assert info.placement == (1, 0, 5, 0, 1, 7) and info.offset == (0, 0)
    lines = info.layout.lines()
    assert len(lines) > 1 and info.shown == len(lines) and lines[-1].end == len(doc.text(t))
    assert any(g.face == 1 for g in info.layout.glyphs()), "the span's family is the added font"
    assert info.layout.offset_at(0, 0)[0] == 0
    # spans given with new text count in it; without text, in the layer's
    doc.set_text(t, spans=[(1, 3, "font-style: italic")])
    assert [(sp["start"], sp["end"]) for sp in doc.text_settings(t)["spans"]] == [(1, 3)]
    doc.set_text(t, text="ÄÄ new", spans=[(0, 2, "font-weight: bold")])
    assert doc.text_settings(t)["spans"] == [{"start": 0, "end": 2, "style": "font-weight: 700"}]
    doc.set_text(t, frame="point", style="font-size: 20px")
    s = doc.text_settings(t)
    assert "frame" not in s and s["style"] == "font-size: 20px"
    with pytest.raises(ValueError, match="outside"):
        doc.set_text(t, spans=[(0, 99, "")])
    with pytest.raises(TypeError):
        doc.add_text_font(t, 3, DEJAVU)
    with pytest.raises(ValueError):
        doc.add_text_font(t, "", DEJAVU)
    with pytest.raises(ValueError):
        doc.add_text_font(t, "Junk", b"\0" * 32)
    assert len(doc.text_fonts(t)) == 1
