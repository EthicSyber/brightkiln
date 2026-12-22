//! The editor app's core (0.34): documents in tabs, the file commands and their questions, recent files, the
//! settings folder, and the canvas's input reaching the tools.

use brightkiln::actions::Mods;
use brightkiln::editor::{App, AppOptions, AppSettings, DocId};

const MAX_RECENT: usize = 10;
use brightkiln::imaging::browse::BrowserState;
use brightkiln::imaging::doc::{Document, Layer, RulerUnits, SaveFormat};
use brightkiln::imaging::{Depth, EncodeOptions, Format, PixelFormat, Raster};
use brightkiln::keys::{BK_K_ESCAPE, BK_K_N, BK_K_RETURN, BK_K_Z};
use brightkiln::ui::{DockSide, DockTarget, Platform, UiEventKind};
use std::path::{Path, PathBuf};

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bk_editor_app_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::canonicalize(&d).unwrap()
}

fn options(settings: Option<PathBuf>) -> AppOptions {
    AppOptions {
        width: 900,
        height: 640,
        platform: Platform::Other,
        settings,
        threads: 2,
        system_places: Some(Vec::new()),
        ..Default::default()
    }
}

fn app() -> App {
    let mut a = App::new(options(None)).unwrap();
    a.frame(0.0);
    a
}

/// A settings folder whose browser state starts the dialogs in `folder`.
fn settings_in(folder: &Path) -> PathBuf {
    let s = folder.join("settings");
    std::fs::create_dir_all(&s).unwrap();
    let b = BrowserState { folder: Some(folder.to_path_buf()), ..Default::default() };
    std::fs::write(s.join("browser.txt"), b.to_text().unwrap()).unwrap();
    s
}

fn png(path: &Path, r: &Raster) {
    let o = EncodeOptions::for_format(Format::Png).unwrap();
    std::fs::write(path, brightkiln::imaging::encode(r, &Default::default(), &o).unwrap()).unwrap();
}

fn doc(w: u32, h: u32) -> Document {
    let mut d = Document::new(w, h, Depth::U8).unwrap();
    let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
    r.fill([1.0, 1.0, 1.0, 1.0]);
    d.push(Layer::pixels("Background", r)).unwrap();
    d
}

/// Changes a document so it is unsaved.
fn touch(a: &mut App, id: DocId) {
    let r = Raster::new(2, 2, PixelFormat::RGBA8).unwrap();
    a.history_mut(id).unwrap().push(Layer::pixels("dot", r)).unwrap();
}

fn frames(a: &mut App, n: usize) {
    for i in 0..n {
        a.frame(i as f64 * 0.02);
    }
}

fn key(a: &mut App, k: i32, mods: Mods) {
    a.key(k, true, false, mods);
    a.key(k, false, false, mods);
}

/// The open message dialogs' texts, closing them.
fn messages(a: &mut App) -> Vec<String> {
    let mut out = Vec::new();
    for d in a.ui().dialogs() {
        let body = a.ui().dialog_body(d).unwrap();
        let mut t = vec![a.ui().text(d).unwrap_or("").to_string()];
        for &c in a.ui().children(body).unwrap_or(&[]) {
            if let Some(s) = a.ui().text(c) {
                t.push(s.to_string());
            }
        }
        out.push(t.join(" | "));
    }
    for d in a.ui().dialogs() {
        a.ui_mut().close_dialog(d, 1).unwrap();
    }
    a.frame(9.0);
    out
}

#[test]
fn starts_with_its_parts_and_no_document() {
    let mut a = app();
    let p = a.parts();
    let layout = a.ui().dock_layout_text(p.dock).unwrap();
    assert!(layout.contains("*tools") && layout.contains("*documents"), "{layout}");
    assert!(a.documents().is_empty() && a.active().is_none());
    let ui = a.ui();
    for n in ["file.new", "file.open", "file.save", "file.export", "app.quit", "edit.undo", "tool.brush"] {
        assert!(ui.command(n).is_some(), "{n}");
    }
    assert!(ui.command_enabled(ui.command("file.open").unwrap()).unwrap());
    assert!(!ui.command_enabled(ui.command("file.save").unwrap()).unwrap());
    assert!(!ui.command_enabled(ui.command("tool.brush").unwrap()).unwrap());
    assert!(a.take_notes().is_empty()); // no settings folder: nothing to warn of
    let shot = a.screenshot();
    assert_eq!((shot.width(), shot.height()), (900, 640));
}

#[test]
fn documents_are_tabs_with_their_own_view_history_and_tools() {
    let mut a = app();
    let one = a.add_document(doc(64, 48), "one").unwrap();
    let two = a.add_document(doc(32, 32), "two").unwrap();
    frames(&mut a, 2);
    assert_eq!(a.documents(), vec![one, two]);
    assert_eq!(a.active(), Some(two));
    let (panel, viewport) = a.document_widgets(two).unwrap();
    assert_eq!(a.ui().dock_panel_name(panel), Some("doc.2"));
    assert!(a.ui().tab_closable(panel));
    assert_eq!(a.ui().focused(), Some(viewport));
    // the view fitted: the canvas shows white in the viewport's middle
    let shot = a.screenshot();
    if std::env::var("BK_SHOT").is_ok() {
        let r = Raster::from_surface(&shot).unwrap();
        png(Path::new("/tmp/editor_shot.png"), &r);
    }
    let r = a.ui().rect(viewport).unwrap();
    let (x, y) = a.view(two).unwrap().to_screen(16.5, 16.5);
    let px = shot.get(r.x + x as i32, r.y + y as i32).unwrap();
    assert_eq!((px.r, px.g, px.b), (255, 255, 255));
    assert!(a.view(two).unwrap().zoom() > 1.0);
    // next and previous, and a tab chosen by a click
    a.run_command("window.next").unwrap();
    assert_eq!(a.active(), Some(one));
    a.run_command("window.previous").unwrap();
    assert_eq!(a.active(), Some(two));
    let (p1, _) = a.document_widgets(one).unwrap();
    let h = a.ui().tab_rect(p1).unwrap();
    a.pointer_button(1, true, h.x + 4, h.y + h.h / 2);
    a.pointer_button(1, false, h.x + 4, h.y + h.h / 2);
    a.frame(1.0);
    assert_eq!(a.active(), Some(one));
    // the tools' choices go with the active document
    a.run_command("tool.eraser").unwrap();
    a.set_active(two);
    assert_eq!(a.tools(two).unwrap().tool().name(), "eraser");
}

#[test]
fn unsaved_documents_show_a_mark_and_ask_before_closing() {
    let mut a = app();
    let id = a.add_document(doc(16, 16), "sketch").unwrap();
    a.frame(0.0);
    assert!(!a.is_modified(id));
    touch(&mut a, id);
    a.frame(0.1);
    assert!(a.is_modified(id));
    let (panel, _) = a.document_widgets(id).unwrap();
    assert_eq!(a.ui().tab_title(panel), Some("sketch *"));
    // undo puts the saved state back
    a.run_command("edit.undo").unwrap();
    a.frame(0.2);
    assert!(!a.is_modified(id));
    assert_eq!(a.ui().tab_title(panel), Some("sketch"));
    a.run_command("edit.redo").unwrap();
    a.frame(0.3);

    // Cancel keeps it
    a.run_command("file.close").unwrap();
    let (q, about) = a.question().expect("asked");
    assert_eq!(about, id);
    a.ui_mut().close_dialog(q, 3).unwrap();
    a.frame(0.4);
    assert!(a.question().is_none() && a.documents() == vec![id]);
    assert!(!a.ui().contains(q));
    // Escape is Cancel too
    a.run_command("file.close").unwrap();
    key(&mut a, BK_K_ESCAPE, Mods::NONE);
    a.frame(0.5);
    assert_eq!(a.documents(), vec![id]);
    // the tab's close mark asks the same; Don't Save closes it
    a.frame(0.6);
    let mark = a.ui().tab_close_rect(panel).unwrap();
    a.pointer_moved(mark.x + mark.w / 2, mark.y + mark.h / 2);
    a.pointer_button(1, true, mark.x + mark.w / 2, mark.y + mark.h / 2);
    a.pointer_button(1, false, mark.x + mark.w / 2, mark.y + mark.h / 2);
    a.frame(0.7);
    let (q, _) = a.question().expect("asked by the close mark");
    a.ui_mut().close_dialog(q, 2).unwrap();
    a.frame(0.8);
    assert!(a.documents().is_empty());
    assert!(!a.ui().contains(panel));
}

#[test]
fn saving_writes_the_file_and_clears_the_mark() {
    let dir = temp("save");
    let mut a = App::new(options(Some(settings_in(&dir)))).unwrap();
    a.take_notes();
    let id = a.add_document(doc(20, 10), "picture").unwrap();
    touch(&mut a, id);
    a.frame(0.0);
    // Save with no file asks where (Save As), offering the name as a .bkimage in the folder
    a.run_command("file.save").unwrap();
    a.frame(0.1);
    let save = a.file_dialogs()[1].parts();
    assert!(a.ui().is_dialog_open(save.dialog));
    assert_eq!(a.ui().text(save.name.unwrap()), Some("picture.bkimage"));
    key(&mut a, BK_K_RETURN, Mods::NONE);
    frames(&mut a, 2);
    let file = dir.join("picture.bkimage");
    assert!(file.is_file(), "{:?}", messages(&mut a));
    assert_eq!(a.path(id), Some(file.as_path()));
    assert!(!a.is_modified(id));
    assert_eq!(a.title(id).as_deref(), Some("picture.bkimage"));
    assert_eq!(a.recent_files(), std::slice::from_ref(&file));
    // a change, then Save writes straight to the file
    touch(&mut a, id);
    assert!(a.save(id));
    assert!(!a.is_modified(id));
    let back = brightkiln::imaging::doc::open(&file, &Default::default()).unwrap();
    assert_eq!(back.document.layers().len(), 3);
    // saved as OpenRaster with a warning: written, the warning shown
    let ora = dir.join("picture.ora");
    assert!(a.save_to(id, &ora, &SaveFormat::OpenRaster(Default::default())));
    assert_eq!(a.path(id), Some(ora.as_path()));
    // an export leaves the document's file alone
    let png = dir.join("picture.png");
    let f = SaveFormat::Image(brightkiln::imaging::doc::ExportOptions {
        encode: EncodeOptions::for_format(Format::Png).unwrap(),
        ..Default::default()
    });
    touch(&mut a, id);
    assert!(a.save_to(id, &png, &f));
    assert!(png.is_file());
    assert_eq!(a.path(id), Some(ora.as_path()));
    assert!(a.is_modified(id));
    // a write that fails says so
    assert!(!a.save_to(id, &dir.join("no/such/folder/x.bkimage"), &SaveFormat::BkImage(Default::default())));
    let m = messages(&mut a);
    assert!(m.iter().any(|t| t.starts_with("Could not save")), "{m:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn closing_with_save_saves_first() {
    let dir = temp("close_save");
    let mut a = App::new(options(Some(settings_in(&dir)))).unwrap();
    let id = a.add_document(doc(8, 8), "kept").unwrap();
    touch(&mut a, id);
    a.frame(0.0);
    a.run_command("file.close").unwrap();
    let (q, _) = a.question().unwrap();
    a.ui_mut().close_dialog(q, 1).unwrap(); // Save: no file yet, so Save As
    a.frame(0.1);
    assert_eq!(a.documents(), vec![id]);
    let save = a.file_dialogs()[1].parts();
    assert!(a.ui().is_dialog_open(save.dialog));
    key(&mut a, BK_K_RETURN, Mods::NONE);
    frames(&mut a, 2);
    assert!(dir.join("kept.bkimage").is_file());
    assert!(a.documents().is_empty());
    // a Save As cancelled cancels the close
    let id = a.add_document(doc(8, 8), "again").unwrap();
    touch(&mut a, id);
    a.run_command("file.close").unwrap();
    let (q, _) = a.question().unwrap();
    a.ui_mut().close_dialog(q, 1).unwrap();
    a.frame(0.3);
    key(&mut a, BK_K_ESCAPE, Mods::NONE);
    frames(&mut a, 2);
    assert_eq!(a.documents(), vec![id]);
    assert!(a.question().is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn quitting_asks_for_each_unsaved_document_and_writes_the_settings() {
    let dir = temp("quit");
    let settings = dir.join("settings");
    let mut a = App::new(options(Some(settings.clone()))).unwrap();
    let notes = a.take_notes();
    assert_eq!(notes.len(), 4, "{notes:?}"); // the four files are missing
    assert!(notes.iter().all(|n| n.contains("missing")), "{notes:?}");
    let one = a.add_document(doc(8, 8), "one").unwrap();
    let clean = a.add_document(doc(8, 8), "clean").unwrap();
    let two = a.add_document(doc(8, 8), "two").unwrap();
    touch(&mut a, one);
    touch(&mut a, two);
    a.frame(0.0);
    // Cancel at the second question: nothing closes
    a.run_command("app.quit").unwrap();
    let (q, about) = a.question().unwrap();
    assert_eq!(about, one);
    a.ui_mut().close_dialog(q, 2).unwrap();
    a.frame(0.1);
    let (q, about) = a.question().unwrap();
    assert_eq!(about, two);
    a.ui_mut().close_dialog(q, 3).unwrap();
    a.frame(0.2);
    assert_eq!(a.documents(), vec![one, clean, two]);
    assert!(!a.is_done() && a.is_modified(one));
    assert!(!settings.exists());
    // again, Don't Save for both
    a.quit();
    for _ in 0..2 {
        let (q, _) = a.question().unwrap();
        a.ui_mut().close_dialog(q, 2).unwrap();
        a.frame(0.3);
    }
    assert!(a.is_done());
    assert!(a.documents().is_empty());
    for f in ["layout.txt", "settings.txt", "browser.txt", "places.txt"] {
        assert!(settings.join(f).is_file(), "{f}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn settings_come_back_and_bad_ones_give_defaults() {
    let dir = temp("settings");
    let settings = dir.join("settings");
    let pic = dir.join("pic.png");
    let r = Raster::new(4, 4, PixelFormat::RGBA8).unwrap();
    png(&pic, &r);
    {
        let mut a = App::new(options(Some(settings.clone()))).unwrap();
        a.open_files(std::slice::from_ref(&pic));
        let p = a.parts();
        a.ui_mut().dock_move(p.toolbox, DockTarget::Split { node: p.dock, side: DockSide::Right }).unwrap();
        a.run_command("tool.eraser").unwrap();
        a.quit();
        a.frame(0.0);
        assert!(a.is_done());
    }
    let s = AppSettings::from_text(&std::fs::read_to_string(settings.join("settings.txt")).unwrap()).unwrap();
    assert_eq!(s.recent, std::slice::from_ref(&pic));
    assert_eq!(s.tool, "eraser");
    assert!(s.tools.contains("general.snap = true"), "{}", s.tools);
    let layout = std::fs::read_to_string(settings.join("layout.txt")).unwrap();
    let mut a = App::new(options(Some(settings.clone()))).unwrap();
    assert!(a.take_notes().is_empty());
    assert_eq!(a.recent_files(), std::slice::from_ref(&pic));
    assert_eq!(a.ui().dock_layout_text(a.parts().dock).unwrap(), layout);
    let id = a.add_document(doc(4, 4), "x").unwrap();
    assert_eq!(a.tools(id).unwrap().tool().name(), "eraser");
    drop(a);
    // a bad settings.txt and layout.txt: the defaults, with notes
    std::fs::write(settings.join("settings.txt"), "{\"window\": [1, 1]}").unwrap();
    std::fs::write(settings.join("layout.txt"), "not a layout").unwrap();
    let mut a = App::new(options(Some(settings.clone()))).unwrap();
    let notes = a.take_notes();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(a.recent_files().is_empty());
    assert_eq!(a.settings().ruler_units, RulerUnits::Pixels);
    assert!(a.ui().dock_layout_text(a.parts().dock).unwrap().contains("9 tabs *documents"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn recent_files_open_and_a_failing_one_is_dropped() {
    let dir = temp("recent");
    let mut a = app();
    let mut files = Vec::new();
    for i in 0..12 {
        let p = dir.join(format!("p{i:02}.bkimage"));
        doc(4, 4).save(&p, &Default::default()).unwrap();
        files.push(p);
    }
    a.open_files(&files);
    assert_eq!(a.documents().len(), 12);
    assert_eq!(a.recent_files().len(), MAX_RECENT);
    assert_eq!(a.recent_files()[0], files[11]);
    // the same file again: made active, not opened twice
    let first = a.documents()[0];
    a.open_files(&files[..1]);
    assert_eq!((a.documents().len(), a.active()), (12, Some(first)));
    // a recent file gone from disk: an error, and it leaves the list
    std::fs::remove_file(&files[11]).unwrap();
    for id in a.documents() {
        a.close(id);
    }
    a.frame(0.0);
    assert!(a.documents().is_empty());
    a.open_files(&files[11..]);
    let m = messages(&mut a);
    assert!(m.iter().any(|t| t.starts_with("Could not open")), "{m:?}");
    assert_eq!(a.recent_files().len(), MAX_RECENT - 1);
    assert!(!a.recent_files().contains(&files[11]));
    // Open Recent's first item opens the newest
    a.open_files(&files[5..6]);
    let menu_cmd = a.ui().command("file.recent_clear").unwrap();
    assert!(a.ui().command_enabled(menu_cmd).unwrap());
    a.run_command("file.recent_clear").unwrap();
    assert!(a.recent_files().is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_imported_image_saves_as_a_document_and_exports_to_its_file() {
    let dir = temp("import");
    let mut a = App::new(options(Some(settings_in(&dir)))).unwrap();
    let pic = dir.join("photo.png");
    let mut r = Raster::new(6, 4, PixelFormat::RGBA8).unwrap();
    r.fill([0.0, 0.5, 1.0, 1.0]);
    png(&pic, &r);
    a.open_files(std::slice::from_ref(&pic));
    let id = a.active().unwrap();
    assert_eq!(a.path(id), None);
    assert_eq!(a.title(id).as_deref(), Some("photo.png"));
    a.run_command("file.export").unwrap();
    a.frame(0.0);
    let ex = a.file_dialogs()[2];
    assert!(a.ui().is_dialog_open(ex.parts().dialog));
    assert_eq!(a.ui().text(ex.parts().name.unwrap()), Some("photo.png"));
    assert_eq!(ex.formats()[ex.format()].name(), "PNG");
    assert_eq!(ex.folder(), dir.as_path());
    key(&mut a, BK_K_ESCAPE, Mods::NONE);
    a.frame(0.1);
    a.run_command("file.save").unwrap();
    a.frame(0.2);
    let sv = a.file_dialogs()[1];
    assert!(a.ui().is_dialog_open(sv.parts().dialog));
    assert_eq!(a.ui().text(sv.parts().name.unwrap()), Some("photo.bkimage"));
    assert_eq!(sv.folder(), dir.as_path());
    key(&mut a, BK_K_ESCAPE, Mods::NONE);
    a.frame(0.3);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_new_dialog_makes_a_document_of_its_values() {
    let mut a = app();
    key(&mut a, BK_K_N, Mods::CTRL);
    a.frame(0.0);
    let (d, f) = a.new_dialog().expect("made");
    assert!(a.ui().is_dialog_open(d));
    assert_eq!(a.ui().text(f[0]), Some("1920"));
    a.ui_mut().set_text(f[0], "40").unwrap();
    a.ui_mut().set_text(f[1], "30").unwrap();
    a.ui_mut().set_text(f[2], "300").unwrap();
    a.ui_mut().set_checked(f[3], true).unwrap();
    a.ui_mut().close_dialog(d, 1).unwrap();
    a.frame(0.1);
    let id = a.active().expect("a new document");
    assert_eq!(a.title(id).as_deref(), Some("Untitled-1"));
    let doc = a.history(id).unwrap().document();
    assert_eq!((doc.width(), doc.height(), doc.depth()), (40, 30, Depth::U16));
    assert_eq!(doc.meta().density.unwrap().x, 300);
    assert_eq!(doc.layers().len(), 1);
    assert!(!a.is_modified(id));
    let s = a.settings();
    assert_eq!((s.new_size, s.new_ppi, s.new_bits), ([40, 30], 300, 16));
    // a bad value: a message, no document
    a.run_command("file.new").unwrap();
    a.ui_mut().set_text(f[0], "0").unwrap();
    a.ui_mut().close_dialog(d, 1).unwrap();
    a.frame(0.2);
    assert_eq!(a.documents().len(), 1);
    let m = messages(&mut a);
    assert!(m.iter().any(|t| t.starts_with("New Image")), "{m:?}");
}

#[test]
fn the_canvas_gives_its_input_to_the_tools() {
    let mut a = app();
    let id = a.add_document(doc(64, 48), "paint").unwrap();
    frames(&mut a, 2);
    let (_, viewport) = a.document_widgets(id).unwrap();
    let r = a.ui().rect(viewport).unwrap();
    let (cx, cy) = (r.x + r.w / 2, r.y + r.h / 2);
    let before = a.history(id).unwrap().state();
    a.pointer_moved(cx - 40, cy);
    a.pointer_button(1, true, cx - 40, cy);
    for i in 0..8 {
        a.pointer_moved(cx - 40 + i * 10, cy + i);
    }
    a.pointer_button(1, false, cx + 40, cy + 8);
    a.frame(0.5);
    assert_ne!(a.history(id).unwrap().state(), before);
    assert!(a.is_modified(id));
    assert_eq!(a.history(id).unwrap().undo_name(), Some("brush"));
    // the canvas has the focus: Ctrl+Z (its shortcut) undoes
    key(&mut a, BK_K_Z, Mods::CTRL);
    a.frame(0.6);
    assert_eq!(a.history(id).unwrap().state(), before);
    // a click on the menu bar is the UI's, not the canvas's
    let bar = a.ui().rect(a.parts().menu_bar).unwrap();
    a.pointer_button(1, true, bar.x + 2, bar.y + 2);
    a.pointer_button(1, false, bar.x + 2, bar.y + 2);
    a.frame(0.7);
    assert_eq!(a.history(id).unwrap().state(), before);
    // while a dialog is open the canvas hears nothing
    a.run_command("file.new").unwrap();
    a.pointer_button(1, true, cx, cy);
    a.pointer_button(1, false, cx, cy);
    a.frame(0.8);
    assert_eq!(a.history(id).unwrap().state(), before);
    assert!(!a.ui().dialogs().is_empty());
}

#[test]
fn shortcuts_follow_the_platform() {
    let mut o = options(None);
    o.platform = Platform::Mac;
    let mut a = App::new(o).unwrap();
    key(&mut a, BK_K_N, Mods::CTRL);
    a.frame(0.0);
    assert!(a.new_dialog().is_none());
    key(&mut a, BK_K_N, Mods::SUPER);
    a.frame(0.1);
    assert!(a.new_dialog().is_some());
    let events: Vec<UiEventKind> = std::iter::from_fn(|| a.ui_mut().poll()).map(|e| e.kind).collect();
    assert!(events.is_empty());
}

// ---------------------------------------------------------------------- 5a2b: around the canvas

/// The rulers' marks drawn: some pixel of the top ruler is the marks' colour.
fn ruler_has_marks(a: &mut App, id: DocId) -> bool {
    let shot = a.screenshot();
    let (panel, _) = a.document_widgets(id).unwrap();
    let top_row = a.ui().children(panel).unwrap()[0];
    let h = a.ui().children(top_row).unwrap()[1];
    let r = a.ui().rect(h).unwrap();
    (r.x..r.x + r.w).any(|x| shot.get(x, r.y + r.h - 3).is_some_and(|c| c.r > 150 && c.g > 150))
}

#[test]
fn rulers_show_their_units_and_turn_off() {
    let mut a = app();
    let id = a.add_document(doc(300, 200), "rulers").unwrap();
    frames(&mut a, 2);
    assert!(ruler_has_marks(&mut a, id));
    let (panel, _) = a.document_widgets(id).unwrap();
    let top_row = a.ui().children(panel).unwrap()[0];
    let corner = a.ui().children(top_row).unwrap()[0];
    assert_eq!(a.ui().text(corner), Some("px"));
    // the corner button goes through the units; the menu's radio follows
    let r = a.ui().rect(corner).unwrap();
    a.pointer_moved(r.x + r.w / 2, r.y + r.h / 2);
    a.pointer_button(1, true, r.x + r.w / 2, r.y + r.h / 2);
    a.pointer_button(1, false, r.x + r.w / 2, r.y + r.h / 2);
    a.frame(0.5);
    assert_eq!(a.ui().text(corner), Some("in"));
    assert_eq!(a.settings().ruler_units, RulerUnits::Inches);
    assert!(a.ui().command_checked(a.ui().command("view.units_inches").unwrap()).unwrap());
    a.run_command("view.units_millimeters").unwrap();
    assert_eq!(a.ui().text(corner), Some("mm"));
    // Ctrl+R hides them, and the viewport takes the room
    let (_, viewport) = a.document_widgets(id).unwrap();
    let before = a.ui().rect(viewport).unwrap();
    key(&mut a, brightkiln::keys::BK_K_R, Mods::CTRL);
    frames(&mut a, 2);
    assert!(!a.settings().rulers && !a.ui().is_visible(top_row));
    let after = a.ui().rect(viewport).unwrap();
    assert!(after.w > before.w && after.h > before.h);
    assert!(!a.ui().command_checked(a.ui().command("view.rulers").unwrap()).unwrap());
    a.run_command("view.rulers").unwrap();
    assert!(a.settings().rulers && a.ui().is_visible(top_row));
}

#[test]
fn guides_come_out_of_the_rulers_and_snap() {
    let mut a = app();
    let id = a.add_document(doc(300, 200), "guides").unwrap();
    frames(&mut a, 2);
    let (panel, viewport) = a.document_widgets(id).unwrap();
    let top_row = a.ui().children(panel).unwrap()[0];
    let left = a.ui().children(a.ui().children(panel).unwrap()[1]).unwrap()[0];
    let vr = a.ui().rect(viewport).unwrap();
    let v = a.view(id).unwrap();
    // a vertical guide out of the left ruler, let go a little off the canvas's middle: it snaps to x 150
    let lr = a.ui().rect(left).unwrap();
    let (mx, my) = v.to_screen(152.0, 100.0);
    let (tx, ty) = (vr.x + mx.round() as i32, vr.y + my.round() as i32);
    a.pointer_moved(lr.x + 4, ty);
    a.pointer_button(1, true, lr.x + 4, ty);
    for i in 1..=6 {
        a.pointer_moved(lr.x + 4 + (tx - lr.x - 4) * i / 6, ty);
    }
    a.pointer_button(1, false, tx, ty);
    a.frame(0.5);
    let g = a.history(id).unwrap().document().guides().to_vec();
    assert_eq!(g.len(), 1, "{g:?}");
    assert!(g[0].is_vertical() && g[0].position() == 150.0, "{g:?}");
    assert_eq!(a.history(id).unwrap().undo_name(), Some("add guide"));
    // with snapping off (the options bar's check box) a horizontal guide lands where it is let go
    a.run_command("view.snap").unwrap();
    assert!(!a.tools(id).unwrap().settings().options.general.snap);
    let hr = a.ui().rect(a.ui().children(top_row).unwrap()[1]).unwrap();
    let (_, gy) = a.view(id).unwrap().to_screen(10.0, 97.0);
    let gy = vr.y + gy.round() as i32;
    a.pointer_button(1, true, tx, hr.y + 4);
    a.pointer_moved(tx, gy);
    a.pointer_button(1, false, tx, gy);
    a.frame(0.6);
    let g = a.history(id).unwrap().document().guides().to_vec();
    assert_eq!(g.len(), 2);
    assert!(!g[1].is_vertical() && (g[1].position() - 97.0).abs() <= 1.0, "{g:?}");
    a.run_command("view.clear_guides").unwrap();
    assert!(a.history(id).unwrap().document().guides().is_empty());
    a.run_command("edit.undo").unwrap();
    assert_eq!(a.history(id).unwrap().document().guides().len(), 2);
}

#[test]
fn the_toolbox_and_tools_menu_choose_the_tool() {
    let mut a = app();
    let id = a.add_document(doc(64, 64), "tools").unwrap();
    frames(&mut a, 2);
    let toolbox = a.parts().toolbox;
    let col = a.ui().children(toolbox).unwrap()[0];
    let buttons = a.ui().children(col).unwrap().to_vec();
    let eraser = *buttons.iter().find(|&&b| a.ui().text(b) == Some("Eraser")).unwrap();
    let r = a.ui().rect(eraser).unwrap();
    a.pointer_moved(r.x + r.w / 2, r.y + r.h / 2);
    a.pointer_button(1, true, r.x + r.w / 2, r.y + r.h / 2);
    a.pointer_button(1, false, r.x + r.w / 2, r.y + r.h / 2);
    a.frame(0.5);
    assert_eq!(a.tools(id).unwrap().tool().name(), "eraser");
    assert!(a.ui().command_checked(a.ui().command("tool.eraser").unwrap()).unwrap());
    let pressed = a.ui().theme().button.pressed.background;
    assert_eq!(a.ui().style(eraser).unwrap().normal.background, pressed);
    // a shortcut from the canvas: M is the marquee
    key(&mut a, brightkiln::keys::BK_K_M, Mods::NONE);
    a.frame(0.6);
    assert_eq!(a.tools(id).unwrap().tool().name(), "marquee");
    assert_ne!(a.ui().style(eraser).unwrap().normal.background, pressed);
}

#[test]
fn the_options_bar_edits_the_tools_options_and_numbers() {
    let mut a = app();
    let id = a.add_document(doc(200, 100), "bar").unwrap();
    frames(&mut a, 2);
    let bar = a.parts().options_bar;
    let kids = a.ui().children(bar).unwrap().to_vec();
    let size = kids.iter().position(|&w| a.ui().text(w) == Some("Size")).map(|i| kids[i + 1]).unwrap();
    assert_eq!(a.ui().text(size), Some("20"));
    a.ui_mut().focus(size).unwrap();
    a.ui_mut().set_text(size, "35").unwrap();
    key(&mut a, BK_K_RETURN, Mods::NONE);
    a.frame(0.5);
    assert_eq!(a.tools(id).unwrap().settings().options.brush.size, 35.0);
    // a value refused: the field shows the option again, with a note
    a.ui_mut().focus(size).unwrap();
    a.ui_mut().set_text(size, "huge").unwrap();
    key(&mut a, BK_K_RETURN, Mods::NONE);
    a.frame(0.6);
    assert_eq!(a.ui().text(size), Some("35"));
    assert!(!a.take_notes().is_empty());
    // ] makes the brush larger: the field follows
    let (_, viewport) = a.document_widgets(id).unwrap();
    a.ui_mut().focus(viewport).unwrap();
    key(&mut a, brightkiln::keys::BK_K_RIGHTBRACKET, Mods::NONE);
    a.frame(0.7);
    let now = a.tools(id).unwrap().settings().options.brush.size;
    assert!(now > 35.0);
    assert_eq!(a.ui().text(size).unwrap().parse::<f32>().unwrap(), now);
    // a check box of the wand
    a.run_command("tool.wand").unwrap();
    a.frame(0.8);
    let kids = a.ui().children(bar).unwrap().to_vec();
    let contiguous = *kids.iter().find(|&&w| a.ui().text(w) == Some("Contiguous")).unwrap();
    let r = a.ui().rect(contiguous).unwrap();
    a.pointer_button(1, true, r.x + 4, r.y + r.h / 2);
    a.pointer_button(1, false, r.x + 4, r.y + r.h / 2);
    a.frame(0.9);
    assert!(!a.tools(id).unwrap().settings().options.wand.contiguous);
    // free transform: its numbers, edited
    a.run_command("edit.free_transform").unwrap();
    a.frame(1.0);
    let kids = a.ui().children(bar).unwrap().to_vec();
    let field = |n: &str| kids.iter().position(|&w| a.ui().text(w) == Some(n)).map(|i| kids[i + 1]).unwrap();
    let (w, x) = (field("W"), field("X"));
    assert_eq!(a.ui().text(w), Some("200"));
    assert_eq!(a.ui().text(x), Some("100"));
    a.ui_mut().focus(w).unwrap();
    a.ui_mut().set_text(w, "100").unwrap();
    key(&mut a, BK_K_RETURN, Mods::NONE);
    a.frame(1.1);
    let n = a.tools(id).unwrap().transform_numbers().unwrap();
    assert_eq!((n.width, n.x), (100.0, 100.0));
    key(&mut a, BK_K_ESCAPE, Mods::NONE);
    a.frame(1.2);
    assert!(a.tools(id).unwrap().transform_numbers().is_none());
    assert!(a.ui().children(bar).unwrap().iter().all(|&w| a.ui().text(w) != Some("W")));
}

#[test]
fn every_tool_command_is_in_a_menu() {
    let a = app();
    let bar = a.parts().menu_bar;
    let mut seen = std::collections::HashSet::new();
    let mut stack: Vec<_> = a.ui().children(bar).unwrap().to_vec();
    while let Some(w) = stack.pop() {
        if let Some(c) = a.ui().menu_item_command(w) {
            if let Some(n) = a.ui().command_name(c) {
                seen.insert(n.to_string());
            }
        }
        stack.extend(a.ui().children(w).unwrap_or(&[]).iter().copied());
    }
    for (name, _) in brightkiln::imaging::doc::tools::Tools::commands() {
        let skip = ["tool.fill_group", "tool.fill_cycle", "tool.cancel", "tool.finish"];
        assert!(skip.contains(&name) || seen.contains(name), "{name} is in no menu");
    }
    for n in ["file.new", "file.save_as", "file.export", "app.quit", "view.rulers", "view.snap", "window.next"] {
        assert!(seen.contains(n), "{n}");
    }
}

/// 0.36 4b: canvases, the navigator, layer thumbnails, swatches and the colour picker go through the screen's profile, and
/// back; a profile of the settings' own is kept.
#[test]
fn the_screens_profile_is_applied_everywhere() {
    use brightkiln::imaging::color::{Profile, Transform};
    use brightkiln::ui::ColorMap;
    let mut a = app();
    let mut d = Document::new(300, 300, Depth::U8).unwrap();
    let mut r = Raster::new(300, 300, PixelFormat::RGBA8).unwrap();
    r.fill([1.0, 0.0, 0.0, 1.0]);
    d.push(Layer::pixels("Red", r)).unwrap();
    a.add_document(d, "red").unwrap();
    frames(&mut a, 3);
    let count = |a: &mut App, c: [u8; 4]| {
        let s = a.screenshot();
        s.as_bytes().as_chunks::<4>().0.iter().filter(|p| **p == c).count()
    };
    let p3 = Profile::display_p3();
    let mut shown = [255, 0, 0, 255];
    Transform::new(&Profile::srgb(), &p3).unwrap().map_rgba8(&mut shown);
    assert_ne!(shown, [255, 0, 0, 255]);
    let before = count(&mut a, [255, 0, 0, 255]);
    assert!(before > 90_000, "the canvas and the navigator: {before}");
    assert_eq!(count(&mut a, shown), 0);

    a.set_monitor_profile(Some(p3.clone()));
    frames(&mut a, 3);
    assert_eq!(count(&mut a, [255, 0, 0, 255]), 0, "nothing is left as stored");
    assert_eq!(count(&mut a, shown), before);

    // the colour dialog opens through it, and follows while it is open
    let panel = a.widget_named("panel.colors").unwrap();
    a.ui_mut().select_tab(panel).unwrap();
    frames(&mut a, 2);
    let fg = a.widget_named("colors.foreground").unwrap();
    let r = a.ui().rect(fg).unwrap();
    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    a.pointer_moved(x, y);
    a.pointer_button(1, true, x, y);
    a.pointer_button(1, false, x, y);
    frames(&mut a, 2);
    let picker = a.widget_named("dialog.picker").expect("the colour dialog is open");
    assert!(a.ui().color_picker_has_display(picker));
    a.set_monitor_profile(None);
    assert!(!a.ui().color_picker_has_display(picker));
    key(&mut a, BK_K_ESCAPE, Mods::NONE);
    frames(&mut a, 3);
    assert_eq!(count(&mut a, shown), 0);

    // the settings' own stays
    let t = temp("monitor");
    let s = t.join("settings");
    std::fs::create_dir_all(&s).unwrap();
    std::fs::write(t.join("own.icc"), Profile::srgb().icc()).unwrap();
    let text = format!(r#"{{"display_profile": {:?}}}"#, t.join("own.icc").to_str().unwrap());
    std::fs::write(s.join("settings.txt"), text).unwrap();
    let mut a = App::new(options(Some(s))).unwrap();
    a.set_monitor_profile(Some(p3));
    let mut d = Document::new(8, 8, Depth::U8).unwrap();
    d.push(Layer::pixels("x", Raster::new(8, 8, PixelFormat::RGBA8).unwrap())).unwrap();
    let id = a.add_document(d, "x").unwrap();
    assert_eq!(a.view(id).unwrap().display_profile(), Some(&Profile::srgb()));
    std::fs::remove_dir_all(&t).unwrap();
}

/// 0.36 4c: files dragged out of the Open dialog are for the window to give to the system (`run` does).
#[test]
fn files_are_dragged_out_of_the_open_dialog() {
    use brightkiln::ui::WidgetKind;
    let t = temp("drag_out");
    let r = Raster::new(4, 4, PixelFormat::RGBA8).unwrap();
    png(&t.join("one.png"), &r);
    png(&t.join("two.png"), &r);
    let mut a = App::new(options(Some(settings_in(&t)))).unwrap();
    a.frame(0.0);
    a.run_command("file.open").unwrap();
    let mut table = None;
    for i in 0..400 {
        a.frame(i as f64 * 0.02);
        let mut todo = a.ui().dialogs();
        while let Some(w) = todo.pop() {
            if a.ui().kind(w) == Some(WidgetKind::Table) && a.ui().is_visible(w) {
                table = Some(w);
            }
            todo.extend(a.ui().children(w).unwrap_or(&[]));
        }
        if table.is_some_and(|w| a.ui_mut().view_row_count(w) == Some(3)) && !a.busy() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let table = table.expect("the dialog's table");
    let two = a.ui_mut().view_row_at(table, 2).unwrap();
    let r = a.ui().rect(table).unwrap();
    let y = (r.y..r.y + r.h).find(|&y| a.ui().view_row_at_point(table, r.x + 20, y) == Some(two)).unwrap() + 4;
    a.pointer_moved(r.x + 20, y);
    a.pointer_button(1, true, r.x + 20, y);
    a.frame(10.0);
    assert!(a.take_drag().is_empty());
    a.pointer_moved(r.x + 40, y + 12);
    a.frame(10.1);
    assert_eq!(a.take_drag(), [t.join("two.png")]);
    assert!(a.take_drag().is_empty());
    a.pointer_button(1, false, r.x + 40, y + 12);
    a.frame(10.2);
    assert_eq!(a.ui().dialogs().len(), 1, "the dialog stays open");
    std::fs::remove_dir_all(&t).unwrap();
}
