"""End to end: run the GPU demo's fixed scene in a real window, read the pixels off the X screen, and
compare them with the software renderer at 1:1, 2x, downscaled and odd window sizes.

Needs: an X display (e.g. xvfb-run), xdotool, python-xlib, a GPU adapter that can present to the display
(a software Vulkan driver works), and the example built with
`cargo build --features gpu --example gpu_bounce`. Skipped otherwise."""
import os
import select
import shutil
import subprocess
import time

import pytest

import brightkiln as bk

Xlib = pytest.importorskip("Xlib")
from Xlib import X, display as xdisplay

ROOT = os.path.join(os.path.dirname(__file__), "..", "..")
CANDIDATES = [os.environ.get("BRIGHTKILN_GPU_EXAMPLE", "")] + [
    os.path.join(ROOT, "target", kind, "examples", "gpu_bounce") for kind in ("release", "debug")
]
EXAMPLE = next((p for p in CANDIDATES if p and os.path.exists(p)), None)

pytestmark = pytest.mark.skipif(
    not os.environ.get("DISPLAY") or not shutil.which("xdotool") or EXAMPLE is None,
    reason="needs DISPLAY, xdotool and the built gpu_bounce example (try xvfb-run)",
)

W, H = 320, 240
TITLE = "brightkiln GPU bounce"


def reference():
    s = bk.Surface((W, H))
    s.fill((20, 24, 40))
    bk.draw.rect(s, (200, 60, 60), (10, 10, 100, 60))
    bk.draw.rect(s, (240, 200, 80), (120, 10, 100, 60), 3)
    bk.draw.circle(s, (80, 200, 140), (60, 140), 40)
    bk.draw.circle(s, (120, 160, 255), (160, 140), 40, 1)
    bk.draw.line(s, (255, 255, 255), (10, 200), (300, 230))
    bk.draw.line(s, (200, 120, 255), (10, 230), (300, 200), 6)
    bk.draw.polygon(s, (255, 160, 40), [(260, 40), (280, 100), (230, 60), (290, 60), (240, 100)])
    bk.draw.circle(s, (255, 255, 255, 90), (100, 110), 50)
    return s.to_bytes()


def scaled(src, ww, wh):
    """What a window of size ww x wh must show: nearest-neighbour with the engine's integer mapping."""
    out = bytearray(ww * wh * 3)
    for y in range(wh):
        sy = y * H // wh
        for x in range(ww):
            i, o = (sy * W + x * W // ww) * 4, (y * ww + x) * 3
            out[o : o + 3] = src[i : i + 3]
    return out


def grab(ox, oy, ww, wh):
    raw = xdisplay.Display().screen().root.get_image(ox, oy, ww, wh, X.ZPixmap, 0xFFFFFFFF).data
    out = bytearray(ww * wh * 3)
    for p in range(ww * wh):  # BGRX -> RGB
        out[p * 3], out[p * 3 + 1], out[p * 3 + 2] = raw[p * 4 + 2], raw[p * 4 + 1], raw[p * 4]
    return out


def wait_until_ready(proc, timeout=25.0):
    """Block until the demo says its window is open (it prints 'adapter: ...' then) or it exits.

    This matters: winit's one-time connection to the X server fails, for the whole process, if other X
    clients (xdotool, python-xlib) are busy while it starts. So nothing may probe X until the demo is up."""
    seen, end = [], time.time() + timeout
    while time.time() < end and proc.poll() is None:
        if select.select([proc.stderr], [], [], 0.25)[0]:
            line = proc.stderr.readline()
            seen.append(line)
            if line.startswith("adapter:"):
                return True, "".join(seen)
    return False, "".join(seen) + (proc.stderr.read() if proc.poll() is not None else "")


def find_window(proc, timeout=25.0):
    """The window id, or None if the demo exited first or the wait timed out."""
    end = time.time() + timeout
    while time.time() < end and proc.poll() is None:
        found = subprocess.run(["xdotool", "search", "--name", TITLE], capture_output=True, text=True).stdout.split()
        if found:
            return found[0]
        time.sleep(0.25)
    return None


@pytest.mark.parametrize("size", [(320, 240), (640, 480), (240, 180), (500, 333)])
def test_window_pixels_match_the_software_renderer(size):
    proc = subprocess.Popen([EXAMPLE, "--shot", "--hold-ms", "60000"], stderr=subprocess.PIPE, text=True)
    try:
        ready, err = wait_until_ready(proc)
        wid = find_window(proc) if ready else None
        if wid is None:
            if proc.poll() is None:
                pytest.fail(f"the GPU window never appeared (the demo is still running):\n{err}")
            # Skip only for the demo's own "no presentable GPU here" message, and never where CI sets
            # BRIGHTKILN_REQUIRE_DISPLAY. Any other early exit, such as a crash, is a failure.
            if "could not open a GPU window" in err and not os.environ.get("BRIGHTKILN_REQUIRE_DISPLAY"):
                pytest.skip(f"no GPU adapter can present to this display: {err.strip()}")
            pytest.fail(f"the demo exited with code {proc.returncode} before showing a window:\n{err}")
        time.sleep(1.5)
        geo = dict(l.split("=") for l in subprocess.check_output(["xdotool", "getwindowgeometry", "--shell", wid]).decode().split())
        ox, oy = int(geo["X"]), int(geo["Y"])
        ww, wh = size
        if size != (W, H):
            subprocess.run(["xdotool", "windowsize", "--sync", wid, str(ww), str(wh)], check=True)
            time.sleep(1.5)
        got, want = grab(ox, oy, ww, wh), scaled(reference(), ww, wh)
        diffs = [max(abs(got[i + k] - want[i + k]) for k in range(3)) for i in range(0, len(want), 3)]
        different = sum(1 for d in diffs if d)
        # Opaque shapes must be identical. Only the translucent circle (~10% of the scene) may differ,
        # and only by blending rounding.
        assert max(diffs) <= 2, f"largest channel difference {max(diffs)}"
        assert different / len(diffs) <= 0.12, f"{100 * different / len(diffs):.1f}% of pixels differ"
    finally:
        proc.terminate()
        proc.wait(timeout=10)
