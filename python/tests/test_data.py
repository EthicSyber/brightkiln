"""brightkiln.data: plain objects, documents, streams (over the C data API)."""
import io
import math
import struct
from decimal import Decimal

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

from brightkiln import data


def same(a, b):
    """Equal, with floats compared by their bits (NaN payloads, -0.0)."""
    if isinstance(a, float) or isinstance(b, float):
        return type(a) is type(b) and struct.pack("<d", a) == struct.pack("<d", b)
    if type(a) is not type(b):
        return False
    if isinstance(a, (list, tuple)):
        return len(a) == len(b) and all(same(x, y) for x, y in zip(a, b))
    if isinstance(a, dict):
        return list(a) == list(b) and all(same(a[k], b[k]) for k in a)
    if isinstance(a, data.Element):
        return a.name == b.name and a.attrs == b.attrs and same(a.children, b.children)
    return a == b


# ------------------------------------------------------------------ plain objects

def test_json_round_trip_of_every_plain_kind():
    v = {"null": None, "t": True, "f": False, "small": 7, "neg": -33, "i64": -(2**63), "big": 2**70,
         "float": 0.1, "neg0": -0.0, "s": "héllo \u2603", "list": [1, [2, []], {}], "nested": {"a": {"b": "c"}}}
    text = data.dumps_json(v)
    back = data.loads_json(text)
    assert same(back, v)
    assert '"big":1180591620717411303424' in text
    assert data.loads_json(data.dumps_json(v, pretty=True)) == back
    assert data.dumps_json(v, pretty=True).startswith('{\n  "null"')


def test_bignums_are_ints_or_decimals():
    assert data.loads_json("123456789012345678901234567890") == 123456789012345678901234567890
    d = data.loads_json("1e400")
    assert isinstance(d, Decimal) and d == Decimal("1e400")
    assert data.dumps_json(d) == "1E+400"
    long = Decimal("0.100000000000000000000000000001")
    assert data.dumps_json(long) == "0.100000000000000000000000000001"
    assert data.loads_json(data.dumps_json(long)) == 0.1  # JSON keeps bignums only beyond a float's range
    assert data.loads_binary(data.dumps_binary(long)) == long
    with pytest.raises(ValueError):
        data.dumps_json(Decimal("NaN"))


def test_binary_keeps_everything_exactly():
    nan = struct.unpack("<d", struct.pack("<Q", 0x7FF8000000000123))[0]
    v = [None, True, 1.5, nan, math.inf, -0.0, b"\x00\xff", "x" * 40, "short", "short", 2**64, -95, 95, 96, -33,
         {"k": [{"k": 1}]}, data.Pairs([("a", 1), ("a", 2)])]
    b = data.dumps_binary(v)
    assert b.startswith(b"BKDT\x01\x04")  # checksum on by default
    back = data.loads_binary(b, pairs=True, duplicates="keep")
    assert same(back[:-2], v[:-2])
    assert back[-2] == data.Pairs([("k", [data.Pairs([("k", 1)])])])
    assert back[-1] == data.Pairs([("a", 1), ("a", 2)])
    assert data.dumps_binary(1, checksum=False) == b"BKDT\x01\x00\xa1"
    assert data.loads_binary(data.dumps_binary([1, "a"], multiple=True), multiple=True) == [1, "a"]


def test_bytes_become_base64_in_text_formats():
    assert data.dumps_json({"b": b"hi"}) == '{"b":"aGk="}'
    assert data.loads_json('{"b":"aGk="}') == {"b": "aGk="}


def test_duplicates_and_pairs():
    with pytest.raises(data.DataError) as e:
        data.loads_json('{"a": 1, "a": 2}')
    assert e.value.line == 1 and e.value.column > 1
    assert data.loads_json('{"a": 1, "a": 2}', duplicates="last") == {"a": 2}
    assert data.loads_json('{"a": 1, "a": 2}', duplicates="keep", pairs=True) == data.Pairs([("a", 1), ("a", 2)])
    with pytest.raises(ValueError, match="pairs=True"):
        data.loads_json("{}", duplicates="keep")
    assert data.dumps_json(data.Pairs([("a", 1), ("a", 2)])) == '{"a":1,"a":2}'


def test_json_lines_both_ways():
    text = data.dumps_json([{"a": 1}, [2], "three"], lines=True)
    assert text == '{"a":1}\n[2]\n"three"\n'
    assert data.loads_json(text, multiple=True) == [{"a": 1}, [2], "three"]


def test_xml_plain_objects():
    src = '<?pi data?><!-- c --><root a="1" b="x &amp; y">text<item id="7"/><![CDATA[raw]]></root>'
    nodes = data.loads_xml(src, xml_comments=True, xml_instructions=True, xml_cdata=True)
    assert nodes == [data.Instruction("pi", "data"), data.Comment(" c "),
                     data.Element("root", {"a": "1", "b": "x & y"},
                                  ["text", data.Element("item", {"id": "7"}), data.CData("raw")])]
    out = data.dumps_xml(nodes)
    assert data.loads_xml(out, xml_comments=True, xml_instructions=True, xml_cdata=True) == nodes
    e = data.Element("a", {"k": "v"}, ["t", data.Element("b")])
    assert data.dumps_xml(e) == '<a k="v">t<b/></a>'
    assert data.loads_xml(data.dumps_xml(e, xml_declaration=True)) == [e]
    with pytest.raises(data.DataError):
        data.dumps_xml(data.Element("bad name"))
    with pytest.raises(data.DataError) as err:
        data.loads_xml("<a>\n  <b></a>")
    assert err.value.line == 2


def test_csv_plain_objects():
    assert data.loads_csv("a,b\n1,\"x,y\"\n") == [["a", "b"], ["1", "x,y"]]
    rows = data.loads_csv("x,y,ok\n1,2.5,true\n-3,,false\n", header=True, infer=True)
    assert rows == [{"x": 1, "y": 2.5, "ok": True}, {"x": -3, "y": None, "ok": False}]
    text = data.dumps_csv(rows)
    assert text.splitlines()[0] == "x,y,ok"
    assert data.loads_csv(text, header=True, infer=True) == rows
    assert data.dumps_csv([["a", "b"]], separator=";", line_ending="crlf") == "a;b\r\n"
    assert data.loads_csv("a;b\n# no\n", separator=";", comment="#") == [["a", "b"]]


def test_errors_are_value_errors_with_places():
    with pytest.raises(data.DataError) as e:
        data.loads_json('{\n  "a": [1, 2,]\n}')
    err = e.value
    assert isinstance(err, ValueError)
    assert (err.line, err.path) == (2, "")
    assert str(err).startswith(f"line 2, column {err.column}: ") and str(err).endswith(err.message)
    with pytest.raises(data.DataError) as e:
        data.loads_binary(b"BKDT\x01\x00\x20")
    assert e.value.line == 0 and e.value.offset == 6 and str(e.value) == "byte 6: unknown tag 0x20"
    with pytest.raises(data.DataError, match="not brightkiln binary data"):
        data.loads_binary(b"nope")
    with pytest.raises(data.DataError):
        data.dumps_json(math.nan)
    assert data.dumps_json(math.nan, non_finite="null") == "null"


def test_bad_arguments():
    with pytest.raises(TypeError):
        data.loads_json("1", indent=2)
    with pytest.raises(TypeError):
        data.dumps_json(1, multiple=True)
    with pytest.raises(TypeError):
        data.loads_json(1)
    with pytest.raises(TypeError):
        data.dumps_json(object())
    with pytest.raises(TypeError):
        data.dumps_json({1: 2})
    with pytest.raises(TypeError):
        data.loads_json("1", multiple=1)
    with pytest.raises(ValueError):
        data.loads_json("1", max_depth=0)
    with pytest.raises(ValueError):
        data.loads_csv("a", separator=",,")
    with pytest.raises(ValueError):
        data.loads_json("1", duplicates="first")
    with pytest.raises(ValueError):
        data.Document.parse("1", "yaml")
    loop = []
    loop.append(loop)
    with pytest.raises(ValueError, match="contains itself"):
        data.dumps_json(loop)
    with pytest.raises(data.DataError):
        data.loads_json("[[[1]]]", max_depth=2)


def test_load_and_save_files(tmp_path):
    p = tmp_path / "level.json"
    data.save({"a": [1, 2]}, p, pretty=True)
    assert p.read_text().startswith("{\n")
    assert data.load(p) == {"a": [1, 2]}
    data.save([1, b"x"], tmp_path / "v.bin", "binary")
    assert data.load(str(tmp_path / "v.bin"), "binary") == [1, b"x"]
    with pytest.raises(ValueError, match="format="):
        data.load(tmp_path / "v.bin")
    with pytest.raises(OSError, match="could not read"):
        data.load(tmp_path / "missing.json")


# ------------------------------------------------------------------ documents

def test_document_navigation():
    doc = data.Document.parse('{"name": "cave",\n "size": [64, 32], "tags": {"a": 1}}', "json")
    root = doc.root
    assert root.kind == "object" and len(root) == 3 and root.parent is None
    assert root.keys() == ["name", "size", "tags"]
    assert root["name"].value == "cave" and root["name"].pos.line == 1
    size = root["size"]
    assert size.pos == data.Pos(2, 10, size.pos.offset) and size[1].value == 32 and size[-1].value == 32
    assert [n.value for n in size] == [64, 32]
    assert size[0].parent == size
    assert root.get("missing") is None and "tags" in root
    with pytest.raises(KeyError):
        root["missing"]
    with pytest.raises(IndexError):
        size[2]
    with pytest.raises(ValueError, match="to_python"):
        size.value
    assert [k for k, _ in root.items()] == root.keys()
    assert root["tags"].to_python() == {"a": 1}
    assert doc.to_python() == {"name": "cave", "size": [64, 32], "tags": {"a": 1}}
    assert doc.node(size.id) == size and doc.node_count == 7
    with pytest.raises(ValueError, match="no node"):
        doc.node(999)
    assert doc.dumps("json") == '{"name":"cave","size":[64,32],"tags":{"a":1}}'
    assert doc.dumps("json", node=size) == "[64,32]"


def test_document_building():
    doc = data.Document({"list": []})
    root = doc.root
    lst = root["list"]
    one = lst.add(1)
    lst.add({"deep": [1, {"x": b"y"}]})
    lst.add(data.Element("e", {"k": "v"}, ["t"]))
    root.add("v", key="name")
    root.add("w", key="name")  # replaces in place
    root.append("name", [1, 2])  # a repeated key
    assert root.keys() == ["list", "name", "name"]
    assert [n.to_python() for n in root.get_all("name")] == ["w", [1, 2]]
    one.set([3, {"z": None}])
    assert lst[0].id == one.id and one.to_python() == [3, {"z": None}]
    lst[1].set(data.Pairs([("a", 1), ("a", [2])]))
    assert lst[1].to_python(pairs=True) == data.Pairs([("a", 1), ("a", [2])])
    lst[2].set(data.Element("f", {"q": "1"}, [data.Comment("c"), "x"]))
    assert lst[2].to_python() == data.Element("f", {"q": "1"}, [data.Comment("c"), "x"])
    copy = doc.copy()
    assert copy.same(doc) and copy.root != doc.root
    one.remove()
    assert not copy.same(doc) and len(lst) == 2
    with pytest.raises(ValueError):
        one.value
    with pytest.raises(ValueError, match="root"):
        root.remove()
    doc.root.set(5)
    assert doc.to_python() == 5
    doc.root.set([1, [2]])
    assert doc.to_python() == [1, [2]]
    with pytest.raises(ValueError):
        doc.root.add(1, key="k")
    with pytest.raises(ValueError, match="pairs=True"):
        data.Document(data.Pairs([("a", 1), ("a", 2)])).to_python()
    other = data.Document([0])
    other.root.add_copy(copy.root["list"])
    assert other.to_python(pairs=True) == [0, copy.root["list"].to_python(pairs=True)]


def test_elements():
    doc = data.Document.parse('<r xmlns:p="urn:p" a="1"\n p:b="2">x<![CDATA[y]]><p:c/>z</r>', "xml",
                              xml_cdata=True)
    r = doc.root[0]
    assert r.kind == "element" and r.name == "r"
    assert r.attrs == {"xmlns:p": "urn:p", "a": "1", "p:b": "2"}
    assert r.attr("a") == "1" and r.attr("nope", "d") == "d"
    assert r.attr_pos("p:b").line == 2 and r.attr_pos("nope") is None
    assert r.text == "xyz" and r.namespace is None
    assert r[2].namespace == "urn:p" and r.attr_namespace("p:b") == "urn:p" and r.attr_namespace("a") is None
    r.set_attr("a", "9")
    r.set_attr("n", "new")
    assert list(r.attrs.items())[1] == ("a", "9") and r.attrs["n"] == "new"
    assert r.remove_attr("n") and not r.remove_attr("n")
    with pytest.raises(ValueError, match="not an element"):
        doc.root.attrs
    r[0].set("a")
    r.add("b")
    r.normalize_text()
    assert data.loads_xml(doc.dumps("xml")) == [data.Element(
        "r", {"xmlns:p": "urn:p", "a": "9", "p:b": "2"}, ["a", data.CData("y"), data.Element("p:c"), "zb"])]
    ins = data.Document([data.Instruction("t", "d")]).root[0]
    assert ins.name == "t" and ins.value == data.Instruction("t", "d") and ins.text == "d"


def test_document_files_and_closing(tmp_path):
    before = data.Document.live_handles()
    with data.Document({"x": 1}) as doc:
        doc.save(tmp_path / "x.xml" if False else tmp_path / "x.bin", "binary", binary_positions=True)
        doc.save(tmp_path / "x.json")
        n = doc.root
    assert data.Document.live_handles() <= before
    with pytest.raises(ValueError, match="closed"):
        n.to_python()
    d = data.Document.load(tmp_path / "x.json")
    assert d.root["x"].pos == data.Pos(1, 6, 5)
    b = data.Document.load(tmp_path / "x.bin", "binary")
    assert b.root["x"].pos.line == 0 and b.same(d)
    with pytest.raises(OSError):
        data.Document.load(tmp_path / "none.json")


# ------------------------------------------------------------------ streams

def test_reader_events_with_positions():
    evs = list(data.Reader("json", '{"a": [1, "s", null, 2.5, true]}'))
    kinds = [e.kind for e in evs]
    assert kinds == ["start_object", "key", "start_array", "int", "string", "null", "float", "bool", "end_array",
                     "end_object"]
    assert evs[1].value == "a" and evs[3].value == 1 and evs[4].value == "s" and evs[7].value is True
    assert evs[3].pos.line == 1 and evs[3].pos.column == 8


def test_reader_fed_in_small_pieces_matches_whole():
    text = '[{"k": "v\u2603"}, 12345678901234567890123, -0.5, "' + "x" * 300 + '"]'
    whole = list(data.Reader("json", text))
    r = data.Reader("json", io.BytesIO(text.encode()), chunk_size=1)
    assert list(r) == whole
    assert whole[-2].value == "x" * 300 and whole[5].value == 12345678901234567890123
    manual = data.Reader("json")
    got = []
    for ch in text.encode():
        manual.feed(bytes([ch]))
        got += list(manual)
    manual.finish()
    got += list(manual)
    assert got == whole


def test_reader_xml_csv_binary_events():
    x = list(data.Reader("xml", '<a k="v">t<!--c--><?p d?></a>', xml_comments=True, xml_instructions=True))
    assert x[0] == data.Event("start_element", name="a", attrs=[("k", "v")], pos=x[0].pos)
    assert [e.kind for e in x[1:]] == ["string", "comment", "instruction", "end_element"]
    assert x[3].name == "p" and x[3].value == "d"
    c = list(data.Reader("csv", 'a,"b"\n'))
    assert [(e.kind, e.value, e.quoted) for e in c] == [("field", "a", False), ("field", "b", True),
                                                        ("end_row", None, False)]
    b = list(data.Reader("binary", data.dumps_binary([b"\x01", 2**80])))
    assert [(e.kind, e.value) for e in b[1:3]] == [("bytes", b"\x01"), ("bignum", 2**80)]


def test_reader_documents():
    r = data.Reader("csv", "x,y\n1,2\n3,4\n", header=True, infer=True)
    rows = [d.to_python() for d in r.documents()]
    assert rows == [{"x": 1, "y": 2}, {"x": 3, "y": 4}]
    lines = data.Reader("json", io.BytesIO(b'{"a":1}\n{"a":2}\n'), multiple=True, chunk_size=3)
    docs = list(lines.documents())
    assert [d.to_python() for d in docs] == [{"a": 1}, {"a": 2}] and docs[1].root["a"].pos.line == 2
    mixed = data.Reader("json", "[1]")
    next(mixed)
    with pytest.raises(ValueError, match="gives events"):
        list(mixed.documents())
    bad = data.Reader("json", "[1,,]")
    with pytest.raises(data.DataError):
        list(bad)


def test_reader_open(tmp_path):
    p = tmp_path / "rows.csv"
    p.write_text("a\nb\n")
    with data.Reader.open(p, chunk_size=1) as r:
        assert [e.value for e in r if e.kind == "field"] == ["a", "b"]
    before = data.Reader.live_handles()
    r = data.Reader("json")
    assert data.Reader.live_handles() >= before
    r.close()
    with pytest.raises(ValueError, match="closed"):
        r.feed(b"1")


def test_writer_events_and_values(tmp_path):
    w = data.Writer("json")
    w.start_object()
    w.key("a")
    w.value([1, {"b": None}])
    w.key("big")
    w.value(2**70)
    w.key("d")
    w.value(Decimal("1.5e300"))
    assert w.depth == 1
    w.end_object()
    assert w.finish() == '{"a":[1,{"b":null}],"big":1180591620717411303424,"d":1.5E+300}'
    with pytest.raises(data.DataError, match="still open"):
        w2 = data.Writer("json")
        w2.start_array()
        w2.finish()
    x = data.Writer("xml", pretty=True)
    x.start_element("a", {"k": "v"})
    x.start_element("b")
    x.cdata("c")
    x.end_element()
    x.comment("n")
    x.end_element()
    assert x.finish() == '<a k="v">\n  <b><![CDATA[c]]></b>\n  <!--n-->\n</a>'
    c = data.Writer("csv")
    c.columns(["x", "y"])
    c.start_array()
    c.value({"x": 1, "y": "two"})
    c.end_array()
    assert c.finish() == "x,y\n1,two\n"
    with data.Writer("binary", tmp_path / "s.bin", multiple=True) as m:
        m.value(1)
        m.value("two")
    assert data.load(tmp_path / "s.bin", "binary", multiple=True) == [1, "two"]
    ev = list(data.Reader("json", '{"a":[1,2]}'))
    w = data.Writer("json")
    for e in ev:
        w.write(e)
    assert w.finish() == '{"a":[1,2]}'
    with pytest.raises(TypeError):
        data.Writer("json").write(data.Event("int", "x"))
    with pytest.raises(ValueError):
        data.Writer("xml", lines=True)
    doc = data.Document.parse("[1,[2]]", "json")
    w = data.Writer("json", lines=True)
    w.write_node(doc.root[1])
    w.write_node(doc.root[0])
    assert w.finish() == "[2]\n1\n"


# ------------------------------------------------------------------ property tests

scalars = (st.none() | st.booleans() | st.integers(min_value=-(2**80), max_value=2**80)
           | st.floats(allow_nan=False, allow_infinity=False) | st.text(max_size=12))
keys = st.text(max_size=6)
trees = st.recursive(scalars, lambda ch: st.lists(ch, max_size=4) | st.dictionaries(keys, ch, max_size=4),
                     max_leaves=20)


@settings(max_examples=150, deadline=None)
@given(trees)
def test_random_trees_round_trip_json_and_binary(v):
    assert same(data.loads_json(data.dumps_json(v)), v)
    assert same(data.loads_binary(data.dumps_binary(v)), v)
    assert data.Document(v).dumps("json") == data.dumps_json(v)


all_scalars = scalars | st.floats() | st.binary(max_size=8)


@settings(max_examples=150, deadline=None)
@given(st.recursive(all_scalars, lambda ch: st.lists(ch, max_size=4)
                    | st.lists(st.tuples(keys, ch), max_size=4).map(data.Pairs), max_leaves=20))
def test_random_trees_round_trip_binary_exactly(v):
    def norm(x):
        if isinstance(x, data.Pairs):
            return data.Pairs((k, norm(y)) for k, y in x)
        if isinstance(x, list):
            return [norm(y) for y in x]
        return x
    back = data.loads_binary(data.dumps_binary(v), pairs=True, duplicates="keep")
    assert same(back, norm(v))
    doc = data.Document(v)
    assert doc.same(data.Document.parse(doc.dumps("binary"), "binary", duplicates="keep"))
