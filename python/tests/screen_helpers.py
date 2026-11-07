"""Shared helpers for tests that read real pixels off the X screen (Xlib is imported lazily)."""
import subprocess
import time

import brightkiln as bk

W, H = 320, 240


def scene(t):
    """The fixed scene (same one the GPU demo draws), on a Surface or a gpu.Canvas."""
    t.fill((20, 24, 40))
    bk.draw.rect(t, (200, 60, 60), (10, 10, 100, 60))
    bk.draw.rect(t, (240, 200, 80), (120, 10, 100, 60), 3)
    bk.draw.circle(t, (80, 200, 140), (60, 140), 40)
    bk.draw.circle(t, (120, 160, 255), (160, 140), 40, 1)
    bk.draw.line(t, (255, 255, 255), (10, 200), (300, 230))
    bk.draw.line(t, (200, 120, 255), (10, 230), (300, 200), 6)
    bk.draw.polygon(t, (255, 160, 40), [(260, 40), (280, 100), (230, 60), (290, 60), (240, 100)])
    bk.draw.circle(t, (255, 255, 255, 90), (100, 110), 50)


def expected(src, ww, wh):
    """What a window of size ww x wh must show: nearest-neighbour with the engine's integer mapping."""
    out = bytearray(ww * wh * 3)
    for y in range(wh):
        sy = y * H // wh
        for x in range(ww):
            i, o = (sy * W + x * W // ww) * 4, (y * ww + x) * 3
            out[o : o + 3] = src[i : i + 3]
    return out


def grab(ox, oy, ww, wh):
    from Xlib import X, display as xdisplay

    d = xdisplay.Display()
    try:
        raw = d.screen().root.get_image(ox, oy, ww, wh, X.ZPixmap, 0xFFFFFFFF).data
    finally:
        d.close()
    out = bytearray(ww * wh * 3)
    for p in range(ww * wh):  # BGRX -> RGB
        out[p * 3], out[p * 3 + 1], out[p * 3 + 2] = raw[p * 4 + 2], raw[p * 4 + 1], raw[p * 4]
    return out


def window_origin(caption):
    wid = subprocess.check_output(["xdotool", "search", "--name", f"^{caption}$"]).split()[0].decode()
    geo = dict(l.split("=") for l in subprocess.check_output(["xdotool", "getwindowgeometry", "--shell", wid]).decode().split())
    return wid, int(geo["X"]), int(geo["Y"])


def compare(got, want):
    diffs = [max(abs(got[i + k] - want[i + k]) for k in range(3)) for i in range(0, len(want), 3)]
    return max(diffs), sum(1 for d in diffs if d) / len(diffs)


def request_close(window_id):
    """Ask a window to close the way the window's close button does: a WM_DELETE_WINDOW message from the
    window manager. (The window should answer by reporting a close request, not by vanishing.)"""
    from Xlib import X, display as xdisplay, protocol

    d = xdisplay.Display()
    try:
        win = d.create_resource_object("window", int(window_id))
        event = protocol.event.ClientMessage(
            window=win,
            client_type=d.intern_atom("WM_PROTOCOLS"),
            data=(32, [d.intern_atom("WM_DELETE_WINDOW"), X.CurrentTime, 0, 0, 0]),
        )
        win.send_event(event, event_mask=X.NoEventMask)
        d.flush()
        d.sync()
    finally:
        d.close()


def space_press_events(wid, collect, attempts=4, wait=1.5):
    """Inject a space-bar press into window `wid` and return the events the window reported.

    A single synthetic key press can be lost on a busy X server (focus not yet processed, the press landing
    before the window has handled FocusIn), so this focuses the window, lets the program process that,
    presses the key, and retries if no space key-down arrived. `collect(seconds)` must run the window's event
    handling for that long and return the events it saw. The result holds every event from every attempt, so
    a failure message can show what really arrived."""
    got = []
    for _ in range(attempts):
        subprocess.run(["xdotool", "windowfocus", "--sync", wid])
        # move from somewhere else: a pointer already at the target would produce no motion event
        subprocess.run(["xdotool", "mousemove", "--window", wid, "90", "40"])
        subprocess.run(["xdotool", "mousemove", "--window", wid, "100", "50"])
        got += collect(0.3)  # let the window process the focus change and the pointer motion first
        subprocess.run(["xdotool", "key", "space"])
        deadline = time.time() + wait
        while time.time() < deadline:
            got += collect(0.1)
            if any(e.type == bk.KEYDOWN and e.key == bk.K_SPACE for e in got):
                return got
    return got


class FileDrag:
    """Drag files onto a window the way a file manager does on X11 (the XDND protocol), so drop events can be
    tested under xvfb. `pump()` is called between steps so the window under test reads its events (the files
    must exist: the window resolves their paths)."""

    def __init__(self, window_id, paths, pump):
        from Xlib import X, display as xdisplay

        self.X, self.pump = X, pump
        self.d = xdisplay.Display()
        a = self.d.intern_atom
        self.atoms = {n: a(n) for n in ("XdndEnter", "XdndPosition", "XdndDrop", "XdndLeave", "XdndSelection",
                                         "XdndActionCopy", "text/uri-list", "XdndStatus", "XdndFinished")}
        self.target = self.d.create_resource_object("window", int(window_id))
        root = self.d.screen().root
        self.source = root.create_window(0, 0, 1, 1, 0, X.CopyFromParent)
        self.source.set_selection_owner(self.atoms["XdndSelection"], X.CurrentTime)
        self.data = "".join("file://" + p + "\r\n" for p in paths).encode()
        self.d.flush()

    def _send(self, name, rest):
        from Xlib import protocol

        e = protocol.event.ClientMessage(window=self.target, client_type=self.atoms[name],
                                         data=(32, [self.source.id] + rest))
        self.target.send_event(e, event_mask=self.X.NoEventMask)
        self.d.flush()

    def _serve(self, seconds):
        """Answer the window's request for the dragged data while it pumps its events."""
        from Xlib import protocol

        end = time.time() + seconds
        while time.time() < end:
            self.pump()
            while self.d.pending_events():
                ev = self.d.next_event()
                if ev.type == self.X.SelectionRequest:
                    ev.requestor.change_property(ev.property, ev.target, 8, self.data)
                    note = protocol.event.SelectionNotify(time=ev.time, requestor=ev.requestor,
                                                          selection=ev.selection, target=ev.target,
                                                          property=ev.property)
                    ev.requestor.send_event(note)
                    self.d.flush()
            time.sleep(0.02)

    def hover(self, seconds=1.0):
        self._send("XdndEnter", [5 << 24, self.atoms["text/uri-list"], 0, 0])
        self._send("XdndPosition", [0, (10 << 16) | 10, self.X.CurrentTime, self.atoms["XdndActionCopy"]])
        self._serve(seconds)

    def drop(self, seconds=1.0):
        self._send("XdndDrop", [0, self.X.CurrentTime, 0, 0])
        self._serve(seconds)

    def leave(self, seconds=1.0):
        self._send("XdndLeave", [0, 0, 0, 0])
        self._serve(seconds)

    def close(self):
        self.source.destroy()
        self.d.close()
