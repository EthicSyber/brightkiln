"""Window-mode changes asked for faster than the window carries them out end in the mode asked for last (a change
asked for while another is under way is held until the window settles). Needs a display (xvfb-run)."""

import os
import shutil
import time

import pytest

import brightkiln as bk
from brightkiln import gpu

pytestmark = pytest.mark.skipif(
    not os.environ.get("DISPLAY") or not shutil.which("xdotool"),
    reason="needs DISPLAY and xdotool (try xvfb-run)",
)

REQUIRE = bool(os.environ.get("BRIGHTKILN_REQUIRE_DISPLAY"))
KINDS = ["software", "gpu"]
LIMIT = 15.0  # seconds: two changes of at most 3 s each, with plenty to spare


def _open(kind, caption):
    if kind == "gpu" and not gpu.HAS_WINDOW:
        pytest.skip("libbrightkiln has no GPU window support")
    try:
        if kind == "software":
            return bk.Window((200, 150), caption, follow=True)
        return gpu.Window((200, 150), caption, follow=True)
    except (RuntimeError, bk.BrightkilnError) as e:
        if REQUIRE:
            pytest.fail(f"could not open a window: {e}")
        pytest.skip(f"no window available here: {e}")


def _need_monitor(win):
    if not win.get_monitors():
        win.close()
        pytest.skip("no monitor reported")


def _poll_until_settled(win):
    end = time.monotonic() + LIMIT
    while win.is_mode_changing() and time.monotonic() < end:
        win.events()
        win.flip()
        time.sleep(0.005)
    return not win.is_mode_changing()


@pytest.mark.parametrize("kind", KINDS)
def test_fast_changes_end_in_the_last_mode_asked_for(kind):
    with _open(kind, f"bk-modes-fast-{kind}") as win:
        _need_monitor(win)
        assert not win.is_mode_changing()
        win.set_window_mode(bk.BORDERLESS)
        win.set_window_mode(bk.MAXIMIZED)
        win.set_window_mode(bk.WINDOWED)
        assert win.is_mode_changing()           # borderless under way, windowed held
        assert _poll_until_settled(win)
        assert win.get_window_mode() == bk.WINDOWED
    assert not win.is_mode_changing()           # closed


@pytest.mark.parametrize("kind", KINDS)
def test_asking_again_for_the_change_under_way_drops_the_held_one(kind):
    with _open(kind, f"bk-modes-again-{kind}") as win:
        _need_monitor(win)
        win.set_window_mode(bk.BORDERLESS)
        win.set_window_mode(bk.MAXIMIZED)
        win.set_window_mode(bk.BORDERLESS)
        assert _poll_until_settled(win)
        assert win.get_window_mode() == bk.BORDERLESS
        win.set_window_mode(bk.WINDOWED)
        assert _poll_until_settled(win)
        assert win.get_window_mode() == bk.WINDOWED


@pytest.mark.parametrize("kind", KINDS)
def test_held_changes_go_on_inside_a_run_loop(kind):
    win = _open(kind, f"bk-modes-run-{kind}")
    try:
        _need_monitor(win)
        state = {"frames": 0, "start": None, "seen_changing": False}

        def on_frame(target):
            state["frames"] += 1
            if state["frames"] == 2:
                state["start"] = time.monotonic()
                win.set_window_mode(bk.BORDERLESS)
                win.set_window_mode(bk.MAXIMIZED)
                win.set_window_mode(bk.WINDOWED)
                state["seen_changing"] = win.is_mode_changing()
                return True
            if state["start"] is None:
                return True
            return win.is_mode_changing() and time.monotonic() - state["start"] < LIMIT

        win.run(on_frame, fps=60)
        assert state["seen_changing"]
        assert not win.is_mode_changing()
        assert win.get_window_mode() == bk.WINDOWED
    finally:
        win.close()


def test_is_mode_changing_is_documented_and_false_before_opening():
    assert not bk.Window.__new__(bk.Window).is_mode_changing()
