#!/usr/bin/env python3
"""Builds brightkiln's website from docs/*.md, with brightkiln itself (brightkiln.web).

    python3 scripts/build_site.py            # writes target/site
    python3 scripts/build_site.py --serve    # and shows it at http://localhost:8000/brightkiln/
    python3 scripts/build_site.py --rust     # with the Rust reference (cargo doc)

The library has to be built first: `cargo build --release`. Every link is followed, and nothing is written if one leads
nowhere. site/ holds the look (style.css), the behaviour (site.js), the home page and what is around every page (page.html).
"""
import argparse
import functools
import http.server
import json
import os
import posixpath
import re
import shutil
import subprocess
import sys
import urllib.parse

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
sys.path.insert(0, os.path.join(ROOT, "python"))
try:
    from brightkiln import data, imaging, web
    from brightkiln.web import el
except (ImportError, OSError) as e:
    sys.exit(f"build_site.py needs the library, `cargo build --release`: {e}")
finally:
    sys.path.pop(0)

SITE = os.path.join(ROOT, "site")
REPO = "https://github.com/EthicSyber/brightkiln"
ADDRESS = "https://ethicsyber.github.io/brightkiln/"

LANGUAGES = {"python": "Python", "rust": "Rust", "c": "C"}
TUTORIALS = {"python": "docs/tutorial.md", "rust": "docs/tutorial-rust.md", "c": "docs/tutorial-c.md"}

# The Python reference's pages: the section (its anchor) that starts each one, its address and its title. Its sections are
# classes and modules, some named alike but for a capital (`event`, `Event`), so they are not pages of their own.
PYTHON_AREAS = {
    "conventions": ("conventions", "Conventions and errors"), "surface": ("pictures", "Pictures"), "text": ("text", "Text"),
    "display": ("windows-and-input", "Windows and input"), "clock": ("time", "Time"), "platform": ("platform", "The system"),
    "gpu": ("gpu", "The GPU"), "spritesheet": ("sprites", "Sprites"), "gamepad": ("gamepads", "Gamepads"),
    "actions": ("input-actions", "Input actions"), "collide": ("collision", "Collision and physics"),
    "camera": ("camera", "Camera"), "tiles": ("tile-maps", "Tile maps"), "particles": ("particles", "Particles"),
    "ui": ("user-interface", "User interface"), "ecs": ("entities", "Entities"), "data": ("data-formats", "Data formats"),
    "web": ("web-documents", "Web documents"), "num": ("numerics", "Numerics"), "compress": ("compression", "Compression"),
    "imaging": ("imaging", "Images and the editor"), "audio": ("sound", "Sound"),
    "limits": ("limits", "Limits"),
}
# The other documents: file, address, name in the menu, how it is cut into pages, and what the lists of guides say of it.
GUIDES = [
    ("docs/audio.md", "guides/audio/", "Audio", True, "Playing, making, mixing and saving sound."),
    ("docs/imaging.md", "guides/imaging/", "Imaging", True, "Image files, filters, resizing, animations and batches."),
    ("docs/editor.md", "guides/image-editor/", "The image editor", True, "Layered documents, their tools, and the app."),
    ("docs/text.md", "guides/text/", "Text", True, "Fonts, styles, rich text, layouts and Unicode."),
    ("docs/web.md", "guides/web/", "Web documents", True, "HTML, selectors, CSS, encodings and URLs, as browsers read them."),
    ("docs/numerics.md", "guides/numerics/", "Numbers and charts", True, "Arrays, linear algebra, statistics, curves and charts."),
    ("docs/compress.md", "guides/compression/", "Compression and zip", False, "DEFLATE and zip archives."),
    ("docs/keys.md", "guides/key-codes/", "Key codes", False, "Every key, with its constant, code and name."),
    ("demos/README.md", "guides/demos/", "The demos", False, "Whole small programs to run and read, in each language."),
]
REFERENCES = [
    ("docs/reference.md", "reference/python/", "Python", PYTHON_AREAS, "Every class, function and constant of the package."),
    ("docs/c-api.md", "reference/c/", "C", True, "Every function of brightkiln.h by area, and the rules they share."),
]
RUST = ("reference/rust/", "Rust", "Every public item of the crate, made by cargo doc.")
PROJECT = [("ROADMAP.md", "roadmap/", "Roadmap", False, ""), ("CHANGELOG.md", "changelog/", "Changelog", "versions", "")]
# The site's other files, and where they are in it.
FILES = {
    "site/style.css": "style.css", "site/site.js": "site.js", "assets/fonts/bk_sans.ttf": "bk_sans.ttf",
    "assets/icon/tile/brightkiln-64.png": "images/icon-64.png", "assets/icon/tile/brightkiln-512.png": "images/icon-512.png",
    "assets/icon/clear/brightkiln-512.png": "images/mark-512.png",
}

INSTALL = "pip install brightkiln"
COMMANDS = f"""git clone {REPO}
cd brightkiln
cargo build --release
python3 demos/tiles/tilemap_demo.py   # a platformer to play"""


class SiteError(Exception):
    pass


def read(path):
    with open(os.path.join(ROOT, path), encoding="utf-8") as f:
        return f.read()


def version():
    return re.search(r'^version = "([^"]+)"', read("Cargo.toml"), re.M).group(1)


def text_of(node):
    """The words in what is on a page."""
    if isinstance(node, str):
        return node
    if isinstance(node, list):
        return "".join(map(text_of, node))
    return text_of(node.children) if isinstance(node, data.Element) else ""


def words(node):
    return " ".join(text_of(node).split())


def short(heading):
    """A heading for the list beside a page: a call without its arguments."""
    return re.sub(r"^([\w.]+)\(.+\)$", r"\1()", heading)


def picture_size(path):
    with open(os.path.join(ROOT, path), "rb") as f:
        info = imaging.probe(f.read())
    return {"width": info.width, "height": info.height}


# ---- Code colouring: comments, strings, numbers, keywords, types and calls ----

KEYWORDS = {
    "python": "and as assert async await break class continue def del elif else except finally for from global if import in is "
              "lambda nonlocal not or pass raise return try while with yield None True False self",
    "rust": "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move "
            "mut pub ref return self Self static struct super trait true type unsafe use where while",
    "c": "auto break case const continue default do else enum extern for goto if inline register return sizeof static "
         "struct switch typedef union volatile while NULL true false bool char double float int long short signed unsigned "
         "void size_t int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t",
    "sh": "", "toml": "true false", "json": "true false null",
}
_NUMBER = r"\b(?:0x[0-9a-fA-F_]+|0b[01_]+|\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?)(?:[iuf](?:8|16|32|64|128|size)|[uUlLfF]+)?\b"
_STRING = r'"(?:\\.|[^"\\\n])*"'
_CHAR = r"'(?:\\.|[^'\\\n])*'"
_WORDS = r"(?P<call>\b[A-Za-z_]\w*!?(?=\())|(?P<word>\b[A-Za-z_]\w*)"
TOKENS = {
    "python": rf'(?P<com>\#[^\n]*)|(?P<str>[rbfRBF]{{0,2}}(?:"""[\s\S]*?"""|\'\'\'[\s\S]*?\'\'\'|{_STRING}|{_CHAR}))'
              rf"|(?P<num>{_NUMBER})|{_WORDS}",
    "rust": r'(?P<com>//[^\n]*|/\*[\s\S]*?\*/)|(?P<str>b?r(?P<h>\#*)"[\s\S]*?"(?P=h)|b?"(?:\\[\s\S]|[^"\\])*"'
            rf"|b?'(?:\\[^\n]{{1,8}}?|[^'\\\n])')|(?P<num>{_NUMBER})|{_WORDS}",
    "c": rf"(?P<com>//[^\n]*|/\*[\s\S]*?\*/)|(?P<kw>^[ \t]*\#[ \t]*\w+)|(?P<str>{_STRING}|{_CHAR})|(?P<num>{_NUMBER})|{_WORDS}",
    "sh": rf"(?P<com>(?:^|(?<=\s))\#[^\n]*)|(?P<str>{_STRING}|{_CHAR})",
    "toml": rf"(?P<com>\#[^\n]*)|(?P<str>{_STRING})|(?P<num>{_NUMBER})|(?P<word>\b[A-Za-z_]\w*)",
    "json": rf"(?P<str>{_STRING})|(?P<num>{_NUMBER})|(?P<word>\b[a-z]+)",
}
TOKENS = {k: re.compile(v, re.M) for k, v in TOKENS.items()}


def colour(code, language):
    """The code as texts and `<span>`s."""
    if language not in TOKENS:
        return [code]
    keywords = set(KEYWORDS[language].split())
    out, at = [], 0
    for m in TOKENS[language].finditer(code):
        kind, text = m.lastgroup, m.group()
        if m.group("str") if "str" in m.groupdict() else None:
            kind = "str"
        if text in keywords:
            kind = "kw"
        elif kind == "word":
            kind = "ty" if re.match(r"(Bk)?[A-Z][a-z]|Bk", text) else None
        elif kind == "call" and re.match(r"[A-Z][a-z]", text):
            kind = "ty"
        out += [code[at:m.start()], el("span", text, class_=kind) if kind else text]
        at = m.end()
    return [*out, code[at:]]


def code_block(info, code, **attrs):
    """A fence's code. `info` is what follows its backquotes: the language, then notes for the tests."""
    language = re.split(r"[ ,]", info.strip())[0]
    code = code.removesuffix("\n")
    if language == "rust":  # rustdoc leaves lines starting with "# " out of what it shows
        code = "\n".join(line for line in code.split("\n") if not re.match(r"\s*#( |$)", line))
    label = f"{LANGUAGES.get(language, '')} code".strip()
    return el("div", el("pre", el("code", colour(code, language)), tabindex=0, aria_label=label),
              attrs, class_="code", data_language=language)


# ---- The pages ----

MARKDOWN = web.Markdown(heading_ids=True, code_blocks=code_block, formulas=True)


def level_of(node):
    m = re.fullmatch("h([1-6])", node.name) if isinstance(node, data.Element) else None
    return int(m.group(1)) if m else 0


class Page:
    """One page of a document: what is on it, as the Markdown has it. `own_title` is one its text does not hold."""

    def __init__(self, doc, url, title, content, number=None, own_title=False):
        self.doc, self.url, self.title, self.content = doc, url, title, content
        self.number, self.own_title = number, own_title

    @property
    def first(self):
        return self is self.doc.pages[0]


class Doc:
    """A Markdown file and its pages: one, one per `##` heading (`cut` is True, or "versions" for the changelog), or the
    areas `cut` gives. What comes before the first cut is the document's first page. A tutorial's numbers are its chapters'."""

    def __init__(self, path, url, name, cut, about=""):
        self.path, self.url, self.name, self.about = path, url, name, about
        with MARKDOWN.to_document(read(path)) as d:
            content = d.to_python()
        self.ids = {x.attrs["id"] for x in content if level_of(x)}
        title = next(words(x) for x in content if level_of(x) == 1)
        self.pages = [Page(self, url, title, [])]
        for x in content:
            if cut and level_of(x) == 2 and x.attrs["id"] != "before-you-start":
                start = self.cut(x, cut)
                if start:
                    self.pages.append(Page(self, *start))
            self.pages[-1].content.append(x)
        if isinstance(cut, dict) and len(self.pages) != len(cut) + 1:
            raise SiteError(f"{path}: some of the pages' first sections are gone: {set(cut) - self.ids}")

    def cut(self, heading, cut):
        """The page that starts at a heading, if one does: its address, title, content, number and `own_title`."""
        name, title = heading.attrs["id"], words(heading)
        if isinstance(cut, dict):
            address, title = cut.get(name, (None, None))
            return address and (f"{self.url}{address}/", title, [], None, True)
        chapter = re.match(r"(\d+)\. (.*)", title)
        if cut == "versions":
            name = title.split()[0]
        elif chapter:
            name, title = name.split("-", 1)[1], chapter.group(2)
        return f"{self.url}{name}/", title, [], int(chapter.group(1)) if chapter and cut != "versions" else None


class Site:
    def __init__(self, rust=False):
        self.rust, self.version, self.images = rust, version(), {}
        self.tutorials = {lang: Doc(path, f"tutorial/{lang}/", LANGUAGES[lang], True) for lang, path in TUTORIALS.items()}
        self.guides, self.references, self.project = ([Doc(*d) for d in g] for g in (GUIDES, REFERENCES, PROJECT))
        docs = [*self.tutorials.values(), *self.guides, *self.references, *self.project]
        self.docs = {doc.path: doc for doc in docs}
        self.pages = {p.url: p for d in docs for p in d.pages}
        self.templates = web.Templates()
        self.templates.load(SITE)
        self.site = web.Site(ADDRESS, "brightkiln", folder=ROOT)
        self.site.layout(self.lay_out)
        self.site.elsewhere(self.elsewhere)
        self.home()
        self.lists()
        for page in self.pages.values():
            self.document_page(page)
        self.rust_reference()
        self.not_found()
        for path, to in self.images.items():
            self.site.copy(path, to)
        for path, to in FILES.items():  # (not by `copy`: links to these files lead to GitHub)
            with open(os.path.join(ROOT, path), "rb") as f:
                self.site.add_file(to, f.read())
        self.site.add_file(".nojekyll", "")

    # -- Links --

    def elsewhere(self, path, anchor):
        """Where a link leads to a file of the repository that is no page here: GitHub."""
        path = path.rstrip("/")
        if not os.path.exists(os.path.join(ROOT, path)):
            return None
        if anchor and path.endswith(".md"):
            with MARKDOWN.to_document(read(path)) as d:
                if anchor not in {n.attr("id") for n in d.query_all("[id]")}:
                    return None
        kind = "tree" if os.path.isdir(os.path.join(ROOT, path)) else "blob"
        return f"{REPO}/{kind}/main/{path}{'#' + anchor if anchor else ''}"

    def outside(self, page, link):
        """Whether a link in the docs leaves the site."""
        path = posixpath.normpath(posixpath.join(posixpath.dirname(page.doc.path), link.partition("#")[0]))
        return bool(re.match("(https?|mailto):", link)) or not link.startswith("#") and path not in self.docs

    def dress(self, page, nodes, up, in_link=False):
        """What the look needs on top of the Markdown's HTML, and links to files that are named in code. `up` is how far the
        headings go up."""
        out = []
        for x in nodes:
            if not isinstance(x, data.Element) or x.name == "div":  # (a block of code is done)
                out.append(x)
                continue
            name, attrs = x.name, dict(x.attrs)
            if name == "code":
                path = text_of(x)
                named = re.fullmatch(r"(docs|demos|examples|scripts|include|tests|dev|assets)/[\w./-]*\w", path)
                if named and not in_link and path != page.doc.path and os.path.exists(os.path.join(ROOT, path)):
                    link = posixpath.relpath(path, posixpath.dirname(page.doc.path) or ".")
                    x = el("a", x, href=link, rel="external" if self.outside(page, link) else None)
                out.append(x)
                continue
            inside = self.dress(page, x.children, up, in_link or name == "a")
            if name == "a" and self.outside(page, attrs["href"]):
                attrs["rel"] = "external"
            elif name == "img":
                path = posixpath.normpath(posixpath.join(posixpath.dirname(page.doc.path), attrs["src"]))
                self.images[path] = "images/" + path.split("images/", 1)[1]
                attrs.update(picture_size(path), loading="lazy")
            elif name in ("td", "th"):
                if attrs.pop("align", None) == "right":
                    attrs["class"] = "number"
            elif level_of(x):
                level = max(1, level_of(x) - up)
                name = f"h{level}"
                if level > 1:
                    inside.append(el("a", href=f"#{attrs['id']}", class_="here", aria_label="Link to this section"))
            made = el(name, attrs, inside)
            out.append(el("div", made, class_="table", tabindex=0) if name == "table" else made)
        return out

    # -- The parts around the text --

    def menu(self, url, page=None):
        """The side menu for the page at `url`: every document, with the pages of the one being read."""
        def entry(name, to):
            here = to == url
            return el("a", name, href="#top" if here else f"site:{to}", aria_current="page" if here else None)

        def pages(doc):
            return el("ul", [el("li", entry(p.title, p.url)) for p in doc.pages[1:]])

        def group(name, to, docs, more=()):
            items = [[entry(d.name, d.url), pages(d) if page and page.doc is d and d.pages[1:] else None] for d in docs]
            return el("h2", entry(name, to) if to else name), el("ul", [el("li", i) for i in [*items, *more]])

        if page and page.doc in self.tutorials.values():
            first, *rest = page.doc.pages
            out = [el("h2", entry("Tutorial", "tutorial/")), el("ul", el("li", entry("Start here", first.url))),
                   el("ol", [el("li", entry(p.title, p.url), value=p.number) for p in rest if p.number]),
                   el("ul", [el("li", entry(p.title, p.url)) for p in rest if not p.number])]
        else:
            out = [group("Tutorial", "tutorial/", self.tutorials.values())]
        out += [group("Guides", "guides/", self.guides),
                group("Reference", "reference/", self.references, [entry(RUST[1], RUST[0])]),
                group("Project", "", self.project)]
        return el("nav", out, id="menu", class_="menu", aria_label="Pages")

    def languages(self, page):
        """The switch between a chapter's three languages. The chapters have the same headings in the same order (the
        tests check it), so each link also knows the section to open in the other language."""
        def sections(page):
            return [x.attrs["id"] for x in page.content if level_of(x)][1:]

        here = page.doc.pages.index(page)
        out = []
        for lang, name in LANGUAGES.items():
            other = self.tutorials[lang].pages[here]
            if other is page:
                out.append(el("a", name, href="#top", aria_current="true", data_language=lang))
            else:
                pairs = json.dumps(dict(zip(sections(page), sections(other))))
                out.append(el("a", name, href=f"site:{other.url}", data_language=lang, data_sections=pairs))
        return el("nav", out, class_="languages", aria_label="Language")

    def place(self, page):
        """The line above a page's title: the document it is part of."""
        doc = page.doc
        if page.first:
            return None
        if doc in self.tutorials.values():
            words = f"Chapter {page.number} of the {doc.name} tutorial" if page.number else f"The {doc.name} tutorial"
        else:
            words = f"{doc.name} reference" if doc in self.references else doc.name
        return el("p", el("a", words, href=f"site:{doc.url}"), class_="place")

    def lay_out(self, view):
        """Makes a page: site/page.html around its text, and around that the menu and its contents."""
        url, body = view["page"]["address"], view["body"].html
        page = self.pages.get(url)
        if url == "":
            body = data.dumps_html(self.menu(url)) + body
        elif url != "404.html":
            contents = [el("li", el("a", short(h["text"]), href=h["link"]), class_=f"level{h['level'] - 1}")
                        for h in view["headings"] if 1 < h["level"] <= 3 and h["id"] != "pages"]
            text, after = web.TrustedHtml(body), []
            if page:
                title, end, rest = body.partition("</h1>")
                text = [web.TrustedHtml(title + end), self.languages(page) if page.doc in self.tutorials.values() else None,
                        web.TrustedHtml(rest)]
                around = [el("a", el("small", name), view[key]["title"], class_=key if key == "next" else "previous",
                             href=view[key]["link"]) for name, key in (("Previous", "previous"), ("Next", "next")) if view[key]]
                after = [el("nav", around, class_="around", aria_label="Pages before and after") if around else None,
                         el("p", el("a", "This page’s source", rel="external", href=f"{REPO}/blob/main/{page.doc.path}"),
                            class_="source")]
            body = data.dumps_html(el(
                "div", self.menu(url, page),
                      el("main", el("article", self.place(page) if page else None, text), after, id="top"),
                      el("nav", [el("h2", "On this page"), el("ul", contents)] if contents else None,
                         class_="contents", aria_label="On this page"), class_="reading"))
        root = urllib.parse.urlparse(ADDRESS).path if url == "404.html" else "../" * url.count("/")
        return self.templates.render("page", {
            "site": view["site"], "title": view["page"]["title"], "description": view["page"]["description"],
            "url": view["page"]["url"], "kind": "text" if url else "home", "root": root, "version": self.version,
            "body": body})

    # -- The pages --

    def title(self, page):
        """A page's name in a browser's tabs and in what a search engine shows."""
        doc = page.doc
        if doc in self.tutorials.values():
            return f"{page.title} in {doc.name}" if page.number else f"{page.title} ({doc.name} tutorial)" \
                if not page.first else f"{doc.name} tutorial"
        kind = f"{doc.name} reference" if doc in self.references else doc.name
        return kind if page.first else f"{page.title}, {kind}"

    def document_page(self, page):
        content = self.dress(page, page.content, 0 if page.first or page.own_title else 1)
        if page.own_title:
            content.insert(0, el("h1", page.title, id="page"))  # (its words may be the name of a section below)
        elif page.number:  # ("3. Sprites": the line above says the number)
            content[0].children[0] = re.sub(r"^\d+\. ", "", content[0].children[0])
        # (a page that starts with a list of its document's sections needs no other)
        listed = re.findall(r"^- .*\]\(#", read(page.doc.path).split("\n## ")[0], re.M)
        if page.first and page.doc.pages[1:] and len(listed) < 5:
            content += self.listing(page)
        self.site.add(page.url, content, self.title(page), menu_title=page.title, source=page.doc.path, starts_part=page.first)

    def listing(self, page):
        """The list of a document's pages, at the end of its first."""
        chapters = page.doc in self.tutorials.values()
        items = [el("li", el("a", p.title, href=f"site:{p.url}"), value=p.number)
                 for p in page.doc.pages[1:] if p.number or not chapters]
        name, tag = ("The chapters", "ol") if chapters else ("The versions" if page.doc.path == "CHANGELOG.md" else "Sections", "ul")
        return el("h2", name, id="pages"), el(tag, items, class_="pages")

    def lists(self):
        """The pages that list the guides and the references."""
        for url, title, intro, found in (
                ("tutorial/", "Tutorial", "The same chapters in three languages, from a first picture to whole games. Pick yours.",
                 [(d.url, d.name, f"Start here in {d.name}.") for d in self.tutorials.values()]),
                ("guides/", "Guides", "One subject each, with every idea shown in Rust, C and Python.",
                 [(d.url, d.name, d.about) for d in self.guides]),
                ("reference/", "Reference", "Every name in the library, for each language.",
                 [(d.url, d.name, d.about) for d in self.references] + [RUST])):
            entries = [el("div", el("dt", el("a", name, href=f"site:{to}")), el("dd", about)) for to, name, about in found]
            self.site.add(url, [el("h1", title), el("p", intro), el("dl", entries, class_="list")], in_search=False)

    def rust_reference(self):
        """The way into cargo doc's pages: the crate's modules, each with its first sentence."""
        items = []
        for name, words in rust_modules():
            shown = el("code", name)
            if self.rust:
                shown = el("a", shown, href=f"site:{RUST[0]}brightkiln/{name}/index.html")
            with web.Markdown().to_document(words) as d:
                items.append(el("div", el("dt", shown), el("dd", d.query("p").to_python().children)))
        if self.rust:
            self.site.copy_folder(cargo_doc(), RUST[0])
            way = el("p", el("a", "Open the crate’s documentation", class_="button main", href=f"site:{RUST[0]}brightkiln/index.html"),
                     class_="actions")
        else:
            way = el("p", "This copy of the site was built without the crate’s own pages. ",
                     el("code", "python3 scripts/build_site.py --rust"), " adds them.")
        self.site.add(RUST[0], [
            el("h1", "Rust reference"),
            el("p", "Every public type, function and constant, with the GPU renderer, windows and sound switched on."), way,
            el("h2", "Modules", id="modules"), el("dl", items, class_="list")], description=RUST[2], starts_part=True, in_search=False)

    def home(self):
        """The home page: site/home.html, with the first chapter's program in each language."""
        programs = []
        for lang, name in LANGUAGES.items():
            page = next(p for p in self.tutorials[lang].pages if p.number == 1)
            code = next(x for x in page.content if x != "\n" and x.attrs.get("data-language") == lang)
            code = el("div", {**code.attrs, "data-program": lang}, code.children)
            programs.append({"language": lang, "name": name, "pressed": str(lang == "python").lower(), "code": data.dumps_html(code)})
        releases = {number: f"{number.removesuffix('.0')}, {name}"
                    for number, name in re.findall(r"^- \*\*([\d.]+), ([^:*]+)", read("ROADMAP.md"), re.M)}
        body = self.templates.render("home", {
            "version": self.version, "programs": programs, "release": releases,
            "count": {k: f"{n:,}" for k, n in counts().items()},
            "install": data.dumps_html(code_block("sh", INSTALL)), "commands": data.dumps_html(code_block("sh", COMMANDS))})
        for img in body.query_all("img[src^='images/']"):
            path = "site/" + img.attr("src")
            self.images[path] = "images/home/" + posixpath.basename(path)
            for name, n in picture_size(path).items():
                img.set_attr(name, str(n))
        self.site.add("", body, "brightkiln", source="site/home.html", in_search=False,
                      description="One library for games, the tools to make them and media processing, "
                                  "written in Rust and the same from Rust, C and Python.")

    def not_found(self):
        """GitHub Pages shows this for any address that has no page."""
        def a(to):
            return el("a", to, href=f"site:{to}/")
        self.site.add("404.html", el(
            "main", el("h1", "No page has this address"),
            el("p", "It may have been mistyped, or be from an older version. Search above, or start from the ", a("tutorial"),
               ", the ", a("guides"), " or the ", a("reference"), "."), id="top", class_="lost"),
            description="This address has no page.")

    # -- Writing it --

    def check(self):
        """What is wrong with the site, as texts: the library follows its links, and this the ones to files of the repository."""
        report = self.site.check()
        return [str(p) for p in report.problems] + self.missing(report.outside), report.links

    @staticmethod
    def missing(outside):
        """The links to the repository's files on GitHub that lead to none."""
        out = []
        for place, link in outside:
            if link.startswith(REPO + "/"):
                m = re.match(r"/(blob|tree)/main/([^#]*)", link[len(REPO):])
                path = os.path.join(ROOT, urllib.parse.unquote(m.group(2))) if m else ""
                if not (os.path.isdir if m and m.group(1) == "tree" else os.path.isfile)(path):
                    out.append(f"{place}: {link} (not a file of the repository)")
        return out

    def build(self, out):
        """Writes the site; nothing, if a link leads nowhere in it."""
        built = self.site.build(out)
        missing = self.missing(built.outside)
        if missing:
            raise SiteError("\n".join(missing))
        # What the search looks through: of the changelog only the headings, not the lists of pages, and each Rust module.
        path = os.path.join(out, "search.json")
        with open(path, encoding="utf-8") as f:
            index = [e for e in json.load(f) if not e[2].endswith("#pages")]
        for entry in index:
            if entry[2].startswith("changelog/"):
                entry[3] = ""
        for name, words in rust_modules():
            index.append(["Rust reference", name, RUST[0] + (f"brightkiln/{name}/index.html" if self.rust else ""), words.replace("`", "")])
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            json.dump(index, f, ensure_ascii=False, separators=(",", ":"))
        return built


def rust_modules():
    """The crate's modules, each with the first sentence of its documentation, as Markdown."""
    lib = read("src/lib.rs")
    for name in sorted(set(re.findall(r"^pub mod (\w+)[;\s]", lib, re.M))):
        path = next((p for p in (f"src/{name}.rs", f"src/{name}/mod.rs") if os.path.exists(os.path.join(ROOT, p))), None)
        if path:
            doc = re.search(r"(?:^//!.*\n)+", read(path), re.M)
            words = " ".join(x[3:].strip() for x in doc.group().split("//!\n")[0].splitlines()) if doc else ""
        else:  # a module written inside lib.rs
            words = " ".join(x[3:].strip() for x in re.search(rf"((?:///.*\n)+)pub mod {name}\b", lib).group(1).splitlines())
        words = re.sub(r"\[(`[^`]*`)\](?:\([^)]*\))?", r"\1", words)
        yield name, re.sub(r" \(0\.\d+\)", "", re.split(r"(?<=\.)\s", words, maxsplit=1)[0])


def cargo_doc():
    """Runs cargo doc in the site's colours: the folder with what it makes. Its own target folder keeps other crates out."""
    target = os.path.join(ROOT, "target", "site-doc")
    os.makedirs(target, exist_ok=True)
    base = urllib.parse.urlparse(ADDRESS).path
    with open(os.path.join(target, "header.html"), "w", encoding="utf-8") as f:
        f.write(f"<style>\n{read('site/rustdoc.css')}</style>\n")
    with open(os.path.join(target, "bar.html"), "w", encoding="utf-8") as f:
        f.write(f'<p class="bk-bar"><a href="{base}">brightkiln</a> <a href="{base}tutorial/rust/">Tutorial</a>'
                f' <a href="{base}guides/">Guides</a> <a href="{base}reference/">Reference</a></p>\n')
    # (rustdoc's flags are split at the separator, so a folder with a space in its name works)
    flags = ["--html-in-header", os.path.join(target, "header.html"), "--html-before-content", os.path.join(target, "bar.html")]
    env = {k: v for k, v in os.environ.items() if k != "RUSTDOCFLAGS"}
    env["CARGO_ENCODED_RUSTDOCFLAGS"] = "\x1f".join(flags)
    shutil.rmtree(os.path.join(target, "doc"), ignore_errors=True)
    if subprocess.run(["cargo", "doc", "--lib", "--no-deps", "--features", "gpu", "--target-dir", target], cwd=ROOT, env=env).returncode:
        raise SiteError("cargo doc failed")
    return "target/site-doc/doc"


def counts():
    """The numbers the home page gives, counted from the repository."""
    docs = [read(f"docs/{name}") for name in sorted(os.listdir(os.path.join(ROOT, "docs"))) if name.endswith(".md")]
    header = re.sub(r"/\*[\s\S]*?\*/", "", read("include/brightkiln.h"))
    return {
        "examples": sum(len(re.findall(r"^ *```(?:python|rust|c)\b", text, re.M)) for text in docs),
        "functions": len(set(re.findall(r"\b(bk_[a-z0-9_]+)\s*\(", header))),
        "fuzz": len(os.listdir(os.path.join(ROOT, "fuzz", "fuzz_targets"))),
    }


class Handler(http.server.SimpleHTTPRequestHandler):
    """Serves the site under /brightkiln/, as GitHub Pages does."""

    def translate_path(self, path):
        if not path.startswith("/brightkiln/"):
            return os.path.join(self.directory, "nothing here")
        return super().translate_path(path[len("/brightkiln"):])

    def do_GET(self):
        if self.path == "/":
            self.send_response(302)
            self.send_header("Location", "/brightkiln/")
            self.end_headers()
        else:
            super().do_GET()

    def send_error(self, code, *args, **kwargs):
        if code != 404:
            return super().send_error(code, *args, **kwargs)
        with open(os.path.join(self.directory, "404.html"), "rb") as f:
            text = f.read()
        self.send_response(404)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(text)))
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(text)

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def log_message(self, *args):
        pass


def main():
    options = argparse.ArgumentParser(description="Builds brightkiln's website from docs/*.md.")
    options.add_argument("--out", default=os.path.join(ROOT, "target", "site"), help="where to write it")
    options.add_argument("--rust", action="store_true", help="add the Rust reference (runs cargo doc)")
    options.add_argument("--serve", action="store_true", help="show it on this computer until Ctrl+C")
    options.add_argument("--port", type=int, default=8000)
    args = options.parse_args()
    out = os.path.abspath(args.out)
    if os.path.exists(os.path.join(out, ".nojekyll")) and not os.path.exists(os.path.join(out, ".brightkiln-site")):
        shutil.rmtree(out)  # (a site from before 0.38, which the library does not know as its own)
    try:
        built = Site(args.rust).build(out)
    except (SiteError, data.DataError) as e:
        sys.exit(f"build_site.py: {e}")
    print(f"{built.pages} pages in {os.path.relpath(out)}, {built.links} links followed")
    if args.serve:
        server = http.server.ThreadingHTTPServer(("127.0.0.1", args.port), functools.partial(Handler, directory=out))
        print(f"http://localhost:{args.port}/brightkiln/ (Ctrl+C stops it)")
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            print()


if __name__ == "__main__":
    main()
