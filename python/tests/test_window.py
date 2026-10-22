"""Window tests: need an X display (e.g. `xvfb-run -a pytest`) and xdotool for input injection."""
import os, shutil, subprocess, time
import pytest
import brightkiln as bk

pytestmark = pytest.mark.skipif(not os.environ.get("DISPLAY") or not shutil.which("xdotool"),
                                reason="needs DISPLAY and xdotool (try xvfb-run)")


def test_open_draw_flip_and_input():
    s = bk.display.set_mode((200, 100), "kilntest")
    s.fill((10, 20, 30)); bk.draw.rect(s, (255, 0, 0), (0, 0, 50, 50))
    for _ in range(3):
        bk.display.flip(); bk.event.get(); time.sleep(0.05)
    assert s.get_at((10, 10)) == (255, 0, 0, 255)
    wid = subprocess.check_output(["xdotool", "search", "--name", "^kilntest$"]).split()[0].decode()
    subprocess.run(["xdotool", "windowfocus", "--sync", wid])
    subprocess.run(["xdotool", "mousemove", "--window", wid, "100", "50"])
    subprocess.run(["xdotool", "key", "space"])
    got, t0 = [], time.time()
    while time.time() - t0 < 3 and not any(e.type == bk.KEYDOWN for e in got):
        got += bk.event.get(); time.sleep(0.02)
    assert any(e.type == bk.MOUSEMOTION and e.pos == (100, 50) for e in got)
    assert any(e.type == bk.KEYDOWN and e.key == bk.K_SPACE for e in got)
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
