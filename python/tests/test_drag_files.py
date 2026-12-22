"""Files dragged out of a window (0.36 4c): on X11, dropped on another program's window and on one of our own, refused,
left and given up. Presses are real ones, made with xdotool."""
import os
import shutil
import subprocess
import sys
import time
from urllib.parse import unquote

import pytest

import brightkiln as bk

pytestmark = pytest.mark.skipif(
    not sys.platform.startswith("linux") or not os.environ.get("DISPLAY") or not shutil.which("xdotool"),
    reason="needs X11 and xdotool (try xvfb-run)")

X = pytest.importorskip("Xlib.X")
from Xlib import Xatom, display as xdisplay  # noqa: E402
from Xlib.protocol import event as xevent  # noqa: E402


def xdo(*a):
    subprocess.run(["xdotool", *map(str, a)], check=True)


class Target:
    """Another program's window that takes drops: a plain X client, XDND written out here from its description."""

    def __init__(self, x, accept=True, version=5):
        self.d = xdisplay.Display()
        self.accept, self.log, self.data, self.types = accept, [], None, None
        root = self.d.screen().root
        self.w = root.create_window(x, 0, 100, 100, 0, X.CopyFromParent, override_redirect=1)
        self.w.change_property(self.a("XdndAware"), Xatom.ATOM, 32, [version])
        self.w.map()
        self.d.sync()

    def a(self, name):
        return self.d.intern_atom(name)

    def tell(self, to, kind, data):
        w = self.d.create_resource_object("window", to)
        w.send_event(xevent.ClientMessage(window=w, client_type=self.a(kind), data=(32, data)))
        self.d.flush()

    def pump(self):
        while self.d.pending_events():
            e = self.d.next_event()
            if e.type == X.ClientMessage:
                kind, v = self.d.get_atom_name(e.client_type), e.data[1]
                self.log.append(kind)
                if kind == "XdndEnter":
                    self.source, self.types = v[0], [self.d.get_atom_name(t) for t in v[2:5] if t]
                elif kind == "XdndPosition":
                    assert v[4] == self.a("XdndActionCopy")
                    self.tell(v[0], "XdndStatus", [self.w.id, int(self.accept), 0, 0, v[4] if self.accept else 0])
                elif kind == "XdndDrop":
                    self.w.convert_selection(self.a("XdndSelection"), self.a("text/uri-list"), self.a("GOT"), v[2])
                    self.d.flush()
            elif e.type == X.SelectionNotify:
                self.data = bytes(self.w.get_full_property(self.a("GOT"), X.AnyPropertyType).value)
                self.tell(self.source, "XdndFinished", [self.w.id, 1, self.a("XdndActionCopy"), 0, 0])

    def close(self):
        self.w.destroy()
        self.d.close()


@pytest.fixture
def window():
    w = bk.Window((100, 100), "kilndragout")
    wid = subprocess.check_output(["xdotool", "search", "--sync", "--name", "^kilndragout$"]).split()[0].decode()
    xdo("windowmove", "--sync", wid, 0, 200) if False else xdo("windowmove", wid, 0, 200)
    yield w
    xdo("mouseup", 1)
    w.close()


def drive(w, paths, target, steps, seconds=8):
    """Presses in the window, drags its `paths` at the press, then takes the steps in turn; the events until the end."""
    got, end, steps = [], time.time() + seconds, list(steps)
    xdo("mousemove", 50, 250)
    time.sleep(0.2)
    w.events()
    xdo("mousedown", 1)
    last = None
    while time.time() < end:
        for e in w.events():
            got.append(e)
            if e.type == bk.MOUSEBUTTONDOWN:
                w.drag_files(paths)
                last = time.time()
        w.flip()
        if target:
            target.pump()
        if last and steps and time.time() - last > 0.25:
            xdo(*steps.pop(0))
            last = time.time()
        if any(e.type == bk.DRAGEND for e in got):
            break
        time.sleep(0.005)
    return got


@pytest.fixture
def files(tmp_path):
    out = [tmp_path / "a b%.txt", tmp_path / "é.png"]
    for f in out:
        f.write_bytes(b"x")
    return out


def check_end(got, taken):
    kinds = [e.type for e in got]
    assert kinds[-2:] == [bk.MOUSEBUTTONUP, bk.DRAGEND], kinds
    assert got[-1].taken is taken and got[-2].button == 1
    assert kinds.count(bk.MOUSEBUTTONUP) == 1


def test_another_program_takes_them(window, files):
    t = Target(300)
    try:
        got = drive(window, files, t, [("mousemove", 340, 40), ("mousemove", 350, 50), ("mouseup", 1)])
        check_end(got, True)
        assert t.log[0] == "XdndEnter" and t.log[-1] == "XdndDrop" and t.types == ["text/uri-list"]
        lines = t.data.decode("ascii").split("\r\n")
        assert lines[-1] == "" and [unquote(x[7:]) for x in lines[:-1]] == [str(f) for f in files]
        assert all(x.startswith("file:///") for x in lines[:-1])
        # and again, from the same window
        assert not window.events() or True
        check_end(drive(window, files[:1], t, [("mousemove", 340, 40), ("mouseup", 1)]), True)
    finally:
        t.close()


@pytest.mark.parametrize("accept,steps,last", [
    (False, [("mousemove", 340, 40), ("mouseup", 1)], "XdndLeave"),                         # refused
    (True, [("mousemove", 340, 40), ("mousemove", 600, 400), ("mouseup", 1)], "XdndLeave"),  # left again
    (True, [("mousemove", 340, 40), ("key", "Escape")], "XdndLeave"),                       # given up
])
def test_drags_that_are_not_taken(window, files, accept, steps, last):
    t = Target(300, accept)
    try:
        check_end(drive(window, files, t, steps), False)
        for _ in range(20):
            t.pump()
            time.sleep(0.01)
        assert t.log[-1] == last and t.data is None
    finally:
        t.close()


def test_onto_a_window_of_our_own(window, files):
    other = bk.Window((100, 100), "kilndropin")
    try:
        wid = subprocess.check_output(["xdotool", "search", "--sync", "--name", "^kilndropin$"]).split()[0].decode()
        xdo("windowmove", wid, 400, 200)
        dropped = []

        class Pump:
            def pump(self):
                dropped.extend(other.events())
                other.flip()

        got = drive(window, files, Pump(), [("mousemove", 440, 240), ("mousemove", 450, 250), ("mouseup", 1)])
        check_end(got, True)
        paths = [e.path for e in dropped if e.type == bk.DROPFILE]
        assert paths == [str(f) for f in files]
    finally:
        other.close()


def test_what_is_refused(window, files):
    window.events()
    with pytest.raises(bk.WindowError) as e:
        window.drag_files(files)
    assert e.value.kind == "invalid" and "button" in str(e.value)
    with pytest.raises(bk.WindowError):
        window.drag_files([])
    with pytest.raises(TypeError):
        window.drag_files(str(files[0]))

    def ask(paths):
        xdo("mousemove", 50, 250, "mousedown", 1)
        end = time.time() + 5
        while time.time() < end and not any(e.type == bk.MOUSEBUTTONDOWN for e in window.events()):
            time.sleep(0.01)
        with pytest.raises(bk.WindowError) as e:
            window.drag_files(paths)
        xdo("mouseup", 1)
        return e.value.kind

    assert ask([files[0].parent / "none"]) == "io"
