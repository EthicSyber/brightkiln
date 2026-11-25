"""brightkiln.imaging operations (5c): Raster.apply and the step methods made from the step table, pictures given
as rasters, indexing and dithering through convert, option errors with their place, the control's threads and
cancel flag; blending, compositing, histograms, auto settings, edges and palettes (5c2); and no handles left
behind."""
import gc
import threading
import time

import pytest

from brightkiln import _L, imaging
from brightkiln.data import DataError
from brightkiln.imaging import Meta, PixelFormat, Raster


def photo(w=23, h=17):
    px = bytearray()
    for y in range(h):
        for x in range(w):
            px += bytes(((x * 7 + y) & 255, (y * 11) & 255, (x * y) & 255, (255 - x * 3) & 255))
    return Raster.from_bytes(w, h, imaging.RGBA8, bytes(px))


def live():
    return (_L.bk_img_raster_live_handles(), _L.bk_img_meta_live_handles(), _L.bk_img_sources_live_handles())


def test_the_step_table_is_the_library_s():
    assert imaging.step_names() == imaging._STEPS
    for name in imaging._STEPS:
        if name in ("convert", "meta"):
            continue
        m = getattr(Raster, name)
        assert m.__name__ == name and name in m.__doc__
    # convert stays the 5a method; meta has no method
    assert Raster.convert.__qualname__ == "Raster.convert" and not hasattr(Raster, "meta")


def test_methods_are_apply():
    r = photo()
    assert r.gaussian_blur(sigma_x=2) == r.apply({"gaussian_blur": {"sigma_x": 2}})
    assert r.apply('{"gaussian_blur": {"sigma_x": 2}}') == r.gaussian_blur(sigma_x=2.0)
    small = r.resize(long_edge=10, only_shrink=True)
    assert small.size == (10, 7)
    assert r.resize(long_edge=100, only_shrink=True) == r
    assert r.orient(orientation="rotate90").size == (17, 23)
    assert r.transform(moves=[{"rotate": 90}]) == r.orient(orientation="rotate90")
    assert r.transform(matrix=[1, 0, 0, 0, 1, 0]) == r
    assert r.resize_by(sx=0.5, sy=2).size == (12, 34)
    assert r.crop_subpixel(x=0, y=0, width=5, height=4) == r.crop(rect=[0, 0, 5, 4])
    a = r.alpha_to_grey()
    assert a.format == imaging.GREY8 and a.tobytes() == bytes(r.tobytes()[3::4])
    back = r.set_alpha(value=1).alpha_from_grey(grey=a)
    assert back == r
    # the input never changes
    assert r == photo()


def test_metadata_out_when_given():
    r = photo()
    m = Meta()
    m.orientation = 6
    out, m2 = r.auto_orient(meta=m)
    assert out.size == (17, 23) and m2.orientation == 1 and m.orientation == 6
    out, m3 = r.apply({"meta": {"set_text": {"key": "Title", "value": "café"}}}, meta=m)
    assert out == r and [(t.key, t.value) for t in m3.text] == [("Title", "café")]
    with pytest.raises(TypeError):
        r.invert(meta="no")


def test_pictures_and_data_are_given_as_values():
    r = photo()
    logo = Raster.new(5, 3, imaging.RGBA8)
    logo.fill((1, 0, 0, 1))
    out = r.overlay(image=logo, anchor="top_left")
    assert out[0, 0] == (1.0, 0.0, 0.0, 1.0) and out[5, 0] == r[5, 0]
    mask = Raster.new(5, 3, imaging.GREY8)
    mask[1, 1] = (1, 1, 1)
    out = r.overlay(image=logo, anchor="top_left", mask={"image": mask})
    assert out[1, 1] == (1.0, 0.0, 0.0, 1.0) and out[0, 0] == r[0, 0]
    m = Meta()
    icc = bytes(range(200))
    _, m2 = r.apply({"meta": {"set_icc": {"file": icc, "name": "mine"}}}, meta=m)
    assert m2.icc == ("mine", icc)
    # a name instead of a raster is refused: pictures come only from values given
    with pytest.raises(DataError) as e:
        r.alpha_from_grey(grey="g.png")
    assert "no picture or data named \"g.png\" was given" in str(e.value)
    assert imaging.normalize_step({"alpha_from_grey": {"grey": r.alpha_to_grey(), "light": "auto"}}) == \
        '{"alpha_from_grey": {"grey": "@0"}}'


def test_index_and_dither():
    r = photo()
    pal = [(0, 0, 0), (255, 255, 255, 255), (255, 0, 0)]
    ix = r.index(pal)
    assert ix.format == imaging.INDEXED8 and ix.palette == [(0, 0, 0, 255), (255, 255, 255, 255), (255, 0, 0, 255)]
    assert ix == r.convert(imaging.INDEXED8, palette=[[0, 0, 0, 255], [255, 255, 255, 255], [255, 0, 0, 255]])
    fs = {"diffusion": {"kernel": "floyd_steinberg", "serpentine": True}}
    assert r.index(pal, dither=fs) == r.apply({"convert": {"format": {"mode": "indexed", "depth": "u8"},
                                                           "palette": [[0, 0, 0, 255], [255, 255, 255, 255],
                                                                       [255, 0, 0, 255]], "dither": fs}})
    g = r.convert(PixelFormat("grey", "u16"))
    assert g.dither(imaging.GREY8, {"ordered": {"size": 4}}) == g.convert(imaging.GREY8,
                                                                          dither={"ordered": {"size": 4}})
    q = r.quantize(colors=4)
    assert q.format == imaging.INDEXED8 and len(q.palette) <= 4


def test_errors():
    r = photo()
    with pytest.raises(DataError) as e:
        r.gaussian_blur(sigma=2)
    assert e.value.line == 1 and "unknown key \"sigma\"" in str(e.value)
    with pytest.raises(DataError):
        r.apply({"blur": {}})
    with pytest.raises(DataError):
        r.resize_by(sx=0, sy=1)
    with pytest.raises(imaging.InvalidError) as e:
        r.crop(rect=[500, 0, 5, 5])
    assert str(e.value).endswith("the crop region holds no part of the image")
    with pytest.raises(TypeError):
        r.apply({"invert": {}, "gamma": {}})
    with pytest.raises(TypeError):
        r.apply(["invert"])
    with pytest.raises(ValueError):
        r.gamma(gamma=float("nan"))
    with pytest.raises(TypeError):
        r.gamma(gamma=object())


def test_controls_threads_and_cancel():
    r = photo(400, 300)
    one = r.gaussian_blur(sigma_x=3, control=imaging.Control(threads=1))
    assert one == r.gaussian_blur(sigma_x=3, control=imaging.Control(threads=4)) == r.gaussian_blur(sigma_x=3)
    c = imaging.Control()
    c.cancel()
    with pytest.raises(imaging.Cancelled):
        r.invert(control=c)
    c.reset()
    # error diffusion runs on one thread, row by row, checking the flag before each row: on 9 MP it takes far
    # longer than the 20 ms before the flag is set, on any machine (a blur on all cores can finish first)
    big = photo(300, 300).resize(exact=[3000, 3000], sampler="nearest")
    stucki = {"diffusion": {"kernel": "stucki", "serpentine": False}}
    timer = threading.Timer(0.02, c.cancel)
    timer.start()
    start = time.monotonic()
    with pytest.raises(imaging.Cancelled):
        big.index([(0, 0, 0), (255, 255, 255), (255, 0, 0)], dither=stucki, control=c)
    timer.join()
    assert time.monotonic() - start < 30


def test_threads_share_rasters():
    r = photo(200, 150)
    want = r.unsharp_mask(amount=2)
    got = []

    def work():
        got.append(r.unsharp_mask(amount=2))

    ts = [threading.Thread(target=work) for _ in range(4)]
    for t in ts:
        t.start()
    for t in ts:
        t.join()
    assert got == [want] * 4


def test_no_handles_left_behind():
    gc.collect()
    before = live()
    r = photo()
    logo = Raster.new(5, 3, imaging.RGBA8)
    for _ in range(3):
        r.overlay(image=logo)
        r.apply({"meta": "strip_all"}, meta=Meta())
        with pytest.raises(DataError):
            r.alpha_from_grey(grey=logo, light="dim")
        with pytest.raises(imaging.InvalidError):
            r.alpha_from_grey(grey=logo)
    del r, logo
    gc.collect()
    assert live() == before


# ---- two images and data out (5c2) ----

def test_blend_and_composite():
    a, b = photo(), photo().invert()
    assert imaging.blend(a, b) == imaging.composite(a, b)
    m = imaging.blend(a, b, "multiply", light="linear")
    assert m.size == a.size and m != a
    with pytest.raises(imaging.InvalidError):
        imaging.blend(a, photo(5, 4))
    with pytest.raises(DataError):
        imaging.blend(a, b, "dodge")
    logo = Raster.new(5, 3, imaging.RGBA8)
    logo.fill((1, 0, 0, 1))
    assert imaging.composite(a, logo, x=2, y=1) == a.overlay(image=logo, anchor="top_left", x=2, y=1)
    mask = Raster.new(5, 3, imaging.GREY8)
    mask[0, 0] = (1, 1, 1)
    out = imaging.composite(a, logo, mask=mask)
    assert out[0, 0] == (1.0, 0.0, 0.0, 1.0) and out[1, 0] == a[1, 0]
    assert imaging.composite(a, logo, mask={"image": mask, "channel": "grey"}) == out
    with pytest.raises(TypeError):
        imaging.composite(a, "logo")


def test_histograms():
    r = photo()
    h = imaging.histogram(r, numpy=False, luma=True)
    assert h.depth == "u8" and h.pixels == 23 * 17 and len(h.channels) == 4 and h.luma is not None
    assert all(len(c.bins) == 256 and sum(c.bins) == c.total == h.pixels for c in h.channels)
    raw = r.tobytes()
    assert h.channels[3].bins[255 - 3 * 5] == sum(1 for v in raw[3::4] if v == 240)
    f = r.convert(imaging.RGBA_F32)
    hf = imaging.histogram(f, numpy=False, bins=8, range=(0.25, 0.75))
    assert hf.depth == "f32" and hf.range == (0.25, 0.75) and len(hf.channels[0].bins) == 8
    assert hf.channels[0].below + hf.channels[0].above + sum(hf.channels[0].bins) == hf.pixels
    with pytest.raises(DataError):
        imaging.histogram(r, bins=0)
    np = pytest.importorskip("numpy")
    hn = imaging.histogram(r, luma=True)
    assert isinstance(hn.channels[0].bins, np.ndarray) and hn.channels[0].bins.dtype == np.uint64
    assert list(hn.luma.bins) == h.luma.bins


def test_auto_settings_and_edges():
    r = photo()
    s = imaging.auto_levels_settings(r, clip=0.02)
    assert list(s) == ["levels"] and r.apply(s) == r.auto_levels(clip=0.02)
    c = imaging.auto_contrast_settings(r)
    assert r.apply(c) == r.auto_contrast()
    mag, d = imaging.edges(r)
    assert d is None and mag == r.detect_edges()
    mag, d = imaging.edges(r, operator="sobel", direction=True)
    assert d.format == PixelFormat("grey", "f32") and d.size == r.size
    with pytest.raises(DataError):
        imaging.edges(r, operator="laplacian", direction=True)


def test_palettes():
    r = photo()
    p = imaging.quantize(r, colors=8)
    assert 1 <= len(p) <= 8 and all(len(c) == 4 for c in p)
    assert r.quantize(colors=8).palette == p
    both = imaging.quantize([r, r.invert()], colors=16)
    assert len(both) <= 16
    assert imaging.quantize([], reserve=[[1, 2, 3, 4]]) == [(1, 2, 3, 4)]
    assert len(imaging.uniform_palette(6, 6, 6)) == 216
    g = imaging.grey_palette(4)
    assert g == [(0, 0, 0, 255), (85, 85, 85, 255), (170, 170, 170, 255), (255, 255, 255, 255)]
    with pytest.raises(imaging.InvalidError):
        imaging.uniform_palette(8, 8, 8)
    with pytest.raises(imaging.InvalidError):
        imaging.grey_palette(0)
    with pytest.raises(ValueError):
        imaging.grey_palette(-1)


def test_no_handles_left_behind_by_data_calls():
    gc.collect()
    before = live() + (_L.bk_img_histogram_live_handles(),)
    r = photo()
    for _ in range(3):
        imaging.histogram(r, numpy=False)
        imaging.composite(r, r, mask=r.alpha_to_grey())
        imaging.edges(r, direction=True)
        imaging.auto_levels_settings(r)
        imaging.quantize([r, r])
        with pytest.raises(DataError):
            imaging.composite(r, r, mask=r, op="nope")
    del r
    gc.collect()
    assert live() + (_L.bk_img_histogram_live_handles(),) == before


def test_option_kinds_of_the_operations():
    for kind, text, norm in [("blend", '{"mode": "normal"}', "{}"), ("histogram", {"bins": 8}, '{"bins": 8}'),
                             ("edges", {"operator": "sobel"}, "{}"), ("auto_levels", {"clip": 0.02}, '{"clip": 0.02}'),
                             ("quantize", {"colors": 256}, "{}"), ("composite", {"op": "xor"}, '{"op": "xor"}')]:
        assert imaging.default_options(kind) == "{}"
        assert imaging.normalize_options(kind, text) == norm
    with pytest.raises(ValueError):
        imaging.default_options("histograms")
