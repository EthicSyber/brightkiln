// Turns web-platform-tests' encoding tests, which are scripts for a browser, into data the Rust tests read.
//
// The tests are used under the BSD 3-Clause License (tests/assets/web/LICENSE-WPT.md).
//
//     node scripts/gen_wpt_fixtures.js <web-data folder> [--check]
//
// <web-data folder> is what scripts/fetch_web_data.sh packs. The tests run here against a TextDecoder that only writes
// down what it is asked and what the test expects of the answer. Written: tests/assets/web/wpt_encoding.json, with
//   "decode": runs of one decoder: [label, fatal, keep BOM, [[bytes in hex, last piece, answer]...]], an
//   answer being the text, null for an error, true when it is joined with the next one, or false
//   when nothing is said of it
//   "encode": [label, text, bytes in hex], an encoder's errors as &#1234;
"use strict";
const fs = require("fs"), path = require("path"), vm = require("vm");
const folder = process.argv[2], from = path.join(folder, "suites/wpt/encoding");
const out = path.join(__dirname, "../tests/assets/web/wpt_encoding.json");
const read = (f) => fs.readFileSync(path.join(from, f), "utf8");
const hex = (b) => Buffer.from(b).toString("hex");

const runs = [], encodes = [];
const all = [];
// An answer is a mark that names its question, so that a test may join several answers before it looks at them.
class Recorder {
  constructor(label = "utf-8", options = {}) {
    this.run = [String(label), !!options.fatal, !!options.ignoreBOM, []];
    runs.push(this.run);
  }
  decode(input = new Uint8Array(), options = {}) {
    const view = ArrayBuffer.isView(input) ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength) : new Uint8Array(input);
    const step = [hex(view), !options.stream, undefined];
    this.run[3].push(step);
    all.push(step);
    return `<answer ${all.length - 1}>`;
  }
}
const expect = (answer, text) => {
  const marks = String(answer).match(/<answer \d+>/g) || [];
  if (marks.length === 0 || marks.join("") !== answer) return;
  if (/<answer/.test(text)) return; // two decoders held against each other
  const steps = marks.map((m) => all[+m.slice(8, -1)]);
  // Joined answers: the text is written with the last, and the others say "see the next".
  steps.forEach((s, i) => { s[2] = i + 1 < steps.length ? true : text; });
};
const files = ["iso-2022-jp-decoder.any.js", "textdecoder-mistakes.any.js", "textdecoder-fatal.any.js",
  "textdecoder-fatal-streaming.any.js", "textdecoder-eof.any.js", "textdecoder-utf16-surrogates.any.js",
  "textdecoder-ignorebom.any.js", "textdecoder-fatal-single-byte.any.js",
  "textdecoder-streaming.any.js"];
let skipped = 0;
for (const file of files) {
  const test = (f) => {
    try { f(); } catch (e) { skipped += 1; console.error(`${file}: a test was left out: ${e.message}`); }
  };
  const context = vm.createContext({
    TextDecoder: Recorder, Uint8Array, ArrayBuffer, DataView, TypeError, test,
    subsetTest: (run, f) => run(f), promise_test: () => {},
    assert_equals: expect, assert_true: () => {}, assert_false: () => {},
    assert_throws_js: (_, f) => {
      const before = all.length;
      f();
      if (all.length > before) all.at(-1)[2] = null;
    },
    createBuffer: (_, n) => new ArrayBuffer(n), self: {},
  });
  vm.runInContext(read(file), context);
}

for (const [file, label] of [["big5-encoder.html", "big5"], ["iso-2022-jp-encoder.html", "iso-2022-jp"]]) {
  const bytes = (s) => {
    const b = [];
    for (let i = 0; i < s.length; i++) {
      // (a % that starts no escape is a byte of ISO-2022-JP's)
      if (/^%[0-9A-F]{2}/i.test(s.slice(i, i + 3))) { b.push(parseInt(s.slice(i + 1, i + 3), 16)); i += 2; } else b.push(s.charCodeAt(i));
    }
    return hex(b);
  };
  const script = read(file).match(/<script>([\s\S]*)<\/script>/)[1].replace(/function encode\([\s\S]*?\n \}\n/, "");
  vm.runInNewContext(script, { encode: (input, output) => encodes.push([label, input, bytes(output)]) });
}
// An answer its test only looks at in part is written as false.
const lost = runs.flatMap((r) => r[3]).filter((s) => s[2] === undefined).length;
const kept = runs.filter((r) => r[3].length && r[3].some((s) => s[2] !== undefined))
  .map((r) => [...r.slice(0, 3), r[3].map((s) => (s[2] === undefined ? [s[0], s[1], false] : s))])
  .filter((r, i, a) => a.findIndex((o) => JSON.stringify(o) === JSON.stringify(r)) === i);
console.log(`${kept.length} decoder runs of ${runs.length}, ${encodes.length} encodings; ${lost} answers no test looks at, ${skipped} tests left out`);
const list = (a) => "[\n" + a.map((x) => JSON.stringify(x)).join(",\n") + "\n]";
const text = `{"decode": ${list(kept)},\n"encode": ${list(encodes)}}\n`;
if (process.argv[3] === "--check") {
  if (fs.readFileSync(out, "utf8") !== text) { console.error("not what the tests give: wpt_encoding.json"); process.exit(1); }
} else fs.writeFileSync(out, text);
