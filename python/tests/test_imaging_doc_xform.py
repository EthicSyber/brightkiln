"""Layer transforms from Python (0.34 2d2): `imaging.Projective`, the `project` step, `Document.translate_layer`,
`transform_layer`, `orient_layer`, `move_selected`, `transform_selected`, `move_selection` and
`transform_selection`, checked against plain rules computed here, the history, scripts and bad values."""
import pytest

from brightkiln import imaging
from brightkiln.data import DataError
from brightkiln.imaging import Document, Projective, Script


def picture(w, h, seed=0):
    px = bytearray()
    for y in range(h):
        for x in range(w):
            px += bytes(((x * 7 + seed) % 256, (y * 13) % 256, (x * y + seed) % 256, 255))
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(px))


def pixel(raster, x, y):
    w = raster.size[0]
    b = raster.tobytes()
    return tuple(b[(y * w + x) * 4:(y * w + x) * 4 + 4])


def test_projective_maps():
    q = Projective.quad((0, 0, 40, 30), [(5, 0), (35, 0), (40, 30), (0, 30)])
    assert q.matrix[6:] != (0.0, 0.0, 1.0)
    x, y = q.apply(40, 0)
    assert abs(x - 35) < 1e-9 and abs(y) < 1e-9
    back = q.inverse().apply(x, y)
    assert abs(back[0] - 40) < 1e-9
    ident = q.then(q.inverse())
    assert all(abs(a - b) < 1e-12 for a, b in zip(ident.apply(3, 4), (3, 4)))
    assert Projective() == Projective([1, 0, 0, 0, 1, 0, 0, 0, 1])
    assert Projective.from_affine(2, 0, 1, 0, 3, -1).matrix == (2.0, 0.0, 1.0, 0.0, 3.0, -1.0, 0.0, 0.0, 1.0)
    # a parallelogram is affine exactly
    p = Projective.quad((0, 0, 4, 2), [(1, 0), (5, 0), (4, 2), (0, 2)])
    assert p.matrix[6:] == (0.0, 0.0, 1.0)
    assert hash(p) == hash(Projective(p.matrix)) and "Projective" in repr(p)
    for corners in ([(0, 0), (1, 1), (1, 0), (0, 1)], [(0, 0), (1, 0), (2, 0), (0, 1)]):
        with pytest.raises(imaging.InvalidError):
            Projective.quad((0, 0, 1, 1), corners)
    with pytest.raises(imaging.InvalidError):
        Projective([0, 0, 0, 0, 0, 0, 0, 0, 1]).inverse()
    with pytest.raises(imaging.InvalidError):
        Projective([1, 0, 0, 0, 1, 0, 1, 0, 1]).apply(-5, 0)
    with pytest.raises(ValueError):
        Projective([1, 2, 3])


def test_the_project_step():
    img = picture(24, 18, 5)
    # an affine map gives what transform gives
    m = (0.8, 0.3, 1.5, -0.2, 1.1, 0.5)
    want = img.transform(matrix=list(m), sampler="bilinear")
    got = img.project(matrix=Projective.from_affine(*m), sampler="bilinear")
    assert got.size == want.size and got.tobytes() == want.tobytes()
    q = Projective.quad((0, 0, 24, 18), [(4, 0), (20, 0), (24, 18), (0, 18)])
    out = img.project(matrix=q)
    assert out.size == (24, 18)
    assert pixel(out, 0, 0)[3] == 0
    # the quad form, written back as the matrix
    by_quad = img.project(quad={"rect": [0, 0, 24, 18], "to": [[4, 0], [20, 0], [24, 18], [0, 18]]})
    assert by_quad.tobytes() == out.tobytes()
    assert imaging.normalize_step({"project": {"quad": {"rect": [0, 0, 1, 1], "to": [[0, 0], [1, 0], [1, 1], [0, 1]]}}}
                                  ).startswith('{"project": {"matrix": [')
    assert "project" in imaging.step_names()
    with pytest.raises((imaging.ImagingError, DataError)):
        img.project(quad={"rect": [0, 0, 1, 1], "to": [[0, 0], [1, 1], [1, 0], [0, 1]]})


def sample():
    doc = Document.new(32, 24)
    a = doc.add_pixels(picture(10, 8), "a", x=3, y=2)
    b = doc.add_pixels(picture(32, 24, 7), "b")
    doc.history_on()
    return doc, a, b


def test_moves_and_turns_follow_their_rules():
    doc, a, b = sample()
    doc.translate_layer(a, 5, -3)
    assert a.offset == (8, -1) and a.size == (10, 8)
    # flips and turns pivot on what shows: a 10 x 8 box at (8, -1) turned keeps its centre, rounded down
    before = a.pixels
    doc.orient_layer(a, "rotate90")
    assert a.size == (8, 10) and a.offset == (8 + (10 - 8) // 2, -1 + (8 - 10) // 2)
    after = a.pixels
    for x, y in ((0, 0), (3, 5), (9, 7)):
        # a quarter turn clockwise: (x, y) of a w x h image goes to (h - 1 - y, x)
        assert pixel(after, 8 - 1 - y, x) == pixel(before, x, y)
    assert doc.content_bounds(a) == (9, -2, 8, 10)
    doc.flip_layer_horizontal(a)
    doc.flip_layer_vertical(a)
    assert doc.content_bounds(a) == (9, -2, 8, 10)
    # a free transform resamples into the fitted bounds; a whole-pixel one is a move
    doc.transform_layer(a, Projective.from_affine(1, 0, 2, 0, 1, 1))
    assert a.offset == (11, -1)
    doc.transform_layer(b, Projective.quad((0, 0, 32, 24), [(2, 1), (30, 0), (32, 24), (0, 22)]), sampler="bilinear")
    assert b.size[0] <= 33
    names = [s.name for s in doc.history.steps]
    assert names == ["move", "rotate layer 90", "flip layer horizontal", "flip layer vertical", "free transform",
                     "free transform"]
    while doc.undo():
        pass
    assert a.offset == (3, 2) and a.size == (10, 8)


def test_masks_are_linked_unless_asked():
    doc, a, _ = sample()
    a.mask = imaging.LayerMask(imaging.Raster.from_bytes(4, 4, imaging.GREY8, bytes([200] * 16)), 1, 1)
    doc.translate_layer(a, 2, 2)
    assert a.offset == (5, 4) and a.mask.x == 3
    doc.translate_layer(a, 1, 0, parts="mask")
    assert a.offset == (5, 4) and a.mask.x == 4
    doc.translate_layer(a, 0, 1, parts="content")
    assert a.offset == (5, 5) and a.mask.y == 3
    with pytest.raises(ValueError):
        doc.orient_layer(a, "sideways")
    with pytest.raises((imaging.InvalidError, DataError)):
        doc.translate_layer(a, 1, 1, parts="all")


def test_the_selections_contents():
    doc, a, b = sample()
    doc.select_rect(4, 4, 6, 5, antialias=False)
    before = b.pixels
    doc.move_selected(b, 10, 6)
    after = b.pixels
    assert pixel(after, 14, 10) == pixel(before, 4, 4)
    assert pixel(after, 5, 5)[3] == 0
    assert pixel(after, 20, 20) == pixel(before, 20, 20)
    assert doc.selection_bounds == (14, 10, 6, 5)
    doc.move_selection(-10, -6)
    assert doc.selection_bounds == (4, 4, 6, 5)
    doc.transform_selection(Projective.from_affine(2, 0, 0, 0, 2, 0), nearest=True)
    assert doc.selection_bounds == (8, 8, 12, 10)
    doc.transform_selected(a, Projective.from_affine(1, 0, 0.5, 0, 1, 0), sampler="bilinear")
    names = [s.name for s in doc.history.steps][-4:]
    assert names == ["move selection contents", "move selection", "transform selection",
                     "transform selection contents"]
    doc.deselect()
    with pytest.raises(imaging.InvalidError):
        doc.move_selected(a, 1, 1)


def test_scripts_record_the_layer_transforms():
    doc, a, b = sample()
    start = doc.copy()
    doc.start_recording()
    q = Projective.quad((0, 0, 32, 24), [(1, 1), (31, 0), (32, 24), (0, 23)])
    doc.translate_layer(a, 1, 2, parts="content")
    doc.transform_layer(b, q, sampler="mitchell")
    doc.orient_layer(a, "transpose")
    doc.select_rect(2, 2, 10, 10)
    doc.transform_selected(b, q)
    doc.move_selection(3, 1)
    script = doc.take_script()
    text = script.to_text()
    for part in ('"translate"', '"parts": "content"', '"transform"', '"orient_layer"', '"transform_selected"',
                 '"translate": [3, 1]'):
        assert part in text, part
    played = start.copy()
    Script.from_text(text).play(played)
    assert played.flatten().tobytes() == doc.flatten().tobytes()


def test_bad_values():
    doc, a, _ = sample()
    for m in ([float("nan"), 0, 0, 0, 1, 0, 0, 0, 1], [0, 0, 0, 0, 0, 0, 0, 0, 1], [1, 0, 0, 0, 1, 0, -1, 0, 1]):
        with pytest.raises(imaging.ImagingError):
            doc.transform_layer(a, m)
    with pytest.raises(imaging.ImagingError):
        doc.translate_layer(a, 2**31 - 1, 0)
    with pytest.raises(ValueError):
        doc.transform_layer(a, [1, 0, 0])
    with pytest.raises(imaging.ImagingError):
        doc.translate_layer(9999, 1, 1)
    assert [s.name for s in doc.history.steps] == []
