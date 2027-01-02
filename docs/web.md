# Web documents

brightkiln reads the web's own formats as browsers read them: **HTML** pages, however broken, **CSS** as data, CSS
**selectors** to find things with, the web's 40 text **encodings**, and **URLs** with international **host names**.
Pages are made too: from **elements** in code, from **templates**, and from **Markdown**. They become
whole **sites**, with their **pictures**. A page's styles are worked out as browsers do, up to layout.
All of it is written in brightkiln, follows the standards step by step, and is held to the web's own test suites. It
is data only: no layout, no scripts, nothing fetched. It is the same library from every language: Rust
(`brightkiln::web`, and HTML in `brightkiln::data`), C (`bk_html_*`, `bk_css_*`, `bk_site_*`, `bk_url_*` and more, with
`-DBK_HTML`: [C API](c-api.md#web-documents)) and Python (`brightkiln.web`: [reference](reference.md#web), and
`brightkiln.data`: [reference](reference.md#data)).

The page_lab demo ([Rust](../demos/web/page_lab.rs), [C](../demos/web/page_lab.c),
[Python](../demos/web/page_lab.py)) does a whole job with it: it reads a page as people write them, lists its links
and style rules, cleans it and writes it back. The site_lab demo ([Rust](../demos/web/site_lab.rs),
[C](../demos/web/site_lab.c), [Python](../demos/web/site_lab.py)) goes the other way: it builds a small café's site from
Markdown, templates and pictures, and then works out how its pages look on a screen, a phone and paper.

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
| what each element looks like | `web::css::Cascade`, `Styles` | `BkCssCascade *`, `BkCssStyles *` | `web.Cascade`, `web.Styles` |
| an encoding | `web::encoding::Encoding` | `BK_ENCODING_*` | its name, or any of its labels |
| elements and pages | `web::html::el`, `Page` | `bk_html_add`, `bk_html_page` | `web.el`, `web.page` |
| rules of CSS | `web::css::Rule` | `bk_css_rule`, `bk_css_at_rule` | `web.css_rule`, `web.css_at` |
| templates | `web::template::Templates` | `BkTemplates *` | `web.Templates` |
| Markdown | `web::markdown::Markdown` | `BkMarkdown *` | `web.Markdown` |
| formulas | `web::formula::mathml` | `bk_formula_to_mathml` | `web.formula` |
| a site | `web::site::Site` | `BkSite *` | `web.Site` |
| pictures for pages | `web::pictures` | `BkWebFiles *` | `web.WebFiles` |
| cleaning HTML | `web::sanitize::Sanitizer` | `BkSanitizer *` | `web.Sanitizer` |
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
- **Namespaces**: `<svg>` and `<math>` in a page belong to other languages, which `html_namespace` tells. In Python and C,
  elements for a page are made with [`web.el` and `bk_html_add`](#making-pages-elements), which say so by themselves, not with
  `data.Element` or `bk_data_add` alone.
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
leave out is left out, and listed as an error if you ask for that. What properties mean
is the job of [the cascade](#what-a-pages-styles-come-to-the-cascade).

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

### Making style sheets

A value is one value and no more, so one from a settings file cannot end the rule it is in:

```rust
use brightkiln::web::css::{Declaration, Rule, StyleSheet};

let mut sheet = StyleSheet::new();
sheet.push(Rule::style("h1, h2", &[("color", "#c60"), ("margin", "0 auto")]).unwrap());
let mut print = Rule::at("media", "print").unwrap();
print.push(Rule::style("nav", &[("display", "none")]).unwrap());
sheet.push(print);
sheet.rules[0].set("color", "black").unwrap();
assert_eq!(sheet.rules[0].get("color").unwrap().value_text(), "black");
assert!(sheet.to_string().starts_with("h1, h2 {\n  color: black;\n  margin: 0 auto;\n}"));
assert!(Declaration::new("color", "red } body { display: none").is_err());
```

```python
from brightkiln import data, web

nav = web.css_rule("nav", {"display": "none"})              # a rule is its text, and a sheet is its rules joined
sheet = web.css_rule("h1, h2", {"color": "#c60", "margin": "0 auto"}) + web.css_at("media", "print", None, nav)
assert sheet.startswith("h1, h2 {\n  color: #c60;\n  margin: 0 auto;\n}\n@media print {\n  nav {")
try:
    web.css_rule("h1", {"color": "red } body { display: none"})
except data.DataError:
    pass
```

```c
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  char nav[100], print[200];
  size_t n = 0, m = 0;
  BkDataAttr hide[] = {{S("display"), S("none")}}, bad[] = {{S("color"), S("red } body { display: none")}};
  if (bk_css_rule(S("nav"), hide, 1, NULL, 0, (uint8_t *)nav, sizeof nav, &n)) return 1;
  if (bk_css_at_rule(S("media"), S("print"), NULL, 0, nav, n, (uint8_t *)print, sizeof print, &m)) return 2;
  if (bk_css_rule(S("h1"), bad, 1, NULL, 0, NULL, 0, &n) != BK_ERR_INVALID) return 3;
  const char *want = "@media print {\n  nav {\n    display: none;\n  }\n}\n";
  return m == strlen(want) && memcmp(print, want, m) == 0 ? 0 : 4;
}
```

A sheet that goes into a `<style>` is written with `to_style_text` (`css_style_text`, `bk_css_style_text`), as a `</style` in one of its
strings would end the element. `Page` does it by itself.

## What a page's styles come to: the cascade

A `Cascade` takes a page's style sheets and says what each element's properties come out as: which rule wins, what is
inherited, what `var()`, `calc()` and `em` are in the end. The answers are those of a browser's `getComputedStyle()`:

```rust
use brightkiln::data::Document;
use brightkiln::web::css::{Cascade, Media, StyleSheet};

let page = Document::parse_html(
    "<style>:root { --clay: #b5532d } .note { color: var(--clay); font-size: 1.25em }
     @media (width < 600px) { .note { font-size: 1em } }</style>
     <p class=note style='width: calc(50% - 10px)'>See the <a href=/guide>guide</a>.",
)
.unwrap();
let mut cascade = Cascade::new(Media::screen(1024.0, 768.0));
cascade.add_page(&page, "https://kiln.example/", &mut |_address| None); // finds the sheets of `<link>` and `@import`
cascade.add(StyleSheet::parse("a { text-decoration: none }").unwrap());

let styles = cascade.styles(&page);
let note = page.query(".note").unwrap().unwrap();
let style = styles.get(note).unwrap();
assert_eq!(style.get("color").as_deref(), Some("rgb(181, 83, 45)"));
assert_eq!(style.px("font-size", None), Some(20.0));
assert_eq!(style.px("width", Some(300.0)), Some(140.0)); // a percentage needs to know of what

// Which rule was it?
let why = styles.declarations(note, "font-size");
assert_eq!((why[0].selector.as_deref(), why[0].value.as_str()), (Some(".note"), "1.25em"));
```

```python
from brightkiln import data, web

page = data.Document.parse("""<style>:root { --clay: #b5532d } .note { color: var(--clay); font-size: 1.25em }
@media (width < 600px) { .note { font-size: 1em } }</style>
<p class=note style='width: calc(50% - 10px)'>See the <a href=/guide>guide</a>.""", "html")
cascade = web.Cascade(web.Media(1024, 768))
cascade.add_page(page, "https://kiln.example/", files=lambda address: None)     # finds the sheets of link and @import
cascade.add("a { text-decoration: none }")

styles = cascade.styles(page)
style = styles[page.query(".note")]
assert style["color"] == "rgb(181, 83, 45)" and style.px("font-size") == 20
assert style.px("width", 300) == 140                        # a percentage needs to know of what

why = style.declarations("font-size")                       # which rule was it?
assert why[0].selector == ".note" and why[0].value == "1.25em"

phone = web.Cascade(web.Media(390, 844, scale=3, hover="none"))
phone.add_page(page)
assert phone.styles(page)[page.query(".note")].px("font-size") == 16
```

```c
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const char *html = "<style>:root { --clay: #b5532d } .note { color: var(--clay); font-size: 1.25em }</style>"
                     "<p class=note style='width: calc(50% - 10px)'>Hi</p>";
  BkDataDoc *page = NULL;
  BkCssCascade *cascade = NULL;
  BkCssStyles *styles = NULL;
  BkCssMedia media;
  uint32_t note = 0;
  uint8_t color[64];
  size_t n = 0;
  double size = 0, width = 0, whole = 300;
  if (bk_html_parse((const uint8_t *)html, strlen(html), NULL, NULL, NULL, &page, NULL)) return 1;
  bk_css_media_default(&media);
  media.width = 1024;
  if (bk_css_cascade_new(&media, 1, &cascade)) return 2;   /* 1: with HTML's own style sheet */
  if (bk_css_cascade_add_page(cascade, page, NULL, 0, NULL)) return 3;
  if (bk_css_cascade_styles(cascade, page, &styles)) return 4;
  if (bk_data_query(page, 0, S(".note"), &note) != 1) return 5;
  if (bk_css_styles_get(styles, note, S("color"), color, sizeof color, &n) != 1) return 6;
  if (n != 16 || memcmp(color, "rgb(181, 83, 45)", n) != 0) return 7;
  if (bk_css_styles_px(styles, note, S("font-size"), NULL, &size) != 1 || size != 20) return 8;
  if (bk_css_styles_px(styles, note, S("width"), &whole, &width) != 1 || width != 140) return 9;
  bk_css_styles_free(styles);
  bk_css_cascade_free(cascade);
  bk_data_doc_free(page);
  return 0;
}
```

It is for tools that need to know how a page is meant to look: finding text that is too pale for its background, putting a
page's styles into its elements for an e-mail, showing its text in your own window.

- **Sheets.** `add_page` reads what is in the page. For a `<link>` or an `@import` it calls your function with the whole address;
  nothing is fetched. `add` puts one more sheet after them, and `add_with` (in Python `origin=`, `media=`, `address=`) says whose
  it is: the page's, the user's or the browser's. HTML's own sheet and its old attributes, such as `bgcolor`, count unless you
  start with `Cascade::bare` (Python: `browser=False`).
- **Screens.** `@media` asks the `Media`: a size, dots to a pixel, paper or screen, and features such as `prefers-color-scheme`.
  `Media::matches` answers a query alone.
- **Values.** `get` gives CSS as browsers write it, `px` a length, `number` a plain number, `color` a colour, and
  `custom_properties` the `--names`. `declarations` lists all that set a property, the strongest first, each with its rule, layer and
  line.
- **What was not worked out.** There is no layout, so a `width` of `50%` stays `50%` and `auto` stays `auto`. A page in no
  window has nothing hovered or focused. `@container`, `@scope`, animations and what is in `::before` are left out.
- **When the page changes**, ask for its styles again. They are for the page as it was.

### A page's text, with its links

`rich_text` gives an element's text as a page shows it, with its styles, for the [text engine](text.md) and for rich labels.
Each link is a tagged span, so a click finds where it leads:

```rust
use brightkiln::data::Document;
use brightkiln::web::css::{Cascade, Media};

let page = Document::parse_html("<h1>Kiln</h1> <p>See  the <a href=/guide><b>guide</b></a>.").unwrap();
let rich = Cascade::new(Media::default()).styles(&page).rich_text(page.node(page.root()).unwrap());
assert_eq!(rich.text.text(), "Kiln\n\nSee the guide.");
assert_eq!(rich.link(1).unwrap().href, "/guide"); // 1 is the tag of its span
```

```python
from brightkiln import data, web

page = data.Document.parse("<h1>Kiln</h1> <p>See  the <a href=/guide><b>guide</b></a>.", "html")
rich = web.Cascade().styles(page).rich_text()
assert rich.text.text == "Kiln\n\nSee the guide."
assert rich.link(1).href == "/guide"                        # 1 is the tag of its span
```

In C it is `bk_css_styles_rich_text`, which gives a `BkRichText` and a document with the links. What is not shown is left out, and
blocks start lines of their own. Margins, pictures and list markers are layout, which comes later.

## Making pages: elements

`el("p")` is an element, which takes attributes, text and more elements. `Page` (`web.page`, `bk_html_page`) is a whole page, with
the `<!DOCTYPE html>`, title, encoding and the rest that each one needs:

```rust
use brightkiln::web::html::{el, Page};

let pots = [("Salt & fire", 3), ("Clay", 0)];
let list = el("ul").children(pots.map(|(name, left)| {
    el("li").class("pot").child(name).children((left == 0).then(|| el("em").child(" sold out")))
}));
let page = Page::new("Pots").lang("en").stylesheet("style.css").child(el("h1").child("Pots")).child(list);
let doc = page.to_document().unwrap();
doc.check_html(doc.root()).unwrap();
assert!(page.to_html().unwrap().ends_with(
    "<ul><li class=\"pot\">Salt &amp; fire</li><li class=\"pot\">Clay<em> sold out</em></li></ul></body></html>"
));
```

```python
from brightkiln import web
from brightkiln.web import el

pots = [("Salt & fire", 3), ("Clay", 0)]
items = [el("li", name, el("em", " sold out") if left == 0 else None, class_="pot") for name, left in pots]
page = web.page("Pots", el("h1", "Pots"), el("ul", items), lang="en", stylesheets="style.css")
assert page.root.check_html() is None
assert page.dumps("html").endswith(
    '<ul><li class="pot">Salt &amp; fire</li><li class="pot">Clay<em> sold out</em></li></ul></body></html>')
```

```c
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkDataDoc *page = NULL;
  uint32_t head = 0, body = 0, list = 0;
  if (bk_html_page(S("Pots"), S("en"), &page, &head, &body)) return 1;
  BkDataAttr link[] = {{S("rel"), S("stylesheet")}, {S("href"), S("style.css")}}, pot[] = {{S("class"), S("pot")}};
  if (bk_html_add(page, head, S("link"), link, 2, NULL, 0, NULL)) return 2;
  if (bk_html_add(page, body, S("h1"), NULL, 0, S("Pots"), NULL)) return 3;
  if (bk_html_add(page, body, S("ul"), NULL, 0, NULL, 0, &list)) return 4;
  if (bk_html_add(page, list, S("li"), pot, 1, S("Salt & fire"), NULL)) return 5;

  char text[200];
  size_t n = 0;
  if (bk_html_check(page, 0, (uint8_t *)text, sizeof text, &n) != 1) return 6;
  if (bk_html_inner(page, body, (uint8_t *)text, sizeof text, &n)) return 7;
  const char *want = "<h1>Pots</h1><ul><li class=\"pot\">Salt &amp; fire</li></ul>";
  bk_data_doc_free(page);
  return n == strlen(want) && memcmp(text, want, n) == 0 ? 0 : 8;
}
```

- Text is escaped as it is written, in attributes too. `Child::trusted_html` (`web.TrustedHtml`, `bk_html_add_trusted`) puts in
  ready-made HTML as it is.
- What cannot be written is an error: a space in a name, something in a `<br>`, `</script>` in a script. In Rust it comes at
  the end, from `to_document` or `to_html`; in C from the call that adds it.
- In Python an element is a `data.Element`. `class_` is `class`, `data_id` is `data-id`, `True` is an attribute alone, `None` is none, and
  a dict among the children has attributes of any name. `web.svg` makes SVG's elements; in C their name is `svg circle`.
- **`check_html`** says whether browsers read a page as the tree you made. HTML moves some elements: a `<div>` in a
  `<p>` ends up after it. The error names the element.
- The same calls change a page that was read: `add_to` (`Node.add`, `bk_html_add`) puts an element into any `Document`, and
  `add_class`, `remove_class`, `set_style` and `remove_style` change one there.
- An address in an attribute is taken as it is. From someone you do not trust it can be `javascript:`; templates look
  at that.

## Making pages: templates

A template is HTML with `{{values}}`, filled in from an object: a document from JSON, or any struct of yours with
[`bk_data_struct!`](tutorial.md#18-data-formats). Loops and conditions are attributes, as HTML allows no loose text in
a `<table>`:

```rust
use brightkiln::{data::Document, web::template::Templates};

let mut site = Templates::new();
site.add("frame", "<!DOCTYPE html><html lang=en><head><title>{{title}}</title></head><body><bk-slot></bk-slot></body></html>").unwrap();
site.add("price", "<b class=\"{{low and 'low'}}\">{{amount}} €</b>").unwrap();
site.add("pots", r#"<bk-frame title="{{shop}}: pots">
<table bk-if="pots"><tbody>
<tr bk-each="pot in pots"><td>{{loop.index}}</td><td><a href="/pots/{{pot.id}}">{{pot.name}}</a></td>
<td><bk-price amount="{{pot.price}}" low="{{pot.price < 10}}"></bk-price></td></tr>
</tbody></table>
<p bk-else>Nothing left.</p>
</bk-frame>"#).unwrap();
site.check().unwrap(); // every component is there

let data = r#"{"shop": "Kiln", "pots": [{"id": "a/b", "name": "<Salt>", "price": 8}]}"#;
let page = site.render_html("pots", &Document::parse_json(data).unwrap()).unwrap();
assert!(page.contains("<title>Kiln: pots</title>"));
assert!(page.contains("<td><a href=\"/pots/a/b\">&lt;Salt&gt;</a></td>"));
assert!(page.contains("<b class=\"low\">8 €</b>"));
```

```python
from brightkiln import web

site = web.Templates()
site.add("frame", "<!DOCTYPE html><html lang=en><head><title>{{title}}</title></head><body><bk-slot></bk-slot></body></html>")
site.add("pots", """<bk-frame title="{{shop}}: pots">
<ul bk-if="pots"><li bk-each="pot in pots"><a href="/pots/{{pot.id}}">{{pot.name}}</a></li></ul>
<p bk-else>Nothing left.</p></bk-frame>""")
site.check()
page = site.render_html("pots", {"shop": "Kiln", "pots": [{"id": "a/b", "name": "<Salt>"}]})
assert "<title>Kiln: pots</title>" in page and '<li><a href="/pots/a/b">&lt;Salt&gt;</a></li>' in page
```

```c
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkTemplates *set = NULL;
  BkDataDoc *data = NULL, *page = NULL;
  uint32_t root = 0;
  char text[200];
  size_t n = 0;
  const char *json = "{\"pots\": [\"<Salt>\", \"Clay\"]}";
  if (bk_templates_new(&set)) return 1;
  if (bk_templates_add(set, S("pots"), S("<li bk-each=\"pot in pots\">{{pot}}</li>"), NULL, 0)) return 2;
  if (bk_data_parse(BK_DATA_JSON, (const uint8_t *)json, strlen(json), NULL, &data)) return 3;
  if (bk_templates_render(set, S("pots"), data, &page)) return 4;
  if (bk_data_root(page, &root) || bk_html_write(page, root, NULL, NULL, (uint8_t *)text, sizeof text, &n)) return 5;
  bk_data_doc_free(page);
  bk_data_doc_free(data);
  bk_templates_free(set);
  const char *want = "<li>&lt;Salt&gt;</li><li>Clay</li>";
  return n == strlen(want) && memcmp(text, want, n) == 0 ? 0 : 6;
}
```

| Written | What it does |
|---|---|
| `{{pot.name}}`, `{{pots.0}}`, `{{pots.length}}` | a value, as text |
| `{{name or "nobody"}}`, `{{n > 3 and "many"}}` | a default; a word or nothing |
| `disabled="{{sold}}"` | the attribute is there or not |
| `bk-each="pot in pots"`, `"i, pot in pots"`, `"key, value in object"` | the element once for each; `loop.index`, `.first`, `.last`, `.length` |
| `bk-if`, `bk-else-if`, `bk-else` | the element, or one of those after it |
| `<template bk-each="...">` | the same with no element around |
| `<bk-card title="...">` | the template `card`, which knows only its attributes |
| `<bk-slot>`, `<bk-slot name="foot">`; `bk-slot="foot"` | where a component has what is in it; what goes there |
| `<template bk-use="card">`, `<template bk-place="foot">` | the same two, for tables and the `<head>` |
| `bk-html="body"` | HTML that you trust, as it is |
| `bk-json="pots"` | data for a script, in a `<script type="application/json">` |
| `bk-raw` | leaves braces alone |

**A value stays a value.** Text is escaped. Addresses from values are on the page's own site or have a scheme you allow
(`http`, `https`, `mailto`), a value inside an address cannot lead to another site, and scripts, style sheets and frames
cannot come from an address that is a value unless it is on the page's own site (a `<link rel="canonical">`, or another that loads
nothing, can lead anywhere). In a `style` a value is a plain word or number. In a
`<script>`, a `<style>` or an `onclick` there can be none: such a template is refused when it is read. What is refused is an
error, not a gap in the page.

Mistakes have their line: a name that is not in the data, a component that is not there, HTML with an element left open. A
name that is missing is no error in a condition or before `or`.

## Making pages: Markdown

Markdown becomes HTML, or a document in which selectors find things. It is CommonMark 0.31.2, with what GitHub adds: tables,
strikethrough, task lists and bare links.

```rust
use brightkiln::web::{html::el, markdown::Markdown, sanitize::Sanitizer};

let md = Markdown::new().heading_ids(true);
let text = "## Glazes\n\n| Name | Fired at |\n|---|--:|\n| Celadon | 1,260 °C |\n\n- [x] ~~Tested~~, see www.a.org\n";
let page = md.to_document(text).unwrap();
assert_eq!(page.query("h2#glazes").unwrap().unwrap().text_content(), "Glazes");
assert_eq!(page.query("td").unwrap().unwrap().text_content(), "Celadon");
assert_eq!(page.query("li a").unwrap().unwrap().attr("href"), Some("http://www.a.org"));

// your own element for a block of code, to colour it
let coloured = md.clone().code_blocks(|info, code| {
    (info == "rust").then(|| el("pre").child(el("code").class("mine").child(code)))
});
assert_eq!(coloured.to_html("```rust\nx\n```").unwrap(), "<pre><code class=\"mine\">x\n</code></pre>\n");

// a text from anyone else is cleaned
let comments = Markdown::new().sanitize(Sanitizer::new());
assert_eq!(comments.to_html("*Hi* <script>x</script><javascript:x>").unwrap(), "<p><em>Hi</em> <a>javascript:x</a></p>\n");
```

```python
from brightkiln import web
from brightkiln.web import el

md = web.Markdown(heading_ids=True)
page = md.to_document("## Glazes\n\n| Name | Fired at |\n|---|--:|\n| Celadon | 1,260 °C |\n")
assert page.query("h2#glazes").text_content == "Glazes" and page.query("td").text_content == "Celadon"

coloured = web.Markdown(code_blocks=lambda info, code: el("pre", el("code", code, class_="mine")) if info == "rust" else None)
assert coloured.to_html("```rust\nx\n```") == '<pre><code class="mine">x\n</code></pre>\n'

comments = web.Markdown(sanitizer=web.Sanitizer())          # a text from anyone else is cleaned
assert comments.to_html("*Hi* <script>x</script>") == "<p><em>Hi</em> </p>\n"
```

```c
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkMarkdown *md = NULL;
  BkSanitizer *clean = NULL;
  char text[200];
  size_t n = 0;
  if (bk_markdown_new(BK_MARKDOWN_DEFAULT | BK_MARKDOWN_HEADING_IDS, &md)) return 1;
  if (bk_markdown_to_html(md, S("## Red clay"), (uint8_t *)text, sizeof text, &n)) return 2;
  const char *want = "<h2 id=\"red-clay\">Red clay</h2>\n";
  if (n != strlen(want) || memcmp(text, want, n)) return 3;

  if (bk_sanitizer_new(0, &clean) || bk_markdown_set_sanitizer(md, clean)) return 4;   /* a text from anyone else is cleaned */
  if (bk_markdown_to_html(md, S("*Hi* <script>x</script>"), (uint8_t *)text, sizeof text, &n)) return 5;
  bk_sanitizer_free(clean);                                                            /* (it has a copy) */
  bk_markdown_free(md);
  want = "<p><em>Hi</em> </p>\n";
  return n == strlen(want) && memcmp(text, want, n) == 0 ? 0 : 6;
}
```

In Python these are named arguments of `web.Markdown`, in C `BK_MARKDOWN_*` flags and `bk_markdown_set_*` calls:

| Call | What it does |
|---|---|
| `Markdown::new()`, `commonmark()` | with GitHub's additions; without |
| `tables`, `strikethrough`, `task_lists`, `bare_links` | turn each of them on or off |
| `heading_ids(true)` | gives headings the `id` that GitHub would, for links to them |
| `formulas(true)` | reads `$x^2$` and `$$x^2$$` as [formulas](#making-pages-formulas) |
| `code_blocks(function)` | your element for a block of code, by what is written behind its fence |
| `sanitize(sanitizer)` | cleans all that comes out |
| `limits` | how long the text may be, and how much it may become |
| `to_html`, `to_document` | the HTML; the same as a document |

**HTML in Markdown stays as it is**, scripts and `javascript:` links too: fine in your own files. For everyone else's, add `sanitize`.
Its list has no pictures, `class` or `id` at first, so allow them if you want pictures, languages of code and links to headings.

Every text is Markdown, so there are no errors but the limits. Quotations and lists nest 100 deep; marks past that are text. The
time it takes grows in step with the text, also for one made to be slow.

## Making pages: formulas

With `formulas` on, Markdown reads what is between `$` as a formula in TeX's notation and makes MathML of it. Browsers show that by
themselves, with no script and no style sheet, and it can be searched, copied and read aloud. It is off at first, as texts with prices have `$` too.

```rust
use brightkiln::web::{formula::mathml, html::{el, Child}, markdown::Markdown};

let md = Markdown::new().formulas(true);
let html = md.to_html("The glaze melts at $T_m$, and costs $5.").unwrap();
assert_eq!(html, "<p>The glaze melts at <math><msub><mi>T</mi><mi>m</mi></msub></math>, and costs $5.</p>\n");

// on lines of its own
let html = md.to_html("$$\nQ = \\int_0^t P \\, dt\n$$").unwrap();
assert!(html.starts_with("<math display=\"block\">"));

// without Markdown
let p = el("p").child("so ").child(Child::trusted_html(mathml("x^2", false).unwrap()));
assert_eq!(p.to_html().unwrap(), "<p>so <math><msup><mi>x</mi><mn>2</mn></msup></math></p>");
let e = mathml(r"\frac{1}{2", false).unwrap_err();
assert_eq!((e.column, e.message.as_str()), (9, "a '{' is never closed"));
```

```python
from brightkiln import data, web
from brightkiln.web import el

md = web.Markdown(formulas=True)
assert md.to_html("At $T_m$, for $5.") == "<p>At <math><msub><mi>T</mi><mi>m</mi></msub></math>, for $5.</p>\n"

p = el("p", "so ", web.formula("x^2"))                       # without Markdown
assert data.dumps_html(p) == "<p>so <math><msup><mi>x</mi><mn>2</mn></msup></math></p>"
```

```c
#include <string.h>
#include "brightkiln.h"

int main(void) {
  char html[400];
  size_t n = 0;
  const char *tex = "\\sqrt{2}";
  if (bk_formula_to_mathml(tex, strlen(tex), 0, (uint8_t *)html, sizeof html, &n)) return 1;
  const char *want = "<math><msqrt><mn>2</mn></msqrt></math>";
  return n == strlen(want) && memcmp(html, want, n) == 0 ? 0 : 2;   /* in Markdown: BK_MARKDOWN_FORMULAS */
}
```

| In the text | What it is |
|---|---|
| `$x^2$` | a formula in running text |
| `$$x^2$$` | one that stands alone: on a line of its own, over several lines, or in the middle of one |
| a block of code marked `math` | the same |
| `\$`, `$5 to $10`, `US$5` | dollars: there is no space just inside the two `$`, no letter or digit before the first, no digit after the last |
| `$\oops$` | what cannot be read is shown as it is written, in a red box, and says why when it is pointed at |

What can be written is a fixed list, and no command can be defined:

| What | Commands |
|---|---|
| fractions, roots | `\frac` `\dfrac` `\tfrac` `\cfrac` `\binom` `\dbinom` `\tbinom` `\sqrt{x}` `\sqrt[3]{x}` |
| letters | `\alpha` to `\Omega` and the `\var...` ones; `\mathbb` `\mathbf` `\mathcal` `\mathfrak` `\mathit` `\mathrm` `\mathscr` `\mathsf` `\mathtt` `\boldsymbol` `\bm` |
| sums and the like | `\sum` `\prod` `\int` `\iint` `\iiint` `\oint` `\bigcup` `\bigcap` and the other `\big...` ones; `\limits` `\nolimits` `\substack` |
| functions | `\sin` `\log` `\lim` `\max` and the other usual ones; `\operatorname{name}` `\operatorname*{name}` `\bmod` `\pmod{n}` |
| signs | `\pm` `\times` `\cdot` `\leq` `\neq` `\approx` `\in` `\subseteq` `\to` `\implies` `\infty` `\partial` `\nabla` `\dots` and some 200 more; `\not` before a relation |
| brackets | `\left( ... \middle| ... \right)` `\big` `\Big` `\bigg` `\Bigg` `\langle` `\lfloor` `\lceil` `\lvert` `\lVert` `\{` `\|` |
| over and under | `\hat` `\bar` `\vec` `\tilde` `\dot` `\ddot` `\overline` `\underline` `\overbrace` `\underbrace` `\overset` `\underset` `\stackrel` `\xrightarrow[a]{b}` and others |
| tables | `\begin{pmatrix} a & b \\ c & d \end{pmatrix}`, and so with `matrix` `bmatrix` `Bmatrix` `vmatrix` `Vmatrix` `smallmatrix` `cases` `rcases` `aligned` `align` `split` `gathered` `gather` `equation` `array{lcr}` |
| words and space | `\text` `\textbf` `\textit`; `\,` `\:` `\;` `\!` `\quad` `\qquad` `~` `\phantom`; `\displaystyle` `\textstyle` `\scriptstyle` |

In a table of Markdown a `|` ends the cell, so write `\vert` there. A [sanitizer](#html-from-others-the-sanitizer) lets formulas through whole if it keeps MathML's elements, as the
usual one does. How good they look depends on the fonts for formulas that a system has: macOS and Windows bring one; for the others, a page can bring its own with `math { font-family: ... }`.

## Whole sites

A site is given pages and files, each with its address, and is written to a folder for any web server:

```rust
use brightkiln::web::{html::el, markdown::Markdown, site::{Site, SitePage}};

let mut site = Site::new("https://example.com/kiln/", "The Kiln").unwrap();
site.add(SitePage::new("", "Home").child(el("p").child("Welcome."))).unwrap();
let glazes = "# Glazes\n\nFor [red clay](clay.md#red).";
let clay = "# Clay\n\n## Red\n\nSee [glazes](glazes.md) or go [home](site:).";
site.add(SitePage::markdown("glazes/", glazes, &Markdown::new()).unwrap().source("docs/glazes.md")).unwrap();
site.add(SitePage::markdown("clay/", clay, &Markdown::new()).unwrap().source("docs/clay.md")).unwrap();
site.add_file("style.css", "main { max-width: 40em }").unwrap();
site.stylesheet("style.css");

let folder = std::env::temp_dir().join(format!("bk_site_guide_{}", std::process::id()));
let built = site.build(&folder).unwrap(); // an error, and nothing written, if a link leads nowhere
assert_eq!((built.pages, built.files), (3, 6)); // the pages, style.css, search.json, sitemap.xml
let page = std::fs::read_to_string(folder.join("glazes/index.html")).unwrap();
assert!(page.contains("For <a href=\"../clay/#red\">red clay</a>."));
std::fs::remove_dir_all(&folder).unwrap();
```

```python
import tempfile

from brightkiln import web

site = web.Site("https://example.com/kiln/", "The Kiln")
md = web.Markdown()
site.add("", web.el("p", "Welcome."), "Home")
site.add("glazes/", md.to_document("# Glazes\n\nFor [red clay](clay.md#red)."), source="docs/glazes.md")
site.add("clay/", md.to_document("# Clay\n\n## Red\n\nGo [home](site:)."), source="docs/clay.md")
site.add_file("style.css", "main { max-width: 40em }")
site.stylesheet("style.css")

with tempfile.TemporaryDirectory() as folder:
    built = site.build(folder)                              # an error, and nothing written, if a link leads nowhere
    assert (built.pages, built.files) == (3, 6)
    assert 'For <a href="../clay/#red">red clay</a>.' in open(folder + "/glazes/index.html", encoding="utf-8").read()
```

```c
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkSite *site = NULL;
  BkMarkdown *md = NULL;
  BkDataDoc *home = NULL, *clay = NULL;
  if (bk_site_new(S("https://example.com/kiln/"), S("The Kiln"), &site)) return 1;
  if (bk_markdown_new(BK_MARKDOWN_DEFAULT, &md)) return 2;
  if (bk_markdown_to_document(md, S("# Home\n\nAll about [red clay](clay.md#red)."), &home)) return 3;
  if (bk_markdown_to_document(md, S("# Clay\n\n## Red\n\nGo [home](site:)."), &clay)) return 4;
  bk_markdown_free(md);

  BkSitePage page;
  bk_site_page_default(&page);
  page.source = "docs/home.md", page.source_len = 12;
  if (bk_site_add_page(site, NULL, 0, NULL, 0, home, &page)) return 5;                 /* its title is its heading */
  page.source = "docs/clay.md";
  if (bk_site_add_page(site, S("clay/"), NULL, 0, clay, &page)) return 6;
  bk_data_doc_free(home);
  bk_data_doc_free(clay);

  char html[4096];
  size_t n = 0;
  if (bk_site_check(site, NULL) != 1) return 7;                                        /* every link leads somewhere */
  if (bk_site_page_html(site, NULL, 0, (uint8_t *)html, sizeof html - 1, &n) || n >= sizeof html) return 8;
  html[n] = 0;
  bk_site_free(site);                                                                  /* (bk_site_build writes it to a folder) */
  return strstr(html, "<a href=\"clay/#red\">red clay</a>") ? 0 : 9;
}
```

A link to a page or file of the site can start from the page's own address (`../clay/#red`), from the site's (`site:clay/#red`), or, on
a page with a `source`, from the file it was written in (`clay.md#red`), so that the same files work on GitHub. `site:` works in
layouts too.

**Every link is followed** before anything is written: to a page, a file, and the place that a `#` names, in pages, `srcset`s and style
sheets. `check` gives all problems, each with its page. Found as well: an `id` that is there twice, two things that would be the same file
on a Mac or on Windows, and HTML that browsers read as something else. Links to other sites are only listed (`Report::outside`).

| Call on `Site` | What it does |
|---|---|
| `add(page)`, `add_file(address, bytes)`, `copy(path, address)`, `copy_folder` | what is in it |
| `stylesheet`, `icons`, `head(element)` | what is in every page's `<head>` |
| `templates(set, "page")`, `layout(function)` | what is around each page's text, in place of the plain layout |
| `elsewhere(function)` | where links lead to source files that are no pages, such as code on GitHub |
| `allow("reference/")` | does not follow links that start so |
| `search_index`, `sitemap` | where these are written, or not at all |
| `check`, `page_html`, `build` | the problems; one page; all of it, as files |

Python has the same names, but for `add_files` in place of `icons`, `add_head` in place of `head`, and arguments of `web.Site` for `lang`,
`folder`, `search_index` and `sitemap`. In C they are `bk_site_*`, with structs for the callbacks (`BkSiteLayout`, `BkSiteElsewhere`).

Pages are in the menu in the order they are added, and `clay/red/` is under `clay/`. On a `SitePage`, `under`, `in_menu`, `menu_title` and
`starts_part` change that; `description` and `changed` are for search engines, and `data` is for your layout. A layout gets a
`PageView`: the menu, the pages above, before and after, the headings, and the text. In a template, these are `menu`, `trail`,
`previous`, `next`, `headings` and `body`, beside `site` and `page`. The pages before and after are those of one part, a page at the top of the
menu with all that is under it:

```rust
use brightkiln::web::{html::el, site::{Site, SitePage}, template::Templates};

let mut set = Templates::new();
let page = r#"<!DOCTYPE html><html lang="{{site.lang}}"><head><title>{{page.title}}</title></head><body>
<nav><a bk-each="p in menu" href="{{p.link}}">{{p.title}}</a></nav><main bk-html="body"></main></body></html>"#;
set.add("page", page).unwrap();
let mut site = Site::new("https://example.com/", "The Kiln").unwrap();
site.templates(set, "page");
site.add(SitePage::new("", "Home").child(el("h1").child("Welcome"))).unwrap();
site.add(SitePage::new("clay/", "Clay").child(el("h1").child("Clay"))).unwrap();
let html = site.page_html("clay/").unwrap();
assert!(html.contains("<nav><a href=\"../\">Home</a><a href=\"./\">Clay</a></nav>"));
```

```python
from brightkiln import web
from brightkiln.web import el

site = web.Site("https://example.com/", "The Kiln")

@site.layout
def lay_out(view):                                          # a dict with the names that a template has
    title = f'{view["page"]["title"]} · {view["site"]["name"]}'
    return web.page(title, el("nav", web.menu_list(view["menu"])), el("main", view["body"]), lang=view["site"]["lang"])

site.add("", el("h1", "Welcome"), "Home")
site.add("clay/", el("h1", "Clay"))
assert '<nav><ul><li><a href="../">Home</a></li><li><a href="./" aria-current="page">Clay</a>' in site.page_html("clay/")
```

`search.json` is what a search on the site can look through: a list of `[page's title, heading, address, text]`, one for each heading,
without code. The script that searches it is yours.

Built again into the same folder, files that are the same are left alone, and those that are no longer part of the site are taken
away. A folder with other things in it is refused.

## Pictures for pages

```rust
use brightkiln::imaging::{PixelFormat, Raster};
use brightkiln::web::pictures::{IconSet, Picture, SpriteSheet};
use brightkiln::web::site::{Site, SitePage};

let photo = Raster::new(1200, 800, PixelFormat::RGB8).unwrap(); // or pictures::open("pot.jpg")
let pot = Picture::new("images/pot", "A red pot").widths(&[600, 1200]).sizes("(max-width: 40em) 100vw, 40em").make(&photo).unwrap();

let mut sprites = SpriteSheet::new("images/tools");
sprites.add("wheel", &Raster::new(24, 24, PixelFormat::RGBA8).unwrap()).unwrap();
sprites.add("knife", &Raster::new(32, 12, PixelFormat::RGBA8).unwrap()).unwrap();
let tools = sprites.make().unwrap();

let logo = Raster::new(512, 512, PixelFormat::RGBA8).unwrap();
let icons = IconSet::new("The Kiln").background([255, 240, 220]).make(&logo).unwrap();

let mut site = Site::new("https://example.com/", "The Kiln").unwrap();
let page = SitePage::new("", "Home").child(pot.element("site:")).child(tools.element("wheel", "Potter's wheel").unwrap());
site.add(page).unwrap();
for f in pot.files.iter().chain(&tools.files) {
    site.add_file(&f.address, &f.bytes).unwrap();
}
site.stylesheet("images/tools.css");
site.icons(&icons).unwrap();
assert!(site.check().unwrap().problems.is_empty());
```

```python
from brightkiln import imaging, web

photo = imaging.Raster.new(1200, 800, imaging.RGB8)         # or web.open_picture("pot.jpg")
pot = web.make_picture(photo, "images/pot", "A red pot", widths=[600, 1200], sizes="(max-width: 40em) 100vw, 40em")
wheel = imaging.Raster.new(24, 24, imaging.RGBA8)
tools = web.make_sprites("images/tools", {"wheel": wheel, "knife": imaging.Raster.new(32, 12, imaging.RGBA8)})
icons = web.make_icons(imaging.Raster.new(512, 512, imaging.RGBA8), "The Kiln", background=(255, 240, 220))

site = web.Site("https://example.com/", "The Kiln")
site.add("", [pot.element(), tools.sprite("wheel", "Potter's wheel")], "Home")
for made in (pot, tools, icons):
    site.add_files(made)
site.stylesheet("images/tools.css")
assert not site.check().problems
```

```c
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
  BkImgRaster *photo = NULL;
  BkWebFiles *pot = NULL;
  BkDataDoc *shown = NULL;
  BkSite *site = NULL;
  if (bk_img_raster_new(1200, 800, &rgb, &photo)) return 1;                            /* or bk_web_picture_open */
  uint32_t widths[] = {600, 1200};
  BkWebPicture options;
  bk_web_picture_default(&options);
  options.widths = widths, options.width_count = 2;
  if (bk_web_picture_make(photo, S("images/pot"), S("A red pot"), &options, &pot)) return 2;
  if (bk_web_files_element(pot, S("site:"), &shown)) return 3;
  if (bk_site_new(S("https://example.com/"), S("The Kiln"), &site)) return 4;
  if (bk_site_add_page(site, NULL, 0, S("Home"), shown, NULL) || bk_site_add_files(site, pot)) return 5;
  int fine = bk_site_check(site, NULL);
  bk_site_free(site);
  bk_data_doc_free(shown);
  bk_web_files_free(pot);
  bk_img_raster_free(photo);
  return fine == 1 ? 0 : 6;
}
```

| What | Files | How it is shown |
|---|---|---|
| `Picture` | one picture at several widths, as WebP, and as JPEG, or PNG if it has clear parts | `element`: a `<picture>`, from which browsers take the file that fits |
| `SpriteSheet` | many small pictures in one WebP file (or PNG), and a style sheet | `element(name, label)`, or the CSS class `tools-wheel` |
| `IconSet` | `favicon.ico`, icons for phones, `site.webmanifest` | `links`, or `Site::icons` |

A picture is never made larger than it is. `scale(2)` on a sheet is for pictures with twice the pixels, for sharp screens. Icons are made
from a square picture of 512 pixels or more.

## HTML from others: the sanitizer

What strangers write, a comment or a description, goes through a sanitizer before it is in a page:

```rust
use brightkiln::web::sanitize::Sanitizer;

let clean = Sanitizer::new();
let text = "<h2 onclick=x>Hi</h2><script>x</script><a href='javascript:x'>a</a> <img src=x onerror=x>";
assert_eq!(clean.clean(text).unwrap(), "<h2>Hi</h2><a>a</a> ");

let posts = Sanitizer::new()
    .allow_element("img", &["src", "alt"])
    .allow_styles(&["color"])
    .remove_element("h1")
    .link_rel("nofollow ugc");
posts.check().unwrap(); // all this can be had
let cleaned = posts.clean_report("<p style='color: red; top: 0'><img src=/a.png onload=x>", "div").unwrap();
assert_eq!(cleaned.html, "<p style=\"color: red\"><img src=\"/a.png\"></p>");
assert_eq!(cleaned.removed.len(), 2);
```

```python
from brightkiln import web

clean = web.Sanitizer()
text = "<h2 onclick=x>Hi</h2><script>x</script><a href='javascript:x'>a</a> <img src=x onerror=x>"
assert clean.clean(text) == "<h2>Hi</h2><a>a</a> "

posts = web.Sanitizer()
posts.allow_element("img", "src", "alt")                    # an error if it cannot be had
posts.allow_styles("color")
posts.remove_element("h1")
posts.link_rel("nofollow ugc")
html, removed = posts.clean_report("<p style='color: red; top: 0'><img src=/a.png onload=x>")
assert html == '<p style="color: red"><img src="/a.png"></p>' and len(removed) == 2
```

```c
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkSanitizer *posts = NULL;
  char text[200];
  size_t n = 0;
  if (bk_sanitizer_new(0, &posts)) return 1;
  if (bk_sanitizer_allow_element(posts, S("img"), S("src alt"))) return 2;
  if (bk_sanitizer_allow_element(posts, S("script"), NULL, 0) != BK_ERR_INVALID) return 3;   /* never kept */
  if (bk_sanitizer_clean(posts, S("<p onclick=x>Hi<img src=/a.png onload=x><script>x</script>"), NULL, 0,
                         (uint8_t *)text, sizeof text, &n, NULL)) return 4;
  bk_sanitizer_free(posts);
  const char *want = "<p>Hi<img src=\"/a.png\"></p>";
  return n == strlen(want) && memcmp(text, want, n) == 0 ? 0 : 5;
}
```

It keeps what is on its list, and the list it starts with is that of the HTML Standard's own sanitizer: text, headings, lists,
tables, links, formulas and simple SVG. No pictures, forms, comments, `class`, `id`, `style` or `data-` until you ask for them.

| Call | What it does |
|---|---|
| `Sanitizer::nothing()`, `bk_sanitizer_new(1, &s)` | starts with an empty list |
| `allow_element("img", &["src"])`, `"svg image"`, `"math mi"` | keeps an element, and these attributes on it |
| `allow_attributes(&["id"])`, `remove_attributes` | on every element |
| `remove_element("h1")` | takes it out with all that is in it |
| `unwrap_element("font")`, `keep_text(true)` | keeps what is in it; the same for all that is not on the list |
| `allow_styles(&["color"])` | keeps these properties of `style`, with plain values: no `url()` |
| `allow_scheme("tel")`, `remove_scheme`, `relative_addresses(false)` | which addresses are kept: `http`, `https`, `mailto` and the page's own site at first |
| `link_rel("nofollow")`, `comments(true)`, `data_attributes(true)`, `limits` | the rest |
| `clean`, `clean_in(text, "tbody")`, `clean_report`, `clean_node` | clean a text; for another place; with a list of what went; in a `Document` |

In Python, `relative`, `comments`, `data_attributes`, `keep_text` and the limits are arguments of `web.Sanitizer`, and in C all but the limits are
`BK_SANITIZE_*` flags for `bk_sanitizer_set_flags`. There each change is checked as it is made; in Rust, `check` or cleaning does it.

Never kept, and an error to ask for: scripts, style sheets, frames, `<object>`, `<base>`, `<meta>`, `<link>`, `<noscript>`, SVG's
`<use>`, all attributes that begin with `on`, those that script libraries run (`v-`, `x-`, `@click`), and `javascript:` addresses.
HTML can become something else when it is written and read again, and attacks use that: so what is cleaned is read again, as browsers
do, until nothing changes.

**What it gives is safe as the content of an element** such as a `<div>`, for example with `bk-html` in a template. It is not for an
attribute, a `<script>` or a `<style>`, and a change made to it afterwards can undo it. It is still someone else's text. With `id` or
`name` allowed, it can take names that your scripts look for; with `class`, look like a part of your page; with `img`, see who reads
it.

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
- Templates nest components 1,000 deep, so one that uses itself for ever is an error. What a page may grow to is
  `Templates::options`' limits.
- **Reading cleans nothing.** Before you show HTML from someone you do not trust, clean it
  ([the sanitizer](#html-from-others-the-sanitizer)). Taking out `<script>` is not enough: there are `onclick`,
  `javascript:` links, `<iframe>` and more.

## What it does not do yet

- There is no layout: no element has a place or a size, but those that its styles name.
- Markdown has no footnotes and no notes in boxes (`> [!NOTE]`): they are not in GitHub's specification.
- Formulas have no commands of their own, no numbers for equations, no lines in tables and no colours.
- Showing pages comes later, and scripts after that ([the roadmap](../ROADMAP.md)).
- What only a live page has is left out of the tree: declarative shadow roots, and the copy of the chosen option in a
  `<selectedcontent>`.

## Where the rules come from

- HTML, URL and Encoding: the WHATWG's Living Standards as of December 2026, checked with web-platform-tests and
  html5lib-tests.
- The sanitizer's list: the HTML Standard's, checked with web-platform-tests. It is stricter where the standard lets through
  what is not known to be harmful: schemes, attributes that begin with `on`.
- Markdown: CommonMark 0.31.2, checked with all of its 652 examples, and GitHub Flavored Markdown.
- Formulas: TeX's classes of signs and the spaces between them, in the elements of MathML Core.
- CSS: CSS Syntax 3 and Selectors 4, checked with web-platform-tests and css-parsing-tests.
- The cascade: CSS Cascade 5 with the modules of each property, checked with some 50,000 values that Chrome gave for
  web-platform-tests' pages and for random ones. HTML's own style sheet is the HTML Standard's.
- Host names: UTS #46 of Unicode 17, checked with all of its `IdnaTestV2.txt`; Punycode: RFC 3492.
- The tables of encodings and character references come from the standards' own files (BSD-3-Clause; the notice is
  in the package).
