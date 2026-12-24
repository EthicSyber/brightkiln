"""The demos' three versions: run without a window (``--out FOLDER``) the Rust, C and Python ones write the same files,
byte for byte; and the Rust and C ones run in a window in both loops and both window kinds (test_demos.py runs Python's).

C is built with ``-ffp-contract=off`` against the release library, Rust in the debug profile with every feature the demos
use. The windowed runs need a display (e.g. xvfb-run); BRIGHTKILN_REQUIRE_DISPLAY turns a window that cannot open into a
failure."""
import json
import os
import re
import shutil
import subprocess
import sys

import pytest

from brightkiln import gpu
from demo_files import ROOT, demo_path

LIB = os.path.join(ROOT, "target", "release")
REQUIRE = bool(os.environ.get("BRIGHTKILN_REQUIRE_DISPLAY"))
GPU = gpu.HAS_GPU and gpu.is_available()

# Each demo with the arguments of its windowed runs; none: it opens no window (the labs compare their files themselves).
LOOPS = [[], ["--poll"], ["--gpu"], ["--gpu", "--poll"]]
DEMOS = {
    "bounce": [[], ["--poll"]],
    "bounce_gpu": [[], ["--poll"]],
    "sprite_demo": LOOPS,
    "window_demo": [*LOOPS, ["--second"], ["--second", "--poll"], ["--second", "--gpu"], ["--second", "--gpu", "--poll"]],
    "input_demo": [[], ["--gpu"], ["--grab", "confined", "--repeat"]],
    "gamepad_demo": [["--virtual"]],
    "actions_demo": [*LOOPS[:3], ["--gpu", "--poll", "--virtual"]],
    "collide_demo": [[], ["--poll", "--top-down"], ["--gpu"], ["--gpu", "--poll", "--top-down"]],
    "tilemap_demo": LOOPS,
    "particles_demo": LOOPS,
    "ui_demo": LOOPS,
    "editor_demo": [*LOOPS, ["--view"], ["--view", "--poll"], ["--view", "--gpu"], ["--view", "--gpu", "--poll"]],
    "ecs_demo": LOOPS,
    "audio_demo": [["--silent", *args] for args in LOOPS],
    "sound_demo": [],
    "data_demo": LOOPS,
}


def tree(folder):
    """Every file under `folder`, as {relative path: bytes}."""
    files = {}
    for here, _, names in os.walk(folder):
        for n in names:
            with open(os.path.join(here, n), "rb") as f:
                files[os.path.relpath(os.path.join(here, n), folder).replace(os.sep, "/")] = f.read()
    return files


@pytest.fixture(scope="module")
def rust_demos():
    """Builds every Rust demo; gives the folder they are in."""
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to build the Rust demos")
    names = [a for n in DEMOS for a in ("--example", n)]
    r = subprocess.run([cargo, "build", "--quiet", "--features", "gpu", *names], cwd=ROOT, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    r = subprocess.run([cargo, "metadata", "--no-deps", "--format-version", "1"], cwd=ROOT, capture_output=True, text=True)
    return os.path.join(json.loads(r.stdout)["target_directory"], "debug", "examples")


@pytest.fixture(scope="module")
def c_demos(tmp_path_factory):
    """Builds a C demo when it is first asked for: gives a function from its name to the program."""
    cc = shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")
    has_lib = any(os.path.exists(os.path.join(LIB, n)) for n in ("libbrightkiln.so", "libbrightkiln.dylib"))
    if not cc or not has_lib or sys.platform == "win32":
        pytest.skip("needs a C compiler and a built libbrightkiln (cargo build --release)")
    folder, built = tmp_path_factory.mktemp("c_demos"), {}

    def program(name):
        if name not in built:
            exe = str(folder / name)
            flags = ["-O2", "-ffp-contract=off", "-Wall", "-Wextra", "-Werror", *(["-DBK_GPU"] if gpu.HAS_GPU else [])]
            r = subprocess.run([cc, *flags, "-I" + os.path.join(ROOT, "include"), demo_path(name + ".c"), "-L" + LIB,
                                "-lbrightkiln", "-lm", "-o", exe], capture_output=True, text=True)
            assert r.returncode == 0, r.stderr
            built[name] = exe
        return built[name]

    return program


def run(command, timeout=300):
    env = dict(os.environ, LD_LIBRARY_PATH=LIB, DYLD_LIBRARY_PATH=LIB)
    return subprocess.run(command, capture_output=True, text=True, env=env, timeout=timeout)


@pytest.mark.parametrize("name", DEMOS)
def test_the_three_versions_write_the_same_files(name, rust_demos, c_demos, tmp_path):
    if name == "bounce_gpu" and not GPU:
        pytest.skip("no GPU is available here")
    commands = {"python": [sys.executable, demo_path(name + ".py")], "c": [c_demos(name)],
                "rust": [os.path.join(rust_demos, name)]}
    files = {}
    for language, command in commands.items():
        r = run([*command, "--out", str(tmp_path / language)])
        assert r.returncode == 0, f"{language}: {r.stdout[-2000:]}{r.stderr}"
        files[language] = tree(tmp_path / language)
    python = files["python"]
    assert python["log.txt"] and any(n.endswith((".png", ".wav")) for n in python), sorted(python)
    for language in ("c", "rust"):
        other = files[language]
        assert other["log.txt"].decode().splitlines() == python["log.txt"].decode().splitlines(), language
        assert set(other) == set(python), language
        assert [n for n in python if other[n] != python[n]] == [], language


def test_the_sound_demo_plays_silently_in_every_language(rust_demos, c_demos):
    """Through a real output, which plays in real time, but one that needs no sound card. A block is silent when the demo
    holds the mixer at that very moment: now and then one may be, in a debug build on a busy machine."""
    programs = {"python": [sys.executable, demo_path("sound_demo.py")], "c": [c_demos("sound_demo")],
                "rust": [os.path.join(rust_demos, "sound_demo")]}
    for language, command in programs.items():
        r = run([*command, "--silent"], timeout=60)
        assert r.returncode == 0, f"{language}: {r.stdout}{r.stderr}"
        assert "sound output open: 48000 Hz, 2 channel(s)\n" in r.stdout, r.stdout
        done = re.search(r"^(\d+) blocks, \d+ frames; (\d+) blocks lost to contention, 0 to panics$", r.stdout, re.M)
        assert done and int(done[2]) * 100 <= int(done[1]), f"{language}: {r.stdout}"


RUNS = [pytest.param(language, name, args, id=f"{language} {name} {' '.join(args)}".strip())
        for name, runs in DEMOS.items() for args in runs for language in ("rust", "c")]


@pytest.mark.skipif(not os.environ.get("DISPLAY") and sys.platform != "darwin", reason="needs a display (try xvfb-run)")
@pytest.mark.parametrize("language,name,args", RUNS)
def test_the_rust_and_c_versions_run_in_a_window(language, name, args, rust_demos, c_demos, tmp_path):
    if (name == "bounce_gpu" or "--gpu" in args) and not (gpu.HAS_WINDOW and GPU):
        pytest.skip("libbrightkiln has no GPU window support")
    program = os.path.join(rust_demos, name) if language == "rust" else c_demos(name)
    folder = ["--dir", str(tmp_path / "files")] if name in ("audio_demo", "data_demo") else []
    r = run([program, "--frames", "20", *args, *folder], timeout=120)
    if r.returncode != 0 and "could not open" in r.stderr and not REQUIRE:
        pytest.skip(f"no window available here: {r.stderr.strip().splitlines()[-1]}")
    assert r.returncode == 0, r.stdout + r.stderr
    assert re.search(r"^20 frames in ", r.stdout, re.M), r.stdout
    assert "main loop finished\n" in r.stdout and "window closed\n" in r.stdout, r.stdout
    assert ("loop: polling" in r.stdout) == ("--poll" in args or name == "gamepad_demo"), r.stdout
    if "--second" in args:
        assert "second window opened (id " in r.stdout and "second window closed" in r.stdout, r.stdout
    if "--view" in args:
        assert "view window opened (id " in r.stdout and "view window closed" in r.stdout, r.stdout


@pytest.mark.skipif(not os.environ.get("DISPLAY") and sys.platform != "darwin", reason="needs a display (try xvfb-run)")
@pytest.mark.parametrize("language", ["rust", "c"])
def test_the_window_demos_tour_in_rust_and_c(language, rust_demos, c_demos):
    """Every step of the tour through a real window; test_window_demo.py runs Python's in both loops and both kinds."""
    program = os.path.join(rust_demos, "window_demo") if language == "rust" else c_demos("window_demo")
    r = run([program, "--tour", "--tour-frames", "6", "--no-exclusive"], timeout=300)
    if r.returncode != 0 and "could not open" in r.stderr and not REQUIRE:
        pytest.skip(f"no window available here: {r.stderr.strip().splitlines()[-1]}")
    assert r.returncode == 0, r.stdout + r.stderr
    for step in ("borderless", "maximized", "windowed", "follow off", "follow on", "vsync 3", "second window",
                 "cursor 14", "second window closed"):
        assert f"tour: {step}\n" in r.stdout, r.stdout
    for step in ("borderless", "follow off", "follow on"):
        assert f"tour: {step} reached after " in r.stdout, r.stdout
    assert "tour done" in r.stdout and "mode: windowed, follow: on, drops: 0, cursor: auto" in r.stdout, r.stdout
