//! `CFF `: Type 2 charstring outlines (see the module's "Outlines" for the rules).
//!
//! The table is read as FreeType reads it for unhinted outlines, with the same answers on damaged data, so that
//! outlines match swash's exactly: the operand stack keeps its 513 slots between operators (an operator reading
//! past the operands given reads what an earlier one left there, a pop from an empty stack reads slot 0), integers
//! and 16.16 values stay apart on it, unknown operators clear it, and coordinates go through FreeType's scaling
//! steps (to whole font units, then the font matrix).

use super::{FontError, FontErrorKind, Segment};

type Res<T> = Result<T, FontError>;

fn damaged(what: &str) -> FontError {
    FontError::damaged(what)
}

fn limit(what: &str) -> FontError {
    FontError::new(FontErrorKind::Limit, format!("a glyph has {what}"))
}

/// Operands a charstring or DICT may stack.
const MAX_STACK: usize = 513;
/// Subroutine calls (and `seac` components) nested deeper than this fail.
const MAX_NESTING: u32 = 10;
/// The most operators and operands one glyph may run (Type 2 has no loops, but nested subroutines multiply).
const MAX_OPS: u32 = 1 << 20;
/// The most segments one glyph may have.
const MAX_SEGMENTS: usize = 1 << 18;

const ONE: i32 = 1 << 16;
const IDENTITY: [i32; 6] = [ONE, 0, 0, ONE, 0, 0];

// 16.16 arithmetic, as FreeType does it (and wrapping where it wraps).

fn fmul(a: i32, b: i32) -> i32 {
    let ab = a as i64 * b as i64;
    ((ab + 0x8000 - i64::from(ab < 0)) >> 16) as i32
}

fn fdiv(a: i32, b: i32) -> i32 {
    let neg = (a < 0) ^ (b < 0);
    let (au, bu) = (a.unsigned_abs() as u64, b.unsigned_abs() as u64);
    let q = ((au << 16) + (bu >> 1)).checked_div(bu).map_or(0x7FFF_FFFF_u32, |q| q as u32);
    if neg {
        (q as i32).wrapping_neg()
    } else {
        q as i32
    }
}

/// `s · a / b`, rounded, on the raw values.
fn fmul_div(s: i32, a: i32, b: i32) -> i32 {
    let mut neg = false;
    let mut su = s as u64;
    let mut au = a as u64;
    let mut bu = b as u64;
    if s < 0 {
        su = 0u64.wrapping_sub(su);
        neg = !neg;
    }
    if a < 0 {
        au = 0u64.wrapping_sub(au);
        neg = !neg;
    }
    if b < 0 {
        bu = 0u64.wrapping_sub(bu);
        neg = !neg;
    }
    let r = su.wrapping_mul(au).wrapping_add(bu >> 1).checked_div(bu).unwrap_or(0x7FFF_FFFF);
    if neg {
        (r as i32).wrapping_neg()
    } else {
        r as i32
    }
}

fn from_int(i: i32) -> i32 {
    i.wrapping_shl(16)
}

const POWERS_OF_TEN: [i32; 10] = [1, 10, 100, 1000, 10_000, 100_000, 1_000_000, 10_000_000, 100_000_000, 1_000_000_000];

fn ten_to(i: i32) -> i32 {
    usize::try_from(i).ok().and_then(|i| POWERS_OF_TEN.get(i)).copied().unwrap_or(1)
}

/// A read position that moves on even when a read fails (as FreeType's does).
struct Cursor<'a> {
    d: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(d: &'a [u8]) -> Cursor<'a> {
        Cursor { d, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.d.len().saturating_sub(self.pos)
    }

    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let at = self.pos;
        let end = at.checked_add(n)?;
        self.pos = end;
        self.d.get(at..end)
    }

    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }

    fn i16(&mut self) -> Option<i16> {
        self.bytes(2).map(|b| i16::from_be_bytes([b[0], b[1]]))
    }

    fn i32(&mut self) -> Option<i32> {
        self.bytes(4).map(|b| i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

fn cut() -> FontError {
    damaged("a charstring or DICT is cut short")
}

/// An integer operand (charstrings and DICTs share the encodings, but for 29 and 30).
fn int(c: &mut Cursor<'_>, b0: u8) -> Res<i32> {
    Ok(match b0 {
        32..=246 => b0 as i32 - 139,
        247..=250 => (b0 as i32 - 247) * 256 + c.u8().ok_or_else(cut)? as i32 + 108,
        251..=254 => -(b0 as i32 - 251) * 256 - c.u8().ok_or_else(cut)? as i32 - 108,
        28 => c.i16().ok_or_else(cut)? as i32,
        29 => c.i32().ok_or_else(cut)?,
        _ => return Err(damaged("a number is badly encoded")),
    })
}

/// The operand stack.
struct Stack {
    v: [i32; MAX_STACK],
    fixed: [bool; MAX_STACK],
    top: usize,
}

impl Stack {
    fn new() -> Stack {
        Stack { v: [0; MAX_STACK], fixed: [false; MAX_STACK], top: 0 }
    }

    fn push(&mut self, v: i32, fixed: bool) -> Res<()> {
        if self.top == MAX_STACK {
            return Err(limit("more than 513 operands"));
        }
        self.v[self.top] = v;
        self.fixed[self.top] = fixed;
        self.top += 1;
        Ok(())
    }

    /// The slot popped: the top, or slot 0 when the stack is empty.
    fn pop(&mut self) -> usize {
        if self.top > 0 {
            self.top -= 1;
        }
        self.top
    }

    fn get_fixed(&self, i: usize) -> i32 {
        match self.v.get(i) {
            None => 0,
            Some(&v) if self.fixed[i] => v,
            Some(&v) => from_int(v),
        }
    }

    fn get_int(&self, i: usize) -> Res<i32> {
        match self.v.get(i) {
            None => Ok(0),
            Some(_) if self.fixed[i] => Err(damaged("an integer operand is a fraction")),
            Some(&v) => Ok(v),
        }
    }

    fn pop_fixed(&mut self) -> i32 {
        let i = self.pop();
        self.get_fixed(i)
    }

    fn pop_int(&mut self) -> Res<i32> {
        let i = self.pop();
        self.get_int(i)
    }

    /// `N` values from `first`, those past the top read as 0.
    fn array<const N: usize>(&self, first: usize) -> [i32; N] {
        let mut out = [0; N];
        for (k, o) in out.iter_mut().enumerate() {
            let i = first.saturating_add(k);
            if i < self.top {
                *o = self.get_fixed(i);
            }
        }
        out
    }

    fn exch(&mut self) -> Res<()> {
        if self.top < 2 {
            return Err(damaged("a charstring's stack is too short"));
        }
        self.v.swap(self.top - 1, self.top - 2);
        self.fixed.swap(self.top - 1, self.top - 2);
        Ok(())
    }

    fn drop(&mut self, n: usize) {
        self.top = self.top.saturating_sub(n);
    }

    /// Deltas to values (blue zones and stem snaps), wrapping as FreeType does.
    fn prefix_sum(&mut self) {
        if self.top > 1 {
            let mut sum = 0i32;
            for i in 0..self.top {
                sum = sum.wrapping_add(self.get_fixed(i));
                self.v[i] = sum;
                self.fixed[i] = true;
            }
        }
    }
}

// Real numbers (DICT operand 30), read as FreeType's `cff_parse_real` reads them.

const BCD_OVERFLOW: i32 = 0x7FFF_FFFF;
const BCD_NUMBER_LIMIT: i32 = 0x0CCC_CCCC;
const BCD_INTEGER_LIMIT: i32 = 0x7FFF;

#[derive(Clone, Copy, Default)]
struct Bcd {
    error: Option<i32>,
    number: i32,
    sign: i32,
    exponent: i32,
    exponent_add: i32,
    integer_len: i32,
    fraction_len: i32,
}

impl Bcd {
    fn read(c: &mut Cursor<'_>) -> Res<Bcd> {
        #[derive(PartialEq)]
        enum Phase {
            Integer,
            Fraction,
            Exponent,
        }
        let mut phase = Phase::Integer;
        let (mut sign, mut exponent_sign) = (1, 1);
        let (mut number, mut exponent, mut exponent_add, mut integer_len, mut fraction_len) = (0i32, 0i32, 0, 0, 0);
        'outer: loop {
            let b = c.u8().ok_or_else(cut)?;
            for nibble in [b >> 4, b & 0xF] {
                match phase {
                    Phase::Integer => match nibble {
                        0..=9 => {
                            if number >= BCD_NUMBER_LIMIT {
                                exponent_add += 1;
                            } else if nibble != 0 || number != 0 {
                                number = number * 10 + nibble as i32;
                                integer_len += 1;
                            }
                        }
                        0xE => sign = -1,
                        0xA => phase = Phase::Fraction,
                        0xB => phase = Phase::Exponent,
                        0xC => {
                            phase = Phase::Exponent;
                            exponent_sign = -1;
                        }
                        _ => break 'outer,
                    },
                    Phase::Fraction => match nibble {
                        0..=9 => {
                            if nibble == 0 && number == 0 {
                                exponent_add -= 1;
                            } else if number < BCD_NUMBER_LIMIT && fraction_len < 9 {
                                number = number * 10 + nibble as i32;
                                fraction_len += 1;
                            }
                        }
                        0xB => phase = Phase::Exponent,
                        0xC => {
                            phase = Phase::Exponent;
                            exponent_sign = -1;
                        }
                        _ => break 'outer,
                    },
                    Phase::Exponent => match nibble {
                        0..=9 => {
                            if exponent > 1000 {
                                let error = if exponent_sign == -1 { 0 } else { BCD_OVERFLOW };
                                return Ok(Bcd { error: Some(error), ..Bcd::default() });
                            }
                            exponent = exponent * 10 + nibble as i32;
                        }
                        _ => break 'outer,
                    },
                }
            }
        }
        Ok(Bcd {
            error: None,
            number,
            sign,
            exponent: exponent * exponent_sign,
            exponent_add,
            integer_len,
            fraction_len,
        })
    }

    fn value(&self, by_1000: bool) -> i32 {
        if let Some(e) = self.error {
            return e;
        }
        let mut number = self.number;
        if number == 0 {
            return 0;
        }
        let exponent = self.exponent + self.exponent_add + if by_1000 { 3 } else { 0 };
        let integer_len = self.integer_len + exponent;
        let mut fraction_len = self.fraction_len - exponent;
        if integer_len > 5 {
            return BCD_OVERFLOW;
        }
        if integer_len < -5 {
            return 0;
        }
        if integer_len < 0 {
            number /= ten_to(-integer_len);
            fraction_len += integer_len;
        }
        if fraction_len == 10 {
            number /= 10;
            fraction_len -= 1;
        }
        let mut result = if fraction_len > 0 {
            let b = ten_to(fraction_len);
            if number / b > BCD_INTEGER_LIMIT {
                0
            } else {
                fdiv(number, b)
            }
        } else {
            number = number.wrapping_mul(ten_to(-fraction_len));
            if number > BCD_INTEGER_LIMIT {
                return BCD_OVERFLOW;
            }
            number << 16
        };
        if by_1000 {
            result = fdiv(result, from_int(1000));
        }
        result.wrapping_mul(self.sign)
    }

    /// The value and its power-of-ten scaling (for font matrices).
    fn scaled(&self) -> Res<(i32, i32)> {
        if let Some(e) = self.error {
            return Ok((e, 0));
        }
        let mut number = self.number;
        if number == 0 {
            return Ok((0, 0));
        }
        let fraction_len = self.fraction_len + self.integer_len;
        let mut exponent = self.exponent + self.exponent_add + self.integer_len;
        let (result, scaling);
        if fraction_len <= 5 {
            if number > BCD_INTEGER_LIMIT {
                result = fdiv(number, 10);
                scaling = exponent - fraction_len + 1;
            } else {
                if exponent > 0 {
                    let new_fraction_len = exponent.min(5);
                    let shift = new_fraction_len - fraction_len;
                    if shift > 0 {
                        exponent -= new_fraction_len;
                        number = number.wrapping_mul(ten_to(shift));
                        if number > BCD_INTEGER_LIMIT {
                            number /= 10;
                            exponent += 1;
                        }
                    } else {
                        exponent -= fraction_len;
                    }
                } else {
                    exponent -= fraction_len;
                }
                result = number.wrapping_shl(16);
                scaling = exponent;
            }
        } else {
            let p = |i: i32| -> Res<i32> {
                usize::try_from(i)
                    .ok()
                    .and_then(|i| POWERS_OF_TEN.get(i))
                    .copied()
                    .ok_or_else(|| damaged("a font matrix value is badly encoded"))
            };
            if number / p(fraction_len - 5)? > BCD_INTEGER_LIMIT {
                result = fdiv(number, p(fraction_len - 4)?);
                scaling = exponent - 4;
            } else {
                result = fdiv(number, p(fraction_len - 5)?);
                scaling = exponent - 5;
            }
        }
        Ok((result.wrapping_mul(self.sign), scaling))
    }
}

/// A font matrix (xx, yx, xy, yy, dx, dy, 16.16) and the em it gives, in units.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Matrix {
    m: [i32; 6],
    scale: i32,
}

/// A DICT number read with its power-of-ten scaling.
fn scaled_number(c: &mut Cursor<'_>) -> Res<(i32, i32)> {
    let b0 = c.u8().ok_or_else(cut)?;
    match b0 {
        30 => Bcd::read(c)?.scaled(),
        28 | 29 | 32..=254 => {
            let num = int(c, b0)?;
            if num > BCD_INTEGER_LIMIT {
                let mut int_len = 10;
                for (i, p) in POWERS_OF_TEN.iter().enumerate().skip(5) {
                    if num < *p {
                        int_len = i;
                        break;
                    }
                }
                let scaling =
                    if num - POWERS_OF_TEN[int_len - 5] > BCD_INTEGER_LIMIT { int_len - 4 } else { int_len - 5 };
                Ok((fdiv(num, POWERS_OF_TEN[scaling]), scaling as i32))
            } else {
                Ok((num.wrapping_shl(16), 0))
            }
        }
        _ => Err(damaged("a number is badly encoded")),
    }
}

fn degenerate(m: &[i32; 6]) -> bool {
    let [mut xx, mut yx, mut xy, mut yy] = [m[0], m[1], m[2], m[3]].map(|v| v as i64);
    let val = xx.abs() | yx.abs() | xy.abs() | yy.abs();
    if val == 0 || val > 0x7FFF_FFFF {
        return true;
    }
    let msb = 32 - (val as i32).leading_zeros() as i32 - 1;
    let shift = msb - 12;
    if shift > 0 {
        xx >>= shift;
        xy >>= shift;
        yx >>= shift;
        yy >>= shift;
    }
    let t1 = 32 * (xx * yy - xy * yx).abs();
    let t2 = xx * xx + xy * xy + yx * yx + yy * yy;
    t1 <= t2
}

impl Matrix {
    /// The six numbers from `c`, scaled together; `None` when they are not numbers, out of range or degenerate.
    fn read(c: &mut Cursor<'_>) -> Option<Matrix> {
        let mut values = [0i32; 6];
        let mut scalings = [0i32; 6];
        let (mut max_s, mut min_s) = (i32::MIN, i32::MAX);
        for (v, s) in values.iter_mut().zip(&mut scalings) {
            let (a, b) = scaled_number(c).ok()?;
            if a != 0 {
                max_s = max_s.max(b);
                min_s = min_s.min(b);
            }
            *v = a;
            *s = b;
        }
        let spread = max_s.wrapping_sub(min_s);
        if !(-9..=0).contains(&max_s) || !(0..=9).contains(&spread) {
            return None;
        }
        for (v, s) in values.iter_mut().zip(scalings) {
            if *v == 0 {
                continue;
            }
            let divisor = ten_to(max_s - s);
            let half = divisor >> 1;
            *v = if *v < 0 {
                if i32::MIN + half < *v {
                    (*v - half) / divisor
                } else {
                    i32::MIN / divisor
                }
            } else if i32::MAX - half > *v {
                (*v + half) / divisor
            } else {
                i32::MAX / divisor
            };
        }
        if degenerate(&values) {
            return None;
        }
        Some(Matrix { m: values, scale: ten_to(-max_s) })
    }

    fn normalize(&self) -> Matrix {
        let mut m = self.m;
        let mut scale = self.scale;
        let factor = if m[3] != 0 { m[3].wrapping_abs() } else { m[1].wrapping_abs() };
        if factor != ONE {
            scale = fdiv(scale, factor);
            for v in &mut m {
                *v = fdiv(*v, factor);
            }
        }
        m[4] >>= 16;
        m[5] >>= 16;
        Matrix { m, scale }
    }

    /// `a` then `b` (the Top DICT's and a Font DICT's matrices), as FreeType concatenates them.
    fn combine(a: &[i32; 6], b: &[i32; 6], scale: i32) -> [i32; 6] {
        let val = from_int(scale);
        let md = fmul_div;
        let xx = md(a[0], b[0], val).wrapping_add(md(a[2], b[1], val));
        let yx = md(a[1], b[0], val).wrapping_add(md(a[3], b[1], val));
        let xy = md(a[0], b[2], val).wrapping_add(md(a[2], b[3], val));
        let yy = md(a[1], b[2], val).wrapping_add(md(a[3], b[3], val));
        let dx = md(b[4], a[0], val).wrapping_add(md(b[5], a[2], val));
        let dy = md(b[4], a[1], val).wrapping_add(md(b[5], a[3], val));
        [xx, yx, xy, yy, dx, dy]
    }
}

// INDEXes.

/// An INDEX: a count, offsets, then the bytes they point into (to the end of the table).
#[derive(Clone, Copy, Default)]
struct Index {
    count: u32,
    off_size: u8,
    /// Where the offsets start, when they are all within the table.
    offsets: Option<usize>,
    /// Where the bytes start (past the end of the table when the offsets are not all in it).
    data: usize,
}

impl Index {
    /// An INDEX at `at` (at least its count and offset size must be there).
    fn read(t: &[u8], at: usize) -> Res<Index> {
        if t.len().saturating_sub(at) < 3 {
            return Err(damaged("an INDEX is cut short"));
        }
        let count = u16::from_be_bytes([t[at], t[at + 1]]) as u32;
        let off_size = t[at + 2];
        let start = at + 3;
        let end = start + (count as usize + 1) * off_size as usize;
        Ok(Index { count, off_size, offsets: (end <= t.len()).then_some(start), data: end })
    }

    /// An INDEX at `at` where two zero bytes at the very end of the table are an empty one.
    fn read_or_empty(t: &[u8], at: usize) -> Res<Index> {
        if t.len().checked_sub(at) == Some(2) && t[at] == 0 && t[at + 1] == 0 {
            return Ok(Index::default());
        }
        Index::read(t, at)
    }

    fn offset(&self, t: &[u8], i: usize) -> Option<usize> {
        let o = self.offsets?;
        if i > self.count as usize || !(1..=4).contains(&self.off_size) {
            return None;
        }
        let n = self.off_size as usize;
        let at = o + i * n;
        let v = t.get(at..at + n)?.iter().fold(0usize, |v, &b| (v << 8) | b as usize);
        v.checked_sub(1)
    }

    fn get<'a>(&self, t: &'a [u8], i: usize) -> Res<&'a [u8]> {
        let bad = || damaged("an INDEX entry is out of range");
        let a = self.offset(t, i).ok_or_else(bad)?;
        let b = self.offset(t, i.checked_add(1).ok_or_else(bad)?).ok_or_else(bad)?;
        t.get(self.data..).unwrap_or(&[]).get(a..b).ok_or_else(bad)
    }

    /// Its size in bytes.
    fn size(&self, t: &[u8]) -> Res<usize> {
        if self.count == 0 {
            return Ok(2);
        }
        let offsets = if self.offsets.is_some() { (self.count as usize + 1) * self.off_size as usize } else { 0 };
        let last = self.offset(t, self.count as usize).ok_or_else(|| damaged("an INDEX is cut short"))?;
        Ok(3 + offsets + last)
    }

    /// The bias added to a subroutine number.
    fn bias(&self) -> i32 {
        match self.count {
            0..1240 => 107,
            1240..33900 => 1131,
            _ => 32768,
        }
    }
}

// DICTs.

/// What a DICT says that outlines need.
enum Entry {
    Charstrings(usize),
    Private(usize, usize),
    FdArray(usize),
    FdSelect(usize),
    Matrix(Matrix),
    Subrs(usize),
    Charset(usize),
    Ros,
    Other,
}

/// A DICT's entries, read as FreeType reads them (an unknown operator clears the operands; an error ends nothing
/// by itself: those who need every entry stop at the first one).
struct Dict<'a> {
    d: &'a [u8],
    c: Cursor<'a>,
    stack: Stack,
    last_bcd: Option<Bcd>,
    /// Where the operands of the entry being read start (after the last entry read).
    entry_start: usize,
}

impl<'a> Dict<'a> {
    fn new(d: &'a [u8]) -> Dict<'a> {
        Dict { d, c: Cursor::new(d), stack: Stack::new(), last_bcd: None, entry_start: 0 }
    }

    fn entry(&mut self, op: u16) -> Res<Entry> {
        let s = &mut self.stack;
        let usize_of = |v: i32| v as usize;
        Ok(match op {
            // Integers popped (an error when the operand is a fraction).
            17 => Entry::Charstrings(usize_of(s.pop_int()?)),
            19 => Entry::Subrs(usize_of(s.pop_int()?)),
            15 => Entry::Charset(usize_of(s.pop_int()?)),
            0x0C24 => Entry::FdArray(usize_of(s.pop_int()?)),
            0x0C25 => Entry::FdSelect(usize_of(s.pop_int()?)),
            0..=4
            | 13
            | 16
            | 24
            | 0x0C00
            | 0x0C01
            | 0x0C05
            | 0x0C06
            | 0x0C0E
            | 0x0C11
            | 0x0C13
            | 0x0C14
            | 0x0C15
            | 0x0C16
            | 0x0C21..=0x0C23
            | 0x0C26 => {
                s.pop_int()?;
                Entry::Other
            }
            18 => {
                let len = usize_of(s.get_int(0)?);
                let start = usize_of(s.get_int(1)?);
                let end = start.checked_add(len).ok_or_else(|| damaged("a Private DICT is out of range"))?;
                Entry::Private(start, end)
            }
            0x0C1E => {
                s.get_int(0)?;
                s.get_int(1)?;
                Entry::Ros
            }
            6..=9 | 0x0C0C | 0x0C0D => {
                s.prefix_sum();
                Entry::Other
            }
            // Fractions popped, read without popping, or nothing.
            _ => {
                if matches!(op, 10 | 11 | 20 | 21 | 0x0C02..=0x0C04 | 0x0C08..=0x0C0B | 0x0C12 | 0x0C1F | 0x0C20) {
                    s.pop_fixed();
                }
                Entry::Other
            }
        })
    }

    fn known(op: u16) -> bool {
        matches!(op, 0..=11 | 13..=24 | 0x0C00..=0x0C0E | 0x0C11..=0x0C17 | 0x0C1E..=0x0C26)
    }
}

impl Iterator for Dict<'_> {
    type Item = Res<Entry>;

    fn next(&mut self) -> Option<Res<Entry>> {
        loop {
            if self.c.remaining() == 0 {
                return None;
            }
            let Some(b0) = self.c.u8() else { return Some(Err(cut())) };
            let op = match b0 {
                28 | 29 | 32..=254 => {
                    self.last_bcd = None;
                    let pushed = int(&mut self.c, b0).and_then(|v| self.stack.push(v, false));
                    match pushed {
                        Ok(()) => continue,
                        Err(e) => return Some(Err(e)),
                    }
                }
                30 => {
                    let pushed = Bcd::read(&mut self.c).and_then(|b| {
                        self.last_bcd = Some(b);
                        self.stack.push(b.value(false), true)
                    });
                    match pushed {
                        Ok(()) => continue,
                        Err(e) => return Some(Err(e)),
                    }
                }
                12 => match self.c.u8() {
                    Some(b1) => 0x0C00 | b1 as u16,
                    None => return Some(Err(cut())),
                },
                _ => b0 as u16,
            };
            if !Dict::known(op) {
                self.stack.top = 0;
                continue;
            }
            if op == 22 || op == 23 {
                return Some(Err(damaged("a CFF DICT uses variation operators")));
            }
            if op == 0x0C09 {
                // BlueScale: the real number read again, scaled by 1000.
                if let Some(b) = self.last_bcd.take() {
                    self.stack.pop_fixed();
                    if let Err(e) = self.stack.push(b.value(true), true) {
                        return Some(Err(e));
                    }
                }
            }
            if op == 0x0C07 {
                self.stack.top = 0;
                self.last_bcd = None;
                let mut c = Cursor::new(self.d);
                c.pos = self.entry_start;
                match Matrix::read(&mut c) {
                    Some(m) => return Some(Ok(Entry::Matrix(m))),
                    None => continue,
                }
            }
            self.last_bcd = None;
            let e = self.entry(op);
            self.stack.top = 0;
            self.entry_start = if self.c.pos <= self.d.len() { self.c.pos } else { 0 };
            return Some(e);
        }
    }
}

// The table.

/// Which Font DICT each glyph uses.
enum FdSelect {
    /// One byte per glyph, from this place to the end of the table.
    Bytes(usize),
    /// Ranges: first glyph, Font DICT.
    Ranges(Vec<(u32, u16)>),
}

impl FdSelect {
    fn read(t: &[u8], at: usize) -> Res<FdSelect> {
        let d = t.get(at..).unwrap_or(&[]);
        let bad = || damaged("its FDSelect is cut short or of an unknown format");
        let u16_at = |i: usize| d.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
        let u32_at = |i: usize| d.get(i..i + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
        match d.first().ok_or_else(bad)? {
            0 => Ok(FdSelect::Bytes(at + 1)),
            3 if d.len() >= 5 => {
                let n = u16_at(1).ok_or_else(bad)? as usize;
                let ranges = match d.get(3..3 + n * 3) {
                    Some(r) => r.chunks(3).map(|c| (u16::from_be_bytes([c[0], c[1]]) as u32, c[2] as u16)).collect(),
                    None => Vec::new(),
                };
                Ok(FdSelect::Ranges(ranges))
            }
            4 if d.len() >= 9 => {
                let n = u32_at(1).ok_or_else(bad)? as usize;
                let ranges = match 5usize.checked_add(n.saturating_mul(6)).and_then(|end| d.get(5..end)) {
                    Some(r) => r
                        .chunks(6)
                        .map(|c| (u32::from_be_bytes([c[0], c[1], c[2], c[3]]), u16::from_be_bytes([c[4], c[5]])))
                        .collect(),
                    None => Vec::new(),
                };
                Ok(FdSelect::Ranges(ranges))
            }
            _ => Err(bad()),
        }
    }

    fn font(&self, t: &[u8], g: u16) -> Option<u16> {
        match self {
            FdSelect::Bytes(at) => t.get(at + g as usize).map(|&b| b as u16),
            FdSelect::Ranges(r) => {
                let g = g as u32;
                let i = match r.binary_search_by(|x| x.0.cmp(&g)) {
                    Ok(i) => i,
                    Err(i) => i.saturating_sub(1),
                };
                r.get(i).map(|x| x.1)
            }
        }
    }
}

/// A `CFF ` table read for outlines.
pub(super) struct Cff {
    top_dicts: Index,
    gsubrs: Index,
    charstrings: Index,
    fd_array: Index,
    fd_select: Option<FdSelect>,
    private: (usize, usize),
    matrix: Option<Matrix>,
}

impl Cff {
    /// Reads the header, the Name, Top DICT, String and Global Subrs INDEXes and the Top DICT.
    pub(super) fn read(t: &[u8]) -> Res<Cff> {
        if t.len() < 4 {
            return Err(damaged("its `CFF ` header is cut short"));
        }
        let mut at = 4 + (t[2] as usize).saturating_sub(4);
        let next = |at: &mut usize| -> Res<Index> {
            let ix = Index::read(t, *at)?;
            let size = ix.size(t)?;
            if size > t.len() - *at {
                return Err(damaged("an INDEX is cut short"));
            }
            *at += size;
            Ok(ix)
        };
        let _names = next(&mut at)?;
        let top_dicts = next(&mut at)?;
        let _strings = next(&mut at)?;
        let gsubrs = Index::read(t, at)?;
        let mut cff = Cff {
            top_dicts,
            gsubrs,
            charstrings: Index::default(),
            fd_array: Index::default(),
            fd_select: None,
            private: (0, 0),
            matrix: None,
        };
        for e in Dict::new(top_dicts.get(t, 0)?) {
            match e? {
                Entry::Charstrings(o) => cff.charstrings = Index::read_or_empty(t, o)?,
                Entry::FdArray(o) => cff.fd_array = Index::read_or_empty(t, o)?,
                Entry::FdSelect(o) => cff.fd_select = Some(FdSelect::read(t, o)?),
                Entry::Private(s, e) => cff.private = (s, e),
                Entry::Matrix(m) => cff.matrix = Some(m.normalize()),
                _ => {}
            }
        }
        Ok(cff)
    }

    /// A glyph's outline.
    pub(super) fn outline(&self, t: &[u8], upem: u16, g: u16) -> Res<Vec<Segment>> {
        let fd = self.fd_select.as_ref().and_then(|s| s.font(t, g)).unwrap_or(0);
        let (private, fd_matrix) = if self.fd_array.count != 0 {
            let mut range = None;
            let mut matrix = None;
            for e in Dict::new(self.fd_array.get(t, fd as usize)?) {
                match e? {
                    Entry::Private(s, e) => range = Some((s, e)),
                    Entry::Matrix(m) => matrix = Some(m),
                    _ => {}
                }
            }
            (range.ok_or_else(|| damaged("a Font DICT has no Private DICT"))?, matrix)
        } else {
            (self.private, None)
        };
        let pd = t.get(private.0..private.1).ok_or_else(|| damaged("a Private DICT is out of range"))?;
        let mut subrs_at = None;
        for e in Dict::new(pd) {
            if let Entry::Subrs(o) = e? {
                subrs_at = Some(private.0.checked_add(o).ok_or_else(|| damaged("local subroutines out of range"))?);
            }
        }
        let upem = upem as i32;
        let mut scale = None;
        let matrix = match (self.matrix, fd_matrix) {
            (Some(top), Some(sub)) => {
                let s = if top.scale > 1 && sub.scale > 1 { top.scale.min(sub.scale) } else { 1 };
                let m = Matrix::combine(&top.m, &sub.m, s);
                Some(Matrix { m, scale: fmul_div(sub.scale, top.scale, s) }.normalize())
            }
            (Some(top), None) => Some(top),
            (None, Some(sub)) => Some(sub.normalize()),
            (None, None) => None,
        };
        let matrix = matrix.map(|m| {
            if m.scale != upem {
                scale = Some(fmul_div(from_int(64), upem, m.scale));
            }
            m.m
        });
        let matrix = matrix.filter(|m| *m != IDENTITY);
        let charstring = self.charstrings.get(t, g as usize)?;
        let subrs = match subrs_at {
            Some(at) => Index::read_or_empty(t, at)?,
            None => Index::default(),
        };
        let mut e = Eval {
            t,
            cff: self,
            subrs,
            pen: Pen { matrix, scale, ..Pen::default() },
            stack: Stack::new(),
            ix: 0,
            is_open: false,
            flexing: false,
            seen_width: false,
            stems: 0,
            x: 0,
            y: 0,
            in_seac: false,
            ops: 0,
        };
        e.evaluate(charstring)?;
        e.pen.error.map_or(Ok(e.pen.out), Err)
    }

    /// The charstrings of `seac`'s base and accent, found by their StandardEncoding codes.
    fn seac<'t>(&self, t: &'t [u8], base: i32, accent: i32) -> Res<[&'t [u8]; 2]> {
        let charset = self.charset(t)?.unwrap_or(Charset::IsoAdobe);
        let gid = |code: i32| -> Res<usize> {
            let sid = u8::try_from(code).ok().map(|c| STANDARD_ENCODING[c as usize] as u16);
            sid.and_then(|s| charset.glyph(t, s)).ok_or_else(|| damaged("`seac` names a code with no glyph"))
        };
        let accent = gid(accent)?;
        let base = gid(base)?;
        Ok([self.charstrings.get(t, base)?, self.charstrings.get(t, accent)?])
    }

    /// The charset, `None` for a CID-keyed font or one that names none.
    fn charset(&self, t: &[u8]) -> Res<Option<Charset>> {
        let mut at = None;
        let mut glyphs = None;
        for e in Dict::new(self.top_dicts.get(t, 0)?) {
            match e {
                Ok(Entry::Charset(o)) => at = Some(o),
                Ok(Entry::Charstrings(o)) => {
                    if o > t.len() {
                        return Err(damaged("its CharStrings are out of range"));
                    }
                    glyphs = Some(Index::read(t, o)?.count);
                }
                Ok(Entry::Ros) => return Ok(None),
                _ => {}
            }
        }
        let (Some(at), Some(_)) = (at, glyphs) else { return Ok(None) };
        Ok(Some(match at {
            0 => Charset::IsoAdobe,
            1 => Charset::Expert,
            2 => Charset::ExpertSubset,
            _ => {
                let d = t.get(at..).ok_or_else(|| damaged("its charset is out of range"))?;
                match d.first() {
                    Some(0) => Charset::Glyphs(at + 1),
                    Some(1) => Charset::Ranges(at + 1, 3),
                    Some(2) => Charset::Ranges(at + 1, 4),
                    _ => return Err(damaged("its charset is of an unknown format")),
                }
            }
        }))
    }
}

/// Glyph names (string ids) by glyph id.
enum Charset {
    IsoAdobe,
    Expert,
    ExpertSubset,
    /// One string id per glyph after .notdef, to the end of the table.
    Glyphs(usize),
    /// Ranges (first string id, then a count less one of 1 or 2 bytes), to the end of the table.
    Ranges(usize, usize),
}

impl Charset {
    /// The glyph with string id `sid`.
    fn glyph(&self, t: &[u8], sid: u16) -> Option<usize> {
        let u16_at = |i: usize| t.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
        match *self {
            Charset::IsoAdobe => (sid <= 228).then_some(sid as usize),
            Charset::Expert => EXPERT_CHARSET.iter().position(|&n| n == sid),
            Charset::ExpertSubset => EXPERT_SUBSET_CHARSET.iter().position(|&n| n == sid),
            Charset::Glyphs(at) => {
                if sid == 0 {
                    return Some(0);
                }
                let n = t.len().saturating_sub(at) / 2;
                (0..n).position(|i| u16_at(at + i * 2) == Some(sid)).map(|p| (p as u16).saturating_add(1) as usize)
            }
            Charset::Ranges(at, size) => {
                if sid == 0 {
                    return Some(0);
                }
                let sid = sid as u32;
                let mut gid = 1u32;
                let n = t.len().saturating_sub(at) / size;
                for i in 0..n {
                    let r = at + i * size;
                    let first = u16_at(r)? as u32;
                    let left = if size == 3 { t[r + 2] as u32 } else { u16_at(r + 2)? as u32 };
                    if first <= sid && sid <= first + left {
                        return Some(gid.wrapping_add(sid - first) as usize);
                    }
                    gid = gid.wrapping_add(left + 1);
                }
                None
            }
        }
    }
}

// Charstrings.

/// Builds the segments: FreeType's scaling steps, then its filter of empty contours and zero-length lines.
#[derive(Default)]
struct Pen {
    matrix: Option<[i32; 6]>,
    scale: Option<i32>,
    is_open: bool,
    start: Option<[i32; 2]>,
    pending: Option<Pending>,
    out: Vec<Segment>,
    error: Option<FontError>,
}

#[derive(Clone, Copy)]
enum Pending {
    Move([i32; 2]),
    Line([i32; 2]),
    Curve([i32; 6]),
}

fn pt(x: i32, y: i32) -> [f32; 2] {
    const S: f32 = 1.0 / 65536.0;
    [x as f32 * S, y as f32 * S]
}

impl Pen {
    fn tf(&self, x: i32, y: i32) -> [i32; 2] {
        let (bx, by) = (fmul(x, 0x400) >> 10, fmul(y, 0x400) >> 10);
        let (cx, cy) = match &self.matrix {
            Some(m) => (
                fmul(m[0], bx).wrapping_add(fmul(m[2], by)).wrapping_add(m[4]),
                fmul(m[1], bx).wrapping_add(fmul(m[3], by)).wrapping_add(m[5]),
            ),
            None => (bx, by),
        };
        match self.scale {
            Some(s) => [fmul(cx, s).wrapping_shl(10), fmul(cy, s).wrapping_shl(10)],
            None => [cx.wrapping_shl(16), cy.wrapping_shl(16)],
        }
    }

    fn emit(&mut self, s: Segment) {
        if self.out.len() >= MAX_SEGMENTS {
            self.error.get_or_insert_with(|| limit("more than 262 144 segments"));
            return;
        }
        self.out.push(s);
    }

    fn flush(&mut self, closing: bool) {
        match self.pending.take() {
            Some(Pending::Move(p)) if !closing => {
                self.is_open = true;
                self.emit(Segment::Move(pt(p[0], p[1])));
                self.start = Some(p);
            }
            Some(Pending::Line(p)) if !closing || self.start != Some(p) => self.emit(Segment::Line(pt(p[0], p[1]))),
            Some(Pending::Curve(c)) => self.emit(Segment::Cubic(pt(c[0], c[1]), pt(c[2], c[3]), pt(c[4], c[5]))),
            _ => {}
        }
    }

    fn move_to(&mut self, x: i32, y: i32) {
        self.pending = Some(Pending::Move(self.tf(x, y)));
    }

    fn line_to(&mut self, x: i32, y: i32) {
        let p = self.tf(x, y);
        let at = self.pending.map(|e| match e {
            Pending::Move(q) | Pending::Line(q) => q,
            Pending::Curve(c) => [c[4], c[5]],
        });
        if at == Some(p) {
            return;
        }
        self.flush(false);
        self.pending = Some(Pending::Line(p));
    }

    fn curve_to(&mut self, c: [i32; 6]) {
        let (a, b, p) = (self.tf(c[0], c[1]), self.tf(c[2], c[3]), self.tf(c[4], c[5]));
        self.flush(false);
        self.pending = Some(Pending::Curve([a[0], a[1], b[0], b[1], p[0], p[1]]));
    }

    fn close(&mut self) {
        self.flush(true);
        if self.is_open {
            self.emit(Segment::Close);
            self.is_open = false;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    HStem,
    VStem,
    VMoveTo,
    RLineTo,
    HLineTo,
    VLineTo,
    RrCurveTo,
    CallSubr,
    Return,
    Hsbw,
    EndChar,
    VsIndex,
    Blend,
    HStemHm,
    HintMask,
    CntrMask,
    RMoveTo,
    HMoveTo,
    VStemHm,
    RCurveLine,
    RLineCurve,
    VvCurveTo,
    HhCurveTo,
    CallGsubr,
    VhCurveTo,
    HvCurveTo,
    DotSection,
    VStem3,
    HStem3,
    Seac,
    Sbw,
    Div,
    CallOtherSubr,
    Pop,
    SetCurrentPoint,
    HFlex,
    Flex,
    HFlex1,
    Flex1,
}

impl Op {
    /// The operator starting with `b0` (`None` for an unknown one, which clears the stack).
    fn read(c: &mut Cursor<'_>, b0: u8) -> Option<Op> {
        use Op::*;
        if b0 == 12 {
            return Some(match c.u8()? {
                0 => DotSection,
                1 => VStem3,
                2 => HStem3,
                6 => Seac,
                7 => Sbw,
                12 => Div,
                16 => CallOtherSubr,
                17 => Pop,
                33 => SetCurrentPoint,
                34 => HFlex,
                35 => Flex,
                36 => HFlex1,
                37 => Flex1,
                _ => return None,
            });
        }
        Some(match b0 {
            1 => HStem,
            3 => VStem,
            4 => VMoveTo,
            5 => RLineTo,
            6 => HLineTo,
            7 => VLineTo,
            8 => RrCurveTo,
            10 => CallSubr,
            11 => Return,
            13 => Hsbw,
            14 => EndChar,
            15 => VsIndex,
            16 => Blend,
            18 => HStemHm,
            19 => HintMask,
            20 => CntrMask,
            21 => RMoveTo,
            22 => HMoveTo,
            23 => VStemHm,
            24 => RCurveLine,
            25 => RLineCurve,
            26 => VvCurveTo,
            27 => HhCurveTo,
            29 => CallGsubr,
            30 => VhCurveTo,
            31 => HvCurveTo,
            _ => return None,
        })
    }
}

/// How a curve's next point is found from the operands.
#[derive(Clone, Copy)]
enum P {
    DxDy,
    XDy,
    DxY,
    DxInitialY,
    DLarger,
    DxMaybeDy(bool),
    MaybeDxDy(bool),
}

struct Eval<'a> {
    t: &'a [u8],
    cff: &'a Cff,
    subrs: Index,
    pen: Pen,
    stack: Stack,
    /// The next operand a curve operator reads.
    ix: usize,
    is_open: bool,
    flexing: bool,
    seen_width: bool,
    stems: usize,
    x: i32,
    y: i32,
    in_seac: bool,
    ops: u32,
}

impl Eval<'_> {
    fn evaluate(&mut self, cs: &[u8]) -> Res<()> {
        let ended = self.run(cs, 0)?;
        if !ended {
            // FreeType acts as if a charstring without `endchar` ended with one.
            self.op(Op::EndChar, &mut Cursor::new(&[]), 0)?;
        }
        if self.is_open {
            self.pen.close();
        }
        self.pen.close();
        Ok(())
    }

    fn reset(&mut self) {
        self.stack.top = 0;
        self.ix = 0;
    }

    /// Runs a charstring; whether it had an `endchar` (in itself, not in a subroutine).
    fn run(&mut self, cs: &[u8], depth: u32) -> Res<bool> {
        if depth > MAX_NESTING {
            return Err(limit("subroutines or `seac` components nested more than 10 deep"));
        }
        let mut c = Cursor::new(cs);
        let mut ended = false;
        while c.remaining() != 0 {
            self.ops += 1;
            if self.ops > MAX_OPS {
                return Err(limit("more than 1 048 576 charstring operators and operands"));
            }
            let b0 = c.u8().ok_or_else(cut)?;
            match b0 {
                28 | 32..=254 => {
                    let v = int(&mut c, b0)?;
                    self.stack.push(v, false)?;
                }
                255 => {
                    let v = c.i32().ok_or_else(cut)?;
                    self.stack.push(v, true)?;
                }
                _ => match Op::read(&mut c, b0) {
                    Some(op) => {
                        ended |= op == Op::EndChar;
                        if !self.op(op, &mut c, depth)? {
                            break;
                        }
                    }
                    None => self.reset(),
                },
            }
        }
        Ok(ended)
    }

    fn open(&mut self) {
        if !self.is_open {
            self.pen.move_to(0, 0);
            self.is_open = true;
        }
    }

    fn line(&mut self) {
        self.open();
        self.pen.line_to(self.x, self.y);
    }

    fn move_here(&mut self) {
        if !self.is_open {
            self.is_open = true;
        } else {
            self.pen.close();
        }
        self.pen.move_to(self.x, self.y);
    }

    /// Reads a width (ignored: advances come from `hmtx`).
    fn width(&mut self) {
        self.seen_width = true;
    }

    fn curves<const N: usize>(&mut self, modes: [P; N]) {
        let (x0, y0) = (self.x, self.y);
        let mut pts = [[0i32; 2]; 2];
        let mut count = 0;
        self.open();
        for mode in modes {
            let s = &self.stack;
            let i = self.ix;
            let used = match mode {
                P::DxDy => {
                    self.x = self.x.wrapping_add(s.get_fixed(i));
                    self.y = self.y.wrapping_add(s.get_fixed(i + 1));
                    2
                }
                P::XDy => {
                    self.y = self.y.wrapping_add(s.get_fixed(i));
                    1
                }
                P::DxY => {
                    self.x = self.x.wrapping_add(s.get_fixed(i));
                    1
                }
                P::DxInitialY => {
                    self.x = self.x.wrapping_add(s.get_fixed(i));
                    self.y = y0;
                    1
                }
                P::DLarger => {
                    let d = s.get_fixed(i);
                    if self.x.wrapping_sub(x0).wrapping_abs() > self.y.wrapping_sub(y0).wrapping_abs() {
                        self.x = self.x.wrapping_add(d);
                        self.y = y0;
                    } else {
                        self.y = self.y.wrapping_add(d);
                        self.x = x0;
                    }
                    1
                }
                P::DxMaybeDy(dy) => {
                    self.x = self.x.wrapping_add(s.get_fixed(i));
                    if dy {
                        self.y = self.y.wrapping_add(s.get_fixed(i + 1));
                        2
                    } else {
                        1
                    }
                }
                P::MaybeDxDy(dx) => {
                    self.y = self.y.wrapping_add(s.get_fixed(i));
                    if dx {
                        self.x = self.x.wrapping_add(s.get_fixed(i + 1));
                        2
                    } else {
                        1
                    }
                }
            };
            self.ix += used;
            if count == 2 {
                self.pen.curve_to([pts[0][0], pts[0][1], pts[1][0], pts[1][1], self.x, self.y]);
                count = 0;
            } else {
                pts[count] = [self.x, self.y];
                count += 1;
            }
        }
    }

    fn remaining(&self) -> usize {
        self.stack.top.saturating_sub(self.ix)
    }

    /// Stem hints: only counted (for the hint mask's length).
    fn stem_hints(&mut self) {
        let len = if self.stack.top & 1 != 0 && !self.seen_width {
            self.width();
            self.stack.top - 1
        } else {
            self.stack.top
        };
        self.seen_width = true;
        self.stems += len / 2;
    }

    /// Runs one operator; `false` when the charstring (or subroutine) ends here.
    fn op(&mut self, op: Op, c: &mut Cursor<'_>, depth: u32) -> Res<bool> {
        use P::*;
        match op {
            Op::Flex => {
                self.curves([DxDy; 6]);
                self.reset();
            }
            Op::HFlex => {
                self.curves([DxY, DxDy, DxY, DxY, DxInitialY, DxY]);
                self.reset();
            }
            Op::HFlex1 => {
                self.curves([DxDy, DxDy, DxY, DxY, DxDy, DxInitialY]);
                self.reset();
            }
            Op::Flex1 => {
                self.curves([DxDy, DxDy, DxDy, DxDy, DxDy, DLarger]);
                self.reset();
            }
            Op::VsIndex | Op::Blend => return Err(damaged("a CFF charstring uses variation operators")),
            Op::Return => return Ok(false),
            Op::EndChar => {
                let len = self.stack.top;
                if (len == 1 || len == 5) && !self.seen_width {
                    self.width();
                }
                self.seen_width = true;
                if len > 1 {
                    self.seac(false, depth)?;
                }
                return Ok(false);
            }
            Op::HStem | Op::VStem | Op::HStemHm | Op::VStemHm => {
                self.stem_hints();
                self.reset();
            }
            Op::HintMask | Op::CntrMask => {
                self.stem_hints();
                let n = self.stems.div_ceil(8);
                c.bytes(n).ok_or_else(cut)?;
                self.reset();
            }
            Op::RMoveTo => {
                if self.stack.top > 2 && !self.seen_width {
                    self.width();
                }
                self.seen_width = true;
                if !self.flexing {
                    let dy = self.stack.pop_fixed();
                    let dx = self.stack.pop_fixed();
                    self.x = self.x.wrapping_add(dx);
                    self.y = self.y.wrapping_add(dy);
                    self.move_here();
                    self.reset();
                }
            }
            Op::HMoveTo | Op::VMoveTo => {
                if self.stack.top > 1 && !self.seen_width {
                    self.width();
                }
                self.seen_width = true;
                if self.flexing {
                    self.stack.push(0, false)?;
                    if op == Op::VMoveTo {
                        self.stack.exch()?;
                    }
                } else {
                    let d = self.stack.pop_fixed();
                    if op == Op::HMoveTo {
                        self.x = self.x.wrapping_add(d);
                    } else {
                        self.y = self.y.wrapping_add(d);
                    }
                    self.move_here();
                    self.reset();
                }
            }
            Op::RLineTo => {
                let mut i = 0;
                while i < self.stack.top {
                    let [dx, dy] = self.stack.array::<2>(i);
                    self.x = self.x.wrapping_add(dx);
                    self.y = self.y.wrapping_add(dy);
                    self.line();
                    i += 2;
                }
                self.reset();
            }
            Op::HLineTo | Op::VLineTo => {
                let mut is_x = op == Op::HLineTo;
                for i in 0..self.stack.top {
                    let d = self.stack.get_fixed(i);
                    if is_x {
                        self.x = self.x.wrapping_add(d);
                    } else {
                        self.y = self.y.wrapping_add(d);
                    }
                    is_x = !is_x;
                    self.line();
                }
                self.reset();
            }
            Op::HhCurveTo | Op::VvCurveTo => {
                let count1 = self.stack.top;
                let count = count1 & !2;
                self.ix = count1 - count;
                while self.ix < count {
                    if (count - self.ix) & 1 != 0 {
                        let d = self.stack.get_fixed(self.ix);
                        if op == Op::HhCurveTo {
                            self.y = self.y.wrapping_add(d);
                        } else {
                            self.x = self.x.wrapping_add(d);
                        }
                        self.ix += 1;
                    }
                    if op == Op::HhCurveTo {
                        self.curves([DxY, DxDy, DxY]);
                    } else {
                        self.curves([XDy, DxDy, XDy]);
                    }
                }
                self.reset();
            }
            Op::HvCurveTo | Op::VhCurveTo => {
                let count1 = self.stack.top;
                let count = count1 & !2;
                let mut horizontal = op == Op::HvCurveTo;
                self.ix = count1 - count;
                while self.ix < count {
                    let last = count - self.ix == 5;
                    if horizontal {
                        self.curves([DxY, DxDy, MaybeDxDy(last)]);
                    } else {
                        self.curves([XDy, DxDy, DxMaybeDy(last)]);
                    }
                    horizontal = !horizontal;
                }
                self.reset();
            }
            Op::RrCurveTo | Op::RCurveLine => {
                while self.remaining() >= 6 {
                    self.curves([DxDy; 3]);
                }
                if op == Op::RCurveLine {
                    let [dx, dy] = self.stack.array::<2>(self.ix);
                    self.x = self.x.wrapping_add(dx);
                    self.y = self.y.wrapping_add(dy);
                    self.line();
                }
                self.reset();
            }
            Op::RLineCurve => {
                while self.remaining() > 6 {
                    let [dx, dy] = self.stack.array::<2>(self.ix);
                    self.x = self.x.wrapping_add(dx);
                    self.y = self.y.wrapping_add(dy);
                    self.line();
                    self.ix += 2;
                }
                while self.remaining() >= 6 {
                    self.curves([DxDy; 3]);
                }
                self.reset();
            }
            Op::CallSubr | Op::CallGsubr => {
                let n = self.stack.pop_int()?;
                let ix = if op == Op::CallSubr { self.subrs } else { self.cff.gsubrs };
                let t = self.t;
                let sub = ix.get(t, n.wrapping_add(ix.bias()) as usize)?;
                self.run(sub, depth + 1)?;
            }
            Op::Seac => self.seac(true, depth)?,
            Op::HStem3 | Op::VStem3 => self.reset(),
            Op::Div => {
                let b = self.stack.pop();
                let a = self.stack.pop();
                let (a, b) = (self.stack.get_fixed(a), self.stack.get_fixed(b));
                self.stack.push(fdiv(a, b), true)?;
            }
            Op::CallOtherSubr => {
                let subr = self.stack.pop_int()?;
                let args = self.stack.pop_int()? as usize;
                match (subr, args) {
                    (0, 3) => {
                        self.flexing = false;
                        self.open();
                        self.end_flex()?;
                    }
                    (1, 0) => self.flexing = true,
                    (12 | 13, _) => self.reset(),
                    _ => self.stack.drop(args),
                }
            }
            Op::Hsbw | Op::Sbw | Op::DotSection | Op::Pop | Op::SetCurrentPoint => {}
        }
        Ok(true)
    }

    /// `seac` (explicit) or `endchar` with four or five operands (implicit): an accent on a base glyph.
    fn seac(&mut self, explicit: bool, depth: u32) -> Res<()> {
        if self.in_seac {
            return Err(limit("`seac` within `seac`"));
        }
        self.in_seac = true;
        let accent = self.stack.pop_int()?;
        let base = self.stack.pop_int()?;
        let (t, cff) = (self.t, self.cff);
        let [base_cs, accent_cs] = cff.seac(t, base, accent)?;
        let dy = self.stack.pop_fixed();
        let dx = self.stack.pop_fixed();
        if self.stack.top != 0 && !self.seen_width {
            self.stack.pop_fixed();
            self.seen_width = true;
        }
        let seen = self.seen_width;
        let (bx, by) = if explicit { (0, 0) } else { (self.x, self.y) };
        let mut parts = [(base_cs, bx, by), (accent_cs, dx, dy)];
        if !explicit {
            parts.swap(0, 1);
        }
        for (cs, x, y) in parts {
            self.reset();
            self.seen_width = false;
            self.stems = 0;
            self.x = x;
            self.y = y;
            self.run(cs, depth + 1)?;
        }
        self.seen_width = seen;
        self.in_seac = false;
        Ok(())
    }

    /// The end of a Type 1 style flex (`callothersubr` 0): two curves from the points stacked.
    fn end_flex(&mut self) -> Res<()> {
        let s = &mut self.stack;
        let mut v = [0i32; 17];
        for slot in v.iter_mut().rev() {
            *slot = s.pop_fixed();
        }
        let [rpx, rpy, c1x, c1y, c2x, c2y, p2x, p2y, c3x, c3y, c4x, c4y, p3x, p3y, _height, fx, fy] = v;
        self.reset();
        for x in [c1x.wrapping_add(rpx), c1y.wrapping_add(rpy), c2x, c2y, p2x, p2y] {
            self.stack.push(x, true)?;
        }
        self.curves([P::DxDy; 3]);
        self.reset();
        for x in [c3x, c3y, c4x, c4y, p3x, p3y] {
            self.stack.push(x, true)?;
        }
        self.curves([P::DxDy; 3]);
        self.reset();
        self.stack.push(fx, true)?;
        self.stack.push(fy, true)?;
        Ok(())
    }
}

/// The string id of each StandardEncoding code (0 for none).
const STANDARD_ENCODING: [u8; 256] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6,
    7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35,
    36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64,
    65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93,
    94, 95, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 96,
    97, 98, 99, 100, 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 0, 111, 112, 113, 114, 0, 115, 116, 117, 118,
    119, 120, 121, 122, 0, 123, 0, 124, 125, 126, 127, 128, 129, 130, 131, 0, 132, 133, 0, 134, 135, 136, 137, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 138, 0, 139, 0, 0, 0, 0, 140, 141, 142, 143, 0, 0, 0, 0, 0, 144, 0, 0, 0,
    145, 0, 0, 146, 147, 148, 149, 0, 0, 0, 0,
];
/// The Expert charset's string ids, by glyph id.
const EXPERT_CHARSET: [u16; 166] = [
    0, 1, 229, 230, 231, 232, 233, 234, 235, 236, 237, 238, 13, 14, 15, 99, 239, 240, 241, 242, 243, 244, 245, 246,
    247, 248, 27, 28, 249, 250, 251, 252, 253, 254, 255, 256, 257, 258, 259, 260, 261, 262, 263, 264, 265, 266, 109,
    110, 267, 268, 269, 270, 271, 272, 273, 274, 275, 276, 277, 278, 279, 280, 281, 282, 283, 284, 285, 286, 287, 288,
    289, 290, 291, 292, 293, 294, 295, 296, 297, 298, 299, 300, 301, 302, 303, 304, 305, 306, 307, 308, 309, 310, 311,
    312, 313, 314, 315, 316, 317, 318, 158, 155, 163, 319, 320, 321, 322, 323, 324, 325, 326, 150, 164, 169, 327, 328,
    329, 330, 331, 332, 333, 334, 335, 336, 337, 338, 339, 340, 341, 342, 343, 344, 345, 346, 347, 348, 349, 350, 351,
    352, 353, 354, 355, 356, 357, 358, 359, 360, 361, 362, 363, 364, 365, 366, 367, 368, 369, 370, 371, 372, 373, 374,
    375, 376, 377, 378,
];
/// The Expert Subset charset's string ids, by glyph id.
const EXPERT_SUBSET_CHARSET: [u16; 87] = [
    0, 1, 231, 232, 235, 236, 237, 238, 13, 14, 15, 99, 239, 240, 241, 242, 243, 244, 245, 246, 247, 248, 27, 28, 249,
    250, 251, 253, 254, 255, 256, 257, 258, 259, 260, 261, 262, 263, 264, 265, 266, 109, 110, 267, 268, 269, 270, 272,
    300, 301, 302, 305, 314, 315, 158, 155, 163, 320, 321, 322, 323, 324, 325, 326, 150, 164, 169, 327, 328, 329, 330,
    331, 332, 333, 334, 335, 336, 337, 338, 339, 340, 341, 342, 343, 344, 345, 346,
];
