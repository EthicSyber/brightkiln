"""Bouncing ball on the GPU window (needs a libbrightkiln built with `--features gpu`).

    python3 demos/windows/bounce_gpu.py            # callback loop: keeps drawing while you hold or drag the window (macOS)
    python3 demos/windows/bounce_gpu.py --poll     # the polling loop, for comparison: freezes on macOS while you hold the window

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
        canvas = bk.gpu.default_context().canvas((demo.W, demo.H))  # no window: a canvas read back into a Surface
        bouncing.play(golden, lambda: (canvas, canvas.read))
        golden.close()
        return
    font = bk.Font.builtin()
    ball, stats = bouncing.Ball(), demo.Stats(opts.log_stalls)

    def frame(canvas):
        ball.step(stats.tick())
        ball.draw(canvas, time.perf_counter())
        font.draw(canvas, stats.label(), (12, 10), 22, (255, 255, 255))
        return opts.frames is None or stats.frames < opts.frames

    with bk.gpu.Window((demo.W, demo.H), "brightkiln python gpu bounce") as win:
        print("adapter:", win.adapter)
        print("loop:", "polling" if opts.poll else "callbacks (run)", flush=True)
        if opts.poll:
            running = True
            while running:
                for e in win.events():
                    running = bouncing.handle(e, ball, stats) and running
                running = frame(win.canvas) and running
                win.flip()
        else:
            win.run(frame, lambda e: bouncing.handle(e, ball, stats), fps=0 if opts.fps is None else opts.fps)
        print("main loop finished", flush=True)
    print("window closed", flush=True)
    print(stats.summary())


if __name__ == "__main__":
    main()
