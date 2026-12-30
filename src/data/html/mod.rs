//! HTML as the HTML Standard has it: reading markup of any quality as a stream of tokens.

mod doctype;
mod entities;
mod page;
mod rules;
mod tags;
mod tokenizer;
mod tree;
mod write;

pub use doctype::HtmlQuirks;
pub use page::HtmlReport;

use super::error::{DataError, Pos};
use super::json::Step;
use super::ReadOptions;
use crate::web::encoding::{Decoder, Encoding};
use std::fmt;
pub(crate) use tokenizer::named_reference;
use tokenizer::{Mode, Tokenizer};

/// Whether one of HTML's own elements has no end tag, and nothing in it: `<br>`.
pub(crate) fn is_void(name: &str) -> bool {
    tags::Tag::of(name).is_void()
}

/// Whether the text in one of HTML's own elements is written as it is, with no escapes: `<script>`.
pub(crate) fn holds_raw_text(name: &str) -> bool {
    tags::Tag::of(name).holds_raw_text(false)
}

/// How much of a page is looked at for the encoding it declares, as browsers do.
const HEAD: usize = 1024;

/// How HTML is read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HtmlOptions {
    /// The encoding, where something outside the page says it, such as the `charset` of an HTTP `Content-Type`. It
    /// wins over what the page declares; only a byte order mark wins over it. By default (`None`) the page is asked.
    pub encoding: Option<Encoding>,
    /// The encoding of a page that nothing says one for (default UTF-8). Browsers take
    /// [`Encoding::Windows1252`](crate::web::encoding::Encoding::Windows1252) in most countries.
    pub fallback: Encoding,
    /// Read as a browser that runs scripts does (default false): what is in a `<noscript>` is then text, not markup.
    pub scripting: bool,
    /// How many of the page's errors to keep, for [`HtmlReader::errors`] (default 0). Looking for them takes a little time.
    pub max_errors: usize,
}

/// One thing an [`HtmlReader`] found.
///
/// These are the page's tokens as they were written, not its finished tree: HTML leaves out tags (`<p>one<p>two`), and its
/// rules move and repeat elements that are misplaced.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HtmlEvent {
    /// A start tag.
    Start {
        /// The element's name, ASCII letters in lower case (SVG's too: `foreignobject`).
        name: String,
        /// Its attributes, in order; of those with the same name, the first.
        attrs: Vec<HtmlAttr>,
        /// Whether it ends in `/>`. That means something only in SVG and MathML: `<div/>` is a plain `<div>`.
        self_closing: bool,
    },
    /// An end tag, whether or not an element of that name is open.
    End {
        /// The element's name, ASCII letters in lower case.
        name: String,
    },
    /// A whole run of text between tags, comments and the like, with character references decoded and line ends as `\n`.
    /// Never split by how the input was fed. NUL characters are kept in plain text, where a browser drops them, and are
    /// U+FFFD elsewhere.
    Text(String),
    /// A comment's text. What HTML takes for a broken comment, such as `<!x>` and `</ x>`, is one too.
    Comment(String),
    /// A processing instruction, `<?target data?>`.
    Instruction {
        /// The instruction's target name.
        target: String,
        /// Everything after the target and its whitespace.
        data: String,
    },
    /// A `<!DOCTYPE>`.
    Doctype {
        /// The name, in lower case: `html`.
        name: Option<String>,
        /// The public identifier, if there is one (it may be empty).
        public: Option<String>,
        /// The system identifier, if there is one (it may be empty).
        system: Option<String>,
        /// Whether it is broken so that a browser shows the page as very old ones did ("quirks mode").
        force_quirks: bool,
    },
}

/// An attribute of an [`HtmlEvent::Start`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HtmlAttr {
    /// The name, ASCII letters in lower case.
    pub name: String,
    /// The value, with character references decoded; empty where there is none (`<input disabled>`).
    pub value: String,
    /// Where the name starts.
    pub pos: Pos,
}

/// Something in a page that is not as the HTML Standard wants it. Reading goes on as the standard says it must.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HtmlError {
    /// The error's name, such as `eof-in-comment`. For errors in the text of a page it is the standard's, whose
    /// [list](https://html.spec.whatwg.org/multipage/parsing.html#parse-errors) says what each means. The standard has no names
    /// for how elements are placed; these are brightkiln's, for whole pages only:
    ///
    /// - `missing-doctype`, `obsolete-doctype` (one other than `<!DOCTYPE html>`), `unexpected-doctype`
    /// - `unexpected-start-tag`, `unexpected-end-tag`: a tag that has no business there; most are left out
    /// - `unclosed-element`: an element that was still open when something closed around it, or at the page's end
    /// - `misnested-end-tag`: `</b>` in `<b><i></b></i>`
    /// - `misplaced-in-table`: what cannot be in a table and is put before it, or left out
    /// - `unexpected-in-frameset`, `unexpected-in-noscript`, `unexpected-after-body`
    /// - `unexpected-namespace`: an `xmlns` on SVG or MathML that says something else
    pub code: &'static str,
    /// Where it is: at the character that showed it, or the input's end.
    pub pos: Pos,
}

impl HtmlEvent {
    /// A DOCTYPE's text as the tree keeps it.
    pub(crate) fn doctype_text(&self) -> Option<String> {
        match self {
            HtmlEvent::Doctype { name, public, system, force_quirks } => {
                Some(doctype::text(name.as_deref(), public.as_deref(), system.as_deref(), *force_quirks))
            }
            _ => None,
        }
    }
}

impl fmt::Display for HtmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, column {}: {}", self.pos.line, self.pos.column, self.code)
    }
}

/// Reads HTML a piece at a time, however the pieces are cut. Bad markup never fails: it is read as browsers read it. Only the
/// limits do ([`ReadOptions::limits`](super::ReadOptions::limits): the input's size, and the length of a text, a tag or a
/// comment).
///
/// The input is bytes in any of the web's encodings. Which one is settled from its first 1024 bytes, so no event comes before
/// those (or [`HtmlReader::finish`]) unless [`HtmlOptions::encoding`] names it; a
/// `<meta charset>` further on is not looked at. Lines, columns and offsets are those of the
/// text; the offset counts bytes of its UTF-8 form, which are the input's own when that is well-formed UTF-8.
///
/// What is in `<script>`, `<style>`, `<textarea>` and the like is text. Whether a `<title>` or a `<![CDATA[` is inside SVG
/// or MathML, where they are read differently, is told from the tags; where those are badly nested a browser may see it
/// otherwise.
///
/// ```
/// use brightkiln::data::{HtmlEvent, HtmlReader, ReadOptions, Step};
///
/// let mut r = HtmlReader::new(&ReadOptions::default());
/// r.feed(b"<p class=intro>Fish &amp; ch").unwrap();
/// r.feed(b"ips<br>").unwrap();
/// r.finish();
/// let mut events = Vec::new();
/// while let Step::Event(e, _) = r.next().unwrap() {
///     events.push(e);
/// }
/// assert!(matches!(&events[0], HtmlEvent::Start { name, attrs, .. } if name == "p" && attrs[0].value == "intro"));
/// assert_eq!(events[1], HtmlEvent::Text("Fish & chips".into()));
/// assert_eq!(events.len(), 3);
/// ```
#[derive(Debug)]
pub struct HtmlReader {
    opts: ReadOptions,
    fed: u64,
    finished: bool,
    /// The input's start, until its encoding is known.
    head: Vec<u8>,
    decoder: Option<Decoder>,
    tokens: Tokenizer,
    foreign: Foreign,
    failed: Option<DataError>,
}

impl HtmlReader {
    /// A reader with nothing fed yet.
    pub fn new(opts: &ReadOptions) -> HtmlReader {
        HtmlReader {
            opts: *opts,
            fed: 0,
            finished: false,
            head: Vec::new(),
            decoder: None,
            tokens: Tokenizer::new(opts.limits.max_string, opts.html.max_errors),
            foreign: Foreign::default(),
            failed: None,
        }
    }

    /// Hands the reader more input.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), DataError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        if self.finished {
            return Err(DataError::plain("no more input can be fed after finish"));
        }
        self.fed = self.fed.saturating_add(bytes.len() as u64);
        let max = self.opts.limits.max_input;
        if self.fed > max {
            let e = DataError::plain(format!("the input is larger than the limit of {max} bytes"));
            self.failed = Some(e.clone());
            return Err(e);
        }
        if let Some(decoder) = &mut self.decoder {
            decoder.decode(bytes, self.tokens.input());
        } else {
            self.head.extend_from_slice(bytes);
            self.start();
        }
        Ok(())
    }

    /// Says that all input has been fed.
    pub fn finish(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.start();
        if let Some(decoder) = &mut self.decoder {
            decoder.finish(self.tokens.input());
        }
        self.tokens.finish();
    }

    /// Settles the encoding once enough of the input is there.
    fn start(&mut self) {
        let enough = |n| self.finished || self.head.len() >= n;
        if self.decoder.is_some() || !enough(3) {
            return;
        }
        let Settled { encoding, certain, mark } = settle(&self.head, &self.opts.html);
        if !certain && !enough(HEAD) {
            return;
        }
        if encoding == Encoding::Utf8 {
            self.tokens.skip(mark);
        }
        let mut decoder = encoding.decoder();
        decoder.decode(&std::mem::take(&mut self.head)[mark..], self.tokens.input());
        self.decoder = Some(decoder);
    }

    /// The encoding the input is read in, once it is settled.
    pub fn encoding(&self) -> Option<Encoding> {
        self.decoder.as_ref().map(Decoder::encoding)
    }

    /// Where the reader is: the first character it has not used.
    pub fn position(&self) -> Pos {
        self.tokens.position()
    }

    /// The errors found so far, the first [`HtmlOptions::max_errors`] of them, in the order they were met. These are the
    /// ones of single tokens and characters; those of how elements are nested take the whole tree.
    pub fn errors(&self) -> &[HtmlError] {
        &self.tokens.errors
    }

    /// How many byte sequences so far were not valid in the encoding; each reads as U+FFFD.
    pub fn decode_errors(&self) -> usize {
        self.decoder.as_ref().map_or(0, Decoder::errors)
    }

    /// The next event, [`Step::NeedMore`] or [`Step::End`].
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Step<HtmlEvent>, DataError> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        let step = self.tokens.next().inspect_err(|e| self.failed = Some(e.clone()))?;
        match &step {
            Step::Event(HtmlEvent::Start { name, attrs, self_closing }, _) => {
                if self.foreign.start(name, attrs, *self_closing) {
                    if let Some(mode) = mode_of(name, self.opts.html.scripting) {
                        self.tokens.set_mode(mode);
                    }
                }
            }
            Step::Event(HtmlEvent::End { name }, _) => self.foreign.end(name),
            _ => {}
        }
        self.tokens.cdata = self.foreign.inside();
        Ok(step)
    }
}

/// The encoding to read a page in.
#[derive(Clone, Copy, Debug)]
struct Settled {
    encoding: Encoding,
    /// Whether nothing in the page can change it: not its first bytes, nor a `<meta>` further on.
    certain: bool,
    /// How long the byte order mark is.
    mark: usize,
}

/// Finds a page's encoding from its first bytes.
fn settle(bytes: &[u8], html: &HtmlOptions) -> Settled {
    if let Some((encoding, mark)) = Encoding::from_bom(bytes) {
        return Settled { encoding, certain: true, mark };
    }
    if let Some(encoding) = html.encoding {
        return Settled { encoding, certain: true, mark: 0 };
    }
    let encoding = Encoding::from_html(&bytes[..bytes.len().min(HEAD)]).unwrap_or(html.fallback);
    Settled { encoding, certain: false, mark: 0 }
}

/// How what is in an HTML element is read, if not as markup.
fn mode_of(name: &str, scripting: bool) -> Option<Mode> {
    Some(match name {
        "title" | "textarea" => Mode::Rcdata,
        "style" | "xmp" | "iframe" | "noembed" | "noframes" => Mode::Rawtext,
        "noscript" if scripting => Mode::Rawtext,
        "script" => Mode::Script,
        "plaintext" => Mode::Plaintext,
        _ => return None,
    })
}

/// The start tags that end SVG and MathML when they are met there (`font` does too, with some attributes).
const BREAKOUT: [&str; 44] = [
    "b",
    "big",
    "blockquote",
    "body",
    "br",
    "center",
    "code",
    "dd",
    "div",
    "dl",
    "dt",
    "em",
    "embed",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "hr",
    "i",
    "img",
    "li",
    "listing",
    "menu",
    "meta",
    "nobr",
    "ol",
    "p",
    "pre",
    "ruby",
    "s",
    "small",
    "span",
    "strong",
    "strike",
    "sub",
    "sup",
    "table",
    "tt",
    "u",
    "ul",
    "var",
];

/// Whether a start tag ends the SVG or MathML it is met in.
fn breaks_out(name: &str, attrs: &[HtmlAttr]) -> bool {
    BREAKOUT.contains(&name) || (name == "font" && attrs.iter().any(|a| matches!(&*a.name, "color" | "face" | "size")))
}

/// The elements inside SVG or MathML whose own content is HTML again.
const HTML_INSIDE: [&str; 9] = ["foreignobject", "desc", "title", "mi", "mo", "mn", "ms", "mtext", "annotation-xml"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    Svg,
    Math,
    /// The one of [`HTML_INSIDE`] at this place.
    Html(u8),
    /// MathML's `annotation-xml` that does not say it holds HTML: SVG can start in it.
    Annotation,
}

impl Open {
    fn is(self, name: &str) -> bool {
        name == match self {
            Open::Svg => "svg",
            Open::Math => "math",
            Open::Html(i) => HTML_INSIDE[usize::from(i)],
            Open::Annotation => "annotation-xml",
        }
    }
}

/// Follows the tags into SVG and MathML and out again, by the elements that matter for it. Tree building knows this exactly;
/// a stream of tokens has only this.
#[derive(Debug, Default)]
struct Foreign {
    open: Vec<Open>,
}

impl Foreign {
    /// Whether the elements read next are SVG's or MathML's.
    fn inside(&self) -> bool {
        self.open.last().is_some_and(|o| !matches!(o, Open::Html(_)))
    }

    /// Whether the element that starts here is HTML's own.
    fn start(&mut self, name: &str, attrs: &[HtmlAttr], self_closing: bool) -> bool {
        if self.inside() && breaks_out(name, attrs) {
            self.leave();
        }
        let html = !self.inside();
        if self_closing {
            return html;
        }
        let point = |of: &[&str]| {
            of.contains(&name)
                .then(|| HTML_INSIDE.iter().position(|n| *n == name))
                .flatten()
                .map(|i| Open::Html(i as u8))
        };
        let open = match (self.open.last(), name) {
            (None | Some(Open::Html(_) | Open::Annotation), "svg") => Some(Open::Svg),
            (None | Some(Open::Html(_)), "math") => Some(Open::Math),
            (Some(Open::Svg), "svg") => Some(Open::Svg),
            (Some(Open::Math), "math") => Some(Open::Math),
            (Some(Open::Svg), _) => point(&HTML_INSIDE[..3]),
            (Some(Open::Math), "annotation-xml") => {
                let html = |v: &str| ["text/html", "application/xhtml+xml"].iter().any(|t| v.eq_ignore_ascii_case(t));
                let holds = attrs.iter().any(|a| a.name == "encoding" && html(&a.value));
                Some(if holds { Open::Html(8) } else { Open::Annotation })
            }
            (Some(Open::Math), _) => point(&HTML_INSIDE[3..8]),
            _ => None,
        };
        self.open.extend(open);
        html
    }

    fn end(&mut self, name: &str) {
        if self.inside() && matches!(name, "p" | "br") {
            return self.leave();
        }
        // its own end tag, or that of the element around it when its own is missing
        let n = self.open.iter().rev().take(2).position(|o| o.is(name));
        if let Some(n) = n {
            self.open.truncate(self.open.len() - n - 1);
        }
    }

    /// Back to the nearest HTML.
    fn leave(&mut self) {
        while self.inside() {
            self.open.pop();
        }
    }
}

#[cfg(test)]
mod tests;
