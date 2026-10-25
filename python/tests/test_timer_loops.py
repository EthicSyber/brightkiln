"""The default timer, `bk.timer`, runs inside event handling and `run()` loops, on the caller's thread.

Needs a window (a display, e.g. xvfb-run, or macOS), but no input injection. The GPU window variants need GPU
support. Real time is used with generous limits."""
import os
import sys
import threading
import time

import pytest

import brightkiln as bk
from brightkiln import gpu

pytestmark = pytest.mark.skipif(not os.environ.get("DISPLAY") and sys.platform != "darwin", reason="needs a display (try xvfb-run)")
REQUIRE = bool(os.environ.get("BRIGHTKILN_REQUIRE_DISPLAY"))


@pytest.fixture(params=["software", "gpu"])
def win(request):
    kind = request.param
    if kind == "gpu" and not (gpu.HAS_GPU and gpu.HAS_WINDOW and gpu.is_available()):
        pytest.skip("no GPU window support here")
    bk.timer.cancel_all()
    try:
        if kind == "software":
            bk.display.set_mode((160, 100), "bk-timer-loops")
            window, events = bk.display, bk.event.get
        else:
            window = gpu.Window((160, 100), "bk-timer-loops")
            events = window.events
    except (RuntimeError, bk.BrightkilnError) as e:
        if REQUIRE:
            pytest.fail(f"could not open a window: {e}")
        pytest.skip(f"no window available here: {e}")
    try:
        yield window, events
    finally:
        bk.timer.cancel_all()
        bk.display.quit() if kind == "software" else window.close()


def test_event_handling_runs_due_timers_on_the_callers_thread(win):
    _, events = win
    seen = []
    bk.timer.after(30, lambda: seen.append(threading.get_ident()))
    deadline = time.time() + 5
    while not seen and time.time() < deadline:
        events()
        time.sleep(0.01)
    assert seen == [threading.get_ident()]


def test_a_timer_without_a_callback_arrives_as_a_timer_event(win):
    _, events = win
    t = bk.timer.after(20)
    got, deadline = [], time.time() + 5
    while not got and time.time() < deadline:
        got = [e for e in events() if e.type == bk.TIMER]
        time.sleep(0.01)
    assert got and got[0].timer is t


def test_run_keeps_timers_going_every_frame(win):
    window, _ = win
    ticks, frames = [], [0]
    bk.timer.every(25, lambda: ticks.append((time.perf_counter(), frames[0])))

    def on_frame(target):
        frames[0] += 1
        return len(ticks) < 4 and frames[0] < 600

    window.run(on_frame, fps=60)
    assert len(ticks) >= 4, f"only {len(ticks)} ticks in {frames[0]} frames"
    # The timer keeps its 25 ms schedule, so a tick after a late frame may follow the previous one
    # closely; what must not happen is a burst (two ticks in one frame) or ticks faster than the period.
    tick_frames = [f for _, f in ticks]
    assert len(set(tick_frames)) == len(tick_frames), f"two ticks in one frame: {tick_frames}"
    span = ticks[-1][0] - ticks[0][0]
    # each tick runs at the first frame on or after it is due, so up to one frame (1/60 s) late
    assert span >= 0.025 * (len(ticks) - 1) - 0.02, f"ticks faster than every 25 ms: {span:.4f}s for {len(ticks)}"


def test_timer_events_reach_on_event_in_a_run_loop(win):
    window, _ = win
    spawn = bk.timer.every(20)
    got, frames = [], [0]

    def on_event(e):
        if e.type == bk.TIMER and e.timer is spawn:
            got.append(e)
            return len(got) < 3

    def on_frame(target):
        frames[0] += 1
        return frames[0] < 600

    window.run(on_frame, on_event, fps=60)
    assert len(got) == 3 and frames[0] < 600, "on_event returning False must have stopped the loop"


def test_an_exception_in_a_timer_callback_stops_run_and_is_raised_from_it(win):
    window, _ = win

    def boom():
        raise RuntimeError("from a timer")

    bk.timer.after(10, boom)
    frames = [0]

    def on_frame(target):
        frames[0] += 1
        return frames[0] < 600

    with pytest.raises(RuntimeError, match="from a timer"):
        window.run(on_frame, fps=60)
    assert frames[0] < 600
