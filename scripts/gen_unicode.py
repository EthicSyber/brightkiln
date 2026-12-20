#!/usr/bin/env python3
"""Writes brightkiln's Unicode tables from the Unicode Character Database (UCD 17.0.0).

    python3 -I scripts/gen_unicode.py <UCD folder> <license.txt>          # write the files
    python3 -I scripts/gen_unicode.py <UCD folder> <license.txt> --check  # compare with the committed ones

<UCD folder> holds the files of https://www.unicode.org/Public/17.0.0/ucd/ (UnicodeData.txt and the rest, with
its emoji/ and auxiliary/ folders); <license.txt> is https://www.unicode.org/license.txt. Python's standard library
only. Written (or checked), relative to the repository:

- src/unicode/tables.rs: the property tables (generated; never edited by hand);
- src/unicode/norm_tables.rs and fold_tables.rs: the normalization and case folding tables (0.36; likewise);
- src/unicode/LICENSE-Unicode.txt and tests/assets/unicode/LICENSE-Unicode.txt: Unicode's license, unchanged;
- tests/assets/unicode/GraphemeBreakTest.txt.gz, LineBreakTest.txt.gz, WordBreakTest.txt.gz and
  NormalizationTest.txt.gz: Unicode's test files, as test data.

Every input file must be the 17.0.0 one (its first line says so). The output is the same on every run: no dates,
the gzip files carry no name and mtime 0. Different zlib builds compress the same text to different bytes, so
`--check` compares the gzip files' contents, and writing them on another machine may change their bytes only.

The tables: one 32-bit record per code point (the fields are listed in tables.rs's header), records shared, then a
three-stage lookup: STAGE1[c >> 8] (u8) picks a block of 32 entries of STAGE2 (u16), STAGE2[.. + (c >> 3 & 31)]
a block of 8 entries of STAGE3 (u16), STAGE3[.. + (c & 7)] the record's index in RECORDS (u32). Identical blocks
are stored once at both levels. Scripts (Scripts.txt, with their ISO 15924 codes from PropertyValueAliases.txt)
do not fit the record: they are a sorted list of ranges, searched by binary search.

The normalization tables (UAX #15, canonical only): NORM1[c >> 6] (u8) picks a block of 64 entries of NORM2 (u16),
each an index in NORM_RECORDS (u32: combining class, quick checks, where the full canonical decomposition is in
DECOMP); COMPOSE holds the primary composites' pairs, sorted. Hangul syllables are left to arithmetic.

The case folding tables (CaseFolding.txt's full folding: the C and F lines; S and T are left out): FOLD1[c >> 6]
(u8) picks a block of 64 entries of FOLD2 (u8), each an index in FOLD_RECORDS (i32), where the low two bits are 0 for
one character (the rest is what to add to the code point) and else how many characters (2 or 3) the rest points at in
FOLD_FULL.
"""
import argparse
import gzip
import hashlib
import os
import re
import sys

VERSION = (17, 0, 0)
N = 0x110000

INPUTS = [
    "UnicodeData.txt",
    "DerivedCoreProperties.txt",
    "EastAsianWidth.txt",
    "LineBreak.txt",
    "emoji/emoji-data.txt",
    "emoji/emoji-variation-sequences.txt",
    "auxiliary/GraphemeBreakProperty.txt",
    "auxiliary/GraphemeBreakTest.txt",
    "auxiliary/LineBreakTest.txt",
    "Scripts.txt",
    "PropertyValueAliases.txt",
    "auxiliary/WordBreakProperty.txt",
    "auxiliary/WordBreakTest.txt",
]

# What norm_tables.rs is made from.
NORM_INPUTS = ["UnicodeData.txt", "CompositionExclusions.txt", "DerivedNormalizationProps.txt"]

# What fold_tables.rs is made from.
FOLD_INPUTS = ["CaseFolding.txt"]

# The test files written beside the tables, gzipped (test data only).
TEST_FILES = ["auxiliary/GraphemeBreakTest.txt", "auxiliary/LineBreakTest.txt", "auxiliary/WordBreakTest.txt",
              "NormalizationTest.txt"]

# General_Category, in the order of `GeneralCategory`'s variants (src/unicode/mod.rs).
GC = ["Lu", "Ll", "Lt", "Lm", "Lo", "Mn", "Mc", "Me", "Nd", "Nl", "No", "Pc", "Pd", "Ps", "Pe", "Pi", "Pf", "Po",
      "Sm", "Sc", "Sk", "So", "Zs", "Zl", "Zp", "Cc", "Cf", "Cs", "Co", "Cn"]
# East_Asian_Width, in the order of `EastAsianWidth`'s variants.
EAW = ["N", "A", "H", "F", "Na", "W"]
# Grapheme_Cluster_Break, in the order of the crate-private `Gcb`.
GCB = ["Other", "CR", "LF", "Control", "Extend", "ZWJ", "Regional_Indicator", "Prepend", "SpacingMark", "L", "V",
       "T", "LV", "LVT"]
# Indic_Conjunct_Break.
INCB = ["None", "Linker", "Consonant", "Extend"]
# Line_Break as brightkiln's rules use it, in the order of the crate-private `Lb` (src/unicode/line.rs): LB1's
# resolution applied (AI, SG and XX are AL; SA is CM when Mn or Mc, else AL; CJ is NS), QU split by General_Category
# (Pi, Pf, other) and OP and CP split by East_Asian_Width (F, W and H are East Asian), as UAX #14 17.0's rules need.
LB = ["BK", "CR", "LF", "NL", "SP", "ZW", "WJ", "GL", "BA", "BB", "B2", "HY", "HH", "CB", "CL", "CP", "CP_EA", "EX",
      "IN", "NS", "OP", "OP_EA", "QU", "QU_Pi", "QU_Pf", "IS", "NU", "PO", "PR", "SY", "AL", "HL", "ID", "EB", "EM",
      "H2", "H3", "JL", "JV", "JT", "RI", "AP", "AK", "AS", "VF", "VI", "CM", "ZWJ"]
# Word_Break, in the order of the crate-private `Wb` (src/unicode/mod.rs).
WB = ["Other", "CR", "LF", "Newline", "Extend", "ZWJ", "Regional_Indicator", "Format", "Katakana", "Hebrew_Letter",
      "ALetter", "Single_Quote", "Double_Quote", "MidNumLet", "MidLetter", "MidNum", "Numeric", "ExtendNumLet",
      "WSegSpace"]
# Scripts that are not a script of their own: they come first, in this order, then the others by ISO 15924 code.
SCRIPT_FIRST = ["Zzzz", "Zyyy", "Zinh"]
# OpenType script tags where the tag is not the ISO 15924 code in lower case. Scripts with two tags give the newer
# (v2) one first. Zzzz, Zyyy and Zinh have none: text in them takes the script of the text around it.
OT_TAGS = {
    "Zzzz": [], "Zyyy": [], "Zinh": [],
    "Hira": ["kana"], "Kana": ["kana"], "Hrkt": ["kana"],
    "Laoo": ["lao "], "Yiii": ["yi  "], "Nkoo": ["nko "], "Vaii": ["vai "],
    "Beng": ["bng2", "beng"], "Deva": ["dev2", "deva"], "Gujr": ["gjr2", "gujr"], "Guru": ["gur2", "guru"],
    "Knda": ["knd2", "knda"], "Mlym": ["mlm2", "mlym"], "Orya": ["ory2", "orya"], "Taml": ["tml2", "taml"],
    "Telu": ["tel2", "telu"], "Mymr": ["mym2", "mymr"],
}

# Cell width of one code point: 0, 1, 2, or 3 for "1, or 2 where ambiguous characters are wide".
WIDTH_AMBIGUOUS = 3

# Record layout (bit offset, width). Keep in step with src/unicode/mod.rs.
FIELDS = [
    ("gc", 0, 5),
    ("eaw", 5, 3),
    ("gcb", 8, 4),
    ("incb", 12, 2),
    ("width", 14, 2),
    ("ext_pict", 16, 1),
    ("vs", 17, 1),       # has emoji variation sequences (emoji-variation-sequences.txt)
    ("ignorable", 18, 1),  # Default_Ignorable_Code_Point
    ("lb", 19, 6),
    ("wb", 25, 5),
]

STAGE1_SHIFT = 8
STAGE2_BITS = 5
STAGE3_BITS = 3


def read_bytes(path):
    with open(path, "rb") as f:
        return f.read()


def check_version(name, text):
    first = text.split("\n", 1)[0]
    if name == "UnicodeData.txt":
        return  # no header; checked through the other files
    want = "-%d.%d.%d.txt" % VERSION
    base = os.path.basename(name)
    if base.startswith("emoji-"):
        # emoji-data.txt and emoji-variation-sequences.txt name no version on line 1; their header has it.
        if ("Version: %d.%d" % VERSION[:2]) not in text[:600] and ("%d.%d.%d" % VERSION) not in text[:600]:
            sys.exit("%s: not the %d.%d.%d file" % ((name,) + VERSION))
        return
    if want not in first:
        sys.exit("%s: first line %r is not the %d.%d.%d file" % ((name, first) + VERSION))


def parse_ranges(text):
    """Yields (first, last, fields) for every data line, and the @missing lines as (first, last, fields, True)."""
    missing, rows = [], []
    for line in text.split("\n"):
        m = re.match(r"#\s*@missing:\s*([0-9A-Fa-f]+)\.\.([0-9A-Fa-f]+)\s*;\s*(.*)$", line)
        if m:
            fields = [f.strip() for f in m.group(3).split("#")[0].split(";")]
            missing.append((int(m.group(1), 16), int(m.group(2), 16), fields))
            continue
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        fields = [f.strip() for f in line.split(";")]
        first, _, last = fields[0].partition("..")
        a = int(first, 16)
        rows.append((a, int(last, 16) if last else a, fields[1:]))
    return missing, rows


def fill_enum(text, values, default):
    """A per-code-point list of indexes into `values`, from a file of `range ; value` lines and its @missing
    defaults (applied in file order, then the data lines)."""
    index = {v: i for i, v in enumerate(values)}
    out = [index[default]] * N
    missing, rows = parse_ranges(text)
    for a, b, f in missing:
        out[a:b + 1] = [index[f[0]]] * (b - a + 1)
    for a, b, f in rows:
        out[a:b + 1] = [index[f[0]]] * (b - a + 1)
    return out


def binary_property(text, name):
    """Code points with property `name` in a file of `range ; property` lines (or `range ; prop ; value`)."""
    out = bytearray(N)
    for a, b, f in parse_ranges(text)[1]:
        if f[0] == name and len(f) == 1:
            out[a:b + 1] = b"\x01" * (b - a + 1)
    return out


def general_categories(text):
    index = {v: i for i, v in enumerate(GC)}
    out = [index["Cn"]] * N
    pending = None
    for line in text.split("\n"):
        if not line:
            continue
        f = line.split(";")
        c, name, gc = int(f[0], 16), f[1], index[f[2]]
        if name.endswith(", First>"):
            pending = c
        elif name.endswith(", Last>"):
            out[pending:c + 1] = [gc] * (c + 1 - pending)
            pending = None
        else:
            out[c] = gc
    return out


def line_break_class(raw, gc, eaw):
    """The class `LB` lists for one code point, from its Line_Break value."""
    if raw in ("AI", "SG", "XX"):
        raw = "AL"
    elif raw == "SA":
        raw = "CM" if GC[gc] in ("Mn", "Mc") else "AL"
    elif raw == "CJ":
        raw = "NS"
    elif raw == "QU" and GC[gc] in ("Pi", "Pf"):
        raw = "QU_" + GC[gc]
    elif raw in ("OP", "CP") and EAW[eaw] in ("F", "W", "H"):
        raw += "_EA"
    return LB.index(raw)


def cell_width(c, gc, eaw, gcb, ignorable):
    """Cell width of one code point (see `char_width` in src/unicode/width.rs, whose docs list these rules)."""
    g = GC[gc]
    if g == "Cc":
        return 0
    if c == 0x00AD:
        return 1  # soft hyphen: shown where it ends a line, so one cell, as wcwidth gives it
    if c == 0x115F:
        return 2  # Hangul choseong filler: starts a syllable, which is wide
    if ignorable:
        return 0
    if g in ("Mn", "Me"):
        return 0
    if g == "Cf" and GCB[gcb] != "Prepend":
        return 0  # format characters, but not prepended concatenation marks (U+0600..U+0605 and others), shown
    if GCB[gcb] in ("V", "T"):
        return 0  # Hangul medial vowels and final consonants join the syllable before them
    e = EAW[eaw]
    if e in ("W", "F"):
        return 2
    if e == "A":
        return WIDTH_AMBIGUOUS
    return 1


def read_inputs(ucd):
    raw, texts = {}, {}
    for name in dict.fromkeys(INPUTS + NORM_INPUTS + FOLD_INPUTS + TEST_FILES):
        raw[name] = read_bytes(os.path.join(ucd, name))
        texts[name] = raw[name].decode("utf-8")
        check_version(name, texts[name])
    return raw, texts


def build(texts):
    gc = general_categories(texts["UnicodeData.txt"])
    eaw = fill_enum(texts["EastAsianWidth.txt"], EAW, "N")
    gcb = fill_enum(texts["auxiliary/GraphemeBreakProperty.txt"], GCB, "Other")
    lb_raw = ["XX"] * N
    missing, rows = parse_ranges(texts["LineBreak.txt"])
    for a, b, f in missing + rows:
        lb_raw[a:b + 1] = [f[0]] * (b - a + 1)
    incb = [0] * N
    for a, b, f in parse_ranges(texts["DerivedCoreProperties.txt"])[1]:
        if f[0] == "InCB":
            incb[a:b + 1] = [INCB.index(f[1])] * (b - a + 1)
    ignorable = binary_property(texts["DerivedCoreProperties.txt"], "Default_Ignorable_Code_Point")
    ext_pict = binary_property(texts["emoji/emoji-data.txt"], "Extended_Pictographic")
    vs = bytearray(N)
    for line in texts["emoji/emoji-variation-sequences.txt"].split("\n"):
        line = line.split("#", 1)[0].strip()
        if line:
            seq = line.split(";")[0].split()
            vs[int(seq[0], 16)] = 1

    wb = fill_enum(texts["auxiliary/WordBreakProperty.txt"], WB, "Other")
    scripts, script_ranges = script_table(texts["Scripts.txt"], texts["PropertyValueAliases.txt"])

    values = {}
    records = []
    per_cp = [0] * N
    for c in range(N):
        fields = {
            "gc": gc[c], "eaw": eaw[c], "gcb": gcb[c], "incb": incb[c],
            "width": cell_width(c, gc[c], eaw[c], gcb[c], ignorable[c]),
            "ext_pict": ext_pict[c], "vs": vs[c], "ignorable": ignorable[c],
            "lb": line_break_class(lb_raw[c], gc[c], eaw[c]),
            "wb": wb[c],
        }
        rec = 0
        for name, shift, width in FIELDS:
            assert fields[name] < (1 << width)
            rec |= fields[name] << shift
        i = values.get(rec)
        if i is None:
            i = values[rec] = len(records)
            records.append(rec)
        per_cp[c] = i
    assert len(records) <= 0x10000

    b3 = 1 << STAGE3_BITS
    blocks3, stage2_flat = {}, []
    for s in range(0, N, b3):
        key = tuple(per_cp[s:s + b3])
        stage2_flat.append(blocks3.setdefault(key, len(blocks3)))
    b2 = 1 << STAGE2_BITS
    blocks2, stage1 = {}, []
    for s in range(0, len(stage2_flat), b2):
        key = tuple(stage2_flat[s:s + b2])
        stage1.append(blocks2.setdefault(key, len(blocks2)))
    assert len(stage1) == N >> STAGE1_SHIFT
    assert len(blocks2) <= 0x100 and len(blocks3) <= 0x10000
    stage2 = [i for block in blocks2 for i in block]
    stage3 = [i for block in blocks3 for i in block]
    return stage1, stage2, stage3, records, scripts, script_ranges


# Hangul syllables (composed and decomposed by arithmetic; the Unicode Standard, 3.12).
HANGUL = range(0xAC00, 0xAC00 + 11172)

# A NORM_RECORDS entry's fields (bit offset, width). Keep in step with src/unicode/norm.rs.
NORM_FIELDS = [
    ("ccc", 0, 8),    # Canonical_Combining_Class
    ("nfc_no", 8, 1),     # NFC_Quick_Check=No
    ("nfc_maybe", 9, 1),  # NFC_Quick_Check=Maybe: may compose with what comes before
    ("len", 10, 3),   # characters in the full canonical decomposition (0: it has none, or is a Hangul syllable)
    ("at", 13, 16),   # where it starts in DECOMP
]
NORM_BITS = 6


def normalization(texts):
    """(stage 1, stage 2, records, decompositions, composition pairs) for norm_tables.rs."""
    ccc, canon = [0] * N, {}
    for line in texts["UnicodeData.txt"].split("\n"):
        f = line.split(";")
        if len(f) < 6:
            continue
        c = int(f[0], 16)
        ccc[c] = int(f[3])
        if f[5] and not f[5].startswith("<"):
            canon[c] = [int(x, 16) for x in f[5].split()]
    assert not any(c in HANGUL for c in canon)

    def full(c):
        return [y for x in canon[c] for y in full(x)] if c in canon else [c]

    excluded = {a for a, b, _ in parse_ranges(texts["CompositionExclusions.txt"])[1]}
    nfc, full_excluded = {}, set()
    for a, b, f in parse_ranges(texts["DerivedNormalizationProps.txt"])[1]:
        if f[0] == "NFC_QC":
            nfc.update((c, f[1]) for c in range(a, b + 1))
        elif f[0] == "Full_Composition_Exclusion":
            full_excluded.update(range(a, b + 1))
    # The derived set is the listed one, singletons and non-starter decompositions.
    derived = excluded | {c for c, d in canon.items() if len(d) == 1 or ccc[c] or ccc[d[0]]}
    assert derived == full_excluded, "Full_Composition_Exclusion differs from what it derives from"
    pairs = sorted((d[0], d[1], c) for c, d in canon.items() if c not in full_excluded)
    assert len({p[:2] for p in pairs}) == len(pairs)
    # What src/unicode/norm.rs counts on: a character that composes with one before it is NFC_QC=Maybe (with Hangul's V
    # and T; the other Maybe characters decompose to one first); a starter with NFC_QC=Yes starts with one when
    # decomposed.
    maybe = {c for c, v in nfc.items() if v == "M"}
    seconds = {b for _, b, _ in pairs} | set(range(0x1161, 0x1176)) | set(range(0x11A8, 0x11C3))
    assert seconds <= maybe and all(full(c)[0] in maybe for c in maybe - seconds)
    assert {c for c, v in nfc.items() if v == "N"} == full_excluded
    for c in canon:
        if ccc[c] == 0 and c not in nfc:
            d = full(c)[0]
            assert ccc[d] == 0 and d not in nfc, "%X" % c

    decomp, places = [], {}
    values, records, per_cp = {}, [], []
    for c in range(N):
        d = full(c) if c in canon else []
        at = 0
        if d:
            assert len(d) < 8
            key = tuple(d)
            if key not in places:
                places[key] = len(decomp)
                decomp.extend(d)
            at = places[key]
        fields = {"ccc": ccc[c], "nfc_no": nfc.get(c) == "N", "nfc_maybe": nfc.get(c) == "M", "len": len(d), "at": at}
        rec = 0
        for name, shift, width in NORM_FIELDS:
            assert fields[name] < (1 << width)
            rec |= int(fields[name]) << shift
        if rec not in values:
            values[rec] = len(records)
            records.append(rec)
        per_cp.append(values[rec])
    assert records[0] == 0 and len(records) <= 0x10000
    last = max(c for c in range(N) if per_cp[c])
    size = 1 << NORM_BITS
    blocks, stage1 = {}, []
    for s in range(0, (last | size - 1) + 1, size):
        stage1.append(blocks.setdefault(tuple(per_cp[s:s + size]), len(blocks)))
    assert len(blocks) <= 0x100, len(blocks)
    return stage1, [i for b in blocks for i in b], records, decomp, pairs


def folding(texts):
    """(stage 1, stage 2, records, full foldings) for fold_tables.rs."""
    records, values, full, per_cp = [0], {0: 0}, [], [0] * N
    seen = {}
    for a, b, f in parse_ranges(texts["CaseFolding.txt"])[1]:
        if f[0] not in ("C", "F"):
            continue
        assert a == b and a not in seen
        to = seen[a] = [int(x, 16) for x in f[1].split()]
        if f[0] == "C":
            assert len(to) == 1
            rec = (to[0] - a) * 4
        else:
            assert 2 <= len(to) <= 3
            rec = len(full) * 4 | len(to)
            full.extend(to)
        if rec not in values:
            values[rec] = len(records)
            records.append(rec)
        per_cp[a] = values[rec]
    # Folded text folds to itself.
    assert not any(c in seen for to in seen.values() for c in to)
    assert len(records) <= 0x100, len(records)
    size = 1 << NORM_BITS
    blocks, stage1 = {}, []
    for s in range(0, (max(seen) | size - 1) + 1, size):
        stage1.append(blocks.setdefault(tuple(per_cp[s:s + size]), len(blocks)))
    assert len(blocks) <= 0x100
    return stage1, [i for b in blocks for i in b], records, full


def fold_tables_rs(raw, stage1, stage2, records, full):
    size = len(stage1) + len(stage2) + 4 * (len(records) + len(full))
    return "\n".join(head_rs(raw, FOLD_INPUTS) + [
        "// Full case folding (the C and F lines). Lookup: FOLD1[c >> 6] -> block of 64 in FOLD2; FOLD2[block * 64 +",
        "// (c & 63)] -> FOLD_RECORDS; code points past FOLD1's end fold to themselves. A record's low two bits are 0",
        "// for one character (the rest is added to the code point), else the number of characters the rest points at",
        "// in FOLD_FULL. %d records, %d blocks, %d bytes in all." % (len(records), len(stage2) >> NORM_BITS, size),
        "",
        array("FOLD1", "u8", stage1, 32),
        "",
        array("FOLD2", "u8", stage2, 32),
        "",
        array("FOLD_RECORDS", "i32", records, 16),
        "",
        array("FOLD_FULL", "u32", full, 16),
        "",
    ])


def head_rs(raw, inputs):
    """A generated file's first lines: where its data comes from."""
    return [
        "// Generated by scripts/gen_unicode.py from the Unicode Character Database %d.%d.%d; do not edit." % VERSION,
        "//",
        "// Data derived from the Unicode Character Database, Copyright (c) 1991-2026 Unicode, Inc., under the",
        "// Unicode License v3 (LICENSE-Unicode.txt beside this file).",
        "//",
        "// Inputs (SHA-256):",
    ] + ["//   %s  %s" % (hashlib.sha256(raw[name]).hexdigest(), name) for name in inputs] + ["//"]


def norm_tables_rs(raw, stage1, stage2, records, decomp, pairs):
    size = len(stage1) + 2 * len(stage2) + 4 * (len(records) + len(decomp) + 3 * len(pairs))
    return "\n".join(head_rs(raw, NORM_INPUTS) + [
        "// One u32 record per code point, fields (name offset:width):",
        "//   " + ", ".join("%s %d:%d" % f for f in NORM_FIELDS) + ".",
        "// Lookup: NORM1[c >> 6] -> block of 64 in NORM2; NORM2[block * 64 + (c & 63)] -> NORM_RECORDS; code points",
        "// past NORM1's end have record 0 (a starter with no decomposition). %d records, %d blocks; %d code points in"
        % (len(records), len(stage2) >> NORM_BITS, len(decomp)),
        "// DECOMP; %d pairs; %d bytes in all." % (len(pairs), size),
        "",
        array("NORM1", "u8", stage1, 32),
        "",
        array("NORM2", "u16", stage2, 32),
        "",
        array("NORM_RECORDS", "u32", records, 16),
        "",
        "/// The full canonical decompositions, one after another.",
        array("DECOMP", "u32", decomp, 16),
        "",
        "/// The primary composites, sorted: (first, second, composed).",
        array("COMPOSE", "(u32, u32, u32)", ["(%d, %d, %d)" % p for p in pairs], 6),
        "",
    ])


def script_table(scripts_txt, aliases_txt):
    """The scripts (ISO code, long name, OpenType tags) in brightkiln's order, and the code points' scripts as
    sorted ranges: each a u32 of `start << 8 | script index`, a range running to the next one's start."""
    long_to_iso, names = {}, {}
    for line in aliases_txt.split("\n"):
        f = [x.strip() for x in line.split("#", 1)[0].split(";")]
        if len(f) >= 3 and f[0] == "sc":
            long_to_iso[f[2]] = f[1]
            names[f[1]] = f[2]
    order = SCRIPT_FIRST + sorted(c for c in names if c not in SCRIPT_FIRST)
    assert len(order) <= 256
    index = {c: i for i, c in enumerate(order)}
    per_cp = [0] * N
    missing, rows = parse_ranges(scripts_txt)
    for a, b, f in missing + rows:
        per_cp[a:b + 1] = [index[long_to_iso[f[0]]]] * (b - a + 1)
    ranges = []
    for c in range(N):
        if c == 0 or per_cp[c] != per_cp[c - 1]:
            ranges.append(c << 8 | per_cp[c])
    scripts = []
    for code in order:
        tags = OT_TAGS.get(code, [code.lower()])
        assert all(len(t) == 4 for t in tags) and len(tags) <= 2
        scripts.append((code, names[code], tags))
    return scripts, ranges


def tag_bytes(t):
    return "*b\"%s\"" % t if t else "[0; 4]"


def array(name, ty, values, per_line):
    lines = ["pub(crate) static %s: [%s; %d] = [" % (name, ty, len(values))]
    for s in range(0, len(values), per_line):
        lines.append("    " + ", ".join(str(v) for v in values[s:s + per_line]) + ",")
    lines.append("];")
    return "\n".join(lines)


def tables_rs(raw, stage1, stage2, stage3, records, scripts, script_ranges):
    size = len(stage1) + 2 * len(stage2) + 2 * len(stage3) + 4 * len(records)
    script_size = 4 * len(script_ranges) + 12 * len(scripts)
    head = head_rs(raw, INPUTS)
    head += [
        "// One u32 record per code point, fields (name offset:width):",
        "//   " + ", ".join("%s %d:%d" % f for f in FIELDS) + ".",
        "// Lookup: STAGE1[c >> 8] -> block of 32 in STAGE2; STAGE2[block * 32 + (c >> 3 & 31)] -> block of 8 in",
        "// STAGE3; STAGE3[block * 8 + (c & 7)] -> RECORDS. %d records, %d and %d blocks, %d bytes in all."
        % (len(records), len(stage2) >> STAGE2_BITS, len(stage3) >> STAGE3_BITS, size),
        "// Scripts: SCRIPT_RANGES holds `start << 8 | script` sorted by start, each range running to the next one's",
        "// start; %d ranges and %d scripts, %d bytes (without the names)." % (len(script_ranges), len(scripts),
                                                                          script_size),
        "",
        "/// The UCD version of these tables.",
        "pub(crate) static VERSION: (u8, u8, u8) = (%d, %d, %d);" % VERSION,
        "",
        "/// General_Category short names, in `GeneralCategory`'s order.",
        "#[cfg(test)]",
        "pub(crate) static GC_NAMES: [&str; %d] = [%s];" % (len(GC), ", ".join('"%s"' % g for g in GC)),
        "",
        "/// East_Asian_Width short names, in `EastAsianWidth`'s order.",
        "#[cfg(test)]",
        "pub(crate) static EAW_NAMES: [&str; %d] = [%s];" % (len(EAW), ", ".join('"%s"' % e for e in EAW)),
        "",
        "/// Grapheme_Cluster_Break names, in `Gcb`'s order.",
        "#[cfg(test)]",
        "pub(crate) static GCB_NAMES: [&str; %d] = [%s];" % (len(GCB), ", ".join('"%s"' % g for g in GCB)),
        "",
        "/// Line break class names, in `Lb`'s order.",
        "#[cfg(test)]",
        "pub(crate) static LB_NAMES: [&str; %d] = [%s];" % (len(LB), ", ".join('"%s"' % v for v in LB)),
        "",
        "/// Word_Break names, in `Wb`'s order.",
        "#[cfg(test)]",
        "pub(crate) static WB_NAMES: [&str; %d] = [%s];" % (len(WB), ", ".join('"%s"' % v for v in WB)),
        "",
        "/// Each script's ISO 15924 code.",
        "pub(crate) static SCRIPT_CODES: [[u8; 4]; %d] = [" % len(scripts),
    ] + ["    *b\"%s\"," % code for code, _, _ in scripts] + [
        "];",
        "",
        "/// Each script's Unicode name.",
        "pub(crate) static SCRIPT_NAMES: [&str; %d] = [" % len(scripts),
    ] + ["    \"%s\"," % name for _, name, _ in scripts] + [
        "];",
        "",
        "/// Each script's OpenType tags: the one to try first and an older one (zeros where there is none).",
        "pub(crate) static SCRIPT_TAGS: [[[u8; 4]; 2]; %d] = [" % len(scripts),
    ] + ["    [%s, %s]," % (tag_bytes(t[0] if t else None), tag_bytes(t[1] if len(t) > 1 else None))
         for _, _, t in scripts] + [
        "];",
        "",
        array("SCRIPT_RANGES", "u32", script_ranges, 12),
        "",
        array("STAGE1", "u8", stage1, 32),
        "",
        array("STAGE2", "u16", stage2, 32),
        "",
        array("STAGE3", "u16", stage3, 32),
        "",
        array("RECORDS", "u32", records, 16),
        "",
    ]
    return "\n".join(head)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("ucd", help="the UCD 17.0.0 folder (UnicodeData.txt, emoji/, auxiliary/)")
    ap.add_argument("license", help="Unicode's license.txt (plain text)")
    ap.add_argument("--check", action="store_true", help="compare with the committed files instead of writing")
    args = ap.parse_args()
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

    with open(args.license, "rb") as f:
        license_bytes = f.read()
    if not license_bytes.startswith(b"UNICODE LICENSE V3"):
        sys.exit("%s: not Unicode's plain-text license (it must start with UNICODE LICENSE V3)" % args.license)

    raw, texts = read_inputs(args.ucd)
    stage1, stage2, stage3, records, scripts, script_ranges = build(texts)
    norm = normalization(texts)
    fold = folding(texts)
    outputs = {
        "src/unicode/tables.rs": tables_rs(raw, stage1, stage2, stage3, records, scripts,
                                           script_ranges).encode("utf-8"),
        "src/unicode/norm_tables.rs": norm_tables_rs(raw, *norm).encode("utf-8"),
        "src/unicode/fold_tables.rs": fold_tables_rs(raw, *fold).encode("utf-8"),
        "src/unicode/LICENSE-Unicode.txt": license_bytes,
        "tests/assets/unicode/LICENSE-Unicode.txt": license_bytes,
    }
    for name in TEST_FILES:
        outputs["tests/assets/unicode/%s.gz" % os.path.basename(name)] = gzip.compress(raw[name], compresslevel=9,
                                                                                        mtime=0)

    failed = False
    for rel, data in outputs.items():
        path = os.path.join(root, rel)
        if args.check:
            try:
                with open(path, "rb") as f:
                    have = f.read()
                if rel.endswith(".gz"):
                    # Compare what the files hold: zlib builds (Apple's zlib, zlib-ng) compress the same text to
                    # different bytes.
                    same = gzip.decompress(have) == gzip.decompress(data)
                else:
                    same = have == data
            except (OSError, EOFError, gzip.BadGzipFile):
                same = False
            print("%s %s" % ("same" if same else "DIFFERS", rel))
            failed |= not same
        else:
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "wb") as f:
                f.write(data)
            print("wrote %s (%d bytes)" % (rel, len(data)))
    size = len(stage1) + 2 * len(stage2) + 2 * len(stage3) + 4 * len(records)
    print("tables: %d records, %d + %d blocks, %d bytes" % (len(records), len(stage2) >> STAGE2_BITS,
                                                          len(stage3) >> STAGE3_BITS, size))
    if failed:
        sys.exit(1)


if __name__ == "__main__":
    main()
