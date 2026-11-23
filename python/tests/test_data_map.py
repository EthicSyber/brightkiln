"""brightkiln.data mapping (from_data / to_data and the format shortcuts) and ECS components as data."""
import dataclasses
import enum
import math
import typing
from decimal import Decimal
from typing import Any, Dict, FrozenSet, List, NamedTuple, Optional, Set, Tuple

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

from brightkiln import data, ecs


class Level(enum.Enum):
    EASY = "easy"
    HARD = "hard"


class Prio(enum.IntEnum):
    LOW = 1
    HIGH = 2


@dataclasses.dataclass
class Stats:
    hp: int
    speed: float = 1.0


@dataclasses.dataclass
class Player:
    name: str
    hp: int = 100
    pos: data.Vec2 = dataclasses.field(default=(0.0, 0.0), metadata={"data": "position"})
    title: Optional[str] = None
    seen: int = dataclasses.field(default=0, metadata={"data_skip": True})
    tint: data.Color = (255, 255, 255, 255)
    level: Level = Level.EASY
    tags: List[str] = dataclasses.field(default_factory=list)
    stats: Optional[Stats] = None


@dataclasses.dataclass
class Game:
    players: List[Player]


class Plain:
    __data_names__ = {"max_hp": "max hp"}
    __data_skip__ = {"cache"}
    name: str
    max_hp: int = 10
    cache: Any


class Point(NamedTuple):
    x: int
    y: int = 0


@dataclasses.dataclass
class Tree:
    label: str
    kids: List["Tree"] = dataclasses.field(default_factory=list)


def err(fn):
    with pytest.raises(data.DataError) as e:
        fn()
    return e.value


# ------------------------------------------------------------------ basics

def test_round_trip_and_defaults():
    p = data.from_data(Player, {"name": "Ann", "position": [1, 2.5], "tint": "#ff000080", "level": "hard",
                                "tags": ["a"], "stats": {"hp": 3}})
    assert p == Player("Ann", 100, (1.0, 2.5), None, 0, (255, 0, 0, 128), Level.HARD, ["a"], Stats(3, 1.0))
    out = data.to_data(p)
    assert out == {"name": "Ann", "hp": 100, "position": [1.0, 2.5], "title": None, "tint": "#ff000080",
                   "level": "hard", "tags": ["a"], "stats": {"hp": 3, "speed": 1.0}}
    assert data.from_data(Player, out) == p
    for fmt in ("json", "binary"):
        text = getattr(data, f"to_{fmt}")(p)
        assert getattr(data, f"from_{fmt}")(Player, text) == p
    assert data.from_json(Tree, '{"label": "a", "kids": [{"label": "b"}]}') == Tree("a", [Tree("b")])


def test_plain_class_and_namedtuple():
    v = data.from_data(Plain, {"name": "x", "max hp": 5})
    assert (type(v), v.name, v.max_hp) == (Plain, "x", 5) and not hasattr(v, "cache")
    assert data.from_data(Plain, {"name": "y"}).max_hp == 10
    v.cache = object()
    assert data.to_data(v) == {"name": "x", "max hp": 5}
    assert data.from_data(Point, {"x": 1}) == Point(1, 0)
    assert data.to_data(Point(1, 2)) == {"x": 1, "y": 2}
    assert data.from_data(Tuple[int, str], [1, "a"]) == (1, "a")
    assert data.from_data(Tuple[int, ...], [1, 2]) == (1, 2)
    assert data.from_data(FrozenSet[int], [2, 1]) == frozenset({1, 2})
    assert data.to_data({3, 1, 2}) == [1, 2, 3]
    assert data.from_data(Dict[int, str], {"1": "a", "-2": "b"}) == {1: "a", -2: "b"}
    assert data.to_data({1: "a"}) == {"1": "a"}
    assert data.from_data(Prio, 2) is Prio.HIGH and data.from_data(Prio, "LOW") is Prio.LOW
    assert data.to_data([Prio.HIGH, Level.EASY]) == [2, "easy"]
    assert data.from_data(bytes, "aGk=") == b"hi" and data.from_data(Any, {"a": [1]}) == {"a": [1]}
    assert data.to_data([(1, 2, 3)], List[data.Color]) == ["#010203ff"]


def test_from_text_and_options():
    assert data.from_data(Stats, {"hp": " 7 ", "speed": "2.5"}, lenient=True) == Stats(7, 2.5)
    assert data.from_data(Optional[int], "", from_text=True) is None
    assert data.from_data(str, 1e16, from_text=True) == "1e16"
    assert data.from_data(str, 0.1, from_text=True) == "0.1"
    assert data.from_data(bool, " true", from_text=True) is True
    assert data.from_data(float, "inf", from_text=True) == math.inf
    with pytest.raises(TypeError):
        data.from_data(int, 1, lenient=True, from_text=False)
    with pytest.raises(TypeError):
        data.from_data(int, 1, strict=True, unknown_fields="ignore")
    with pytest.raises(ValueError):
        data.from_data(int, 1, unknown_fields="maybe")
    with pytest.raises(TypeError, match="cannot map type"):
        data.from_data(typing.Union[int, str], 1)
    with pytest.raises(TypeError):
        data.Vec2()


# ------------------------------------------------------------------ errors (the same as Rust's)

@pytest.mark.parametrize("cls,src,opts,msg", [
    (int, "x", {}, "expected an integer, found a string"),
    (int, 1.5, {}, "expected an integer, found a float"),
    (int, True, {}, "expected an integer, found a bool"),
    (int, " lots ", {"from_text": True}, 'expected an integer, found "lots"'),
    (float, Decimal("1e400"), {}, "out of range for f64: 1E+400"),
    (float, "x", {}, "expected a number, found a string"),
    (float, " 1_0", {"from_text": True}, 'expected a number, found " 1_0"'),
    (bool, "yes", {"from_text": True}, 'expected a bool, found "yes"'),
    (str, 5, {}, "expected a string, found an int"),
    (str, 2**70, {}, "expected a string, found a bignum"),
    (None, 0, {}, "expected null, found an int"),
    (bytes, "a", {}, "not valid base64"),
    (bytes, "aGl=", {}, "not valid base64"),
    (bytes, 3, {}, "expected bytes or a base64 string, found an int"),
    (List[int], {}, {}, "expected an array, found an object"),
    (Set[int], [1, 1], {}, "[1]: repeated item"),
    (Tuple[int, int, int], [1, 2], {}, "expected 3 items, found 2"),
    (Tuple[int], [], {}, "expected 1 item, found 0"),
    (Dict[int, int], {"x": 1}, {}, 'expected an integer key, found "x"'),
    (Dict[int, int], data.Pairs([("1", 1), ("01", 2)]), {}, 'repeated key "01"'),
    (Dict[str, int], {"max hp": "x"}, {}, '["max hp"]: expected an integer, found a string'),
    (Level, "purple", {}, '"purple" is not one of: easy, hard'),
    (Level, 3, {}, "expected a string, found an int"),
    (Prio, 7, {}, "7 is not one of: 1, 2"),
    (Stats, {}, {}, 'missing field "hp"'),
    (Stats, [], {}, "expected an object, found an array"),
    (Stats, {"hp": 1, "x": 2}, {"strict": True}, 'unknown field "x"'),
    (Game, {"players": [{"name": "a"}, {"name": "b", "hp": "x"}]}, {},
     "players[1].hp: expected an integer, found a string"),
    (data.Vec2, [1], {}, "expected 2 items, found 1"),
    (data.Vec2, {"x": 1}, {}, 'missing field "y"'),
    (data.Vec2, "x", {}, "expected a vec2 ([x, y]), found a string"),
    (data.Color, "red", {}, 'expected a color ("#rrggbbaa" or [r, g, b, a]), found "red"'),
    (data.Color, [1, 2], {}, "expected 3 or 4 items, found 2"),
    (data.Color, [1, 2, 300], {}, "[2]: out of range for u8: 300"),
    (data.Color, 5, {}, 'expected a color ("#rrggbbaa" or [r, g, b, a]), found an int'),
])
def test_plain_errors(cls, src, opts, msg):
    e = err(lambda: data.from_data(cls, src, **opts))
    assert str(e) == msg and e.line == 0


def test_positions_from_text():
    e = err(lambda: data.from_json(Game, '{"players": [\n {"name": "a"},\n {"name": "b", "hp": "x"}]}'))
    assert (str(e), e.path, e.message) == ('line 3, column 22: players[1].hp: expected an integer, found a string',
                                          "players[1].hp", "expected an integer, found a string")
    e = err(lambda: data.from_json(Stats, '{"hp": 1,\n  "zz": 2}', strict=True))
    assert str(e) == 'line 2, column 9: unknown field "zz"'
    e = err(lambda: data.from_json(Game, '{"players": [\n  {"hp": 1}]}'))
    assert str(e) == 'line 2, column 3: players[0]: missing field "name"'
    e = err(lambda: data.from_binary(Stats, data.dumps_binary({"hp": "x"})))
    assert e.line == 0 and e.offset > 0 and str(e).startswith("byte ")
    with data.Document.parse('{"a": {"hp": true}}', "json") as doc:
        e = err(lambda: data.from_data(Stats, doc.root["a"]))
        assert str(e) == "line 1, column 14: hp: expected an integer, found a bool"


# ------------------------------------------------------------------ XML in place

@dataclasses.dataclass
class Unit:
    id: int
    name: str
    tags: List[str] = dataclasses.field(default_factory=list)
    pos: Optional[data.Vec2] = None
    stats: Optional[Stats] = None
    note: Optional[str] = dataclasses.field(default=None, metadata={"data": "#text"})


def test_xml_in_place():
    u = data.from_xml(Unit, '<unit id="3"><name>Bo</name><tag/><tags>a</tags><tags>b</tags>'
                            '<pos x="1" y="2"/><stats hp="4"/></unit>')
    assert u == Unit(3, "Bo", ["a", "b"], (1.0, 2.0), Stats(4), None)
    assert data.from_xml(Unit, '<u id="1" name="n">hello</u>').note == "hello"
    assert data.from_xml(Unit, '<u id="1" name="n"><pos>1</pos><pos>2</pos></u>').pos == (1.0, 2.0)
    assert data.from_xml(Dict[str, int], '<m a="1"><b>2</b></m>') == {"a": 1, "b": 2}
    assert data.from_xml(Stats, '<s hp="1"/>') == Stats(1, 1.0)
    e = err(lambda: data.from_xml(Unit, '<u id="1" name="a">\n<name>b</name></u>'))
    assert str(e) == 'line 2, column 1: name: "name" is both an attribute and a child element'
    e = err(lambda: data.from_xml(Unit, '<u id="1"><name>a</name>\n<name>b</name></u>'))
    assert str(e) == 'line 2, column 1: name: expected one <name> element, found 2'
    e = err(lambda: data.from_xml(Unit, '<u id="x" name="a"/>'))
    assert str(e) == 'line 1, column 4: id: expected an integer, found "x"'
    e = err(lambda: data.from_xml(Unit, '<u id="1" name="a" size="2"/>', strict=True))
    assert str(e) == 'line 1, column 20: unknown field "size"'
    e = err(lambda: data.from_xml(Stats, '<s hp="1">text</s>', strict=True))
    assert str(e) == 'line 1, column 11: unknown field "#text"'
    e = err(lambda: data.from_xml(Unit, '<u name="a"><id><x/></id></u>'))
    assert str(e) == 'line 1, column 13: id: expected an integer, found an element'


def test_to_xml():
    u = Unit(3, "Bo", ["a", "b"], (1.0, 2.5), Stats(4), "hi")
    text = data.to_xml(u, "unit")
    assert text == ('<unit id="3" name="Bo"><tags>a</tags><tags>b</tags><pos>1.0</pos><pos>2.5</pos>'
                    '<stats hp="4" speed="1.0"/>hi</unit>')
    assert data.from_xml(Unit, text) == u
    assert data.from_xml(Unit, data.to_xml(u, "unit", pretty=True)) == u
    assert data.to_xml({"v": math.nan, "b": b"hi"}, "x") == '<x v="NaN" b="aGk="/>'
    with pytest.raises(data.DataError, match="an array cannot be written"):
        data.to_xml([1], "x")
    e = err(lambda: data.to_xml({"a b": 1}, "x"))
    assert str(e) == '"a b" is not a valid XML name'
    e = err(lambda: data.to_xml({"k": [[1]]}, "x"))
    assert str(e) == '"k": an array in an array cannot be written as elements'


def test_csv():
    @dataclasses.dataclass
    class Row:
        name: str
        hp: int
        alive: bool = True
        note: Optional[str] = None

    rows = [Row("a", 1, False, None), Row("b", 2, True, "x")]
    text = data.to_csv(rows)
    assert data.from_csv(List[Row], text, header=True) == rows
    e = err(lambda: data.from_csv(List[Row], "name,hp\na,1\nb,x\n", header=True))
    assert str(e) == 'line 3, column 3: [1].hp: expected an integer, found "x"'


# Floats exactly halfway between two shortest decimal forms (Python's repr and Rust break the tie differently).
TIES = [
    "-0x1.761e20bbe00edp+50",
    "0x1.7a22b86eaf725p+50",
    "0x1.fa08441d43c20p+43",
    "0x1.1074febfe3465p+50",
    "0x1.750f7f030bba8p+46",
    "0x1.6b8574adf8522p+49",
    "-0x1.3378f6738ec10p+44",
    "-0x1.0b59a2952f342p+49",
    "0x1.13b214a24272dp+50",
    "-0x1.9d7140c1da8a8p+46",
    "0x1.07a0b3f58f0b9p+50",
    "0x1.2a080c6a25c94p+47",
    "-0x1.9fe26f6100691p+50",
    "0x1.3a8b7d9ce7212p+49",
    "0x1.5d1a015248521p+50",
    "0x1.079bbcd84b814p+47",
    "-0x1.2b39d12ee23f4p+47",
    "-0x1.48d1cd470f8b4p+47",
    "0x1.e3f5de5964172p+49",
    "-0x1.463da30ea1542p+49",
    "0x1.921773e229050p+44",
    "0x1.21553fefc54d0p+44",
    "-0x1.ddff5ace359d2p+49",
    "-0x1.9d0f7a8679ba2p+49",
    "-0x1.19e70419ac534p+47",
    "-0x1.5f4aef17b04b5p+50",
    "-0x1.e82032767c888p+46",
    "-0x1.8a84932ba6e25p+50",
    "0x1.46c01846442e8p+46",
    "0x1.3edca58250e0ap+49",
    "0x1.cfdff78e3d4bdp+50",
    "0x1.ff445a749fcaap+49",
    "-0x1.b3dc95ef27e68p+46",
    "-0x1.f5721f29ac112p+49",
    "-0x1.20cef40ee1504p+47",
    "0x1.c5d7f1ca0a7bdp+50",
    "0x1.76e76672b3065p+50",
    "0x1.edc7d7436f240p+41",
    "0x1.88252a19b93c2p+49",
    "0x1.4fcf9ec641240p+41",
]


def test_float_text_matches_library():
    for x in [0.1, 1e16, 1e15, 1.5e-7, 1e-4, 1e-5, -0.0, 123456.789, 5e-324, 1.7976931348623157e308, 2.0**60]:
        assert data._ffmt(x) == data.dumps_json(x)
    # exact ties between two shortest forms: Python's repr and the library break them differently
    for h in ["0x1.0000000000002p+49", "-0x1.0000000000002p+49"]:
        x = float.fromhex(h)
        assert data._ffmt(x) == data.dumps_json(x)
    for line in TIES:
        x = float.fromhex(line)
        assert data._ffmt(x) == data.dumps_json(x), line


@settings(max_examples=300, deadline=None)
@given(st.floats(allow_nan=False, allow_infinity=False))
def test_float_text_property(x):
    assert data._ffmt(x) == data.dumps_json(x)


def test_to_data_errors():
    a = []
    a.append(a)
    with pytest.raises(ValueError, match="contains itself"):
        data.to_data(a)
    with pytest.raises(TypeError):
        data.to_data(object())
    with pytest.raises(TypeError):
        data.to_data({(1, 2): 3})
    with pytest.raises(TypeError):
        data.to_data([1], data.Color)


# ------------------------------------------------------------------ property: random shapes round trip

_SCALARS = [
    (int, st.integers(-2**80, 2**80)),
    (float, st.floats(allow_nan=False, allow_infinity=False)),
    (bool, st.booleans()),
    (str, st.text(st.characters(blacklist_categories=("Cs",)), max_size=6)),
    (Optional[int], st.one_of(st.none(), st.integers(-5, 5))),
    (data.Color, st.tuples(*[st.integers(0, 255)] * 4)),
    (Level, st.sampled_from(list(Level))),
]


@st.composite
def shapes(draw, depth=0):
    """A (type, value strategy) pair: scalars, lists, dicts and dataclasses of them."""
    pick = draw(st.integers(0, 3 if depth < 2 else 0))
    if pick == 0:
        return draw(st.sampled_from(_SCALARS))
    t, s = draw(shapes(depth + 1))
    if pick == 1:
        return List[t], st.lists(s, max_size=3)
    if pick == 2:
        return Dict[str, t], st.dictionaries(st.text("abc", min_size=1, max_size=3), s, max_size=3)
    n = draw(st.integers(1, 3))
    parts = [draw(shapes(depth + 1)) for _ in range(n)]
    cls = dataclasses.make_dataclass(f"C{depth}", [(f"f{i}", p[0]) for i, p in enumerate(parts)])
    return cls, st.builds(cls, *[p[1] for p in parts])


@settings(max_examples=150, deadline=None)
@given(st.data())
def test_round_trip_property(d):
    t, s = d.draw(shapes())
    v = d.draw(s)
    assert data.from_data(t, data.to_data(v, t)) == v
    assert data.from_json(t, data.to_json(v, t), strict=True) == v
    assert data.from_binary(t, data.to_binary(v, t)) == v


@dataclasses.dataclass
class XInner:
    a: int
    b: Optional[float] = None


@dataclasses.dataclass
class XOuter:
    n: int
    f: float
    on: bool
    word: str
    level: Level
    tint: data.Color
    maybe: Optional[int]
    nums: List[int]
    inner: XInner
    inners: List[XInner]
    pos: data.Vec2


_WORD = st.text(st.characters(min_codepoint=33, max_codepoint=0x2fff, blacklist_categories=("Cs", "Zs", "Cc")),
                min_size=1, max_size=8)
_F = st.floats(allow_nan=False, allow_infinity=False)
_INNER = st.builds(XInner, st.integers(-2**70, 2**70), st.one_of(st.none(), _F))
_OUTER = st.builds(XOuter, st.integers(-2**70, 2**70), _F, st.booleans(), _WORD, st.sampled_from(list(Level)),
                   st.tuples(*[st.integers(0, 255)] * 4), st.one_of(st.none(), st.integers()),
                   st.lists(st.integers(), max_size=3), _INNER, st.lists(_INNER, max_size=3), st.tuples(_F, _F))


@settings(max_examples=150, deadline=None)
@given(_OUTER, st.booleans())
def test_xml_round_trip_property(v, pretty):
    assert data.from_xml(XOuter, data.to_xml(v, "root", pretty=pretty), strict=True) == v


# ------------------------------------------------------------------ ECS components as data

def _stats(w):
    return w.register("Stats", [("hp", "i32"), ("mode", "enum", ["calm", "angry"]), ("tag", "text"),
                                ("home", "vec2"), ("tint", "color"), ("friend", "entity")])


def test_entity_map():
    with ecs.World() as w, ecs.EntityMap() as m:
        a, b = w.spawn(), w.spawn()
        assert m.insert(a) == 1 and m.insert(b) == 2 and m.insert(a) == 1
        assert m.local(b) == 2 and m.local(12345) is None
        assert m.entity(2) == b and m.entity(9) is None
        c = w.spawn()
        assert m.bind(7, c) and not m.bind(0, c) and not m.bind(8, c)
        assert len(m) == 3 and m.items() == [(1, a), (2, b), (7, c)]
        assert m.insert(w.spawn()) == 8
        assert ecs.EntityMap.live_handles() >= 1
    with pytest.raises(Exception):
        m.insert(a)


def test_component_data():
    with ecs.World() as w, ecs.EntityMap() as m:
        s = _stats(w)
        a, b = w.spawn(), w.spawn()
        w.add(a, s, hp=5, mode="angry", tag="hi", home=(1.5, 2.0), tint=(1, 2, 3, 4), friend=b)
        m.insert(b)
        d = w.component_to_data(a, s, m)
        assert d == {"hp": 5, "mode": "angry", "tag": "hi", "home": [1.5, 2.0], "tint": "#01020304", "friend": 1}
        assert w.component_to_data(a, "Stats")["friend"] is None
        c = w.spawn()
        w.component_from_data(c, s, d, m)
        assert w.get(c, s) == w.get(a, s)
        w.component_from_data(c, s, {"hp": "9"}, lenient=True)
        assert w.get(c, s)["hp"] == 9 and w.get(c, s)["tag"] == "hi"
        with data.Document({"list": []}) as doc:
            n = w.component_to_node(a, s, doc.root["list"], map=m)
            assert n.parent == doc.root["list"] and n.to_python() == d
            k = w.component_to_node(a, s, doc.root, key="stats")
            assert doc.root["stats"] == k
            w.component_to_node(a, s, doc)
            assert doc.to_python()["hp"] == 5
        with data.Document.parse('{"hp": 1,\n "mode": "sleepy"}', "json") as doc:
            e = err(lambda: w.component_from_data(c, s, doc))
            assert str(e) == 'line 2, column 10: mode: "sleepy" is not one of: calm, angry'
            assert (e.line, e.path) == (2, "mode")
        e = err(lambda: w.component_from_data(c, s, {"friend": 7}))
        assert "friend: no entity 7 in this document" in str(e)
        e = err(lambda: w.component_from_data(c, s, {"zz": 1}, strict=True))
        assert 'unknown field "zz"' in str(e)
        with data.Document.parse('<s hp="3" mode="calm"/>', "xml") as doc:
            w.component_from_data(c, s, doc.root[0])
            assert w.get(c, s)["hp"] == 3
        with pytest.raises(ValueError):
            w.component_to_data(c, "Nope")
        with pytest.raises(TypeError):
            w.component_to_data(a, s, map=5)
