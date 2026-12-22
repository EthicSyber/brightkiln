"""The monitor's colour profile (0.36 4b): on X11, what `_ICC_PROFILE` on the root window holds."""
import os
import sys

import pytest

import brightkiln as bk
from brightkiln import imaging

pytestmark = pytest.mark.skipif(not os.environ.get("DISPLAY") and sys.platform != "darwin",
                                reason="needs a display (try xvfb-run)")


@pytest.fixture
def window():
    bk.display.set_mode((64, 48), "kilnprofile")
    yield bk.display
    bk.display.quit()


def test_what_the_system_gives(window):
    n = len(window.get_monitors())
    b = window.get_monitor_profile(0) if n else None
    assert b is None or imaging.profile_header(b)
    with pytest.raises(bk.WindowError) as e:
        window.get_monitor_profile(n + 5)
    assert e.value.kind == "invalid"
    try:
        p = window.get_pixel_profile()
    except bk.WindowError as e:
        assert e.kind == "unsupported"
    else:
        assert p is None or isinstance(p, imaging.Profile)
        if sys.platform == "darwin":
            assert p == imaging.Profile.srgb()


@pytest.mark.skipif(not sys.platform.startswith("linux"), reason="X11's property")
def test_x11s_property(window):
    X = pytest.importorskip("Xlib.X")
    from Xlib import Xatom, display
    x = display.Display()
    root, atom = x.screen().root, x.intern_atom("_ICC_PROFILE")
    old = root.get_full_property(atom, Xatom.CARDINAL)
    icc = imaging.Profile.display_p3().icc
    try:
        root.change_property(atom, Xatom.CARDINAL, 8, icc)
        x.sync()
        assert window.get_monitor_profile(0) == icc
        assert window.get_monitor_profile() == icc
        assert window.get_pixel_profile() == imaging.Profile.display_p3()
        # one brightkiln cannot use, and none
        root.change_property(atom, Xatom.CARDINAL, 8, b"not a profile")
        x.sync()
        with pytest.raises(bk.WindowError) as e:
            window.get_pixel_profile()
        assert e.value.kind == "unsupported"
        root.delete_property(atom)
        x.sync()
        assert window.get_monitor_profile(0) is None and window.get_pixel_profile() is None
    finally:
        if old is not None:
            root.change_property(atom, Xatom.CARDINAL, 8, bytes(old.value))
        else:
            root.delete_property(atom)
        x.sync()
        x.close()
    assert X
