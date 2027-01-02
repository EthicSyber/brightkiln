"""What `brightkiln.web` makes (0.38): elements, pages, CSS, templates, clean HTML, Markdown, sites with their callbacks, pictures.
How each of them works is tested in Rust; here it is that Python reaches all of it, that what goes wrong comes out as it should, and
that nothing leaks."""
import ctypes
import datetime
import gc
import re
import threading

import pytest
from brightkiln import _L, data, imaging, web

el, svg = web.el, web.svg


def html(x):
    return data.dumps_html(x)


@pytest.fixture(autouse=True)
def nothing_left():
    kinds = (web.Templates, web.Sanitizer, web.Markdown, web.Site, web.WebFiles, data.Document)
    gc.collect()
    before = [k.live_handles() for k in kinds] + [_L.bk_img_raster_live_handles()]
    yield
    gc.collect()
    assert [k.live_handles() for k in kinds] + [_L.bk_img_raster_live_handles()] == before


# ------------------------------------------------------------------ elements and pages

def test_elements():
    e = el("a", "Red & ", el("b", "blue"), 1, 2.5, None, True, [" <", (el("i"),)], {"data-X".lower(): 3, "class": "z"},
           href="c/\"", class_=["a", None, "b"], style={"color": "red", "top": "0"}, hidden=True, id=None, aria_label="L")
    assert isinstance(e, data.Element) and e.html_namespace == "html"
    assert html(e) == ('<a data-x="3" class="a b" href="c/&quot;" style="color: red; top: 0" hidden="" aria-label="L">'
                       'Red &amp; <b>blue</b>12.5 &lt;<i></i></a>')
    assert el("p", "a", "b", ["c"]).children == ["abc"]
    assert html(svg("svg", svg("circle", r=4, stroke_width=2), viewBox="0 0 9 9")) == \
        '<svg viewBox="0 0 9 9"><circle r="4" stroke-width="2"></circle></svg>'
    assert el("option", {"selected": False}, selected=True).attrs == {"selected": ""}
    assert html([el("p"), "x", data.Comment(" c ")]) == "<p></p>x<!-- c -->"


def test_trusted_html_is_read_in_its_place():
    assert html(el("tr", web.TrustedHtml("<td>1<td>2"))) == "<tr><td>1</td><td>2</td></tr>"
    assert html(el("div", web.TrustedHtml("<td>1"))) == "<div>1</div>"
    g = svg("g", web.TrustedHtml("<circle r=1 />"))
    assert g.children[0].html_namespace == "svg"
    assert web.TrustedHtml("a") == web.TrustedHtml("a") != web.TrustedHtml("b")
    with data.Document.parse_html_fragment("<b>x</b>y") as d:
        assert html(el("p", d, d.query("b"))) == "<p><b>x</b>y<b>x</b></p>"


def test_what_cannot_be_in_a_page():
    for bad in (b"x", object(), 1j):
        with pytest.raises(TypeError):
            html(el("p", bad))
    with pytest.raises(TypeError):
        el("p", id=b"x")
    with pytest.raises(TypeError):
        el(3)
    for bad in (el("a b"), el("p", {"a b": "1"})):
        with pytest.raises(data.DataError):
            html(bad)
    for name, inside in (("br", "x"), ("img", el("b")), ("script", "</script>"), ("script", "<!-- x"), ("style", "a</STYLE x"),
                         ("style", el("b")), ("iframe", "</iframe"), ("p", data.Comment("--><script>"))):
        with pytest.raises(data.DataError):
            el(name, inside)
    assert html(el("script", "a < ", "b")) == "<script>a < b</script>"
    with pytest.raises(data.DataError):
        el("p", style={"color": "red; top: 0"})
    deep = []
    for _ in range(200):
        deep = [deep]
    with pytest.raises(ValueError):
        el("p", deep)


def test_page():
    d = web.page("Clay & <fire>", el("h1", "Clay"), web.TrustedHtml("<p>x"), lang="de", description="Red", stylesheets="a.css",
                 css="p { content: '</style>' }", scripts=["a.js", "b.js"], head=[el("base", href="/"), data.Comment("h")])
    text = d.dumps("html")
    assert text.startswith('<!DOCTYPE html><html lang="de"><head><meta charset="utf-8"><meta name="viewport" '
                           'content="width=device-width, initial-scale=1"><title>Clay &amp; &lt;fire&gt;</title>'
                           '<meta name="description" content="Red"><link rel="stylesheet" href="a.css"><style>')
    assert text.endswith('<script src="a.js" defer=""></script><script src="b.js" defer=""></script><base href="/"><!--h--></head>'
                         '<body><h1>Clay</h1><p>x</p></body></html>')
    assert text.count("</style") == 1
    assert d.root.check_html() is None
    assert web.page("").dumps("html").endswith("<body></body></html>")


def test_changing_elements():
    d = data.Document.parse("<p class='a b' style='top: 0'>x", "html")
    p = d.query("p")
    p.add_class("b c")
    p.remove_class("a")
    assert p.attr("class") == "b c" and p.has_class("c") and not p.has_class("a")
    p.set_style("color", "red !important")
    assert (p.style("color"), p.style("top"), p.style("left")) == ("red !important", "0", None)
    assert p.remove_style("top") and not p.remove_style("top")
    assert p.attr("style") == "color: red !important"
    with pytest.raises(data.DataError):
        p.set_style("color", "red; top: 0")
    assert p.check_html() is None
    p.add(el("div"))
    assert p.check_html().startswith("p > div")
    with pytest.raises(Exception):
        d.root.add_class("x")


# ------------------------------------------------------------------ CSS

def test_css():
    inner = web.css_rule("&:hover", [("top", 0), ("top", "1px")])
    assert web.css_rule("p, a", {"color": "red"}, inner) == \
        "p, a {\n  color: red;\n  &:hover {\n    top: 0;\n    top: 1px;\n  }\n}\n"
    assert web.css_at("media", "(width < 40em)", None, web.css_rule("a", {"top": "0"})) == \
        "@media (width < 40em) {\n  a {\n    top: 0;\n  }\n}\n"
    assert web.css_at("import", '"a.css"') == '@import "a.css";\n'
    assert web.css_at("font-face", properties={"font-family": "A"}) == "@font-face {\n  font-family: A;\n}\n"
    assert "{" in web.css_at("layer", "a", None, "")
    sheet = web.parse_css(web.css_rule("a", {"top": 0}) * 2)
    assert len(sheet.root["rules"]) == 2 and len(sheet.root["errors"]) == 0
    for bad in (lambda: web.css_rule("a {} b", {}), lambda: web.css_rule("a", {"top": "0; left: 0"}), lambda: web.css_rule("a", None, "} b {"),
                lambda: web.css_at("media", "x {")):
        with pytest.raises(data.DataError):
            bad()
    assert "</style" not in web.css_style_text("a { content: '</style>' }")


# ------------------------------------------------------------------ templates

def test_templates(tmp_path):
    t = web.Templates()
    t.add("card", '<li bk-if="pot.fired">{{pot.name}}</li>')
    t.add("list", '<ul><bk-card bk-each="p in pots" pot="{{p}}"></bk-card></ul>')
    t.add("row", "<tr><td>{{x}}</td></tr>", "tbody")
    t.check()
    assert t.names == ["card", "list", "row"] and "card" in repr(t)
    pots = {"pots": [{"fired": True, "name": "<A>"}, {"fired": False, "name": "B"}]}
    assert t.render_html("list", pots) == "<ul><li>&lt;A&gt;</li></ul>"
    with data.Document(pots) as d, t.render("list", d) as page:
        assert page.query("li").text_content == "<A>"
        assert d.root["pots"][0]["name"].value == "<A>"
    with pytest.raises(data.DataError) as e:
        t.render("row", {})
    assert (e.value.line, e.value.column) != (0, 0)
    with pytest.raises(data.DataError) as e:
        t.add("bad", "<p>\n{{x")
    assert (e.value.line, e.value.column) == (1, 4)
    assert t.names == ["card", "list", "row"]
    (tmp_path / "one.html").write_text("<b>{{x}}</b>")
    t.load(tmp_path)
    assert t.render_html("one", {"x": 1}) == "<b>1</b>"
    with pytest.raises(OSError):
        t.load(tmp_path / "none")
    t.add("lost", "<bk-nowhere></bk-nowhere>")
    with pytest.raises(data.DataError):
        t.check()


def test_template_options():
    link = '<!--c--><a href="{{u}}">x</a>'
    t = web.Templates(schemes=["ftp"], comments=True)
    t.add("a", link)
    assert t.render_html("a", {"u": "ftp://x/"}) == '<!--c--><a href="ftp://x/">x</a>'
    with pytest.raises(data.DataError):
        t.render("a", {"u": "https://x/"})
    t = web.Templates(max_nodes=3)
    t.add("a", "<b></b><b></b><b></b><b></b>")
    with pytest.raises(data.DataError):
        t.render("a")
    with pytest.raises(TypeError):
        web.Templates(indent=2)


# ------------------------------------------------------------------ the sanitizer

def test_sanitizer():
    s = web.Sanitizer()
    assert s.clean('<p onclick="x()">Hi<script>x()</script></p>') == "<p>Hi</p>"
    clean, removed = s.clean_report("<p onclick=x>a<img src=b><!--c-->\n<a href='javascript:x'>b</a>")
    assert clean == "<p>a\n<a>b</a></p>"
    assert [(r.kind, r.element, r.attribute, r.line) for r in removed] == \
        [("attribute", "p", "onclick", 1), ("element", "img", "", 1), ("comment", "", "", 1), ("value", "a", "href", 2)]
    assert s.clean("<td>x", "tr") == "<td>x</td>"
    s.allow_element("img", "src", "alt")
    s.allow_styles("color")
    s.allow_scheme("tel")
    s.remove_scheme("http")
    s.link_rel("nofollow")
    s.remove_element("b", keep_inside=True)
    s.remove_element("i")
    s.allow_attributes("id")
    s.remove_attributes("title")
    assert s.allows("img") and not s.allows("i")
    assert s.clean('<b id=1 title=2>B</b><i>I</i><a id=q title=t style="color:red;top:0" href=tel:1>t</a><img src=/a onerror=x>') == \
        'B<a id="q" style="color:red" href="tel:1" rel="nofollow">t</a><img src="/a">'.replace("color:red", "color: red")
    for bad in (lambda: s.allow_element("script"), lambda: s.allow_attributes("onclick"), lambda: s.allow_scheme("javascript")):
        with pytest.raises(data.DataError):
            bad()
    assert not s.allows("script")
    d = web.page("t", web.TrustedHtml("<script>x</script><p>y"))
    s.clean_node(d.query("body"))
    assert d.query("body").inner_html == "<p>y</p>"


def test_sanitizer_with_nothing():
    s = web.Sanitizer.nothing(keep_text=True)
    s.allow_element("b")
    assert s.clean("<p>a <b>b</b></p>") == "a <b>b</b>"


def test_sanitizer_options():
    text = "<!--c--><p data-a=1>x</p><font>f</font><a href=/a>a</a>"
    assert web.Sanitizer().clean(text) == '<p>x</p><a href="/a">a</a>'
    assert web.Sanitizer(relative=False, comments=True, data_attributes=True, keep_text=True).clean(text) == \
        '<!--c--><p data-a="1">x</p>f<a>a</a>'
    with pytest.raises(data.DataError):
        web.Sanitizer(max_input=3).clean("<p>x</p>")


# ------------------------------------------------------------------ Markdown

def test_markdown():
    assert web.Markdown().to_html("# Clay\n\nRed, *wet*") == "<h1>Clay</h1>\n<p>Red, <em>wet</em></p>\n"
    text = "# A b\n~~x~~ https://a.org/\n- [x] y\n\na|b\n-|-\n1|2\n"
    full = web.Markdown(heading_ids=True).to_html(text)
    for part in ('<h1 id="a-b">', "<del>", '<a href="https://a.org/">', "checkbox", "<table>"):
        assert part in full
    plain = web.Markdown.commonmark().to_html(text)
    for part in ("id=", "<del>", "<a ", "checkbox", "<table>"):
        assert part not in plain
    assert "<table>" in web.Markdown.commonmark(tables=True).to_html(text)
    with web.Markdown().to_document("a *b*") as d:
        assert d.query("em").text_content == "b"
    s = web.Sanitizer()
    m = web.Markdown(sanitizer=s)
    s.allow_element("img")
    assert m.to_html("a<img><script>x</script>") == "<p>a</p>\n"
    with pytest.raises(data.DataError):
        web.Markdown(max_input=3).to_html("long text")
    with pytest.raises(TypeError):
        web.Markdown(sanitizer=3)


def test_formulas():
    m = web.Markdown(formulas=True)
    assert m.to_html("$x$ for $5") == "<p><math><mi>x</mi></math> for $5</p>\n"
    assert web.Markdown().to_html("$x$") == "<p>$x$</p>\n"
    assert 'title="the command \\oops is not known here"' in m.to_html(r"$\oops$")
    clean = web.Markdown(formulas=True, sanitizer=web.Sanitizer()).to_html(r"$$\binom nk$$ <script>x</script>")
    assert 'linethickness="0"' in clean and "script" not in clean
    f = web.formula(r"\frac{a}{2}")
    assert f.html == "<math><mfrac><mi>a</mi><mn>2</mn></mfrac></math>"
    assert web.formula("x", display=True) == web.TrustedHtml('<math display="block"><mi>x</mi></math>')
    assert data.dumps_html(el("p", "so ", f)) == f"<p>so {f.html}</p>"
    assert web.formula("") == web.TrustedHtml("<math></math>") and web.formula("+" * 10_000).html.count("+") == 10_000
    with pytest.raises(data.DataError) as e:
        web.formula("a\n b + {")
    assert (e.value.line, e.value.column) == (2, 6) and "never closed" in str(e.value)
    with pytest.raises(TypeError):
        web.formula(3)


def test_code_blocks():
    def make(info, code):
        if info == "raise":
            raise KeyError(code)
        if info == "wrong":
            return object()
        if info == "table":
            return el("table"), " & ", web.TrustedHtml("<hr>")
        if info.startswith("c"):
            return el("pre", web.Markdown().to_html("*in*"), code, class_=info)

    m = web.Markdown(code_blocks=make)
    assert m.to_html("```c é\nx<y\n```") == '<pre class="c é">&lt;p&gt;&lt;em&gt;in&lt;/em&gt;&lt;/p&gt;\nx&lt;y\n</pre>\n'
    assert m.to_html("```table\n```") == "<table></table> &amp; <hr>\n"
    assert m.to_html("```\nx\n```") == "<pre><code>x\n</code></pre>\n"
    with pytest.raises(KeyError, match="boom"):
        m.to_html("```raise\nboom\n```")
    with pytest.raises(TypeError):
        m.to_document("```wrong\n```")
    assert m.to_html("fine") == "<p>fine</p>\n"
    big = "x" * 100_000
    assert m.to_html(f"```c\n{big}\n```").count("x") == 100_000


# ------------------------------------------------------------------ sites

def small_site(**options):
    site = web.Site("https://example.com/kiln/", "The Kiln", **options)
    home = web.Markdown().to_document("# Welcome\n\nSee [clay](clay.md#red) and [top](site:).")
    site.add("", home, source="docs/home.md")
    home.close()
    site.add("clay/", [el("h2", "Red"), "wet & cold"], "Clay", source="docs/clay.md", menu_title="C",
             changed=datetime.date(2026, 12, 30), data={"n": 1})
    return site


def test_site(tmp_path):
    site = small_site(lang="de")
    site.add_file("a.css", "p { top: 0 }")
    site.add_file("b.bin", bytearray(b"\0\1"))
    site.stylesheet("a.css")
    site.add_head(el("meta", name="x", content="y"), data.Comment("h"))
    report = site.check()
    assert report.problems == [] and report.outside == [] and report.links > 4
    home = site.page_html("")
    assert '<html lang="de">' in home and 'href="clay/#red"' in home and '<meta name="x" content="y"><!--h--></head>' in home
    assert 'href="../a.css"' in site.page_html("clay/")
    built = site.build(tmp_path / "out")
    assert (built.pages, built.files, built.written, built.removed) == (2, 6, 6, 0)
    assert (tmp_path / "out/index.html").read_text("utf-8") == home
    assert (tmp_path / "out/b.bin").read_bytes() == b"\0\1"
    assert "2026-12-30" in (tmp_path / "out/sitemap.xml").read_text()
    index = data.load(tmp_path / "out/search.json")
    assert ["Clay", "Red", "clay/#red", "wet & cold"] in index
    assert site.build(str(tmp_path / "out")).written == 0
    (tmp_path / "other").mkdir()
    (tmp_path / "other/file").write_text("x")
    with pytest.raises((data.DataError, OSError)):
        site.build(tmp_path / "other")


def test_site_problems(tmp_path):
    site = small_site()
    site.add("x/", web.TrustedHtml("<a href=nope/>x</a><a href=//b.org/>b</a><a href=/shop/a>s</a>"), "X", in_menu=False, in_search=False)
    report = site.check()
    assert report.problems == [web.Problem("/x/", "nope/", "not-there", "there is no such page or file"),
                               web.Problem("/x/", "/shop/a", "leaves-site", "it leads out of the site")]
    assert str(report.problems[0]) == "/x/: nope/ (there is no such page or file)"
    assert report.outside == [web.OutsideLink("/x/", "//b.org/")] or report.outside[0].place == "/x/"
    with pytest.raises(data.DataError, match="nope/"):
        site.build(tmp_path / "out")
    assert not (tmp_path / "out").exists()
    site.allow("/shop/")
    assert len(site.check().problems) == 1
    for bad in (lambda: site.add("../x", "a", "T"), lambda: site.add("y/", "no heading"), lambda: site.add("y/", "a", "T", changed="soon"),
                lambda: site.page_html("none/"), lambda: web.Site("ftp://x/", "X"), lambda: web.Site("https://x/y", "X")):
        with pytest.raises(data.DataError):
            bad()


def test_site_files_from_disk(tmp_path):
    (tmp_path / "in/deep").mkdir(parents=True)
    (tmp_path / "in/deep/a.txt").write_text("A")
    (tmp_path / "in/.hidden").write_text("H")
    (tmp_path / "b.txt").write_text("B")
    site = web.Site("https://example.com/", "K", folder=tmp_path, search_index=None, sitemap=None)
    site.copy("b.txt", "files/b.txt")
    site.copy_folder("in", "in/")
    site.add("", web.TrustedHtml("<a href=../b.txt>b</a><a href=site:in/deep/a.txt>a</a>"), "Home", source="docs/x.md", under=None)
    assert site.build(tmp_path / "out").files == 3
    assert (tmp_path / "out/in/deep/a.txt").read_text() == "A"
    for bad in (lambda: site.copy("none", "x"), lambda: site.copy_folder("none")):
        with pytest.raises(OSError):
            bad()


def test_site_menu(tmp_path):
    site = web.Site("https://example.com/", "K")
    for address, more in (("", {}), ("a/", {"starts_part": True}), ("a/b/", {}), ("c/", {"under": "a/"}), ("a/d/", {"under": None}),
                          ("404.html", {}), ("e/", {"in_menu": False})):
        site.add(address, "x", address or "home", **more)
    seen = {}
    site.layout(lambda v: seen.__setitem__(v["page"]["address"], v))
    assert site.check().problems == []
    menu = seen["a/"]["menu"]
    assert [m["title"] for m in menu] == ["home", "a/", "a/d/"]
    assert [m["title"] for m in menu[1]["inside"]] == ["a/b/", "c/"] and menu[1]["here"]
    assert seen["a/b/"]["trail"][0]["title"] == "a/" and seen["a/b/"]["next"] == {**seen["a/b/"]["next"], "title": "c/", "link": "../../c/"}
    assert seen[""]["previous"] is None
    assert html(web.menu_list(menu)) == ('<ul><li><a href="../">home</a></li><li><a href="./" aria-current="page">a/</a><ul><li><a href="b/">a/b/</a>'
                                         '</li><li><a href="../c/">c/</a></li></ul></li><li><a href="d/">a/d/</a></li></ul>')


def test_layout():
    site = small_site()

    @site.layout
    def lay_out(v):
        if v["page"]["address"] == "clay/":
            assert v["page"]["data"] == {"n": 1} and v["site"]["name"] == "The Kiln"
            assert v["headings"] == [{"id": "red", "level": 2, "text": "Red", "link": "#red"}]
            return None
        return web.page(v["page"]["title"], web.menu_list(v["menu"]), el("main", v["body"]))

    assert '<main><h1 id="welcome">Welcome</h1>' in site.page_html("")
    assert "<article>" in site.page_html("clay/")
    assert callable(lay_out)
    site.layout(None)
    assert "<article>" in site.page_html("")

    def wrong(v):
        raise ZeroDivisionError("no")

    site.layout(wrong)
    for call in (site.check, lambda: site.page_html(""), lambda: site.build("never-made")):
        with pytest.raises(ZeroDivisionError):
            call()
    site.layout(lambda v: el("p", "no page"))
    site.add_head(el("meta"))
    with pytest.raises(data.DataError, match="head"):
        site.check()


def test_layout_can_use_the_site():
    """No lock is held while a callback runs; what it changes counts from the next call on."""
    site = small_site()

    def lay_out(v):
        if v["page"]["address"] == "":
            site.layout(None)
            site.add("new/", "x", "New")
        return web.page("T", v["body"])

    site.layout(lay_out)
    gc.collect()
    assert "<title>T</title>" in site.page_html("")
    assert "<article>" in site.page_html("new/")


def test_a_callback_that_uses_its_site_goes_with_it():
    site = small_site()
    site.layout(lambda v: web.page(site.page_html.__name__, v["body"]))
    site.elsewhere(lambda file, place: repr(site))
    site.layout(lambda v: web.page(repr(site), v["body"]))
    assert site.check().problems == []
    m = [None]
    m[0] = web.Markdown(code_blocks=lambda info, code: repr(m))
    m[0].to_html("```\n```")  # (the fixture sees that all of it is gone)


def test_templates_as_layout():
    site = small_site()
    t = web.Templates()
    t.add("page", '<!DOCTYPE html><html><head><title>{{page.title}}</title></head><body><a bk-each="p in menu" href="{{p.link}}">'
                  '{{p.title}}</a><main bk-html="body"></main></body></html>')
    site.templates(t, "page")
    del t
    assert "<title>Clay</title>" in site.page_html("clay/") and '<a href="./">C</a><main><h2 id="red">' in site.page_html("clay/")
    with pytest.raises(TypeError):
        site.templates(None, "page")


def test_elsewhere():
    site = small_site()
    site.add("src/", web.TrustedHtml("<a href=../src/é.rs#L3>r</a>"), "S", source="docs/s.md")
    assert [p.kind for p in site.check().problems] == ["no-source"]
    asked = []
    long = "https://git.example/" + "x" * 5000

    @site.elsewhere
    def find(file, place):
        asked.append((file, place))
        return long

    assert site.check().outside == [web.OutsideLink("/src/", long)]
    assert set(asked) == {("src/é.rs", "L3")}
    site.elsewhere(lambda file, place: None)
    assert len(site.check().problems) == 1
    site.elsewhere(lambda file, place: 1 / 0)
    with pytest.raises(ZeroDivisionError):
        site.check()
    site.elsewhere(None)
    assert len(site.check().problems) == 1


def test_threads():
    """Each thread's errors are its own."""
    site = small_site()
    site.layout(lambda v: {}[threading.get_ident()] if threading.current_thread().name == "bad" else web.page("T", v["body"]))
    wrong = []

    def work():
        for _ in range(20):
            try:
                ok = "<title>T</title>" in site.page_html("")
            except KeyError as e:
                ok = e.args == (threading.get_ident(),) and threading.current_thread().name == "bad"
            if not ok:
                wrong.append(threading.current_thread().name)

    threads = [threading.Thread(target=work, name=n) for n in ("a", "bad", "c")]
    [t.start() for t in threads]
    [t.join() for t in threads]
    assert not wrong


# ------------------------------------------------------------------ pictures

def test_pictures(tmp_path):
    r = imaging.Raster.new(640, 600, imaging.RGBA8)
    made = web.make_picture(r, "images/a pot", "A \"pot\"", widths=[100, 200, 5000], sizes="50vw", lazy=False)
    assert {f.address.rsplit(".")[0] for f in made.files} == {"images/a pot-100", "images/a pot-200", "images/a pot-640"}
    e = html(made.element())
    assert 'src="site:images/a%20pot-' in e and 'alt="A &quot;pot&quot;"' in e and 'sizes="50vw"' in e and "lazy" not in e
    assert "../images/" in html(made.element("../"))
    for f in made.files:
        assert imaging.decode(f.data).raster.width == int(re.search(r"-(\d+)\.", f.address)[1])
    path = tmp_path / "a.png"
    path.write_bytes(made.files[-1].data if made.files[-1].address.endswith("png") else imaging.encode(r, "png"))
    assert web.open_picture(path).height == 600
    with pytest.raises(imaging.ImagingError):
        web.open_picture(tmp_path / "none.png")
    with pytest.raises(imaging.ImagingError):
        web.make_picture(r, "x", quality=0)
    with pytest.raises(TypeError):
        web.make_picture("x.png", "x")
    with pytest.raises(ValueError):
        made.sprite("a")
    with pytest.raises(TypeError):
        web.WebFiles()


def test_sprites_and_icons():
    small = imaging.Raster.new(16, 8, imaging.RGBA8)
    s = web.make_sprites("images/icons", {"save": small, "open": small}, png=True)
    assert [f.address for f in s.files] == ["images/icons.png", "images/icons.css"]
    assert set(s.sprites) == {"save", "open"} and s.sprites["open"][2:] == (16, 8)
    assert html(s.sprite("open", "Open")) == '<span class="icons icons-open" role="img" aria-label="Open"></span>'
    with pytest.raises(ValueError):
        s.sprite("none")
    with pytest.raises(imaging.ImagingError):
        web.make_sprites("i", {"a b": small})
    big = imaging.Raster.new(512, 512, imaging.RGBA8)
    icons = web.make_icons(big, "The Kiln", short_name="Kiln", display="standalone", svg="<svg xmlns='http://www.w3.org/2000/svg'/>",
                           background=(1, 2, 3), theme=(255, 0, 0))
    files = {f.address: f.data for f in icons.files}
    manifest = data.loads_json(files["site.webmanifest"])
    assert (manifest["short_name"], manifest["display"], manifest["background_color"]) == ("Kiln", "standalone", "#010203")
    assert "icon.svg" in files and any(e.attrs.get("content") == "#ff0000" for e in icons.links("/"))
    site = small_site()
    site.add_files(icons)
    site.add_files(s)
    assert site.check().problems == []
    assert 'href="../favicon.ico"' in site.page_html("clay/")
    for bad in ({"background": "red"}, {"theme": (1, 2, 300)}):
        with pytest.raises(ValueError):
            web.make_icons(big, "K", **bad)
    with pytest.raises(imaging.ImagingError):
        web.make_icons(small, "K")
    with pytest.raises(TypeError):
        site.add_files([])


# ------------------------------------------------------------------ all calls

def test_nothing_at_all():
    """Every C call of these with only nulls and zeros gives an error or does nothing."""
    from brightkiln import _web_make
    assert len(_web_make._CALLS) > 65
    for n in _web_make._CALLS:
        f = getattr(_L, n)
        code = f(*(0 if a in (ctypes.c_size_t, ctypes.c_uint32, ctypes.c_int32) else None for a in f.argtypes))
        assert code <= 0, n
        assert code < 0 or n.endswith("_free"), n
