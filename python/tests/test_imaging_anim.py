"""brightkiln.imaging animations, TIFF pages and metadata entries: frames as a list, canvases, animated files,
pages, text entries, PNG chunks and JPEG segments, and their argument checks."""
import pytest

from brightkiln import _L, imaging
from brightkiln.data import DataError
from brightkiln.imaging import Animation, Chunk, Format, Frame, Meta, Raster, Segment, TextEntry


def solid(w, h, color):
    r = Raster.new(w, h)
    r.fill(color)
    return r


def sample():
    a = Animation(6, 4)
    a.append(Frame(solid(6, 4, (1, 0, 0)), delay_ms=100))
    a.append(Frame(solid(2, 2, (0, 0, 1)), x=2, y=1, delay=(1, 10), dispose="background"))
    return a


def test_frames_as_a_list():
    a = sample()
    assert (len(a), a.size, a.plays, a.background, a.still) == (2, (6, 4), 0, None, None)
    f = a[1]
    assert (f.x, f.y, f.delay, f.dispose, f.blend) == (2, 1, (1, 10), "background", "source")
    assert a[-1].raster == f.raster and a[0].delay == (100, 1000)
    a[1] = f._replace(blend="over", x=3)
    assert a[1].blend == "over" and a[1].x == 3
    a.insert(0, Frame(solid(6, 4, (0, 1, 0)), delay_ms=10))
    assert [fr.delay for fr in a] == [(10, 1000), (100, 1000), (1, 10)]
    del a[0]
    assert len(a) == 2
    a.plays, a.background = 3, (1, 2, 3, 255)
    a.still = solid(6, 4, (1, 1, 1))
    assert (a.plays, a.background, a.still.size) == (3, (1, 2, 3, 255), (6, 4))
    a.still = None
    m = Meta()
    m.add_text("Comment", "hi")
    a.meta = m
    assert a.meta.text[0].value == "hi"
    c = a.copy()
    assert c == a
    c.plays = 1
    assert c != a
    assert "6x4 2 frames" in repr(a)
    with pytest.raises(IndexError):
        a[2]
    with pytest.raises(ValueError):
        a.append(Frame(solid(1, 1, (0, 0, 0)), dispose="away"))
    with pytest.raises(TypeError):
        a.append(Frame("not a raster"))
    a.append(Frame(solid(4, 4, (0, 0, 0)), x=5))
    with pytest.raises(imaging.InvalidError) as e:
        a.validate()
    assert "does not fit" in str(e.value)
    with pytest.raises(imaging.InvalidError):
        imaging.encode_animated(a, "gif")


def test_canvases_and_compose():
    a = sample()
    cs = a.canvases()
    assert len(cs) == 2 and cs[1][2, 1] == (0.0, 0.0, 1.0, 1.0) and cs[1][0, 0] == (1.0, 0.0, 0.0, 1.0)
    assert a.compose(1) == cs[1]
    wide = a.canvases(format={"mode": "rgba", "depth": "u16"})
    assert wide[0].format == imaging.RGBA16
    assert len(a.canvases(over="libwebp", background="file_colour")) == 2
    with pytest.raises(DataError):
        a.canvases(over="fast")
    with pytest.raises(imaging.InvalidError):
        a.compose(0, format={"mode": "rgb", "depth": "u8"})
    ctl = imaging.Control()
    ctl.cancel()
    with pytest.raises(imaging.Cancelled):
        a.canvases(control=ctl)
    assert imaging.normalize_options("compose", {"over": "exact"}) == "{}"


def test_from_canvases_and_rasters():
    pics = [solid(8, 6, (k / 4, 0, 0)) for k in (0, 0, 1, 2)]
    full = Animation.from_canvases(pics, [40, 40, (1, 20), 40])
    assert len(full) == 4 and full[2].delay == (1, 20) and full[1].raster.size == (8, 6)
    cropped = Animation.from_canvases(pics, [40] * 4, crop=True)
    assert cropped[1].raster.size == (1, 1) and [f.raster == p for f, p in zip(full, pics)] == [True] * 4
    with pytest.raises(ValueError):
        Animation.from_canvases(pics, [40])
    with pytest.raises(imaging.InvalidError):
        Animation.from_canvases([], [])
    one = Animation.from_raster(pics[0])
    assert len(one) == 1 and one.plays == 1


def test_animated_files(tmp_path):
    a = sample()
    for fmt, opts in [("gif", {}), ("png", {}), ("png", {"frame_layout": "as_given"}), ("webp", {}),
                      ("webp", {"lossy": {"quality": 80}})]:
        b = imaging.encode_animated(a, fmt, **opts)
        d = imaging.decode_animated(b)
        assert d.format is Format.get(fmt) and len(d.animation) == 2 and d.warnings == []
        assert d.animation.canvases()[1].tobytes() == a.canvases()[1].tobytes() or "lossy" in opts
    p = tmp_path / "a.gif"
    imaging.save_animated(p, a)
    assert imaging.open_animated(p).animation.canvases()[1] == a.canvases()[1]
    imaging.save_animated(tmp_path / "b.webp", a, effort=1)
    assert len(imaging.open_animated(tmp_path / "b.webp").animation) == 2
    still = imaging.decode_animated(imaging.encode(solid(3, 3, (0, 1, 0)), "png"))
    assert len(still.animation) == 1
    with pytest.raises(imaging.InvalidError) as e:
        imaging.encode_animated(a, "qoi")
    assert str(e.value) == "QOI files cannot hold animations"
    with pytest.raises(imaging.LimitError):
        imaging.decode_animated(imaging.encode_animated(a, "gif"), limits={"max_frames": 1})
    with pytest.raises(TypeError):
        imaging.encode_animated(solid(2, 2, (0, 0, 0)), "gif")


def test_tiff_pages():
    a, b = solid(9, 7, (1, 0, 0)), solid(5, 4, (0, 1, 0)).convert(imaging.GREY16)
    m = Meta()
    m.gamma = 100000
    t = imaging.encode_pages([a, (b, m)], compression="lzw")
    pages = imaging.tiff_pages(t)
    assert [(p.width, p.height, p.bits_per_sample, p.compression) for p in pages] == [(9, 7, 8, 5), (5, 4, 16, 5)]
    assert pages[1].page_number == 1 and pages[1].page_count == 2
    assert imaging.decode(t, page=1).raster == b and imaging.decode(t).raster == a
    with pytest.raises(DataError):
        imaging.encode_pages([a], quality=3)
    with pytest.raises(imaging.FormatError):
        imaging.tiff_pages(b"II*\x00junk")


def test_text_chunks_and_segments():
    m = Meta()
    m.add_text("Title", "A test")
    m.add_text("Author", "Élodie", language="fr", translated_key="Auteur")
    m.add_text("Description", "words " * 30, compressed=True)
    assert [t.kind for t in m.text] == ["latin1", "utf8", "latin1"]
    assert m.find_text("Author") == 1 and m.find_text("Nobody") is None
    m.png_chunks = [Chunk("teSt", b"\x01\x02", "before_idat"), ("laTe", b"", "after_idat")]
    m.jpeg_segments = [Segment(0xE5, b"app five")]
    r = solid(11, 7, (0.2, 0.4, 0.6))
    png = imaging.decode(imaging.encode(r, "png", meta=m)).meta
    assert png.text == m.text and png.png_chunks == m.png_chunks
    jpg = imaging.decode(imaging.encode(r, "jpeg", meta=m)).meta
    assert jpg.jpeg_segments == m.jpeg_segments
    m.remove_text(0)
    assert [t.key for t in m.text] == ["Author", "Description"]
    m.text = [TextEntry("One", "1"), ("Two", "2", "", "", "utf8", False)]
    assert [(t.key, t.kind) for t in m.text] == [("One", "latin1"), ("Two", "utf8")]
    with pytest.raises(imaging.InvalidError):
        m.add_text("", "empty key")
    with pytest.raises(ValueError):
        m.text = [TextEntry("K", "v", kind="ascii")]
    assert len(m.text) == 2
    with pytest.raises(imaging.InvalidError):
        m.png_chunks = [("te5t", b"", "after_idat")]
    with pytest.raises(ValueError):
        m.png_chunks = [("teSt", b"", "middle")]
    with pytest.raises(imaging.InvalidError):
        m.jpeg_segments = [(0xDB, b"")]
    with pytest.raises(imaging.InvalidError):
        m.remove_text(5)


def test_no_handles_left_behind():
    import gc
    gc.collect()
    live = lambda: (_L.bk_img_anim_live_handles(), _L.bk_img_raster_live_handles(), _L.bk_img_meta_live_handles())
    before = live()
    for _ in range(3):
        a = sample()
        a.canvases()
        list(a)
        a.meta
        imaging.decode_animated(imaging.encode_animated(a, "gif"))
        del a
    gc.collect()
    assert live() == before
