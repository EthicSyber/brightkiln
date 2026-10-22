"""Python GPU window: open, draw with bk.draw, present, receive input, and show correct pixels on screen.

Needs an X display (e.g. xvfb-run), xdotool, python-xlib, GPU window support in libbrightkiln and a GPU
adapter that can present to the display. Skipped otherwise; BRIGHTKILN_REQUIRE_DISPLAY turns a window that
cannot open into a failure."""
import os
import shutil
import subprocess
import time

import pytest

import brightkiln as bk
from brightkiln import gpu

Xlib = pytest.importorskip("Xlib")
from Xlib import X, display as xdisplay

pytestmark = pytest.mark.skipif(
    not os.environ.get("DISPLAY") or not shutil.which("xdotool") or not gpu.HAS_WINDOW,
    reason="needs DISPLAY, xdotool and a libbrightkiln built with GPU window support (try xvfb-run)",
)

W, H = 320, 240


def open_window(size, caption):
    try:
        return gpu.Window(size, caption)
    except bk.BrightkilnError as e:
        if os.environ.get("BRIGHTKILN_REQUIRE_DISPLAY"):
            pytest.fail(f"could not open a GPU window: {e}")
        pytest.skip(f"no GPU adapter can present to this display: {e}")


def scene(t):
    t.fill((20, 24, 40))
    bk.draw.rect(t, (200, 60, 60), (10, 10, 100, 60))
    bk.draw.rect(t, (240, 200, 80), (120, 10, 100, 60), 3)
    bk.draw.circle(t, (80, 200, 140), (60, 140), 40)
    bk.draw.circle(t, (120, 160, 255), (160, 140), 40, 1)
    bk.draw.line(t, (255, 255, 255), (10, 200), (300, 230))
    bk.draw.line(t, (200, 120, 255), (10, 230), (300, 200), 6)
    bk.draw.polygon(t, (255, 160, 40), [(260, 40), (280, 100), (230, 60), (290, 60), (240, 100)])
    bk.draw.circle(t, (255, 255, 255, 90), (100, 110), 50)


def pump(win, seconds, draw=None):
    """Keep the window alive and presenting, as a real program's main loop would."""
    end, events = time.time() + seconds, []
    while time.time() < end:
        events += win.events()
        if draw:
            draw(win.canvas)
        win.flip()
    return events


def window_origin(caption):
    wid = subprocess.check_output(["xdotool", "search", "--name", f"^{caption}$"]).split()[0].decode()
    geo = dict(l.split("=") for l in subprocess.check_output(["xdotool", "getwindowgeometry", "--shell", wid]).decode().split())
    return wid, int(geo["X"]), int(geo["Y"])


def grab(ox, oy, ww, wh):
    d = xdisplay.Display()
    try:
        raw = d.screen().root.get_image(ox, oy, ww, wh, X.ZPixmap, 0xFFFFFFFF).data
    finally:
        d.close()
    out = bytearray(ww * wh * 3)
    for p in range(ww * wh):  # BGRX -> RGB
        out[p * 3], out[p * 3 + 1], out[p * 3 + 2] = raw[p * 4 + 2], raw[p * 4 + 1], raw[p * 4]
    return out


def expected(src, ww, wh):
    out = bytearray(ww * wh * 3)
    for y in range(wh):
        sy = y * H // wh
        for x in range(ww):
            i, o = (sy * W + x * W // ww) * 4, (y * ww + x) * 3
            out[o : o + 3] = src[i : i + 3]
    return out


def test_open_draw_flip_close_and_reopen():
    with open_window((160, 120), "bk-gpu-lifecycle") as win:
        assert isinstance(win.adapter, str) and win.adapter
        assert win.canvas.get_size() == (160, 120)
        img = win.image(bk.Surface((8, 8)))
        for _ in range(4):
            win.canvas.clear((10, 20, 30))
            bk.draw.circle(win.canvas, (200, 60, 60), (80, 60), 30)
            win.canvas.blit(img, (4, 4))
            win.flip()
            assert isinstance(win.events(), list)
        canvas = win.canvas
    with pytest.raises(ValueError):  # the window is closed: its canvas and the window itself are unusable
        canvas.clear((1, 2, 3))
    with pytest.raises(ValueError):
        win.flip()
    with open_window((64, 64), "bk-gpu-second") as again:  # the window system allows one event loop; reuse must work
        again.canvas.clear((1, 2, 3))
        again.flip()


def test_an_image_from_the_headless_context_cannot_be_drawn_in_a_window():
    img = gpu.Image(bk.Surface((4, 4)))
    with open_window((64, 64), "bk-gpu-ctx") as win:
        with pytest.raises(bk.BrightkilnError, match="different GPU contexts"):
            win.canvas.blit(img)


def test_keyboard_and_mouse_events_arrive():
    caption = "bk-gpu-input"
    with open_window((200, 100), caption) as win:
        pump(win, 0.8, lambda c: c.clear((10, 20, 30)))
        wid, _, _ = window_origin(caption)
        subprocess.run(["xdotool", "windowfocus", "--sync", wid])
        subprocess.run(["xdotool", "mousemove", "--window", wid, "100", "50"])
        subprocess.run(["xdotool", "key", "space"])
        events = pump(win, 1.5)
    assert any(e.type == bk.MOUSEMOTION and e.pos == (100, 50) for e in events), events
    assert any(e.type == bk.KEYDOWN and e.key == bk.K_SPACE for e in events), events


@pytest.mark.parametrize("size", [(320, 240), (640, 480), (240, 180), (500, 333)])
def test_window_pixels_match_the_software_renderer(size):
    caption = "bk-gpu-pixels"
    ref = bk.Surface((W, H))
    scene(ref)
    with open_window((W, H), caption) as win:
        pump(win, 0.8, scene)
        wid, ox, oy = window_origin(caption)
        if size != (W, H):
            subprocess.run(["xdotool", "windowsize", "--sync", wid, str(size[0]), str(size[1])], check=True)
            pump(win, 1.5, scene)
        got, want = grab(ox, oy, *size), expected(ref.to_bytes(), *size)
    diffs = [max(abs(got[i + k] - want[i + k]) for k in range(3)) for i in range(0, len(want), 3)]
    different = sum(1 for d in diffs if d)
    # Opaque shapes are identical; only the translucent circle (~10% of the scene) may differ by blending rounding.
    assert max(diffs) <= 2, f"largest channel difference {max(diffs)}"
    assert different / len(diffs) <= 0.12, f"{100 * different / len(diffs):.1f}% of pixels differ"
