//! Selectors: web-platform-tests' tables and pages, how they are written back, limits, searches against a plain one that
//! follows the definitions, and the time hostile selectors and documents take.
#![cfg(feature = "html")]

use brightkiln::compress::{inflate, Format};
use brightkiln::data::{Document, HtmlNamespace, Kind, Limits, Node, NodeId, ReadOptions, Value};
use brightkiln::web::css::*;
use std::time::{Duration, Instant};

fn fixture() -> Document {
    let gz = include_bytes!("assets/web/css_selectors.json.gz");
    Document::read_json(&inflate(gz, Format::Gzip).unwrap(), &ReadOptions::default()).unwrap()
}

fn top(doc: &Document) -> Node<'_> {
    doc.node(doc.root()).unwrap()
}

fn texts(n: Node) -> Vec<String> {
    n.items().map(|n| n.as_str().unwrap().to_string()).collect()
}

/// The first element for which it is true, in the document's order.
fn find<'a>(doc: &'a Document, f: &dyn Fn(Node<'a>) -> bool) -> Option<Node<'a>> {
    let mut stack = vec![top(doc)];
    while let Some(n) = stack.pop() {
        if n.kind() == Kind::Element && f(n) {
            return Some(n);
        }
        let children: Vec<Node> = n.items().collect();
        stack.extend(children.into_iter().rev());
    }
    None
}

fn by_id<'a>(doc: &'a Document, id: &str) -> Node<'a> {
    find(doc, &|n| n.attr("id") == Some(id)).unwrap_or_else(|| panic!("no #{id}"))
}

/// An element as the pages' tests name it: `#id`, or a selector whose first match it is.
fn named<'a>(doc: &'a Document, name: &str) -> Node<'a> {
    let id = name.strip_prefix('#').and_then(|id| find(doc, &|n| n.attr("id") == Some(id)));
    id.unwrap_or_else(|| doc.query(name).unwrap().unwrap_or_else(|| panic!("no {name}")))
}

fn report(wrong: Vec<String>, count: usize) {
    assert!(wrong.is_empty(), "{} of {count}:\n{}", wrong.len(), wrong.join("\n"));
}

/// What the table's page adds with a script: elements in namespaces, and an attribute in one.
fn add_special(doc: &mut Document, html: bool) {
    let xhtml = "http://www.w3.org/1999/xhtml";
    let element = |name: &str, attrs: Vec<(String, String)>| match html {
        true => Value::HtmlElement { namespace: HtmlNamespace::Html, name: name.into(), attrs, children: vec![] },
        false => Value::Element { name: name.into(), attrs, children: vec![] },
    };
    if !html {
        let i = by_id(doc, "attr-presence-i1").id();
        let attrs = [("id", "attr-presence-i1"), ("xmlns:ns", "http://www.example.org/ns"), ("ns:title", "")];
        doc.set(i, element("i", attrs.map(|(n, v)| (n.into(), v.into())).to_vec())).unwrap();
    }
    for (parent, names) in [("any-namespace", "any-namespace-div"), ("no-namespace", "no-namespace-div")] {
        let root = by_id(doc, "root").id();
        let parent = doc.push(root, element("div", vec![("id".into(), parent.into())])).unwrap();
        for (i, space) in [Some(xhtml), None, Some(""), Some("http://www.example.org/ns")].iter().enumerate() {
            let id = format!("{names}{}", i + 1);
            let attrs = vec![("id".to_string(), id)];
            let value = match space {
                None | Some("http://www.w3.org/1999/xhtml") if html => element("div", attrs),
                _ => {
                    let mut attrs = attrs;
                    attrs.push(("xmlns".into(), space.unwrap_or(xhtml).into()));
                    Value::Element { name: "div".into(), attrs, children: vec![] }
                }
            };
            doc.push(parent, value).unwrap();
        }
    }
}

#[test]
fn the_table_of_web_platform_tests() {
    let data = fixture();
    let table = top(&data).get("table").unwrap();
    let mut wrong = Vec::new();
    let mut count = 0;
    for selector in texts(table.get("invalid").unwrap()) {
        count += 1;
        if Selector::parse(&selector).is_ok() {
            wrong.push(format!("{selector:?} should be an error"));
        }
    }
    for kind in ["html", "xhtml"] {
        let html = kind == "html";
        let page = table.get(kind).unwrap().as_str().unwrap();
        let mut doc = if html { Document::parse_html(page) } else { Document::parse_xml(page) }.unwrap();
        add_special(&mut doc, html);
        for case in table.get("valid").unwrap().items() {
            let selector = case.at(0).unwrap().as_str().unwrap();
            let not_for = texts(case.at(2).unwrap());
            // (what is asked of an element is asked of the page's #root)
            for place in ["document", "element"] {
                if not_for.iter().any(|n| n == kind || n == place) {
                    continue;
                }
                count += 1;
                let from = if place == "document" { top(&doc) } else { by_id(&doc, "root") };
                let found = match from.query_all(selector) {
                    Ok(found) => found,
                    Err(e) => {
                        wrong.push(format!("{kind} {selector:?}: {e}"));
                        continue;
                    }
                };
                let ids: Vec<&str> = found.iter().map(|n| n.attr("id").unwrap_or("?")).collect();
                let Some(want) = case.at(1).filter(|w| !w.is_null()).map(texts) else { continue };
                let right = match selector {
                    // (the page only asks whether these match, not whether they are all)
                    "*" => want.iter().all(|w| ids.contains(&w.as_str())),
                    // The page is opened at `#target`, which a document alone does not say.
                    ":target" => ids.is_empty(),
                    // An attribute that a script puts in a namespace, which markup cannot.
                    "#attr-presence [*|TiTlE]" if html => ids == want[..2],
                    _ => ids == want,
                };
                if !right {
                    wrong.push(format!("{kind} {place} {selector:?}: {ids:?}, not {want:?}"));
                }
                assert!(found.iter().all(|n| n.matches(selector).unwrap()), "{selector:?}");
                assert_eq!(from.query(selector).unwrap().map(|n| n.id()), found.first().map(|n| n.id()));
            }
        }
    }
    report(wrong, count);
    assert!(count > 750, "{count}");
}

#[test]
fn what_is_a_selector_and_how_it_is_written() {
    let data = fixture();
    let mut wrong = Vec::new();
    let mut count = 0;
    for case in top(&data).get("parsing").unwrap().items() {
        count += 1;
        let (page, selector) = (case.at(0).unwrap().as_str().unwrap(), case.at(1).unwrap().as_str().unwrap());
        let want = case.at(2).filter(|w| !w.is_null()).map(texts);
        match (Selector::parse(selector), want) {
            (Err(_), None) => {}
            (Ok(s), Some(want)) => {
                let written = s.to_string();
                if !want.is_empty() && !want.contains(&written) {
                    wrong.push(format!("{page} {selector:?}: {written:?}, not {want:?}"));
                }
                let again = Selector::parse(&written).unwrap_or_else(|e| panic!("{written:?}: {e}"));
                assert_eq!(again.to_string(), written);
                assert_eq!(again.specificities(), s.specificities());
                let prelude = parse_components(selector).unwrap();
                let from = Selector::from_components(&prelude, &SelectorOptions::default()).unwrap();
                assert_eq!(from.specificities(), s.specificities());
            }
            (Err(e), Some(_)) => wrong.push(format!("{page} {selector:?}: {e}")),
            (Ok(s), None) => wrong.push(format!("{page} {selector:?} should be an error, and is {s}")),
        }
    }
    report(wrong, count);
    assert!(count > 500, "{count}");
}

/// Questions whose answer needs what a page does on a screen.
const LIVE: &[&str] = &[":invalid", ":active"];

#[test]
fn pages_of_web_platform_tests() {
    let data = fixture();
    let mut wrong = Vec::new();
    let mut count = 0;
    for page in top(&data).get("pages").unwrap().items() {
        let file = page.at(0).unwrap().as_str().unwrap();
        let doc = Document::parse_html(page.at(1).unwrap().as_str().unwrap()).unwrap();
        for asked in page.at(2).unwrap().items() {
            count += 1;
            let kind = asked.at(0).unwrap().as_str().unwrap();
            let of = asked.at(1).unwrap().as_str().map_or(top(&doc), |of| named(&doc, of));
            let selector = asked.at(2).unwrap().as_str().unwrap();
            let want = asked.at(3).unwrap();
            let node = |n: Node| n.as_str().map(|w| named(&doc, w).id());
            let id = |n: Option<Node>| n.map(|n| n.id());
            let right = match kind {
                "first" => of.query(selector).map(|n| id(n) == node(want)),
                "closest" => of.closest(selector).map(|n| id(n) == node(want)),
                "matches" => of.matches(selector).map(|m| Some(m) == want.as_bool()),
                "count" => of.query_all(selector).map(|f| Some(f.len() as i64) == want.as_i64()),
                "all" => of.query_all(selector).map(|f| {
                    let mut want: Vec<NodeId> = want.items().filter_map(node).collect();
                    // (some of the pages' lists are in no order)
                    want.sort_by_key(|id| doc.node(*id).unwrap().pos().offset);
                    f.iter().map(|n| n.id()).collect::<Vec<_>>() == want
                }),
                "error" => Ok(of.query(selector).is_err()),
                k => panic!("{k}"),
            };
            if right != Ok(true) && !LIVE.contains(&selector) {
                let of = asked.at(1).unwrap().as_str();
                wrong.push(format!("{file}: {kind} of {of:?} {selector:?} {:?}: {right:?}", want.to_value()));
            }
        }
    }
    report(wrong, count);
    assert!(count > 290, "{count}");
}

fn one_element(id: &str) -> Document {
    let attrs = vec![("id".into(), id.into())];
    let value = Value::HtmlElement { namespace: HtmlNamespace::Html, name: "span".into(), attrs, children: vec![] };
    Document::from_value(&Value::Array(vec![value])).unwrap()
}

#[test]
fn escapes() {
    // The standard no longer has these two spaces among what can be in a name.
    let changed = ["#\u{2003}", "#\u{A0}"];
    for case in top(&fixture()).get("escapes").unwrap().items() {
        let (id, selector) = (case.at(0).unwrap().as_str().unwrap(), case.at(1).unwrap().as_str().unwrap());
        let found = one_element(id).query(selector).is_ok_and(|n| n.is_some());
        let want = case.at(2).unwrap().as_bool().unwrap() && !changed.contains(&selector);
        assert_eq!(found, want, "{selector:?} and {id:?}");
        if want {
            assert!(one_element(id).query(&format!("#{}", quote_ident(id))).unwrap().is_some(), "{id:?}");
        }
    }
}

#[test]
fn the_case_of_attributes() {
    let data = fixture();
    let cases = top(&data).get("case").unwrap();
    let x = "http://www.w3.org/XML/1998/namespace";
    let mut wrong = Vec::new();
    let mut count = 0;
    for (which, rows) in cases.entries() {
        for case in rows.items() {
            // A few start with an `@namespace` rule.
            let text = case.at(0).unwrap().as_str().unwrap();
            let selector = text.rsplit("; ").next().unwrap();
            let opts = SelectorOptions { namespaces: &[("x", x)], ..Default::default() };
            let selector = Selector::parse_with(selector, &opts).unwrap();
            for html in [true, false] {
                let mut attrs = Vec::new();
                let mut fits = true;
                for a in case.at(1).unwrap().items() {
                    let a = texts(a);
                    let name = match a[0].as_str() {
                        "" => a[1].clone(),
                        "http://www.w3.org/XML/1998/namespace" => format!("xml:{}", a[1]),
                        space => {
                            attrs.push((format!("xmlns:{space}"), space.to_string()));
                            format!("{space}:{}", a[1])
                        }
                    };
                    // An HTML document has no such names or namespaces.
                    fits &= !html || a[0].is_empty() && !a[1].contains(|c: char| c.is_ascii_uppercase());
                    attrs.push((name, a[2].clone()));
                }
                if !fits {
                    continue;
                }
                count += 1;
                let value = if html {
                    let namespace = HtmlNamespace::Html;
                    Value::HtmlElement { namespace, name: "div".into(), attrs, children: vec![] }
                } else {
                    attrs.insert(0, ("xmlns".into(), "http://www.w3.org/1999/xhtml".into()));
                    Value::Element { name: "div".into(), attrs, children: vec![] }
                };
                let doc = Document::from_value(&Value::Array(vec![value])).unwrap();
                let want = which == "both" || which == "html" && html;
                if selector.query(top(&doc)).is_some() != want {
                    wrong.push(format!("{which} html={html} {text}"));
                }
            }
        }
    }
    report(wrong, count);
    assert!(count > 150, "{count}");
}

#[test]
fn languages() {
    let data = fixture();
    let mut wrong = Vec::new();
    for page in top(&data).get("lang").unwrap().items() {
        let doc = Document::parse_html(page.at(1).unwrap().as_str().unwrap()).unwrap();
        for case in page.at(2).unwrap().items() {
            let selector = case.at(0).unwrap().as_str().unwrap();
            if by_id(&doc, "box").matches(selector).ok() != case.at(1).unwrap().as_bool() {
                wrong.push(format!("{} {selector}", page.at(0).unwrap().as_str().unwrap()));
            }
        }
    }
    for page in top(&data).get("green").unwrap().items() {
        let doc = Document::parse_html(page.at(1).unwrap().as_str().unwrap()).unwrap();
        let mut at = doc.query(".test").unwrap().unwrap();
        while let Some(inner) = at.items().find(|n| n.kind() == Kind::Element) {
            at = inner;
        }
        // The colour of the innermost element that a rule is for: the last rule's, as all count for the same.
        let color = loop {
            let mut color = None;
            for rule in page.at(2).unwrap().items() {
                if at.matches(rule.at(0).unwrap().as_str().unwrap()).unwrap_or(false) {
                    color = rule.at(1).unwrap().as_str();
                }
            }
            match (color, at.parent()) {
                (None, Some(p)) => at = p,
                _ => break color,
            }
        };
        if color != Some("green") {
            wrong.push(format!("{} {color:?}", page.at(0).unwrap().as_str().unwrap()));
        }
    }
    report(wrong, 67);
}

// ---- Against a plain search

/// A small generator of numbers, the same ones on each run.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}

/// A selector as its definition has it.
enum Plain {
    Tag(&'static str),
    Class(&'static str),
    Is(PlainList),
    Not(PlainList),
    Has(PlainList),
    /// `a`, `b`, from the end, and of what (nothing: of its type).
    Nth(i32, i32, bool, Option<PlainList>),
}

type PlainList = Vec<Vec<(char, Vec<Plain>)>>;

fn plain_list(r: &mut Rng, depth: usize, has: bool, most: usize) -> PlainList {
    (0..=r.below(2))
        .map(|_| {
            (0..=r.below(most))
                .map(|_| {
                    let how = [' ', '>', '+', '~'][r.below(4)];
                    let mut simples = vec![match r.below(3) {
                        0 => Plain::Class(["x", "y"][r.below(2)]),
                        _ => Plain::Tag(["a", "b", "*"][r.below(3)]),
                    }];
                    if depth > 0 && r.below(2) == 0 {
                        let most = 3;
                        simples.push(match r.below(5) {
                            0 => Plain::Is(plain_list(r, depth - 1, has, most)),
                            1 => Plain::Not(plain_list(r, depth - 1, has, most)),
                            2 if has => Plain::Has(plain_list(r, depth - 1, false, most)),
                            n => {
                                let of = (n == 3).then(|| plain_list(r, depth - 1, has, most));
                                Plain::Nth(r.below(7) as i32 - 3, r.below(7) as i32 - 3, r.below(2) == 0, of)
                            }
                        });
                    }
                    (how, simples)
                })
                .collect()
        })
        .collect()
}

fn write_list(list: &PlainList, relative: bool) -> String {
    let complex = |c: &Vec<(char, Vec<Plain>)>| -> String {
        let mut out = String::new();
        for (i, (how, simples)) in c.iter().enumerate() {
            if i > 0 || relative {
                out.push(*how);
            }
            for s in simples {
                out += &match s {
                    Plain::Tag(t) => t.to_string(),
                    Plain::Class(c) => format!(".{c}"),
                    Plain::Is(l) => format!(":is({})", write_list(l, false)),
                    Plain::Not(l) => format!(":not({})", write_list(l, false)),
                    Plain::Has(l) => format!(":has({})", write_list(l, true)),
                    Plain::Nth(a, b, end, of) => {
                        let last = if *end { "last-" } else { "" };
                        match of {
                            Some(l) => format!(":nth-{last}child({a}n{b:+} of {})", write_list(l, false)),
                            None => format!(":nth-{last}of-type({a}n{b:+})"),
                        }
                    }
                };
            }
        }
        out
    };
    list.iter().map(complex).collect::<Vec<_>>().join(",")
}

/// The elements that are so related to `n`: what it is in, or what is in it (`down`).
fn related<'a>(n: Node<'a>, how: char, down: bool) -> Vec<Node<'a>> {
    let elements = |n: Node<'a>| n.items().filter(|n| n.kind() == Kind::Element).collect::<Vec<_>>();
    let siblings = n.parent().map(elements).unwrap_or_default();
    let at = siblings.iter().position(|s| s.id() == n.id()).unwrap();
    let parent = n.parent().filter(|p| p.kind() == Kind::Element);
    match (how, down) {
        ('>', false) => parent.into_iter().collect(),
        (' ', false) => std::iter::successors(parent, |p| p.parent().filter(|p| p.kind() == Kind::Element)).collect(),
        ('+', false) => siblings[..at].last().copied().into_iter().collect(),
        ('~', false) => siblings[..at].to_vec(),
        ('>', true) => elements(n),
        (' ', true) => elements(n).into_iter().flat_map(|c| [vec![c], related(c, ' ', true)].concat()).collect(),
        ('+', true) => siblings.get(at + 1).copied().into_iter().collect(),
        _ => siblings[at + 1..].to_vec(),
    }
}

fn plain_matches(c: &[(char, Vec<Plain>)], n: Node) -> bool {
    let Some(((how, simples), before)) = c.split_last() else { return true };
    simples.iter().all(|s| plain_simple(s, n))
        && (before.is_empty() || related(n, *how, false).into_iter().any(|m| plain_matches(before, m)))
}

fn plain_has(c: &[(char, Vec<Plain>)], n: Node) -> bool {
    let Some(((how, simples), after)) = c.split_first() else { return true };
    related(n, *how, true).into_iter().any(|m| simples.iter().all(|s| plain_simple(s, m)) && plain_has(after, m))
}

fn plain_simple(s: &Plain, n: Node) -> bool {
    let any = |l: &PlainList, n: Node| l.iter().any(|c| plain_matches(c, n));
    match s {
        Plain::Tag(t) => *t == "*" || n.name() == Some(t),
        Plain::Class(c) => n.attr("class").unwrap_or("").split(' ').any(|k| k == *c),
        Plain::Is(l) => any(l, n),
        Plain::Not(l) => !any(l, n),
        Plain::Has(l) => l.iter().any(|c| plain_has(c, n)),
        Plain::Nth(a, b, end, of) => {
            let counts = |m: Node| of.as_ref().map_or(m.name() == n.name(), |l| any(l, m));
            let place = 1 + related(n, '~', *end).into_iter().filter(|m| counts(*m)).count() as i32;
            counts(n) && (0..100).any(|k| a * k + b == place)
        }
    }
}

fn random_tree(r: &mut Rng, size: usize) -> Document {
    let mut doc = Document::parse_xml("<a/>").unwrap();
    let mut nodes = vec![doc.xml_element().unwrap()];
    for _ in 0..size {
        let parent = nodes[r.below(nodes.len())];
        let class = ["", "x", "y", "x y"][r.below(4)];
        let value = Value::Element {
            name: ["a", "b", "c"][r.below(3)].into(),
            attrs: vec![("class".into(), class.into())],
            children: vec!["text".into()],
        };
        nodes.push(doc.push(parent, value).unwrap());
    }
    doc
}

#[test]
fn searches_find_what_the_definitions_say() {
    let mut r = Rng(37);
    let mut found = 0;
    for round in 0..1500 {
        let size = 1 + r.below(25);
        let doc = random_tree(&mut r, size);
        // (now and then so many that they need more than one word of bits)
        let list = if round % 50 == 0 {
            (0..12).flat_map(|_| plain_list(&mut r, 1, true, 9)).collect()
        } else {
            plain_list(&mut r, 2, true, 4)
        };
        let text = write_list(&list, false);
        let selector = Selector::parse(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
        let written = selector.to_string();
        let all = doc.query_all("*").unwrap();
        let want: Vec<NodeId> =
            all.iter().filter(|n| list.iter().any(|c| plain_matches(c, **n))).map(|n| n.id()).collect();
        let ids = |s: &Selector| s.query_all(top(&doc)).iter().map(|n| n.id()).collect::<Vec<_>>();
        assert_eq!(ids(&selector), want, "{text}\n{}", doc.to_xml(doc.root(), &Default::default()).unwrap());
        assert_eq!(ids(&Selector::parse(&written).unwrap()), want, "{written}");
        found += want.len();
        // One at a time, alone and with what was found kept, and from below
        let mut matcher = Matcher::new(&selector, &doc);
        for n in &all {
            let right = want.contains(&n.id());
            assert_eq!((selector.matches(*n), matcher.matches(*n)), (right, right), "{text}");
            let near = std::iter::successors(Some(*n), |n| n.parent()).find(|n| want.contains(&n.id())).map(|n| n.id());
            assert_eq!(selector.closest(*n).map(|n| n.id()), near, "{text}");
            assert_eq!(matcher.closest(*n).map(|n| n.id()), near, "{text}");
        }
        let under = all[r.below(all.len())];
        let inside = |id: &NodeId| {
            let mut above = std::iter::successors(doc.parent(*id), |p| doc.parent(*p));
            above.any(|p| p == under.id())
        };
        let part: Vec<NodeId> = want.iter().copied().filter(inside).collect();
        assert_eq!(selector.query_all(under).iter().map(|n| n.id()).collect::<Vec<_>>(), part, "{text}");
    }
    assert!(found > 3000, "{found}");
}

// ---- What is said in the documentation

fn ids(doc: &Document, selector: &str) -> String {
    let found = doc.query_all(selector).unwrap_or_else(|e| panic!("{selector}: {e}"));
    found.iter().map(|n| n.attr("id").unwrap_or("?")).collect::<Vec<_>>().join(" ")
}

#[test]
fn templates_are_pages_of_their_own() {
    let page = "<!doctype html><p id=a><template id=t><p id=b><b id=c></b></p><template><p id=d></template></template><p id=e>";
    let doc = Document::parse_html(page).unwrap();
    assert_eq!(ids(&doc, "p"), "a e");
    assert_eq!(ids(&doc, ":not(p, html, head, body)"), "t");
    assert_eq!(ids(&doc, ":has(b)"), "");
    let t = by_id(&doc, "t");
    let inside: Vec<_> = t.query_all("p").unwrap().iter().map(|n| n.attr("id")).collect();
    assert_eq!(inside, [Some("b")]);
    let c = by_id(&doc, "c");
    assert!(c.matches("p > b").unwrap() && !c.matches("template b").unwrap() && c.matches(":not(html b)").unwrap());
    assert!(by_id(&doc, "b").matches("p:first-child:has(b)").unwrap());
    assert!(c.closest("template").unwrap().is_none());
    let matcher_of = |s: &str| {
        let s = Selector::parse(s).unwrap();
        let mut m = Matcher::new(&s, &doc);
        (0..20).map(|_| m.closest(c).is_some()).collect::<Vec<_>>()
    };
    assert_eq!(matcher_of("body template, x y"), [false; 20]);
    assert_eq!(matcher_of("p b, x y"), [true; 20]);
}

#[test]
fn quirks_mode_and_case() {
    let body = "<p id=One class=Big>";
    let quirks = Document::parse_html(body).unwrap();
    let strict = Document::parse_html(&format!("<!doctype html>{body}")).unwrap();
    let xml = Document::parse_xml(r#"<r><P id="One" class="Big"/></r>"#).unwrap();
    for (selector, in_quirks, in_strict, in_xml) in [
        ("#one", "One", "", ""),
        (".BIG", "One", "", ""),
        ("P", "One", "One", "One"),
        ("p", "One", "One", ""),
        ("[ID=One]", "One", "One", ""),
        ("[id=one i]", "One", "One", "One"),
        (":not(.big)[id]", "", "One", "One"),
    ] {
        assert_eq!(ids(&quirks, selector), in_quirks, "{selector}");
        assert_eq!(ids(&strict, selector), in_strict, "{selector}");
        assert_eq!(ids(&xml, selector), in_xml, "{selector}");
    }
}

#[test]
fn forms_links_and_directions() {
    let page = "<!doctype html><html lang=en><form>
        <select id=s1><option id=o1 disabled><optgroup id=g disabled><option id=o2></optgroup><option id=o3><option id=o4></select>
        <select id=s2 required><option id=o5 selected><option id=o6 selected></select>
        <select id=s3 multiple><option id=o7 selected><option id=o8 selected><option id=o9></select>
        <select id=s4 size=3><option id=o0></select>
        <fieldset id=f disabled><legend id=l1><input id=i1></legend><legend id=l2><input id=i2></legend><input id=i3></fieldset>
        <input id=i4 type=checkbox checked required><input id=i5 type=hidden required><input id=i6 readonly placeholder=x>
        <textarea id=t1 placeholder=x></textarea><textarea id=t2 placeholder=x>y</textarea></form>
        <div id=d1 contenteditable><b id=b1></b><b id=b2 contenteditable=false></b></div>
        <details id=d2 open></details><my-part id=m></my-part>
        <div id=r dir=rtl><i id=r1></i><i id=r2 dir=ltr></i><i id=r3 dir=auto>12 \u{5D0} a</i><bdi id=r4>a</bdi><bdi id=r5></bdi></div>
        <svg><a id=a1 href=x></a></svg><a id=a2></a><a id=a3 href></a><link id=k href=x>";
    let doc = Document::parse_html(page).unwrap();
    for (selector, want) in [
        (":checked", "o3 o6 o7 o8 i4"),
        ("option:disabled", "o1 o2"),
        (":is(input, fieldset, optgroup, select):disabled", "g f i2 i3"),
        ("select:enabled", "s1 s2 s3 s4"),
        (":required", "s2 i4"),
        ("input:optional", "i1 i2 i3 i5 i6"),
        (":read-write", "i1 t1 t2 d1 b1"),
        ("input:read-only", "i2 i3 i4 i5 i6"),
        (":placeholder-shown", "i6 t1"),
        (":open", "d2"),
        ("div ~ :not(:defined)", "m"),
        (":link", "a1 a3"),
        (":any-link:visited", ""),
        ("#r *:dir(rtl)", "r1 r3"),
        ("#r *:dir(ltr)", "r2 r4 r5"),
        ("details:lang(en)", "d2"),
        ("details:lang(\"\", de)", ""),
        (":root > body > form ~ details", "d2"),
        ("input:hover, input:focus-visible, input:valid, input::before", ""),
    ] {
        assert_eq!(ids(&doc, selector), want, "{selector}");
    }
}

#[test]
fn languages_that_a_page_says_elsewhere() {
    let page =
        "<!doctype html><meta http-equiv=Content-Language content=' de-AT x'><p id=a><p id=b lang=''><p id=c lang=fr>";
    let doc = Document::parse_html(page).unwrap();
    assert_eq!(ids(&doc, "p:lang(de)"), "a");
    assert_eq!(ids(&doc, "p:lang('')"), "b");
    assert_eq!(ids(&doc, "p:not(:lang('*'))"), "b");
    let xml = Document::parse_xml(r#"<r xml:lang="ja"><a id="a"/><a id="b" lang="fr"/></r>"#).unwrap();
    assert_eq!(ids(&xml, "a:lang(ja)"), "a b");
}

#[test]
fn namespaces_in_xml() {
    let text = r#"<r xmlns="u:1" xmlns:p="u:2"><p:a id="a" p:k="v"/><a id="b" k="v"/><a id="c" xmlns=""/><q:a id="d" xmlns:q="u:2"/></r>"#;
    let doc = Document::parse_xml(text).unwrap();
    let with = |selector: &str, namespaces: &[(&str, &str)]| {
        let s = Selector::parse_with(selector, &SelectorOptions { namespaces, ..Default::default() }).unwrap();
        s.query_all(top(&doc)).iter().map(|n| n.attr("id").unwrap()).collect::<Vec<_>>().join(" ")
    };
    let two = [("x", "u:2")];
    assert_eq!(with("a", &two), "a b c d");
    assert_eq!(with("x|a", &two), "a d");
    assert_eq!(with("|a", &two), "c");
    assert_eq!(with("a", &[("", "u:1")]), "b");
    assert_eq!(with("*|a", &[("", "u:1")]), "a b c d");
    assert_eq!(with("[x|k]", &two), "a");
    assert_eq!(with("[k]", &two), "b");
    assert_eq!(with("[*|k=v]", &two), "a b");
    assert_eq!(with("a:first-of-type", &two), "a b c");
    let e = Selector::parse("z|a").unwrap_err();
    assert_eq!(e.to_string(), "line 1, column 1: the prefix 'z' stands for no namespace");
}

#[test]
fn a_document_may_be_one_element() {
    let value = Value::Element { name: "a".into(), attrs: vec![], children: vec![] };
    let mut doc = Document::from_value(&value).unwrap();
    doc.push(doc.root(), value).unwrap();
    assert_eq!(doc.query_all("a").unwrap().len(), 2);
    assert_eq!(doc.query("a").unwrap().unwrap().id(), doc.root());
    assert_eq!(doc.query_all("a:root:has(a:only-child), a > a").unwrap().len(), 2);
    let json = Document::parse_json("[1, {\"a\": null}]").unwrap();
    assert!(json.query_all("*").unwrap().is_empty() && !top(&json).matches("*").unwrap());
}

#[test]
fn errors_and_limits() {
    let e = |s: &str| Selector::parse(s).unwrap_err().to_string();
    assert_eq!(e(""), "expected a selector");
    assert_eq!(e("a, "), "line 1, column 3: expected a selector");
    assert_eq!(e("a >"), "line 1, column 3: expected a selector after this");
    assert_eq!(e("a\n!b"), "line 2, column 1: expected a selector, found '!'");
    assert_eq!(e("[a=]"), "line 1, column 3: expected a name or a string to compare with");
    assert_eq!(e("p::before b"), "line 1, column 11: nothing can follow a pseudo-element");
    assert_eq!(e(":nth-child(x)"), "line 1, column 1: expected a formula in ':nth-child()', as in '2n+1'");
    assert_eq!(e(&"a".repeat(10_001)), "the selector is longer than the limit of 10000 bytes");
    let deep = |n: usize| format!("{}a{}", ":not(".repeat(n), ")".repeat(n));
    assert!(Selector::parse(&deep(16)).is_ok());
    assert_eq!(e(&deep(17)), "line 1, column 81: selectors nest deeper than the limit of 16");
    let opts = SelectorOptions { max_depth: 1000, max_length: 100_000, namespaces: &[] };
    assert!(Selector::parse_with(&deep(100), &opts).is_ok());
    assert!(Selector::parse_with(&deep(101), &opts).is_err());
    assert_eq!(Selector::parse(":is(b, i~(").unwrap().to_string(), ":is(b, i~())");
    let odd = Selector::parse(":is(b, c \\\n, d)").unwrap().to_string();
    assert_eq!(Selector::parse(&odd).unwrap().to_string(), odd);
    // What is too deep in a list that forgives is left out of it.
    let list = format!(":is(b, {})", deep(16));
    assert_eq!(Selector::parse(&list).unwrap().specificities()[0], Specificity { ids: 0, classes: 0, types: 1 });
    let long = parse_components(&"a,".repeat(10_000)).unwrap();
    assert!(Selector::from_components(&long, &SelectorOptions::default()).is_err());
}

#[test]
fn a_matcher_can_be_asked_from_several_places() {
    let doc = Document::parse_html("<div id=a><p id=p><b></b></p></div><div id=b><p id=q></p></div>").unwrap();
    let s = Selector::parse(":not(:not(:scope > p))").unwrap();
    let mut m = Matcher::new(&s, &doc);
    for _ in 0..3 {
        for (from, want) in [("a", "p"), ("b", "q")] {
            assert_eq!(m.query(by_id(&doc, from)).unwrap().attr("id"), Some(want));
        }
    }
}

// ---- Time

/// Checks that `make(4n)` does not take much longer than four times `make(n)`.
fn grows_in_step(name: &str, make: impl Fn(usize) -> (Document, String)) {
    let time = |n: usize| {
        let (doc, selector) = make(n);
        let opts = SelectorOptions { max_length: 1 << 20, ..Default::default() };
        let selector = Selector::parse_with(&selector, &opts).unwrap();
        let run = || {
            let start = Instant::now();
            std::hint::black_box(selector.query_all(top(&doc)).len());
            start.elapsed()
        };
        (0..3).map(|_| run()).min().unwrap()
    };
    let (mut once, mut four) = (Duration::ZERO, Duration::ZERO);
    // (a busy machine can be slow at one of them)
    for _ in 0..4 {
        (once, four) = (time(3_000), time(12_000));
        if four < once * 10 + Duration::from_millis(20) {
            return;
        }
    }
    panic!("{name}: {once:?}, and {four:?} for four times as much");
}

/// One element in another, `n` deep: XML with no limit, as HTML's own is 512 or so.
fn nested(n: usize) -> Document {
    let mut doc = Document::parse_xml("<a/>").unwrap();
    let mut at = doc.xml_element().unwrap();
    let value = Value::Element { name: "a".into(), attrs: vec![("class".into(), "x".into())], children: vec![] };
    for _ in 1..n {
        at = doc.push(at, value.clone()).unwrap();
    }
    doc
}

fn flat(n: usize, one: &str) -> Document {
    Document::parse_html(&format!("<!doctype html><body>{}", one.repeat(n))).unwrap()
}

#[test]
fn hostile_searches_take_time_in_step_with_the_document() {
    for selector in [
        "a a a a a a a a a a a a a a b",
        "a > a a > a a > a a > a b",
        ":has(b)",
        ":has(a a a a a b)",
        ":not(a a b):has(:is(a a b) > a)",
        ":nth-last-child(1 of a a a) a b",
        ":lang(en)",
        ":dir(rtl)",
        ":read-write",
    ] {
        grows_in_step(selector, |n| (nested(n), selector.to_string()));
    }
    for (selector, open, item) in [
        ("input:disabled", "<fieldset>", "<input>"),
        ("option:checked", "<div>", "<option>"),
        (":lang(fr)", "<ul><li>", "<b></b>"),
        (":dir(rtl)", "<table><tr><td>", "<b></b>"),
        ("p:read-write", "<i>", "<p></p>"),
    ] {
        grows_in_step(selector, |n| {
            let page = format!("<!doctype html>{}{}", open.repeat(n / 10), item.repeat(n));
            (
                Document::read_html(page.as_bytes(), &ReadOptions { limits: Limits::none(), ..Default::default() })
                    .unwrap(),
                selector.to_string(),
            )
        });
    }
    for selector in [
        "p ~ p ~ p ~ p ~ p ~ p ~ b",
        "p + p + p ~ p + p b",
        "p:has(~ p ~ p ~ b)",
        "p:has(+ p + p + b)",
        "p:nth-child(2n+1 of :not(p + p + p))",
        "p:nth-last-child(5n of p ~ p)",
        "p:nth-last-of-type(3)",
        "p:last-child, p:only-of-type",
        ":not(:has(b)) > :not(p ~ b)",
    ] {
        grows_in_step(selector, |n| (flat(n, "<p>"), selector.to_string()));
    }
    grows_in_step("options", |n| {
        let page = format!("<!doctype html><select>{}", "<option>".repeat(n));
        (Document::parse_html(&page).unwrap(), "option:checked, option:disabled".into())
    });
    grows_in_step("legends", |n| {
        let page = format!(
            "<!doctype html><fieldset disabled>{}{}",
            "<i></i>".repeat(n),
            "<legend><input></legend>".repeat(n)
        );
        (Document::parse_html(&page).unwrap(), "input:disabled".into())
    });
    grows_in_step("directions", |n| (flat(n, "<p dir=auto><b>1</b>"), ":dir(rtl)".into()));
    grows_in_step("declarations", |n| {
        let declared: String = (0..n).map(|i| format!(" xmlns:n{i}='u:{i}'")).collect();
        let used: String = (0..n).map(|i| format!("<n{i}:a/>")).collect();
        (Document::parse_xml(&format!("<r{declared}>{used}</r>")).unwrap(), "|a, a:first-of-type".into())
    });
}

/// What an element has from those around it is remembered on the way: asked of one element alone, or of all in any order, the
/// answer is the same.
#[test]
fn what_comes_from_around_an_element_is_the_same_however_it_is_asked() {
    const OPEN: &[&str] = &[
        "<div>",
        "<div dir=rtl>",
        "<div dir=ltr>",
        "<div dir=auto>",
        "<bdi>\u{5d0}",
        "<section lang=fr>",
        "<section lang=''>",
        "<div contenteditable>",
        "<div contenteditable=false>",
        "<div contenteditable=x>",
        "<fieldset>",
        "<fieldset disabled>",
        "<legend>",
        "<select>",
        "<select multiple>",
        "<svg xml:lang=en><g>",
    ];
    const LEAF: &[&str] =
        &["<input>", "<option>", "<option selected>", "<p></p>", "<button>a</button>", "\u{5d0}", "b"];
    let selectors = [":lang(fr)", ":lang(en)", ":dir(rtl)", ":read-write", ":disabled", ":checked"];
    let selectors = selectors.map(|s| Selector::parse(s).unwrap());
    let mut seed = 7u32;
    let mut below = |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 12) as usize % n
    };
    let mut found = [0; 6];
    for _ in 0..300 {
        let mut page = String::from("<!doctype html>");
        for _ in 0..30 {
            match below(5) {
                0 | 1 => page.push_str(OPEN[below(OPEN.len())]),
                2 => page.push_str(["</div>", "</fieldset>", "</section>", "</legend>", "</select>"][below(5)]),
                _ => page.push_str(LEAF[below(LEAF.len())]),
            }
        }
        let doc = Document::parse_html(&page).unwrap();
        let all = doc.query_all("*").unwrap();
        for (s, found) in selectors.iter().zip(&mut found) {
            let alone: Vec<bool> = all.iter().map(|e| Matcher::new(s, &doc).matches(*e)).collect();
            let mut m = Matcher::new(s, &doc);
            let mut backwards: Vec<bool> = all.iter().rev().map(|e| m.matches(*e)).collect();
            backwards.reverse();
            assert_eq!(alone, backwards, "{s}: {page}");
            let count = alone.iter().filter(|b| **b).count();
            assert_eq!(s.query_all(doc.node(doc.root()).unwrap()).len(), count, "{s}: {page}");
            *found += count;
        }
    }
    assert!(found.iter().all(|n| *n > 100), "{found:?}");
}

#[test]
fn hostile_selectors_take_time_in_step_with_their_length() {
    let doc = |_| nested(200);
    grows_in_step("compounds", |n| (doc(n), "a ".repeat(n / 4)));
    grows_in_step("selectors", |n| (doc(n), vec!["a > b"; n / 4].join(",")));
    grows_in_step("lists", |n| (doc(n), "a:not(b b)".to_string() + &":not(b b)".repeat(n / 40)));
    grows_in_step("has", |n| (doc(n), "a:has(b)".to_string() + &":has(b)".repeat(n / 40)));
    let brackets = "[".repeat(100_000);
    assert!(Selector::parse_with(&brackets, &SelectorOptions { max_length: 1 << 20, ..Default::default() }).is_err());
}

#[test]
fn asking_one_at_a_time_with_a_matcher_is_quick() {
    let time = |n: usize| {
        let doc = flat(n, "<p>");
        let s = Selector::parse("p ~ p:not(b p)").unwrap();
        let start = Instant::now();
        let mut m = Matcher::new(&s, &doc);
        let body = doc.query("body").unwrap().unwrap();
        assert_eq!(body.items().filter(|p| m.matches(*p)).count(), n - 1);
        start.elapsed()
    };
    let (once, four) = (0..4).map(|_| (time(3_000), time(12_000))).min_by_key(|t| t.1).unwrap();
    assert!(four < once * 10 + Duration::from_millis(20), "{once:?} {four:?}");
}
