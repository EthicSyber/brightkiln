#!/usr/bin/env python3
"""A hand check of brightkiln 0.31's windows on a real screen, before a release.

Run from the repo root after `cargo build --release --features gpu` (Python loads target/release):

    python3 scripts/mac_check_5b2.py                 # everything
    python3 scripts/mac_check_5b2.py --no-exclusive  # the tour without exclusive fullscreen (no resolution switch)
    python3 scripts/mac_check_5b2.py --tour-only     # or --modes-only, or --macos-only (part 3 alone)

Part 1 runs demos/windows/window_demo.py --tour in both loops (run, poll) and both window kinds (software, GPU).
Part 2 asks for window-mode changes faster than the window carries them out (borderless, maximized, windowed 0, 1
and 6 frames apart, and seeded random bursts of 10) in the same four combinations; each must end in the mode asked
for last with nothing still changing. Part 3 checks borderless as macOS does it (instant fullscreen on the current
desktop): a window closed while borderless, then another made borderless at once (and the same with exclusive
fullscreen unless --no-exclusive); two borderless windows leaving in the order they entered (the dock and menu bar
must come back); and, with two monitors, borderless on the other one. Prints PASS or FAIL per case and exits 1 if
any failed; if nothing moves on for HANG_LIMIT seconds it prints HANG with the case and exits 3.
"""

import os
import random
import subprocess
import sys
import threading
import time
from collections import deque

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
sys.path.insert(0, os.path.join(ROOT, "python"))

import brightkiln as bk  # noqa: E402
from brightkiln import gpu  # noqa: E402

LOOPS = ["run", "poll"]
KINDS = ["software", "gpu"]
TOUR_TIMEOUT = 300.0  # seconds for one whole tour
SETTLE_LIMIT = 30.0  # seconds for one mode-change case to settle
START_FRAME = 10  # let the window appear before the first change
NAMES = {bk.WINDOWED: "windowed", bk.BORDERLESS: "borderless", bk.MAXIMIZED: "maximized", bk.EXCLUSIVE: "exclusive"}
HANG_LIMIT = 90.0  # seconds with no frame anywhere before the check calls it a hang

results = []
# Whether a run() loop has ended in this process: on macOS, exclusive fullscreen in a polling loop after that is a
# known limit of winit 0.29 (README, Known limits), so those cases are skipped then.
ran_run = [False]
TRACE_ROWS = 60
watch = {"beat": time.monotonic(), "case": "start"}


def beat(case=None):
    """Note progress (and the case running) for the hang watchdog."""
    watch["beat"] = time.monotonic()
    if case is not None:
        watch["case"] = case


def watchdog():
    while True:
        time.sleep(5)
        if time.monotonic() - watch["beat"] > HANG_LIMIT:
            print(f"HANG  {watch['case']}: no frame for {HANG_LIMIT:.0f} s", flush=True)
            os._exit(3)


# A per-frame trace of the windows of the case running, from the last mode change asked for: printed on a FAIL.
trace = {"wins": [], "t0": time.monotonic(), "rows": deque(maxlen=TRACE_ROWS)}


def trace_windows(wins):
    """Trace these windows from now on (a new case)."""
    trace["wins"] = list(wins)
    trace["rows"].clear()


def look(w):
    """(id, mode, changing, logical window size) of an open window, or None."""
    try:
        if not w.id:
            return None
        return (w.id, w.get_window_mode(), w.is_mode_changing(), tuple(w.get_window_size()))
    except Exception:  # noqa: BLE001 - a closed window
        return None


def ask(w, mode, monitor=None, video=None):
    """set_window_mode, starting a new trace."""
    trace["rows"].clear()
    trace["t0"] = time.monotonic()
    if w not in trace["wins"]:
        trace["wins"].append(w)
    trace["rows"].append([0.0, f"asked {mode_name(mode)} for window {w.id}", 1])
    w.set_window_mode(mode, monitor, video)


def trace_frame():
    """Note every traced window's state this frame (repeats of the same state are counted, not listed)."""
    t = time.monotonic() - trace["t0"]
    for w in trace["wins"]:
        st = look(w)
        if st is None:
            continue
        i, m, ch, size = st
        row = f"window {i}: {mode_name(m)}, {'changing' if ch else 'settled'}, {size[0]} x {size[1]}"
        rows = trace["rows"]
        if rows and rows[-1][1] == row:
            rows[-1][2] += 1
        else:
            rows.append([t, row, 1])


def report(name, ok, note=""):
    results.append((name, ok))
    print(f"{'PASS' if ok else 'FAIL'}  {name}{('  ' + note) if note else ''}", flush=True)
    if not ok:
        for w in trace["wins"]:
            st = look(w)
            if st is not None:
                print(f"      ended: window {st[0]} {mode_name(st[1])}, {'changing' if st[2] else 'settled'}, "
                      f"{st[3][0]} x {st[3][1]}", flush=True)
        print("      trace of the last change (seconds since asked, state, frames):", flush=True)
        for t, row, n in trace["rows"]:
            print(f"      {t:7.2f}  {row}{f'  x{n}' if n > 1 else ''}", flush=True)


def gpu_ok():
    return gpu.HAS_WINDOW and gpu.is_available()


# ---- part 1: the window demo's tour


def tour(loop, kind, exclusive):
    name = f"tour {loop} {kind}"
    if kind == "gpu" and not gpu_ok():
        print(f"skip  {name}: no GPU window support", flush=True)
        return
    args = [sys.executable, os.path.join(ROOT, "demos", "windows", "window_demo.py"), "--tour", "--log-stalls"]
    args += (["--poll"] if loop == "poll" else []) + (["--gpu"] if kind == "gpu" else [])
    args += [] if exclusive else ["--no-exclusive"]
    print(f"....  {name} (about a minute; leave the windows alone)", flush=True)
    watch["case"], watch["beat"] = name, time.monotonic() + TOUR_TIMEOUT  # the watchdog waits out the whole tour
    t0 = time.monotonic()
    try:
        r = subprocess.run(args, capture_output=True, text=True, timeout=TOUR_TIMEOUT, cwd=ROOT)
    except subprocess.TimeoutExpired:
        report(name, False, f"no end after {TOUR_TIMEOUT:g} s")
        return
    out, missing = r.stdout, []
    steps = ["borderless", "maximized", "windowed", "follow off", "follow on", "vsync 3", "second window",
             "cursor 14", "second window closed"] + (["exclusive"] if exclusive else [])
    missing += [f"tour: {s}" for s in steps if f"tour: {s}\n" not in out]
    # Each change must be reported (an exclusive one only noted: some systems report it late). A window manager is
    # needed to maximize, so maximized is required only on macOS.
    reached = ["borderless", "follow off", "follow on"] + (["maximized"] if sys.platform == "darwin" else [])
    missing += [f"{s} reached" for s in reached if f"tour: {s} reached after " not in out]
    for line in ("tour done", "main loop finished", "window closed", "second window opened (id ",
                 "mode: windowed, follow: on, drops: 0, cursor: auto"):
        if line not in out:
            missing.append(line)
    ok = r.returncode == 0 and "Traceback" not in r.stderr and not missing
    notes = [ln.strip() for ln in out.splitlines() if "not reported after" in ln or "stall" in ln.lower()]
    note = f"{time.monotonic() - t0:.0f} s"
    if missing:
        note += "; missing: " + ", ".join(missing)
    if r.returncode != 0 or "Traceback" in r.stderr:
        note += f"; exit {r.returncode}: {r.stderr.strip().splitlines()[-1] if r.stderr.strip() else ''}"
    report(name, ok, note)
    for n in notes:
        print(f"      note: {n}", flush=True)


# ---- part 2: fast mode changes


def open_window(kind, caption):
    if kind == "software":
        return bk.Window((480, 320), caption, follow=True)
    return gpu.Window((480, 320), caption, follow=True)


def paint(target):
    """Fill a Surface or clear a gpu.Canvas."""
    if isinstance(target, bk.Surface):
        target.fill((20, 24, 32))
    else:
        target.clear((20, 24, 32))


def schedule(gaps, modes):
    """[(frame, mode)] from the gaps (in frames) between the requests."""
    out, frame = [], START_FRAME
    for gap, mode in zip([0] + list(gaps), modes):
        frame += gap
        out.append((frame, mode))
    return out


def cases():
    seq = [bk.BORDERLESS, bk.MAXIMIZED, bk.WINDOWED]
    out = [(f"{g} frames apart", schedule([g, g], seq)) for g in (0, 1, 6)]
    # Without a window manager (as under xvfb) a window cannot be maximized, so the bursts leave it out off macOS.
    pool = seq if sys.platform == "darwin" else [bk.BORDERLESS, bk.WINDOWED]
    rng = random.Random(5)
    for n in range(3):
        modes = [rng.choice(pool) for _ in range(10)]
        out.append((f"burst {n + 1} (seed 5)", schedule([rng.randint(0, 6) for _ in range(9)], modes)))
    return out


def one_case(loop, kind, label, plan):
    name = f"modes {loop} {kind}: {label}"
    win = open_window(kind, f"bk-check-{loop}-{kind}")
    trace_windows([win])
    state = {"frame": 0, "next": 0, "end": None}
    want = plan[-1][1]

    beat(name)

    def tick():
        """One frame; False when the case is over."""
        beat()
        trace_frame()
        state["frame"] += 1
        while state["next"] < len(plan) and plan[state["next"]][0] <= state["frame"]:
            ask(win, plan[state["next"]][1])
            state["next"] += 1
            if state["next"] == len(plan):
                state["end"] = time.monotonic() + SETTLE_LIMIT
        if state["end"] is None:
            return True
        return win.is_mode_changing() and time.monotonic() < state["end"]

    t0 = time.monotonic()
    try:
        if not win.get_monitors():
            print(f"skip  {name}: no monitor reported", flush=True)
            return
        if loop == "run":
            ran_run[0] = True
            win.run(lambda target: (paint(target), tick())[1], fps=60)
        else:
            while True:
                win.events()
                paint(win.surface if kind == "software" else win.canvas)
                win.flip()
                if not tick():
                    break
                time.sleep(1 / 60)
        got, changing = win.get_window_mode(), win.is_mode_changing()
        ok = got == want and not changing
        report(name, ok, f"asked {NAMES[want]}, got {NAMES.get(got, got)}{', still changing' if changing else ''}, "
               f"{time.monotonic() - t0:.1f} s")
    except Exception as e:  # noqa: BLE001 - a hand check reports everything
        report(name, False, f"{type(e).__name__}: {e}")
    finally:
        win.close()


# ---- part 3: borderless as macOS does it, and the app-wide hold for system fullscreen


def target_of(w):
    return w.surface if isinstance(w, bk.Window) else w.canvas


def pump(wins, loop, step, limit=SETTLE_LIMIT):
    """Draw `wins` (the first one runs the loop) until step(frame) returns False (then True) or `limit` seconds
    pass (then False)."""
    end, st = time.monotonic() + limit, {"frame": 0, "ok": False}

    def tick():
        beat()
        trace_frame()
        st["frame"] += 1
        if not step(st["frame"]):
            st["ok"] = True
            return False
        return time.monotonic() < end

    if loop == "run":
        for w in wins[1:]:
            w.set_on_frame(lambda t: (paint(t), True)[1])
        ran_run[0] = True
        wins[0].run(lambda t: (paint(t), tick())[1], fps=60)
        for w in wins[1:]:
            w.set_on_frame(None)
    else:
        while True:
            for w in wins:
                w.events()
                paint(target_of(w))
                w.flip()
            if not tick():
                break
            time.sleep(1 / 60)
    return st["ok"]


def settle(wins, loop):
    """Draw until no window has a mode change under way; False if that takes longer than SETTLE_LIMIT."""
    return pump(wins, loop, lambda f: f < 3 or any(w.is_mode_changing() for w in wins))


def own_mode(w):
    """The window's monitor's own size at its highest refresh rate, as a VideoMode, or None."""
    mons = w.get_monitors()
    if not mons:
        return None
    cur = w.get_current_monitor()
    mon = mons[cur if cur is not None else 0]
    modes = w.list_modes(cur)
    return next((m for m in modes if m.size == mon.size), modes[0] if modes else None)


def mode_name(m):
    return NAMES.get(m, m)


def close_then(loop, kind, mode):
    """A window closed while its change into `mode` is still under way, then a new one asked for `mode` at once
    (the case that hung macOS before 0.31 piece 5b2c)."""
    name = f"macos {loop} {kind}: close while {mode_name(mode)}, then {mode_name(mode)} at once"
    beat(name)
    if loop == "poll" and mode == bk.EXCLUSIVE and ran_run[0]:
        print(f"skip  {name}: a run() loop has ended in this process (known limit; --macos-only runs it first)",
              flush=True)
        return
    t0, wins = time.monotonic(), []
    try:
        a = open_window(kind, f"bk-check-a-{loop}-{kind}")
        wins.append(a)
        trace_windows([a])
        video = own_mode(a) if mode == bk.EXCLUSIVE else None
        if mode == bk.EXCLUSIVE and video is None:
            print(f"skip  {name}: no video modes", flush=True)
            return
        pump([a], loop, lambda f: (f != 5 or ask(a, mode, None, video) or True) and f < 12)
        a.close()
        b = open_window(kind, f"bk-check-b-{loop}-{kind}")
        wins.append(b)
        trace_windows([b])
        ask(b, mode, None, video)
        ok = settle([b], loop)
        got = b.get_window_mode()
        ask(b, bk.WINDOWED)
        back = settle([b], loop) and b.get_window_mode() == bk.WINDOWED
        report(name, ok and got == mode and back,
               f"got {mode_name(got)}, back to windowed: {'yes' if back else 'no'}, {time.monotonic() - t0:.1f} s")
    except Exception as e:  # noqa: BLE001 - a hand check reports everything
        report(name, False, f"{type(e).__name__}: {e}")
    finally:
        for w in wins:
            w.close()


def two_borderless(loop, kind):
    """Two borderless windows; the first one leaves first, so brightkiln re-stacks the second."""
    name = f"macos {loop} {kind}: two borderless windows, the first leaving first"
    beat(name)
    wins = []
    try:
        a = open_window(kind, f"bk-check-a-{loop}-{kind}")
        b = open_window(kind, f"bk-check-b-{loop}-{kind}")
        wins += [a, b]
        trace_windows(wins)
        steps = []
        for w, m in [(a, bk.BORDERLESS), (b, bk.BORDERLESS), (a, bk.WINDOWED)]:
            ask(w, m)
            steps.append(settle(wins, loop))
        mid = (a.get_window_mode(), b.get_window_mode())
        ask(b, bk.WINDOWED)
        steps.append(settle(wins, loop))
        end = (a.get_window_mode(), b.get_window_mode())
        ok = all(steps) and mid == (bk.WINDOWED, bk.BORDERLESS) and end == (bk.WINDOWED, bk.WINDOWED)
        report(name, ok, f"after the first left: {mode_name(mid[0])}/{mode_name(mid[1])}, "
               f"at the end: {mode_name(end[0])}/{mode_name(end[1])}")
        print("      look: the dock and menu bar should be back now (they stay hidden if the re-stacking failed)",
              flush=True)
        pump(wins, loop, lambda f: f < 120)
    except Exception as e:  # noqa: BLE001
        report(name, False, f"{type(e).__name__}: {e}")
    finally:
        for w in wins:
            w.close()


def other_monitor(loop, kind):
    """Borderless on a monitor the window is not on: the window moves there first."""
    name = f"macos {loop} {kind}: borderless on the other monitor"
    beat(name)
    w = open_window(kind, f"bk-check-{loop}-{kind}")
    try:
        mons, cur = w.get_monitors(), w.get_current_monitor()
        if len(mons) < 2:
            print(f"skip  {name}: one monitor", flush=True)
            return
        other = 1 if cur in (None, 0) else 0
        trace_windows([w])
        ask(w, bk.BORDERLESS, other)
        ok = settle([w], loop)
        got, on = w.get_window_mode(), w.get_current_monitor()
        ask(w, bk.WINDOWED)
        back = settle([w], loop) and w.get_window_mode() == bk.WINDOWED
        report(name, ok and got == bk.BORDERLESS and on == other and back,
               f"asked monitor {other}, got {mode_name(got)} on monitor {on}, back to windowed: "
               f"{'yes' if back else 'no'}")
    except Exception as e:  # noqa: BLE001
        report(name, False, f"{type(e).__name__}: {e}")
    finally:
        w.close()


def part3(exclusive):
    for loop in ("poll", "run"):  # polling first: see ran_run
        for kind in KINDS:
            if kind == "gpu" and not gpu_ok():
                print(f"skip  macos {loop} gpu: no GPU window support", flush=True)
                continue
            close_then(loop, kind, bk.BORDERLESS)
            if exclusive:
                close_then(loop, kind, bk.EXCLUSIVE)
    for kind in KINDS:
        if kind == "gpu" and not gpu_ok():
            continue
        two_borderless("poll", kind)
        other_monitor("poll", kind)
    two_borderless("run", "software")


def main(argv):
    threading.Thread(target=watchdog, daemon=True).start()
    exclusive = "--no-exclusive" not in argv
    if "--macos-only" in argv:
        print("== part 3: borderless as macOS does it", flush=True)
        part3(exclusive)
        argv = argv + ["--tour-only", "--modes-only"]
    if "--modes-only" not in argv:
        print("== part 1: window_demo.py --tour" + ("" if exclusive else " --no-exclusive"), flush=True)
        if exclusive:
            print("   (exclusive fullscreen briefly switches the screen's resolution)", flush=True)
        for loop in LOOPS:
            for kind in KINDS:
                tour(loop, kind, exclusive)
    if "--tour-only" not in argv:
        print("== part 2: fast mode changes", flush=True)
        for loop in LOOPS:
            for kind in KINDS:
                if kind == "gpu" and not gpu_ok():
                    print(f"skip  modes {loop} gpu: no GPU window support", flush=True)
                    continue
                for label, plan in cases():
                    one_case(loop, kind, label, plan)
        print("== part 3: borderless as macOS does it", flush=True)
        part3(exclusive)
    failed = [n for n, ok in results if not ok]
    print(f"\n{len(results) - len(failed)} passed, {len(failed)} failed", flush=True)
    for n in failed:
        print(f"  FAIL {n}", flush=True)
    return 1 if failed or not results else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
