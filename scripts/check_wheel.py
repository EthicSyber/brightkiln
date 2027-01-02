#!/usr/bin/env python3
"""Checks an installed brightkiln wheel: run it with the Python the wheel is installed in, which needs pytest and
hypothesis too (not with --smoke).

    python3 scripts/check_wheel.py --version 0.36.1rc1    # what it is, a picture, then python/tests
    python3 scripts/check_wheel.py --version 0.36.1rc1 --smoke    # without the tests

The tests run from a copy in a temporary folder, with the files they read but not the package or its library, so nothing of
the repository can stand in for what the wheel should have brought. Every test runs but those named below, which need the
repository itself: a new one runs unless it is named.
"""
import argparse
import importlib.metadata
import os
import shutil
import subprocess
import sys
import tempfile

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
# Whole files, by what they need.
FILES = {
    "the demos": ["test_demo_files.py", "test_demo_versions.py", "test_demos.py", "test_editor_lab.py", "test_image_editor.py",
                  "test_image_lab.py", "test_page_lab.py", "test_site_lab.py", "test_firing_lab.py", "test_kiln_design.py", "test_text_lab.py", "test_window_demo.py", "test_gpu_screen.py"],
    "the docs and the scripts": ["test_docs.py", "test_report.py", "test_site.py", "test_wheel.py"],
    "Rust programs to compare with": [
        "test_adjust_reference.py", "test_batch_folder_reference.py", "test_batch_reference.py", "test_color_reference.py",
        "test_composite_reference.py", "test_encode_reference.py", "test_imaging_ops_reference.py", "test_imaging_rust.py",
        "test_resample_reference.py"],
}
# Single tests of files that run: the key tables' generators, and Rust programs to compare with.
TESTS = {
    "test_keys.py": ["test_the_generated_key_files_match_the_library", "test_the_rust_key_table_matches_its_generator"],
    "test_audio.py": ["test_synthesis_matches_rust", "test_buffer_editing_matches_rust", "test_wav_bytes_match_rust",
                      "test_mixer_matches_rust", "test_soundboard_matches_rust",
                      "test_a_stream_reads_and_plays_like_the_rust_api"],
}


def smoke(version):
    """The package is the installed one, of this version, whole, and draws."""
    import brightkiln as bk
    import brightkiln.audio
    import brightkiln.gpu
    import brightkiln.imaging
    here, library = os.path.realpath(bk.__file__), os.path.realpath(bk._L._name)
    print(f"{here}\n{library}\n{importlib.metadata.version('brightkiln')} on Python {sys.version.split()[0]}", flush=True)
    assert not here.startswith(os.path.realpath(ROOT) + os.sep), "this is the repository's package, not the wheel's"
    assert os.path.dirname(library) == os.path.dirname(here), "the library is not the wheel's"
    assert importlib.metadata.version("brightkiln") == version, f"not version {version}"
    assert version.startswith(bk.__version__), f"the package says {bk.__version__}"
    assert hasattr(bk._L, "bk_gpu_context_new") and hasattr(bk._L, "bk_display_open"), "no GPU renderer or no windows"
    s = bk.Surface((8, 8))
    s.fill((255, 0, 0))
    assert s.get_at((3, 3))[:3] == (255, 0, 0)


def tests():
    with tempfile.TemporaryDirectory() as there:
        shutil.copytree(os.path.join(ROOT, "python", "tests"), os.path.join(there, "python", "tests"),
                        ignore=shutil.ignore_patterns("__pycache__", *sum(FILES.values(), [])))
        for folder in ("tests/assets", "tests/golden", "assets/fonts", "include"):
            shutil.copytree(os.path.join(ROOT, folder), os.path.join(there, folder))
        out = [f"--deselect=python/tests/{file}::{name}" for file, names in TESTS.items() for name in names]
        return subprocess.run([sys.executable, "-m", "pytest", "python/tests", "-q", "-rsfE", "--durations=10", *out],
                              cwd=there).returncode


def main():
    p = argparse.ArgumentParser(description="Checks an installed brightkiln wheel.")
    p.add_argument("--version", required=True, help="the version it should be")
    p.add_argument("--smoke", action="store_true", help="without the tests")
    a = p.parse_args()
    for name in ("BRIGHTKILN_LIB", "PYTHONPATH"):
        if os.environ.get(name):
            sys.exit(f"check_wheel.py: {name} is set, and would stand in for the wheel")
    smoke(a.version)
    if not a.smoke:
        sys.exit(tests())


if __name__ == "__main__":
    main()
