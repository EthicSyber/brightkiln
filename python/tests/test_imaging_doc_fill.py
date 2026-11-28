"""Bucket fills, gradients and shapes from Python (`Document.fill`, `gradient`, `draw_rect`, `draw_ellipse`,
`draw_polygon`, `draw_line`, 0.34 2c2): their rules on small canvases computed here, the history and scripts."""
import pytest

from brightkiln import data, imaging
from brightkiln.imaging import Document, Script


def solid(w, h, rgba):
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(rgba) * (w * h))


def red(layer):
    return list(layer.pixels.tobytes()[0::4])


def row(layer, y, n=8):
    """The red samples of the first `n` pixels of row `y` (the layer may have grown past the canvas)."""
    w = layer.size[0]
    return red(layer)[y * w:y * w + n]


def test_a_gradient_and_a_fill_by_their_rules():
    doc = Document.new(8, 1)
    lay = doc.add_pixels(solid(8, 1, (0, 0, 0, 0)), "p")
    doc.history_on()
    doc.gradient(lay, (0.5, 0.5), (7.5, 0.5), [(0, (0, 0, 0, 1)), (1, (1, 1, 1, 1))])
    assert red(lay)[:8] == [round(255 * i / 7) for i in range(8)]
    # pixel 3 alone has its colour (tolerance 0): only it is filled
    doc.fill(lay, 3, 0, (1, 0, 0, 1), tolerance=0)
    assert red(lay)[2:5] == [73, 255, 146]
    # a repeat gradient comes round again past its end
    doc.gradient(lay, (0.5, 0.5), (4.5, 0.5), [(0, (0, 0, 0, 1)), (1, (1, 1, 1, 1))], spread="repeat")
    assert red(lay)[:8] == [0, 64, 128, 191, 0, 64, 128, 191]
    assert [s.name for s in doc.history.steps] == ["gradient", "fill", "gradient"]


def test_shapes():
    doc = Document.new(8, 4)
    lay = doc.add_pixels(solid(8, 4, (255, 255, 255, 255)), "paper")
    doc.history_on()
    doc.draw_rect(lay, 1.5, 0, 2, 1, fill=(0, 0, 0, 1))
    assert row(lay, 0, 5) == [255, 128, 0, 128, 255]
    # a mitered rectangle's outline two pixels wide on the grid: from (1, 0) to (7, 4), no hole left inside
    doc.draw_rect(lay, 2, 1, 4, 2, stroke=(0, 0, 0, 1), line_width=2)
    assert [row(lay, y) for y in range(1, 4)] == [[255, 0, 0, 0, 0, 0, 0, 255]] * 3
    doc.draw_ellipse(lay, 0, 0, 8, 4, stroke=(1, 0, 0, 1), antialias=False)
    doc.draw_polygon(lay, [(0, 0), (8, 0), (0, 4)], fill=(0, 0, 1, 1), opacity=0.5, blend="multiply")
    doc.draw_line(lay, [(0, 3.5), (8, 3.5)], stroke=(0, 1, 0, 1), cap="round", line_width=1)
    assert [s.name for s in doc.history.steps] == ["rectangle", "rectangle", "ellipse", "polygon", "line"]
    with pytest.raises((imaging.ImagingError, data.DataError)):
        doc.draw_line(lay, [(0, 0), (1, 1)], line_width=-1)
    with pytest.raises((imaging.ImagingError, data.DataError)):
        doc.draw_rect(lay, 0, 0, 1, 1, stroke=(0, 0, 0, 1), join="sharp")
    with pytest.raises((imaging.ImagingError, data.DataError)):
        doc.gradient(lay, (0, 0), (1, 1), [(0.5, (0, 0, 0, 1)), (0.25, (0, 0, 0, 1))])
    with pytest.raises((imaging.ImagingError, data.DataError)):
        doc.fill(lay, 9, 0, (0, 0, 0, 1))


def test_masks_samples_and_scripts():
    doc = Document.new(16, 8)
    src = doc.add_pixels(solid(16, 8, (0, 200, 0, 255)), "src")
    dst = doc.add_pixels(solid(4, 4, (0, 0, 0, 0)), "dst", 2, 2)
    dst.mask = imaging.LayerMask(imaging.Raster.from_bytes(4, 4, imaging.GREY8, bytes([255] * 16)), 2, 2)
    start = doc.copy()
    doc.history_on()
    with doc.record(hashes=True) as rec:
        # the merged image is one colour: the whole canvas is filled (the layer grows)
        doc.fill(dst, 0, 0, (1, 0, 0, 1), sample="merged")
        assert dst.size == (512, 512)  # its grid starts at (2, 2): from -254 to 258
        doc.fill(dst, 0, 0, (0, 0, 1, 1), sample=src, contiguous=False)
        doc.gradient(dst, (0, 0), (16, 0), [(0, (0, 0, 0, 1)), (1, (1, 1, 1, 1))], kind="radial", mask=True)
        doc.draw_polygon(dst, [(0, 0), (16, 0), (16, 8)], stroke=(0, 0, 0, 1), line_width=3, join="bevel",
                         mask=True)
    text = rec.script.to_text()
    assert text.count('"hash"') == 4 and '"gradient"' in text and '"shape"' in text and '"fill"' in text
    other = start.copy()
    Script.from_text(text).play(other)
    assert other == doc
