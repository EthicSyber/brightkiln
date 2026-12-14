"""The game layer's options as text from Python (0.36 1c2b): `BlitOptions`, `WindowOptions` and
`tiles.TileBodyOptions` read and write the C API's option text, pass as ``**options`` to the calls they stand for,
and take C's defaults, as do the keywords of those calls."""
import inspect

import pytest

import brightkiln as bk
from brightkiln import collide, tiles


def test_blit_options_read_and_write_cs_text_and_blit_the_same():
    o = bk.BlitOptions.from_text('{"scale": [2, 2], "angle": 90, "tint": [255, 0, 0, 255], "blend": "add"}')
    assert (o.scale, o.angle, o.tint, o.blend) == ((2.0, 2.0), 90.0, (255, 0, 0, 255), "add")
    assert dict(o) == {"scale": (2.0, 2.0), "angle": 90.0, "tint": (255, 0, 0, 255), "blend": "add"}
    assert bk.BlitOptions.from_text(o.to_text()) == o
    d = bk.BlitOptions()
    assert dict(d) == {} and d.to_text() == "{}"
    assert (d.scale, d.alpha, d.area, d.tint, d.blend) == ((1.0, 1.0), 255, None, None, "alpha")
    src = bk.Surface((4, 3))
    src.fill((10, 200, 30, 255))
    a, b = bk.Surface((12, 12)), bk.Surface((12, 12))
    a.blit(src, (6, 6), **o)
    b.blit(src, (6, 6), scale=(2, 2), angle=90, tint=(255, 0, 0, 255), blend="add")
    assert a.to_bytes() == b.to_bytes()
    e = bk.BlitOptions(area=(0, 0, 2, 2), flip=(True, False), pivot=(1, 1), alpha=7)
    assert bk.BlitOptions.from_text(e.to_text()) == e
    with pytest.raises(ValueError, match="alpha"):
        bk.BlitOptions.from_text('{"alpha": 300}')
    with pytest.raises(ValueError, match="unknown key"):
        bk.BlitOptions.from_text('{"flip": true}')
    with pytest.raises(TypeError, match="unknown blit keyword"):
        bk.BlitOptions(colour=(1, 2, 3))
    with pytest.raises(ValueError):
        bk.BlitOptions(scale=0)
    with pytest.raises(TypeError):
        bk.BlitOptions.from_text(b"{}")
    with pytest.raises(ValueError, match="pivot"):
        bk.BlitOptions(pivot="center")


def test_window_options_read_and_write_cs_text_with_cs_defaults():
    o = bk.WindowOptions.from_text('{"width": 800, "height": 450, "surface": "follow", "min_width": 320, '
                                   '"min_height": 180, "vsync": "mailbox"}')
    assert (o.size, o.follow, o.min_size, o.max_size, o.vsync) == ((800, 450), True, (320, 180), None, 1)
    assert dict(o) == {"size": (800, 450), "follow": True, "min_size": (320, 180), "vsync": 1}
    assert bk.WindowOptions.from_text(o.to_text()) == o
    assert bk.WindowOptions((5, 6)).to_text() == '{"width": 5, "height": 6}'
    assert dict(bk.WindowOptions((5, 6))) == {"size": (5, 6)}
    for bad, why in [('{"width": 5}', "height"), ('{"width": 5, "height": 5, "window_mode": "exclusive"}',
                                                    "exclusive"),
                     ('{"width": 5, "height": 5, "min_width": 9, "max_width": 4}', "larger than the maximum")]:
        with pytest.raises(ValueError, match=why):
            bk.WindowOptions.from_text(bad)
    with pytest.raises(ValueError, match="larger than the maximum"):
        bk.WindowOptions((10, 10), min_size=(9, 9), max_size=(4, 4))
    with pytest.raises(ValueError, match="BK_VSYNC_IMMEDIATE"):
        bk.WindowOptions((10, 10), vsync=3)
    with pytest.raises(TypeError):
        bk.WindowOptions((10, 10), follow=1)
    # the keywords' defaults are C's
    c = bk._L.bk_window_options(1, 1)
    for fn in (bk.display.set_mode, bk.Window.__init__):
        p = inspect.signature(fn).parameters
        assert p["follow"].default is (c.surface == 1)
        assert p["high_dpi"].default is (c.high_dpi == 1)
        assert p["resizable"].default is (c.resizable == 1)
        assert (p["window_mode"].default, p["vsync"].default) == (c.window_mode, c.vsync)


def test_tile_body_options_read_and_write_cs_text_and_sync_the_same():
    o = tiles.TileBodyOptions.from_text('{"layer": 2, "friction": 0, "user_data": 9}')
    assert (o.layer_bits, o.friction, o.data, o.mask) == (2, 0.0, 9, collide.ALL_LAYERS)
    assert dict(o) == {"layer_bits": 2, "friction": 0.0, "data": 9}
    assert tiles.TileBodyOptions.from_text(o.to_text()) == o
    assert tiles.TileBodyOptions().to_text() == "{}"
    p = inspect.signature(tiles.TileCollider.sync).parameters
    d = tiles.TileBodyOptions()
    assert [p[k].default for k in d._names] == [getattr(d, k) for k in d._names]
    with pytest.raises(ValueError, match="0 or more"):
        tiles.TileBodyOptions.from_text('{"restitution": -1}')
    with pytest.raises(ValueError, match="0 or more"):
        tiles.TileBodyOptions(friction=-1)
    layer = tiles.TileLayer(4, 1, (8, 8))
    layer.set(0, 0, tiles.tile_id(1))
    a, b = collide.SpatialGrid(16), collide.SpatialGrid(16)
    ca, cb = tiles.TileCollider(layer), tiles.TileCollider(layer)
    ca.sync(layer, a, **o)
    cb.sync(layer, b, layer_bits=2, friction=0.0, data=9)
    got = [(a.get(i), a.user_data(i), a.layers(i)) for i in a.ids()]
    assert got and got == [(b.get(i), b.user_data(i), b.layers(i)) for i in b.ids()]
    assert got[0][1:] == (9, (2, collide.ALL_LAYERS))
    for x in (ca, cb, a, b, layer):
        x.close()
