"""brightkiln.web, and HTML in brightkiln.data: the web's own test suites through Python, options, errors, and nothing left alive."""
import gc
import gzip
import ipaddress
import json
import os

import pytest

import brightkiln as bk
from brightkiln import _L, data, web

HERE = os.path.dirname(os.path.abspath(__file__))
SUITES = os.path.join(HERE, "..", "..", "tests", "assets", "web")


def suite(name):
    with gzip.open(os.path.join(SUITES, name + ".json.gz"), "rt", encoding="utf-8", newline="") as f:
        return json.load(f)


@pytest.fixture(autouse=True)
def nothing_left_alive():
    counts = [getattr(_L, f"bk_{n}_live_handles") for n in ("data_doc", "encoding_stream", "css_selector", "url")]
    gc.collect()
    before = [c() for c in counts]
    yield
    gc.collect()
    assert [c() for c in counts] == before


# ------------------------------------------------------------------ HTML

SPACES = {"http://www.w3.org/2000/svg": "svg ", "http://www.w3.org/1998/Math/MathML": "math ",
          "http://www.w3.org/1999/xlink": "xlink ", "http://www.w3.org/XML/1998/namespace": "xml ",
          "http://www.w3.org/2000/xmlns/": "xmlns "}


def dump(nodes):
    """The tree as web-platform-tests write it, but for a DOCTYPE's identifiers."""
    out, work = [], [(n, 0) for n in reversed(list(nodes))]
    while work:
        n, depth = work.pop()
        pad = "| " + "  " * depth
        if n.kind == "element":
            out.append(f"{pad}<{SPACES.get(n.namespace, '')}{n.name}>")
            attrs = []
            for name, value in n.attrs.items():
                space = SPACES.get(n.attr_namespace(name), "")
                attrs.append(f'{pad}  {space}{name.split(":")[-1] if space else name}="{value}"')
            out += sorted(attrs, key=lambda a: a.encode("utf-16-be"))
            template = n.name == "template" and n.html_namespace == "html"
            if template:
                out.append(pad + "  content")
            work += [(c, depth + 1 + template) for c in reversed(list(n))]
        elif n.kind == "string":
            out.append(f'{pad}"{n.value}"')
        elif n.kind == "comment":
            out.append(f"{pad}<!-- {n.value.text} -->")
        elif n.kind == "instruction":
            out.append(f"{pad}<?{n.name} {n.value.data}?>")
        else:
            out.append(f"{pad}<!DOCTYPE {n.value.text.split(' ')[0]}>")
    return "\n".join(out)


def test_trees_are_the_suites():
    count = 0
    for file, cases in suite("html_trees").items():
        for text, _, context, only, tree in cases:
            if "<selectedcontent></button><option>" in text or "<!DOCTYPE" in tree and "\"" in tree.split("\n", 1)[0]:
                continue  # (a browser's own doing; and identifiers, which Rust's test takes apart)
            for scripting in (False, True):
                if only and (only == "on") != scripting:
                    continue
                if context:
                    doc = data.Document.parse_html_fragment(text, context, scripting=scripting)
                else:
                    doc = data.Document.parse(text, "html", scripting=scripting)
                assert dump(doc.root) == tree, (file, text, context)
                count += 1
                doc.close()
    assert count > 2500


def test_a_page_to_and_from_plain_objects():
    text = '<!DOCTYPE html><title>é</title><p class="a">x &amp; y<br><svg viewBox="0"><g></g></svg><!--c-->'
    page = data.loads_html(text)
    doctype, html = page
    assert type(doctype) is data.Doctype and html.name == "html" and html.html_namespace == "html"
    p = html.children[1].children[0]
    assert (p.name, p.attrs, p.children[0]) == ("p", {"class": "a"}, "x & y")
    svg = p.children[2]
    assert (svg.html_namespace, svg.children[0].html_namespace) == ("svg", "svg")
    assert "html_namespace='svg'" in repr(svg)
    written = data.dumps_html(page)
    assert written == ('<!DOCTYPE html><html><head><title>é</title></head><body><p class="a">x &amp; y<br>'
                       '<svg viewBox="0"><g></g></svg><!--c--></p></body></html>')
    assert data.loads_html(written) == page
    assert data.loads_binary(data.dumps_binary(page)) == page
    with data.Document(page) as doc:
        assert doc.to_python() == page and doc.query("g").html_namespace == "svg"
    assert data.dumps_html(page, ascii_only=True).isascii()
    assert data.dumps_html([data.Element("p", {}, ["x"], "html")]) == "<p>x</p>"
    assert data.Element("p", {}, [], "html") != data.Element("p")
    with pytest.raises(ValueError, match="html_namespace"):
        data.Element("p", html_namespace="xml")


def test_pages_in_files_and_encodings(tmp_path):
    path = tmp_path / "page.HTML"
    path.write_bytes("<meta charset=shift_jis><p>日本".encode("shift_jis"))
    with data.Document.load(path) as doc:
        assert doc.query("p").text == "日本"
        doc.save(tmp_path / "out.htm")
    # What is written is UTF-8, with a mark that wins over the page's own word for it.
    assert (tmp_path / "out.htm").read_bytes().startswith(b"\xef\xbb\xbf<html>")
    assert data.load(tmp_path / "out.htm")[0].children[1].children == [data.Element("p", {}, ["日本"], "html")]
    assert data.Document.parse(b"<p>\xe9", "html", fallback="latin1").query("p").text == "é"
    assert data.Document.parse(b"<p>\xc3\xa9", "html", encoding="utf8").query("p").text == "é"
    assert data.Document.parse("<meta charset=latin1><p>é", "html").query("p").text == "é"
    data.save([data.Element("p", {}, ["é"], "html")], path)
    assert path.read_text("utf-8-sig") == "<p>é</p>"
    with pytest.raises(OSError):
        data.Document.load(tmp_path / "none.html")


def test_what_a_report_says():
    doc, report = data.Document.parse_html_report(b"<!DOCTYPE html>\n<p a=1 a=2>\xff</b>", encoding="utf-8")
    assert doc.html_quirks == "no" and doc.query("p").attr("a") == "1"
    assert (report.encoding, report.decode_errors) == ("UTF-8", 1)
    first = report.errors[0]
    assert (first.code, first.pos.line) == ("duplicate-attribute", 2)
    assert len(report.errors) > 1
    assert len(data.Document.parse_html_report("<p></b></b></b>", max_errors=2)[1].errors) == 2
    assert data.Document.parse_html_report("<p>", max_errors=0)[1] == data.HtmlReport("UTF-8", [], 0)
    assert data.Document.parse("<p>", "html").html_quirks == "full"
    control = bk.Control()
    control.cancel()
    with pytest.raises(bk.Cancelled):
        data.Document.parse_html_report("<p>", control)


def test_a_page_as_events():
    page = b'<!DOCTYPE html><p id=a>x &amp; y<br/></p><!--c--><a b=1 b=2>'
    with data.Reader("html", max_errors=5) as r:
        assert r.html_report() == data.HtmlReport(None, [], 0)
    with data.Reader("html", page, max_errors=5, chunk_size=3) as r:
        got = [(e.kind, e.value, e.name, e.attrs) for e in r]
        assert [e.code for e in r.html_report().errors] == ["duplicate-attribute"]
    assert got == [("doctype", "html", None, None), ("start_element", None, "p", [("id", "a")]),
                   ("string", "x & y", None, None), ("start_element", True, "br", []), ("end_element", None, "p", None),
                   ("comment", "c", None, None), ("start_element", None, "a", [("b", "1")])]
    binary = data.Document.parse("<p>x<svg/>", "html").dumps("binary")
    with data.Reader("binary", binary) as r:
        events = list(r)
    assert [e.value for e in events if e.kind == "start_element"] == ["html", "html", "html", "html", "svg"]
    w = data.Writer("binary")
    for e in events:
        w.write(e)
    assert w.finish() == binary
    with pytest.raises(ValueError, match="document"):
        data.Writer("html")


def test_inner_html_and_nodes():
    doc = data.Document.parse("<ul><li>a<li>b</ul>", "html")
    ul = doc.query("ul")
    assert ul.inner_html == "<li>a</li><li>b</li>"
    ul.inner_html = "<li>c<td>d"
    assert ul.inner_html == "<li>cd</li>"
    with pytest.raises(data.DataError):
        ul.set_inner_html("<b><b><b>", max_nodes=2)
    assert ul.inner_html == "<li>cd</li>"
    ul.inner_html = "<li>1<b>2<!--no--></b></li><template>3</template>4"
    assert (ul.text_content, ul.text, ul.query("template").text_content) == ("124", "4", "3")
    assert doc.root.text_content == "124" and data.Document([1, "a", {"k": "b"}]).root.text_content == "ab"
    ul.inner_html = "<li>cd"
    table = data.Document.parse_html_fragment("<td>x", "tr")
    assert table.root.query("td").text == "x"
    assert data.Document.parse_html_fragment("<g/>", "svg svg").query("g").html_namespace == "svg"
    other = data.Document(None)
    other.root.set([])
    other.root.add_copy(doc.query("li"))
    assert other.query("li").html_namespace == "html"
    assert doc.query("li")[0].html_namespace is None


# ------------------------------------------------------------------ encodings

def test_encodings():
    names = web.encodings()
    assert len(names) == 40 and names[0] == "UTF-8" and len(set(names)) == 40
    for name in names:
        assert web.encoding_name(name) == name
        assert {web.encoding_name(label) for label in web.encoding_labels(name)} == {name}
    assert web.encoding_name(" Latin1 ") == "windows-1252" and web.encoding_name("utf-7") is None
    assert web.encoding_output("utf-16le") == "UTF-8" and web.encoding_output("gbk") == "GBK"
    assert web.encoding_from_bom(b"\xff\xfea") == ("UTF-16LE", 2) and web.encoding_from_bom(b"a") is None
    assert web.encoding_from_html(b"<meta charset=koi8-r>") == "KOI8-R" and web.encoding_from_html(b"") is None
    assert web.decode(b"\x93\xfa\x96{\xff", "sjis") == ("日本\ufffd", "Shift_JIS", 1)
    assert web.decode(b"\xef\xbb\xbfa", "latin1") == ("a", "UTF-8", 0)
    assert web.decode(b"\xef\xbb\xbfa", "utf-8", strict=True).text == "\ufeffa"
    assert web.encode("日☃", "shift_jis") == (b"\x93\xfa&#9731;", "Shift_JIS", 1)
    assert web.encode("é", "utf-16be") == ("é".encode(), "UTF-8", 0)
    with pytest.raises(data.DataError) as e:
        web.decode(b"ab\xff", strict=True)
    assert e.value.offset == 2
    with pytest.raises(ValueError):
        web.encode("a☃", "latin1", strict=True)
    with pytest.raises(ValueError, match="utf-7"):
        web.decode(b"", "utf-7")
    with pytest.raises(TypeError):
        web.decode("text")


@pytest.mark.parametrize("name", ["utf-8", "gb18030", "big5", "euc-jp", "iso-2022-jp", "shift_jis", "euc-kr", "windows-1252"])
def test_streams_are_the_whole(name):
    text = "Aé€漢字 日本語 한 ☃\U0001f600" * 5
    whole = web.encode(text, name)
    enc = web.Encoder(name)
    assert b"".join([enc.feed(c) for c in text] + [enc.finish()]) == whole.data
    assert enc.errors == whole.errors
    raw = whole.data + b"\xff"
    dec, back = web.Decoder(name), web.decode(raw, name)
    for _ in range(2):  # it can be used again
        assert "".join([dec.feed(raw[i:i + 1]) for i in range(len(raw))] + [dec.finish()]) == back.text
    assert back.errors >= (name != "windows-1252")


# ------------------------------------------------------------------ CSS

def test_css_as_data():
    css = "@import url(a.css);\n.a > b { color: RED !important; margin: 1.50em -2 }\n@media print { p { top: calc(1px + 2%) } }"
    with web.parse_css(css) as doc:
        sheet = doc.to_python()
        rule = doc.root["rules"][1]
        assert (rule.pos.line, rule.pos.column) == (2, 1)
    imported, style, media = sheet["rules"]
    assert sheet["errors"] == [] and imported["at"] == "import" and imported["items"] is None
    assert style["at"] is None and style["text"].strip() == ".a > b"
    color, margin = style["items"]
    assert (color["type"], color["name"], color["text"], color["important"]) == ("declaration", "color", "RED", True)
    assert margin["value"][0] == {"type": "dimension", "value": 1.5, "text": "1.50", "unit": "em"}
    assert margin["value"][-1] == {"type": "number", "value": -2, "text": "-2"}
    calc = media["items"][0]["items"][0]["value"][0]
    assert calc["name"] == "calc" and calc["args"][-1]["type"] == "percentage"

    items = web.parse_css_declarations("a:b;;c;d:e", max_errors=9).to_python()
    assert [i["name"] for i in items["items"]] == ["a", "d"] and len(items["errors"]) == 1
    parts = web.parse_css_components("#a 'b' f(").to_python()
    assert [c["type"] for c in parts] == ["hash", "whitespace", "string", "whitespace", "function"]
    assert web.parse_css("@charset 'x';").to_python()["encoding"] == "UTF-8"
    assert web.parse_css(b'@charset "koi8-r";').to_python()["encoding"] == "KOI8-R"
    assert web.parse_css(b"a{}", fallback="latin1").to_python()["encoding"] == "windows-1252"
    assert (web.quote_ident("2nd"), web.quote_string('a"b')) == ("\\32 nd", '"a\\"b"')
    with pytest.raises(data.DataError) as e:
        web.parse_css_components("(" * 50, max_depth=10)
    assert e.value.offset == 10
    with pytest.raises(TypeError):
        web.parse_css("", duplicates="error")
    with pytest.raises(TypeError):
        web.parse_css_declarations("", encoding="utf-8")


def test_every_sheet_of_the_suite_reads():
    count = 0
    for cases in suite("css_syntax").values():
        for source, _ in cases:
            if isinstance(source, str):
                assert web.parse_css(source).to_python()["encoding"] == "UTF-8"
                components = web.parse_css_components(source).to_python()
                assert all("type" in c for c in components)
                count += 1
    assert count > 200


# ------------------------------------------------------------------ selectors

LIVE = (":invalid", ":active")  # what depends on a page being shown or changed


def test_selectors_are_the_suites():
    count = 0
    for file, html, asked in suite("css_selectors")["pages"]:
        doc = data.Document.parse(html, "html")
        named = {}
        for kind, of, selector, want in asked:
            if selector in LIVE:
                continue
            def node(name):
                if name not in named:  # by its id if it has one, whatever that is
                    ids = [n for n in doc.query_all("[id]") if name == "#" + n.attr("id")]
                    named[name] = ids[0] if ids else doc.query(name)
                return named[name]
            where = node(of) if of else doc
            count += 1
            if kind == "error":
                with pytest.raises(data.DataError):
                    where.query(selector)
                with pytest.raises(data.DataError):
                    web.Selector(selector)
                continue
            for s in (selector, web.Selector(selector)):
                if kind == "first":
                    assert where.query(s) == (node(want) if want else None), (file, selector)
                elif kind == "closest":
                    assert where.closest(s) == (node(want) if want else None), (file, selector)
                elif kind == "matches":
                    assert where.matches(s) == want, (file, selector)
                else:
                    found = where.query_all(s)
                    if kind == "count":
                        assert len(found) == want, (file, selector)
                    else:
                        want_ids = sorted({node(w).id for w in want if node(w) is not None})
                        assert sorted(n.id for n in found) == want_ids, (file, selector)
    assert count > 250


def test_selectors():
    doc = data.Document.parse('<nav><a href="a.html">A</a><a class=external href="//x.example">X</a></nav>' + "<i></i>" * 200, "html")
    s = web.Selector("nav > a[href]:not( .external ), #b")
    assert str(s) == "nav > a[href]:not(.external), #b" and "nav" in repr(s)
    assert s.specificities == [(0, 2, 2), (1, 0, 0)] and s.specificities[1] > s.specificities[0]
    assert s.query(doc) == doc.query("a") and s.query_all(doc.query("nav")) == [doc.query("a")]
    assert len(doc.query_all("i")) == 200
    assert doc.query("a").closest("nav").name == "nav" and doc.query("a").closest("p") is None
    svg = web.Selector("s|g", {"s": "http://www.w3.org/2000/svg"})
    assert svg.query(data.Document.parse("<svg><g/></svg>", "html")).name == "g"
    xml = data.Document.parse("<a><B/><b x='1'/></a>", "xml")
    assert xml.query("b").attr("x") == "1" and xml.query("B").attr("x") is None
    with pytest.raises(data.DataError) as e:
        doc.query("a:nope")
    assert e.value.offset == 1
    with pytest.raises(data.DataError):
        web.Selector("a" * 20, max_length=10)
    with pytest.raises(data.DataError):
        web.Selector(":not(:not(a))", max_depth=1)
    with pytest.raises(ValueError):
        web.Selector("a", max_depth=0)
    with pytest.raises(TypeError):
        doc.query(3)
    with pytest.raises(TypeError):
        s.query("a")


# ------------------------------------------------------------------ URLs

PARTS = ("href", "origin", "protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "hash")


def plain(*texts):
    """Whether these have no lone surrogates, which are no text."""
    return not any("\ud800" <= c <= "\udfff" for t in texts if t for c in t)


def test_urls_are_the_suites():
    good = bad = 0
    for t in suite("urls")["urltestdata"]:
        if not plain(t["input"], t["base"]):
            continue
        fine, issues = web.check_url(t["input"], None) if t["base"] is None else (None, [])
        if t.get("failure"):
            with pytest.raises(web.UrlError) as e:
                web.Url(t["input"], t["base"])
            assert e.value.code and (fine is None or (not fine and issues[0].code == e.value.code))
            bad += 1
            continue
        u = web.Url(t["input"], base=t["base"])
        assert fine in (None, True)
        for p in PARTS:
            if p in t:
                assert getattr(u, p) == t[p], (t["input"], p)
        good += 1
    assert good > 500 and bad > 200


def test_parts_that_are_set_are_the_suites():
    count = 0
    for part, tests in suite("urls")["setters_tests"].items():
        for t in tests:
            if not plain(t["href"], t["new_value"]):
                continue
            u = web.Url(t["href"])
            try:
                setattr(u, part, t["new_value"])
            except web.UrlError as e:
                assert e.code
            for p, want in t["expected"].items():
                assert getattr(u, p) == want, (part, t)
            count += 1
    assert count > 200


def test_urls():
    u = web.Url("//münchen.example:8080/a%20b/c?x=1&y=a+b#top", base="https://example.org/")
    assert str(u) == "https://xn--mnchen-3ya.example:8080/a%20b/c?x=1&y=a+b#top"
    assert (u.segments, u.params, u.port_or_default) == (["a b", "c"], [("x", "1"), ("y", "a b")], 8080)
    assert (u.host_kind, u.address, u.is_special, u.is_opaque) == ("domain", None, True, False)
    assert u.display().startswith("https://münchen.example:8080/")
    assert u.join("../d") == web.Url("https://xn--mnchen-3ya.example:8080/d") and u != "x"
    v = u.copy()
    v.params = {"q": "é&"}
    assert v.search == "?q=%C3%A9%26" and u.search == "?x=1&y=a+b"
    v.params = []
    assert v.search == ""
    assert web.Url("http://127.1/").address == ipaddress.IPv4Address("127.0.0.1")
    assert web.Url("http://[::1]/").address == ipaddress.IPv6Address("::1")
    m = web.Url("mailto:a@example.org")
    assert m.is_opaque and m.port_or_default is None and m.host_kind is None and m.segments == []
    assert web.Url("https://x/?é", encoding="latin1").search == "?%E9"
    with pytest.raises(AttributeError):
        u.origin = "x"
    with pytest.raises(web.UrlError) as e:
        u.port = "x"
    assert e.value.code and isinstance(e.value, ValueError)
    with pytest.raises(web.UrlError) as e:
        web.Url("a")
    assert e.value.code == "missing-scheme-non-relative-URL"
    with pytest.raises(TypeError):
        hash(u)
    with pytest.raises(TypeError):
        web.Url(b"https://x")
    fine, issues = web.check_url("https:\\\\u:p@x")
    assert fine and {i.code for i in issues} >= {"invalid-credentials"}
    assert web.parse_query("a=1&a=%C3%A9") == [("a", "1"), ("a", "é")]
    assert web.format_query([("a", "1"), ("a", "é")], "latin1") == "a=1&a=%E9"
    assert web.percent_encode("a/é") == "a%2F%C3%A9" and web.percent_decode("%FFé%") == b"\xff\xc3\xa9%"


def test_host_names():
    for t in suite("urls")["toascii"]:
        if not plain(t["input"]) or not t["input"]:
            continue
        try:
            got = web.Url(f"https://{t['input']}/x").host
        except web.UrlError:
            got = None
        assert got == t["output"], t
    assert web.host_to_ascii("Faß.de") == "xn--fa-hia.de"
    assert web.host_to_unicode("xn--fa-hia.de") == ("faß.de", None)
    text, wrong = web.host_to_unicode("xn--a")
    assert text and wrong
    with pytest.raises(data.DataError):
        web.host_to_ascii("a_b", strict=True)
    assert web.host_to_ascii("a_b", strict=True, std3=False) == "a_b" == web.host_to_ascii("a_b")
    with pytest.raises(data.DataError):
        web.host_to_ascii("-a", check_hyphens=True)
    with pytest.raises(data.DataError):
        web.host_to_ascii("a" * 64, check_length=True)
    assert web.punycode_encode("bücher") == "bcher-kva" and web.punycode_decode("bcher-kva") == "bücher"
    with pytest.raises(data.DataError):
        web.punycode_decode("a_")


def test_a_deep_page():
    html = "<div>" * 4094 + "x"                       # with html and body, as deep as pages are read
    doc = data.Document.parse(html, "html")
    assert doc.root.text_content == "x" and len(doc.query_all("div div")) == 4093
    assert data.Document.parse(doc.dumps("binary"), "binary").dumps("html") == doc.dumps("html")
    with pytest.raises(data.DataError, match="limit of 4096"):
        data.Document.parse("<div>" + html, "html")
    with pytest.raises(data.DataError, match="limit of 256"):
        data.Document.parse(doc.dumps("xml"), "xml")
    assert len(data.Document.parse("<div>" * 9000, "html", max_depth=None).query_all("div")) == 9000
    nodes = data.loads_html(html)                     # plain objects: made, written and freed at any depth
    assert data.dumps_html(nodes) == doc.dumps("html")
    assert data.dumps_binary(nodes)
    del nodes
