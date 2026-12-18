//! Line break opportunities (UAX #14, Unicode 17.0.0).
//!
//! The text is read as elements: a code point and the combining marks and ZWJs after it (LB9), a lone mark or
//! ZWJ counting as AL (LB10). Between two elements, [`decide`] applies LB4 to LB31 in order, from a [`Ctx`] that
//! may leave out what lies further than the two elements (the element before the first, the two after the second,
//! the last element before a run of spaces, the regional indicator and number runs, and each element's flags):
//! a rule that needs something left out makes the answer unknown. Built with only the two classes and whether
//! spaces come between, those answers make the pair table ([`pairs`]); where the table says "context", or the
//! element before ends with ZWJ (LB8a), the iterator asks [`decide`] again with everything.
//!
//! The classes are LB1's (AI, SG and XX as AL; SA as CM or AL; CJ as NS, the default "normal" line breaking),
//! with QU split by General_Category and OP and CP by East_Asian_Width, written by `scripts/gen_unicode.py`.
//! SA scripts (Thai, Lao, Khmer, Myanmar) get no breaks inside their runs: finding their words needs a dictionary.

use super::Props;
use std::iter::FusedIterator;
use std::sync::OnceLock;

/// Line break classes, in the generator's order (`LB` in `scripts/gen_unicode.py`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lb {
    Bk,
    Cr,
    Lf,
    Nl,
    Sp,
    Zw,
    Wj,
    Gl,
    Ba,
    Bb,
    B2,
    Hy,
    Hh,
    Cb,
    Cl,
    Cp,
    CpEa,
    Ex,
    In,
    Ns,
    Op,
    OpEa,
    Qu,
    QuPi,
    QuPf,
    Is,
    Nu,
    Po,
    Pr,
    Sy,
    Al,
    Hl,
    Id,
    Eb,
    Em,
    H2,
    H3,
    Jl,
    Jv,
    Jt,
    Ri,
    Ap,
    Ak,
    As,
    Vf,
    Vi,
    Cm,
    Zwj,
}

const N: usize = 48;

pub(crate) const LB_ALL: [Lb; N] = {
    use Lb::*;
    [
        Bk, Cr, Lf, Nl, Sp, Zw, Wj, Gl, Ba, Bb, B2, Hy, Hh, Cb, Cl, Cp, CpEa, Ex, In, Ns, Op, OpEa, Qu, QuPi, QuPf, Is,
        Nu, Po, Pr, Sy, Al, Hl, Id, Eb, Em, H2, H3, Jl, Jv, Jt, Ri, Ap, Ak, As, Vf, Vi, Cm, Zwj,
    ]
};

/// One element: its class and what some rules look at beyond the class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct El {
    cls: Lb,
    /// East_Asian_Width F, W or H (LB19).
    ea: bool,
    /// U+25CC DOTTED CIRCLE (LB28a).
    dc: bool,
    /// Extended_Pictographic and unassigned (LB30b).
    ep_cn: bool,
    /// Its last code point is ZWJ (LB8a).
    zwj_end: bool,
    /// Whether `ea`, `dc` and `ep_cn` are known (not when building the pair table).
    known: bool,
}

impl El {
    /// An element of which only the class is known (the pair table's).
    fn class(cls: Lb) -> El {
        El { cls, ea: false, dc: false, ep_cn: false, zwj_end: false, known: false }
    }

    fn ea(self) -> Option<bool> {
        self.known.then_some(self.ea)
    }

    fn ep_cn(self) -> Option<bool> {
        self.known.then_some(self.ep_cn)
    }

    /// AK, AS or a dotted circle (LB28a's `(AK | ◌ | AS)`).
    fn aksara(self) -> Option<bool> {
        match self.cls {
            Lb::Ak | Lb::As => Some(true),
            Lb::Al => self.known.then_some(self.dc),
            _ => Some(false),
        }
    }

    /// AK or a dotted circle (LB28a's `(AK | ◌)`).
    fn ak_or_circle(self) -> Option<bool> {
        match self.cls {
            Lb::Ak => Some(true),
            Lb::Al => self.known.then_some(self.dc),
            _ => Some(false),
        }
    }
}

/// The element at byte `pos` (a char boundary below `s.len()`) and where it ends.
fn read_el(s: &str, pos: usize) -> Option<(El, usize)> {
    let mut chars = s.get(pos..)?.char_indices();
    let (_, c) = chars.next()?;
    let p = Props::of(c);
    let raw = p.lb();
    let cls = if matches!(raw, Lb::Cm | Lb::Zwj) { Lb::Al } else { raw }; // LB10
    let mut el = El {
        cls,
        ea: p.east_asian(),
        dc: c == '\u{25CC}',
        ep_cn: p.ext_pict() && p.unassigned(),
        zwj_end: raw == Lb::Zwj,
        known: true,
    };
    let mut end = pos + c.len_utf8();
    if !matches!(cls, Lb::Bk | Lb::Cr | Lb::Lf | Lb::Nl | Lb::Sp | Lb::Zw) {
        // LB9: X (CM | ZWJ)* is X.
        for (i, c) in chars {
            let lb = Props::of(c).lb();
            if !matches!(lb, Lb::Cm | Lb::Zwj) {
                break;
            }
            el.zwj_end = lb == Lb::Zwj;
            end = pos + i + c.len_utf8();
        }
    }
    Some((el, end))
}

/// What [`decide`] says about a boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Decision {
    /// No break (×).
    Join,
    /// A break opportunity (÷).
    Break,
    /// A break that must be taken (!, LB4 and LB5).
    Mandatory,
}

/// A boundary between elements `a` and `b`, and its surroundings. `None` in an `Option<..>` field means not known
/// (the pair table's case); inside it, `None` is the start or the end of the text.
#[derive(Clone, Copy, Debug)]
struct Ctx {
    a: El,
    b: El,
    /// The last element before the boundary that is not SP (`a` when `a` is not SP); `None`: spaces back to the
    /// start of the text.
    nsp: Option<El>,
    before_nsp: Option<Option<El>>,
    before_a: Option<Option<El>>,
    after_b: Option<Option<El>>,
    after_b2: Option<Option<El>>,
    /// An odd number of regional indicators ends at `a` (LB30a).
    ri_odd: Option<bool>,
    /// LB25's number at `a`: 1 after `NU (SY | IS)*`, 2 after `NU (SY | IS)* (CL | CP)`, else 0.
    num: Option<u8>,
}

fn is_qu(c: Lb) -> bool {
    matches!(c, Lb::Qu | Lb::QuPi | Lb::QuPf)
}

/// LB4 to LB31 for one boundary; `None` when a rule needs something `x` leaves out.
fn decide(x: &Ctx) -> Option<Decision> {
    use Decision::{Break, Join, Mandatory};
    use Lb::*;
    let (a, b) = (x.a.cls, x.b.cls);
    let nsp = x.nsp.map(|e| e.cls);
    // LB4, LB5: mandatory breaks.
    if a == Bk {
        return Some(Mandatory);
    }
    if a == Cr && b == Lf {
        return Some(Join);
    }
    if matches!(a, Cr | Lf | Nl) {
        return Some(Mandatory);
    }
    // LB6, LB7
    if matches!(b, Bk | Cr | Lf | Nl | Sp | Zw) {
        return Some(Join);
    }
    // LB8: ZW SP* ÷
    if nsp == Some(Zw) {
        return Some(Break);
    }
    // LB8a: ZWJ ×
    if x.a.zwj_end {
        return Some(Join);
    }
    // LB11, LB12, LB12a
    if a == Wj || b == Wj || a == Gl || (b == Gl && !matches!(a, Sp | Ba | Hy | Hh)) {
        return Some(Join);
    }
    // LB13
    if matches!(b, Ex | Cl | Cp | CpEa | Sy) {
        return Some(Join);
    }
    // LB14: OP SP* ×
    if matches!(nsp, Some(Op | OpEa)) {
        return Some(Join);
    }
    // LB15a: (sot | BK | CR | LF | NL | OP | QU | GL | SP | ZW) QU_Pi SP* ×
    if nsp == Some(QuPi)
        && x.before_nsp?.is_none_or(|e| matches!(e.cls, Bk | Cr | Lf | Nl | Op | OpEa | Gl | Sp | Zw) || is_qu(e.cls))
    {
        return Some(Join);
    }
    // LB15b: × QU_Pf (SP | GL | WJ | CL | QU | CP | EX | IS | SY | BK | CR | LF | NL | ZW | eot)
    if b == QuPf
        && x.after_b?.is_none_or(|e| {
            matches!(e.cls, Sp | Gl | Wj | Cl | Cp | CpEa | Ex | Is | Sy | Bk | Cr | Lf | Nl | Zw) || is_qu(e.cls)
        })
    {
        return Some(Join);
    }
    // LB15c: SP ÷ IS NU; LB15d: × IS
    if b == Is {
        if a == Sp && x.after_b?.is_some_and(|e| e.cls == Nu) {
            return Some(Break);
        }
        return Some(Join);
    }
    // LB16: (CL | CP) SP* × NS; LB17: B2 SP* × B2
    if (matches!(nsp, Some(Cl | Cp | CpEa)) && b == Ns) || (nsp == Some(B2) && b == B2) {
        return Some(Join);
    }
    // LB18
    if a == Sp {
        return Some(Break);
    }
    // LB19: × QU (but QU_Pi), QU × (but QU_Pf)
    if matches!(b, Qu | QuPf) || matches!(a, Qu | QuPi) {
        return Some(Join);
    }
    // LB19a: [^EastAsian] × QU; × QU ([^EastAsian] | eot); QU × [^EastAsian]; ([^EastAsian] | sot) QU ×
    if is_qu(b) && (!x.a.ea()? || x.after_b?.map_or(Some(true), |e| e.ea().map(|ea| !ea))?) {
        return Some(Join);
    }
    if is_qu(a) && (!x.b.ea()? || x.before_a?.map_or(Some(true), |e| e.ea().map(|ea| !ea))?) {
        return Some(Join);
    }
    // LB20
    if a == Cb || b == Cb {
        return Some(Break);
    }
    // LB20a: (sot | BK | CR | LF | NL | SP | ZW | CB | GL) (HY | HH) × (AL | HL)
    if matches!(a, Hy | Hh)
        && matches!(b, Al | Hl)
        && x.before_a?.is_none_or(|e| matches!(e.cls, Bk | Cr | Lf | Nl | Sp | Zw | Cb | Gl))
    {
        return Some(Join);
    }
    // LB21
    if matches!(b, Ba | Hh | Hy | Ns) || a == Bb {
        return Some(Join);
    }
    // LB21a: HL (HY | HH) × [^HL]
    if matches!(a, Hy | Hh) && b != Hl && x.before_a?.is_some_and(|e| e.cls == Hl) {
        return Some(Join);
    }
    // LB21b, LB22
    if (a == Sy && b == Hl) || b == In {
        return Some(Join);
    }
    // LB23, LB23a, LB24
    let alpha = |c: Lb| matches!(c, Al | Hl);
    if (alpha(a) && b == Nu)
        || (a == Nu && alpha(b))
        || (a == Pr && matches!(b, Id | Eb | Em))
        || (matches!(a, Id | Eb | Em) && b == Po)
        || (matches!(a, Pr | Po) && alpha(b))
        || (alpha(a) && matches!(b, Pr | Po))
    {
        return Some(Join);
    }
    // LB25: NU (SY | IS)* (CL | CP)? × (PO | PR); NU (SY | IS)* × NU; (PO | PR) × OP IS? NU;
    // (PO | PR | HY | IS) × NU
    if matches!(b, Po | Pr) && matches!(a, Cl | Cp | CpEa | Nu | Sy | Is) && x.num? != 0 {
        return Some(Join);
    }
    if b == Nu && (matches!(a, Po | Pr | Hy | Is) || (matches!(a, Nu | Sy) && x.num? == 1)) {
        return Some(Join);
    }
    if matches!(a, Po | Pr) && matches!(b, Op | OpEa) {
        match x.after_b? {
            Some(e) if e.cls == Nu => return Some(Join),
            Some(e) if e.cls == Is && x.after_b2?.is_some_and(|e| e.cls == Nu) => return Some(Join),
            _ => {}
        }
    }
    // LB26, LB27
    let jamo = |c: Lb| matches!(c, Jl | Jv | Jt | H2 | H3);
    if (a == Jl && matches!(b, Jl | Jv | H2 | H3))
        || (matches!(a, Jv | H2) && matches!(b, Jv | Jt))
        || (matches!(a, Jt | H3) && b == Jt)
        || (jamo(a) && b == Po)
        || (a == Pr && jamo(b))
    {
        return Some(Join);
    }
    // LB28
    if alpha(a) && alpha(b) {
        return Some(Join);
    }
    // LB28a: AP × (AK | ◌ | AS); (AK | ◌ | AS) × (VF | VI); (AK | ◌ | AS) VI × (AK | ◌);
    // (AK | ◌ | AS) × (AK | ◌ | AS) VF
    if a == Ap && x.b.aksara()? {
        return Some(Join);
    }
    if matches!(b, Vf | Vi) && x.a.aksara()? {
        return Some(Join);
    }
    if a == Vi && x.b.ak_or_circle()? && x.before_a?.map_or(Some(false), |e| e.aksara())? {
        return Some(Join);
    }
    if matches!(a, Ak | As | Al)
        && matches!(b, Ak | As | Al)
        && x.a.aksara()?
        && x.b.aksara()?
        && x.after_b?.is_some_and(|e| e.cls == Vf)
    {
        return Some(Join);
    }
    // LB29, LB30
    if (a == Is && alpha(b)) || (matches!(a, Al | Hl | Nu) && b == Op) || (a == Cp && matches!(b, Al | Hl | Nu)) {
        return Some(Join);
    }
    // LB30a: regional indicators in pairs
    if a == Ri && b == Ri {
        return Some(if x.ri_odd? { Join } else { Break });
    }
    // LB30b: EB × EM; [\p{Extended_Pictographic} & \p{Cn}] × EM
    if b == Em && (a == Eb || x.a.ep_cn()?) {
        return Some(Join);
    }
    Some(Break) // LB31
}

/// Pair table entries: 2 bits without spaces between, 2 bits with.
const JOIN: u8 = 0;
const BREAK: u8 = 1;
const MANDATORY: u8 = 2;
const CONTEXT: u8 = 3;

fn code(d: Option<Decision>) -> u8 {
    match d {
        Some(Decision::Join) => JOIN,
        Some(Decision::Break) => BREAK,
        Some(Decision::Mandatory) => MANDATORY,
        None => CONTEXT,
    }
}

/// The pair table: entry `[nsp][b]` (the last element that is not SP, and the next element), built once from
/// [`decide`] with nothing but the two classes known.
fn pairs() -> &'static [u8; N * N] {
    static PAIRS: OnceLock<[u8; N * N]> = OnceLock::new();
    PAIRS.get_or_init(|| {
        let mut t = [0u8; N * N];
        for (i, &row) in LB_ALL.iter().enumerate() {
            for (j, &b) in LB_ALL.iter().enumerate() {
                let unknown = Ctx {
                    a: El::class(row),
                    b: El::class(b),
                    nsp: Some(El::class(row)),
                    before_nsp: None,
                    before_a: None,
                    after_b: None,
                    after_b2: None,
                    ri_odd: None,
                    num: None,
                };
                let direct = code(decide(&unknown));
                let spaced = code(decide(&Ctx { a: El::class(Lb::Sp), ..unknown }));
                t[i * N + j] = direct | (spaced << 2);
            }
        }
        t
    })
}

#[cfg(test)]
pub(super) fn pair_table() -> &'static [u8; N * N] {
    pairs()
}

/// Whether a line break opportunity must be taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BreakKind {
    /// After a line or paragraph separator (LF, CR, CR LF, NEL, U+000B, U+000C, U+2028, U+2029), and at the end
    /// of the text.
    Mandatory,
    /// A line may wrap here.
    Allowed,
}

/// A line break opportunity: the line may end before byte `offset` (and the next one start there).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LineBreak {
    /// The byte offset of the break (a char boundary; `text.len()` for the end of the text).
    pub offset: usize,
    /// Mandatory or allowed.
    pub kind: BreakKind,
}

/// The line break opportunities of a text: see [`line_breaks`].
#[derive(Clone, Debug)]
pub struct LineBreaks<'a> {
    s: &'a str,
    /// Where the next element starts (the end of `a`).
    pos: usize,
    a: El,
    before_a: Option<El>,
    nsp: Option<El>,
    before_nsp: Option<El>,
    ri_odd: bool,
    num: u8,
    done: bool,
    table: &'static [u8; N * N],
}

impl LineBreaks<'_> {
    /// The rules with all the context, for a boundary between `self.a` and `b`, which ends at `b_end`.
    fn decide_slow(&self, b: El, b_end: usize) -> Decision {
        let after_b = read_el(self.s, b_end);
        let after_b2 = after_b.and_then(|(_, end)| read_el(self.s, end));
        let ctx = Ctx {
            a: self.a,
            b,
            nsp: self.nsp,
            before_nsp: Some(self.before_nsp),
            before_a: Some(self.before_a),
            after_b: Some(after_b.map(|(e, _)| e)),
            after_b2: Some(after_b2.map(|(e, _)| e)),
            ri_odd: Some(self.ri_odd),
            num: Some(self.num),
        };
        // Everything is known, so `decide` always answers.
        decide(&ctx).unwrap_or(Decision::Break)
    }

    fn decide(&self, b: El, b_end: usize) -> Decision {
        if !self.a.zwj_end && super::grapheme::fast_path_on() {
            if let Some(nsp) = self.nsp {
                let shift = if self.a.cls == Lb::Sp { 2 } else { 0 };
                match (self.table[nsp.cls as usize * N + b.cls as usize] >> shift) & 3 {
                    JOIN => return Decision::Join,
                    BREAK => return Decision::Break,
                    MANDATORY => return Decision::Mandatory,
                    _ => {}
                }
            }
        }
        self.decide_slow(b, b_end)
    }

    /// Moves past `b`: it becomes `a`.
    fn advance(&mut self, b: El) {
        let old = self.a;
        self.ri_odd = b.cls == Lb::Ri && !(old.cls == Lb::Ri && self.ri_odd);
        self.num = match b.cls {
            Lb::Nu => 1,
            Lb::Sy | Lb::Is if self.num == 1 => 1,
            Lb::Cl | Lb::Cp | Lb::CpEa if self.num == 1 => 2,
            _ => 0,
        };
        if b.cls != Lb::Sp {
            self.before_nsp = Some(old);
            self.nsp = Some(b);
        }
        self.before_a = Some(old);
        self.a = b;
    }
}

impl Iterator for LineBreaks<'_> {
    type Item = LineBreak;

    fn next(&mut self) -> Option<LineBreak> {
        while !self.done {
            let Some((b, b_end)) = read_el(self.s, self.pos) else {
                self.done = true;
                return Some(LineBreak { offset: self.s.len(), kind: BreakKind::Mandatory });
                // LB3
            };
            let at = self.pos;
            let decision = self.decide(b, b_end);
            self.advance(b);
            self.pos = b_end;
            match decision {
                Decision::Join => {}
                Decision::Break => return Some(LineBreak { offset: at, kind: BreakKind::Allowed }),
                Decision::Mandatory => return Some(LineBreak { offset: at, kind: BreakKind::Mandatory }),
            }
        }
        None
    }
}

impl FusedIterator for LineBreaks<'_> {}

/// Where [`line_breaks`] can start on `s` and still give `s`'s own opportunities after byte `from` (a char
/// boundary): the start of the character before one, ending at or before `from`, that holds no state the rules look
/// back through (a letter, not a space, numeric, regional indicator or combining character), with no combining
/// character after it; 0 when none is found within a few hundred characters (0.36 2b3, long lines in chunks).
pub(crate) fn restart_before(s: &str, from: usize) -> usize {
    let lb = |c: char| Props::of(c).lb();
    let plain = |c: char| matches!(lb(c), Lb::Al | Lb::Hl | Lb::Id | Lb::H2 | Lb::H3 | Lb::Jl | Lb::Jv | Lb::Jt);
    let mut p = from.min(s.len());
    while !s.is_char_boundary(p) {
        p -= 1;
    }
    let mut back = s[..p].char_indices().rev();
    let mut after = s[p..].chars().next();
    let (mut cur, mut prev) = (back.next(), back.next());
    for _ in 0..512 {
        let (Some((_, c1)), Some((q, c0))) = (cur, prev) else { return 0 };
        if plain(c1) && !matches!(lb(c0), Lb::Cm | Lb::Zwj) && after.is_none_or(|a| !matches!(lb(a), Lb::Cm | Lb::Zwj))
        {
            return q;
        }
        after = Some(c1);
        (cur, prev) = (prev, back.next());
    }
    0
}

/// The line break opportunities of `s` after byte `from` and up to byte `to` (both included at `to`), exactly as
/// [`line_breaks`] of the whole of `s` gives them, from a restart point found by [`restart_before`] (0.36 2b3).
pub(crate) fn line_breaks_in(s: &str, from: usize, to: usize) -> impl Iterator<Item = LineBreak> + '_ {
    let q = restart_before(s, from);
    line_breaks(&s[q..])
        .map(move |b| LineBreak { offset: b.offset + q, kind: b.kind })
        .skip_while(move |b| b.offset <= from)
        .take_while(move |b| b.offset <= to)
}

/// The end of the elements the rules look at after a boundary at `pos`: three elements on (their combining
/// characters included), so an edit at or after it leaves the opportunities before `pos` as they were; past the
/// text's end (`s.len() + 1`) when the rules look at its end (0.36 2b3).
pub(crate) fn context_end(s: &str, pos: usize) -> usize {
    let mut at = pos.min(s.len());
    while !s.is_char_boundary(at) {
        at += 1;
    }
    for _ in 0..3 {
        match read_el(s, at) {
            Some((_, end)) => at = end,
            None => return s.len() + 1,
        }
    }
    at
}

/// The line break opportunities of `s` by UAX #14 (Unicode 17.0.0), in order: each place a line may end
/// ([`BreakKind::Allowed`]) or must ([`BreakKind::Mandatory`], after a line separator, and at the end of the
/// text). Empty text has none; the start of the text is never one. Prohibited places are not given.
///
/// The default rules, untailored: no breaks inside runs of Thai, Lao, Khmer or Myanmar (those need a dictionary),
/// and CJ characters (small kana) treated as NS (no break before them).
///
/// ```
/// use brightkiln::unicode::{line_breaks, BreakKind};
/// let text = "Hello, world! (€2.50)\nNext";
/// let breaks: Vec<(usize, BreakKind)> = line_breaks(text).map(|b| (b.offset, b.kind)).collect();
/// assert_eq!(
///     breaks,
///     [(7, BreakKind::Allowed), (14, BreakKind::Allowed), (24, BreakKind::Mandatory), (28, BreakKind::Mandatory)]
/// );
/// ```
pub fn line_breaks(s: &str) -> LineBreaks<'_> {
    let table = pairs();
    match read_el(s, 0) {
        Some((a, end)) => LineBreaks {
            s,
            pos: end,
            a,
            before_a: None,
            nsp: (a.cls != Lb::Sp).then_some(a),
            before_nsp: None,
            ri_odd: a.cls == Lb::Ri,
            num: u8::from(a.cls == Lb::Nu),
            done: false,
            table,
        },
        None => LineBreaks {
            s,
            pos: 0,
            a: El::class(Lb::Sp),
            before_a: None,
            nsp: None,
            before_nsp: None,
            ri_odd: false,
            num: 0,
            done: true,
            table,
        },
    }
}
