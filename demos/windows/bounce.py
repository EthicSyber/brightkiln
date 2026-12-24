"""Bouncing ball on the software window.

    python3 demos/windows/bounce.py            # callback loop: keeps drawing while you hold or drag the window (macOS)
    python3 demos/windows/bounce.py --poll     # the polling loop, for comparison: freezes on macOS while you hold the window

Arrow keys nudge the ball, a click teleports it, Esc quits. See demo_common.py for `--frames`, `--log-stalls` and
`--out FOLDER` (no window: pictures and a log).
"""
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]
import brightkiln as bk
import ball as bouncing
import demo_common as demo


def main():
    opts = demo.Options(sys.argv[1:])
    if opts.out:
        golden = demo.Golden(opts.out)
        surface = bk.Surface((demo.W, demo.H))
        bouncing.play(golden, lambda: (surface, lambda: surface))
        golden.close()
        return
    font = bk.Font.builtin()
    bk.display.set_mode((demo.W, demo.H), "brightkiln bounce")
    ball, stats = bouncing.Ball(), demo.Stats(opts.log_stalls)

    def frame(surface):
        ball.step(stats.tick())
        ball.draw(surface, time.perf_counter())
        font.draw(surface, stats.label(), (12, 10), 22, (255, 255, 255))
        return opts.frames is None or stats.frames < opts.frames

    print("loop:", "polling" if opts.poll else "callbacks (run)", flush=True)
    if opts.poll:
        clock, running = bk.Clock(), True
        while running:
            for e in bk.event.get():
                running = bouncing.handle(e, ball, stats) and running
            running = frame(bk.display.get_surface()) and running
            bk.display.flip()
            clock.tick(60)
    else:
        bk.display.run(frame, lambda e: bouncing.handle(e, ball, stats), fps=60 if opts.fps is None else opts.fps)
    print("main loop finished", flush=True)
    bk.display.quit()
    print("window closed", flush=True)
    print(stats.summary())


if __name__ == "__main__":
    main()
