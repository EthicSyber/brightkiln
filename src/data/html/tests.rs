//! The tokenizer against html5lib-tests (from any state, which only tests can start in), and the table of references
//! against the standard's. `tests/web_html.rs` tests what the public reader adds.

use super::*;
use crate::compress::{inflate, Format};
use crate::data::{Document, Node};

pub(super) fn read_json(gz: &[u8]) -> Document {
    Document::read_json(&inflate(gz, Format::Gzip).unwrap(), &ReadOptions::default()).unwrap()
}

fn text(n: Node) -> String {
    n.as_str().unwrap_or_else(|| panic!("a string, not {:?}", n.kind())).to_string()
}

fn optional(n: Node) -> Option<String> {
    n.as_str().map(str::to_string)
}

/// The tokens of a test's `output` as events, their positions left at the start.
fn expected(tokens: Node) -> Vec<HtmlEvent> {
    tokens
        .items()
        .map(|t| {
            let at = |i| t.at(i).unwrap();
            match &*text(at(0)) {
                "StartTag" => HtmlEvent::Start {
                    name: text(at(1)),
                    attrs: at(2)
                        .entries()
                        .map(|(k, v)| HtmlAttr { name: k.to_string(), value: text(v), pos: Pos::start() })
                        .collect(),
                    self_closing: t.at(3).is_some(),
                },
                "EndTag" => HtmlEvent::End { name: text(at(1)) },
                "Comment" => HtmlEvent::Comment(text(at(1))),
                "Character" => HtmlEvent::Text(text(at(1))),
                "ProcessingInstruction" => HtmlEvent::Instruction { target: text(at(1)), data: text(at(2)) },
                "DOCTYPE" => HtmlEvent::Doctype {
                    name: optional(at(1)),
                    public: optional(at(2)),
                    system: optional(at(3)),
                    force_quirks: at(4).as_bool() == Some(false),
                },
                other => panic!("{other}"),
            }
        })
        .collect()
}

/// The tokens and errors of `input`, fed `size` characters at a time.
fn tokens(input: &str, state: Option<Mode>, last: &str, size: usize) -> (Vec<HtmlEvent>, Vec<HtmlError>, Vec<Pos>) {
    let mut t = Tokenizer::new(usize::MAX, usize::MAX);
    t.start_in(state, last);
    let mut pieces = input.char_indices().step_by(size.max(1)).map(|(i, _)| i).collect::<Vec<_>>();
    pieces.push(input.len());
    let mut pieces = pieces.windows(2).map(|w| &input[w[0]..w[1]]);
    let (mut out, mut places) = (Vec::new(), Vec::new());
    loop {
        match t.next().unwrap() {
            Step::Event(mut e, pos) => {
                if let HtmlEvent::Start { attrs, .. } = &mut e {
                    for a in attrs {
                        a.pos = Pos::start();
                    }
                }
                out.push(e);
                places.push(pos);
            }
            Step::NeedMore => match pieces.next() {
                Some(p) => t.input().push_str(p),
                None => t.finish(),
            },
            Step::End => return (out, t.errors, places),
        }
    }
}

#[test]
fn html5lib_tokenizer_tests_pass() {
    let doc = read_json(include_bytes!("../../../tests/assets/web/html_tokenizer.json.gz"));
    let (mut run, mut misplaced, mut failed) = (0, 0, Vec::new());
    for (file, cases) in doc.node(doc.root()).unwrap().entries() {
        for case in cases.items() {
            let at = |i| case.at(i).unwrap();
            let (input, want) = (text(at(0)), expected(at(3)));
            let mut want_errors: Vec<(u32, u32, String)> = at(4)
                .items()
                .map(|e| {
                    let n = |i| e.at(i).unwrap().as_i64().unwrap() as u32;
                    (n(1), n(2), text(e.at(0).unwrap()))
                })
                .collect();
            // Sixteen tests like `<?a a` say that the input ends after `<?a`. Everywhere else in the suite, as here, its end
            // is after its last character.
            if let [(1, column @ 4, code)] = &mut want_errors[..] {
                if code == "eof-in-processing-instruction" && input.len() > 3 {
                    *column = input.len() as u32 + 1;
                    misplaced += 1;
                }
            }
            want_errors.sort();
            for state in at(1).items() {
                let mode = match &*text(state) {
                    "Data state" => Some(Mode::Data),
                    "PLAINTEXT state" => Some(Mode::Plaintext),
                    "RCDATA state" => Some(Mode::Rcdata),
                    "RAWTEXT state" => Some(Mode::Rawtext),
                    "Script data state" => Some(Mode::Script),
                    "CDATA section state" => None,
                    other => panic!("{other}"),
                };
                run += 1;
                let whole = tokens(&input, mode, &text(at(2)), usize::MAX);
                // the suite's columns count UTF-16 units, ours characters
                let column = |pos: Pos| {
                    let before = &input[..pos.offset as usize];
                    let line = before.rfind(['\n', '\r']).map_or(0, |i| i + 1);
                    assert_eq!(before[line..].chars().count() + 1, pos.column as usize);
                    before[line..].encode_utf16().count() as u32 + 1
                };
                let mut errors: Vec<_> =
                    whole.1.iter().map(|e| (e.pos.line, column(e.pos), e.code.to_string())).collect();
                errors.sort();
                if whole.0 != want || errors != want_errors {
                    failed.push(format!("{file}: {input:?} in {mode:?}\n  {whole:?}\n  {want:?} {want_errors:?}"));
                }
                for size in 1..4 {
                    assert_eq!(tokens(&input, mode, &text(at(2)), size), whole, "{input:?} {size} at a time");
                }
            }
        }
    }
    assert!(failed.is_empty(), "{} of {run} failed:\n{}", failed.len(), failed[..failed.len().min(12)].join("\n"));
    assert_eq!((run, misplaced), (7042, 16));
}

#[test]
fn every_named_reference_is_the_standards() {
    let doc = read_json(include_bytes!("../../../tests/assets/web/entities.json.gz"));
    let mut n = 0;
    for (name, value) in doc.node(doc.root()).unwrap().entries() {
        let want = text(value.get("characters").unwrap());
        let one = |input: &str| tokens(input, Some(Mode::Data), "", usize::MAX).0;
        assert_eq!(one(name), [HtmlEvent::Text(want.clone())], "{name}");
        assert_eq!(one(&format!("{name}!")), [HtmlEvent::Text(format!("{want}!"))], "{name}");
        n += 1;
    }
    assert_eq!(n, entities::REFERENCES.len());
}
