"""Colour management from Python (0.34 4a4): profiles read, built and described; transforms on rasters and packed
pixels; profiles in step and option text; a document's working profile, assign, convert and linear light (with
undo); a view's display profile and display colour; a colour picker's display map; bad values."""
import pytest

from brightkiln import imaging as im
from brightkiln import ui as bkui


def test_builtin_profiles_and_their_parts():
    p, q = im.Profile.srgb(), im.Profile.display_p3()
    assert p == im.Profile(p.icc) == im.Profile.parse(p.icc) == im.Profile.builtin("srgb")
    assert p != q and p != im.Profile.linear_srgb()
    assert (p.name, p.version, p.is_grey) == ("sRGB", (4, 4), False)
    assert len(p.matrix) == 3 and abs(p.matrix[1][1] - 0.7169) < 1e-3
    c = p.curves
    assert len(c) == 3 and c[0] == c[1] == c[2] == im.Curve.srgb() and c[0].kind == "parametric"
    assert im.Profile.linear_srgb().curves[0] == im.Curve.identity()
    assert isinstance(p.fingerprint, int)
    assert "sRGB" in repr(p)
    assert len({p, im.Profile(p.icc)}) == 1


@pytest.mark.parametrize("curve", [
    im.Curve.identity(), im.Curve.gamma(1.8), im.Curve.sampled([0, 300, 9000, 40000, 65535]),
    im.Curve.parametric(4, [2.6, 0.9, 0.1, 0.07, 0.05, 0.002, 0.003]), im.Curve.parametric(1, [2.2, 1.0]),
])
def test_built_profiles_hold_their_curve(curve):
    r = im.Profile.rgb(im.DISPLAY_P3_PRIMARIES, curve, "mine")
    assert r.name == "mine" and not r.is_grey
    got = r.curves[0]
    assert got.kind == curve.kind
    if curve.kind == "sampled":
        assert got.samples == curve.samples
    g = im.Profile.grey(curve, "grey")
    assert g.is_grey and g.matrix is None and len(g.curves) == 1
    # read back from its bytes: the same profile
    assert im.Profile(r.icc) == r and im.Profile(g.icc) == g


def test_profiles_from_metadata_and_headers():
    m = im.Meta()
    assert im.Profile.from_meta(m) is None
    m.gamma = 100000
    assert im.Profile.from_meta(m) == im.Profile.linear_srgb()
    m.icc = ("P3", im.Profile.display_p3().icc)
    assert im.Profile.from_meta(m) == im.Profile.display_p3()
    h = im.profile_header(im.Profile.srgb().icc)
    assert (h.version, h.cls, h.space, h.pcs, h.name, h.supported) == ((4, 4), "mntr", "RGB ", "XYZ ", "sRGB", True)
    cmyk = bytearray(im.Profile.srgb().icc)
    cmyk[12:16], cmyk[16:20] = b"prtr", b"CMYK"
    h = im.profile_header(bytes(cmyk))
    assert (h.cls, h.space, h.supported) == ("prtr", "CMYK", False)
    with pytest.raises(im.ImagingError):
        im.Profile(bytes(cmyk))
    with pytest.raises(im.ImagingError):
        im.profile_header(b"not a profile")


def test_transforms_on_rasters_and_pixels():
    t = im.Transform(im.Profile.srgb(), "display_p3")
    assert not t.is_identity and im.Transform("srgb", "srgb").is_identity
    px = bytearray([255, 0, 0, 128, 0, 255, 0, 255])
    t.apply_pixels(im.RGBA8, px)
    assert list(px[:4]) == [234, 51, 35, 128]
    r = im.Raster.from_bytes(2, 1, im.RGBA8, bytes([255, 0, 0, 128, 0, 255, 0, 255]))
    out = t.apply(r)
    assert out.tobytes() == bytes(px)
    # grey into RGB
    g = im.Raster.from_bytes(1, 1, im.GREY8, bytes([128]))
    assert t.apply(g).format.mode == "rgb"
    with pytest.raises(TypeError):
        t.apply_pixels(im.RGBA8, bytes(4))  # not writable
    with pytest.raises(im.ImagingError):
        t.apply_pixels(im.RGBA8, bytearray(3))  # not whole pixels
    with pytest.raises(TypeError):
        im.Transform(im.Profile.srgb(), 5)


def test_profiles_in_steps_and_options():
    r = im.Raster.from_bytes(1, 1, im.RGB8, bytes([255, 0, 0]))
    out = r.convert_profile(to=im.Profile.display_p3())
    assert out.tobytes() == bytes([234, 51, 35])
    # a document exported to Display P3: converted, and the profile embedded
    d = im.Document.new(1, 1, 8)
    d.add_pixels(im.Raster.from_bytes(1, 1, im.RGBA8, bytes([255, 0, 0, 255])))
    png = d.export("png", profile=im.Profile.display_p3())
    back = im.decode(png)
    assert back.raster.tobytes()[:3] == bytes([234, 51, 35])
    assert im.Profile.from_meta(back.meta) == im.Profile.display_p3()
    loaded = im.load_document(png, profile=im.Profile.srgb())
    assert loaded.document.profile == im.Profile.srgb()


def test_documents_assign_convert_and_linear_light():
    d = im.Document.new(2, 1, 8)
    d.add_pixels(im.Raster.from_bytes(2, 1, im.RGBA8, bytes([0, 0, 0, 255, 0, 0, 0, 255])))
    white = d.add_pixels(im.Raster.from_bytes(2, 1, im.RGBA8, bytes([255] * 8)))
    white.opacity = 0.5
    d.history_on()
    assert d.profile == im.Profile.srgb() and not d.linear_light
    stored = d.flatten().tobytes()
    assert stored[:3] == bytes([128] * 3)
    d.linear_light = True
    assert d.linear_light and d.flatten().tobytes()[:3] == bytes([188] * 3)
    d.assign_profile(im.Profile.linear_srgb())
    assert d.profile == im.Profile.linear_srgb()
    d.assign_profile("display_p3")
    d.convert_profile(im.Profile.srgb())
    assert d.profile == im.Profile.srgb()
    for _ in range(4):
        assert d.undo()
    assert not d.linear_light and d.flatten().tobytes() == stored
    d.assign_profile(None)
    with pytest.raises(TypeError):
        d.convert_profile(None)


def test_views_show_through_a_display_profile():
    d = im.Document.new(4, 4, 16)
    d.add_pixels(im.Raster.from_bytes(1, 1, im.RGBA8, bytes([255, 0, 0, 255])))
    with im.View(8, 8) as v:
        assert v.display_profile is None
        assert v.display_color(d, (65535, 0, 0, 65535)) == (255, 0, 0, 255)
        v.display_profile = im.Profile.display_p3()
        assert v.display_profile == im.Profile.display_p3()
        assert v.display_color(d, (65535, 0, 0, 65535)) == (234, 51, 35, 255)
        v.display_profile = None
        assert v.display_profile is None
        with pytest.raises(TypeError):
            v.display_color(d, (1, 2, 3))


def test_a_picker_draws_through_a_transform():
    u = bkui.Ui(300, 300)
    p = u.add_color_picker(u.root, (255, 0, 0, 255))
    u.set_color_picker_display(p, im.Transform("srgb", "display_p3"))
    assert u.color_picker_value(p) == (255, 0, 0, 255)
    u.set_color_picker_display(p, None)
    with pytest.raises(TypeError):
        u.set_color_picker_display(p, "srgb")


def test_bad_values():
    with pytest.raises(TypeError):
        im.Profile("not bytes")
    with pytest.raises(im.ImagingError):
        im.Profile(b"\x00" * 200)
    with pytest.raises(im.ImagingError):
        im.Profile.builtin("adobe_rgb")
    with pytest.raises(ValueError):
        im.Profile.rgb(im.SRGB_PRIMARIES[:3], im.Curve.gamma(2.2))
    with pytest.raises(im.ImagingError):
        im.Profile.rgb(((0, 0), (0, 0), (0, 0), (0, 0)), im.Curve.gamma(2.2))
    with pytest.raises(im.ImagingError):
        im.Profile.grey(im.Curve.gamma(-1))
    with pytest.raises(im.ImagingError):
        im.Profile.grey(im.Curve.sampled([3]))
    with pytest.raises(ValueError):
        im.Curve.parametric(1, [1] * 8)
    with pytest.raises(TypeError):
        im.Profile.grey((1, 2))
