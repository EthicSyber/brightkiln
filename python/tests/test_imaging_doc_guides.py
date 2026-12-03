"""Guides, rulers, snapping and numbers from Python (0.34 5a1): `Document.guides` (a step, moved with the canvas,
kept in `.bkimage` and PSD files, PSD's resource read by psd-tools as a reference), `View.ruler_marks`,
`Tools.guide_from_ruler` with snapping, `Tools.transform_numbers` / `set_transform_numbers`, `Tools.set_crop_box`
with a ratio, `Tools.sample_once`, hostile values. The same from C is checked against Rust in
`tests/ffi_imaging_doc_guides.rs`."""
import io

import pytest

from brightkiln import imaging
from brightkiln.data import DataError
from brightkiln.imaging import Document, ImagingError, Tools, View


def solid(w, h, c):
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(c) * (w * h))


def setup(snap=True):
    doc = Document.new(120, 90)
    doc.add_pixels(solid(120, 90, (128, 128, 128, 255)), name="back")
    card = doc.add_pixels(solid(40, 30, (255, 51, 26, 255)), name="card", x=20, y=20)
    doc.history_on()
    view = View(480, 360)
    view.update(doc)
    view.set_zoom(2)
    view.origin = (60, 40)
    tools = Tools(platform="other")
    tools.options = ("brightkiln tools 1\ngeneral.snap = %s\nmove.auto_select = false\ncrop.ratio = 3:2\n"
                     % ("true" if snap else "false"))
    return doc, view, tools, card


def follow(tools, doc, view, a, b, t=0.0):
    for k in range(1, 5):
        f = k / 4
        q = view.to_screen(a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f)
        tools.move(doc, view, (q[0], q[1], t + k * 0.1))
    q = view.to_screen(*b)
    tools.release(doc, view, q[0], q[1], t + 0.5)


def drag(tools, doc, view, a, b, t=0.0):
    p = view.to_screen(*a)
    tools.press(doc, view, p[0], p[1], t)
    follow(tools, doc, view, a, b, t)


def steps(tools):
    return [e.text for e in tools.events() if e.kind == "step_made"]


def test_guides_are_the_documents():
    doc, _view, _tools, _card = setup()
    assert doc.guides == []
    doc.guides = [{"vertical": 30}, ("horizontal", 10.5), {"vertical": -4}]
    assert doc.guides == [{"vertical": 30.0}, {"horizontal": 10.5}, {"vertical": -4.0}]
    assert doc.history.steps[-1].name == "guides"
    doc.crop(10, 5, 50, 40)
    assert doc.guides == [{"vertical": 20.0}, {"horizontal": 5.5}, {"vertical": -14.0}]
    doc.undo()
    doc.orient("rotate90")
    assert doc.guides == [{"horizontal": 30.0}, {"vertical": 79.5}, {"horizontal": -4.0}]
    doc.undo()
    data = doc.to_bkimage()
    assert data[20] == 4  # the version of a file with guides
    assert imaging.load_document(data).document.guides == doc.guides
    for bad in ([{"diagonal": 1}], [("vertical", float("inf"))], [{"vertical": 2e9}], [{"vertical": 1}] * 4097):
        with pytest.raises((ValueError, TypeError, ImagingError, DataError)):
            doc.guides = bad
    with pytest.raises(TypeError):
        doc.guides = [("vertical", "1")]
    assert doc.guides == [{"vertical": 30.0}, {"horizontal": 10.5}, {"vertical": -4.0}]
    doc.guides = []
    assert doc.guides == []


def test_psd_keeps_guides_as_psd_tools_reads_them():
    psd_tools = pytest.importorskip("psd_tools")
    doc, _view, _tools, _card = setup()
    doc.guides = [{"vertical": 30}, {"horizontal": 10.5}, {"vertical": 1 / 3}]
    f = doc.to_psd()
    assert any("1/32" in str(w) for w in f.warnings)
    psd = psd_tools.PSDImage.open(io.BytesIO(f.data))
    res = psd.image_resources.get_data(1032)
    got = [(location / 32, direction) for location, direction in res.data]
    assert got == [(30.0, 0), (10.5, 1), (11 / 32, 0)]
    back = imaging.load_document(f.data).document
    assert back.guides == [{"vertical": 30.0}, {"horizontal": 10.5}, {"vertical": 11 / 32}]


def test_rulers():
    doc, view, _tools, _card = setup()
    marks = view.ruler_marks(doc)
    majors = [(m.at, m.label) for m in marks if m.major]
    assert majors[:2] == [(60.0, "0"), (160.0, "50")]
    assert all(m.label is None for m in marks if not m.major)
    left = view.ruler_marks(doc, vertical=True, units="inches")
    assert [m.label for m in left if m.major][:2] == ["0.0", "0.5"]
    with pytest.raises(ValueError):
        view.ruler_marks(doc, units="feet")
    view.rotation = 10
    assert view.ruler_marks(doc) == []


def test_a_guide_out_of_a_ruler_snaps():
    doc, view, tools, _card = setup()
    tools.guide_from_ruler(doc, view, True, view.to_screen(-15, 30))
    follow(tools, doc, view, (-15, 30), (61.5, 30))
    assert doc.guides == [{"vertical": 60.0}]
    assert steps(tools) == ["add guide"]
    # released outside the view: none
    tools.guide_from_ruler(doc, view, False, view.to_screen(10, -10))
    tools.move(doc, view, (100, 100, 1.0))
    tools.release(doc, view, -50, -50, 2.0)
    assert doc.guides == [{"vertical": 60.0}] and steps(tools) == []
    with pytest.raises(ImagingError):
        tools.guide_from_ruler(doc, view, True, (float("nan"), 0))


def test_numbers_ratio_and_sampling():
    doc, view, tools, card = setup(snap=False)
    tools.layer = card
    assert tools.transform_numbers is None
    with pytest.raises(ImagingError):
        tools.set_transform_numbers(doc, view, 1, 1, 10, 10)
    assert tools.run_command(doc, view, "edit.free_transform")
    assert tools.transform_numbers == (40.0, 35.0, 40.0, 30.0, 0.0, True)
    tools.set_transform_numbers(doc, view, 50, 40, 30, -40, angle=90)
    assert tools.transform_quad == [(30.0, 25.0), (30.0, 55.0), (70.0, 55.0), (70.0, 25.0)]
    with pytest.raises(ImagingError):
        tools.set_transform_numbers(doc, view, 50, 40, 0, 40)
    tools.key(doc, view, 13)
    assert steps(tools) == ["free transform"]
    # a colour sampled for the app, the foreground unchanged
    fg = tools.foreground
    tools.sample_once(doc, view)
    assert tools.sampling
    drag(tools, doc, view, (50, 40), (50, 40))
    ev = [e for e in tools.events() if e.kind == "sampled"]
    assert len(ev) == 1 and ev[0].color[0] == 255 and ev[0].color[1] == 51
    assert not tools.sampling and tools.foreground == fg
    # a crop box with the ratio, then by numbers
    tools.set_tool(doc, view, "crop")
    drag(tools, doc, view, (10, 10), (70, 20), t=3.0)
    assert tools.crop_box == ((40.0, 30.0), 60, 40, 0.0)
    tools.set_crop_box(doc, view, (55, 40), 70, 50)
    assert tools.crop_box == ((55.0, 40.0), 70, 50, 0.0)
    with pytest.raises(ImagingError):
        tools.set_crop_box(doc, view, (0, 0), 2e7, 1)
    tools.key(doc, view, 13)
    assert steps(tools) == ["crop"] and doc.size == (70, 50)
