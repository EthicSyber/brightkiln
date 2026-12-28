#!/usr/bin/env python3
"""Builds brightkiln's Python wheel, the GPU renderer included, with Python's standard library alone.

    python3 scripts/build_wheel.py                       # for this computer, into target/wheels
    python3 scripts/build_wheel.py --target aarch64-apple-darwin
    python3 scripts/build_wheel.py --version 0.36.1rc1   # a pre-release of the version in Cargo.toml
    python3 scripts/build_wheel.py --lib target/release/libbrightkiln.so    # around a library built already

The bindings are ctypes, so one wheel serves every Python 3 on a platform. The platform in its name is read from the
library itself: the oldest macOS it was built for, the newest glibc it asks for. It is also pip's build backend
(pyproject.toml), so `pip install .` works in a clone that has Rust. It builds in target/wheel-build, away from
target/release, whose library may have been built with other features.
"""
import argparse
import base64
import ctypes
import glob
import hashlib
import json
import os
import re
import struct
import subprocess
import sys
import zipfile

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
REPO = "https://github.com/EthicSyber/brightkiln"
SITE = "https://ethicsyber.github.io/brightkiln/"
PYTHON = ">=3.9"
MACOS = "11.0"  # the oldest macOS the wheels are built for
FEATURES = "gpu"  # with the default ones
CLASSIFIERS = [
    "Development Status :: 4 - Beta", "Intended Audience :: Developers", "Operating System :: MacOS",
    "Operating System :: Microsoft :: Windows", "Operating System :: POSIX :: Linux", "Programming Language :: Python :: 3",
    "Programming Language :: Rust", "Topic :: Games/Entertainment", "Topic :: Multimedia :: Graphics",
    "Topic :: Multimedia :: Sound/Audio", "Topic :: Software Development :: Libraries", "Typing :: Typed",
]
# What a Linux library may ask the system for: the C library's parts and gcc's. X11's are looked for when a window opens.
LINUX_LIBRARIES = re.compile(r"(libc|libm|libdl|librt|libpthread|libgcc_s|ld-linux-[a-z0-9-]+)\.so\.\d+$")


class BuildError(Exception):
    """The wheel cannot be built; the message says why."""


def _read(path):
    with open(os.path.join(ROOT, path), encoding="utf-8") as f:
        return f.read()


def _found(pattern, text, what):
    m = re.search(pattern, text, re.M)
    if not m:
        raise BuildError(f"no {what}")
    return m.group(1)


# --- the version and the metadata ---

def base_version():
    """The version in Cargo.toml, which the package's `__version__` has to match."""
    cargo = _found(r'^version = "([^"]+)"', _read("Cargo.toml"), "version in Cargo.toml")
    python = _found(r'^__version__ = "([^"]+)"', _read("python/brightkiln/__init__.py"), "__version__")
    if cargo != python:
        raise BuildError(f"Cargo.toml says version {cargo}, python/brightkiln/__init__.py {python}")
    return cargo


def check_version(version, base):
    """`version`, if it is `base` or a pre-release of it (0.36.1rc1, 0.36.1.dev4)."""
    if not re.fullmatch(re.escape(base) + r"((a|b|rc)(0|[1-9]\d*)|\.dev(0|[1-9]\d*))?", version):
        raise BuildError(f"version {version} is not {base}, {base}rcN or {base}.devN")
    return version


def readme(version):
    """README.md for PyPI's page: links to the repository's files, which lead nowhere there, lead to GitHub."""
    ref = "main" if ".dev" in version else f"v{version}"

    def link(m):
        picture, text, target = m.groups()
        path, _, anchor = target.partition("#")
        if not path or "://" in path or not os.path.exists(os.path.join(ROOT, path)):
            return m.group(0)
        if picture:  # the file itself
            return f"![{text}]({REPO.replace('github.com', 'raw.githubusercontent.com')}/{ref}/{path})"
        return f"[{text}]({REPO}/blob/{ref}/{path}{'#' + anchor if anchor else ''})"

    return re.sub(r"(!)?\[([^\[\]]*)\]\(([^()\s]+)\)", link, _read("README.md"))


def metadata(version, licenses):
    cargo = _read("Cargo.toml")
    lines = [
        "Metadata-Version: 2.4", "Name: brightkiln", f"Version: {version}",
        "Summary: " + _found(r'^description = "([^"]+)"', cargo, "description in Cargo.toml"),
        "Author: EthicSyber", "License-Expression: " + _found(r'^license = "([^"]+)"', cargo, "license in Cargo.toml"),
        *(f"License-File: {name}" for name in licenses),
        "Keywords: " + ",".join(re.findall(r'"([^"]+)"', _found(r"^keywords = \[(.*)\]", cargo, "keywords in Cargo.toml"))),
        f"Project-URL: Homepage, {SITE}", f"Project-URL: Documentation, {SITE}", f"Project-URL: Source, {REPO}",
        f"Project-URL: Changelog, {SITE}changelog/", f"Project-URL: Issues, {REPO}/issues",
        *(f"Classifier: {c}" for c in CLASSIFIERS),
        f"Requires-Python: {PYTHON}", "Description-Content-Type: text/markdown; charset=UTF-8",
    ]
    return "\n".join(lines) + "\n\n" + readme(version)


# --- the licences of the crates in the library ---

LICENSE_FILE = re.compile(r"(licen[cs]e|copying|notice|unlicense|copyright)", re.I)


def crates(meta):
    """The crates a library built from `cargo metadata`'s answer holds (no build or test ones), but brightkiln."""
    packages = {p["id"]: p for p in meta["packages"]}
    needs = {n["id"]: [d["pkg"] for d in n["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
             for n in meta["resolve"]["nodes"]}
    root = meta["resolve"]["root"]
    seen, left = {root}, [root]
    while left:
        for d in needs[left.pop()]:
            if d not in seen:
                seen.add(d)
                left.append(d)
    return sorted((packages[i] for i in seen - {root}), key=lambda p: (p["name"], p["version"]))


def notices(packages):
    """The licence texts of `packages`, each text once with the crates it comes with."""
    texts, listed = {}, []
    for p in packages:
        name = f"{p['name']} {p['version']}"
        folder = os.path.dirname(p["manifest_path"])
        files = [f for f in sorted(os.listdir(folder)) if LICENSE_FILE.match(f) and os.path.isfile(os.path.join(folder, f))]
        listed.append(f"{name}: {p['license']} ({p['repository'] or 'https://crates.io/crates/' + p['name']})")
        offered = re.split(r"[ /()]+", p["license"] or "")
        if not files and "Apache-2.0" in offered:  # which asks for its text alone
            listed[-1] += ", used under Apache-2.0: LICENSE-APACHE"
        elif not files and "MIT" in offered:  # which asks for the copyright line too: the authors the crate names
            listed[-1] += f", used under MIT. Copyright (c) {', '.join(p['authors']) or 'its contributors'}"
            permission = "Permission is hereby granted" + _read("LICENSE-MIT").strip().split("Permission is hereby granted")[1]
            texts.setdefault(permission, []).append(name)
        elif not files:
            raise BuildError(f"{name} ({p['license']}) comes without its licence text")
        for f in files:
            with open(os.path.join(folder, f), encoding="utf-8", errors="replace") as t:
                text = "\n".join(line.rstrip() for line in t.read().strip().splitlines())
            names = texts.setdefault(text, [])
            if name not in names:
                names.append(name)
    rule = "=" * 80
    out = ["brightkiln's library holds these crates, under the licences given:", "", *listed]
    for text, names in texts.items():
        out += ["", rule, ", ".join(names), rule, "", text]
    return "\n".join(out) + "\n"


# --- the platform, read from the library ---

def platform_tag(data):
    """The wheel's platform for a library's bytes (`macosx_11_0_arm64`, `win_amd64`, `manylinux_2_28_x86_64`)."""
    try:
        if data[:4] == b"\x7fELF":
            return _elf(data)
        if data[:4] == b"\xcf\xfa\xed\xfe":
            return _mach_o(data)
        if data[:2] == b"MZ":
            pe = struct.unpack_from("<I", data, 60)[0]
            machine = struct.unpack_from("<H", data, pe + 4)[0]
            tag = {0x8664: "win_amd64", 0xAA64: "win_arm64"}.get(machine)
            if data[pe:pe + 4] == b"PE\0\0" and tag:
                return tag
    except (struct.error, IndexError, ValueError) as e:
        raise BuildError(f"the library cannot be read: {e}") from e
    raise BuildError("the library is not one for macOS, Windows or Linux on a known processor")


def _mach_o(data):
    cpu, count = struct.unpack_from("<i8xI", data, 4)
    arch = {0x0100000C: "arm64", 0x01000007: "x86_64"}.get(cpu)
    at, oldest = 32, None
    for _ in range(count):
        kind, size = struct.unpack_from("<II", data, at)
        if kind == 0x32:  # LC_BUILD_VERSION: platform, oldest system
            oldest = struct.unpack_from("<I", data, at + 12)[0]
        elif kind == 0x24:  # LC_VERSION_MIN_MACOSX
            oldest = struct.unpack_from("<I", data, at + 8)[0]
        at += size
    if not arch or oldest is None:
        raise BuildError("the library does not say which Mac it is for")
    major, minor = oldest >> 16, oldest >> 8 & 255
    if major > 10 and minor:
        raise BuildError(f"built for macOS {major}.{minor}: set MACOSX_DEPLOYMENT_TARGET to a whole version")
    return f"macosx_{major}_{minor}_{arch}"


def _elf(data):
    if data[4:6] != b"\x02\x01":
        raise BuildError("the library is not a 64-bit little-endian one")
    arch = {62: "x86_64", 183: "aarch64"}.get(struct.unpack_from("<H", data, 18)[0])
    if not arch:
        raise BuildError("the library is for a processor there is no wheel for")
    offset, size, count = struct.unpack_from("<Q", data, 40)[0], *struct.unpack_from("<HH", data, 58)
    # each section: type, offset, size, the section with its texts, how many entries
    sections = [struct.unpack_from("<4xI16xQQII", data, offset + i * size) for i in range(count)]

    def text(section, at):
        start = sections[section][1] + at
        return data[start:data.index(b"\0", start)].decode()

    libraries, newest = [], (2, 17)  # the oldest glibc Rust's own library runs on
    for kind, start, length, link, entries in sections:
        if kind == 6:  # SHT_DYNAMIC
            for at in range(start, start + length, 16):
                tag, value = struct.unpack_from("<QQ", data, at)
                if tag == 1:  # DT_NEEDED
                    libraries.append(text(link, value))
        elif kind == 0x6FFFFFFE:  # SHT_GNU_verneed: the versions of each library's functions it was linked with
            for _ in range(entries):
                many, at, step = struct.unpack_from("<2xH4xII", data, start)
                at += start
                for _ in range(many):
                    name, following = struct.unpack_from("<8xII", data, at)
                    m = re.fullmatch(r"GLIBC_(\d+)\.(\d+)(\.\d+)?", text(link, name))
                    if m:
                        newest = max(newest, (int(m.group(1)), int(m.group(2))))
                    at += following
                start += step
    others = [name for name in libraries if not LINUX_LIBRARIES.match(name)]
    if others:
        raise BuildError(f"the library needs {', '.join(others)}, which not every Linux system has")
    return f"manylinux_{newest[0]}_{newest[1]}_{arch}"


# --- building ---

def _cargo(*args, **kwargs):
    try:
        return subprocess.run(["cargo", *args], cwd=ROOT, check=True, **kwargs)
    except FileNotFoundError as e:
        raise BuildError("building brightkiln needs Rust: https://rustup.rs") from e
    except subprocess.CalledProcessError as e:
        raise BuildError(f"cargo {args[0]} failed") from e


def host():
    out = _cargo("--version", "--verbose", stdout=subprocess.PIPE, encoding="utf-8").stdout
    return _found(r"^host: (\S+)", out, "host in cargo's version")


def library_name(target):
    return "brightkiln.dll" if "windows" in target else "libbrightkiln.dylib" if "apple" in target else "libbrightkiln.so"


def build_library(target):
    """Builds the library for `target` and returns its path."""
    env = dict(os.environ, CARGO_PROFILE_RELEASE_STRIP="symbols")
    if "apple" in target:
        env.setdefault("MACOSX_DEPLOYMENT_TARGET", MACOS)
    if "windows-msvc" in target:  # Microsoft's C runtime inside the library: not every Windows has it
        env["RUSTFLAGS"] = (env.get("RUSTFLAGS", "") + " -C target-feature=+crt-static").strip()
    folder = os.path.join(ROOT, "target", "wheel-build")
    _cargo("build", "--release", "--locked", "--lib", "--features", FEATURES, "--target", target, "--target-dir", folder,
           env=env, stdout=sys.stderr)
    return os.path.join(folder, target, "release", library_name(target))


def check_library(path, base):
    """That the library, if this computer can load it, is the version the wheel says."""
    try:
        v = ctypes.CDLL(os.path.abspath(path)).bk_version()
    except OSError:
        return  # another platform's
    version = f"{v >> 16}.{v >> 8 & 255}.{v & 255}"
    if version != base:
        raise BuildError(f"the library is version {version}, Cargo.toml says {base}")


def make(out, version=None, target=None, lib=None):
    """Makes the wheel in the folder `out` and returns its path."""
    base = base_version()
    version = check_version(version or base, base)
    target = target or host()
    built = lib or build_library(target)
    check_library(built, base)
    with open(built, "rb") as f:
        library = f.read()
    runtime = re.search(rb"(?i)\b(vcruntime|msvcp)[0-9_]+\.dll\0", library)
    if runtime and not lib:
        raise BuildError(f"the library needs {runtime.group()[:-1].decode()}, which not every Windows has")
    tag = f"py3-none-{platform_tag(library)}"
    answer = _cargo("metadata", "--locked", "--format-version", "1", "--features", FEATURES, "--filter-platform", target,
                    stdout=subprocess.PIPE, encoding="utf-8").stdout

    info = f"brightkiln-{version}.dist-info"
    licenses = {name: _read(path) for name, path in (
        ("LICENSE-APACHE", "LICENSE-APACHE"), ("LICENSE-MIT", "LICENSE-MIT"),
        ("LICENSE-Unicode.txt", "src/unicode/LICENSE-Unicode.txt"),
        ("LICENSE-WHATWG.txt", "src/web/encoding/LICENSE-WHATWG.txt"))}
    licenses["THIRD-PARTY.txt"] = notices(crates(json.loads(answer)))
    files = {}
    package = os.path.join(ROOT, "python", "brightkiln")
    for path in sorted(glob.glob(os.path.join(package, "*.py"))) + [os.path.join(package, "py.typed")]:
        with open(path, "rb") as f:
            files["brightkiln/" + os.path.basename(path)] = f.read()
    files["brightkiln/" + library_name(target)] = library
    for name, text in licenses.items():
        files[f"{info}/licenses/{name}"] = text.encode()
    files[f"{info}/METADATA"] = metadata(version, licenses).encode()
    files[f"{info}/WHEEL"] = (
        f"Wheel-Version: 1.0\nGenerator: brightkiln build_wheel.py\nRoot-Is-Purelib: false\nTag: {tag}\n").encode()
    record = [f"{name},sha256={base64.urlsafe_b64encode(hashlib.sha256(data).digest()).rstrip(b'=').decode()},{len(data)}"
              for name, data in files.items()]
    files[f"{info}/RECORD"] = "\n".join([*record, f"{info}/RECORD,,", ""]).encode()

    os.makedirs(out, exist_ok=True)
    path = os.path.join(out, f"brightkiln-{version}-{tag}.whl")
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name, data in files.items():
            entry = zipfile.ZipInfo(name, (2020, 1, 1, 0, 0, 0))  # one date: the same files make the same wheel
            entry.create_system = 3
            entry.external_attr = (0o100755 if data is library else 0o100644) << 16
            entry.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(entry, data)
    return path


# --- pip's build backend (PEP 517) ---

def build_wheel(wheel_directory, config_settings=None, metadata_directory=None):
    """What `pip install .` and `pip wheel .` call."""
    return os.path.basename(make(wheel_directory))


def build_sdist(sdist_directory, config_settings=None):
    """No source package is published: the repository is the source."""
    raise BuildError(f"brightkiln has no source package: clone {REPO}")


def main():
    p = argparse.ArgumentParser(description="Builds brightkiln's Python wheel.")
    p.add_argument("--out", default=os.path.join(ROOT, "target", "wheels"), help="the folder it goes in")
    p.add_argument("--version", help="Cargo.toml's version, or a pre-release of it: 0.36.1rc1, 0.36.1.dev4")
    p.add_argument("--show-version", action="store_true", help="only check the version and print it")
    p.add_argument("--target", help="the Rust target to build for (this computer's)")
    p.add_argument("--lib", help="a library built already, instead of building one")
    a = p.parse_args()
    try:
        if a.show_version:
            print(check_version(a.version or base_version(), base_version()))
            return
        path = make(a.out, a.version, a.target, a.lib)
    except BuildError as e:
        sys.exit(f"build_wheel.py: {e}")
    print(f"{path} ({os.path.getsize(path) / 1e6:.1f} MB)")


if __name__ == "__main__":
    main()
