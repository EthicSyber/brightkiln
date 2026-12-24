"""Camera and tilemap demo: a scrolling platformer drawn from tile layers through a `brightkiln.camera.Camera`.

    python3 demos/tiles/tilemap_demo.py                 # software window, callback loop
    python3 demos/tiles/tilemap_demo.py --poll          # game-style polling loop instead
    python3 demos/tiles/tilemap_demo.py --gpu           # GPU window (either loop)

Walk with the arrows, A/D, the left stick or the d-pad; jump with Space, Z or the bottom face button. Zoom with = and
- (or the shoulder buttons, or the mouse wheel): the zoom keeps the point under the mouse where it is. P turns pixel
snapping on and off, B shows or hides the backgrounds, F1 (or the pad's View/Back button) the debug view (collision
rectangles and chunk edges), and a left click names the tile under the mouse. R resets; Esc quits. `--frames N` quits
after N frames; `--log-stalls` prints any long pause between frames; `--out FOLDER` opens no window: it plays
tilemap_demo.txt, a script of keys and clicks, and writes pictures and a log.

Cracked blocks crumble a moment after you stand on them and grow back a few seconds later (once you are out of the
way). Three sets of them: a bridge over a bottomless chasm, stepping stones over spikes, and part of a roof that drops
you into a hidden attic. Falling out of the level or touching spikes sends you back to the last checkpoint flag, and
every crumbled block grows back. A floating ledge near the start leads up to the platforms and over the rooftops.

How it is built: the level is a tile layer loaded from tile text (`tilemap_level.txt`, beside this file), with
flipped and turned tiles: grass underneath platforms (flipped top to bottom), grass on walls (quarter turns), corner
tiles mirrored four ways and one sign pointing four ways. A background layer (clouds and bushes) is built in code and
drawn faded, and cover layers hide the secret room and the attic until the player is inside, when they fade out and
are hidden. The tile set's sheet is drawn by the demo, so no image files are needed; its 16 x 16 frames stretch to
fill 32 x 32 cells.

The camera follows the player with a dead zone and a follow speed, is kept inside the level's `world_bounds`, zooms
about the mouse with `zoom_about`, and shakes when the player lands hard or dies (with a fixed seed, so the same
inputs give the same shake). Coins are sprites placed with `Camera.place`, which also says which ones are off screen
and can be skipped. Behind the level, a far layer of hills is drawn through `Camera.parallax(0.5, 0.5)` and distant
clouds are placed through `Camera.parallax(0.25, 0.25)`, so they scroll slower than the level; one parallax camera is
filled in again (`into=`) for each, every frame.

The level's solid tiles (crumbling blocks included) are kept in a `collide.World` as static rectangles by a
`tiles.TileCollider`, which merges them chunk by chunk. When a block crumbles or grows back the demo changes the cell,
calls `invalidate` and `sync`, and only that chunk's rectangles are replaced. While a block is about to fall it shivers
by flipping its tile, which leaves the cell just as solid, so the collider needs no rebuild for that. `owns` tells
whether the floor under the player is the level. The player is a kinematic body moved with move-and-slide, and the game
runs on a fixed 1/60 s step.

Particles (`brightkiln.particles`) add three one-shot effects, each made with `ParticleSet.spawn` and gone by itself
once its particles have died: dust puffs up from the player's feet on a landing (more the faster the fall), debris
tumbles out of a block as it crumbles and bounces on the tiles below (its config has ``collision="bounce"``, and the
dust set is updated with the level's `collide.World`), and a collected coin sparkles. Dust and debris are see-through
squares; the sparkle is drawn additive, so it glows. The sets are seeded from the demo's seed and made afresh on a
reset, so the same inputs give the same particles.
"""
import math
import os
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
FRAME = 16  # tile frames in the sheet are 16 x 16 pixels...
LEVEL_PATH = os.path.join(HERE, "tilemap_level.txt")
(GRASS, DIRT, BRICK, CORNER, SIGN, BUSH, CLOUD, COVER,
 CRUMBLE, SPIKES, FLAG, HILL_TOP, HILL) = range(13)  # frame numbers (tile id = frame + 1)
SOLID = {GRASS, DIRT, BRICK, CORNER, CRUMBLE}
SKY, BG, TEXT, DIM, GOLD, HOT = (110, 170, 230), (14, 16, 26), (235, 235, 245), (150, 160, 190), (255, 220, 90), (250, 120, 70)

RUN, GRAVITY, FALL_MAX, JUMP, JUMP_CUT, COYOTE = 230.0, 1500.0, 900.0, 600.0, 240.0, 0.08
HARD_LANDING = 650.0  # falling faster than this shakes the camera
PLAYER_SIZE = (20.0, 28.0)
START = (80.0, 590.0)
ZOOM_STEP, ZOOM_MIN, ZOOM_MAX = 1.25, 0.5, 4.0
DEAD_ZONE, FOLLOW_SPEED, SHAKE_SEED = (120.0, 80.0), 6.0, 2026
SECRET = (46, 12, 13, 7)  # the secret room's cells: x, y, width, height
ATTIC = (50, 9, 8, 2)  # the hidden attic's cells, under the crumbling part of its roof
FADE = 15  # opacity per tick
CHUNK = 16  # the collider's chunk size in cells
CRUMBLE_TICKS = 21  # a block stood on falls this many ticks later (0.35 s)...
REGROW_TICKS = 180  # ...and grows back this many ticks after that (3 s), once nothing is in the way
SHIVER = 3  # a crumbling block flips its tile every SHIVER ticks
FAR, DISTANT = (0.5, 0.5), (0.25, 0.25)  # parallax factors: the hills, the distant clouds
DUST_SPEED = 300.0  # landing faster than this puffs up dust
DISTANT_CLOUDS = [(-260, -60), (-40, 10), (180, -90), (420, -20), (640, -70), (860, 0), (1080, -50)]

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
    """The tile set's image: thirteen 16 x 16 frames in a 4 x 4 grid, drawn here. Each tile is lopsided on purpose, so
    flipped and turned copies look different."""
    s = bk.Surface((4 * FRAME, 4 * FRAME))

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
    at(CRUMBLE, 0, 0, 16, 16, (150, 112, 78))  # a cracked block, lopsided so its flips show as a shiver
    at(CRUMBLE, 0, 0, 16, 2, (180, 140, 100))
    for x, y, w, h in ((3, 2, 1, 6), (4, 7, 4, 1), (8, 7, 1, 5), (12, 3, 1, 4), (2, 11, 3, 1)):
        at(CRUMBLE, x, y, w, h, (92, 64, 44))
    for x in range(0, 16, 4):  # spikes along the bottom half
        at(SPIKES, x + 1, 12, 2, 4, (200, 200, 214))
        at(SPIKES, x + 1, 9, 1, 3, (230, 230, 240))
        at(SPIKES, x + 2, 9, 1, 3, (150, 150, 166))
    at(FLAG, 2, 1, 2, 15, (90, 70, 50))  # a pole and a pennant
    at(FLAG, 4, 2, 9, 5, (230, 70, 80))
    at(FLAG, 4, 7, 5, 2, (230, 70, 80))
    far, top = (88, 132, 168), (104, 150, 182)
    at(HILL_TOP, 0, 8, 16, 8, far)  # a rounded hill top, then plain hill below it
    at(HILL_TOP, 3, 4, 10, 4, far)
    at(HILL_TOP, 6, 2, 4, 2, far)
    at(HILL_TOP, 6, 2, 4, 1, top)
    at(HILL, 0, 0, 16, 16, far)
    return s


def make_coin():
    s = bk.Surface((12, 12))
    bk.draw.circle(s, (230, 170, 40), (6, 6), 6)
    bk.draw.circle(s, GOLD, (6, 6), 4)
    return s


def make_distant_cloud():
    s = bk.Surface((64, 22))
    for x, y, r in ((14, 14, 8), (28, 10, 10), (44, 12, 9), (54, 15, 7)):
        bk.draw.circle(s, (214, 230, 246), (x, y), r)
    bk.draw.rect(s, (214, 230, 246), (8, 14, 50, 8))
    return s


def dust_config(speed):
    """A puff of dust at the feet: more, and faster, the harder the landing."""
    return px.EmitterConfig(
        shape=("rect", PLAYER_SIZE[0], 2), rate=0, burst=min(30, 6 + int((speed - DUST_SPEED) / 25)), duration=0.02,
        direction=270, spread=150, speed=(30, 40 + speed / 8), gravity=(0, 260), drag=3.0, life=(0.3, 0.6),
        size_start=(3, 5), size_end=(1, 2), colors=[(214, 200, 176, 210), (170, 156, 136, 0)])


def debris_config(size):
    """Bits of a crumbling block, from anywhere in its cell, falling away and bouncing on whatever is below."""
    return px.EmitterConfig(
        shape=("rect", size, size), rate=0, burst=14, duration=0.02, direction=270, spread=120, speed=(40, 140),
        gravity=(0, 900), life=(0.6, 1.0), size_start=(4, 7), size_end=(3, 5),
        colors=[(180, 140, 100), (150, 112, 78), (92, 64, 44, 0)], collision="bounce", restitution=0.35,
        friction=0.4)


def sparkle_config():
    """A ring of gold glints where a coin was."""
    return px.EmitterConfig(
        shape=("ring", 8), rate=0, burst=16, duration=0.02, spread=360, speed=(20, 60), drag=2.0, life=(0.3, 0.6),
        size_start=(3, 4), size_end=(1, 1), colors=[(255, 245, 170, 255), (255, 200, 60, 0)])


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


def hills(level):
    """The far layer: a row of hills, drawn through a parallax camera at `FAR`. It starts left of world x 0 and runs
    past the level's width, so the hills fill the view at every zoom (a parallax view covers less of the world)."""
    layer = tiles.TileLayer(64, 10, level.tile_size)
    layer.offset = (-512.0, 192.0)
    for x in range(layer.width):
        h = 4 + (abs(x % 12 - 6) + abs((x * 5 + 3) % 8 - 4)) // 3  # 4 to 7 cells tall, bumpy
        layer.fill_rect(x, layer.height - h + 1, 1, h - 1, tiles.tile_id(HILL))
        layer.set(x, layer.height - h, tiles.tile_id(HILL_TOP))
    return layer


def cover(level, cells):
    """A layer that hides the room at `cells` (x, y, width, height) until the player is inside."""
    layer = tiles.TileLayer(level.width, level.height, level.tile_size)
    layer.fill_rect(*cells, tiles.tile_id(COVER))
    return layer


def flags(id):  # noqa: A002
    names = [n for n, bit in (("x", tiles.FLIP_X), ("y", tiles.FLIP_Y), ("d", tiles.DIAG)) if id & bit]
    return "".join(names) or "none"


class Game:
    """Everything but the window: the layers, the cameras, the World, the collider and the player. Tests drive it with
    made-up events and `step`."""

    def __init__(self):
        self.ctl = actions.Actions(DEFAULTS)
        self.world = co.World(128)
        self.cam = cm.Camera(VIEWPORT)
        self.pcam = cm.Camera(VIEWPORT)  # the parallax camera, filled in again for each backdrop every frame
        self.sheet, self.coin_image, self.cloud_image = make_sheet(), make_coin(), make_distant_cloud()
        self.tilesets = {}  # one TileSet per kind of target: "software", or each GPU context
        self.running, self.debug, self.log, self.said, self.mouse = True, False, [], [], None
        self.font = bk.Font.builtin()
        self.acc, self.ticks, self.wheel = 0.0, 0, 0.0
        self.level = tiles.TileLayer.load(LEVEL_PATH)
        self.say(f"level: {self.level.width}x{self.level.height} cells of {self.level.tile_size[0]:.0f}")
        ids, w = self.level.tiles(), self.level.width
        self.crumbles = {(i % w, i // w): v for i, v in enumerate(ids) if tiles.tile_frame(v) == CRUMBLE}
        self.bg, self.far = background(self.level), hills(self.level)
        self.cover, self.attic_cover = cover(self.level, SECRET), cover(self.level, ATTIC)
        self.rooms = [(self.cell_block(SECRET), self.cover, "found the secret room"),
                      (self.cell_block(ATTIC), self.attic_cover, "found the hidden attic")]
        self.walls = self.dust = self.sparkle = None
        self.reset()

    def close(self):
        for o in (self.walls, self.world, self.ctl, self.cam, self.pcam, self.level, self.bg, self.far, self.cover,
                  self.attic_cover, self.dust, self.sparkle):
            o.close()

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)
        del self.log[:-3]
        self.said.append(line)

    def cell_block(self, cells):
        """The world rectangle of a block of cells (x, y, width, height)."""
        x, y, w, h = cells
        tw, th = self.level.tile_size
        return co.Rect(x * tw, y * th, w * tw, h * th)

    def reset(self):
        for (x, y), id in self.crumbles.items():  # noqa: A001
            self.level.set(x, y, id)
        self.crumbling, self.gone = {}, {}  # cell -> ticks left: until it falls, until it grows back
        w = self.world
        w.clear()  # this also removes the old collider's bodies, so a new collider starts afresh
        if self.walls:
            self.walls.close()
        self.walls = tiles.TileCollider(self.level, SOLID, CHUNK)
        self.walls.sync(self.level, w)
        for fx in (self.dust, self.sparkle):
            if fx is not None:
                fx.close()
        self.dust = px.ParticleSet(seed=SHAKE_SEED)  # dust and debris: see-through squares
        self.sparkle = px.ParticleSet(seed=SHAKE_SEED + 1)  # coin glints: additive discs
        sx, sy = START
        self.player = w.add(co.Rect(sx - PLAYER_SIZE[0] / 2, sy - PLAYER_SIZE[1] / 2, *PLAYER_SIZE), "kinematic")
        self.vel, self.grounded, self.coyote, self.landings = (0.0, 0.0), False, 0.0, 0
        self.checkpoint, self.deaths = START, 0
        self.coins = [(160, 365), (380, 460), (620, 365), (900, 270), (1120, 365), (1280, 430), (736, 655),
                      (976, 560), (1500, 590), (1600, 590), (1700, 590), (1800, 590), (1776, 336)]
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
        for _, layer, _ in self.rooms:
            layer.opacity, layer.visible = 255, True
        self.show_backgrounds(True)
        self.say(f"start: {len(self.walls.rects())} solid rectangles from the level's tiles")

    def place(self, x, y):
        """Puts the player's centre at (x, y), standing still (tests use it)."""
        self.player.position = (x, y)
        self.vel, self.grounded, self.coyote = (0.0, 0.0), False, 0.0

    def show_backgrounds(self, shown):
        self.bg.visible = self.far.visible = shown

    def backdrop(self, factors):
        """The parallax camera for a backdrop that scrolls `factors` times as fast as the level."""
        return self.cam.parallax(*factors, into=self.pcam)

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
            self.show_backgrounds(not self.bg.visible)
            self.say(f"backgrounds {'shown' if self.bg.visible else 'hidden'}")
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
            if not self.grounded and vy > DUST_SPEED:
                self.puff(vy)
            self.grounded, vy = True, 0.0
            if any(self.walls.owns(h.id) for h in r.hits):  # standing on the level, not on something else
                self.stand()
        else:
            self.grounded = False
        if r.on_ceiling and vy < 0:
            vy = 0.0
        self.slide((vx * STEP, 0.0))
        self.vel = (vx, vy)
        self.collect()
        self.crumble()
        self.hazards()
        self.fade_covers()
        self.cam.follow(self.player.position)
        self.cam.update(STEP)
        self.dust.update(STEP, self.world)  # debris bounces on the level's tiles (and the player); dust passes through
        self.sparkle.update(STEP)

    def puff(self, speed):
        """Dust from the player's feet on a landing."""
        b = self.player.shape.aabb()
        self.dust.spawn(dust_config(speed), (b.x + b.w / 2, b.y + b.h))

    def particle_count(self):
        return self.dust.particle_count() + self.sparkle.particle_count()

    def slide(self, motion):
        r = self.world.move_and_slide(self.player, motion)
        x, y = self.player.position
        self.player.position = (x + r.delta[0], y + r.delta[1])
        return r

    def cells_touching(self, rect):
        """The cells (x, y) that world rectangle `rect` overlaps, inside the level."""
        tw, th = self.level.tile_size
        x0, x1 = max(0, math.floor(rect.x / tw)), min(self.level.width, math.ceil((rect.x + rect.w) / tw))
        y0, y1 = max(0, math.floor(rect.y / th)), min(self.level.height, math.ceil((rect.y + rect.h) / th))
        return [(x, y) for y in range(y0, y1) for x in range(x0, x1)]

    def stand(self):
        """Starts the crumbling blocks under the player's feet."""
        b = self.player.shape.aabb()
        for cell in self.cells_touching(co.Rect(b.x + 0.5, b.y + b.h, b.w - 1.0, 1.0)):
            if cell in self.crumbles and cell not in self.crumbling and cell not in self.gone:
                self.crumbling[cell] = CRUMBLE_TICKS

    def crumble(self):
        """Counts down the crumbling and fallen blocks; changed cells are invalidated and synced, once per tick."""
        changed = False
        for cell in sorted(self.crumbling):  # sorted: the same order every run
            left = self.crumbling[cell] - 1
            if left > 0:
                self.crumbling[cell] = left
                # a shiver: the tile flips, which changes how it looks but not that it is solid, so no invalidate
                self.level.set(*cell, tiles.tile_id(CRUMBLE, flip_x=left // SHIVER % 2 == 1))
                continue
            del self.crumbling[cell]
            self.level.set(*cell, 0)
            self.walls.invalidate(*cell)
            self.gone[cell] = REGROW_TICKS
            self.dust.spawn(debris_config(self.level.tile_size[0]), self.level.cell_rect(*cell).center)
            changed = True
        body = self.player.shape.aabb()
        for cell in sorted(self.gone):
            left = self.gone[cell] - 1
            if left > 0 or self.level.cell_rect(*cell).overlaps(body):  # it waits for the player to move away
                self.gone[cell] = max(left, 0)
                continue
            del self.gone[cell]
            self.level.set(*cell, self.crumbles[cell])
            self.walls.invalidate(*cell)
            changed = True
        if changed:
            self.walls.sync(self.level, self.world)

    def hazards(self):
        """Falling out of the level or touching spikes means a respawn; a flag is a checkpoint."""
        body = self.player.shape.aabb()
        if body.y > self.level.world_bounds.max[1]:
            self.die("fell into the chasm")
            return
        tw, th = self.level.tile_size
        for x, y in self.cells_touching(body):
            frame = tiles.tile_frame(self.level.get(x, y))
            if frame == SPIKES and co.Rect(x * tw, y * th + th / 2, tw, th / 2).overlaps(body):  # the points
                self.die("ouch, spikes")
                return
            if frame == FLAG:
                spot = ((x + 0.5) * tw, START[1])
                if spot != self.checkpoint:
                    self.checkpoint = spot
                    self.say(f"checkpoint at cell ({x}, {y})")

    def die(self, why):
        """Back to the last checkpoint, with every crumbled block grown back."""
        self.deaths += 1
        self.say(f"{why}! back to the checkpoint")
        for cell in sorted(set(self.crumbling) | set(self.gone)):
            self.level.set(*cell, self.crumbles[cell])
            self.walls.invalidate(*cell)
        self.crumbling, self.gone = {}, {}
        self.walls.sync(self.level, self.world)
        self.place(*self.checkpoint)
        self.cam.center = self.checkpoint
        self.cam.shake(6.0, 0.3, 24)

    def land(self, speed):
        """A hard landing: the harder, the bigger the shake."""
        self.landings += 1
        amplitude = min(12.0, (speed - HARD_LANDING) / 25.0 + 3.0)
        self.cam.shake(amplitude, 0.35, 24)
        self.say(f"thump! landed at {speed:.0f} px/s, shake {amplitude:.1f} px")

    def collect(self):
        p = self.player.shape
        kept = [c for c in self.coins if not p.overlaps(co.Circle(c, 6))]
        for c in self.coins:
            if c not in kept:
                self.sparkle.spawn(sparkle_config(), c)
        if len(kept) < len(self.coins):
            self.score += len(self.coins) - len(kept)
            self.coins = kept
            self.say(f"coin! {self.score} of {self.score + len(kept)}")

    def fade_covers(self):
        """A cover fades out while the player is in its room, then is hidden; it comes back outside."""
        for room, layer, found in self.rooms:
            inside = room.contains_point(self.player.position)
            a = layer.opacity
            a = max(0, a - FADE) if inside else min(255, a + FADE)
            layer.opacity = a
            if layer.visible != (a > 0):
                layer.visible = a > 0
                if not layer.visible:
                    self.say(found)

    # ---- drawing (the same calls on a Surface or a gpu.Canvas)

    def tileset(self, target):
        """The tile set and sprites for `target`: Surfaces for a Surface, gpu.Images of its context for a canvas."""
        key = "software" if isinstance(target, bk.Surface) else id(target.context)
        if key not in self.tilesets:
            images = (self.sheet, self.coin_image, self.cloud_image)
            if key != "software":
                images = tuple(target.context.image(i) for i in images)
            self.tilesets[key] = (tiles.TileSet(images[0], (FRAME, FRAME)), *images[1:])
        return self.tilesets[key]

    def state(self):
        """Where everything is, for a script's log."""
        (x, y), (cx, cy), (ox, oy) = self.player.position, self.cam.center, self.cam.origin
        blocks = " ".join(f"{x},{y}:{left}" for (x, y), left in sorted((self.crumbling | self.gone).items()))
        fades = ", ".join(str(layer.opacity) for _, layer, _ in self.rooms)
        return (f"tick {self.ticks}: player {x:.3f}, {y:.3f} moving {self.vel[0]:.2f}, {self.vel[1]:.2f} "
                f"{'on the ground' if self.grounded else 'in the air'}, camera {cx:.3f}, {cy:.3f} from {ox:.3f}, {oy:.3f} "
                f"zoom {self.cam.zoom:.4f}, coins {self.score}, deaths {self.deaths}, blocks [{blocks}], covers {fades}, "
                f"particles {self.particle_count()}, solids {len(self.walls.rects())}, "
                f"running: {'yes' if self.running else 'no'}")

    def word(self, word, rest):
        """The script's own word, `place X Y`: puts the player there, and the camera with it."""
        if word != "place":
            raise ValueError(f"the script has a word this demo does not know: {word}")
        self.place(*(float(v) for v in rest.split()))
        self.cam.center = self.player.position

    def draw(self, target, font=None, t=None):
        font = font or self.font
        t = self.ticks * STEP if t is None else t
        tileset, coin, cloud = self.tileset(target)
        cam = self.cam
        target.set_clip(None)
        target.fill(BG)
        target.set_clip(cam.viewport)  # everything seen through the camera stays in its viewport
        target.fill(SKY)
        if self.far.visible:
            distant = self.backdrop(DISTANT)  # sprites placed through a parallax camera
            for c in DISTANT_CLOUDS:
                placed = distant.place(cloud, c, pivot="center")
                if placed:
                    dest, options = placed
                    target.blit(cloud, dest, **options)
            target.draw_tiles(self.far, tileset, self.backdrop(FAR))  # the same camera, filled in again
        target.draw_tiles(self.bg, tileset, cam)
        target.draw_tiles(self.level, tileset, cam)
        target.draw_particles(self.dust, px.Style(shape="square"), cam)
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
        target.draw_particles(self.sparkle, px.Style(shape="disc", blend="add"), cam)
        for _, layer, _ in self.rooms:
            target.draw_tiles(layer, tileset, cam)
        if self.debug:
            self.draw_debug(target)
        target.set_clip(None)
        self.draw_hud(target, font)

    def draw_debug(self, target):
        cam = self.cam
        seen = cam.visible_world
        size = CHUNK * self.level.tile_size[0]
        b = self.level.world_bounds
        for i in range(1, math.ceil(b.w / size)):  # the collider's chunk edges: rectangles never cross them
            x0, y0 = cam.world_to_screen((i * size, b.y))
            x1, y1 = cam.world_to_screen((i * size, b.max[1]))
            bk.draw.line(target, DIM, (demo.half_up(x0), demo.half_up(y0)), (demo.half_up(x1), demo.half_up(y1)))
        for r in self.walls.rects():
            if r.overlaps(seen):
                bk.draw.rect(target, HOT, cam.world_rect_to_screen(r), 1)
        cx, cy = cam.center
        dw, dh = cam.dead_zone
        bk.draw.rect(target, GOLD, cam.world_rect_to_screen((cx - dw / 2, cy - dh / 2, dw, dh)), 1)
        tx, ty = cam.world_to_screen(cam.target or cam.center)
        bk.draw.circle(target, GOLD, (int(tx), int(ty)), 3)

    def draw_hud(self, target, font):
        font.draw(target, "move: arrows/A/D   jump: Space/Z   zoom: = - wheel   snap: P   backgrounds: B   "
                          "debug: F1   inspect: click   reset: R", (12, 6), 13, GOLD)
        cam = self.cam
        x0, y0, x1, y1 = self.level.cells_in(cam.visible_world)
        cx, cy = cam.center
        status = (f"zoom {cam.zoom:.2f}  snap {'on' if cam.pixel_snap else 'off'}  centre ({cx:.0f}, {cy:.0f})  "
                  f"cells {x1 - x0}x{y1 - y0}  coins {self.score}/{self.score + len(self.coins)} "
                  f"({self.shown} on screen)  deaths {self.deaths}  particles {self.particle_count()}  {'shaking' if cam.is_shaking else ''}")
        font.draw(target, status, (12, 25), 13, DIM)
        if self.log:
            font.draw(target, self.log[-1][:48], (W - 330, 25), 13, TEXT)


def main():
    argv = sys.argv[1:]
    opts, use_gpu = demo.Options(argv), "--gpu" in argv
    if opts.out:
        golden, game = demo.Golden(opts.out), Game()
        demo.play(golden, demo.read_text(demo.beside(__file__, "tilemap_demo.txt")), game, (W, H))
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
