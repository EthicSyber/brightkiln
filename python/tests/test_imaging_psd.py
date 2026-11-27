"""PSD from Python (0.34 1b3a): files psd-tools writes (a test-only reference, if it installs) are read as
documents with their layers, groups, offsets, opacity, visibility, blend modes and clipping, and their flattened
image decodes through imaging.decode. tests/imaging_psd.rs checks the format in depth."""
import io

import pytest

from brightkiln import imaging


def _psd_tools():
    pytest.importorskip("psd_tools")
    np = pytest.importorskip("numpy")
    Image = pytest.importorskip("PIL.Image")
    from psd_tools import PSDImage
    from psd_tools.api.layers import Group, PixelLayer
    from psd_tools.constants import BlendMode, Compression
    return np, Image, PSDImage, Group, PixelLayer, BlendMode, Compression


def theirs(depth=8):
    np, Image, PSDImage, Group, PixelLayer, BlendMode, Compression = _psd_tools()
    psd = PSDImage.new("RGBA", (30, 20), depth=depth)
    rng = np.random.default_rng(1)
    a = rng.integers(0, 256, (6, 8, 4), dtype=np.uint8)
    first = PixelLayer.frompil(Image.fromarray(a, "RGBA"), psd, "first é", top=3, left=-2)
    psd.append(first)
    g = Group.new(psd, "grp")
    inner = PixelLayer.frompil(Image.fromarray(a[:3, :4].copy(), "RGBA"), g, "inner", top=1, left=1,
                               compression=Compression.ZIP_WITH_PREDICTION)
    g.append(inner)
    psd.append(g)
    inner.opacity = 128
    inner.blend_mode = BlendMode.SCREEN
    first.visible = False
    g.blend_mode = BlendMode.PASS_THROUGH
    clip = PixelLayer.frompil(Image.fromarray(a[:2, :2].copy(), "RGBA"), psd, "clip", top=0, left=0,
                              compression=Compression.RAW)
    psd.append(clip)
    clip.clipping = True
    buf = io.BytesIO()
    psd.save(buf)
    return buf.getvalue(), a


def test_we_read_psd_tools_layers():
    data, a = theirs()
    got = imaging.load_document(data)
    assert got.format == "psd"
    doc = got.document
    assert doc.size == (30, 20)
    names = [l.name for l in doc.layers]
    assert names == ["first é", "grp", "clip"]
    first, grp, clip = doc.layers
    assert first.offset == (-2, 3) and first.size == (8, 6) and not first.visible
    assert first.pixels.tobytes() == a.tobytes()
    assert grp.kind == "group" and grp.pass_through
    inner = grp.children[0]
    assert inner.name == "inner" and inner.offset == (1, 1) and inner.blend == "screen"
    assert inner.opacity == pytest.approx(128 / 255)
    assert inner.pixels.tobytes() == a[:3, :4].tobytes()
    assert clip.clip and clip.pixels.tobytes() == a[:2, :2].tobytes()


def test_flattened_image_matches_psd_tools():
    np, Image, PSDImage, *_ = _psd_tools()
    data, _ = theirs()
    ours = imaging.decode(data)
    assert ours.format == imaging.Format.PSD
    ref = np.asarray(PSDImage.open(io.BytesIO(data)).topil().convert("RGBA"))
    got = np.frombuffer(ours.raster.convert(imaging.RGBA8).tobytes(), np.uint8).reshape(ref.shape)
    alpha = ref[..., 3]
    assert (got[..., 3] == alpha).all()
    # colour where it shows: both undo the white matte, rounding their own way
    seen = alpha > 32
    assert np.abs(got[seen][:, :3].astype(int) - ref[seen][:, :3].astype(int)).max() <= 4


def test_format_psd_from_python():
    assert imaging.Format.PSD.can_decode and not imaging.Format.PSD.can_encode
    assert imaging.Format.from_extension("psb") is imaging.Format.PSD
    assert imaging.Format.all()[-1] is imaging.Format.PSD
    data, _ = theirs()
    assert imaging.Format.detect(data[:16]) is imaging.Format.PSD
    p = imaging.probe(data)
    assert (p.format, p.width, p.height) == (imaging.Format.PSD, 30, 20)


def test_sixteen_bit_from_psd_tools():
    np, *_ = _psd_tools()
    try:
        data, a = theirs(depth=16)
    except Exception as e:  # an older psd-tools without 16-bit layers
        pytest.skip(f"psd-tools cannot write 16-bit layers here: {e}")
    doc = imaging.load_document(data).document
    assert doc.depth == 16
    assert [l.name for l in doc.layers] == ["first é", "grp", "clip"]


# ------------------------------------------------------------------ writing (1b3b)

def solid(w, h, rgba):
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(rgba) * (w * h))


def plain():
    """A document PSD holds exactly: groups, a mask, clipping, an adjustment, blend modes, opacity on 1/255."""
    doc = imaging.Document.new(60, 40)
    doc.add_pixels(solid(60, 40, (40, 90, 200, 255)), "Sky")
    g = doc.add_group("Hills")
    g.opacity = 128 / 255
    hill = doc.add_pixels(solid(30, 10, (30, 160, 60, 200)), "hill ✓", x=-5, y=30, parent=g)
    hill.blend = "multiply"
    hill.mask = imaging.LayerMask(imaging.Raster.from_bytes(2, 1, imaging.GREY8, bytes([0, 255])), 1, 31)
    stripe = doc.add_pixels(solid(8, 2, (255, 255, 255, 255)), "stripe", x=0, y=32, parent=g)
    stripe.clip = True
    p = doc.add_group("Pass", pass_through=True)
    doc.add_pixels(solid(4, 4, (250, 10, 10, 255)), "dot", x=50, y=2, parent=p).locked = True
    doc.add_adjustment({"invert": {}}, "inverted").visible = False
    return doc


def same(a, b):
    """Equal documents but for layer ids (PSD keeps none: they are given again in reading order)."""
    keys = ("name", "kind", "visible", "locked", "opacity", "blend", "clip", "pass_through", "offset", "size")
    la, lb = a.all_layers(), b.all_layers()
    return (a.size, a.depth) == (b.size, b.depth) and len(la) == len(lb) and all(
        all(getattr(x, k) == getattr(y, k) for k in keys) for x, y in zip(la, lb)) and \
        a.flatten().tobytes() == b.flatten().tobytes()


def test_a_document_comes_back_equal(tmp_path):
    doc = plain()
    f = doc.to_psd()
    assert f.warnings == [] and f.data.startswith(b"8BPS\x00\x01")
    back = imaging.load_document(f.data)
    assert back.format == "psd" and back.warnings == []
    assert same(back.document, doc)
    assert back.document.to_psd().data == f.data
    p = tmp_path / "scene.psd"
    assert doc.save_psd(p, compression="zip") == []
    assert same(imaging.open_document(p).document, doc)
    assert p.read_bytes() != f.data
    from brightkiln import data
    with pytest.raises(data.DataError, match="compression"):
        doc.to_psd(compression="lzw")
    g = doc.to_psd(grey="grey")
    assert any("colour pixels made grey" in w.message for w in g.warnings)


def test_what_psd_cannot_hold_is_baked_with_warnings():
    doc = plain()
    doc.add_adjustment({"hsl": {"hue": 30}}, "hue")
    f = doc.to_psd()
    messages = [w.message for w in f.warnings]
    assert any("an adjustment PSD cannot hold exactly" in m for m in messages), messages
    back = imaging.load_document(f.data).document
    assert [l.name for l in back.layers][-2:] == ["hue", "inverted"]
    a, b = back.flatten().tobytes(), doc.flatten().tobytes()
    assert max(abs(x - y) for x, y in zip(a, b)) <= 1


def test_psd_tools_reads_ours():
    np, Image, PSDImage, *_ = _psd_tools()
    doc = plain()
    p = PSDImage.open(io.BytesIO(doc.to_psd().data))
    assert p.size == (60, 40) and p.depth == 8
    top = list(p)
    assert [l.name for l in top] == ["Sky", "Hills", "Pass", "inverted"]
    sky, hills, pas, inv = top
    assert hills.is_group() and hills.opacity == 128 and pas.blend_mode.name == "PASS_THROUGH"
    hill, stripe = list(hills)
    assert hill.name == "hill ✓" and hill.offset == (-5, 30) and hill.blend_mode.name == "MULTIPLY"
    assert hill.has_mask() and stripe.clipping
    assert not inv.visible and inv.kind == "invert"
    got = np.asarray(hill.topil())
    assert got.shape == (10, 30, 4) and tuple(got[0, 0]) == (30, 160, 60, 200)
    # its composite is ours, drawn over white and undone
    ref = np.asarray(p.topil().convert("RGBA"))
    ours = np.frombuffer(doc.flatten().tobytes(), np.uint8).reshape(ref.shape)
    assert np.abs(ref.astype(int) - ours.astype(int)).max() <= 2
