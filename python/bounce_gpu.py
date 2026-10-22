"""GPU bouncing ball with a live frames-per-second counter, using the callback main loop.

    cargo build --release --features gpu
    python3 python/bounce_gpu.py

Arrow keys nudge the ball, a click teleports it, Esc quits. Drag a window edge to resize it: with `run()` the
ball and the counter keep moving while you drag (on macOS a polling loop freezes until you let go).
"""
import math
import os
import sys
import time

sys.path.insert(0, os.path.dirname(__file__))
import brightkiln as bk

FONT = os.path.join(os.path.dirname(__file__), "..", "tests", "assets", "DejaVuSans.ttf")
W, H = 800, 600


def main():
    font = bk.Font(FONT)
    ball = {"x": W / 2, "y": H / 2, "vx": 220.0, "vy": 170.0, "r": 26}
    stats = {"last": time.perf_counter(), "t": time.perf_counter(), "n": 0, "fps": 0.0, "size": (W, H), "resizes": 0}
    trail = []

    def on_event(e):
        if e.type == bk.VIDEORESIZE:
            stats["size"], stats["resizes"] = e.size, stats["resizes"] + 1
        elif e.type == bk.KEYDOWN:
            if e.key == bk.K_ESCAPE:
                return False
            ball["vx"] += {bk.K_LEFT: -90, bk.K_RIGHT: 90}.get(e.key, 0)
            ball["vy"] += {bk.K_UP: -90, bk.K_DOWN: 90}.get(e.key, 0)
        elif e.type == bk.MOUSEBUTTONDOWN:
            ball["x"], ball["y"] = e.pos

    def on_frame(canvas):
        now = time.perf_counter()
        dt, stats["last"] = min(now - stats["last"], 0.05), now
        b = ball
        b["x"] += b["vx"] * dt
        b["y"] += b["vy"] * dt
        if not b["r"] <= b["x"] <= W - b["r"]:
            b["vx"], b["x"] = -b["vx"], min(max(b["x"], b["r"]), W - b["r"])
        if not b["r"] <= b["y"] <= H - b["r"]:
            b["vy"], b["y"] = -b["vy"], min(max(b["y"], b["r"]), H - b["r"])
        trail.append((int(b["x"]), int(b["y"])))
        del trail[:-36]

        stats["n"] += 1
        if now - stats["t"] >= 0.25:
            stats["fps"], stats["n"], stats["t"] = stats["n"] / (now - stats["t"]), 0, now

        canvas.clear((16, 18, 28))
        t = now % 1000
        star = [(int(W / 2 + 150 * math.cos(t * 0.6 + k * 4 * math.pi / 5)), int(H / 2 + 150 * math.sin(t * 0.6 + k * 4 * math.pi / 5))) for k in range(5)]
        bk.draw.polygon(canvas, (70, 120, 200, 90), star)
        for i, p in enumerate(trail):
            bk.draw.circle(canvas, (240, 170, 60, int(i / len(trail) * 120)), p, b["r"] // 2)
        bk.draw.line(canvas, (255, 255, 255, 70), (W // 2, H // 2), (int(b["x"]), int(b["y"])), 3)
        bk.draw.circle(canvas, (240, 170, 60), (int(b["x"]), int(b["y"])), b["r"])
        bk.draw.circle(canvas, (255, 255, 255), (int(b["x"]), int(b["y"])), b["r"] + 4, 1)
        label = f"fps {stats['fps']:.0f}   window {stats['size'][0]}x{stats['size'][1]}   resizes {stats['resizes']}"
        font.draw(canvas, label, (12, 10), 22, (255, 255, 255))

    with bk.gpu.Window((W, H), "brightkiln python gpu bounce") as win:
        print("adapter:", win.adapter)
        win.run(on_frame, on_event)


if __name__ == "__main__":
    main()
