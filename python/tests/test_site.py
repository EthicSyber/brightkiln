"""The website (scripts/build_site.py): it builds from the docs, with this Python and brightkiln.web."""
import html.parser
import json
import os
import re
import sys
import urllib.parse

import pytest

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(ROOT, "scripts"))
import build_site  # noqa: E402

sys.path.pop(0)


@pytest.fixture(scope="module")
def site():
    """The whole site but cargo doc's pages."""
    return build_site.Site()


@pytest.fixture(scope="module")
def built(site, tmp_path_factory):
    """The site, and where it is written."""
    out = tmp_path_factory.mktemp("site") / "site"
    site.build(str(out))
    return site, out


def urls(out):
    return {"" if p.parent == out else p.parent.relative_to(out).as_posix() + "/" for p in out.rglob("index.html")}


def page(out, url):
    return (out / url / "index.html").read_text(encoding="utf-8")


def test_the_site_builds(built):
    site, out = built
    assert urls(out) == {*site.pages, "", "tutorial/", "guides/", "reference/", "reference/rust/"}
    for url in urls(out):
        text = page(out, url)
        assert text.count("<h1") == 1 and "\0" not in text, url
        # (in a tag: the guide on whole sites shows it in its code)
        assert len(re.findall(r'<[^<>]* aria-current="page"', text)) == (url != ""), url
    # (the guides show templates, whose values are written the same)
    assert not re.search(r"\{\{\w+\}\}", page(out, ""))
    index = json.loads((out / "search.json").read_text(encoding="utf-8"))
    assert {address.split("#")[0] for _, _, address, _ in index} >= set(site.pages)
    assert len(index) == len({address for _, _, address, _ in index}) + sum(a == "reference/rust/" for _, _, a, _ in index) - 1


class Reader(html.parser.HTMLParser):
    """A page's places, and the addresses on it."""

    def __init__(self, text):
        super().__init__()
        self.ids, self.links = [], []
        self.feed(text)

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        self.ids += [attrs["id"]] if "id" in attrs else []
        self.links += [attrs[k] for k in ("href", "src") if k in attrs]
        if "data-sections" in attrs:  # the language switch: the other chapter's places
            self.links += [f"{attrs['href']}#{a}" for a in json.loads(attrs["data-sections"]).values()]


def test_every_link_resolves(built):
    """The library follows them before it writes; this reads what it wrote, with Python's own reader."""
    out, base = built[1], urllib.parse.urlparse(build_site.ADDRESS)
    pages = {p.relative_to(out).as_posix(): Reader(p.read_text(encoding="utf-8")) for p in out.rglob("*.html")}
    links = {(name, x) for name, p in pages.items() for x in p.links}
    links |= {("index.html", a) for _, _, a, _ in json.loads((out / "search.json").read_text(encoding="utf-8"))}
    links |= {("index.html", a) for a in re.findall("<loc>(.*?)</loc>", (out / "sitemap.xml").read_text(encoding="utf-8"))}
    followed = 0
    for name, link in links:
        to = urllib.parse.urlparse(urllib.parse.urljoin(build_site.ADDRESS + name, link))
        if to.netloc != base.netloc:
            continue
        assert to.path.startswith(base.path), (name, link)
        file = urllib.parse.unquote(to.path[len(base.path):])
        file += "index.html" if not file or file.endswith("/") else ""
        assert (out / file).is_file(), (name, link)
        assert not to.fragment or urllib.parse.unquote(to.fragment) in pages[file].ids, (name, link)
        followed += 1
    assert followed > 10000
    assert all(len(p.ids) == len(set(p.ids)) for p in pages.values())


def test_links_that_lead_nowhere_stop_the_build(tmp_path):
    site = build_site.Site()
    assert site.check()[0] == []
    wrong = ["missing.md", "tutorial.md#no-such-heading", "#no-such-heading", "../README.md#nowhere", "site:nowhere/", "/other/",
             build_site.REPO + "/blob/main/nothing.md", build_site.REPO + "/tree/main/README.md"]
    site.site.add("wrong/", [build_site.el("a", "x", href=x) for x in wrong], "Wrong", source="docs/audio.md")
    problems, _ = site.check()
    assert len(problems) == len(wrong) and all(p.startswith("/wrong/: ") for p in problems), problems
    with pytest.raises(build_site.data.DataError, match="nothing is written"):
        site.build(str(tmp_path / "site"))
    assert not (tmp_path / "site").exists()


def test_the_addresses_stay(site):
    """Other sites link to these: a page that moves breaks their links."""
    urls = set(site.pages)
    for language in build_site.LANGUAGES:
        chapters = [p for p in site.tutorials[language].pages if p.number]
        assert [p.number for p in chapters] == list(range(1, len(chapters) + 1))
        assert f"tutorial/{language}/sprites-and-transforms/" in urls and f"tutorial/{language}/" in urls
    assert {"guides/audio/the-mixer/", "guides/image-editor/", "reference/python/windows-and-input/", "reference/c/collision/",
            "roadmap/", "changelog/0.36.0/"} <= urls
    assert all(re.fullmatch(r"([a-z0-9._-]+/)+", u) for u in urls), sorted(urls)


def test_the_documents_are_all_there(site):
    paths = {f"docs/{name}" for name in os.listdir(os.path.join(ROOT, "docs")) if name.endswith(".md")}
    assert paths <= set(site.docs), "a guide in docs/ is not in scripts/build_site.py's lists"


def dressed(site, text, up=0):
    """Markdown as it is on the tutorial's first page."""
    first = site.tutorials["python"].pages[0]
    with build_site.MARKDOWN.to_document(text) as d:
        return build_site.data.dumps_html(site.dress(first, d.to_python(), up)).strip()


def test_a_file_named_in_code_is_a_link_but_not_inside_one(site):
    assert dressed(site, "`docs/keys.md`") == '<p><a href="keys.md"><code>docs/keys.md</code></a></p>'
    assert dressed(site, "[`docs/keys.md`](audio.md)") == '<p><a href="audio.md"><code>docs/keys.md</code></a></p>'
    assert dressed(site, "`dev/plan.md`") == '<p><a href="../dev/plan.md" rel="external"><code>dev/plan.md</code></a></p>'
    assert dressed(site, "`docs/nothing.md`") == "<p><code>docs/nothing.md</code></p>"


def test_what_the_look_needs(site):
    table = dressed(site, "| a | n |\n|---|--:|\n| `x\\|y` | 1 |")
    assert table.startswith('<div class="table" tabindex="0"><table>')
    assert '<th class="number">n</th>' in table and '<td><code>x|y</code></td>' in table
    assert dressed(site, "### A b", 1) == \
        '<h2 id="a-b">A b<a href="#a-b" class="here" aria-label="Link to this section"></a></h2>'
    assert dressed(site, "[a](https://b.org)") == '<p><a href="https://b.org" rel="external">a</a></p>'
    assert build_site.short("Surface.blit(src, dest=(0, 0), *, scale=None)") == "Surface.blit()"


def test_colouring_keeps_the_code():
    """Colours are only added: without them every example in the docs is as it was."""
    for name in os.listdir(os.path.join(ROOT, "docs")):
        if name.endswith(".md"):
            text = build_site.read(f"docs/{name}")
            for language, code in re.findall(r"^```(\w+)[^\n]*\n(.*?)^```", text, re.M | re.S):
                assert build_site.text_of(build_site.colour(code, language)) == code, name


def test_the_home_page(built):
    site, out = built
    text = page(out, "")
    assert re.search(r"<h1[^>]*>Raw material, Forged from the Kiln</h1>", text)
    assert all(build_site.counts().values()), build_site.counts()
    assert re.findall(r'data-program="(\w+)"', text) == ["python", "rust", "c"]
