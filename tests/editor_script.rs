//! The editor app's scripted mode (0.34): `run_script` driving the app from lines of text, with screenshots,
//! file answers and the settings folder in the output folder.

use brightkiln::editor::{run_script, ScriptOptions, SCRIPT_HEADER};
use brightkiln::imaging::doc::{open as open_doc, Content};
use std::path::PathBuf;

fn out(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bk_editor_script_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn opts(out: &std::path::Path) -> ScriptOptions {
    let mut o = ScriptOptions { out: out.to_path_buf(), ..Default::default() };
    o.app.threads = 2;
    o.app.system_places = Some(Vec::new());
    o
}

#[test]
fn a_script_makes_paints_saves_and_quits() {
    let dir = out("full");
    let text = format!(
        "{SCRIPT_HEADER}
# a new 64 x 48 picture
size 900 600
command file.new
set dialog.width \"64\"
set dialog.height \"48\"
answer 1
command layer.new
command tool.brush
press left canvas 10 10
move canvas 30 20
move canvas 50 30
release left canvas 50 30
wait
screenshot \"painted.png\"
click layers.group
command file.save
answer file \"painted.bkimage\"
quit
"
    );
    let r = run_script(&text, &opts(&dir)).unwrap();
    assert_eq!(r.lines, 17);
    assert_eq!(r.screenshots, [dir.join("painted.png")]);
    assert!(r.quit, "{:?}", r.notes);
    let shot = brightkiln::imaging::open(dir.join("painted.png"), &Default::default()).unwrap();
    assert_eq!((shot.raster.width(), shot.raster.height()), (900, 600));
    let f = open_doc(dir.join("painted.bkimage"), &Default::default()).unwrap();
    let d = f.document;
    assert_eq!((d.width(), d.height()), (64, 48));
    // the background and a group holding the painted layer
    let top = d.layers().last().unwrap();
    assert!(matches!(top.content, Content::Group { .. }), "{:?}", top.name);
    let painted = &top.children()[0];
    match &painted.content {
        Content::Pixels { raster, .. } => assert!(raster.width() > 1, "the stroke grew the layer"),
        _ => panic!("a pixel layer"),
    }
    // the settings folder is written
    for f in ["settings.txt", "layout.txt", "browser.txt", "places.txt"] {
        assert!(dir.join("settings").join(f).is_file(), "{f}");
    }
    let s = std::fs::read_to_string(dir.join("settings/settings.txt")).unwrap();
    assert!(s.contains("painted.bkimage"), "a recent file: {s}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn keys_typing_dialogs_and_widget_offsets() {
    let dir = out("keys");
    let text = format!(
        "{SCRIPT_HEADER}
size 1000 700
key primary+n
answer 1
key primary+shift+n
command layer.rename
type \"Sky\"
key return
command filter.gaussian_blur
set dialog.sigma_x.text \"4\"
answer 1
command edit.undo
command adjust.levels
answer 2
press left layers.opacity 5 5
release left layers.opacity 5 5
frames 3
screenshot \"sub/after.png\"
"
    );
    let r = run_script(&text, &opts(&dir)).unwrap();
    assert!(!r.quit);
    assert!(dir.join("sub/after.png").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn errors_name_their_line() {
    let dir = out("errors");
    let cases = [
        ("size 10 10\n", 1, "starts with"),
        (&format!("{SCRIPT_HEADER}\nfly away\n") as &str, 2, "no script word \"fly\""),
        (&format!("{SCRIPT_HEADER}\n\n# note\ncommand no.such\n"), 4, "no command \"no.such\""),
        (&format!("{SCRIPT_HEADER}\nclick nothing.here\n"), 2, "no widget named"),
        (&format!("{SCRIPT_HEADER}\nclick canvas 1 2\n"), 2, "no document is open"),
        (&format!("{SCRIPT_HEADER}\nanswer 1\n"), 2, "no dialog is open"),
        (&format!("{SCRIPT_HEADER}\nanswer file \"x.png\"\n"), 2, "no file dialog is open"),
        (&format!("{SCRIPT_HEADER}\ntype \"open\n"), 2, "not closed"),
        (&format!("{SCRIPT_HEADER}\nkey primary+nothing\n"), 2, "nothing"),
        (&format!("{SCRIPT_HEADER}\npress up canvas 1 1\n"), 2, "no button"),
        (&format!("{SCRIPT_HEADER}\nsize 0 10\n"), 2, "1 to 16384"),
        ("", 0, "starts with"),
    ];
    for (text, line, what) in cases {
        let e = run_script(text, &opts(&dir)).unwrap_err();
        if line > 0 {
            assert!(e.message.starts_with(&format!("line {line}: ")), "{text:?}: {}", e.message);
        }
        assert!(e.message.contains(what), "{text:?}: {}", e.message);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn opened_files_and_export_answers_are_relative_to_their_folders() {
    let dir = out("files");
    let base = dir.join("in");
    std::fs::create_dir_all(&base).unwrap();
    let mut r = brightkiln::imaging::Raster::new(8, 6, brightkiln::imaging::PixelFormat::RGBA8).unwrap();
    r.fill([0.0, 0.5, 1.0, 1.0]);
    let png = brightkiln::imaging::encode(
        &r,
        &Default::default(),
        &brightkiln::imaging::EncodeOptions::for_format(brightkiln::imaging::Format::Png).unwrap(),
    )
    .unwrap();
    std::fs::write(base.join("tile.png"), png).unwrap();
    let text = format!(
        "{SCRIPT_HEADER}
open \"tile.png\"
command image.rotate_cw
command file.export
answer file \"turned.png\"
command file.save_as
answer file \"turned.webp\"
"
    );
    let mut o = opts(&dir.join("out"));
    o.base = base.clone();
    let e = run_script(&text, &o).unwrap_err();
    assert!(e.message.contains("line 7") && e.message.contains(".webp"), "{}", e.message);
    let turned = brightkiln::imaging::open(dir.join("out/turned.png"), &Default::default()).unwrap();
    assert_eq!((turned.raster.width(), turned.raster.height()), (6, 8));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The text tool (0.35 6a): a click asks for point text, a drag for area text, each answered in the Text dialog.
#[test]
fn the_text_tool_asks_with_the_text_dialog() {
    use brightkiln::imaging::doc::TextFrame;
    let dir = out("text");
    let text = format!(
        "{SCRIPT_HEADER}
size 900 600
command file.new
set dialog.width \"160\"
set dialog.height \"80\"
answer 1
command tool.text
press left canvas 5 5
move canvas 40 30
release left canvas 100 40
set dialog.text \"An area of text that wraps\"
answer 1
press left canvas 130 70
release left canvas 130 70
set dialog.text \"Hello, kiln\"
answer 1
command file.save
answer file \"text.bkimage\"
"
    );
    let r = run_script(&text, &opts(&dir)).unwrap();
    assert!(!r.notes.iter().any(|n| n.contains("Text dialog")), "{:?}", r.notes);
    let f = open_doc(dir.join("text.bkimage"), &Default::default()).unwrap();
    let texts: Vec<_> = f
        .document
        .ids()
        .into_iter()
        .filter_map(|id| match &f.document.layer(id).unwrap().content {
            Content::Text(t) => Some(t.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(texts.len(), 2);
    assert_eq!(texts[0].text.text(), "An area of text that wraps");
    assert!(matches!(texts[0].frame, TextFrame::Area { .. }), "{:?}", texts[0].frame);
    assert_eq!(texts[1].text.text(), "Hello, kiln");
    assert_eq!(texts[1].frame, TextFrame::Point);
    let _ = std::fs::remove_dir_all(&dir);
}
