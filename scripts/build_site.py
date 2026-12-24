#!/usr/bin/env python3
"""Builds brightkiln's website from docs/*.md, with Python's standard library alone.

    python3 scripts/build_site.py            # writes target/site
    python3 scripts/build_site.py --serve    # and shows it at http://localhost:8000/brightkiln/

The pages' addresses are kept by the site Web Kiln builds in 0.38, which replaces this script. A link in the docs that
leads nowhere, or Markdown this script does not know, stops the build with its place. site/ holds the look (style.css),
the behaviour (site.js) and the home page.
"""
import argparse
import functools
import html
import http.server
import json
import os
import re
import shutil
import struct
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
SITE = os.path.join(ROOT, "site")
REPO = "https://github.com/EthicSyber/brightkiln"
ADDRESS = "https://ethicsyber.github.io/brightkiln/"

LANGUAGES = {"python": "Python", "rust": "Rust", "c": "C"}
TUTORIALS = {"python": "docs/tutorial.md", "rust": "docs/tutorial-rust.md", "c": "docs/tutorial-c.md"}

# The first piece shows the home page and one chapter. The menu lists the rest without a link, and links in the text go to
# the file on GitHub. The second piece builds every page and removes this.
DRAFT_CHAPTER = "sprites-and-transforms"
# What the menu lists beside the tutorial: the group, then its pages.
MENU = [("Guides", ["Audio", "Imaging", "The image editor", "Text", "Compression and zip", "Key codes"]),
        ("Reference", ["Python", "C", "Rust"]),
        ("Project", ["Roadmap", "Changelog"])]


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
    return re.sub(r"(`+|\*\*|\*)", "", text).strip()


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
    the docs' links lead from this page."""

    def __init__(self, anchor, link, image, up=0):
        self.anchor, self.link, self.image, self.up = anchor, link, image, up

    def inline(self, text):
        kept = []

        def keep(s):
            kept.append(s)
            return f"\0{len(kept) - 1}\0"

        def code(m):
            inside = m.group(2).replace("\n", " ")
            if inside.startswith(" ") and inside.endswith(" ") and inside.strip():
                inside = inside[1:-1]
            return keep(f"<code>{html.escape(inside, quote=False)}</code>")

        def image(m):
            return keep(self.image(m.group(2), m.group(1)))

        def link(m):
            address, outside = self.link(m.group(2))
            return keep(f'<a href="{html.escape(address)}"{outside and " rel=external" or ""}>') + m.group(1) + keep("</a>")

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
    """One page of a document: its lines from `start` to `end`."""

    def __init__(self, doc, url, title, start, end, number=None):
        self.doc, self.url, self.title, self.start, self.end, self.number = doc, url, title, start, end, number
        self.ready = True

    def headings(self):
        return [(self.doc.names[i], level, text) for i, level, text in self.doc.headings if self.start <= i < self.end]


class Doc:
    """A Markdown file, cut into a page per `##` heading when `split`."""

    def __init__(self, path, url, split):
        self.path = path
        self.lines = read(path).split("\n")
        self.headings = list(headings(self.lines))
        self.names, counts = {}, {}
        for i, _, text in self.headings:
            name = slug(text)
            n = counts.get(name, 0)
            counts[name] = n + 1
            self.names[i] = f"{name}-{n}" if n else name
        cuts = [(i, text) for i, level, text in self.headings if level == 2] if split else []
        self.pages = [Page(self, url, plain(self.headings[0][2]), 0, cuts[0][0] if cuts else len(self.lines))]
        for (i, text), (end, _) in zip(cuts, cuts[1:] + [(len(self.lines), None)]):
            m = re.match(r"(\d+)\. (.*)", plain(text))
            title = m.group(2) if m else plain(text)
            self.pages.append(Page(self, f"{url}{slug(title)}/", title, i, end, m and int(m.group(1))))

    def page_of(self, anchor):
        line = next((i for i, name in self.names.items() if name == anchor), None)
        if line is None:
            raise SiteError(f"{self.path} has no heading #{anchor}")
        return next(p for p in self.pages if p.start <= line < p.end), line


class Site:
    def __init__(self, out):
        self.out = out
        self.version = version()
        self.template = read("site/page.html")
        self.tutorials = {lang: Doc(path, f"tutorial/{lang}/", True) for lang, path in TUTORIALS.items()}
        self.docs = {doc.path: doc for doc in self.tutorials.values()}
        for doc in self.docs.values():
            for page in doc.pages:
                page.ready = page.url.endswith(f"/{DRAFT_CHAPTER}/")
        self.pages = [p for d in self.docs.values() for p in d.pages if p.ready]
        self.images, self.index = set(), []

    @staticmethod
    def rel(from_url, to):
        """The way from one page to another, or to a file: the site works under any address."""
        up = "../" * from_url.count("/")
        return up + to or "./"

    def link(self, page, target):
        """Where a link in the docs leads from `page`, and whether it leaves the site."""
        if re.match(r"(https?|mailto):", target):
            return target, True
        file, _, anchor = target.partition("#")
        path = os.path.normpath(os.path.join(os.path.dirname(page.doc.path), file)).replace(os.sep, "/") if file else page.doc.path
        if not os.path.exists(os.path.join(ROOT, path)):
            raise SiteError(f"{page.doc.path} links to {target}, which is not there")
        doc = self.docs.get(path)
        if doc:
            to, line = doc.page_of(anchor) if anchor else (doc.pages[0], 0)
            if to.ready:
                hash_ = f"#{anchor}" if anchor and line != to.start else ""
                return (hash_ or "#top") if to is page else self.rel(page.url, to.url) + hash_, False
        kind = "tree" if os.path.isdir(os.path.join(ROOT, path)) else "blob"
        return f"{REPO}/{kind}/main/{path}{'#' + anchor if anchor else ''}", True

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

    def menu(self, page):
        """The side menu, on `page`'s language."""
        language = page.url.split("/")[1]
        out = ["<h2>Tutorial</h2><ol>"]
        for p in self.tutorials[language].pages:
            if p.number is None:
                continue
            if p is page:
                out.append(f'<li value="{p.number}"><a href="#top" aria-current="page">{html.escape(p.title)}</a></li>')
            elif p.ready:
                out.append(f'<li value="{p.number}"><a href="{self.rel(page.url, p.url)}">{html.escape(p.title)}</a></li>')
            else:
                out.append(f'<li value="{p.number}"><span>{html.escape(p.title)}</span></li>')
        out.append("</ol>")
        for name, entries in MENU:
            out.append(f"<h2>{name}</h2><ul>" + "".join(f"<li><span>{html.escape(e)}</span></li>" for e in entries) + "</ul>")
        return "\n".join(out)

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
            pairs = {a[0]: b[0] for a, b in zip(page.headings()[1:], other.headings()[1:])}
            out.append(f'<a href="{self.rel(page.url, other.url)}" data-language="{lang}"'
                       f" data-sections='{html.escape(json.dumps(pairs), quote=True)}'>{name}</a>")
        return f'<nav class="languages" aria-label="Language">{"".join(out)}</nav>'

    def around(self, page):
        """The pages before and after this one."""
        pages = [p for p in page.doc.pages if p.number]
        at = pages.index(page)
        out = []
        for name, i in (("Previous", at - 1), ("Next", at + 1)):
            if not 0 <= i < len(pages):
                continue
            p = pages[i]
            words = f"<small>{name}</small>{html.escape(p.title)}"
            out.append(f'<a class="{name.lower()}" href="{self.rel(page.url, p.url)}">{words}</a>' if p.ready
                       else f'<span class="{name.lower()}">{words}</span>')
        return f'<nav class="around" aria-label="Chapters">{"".join(out)}</nav>'

    def fill(self, url, title, description, body, kind):
        values = {
            "title": html.escape(title), "description": html.escape(description), "body": body, "kind": kind,
            "root": self.rel(url, ""), "address": ADDRESS + url, "site": ADDRESS, "version": self.version, "repo": REPO,
            "tutorial": self.rel(url, f"tutorial/python/{DRAFT_CHAPTER}/"),
        }
        self.write(url, re.sub(r"\{\{(\w+)\}\}", lambda m: values[m.group(1)], self.template))

    def chapter(self, page):
        md = Markdown(lambda line: page.doc.names[line], lambda t: self.link(page, t),
                      lambda t, words: self.image(page, t, words), up=1)
        lines = page.doc.lines[page.start:page.end]
        lines[0] = "## " + re.sub(r"^\d+\. ", "", _HEADING.match(lines[0]).group(2))
        try:
            text = md.blocks(lines, page.start)
        except SiteError as e:
            raise SiteError(f"{page.doc.path}, {page.title}: {e}") from None
        text = text.replace("</h1>", "</h1>" + self.languages(page), 1)
        contents = "".join(f'<li class="level{level - 2}"><a href="#{name}">{html.escape(plain(words))}</a></li>'
                           for name, level, words in page.headings()[1:] if level <= 4)
        contents = f'<h2>On this page</h2><ul>{contents}</ul>' if contents else ""
        language = LANGUAGES[page.url.split("/")[1]]
        body = (f'<div class="reading"><nav id="menu" class="menu" aria-label="Pages">{self.menu(page)}</nav>'
                f'<main id="top"><article><p class="place">Chapter {page.number} of the {language} tutorial</p>{text}</article>'
                f'{self.around(page)}<p class="source"><a rel=external href="{REPO}/blob/main/{page.doc.path}">'
                f'This page’s source</a></p></main>'
                f'<nav class="contents" aria-label="On this page">{contents}</nav></div>')
        first = next(x for x in "\n".join(lines[1:]).split("\n\n") if x.strip())
        self.fill(page.url, f"{page.title} in {language}", " ".join(plain(first).split())[:200], body, "chapter")
        self.add_to_index(page, language)

    def add_to_index(self, page, where):
        """What the search looks through: each section's heading, address and prose."""
        marks = [i for i, _, _ in page.doc.headings if page.start <= i < page.end]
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
            heading = page.title if n == 0 else plain(_HEADING.match(page.doc.lines[i]).group(2))
            self.index.append([f"{page.title}, {where}", heading, page.url + (f"#{page.doc.names[i]}" if n else ""), text])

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
            """{{to docs/audio.md}}: a page of the docs, or its file on GitHub while the page is not built."""
            home = Page(Doc("README.md", "", False), "", "", 0, 0)
            return html.escape(self.link(home, m.group(1))[0])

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
        body = body.replace("{{commands}}", code_block(COMMANDS, "sh")).replace("{{version}}", self.version)
        body = body.replace("{{repo}}", REPO)
        self.fill("", "brightkiln", "One library for games, the tools to make them and media processing, "
                  "written in Rust and the same from Rust, C and Python.", body, "home")

    def build(self):
        shutil.rmtree(self.out, ignore_errors=True)
        self.home()
        for page in self.pages:
            self.chapter(page)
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
        self.write(".nojekyll", "")

    def copy(self, path, to):
        to = os.path.join(self.out, *to.split("/"))
        os.makedirs(os.path.dirname(to), exist_ok=True)
        shutil.copyfile(os.path.join(ROOT, path), to)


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

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def log_message(self, *args):
        pass


def main():
    options = argparse.ArgumentParser(description="Builds brightkiln's website from docs/*.md.")
    options.add_argument("--out", default=os.path.join(ROOT, "target", "site"), help="where to write it (emptied first)")
    options.add_argument("--serve", action="store_true", help="show it on this computer until Ctrl+C")
    options.add_argument("--port", type=int, default=8000)
    args = options.parse_args()
    out = os.path.abspath(args.out)
    if os.path.isdir(out) and os.listdir(out) and not os.path.exists(os.path.join(out, "search.json")):
        sys.exit(f"{out} holds something else: give --out an empty or new folder")
    site = Site(out)
    try:
        site.build()
    except SiteError as e:
        sys.exit(f"build_site.py: {e}")
    print(f"{len(site.pages) + 1} pages in {os.path.relpath(out)}")
    if args.serve:
        server = http.server.ThreadingHTTPServer(("127.0.0.1", args.port), functools.partial(Handler, directory=out))
        print(f"http://localhost:{args.port}/brightkiln/ (Ctrl+C stops it)")
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            print()


if __name__ == "__main__":
    main()
