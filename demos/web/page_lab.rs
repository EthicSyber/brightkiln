//! page_lab: a web page read, searched, checked, changed and written, with no window.
//!
//! ```text
//! cargo run --release --example page_lab -- OUT_FOLDER [PAGE BASE_URL]
//! ```
//!
//! It reads `page.html` beside it, a small page as people write them: in an old encoding, with tags left open, a script and
//! addresses that are wrong. It lists what is wrong with it and its headings (`read.txt`), its links as whole addresses
//! (`links.txt`), its style rules with what each matches (`styles.txt`) and its tags, read as a stream (`tags.txt`). Then it cleans
//! the page: no scripts, a list of contents, whole links, UTF-8; and writes it as HTML, XML and brightkiln's binary
//! form (`clean.html`, `clean.xml`, `clean.bin`). Last come the page's text in other encodings (`encodings.txt`) and addresses as
//! browsers read them (`addresses.txt`). Everything goes into OUT_FOLDER (made if missing), with `summary.txt`. Give another page
//! and its address to try it on that. `page_lab.py` (Python) and `page_lab.c` (C) do the same work and write the same files, byte
//! for byte (`python/tests/test_page_lab.py` checks it).

use brightkiln::data::{
    Document, HtmlEvent, HtmlNamespace, HtmlOptions, HtmlQuirks, HtmlReader, Node, NodeId, ReadOptions, Step, Value,
    WriteOptions,
};
use brightkiln::web::css::{components_to_string, CssOptions, Item, Rule, Selector, StyleSheet};
use brightkiln::web::encoding::Encoding;
use brightkiln::web::url::{percent_encode, Host, Url, UrlOptions};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const BASE: &str = "https://kiln.example/index.html";

fn write(out: &Path, name: &str, content: &[u8]) -> Result<(), String> {
    fs::write(out.join(name), content).map_err(|e| format!("{name}: {e}"))
}

/// Any error as its text.
fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The text with every run of spaces and line ends as one space.
fn words(text: &str) -> String {
    text.split([' ', '\n', '\t', '\r']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Pages that do not say their encoding are in the one most old pages are in.
fn options() -> ReadOptions {
    let html = HtmlOptions { fallback: Encoding::Windows1252, max_errors: 100, ..HtmlOptions::default() };
    ReadOptions { html, ..ReadOptions::default() }
}

/// The page as a browser reads it, what is wrong with it, and its headings.
fn read(out: &Path, page: &[u8], lines: &mut Vec<String>) -> Result<Document, String> {
    let (doc, report) = Document::read_html_report(page, &options()).map_err(text)?;
    let title = doc.query("title").map_err(text)?.map_or("none".to_string(), |t| words(&t.text_content()));
    let quirks = match doc.html_quirks() {
        HtmlQuirks::No => "no",
        HtmlQuirks::Limited => "limited",
        HtmlQuirks::Full => "full",
    };
    let mut t = format!("title: {title}\nencoding: {}, {} bad byte sequences\n", report.encoding, report.decode_errors);
    let _ = writeln!(t, "quirks: {quirks}");
    for e in &report.errors {
        let _ = writeln!(t, "line {}, column {}: {}", e.pos.line, e.pos.column, e.code);
    }
    let headings = doc.query_all("h1, h2, h3").map_err(text)?;
    for h in &headings {
        let _ = writeln!(t, "{} on line {}: {}", h.name().unwrap_or(""), h.pos().line, words(&h.text_content()));
    }
    write(out, "read.txt", t.as_bytes())?;
    lines.push(format!("read: {}, {} errors, {} headings", report.encoding, report.errors.len(), headings.len()));
    Ok(doc)
}

/// Every link as a whole address, for people and for programs.
fn links(out: &Path, doc: &Document, address: &str, lines: &mut Vec<String>) -> Result<Url, String> {
    let page = Url::parse(address).map_err(text)?;
    // Relative links go by the page's <base>, if it has one.
    let base = match doc.query("base[href]").map_err(text)? {
        Some(b) => page.join(b.attr("href").unwrap_or("")).map_err(text)?,
        None => page.clone(),
    };
    let (mut t, mut bad) = (format!("base: {base}\n"), 0);
    let found = doc.query_all("a[href]").map_err(text)?;
    for a in &found {
        let _ = writeln!(t, "line {}: {}", a.pos().line, words(&a.text_content()));
        let url = match base.join(a.attr("href").unwrap_or("")) {
            Ok(url) => url,
            Err(e) => {
                bad += 1;
                let _ = writeln!(t, "  bad: {}", e.code);
                continue;
            }
        };
        let kind = match (url.origin() == page.origin(), url.is_special()) {
            (true, _) => "here",
            (_, true) => "elsewhere",
            _ => "no page",
        };
        let _ = writeln!(t, "  {kind}: {url}");
        if url.to_display() != url.to_string() {
            let _ = writeln!(t, "  shown as: {}", url.to_display());
        }
        for (name, value) in url.params().pairs {
            let _ = writeln!(t, "  asks {name} = {value}");
        }
    }
    write(out, "links.txt", t.as_bytes())?;
    lines.push(format!("links: {}, {bad} bad", found.len()));
    Ok(base)
}

/// The rules in the page's style sheets, with what each selector matches.
fn styles(out: &Path, doc: &Document, lines: &mut Vec<String>) -> Result<(), String> {
    let (mut t, mut rules, mut errors) = (String::new(), 0, 0);
    for style in doc.query_all("style").map_err(text)? {
        let opts = CssOptions { max_errors: 100, ..CssOptions::default() };
        let sheet = StyleSheet::parse_with(&style.text_content(), &opts).map_err(text)?;
        // Rules can hold rules (@media, nesting): a list of what is still to do, the next one last.
        let mut work: Vec<(&Rule, usize)> = sheet.rules.iter().rev().map(|r| (r, 0)).collect();
        while let Some((rule, depth)) = work.pop() {
            let pad = "  ".repeat(depth);
            let prelude = words(&components_to_string(&rule.prelude));
            rules += 1;
            if let Some(at) = &rule.at {
                let _ = writeln!(t, "{pad}@{at} {prelude}");
            } else if prelude.starts_with('&') {
                let _ = writeln!(t, "{pad}{prelude} (nested)");
            } else if let Ok(selector) = Selector::parse(&prelude) {
                let s = selector.specificities().into_iter().max().unwrap_or_default();
                let count = doc.node(doc.root()).map_or(0, |root| selector.query_all(root).len());
                let _ = writeln!(t, "{pad}{selector} ({},{},{}): {count} elements", s.ids, s.classes, s.types);
            } else {
                // Not CSS, or newer than what this version knows: browsers leave such rules out.
                let _ = writeln!(t, "{pad}{prelude} (no selector)");
            }
            let inside = rule.block.as_ref().map_or(&[][..], |b| &b.items);
            for item in inside {
                if let Item::Declaration(d) = item {
                    let value = d.text.clone().unwrap_or_else(|| components_to_string(&d.value));
                    let _ = writeln!(t, "{pad}  {}: {value}", d.name);
                }
            }
            work.extend(inside.iter().rev().filter_map(|i| match i {
                Item::Rule(r) => Some((r, depth + 1)),
                Item::Declaration(_) => None,
            }));
        }
        for e in &sheet.errors {
            errors += 1;
            let _ = writeln!(t, "line {}: {}", style.pos().line + e.pos.line - 1, e.code);
        }
    }
    write(out, "styles.txt", t.as_bytes())?;
    lines.push(format!("styles: {rules} rules, {errors} errors"));
    Ok(())
}

/// How many of each tag, from a stream: the page is never whole in memory.
fn tags(out: &Path, page: &[u8], lines: &mut Vec<String>) -> Result<(), String> {
    let (mut counts, mut texts) = (BTreeMap::<String, usize>::new(), 0);
    let mut reader = HtmlReader::new(&options());
    let mut pieces = page.chunks(64);
    loop {
        match reader.next().map_err(text)? {
            Step::Event(HtmlEvent::Start { name, .. }, _) => *counts.entry(name).or_default() += 1,
            Step::Event(HtmlEvent::Text(t), _) => texts += t.len(),
            Step::Event(..) => {}
            Step::NeedMore => match pieces.next() {
                Some(p) => reader.feed(p).map_err(text)?,
                None => reader.finish(),
            },
            Step::End => break,
        }
    }
    let mut t: String = counts.iter().map(|(name, n)| format!("{name} {n}\n")).collect();
    let _ = writeln!(t, "text: {texts} bytes");
    write(out, "tags.txt", t.as_bytes())?;
    lines.push(format!("tags: {} of {} kinds", counts.values().sum::<usize>(), counts.len()));
    Ok(())
}

fn ids(found: Vec<Node>) -> Vec<NodeId> {
    found.iter().map(|n| n.id()).collect()
}

/// The page without scripts, with a list of contents and whole links, in three formats. (To show pages from people you do not
/// trust, keep a list of what is allowed instead, and leave out everything else.)
fn clean(out: &Path, doc: &mut Document, base: &Url, lines: &mut Vec<String>) -> Result<(), String> {
    let (scripts, mut handlers) = (ids(doc.query_all("script").map_err(text)?), 0);
    for &s in &scripts {
        doc.remove(s).map_err(text)?;
    }
    for id in ids(doc.query_all("*").map_err(text)?) {
        let names = doc.node(id).into_iter().flat_map(|n| n.attrs().map(|(name, _)| name));
        let names: Vec<String> = names.filter(|n| n.starts_with("on")).map(str::to_string).collect();
        for name in names {
            doc.remove_attr(id, &name).map_err(text)?;
            handlers += 1;
        }
    }
    for id in ids(doc.query_all("meta[charset]").map_err(text)?) {
        doc.set_attr(id, "charset", "utf-8").map_err(text)?; // what it will be written in
    }
    for id in ids(doc.query_all("a[href], img[src]").map_err(text)?) {
        let Some(node) = doc.node(id) else { continue };
        let is_link = node.name() == Some("a");
        let name = if is_link { "href" } else { "src" };
        let url = base.join(node.attr(name).unwrap_or("")).ok().filter(|u| u.scheme() != "javascript");
        let Some(url) = url else {
            doc.remove_attr(id, name).map_err(text)?;
            continue;
        };
        doc.set_attr(id, name, &url.to_string()).map_err(text)?;
        if is_link && url.is_special() && url.origin() != base.origin() {
            doc.set_attr(id, "rel", "noopener").map_err(text)?;
        }
    }
    for id in ids(doc.query_all("base").map_err(text)?) {
        doc.remove(id).map_err(text)?; // the links are whole now, and those to a place in the page must not go by it
    }
    let headings = ids(doc.query_all("h2").map_err(text)?);
    let body = doc.query("body").map_err(text)?.map(|b| b.id());
    if let (Some(body), false) = (body, headings.is_empty()) {
        let attrs = vec![("class".to_string(), "contents".to_string())];
        let nav = Value::HtmlElement { namespace: HtmlNamespace::Html, name: "nav".into(), attrs, children: vec![] };
        let nav = doc.push(body, nav).map_err(text)?;
        let list = format!("<ol>{}</ol>", "<li><a></a>".repeat(headings.len()));
        doc.set_inner_html(nav, &list, &ReadOptions::default()).map_err(text)?;
        let links = ids(doc.node(nav).map_or(Ok(vec![]), |n| n.query_all("a")).map_err(text)?);
        for (n, (&h, a)) in headings.iter().zip(links).enumerate() {
            if doc.node(h).is_some_and(|h| h.attr("id").is_none()) {
                doc.set_attr(h, "id", &format!("part-{}", n + 1)).map_err(text)?;
            }
            let Some(heading) = doc.node(h) else { continue };
            let link = format!("#{}", percent_encode(heading.attr("id").unwrap_or("")));
            let label = words(&heading.text_content());
            doc.set_attr(a, "href", &link).map_err(text)?;
            doc.push(a, label).map_err(text)?; // as a text, which is escaped as it is written
        }
    }
    // Texts that are side by side now become one, as they are when the page is read.
    let (root, opts) = (doc.root(), WriteOptions::default());
    doc.normalize_text(root).map_err(text)?;
    doc.save_html(out.join("clean.html"), &opts).map_err(text)?;
    match doc.to_xml(root, &opts) {
        Ok(xml) => write(out, "clean.xml", xml.as_bytes())?,
        Err(e) => lines.push(format!("no XML: {e}")), // HTML allows names that XML does not
    }
    write(out, "clean.bin", &doc.to_binary(root, &opts).map_err(text)?)?;
    let back = Document::load_html(out.join("clean.html"), &ReadOptions::default()).map_err(text)?;
    let same = if back.same(back.root(), doc, root) { "the same" } else { "another" };
    let n = scripts.len();
    lines.push(format!("clean: {n} scripts and {handlers} handlers out, {same} page when read again"));
    Ok(())
}

/// The page's text in other encodings, and back.
fn encodings(out: &Path, doc: &Document, lines: &mut Vec<String>) -> Result<(), String> {
    let body = doc.query("body").map_err(text)?.map_or(String::new(), |b| words(&b.text_content()));
    let (mut t, mut exact) = (String::new(), 0);
    for name in ["utf-8", "windows-1252", "iso-8859-7", "shift_jis", "gb18030", "koi8-u"] {
        let encoding = Encoding::from_label(name).ok_or(name)?;
        let there = encoding.encode(&body);
        let same = encoding.decode(&there.bytes).text == body;
        exact += usize::from(same);
        let same = if same { "the same" } else { "not the same" };
        let (n, errors) = (there.bytes.len(), there.errors);
        let _ = writeln!(t, "{}: {n} bytes, {errors} characters missing, {same} when read back", there.encoding);
    }
    write(out, "encodings.txt", t.as_bytes())?;
    lines.push(format!("encodings: {exact} of 6 hold the page's text"));
    Ok(())
}

const ADDRESSES: [&str; 11] = [
    "HTTP://Example.COM:80/a/./b/../c",
    "https://bücher.example/lesen?q=ton#1",
    "http://0x7f.1/",
    "https:\\\\user:pw@kiln.example\\x",
    "http://[2001:DB8:0:0::1]:8080/",
    "file:///C|/kiln/page.html",
    "https://a b.example/",
    "https://xn--a.example/",
    "http://1.2.3.256/",
    "https://kiln.example:99999/",
    "kiln.example",
];

/// Addresses as people type them, as browsers read them.
fn addresses(out: &Path, lines: &mut Vec<String>) -> Result<(), String> {
    let (mut t, mut bad) = (String::new(), 0);
    for address in ADDRESSES {
        let _ = writeln!(t, "{address}");
        let opts = UrlOptions { max_errors: 100, ..UrlOptions::default() };
        let issues = match Url::parse_report(address, &opts) {
            Ok((url, issues)) => {
                let host = match url.host() {
                    None => "no host",
                    Some(Host::Domain(_)) => "domain",
                    Some(Host::Ipv4(_)) => "ipv4",
                    Some(Host::Ipv6(_)) => "ipv6",
                    Some(Host::Opaque(_)) => "opaque",
                    Some(Host::Empty) => "empty",
                };
                let port = url.port_or_default().map_or("none".to_string(), |p| p.to_string());
                let _ = writeln!(t, "  {url} ({host}, port {port})");
                issues
            }
            Err(e) => {
                bad += 1;
                vec![e]
            }
        };
        for i in issues {
            let _ = writeln!(t, "  byte {}: {}", i.offset, i.code);
        }
    }
    write(out, "addresses.txt", t.as_bytes())?;
    lines.push(format!("addresses: {}, {bad} bad", ADDRESSES.len()));
    Ok(())
}

/// Runs every section into `out` and gives the summary's lines.
pub fn run(out: &Path, page: &[u8], address: &str) -> Result<Vec<String>, String> {
    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut lines = Vec::new();
    let mut doc = read(out, page, &mut lines)?;
    let base = links(out, &doc, address, &mut lines)?;
    styles(out, &doc, &mut lines)?;
    tags(out, page, &mut lines)?;
    clean(out, &mut doc, &base, &mut lines)?;
    encodings(out, &doc, &mut lines)?;
    addresses(out, &mut lines)?;
    write(out, "summary.txt", (lines.join("\n") + "\n").as_bytes())?;
    Ok(lines)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let beside = concat!(env!("CARGO_MANIFEST_DIR"), "/demos/web/page.html");
    let (out, page, base) = match &args[..] {
        [out] => (out, beside, BASE),
        [out, page, base] => (out, page.as_str(), base.as_str()),
        _ => {
            eprintln!("usage: page_lab OUT_FOLDER [PAGE BASE_URL]");
            std::process::exit(2);
        }
    };
    let done = fs::read(page).map_err(|e| format!("{page}: {e}")).and_then(|p| run(Path::new(out), &p, base));
    match done {
        Ok(lines) => {
            lines.iter().for_each(|l| println!("{l}"));
            println!("page_lab: done, files in {out}");
        }
        Err(e) => {
            eprintln!("page_lab: {e}");
            std::process::exit(1);
        }
    }
}
