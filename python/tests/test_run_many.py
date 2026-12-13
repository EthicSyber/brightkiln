"""One `run()` loop driving several windows (software and GPU): frame callbacks set with `set_on_frame`, every
joined window's events in the one `on_event`, windows opening and closing while the loop runs.

Needs an X display (e.g. xvfb-run) and xdotool; the GPU cases also need a GPU window. BRIGHTKILN_REQUIRE_DISPLAY
turns a window that cannot open into a failure."""
import gc
import os
import shutil
import subprocess
import time
import weakref

import pytest

import brightkiln as bk
from brightkiln import gpu
from screen_helpers import request_close

pytestmark = pytest.mark.skipif(
    not os.environ.get("DISPLAY") or not shutil.which("xdotool"),
    reason="needs DISPLAY and xdotool (try xvfb-run)",
)

REQUIRE = bool(os.environ.get("BRIGHTKILN_REQUIRE_DISPLAY"))
KINDS = ["software", "gpu"]


def _cannot_open(e):
    if REQUIRE:
        pytest.fail(f"could not open a window: {e}")
    pytest.skip(f"no window available here: {e}")


def _need_gpu(kind):
    if kind == "gpu" and not gpu.HAS_WINDOW:
        pytest.skip("libbrightkiln has no GPU window support")


def _open(kind, size, caption, **kw):
    try:
        if kind == "software":
            return bk.Window(size, caption, **kw)
        return gpu.Window(size, caption, **kw)
    except (RuntimeError, bk.BrightkilnError) as e:
        _cannot_open(e)


def _open_beside(first, kind, size, caption, **kw):
    """`_open`, closing `first` if this one cannot open (a skip would leave it open until collected)."""
    try:
        return _open(kind, size, caption, **kw)
    except BaseException:
        first.close()
        raise


def _wid(caption):
    return subprocess.check_output(["xdotool", "search", "--name", f"^{caption}$"]).split()[0].decode()


def _fill(t, color):
    if hasattr(t, "fill"):
        t.fill(color)
    else:
        t.clear(color)


@pytest.mark.parametrize("main_kind", KINDS)
@pytest.mark.parametrize("extra_kind", KINDS)
def test_one_loop_draws_every_joined_window_and_tags_their_events(main_kind, extra_kind):
    _need_gpu(main_kind)
    _need_gpu(extra_kind)
    main = _open(main_kind, (160, 120), f"bk-many-main-{main_kind}")
    extra = _open_beside(main, extra_kind, (120, 90), f"bk-many-extra-{extra_kind}")
    try:
        assert not extra.has_on_frame()
        counts = {"main": 0, "extra": 0}
        seen = []

        def extra_frame(t):
            counts["extra"] += 1
            _fill(t, (0, 90, 0))

        extra.set_on_frame(extra_frame)
        assert extra.has_on_frame() and not main.has_on_frame()
        caption = f"bk-many-extra-{extra_kind}"
        asked = {"close": None}

        def on_event(e):
            seen.append(e)
            if e.type == bk.QUIT and e.window == extra.id:
                return False  # the extra window's close button
            return True

        def on_frame(t):
            counts["main"] += 1
            _fill(t, (90, 0, 0))
            if counts["main"] == 10:
                request_close(_wid(caption))
                asked["close"] = time.time()
            return counts["main"] < 600  # a safety stop

        main.run(on_frame, on_event, fps=60)
        assert counts["main"] >= 10 and counts["extra"] >= 5, counts
        # The extra window is drawn at most once per frame of the main one (plus once after a resize).
        assert counts["extra"] <= counts["main"] + 3, counts
        quits = [e for e in seen if e.type == bk.QUIT]
        assert quits and quits[-1].window == extra.id, seen
        assert all(e.window in (main.id, extra.id) for e in seen), seen
        assert extra.events() == [] or all(e.type != bk.QUIT for e in extra.events())
    finally:
        extra.close()
        main.close()


@pytest.mark.parametrize("kind", KINDS)
def test_with_no_on_event_a_closed_extra_window_closes_and_the_loop_goes_on(kind):
    _need_gpu(kind)
    main = _open("software", (160, 120), "bk-many-default-main")
    extra = _open_beside(main, kind, (100, 80), f"bk-many-default-{kind}")
    state = {"frames": 0, "closed_at": None}
    try:
        extra.set_on_frame(lambda t: _fill(t, (0, 0, 90)))
        wid = _wid(f"bk-many-default-{kind}")

        def on_frame(t):
            state["frames"] += 1
            if state["frames"] == 5:
                request_close(wid)
            if state["closed_at"] is None and extra.id == 0:
                state["closed_at"] = state["frames"]
            return state["closed_at"] is None or state["frames"] < state["closed_at"] + 10

        main.run(on_frame, fps=60)
        assert state["closed_at"] is not None, "the extra window was not closed"
        assert state["frames"] >= state["closed_at"] + 10  # the loop kept going
        assert extra.id == 0 and not extra.has_on_frame()
    finally:
        extra.close()
        main.close()


@pytest.mark.parametrize("kind", KINDS)
def test_a_window_opened_in_the_loop_joins_it_and_can_close_itself(kind):
    _need_gpu(kind)
    main = _open("software", (160, 120), "bk-many-open-main")
    state = {"frames": 0, "new": None, "drawn": 0, "after_close": 0}
    try:
        def new_frame(t):
            state["drawn"] += 1
            _fill(t, (90, 90, 0))
            if state["drawn"] == 5:
                state["new"].close()  # from its own callback: it goes when this returns
                assert state["new"].id == 0

        def on_frame(t):
            state["frames"] += 1
            if state["frames"] == 3:
                state["new"] = _open(kind, (80, 60), f"bk-many-opened-{kind}")
                state["new"].set_on_frame(new_frame)
            if state["new"] is not None and state["new"].id == 0:
                state["after_close"] += 1
            return state["after_close"] < 10

        main.run(on_frame, fps=60)
        assert state["drawn"] == 5, state  # not drawn after closing itself
        assert state["after_close"] == 10
    finally:
        if state["new"] is not None:
            state["new"].close()
        main.close()


def test_the_events_a_window_queued_before_joining_reach_on_event():
    main = _open("software", (160, 120), "bk-many-queued-main")
    extra = _open_beside(main, "software", (100, 80), "bk-many-queued-extra", follow=True)
    try:
        for _ in range(5):
            main.events(); extra.flip(); time.sleep(0.02)
        extra.set_size((130, 70))
        end = time.time() + 2
        while time.time() < end:
            main.events()  # pumps the window system: the extra window's resize waits in its own queue
            time.sleep(0.02)
        extra.set_on_frame(lambda s: None)
        got, frames = [], [0]

        def frame(t):
            frames[0] += 1
            return not any(e.type == bk.VIDEORESIZE for e in got) and frames[0] < 300

        main.run(frame, lambda e: got.append(e) or True, fps=60)
        resized = [e for e in got if e.type == bk.VIDEORESIZE]
        assert resized and resized[-1].window == extra.id and resized[-1].size == (130, 70), got
        assert extra.surface.get_size() == (130, 70)  # delivered: the following surface took the size
    finally:
        extra.close()
        main.close()


@pytest.mark.parametrize("kind", KINDS)
def test_closing_the_run_window_from_a_callback_stops_the_loop_then_closes_it(kind):
    _need_gpu(kind)
    main = _open(kind, (160, 120), f"bk-many-selfclose-{kind}")
    state = {"frames": 0}

    def on_frame(t):
        state["frames"] += 1
        if state["frames"] == 3:
            main.close()
            assert main.id != 0  # still open until run() returns
        return True

    main.run(on_frame, fps=60)
    assert state["frames"] == 3
    assert main.id == 0


@pytest.mark.parametrize("kind", KINDS)
def test_an_extra_window_can_stop_the_loop_and_its_exceptions_are_raised(kind):
    _need_gpu(kind)
    main = _open("software", (160, 120), "bk-many-stop-main")
    extra = _open_beside(main, kind, (100, 80), f"bk-many-stop-{kind}")
    try:
        n = {"extra": 0}

        def stop_after_three(t):
            n["extra"] += 1
            return n["extra"] < 3

        extra.set_on_frame(stop_after_three)
        main.run(lambda t: True, fps=60)
        assert n["extra"] == 3

        def boom(t):
            raise KeyError("from the extra window")

        extra.set_on_frame(boom)
        with pytest.raises(KeyError, match="from the extra window"):
            main.run(lambda t: True, fps=60)
        extra.set_on_frame(None)
        assert not extra.has_on_frame()
        with pytest.raises(TypeError):
            extra.set_on_frame(42)
    finally:
        extra.close()
        main.close()


def test_a_frame_callback_is_kept_until_replaced_or_its_window_closes():
    import brightkiln as _bk

    main = _open("software", (100, 80), "bk-many-life-main")
    extra = _open_beside(main, "software", (80, 60), "bk-many-life-extra")
    try:
        class Drawer:
            def __call__(self, t):
                return None

        first = Drawer()
        ref = weakref.ref(first)
        extra.set_on_frame(first)
        del first
        gc.collect()
        assert ref() is not None  # the window keeps it
        extra.set_on_frame(Drawer())  # replaced: the first one is released
        main.run(lambda t: False, fps=60)
        gc.collect()
        assert ref() is None
        kept = len(_bk._frame_keep)
        extra.close()  # releases the second one
        _bk._flush_released()
        assert len(_bk._frame_keep) == kept - 1
    finally:
        extra.close()
        main.close()


def test_flip_does_nothing_for_windows_the_loop_presents():
    main = _open("software", (100, 80), "bk-many-flip-main")
    extra = _open_beside(main, "software", (80, 60), "bk-many-flip-extra")
    loose = _open("software", (80, 60), "bk-many-flip-loose")
    try:
        extra.set_on_frame(lambda s: extra.flip())

        def on_frame(t):
            main.flip()
            loose.flip()  # not in the loop: presents as usual
            return False

        main.run(on_frame, fps=60)
    finally:
        loose.close()
        extra.close()
        main.close()
