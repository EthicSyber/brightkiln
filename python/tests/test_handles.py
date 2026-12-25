"""0.36: every C object behind the Python classes is a checked handle; closing or dropping one frees it, and
the library's live counts come back to where they were."""
import ast
import gc
import os
import subprocess
import sys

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


# One object of every class below outlives the library's modules at exit. Python sets the names of the modules that are
# still held to None, the last imported first, so a module older than brightkiln lets go of its objects after
# brightkiln's `_L` is gone (and before `sys.stderr` is, which would hide what a `__del__` says).
ALIVE_AT_EXIT = """
import sys, types
holder = sys.modules["holder"] = types.ModuleType("holder")
sys.path.insert(0, sys.argv[1])
import brightkiln as bk
from brightkiln import browse, imaging, platform, text, ui

r = imaging.Raster.new(8, 8, imaging.RGBA8)
doc = imaging.Document.new(8, 8)
doc.start_recording()
layer = doc.add_pixels(r)
u = ui.Ui(320, 240)
pipeline = imaging.Pipeline([{"unsharp_mask": {"amount": 0.8}}])
batch = imaging.Batch(pipeline)
batch.set_output("memory")
srgb, p3 = imaging.Profile.builtin("srgb"), imaging.Profile.builtin("display_p3")
folder = sys.argv[2]
keep = [
    bk.Surface((4, 4)), bk.Font.builtin(), bk.Animation([1, 2], 0.1), bk.Scheduler(manual=True), bk.Control(),
    r, imaging.Meta(), imaging.Animation(4, 4), pipeline, batch, batch.run(), srgb, imaging.Transform(srgb, p3),
    doc, doc.take_script(), doc.preview(layer, {"unsharp_mask": {"amount": 0.8}}), imaging.Renderer(), imaging.RenderCache(),
    imaging.View(8, 8), imaging.Tools(), u, text.FontSet(), text.RichText("Hi"), platform.TimeZone.utc(),
    browse.Folder(folder), browse.Infos(), browse.Thumbnailer(), browse.DiskCache(folder + "/cache"),
    browse.FileDialog(u), browse.Browser(u, ui.ROOT),
]
holder.objects = keep
sys.held = [holder] + [m for n, m in sys.modules.items() if n.startswith("brightkiln")]
count = len({type(k) for k in keep})
del keep, r, doc, layer, u, pipeline, batch, srgb, p3
print(count)
"""


def test_objects_alive_at_exit_are_freed_quietly(tmp_path):
    here = os.path.dirname(os.path.abspath(__file__))
    r = subprocess.run([sys.executable, "-c", ALIVE_AT_EXIT, os.path.join(here, ".."), str(tmp_path)],
                       capture_output=True, text=True, timeout=120)
    assert (r.returncode, r.stderr) == (0, "")
    assert int(r.stdout) == 30


def test_no_class_needs_its_module_to_free():
    """A `__del__` (and the `close` it calls) takes the library's call from a default argument, or guards itself:
    at exit the module's `_L` may be gone."""
    folder = os.path.dirname(os.path.abspath(bk.__file__))
    seen, bad = 0, []
    for name in sorted(f for f in os.listdir(folder) if f.endswith(".py")):
        with open(os.path.join(folder, name), encoding="utf-8") as f:
            tree = ast.parse(f.read())
        for c in (n for n in ast.walk(tree) if isinstance(n, ast.ClassDef)):
            methods = {d.name: d for d in c.body if isinstance(d, ast.FunctionDef)}
            if "__del__" not in methods:
                continue
            seen += 1
            names = [ast.dump(n) for n in ast.walk(methods["__del__"])]
            if any(n.startswith("Try(") for n in names) or any("Name(id='_L'" in n and "Is" in n for n in names
                                                               if n.startswith("Compare(")):
                continue
            calls_close = any("attr='close'" in n for n in names)
            for d in [methods["__del__"]] + ([methods["close"]] if calls_close and "close" in methods else []):
                if any(isinstance(n, ast.Name) and n.id == "_L" for b in d.body for n in ast.walk(b)):
                    bad.append(f"{name}: {c.name}.{d.name}")
    assert seen > 30
    assert not bad, bad
