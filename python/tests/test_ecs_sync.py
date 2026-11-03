"""brightkiln.ecs built-ins, syncs, sprite drawing and editor views (through the C API)."""
import os

import pytest

import brightkiln as bk
from brightkiln import collide, ecs, gpu, ui
from brightkiln.camera import Camera
from brightkiln.particles import EmitterConfig, ParticleSet

DT = 1 / 60


def key(cid, field):
    return cid << 32 | (field + 1) << 8


def test_velocity_by_call_and_by_system():
    a, b = ecs.World(), ecs.World()
    ea, eb = a.spawn(), b.spawn()
    for w, e in ((a, ea), (b, eb)):
        w.set_transform(e, ecs.Transform((10, 20)))
        w.add(e, ecs.Velocity, linear=(60.0, -30.0), angular=720.0)
    s = ecs.Schedule()
    s.add("velocity", ecs.VelocitySystem())
    s.add("transforms", ecs.PropagateSystem())
    for _ in range(30):
        a.integrate_velocity(DT)
        s.run(b, DT)
    assert a.transform(ea).pos == b.transform(eb).pos
    assert abs(a.transform(ea).pos[0] - 40.0) < 1e-3
    assert b.global_transform(eb).pos == b.transform(eb).pos
    with pytest.raises(ValueError, match="dt must be finite and not negative"):
        a.integrate_velocity(-1)


def faller(w):
    e = w.spawn()
    w.set_transform(e, ecs.Transform((50, 10)))
    w.add(e, ecs.Collider, kind="dynamic", size=(8.0, 8.0))
    return e


def test_physics_sync_by_system_and_by_calls():
    pa, pb = collide.World(64, gravity=(0, 400)), collide.World(64, gravity=(0, 400))
    wa, wb = ecs.World(), ecs.World()
    ea, eb = faller(wa), faller(wb)
    sa, sb = ecs.PhysicsSync(pa), ecs.PhysicsSync(pb)
    assert sb.physics is pb
    s = ecs.Schedule()
    s.add("physics", sa)
    sa.close()  # the schedule keeps its own reference
    with pytest.raises(bk.BrightkilnError):
        sa.push(wa)
    for i in range(20):
        s.run(wa, DT)
        if i % 2:
            sb.update(wb, DT)
        else:
            sb.push(wb)
            assert sb.step(DT) >= 0
            sb.pull(wb)
    assert wa.transform(ea).pos == wb.transform(eb).pos
    assert wb.transform(eb).pos[1] > 10
    body = wb.get(eb, ecs.Body)["id"]
    assert sb.entity_of(body) == eb and sb.entity_of(body + 100) is None
    assert sb.bodies() == [(body, eb)]
    wb.remove(eb, ecs.Collider)
    sb.push(wb)
    assert sb.bodies() == []
    sb.close()


def test_anim_sync_plays_clips_and_reports_the_end():
    w = ecs.World()
    e = w.spawn()
    w.add(e, ecs.Sprite, image=1)
    w.add(e, ecs.SpriteAnim, clip="hit")
    with ecs.AnimSync() as a:
        a.add_clip("hit", bk.Animation([4, 5, 6], 0.1, "once"))
        a.add_clip("idle", bk.Animation([0]))
        assert a.clip_names() == ["hit", "idle"]
        copy = a.clip("hit")
        assert copy.frame == 4 and copy.mode == "once"
        assert a.clip("nope") is None
        cursor = ecs.EventCursor()
        s = ecs.Schedule()
        s.add("anim", a)
        for _ in range(7):
            s.run(w, DT)
        assert w.get(e, ecs.Sprite)["frame"] == 5
        a.update(w, 1.0)
        assert w.get(e, ecs.Sprite)["frame"] == 6 and not w.get(e, ecs.SpriteAnim)["playing"]
        assert [ev["entity"] for _, ev in w.read_events(ecs.AnimFinished, cursor)] == [e]
        assert a.remove_clip("hit") and not a.remove_clip("hit")


def test_emitter_and_camera_syncs():
    w = ecs.World()
    torch = w.spawn()
    w.set_transform(torch, ecs.Transform((100, 50)))
    w.add(torch, ecs.Emitter, preset="smoke")
    ps = ParticleSet(7)
    es = ecs.EmitterSync(ps)
    assert es.particles is ps
    es.add_preset("smoke", EmitterConfig())
    assert es.preset_names() == ["smoke"] and isinstance(es.preset("smoke"), EmitterConfig)
    assert es.preset("fog") is None
    es.update(w, DT)
    eid = w.get(torch, ecs.Emitter)["id"]
    assert eid != 0 and es.entity_of(eid) == torch
    assert es.remove_preset("smoke")

    cam = Camera((0, 0, 320, 240))
    cs = ecs.CameraSync(cam)
    assert ecs.CameraSync.target(w) is None
    hero = w.spawn()
    w.set_transform(hero, ecs.Transform((300, 200)))
    w.add(torch, ecs.CameraFollow)
    w.add(hero, ecs.CameraFollow, priority=3)
    w.propagate_transforms()
    assert ecs.CameraSync.target(w) == hero
    assert cs.update(w, DT) == hero
    w.destroy(hero)
    assert cs.update(w, DT) == torch
    s = ecs.Schedule()
    s.add("emitters", es)
    s.add("camera", cs)
    s.run(w, DT)
    es.close()
    cs.close()
    with pytest.raises(TypeError):
        ecs.CameraSync(ps)


def picture(w, h, seed):
    data = bytes(((i * 37 + seed) % 256) | 0x80 for i in range(w * h * 4))
    return bk.image.frombytes(data, (w, h))


def scene():
    w = ecs.World()
    a, b = w.spawn(), w.spawn()
    w.add(a, ecs.Sprite, image=1, frame=1, z=2)
    w.set_transform(a, ecs.Transform((20, 12)))
    w.add(b, ecs.Sprite, image=2, pivot=(4.0, 4.0), tint=(255, 128, 128, 255))
    w.set_transform(b, ecs.Transform((10, 10), 30.0, (2.0, 1.0)))
    ghost = w.spawn()
    w.add(ghost, ecs.Sprite, image=9)
    return w, a, b, ghost


def test_sprite_draws_and_drawing():
    w, a, b, ghost = scene()
    draws = w.sprite_draws()
    assert [d.entity for d in draws] == [b, ghost, a]
    d = draws[0]
    assert (d.image, d.frame, d.z, d.pos, d.angle, d.scale, d.pivot) == (2, 0, 0, (10.0, 10.0), 30.0, (2.0, 1.0),
                                                                          (4.0, 4.0))
    assert d.tint == (255, 128, 128, 255) and not d.flip_x and not d.flip_y
    sheet = bk.SpriteSheet((16, 8), (8, 8))
    images = {1: (picture(16, 8, 1), sheet), 2: picture(8, 8, 2)}
    got = bk.Surface((48, 32))
    ecs.draw_sprites(got, draws, images)
    # Drawing them one at a time in order gives the same picture.
    one = bk.Surface((48, 32))
    for x in draws:
        ecs.draw_sprites(one, [x], images)
    assert got.to_bytes() == one.to_bytes() and any(got.to_bytes())
    assert draws[2].place((16, 8), sheet) == (20.0, 12.0)
    assert draws[2].place((16, 8), bk.SpriteSheet((8, 8), (8, 8))) is None
    cam = Camera((0, 0, 48, 32))
    cam.center = (500, 500)
    assert draws[2].place((16, 8), sheet, cam) is None
    with pytest.raises(TypeError):
        ecs.draw_sprites(got, draws, {1: "nope"})


def test_gpu_sprites_match_software():
    if not gpu.HAS_GPU:
        pytest.skip("built without GPU support")
    try:
        ctx = gpu.default_context()
    except (bk.BrightkilnError, RuntimeError) as e:
        if os.environ.get("BRIGHTKILN_REQUIRE_GPU"):
            raise
        pytest.skip(str(e))
    w, *_ = scene()
    draws = w.sprite_draws()
    sheet = bk.SpriteSheet((16, 8), (8, 8))
    pics = {1: picture(16, 8, 1), 2: picture(8, 8, 2)}
    soft = bk.Surface((48, 32))
    ecs.draw_sprites(soft, draws, {1: (pics[1], sheet), 2: pics[2]})
    canvas = gpu.Canvas((48, 32), ctx)
    ecs.draw_sprites(canvas, draws, {1: (gpu.Image(pics[1], ctx), sheet), 2: gpu.Image(pics[2], ctx)})
    hard = canvas.read()
    assert max(abs(x - y) for x, y in zip(soft.to_bytes(), hard.to_bytes())) <= 2


def test_editor_views_in_a_ui():
    w = ecs.World()
    parent, e = w.spawn(), w.spawn()
    w.add(parent, ecs.Name, name="Root")
    w.set_transform(parent, ecs.Transform((100, 0)))
    w.set_transform(e, ecs.Transform((5, 6)))
    w.set_parent(e, parent)
    w.propagate_transforms()
    u = ui.Ui(320, 400)
    insp = u.add_inspector(u.root)
    u.set_size(insp, ui.Size.fill(1), ui.Size.fill(1))
    view = ecs.EntityInspector(w, e)
    assert view.world is w and view.entity == e
    u.set_inspector_source(insp, view)
    u.layout()
    pos_key = key(ecs.Transform2D.id, 0)
    assert u.inspector_widget(insp, pos_key) is not None
    assert u.inspector_widget(insp, key(ecs.Name.id, 0)) is None
    view.entity = parent
    u.inspector_refresh(insp)
    assert u.inspector_widget(insp, key(ecs.Name.id, 0)) is not None
    view.entity = None
    assert view.entity is None
    view.close()
    u.inspector_refresh(insp)  # the Ui keeps the source

    tree = u.add_tree(u.root)
    u.set_view_source(tree, ecs.Outliner(w))
    assert u.view_row_count(tree) == 1
    u.set_expanded(tree, parent, True)
    assert u.view_row_count(tree) == 2
    with pytest.raises(ValueError, match="kind of widget"):
        u.set_view_source(u.root, ecs.Outliner(w))
    with pytest.raises(TypeError):
        ecs.Outliner(42)


def test_handles_are_released():
    before = [ecs.PhysicsSync.live_handles(), ecs.AnimSync.live_handles(), ecs.EmitterSync.live_handles(),
              ecs.CameraSync.live_handles(), ecs.EntityInspector.live_handles()]
    w = ecs.World()
    objs = [ecs.PhysicsSync(collide.World(64)), ecs.AnimSync(), ecs.EmitterSync(ParticleSet()),
            ecs.CameraSync(Camera((0, 0, 10, 10))), ecs.EntityInspector(w)]
    for o in objs:
        o.close()
        o.close()
    after = [ecs.PhysicsSync.live_handles(), ecs.AnimSync.live_handles(), ecs.EmitterSync.live_handles(),
             ecs.CameraSync.live_handles(), ecs.EntityInspector.live_handles()]
    assert after == before
