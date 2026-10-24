//! A small, strict JSON reader and writer, used to save and load soundboard layouts. No dependencies.
//!
//! Strict on purpose: the text must be exactly JSON (no trailing commas, no comments, no NaN), objects may not repeat a
//! key, and the input is bounded (size, nesting, string length), so a damaged or hostile file produces an error with a
//! line and column and never a crash or an unbounded allocation.

/// A JSON value. Objects keep their keys in the order they were written.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

/// The largest text that is read.
pub(crate) const MAX_TEXT: usize = 1 << 20;
const MAX_DEPTH: usize = 32;
const MAX_STRING: usize = 4096;

impl Json {
    /// A number from an `f32` that writes as the shortest text that reads back as the same `f32` (0.8, not 0.800000011920929).
    pub(crate) fn from_f32(x: f32) -> Json {
        Json::Num(format!("{x}").parse::<f64>().unwrap_or(0.0))
    }

    /// The value of a key, if this is an object that has it.
    pub(crate) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(items) => items.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

struct Parser<'a> {
    text: &'a [u8],
    at: usize,
}

/// Reads one JSON value; anything after it other than whitespace is an error.
pub(crate) fn parse(text: &str) -> Result<Json, String> {
    if text.len() > MAX_TEXT {
        return Err(format!("the text is too long to be a layout ({} bytes; the limit is {MAX_TEXT})", text.len()));
    }
    let mut p = Parser { text: text.as_bytes(), at: 0 };
    p.skip_space();
    let value = p.value(0)?;
    p.skip_space();
    if p.at != p.text.len() {
        return Err(p.error("there is more text after the end of the value"));
    }
    Ok(value)
}

impl Parser<'_> {
    fn error(&self, what: &str) -> String {
        let before = &self.text[..self.at.min(self.text.len())];
        let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
        let column = before.iter().rev().take_while(|&&b| b != b'\n').count() + 1;
        format!("at line {line}, column {column}: {what}")
    }

    fn skip_space(&mut self) {
        while matches!(self.text.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.text[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(self.error("this is not a JSON value"))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > MAX_DEPTH {
            return Err(self.error("the nesting is too deep"));
        }
        match self.peek() {
            None => Err(self.error("the text ends where a value was expected")),
            Some(b'n') => self.literal("null", Json::Null),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'"') => self.string().map(Json::Str),
            Some(b'[') => {
                self.at += 1;
                let mut items = Vec::new();
                self.skip_space();
                if self.peek() == Some(b']') {
                    self.at += 1;
                    return Ok(Json::Arr(items));
                }
                loop {
                    self.skip_space();
                    items.push(self.value(depth + 1)?);
                    self.skip_space();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b']') => {
                            self.at += 1;
                            return Ok(Json::Arr(items));
                        }
                        _ => return Err(self.error("expected a comma or ] in the list")),
                    }
                }
            }
            Some(b'{') => {
                self.at += 1;
                let mut items: Vec<(String, Json)> = Vec::new();
                self.skip_space();
                if self.peek() == Some(b'}') {
                    self.at += 1;
                    return Ok(Json::Obj(items));
                }
                loop {
                    self.skip_space();
                    if self.peek() != Some(b'"') {
                        return Err(self.error("expected a quoted name"));
                    }
                    let key = self.string()?;
                    if items.iter().any(|(k, _)| *k == key) {
                        return Err(self.error(&format!("the name \"{key}\" appears twice in one object")));
                    }
                    self.skip_space();
                    if self.peek() != Some(b':') {
                        return Err(self.error("expected a colon after the name"));
                    }
                    self.at += 1;
                    self.skip_space();
                    items.push((key, self.value(depth + 1)?));
                    self.skip_space();
                    match self.peek() {
                        Some(b',') => self.at += 1,
                        Some(b'}') => {
                            self.at += 1;
                            return Ok(Json::Obj(items));
                        }
                        _ => return Err(self.error("expected a comma or } in the object")),
                    }
                }
            }
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.error("this is not a JSON value")),
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek() {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.at += 1;
                }
            }
            _ => return Err(self.error("a number needs digits")),
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("a number needs digits after the point"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.at += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.error("an exponent needs digits"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.at += 1;
            }
        }
        let text = std::str::from_utf8(&self.text[start..self.at]).unwrap_or("0");
        match text.parse::<f64>() {
            Ok(x) if x.is_finite() => Ok(Json::Num(x)),
            _ => Err(self.error("this number is too large")),
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let digits =
            self.text.get(self.at..self.at + 4).ok_or_else(|| self.error("a \\u escape needs four hex digits"))?;
        let mut v = 0;
        for &d in digits {
            v = v * 16 + (d as char).to_digit(16).ok_or_else(|| self.error("a \\u escape needs four hex digits"))?;
        }
        self.at += 4;
        Ok(v)
    }

    fn string(&mut self) -> Result<String, String> {
        self.at += 1; // the opening quote
        let mut out: Vec<u8> = Vec::new();
        loop {
            let b = self.peek().ok_or_else(|| self.error("the text ends inside a string"))?;
            self.at += 1;
            match b {
                b'"' => break,
                b'\\' => {
                    let e = self.peek().ok_or_else(|| self.error("the text ends inside a string"))?;
                    self.at += 1;
                    let c = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let first = self.hex4()?;
                            let code = if (0xD800..0xDC00).contains(&first) {
                                if self.text.get(self.at..self.at + 2) != Some(b"\\u") {
                                    return Err(self.error("a high surrogate must be followed by a low one"));
                                }
                                self.at += 2;
                                let second = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&second) {
                                    return Err(self.error("a high surrogate must be followed by a low one"));
                                }
                                0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
                            } else if (0xDC00..0xE000).contains(&first) {
                                return Err(self.error("a low surrogate without a high one"));
                            } else {
                                first
                            };
                            char::from_u32(code).ok_or_else(|| self.error("this is not a character"))?
                        }
                        _ => return Err(self.error("unknown escape in a string")),
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
                0..=0x1F => return Err(self.error("a control character must be escaped inside a string")),
                _ => out.push(b),
            }
            if out.len() > MAX_STRING {
                return Err(self.error(&format!("this string is longer than {MAX_STRING} bytes")));
            }
        }
        String::from_utf8(out).map_err(|_| self.error("the string is not valid UTF-8"))
    }
}

/// The text of a value, indented by two spaces.
pub(crate) fn write(value: &Json) -> String {
    let mut out = String::new();
    write_value(value, 0, &mut out);
    out.push('\n');
    out
}

fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_value(value: &Json, depth: usize, out: &mut String) {
    let pad = |n: usize| "  ".repeat(n);
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Num(x) => {
            if x.is_finite() {
                out.push_str(&format!("{x}"));
            } else {
                out.push_str("null"); // JSON has no NaN or infinity
            }
        }
        Json::Str(s) => write_string(s, out),
        Json::Arr(items) if items.is_empty() => out.push_str("[]"),
        Json::Arr(items) => {
            out.push_str("[\n");
            for (i, item) in items.iter().enumerate() {
                out.push_str(&pad(depth + 1));
                write_value(item, depth + 1, out);
                out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
            }
            out.push_str(&pad(depth));
            out.push(']');
        }
        Json::Obj(items) if items.is_empty() => out.push_str("{}"),
        Json::Obj(items) => {
            out.push_str("{\n");
            for (i, (k, v)) in items.iter().enumerate() {
                out.push_str(&pad(depth + 1));
                write_string(k, out);
                out.push_str(": ");
                write_value(v, depth + 1, out);
                out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
            }
            out.push_str(&pad(depth));
            out.push('}');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_read_as_they_are_written() {
        let text = r#" { "a": [1, -2.5, 3e2, true, false, null, "x\n\"y\" \u00e9 \ud83d\ude00"], "b": {}, "c": [] } "#;
        let v = parse(text).unwrap();
        assert_eq!(v.get("b"), Some(&Json::Obj(vec![])));
        assert_eq!(
            v.get("a"),
            Some(&Json::Arr(vec![
                Json::Num(1.0),
                Json::Num(-2.5),
                Json::Num(300.0),
                Json::Bool(true),
                Json::Bool(false),
                Json::Null,
                Json::Str("x\n\"y\" é 😀".into())
            ]))
        );
        assert_eq!(parse(&write(&v)).unwrap(), v, "what is written reads back the same");
    }

    #[test]
    fn f32_values_survive_a_round_trip_exactly_and_read_nicely() {
        for x in [0.8f32, 0.1, 1.0 / 3.0, -12.25, 1e-7, 16.0, 0.0] {
            let text = write(&Json::from_f32(x));
            let back = match parse(&text).unwrap() {
                Json::Num(n) => n as f32,
                other => panic!("{other:?}"),
            };
            assert_eq!(back, x, "{text}");
        }
        assert_eq!(write(&Json::from_f32(0.8)), "0.8\n");
    }

    #[test]
    fn anything_that_is_not_exactly_json_is_refused_with_a_place() {
        for (bad, why) in [
            ("[1, 2,]", "a trailing comma"),
            ("{\"a\": 1,}", "a trailing comma in an object"),
            ("{\"a\": 1, \"a\": 2}", "a repeated name"),
            ("[01]", "a leading zero"),
            ("[1.]", "a point with no digits"),
            ("[.5]", "no digits before the point"),
            ("[1e]", "an exponent with no digits"),
            ("[NaN]", "NaN"),
            ("[1e999]", "a number too large to hold"),
            ("// c\n[]", "a comment"),
            ("'a'", "single quotes"),
            ("[\"a\nb\"]", "an unescaped newline in a string"),
            ("[\"\\x\"]", "an unknown escape"),
            ("[\"\\ud83d\"]", "a lone high surrogate"),
            ("[\"\\ude00\"]", "a lone low surrogate"),
            ("[1] 2", "text after the value"),
            ("", "nothing"),
            ("{\"a\" 1}", "no colon"),
            ("[\"abc", "an unfinished string"),
        ] {
            let e = parse(bad).expect_err(why);
            assert!(e.starts_with("at line "), "{why}: {e}");
        }
        let e = parse("{\n  \"a\": [1,\n  oops]\n}").unwrap_err();
        assert!(e.starts_with("at line 3, column 3"), "{e}");
    }

    #[test]
    fn size_nesting_and_string_length_are_bounded() {
        assert!(parse(&"[".repeat(100)).unwrap_err().contains("too deep"));
        let ok = format!("{}{}", "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH));
        assert!(parse(&ok).is_ok());
        assert!(parse(&format!("\"{}\"", "a".repeat(MAX_STRING + 10))).unwrap_err().contains("longer than"));
        assert!(parse(&" ".repeat(MAX_TEXT + 1)).unwrap_err().contains("too long"));
    }

    #[test]
    fn strings_with_every_kind_of_character_round_trip() {
        let s: String = (0u32..0x250).filter_map(char::from_u32).chain("日本語😀\"\\/".chars()).collect();
        let v = Json::Str(s.clone());
        match parse(&write(&v)).unwrap() {
            Json::Str(back) => assert_eq!(back, s),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn damaged_text_never_panics() {
        let text = write(&Json::Obj(vec![
            ("name".into(), Json::Str("a \"quoted\" \u{1F600} name".into())),
            ("n".into(), Json::Arr(vec![Json::from_f32(0.25), Json::Null, Json::Bool(true)])),
        ]));
        let bytes = text.as_bytes();
        let mut seed = 0x9E37_79B9u32;
        for _ in 0..3000 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let mut b = bytes.to_vec();
            let i = seed as usize % b.len();
            b[i] = (seed >> 8) as u8;
            if let Ok(s) = String::from_utf8(b) {
                let _ = parse(&s);
            }
        }
        for n in 0..text.len() {
            if text.is_char_boundary(n) {
                let _ = parse(&text[..n]);
            }
        }
    }
}
