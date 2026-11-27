"""A document's history from Python (`Document.history_on`, `undo`, `redo`, `step`, 0.34 2a1): every change made
with the history on can be undone and redone, steps group and merge, a failed `with` block is cancelled, the
limits hold, and the undone tiles are marked for a renderer."""
import random

import pytest

from brightkiln import imaging
from brightkiln.imaging import Document, LayerMask


def solid(w, h, rgba):
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(rgba) * (w * h))


def noise(w, h, seed):
    r = random.Random(seed)
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(r.randrange(256) for _ in range(w * h * 4)))


def test_changes_undo_and_redo():
    doc = Document.new(300, 200)
    doc.history_on()
    start = doc.copy()
    states = [doc.copy()]
    paper = doc.add_pixels(noise(300, 200, 1), "paper")
    states.append(doc.copy())
    g = doc.add_group("g")
    states.append(doc.copy())
    dot = doc.add_pixels(solid(20, 20, (0, 200, 0, 255)), "dot", x=200, y=100, parent=g)
    states.append(doc.copy())
    for change in (lambda: setattr(dot, "opacity", 0.5), lambda: setattr(dot, "blend", "multiply"),
                   lambda: setattr(dot, "offset", (10, 20)), lambda: setattr(g, "pass_through", True),
                   lambda: setattr(dot, "mask", LayerMask(solid(4, 4, (90, 90, 90, 255)).convert(imaging.GREY8),
                                                          200, 100)),
                   lambda: dot.write_mask(bytes([255] * 4), rect=(0, 0, 2, 2)),
                   lambda: setattr(paper, "name", "the paper"), lambda: dot.move(None),
                   lambda: dot.duplicate(), lambda: setattr(doc, "depth", 16),
                   lambda: doc.add_adjustment({"invert": {}}), lambda: paper.remove()):
        change()
        states.append(doc.copy())
    h = doc.history
    assert h.on and not h.in_step and (h.undo_steps, h.redo_steps) == (len(states) - 1, 0)
    assert h.undo_name == "remove layer" and h.redo_name is None
    assert [s.name for s in h.steps][:6] == ["add layer", "add layer", "add layer", "edit layer", "edit layer",
                                             "edit layer"]
    assert h.bytes == sum(s.bytes for s in h.steps) and h.bytes > 0
    for k in range(len(states) - 2, -1, -1):
        assert doc.undo()
        assert doc == states[k], k
    assert not doc.undo() and doc == start
    for k in range(1, len(states)):
        assert doc.redo()
        assert doc == states[k], k
    assert not doc.redo()


def test_steps_group_merge_and_cancel():
    doc = Document.new(8, 8)
    doc.history_on()
    a = doc.add_pixels(solid(4, 4, (200, 0, 0, 255)), "a")
    with doc.step("two changes"):
        a.opacity = 0.5
        a.name = "b"
        assert doc.history.in_step
    for o in (0.4, 0.3, 0.2):
        with doc.step("slider", merge="opacity"):
            a.opacity = o
    names = [s.name for s in doc.history.steps]
    assert names == ["add layer", "two changes", "slider"]
    before = doc.copy()
    with pytest.raises(RuntimeError):
        with doc.step("fails"):
            a.remove()
            raise RuntimeError("stop")
    assert doc == before and doc.history.undo_steps == 3
    assert doc.undo() and a.opacity == 0.5
    assert doc.history.redo_name == "slider"
    a.visible = False  # a new change: nothing left to redo
    assert doc.history.redo_steps == 0
    with pytest.raises(imaging.ImagingError):
        doc.end_step()
    with pytest.raises(imaging.ImagingError):
        doc.cancel_step()


def test_limits_and_switching_off():
    doc = Document.new(512, 512)
    doc.history_on(max_bytes=600_000, max_steps=100)
    layers = [doc.add_pixels(noise(256, 256, k)) for k in range(4)]
    for layer in layers:
        layer.remove()  # each keeps a 256 KiB tile
        assert doc.history.bytes <= 600_000
    assert doc.history.undo_steps == 2
    doc.history_on(max_bytes=100_000)
    assert (doc.history.undo_steps, doc.history.oversize) == (0, 1)
    doc.history_on(max_steps=1)
    doc.add_group("a")
    doc.add_group("b")
    assert doc.history.undo_steps == 1
    doc.clear_history()
    assert doc.history.undo_steps == 0
    doc.history_off()
    doc.add_group("c")
    assert not doc.history.on and doc.history.undo_steps == 0 and not doc.undo()


def test_undo_marks_what_it_changes():
    doc = Document.new(600, 300)
    doc.history_on()
    doc.add_pixels(noise(600, 300, 3), "paper")
    dot = doc.add_pixels(solid(8, 8, (255, 255, 255, 255)), "dot", x=400, y=10)
    view = imaging.Renderer()
    view.render(doc)
    stamp = doc.stamp
    assert doc.undo()
    assert doc.changed_since(stamp) == [(256, 0, 256, 256)]
    assert view.render(doc).tobytes() == doc.flatten().tobytes()
    assert view.tiles_drawn == 7
    del dot
