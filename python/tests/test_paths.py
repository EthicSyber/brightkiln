"""Paths given as str, bytes or path-like objects reach the library as the system's bytes: a name that is not UTF-8
(a str holding surrogate escapes, as os.listdir gives it, or bytes) goes through image files, documents, data files
and archives where the file system takes such names (Linux's do; macOS's take UTF-8 only, so there these tests use
UTF-8 names that are not ASCII), and paths the library gives back come out as str that name the same file. Errors
of every module are BrightkilnErrors."""
import os
import pathlib
import sys
import unicodedata

import pytest

import brightkiln
from brightkiln import compress, data, imaging, text
from brightkiln.ecs import WorldTextError

unix = pytest.mark.skipif(sys.platform == "win32", reason="names that are not UTF-8 are a Unix matter")


def _raw_names_work():
    if sys.platform == "win32":  # names are UTF-16 there, and Python refuses bytes that are not UTF-8
        return False
    import tempfile
    with tempfile.TemporaryDirectory() as d:
        try:
            open(os.fsencode(d) + b"/probe-\xe9", "wb").close()
            return True
        except OSError:  # macOS: "Illegal byte sequence"
            return False


RAW = _raw_names_work()


def odd(raw, utf8):
    """`raw` (bytes that are not UTF-8) where the file system takes such a name, else `utf8` encoded."""
    return raw if RAW else utf8.encode("utf-8")


LATIN1 = odd(b"caf\xe9", "café")  # "cafe" with e-acute in Latin-1: not UTF-8


def raster():
    return imaging.Raster.from_bytes(4, 3, imaging.RGB8, bytes((i * 7) % 256 for i in range(36)))


@unix
def test_image_files_by_str_bytes_and_pathlike(tmp_path):
    r = raster()
    name = os.fsdecode(LATIN1 + b".png")  # a str with a surrogate escape
    for path in (str(tmp_path / name), os.fsencode(tmp_path) + b"/" + LATIN1 + b"2.png", tmp_path / "plain.png"):
        imaging.save(path, r)
        assert os.path.isfile(path)
        assert imaging.open(path).raster == r
    # (normalized for HFS+, which stores names decomposed)
    nfc = lambda names: sorted(unicodedata.normalize("NFC", os.fsdecode(n)) for n in names)
    assert nfc(os.listdir(os.fsencode(tmp_path))) == nfc([LATIN1 + b".png", LATIN1 + b"2.png", b"plain.png"])


@unix
def test_documents_data_and_archives(tmp_path):
    doc_path = tmp_path / os.fsdecode(odd(b"\xff layers.bkimage", "ÿ layers.bkimage"))
    doc = imaging.Document.new(5, 4)
    doc.save(doc_path)
    assert imaging.open_document(doc_path).document.size == (5, 4)

    data_path = os.fsencode(tmp_path) + b"/" + odd(b"d\xe9j\xe0.json", "déjà.json")
    data.save({"a": [1, 2]}, data_path)
    assert data.load(data_path) == {"a": [1, 2]}

    zip_path = tmp_path / os.fsdecode(odd(b"\x80.zip", "€.zip"))
    w = compress.ZipWriter()
    w.add("hello.txt", b"kiln")
    w.save(zip_path)
    with compress.ZipReader(zip_path) as z:
        assert z.read("hello.txt") == b"kiln"


@unix
def test_report_paths_come_back_as_the_same_files(tmp_path):
    # Batch documents are JSON, which holds UTF-8 only: a folder input (named in UTF-8) lists files of any name, and
    # an output template cannot name a file after one that is not UTF-8 (the item fails, saying so).
    src_dir = tmp_path / "in"
    src_dir.mkdir()
    src = src_dir / os.fsdecode(LATIN1 + b".png")
    imaging.save(src, raster())
    batch = imaging.Batch([{"resize": {"width": 2}}], output={"folder": {"path": str(tmp_path / "out")}})
    batch.add_input({"folder": {"path": str(src_dir)}})
    imaging.save(src_dir / "plain.png", raster())
    items = {os.fsencode(i.path): i for i in batch.run().items}
    named, good = items[os.fsencode(src)], items[os.fsencode(src_dir / "plain.png")]
    if RAW:
        assert named.status == "failed" and "is not UTF-8" in named.error
    else:
        assert named.status == "done", named.error
    assert good.status == "done", good.error
    assert os.path.isfile(good.outputs[0].path)


def test_refused_paths():
    for bad in ("", b""):
        with pytest.raises(ValueError, match="empty"):
            imaging.save(bad, raster())
    with pytest.raises(ValueError, match="NUL"):
        imaging.save("a\0b.png", raster())
    with pytest.raises(TypeError, match="path-like"):
        data.load(42, format="json")


def test_every_error_is_a_brightkiln_error():
    for cls in (compress.CompressError, data.DataError, text.TextError, WorldTextError, imaging.ImagingError):
        assert issubclass(cls, brightkiln.BrightkilnError), cls
    for cls in (compress.CompressError, data.DataError, text.TextError, WorldTextError):
        assert issubclass(cls, ValueError), cls  # still caught by `except ValueError`
    with pytest.raises(brightkiln.BrightkilnError):
        data.loads_json("{")
    with pytest.raises(ValueError):
        data.loads_json("{")


def test_pathlib_and_bytes_name_the_same_file(tmp_path):
    p = tmp_path / "same.json"
    data.save([1], pathlib.PurePath(p))
    assert data.load(bytes(p)) == [1]


@unix
def test_game_files_with_names_that_are_not_utf8(tmp_path):
    """1c1: themes, tile layers, emitter configs and world files take any path the system can hold."""
    from brightkiln import ecs, particles, tiles, ui

    folder = os.fsencode(tmp_path)
    theme = folder + b"/th" + odd(b"\xe8me", "ème") + b".txt"
    ui.Theme().save(theme)
    assert os.path.exists(theme)
    ui.Theme.load(theme)
    layer = folder + b"/" + LATIN1 + b"-tiles.txt"
    with tiles.TileLayer(3, 2, (16, 16)) as t:
        t.save(layer)
    with tiles.TileLayer.load(os.fsdecode(layer)) as back:  # the same file as a str
        assert back.width == 3
    config = pathlib.Path(os.fsdecode(folder + b"/" + LATIN1 + b"-sparks.txt"))
    particles.EmitterConfig().save(config)
    particles.EmitterConfig.load(config)
    world = folder + b"/" + LATIN1 + b"-world.txt"
    w = ecs.World()
    w.spawn()
    w.save(world)
    w2 = ecs.World()
    assert len(w2.load(world)) == 1


@unix
def test_audio_files_with_names_that_are_not_utf8(tmp_path):
    audio = pytest.importorskip("brightkiln.audio")
    folder = os.fsencode(tmp_path)
    wav = folder + b"/" + LATIN1 + b".wav"
    audio.tone(440, 0.05, sample_rate=8000).save_wav(wav)
    assert os.path.exists(wav)
    assert audio.load(wav).frames > 0
    audio.AudioStream.open(pathlib.Path(os.fsdecode(wav))).close()
    board = folder + b"/" + LATIN1 + b"-board.json"
    mixer = audio.Mixer(8000, 1)
    audio.Soundboard(mixer).save(board)
    audio.Soundboard.load(mixer, board)
    with pytest.raises(ValueError):
        audio.load(b"a\0b")
