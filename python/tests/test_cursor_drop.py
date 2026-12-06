"""Cursor shapes and dropped files (0.31 piece 4). The window tests need an X display (xvfb-run) and xdotool;
dropping files uses the XDND protocol through python-xlib."""
import os, shutil, subprocess, time
import pytest
import brightkiln as bk
from brightkiln import ui as bkui

needs_window = pytest.mark.skipif(not os.environ.get("DISPLAY") or not shutil.which("xdotool"),
                                  reason="needs DISPLAY and xdotool (try xvfb-run)")
SHAPES = [bk.CURSOR_ARROW, bk.CURSOR_TEXT, bk.CURSOR_HAND, bk.CURSOR_CROSSHAIR, bk.CURSOR_WAIT, bk.CURSOR_RESIZE_EW,
          bk.CURSOR_RESIZE_NS, bk.CURSOR_RESIZE_NWSE, bk.CURSOR_RESIZE_NESW, bk.CURSOR_MOVE, bk.CURSOR_NOT_ALLOWED,
          bk.CURSOR_GRAB, bk.CURSOR_GRABBING]


def test_constants():
    assert SHAPES == list(range(13)) and bk.CURSOR_AUTO == 255
    assert (bk.DROPFILE, bk.DROPHOVER, bk.DROPCANCEL, bk.TIMER) == (14, 16, 17, 15)


def test_ui_cursor_without_a_window():
    u = bkui.Ui(200, 100)
    field = u.add_text_input(u.root, "name")
    u.set_size(field, 100, 30)
    u.layout()
    assert u.cursor() == bk.CURSOR_ARROW
    u.pointer_moved((10, 10))
    assert u.cursor() == bk.CURSOR_TEXT
    assert u.widget_cursor(field) == bk.CURSOR_AUTO
    u.set_widget_cursor(field, bk.CURSOR_HAND)
    assert (u.cursor(), u.widget_cursor(field)) == (bk.CURSOR_HAND, bk.CURSOR_HAND)
    u.set_widget_cursor(field, bk.CURSOR_AUTO)
    assert u.cursor() == bk.CURSOR_TEXT
    for bad in (13, 254, -1):
        with pytest.raises(ValueError):
            u.set_widget_cursor(field, bad)
    for bad in (True, 1.0, "text"):
        with pytest.raises(TypeError):
            u.set_widget_cursor(field, bad)
    u.pointer_left()
    assert u.cursor() == bk.CURSOR_ARROW


@needs_window
def test_window_cursors():
    with bk.Window((64, 48), "kiln cursor a") as w:
        assert w.get_cursor() == bk.CURSOR_ARROW
        for s in SHAPES:
            w.set_cursor(s)
            assert w.get_cursor() == s
        w.set_cursor(bk.CURSOR_TEXT)
        bk.mouse.set_cursor(bk.CURSOR_WAIT)  # the oldest open window, with no display
        assert w.get_cursor() == bk.CURSOR_WAIT == bk.mouse.get_cursor()
        bk.mouse.set_visible(False)
        assert w.get_cursor() == bk.CURSOR_WAIT
        bk.mouse.set_visible(True)
        for bad in (13, bk.CURSOR_AUTO, -1):
            with pytest.raises(ValueError):
                w.set_cursor(bad)
        with pytest.raises(TypeError):
            w.set_cursor(True)
        assert w.get_cursor() == bk.CURSOR_WAIT
    with pytest.raises(RuntimeError):
        w.get_cursor()


@needs_window
def test_gpu_window_cursor():
    if not bk.gpu.HAS_GPU:
        pytest.skip("this build of libbrightkiln has no GPU support")
    try:
        w = bk.gpu.Window((64, 48), "kiln cursor gpu")
    except bk.BrightkilnError as e:
        pytest.skip(f"no GPU window: {e}")
    try:
        w.set_cursor(bk.CURSOR_GRAB)
        assert w.get_cursor() == bk.CURSOR_GRAB
        with pytest.raises(ValueError):
            w.set_cursor(99)
    finally:
        w.close()


def _wid(caption):
    for _ in range(50):
        out = subprocess.run(["xdotool", "search", "--name", f"^{caption}$"], capture_output=True, text=True).stdout
        if out.split():
            return out.split()[0]
        time.sleep(0.1)
    raise AssertionError(f"no window named {caption}")


def _files(tmp_path):
    short = tmp_path / "one.txt"
    short.write_text("1")
    deep = tmp_path
    for i in range(4):  # a path well over BK_TEXT_CAP (512 bytes)
        deep = deep / (f"d{i}" + "x" * 200)
    deep.mkdir(parents=True)
    long = deep / "two.txt"
    long.write_text("2")
    return [str(short.resolve()), str(long.resolve())]


def _drag(w, caption, paths, finish):
    from screen_helpers import FileDrag

    got = []

    def pump():
        got.extend(w.events())
        w.flip()

    for _ in range(10):
        pump()
        time.sleep(0.02)
    drag = FileDrag(_wid(caption), paths, pump)
    try:
        drag.hover()
        getattr(drag, finish)()
    finally:
        drag.close()
    return [e for e in got if e.type in (bk.DROPHOVER, bk.DROPFILE, bk.DROPCANCEL)]


@needs_window
def test_dropped_files_arrive_with_full_paths(tmp_path):
    pytest.importorskip("Xlib")
    paths = _files(tmp_path)
    assert len(paths[1].encode()) > 600
    with bk.Window((120, 90), "kiln drop a") as w:
        evs = _drag(w, "kiln drop a", paths, "drop")
        hovers = [e for e in evs if e.type == bk.DROPHOVER]
        drops = [e for e in evs if e.type == bk.DROPFILE]
        assert [e.path for e in hovers] == paths and [e.index for e in hovers] == [0, 1], evs
        assert [e.path for e in drops] == paths and [e.index for e in drops] == [0, 1], evs
        assert all(e.window == w.id for e in evs)
        assert not any(e.type == bk.DROPCANCEL for e in evs)


@needs_window
def test_a_drag_that_leaves_is_cancelled(tmp_path):
    pytest.importorskip("Xlib")
    paths = _files(tmp_path)[:1]
    with bk.Window((120, 90), "kiln drop b") as w:
        evs = _drag(w, "kiln drop b", paths, "leave")
        assert [e.type for e in evs] == [bk.DROPHOVER, bk.DROPCANCEL], evs
        assert evs[0].path == paths[0] and evs[1].path is None
