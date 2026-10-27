"""The 2D camera (brightkiln.camera) from Python: settings, conversions, bounds, place, follow and shake."""
import math

import pytest

import brightkiln as bk
from brightkiln import camera, collide


@pytest.fixture
def cam():
    with camera.Camera((10, 20, 200, 100)) as c:
        yield c


def test_starts_with_world_matching_the_viewport(cam):
    assert cam.viewport == (10, 20, 200, 100)
    assert cam.center == (100.0, 50.0)
    assert cam.zoom == 1.0
    assert cam.world_to_screen((0, 0)) == (10.0, 20.0)
    assert cam.origin == (10.0, 20.0)
    assert cam.bounds is None and cam.target is None and cam.pixel_snap
    assert not cam.is_shaking and cam.shake_offset == (0.0, 0.0) and cam.shake_seed == 0
    assert cam.dead_zone == (0.0, 0.0) and cam.follow_speed == 0.0
    assert "Camera(" in repr(cam)


def test_scroll_center_and_conversions(cam):
    cam.scroll((5, -5))
    assert cam.center == (105.0, 45.0)
    cam.center = (0, 0)
    assert cam.world_to_screen((0, 0)) == (110.0, 70.0)
    assert cam.screen_to_world((110, 70)) == (0.0, 0.0)
    v = cam.visible_world
    assert isinstance(v, collide.Rect) and (v.x, v.y, v.w, v.h) == (-100, -50, 200, 100)


def test_zoom_clamps_and_zoom_about_keeps_the_point(cam):
    cam.zoom = 2
    assert cam.world_to_screen((cam.center[0] + 10, cam.center[1]))[0] == 130.0
    cam.zoom = 1e9
    assert cam.zoom == 1024.0
    cam.zoom = 1
    w = cam.screen_to_world((150, 90))
    cam.zoom_about((150, 90), 4)
    x, y = cam.world_to_screen(w)
    assert abs(x - 150) < 1e-3 and abs(y - 90) < 1e-3


def test_world_rect_to_screen_shares_edges(cam):
    cam.zoom = 1.37
    a = cam.world_rect_to_screen((0, 0, 7, 7))
    b = cam.world_rect_to_screen(collide.Rect(7, 0, 7, 7))
    assert a[0] + a[2] == b[0]


def test_bounds(cam):
    cam.bounds = (0, 0, 1000, 500)
    b = cam.bounds
    assert isinstance(b, collide.Rect) and (b.x, b.y, b.w, b.h) == (0, 0, 1000, 500)
    cam.center = (5000, 5000)
    assert cam.center == (900.0, 450.0)
    cam.bounds = collide.Rect(0, 0, 100, 100)  # smaller than the view across: centred on it that way
    assert cam.center[0] == 50.0
    cam.bounds = None
    assert cam.bounds is None
    with pytest.raises(ValueError):
        cam.bounds = (0, 0, -1, 5)


def test_pixel_snap(cam):
    cam.center = (0.3, 0.3)
    assert all(v == math.floor(v) for v in cam.origin)
    cam.pixel_snap = False
    assert not cam.pixel_snap and cam.origin[0] != math.floor(cam.origin[0])
    with pytest.raises(TypeError):
        cam.pixel_snap = 1


def test_place_matches_blit_keywords(cam):
    cam.center = (0, 0)
    cam.zoom = 2
    sprite = bk.Surface((4, 4))
    dest, opts = cam.place(sprite, (0, 0), pivot="center", flip=(True, False), alpha=200)
    assert dest == (110.0, 70.0)
    assert opts == {"scale": (2.0, 2.0), "angle": 0.0, "flip": (True, False), "pivot": (2.0, 2.0), "alpha": 200}
    _, opts = cam.place((8, 8), (0, 0), area=(4, 0, 4, 4))
    assert opts["area"] == (4, 0, 4, 4)
    assert cam.place((4, 4), (9000, 0)) is None
    screen = bk.Surface((220, 120))
    screen.set_clip(cam.viewport)
    sprite.fill((255, 0, 0))
    dest, opts = cam.place(sprite, (0, 0), pivot="center")
    screen.blit(sprite, dest, **opts)
    assert screen.get_at((110, 70)) == (255, 0, 0, 255) and screen.get_at((105, 70)) == (0, 0, 0, 0)


def test_follow_dead_zone_and_speed(cam):
    cam.follow((300, 200))
    assert cam.target == (300.0, 200.0)
    cam.update(1 / 60)
    assert cam.center == (300.0, 200.0)
    cam.dead_zone = (40, 20)
    cam.follow((310, 200))
    cam.update(0.1)
    assert cam.center[0] == 300.0
    cam.follow_speed = 5
    cam.follow((360, 200))
    cam.update(0.1)
    assert cam.center[0] == 320.0
    cam.update(-1)
    cam.update(float("nan"))
    assert cam.center[0] == 320.0
    cam.unfollow()
    assert cam.target is None


def test_shake_is_seeded_and_fades():
    def offsets(seed):
        with camera.Camera((0, 0, 100, 100)) as c:
            c.shake_seed = seed
            c.shake(8, 0.5, 20)
            out = []
            for _ in range(10):
                c.update(0.05)
                out.append(c.shake_offset)
            assert not c.is_shaking and c.shake_offset == (0.0, 0.0)
            return out

    a = offsets(7)
    assert a == offsets(7) and a != offsets(8)
    assert any(o != (0.0, 0.0) for o in a) and all(abs(x) <= 8 and abs(y) <= 8 for x, y in a)
    with camera.Camera((0, 0, 10, 10)) as c:
        c.shake(5, 10)
        assert c.is_shaking
        c.stop_shake()
        assert not c.is_shaking


@pytest.mark.parametrize("change", [
    lambda c: setattr(c, "center", (float("nan"), 0)),
    lambda c: setattr(c, "center", (1e30, 0)),
    lambda c: setattr(c, "zoom", 0),
    lambda c: setattr(c, "viewport", (0, 0, 0, 10)),
    lambda c: setattr(c, "dead_zone", (-1, 0)),
    lambda c: setattr(c, "follow_speed", -1),
    lambda c: setattr(c, "shake_seed", -1),
    lambda c: c.shake(-1, 1),
    lambda c: c.scroll((float("inf"), 0)),
])
def test_bad_values_raise_and_change_nothing(cam, change):
    before = (cam.center, cam.zoom, cam.viewport, cam.dead_zone, cam.follow_speed)
    with pytest.raises(ValueError):
        change(cam)
    assert (cam.center, cam.zoom, cam.viewport, cam.dead_zone, cam.follow_speed) == before


def test_bad_types():
    with pytest.raises(TypeError):
        camera.Camera((0, 0, 10.5, 10))
    with pytest.raises(TypeError):
        camera.Camera("big")
    with pytest.raises(ValueError):
        camera.Camera((0, 0, 10, -1))


def test_close_and_live_handles():
    before = camera.live_handles()
    c = camera.Camera((0, 0, 10, 10))
    assert camera.live_handles() == before + 1
    c.close()
    c.close()
    assert camera.live_handles() == before
    with pytest.raises(bk.BrightkilnError):
        c.zoom
    assert repr(c) == "Camera(closed)"


def test_parallax():
    cam = camera.Camera((0, 0, 200, 100))
    cam.center = (400, 50)
    far = cam.parallax(0.5, 1.0)
    assert far.center == (200, 50) and far.bounds is None and far.viewport == cam.viewport
    cam.scroll((10, 0))
    assert cam.parallax(0.5, 1.0, into=far) is far
    assert far.center == (205, 50)
    cam.bounds = (0, 0, 1000, 100)
    cam.zoom = 1.3
    cam.shake_seed = 4
    cam.shake(5, 1)
    cam.update(0.05)
    same = cam.parallax(1, 1)
    assert same.origin == cam.origin and same.shake_offset == cam.shake_offset
    for p in ((0, 0), (12.5, 7), (300, 80)):
        assert same.place((4, 4), p) == cam.place((4, 4), p)
    for bad in (-1, float("nan"), float("inf")):
        with pytest.raises(ValueError):
            cam.parallax(bad, 1)
    with pytest.raises(TypeError):
        cam.parallax(1, 1, into="cam")
