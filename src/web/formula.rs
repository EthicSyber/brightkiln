//! Formulas: TeX's notation as MathML, which browsers show without a script or a font to load.
//!
//! ```
//! use brightkiln::web::formula::mathml;
//!
//! let html = mathml(r"\frac{a}{2} \le x^2", false).unwrap();
//! assert_eq!(
//!     html,
//!     "<math><mfrac><mi>a</mi><mn>2</mn></mfrac><mo>≤</mo><msup><mi>x</mi><mn>2</mn></msup></math>"
//! );
//! let e = mathml(r"1 + \fraq{a}{2}", false).unwrap_err();
//! assert_eq!((e.message.as_str(), e.column), (r"the command \fraq is not known here", 5));
//! ```
//!
//! [`Markdown::formulas`](super::markdown::Markdown::formulas) finds them in a text. In an element made in code, they are
//! [`Child::trusted_html`](super::html::Child::trusted_html): what comes from here is safe, whoever wrote the formula.
//!
//! # What can be written
//!
//! Letters, digits, `+ - * / = < > ( ) [ ] | ! , ; :`, other characters as they are (`α`, `≤`), `{...}` for what belongs together,
//! `^` and `_` for what is above and below, `'` for primes, and these commands:
//!
//! - **Fractions and roots**: `\frac`, `\dfrac`, `\tfrac`, `\cfrac`, `\binom`, `\dbinom`, `\tbinom`, `\sqrt{x}`, `\sqrt[3]{x}`.
//! - **Greek**: `\alpha` to `\omega`, `\Gamma` to `\Omega`, `\varepsilon`, `\vartheta`, `\varkappa`, `\varpi`, `\varrho`,
//!   `\varsigma`, `\varphi`.
//! - **Sums and the like**: `\sum`, `\prod`, `\coprod`, `\int`, `\iint`, `\iiint`, `\oint`, `\bigcup`, `\bigcap`, `\bigsqcup`,
//!   `\bigvee`, `\bigwedge`, `\bigoplus`, `\bigotimes`, `\bigodot`, `\biguplus`; `\limits` and `\nolimits` after them.
//! - **Functions**: `\sin`, `\cos`, `\tan`, `\cot`, `\sec`, `\csc`, `\arcsin`, `\arccos`, `\arctan`, `\sinh`, `\cosh`, `\tanh`,
//!   `\coth`, `\exp`, `\ln`, `\log`, `\lg`, `\arg`, `\deg`, `\dim`, `\hom`, `\ker`, `\lim`, `\liminf`, `\limsup`, `\max`, `\min`,
//!   `\sup`, `\inf`, `\det`, `\gcd`, `\Pr`, `\operatorname{name}`, `\operatorname*{name}`, `\bmod`, `\pmod{n}`.
//! - **Signs**: those of TeX and the usual ones of AMS for relations, arrows, sets and logic, such as `\pm`, `\times`, `\cdot`,
//!   `\leq`, `\neq`, `\approx`, `\in`, `\subseteq`, `\to`, `\implies`, `\infty`, `\partial`, `\nabla`, `\dots`; `\not` before one.
//! - **Brackets**: `\left( ... \middle| ... \right)`, `\big`, `\Big`, `\bigg`, `\Bigg` (also with `l`, `m`, `r`), `\langle`,
//!   `\lfloor`, `\lceil`, `\lvert`, `\lVert`, `\{` and their other halves, `\|`, `\backslash`.
//! - **Over and under**: `\hat`, `\bar`, `\vec`, `\tilde`, `\dot`, `\ddot`, `\dddot`, `\check`, `\breve`, `\acute`, `\grave`,
//!   `\widehat`, `\widetilde`, `\overline`, `\underline`, `\overrightarrow`, `\overleftarrow`, `\overbrace`, `\underbrace`,
//!   `\overset`, `\underset`, `\stackrel`, `\xrightarrow[under]{over}`, `\xleftarrow`, `\substack`.
//! - **Letters**: `\mathrm`, `\mathbf`, `\mathit`, `\mathsf`, `\mathtt`, `\mathbb`, `\mathcal`, `\mathscr`, `\mathfrak`,
//!   `\boldsymbol`, `\bm`; words with `\text`, `\textrm`, `\textbf`, `\textit`.
//! - **Tables**, in `\begin{...}` and `\end{...}`: `matrix`, `pmatrix`, `bmatrix`, `Bmatrix`, `vmatrix`, `Vmatrix`, `smallmatrix`,
//!   `cases`, `rcases`, `aligned`, `align`, `split`, `gathered`, `gather`, `equation`, `array{lcr}`, with `&` between cells and
//!   `\\` between rows.
//! - **Space and size**: `\,`, `\:`, `\;`, `\!`, `\quad`, `\qquad`, `\enspace`, `~`, `\phantom`, `\hphantom`, `\vphantom`,
//!   `\displaystyle`, `\textstyle`, `\scriptstyle`, `\scriptscriptstyle`.
//!
//! No command can be defined, and all others are errors.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::data::{DataError, Pos};

/// How deep a formula may nest.
const MAX_NEST: usize = 50;

/// The MathML for a formula in TeX's notation, without `$` around it: a `<math>` element. With `display`, one for a line of its own,
/// with big sums; else one for running text.
///
/// The error has the place in the formula, and says what is wrong there. The [module](self) has the list of what can be written.
///
/// ```
/// use brightkiln::web::formula::mathml;
///
/// let sum = mathml(r"\sum_{i=1}^n i", true).unwrap();
/// assert!(sum.starts_with("<math display=\"block\"><munderover><mo>∑</mo>"));
/// assert_eq!(mathml(r"\sqrt{x", false).unwrap_err().message, "a '{' is never closed");
/// ```
pub fn mathml(tex: &str, display: bool) -> Result<String, DataError> {
    let mut r = Reader { s: tex, at: 0, nest: 0, option: false, font: None };
    let atoms = r.row(Class::Space)?;
    r.end_of_all()?;
    let start = if display { "<math display=\"block\">" } else { "<math>" };
    Ok(format!("{start}{}</math>", join(&atoms)))
}

/// What is written for a formula that cannot be read: its text as it is, marked as an error that says why.
pub(super) fn failed(source: &str, e: &DataError) -> String {
    let (mut title, mut text) = (String::new(), String::new());
    escape(&mut title, &e.message);
    escape(&mut text, source);
    format!("<math><merror title=\"{title}\"><mtext>{text}</mtext></merror></math>")
}

/// Whether an attribute is one that formulas need and that the HTML Standard's sanitizer does not keep; none of them does more than
/// its name says.
pub(super) fn is_own(element: &str, attribute: &str, value: &str) -> bool {
    match (element, attribute) {
        ("mi", "mathvariant") => value == "normal",
        ("mfrac", "linethickness") => value == "0",
        ("mtd", "style") => [LEFT, RIGHT, PAIR_LEFT, PAIR_RIGHT, NEXT_RIGHT].contains(&value),
        _ => false,
    }
}

const LEFT: &str = "text-align: left";
/// (what is in a cell of MathML is a block to Chrome, which only its own word moves to the right)
const RIGHT: &str = "text-align: right; text-align: -webkit-right";
/// The two sides of an equation touch.
const PAIR_RIGHT: &str = "text-align: right; text-align: -webkit-right; padding-right: 0";
const PAIR_LEFT: &str = "text-align: left; padding-left: 0";
const NEXT_RIGHT: &str = "text-align: right; text-align: -webkit-right; padding-right: 0; padding-left: 2em";

/// What a part of a formula is to those beside it: TeX's classes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Ord,
    /// A sum and the like; the browser gives it its space.
    Op,
    /// The name of a function, which needs space around it.
    Fun,
    Bin,
    Rel,
    Open,
    Close,
    Punct,
    /// Space, or nothing at all.
    Space,
}

use Class::{Bin, Close, Fun, Op, Open, Ord, Punct, Rel};

struct Atom {
    class: Class,
    ml: String,
}

/// What `\limits` and `\nolimits` may change.
enum Base {
    Other,
    Big(&'static str),
    Name(String),
}

/// A part that may still get something above and below it.
struct Nucleus {
    atom: Atom,
    base: Base,
    /// What is above and below it is right above and below, not beside.
    over: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Font {
    Roman,
    Bold,
    Italic,
    BoldItalic,
    Sans,
    Mono,
    Double,
    Script,
    Fraktur,
}

/// Signs: the command, what it is, its class.
#[rustfmt::skip]
const SIGNS: &[(&str, &str, Class)] = &[
    ("infty", "∞", Ord), ("partial", "∂", Ord), ("nabla", "∇", Ord), ("forall", "∀", Ord), ("exists", "∃", Ord), ("nexists", "∄", Ord),
    ("emptyset", "∅", Ord), ("varnothing", "∅", Ord), ("hbar", "ℏ", Ord), ("ell", "ℓ", Ord), ("Re", "ℜ", Ord), ("Im", "ℑ", Ord),
    ("aleph", "ℵ", Ord), ("beth", "ℶ", Ord), ("wp", "℘", Ord), ("angle", "∠", Ord), ("measuredangle", "∡", Ord), ("triangle", "△", Ord),
    ("prime", "′", Ord), ("degree", "°", Ord), ("top", "⊤", Ord), ("bot", "⊥", Ord), ("neg", "¬", Ord), ("lnot", "¬", Ord),
    ("ldots", "…", Ord), ("dots", "…", Ord), ("dotsc", "…", Ord), ("cdots", "⋯", Ord), ("dotsb", "⋯", Ord), ("dotsm", "⋯", Ord),
    ("dotsi", "⋯", Ord), ("vdots", "⋮", Ord), ("ddots", "⋱", Ord), ("S", "§", Ord), ("P", "¶", Ord), ("imath", "ı", Ord),
    ("jmath", "ȷ", Ord), ("square", "□", Ord), ("Box", "□", Ord), ("blacksquare", "■", Ord), ("checkmark", "✓", Ord), ("complement", "∁", Ord),
    ("flat", "♭", Ord), ("natural", "♮", Ord), ("sharp", "♯", Ord), ("clubsuit", "♣", Ord), ("diamondsuit", "♢", Ord),
    ("heartsuit", "♡", Ord), ("spadesuit", "♠", Ord), ("therefore", "∴", Rel), ("because", "∵", Rel),
    ("pm", "±", Bin), ("mp", "∓", Bin), ("times", "×", Bin), ("div", "÷", Bin), ("cdot", "⋅", Bin), ("ast", "∗", Bin), ("star", "⋆", Bin),
    ("circ", "∘", Bin), ("bullet", "∙", Bin), ("cap", "∩", Bin), ("cup", "∪", Bin), ("sqcap", "⊓", Bin), ("sqcup", "⊔", Bin),
    ("wedge", "∧", Bin), ("land", "∧", Bin), ("vee", "∨", Bin), ("lor", "∨", Bin), ("oplus", "⊕", Bin), ("ominus", "⊖", Bin),
    ("otimes", "⊗", Bin), ("oslash", "⊘", Bin), ("odot", "⊙", Bin), ("setminus", "∖", Bin), ("smallsetminus", "∖", Bin), ("uplus", "⊎", Bin),
    ("amalg", "⨿", Bin), ("dagger", "†", Bin), ("ddagger", "‡", Bin), ("diamond", "⋄", Bin), ("wr", "≀", Bin), ("ltimes", "⋉", Bin),
    ("rtimes", "⋊", Bin), ("boxplus", "⊞", Bin), ("boxtimes", "⊠", Bin), ("barwedge", "⊼", Bin),
    ("le", "≤", Rel), ("leq", "≤", Rel), ("leqslant", "⩽", Rel), ("ge", "≥", Rel), ("geq", "≥", Rel), ("geqslant", "⩾", Rel),
    ("lt", "<", Rel), ("gt", ">", Rel), ("ne", "≠", Rel), ("neq", "≠", Rel), ("equiv", "≡", Rel), ("sim", "∼", Rel), ("simeq", "≃", Rel),
    ("approx", "≈", Rel), ("cong", "≅", Rel), ("propto", "∝", Rel), ("ll", "≪", Rel), ("gg", "≫", Rel), ("lll", "⋘", Rel), ("ggg", "⋙", Rel),
    ("in", "∈", Rel), ("notin", "∉", Rel), ("ni", "∋", Rel), ("subset", "⊂", Rel), ("supset", "⊃", Rel), ("subseteq", "⊆", Rel),
    ("supseteq", "⊇", Rel), ("subsetneq", "⊊", Rel), ("supsetneq", "⊋", Rel), ("sqsubseteq", "⊑", Rel), ("sqsupseteq", "⊒", Rel),
    ("nsubseteq", "⊈", Rel), ("nsupseteq", "⊉", Rel), ("prec", "≺", Rel), ("succ", "≻", Rel), ("preceq", "⪯", Rel), ("succeq", "⪰", Rel),
    ("mid", "∣", Rel), ("nmid", "∤", Rel), ("parallel", "∥", Rel), ("nparallel", "∦", Rel), ("perp", "⟂", Rel), ("vdash", "⊢", Rel),
    ("dashv", "⊣", Rel), ("models", "⊨", Rel), ("vDash", "⊨", Rel), ("Vdash", "⊩", Rel), ("doteq", "≐", Rel), ("asymp", "≍", Rel),
    ("bowtie", "⋈", Rel), ("lesssim", "≲", Rel), ("gtrsim", "≳", Rel), ("lessgtr", "≶", Rel), ("coloneqq", "≔", Rel), ("triangleq", "≜", Rel),
    ("trianglelefteq", "⊴", Rel), ("trianglerighteq", "⊵", Rel), ("vartriangleleft", "⊲", Rel), ("vartriangleright", "⊳", Rel),
    ("to", "→", Rel), ("rightarrow", "→", Rel), ("leftarrow", "←", Rel), ("gets", "←", Rel), ("leftrightarrow", "↔", Rel),
    ("Rightarrow", "⇒", Rel), ("Leftarrow", "⇐", Rel), ("Leftrightarrow", "⇔", Rel), ("longrightarrow", "⟶", Rel), ("longleftarrow", "⟵", Rel),
    ("longleftrightarrow", "⟷", Rel), ("Longrightarrow", "⟹", Rel), ("Longleftarrow", "⟸", Rel), ("Longleftrightarrow", "⟺", Rel),
    ("implies", "⟹", Rel), ("impliedby", "⟸", Rel), ("iff", "⟺", Rel), ("mapsto", "↦", Rel), ("longmapsto", "⟼", Rel),
    ("uparrow", "↑", Rel), ("downarrow", "↓", Rel), ("updownarrow", "↕", Rel), ("Uparrow", "⇑", Rel), ("Downarrow", "⇓", Rel),
    ("Updownarrow", "⇕", Rel), ("nearrow", "↗", Rel), ("searrow", "↘", Rel), ("swarrow", "↙", Rel), ("nwarrow", "↖", Rel),
    ("hookrightarrow", "↪", Rel), ("hookleftarrow", "↩", Rel), ("rightharpoonup", "⇀", Rel), ("rightharpoondown", "⇁", Rel),
    ("leftharpoonup", "↼", Rel), ("leftharpoondown", "↽", Rel), ("rightleftharpoons", "⇌", Rel), ("rightsquigarrow", "⇝", Rel),
    ("leadsto", "⇝", Rel), ("twoheadrightarrow", "↠", Rel), ("nrightarrow", "↛", Rel), ("nRightarrow", "⇏", Rel),
    ("langle", "⟨", Open), ("rangle", "⟩", Close), ("lfloor", "⌊", Open), ("rfloor", "⌋", Close), ("lceil", "⌈", Open), ("rceil", "⌉", Close),
    ("lbrace", "{", Open), ("rbrace", "}", Close), ("lbrack", "[", Open), ("rbrack", "]", Close), ("lvert", "|", Open), ("rvert", "|", Close),
    ("lVert", "‖", Open), ("rVert", "‖", Close), ("vert", "|", Ord), ("Vert", "‖", Ord), ("backslash", "\\", Ord), ("colon", ":", Punct),
    ("sum", "∑", Op), ("prod", "∏", Op), ("coprod", "∐", Op), ("int", "∫", Op), ("iint", "∬", Op), ("iiint", "∭", Op), ("oint", "∮", Op),
    ("bigcup", "⋃", Op), ("bigcap", "⋂", Op), ("bigsqcup", "⨆", Op), ("bigvee", "⋁", Op), ("bigwedge", "⋀", Op), ("bigoplus", "⨁", Op),
    ("bigotimes", "⨂", Op), ("bigodot", "⨀", Op), ("biguplus", "⨄", Op),
];

#[rustfmt::skip]
const GREEK: &[(&str, char)] = &[
    ("alpha", 'α'), ("beta", 'β'), ("gamma", 'γ'), ("delta", 'δ'), ("epsilon", 'ϵ'), ("varepsilon", 'ε'), ("zeta", 'ζ'), ("eta", 'η'),
    ("theta", 'θ'), ("vartheta", 'ϑ'), ("iota", 'ι'), ("kappa", 'κ'), ("varkappa", 'ϰ'), ("lambda", 'λ'), ("mu", 'μ'), ("nu", 'ν'),
    ("xi", 'ξ'), ("omicron", 'ο'), ("pi", 'π'), ("varpi", 'ϖ'), ("rho", 'ρ'), ("varrho", 'ϱ'), ("sigma", 'σ'), ("varsigma", 'ς'),
    ("tau", 'τ'), ("upsilon", 'υ'), ("phi", 'ϕ'), ("varphi", 'φ'), ("chi", 'χ'), ("psi", 'ψ'), ("omega", 'ω'), ("Gamma", 'Γ'),
    ("Delta", 'Δ'), ("Theta", 'Θ'), ("Lambda", 'Λ'), ("Xi", 'Ξ'), ("Pi", 'Π'), ("Sigma", 'Σ'), ("Upsilon", 'Υ'), ("Phi", 'Φ'),
    ("Psi", 'Ψ'), ("Omega", 'Ω'),
];

/// Functions, and whether what is below them is right below where there is room.
#[rustfmt::skip]
const FUNCTIONS: &[(&str, bool)] = &[
    ("sin", false), ("cos", false), ("tan", false), ("cot", false), ("sec", false), ("csc", false), ("arcsin", false), ("arccos", false),
    ("arctan", false), ("sinh", false), ("cosh", false), ("tanh", false), ("coth", false), ("exp", false), ("ln", false), ("log", false),
    ("lg", false), ("arg", false), ("deg", false), ("dim", false), ("hom", false), ("ker", false), ("lim", true), ("liminf", true),
    ("limsup", true), ("max", true), ("min", true), ("sup", true), ("inf", true), ("det", true), ("gcd", true), ("Pr", true),
];

/// Marks above a letter and wide ones above or below anything: the command, the mark, whether it is as wide, whether it is below.
/// (Of the characters for a mark, those that fonts for formulas have in the right size, and can make wider.)
#[rustfmt::skip]
const ACCENTS: &[(&str, &str, bool, bool)] = &[
    ("hat", "ˆ", false, false), ("bar", "¯", false, false), ("vec", "→", false, false), ("tilde", "˜", false, false),
    ("dot", "˙", false, false), ("ddot", "¨", false, false), ("dddot", "⃛", false, false), ("check", "ˇ", false, false),
    ("breve", "˘", false, false), ("acute", "´", false, false), ("grave", "`", false, false), ("mathring", "˚", false, false),
    ("widehat", "\u{302}", true, false), ("widetilde", "˜", true, false), ("overline", "\u{332}", true, false), ("underline", "\u{332}", true, true),
    ("overrightarrow", "→", true, false), ("overleftarrow", "←", true, false), ("overleftrightarrow", "↔", true, false),
    ("overbrace", "⏞", true, false), ("underbrace", "⏟", true, true),
];

const SPACES: &[(&str, &str)] = &[
    (",", "0.1667em"),
    ("thinspace", "0.1667em"),
    (":", "0.2222em"),
    (">", "0.2222em"),
    (";", "0.2778em"),
    ("!", "-0.1667em"),
    (" ", "0.3333em"),
    ("enspace", "0.5em"),
    ("quad", "1em"),
    ("qquad", "2em"),
];

const FONTS: &[(&str, Font)] = &[
    ("mathrm", Font::Roman),
    ("mathbf", Font::Bold),
    ("mathit", Font::Italic),
    ("mathsf", Font::Sans),
    ("mathtt", Font::Mono),
    ("mathbb", Font::Double),
    ("mathcal", Font::Script),
    ("mathscr", Font::Script),
    ("mathfrak", Font::Fraktur),
    ("boldsymbol", Font::BoldItalic),
    ("bm", Font::BoldItalic),
];

const STYLES: &[(&str, &str)] = &[
    ("displaystyle", "displaystyle=\"true\" scriptlevel=\"0\""),
    ("textstyle", "displaystyle=\"false\" scriptlevel=\"0\""),
    ("scriptstyle", "displaystyle=\"false\" scriptlevel=\"1\""),
    ("scriptscriptstyle", "displaystyle=\"false\" scriptlevel=\"2\""),
];

/// Commands that end a part, which whoever began it takes.
const ENDS: [&str; 4] = ["\\", "right", "middle", "end"];

fn sign(name: &str) -> Option<(&'static str, Class)> {
    static BY_NAME: OnceLock<HashMap<&str, (&str, Class)>> = OnceLock::new();
    BY_NAME.get_or_init(|| SIGNS.iter().map(|(n, s, c)| (*n, (*s, *c))).collect()).get(name).copied()
}

/// The sign that a character is, with its class.
fn sign_of(c: char) -> Option<(&'static str, Class)> {
    static BY_CHAR: OnceLock<HashMap<char, (&str, Class)>> = OnceLock::new();
    let all = || {
        let all = SIGNS.iter().filter(|(.., s, _)| !s.is_ascii());
        all.filter_map(|(_, s, c)| Some((s.chars().next()?, (*s, *c)))).collect()
    };
    BY_CHAR.get_or_init(all).get(&c).copied()
}

fn known<T: Copy>(list: &[(&str, T)], name: &str) -> Option<T> {
    list.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

fn escape(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

/// An element with text in it; `tag` may have attributes.
fn element(tag: &str, text: &str) -> String {
    let mut out = format!("<{tag}>");
    escape(&mut out, text);
    out.push_str("</");
    out.push_str(tag.split(' ').next().unwrap_or(tag));
    out.push('>');
    out
}

/// A letter in another font: the character that Unicode has for it, or itself.
fn styled(c: char, font: Font) -> char {
    let pick = |from: char, to: u32| char::from_u32(to + (u32::from(c) - u32::from(from))).unwrap_or(c);
    // What Unicode had before, and so left out of its rows.
    let old = match (font, c) {
        (Font::Italic, 'h') => 'ℎ',
        (Font::Script, _) => match c {
            'B' => 'ℬ',
            'E' => 'ℰ',
            'F' => 'ℱ',
            'H' => 'ℋ',
            'I' => 'ℐ',
            'L' => 'ℒ',
            'M' => 'ℳ',
            'R' => 'ℛ',
            'e' => 'ℯ',
            'g' => 'ℊ',
            'o' => 'ℴ',
            _ => c,
        },
        (Font::Fraktur, _) => match c {
            'C' => 'ℭ',
            'H' => 'ℌ',
            'I' => 'ℑ',
            'R' => 'ℜ',
            'Z' => 'ℨ',
            _ => c,
        },
        (Font::Double, _) => match c {
            'C' => 'ℂ',
            'H' => 'ℍ',
            'N' => 'ℕ',
            'P' => 'ℙ',
            'Q' => 'ℚ',
            'R' => 'ℝ',
            'Z' => 'ℤ',
            _ => c,
        },
        _ => c,
    };
    if old != c {
        return old;
    }
    // Where the rows of capitals, small letters and digits begin.
    let (upper, lower, digit) = match font {
        Font::Roman => return c,
        Font::Bold => (0x1D400, 0x1D41A, 0x1D7CE),
        Font::Italic => (0x1D434, 0x1D44E, 0),
        Font::BoldItalic => (0x1D468, 0x1D482, 0x1D7CE),
        Font::Sans => (0x1D5A0, 0x1D5BA, 0x1D7E2),
        Font::Mono => (0x1D670, 0x1D68A, 0x1D7F6),
        Font::Double => (0x1D538, 0x1D552, 0x1D7D8),
        Font::Script => (0x1D49C, 0x1D4B6, 0),
        Font::Fraktur => (0x1D504, 0x1D51E, 0),
    };
    let greek = match font {
        Font::Bold => 0x1D6A8,
        Font::Italic => 0x1D6E2,
        Font::BoldItalic => 0x1D71C,
        _ => 0,
    };
    match c {
        'A'..='Z' => pick('A', upper),
        'a'..='z' => pick('a', lower),
        '0'..='9' if digit > 0 => pick('0', digit),
        'Α'..='Ω' if greek > 0 && c != '\u{3A2}' => pick('Α', greek),
        'α'..='ω' if greek > 0 => pick('α', greek + 26),
        _ if greek > 0 => {
            "ϵϑϰϕϱϖ".chars().position(|v| v == c).and_then(|i| char::from_u32(greek + 52 + i as u32)).unwrap_or(c)
        }
        _ => c,
    }
}

fn join(atoms: &[Atom]) -> String {
    atoms.iter().map(|a| a.ml.as_str()).collect()
}

/// The atoms as one element.
fn one(atoms: &[Atom]) -> String {
    match atoms {
        [a] if !a.ml.is_empty() => a.ml.clone(),
        _ => format!("<mrow>{}</mrow>", join(atoms)),
    }
}

fn space(width: &str) -> String {
    format!("<mspace width=\"{width}\"></mspace>")
}

/// An operator: what TeX puts around it is not always what the browser would.
fn operator(s: &str, class: Class) -> String {
    let tag = match (class, s) {
        (Ord, "∇") => "mi mathvariant=\"normal\"",
        (Ord, "|" | "‖" | "/" | "\\" | ".") => "mo stretchy=\"false\" lspace=\"0\" rspace=\"0\"",
        (Ord, _) => "mi",
        (Punct, ":") => "mo lspace=\"0\" rspace=\"0.1667em\"",
        (Open, "|" | "‖") => "mo stretchy=\"false\" form=\"prefix\"",
        (Close, "|" | "‖") => "mo stretchy=\"false\" form=\"postfix\"",
        (Open, _) => "mo stretchy=\"false\"",
        (Close, "!" | "?") => "mo lspace=\"0\" rspace=\"0\"",
        (Close, _) => "mo stretchy=\"false\"",
        (Rel, "∣" | "∤" | "∥" | "∦" | "↑" | "↓" | "↕" | "⇑" | "⇓" | "⇕") => "mo stretchy=\"false\"",
        _ => "mo",
    };
    element(tag, s)
}

/// A bracket that is as high as what it is around.
fn fence(s: &str, form: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    element(&format!("mo fence=\"true\" stretchy=\"true\" form=\"{form}\""), s)
}

/// A relation with a line through it.
fn crossed(s: &str) -> String {
    let whole = match s {
        "=" => "≠",
        "<" => "≮",
        ">" => "≯",
        "≤" => "≰",
        "≥" => "≱",
        "∈" => "∉",
        "∋" => "∌",
        "≡" => "≢",
        "∼" => "≁",
        "≃" => "≄",
        "≈" => "≉",
        "≅" => "≇",
        "⊂" => "⊄",
        "⊃" => "⊅",
        "⊆" => "⊈",
        "⊇" => "⊉",
        "∣" => "∤",
        "∥" => "∦",
        "≺" => "⊀",
        "≻" => "⊁",
        "→" => "↛",
        "←" => "↚",
        "⇒" => "⇏",
        "⇐" => "⇍",
        "⇔" => "⇎",
        "⊢" => "⊬",
        "⊨" => "⊭",
        "∃" => "∄",
        _ => return format!("{s}\u{338}"),
    };
    whole.to_string()
}

/// How a table's columns are set.
enum Columns {
    Center,
    Left,
    /// Right, left, right, left: the two sides of equations.
    Pairs,
    Given(Vec<&'static str>),
}

impl Columns {
    fn style(&self, column: usize) -> &'static str {
        match self {
            Columns::Center => "",
            Columns::Left => LEFT,
            Columns::Pairs if column % 2 == 1 => PAIR_LEFT,
            Columns::Pairs if column == 0 => PAIR_RIGHT,
            Columns::Pairs => NEXT_RIGHT,
            Columns::Given(all) => all.get(column).copied().unwrap_or(""),
        }
    }
}

struct Reader<'a> {
    s: &'a str,
    at: usize,
    nest: usize,
    /// In `\sqrt[...]`, which a `]` ends.
    option: bool,
    font: Option<Font>,
}

impl<'a> Reader<'a> {
    fn byte(&self, i: usize) -> u8 {
        self.s.as_bytes().get(i).copied().unwrap_or(0)
    }

    fn fail<T>(&self, at: usize, message: impl Into<String>) -> Result<T, DataError> {
        let before = &self.s[..at];
        let line = before.matches('\n').count() as u32 + 1;
        let column = before.rsplit('\n').next().unwrap_or("").chars().count() as u32 + 1;
        Err(DataError::new(Pos { line, column, offset: at as u64 }, message))
    }

    fn skip_space(&mut self) {
        while matches!(self.byte(self.at), b' ' | b'\t' | b'\n' | b'\r') {
            self.at += 1;
        }
    }

    /// The name of the command at a place, without its `\`: letters, or one other character. Empty at the end.
    fn command_at(&self, at: usize) -> &'a str {
        let rest = self.s.get(at + 1..).unwrap_or("");
        let letters = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
        let len = if letters > 0 { letters } else { rest.chars().next().map_or(0, char::len_utf8) };
        &rest[..len]
    }

    /// The command that is next, if one is.
    fn peek(&self) -> Option<&'a str> {
        (self.byte(self.at) == b'\\').then(|| self.command_at(self.at))
    }

    fn take(&mut self, name: &str) {
        self.at += 1 + name.len();
    }

    fn deeper<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, DataError>) -> Result<T, DataError> {
        if self.nest == MAX_NEST {
            return self.fail(self.at, format!("a formula nests at most {MAX_NEST} deep"));
        }
        self.nest += 1;
        let out = f(self);
        self.nest -= 1;
        out
    }

    /// The error for what is here, if the formula is not at its end.
    fn end_of_all(&self) -> Result<(), DataError> {
        let message = match self.byte(self.at) {
            0 if self.at >= self.s.len() => return Ok(()),
            b'}' => "a '}' has no '{' before it",
            b'&' => "'&' is for the cells of a table such as aligned or matrix",
            b']' => "a ']' is not expected here",
            _ => match self.command_at(self.at) {
                "right" => r"a \right has no \left before it",
                "middle" => r"a \middle has no \left before it",
                "end" => r"an \end has no \begin before it",
                _ => r"'\\' is for the rows of a table such as aligned or matrix",
            },
        };
        self.fail(self.at, message)
    }

    /// Reads up to what ends this part. `before` is the class of what is thought to be before it.
    fn row(&mut self, before: Class) -> Result<Vec<Atom>, DataError> {
        self.deeper(|r| r.row_here(before))
    }

    fn row_here(&mut self, before: Class) -> Result<Vec<Atom>, DataError> {
        let mut out: Vec<Atom> = Vec::new();
        let mut last = before;
        loop {
            self.skip_space();
            match self.byte(self.at) {
                0 if self.at >= self.s.len() => break,
                b'}' | b'&' => break,
                b']' if self.option => break,
                b'~' => {
                    self.at += 1;
                    out.push(Atom { class: Class::Space, ml: space("0.3333em") });
                    continue;
                }
                _ => {}
            }
            if let Some(name) = self.peek() {
                if ENDS.contains(&name) {
                    break;
                }
                if let Some(style) = known(STYLES, name) {
                    self.take(name);
                    let rest = self.row(last)?;
                    let class = rest.first().map_or(Class::Space, |a| a.class);
                    out.push(Atom { class, ml: format!("<mstyle {style}>{}</mstyle>", join(&rest)) });
                    break;
                }
                if let Some(width) = known(SPACES, if name == "\n" || name == "\t" { " " } else { name }) {
                    self.take(name);
                    out.push(Atom { class: Class::Space, ml: space(width) });
                    continue;
                }
            }
            let n = self.nucleus(last, out.is_empty())?;
            let atom = self.scripts(n)?;
            let beside = |c: Class| matches!(c, Ord | Op | Fun);
            let needs = (atom.class == Fun && (beside(last) || last == Close)) || (last == Fun && beside(atom.class));
            if needs && out.last().is_some_and(|a| a.class != Class::Space) {
                out.push(Atom { class: Class::Space, ml: space("0.1667em") });
            }
            if atom.class != Class::Space {
                last = atom.class;
            }
            out.push(atom);
        }
        Ok(out)
    }

    /// `{...}`, whose `{` is next.
    fn group(&mut self) -> Result<Vec<Atom>, DataError> {
        let from = self.at;
        self.at += 1;
        let option = std::mem::replace(&mut self.option, false);
        let atoms = self.row(Class::Space)?;
        self.option = option;
        self.close(from)?;
        Ok(atoms)
    }

    /// Takes the `}` for the `{` at `from`.
    fn close(&mut self, from: usize) -> Result<(), DataError> {
        if self.byte(self.at) == b'}' {
            self.at += 1;
            return Ok(());
        }
        self.end_of_all()?;
        self.fail(from, "a '{' is never closed")
    }

    /// What a command or a `^` is about: a group, or the next letter, digit or command.
    fn argument(&mut self, of: &str) -> Result<Vec<Atom>, DataError> {
        self.skip_space();
        let at = self.at;
        let missing = match self.byte(at) {
            0 => at >= self.s.len(),
            b'{' => return self.group(),
            b'}' | b'&' | b'^' | b'_' | b'\'' | b'~' => true,
            b']' => self.option,
            b'0'..=b'9' => {
                self.at += 1;
                let digit = self.digits(at, at + 1);
                return Ok(vec![Atom { class: Ord, ml: digit }]);
            }
            b'\\' => {
                let name = self.command_at(at);
                ENDS.contains(&name) || known(STYLES, name).is_some() || known(SPACES, name).is_some()
            }
            _ => false,
        };
        if missing {
            return self.fail(at, format!("{of} needs something after it"));
        }
        if self.byte(at).is_ascii_alphabetic() {
            self.at += 1;
            return Ok(vec![self.letter(char::from(self.byte(at)))]);
        }
        Ok(vec![self.deeper(|r| r.nucleus(Class::Space, true))?.atom])
    }

    fn digits(&self, from: usize, to: usize) -> String {
        let font = self.font.unwrap_or(Font::Roman);
        element("mn", &self.s[from..to].chars().map(|c| styled(c, font)).collect::<String>())
    }

    /// The text in `{...}` as it is.
    fn words(&mut self, of: &str) -> Result<String, DataError> {
        self.skip_space();
        let from = self.at;
        if self.byte(from) != b'{' {
            return self.fail(from, format!("\\{of} needs a '{{' after it"));
        }
        self.at += 1;
        let mut out = String::new();
        let mut depth = 0;
        while let Some(c) = self.s[self.at..].chars().next() {
            let at = self.at;
            self.at += c.len_utf8();
            match c {
                '}' if depth == 0 => return Ok(out),
                '{' => depth += 1,
                '}' => depth -= 1,
                '\\' => {
                    let name = self.command_at(at);
                    let text = match name {
                        "$" | "%" | "&" | "#" | "_" | "{" | "}" => name,
                        " " | "," | "\n" => "\u{A0}",
                        "-" => "",
                        _ => return self.fail(at, format!("the command \\{name} cannot be in \\{of}")),
                    };
                    self.take(name);
                    self.at -= 1;
                    out.push_str(text);
                }
                '$' | '%' | '#' | '&' => return self.fail(at, format!("a '{c}' in words is written '\\{c}'")),
                // (a browser would drop a space at the ends)
                ' ' | '\n' | '\t' | '\r' | '~' => {
                    if c == '~' || !out.ends_with('\u{A0}') {
                        out.push('\u{A0}');
                    }
                }
                _ if c.is_control() => return self.fail(at, "a control character cannot be in a formula"),
                _ => out.push(c),
            }
        }
        self.fail(from, "a '{' is never closed")
    }

    fn letter(&self, c: char) -> Atom {
        let ml = match self.font {
            Some(font) => {
                let new = styled(c, font);
                // (a single letter is slanted unless it says it is not, one that is of its own font stays)
                element(if new == c { "mi mathvariant=\"normal\"" } else { "mi" }, new.encode_utf8(&mut [0; 4]))
            }
            None if ('Α'..='Ω').contains(&c) => element("mi mathvariant=\"normal\"", c.encode_utf8(&mut [0; 4])),
            None => element("mi", c.encode_utf8(&mut [0; 4])),
        };
        Atom { class: Ord, ml }
    }

    fn sign(&self, s: &'static str, class: Class, before: Class, first: bool) -> Nucleus {
        if class == Op {
            let over = !matches!(s, "∫" | "∬" | "∭" | "∮");
            return Nucleus { atom: Atom { class, ml: element("mo", s) }, base: Base::Big(s), over };
        }
        let mut atom = Atom { class, ml: operator(s, class) };
        if class == Bin {
            // A sign with nothing before or after it to join is no more than a mark: `-1`, `x^{+}`.
            let mut i = self.at;
            while self.byte(i).is_ascii_whitespace() {
                i += 1;
            }
            let ends = i >= self.s.len() || matches!(self.byte(i), b'}' | b')' | b']' | b',');
            let is_sign = matches!(s, "+" | "−" | "±" | "∓");
            if !matches!(before, Ord | Close | Fun) || ends {
                let how = if is_sign && !ends { "mo form=\"prefix\"" } else { "mo lspace=\"0\" rspace=\"0\"" };
                atom = Atom { class: Ord, ml: element(how, s) };
            } else if first {
                atom.ml = element("mo form=\"infix\"", s);
            }
        }
        Nucleus { atom, base: Base::Other, over: false }
    }

    /// Reads one part, without what is above and below it.
    fn nucleus(&mut self, before: Class, first: bool) -> Result<Nucleus, DataError> {
        let at = self.at;
        let plain = |class: Class, ml: String| Ok(Nucleus { atom: Atom { class, ml }, base: Base::Other, over: false });
        let Some(c) = self.s[at..].chars().next() else { return plain(Class::Space, String::new()) };
        if c == '\\' {
            return self.command(before, first);
        }
        if c == '{' {
            let atoms = self.group()?;
            if let [a] = atoms.as_slice() {
                // (`{=}` and `1{,}000`: with no space around it)
                let is_sign = a.ml.starts_with("<mo>") || a.ml.starts_with("<mo ");
                if is_sign && matches!(a.class, Bin | Rel | Punct) && !a.ml.contains("lspace=") {
                    return plain(Ord, a.ml.replacen("<mo", "<mo lspace=\"0\" rspace=\"0\"", 1));
                }
            }
            return plain(Ord, one(&atoms));
        }
        if matches!(c, '^' | '_' | '\'') {
            return plain(Ord, "<mrow></mrow>".to_string());
        }
        self.at += c.len_utf8();
        let sign = match c {
            '+' => ("+", Bin),
            '-' => ("−", Bin),
            '*' => ("∗", Bin),
            '=' => ("=", Rel),
            '<' => ("<", Rel),
            '>' => (">", Rel),
            ':' => (":", Rel),
            ',' => (",", Punct),
            ';' => (";", Punct),
            '(' => ("(", Open),
            '[' => ("[", Open),
            ')' => (")", Close),
            ']' => ("]", Close),
            '!' => ("!", Close),
            '?' => ("?", Close),
            '|' => ("|", Ord),
            '/' => ("/", Ord),
            '.' if !self.byte(self.at).is_ascii_digit() => (".", Ord),
            '0'..='9' | '.' => {
                let b = self.s.as_bytes();
                let digits = |from: usize| b[from..].iter().take_while(|b| b.is_ascii_digit()).count();
                let mut end = at + digits(at);
                if self.byte(end) == b'.' {
                    let more = digits(end + 1);
                    end += if more > 0 { 1 + more } else { 0 };
                }
                self.at = end;
                return plain(Ord, self.digits(at, end));
            }
            '$' => return self.fail(at, "a '$' in a formula is written '\\$'"),
            '%' => return self.fail(at, "a '%' is written '\\%'"),
            '#' => return self.fail(at, "a '#' is written '\\#'"),
            _ if c.is_control() => return self.fail(at, "a control character cannot be in a formula"),
            _ if c.is_ascii_alphabetic() => {
                // (letters in a font that words are written in belong together)
                let words = |f: &Font| !matches!(f, Font::Double | Font::Script | Font::Fraktur | Font::BoldItalic);
                if let Some(font) = self.font.filter(words) {
                    let run = self.s[at..].bytes().take_while(u8::is_ascii_alphabetic).count();
                    if run > 1 {
                        self.at = at + run;
                        let word: String = self.s[at..at + run].chars().map(|c| styled(c, font)).collect();
                        return plain(Ord, element("mi", &word));
                    }
                }
                return Ok(Nucleus { atom: self.letter(c), base: Base::Other, over: false });
            }
            _ => match sign_of(c) {
                Some(sign) => sign,
                None if c.is_alphabetic() => {
                    return Ok(Nucleus { atom: self.letter(c), base: Base::Other, over: false });
                }
                None => return plain(Ord, element("mtext", c.encode_utf8(&mut [0; 4]))),
            },
        };
        Ok(self.sign(sign.0, sign.1, before, first))
    }

    fn scripts(&mut self, n: Nucleus) -> Result<Atom, DataError> {
        let Nucleus { mut atom, base, mut over } = n;
        let (mut sub, mut sup): (Option<String>, Option<String>) = (None, None);
        let mut primes = 0;
        loop {
            self.skip_space();
            let at = self.at;
            match self.byte(at) {
                b'\'' => {
                    self.at += 1;
                    primes += 1;
                }
                mark @ (b'^' | b'_') => {
                    self.at += 1;
                    let place = if mark == b'^' { &mut sup } else { &mut sub };
                    if place.is_some() {
                        let message = format!("a second '{0}': write {{a{0}b}}{0}c or a{0}{{b{0}c}}", char::from(mark));
                        return self.fail(at, message);
                    }
                    *place = Some(one(&self.argument(if mark == b'^' { "'^'" } else { "'_'" })?));
                }
                _ => match self.peek() {
                    Some(name @ ("limits" | "nolimits")) => {
                        over = name == "limits";
                        // (the browser moves them beside it in running text, unless told)
                        match &base {
                            Base::Other => {
                                return self.fail(at, format!("\\{name} is for a sum, an integral or the like"))
                            }
                            Base::Big(s) if over => atom.ml = element("mo movablelimits=\"false\"", s),
                            Base::Name(s) if over => {
                                atom.ml = element("mo movablelimits=\"false\" lspace=\"0\" rspace=\"0\"", s);
                            }
                            _ => {}
                        }
                        self.take(name);
                    }
                    _ => break,
                },
            }
        }
        if primes > 0 {
            let marks = match primes {
                1 => "′".to_string(),
                2 => "″".to_string(),
                3 => "‴".to_string(),
                4 => "⁗".to_string(),
                _ => "′".repeat(primes),
            };
            let marks = element("mo", &marks);
            sup = Some(sup.map_or(marks.clone(), |s| format!("<mrow>{marks}{s}</mrow>")));
        }
        let (below, above, both) = if over { ("munder", "mover", "munderover") } else { ("msub", "msup", "msubsup") };
        let wrap = |tag: &str, more: String| format!("<{tag}>{}{more}</{tag}>", atom.ml);
        atom.ml = match (sub, sup) {
            (None, None) => return Ok(atom),
            (Some(a), None) => wrap(below, a),
            (None, Some(b)) => wrap(above, b),
            (Some(a), Some(b)) => wrap(both, a + &b),
        };
        if atom.class == Class::Space {
            atom.class = Ord;
        }
        Ok(atom)
    }

    /// The bracket after `\left` and the like; empty for `.`.
    fn bracket(&mut self, of: &str) -> Result<&'static str, DataError> {
        self.skip_space();
        let at = self.at;
        if let Some(name) = self.peek() {
            self.take(name);
            return match (name, sign(name)) {
                ("{", _) => Ok("{"),
                ("}", _) => Ok("}"),
                ("|", _) => Ok("‖"),
                (_, Some((s, Open | Close))) => Ok(s),
                (_, Some((s @ ("|" | "‖" | "\\" | "↑" | "↓" | "↕" | "⇑" | "⇓" | "⇕"), _))) => Ok(s),
                _ => self.fail(at, format!("\\{of} needs a bracket after it, or a '.' for none")),
            };
        }
        let found = match self.s[at..].chars().next() {
            Some('(') => "(",
            Some(')') => ")",
            Some('[') => "[",
            Some(']') => "]",
            Some('|') => "|",
            Some('/') => "/",
            Some('<' | '⟨') => "⟨",
            Some('>' | '⟩') => "⟩",
            Some('‖') => "‖",
            Some('.') => "",
            _ => return self.fail(at, format!("\\{of} needs a bracket after it, or a '.' for none")),
        };
        self.at += if found.len() == 3 && self.byte(at).is_ascii() { 1 } else { found.len().max(1) };
        Ok(found)
    }

    /// Reads a command.
    fn command(&mut self, before: Class, first: bool) -> Result<Nucleus, DataError> {
        let at = self.at;
        let name = self.command_at(at);
        self.take(name);
        let plain = |class: Class, ml: String| Ok(Nucleus { atom: Atom { class, ml }, base: Base::Other, over: false });
        if let Some(c) = known(GREEK, name) {
            return Ok(Nucleus { atom: self.letter(c), base: Base::Other, over: false });
        }
        if let Some((s, class)) = sign(name) {
            return Ok(self.sign(s, class, before, first));
        }
        if let Some(over) = known(FUNCTIONS, name) {
            let text = match name {
                "liminf" => "lim\u{A0}inf",
                "limsup" => "lim\u{A0}sup",
                _ => name,
            };
            return Ok(function(text, over));
        }
        if let Some(font) = known(FONTS, name) {
            let old = self.font.replace(font);
            let atoms = self.argument(&format!("\\{name}"))?;
            self.font = old;
            let class = if let [a] = atoms.as_slice() { a.class } else { Ord };
            return plain(class, one(&atoms));
        }
        if let Some((_, mark, wide, below)) = ACCENTS.iter().find(|a| a.0 == name) {
            let what = one(&self.argument(&format!("\\{name}"))?);
            let mark = element(&format!("mo stretchy=\"{wide}\""), mark);
            let ml = match below {
                true => format!("<munder accentunder=\"true\">{what}{mark}</munder>"),
                false => format!("<mover accent=\"true\">{what}{mark}</mover>"),
            };
            let over = name.ends_with("brace");
            return Ok(Nucleus { atom: Atom { class: Ord, ml }, base: Base::Other, over });
        }
        let of = format!("\\{name}");
        match name {
            "" => self.fail(at, "a '\\' needs a command after it"),
            "{" => plain(Open, operator("{", Open)),
            "}" => plain(Close, operator("}", Close)),
            "|" => plain(Ord, operator("‖", Ord)),
            "$" | "%" | "&" | "#" | "_" => plain(Ord, element("mtext", name)),
            "frac" | "dfrac" | "tfrac" | "cfrac" | "binom" | "dbinom" | "tbinom" => {
                let (a, b) = (one(&self.argument(&of)?), one(&self.argument(&of)?));
                let mut ml = if name.ends_with("binom") {
                    let (open, close) = (fence("(", "prefix"), fence(")", "postfix"));
                    format!("<mrow>{open}<mfrac linethickness=\"0\">{a}{b}</mfrac>{close}</mrow>")
                } else {
                    format!("<mfrac>{a}{b}</mfrac>")
                };
                let style = match name.as_bytes()[0] {
                    b'd' | b'c' => Some("displaystyle"),
                    b't' => Some("textstyle"),
                    _ => None,
                };
                if let Some(style) = style.and_then(|s| known(STYLES, s)) {
                    ml = format!("<mstyle {style}>{ml}</mstyle>");
                }
                plain(Ord, ml)
            }
            "sqrt" => {
                let index = self.optional()?;
                let what = self.argument(&of)?;
                plain(
                    Ord,
                    match index {
                        Some(i) => format!("<mroot>{}{}</mroot>", one(&what), one(&i)),
                        None => format!("<msqrt>{}</msqrt>", join(&what)),
                    },
                )
            }
            "overset" | "underset" | "stackrel" => {
                let small = one(&self.argument(&of)?);
                let what = self.argument(&of)?;
                let class = match what.as_slice() {
                    _ if name == "stackrel" => Rel,
                    [a] => a.class,
                    _ => Ord,
                };
                let tag = if name == "underset" { "munder" } else { "mover" };
                plain(class, format!("<{tag}>{}{small}</{tag}>", one(&what)))
            }
            "xrightarrow" | "xleftarrow" => {
                let under = self.optional()?;
                let over = self.argument(&of)?;
                let arrow = element("mo stretchy=\"true\"", if name == "xrightarrow" { "→" } else { "←" });
                let gap = space("0.5em");
                let label = |a: &[Atom]| format!("<mrow>{gap}{}{gap}</mrow>", join(a));
                let over = label(&over);
                let ml = match under {
                    Some(u) => format!("<munderover>{arrow}{}{over}</munderover>", label(&u)),
                    None => format!("<mover>{arrow}{over}</mover>"),
                };
                plain(Rel, ml)
            }
            "not" => {
                self.skip_space();
                let from = self.at;
                let found = match (self.peek(), self.s[from..].chars().next()) {
                    (Some(name), _) => {
                        self.take(name);
                        sign(name).filter(|s| s.1 == Rel || s.0 == "∃")
                    }
                    (None, Some(c)) => {
                        self.at += c.len_utf8();
                        ["=", "<", ">"].into_iter().find(|s| s.starts_with(c)).map(|s| (s, Rel)).or(sign_of(c))
                    }
                    _ => None,
                };
                match found {
                    Some((s, class)) => plain(class, operator(&crossed(s), class)),
                    None => self.fail(from, "\\not needs a relation after it, such as \\in"),
                }
            }
            "bmod" => plain(Bin, element("mo lspace=\"0.2222em\" rspace=\"0.2222em\"", "mod")),
            "pmod" => {
                let what = join(&self.argument(&of)?);
                let (open, close) = (operator("(", Open), operator(")", Close));
                let (far, near) = (space("1em"), space("0.3333em"));
                plain(Ord, format!("<mrow>{far}{open}<mi>mod</mi>{near}{what}{close}</mrow>"))
            }
            "operatorname" => {
                let over = self.byte(self.at) == b'*';
                self.at += usize::from(over);
                let text = self.words(name)?;
                if text.is_empty() {
                    return self.fail(at, "\\operatorname needs a name");
                }
                Ok(function(&text, over))
            }
            "text" | "textrm" | "textbf" | "textit" => {
                let text = self.words(name)?;
                let font = match name {
                    "textbf" => Font::Bold,
                    "textit" => Font::Italic,
                    _ => Font::Roman,
                };
                plain(Ord, element("mtext", &text.chars().map(|c| styled(c, font)).collect::<String>()))
            }
            "phantom" | "hphantom" | "vphantom" => {
                let what = format!("<mphantom>{}</mphantom>", join(&self.argument(&of)?));
                plain(
                    Ord,
                    match name {
                        "phantom" => what,
                        "hphantom" => format!("<mpadded height=\"0\" depth=\"0\">{what}</mpadded>"),
                        _ => format!("<mpadded width=\"0\">{what}</mpadded>"),
                    },
                )
            }
            "left" => {
                let open = self.bracket(name)?;
                let mut ml = format!("<mrow>{}", fence(open, "prefix"));
                let option = std::mem::replace(&mut self.option, false);
                loop {
                    ml.push_str(&join(&self.row(Class::Space)?));
                    match self.peek() {
                        Some(end @ ("right" | "middle")) => {
                            self.take(end);
                            let s = self.bracket(end)?;
                            if end == "middle" {
                                ml.push_str(&fence(s, "infix"));
                                continue;
                            }
                            ml.push_str(&fence(s, "postfix"));
                            break;
                        }
                        _ => return self.fail(at, "a \\left has no \\right after it"),
                    }
                }
                self.option = option;
                plain(Ord, ml + "</mrow>")
            }
            "begin" => {
                let ml = self.table(at)?;
                plain(Ord, ml)
            }
            "substack" => {
                self.skip_space();
                let from = self.at;
                if self.byte(from) != b'{' {
                    return self.fail(from, "\\substack needs a '{' after it");
                }
                self.at += 1;
                let option = std::mem::replace(&mut self.option, false);
                let ml = self.cells(&Columns::Center, "")?;
                self.option = option;
                self.close(from)?;
                plain(Ord, ml)
            }
            "limits" | "nolimits" => self.fail(at, format!("{of} is for a sum, an integral or the like")),
            _ => match big(name) {
                Some((size, class)) => {
                    let s = self.bracket(name)?;
                    let size = format!("mo minsize=\"{size}\" maxsize=\"{size}\" stretchy=\"true\" symmetric=\"true\"");
                    let how = match class {
                        Open => " form=\"prefix\" fence=\"true\"",
                        Close => " form=\"postfix\" fence=\"true\"",
                        Rel => "",
                        _ => " lspace=\"0\" rspace=\"0\"",
                    };
                    plain(class, if s.is_empty() { String::new() } else { element(&format!("{size}{how}"), s) })
                }
                None => {
                    let what = if name.chars().all(char::is_control) { "" } else { name };
                    self.fail(at, format!("the command \\{what} is not known here"))
                }
            },
        }
    }

    /// `[...]`, if it is next.
    fn optional(&mut self) -> Result<Option<Vec<Atom>>, DataError> {
        self.skip_space();
        let from = self.at;
        if self.byte(from) != b'[' {
            return Ok(None);
        }
        self.at += 1;
        let option = std::mem::replace(&mut self.option, true);
        let atoms = self.row(Class::Space)?;
        self.option = option;
        if self.byte(self.at) != b']' {
            self.end_of_all()?;
            return self.fail(from, "a '[' is never closed");
        }
        self.at += 1;
        Ok(Some(atoms))
    }

    /// The `{name}` after `\begin` or `\end`.
    fn environment(&mut self) -> Result<&'a str, DataError> {
        self.skip_space();
        let from = self.at;
        let name = self.s[from..].strip_prefix('{').and_then(|s| Some(&s[..s.find('}')?]));
        let Some(name) = name else { return self.fail(from, "the name of a table is missing, as in \\begin{matrix}") };
        self.at += name.len() + 2;
        Ok(name)
    }

    /// A table, whose `\begin` at `from` has been read.
    fn table(&mut self, from: usize) -> Result<String, DataError> {
        let name = self.environment()?;
        let (open, close) = match name {
            "pmatrix" => ("(", ")"),
            "bmatrix" => ("[", "]"),
            "Bmatrix" => ("{", "}"),
            "vmatrix" => ("|", "|"),
            "Vmatrix" => ("‖", "‖"),
            "cases" => ("{", ""),
            "rcases" => ("", "}"),
            _ => ("", ""),
        };
        let display = " displaystyle=\"true\"";
        let (columns, attrs) = match name.strip_suffix('*').unwrap_or(name) {
            "matrix" | "pmatrix" | "bmatrix" | "Bmatrix" | "vmatrix" | "Vmatrix" => (Columns::Center, ""),
            "smallmatrix" => (Columns::Center, " scriptlevel=\"1\""),
            "cases" | "rcases" => (Columns::Left, ""),
            "aligned" | "align" | "split" => (Columns::Pairs, display),
            "gathered" | "gather" | "equation" => (Columns::Center, display),
            "array" => (Columns::Given(self.array_columns()?), ""),
            _ => return self.fail(from, format!("the table '{name}' is not known here")),
        };
        let option = std::mem::replace(&mut self.option, false);
        let table = self.cells(&columns, attrs)?;
        self.option = option;
        if self.peek() != Some("end") {
            self.end_of_all()?;
            return self.fail(from, format!("\\begin{{{name}}} has no \\end"));
        }
        let at = self.at;
        self.take("end");
        let end = self.environment()?;
        if end != name {
            return self.fail(at, format!("\\begin{{{name}}} ends with \\end{{{end}}}"));
        }
        if open.is_empty() && close.is_empty() {
            return Ok(table);
        }
        Ok(format!("<mrow>{}{table}{}</mrow>", fence(open, "prefix"), fence(close, "postfix")))
    }

    fn array_columns(&mut self) -> Result<Vec<&'static str>, DataError> {
        self.skip_space();
        let from = self.at;
        let all = self.s[from..].strip_prefix('{').and_then(|s| Some(&s[..s.find('}')?]));
        let style = |c: char| match c {
            'l' => Some(LEFT),
            'c' => Some(""),
            'r' => Some(RIGHT),
            _ => None,
        };
        let columns = all.and_then(|a| a.chars().filter(|c| *c != ' ').map(style).collect::<Option<Vec<_>>>());
        let (Some(all), Some(columns)) = (all, columns) else {
            return self.fail(from, "an array needs its columns, each l, c or r, as in {lcr}");
        };
        self.at += all.len() + 2;
        Ok(columns)
    }

    /// The rows of a table, up to what ends it.
    fn cells(&mut self, columns: &Columns, attrs: &str) -> Result<String, DataError> {
        let mut out = format!("<mtable{attrs}>");
        loop {
            let mut row = String::new();
            let mut empty = true;
            for column in 0.. {
                // (the right side of an equation goes on from the left)
                let goes_on = matches!(columns, Columns::Pairs) && column % 2 == 1;
                let cell = self.row(if goes_on { Ord } else { Class::Space })?;
                empty &= cell.is_empty();
                let style = columns.style(column);
                let style = if style.is_empty() { String::new() } else { format!(" style=\"{style}\"") };
                row.push_str(&format!("<mtd{style}>{}</mtd>", join(&cell)));
                if self.byte(self.at) != b'&' {
                    break;
                }
                self.at += 1;
                empty = false;
            }
            let more = self.peek() == Some("\\");
            if more || !empty {
                out.push_str(&format!("<mtr>{row}</mtr>"));
            }
            if !more {
                return Ok(out + "</mtable>");
            }
            self.take("\\");
            self.skip_length();
        }
    }

    /// Passes the space between two rows that may be after `\\`, as in `\\[1ex]`; the browser has its own.
    fn skip_length(&mut self) {
        let Some(text) = self.s[self.at..].strip_prefix('[') else { return };
        let text = &text[..text.bytes().take(20).position(|b| b == b']').unwrap_or(0)];
        let unit = ["pt", "ex", "em", "mm", "cm", "in", "px", "mu"].iter().find_map(|u| text.strip_suffix(u));
        let is_number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || b"+-. ".contains(&b));
        if unit.is_some_and(is_number) {
            self.at += text.len() + 2;
        }
    }
}

/// The name of a function.
fn function(text: &str, over: bool) -> Nucleus {
    let ml = if over {
        element("mo movablelimits=\"true\" lspace=\"0\" rspace=\"0\"", text)
    } else if text.chars().count() == 1 {
        element("mi mathvariant=\"normal\"", text)
    } else {
        element("mi", text)
    };
    Nucleus { atom: Atom { class: Fun, ml }, base: Base::Name(text.to_string()), over }
}

/// `\big` and its kin: how high they are, and what they are to those beside them.
fn big(name: &str) -> Option<(&'static str, Class)> {
    let (size, rest) = [("bigg", "2.4em"), ("Bigg", "3em"), ("big", "1.2em"), ("Big", "1.8em")]
        .into_iter()
        .find_map(|(n, size)| Some((size, name.strip_prefix(n)?)))?;
    let class = match rest {
        "" => Ord,
        "l" => Open,
        "m" => Rel,
        "r" => Close,
        _ => return None,
    };
    Some((size, class))
}
