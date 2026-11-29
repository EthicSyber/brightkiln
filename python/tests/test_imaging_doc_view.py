"""Canvas views and render caches from Python (0.34 3a3): `imaging.View` (size, zoom, fits, pan, the mapping, the
settings dict, polling, waiting, cancelling, threads, closing), `imaging.RenderCache` shared by documents, renderers
and views, the pyramid's levels, and the view shown on a surface, in a UI viewport and on a GPU canvas. Pixels are
checked against Rust's in `test_imaging_rust.py` (`test_views_match_rust`)."""
import gc
import threading
import time

import pytest

import brightkiln as bk
from brightkiln import imaging, ui
from brightkiln.data import DataError
from brightkiln.imaging import Document, RenderCache, Renderer, View


def picture(w, h, seed=0):
    px = bytearray()
    for y in range(h):
        for x in range(w):
            px += bytes(((x * 7 + seed) % 256, (y * 13) % 256, (x * y + seed) % 256, 255 if (x + y) % 5 else 128))
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(px))


def doc_with_photo(w=300, h=200):
    doc = Document.new(w, h)
    photo = doc.add_pixels(picture(w // 2, h // 2), name="photo")
    return doc, photo


def live():
    lib = imaging._L
    return lib.bk_img_view_live_handles(), lib.bk_img_view_live_threads(), lib.bk_img_cache_live_handles()


def test_a_view_renders_what_it_shows():
    doc, _photo = doc_with_photo()
    with View(200, 100) as v:
        assert v.size == (200, 100) and v.scale == 1.0 and v.zoom == 1.0
        v.fit(doc)
        assert v.zoom == 0.5
        r = v.render(doc)
        assert r.size == (200, 100) and r.format == imaging.RGBA8
        assert v.state == "current"
        assert v.pixels().tobytes() == r.tobytes()
        done, total = v.progress
        assert done == total
        assert v.error is None
        # the canvas point under a screen point, and back
        x, y = v.to_canvas(150, 50)
        assert v.to_screen(x, y) == (150.0, 50.0)
        assert v.to_screen_px(*v.to_canvas_px(10, 10)) == (10.0, 10.0)
        assert v.pixel_at(0, 0) == (int((0.5 - v.origin[0]) // 0.5), int((0.5 - v.origin[1]) // 0.5))


def test_zoom_steps_fits_and_pan():
    doc, photo = doc_with_photo()
    v = View(160, 120, scale=2.0)
    steps = View.zoom_steps()
    assert steps[0] == 1 / 128 and steps[-1] == 128 and 1.0 in steps
    v.update(doc)
    v.zoom_step(1)
    assert v.zoom == 2.0
    v.zoom_step(-2, anchor=(10, 10))
    assert v.zoom == 2 / 3
    v.actual_pixels()
    assert v.zoom == 0.5
    v.actual_size(anchor=(5, 5))
    assert v.zoom == 1.0
    v.zoom = 3
    assert v.zoom == 3.0
    v.set_zoom(1e9)
    assert v.zoom == 128.0
    v.fit_rect(doc, (10, 10, 40, 30))
    assert v.zoom == min(160 / (40 * 2), 120 / (30 * 2))
    assert not v.fit_selection(doc)
    doc.select_rect(0, 0, 50, 20)
    assert v.fit_selection(doc)
    before = v.origin
    v.pan_by(3, -2)
    assert v.origin != before
    v.origin = (-10, 4)
    v.set_size(100, 80)
    assert v.size == (100, 80) and v.scale == 2.0
    v.set_size(100, 80, 1.0)
    assert v.scale == 1.0
    v.close()
    v.close()
    with pytest.raises(ValueError):
        v.zoom
    del photo


def test_settings_round_trip_as_a_dict():
    doc, photo = doc_with_photo()
    v = View(50, 40)
    assert v.settings == imaging.VIEW_DEFAULTS
    s = dict(imaging.VIEW_DEFAULTS)
    s.update(checker_size=4, edge=None, pixel_grid=None, grid={"spacing": 10, "subdivisions": 2},
             outline={"static": [1, 2, 3]}, bounds=photo, guides=[{"vertical": 1.5}, {"horizontal": 2}])
    v.settings = s
    got = v.settings
    assert got["bounds"] == photo.id
    assert got["grid"] == {"spacing": 10, "subdivisions": 2}
    assert got["outline"] == {"static": [1, 2, 3]}
    assert got["guides"] == [{"vertical": 1.5}, {"horizontal": 2}]
    assert got["edge"] is None and got["pixel_grid"] is None
    v.settings = got
    assert v.settings == got
    # a dict leaves out what it does not change: defaults
    v.settings = {"outline": "none"}
    assert v.settings == dict(imaging.VIEW_DEFAULTS, outline="none")
    v.configure(background=[1, 2, 3])
    assert v.settings["outline"] == "none" and v.settings["background"] == [1, 2, 3]
    with pytest.raises(TypeError):
        v.configure(colour=[1, 2, 3])
    with pytest.raises(DataError) as e:
        v.settings = {"checker_size": 0.5}
    assert e.value.column == 18
    with pytest.raises(DataError):
        v.settings = {"outline": "dots"}
    with pytest.raises(DataError):
        v.settings = {"guides": [{"diagonal": 2}]}
    with pytest.raises(ValueError):
        v.settings = {"guides": [{"vertical": float("nan")}]}
    with pytest.raises(TypeError):
        v.settings = [1]
    assert v.settings["background"] == [1, 2, 3]  # nothing changed
    v.ants_phase = 13
    assert v.ants_phase == 5
    v.render(doc)


def big():
    doc = Document.new(2400, 1800, depth=16)
    for k in range(4):
        r = imaging.Raster.new(1800 - k * 300, 1400 - k * 200)
        r.fill((k / 4, 1 - k / 4, 0.5, 0.6 + k / 10))
        doc.add_pixels(r, name=f"part {k}", x=k * 150, y=k * 100)
    return doc


def test_polling_waiting_cancelling_from_other_threads():
    doc = big()
    v = View(1600, 1200)
    v.threads = 1
    v.set_zoom(0.37)
    v.update(doc)
    assert v.wait(timeout=0) in ("working", "current")
    t = threading.Timer(0.02, v.cancel)
    t.start()
    start = time.monotonic()
    assert v.wait() in ("working", "current")
    t.join()
    assert time.monotonic() - start < 60
    # other calls work while another thread waits; a newer update ends that wait
    v.update(doc)
    got = []
    w = threading.Thread(target=lambda: got.append(v.wait()))
    w.start()
    for _ in range(10):
        v.progress
        time.sleep(0.001)
    v.set_zoom(0.5)
    v.update(doc)
    w.join()
    assert got[0] in ("working", "current")
    assert v.wait() == "current"
    exact = v.pixels().tobytes()
    v.close()
    with View(1600, 1200) as other:
        other.set_zoom(0.5)
        assert other.render(doc).tobytes() == exact
    # a document closed after the update: the view drew its copy
    small, _p = doc_with_photo()
    with View(100, 80) as a, View(100, 80) as b:
        want = a.render(small)
        b.update(small)
        small.close()
        assert b.wait() == "current"
        assert b.pixels().tobytes() == want.tobytes()


def test_closing_and_collection_stop_the_drawing():
    gc.collect()
    base = live()
    doc = big()
    v = View(1600, 1200)
    v.set_zoom(0.3)
    v.update(doc)
    v.close()
    assert live() == base
    v = View(1600, 1200)
    v.set_zoom(0.31)
    v.update(doc)
    del v
    gc.collect()
    assert live() == base
    with View(1600, 1200) as v:
        v.set_zoom(0.32)
        v.update(doc)
    assert live() == base
    c = RenderCache()
    del c
    gc.collect()
    assert live() == base


def test_render_caches_are_shared():
    doc, _photo = doc_with_photo(700, 520)
    dc = doc.render_cache
    assert dc.same(doc.render_cache)
    v = View(300, 200)
    assert not v.cache.same(dc)
    v.cache = dc
    assert v.cache.same(dc)
    v.render(doc)
    s0 = dc.stats
    assert s0.tiles > 0 and s0.tiles_drawn > 0 and s0.budget == imaging.CACHE_DEFAULT_BUDGET
    w = View(300, 200)
    w.cache = dc
    w.render(doc)
    s1 = dc.stats
    assert s1.tiles_drawn == s0.tiles_drawn and s1.tiles_reused > s0.tiles_reused
    c = RenderCache(budget=1 << 30)
    assert c.budget == 1 << 30
    r = Renderer(c)
    n = doc.level_count
    assert n == 11  # 700 x 520 down to 1 x 1
    assert doc.level_size(1) == (350, 260) and doc.level_size(n - 1) == (1, 1)
    with pytest.raises(imaging.InvalidError):
        doc.level_size(n)
    l0 = r.render_level(doc, 0)
    assert l0.tobytes() == doc.flatten().tobytes()
    l2 = r.render_level(doc, 2, rect=(1, 2, 50, 40))
    assert l2.size == (50, 40)
    assert Renderer().render_level(doc, 2, rect=(1, 2, 50, 40)).tobytes() == l2.tobytes()
    assert c.stats.level_tiles > 0
    with pytest.raises(imaging.InvalidError):
        r.render_level(doc, n)
    c.budget = 1000
    assert c.stats.bytes <= 1000
    dc.clear()
    assert dc.stats.tiles == 0
    doc.render_cache = c
    assert doc.render_cache.same(c)
    with pytest.raises(TypeError):
        Renderer(cache=3)
    with pytest.raises(TypeError):
        v.cache = 3


def test_shown_on_a_surface_and_in_a_ui_viewport():
    doc, _photo = doc_with_photo()
    v = View(120, 90)
    want = v.render(doc)
    s = bk.Surface((1, 1))
    v.draw(s)
    assert s.get_size() == (120, 90)
    assert s.to_bytes() == want.tobytes()
    u = ui.Ui(300, 200)
    img = u.register_image(bk.Surface((1, 1)))
    port = u.add_viewport(u.root, img)
    u.set_size(port, 120, 90)
    u.layout()
    vx, vy, _vw, _vh = u.rect(port)
    v.show(u, img)
    screen = bk.Surface((300, 200))
    u.draw(screen)
    raw = want.tobytes()
    for x, y in ((3, 4), (60, 45), (100, 80)):
        k = (y * 120 + x) * 4
        assert tuple(screen.get_at((vx + x, vy + y)))[:3] == tuple(raw[k:k + 3]), (x, y)
    with pytest.raises(TypeError):
        v.draw("no")


def test_on_a_gpu_canvas():
    from brightkiln import _imaging_doc
    if not _imaging_doc._HAS_VIEW_GPU:
        pytest.skip("the library was built without the gpu feature")
    from brightkiln import gpu
    try:
        canvas = gpu.Canvas((320, 230))
    except Exception:
        pytest.skip("no GPU adapter")
    doc, _photo = doc_with_photo()
    v = View(300, 200, scale=2.0)
    v.set_zoom(0.6)
    raw = v.render(doc).tobytes()
    v.draw_gpu(canvas, (10, 20))
    got = canvas.read()
    for x, y in ((0, 0), (150, 100), (299, 199)):
        k = (y * 300 + x) * 4
        assert tuple(got.get_at((x + 10, y + 20))) == tuple(raw[k:k + 4])


def test_bad_values_fail_cleanly():
    doc, _photo = doc_with_photo()
    for args in ((32769, 1), (10, 10, 0.0), (10, 10, float("nan")), (20000, 20000)):
        with pytest.raises((imaging.InvalidError, imaging.LimitError)):
            View(*args)
    with pytest.raises(ValueError):
        View(-1, 3)
    with pytest.raises(TypeError):
        View(1.5, 3)
    v = View(50, 40)
    for z in (float("nan"), float("inf"), 0, -2):
        with pytest.raises(imaging.InvalidError):
            v.set_zoom(z)
    with pytest.raises(imaging.InvalidError):
        v.set_zoom(2, anchor=(float("nan"), 0))
    with pytest.raises(imaging.InvalidError):
        v.pan_by(float("inf"), 0)
    with pytest.raises(TypeError):
        v.set_zoom(2, anchor=3)
    with pytest.raises(TypeError):
        v.update("doc")
    with pytest.raises(TypeError):
        v.origin = (1.5, 2)
    with pytest.raises(imaging.InvalidError):
        v.fit_rect(doc, (0, 0, 0, 5))
    with pytest.raises(imaging.LimitError):
        v.set_size(40000, 1)
    assert v.zoom == 1.0 and v.size == (50, 40)
    zero = View(0, 0)
    zero.fit(doc)
    try:
        assert zero.render(doc).size == (0, 0)
    except imaging.ImagingError:
        pass
    doc.close()
    with pytest.raises(ValueError):
        v.update(doc)
