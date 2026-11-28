"""Painting from Python (`Document.stroke`, `erase`, `clone_stamp`, `live_stroke`, `pick`, 0.34 2c1): the stroke
rule checked against a plain computation of it here, live strokes against one call, the history and scripts with
hashes."""
import pytest

from brightkiln import data, imaging
from brightkiln.imaging import Document, Script


def solid(w, h, rgba):
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(rgba) * (w * h))


def alpha(layer):
    return list(layer.pixels.tobytes()[3::4])


def test_a_round_dab_by_its_rule():
    doc = Document.new(21, 1)
    lay = doc.add_pixels(solid(21, 1, (0, 0, 0, 0)), "p")
    # one dab of diameter 8 at the centre of pixel 10, white: S(clamp((R + 1/2 - r) / (1 + (1 - h) R)))
    doc.stroke(lay, [(10.5, 0.5)], color=(1, 1, 1, 1), size=8, hardness=0.5)
    r, h = 4.0, 0.5
    want = []
    for x in range(21):
        d = abs(x + 0.5 - 10.5)
        t = min(max((r + 0.5 - d) / (1 + (1 - h) * r), 0.0), 1.0)
        want.append(round(t * t * (3 - 2 * t) * 255))
    got = alpha(lay)
    assert all(abs(a - b) <= 1 for a, b in zip(got, want)), (got, want)
    assert got[10] == 255 and got[0] == 0


def test_flow_and_opacity_add_up_as_documented():
    doc = Document.new(1, 1)
    lay = doc.add_pixels(solid(1, 1, (0, 0, 0, 0)), "p")
    # three dabs on one pixel (spacing a quarter pixel, a line of half a pixel): m = max(m, min(c, m + f v (1 - m)))
    doc.stroke(lay, [(0.5, 0.5), (0.5, 0.5)], color=(1, 1, 1, 1), size=4, flow=0.5, opacity=0.6)
    # the second point is the first again: one dab only, so m = 0.5 (the layer grew by a whole tile)
    assert alpha(lay)[0] == 128 and lay.size == (256, 256)
    doc.erase(lay, [(0.5, 0.5)], size=4)
    assert alpha(lay)[0] == 0


def test_live_strokes_equal_one_call_and_the_history():
    pts = [(2, 3, 0.2), (15.5, 7, 1.0), (30, 20, 0.6), (5, 25, 0.4)]
    a = Document.new(32, 32)
    la = a.add_pixels(solid(8, 8, (20, 40, 60, 255)), "p", 4, 4)
    b = a.copy()
    a.history_on()
    b.history_on()
    a.stroke(la, pts, color=(1, 0, 0, 0.8), size=6, hardness=0.3, size_pressure=1)
    lb = b.layer(la.id)
    with b.live_stroke(lb, "brush", color=(1, 0, 0, 0.8), size=6, hardness=0.3, size_pressure=1) as s:
        assert b.stroke_active
        s.add(pts[:1])
        s.add(pts[1:3])
        with pytest.raises(imaging.ImagingError):
            b.undo()
        s.add(pts[3:])
    assert not b.stroke_active
    assert a == b
    assert [x.name for x in a.history.steps] == [x.name for x in b.history.steps] == ["brush"]
    # the layer grew from 8 x 8 at (4, 4) by whole tiles of its own grid
    assert la.offset == (4 - 256, 4 - 256)
    c = b.copy()
    with pytest.raises(RuntimeError):
        with c.live_stroke(c.layer(la.id), "eraser", size=10) as s:
            s.add(pts)
            raise RuntimeError("cancel")
    assert c == b
    assert b.undo()


def test_clone_masks_tips_and_picking():
    doc = Document.new(16, 8)
    src = doc.add_pixels(solid(16, 8, (0, 200, 0, 255)), "src")
    dst = doc.add_pixels(solid(16, 8, (0, 0, 0, 0)), "dst")
    doc.clone_stamp(dst, [(4.5, 4.5)], (8, 0), source=src, size=3)
    assert doc.pick(4, 4, layer=dst) == pytest.approx((0, 200 / 255, 0, 1))
    assert doc.pick(4, 4, radius=1, layer=dst)[3] > 0.5
    assert doc.pick(0, 0) == pytest.approx((0, 200 / 255, 0, 1))
    tip = imaging.Raster.from_bytes(2, 2, imaging.GREY8, bytes([255, 0, 0, 255]))
    doc.stroke(dst, [(12, 4)], color=(1, 1, 1, 1), size=4, tip=tip)
    dst.mask = imaging.LayerMask(imaging.Raster.from_bytes(16, 8, imaging.GREY8, bytes([255] * 128)), 0, 0)
    doc.erase(dst, [(2, 2)], size=2, mask=True)
    assert dst.mask.raster.tobytes()[1 * 16 + 1] < 255
    with pytest.raises(imaging.ImagingError):
        doc.pick(16, 0)
    with pytest.raises(TypeError):
        doc.stroke(dst, [(1, 1)], width=3)
    with pytest.raises(ValueError):
        doc.stroke(dst, [(1, 2, 3, 4)])
    with pytest.raises((imaging.ImagingError, data.DataError)):
        doc.stroke(dst, [(1, 1)], size=5000)
    with pytest.raises(imaging.ImagingError):
        doc.stroke(dst, [(1, float("nan"))])


def test_scripts_with_hashes():
    doc = Document.new(24, 24)
    lay = doc.add_pixels(solid(24, 24, (255, 255, 255, 255)), "paper")
    start = doc.copy()
    doc.history_on()
    with doc.record(hashes=True) as rec:
        doc.stroke(lay, [(2, 2), (20, 20)], color=(0, 0, 1, 1), size=5)
        with doc.live_stroke(lay, "eraser", size=3) as s:
            s.add([(20, 2), (2, 20)])
    script = rec.script
    assert script.has_hashes
    text = script.to_text()
    assert text.count('"hash"') == 2 and '"stroke"' in text
    back = Script.from_text(text)
    other = start.copy()
    back.play(other)
    assert other == doc
    # a script painting otherwise is caught at its step
    bad = Script.from_text(text.replace('"size": 5', '"size": 6'))
    with pytest.raises(data.DataError) as e:
        bad.play(start.copy())
    assert "differ from the recording" in str(e.value)
    bad.drop_hashes()
    assert not bad.has_hashes
    bad.play(start.copy())
