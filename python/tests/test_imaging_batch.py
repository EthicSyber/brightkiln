"""brightkiln.imaging pipelines and batch runs: Pipeline built from steps and text, applied; custom steps of
Python code (also on the run's worker threads, and their exceptions); Batch with inputs in memory and in folders,
run with on_item in item order, cancelling from it and from a Control, the progress counts, exceptions in
on_item; reports and their text; and no handles left behind."""
import gc
import json
import os
import threading

import pytest

from brightkiln import _L, imaging
from brightkiln.data import DataError
from brightkiln.imaging import Batch, Meta, Pipeline, Raster


def photo(w=23, h=17, seed=0):
    px = bytearray()
    for y in range(h):
        for x in range(w):
            px += bytes(((x * 7 + y + seed) & 255, (y * 11) & 255, (x * y) & 255, 255))
    return Raster.from_bytes(w, h, imaging.RGBA8, bytes(px))


def live():
    return (_L.bk_img_raster_live_handles(), _L.bk_img_meta_live_handles(), _L.bk_img_pipeline_live_handles(),
            _L.bk_img_batch_live_handles(), _L.bk_img_report_live_handles(), _L.bk_img_sources_live_handles())


def test_pipelines_from_steps_and_text():
    p = Pipeline([{"resize": {"long_edge": 10}}]).then("invert").then("meta", set_text={"key": "T", "value": "v"})
    assert len(p) == 3 and p.names() == ["resize", "invert", "meta"]
    assert p[0] == {"resize": {"long_edge": 10}} and p[-1] == {"meta": {"set_text": {"key": "T", "value": "v"}}}
    r = photo()
    want = r.resize(long_edge=10).invert()
    assert p.apply(r) == want
    out, m = p.apply(r, meta=Meta())
    assert out == want and [t.value for t in m.text] == ["v"]
    text = p.to_text()
    assert text.startswith('{\n  "format": "brightkiln_pipeline",') and Pipeline.from_text(text).to_text() == text
    del p[1]
    assert p.names() == ["resize", "meta"]
    p.insert(0, '{"auto_orient": {}}')
    assert p.names()[0] == "auto_orient"
    with pytest.raises(IndexError):
        del p[9]
    with pytest.raises(DataError):
        Pipeline.from_text('{"format": "brightkiln_pipeline", "version": 4, "steps": []}')
    with pytest.raises(DataError):
        p.append({"blur": {}})


def test_pictures_by_value_and_by_name(tmp_path):
    logo = Raster.new(4, 3, imaging.RGBA8)
    logo.fill((1, 0, 0, 1))
    p = Pipeline([{"overlay": {"image": logo, "anchor": "top_left"}}])
    assert p.apply(photo())[0, 0] == (1.0, 0.0, 0.0, 1.0)
    text = p.to_text()
    assert '"image": "@0"' in text
    q = Pipeline.from_text(text, pictures={"@0": logo})
    assert q.apply(photo()) == p.apply(photo())
    imaging.save(tmp_path / "logo.png", logo)
    f = Pipeline.from_text('{"format": "brightkiln_pipeline", "version": 1, "steps": '
                           '[{"overlay": {"image": "logo.png", "anchor": "top_left"}}]}', base=str(tmp_path))
    assert f.apply(photo()) == p.apply(photo())
    f.save(tmp_path / "p.json")
    assert Pipeline.load(tmp_path / "p.json").to_text(base=str(tmp_path)) == f.to_text(base=str(tmp_path))


def test_apply_options_and_animations():
    a = imaging.Animation(8, 8)
    for k in range(3):
        a.append(imaging.Frame(photo(8, 8, k), delay_ms=40))
    p = Pipeline().then("invert")
    b = p.apply_animated(a)
    assert len(b) == 3 and b[1].raster == a.canvases()[1].invert()
    with pytest.raises(imaging.LimitError):
        p.apply_animated(a, limits={"max_animation_bytes": 10})
    with pytest.raises(DataError):
        p.apply(photo(), limit={})


def test_custom_steps():
    def half(r, m):
        return r.resize_by(sx=0.5, sy=0.5)

    p = Pipeline().custom(half, name="half").then("invert")
    assert p.names() == ["half", "invert"]
    assert p.apply(photo()) == photo().resize_by(sx=0.5, sy=0.5).invert()
    with pytest.raises(DataError):
        p.to_text()
    p2 = Pipeline().custom(lambda r, m: None)
    assert p2.apply(photo()) == photo()

    def with_meta(r, m):
        m.add_text("Done", "yes")
        return r, m

    out, m = Pipeline().custom(with_meta).apply(photo(), meta=Meta())
    assert [(t.key, t.value) for t in m.text] == [("Done", "yes")]

    def boom(r, m):
        raise RuntimeError("no luck")

    with pytest.raises(imaging.InvalidError) as e:
        Pipeline().custom(boom, name="boom").apply(photo())
    assert str(e.value) == "step 0 (boom): RuntimeError: no luck"

    def limited(r, m):
        raise imaging.LimitError("too big", "limit", None)

    with pytest.raises(imaging.LimitError):
        Pipeline().custom(limited).apply(photo())
    with pytest.raises(imaging.InvalidError) as e:
        Pipeline().custom(lambda r, m: 3, name="three").apply(photo())
    assert str(e.value) == "step 0 (three): TypeError: custom step 'three' must return a Raster, (Raster, Meta) or None, not int"
    with pytest.raises(TypeError):
        Pipeline().custom(3)


def test_memory_batches_on_item_and_custom_steps_on_threads():
    seen_threads = set()
    lock = threading.Lock()
    two = threading.Event()  # the first thread waits here for a second: on its own it could be done with all six images

    def tag(r, m):
        with lock:
            seen_threads.add(threading.get_ident())
            if len(seen_threads) >= 2:
                two.set()
        two.wait(30)
        return r.invert()

    p = Pipeline().then("resize", scale=0.5).custom(tag, name="tag")
    b = Batch(p)
    for k in range(6):
        if k % 2:
            b.add_input(imaging.encode(photo(20 + k, 10, k), "qoi"), name=f"b{k}.qoi")
        else:
            b.add_input(photo(20 + k, 10, k), name=f"r{k}.png")
    assert b.input_count == 6
    order = []
    c = imaging.Control(threads=3)
    rep = b.run(control=c, on_item=lambda it: order.append((it.index, it.status, it.name)), in_flight=3)
    assert [o[0] for o in order] == list(range(6)) and all(o[1] == "done" for o in order)
    assert rep.summary == "6 items: 6 done" and rep.totals.done == 6 and not rep.cancelled and rep.error is None
    assert len(seen_threads) >= 2 and threading.get_ident() not in seen_threads
    for k, it in enumerate(rep.items):
        o = it.outputs[0]
        assert o.data is not None and len(o.data) == o.size and o.path is None
        want = photo(20 + k, 10, k).resize(scale=0.5).invert()
        assert imaging.decode(o.data).raster == want.convert(imaging.decode(o.data).raster.format)
    pr = c.progress
    assert (pr.total, pr.finished, pr.done) == (6, 6, 6)
    # cancelled from on_item; then from the control
    rep = b.run(on_item=lambda it: it.index == 1)
    assert rep.cancelled and rep.totals.done == 2
    c.cancel()
    with pytest.raises(imaging.Cancelled):
        b.run(control=c)
    c.reset()

    # an exception in on_item: the run stops, and the exception comes back with the report
    def bad(it):
        if it.index == 2:
            raise KeyError("stop")

    with pytest.raises(KeyError) as e:
        b.run(on_item=bad)
    assert e.value.report.cancelled and e.value.report.totals.done == 3
    # a failing custom step: the item's error
    b.pipeline = Pipeline().custom(lambda r, m: 1 / 0, name="div")
    rep = b.run()
    assert rep.totals.failed == 6
    it = rep.items[0]
    assert it.status == "failed" and it.error_kind == "invalid" and it.step == 0
    assert it.error == "step 0 (div): ZeroDivisionError: division by zero"


def test_folder_batches_and_report_text(tmp_path):
    (tmp_path / "in").mkdir()
    for k in range(3):
        imaging.save(tmp_path / "in" / f"p{k}.png", photo(12 + k, 9, k))
    b = Batch(Pipeline().then("invert"), output={"folder": {"path": "out", "template": "{stem}.qoi"}},
              inputs=[{"folder": {"path": "in"}}], base=str(tmp_path))
    plan = b.run(dry_run="plan")
    assert plan.totals.planned == 3 and not (tmp_path / "out").exists()
    rep = b.run()
    assert sorted(os.listdir(tmp_path / "out")) == ["p0.qoi", "p1.qoi", "p2.qoi"]
    assert rep.items[0].path.endswith("p0.png") and rep.items[0].outputs[0].path.endswith("p0.qoi")
    doc = json.loads(rep.to_text(base=str(tmp_path)))
    assert (doc["format"], doc["version"], doc["error_kind"]) == ("brightkiln_report", 1, None)
    assert doc["items"][0]["path"] == "in/p0.png" and doc["items"][0]["error_kind"] is None
    rep.save(tmp_path / "report.json")
    assert json.load(open(tmp_path / "report.json")) == doc
    text = b.to_text(base=str(tmp_path))
    assert json.loads(text)["inputs"] == [{"folder": {"path": "in"}}]
    b.save(tmp_path / "job.json")
    again = Batch.load(tmp_path / "job.json")
    assert again.to_text(base=str(tmp_path)) == text
    # existing files: an error per item
    rep = b.run()
    assert rep.totals.failed == 3 and rep.items[0].error_kind == "invalid" and rep.items[0].error.endswith("p0.qoi exists")
    b.add_input(b"x", name="mem.png")
    with pytest.raises(DataError):
        b.to_text()
    with pytest.raises(TypeError):
        b.add_input(b"x")
    with pytest.raises(DataError):
        b.run(threads=2)


def test_no_handles_left_behind():
    gc.collect()
    before = live()
    for _ in range(2):
        p = Pipeline().then("invert").custom(lambda r, m: r)
        b = Batch(p)
        b.add_input(photo(), name="a.png")
        b.run(on_item=lambda it: None)
        p.apply(photo(), meta=Meta())
        p.copy()
        b.copy()
        b.pipeline
    del p, b
    gc.collect()
    assert live() == before
    assert not imaging._HELD
