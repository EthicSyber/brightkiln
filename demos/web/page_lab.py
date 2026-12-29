"""page_lab: a web page read, searched, checked, changed and written, with no window.

    python3 demos/web/page_lab.py OUT_FOLDER [PAGE BASE_URL]

It reads page.html beside it, a small page as people write them: in an old encoding, with tags left open, a script and
addresses that are wrong. It lists what is wrong with it and its headings (read.txt), its links as whole addresses (links.txt), its
style rules with what each matches (styles.txt) and its tags, read as a stream (tags.txt). Then it cleans the page: no scripts, a
list of contents, whole links, UTF-8; and writes it as HTML, XML and brightkiln's binary form (clean.html, clean.xml,
clean.bin). Last come the page's text in other encodings (encodings.txt) and addresses as browsers read them (addresses.txt).
Everything goes into OUT_FOLDER (made if missing), with summary.txt. Give another page and its address to try it on that.
page_lab.rs (Rust) and page_lab.c (C) do the same work and write the same files, byte for byte (python/tests/test_page_lab.py
checks it).
"""
import argparse
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "..", "python"))
from brightkiln import data, web  # noqa: E402

BASE = "https://kiln.example/index.html"


def write(out, name, content):
    with open(os.path.join(out, name), "wb") as f:
        f.write(content if isinstance(content, bytes) else content.encode("utf-8"))


def words(text):
    """The text with every run of spaces and line ends as one space."""
    return " ".join(w for w in text.replace("\n", " ").replace("\t", " ").replace("\r", " ").split(" ") if w)


def read(out, page, lines):
    """The page as a browser reads it, what is wrong with it, and its headings."""
    doc, report = data.Document.parse_html_report(page, fallback="windows-1252", max_errors=100)
    title = doc.query("title")
    t = f"title: {words(title.text_content) if title is not None else 'none'}\n"
    t += f"encoding: {report.encoding}, {report.decode_errors} bad byte sequences\nquirks: {doc.html_quirks}\n"
    for e in report.errors:
        t += f"line {e.pos.line}, column {e.pos.column}: {e.code}\n"
    headings = doc.query_all("h1, h2, h3")
    for h in headings:
        t += f"{h.name} on line {h.pos.line}: {words(h.text_content)}\n"
    write(out, "read.txt", t)
    lines.append(f"read: {report.encoding}, {len(report.errors)} errors, {len(headings)} headings")
    return doc


def links(out, doc, address, lines):
    """Every link as a whole address, for people and for programs."""
    page = web.Url(address)
    base = doc.query("base[href]")  # which relative links go by, if the page has one
    base = page if base is None else page.join(base.attr("href"))
    t, bad, found = f"base: {base}\n", 0, doc.query_all("a[href]")
    for a in found:
        t += f"line {a.pos.line}: {words(a.text_content)}\n"
        try:
            url = base.join(a.attr("href"))
        except web.UrlError as e:
            bad += 1
            t += f"  bad: {e.code}\n"
            continue
        kind = "here" if url.origin == page.origin else "elsewhere" if url.is_special else "no page"
        t += f"  {kind}: {url}\n"
        if url.display() != str(url):
            t += f"  shown as: {url.display()}\n"
        for name, value in url.params:
            t += f"  asks {name} = {value}\n"
    write(out, "links.txt", t)
    lines.append(f"links: {len(found)}, {bad} bad")
    return base


def styles(out, doc, lines):
    """The rules in the page's style sheets, with what each selector matches."""
    t, rules, errors = "", 0, 0
    for style in doc.query_all("style"):
        sheet = web.parse_css(style.text, max_errors=100)
        # Rules can hold rules (@media, nesting): a list of what is still to do, the next one last.
        work = [(rule, 0) for rule in reversed(list(sheet.root["rules"]))]
        while work:
            rule, depth = work.pop()
            pad = "  " * depth
            text = words(rule["text"].value)
            rules += 1
            if rule["at"].value is not None:
                t += f"{pad}@{rule['at'].value} {text}\n"
            elif text.startswith("&"):
                t += f"{pad}{text} (nested)\n"
            else:
                try:
                    selector = web.Selector(text)
                    s = max(selector.specificities)
                    t += f"{pad}{selector} ({s.ids},{s.classes},{s.types}): {len(selector.query_all(doc))} elements\n"
                except data.DataError:  # not CSS, or newer than what this version knows: browsers leave such rules out
                    t += f"{pad}{text} (no selector)\n"
            inside = list(rule["items"]) if rule["items"].kind == "array" else []
            for item in inside:
                if item["type"].value == "declaration":
                    t += f"{pad}  {item['name'].value}: {item['text'].value}\n"
            work += [(item, depth + 1) for item in reversed(inside) if item["type"].value == "rule"]
        for e in sheet.root["errors"]:
            errors += 1
            t += f"line {style.pos.line + e['line'].value - 1}: {e['code'].value}\n"
    write(out, "styles.txt", t)
    lines.append(f"styles: {rules} rules, {errors} errors")


def tags(out, page, lines):
    """How many of each tag, from a stream: the page is never whole in memory."""
    counts, texts = {}, 0
    with data.Reader("html", page, chunk_size=64, fallback="windows-1252") as r:
        for e in r:
            if e.kind == "start_element":
                counts[e.name] = counts.get(e.name, 0) + 1
            elif e.kind == "string":
                texts += len(e.value.encode("utf-8"))
    t = "".join(f"{name} {counts[name]}\n" for name in sorted(counts))
    write(out, "tags.txt", t + f"text: {texts} bytes\n")
    lines.append(f"tags: {sum(counts.values())} of {len(counts)} kinds")


def clean(out, doc, base, lines):
    """The page without scripts, with a list of contents and whole links, in three formats. (To show pages from people you do not
    trust, keep a list of what is allowed instead, and leave out everything else.)"""
    scripts, handlers = doc.query_all("script"), 0
    for s in scripts:
        s.remove()
    for e in doc.query_all("*"):
        for name in e.attrs:
            if name.startswith("on"):
                e.remove_attr(name)
                handlers += 1
    for meta in doc.query_all("meta[charset]"):
        meta.set_attr("charset", "utf-8")  # what it will be written in
    for e in doc.query_all("a[href], img[src]"):
        name = "href" if e.name == "a" else "src"
        try:
            url = base.join(e.attr(name))
        except web.UrlError:
            url = None
        if url is None or url.protocol == "javascript:":
            e.remove_attr(name)
            continue
        e.set_attr(name, str(url))
        if e.name == "a" and url.is_special and url.origin != base.origin:
            e.set_attr("rel", "noopener")
    for b in doc.query_all("base"):
        b.remove()  # the links are whole now, and those to a place in the page must not go by it
    body, headings = doc.query("body"), doc.query_all("h2")
    if body is not None and headings:
        nav = body.add(data.Element("nav", {"class": "contents"}, [], "html"))
        nav.inner_html = "<ol>" + "<li><a></a>" * len(headings) + "</ol>"
        for n, (h, a) in enumerate(zip(headings, nav.query_all("a")), 1):
            if h.attr("id") is None:
                h.set_attr("id", f"part-{n}")
            a.set_attr("href", "#" + web.percent_encode(h.attr("id")))
            a.add(words(h.text_content))  # as a text, which is escaped as it is written
    doc.root.normalize_text()  # texts that are side by side now become one, as they are when the page is read
    doc.save(os.path.join(out, "clean.html"))
    try:
        write(out, "clean.xml", doc.dumps("xml"))
    except ValueError as e:  # HTML allows names that XML does not
        lines.append(f"no XML: {e}")
    write(out, "clean.bin", doc.dumps("binary"))
    back = data.Document.load(os.path.join(out, "clean.html"))
    lines.append(f"clean: {len(scripts)} scripts and {handlers} handlers out, "
                 f"{'the same' if back.same(doc) else 'another'} page when read again")


def encodings(out, doc, lines):
    """The page's text in other encodings, and back."""
    body = doc.query("body")
    text = words(body.text_content) if body is not None else ""
    t, exact = "", 0
    for name in ("utf-8", "windows-1252", "iso-8859-7", "shift_jis", "gb18030", "koi8-u"):
        there = web.encode(text, name)
        back = web.decode(there.data, name)
        exact += back.text == text
        t += (f"{there.encoding}: {len(there.data)} bytes, {there.errors} characters missing, "
              f"{'the same' if back.text == text else 'not the same'} when read back\n")
    write(out, "encodings.txt", t)
    lines.append(f"encodings: {exact} of 6 hold the page's text")


ADDRESSES = [
    "HTTP://Example.COM:80/a/./b/../c", "https://bücher.example/lesen?q=ton#1", "http://0x7f.1/", "https:\\\\user:pw@kiln.example\\x",
    "http://[2001:DB8:0:0::1]:8080/", "file:///C|/kiln/page.html", "https://a b.example/", "https://xn--a.example/",
    "http://1.2.3.256/", "https://kiln.example:99999/", "kiln.example",
]


def addresses(out, lines):
    """Addresses as people type them, as browsers read them."""
    t, bad = "", 0
    for text in ADDRESSES:
        fine, issues = web.check_url(text)
        t += f"{text}\n"
        if fine:
            url = web.Url(text)
            t += f"  {url} ({url.host_kind or 'no host'}, port {url.port_or_default or 'none'})\n"
        else:
            bad += 1
        for i in issues:
            t += f"  byte {i.offset}: {i.code}\n"
    write(out, "addresses.txt", t)
    lines.append(f"addresses: {len(ADDRESSES)}, {bad} bad")


def run(out, page, address):
    """Runs every section into `out` and gives the summary's lines."""
    os.makedirs(out, exist_ok=True)
    lines = []
    doc = read(out, page, lines)
    base = links(out, doc, address, lines)
    styles(out, doc, lines)
    tags(out, page, lines)
    clean(out, doc, base, lines)
    encodings(out, doc, lines)
    addresses(out, lines)
    write(out, "summary.txt", "\n".join(lines) + "\n")
    return lines


def main():
    p = argparse.ArgumentParser(description="a web page read, searched, checked, changed and written")
    p.add_argument("out", help="the folder to write into (made if missing)")
    p.add_argument("page", nargs="?", default=os.path.join(HERE, "page.html"), help="the page to read")
    p.add_argument("base", nargs="?", default=BASE, help="the address it is from")
    a = p.parse_args()
    with open(a.page, "rb") as f:
        page = f.read()
    for line in run(a.out, page, a.base):
        print(line)
    print(f"page_lab: done, files in {a.out}")


if __name__ == "__main__":
    main()
