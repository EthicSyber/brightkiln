"""brightkiln.browse (0.34): a folder listed, sorted, refreshed; file details and thumbnails made now and on
worker threads (the second pass through the disk cache); the disk cache's file names (the MD5 of the path, a 0 byte
and the bucket, checked with hashlib); places and dates; a save dialog driven through a `ui.Ui` (a typed extension
picks the format, an existing file asks first); the browser panel's events; bad arguments."""
import hashlib
import os
import pathlib
import time

import pytest

from brightkiln import browse, keys, ui
from brightkiln import imaging as im


def picture(w, h):
    return im.Raster.from_bytes(w, h, im.RGBA8, bytes([200, 30, 10, 255]) * (w * h))


@pytest.fixture
def pics(tmp_path):
    d = tmp_path / "pics"
    (d / "sub").mkdir(parents=True)
    for n, w, h in (("b.png", 40, 30), ("a.png", 20, 50), ("c.png", 64, 64)):
        im.save(str(d / n), picture(w, h))
    (d / "notes.txt").write_bytes(b"not a picture")
    return os.path.realpath(str(d))


def until(fn, n, timeout=20.0):
    got, end = [], time.monotonic() + timeout
    while len(got) < n and time.monotonic() < end:
        a = fn()
        if a is None:
            time.sleep(0.005)
        else:
            got.append(a)
    return got


def test_a_folder_is_listed_sorted_and_refreshed(pics):
    with browse.Folder(pics, filter="images", sort="size", descending=True) as f:
        assert [(e.name, e.kind) for e in f] == [("sub", "folder"), ("c.png", "file"), ("a.png", "file"),
                                                 ("b.png", "file")]
        e = f[1]
        assert e.size == os.path.getsize(os.path.join(pics, "c.png"))
        assert e.modified == pytest.approx(os.path.getmtime(os.path.join(pics, "c.png")), abs=1e-6)
        assert f.index_of(e.key) == 1 and f.index_of(12345) is None
        assert f.path_of(e.key) == os.path.join(pics, "c.png")
        assert f.path == pics and f.error is None and not f.truncated
        f.sort("name")
        assert [e.name for e in f[1:]] == ["a.png", "b.png", "c.png"]
        assert f.refresh() == browse.Changes((), (), ())
        os.rename(os.path.join(pics, "b.png"), os.path.join(pics, "aa.png"))
        ch = f.refresh()
        assert len(ch.added) == 1 and len(ch.removed) == 1
        assert [e.name for e in f[1:]] == ["a.png", "aa.png", "c.png"]
        with pytest.raises(ValueError):
            f.sort("colour")
        with pytest.raises(IndexError):
            f[9]
    with pytest.raises(im.ImagingError):
        browse.Folder(os.path.join(pics, "missing"))
    with pytest.raises(im.InvalidError):
        browse.Folder(pics, filter="png,nope")
    with pytest.raises(ValueError):
        browse.Folder("")
    with pytest.raises(im.ImagingError):
        f.path


def test_details_now_and_on_workers(pics):
    i = browse.file_info(os.path.join(pics, "a.png"))
    assert (i.kind, i.format, i.size, i.orientation, i.animated, i.frames) == ("image", im.Format.PNG, (20, 50), 1,
                                                                               False, None)
    with pytest.raises(im.FormatError):
        browse.file_info(os.path.join(pics, "notes.txt"))
    infos = browse.Infos(2)
    infos.request(1, os.path.join(pics, "a.png"))
    infos.request(2, os.path.join(pics, "notes.txt"), priority="later")
    got = dict(until(infos.poll, 2))
    assert got[1].size == (20, 50)
    assert isinstance(got[2], im.FormatError) and got[2].message
    assert infos.pending == 0
    with pytest.raises(ValueError):
        infos.request(3, os.path.join(pics, "a.png"), priority="now")
    infos.cancel()
    infos.close()


def test_thumbnails_and_the_disk_cache(pics, tmp_path):
    r, info = browse.thumbnail(os.path.join(pics, "c.png"), 32)
    assert (r.width, r.height, info.source, info.size) == (64, 64, "decoded", (64, 64))
    r, info = browse.folder_thumbnail(pics, 128)
    assert r.width == r.height == 128
    cache = str(tmp_path / "cache")
    names = ("a.png", "b.png", "c.png")
    sources = []
    for _ in range(2):
        t = browse.Thumbnailer(threads=2, disk=cache, disk_min_file=0)
        for k, n in enumerate(names):
            t.request(k, os.path.join(pics, n), 64)
        got = sorted(until(t.poll, 3), key=lambda a: a[0])
        sources.append([a[2].source for a in got])
        assert [a[1].width for a in got] == [20, 40, 64]
        assert t.usage[:2] == (0, 3)
        t.close()
    assert sources == [["decoded"] * 3, ["disk"] * 3]
    # the disk cache's files are named by the MD5 of the path (with `/` on Windows too), a 0 byte and the bucket
    dc = browse.DiskCache(cache)
    for n in names:
        p = os.path.join(pics, n)
        want = hashlib.md5(os.fsencode(p.replace(os.sep, "/")) + b"\0" + b"128").hexdigest() + ".png"
        f = dc.file_for(p, 128)
        assert os.path.basename(f) == want and os.path.isfile(f)
    assert dc.usage[0] == 3
    kept = dc.get(os.path.join(pics, "a.png"), 128)
    assert (kept.width, kept.height) == (20, 50)
    assert dc.get(os.path.join(pics, "a.png"), 256) is None
    dc.put(os.path.join(pics, "a.png"), 256, kept)
    os.remove(os.path.join(pics, "c.png"))
    pr = dc.prune()
    assert (pr.gone, pr.files) == (1, 3)
    dc.remove()
    assert dc.usage == (0, 0)
    assert browse.DiskCache.default_dir() is None or os.path.isabs(browse.DiskCache.default_dir())


def test_places_and_dates():
    ps = browse.places()
    assert ps and all(isinstance(p, browse.Place) and os.path.isabs(p.path) for p in ps)
    assert browse.format_time(946_728_000, 3600) == "2000-01-01 13:00"
    assert browse.format_time(-60) == "1969-12-31 23:59"


def press(u, k):
    u.key(k, True)
    u.key(k, False)


def pump(u, d):
    """Gives every event to the dialog (or panel) and updates it until its workers are done: the result, or None."""
    got, quiet, end = None, 0, time.monotonic() + 20
    while quiet < 3 and time.monotonic() < end:
        u.layout()
        while True:
            e = u.poll()
            if e is None:
                break
            got = d.handle(e) or got
        changed = d.update()
        quiet = 0 if changed or d.busy else quiet + 1
        time.sleep(0.005)
    return got


def test_a_save_dialog(pics):
    u = ui.Ui(1000, 680)
    d = browse.FileDialog(u, mode="save", name="Untitled", browser={"folder": pics, "watch_ms": 0,
                                                                   "system_places": []})
    d.open()
    assert d.is_open
    pump(u, d)
    p = d.parts
    assert u.text(p.name) == "Untitled.bkimage" and u.focused == p.name
    assert p.browser.table and len(p.browser.details) == 5
    # a name without an extension gets the format's
    u.type_text("drawing")
    press(u, keys.K_RETURN)
    r = pump(u, d)
    assert r == browse.DialogResult("saved", [os.path.join(pics, "drawing.bkimage")], {"bkimage": {}})
    # a typed extension picks the format
    d.open()
    u.set_text(p.name, "photo.jpg")
    press(u, keys.K_RETURN)
    r = pump(u, d)
    assert r.paths == [os.path.join(pics, "photo.jpg")] and r.format == {"image": {"format": {"jpeg": {}}}}
    # an existing file asks first
    d.open()
    pump(u, d)
    u.focus(p.name)
    u.set_text(p.name, "a.png")
    press(u, keys.K_RETURN)
    assert pump(u, d) is None
    assert d.overlay("confirm") is not None
    press(u, keys.K_RETURN)
    r = pump(u, d)
    assert r.kind == "saved" and r.paths == [os.path.join(pics, "a.png")]
    assert d.overlay("confirm") is None and not d.is_open
    # Escape cancels
    d.open()
    pump(u, d)
    press(u, keys.K_ESCAPE)
    assert pump(u, d) == browse.DialogResult("cancelled", [], None)
    # the state as a dict, going about
    st = d.state()
    assert st["folder"] == pics
    d.go("sub")
    assert d.folder == os.path.join(pics, "sub")
    d.set_state(st)
    assert d.folder == pics
    assert "recent" in d.user_places or d.user_places == {}
    assert d.choice == 3  # PNG, as the last name picked
    d.choice = 0
    assert d.choice == 0 and u.text(p.chooser) == "brightkiln image"
    with pytest.raises(im.InvalidError):
        d.choice = 99
    with pytest.raises(im.ImagingError):
        d.go("missing")
    with pytest.raises(im.InvalidError):
        browse.FileDialog(u, mode="edit")
    with pytest.raises(TypeError):
        browse.FileDialog(u, display="srgb")
    d.close()
    with pytest.raises(im.ImagingError):
        d.open()


def test_the_browser_panel(pics):
    u = ui.Ui(1000, 680)
    t = browse.Thumbnailer(threads=1, disk="")
    b = browse.Browser(u, ui.ROOT, thumbnailer=t, folder=pics, view="grid", watch_ms=0, system_places=[])
    del t
    pump(u, b)
    assert u.thumbnail_usage(b.parts.grid)[0] == 4
    u.focus(b.parts.grid)
    got = []
    for k in (keys.K_END, keys.K_RETURN, keys.K_HOME, keys.K_RETURN):
        press(u, k)
        while True:
            e = u.poll()
            if e is None:
                break
            got.append(b.handle(e))
    got = [g for g in got if g]
    c, sub = os.path.join(pics, "c.png"), os.path.join(pics, "sub")
    assert got == [browse.BrowserEvent("selected", [c]), browse.BrowserEvent("activated", [c]),
                   browse.BrowserEvent("selected", [sub]), browse.BrowserEvent("folder_changed", [sub])]
    assert b.folder == sub and b.state()["view"] == "grid"
    b.go("..")
    assert b.folder == pics
    # A root keeps it inside: going above it is refused, the folder kept.
    kept = browse.Browser(ui.Ui(600, 400), ui.ROOT, root=pathlib.Path(sub), watch_ms=0, system_places=[])
    assert kept.folder == sub
    with pytest.raises(im.ImagingError, match="outside the folder"):
        kept.go("..")
    assert kept.folder == sub
    other = ui.Ui(10, 10)
    with pytest.raises(TypeError):
        b.handle("clicked")
    with pytest.raises(im.ImagingError):
        browse.Browser(other, 99)


def test_files_dragged_out(pics):
    """0.36: a dialog's `take_drag`, and the panel's "drag_out" event."""
    u = ui.Ui(1000, 680)
    d = browse.FileDialog(u, browser={"folder": pics, "watch_ms": 0, "system_places": []})
    d.open()
    pump(u, d)
    table = d.parts.browser.table
    key = u.view_row_at(table, 2)
    x, y, w, h = u.rect(table)
    top = next(j for j in range(y, y + h) if u.view_row_at_point(table, (x + 20, j)) == key) + 4
    u.pointer_moved((x + 20, top))
    u.pointer_button(1, True, (x + 20, top))
    pump(u, d)
    assert d.take_drag() == []
    u.pointer_moved((x + 50, top + 12))
    pump(u, d)
    assert d.take_drag() == [os.path.join(pics, "b.png")]
    assert d.take_drag() == []
    u.pointer_button(1, False, (x + 50, top + 12))

    u = ui.Ui(1000, 680)
    b = browse.Browser(u, ui.ROOT, folder=pics, watch_ms=0, system_places=[])
    pump(u, b)
    t = b.parts.table
    u.set_selection(t, [u.view_row_at(t, i) for i in (0, 1)])
    while u.poll():
        pass
    x, y, w, h = u.rect(t)
    key = u.view_row_at(t, 1)
    top = next(j for j in range(y, y + h) if u.view_row_at_point(t, (x + 20, j)) == key) + 4
    u.pointer_button(1, True, (x + 20, top))
    u.pointer_moved((x + 50, top + 12))
    got = []
    while (e := u.poll()) is not None:
        got.append((e.kind, b.handle(e)))
    assert got == [("drag_out", browse.BrowserEvent("drag_out", [os.path.join(pics, n) for n in ("sub", "a.png")]))]
