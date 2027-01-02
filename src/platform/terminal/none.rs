//! Systems where brightkiln does not run programs in a terminal yet: opening one says so.

use super::PlatformError;
use std::time::Duration;

pub(crate) struct Setup {
    pub signal_keys: bool,
    pub enter: Vec<u8>,
    pub leave: Vec<u8>,
}

#[allow(dead_code)]
pub(crate) enum Word {
    Bytes(Vec<u8>),
    Resized([u32; 4]),
    Resumed,
    Ended,
    Nothing,
}

/// Never made.
pub(crate) enum Session {}

pub(crate) fn size() -> Option<[u32; 4]> {
    None
}

impl Session {
    pub fn open(setup: Setup) -> Result<Session, PlatformError> {
        let _ = (setup.signal_keys, setup.enter, setup.leave);
        Err(PlatformError::new(crate::ErrorKind::Unsupported, "terminal programs do not run on this system yet"))
    }

    pub fn size(&self) -> [u32; 4] {
        match *self {}
    }

    pub fn write(&mut self, _bytes: &[u8]) -> Result<(), PlatformError> {
        match *self {}
    }

    pub fn wait(&mut self, _most: Duration) -> Result<Word, PlatformError> {
        match *self {}
    }

    pub fn suspend(&mut self) -> Result<(), PlatformError> {
        match *self {}
    }

    pub fn outside<R>(&mut self, _lent: bool, _f: impl FnOnce() -> R) -> Result<R, PlatformError> {
        match *self {}
    }
}
