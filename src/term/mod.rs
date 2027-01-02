//! Programs that run in a terminal (0.41).
//!
//! [`Terminal::open`] sets the terminal up for a program that draws on it: keys arrive as they are pressed and are not
//! shown, and the program has a screen of its own, over what was there. However the program ends, the terminal is put
//! back as it was found: when the [`Terminal`] is dropped, and also at [`std::process::exit`], a panic (whose message is
//! then readable), Ctrl+C, a request to end (SIGTERM, SIGHUP), and a crash. Only `kill -9` leaves it no chance.
//!
//! Ctrl+Z works as in any other program: the shell comes back, and `fg` continues the program, which hears
//! [`RawEvent::Resumed`] and draws its screen again.
//!
//! ```no_run
//! use brightkiln::term::{RawEvent, Terminal, TerminalOptions};
//! use std::io::Write;
//! use std::time::Duration;
//!
//! let mut t = Terminal::open(&TerminalOptions::default())?;
//! loop {
//!     let size = t.size();
//!     // to the top left (1, 1), then the text
//!     write!(t, "\x1b[H{} columns, {} rows. Press q to quit.", size.columns, size.rows)?;
//!     match t.wait_raw(Duration::MAX)? {
//!         Some(RawEvent::Input(bytes)) if bytes.contains(&b'q') => break,
//!         Some(RawEvent::Ended) => break,
//!         _ => {} // a new size, or back from Ctrl+Z: draw again
//!     }
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! The terminal is found also when standard input or output is a file or a pipe, so a program can read its data from one
//! and still be driven by keys. macOS and Linux for now; elsewhere opening one is an error of kind
//! [`Unsupported`](crate::ErrorKind::Unsupported), as it is for a program that has no terminal.

use crate::platform::terminal::{self, Session, Setup, Word};
use crate::platform::PlatformError;
use std::process::{Command, ExitStatus};
use std::time::Duration;

crate::error::area_error!(
    /// What went wrong in a [`term`](crate::term) call: a [`kind`](crate::ErrorKind) and a message. Having no terminal,
    /// or one that cannot do what is needed, is [`Unsupported`](crate::ErrorKind::Unsupported); a terminal that fails or
    /// is gone is [`Io`](crate::ErrorKind::Io).
    TermError
);

impl From<PlatformError> for TermError {
    fn from(e: PlatformError) -> TermError {
        TermError::new(e.kind, e.message)
    }
}

/// How large a terminal is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TermSize {
    /// Cells across.
    pub columns: u32,
    /// Cells down.
    pub rows: u32,
    /// Its width and height in pixels, where the terminal says it.
    pub pixels: Option<[u32; 2]>,
}

impl TermSize {
    fn new(n: [u32; 4]) -> TermSize {
        TermSize { columns: n[0], rows: n[1], pixels: (n[2] > 0 && n[3] > 0).then_some([n[2], n[3]]) }
    }
}

/// The size of the terminal the program runs in, without opening it; `None` when there is none. What a program that
/// only prints needs, to know how wide its lines may be.
///
/// ```
/// let width = brightkiln::term::size().map_or(80, |s| s.columns);
/// println!("{}", "-".repeat(width as usize));
/// ```
pub fn size() -> Option<TermSize> {
    terminal::size().map(TermSize::new)
}

/// How [`Terminal::open`] sets the terminal up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalOptions {
    /// The program draws on a screen of its own, and what was there comes back at the end (default true). Without it,
    /// what the program shows stays in the terminal's history.
    pub own_screen: bool,
    /// The cursor is hidden until the program shows it (default true).
    pub hide_cursor: bool,
    /// Ctrl+C ends the program, Ctrl+\ too, and Ctrl+Z stops it, as the shell's users expect, also while it is busy
    /// (default true). Without it they arrive as the bytes 3, 28 and 26, and the program has to have another way out.
    pub signal_keys: bool,
}

impl Default for TerminalOptions {
    fn default() -> TerminalOptions {
        TerminalOptions { own_screen: true, hide_cursor: true, signal_keys: true }
    }
}

/// What [`Terminal::wait_raw`] tells.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RawEvent {
    /// Bytes from the terminal, as it sent them: keys typed, text pasted. One key can be several bytes, and may come in
    /// two parts.
    Input(Vec<u8>),
    /// The terminal has a new size.
    Resized(TermSize),
    /// The screen was someone else's for a while (after Ctrl+Z and `fg`, [`Terminal::outside`], or a panic that was
    /// caught) and is empty: draw all of it again.
    Resumed,
    /// The terminal is gone: its window was closed. Nothing more will come.
    Ended,
}

/// The terminal the program runs in, set up for it (see the [module](self)). Dropping it puts the terminal back.
///
/// A program has one at a time.
pub struct Terminal {
    session: Session,
}

/// Ends any sequence that was cut off halfway, and sets text back to plain.
const PLAIN: &str = "\x1b\\\x1b[m";

fn setup(o: &TerminalOptions) -> Setup {
    let (mut enter, mut leave) = (String::new(), String::from(PLAIN));
    if o.own_screen {
        enter += "\x1b[?1049h\x1b[2J\x1b[H";
    }
    if o.hide_cursor {
        enter += "\x1b[?25l";
    }
    leave += "\x1b[?25h"; // (the program may have hidden it itself)
    if o.own_screen {
        leave += "\x1b[?1049l";
    }
    Setup { signal_keys: o.signal_keys, enter: enter.into_bytes(), leave: leave.into_bytes() }
}

impl Terminal {
    /// Sets the terminal up. An error of kind [`Unsupported`](crate::ErrorKind::Unsupported) when the program does not
    /// run in one, or in one that understands no control sequences (`TERM` is `dumb` or not set), and
    /// [`Invalid`](crate::ErrorKind::Invalid) while another [`Terminal`] is open.
    ///
    /// A program started in the background waits here until it is brought to the front.
    pub fn open(options: &TerminalOptions) -> Result<Terminal, TermError> {
        if cfg!(unix) && std::env::var_os("TERM").is_none_or(|t| t.is_empty() || t == "dumb") {
            let why = "this terminal understands no control sequences (TERM is \"dumb\" or not set)";
            return Err(TermError::new(crate::ErrorKind::Unsupported, why));
        }
        Ok(Terminal { session: Session::open(setup(options))? })
    }

    /// The terminal's size now. One that does not know it counts as 80 by 24, or as `COLUMNS` and `LINES` say.
    pub fn size(&self) -> TermSize {
        TermSize::new(self.session.size())
    }

    /// Sends bytes to the terminal: text in UTF-8 and control sequences. `\n` only moves down; a new line is `\r\n`.
    ///
    /// Each call reaches the terminal at once, so put a whole picture of the screen in one: it does not flicker then.
    /// (`write!` works too, and sends each of its parts.)
    pub fn send(&mut self, bytes: &[u8]) -> Result<(), TermError> {
        Ok(self.session.write(bytes)?)
    }

    /// Waits until something happens, at most `most` ([`Duration::MAX`]: however long it takes; zero: only looks).
    /// `None` when nothing did.
    pub fn wait_raw(&mut self, most: Duration) -> Result<Option<RawEvent>, TermError> {
        Ok(match self.session.wait(most)? {
            Word::Bytes(b) => Some(RawEvent::Input(b)),
            Word::Resized(n) => Some(RawEvent::Resized(TermSize::new(n))),
            Word::Resumed => Some(RawEvent::Resumed),
            Word::Ended => Some(RawEvent::Ended),
            Word::Nothing => None,
        })
    }

    /// Stops the program and gives the terminal back to the shell, as Ctrl+Z does; returns when the program is
    /// continued. For programs that get Ctrl+Z as a key ([`TerminalOptions::signal_keys`] off).
    pub fn suspend(&mut self) -> Result<(), TermError> {
        Ok(self.session.suspend()?)
    }

    /// Puts the terminal back while `f` runs, for output that is to stay, or questions asked in the ordinary way; then
    /// sets it up again. [`RawEvent::Resumed`] follows.
    pub fn outside<R>(&mut self, f: impl FnOnce() -> R) -> Result<R, TermError> {
        Ok(self.session.outside(false, f)?)
    }

    /// Runs another program in the terminal, such as the user's editor, and waits for its end. Ctrl+C is that
    /// program's while it runs. [`RawEvent::Resumed`] follows.
    ///
    /// ```no_run
    /// # let mut t = brightkiln::term::Terminal::open(&Default::default()).unwrap();
    /// let editor = std::env::var("EDITOR").unwrap_or("vi".into());
    /// let status = t.run(std::process::Command::new(editor).arg("notes.txt"))?;
    /// # Ok::<(), brightkiln::term::TermError>(())
    /// ```
    pub fn run(&mut self, command: &mut Command) -> Result<ExitStatus, TermError> {
        let status = self.session.outside(true, || command.status())?;
        status.map_err(|e| TermError::io(format!("{}: {e}", command.get_program().to_string_lossy())))
    }
}

impl std::io::Write for Terminal {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.send(bytes).map_err(std::io::Error::other)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl std::fmt::Debug for Terminal {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Terminal").field("size", &self.size()).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_sent_to_set_up_and_put_back() {
        let s = |o: &TerminalOptions| {
            let s = setup(o);
            (String::from_utf8(s.enter).unwrap(), String::from_utf8(s.leave).unwrap())
        };
        let all = s(&TerminalOptions::default());
        assert_eq!(all.0, "\x1b[?1049h\x1b[2J\x1b[H\x1b[?25l");
        assert_eq!(all.1, "\x1b\\\x1b[m\x1b[?25h\x1b[?1049l");
        let plain = s(&TerminalOptions { own_screen: false, hide_cursor: false, signal_keys: true });
        assert_eq!(plain, (String::new(), "\x1b\\\x1b[m\x1b[?25h".into()));
    }

    #[test]
    fn sizes() {
        let t = TermSize::new([80, 24, 0, 0]);
        assert_eq!((t.columns, t.rows, t.pixels), (80, 24, None));
        assert_eq!(TermSize::new([80, 24, 640, 384]).pixels, Some([640, 384]));
    }
}
