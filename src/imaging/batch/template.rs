//! Output names for batch runs: [`Template`].

use super::super::ImagingError;
use std::fmt;

/// A field of a [`Template`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    Stem,
    Name,
    Ext,
    SrcExt,
    Dir,
    /// The item's index, zero-padded to this many digits (0: not padded).
    Index(u8),
    Width,
    Height,
    Format,
    /// The frame, zero-padded to this many digits (0: not padded).
    Frame(u8),
}

impl Field {
    /// Whether the field is only known once the item has been processed.
    pub(crate) fn late(self) -> bool {
        matches!(self, Field::Width | Field::Height | Field::Frame(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Lit(String),
    Field(Field),
}

/// How a batch run names its output files: text with fields in braces, `/` between folders.
///
/// | Field | Value |
/// |---|---|
/// | `{stem}` | the input's file name without its last extension (`photo` for `photo.jpg`) |
/// | `{name}` | the input's file name (`photo.jpg`) |
/// | `{ext}` | the output format's extension ([`Format::extension`](super::super::Format::extension); `pfm` for PFM) |
/// | `{src_ext}` | the input's extension as written (`JPG` for `IMG_1.JPG`; empty when it has none) |
/// | `{dir}` | the input's folder inside a folder input, `/` between parts (empty at its top and for other inputs) |
/// | `{index}`, `{index:N}` | the item's index from 0, the second zero-padded to N digits (1 to 20) |
/// | `{width}`, `{height}` | the written image's size |
/// | `{format}` | the output format's name ([`Format::name`](super::super::Format::name): `PNG`, `WebP`, ...) |
/// | `{frame}`, `{frame:N}` | the frame from 0 when an animation is written as frames, else 0 |
///
/// `{{` and `}}` give braces. Empty parts between slashes are dropped after the fields are filled in, so
/// `{dir}/{stem}.{ext}` works at the top of a folder too. A name stays inside the output folder: it may not start
/// or end with `/`, hold `\` or NUL, or have a `.` or `..` part (on Windows, no `:` either); a template that breaks
/// this in its own text is refused here, with the column (counted in characters from 1), and a name made from
/// fields that breaks it fails its item.
///
/// ```
/// use brightkiln::imaging::batch::Template;
///
/// let t = Template::parse("thumbs/{stem}_{index:3}.{ext}").unwrap();
/// assert_eq!(t.text(), "thumbs/{stem}_{index:3}.{ext}");
/// assert_eq!(Template::default().text(), "{stem}.{ext}");
/// let e = Template::parse("{stem}.{colour}").unwrap_err();
/// assert_eq!(e.to_string(), "column 8: unknown field {colour}");
/// assert_eq!(Template::parse("../{name}").unwrap_err().column, 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    text: String,
    parts: Vec<Part>,
}

/// Why [`Template::parse`] refused a template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateError {
    /// Where the problem starts, in characters from 1.
    pub column: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for TemplateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "column {}: {}", self.column, self.message)
    }
}

impl std::error::Error for TemplateError {}

fn err(column: usize, message: impl Into<String>) -> TemplateError {
    TemplateError { column, message: message.into() }
}

impl Default for Template {
    /// `{stem}.{ext}`.
    fn default() -> Template {
        Template {
            text: "{stem}.{ext}".into(),
            parts: vec![Part::Field(Field::Stem), Part::Lit(".".into()), Part::Field(Field::Ext)],
        }
    }
}

/// The values a template is filled in with. `None` sizes and frame are not known yet.
#[derive(Clone, Debug, Default)]
pub(crate) struct Fields<'a> {
    pub stem: &'a str,
    pub name: &'a str,
    pub ext: &'a str,
    pub src_ext: &'a str,
    pub dir: &'a str,
    pub index: usize,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub format: &'a str,
    pub frame: Option<usize>,
}

fn field(name: &str, column: usize) -> Result<Field, TemplateError> {
    let (base, width) = match name.split_once(':') {
        Some((b, n)) => (b, Some(n)),
        None => (name, None),
    };
    let pad = match width {
        None => 0,
        Some(n) => {
            if base != "index" && base != "frame" {
                return Err(err(column, format!("only {{index}} and {{frame}} take a width, not {{{name}}}")));
            }
            match n.parse::<u8>() {
                Ok(v) if (1..=20).contains(&v) && n.bytes().all(|b| b.is_ascii_digit()) => v,
                _ => return Err(err(column, format!("the width in {{{name}}} must be a number from 1 to 20"))),
            }
        }
    };
    Ok(match base {
        "stem" => Field::Stem,
        "name" => Field::Name,
        "ext" => Field::Ext,
        "src_ext" => Field::SrcExt,
        "dir" => Field::Dir,
        "index" => Field::Index(pad),
        "width" => Field::Width,
        "height" => Field::Height,
        "format" => Field::Format,
        "frame" => Field::Frame(pad),
        _ => return Err(err(column, format!("unknown field {{{name}}}"))),
    })
}

/// A character that may not appear in a name, with what to say about it.
fn bad_char(c: char) -> Option<&'static str> {
    match c {
        '\\' => Some("a name may not hold \\ (use / between folders)"),
        '\0' => Some("a name may not hold NUL"),
        ':' if cfg!(windows) => Some("a name may not hold : on Windows"),
        _ => None,
    }
}

impl Template {
    /// Reads a template (see [`Template`] for the fields and rules).
    pub fn parse(text: &str) -> Result<Template, TemplateError> {
        if text.is_empty() {
            return Err(err(1, "the template is empty"));
        }
        let chars: Vec<char> = text.chars().collect();
        let mut parts: Vec<Part> = Vec::new();
        let mut lit = String::new();
        // The current folder part: its first column, whether it holds a field, and its literal text.
        let (mut seg_col, mut seg_field, mut seg_text) = (1usize, false, String::new());
        let end_seg = |col: usize, field: bool, t: &str| -> Result<(), TemplateError> {
            if !field && (t == "." || t == "..") {
                return Err(err(col, format!("a name may not have a {t} part (it must stay in the output folder)")));
            }
            Ok(())
        };
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            let col = i + 1;
            match c {
                '{' if chars.get(i + 1) == Some(&'{') => {
                    lit.push('{');
                    seg_text.push('{');
                    i += 2;
                    continue;
                }
                '}' if chars.get(i + 1) == Some(&'}') => {
                    lit.push('}');
                    seg_text.push('}');
                    i += 2;
                    continue;
                }
                '{' => {
                    let Some(close) = chars[i + 1..].iter().position(|&c| c == '}') else {
                        return Err(err(col, "{ is not closed (write {{ for a brace)"));
                    };
                    let name: String = chars[i + 1..i + 1 + close].iter().collect();
                    if name.contains('{') {
                        return Err(err(col, "{ is not closed (write {{ for a brace)"));
                    }
                    let f = field(&name, col)?;
                    if !lit.is_empty() {
                        parts.push(Part::Lit(std::mem::take(&mut lit)));
                    }
                    parts.push(Part::Field(f));
                    seg_field = true;
                    i += close + 2;
                    continue;
                }
                '}' => return Err(err(col, "} without { (write }} for a brace)")),
                '/' => {
                    if i == 0 {
                        return Err(err(col, "a name may not start with / (it must stay in the output folder)"));
                    }
                    if i + 1 == chars.len() {
                        return Err(err(col, "a name may not end with /"));
                    }
                    end_seg(seg_col, seg_field, &seg_text)?;
                    (seg_col, seg_field) = (col + 1, false);
                    seg_text.clear();
                }
                c => {
                    if let Some(m) = bad_char(c) {
                        return Err(err(col, m));
                    }
                    seg_text.push(c);
                }
            }
            lit.push(c);
            i += 1;
        }
        end_seg(seg_col, seg_field, &seg_text)?;
        if !lit.is_empty() {
            parts.push(Part::Lit(lit));
        }
        Ok(Template { text: text.into(), parts })
    }

    /// The template's text, as given.
    pub fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn uses(&self, f: impl Fn(Field) -> bool) -> bool {
        self.parts.iter().any(|p| matches!(p, Part::Field(x) if f(*x)))
    }

    /// Fills in the fields. Unknown sizes and frames are written as NUL (only in collision keys).
    pub(crate) fn fill(&self, v: &Fields) -> String {
        let mut s = String::new();
        let num = |s: &mut String, n: Option<u64>, pad: u8| match n {
            Some(n) => s.push_str(&format!("{n:0width$}", width = pad as usize)),
            None => s.push('\0'),
        };
        for p in &self.parts {
            match p {
                Part::Lit(t) => s.push_str(t),
                Part::Field(f) => match *f {
                    Field::Stem => s.push_str(v.stem),
                    Field::Name => s.push_str(v.name),
                    Field::Ext => s.push_str(v.ext),
                    Field::SrcExt => s.push_str(v.src_ext),
                    Field::Dir => s.push_str(v.dir),
                    Field::Index(pad) => num(&mut s, Some(v.index as u64), pad),
                    Field::Width => num(&mut s, v.width.map(u64::from), 0),
                    Field::Height => num(&mut s, v.height.map(u64::from), 0),
                    Field::Format => s.push_str(v.format),
                    Field::Frame(pad) => num(&mut s, v.frame.map(|f| f as u64), pad),
                },
            }
        }
        s
    }
}

/// Checks a filled-in name (`key`: NUL stands for a field not known yet) and drops empty parts.
pub(crate) fn clean(name: &str, key: bool) -> Result<String, ImagingError> {
    let bad = |m: &str| ImagingError::invalid(format!("the output name {:?} {m}", name.replace('\0', "?")));
    let mut parts = Vec::new();
    for p in name.split('/') {
        if p.is_empty() {
            continue;
        }
        if p == "." || p == ".." {
            return Err(bad("has a . or .. part (names stay in the output folder)"));
        }
        for c in p.chars() {
            if c == '\0' && key {
                continue;
            }
            if let Some(m) = bad_char(c) {
                return Err(bad(&format!("is refused: {m}")));
            }
        }
        parts.push(p);
    }
    if parts.is_empty() {
        return Err(bad("is empty"));
    }
    Ok(parts.join("/"))
}
