// Packs the CSS test suites that brightkiln's tests read.
//
// From css-parsing-tests (dedicated to the public domain with CC0, tests/assets/web/LICENSE-css-parsing-tests.txt) and
// web-platform-tests (BSD 3-Clause License, tests/assets/web/LICENSE-WPT.md).
//
//     node scripts/gen_css_fixtures.js <web-data folder> [--check]
//
// <web-data folder> is what scripts/fetch_web_data.sh packs. web-platform-tests' pages are scripts for a browser. They
// run here against a document that only writes down what it is asked and what the page expects of the answer. A page is
// left at the first thing that document cannot do, such as adding an element. Written, in tests/assets/web:
//
// css_syntax.json.gz: {file: [[input, result]...]}, as css-parsing-tests' README describes the results
// css_selectors.json.gz:
//   "table": dom/nodes/selectors.js: {"html", "xhtml": the pages, "invalid": [selector...],
//     "valid": [[selector, [id...] or null, [context it is not for...]]...]}
//   "parsing": [[page, selector, [ways to write it...] or null for an error]...]
//   "pages": [[page, its HTML, [[what is asked, of which element, selector, answer]...]]...], where an element is null for
//     the document, "#id", or the selector whose first match it is; what is asked is "first", "all", "count",
//     "matches", "closest" or "error"
//   "escapes": [[id, selector, whether it matches]...]
//   "case": {"both", "html", "none": [[selector, [[namespace, name, value]...]]...]}: elements it matches in HTML and
//     XML, in HTML alone, and in neither
//   "lang": [[page, its HTML, [[selector, whether it matches #box]...]]...]
//   "green": [[page, its HTML, [[selector, color]...]]...]: the text in the page's .test must end up green
//   "pairs": [[text, text]...]: tokens that need a comment between them
//   "ranges": [[text, range or null for an error]...]: the unicode-range descriptor
"use strict";
const fs = require("fs"), path = require("path"), vm = require("vm"), zlib = require("zlib");
const folder = process.argv[2], wpt = path.join(folder, "suites/wpt"), out = path.join(__dirname, "../tests/assets/web");
const read = (f) => fs.readFileSync(path.join(wpt, f), "utf8");
const list = (d) => fs.readdirSync(path.join(wpt, d), { withFileTypes: true })
  .flatMap((e) => (e.isDirectory() ? list(`${d}/${e.name}`) : [`${d}/${e.name}`])).sort();
const scripts = (html) => [...html.matchAll(/<script(?:\s+type="?text\/javascript"?)?>([\s\S]*?)<\/script>/g)].map((m) => m[1]);
const lone = (s) => /[\ud800-\udbff](?![\udc00-\udfff])|(?<![\ud800-\udbff])[\udc00-\udfff]/.test(s);

// ---- css-parsing-tests

const syntax = {};
for (const name of ["An+B", "blocks_contents", "component_value_list", "declaration_list", "one_component_value",
  "one_declaration", "one_rule", "rule_list", "stylesheet", "stylesheet_bytes"]) {
  const flat = JSON.parse(fs.readFileSync(path.join(folder, "suites/css-parsing-tests", `${name}.json`), "utf8"));
  syntax[name] = [];
  for (let i = 0; i < flat.length; i += 2) syntax[name].push([flat[i], flat[i + 1]]);
}

// ---- The table

const table = vm.runInNewContext(`${read("dom/nodes/selectors.js")};({valid: validSelectors, invalid: invalidSelectors})`);
const data = {
  table: {
    html: read("dom/nodes/ParentNode-querySelector-All-content.html"),
    xhtml: read("dom/nodes/ParentNode-querySelector-All-content.xht"),
    invalid: table.invalid.map((t) => t.selector),
    valid: table.valid.map((t) => [t.selector, t.expect ?? null, t.exclude ?? []]),
  },
  parsing: [], pages: [], escapes: [], case: {}, lang: [], green: [], pairs: [], ranges: [],
};

// ---- Pages that only parse

const ways = (selector, expected) => [expected ?? selector].flat();
for (const file of list("css/selectors/parsing")) {
  if (/tentative/.test(file)) continue;
  const add = (s, e) => data.parsing.push([file, s, e]);
  for (const script of scripts(read(file))) {
    // (what the page asks of a document comes after its tables, and is in "pages")
    vm.runInNewContext(script.replace(/function (assert_\w*selector\w*)\(/g, "function page_$1("), {
      test_valid_selector: (s, e) => add(s, ways(s, e)),
      test_valid_forgiving_selector: (s, e) => add(s, ways(s, e)),
      test_invalid_selector: (s) => add(s, null),
      assert_selector_serializes_to: (s, e) => add(s, [e]),
      assert_invalid_selector: (s) => add(s, null),
      test: () => {},
    });
  }
}
for (const name of ["anb-parsing", "anb-serialization"]) {
  const file = `css/css-syntax/${name}.html`;
  for (const script of scripts(read(file))) {
    vm.runInNewContext(script.replace("function testANB(", "function page_testANB("), {
      testANB: (s, e) => data.parsing.push([file, `:nth-child(${s})`, e === "parse error" ? null : [`:nth-child(${e})`]]),
    });
  }
}
const caseFolder = "css/selectors/attribute-selectors/attribute-case";
const lists = (name, names) => vm.runInNewContext(
  `${scripts(read(`${caseFolder}/${name}.html`)).join("\n").split("var mode")[0]};[${names}]`, { setup: () => {} });
const [valid, invalid] = lists("syntax", "valid, invalid");
for (const s of valid) data.parsing.push([`${caseFolder}/syntax.html`, s, []]);
for (const s of invalid) data.parsing.push([`${caseFolder}/syntax.html`, s, null]);
const [both, html, none] = lists("semantics", "match, matchHTMLOnly, nomatch");
for (const [name, rows] of Object.entries({ both, html, none })) data.case[name] = rows.map(([s, ...attrs]) => [s, attrs]);

const calls = (file, name, record) => {
  for (const script of scripts(read(file))) {
    vm.runInNewContext(script.replace(new RegExp(`function (${Object.keys(record).join("|")})\\(`, "g"), "function page_$1("),
      { ...record, document: { body: {} }, test: () => {} });
  }
};
calls("css/css-syntax/serialize-consecutive-tokens.html", "", { testTokenPairs: (a, b) => data.pairs.push([a, b]) });
calls("css/css-syntax/urange-parsing.html", "", {
  testUrange: (a, b) => data.ranges.push([a, b]), testInvalidUrange: (a) => data.ranges.push([a, null]),
});
const escape = (yes) => (id, selector) => { if (!lone(id) && !lone(selector)) data.escapes.push([id, selector, yes]); };
calls("dom/nodes/ParentNode-querySelector-escapes.html", "", { testMatched: escape(true), testNeverMatched: escape(false) });

// ---- Pages that ask a document

class Unknown extends Error {}
// What a test asks that is not written down here, though it leaves the page as it is
class Skip extends Error {}
const strict = (what, target) => new Proxy(target, {
  get(t, k) {
    if (k in t || typeof k === "symbol" || k === "then") return t[k];
    throw new (/^(getAttribute|dataset|textContent|\d+|asked|map)$/.test(k) ? Skip : Unknown)(`${what}.${String(k)}`);
  },
  set(t, k) { throw new Unknown(`setting ${what}.${String(k)}`); },
});
let partly = 0, skipped = 0;
function run(page) {
  const asked = [];
  let throws = false, left = null;
  const answer = (kind, of) => (selector) => {
    if (typeof selector !== "string") throw new Unknown("a selector that is no text");
    if (throws) { asked.push(["error", of, selector, null]); throw new Error("SyntaxError"); }
    const it = { asked: [kind, of, selector] };
    if (kind === "all") return strict("list", { ...it, length: { asked: ["count", of, selector] } });
    // The first match may itself be asked something.
    return kind === "first" && of === null ? element(selector, it) : it;
  };
  const names = new WeakMap();
  const element = (ref, more = {}) => {
    const e = strict("element", {
      ...more, querySelector: answer("first", ref), querySelectorAll: answer("all", ref), matches: answer("matches", ref),
      closest: answer("closest", ref), id: ref, tagName: ref,
    });
    names.set(e, ref);
    return e;
  };
  const name = (e) => {
    if (e === null) return null;
    if (e && typeof e === "object" && names.has(e)) return names.get(e);
    throw new Skip("an answer that is no element");
  };
  const has = (a) => Boolean(a && typeof a === "object" && "asked" in a);
  const same = (a, b) => {
    if (has(a) && !(has(b) && a.asked[0] !== "first")) {
      const [kind, of, selector] = a.asked;
      if (kind === "count" ? typeof b !== "number" : kind === "matches" ? typeof b !== "boolean" : kind === "all") throw new Skip("answer");
      asked.push([kind, of, selector, kind === "first" || kind === "closest" ? name(b) : b]);
    } else if (has(b) && !has(a)) same(b, a);
    else throw new Skip("a comparison");
  };
  const all = (a, b) => {
    if (!has(a) || a.asked[0] !== "all" || !Array.isArray(b)) throw new Skip("a list");
    asked.push([...a.asked, b.map(name)]);
  };
  const test = (f) => {
    if (left) return;
    const before = asked.length;
    try { f({ add_cleanup() {} }); } catch (e) {
      // A script that changes the page leaves another page than the one that is packed.
      if (!(e instanceof Skip)) left = e.message;
      else skipped += 1;
      asked.length = before;
    }
  };
  const document = strict("document", {
    querySelector: answer("first", null), querySelectorAll: answer("all", null), getElementById: (id) => element(`#${id}`),
    documentElement: element(":root"), body: element("body"),
  });
  const context = {
    document, test, setup() {}, assert_equals: same, assert_array_equals: all, assert_true: (a) => same(a, true),
    assert_false: (a) => same(a, false), console,
    assert_throws_dom: (...a) => {
      throws = true;
      try { a.find((f) => typeof f === "function")(); } catch (e) { if (e instanceof Unknown || e instanceof Skip) throw e; } finally { throws = false; }
    },
    // What pages call their own helpers, with the ids their elements have
    test_selector: (s, ids) => { asked.push(["all", "#main", s, ids.map(name)]); },
    test_selector_all: (...a) => {
      const [of, s, ids] = a.length === 3 ? a : [context.main, ...a];
      asked.push(["all", name(of), s, ids.map(name)]);
    },
    test_matches: (of, s, yes) => { asked.push(["matches", name(of), s, yes]); },
    test_closest: (of, s, e) => { asked.push(["closest", name(of), s, name(e)]); },
    do_test: (s, id, e) => { asked.push(["closest", `#${id}`, s, e ? `#${e}` : null]); },
  };
  for (const [, id] of page.matchAll(/\sid=["']?([A-Za-z_]\w*)/g)) if (!(id in context)) context[id] = element(`#${id}`);
  vm.createContext(context);
  for (const script of scripts(page)) {
    if (left) break;
    try {
      vm.runInContext(script.replace(/function (test_selector|test_selector_all|test_matches|test_closest|do_test)\(/g, "function page_$1("), context);
    } catch (e) { left = e.message; }
  }
  return [asked.filter((a) => !lone(JSON.stringify(a))), left];
}

for (const file of [...list("css/selectors"), ...list("css/css-syntax"), ...list("dom/nodes")]) {
  if (!/\.html$/.test(file) || /tentative|invalidation|-escapes\.html/.test(file)) continue;
  const page = read(file);
  if (!/testharness\.js/.test(page) || /attachShadow|shadowrootmode|<script[^>]*module/.test(page)) continue;
  const [asked, left] = run(page);
  if (asked.length === 0) continue;
  if (left) partly += 1;
  if (process.env.SHOW) console.log(file, asked.length, left ?? "");
  data.pages.push([file, page, asked]);
}

// ---- :lang() pages, whose answers are widths and colours

for (const file of list("css/selectors/i18n")) {
  const page = /\.html$/.test(file) ? read(file) : "";
  const rules = [...page.matchAll(/^\s*#box(:lang\(.*\)|\[.*\]) *\{ *width: *100px;? *\}/gm)].map((m) => m[1]);
  const width = page.match(/getElementById\('box'\)\.offsetWidth, *(\d+)/);
  if (rules.length && width) data.lang.push([file, page, rules.map((s) => [s, width[1] === "100"])]);
}
for (const file of list("css/selectors/selectors-4")) {
  if (!/lang-\d+\.html$/.test(file)) continue;
  const page = read(file);
  data.green.push([file, page, [...page.matchAll(/^\s*([^{}\n]+?)\s*\{ *color: *(\w+);? *\}/gm)].map((m) => [m[1], m[2]])]);
}

const count = (o) => Object.entries(o).map(([k, v]) => `${k} ${Array.isArray(v) ? v.length : "-"}`).join(", ");
console.log(`css-parsing-tests: ${count(syntax)}`);
console.log(`web-platform-tests: ${count(data)}; the table ${data.table.valid.length} and ${data.table.invalid.length}`);
console.log(`${data.pages.reduce((n, p) => n + p[2].length, 0)} questions; ${partly} pages were left before their end, ${skipped} tests were skipped`);
for (const [name, value] of [["css_syntax", syntax], ["css_selectors", data]]) {
  const file = path.join(out, `${name}.json.gz`), text = JSON.stringify(value);
  if (process.argv[3] === "--check") {
    // (the text is compared, as zlib builds differ in the bytes)
    if (zlib.gunzipSync(fs.readFileSync(file)).toString() !== text) { console.error(`not what the suites give: ${name}`); process.exitCode = 1; }
  } else fs.writeFileSync(file, zlib.gzipSync(text, { level: 9 }));
}
