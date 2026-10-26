"""Tile layers (brightkiln.tiles) from Python: ids, cells, geometry, the text format, and drawing on a surface and
(when there is a GPU) a canvas, which must agree.

The GPU half needs a libbrightkiln built with `--features gpu` and a GPU (a software Vulkan driver works); it is
skipped otherwise, unless BRIGHTKILN_REQUIRE_GPU is set."""
import os

import pytest

import brightkiln as bk
from brightkiln import camera, collide, gpu, tiles

RED, GREEN, BLUE, BLACK = (255, 0, 0, 255), (0, 255, 0, 255), (0, 0, 255, 255), (0, 0, 0, 255)
REQUIRE = bool(os.environ.get("BRIGHTKILN_REQUIRE_GPU"))


def tile_image():
    """4x2: frame 0 solid red; frame 1 green on the left column, blue on the right."""
    s = bk.Surface((4, 2))
    s.fill(RED)
    for y in range(2):
        s.set_at((2, y), GREEN)
        s.set_at((3, y), BLUE)
    return s


def test_ids_and_frames():
    assert tiles.tile_id(0) == 1
    assert tiles.tile_id(4, flip_x=True, diag=True) == 5 | tiles.FLIP_X | tiles.DIAG
    assert tiles.tile_frame(5 | tiles.FLIP_Y) == 4
    assert tiles.tile_frame(0) is None and tiles.tile_frame(tiles.FLIP_X) is None
    assert tiles.FRAME_MASK == 0x1FFF_FFFF and tiles.MAX_CELLS == 1 << 24
    with pytest.raises(ValueError):
        tiles.tile_id(tiles.FRAME_MASK)
    with pytest.raises(TypeError):
        tiles.tile_id(0, flip_x=1)
    with pytest.raises(ValueError):
        tiles.tile_frame(-1)


def test_settings():
    with tiles.TileLayer(4, 3, (2, 2)) as layer:
        assert (layer.width, layer.height, layer.tile_size) == (4, 3, (2.0, 2.0))
        assert layer.offset == (0.0, 0.0) and layer.opacity == 255 and layer.visible
        layer.tile_size = (3, 5)
        layer.offset = (10, -4)
        layer.opacity = 128
        layer.visible = False
        assert (layer.tile_size, layer.offset, layer.opacity, layer.visible) == ((3.0, 5.0), (10.0, -4.0), 128, False)
        for bad in [lambda: setattr(layer, "tile_size", (0, 1)), lambda: setattr(layer, "offset", (float("nan"), 0)),
                    lambda: setattr(layer, "opacity", 256), lambda: setattr(layer, "offset", (1e30, 0))]:
            with pytest.raises(ValueError):
                bad()
        assert (layer.tile_size, layer.offset, layer.opacity) == ((3.0, 5.0), (10.0, -4.0), 128)
        assert "4x3" in repr(layer)


def test_cells():
    layer = tiles.TileLayer(4, 4, (1, 1))
    assert layer.get(0, 0) == 0 and layer.get(4, 0) is None and layer.get(-1, 0) is None
    layer.set(3, 3, 7)
    assert layer.get(3, 3) == 7
    with pytest.raises(ValueError):
        layer.set(4, 0, 1)
    with pytest.raises(ValueError):
        layer.set(-1, 0, 1)
    layer.fill_rect(2, 2, 10, 10, 9)
    layer.fill_rect(-5, -5, 6, 6, 3)  # only (0, 0) is inside
    cells = layer.tiles()
    assert len(cells) == 16 and cells[0] == 3 and cells[1] == 0 and cells[10] == 9 and cells[15] == 9
    cells[1] = 2
    layer.set_tiles(cells)
    assert layer.get(1, 0) == 2
    with pytest.raises(ValueError):
        layer.set_tiles(cells[:-1])
    layer.clear()
    assert set(layer.tiles()) == {0}


def test_geometry():
    layer = tiles.TileLayer(4, 4, (3, 5))
    layer.offset = (10, -4)
    r = layer.cell_rect(1, 2)
    assert isinstance(r, collide.Rect) and (r.x, r.y, r.w, r.h) == (13, 6, 3, 5)
    assert layer.cell_rect(4, 0) is None
    b = layer.world_bounds
    assert (b.x, b.y, b.w, b.h) == (10, -4, 12, 20)
    assert layer.cell_at((13, 6)) == (1, 2) and layer.cell_at((0, 0)) is None
    x0, y0, x1, y1 = layer.cells_in((13.5, 6.5, 0.5, 0.5))
    assert x0 <= 1 < x1 <= 3 and y0 <= 2 < y1 <= 4
    x0, y0, x1, y1 = layer.cells_in(collide.Rect(-900, -900, 10, 10))
    assert x0 == x1 or y0 == y1


def test_text_round_trip_and_errors(tmp_path):
    layer = tiles.TileLayer(3, 2, (8, 8))
    layer.set(1, 0, tiles.tile_id(1, flip_x=True))
    layer.set(2, 1, tiles.tile_id(0, diag=True, flip_y=True))
    layer.opacity, layer.visible, layer.offset = 100, False, (4, 2)
    text = layer.to_text()
    assert text.startswith("brightkiln tiles 1")
    copy = tiles.TileLayer.from_text(text)
    assert copy.tiles() == layer.tiles() and (copy.opacity, copy.visible, copy.offset) == (100, False, (4.0, 2.0))
    with pytest.raises(tiles.TileParseError) as e:
        tiles.TileLayer.from_text("brightkiln tiles 1\nsize 2 1\ntile 8 8\nrows\n1 zz\n")
    assert e.value.line == 5 and isinstance(e.value, ValueError) and "line 5" in str(e.value)
    path = tmp_path / "level.txt"
    layer.save(path)
    assert tiles.TileLayer.load(str(path)).tiles() == layer.tiles()
    with pytest.raises(OSError):
        tiles.TileLayer.load(tmp_path / "missing.txt")
    with pytest.raises(OSError):
        layer.save(tmp_path / "no" / "such" / "dir.txt")
    with pytest.raises(TypeError):
        tiles.TileLayer.from_text(b"bytes")


def test_bad_layers():
    for args in [(0, 4, (1, 1)), (4, 4, (0, 1)), (5000, 5000, (1, 1)), (-1, 4, (1, 1))]:
        with pytest.raises(ValueError):
            tiles.TileLayer(*args)
    with pytest.raises(TypeError):
        tiles.TileLayer(4, 4, 1)


def build():
    """A 4x4 layer of 2x2 cells (world = screen with an 8x8 camera): frame 0, frame 1, frame 1 flipped, frame 1
    turned across the diagonal along the top row."""
    layer = tiles.TileLayer(4, 4, (2, 2))
    layer.set(0, 0, tiles.tile_id(0))
    layer.set(1, 0, tiles.tile_id(1))
    layer.set(2, 0, tiles.tile_id(1, flip_x=True))
    layer.set(3, 0, tiles.tile_id(1, diag=True))
    return layer, camera.Camera((0, 0, 8, 8))


def check_drawn(s):
    assert s.get_at((0, 0)) == RED and s.get_at((1, 1)) == RED
    assert s.get_at((2, 0)) == GREEN and s.get_at((3, 0)) == BLUE
    assert s.get_at((4, 0)) == BLUE and s.get_at((5, 0)) == GREEN
    assert s.get_at((6, 0)) == GREEN and s.get_at((7, 0)) == GREEN and s.get_at((6, 1)) == BLUE
    assert s.get_at((0, 2)) == BLACK and s.get_at((7, 7)) == BLACK


def test_draw_on_a_surface():
    layer, cam = build()
    ts = tiles.TileSet(tile_image(), (2, 2))
    assert len(ts) == 2 and isinstance(ts.sheet, bk.SpriteSheet) and ts.image.get_size() == (4, 2)
    s = bk.Surface((8, 8))
    s.fill(BLACK)
    s.draw_tiles(layer, ts, cam)
    check_drawn(s)
    s.fill(BLACK)
    layer.visible = False
    s.draw_tiles(layer, ts, cam)
    assert s.get_at((0, 0)) == BLACK
    layer.visible = True
    cam.viewport = (0, 0, 4, 8)
    cam.center = (2, 4)
    s.draw_tiles(layer, ts, cam)
    assert s.get_at((3, 0)) == BLUE and s.get_at((4, 0)) == BLACK
    with pytest.raises(ValueError):
        s.draw_tiles(layer, tiles.TileSet(s, (2, 2)), cam)
    with pytest.raises(TypeError):
        s.draw_tiles(layer, ts, None)
    with pytest.raises(TypeError):
        s.draw_tiles(ts, layer, cam)
    with pytest.raises(TypeError):
        tiles.TileSet((4, 2), (2, 2))


def test_close_and_live_handles():
    before = tiles.live_handles()
    layer = tiles.TileLayer(2, 2, (1, 1))
    copy = tiles.TileLayer.from_text(layer.to_text())
    assert tiles.live_handles() == before + 2
    layer.close()
    copy.close()
    layer.close()
    assert tiles.live_handles() == before
    with pytest.raises(bk.BrightkilnError):
        layer.width
    assert repr(layer) == "TileLayer(closed)"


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
        pytest.fail(f"GPU required but unavailable: {reason}")
    pytest.skip(reason)


def test_draw_on_a_canvas(ctx):
    layer, cam = build()
    cv = ctx.canvas((8, 8))
    cv.clear(BLACK)
    cv.draw_tiles(layer, tiles.TileSet(ctx.image(tile_image()), (2, 2)), cam)
    check_drawn(cv.read())
    with pytest.raises(TypeError):
        cv.draw_tiles(layer, tiles.TileSet(tile_image(), (2, 2)), cam)
    with pytest.raises(bk.BrightkilnError):
        cv.draw_tiles(layer, tiles.TileSet(gpu.Context().image(tile_image()), (2, 2)), cam)


def test_canvas_matches_surface(ctx):
    """Flipped and turned tiles, an offset layer, a fractional zoom, a shake and a half-faded layer: the software and
    GPU renderers agree (exactly where opaque, within 2 where blended)."""
    img = bk.Surface((12, 8))
    for i in range(96):
        img.set_at((i % 12, i // 12), (i * 7 % 256, 255 - i * 2, i * 31 % 256, 255))
    layer = tiles.TileLayer(9, 7, (5, 5))
    layer.offset = (-3, 2)
    for y in range(7):
        for x in range(9):
            if (x + y) % 5:
                layer.set(x, y, tiles.tile_id((x + 2 * y) % 6, flip_x=bool(x % 2), flip_y=bool(y % 2),
                                              diag=bool((x + y) % 3 == 0)))
    cam = camera.Camera((3, 2, 50, 40))
    cam.zoom = 1.37
    cam.center = (17.3, 19.1)
    cam.shake_seed = 3
    cam.shake(2, 1)
    cam.update(0.1)

    soft, cv = bk.Surface((56, 46)), ctx.canvas((56, 46))
    soft.fill((10, 20, 30))
    cv.clear((10, 20, 30))
    soft.draw_tiles(layer, tiles.TileSet(img, (4, 4)), cam)
    cv.draw_tiles(layer, tiles.TileSet(ctx.image(img), (4, 4)), cam)
    assert soft.to_bytes() == cv.to_bytes()
    layer.opacity = 128
    soft.draw_tiles(layer, tiles.TileSet(img, (4, 4)), cam)
    cv.draw_tiles(layer, tiles.TileSet(ctx.image(img), (4, 4)), cam)
    assert max(abs(a - b) for a, b in zip(soft.to_bytes(), cv.to_bytes())) <= 2
