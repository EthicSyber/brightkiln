#![no_main]
use libfuzzer_sys::fuzz_target;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fuzz_target!(|data: &[u8]| {
    // `decode` contains panics so a bad file is an error for callers; libFuzzer's own panic hook still reports one as a
    // crash, which is what we want: a decoder panicking on input is a bug even though it is contained.
    let plain = brightkiln::audio::decode::decode(data);
    // with a cancel flag that is never set, the `_on` form gives the same result, error kinds and messages included
    let runner = brightkiln::Runner::new(1).with_cancel(Arc::new(AtomicBool::new(false)));
    assert_eq!(brightkiln::audio::decode::decode_on(data, &runner), plain);
    if let Ok(audio) = plain {
        // anything that decodes is valid audio, and survives being written as a float WAV and read back unchanged
        assert!(audio.channels() >= 1 && audio.channels() <= brightkiln::audio::BK_AUDIO_MAX_CHANNELS);
        assert!(audio.samples().iter().all(|s| s.is_finite()));
        let wav =
            brightkiln::audio::wav::encode_wav(&audio, brightkiln::audio::wav::WavFormat::Float32).expect("encode");
        assert_eq!(brightkiln::audio::decode::decode(&wav).expect("redecode"), audio);
    }
});
