"""`web.Cascade`, `web.Media`, `web.Styles` and `web.ComputedStyle` (0.38). What they say is tested in Rust, against Chrome; here it is that
Python reaches all of it, that what goes wrong comes out as it should, and that nothing leaks."""
import gc

import pytest
from brightkiln import _L, data, text, web

PAGE = """<!doctype html><title>x</title><style>
:root { --clay: rgb(200 80 40); --gap: calc(1em + 2px) }
@layer base { .pot { color: blue; margin: 0 5% } }
p { color: var(--clay); padding: var(--gap); opacity: .5 }
</style><h1>Kiln</h1><p class=pot id=a style="line-height: 1.5; width: calc(50% - 10px)">See  <a href=/guide><b>the guide</b></a>
<span hidden>no</span></p><template><i>t</i></template>"""


@pytest.fixture(autouse=True)
def nothing_left():
    def count():
        gc.collect()
        return [web.Cascade.live_handles(), web.Styles.live_handles(), data.Document.live_handles(), _L.bk_rich_text_live_handles()]

    before = count()
    yield
    assert count() == before


def html(t):
    return data.Document.parse(t, "html")


def styles_of(page, media=None, **more):
    c = web.Cascade(media)
    c.add_page(page, **more)
    return c.styles(page)


def test_values():
    page = html(PAGE)
    styles = styles_of(page)
    a = page.query("#a")
    s = styles[a]
    assert s["color"] == "rgb(200, 80, 40)" and s["COLOR"] == s["color"] and s.color() == pytest.approx((200 / 255, 80 / 255, 40 / 255, 1))
    assert s["--gap"] == "calc(1em + 2px)" and s.px("padding-top") == 18 and s["padding"] == "18px"
    assert s["margin-inline-start"] == "5%" and s.px("margin-left") is None and s.px("margin-left", 200) == 10
    assert s["width"] == "calc(50% - 10px)" and s.px("width", 100) == 40 and s.px("height") is None
    assert s.number("opacity") == 0.5 and s.number("line-height") == 1.5 and s["line-height"] == "24px" and s.number("color") is None
    assert s.color("border-top-color") == s.color() and s.color("width") is None
    assert s.get("cursor") is None and s.get("--no", 5) == 5 and "color" in s and "colour" not in s
    with pytest.raises(KeyError):
        s["background"]
    everything = dict(s)
    assert len(everything) == len(s) == len(list(s)) > 100 and everything["display"] == "block" and everything["--gap"] == s["--gap"]
    assert dict(s.items()) == everything and list(s.values()) == list(everything.values())
    assert s.custom_properties() == {"--clay": "rgb(200 80 40)", "--gap": "calc(1em + 2px)"}
    assert s == styles.get(a) and s != styles[page.query("h1")] and "Node" in repr(s)


def test_which_nodes_have_styles():
    page, other = html(PAGE), html(PAGE)
    styles = styles_of(page)
    assert len(styles) == len(page.query_all("*"))
    assert page.query("p") in styles and other.query("p") not in styles
    assert styles.get(page.root) is None
    with pytest.raises(KeyError):
        styles[other.query("p")]
    assert styles.get(other.query("p")) is None and styles.document is page
    with pytest.raises(TypeError):
        styles["p"]
    with pytest.raises(TypeError):
        iter(styles)
    with pytest.raises(TypeError):
        web.Styles()


def test_declarations():
    page = html(PAGE)
    all = styles_of(page)[page.query("#a")].declarations("color")
    assert all[0] == web.AppliedDeclaration("color", "var(--clay)", False, "p", (0, 0, 1), "author", None, 0, 4, 5, all[0].offset)
    assert (all[1].value, all[1].layer, all[1].selector, all[1].specificity) == ("blue", "base", ".pot", (0, 1, 0))
    own = styles_of(page)[page.query("#a")].declarations("line-height")[0]
    assert own.selector is None and own.sheet is None and own.origin == "author" and own.line == 1
    assert styles_of(page)[page.query("h1")].declarations("display")[0].origin == "browser"


def test_media():
    m = web.Media(390, 844.5, scale=3, hover="none", prefers_color_scheme="dark")
    assert m.matches("(width < 600px) and (prefers-color-scheme: dark) and (min-resolution: 2dppx)")
    assert not m.matches("print, (hover)") and not m.matches("(width >")
    assert (m.width, m.height, m.scale, m.print) == (390, 844.5, 3, False)
    assert m.features == {"hover": "none", "prefers-color-scheme": "dark"}
    assert eval(repr(m)) == m and m != web.Media()
    assert web.Media(print=True).matches("print") and web.Media().matches("(width: 1280px) and (height: 720px)")
    for wrong in ({"hover": "yes"}, {"shape": "round"}, {"width": -1}, {"scale": float("nan")}, {"height": float("inf")}):
        with pytest.raises(ValueError):
            web.Media(**wrong)
    with pytest.raises(TypeError):
        web.Media("wide")
    with pytest.raises(TypeError):
        web.Media(print=1)
    page = html("<style>@media print { p { color: red } }</style><p>")
    assert styles_of(page, web.Media(print=True))[page.query("p")]["color"] == "rgb(255, 0, 0)"
    assert styles_of(page)[page.query("p")]["color"] == "rgb(0, 0, 0)"


def test_origins_and_bare():
    page = html("<p bgcolor=red><table bgcolor=red>")
    c = web.Cascade(browser=False)
    c.add("p { color: red; top: 1px !important }")
    c.add("p { color: blue; top: 2px !important }", origin="user")
    c.add("p { left: 3px }", media="print")
    c.add(b'@charset "latin1"; p { --a: "\xe9" }')
    c.add('@charset "latin1"; p { --b: "é" }')
    s = c.styles(page)[page.query("p")]
    assert (s["color"], s["top"], s["left"], s["display"]) == ("rgb(255, 0, 0)", "2px", "auto", "inline")
    assert (s["--a"], s["--b"]) == ('"é"', '"é"')
    assert c.styles(page)[page.query("table")]["background-color"] == "rgba(0, 0, 0, 0)"
    with pytest.raises(ValueError):
        c.add("p {}", origin="page")
    with pytest.raises(TypeError):
        c.add(5)
    with pytest.raises(TypeError):
        web.Cascade("screen")
    xml = data.Document.parse("<r><p/></r>", "xml")
    assert c.styles(xml)[xml.query("p")]["top"] == "2px"


def test_files():
    page = html("<link rel=stylesheet href=look/a.css><link rel=stylesheet href=no.css><p>")
    files = {"https://x.org/look/a.css": "@import 'b.css'; p { top: 1px }", "https://x.org/look/b.css": b"p { top: 2px; left: 2px }"}
    asked = []

    def find(address):
        asked.append(address)
        return files.get(address)

    s = styles_of(page, address="https://x.org/i.html", files=find)[page.query("p")]
    assert (s["top"], s["left"]) == ("1px", "2px")
    assert asked == ["https://x.org/look/a.css", "https://x.org/look/b.css", "https://x.org/no.css"]
    assert styles_of(page, address="https://x.org/i.html", files=files)[page.query("p")]["left"] == "2px"

    c = web.Cascade()
    c.add("@import 'b.css' layer(l);", address="css/a.css", files={"css/b.css": "p { top: 5px }"})

    def broken(address):
        raise LookupError(address)

    with pytest.raises(LookupError, match="css/b.css"):
        c.add("@import 'b.css'; p { top: 9px }", address="css/a.css", files=broken)
    with pytest.raises(TypeError):
        c.add("@import 'b.css';", files=lambda a: 7)
    with pytest.raises(TypeError):
        c.add("p {}", files=7)
    with pytest.raises(ValueError, match="changed while"):
        c.add("@import 'b.css';", files=lambda a: c.add("p { top: 6px }"))
    assert c.styles(page)[page.query("p")]["top"] == "6px"


def test_text():
    page = html(PAGE)
    styles = styles_of(page)
    st = styles[page.query("h1")].text_style()
    assert isinstance(st, text.Style) and st.size_px == 32 and st.weight == 700
    whole = styles.rich_text()
    assert whole.text.text == "Kiln\n\nSee the guide"
    [link] = whole.links
    assert link.href == "/guide" and link.node == page.query("a")
    [span] = [s for s in whole.text.spans if s.tag]
    assert whole.text.text[span.start:span.end] == "the guide" and whole.link(span.tag) is link
    assert whole.link(0) is None and whole.link(2) is None
    one = styles.rich_text(page.query("b"))
    assert one.text.text == "the guide" and one.links == []
    with pytest.raises(ValueError):
        styles.rich_text(html(PAGE).query("b"))


def test_a_changed_page_needs_new_styles():
    page = html(PAGE)
    styles = styles_of(page)
    page.query("h1").remove()
    assert styles.rich_text().text.text == "See the guide"
    assert styles[page.query("p")]["display"] == "block"
