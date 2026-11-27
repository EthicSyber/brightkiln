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
