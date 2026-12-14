//! 0.36 1c2a: audio's cancel flag (Rust `_on` forms, C `_ctl` forms) and the typed errors' C statuses for audio,
//! windows, actions, gamepads and timers.
#![cfg(feature = "audio")]

use brightkiln::audio::decode::{decode, decode_file, decode_file_on, decode_on};
use brightkiln::audio::stream::StreamDecoder;
use brightkiln::*;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const FIXTURES: [&str; 12] = [
    "tone_pcm16.wav",
    "tone_pcm24.wav",
    "tone_f32.wav",
    "tone_ima_adpcm.wav",
    "tone_ms_adpcm.wav",
    "tone.aiff",
    "tone.caf",
    "tone.flac",
    "flac_24bit.flac",
    "tone.ogg",
    "tone.mp3",
    "stereo_44k.mp3",
];

fn asset(name: &str) -> String {
    format!("{}/tests/assets/audio/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn not_set() -> (Runner, Arc<AtomicBool>) {
    let flag = Arc::new(AtomicBool::new(false));
    (Runner::new(1).with_cancel(flag.clone()), flag)
}

fn set() -> Runner {
    Runner::new(1).with_cancel(Arc::new(AtomicBool::new(true)))
}

fn read_all(s: &mut StreamDecoder) -> Vec<f32> {
    let mut out = Vec::new();
    while s.read(&mut out, 4096).unwrap() > 0 {}
    out
}

/// An MP3 many minutes long: one file's frames over and over (MP3 frames stand alone, so this is a valid file).
fn long_mp3() -> Vec<u8> {
    let one = std::fs::read(asset("stereo_44k.mp3")).unwrap();
    let mut v = Vec::with_capacity(one.len() * 400);
    for _ in 0..400 {
        v.extend_from_slice(&one);
    }
    v
}

/// Sets `flag` after `ms` milliseconds on another thread.
fn cancel_after(flag: Arc<AtomicBool>, ms: u64) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        flag.store(true, Ordering::Relaxed);
    })
}

#[test]
fn with_the_flag_not_set_the_on_forms_give_the_plain_results() {
    for name in FIXTURES {
        let bytes = std::fs::read(asset(name)).unwrap();
        let plain = decode(&bytes).unwrap();
        let (run, _) = not_set();
        assert_eq!(decode_on(&bytes, &run).unwrap(), plain, "{name}");
        assert_eq!(decode_file_on(asset(name), &run).unwrap(), decode_file(asset(name)).unwrap(), "{name}");
        let want = read_all(&mut StreamDecoder::open(asset(name)).unwrap());
        assert_eq!(read_all(&mut StreamDecoder::open_on(asset(name), &run).unwrap()), want, "{name}");
        assert_eq!(read_all(&mut StreamDecoder::from_bytes_on(bytes.clone(), &run).unwrap()), want, "{name}");
        let mut s = StreamDecoder::from_bytes(bytes).unwrap();
        let mut t = StreamDecoder::open(asset(name)).unwrap();
        let at = plain.frames() as u64 / 3;
        s.seek(at).unwrap();
        t.seek_on(at, &run).unwrap();
        assert_eq!((t.position(), read_all(&mut t)), (s.position(), read_all(&mut s)), "{name}");
    }
}

#[test]
fn a_set_flag_cancels_every_on_form_before_it_starts() {
    let bytes = std::fs::read(asset("tone.flac")).unwrap();
    for e in [
        decode_on(&bytes, &set()).unwrap_err(),
        decode_file_on(asset("tone.flac"), &set()).unwrap_err(),
        StreamDecoder::open_on(asset("tone.flac"), &set()).unwrap_err(),
        StreamDecoder::from_bytes_on(bytes.clone(), &set()).unwrap_err(),
    ] {
        assert_eq!((e.kind, e.message.as_str()), (ErrorKind::Cancelled, "cancelled"));
    }
    let mut s = StreamDecoder::from_bytes(bytes).unwrap();
    s.seek(500).unwrap();
    assert!(s.seek_on(1000, &set()).unwrap_err().is_cancelled());
    assert_eq!(s.position(), 500, "cancelled before it started, the stream stays where it was");
}

#[test]
fn a_decode_under_way_stops_when_the_flag_is_set() {
    let bytes = long_mp3();
    let (run, flag) = not_set();
    let t = cancel_after(flag, 5);
    let e = decode_on(&bytes, &run).unwrap_err();
    t.join().unwrap();
    assert!(e.is_cancelled(), "{e}");
}

#[test]
fn a_seek_under_way_stops_and_leaves_the_stream_at_its_start() {
    let bytes = long_mp3();
    let mut s = StreamDecoder::from_bytes(bytes.clone()).unwrap();
    let first = {
        let mut v = Vec::new();
        s.read(&mut v, 1000).unwrap();
        v
    };
    let (run, flag) = not_set();
    let t = cancel_after(flag, 5);
    // the last frame: the seek walks every frame of the file to find it
    let e = s.seek_on(8_000_000, &run).unwrap_err();
    t.join().unwrap();
    assert!(e.is_cancelled(), "{e}");
    assert_eq!(s.position(), 0);
    let mut again = Vec::new();
    s.read(&mut again, 1000).unwrap();
    assert_eq!(again, first);
}

#[test]
fn decode_errors_have_their_kinds() {
    let kind = |name: &str| decode_file(asset(name)).unwrap_err().kind;
    assert_eq!(kind("tone_aac.m4a"), ErrorKind::Unsupported);
    assert_eq!(kind("tone.opus"), ErrorKind::Unsupported);
    assert_eq!(kind("tone.wma"), ErrorKind::Decode);
    assert_eq!(kind("no-such-file.wav"), ErrorKind::Io);
    assert_eq!(decode(b"").unwrap_err().kind, ErrorKind::Decode);
    assert_eq!(audio::buffer::AudioBuffer::new(0, 1).unwrap_err().kind, ErrorKind::Invalid);
    let e = StreamDecoder::open(asset("tone_aac.m4a")).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Unsupported);
    assert!(e.message.contains("tone_aac.m4a"), "{e}");
}

fn ok(code: i32) {
    assert_eq!(code, BK_OK, "{}", last_error());
}

fn last_error() -> String {
    let mut buf = vec![0u8; 512];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

#[test]
fn the_c_ctl_forms_cancel_and_otherwise_match() {
    unsafe {
        let mut c = null_mut();
        ok(bk_control_new(&mut c));
        let path = asset("tone.ogg");
        let bytes = std::fs::read(&path).unwrap();
        let (mut a, mut b) = (null_mut(), null_mut());
        ok(bk_audio_decode_file(path.as_ptr().cast(), path.len(), &mut a));
        ok(bk_audio_decode_file_ctl(path.as_ptr().cast(), path.len(), c, &mut b));
        let (mut fa, mut fb) = (0usize, 0usize);
        ok(bk_audio_buffer_info(a, null_mut(), null_mut(), &mut fa));
        ok(bk_audio_buffer_info(b, null_mut(), null_mut(), &mut fb));
        assert_eq!(fa, fb);
        ok(bk_audio_buffer_free(a));
        ok(bk_audio_buffer_free(b));

        ok(bk_control_cancel(c));
        let mut o = null_mut();
        assert_eq!(bk_audio_decode_ctl(bytes.as_ptr(), bytes.len(), c, &mut o), BK_ERR_CANCELLED);
        assert_eq!(last_error(), "cancelled");
        assert!(o.is_null());
        assert_eq!(bk_audio_decode_file_ctl(path.as_ptr().cast(), path.len(), c, &mut o), BK_ERR_CANCELLED);
        let mut s = null_mut();
        assert_eq!(bk_audio_stream_open_ctl(path.as_ptr().cast(), path.len(), c, &mut s), BK_ERR_CANCELLED);
        assert_eq!(bk_audio_stream_open_memory_ctl(bytes.as_ptr(), bytes.len(), c, &mut s), BK_ERR_CANCELLED);
        assert!(s.is_null());
        ok(bk_audio_stream_open_memory(bytes.as_ptr(), bytes.len(), &mut s));
        assert_eq!(bk_audio_stream_seek_ctl(s, 1000, c), BK_ERR_CANCELLED);
        ok(bk_control_reset(c));
        ok(bk_audio_stream_seek_ctl(s, 1000, c));
        ok(bk_audio_stream_seek_ctl(s, 10, null()));
        ok(bk_audio_stream_free(s));
        // a dead control is a handle error, not "no control"
        ok(bk_control_free(c));
        assert_eq!(bk_audio_decode_ctl(bytes.as_ptr(), bytes.len(), c, &mut o), BK_ERR_HANDLE);
    }
}

#[test]
fn c_statuses_come_from_the_error_kinds() {
    unsafe {
        let mut o = null_mut();
        let file = |name: &str, o: &mut *mut BkAudioBuffer| {
            let p = asset(name);
            bk_audio_decode_file(p.as_ptr().cast(), p.len(), o)
        };
        assert_eq!(file("tone_aac.m4a", &mut o), BK_ERR_UNSUPPORTED);
        assert_eq!(file("tone.wma", &mut o), BK_ERR_DECODE);
        assert_eq!(file("no-such-file.wav", &mut o), BK_ERR_IO);
        assert!(last_error().contains("no-such-file.wav"), "{}", last_error());
        let mut m = null_mut();
        assert_eq!(bk_mixer_new(0, 2, &mut m), BK_ERR_INVALID);
        let mut out = null_mut();
        assert_eq!(bk_audio_output_start_silent(0, 2, &mut out), BK_ERR_INVALID, "an argument, not the device");

        let mut t = null_mut();
        ok(bk_timers_new(1, &mut t));
        let mut id = 0u32;
        for _ in 0..BK_MAX_TIMERS {
            ok(bk_timers_add(t, 1000, 0, &mut id));
        }
        assert_eq!(bk_timers_add(t, 1000, 0, &mut id), BK_ERR_LIMIT);
        ok(bk_timers_free(t));

        let mut opts = bk_window_options(0, 10);
        assert_eq!(bk_window_options_check(&opts), BK_ERR_INVALID);
        opts.width = 10;
        ok(bk_window_options_check(&opts));
    }
}

#[test]
fn the_other_areas_errors_have_kinds() {
    let mut t = Timers::new(false);
    assert_eq!(t.advance(5).unwrap_err().kind, ErrorKind::Invalid);
    assert_eq!(window_size::check_limits((5, 5), (4, 0)).unwrap_err().kind, ErrorKind::Invalid);
    assert_eq!(cursor::check_cursor(999).unwrap_err().kind, ErrorKind::Invalid);
    let mut a = actions::Actions::new();
    assert_eq!(a.load("nonsense").unwrap_err().kind, ErrorKind::Invalid);
    let mut g = gamepad::Gamepads::new();
    let e = g.add_mappings("pad 045e:0b13\nbogus = b1").unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid);
    assert!(e.message.contains("line 2"), "{e}");
    assert!(ui::Chord::parse("ctrl+").is_err());
    assert_eq!(imageio::decode(b"GIF89a").unwrap_err().kind, imaging::ErrorKind::Format);
    assert!(Font::from_bytes(b"").is_err());
}
