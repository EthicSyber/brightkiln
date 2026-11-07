"""window_demo.py: the Game without a window (requests, drops, reflow, cursors, video modes, the tour, drawing on
both renderers), and --tour through a real window in both loops and both window kinds.

The run tests need a display (e.g. xvfb-run); BRIGHTKILN_REQUIRE_DISPLAY turns a window that cannot open into a
failure."""
import os
import subprocess
import sys

import pytest

import brightkiln as bk
from brightkiln import gpu

PYTHON_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
REQUIRE = bool(os.environ.get("BRIGHTKILN_REQUIRE_DISPLAY"))

sys.path.insert(0, PYTHON_DIR)
try:
    import window_demo as demo
finally:
    sys.path.remove(PYTHON_DIR)

MODES = [bk.VideoMode((2560, 1440), 32, 60000), bk.VideoMode((1920, 1080), 32, 120000),
         bk.VideoMode((1920, 1080), 32, 60000), bk.VideoMode((1280, 720), 32, 60000)]
MONITOR = bk.Monitor("test screen", (0, 0), (1920, 1080), 120000, 1.0)


def _info(**kw):
    base = dict(monitors=[MONITOR], monitor=0, modes=MODES)
    base.update(kw)
    return demo.WindowInfo(**base)


@pytest.fixture
def game():
    g = demo.Game()
    g.set_info(_info())
    g.step(1 / 60)
    yield g
    g.close()


def _key(game, key, down=True):
    game.handle(bk.Event(bk.KEYDOWN if down else bk.KEYUP, key=key, repeat=False, mods=0))
    game.step(1 / 60)


def _tap(game, *keys):
    for k in keys:
        _key(game, k)
        _key(game, k, down=False)


def _centre(game, widget):
    game.ui.layout()
    x, y, w, h = game.ui.rect(widget)
    return (x + w // 2, y + h // 2)


def _motion(game, pos):
    game.handle(bk.Event(bk.MOUSEMOTION, pos=pos, rel=(0, 0), mods=0))
    game.step(1 / 60)


def _click(game, pos):
    for t in (bk.MOUSEBUTTONDOWN, bk.MOUSEBUTTONUP):
        game.handle(bk.Event(t, button=1, pos=pos, mods=0))
    game.step(1 / 60)


def _inside(game, size, *widgets):
    game.ui.layout()
    for w in widgets:
        x, y, rw, rh = game.ui.rect(w)
        assert x >= 0 and y >= 0 and x + rw <= size[0] and y + rh <= size[1], (w, (x, y, rw, rh), size)


def test_keys_queue_mode_requests(game):
    _tap(game, bk.K_F11)
    assert game.take_requests() == [("mode", bk.BORDERLESS)]
    game.set_info(_info(mode=bk.BORDERLESS))
    _tap(game, bk.K_F11)                                     # F11 again goes back
    assert game.take_requests() == [("mode", bk.WINDOWED)]
    _tap(game, bk.K_m)
    assert game.take_requests() == [("mode", bk.MAXIMIZED)]
    game.set_info(_info(mode=bk.MAXIMIZED))
    _tap(game, bk.K_m)
    _tap(game, bk.K_w)
    assert game.take_requests() == [("mode", bk.WINDOWED), ("mode", bk.WINDOWED)]
    assert game.running


def test_shift_f11_is_exclusive_at_the_picked_mode_and_not_also_borderless(game):
    assert game.picked == 1                                   # the monitor's own size at its highest refresh
    _key(game, bk.K_LSHIFT)
    _tap(game, bk.K_F11)
    _key(game, bk.K_LSHIFT, down=False)
    assert game.take_requests() == [("exclusive", MODES[1])]
    game.set_info(_info(mode=bk.EXCLUSIVE))
    _key(game, bk.K_LSHIFT)
    _tap(game, bk.K_F11)
    _key(game, bk.K_LSHIFT, down=False)
    assert game.take_requests() == [("mode", bk.WINDOWED)]
    game.set_info(_info(modes=[]))                            # no video modes: nothing to ask for
    assert game.picked is None
    _key(game, bk.K_LSHIFT)
    _tap(game, bk.K_F11)
    _key(game, bk.K_LSHIFT, down=False)
    assert game.take_requests() == [] and "lists no video modes" in game.log[-1]


def test_esc_goes_back_to_windowed_then_quits(game):
    game.set_info(_info(mode=bk.BORDERLESS))
    _tap(game, bk.K_ESCAPE)
    assert game.take_requests() == [("mode", bk.WINDOWED)] and game.running
    game.set_info(_info(mode=bk.WINDOWED))
    _tap(game, bk.K_ESCAPE)
    assert game.take_requests() == [] and not game.running
    assert not game.handle(bk.Event(bk.QUIT))


def test_follow_and_vsync_requests(game):
    _tap(game, bk.K_f)
    assert game.take_requests() == [("follow", False)]
    game.set_info(_info(follow=False))
    _tap(game, bk.K_f)
    assert game.take_requests() == [("follow", True)]
    _tap(game, bk.K_v)                                        # a software window: no vsync control
    assert game.take_requests() == [] and "software window" in game.log[-1]
    offered = [gpu.VSYNC_FIFO, gpu.VSYNC_IMMEDIATE]
    game.set_info(_info(vsync=gpu.VSYNC_FIFO, vsync_modes=offered))
    _tap(game, bk.K_v)
    assert game.take_requests() == [("vsync", gpu.VSYNC_IMMEDIATE)]
    game.set_info(_info(vsync=gpu.VSYNC_IMMEDIATE, vsync_modes=offered))
    _tap(game, bk.K_v)
    assert game.take_requests() == [("vsync", gpu.VSYNC_FIFO)]
    lines = dict(game.status_lines())
    assert lines["Vsync"] == "IMMEDIATE (offers FIFO, IMMEDIATE)"


def test_second_window_requests_and_events(game):
    _tap(game, bk.K_n)
    assert game.take_requests() == [("second", True)] and game.second_wanted
    game.second_id = 2
    assert dict(game.status_lines())["Second"] == "open, id 2"
    for x in range(5):                                        # a run of motion is one line
        assert game.handle_second(bk.Event(bk.MOUSEMOTION, pos=(x, 3), rel=(1, 0), window=2))
    assert game.handle_second(bk.Event(bk.VIDEORESIZE, size=(840, 600), window_size=(420, 300), scale=2.0, window=2))
    assert game.second_events == ["motion at 4, 3", "resized 840 x 600 px, scale 2"]
    assert not game.handle_second(bk.Event(bk.QUIT, window=2))
    assert game.take_requests() == [("second", False)] and not game.second_wanted and game.second_id == 0
    _tap(game, bk.K_n)
    assert game.take_requests() == [("second", True)]
    assert not game.handle_second(bk.Event(bk.KEYDOWN, key=bk.K_ESCAPE, repeat=False, mods=0, window=3))
    assert game.take_requests() == [("second", False)]
    assert game.running                                       # closing the second window never quits


def test_drop_list_keeps_the_last_eight_with_window_index_and_full_path(game, tmp_path):
    long_dir = tmp_path / ("a folder with a rather long name " * 3).strip()
    paths = [str(long_dir / f"file {i}.png") for i in range(10)]
    for i, p in enumerate(paths):
        game.handle(bk.Event(bk.DROPHOVER if i < 3 else bk.DROPFILE, path=p, index=i % 3, window=1 + i % 2))
    game.handle_second(bk.Event(bk.DROPCANCEL, window=2))
    game.step(1 / 60)
    assert len(game.drops) == demo.DROPS_KEPT
    assert game.drops[-1] == ("cancel", 2, None, "")
    assert game.drops[-2] == ("drop", 2, 0, paths[9])          # the full path, however long
    assert game.drops[0] == ("drop", 2, 0, paths[3])
    texts = [game.ui.text(lab) for lab in game.drop_lines]
    assert texts[0] == "window 2: cancel"                      # newest first
    assert texts[1].startswith("window 2: drop #0  ...") and texts[1].endswith("file 9.png")
    assert game.second_events[-1] == "drop cancel"
    _inside(game, (demo.W, demo.H), *game.drop_lines)


def test_follow_reflows_at_scale_2_and_on_resize(game):
    def check(size):
        _inside(game, size, game.side, game.drop_box, game.list, *(c for c, _ in game.cells), *game.hint_lines,
                game.said, game.picked_label)

    check((demo.W, demo.H))
    _, _, w1, _ = game.ui.rect(game.side)
    size = (demo.W * 2, demo.H * 2)
    game.fit_window(size, 2.0)
    check(size)
    _, _, w2, _ = game.ui.rect(game.side)
    assert w2 == 2 * w1                                       # drawn at twice the size, not stretched
    for size in [(2400, 1500), (demo.MIN_SIZE[0] * 2, demo.MIN_SIZE[1] * 2)]:
        game.handle(bk.Event(bk.VIDEORESIZE, size=size, window_size=(size[0] // 2, size[1] // 2), scale=2.0))
        assert game.ui.viewport == size and game.ui.scale == 2.0
        check(size)
    game.fit_window(demo.MIN_SIZE, 1.0)
    check(demo.MIN_SIZE)
    # Following off: the surface keeps its size, so a resize changes only the scale, never the viewport.
    game.set_info(_info(follow=False))
    game.handle(bk.Event(bk.VIDEORESIZE, size=(3000, 2000), window_size=(1500, 1000), scale=1.0))
    assert game.ui.viewport == demo.MIN_SIZE
    surface = bk.Surface((900, 640))
    game.draw(surface)                                         # the drawing fits the target it is given
    assert game.ui.viewport == (900, 640)


def test_cursor_grid_and_forced_cursor(game):
    assert len(game.cells) == 13
    for (cell, label), shape in zip(game.cells, demo.CURSORS):
        _motion(game, _centre(game, label))
        assert game.cursor() == shape, demo.CURSOR_NAMES[shape]
    _motion(game, _centre(game, game.title))
    assert game.cursor() == bk.CURSOR_ARROW
    assert dict(game.status_lines())["Cursor"] == "auto (the UI's: arrow)"
    seen = []
    for _ in range(len(demo.CURSORS) + 1):
        _tap(game, bk.K_c)
        seen.append(game.cursor())
    assert seen == demo.CURSORS + [bk.CURSOR_ARROW]           # forced shapes, then back to the UI's
    assert game.forced == bk.CURSOR_AUTO
    _tap(game, bk.K_c, bk.K_c, bk.K_c)
    _motion(game, _centre(game, game.cells[0][1]))
    assert game.cursor() == bk.CURSOR_HAND and game.second_cursor() == bk.CURSOR_HAND
    assert dict(game.status_lines())["Cursor"] == "forced: hand"
    assert game.take_requests() == []                          # the cursor is not a window request


def test_video_mode_list_and_pick(game):
    u = game.ui
    assert u.view_row_count(game.list) == len(MODES) and u.selection(game.list) == [1]
    assert u.text(game.picked_label) == "picked: 1920 x 1080 at 120.00 Hz"
    u.layout()
    x, y, w, h = u.rect(game.list)
    pos = next((x + w // 2, yy) for yy in range(y, y + h) if u.view_row_at_point(game.list, (x + w // 2, yy)) == 3)
    _click(game, pos)
    assert game.picked == 3 and u.selection(game.list) == [3]
    _key(game, bk.K_LSHIFT)
    _tap(game, bk.K_F11)
    _key(game, bk.K_LSHIFT, down=False)
    assert game.take_requests() == [("exclusive", MODES[3])]
    u.focus(game.list)                                         # the keys: arrows move, Enter picks
    _tap(game, bk.K_UP, bk.K_RETURN)
    assert game.picked == 2
    game.set_info(_info(modes=list(reversed(MODES))))          # the same mode, elsewhere in a new list
    assert game.picked == 1 and game.info.modes[1] == MODES[2]
    game.set_info(_info(modes=MODES[3:], monitor=None))        # gone: back to a default (the first)
    assert game.picked == 0


def test_status_lines(game):
    game.set_info(_info(mode=bk.MAXIMIZED, window_size=(1000, 700), surface_size=(2000, 1400), scale=2.0))
    lines = dict(game.status_lines())
    assert lines["Mode"] == "maximized" and lines["Window"] == "1000 x 700 (logical)"
    assert lines["Surface"] == "2000 x 1400 px" and lines["Scale"] == "2" and lines["Follow"] == "on"
    assert lines["Monitors"] == "1" and lines["Monitor"] == "0: test screen"
    assert lines["Screen"] == "1920 x 1080 at 0, 0, 120 Hz, scale 1"
    assert lines["Second"] == "closed" and lines["Vsync"].startswith("set by the system")
    game.step(1 / 60)
    assert game.ui.text(game.status["Mode"]) == "maximized"


def test_tour_asks_for_everything_then_stops():
    game = demo.Game(tour=True, tour_frames=2)
    try:
        offered = [gpu.VSYNC_FIFO, gpu.VSYNC_MAILBOX, gpu.VSYNC_IMMEDIATE]
        game.set_info(_info(vsync=gpu.VSYNC_FIFO, vsync_modes=offered))
        asked, frames = [], 0
        while game.running and frames < 3000:
            game.step(1 / 60)
            frames += 1
            for name, value in game.take_requests():
                asked.append((name, value))
                if name == "mode":
                    game.set_info(_info(mode=value, vsync=game.info.vsync, vsync_modes=offered))
                elif name == "exclusive":
                    game.set_info(_info(mode=bk.EXCLUSIVE, vsync=game.info.vsync, vsync_modes=offered))
                elif name == "vsync":
                    game.set_info(_info(vsync=value, vsync_modes=offered))
                elif name == "follow":
                    game.set_info(_info(follow=value, vsync=game.info.vsync, vsync_modes=offered))
        assert not game.running and game.log[-1] == "tour done" and frames < 3000
        assert asked[:4] == [("mode", bk.BORDERLESS), ("mode", bk.MAXIMIZED), ("exclusive", MODES[1]),
                             ("mode", bk.WINDOWED)]
        assert asked[4:9] == [("follow", False), ("follow", True), ("vsync", gpu.VSYNC_MAILBOX),
                              ("vsync", gpu.VSYNC_IMMEDIATE), ("vsync", gpu.VSYNC_FIFO)]
        assert asked[9:] == [("second", True), ("second", False), ("mode", bk.WINDOWED)]
        assert game.forced == bk.CURSOR_AUTO                   # every shape was forced in turn, then auto again
    finally:
        game.close()


def _scenes(game):
    yield
    for i in range(3):
        game.handle(bk.Event(bk.DROPFILE, path=f"/tmp/some folder/picture {i}.png", index=i, window=1))
    _tap(game, bk.K_c, bk.K_c, bk.K_c)
    _motion(game, _centre(game, game.cells[4][1]))
    yield
    game.fit_window((demo.W * 2, demo.H * 2), 2.0)
    game.set_info(_info(scale=2.0, surface_size=(demo.W * 2, demo.H * 2)))
    game.ui.focus(game.list)
    yield


def test_window_demo_draws_the_same_on_the_gpu(game):
    if not (gpu.HAS_GPU and gpu.is_available()):
        pytest.skip("no GPU is available here")
    for i, _ in enumerate(_scenes(game)):
        size = game.ui.viewport
        surface, canvas = bk.Surface(size), gpu.Canvas(size)
        game.draw(surface)
        game.draw(canvas)
        a, b = surface.to_bytes(), canvas.to_bytes()
        worst = max(abs(x - y) for x, y in zip(a, b))
        assert len(a) == len(b) and worst <= 2, f"scene {i}: a channel differs by {worst}"
    game.second_id = 2
    game.handle_second(bk.Event(bk.MOUSEBUTTONDOWN, button=1, pos=(10, 20), window=2))
    for size, scale in (((demo.SECOND_W, demo.SECOND_H), 1.0), ((demo.SECOND_W * 2, demo.SECOND_H * 2), 2.0)):
        surface, canvas = bk.Surface(size), gpu.Canvas(size)
        game.draw_second(surface, scale)
        game.draw_second(canvas, scale)
        a, b = surface.to_bytes(), canvas.to_bytes()
        assert max(abs(x - y) for x, y in zip(a, b)) <= 2
        assert game.second_size == size


def test_tour_waits_for_the_window_to_report_a_mode_change():
    """Mode changes can take a while (a fullscreen animation): the next step waits for the reported mode, and goes on
    with a note if it never comes. The exclusive step can be left out."""
    game = demo.Game(tour=True, tour_frames=2, exclusive=False)
    try:
        game.set_info(_info())
        assert [n for n, _ in game.tour[:3]] == ["borderless", "maximized", "windowed"]
        for _ in range(2):
            game.step(1 / 60)
        assert game.take_requests() == [("mode", bk.BORDERLESS)]
        for _ in range(40):                                   # the window is still windowed: nothing new is asked
            game.step(1 / 60)
        assert game.take_requests() == [] and game.tour_at == 1
        game.set_info(_info(mode=bk.BORDERLESS))
        game.handle(bk.Event(bk.VIDEORESIZE, size=(1920, 1080), window_size=(1920, 1080), scale=1.0))
        settle = round(demo.TOUR_SETTLE * 60)
        for _ in range(settle - 2):                           # reported, but still resizing: it waits on
            game.step(1 / 60)
        assert game.take_requests() == []
        for _ in range(8):                                    # settled, plus the step's own frames
            game.step(1 / 60)
        assert game.take_requests() == [("mode", bk.MAXIMIZED)]
        game.set_info(_info(mode=bk.MAXIMIZED, changing=True))  # reported, but the library is still changing it
        for _ in range(round(demo.TOUR_SETTLE * 60) + 8):
            game.step(1 / 60)
        assert game.take_requests() == [] and game.tour_at == 2
        game.set_info(_info())                                # back to windowed: never reported, asked only once
        for _ in range(round(demo.TOUR_WAIT * 60) + 2):       # the tour goes on with a note
            game.step(1 / 60)
        assert game.take_requests()[0] == ("mode", bk.WINDOWED) and game.running
    finally:
        game.close()
    # Time, not frames: at thousands of frames a second the wait lasts just as long.
    game = demo.Game(tour=True, tour_frames=2, exclusive=False)
    try:
        game.set_info(_info())
        for _ in range(2):
            game.step(1 / 2000)
        assert game.take_requests() == [("mode", bk.BORDERLESS)]
        for _ in range(3000):                                  # 1.5 s at 2000 fps: not reported, not yet asked again
            game.step(1 / 2000)
        assert game.take_requests() == [] and game.tour_at == 1
    finally:
        game.close()


RUNS = [[], ["--poll"], ["--gpu"], ["--gpu", "--poll"]]


@pytest.mark.skipif(not os.environ.get("DISPLAY") and sys.platform != "darwin", reason="needs a display")
@pytest.mark.parametrize("extra", RUNS, ids=lambda v: " ".join(v) or "run")
def test_tour_through_a_real_window(extra):
    if "--gpu" in extra and not (gpu.HAS_WINDOW and gpu.is_available()):
        pytest.skip("libbrightkiln has no GPU window support")
    # On macOS exclusive fullscreen would switch the real screen's resolution: the tests leave it out there.
    skip = ["--no-exclusive"] if sys.platform == "darwin" else []
    r = subprocess.run([sys.executable, os.path.join(PYTHON_DIR, "window_demo.py"), "--tour", "--tour-frames", "6",
                        "--log-stalls", *skip, *extra], capture_output=True, text=True, timeout=300)
    if r.returncode != 0 and "could not open" in r.stderr and not REQUIRE:
        pytest.skip(f"no window available here: {r.stderr.strip().splitlines()[-1]}")
    out = r.stdout
    assert r.returncode == 0 and "Traceback" not in r.stderr, r.stderr
    for step in ("borderless", "maximized", "windowed", "follow off", "follow on", "vsync 3", "second window",
                 "cursor 14", "second window closed", *(() if skip else ("exclusive",))):
        assert f"tour: {step}\n" in out, out
    # The window reported each change (xvfb has no window manager to maximize a window).
    for step in ("borderless", "follow off", "follow on", *(("maximized",) if sys.platform == "darwin" else ())):
        assert f"tour: {step} reached after " in out, out
    assert "second window opened (id " in out and "second window closed\n" in out, out
    assert "tour done" in out and "main loop finished" in out and "window closed" in out, out
    assert "mode: windowed, follow: on, drops: 0, cursor: auto" in out, out
    assert ("vsync: a software window has no vsync control" in out) == ("--gpu" not in extra), out
