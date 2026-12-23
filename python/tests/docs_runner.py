"""Run one documentation example the way the test suite does.

    python docs_runner.py example.py

The example runs exactly as written, with two differences: loops that would run until you close the window get
a small budget so they end by themselves. A polling loop sees a QUIT event after a few calls to `event.get()`
(or `Window.events()`), and a `run()` loop stops after a few frames. The default sound output is a silent one, so
examples that play sound run on machines without a sound card, and quietly. Everything else is the real library."""
import os
import sys

BUDGET = 6

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import brightkiln as bk  # noqa: E402
from brightkiln import audio, gpu  # noqa: E402


def quit_after_budget(original):
    calls = [0]

    def wrapper(*args, **kwargs):
        events = list(original(*args, **kwargs))
        calls[0] += 1
        if calls[0] >= BUDGET:
            events.append(bk.Event(bk.QUIT))
        return events

    return wrapper


def stop_after_budget(on_frame):
    frames = [0]

    def wrapper(target):
        frames[0] += 1
        result = on_frame(target)
        return False if frames[0] >= BUDGET else result

    return wrapper


bk.event.get = staticmethod(quit_after_budget(bk.event.get))

_window_events = gpu.Window.events


def _events(self):
    self._doc_polls = getattr(self, "_doc_polls", 0) + 1
    events = list(_window_events(self))
    if self._doc_polls >= BUDGET:
        events.append(bk.Event(bk.QUIT))
    return events


gpu.Window.events = _events

_display_run = bk.display.run
bk.display.run = lambda on_frame, *args, **kwargs: _display_run(stop_after_budget(on_frame), *args, **kwargs)

_window_run = gpu.Window.run
gpu.Window.run = lambda self, on_frame, *args, **kwargs: _window_run(self, stop_after_budget(on_frame), *args, **kwargs)

audio.AudioOutput.default = staticmethod(audio.AudioOutput.silent)

path = sys.argv[1]
with open(path, encoding="utf-8") as f:
    source = f.read()
exec(compile(source, path, "exec"), {"__name__": "__main__"})
