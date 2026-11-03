"""Window tests: need an X display (e.g. `xvfb-run -a pytest`) and xdotool for input injection."""
import os, shutil, subprocess, time
import pytest
import brightkiln as bk
from screen_helpers import space_press_events

pytestmark = pytest.mark.skipif(not os.environ.get("DISPLAY") or not shutil.which("xdotool"),
                                reason="needs DISPLAY and xdotool (try xvfb-run)")


def test_open_draw_flip_and_input():
    s = bk.display.set_mode((200, 100), "kilntest")
    s.fill((10, 20, 30)); bk.draw.rect(s, (255, 0, 0), (0, 0, 50, 50))
    for _ in range(3):
        bk.display.flip(); bk.event.get(); time.sleep(0.05)
    assert s.get_at((10, 10)) == (255, 0, 0, 255)
    wid = subprocess.check_output(["xdotool", "search", "--name", "^kilntest$"]).split()[0].decode()

    def collect(seconds):
        out, end = [], time.time() + seconds
        while time.time() < end:
            out += bk.event.get()
            time.sleep(0.02)
        return out

    got = space_press_events(wid, collect)
    assert any(e.type == bk.MOUSEMOTION and e.pos == (100, 50) for e in got), got
    assert any(e.type == bk.KEYDOWN and e.key == bk.K_SPACE for e in got), got
    bk.display.quit()


def test_surface_is_invalidated_when_display_closes():
    s = bk.display.set_mode((32, 32))
    bk.display.quit()
    with pytest.raises(ValueError):
        s.fill((0, 0, 0))
    with pytest.raises(RuntimeError):
        bk.display.flip()


def test_reopening_display_replaces_old_surface():
    a = bk.display.set_mode((16, 16)); b = bk.display.set_mode((24, 24))
    with pytest.raises(ValueError):
        a.fill((1, 1, 1))
    assert b.get_size() == (24, 24)
    bk.display.quit()


def _until(pred, seconds=5.0):
    """Poll events (flipping) until `pred(events)` holds; returns the events."""
    got, end = [], time.time() + seconds
    while time.time() < end and not pred(got):
        got += bk.event.get()
        bk.display.flip()
        time.sleep(0.02)
    return got


def _resized_to(size):
    return lambda evs: any(e.type == bk.VIDEORESIZE and e.size == size for e in evs)


def test_a_following_surface_takes_the_window_size():
    s = bk.display.set_mode((200, 100), "kilnfollow", follow=True, min_size=(50, 40), max_size=(800, 600))
    assert bk.display.get_follow() is True
    assert bk.display.get_scale() == 1.0  # xvfb
    assert s.get_size() == bk.display.get_window_size() == (200, 100)
    wid = subprocess.check_output(["xdotool", "search", "--name", "^kilnfollow$"]).split()[0].decode()
    subprocess.run(["xdotool", "windowsize", wid, "300", "150"], check=True)
    got = _until(_resized_to((300, 150)))
    r = [e for e in got if e.type == bk.VIDEORESIZE][-1]
    assert (r.size, r.window_size, r.scale) == ((300, 150), (300, 150), 1.0)
    assert s.get_size() == (300, 150)  # the same Surface, resized
    s.fill((9, 8, 7))
    bk.display.flip()

    # Fixed again: the window changes, the surface does not (and is scaled; mouse positions follow the surface).
    bk.display.set_follow(False)
    assert bk.display.get_follow() is False
    subprocess.run(["xdotool", "windowsize", wid, "200", "100"], check=True)
    got = _until(_resized_to((200, 100)))
    assert s.get_size() == (300, 150), got

    # Following again: resized at once, and told.
    bk.display.set_follow(True)
    assert s.get_size() == (200, 100)
    assert any(e.type == bk.VIDEORESIZE and e.size == (200, 100) for e in bk.event.get())

    with pytest.raises(ValueError):
        bk.display.set_min_size((900, 10))  # above the maximum
    bk.display.set_max_size(None)
    bk.display.set_min_size((900, 10))
    bk.display.set_min_size(None)
    bk.display.set_resizable(False)
    bk.display.set_resizable(True)
    with pytest.raises(TypeError):
        bk.display.set_follow(1)
    bk.display.quit()


def test_follow_without_high_dpi_uses_logical_pixels():
    s = bk.display.set_mode((120, 80), "kilnlogical", follow=True, high_dpi=False)
    assert s.get_size() == (120, 80)  # the scale factor is 1 under xvfb, so the same as screen pixels
    bk.display.quit()
