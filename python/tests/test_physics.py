"""The collide module's rigid-body World and Body: falling and resting, contacts and events, sensors and layers,
queries, the kinematic slide, settings, and misuse. Runs anywhere (no window needed)."""
import gc

import pytest

from brightkiln import BrightkilnError
from brightkiln import collide as co

DT = 1 / 60


@pytest.fixture
def world():
    with co.World(64) as w:
        yield w


def settle(w, seconds=2.0):
    for _ in range(round(seconds / DT)):
        w.step(DT)


def test_a_crate_falls_onto_the_floor_and_rests(world):
    floor = world.add(co.Rect(0, 200, 400, 20), "static")
    crate = world.add(co.Rect(100, 0, 20, 20), data=7)
    assert (floor.id, crate.id) == (1, 2)
    assert crate.kind == "dynamic" and floor.kind == "static"
    assert crate.mass == pytest.approx(400) and floor.mass == 0
    settle(world)
    x, y = crate.position
    assert x == pytest.approx(110) and y == pytest.approx(190, abs=1)
    (k,) = world.contacts()
    assert (k.a, k.b, k.sensor) == (floor, crate, False)
    assert k.contact.normal == pytest.approx((0, -1)) and k.normal_impulse > 0
    assert crate.data == 7


def test_bodies_are_proxies(world):
    a = world.add(co.Circle((0, 0), 5))
    assert world.body(a.id) == a and hash(world.body(a.id)) == hash(a)
    assert a in world and a.id in world and world.bodies() == [a] and list(world) == [a]
    assert world.body(99) is None and 99 not in world
    with co.World(64) as other:
        b = other.add(co.Circle((0, 0), 5))
        assert b != a and b not in world
    assert a.alive
    assert isinstance(a.remove(), co.Circle)
    assert not a.alive and a.remove() is None and len(world) == 0
    with pytest.raises(ValueError, match="removed"):
        a.position
    with pytest.raises(ValueError, match="removed"):
        a.velocity = (1, 0)


def test_events_begin_once_and_end(world):
    world.gravity = (0, 0)
    world.add(co.Rect(0, 100, 200, 20), "static")
    ball = world.add(co.Circle((100, 95), 10), sensor=True)
    assert ball.sensor
    world.step_once()
    (e,) = world.events()
    assert (e.b, e.begin) == (ball, True)
    world.step_once()
    assert world.events() == []
    ball.position = (100, 0)
    world.step_once()
    assert [ev.begin for ev in world.events()] == [False]


def test_layers_keep_pairs_apart(world):
    world.add(co.Rect(0, 200, 400, 20), "static", layer=2)
    ghost = world.add(co.Rect(100, 150, 20, 20), mask=co.ALL_LAYERS & ~2)
    assert ghost.layers() == (co.DEFAULT_LAYER, co.ALL_LAYERS & ~2)
    settle(world, 1)
    assert ghost.position[1] > 300
    ghost.set_layers(1, 2)
    assert ghost.layers() == (1, 2)


def test_kinds_and_values(world):
    wall = world.add(co.Rect(0, 0, 10, 10), "static")
    mover = world.add(co.Rect(20, 0, 10, 10), "kinematic", velocity=(60, 0))
    box = world.add(co.Rect(40, 0, 10, 10), restitution=0.5, friction=0.1, gravity_scale=0)
    with pytest.raises(ValueError, match="static"):
        wall.velocity = (1, 0)
    with pytest.raises(ValueError, match="dynamic"):
        mover.mass = 3
    assert not mover.apply_impulse((1, 0)) and not wall.apply_force((1, 0))
    assert (box.restitution, box.friction, box.gravity_scale) == pytest.approx((0.5, 0.1, 0))
    box.friction = 0.25
    assert (box.restitution, box.friction) == pytest.approx((0.5, 0.25))
    box.mass = 2
    assert box.apply_impulse((4, 0)) and box.velocity == pytest.approx((2, 0))
    world.step_once()
    assert mover.position[0] == pytest.approx(26)
    mover.shape = co.Circle((0, 50), 3)
    assert mover.position == pytest.approx((0, 50))
    with pytest.raises(ValueError):
        box.friction = -1
    with pytest.raises(ValueError):
        box.position = (float("nan"), 0)
    with pytest.raises(ValueError, match="kind"):
        world.add(co.Rect(0, 0, 1, 1), "floaty")
    with pytest.raises(ValueError, match="mass"):
        world.add(co.Segment((0, 0), (10, 0)))
    assert world.add(co.Segment((0, 0), (10, 0)), mass=1).mass == 1
    with pytest.raises(TypeError):
        world.add("not a shape")


def test_queries_answer_bodies(world):
    floor = world.add(co.Rect(0, 100, 200, 20), "static")
    me = world.add(co.Rect(50, 50, 20, 20), "kinematic")
    body, hit = world.raycast((60, 0), (60, 200), ignore=me)
    assert body == floor and hit.point == pytest.approx((60, 100))
    assert world.raycast((60, 0), (60, 200))[0] == me
    assert world.query_point((60, 60)) == [me]
    assert world.query_shape(co.Rect(0, 0, 200, 200), ignore=me) == [floor]
    assert world.cast(co.Circle((300, 0), 5), (0, 50)) is None
    moved = world.move_and_slide(me, (0, 100))
    assert moved.on_floor and moved.delta[1] == pytest.approx(30, abs=0.05) and moved.hits[0].id == floor.id
    assert me.position == pytest.approx((60, 60))
    me.remove()
    with pytest.raises(ValueError, match="not in the world"):
        world.move_and_slide(me, (0, 1))


def test_a_kinematic_body_pushes_a_crate(world):
    world.add(co.Rect(0, 200, 400, 20), "static")
    pusher = world.add(co.Rect(0, 180, 20, 20), "kinematic", velocity=(120, 0))
    crate = world.add(co.Rect(40, 180, 20, 20))
    settle(world, 1)
    assert crate.position[0] > pusher.position[0] + 19


def test_settings(world):
    assert world.gravity == (0, 980) and world.fixed_step == pytest.approx(1 / 60)
    assert (world.max_substeps, world.iterations, world.bounce_threshold) == (8, 8, 20)
    world.fixed_step = 0.01
    world.max_substeps = 2
    assert world.step(0.1) == 2 and 0 <= world.alpha < 1
    world.iterations = 0
    assert world.iterations == 1
    with pytest.raises(ValueError):
        world.fixed_step = 0
    with pytest.raises(ValueError):
        world.gravity = (0, float("inf"))
    with pytest.raises(ValueError):
        co.World(64, step=-1)
    assert world.step(-1) == 0
    w = co.World(32, gravity=(0, 0), step=0.02, bounce_threshold=5)
    assert (w.gravity, w.fixed_step, w.bounce_threshold) == ((0, 0), pytest.approx(0.02), 5)
    w.close()


def test_handles_are_freed():
    gc.collect()
    before = co.World.live_handles()
    w = co.World(64)
    assert co.World.live_handles() == before + 1
    w.close()
    w.close()
    assert co.World.live_handles() == before
    with pytest.raises(BrightkilnError, match="closed"):
        len(w)
    assert repr(w) == "World(closed)"
    co.World(64)
    gc.collect()
    assert co.World.live_handles() == before
    with pytest.raises(ValueError):
        co.World(0)
    assert co.World.live_handles() == before


def test_same_inputs_same_results():
    def run():
        with co.World(64) as w:
            w.add(co.Rect(0, 300, 400, 20), "static")
            bodies = [w.add(co.Circle((50 + 30 * i, 20 * i), 10), restitution=0.4) for i in range(8)]
            for _ in range(90):
                w.step(DT)
            return [b.position for b in bodies]
    assert run() == run()
