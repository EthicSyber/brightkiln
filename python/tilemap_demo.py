"""Camera and tilemap demo: a scrolling platformer drawn from tile layers through a `brightkiln.camera.Camera`.

    python3 python/tilemap_demo.py                 # software window, callback loop
    python3 python/tilemap_demo.py --poll          # game-style polling loop instead
    python3 python/tilemap_demo.py --gpu           # GPU window (either loop)

Walk with the arrows, A/D, the left stick or the d-pad; jump with Space, Z or the bottom face button. Zoom with = and
- (or the shoulder buttons, or the mouse wheel): the zoom keeps the point under the mouse where it is. P turns pixel
snapping on and off, B shows or hides the background layer, F1 (or the pad's View/Back button) the debug view, and
a left click names the tile under the mouse. R resets; Esc quits. `--frames N` quits after N frames; `--log-stalls`
prints any long pause between frames.

How it is built: the level is a tile layer loaded from tile text (`tilemap_level.txt`, beside this file), with
flipped and turned tiles: grass underneath platforms (flipped top to bottom), grass on walls (quarter turns), corner
tiles mirrored four ways and one sign pointing four ways. A background layer (clouds and bushes) is built in code and
drawn faded, and a cover layer hides the secret room until the player walks in, when it fades out and is hidden. The
tile set's sheet is drawn by the demo, so no image files are needed; its 16 x 16 frames stretch to fill 32 x 32 cells.

The camera follows the player with a dead zone and a follow speed, is kept inside the level's `world_bounds`, zooms
about the mouse with `zoom_about`, and shakes when the player lands hard (with a fixed seed, so the same inputs give
the same shake). Coins are sprites placed with `Camera.place`, which also says which ones are off screen and can be
skipped. Solid tiles become static rectangles in a `collide.World` (each run of solid cells in a row, one rectangle),
and the player is a kinematic body moved with move-and-slide. The game runs on a fixed 1/60 s step.
"""
import math
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import brightkiln as bk
import demo_common as demo
from brightkiln import actions
from brightkiln import camera as cm
from brightkiln import collide as co
from brightkiln import gamepad as gp
from brightkiln import tiles

W, H, HUD = 960, 600, 44
VIEWPORT = (0, HUD, W, H - HUD)
STEP = 1 / 60
FRAME = 16  # tile frames in the sheet are 16 x 16 pixels...
LEVEL_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "tilemap_level.txt")
GRASS, DIRT, BRICK, CORNER, SIGN, BUSH, CLOUD, COVER = range(8)  # frame numbers (tile id = frame + 1)
SOLID = {GRASS, DIRT, BRICK, CORNER}
SKY, BG, TEXT, DIM, GOLD, HOT = (110, 170, 230), (14, 16, 26), (235, 235, 245), (150, 160, 190), (255, 220, 90), (250, 120, 70)

RUN, GRAVITY, FALL_MAX, JUMP, JUMP_CUT, COYOTE = 230.0, 1500.0, 900.0, 600.0, 240.0, 0.08
HARD_LANDING = 650.0  # falling faster than this shakes the camera
PLAYER_SIZE = (20.0, 28.0)
START = (80.0, 590.0)
ZOOM_STEP, ZOOM_MIN, ZOOM_MAX = 1.25, 0.5, 4.0
DEAD_ZONE, FOLLOW_SPEED, SHAKE_SEED = (120.0, 80.0), 6.0, 2026
SECRET = (46, 12, 13, 7)  # the secret room's cells: x, y, width, height
FADE = 15  # opacity per tick

DEFAULTS = """\
axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
button jump = key space, key z, pad south
button zoom_in = key equals, key kp_plus, pad right_shoulder
button zoom_out = key minus, key kp_minus, pad left_shoulder
button snap = key p
button background = key b
button debug = key f1, pad back
button reset = key r, pad start
button quit = key escape
"""


def make_sheet():
    """The tile set's image: eight 16 x 16 frames in a 4 x 2 grid, drawn here. Each tile is lopsided on purpose, so
    flipped and turned copies look different."""
    s = bk.Surface((4 * FRAME, 2 * FRAME))

    def at(frame, x, y, w, h, color):
        fx, fy = frame % 4 * FRAME, frame // 4 * FRAME
        bk.draw.rect(s, color, (fx + x, fy + y, w, h))

    brown, dark, green, light = (130, 84, 50), (98, 62, 38), (70, 170, 70), (130, 210, 110)
    at(GRASS, 0, 0, 16, 16, brown)  # grass on top of dirt
    at(GRASS, 0, 0, 16, 5, green)
    for x in (1, 6, 11):
        at(GRASS, x, 5, 2, 2, green)
        at(GRASS, x + 2, 0, 2, 2, light)
    at(DIRT, 0, 0, 16, 16, brown)
    for x, y in ((2, 3), (9, 2), (5, 9), (12, 11), (3, 13)):
        at(DIRT, x, y, 2, 2, dark)
    at(BRICK, 0, 0, 16, 16, (120, 120, 132))
    for y in (0, 8):
        at(BRICK, 0, y, 16, 1, (80, 80, 92))
    at(BRICK, 4, 1, 1, 7, (80, 80, 92))
    at(BRICK, 12, 9, 1, 7, (80, 80, 92))
    at(CORNER, 0, 0, 16, 16, brown)  # grass along the top and the left: a top-left corner
    at(CORNER, 0, 0, 16, 5, green)
    at(CORNER, 0, 0, 5, 16, green)
    at(CORNER, 1, 1, 3, 3, light)
    at(SIGN, 7, 9, 2, 7, (110, 80, 50))  # a sign on a post, its arrow pointing right
    at(SIGN, 2, 3, 9, 4, (240, 200, 70))
    at(SIGN, 11, 1, 2, 8, (240, 200, 70))
    at(SIGN, 13, 3, 2, 4, (240, 200, 70))
    at(BUSH, 2, 8, 12, 8, (50, 120, 60))
    at(BUSH, 4, 5, 8, 4, (60, 140, 70))
    at(CLOUD, 1, 7, 14, 6, (245, 248, 255))
    at(CLOUD, 4, 4, 7, 4, (245, 248, 255))
    at(COVER, 0, 0, 16, 16, (70, 66, 80))
    at(COVER, 0, 0, 16, 1, (52, 48, 60))
    at(COVER, 0, 8, 16, 1, (52, 48, 60))
    return s


def make_coin():
    s = bk.Surface((12, 12))
    bk.draw.circle(s, (230, 170, 40), (6, 6), 6)
    bk.draw.circle(s, GOLD, (6, 6), 4)
    return s


def solid_rects(layer):
    """The solid cells as rectangles: each run of solid cells in a row is one. Reads the whole grid at once."""
    w, (tw, th) = layer.width, layer.tile_size
    ids, rects = layer.tiles(), []
    for y in range(layer.height):
        x = 0
        while x < w:
            if tiles.tile_frame(ids[y * w + x]) in SOLID:
                x0 = x
                while x < w and tiles.tile_frame(ids[y * w + x]) in SOLID:
                    x += 1
                rects.append(co.Rect(x0 * tw, y * th, (x - x0) * tw, th))
            else:
                x += 1
    return rects


def background(level):
    """A layer of clouds and bushes the size of the level, drawn behind it at reduced opacity."""
    bg = tiles.TileLayer(level.width, level.height, level.tile_size)
    cloud, bush = tiles.tile_id(CLOUD), tiles.tile_id(BUSH)
    for x, y in ((4, 3), (13, 2), (21, 5), (33, 3), (41, 6), (50, 2), (56, 4)):
        bg.fill_rect(x, y, 2, 1, cloud)
        bg.set(x + 1, y, tiles.tile_id(CLOUD, flip_x=True))  # the cloud's right half: its left half mirrored
    for x in (2, 7, 15, 30, 31, 44):
        bg.set(x, 18, bush)
    bg.opacity = 150
    return bg


def cover(level):
    """A layer that hides the secret room until the player is inside."""
    layer = tiles.TileLayer(level.width, level.height, level.tile_size)
    x, y, w, h = SECRET
    layer.fill_rect(x, y, w, h, tiles.tile_id(COVER))
    return layer


def flags(id):  # noqa: A002
    names = [n for n, bit in (("x", tiles.FLIP_X), ("y", tiles.FLIP_Y), ("d", tiles.DIAG)) if id & bit]
    return "".join(names) or "none"


class Game:
    """Everything but the window: the layers, the camera, the World and the player. Tests drive it with made-up
    events and `step`."""

    def __init__(self):
        self.ctl = actions.Actions(DEFAULTS)
        self.world = co.World(128)
        self.cam = cm.Camera(VIEWPORT)
        self.sheet, self.coin_image = make_sheet(), make_coin()
        self.tilesets = {}  # one TileSet per kind of target: "software", or each GPU context
        self.running, self.debug, self.log, self.mouse = True, False, [], None
        self.acc, self.ticks, self.wheel = 0.0, 0, 0.0
        self.level = tiles.TileLayer.load(LEVEL_PATH)
        self.say(f"level: {self.level.width}x{self.level.height} cells of {self.level.tile_size[0]:.0f}")
        self.bg, self.cover = background(self.level), cover(self.level)
        x, y, w, h = SECRET
        tw, th = self.level.tile_size
        self.secret = co.Rect(x * tw, y * th, w * tw, h * th)
        self.reset()

    def close(self):
        for o in (self.world, self.ctl, self.cam, self.level, self.bg, self.cover):
            o.close()

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)
        del self.log[:-3]

    def reset(self):
        w = self.world
        w.clear()
        self.solids = [w.add(r, "static") for r in solid_rects(self.level)]
        px, py = START
        self.player = w.add(co.Rect(px - PLAYER_SIZE[0] / 2, py - PLAYER_SIZE[1] / 2, *PLAYER_SIZE), "kinematic")
        self.vel, self.grounded, self.coyote, self.landings = (0.0, 0.0), False, 0.0, 0
        self.coins = [(160, 365), (380, 460), (620, 365), (900, 270), (1120, 365), (1280, 430), (736, 655),
                      (1500, 590), (1600, 590), (1700, 590), (1800, 590)]
        self.score, self.shown = 0, 0
        cam = self.cam
        cam.bounds = self.level.world_bounds  # the view never leaves the level
        cam.dead_zone = DEAD_ZONE
        cam.follow_speed = FOLLOW_SPEED
        cam.shake_seed = SHAKE_SEED  # the same inputs give the same shake
        cam.stop_shake()
        cam.zoom = 1.0
        cam.pixel_snap = True
        cam.center = self.player.position  # start on the player, at once
        self.cover.opacity, self.cover.visible = 255, True
        self.bg.visible = True
        self.say(f"start: {len(self.solids)} solid rectangles from the level's tiles")

    def place(self, x, y):
        """Puts the player's centre at (x, y), standing still (tests use it)."""
        self.player.position = (x, y)
        self.vel, self.grounded, self.coyote = (0.0, 0.0), False, 0.0

    # ---- input and the fixed step

    def handle(self, e):
        if e.type == bk.QUIT:
            self.running = False
        elif e.type == bk.MOUSEMOTION:
            self.mouse = e.pos
        elif e.type == bk.MOUSEWHEEL:
            self.mouse = e.pos
            self.wheel += e.wheel[1]
        elif e.type == bk.MOUSEBUTTONDOWN and e.button == 1:
            self.inspect(e.pos)
        self.ctl.handle(e)
        return self.running

    def inspect(self, pos):
        """Names the tile under screen point `pos`."""
        if not co.Rect(*VIEWPORT).contains_point(pos):
            return
        cell = self.level.cell_at(self.cam.screen_to_world(pos))
        if cell is None:
            self.say("outside the level")
            return
        id = self.level.get(*cell)  # noqa: A001
        frame = tiles.tile_frame(id)
        if frame is None:
            self.say(f"cell {cell}: empty")
        else:
            self.say(f"cell {cell}: id {id:#x}, frame {frame}, flags {flags(id)}")

    def step(self, dt, pads=None):
        """Advances by `dt` seconds of real time in whole 1/60 s ticks."""
        for e in pads.update() if pads else ():
            self.ctl.handle(e)
        self.ctl.update()
        c = self.ctl
        if c.pressed("quit"):
            self.running = False
        if c.pressed("debug"):
            self.debug = not self.debug
            self.say(f"debug view {'on' if self.debug else 'off'}")
        if c.pressed("snap"):
            self.cam.pixel_snap = not self.cam.pixel_snap
            self.say(f"pixel snap {'on' if self.cam.pixel_snap else 'off'}")
        if c.pressed("background"):
            self.bg.visible = not self.bg.visible
            self.say(f"background {'shown' if self.bg.visible else 'hidden'}")
        if c.pressed("reset"):
            self.reset()
        notches = self.wheel + c.pressed("zoom_in") - c.pressed("zoom_out")
        self.wheel = 0.0
        if notches:
            self.zoom_by(ZOOM_STEP ** notches)
        jump, cut = c.pressed("jump"), c.released("jump")
        self.acc = min(self.acc + dt, 0.25)
        while self.acc >= STEP - 1e-9:
            self.acc -= STEP
            self.tick(jump, cut)
            jump = cut = False  # an edge counts once, in the first tick

    def zoom_by(self, factor):
        """Zooms about the mouse when it is over the view, else about the player."""
        x, y, w, h = VIEWPORT
        m = self.mouse
        anchor = m if m and x <= m[0] < x + w and y <= m[1] < y + h else self.cam.world_to_screen(self.player.position)
        z = min(max(self.cam.zoom * factor, ZOOM_MIN), ZOOM_MAX)
        self.cam.zoom_about(anchor, z)
        self.say(f"zoom {z:.2f} about ({anchor[0]:.0f}, {anchor[1]:.0f})")

    def tick(self, jump, cut):
        self.ticks += 1
        vx = self.ctl.value("move_x") * RUN
        vy = self.vel[1]
        self.coyote = COYOTE if self.grounded else max(0.0, self.coyote - STEP)
        if jump and self.coyote > 0:
            vy, self.grounded, self.coyote = -JUMP, False, 0.0
        if cut and vy < -JUMP_CUT:
            vy = -JUMP_CUT  # let go early for a short hop
        vy = min(vy + GRAVITY * STEP, FALL_MAX)
        r = self.slide((0.0, vy * STEP))
        if r.on_floor and vy > 0:
            if not self.grounded and vy > HARD_LANDING:
                self.land(vy)
            self.grounded, vy = True, 0.0
        else:
            self.grounded = False
        if r.on_ceiling and vy < 0:
            vy = 0.0
        self.slide((vx * STEP, 0.0))
        self.vel = (vx, vy)
        self.collect()
        self.fade_cover()
        self.cam.follow(self.player.position)
        self.cam.update(STEP)

    def slide(self, motion):
        r = self.world.move_and_slide(self.player, motion)
        x, y = self.player.position
        self.player.position = (x + r.delta[0], y + r.delta[1])
        return r

    def land(self, speed):
        """A hard landing: the harder, the bigger the shake."""
        self.landings += 1
        amplitude = min(12.0, (speed - HARD_LANDING) / 25.0 + 3.0)
        self.cam.shake(amplitude, 0.35, 24)
        self.say(f"thump! landed at {speed:.0f} px/s, shake {amplitude:.1f} px")

    def collect(self):
        p = self.player.shape
        kept = [c for c in self.coins if not p.overlaps(co.Circle(c, 6))]
        if len(kept) < len(self.coins):
            self.score += len(self.coins) - len(kept)
            self.coins = kept
            self.say(f"coin! {self.score} of {self.score + len(kept)}")

    def fade_cover(self):
        """The cover fades out while the player is in the secret room, then is hidden; it comes back outside."""
        inside = self.secret.contains_point(self.player.position)
        a = self.cover.opacity
        a = max(0, a - FADE) if inside else min(255, a + FADE)
        self.cover.opacity = a
        if self.cover.visible != (a > 0):
            self.cover.visible = a > 0
            if not self.cover.visible:
                self.say("found the secret room")

    # ---- drawing (the same calls on a Surface or a gpu.Canvas)

    def tileset(self, target):
        """The tile set and coin image for `target`: Surfaces for a Surface, gpu.Images of its context for a canvas."""
        key = "software" if isinstance(target, bk.Surface) else id(target.context)
        if key not in self.tilesets:
            if key == "software":
                image, coin = self.sheet, self.coin_image
            else:
                image, coin = target.context.image(self.sheet), target.context.image(self.coin_image)
            self.tilesets[key] = (tiles.TileSet(image, (FRAME, FRAME)), coin)
        return self.tilesets[key]

    def draw(self, target, font, t=None):
        t = self.ticks * STEP if t is None else t
        tileset, coin = self.tileset(target)
        cam = self.cam
        target.set_clip(None)
        target.fill(BG)
        target.set_clip(cam.viewport)  # everything seen through the camera stays in its viewport
        target.fill(SKY)
        target.draw_tiles(self.bg, tileset, cam)
        target.draw_tiles(self.level, tileset, cam)
        self.shown = 0
        for c in self.coins:  # sprites: skipped when off screen
            spin = max(0.15, abs(math.cos(t * 3 + c[0] * 0.01)))
            placed = cam.place(coin, c, pivot="center", scale=(spin, 1.0))
            if placed:
                dest, options = placed
                target.blit(coin, dest, **options)
                self.shown += 1
        x, y, w, h = cam.world_rect_to_screen(self.player.shape.aabb())
        bk.draw.rect(target, (240, 120, 60), (x, y, w, h))
        bk.draw.rect(target, (60, 30, 20), (x, y, w, h), 2)
        target.draw_tiles(self.cover, tileset, cam)
        if self.debug:
            self.draw_debug(target)
        target.set_clip(None)
        self.draw_hud(target, font)

    def draw_debug(self, target):
        cam = self.cam
        seen = cam.visible_world
        for b in self.solids:
            if b.shape.aabb().overlaps(seen):
                bk.draw.rect(target, HOT, cam.world_rect_to_screen(b.shape.aabb()), 1)
        cx, cy = cam.center
        dw, dh = cam.dead_zone
        bk.draw.rect(target, GOLD, cam.world_rect_to_screen((cx - dw / 2, cy - dh / 2, dw, dh)), 1)
        tx, ty = cam.world_to_screen(cam.target or cam.center)
        bk.draw.circle(target, GOLD, (int(tx), int(ty)), 3)

    def draw_hud(self, target, font):
        font.draw(target, "move: arrows/A/D   jump: Space/Z   zoom: = - wheel   snap: P   background: B   "
                          "debug: F1   inspect: click   reset: R", (12, 6), 13, GOLD)
        cam = self.cam
        x0, y0, x1, y1 = self.level.cells_in(cam.visible_world)
        cx, cy = cam.center
        status = (f"zoom {cam.zoom:.2f}  snap {'on' if cam.pixel_snap else 'off'}  centre ({cx:.0f}, {cy:.0f})  "
                  f"cells {x1 - x0}x{y1 - y0}  coins {self.score}/{self.score + len(self.coins)} "
                  f"({self.shown} on screen)  {'shaking' if cam.is_shaking else ''}")
        font.draw(target, status, (12, 25), 13, DIM)
        if self.log:
            font.draw(target, self.log[-1][:56], (W - 400, 25), 13, TEXT)


def main():
    argv = sys.argv[1:]
    opts, use_gpu = demo.Options(argv), "--gpu" in argv
    font = bk.Font(demo.FONT_PATH)
    stats = demo.Stats(opts.log_stalls)
    pads = gp.Gamepads()
    game = Game()
    print(f"actions: {', '.join(game.ctl.names())}", flush=True)

    def frame(target):
        game.step(stats.tick(), pads)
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
        with bk.gpu.Window((W, H), "brightkiln tilemap (GPU)") as win:
            loop(win.events, win.flip, lambda: win.canvas, win.run, 0 if opts.fps is None else opts.fps)
    else:
        bk.display.set_mode((W, H), "brightkiln tilemap")
        loop(bk.event.get, bk.display.flip, bk.display.get_surface, bk.display.run, 60 if opts.fps is None else opts.fps)
        bk.display.quit()
    print("window closed", flush=True)
    print(f"ticks: {game.ticks}, coins: {game.score}", flush=True)
    game.close()
    pads.close()
    print(stats.summary())


if __name__ == "__main__":
    main()
