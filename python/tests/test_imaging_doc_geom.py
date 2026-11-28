"""A document's geometry from Python (`Document.crop`, `canvas_size`, `image_size`, `orient`, `rotate`, 0.34 2d1):
crops and canvas sizes, quarter turns and mirrors checked against plain rules computed here, resampling, the
history, scripts and bad values."""
import math

import pytest

from brightkiln.data import DataError

from brightkiln import imaging
from brightkiln.imaging import Document, Script


def picture(w, h, seed=0):
    px = bytearray()
    for y in range(h):
        for x in range(w):
            px += bytes(((x * 7 + seed) % 256, (y * 13) % 256, (x * y + seed) % 256, 255 if (x + y) % 5 else 0))
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(px))


def rows(raster):
    w, h = raster.size
    b = raster.tobytes()
    return [[tuple(b[(y * w + x) * 4:(y * w + x) * 4 + 4]) for x in range(w)] for y in range(h)]


def sample():
    doc = Document.new(12, 8)
    doc.add_pixels(picture(5, 4), "a", x=2, y=1)
    doc.add_pixels(picture(12, 8, 3), "b", x=-3, y=5)
    doc.select_rect(1, 2, 4, 3)
    return doc


def turned(px, orientation):
    """A grid of pixels turned as an orientation says, computed here."""
    h, w = len(px), len(px[0])
    if orientation == "mirror_horizontal":
        return [row[::-1] for row in px]
    if orientation == "mirror_vertical":
        return px[::-1]
    if orientation == "rotate180":
        return [row[::-1] for row in px[::-1]]
    if orientation == "transpose":
        return [[px[y][x] for y in range(h)] for x in range(w)]
    if orientation == "rotate90":
        return [[px[h - 1 - y][x] for y in range(h)] for x in range(w)]
    if orientation == "rotate270":
        return [[px[y][w - 1 - x] for y in range(h)] for x in range(w)]
    if orientation == "transverse":
        return [[px[h - 1 - y][w - 1 - x] for y in range(h)] for x in range(w)]
    return px


def test_crop_moves_layers_and_cuts_the_selection():
    doc = sample()
    a, b = doc.layers
    assert doc.selection_bounds == (1, 2, 4, 3)
    doc.crop(1, 2, 6, 5)
    assert doc.size == (6, 5)
    assert (a.offset, b.offset) == ((1, -1), (-4, 3))
    assert a.size == (5, 4) and b.size == (12, 8)  # kept outside the canvas
    assert doc.selection_bounds == (0, 0, 4, 3)
    doc.crop(-2, 0, 10, 4, delete=True)
    assert doc.size == (10, 4)
    assert a.offset == (3, 0) and a.size == (5, 3)
    assert b.offset == (0, 3) and b.size == (10, 1)
    assert rows(b.pixels)[0] == rows(picture(12, 8, 3))[0][2:12]


def test_crop_to_selection_and_canvas_size_anchors():
    doc = sample()
    doc.crop_to_selection()
    assert doc.size == (4, 3) and doc.layers[0].offset == (1, -1)
    for anchor, (dx, dy) in {"top_left": (0, 0), "centre": (3, 2), "bottom_right": (6, 5), "top": (3, 0),
                             "left": (0, 2)}.items():
        d = sample()
        d.canvas_size(18, 13, anchor=anchor)
        assert d.size == (18, 13)
        assert d.layers[0].offset == (2 + dx, 1 + dy), anchor
        assert d.selection_bounds == (1 + dx, 2 + dy, 4, 3), anchor
    d = sample()
    d.canvas_size(7, 3, anchor="centre", delete=True)  # (7 - 12) / 2 = -2.5 rounded down to -3, so a goes to (-1, -2)
    assert d.layers[0].offset == (0, 0) and d.layers[0].size == (4, 2)


@pytest.mark.parametrize("orientation", ["mirror_horizontal", "mirror_vertical", "rotate180", "transpose",
                                         "rotate90", "rotate270", "transverse"])
def test_orientations_turn_the_canvas_exactly(orientation):
    doc = sample()
    before = rows(doc.flatten())
    doc.orient(orientation)
    assert rows(doc.flatten()) == turned(before, orientation)
    turns = orientation in ("transpose", "rotate90", "rotate270", "transverse")
    assert doc.size == ((8, 12) if turns else (12, 8))


def test_flips_and_rotations_by_quarter_turns():
    a, b = sample(), sample()
    a.flip_horizontal()
    b.orient("mirror_horizontal")
    assert a == b
    a, b = sample(), sample()
    a.rotate(-90)
    b.orient("rotate270")
    assert a == b


def test_image_size_nearest_picks_the_pixel_under_each_centre():
    doc = Document.new(6, 4)
    doc.add_pixels(picture(6, 4), "p")
    src = rows(doc.layers[0].pixels)
    doc.image_size(9, 3, sampler="nearest")
    assert doc.size == (9, 3)
    got = rows(doc.layers[0].pixels)
    want = [[src[int((j + 0.5) * 4 / 3)][int((i + 0.5) * 6 / 9)] for i in range(9)] for j in range(3)]
    assert got == want


def test_rotation_grows_the_canvas():
    doc = sample()
    doc.rotate(30, sampler="bilinear")
    c, s = math.cos(math.radians(30)), math.sin(math.radians(30))
    hw, hh = (12 * c + 8 * s) / 2, (12 * s + 8 * c) / 2  # half the turned canvas, about the centre (6, 4)
    want = (math.ceil(6 + hw) - math.floor(6 - hw), math.ceil(4 + hh) - math.floor(4 - hh))
    assert doc.size == want
    corner = rows(doc.flatten())[0][0]
    assert corner[3] == 0


def test_history_and_scripts():
    start = sample()
    doc = start.copy()
    doc.history_on()
    with doc.record() as rec:
        doc.crop(1, 1, 10, 6)
        doc.canvas_size(14, 9, anchor="bottom")
        doc.orient("rotate90")
        doc.image_size(7, 10, sampler="box")
        doc.rotate(12)
    names = [s.name for s in doc.history.steps]
    assert names == ["crop", "canvas size", "rotate canvas 90", "image size", "rotate canvas"]
    assert all(s.bytes < 65536 * 4 for s in doc.history.steps[:3])
    script = rec.script
    played = start.copy()
    script.play(played)
    assert played == doc
    again = Script.from_text(script.to_text())
    played = start.copy()
    again.play(played)
    assert played == doc
    while doc.undo():
        pass
    assert doc == start


def test_bad_values():
    doc = sample()
    before = doc.copy()
    with pytest.raises(ValueError):
        doc.crop(0, 0, -1, 4)
    with pytest.raises(imaging.ImagingError):
        doc.crop(0, 0, 0, 4)
    with pytest.raises(ValueError):
        doc.orient("sideways")
    with pytest.raises((imaging.ImagingError, DataError, ValueError)):
        doc.rotate(float("nan"))
    with pytest.raises((imaging.ImagingError, DataError, ValueError)):
        doc.canvas_size(5, 5, anchor="middle")
    with pytest.raises((imaging.ImagingError, DataError, ValueError)):
        doc.image_size(5, 5, sampler="cubic")
    with pytest.raises(imaging.ImagingError):
        doc.image_size(1 << 20, 1 << 20)
    d = Document.new(4, 4)
    with pytest.raises(imaging.ImagingError):
        d.crop_to_selection()
    assert d.selection_bounds is None
    assert doc == before
