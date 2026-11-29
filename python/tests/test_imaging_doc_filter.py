"""Filters and previews from Python (0.34 2e): `Document.filter`, `Document.preview`, `FilterPreview` and
`Document.apply_preview`, checked against the steps run on the whole layer by `Pipeline.apply` (with nothing and
with a hard rectangle selected), the history, scripts, previews' progress, state, cancelling and staleness, and bad
values."""
import time

import pytest

from brightkiln import imaging
from brightkiln.data import DataError
from brightkiln.imaging import Document, FilterPreview, Pipeline, Script


def picture(w, h, seed=0):
    px = bytearray()
    for y in range(h):
        for x in range(w):
            px += bytes(((x * 7 + seed) % 256, (y * 13) % 256, (x * y + seed) % 256, 255))
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(px))


def doc_with_photo(w=60, h=40):
    doc = Document.new(w, h)
    photo = doc.add_pixels(picture(w, h), name="photo")
    doc.history_on()
    return doc, photo


BLUR = {"gaussian_blur": {"sigma_x": 2, "sigma_y": 2}}


def test_a_filter_with_nothing_selected_is_the_pipeline_on_the_layer():
    doc, photo = doc_with_photo()
    want = Pipeline([BLUR, {"invert": {}}]).apply(photo.pixels)
    doc.filter(photo, [BLUR, {"invert": {}}])
    assert photo.pixels.tobytes() == want.tobytes()
    assert [s.name for s in doc.history.steps] == ["filter"]
    doc.undo()
    assert photo.pixels.tobytes() == picture(60, 40).tobytes()


def test_inside_a_hard_selection_only():
    doc, photo = doc_with_photo()
    old = photo.pixels.tobytes()
    blurred = Pipeline([BLUR]).apply(photo.pixels).tobytes()
    doc.select_rect(10, 5, 20, 15, antialias=False)
    doc.filter(photo, BLUR)
    got = photo.pixels.tobytes()
    for y in range(40):
        for x in range(60):
            i = (y * 60 + x) * 4
            inside = 10 <= x < 30 and 5 <= y < 20
            assert got[i:i + 4] == (blurred if inside else old)[i:i + 4], (x, y)
    assert doc.history.steps[-1].name == "gaussian blur"


def test_masks_and_steps_given_every_way():
    doc, photo = doc_with_photo()
    g = imaging.Raster.from_bytes(60, 40, imaging.GREY8, bytes((x * 4) % 256 for x in range(60 * 40)))
    photo.mask = imaging.LayerMask(g, 0, 0, False, True)
    doc.filter(photo, {"median": {"radius": 1}}, mask=True)
    doc.filter(photo, Pipeline([{"sharpen": {}}]))
    doc.filter(photo, '{"posterize": {"levels": 4}}')
    assert [s.name for s in doc.history.steps][1:] == ["median", "sharpen", "posterize"]


def test_scripts_record_filters():
    doc, photo = doc_with_photo()
    start = doc.copy()
    doc.start_recording(hashes=True)
    doc.select_ellipse(5, 5, 40, 30)
    doc.filter(photo, [{"add_noise": {"seed": 3}}, BLUR])
    p = doc.preview(photo, {"unsharp_mask": {"amount": 0.8}})
    doc.apply_preview(p)
    p.close()
    s = doc.take_script()
    assert '"filter"' in s.to_text()
    back = Script.from_text(s.to_text())
    start.history_on()
    back.play(start)
    assert start == doc


def test_previews_progress_state_and_render():
    doc, photo = doc_with_photo(600, 300)
    with doc.preview(photo, BLUR, region=(0, 0, 100, 100)) as p:
        assert isinstance(p, FilterPreview)
        assert p.wait() == "done" and p.done
        assert p.progress == (1, 1)
        assert p.is_current(doc)
        shown = p.render(doc)
        assert shown.size == (600, 300)
        doc.apply_preview(p)
        assert doc.history.steps[-1].name == "gaussian blur"
        assert not p.is_current(doc)
        with pytest.raises(imaging.ImagingError):
            doc.apply_preview(p)
        with pytest.raises(imaging.ImagingError):
            p.render(doc)
    with pytest.raises(ValueError):
        p.state
    # the same pixels as the filter alone
    other, photo2 = doc_with_photo(600, 300)
    other.filter(photo2, BLUR)
    assert other.flatten().tobytes() == doc.flatten().tobytes()


def test_cancelling_and_newer_previews():
    doc, photo = doc_with_photo(700, 500)
    before = doc.flatten().tobytes()
    slow = {"median": {"radius": 10}}
    a = doc.preview(photo, slow)
    b = doc.preview(photo, slow, mask=False)
    assert a.wait() in ("cancelled", "done")
    b.cancel()
    assert b.wait(timeout=10) in ("cancelled", "done")
    if b.state == "cancelled":
        with pytest.raises(imaging.ImagingError):
            doc.apply_preview(b)
    assert doc.flatten().tobytes() == before
    assert doc.history.undo_steps == 0
    c = doc.preview(photo, slow)
    assert c.wait(timeout=0) in ("running", "done")
    t = time.time()
    c.close()  # cancels and waits for the thread
    assert time.time() - t < 30
    for p in (a, b):
        p.close()


def test_bad_values_fail_cleanly():
    doc, photo = doc_with_photo()
    group = doc.add_group("g")
    before = doc.flatten().tobytes()
    with pytest.raises(imaging.ImagingError):
        doc.filter(photo, {"resize": {"width": 5}})
    with pytest.raises(imaging.ImagingError):
        doc.filter(group, BLUR)
    with pytest.raises(imaging.ImagingError):
        doc.filter(photo, BLUR, mask=True)  # no mask
    with pytest.raises(imaging.ImagingError):
        doc.filter(photo, [])
    with pytest.raises((imaging.ImagingError, DataError)):
        doc.filter(photo, {"gaussian_blur": {"sigma_x": -1}})
    with pytest.raises((imaging.ImagingError, DataError, TypeError)):
        doc.filter(photo, {"no_such_step": {}})
    with pytest.raises(imaging.ImagingError):
        doc.preview(photo, {"auto_orient": {}})
    with pytest.raises(TypeError):
        doc.apply_preview("not a preview")
    with pytest.raises(TypeError):
        doc.preview(photo, BLUR, region=(1, 2))
    photo.locked = True
    with pytest.raises(imaging.ImagingError):
        doc.filter(photo, BLUR)
    assert doc.flatten().tobytes() == before
