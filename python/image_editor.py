"""image_editor: brightkiln's image editor app from Python, in a window or driven by its demo script (0.34).

    python3 python/image_editor.py [--settings FOLDER] [FILE ...]           # a window
    python3 python/image_editor.py --script OUT_FOLDER [--threads N]        # no window

In a window, the app opens the files given and keeps its settings in --settings (none: nothing is kept). With
--script it runs examples/image_editor.txt with no window, writing the same files as examples/image_editor.rs and
examples/image_editor.c: six screenshots, landscape.bkimage, landscape.png and the settings folder, in OUT_FOLDER.
"""
import argparse
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from brightkiln import editor  # noqa: E402

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
SCRIPT = os.path.join(ROOT, "examples", "image_editor.txt")


def scripted(out, threads=0):
    """Runs the demo script into `out` (no window); returns the `editor.ScriptReport`."""
    with open(SCRIPT, encoding="utf-8") as f:
        text = f.read()
    return editor.run_script(text, out=out, threads=threads, platform="other")


def main(argv=None):
    p = argparse.ArgumentParser(description="brightkiln's image editor")
    p.add_argument("--script", metavar="OUT_FOLDER", help="run the demo script with no window into OUT_FOLDER")
    p.add_argument("--settings", metavar="FOLDER", help="the settings folder (a window)")
    p.add_argument("--threads", type=int, default=0)
    p.add_argument("files", nargs="*")
    a = p.parse_args(argv)
    if a.script:
        r = scripted(a.script, a.threads)
        print(f"image_editor: {r.lines} lines, {r.screenshots} screenshots, quit {'true' if r.quit else 'false'}")
    else:
        editor.run(settings=a.settings, open=a.files, threads=a.threads)


if __name__ == "__main__":
    main()
