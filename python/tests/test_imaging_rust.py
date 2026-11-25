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
