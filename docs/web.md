# Web documents

brightkiln reads the web's own formats as browsers read them: **HTML** pages, however broken, **CSS** as data, CSS
**selectors** to find things with, the web's 40 text **encodings**, and **URLs** with international **host names**.
All of it is written in brightkiln, follows the standards step by step, and is held to the web's own test suites. It
is data only: no layout, no scripts, nothing fetched. It is the same library from every language: Rust
(`brightkiln::web`, and HTML in `brightkiln::data`), C (`bk_html_*`, `bk_css_*`, `bk_url_*` and more, with
`-DBK_HTML`: [C API](c-api.md#web-documents)) and Python (`brightkiln.web`: [reference](reference.md#web), and
`brightkiln.data`: [reference](reference.md#data)).

The page_lab demo ([Rust](../demos/web/page_lab.rs), [C](../demos/web/page_lab.c),
[Python](../demos/web/page_lab.py)) does a whole job with it: it reads a page as people write them, lists its links
and style rules, cleans it and writes it back.

In Rust it is the cargo feature `html`, on by default. Every example below is run by the test suite.

## The shape of it

| Idea | Rust | C | Python |
|---|---|---|---|
| a page as a tree | `Document::parse_html`, `read_html`, `load_html` | `bk_html_parse`, `bk_html_load` | `Document.parse(page, "html")`, `Document.load` |
| what is wrong with it | `Document::read_html_report` | the same calls' `out_report` | `Document.parse_html_report` |
| a piece of a page | `Document::read_html_fragment` | `bk_html_parse_fragment` | `Document.parse_html_fragment` |
| what is in an element | `inner_html`, `set_inner_html` | `bk_html_inner`, `bk_html_set_inner` | `Node.inner_html` |
| all its text | `Node::text_content` | `bk_data_node_text_content` | `Node.text_content` |
| writing | `to_html`, `save_html` | `bk_html_write`, `bk_html_save` | `dumps("html")`, `save` |
| tags as they come | `HtmlReader` | `bk_data_reader_new_html` | `data.Reader("html")` |
| finding | `query`, `query_all`, `matches`, `closest` | `bk_data_query`, `_query_all`, `_matches`, `_closest` | the same as in Rust |
| a selector read once | `web::css::Selector` | `BkCssSelector *` | `web.Selector` |
| a style sheet | `web::css::StyleSheet` | `bk_css_parse`, a data document | `web.parse_css`, a data document |
| an encoding | `web::encoding::Encoding` | `BK_ENCODING_*` | its name, or any of its labels |
| a URL | `web::url::Url` | `BkUrl *` | `web.Url` |
| host names | `web::idna` | `bk_idna_*` | `web.host_to_ascii`, `web.host_to_unicode` |

A page is a `Document` like one from JSON or XML ([data formats](tutorial.md#18-data-formats)): the same nodes,
places in the file, ways to change it and binary form.

## Reading a page

There is no such thing as a page that cannot be read. The HTML Standard says what becomes of every mistake, and
brightkiln does that: tags left out are put in, those that are misplaced are moved, and the tree is the one that a
browser's `document` has. Only [limits](#limits-and-safety) make reading fail.

```rust
use brightkiln::data::Document;

let mut page = Document::parse_html("<title>Kiln</title><p>One <b>two<p>Three & four").unwrap();
let texts: Vec<String> = page.query_all("p").unwrap().iter().map(|p| p.text_content()).collect();
assert_eq!(texts, ["One two", "Three & four"]);

let p = page.query("p").unwrap().unwrap().id();
page.set_inner_html(p, "A <i>new</i> start", &Default::default()).unwrap();
page.set_attr(p, "class", "intro").unwrap();
let html = page.to_html(page.root(), &Default::default()).unwrap();
assert_eq!(
    html,
    "<html><head><title>Kiln</title></head><body><p class=\"intro\">A <i>new</i> start</p>\
     <p><b>Three &amp; four</b></p></body></html>"
);
```

```python
from brightkiln import data

page = data.Document.parse("<title>Kiln</title><p>One <b>two<p>Three & four", "html")
assert [p.text_content for p in page.query_all("p")] == ["One two", "Three & four"]

p = page.query("p")
p.inner_html = "A <i>new</i> start"
p.set_attr("class", "intro")
assert page.dumps("html") == (
    '<html><head><title>Kiln</title></head><body><p class="intro">A <i>new</i> start</p>'
    '<p><b>Three &amp; four</b></p></body></html>')
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const char *html = "<title>Kiln</title><p>One <b>two<p>Three & four";
  BkDataDoc *page = NULL;
  uint32_t p = 0;
  char text[200];
  size_t n = 0;
  if (bk_html_parse((const uint8_t *)html, strlen(html), NULL, NULL, NULL, &page, NULL)) return 1;
  if (bk_data_query(page, 0, S("p"), &p) != 1) return 2;
  if (bk_data_node_text_content(page, p, (uint8_t *)text, sizeof text, &n) || n != strlen("One two")) return 3;

  if (bk_html_set_inner(page, p, S("A <i>new</i> start"), NULL, NULL)) return 4;
  if (bk_data_element_set_attr(page, p, S("class"), S("intro"))) return 5;
  if (bk_html_write(page, p, NULL, NULL, (uint8_t *)text, sizeof text, &n)) return 6;
  const char *want = "<p class=\"intro\">A <i>new</i> start</p>";
  bk_data_doc_free(page);
  return n == strlen(want) && memcmp(text, want, n) == 0 ? 0 : 7;
}
```

- **An element's text**: `text_content` has all of it, as in a page. (Python's `Node.text` and C's
  `bk_data_element_text`, made for XML, have only what is directly in the element.)
- **Text goes in as text.** To put words into a page, add them as a string (`push`, `add`): they are escaped as they
  are written. `inner_html` reads them as HTML, and with someone else's words that is how pages are broken into.
- **Fragments**: the same text is read differently in different places. `<td>` means something in a `<tr>` and
  nothing in a `<div>`. A fragment is read with its context, `"tr"` or `"svg g"`; setting the inner HTML takes the
  element it is for.
- **Namespaces**: `<svg>` and `<math>` in a page belong to other languages, which `html_namespace` tells. In Python
  and C, elements that you make for a page have to say `"html"` themselves (`data.Element("p", {}, [], "html")`,
  `BK_DATA_K_HTML_ELEMENT`), or read them from text.
- **Quirks**: `html_quirks` says whether a browser would lay the page out as very old ones did, which is what it
  does without a `<!DOCTYPE html>`.

### Encodings and errors

Bytes are read in the encoding that their byte order mark says, else the `encoding` option, else the page's
`<meta>`, else the `fallback` option (UTF-8 unless given; `windows-1252` suits old pages in western languages). A
report has the encoding, and the errors the standard names, with their places:

```rust
use brightkiln::data::{Document, HtmlOptions, ReadOptions};

let opts = ReadOptions { html: HtmlOptions { max_errors: 100, ..Default::default() }, ..Default::default() };
let (page, report) = Document::read_html_report(b"<meta charset=latin1>\n<p id=a id=b>caf\xE9", &opts).unwrap();
assert_eq!(page.query("p").unwrap().unwrap().text_content(), "café");
assert_eq!(report.encoding.name(), "windows-1252"); // which is what "latin1" is on the web
let e = report.errors.last().unwrap();
assert_eq!((e.pos.line, e.code), (2, "duplicate-attribute"));
```

```python
from brightkiln import data

page, report = data.Document.parse_html_report(b"<meta charset=latin1>\n<p id=a id=b>caf\xe9")
assert page.query("p").text_content == "café"
assert report.encoding == "windows-1252"               # which is what "latin1" is on the web
assert (report.errors[-1].pos.line, report.errors[-1].code) == (2, "duplicate-attribute")
```

### Writing

A page is written as browsers write theirs (`innerHTML`), so the same tree gives the same text. Reading it again
gives the same tree, but for a few trees that HTML has no way to write (a `<p>` in a `<p>`, made in code). Saving
writes UTF-8, and starts the file with a byte order mark if the page does not say `<meta charset=utf-8>`. A page can
also be written as XML, which gives XHTML, and in the binary form.

### Large pages: a stream

`HtmlReader` gives the tags, texts and comments as they were written, a piece of the input at a time. That is no tree:
`<p>one<p>two` has two starts and no ends.

```rust
use brightkiln::data::{HtmlEvent, HtmlReader, ReadOptions, Step};

let mut reader = HtmlReader::new(&ReadOptions::default());
let mut pieces = [&b"<a hr"[..], b"ef=x>one</a><a href=y>two"].into_iter();
let mut links = Vec::new();
loop {
    match reader.next().unwrap() {
        Step::Event(HtmlEvent::Start { name, attrs, .. }, _) if name == "a" => links.push(attrs[0].value.clone()),
        Step::Event(..) => {}
        Step::NeedMore => match pieces.next() {
            Some(p) => reader.feed(p).unwrap(),
            None => reader.finish(),
        },
        Step::End => break,
    }
}
assert_eq!(links, ["x", "y"]);
```

```python
from brightkiln import data
import io

page = io.BytesIO(b"<a href=x>one</a><a href=y>two")       # or a file, or a download
with data.Reader("html", page, chunk_size=8) as reader:
    links = [dict(e.attrs)["href"] for e in reader if e.kind == "start_element" and e.name == "a"]
assert links == ["x", "y"]
```

## Finding things: selectors

`query` gives the first element that a CSS selector matches, `query_all` all of them in the page's order. From a
node they look under it. `matches` asks about one element, and `closest` looks from one upwards. They work on XML
too.

```rust
use brightkiln::data::Document;
use brightkiln::web::css::Selector;

let page = Document::parse_html(
    "<ul id=menu><li class=new>Scone<li>Bun<li class='new big'>Tart</ul><p><a href=/order>Order</a>",
).unwrap();
let new: Vec<_> = page.query_all("#menu > li.new").unwrap().iter().map(|n| n.text_content()).collect();
assert_eq!(new, ["Scone", "Tart"]);
assert!(page.query("p:has(> a[href^='/'])").unwrap().is_some());
let tart = page.query("li:last-child").unwrap().unwrap();
assert_eq!(tart.closest("ul").unwrap().unwrap().attr("id"), Some("menu"));

let selector = Selector::parse("li:not(.new), a").unwrap(); // read once, to be used often
let root = page.node(page.root()).unwrap();
assert_eq!(selector.query_all(root).len(), 2);
assert_eq!(Selector::parse("li:nope").unwrap_err().to_string(), "line 1, column 3: ':nope' is no pseudo-class");
```

```python
from brightkiln import data, web

page = data.Document.parse(
    "<ul id=menu><li class=new>Scone<li>Bun<li class='new big'>Tart</ul><p><a href=/order>Order</a>", "html")
assert [n.text_content for n in page.query_all("#menu > li.new")] == ["Scone", "Tart"]
assert page.query("p:has(> a[href^='/'])") is not None
assert page.query("li:last-child").closest("ul").attr("id") == "menu"

selector = web.Selector("li:not(.new), a")                 # read once, to be used often
assert len(selector.query_all(page)) == 2
assert page.query("#" + web.quote_ident("2nd item")) is None      # any text as a name in a selector
```

- Selectors Level 4 is there: `:is()`, `:where()`, `:not()`, `:has()`, `:nth-child(2n+1 of .new)`, `:lang()`,
  `:dir()`, `:scope`, attributes with `i` and `s`, forms (`:checked`, `:disabled`, `:required`) and links
  (`:any-link`).
- What needs a page on a screen is read and matches nothing: `:hover`, `:focus`, `:visited`, `:valid`, `::before`.
- A `<template>`'s contents are not in the page. Search from the template to find them.
- Prefixes such as `svg|a` need a `Selector` made with namespaces. Without a prefix, an element of any namespace is
  found.
- The time goes with the size of the page, whatever the selector: none makes it explode.
- In Python, compare what `query` gives with `is None`. A node with nothing in it, such as a `<br>`, is false like
  an empty list.

## CSS as data

A style sheet is read into its rules, their selectors and declarations, and each value's parts. What a browser would
leave out is left out, and listed as an error if you ask for that. What properties mean, and which exist, is not
known here yet.

In Rust a sheet is a `StyleSheet`, which can be changed and written with `to_string`. In C and Python it is a data
document, whose objects have a `type` (listed in the [reference](reference.md#webparse_csssrc-options)):

```rust
use brightkiln::web::css::{Item, StyleSheet};

let mut sheet = StyleSheet::parse("nav a { color: red; margin: 0 1.5em } @media print { nav { display: none } }").unwrap();
let rule = &mut sheet.rules[0];
let margin = rule.declarations().find(|d| d.is("margin")).unwrap();
assert_eq!(margin.value[0].number().unwrap().value(), 0.0); // its parts: 0, a space and 1.5em
assert!(sheet.rules[1].is_at("media"));

// Take a declaration out, and write the rest.
sheet.rules[0].block.as_mut().unwrap().items.retain(|i| !matches!(i, Item::Declaration(d) if d.is("color")));
assert!(!sheet.to_string().contains("red"));
```

```python
from brightkiln import web

sheet = web.parse_css("nav a { color: red; margin: 0 1.5em }\n@media print { nav { display: none } }")
rule, media = sheet.root["rules"]
assert rule["text"].value == "nav a" and media.pos.line == 2
declarations = {d["name"].value: d for d in rule["items"]}
assert declarations["color"]["text"].value == "red"
assert declarations["margin"]["value"][-1].to_python() == {"type": "dimension", "value": 1.5, "text": "1.5", "unit": "em"}
assert media["at"].value == "media" and media["items"][0]["text"].value == "nav"

style = web.parse_css_declarations("color: red; width: calc(1px + 2%)").to_python()     # a style attribute
assert [d["name"] for d in style["items"]] == ["color", "width"]
```

## Encodings

Text on the web is in UTF-8, and in 39 older encodings. They are found by any of their 228 labels, and read and
written exactly as browsers do, which is not always what the label says: `latin1` and `ascii` are both `windows-1252`.

```rust
use brightkiln::web::encoding::Encoding;

let sjis = Encoding::from_label("shift-jis").unwrap();
let read = sjis.decode(b"\x93\xFA\x96\x7B\xFF");
assert_eq!((&*read.text, read.errors), ("日本\u{FFFD}", 1)); // never fails: what is not valid is U+FFFD
assert_eq!(sjis.decode_strict(b"\x93\xFA\xFF").unwrap_err().offset, 2);
assert_eq!(&*sjis.encode("本☃").bytes, b"\x96\x7B&#9731;"); // as forms send what an encoding lacks
```

```python
from brightkiln import web

assert web.decode(b"\x93\xfa\x96\x7b\xff", "shift-jis") == ("日本\ufffd", "Shift_JIS", 1)
assert web.encode("本☃", "shift-jis").data == b"\x96\x7b&#9731;"
decoder = web.Decoder("shift-jis")                          # for data that comes in pieces
assert decoder.feed(b"\x93") + decoder.feed(b"\xfa") + decoder.finish() == "日"
```

## URLs

`Url` reads a URL as a browser does, resolves relative ones, and has every part, to read and to change.

```rust
use brightkiln::web::url::{percent_encode, Url, UrlParams};

let page = Url::parse("https://example.com/docs/guide/index.html").unwrap();
let mut url = page.join("../search?q=clay&page=2#top").unwrap();
assert_eq!(url.to_string(), "https://example.com/docs/search?q=clay&page=2#top");
assert_eq!(url.params().get("q"), Some("clay"));
url.set_params(&[("q", "clay & fire")].into_iter().collect::<UrlParams>());
url.set_fragment(None);
assert_eq!(url.to_string(), "https://example.com/docs/search?q=clay+%26+fire");
assert_eq!(percent_encode("a/b"), "a%2Fb"); // for one part made from any text
assert_eq!(Url::parse("example.com").unwrap_err().code, "missing-scheme-non-relative-URL");
```

```python
from brightkiln import web

page = web.Url("https://example.com/docs/guide/index.html")
url = page.join("../search?q=clay&page=2#top")
assert str(url) == "https://example.com/docs/search?q=clay&page=2#top"
assert url.params == [("q", "clay"), ("page", "2")]
url.params = {"q": "clay & fire"}
url.hash = ""
assert str(url) == "https://example.com/docs/search?q=clay+%26+fire"
try:
    web.Url("example.com")
except web.UrlError as e:
    assert e.code == "missing-scheme-non-relative-URL"
```

```c
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUrl *page = NULL, *url = NULL;
  char text[200];
  size_t n = 0;
  if (bk_url_parse(S("https://example.com/docs/guide/index.html"), NULL, 0, &page)) return 1;
  if (bk_url_parse(S("../search?q=clay#top"), page, 0, &url)) return 2;
  if (bk_url_set(url, BK_URL_HASH, S(""))) return 3;
  if (bk_url_get(url, BK_URL_HREF, (uint8_t *)text, sizeof text, &n)) return 4;
  const char *want = "https://example.com/docs/search?q=clay";
  bk_url_free(url);
  bk_url_free(page);
  return n == strlen(want) && memcmp(text, want, n) == 0 ? 0 : 5;
}
```

- Two URLs are the same place if they are the same text once read: `HTTP://Example.COM:80/a/../b` is
  `http://example.com/b`.
- `origin` is what browsers go by to tell sites apart. Compare origins, never the start of the text:
  `https://example.com.other.example/` starts with `https://example.com` too.
- To show a URL to people, use `to_display` (`display`): the domain in its own script, and no user name, which could
  be made to look like the host.
- `parse_report` and Python's `check_url` list what the standard would rather have otherwise in a URL that works all
  the same.

### Host names

`bücher.example` is `xn--bcher-kva.example` to the machines that find it. URLs do that by themselves; `web::idna`
and Python's `host_to_ascii` and `host_to_unicode` are for names alone. They ask what browsers ask, or, with the
strict options, everything that the DNS wants of a name.

```rust
use brightkiln::web::idna::{to_ascii, to_unicode, IdnaOptions};

assert_eq!(to_ascii("Bücher.example", &IdnaOptions::default()).unwrap(), "xn--bcher-kva.example");
assert_eq!(to_unicode("xn--bcher-kva.example", &IdnaOptions::default()).0, "bücher.example");
assert!(to_ascii("a_b.example", &IdnaOptions::strict()).is_err());
```

```python
from brightkiln import web

assert web.host_to_ascii("Bücher.example") == "xn--bcher-kva.example"
assert web.host_to_unicode("xn--bcher-kva.example") == ("bücher.example", None)
```

## Limits and safety

- Nothing here panics, and nothing recurses with the depth of its input. Reading takes the usual limits
  (`max_depth`, `max_string`, `max_nodes`, `max_input`). An element too deep in a page is an error.
- A page may be 4,096 levels deep unless you say otherwise. JSON and XML may be 256, but pages get deeper with every
  tag that they leave open, in browsers too. (A `max_depth` of 256 is taken as not saying otherwise.) All that is done
  with a page works at any depth, but for making a Rust `Value` of it (512 levels), and Python's own `repr`, `==` and
  copying of what `loads_html` gives, which raise `RecursionError` past some hundred. A `Document` has no such limit.
  Written as XML, a page that is deeper than 256 needs a larger `max_depth` to be read again.
- A small page can make a huge tree, as HTML repeats elements that were left open. Without `max_nodes`, a page has a
  limit that grows with its size.
- Reading runs no script and fetches nothing: not images, not `@import`, not a DOCTYPE's address.
- **This is no sanitizer.** To show a page from someone you do not trust, keep a list of the elements, attributes
  and URL schemes you allow, and leave out all the rest. Taking out `<script>` is not enough: there are `onclick`,
  `javascript:` links, `<iframe>` and more.

## What it does not do yet

- What CSS properties mean, and pages and sites made from code, come in 0.38.
- Showing pages comes later, and scripts after that ([the roadmap](../ROADMAP.md)).
- What only a live page has is left out of the tree: declarative shadow roots, and the copy of the chosen option in a
  `<selectedcontent>`.

## Where the rules come from

- HTML, URL and Encoding: the WHATWG's Living Standards as of December 2026, checked with web-platform-tests and
  html5lib-tests.
- CSS: CSS Syntax 3 and Selectors 4, checked with web-platform-tests and css-parsing-tests.
- Host names: UTS #46 of Unicode 17, checked with all of its `IdnaTestV2.txt`; Punycode: RFC 3492.
- The tables of encodings and character references come from the standards' own files (BSD-3-Clause; the notice is
  in the package).
