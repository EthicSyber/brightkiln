//! The WHATWG Encoding Standard's decoders and encoders written step by step as its text has them, on a queue that takes
//! bytes back, with the standard's own index files: slow, and nothing shared with the library's. `tests/web_encoding.rs`
//! and the fuzz target `web_encoding` hold the library to it.

use brightkiln::compress::{inflate, Format};
use brightkiln::data::Document;
use std::collections::{HashMap, VecDeque};

/// The standard's index files.
pub struct Indexes {
    of: HashMap<String, Vec<Option<u32>>>,
    /// The first and the last pointer of each character, the pointers the caller leaves out aside.
    back: HashMap<String, HashMap<u32, (usize, usize)>>,
    ranges: Vec<(u32, u32)>,
}

pub fn read_json(gz: &[u8]) -> Document {
    Document::read_json(&inflate(gz, Format::Gzip).unwrap(), &Default::default()).unwrap()
}

impl Indexes {
    pub fn load() -> Indexes {
        let doc = read_json(include_bytes!("../assets/web/indexes.json.gz"));
        let (mut of, mut ranges) = (HashMap::new(), Vec::new());
        for (name, list) in doc.node(doc.root()).unwrap().entries() {
            if name == "gb18030-ranges" {
                let int = |n: Option<brightkiln::data::Node>| n.unwrap().as_i64().unwrap() as u32;
                ranges = list.items().map(|r| (int(r.at(0)), int(r.at(1)))).collect();
            } else {
                of.insert(name.to_string(), list.items().map(|c| c.as_i64().map(|c| c as u32)).collect::<Vec<_>>());
            }
        }
        let mut back = HashMap::new();
        let mut turn = |to: &str, name: &str, keep: &dyn Fn(usize) -> bool| {
            let mut map: HashMap<u32, (usize, usize)> = HashMap::new();
            for (p, c) in of[name].iter().enumerate() {
                if let (Some(c), true) = (c, keep(p)) {
                    map.entry(*c).or_insert((p, p)).1 = p;
                }
            }
            back.insert(to.to_string(), map);
        };
        for name in of.keys() {
            match name.as_str() {
                "big5" => turn(name, name, &|p| p >= (0xA1 - 0x81) * 157),
                _ => turn(name, name, &|_| true),
            }
        }
        turn("shift_jis", "jis0208", &|p| !(8272..=8835).contains(&p));
        Indexes { of, back, ranges }
    }

    fn code_point(&self, index: &str, pointer: usize) -> Option<u32> {
        self.of[index].get(pointer).copied().flatten()
    }

    fn pointer(&self, index: &str, c: u32) -> Option<usize> {
        self.back[index].get(&c).map(|p| p.0)
    }

    fn ranges_code_point(&self, pointer: u32) -> Option<u32> {
        if (pointer > 39419 && pointer < 189000) || pointer > 1237575 {
            return None;
        }
        if pointer == 7457 {
            return Some(0xE7C7);
        }
        let (offset, c) = self.ranges.iter().rev().find(|r| r.0 <= pointer).unwrap();
        Some(c + pointer - offset)
    }

    fn ranges_pointer(&self, c: u32) -> u32 {
        if c == 0xE7C7 {
            return 7457;
        }
        let (pointer, offset) = self.ranges.iter().rev().find(|r| r.1 <= c).unwrap();
        pointer + c - offset
    }
}

enum Out {
    Finished,
    Continue,
    Error,
    Items(Vec<u32>),
}
use Out::{Continue, Error, Finished};

fn item(c: u32) -> Out {
    Out::Items(vec![c])
}

fn ascii(b: u8) -> bool {
    b < 0x80
}

fn within(b: u8, low: u8, high: u8) -> bool {
    (low..=high).contains(&b)
}

/// The variables of every decoder, each named as in the standard.
#[derive(Default)]
struct Vars {
    code_point: u32,
    seen: u32,
    needed: u32,
    lower: u8,
    upper: u8,
    first: u8,
    second: u8,
    third: u8,
    leading: u8,
    jis0212: bool,
    state: Jp,
    output_state: Jp,
    output: bool,
    error_returned: bool,
    leading_byte: Option<u8>,
    leading_surrogate: Option<u32>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Jp {
    #[default]
    Ascii,
    Roman,
    Katakana,
    Leading,
    Trailing,
    EscapeStart,
    Escape,
}

/// The text of `bytes` in the encoding of that name, U+FFFD for each error, and how many errors there were.
pub fn decode(ix: &Indexes, name: &str, bytes: &[u8]) -> (String, usize) {
    let mut q: VecDeque<u8> = bytes.iter().copied().collect();
    let mut v = Vars { lower: 0x80, upper: 0xBF, ..Vars::default() };
    let (mut out, mut errors) = (String::new(), 0);
    loop {
        let byte = q.pop_front();
        let result = match name {
            "UTF-8" => utf_8(&mut v, &mut q, byte),
            "GBK" | "gb18030" => gb18030(ix, &mut v, &mut q, byte),
            "Big5" => big5(ix, &mut v, &mut q, byte),
            "EUC-JP" => euc_jp(ix, &mut v, &mut q, byte),
            "ISO-2022-JP" => iso_2022_jp(ix, &mut v, &mut q, byte),
            "Shift_JIS" => shift_jis(ix, &mut v, &mut q, byte),
            "EUC-KR" => euc_kr(ix, &mut v, &mut q, byte),
            "replacement" => match byte {
                None => Finished,
                Some(_) if !v.error_returned => {
                    v.error_returned = true;
                    Error
                }
                Some(_) => Finished,
            },
            "UTF-16BE" | "UTF-16LE" => utf_16(&mut v, &mut q, byte, name == "UTF-16BE"),
            "x-user-defined" => match byte {
                None => Finished,
                Some(b) if ascii(b) => item(b.into()),
                Some(b) => item(0xF780 + u32::from(b) - 0x80),
            },
            _ => match byte {
                None => Finished,
                Some(b) if ascii(b) => item(b.into()),
                Some(b) => ix.code_point(single(name).as_str(), usize::from(b) - 0x80).map_or(Error, item),
            },
        };
        match result {
            Finished => return (out, errors),
            Continue => {}
            Error => {
                errors += 1;
                out.push('\u{FFFD}');
            }
            Out::Items(items) => out.extend(items.into_iter().map(|c| char::from_u32(c).unwrap())),
        }
    }
}

fn single(name: &str) -> String {
    if name == "ISO-8859-8-I" {
        "iso-8859-8".into()
    } else {
        name.to_ascii_lowercase()
    }
}

fn utf_8(v: &mut Vars, q: &mut VecDeque<u8>, byte: Option<u8>) -> Out {
    let Some(b) = byte else {
        return if std::mem::take(&mut v.needed) != 0 { Error } else { Finished };
    };
    if v.needed == 0 {
        match b {
            0..=0x7F => return item(b.into()),
            0xC2..=0xDF => {
                v.needed = 1;
                v.code_point = u32::from(b & 0x1F);
            }
            0xE0..=0xEF => {
                if b == 0xE0 {
                    v.lower = 0xA0;
                }
                if b == 0xED {
                    v.upper = 0x9F;
                }
                v.needed = 2;
                v.code_point = u32::from(b & 0xF);
            }
            0xF0..=0xF4 => {
                if b == 0xF0 {
                    v.lower = 0x90;
                }
                if b == 0xF4 {
                    v.upper = 0x8F;
                }
                v.needed = 3;
                v.code_point = u32::from(b & 0x7);
            }
            _ => return Error,
        }
        return Continue;
    }
    let inside = within(b, v.lower, v.upper);
    (v.lower, v.upper) = (0x80, 0xBF);
    if !inside {
        (v.code_point, v.needed, v.seen) = (0, 0, 0);
        q.push_front(b);
        return Error;
    }
    v.code_point = (v.code_point << 6) | u32::from(b & 0x3F);
    v.seen += 1;
    if v.seen != v.needed {
        return Continue;
    }
    let c = v.code_point;
    (v.code_point, v.needed, v.seen) = (0, 0, 0);
    item(c)
}

fn gb18030(ix: &Indexes, v: &mut Vars, q: &mut VecDeque<u8>, byte: Option<u8>) -> Out {
    let Some(b) = byte else {
        let clear = (v.first, v.second, v.third) == (0, 0, 0);
        (v.first, v.second, v.third) = (0, 0, 0);
        return if clear { Finished } else { Error };
    };
    if v.third != 0 {
        let (first, second, third) = (v.first, v.second, v.third);
        (v.first, v.second, v.third) = (0, 0, 0);
        if !within(b, 0x30, 0x39) {
            q.push_front(b);
            q.push_front(third);
            q.push_front(second);
            return Error;
        }
        let pointer = (u32::from(first) - 0x81) * (10 * 126 * 10)
            + (u32::from(second) - 0x30) * (10 * 126)
            + (u32::from(third) - 0x81) * 10
            + u32::from(b)
            - 0x30;
        return ix.ranges_code_point(pointer).map_or(Error, item);
    }
    if v.second != 0 {
        if within(b, 0x81, 0xFE) {
            v.third = b;
            return Continue;
        }
        q.push_front(b);
        q.push_front(v.second);
        (v.first, v.second) = (0, 0);
        return Error;
    }
    if v.first != 0 {
        if within(b, 0x30, 0x39) {
            v.second = b;
            return Continue;
        }
        let leading = usize::from(std::mem::take(&mut v.first));
        let offset = if b < 0x7F { 0x40 } else { 0x41 };
        let pointer = (within(b, 0x40, 0x7E) || within(b, 0x80, 0xFE))
            .then(|| (leading - 0x81) * 190 + (usize::from(b) - offset));
        return found(pointer.and_then(|p| ix.code_point("gb18030", p)), q, b);
    }
    match b {
        0..=0x7F => item(b.into()),
        0x80 => item(0x20AC),
        0x81..=0xFE => {
            v.first = b;
            Continue
        }
        _ => Error,
    }
}

/// The end most two-byte decoders share.
fn found(c: Option<u32>, q: &mut VecDeque<u8>, b: u8) -> Out {
    if let Some(c) = c {
        return item(c);
    }
    if ascii(b) {
        q.push_front(b);
    }
    Error
}

/// The start they share: what to return at the end of the queue.
fn ended(v: &mut Vars) -> Out {
    if std::mem::take(&mut v.leading) != 0 {
        Error
    } else {
        Finished
    }
}

fn big5(ix: &Indexes, v: &mut Vars, q: &mut VecDeque<u8>, byte: Option<u8>) -> Out {
    let Some(b) = byte else { return ended(v) };
    if v.leading != 0 {
        let leading = usize::from(std::mem::take(&mut v.leading));
        let offset = if b < 0x7F { 0x40 } else { 0x62 };
        let pointer = (within(b, 0x40, 0x7E) || within(b, 0xA1, 0xFE))
            .then(|| (leading - 0x81) * 157 + (usize::from(b) - offset));
        match pointer {
            Some(1133) => return Out::Items(vec![0xCA, 0x304]),
            Some(1135) => return Out::Items(vec![0xCA, 0x30C]),
            Some(1164) => return Out::Items(vec![0xEA, 0x304]),
            Some(1166) => return Out::Items(vec![0xEA, 0x30C]),
            _ => {}
        }
        return found(pointer.and_then(|p| ix.code_point("big5", p)), q, b);
    }
    match b {
        0..=0x7F => item(b.into()),
        0x81..=0xFE => {
            v.leading = b;
            Continue
        }
        _ => Error,
    }
}

fn euc_jp(ix: &Indexes, v: &mut Vars, q: &mut VecDeque<u8>, byte: Option<u8>) -> Out {
    let Some(b) = byte else { return ended(v) };
    if v.leading == 0x8E && within(b, 0xA1, 0xDF) {
        v.leading = 0;
        return item(0xFF61 - 0xA1 + u32::from(b));
    }
    if v.leading == 0x8F && within(b, 0xA1, 0xFE) {
        v.jis0212 = true;
        v.leading = b;
        return Continue;
    }
    if v.leading != 0 {
        let leading = std::mem::take(&mut v.leading);
        let mut c = None;
        if within(leading, 0xA1, 0xFE) && within(b, 0xA1, 0xFE) {
            let pointer = (usize::from(leading) - 0xA1) * 94 + usize::from(b) - 0xA1;
            c = ix.code_point(if v.jis0212 { "jis0212" } else { "jis0208" }, pointer);
        }
        v.jis0212 = false;
        return found(c, q, b);
    }
    match b {
        0..=0x7F => item(b.into()),
        0x8E | 0x8F | 0xA1..=0xFE => {
            v.leading = b;
            Continue
        }
        _ => Error,
    }
}

fn shift_jis(ix: &Indexes, v: &mut Vars, q: &mut VecDeque<u8>, byte: Option<u8>) -> Out {
    let Some(b) = byte else { return ended(v) };
    if v.leading != 0 {
        let leading = usize::from(std::mem::take(&mut v.leading));
        let offset = if b < 0x7F { 0x40 } else { 0x41 };
        let leading_offset = if leading < 0xA0 { 0x81 } else { 0xC1 };
        let pointer = (within(b, 0x40, 0x7E) || within(b, 0x80, 0xFC))
            .then(|| (leading - leading_offset) * 188 + usize::from(b) - offset);
        if let Some(p @ 8836..=10715) = pointer {
            return item(0xE000 - 8836 + p as u32);
        }
        return found(pointer.and_then(|p| ix.code_point("jis0208", p)), q, b);
    }
    match b {
        0..=0x80 => item(b.into()),
        0xA1..=0xDF => item(0xFF61 - 0xA1 + u32::from(b)),
        0x81..=0x9F | 0xE0..=0xFC => {
            v.leading = b;
            Continue
        }
        _ => Error,
    }
}

fn euc_kr(ix: &Indexes, v: &mut Vars, q: &mut VecDeque<u8>, byte: Option<u8>) -> Out {
    let Some(b) = byte else { return ended(v) };
    if v.leading != 0 {
        let leading = usize::from(std::mem::take(&mut v.leading));
        let pointer = within(b, 0x41, 0xFE).then(|| (leading - 0x81) * 190 + (usize::from(b) - 0x41));
        return found(pointer.and_then(|p| ix.code_point("euc-kr", p)), q, b);
    }
    match b {
        0..=0x7F => item(b.into()),
        0x81..=0xFE => {
            v.leading = b;
            Continue
        }
        _ => Error,
    }
}

fn iso_2022_jp(ix: &Indexes, v: &mut Vars, q: &mut VecDeque<u8>, byte: Option<u8>) -> Out {
    match (v.state, byte) {
        (Jp::Ascii | Jp::Roman | Jp::Katakana | Jp::Leading, Some(0x1B)) => {
            v.state = Jp::EscapeStart;
            Continue
        }
        (Jp::Ascii | Jp::Roman | Jp::Katakana | Jp::Leading, None) => Finished,
        (Jp::Trailing, Some(0x1B)) => {
            v.state = Jp::EscapeStart;
            Error
        }
        (Jp::Trailing, b) => {
            v.state = Jp::Leading;
            let Some(b @ 0x21..=0x7E) = b else { return Error };
            let pointer = (usize::from(v.leading) - 0x21) * 94 + usize::from(b) - 0x21;
            ix.code_point("jis0208", pointer).map_or(Error, item)
        }
        (Jp::EscapeStart, b) => {
            if let Some(b @ (0x24 | 0x28)) = b {
                v.leading = b;
                v.state = Jp::Escape;
                return Continue;
            }
            if let Some(b) = b {
                q.push_front(b);
            }
            v.output = false;
            v.state = v.output_state;
            Error
        }
        (Jp::Escape, b) => {
            let leading = std::mem::take(&mut v.leading);
            let state = match (leading, b) {
                (0x28, Some(0x42)) => Some(Jp::Ascii),
                (0x28, Some(0x4A)) => Some(Jp::Roman),
                (0x28, Some(0x49)) => Some(Jp::Katakana),
                (0x24, Some(0x40 | 0x42)) => Some(Jp::Leading),
                _ => None,
            };
            if let Some(state) = state {
                (v.state, v.output_state) = (state, state);
                return if std::mem::replace(&mut v.output, true) { Error } else { Continue };
            }
            if let Some(b) = b {
                q.push_front(b);
            }
            q.push_front(leading);
            v.output = false;
            v.state = v.output_state;
            Error
        }
        (state, Some(b)) => {
            v.output = false;
            match (state, b) {
                (Jp::Roman, 0x5C) => item(0xA5),
                (Jp::Roman, 0x7E) => item(0x203E),
                (Jp::Ascii | Jp::Roman, 0..=0x7F) if b != 0x0E && b != 0x0F => item(b.into()),
                (Jp::Katakana, 0x21..=0x5F) => item(0xFF61 - 0x21 + u32::from(b)),
                (Jp::Leading, 0x21..=0x7E) => {
                    v.leading = b;
                    v.state = Jp::Trailing;
                    Continue
                }
                _ => Error,
            }
        }
    }
}

fn utf_16(v: &mut Vars, q: &mut VecDeque<u8>, byte: Option<u8>, big: bool) -> Out {
    let Some(b) = byte else {
        let clear = v.leading_byte.is_none() && v.leading_surrogate.is_none();
        (v.leading_byte, v.leading_surrogate) = (None, None);
        return if clear { Finished } else { Error };
    };
    let Some(leading) = v.leading_byte.take() else {
        v.leading_byte = Some(b);
        return Continue;
    };
    let unit = if big { u32::from(leading) << 8 | u32::from(b) } else { u32::from(b) << 8 | u32::from(leading) };
    if let Some(high) = v.leading_surrogate.take() {
        if (0xDC00..0xE000).contains(&unit) {
            return item(0x10000 + ((high - 0xD800) << 10) + (unit - 0xDC00));
        }
        q.push_front(b);
        q.push_front(leading);
        return Error;
    }
    match unit {
        0xD800..=0xDBFF => {
            v.leading_surrogate = Some(unit);
            Continue
        }
        0xDC00..=0xDFFF => Error,
        _ => item(unit),
    }
}

/// `text` in the encoding of that name, `&#1234;` for each error, and how many errors there were. Not for the
/// encodings that have no encoder.
pub fn encode(ix: &Indexes, name: &str, text: &str) -> (Vec<u8>, usize) {
    let (mut out, mut errors, mut state) = (Vec::new(), 0, Jp::Ascii);
    for c in text.chars() {
        let c = u32::from(c);
        let result =
            if name == "ISO-2022-JP" { to_iso_2022_jp(ix, &mut state, c, &mut out) } else { bytes(ix, name, c) };
        match result {
            Ok(b) => out.extend(b),
            Err(c) => {
                errors += 1;
                out.extend(format!("&#{c};").bytes());
            }
        }
    }
    if state != Jp::Ascii {
        out.extend(b"\x1B(B");
    }
    (out, errors)
}

fn pair(pointer: usize, by: usize, lead: usize, offset: impl Fn(usize) -> usize) -> Vec<u8> {
    vec![(pointer / by + lead) as u8, (pointer % by + offset(pointer % by)) as u8]
}

fn bytes(ix: &Indexes, name: &str, c: u32) -> Result<Vec<u8>, u32> {
    if c < 0x80 {
        return Ok(vec![c as u8]);
    }
    let dash = if c == 0x2212 { 0xFF0D } else { c };
    let kana = (0xFF61..=0xFF9F).contains(&c).then(|| (c - 0xFF61 + 0xA1) as u8);
    Ok(match name {
        "UTF-8" => {
            let (count, offset) = match c {
                0x80..=0x7FF => (1, 0xC0),
                0x800..=0xFFFF => (2, 0xE0),
                _ => (3, 0xF0),
            };
            let mut b = vec![((c >> (6 * count)) + offset) as u8];
            b.extend((0..count).rev().map(|i| (0x80 | (c >> (6 * i) & 0x3F)) as u8));
            b
        }
        "GBK" | "gb18030" => {
            const SIDE: [(u32, [u8; 2]); 18] = [
                (0xE78D, [0xA6, 0xD9]),
                (0xE78E, [0xA6, 0xDA]),
                (0xE78F, [0xA6, 0xDB]),
                (0xE790, [0xA6, 0xDC]),
                (0xE791, [0xA6, 0xDD]),
                (0xE792, [0xA6, 0xDE]),
                (0xE793, [0xA6, 0xDF]),
                (0xE794, [0xA6, 0xEC]),
                (0xE795, [0xA6, 0xED]),
                (0xE796, [0xA6, 0xF3]),
                (0xE81E, [0xFE, 0x59]),
                (0xE826, [0xFE, 0x61]),
                (0xE82B, [0xFE, 0x66]),
                (0xE82C, [0xFE, 0x67]),
                (0xE832, [0xFE, 0x6D]),
                (0xE843, [0xFE, 0x7E]),
                (0xE854, [0xFE, 0x90]),
                (0xE864, [0xFE, 0xA0]),
            ];
            if c == 0xE5E5 {
                return Err(c);
            }
            if name == "GBK" && c == 0x20AC {
                return Ok(vec![0x80]);
            }
            if let Some(s) = SIDE.iter().find(|s| s.0 == c) {
                return Ok(s.1.to_vec());
            }
            if let Some(p) = ix.pointer("gb18030", c) {
                return Ok(pair(p, 190, 0x81, |t| if t < 0x3F { 0x40 } else { 0x41 }));
            }
            if name == "GBK" {
                return Err(c);
            }
            let p = ix.ranges_pointer(c);
            vec![
                (p / 12600 + 0x81) as u8,
                (p % 12600 / 1260 + 0x30) as u8,
                (p % 1260 / 10 + 0x81) as u8,
                (p % 10 + 0x30) as u8,
            ]
        }
        "Big5" => {
            let (first, last) = *ix.back["big5"].get(&c).ok_or(c)?;
            let p = if [0x2550, 0x255E, 0x2561, 0x256A, 0x5341, 0x5345].contains(&c) { last } else { first };
            pair(p, 157, 0x81, |t| if t < 0x3F { 0x40 } else { 0x62 })
        }
        "EUC-KR" => pair(ix.pointer("euc-kr", c).ok_or(c)?, 190, 0x81, |_| 0x41),
        "EUC-JP" | "Shift_JIS" if c == 0xA5 => vec![0x5C],
        "EUC-JP" | "Shift_JIS" if c == 0x203E => vec![0x7E],
        "Shift_JIS" if c == 0x80 => vec![0x80],
        "EUC-JP" => match kana {
            Some(b) => vec![0x8E, b],
            None => pair(ix.pointer("jis0208", dash).ok_or(c)?, 94, 0xA1, |_| 0xA1),
        },
        "Shift_JIS" => match kana {
            Some(b) => vec![b],
            None => {
                let p = ix.pointer("shift_jis", dash).ok_or(c)?;
                let lead = if p / 188 < 0x1F { 0x81 } else { 0xC1 };
                pair(p, 188, lead, |t| if t < 0x3F { 0x40 } else { 0x41 })
            }
        },
        "x-user-defined" if (0xF780..=0xF7FF).contains(&c) => vec![(c - 0xF780 + 0x80) as u8],
        "x-user-defined" => return Err(c),
        _ => vec![(ix.pointer(&single(name), c).ok_or(c)? + 0x80) as u8],
    })
}

fn to_iso_2022_jp(ix: &Indexes, state: &mut Jp, c: u32, out: &mut Vec<u8>) -> Result<Vec<u8>, u32> {
    loop {
        // each turn is the standard's handler run on the character given back
        if matches!(state, Jp::Ascii | Jp::Roman) && [0x0E, 0x0F, 0x1B].contains(&c) {
            return Err(0xFFFD);
        }
        if *state == Jp::Ascii && c < 0x80 {
            return Ok(vec![c as u8]);
        }
        if *state == Jp::Roman && ((c < 0x80 && c != 0x5C && c != 0x7E) || c == 0xA5 || c == 0x203E) {
            return Ok(vec![match c {
                0xA5 => 0x5C,
                0x203E => 0x7E,
                c => c as u8,
            }]);
        }
        if c < 0x80 {
            *state = Jp::Ascii;
            out.extend(b"\x1B(B");
            continue;
        }
        if c == 0xA5 || c == 0x203E {
            *state = Jp::Roman;
            out.extend(b"\x1B(J");
            continue;
        }
        let wide = match c {
            0x2212 => 0xFF0D,
            0xFF61..=0xFF9F => ix.code_point("iso-2022-jp-katakana", (c - 0xFF61) as usize).unwrap(),
            c => c,
        };
        let Some(p) = ix.pointer("jis0208", wide) else {
            if *state == Jp::Leading {
                *state = Jp::Ascii;
                out.extend(b"\x1B(B");
                continue;
            }
            return Err(c);
        };
        if *state != Jp::Leading {
            *state = Jp::Leading;
            out.extend(b"\x1B$B");
            continue;
        }
        return Ok(pair(p, 94, 0x21, |_| 0x21));
    }
}
