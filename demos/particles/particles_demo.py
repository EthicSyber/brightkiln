"""Particles demo: a fountain, a carried torch, explosions on demand and snow, drawn through a following camera.

    python3 demos/particles/particles_demo.py                 # software window, callback loop
    python3 demos/particles/particles_demo.py --poll          # game-style polling loop instead
    python3 demos/particles/particles_demo.py --gpu           # GPU window (either loop)

Carry the torch with the arrows, WASD, the left stick or the d-pad. Space (or the bottom face button) sets off an
explosion at the torch and a left click sets one off under the mouse. L switches the torch's flame between local space
(the flame moves with the torch) and world space (it leaves a trail), F turns the fountain on and off and N the snow.
C turns particle collision on and off. Zoom with = and - (or the shoulder buttons). P reads the preset files again and
starts over with them (edit one while the demo runs to tune an effect; a broken file is reported with its line and the
old presets stay). T replays everything since the last reset from the same seed and checks that the last frame comes
out the same; R resets; Esc quits. `--frames N` quits after N frames; `--log-stalls` prints any long pause between
frames; `--out FOLDER` opens no window: it plays particles_demo.txt, a script of keys and clicks, and writes pictures
and a log.

How it is built: every effect is a `brightkiln.particles.EmitterConfig`, read from a particle preset file in
demos/particles/presets/ (fountain.txt, flame.txt, sparks.txt, smoke.txt, snow.txt) with `EmitterConfig.load`.

- The fountain is an `Emitter` of its own, drawn with a `particles.Style` that has an image and a `SpriteSheet`: each
  droplet plays four frames (a drop that flattens into a splash) once over its life, scaled by its size, turned by its
  angle and tinted by its colour, which fades from white to clear blue.
- The torch's flame is an emitter added to a `ParticleSet` (`add`); `get` gives back a view of it inside the set, which
  the demo moves with the torch every tick and whose `config` it changes to switch spaces (the preset's `space` is
  only the starting one). The flame and the
  explosions' sparks are drawn with `blend="add"`, so they glow where they overlap.
- An explosion is two one-shot effects made with `ParticleSet.spawn`: sparks (additive discs) and smoke (see-through
  squares that grow and drift up). They remove themselves once their particles have died. Each explosion's spark
  colours replace the preset's, picked with a seeded `particles.Rng`.
- The snow is a world-space emitter with a wide `("rect", w, h)` spawn shape, kept just above the camera's view, so the
  flakes stay where they are in the world as the view scrolls. Behind it, a row of hills is a tile layer drawn through
  `Camera.parallax`.
- The ground, the fountain's basin, a ledge, a block and a ramp (a zero-thickness `collide.Segment`) are shapes in a
  `collide.SpatialGrid`. The sparks, fountain and snow presets set ``collision``: sparks bounce off them (keeping some
  speed, losing some to friction), the fountain's drops splash down and settle in the basin (a low restitution and
  high friction), and snowflakes settle where they land. The
  demo passes the grid to `update` while collision is on (C), and nothing else: without it they all fall through.
  Every particle's move is cast through the grid, so even the fastest sparks never pass through the thin ramp. The HUD
  counts the hits (`Emitter.hits`).
- Everything is drawn with `draw_particles(..., camera)`, which maps world to screen, scales with the zoom and keeps
  inside the camera's viewport. The same calls draw on a `Surface` and on a `gpu.Canvas`.

The game runs on a fixed 1/60 s step and keeps every input it read since the last reset. Every random number comes
from seeds, so replaying those inputs from the same seeds gives the same particles, bit for bit: T shows that.
"""
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]
import brightkiln as bk
import demo_common as demo
from brightkiln import actions
from brightkiln import camera as cm
from brightkiln import collide as co
from brightkiln import gamepad as gp
from brightkiln import particles as px
from brightkiln import tiles

W, H, HUD = 960, 600, 44
VIEWPORT = (0, HUD, W, H - HUD)
STEP = 1 / 60
SEED = 2027
WORLD_W, WORLD_H, GROUND = 2400.0, float(H - HUD), 470.0  # the world's size; the ground's top
TORCH_SIZE, TORCH_SPEED, START = (10.0, 30.0), 260.0, (300.0, 400.0)
FOUNTAIN_AT = (760.0, GROUND)  # the middle of the basin's foot; the drops start just above the basin
BASIN = (720.0, GROUND - 14, 80.0, 14.0)
ROCKS = [(1000.0, 380.0, 160.0, 16.0), (1300.0, 410.0, 60.0, 60.0)]  # a ledge and a block: x, y, w, h
RAMP = ((1500.0, GROUND), (1700.0, 390.0))  # a slope, as a zero-thickness segment
ZOOM_STEP, ZOOM_MIN, ZOOM_MAX = 1.25, 0.75, 3.0
HILLS = (0.4, 0.4)  # parallax factors of the hills
FRAME = 16  # the hill tiles are 16 x 16, stretched to 32 x 32 cells
DROP = 8  # the fountain's frames are 8 x 8
SKY, BG, GROUND_COLOR, TEXT, DIM, GOLD = (24, 30, 58), (12, 12, 20), (58, 52, 70), (235, 235, 245), (150, 160, 190), (255, 220, 90)

DEFAULTS = """\
axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down
button explode = key space, pad south
button local = key l, pad west
button fountain = key f, pad north
button snow = key n, pad east
button zoom_in = key equals, key kp_plus, pad right_shoulder
button zoom_out = key minus, key kp_minus, pad left_shoulder
button replay = key t
button presets = key p
button collide = key c
button reset = key r, pad start
button quit = key escape
"""
# The buttons a tick reads (and a replay).
EDGES = ("explode", "local", "fountain", "snow", "collide", "zoom_in", "zoom_out")

# The explosions' colours, picked with the game's Rng: sparks from hot to clear.
PALETTES = [
    [(255, 250, 200), (255, 200, 60), (255, 80, 20, 0)],
    [(220, 240, 255), (120, 180, 255), (60, 60, 255, 0)],
    [(230, 255, 200), (120, 255, 90), (20, 140, 40, 0)],
]


PRESETS = os.path.join(HERE, "presets")
PRESET_NAMES = ("fountain", "flame", "sparks", "smoke", "snow")


def load_presets(folder=PRESETS):
    """Every effect's `EmitterConfig`, read from its particle preset file (``<name>.txt``) in `folder`. Raises
    ``OSError`` or `particles.PresetParseError` (with the line) naming the file."""
    out = {}
    for name in PRESET_NAMES:
        path = os.path.join(folder, name + ".txt")
        try:
            out[name] = px.EmitterConfig.load(path)
        except px.PresetParseError as e:
            raise px.PresetParseError(f"{name}.txt: {e}", e.line) from None
        except OSError as e:
            raise OSError(f"{name}.txt: {e}") from None
    return out


def make_drops():
    """The fountain's sheet: four 8 x 8 frames in a row, from a round drop to a flat splash. White, so the
    particles' colours tint it."""
    s = bk.Surface((4 * DROP, DROP))
    for i, (w, h) in enumerate(((4, 6), (6, 5), (7, 3), (8, 2))):
        x, y = i * DROP + (DROP - w) // 2, (DROP - h) // 2
        bk.draw.rect(s, (255, 255, 255), (x, y, w, h))
        bk.draw.rect(s, (200, 200, 200), (x, y + h - 1, w, 1))  # a darker underside
    return s


def make_hill_sheet():
    s = bk.Surface((2 * FRAME, FRAME))
    far, top = (40, 52, 90), (58, 72, 112)
    bk.draw.rect(s, far, (0, 8, 16, 8))  # frame 0: a rounded top
    bk.draw.rect(s, far, (3, 4, 10, 4))
    bk.draw.rect(s, top, (6, 2, 4, 2))
    bk.draw.rect(s, far, (16, 0, 16, 16))  # frame 1: plain hill
    return s


def hills():
    """A row of hills drawn through a parallax camera; wide enough to fill the view at every zoom."""
    layer = tiles.TileLayer(60, 8, (32, 32))
    layer.offset = (-400.0, 200.0)
    for x in range(layer.width):
        h = 3 + (abs(x % 10 - 5) + abs((x * 7 + 2) % 6 - 3)) // 2
        layer.fill_rect(x, layer.height - h + 1, 1, h - 1, tiles.tile_id(1))
        layer.set(x, layer.height - h, tiles.tile_id(0))
    return layer


def level_shapes():
    """The solid things particles meet: the ground, the fountain's basin, the rocks and the ramp, in a grid."""
    grid = co.SpatialGrid(64)
    # The ground is wider than the world, as snow falls past its edges too.
    grid.insert(co.Rect(-1000, GROUND, WORLD_W + 2000, WORLD_H - GROUND))
    grid.insert(co.Rect(*BASIN))
    for r in ROCKS:
        grid.insert(co.Rect(*r))
    grid.insert(co.Segment(*RAMP))
    return grid


def fingerprint(*sources):
    """A hash (64-bit FNV-1a) of every particle's position, size, angle and colour: the same frame gives the same text,
    in Rust and C too."""
    h = 0xcbf29ce484222325
    for source in sources:
        for p in source.particles():
            for byte in struct.pack("<4f4B", *p.pos, p.size, p.angle, *p.color):
                h = (h ^ byte) * 0x100000001b3 & 0xffffffffffffffff
    return f"{h:016x}"


class Game:
    """Everything but the window: the effects, the camera and the torch. Tests drive it with made-up events and
    `step`."""

    def __init__(self, presets=PRESETS):
        self.preset_dir, self.presets = presets, load_presets(presets)
        self.ctl = actions.Actions(DEFAULTS)
        self.cam = cm.Camera(VIEWPORT)
        self.pcam = cm.Camera(VIEWPORT)  # the parallax camera for the hills, filled in again every frame
        self.drops, self.hill_sheet, self.far = make_drops(), make_hill_sheet(), hills()
        self.level = level_shapes()
        self.sheet = bk.SpriteSheet(self.drops, (DROP, DROP))
        self.looks = {}  # per kind of target: the fountain's style and the hills' tile set
        self.running, self.log, self.said, self.mouse, self.clicks = True, [], [], None, []
        self.font = bk.Font.builtin()
        self.acc, self.wheel, self.playback, self.goal = 0.0, 0.0, None, None
        self.fountain = self.snow = self.glow = self.smoke = None
        self.reset()

    def close(self):
        for o in (self.fountain, self.snow, self.glow, self.smoke, self.ctl, self.cam, self.pcam, self.far, self.level):
            o.close()

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)
        del self.log[:-3]
        self.said.append(line)

    def reset(self, replaying=False):
        """Everything back to the start, from the same seeds."""
        for o in (self.fountain, self.snow, self.glow, self.smoke):
            if o is not None:
                o.close()
        self.ticks, self.explosions, self.inputs, self.hits = 0, 0, [], 0
        self.rng = px.Rng(SEED)
        self.torch = START
        self.space, self.fountain_on, self.snow_on, self.collide_on = "local", True, True, True
        cam = self.cam
        cam.bounds = (0, 0, WORLD_W, WORLD_H)
        cam.dead_zone = (160, 100)
        cam.follow_speed = 5.0
        cam.zoom = 1.0
        cam.center = (W / 2, WORLD_H / 2)
        self.fountain = px.Emitter(self.presets["fountain"], seed=SEED + 1)
        self.fountain.position = (FOUNTAIN_AT[0], BASIN[1] - 1)
        self.fountain.start()
        self.snow = px.Emitter(self.presets["snow"], seed=SEED + 2)
        self.snow.start()
        self.glow = px.ParticleSet(seed=SEED + 3)  # the flame and the sparks: drawn additive
        self.smoke = px.ParticleSet(seed=SEED + 4)  # the explosions' smoke: drawn see-through
        fire = self.presets["flame"].copy()
        fire.space = self.space
        flame = px.Emitter(fire, seed=SEED + 5)
        flame.position = self.flame_spot()
        flame.start()
        self.fire_id = self.glow.add(flame)  # the set keeps its own copy...
        self.fire = self.glow.get(self.fire_id)  # ...and this is a view of it, to move every tick
        self.move_snow()
        for _ in range(240):  # four seconds of snow, so the sky is not empty at the start
            self.snow.update(STEP, self.level)
        if not replaying:
            self.playback = self.goal = None
            self.say(f"particles: seed {SEED}")

    def flame_spot(self):
        x, y = self.torch
        return (x, y - TORCH_SIZE[1] / 2 - 2)

    def move_snow(self):
        """The snow is made just above the camera's view (it is in world space, so made flakes stay put)."""
        v = self.cam.visible_world
        self.snow.position = (v.center[0], v.y - 20)

    # ---- input and the fixed step

    def handle(self, e):
        if e.type == bk.QUIT:
            self.running = False
        elif e.type == bk.MOUSEMOTION:
            self.mouse = e.pos
        elif e.type == bk.MOUSEBUTTONDOWN and e.button == 1:
            self.mouse = e.pos
            if self.inside_view(e.pos):
                self.clicks.append(tuple(self.cam.screen_to_world(e.pos)))
        self.ctl.handle(e)
        return self.running

    @staticmethod
    def inside_view(pos):
        x, y, w, h = VIEWPORT
        return x <= pos[0] < x + w and y <= pos[1] < y + h

    def step(self, dt, pads=None):
        """Advances by `dt` seconds of real time in whole 1/60 s ticks."""
        for e in pads.update() if pads else ():
            self.ctl.handle(e)
        self.ctl.update()
        c = self.ctl
        if c.pressed("quit"):
            self.running = False
        if c.pressed("reset"):
            self.reset()
        if c.pressed("presets"):
            self.reload_presets()
        if c.pressed("replay"):
            self.start_replay()
        edges = frozenset(n for n in EDGES if c.pressed(n))
        clicks, self.clicks = tuple(self.clicks), []
        self.acc = min(self.acc + dt, 0.25)
        while self.acc >= STEP - 1e-9:
            self.acc -= STEP
            if self.playback is not None:
                held = self.playback[len(self.inputs)]  # live input is ignored while replaying
            else:
                held = (c.value("move_x"), c.value("move_y"), edges, clicks)
            self.tick(held)
            edges, clicks = frozenset(), ()  # an edge or a click counts once, in the first tick
            if self.playback is not None and len(self.inputs) == len(self.playback):
                self.finish_replay()

    def reload_presets(self):
        """Read the preset files again and start over with them; a broken file is reported and the old presets
        stay."""
        try:
            self.presets = load_presets(self.preset_dir)
        except (OSError, ValueError) as e:
            self.say(f"presets not reloaded: {e}")
            return False
        self.reset()
        self.say(f"presets reloaded from {os.path.basename(self.preset_dir)}/")
        return True

    def start_replay(self):
        if self.playback is not None or not self.inputs:
            return
        self.goal = (len(self.inputs), self.frame_print())
        recorded = self.inputs
        self.reset(replaying=True)
        self.playback = recorded
        self.say(f"replaying {len(recorded)} ticks from seed {SEED}")

    def finish_replay(self):
        ticks, expected = self.goal
        got = self.frame_print()
        self.playback = self.goal = None
        self.say(f"replay of {ticks} ticks: {'the same frame' if got == expected else 'a DIFFERENT frame'} ({got})")

    def frame_print(self):
        return fingerprint(self.fountain, self.snow, self.glow, self.smoke)

    def tick(self, held):
        """One fixed step, reading only `held`: (move_x, move_y, pressed buttons, clicks in world coordinates)."""
        self.inputs.append(held)
        self.ticks += 1
        mx, my, edges, clicks = held
        if "local" in edges:
            self.space = "world" if self.space == "local" else "local"
            cfg = self.fire.config
            cfg.space = self.space
            self.fire.config = cfg  # live particles keep going; new ones follow the new space
            self.say(f"flame in {self.space} space")
        if "fountain" in edges:
            self.fountain_on = not self.fountain_on
            (self.fountain.start if self.fountain_on else self.fountain.stop)()
            self.say(f"fountain {'on' if self.fountain_on else 'off'}")
        if "snow" in edges:
            self.snow_on = not self.snow_on
            (self.snow.start if self.snow_on else self.snow.stop)()
            self.say(f"snow {'on' if self.snow_on else 'off'}")
        if "collide" in edges:
            self.collide_on = not self.collide_on
            self.say(f"collision {'on' if self.collide_on else 'off'}")
        notches = ("zoom_in" in edges) - ("zoom_out" in edges)
        if notches:
            z = min(max(self.cam.zoom * ZOOM_STEP ** notches, ZOOM_MIN), ZOOM_MAX)
            self.cam.zoom_about(self.cam.world_to_screen(self.torch), z)
        x, y = self.torch
        hw, hh = TORCH_SIZE[0] / 2, TORCH_SIZE[1] / 2
        x = min(max(x + mx * TORCH_SPEED * STEP, hw), WORLD_W - hw)
        y = min(max(y + my * TORCH_SPEED * STEP, 60.0), GROUND - hh)
        self.torch = (x, y)
        self.fire.position = self.flame_spot()  # in local space this carries the live flame along
        if "explode" in edges:
            self.explode(self.flame_spot())
        for pos in clicks:
            self.explode(pos)
        self.cam.follow(self.torch)
        self.cam.update(STEP)
        self.move_snow()
        shapes = self.level if self.collide_on else None  # with None, nothing collides
        self.fountain.update(STEP, shapes)
        self.snow.update(STEP, shapes)
        self.glow.update(STEP, shapes)  # the sparks bounce; the flame's preset has no collision
        self.smoke.update(STEP)
        if shapes is not None:
            self.hits = self.fountain.hits() + self.snow.hits()

    def explode(self, pos):
        """Two one-shot effects; the palette comes from the seeded Rng, so a replay picks the same ones."""
        colors = PALETTES[self.rng.below(len(PALETTES))]
        sparks = self.presets["sparks"].copy()
        sparks.colors = colors
        self.smoke.spawn(self.presets["smoke"], pos)
        self.glow.spawn(sparks, pos)
        self.explosions += 1

    def counts(self):
        """Live particles per effect, and how many one-shot emitters are playing."""
        fire = self.fire.count()
        return {"fire": fire, "fountain": self.fountain.count(), "snow": self.snow.count(),
                "sparks": self.glow.particle_count() - fire, "smoke": self.smoke.particle_count(),
                "one-shots": len(self.glow) - 1 + len(self.smoke)}

    # ---- drawing (the same calls on a Surface or a gpu.Canvas)

    def look(self, target):
        """The fountain's style and the hills' tile set for `target`: made from Surfaces for a Surface, from
        gpu.Images of its context for a canvas."""
        key = "software" if isinstance(target, bk.Surface) else id(target.context)
        if key not in self.looks:
            drops, hill = self.drops, self.hill_sheet
            if key != "software":
                drops, hill = target.context.image(drops), target.context.image(hill)
            style = px.Style(image=drops, sheet=self.sheet, first=0, frames=4)
            self.looks[key] = (style, tiles.TileSet(hill, (FRAME, FRAME)))
        return self.looks[key]

    def state(self):
        """Where everything is, for a script's log; the fingerprint stands for every particle."""
        (x, y), (cx, cy) = self.torch, self.cam.center
        counts = " ".join(f"{k} {v}" for k, v in self.counts().items())
        on = "".join(name for name, yes in (("f", self.fountain_on), ("s", self.snow_on), ("c", self.collide_on)) if yes)
        return (f"tick {self.ticks}: torch {x:.3f}, {y:.3f}, camera {cx:.3f}, {cy:.3f} zoom {self.cam.zoom:.4f}, {counts}, "
                f"flame {self.space}, on [{on}], hits {self.hits}, explosions {self.explosions}, frame {self.frame_print()}, "
                f"running: {'yes' if self.running else 'no'}")

    def draw(self, target, font=None):
        font = font or self.font
        drops, hill_tiles = self.look(target)
        cam = self.cam
        target.set_clip(None)
        target.fill(BG)
        target.set_clip(cam.viewport)
        target.fill(SKY)
        target.draw_tiles(self.far, hill_tiles, cam.parallax(*HILLS, into=self.pcam))
        bk.draw.rect(target, GROUND_COLOR, cam.world_rect_to_screen((0, GROUND, WORLD_W, WORLD_H - GROUND)))
        bk.draw.rect(target, (90, 90, 110), cam.world_rect_to_screen(BASIN))
        for r in ROCKS:
            bk.draw.rect(target, GROUND_COLOR, cam.world_rect_to_screen(r))
        a, b = (cam.world_to_screen(p) for p in RAMP)
        a, b = (tuple(demo.half_up(v) for v in p) for p in (a, b))
        bk.draw.line(target, (150, 140, 170), a, b, max(2, demo.half_up(3 * cam.zoom)))
        target.draw_particles(self.fountain, drops, cam)
        target.draw_particles(self.smoke, px.Style(shape="square"), cam)
        tx, ty = self.torch
        hw, hh = TORCH_SIZE[0] / 2, TORCH_SIZE[1] / 2
        bk.draw.rect(target, (120, 80, 50), cam.world_rect_to_screen((tx - hw, ty - hh, 2 * hw, 2 * hh)))
        target.draw_particles(self.glow, px.Style(shape="disc", blend="add"), cam)
        target.draw_particles(self.snow, px.Style(shape="disc"), cam)
        target.set_clip(None)
        self.draw_hud(target, font)

    def draw_hud(self, target, font):
        font.draw(target, "move: arrows/WASD   explode: Space/click   flame space: L   fountain: F   snow: N   "
                          "collide: C   zoom: = -   replay: T   reset: R   presets: P", (12, 6), 13, GOLD)
        n = self.counts()
        status = "  ".join(f"{k} {v}" for k, v in n.items())
        status += f"  total {sum(v for k, v in n.items() if k != 'one-shots')}  flame {self.space}  zoom {self.cam.zoom:.2f}"
        status += f"  collision {'on' if self.collide_on else 'off'} ({self.hits} fountain/snow hits)"
        if self.playback is not None:
            status += f"  REPLAY {len(self.inputs)}/{len(self.playback)}"
        font.draw(target, status, (12, 25), 13, DIM)
        if self.log:
            font.draw(target, self.log[-1][:80], (12, HUD + 6), 13, TEXT)  # under the bar: the keys fill it


def main():
    argv = sys.argv[1:]
    opts, use_gpu = demo.Options(argv), "--gpu" in argv
    if opts.out:
        golden, game = demo.Golden(opts.out), Game()
        demo.play(golden, demo.read_text(demo.beside(__file__, "particles_demo.txt")), game, (W, H))
        game.close()
        golden.close()
        return
    font = bk.Font.builtin()
    stats = demo.Stats(opts.log_stalls)
    pads = gp.Gamepads()
    game = Game()
    print(f"actions: {', '.join(game.ctl.names())}", flush=True)

    def frame(target):
        game.step(stats.tick(), pads)
        game.said.clear()
        game.draw(target, font)
        return game.running and (opts.frames is None or stats.frames < opts.frames)

    def loop(events, flip, target, run, fps):
        print("loop:", "polling" if opts.poll else "callbacks (run)", flush=True)
        if opts.poll:
            running, pace = True, (None if use_gpu else bk.Clock())
            while running:
                for e in events():
                    running = game.handle(e) and running
                running = frame(target()) and running
                flip()
                if pace:
                    pace.tick(60)
        else:
            run(frame, game.handle, fps=fps)
        print("main loop finished", flush=True)

    if use_gpu:
        with bk.gpu.Window((W, H), "brightkiln particles (GPU)") as win:
            loop(win.events, win.flip, lambda: win.canvas, win.run, 0 if opts.fps is None else opts.fps)
    else:
        bk.display.set_mode((W, H), "brightkiln particles")
        loop(bk.event.get, bk.display.flip, bk.display.get_surface, bk.display.run, 60 if opts.fps is None else opts.fps)
        bk.display.quit()
    print("window closed", flush=True)
    print(f"ticks: {game.ticks}, explosions: {game.explosions}, particles: {sum(v for k, v in game.counts().items() if k != 'one-shots')}", flush=True)
    game.close()
    pads.close()
    print(stats.summary())


if __name__ == "__main__":
    main()
