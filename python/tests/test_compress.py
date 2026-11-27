"""brightkiln.compress against Python's zlib and zipfile and Info-ZIP's zip and unzip: DEFLATE and checksums both
ways, our archives read by zipfile and tested by unzip, zipfile's and zip's archives (ZIP64 forced, data
descriptors, code page 437 names, extended timestamps) read by ours, errors, safe paths and no handle left."""
import gc
import io
import os
import random
import shutil
import subprocess
import zipfile
import zlib

import pytest

from brightkiln import compress


def blob(n, seed):
    r = random.Random(seed)
    parts = []
    while sum(map(len, parts)) < n:
        parts.append(bytes(r.getrandbits(8) for _ in range(300)) if r.random() < 0.5 else bytes([r.randrange(256)]) * 700)
    return b"".join(parts)[:n]


DATA = blob(120_000, 1)


def test_deflate_and_checksums_match_zlib():
    assert compress.crc32(DATA) == zlib.crc32(DATA)
    assert compress.crc32(DATA[500:], compress.crc32(DATA[:500])) == zlib.crc32(DATA)
    assert compress.adler32(DATA) == zlib.adler32(DATA)
    for fmt, wbits in (("raw", -15), ("zlib", 15), ("gzip", 31)):
        for level in (0, 1, 6, 9):
            z = compress.deflate(DATA, fmt, level)
            assert zlib.decompress(z, wbits) == DATA
        theirs = zlib.compressobj(6, zlib.DEFLATED, wbits)
        t = theirs.compress(DATA) + theirs.flush()
        assert compress.inflate(t, fmt) == DATA
        if fmt != "raw":
            assert compress.inflate(t) == DATA
    with pytest.raises(compress.CompressError) as e:
        compress.inflate(compress.deflate(DATA), max_output=1000)
    assert e.value.kind == "limit"
    with pytest.raises(compress.CompressError) as e:
        compress.inflate(b"\x78\x9c\xff\xff")
    assert e.value.kind in ("format", "truncated")
    with pytest.raises(ValueError):
        compress.deflate(DATA, "auto")
    with pytest.raises(ValueError):
        compress.deflate(DATA, level=10)


def make_archive(zip64="auto"):
    w = compress.ZipWriter()
    w.add("mimetype", b"image/openraster", method="stored")
    w.add("data/big.bin", DATA, level=9, zip64=zip64, time=(2026, 11, 26, 13, 45, 20), modified=1_764_000_000,
          comment="ünïcode comment")
    w.add("stored.bin", DATA[:3000], method="stored", zip64=zip64)
    w.add("名前/ファイル.txt", "こんにちは".encode())
    w.add("empty", b"")
    w.add_dir("Thumbnails")
    w.set_comment(b"archive comment")
    return w.finish()


@pytest.mark.parametrize("zip64", ["auto", "always"])
def test_zipfile_reads_ours(zip64):
    a = make_archive(zip64)
    with zipfile.ZipFile(io.BytesIO(a)) as z:
        assert z.testzip() is None
        assert z.namelist() == ["mimetype", "data/big.bin", "stored.bin", "名前/ファイル.txt", "empty", "Thumbnails/"]
        assert z.comment == b"archive comment"
        assert z.read("data/big.bin") == DATA
        assert z.read("stored.bin") == DATA[:3000]
        assert z.read("名前/ファイル.txt") == "こんにちは".encode()
        i = z.getinfo("data/big.bin")
        assert i.date_time == (2026, 11, 26, 13, 45, 20)
        assert i.comment == "ünïcode comment".encode()
        assert i.compress_type == zipfile.ZIP_DEFLATED
        assert z.getinfo("mimetype").compress_type == zipfile.ZIP_STORED
        assert z.getinfo("Thumbnails/").is_dir()
        if zip64 == "always":
            assert b"\x01\x00\x18\x00" in a  # a central ZIP64 field with three sizes
    # and back through ours
    r = compress.ZipReader(a)
    assert r.zip64 == (zip64 == "always")
    e = r.entries[1]
    assert (e.name, e.method, e.size, e.time, e.modified) == ("data/big.bin", "deflated", len(DATA),
                                                             (2026, 11, 26, 13, 45, 20), 1_764_000_000)
    assert e.comment == "ünïcode comment"
    assert r.read("data/big.bin") == DATA
    assert r.entries[5].is_dir


def zipfile_archive(seekable, force_zip64):
    buf = io.BytesIO()
    target = buf if seekable else NonSeekable(buf)
    with zipfile.ZipFile(target, "w", compression=zipfile.ZIP_DEFLATED) as z:
        z.writestr(zipfile.ZipInfo("mimetype"), b"image/openraster", compress_type=zipfile.ZIP_STORED)
        with z.open("big.bin", "w", force_zip64=force_zip64) as f:
            f.write(DATA)
        z.writestr("ünï/x.txt", b"x" * 1000)
        z.mkdir("folder") if hasattr(z, "mkdir") else z.writestr("folder/", b"")
        z.comment = b"theirs"
    return buf.getvalue()


class NonSeekable(io.RawIOBase):
    """A stream zipfile cannot seek back in, so it writes data descriptors."""

    def __init__(self, inner):
        self.inner = inner

    def writable(self):
        return True

    def write(self, b):
        return self.inner.write(b)

    def flush(self):
        pass


@pytest.mark.parametrize("seekable", [True, False])
@pytest.mark.parametrize("force_zip64", [False, True])
def test_ours_reads_zipfile(seekable, force_zip64):
    a = zipfile_archive(seekable, force_zip64)
    r = compress.ZipReader(a)
    assert r.names() == ["mimetype", "big.bin", "ünï/x.txt", "folder/"]
    assert r.comment == b"theirs"
    assert r.read("big.bin") == DATA
    assert r.read(2) == b"x" * 1000
    assert r.read("mimetype") == b"image/openraster"
    big = r.entries[1]
    assert bool(big.flags & 8) == (not seekable)
    # zipfile puts the forced ZIP64 field in the local header only (the central sizes are small)
    assert (big.local_extra[:2] == b"\x01\x00") == force_zip64
    # a raw copy of every entry reads back in zipfile
    w = compress.ZipWriter()
    for i in range(len(r)):
        w.add_raw(r, i)
    with zipfile.ZipFile(io.BytesIO(w.finish())) as z:
        assert z.testzip() is None
        assert z.read("big.bin") == DATA


def test_code_page_437_names():
    # a UTF-8 name with the flag cleared reads as code page 437, as zipfile reads it
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr("café ñ.txt", b"x")
    a = bytearray(buf.getvalue())
    for sig, at in ((b"PK\x03\x04", 6), (b"PK\x01\x02", 8)):
        p = a.find(sig)
        a[p + at + 1] &= ~0x08
    a = bytes(a)
    with zipfile.ZipFile(io.BytesIO(a)) as z:
        theirs = z.namelist()[0]
    e = compress.ZipReader(a).entries[0]
    assert e.name == theirs == "café ñ.txt".encode().decode("cp437")
    assert e.raw_name == "café ñ.txt".encode()
    # every high byte of code page 437, put in place of an ASCII name of the same length
    w = compress.ZipWriter()
    w.add("x" * 128, b"x", method="stored")
    a = w.finish().replace(b"x" * 128, bytes(range(0x80, 0x100)))
    with zipfile.ZipFile(io.BytesIO(a)) as z:
        theirs = z.namelist()[0]
    assert compress.ZipReader(a).entries[0].name == theirs == bytes(range(0x80, 0x100)).decode("cp437")


@pytest.mark.skipif(not shutil.which("unzip"), reason="unzip is not installed")
def test_unzip_tests_ours(tmp_path):
    for zip64 in ("auto", "always"):
        p = tmp_path / f"ours-{zip64}.zip"
        p.write_bytes(make_archive(zip64))
        # unzip prints the names in its own encoding (macOS's unzip mangles UTF-8 ones): read its output leniently
        out = subprocess.run(["unzip", "-t", str(p)], capture_output=True)
        stdout, stderr = (b.decode("utf-8", "replace") for b in (out.stdout, out.stderr))
        assert out.returncode == 0, stdout + stderr
        assert "No errors detected" in stdout


@pytest.mark.skipif(not shutil.which("zip"), reason="zip is not installed")
def test_ours_reads_info_zip(tmp_path):
    src = tmp_path / "src"
    (src / "sub").mkdir(parents=True)
    (src / "sub" / "big.bin").write_bytes(DATA)
    (src / "a.txt").write_bytes(b"hello\n" * 100)
    os.utime(src / "a.txt", (1_700_000_000, 1_700_000_000))
    for flags in ([], ["-fz"], ["-0"]):
        p = tmp_path / f"theirs{''.join(flags)}.zip"
        subprocess.run(["zip", "-q", "-r", *flags, str(p), "a.txt", "sub"], cwd=src, check=True)
        r = compress.ZipReader(p)
        assert r.read("sub/big.bin") == DATA
        assert r.read("a.txt") == b"hello\n" * 100
        a = r.entries[r.index("a.txt")]
        assert a.modified == 1_700_000_000  # the extended timestamp zip writes
        if flags == ["-fz"]:
            assert r.zip64 and all(e.zip64 for e in r.entries)
        r.close()
        with pytest.raises(ValueError):
            r.read(0)


def test_errors_and_limits():
    a = make_archive()
    with pytest.raises(compress.CompressError) as e:
        compress.ZipReader(b"not a zip")
    assert e.value.kind == "format"
    with pytest.raises(compress.CompressError) as e:
        compress.ZipReader(a, max_entries=2)
    assert e.value.kind == "limit"
    r = compress.ZipReader(a, max_entry_size=100_000)
    with pytest.raises(compress.CompressError) as e:
        r.read("data/big.bin")
    assert e.value.kind == "limit"
    # a damaged central CRC
    b = bytearray(a)
    p = b.find(b"PK\x01\x02", b.find(b"PK\x01\x02") + 4)  # the second entry's central header
    b[p + 16] ^= 1
    with pytest.raises(compress.CompressError) as e:
        compress.ZipReader(bytes(b)).read(1)
    assert e.value.kind == "checksum" and e.value.offset > 0
    with pytest.raises(KeyError):
        r.read("missing")
    with pytest.raises(IndexError):
        r.read(99)
    w = compress.ZipWriter()
    w.add("a", b"")
    with pytest.raises(ValueError):
        w.add("a", b"")
    with pytest.raises(ValueError):
        w.add("b", b"", method="lzma")
    with pytest.raises(ValueError):
        w.add("b", b"", time=(1970, 1, 1, 0, 0, 0))
    w.finish()
    with pytest.raises(ValueError):
        w.add("c", b"")
    with pytest.raises(OSError):
        compress.ZipReader("/nonexistent/brightkiln.zip")


def test_unsupported_methods_copy_raw():
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        z.writestr("a.txt", b"aaaa" * 100, compress_type=zipfile.ZIP_BZIP2)
        z.writestr("b.txt", b"plain")
    r = compress.ZipReader(buf.getvalue())
    assert r.entries[0].method == 12
    with pytest.raises(compress.CompressError) as e:
        r.read(0)
    assert (e.value.kind, str(e.value)) == ("unsupported", "unsupported method 12 at byte 35")
    w = compress.ZipWriter()
    w.add_raw(r, "a.txt", name="renamed.txt")
    w.add_raw(r, 1)
    with zipfile.ZipFile(io.BytesIO(w.finish())) as z:
        assert z.read("renamed.txt") == b"aaaa" * 100  # zipfile reads bzip2
        assert z.read("b.txt") == b"plain"


def test_files_and_safe_paths(tmp_path):
    w = compress.ZipWriter()
    w.add("../evil", b"x")
    w.add("ok/./file.txt", b"y")
    p = tmp_path / "a.zip"
    w.save(p)
    with compress.ZipReader(p) as r:
        with pytest.raises(ValueError):
            compress.safe_path(r.entries[0].name)
        assert compress.safe_path(r.entries[1].name) == "ok/file.txt"
    for bad in ("/abs", "C:/x", "a\\b", "", "a/../.."):
        with pytest.raises(ValueError):
            compress.safe_path(bad)


def test_no_handles_left():
    r = compress.ZipReader(make_archive())
    w = compress.ZipWriter()
    w.add_raw(r, 0)
    del r, w
    gc.collect()
    assert compress._live_handles() == (0, 0)
