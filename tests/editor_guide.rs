//! The editor guide's app chapter and the tutorials' editor chapters are tested here, so they cannot go stale: the
//! guide names every app script word, every widget name and every command, its menus' tables match the app's
//! menus and shortcuts, and its scripts (`app-script` blocks) run; each tutorial's scripts put together are the demo
//! script, and their screenshots (`docs/images/editor`) are what the demo draws, byte for byte. `BK_BLESS=1` writes
//! the screenshots again instead of comparing them.

#[allow(dead_code)] // the example's `main` and usage text are not called from here
#[path = "../demos/editor/image_editor.rs"]
mod image_editor;

use brightkiln::editor::{run_script, App, AppOptions, ScriptOptions, SCRIPT_HEADER};
use brightkiln::ui::{CommandId, Platform, Ui, WidgetId, WidgetKind};
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    fs::read_to_string(root().join(rel)).unwrap()
}

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bk_editor_guide_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    d
}

/// The guide's app chapter: from `## The app` to the next chapter.
fn app_chapter() -> String {
    let g = read("docs/editor.md");
    let start = g.find("\n## The app\n").expect("the guide has a chapter \"The app\"");
    let rest = &g[start + 1..];
    let end = rest[3..].find("\n## ").map_or(rest.len(), |e| e + 4);
    rest[..end].to_string()
}

/// The tutorial in Python, Rust and C.
const TUTORIALS: [&str; 3] = ["docs/tutorial.md", "docs/tutorial-rust.md", "docs/tutorial-c.md"];

/// A tutorial's editor chapter, whatever its number is.
fn tutorial_chapter(doc: &str) -> String {
    let t = read(doc);
    let title = t.find(". An image editor\n").expect("the tutorial has a chapter \"An image editor\"");
    let start = t[..title].rfind("\n## ").expect("the chapter's title is a heading");
    let rest = &t[start + 1..];
    let end = rest[3..].find("\n## ").map_or(rest.len(), |e| e + 4);
    rest[..end].to_string()
}

/// The bodies of the fenced blocks tagged `app-script`.
fn script_blocks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for line in text.lines() {
        match &mut cur {
            None if line.trim_end() == "```app-script" => cur = Some(String::new()),
            None => {}
            Some(_) if line.trim_end() == "```" => out.push(cur.take().unwrap_or_default()),
            Some(b) => {
                b.push_str(line);
                b.push('\n');
            }
        }
    }
    assert!(cur.is_none(), "an app-script block is not closed");
    out
}

/// A script's lines that do something: comments and blank lines left out, trailing comments cut.
fn script_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| {
            // a `#` outside a string starts a comment
            let mut quoted = false;
            let mut esc = false;
            let mut cut = l.len();
            for (i, c) in l.char_indices() {
                if esc {
                    esc = false;
                } else if quoted && c == '\\' {
                    esc = true;
                } else if c == '"' {
                    quoted = !quoted;
                } else if c == '#' && !quoted {
                    cut = i;
                    break;
                }
            }
            l[..cut].trim().to_string()
        })
        .filter(|l| !l.is_empty())
        .collect()
}

/// Menu text as shown: a single `&` (a mnemonic) dropped, `&&` one `&`.
fn shown(t: &str) -> String {
    let mut s = String::new();
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        if c == '&' {
            if it.peek() == Some(&'&') {
                it.next();
                s.push('&');
            }
        } else {
            s.push(c);
        }
    }
    s
}

/// A command's first shortcut as the menus show it on Windows and Linux, and on the Mac.
fn shortcut(ui: &Ui, c: CommandId) -> (String, String) {
    match ui.shortcuts(c).unwrap().first() {
        Some((ch, _)) => (ch.label(Platform::Other), ch.label(Platform::Mac)),
        None => (String::new(), String::new()),
    }
}

/// The guide's table rows for a menu and its submenus: `| Item | `command` | Ctrl | Cmd |` (a submenu's items as
/// `Sub > Item`); the recent files' items, which have no command name, are left out.
fn menu_rows(ui: &Ui, menu: WidgetId, prefix: &str, out: &mut Vec<String>) {
    for &c in ui.children(menu).unwrap_or(&[]) {
        match ui.kind(c) {
            Some(WidgetKind::Menu) => {
                let p = format!("{prefix}{} > ", shown(ui.text(c).unwrap_or("")));
                menu_rows(ui, c, &p, out);
            }
            Some(WidgetKind::MenuItem) => {
                let cmd = ui.menu_item_command(c).unwrap();
                let Some(name) = ui.command_name(cmd) else { continue };
                let (other, mac) = shortcut(ui, cmd);
                out.push(format!("| {prefix}{} | `{name}` | {other} | {mac} |", shown(ui.text(c).unwrap_or(""))));
            }
            _ => {}
        }
    }
}

fn app() -> App {
    let mut a = App::new(AppOptions { platform: Platform::Other, threads: 2, ..Default::default() }).unwrap();
    a.frame(0.0);
    a
}

/// Each menu's title and its rows.
fn menus(a: &App) -> Vec<(String, Vec<String>)> {
    let ui = a.ui();
    let bar = a.parts().menu_bar;
    let mut out = Vec::new();
    for &m in ui.children(bar).unwrap_or(&[]) {
        let mut rows = Vec::new();
        menu_rows(ui, m, "", &mut rows);
        out.push((shown(ui.text(m).unwrap_or("")), rows));
    }
    out
}

#[test]
fn the_guide_tables_every_menu_item_with_its_command_and_shortcut() {
    let a = app();
    let all = menus(&a);
    let titles: Vec<&str> = all.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(titles, ["File", "Edit", "Image", "Layer", "Select", "Filter", "View", "Tools", "Window"]);
    if std::env::var_os("BK_PRINT_MENUS").is_some() {
        for (t, rows) in &all {
            println!("### {t}\n");
            println!("| Item | Command | Windows, Linux | Mac |\n| --- | --- | --- | --- |");
            for r in rows {
                println!("{r}");
            }
            println!();
        }
    }
    let chapter = app_chapter();
    let mut missing = Vec::new();
    for (_, rows) in &all {
        for r in rows {
            if !chapter.lines().any(|l| l == r) {
                missing.push(r.clone());
            }
        }
    }
    assert!(missing.is_empty(), "rows the guide's menu tables lack (or show differently):\n{}", missing.join("\n"));
    // and no row in the guide names a command the menus do not hold
    let rows: Vec<&String> = all.iter().flat_map(|(_, r)| r).collect();
    for l in chapter.lines().filter(|l| l.starts_with("| ") && l.contains(" | `") && l.matches(" | ").count() == 3) {
        assert!(rows.iter().any(|r| r.as_str() == l), "a menu row the app does not have: {l}");
    }
}

#[test]
fn the_guide_names_every_command_widget_and_script_word() {
    let a = app();
    let chapter = app_chapter();
    let ui = a.ui();
    let mut missing = Vec::new();
    for i in 1..=ui.command_count() as u32 {
        if let Some(n) = ui.command_name(CommandId(i)) {
            if !chapter.contains(&format!("`{n}`")) {
                missing.push(format!("command {n}"));
            }
        }
    }
    let names = a.widget_names();
    assert!(names.len() > 40, "{names:?}");
    for n in names {
        // the toolbox's buttons may be named together as `tools.<tool>` beside the list of tools
        let tool = n.strip_prefix("tools.").map(|t| format!("`tool.{t}`"));
        if !chapter.contains(&format!("`{n}`")) && !tool.is_some_and(|t| chapter.contains(&t)) {
            missing.push(format!("widget {n}"));
        }
    }
    assert!(chapter.contains("`tools.<tool>`"));
    for part in [
        "dialog",
        "preview",
        "status",
        "graph",
        "channel",
        "width",
        "height",
        "keep",
        "choice",
        "angle",
        "name",
        "picker",
        "resolution",
        "16_bits",
        "transparent",
        "text",
        "family",
        "size",
        "bold",
        "italic",
        "underline",
        "strikethrough",
        "color",
        "clear",
        "find",
        "find.query",
        "find.count",
        "find.previous",
        "find.next",
        "find.close",
        "find.match_case",
        "find.whole_word",
        "find.in_selection",
        "find.replacement",
        "find.replace",
        "find.replace_all",
    ] {
        if !chapter.contains(&format!("`dialog.{part}`")) {
            missing.push(format!("dialog part {part}"));
        }
    }
    // the script words: the arms of `step` and `target` in the script module
    let src = read("src/editor/script.rs");
    let mut words = Vec::new();
    for l in src.lines() {
        let t = l.trim_start();
        if !t.starts_with('"') || !t.contains("=>") {
            continue;
        }
        let head = &t[..t.find("=>").unwrap()];
        for w in head.split('|') {
            let w = w.trim().trim_matches('"');
            if !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase()) {
                words.push(w.to_string());
            }
        }
    }
    for w in ["size", "open", "command", "set", "answer", "key", "type", "click", "double", "press", "release"] {
        assert!(words.iter().any(|x| x == w), "the script module's words were not found: {words:?}");
    }
    assert!(words.len() >= 20, "{words:?}");
    for w in words {
        // as a word of its own, or starting a line's form (`size W H`)
        if !chapter.contains(&format!("`{w}`")) && !chapter.contains(&format!("`{w} ")) {
            missing.push(format!("script word {w}"));
        }
    }
    assert!(chapter.contains(SCRIPT_HEADER));
    assert!(missing.is_empty(), "the guide's app chapter does not name: {missing:?}");
}

#[test]
fn the_guides_app_scripts_run() {
    let blocks = script_blocks(&app_chapter());
    assert!(!blocks.is_empty(), "the guide's app chapter has an app-script block");
    assert_eq!(blocks.iter().filter(|b| b.contains("card.bkimage")).count(), 1, "the worked script");
    for (i, b) in blocks.iter().enumerate() {
        let out = temp(&format!("block{i}"));
        let mut o = ScriptOptions { out: out.clone(), ..Default::default() };
        o.app.threads = 2;
        o.app.system_places = Some(Vec::new());
        let r = run_script(b, &o).unwrap_or_else(|e| panic!("the guide's app script {i}: {e}"));
        assert_eq!(r.lines, script_lines(b).len() - 1, "every line ran");
        for s in &r.screenshots {
            assert!(s.is_file());
        }
        // what the worked script says it writes
        if b.contains("card.bkimage") {
            assert!(r.quit, "{:?}", r.notes);
            for f in ["card.bkimage", "card.png", "card-shot.png", "settings/settings.txt", "settings/layout.txt"] {
                assert!(out.join(f).is_file(), "{f}");
            }
            let doc = brightkiln::imaging::doc::open(out.join("card.bkimage"), &Default::default()).unwrap();
            assert_eq!((doc.document.width(), doc.document.height()), (240, 160));
            assert_eq!(doc.document.layers().len(), 3);
        }
        // the Text dialog's
        if b.contains("dialog.underline") {
            assert_eq!(r.screenshots.len(), 1);
            assert!(!r.notes.iter().any(|n| n.contains("Text:") || n.contains("Text |")), "{:?}", r.notes);
        }
        let _ = fs::remove_dir_all(&out);
    }
}

#[test]
fn the_tutorials_scripts_are_the_demo_script() {
    let demo = script_lines(&read("demos/editor/image_editor.txt"));
    for doc in TUTORIALS {
        let blocks = script_blocks(&tutorial_chapter(doc));
        assert!(blocks.len() >= 6, "{doc}: the chapter builds the picture in steps");
        let joined: Vec<String> = blocks.iter().flat_map(|b| script_lines(b)).collect();
        assert_eq!(joined, demo, "{doc}: the script steps, put together, are demos/editor/image_editor.txt");
    }
}

/// The screenshots the tutorial shows, by name.
fn shots(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "png"))
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), fs::read(&p).unwrap()))
        .collect();
    v.sort();
    v
}

#[test]
fn the_tutorials_screenshots_are_what_the_demo_draws() {
    let out = temp("shots");
    let r = image_editor::scripted(&out, 2).unwrap();
    assert!(r.quit, "{:?}", r.notes);
    let images = root().join("docs/images/editor");
    let made: Vec<(String, Vec<u8>)> = r
        .screenshots
        .iter()
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), fs::read(p).unwrap()))
        .collect();
    if std::env::var_os("BK_BLESS").is_some() {
        let _ = fs::remove_dir_all(&images);
        fs::create_dir_all(&images).unwrap();
        for (n, b) in &made {
            fs::write(images.join(n), b).unwrap();
        }
    }
    let mut sorted = made.clone();
    sorted.sort();
    let kept = shots(&images);
    let names = |v: &[(String, Vec<u8>)]| v.iter().map(|x| x.0.clone()).collect::<Vec<_>>();
    assert_eq!(
        names(&kept),
        names(&sorted),
        "docs/images/editor holds the demo's screenshots (BK_BLESS=1 writes them)"
    );
    for ((n, a), (_, b)) in sorted.iter().zip(&kept) {
        assert!(a == b, "{n} differs from docs/images/editor/{n} (BK_BLESS=1 writes it again)");
    }
    // and the tutorials show each one
    for doc in TUTORIALS {
        let chapter = tutorial_chapter(doc);
        for (n, _) in &kept {
            assert!(chapter.contains(&format!("](images/editor/{n})")), "{doc} does not show {n}");
        }
    }
    let _ = fs::remove_dir_all(&out);
}
