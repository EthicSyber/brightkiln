"""Sprites and transforms: an animated sprite-sheet character, walking, flipping, spinning and fading.

    python3 demos/windows/sprite_demo.py            # software window, callback loop
    python3 demos/windows/sprite_demo.py --gpu      # GPU window (needs a libbrightkiln built with `--features gpu`)
    python3 demos/windows/sprite_demo.py --poll     # the game-style polling loop instead (either window)

The character is a 4-frame walk cycle on one sprite sheet, drawn in code at start-up. A `bk.SpriteSheet` gives each
frame's rectangle for `area=` and a `bk.Animation` picks the frame from the time; `flip=` turns the walker round at the edges, `pivot=` keeps its feet on the ground as it scales,
`angle=` and `scale=` spin and pulse a copy, `alpha=` fades a ring of copies, and `set_clip` keeps a scrolling strip
inside its panel. A radar badge is drawn offscreen each frame and then used as an image (render to texture:
`gpu.Canvas.to_image()` on the GPU, a plain Surface in software). The same `Scene.draw` draws on a software Surface or a GPU Canvas, with the same pixels.

Left/Right turn the walker, Up/Down make it bigger or smaller, Space turns it upside down, a click moves it there,
Esc quits. See demo_common.py for `--frames`, `--log-stalls`, `--fps` and `--out FOLDER` (no window: pictures and a log).
"""
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]
import brightkiln as bk
import demo_common as demo

W, H = demo.W, demo.H
CELL, FRAMES = 32, 4  # the sheet is FRAMES cells of CELL x CELL, side by side
GROUND = 470


def make_sheet():
    """A FRAMES-cell walk cycle facing right, drawn with bk.draw (no image files needed)."""
    sheet = bk.Surface((CELL * FRAMES, CELL))
    swing = (-5, 0, 5, 0)  # how far the front leg reaches in each frame; the back leg mirrors it
    for i, s in enumerate(swing):
        ox, bob = i * CELL, 0 if s == 0 else 1
        bk.draw.line(sheet, (60, 70, 120), (ox + 16, 22), (ox + 16 + s, 31), 3)          # legs
        bk.draw.line(sheet, (80, 90, 150), (ox + 16, 22), (ox + 16 - s, 31), 3)
        bk.draw.rect(sheet, (230, 120, 60), (ox + 10, 11 + bob, 12, 12))                # body
        bk.draw.line(sheet, (240, 200, 150), (ox + 16, 15 + bob), (ox + 16 - s, 22 + bob), 2)  # arm
        bk.draw.circle(sheet, (240, 200, 150), (ox + 16, 7 + bob), 6)                   # head
        bk.draw.circle(sheet, (20, 20, 30), (ox + 19, 6 + bob), 1)                      # eye: faces right
        bk.draw.rect(sheet, (200, 50, 60), (ox + 10, 1 + bob, 12, 3))                   # cap
        bk.draw.rect(sheet, (200, 50, 60), (ox + 20, 3 + bob, 5, 2))                    # its peak, also facing right
    return sheet


SHEET = bk.SpriteSheet((CELL * FRAMES, CELL), (CELL, CELL))  # where each frame is on the sheet


def cell(frame):
    """The area of the sheet holding `frame` (counting on round the walk cycle)."""
    return SHEET[frame % len(SHEET)]


class Scene:
    """Everything the demo draws, as a function of time. Works on a Surface (with a Surface sheet) or a
    gpu.Canvas (with the sheet uploaded as a gpu.Image)."""

    def __init__(self):
        self.x, self.dir, self.size, self.upside_down = W / 3, 1, 3.0, False
        self.walk = bk.Animation(SHEET, 0.125)  # every frame of the sheet, eight a second, looping
        self.offscreen = {}  # one badge target per kind of target (software, or each GPU context)

    def step(self, dt):
        self.x += self.dir * 140 * dt
        if not 40 <= self.x <= W - 40:
            self.x, self.dir = min(max(self.x, 40), W - 40), -self.dir

    def key(self, key):
        if key in (bk.K_LEFT, bk.K_RIGHT):
            self.dir = -1 if key == bk.K_LEFT else 1
        elif key in (bk.K_UP, bk.K_DOWN):
            self.size = min(max(self.size + (0.5 if key == bk.K_UP else -0.5), 1.0), 6.0)
        elif key == bk.K_SPACE:
            self.upside_down = not self.upside_down

    def badge(self, target, t):
        """Render to texture: draw a radar badge offscreen, then return it as something `target` can blit."""
        gpu_target = not isinstance(target, bk.Surface)
        key = id(target.context) if gpu_target else "software"
        if key not in self.offscreen:
            self.offscreen[key] = target.context.canvas((48, 48)) if gpu_target else bk.Surface((48, 48))
        off = self.offscreen[key]
        off.fill((0, 0, 0, 0))
        bk.draw.circle(off, (20, 50, 30), (24, 24), 23)
        bk.draw.circle(off, (60, 200, 90), (24, 24), 23, 2)
        a = t * 2
        bk.draw.line(off, (120, 255, 150), (24, 24), (demo.half_up(24 + 19 * math.cos(a)), demo.half_up(24 + 19 * math.sin(a))), 3)
        bk.draw.circle(off, (240, 220, 80), (34, 16), 3)
        return off.to_image() if gpu_target else off

    def draw(self, target, sheet, t):
        self.walk.time = t
        frame = self.walk.frame
        target.fill((22, 26, 40))
        bk.draw.rect(target, (40, 60, 50), (0, GROUND, W, H - GROUND))

        # The walker: feet on the ground (pivot at the bottom middle of the cell), facing where it walks.
        feet = (CELL / 2, 0 if self.upside_down else CELL)
        target.blit(sheet, (self.x, GROUND), cell(frame), pivot=feet, scale=self.size,
                    flip=(self.dir < 0, self.upside_down))

        # A spinning, pulsing copy, turning about its middle.
        target.blit(sheet, (620, 170), cell(frame), pivot="center", angle=t * 90, scale=3 + 1.5 * math.sin(t * 2))

        # A ring of eight copies orbiting a point, each turned to face along the ring and fading round it.
        for k in range(8):
            a = t * 0.8 + k * math.pi / 4
            pos = (190 + 110 * math.cos(a), 190 + 110 * math.sin(a))
            target.blit(sheet, pos, cell(frame + k), pivot="center", scale=1.5, angle=math.degrees(a) + 90,
                        alpha=255 - k * 28)

        # A panel whose clip keeps a scrolling parade of walkers inside it.
        panel = (440, 300, 320, 120)
        target.set_clip(panel)
        bk.draw.rect(target, (30, 34, 56), panel)
        for k in range(7):
            x = panel[0] - 60 + (t * 60 + k * 64) % (panel[2] + 120)
            target.blit(sheet, (x, panel[1] + 100), cell(frame + k), pivot=(CELL / 2, CELL), scale=2)
        target.set_clip(None)
        bk.draw.rect(target, (120, 130, 180), (panel[0] - 2, panel[1] - 2, panel[2] + 4, panel[3] + 4), 2)

        # The whole sheet, plain, with the current frame outlined.
        target.blit(sheet, (16, 530))
        fx, fy, fw, fh = cell(frame)
        bk.draw.rect(target, (255, 220, 120), (16 + fx, 530 + fy, fw, fh), 1)

        # The radar badge, drawn offscreen this frame, placed twice: tilted and big, and small and faded.
        badge = self.badge(target, t)
        target.blit(badge, (720, 520), pivot="center", angle=-15, scale=1.5)
        target.blit(badge, (630, 530), pivot="center", scale=0.75, alpha=150)


def handle(e, scene, stats):
    """Event handling. Returns False to stop the demo."""
    if e.type == bk.QUIT:
        print("close requested (the window's close button)", flush=True)
        return False
    if e.type == bk.VIDEORESIZE:
        stats.size, stats.resizes = e.size, stats.resizes + 1
    elif e.type == bk.KEYDOWN:
        if e.key == bk.K_ESCAPE:
            print("Esc pressed", flush=True)
            return False
        scene.key(e.key)
    elif e.type == bk.MOUSEBUTTONDOWN:
        scene.x = float(min(max(e.pos[0], 40), W - 40))
    return True


def play(golden):
    """The run without a window: five seconds at 60 frames a second, with the keys and a click on the way."""
    scene, stats, sheet = Scene(), demo.Stats(False), make_sheet()
    golden.shot("sheet", sheet)
    surface = bk.Surface((W, H))
    events = {40: bk.Event(bk.KEYDOWN, key=bk.K_UP), 70: bk.Event(bk.KEYDOWN, key=bk.K_LEFT),
              110: bk.Event(bk.KEYDOWN, key=bk.K_SPACE), 170: bk.Event(bk.MOUSEBUTTONDOWN, button=1, pos=(700, 300)),
              200: bk.Event(bk.KEYDOWN, key=bk.K_DOWN), 210: bk.Event(bk.KEYDOWN, key=bk.K_RIGHT),
              220: bk.Event(bk.KEYDOWN, key=bk.K_SPACE), 299: bk.Event(bk.KEYDOWN, key=bk.K_ESCAPE)}
    for i in range(1, 301):
        if i in events:
            go_on = handle(events[i], scene, stats)
            golden.log(f"frame {i}: event {events[i].type}, goes on {'yes' if go_on else 'no'}")
        scene.step(1 / 60)
        if i % 60 == 0:
            scene.draw(surface, sheet, i / 60)
            golden.shot(f"frame-{i:03}", surface)
            golden.log(f"frame {i}: at {scene.x:.3f} going {'left' if scene.dir < 0 else 'right'}, size {scene.size:.1f}, "
                       f"{'upside down' if scene.upside_down else 'upright'}, cell {scene.walk.frame}")


def main():
    argv = sys.argv[1:]
    opts, use_gpu = demo.Options(argv), "--gpu" in argv
    if opts.out:
        golden = demo.Golden(opts.out)
        play(golden)
        golden.close()
        return
    font = bk.Font.builtin()
    scene, stats, clock = Scene(), demo.Stats(opts.log_stalls), [0.0]
    sheet_surface = make_sheet()
    print(f"sprite sheet: {FRAMES} frames of {CELL}x{CELL}", flush=True)

    def frame(target, sheet):
        dt = stats.tick()
        clock[0] += dt
        scene.step(dt)
        scene.draw(target, sheet, clock[0])
        font.draw(target, stats.label(), (12, 10), 20, (255, 255, 255))
        font.draw(target, "Left/Right turn   Up/Down size   Space upside down   click: move   Esc quits",
                  (12, 36), 16, (190, 200, 230))
        return opts.frames is None or stats.frames < opts.frames

    def loop(events, flip, target, sheet, run, fps):
        print("loop:", "polling" if opts.poll else "callbacks (run)", flush=True)
        if opts.poll:
            running, pace = True, (None if use_gpu else bk.Clock())
            while running:
                for e in events():
                    running = handle(e, scene, stats) and running
                running = frame(target(), sheet) and running
                flip()
                if pace:
                    pace.tick(60)
        else:
            run(lambda t: frame(t, sheet), lambda e: handle(e, scene, stats), fps=fps)
        print("main loop finished", flush=True)

    if use_gpu:
        with bk.gpu.Window((W, H), "brightkiln sprites (GPU)") as win:
            print("adapter:", win.adapter, flush=True)
            sheet = win.image(sheet_surface)  # upload once, draw as often as you like
            loop(win.events, win.flip, lambda: win.canvas, sheet, win.run, 0 if opts.fps is None else opts.fps)
    else:
        bk.display.set_mode((W, H), "brightkiln sprites")
        loop(bk.event.get, bk.display.flip, bk.display.get_surface, sheet_surface, bk.display.run,
             60 if opts.fps is None else opts.fps)
        bk.display.quit()
    print("window closed", flush=True)
    print(stats.summary())


if __name__ == "__main__":
    main()
