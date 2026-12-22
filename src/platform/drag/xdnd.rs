//! The source's side of XDND (freedesktop.org's drag and drop protocol for X11, versions 3 to 5), apart from the X
//! server: what to tell which window as the pointer moves, and what the answers mean. Built on every system, for the
//! tests and the fuzzer.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

/// The version spoken; a target speaks its own when that is lower, and one below 3 is left alone.
pub const VERSION: u8 = 5;
pub const OLDEST: u8 = 3;

/// A window that takes drops: itself, the version it speaks, and the window its messages go to (its proxy, or
/// itself).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub window: u32,
    pub version: u8,
    pub send_to: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Enter,
    Position,
    Leave,
    Drop,
}

/// A client message to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    pub target: Target,
    pub kind: Kind,
    pub data: [u32; 5],
}

struct Over {
    target: Target,
    /// A position was sent and not answered yet; the newest place since.
    waiting: bool,
    next: Option<[u32; 2]>,
    accepts: bool,
}

/// A drag under way.
pub struct Source {
    own: u32,
    kind: u32,
    copy: u32,
    over: Option<Over>,
    /// The button was released at this time; the drop was sent.
    released: Option<u32>,
    dropped: bool,
    done: Option<bool>,
}

impl Source {
    /// `own` is the source's window, `kind` the atom of the type offered and `copy` the copy action's.
    pub fn new(own: u32, kind: u32, copy: u32) -> Source {
        Source { own, kind, copy, over: None, released: None, dropped: false, done: None }
    }

    /// How it ended: whether the files were taken.
    pub fn done(&self) -> Option<bool> {
        self.done
    }

    /// Whether a drop now would be taken.
    pub fn accepts(&self) -> bool {
        self.over.as_ref().is_some_and(|o| o.accepts)
    }

    /// Whether the drop was sent and not answered yet.
    pub fn dropped(&self) -> bool {
        self.dropped && self.done.is_none()
    }

    /// Whether the button is up.
    pub fn released(&self) -> bool {
        self.released.is_some()
    }

    fn position(&self, target: Target, at: [u32; 2]) -> Message {
        Message { target, kind: Kind::Position, data: [self.own, 0, at[0], at[1], self.copy] }
    }

    fn leave(&self, target: Target) -> Message {
        Message { target, kind: Kind::Leave, data: [self.own, 0, 0, 0, 0] }
    }

    /// The pointer is at (x, y) on the root window at `time`, over `target`.
    pub fn moved(&mut self, target: Option<Target>, x: i16, y: i16, time: u32) -> Vec<Message> {
        if self.released.is_some() || self.done.is_some() {
            return Vec::new();
        }
        let target = target.filter(|t| t.version >= OLDEST);
        let mut out = Vec::new();
        if self.over.as_ref().map(|o| o.target) != target {
            if let Some(o) = self.over.take() {
                out.push(self.leave(o.target));
            }
            if let Some(t) = target {
                let version = u32::from(t.version.min(VERSION)) << 24;
                out.push(Message { target: t, kind: Kind::Enter, data: [self.own, version, self.kind, 0, 0] });
                self.over = Some(Over { target: t, waiting: false, next: None, accepts: false });
            }
        }
        let at = [u32::from(x as u16) << 16 | u32::from(y as u16), time];
        if let Some(o) = &mut self.over {
            if o.waiting {
                o.next = Some(at);
            } else {
                o.waiting = true;
                let t = o.target;
                out.push(self.position(t, at));
            }
        }
        out
    }

    /// An `XdndStatus`: whether the target takes the drop where the pointer was.
    pub fn status(&mut self, data: [u32; 5]) -> Vec<Message> {
        if self.dropped || self.done.is_some() {
            return Vec::new();
        }
        let Some(o) = self.over.as_mut().filter(|o| o.target.window == data[0]) else { return Vec::new() };
        o.waiting = false;
        o.accepts = data[1] & 1 != 0;
        let (t, next) = (o.target, o.next.take());
        if let Some(at) = next {
            if let Some(o) = &mut self.over {
                o.waiting = true;
            }
            return vec![self.position(t, at)];
        }
        match self.released {
            Some(time) => self.drop_now(time),
            None => Vec::new(),
        }
    }

    /// The button was released: the drop, once the target has answered for the last place.
    pub fn release(&mut self, time: u32) -> Vec<Message> {
        if self.released.is_some() || self.done.is_some() {
            return Vec::new();
        }
        self.released = Some(time);
        match &self.over {
            None => {
                self.done = Some(false);
                Vec::new()
            }
            Some(o) if o.waiting => Vec::new(),
            Some(_) => self.drop_now(time),
        }
    }

    fn drop_now(&mut self, time: u32) -> Vec<Message> {
        let Some(o) = &self.over else { return Vec::new() };
        let t = o.target;
        if !o.accepts {
            return self.give_up();
        }
        self.dropped = true;
        vec![Message { target: t, kind: Kind::Drop, data: [self.own, 0, time, 0, 0] }]
    }

    /// An `XdndFinished`: whether the target took the files (before version 5 it does not say: it did).
    pub fn finished(&mut self, data: [u32; 5]) {
        if let Some(o) = self.over.as_ref().filter(|o| self.dropped && o.target.window == data[0]) {
            self.done.get_or_insert(o.target.version < 5 || data[1] & 1 != 0);
        }
    }

    /// Ends the drag without a drop (Escape, or a target that does not answer).
    pub fn give_up(&mut self) -> Vec<Message> {
        if self.done.is_some() {
            return Vec::new();
        }
        self.done = Some(false);
        match self.over.take() {
            Some(o) if !self.dropped => vec![self.leave(o.target)],
            _ => Vec::new(),
        }
    }

    /// The target never said it finished: `taken` says whether it asked for the files.
    pub fn silent(&mut self, taken: bool) {
        self.done.get_or_insert(taken);
    }
}

/// `text/uri-list` (RFC 2483) of absolute paths given as bytes: `file://` URIs, every byte but the unreserved ones
/// and `/` percent-encoded.
pub fn uri_list<'a>(paths: impl IntoIterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut out = Vec::new();
    for p in paths {
        out.extend(b"file://");
        for &c in p {
            if c.is_ascii_alphanumeric() || matches!(c, b'/' | b'-' | b'_' | b'.' | b'~') {
                out.push(c);
            } else {
                out.extend(format!("%{c:02X}").bytes());
            }
        }
        out.extend(b"\r\n");
    }
    out
}

/// Drives a [`Source`] and [`uri_list`] with any bytes, checking what must always hold: a window left or dropped on
/// was entered first, one drop at most, no position sent before the last is answered, and the paths come back.
#[doc(hidden)]
pub fn check(input: &[u8]) {
    let mut s = Source::new(1, 2, 3);
    let t = |b: u8| {
        let w = u32::from(b % 4) * 16;
        (w != 0).then_some(Target { window: w, version: b >> 4, send_to: w + 1 })
    };
    let mut inside: Option<Target> = None;
    let (mut unanswered, mut drops) = (false, 0);
    for c in input.as_chunks::<4>().0 {
        let data = [u32::from(c[1] % 4) * 16, u32::from(c[2]), 0, 0, 0];
        let was_done = s.done().is_some();
        let msgs = match c[0] % 8 {
            0..=3 => s.moved(t(c[1]), i16::from(c[2]) * 100, -i16::from(c[3]), 7),
            4 => {
                if inside.is_some_and(|t| t.window == data[0]) && drops == 0 {
                    unanswered = false;
                }
                s.status(data)
            }
            5 => s.release(9),
            6 => {
                s.finished(data);
                Vec::new()
            }
            _ if c[1] == 0 => s.give_up(),
            _ => Vec::new(),
        };
        assert!(!was_done || msgs.is_empty(), "nothing is sent after the end");
        for m in msgs {
            assert_eq!(m.data[0], 1);
            match m.kind {
                Kind::Enter => {
                    assert!(inside.is_none() && m.target.version >= OLDEST);
                    assert!(m.data[1] >> 24 <= u32::from(VERSION));
                    (inside, unanswered) = (Some(m.target), false);
                }
                Kind::Position => {
                    assert!(inside == Some(m.target) && !unanswered, "one position at a time");
                    unanswered = true;
                }
                Kind::Leave => assert_eq!(inside.take(), Some(m.target)),
                Kind::Drop => {
                    assert!(inside == Some(m.target) && !unanswered && s.released());
                    drops += 1;
                }
            }
        }
        assert!(drops <= 1);
    }
    let paths: Vec<&[u8]> = input.split(|&b| b == 0).collect();
    let list = uri_list(paths.iter().copied());
    assert!(list.is_ascii());
    let back: Vec<Vec<u8>> = list
        .split(|&b| b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| {
            let l = l.strip_prefix(b"file://").and_then(|l| l.strip_suffix(b"\r")).expect("a file URI and CR LF");
            let (mut p, mut i) = (Vec::new(), 0);
            while i < l.len() {
                if l[i] == b'%' {
                    let h = std::str::from_utf8(&l[i + 1..i + 3]).unwrap();
                    p.push(u8::from_str_radix(h, 16).unwrap());
                    i += 3;
                } else {
                    p.push(l[i]);
                    i += 1;
                }
            }
            p
        })
        .collect();
    assert_eq!(back, paths);
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Target = Target { window: 100, version: 5, send_to: 100 };
    const B: Target = Target { window: 200, version: 4, send_to: 201 };

    fn kinds(m: &[Message]) -> Vec<(u32, Kind)> {
        m.iter().map(|m| (m.target.window, m.kind)).collect()
    }

    #[test]
    fn a_drag_over_two_windows_and_a_drop() {
        let mut s = Source::new(1, 2, 3);
        assert!(s.moved(None, 0, 0, 1).is_empty());
        let m = s.moved(Some(A), 10, -5, 2);
        assert_eq!(kinds(&m), [(100, Kind::Enter), (100, Kind::Position)]);
        assert_eq!(m[0].data, [1, 5 << 24, 2, 0, 0]);
        assert_eq!(m[1].data, [1, 0, 10 << 16 | 0xfffb, 2, 3]);
        // no second position before the answer; then the newest place only
        assert!(s.moved(Some(A), 11, 0, 3).is_empty() && s.moved(Some(A), 12, 0, 4).is_empty());
        assert!(s.status([200, 1, 0, 0, 0]).is_empty(), "another window's answer");
        let m = s.status([100, 1, 0, 0, 0]);
        assert_eq!(m[0].data[2..4], [12 << 16, 4]);
        assert!(s.accepts());
        let m = s.moved(Some(B), 0, 0, 5);
        assert_eq!(kinds(&m), [(100, Kind::Leave), (200, Kind::Enter), (200, Kind::Position)]);
        assert_eq!((m[1].data[1], m[1].target.send_to), (4 << 24, 201));
        // released before the answer: dropped when it comes
        assert!(s.release(6).is_empty());
        assert_eq!(kinds(&s.status([200, 1, 0, 0, 0])), [(200, Kind::Drop)]);
        assert!(s.dropped() && s.done().is_none());
        s.finished([200, 0, 0, 0, 0]);
        assert_eq!(s.done(), Some(true), "version 4 does not say");
    }

    #[test]
    fn drops_that_are_not_taken() {
        let mut s = Source::new(1, 2, 3);
        s.moved(Some(A), 0, 0, 1);
        s.status([100, 0, 0, 0, 0]);
        assert_eq!(kinds(&s.release(2)), [(100, Kind::Leave)]);
        assert_eq!(s.done(), Some(false));
        let mut s = Source::new(1, 2, 3);
        s.moved(Some(A), 0, 0, 1);
        assert_eq!(kinds(&s.give_up()), [(100, Kind::Leave)]);
        let mut s = Source::new(1, 2, 3);
        assert!(s.moved(Some(Target { version: 2, ..A }), 0, 0, 1).is_empty(), "too old");
        assert!(s.release(2).is_empty() && s.done() == Some(false));
        let mut s = Source::new(1, 2, 3);
        s.moved(Some(A), 0, 0, 1);
        s.status([100, 1, 0, 0, 0]);
        s.release(2);
        s.finished([100, 0, 0, 0, 0]);
        assert_eq!(s.done(), Some(false), "version 5 says it was not");
    }

    #[test]
    fn uris() {
        let l = uri_list([b"/a b/\xc3\xa9%.png".as_slice(), b"/c"]);
        assert_eq!(l, b"file:///a%20b/%C3%A9%25.png\r\nfile:///c\r\n");
    }

    #[test]
    fn any_bytes_keep_the_rules() {
        let mut rng = 7u32;
        for n in 0..3000 {
            let b: Vec<u8> = (0..n % 200)
                .map(|_| {
                    rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (rng >> 24) as u8
                })
                .collect();
            check(&b);
        }
    }
}
