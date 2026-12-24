"""The bouncing ball of bounce.py (a software window) and bounce_gpu.py (a GPU window)."""
import math

import brightkiln as bk
import demo_common as demo
from demo_common import H, W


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


def play(golden, target):
    """The bouncing ball's run without a window: 240 frames at 60 a second, the arrows, a click and a resize on the way.
    `target()` gives what to draw on, and the Surface to save after drawing (a Surface is its own)."""
    font = bk.Font.builtin()
    ball, stats = Ball(), demo.Stats(False)
    events = {30: bk.Event(bk.KEYDOWN, key=bk.K_LEFT), 60: bk.Event(bk.KEYDOWN, key=bk.K_UP),
              100: bk.Event(bk.MOUSEBUTTONDOWN, button=1, pos=(120, 90)), 150: bk.Event(bk.VIDEORESIZE, size=(1024, 768)),
              200: bk.Event(bk.KEYDOWN, key=bk.K_ESCAPE)}
    for i in range(1, 241):
        if i in events:
            go_on = handle(events[i], ball, stats)
            golden.log(f"frame {i}: event {events[i].type}, goes on {'yes' if go_on else 'no'}")
        ball.step(1 / 60)
        if i % 60 == 0:
            canvas, read = target()
            ball.draw(canvas, i / 60)
            font.draw(canvas, f"window {stats.size[0]}x{stats.size[1]}   resizes {stats.resizes}", (12, 10), 22, (255, 255, 255))
            golden.shot(f"frame-{i:03}", read())
            golden.log(f"frame {i}: at {ball.x:.3f}, {ball.y:.3f} moving {ball.vx:.3f}, {ball.vy:.3f}")
