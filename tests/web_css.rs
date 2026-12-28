//! CSS's syntax: css-parsing-tests, what web-platform-tests says of tokens, positions, errors, writing back, limits, and the
//! time hostile sheets take.
#![cfg(feature = "html")]

use brightkiln::compress::{inflate, Format};
use brightkiln::data::{Document, Limits, ReadOptions, Value};
use brightkiln::web::css::*;
use brightkiln::web::encoding::Encoding;
use std::time::{Duration, Instant};

fn fixture(gz: &[u8]) -> Document {
    Document::read_json(&inflate(gz, Format::Gzip).unwrap(), &ReadOptions::default()).unwrap()
}

fn list(value: &Value) -> &[Value] {
    let Value::Array(items) = value else { panic!("{value:?}") };
    items
}

// ---- css-parsing-tests' form of the results

fn row(items: impl IntoIterator<Item = Value>) -> Value {
    Value::Array(items.into_iter().collect())
}

fn number(kind: &str, n: &Number) -> Vec<Value> {
    let whole = if n.is_integer() { "integer" } else { "number" };
    vec![kind.into(), n.text().into(), n.value().into(), whole.into()]
}

fn token(t: &Token) -> Value {
    match t {
        Token::Ident(s) => row(["ident".into(), s.as_str().into()]),
        Token::AtKeyword(s) => row(["at-keyword".into(), s.as_str().into()]),
        Token::Hash { name, id } => {
            row(["hash".into(), name.as_str().into(), if *id { "id" } else { "unrestricted" }.into()])
        }
        Token::String(s) => row(["string".into(), s.as_str().into()]),
        Token::Url(s) => row(["url".into(), s.as_str().into()]),
        Token::BadString => row(["error".into(), "bad-string".into()]),
        Token::BadUrl => row(["error".into(), "bad-url".into()]),
        Token::Close(b) => row(["error".into(), b.close().to_string().into()]),
        Token::Delim(c) => c.to_string().into(),
        Token::Number(n) => Value::Array(number("number", n)),
        Token::Percentage(n) => Value::Array(number("percentage", n)),
        Token::Dimension { number: n, unit } => {
            let mut v = number("dimension", n);
            v.push(unit.as_str().into());
            Value::Array(v)
        }
        Token::Whitespace => " ".into(),
        Token::Cdo => "<!--".into(),
        Token::Cdc => "-->".into(),
        Token::Colon => ":".into(),
        Token::Semicolon => ";".into(),
        Token::Comma => ",".into(),
        t => panic!("{t:?} is in no component"),
    }
}

fn component(c: &Component) -> Value {
    match &c.kind {
        ComponentKind::Token(t) => token(t),
        ComponentKind::Function { name, args } => {
            row(["function".into(), name.as_str().into()].into_iter().chain(args.iter().map(component)))
        }
        ComponentKind::Block { bracket, items } => {
            let name = format!("{}{}", bracket.open(), bracket.close());
            row([name.into()].into_iter().chain(items.iter().map(component)))
        }
    }
}

fn components(list: &[Component]) -> Value {
    row(list.iter().map(component))
}

fn rule(r: &Rule, source: &str) -> Value {
    // The suite has a block's components, which are found again by its place.
    let block = r.block.as_ref().map(|b| {
        let c = parse_component(&source[b.pos.offset as usize..b.end as usize]).unwrap();
        let ComponentKind::Block { items, .. } = &c.kind else { panic!() };
        components(items)
    });
    match &r.at {
        Some(at) => row(["at-rule".into(), at.as_str().into(), components(&r.prelude), block.into()]),
        None => row(["qualified rule".into(), components(&r.prelude), block.into()]),
    }
}

fn declaration(d: &Declaration) -> Value {
    row(["declaration".into(), d.name.as_str().into(), components(&d.value), d.important.into()])
}

fn items(list: &[Item], source: &str) -> Value {
    row(list.iter().map(|i| match i {
        Item::Declaration(d) => declaration(d),
        Item::Rule(r) => rule(r, source),
    }))
}

/// The suite's result as it is compared: numbers as floats, no whitespace around preludes and values, and none of the errors
/// that are not part of a tree here: something still open at the end, or something left out of a list.
fn expected(v: &Value) -> Value {
    match v {
        Value::Int(i) => Value::Float(*i as f64),
        Value::Array(a) => {
            let open = |v: &Value| matches!(v, Value::Array(a) if matches!(&a[..], [_, Value::String(s)] if s.starts_with("eof-")));
            let mut a: Vec<Value> = a.iter().filter(|v| !open(v)).map(expected).collect();
            let trimmed = match a.first() {
                Some(Value::String(s)) if s == "at-rule" || s == "declaration" => 2,
                Some(Value::String(s)) if s == "qualified rule" => 1,
                _ => return Value::Array(a),
            };
            if let Some(Value::Array(list)) = a.get_mut(trimmed) {
                let space = Value::from(" ");
                while list.last() == Some(&space) {
                    list.pop();
                }
                while list.first() == Some(&space) {
                    list.remove(0);
                }
            }
            Value::Array(a)
        }
        v => v.clone(),
    }
}

fn without_errors(v: &Value) -> Value {
    let error = |v: &Value| matches!(v, Value::Array(a) if a.first() == Some(&"error".into()));
    row(list(v).iter().filter(|v| !error(v)).cloned())
}

/// Tests of what the standard's draft of 2021 had, by how they start, which is no longer so.
const CHANGED: &[(&str, &str)] = &[
    // Fewer characters can be in names: U+0080 cannot.
    ("component_value_list", "\\- red0 -red"),
    // `U+26` is a token only in the declaration it is for, and `~=` and the like are two.
    ("component_value_list", "u+"),
    ("component_value_list", "\u{F9}+12"),
    ("component_value_list", "~=|=^="),
    ("component_value_list", "a:not([href^="),
    // Rules can be in blocks, whatever they start with.
    ("declaration_list", "@ media screen"),
    // `<!--` and `-->` are special in no list but a style sheet, and a list of rules is always one.
    ("rule_list", " /* CDO/CDC are not special */"),
    // A declaration ends at its `;`. Here a second one, or nothing, may not follow, so that nothing is lost unseen.
    ("one_declaration", "foo:;"),
];

#[test]
fn css_parsing_tests() {
    let doc = fixture(include_bytes!("assets/web/css_syntax.json.gz"));
    let mut wrong = Vec::new();
    let mut count = 0;
    for (file, cases) in doc.node(doc.root()).unwrap().entries() {
        for case in cases.items() {
            let (input, want) = (case.at(0).unwrap(), expected(&case.at(1).unwrap().to_value()));
            count += 1;
            let source = input.as_str().unwrap_or("");
            // An error is `["error", which]`, and a list has its own among the rest.
            let one = |v: Option<Value>| v.unwrap_or_else(|| row(["error".into()]));
            let (got, want) = match file {
                "An+B" => {
                    (Nth::parse(source).ok().map(|n| row([(n.a as f64).into(), (n.b as f64).into()])).into(), want)
                }
                "component_value_list" => (components(&parse_components(source).unwrap()), want),
                "one_component_value" => (one(parse_component(source).ok().map(|c| component(&c))), want),
                "one_declaration" => (one(Declaration::parse(source).ok().map(|d| declaration(&d))), want),
                "one_rule" => (one(Rule::parse(source).ok().map(|r| rule(&r, source))), want),
                "declaration_list" | "blocks_contents" => {
                    (items(&parse_declarations(source).unwrap(), source), without_errors(&want))
                }
                "stylesheet" | "rule_list" => {
                    let rules = StyleSheet::parse(source).unwrap().rules;
                    (row(rules.iter().map(|r| rule(r, source))), without_errors(&want))
                }
                "stylesheet_bytes" => {
                    let bytes: Vec<u8> =
                        input.get("css_bytes").unwrap().as_str().unwrap().chars().map(|c| c as u8).collect();
                    let label = |k| input.get(k).and_then(|l| Encoding::from_label(l.as_str()?));
                    let opts = CssOptions {
                        encoding: label("protocol_encoding"),
                        fallback: label("environment_encoding").unwrap_or_default(),
                        ..CssOptions::default()
                    };
                    let encoding = StyleSheet::encoding(&bytes, &opts);
                    let source = encoding.decode(&bytes).text;
                    let rules = StyleSheet::read(&bytes, &opts).unwrap().rules;
                    let [sheet, name] = list(&want) else { panic!() };
                    (
                        row([row(rules.iter().map(|r| rule(r, &source))), encoding.name().to_ascii_lowercase().into()]),
                        row([without_errors(sheet), name.clone()]),
                    )
                }
                f => panic!("{f}"),
            };
            let error = |v: &Value| matches!(v, Value::Array(a) if a.first() == Some(&"error".into()) && a.len() < 3);
            let same = got == want || file.starts_with("one_") && error(&got) && error(&want);
            if same == CHANGED.iter().any(|(f, s)| *f == file && source.starts_with(s)) {
                wrong.push(format!("{file} {:?}\n  got  {got:?}\n  want {want:?}", input.to_value()));
            }
        }
    }
    assert!(wrong.is_empty(), "{} of {count}:\n{}", wrong.len(), wrong.join("\n"));
    assert_eq!(count, 305);
}

#[test]
fn tokens_that_would_become_others_are_kept_apart() {
    let doc = fixture(include_bytes!("assets/web/css_selectors.json.gz"));
    for pair in doc.node(doc.root()).unwrap().get("pairs").unwrap().items() {
        let (a, b) = (pair.at(0).unwrap().as_str().unwrap(), pair.at(1).unwrap().as_str().unwrap());
        let mut both = parse_components(a).unwrap();
        both.extend(parse_components(b).unwrap());
        assert_eq!(components_to_string(&both), format!("{a}/**/{b}"));
    }
}

#[test]
fn unicode_ranges() {
    let doc = fixture(include_bytes!("assets/web/css_selectors.json.gz"));
    // Browsers put these together from other tokens, so they allow a comment in them; the standard now has a token.
    let mut wrong = Vec::new();
    for case in doc.node(doc.root()).unwrap().get("ranges").unwrap().items() {
        let source = case.at(0).unwrap().as_str().unwrap();
        let got = match &Declaration::parse(&format!("unicode-range: {source}")).unwrap().value[..] {
            // (whether it is a range that a font can have is the next step's to say)
            [c] => match c.token() {
                Some(Token::UnicodeRange { start, end }) if start <= end && *end <= 0x10FFFF => Some(c.to_string()),
                _ => None,
            },
            _ => None,
        };
        let want = case.at(1).unwrap().as_str().map(str::to_uppercase);
        if got != want && !source.contains("/**/") {
            wrong.push(format!("{source}: {got:?}, not {want:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A sheet without places, to compare.
fn flat(sheet: &StyleSheet) -> String {
    fn list(l: &[Component], out: &mut String) {
        for c in l {
            match &c.kind {
                ComponentKind::Token(t) => *out += &format!("{t:?} "),
                ComponentKind::Function { name, args } => {
                    *out += &format!("{name:?}( ");
                    list(args, out);
                    *out += ") ";
                }
                ComponentKind::Block { bracket, items } => {
                    out.push(bracket.open());
                    list(items, out);
                    out.push(bracket.close());
                }
            }
        }
    }
    fn rule(r: &Rule, out: &mut String) {
        *out += &format!("rule {:?} ", r.at);
        list(&r.prelude, out);
        for i in r.block.iter().flat_map(|b| &b.items) {
            match i {
                Item::Declaration(d) => {
                    *out += &format!("\n{:?}: {} ", d.name, d.important);
                    list(&d.value, out);
                }
                Item::Rule(r) => rule(r, out),
            }
        }
        *out += if r.block.is_some() { "end\n" } else { ";\n" };
    }
    let mut out = String::new();
    sheet.rules.iter().for_each(|r| rule(r, &mut out));
    out
}

/// Whether a block ends in a rule `name: { … }`, which would be read as a declaration if nothing were after it.
fn is_ambiguous(items: &[Item]) -> bool {
    items.iter().enumerate().any(|(i, item)| {
        let Item::Rule(r) = item else { return false };
        let words: Vec<_> = r.prelude.iter().filter(|c| !c.is_whitespace()).collect();
        let odd = matches!(words[..], [a, b] if a.ident().is_some() && b.token() == Some(&Token::Colon));
        odd && i + 1 == items.len() || r.block.as_ref().is_some_and(|b| is_ambiguous(&b.items))
    })
}

fn round_trip(source: &str) {
    let sheet = StyleSheet::parse(source).unwrap();
    if sheet.rules.iter().any(|r| r.block.as_ref().is_some_and(|b| is_ambiguous(&b.items))) {
        return;
    }
    let written = sheet.to_string();
    let again = StyleSheet::parse(&written).unwrap();
    assert_eq!(flat(&again), flat(&sheet), "{source:?} became {written:?}");
    assert_eq!(again.to_string(), written, "{source:?}");
}

#[test]
fn what_is_written_reads_back_as_it_was() {
    let doc = fixture(include_bytes!("assets/web/css_syntax.json.gz"));
    for (_, cases) in doc.node(doc.root()).unwrap().entries() {
        for case in cases.items().filter_map(|c| c.at(0)?.as_str()) {
            round_trip(case);
            round_trip(&format!("a {{ b: {case}"));
            round_trip(&format!("a {{ --b: {case}"));
            round_trip(&format!("@a {case} {{ {case} }}"));
        }
    }
    for source in [
        "a{b:1e3;c:1\\65 3;d:1\\65-3;e:1e;f:1--x}",
        "a { b: \"x\ny; c: d }",
        "a { --b: 'x\n}",
        "a { --b: c \\\n;--d: e \\\n !important}",
        "-\\-> { a: -\\->; b: <!-\\-; c: 1-\\->; d: @-\\-> }",
        "a { --b: 'x\n !important; c: 'y\n}",
        "a { b: url(x'y); c: \\\n }",
        "a{--x:{a:b}/*c*/;--y:;--z: !important;--w: /**/ x /**/ !important}",
        "a { --x: (/* */ \"",
        "@font-face { unicode-range: U+26, u+0-7F, U+4??, u+zz }",
        "@media x { @media y { a { b: c } d: e } }",
        "a{b:c}} e{f:g}",
        "<!-- a{} --> @x; <!-- b --> {}",
        "a { b: < !-- > / * c }",
    ] {
        round_trip(source);
    }
}

#[test]
fn every_part_says_where_it_is() {
    let source = "/* é */ @media x{\r\n\ta:hover { color : rgb( 1 , 2 ) !important ; }\n}";
    let sheet = StyleSheet::parse(source).unwrap();
    let media = &sheet.rules[0];
    assert_eq!((media.pos.line, media.pos.column, media.pos.offset), (1, 9, 9));
    let block = media.block.as_ref().unwrap();
    assert_eq!(&source[block.pos.offset as usize..block.end as usize], &source[17..]);
    let inner = media.rules().next().unwrap();
    assert_eq!((inner.pos.line, inner.pos.column), (2, 2));
    let d = inner.declarations().next().unwrap();
    assert_eq!((d.pos.line, d.pos.column), (2, 12));
    let c = &d.value[0];
    assert_eq!(&source[c.pos.offset as usize..c.end as usize], "rgb( 1 , 2 )");
    assert!(d.is("COLOR") && media.is_at("MEDIA"));
}

#[test]
fn errors_say_what_was_left_out() {
    let opts = CssOptions { max_errors: 100, ..CssOptions::default() };
    let errors = |s: &str| -> Vec<String> {
        StyleSheet::parse_with(s, &opts).unwrap().errors.iter().map(|e| e.to_string()).collect()
    };
    assert_eq!(errors("a { color: red }"), [""; 0]);
    assert_eq!(
        errors("a { oops; b: c); d: \"x\n; }\nlast"),
        [
            "line 1, column 5: invalid-declaration",
            "line 1, column 15: unmatched-bracket",
            "line 1, column 23: bad-string",
            "line 3, column 1: missing-block",
        ]
    );
    assert_eq!(
        errors("--x:hover {} a{b:url(x y)"),
        ["line 1, column 1: ambiguous-rule", "line 1, column 15: eof-in-block", "line 1, column 24: bad-url",]
    );
    assert_eq!(StyleSheet::parse_with("a;", &CssOptions::default()).unwrap().errors, []);
    assert_eq!(StyleSheet::parse_with(") ) ) ", &CssOptions { max_errors: 2, ..opts }).unwrap().errors.len(), 2);
}

#[test]
fn nested_rules_and_declarations_are_told_apart() {
    let names = |s: &str| -> String {
        let rule = Rule::parse(&format!("x {{ {s} }}")).unwrap();
        let items = rule.block.unwrap().items;
        let name = |i: &Item| match i {
            Item::Declaration(d) => format!("{}={}", d.name, components_to_string(&d.value)),
            Item::Rule(r) => format!("<{}>", components_to_string(&r.prelude)),
        };
        items.iter().map(name).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(names("a:hover {} b:c"), "<a:hover> b=c");
    assert_eq!(names("a:{} b:c"), "<a:> b=c");
    assert_eq!(names("a:{x} ; b:{} !important; c:{} ! /**/ important"), "a={x} b={} c={}");
    assert_eq!(names("color:red{}; color:red {}; b:c"), "<color:red> <color:red> b=c");
    assert_eq!(names("--x:hover { } .b { }"), "--x=hover { } .b { }");
    assert_eq!(names(".b <::::invalid::::> {} & .c {}"), "<.b <::::invalid::::>> <& .c>");
    assert_eq!(names("@at {} a:b; @at at; c:d"), "<> a=b <at> c=d");
    assert_eq!(names("unicode-range: U+26 a:b"), "unicode-range=U+26 a:b");
}

#[test]
fn a_rule_can_be_made_in_code() {
    let mut sheet = StyleSheet::parse("p { color: red }").unwrap();
    let block = sheet.rules[0].block.as_mut().unwrap();
    let wide = Token::Dimension { number: Number::new(1.5), unit: "em".into() };
    block.items.push(Item::Declaration(Declaration {
        name: "margin".into(),
        value: vec![Component::new(ComponentKind::Token(wide))],
        important: true,
        text: None,
        pos: Default::default(),
    }));
    sheet.rules.push(Rule {
        at: Some("import".into()),
        prelude: vec![Component::new(ComponentKind::Token(Token::String("a \"b\"".into())))],
        block: None,
        pos: Default::default(),
    });
    let want = "p {\n  color: red;\n  margin: 1.5em !important;\n}\n@import \"a \\\"b\\\"\";\n";
    assert_eq!(sheet.to_string(), want);
    assert_eq!(Number::new(f64::NAN).text(), "0");
    assert!(Number::new(f64::INFINITY).value().is_finite());
}

#[test]
fn limits_are_errors_with_a_place() {
    let with = |s: &str, limits| StyleSheet::parse_with(s, &CssOptions { limits, ..Default::default() }).map(|_| ());
    let e = |s: &str, limits| with(s, limits).unwrap_err().to_string();
    let base = Limits::default();
    assert_eq!(
        e("a{b:((c))}", Limits { max_depth: 2, ..base }),
        "line 1, column 6: brackets nest deeper than the limit of 2"
    );
    assert!(with("a{b:(c)}", Limits { max_depth: 2, ..base }).is_ok());
    assert_eq!(e("a {}", Limits { max_nodes: 2, ..base }), "line 1, column 3: more than the limit of 2 components");
    assert_eq!(
        e("ab abc", Limits { max_string: 2, ..base }),
        "line 1, column 4: a token is longer than the limit of 2 bytes"
    );
    assert_eq!(e("abc", Limits { max_input: 2, ..base }), "the input is longer than the limit of 2 bytes");
    // These are nested values, so without a limit there still is one.
    let deep = "(".repeat(100_000);
    assert!(e(&deep, Limits::none()).ends_with("the limit of 1000"));
    let deep = format!("{}{}", "a{".repeat(999), "b:c");
    let sheet = StyleSheet::parse_with(&deep, &CssOptions { limits: Limits::none(), ..Default::default() }).unwrap();
    assert_eq!(sheet.clone(), sheet);
    assert!(sheet.to_string().len() < 100_000);
}

/// Checks that `make(2n)` does not take much longer than twice `make(n)`.
fn grows_in_step(name: &str, make: impl Fn(usize) -> String) {
    let time = |n: usize| {
        let source = make(n);
        let run = || {
            let start = Instant::now();
            let sheet = StyleSheet::parse_with(&source, &CssOptions { max_errors: 10, ..Default::default() }).unwrap();
            std::hint::black_box(sheet.to_string());
            start.elapsed()
        };
        (0..3).map(|_| run()).min().unwrap()
    };
    let (mut once, mut twice) = (Duration::ZERO, Duration::ZERO);
    // (a busy machine can be slow at one of them)
    for _ in 0..4 {
        (once, twice) = (time(20_000), time(80_000));
        if twice < once * 10 + Duration::from_millis(20) {
            return;
        }
    }
    panic!("{name}: {once:?}, and {twice:?} for four times as much");
}

#[test]
fn hostile_sheets_take_time_in_step_with_their_size() {
    grows_in_step("rules that start as declarations", |n| format!("x{{{}", "a:b{} ".repeat(n)));
    grows_in_step("blocks that start as values", |n| format!("x{{{}", "a:{} ".repeat(n)));
    grows_in_step("nested ones", |n| "a:{a:b{".repeat(100) + &"a:b{a:{} x}".repeat(n));
    grows_in_step("no colon", |n| format!("x{{{}", "a b ".repeat(n)));
    grows_in_step("comments", |n| "/**/".repeat(n));
    grows_in_step("spaces between comments", |n| format!("a{{b:{}", " /**/".repeat(n)));
    grows_in_step("marks", |n| format!("a{{b:{}", "{}!".repeat(n)));
    grows_in_step("escapes", |n| "\\61 ".repeat(n));
    grows_in_step("bad urls", |n| "url(( ".repeat(n));
    grows_in_step("bad strings", |n| "\"\n".repeat(n));
    grows_in_step("custom properties", |n| format!("x{{{}", "--a:b{}(;".repeat(n / 250).as_str().replace('(', "")));
    grows_in_step("ranges", |n| format!("x{{{}", "unicode-range:U+1;".repeat(n / 4)));
    grows_in_step("unmatched", |n| format!("x{{a:{}", ")]".repeat(n)));
}
