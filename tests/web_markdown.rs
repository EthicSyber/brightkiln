//! Markdown: CommonMark's own examples (fetched, not kept here: they are CC-BY-SA), GitHub's additions, what every option does, and
//! the time hostile texts take.
#![cfg(feature = "html")]

use brightkiln::data::{Kind, Limits};
use brightkiln::web::markdown::Markdown;
use brightkiln::web::sanitize::Sanitizer;
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

const SPEC: &str = "https://raw.githubusercontent.com/commonmark/commonmark-spec/0.31.2/spec.txt";
const SPEC_SHA256: &str = "257c41ad946f7a1414a499aca402a1aa8fdac3678532266611348c1cf54f4b80";

fn sha256(data: &[u8]) -> String {
    let primes: Vec<u64> = (2..312u64).filter(|n| (2..*n).all(|d| n % d != 0)).collect();
    // The first 32 bits after the point of a prime's square or cube root.
    let root = |p: u64, cube: bool| {
        let (mut low, mut high) = (0u128, 1u128 << 37);
        while high - low > 1 {
            let mid = (low + high) / 2;
            let small = if cube { mid * mid * mid <= u128::from(p) << 96 } else { mid * mid <= u128::from(p) << 64 };
            (low, high) = if small { (mid, high) } else { (low, mid) };
        }
        low as u32
    };
    let k: Vec<u32> = primes[..64].iter().map(|p| root(*p, true)).collect();
    let mut h: Vec<u32> = primes[..8].iter().map(|p| root(*p, false)).collect();
    let mut data = data.to_vec();
    let bits = data.len() as u64 * 8;
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend(bits.to_be_bytes());
    for block in data.chunks(64) {
        let mut w: Vec<u32> = block.chunks(4).map(|b| u32::from_be_bytes(b.try_into().unwrap())).collect();
        for i in 16..64 {
            let (a, b) = (w[i - 15], w[i - 2]);
            let s0 = a.rotate_right(7) ^ a.rotate_right(18) ^ (a >> 3);
            let s1 = b.rotate_right(17) ^ b.rotate_right(19) ^ (b >> 10);
            w.push(w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1));
        }
        let mut v = h.clone();
        for i in 0..64 {
            let (a, e) = (v[0], v[4]);
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let t1 = v[7].wrapping_add(s1).wrapping_add((e & v[5]) ^ (!e & v[6])).wrapping_add(k[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let t2 = s0.wrapping_add((a & v[1]) ^ (a & v[2]) ^ (v[1] & v[2]));
            v.rotate_right(1);
            v[4] = v[4].wrapping_add(t1);
            v[0] = t1.wrapping_add(t2);
        }
        h.iter_mut().zip(v).for_each(|(h, v)| *h = h.wrapping_add(v));
    }
    h.iter().map(|h| format!("{h:08x}")).collect()
}

/// The specification: from `BK_COMMONMARK_SPEC`, from an earlier run, or from the web.
fn spec() -> Option<String> {
    let right = |text: Vec<u8>| (sha256(&text) == SPEC_SHA256).then(|| String::from_utf8(text).unwrap());
    if let Some(path) = std::env::var_os("BK_COMMONMARK_SPEC") {
        return Some(right(std::fs::read(path).unwrap()).expect("BK_COMMONMARK_SPEC is another version's"));
    }
    let kept = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("commonmark-0.31.2.txt");
    if let Some(text) = std::fs::read(&kept).ok().and_then(right) {
        return Some(text);
    }
    let got = Command::new("curl").args(["-fsSL", "--retry", "2", "--max-time", "60", SPEC]).output().ok()?;
    if !got.status.success() {
        return None;
    }
    let text = right(got.stdout.clone()).expect("what the web gives for the specification has changed");
    std::fs::write(&kept, got.stdout).unwrap();
    Some(text)
}

fn examples(spec: &str) -> Vec<(String, String)> {
    let fence = "`".repeat(32);
    let mut out = Vec::new();
    for part in spec.split(&format!("\n{fence} example")).skip(1) {
        let part = part.split_once('\n').unwrap().1;
        let part = &format!("\n{part}")[..part.find(&format!("\n{fence}")).map_or(part.len(), |i| i + 1) + 1];
        let (text, html) = part.split_once("\n.\n").unwrap();
        let clean = |s: &str| s.replace('→', "\t");
        let text = text.strip_prefix('\n').unwrap_or(text);
        out.push((clean(&format!("{text}\n")), clean(html)));
    }
    out
}

#[test]
fn commonmarks_examples_pass() {
    assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    let Some(spec) = spec() else {
        println!("SKIP: {SPEC} cannot be fetched (its path can be given in BK_COMMONMARK_SPEC)");
        return;
    };
    let (all, md) = (examples(&spec), Markdown::commonmark());
    assert_eq!(all.len(), 652);
    let mut failed = 0;
    for (i, (text, html)) in all.iter().enumerate() {
        let got = md.to_html(text).unwrap();
        if got != *html {
            failed += 1;
            println!("--- example {}\n{text}\ngave\n{got}\nnot\n{html}", i + 1);
        }
        // the line ends of other systems, and none at the end
        assert_eq!(md.to_html(&text.replace('\n', "\r\n")).unwrap(), got, "{text}");
        assert_eq!(md.to_html(&text.replace('\n', "\r")).unwrap(), got, "{text}");
        md.to_document(text).unwrap();
    }
    assert_eq!(failed, 0);
}

/// Each text and its HTML.
fn check(md: &Markdown, cases: &[(&str, &str)]) {
    for (text, html) in cases {
        assert_eq!(md.to_html(text).unwrap(), *html, "{text}");
    }
}

#[test]
fn tables() {
    let table = "| a | b |\n|:--|--:|\n| `x\\|y` | **z**\n| 1 | 2 | 3\n";
    let html = "<table>\n<thead>\n<tr>\n<th align=\"left\">a</th>\n<th align=\"right\">b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n\
                <td align=\"left\"><code>x|y</code></td>\n<td align=\"right\"><strong>z</strong></td>\n</tr>\n<tr>\n\
                <td align=\"left\">1</td>\n<td align=\"right\">2</td>\n</tr>\n</tbody>\n</table>\n";
    let head = "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n";
    let md = Markdown::new();
    check(
        &md,
        &[
            (table, html),
            (&format!("{table}\nafter"), &format!("{html}<p>after</p>\n")),
            (&format!("{table}> after"), &format!("{html}<blockquote>\n<p>after</p>\n</blockquote>\n")),
            ("a\n:-\n", &head.replace("<th>", "<th align=\"left\">")),
            ("|a|\n|-|\n", head),
            // the head is the last line of a paragraph
            ("text\n|a|\n|-|\n", &format!("<p>text</p>\n{head}")),
            ("- |a|\n  |-|\n", &format!("<ul>\n<li>\n{head}</li>\n</ul>\n")),
            // no tables: another number of cells, no marks under the head, a head of nothing but its mark
            ("|a|b|\n|-|\n", "<p>|a|b|\n|-|</p>\n"),
            ("|a|\n|x|\n", "<p>|a|\n|x|</p>\n"),
            ("|\n-|\n", "<p>|\n-|</p>\n"),
        ],
    );
    let short = md.to_document("|a|b|c|\n|-|-|-|\n|1|\n").unwrap();
    assert_eq!(short.query_all("td").unwrap().len(), 3);
    assert_eq!(md.tables(false).to_html("|a|\n|-|\n").unwrap(), "<p>|a|\n|-|</p>\n");
}

#[test]
fn strikethrough_and_task_lists() {
    let md = Markdown::new();
    let (no, yes) = ("<input disabled=\"\" type=\"checkbox\">", "<input checked=\"\" disabled=\"\" type=\"checkbox\">");
    check(
        &md,
        &[
            ("~~a *b*~~ ~c~", "<p><del>a <em>b</em></del> <del>c</del></p>\n"),
            ("~~a~ ~~~b~~~", "<p>~~a~ ~~~b~~~</p>\n"),
            ("a~~b c~~d", "<p>a<del>b c</del>d</p>\n"),
            (
                "- [ ] a\n- [x] b\n- [X] c\n",
                &format!("<ul>\n<li>{no} a</li>\n<li>{yes} b</li>\n<li>{yes} c</li>\n</ul>\n"),
            ),
            ("1. [ ] a\n\n   [ ] b", &format!("<ol>\n<li>\n<p>{no} a</p>\n<p>[ ] b</p>\n</li>\n</ol>\n")),
            ("- [ ]a\n- [y] b\n- a [ ]", "<ul>\n<li>[ ]a</li>\n<li>[y] b</li>\n<li>a [ ]</li>\n</ul>\n"),
            ("[ ] a", "<p>[ ] a</p>\n"),
        ],
    );
    let md = md.strikethrough(false).task_lists(false);
    check(&md, &[("- [ ] ~~a~~", "<ul>\n<li>[ ] ~~a~~</li>\n</ul>\n")]);
}

#[test]
fn bare_links() {
    let md = Markdown::new();
    // what is before the link, its text, its address and what is after it
    for (before, text, address, after) in [
        ("see ", "https://a.org/b?c=d&amp;e", "https://a.org/b?c=d&amp;e", ", or"),
        ("(", "http://a.org/b_(c)", "http://a.org/b_(c)", ")."),
        ("[", "http://a.org/b[1]", "http://a.org/b%5B1%5D", "]"),
        ("", "www.a.org", "http://www.a.org", "!"),
        ("", "HTTPS://a.org", "HTTPS://a.org", " x"),
        ("", "me.b+c@a-b.org", "mailto:me.b+c@a-b.org", "."),
        ("", "mailto:me@a.org", "mailto:me@a.org", ""),
        ("", "https://bücher.example/ü", "https://b%C3%BCcher.example/%C3%BC", ""),
    ] {
        let html = format!("<p>{before}<a href=\"{address}\">{text}</a>{after}</p>\n");
        let plain = format!("{before}{text}{after}").replace("&amp;", "&");
        assert_eq!(md.to_html(&plain).unwrap(), html);
    }
    for text in [
        "xhttps://a.org",
        "https://",
        "www.",
        "www.a_b.org",
        "http://a.b_/c",
        "me@a",
        "me@a.org-",
        "@a.org",
        "`www.a.org`",
    ] {
        assert!(!md.to_html(text).unwrap().contains("<a"), "{text}");
    }
    check(
        &md,
        &[
            // none in a link's own text
            ("[www.a.org](b)", "<p><a href=\"b\">www.a.org</a></p>\n"),
            ("https://a.org&copy;", "<p><a href=\"https://a.org\">https://a.org</a>©</p>\n"),
            ("**www.a.org**", "<p><strong><a href=\"http://www.a.org\">www.a.org</a></strong></p>\n"),
        ],
    );
    check(&md.bare_links(false), &[("www.a.org me@a.org", "<p>www.a.org me@a.org</p>\n")]);
}

#[test]
fn heading_ids() {
    let md = Markdown::new().heading_ids(true);
    let doc = md.to_document("# A *b* `c`!\n# A b c\n# a-b-c-1\n# Ünï_1\n# <b>x</b> & y\n#\n#\n# ![pic](p)\n").unwrap();
    let ids: Vec<_> = doc.query_all("h1").unwrap().iter().map(|h| h.attr("id").unwrap().to_string()).collect();
    assert_eq!(ids[..5], ["a-b-c", "a-b-c-1", "a-b-c-1-1", "ünï_1", "x--y"]);
    let mut once = ids.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), ids.len(), "{ids:?}");
}

#[test]
fn html_of_others_is_cleaned() {
    let md = Markdown::new().sanitize(Sanitizer::new());
    for text in [
        "<script>x()</script>",
        "a <img src=x onerror=x()>",
        "[a](javascript:x())",
        "[a](java&#10;script:x())",
        "<JavaScript:x()>",
        "[a]\n\n[a]: javascript:x()",
        "![a](\"onerror=\"x())",
        "[a](b \"\\\"onclick=x()\")",
        "```\"onclick=x()\nb\n```",
        "<div\nonclick=x()>\n",
        "# <svg><style><a title=\"</style><img src onerror=x()>\">",
    ] {
        let doc = md.to_document(text).unwrap();
        let bad = "script, img, style, [onclick], [onerror], [href^=\"javascript:\" i]";
        assert!(doc.query_all(bad).unwrap().is_empty(), "{text}: {}", md.to_html(text).unwrap());
    }
    // what the code's function gives is cleaned too
    let made = Markdown::new().code_blocks(|_, _| Some(brightkiln::web::html::el("video"))).sanitize(Sanitizer::new());
    assert_eq!(made.to_html("    a").unwrap().trim(), "");
}

#[test]
fn odd_texts() {
    let md = Markdown::new();
    check(
        &md,
        &[
            ("", ""),
            (" \n\t\n", ""),
            ("a\0b", "<p>a\u{FFFD}b</p>\n"),
            ("\u{FEFF}# a", "<h1>a</h1>\n"),
            ("[a](%zz%20)", "<p><a href=\"%25zz%20\">a</a></p>\n"),
            // an item that has a definition and nothing else, and a list whose gap is before one
            ("- [a]: /b\n\n  c", "<ul>\n<li>\n<p>c</p>\n</li>\n</ul>\n"),
            ("- a\n\n  [b]: /c\n", "<ul>\n<li>\n<p>a</p>\n</li>\n</ul>\n"),
            ("[a]: /b", ""),
        ],
    );
}

#[test]
fn limits_are_told() {
    let nodes = Markdown::new().limits(Limits { max_nodes: 100, ..Limits::default() });
    assert!(nodes.to_html(&"*a* ".repeat(10)).is_ok());
    let e = nodes.to_html(&"*a* ".repeat(200)).unwrap_err();
    assert!(e.to_string().contains("100 nodes"), "{e}");
    let input = Markdown::new().limits(Limits { max_input: 10, ..Limits::default() });
    assert!(input.to_html("0123456789").is_ok());
    assert!(input.to_html("0123456789a").is_err());
    // what nests deeper than quotations and lists may is text; emphasis has no such end, but a document has
    let html = Markdown::new().to_html(&format!("{}a", "> ".repeat(5000))).unwrap();
    assert_eq!(html.matches("<blockquote>").count(), 100);
    assert!(html.contains("<p>&gt; &gt;"));
    let deep = format!("{}a{}", "*a **a ".repeat(3000), " a** a*".repeat(3000));
    assert!(Markdown::new().to_html(&deep).is_ok());
    assert!(Markdown::new().to_document(&deep).is_err());
}

/// Texts made to take a slow reader minutes or more: time must grow in step with their length.
#[test]
fn hostile_texts_are_quick() {
    let n = 300_000;
    let mut texts: Vec<(String, String)> = Vec::new();
    for unit in [
        "a_ ",
        "_a ",
        "*a_ ",
        "a]",
        "[a",
        "[ a_",
        "[ (](",
        "![[]()",
        "[a](<b",
        "[a](b",
        "<!--",
        "<?",
        "<!A ",
        "<![CDATA[",
        "</",
        "<a b=\"",
        "<a b='c' ",
        "a**b c* ",
        "*",
        "_",
        "`",
        "~",
        "~a",
        "~~a ",
        "[",
        "]",
        "![",
        "(",
        ")",
        "\\",
        "&",
        "&#",
        "&a",
        "<",
        ">",
        "> ",
        "- ",
        "* ",
        "1. ",
        "+\n",
        "- a\n",
        "-\n\n",
        "> a\n\n",
        "a\n",
        " ",
        "\t",
        "\n",
        "\\\n",
        "  \n",
        "a  \n",
        "#",
        "# a\n",
        "=\n",
        "a\n=\n",
        "-",
        "|",
        "|-",
        "|-|\n",
        "a|\n-|\n",
        "a\n-|\n",
        "aaa\rbbb\n-\u{b}\n",
        "```\n",
        "```a\n",
        "~~~ ",
        "    a\n",
        "    \n",
        "<a>\n",
        "<div>\n",
        "<div>\n\n",
        "[a]: b\n",
        "[a]: b '\n",
        "[a]:\n",
        "[a]: <",
        "[a][",
        "[a][]",
        "http://",
        "http://a.b",
        "http://a.b)",
        "http://a.b(",
        "www.",
        "www.a.b,",
        "a@",
        "a@b.c ",
        "a.",
        "a@b.c.",
        "@a",
        "&copy;",
        "http://a.b&a;",
        "é",
        "\u{0}",
        "“a”*",
    ] {
        texts.push((format!("{unit:?}"), unit.repeat(n / unit.len())));
    }
    let twice = |a: &str, mid: &str, b: &str| {
        let k = n / (a.len() + b.len());
        format!("{}{mid}{}", a.repeat(k), b.repeat(k))
    };
    for (a, mid, b) in [
        ("*a **a ", "b", " a** a*"),
        ("[", "a", "]"),
        ("[", "a", "](b)"),
        ("![", "a", "](b)"),
        ("~~a ", "b", " a~~"),
        ("a**b", "", "c* "),
        ("**x [a*b**c*](d)", "", ""),
        ("[a](", "b", ")"),
        ("`a", "", "``"),
        ("http://a.b/", "(", ")"),
        ("http://a.b/", "", "&a;"),
        ("> ", "", "\n"),
        ("- ", "a\n", "b\n"),
        ("<b ", "", ">"),
        ("*", "a", "_"),
        ("&", "", ";"),
    ] {
        texts.push((format!("{a:?} {mid:?} {b:?}"), twice(a, mid, b)));
    }
    let join = |k: usize, f: &dyn Fn(usize) -> String| (0..k).map(f).collect::<String>();
    texts.push(("runs of backquotes".into(), join(800, &|i| format!("e{}", "`".repeat(i)))));
    texts.push(("runs of stars".into(), join(800, &|i| format!("e{} ", "*".repeat(i)))));
    texts.push(("nested lists".into(), join(800, &|i| format!("{}* a\n", "  ".repeat(i)))));
    texts.push(("many definitions".into(), join(15_000, &|i| format!("[{i}]: u\n")) + &"[0] ".repeat(20_000)));
    texts.push(("one long address".into(), format!("[a]: {}\n\n{}", "b".repeat(100_000), "[a] ".repeat(50_000))));
    texts.push((
        "a wide table".into(),
        format!("{}\n{}\n{}", "|a".repeat(30_000), "|-".repeat(30_000), "a\n".repeat(60_000)),
    ));
    texts.push(("long labels".into(), format!("[{}", "a[".repeat(150_000))));
    texts.push(("quotations and lists".into(), format!("{}a\n", "> - ".repeat(60)).repeat(1200)));
    texts.push(("the same heading".into(), "# a\n".repeat(75_000)));
    texts.push(("headings with numbers".into(), join(30_000, &|i| format!("# a-{i}\n# a\n"))));
    let md = Markdown::new().heading_ids(true).limits(Limits::none());
    for (name, text) in &texts {
        let start = Instant::now();
        let html = md.to_html(text).unwrap();
        let took = start.elapsed();
        if took.as_millis() > 1500 {
            println!("{name}: {took:?} for {} bytes, {} of HTML", text.len(), html.len());
        }
        assert!(took.as_secs() < 20, "{name}: {took:?} for {} bytes", text.len());
        assert!(html.len() < 100 * n, "{name}: {} bytes of HTML", html.len());
    }
}

#[test]
fn a_reader_can_be_shared() {
    let md = Markdown::default();
    let (a, b) = (md.clone(), md.clone());
    let made = std::thread::spawn(move || a.to_html("*a*").unwrap()).join().unwrap();
    assert_eq!(made, b.to_html("*a*").unwrap());
    assert!(format!("{md:?}").contains("tables: true"));
    assert_eq!(md.to_document("a").unwrap().query_all("p").unwrap()[0].kind(), Kind::Element);
}
