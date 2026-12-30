//! Sites: a small one built and read back, with every kind of mistake planted in it; menus, sources, the sitemap, the search index and
//! building over an earlier build.
#![cfg(feature = "html")]

use brightkiln::data::Document;
use brightkiln::web::html::{el, Child, Page};
use brightkiln::web::markdown::Markdown;
use brightkiln::web::site::{ProblemKind, Site, SitePage};
use brightkiln::web::template::Templates;
use std::path::{Path, PathBuf};

const HOME: &str = "https://example.com/kiln/";

fn site() -> Site {
    Site::new(HOME, "The Kiln").unwrap()
}

fn html(address: &str, title: &str, body: &str) -> SitePage {
    SitePage::new(address, title).child(Child::trusted_html(body))
}

fn md(address: &str, source: &str, text: &str) -> SitePage {
    SitePage::markdown(address, text, &Markdown::new()).unwrap().source(source)
}

/// An empty folder of the test's own.
fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("site_{name}"));
    let _ = std::fs::remove_dir_all(&path);
    path
}

fn problems(site: &Site) -> Vec<String> {
    site.check().unwrap().problems.iter().map(|p| p.to_string()).collect()
}

fn kinds(site: &Site) -> Vec<ProblemKind> {
    site.check().unwrap().problems.iter().map(|p| p.kind).collect()
}

/// Every file in a folder.
fn files(at: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut work = vec![at.to_path_buf()];
    while let Some(f) = work.pop() {
        for e in std::fs::read_dir(&f).unwrap() {
            let p = e.unwrap().path();
            match p.is_dir() {
                true => work.push(p),
                false => out.push(p.strip_prefix(at).unwrap().to_str().unwrap().replace('\\', "/")),
            }
        }
    }
    out.sort();
    out
}

/// Five pages and two files. A link leads to `#x` on the first.
fn small(p: &str) -> Site {
    let mut s = site();
    s.add(html("", "Home", &format!("{p}Pots &amp; plates.</p><a href='glazes/'>Glazes</a>"))).unwrap();
    s.add(html(
        "glazes/",
        "Glazes",
        "<h2>Celadon</h2><p>Green.</p><img src='../a.png' alt=''><a href=site:#x>Home</a>",
    ))
    .unwrap();
    s.add(html("glazes/tenmoku/", "Tenmoku", "<a href='../#celadon'>c</a> <a href='https://other.example/'>o</a>"))
        .unwrap();
    s.add(html("clay/", "Clay", "<h2>Red</h2><h2>Red</h2><a href='#red-1'>r</a>").changed("2026-12-30")).unwrap();
    s.add(html("404.html", "Not here", "<a href='site:clay/#red'>Clay</a>")).unwrap();
    s.add_file("a.png", "x").unwrap();
    s.add_file("style.css", "body { background: url(a.png) }").unwrap();
    s.stylesheet("style.css");
    s
}

#[test]
fn a_small_site_is_built() {
    let s = small("<p>");
    assert_eq!(problems(&s), ["/glazes/: ../#x (there is no such place on that page)"]);
    let out = folder("small");
    let e = s.build(&out).unwrap_err().to_string();
    assert!(e.starts_with("the site has 1 problem, so nothing is written:\n/glazes/: ../#x"), "{e}");
    assert!(!out.exists());

    let s = small("<p id=x>");
    let built = s.build(&out).unwrap();
    assert_eq!((built.pages, built.files, built.written, built.removed), (5, 9, 9, 0));
    assert_eq!(built.report.outside.len(), 1);
    assert_eq!(built.report.outside[0].place, "/glazes/tenmoku/");
    let all = [
        ".brightkiln-site",
        "404.html",
        "a.png",
        "clay/index.html",
        "glazes/index.html",
        "glazes/tenmoku/index.html",
        "index.html",
        "search.json",
        "sitemap.xml",
        "style.css",
    ];
    assert_eq!(files(&out), all);

    let read = |name: &str| std::fs::read_to_string(out.join(name)).unwrap();
    let page = Document::parse_html(&read("glazes/tenmoku/index.html")).unwrap();
    let attr = |s: &str, a: &str| page.query(s).unwrap().unwrap().attr(a).unwrap().to_string();
    assert_eq!(attr("link[rel=stylesheet]", "href"), "../../style.css");
    assert_eq!(attr("link[rel=canonical]", "href"), "https://example.com/kiln/glazes/tenmoku/");
    assert_eq!(page.query("title").unwrap().unwrap().text_content(), "Tenmoku · The Kiln");
    let menu: Vec<_> =
        page.query_all(".menu a").unwrap().iter().map(|a| (a.attr("href").unwrap(), a.text_content())).collect();
    let menu: Vec<_> = menu.iter().map(|(a, b)| (*a, b.as_str())).collect();
    assert_eq!(menu, [("../../", "Home"), ("../", "Glazes"), ("./", "Tenmoku"), ("../../clay/", "Clay")]);
    assert_eq!(attr(".menu [aria-current=page]", "href"), "./");
    assert_eq!(attr("a[rel=prev]", "href"), "../");
    assert!(page.query("a[rel=next]").unwrap().is_none());

    // the page for addresses that lead nowhere has links that work at any address
    let lost = read("404.html");
    assert!(
        lost.contains("href=\"/kiln/clay/#red\"")
            && lost.contains("href=\"/kiln/style.css\"")
            && !lost.contains("canonical")
    );

    let map = Document::parse_xml(&read("sitemap.xml")).unwrap();
    let urls: Vec<_> = map.query_all("url").unwrap().iter().map(|u| u.text_content()).collect();
    assert_eq!(urls[0], HOME);
    assert_eq!(urls[3], "https://example.com/kiln/clay/2026-12-30");
    assert_eq!(urls.len(), 4);

    let index = read("search.json");
    assert_eq!(
        index,
        r##"[["Home","Home","","Pots & plates. Glazes"],["Glazes","Glazes","glazes/",""],["Glazes","Celadon","glazes/#celadon","Green. Home"],["Tenmoku","Tenmoku","glazes/tenmoku/","c o"],["Clay","Clay","clay/",""],["Clay","Red","clay/#red",""],["Clay","Red","clay/#red-1","r"]]"##
    );
}

#[test]
fn planted_mistakes_are_found() {
    let mut s = site();
    s.add(html("", "Home", "<h2 id=a>A</h2>")).unwrap();
    s.add(html("b/", "B", "")).unwrap();
    s.add_file("d/e.png", "").unwrap();
    // each link, and what is wrong with it
    for (link, kind) in [
        ("b/", None),
        ("b", Some(ProblemKind::NoSlash)),
        ("c/", Some(ProblemKind::NotThere)),
        ("B/", Some(ProblemKind::NotThere)),
        ("b/index.html", None),
        ("bindex.html", Some(ProblemKind::NotThere)),
        ("d/e.png?v=2", None),
        ("d/", Some(ProblemKind::NotThere)),
        ("#a", None),
        ("#top", None),
        ("#", None),
        ("", None),
        ("#A", Some(ProblemKind::NoPlace)),
        ("b/#a", Some(ProblemKind::NoPlace)),
        ("#a:~:text=A", None),
        ("../", Some(ProblemKind::LeavesSite)),
        ("/", Some(ProblemKind::LeavesSite)),
        ("/kiln/b/", None),
        ("/kiln/b/../x", Some(ProblemKind::NotThere)),
        ("https://example.com/kiln/b/", None),
        ("https://example.com/kiln/x/", Some(ProblemKind::NotThere)),
        ("//example.com/kiln/x/", Some(ProblemKind::NotThere)),
        ("https://example.org/x", None),
        ("mailto:me@example.com", None),
        ("file:///Users/me/x.png", Some(ProblemKind::BadAddress)),
        ("https://a b/", Some(ProblemKind::BadAddress)),
        ("site:b/", None),
        ("site:x/", Some(ProblemKind::NotThere)),
        ("%62/", None),
        ("%FF", Some(ProblemKind::NotThere)),
    ] {
        let mut one = s.clone();
        one.add(SitePage::new("404.html", "x")).unwrap();
        let mut two = site();
        two.add(html("", "Home", "<h2 id=a>A</h2>").child(el("a").attr("href", link))).unwrap();
        two.add(html("b/", "B", "")).unwrap();
        two.add_file("d/e.png", "").unwrap();
        assert_eq!(kinds(&two), Vec::from_iter(kind), "{link}");
    }
    // everywhere that a link can be
    for body in [
        "<img src=x.png>",
        "<img srcset='d/e.png 1x, x.png 2x'>",
        "<video poster=x.png></video>",
        "<form action=x></form>",
        "<object data=x></object>",
        "<blockquote cite=x></blockquote>",
        "<svg><use href=x.svg#a></use></svg>",
        "<svg><use xlink:href='#x'></use></svg>",
        "<p style='background: url(x.png)'>",
        "<style>@import 'x.css';</style>",
        "<style>p { background: URL(\"x.png\") }</style>",
        "<style>@import url(x.css);</style>",
        "<template><a href=x></a></template>",
    ] {
        let mut s = s.clone();
        s.add(html("404.html", "x", body).in_menu(false)).unwrap();
        assert_eq!(kinds(&s).len(), 1, "{body}");
    }
    let mut css = s.clone();
    css.add_file("d/a.css", "p { background: url(e.png) } q { background: url(#x) } b { background: url('f.png') }")
        .unwrap();
    assert_eq!(problems(&css), ["/d/a.css: f.png (there is no such page or file)"]);

    let mut twice = s.clone();
    twice.add(html("c/", "C", "<p id=x></p><p id=x></p>")).unwrap();
    twice.add(html("d/", "D", "<p>").child(el("p").child(el("div")))).unwrap();
    assert_eq!(kinds(&twice), [ProblemKind::TwoPlaces, ProblemKind::OtherTree]);
    twice.allow("nothing/");
    let mut allowed = site();
    allowed.add(html("", "Home", "<a href=/shop/a></a><a href=/shopping></a><a href=rust/x.html#a></a>")).unwrap();
    allowed.allow("/shop/");
    allowed.allow("rust/");
    assert_eq!(problems(&allowed), ["/: /shopping (it leads out of the site)"]);
}

#[test]
fn addresses_that_clash() {
    for (page, file, clash) in [
        ("b/", "b/index.html", true),
        ("b/", "B/Index.HTML", true),
        ("b/", "b", true),
        ("b/c/", "b", true),
        ("b/", "b.html", false),
        ("b.html", "b.HTML", true),
        ("b/", "search.json", true),
        ("b/", "sitemap.xml/x", true),
        ("b/", "É", false),
        ("é/", "É/x.png", false),
        ("é/", "É", true),
    ] {
        let mut s = site();
        s.add(html(page, "B", "")).unwrap();
        s.add_file(file, "").unwrap();
        assert_eq!(kinds(&s).contains(&ProblemKind::SameFile), clash, "{page} {file}");
        assert_eq!(kinds(&s).is_empty(), !clash);
    }
    let mut s = site();
    s.add(html("a/", "One", "")).unwrap();
    s.add(html("a/", "Two", "")).unwrap();
    assert_eq!(kinds(&s), [ProblemKind::SameFile]);
    s.search_index(None);
    s.sitemap(None);
    s.add_file("search.json", "").unwrap();
    assert_eq!(kinds(&s).len(), 1);
    for bad in ["/a/", "a/../b/", "a", "a b?/"] {
        assert!(site().add(html(bad, "", "")).is_err(), "{bad}");
    }
    assert!(site().add(html("a/", "", "").changed("2026-02-29")).is_err());
    assert!(site().add(html("a/", "", "").changed("2028-02-29")).is_ok());
    for bad in [
        "example.com/",
        "https://example.com/a",
        "ftp://example.com/",
        "https://example.com/?a",
        "https://example.com/#a",
    ] {
        assert!(Site::new(bad, "").is_err(), "{bad}");
    }
}

#[test]
fn links_between_sources() {
    let mut s = site();
    s.add(md("", "README.md", "# Home\n[a](docs/a.md) [p](docs/i/p.png) [b2](docs/b.md#two)\n")).unwrap();
    s.add(md(
        "a/",
        "docs/a.md",
        "# A\n[r](../README.md#home) [b](b.md) ![p](i/p.png) [s](../src/x.rs#L2) [web](https://x.example/b.md)\n",
    ))
    .unwrap();
    // one file, two pages
    s.add(md("b/", "docs/b.md", "# B\n[two](#two) [own](#b)\n")).unwrap();
    s.add(md("b/two/", "docs/b.md", "# Two\n[b](#b) [a](./a.md#a)\n")).unwrap();
    s.elsewhere(|file, place| (file == "src/x.rs").then(|| format!("https://git.example/{file}#{place}")));
    let dir = folder("sources");
    std::fs::create_dir_all(dir.join("docs/i/.hidden")).unwrap();
    std::fs::write(dir.join("docs/i/p.png"), "p").unwrap();
    std::fs::write(dir.join("docs/i/.hidden/q"), "q").unwrap();
    s.folder(&dir);
    s.copy_folder("docs/i", "images/").unwrap();
    assert_eq!(problems(&s), [""; 0]);
    let links = |address: &str| {
        let page = Document::parse_html(&s.page_html(address).unwrap()).unwrap();
        let found = page.query_all("article a, article img").unwrap();
        found.iter().map(|a| a.attr("href").or(a.attr("src")).unwrap().to_string()).collect::<Vec<_>>()
    };
    assert_eq!(links(""), ["a/", "images/p.png", "b/two/#two"]);
    assert_eq!(
        links("a/"),
        ["../#home", "../b/", "../images/p.png", "https://git.example/src/x.rs#L2", "https://x.example/b.md"]
    );
    assert_eq!(links("b/"), ["two/#two", "#b"]);
    assert_eq!(links("b/two/"), ["../#b", "../../a/#a"]);

    s.add(md("c/", "docs/c.md", "# C\n[x](x.md) [y](a.md#y) [z](../../z.md) [d](#d)")).unwrap();
    assert_eq!(
        problems(&s),
        [
            "/c/: x.md (nothing in the site is made from that file)",
            "/c/: ../../z.md (nothing in the site is made from that file)",
            "/c/: ../a/#y (there is no such place on that page)",
            "/c/: #d (there is no such place on that page)",
        ]
    );
    assert!(s.copy("docs/none.png", "x.png").is_err());
    assert!(s.copy_folder("docs/none", "x/").is_err() && s.copy_folder("docs", "x").is_err());
}

#[test]
fn menus_and_the_order_of_pages() {
    let mut s = site();
    for (address, part) in [
        ("", false),
        ("t/", false),
        ("t/py/", true),
        ("t/py/1/", false),
        ("t/py/2/", false),
        ("t/c/", true),
        ("t/c/1/", false),
        ("g/x/", false),
    ] {
        s.add(SitePage::new(address, address).starts_part(part)).unwrap();
    }
    s.add(SitePage::new("odd/", "Odd").under(Some("t/")).menu_title("An odd one")).unwrap();
    s.add(SitePage::new("t/py/1/hidden/", "Hidden").in_menu(false)).unwrap();
    s.add(SitePage::new("t/free/", "Free").under(None)).unwrap();
    s.layout(|v| {
        let around = [v.previous(), v.next()].map(|m| m.map_or("-".to_string(), |m| m.title));
        let trail: Vec<_> = v.trail().into_iter().map(|m| m.title).collect();
        let text = format!(
            "{}|{}|{}|{}",
            around[0],
            around[1],
            trail.join(">"),
            v.menu_list().to_document()?.query("ul").unwrap().unwrap().text_content()
        );
        Page::new("x").child(el("p").child(text)).to_document()
    });
    let page = |a: &str| {
        let doc = Document::parse_html(&s.page_html(a).unwrap()).unwrap();
        doc.query("p").unwrap().unwrap().text_content()
    };
    assert_eq!(page(""), "-|-||t/g/x/Free");
    assert_eq!(page("t/"), "-|An odd one||t/t/py/t/c/An odd oneg/x/Free");
    assert_eq!(page("t/py/"), "-|t/py/1/|t/|t/t/py/t/py/1/t/py/2/t/c/An odd oneg/x/Free");
    assert_eq!(page("t/py/2/"), "t/py/1/|-|t/>t/py/|t/t/py/t/py/1/t/py/2/t/c/An odd oneg/x/Free");
    assert_eq!(page("odd/"), "t/|-|t/|t/t/py/t/c/An odd oneg/x/Free");
    assert_eq!(page("t/py/1/hidden/"), "-|-|t/>t/py/>t/py/1/|t/t/py/t/py/1/t/py/2/t/c/An odd oneg/x/Free");
    assert_eq!(page("t/free/"), "-|-||t/g/x/Free");

    let mut ring = site();
    ring.add(SitePage::new("a/", "A").under(Some("b/"))).unwrap();
    ring.add(SitePage::new("b/", "B").under(Some("a/"))).unwrap();
    assert!(ring.check().unwrap_err().to_string().contains("is under itself"));
    let mut lost = site();
    lost.add(SitePage::new("a/", "A").under(Some("b/"))).unwrap();
    assert_eq!(problems(&lost), ["/a/: b/ (the page to be under is not in the menu)"]);
}

#[test]
fn templates_get_everything() {
    let mut set = Templates::new();
    let page = r#"<!DOCTYPE html><html lang="{{site.lang}}"><head><title>{{page.title}}</title>
        <meta property="og:image" content="site:a.png"><meta name="kind" content="{{page.data.kind}}"></head><body>
        <a bk-if="previous" class="p" href="{{previous.link}}">{{previous.title}}</a>
        <ul><li bk-each="h in headings"><a href="{{h.link}}">{{h.level}} {{h.text}}</a></li></ul>
        <ul><li bk-each="m in menu"><a href="{{m.link}}">{{m.title}}</a></li></ul>
        <main bk-html="body"></main></body></html>"#;
    set.add("page", page).unwrap();
    let mut s = site();
    s.lang("de");
    s.templates(set, "page");
    s.add_file("a.png", "").unwrap();
    let data = Document::parse_json(r#"{"kind": "home & more"}"#).unwrap();
    s.add(html("", "A < B", "<h2>Ö 1</h2>").data(data)).unwrap();
    s.add(html("b/", "B", "<script>if (1 < 2) {}</script>").data(Document::parse_json(r#"{"kind": "b"}"#).unwrap()))
        .unwrap();
    assert_eq!(problems(&s), [""; 0]);
    let doc = Document::parse_html(&s.page_html("").unwrap()).unwrap();
    let attr = |s: &str, a: &str| doc.query(s).unwrap().unwrap().attr(a).unwrap().to_string();
    assert_eq!(attr("html", "lang"), "de");
    assert_eq!(attr("meta[property]", "content"), "https://example.com/kiln/a.png");
    assert_eq!(attr("meta[name=kind]", "content"), "home & more");
    assert_eq!(attr("li a", "href"), "#%C3%B6-1");
    assert!(doc.query(".p").unwrap().is_none());
    assert!(s.page_html("b/").unwrap().contains("<main><script>if (1 < 2) {}</script></main>"));
    // a mistake in the layout names the page
    s.add(html("c/", "C", "")).unwrap();
    let e = s.check().unwrap_err();
    assert!(e.message.starts_with("the page /c/: "), "{e}");
}

#[test]
fn building_again_changes_only_what_is_new() {
    let out = folder("again");
    let make = |pages: &[(&str, &str)]| {
        let mut s = site();
        pages.iter().for_each(|(a, t)| s.add(html(a, "T", t)).unwrap());
        s.build(&out).unwrap()
    };
    let first = make(&[("a/", "1"), ("a/b/", "1"), ("c/d/e/", "1")]);
    assert_eq!((first.files, first.written, first.removed), (5, 5, 0));
    let same = make(&[("a/", "1"), ("a/b/", "1"), ("c/d/e/", "1")]);
    assert_eq!((same.written, same.removed), (0, 0));
    std::fs::write(out.join("a/mine.txt"), "mine").unwrap();
    let less = make(&[("a/", "2")]);
    assert_eq!(less.removed, 2);
    assert_eq!(files(&out), [".brightkiln-site", "a/index.html", "a/mine.txt", "search.json", "sitemap.xml"]);
    assert!(!out.join("c").exists());
    // a page where there was a file, and the other way
    let mut s = site();
    s.add_file("x", "").unwrap();
    s.build(&out).unwrap();
    make(&[("x/y/", "")]);
    let mut s = site();
    s.add_file("x", "").unwrap();
    s.build(&out).unwrap();
    assert!(out.join("x").is_file());
    // a list that was changed takes nothing away outside
    let beside = out.with_file_name("site_again_beside.txt");
    std::fs::write(&beside, "keep").unwrap();
    std::fs::write(out.join(".brightkiln-site"), "../site_again_beside.txt\n/etc/none\nx\n").unwrap();
    make(&[]);
    assert!(beside.is_file() && !out.join("x").exists());
    // other things are never touched
    let other = folder("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("notes.txt"), "").unwrap();
    assert!(site().build(&other).unwrap_err().to_string().contains("holds things that are not a site's"));
    assert_eq!(files(&other), ["notes.txt"]);
}

#[test]
fn what_is_searched_and_described() {
    let mut s = site();
    let body = "<h1>The <em>title</em></h1>\n<p>One<b>two</b> three</p><pre>code</pre><ul><li>a</li><li>b</li></ul>\
                <div><h3>In<br>side</h3>text</div>after<script>no</script><h2></h2>x<p hidden>no</p>";
    s.add(
        SitePage::from_document("a/", Document::read_html_fragment(body, "div", &Default::default()).unwrap()).unwrap(),
    )
    .unwrap();
    s.add(html("b/", "B", "").in_search(false).in_sitemap(false)).unwrap();
    let long = "word ".repeat(100);
    s.add(html("c/", "C", &format!("<p></p><p>{long}</p>"))).unwrap();
    let out = folder("search");
    s.build(&out).unwrap();
    let index = Document::parse_json(&std::fs::read_to_string(out.join("search.json")).unwrap()).unwrap();
    let entries: Vec<Vec<_>> = index
        .node(index.root())
        .unwrap()
        .items()
        .map(|e| e.items().map(|t| t.as_str().unwrap().to_string()).collect())
        .collect();
    assert_eq!(entries[0], ["The title", "The title", "a/", "Onetwo three a b"]);
    assert_eq!(entries[1], ["The title", "Inside", "a/#inside", "text after"]);
    assert_eq!(entries[2], ["The title", "", "a/#section", "x"]);
    assert_eq!(entries.len(), 4);
    assert!(!std::fs::read_to_string(out.join("sitemap.xml")).unwrap().contains("/b/"));
    let page = Document::parse_html(&s.page_html("c/").unwrap()).unwrap();
    let about = page.query("meta[name=description]").unwrap().unwrap().attr("content").unwrap().to_string();
    assert!(about.ends_with("word…") && about.chars().count() <= 201);
    assert!(SitePage::markdown("x/", "no heading", &Markdown::new()).is_err());
}

#[test]
fn a_large_site_is_quick() {
    let mut s = site();
    s.search_index(Some("s/index.json"));
    s.sitemap(Some("maps/all.xml"));
    let n = 50_010;
    s.layout(|v| Page::new(v.title()).child(v.body().clone()).to_document());
    for i in 0..n {
        let a = el("a").attr("href", format!("site:p{}/", (i + 1) % n));
        s.add(SitePage::new(&format!("p{i}/"), "P").child(a)).unwrap();
    }
    let start = std::time::Instant::now();
    let out = folder("large");
    let built = s.build(&out).unwrap();
    assert_eq!((built.pages, built.files), (n, n + 4));
    let map = std::fs::read_to_string(out.join("maps/all.xml")).unwrap();
    assert!(map.contains("<loc>https://example.com/kiln/maps/all-2.xml</loc>") && !map.contains("all-3"));
    let second = std::fs::read_to_string(out.join("maps/all-2.xml")).unwrap();
    assert_eq!(second.matches("<loc>").count(), 10);
    println!("{:?}", start.elapsed());
    std::fs::remove_dir_all(&out).unwrap();
}
