"""The editor app and its library additions from Python (0.34): `editor.run_script` (screenshots, the
settings folder, errors with their line), `editor.run` without a window, `Document.merge`, `merge_down`,
`merge_visible`, `flatten_layers`, `group_layers`, `ungroup` and `state`, and `Ui.set_tab_closable`."""
import os

import pytest

import brightkiln as bk
from brightkiln import editor, imaging, ui
from brightkiln.imaging import Document, ImagingError, Raster

SCRIPT = """brightkiln editor script 1
size 640 400
command file.new
set dialog.width "40"
set dialog.height "30"
answer 1
command layer.new
screenshot "shot.png"
"""


def test_a_script_runs_and_writes_its_screenshot_and_settings(tmp_path):
    r = editor.run_script(SCRIPT, out=tmp_path / "out", threads=2)
    assert r == editor.ScriptReport(7, 1, False)
    shot = imaging.open(str(tmp_path / "out" / "shot.png"))
    assert shot.raster.size == (640, 400)
    assert os.path.isfile(tmp_path / "out" / "settings" / "layout.txt")
    with pytest.raises(ImagingError, match="line 2"):
        editor.run_script(editor.SCRIPT_HEADER + "\nfly\n", out=tmp_path / "bad")
    with pytest.raises(ValueError):
        editor.run_script(SCRIPT, out=tmp_path, platform="amiga")
    with pytest.raises(TypeError):
        editor.run_script(b"bytes", out=tmp_path)


def test_run_without_a_window_says_so():
    if hasattr(bk._L, "bk_display_open_ex"):
        pytest.skip("this build has window support: run() would open a window and wait")
    with pytest.raises(ImagingError):
        editor.run()


def test_merges_groups_and_the_state():
    doc = Document.new(8, 8)
    doc.history_on()
    a = doc.add_pixels(Raster.new(4, 4), name="a")
    b = doc.add_pixels(Raster.new(4, 4), name="b", x=2, y=2)
    s0 = doc.state
    g = doc.group_layers([b, a], "pair")
    assert doc.state != s0
    assert [layer.name for layer in doc.layers] == ["pair"]
    doc.ungroup(g)
    assert [layer.name for layer in doc.layers] == ["a", "b"]
    m = doc.merge([a, b], "both")
    assert [layer.id for layer in doc.layers] == [m]
    assert doc.history.undo_name == "merge layers"
    doc.undo()
    doc.merge_down(b)
    assert [layer.name for layer in doc.layers] == ["a"]
    doc.undo()
    doc.merge_visible()
    doc.undo()
    doc.flatten_layers()
    assert [layer.name for layer in doc.layers] == ["Background"]
    assert doc.history.undo_name == "flatten"
    doc.undo()
    doc.undo()
    doc.undo()
    assert doc.state == s0
    with pytest.raises(ImagingError):
        doc.merge([], "none")


def test_tabs_are_made_closable():
    u = ui.Ui(320, 240)
    tabs = u.add_tabs(u.root)
    page = u.add_column(tabs)
    assert not u.tab_closable(page)
    u.set_tab_closable(page)
    assert u.tab_closable(page)


def test_scripts_take_the_dialogs_options(tmp_path):
    """0.36 1c2b: `files_root`, `thumbnail_cache`, `utc_offset` and `places` reach C's `BkEditorOptions`."""
    from brightkiln import browse
    root = tmp_path / "root"
    root.mkdir()
    places = [browse.Place("Root", str(root), "bookmark")]
    r = editor.run_script(SCRIPT, out=tmp_path / "out", files_root=root, thumbnail_cache=tmp_path / "thumbs",
                          utc_offset=-3600, places=places)
    assert r.lines == 7
    with pytest.raises(ValueError, match="26 hours"):
        editor.run_script(SCRIPT, out=tmp_path / "o2", utc_offset=26 * 3600 + 1)
    with pytest.raises(ImagingError, match="attic"):
        editor.run_script(SCRIPT, out=tmp_path / "o3", places=[("x", "/x", "attic")])
    with pytest.raises(TypeError):
        editor.run_script(SCRIPT, out=tmp_path / "o4", places="nowhere")
