//! What an HTML page's DOCTYPE says: which of the three ways of browsers it is shown in, and the text the tree keeps of it.

use super::super::error::DataError;
use super::super::json::Step;
use super::super::tree::{Data, Document};
use super::tokenizer::Tokenizer;
use super::HtmlEvent;

/// How a browser treats a page, from its DOCTYPE: old pages are shown with the mistakes of the browsers they were made for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HtmlQuirks {
    /// As the standards say: a page with `<!DOCTYPE html>`.
    #[default]
    No,
    /// "Limited-quirks mode": only the height of lines in tables differs.
    Limited,
    /// "Quirks mode": a page without a DOCTYPE, or with a very old or broken one.
    Full,
}

/// The starts of the public identifiers of pages in quirks mode, in lower case.
static QUIRKS: [&str; 55] = [
    "+//silmaril//dtd html pro v0r11 19970101//",
    "-//as//dtd html 3.0 aswedit + extensions//",
    "-//advasoft ltd//dtd html 3.0 aswedit + extensions//",
    "-//ietf//dtd html 2.0 level 1//",
    "-//ietf//dtd html 2.0 level 2//",
    "-//ietf//dtd html 2.0 strict level 1//",
    "-//ietf//dtd html 2.0 strict level 2//",
    "-//ietf//dtd html 2.0 strict//",
    "-//ietf//dtd html 2.0//",
    "-//ietf//dtd html 2.1e//",
    "-//ietf//dtd html 3.0//",
    "-//ietf//dtd html 3.2 final//",
    "-//ietf//dtd html 3.2//",
    "-//ietf//dtd html 3//",
    "-//ietf//dtd html level 0//",
    "-//ietf//dtd html level 1//",
    "-//ietf//dtd html level 2//",
    "-//ietf//dtd html level 3//",
    "-//ietf//dtd html strict level 0//",
    "-//ietf//dtd html strict level 1//",
    "-//ietf//dtd html strict level 2//",
    "-//ietf//dtd html strict level 3//",
    "-//ietf//dtd html strict//",
    "-//ietf//dtd html//",
    "-//metrius//dtd metrius presentational//",
    "-//microsoft//dtd internet explorer 2.0 html strict//",
    "-//microsoft//dtd internet explorer 2.0 html//",
    "-//microsoft//dtd internet explorer 2.0 tables//",
    "-//microsoft//dtd internet explorer 3.0 html strict//",
    "-//microsoft//dtd internet explorer 3.0 html//",
    "-//microsoft//dtd internet explorer 3.0 tables//",
    "-//netscape comm. corp.//dtd html//",
    "-//netscape comm. corp.//dtd strict html//",
    "-//o'reilly and associates//dtd html 2.0//",
    "-//o'reilly and associates//dtd html extended 1.0//",
    "-//o'reilly and associates//dtd html extended relaxed 1.0//",
    "-//sq//dtd html 2.0 hotmetal + extensions//",
    "-//softquad software//dtd hotmetal pro 6.0::19990601::extensions to html 4.0//",
    "-//softquad//dtd hotmetal pro 4.0::19971010::extensions to html 4.0//",
    "-//spyglass//dtd html 2.0 extended//",
    "-//sun microsystems corp.//dtd hotjava html//",
    "-//sun microsystems corp.//dtd hotjava strict html//",
    "-//w3c//dtd html 3 1995-03-24//",
    "-//w3c//dtd html 3.2 draft//",
    "-//w3c//dtd html 3.2 final//",
    "-//w3c//dtd html 3.2//",
    "-//w3c//dtd html 3.2s draft//",
    "-//w3c//dtd html 4.0 frameset//",
    "-//w3c//dtd html 4.0 transitional//",
    "-//w3c//dtd html experimental 19960712//",
    "-//w3c//dtd html experimental 970421//",
    "-//w3c//dtd w3 html//",
    "-//w3o//dtd w3 html 3.0//",
    "-//webtechs//dtd mozilla html 2.0//",
    "-//webtechs//dtd mozilla html//",
];

/// Those that are in quirks mode without a system identifier, and in limited-quirks mode with one.
const TRANSITIONAL: [&str; 2] = ["-//w3c//dtd html 4.01 frameset//", "-//w3c//dtd html 4.01 transitional//"];
const LIMITED: [&str; 2] = ["-//w3c//dtd xhtml 1.0 frameset//", "-//w3c//dtd xhtml 1.0 transitional//"];

pub(super) fn quirks(name: Option<&str>, public: Option<&str>, system: Option<&str>, force: bool) -> HtmlQuirks {
    let starts = |of: &[&str]| {
        let public = public.unwrap_or("").as_bytes();
        of.iter().any(|p| public.get(..p.len()).is_some_and(|start| start.eq_ignore_ascii_case(p.as_bytes())))
    };
    let is = |of: &str| public.is_some_and(|p| p.eq_ignore_ascii_case(of));
    let ibm = "http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd";
    let no_system = system.is_none_or(str::is_empty);
    if force
        || name != Some("html")
        || is("-//W3O//DTD W3 HTML Strict 3.0//EN//")
        || is("-/W3C/DTD HTML 4.0 Transitional/EN")
        || is("HTML")
        || system.is_some_and(|s| s.eq_ignore_ascii_case(ibm))
        || starts(&QUIRKS)
        || (no_system && starts(&TRANSITIONAL))
    {
        HtmlQuirks::Full
    } else if starts(&LIMITED) || starts(&TRANSITIONAL) {
        HtmlQuirks::Limited
    } else {
        HtmlQuirks::No
    }
}

/// A DOCTYPE's text, from its name on: read again, it says the same. One so broken that it means quirks mode stays broken,
/// with its last quote left out.
pub(super) fn text(name: Option<&str>, public: Option<&str>, system: Option<&str>, force: bool) -> String {
    let mut out = name.unwrap_or("").to_string();
    for (word, id) in [(" PUBLIC", public), (" SYSTEM", system)] {
        let Some(id) = id else { continue };
        if public.is_none() || word == " PUBLIC" {
            out.push_str(word);
        }
        let quote = if id.contains('"') { '\'' } else { '"' };
        out.push(' ');
        out.push(quote);
        out.push_str(id);
        out.push(quote);
    }
    if force && public.or(system).is_some() {
        out.pop();
    } else if force && name.is_some() {
        out.push_str(" PUBLIC");
    }
    out
}

impl Document {
    /// How a browser treats this page, by its DOCTYPE: the one before the root element of a whole document.
    ///
    /// ```
    /// use brightkiln::data::{Document, HtmlQuirks};
    ///
    /// assert_eq!(Document::parse_html("<!DOCTYPE html><p>new").unwrap().html_quirks(), HtmlQuirks::No);
    /// assert_eq!(Document::parse_html("<p>old").unwrap().html_quirks(), HtmlQuirks::Full);
    /// ```
    pub fn html_quirks(&self) -> HtmlQuirks {
        let top = self.node(self.root());
        let doctype = top.and_then(|n| {
            n.items().find_map(|c| match self.data(c.id()) {
                Some(Data::Doctype(t)) => Some(t),
                _ => None,
            })
        });
        doctype.map_or(HtmlQuirks::Full, |t| read(t).unwrap_or_default().unwrap_or(HtmlQuirks::Full))
    }
}

/// What a DOCTYPE's text says.
fn read(text: &str) -> Result<Option<HtmlQuirks>, DataError> {
    let mut tokens = Tokenizer::new(usize::MAX, 0);
    let input = tokens.input();
    input.push_str("<!DOCTYPE ");
    input.push_str(text);
    input.push('>');
    tokens.finish();
    Ok(match tokens.next()? {
        Step::Event(HtmlEvent::Doctype { name, public, system, force_quirks }, _) => {
            Some(quirks(name.as_deref(), public.as_deref(), system.as_deref(), force_quirks))
        }
        _ => None,
    })
}
