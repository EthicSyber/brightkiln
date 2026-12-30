"""The website (scripts/build_site.py): it builds from the docs, with this Python and nothing installed."""
import json
import os
import re
import shutil
import sys

import pytest

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
sys.path.insert(0, os.path.join(ROOT, "scripts"))
import build_site  # noqa: E402

sys.path.pop(0)


def markdown(text):
    lines = text.split("\n")
    md = build_site.Markdown(lambda line: f"h{line}", lambda t: (t, False), lambda t, words: f"<img {t}>")
    return md.blocks(lines, 0)


@pytest.fixture(scope="module")
def built(tmp_path_factory):
    """The whole site but cargo doc's pages, and where it is."""
    out = tmp_path_factory.mktemp("site") / "site"
    site = build_site.Site(str(out))
    site.build()
    return site, out


def page(out, url):
    return (out / url / "index.html").read_text(encoding="utf-8")


def test_the_site_builds(built):
    site, out = built
    for url in site.urls:
        text = page(out, url)
        assert text.count("<h1") == 1 and "\0" not in text, url
        # (in a tag: the guide on whole sites shows it in its code)
        assert len(re.findall(r'<[^<>]* aria-current="page"', text)) == (url != ""), url
    # (the guides show templates, whose values are written the same)
    assert not re.search(r"\{\{\w+\}\}", page(out, ""))
    index = json.loads((out / "search.json").read_text(encoding="utf-8"))
    assert {address.split("#")[0] for _, _, address, _ in index} >= {p.url for p in site.pages}


def test_every_link_resolves(built):
    broken, links = build_site.check(str(built[1]))
    assert not broken, "\n".join(broken)
    assert links > 10000


def test_the_check_finds_broken_links(built, tmp_path):
    out = tmp_path / "site"
    shutil.copytree(built[1], out)
    wrong = {"../nowhere/": "no such page", "#nowhere": "no such anchor", "../../roadmap/#nowhere": "no such anchor",
             "../../../other/": "outside the site", build_site.REPO + "/blob/main/nothing.md": "not in the repository",
             build_site.REPO + "/blob/main/README.md#nowhere": "no such heading"}
    file = out / "guides" / "audio" / "index.html"
    text = file.read_text(encoding="utf-8")
    file.write_text(text + "".join(f'<a href="{x}">x</a>' for x in wrong) + '<p id="top">twice</p>', encoding="utf-8")
    broken, _ = build_site.check(str(out))
    for link, why in wrong.items():
        assert f"guides/audio/index.html: {link} ({why})" in broken, broken
    assert "guides/audio/index.html: two anchors #top" in broken and len(broken) == len(wrong) + 1


def test_the_addresses_stay():
    """Other sites link to these: a page that moves breaks their links, and 0.38's site keeps them too."""
    site = build_site.Site("")
    urls = {p.url for p in site.pages}
    for language in build_site.LANGUAGES:
        chapters = [p for p in site.tutorials[language].pages if p.number]
        assert [p.number for p in chapters] == list(range(1, len(chapters) + 1))
        assert f"tutorial/{language}/sprites-and-transforms/" in urls and f"tutorial/{language}/" in urls
    assert {"guides/audio/the-mixer/", "guides/image-editor/", "reference/python/windows-and-input/", "reference/c/collision/",
            "roadmap/", "changelog/0.36.0/"} <= urls
    assert all(re.fullmatch(r"([a-z0-9._-]+/)+", u) for u in urls), sorted(urls)


def test_the_documents_are_all_there():
    paths = {f"docs/{name}" for name in os.listdir(os.path.join(ROOT, "docs")) if name.endswith(".md")}
    assert paths <= set(build_site.Site("").docs), "a guide in docs/ is not in scripts/build_site.py's lists"


@pytest.mark.parametrize("text, expected", [
    ("a `b*c*` *d* **e `f`**", "<p>a <code>b*c*</code> <em>d</em> <strong>e <code>f</code></strong></p>"),
    ("2 * 3 * 4 <world> & `<a>`", "<p>2 * 3 * 4 &lt;world&gt; &amp; <code>&lt;a&gt;</code></p>"),
    ("[`x` y](z.md#a)", '<p><a href="z.md#a"><code>x</code> y</a></p>'),
    ("- a\n  b\n- c\n\nd", "<ul><li>a\nb</li>\n<li>c</li></ul>\n<p>d</p>"),
    ("- a\n  - b", "<ul><li>a\n<ul><li>b</li></ul></li></ul>"),
    ("3. a\n\n   b", "<ol start=3><li><p>a</p>\n<p>b</p></li></ol>"),
])
def test_markdown(text, expected):
    assert markdown(text) == expected


def test_plain_text_keeps_the_stars_that_are_its_own():
    assert build_site.plain("**a** *b* `f(x, *, y)` 2 * 3 [c](d)") == "a b f(x, *, y) 2 * 3 c"
    assert build_site.plain("f(a, *, b=1, **options)") == "f(a, *, b=1, **options)"
    assert build_site.short("Surface.blit(src, dest=(0, 0), *, scale=None)") == "Surface.blit()"


def test_a_table_keeps_a_bar_in_code():
    assert "<td><code>a|b</code></td>" in markdown("| x | y |\n|---|---|\n| `a\\|b` | c |")


@pytest.mark.parametrize("text", ["```c\nnever closed", "> a quotation", "| a | b |\n|---|---|\n| c |"])
def test_unknown_markdown_stops_the_build(text):
    with pytest.raises(build_site.SiteError):
        markdown(text)


def test_colouring_keeps_the_code():
    """Colours are only added: without them every example in the docs is as it was."""
    import html
    for name in os.listdir(os.path.join(ROOT, "docs")):
        if name.endswith(".md"):
            text = build_site.read(f"docs/{name}")
            for language, code in re.findall(r"^```(\w+)[^\n]*\n(.*?)^```", text, re.M | re.S):
                shown = re.sub(r"</?span[^>]*>", "", build_site.colour(code, language))
                assert html.unescape(shown) == html.unescape(html.escape(code, quote=False)), name


def test_links_that_lead_nowhere_stop_the_build():
    site = build_site.Site("")
    first = site.tutorials["python"].pages[0]
    for target in ("missing.md", "tutorial.md#no-such-heading", "#no-such-heading"):
        with pytest.raises(build_site.SiteError):
            site.link(first, target)


def test_a_file_named_in_code_is_a_link_but_not_inside_one():
    site = build_site.Site("")
    first = site.tutorials["python"].pages[0]
    md = build_site.Markdown(None, lambda t: site.link(first, t), None, file=lambda path: site.file(first, path))
    assert md.inline("`docs/keys.md`") == '<a href="../../guides/key-codes/"><code>docs/keys.md</code></a>'
    assert md.inline("[`docs/keys.md`](audio.md)") == '<a href="../../guides/audio/"><code>docs/keys.md</code></a>'
    assert md.inline("`docs/nothing.md`") == "<code>docs/nothing.md</code>"


def test_the_home_page(built):
    site, out = built
    text = page(out, "")
    assert "<h1>Raw material, Forged from the Kiln</h1>" in text
    assert all(site.counts().values()), site.counts()
    assert re.findall(r'data-program="(\w+)"', text) == ["python", "rust", "c"]
