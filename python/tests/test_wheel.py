"""The Python wheel (scripts/build_wheel.py): what is in it, the platform it is named for, and that pip installs it."""
import base64
import csv
import email
import hashlib
import io
import os
import re
import struct
import subprocess
import sys
import zipfile

import pytest

import brightkiln as bk

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(ROOT, "scripts"))
import build_wheel  # noqa: E402
import check_wheel  # noqa: E402

sys.path.pop(0)


@pytest.fixture(scope="module")
def wheel(tmp_path_factory):
    """A wheel around the library these tests run on."""
    return build_wheel.make(str(tmp_path_factory.mktemp("wheel")), lib=bk._L._name)


def test_the_wheel_holds_the_package_and_says_what_it_is(wheel):
    base = build_wheel.base_version()
    assert base == bk.__version__
    name, version, *tag = os.path.basename(wheel)[:-len(".whl")].split("-")
    assert (name, version, tag[:2]) == ("brightkiln", base, ["py3", "none"])
    info = f"brightkiln-{base}.dist-info/"
    with zipfile.ZipFile(wheel) as z:
        files = {n: z.read(n) for n in z.namelist()}
    package = os.path.join(ROOT, "python", "brightkiln")
    want = {f for f in os.listdir(package) if f.endswith(".py")} | {"py.typed", os.path.basename(bk._L._name)}
    assert {n[len("brightkiln/"):] for n in files if n.startswith("brightkiln/")} == want
    assert {n[len(info):] for n in files if n.startswith(info)} == {
        "METADATA", "WHEEL", "RECORD", "licenses/LICENSE-APACHE", "licenses/LICENSE-MIT", "licenses/LICENSE-Unicode.txt",
        "licenses/LICENSE-WHATWG.txt", "licenses/THIRD-PARTY.txt"}
    assert f"Tag: {'-'.join(tag)}\n".encode() in files[info + "WHEEL"]
    # every file, with its size and hash, and the record itself without
    rows = {r[0]: r[1:] for r in csv.reader(io.StringIO(files[info + "RECORD"].decode()))}
    assert rows.pop(info + "RECORD") == ["", ""] and set(rows) == set(files) - {info + "RECORD"}
    for n, (digest, size) in rows.items():
        sha = base64.urlsafe_b64encode(hashlib.sha256(files[n]).digest()).rstrip(b"=").decode()
        assert (digest, size) == (f"sha256={sha}", str(len(files[n])))
    m = email.message_from_bytes(files[info + "METADATA"])
    assert (m["Name"], m["Version"], m["Requires-Python"]) == ("brightkiln", base, ">=3.9")
    assert m["License-Expression"] == "(MIT OR Apache-2.0) AND Unicode-3.0 AND BSD-3-Clause"
    assert {info + "licenses/" + f for f in m.get_all("License-File")} == {n for n in files if "/licenses/" in n}


def test_the_same_files_make_the_same_wheel(wheel, tmp_path):
    again = build_wheel.make(str(tmp_path), lib=bk._L._name)
    with open(wheel, "rb") as a, open(again, "rb") as b:
        assert a.read() == b.read()


def test_pip_installs_it_and_it_runs_on_its_own(wheel, tmp_path):
    pytest.importorskip("pip")
    there = tmp_path / "site"
    subprocess.run([sys.executable, "-m", "pip", "install", "--no-index", "--no-deps", "--disable-pip-version-check",
                    "--target", str(there), wheel], check=True, stdout=subprocess.DEVNULL)
    env = {k: v for k, v in os.environ.items() if k not in ("BRIGHTKILN_LIB", "PYTHONPATH", "DISPLAY")}
    code = """import sys, importlib.metadata as md
import brightkiln as bk, brightkiln.audio, brightkiln.imaging, brightkiln.ui, brightkiln.gpu
s = bk.Surface((8, 8))
s.fill((255, 0, 0))
print(bk.__file__, bk._L._name, md.version("brightkiln"), s.get_at((3, 3))[:3], sep="\\n")"""
    out = subprocess.run([sys.executable, "-c", code], cwd=tmp_path, env=dict(env, PYTHONPATH=str(there)), check=True,
                         stdout=subprocess.PIPE, encoding="utf-8").stdout.splitlines()
    assert all(os.path.realpath(p).startswith(os.path.realpath(there)) for p in out[:2]), out
    assert out[2:] == [bk.__version__, "(255, 0, 0)"]


def test_versions():
    for v in ("0.36.1", "0.36.1rc1", "0.36.1.dev12", "0.36.1b0"):
        assert build_wheel.check_version(v, "0.36.1") == v
    for v in ("0.36.2", "0.36.1-rc1", "0.36.1rc01", "0.36.10", "0x36.1", "0.36.1+mine", "v0.36.1", ""):
        with pytest.raises(build_wheel.BuildError, match="is not 0.36.1"):
            build_wheel.check_version(v, "0.36.1")


def test_the_readmes_links_lead_somewhere_on_pypi():
    for version, ref in (("0.36.1", "v0.36.1"), ("0.36.1rc1", "v0.36.1rc1"), ("0.36.1.dev4", "main")):
        text = build_wheel.readme(version)
        # (what looks like a link in the examples' code is none)
        links = re.findall(r"\]\(([^()\s]+)\)", re.sub(r"^```.*?^```$", "", text, flags=re.M | re.S))
        assert links and all(t.startswith("https://") for t in links), [t for t in links if "://" not in t]
        assert f"(https://github.com/EthicSyber/brightkiln/blob/{ref}/docs/tutorial.md#5-opening-a-window)" in text
        assert f"(https://raw.githubusercontent.com/EthicSyber/brightkiln/{ref}/assets/banner/" in text


def test_every_crates_licence_is_there(wheel, tmp_path):
    with zipfile.ZipFile(wheel) as z:
        text = z.read(next(n for n in z.namelist() if n.endswith("THIRD-PARTY.txt"))).decode()
    listed = text.split("=" * 80)[0]
    assert re.search(r"^wgpu \d", listed, re.M) and re.search(r"^winit 0\.30\.13: Apache-2.0", listed, re.M)
    assert not re.search(r"^(brightkiln|image|proptest) \d", listed, re.M)  # itself, and what only its tests use
    crate = {"name": "a", "version": "1.0.0", "repository": None, "authors": ["Ann"],
             "manifest_path": str(tmp_path / "Cargo.toml")}
    assert "used under Apache-2.0" in build_wheel.notices([dict(crate, license="MIT OR Apache-2.0")])
    mit = build_wheel.notices([dict(crate, license="MIT")])
    assert "used under MIT. Copyright (c) Ann\n" in mit and "THE SOFTWARE IS PROVIDED" in mit and "EthicSyber" not in mit
    with pytest.raises(build_wheel.BuildError, match="without its licence text"):
        build_wheel.notices([dict(crate, license="ISC")])
    (tmp_path / "LICENSE").write_text("be kind  \r\n")
    two = build_wheel.notices([dict(crate, license="ISC"), dict(crate, name="b", license="ISC")])
    assert two.count("be kind") == 1 and "\na 1.0.0, b 1.0.0\n" in two


def mach_o(cpu, command):
    return struct.pack("<Ii4xIIIII", 0xFEEDFACF, cpu, 6, 2, 0, 0, 0) + struct.pack("<II8x", 0x1B, 16) + command


def pe(machine):
    return b"MZ" + bytes(58) + struct.pack("<I", 64) + b"PE\0\0" + struct.pack("<H", machine) + bytes(18)


def elf(machine, needed, versions):
    """A library with nothing but its names, what it needs and the versions it asks of libc."""
    names, at = b"\0", {}
    for n in [*needed, *versions]:
        at[n] = len(names)
        names += n.encode() + b"\0"
    dynamic = b"".join(struct.pack("<QQ", 1, at[n]) for n in needed) + bytes(16)
    need = struct.pack("<HHIII", 1, len(versions), at[needed[0]], 16, 0)
    for i, v in enumerate(versions):
        need += struct.pack("<IHHII", 0, 0, 2, at[v], 16 if i + 1 < len(versions) else 0)
    body, sections = bytes(64), [(0, b"", 0, 0), (3, names, 0, 0), (6, dynamic, 1, 0), (0x6FFFFFFE, need, 1, 1)]
    table = b""
    for kind, data, link, info in sections:
        table += struct.pack("<IIQQQQIIQQ", 0, kind, 0, 0, len(body), len(data), link, info, 0, 0)
        body += data
    head = b"\x7fELF\x02\x01\x01" + bytes(9) + struct.pack("<HHIQQQIHHHHHH", 3, machine, 1, 0, 0, len(body), 0, 64, 0, 0,
                                                            64, len(sections), 1)
    return head + body[64:] + table


def test_the_platform_is_read_from_the_library():
    tag, error = build_wheel.platform_tag, build_wheel.BuildError
    arm, intel = 0x0100000C, 0x01000007
    built = lambda v: struct.pack("<IIIIII", 0x32, 24, 1, v, 0, 0)  # noqa: E731
    assert tag(mach_o(arm, built(11 << 16))) == "macosx_11_0_arm64"
    assert tag(mach_o(intel, struct.pack("<IIII", 0x24, 16, 10 << 16 | 12 << 8, 0))) == "macosx_10_12_x86_64"
    with pytest.raises(error, match="MACOSX_DEPLOYMENT_TARGET"):
        tag(mach_o(arm, built(15 << 16 | 5 << 8)))
    assert (tag(pe(0x8664)), tag(pe(0xAA64))) == ("win_amd64", "win_arm64")
    libc = ["libc.so.6", "libm.so.6", "libgcc_s.so.1", "ld-linux-aarch64.so.1"]
    assert tag(elf(62, libc, ["GLIBC_2.2.5", "GLIBC_2.28", "GLIBC_2.9"])) == "manylinux_2_28_x86_64"
    assert tag(elf(183, libc, ["GLIBC_2.17", "GCC_4.2.0"])) == "manylinux_2_17_aarch64"
    with pytest.raises(error, match="needs libX11.so.6,"):
        tag(elf(62, ["libc.so.6", "libX11.so.6"], ["GLIBC_2.17"]))
    for data in (b"", b"MZ", b"\x7fELF\x02\x01", pe(0x14C), elf(62, libc, ["GLIBC_2.17"])[:200], b"#!/bin/sh\n" * 20):
        with pytest.raises(error):
            tag(data)


@pytest.mark.skipif(not sys.platform.startswith("linux"), reason="only Linux looks for X11's libraries")
def test_the_library_needs_no_window_system_to_load():
    with open(bk._L._name, "rb") as f:
        assert build_wheel.platform_tag(f.read()).startswith("manylinux_2_")


def test_the_tests_left_out_of_a_wheels_check_exist():
    here = os.path.dirname(os.path.abspath(__file__))
    files = sum(check_wheel.FILES.values(), [])
    assert [f for f in [*files, *check_wheel.TESTS] if not os.path.exists(os.path.join(here, f))] == []
    for file, names in check_wheel.TESTS.items():
        with open(os.path.join(here, file), encoding="utf-8") as f:
            text = f.read()
        assert [n for n in names if f"def {n}(" not in text] == []
