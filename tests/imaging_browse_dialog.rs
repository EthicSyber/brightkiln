//! The open and save dialogs and the browser panel (0.34), headless: listing and sorting a folder, moving
//! about (rows, the path bar and its text field, back, forward, up, places, bookmarks dragged and removed), the
//! list and grid views with thumbnails and the preview pane, filters and hidden files, folder changes, opening one
//! file or several, saving (names, extensions, formats, a file replaced only once agreed, folders typed, bad names),
//! the format's options, cancelling, the panel's events, a thumbnailer shared by two browsers, folders' thumbnails,
//! new folders and renaming, paths completed by Tab, the state kept as text, and the golden images (Unix: the folders sit at fixed paths under /tmp). Regenerate the images with
//! BRIGHTKILN_UPDATE_GOLDEN=1 cargo test --test imaging_browse_dialog

use brightkiln::actions::Mods;
use brightkiln::imaging::browse::{
    Browser, BrowserEvent, BrowserOptions, BrowserView, FileDialog, FileDialogOptions, FileDialogResult, Place,
    PlaceKind, Sort, SortKey, Thumbnailer, ThumbnailerOptions, UserPlaces,
};
use brightkiln::imaging::doc::SaveFormat;
use brightkiln::imaging::{self, EncodeOptions, PixelFormat, Raster};
use brightkiln::keys::*;
use brightkiln::ui::{Answer, Platform, Ui, UiEvent, UiEventKind, WidgetId};
use brightkiln::{imageio, Rect, Surface};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

/// 2026-01-02 03:04:00 UTC.
const WHEN: u64 = 1_767_323_040;

/// Makes an entry whose name starts with `.` hidden: on Windows that takes the attribute, the name alone does nothing.
#[cfg(not(windows))]
fn hide(_: &Path) {}

#[cfg(windows)]
fn hide(p: &Path) {
    use std::os::windows::fs::MetadataExt;
    std::process::Command::new("attrib").arg("+h").arg(p).status().unwrap();
    assert!(std::fs::metadata(p).unwrap().file_attributes() & 2 != 0, "{} is not hidden", p.display());
}

/// Opens a file or folder to set its date. (Windows opens a folder only when asked to, and wants the right to change.)
#[cfg(not(windows))]
fn open_for_date(p: &Path) -> std::fs::File {
    std::fs::File::open(p).unwrap()
}

#[cfg(windows)]
fn open_for_date(p: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    std::fs::File::options()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(p)
        .unwrap()
}

/// A fresh folder of pictures: `Holiday/` (holding `inner.png`), `.secret.png` (hidden), `beach.qoi` (160x90),
/// `notes.txt`, `portrait.png` (90x150), `sunset.png` (240x90), every date `WHEN` plus its index in minutes.
fn folder(path: &Path) -> PathBuf {
    let _ = std::fs::remove_dir_all(path);
    std::fs::create_dir_all(path.join("Holiday")).unwrap();
    let pics: [(&str, u32, u32); 5] = [
        (".secret.png", 10, 10),
        ("beach.qoi", 160, 90),
        ("portrait.png", 90, 150),
        ("sunset.png", 240, 90),
        ("Holiday/inner.png", 20, 20),
    ];
    for (i, (n, w, h)) in pics.iter().enumerate() {
        let mut r = Raster::new(*w, *h, PixelFormat::RGB8).unwrap();
        r.fill([0.15 * i as f32, 0.55, 0.85 - 0.1 * i as f32, 1.0]);
        let e = EncodeOptions::for_path(n).unwrap();
        imaging::save(path.join(n), &r, &Default::default(), &e).unwrap();
    }
    std::fs::write(path.join("notes.txt"), b"not a picture").unwrap();
    let names = [".secret.png", "beach.qoi", "notes.txt", "portrait.png", "sunset.png", "Holiday"];
    for (i, n) in names.iter().enumerate() {
        let t = UNIX_EPOCH + Duration::from_secs(WHEN + 60 * i as u64);
        open_for_date(&path.join(n)).set_modified(t).unwrap();
    }
    hide(&path.join(".secret.png"));
    path.to_path_buf()
}

fn temp(tag: &str) -> PathBuf {
    folder(&std::env::temp_dir().join(format!("bk_dialog_{tag}_{}", std::process::id())))
}

fn system(path: &Path) -> Vec<Place> {
    vec![Place { name: "Home".into(), path: path.to_path_buf(), kind: PlaceKind::Home }]
}

fn options(mode_save: bool, dir: &Path) -> FileDialogOptions {
    let mut o = if mode_save { FileDialogOptions::save("Untitled") } else { FileDialogOptions::open() };
    o.browser.folder = Some(dir.to_path_buf());
    o.browser.system_places = Some(system(dir.parent().unwrap()));
    o.browser.watch_interval = Duration::ZERO;
    o.browser.utc_offset = Some(0); // (the dates of the golden images, on every machine)
    o
}

/// Gives every event to the dialog and runs its updates until its workers are done (and a little longer).
fn pump(ui: &mut Ui, d: &mut FileDialog) -> Option<FileDialogResult> {
    let end = Instant::now() + Duration::from_secs(20);
    let mut got = None;
    let mut quiet = 0;
    while Instant::now() < end && quiet < 3 {
        ui.layout();
        while let Some(e) = ui.poll() {
            got = got.or(d.handle(ui, &e));
        }
        let changed = d.update(ui);
        quiet = if changed || d.busy() { 0 } else { quiet + 1 };
        if d.busy() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    got
}

fn dialog(save: bool, dir: &Path, f: impl FnOnce(&mut FileDialogOptions)) -> (Ui, FileDialog) {
    let mut ui = Ui::new(1000, 680);
    let mut o = options(save, dir);
    f(&mut o);
    let mut d = FileDialog::new(&mut ui, o).unwrap();
    d.open(&mut ui).unwrap();
    pump(&mut ui, &mut d);
    (ui, d)
}

fn names(ui: &mut Ui, view: WidgetId, dir: &Path) -> Vec<String> {
    let n = ui.view_row_count(view).unwrap();
    let mut out = Vec::new();
    for i in 0..n {
        let k = ui.view_row_at(view, i).unwrap();
        // the keys are the listing's: find the name by listing the folder again
        out.push(key_name(dir, k));
    }
    out
}

fn key_name(dir: &Path, key: u64) -> String {
    let l = brightkiln::imaging::browse::Listing::read(
        dir,
        &brightkiln::imaging::browse::ListOptions {
            hidden: true,
            filter: brightkiln::imaging::browse::Filter::All,
            ..Default::default()
        },
    )
    .unwrap();
    l.entry(key).map(|e| e.display_name()).unwrap_or_default()
}

fn press(ui: &mut Ui, key: i32, mods: Mods) {
    ui.key(key, true, mods);
    ui.key(key, false, mods);
}

/// Presses a shortcut with the platform's primary modifier (Cmd on the Mac, Ctrl elsewhere) and `extra`.
fn shortcut(ui: &mut Ui, key: i32, extra: Mods) {
    let primary = if ui.platform() == Platform::Mac { Mods::SUPER } else { Mods::CTRL };
    press(ui, key, primary | extra);
}

fn centre(r: Rect) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

fn click(ui: &mut Ui, w: WidgetId) {
    let (x, y) = centre(ui.rect(w).unwrap());
    ui.pointer_button(1, true, x, y);
    ui.pointer_button(1, false, x, y);
}

/// Selects the rows named `which` (by their keys) in the view shown, as the user would, and lets the dialog know.
fn select(ui: &mut Ui, d: &mut FileDialog, dir: &Path, which: &[&str]) {
    let v = match d.view() {
        BrowserView::List => d.parts().browser.table,
        BrowserView::Grid => d.parts().browser.grid,
    };
    let n = ui.view_row_count(v).unwrap();
    let keys: Vec<u64> =
        (0..n).filter_map(|i| ui.view_row_at(v, i)).filter(|&k| which.contains(&key_name(dir, k).as_str())).collect();
    ui.set_selection(v, &keys).unwrap();
    if let Some(&k) = keys.first() {
        ui.set_view_cursor(v, k).unwrap();
    }
    d.handle(ui, &UiEvent { widget: v, kind: UiEventKind::Changed });
}

fn same_dir(a: &Path, b: &Path) -> bool {
    a == b
}

#[test]
fn a_folder_is_listed_sorted_and_filtered() {
    let dir = temp("list");
    let (mut ui, mut d) = dialog(false, &dir, |_| {});
    let t = d.parts().browser.table;
    assert!(same_dir(d.folder(), &dir));
    assert_eq!(names(&mut ui, t, &dir), ["Holiday", "beach.qoi", "portrait.png", "sunset.png"]);
    // A header click sorts (folders first still); a second click turns it round.
    let header = {
        let r = ui.rect(t).unwrap();
        (r.x + r.w - 40, r.y + 10) // the date column's header
    };
    ui.pointer_button(1, true, header.0, header.1);
    ui.pointer_button(1, false, header.0, header.1);
    pump(&mut ui, &mut d);
    assert_eq!(d.sort(), SortKey::Modified.ascending());
    ui.pointer_button(1, true, header.0, header.1);
    ui.pointer_button(1, false, header.0, header.1);
    pump(&mut ui, &mut d);
    assert_eq!(d.sort(), SortKey::Modified.descending());
    assert_eq!(names(&mut ui, t, &dir), ["Holiday", "sunset.png", "portrait.png", "beach.qoi"]);
    // By dimensions (area), once the details have come.
    d.set_sort(&mut ui, SortKey::Dimensions.ascending());
    pump(&mut ui, &mut d);
    assert_eq!(names(&mut ui, t, &dir), ["Holiday", "portrait.png", "beach.qoi", "sunset.png"]);
    // The filter button's menu: all files.
    d.set_filter(&mut ui, 3).unwrap();
    d.set_sort(&mut ui, Sort::default());
    pump(&mut ui, &mut d);
    assert_eq!(names(&mut ui, t, &dir), ["Holiday", "beach.qoi", "notes.txt", "portrait.png", "sunset.png"]);
    assert_eq!(ui.text(d.parts().chooser), Some("All files"));
    // Ctrl+H shows hidden files.
    ui.focus(t).unwrap();
    shortcut(&mut ui, BK_K_H, Mods::NONE);
    pump(&mut ui, &mut d);
    assert_eq!(names(&mut ui, t, &dir)[1], ".secret.png");
    shortcut(&mut ui, BK_K_H, Mods::NONE);
    pump(&mut ui, &mut d);
    assert_eq!(ui.view_row_count(t), Some(5));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn moving_about_by_rows_keys_and_the_path_bar() {
    let dir = temp("move");
    let (mut ui, mut d) = dialog(false, &dir, |_| {});
    let p = d.parts().browser;
    // Enter on the folder goes into it.
    select(&mut ui, &mut d, &dir, &["Holiday"]);
    ui.focus(p.table).unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    assert!(pump(&mut ui, &mut d).is_none());
    assert_eq!(d.folder(), dir.join("Holiday"));
    // Backspace goes up, with the folder left selected.
    ui.focus(p.table).unwrap();
    press(&mut ui, BK_K_BACKSPACE, Mods::NONE);
    pump(&mut ui, &mut d);
    assert_eq!(d.folder(), dir);
    let sel = ui.selection(p.table).unwrap();
    assert_eq!(sel.len(), 1);
    assert_eq!(key_name(&dir, sel[0]), "Holiday");
    // Back and forward.
    press(&mut ui, BK_K_LEFT, Mods::ALT);
    pump(&mut ui, &mut d);
    assert_eq!(d.folder(), dir.join("Holiday"));
    press(&mut ui, BK_K_RIGHT, Mods::ALT);
    pump(&mut ui, &mut d);
    assert_eq!(d.folder(), dir);
    assert!(!ui.is_enabled(p.forward));
    // Alt+Up from Holiday.
    d.go(&mut ui, "Holiday").unwrap();
    press(&mut ui, BK_K_UP, Mods::ALT);
    pump(&mut ui, &mut d);
    assert_eq!(d.folder(), dir);
    // The path bar: one button per part; the parent's button goes there.
    let crumbs: Vec<WidgetId> =
        ui.children(p.path_bar).unwrap()[1..2].iter().flat_map(|&row| ui.children(row).unwrap().to_vec()).collect();
    let last = *crumbs.last().unwrap();
    assert_eq!(ui.text(last), Some(dir.file_name().unwrap().to_str().unwrap()));
    let parent_button = crumbs[crumbs.len() - 2];
    click(&mut ui, parent_button);
    pump(&mut ui, &mut d);
    assert_eq!(d.folder(), dir.parent().unwrap());
    // Ctrl+L: the path as text; a folder typed goes there, Escape gives the bar back.
    shortcut(&mut ui, BK_K_L, Mods::NONE);
    pump(&mut ui, &mut d);
    assert!(ui.is_visible(p.path_field) && !ui.is_visible(p.path_bar));
    assert_eq!(ui.focused(), Some(p.path_field));
    ui.type_text(&dir.join("Holiday").to_string_lossy());
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    assert!(pump(&mut ui, &mut d).is_none());
    assert_eq!(d.folder(), dir.join("Holiday"));
    assert!(ui.is_visible(p.path_bar) && !ui.is_visible(p.path_field));
    click(&mut ui, p.filler);
    pump(&mut ui, &mut d);
    assert!(ui.is_visible(p.path_field));
    press(&mut ui, BK_K_ESCAPE, Mods::NONE);
    let r = pump(&mut ui, &mut d);
    assert!(r.is_none(), "Escape in the field does not cancel the dialog");
    assert!(ui.is_dialog_open(d.parts().dialog) && !ui.is_visible(p.path_field));
    // A file's path typed opens it.
    shortcut(&mut ui, BK_K_L, Mods::NONE);
    pump(&mut ui, &mut d);
    ui.type_text("../sunset.png");
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    match pump(&mut ui, &mut d) {
        Some(FileDialogResult::Opened(p)) => assert_eq!(p, [dir.join("sunset.png")]),
        other => panic!("{other:?}"),
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn opening_one_file_or_several() {
    let dir = temp("open");
    let (mut ui, mut d) = dialog(false, &dir, |_| {});
    select(&mut ui, &mut d, &dir, &["sunset.png", "beach.qoi"]);
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    match pump(&mut ui, &mut d) {
        Some(FileDialogResult::Opened(p)) => assert_eq!(p, [dir.join("beach.qoi"), dir.join("sunset.png")]),
        other => panic!("{other:?}"),
    }
    assert!(!d.is_open(&ui));
    assert_eq!(d.user_places().recent, std::slice::from_ref(&dir));
    // Opened again: the same folder; a double click on a file opens it.
    d.open(&mut ui).unwrap();
    pump(&mut ui, &mut d);
    assert_eq!(d.folder(), dir);
    let t = d.parts().browser.table;
    let n = ui.view_row_count(t).unwrap();
    let row = (0..n).find(|&i| key_name(&dir, ui.view_row_at(t, i).unwrap()) == "portrait.png").unwrap();
    ui.step(1.0).unwrap();
    let r = ui.rect(t).unwrap();
    let y0 = (r.y..r.y + r.h).find(|&y| ui.view_row_at_point(t, r.x + 20, y).is_some()).unwrap();
    let h = (y0..r.y + r.h)
        .find(|&y| ui.view_row_at_point(t, r.x + 20, y) != ui.view_row_at_point(t, r.x + 20, y0))
        .unwrap()
        - y0;
    let at = (r.x + 30, y0 + h * row as i32 + h / 2);
    for _ in 0..2 {
        ui.pointer_button(1, true, at.0, at.1);
        ui.pointer_button(1, false, at.0, at.1);
    }
    match pump(&mut ui, &mut d) {
        Some(FileDialogResult::Opened(p)) => assert_eq!(p, [dir.join("portrait.png")]),
        other => panic!("{other:?}"),
    }
    // Cancel and Escape give Cancelled.
    d.open(&mut ui).unwrap();
    pump(&mut ui, &mut d);
    press(&mut ui, BK_K_ESCAPE, Mods::NONE);
    assert!(matches!(pump(&mut ui, &mut d), Some(FileDialogResult::Cancelled)));
    d.open(&mut ui).unwrap();
    click(&mut ui, d.parts().cancel);
    assert!(matches!(pump(&mut ui, &mut d), Some(FileDialogResult::Cancelled)));
    std::fs::remove_dir_all(&dir).unwrap();
}

fn saved(r: Option<FileDialogResult>) -> (PathBuf, SaveFormat) {
    match r {
        Some(FileDialogResult::Saved { path, format }) => (path, format),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_whole_name_typed_over_the_stem_is_the_name() {
    let dir = temp("save_typed");
    let (mut ui, mut d) = dialog(true, &dir, |_| {});
    let n = d.parts().name.unwrap();
    // over the stem alone, the name's own extension is the one that counts
    assert_eq!(ui.text(n), Some("Untitled.bkimage"));
    ui.type_text("sun.jpg");
    assert_eq!(ui.text(n), Some("sun.jpg.bkimage"));
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    let (p, f) = saved(pump(&mut ui, &mut d));
    assert_eq!((p, f.name()), (dir.join("sun.jpg"), "JPEG"));
    assert_eq!((ui.text(n), ui.text(d.parts().chooser)), (Some("sun.jpg"), Some("JPEG")));
    // a dot in a name is not an extension
    d.open(&mut ui).unwrap();
    ui.type_text("sun.v2");
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    assert_eq!(saved(pump(&mut ui, &mut d)).0, dir.join("sun.v2.jpg"));
    // typed over everything, both extensions are the user's
    d.open(&mut ui).unwrap();
    let all = ui.text(n).unwrap().len();
    ui.set_text_selection(n, 0, all).unwrap();
    ui.type_text("sun.png.jpg");
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    let (p, f) = saved(pump(&mut ui, &mut d));
    assert_eq!((p, f.name()), (dir.join("sun.png.jpg"), "JPEG"));
    // which editing the stem then keeps
    d.open(&mut ui).unwrap();
    ui.type_text("moon.png");
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    assert_eq!(saved(pump(&mut ui, &mut d)).0, dir.join("moon.png.jpg"));
    // a file that exists under the name typed is asked about
    let (mut ui, mut d) = dialog(true, &dir, |_| {});
    ui.type_text("sunset.png");
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    assert!(pump(&mut ui, &mut d).is_none());
    let q = d.confirm_dialog().expect("the question");
    ui.close_dialog(q, Answer::Yes.code()).unwrap();
    assert_eq!(saved(pump(&mut ui, &mut d)).0, dir.join("sunset.png"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn saving_names_formats_and_replacing() {
    let dir = temp("save");
    let (mut ui, mut d) = dialog(true, &dir, |_| {});
    let n = d.parts().name.unwrap();
    assert_eq!(ui.text(n), Some("Untitled.bkimage"));
    assert_eq!(ui.focused(), Some(n));
    // A name without an extension gets the format's.
    ui.type_text("drawing");
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    let (p, f) = saved(pump(&mut ui, &mut d));
    assert_eq!((p, f.name()), (dir.join("drawing.bkimage"), "brightkiln image"));
    // A typed extension picks its format.
    d.open(&mut ui).unwrap();
    ui.set_text(n, "photo.JPG").unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    let (p, f) = saved(pump(&mut ui, &mut d));
    assert_eq!((p, f.name()), (dir.join("photo.JPG"), "JPEG"));
    assert_eq!(ui.text(d.parts().chooser), Some("JPEG"));
    // The format's menu changes the name's extension.
    d.open(&mut ui).unwrap();
    ui.set_text(n, "photo.jpg").unwrap();
    let png = d.formats().iter().position(|f| f.name() == "PNG").unwrap();
    click(&mut ui, d.parts().chooser);
    pump(&mut ui, &mut d);
    let item = ui.children(d.parts().chooser_menu).unwrap()[png];
    let (x, y) = centre(ui.menu_row_rect(item).expect("the menu is open"));
    ui.pointer_button(1, true, x, y);
    ui.pointer_button(1, false, x, y);
    pump(&mut ui, &mut d);
    assert_eq!(ui.text(d.parts().chooser), Some("PNG"));
    assert_eq!(ui.text(n), Some("photo.png"));
    // An existing file asks first: No keeps the dialog, Yes saves.
    ui.focus(n).unwrap();
    ui.set_text(n, "sunset.png").unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    assert!(pump(&mut ui, &mut d).is_none());
    let q = d.confirm_dialog().expect("the question");
    ui.close_dialog(q, Answer::No.code()).unwrap();
    assert!(pump(&mut ui, &mut d).is_none());
    assert!(d.is_open(&ui) && d.confirm_dialog().is_none());
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    assert!(pump(&mut ui, &mut d).is_none());
    let q = d.confirm_dialog().unwrap();
    ui.close_dialog(q, Answer::Yes.code()).unwrap();
    let (p, f) = saved(pump(&mut ui, &mut d));
    assert_eq!((p, f.name()), (dir.join("sunset.png"), "PNG"));
    // A folder's name goes into it; a path into a folder that does not exist is refused.
    d.open(&mut ui).unwrap();
    ui.set_text(n, "Holiday").unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    assert!(pump(&mut ui, &mut d).is_none());
    assert_eq!(d.folder(), dir.join("Holiday"));
    ui.set_text(n, "nowhere/x.png").unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    assert!(pump(&mut ui, &mut d).is_none());
    let top = *ui.dialogs().last().unwrap();
    assert_ne!(top, d.parts().dialog, "a message says why");
    ui.close_dialog(top, Answer::Ok.code()).unwrap();
    ui.set_text(n, "  ").unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    assert!(pump(&mut ui, &mut d).is_none());
    let top = *ui.dialogs().last().unwrap();
    ui.close_dialog(top, Answer::Ok.code()).unwrap();
    // A file clicked gives its name; a path with a folder saves there.
    d.go(&mut ui, &dir).unwrap();
    select(&mut ui, &mut d, &dir, &["beach.qoi"]);
    assert_eq!(ui.text(n), Some("beach.qoi"));
    ui.set_text(n, "Holiday/new.png").unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    let (p, _) = saved(pump(&mut ui, &mut d));
    assert_eq!(p, dir.join("Holiday/new.png"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_formats_options_open_above_and_ok_keeps_them() {
    let dir = temp("options");
    let (mut ui, mut d) = dialog(true, &dir, |o| {
        o.formats = vec![SaveFormat::from_text(r#"{"image": {"format": {"jpeg": {"quality": 60}}}}"#).unwrap()]
    });
    assert_eq!(ui.text(d.parts().name.unwrap()), Some("Untitled.jpg"));
    let opt = d.parts().options.unwrap();
    assert!(ui.is_enabled(opt));
    click(&mut ui, opt);
    pump(&mut ui, &mut d);
    let od = d.options_dialog().expect("the options dialog");
    assert_eq!(ui.dialogs().last(), Some(&od));
    // The inspector's quality slider: five steps right.
    let body = ui.dialog_body(od).unwrap();
    let insp = ui.children(body).unwrap()[0];
    let q = ui.inspector_widget(insp, 1).unwrap();
    ui.focus(q).unwrap();
    for _ in 0..5 {
        press(&mut ui, BK_K_RIGHT, Mods::NONE);
    }
    pump(&mut ui, &mut d);
    // Cancel drops the change...
    ui.close_dialog(od, 2).unwrap();
    pump(&mut ui, &mut d);
    assert_eq!(d.formats()[0].to_text().unwrap(), r#"{"image": {"format": {"jpeg": {"quality": 60}}}}"#);
    // ... OK keeps it.
    click(&mut ui, opt);
    pump(&mut ui, &mut d);
    let od = d.options_dialog().unwrap();
    let body = ui.dialog_body(od).unwrap();
    let insp = ui.children(body).unwrap()[0];
    ui.focus(ui.inspector_widget(insp, 1).unwrap()).unwrap();
    for _ in 0..5 {
        press(&mut ui, BK_K_RIGHT, Mods::NONE);
    }
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    pump(&mut ui, &mut d);
    assert!(d.options_dialog().is_none());
    assert_eq!(d.formats()[0].to_text().unwrap(), r#"{"image": {"format": {"jpeg": {"quality": 65}}}}"#);
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    let (_, f) = saved(pump(&mut ui, &mut d));
    assert_eq!(f.to_text().unwrap(), r#"{"image": {"format": {"jpeg": {"quality": 65}}}}"#);
    // A format without options greys the button out.
    let (ui2, d2) =
        dialog(true, &dir, |o| o.formats = vec![SaveFormat::from_text(r#"{"image": {"format": "qoi"}}"#).unwrap()]);
    assert!(!ui2.is_enabled(d2.parts().options.unwrap()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_grid_thumbnails_and_the_preview() {
    let dir = temp("grid");
    let (mut ui, mut d) = dialog(false, &dir, |_| {});
    let p = d.parts().browser;
    ui.focus(p.table).unwrap();
    shortcut(&mut ui, BK_K_2, Mods::NONE);
    pump(&mut ui, &mut d);
    assert_eq!(d.view(), BrowserView::Grid);
    assert!(ui.is_visible(p.grid) && !ui.is_visible(p.table));
    assert_eq!(ui.focused(), Some(p.grid));
    assert_eq!(ui.thumbnail_count(p.grid), Some(4), "the three pictures and the folder");
    // The preview: one file's picture and lines; several give a count.
    select(&mut ui, &mut d, &dir, &["sunset.png"]);
    pump(&mut ui, &mut d);
    assert!(ui.is_visible(p.preview));
    let lines: Vec<String> = p.details.iter().map(|&w| ui.text(w).unwrap().to_string()).collect();
    assert_eq!(&lines[..3], ["sunset.png", "PNG", "240 x 90"]);
    assert_eq!(lines[4], "2026-01-02 03:08");
    select(&mut ui, &mut d, &dir, &["sunset.png", "beach.qoi"]);
    pump(&mut ui, &mut d);
    assert!(!ui.is_visible(p.preview));
    assert_eq!(ui.text(p.details[0]), Some("2 items"));
    // The selection carries over to the list.
    shortcut(&mut ui, BK_K_1, Mods::NONE);
    pump(&mut ui, &mut d);
    assert_eq!(ui.selection(p.table).unwrap().len(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn places_bookmarks_and_changes_on_disk() {
    let dir = temp("places");
    let mut user = UserPlaces::default();
    user.add_bookmark("first", dir.join("Holiday"));
    user.add_bookmark("second", &dir);
    let (mut ui, mut d) = dialog(false, &dir, |o| o.browser.places = user.clone());
    let p = d.parts().browser;
    // The tree: Places (Home), Bookmarks (two); the folder shown is selected among them.
    assert_eq!(ui.view_row_count(p.places), Some(5));
    let sel = ui.selection(p.places).unwrap();
    assert_eq!(sel, [(2u64 << 32) | 1]);
    // A bookmark clicked goes there.
    ui.set_selection(p.places, &[2 << 32]).unwrap();
    d.handle(&mut ui, &UiEvent { widget: p.places, kind: UiEventKind::Changed });
    assert_eq!(d.folder(), dir.join("Holiday"));
    // Dragged: the second before the first.
    d.handle(&mut ui, &UiEvent { widget: p.places, kind: UiEventKind::RowMoved { key: (2 << 32) | 1, index: 0 } });
    assert_eq!(d.user_places().bookmarks.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["second", "first"]);
    // Removed from the places' menu.
    ui.set_view_cursor(p.places, 2 << 32).unwrap();
    let remove = ui.menu_item_command(ui.children(p.place_menu).unwrap()[0]).unwrap();
    d.handle(&mut ui, &UiEvent { widget: p.places, kind: UiEventKind::Command { command: remove } });
    assert_eq!(d.user_places().bookmarks.len(), 1);
    // A folder bookmarked from the entries' menu.
    d.go(&mut ui, &dir).unwrap();
    select(&mut ui, &mut d, &dir, &["Holiday"]);
    let add = ui.menu_item_command(ui.children(p.entry_menu).unwrap()[1]).unwrap();
    d.handle(&mut ui, &UiEvent { widget: p.table, kind: UiEventKind::Command { command: add } });
    assert_eq!(d.user_places().bookmarks.last().unwrap().path, dir.join("Holiday"));
    // A file added on disk shows after F5; one removed goes.
    std::fs::write(dir.join("zebra.png"), imageio::encode_png(&Surface::new(4, 4)).unwrap()).unwrap();
    std::fs::remove_file(dir.join("beach.qoi")).unwrap();
    ui.focus(p.table).unwrap();
    press(&mut ui, BK_K_F5, Mods::NONE);
    pump(&mut ui, &mut d);
    assert_eq!(names(&mut ui, p.table, &dir), ["Holiday", "portrait.png", "sunset.png", "zebra.png"]);
    // A folder that cannot be read is refused, changing nothing.
    assert!(d.go(&mut ui, dir.join("nowhere")).is_err());
    assert_eq!(d.folder(), dir);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_browser_panel_gives_events_and_shares_a_thumbnailer() {
    let dir = temp("panel");
    let mut ui = Ui::new(1200, 700);
    let row = ui.add_row(ui.root()).unwrap();
    ui.set_size(row, brightkiln::ui::Size::Fill(1.0), brightkiln::ui::Size::Fill(1.0)).unwrap();
    let shared =
        Arc::new(Thumbnailer::new(ThumbnailerOptions { threads: 2, disk: None, ..Default::default() }).unwrap());
    let mut o = BrowserOptions {
        utc_offset: Some(0),
        folder: Some(dir.clone()),
        view: BrowserView::Grid,
        thumbnailer: Some(Arc::clone(&shared)),
        system_places: Some(system(&dir)),
        watch_interval: Duration::ZERO,
        ..Default::default()
    };
    let mut a = Browser::new(&mut ui, row, o.clone()).unwrap();
    o.folder = Some(dir.join("Holiday"));
    let mut b = Browser::new(&mut ui, row, o).unwrap();
    let mut events = Vec::new();
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        ui.layout();
        while let Some(e) = ui.poll() {
            events.extend(a.handle(&mut ui, &e));
            events.extend(b.handle(&mut ui, &e));
        }
        let busy = a.update(&mut ui) | b.update(&mut ui) | a.busy() | b.busy();
        if !busy && ui.thumbnail_count(a.parts().grid) == Some(4) && ui.thumbnail_count(b.parts().grid) == Some(1) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(ui.thumbnail_count(a.parts().grid), Some(4));
    assert_eq!(ui.thumbnail_count(b.parts().grid), Some(1), "each panel takes only its own answers");
    // Events: the folder changed, the selection, files activated.
    let g = a.parts().grid;
    ui.focus(g).unwrap();
    press(&mut ui, BK_K_END, Mods::NONE);
    let mut got = Vec::new();
    while let Some(e) = ui.poll() {
        got.extend(a.handle(&mut ui, &e));
    }
    assert_eq!(got, [BrowserEvent::Selected(vec![dir.join("sunset.png")])]);
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    let mut got = Vec::new();
    while let Some(e) = ui.poll() {
        got.extend(a.handle(&mut ui, &e));
    }
    assert_eq!(got, [BrowserEvent::Activated(vec![dir.join("sunset.png")])]);
    press(&mut ui, BK_K_HOME, Mods::NONE);
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    let mut got = Vec::new();
    while let Some(e) = ui.poll() {
        got.extend(a.handle(&mut ui, &e));
    }
    assert!(got.contains(&BrowserEvent::FolderChanged(dir.join("Holiday"))), "{got:?}");
    assert_eq!(a.folder(), dir.join("Holiday"));
    let _ = events;
    std::fs::remove_dir_all(&dir).unwrap();
}

// ---- 4b2c: folders' thumbnails, new folders, renaming, completion, state

fn flush(ui: &mut Ui, d: &mut FileDialog) -> Option<FileDialogResult> {
    let mut got = None;
    while let Some(e) = ui.poll() {
        got = got.or(d.handle(ui, &e));
    }
    got
}

#[test]
fn a_folders_thumbnail_holds_its_pictures() {
    use brightkiln::imaging::browse::{folder_thumbnail, ThumbOptions};
    let dir = temp("folder_thumb");
    let empty = dir.join("empty");
    std::fs::create_dir(&empty).unwrap();
    let t = folder_thumbnail(&empty, 100, &ThumbOptions::default()).unwrap();
    assert_eq!((t.raster.width(), t.raster.height()), (128, 128));
    let plain = t.raster.to_bytes();
    // the folder's front, where the first picture would go: the folder's own colour
    let at = |px: &[u8], x: u32, y: u32| px[((y * 128 + x) * 4) as usize..][..4].to_vec();
    assert_eq!(at(&plain, 30, 50), [228, 188, 98, 255]);
    assert_eq!(at(&plain, 2, 2), [0, 0, 0, 0], "outside the folder: clear");
    // Holiday holds one picture: it shows in the first quarter, the rest is the folder.
    let t = folder_thumbnail(dir.join("Holiday"), 100, &ThumbOptions::default()).unwrap();
    let px = t.raster.to_bytes();
    assert_ne!(at(&px, 30, 50), at(&plain, 30, 50));
    assert_eq!(at(&px, 95, 100), at(&plain, 95, 100));
    // The top folder: three pictures (hidden files and other files left out), at bucket 256.
    let t = folder_thumbnail(&dir, 200, &ThumbOptions::default()).unwrap();
    assert_eq!(t.raster.width(), 256);
    // A folder that cannot be read is an error.
    assert!(folder_thumbnail(dir.join("nowhere"), 100, &ThumbOptions::default()).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn new_folders_and_renaming() {
    let dir = temp("names");
    let (mut ui, mut d) = dialog(true, &dir, |_| {});
    let t = d.parts().browser.table;
    // The button, then Enter: "New folder", made and selected.
    click(&mut ui, d.parts().new_folder.unwrap());
    flush(&mut ui, &mut d);
    let nd = d.name_dialog().expect("the name dialog");
    let field = ui.children(ui.dialog_body(nd).unwrap()).unwrap()[0];
    assert_eq!(ui.text(field), Some("New folder"));
    assert_eq!(ui.focused(), Some(field));
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    assert!(flush(&mut ui, &mut d).is_none());
    assert!(dir.join("New folder").is_dir());
    assert!(d.name_dialog().is_none() && d.is_open(&ui));
    let sel = ui.selection(t).unwrap();
    assert_eq!(sel.iter().map(|&k| key_name(&dir, k)).collect::<Vec<_>>(), ["New folder"]);
    // Ctrl+Shift+N again: "New folder 2"; a name that exists keeps the dialog with a message.
    ui.focus(t).unwrap();
    shortcut(&mut ui, BK_K_N, Mods::SHIFT);
    flush(&mut ui, &mut d);
    let nd = d.name_dialog().unwrap();
    let field = ui.children(ui.dialog_body(nd).unwrap()).unwrap()[0];
    assert_eq!(ui.text(field), Some("New folder 2"));
    ui.set_text(field, "Holiday").unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    flush(&mut ui, &mut d);
    let top = *ui.dialogs().last().unwrap();
    assert!(top != nd && d.name_dialog() == Some(nd), "a message above the name dialog");
    ui.close_dialog(top, Answer::Ok.code()).unwrap();
    ui.set_text(field, "a/b").unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    flush(&mut ui, &mut d);
    let top = *ui.dialogs().last().unwrap();
    ui.close_dialog(top, Answer::Ok.code()).unwrap();
    press(&mut ui, BK_K_ESCAPE, Mods::NONE);
    flush(&mut ui, &mut d);
    assert!(d.name_dialog().is_none() && !dir.join("a").exists());
    // F2 renames the entry under the cursor (its stem selected first).
    select(&mut ui, &mut d, &dir, &["beach.qoi"]);
    ui.focus(t).unwrap();
    press(&mut ui, BK_K_F2, Mods::NONE);
    flush(&mut ui, &mut d);
    let nd = d.name_dialog().unwrap();
    let field = ui.children(ui.dialog_body(nd).unwrap()).unwrap()[0];
    assert_eq!(ui.text(field), Some("beach.qoi"));
    ui.type_text("sea");
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    flush(&mut ui, &mut d);
    assert!(dir.join("sea.qoi").is_file() && !dir.join("beach.qoi").exists());
    let sel = ui.selection(t).unwrap();
    assert_eq!(sel.iter().map(|&k| key_name(&dir, k)).collect::<Vec<_>>(), ["sea.qoi"]);
    // Onto a name that exists: refused, nothing moved.
    press(&mut ui, BK_K_F2, Mods::NONE);
    flush(&mut ui, &mut d);
    let nd = d.name_dialog().unwrap();
    let field = ui.children(ui.dialog_body(nd).unwrap()).unwrap()[0];
    ui.set_text(field, "sunset.png").unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    flush(&mut ui, &mut d);
    let top = *ui.dialogs().last().unwrap();
    ui.close_dialog(top, Answer::Ok.code()).unwrap();
    press(&mut ui, BK_K_ESCAPE, Mods::NONE);
    flush(&mut ui, &mut d);
    assert!(dir.join("sea.qoi").is_file());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn names_stay_in_the_folder_they_were_asked_in() {
    // The browser can move while a name dialog is open (the path bar, Backspace, a script): the new folder or the
    // renamed entry stays where it was asked for, never moved into the folder shown when OK is pressed.
    let dir = temp("names_moved");
    let (mut ui, mut d) = dialog(true, &dir, |_| {});
    let t = d.parts().browser.table;
    select(&mut ui, &mut d, &dir, &["beach.qoi"]);
    ui.focus(t).unwrap();
    press(&mut ui, BK_K_F2, Mods::NONE);
    flush(&mut ui, &mut d);
    let nd = d.name_dialog().unwrap();
    let field = ui.children(ui.dialog_body(nd).unwrap()).unwrap()[0];
    d.go(&mut ui, dir.join("Holiday")).unwrap();
    flush(&mut ui, &mut d);
    ui.set_text(field, "sea.qoi").unwrap();
    ui.focus(field).unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    flush(&mut ui, &mut d);
    assert!(dir.join("sea.qoi").is_file() && !dir.join("beach.qoi").exists());
    assert!(!dir.join("Holiday/sea.qoi").exists());
    d.go(&mut ui, &dir).unwrap();
    flush(&mut ui, &mut d);
    click(&mut ui, d.parts().new_folder.unwrap());
    flush(&mut ui, &mut d);
    let nd = d.name_dialog().unwrap();
    let field = ui.children(ui.dialog_body(nd).unwrap()).unwrap()[0];
    d.go(&mut ui, dir.join("Holiday")).unwrap();
    flush(&mut ui, &mut d);
    ui.set_text(field, "Made here").unwrap();
    ui.focus(field).unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    flush(&mut ui, &mut d);
    assert!(dir.join("Made here").is_dir() && !dir.join("Holiday/Made here").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_root_keeps_the_dialog_inside_it() {
    let real = temp("root");
    // The root is shown as given, even when its path goes through a link (macOS's temporary folders are under
    // /var, a link to /private/var); a link in the sandbox's own folder checks that on Linux too.
    #[cfg(unix)]
    let (dir, inner) = {
        let link = std::env::temp_dir().join(format!("bk_dialog_root_link_{}", std::process::id()));
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&real, &link).unwrap();
        (link.clone(), link.join("Holiday"))
    };
    #[cfg(not(unix))]
    let (dir, inner) = (real.clone(), real.join("Holiday"));
    let (mut ui, mut d) = dialog(true, &dir, |o| {
        o.browser.folder = None;
        o.browser.root = Some(inner.clone());
    });
    // It starts at the root; going up, `..` and a place outside it are refused, the folder kept.
    assert_eq!(d.folder(), inner);
    let p = d.parts().browser;
    ui.focus(p.table).unwrap();
    press(&mut ui, BK_K_BACKSPACE, Mods::NONE);
    pump(&mut ui, &mut d);
    assert_eq!(d.folder(), inner);
    let e = d.go(&mut ui, "..").unwrap_err();
    assert!(e.message.contains("outside the folder this browser keeps to"), "{}", e.message);
    assert!(d.go(&mut ui, &dir).is_err());
    assert_eq!(d.folder(), inner);
    // A link inside it to a folder outside is outside too.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&dir, inner.join("out")).unwrap();
        assert!(d.go(&mut ui, "out").is_err());
        assert_eq!(d.folder(), inner);
    }
    // A save typed into a folder outside is refused with a message; inside, it saves.
    let n = d.parts().name.unwrap();
    ui.set_text(n, "../escape.png").unwrap();
    ui.focus(n).unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    assert!(pump(&mut ui, &mut d).is_none());
    let top = *ui.dialogs().last().unwrap();
    ui.close_dialog(top, Answer::Ok.code()).unwrap();
    ui.set_text(n, "kept.png").unwrap();
    ui.focus(n).unwrap();
    press(&mut ui, BK_K_RETURN, Mods::NONE);
    let (path, _) = saved(pump(&mut ui, &mut d));
    assert_eq!(path, inner.join("kept.png"));
    // The options' text keeps the root.
    let o = brightkiln::imaging::browse::BrowserOptions { root: Some(inner.clone()), ..Default::default() };
    let t = o.to_text().unwrap();
    assert_eq!(brightkiln::imaging::browse::BrowserOptions::from_text(&t).unwrap().root, Some(inner));
    std::fs::remove_dir_all(&real).unwrap();
    #[cfg(unix)]
    std::fs::remove_file(&dir).unwrap();
}

#[test]
fn tab_completes_a_typed_path() {
    let dir = temp("complete");
    for n in ["photo1.png", "Photo2.png"] {
        std::fs::write(dir.join(n), b"x").unwrap();
    }
    let (mut ui, mut d) = dialog(false, &dir, |_| {});
    let f = d.parts().browser.path_field;
    shortcut(&mut ui, BK_K_L, Mods::NONE);
    flush(&mut ui, &mut d);
    let base = format!("{}/", dir.display());
    let sep = std::path::MAIN_SEPARATOR; // a folder completed ends with the system's own
    let tab = |ui: &mut Ui, d: &mut FileDialog, text: &str| {
        ui.set_text(f, text).unwrap();
        ui.focus(f).unwrap();
        press(ui, BK_K_TAB, Mods::NONE);
        flush(ui, d);
        ui.text(f).unwrap().to_string()
    };
    assert_eq!(tab(&mut ui, &mut d, &format!("{base}Ho")), format!("{base}Holiday{sep}"));
    assert_eq!(ui.focused(), Some(f), "Tab stays in the field");
    assert_eq!(tab(&mut ui, &mut d, &format!("{base}su")), format!("{base}sunset.png"));
    assert_eq!(tab(&mut ui, &mut d, &format!("{base}.s")), format!("{base}.secret.png"));
    assert_eq!(tab(&mut ui, &mut d, &format!("{base}Holiday/i")), format!("{base}Holiday/inner.png"));
    assert_eq!(tab(&mut ui, &mut d, &format!("{base}zz")), format!("{base}zz"), "no match: unchanged");
    // Several: what they share (case ignored), then a menu of them.
    assert_eq!(tab(&mut ui, &mut d, &format!("{base}ph")), format!("{base}photo"));
    assert!(d.completion_menu().is_none());
    assert_eq!(tab(&mut ui, &mut d, &format!("{base}photo")), format!("{base}photo"));
    let menu = d.completion_menu().expect("the matches as a menu");
    assert_eq!(ui.open_menus(), [menu]);
    let items: Vec<WidgetId> = ui.children(menu).unwrap().iter().copied().filter(|&w| ui.is_visible(w)).collect();
    assert_eq!(items.iter().map(|&w| ui.text(w).unwrap()).collect::<Vec<_>>(), ["photo1.png", "Photo2.png"]);
    let (x, y) = centre(ui.menu_row_rect(items[1]).unwrap());
    ui.pointer_button(1, true, x, y);
    ui.pointer_button(1, false, x, y);
    flush(&mut ui, &mut d);
    assert_eq!(ui.text(f), Some(format!("{base}Photo2.png").as_str()));
    // As finding text compares: accents however they are typed, `ß` and `ss`.
    for n in ["Cafe\u{301}.png", "Straße1.png", "STRASSE2.png"] {
        std::fs::write(dir.join(n), b"x").unwrap();
    }
    let got = tab(&mut ui, &mut d, &format!("{base}caf\u{e9}"));
    assert_eq!(brightkiln::unicode::nfc(&got), format!("{base}Caf\u{e9}.png"));
    assert_eq!(tab(&mut ui, &mut d, &format!("{base}Cafe")), format!("{base}Cafe"), "part of the accented letter");
    let got = tab(&mut ui, &mut d, &format!("{base}strass"));
    assert!([format!("{base}Straße"), format!("{base}STRASSE")].contains(&got), "{got}");
    // Relative to the folder shown.
    assert_eq!(tab(&mut ui, &mut d, "Hol"), format!("Holiday{sep}"));
    // Shift+Tab still moves the focus back.
    ui.key(BK_K_TAB, true, Mods::SHIFT);
    assert_ne!(ui.focused(), Some(f));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_state_is_kept_as_text_and_shown_again() {
    use brightkiln::imaging::browse::BrowserState;
    let dir = temp("state");
    let (mut ui, mut d) = dialog(false, &dir, |_| {});
    d.go(&mut ui, dir.join("Holiday")).unwrap();
    d.set_view(&mut ui, BrowserView::Grid).unwrap();
    d.set_sort(&mut ui, SortKey::Size.descending());
    ui.focus(d.parts().browser.grid).unwrap();
    shortcut(&mut ui, BK_K_H, Mods::NONE);
    flush(&mut ui, &mut d);
    let s = d.state(&ui);
    assert_eq!((s.view, s.sort, s.hidden), (BrowserView::Grid, SortKey::Size.descending(), true));
    assert_eq!(s.folder.as_deref(), Some(dir.join("Holiday").as_path()));
    let text = s.to_text().unwrap();
    let back = BrowserState::from_text(&text).unwrap();
    assert_eq!(back, s);
    // Another dialog shown the state.
    let (mut ui2, mut d2) = dialog(false, &dir, |_| {});
    d2.set_state(&mut ui2, &back).unwrap();
    pump(&mut ui2, &mut d2);
    assert_eq!(d2.state(&ui2), s);
    assert_eq!(d2.folder(), dir.join("Holiday"));
    // A folder gone: an error, the rest still taken.
    let gone = BrowserState { folder: Some(dir.join("nowhere")), view: BrowserView::List, ..back.clone() };
    assert!(d2.set_state(&mut ui2, &gone).is_err());
    assert_eq!(d2.view(), BrowserView::List);
    assert_eq!(d2.folder(), dir.join("Holiday"));
    assert!(BrowserState::from_text(r#"{"panes": [1, 0, 1]}"#).is_err());
    assert!(BrowserState::from_text(r#"{"view": "tiles"}"#).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

// ---- goldens (Unix: the folder sits at a fixed path) ----

#[cfg(unix)]
fn compare_golden(name: &str, s: &Surface) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.png"));
    if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, imageio::encode_png(s).unwrap()).unwrap();
        return;
    }
    let expected =
        imageio::decode(&std::fs::read(&path).unwrap_or_else(|_| panic!("missing {}", path.display()))).unwrap();
    match s.diff(&expected) {
        Some((max, _)) if max <= 4 => {}
        other => {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&out).ok();
            std::fs::write(out.join(format!("{name}.png")), imageio::encode_png(s).unwrap()).ok();
            panic!("golden mismatch for {name}: {other:?}; actual saved to target/golden-failures");
        }
    }
}

#[cfg(unix)]
#[test]
fn golden_dialogs() {
    let dir = folder(Path::new("/tmp/brightkiln-golden-dialog"));
    for (scale, tag) in [(1.0f32, "1"), (2.0, "2")] {
        for (save, grid) in [(false, false), (true, true)] {
            let mut ui = Ui::new((960.0 * scale) as u32, (640.0 * scale) as u32);
            ui.set_scale(scale).unwrap();
            let mut o = options(save, &dir);
            o.browser.system_places = Some(system(Path::new("/tmp")));
            let mut d = FileDialog::new(&mut ui, o).unwrap();
            d.open(&mut ui).unwrap();
            if grid {
                d.set_view(&mut ui, BrowserView::Grid).unwrap();
            }
            pump(&mut ui, &mut d);
            select(&mut ui, &mut d, &dir, &["portrait.png"]);
            pump(&mut ui, &mut d);
            let mut s = Surface::new(ui.viewport().0, ui.viewport().1);
            s.fill(brightkiln::Color::new(16, 18, 26, 255));
            ui.draw(&mut s);
            let kind = if save { "save_grid" } else { "open_list" };
            compare_golden(&format!("browse_dialog_{kind}_{tag}"), &s);
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 0.36: files dragged from the table and the grid, several at once; the dialog stays open and as it was.
#[test]
fn files_are_dragged_out() {
    let dir = temp("drag_out");
    let (mut ui, mut d) = dialog(false, &dir, |_| ());
    let drag = |ui: &mut Ui, d: &mut FileDialog, from: (i32, i32)| {
        ui.pointer_moved(from.0, from.1);
        ui.pointer_button(1, true, from.0, from.1);
        ui.pointer_moved(from.0 + 12, from.1 + 9);
        pump(ui, d);
        let got = d.take_drag();
        assert!(d.take_drag().is_empty(), "given once");
        ui.pointer_button(1, false, from.0 + 12, from.1 + 9);
        got
    };
    let row = |ui: &mut Ui, view: WidgetId, i: usize| {
        let k = ui.view_row_at(view, i).unwrap();
        let r = ui.rect(view).unwrap();
        // the first point of the view on the row, a little further in
        (r.y..r.y + r.h)
            .step_by(4)
            .flat_map(|y| (r.x..r.x + r.w).step_by(8).map(move |x| (x, y)))
            .find(|&(x, y)| ui.view_row_at_point(view, x, y) == Some(k))
            .map(|(x, y)| (x + 24, y + 5))
            .unwrap()
    };
    let table = d.parts().browser.table;
    let at = row(&mut ui, table, 2);
    assert_eq!(drag(&mut ui, &mut d, at), [dir.join("portrait.png")]);
    // several selected: all of them, from any
    let keys: Vec<u64> = [0, 1, 3].map(|i| ui.view_row_at(table, i).unwrap()).to_vec();
    ui.set_selection(table, &keys).unwrap();
    let at = row(&mut ui, table, 1);
    let all = ["Holiday", "beach.qoi", "sunset.png"].map(|n| dir.join(n));
    assert_eq!(drag(&mut ui, &mut d, at), all);
    assert_eq!(ui.selection(table).unwrap().len(), 3);
    // a click on one of them selects it alone
    ui.pointer_button(1, true, at.0, at.1);
    assert_eq!(ui.selection(table).unwrap().len(), 3);
    ui.pointer_button(1, false, at.0, at.1);
    pump(&mut ui, &mut d);
    assert_eq!(ui.selection(table).unwrap(), [keys[1]]);
    assert!(d.take_drag().is_empty() && d.is_open(&ui));
    // the grid
    shortcut(&mut ui, BK_K_2, Mods::NONE);
    ui.set_modifiers(Mods::NONE);
    pump(&mut ui, &mut d);
    let grid = d.parts().browser.grid;
    let at = row(&mut ui, grid, 3);
    assert_eq!(drag(&mut ui, &mut d, at), [dir.join("sunset.png")]);
    std::fs::remove_dir_all(&dir).unwrap();
}
