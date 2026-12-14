//! The cancel flag of an audio `_on` call (0.36), seen by the decoders on the calling thread.
//!
//! An `_on` call puts its runner's flag here for its duration ([`on`]); the decoders call [`check`] between
//! frames, packets and blocks of samples. With no flag (every other call) a check is one thread-local read and
//! never fails, so the results of the plain calls are unchanged.

use crate::Runner;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

thread_local! {
    static FLAG: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// Puts the flag back as it was when dropped (so a nested call or a panic leaves no flag behind).
struct Restore(Option<Arc<AtomicBool>>);

impl Drop for Restore {
    fn drop(&mut self) {
        let old = self.0.take();
        FLAG.with(|f| *f.borrow_mut() = old);
    }
}

/// Runs `f` with `runner`'s cancel flag seen by [`check`] on this thread.
pub(crate) fn on<R>(runner: &Runner, f: impl FnOnce() -> R) -> R {
    let old = FLAG.with(|f| std::mem::replace(&mut *f.borrow_mut(), runner.cancel_flag()));
    let _restore = Restore(old);
    f()
}

/// Whether the current `_on` call's flag is set (false outside one).
pub(crate) fn cancelled() -> bool {
    FLAG.with(|f| f.borrow().as_ref().is_some_and(|c| c.load(Ordering::Relaxed)))
}

/// `Err("cancelled")` once the current `_on` call's flag is set. The decoders' errors become
/// [`AudioError`](super::AudioError)s through [`AudioError::decode`](super::AudioError::decode), which gives the
/// cancelled kind while the flag is set.
pub(crate) fn check() -> Result<(), String> {
    if cancelled() {
        Err("cancelled".to_string())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::stream::StreamDecoder;
    use crate::audio::{decode, AudioError};

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/").to_string() + name)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn set() -> Runner {
        Runner::new(1).with_cancel(Arc::new(AtomicBool::new(true)))
    }

    /// Each decoder checks the flag inside its own loop: called with the flag already set (past the `_on` call's
    /// first check), every format stops with the cancelled kind.
    #[test]
    fn every_decoder_stops_at_its_own_check() {
        for name in [
            "tone_pcm16.wav",
            "tone_ima_adpcm.wav",
            "tone_ms_adpcm.wav",
            "tone.aiff",
            "tone.caf",
            "tone.flac",
            "tone.ogg",
            "tone.mp3",
        ] {
            let data = fixture(name);
            assert!(decode::decode(&data).is_ok(), "{name}");
            let got: Result<_, AudioError> = on(&set(), || decode::decode(&data));
            assert!(got.unwrap_err().is_cancelled(), "{name}");
        }
    }

    /// The stream's open finds an MP3's first frame past junk with checks; a seek walks MP3 frames with them.
    #[test]
    fn a_stream_open_and_seek_stop_at_their_checks() {
        // an empty ID3 tag, then junk before the first frame
        let mut junk = b"ID3\x04\0\0\0\0\0\0".to_vec();
        junk.extend(vec![0x55u8; 200_000]);
        junk.extend(fixture("tone.mp3"));
        assert!(StreamDecoder::from_bytes(junk.clone()).is_ok());
        assert!(on(&set(), || StreamDecoder::from_bytes(junk)).unwrap_err().is_cancelled());

        let mut s = StreamDecoder::from_bytes(fixture("stereo_44k.mp3")).unwrap();
        let mut first = Vec::new();
        s.read(&mut first, 100).unwrap();
        let e = s.seek_on(20_000, &Runner::new(1).with_cancel(Arc::new(AtomicBool::new(false)))).map(|_| s.position());
        assert_eq!(e.unwrap(), 20_000);
        // set during the call: the stream is back at its start
        let flag = Arc::new(AtomicBool::new(false));
        let runner = Runner::new(1).with_cancel(flag.clone());
        let r = on(&runner, || {
            flag.store(true, Ordering::Relaxed);
            s.seek(10_000)
        });
        assert!(r.unwrap_err().is_cancelled());
        let _ = s.seek(0);
        let mut again = Vec::new();
        s.read(&mut again, 100).unwrap();
        assert_eq!(again, first);
    }

    #[test]
    fn the_flag_is_seen_inside_and_restored_after() {
        let flag = Arc::new(AtomicBool::new(true));
        assert!(check().is_ok());
        on(&Runner::new(1).with_cancel(flag.clone()), || {
            assert!(check().is_err());
            on(&Runner::new(1), || assert!(check().is_ok()));
            assert!(check().is_err());
        });
        assert!(check().is_ok());
        let r = std::panic::catch_unwind(|| on(&Runner::new(1).with_cancel(flag), || panic!("decoder bug")));
        assert!(r.is_err());
        assert!(check().is_ok());
    }
}
