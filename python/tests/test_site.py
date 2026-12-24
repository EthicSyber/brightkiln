"""The website (scripts/build_site.py): it builds from the docs, with this Python and nothing installed."""
import json
import os
import re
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


def test_the_site_builds(tmp_path):
    site = build_site.Site(str(tmp_path / "site"))
    site.build()
    assert (tmp_path / "site" / "index.html").exists() and site.pages
    for page in site.pages:
        text = (tmp_path / "site" / page.url / "index.html").read_text(encoding="utf-8")
        assert text.count("<h1") == 1 and "\0" not in text and "{{" not in re.sub(r"<pre.*?</pre>", "", text, flags=re.S), page.url
        assert len(re.findall(r'<a [^>]*data-language="(\w+)"', text)) == 3, page.url
    index = json.loads((tmp_path / "site" / "search.json").read_text(encoding="utf-8"))
    assert {address.split("#")[0] for _, _, address, _ in index} == {p.url for p in site.pages}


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


def test_links_that_lead_nowhere_stop_the_build(tmp_path):
    site = build_site.Site(str(tmp_path))
    page = site.pages[0]
    for target in ("missing.md", "tutorial.md#no-such-heading", "#no-such-heading"):
        with pytest.raises(build_site.SiteError):
            site.link(page, target)


def test_the_home_page_is_filled_in(tmp_path):
    site = build_site.Site(str(tmp_path))
    site.home()
    text = (tmp_path / "index.html").read_text(encoding="utf-8")
    assert "<h1>Raw material, Forged from the Kiln</h1>" in text and "{{" not in text
    assert all(site.counts().values()), site.counts()
    assert re.findall(r'data-program="(\w+)"', text) == ["python", "rust", "c"]
