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


def test_window_modes_and_monitors():
    s = bk.display.set_mode((160, 90), "kilnmodes")
    assert bk.display.get_window_mode() == bk.WINDOWED
    mons = bk.display.get_monitors()
    assert all(isinstance(m, bk.Monitor) and m.size[0] > 0 and m.scale > 0 for m in mons)
    cur = bk.display.get_current_monitor()
    assert cur is None or 0 <= cur < len(mons)
    modes = bk.display.list_modes()
    assert all(isinstance(m, bk.VideoMode) for m in modes)
    areas = [m.size[0] * m.size[1] for m in modes]
    assert areas == sorted(areas, reverse=True)
    assert bk.display.list_modes(len(mons)) == []  # no such monitor
    with pytest.raises(ValueError):
        bk.display.set_window_mode(4)
    with pytest.raises(TypeError):
        bk.display.set_window_mode(True)
    with pytest.raises(ValueError):
        bk.display.set_window_mode(bk.EXCLUSIVE)  # needs a video mode
    with pytest.raises(ValueError):
        bk.display.set_window_mode(bk.EXCLUSIVE, video_mode=bk.VideoMode((12345, 3), 32, 1000))
    with pytest.raises(TypeError):
        bk.display.set_window_mode(bk.EXCLUSIVE, video_mode=(640, 480))
    with pytest.raises(ValueError):
        bk.display.set_window_mode(bk.BORDERLESS, monitor=len(mons))
    if mons:
        bk.display.set_window_mode(bk.BORDERLESS, monitor=0)
        for _ in range(5):
            bk.event.get(); bk.display.flip(); time.sleep(0.02)
        bk.display.set_window_mode(bk.MAXIMIZED)
        bk.display.set_window_mode(bk.WINDOWED)
    s.fill((1, 2, 3))
    bk.display.flip()
    bk.display.quit()
    with pytest.raises(ValueError):
        bk.display.set_mode((10, 10), window_mode=bk.EXCLUSIVE)
    with pytest.raises(ValueError):
        bk.display.set_mode((10, 10), window_mode=7)
    s = bk.display.set_mode((100, 60), "kilnborderless", window_mode=bk.BORDERLESS)
    bk.display.flip()
    bk.display.quit()


def _wid(caption):
    return subprocess.check_output(["xdotool", "search", "--name", f"^{caption}$"]).split()[0].decode()


def test_two_windows_each_get_their_own_events_and_state():
    from screen_helpers import request_close

    main = bk.display.set_mode((200, 100), "kilnmain")
    tool = bk.Window((160, 90), "kilntool", follow=True)
    assert tool.id > bk.display.id >= 1
    assert tool.surface.get_size() == (160, 90) and tool.get_surface() is tool.surface
    assert tool.get_follow() is True and bk.display.get_follow() is False
    main.fill((40, 0, 0)); tool.surface.fill((0, 40, 0))
    for _ in range(3):
        bk.display.flip(); tool.flip(); bk.event.get(); tool.events(); time.sleep(0.05)
    wid = _wid("kilntool")

    def collect(seconds):
        # Poll only the main window: the tool window's events must wait in the tool window's own queue.
        end = time.time() + seconds
        while time.time() < end:
            for e in bk.event.get():
                assert e.window in (None, bk.display.id), e  # None: a timer's event
            bk.display.flip(); tool.flip()
            time.sleep(0.02)
        return tool.events()

    got = space_press_events(wid, collect)
    mine = [e for e in got if e.window is not None]
    assert mine and all(e.window == tool.id for e in mine), got
    assert any(e.type == bk.KEYDOWN and e.key == bk.K_SPACE for e in mine), got
    assert any(e.type == bk.MOUSEMOTION and e.pos == (100, 50) for e in mine), got
    assert tool.get_mouse_pos() == (100, 50)  # each window has its own pointer state
    assert tool.get_mouse_buttons() == (False, False, False) and not tool.is_key_down(bk.K_SPACE)
    assert isinstance(tool.get_pressed_keys(), frozenset) and isinstance(tool.mouse_in_window(), bool)
    assert bk.display.get_mouse_pos() != (100, 50) or bk.display.mouse_in_window() is False

    # The tool window's close button: a QUIT for that window only.
    request_close(wid)
    quits, end = [], time.time() + 5
    while time.time() < end and not quits:
        assert not any(e.type == bk.QUIT for e in bk.event.get()), "the main window was not closed"
        quits = [e for e in tool.events() if e.type == bk.QUIT]
        time.sleep(0.02)
    assert quits and quits[0].window == tool.id
    surf, tool_id = tool.surface, tool.id
    tool.close()
    assert tool.id == 0
    with pytest.raises(ValueError):
        surf.fill((1, 1, 1))
    with pytest.raises(RuntimeError):
        tool.flip()
    tool.close()  # twice is fine

    # The main window carries on; ids are never reused.
    bk.event.get(); bk.display.flip()
    with bk.Window((50, 40), "kilnthird") as third:
        assert third.id > tool_id
    assert bk.key.get_pressed() is not None  # the key functions talk to the main window
    bk.display.quit()


def test_the_key_functions_talk_to_the_oldest_window_without_display():
    with bk.Window((40, 30), "kilnonly") as w:
        assert bk.key.get_pressed() == w.get_pressed_keys()
        assert bk.mouse.get_pos() == w.get_mouse_pos()
    with pytest.raises(RuntimeError):
        bk.key.get_pressed()


def test_gpu_windows_share_a_context_unless_given_one():
    gpu = bk.gpu
    if not (gpu.HAS_GPU and gpu.HAS_WINDOW and gpu.is_available()):
        pytest.skip("no GPU windows")
    with gpu.Window((80, 60), "kilngpuone") as a, gpu.Window((80, 60), "kilngputwo") as b:
        assert b.id > a.id >= 1
        img = a.image(bk.Surface((4, 4)))
        b.canvas.blit(img, (1, 1))  # shared context: an image made for one window draws in the other
        b.flip(); a.flip()
        for _ in range(5):
            assert all(e.window == a.id for e in a.events() if e.window is not None)
            assert all(e.window == b.id for e in b.events() if e.window is not None)
        own = gpu.Context()
        with gpu.Window((80, 60), "kilngputhree", context=own) as c:
            with pytest.raises(bk.BrightkilnError):
                c.canvas.blit(img, (1, 1))  # another device
            c.canvas.blit(own.image(bk.Surface((4, 4))), (1, 1))
            c.flip()
        with pytest.raises(TypeError):
            gpu.Window((8, 8), context=5)
        with bk.Window((40, 30), "kilnmixed") as soft:  # software and GPU windows together, one numbering
            assert soft.id > b.id
            soft.flip(); soft.events()
