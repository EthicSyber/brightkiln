"""Collision and physics demo: a platformer and a top-down room in a `brightkiln.collide.World`, with a debug view.

    python3 demos/collision/collide_demo.py                 # software window, callback loop, platformer
    python3 demos/collision/collide_demo.py --poll          # game-style polling loop instead
    python3 demos/collision/collide_demo.py --gpu           # GPU window (either loop)
    python3 demos/collision/collide_demo.py --top-down      # start in the top-down room

Platformer: walk with the arrows, A/D, the left stick or the d-pad; jump with Space, Z or the bottom face button; the
30 degree slope can be climbed, the 60 degree one cannot; the low block is a ceiling; ride the moving platform.
Top-down: move in eight directions and slide along walls, round pillars and angled blocks, and through the corridor.
In both: fire a bullet (a swept cast) with X or the left face button; the mouse casts a ray from the player; F1 or
the pad's View/Back button turns the debug view on and off; Tab or Menu/Start switches between the two; R resets;
Esc quits. `--frames N` quits after N frames; `--log-stalls` prints any long pause between frames;
`--out FOLDER` opens no window: it plays collide_demo.txt, a script of keys and clicks, and writes pictures and a log.
Physics: B or the right face button drops a crate or a ball (in turn) that falls, bounces and stacks; walk into
them to push them, shoot them to knock them about. Collect the coins: they are sensors, which report the player
touching them but push nothing.

How it is built: the level is static bodies (the moving platform a kinematic one) in a World, and crates and balls
are dynamic bodies. The player is a kinematic body moved with move-and-slide, as a character should be, then given
the velocity of that move so the World's solver pushes the crates it walks into. Layers keep things apart: the
player's slide only sees the level layer, so it walks through crates and coins; coins only notice the player; bullets
see the level and crates, not coins or the player.

The debug view shows the grid cells in use, every shape's outline (gold while the player touches it), contacts
between overlapping level shapes (normal arrow and depth), the World's contacts between bodies (blue arrows), what
the player's last move hit (point and normal), the ray and the bullets' hits, and the player's floor, wall and
ceiling flags. The game runs on a fixed 1/60 s step, so the same inputs give the same game.
"""
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]
import brightkiln as bk
import demo_common as demo
from brightkiln import actions
from brightkiln import collide as co
from brightkiln import gamepad as gp

W, H = 960, 600
STEP = 1 / 60
CELL = 64
BG, CELLS, TEXT, DIM, GOLD, HOT = (14, 16, 26), (34, 40, 60), (235, 235, 245), (140, 150, 180), (255, 220, 90), (250, 120, 70)
# What each body is, kept as its number of yours (`Body.data`).
SOLID, PLATFORM, ROCK, PLAYER, CRATE, BALL, COIN = 1, 2, 3, 4, 5, 6, 7
FILL = {SOLID: (56, 66, 96), PLATFORM: (60, 130, 120), ROCK: (110, 90, 120), PLAYER: (240, 170, 60),
        CRATE: (170, 110, 60), BALL: (90, 170, 220), COIN: GOLD}
# Collision layers (one bit each): who meets whom is decided by each body's layer and mask.
LEVEL, HERO, CRATES, PICKUPS = 1, 2, 4, 8

# Platformer tuning, in pixels and seconds.
RUN, GRAVITY, FALL_MAX, JUMP, JUMP_CUT, COYOTE, SNAP = 260.0, 1500.0, 900.0, 640.0, 260.0, 0.08, 8.0
WALK = 240.0  # top-down speed
BULLET_SPEED, BULLET_R, BULLET_LIFE = 900.0, 4.0, 1.5
FLOOR_COS = math.cos(math.radians(45.0))  # the slide's default floor_max_angle
BULLET_PUSH = 260.0  # the speed a bullet knocks into a crate or ball
MAX_DROPPED, DROP_SIZE, TOP_DOWN_DRAG = 24, 14.0, 0.94

DEFAULTS = """\
axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down
button jump = key space, key z, pad south
button fire = key x, mouse left, pad west
button drop = key b, pad east
button debug = key f1, pad back
button mode = key tab, pad start
button reset = key r, pad north
button quit = key escape
"""


def ip(p):
    """A point rounded to whole pixels, for drawing."""
    return (int(math.floor(p[0] + 0.5)), int(math.floor(p[1] + 0.5)))


def platformer_level():
    """(shape, kind) pairs; the moving platform comes first."""
    return [
        (co.Rect(180, 330, 110, 18), PLATFORM),
        (co.Rect(0, 540, W, 60), SOLID),  # ground
        (co.Rect(0, 0, 20, 540), SOLID),  # left wall
        (co.Rect(W - 20, 0, 20, 540), SOLID),  # right wall
        (co.Rect(60, 430, 140, 18), SOLID),  # ledge
        (co.Rect(300, 430, 160, 20), SOLID),  # low block: a ceiling for whoever stands under it
        (co.Polygon([(560, 540), (733, 440), (813, 440), (813, 540)]), SOLID),  # 30 degree slope and a plateau
        (co.Polygon([(850, 540), (908, 440), (940, 440), (940, 540)]), SOLID),  # 60 degree slope: too steep
        (co.Circle((380, 410), 22), ROCK),  # a boulder sunk into the low block: a contact with depth
        (co.Polygon.regular((520, 250), 30, 6, 15), ROCK),
        (co.Segment((600, 200), (760, 250)), SOLID),  # a beam with no thickness
    ]


def topdown_level():
    return [
        (co.Rect(600, 150, 60, 60), PLATFORM),  # the moving block
        (co.Rect(0, 0, W, 20), SOLID),
        (co.Rect(0, H - 20, W, 20), SOLID),
        (co.Rect(0, 20, 20, H - 40), SOLID),  # the side walls only touch the others: contacts of depth 0
        (co.Rect(W - 20, 20, 20, H - 40), SOLID),
        (co.Circle((250, 180), 34), ROCK),
        (co.Circle((330, 420), 26), ROCK),
        (co.Polygon.rotated_rect((480, 300), (120, 40), 30), SOLID),
        (co.Polygon.regular((270, 430), 40, 6), ROCK),  # sunk into the pillar beside it
        (co.Rect(720, 260, 220, 40), SOLID),  # the corridor: these two walls, 44 px apart
        (co.Rect(720, 344, 220, 40), SOLID),
        (co.Polygon([(560, 470), (660, 430), (700, 520), (600, 560)]), SOLID),
        (co.Segment((80, 80), (200, 120)), SOLID),
    ]


def coins(mode):
    """Where the coins are: in the open, each reachable."""
    if mode == "platformer":
        return [(130, 400), (250, 290), (690, 410), (924, 410), (680, 190)]
    return [(150, 300), (450, 150), (830, 322), (450, 500), (820, 500)]


class Game:
    """Everything but the window: the World, the player, bullets and the debug view. Tests drive it with made-up
    events and `step`."""

    def __init__(self, mode="platformer"):
        self.ctl = actions.Actions(DEFAULTS)
        self.world = co.World(CELL)
        self.running, self.debug, self.log, self.said, self.mouse = True, True, [], [], None
        self.font = bk.Font.builtin()
        self.acc, self.ticks = 0.0, 0
        self.load(mode)

    def close(self):
        self.world.close()
        self.ctl.close()

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)
        del self.log[:-3]
        self.said.append(line)

    # ---- setting up

    def load(self, mode):
        self.mode = mode
        w = self.world
        w.clear()  # ids keep counting up: an old id never names a new body
        w.gravity = (0.0, 980.0) if mode == "platformer" else (0.0, 0.0)  # seen from above nothing falls
        level = platformer_level() if mode == "platformer" else topdown_level()
        # The level is static bodies; the moving platform is kinematic: it moves by the velocity we give it and
        # carries (and shoves) crates, but nothing pushes it back.
        self.level = [w.add(s, "kinematic" if i == 0 else "static", layer=LEVEL, data=kind)
                      for i, (s, kind) in enumerate(level)]
        self.platform, self.plat_t, self.plat_delta = self.level[0], 0.0, (0.0, 0.0)
        # The player is kinematic too: moved by move-and-slide, never by the solver. It is on its own layer and meets
        # everything (crates and coins see it), but its slide asks only for LEVEL, so it walks through crates.
        shape = co.Rect(288, 480, 24, 36) if mode == "platformer" else co.Circle((90, 300), 14)
        self.player = w.add(shape, "kinematic", layer=HERO, data=PLAYER)
        # Coins are sensors on their own layer that only notice the player: they report it touching and push nothing.
        self.coins = [w.add(co.Circle(c, 10), "static", sensor=True, layer=PICKUPS, mask=HERO, data=COIN)
                      for c in coins(mode)]
        self.score, self.dropped, self.drops = 0, [], 0
        self.vel, self.facing = (0.0, 0.0), (1.0, 0.0)
        self.grounded, self.ground_id, self.coyote = False, 0, 0.0
        self.on_floor = self.on_wall = self.on_ceiling = False
        self.floor_normal, self.hits, self.touching = None, [], set()
        self.bullets, self.sparks, self.last_bullet_hit = [], [], None
        self.say(f"mode: {mode}")

    def place(self, x, y):
        """Puts the player's center at (x, y), standing still (tests use it)."""
        self.player.position = (x, y)
        self.vel, self.grounded, self.coyote = (0.0, 0.0), False, 0.0

    def shape(self):
        return self.player.shape

    def move_player(self, d):
        x, y = self.player.position
        self.player.position = (x + d[0], y + d[1])

    # ---- input and the fixed step

    def handle(self, e):
        if e.type == bk.QUIT:
            self.running = False
        elif e.type == bk.MOUSEMOTION:
            self.mouse = e.pos
        self.ctl.handle(e)
        return self.running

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
        if c.pressed("mode"):
            self.load("topdown" if self.mode == "platformer" else "platformer")
        if c.pressed("reset"):
            self.load(self.mode)
        jump, cut, fire, drop = c.pressed("jump"), c.released("jump"), c.pressed("fire"), c.pressed("drop")
        self.acc = min(self.acc + dt, 0.25)
        while self.acc >= STEP - 1e-9:
            self.acc -= STEP
            self.tick(jump, cut, fire, drop)
            jump = cut = fire = drop = False  # an edge counts once, in the first tick

    def tick(self, jump, cut, fire, drop):
        self.ticks += 1
        plat0, player0 = self.platform.position, self.player.position
        self.move_platform()
        self.hits, self.touching = [], set()
        if self.mode == "platformer":
            self.tick_platformer(jump, cut)
        else:
            self.tick_topdown()
        if drop:
            self.drop()
        self.step_world(((self.platform, plat0), (self.player, player0)))
        if fire:
            self.fire()
        self.tick_bullets()
        self.sparks = [(p, n, life - STEP) for p, n, life in self.sparks if life > STEP]

    # ---- the World: crates, balls and coins

    def step_world(self, moved):
        """One fixed step of the World. The kinematic bodies were already moved to where the game wants them; for the
        step they go back to where they started and get the velocity of that move, so the solver sees them coming and
        pushes crates out of their way. Afterwards they are put exactly where the game moved them."""
        ends = []
        for body, start in moved:
            end = body.position
            body.position = start
            body.velocity = ((end[0] - start[0]) / STEP, (end[1] - start[1]) / STEP)
            ends.append((body, end))
        self.world.step_once()
        for body, end in ends:
            body.position = end
        for e in self.world.events():
            other = e.b if e.a == self.player else e.a if e.b == self.player else None
            if e.begin and other is not None and other.data == COIN:
                other.remove()
                self.coins.remove(other)
                self.score += 1
                self.say(f"coin! {self.score} of {self.score + len(self.coins)}")
        kept = []
        for b in self.dropped:
            if b.position[1] > H + 200:  # pushed out of the level somehow: let it go
                b.remove()
                continue
            if self.mode != "platformer":  # nothing slows things seen from above, so the demo adds some drag
                vx, vy = b.velocity
                b.velocity = (vx * TOP_DOWN_DRAG, vy * TOP_DOWN_DRAG) if vx * vx + vy * vy > 1.0 else (0.0, 0.0)
            kept.append(b)
        self.dropped = kept

    def drop(self):
        """Drops a crate or a ball (in turn): from the top above the player, or thrown ahead of it seen from above."""
        x, y = self.player.position
        ball = self.drops % 2 == 1
        if self.mode == "platformer":
            at, velocity = (min(max(x, 40.0), W - 40.0), 40.0), (0.0, 0.0)
        else:
            fx, fy = self.facing
            at, velocity = (x + fx * 36, y + fy * 36), (fx * 320, fy * 320)
        s = DROP_SIZE
        shape = co.Circle(at, s) if ball else co.Rect(at[0] - s, at[1] - s, 2 * s, 2 * s)
        if self.world.query_shape(shape, mask=LEVEL | CRATES):
            self.say("no room to drop anything there")
            return
        if len(self.dropped) >= MAX_DROPPED:
            self.dropped.pop(0).remove()  # the oldest goes
        self.dropped.append(self.world.add(
            shape, velocity=velocity, restitution=0.6 if ball else 0.2, friction=0.2 if ball else 0.6,
            layer=CRATES, mask=LEVEL | HERO | CRATES, data=BALL if ball else CRATE))
        self.drops += 1
        self.say(f"dropped a {'ball' if ball else 'crate'} ({len(self.dropped)} about)")

    def move_platform(self):
        """The moving platform (or block) goes to and fro on a sine; whoever stands on it is carried below."""
        self.plat_t += STEP
        if self.mode == "platformer":
            x = 180 + 145 * (1 - math.cos(self.plat_t * 0.9))
            d = (x - self.platform.shape.x, 0.0)
        else:
            y = 150 + 100 * (1 - math.cos(self.plat_t * 1.1))
            d = (0.0, y - self.platform.shape.y)
        px, py = self.platform.position
        self.platform.position = (px + d[0], py + d[1])
        self.plat_delta = d

    def slide(self, motion):
        """One move_and_slide of the player against the level only, remembering what it hit; the body is moved here,
        not by the slide."""
        r = self.world.move_and_slide(self.player, motion, mask=LEVEL)
        self.move_player(r.delta)
        self.hits += r.hits
        self.touching.update(h.id for h in r.hits)
        return r

    def tick_platformer(self, jump, cut):
        vx = self.ctl.value("move_x") * RUN
        if vx:
            self.facing = (1.0 if vx > 0 else -1.0, 0.0)
        vy = self.vel[1]
        if self.grounded and self.ground_id == self.platform.id and self.plat_delta != (0.0, 0.0):
            self.slide(self.plat_delta)  # ride the platform (a wall in the way stops the ride)
        self.coyote = COYOTE if self.grounded else max(0.0, self.coyote - STEP)
        if jump and self.coyote > 0:
            vy, self.grounded, self.coyote = -JUMP, False, 0.0
            self.say("jump")
        if cut and vy < -JUMP_CUT:
            vy = -JUMP_CUT  # let go early for a short hop
        floor = ceiling = False
        normal = None
        if not self.grounded:
            # In the air, the fall moves on its own, so on a slope too steep to stand on it slides down the slope.
            vy = min(vy + GRAVITY * STEP, FALL_MAX)
            r = self.slide((0.0, vy * STEP))
            vy = r.clip((0.0, vy))[1]
            floor, ceiling, normal = r.on_floor, r.on_ceiling, r.floor_normal
            if floor and vy >= 0:
                self.grounded, vy = True, 0.0
                self.ground_id = next(h.id for h in r.hits if h.normal == normal)
            if ceiling:
                self.say("bumped a ceiling")
            wall = r.on_wall
        else:
            wall = False
        # The walk: a slide may carry the player up a slope it counts as floor; up anything steeper it stops dead.
        before = self.shape()
        r = self.slide((vx * STEP, 0.0))
        if r.delta[1] < 0 and not r.on_floor:
            self.player.shape = before
            self.stop_at((vx * STEP, 0.0))
        wall = wall or r.on_wall
        if self.grounded:
            # Keep to the ground: a cast straight down, so standing on a slope never creeps down it, and walking down
            # one follows it.
            hit = self.world.cast(self.shape(), (0.0, SNAP), ignore=self.player, mask=LEVEL)
            if hit and hit[1].normal[1] <= -FLOOR_COS and not hit[1].start_overlap:
                self.move_player((0.0, max(0.0, SNAP * hit[1].t - 0.01)))
                floor, normal, self.ground_id = True, hit[1].normal, hit[0].id
                self.touching.add(hit[0].id)
                vy = 0.0
            else:
                self.grounded, floor, normal = False, False, None  # walked off an edge: fall from the next step
        self.vel = (vx, vy)
        self.on_floor, self.on_wall, self.on_ceiling, self.floor_normal = floor, wall, ceiling, normal

    def stop_at(self, motion):
        """Moves the player along `motion` until it would touch something, without sliding."""
        hit = self.world.cast(self.shape(), motion, ignore=self.player, mask=LEVEL)
        if hit is None:
            self.move_player(motion)
            return
        n = demo.length(*motion)
        t = max(0.0, hit[1].t - 0.01 / n) if n else 0.0
        self.move_player((motion[0] * t, motion[1] * t))
        self.touching.add(hit[0].id)

    def tick_topdown(self):
        mx, my = self.ctl.vector("move_x", "move_y")
        n = demo.length(mx, my)
        if n:
            self.facing = (mx / n, my / n)
        if n > 1:
            mx, my = mx / n, my / n  # a diagonal is no faster
        self.vel = (mx * WALK, my * WALK)
        # Seen from above there is no floor or ceiling: every hit is a wall, whatever its direction.
        r = self.slide((self.vel[0] * STEP, self.vel[1] * STEP))
        self.on_floor = self.on_ceiling = False
        self.on_wall, self.floor_normal = bool(r.hits), None

    # ---- bullets: swept casts, so a fast bullet never skips through a thin wall; their mask leaves out coins and
    # the player, so they fly through both

    def fire(self):
        if len(self.bullets) >= 8:
            return
        c, (fx, fy) = self.shape().center, self.facing
        n = demo.length(fx, fy) or 1.0
        self.bullets.append([c, (fx / n * BULLET_SPEED, fy / n * BULLET_SPEED), BULLET_LIFE])

    def tick_bullets(self):
        kept = []
        for pos, v, life in self.bullets:
            motion = (v[0] * STEP, v[1] * STEP)
            hit = self.world.cast(co.Circle(pos, BULLET_R), motion, mask=LEVEL | CRATES)
            if hit is not None:
                body, h = hit
                self.last_bullet_hit = body
                self.sparks.append((h.point, h.normal, 0.5))
                if body.kind == "dynamic":  # knock it along the bullet's path, the same for light or heavy
                    s = BULLET_PUSH * body.mass / BULLET_SPEED
                    body.apply_impulse((v[0] * s, v[1] * s))
                self.say(f"bullet hit body {body.id} at t={h.t:.2f}")
            elif life > STEP:
                kept.append([(pos[0] + motion[0], pos[1] + motion[1]), v, life - STEP])
        self.bullets = kept

    def ray(self):
        """The mouse ray: (start, end, hit or None)."""
        if self.mouse is None:
            return None
        start = self.shape().center
        found = self.world.raycast(start, self.mouse, mask=LEVEL | CRATES)
        return start, self.mouse, found

    # ---- drawing (the same calls on a Surface or a gpu.Canvas)

    def state(self):
        """Where everything is, for a script's log."""
        x, y = self.player.position
        about = " ".join(f"{b.position[0]:.2f},{b.position[1]:.2f}" for b in self.dropped)
        flags = "".join(name for name, on in (("f", self.on_floor), ("w", self.on_wall), ("c", self.on_ceiling)) if on)
        return (f"tick {self.ticks} {self.mode}: player {x:.3f}, {y:.3f} moving {self.vel[0]:.2f}, {self.vel[1]:.2f} "
                f"touching [{flags}] hits {len(self.hits)}, coins {self.score}, bodies {len(self.world)}, "
                f"dropped [{about}], running: {'yes' if self.running else 'no'}")

    def draw(self, target, font=None):
        font = font or self.font
        target.fill(BG)
        if self.debug:
            self.draw_cells(target)
        for b in self.world:
            self.draw_shape(target, b.shape, FILL[b.data], 0)
        for pos, _, _ in self.bullets:
            bk.draw.circle(target, (255, 250, 220), ip(pos), int(BULLET_R))
        for p, nrm, life in self.sparks:
            a = int(255 * min(1.0, life * 2))
            bk.draw.circle(target, (255, 200, 90, a), ip(p), 6, 2)
            bk.draw.line(target, (255, 200, 90, a), ip(p), ip((p[0] + nrm[0] * 18, p[1] + nrm[1] * 18)), 2)
        if self.debug:
            self.draw_debug(target, font)
        keys = "platformer   move   jump: Space/Z/A" if self.mode == "platformer" else "top-down   move"
        font.draw(target, f"{keys}   fire: X/click   drop: B   ray: mouse   debug: F1   switch: Tab   reset: R",
                  (28, 26), 14, GOLD)
        font.draw(target, f"coins {self.score}/{self.score + len(self.coins)}", (W - 120, 26), 14, GOLD)
        for i, line in enumerate(self.log):
            font.draw(target, line[:60], (W - 330, 64 + i * 16), 13, (190, 200, 230))

    def draw_shape(self, target, s, color, width):
        if isinstance(s, co.Rect):
            x0, y0 = ip(s.min)
            x1, y1 = ip(s.max)
            bk.draw.rect(target, color, (x0, y0, x1 - x0, y1 - y0), width)
        elif isinstance(s, co.Circle):
            bk.draw.circle(target, color, ip(s.center), int(s.radius + 0.5), width)
        elif isinstance(s, co.Polygon):
            bk.draw.polygon(target, color, [ip(p) for p in s.points], width)
        else:
            bk.draw.line(target, color, ip(s.a), ip(s.b), max(width, 3))

    def draw_cells(self, target):
        """Each grid cell a body's box reaches."""
        cells = set()
        for b in self.world:
            box = b.shape.aabb()
            for cx in range(math.floor(box.x / CELL), math.floor(box.max[0] / CELL) + 1):
                for cy in range(math.floor(box.y / CELL), math.floor(box.max[1] / CELL) + 1):
                    cells.add((cx, cy))
        for cx, cy in sorted(cells):
            bk.draw.rect(target, CELLS, (cx * CELL, cy * CELL, CELL, CELL), 1)

    def draw_debug(self, target, font):
        for b in self.world:
            hot = b.id in self.touching
            self.draw_shape(target, b.shape, GOLD if hot else (150, 160, 200), 2 if hot else 1)
        for k in self.world.contacts():  # what the World's last step found touching (crates, balls, the player)
            if not k.sensor:
                for p in k.contact.points:
                    arrow(target, (110, 190, 255), p, k.contact.normal, 16)
        for a, b, k in self.level_contacts():  # level shapes overlapping each other (the player never does)
            for p in k.points:
                bk.draw.circle(target, HOT, ip(p), 3)
                arrow(target, HOT, p, k.normal, 20)
            if k.depth > 0:  # touching shapes (depth 0) just get their arrows
                font.draw(target, f"{a}-{b} depth {k.depth:.1f}", ip((k.points[0][0] + 6, k.points[0][1] - 20)), 12, HOT)
        for h in self.hits:
            bk.draw.circle(target, (120, 230, 140), ip(h.point), 3)
            arrow(target, (120, 230, 140), h.point, h.normal, 22)
        ray = self.ray()
        if ray:
            start, end, found = ray
            if found:
                _, hit = found
                bk.draw.line(target, (200, 120, 240), ip(start), ip(hit.point), 1)
                bk.draw.circle(target, (200, 120, 240), ip(hit.point), 4)
                arrow(target, (200, 120, 240), hit.point, hit.normal, 20)
            else:
                bk.draw.line(target, (110, 80, 140), ip(start), ip(end), 1)
        fn = "-" if self.floor_normal is None else f"({self.floor_normal[0] + 0.0:.2f}, {self.floor_normal[1] + 0.0:.2f})"
        flags = f"floor {int(self.on_floor)}  wall {int(self.on_wall)}  ceiling {int(self.on_ceiling)}  floor normal {fn}"
        if self.mode != "platformer":
            flags = f"wall {int(self.on_wall)}  (seen from above every hit is a wall)"
        x, y = self.shape().center
        font.draw(target, f"player ({x:.1f}, {y:.1f})   {flags}   bodies {len(self.world)}   hits {len(self.hits)}",
                  (28, 46), 13, DIM)

    def level_contacts(self):
        """Level shapes overlapping each other, as (id, id, Contact). The World skips pairs of static bodies, so the
        debug view asks the shapes directly."""
        shapes = [(b.id, b.shape) for b in self.level]
        found = []
        for i, (a, sa) in enumerate(shapes):
            for b, sb in shapes[i + 1:]:
                k = sa.collide(sb)
                if k is not None:
                    found.append((a, b, k))
        return found


def arrow(target, color, p, n, length):
    tip = (p[0] + n[0] * length, p[1] + n[1] * length)
    bk.draw.line(target, color, ip(p), ip(tip), 1)
    side = (-n[1] * 4, n[0] * 4)
    back = (tip[0] - n[0] * 6, tip[1] - n[1] * 6)
    bk.draw.line(target, color, ip(tip), ip((back[0] + side[0], back[1] + side[1])), 1)
    bk.draw.line(target, color, ip(tip), ip((back[0] - side[0], back[1] - side[1])), 1)


def main():
    argv = sys.argv[1:]
    opts, use_gpu = demo.Options(argv), "--gpu" in argv
    if opts.out:
        golden, game = demo.Golden(opts.out), Game()
        demo.play(golden, demo.read_text(demo.beside(__file__, "collide_demo.txt")), game, (W, H))
        game.close()
        golden.close()
        return
    font = bk.Font.builtin()
    stats = demo.Stats(opts.log_stalls)
    pads = gp.Gamepads()
    game = Game("topdown" if "--top-down" in argv else "platformer")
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
        with bk.gpu.Window((W, H), "brightkiln collide (GPU)") as win:
            loop(win.events, win.flip, lambda: win.canvas, win.run, 0 if opts.fps is None else opts.fps)
    else:
        bk.display.set_mode((W, H), "brightkiln collide")
        loop(bk.event.get, bk.display.flip, bk.display.get_surface, bk.display.run, 60 if opts.fps is None else opts.fps)
        bk.display.quit()
    print("window closed", flush=True)
    print(f"mode at the end: {game.mode}, ticks: {game.ticks}", flush=True)
    game.close()
    pads.close()
    print(stats.summary())


if __name__ == "__main__":
    main()
