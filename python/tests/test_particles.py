"""Particles (brightkiln.particles) from Python: the seeded Rng, configs, emitters, particle sets and their emitter
views, replay determinism, tint and additive blits, and drawing on a surface and (when there is a GPU) a canvas,
which must agree within 2 per channel.

The GPU half needs a libbrightkiln built with `--features gpu` and a GPU (a software Vulkan driver works); it is
skipped otherwise, unless BRIGHTKILN_REQUIRE_GPU is set."""
import os

import pytest

import brightkiln as bk
from brightkiln import camera, gpu, particles

REQUIRE = bool(os.environ.get("BRIGHTKILN_REQUIRE_GPU"))
BG = (0, 0, 50, 255)


def still(burst=1, color=(200, 0, 0), size=4):
    return particles.EmitterConfig(rate=0, burst=burst, speed=0, life=10, size_start=size, size_end=size,
                                   colors=color)


def fountain():
    return particles.EmitterConfig(rate=120, spread=70, speed=(30, 90), gravity=(0, 150), life=(0.4, 1.2),
                                   size_start=(2, 6), size_end=0, spin=(-90, 90), rotation=(0, 360),
                                   colors=[(255, 230, 120), (255, 80, 0, 200), (80, 0, 0, 0)],
                                   shape=("circle", 6))


# ------------------------------------------------------------------ Rng and configs

def test_rng_replays_and_checks_input():
    a, b = particles.Rng(7), particles.Rng(7)
    assert [a.next_u32() for _ in range(5)] == [b.next_u32() for _ in range(5)]
    c = a.copy()
    assert a.next_f32() == c.next_f32()
    saved = a.state
    x = a.range(-1, 1)
    a.state = saved
    assert a.range(-1, 1) == x and -1 <= x < 1
    assert 0 <= a.below(6) < 6 and a.below(0) == 0
    assert a.chance(1) is True and a.chance(0) is False
    for bad in (lambda: a.range(0, float("inf")), lambda: a.chance(float("nan")), lambda: a.below(-1)):
        with pytest.raises(ValueError):
            bad()
    with pytest.raises(ValueError):
        particles.Rng(-1)


def test_config_defaults_settings_and_validation():
    cfg = particles.EmitterConfig()
    assert cfg.rate == 10 and cfg.max_particles == 256 and cfg.direction == 270
    assert cfg.shape == ("point",) and cfg.space == "world" and cfg.colors == ((255, 255, 255, 255),)
    cfg.shape = ("rect", 10, 4)
    assert cfg.shape == ("rect", 10, 4)
    cfg.shape = ("ring", 3)
    assert cfg.shape == ("ring", 3)
    cfg.life = 2
    assert cfg.life == (2, 2)
    cfg.colors = [(255, 200, 0), (255, 0, 0, 0)]
    assert cfg.color_at(0.5) == (255, 100, 0, 128)
    cfg.validate()
    assert cfg.copy() == cfg and cfg.copy() is not cfg
    for name, value in (("spread", 400), ("life", (2, 1)), ("max_particles", 0), ("drag", -1)):
        bad = cfg.copy()
        setattr(bad, name, value)
        with pytest.raises(ValueError):
            bad.validate()
        with pytest.raises(ValueError):
            particles.Emitter(bad)
    with pytest.raises(ValueError):
        cfg.rate = float("nan")
    with pytest.raises(ValueError):
        cfg.shape = ("triangle", 1)
    with pytest.raises(ValueError):
        cfg.shape = ("rect", 1)
    with pytest.raises(ValueError):
        cfg.space = "galaxy"
    with pytest.raises(ValueError):
        cfg.colors = [(1, 2, 3)] * 5
    with pytest.raises(TypeError):
        particles.EmitterConfig(speeed=3)
    with pytest.raises(TypeError):
        cfg.rate = "fast"


# ------------------------------------------------------------------ emitters and sets

def test_presets_read_write_and_report_lines(tmp_path):
    text = ("# a preset\nbrightkiln particles 1\nshape rect 40 4   # wide\nrate 120\nlife 0.5 1.5\n"
            "gravity 0 300\ncolors ffd040ff ff400000\nspace local\n")
    cfg = particles.EmitterConfig.from_text(text)
    assert cfg.shape == ("rect", 40.0, 4.0) and cfg.rate == 120 and cfg.life == (0.5, 1.5)
    assert cfg.gravity == (0, 300) and cfg.space == "local"
    assert cfg.colors == ((255, 208, 64, 255), (255, 64, 0, 0))
    assert cfg.speed == particles.EmitterConfig().speed  # left out: the default
    out = cfg.to_text()
    assert out.startswith("brightkiln particles 1\nshape rect 40 4\nrate 120\n") and "\nspeed 50\n" in out
    assert particles.EmitterConfig.from_text(out) == cfg
    assert particles.EmitterConfig().to_text().endswith(
        "\ncolors ffffffff\nspace world\ncollision off\nrestitution 0.5\nfriction 0\ncollision_mask ffffffff\n")

    for bad, line, words in [
        ("", 1, "empty text"),
        ("brightkiln particles 2\n", 1, "version 2"),
        ("brightkiln particles 1\n\nrate 1\nrate 2\n", 4, "set twice (first on line 3)"),
        ("brightkiln particles 1\nwind 3\n", 2, "is not a setting"),
        ("brightkiln particles 1\nspread 400\n", 2, "spread must be 0 to 360, not 400"),
        ("brightkiln particles 1\ncolors red\n", 2, "is not a colour"),
        ("brightkiln particles 1\ncollision stick\n", 2, "is not a collision (off, die, bounce)"),
        ("brightkiln particles 1\nrestitution 2\n", 2, "restitution must be 0 to 1, not 2"),
        ("brightkiln particles 1\ncollision_mask 12\n", 2, "is not a mask"),
    ]:
        with pytest.raises(particles.PresetParseError) as e:
            particles.EmitterConfig.from_text(bad)
        assert e.value.line == line and words in str(e.value)
        assert isinstance(e.value, ValueError)
    with pytest.raises(TypeError):
        particles.EmitterConfig.from_text(b"brightkiln particles 1\n")

    path = tmp_path / "sparks.txt"
    cfg.save(path)
    assert particles.EmitterConfig.load(path) == cfg
    assert particles.EmitterConfig.load(str(path)) == cfg
    path.write_text("brightkiln particles 1\nlife 2 1\n")
    with pytest.raises(particles.PresetParseError, match="min above max") as e:
        particles.EmitterConfig.load(path)
    assert e.value.line == 2
    with pytest.raises(OSError):
        particles.EmitterConfig.load(tmp_path / "missing.txt")
    with pytest.raises(OSError):
        cfg.save(tmp_path / "no" / "dir.txt")
    with pytest.raises(TypeError):
        cfg.save(3)
    wrong = particles.EmitterConfig(spread=500)  # setters check types; limits are checked on use
    with pytest.raises(ValueError):
        wrong.to_text()
    with pytest.raises(ValueError):
        wrong.save(tmp_path / "wrong.txt")


from hypothesis import given, settings, strategies as st  # noqa: E402

_num = st.floats(-1e6, 1e6, allow_nan=False, width=32)
_pos = st.floats(0, 1e6, allow_nan=False, width=32)


def _pair(values):
    return st.tuples(values, values).map(sorted).map(tuple)


@settings(max_examples=150, deadline=None)
@given(st.sampled_from(["point", "rect", "circle", "ring", "line"]), _pos, _pos, _pos,
       st.integers(0, particles.MAX_PARTICLES), st.integers(1, particles.MAX_PARTICLES),
       _pair(st.floats(2.0 ** -20, 3600, width=32)), _pair(_pos), _num, st.floats(0, 360, width=32), st.tuples(_num, _num),
       _pair(_num), st.lists(st.tuples(*[st.integers(0, 255)] * 4), min_size=1, max_size=4),
       st.sampled_from(["world", "local"]), st.sampled_from(["off", "die", "bounce"]),
       st.floats(0, 1, width=32), st.floats(0, 1, width=32), st.integers(0, 2**32 - 1))
def test_presets_round_trip_any_valid_config(kind, a, b, rate, burst, most, life, size, direction, spread, gravity,
                                             spin, colors, space, collision, restitution, friction, mask):
    shape = {"point": ("point",), "rect": ("rect", a, b)}.get(kind, (kind, a))
    cfg = particles.EmitterConfig(shape=shape, rate=rate, burst=burst, max_particles=most, life=life, speed=size,
                                  direction=direction, spread=spread, gravity=gravity, size_start=size, spin=spin,
                                  rotation=spin, colors=colors, space=space, collision=collision,
                                  restitution=restitution, friction=friction, collision_mask=mask)
    cfg.validate()
    text = cfg.to_text()
    back = particles.EmitterConfig.from_text(text)
    assert back == cfg and back.to_text() == text


@settings(max_examples=200, deadline=None)
@given(st.lists(st.lists(st.sampled_from(list("abcdeflopr0123456789 .-+e#\t") + [
    "shape ", "rate ", "life ", "colors ", "space ", "gravity ", "ring ", "world", "ff8000ff", "\u00e9"]),
    max_size=8).map("".join), max_size=10))
def test_random_preset_text_raises_only_parse_errors(lines):
    text = "brightkiln particles 1\n" + "\n".join(lines)
    try:
        cfg = particles.EmitterConfig.from_text(text)
    except particles.PresetParseError as e:
        assert 2 <= e.line <= len(lines) + 1
    else:
        cfg.validate()
        assert particles.EmitterConfig.from_text(cfg.to_text()) == cfg


def test_emitter_lifecycle():
    e = particles.Emitter(still(burst=5), seed=3)
    assert not e.is_emitting() and e.is_done()
    e.position = (10, 20)
    e.start()
    assert e.is_emitting() and e.count() == 5 and len(e) == 5
    p = e.particles()[0]
    assert p.pos == (10, 20) and p.color == (200, 0, 0, 255) and p.size == 4 and p.progress == 0
    cfg = e.config
    cfg.space, cfg.max_particles = "local", 6
    e.config = cfg
    e.position = (15, 20)
    assert e.particles()[-1].pos == (15, 20)
    e.angle = 45
    assert e.angle == 45
    e.burst(3)
    assert e.dropped() == 2
    e.clear()
    e.stop()
    assert e.is_done()
    with pytest.raises(ValueError):
        e.position = (float("nan"), 0)
    with pytest.raises(ValueError):
        e.burst(-1)
    e.close()
    e.close()
    with pytest.raises(bk.BrightkilnError):
        e.start()


def run(seed, steps=50):
    e = particles.Emitter(fountain(), seed)
    e.position = (40, 60)
    e.start()
    for i in range(steps):
        e.angle = i * 3
        e.update(1 / 60)
    return e


def test_replay_is_bit_identical():
    a, b = run(99), run(99)
    assert a.particles() == b.particles() and a.count() > 40
    assert run(98).particles() != a.particles()
    saved, copy = a.rng_state, a.copy()
    a.update(0.1)
    copy.update(0.1)
    assert a.particles() == copy.particles()
    copy.rng_state = saved
    assert copy.rng_state == saved


def test_particle_set_spawn_add_views_remove():
    import gc

    gc.collect()
    before = particles.live_handles()
    s = particles.ParticleSet(seed=1)
    puff = still(burst=12)
    puff.duration, puff.life = 0.01, 0.25
    one = s.spawn(puff, (40, 60))
    assert one == 1 and one in s and s.is_one_shot(one)
    torch = particles.Emitter(particles.EmitterConfig(rate=30, speed=0), seed=5)
    two = s.add(torch)
    assert two == 2 and not s.is_one_shot(two) and len(s) == 2 and s.ids() == [1, 2]
    view = s.get(two)
    view.position = (5, 5)
    view.start()
    assert view.is_emitting() and not torch.is_emitting()
    assert s.get(77) is None
    assert s.particle_count() == 12
    for _ in range(30):
        s.update(1 / 60)
    assert one not in s
    assert s.particles()[0].pos == (5, 5)
    taken = s.remove(two)
    assert taken.count() > 0 and s.remove(two) is None
    with pytest.raises(ValueError):
        view.count()
    s.clear()
    assert len(s) == 0 and s.spawn(puff, (0, 0)) == 3
    s.close()
    with pytest.raises(bk.BrightkilnError):
        s.update(0.1)
    del view, taken, torch, s
    gc.collect()
    assert particles.live_handles() == before


def test_set_replays():
    def go():
        s = particles.ParticleSet(seed=4)
        for i in range(5):
            cfg = fountain()
            cfg.duration = 0.3
            s.spawn(cfg, (10 * i, 50))
            for _ in range(7):
                s.update(1 / 60)
        return s.particles()

    assert go() == go()


# ------------------------------------------------------------------ drawing

def test_draw_solid_squares_discs_and_add():
    dst = bk.Surface((16, 16))
    dst.fill(BG)
    e = particles.Emitter(still(), 0)
    e.position = (8, 8)
    e.start()
    dst.draw_particles(e)
    green = particles.Particle(pos=(2, 2), size=2, color=(0, 255, 0))
    dst.draw_particles([green], particles.Style(blend="add"))
    assert dst.get_at((6, 6)) == (200, 0, 0, 255) and dst.get_at((10, 10)) == BG
    assert dst.get_at((1, 1)) == (0, 255, 50, 255) and dst.get_at((3, 3)) == BG
    cam = camera.Camera((0, 0, 16, 16))
    cam.zoom = 2
    s = particles.ParticleSet()
    s.add(e)
    dst.fill((0, 0, 0))
    dst.draw_particles(s, particles.Style(shape="disc"), cam)
    assert dst.get_at((8, 8)) == (200, 0, 0, 255) and dst.get_at((0, 0)) == (0, 0, 0, 255)


def test_draw_sprites_and_bad_styles():
    img = bk.Surface((2, 2))
    img.fill((255, 255, 255))
    e = particles.Emitter(still(), 0)
    e.position = (8, 8)
    e.start()
    dst = bk.Surface((16, 16))
    dst.draw_particles(e, particles.Style(image=img))
    assert dst.get_at((6, 6)) == (200, 0, 0, 255) and dst.get_at((5, 5)) == (0, 0, 0, 0)
    dst.draw_particles(e, particles.Style(image=img, sheet=bk.SpriteSheet(img, (1, 1)), frames=4))
    with pytest.raises(ValueError):
        particles.Style(shape="star")
    with pytest.raises(ValueError):
        particles.Style(blend="multiply")
    with pytest.raises(ValueError):
        particles.Style(sheet=bk.SpriteSheet(img, (1, 1)))
    with pytest.raises(TypeError):
        particles.Style(image="pic.png")
    with pytest.raises(ValueError):
        dst.draw_particles(e, particles.Style(image=dst))
    with pytest.raises(TypeError):
        dst.draw_particles([1, 2])
    with pytest.raises(TypeError):
        dst.draw_particles(e, "add")


def test_blit_tint_and_add():
    img = bk.Surface((2, 2))
    img.fill((255, 255, 255))
    dst = bk.Surface((8, 2))
    dst.fill(BG)
    dst.blit(img, (0, 0), tint=(128, 255, 0))
    dst.blit(img, (4, 0), tint=(128, 255, 0), blend="add")
    assert dst.get_at((0, 0)) == (128, 255, 0, 255) and dst.get_at((4, 0)) == (128, 255, 50, 255)
    with pytest.raises(ValueError):
        dst.blit(img, (0, 0), blend="screen")
    with pytest.raises(ValueError):
        dst.blit(img, (0, 0), tint=(300, 0, 0))
    cam = camera.Camera((0, 0, 8, 8))
    _, opts = cam.place(img, (3, 3), tint=(1, 2, 3, 4), blend="add")
    assert opts["tint"] == (1, 2, 3, 4) and opts["blend"] == "add"
    _, opts = cam.place(img, (3, 3))
    assert "tint" not in opts and "blend" not in opts


# ------------------------------------------------------------------ GPU

@pytest.fixture(scope="module")
def ctx():
    reason = None
    if not gpu.HAS_GPU:
        reason = "libbrightkiln was built without GPU support"
    else:
        try:
            return gpu.default_context()
        except (bk.BrightkilnError, RuntimeError) as e:
            reason = str(e)
    if REQUIRE:
        pytest.fail(f"{reason} (and BRIGHTKILN_REQUIRE_GPU is set)")
    pytest.skip(reason)


def close(a, b):
    return max(abs(x - y) for x, y in zip(a.to_bytes(), b.to_bytes())) <= 2


@pytest.mark.parametrize("style", ["square", "disc", "sprite", "frames"])
@pytest.mark.parametrize("blend", ["alpha", "add"])
@pytest.mark.parametrize("zoom", [None, 1.6])
def test_canvas_matches_surface(ctx, style, blend, zoom):
    img = bk.Surface((4, 2))
    for i in range(8):
        img.set_at((i % 4, i // 4), (i * 37 % 256, 255 - i * 20, i * 61 % 256, 120 + i * 15))
    gimg = ctx.image(img)
    sheet = bk.SpriteSheet(img, (2, 2))
    kw = {"square": {}, "disc": {"shape": "disc"}, "sprite": {}, "frames": {"sheet": sheet, "frames": 2}}[style]
    soft_style = particles.Style(blend=blend, image=img if style in ("sprite", "frames") else None, **kw)
    gpu_style = particles.Style(blend=blend, image=gimg if style in ("sprite", "frames") else None, **kw)
    cam = None
    if zoom:
        cam = camera.Camera((3, 2, 50, 40))
        cam.zoom = zoom
        cam.center = (40, 50)
    e = run(5, steps=40)
    soft, cv = bk.Surface((64, 56)), ctx.canvas((64, 56))
    soft.fill((10, 20, 30))
    cv.clear((10, 20, 30))
    soft.draw_particles(e, soft_style, cam)
    cv.draw_particles(e, gpu_style, cam)
    assert close(soft, cv.read())
    assert soft.to_bytes() != bk.Surface((64, 56)).to_bytes()


def test_canvas_draws_sets_and_lists_and_checks_images(ctx):
    s = particles.ParticleSet(3)
    s.add(run(1, steps=20))
    soft, cv = bk.Surface((64, 64)), ctx.canvas((64, 64))
    soft.draw_particles(s.particles(), particles.Style(blend="add"))
    cv.draw_particles(s, particles.Style(blend="add"))
    assert close(soft, cv.read())
    img = bk.Surface((2, 2))
    with pytest.raises(TypeError):
        cv.draw_particles(s, particles.Style(image=img))
    with pytest.raises(TypeError):
        soft.draw_particles(s, particles.Style(image=ctx.image(img)))
    with pytest.raises(bk.BrightkilnError):
        cv.draw_particles(s, particles.Style(image=gpu.Context().image(img)))


def test_canvas_blit_tint_and_add(ctx):
    img = bk.Surface((3, 3))
    for i in range(9):
        img.set_at((i % 3, i // 3), (i * 29 % 256, 200, i * 50 % 256, 90 + i * 18))
    soft, cv = bk.Surface((12, 12)), ctx.canvas((12, 12))
    soft.fill((40, 50, 60))
    cv.clear((40, 50, 60))
    for o in ({"tint": (200, 100, 50, 180)}, {"blend": "add"}, {"tint": (90, 255, 255), "blend": "add", "angle": 30}):
        soft.blit(img, (4.3, 3.7), **o)
        cv.blit(ctx.image(img), (4.3, 3.7), **o)
    assert close(soft, cv.read())


# ------------------------------------------------------------------ collision

from brightkiln import collide, tiles  # noqa: E402


def _rain(collision, **kw):
    settings = dict(rate=120, direction=90, spread=4, speed=(100, 3000), gravity=(0, 600), life=3,
                    max_particles=2000, collision=collision)
    settings.update(kw)
    return particles.EmitterConfig(**settings)


def _floor_grid():
    layer = tiles.TileLayer.from_text("brightkiln tiles 1\nsize 8 4\ntile 16 16\nrows\n. . . . . . . .\n"
                                      ". . . . . . . .\n. . . . . . . .\n1 1 1 1 1 1 1 1\n")
    solid = tiles.TileCollider(layer)
    grid = collide.SpatialGrid(32)
    solid.sync(layer, grid)
    return layer, solid, grid


def test_collision_settings():
    cfg = particles.EmitterConfig()
    assert (cfg.collision, cfg.restitution, cfg.friction, cfg.collision_mask) == ("off", 0.5, 0.0, 0xFFFFFFFF)
    cfg = particles.EmitterConfig(collision="bounce", restitution=0.25, friction=1, collision_mask=6)
    assert (cfg.collision, cfg.restitution, cfg.friction, cfg.collision_mask) == ("bounce", 0.25, 1.0, 6)
    with pytest.raises(ValueError):
        cfg.collision = "stick"
    with pytest.raises(ValueError):
        cfg.collision_mask = 2**32
    with pytest.raises(TypeError):
        cfg.restitution = "high"
    for bad in [dict(restitution=1.5), dict(friction=-0.1), dict(friction=float("nan"))]:
        with pytest.raises(ValueError):
            particles.EmitterConfig(**bad).validate()


def test_bounce_and_die_on_tiles():
    layer, solid, grid = _floor_grid()
    e = particles.Emitter(_rain("bounce", friction=0.5), seed=5)
    e.position = (64, 8)
    e.start()
    for _ in range(90):
        e.update(1 / 60, grid)
    ps = e.particles()
    assert len(ps) > 100 and e.hits() > 0
    assert all(p.pos[1] < 48 for p in ps)  # none got through the floor, however fast

    plain = particles.Emitter(_rain("bounce", friction=0.5), seed=5)
    plain.position = (64, 8)
    plain.start()
    for _ in range(90):
        plain.update(1 / 60)  # no grid: no collision
    assert plain.hits() == 0 and any(p.pos[1] > 64 for p in plain.particles())

    effects = particles.ParticleSet(seed=2)
    one = effects.spawn(_rain("die", rate=0, burst=40, duration=0.01, life=100), (64, 8))
    masked = effects.spawn(_rain("die", rate=0, burst=40, duration=0.01, life=100, collision_mask=0), (64, 8))
    for _ in range(120):
        effects.update(1 / 60, grid)
    assert one not in effects and masked in effects  # all of `one` died on the floor; the mask let the rest through
    with pytest.raises(TypeError):
        effects.update(1 / 60, layer)


def test_collision_with_a_world_and_determinism():
    layer = tiles.TileLayer.from_text("brightkiln tiles 1\nsize 8 4\ntile 16 16\nrows\n1 1 1 1 1 1 1 1\n"
                                      "1 . . . . . . 1\n1 . . . . . . 1\n1 1 1 1 1 1 1 1\n")  # a closed box
    world = collide.World(32)
    tiles.TileCollider(layer).sync(layer, world)

    def run(seed, target):
        e = particles.Emitter(_rain("bounce", spread=360, restitution=0.7), seed=seed)
        e.position = (64, 32)
        e.start()
        for _ in range(60):
            e.update(1 / 60, target)
        return e

    a, b = run(9, world), run(9, world)
    assert a.particles() == b.particles() and a.hits() == b.hits() > 0
    assert all(16 < p.pos[0] < 112 and 16 < p.pos[1] < 48 for p in a.particles())  # all still inside the box
    view = particles.ParticleSet(seed=1)
    vid = view.add(particles.Emitter(_rain("die"), seed=1))
    em = view.get(vid)
    em.start()
    for _ in range(60):
        em.update(1 / 60, world)  # a view of an emitter in a set collides too
    assert em.hits() > 0
