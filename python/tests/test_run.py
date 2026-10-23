"""The callback main loop, `run()`, on the software display and on the GPU window.

Unlike polling, `run()` keeps frames flowing while the operating system is busy with the window itself
(on macOS, dragging an edge to resize it). On Linux polling never froze, so these tests check the behaviour
that must hold everywhere: frames keep coming, events are delivered, a resize requested while the loop runs
is reported and the screen then shows the right pixels, pacing, error propagation, and going back to polling.

Needs an X display (e.g. xvfb-run) and xdotool; the GPU tests also need a GPU window. BRIGHTKILN_REQUIRE_DISPLAY
turns a window that cannot open into a failure."""
import os
import shutil
import subprocess
import time

import pytest

import brightkiln as bk
from brightkiln import gpu
from screen_helpers import H, W, compare, expected, grab, request_close, scene, window_origin

pytestmark = pytest.mark.skipif(
    not os.environ.get("DISPLAY") or not shutil.which("xdotool"),
    reason="needs DISPLAY and xdotool (try xvfb-run)",
)

REQUIRE = bool(os.environ.get("BRIGHTKILN_REQUIRE_DISPLAY"))


def _cannot_open(e):
    if REQUIRE:
        pytest.fail(f"could not open a window: {e}")
    pytest.skip(f"no window available here: {e}")


def make(kind):
    if kind == "software":
        bk.display.set_mode((160, 120), "bk-run-software")
        return bk.display, bk.display.get_surface
    return gpu.Window((160, 120), "bk-run-gpu"), None


@pytest.mark.parametrize("kind", ["software", "gpu"])
def test_frames_keep_coming_and_a_resize_is_reported_while_running(kind):
    if kind == "gpu" and not gpu.HAS_WINDOW:
        pytest.skip("libbrightkiln has no GPU window support")
    try:
        win, _ = make(kind)
    except (RuntimeError, bk.BrightkilnError) as e:
        _cannot_open(e)
    state = {"frames": 0, "resized": False, "after": 0}

    def on_event(e):
        if e.type == bk.VIDEORESIZE:
            state["resized"] = True

    def on_frame(t):
        state["frames"] += 1
        t.fill((10, 20, 30)) if hasattr(t, "fill") else None
        bk.draw.rect(t, (200, 60, 60), (state["frames"] % 60, 10, 40, 30))
        if state["frames"] == 5:
            win.set_size((220, 140))
        if state["resized"]:
            state["after"] += 1
        return state["after"] < 15 and state["frames"] < 400

    try:
        win.run(on_frame, on_event, fps=0)
        assert state["resized"], "the resize requested during run() must be reported"
        assert state["after"] >= 15, f"frames must keep coming after the resize, got {state['after']}"
    finally:
        bk.display.quit() if kind == "software" else win.close()


@pytest.mark.parametrize("kind", ["software", "gpu"])
def test_pacing_exceptions_and_polling_afterwards(kind):
    if kind == "gpu" and not gpu.HAS_WINDOW:
        pytest.skip("libbrightkiln has no GPU window support")
    try:
        win, _ = make(kind)
    except (RuntimeError, bk.BrightkilnError) as e:
        _cannot_open(e)
    try:
        # pacing: about 20 frames in a second
        n, start = [0], time.time()

        def counted(t):
            n[0] += 1
            return time.time() - start < 1.0

        win.run(counted, fps=20)
        assert 8 <= n[0] <= 32, f"20 fps should give about 20 frames in a second, got {n[0]}"

        # an exception in a callback stops the loop and is re-raised here, with its type and message
        def boom(t):
            raise ValueError("boom from on_frame")

        with pytest.raises(ValueError, match="boom from on_frame"):
            win.run(boom)

        def boom_event(e):
            raise KeyError("boom from on_event")

        resized = [False]

        def ask_for_a_resize(t):  # an input event only arrives if something happens, so make it happen
            if not resized[0]:
                resized[0] = True
                win.set_size((170, 130))
            return True

        with pytest.raises(KeyError):
            win.run(ask_for_a_resize, boom_event, fps=60)

        # run() can be used again, and polling still works afterwards
        win.run(lambda t: False)
        (win.flip() if kind == "gpu" else bk.display.flip())
        assert isinstance(win.events() if kind == "gpu" else bk.event.get(), list)

        # bad arguments are rejected before any native loop starts
        with pytest.raises(TypeError):
            win.run(None)
        with pytest.raises(TypeError):
            win.run(lambda t: False, on_event="nope")
        for bad in (-1, True, 1.5, "30"):
            with pytest.raises(ValueError):
                win.run(lambda t: False, fps=bad)
    finally:
        bk.display.quit() if kind == "software" else win.close()


@pytest.mark.parametrize("kind", ["software", "gpu"])
def test_input_events_reach_on_event_and_returning_false_stops_the_loop(kind):
    if kind == "gpu" and not gpu.HAS_WINDOW:
        pytest.skip("libbrightkiln has no GPU window support")
    caption = "bk-run-input"
    try:
        if kind == "software":
            bk.display.set_mode((200, 100), caption)
            win = bk.display
        else:
            win = gpu.Window((200, 100), caption)
    except (RuntimeError, bk.BrightkilnError) as e:
        _cannot_open(e)
    seen, frames, sent = [], [0], [False]
    try:
        wid, _, _ = window_origin_when_ready(win, caption, kind)

        def on_frame(t):
            frames[0] += 1
            if frames[0] % 25 == 3:  # resend now and then: a single synthetic press can be lost on a busy X server
                subprocess.Popen(["sh", "-c", f"xdotool windowfocus --sync {wid}; xdotool mousemove --window {wid} 90 40; xdotool mousemove --window {wid} 100 50; xdotool key space"])
            return frames[0] < 600  # safety net if the key never arrives

        def on_event(e):
            seen.append(e)
            return not (e.type == bk.KEYDOWN and e.key == bk.K_SPACE)

        win.run(on_frame, on_event, fps=60)
        assert any(e.type == bk.KEYDOWN and e.key == bk.K_SPACE for e in seen), seen
        assert any(e.type == bk.MOUSEMOTION and e.pos == (100, 50) for e in seen), seen
        assert frames[0] < 600, "on_event returning False must stop the loop"
    finally:
        bk.display.quit() if kind == "software" else win.close()


def window_origin_when_ready(win, caption, kind):
    """The window exists before run(); give the X server a moment to map it, then look it up."""
    for _ in range(40):
        try:
            return window_origin(caption)
        except subprocess.CalledProcessError:
            (win.events() if kind == "gpu" else bk.event.get())
            time.sleep(0.1)
    raise AssertionError("the window never appeared on the X server")


# --------------------------------------------------------- the point of run(): pixels after a live resize
@pytest.mark.parametrize("size", [(640, 480), (240, 180)])
def test_the_screen_is_correct_after_resizing_a_window_that_is_running(size):
    pytest.importorskip("Xlib")
    if not gpu.HAS_WINDOW:
        pytest.skip("libbrightkiln has no GPU window support")
    caption = "bk-run-pixels"
    try:
        win = gpu.Window((W, H), caption)
    except bk.BrightkilnError as e:
        _cannot_open(e)
    ref = bk.Surface((W, H))
    scene(ref)
    state = {"frames": 0, "resize_at": None, "after": 0, "result": None}
    try:
        wid, ox, oy = window_origin_when_ready(win, caption, "gpu")

        def on_event(e):
            if e.type == bk.VIDEORESIZE and e.size == size:
                state["resize_at"] = state["frames"]

        def on_frame(canvas):
            state["frames"] += 1
            scene(canvas)
            if state["frames"] == 5:
                subprocess.Popen(["xdotool", "windowsize", wid, str(size[0]), str(size[1])])
            if state["resize_at"] is not None:
                state["after"] += 1
                if state["after"] == 20:  # a few presented frames at the new size, then look at the screen
                    state["result"] = compare(grab(ox, oy, *size), expected(ref.to_bytes(), *size))
                    return False
            return state["frames"] < 600

        win.run(on_frame, on_event, fps=0)
    finally:
        win.close()
    assert state["resize_at"] is not None, "the resize to the requested size was never reported"
    worst, fraction = state["result"]
    # Opaque shapes are identical; only the translucent circle (~10% of the scene) may differ by rounding.
    assert worst <= 2, f"largest channel difference {worst}"
    assert fraction <= 0.12, f"{100 * fraction:.1f}% of pixels differ"


@pytest.mark.parametrize("kind", ["software", "gpu"])
def test_a_close_request_from_the_window_ends_the_loop(kind):
    """What the window's close button does: the window system asks the window to close, which arrives as a
    QUIT event. With no `on_event` it ends the loop; with an `on_event`, returning False does."""
    if kind == "gpu" and not gpu.HAS_WINDOW:
        pytest.skip("libbrightkiln has no GPU window support")
    pytest.importorskip("Xlib")
    caption = "bk-run-close"
    try:
        if kind == "software":
            bk.display.set_mode((160, 120), caption)
            win = bk.display
        else:
            win = gpu.Window((160, 120), caption)
    except (RuntimeError, bk.BrightkilnError) as e:
        _cannot_open(e)
    try:
        wid, _, _ = window_origin_when_ready(win, caption, kind)

        def ask_to_close_at_frame_3(counter):
            def on_frame(t):
                counter[0] += 1
                if counter[0] == 3:
                    request_close(wid)
                return counter[0] < 600  # safety net: the close request must arrive long before this
            return on_frame

        frames = [0]
        win.run(ask_to_close_at_frame_3(frames), fps=60)  # no on_event: QUIT stops the loop by default
        assert frames[0] < 600, "a close request must end the loop when there is no on_event"

        seen, frames = [], [0]

        def on_event(e):
            seen.append(e.type)
            return e.type != bk.QUIT

        win.run(ask_to_close_at_frame_3(frames), on_event, fps=60)
        assert bk.QUIT in seen and frames[0] < 600, (seen, frames)
    finally:
        bk.display.quit() if kind == "software" else win.close()
