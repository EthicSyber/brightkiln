//! What holds for any formula: for the tests, and for the fuzz target `web_formula`.

use brightkiln::data::{Document, Kind, Node, ReadOptions, WriteOptions};
use brightkiln::web::formula::mathml;
use brightkiln::web::markdown::Markdown;
use brightkiln::web::sanitize::Sanitizer;

/// Parts that formulas are made of, whole and broken.
#[rustfmt::skip]
const PARTS: &[&str] = &[
    "x", "y", "12", ".5", "+", "-", "=", "<", "&", "\\\\", "{", "}", "{", "}", "^", "_", "^2", "_i", "'", " ", "(", ")", "[", "]", "|",
    ",", "!", ".", "/", "~", "\n", "α", "≤", "☃", "\u{301}", "\\", "\\frac", "\\dfrac", "\\binom", "\\sqrt", "\\sqrt[3]", "\\sqrt[", "\\sum",
    "\\int", "\\limits", "\\nolimits", "\\lim", "\\sin", "\\operatorname{a b}", "\\operatorname*{m}", "\\bmod", "\\pmod", "\\alpha", "\\Gamma",
    "\\infty", "\\nabla", "\\pm", "\\cdot", "\\leq", "\\to", "\\mid", "\\not", "\\langle", "\\rangle", "\\{", "\\}", "\\|", "\\left(", "\\left.",
    "\\left\\{", "\\middle|", "\\right)", "\\right.", "\\big", "\\Bigl(", "\\biggr)", "\\bigm|", "\\hat", "\\vec", "\\underline", "\\overbrace",
    "\\underbrace", "\\overset", "\\underset", "\\stackrel", "\\xrightarrow", "\\xleftarrow[x]", "\\substack{", "\\mathbb", "\\mathbf", "\\mathrm{",
    "\\mathcal{", "\\bm", "\\text{a <b }", "\\textbf{", "\\begin{matrix}", "\\end{matrix}", "\\begin{pmatrix}", "\\end{pmatrix}", "\\begin{cases}",
    "\\end{cases}", "\\begin{aligned}", "\\end{aligned}", "\\begin{array}{lcr}", "\\end{array}", "[2pt]", "\\,", "\\!", "\\ ", "\\quad", "\\phantom",
    "\\hphantom", "\\vphantom", "\\displaystyle", "\\scriptstyle", "\\%", "\\$", "\\&", "$", "%", "#", "\\foo", "\"", "$$", "`",
];

/// A formula by bytes: the first says whether the others are text or the numbers of parts.
pub fn formula(data: &[u8]) -> String {
    match data {
        [] => String::new(),
        [how, text @ ..] if how.is_multiple_of(4) => String::from_utf8_lossy(text).into_owned(),
        [_, parts @ ..] => parts.iter().map(|p| PARTS[usize::from(*p) % PARTS.len()]).collect(),
    }
}

fn read(html: &str) -> Document {
    Document::read_html_fragment(html, "div", &ReadOptions::default()).unwrap()
}

/// Every element is one that is known, with as many parts as its kind needs.
fn check_elements(root: Node, tex: &str) {
    let mut work = vec![root];
    while let Some(n) = work.pop() {
        let parts: Vec<Node> = n.items().filter(|c| c.kind() == Kind::Element).collect();
        if let Some(name) = n.name().filter(|_| n.kind() == Kind::Element) {
            let all = |child: &str| parts.iter().all(|p| p.name() == Some(child));
            let good = match name {
                "mfrac" | "msup" | "msub" | "munder" | "mover" | "mroot" => parts.len() == 2,
                "msubsup" | "munderover" => parts.len() == 3,
                "mi" | "mn" | "mo" | "mtext" | "mspace" => parts.is_empty(),
                "mtable" => all("mtr"),
                "mtr" => all("mtd"),
                "math" | "mrow" | "mstyle" | "msqrt" | "mtd" | "mphantom" | "mpadded" => true,
                _ => false,
            };
            assert!(good, "<{name}> with {} parts: {tex}", parts.len());
        }
        work.extend(parts);
    }
}

/// A formula becomes MathML that is whole, or an error with its place; in Markdown, a sanitizer changes nothing in it. Says which.
pub fn check(tex: &str) -> bool {
    let good = match mathml(tex, tex.len().is_multiple_of(2)) {
        Ok(html) => {
            assert!(html.starts_with("<math") && html.ends_with("</math>"), "{tex}");
            // (read as XML, every tag has to have its end)
            Document::parse_xml(&html).unwrap_or_else(|e| panic!("{e}: {tex}\n{html}"));
            let doc = read(&html);
            let root = doc.node(doc.root()).unwrap();
            assert_eq!(root.items().count(), 1, "{tex}\n{html}");
            check_elements(root, tex);
            true
        }
        Err(e) => {
            assert!(!e.message.is_empty() && e.line > 0 && e.column > 0, "{tex}");
            assert!(tex.is_char_boundary(e.offset as usize), "{tex}");
            false
        }
    };
    let md = Markdown::new().formulas(true);
    for text in [format!("$${tex}$$"), format!("a ${tex}$ b"), tex.to_string(), format!("```math\n{tex}\n```")] {
        let html = md.to_html(&text).unwrap();
        let clean = md.clone().sanitize(Sanitizer::new()).to_html(&text).unwrap();
        // (what is around a formula may be something else that a sanitizer takes out)
        if !text.contains(['<', ':']) && !html.contains("<input") && !html.contains(" class=") {
            let same = |h: &str| {
                let d = read(h);
                d.to_html(d.root(), &WriteOptions::default()).unwrap()
            };
            assert_eq!(same(&clean), same(&html), "{text}");
        }
    }
    good
}
