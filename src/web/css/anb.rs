//! `2n+1`, as in `:nth-child()` (CSS Syntax 3, section 6).

use super::parse::{parse_components, Component};
use super::token::Token;
use crate::data::DataError;
use std::fmt;

/// Every `a`th place, from place `b` on: `2n+1`, `odd`, `-n+3`, `5`.
///
/// ```
/// use brightkiln::web::css::Nth;
///
/// let odd = Nth::parse("odd").unwrap();
/// assert_eq!(odd, Nth { a: 2, b: 1 });
/// assert!(odd.contains(3) && !odd.contains(4));
/// assert_eq!(odd.to_string(), "2n+1");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Nth {
    /// The step.
    pub a: i32,
    /// The offset.
    pub b: i32,
}

impl Nth {
    /// Reads one. Numbers beyond an `i32` are held to its range.
    pub fn parse(text: &str) -> Result<Nth, DataError> {
        Nth::read(&parse_components(text)?)
            .filter(|(_, rest)| rest.iter().all(Component::is_whitespace))
            .map(|(nth, _)| nth)
            .ok_or_else(|| DataError::plain("expected a formula, as in '2n+1'"))
    }

    /// Whether this place, counted from 1, is one of them.
    pub fn contains(self, place: usize) -> bool {
        let (a, b) = (i128::from(self.a), i128::from(self.b));
        let from = place as i128 - b;
        if a == 0 {
            return from == 0;
        }
        from % a == 0 && from / a >= 0
    }

    /// Reads one from the start of a list, and gives what follows.
    pub(super) fn read(list: &[Component]) -> Option<(Nth, &[Component])> {
        let mut rest = skip(list);
        let first = rest.first()?;
        rest = &rest[1..];
        // A `+` may be before `n`, with nothing between.
        let (plus, first) = if first.is(&Token::Delim('+')) {
            let next = rest.first()?;
            rest = &rest[1..];
            (true, next)
        } else {
            (false, first)
        };
        let (a, unit) = match first.token()? {
            Token::Number(n) if !plus => return Some((Nth { a: 0, b: n.as_i32()? }, rest)),
            Token::Ident(name) if !plus && name.eq_ignore_ascii_case("odd") => return Some((Nth { a: 2, b: 1 }, rest)),
            Token::Ident(name) if !plus && name.eq_ignore_ascii_case("even") => {
                return Some((Nth { a: 2, b: 0 }, rest))
            }
            Token::Dimension { number, unit } if !plus => (number.as_i32()?, unit.as_str()),
            Token::Ident(name) => match name.strip_prefix('-') {
                Some(_) if plus => return None,
                Some(name) => (-1, name),
                None => (1, name.as_str()),
            },
            _ => return None,
        };
        let after = unit.strip_prefix(['n', 'N'])?;
        if after == "-" {
            // `n- 5`
            let (b, rest) = unsigned(skip(rest))?;
            return Some((Nth { a, b: held(-b) }, rest));
        }
        if !after.is_empty() {
            // `n-5`
            let digits = after.strip_prefix('-').filter(|d| d.bytes().all(|b| b.is_ascii_digit()))?;
            return Some((Nth { a, b: held(-digits.parse::<i64>().unwrap_or(i64::MAX)) }, rest));
        }
        let next = skip(rest);
        match next.first().and_then(Component::token) {
            Some(Token::Number(n)) if n.is_signed() => Some((Nth { a, b: n.as_i32()? }, &next[1..])),
            Some(Token::Delim(sign @ ('+' | '-'))) => {
                let (b, rest) = unsigned(skip(&next[1..]))?;
                Some((Nth { a, b: held(if *sign == '-' { -b } else { b }) }, rest))
            }
            _ => Some((Nth { a, b: 0 }, rest)),
        }
    }
}

fn skip(list: &[Component]) -> &[Component] {
    &list[list.iter().take_while(|c| c.is_whitespace()).count()..]
}

/// A number as an `i32`, or the nearest that can be.
fn held(n: i64) -> i32 {
    n.clamp(i32::MIN.into(), i32::MAX.into()) as i32
}

fn unsigned(list: &[Component]) -> Option<(i64, &[Component])> {
    let n = list.first()?.number().filter(|n| !n.is_signed() && n.is_integer())?;
    Some((n.value() as i64, &list[1..]))
}

impl fmt::Display for Nth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.a {
            0 => return write!(f, "{}", self.b),
            1 => f.write_str("n")?,
            -1 => f.write_str("-n")?,
            a => write!(f, "{a}n")?,
        }
        if self.b != 0 {
            write!(f, "{:+}", self.b)?;
        }
        Ok(())
    }
}
