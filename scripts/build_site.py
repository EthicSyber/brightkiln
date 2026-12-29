#!/usr/bin/env python3
"""Builds brightkiln's website from docs/*.md, with Python's standard library alone.

    python3 scripts/build_site.py            # writes target/site
    python3 scripts/build_site.py --serve    # and shows it at http://localhost:8000/brightkiln/
    python3 scripts/build_site.py --rust --check    # with the Rust reference (cargo doc), and every link checked

The pages' addresses are kept by the site Web Kiln builds in 0.38, which replaces this script. A link in the docs that
leads nowhere, or Markdown this script does not know, stops the build with its place. site/ holds the look (style.css),
the behaviour (site.js) and the home page.
"""
import argparse
import functools
import html
import html.parser
import http.server
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import urllib.parse

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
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
    "web": ("web-documents", "Web documents"), "compress": ("compression", "Compression"),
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


def plain(text):
    """A line of Markdown as plain text."""
    text = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", text)
    parts = re.split(r"(`+[^`]+`+)", text)  # (stars inside code, and lone ones, are the text's own)
    parts[::2] = [re.sub(r"(\*\*|(?<!\w)\*)(?=[^\s*,)])(.+?)(?<=[^\s*])\1(?!\w)", r"\2", x) for x in parts[::2]]
    return "".join(parts).replace("`", "").strip()


def short(heading):
    """A heading for the list beside a page: a call without its arguments."""
    return re.sub(r"^([\w.]+)\(.+\)$", r"\1()", plain(heading))


def slug(heading):
    """The anchor GitHub gives a heading, so that links written for GitHub work here."""
    words = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", heading).replace("`", "").strip().lower()
    return re.sub(r"[^\w\- ]", "", words).replace(" ", "-")


def png_size(path):
    with open(path, "rb") as f:
        head = f.read(24)
    if head[:8] != b"\x89PNG\r\n\x1a\n":
        raise SiteError(f"{path}: not a PNG file")
    return struct.unpack(">II", head[16:24])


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
    if language not in TOKENS:
        return html.escape(code, quote=False)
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
        out.append(html.escape(code[at:m.start()], quote=False))
        text = html.escape(text, quote=False)
        out.append(f'<span class="{kind}">{text}</span>' if kind else text)
        at = m.end()
    out.append(html.escape(code[at:], quote=False))
    return "".join(out)


def code_block(code, info):
    """A fence's code. `info` is what follows its backquotes: the language, then notes for the tests."""
    language = re.split(r"[ ,]", info.strip())[0]
    if language == "rust":  # rustdoc leaves lines starting with "# " out of what it shows
        code = "\n".join(line for line in code.split("\n") if not re.match(r"\s*#( |$)", line))
    label = LANGUAGES.get(language, "")
    return (f'<div class="code" data-language="{html.escape(language)}"><pre tabindex="0"'
            f' aria-label="{(label + " code").strip()}"><code>{colour(code, language)}</code></pre></div>')


# ---- Markdown: what the docs use of GitHub's kind ----

_ITEM = re.compile(r"^( *)([-*+]|\d+[.)])( +)(?=\S)")
_HEADING = re.compile(r"^(#{1,6}) +(.*?)(?: +#+)?$")
_FENCE = re.compile(r"^( *)(`{3,}|~{3,})(.*)$")


def closes(line, mark):
    return re.match(rf"^ *{re.escape(mark[0])}{{{len(mark)},}} *$", line)


def headings(lines):
    """Each heading outside the fences: (line number, level, text)."""
    mark = None
    for i, line in enumerate(lines):
        m = _FENCE.match(line)
        if mark:
            if closes(line, mark):
                mark = None
        elif m:
            mark = m.group(2)
        elif _HEADING.match(line):
            yield i, len(_HEADING.match(line).group(1)), _HEADING.match(line).group(2)


class Markdown:
    """Turns lines into HTML. `anchor(line)` names the heading on a line, `link(target)` and `image(target)` say where
    the docs' links lead from this page, `file(path)` where a file named in code is shown, if it is."""

    def __init__(self, anchor, link, image, up=0, file=lambda path: (None, False)):
        self.anchor, self.link, self.image, self.up, self.file = anchor, link, image, up, file

    def inline(self, text):
        kept, bare = [], {}  # (bare: the pieces that are links by themselves, without the link)

        def keep(s):
            kept.append(s)
            return f"\0{len(kept) - 1}\0"

        def code(m):
            inside = m.group(2).replace("\n", " ")
            if inside.startswith(" ") and inside.endswith(" ") and inside.strip():
                inside = inside[1:-1]
            shown = f"<code>{html.escape(inside, quote=False)}</code>"
            piece = keep(shown)
            if re.match(r"(docs|demos|examples|scripts|include|tests|dev|assets)/[\w./-]*\w$", inside):
                address, outside = self.file(inside)
                if address:
                    bare[piece] = shown
                    kept[-1] = f'<a href="{html.escape(address)}"{" rel=external" if outside else ""}>{shown}</a>'
            return piece

        def image(m):
            return keep(self.image(m.group(2), m.group(1)))

        def link(m):
            address, outside = self.link(m.group(2))
            for piece in re.findall("\0\\d+\0", m.group(1)):
                if piece in bare:  # a link does not hold another
                    kept[int(piece.strip("\0"))] = bare[piece]
            return keep(f'<a href="{html.escape(address)}"{" rel=external" if outside else ""}>') + m.group(1) + keep("</a>")

        text = re.sub(r"(?<!`)(`+)(?!`)([\s\S]+?)(?<!`)\1(?!`)", code, text)
        text = re.sub(r"\\([!-/:-@\[-`{-~])", lambda m: keep(html.escape(m.group(1))), text)
        text = re.sub(r"!\[([^\]]*)\]\(([^)\s]+)\)", image, text)
        text = re.sub(r"\[((?:[^\[\]]|\[[^\[\]]*\])*)\]\(([^)\s]+)\)", link, text)
        text = re.sub(r"<(https?://[^>\s]+)>|(?<![\w\"/])(https?://[^\s<>)]*[^\s<>).,;:!?])",
                      lambda m: keep('<a href="{0}" rel=external>{0}</a>'.format(html.escape(m.group(1) or m.group(2)))), text)
        text = html.escape(text, quote=False)
        text = re.sub(r"\*\*(?=\S)([\s\S]+?)(?<=\S)\*\*", r"<strong>\1</strong>", text)
        text = re.sub(r"(?<![\w*])\*(?=[^\s*])([^*]+?)(?<=\S)\*(?![\w*])", r"<em>\1</em>", text)
        while "\0" in text:  # (kept pieces can hold others: code in an image's description)
            text = re.sub("\0(\\d+)\0", lambda m: kept[int(m.group(1))], text)
        return text

    def table(self, rows):
        def cells(row):
            row = re.sub(r"^\||\|$", "", row.strip())
            return [c.strip().replace("\\|", "|") for c in re.split(r"(?<!\\)\|", row)]
        head, align = cells(rows[0]), cells(rows[1])
        styles = [' class="number"' if a.endswith(":") and not a.startswith(":") else "" for a in align]

        def line(row, tag):
            return "<tr>" + "".join(f"<{tag}{s}>{self.inline(c)}</{tag}>" for c, s in zip(cells(row), styles)) + "</tr>"
        for row in rows[2:]:
            if len(cells(row)) != len(head):
                raise SiteError(f"a table's row has {len(cells(row))} cells under {len(head)} headings: {row.strip()}")
        return ('<div class="table" tabindex="0"><table><thead>' + line(rows[0], "th") + "</thead><tbody>"
                + "".join(line(r, "td") for r in rows[2:]) + "</tbody></table></div>")

    def items(self, lines, i, first):
        """The list starting at line `i`: its HTML and the line after it."""
        indent, ordered = len(first.group(1)), first.group(2)[0].isdigit()
        items, loose = [], False
        while i < len(lines):
            m = _ITEM.match(lines[i])
            if not m or len(m.group(1)) != indent or m.group(2)[0].isdigit() != ordered:
                break
            inner = m.end()
            item = [lines[i][inner:]]
            i += 1
            while i < len(lines):
                line = lines[i]
                if not line.strip():
                    after = next((x for x in lines[i:] if x.strip()), "")
                    n = _ITEM.match(after)
                    if len(after) - len(after.lstrip()) >= inner:
                        loose = True
                    elif n and len(n.group(1)) == indent and n.group(2)[0].isdigit() == ordered:
                        loose = True
                        i += 1
                        break
                    else:
                        break
                    item.append("")
                elif len(line) - len(line.lstrip()) >= inner:
                    item.append(line[inner:])
                elif _ITEM.match(line) or _HEADING.match(line) or _FENCE.match(line) or not item[-1]:
                    break
                else:
                    item.append(line.lstrip())
                i += 1
            items.append(item)
        parts = []
        for item in items:
            body = self.blocks(item)
            parts.append("<li>" + (body if loose else re.sub(r"</?p>", "", body)) + "</li>")
        start = int(re.match(r"\d+", first.group(2)).group()) if ordered else 1
        tag = "ol" if ordered else "ul"
        return f"<{tag}{f' start={start}' if start != 1 else ''}>" + "\n".join(parts) + f"</{tag}>", i

    def blocks(self, lines, first_line=None):
        """HTML for `lines`; `first_line` is their place in the file, for the headings' names."""
        out, i = [], 0
        while i < len(lines):
            line = lines[i]
            fence, heading, item = _FENCE.match(line), _HEADING.match(line), _ITEM.match(line)
            if not line.strip():
                i += 1
            elif fence:
                end = i + 1
                while end < len(lines) and not closes(lines[end], fence.group(2)):
                    end += 1
                if end == len(lines):
                    raise SiteError(f"a fence is not closed: {line.strip()}")
                indent = len(fence.group(1))
                code = [x[indent:] if not x[:indent].strip() else x for x in lines[i + 1:end]]
                out.append(code_block("\n".join(code), fence.group(3)))
                i = end + 1
            elif heading:
                level = max(1, len(heading.group(1)) - self.up)
                name = self.anchor(first_line + i)
                words = self.inline(heading.group(2))
                if level > 1:
                    words += f'<a class="here" href="#{name}" aria-label="Link to this section"></a>'
                out.append(f'<h{level} id="{name}">{words}</h{level}>')
                i += 1
            elif line.lstrip().startswith("<!--"):
                while "-->" not in lines[i]:
                    i += 1
                i += 1
            elif line.startswith("|") and i + 1 < len(lines) and re.match(r"^\|[ :|-]+\|$", lines[i + 1].strip()):
                end = i
                while end < len(lines) and lines[end].startswith("|"):
                    end += 1
                out.append(self.table(lines[i:end]))
                i = end
            elif line.startswith(">"):
                raise SiteError(f"a line starts with '>', which Markdown reads as a quotation: {line}")
            elif item:
                text, i = self.items(lines, i, item)
                out.append(text)
            else:
                end = i + 1
                while end < len(lines) and lines[end].strip() and not _FENCE.match(lines[end]) \
                        and not _HEADING.match(lines[end]) and not re.match(r"^([-*+]|1[.)]) +\S|^>|^<!--", lines[end]):
                    end += 1
                out.append("<p>" + self.inline("\n".join(x.strip() for x in lines[i:end])) + "</p>")
                i = end
        return "\n".join(out)


# ---- The pages ----

class Page:
    """One page of a document: its lines from `start` to `end`. `own_title` is one its text does not hold."""

    def __init__(self, doc, url, title, start, end, number=None, own_title=False):
        self.doc, self.url, self.title, self.start, self.end, self.number = doc, url, title, start, end, number
        self.own_title = own_title

    def headings(self):
        """The headings under the page's title: (anchor, level on the page, text)."""
        first, up = (self.start, 0) if self.own_title or self is self.doc.pages[0] else (self.start + 1, 1)
        return [(self.doc.names[i], level - up, text) for i, level, text in self.doc.headings
                if first <= i < self.end and level - up > 1]


class Doc:
    """A Markdown file and its pages: one, one per `##` heading (`cut` is True, or "versions" for the changelog), or the
    areas `cut` gives. What comes before the first cut is the document's first page. A tutorial's numbers are its chapters'."""

    def __init__(self, path, url, name, cut, about=""):
        self.path, self.url, self.name, self.about = path, url, name, about
        self.lines = read(path).split("\n")
        self.headings = list(headings(self.lines))
        self.names, counts = {}, {}
        for i, _, text in self.headings:
            anchor = slug(text)
            n = counts.get(anchor, 0)
            counts[anchor] = n + 1
            self.names[i] = f"{anchor}-{n}" if n else anchor
        self.lines_of = {anchor: i for i, anchor in self.names.items()}
        cuts = []  # (line, address, title, chapter)
        for i, level, text in self.headings if cut else ():
            chapter = re.match(r"(\d+)\. (.*)", plain(text))
            if level != 2 or self.names[i] == "before-you-start":
                continue
            if isinstance(cut, dict):
                if self.names[i] in cut:
                    cuts.append((i, *cut[self.names[i]], None))
            elif cut == "versions":
                cuts.append((i, plain(text).split()[0], plain(text), None))
            elif chapter:
                cuts.append((i, slug(chapter.group(2)), chapter.group(2), int(chapter.group(1))))
            else:
                cuts.append((i, slug(text), plain(text), None))
        if isinstance(cut, dict) and len(cuts) != len(cut):
            raise SiteError(f"{path}: some of the pages' first sections are gone: {set(cut) - set(self.lines_of)}")
        if len({c[1].lower() for c in cuts}) != len(cuts):
            raise SiteError(f"{path}: two pages have the same address")
        ends = [c[0] for c in cuts] + [len(self.lines)]
        self.pages = [Page(self, url, plain(self.headings[0][2]), 0, ends[0])]
        self.pages += [Page(self, f"{url}{address}/", title, i, end, chapter, isinstance(cut, dict))
                       for (i, address, title, chapter), end in zip(cuts, ends[1:])]

    def page_of(self, anchor):
        line = self.lines_of.get(anchor)
        if line is None:
            raise SiteError(f"{self.path} has no heading #{anchor}")
        return next(p for p in self.pages if p.start <= line < p.end), line


class Site:
    def __init__(self, out, rust=False):
        self.out, self.rust = out, rust
        self.version = version()
        self.template = read("site/page.html")
        self.tutorials = {lang: Doc(path, f"tutorial/{lang}/", LANGUAGES[lang], True) for lang, path in TUTORIALS.items()}
        self.guides, self.references, self.project = ([Doc(*d) for d in g] for g in (GUIDES, REFERENCES, PROJECT))
        docs = [*self.tutorials.values(), *self.guides, *self.references, *self.project]
        self.docs = {doc.path: doc for doc in docs}
        self.pages = [p for d in docs for p in d.pages]
        self.images, self.index, self.urls = set(), [], []

    @staticmethod
    def rel(from_url, to):
        """The way from one page to another, or to a file: the site works under any address."""
        up = "../" * from_url.count("/")
        return up + to or "./"

    def to_file(self, url, path, anchor=""):
        """Where the page at `url` links to a file of the repository: its page here, or GitHub. And whether it is outside."""
        doc = self.docs.get(path)
        if doc:
            to, line = doc.page_of(anchor) if anchor else (doc.pages[0], 0)
            hash_ = f"#{anchor}" if anchor and line != to.start else ""
            return (hash_ or "#top") if to.url == url else self.rel(url, to.url) + hash_, False
        kind = "tree" if os.path.isdir(os.path.join(ROOT, path)) else "blob"
        return f"{REPO}/{kind}/main/{path}{'#' + anchor if anchor else ''}", True

    def link(self, page, target):
        """Where a link in the docs leads from `page`, and whether it leaves the site."""
        if re.match(r"(https?|mailto):", target):
            return target, True
        file, _, anchor = target.partition("#")
        path = page.doc.path
        if file:
            path = os.path.normpath(os.path.join(os.path.dirname(path), file)).replace(os.sep, "/")
        if not os.path.exists(os.path.join(ROOT, path)):
            raise SiteError(f"{page.doc.path} links to {target}, which is not there")
        return self.to_file(page.url, path, anchor)

    def file(self, page, path):
        """A file named in code: a link to it, when it is there and is not this page's own."""
        if path == page.doc.path or not os.path.exists(os.path.join(ROOT, path)):
            return None, False
        return self.to_file(page.url, path)

    def image(self, page, target, words):
        path = os.path.normpath(os.path.join(os.path.dirname(page.doc.path), target)).replace(os.sep, "/")
        if not os.path.exists(os.path.join(ROOT, path)):
            raise SiteError(f"{page.doc.path} shows {target}, which is not there")
        self.images.add(path)
        w, h = png_size(os.path.join(ROOT, path))
        to = self.rel(page.url, "images/" + path.split("images/", 1)[1])
        return f'<img src="{to}" alt="{html.escape(plain(words))}" width="{w}" height="{h}" loading="lazy">'

    def write(self, url, text):
        path = os.path.join(self.out, *url.split("/"))
        if url.endswith("/") or not url:
            path = os.path.join(path, "index.html")
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)

    # -- The parts around the text --

    def menu(self, url, page=None):
        """The side menu for the page at `url`: every document, with the pages of the one being read."""
        def entry(name, to, inside=""):
            here = ' aria-current="page"' if to == url else ""
            return f'<a href="{"#top" if here else self.rel(url, to)}"{here}>{html.escape(name)}</a>{inside}'

        def pages(doc):
            return "<ul>" + "".join(f"<li>{entry(p.title, p.url)}</li>" for p in doc.pages[1:]) + "</ul>"

        def title(name, to):
            return f"<h2>{entry(name, to) if to else name}</h2>"

        def group(name, to, docs, more=()):
            items = [entry(d.name, d.url, pages(d) if page and page.doc is d and d.pages[1:] else "") for d in docs]
            return f"{title(name, to)}<ul>" + "".join(f"<li>{i}</li>" for i in [*items, *more]) + "</ul>"

        reading = page and page.doc in self.tutorials.values()
        if reading:
            first, *rest = page.doc.pages
            out = [f"{title('Tutorial', 'tutorial/')}<ul><li>{entry('Start here', first.url)}</li></ul><ol>"]
            out += [f'<li value="{p.number}">{entry(p.title, p.url)}</li>' for p in rest if p.number]
            out += ["</ol><ul>", *(f"<li>{entry(p.title, p.url)}</li>" for p in rest if not p.number), "</ul>"]
        else:
            out = [group("Tutorial", "tutorial/", self.tutorials.values())]
        out.append(group("Guides", "guides/", self.guides))
        out.append(group("Reference", "reference/", self.references, [entry(RUST[1], RUST[0])]))
        out.append(group("Project", "", self.project))
        return f'<nav id="menu" class="menu" aria-label="Pages">{"".join(out)}</nav>'

    def languages(self, page):
        """The switch between a chapter's three languages. The chapters have the same headings in the same order (the
        tests check it), so each link also knows the section to open in the other language."""
        here = page.doc.pages.index(page)
        out = []
        for lang, name in LANGUAGES.items():
            other = self.tutorials[lang].pages[here]
            if other is page:
                out.append(f'<a href="#top" aria-current="true" data-language="{lang}">{name}</a>')
                continue
            pairs = {a[0]: b[0] for a, b in zip(page.headings(), other.headings())}
            out.append(f'<a href="{self.rel(page.url, other.url)}" data-language="{lang}"'
                       f' data-sections="{html.escape(json.dumps(pairs))}">{name}</a>')
        return f'<nav class="languages" aria-label="Language">{"".join(out)}</nav>'

    def around(self, page):
        """The pages before and after this one."""
        pages = page.doc.pages
        at = pages.index(page)
        out = []
        for name, i in (("Previous", at - 1), ("Next", at + 1)):
            if 0 <= i < len(pages):
                out.append(f'<a class="{name.lower()}" href="{self.rel(page.url, pages[i].url)}">'
                           f"<small>{name}</small>{html.escape(pages[i].title)}</a>")
        return f'<nav class="around" aria-label="Pages before and after">{"".join(out)}</nav>' if out else ""

    def fill(self, url, title, description, body, kind, root=None):
        """Writes a page: `body` in site/page.html."""
        root = self.rel(url, "") if root is None else root
        values = {
            "title": html.escape(title), "description": html.escape(description), "body": body, "kind": kind,
            "root": root, "address": ADDRESS + url, "site": ADDRESS, "version": self.version, "repo": REPO,
        }
        self.write(url, re.sub(r"\{\{(\w+)\}\}", lambda m: values[m.group(1)], self.template))
        self.urls.append(url)

    def reading(self, url, title, description, text, page=None, place="", contents="", after=""):
        """A page of text between the menu and its contents."""
        body = (f'<div class="reading">{self.menu(url, page)}<main id="top"><article>{place}{text}</article>{after}</main>'
                f'<nav class="contents" aria-label="On this page">{contents}</nav></div>')
        self.fill(url, title, description, body, "text")

    # -- The pages --

    def place(self, page):
        """The line above a page's title: the document it is part of."""
        doc, first = page.doc, page is page.doc.pages[0]
        if doc in self.tutorials.values():
            words = f"Chapter {page.number} of the {doc.name} tutorial" if page.number else f"The {doc.name} tutorial"
        elif doc in self.references:
            words = f"{doc.name} reference"
        else:
            words = doc.name
        if first:
            return ""
        return f'<p class="place"><a href="{self.rel(page.url, doc.url)}">{html.escape(words)}</a></p>'

    def title(self, page):
        """A page's name in a browser's tabs and in what a search engine shows."""
        doc = page.doc
        if doc in self.tutorials.values():
            return f"{page.title} in {doc.name}" if page.number else f"{page.title} ({doc.name} tutorial)" \
                if page is not doc.pages[0] else f"{doc.name} tutorial"
        kind = f"{doc.name} reference" if doc in self.references else doc.name
        return kind if page is doc.pages[0] else f"{page.title}, {kind}"

    def document_page(self, page):
        doc, first = page.doc, page is page.doc.pages[0]
        md = Markdown(lambda line: doc.names[line], lambda t: self.link(page, t), lambda t, words: self.image(page, t, words),
                      up=0 if first or page.own_title else 1, file=lambda path: self.file(page, path))
        lines = doc.lines[page.start:page.end]
        if not first and not page.own_title:
            lines[0] = "## " + re.sub(r"^\d+\. ", "", _HEADING.match(lines[0]).group(2))
        try:
            text = md.blocks(lines, page.start)
        except SiteError as e:
            raise SiteError(f"{doc.path}, {page.title}: {e}") from None
        if page.own_title:
            text = f"<h1>{html.escape(page.title)}</h1>\n{text}"
        if doc in self.tutorials.values():
            text = text.replace("</h1>", "</h1>" + self.languages(page), 1)
        if first and doc.pages[1:] and len([x for x in lines if re.match(r"- .*\]\(#", x)]) < 5:
            text += self.listing(page)
        contents = "".join(f'<li class="level{level - 1}"><a href="#{name}">{html.escape(short(words))}</a></li>'
                           for name, level, words in page.headings() if level <= 3)
        contents = f"<h2>On this page</h2><ul>{contents}</ul>" if contents else ""
        after = (f'{self.around(page)}<p class="source"><a rel=external href="{REPO}/blob/main/{doc.path}">'
                 f"This page’s source</a></p>")
        prose = [x for x in "\n".join(lines[0 if page.own_title else 1:]).split("\n\n") if re.match(r"[A-Za-z`*\[]", x.strip())]
        about = " ".join(plain(prose[0]).split())[:200] if prose else page.title
        self.reading(page.url, self.title(page), about, text, page, self.place(page), contents, after)
        self.add_to_index(page)

    def listing(self, page):
        """The list of a document's pages, at the end of its first."""
        chapters = page.doc in self.tutorials.values()
        items = [f'<li{f" value={p.number}" if p.number else ""}><a href="{self.rel(page.url, p.url)}">{html.escape(p.title)}</a></li>'
                 for p in page.doc.pages[1:] if p.number or not chapters]
        name, tag = ("The chapters", "ol") if chapters else ("The versions" if page.doc.path == "CHANGELOG.md" else "Sections", "ul")
        return f'<h2 id="pages">{name}</h2><{tag} class="pages">{"".join(items)}</{tag}>'

    def add_to_index(self, page):
        """What the search looks through: each section's heading, address and prose. Of the changelog, the headings."""
        marks = [i for i in page.doc.names if page.start <= i < page.end]
        where = self.title(page)
        if page.own_title:
            self.index.append([where, page.title, page.url, ""])
        for n, i in enumerate(marks):
            end = marks[n + 1] if n + 1 < len(marks) else page.end
            prose, mark = [], None
            for line in page.doc.lines[i + 1:end]:
                m = _FENCE.match(line)
                if mark:
                    mark = None if closes(line, mark) else mark
                elif m:
                    mark = m.group(2)
                elif not re.match(r"^\|[ :|-]+\|$", line.strip()):
                    prose.append(line)
            text = " ".join(plain("\n".join(prose)).replace("|", " ").split())
            title = n == 0 and not page.own_title
            heading = page.title if title else plain(_HEADING.match(page.doc.lines[i]).group(2))
            self.index.append([where, heading, page.url + ("" if title else f"#{page.doc.names[i]}"),
                               "" if page.doc.path == "CHANGELOG.md" else text])

    def lists(self):
        """The pages that list the guides and the references."""
        def entries(url, found):
            return "".join(f'<div><dt><a href="{self.rel(url, to)}">{html.escape(name)}</a></dt><dd>{html.escape(about)}</dd></div>'
                           for to, name, about in found)
        for url, title, intro, found in (
                ("tutorial/", "Tutorial", "The same chapters in three languages, from a first picture to whole games. Pick yours.",
                 [(d.url, d.name, f"Start here in {d.name}.") for d in self.tutorials.values()]),
                ("guides/", "Guides", "One subject each, with every idea shown in Rust, C and Python.",
                 [(d.url, d.name, d.about) for d in self.guides]),
                ("reference/", "Reference", "Every name in the library, for each language.",
                 [(d.url, d.name, d.about) for d in self.references] + [RUST])):
            text = f'<h1>{title}</h1><p>{intro}</p><dl class="list">{entries(url, found)}</dl>'
            self.reading(url, title, intro, text)

    def rust_reference(self):
        """The way into cargo doc's pages: the crate's modules, each with its first sentence."""
        url, items = RUST[0], []
        for name in sorted(set(re.findall(r"^pub mod (\w+)[;\s]", read("src/lib.rs"), re.M))):
            path = next((p for p in (f"src/{name}.rs", f"src/{name}/mod.rs") if os.path.exists(os.path.join(ROOT, p))), None)
            if path:
                doc = re.search(r"(?:^//!.*\n)+", read(path), re.M)
                words = " ".join(x[3:].strip() for x in doc.group().split("//!\n")[0].splitlines()) if doc else ""
            else:  # a module written inside lib.rs
                words = " ".join(x[3:].strip() for x in re.search(rf"((?:///.*\n)+)pub mod {name}\b", read("src/lib.rs")).group(1).splitlines())
            words = re.sub(r"\[(`[^`]*`)\](?:\([^)]*\))?", r"\1", words)
            words = re.sub(r" \(0\.\d+\)", "", re.split(r"(?<=\.)\s", words, maxsplit=1)[0])
            md = Markdown(None, lambda t: (t, True), None)
            shown = f"<code>{name}</code>"
            if self.rust:
                shown = f'<a href="brightkiln/{name}/index.html">{shown}</a>'
            items.append(f"<div><dt>{shown}</dt><dd>{md.inline(words)}</dd></div>")
            self.index.append(["Rust reference", name, url if not self.rust else f"{url}brightkiln/{name}/index.html", plain(words)])
        way = '<p class="actions"><a class="button main" href="brightkiln/index.html">Open the crate’s documentation</a></p>' if self.rust \
            else ("<p>This copy of the site was built without the crate’s own pages. <code>python3 scripts/build_site.py --rust</code>"
                  " adds them.</p>")
        text = (f"<h1>Rust reference</h1><p>Every public type, function and constant, with the GPU renderer, windows and sound"
                f' switched on.</p>{way}<h2 id="modules">Modules</h2><dl class="list">{"".join(items)}</dl>')
        self.reading(url, "Rust reference", RUST[2], text, contents='<h2>On this page</h2><ul><li class="level1"><a href="#modules">Modules</a></li></ul>')

    def cargo_doc(self):
        """Runs cargo doc in the site's colours and copies what it makes. Its own target folder keeps other crates out."""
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
        shutil.copytree(os.path.join(target, "doc"), os.path.join(self.out, *RUST[0].split("/")), dirs_exist_ok=True,
                        ignore=shutil.ignore_patterns(".lock", ".cargo-lock"))

    @staticmethod
    def counts():
        """The numbers the home page gives, counted from the repository."""
        docs = [read(f"docs/{name}") for name in sorted(os.listdir(os.path.join(ROOT, "docs"))) if name.endswith(".md")]
        header = re.sub(r"/\*[\s\S]*?\*/", "", read("include/brightkiln.h"))
        return {
            "examples": sum(len(re.findall(r"^ *```(?:python|rust|c)\b", text, re.M)) for text in docs),
            "functions": len(set(re.findall(r"\b(bk_[a-z0-9_]+)\s*\(", header))),
            "fuzz": len(os.listdir(os.path.join(ROOT, "fuzz", "fuzz_targets"))),
        }

    def home(self):
        """The home page: site/home.html, with the first chapter's program in each language."""
        tabs, programs = [], []
        for lang, name in LANGUAGES.items():
            page = next(p for p in self.tutorials[lang].pages if p.number == 1)
            text = "\n".join(page.doc.lines[page.start:page.end])
            code = re.search(rf"```{lang}[^\n]*\n(.*?)\n```", text, re.S).group(1)
            tabs.append(f'<button type="button" data-language="{lang}" aria-pressed="{str(lang == "python").lower()}">{name}</button>')
            programs.append(code_block(code, lang).replace("<div ", f'<div data-program="{lang}" ', 1))

        def address(m):
            """{{to docs/audio.md}}: a file's page here, or the file on GitHub."""
            path, _, anchor = m.group(1).partition("#")
            if not os.path.exists(os.path.join(ROOT, path)):
                raise SiteError(f"site/home.html links to {path}, which is not there")
            return html.escape(self.to_file("", path, anchor)[0])

        def picture(m):
            name, words = m.group(1), m.group(2)
            w, h = png_size(os.path.join(SITE, "images", name))
            return f'<img src="images/home/{name}" alt="{html.escape(words)}" width="{w}" height="{h}">'

        def release(m):
            """A version's number and name, as ROADMAP.md has them."""
            found = re.search(rf"^- \*\*{re.escape(m.group(1))}, ([^:*]+)", read("ROADMAP.md"), re.M)
            if not found:
                raise SiteError(f"site/home.html names {m.group(1)}, which ROADMAP.md does not have")
            return f"{m.group(1).removesuffix('.0')}, {html.escape(found.group(1))}"
        body = read("site/home.html").replace("{{tabs}}", "".join(tabs)).replace("{{programs}}", "".join(programs))
        body = re.sub(r"\{\{to (\S+)\}\}", address, body)
        body = re.sub(r"\{\{picture (\S+) ([^}]+)\}\}", picture, body)
        counts = self.counts()
        body = re.sub(r"\{\{count (\w+)\}\}", lambda m: f"{counts[m.group(1)]:,}", body)
        body = re.sub(r"\{\{release ([\d.]+)\}\}", release, body)
        body = body.replace("{{commands}}", code_block(COMMANDS, "sh")).replace("{{install}}", code_block(INSTALL, "sh")).replace("{{version}}", self.version)
        body = body.replace("{{repo}}", REPO)
        self.fill("", "brightkiln", "One library for games, the tools to make them and media processing, "
                  "written in Rust and the same from Rust, C and Python.", self.menu("") + body, "home")

    def not_found(self):
        """GitHub Pages shows this for any address that has no page, so its links start from the site's own."""
        base = urllib.parse.urlparse(ADDRESS).path
        text = ('<main id="top" class="lost"><h1>No page has this address</h1><p>It may have been mistyped, or be from an older'
                f' version. Search above, or start from the <a href="{base}tutorial/">tutorial</a>, the <a href="{base}guides/">'
                f'guides</a> or the <a href="{base}reference/">reference</a>.</p></main>')
        self.fill("404.html", "No page has this address", "This address has no page.", text, "text", root=base)
        self.urls.remove("404.html")

    def build(self):
        shutil.rmtree(self.out, ignore_errors=True)
        self.home()
        self.lists()
        for page in self.pages:
            self.document_page(page)
        if self.rust:
            self.cargo_doc()
        self.rust_reference()
        self.not_found()
        for path in self.images:
            self.copy(path, "images/" + path.split("images/", 1)[1])
        for name in sorted(os.listdir(os.path.join(SITE, "images"))):
            self.copy(f"site/images/{name}", f"images/home/{name}")
        for name in ("style.css", "site.js"):
            self.copy(f"site/{name}", name)
        self.copy("assets/fonts/bk_sans.ttf", "bk_sans.ttf")
        self.copy("assets/icon/tile/brightkiln-64.png", "images/icon-64.png")
        self.copy("assets/icon/tile/brightkiln-512.png", "images/icon-512.png")
        self.copy("assets/icon/clear/brightkiln-512.png", "images/mark-512.png")
        self.write("search.json", json.dumps(self.index, ensure_ascii=False, separators=(",", ":")))
        self.write("sitemap.xml", '<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n'
                   + "".join(f"<url><loc>{ADDRESS}{u}</loc></url>\n" for u in self.urls) + "</urlset>\n")
        self.write(".nojekyll", "")

    def copy(self, path, to):
        to = os.path.join(self.out, *to.split("/"))
        os.makedirs(os.path.dirname(to), exist_ok=True)
        shutil.copyfile(os.path.join(ROOT, path), to)


# ---- Checking what was written ----

class _Links(html.parser.HTMLParser):
    """A page's anchors, and the addresses it uses."""

    def __init__(self):
        super().__init__()
        self.anchors, self.twice, self.links = set(), [], []

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if "id" in attrs:
            if attrs["id"] in self.anchors:
                self.twice.append(attrs["id"])
            self.anchors.add(attrs["id"])
        self.links += [attrs[k] for k in ("href", "src") if attrs.get(k) is not None and attrs.get("rel") != "canonical"]
        if "data-sections" in attrs:  # the language switch: the other chapter's anchors
            self.links += [f"{attrs['href']}#{a}" for a in json.loads(attrs["data-sections"]).values()]


def check(out):
    """Reads the site as it was written and follows every link: to a page, a file, an anchor on a page, or a file of the
    repository on GitHub. Other sites are not asked. Gives the links that lead nowhere. cargo doc's pages are not read
    (rustdoc checks its own links), but links to them are followed."""
    base, pages, broken = urllib.parse.urlparse(ADDRESS).path, {}, []
    for folder, folders, files in os.walk(out):
        at = os.path.relpath(folder, out).replace(os.sep, "/")
        if at == RUST[0].strip("/"):
            folders[:] = []  # (the site's own page is there; the rest is cargo doc's)
            files = ["index.html"]
        for name in files:
            if name.endswith(".html"):
                path = name if at == "." else f"{at}/{name}"
                parser = _Links()
                with open(os.path.join(folder, name), encoding="utf-8") as f:
                    parser.feed(f.read())
                pages[path] = parser
    repository = {}

    def leads(path, link):
        """Why `link` on the page `path` leads nowhere, or None."""
        if link.startswith(REPO + "/"):
            m = re.match(r"(blob|tree)/main/([^#]*)(?:#(.*))?$", link[len(REPO) + 1:])
            if not m:
                return "not a file of the repository"
            file = os.path.join(ROOT, urllib.parse.unquote(m.group(2)))
            if not (os.path.isdir if m.group(1) == "tree" else os.path.isfile)(file):
                return "not in the repository"
            if m.group(3):
                if file not in repository:
                    repository[file] = {slug(text) for _, _, text in headings(read(file).split("\n"))}
                if m.group(3) not in repository[file]:
                    return "no such heading"
            return None
        if link.startswith(ADDRESS):
            link = base + link[len(ADDRESS):]
        if re.match(r"[a-z]+:", link):
            return None
        to = urllib.parse.urlparse(urllib.parse.urljoin(base + path, link))
        if not to.path.startswith(base):
            return "outside the site"
        file = urllib.parse.unquote(to.path[len(base):])
        if not file or file.endswith("/"):
            file += "index.html"
        if not os.path.isfile(os.path.join(out, *file.split("/"))):
            return "no such page"
        if to.fragment and file in pages and urllib.parse.unquote(to.fragment) not in pages[file].anchors:
            return "no such anchor"
        return None

    with open(os.path.join(out, "search.json"), encoding="utf-8") as f:
        found = [("index.html", entry[2], "search.json") for entry in json.load(f)]
    with open(os.path.join(out, "sitemap.xml"), encoding="utf-8") as f:
        found += [("index.html", u, "sitemap.xml") for u in re.findall(r"<loc>(.*?)</loc>", f.read())]
    for path, page in pages.items():
        broken += [f"{path}: two anchors #{a}" for a in page.twice]
        found += [(path, link, path) for link in page.links]
    known = {}
    for path, link, where in found:
        if (path, link) not in known:
            known[path, link] = leads(path, link)
            if known[path, link]:
                broken.append(f"{where}: {link} ({known[path, link]})")
    return broken, len(known)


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
    options.add_argument("--out", default=os.path.join(ROOT, "target", "site"), help="where to write it (emptied first)")
    options.add_argument("--rust", action="store_true", help="add the Rust reference (runs cargo doc)")
    options.add_argument("--check", action="store_true", help="follow every link of the finished site")
    options.add_argument("--serve", action="store_true", help="show it on this computer until Ctrl+C")
    options.add_argument("--port", type=int, default=8000)
    args = options.parse_args()
    out = os.path.abspath(args.out)
    if os.path.isdir(out) and os.listdir(out) and not os.path.exists(os.path.join(out, "search.json")):
        sys.exit(f"{out} holds something else: give --out an empty or new folder")
    try:
        site = Site(out, args.rust)
        site.build()
    except SiteError as e:
        sys.exit(f"build_site.py: {e}")
    print(f"{len(site.urls)} pages in {os.path.relpath(out)}")
    if args.check:
        broken, links = check(out)
        if broken:
            sys.exit("\n".join(broken) + f"\nbuild_site.py: {len(broken)} of {links} links lead nowhere")
        print(f"{links} links checked")
    if args.serve:
        server = http.server.ThreadingHTTPServer(("127.0.0.1", args.port), functools.partial(Handler, directory=out))
        print(f"http://localhost:{args.port}/brightkiln/ (Ctrl+C stops it)")
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            print()


if __name__ == "__main__":
    main()
