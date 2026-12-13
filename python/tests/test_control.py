"""One control for long calls (0.36 1b2): `brightkiln.Control` at the package root (`imaging.Control` the same
class), `brightkiln.Cancelled` (`imaging.Cancelled` one too), and ``control=`` on the long data, compress, zip and
ECS calls: the same results with a control, `Cancelled` and nothing changed with a cancelled one, no handle left."""
import gc
import threading
import time

import pytest

import brightkiln
from brightkiln import compress, data, ecs, imaging


def live():
    gc.collect()
    L = brightkiln._L
    return (L.bk_control_live_handles(), L.bk_zip_reader_live_handles(), L.bk_zip_writer_live_handles(),
            L.bk_data_doc_live_handles())


def sample(n):
    return b"".join(b"kiln %d, " % i for i in range(n // 8 + 1))[:n]


def cancelled():
    c = brightkiln.Control()
    c.cancel()
    return c


def test_one_control_at_the_root():
    assert brightkiln.Control is imaging.Control
    assert issubclass(imaging.Cancelled, brightkiln.Cancelled)
    assert issubclass(imaging.Cancelled, imaging.ImagingError)
    assert issubclass(brightkiln.Cancelled, brightkiln.BrightkilnError)
    c = brightkiln.Control(threads=2)
    assert (c.threads, c.cancelled) == (2, False)
    c.cancel()
    assert c.cancelled
    c.reset()
    assert not c.cancelled
    with pytest.raises(imaging.Cancelled):
        imaging.Raster.new(64, 64, imaging.RGBA8).gaussian_blur(sigma_x=2, control=cancelled())
    with pytest.raises(TypeError):
        compress.deflate(b"x", control=object())


def test_compress_with_a_control():
    before = live()
    d = sample(300_000)
    c = brightkiln.Control()
    for fmt in ("raw", "zlib", "gzip"):
        z = compress.deflate(d, fmt, control=c)
        assert z == compress.deflate(d, fmt)
        assert compress.inflate(z, fmt, control=c) == d
    with pytest.raises(brightkiln.Cancelled):
        compress.deflate(d, control=cancelled())
    with pytest.raises(brightkiln.Cancelled):
        compress.inflate(compress.deflate(d), control=cancelled())
    del c
    assert live() == before


def test_zip_with_a_control(tmp_path):
    before = live()
    c = brightkiln.Control()
    w = compress.ZipWriter()
    w.add("a.txt", sample(200_000), control=c)
    with pytest.raises(brightkiln.Cancelled):
        w.add("b.txt", b"b", control=cancelled())
    path = tmp_path / "a.zip"
    with pytest.raises(brightkiln.Cancelled):
        w.save(path, control=cancelled())
    assert not path.exists()
    w.add("c.txt", b"c")
    w.save(path, control=c)
    with compress.ZipReader(path, control=c) as r:
        assert r.names() == ["a.txt", "c.txt"]
        assert r.read("a.txt", control=c) == sample(200_000)
        with pytest.raises(brightkiln.Cancelled):
            r.read(0, control=cancelled())
        assert r.read("c.txt") == b"c"
    with pytest.raises(brightkiln.Cancelled):
        compress.ZipReader(path, control=cancelled())
    with pytest.raises(TypeError):
        compress.ZipReader(path.read_bytes(), control=c)
    del c, w
    assert live() == before


def test_data_with_a_control(tmp_path):
    before = live()
    text = "[" + ",".join('{"id": %d, "name": "item %d"}' % (i, i) for i in range(20_000)) + "]"
    c = brightkiln.Control()
    assert data.loads_json(text, control=c) == data.loads_json(text)
    assert data.loads_csv("a,b\n1,2\n", control=c) == [["a", "b"], ["1", "2"]]
    with pytest.raises(brightkiln.Cancelled):
        data.loads_json(text, control=cancelled())
    with pytest.raises(brightkiln.Cancelled):
        data.Document.parse(text, "json", control=cancelled())
    path = tmp_path / "d.json"
    path.write_text(text)
    assert data.load(path, control=c) == data.loads_json(text)
    with data.Document.load(path, control=c) as doc:
        assert doc.to_python() == data.loads_json(text)
    with pytest.raises(brightkiln.Cancelled):
        data.load(path, control=cancelled())
    with pytest.raises(brightkiln.Cancelled):
        data.Document.load(path, control=cancelled())
    # a long read stopped from another thread
    big = "[" + ",".join('{"id": %d, "tags": ["a", "b", "c"]}' % i for i in range(400_000)) + "]"
    t = threading.Thread(target=lambda: (time.sleep(0.002), c.cancel()))
    t.start()
    with pytest.raises(brightkiln.Cancelled):
        data.loads_json(big, control=c)
    t.join()
    del c
    assert live() == before


def test_world_load_with_a_control(tmp_path):
    w = ecs.World()
    for _ in range(20):
        w.spawn()
    path = tmp_path / "w.txt"
    w.save(str(path))
    other = ecs.World()
    with pytest.raises(brightkiln.Cancelled):
        other.load(path, control=cancelled())
    assert len(other) == 0
    assert len(other.load(path, control=brightkiln.Control())) == 20
