"""Layered documents from Python (`imaging.Document`, `Layer`, `LayerMask`, `Renderer`): layers go in and out,
drawing gives the Rust results (checked on the rules' small cases here; tests/imaging_doc.rs checks the rules in
depth), the renderer keeps its tiles, changes are recorded, and wrong values raise."""
import pytest

from brightkiln import imaging
from brightkiln.imaging import Document, LayerMask


def solid(w, h, rgba, fmt=imaging.RGBA8):
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(rgba) * (w * h)).convert(fmt)


def test_layers_draw_bottom_up():
    doc = Document.new(4, 1)
    paper = doc.add_pixels(solid(4, 1, (200, 0, 0, 255)), "paper")
    shade = doc.add_pixels(solid(2, 1, (128, 128, 128, 255)), "shade", x=2)
    shade.blend = "multiply"
    assert doc.flatten().tobytes()[8:12] == bytes([100, 0, 0, 255])
    shade.visible = False
    assert doc.flatten().tobytes()[8:12] == bytes([200, 0, 0, 255])
    assert [l.name for l in doc.layers] == ["paper", "shade"]
    assert (paper.kind, shade.offset, shade.size, shade.index, shade.parent) == ("pixels", (2, 0), (2, 1), 1, None)
    assert doc.size == (4, 1) and doc.depth == 8
    assert repr(doc) == "<imaging.Document 4x1, 8-bit, 2 layers>"


def test_groups_clipping_and_adjustments():
    doc = Document.new(4, 1)
    g = doc.add_group("g")
    base = doc.add_pixels(solid(2, 1, (0, 0, 255, 255)), "base", x=1, parent=g)
    red = doc.add_pixels(solid(4, 1, (255, 0, 0, 255)), "red", parent=g)
    red.clip = True
    assert g.children == [base, red] and red.parent == g
    assert doc.flatten().tobytes() == bytes([0, 0, 0, 0, 255, 0, 0, 255, 255, 0, 0, 255, 0, 0, 0, 0])
    inv = doc.add_adjustment({"invert": {}}, "invert")
    assert inv.kind == "adjustment" and inv.step == {"invert": {}}
    assert doc.flatten().tobytes()[4:8] == bytes([0, 255, 255, 255])
    inv.step = '{"levels": {"master": {"gamma": 2}}}'
    assert "levels" in inv.step
    g.pass_through = True
    assert g.pass_through
    with pytest.raises(imaging.InvalidError, match="not resize"):
        doc.add_adjustment({"resize": {"width": 2}})


def test_masks_and_pixels_in_and_out():
    doc = Document.new(3, 1, depth=16)
    layer = doc.add_pixels(solid(3, 1, (255, 255, 255, 255)), "white")
    assert layer.pixels.format == imaging.RGBA16
    grey = imaging.Raster.from_bytes(3, 1, imaging.GREY8, bytes([0, 255, 0]))
    layer.mask = LayerMask(grey, 0, 0)
    m = layer.mask
    assert (m.x, m.y, m.reveal_outside, m.enabled) == (0, 0, False, True)
    assert m.raster.format == imaging.GREY16
    px = doc.flatten().convert(imaging.RGBA8).tobytes()
    assert px == bytes([0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0])
    layer.mask = LayerMask(grey, 0, 0, enabled=False)
    assert doc.flatten().convert(imaging.RGBA8).tobytes() == bytes([255] * 12)
    layer.mask = None
    assert layer.mask is None
    layer.write(bytes([0, 0, 255, 255]), rect=(1, 0, 1, 1))
    assert doc.render((1, 0, 1, 1)).convert(imaging.RGBA8).tobytes() == bytes([0, 0, 255, 255])
    layer.pixels = solid(1, 1, (9, 9, 9, 255))
    assert layer.size == (1, 1)
    layer.name = "Ébauche"
    assert layer.name == "Ébauche"
    doc.depth = 8
    assert doc.flatten().format == imaging.RGBA8


def test_ids_moves_and_copies():
    doc = Document.new(8, 8)
    a = doc.add_group("a")
    b = doc.add_group("b", parent=a)
    c = a.duplicate()
    assert [l.id for l in doc.all_layers()][:3] == [a.id, b.id, c.id]
    assert len(doc.all_layers()) == 4
    b.move()
    assert b.parent is None and b.index == 2
    b.move(index=0)
    assert doc.layers[0] == b
    assert doc.layer(b.id) == b
    with pytest.raises(KeyError):
        doc.layer(999)
    copy = doc.copy()
    assert copy == doc
    c.remove()
    assert copy != doc
    with pytest.raises(imaging.InvalidError):
        a.move(parent=a)


def test_renderer_and_changes():
    doc = Document.new(600, 300)
    s = doc.stamp
    layer = doc.add_pixels(solid(10, 10, (1, 2, 3, 255)), x=250, y=5)
    assert doc.changed_since(s) == [(0, 0, 256, 256), (256, 0, 256, 256)]
    view = imaging.Renderer()
    full = view.render(doc)
    assert full == doc.flatten()
    assert (view.tiles_drawn, view.tiles_kept) == (6, 6)
    layer.write(bytes([255, 0, 0, 255]), rect=(0, 0, 1, 1))
    assert view.render(doc, (0, 0, 300, 20)) == doc.render((0, 0, 300, 20))
    assert view.tiles_drawn == 7
    view.clear()
    assert view.tiles_kept == 0


def test_controls_and_errors():
    doc = Document.new(10, 10)
    c = imaging.Control()
    c.cancel()
    with pytest.raises(imaging.Cancelled):
        doc.flatten(control=c)
    with pytest.raises(ValueError):
        Document.new(10, 10, depth=32)
    with pytest.raises(imaging.InvalidError):
        Document.new(0, 10)
    with pytest.raises(TypeError):
        Document(10, 10)
    layer = doc.add_group()
    with pytest.raises(ValueError, match="unknown blend mode"):
        layer.blend = "burn"
    with pytest.raises(imaging.InvalidError, match="opacity"):
        layer.opacity = 3
    with pytest.raises(imaging.InvalidError, match="no pixels"):
        layer.pixels
    with pytest.raises(imaging.InvalidError, match="outside the canvas"):
        doc.render((5, 5, 6, 1))
    meta = doc.meta
    doc.meta = meta
    doc.close()
    with pytest.raises(ValueError, match="closed"):
        doc.flatten()
