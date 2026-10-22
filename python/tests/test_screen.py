"""End-to-end: read real pixels off the X screen after flip(), at 1:1, 2x and downscaled window sizes.
Needs an X display, xdotool and python-xlib (e.g. `xvfb-run -a pytest`); skipped otherwise."""
import os, shutil, subprocess, time
import pytest
import brightkiln as bk

Xlib = pytest.importorskip("Xlib")
from Xlib import display as xd, X

pytestmark = pytest.mark.skipif(not os.environ.get("DISPLAY") or not shutil.which("xdotool"),
                                reason="needs DISPLAY and xdotool (try xvfb-run)")


def _grab(x, y, w, h):
    raw = xd.Display().screen().root.get_image(x, y, w, h, X.ZPixmap, 0xffffffff).data
    return lambda cx, cy: (raw[(cy * w + cx) * 4 + 2], raw[(cy * w + cx) * 4 + 1], raw[(cy * w + cx) * 4])


def _settle(n=12):
    for _ in range(n):
        bk.event.get(); bk.display.flip(); time.sleep(0.05)


def test_presented_pixels_are_correct_at_several_window_sizes():
    s = bk.display.set_mode((200, 100), "pixeltest")
    try:
        s.fill((10, 20, 30)); bk.draw.rect(s, (255, 0, 0), (0, 0, 100, 50))
        _settle()
        wid = subprocess.check_output(["xdotool", "search", "--name", "^pixeltest$"]).split()[0].decode()
        geo = dict(l.split("=") for l in subprocess.check_output(["xdotool", "getwindowgeometry", "--shell", wid]).decode().split())
        ox, oy = int(geo["X"]), int(geo["Y"])
        red, bg = (255, 0, 0), (10, 20, 30)

        p = _grab(ox, oy, 200, 100)                      # 1:1
        assert p(50, 25) == red and p(150, 75) == bg

        subprocess.run(["xdotool", "windowsize", "--sync", wid, "400", "200"]); _settle()
        p = _grab(ox, oy, 400, 200)                      # 2x upscale: red covers exactly the top-left quadrant
        assert p(100, 50) == red and p(199, 99) == red and p(201, 101) == bg and p(300, 150) == bg

        subprocess.run(["xdotool", "windowsize", "--sync", wid, "150", "75"]); _settle()
        p = _grab(ox, oy, 150, 75)                       # downscale
        assert p(30, 15) == red and p(120, 60) == bg
    finally:
        bk.display.quit()
