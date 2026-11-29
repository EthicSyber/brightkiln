"""brightkiln.imaging (Python, through the C API) against the Rust imaging API, byte for byte.

examples/imaging_ffi_reference.rs writes Rust's results to a temporary folder: source rasters, every source encoded
with a list of option texts (with and without metadata), every file decoded with a list of decoding option texts
(with its probe), and conversions. Here the same calls are made from Python, with keyword arguments built from each
option text, and every file, pixel, palette, metadata field, warning count and error (kind, message and byte)
must match.
"""
import json
import os
import shutil
import subprocess

import pytest

from brightkiln import imaging
from brightkiln.data import DataError
from brightkiln.imaging import Format, Meta, PixelFormat, Raster

ROOT = os.path.join(os.path.dirname(__file__), "..", "..")


@pytest.fixture(scope="module")
def ref(tmp_path_factory):
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to make the Rust results")
    out = tmp_path_factory.mktemp("imaging_ffi_reference")
    subprocess.run([cargo, "run", "--quiet", "--no-default-features", "--example",
                    "imaging_ffi_reference", "--", str(out)], cwd=ROOT, check=True)
    with open(out / "cases.json") as f:
        cases = json.load(f)
    yield out, cases
    shutil.rmtree(out, ignore_errors=True)


def raster_of(folder, r):
    fmt = PixelFormat(*r["format"])
    with open(folder / r["file"], "rb") as f:
        data = f.read()
    ras = Raster.from_bytes(r["width"], r["height"], fmt, data)
    if r["palette"]:
        ras.palette = [tuple(c) for c in r["palette"]]
    return ras


def kwargs(text):
    """The format and keyword arguments an option text stands for."""
    v = json.loads(text)
    if isinstance(v, str):
        return v, {}
    (key, opts), = v.items()
    return key, opts


def meta():
    m = Meta()
    m.gamma = 45455
    m.density = (300, 300, "inch")
    return m


def check_error(e, want):
    assert e.kind == want["kind"]
    assert str(e) == want["message"]
    assert e.offset == want["offset"]


def test_encoding_matches_rust(ref):
    folder, cases = ref
    sources = {s["name"]: raster_of(folder, s["raster"]) for s in cases["sources"]}
    errors = 0
    for c in cases["encode"]:
        key, opts = kwargs(c["options"])
        m = meta() if c["meta"] else None
        if "error" in c:
            errors += 1
            with pytest.raises(imaging.ImagingError) as e:
                imaging.encode(sources[c["source"]], key, meta=m, **opts)
            check_error(e.value, c["error"])
            continue
        got = imaging.encode(sources[c["source"]], key, meta=m, **opts)
        with open(folder / c["file"], "rb") as f:
            want = f.read()
        assert got == want, f"{c['source']} {c['options']} meta={c['meta']}"
    assert len(cases["encode"]) > 200 and errors < len(cases["encode"]) // 2


def test_decoding_and_probing_match_rust(ref):
    folder, cases = ref
    for c in cases["decode"]:
        with open(folder / c["file"], "rb") as f:
            data = f.read()
        opts = json.loads(c["options"])
        if c["probe"] is None:
            with pytest.raises(imaging.ImagingError):
                imaging.probe(data)
        else:
            p = imaging.probe(data)
            fmt, w, h, bpp, animated, frames = c["probe"]
            assert p == imaging.Probe(Format.get(fmt), w, h, bpp, animated, frames)
        if "error" in c:
            with pytest.raises(imaging.ImagingError) as e:
                imaging.decode(data, **opts)
            check_error(e.value, c["error"])
            continue
        d = imaging.decode(data, **opts)
        want = raster_of(folder, c["raster"])
        assert d.raster == want, f"{c['file']} {c['options']}"
        assert d.format is Format.get(c["format"])
        assert len(d.warnings) == c["warnings"]
        m = c["meta"]
        assert d.meta.orientation == m["orientation"] and d.meta.gamma == m["gamma"]
        assert d.meta.density == (tuple(m["density"]) if m["density"] else None)
        assert (len(d.meta.icc[1]) if d.meta.icc else None) == m["icc"]
        assert (len(d.meta.exif) if d.meta.exif is not None else None) == m["exif"]


def test_conversion_matches_rust(ref):
    folder, cases = ref
    sources = {s["name"]: raster_of(folder, s["raster"]) for s in cases["sources"]}
    for c in cases["convert"]:
        to = PixelFormat(*c["to"])
        opts = json.loads(c["options"])
        if "error" in c:
            with pytest.raises(imaging.ImagingError) as e:
                sources[c["source"]].convert(to, **opts)
            check_error(e.value, c["error"])
            continue
        got = sources[c["source"]].convert(to, **opts)
        assert got == raster_of(folder, c["raster"]), f"{c['source']} to {c['to']} {c['options']}"


def test_numpy_reads_match_rust(ref):
    np = pytest.importorskip("numpy")
    folder, cases = ref
    for s in cases["sources"]:
        r = raster_of(folder, s["raster"])
        with open(folder / s["raster"]["file"], "rb") as f:
            raw = f.read()
        assert r.to_numpy().tobytes() == raw
        assert Raster.from_numpy(r.to_numpy(), mode=r.format.mode, space=r.format.space).tobytes() == raw


def anim_of(folder, a):
    anim = imaging.Animation(a["width"], a["height"])
    anim.plays = a["plays"]
    anim.background = tuple(a["background"]) if a["background"] else None
    for f in a["frames"]:
        anim.append(imaging.Frame(raster_of(folder, f["raster"]), f["x"], f["y"], tuple(f["delay"]), f["dispose"],
                                  f["blend"]))
    return anim


def test_animations_match_rust(ref):
    folder, cases = ref
    for c in cases["animations"]:
        anim = anim_of(folder, c["animation"])
        for e in c["encode"]:
            key, opts = kwargs(e["options"])
            if "error" in e:
                with pytest.raises(imaging.ImagingError) as err:
                    imaging.encode_animated(anim, key, **opts)
                check_error(err.value, e["error"])
                continue
            with open(folder / e["file"], "rb") as f:
                assert imaging.encode_animated(anim, key, **opts) == f.read(), f"{c['name']} {e['options']}"
        for k in c["compose"]:
            got = anim.canvases(**json.loads(k["options"]))
            assert got == [raster_of(folder, r) for r in k["canvases"]], f"{c['name']} {k['options']}"
    for d in cases["anim_decode"]:
        with open(folder / d["file"], "rb") as f:
            data = f.read()
        opts = json.loads(d["options"])
        if "error" in d:
            with pytest.raises(imaging.ImagingError) as err:
                imaging.decode_animated(data, **opts)
            check_error(err.value, d["error"])
            continue
        got = imaging.decode_animated(data, **opts)
        want = anim_of(folder, d["animation"])
        assert got.format is Format.get(d["format"]) and len(got.warnings) == d["warnings"]
        assert list(got.animation) == list(want), f"{d['file']} {d['options']}"
        assert (got.animation.plays, got.animation.background) == (want.plays, want.background)


def test_pages_and_entries_match_rust(ref):
    folder, cases = ref
    pics = [raster_of(folder, r) for r in cases["pages"]["sources"]]
    for e in cases["pages"]["encode"]:
        _, opts = kwargs(e["options"])
        got = imaging.encode_pages(pics, **opts)
        with open(folder / e["file"], "rb") as f:
            assert got == f.read(), e["options"]
        info = [[p.width, p.height, p.bits_per_sample, p.compression, p.ifd_offset] for p in imaging.tiff_pages(got)]
        assert info == e["pages"]
    m = Meta()
    m.add_text("Title", "A test")
    m.add_text("Description", "long words " * 20, compressed=True)
    m.add_text("Author", "Élodie", language="fr", translated_key="Auteur")
    m.png_chunks = [("teSt", b"\x01\x02\x03", "before_idat")]
    m.jpeg_segments = [(0xE5, b"app five")]
    r = raster_of(folder, cases["entries"]["source"])
    for e in cases["entries"]["encode"]:
        key, opts = kwargs(e["options"])
        with open(folder / e["file"], "rb") as f:
            assert imaging.encode(r, key, meta=m, **opts) == f.read(), e["options"]


def _with_pictures(v, pics):
    """The step's options with the picture names replaced by the rasters (and the ICC name by its bytes)."""
    if isinstance(v, dict):
        return {k: (pics[x] if isinstance(x, str) and x in pics and k in ("image", "grey", "file")
                    else _with_pictures(x, pics)) for k, x in v.items()}
    if isinstance(v, list):
        return [_with_pictures(x, pics) for x in v]
    return v


def test_operations_match_rust(ref):
    """Every step on every source (5c): Raster.apply and the step's method give Rust's pixels, metadata and
    errors."""
    folder, cases = ref
    sources = {s["name"]: raster_of(folder, s["raster"]) for s in cases["sources"]}
    ran = 0
    for c in cases["operations"]:
        r = sources[c["source"]]
        step = json.loads(c["step"])
        (name, opts), = step.items()
        if "text_error" in c:
            with pytest.raises(DataError) as e:
                r.apply(step)
            assert str(e.value) == c["text_error"]
            continue
        pics = {k: raster_of(folder, v) for k, v in c["pictures"].items()}
        pics["icc"] = bytes(c["icc"])
        step = _with_pictures(step, pics)
        m = Meta()
        m.orientation = 6
        m.text = [imaging.TextEntry("Title", "old")]
        if "error" in c:
            with pytest.raises(imaging.ImagingError) as e:
                r.apply(step, meta=m)
            check_error(e.value, c["error"])
            continue
        got, gm = r.apply(step, meta=m)
        assert got == raster_of(folder, c["raster"]), c["step"] + " on " + c["source"]
        want = c["meta"]
        assert gm.orientation == want["orientation"], c["step"]
        icc = gm.icc
        assert (len(icc[1]) if icc else None) == want["icc"], c["step"]
        assert [[t.key, t.value] for t in gm.text] == c["text"], c["step"]
        if name not in ("convert", "meta"):
            assert getattr(r, name)(meta=m, **step[name])[0] == got, c["step"]
        ran += 1
    assert ran > 200


def test_batches_match_rust(ref):
    """The golden batch document run from Python (5d): the same report text and output bytes as Rust's run; and a
    memory batch through the same steps."""
    folder, cases = ref
    c = cases["batches"]
    job = folder / "py_job"
    batch = imaging.Batch.load(job / "job.json")
    rep = batch.run(control=imaging.Control(threads=2), in_flight=2)
    with open(folder / c["report"]) as f:
        assert rep.to_text(base=str(job)) == f.read()
    for rel in c["outputs"]:
        with open(folder / "rust_job" / rel, "rb") as a, open(job / rel, "rb") as b:
            assert a.read() == b.read(), rel
    mem = imaging.Batch(batch.pipeline)
    names = [n for n in mem.pipeline.names()]
    del_at = names.index("overlay")
    p = mem.pipeline
    del p[del_at]
    mem.pipeline = p

    def picture(w, h, seed):
        px = bytearray()
        for y in range(h):
            for x in range(w):
                v = lambda k: round(((x * 37 + y * 11 + seed * k) % 255) / 255 * 255)
                px += bytes((v(3), v(5), v(7), 255))
        return Raster.from_bytes(w, h, imaging.RGBA8, bytes(px))

    for k in range(3):
        mem.add_input(picture(30 + k, 20, k), name=f"m{k}.png")
    mr = mem.run()
    assert mr.summary == c["memory_summary"]
    for it, f in zip(mr.items, c["memory"]):
        with open(folder / f, "rb") as fh:
            assert it.outputs[0].data == fh.read()


def test_views_match_rust(ref):
    """Canvas views (0.34 3a3): the same documents, settings, zooms, anchors and pans give Rust's pixels."""
    folder, cases = ref
    docs = {}
    for c in cases["views"]:
        if c["doc"] not in docs:
            with open(folder / c["doc"], "rb") as f:
                docs[c["doc"]] = imaging.load_document(f.read()).document
        doc = docs[c["doc"]]
        with imaging.View(*c["size"], scale=c["scale"]) as v:
            v.settings = json.loads(c["settings"])
            v.ants_phase = c["phase"]
            v.set_zoom(c["zoom"], anchor=tuple(c["anchor"]))
            v.update(doc)
            v.pan_by(*c["pan"])
            got = v.render(doc)
            assert list(v.origin) == c["origin"], c
        with open(folder / c["pixels"], "rb") as f:
            assert got.tobytes() == f.read(), c
