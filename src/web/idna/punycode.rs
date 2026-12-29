//! Punycode (RFC 3492): Unicode in the ASCII letters, digits and hyphens that a label of a host name may have.
//!
//! The RFC's own steps go through the whole text for every different character of it, or move the rest of it for every one
//! put in. A long label can be hostile, so both ways count places in a tree ([`Places`]) instead.

const BASE: u32 = 36;
const TMIN: u32 = 1;
const TMAX: u32 = 26;
/// Numbers are kept below this, as in most implementations of the RFC: what is over it is an error both ways.
const LIMIT: u32 = i32::MAX as u32;

/// How much each place holds, where the sum up to one and the place of a sum are found in a few steps (a Fenwick tree).
struct Places(Vec<usize>);

impl Places {
    /// `n` places with `each` in every one.
    fn new(n: usize, each: usize) -> Places {
        Places((0..=n).map(|i| (i - (i & i.saturating_sub(1))) * each).collect())
    }

    fn change(&mut self, place: usize, by: isize) {
        let mut i = place + 1;
        while let Some(sum) = self.0.get_mut(i) {
            *sum = sum.wrapping_add_signed(by);
            i = (i | (i - 1)) + 1;
        }
    }

    /// The sum of the places before this one.
    fn before(&self, place: usize) -> usize {
        let (mut i, mut sum) = (place, 0);
        while i > 0 {
            sum += self.0[i];
            i &= i - 1;
        }
        sum
    }

    /// The place that has `n` before it, and is not empty itself.
    fn find(&self, mut n: usize) -> usize {
        let mut place = 0;
        let mut step = self.0.len().next_power_of_two();
        while step > 0 {
            if let Some(&sum) = self.0.get(place + step) {
                if sum <= n {
                    n -= sum;
                    place += step;
                }
            }
            step /= 2;
        }
        place
    }
}

fn adapt(delta: u32, count: u32, first: bool) -> u32 {
    let mut delta = if first { delta / 700 } else { delta / 2 };
    delta += delta / count;
    let mut k = 0;
    while delta > (BASE - TMIN) * TMAX / 2 {
        delta /= BASE - TMIN;
        k += BASE;
    }
    k + (BASE - TMIN + 1) * delta / (delta + 38)
}

/// The threshold of the digit at `k`.
fn threshold(k: u32, bias: u32) -> u32 {
    k.saturating_sub(bias).clamp(TMIN, TMAX)
}

/// Text as Punycode, without the `xn--` that a label has before it. `None` if it is too long for the numbers that Punycode
/// counts with, which takes thousands of characters.
///
/// ```
/// use brightkiln::web::idna::{punycode_decode, punycode_encode};
///
/// assert_eq!(punycode_encode("bücher").as_deref(), Some("bcher-kva"));
/// assert_eq!(punycode_decode("bcher-kva").as_deref(), Some("bücher"));
/// ```
pub fn punycode_encode(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: String = chars.iter().filter(|c| c.is_ascii()).collect();
    let first = u32::try_from(out.len()).ok()?;
    if first > 0 {
        out.push('-');
    }
    let mut rest: Vec<(u32, usize)> =
        chars.iter().enumerate().filter(|(_, c)| !c.is_ascii()).map(|(i, c)| (u32::from(*c), i)).collect();
    rest.sort_unstable();
    // Which characters are written already.
    let mut written = Places::new(chars.len(), 0);
    chars.iter().enumerate().filter(|(_, c)| c.is_ascii()).for_each(|(i, _)| written.change(i, 1));
    let (mut n, mut bias) = (0x80, 72);
    // Where the last one was, and how many are written before there.
    let mut last = 0;
    for (done, (c, place)) in (first..).zip(rest) {
        let here = written.before(place);
        let delta = if c == n {
            u32::try_from(here - last).ok()?
        } else {
            // To the end of the text, all the characters between, and from the start to here.
            let turn = (c - n - 1).checked_mul(done + 1)?;
            let end = u32::try_from(done as usize - last + 1 + here).ok()?;
            turn.checked_add(end)?
        };
        n = c;
        if delta > LIMIT {
            return None;
        }
        let (mut q, mut k) = (delta, BASE);
        loop {
            let t = threshold(k, bias);
            if q < t {
                break;
            }
            out.push(digit(t + (q - t) % (BASE - t)));
            q = (q - t) / (BASE - t);
            k += BASE;
        }
        out.push(digit(q));
        bias = adapt(delta, done + 1, done == first);
        written.change(place, 1);
        last = here + 1;
    }
    Some(out)
}

fn digit(d: u32) -> char {
    char::from(if d < 26 { b'a' + d as u8 } else { b'0' + (d as u8 - 26) })
}

/// The text that Punycode stands for, without the `xn--`; `None` if it is no Punycode. It says nothing about whether a label
/// may have that text: [`to_unicode`](super::to_unicode) does.
pub fn punycode_decode(code: &str) -> Option<String> {
    let (basic, code) = code.rsplit_once('-').filter(|(basic, _)| !basic.is_empty()).unwrap_or(("", code));
    if !basic.is_ascii() {
        return None;
    }
    let (mut n, mut i, mut bias) = (0x80u32, 0u32, 72);
    // Each character with where it goes among those before it.
    let mut puts: Vec<(char, usize)> = Vec::new();
    let mut digits = code.bytes();
    while digits.len() > 0 {
        let old = i;
        let (mut weight, mut k) = (1u32, BASE);
        loop {
            let d = match digits.next()? {
                c @ b'a'..=b'z' => c - b'a',
                c @ b'A'..=b'Z' => c - b'A',
                c @ b'0'..=b'9' => c - b'0' + 26,
                _ => return None,
            };
            let d = u32::from(d);
            i = i.checked_add(d.checked_mul(weight)?).filter(|i| *i <= LIMIT)?;
            let t = threshold(k, bias);
            if d < t {
                break;
            }
            weight = weight.checked_mul(BASE - t)?;
            k += BASE;
        }
        let count = u32::try_from(basic.len() + puts.len() + 1).ok()?;
        bias = adapt(i - old, count, old == 0);
        n = n.checked_add(i / count)?;
        i %= count;
        puts.push((char::from_u32(n).filter(|c| !c.is_ascii())?, i as usize));
        i += 1;
    }
    // From the last one back, each is where so many places are still free before it.
    let mut out = vec!['\0'; basic.len() + puts.len()];
    let mut free = Places::new(out.len(), 1);
    let mut taken = vec![false; out.len()];
    for (c, i) in puts.into_iter().rev() {
        let place = free.find(i);
        free.change(place, -1);
        out[place] = c;
        taken[place] = true;
    }
    let mut basic = basic.chars();
    out.iter_mut().zip(taken).filter(|(_, taken)| !taken).for_each(|(o, _)| *o = basic.next().unwrap_or('\0'));
    Some(out.into_iter().collect())
}
