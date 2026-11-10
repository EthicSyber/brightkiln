"""Prefabs and the world as data from Python (0.32 piece 5a2b2)."""

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

from brightkiln import data, ecs


def world():
    w = ecs.World()
    w.register("Stats", [("hp", "i32"), ("speed", "f32"), ("target", "entity"), ("label", "text")])
    w.register("Tag", [("on", "bool")])
    w.register("Look", [("at", "vec2"), ("tint", "color"), ("mood", "enum", ["calm", "angry"]), ("n", "u32")])
    return w


SHIP = '''brightkiln-world 2
prefab #1 "Ship"
  Stats hp=10 speed=2 target=#1 label="ship"
  entity #2 "Gun"
    Stats hp=3 target=#1
  entity "Light"
    Tag on=true
entity #1 "Player" from "Ship"
  Stats speed=2.5
  at "Gun" "Big gun"
    Stats hp=5 target=#1
    entity "Scope"
  - at "Light"
  entity "Extra"
    Look at=1.5 -2 tint=#ff8000ff mood=angry n=7
'''

SHIP_JSON = ('{"format":"brightkiln-world","version":1,"prefabs":{"Ship":{"id":1,"components":{"Stats":{"hp":10,'
             '"speed":2.0,"target":1,"label":"ship"}},"children":[{"id":2,"name":"Gun","components":{"Stats":{"hp":3,'
             '"target":1}}},{"name":"Light","components":{"Tag":{"on":true}}}]}},"entities":[{"name":"Player",'
             '"prefab":"Ship","components":{"Stats":{"speed":2.5}},"at":{"Gun":{"name":"Big gun","components":'
             '{"Stats":{"hp":5}},"children":[{"name":"Scope"}]},"Light":{"removed":true}},"children":[{"name":"Extra",'
             '"components":{"Look":{"at":[1.5,-2.0],"tint":"#ff8000ff","mood":"angry","n":7}}}]}]}')

SHIP_XML = ('<world format="brightkiln-world" version="1"><prefab name="Ship" id="1"><Stats hp="10" speed="2.0" '
            'target="1" label="ship"/><entity id="2" name="Gun"><Stats hp="3" target="1"/></entity><entity '
            'name="Light"><Tag on="true"/></entity></prefab><entity name="Player" prefab="Ship"><Stats speed="2.5"/>'
            '<at path="Gun" name="Big gun"><Stats hp="5"/><entity name="Scope"/></at><at path="Light" '
            'removed="true"/><entity name="Extra"><Look tint="#ff8000ff" mood="angry" n="7"><at x="1.5" y="-2.0"/>'
            '</Look></entity></entity></world>')


def ship():
    w = world()
    w.load_text(SHIP)
    return w


def copies(w):
    """The world loaded back from every shape: [(label, world)]."""
    out = []

    def load(label, doc):
        v = world()
        try:
            v.load_data(doc, strict=True)
        except data.DataError as e:
            raise AssertionError(f"{label}: {e}") from None
        doc.close()
        out.append((label, v))

    try:
        js = w.write_data("json")
    except data.DataError:
        js = None  # a NaN field: JSON cannot hold it
    if js is not None:
        load("json", data.Document.parse(js, "json"))
        load("json pretty", data.Document.parse(w.to_json(pretty=True), "json"))
    load("binary", data.Document.parse(w.write_data("binary"), "binary"))
    for label, kw in (("xml", {}), ("xml pretty", {"pretty": True})):
        load(label, data.Document.parse(w.write_data("xml", **kw), "xml"))
    return out


def check_round_trip(w):
    text, flat = w.to_text(), w.to_text_flat()
    with w.to_data() as d:
        for label, v in copies(w):
            assert v.to_text() == text, label
            assert v.to_text_flat() == flat, label
            with v.to_data() as e:
                assert e.same(d), label
            v.close()


def test_shapes_are_as_documented():
    w = ship()
    assert w.to_json() == SHIP_JSON
    assert w.write_data("xml") == SHIP_XML
    with w.to_data() as d:
        assert d.dumps("json") == SHIP_JSON
    with w.to_data(xml=True) as x:
        assert x.root.kind == "element" and x.root.name == "world"
        assert x.dumps("xml") == SHIP_XML
    assert w.to_text().startswith("brightkiln-world 2\n") and w.to_text_flat().startswith("brightkiln-world 1\n")
    assert "prefab" not in w.write_data("json", flat=True)
    check_round_trip(w)


def test_load_data_sources():
    for src in (data.loads_json(SHIP_JSON), data.loads_xml(SHIP_XML), data.loads_xml(SHIP_XML)[0]):
        v = world()
        roots = v.load_data(src)
        assert v.to_text() == ship().to_text() and len(roots) == 1 and v.prefab_of(roots[0]) == "Ship"
    with data.Document.parse(SHIP_XML, "xml") as doc:
        v = world()
        v.load_data(doc.root[0])
        assert v.to_text() == ship().to_text()
    v = world()
    assert len(v.read_data(SHIP_XML, "xml")) == 1 and len(v.load_json(SHIP_JSON)) == 1
    assert len(v.read_data(ship().write_data("binary"), "binary")) == 1
    # loading again adds after the roots and redefines the prefab (same here)
    assert len(v.roots()) == 3 and v.prefab_names() == ["Ship"]


def test_to_node_embeds_a_world():
    w = ship()
    with data.Document({"save": 1, "slots": []}) as doc:
        n = w.to_node(doc.root, "world")
        assert n.parent.id == doc.root.id and n["format"].value == "brightkiln-world"
        w.to_node(doc.root["slots"], flat=True)
        w.to_node(doc.root["slots"], xml=True)
        text = doc.dumps("binary")  # binary holds elements too
    with data.Document.parse(text, "binary") as d:
        for node in (d.root["world"], d.root["slots"][0], d.root["slots"][1]):
            v = world()
            v.load_data(node, strict=True)
            assert v.to_text_flat() == w.to_text_flat()
    with data.Document() as doc:
        assert w.to_node(doc).id == doc.root.id and doc.dumps("json") == SHIP_JSON
        with pytest.raises(TypeError):
            w.to_node({}, "x")
        with pytest.raises(TypeError):
            w.to_data(flat=1)


def test_files(tmp_path):
    w = ship()
    for name, fmt in (("w.json", None), ("w.xml", None), ("w.bin", "binary"), ("w.dat", "json")):
        p = tmp_path / name
        w.save_data(p, fmt, pretty=True)
        v = world()
        assert len(v.load_data_file(p, fmt)) == 1 and v.to_text() == ship().to_text()
        v = world()
        assert len(v.load_data_file(str(p), fmt, max_input=10**6)) == 1
    w.save_data(tmp_path / "f.json", flat=True)
    assert "prefab" not in (tmp_path / "f.json").read_text()
    with pytest.raises(ValueError, match="pass format="):
        w.save_data(tmp_path / "w.bin")
    with pytest.raises(data.DataError, match="a world cannot be written as CSV"):
        w.save_data(tmp_path / "w.csv")
    with pytest.raises(data.DataError, match="a world cannot be written as CSV"):
        w.write_data("csv")
    (tmp_path / "w.csv").write_text("a,b\n")
    with pytest.raises(data.DataError, match="a world cannot be read from CSV"):
        world().load_data_file(tmp_path / "w.csv")
    with pytest.raises(OSError):
        world().load_data_file(tmp_path / "missing.json")
    with pytest.raises(OSError):
        w.save_data(tmp_path / "no" / "dir.json")
    with pytest.raises(TypeError):
        w.write_data("json", nope=1)
    with pytest.raises(TypeError):
        w.load_json(SHIP_JSON, nope=1)


def load_err(text, fmt="json", **kw):
    w = world()
    before = w.to_text()
    try:
        w.read_data(text, fmt, **kw)
    except data.DataError as e:
        assert w.to_text() == before, "an error changes nothing"
        return e
    raise AssertionError(f"no error for {text}")


HEAD = '{"format": "brightkiln-world", "version": 1, '
P = '"prefabs": {"P": {"children": [{"name": "A"}]}},'
T = '"prefabs": {"P": {"components": {"Tag": {}}}},'

JSON_CASES = [
    ('{"format": "x", "version": 1}', 'line 1, column 12: expected "format": "brightkiln-world"'),
    ('{"format": "brightkiln-world", "version": 2}',
     "line 1, column 43: world data of version 2 is newer than this library"),
    ('{"format": "brightkiln-world"}', 'line 1, column 1: expected "version": 1'),
    (HEAD + '"entites": []}', 'line 1, column 57: unknown key "entites"'),
    (HEAD + '"entities": [{"componets": {}}]}', 'line 1, column 73: entities[0]: unknown key "componets"'),
    (HEAD + '"entities": [{"components": {"Nope": {}}}]}',
     "line 1, column 83: entities[0].components: unknown component Nope"),
    (HEAD + '"entities": [{"components": {"Stats": {"hp": "x"}}}]}',
     "line 1, column 91: entities[0].components.Stats.hp: expected an integer, found a string"),
    (HEAD + '"entities": [{"components": {"Stats": {"hpp": 1}}}]}',
     'line 1, column 92: entities[0].components.Stats: unknown field "hpp"'),
    (HEAD + '"entities": [{"components": {"Stats": {"target": 7}}}]}',
     "line 1, column 95: entities[0].components.Stats.target: no entity 7 in this document"),
    (HEAD + '"entities": [{"id": 1}, {"id": 1}]}', "line 1, column 77: entities[1].id: id 1 is used twice"),
    (HEAD + '"entities": [{"id": 0}]}',
     "line 1, column 66: entities[0].id: an id is a whole number from 1 to 4294967295"),
    (HEAD + '"entities": [{"prefab": "Ship"}]}', 'line 1, column 70: entities[0].prefab: no prefab "Ship"'),
    (HEAD + '"entities": [{"remove": ["Tag"]}]}',
     'line 1, column 70: entities[0]: remove needs an entity made from a prefab (one with "prefab")'),
    (HEAD + '"entities": [{"at": {"A": {}}}]}',
     'line 1, column 66: entities[0]: at needs an entity made from a prefab (one with "prefab")'),
    (HEAD + P + ' "entities": [{"prefab": "P", "at": {"B": {}}}]}',
     'line 1, column 136: entities[0].at.B: the prefab has no child "B"'),
    (HEAD + P + ' "entities": [{"prefab": "P", "at": {"A": {"removed": true, "name": "x"}}}]}',
     "line 1, column 136: entities[0].at.A: a removed child has nothing under it"),
    (HEAD + T + ' "entities": [{"prefab": "P", "remove": ["Tag", "Tag"]}]}',
     "line 1, column 140: entities[0].remove[1]: component Tag is removed twice"),
    (HEAD + T + ' "entities": [{"prefab": "P", "components": {"Tag": {}}, "remove": ["Tag"]}]}',
     "line 1, column 160: entities[0].remove[0]: component Tag is both given and removed"),
    (HEAD + '"prefabs": {"P": {"prefab": "P"}}}', 'line 1, column 74: prefabs.P.prefab: prefab "P" uses itself'),
    (HEAD + '"prefabs": {"P": {"name": "x"}}}', 'line 1, column 72: prefabs.P: unknown key "name"'),
    (HEAD + '"prefabs": {"P": {"components": {"Stats": {"target": 3}}}}}',
     "line 1, column 99: prefabs.P.components.Stats.target: no entity 3 in this document"),
    (HEAD + P + ' "entities": [{"prefab": "P", "at": {"A/": {}}}]}',
     'line 1, column 137: entities[0].at: bad child path "A/" (names joined by /, or [index])'),
    (HEAD + '"entities": [{"components": {"Look": {"mood": "sad"}}}]}',
     'line 1, column 92: entities[0].components.Look.mood: "sad" is not one of: calm, angry'),
    (HEAD + '"prefabs": {"": {}}}', 'line 1, column 62: prefabs[""]: a prefab name cannot be empty'),
    (HEAD + '"entities": {}}', "line 1, column 58: entities: expected an array, found an object"),
    ("[1]", "line 1, column 1: expected a world object or a <world> element, found an array"),
]

W = '<world format="brightkiln-world" version="1">'
XML_CASES = [
    ("<w/>", "line 1, column 1: expected a <world> element, found <w>"),
    ('<world version="1"/>', 'line 1, column 1: expected format="brightkiln-world"'),
    ('<world format="brightkiln-world" version="3"/>',
     "line 1, column 34: world data of version 3 is newer than this library"),
    (W + "<thing/></world>", "line 1, column 46: unknown element <thing>"),
    (W + "hello</world>", "line 1, column 46: unexpected text"),
    (W + '<entity size="2"/></world>', 'line 1, column 54: entity[0]: unknown attribute "size"'),
    (W + "<entity/><entity><Nope/></entity></world>", "line 1, column 63: entity[1]: unknown component Nope"),
    (W + '<entity><Stats hp="x"/></entity></world>',
     'line 1, column 61: entity[0].Stats.hp: expected an integer, found "x"'),
    (W + "<entity><Stats><mana>1</mana></Stats></entity></world>",
     'line 1, column 61: entity[0].Stats: unknown field "mana"'),
    (W + '<entity><remove component="Tag"/></entity></world>',
     "line 1, column 54: entity[0]: remove needs an entity made from a prefab (one with a prefab attribute)"),
    (W + '<entity id="1"/><entity id="1"/></world>', "line 1, column 70: entity[1].id: id 1 is used twice"),
    (W + '<entity><Stats target="4"/></entity></world>',
     "line 1, column 61: entity[0].Stats.target: no entity 4 in this document"),
    (W + '<prefab name="P"><entity name="A"/></prefab><entity prefab="P"><at path="A" removed="true"><Tag/></at>'
     '</entity></world>', "line 1, column 109: entity[0].at[0]: a removed child has nothing under it"),
    (W + '<entity><component name="Tag"><Look/></component></entity></world>',
     "line 1, column 76: entity[0].component[0]: a component element holds one <Tag> element"),
]


def test_errors_match_the_library():
    bad = []
    for fmt, cases in (("json", JSON_CASES), ("xml", XML_CASES)):
        for text, want in cases:
            e = load_err(text, fmt)
            if str(e) != want:
                bad.append(f"{text}\n  got:  {e}\n  want: {want}")
            elif not (isinstance(e, ValueError) and e.line == 1 and e.column > 0 and e.message in want
                      and (e.path == "" or f" {e.path}: " in want)):
                bad.append(f"{text}\n  fields: {e.line} {e.column} {e.path!r} {e.message!r}")
    assert not bad, "\n".join(bad)


def test_error_parts_and_binary_offsets():
    e = load_err(HEAD + '"entities": [{"components": {"Stats": {"target": 7}}}]}')
    assert (e.line, e.column, e.path, e.message) == (1, 95, "entities[0].components.Stats.target",
                                                     "no entity 7 in this document")
    # from a document made in code: no line, the path still there
    w = world()
    with pytest.raises(data.DataError) as ei:
        w.load_data({"format": "brightkiln-world", "version": 1,
                     "entities": [{"components": {"Stats": {"hp": "x"}}}]})
    assert ei.value.line == 0 and ei.value.path == "entities[0].components.Stats.hp"
    assert str(ei.value) == "entities[0].components.Stats.hp: expected an integer, found a string"
    # binary: a byte offset
    b = data.dumps_binary({"format": "brightkiln-world", "version": 1, "entities": [{"id": 0}]})
    e = load_err(b, "binary")
    assert e.line == 0 and e.offset > 0 and str(e).startswith(f"byte {e.offset}: entities[0].id: ")
    # bad input before the world is read
    e = load_err('{"format": ', "json")
    assert e.line == 1 and "unexpected end of input" in str(e)


def test_unknown_fields_follow_the_options():
    text = HEAD + '"entities": [{"components": {"Stats": {"hp": 4, "mana": 1}}}]}'
    with data.Document.parse(text, "json") as doc:
        w = world()
        (r,) = w.load_data(doc)
        assert w.get_field(r, "Stats", "hp") == 4
        for kw in ({"strict": True}, {"unknown_fields": "error"}):
            with pytest.raises(data.DataError, match='unknown field "mana"'):
                w.load_data(doc, **kw)
        with pytest.raises(TypeError):
            w.load_data(doc, strict=True, unknown_fields="error")
        with pytest.raises(TypeError):
            w.load_data(doc, strict=1)
    # read_data / load_json are strict unless told otherwise
    with pytest.raises(data.DataError, match='unknown field "mana"'):
        world().load_json(text)
    assert len(world().load_json(text, unknown_fields="ignore")) == 1
    assert len(world().read_data(text, "json", strict=False, unknown_fields="ignore")) == 1
    # from_text reads numbers from strings
    t2 = HEAD + '"entities": [{"components": {"Stats": {"hp": "5"}}}]}'
    v = world()
    (r,) = v.load_json(t2, lenient=True)
    assert v.get_field(r, "Stats", "hp") == 5
    # the world's own keys are checked whatever the options
    with pytest.raises(data.DataError, match='unknown key "kids"'):
        world().load_data(data.loads_json(HEAD + '"entities": [{"kids": []}]}'))


def test_prefabs():
    w = world()
    root = w.spawn()
    w.add(root, "Stats", hp=10, label="ship")
    w.add(root, ecs.Name, name="the root")
    gun = w.spawn()
    w.add(gun, ecs.Name, name="Gun")
    w.add(gun, "Stats", hp=3, target=root)
    w.set_parent(gun, root)
    assert w.prefab_names() == [] and w.prefab_of(root) is None
    w.define_prefab("Ship", root)
    assert w.prefab_names() == ["Ship"] and w.prefab_of(root) == "Ship" and w.prefab_of(gun) is None
    a = w.instantiate("Ship")
    b = w.instantiate("Ship", parent=a)
    assert w.parent(b) == a and w.get_field(a, ecs.Name, "name") == "Ship"
    (agun,) = [c for c in w.children(a) if w.get_field(c, ecs.Name, "name") == "Gun"]
    assert w.get_field(agun, "Stats", "target") == a and w.get_field(agun, "Stats", "hp") == 3
    # an instance's own change survives a redefinition; unchanged fields follow
    w.set(agun, "Stats", hp=99)
    w.set(gun, "Stats", hp=4, label="new")
    w.define_prefab("Ship", root)
    assert w.get(agun, "Stats")["hp"] == 99 and w.get(agun, "Stats")["label"] == "new"
    # a variant
    w.add(a, "Tag", on=True)
    w.define_prefab("Big", a)
    assert w.prefab_of(a) == "Big" and w.prefab_names() == ["Big", "Ship"]
    big = w.instantiate("Big")
    assert w.get(big, "Tag") == {"on": True} and w.prefab_of(big) == "Big"
    with pytest.raises(ValueError, match='prefab "Ship" is used by prefab "Big"'):
        w.remove_prefab("Ship")
    check_round_trip(w)
    # unlink, remove
    assert w.unlink(big) and not w.unlink(big) and w.prefab_of(big) is None
    assert w.remove_prefab("Big") and not w.remove_prefab("Big") and w.prefab_of(a) is None
    assert w.remove_prefab("Ship") and w.prefab_names() == [] and w.alive(b)
    assert "from" not in w.to_text()
    # errors as Rust's
    with pytest.raises(ValueError, match='no prefab "x"'):
        w.instantiate("x")
    with pytest.raises(ValueError, match="a prefab name cannot be empty"):
        w.define_prefab("", a)
    dead = w.spawn()
    w.destroy(dead)
    with pytest.raises(ValueError, match="the entity is not alive"):
        w.define_prefab("D", dead)
    w.define_prefab("Ship", root)
    with pytest.raises(ValueError, match="the parent is not alive"):
        w.instantiate("Ship", dead)
    with pytest.raises(TypeError):
        w.define_prefab(b"Ship", root)
    assert w.prefab_of(dead) is None


def test_world_text_error_columns():
    w = world()
    with pytest.raises(ecs.WorldTextError) as e:
        w.load_text("brightkiln-world 1\nentity #1\n  Nope x=1\n")
    assert e.value.line == 3 and e.value.column == 3 and str(e.value) == f"line 3, column 3: {e.value.message}"
    with pytest.raises(ecs.WorldTextError) as e:
        w.load_text('brightkiln-world 2\nentity "a" from "Ship"\n')
    assert e.value.line == 2 and e.value.column > 1 and 'no prefab "Ship"' in e.value.message
    assert str(ecs.WorldTextError(4, "msg")) == "line 4: msg" and ecs.WorldTextError(4, "msg").column == 0
    with pytest.raises(OSError):
        w.load("/no/such/file")


def test_many_roots():
    w = world()
    for i in range(40):
        w.add(w.spawn(), ecs.Name, name=f"e{i}")
    text = w.to_json()
    v = world()
    v.spawn()
    roots = v.load_json(text)
    assert len(roots) == 40 and roots == v.roots()[1:]
    assert [v.get_field(r, ecs.Name, "name") for r in roots] == [f"e{i}" for i in range(40)]


DEEP = 20_000


def test_deep_world():
    w = world()
    top = prev = w.spawn()
    for _ in range(DEEP - 1):
        e = w.spawn()
        w.set_parent(e, prev)
        prev = e
    w.add(prev, "Stats", hp=7, target=top)
    js, b = w.to_json(), w.write_data("binary")
    for text, fmt in ((js, "json"), (b, "binary")):
        v = world()
        (r,) = v.read_data(text, fmt)
        assert len(v) == DEEP and v.descendants(r)[-1] and v.write_data(fmt) == text
        with pytest.raises(data.DataError, match="deeper than the limit of 256"):
            world().read_data(text, fmt, max_depth=256)
        assert len(world().read_data(text, fmt, max_input=10**9)) == 1  # max_depth stays lifted
    with w.to_data() as d:
        v = world()
        v.load_data(d)
        assert len(v) == DEEP


# ------------------------------------------------------------------ random prefab worlds

def everything(w):
    out, stack = [], list(reversed(w.roots()))
    while stack:
        e = stack.pop()
        out.append(e)
        stack.extend(reversed(w.children(e)))
    return out


EDITS = st.one_of(
    st.tuples(st.just("hp"), st.integers(0, 19), st.integers(-5, 5)),
    st.tuples(st.just("speed"), st.integers(0, 19),
              st.one_of(st.just(-0.0), st.just(0.5), st.just(float("nan")), st.floats(-10, 10, width=32))),
    st.tuples(st.just("target"), st.integers(0, 19), st.integers(0, 19)),
    st.tuples(st.just("remove"), st.integers(0, 19), st.just(0)),
    st.tuples(st.just("tag"), st.integers(0, 19), st.just(0)),
    st.tuples(st.just("look"), st.integers(0, 19), st.tuples(st.floats(-1e6, 1e6, width=32), st.integers(0, 255))),
    st.tuples(st.just("destroy"), st.integers(0, 19), st.just(0)),
    st.tuples(st.just("extra"), st.integers(0, 19), st.just(0)),
    st.tuples(st.just("rename"), st.integers(0, 19), st.integers(0, 3)),
)


def apply(w, ed):
    all_ = everything(w)
    if not all_:
        return
    kind, i, v = ed
    e = all_[i % len(all_)]
    if kind == "hp":
        w.add(e, "Stats", hp=v)
    elif kind == "speed":
        w.add(e, "Stats", speed=v)
    elif kind == "target":
        w.add(e, "Stats", target=all_[v % len(all_)])
    elif kind == "remove":
        w.remove(e, "Stats")
    elif kind == "tag":
        w.add(e, "Tag")
    elif kind == "look":
        x, c = v
        w.add(e, "Look", at=(x, -x / 3.0), tint=(c, 255 - c, c // 2, 255), mood=c % 2, n=c * 1000)
    elif kind == "destroy":
        if len(all_) > 3:
            w.destroy(e)
    elif kind == "extra":
        x = w.spawn()
        w.add(x, ecs.Name, name="X")
        w.set_parent(x, e)
    elif v == 0:
        w.remove(e, ecs.Name)
    else:
        w.add(e, ecs.Name, name=["", "A", "B/C", "[1]"][v])


WORLDS = (st.lists(st.integers(0, 255), max_size=5), st.integers(0, 3), st.lists(EDITS, max_size=12), st.booleans())


@settings(max_examples=60, deadline=None)
@given(*WORLDS)
def test_random_prefab_worlds_round_trip(shape, instances, edits, variant):
    round_trip(shape, instances, edits, variant)


def round_trip(shape, instances, edits, variant):
    with world() as w:
        root = w.spawn()
        w.add(root, "Stats")
        nodes = [root]
        for i, b in enumerate(shape):
            parent = nodes[b % len(nodes)]
            c = w.spawn()
            w.add(c, ecs.Name, name=["A", "B", "A"][i % 3])
            w.set_parent(c, parent)
            if b % 2 == 0:
                w.add(c, "Stats", target=nodes[b % len(nodes)])
            nodes.append(c)
        w.define_prefab("P", root)
        for _ in range(instances):
            w.instantiate("P")
        half = len(edits) // 2
        for ed in edits[:half]:
            apply(w, ed)
        if variant:
            r = next((r for r in w.roots() if w.prefab_of(r) is not None), None)
            if r is not None:
                try:
                    w.define_prefab("Q", r)
                    w.instantiate("Q")
                except ValueError:
                    pass
        for ed in edits[half:]:
            apply(w, ed)
        check_round_trip(w)
