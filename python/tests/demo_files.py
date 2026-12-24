"""Where the demos are: demos/<area>/<name>.py, with the Rust and C versions beside it (demos/README.md)."""
import glob
import importlib
import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
DEMOS = os.path.join(ROOT, "demos")


def demo_path(file):
    """The path of ``name.py``, ``name.c``, ``name.rs`` or a file beside them, whichever area it is in."""
    found = glob.glob(os.path.join(DEMOS, "*", file))
    assert len(found) == 1, f"demos/*/{file}: {found}"
    return found[0]


def load_demo(name):
    """The Python demo `name` as a module."""
    folder = os.path.dirname(demo_path(name + ".py"))
    sys.path.insert(0, folder)
    try:
        return importlib.import_module(name)
    finally:
        sys.path.remove(folder)
