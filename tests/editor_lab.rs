//! The editor_lab demo (`demos/editor/editor_lab.rs`) runs end to end in a temporary folder, and gives the same files
//! with one thread and with all of them (its document's files too, 1b1, OpenRaster, 1b2b, the history, 2a1, its script, 2a2, selections, 2b, painting, 2c1 and 2c2, geometry, 2d1, layer transforms, 2d2, text layers, 2d3, filters, 2e, the canvas view, 3a, the editor's UI, 3b, colour, 4a4, and the image browser, 4b3b). `python/tests/test_editor_lab.py` checks that the Python and C demos write
//! these same files.

#[allow(dead_code)] // the example's `main` and usage text are not called from here
#[path = "../demos/editor/editor_lab.rs"]
mod editor_lab;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A temporary folder of its own, removed when dropped.
struct Tmp(PathBuf);

impl Tmp {
    fn new(what: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("bk_editor_lab_{what}_{}_{n}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Every file under `root`, by its path relative to it (with `/`).
fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(root, &p, out);
            } else {
                let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                out.insert(rel, fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn the_demo_runs_and_the_thread_count_changes_nothing() {
    let (a, b) = (Tmp::new("one"), Tmp::new("all"));
    let lines = editor_lab::run(&a.0, 1).unwrap();
    assert_eq!(lines[0], "canvas 320x200, 8-bit, 7 layers");
    assert!(lines.contains(&"3 pixels \"stripes\" multiply 0.500 clipped".to_string()), "{lines:?}");
    assert!(lines.contains(&"  5 pixels \"far hill\" normal 1.000 masked".to_string()), "{lines:?}");
    assert!(lines.contains(&"hiding warm changed 2 tiles".to_string()));
    // the history (2a1)
    let k = lines.iter().position(|l| l.starts_with("history: 5 steps")).unwrap();
    assert_eq!(
        lines[k..k + 11],
        [
            "history: 5 steps, 282338 bytes",
            "  brush: 204864 bytes",
            "  move sun: 64 bytes",
            "  opacity: 213 bytes",
            "  hide warm: 68 bytes",
            "  remove near hill: 77129 bytes",
            "undo \"remove near hill\": 2 tiles changed",
            "undo \"hide warm\": 2 tiles changed",
            "redo \"hide warm\": 2 tiles changed",
            "renderer: 8 tiles drawn",
            "history: 4 to undo, 1 to redo",
        ]
    );
    // the session as a script (2a2)
    assert!(lines[k + 11].starts_with("session.json: ") && lines[k + 11].ends_with(" bytes, 10 entries"), "{lines:?}");
    assert_eq!(lines[k + 12..k + 14], ["played back: the same document", "hiding warm changed 2 tiles"]);
    let played = fs::read(a.0.join("history/played.png")).unwrap();
    assert_eq!(played, fs::read(a.0.join("history/redone.png")).unwrap());
    let undone = brightkiln::imaging::open(a.0.join("history/undone.png"), &Default::default()).unwrap().raster;
    let edited = brightkiln::imaging::open(a.0.join("history/edited.png"), &Default::default()).unwrap().raster;
    assert_eq!(undone.width(), 320);
    assert_ne!(undone.to_bytes(), edited.to_bytes());
    assert!(lines.contains(&"renderer: 4 tiles drawn, 2 kept".to_string()));
    editor_lab::run(&b.0, 0).unwrap();
    let (ta, tb) = (tree(&a.0), tree(&b.0));
    assert_eq!(
        ta.keys().collect::<Vec<_>>(),
        [
            "archive/copy.zip",
            "archive/lab.zip",
            "browser/cache/08c554b3a2b77968a57f8458b1df3eed.png",
            "browser/cache/9adba80e1c57ab3f17cb3c7e8482f550.png",
            "browser/cache/ec47a27b92511486310a85abdcee6c5a.png",
            "browser/cache/f2f5d05ae94ee92123fca8efb41c5a2d.png",
            "browser/pictures/a.png",
            "browser/pictures/b.png",
            "browser/pictures/c.png",
            "browser/pictures/d.png",
            "color/display_srgb.png",
            "color/export_srgb.png",
            "color/gamma18.icc",
            "color/linear.bkimage",
            "color/linear.png",
            "color/p3.png",
            "document/deep.png",
            "document/flat.png",
            "document/part.png",
            "document/plain.png",
            "document/summary.txt",
            "files/layers/01-sky.png",
            "files/layers/02-sun.png",
            "files/layers/03-stripes.png",
            "files/layers/04-far hill.png",
            "files/layers/05-near hill.png",
            "files/preview.png",
            "files/scene.bkimage",
            "files/scene.jpg",
            "filters/filtered.png",
            "filters/preview.png",
            "filters/session.json",
            "geometry/redone.png",
            "geometry/session.json",
            "geometry/turned.png",
            "guides/final.png",
            "guides/guides.bkimage",
            "guides/guides.psd",
            "history/edited.png",
            "history/played.png",
            "history/redone.png",
            "history/session.json",
            "history/undone.png",
            "openraster/flat.png",
            "openraster/scene.ora",
            "painting/painted.png",
            "painting/session.json",
            "psd/composite.png",
            "psd/scene.psd",
            "selection/masked.png",
            "selection/selection.png",
            "selection/session.json",
            "text/session.json",
            "text/text.bkimage",
            "text/text.png",
            "tools/final.png",
            "tools/gradient_open.png",
            "tools/turned.png",
            "transforms/redone.png",
            "transforms/session.json",
            "transforms/transformed.png",
            "ui/context.png",
            "ui/dialog.png",
            "ui/file_menu.png",
            "ui/message.png",
            "ui/picker.png",
            "ui/shortcuts.txt",
            "ui/thumbs.png",
            "ui/thumbs_end.png",
            "ui/view_menu.png",
            "view/ants_0.png",
            "view/ants_3.png",
            "view/changed.png",
            "view/level_2.png",
            "view/overlays.png",
            "view/retina_200.png",
            "view/zoom_100.png",
            "view/zoom_200.png",
            "view/zoom_33.png",
            "view/zoom_50.png",
            "view/zoom_800.png",
        ]
    );
    // the lines up to the archive's, then OpenRaster's (1b2b)
    let n = lines.iter().position(|l| l.starts_with("copy.zip: ")).unwrap() + 1;
    assert!(lines[n - 8].starts_with("scene.bkimage: ") && lines[n - 8].ends_with(" bytes, read back equal"));
    assert_eq!(
        lines[n - 7..n - 4],
        ["preview: 256x160", "imported flat.png: 1 layer \"Background\", 320x200, 8-bit", "layers: 5 files"]
    );
    assert!(lines[n - 4].starts_with("lab.zip: 10 entries, "), "{lines:?}");
    assert_eq!(lines[n - 3..n - 1], ["read back: 8 files match", "safe paths: 10 of 10"]);
    assert!(lines[n - 1].starts_with("copy.zip: 9 entries, "), "{lines:?}");
    assert_eq!(
        lines[n..n + 24],
        [
            lines[n].clone(),
            "  layer \"sun\": a clipping base: it and the layers clipped to it were merged into one layer".into(),
            "  layer \"warm\": a hidden adjustment layer: left out".into(),
            "  layer \"far hill\": its mask was multiplied into its pixels".into(),
            "reopened: OpenRaster, 5 layers, 16-bit, 0 warnings".into(),
            "  1 pixels \"sky\" normal 1.000".into(),
            "  2 pixels \"sun\" screen 1.000".into(),
            "  5 group \"hills\" normal 0.875".into(),
            "    3 pixels \"far hill\" normal 1.000".into(),
            "    4 pixels \"near hill\" normal 1.000".into(),
            "flattened: the same pixels".into(),
            lines[n + 11].clone(),
            "  layer \"warm\": a hidden adjustment layer: left out".into(),
            "  layer \"stripes\": opacity 0.5 rounded to 128/255".into(),
            "  layer \"hills\": opacity 0.875 rounded to 223/255".into(),
            "reopened: PSD, 6 layers, 16-bit, 0 warnings".into(),
            "  1 pixels \"sky\" normal 1.000".into(),
            "  2 pixels \"sun\" screen 1.000".into(),
            "  3 pixels \"stripes\" multiply 0.502 clipped".into(),
            "  6 group \"hills\" normal 0.875".into(),
            "    4 pixels \"far hill\" normal 1.000 masked".into(),
            "    5 pixels \"near hill\" normal 1.000".into(),
            "flattened: different pixels".into(),
            "composite: PSD, 320x200, 0 warnings".into(),
        ]
    );
    assert!(lines[n + 11].starts_with("scene.psd: ") && lines[n + 11].ends_with(" bytes, 3 warnings"));
    assert!(lines[n].starts_with("scene.ora: ") && lines[n].ends_with(" bytes, 3 warnings"), "{lines:?}");
    // the selections (2b)
    assert_eq!(
        lines[n + 24..n + 34],
        [
            "ellipse: 11192 pixels selected, 2803712 in all",
            "add rectangle: 14228 pixels selected, 3583636 in all",
            "subtract lasso: 10960 pixels selected, 2710887 in all",
            "add wand: 12985 pixels selected, 3229721 in all",
            "grow 4: 16230 pixels selected, 4063994 in all",
            "feather 3: 19318 pixels selected, 4063939 in all",
            "selecting changed 0 tiles",
            "warm masked by the selection: 2 tiles changed",
            "steps: select ellipse, select rectangle, lasso, magic wand, grow selection, feather selection, \
             selection to mask",
            "undone twice, redone once: 19318 pixels selected",
        ]
    );
    assert!(lines[n + 34].starts_with("session.json: ") && lines[n + 34].ends_with(" bytes, 10 entries"));
    assert_eq!(lines[n + 35], "played back: the same document");
    // painting (2c1, 2c2)
    assert_eq!(
        lines[n + 36..n + 48],
        [
            "brush: 2 tiles, the layer now 512x512 at -192,-224",
            "eraser, 2 points: 1 tiles",
            "eraser, 3 points: 1 tiles",
            "eraser, 2 points: 2 tiles",
            "clone: 1 tiles",
            "mask: 2 tiles",
            "picked at 230,70: 236 195 164 255",
            "tip: 2 tiles",
            "fill: 1 tiles",
            "gradient: 2 tiles",
            "shapes: 2 tiles",
            "steps: select ellipse, add layer, brush, eraser, clone stamp, brush, brush, fill, gradient, rectangle, \
             ellipse, polygon, line",
        ]
    );
    assert!(lines[n + 48].starts_with("session.json: ") && lines[n + 48].ends_with(" bytes, 13 entries, with hashes"));
    assert_eq!(lines[n + 49], "played back: the same document");
    // geometry (2d1)
    assert_eq!(
        lines[n + 50..n + 60],
        [
            "selection bounds: 160x121 at 60,20",
            "crop with a margin: 340x212, 64064 bytes kept",
            "crop to the selection: 160x121, 602103 bytes kept",
            "canvas size: 200x141, 19424 bytes kept",
            "rotate 90: 141x200, 64 bytes kept",
            "flip horizontal: 141x200, 64 bytes kept",
            "rotate 15: 189x230, 137135 bytes kept",
            "image size: 150x160, 275357 bytes kept",
            "steps: select ellipse, crop, crop, canvas size, rotate canvas 90, flip canvas horizontal, rotate canvas, \
             image size",
            "undone three times, redone once: 141x200",
        ]
    );
    assert!(lines[n + 60].starts_with("session.json: ") && lines[n + 60].ends_with(" bytes, 12 entries"));
    assert_eq!(lines[n + 61], "played back: the same document");
    // layer transforms (2d2)
    assert_eq!(
        lines[n + 62..n + 77],
        [
            "move the sun: shows 94x94 at 161,56",
            "move the stripes with it: shows 96x96 at 160,55",
            "turn the stripes: shows 96x96 at 160,55",
            "flip the hills: shows 320x60 at 0,140",
            "move the far hill's mask: shows 319x60 at 41,140",
            "tilt the sky: shows 336x224 at 0,-8",
            "near hill in perspective: shows 320x55 at 0,145",
            "move a part of the sky: selection 80x50 at 50,30",
            "squeeze it: selection 82x52 at 49,29",
            "move the selection: selection 82x52 at 39,34",
            "scale the selection: selection 123x78 at 58,51",
            "steps: move, move, rotate layer 90, flip layer horizontal, move, free transform, free transform, select \
             rectangle, move selection contents, transform selection contents, move selection, transform selection",
            "kept: 64, 64, 64, 64, 64, 256323, 77129, 64, 293536, 293536, 64064, 64064",
            "undone three times, redone once: 10 to undo",
            lines[n + 76].as_str(),
        ]
    );
    assert!(lines[n + 76].starts_with("session.json: ") && lines[n + 76].ends_with(" bytes, 16 entries"));
    assert_eq!(lines[n + 77], "played back: the same document");
    // text layers (2d3)
    assert_eq!(
        lines[n + 78..n + 88],
        [
            "add a title: shows 120x54 at 100,16",
            "add a note, skewed: shows 78x15 at 221,158",
            "edit the title: 2 lines, 24 carets",
            "move the note: shows 78x15 at 215,162",
            "flip the title: shows 155x68 at 83,20",
            "turn the canvas: 200x320, 47516 bytes kept",
            "rasterize the note: pixels",
            "steps: add text, add text, edit text, move, flip layer horizontal, rotate canvas 90, rasterize",
            "undone twice, redone once: 6 to undo",
            "text.bkimage: version 5, reads back as the same document",
        ]
    );
    assert!(lines[n + 88].starts_with("session.json: ") && lines[n + 88].ends_with(" bytes, 10 entries"));
    assert_eq!(lines[n + 89], "played back: the same document");
    // filters (2e)
    assert_eq!(
        lines[n + 90..n + 100],
        [
            "select a soft ellipse: selection 256x156 at 32,22",
            "blur the sky: 2 tiles",
            "smooth the far hill's mask: 2 tiles",
            "sharpen and brighten the sun: 2 tiles",
            "preview the near hill's median, then a blur instead",
            "preview: done, 2 of 2 tiles",
            "apply the preview: 2 tiles",
            "steps: select ellipse, feather selection, gaussian blur, median, filter, gaussian blur",
            "undone twice, redone once: 5 to undo",
            "session.json: 1591 bytes, 9 entries",
        ]
    );
    assert_eq!(lines[n + 100], "played back: the same document");
    // the canvas view (3a)
    assert_eq!(
        lines[n + 101..n + 111],
        [
            "view: fitted at 0.7500, origin 0 5",
            "view: zoom 0.3333, origin 33 24",
            "view: zoom 0.5000, origin 20 16",
            "view: zoom 1.0000, origin -20 -8",
            "view: zoom 2.0000, origin -100 -56",
            "view: zoom 8.0000, origin -580 -344",
            "view: the centre shows canvas pixel 87 53",
            "view: scale 2, 480x320 pixels",
            "view: hiding the stripes redrew 1 of 12 chunks",
            "pyramid: 10 levels, level 2 is 80x50",
        ]
    );
    // the editor's UI (3b)
    assert_eq!(
        lines[n + 111..n + 129],
        [
            "ui: 10 commands, 5 menus",
            "ui: opened &View (widget 15)",
            "ui: opened &Zoom (widget 18)",
            "ui: closed &Zoom (widget 18)",
            "ui: closed &View (widget 15)",
            "ui: command view.actual (widget 20)",
            "ui: command view.grid (widget 1)",
            "ui: command tool.brush (widget 4)",
            "ui: opened Canvas (widget 21)",
            "ui: closed Canvas (widget 21)",
            "ui: command view.grid (widget 23)",
            "ui: opened &File (widget 5)",
            "ui: opened &Recent (widget 9)",
            "ui: closed &Recent (widget 9)",
            "ui: closed &File (widget 5)",
            "ui: grid false, actual size true, fit false",
            "ui: save is now F2",
            "ui: refused at line 2: f2 collides with f2 of file.save in that scope",
        ]
    );
    // the editor's dialogs (3b2)
    assert_eq!(
        lines[n + 129..n + 148],
        [
            "dialogs: properties 5 (body 6), 0 dialogs open",
            "dialogs: focus on 9 inside 5",
            "dialogs: changed (widget 9)",
            "dialogs: changed (widget 10)",
            "dialogs: changed (widget 12)",
            "dialogs: changed (widget 12)",
            "dialogs: changed (widget 12)",
            "dialogs: clicked (widget 13)",
            "dialogs: dialog_response 1 (widget 5)",
            "dialogs: 2 open, focus on 20",
            "dialogs: clicked (widget 20)",
            "dialogs: dialog_closed 3 (widget 15)",
            "dialogs: question gone true",
            "dialogs: dialog_closed 3 (widget 5)",
            "dialogs: dialog_closed 1 (widget 23)",
            "dialogs: message 23 closed, focus back on 4, 0 open",
            "dialogs: Name: Morning sun",
            "dialogs: Visible: false",
            "dialogs: Opacity: 85.0",
        ]
    );
    // the editor's colours (3b2b)
    assert_eq!(
        lines[n + 148..n + 158],
        [
            "colours: changed (widget 37)",
            "colours: changed (widget 37)",
            "colours: clicked (widget 65)",
            "colours: dialog_closed 1 (widget 34)",
            "colours: fill 12336 37008 49344 65535 at 16 bits",
            "colours: as floats 0.188235 0.564706 0.752941 1.000000",
            "colours: recent #30309090c0c0",
            "colours: square 127 110 63 255",
            "colours: preset 40 110 210 200 (#286ed2c8)",
            "colours: 2 changes, 9 images owned",
        ]
    );
    // the editor's browser grid (3b3)
    assert_eq!(
        lines[n + 158..n + 169],
        [
            "thumbs: grid 2, 4 columns, 12 asked for, 0 to 11",
            "thumbs: the even ones given: 6 copies, 59136 bytes",
            "thumbs: the first copy 48x36 (image 0x80000000)",
            "thumbs: right, right, down: cursor 5, selection [5]",
            "thumbs: shift+down: cursor 9, selection [5 6 7 8 9]",
            "thumbs: right press on 6 (open menus: 1): cursor 6, selection [5 6 7 8 9]",
            "thumbs: budget 0: 12 copies, 117244 bytes",
            "thumbs: end: asked for 28 29 30 31 32 33 34 35 36 37 38 39",
            "thumbs: end given: 12 copies, 136748 bytes",
            "thumbs: end: cursor 39, selection [39]",
            "thumbs: 5 selection changes, 12 images owned",
        ]
    );
    // the tool controller (3c3, 3c4)
    assert_eq!(
        lines[n + 169..n + 183],
        [
            "tools: view at 1.0000, 4 options",
            "tools: marquee 40 30 80 60: step select rectangle",
            "tools: move: step move selected, step deselect",
            "tools: free transform: step free transform",
            "tools: brush 82 points, pressure 0.051 to 0.866: step brush",
            "tools: eraser end (eraser): step eraser",
            "tools: fill: step fill",
            "tools: gradient: step gradient",
            "tools: eyedropper: picked 149 132 175 255",
            "tools: text: text wanted for 0 at 20.00 20.00 (\"\"), step add text, layer 8",
            "tools: crop to 304x188: step crop",
            "tools: turned 30.0, mirrored, 1 overlay shapes",
            "tools: 10 steps: select rectangle, move selected, deselect, free transform, brush, eraser, fill, gradient, \
             add text, crop",
            "tools: played back: the same document",
        ]
    );
    // colour management (4a4)
    assert_eq!(
        lines[n + 183..],
        [
            "color: working profile sRGB",
            "color: converted to Display P3, pixel 308 164 is [73, 131, 52, 255]",
            "color: in linear light, pixel 308 164 is [104, 133, 54, 255]",
            "color: linear.bkimage is version 3",
            "color: P3 234 51 35 shows as [255, 0, 0, 255] on an sRGB display",
            "color: export_srgb.png embeds \"sRGB\"",
            "color: gamma18.icc, version 4.4, mntr RGB, 552 bytes",
            // the image browser (4b3b): its disk cache's names are the MD5 of paths relative to its folder, the same
            // on every machine
            "browser: by name: old/, a.png, b.png, c.png, d.png",
            "browser: by size: old/, c.png, b.png, a.png, d.png (858, 969, 1624, 4023 bytes)",
            "browser: by dimensions: old/, b.png, a.png, d.png, c.png (48x48, 96x64, 80x100, 160x90)",
            "browser: thumbnails, first pass: a.png decoded, b.png decoded, c.png decoded, d.png decoded",
            "browser: thumbnails, second pass: a.png disk, b.png disk, c.png disk, d.png disk",
            "browser: cache: 4 files",
            "browser:   08c554b3a2b77968a57f8458b1df3eed.png pictures/a.png 128",
            "browser:   9adba80e1c57ab3f17cb3c7e8482f550.png pictures/c.png 128",
            "browser:   ec47a27b92511486310a85abdcee6c5a.png pictures/d.png 128",
            "browser:   f2f5d05ae94ee92123fca8efb41c5a2d.png pictures/b.png 128",
            "browser: save dialog offers \"Untitled.png\"",
            "browser: \"b.png\" exists: asked to replace it",
            "browser: saved pictures/b.png as {\"image\": {\"format\": {\"png\": {}}}}",
            // guides, rulers, snapping and numbers (5a1)
            "guides: v 160.00, h 100.50, v 40.25",
            "guides: read back from .bkimage: v 160.00, h 100.50, v 40.25",
            "guides: read back from PSD: v 160.00, h 100.50, v 40.25 (1 warnings)",
            "guides: after a crop at 10 20: v 150.00, h 80.50, v 30.25",
            "rulers: top in pixels, 27 marks: 0@20.0 100@145.0 200@270.0",
            "rulers: left in millimeters, 13 marks: 0@30.0 20@100.9 40@171.7",
            "tools: ruler: v 160.00, h 100.50, v 40.25, v 160.00: step add guide",
            "tools: move snapped: the sun's left edge from 201 to 160: step move",
            "numbers: centre 207.00 78.00, 94.00 x 94.00, 0.00 degrees",
            "numbers: now 217.00 78.00, 141.00 x -94.00, 30.00 degrees, a rectangle: true",
            "tools: free transform: step free transform",
            "tools: sampled: sampled 149 129 162 255",
            "crop: drawn 180 x 120 at 110.0 80.0",
            "tools: crop: 240 x 160, guides v 120.00, h 80.50, v 0.25, v 120.00: step crop",
            "guides: 5 steps: guides, add guide, move, free transform, crop",
        ]
    );
    let sel = brightkiln::imaging::open(a.0.join("selection/selection.png"), &Default::default()).unwrap().raster;
    assert_eq!((sel.width(), sel.height(), sel.format()), (320, 200, brightkiln::imaging::PixelFormat::GREY8));
    assert!(ta == tb, "the files differ between one thread and all");
    // the files are what the library gives
    let doc = editor_lab::build().unwrap();
    let flat = brightkiln::imaging::open(a.0.join("document/flat.png"), &Default::default()).unwrap().raster;
    let want = doc.flatten(&Default::default()).unwrap();
    assert_eq!(flat.convert(want.format(), &Default::default()).unwrap().to_bytes(), want.to_bytes());
    // the archive holds the files, and its copy the same data with one name changed (1b2a)
    use brightkiln::compress::zip::{ZipLimits, ZipReader};
    let lab = &ta["archive/lab.zip"];
    let mut r = ZipReader::from_bytes(lab, &ZipLimits::default()).unwrap();
    assert_eq!(r.read_name("files/scene.bkimage").unwrap(), ta["files/scene.bkimage"]);
    assert_eq!(r.read_name("files/layers/04-far hill.png").unwrap(), ta["files/layers/04-far hill.png"]);
    let mut c = ZipReader::from_bytes(&ta["archive/copy.zip"], &ZipLimits::default()).unwrap();
    assert_eq!(c.entries()[8].name, "notes/uber.txt");
    assert_eq!(c.read(8).unwrap(), r.read_name("notes/über.txt").unwrap());
}
