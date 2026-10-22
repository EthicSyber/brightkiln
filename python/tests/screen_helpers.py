"""Shared helpers for tests that read real pixels off the X screen (Xlib is imported lazily)."""
import subprocess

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
