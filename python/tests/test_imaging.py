"""brightkiln.imaging: rasters, pixels, numpy copies, metadata, decoding, encoding, probing, formats, option text
and its errors, controls, and argument checking before anything reaches C."""
import os
import threading

import pytest

from brightkiln import BrightkilnError, Surface, _L, imaging
from brightkiln.data import DataError
from brightkiln.imaging import Format, Meta, PixelFormat, Raster


def photo(w=37, h=23):
    px = bytearray()
    for y in range(h):
        for x in range(w):
            px += bytes(((x * 7 + y) & 255, (y * 11) & 255, (x * y) & 255, (255 - x * 3) & 255))
    return Raster.from_bytes(w, h, imaging.RGBA8, bytes(px))


def live():
    return (_L.bk_img_raster_live_handles(), _L.bk_img_meta_live_handles(), _L.bk_img_control_live_handles())


def test_pixel_formats():
    assert imaging.RGBA8 == PixelFormat("rgba") == ("rgba", "u8", "srgb")
    assert imaging.RGBA_F32.space == "linear" and imaging.RGBA_F32.bytes_per_pixel == 16
    assert PixelFormat("cmyk", "u16").channels == 4
    assert PixelFormat("rgb", "f32", "srgb").space == "srgb"
    for bad in [("rgbx",), ("rgb", "u12"), ("rgb", "u8", "cmy"), ("indexed", "u16")]:
        with pytest.raises(ValueError):
            PixelFormat(*bad)


def test_raster_basics():
    r = Raster.new(5, 3, imaging.RGB8)
    assert (r.size, r.width, r.height, r.format, r.byte_size) == ((5, 3), 5, 3, imaging.RGB8, 45)
    assert r.tobytes() == bytes(45)
    r.fill((1.0, 0.5, 0.0))
    assert r.tobytes()[:3] == bytes((255, 128, 0)) and r[0, 0][3] == 1.0
    r[4, 2] = (0, 0, 1, 1)
    assert r.get_pixel(4, 2) == (0.0, 0.0, 1.0, 1.0)
    c = r.copy()
    r.set_pixel(0, 0, (0, 0, 0))
    assert c != r and c[0, 0][0] == 1.0
    assert "5x3 rgb u8 srgb" in repr(r)
    with pytest.raises(imaging.InvalidError) as e:
        r[5, 0]
    assert e.value.kind == "invalid" and "outside" in str(e.value)
    with pytest.raises(TypeError):
        Raster()
    with pytest.raises(TypeError):
        Raster.new(4, 4, "rgba8")
    with pytest.raises(ValueError):
        Raster.new(-1, 4)
    with pytest.raises(TypeError):
        Raster.new(1.5, 4)
    with pytest.raises(imaging.LimitError) as e:
        Raster.new(1 << 20, 1 << 20)
    assert e.value.kind == "limit"
    r.close()
    with pytest.raises(ValueError):
        r.size
    assert "closed" in repr(r)


def test_bytes_strides_and_rectangles():
    src = photo()
    data = src.tobytes()
    assert Raster.from_bytes(37, 23, imaging.RGBA8, bytearray(data)) == src
    assert Raster.from_bytes(37, 23, imaging.RGBA8, memoryview(data)) == src
    row = 37 * 4
    padded = bytearray()
    for y in range(23):
        padded += data[y * row:(y + 1) * row] + b"\xaa" * 6
    assert Raster.from_bytes(37, 23, imaging.RGBA8, padded, stride=row + 6) == src
    # a rectangle in another format, and written back
    part = src.tobytes(imaging.RGBA_F32, (3, 2, 9, 7))
    assert len(part) == 9 * 7 * 16
    r = Raster.new(37, 23, imaging.RGBA8)
    r.write(part, imaging.RGBA_F32, (3, 2, 9, 7))
    assert r.tobytes(rect=(3, 2, 9, 7)) == src.tobytes(rect=(3, 2, 9, 7))
    with pytest.raises(imaging.InvalidError):
        Raster.from_bytes(37, 23, imaging.RGBA8, data[:-1])
    with pytest.raises(imaging.InvalidError):
        src.tobytes(rect=(30, 0, 9, 1))
    with pytest.raises(TypeError):
        Raster.from_bytes(2, 2, imaging.RGBA8, "text")


def test_palettes_and_indexed():
    r = Raster.from_bytes(4, 2, PixelFormat("indexed"), bytes([0, 1, 2, 1, 0, 0, 2, 2]))
    assert r.palette == []
    r.palette = [(0, 0, 0), (255, 0, 0, 255), (0, 255, 0, 128)]
    assert r.palette == [(0, 0, 0, 255), (255, 0, 0, 255), (0, 255, 0, 128)]
    assert r[1, 0] == (1.0, 0.0, 0.0, 1.0)
    rgba = r.convert(imaging.RGBA8)
    assert rgba.tobytes()[4:8] == bytes((255, 0, 0, 255))
    back = rgba.convert(PixelFormat("indexed"), palette=[list(c) for c in r.palette])
    assert back.tobytes() == r.tobytes()
    with pytest.raises(imaging.InvalidError):
        rgba.convert(PixelFormat("indexed"))
    with pytest.raises(ValueError):
        r.palette = [(256, 0, 0)]
    with pytest.raises(imaging.InvalidError):
        rgba.palette = [(1, 2, 3)]


def test_numpy_copies_and_edit():
    np = pytest.importorskip("numpy")
    src = photo()
    a = src.to_numpy()
    assert a.shape == (23, 37, 4) and a.dtype == np.uint8
    assert Raster.from_numpy(a) == src
    g = src.to_numpy(imaging.GREY16)
    assert g.shape == (23, 37) and g.dtype == np.uint16
    assert Raster.from_numpy(g).format == imaging.GREY16
    f = src.to_numpy(imaging.RGBA_F32, rect=(1, 1, 4, 3))
    assert f.shape == (3, 4, 4) and f.dtype == np.float32
    assert Raster.from_numpy(f).format == imaging.RGBA_F32
    # a slice that is not contiguous is copied in
    assert Raster.from_numpy(a[:, ::2]) == Raster.from_bytes(19, 23, imaging.RGBA8, np.ascontiguousarray(a[:, ::2]))
    ink = Raster.from_numpy(a, mode="cmyk")
    assert ink.format == PixelFormat("cmyk")
    r = src.copy()
    with r.edit() as px:
        px[0:5, :, 3] = 7
    assert r.to_numpy()[0:5, :, 3].max() == 7 and r != src
    with pytest.raises(RuntimeError):
        with r.edit() as px:
            px[:] = 0
            raise RuntimeError("stop")
    assert r.to_numpy()[10, 10, 0] == a[10, 10, 0]
    with pytest.raises(TypeError):
        Raster.from_numpy(np.zeros((2, 2), dtype=np.int32))
    with pytest.raises(ValueError):
        Raster.from_numpy(np.zeros((2, 2, 5), dtype=np.uint8))
    with pytest.raises(ValueError):
        Raster.from_numpy(np.zeros((2, 2, 3), dtype=np.uint8), mode="rgba")


def test_surfaces():
    s = Surface((4, 3))
    s.fill((10, 20, 30, 200))
    r = Raster.from_surface(s)
    assert r.format == imaging.RGBA8 and r.tobytes() == s.to_bytes()
    back = r.to_surface()
    assert back.to_bytes() == s.to_bytes() and back.get_size() == (4, 3)
    with pytest.raises(TypeError):
        Raster.from_surface(r)


def test_encode_decode_round_trips():
    src = photo()
    for fmt, opts in [("png", {}), ("qoi", {}), ("bmp", {"bits": "rgba"}), ("tiff", {"compression": "lzw"}),
                      ("webp", {"exact": True}), ("pnm", {})]:
        b = imaging.encode(src, fmt, **opts)
        d = imaging.decode(b)
        assert d.format is Format.get(fmt)
        assert d.raster.convert(imaging.RGBA8) == src, fmt
        assert d.warnings == []
    j = imaging.encode(src, Format.JPEG, quality=95, subsampling="4:4:4")
    assert imaging.decode(j).raster.size == (37, 23)
    lossy = imaging.encode(src, "webp", lossy={"quality": 70})
    assert imaging.probe(lossy) == imaging.Probe(Format.WEBP, 37, 23, 4, False, None)
    assert imaging.encode(src, "pfm")[:2] == b"PF"


def test_metadata():
    m = Meta()
    assert m.orientation == 1 and m.gamma is None and m.icc is None and m.exif is None and m.background is None
    m.orientation = 6
    m.gamma = 45455
    m.density = (300, 150, "inch")
    m.modified = (2026, 11, 24, 9, 5, 7)
    m.srgb_intent = "saturation"
    m.chromaticities = (31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000)
    m.significant_bits = (5, 6, 5, 8)
    m.background = ("rgb", (1, 2, 3))
    m.icc = ("house", b"\x00\x01\x02")
    m.exif = b"MM\x00*\x00\x00\x00\x08\x00\x00"
    assert (m.orientation, m.gamma, m.density, m.modified) == (6, 45455, (300, 150, "inch"), (2026, 11, 24, 9, 5, 7))
    assert (m.srgb_intent, m.significant_bits, m.background) == ("saturation", (5, 6, 5, 8), ("rgb", (1, 2, 3)))
    assert m.icc == ("house", b"\x00\x01\x02") and m.exif.startswith(b"MM")
    c = m.copy()
    assert c == m
    c.background = ("index", 3)
    assert c != m and c.background == ("index", 3)
    with pytest.raises(imaging.InvalidError):
        m.orientation = 9
    assert m.orientation == 6
    with pytest.raises(imaging.InvalidError):
        m.background = ("index", 300)
    with pytest.raises(ValueError):
        m.density = (1, 1, "furlong")
    m.icc = ("empty", b"")
    assert m.icc == ("empty", b"")
    m.icc = None
    m.exif = None
    assert m.icc is None and m.exif is None
    assert "orientation=6" in repr(m)
    # through a PNG: what PNG keeps comes back
    b = imaging.encode(photo(), "png", meta=m)
    d = imaging.decode(b, apply_orientation=False)
    # 300 x 150 per inch: PNG keeps pixels per metre (6a)
    assert d.meta.density == (11811, 5906, "meter") and d.meta.modified == (2026, 11, 24, 9, 5, 7)
    assert d.meta.orientation == 6 and d.raster.size == (37, 23)
    up = imaging.decode(b)
    assert up.raster.size == (23, 37) and up.meta.orientation == 1


def test_files(tmp_path):
    src = photo()
    for name in ["a.png", "b.jpg", "c.webp", "d.tif", "e.bmp", "f.qoi", "g.gif", "h.ppm"]:
        p = tmp_path / name
        imaging.save(p, src)
        d = imaging.open(p)
        assert d.raster.size == (37, 23)
        assert d.format is Format.from_extension(os.path.splitext(name)[1])
    imaging.save(tmp_path / "q.jpg", src, quality=50)
    assert (tmp_path / "q.jpg").read_bytes() == imaging.encode(src, "jpeg", quality=50)
    imaging.save(tmp_path / "x.dat", src, format="png")
    assert imaging.open(tmp_path / "x.dat").format is Format.PNG
    with pytest.raises(imaging.ImagingIOError) as e:
        imaging.open(tmp_path / "missing.png")
    assert isinstance(e.value, OSError) and e.value.kind == "io"
    with pytest.raises(ValueError):
        imaging.save(tmp_path / "y.unknown", src, quality=3)
    with pytest.raises(BrightkilnError):
        imaging.save(tmp_path / "y.unknown", src)


def test_errors_carry_kind_offset_and_place():
    good = imaging.encode(photo(), "png")
    bad = bytearray(good)
    bad[40] ^= 0xFF
    with pytest.raises(imaging.FormatError) as e:
        imaging.decode(bytes(bad))
    assert e.value.kind == "format" and e.value.offset is not None and f"at byte {e.value.offset}" in str(e.value)
    with pytest.raises(imaging.LimitError):
        imaging.decode(good, limits={"max_pixels": 100})
    cut = imaging.decode(good[: len(good) * 2 // 3], allow_partial=True)
    assert cut.warnings and cut.warnings[0].kind in ("format", "limit")
    with pytest.raises(DataError) as e:
        imaging.encode(photo(), "png", filter="best")
    assert (e.value.line, e.value.column, e.value.path) == (1, 20, "png.filter")
    with pytest.raises(DataError) as e:
        imaging.decode(good, threads=2)
    assert "unknown key \"threads\"" in e.value.message
    with pytest.raises(DataError):
        imaging.encode(photo(), "jpeg", quality=101)
    with pytest.raises(TypeError):
        imaging.encode(photo(), "png", filter=object())
    with pytest.raises(ValueError):
        imaging.encode(photo(), "png", filter=float("nan"))
    with pytest.raises(ValueError):
        imaging.encode(photo(), "heic")
    with pytest.raises(TypeError):
        imaging.encode(b"not a raster", "png")
    with pytest.raises(imaging.FormatError) as e:
        imaging.probe(b"nothing here at all")
    assert e.value.offset == 0


def test_formats():
    assert [f.key for f in Format.all()] == ["pnm", "png", "jpeg", "bmp", "tiff", "qoi", "webp", "gif", "psd"]
    assert Format.PNG.name == "PNG" and Format.JPEG.extension == "jpg" and str(Format.WEBP) == "webp"
    assert Format.GIF.can_animate and Format.PNG.can_encode and Format.TIFF.can_decode
    assert Format.from_extension(".JPEG") is Format.JPEG and Format.from_extension("docx") is None
    assert Format.detect(b"GIF89a") is Format.GIF and Format.detect(b"BM") is None
    assert Format.get("PNG") is Format.PNG
    assert repr(Format.QOI) == "Format.QOI"


def test_option_text():
    assert imaging.default_options("open") == "{}"
    assert imaging.default_options("encode", "png") == '{"png": {}}'
    assert imaging.default_options("encode", Format.QOI) == '"qoi"'
    assert imaging.normalize_options("open", {"page": 1, "strict": False}) == '{"page": 1}'
    assert imaging.normalize_options("convert", '{"luma_linear": false}') == "{}"
    with pytest.raises(DataError):
        imaging.normalize_options("encode", '{"jpge": {}}')
    with pytest.raises(ValueError):
        imaging.default_options("encode")
    with pytest.raises(ValueError):
        imaging.normalize_options("steps", "{}")


def test_controls_and_threads():
    src = photo()
    ctl = imaging.Control()
    assert ctl.threads == 0 and not ctl.cancelled
    one = imaging.encode(src, "webp", lossy={"quality": 75})
    for t in (1, 2, 8):
        ctl.threads = t
        assert imaging.encode(src, "webp", control=ctl, lossy={"quality": 75}) == one
        assert imaging.decode(one, control=ctl).raster == imaging.decode(one).raster
    t = threading.Thread(target=ctl.cancel)
    t.start()
    t.join()
    assert ctl.cancelled
    with pytest.raises(imaging.Cancelled) as e:
        imaging.encode(src, "png", control=ctl)
    assert e.value.kind == "cancelled"
    with pytest.raises(imaging.Cancelled):
        src.convert(imaging.GREY8, control=ctl)
    ctl.reset()
    assert src.convert(imaging.GREY8, control=ctl).format == imaging.GREY8
    with pytest.raises(ValueError):
        ctl.threads = -1
    with pytest.raises(TypeError):
        imaging.encode(src, "png", control="fast")


def test_many_threads_share_one_raster():
    src = photo()
    want = imaging.encode(src, "png")
    got = []

    def work():
        for _ in range(5):
            got.append(imaging.encode(src, "png") == want and src.copy() == src)
    ts = [threading.Thread(target=work) for _ in range(4)]
    for t in ts:
        t.start()
    for t in ts:
        t.join()
    assert got == [True] * 20


def test_no_handles_left_behind():
    import gc
    gc.collect()
    before = live()
    for _ in range(3):
        d = imaging.decode(imaging.encode(photo(), "png"))
        d.raster.copy().convert(imaging.GREY8)
        d.meta.copy()
        imaging.Control()
        del d
    gc.collect()
    assert live() == before
