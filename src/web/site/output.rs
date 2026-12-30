//! Writing a site: the sitemap, the search index, and the files.

use std::collections::BTreeSet;
use std::path::Path;

use super::check::Report;
use super::make::{Made, Plan};
use super::{address, walk, words, Content, Site};
use crate::data::{DataError, Document, Kind, Node, Value, WriteOptions};

/// The file that says what a build wrote.
const LIST: &str = ".brightkiln-site";
/// The most pages that a sitemap may have.
const MAX_IN_MAP: usize = 50_000;
/// How many problems an error tells.
const TOLD: usize = 100;

/// What [`Site::build`] did.
#[derive(Clone, Debug)]
pub struct Built {
    /// How many pages the site has.
    pub pages: usize,
    /// How many files it has, pages among them.
    pub files: usize,
    /// How many of them were not there before, or were other than now.
    pub written: usize,
    /// How many of an earlier build were taken away.
    pub removed: usize,
    /// What following the links found; there are no problems in it.
    pub report: Report,
}

pub(super) fn is_date(text: &str) -> bool {
    let b = text.as_bytes();
    let number = |from: usize, to: usize| text.get(from..to).and_then(|t| t.parse::<u32>().ok()).unwrap_or(0);
    let digits = b.len() == 10
        && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() });
    let (year, month) = (number(0, 4), number(5, 7));
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => 0,
    };
    digits && (1..=days).contains(&number(8, 10))
}

/// A file to be written.
enum Source<'a> {
    Text(&'a str),
    Made(String),
    Content(&'a Content),
}

pub(super) fn build(site: &Site, folder: &Path) -> Result<Built, DataError> {
    let Made { plan, pages, report } = site.make()?;
    if !report.problems.is_empty() {
        let n = report.problems.len();
        let mut text = format!("the site has {n} problem{}, so nothing is written:", if n == 1 { "" } else { "s" });
        for p in report.problems.iter().take(TOLD) {
            text.push_str(&format!("\n{p}"));
        }
        if n > TOLD {
            text.push_str(&format!("\nand {} more", n - TOLD));
        }
        return Err(DataError::plain(text));
    }
    let mut files: Vec<(String, Source)> = Vec::new();
    files.extend(site.pages.iter().zip(&pages).map(|(p, html)| (address::file(&p.address), Source::Text(html))));
    files.extend(site.files.iter().map(|f| (f.address.clone(), Source::Content(&f.content))));
    if let Some(to) = &site.search {
        files.push((to.clone(), Source::Made(search(&plan)?)));
    }
    if let Some(to) = &site.sitemap {
        files.extend(sitemap(site, to).into_iter().map(|(a, t)| (a, Source::Made(t))));
    }

    let io = |path: &Path, e: std::io::Error| DataError::io(format!("{}: {e}", path.display()));
    std::fs::create_dir_all(folder).map_err(|e| io(folder, e))?;
    let list = folder.join(LIST);
    let before: BTreeSet<String> = match std::fs::read_to_string(&list) {
        // (a list that something else changed takes away nothing outside the folder)
        Ok(t) => t.lines().filter(|l| address::check(l, false).is_ok()).map(String::from).collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if std::fs::read_dir(folder).map_err(|e| io(folder, e))?.next().is_some() {
                let why = "holds things that are not a site's: give an empty or new folder";
                return Err(DataError::plain(format!("{} {why}", folder.display())));
            }
            BTreeSet::new()
        }
        Err(e) => return Err(io(&list, e)),
    };
    let now: BTreeSet<String> = files.iter().map(|(a, _)| a.clone()).collect();
    let write_list = |names: &mut dyn Iterator<Item = &String>| {
        let text: String = names.map(|n| format!("{n}\n")).collect();
        std::fs::write(&list, text).map_err(|e| io(&list, e))
    };
    // (both, until all is written: a build that is stopped is taken up by the next)
    write_list(&mut before.union(&now))?;
    let mut built = Built { pages: pages.len(), files: files.len(), written: 0, removed: 0, report };
    for old in before.difference(&now) {
        let path = place(folder, old);
        match std::fs::remove_file(&path) {
            Ok(()) => built.removed += 1,
            Err(_) if !path.is_file() => {}
            Err(e) => return Err(io(&path, e)),
        }
        // (the folders it was in, as far as they are empty)
        let folders = old.match_indices('/').rev().map(|(i, _)| place(folder, &old[..i]));
        folders.map_while(|f| std::fs::remove_dir(f).ok()).for_each(drop);
    }
    for (name, source) in &files {
        let bytes = match source {
            Source::Text(t) => t.as_bytes().to_vec(),
            Source::Made(t) => t.as_bytes().to_vec(),
            Source::Content(c) => c.read()?,
        };
        let path = place(folder, name);
        let same = std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64)
            && std::fs::read(&path).is_ok_and(|b| b == bytes);
        if !same {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| io(parent, e))?;
            }
            std::fs::write(&path, bytes).map_err(|e| io(&path, e))?;
            built.written += 1;
        }
    }
    write_list(&mut now.iter())?;
    Ok(built)
}

fn place(folder: &Path, address: &str) -> std::path::PathBuf {
    address.split('/').fold(folder.to_path_buf(), |p, part| p.join(part))
}

fn sitemap(site: &Site, to: &str) -> Vec<(String, String)> {
    const START: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
    const SPACE: &str = "http://www.sitemaps.org/schemas/sitemap/0.9";
    let escaped =
        |url: String| url.replace('&', "&amp;").replace('\'', "&apos;").replace('<', "&lt;").replace('>', "&gt;");
    let pages: Vec<_> = site.pages.iter().filter(|p| p.in_sitemap).collect();
    let map = |pages: &[&super::SitePage]| {
        let mut out = format!("{START}<urlset xmlns=\"{SPACE}\">\n");
        for p in pages {
            let changed = p.changed.as_ref().map_or(String::new(), |d| format!("<lastmod>{d}</lastmod>"));
            out.push_str(&format!("<url><loc>{}</loc>{changed}</url>\n", escaped(site.url(&p.address))));
        }
        out + "</urlset>\n"
    };
    if pages.len() <= MAX_IN_MAP {
        return vec![(to.to_string(), map(&pages))];
    }
    let (name, ending) = to.rsplit_once('.').unwrap_or((to, "xml"));
    let mut files = vec![(to.to_string(), format!("{START}<sitemapindex xmlns=\"{SPACE}\">\n"))];
    for (i, part) in pages.chunks(MAX_IN_MAP).enumerate() {
        let part_name = format!("{name}-{}.{ending}", i + 1);
        files[0].1.push_str(&format!("<sitemap><loc>{}</loc></sitemap>\n", escaped(site.url(&part_name))));
        files.push((part_name, map(part)));
    }
    files[0].1.push_str("</sitemapindex>\n");
    files
}

/// Elements whose text is part of the line around them.
const IN_LINE: [&str; 24] = [
    "a", "abbr", "b", "bdi", "bdo", "cite", "code", "data", "del", "dfn", "em", "i", "ins", "kbd", "mark", "q", "s",
    "samp", "small", "span", "strong", "sub", "sup", "u",
];

/// Whether what is in it is for people who search: not code, scripts or pictures.
fn is_prose(n: &Node) -> bool {
    let left_out = |e: &str| {
        matches!(e, "pre" | "script" | "style" | "template" | "svg" | "nav" | "noscript" | "textarea" | "title")
    };
    !(n.kind() == Kind::Element && n.name().is_some_and(left_out)) && n.attr("hidden").is_none()
}

fn search(plan: &Plan) -> Result<String, DataError> {
    let mut entries: Vec<Value> = Vec::new();
    for (page, body) in plan.site.pages.iter().zip(&plan.bodies).filter(|(p, _)| p.in_search) {
        let mut add = |heading: &str, address: String, text: &str| {
            let parts = [page.title.as_str(), heading, &address, &words(text)];
            entries.push(Value::Array(parts.map(|p| Value::String(p.to_string())).to_vec()));
        };
        let own = address::encoded(&page.address);
        let mut headings = body.headings.iter();
        // The heading that the text belongs to, and the text. (A first `<h1>` is the page's title.)
        let (mut heading, mut to, mut text) = (page.title.clone(), own.clone(), String::new());
        let (mut in_heading, mut started) = (false, false);
        walk(&body.doc, is_prose, |n, left| {
            if n.kind() == Kind::Element {
                let id = n.attr("id").filter(|_| super::make::is_heading(&n).is_some());
                if let Some(id) = id {
                    in_heading = !left;
                    if left {
                        return;
                    }
                    let Some(h) = headings.by_ref().find(|h| h.id == id) else { return };
                    if h.level == 1 && !started && words(&text).is_empty() {
                        heading.clone_from(&h.text);
                    } else {
                        add(&heading, std::mem::take(&mut to), &text);
                        text.clear();
                        heading.clone_from(&h.text);
                        to = format!("{own}#{}", address::encoded(id));
                    }
                    started = true;
                } else if n.name().is_some_and(|e| !IN_LINE.contains(&e)) {
                    text.push(' ');
                }
            } else if let (Some(t), false, false) = (n.as_str(), in_heading, left) {
                text.push_str(t);
            }
        });
        add(&heading, to, &text);
    }
    let doc = Document::from_value(&Value::Array(entries))?;
    doc.to_json(doc.root(), &WriteOptions::compact())
}
