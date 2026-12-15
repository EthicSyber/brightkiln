"""A document's files from Python (0.34): `.bkimage` files read back equal, previews, image files imported as
documents, exports flattened and layer by layer, and wrong values raise. tests/imaging_doc_file.rs checks the
format in depth; tests/ffi_imaging_doc_file.rs that C gives the Rust bytes."""
import pytest

import brightkiln
from brightkiln import data, imaging
from brightkiln.imaging import Document


def solid(w, h, rgba):
    return imaging.Raster.from_bytes(w, h, imaging.RGBA8, bytes(rgba) * (w * h))


def sample():
    doc = Document.new(300, 200)
    doc.add_pixels(solid(300, 200, (40, 90, 200, 255)), "Sky")
    g = doc.add_group("Hills", pass_through=True)
    hill = doc.add_pixels(solid(120, 60, (30, 160, 60, 255)), "hill", x=-20, y=150, parent=g)
    hill.mask = imaging.LayerMask(imaging.Raster.from_bytes(2, 2, imaging.GREY8, bytes([0, 255, 128, 64])), 0, 0,
                                  reveal_outside=True)
    hill.blend = "multiply"
    hill.opacity = 0.75
    doc.add_adjustment({"hsl": {"hue": 20}}, "warm")
    meta = imaging.Meta()
    meta.text = [imaging.TextEntry("Title", "brightkiln")]
    doc.meta = meta
    return doc


def test_a_bkimage_file_reads_back_equal(tmp_path):
    doc = sample()
    file = doc.to_bkimage()
    back = imaging.load_document(file)
    assert back.format == "bkimage" and back.warnings == []
    assert back.document == doc
    assert [l.name for l in back.document.all_layers()] == ["Sky", "Hills", "hill", "warm"]
    assert back.document.to_bkimage() == file
    assert doc.to_bkimage(level=9, preview="none") != file
    p = tmp_path / "doc.bkimage"
    doc.save(p, preview=32)
    opened = imaging.open_document(p)
    assert opened.document == doc
    thumb = imaging.read_preview(p.read_bytes())
    assert thumb.size == (32, 21) and thumb.format == imaging.RGBA8
    assert imaging.read_preview(doc.to_bkimage(preview="none")) is None
    full = imaging.read_preview(doc.to_bkimage(preview="full"))
    assert full.tobytes() == doc.flatten().tobytes()


def test_image_files_import_as_documents():
    r = solid(6, 4, (1, 2, 3, 255))
    png = imaging.encode(r, "png")
    got = imaging.load_document(png)
    assert got.format == imaging.Format.PNG
    assert [l.name for l in got.document.layers] == ["Background"]
    assert got.document.flatten().tobytes() == r.tobytes()
    assert Document.from_image(r, got.document.meta) == got.document
    anim = imaging.Animation.from_canvases([solid(4, 4, (v, 0, 0, 255)) for v in (0, 255)], [(5, 100)] * 2)
    gif = imaging.encode_animated(anim, "gif")
    d = imaging.load_document(gif).document
    assert [(l.name, l.visible) for l in d.layers] == [("Frame 1 (50 ms)", True), ("Frame 2 (50 ms)", False)]
    assert len(imaging.load_document(gif, frames_as_layers=False).document.layers) == 1


def test_exports():
    doc = sample()
    png = doc.export()
    assert imaging.decode(png).raster.convert(imaging.RGBA8).tobytes() == doc.flatten().tobytes()
    jpeg = doc.export("jpeg", quality=80)
    assert imaging.decode(jpeg).format == imaging.Format.JPEG
    qoi = doc.export("qoi", background=(255, 255, 255))
    assert imaging.decode(qoi).format == imaging.Format.QOI
    files = doc.export_layers(names="{name}", trim=True)
    assert [(f.name, f.id) for f in files] == [("Sky.png", 1), ("hill.png", 3)]
    assert imaging.decode(files[1].data).raster.size == (120, 60)
    files = doc.export_layers("qoi", groups=True)
    assert [f.name for f in files] == ["001-Sky.qoi", "002-Hills.qoi"]


def test_exports_to_disk(tmp_path):
    doc = sample()
    doc.export_to(tmp_path / "flat.webp")
    assert imaging.open(tmp_path / "flat.webp").format == imaging.Format.WEBP
    doc.export_to(tmp_path / "flat.bin", "png", background=(0, 0, 0))
    assert (tmp_path / "flat.bin").read_bytes() == doc.export("png", background=(0, 0, 0))
    paths = doc.export_layers_to(tmp_path / "layers", names="{id}")
    assert paths == [str(tmp_path / "layers" / "1.png"), str(tmp_path / "layers" / "3.png")]
    assert sorted(p.name for p in (tmp_path / "layers").iterdir()) == ["1.png", "3.png"]


def test_errors():
    with pytest.raises(imaging.FormatError, match="not a .bkimage file or an image file"):
        imaging.load_document(b"hello")
    with pytest.raises(data.DataError, match="unknown key"):
        imaging.load_document(imaging.encode(solid(1, 1, (0, 0, 0, 0)), "qoi"), frames=True)
    with pytest.raises(data.DataError, match="DEFLATE level"):
        sample().to_bkimage(level=10)
    with pytest.raises(data.DataError, match="unknown field"):
        sample().export_layers(names="{nope}")
    c = imaging.Control()
    c.cancel()
    with pytest.raises(imaging.Cancelled):
        sample().to_bkimage(control=c)
    assert brightkiln._L.bk_img_layer_files_live_handles() == 0
