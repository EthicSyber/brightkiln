"""Session scripts from Python (`Document.record`, `Script`, 0.34 2a2): a session recorded and played back gives
the same document, through text and files beside the script; errors carry their position."""
import pytest

from brightkiln import data, imaging
from brightkiln.imaging import Document, LayerMask


def solid(w, h, rgba):
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(rgba) * (w * h))


def session(doc):
    paper = doc.add_pixels(solid(60, 40, (20, 40, 60, 255)), "paper")
    g = doc.add_group("g")
    dot = doc.add_pixels(solid(5, 5, (250, 0, 0, 255)), "dot", x=10, y=10, parent=g)
    with doc.step("stroke"):
        for k in range(10):
            paper.write(bytes([255, 255, 255, 255]) * 4, rect=(5 + k, 20, 2, 2))
    for o in (0.8, 0.6, 0.4):
        with doc.step("slider", merge="opacity"):
            dot.opacity = o
    dot.mask = LayerMask(solid(5, 5, (128, 128, 128, 255)).convert(imaging.GREY8), 10, 10)
    dot.write_mask(bytes([255]), rect=(2, 2, 1, 1))
    with pytest.raises(RuntimeError):
        with doc.step("cancelled"):
            doc.add_group("gone")
            raise RuntimeError("stop")
    doc.add_adjustment({"invert": {}}, "inv")
    doc.depth = 16
    doc.undo()
    doc.undo()
    doc.redo()
    g.duplicate()


def test_a_session_plays_back_to_the_same_document(tmp_path):
    doc = Document.new(60, 40)
    start = doc.copy()
    doc.history_on()
    with doc.record() as rec:
        assert doc.recording
        session(doc)
    assert not doc.recording
    s = rec.script
    assert s.canvas == (60, 40, 8) and len(s) > 0
    played = start.copy()
    s.play(played)
    assert played == doc
    text = s.to_text()
    assert text.count("write_pixels") == 1 and '"skip_ids": 1' in text
    back = imaging.Script.from_text(text)
    assert back.to_text() == text
    path = tmp_path / "session.json"
    s.save(path, files=True)
    assert (tmp_path / "pixels" / "0001.png").exists()
    fresh = imaging.Script.load(path).new_document()
    fresh.history_on()
    imaging.Script.load(path).play(fresh)
    assert fresh == doc
    while fresh.undo():
        pass
    assert fresh == start


def test_errors_and_checks():
    with pytest.raises(data.DataError) as e:
        imaging.Script.from_text('{"format": "brightkiln_session", "version": 1,\n'
                                 ' "canvas": {"width": 8, "height": 8, "depth": 8}, "entries": ["jump"]}')
    assert (e.value.line, e.value.column) == (2, 63) and "unknown entry" in str(e.value)
    s = imaging.Script.from_text('{"format": "brightkiln_session", "version": 1,\n'
                                 ' "canvas": {"width": 8, "height": 8, "depth": 8}, "entries": ["undo"]}')
    doc = Document.new(8, 8)
    with pytest.raises(data.DataError) as e:
        s.play(doc)
    assert "entries[0]: undo: there is no step to undo" in str(e.value)
    with pytest.raises(data.DataError):
        s.play(Document.new(9, 8))
    with pytest.raises(TypeError):
        s.play("not a document")
    with pytest.raises(TypeError):
        imaging.Script()
    with pytest.raises(imaging.InvalidError):
        doc.take_script()
