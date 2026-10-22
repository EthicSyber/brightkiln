"""Shared pieces of the bouncing-ball demos: bounce.py (software window) and bounce_gpu.py (GPU window).

Both demos have two main loops so you can compare them:
  default   the callback loop, `run()`: the window system calls the demo, so drawing continues while the
            operating system is busy with the window (on macOS, while you hold or drag its edge);
  --poll    the pygame-style polling loop: `events()`, draw, `flip()`. On macOS this freezes while you hold the
            window, because the OS blocks the loop.

Other options: `--frames N` quits after N frames; `--log-stalls` prints any pause between frames longer than
100 ms, so a freeze shows up as numbers instead of just looking like one; `--fps N` sets the callback loop's frame
rate (0 = as fast as the display allows; default 60 for the software window, 0 for the GPU window).
"""
import math
import os
import time

import brightkiln as bk

FONT_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tests", "assets", "DejaVuSans.ttf")
W, H = 800, 600


class Options:
    def __init__(self, argv):
        self.poll = "--poll" in argv
        self.log_stalls = "--log-stalls" in argv
        self.frames = int(argv[argv.index("--frames") + 1]) if "--frames" in argv else None
        self.fps = int(argv[argv.index("--fps") + 1]) if "--fps" in argv else None


class Ball:
    def __init__(self):
        self.x, self.y, self.vx, self.vy, self.r = W / 2, H / 2, 220.0, 170.0, 26
        self.trail = []

    def step(self, dt):
        self.x += self.vx * dt
        self.y += self.vy * dt
        if not self.r <= self.x <= W - self.r:
            self.vx, self.x = -self.vx, min(max(self.x, self.r), W - self.r)
        if not self.r <= self.y <= H - self.r:
            self.vy, self.y = -self.vy, min(max(self.y, self.r), H - self.r)
        self.trail.append((int(self.x), int(self.y)))
        del self.trail[:-36]

    def key(self, key):
        self.vx += {bk.K_LEFT: -90, bk.K_RIGHT: 90}.get(key, 0)
        self.vy += {bk.K_UP: -90, bk.K_DOWN: 90}.get(key, 0)

    def teleport(self, pos):
        self.x, self.y = pos

    def draw(self, target, t):
        """Draw on a software Surface or a gpu.Canvas; the calls are identical."""
        target.fill((16, 18, 28))
        a0, centre = t * 0.6, (W // 2, H // 2)
        star = [(int(centre[0] + 150 * math.cos(a0 + k * 4 * math.pi / 5)), int(centre[1] + 150 * math.sin(a0 + k * 4 * math.pi / 5))) for k in range(5)]
        bk.draw.polygon(target, (70, 120, 200, 90), star)
        for i, p in enumerate(self.trail):
            bk.draw.circle(target, (240, 170, 60, int(i / len(self.trail) * 120)), p, self.r // 2)
        here = (int(self.x), int(self.y))
        bk.draw.line(target, (255, 255, 255, 70), centre, here, 3)
        bk.draw.circle(target, (240, 170, 60), here, self.r)
        bk.draw.circle(target, (255, 255, 255), here, self.r + 4, 1)
        bk.draw.rect(target, (90, 90, 120), (0, 0, W, H), 2)


class Stats:
    """Frame counter, live fps, window size, and (optionally) a log of stalls."""

    def __init__(self, log_stalls):
        self.log = log_stalls
        self.start = self.last = self.fps_t = time.perf_counter()
        self.frames = self.fps_n = self.resizes = 0
        self.fps, self.longest, self.size = 0.0, 0.0, (W, H)

    def tick(self):
        """Call once per frame; returns the (capped) seconds since the previous frame."""
        now = time.perf_counter()
        gap, self.last = now - self.last, now
        if self.frames:
            self.longest = max(self.longest, gap)
            if self.log and gap > 0.1:
                print(f"stall: {gap * 1000:.0f} ms between frame {self.frames} and {self.frames + 1}", flush=True)
        self.frames += 1
        self.fps_n += 1
        if now - self.fps_t >= 0.25:
            self.fps, self.fps_n, self.fps_t = self.fps_n / (now - self.fps_t), 0, now
        return min(gap, 0.05)

    def label(self):
        return f"fps {self.fps:.0f}   window {self.size[0]}x{self.size[1]}   resizes {self.resizes}"

    def summary(self):
        return f"{self.frames} frames in {time.perf_counter() - self.start:.2f}s, longest gap between frames {self.longest * 1000:.0f} ms"


def handle(e, ball, stats):
    """Shared event handling. Returns False to stop the demo."""
    if e.type == bk.QUIT:
        print("close requested (the window's close button)", flush=True)
        return False
    if e.type == bk.VIDEORESIZE:
        stats.size, stats.resizes = e.size, stats.resizes + 1
    elif e.type == bk.KEYDOWN:
        if e.key == bk.K_ESCAPE:
            print("Esc pressed", flush=True)
            return False
        ball.key(e.key)
    elif e.type == bk.MOUSEBUTTONDOWN:
        ball.teleport(e.pos)
    return True
