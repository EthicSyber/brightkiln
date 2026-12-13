"""0.36 1c1: every C object behind the Python classes is a checked handle; closing or dropping one frees it, and
the library's live counts come back to where they were."""
import gc

import brightkiln as bk
from brightkiln import _L, text


def counts():
    return (_L.bk_surface_live_handles(), _L.bk_font_live_handles(), _L.bk_animation_live_handles(),
            _L.bk_timers_live_handles(), _L.bk_font_set_live_handles(), _L.bk_rich_text_live_handles(),
            _L.bk_layout_live_handles(), _L.bk_buffer_live_handles())


def test_objects_free_their_handles():
    gc.collect()
    before = counts()
    s = bk.Surface((8, 4))
    f = bk.Font.builtin()
    a = bk.Animation([1, 2], 0.1)
    t = bk.Scheduler(manual=True)
    fonts = text.FontSet()
    layout = fonts.layout(text.RichText("Hi"))
    png = bk.image.dumps(s)
    assert bk.image.loads(png).get_size() == (8, 4)
    assert counts()[:4] == (before[0] + 1, before[1] + 1, before[2] + 1, before[3] + 1)
    assert counts()[7] == before[7], "buffers are given back at once"
    del s, f, a, t, fonts, layout
    gc.collect()
    assert counts() == before
