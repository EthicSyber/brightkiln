//! Speed of the web documents (`data`'s HTML and `brightkiln::web`) on text made here, about 1 MB each:
//! `cargo test --release --no-default-features --features html --test web_bench -- --ignored --nocapture`.
//! Each row gives the best of 5 runs (ms and MB/s) and an FNV-1a of what it gave, which must stay the same while the
//! standards' rules do.
#![cfg(feature = "html")]

use brightkiln::data::{Document, HtmlEvent, HtmlReader, NodeId, ReadOptions, Step, WriteOptions};
use brightkiln::web::css::{Selector, StyleSheet};
use brightkiln::web::encoding::Encoding;
use brightkiln::web::idna::{to_ascii, IdnaOptions};
use brightkiln::web::url::Url;
use std::fmt::Write;
use std::time::Instant;

fn fnv(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

fn row(name: &str, bytes: usize, mut f: impl FnMut() -> u64) {
    let mut best = f64::MAX;
    let mut hash = 0;
    for _ in 0..5 {
        let t = Instant::now();
        hash = f();
        best = best.min(t.elapsed().as_secs_f64());
    }
    println!("{name:<24} {:>8.2} ms {:>8.1} MB/s  fnv {hash:016x}", best * 1e3, bytes as f64 / 1e6 / best);
}

/// Text of about `bytes`, a piece for each number.
fn text(bytes: usize, mut piece: impl FnMut(&mut String, usize)) -> String {
    let mut s = String::with_capacity(bytes + 1024);
    let mut i = 0;
    while s.len() < bytes {
        piece(&mut s, i);
        i += 1;
    }
    s
}

/// A long page as a shop or a forum has them: lists, links, tables, entities, a little script, tags left open.
fn page(bytes: usize) -> String {
    let items = text(bytes, |s, i| {
        write!(
            s,
            "<div class=\"item{}\" id=item-{i} data-n='{i}'>\n  <h2><a href=\"/items/{i}?from=list&amp;page={}\">Kiln no. {i}</a></h2>\n  \
             <p>Fired at <b>{}&deg;C</b> &mdash; glazed, \"caf\u{e9}\" blue &amp; white.<p>In stock: <i>yes</i><br>\n  \
             <table><tr><td>Height<td>{} cm<tr><td>Width<td>{} cm</table>\n</div>\n",
            if i % 3 == 0 { " sale" } else { "" },
            i / 20,
            900 + i % 400,
            i % 90,
            i % 70
        )
        .unwrap();
        if i % 50 == 0 {
            s.push_str("<script>if (a < b && c) { track('<p>'); }</script><!-- a comment -->\n");
        }
    });
    format!("<!DOCTYPE html>\n<html lang=en><head><meta charset=utf-8><title>Kilns</title></head><body>\n{items}</body></html>\n")
}

/// The ids of what was found, as bytes.
fn ids(found: impl Iterator<Item = NodeId>, doc: &Document) -> u64 {
    fnv(found.flat_map(|id| doc.node(id).map_or(0, |n| n.pos().offset).to_le_bytes()))
}

#[test]
#[ignore]
fn web_bench() {
    let html = page(1 << 20);
    let n = html.len();
    let (read, write) = (ReadOptions::default(), WriteOptions::default());
    row("html_tokens", n, || {
        let mut reader = HtmlReader::new(&read);
        reader.feed(html.as_bytes()).unwrap();
        reader.finish();
        let mut h = 0u64;
        while let Step::Event(e, pos) = reader.next().unwrap() {
            let len = match &e {
                HtmlEvent::Start { name, attrs, .. } => name.len() + attrs.len(),
                _ => 1,
            };
            h = h.wrapping_mul(31).wrapping_add(pos.offset + len as u64);
        }
        h
    });
    row("html_tree", n, || {
        let doc = Document::read_html(html.as_bytes(), &read).unwrap();
        doc.query_all("*").unwrap().len() as u64
    });
    let doc = Document::read_html(html.as_bytes(), &read).unwrap();
    row("html_write", n, || fnv(doc.to_html(doc.root(), &write).unwrap().bytes()));
    row("html_text_content", n, || fnv(doc.node(doc.root()).unwrap().text_content().bytes()));
    // a tag that nothing closes on every line: the formatting elements are opened again each time
    let open = text(1 << 20, |s, i| writeln!(s, "<p><b>line {i} <i>of many</i>").unwrap());
    row("html_tree_left_open", open.len(), || {
        Document::read_html(open.as_bytes(), &read).unwrap().query_all("b").unwrap().len() as u64
    });

    let root = doc.node(doc.root()).unwrap();
    for (name, selector) in [
        ("query_class", ".sale"),
        ("query_child_attr", "div.item > h2 > a[href*='page=7']"),
        ("query_has", "div:has(> p b):not(.sale)"),
        ("query_nth_child_of", ":nth-child(3n + 1 of .sale)"),
        ("query_descendants", "body div table td + td, body div p i"),
    ] {
        let selector = Selector::parse(selector).unwrap();
        row(name, n, || ids(selector.query_all(root).iter().map(|x| x.id()), &doc));
    }

    let css = text(1 << 20, |s, i| {
        write!(
            s,
            ".item-{i} > a:hover, #x{i} {{\n  color: #{:06x};\n  margin: 0 {}px 1.5em auto;\n  background: url(img/{i}.png) no-repeat;\n  \
             width: calc(100% - {}rem); /* a comment */\n}}\n@media (min-width: {i}px) {{ .a {{ --v{i}: {{ x }}; font: 12px/1.5 \"A B\", serif }} }}\n",
            i * 7919 % 0x100_0000,
            i % 40,
            i % 9
        )
        .unwrap();
    });
    row("css_parse", css.len(), || StyleSheet::parse(&css).unwrap().rules.len() as u64);
    let sheet = StyleSheet::parse(&css).unwrap();
    row("css_write", css.len(), || fnv(sheet.to_string().bytes()));

    let words = "Русский текст, 日本語の文章、漢字と한국어, café & <b>. ";
    for (label, text) in [
        ("windows-1251", "Русский текст для проверки. "),
        ("shift_jis", "日本語の文章を、ここに書きます。abc "),
        ("gb18030", words),
        ("euc-kr", "한국어 문장을 여기에 씁니다. abc "),
        ("iso-2022-jp", "日本語の文章を、ここに書きます。abc "),
        ("utf-8", words),
    ] {
        let encoding = Encoding::from_label(label).unwrap();
        let long = text.repeat((1 << 20) / text.len());
        let bytes = encoding.encode(&long).bytes.into_owned();
        row(&format!("decode {label}"), bytes.len(), || fnv(encoding.decode(&bytes).text.bytes()));
        if label != "utf-8" {
            row(&format!("encode {label}"), long.len(), || fnv(encoding.encode(&long).bytes.iter().copied()));
        }
    }

    let base = Url::parse("https://kiln.example/shop/list/index.html?page=3").unwrap();
    let links = [
        "../items/7?from=list&page=1#top",
        "https://www.example.com/a/b/../c?q=1",
        "//cdn.example/x.png",
        "?page=4",
        "https://bücher.example/café",
        "http://192.168.0x1.1:8080/",
    ];
    let count = 20_000;
    let bytes = (0..count).map(|i| links[i % links.len()].len()).sum();
    row("url_join (20,000)", bytes, || {
        fnv((0..count).flat_map(|i| base.join(links[i % links.len()]).unwrap().to_string().into_bytes()))
    });
    let hosts = ["bücher.example", "例え.テスト", "www.example.com", "пример.испытание", "faß.example"];
    let bytes = (0..count).map(|i| hosts[i % hosts.len()].len()).sum();
    row("host_to_ascii (20,000)", bytes, || {
        let o = IdnaOptions::default();
        fnv((0..count).flat_map(|i| to_ascii(hosts[i % hosts.len()], &o).unwrap().into_bytes()))
    });
}
