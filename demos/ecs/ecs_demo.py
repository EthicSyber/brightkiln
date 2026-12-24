"""ECS demo: a small arena game whose every object is an entity in a `brightkiln.ecs.World`.

    python3 demos/ecs/ecs_demo.py              # software window, callback loop
    python3 demos/ecs/ecs_demo.py --poll       # game-style polling loop instead
    python3 demos/ecs/ecs_demo.py --gpu        # GPU window (either loop)

Fly the ship with the arrows, WASD or the left stick; Space, X or the bottom face button fires. Collect the coins and
shoot the drones (three hits each). A drone carries a spinning ring of two pods: destroying it normally takes the ring
and pods with it, but while C (or the left face button) is held the pods are set free and keep turning where they
were. F5 saves the world as text, F9 loads it back, R (or the top face button) starts again, Esc quits. `--save PATH`
picks the save file (default: ecs_demo_world.txt in the temp directory); `--frames N` quits after N frames;
`--log-stalls` prints any long pause; `--out FOLDER` opens no window: it plays ecs_demo.txt, a script of keys, and
writes pictures, a log and the world it saved.

How it is built (see the tutorial's chapter on entities and systems):

- Everything is an entity: the walls, the ship, the drones with their ring and pods (a three-level hierarchy, each
  with a Transform2D relative to its parent), coins, bullets, explosions, and one "game" entity holding the `Score`.
  So the world text holds the whole game: saving and loading needs nothing else. The game keeps no entity ids of its
  own; it finds things with queries.
- Runtime components (`World.register`): Ship, Health (with an enum team), Patrol, Bullet, Lifetime, Flash, Pickup,
  Wall (a colour) and Score; and one runtime event, Collected.
- One `Schedule` runs every 1/60 s tick: steer, patrol and fire (input to Velocity; bullets spawned through
  Commands), the built-in velocity system (bullets and the rings' spin), the physics sync (bodies from the Collider
  components; contacts come back as Contact events), transform propagation, then hits (bullets against drones, Contact
  events for coins and bumps), deaths (Commands: an explosion entity, then a recursive or keep-children destroy),
  lifetime, flash (a `changed` query on Health), sparkle (an `added` query on Pickup gives each new coin an
  emitter), score (reads Collected), waves (new coins and drones through Commands), the animation sync, cleanup
  (AnimFinished destroys the finished explosions), the emitter sync and the camera sync (the ship's CameraFollow).
- Drawing: walls as rectangles, the particles, then `ecs.draw_sprites` with `World.sprite_draws` through the camera,
  on a `Surface` or a `gpu.Canvas`. The sprite sheets are drawn in code.
"""
import math
import os
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]
import brightkiln as bk
import demo_common as demo
from brightkiln import actions
from brightkiln import collide as co
from brightkiln import ecs
from brightkiln import gamepad as gp
from brightkiln import particles as px
from brightkiln.camera import Camera

W, H = 960, 600
STEP = 1 / 60
HUD = 40
ARENA_W, ARENA_H = 1400.0, 900.0
WALL = 24.0
BG, FLOOR, TEXT, DIM = (12, 14, 22), (26, 30, 44), (235, 235, 245), (140, 150, 180)
SHIP_SPEED, BULLET_SPEED, BULLET_LIFE, FIRE_EVERY = 230.0, 560.0, 0.9, 9
SHIP_HP, DRONE_HP, DRONES, COINS = 5, 3, 4, 6
LEVEL, HERO, DRONE, PICKUPS = 1, 2, 4, 8
# Image keys of the Sprite components.
SHIP, DRONE_IMG, POD, COIN, BULLET, BOOM = 1, 2, 3, 4, 5, 6
WAYPOINTS = [(300, 220), (1100, 200), (1150, 700), (700, 450), (250, 680), (700, 160)]
WALLS = [(0, 0, ARENA_W, WALL), (0, ARENA_H - WALL, ARENA_W, WALL), (0, 0, WALL, ARENA_H),
         (ARENA_W - WALL, 0, WALL, ARENA_H), (560, 330, 280, 40), (300, 520, 40, 200), (1000, 420, 40, 220)]
COIN_SPOTS = [(180, 120), (420, 420), (900, 120), (1250, 300), (1240, 800), (620, 780), (900, 560), (160, 820)]

DEFAULTS = """\
axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down
button fire = key space, key x, pad south
button detach = key c, pad west
button save = key f5
button load = key f9
button reset = key r, pad north
button quit = key escape
"""

SPARKLE = """brightkiln particles 1
rate 6
life 0.4 0.8
speed 10 30
spread 360
size_start 3
size_end 1
colors fff8b4ff ffd23c00
"""
BOOM_SPARKS = """brightkiln particles 1
rate 0
burst 50
duration 0.05
life 0.3 0.7
speed 60 240
spread 360
drag 2
size_start 3 5
size_end 1
colors fffac8ff ffc83cff ff501400
"""


def sheets():
    """The sprite pictures, drawn in code: {image key: (Surface, SpriteSheet or None)}."""
    out = {}
    ship = bk.Surface((48, 24))
    for f in range(2):
        x = f * 24
        bk.draw.polygon(ship, (240, 170, 60), [(x + 22, 12), (x + 3, 3), (x + 7, 12), (x + 3, 21)])
        bk.draw.rect(ship, (255, 240, 200), (x + 12, 10, 5, 4))
        if f:  # the thrust frame
            bk.draw.rect(ship, (255, 110, 50), (x, 10, 4, 4))
    out[SHIP] = (ship, bk.SpriteSheet(ship, (24, 24)))
    drone = bk.Surface((28, 28))
    bk.draw.circle(drone, (200, 80, 110), (14, 14), 12)
    bk.draw.circle(drone, (40, 20, 30), (14, 14), 5)
    out[DRONE_IMG] = (drone, None)
    pod = bk.Surface((10, 10))
    bk.draw.rect(pod, (120, 200, 230), (1, 1, 8, 8))
    out[POD] = (pod, None)
    coin = bk.Surface((64, 16))
    for f, w in enumerate((7, 5, 2, 5)):
        bk.draw.rect(coin, (255, 210, 70), (f * 16 + 8 - w, 1, 2 * w, 14))
        bk.draw.rect(coin, (255, 245, 180), (f * 16 + 8 - w // 2, 3, max(w // 2, 1), 4))
    out[COIN] = (coin, bk.SpriteSheet(coin, (16, 16)))
    bullet = bk.Surface((6, 6))
    bk.draw.rect(bullet, (255, 255, 200), (0, 0, 6, 6))
    out[BULLET] = (bullet, None)
    boom = bk.Surface((128, 32))
    for f in range(4):
        bk.draw.circle(boom, (255, 200 - 40 * f, 80, 255 - 50 * f), (f * 32 + 16, 16), 6 + 3 * f)
    out[BOOM] = (boom, bk.SpriteSheet(boom, (32, 32)))
    return out


def length(v):
    return math.sqrt(v[0] * v[0] + v[1] * v[1])


class Game:
    """Everything but the window: the world, its schedule and syncs, the input. Tests drive it with made-up events
    and `step`."""

    def __init__(self, save_path=None):
        self.ctl = actions.Actions(DEFAULTS)
        self.save_path = save_path or os.path.join(tempfile.gettempdir(), "ecs_demo_world.txt")
        self.running, self.log, self.said = True, [], []
        self.font = bk.Font.builtin()
        self.acc, self.ticks = 0.0, 0
        self.held = {"move": (0.0, 0.0), "fire": False, "detach": False}
        self.pictures = sheets()
        self.looks = {}  # per GPU context: the uploaded pictures
        self.world = w = ecs.World()
        self.Ship = w.register("Ship", [("facing", "vec2"), ("cooldown", "i32")])
        self.Health = w.register("Health", [("hp", "i32"), ("team", "enum", ["player", "drone"])])
        self.Patrol = w.register("Patrol", [("leg", "i32"), ("speed", "f32")])
        self.Bullet = w.register("Bullet", [("damage", "i32")])
        self.Lifetime = w.register("Lifetime", [("left", "f32")])
        self.Flash = w.register("Flash", [("left", "i32")])
        self.Pickup = w.register("Pickup", [("value", "i32")])
        self.Wall = w.register("Wall", [("color", "color")])
        self.Score = w.register("Score", [("points", "i32"), ("coins", "i32"), ("wave", "i32"), ("kills", "i32")])
        self.Collected = w.register_event("Collected", [("entity", "entity"), ("value", "i32")])
        self.physics = self.particles = self.camera = self.schedule = None
        self.syncs = []
        self.reset()

    # ---- setting up

    def build_syncs(self):
        """A fresh physics world, particle set, camera, syncs and schedule (on start, reset and load)."""
        self.close_syncs()
        self.physics = co.World(64, gravity=(0.0, 0.0))
        self.particles = px.ParticleSet(seed=2030)
        self.camera = Camera((0, HUD, W, H - HUD))
        self.camera.bounds = (0, 0, ARENA_W, ARENA_H)
        anims = ecs.AnimSync()
        anims.add_clip("ship", bk.Animation([0, 1], 0.15))
        anims.add_clip("spin", bk.Animation([0, 1, 2, 3], 0.12))
        anims.add_clip("boom", bk.Animation([0, 1, 2, 3], 0.08, "once"))
        emitters = ecs.EmitterSync(self.particles)
        emitters.add_preset("sparkle", px.EmitterConfig.from_text(SPARKLE))
        emitters.add_preset("boom", px.EmitterConfig.from_text(BOOM_SPARKS))
        physics, camera = ecs.PhysicsSync(self.physics), ecs.CameraSync(self.camera)
        self.syncs = [physics, anims, emitters, camera]
        s = self.schedule = ecs.Schedule()
        for name, fn in (("steer", self.steer), ("patrol", self.patrol), ("fire", self.fire),
                         ("velocity", ecs.VelocitySystem()), ("physics", physics),
                         ("transforms", ecs.PropagateSystem()), ("hits", self.hits), ("deaths", self.deaths),
                         ("lifetime", self.lifetime), ("flash", self.flash), ("sparkle", self.sparkle),
                         ("score", self.score), ("waves", self.waves), ("animation", anims),
                         ("cleanup", self.cleanup), ("emitters", emitters), ("camera", camera)):
            s.add(name, fn)

    def close_syncs(self):
        for x in [self.schedule, *self.syncs, self.particles, self.physics, self.camera]:
            if x is not None:
                x.close()
        self.syncs = []

    def reset(self):
        """Start again: the walls, the ship and the game entity; the first wave comes on the first tick."""
        w = self.world
        w.clear()
        for i, (x, y, ww, hh) in enumerate(WALLS):
            e = w.spawn()
            w.add(e, ecs.Name, name=f"wall{i + 1}")
            w.set_transform(e, ecs.Transform((x + ww / 2, y + hh / 2)))
            w.add(e, ecs.Collider, size=(ww, hh), layer=LEVEL)
            w.add(e, self.Wall, color=(56, 66, 96, 255) if i < 4 else (70, 110, 120, 255))
        ship = w.spawn()
        w.add(ship, ecs.Name, name="ship")
        w.set_transform(ship, ecs.Transform((ARENA_W / 2, ARENA_H - 120), -90.0))  # facing up
        w.add(ship, ecs.Velocity)
        w.add(ship, ecs.Collider, shape="circle", size=(11.0, 0.0), kind="dynamic", layer=HERO, restitution=0.3)
        w.add(ship, ecs.Sprite, image=SHIP, pivot=(12.0, 12.0), z=3)
        w.add(ship, ecs.SpriteAnim, clip="ship")
        w.add(ship, ecs.CameraFollow)
        w.add(ship, self.Ship, facing=(0.0, -1.0))
        w.add(ship, self.Health, hp=SHIP_HP, team="player")
        game = w.spawn()
        w.add(game, ecs.Name, name="game")
        w.add(game, self.Score)
        w.propagate_transforms()  # global transforms before the first tick (a frame may be drawn before it)
        self.build_syncs()
        self.camera.center = (ARENA_W / 2, ARENA_H - 120)
        self.say("new game")

    def save(self):
        self.world.save(self.save_path)
        self.say(f"saved {len(self.world)} entities")

    def load(self):
        """Load the save file into an emptied world, with fresh syncs (they make the bodies and emitters again)."""
        if not os.path.exists(self.save_path):
            self.say("nothing saved yet")
            return
        self.world.clear()
        self.world.load(self.save_path)
        self.world.propagate_transforms()
        self.build_syncs()
        p = self.player()
        if p is not None:
            self.camera.center = self.world.transform(p).pos
        self.say(f"loaded {len(self.world)} entities")

    def close(self):
        self.close_syncs()
        self.world.close()
        self.ctl.close()

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)
        del self.log[:-3]
        self.said.append(line)

    # ---- finding things (no ids kept: queries)

    def player(self):
        q = self.world.query(self.Ship)
        return q[0] if q else None

    def drones(self):
        return self.world.query(self.Patrol)

    def coins(self):
        return self.world.query(self.Pickup)

    def name(self, e):
        return self.world.get_field(e, ecs.Name, "name") if self.world.has(e, ecs.Name) else ""

    def game_entity(self):
        return self.world.query(self.Score)[0]

    def points(self):
        return self.world.get(self.game_entity(), self.Score)

    # ---- input and the fixed step

    def handle(self, e):
        if e.type == bk.QUIT:
            self.running = False
        self.ctl.handle(e)
        return self.running

    def step(self, dt, pads=None):
        """Read this frame's input, then advance by `dt` seconds of real time in whole 1/60 s ticks."""
        for e in pads.update() if pads else ():
            self.ctl.handle(e)
        self.ctl.update()
        c = self.ctl
        if c.pressed("quit"):
            self.running = False
        if c.pressed("reset"):
            self.reset()
        if c.pressed("save"):
            self.save()
        if c.pressed("load"):
            self.load()
        self.held = {"move": (c.value("move_x"), c.value("move_y")), "fire": c.down("fire"),
                     "detach": c.down("detach")}
        self.acc = min(self.acc + dt, 0.25)
        while self.acc >= STEP - 1e-9:
            self.acc -= STEP
            self.tick()

    def tick(self):
        self.ticks += 1
        self.schedule.run(self.world, STEP)

    # ---- systems: each is fn(world, ctx)

    def steer(self, world, ctx):
        mx, my = self.held["move"]
        n = length((mx, my))
        for e in world.query(self.Ship):
            v = (mx / n * SHIP_SPEED, my / n * SHIP_SPEED) if n > 0.01 else (0.0, 0.0)
            if n > 0.01:
                world.set(e, self.Ship, facing=(mx / n, my / n))
                world.set_transform(e, ecs.Transform(world.transform(e).pos, math.degrees(math.atan2(my, mx))))
            if world.get_field(e, ecs.Velocity, "linear") != v:
                world.set(e, ecs.Velocity, linear=v)
            world.set(e, ecs.SpriteAnim, speed=1.0 if n > 0.01 else 0.0)

    def patrol(self, world, ctx):
        for e in world.query(self.Patrol):
            p = world.get(e, self.Patrol)
            tx, ty = WAYPOINTS[p["leg"] % len(WAYPOINTS)]
            x, y = world.transform(e).pos
            d = length((tx - x, ty - y))
            if d < 24:
                world.set(e, self.Patrol, leg=p["leg"] + 1)
            elif d > 0:
                world.set(e, ecs.Velocity, linear=((tx - x) / d * p["speed"], (ty - y) / d * p["speed"]))

    def fire(self, world, ctx):
        cmds = ctx.commands
        for e in world.query(self.Ship):
            s = world.get(e, self.Ship)
            if s["cooldown"] > 0:
                world.set(e, self.Ship, cooldown=s["cooldown"] - 1)
            elif self.held["fire"]:
                world.set(e, self.Ship, cooldown=FIRE_EVERY)
                (fx, fy), (x, y) = s["facing"], world.transform(e).pos
                b = cmds.spawn()
                cmds.add(b, ecs.Name, name="bullet")
                cmds.add(b, ecs.Transform2D, pos=(x + fx * 16, y + fy * 16))
                cmds.add(b, ecs.Velocity, linear=(fx * BULLET_SPEED, fy * BULLET_SPEED))
                cmds.add(b, ecs.Sprite, image=BULLET, pivot=(3.0, 3.0), z=2)
                cmds.add(b, self.Bullet, damage=1)
                cmds.add(b, self.Lifetime, left=BULLET_LIFE)

    def hits(self, world, ctx):
        cmds = ctx.commands
        drones = [(d, world.global_transform(d).pos) for d in world.query(self.Patrol)]
        for b in world.query(self.Bullet):
            bx, by = world.global_transform(b).pos
            if not (WALL < bx < ARENA_W - WALL and WALL < by < ARENA_H - WALL):
                cmds.destroy(b)
                continue
            for d, (x, y) in drones:
                if length((bx - x, by - y)) < 16:
                    hp = world.get_field(d, self.Health, "hp")
                    world.set(d, self.Health, hp=hp - world.get_field(b, self.Bullet, "damage"))
                    cmds.destroy(b)
                    break
        taken = set()
        for _, c in ctx.read(ecs.Contact):
            if not c["begin"] or c["a"] is None or c["b"] is None:
                continue
            for me, other in ((c["a"], c["b"]), (c["b"], c["a"])):
                if not (world.alive(me) and world.alive(other) and world.has(me, self.Ship)):
                    continue
                if world.has(other, self.Pickup) and other not in taken:
                    taken.add(other)
                    cmds.send_event(self.Collected, entity=other, value=world.get_field(other, self.Pickup, "value"))
                    cmds.destroy(other)
                elif world.has(other, self.Patrol):
                    world.set(me, self.Health, hp=world.get_field(me, self.Health, "hp") - 1)

    def deaths(self, world, ctx):
        cmds = ctx.commands
        for e in world.query(self.Health):
            h = world.get(e, self.Health)
            if h["hp"] > 0:
                continue
            if h["team"] == "player":
                world.set(e, self.Health, hp=SHIP_HP)
                world.set_transform(e, ecs.Transform((ARENA_W / 2, ARENA_H - 120), -90.0))
                world.set(e, self.Ship, facing=(0.0, -1.0))
                g = self.game_entity()
                world.set(g, self.Score, points=world.get_field(g, self.Score, "points") // 2)
                continue
            boom = cmds.spawn()
            cmds.add(boom, ecs.Name, name="boom")
            cmds.add(boom, ecs.Transform2D, pos=world.global_transform(e).pos)
            cmds.add(boom, ecs.Sprite, image=BOOM, pivot=(16.0, 16.0), z=4)
            cmds.add(boom, ecs.SpriteAnim, clip="boom")
            cmds.add(boom, ecs.Emitter, preset="boom")
            if self.held["detach"]:
                cmds.destroy_keep_children(e)  # the ring (and its pods) become a root where they were
            else:
                cmds.destroy(e)  # recursive: the ring and pods go too
            g = self.game_entity()
            world.set(g, self.Score, kills=world.get_field(g, self.Score, "kills") + 1)

    def lifetime(self, world, ctx):
        cmds = ctx.commands
        for e in world.query(self.Lifetime):
            left = world.get_field(e, self.Lifetime, "left") - ctx.dt
            if left <= 0:
                cmds.destroy(e)
            else:
                world.set(e, self.Lifetime, left=left)

    def flash(self, world, ctx):
        if ctx.last_run:  # on a schedule's first run everything counts as changed
            for e in world.query(self.Health, ecs.Sprite, changed=[(self.Health, ctx.last_run)]):
                world.add(e, self.Flash, left=8)
                world.set(e, ecs.Sprite, tint=(255, 90, 90, 255))
        for e in world.query(self.Flash):
            left = world.get_field(e, self.Flash, "left") - 1
            if left > 0:
                world.set(e, self.Flash, left=left)
            else:
                world.remove(e, self.Flash)
                world.set(e, ecs.Sprite, tint=(255, 255, 255, 255))

    def sparkle(self, world, ctx):
        for e in world.query(self.Pickup, without=[ecs.Emitter], added=[(self.Pickup, ctx.last_run)]):
            world.add(e, ecs.Emitter, preset="sparkle")

    def score(self, world, ctx):
        g = self.game_entity()
        for _, ev in ctx.read(self.Collected):
            s = world.get(g, self.Score)
            world.set(g, self.Score, points=s["points"] + ev["value"], coins=s["coins"] + 1)

    def waves(self, world, ctx):
        cmds = ctx.commands
        g = self.game_entity()
        s = world.get(g, self.Score)
        if not world.query(self.Pickup):
            for i in range(COINS):
                x, y = COIN_SPOTS[(i + s["coins"]) % len(COIN_SPOTS)]
                c = cmds.spawn()
                cmds.add(c, ecs.Name, name=f"coin{i + 1}")
                cmds.add(c, ecs.Transform2D, pos=(x, y))
                cmds.add(c, ecs.Collider, shape="circle", size=(9.0, 0.0), sensor=True, layer=PICKUPS, mask=HERO)
                cmds.add(c, ecs.Sprite, image=COIN, pivot=(8.0, 8.0), z=1)
                cmds.add(c, ecs.SpriteAnim, clip="spin", time=0.03 * i)
                cmds.add(c, self.Pickup, value=10)
        if not world.query(self.Patrol):
            wave = s["wave"] + 1
            world.set(g, self.Score, wave=wave)
            for i in range(DRONES):
                x, y = WAYPOINTS[(i * 2 + wave) % len(WAYPOINTS)]
                d = cmds.spawn()
                cmds.add(d, ecs.Name, name=f"drone{i + 1}")
                cmds.add(d, ecs.Transform2D, pos=(x, y))
                cmds.add(d, ecs.Velocity)
                cmds.add(d, ecs.Collider, shape="circle", size=(13.0, 0.0), kind="dynamic", layer=DRONE,
                         mask=LEVEL | HERO | DRONE, restitution=0.5)
                cmds.add(d, ecs.Sprite, image=DRONE_IMG, pivot=(14.0, 14.0), z=2)
                cmds.add(d, self.Health, hp=DRONE_HP, team="drone")
                cmds.add(d, self.Patrol, leg=i * 2 + wave + 1, speed=70.0 + 15.0 * i + 10.0 * wave)
                ring = cmds.spawn()
                cmds.add(ring, ecs.Name, name="ring")
                cmds.add(ring, ecs.Transform2D)
                cmds.add(ring, ecs.Velocity, angular=120.0 if i % 2 == 0 else -120.0)
                cmds.set_parent(ring, d)
                for side in (-1, 1):
                    pod = cmds.spawn()
                    cmds.add(pod, ecs.Name, name="pod")
                    cmds.add(pod, ecs.Transform2D, pos=(22.0 * side, 0.0))
                    cmds.add(pod, ecs.Sprite, image=POD, pivot=(5.0, 5.0), z=2)
                    cmds.set_parent(pod, ring)
            self.say(f"wave {wave}")

    def cleanup(self, world, ctx):
        cmds = ctx.commands
        for _, ev in ctx.read(ecs.AnimFinished):
            e = ev["entity"]
            if e is not None and world.alive(e) and world.has(e, ecs.Emitter):  # the explosions
                cmds.destroy(e)

    # ---- drawing

    def images(self, target):
        """The pictures for `target`: Surfaces, or gpu.Images uploaded once per GPU context."""
        if isinstance(target, bk.Surface):
            return self.pictures
        ctx = target.context
        look = self.looks.get(id(ctx))
        if look is None or look[0] is not ctx:
            look = self.looks[id(ctx)] = (ctx, {k: (ctx.image(p), s) for k, (p, s) in self.pictures.items()})
        return look[1]

    def state(self):
        """Where everything is, for a script's log; the number at its end stands for the whole world's text."""
        w, (cx, cy), s = self.world, self.camera.center, self.points()
        ship = w.transform(self.player())
        health = " ".join(str(w.get_field(e, self.Health, "hp")) for e in w.query(self.Health))
        h = 0xcbf29ce484222325  # 64-bit FNV-1a
        for byte in w.to_text().encode():
            h = (h ^ byte) * 0x100000001b3 & 0xffffffffffffffff
        return (f"tick {self.ticks}: ship {ship.pos[0]:.3f}, {ship.pos[1]:.3f} at {ship.angle:.2f}, camera {cx:.3f}, {cy:.3f}, "
                f"score {s['points']}, coins {s['coins']}, wave {s['wave']}, kills {s['kills']}, health {health}, "
                f"entities {len(w)}, sprites {len(w.sprite_draws())}, particles {self.particles.particle_count()}, "
                f"world {h:016x}, running: {'yes' if self.running else 'no'}")

    def draw(self, target, font=None):
        """Draw a frame on a Surface or a gpu.Canvas; the calls are the same."""
        w, cam, font = self.world, self.camera, font or self.font
        target.set_clip(None)
        target.fill(BG)
        target.set_clip(cam.viewport)
        bk.draw.rect(target, FLOOR, cam.world_rect_to_screen((0, 0, ARENA_W, ARENA_H)))
        for e in w.query(self.Wall, ecs.Collider):
            (x, y), (sw, sh) = w.global_transform(e).pos, w.get_field(e, ecs.Collider, "size")
            bk.draw.rect(target, w.get_field(e, self.Wall, "color"),
                         cam.world_rect_to_screen((x - sw / 2, y - sh / 2, sw, sh)))
        target.draw_particles(self.particles, px.Style(shape="disc", blend="add"), cam)
        ecs.draw_sprites(target, w.sprite_draws(), self.images(target), cam)
        target.set_clip(None)
        s = self.points()
        hp = w.get_field(self.player(), self.Health, "hp")
        font.draw(target, f"score {s['points']}   coins {s['coins']}   wave {s['wave']}   kills {s['kills']}   "
                          f"hp {hp}   entities {len(w)}", (12, 4), 15, TEXT)
        font.draw(target, "move: arrows/WASD   fire: Space   hold C: free the pods   F5 save   F9 load   R reset",
                  (12, 22), 12, DIM)
        if self.log:
            font.draw(target, self.log[-1][:40], (W - 260, 4), 13, TEXT)


def main():
    argv = sys.argv[1:]
    opts, use_gpu = demo.Options(argv), "--gpu" in argv
    if opts.out:
        golden = demo.Golden(opts.out)
        game = Game(golden.path("world.txt"))
        demo.play(golden, demo.read_text(demo.beside(__file__, "ecs_demo.txt")), game, (W, H))
        game.close()
        golden.close()
        return
    font = bk.Font.builtin()
    stats = demo.Stats(opts.log_stalls)
    pads = gp.Gamepads()
    game = Game(argv[argv.index("--save") + 1] if "--save" in argv else None)
    print(f"actions: {', '.join(game.ctl.names())}", flush=True)
    print(f"systems: {', '.join(game.schedule.names())}", flush=True)
    print(f"save file: {game.save_path}", flush=True)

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
        with bk.gpu.Window((W, H), "brightkiln ECS (GPU)") as win:
            loop(win.events, win.flip, lambda: win.canvas, win.run, 0 if opts.fps is None else opts.fps)
    else:
        bk.display.set_mode((W, H), "brightkiln ECS")
        loop(bk.event.get, bk.display.flip, bk.display.get_surface, bk.display.run, 60 if opts.fps is None else opts.fps)
        bk.display.quit()
    print("window closed", flush=True)
    s = game.points()
    print(f"entities: {len(game.world)}, score: {s['points']}, wave: {s['wave']}, ticks: {game.ticks}", flush=True)
    game.close()
    pads.close()
    print(stats.summary())


if __name__ == "__main__":
    main()
