"""Selections from Python (`Document.select_*`, 0.34 2b): shapes, the wand, colour ranges, layers, changes, the
history and scripts, checked against plain rules computed here."""
import pytest

from brightkiln import imaging
from brightkiln.imaging import Document, Script


def solid(w, h, rgba):
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(rgba) * (w * h))


def sel(doc):
    s = doc.selection
    return None if s is None else list(s.tobytes())


def test_rectangles_on_the_grid_and_combines():
    doc = Document.new(8, 4)
    assert doc.selection is None
    doc.select_rect(1, 1, 3, 2)
    want = [0] * 32
    for y in (1, 2):
        for x in (1, 2, 3):
            want[y * 8 + x] = 255
    assert sel(doc) == want
    doc.select_rect(3, 0, 2, 4, combine="add")
    for y in range(4):
        for x in (3, 4):
            want[y * 8 + x] = 255
    assert sel(doc) == want
    doc.select_rect(0, 0, 8, 1, combine="subtract")
    for x in range(8):
        want[x] = 0
    assert sel(doc) == want
    doc.select_rect(0, 0, 4, 4, combine="intersect")
    for y in range(4):
        for x in range(4, 8):
            want[y * 8 + x] = 0
    assert sel(doc) == want
    # half a pixel: antialiased covers it half, else by its centre
    doc.select_rect(0.5, 0, 1, 1)
    assert sel(doc)[:2] == [128, 128]
    doc.select_rect(0.5, 0, 1, 1, antialias=False)
    assert sel(doc)[:2] == [0, 255]
    with pytest.raises(ValueError):
        doc.select_rect(0, 0, 1, 1, combine="xor")


def test_wand_ranges_and_layers():
    doc = Document.new(10, 4)
    base = solid(10, 4, (0, 0, 255, 255))
    p = doc.add_pixels(base, "blue")
    red = doc.add_pixels(solid(3, 2, (255, 0, 0, 255)), "red", x=1, y=1)
    doc.select_wand(2, 2)
    assert sel(doc).count(255) == 6
    doc.select_wand(0, 0, layer=p)
    assert sel(doc).count(255) == 40
    doc.select_color_range((1, 0, 0, 1), tolerance=0)
    assert sel(doc).count(255) == 6
    doc.select_from_layer(red)
    assert sel(doc).count(255) == 6
    doc.select_all()
    assert sel(doc).count(255) == 40
    doc.invert_selection()
    assert sel(doc).count(0) == 40
    doc.deselect()
    assert doc.selection is None
    doc.invert_selection()
    assert sel(doc).count(255) == 40
    with pytest.raises(imaging.ImagingError):
        doc.select_wand(20, 0)
    with pytest.raises(imaging.ImagingError):
        doc.select_from_layer(p, source="mask")


def test_changes_and_masks():
    doc = Document.new(30, 20)
    lay = doc.add_pixels(solid(30, 20, (10, 20, 30, 255)), "p")
    doc.select_ellipse(5, 5, 20, 10)
    before = sel(doc)
    doc.grow_selection(2)
    grown = sel(doc)
    assert sum(grown) > sum(before)
    doc.shrink_selection(2)
    doc.feather_selection(3)
    doc.border_selection(4)
    doc.selection_to_mask(lay)
    assert list(lay.mask.raster.tobytes()) == sel(doc)
    doc.selection_to_alpha(lay)
    assert list(lay.pixels.tobytes())[3::4] == sel(doc)
    doc.set_selection(solid(30, 20, (255, 255, 255, 255)))
    assert sel(doc).count(255) == 600
    doc.selection = None
    assert doc.selection is None
    with pytest.raises(imaging.ImagingError):
        doc.selection_to_mask(lay)
    for bad in (lambda: doc.grow_selection(501), lambda: doc.feather_selection(float("nan")),
                lambda: doc.border_selection(0), lambda: doc.select_polygon([(0, 0), (float("inf"), 1), (2, 2)])):
        doc.select_all()
        s = sel(doc)
        with pytest.raises(imaging.ImagingError):
            bad()
        assert sel(doc) == s


def test_history_and_scripts():
    doc = Document.new(40, 30)
    doc.add_pixels(solid(40, 30, (90, 120, 30, 255)), "p")
    start = doc.copy()
    doc.history_on()
    doc.start_recording()
    stamp = doc.stamp
    doc.select_ellipse(2, 3, 30, 20)
    doc.select_polygon([(1, 1), (30, 4), (12, 25)], combine="add")
    doc.select_lasso([(5, 5), (20, 8), (9, 22), (25, 25)], combine="subtract")
    doc.invert_selection()
    doc.feather_selection(2)
    doc.select_wand(1, 1, tolerance=10, combine="subtract")  # the canvas is one colour: nothing is left
    assert doc.changed_since(stamp) == []
    names = [s.name for s in doc.history.steps]
    assert names == ["select ellipse", "select polygon", "lasso", "invert selection", "feather selection",
                     "magic wand"]
    assert set(sel(doc)) == {0}
    end = doc.copy()
    script = doc.take_script()
    text = script.to_text()
    assert '"select"' in text and '"lasso"' in text
    for threads in (1, 3):
        d = start.copy()
        d.set_threads(threads)
        Script.from_text(text).play(d)
        assert d == end
    for _ in names:
        doc.undo()
    assert doc == start
