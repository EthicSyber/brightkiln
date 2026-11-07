#!/usr/bin/env python3
"""A hand check of brightkiln 0.31's windows on a real screen, before a release.

Run from the repo root after `cargo build --release --features gpu` (Python loads target/release):

    python3 scripts/mac_check_5b2.py                 # everything
    python3 scripts/mac_check_5b2.py --no-exclusive  # the tour without exclusive fullscreen (no resolution switch)
    python3 scripts/mac_check_5b2.py --tour-only     # or --modes-only

Part 1 runs python/window_demo.py --tour in both loops (run, poll) and both window kinds (software, GPU).
Part 2 asks for window-mode changes faster than the window carries them out (borderless, maximized, windowed 0, 1
and 6 frames apart, and seeded random bursts of 10) in the same four combinations; each must end in the mode asked
for last with nothing still changing. Prints PASS or FAIL per case and exits 1 if any failed.
"""

import os
import random
import subprocess
import sys
import time

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
sys.path.insert(0, os.path.join(ROOT, "python"))

import brightkiln as bk  # noqa: E402
from brightkiln import gpu  # noqa: E402

LOOPS = ["run", "poll"]
KINDS = ["software", "gpu"]
TOUR_TIMEOUT = 300.0  # seconds for one whole tour
SETTLE_LIMIT = 30.0  # seconds for one mode-change case to settle
START_FRAME = 10  # let the window appear before the first change
NAMES = {bk.WINDOWED: "windowed", bk.BORDERLESS: "borderless", bk.MAXIMIZED: "maximized"}

results = []


def report(name, ok, note=""):
    results.append((name, ok))
    print(f"{'PASS' if ok else 'FAIL'}  {name}{('  ' + note) if note else ''}", flush=True)


def gpu_ok():
    return gpu.HAS_WINDOW and gpu.is_available()


# ---- part 1: the window demo's tour


def tour(loop, kind, exclusive):
    name = f"tour {loop} {kind}"
    if kind == "gpu" and not gpu_ok():
        print(f"skip  {name}: no GPU window support", flush=True)
        return
    args = [sys.executable, os.path.join(ROOT, "python", "window_demo.py"), "--tour", "--log-stalls"]
    args += (["--poll"] if loop == "poll" else []) + (["--gpu"] if kind == "gpu" else [])
    args += [] if exclusive else ["--no-exclusive"]
    print(f"....  {name} (about a minute; leave the windows alone)", flush=True)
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
    state = {"frame": 0, "next": 0, "end": None}
    want = plan[-1][1]

    def tick():
        """One frame; False when the case is over."""
        state["frame"] += 1
        while state["next"] < len(plan) and plan[state["next"]][0] <= state["frame"]:
            win.set_window_mode(plan[state["next"]][1])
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


def main(argv):
    exclusive = "--no-exclusive" not in argv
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
    failed = [n for n, ok in results if not ok]
    print(f"\n{len(results) - len(failed)} passed, {len(failed)} failed", flush=True)
    for n in failed:
        print(f"  FAIL {n}", flush=True)
    return 1 if failed or not results else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
