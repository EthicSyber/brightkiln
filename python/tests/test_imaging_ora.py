"""OpenRaster from Python (0.34): documents saved as .ora read back, what OpenRaster cannot hold comes back as
warnings, Python's zipfile and ElementTree find the layout the spec asks for, and pyora (a test-only reference, if
it installs) reads our files and writes files we read. tests/imaging_doc_ora.rs checks the format in depth."""
import io
import xml.etree.ElementTree as ET
import zipfile

import pytest

from brightkiln import data, imaging
from brightkiln.imaging import Document


def solid(w, h, rgba):
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(rgba) * (w * h))


def plain():
    """A document OpenRaster holds exactly."""
    doc = Document.new(60, 40)
    doc.add_pixels(solid(60, 40, (40, 90, 200, 255)), "Sky")
    g = doc.add_group("Hills")
    g.opacity = 0.5
    hill = doc.add_pixels(solid(30, 10, (30, 160, 60, 200)), "hill ✓", x=-5, y=30, parent=g)
    hill.blend = "multiply"
    p = doc.add_group("Pass", pass_through=True)
    doc.add_pixels(solid(4, 4, (250, 10, 10, 255)), "dot", x=50, y=2, parent=p).locked = True
    meta = imaging.Meta()
    meta.text = [imaging.TextEntry("Title", "brightkiln")]
    doc.meta = meta
    return doc


def same(a, b):
    """Equal documents but for layer ids (OpenRaster has none: they are given again in reading order)."""
    keys = ("name", "kind", "visible", "locked", "opacity", "blend", "clip", "pass_through", "offset", "size")
    la, lb = a.all_layers(), b.all_layers()
    return (a.size, a.depth, a.meta.text) == (b.size, b.depth, b.meta.text) and len(la) == len(lb) and all(
        all(getattr(x, k) == getattr(y, k) for k in keys) for x, y in zip(la, lb)) and \
        a.flatten().tobytes() == b.flatten().tobytes()


def drawn(raster):
    """A flattened document's samples, transparent pixels' colours left out."""
    b = raster.tobytes()
    out = bytearray()
    for i in range(0, len(b), 4):
        out += b[i:i + 4] if b[i + 3] else bytes(4)
    return out


def test_a_document_comes_back_equal(tmp_path):
    doc = plain()
    f = doc.to_ora()
    assert f.warnings == [] and f.data.startswith(b"PK\x03\x04")
    back = imaging.load_document(f.data)
    assert back.format == "openraster" and back.warnings == []
    assert same(back.document, doc)
    assert back.document.to_ora().data == f.data
    p = tmp_path / "scene.ora"
    assert doc.save_ora(p, level=9) == []
    assert same(imaging.open_document(p).document, doc)
    assert p.read_bytes() != f.data
    with pytest.raises(data.DataError, match="DEFLATE level"):
        doc.to_ora(level=10)


def test_save_as_writes_what_each_format_s_own_call_does(tmp_path):
    doc = plain()
    doc.add_adjustment({"invert": {}}, "inverted")
    a, b = tmp_path / "a", tmp_path / "b"
    jpeg = {"image": {"format": {"jpeg": {"quality": 60}}, "background": [1, 2, 3]}}
    for format, own in (
        ({"bkimage": {"level": 9}}, lambda: doc.save(b, level=9)),
        ({"ora": {}}, lambda: doc.save_ora(b)),
        ({"psd": {"compression": "raw"}}, lambda: doc.save_psd(b, compression="raw")),
        (jpeg, lambda: doc.export_to(b, "jpeg", (1, 2, 3), quality=60)),
    ):
        lost = doc.save_as(a, format)  # (the name has no extension: the format given is used)
        want = own() or []
        assert a.read_bytes() == b.read_bytes()
        assert [w.message for w in lost] == [w.message for w in want]
        assert bool(lost) == ("ora" in format or "psd" in format and bool(want))
    for name, kind in (("x.bkimage", "bkimage"), ("x.ORA", "openraster"), ("x.psd", "psd"), ("x.png", imaging.Format.PNG)):
        doc.save_as(tmp_path / name)
        assert imaging.open_document(tmp_path / name).format == kind
    for name in ("x", "x.txt"):
        with pytest.raises(imaging.ImagingError, match="no image format"):
            doc.save_as(tmp_path / name)
        assert not (tmp_path / name).exists()
    with pytest.raises(data.DataError):
        doc.save_as(tmp_path / "x.ora", {})
    with pytest.raises(data.DataError):
        doc.save_as(tmp_path / "x.ora", {"ora": {}, "psd": {}})
    with pytest.raises(TypeError):
        doc.save_as(tmp_path / "x.ora", "ora")


def test_what_openraster_cannot_hold_is_baked_with_warnings():
    doc = plain()
    sky = doc.layers[0]
    sky.mask = imaging.LayerMask(imaging.Raster.from_bytes(2, 1, imaging.GREY8, bytes([0, 255])), 0, 0)
    doc.add_adjustment({"invert": {}}, "inverted")
    f = doc.to_ora()
    messages = [w.message for w in f.warnings]
    assert any("its mask was multiplied" in m for m in messages), messages
    assert any("an adjustment layer: it and everything below it" in m for m in messages), messages
    back = imaging.load_document(f.data).document
    assert [l.name for l in back.layers] == ["inverted"]
    a, b = drawn(back.flatten()), drawn(doc.flatten())
    assert max(abs(x - y) for x, y in zip(a, b)) <= 1


def test_zipfile_and_elementtree_find_the_spec_layout():
    f = plain().to_ora().data
    with zipfile.ZipFile(io.BytesIO(f)) as z:
        assert z.testzip() is None
        infos = z.infolist()
        assert infos[0].filename == "mimetype" and infos[0].compress_type == zipfile.ZIP_STORED
        assert infos[0].header_offset == 0 and f[30:38] == b"mimetype"
        assert z.read("mimetype") == b"image/openraster"
        names = z.namelist()
        assert "mergedimage.png" in names and "Thumbnails/thumbnail.png" in names
        root = ET.fromstring(z.read("stack.xml"))
        assert root.tag == "image" and root.get("version") == "0.0.6"
        assert (root.get("w"), root.get("h")) == ("60", "40")
        stacks = list(root)
        assert len(stacks) == 1 and stacks[0].tag == "stack" and stacks[0].attrib == {}
        top = [(e.tag, e.get("name")) for e in stacks[0]]
        assert top == [("stack", "Pass"), ("stack", "Hills"), ("layer", "Sky")]
        hills = stacks[0][1]
        assert (hills.get("isolation"), hills.get("opacity")) == ("isolate", "0.5")
        assert stacks[0][0].get("isolation") == "auto"
        hill = hills[0]
        assert (hill.get("composite-op"), hill.get("x"), hill.get("y"), hill.get("name")) == \
            ("svg:multiply", "-5", "30", "hill ✓")
        assert stacks[0][0][0].get("edit-locked") == "true"
        for layer in root.iter("layer"):
            assert z.read(layer.get("src")).startswith(b"\x89PNG")
        thumb = imaging.decode(z.read("Thumbnails/thumbnail.png")).raster
        assert max(thumb.size) <= 256
        merged = imaging.decode(z.read("mergedimage.png"))
        assert merged.raster.size == (60, 40) and merged.meta.text[0].value == "brightkiln"


def test_files_made_by_zipfile_read_with_warnings():
    png = imaging.encode(solid(3, 3, (9, 9, 9, 255)), "png")
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("stack.xml", '<image w="5" h="5"><stack><layer src="data/a.png" composite-op="svg:dst-out"/>'
                   '<stack isolation="auto" opacity="0.5"><layer src="data/a.png" opacity="0.5"/></stack>'
                   '</stack></image>')
        z.writestr("mimetype", "image/openraster")
        z.writestr("data/a.png", png)
    got = imaging.load_document(buf.getvalue())
    assert got.format == "openraster"
    messages = [w.message for w in got.warnings]
    assert any("not the first entry" in m for m in messages)
    assert any("svg:dst-out" in m for m in messages)
    assert any("no mergedimage.png" in m for m in messages)
    group, layer = got.document.layers
    assert group.pass_through and group.opacity == 1.0 and group.children[0].opacity == 0.25
    with pytest.raises(imaging.LimitError):
        imaging.load_document(buf.getvalue(), zip={"max_entries": 2})


def test_pyora_reads_ours_and_we_read_pyora(tmp_path):
    pyora = pytest.importorskip("pyora")
    Image = pytest.importorskip("PIL.Image")
    p = tmp_path / "ours.ora"
    plain().save_ora(p)
    proj = pyora.Project.load(str(p))
    assert proj.dimensions == (60, 40)
    names = sorted(l.name for l in proj.iter_layers)
    assert names == ["Sky", "dot", "hill ✓"]
    sky = next(l for l in proj.iter_layers if l.name == "Sky")
    assert sky.get_image_data().size == (60, 40)

    theirs = pyora.Project.new(20, 10)
    theirs.add_layer(Image.new("RGBA", (8, 4), (255, 0, 0, 255)), "/bottom", offsets=(2, 3))
    theirs.add_layer(Image.new("RGBA", (4, 4), (0, 0, 255, 128)), "/top", opacity=0.5, composite_op="svg:screen")
    q = tmp_path / "theirs.ora"
    theirs.save(str(q))
    got = imaging.open_document(q)
    assert got.format == "openraster"
    layers = got.document.layers
    assert [l.name for l in layers] == ["bottom", "top"]
    assert layers[0].offset == (2, 3) and layers[1].blend == "screen" and layers[1].opacity == 0.5
