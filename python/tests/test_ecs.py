"""brightkiln.ecs against a small model and the C API's rules: components as dicts, queries, systems, commands,
events, the hierarchy, transforms and world text."""
import struct

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

from brightkiln import BrightkilnError, ecs


def stats(world):
    return world.register("Stats", [("hp", "i32"), ("mode", "enum", ["calm", "angry"]), ("tag", "text"),
                                    ("home", "vec2"), ("tint", "color"), ("friend", "entity"), ("on", "bool"),
                                    ("speed", "f32"), ("n", "u32")])


def test_components_round_trip_as_dicts():
    w = ecs.World()
    s = stats(w)
    assert s == ecs.ComponentType(11, "Stats") and w.component("Stats") == s
    e, f = w.spawn(), w.spawn()
    assert w.add(e, s, hp=-3, mode="angry", tag="héro", home=(1.5, -2), tint=(1, 2, 3), friend=f, on=True,
                 speed=0.25, n=7)
    assert not w.add(e, s)
    assert w.get(e, s) == {"hp": -3, "mode": "angry", "tag": "héro", "home": (1.5, -2.0), "tint": (1, 2, 3, 255),
                           "friend": f, "on": True, "speed": 0.25, "n": 7}
    w.set(e, "Stats", friend=None, mode=0)
    assert w.get_field(e, s, "friend") is None and w.get_field(e, s, "mode") == "calm"
    assert w.has(e, s) and not w.has(f, s)
    assert w.components_of(e) == [s]
    assert w.fields(s)[1] == ("mode", "enum", ["calm", "angry"])
    assert [c.name for c in w.components()][:3] == ["Name", "Transform2D", "GlobalTransform2D"]
    b = w.bytes(e, s)
    assert b[:4] == struct.pack("<i", -3) and len(b) == 48  # C struct layout: padding before friend and speed
    w.set_bytes(e, s, struct.pack("<i", 9) + b[4:])
    assert w.get_field(e, s, "hp") == 9
    assert w.remove(e, s) and not w.remove(e, s)
    with pytest.raises(ValueError, match="does not have that component"):
        w.get(e, s)
    w.close()


def test_bad_input_is_refused():
    w = ecs.World()
    s = stats(w)
    e = w.spawn()
    w.add(e, s)
    with pytest.raises(TypeError):
        w.set(e, s, hp=1.5)
    with pytest.raises(TypeError):
        w.set(e, s, on=1)
    with pytest.raises(ValueError):
        w.set(e, s, hp=2**31)
    with pytest.raises(ValueError, match="not one of"):
        w.set(e, s, mode="sad")
    with pytest.raises(ValueError, match="no field"):
        w.set(e, s, nope=1)
    with pytest.raises(ValueError, match="no component named"):
        w.get(e, "Nope")
    with pytest.raises(ValueError, match="already used"):
        w.register("Stats", [])
    with pytest.raises(ValueError, match="bad name"):
        w.register("2x", [])
    with pytest.raises(ValueError, match="unknown field kind"):
        w.register("Q", [("a", "i64")])
    with pytest.raises(ValueError, match="not alive"):
        w.add(12345, s)
    other = ecs.World()
    t = other.register("Other", [])
    with pytest.raises(ValueError, match="this world"):
        w.has(e, t)
    with pytest.raises(ValueError, match="raw bytes"):
        w.add(e, ecs.Transform2D)
        w.bytes(e, ecs.Transform2D)
    w.close()
    with pytest.raises(BrightkilnError, match="closed"):
        w.spawn()
    w.close()
    other.close()


def test_built_ins_by_id_and_name():
    w = ecs.World()
    e = w.spawn()
    w.add(e, ecs.Transform2D, pos=(3, 4))
    assert w.get(e, "Transform2D") == {"pos": (3.0, 4.0), "angle": 0.0, "scale": (1.0, 1.0)}
    w.add(e, ecs.Name, name="hero")
    assert w.get_field(e, ecs.Name, "name") == "hero"
    assert w.event_type("Spawned") == ecs.Spawned
    assert [k.name for k in w.event_types()] == ["Spawned", "Destroyed", "ComponentAdded", "ComponentRemoved",
                                                 "Contact", "AnimFinished"]


@settings(max_examples=40, deadline=None)
@given(st.lists(st.tuples(st.sampled_from(["spawn", "destroy", "add", "remove", "set"]), st.integers(0, 9),
                          st.integers(0, 1), st.integers(-100, 100)), max_size=50))
def test_against_a_model(ops):
    w = ecs.World()
    comps = [w.register("A", [("v", "i32")]), w.register("B", [("v", "i32")])]
    ents, model = [], {}
    for op, i, c, v in ops:
        if op == "spawn":
            e = w.spawn()
            ents.append(e)
            model[e] = {}
            continue
        if not ents:
            continue
        e = ents[i % len(ents)]
        if op == "destroy":
            assert w.destroy(e) == (e in model)
            model.pop(e, None)
        elif e not in model:
            with pytest.raises(ValueError):
                w.add(e, comps[c])
        elif op == "add":
            assert w.add(e, comps[c]) == (c not in model[e])
            model[e].setdefault(c, 0)
        elif op == "remove":
            assert w.remove(e, comps[c]) == (c in model[e])
            model[e].pop(c, None)
        elif c in model[e]:
            w.set(e, comps[c], v=v)
            model[e][c] = v
    assert sorted(w.entities()) == sorted(model) and len(w) == len(model)
    for c in range(2):
        assert sorted(w.query(comps[c])) == sorted(e for e in model if c in model[e])
        for e in w.query(comps[c]):
            assert w.get(e, comps[c]) == {"v": model[e][c]}
    assert sorted(w.query(comps[0], without=[comps[1]])) == sorted(e for e in model if model[e].keys() == {0})
    w.close()


def test_queries_by_change():
    w = ecs.World()
    a = w.register("A", [("v", "i32")])
    x, y = w.spawn(), w.spawn()
    w.add(x, a)
    t = w.advance_tick()
    w.add(y, a)
    assert w.query(a, added=[a], since=t - 1) == [y]
    assert w.query(a, added=[(a, 0)]) == [x, y]
    assert w.added_tick(y, a) == t and w.changed_tick(x, a) == t - 1
    w.advance_tick()
    w.set(x, a, v=1)
    assert w.query(a, changed=[a], since=t) == [x]
    with pytest.raises(ValueError, match="since"):
        w.query(a, changed=[a])
    assert w.added_tick(x, ecs.Name) is None


def test_systems_commands_and_events():
    w = ecs.World()
    hp = w.register("Hp", [("v", "i32")])
    hurt = w.register_event("Hurt", [("who", "entity"), ("n", "i32"), ("why", "text")])
    a = w.spawn()
    w.add(a, hp, v=3)
    log = []

    def poison(world, ctx):
        assert world is w
        log.append((ctx.dt, ctx.last_run, ctx.this_run))
        for e in world.query(hp):
            world.send_event(hurt, who=e, n=2, why="poison")

    def damage(world, ctx):
        for seq, ev in ctx.read(hurt):
            assert ev["why"] == "poison"
            v = world.get_field(ev["who"], hp, "v") - ev["n"]
            world.set(ev["who"], hp, v=v)
            if v <= 0:
                ctx.commands.destroy(ev["who"])
                kid = ctx.commands.spawn()
                ctx.commands.add(kid, ecs.Name, name="ghost")
                ctx.commands.push(lambda world: log.append("pushed"))

    s = ecs.Schedule()
    s.add("damage", damage)
    s.add("poison", poison, before="damage")
    assert s.names() == ["poison", "damage"] and "damage" in s and len(s) == 2
    s.run(w, 0.5)
    s.run(w, 0.5)
    assert log[:2] == [(0.5, 0, 2), (0.5, 2, 4)] and log[2] == "pushed"
    assert not w.alive(a)
    (ghost,) = w.query(ecs.Name)
    assert w.get(ghost, ecs.Name) == {"name": "ghost"}
    assert s.last_run("damage") == 5 and s.last_run("nope") is None
    cur = ecs.EventCursor()
    assert [ev["entity"] for _, ev in w.read_events(ecs.Destroyed, cur)] == [a]
    assert w.read_events(ecs.Destroyed, cur) == []
    seq = w.send_event(hurt, n=1)
    assert w.event_field(hurt, seq, "n") == 1 and w.event_field(hurt, seq, "who") is None
    assert s.remove("poison") and not s.remove("poison")
    s.close()
    w.close()


def test_what_systems_may_not_do():
    w = ecs.World()
    s = ecs.Schedule()
    seen = []

    def bad(world, ctx):
        for f in (lambda: s.run(world, 0.1), world.close, lambda: len(s), lambda: ecs.Schedule().run(world, 0.1)):
            try:
                f()
            except ValueError as e:
                seen.append(str(e))
        seen.append(ctx)

    s.add("bad", bad)
    s.run(w, 0.1)
    assert len(seen) == 5 and all("busy" in m for m in seen[:4])
    with pytest.raises(BrightkilnError, match="returned"):
        seen[4].dt
    s.remove("bad")

    def boom(world, ctx):
        raise RuntimeError("boom")

    s.add("boom", boom)
    with pytest.raises(RuntimeError, match="boom"):
        s.run(w, 0.1)
    with pytest.raises(ValueError, match="already used"):
        s.add("boom", boom)
    with pytest.raises(ValueError, match="dt"):
        s.run(w, -1)
    s.close()
    w.close()


def test_commands_outside_systems():
    w = ecs.World()
    hp = w.register("Hp", [("v", "i32")])
    with w.commands() as c:
        e = c.spawn()
        assert w.alive(e)
        c.add(e, hp, v=5)
        c.send_event(ecs.Spawned, entity=e)
        assert len(c) == 3
        w.apply(c)
        assert len(c) == 0 and w.get(e, hp) == {"v": 5}
        c.push(lambda world: 1 / 0)
        with pytest.raises(ZeroDivisionError):
            w.apply(c)
    before = ecs.Commands.live_handles()
    c = ecs.Commands(w)
    assert ecs.Commands.live_handles() == before + 1
    c.close()
    assert ecs.Commands.live_handles() == before


def test_hierarchy_and_transforms():
    w = ecs.World()
    a, b, c = w.spawn(), w.spawn(), w.spawn()
    ta, tb = ecs.Transform((10, 5), 30, (2, 1)), ecs.Transform((3, -4), 15)
    w.set_transform(a, ta)
    w.set_transform(b, tb)
    w.set_parent(b, a)
    w.set_parent(c, b, 0)
    with pytest.raises(ValueError, match="child of itself"):
        w.set_parent(a, c)
    assert w.descendants(a) == [b, c] and w.roots() == [a] and w.parent(c) == b and w.parent(a) is None
    assert w.child_count(a) == 1 and w.sibling_index(c) == 0
    w.propagate_transforms()
    g = w.global_transform(b)
    assert g == ta.compose(tb)
    assert ta.local_of(g).pos == pytest.approx(tb.pos, abs=1e-4)
    assert g.apply((0, 0)) == g.pos
    assert w.transform(c) is None
    w.set_parent(b, None, 0, keep_global=True)
    assert w.roots() == [b, a] and w.transform(b).pos == pytest.approx(g.pos, abs=1e-4)
    assert w.destroy_keep_children(b) and w.roots() == [c, a]
    w.set_parent(c, a)
    assert w.destroy(a) and not w.alive(c)


def test_world_text(tmp_path):
    w = ecs.World()
    coins = w.register("Coins", [("count", "u32"), ("kind", "enum", ["gold", "silver"])])
    hero = w.spawn()
    w.add(hero, ecs.Name, name='say "hi"\n')
    w.add(hero, coins, count=12, kind="silver")
    pet = w.spawn()
    w.set_parent(pet, hero)
    text = w.to_text()
    assert text.startswith("brightkiln-world 1\n")
    w2 = ecs.World()
    w2.register("Coins", [("count", "u32"), ("kind", "enum", ["gold", "silver"])])
    (h,) = w2.load_text(text)
    assert w2.get(h, "Coins") == {"count": 12, "kind": "silver"} and len(w2.children(h)) == 1
    assert w2.to_text() == text
    path = tmp_path / "x.world"
    w.save(path)
    assert len(w2.load(path)) == 1 and len(w2.roots()) == 2
    with pytest.raises(ecs.WorldTextError) as e:
        w2.load_text("brightkiln-world 1\nentity #1\n  Nope x=1\n")
    assert e.value.line == 3 and e.value.message
    with pytest.raises(OSError):
        w2.load(tmp_path / "missing.world")
    many = ecs.World()
    for _ in range(40):
        many.spawn()
    assert len(w2.load_text(many.to_text())) == 40


def test_handles_are_released():
    before = (ecs.World.live_handles(), ecs.Schedule.live_handles())
    w, s = ecs.World(), ecs.Schedule()
    s.add("x", lambda world, ctx: None)
    s.run(w, 0.1)
    s.close()
    w.close()
    assert (ecs.World.live_handles(), ecs.Schedule.live_handles()) == before


def test_built_in_components_have_typed_getters_and_setters():
    """0.36 1c2b: the built-in components besides `Transform2D` as values (defaults from C's `_init` calls)."""
    w = ecs.World()
    e = w.spawn()
    assert (w.velocity(e), w.sprite(e), w.collider(e), w.camera_follow(e), w.name(e), w.body(e)) == \
        (None,) * 6
    w.set_velocity(e, ecs.VelocityValue(linear=(1, -2), angular=30))
    assert w.velocity(e) == ecs.VelocityValue(linear=(1.0, -2.0), angular=30.0)
    assert w.get(e, ecs.Velocity) == {"linear": (1.0, -2.0), "angular": 30.0}
    s = ecs.SpriteValue(7, frame=2, tint=(1, 2, 3, 4), flip_y=True, z=-3)
    assert (s.visible, s.pivot, s.flip_x) == (True, (0.0, 0.0), False)
    w.set_sprite(e, s)
    assert w.sprite(e) == s
    assert w.get(e, ecs.Sprite)["tint"] == (1, 2, 3, 4)
    k = ecs.ColliderValue.circle("dynamic", 5, sensor=True)
    assert (k.shape, k.kind, k.size, k.sensor) == ("circle", "dynamic", (5.0, 0.0), True)
    w.set_collider(e, k)
    assert w.collider(e) == k
    r = ecs.ColliderValue.rect("static", 4, 6)
    assert (r.shape, r.size) == ("rect", (4.0, 6.0))
    d = ecs.ColliderValue()
    assert d.shape == "rect" and d.kind == "static"
    w.set_camera_follow(e, ecs.CameraFollowValue(offset=(0, -10), priority=3))
    assert w.camera_follow(e) == ecs.CameraFollowValue(offset=(0.0, -10.0), priority=3, active=True)
    w.set_name(e, "héro")
    assert w.name(e) == "héro" and w.get(e, ecs.Name) == {"name": "héro"}
    with pytest.raises(TypeError):
        w.set_velocity(e, {"linear": (0, 0)})
    with pytest.raises(ValueError):
        ecs.ColliderValue(kind="floating")
    with pytest.raises(TypeError):
        ecs.SpriteValue(1, colour=(1, 2, 3, 4))
    with pytest.raises(ValueError):
        ecs.SpriteValue(1, tint=(1, 2, 3))
    w.destroy(e)
    with pytest.raises(ValueError, match="not alive"):
        w.velocity(e)
