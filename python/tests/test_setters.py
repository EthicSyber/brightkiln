"""Setters that cannot lose a change (0.36 1c3): `imaging.Layer`, `Meta`, `Animation` and `collide.World` properties
write only their own field in one locked C call, so threads setting different properties at once keep every
change; `Meta`'s lists are replaced whole; `Batch` settings; mode words for windows."""
import threading

import pytest

import brightkiln as bk
from brightkiln import collide, imaging


def _hammer(*jobs, rounds=300):
    """Runs each job(k) for k in range(rounds) on its own thread, all at once."""
    start = threading.Barrier(len(jobs))

    def run(job):
        start.wait()
        for k in range(rounds):
            job(k)

    threads = [threading.Thread(target=run, args=(j,)) for j in jobs]
    for t in threads:
        t.start()
    for t in threads:
        t.join()


def test_layer_properties_from_two_threads_keep_both():
    doc = imaging.Document.new(8, 8)
    layer = doc.add_pixels(imaging.Raster.new(4, 4), name="a")

    def move(k):
        layer.offset = (k, -k)

    def fade(k):
        layer.opacity = k / 300

    def show(k):
        layer.visible = k % 2 == 0

    _hammer(move, fade, show)
    assert layer.offset == (299, -299)
    assert layer.opacity == pytest.approx(299 / 300)
    assert layer.visible is False
    layer.blend = "screen"
    layer.locked = True
    assert (layer.blend, layer.locked, layer.offset) == ("screen", True, (299, -299))
    with pytest.raises(ValueError):
        layer.blend = "nope"


def test_meta_properties_from_two_threads_keep_both():
    m = imaging.Meta()

    def gamma(k):
        m.gamma = 40000 + k

    def density(k):
        m.density = (k + 1, k + 2, "inch")

    def orientation(k):
        m.orientation = 1 + k % 8

    _hammer(gamma, density, orientation)
    assert (m.gamma, m.density, m.orientation) == (40299, (300, 301, "inch"), 1 + 299 % 8)
    with pytest.raises(ValueError):
        m.orientation = 9
    assert m.orientation == 1 + 299 % 8


def test_meta_lists_are_replaced_whole():
    m = imaging.Meta()
    m.text = [("Title", "kiln"), imaging.TextEntry("Author", "me", "", "", "utf8", False)]
    assert [e.key for e in m.text] == ["Title", "Author"]
    with pytest.raises(ValueError):
        m.text = [("A", "b"), ("", "no key")]
    assert [e.key for e in m.text] == ["Title", "Author"]  # nothing changed
    m.text = []
    assert m.text == []
    m.png_chunks = [("tEXq", b"data", "after_idat"), ("abCd", b"", "before_plte")]
    assert [(c.name, c.data, c.place) for c in m.png_chunks] == [("tEXq", b"data", "after_idat"),
                                                                ("abCd", b"", "before_plte")]
    with pytest.raises(ValueError):
        m.png_chunks = [("ab1d", b"", "after_idat")]
    assert len(m.png_chunks) == 2
    m.jpeg_segments = [(0xE5, b"seg")]
    with pytest.raises(ValueError):
        m.jpeg_segments = [(0xE5, b"x"), (0xDA, b"")]
    assert m.jpeg_segments == [imaging.Segment(0xE5, b"seg")]


def test_animation_properties_from_two_threads_keep_both():
    a = imaging.Animation(10, 20)

    def plays(k):
        a.plays = k

    def width(k):
        a.width = 100 + k

    def background(k):
        a.background = (k % 256, 0, 0, 255)

    _hammer(plays, width, background)
    assert (a.plays, a.width, a.height, a.background) == (299, 399, 20, (299 % 256, 0, 0, 255))


def test_world_settings_from_two_threads_keep_both():
    with collide.World(32) as w:
        def step(k):
            w.fixed_step = 1 / (30 + k)

        def iterations(k):
            w.iterations = 1 + k

        def threshold(k):
            w.bounce_threshold = float(k)

        _hammer(step, iterations, threshold)
        assert (w.fixed_step, w.iterations, w.bounce_threshold) == (pytest.approx(1 / 329), 300, 299.0)
        with pytest.raises(ValueError):
            w.fixed_step = 0
        assert w.fixed_step == pytest.approx(1 / 329)


def test_batch_settings():
    b = imaging.Batch()
    s = b.settings
    assert set(s) == {"output_format", "existing", "animation_in", "animation_out", "open"}
    assert (b.existing, b.animation_in, b.animation_out) == ("error", "keep", "first_frame")
    b.existing = "skip"
    b.output_format = {"fixed": {"webp": {}}}
    b.set_settings(animation_out="frames", open={"strict": True})
    assert (b.existing, b.animation_out, b.open["strict"]) == ("skip", "frames", True)
    assert "webp" in str(b.output_format)
    with pytest.raises(ValueError, match="output_format"):
        b.set_settings(existing="replace", output_format="png")
    assert b.existing == "skip"  # nothing changed
    with pytest.raises(ValueError, match="unknown key"):
        b.set_settings(inputs=[])
    again = imaging.Batch.from_text(b.to_text())
    assert again.settings == b.settings
    c = imaging.Batch()
    c.set_settings(**b.settings)
    assert c.settings == b.settings


def test_export_layers_to_gives_paths(tmp_path):
    doc = imaging.Document.new(6, 5)
    doc.add_pixels(imaging.Raster.new(6, 5), name="one")
    doc.add_pixels(imaging.Raster.new(2, 2), name="two")
    paths = doc.export_layers_to(tmp_path / "out", format="qoi")
    assert paths == [str(tmp_path / "out" / n) for n in ("001-one.qoi", "002-two.qoi")]
    files = doc.export_layers(format="qoi")
    assert [open(p, "rb").read() for p in paths] == [f.data for f in files]


def test_mode_words():
    assert bk.BORDERLESS is bk.WindowMode.BORDERLESS and bk.BORDERLESS == 1
    assert str(bk.WindowMode.BORDERLESS) == "borderless" and bk.WindowMode.MAXIMIZED.word == "maximized"
    assert bk.WindowMode._arg("exclusive", "window_mode") == 3
    assert bk.VsyncMode._arg("mailbox", "vsync") == 1 and bk.VsyncMode._arg(2, "vsync") == 2
    with pytest.raises(ValueError, match="fifo, mailbox, immediate"):
        bk.VsyncMode._arg("fast", "vsync")
    with pytest.raises(TypeError):
        bk.WindowMode._arg(True, "window_mode")
    o = bk.WindowOptions((40, 30), window_mode="borderless", vsync="mailbox")
    assert (o.window_mode, o.vsync) == (bk.WindowMode.BORDERLESS, bk.VsyncMode.MAILBOX)
    assert o == bk.WindowOptions((40, 30), window_mode=bk.BORDERLESS, vsync=1)
    assert o.to_text() == '{"width": 40, "height": 30, "window_mode": "borderless", "vsync": "mailbox"}'
    back = bk.WindowOptions.from_text(o.to_text())
    assert (back.window_mode, back.vsync) == (bk.WindowMode.BORDERLESS, bk.VsyncMode.MAILBOX)
    assert dict(back) == dict(o)
    with pytest.raises(ValueError, match="window_mode"):
        bk.WindowOptions((4, 4), window_mode="fullscreen")


def test_cursor_words():
    from brightkiln import ui

    assert bk.CURSOR_HAND is bk.CursorShape.HAND and bk.CURSOR_HAND == 2 and bk.CURSOR_AUTO == 255
    assert [int(s) for s in bk.CursorShape] == [*range(13), 255]
    assert str(bk.CURSOR_RESIZE_NWSE) == "resize_nwse" and bk.CursorGrab.LOCKED == bk.GRAB_LOCKED == 2
    u = ui.Ui(200, 100)
    field = u.add_text_input(u.root, "")
    for word, shape in (("hand", bk.CURSOR_HAND), ("not_allowed", bk.CURSOR_NOT_ALLOWED), ("auto", bk.CURSOR_AUTO)):
        u.set_widget_cursor(field, word)
        assert u.widget_cursor(field) is shape
    assert u.cursor() is bk.CURSOR_ARROW
    with pytest.raises(ValueError, match="one of arrow, text, hand"):
        u.set_widget_cursor(field, "pointer")
    u.close()
    # a window's calls refuse `auto`, before any window is asked
    for bad in ("auto", bk.CURSOR_AUTO, 13, -1):
        with pytest.raises(ValueError):
            bk.mouse.set_cursor(bad)
    with pytest.raises(TypeError):
        bk.mouse.set_cursor(None)
    with pytest.raises(ValueError, match="none, confined, locked"):
        bk.mouse.set_grab("free")
    with pytest.raises(ValueError):
        bk.mouse.set_grab(3)
