//! The error kind shared by the areas whose errors are a kind and a message (0.36): audio, windows, actions,
//! gamepads and timers.

use std::fmt;

/// What kind of problem an area's error reports (`audio::AudioError` with the `audio` feature,
/// [`WindowError`](crate::window_size::WindowError), [`ActionsError`](crate::actions::ActionsError),
/// [`GamepadError`](crate::gamepad::GamepadError), [`TimersError`](crate::timers::TimersError)). From C, each kind
/// is its own status (`BK_ERR_INVALID`, `BK_ERR_IO`, ...).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// A call's arguments or the given text are not what is needed (`BK_ERR_INVALID`).
    #[default]
    Invalid,
    /// Opening, reading or writing a file failed (`BK_ERR_IO`).
    Io,
    /// Bytes could not be decoded: a damaged or unrecognised file (`BK_ERR_DECODE`).
    Decode,
    /// Something valid that is not supported: a format feature, or a device that cannot do it
    /// (`BK_ERR_UNSUPPORTED`).
    Unsupported,
    /// A size or count limit was passed (`BK_ERR_LIMIT`).
    Limit,
    /// The sound device failed (`BK_ERR_DEVICE`).
    Device,
    /// The window system failed (`BK_ERR_DISPLAY`).
    Display,
    /// The call was cancelled through its [`Runner`](crate::Runner)'s cancel flag (the `_on` forms;
    /// `BK_ERR_CANCELLED`).
    Cancelled,
}

impl ErrorKind {
    /// The kind's name in lower case (`"invalid"`, `"io"`, ...).
    pub fn name(self) -> &'static str {
        match self {
            ErrorKind::Invalid => "invalid",
            ErrorKind::Io => "io",
            ErrorKind::Decode => "decode",
            ErrorKind::Unsupported => "unsupported",
            ErrorKind::Limit => "limit",
            ErrorKind::Device => "device",
            ErrorKind::Display => "display",
            ErrorKind::Cancelled => "cancelled",
        }
    }

    /// The C status for this kind.
    pub(crate) fn status(self) -> i32 {
        match self {
            ErrorKind::Invalid => crate::BK_ERR_INVALID,
            ErrorKind::Io => crate::BK_ERR_IO,
            ErrorKind::Decode => crate::BK_ERR_DECODE,
            ErrorKind::Unsupported => crate::BK_ERR_UNSUPPORTED,
            ErrorKind::Limit => crate::BK_ERR_LIMIT,
            ErrorKind::Device => -8, // BK_ERR_DEVICE (defined with the audio C calls)
            ErrorKind::Display => crate::BK_ERR_DISPLAY,
            ErrorKind::Cancelled => crate::BK_ERR_CANCELLED,
        }
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Defines an area's error: a kind and a message, `#[non_exhaustive]` (made with `new`), shown as its message.
macro_rules! area_error {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        #[non_exhaustive]
        pub struct $name {
            /// What kind of problem it is.
            pub kind: $crate::ErrorKind,
            /// What went wrong, in words (what `Display` shows, and C's `bk_last_error_message`).
            pub message: String,
        }

        impl $name {
            /// An error of the given kind.
            pub fn new(kind: $crate::ErrorKind, message: impl Into<String>) -> Self {
                $name { kind, message: message.into() }
            }

            /// An error of kind [`Invalid`]($crate::ErrorKind::Invalid).
            #[allow(dead_code)]
            pub(crate) fn invalid(message: impl Into<String>) -> Self {
                Self::new($crate::ErrorKind::Invalid, message)
            }

            /// An error of kind [`Io`]($crate::ErrorKind::Io).
            #[allow(dead_code)]
            pub(crate) fn io(message: impl Into<String>) -> Self {
                Self::new($crate::ErrorKind::Io, message)
            }

            /// The error a cancelled `_on` call gives.
            #[allow(dead_code)]
            pub(crate) fn cancelled() -> Self {
                Self::new($crate::ErrorKind::Cancelled, "cancelled")
            }

            /// Whether this is a cancelled call's error.
            pub fn is_cancelled(&self) -> bool {
                self.kind == $crate::ErrorKind::Cancelled
            }

            /// The same error with another kind (kept when the message is already there).
            #[allow(dead_code)]
            pub(crate) fn with_kind(mut self, kind: $crate::ErrorKind) -> Self {
                self.kind = kind;
                self
            }

            /// Sets C's last error message and gives the status of the kind.
            #[allow(dead_code)]
            pub(crate) fn fail(self) -> i32 {
                let status = self.kind.status();
                $crate::set_last_error(self.message);
                status
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.message)
            }
        }

        impl std::error::Error for $name {}

        /// A message alone is an error of kind [`Invalid`]($crate::ErrorKind::Invalid).
        impl From<String> for $name {
            fn from(message: String) -> Self {
                Self::invalid(message)
            }
        }

        /// A message alone is an error of kind [`Invalid`]($crate::ErrorKind::Invalid).
        impl From<&str> for $name {
            fn from(message: &str) -> Self {
                Self::invalid(message)
            }
        }
    };
}

pub(crate) use area_error;
