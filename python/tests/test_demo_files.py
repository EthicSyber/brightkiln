"""The demo folders: every demo in Rust, C and Python side by side, listed in demos/README.md and in Cargo.toml."""
import os
import re

from demo_files import DEMOS, ROOT

LANGUAGES = {".rs": "Rust", ".c": "C", ".py": "Python"}
# Demos not in every language yet. An entry no longer needed fails the test, so the list only says what is true.
STILL_TO_WRITE = {
    "windows/bounce": {"Rust", "C"}, "windows/bounce_gpu": {"C"}, "windows/window_demo": {"Rust", "C"},
    "windows/sprite_demo": {"Rust", "C"}, "input/input_demo": {"Rust", "C"}, "input/gamepad_demo": {"Rust", "C"},
    "input/actions_demo": {"Rust", "C"}, "collision/collide_demo": {"Rust", "C"}, "tiles/tilemap_demo": {"Rust", "C"},
    "particles/particles_demo": {"Rust", "C"}, "ui/ui_demo": {"Rust", "C"}, "ui/editor_demo": {"Rust", "C"},
    "ecs/ecs_demo": {"Rust", "C"}, "audio/audio_demo": {"Rust", "C"}, "audio/sound_demo": {"C", "Python"},
    "data/data_demo": {"Rust", "C"},
}


def demos():
    """``{"area/name": {language: file}}`` of every demo."""
    found = {}
    for area in sorted(os.listdir(DEMOS)):
        folder = os.path.join(DEMOS, area)
        if area == "common" or not os.path.isdir(folder):
            continue
        for f in os.listdir(folder):
            name, ext = os.path.splitext(f)
            if ext in LANGUAGES:
                found.setdefault(f"{area}/{name}", {})[LANGUAGES[ext]] = os.path.join(folder, f)
    return found


def test_every_demo_is_in_every_language():
    lacking = {d: set(LANGUAGES.values()) - set(files) for d, files in demos().items()}
    assert len(lacking) >= 20, lacking
    assert {d: missing for d, missing in lacking.items() if missing} == STILL_TO_WRITE


def test_the_list_names_every_demo_and_its_languages():
    text = open(os.path.join(DEMOS, "README.md"), encoding="utf-8").read()
    rows = {m[1]: set(m[2].split(", ")) for m in re.finditer(r"^\| `(\w+/\w+)` \| .* \| ([^|]*) \|$", text, re.M)}
    assert rows == {d: set(files) for d, files in demos().items()}


def test_cargo_runs_every_rust_demo():
    text = open(os.path.join(ROOT, "Cargo.toml"), encoding="utf-8").read()
    listed = dict(re.findall(r'\[\[example\]\]\nname = "(\w+)"\npath = "([^"]+)"', text))
    rust = {d.split("/")[1]: f"demos/{d}.rs" for d, files in demos().items() if "Rust" in files}
    assert listed == rust
