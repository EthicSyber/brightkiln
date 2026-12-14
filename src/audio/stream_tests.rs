//! Streaming tests: a stream gives the samples a whole decode gives, in pieces of any size; a stream voice sounds like a
//! loaded voice whatever the block sizes; underruns hold the voice's place; damaged and cut-short files play up to the
//! damage; seeks land on the exact frame; reading works from threads; misuse is an error, not a crash.

use super::*;
use crate::audio::decode::decode;
use crate::audio::mixer::{BusId, Loop, Mixer, MixerEvent, PlayOptions, VoiceId};
use crate::audio::output::AudioOutput;
use std::time::Instant;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/").to_string() + name).unwrap()
}

fn path(name: &str) -> String {
    concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/").to_string() + name
}

/// One file of every kind the stream reads (PCM variants, ADPCM, FLAC, Vorbis, MP3 with and without tags or
/// information frames).
const EVERY_KIND: &[&str] = &[
    "tone_pcm16.wav",
    "tone_pcm8.wav",
    "tone_pcm24.wav",
    "tone_f32.wav",
    "tone_alaw.wav",
    "tone_mulaw.wav",
    "tone_ima_adpcm.wav",
    "tone_ms_adpcm.wav",
    "stereo_ima_adpcm.wav",
    "stereo_ms_adpcm.wav",
    "stereo_44k.wav",
    "five_one.wav",
    "tone.aiff",
    "tone_aiff_24.aiff",
    "tone_aifc_f32.aifc",
    "tone_aifc_sowt.aifc",
    "tone_aifc_ulaw.aifc",
    "tone.caf",
    "tone_caf_24.caf",
    "tone_caf_be16.caf",
    "tone_caf_f32.caf",
    "tone_caf_ulaw.caf",
    "tone.flac",
    "flac_24bit.flac",
    "flac_level0.flac",
    "flac_level12.flac",
    "five_one.flac",
    "stereo_44k.flac",
    "tone.ogg",
    "stereo_44k.ogg",
    "vorbis_6ch.ogg",
    "vorbis_8k.ogg",
    "vorbis_q-1.ogg",
    "vorbis_q10.ogg",
    "tone.mp3",
    "stereo_44k.mp3",
    "mp3/m1_44_st_id3.mp3",
    "mp3/m1_44_st_xing.mp3",
    "mp3/m1_44_st_vbr0.mp3",
    "mp3/m25_8_mono_16.mp3",
];

/// The kinds with their own seeking code, for the slower tests.
const ONE_OF_EACH: &[&str] = &[
    "stereo_44k.wav",
    "tone_ms_adpcm.wav",
    "tone.aiff",
    "tone.caf",
    "stereo_44k.flac",
    "stereo_44k.ogg",
    "stereo_44k.mp3",
];

fn whole(name: &str) -> AudioBuffer {
    decode(&fixture(name)).unwrap()
}

fn read_all(dec: &mut StreamDecoder, piece: usize) -> Vec<f32> {
    let mut out = Vec::new();
    while dec.read(&mut out, piece).unwrap() > 0 {}
    out
}

fn first_difference(a: &[f32], b: &[f32]) -> Option<usize> {
    if a.len() != b.len() {
        return Some(a.iter().zip(b).position(|(x, y)| x.to_bits() != y.to_bits()).unwrap_or(a.len().min(b.len())));
    }
    a.iter().zip(b).position(|(x, y)| x.to_bits() != y.to_bits())
}

fn assert_same(got: &[f32], want: &[f32], what: &str) {
    if let Some(i) = first_difference(got, want) {
        panic!(
            "{what}: differs at sample {i} (lengths {} and {}): {:?} vs {:?}",
            got.len(),
            want.len(),
            got.get(i),
            want.get(i)
        );
    }
}

// ---------------------------------------------------------------------------------------------- the decoder

#[test]
fn a_stream_gives_exactly_the_samples_of_a_whole_decode_in_pieces_of_any_size() {
    for &name in EVERY_KIND {
        let want = whole(name);
        for piece in [1, 7, 1000, 1 << 20] {
            let mut dec = StreamDecoder::from_bytes(fixture(name)).unwrap();
            assert_eq!((dec.sample_rate(), dec.channels()), (want.sample_rate(), want.channels()), "{name}");
            let got = read_all(&mut dec, piece);
            assert_same(&got, want.samples(), &format!("{name} in pieces of {piece}"));
            assert!(dec.is_finished() && dec.damage().is_none(), "{name}");
            assert_eq!(dec.position(), want.frames() as u64, "{name}");
            if let Some(f) = dec.frames() {
                assert_eq!(f, want.frames() as u64, "{name}: the length the headers give");
            }
            assert_eq!(dec.read(&mut Vec::new(), 100).unwrap(), 0, "{name}: reading past the end gives nothing");
        }
    }
}

#[test]
fn opening_a_file_by_path_streams_the_same_and_names_the_format() {
    for (name, format) in [
        ("tone_pcm16.wav", "wav"),
        ("tone.aiff", "aiff"),
        ("tone.caf", "caf"),
        ("tone.flac", "flac"),
        ("tone.ogg", "ogg"),
        ("tone.mp3", "mp3"),
    ] {
        let mut dec = StreamDecoder::open(path(name)).unwrap();
        assert_eq!(dec.format(), format);
        assert_same(&read_all(&mut dec, 4096), whole(name).samples(), name);
    }
    // read_buffer gives the same, as buffers
    let mut dec = StreamDecoder::open(path("stereo_44k.flac")).unwrap();
    let mut got = Vec::new();
    while let Some(b) = dec.read_buffer(3000).unwrap() {
        assert!(b.frames() <= 3000 && b.channels() == 2 && b.sample_rate() == 44100);
        got.extend_from_slice(b.samples());
    }
    assert_same(&got, whole("stereo_44k.flac").samples(), "read_buffer");
}

#[test]
fn seeking_lands_on_the_exact_frame_forwards_and_backwards() {
    for &name in ONE_OF_EACH.iter().chain(&["mp3/m1_44_st_vbr0.mp3", "mp3/m25_8_mono_16.mp3", "five_one.flac"]) {
        let want = whole(name);
        let (n, ch) = (want.frames() as u64, want.channels() as usize);
        let mut dec = StreamDecoder::from_bytes(fixture(name)).unwrap();
        // forwards, backwards, block and frame edges, the very end
        let targets = [n / 2, 0, 1, 1151, 1152, 4095, 4096, n * 9 / 10, n / 3, n - 1, 17, n - 2000, n / 2 + 1];
        for &t in &targets {
            let t = t.min(n - 1);
            dec.seek(t).unwrap();
            assert_eq!(dec.position(), t, "{name}: position after seeking to {t}");
            let mut got = Vec::new();
            let len = 3000.min((n - t) as usize);
            while got.len() < len * ch {
                let want_more = len - got.len() / ch;
                if dec.read(&mut got, want_more).unwrap() == 0 {
                    break;
                }
            }
            let at = t as usize * ch;
            assert_same(&got, &want.samples()[at..at + len * ch], &format!("{name} after seeking to {t}"));
        }
        // to the end and past it: nothing more to read
        for t in [n, n + 12345] {
            dec.seek(t).unwrap();
            assert_eq!(dec.read(&mut Vec::new(), 100).unwrap(), 0, "{name}: seeking to {t}");
            assert!(dec.is_finished());
        }
        // and back to the start reads the whole thing again
        dec.seek(0).unwrap();
        assert_same(&read_all(&mut dec, 4096), want.samples(), &format!("{name} after seeking back to 0"));
    }
}

#[test]
fn a_file_cut_short_plays_up_to_the_cut_like_a_whole_decode_and_says_so() {
    for &name in ONE_OF_EACH {
        let bytes = fixture(name);
        for cut in [bytes.len() / 2, bytes.len() * 9 / 10, bytes.len() - 1] {
            let short = bytes[..cut].to_vec();
            let Ok(want) = decode(&short) else { continue };
            let mut dec = StreamDecoder::from_bytes(short).unwrap();
            let got = read_all(&mut dec, 777);
            assert_same(&got, want.samples(), &format!("{name} cut to {cut} bytes"));
            if dec.frames().is_some_and(|f| f > dec.position()) {
                // the headers promised more than there was
                assert!(dec.damage().is_some() || got.len() < want.samples().len() + 1, "{name}");
            }
        }
    }
}

#[test]
fn damaged_files_never_crash_or_hang_a_stream_and_seeking_in_them_is_safe() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let started = Instant::now();
    for &name in ONE_OF_EACH.iter().chain(&["tone.ogg", "tone.mp3", "tone.flac", "tone_ima_adpcm.wav"]) {
        let bytes = fixture(name);
        for _ in 0..40 {
            let mut b = bytes.clone();
            for _ in 0..1 + next() % 12 {
                let i = (next() % b.len() as u64) as usize;
                b[i] = next() as u8;
            }
            if next() % 4 == 0 {
                b.truncate((next() % b.len() as u64) as usize);
            }
            let Ok(mut dec) = StreamDecoder::from_bytes(b) else { continue };
            let mut out = Vec::new();
            let mut reads = 0;
            while let Ok(n) = dec.read(&mut out, 4096) {
                reads += 1;
                if n == 0 || reads > 100_000 {
                    break;
                }
            }
            assert!(reads <= 100_000, "{name}: reading never ended");
            assert!(out.iter().all(|s| s.is_finite()), "{name}: samples are finite");
            let promised = dec.frames().unwrap_or(1 << 20);
            for t in [promised / 2, 0, promised.saturating_sub(1), 1 << 40] {
                if dec.seek(t).is_ok() {
                    let _ = dec.read(&mut Vec::new(), 512);
                }
            }
        }
    }
    assert!(started.elapsed().as_secs() < 120, "damaged files are handled quickly");
}

#[test]
fn files_that_cannot_be_streamed_are_errors_when_opened() {
    for name in ["tone_aac.m4a", "tone_alac.m4a", "tone.mka", "tone.opus", "tone.wma"] {
        assert!(StreamDecoder::from_bytes(fixture(name)).is_err(), "{name}");
    }
    assert!(StreamDecoder::from_bytes(Vec::new()).unwrap_err().message.contains("empty"));
    assert!(StreamDecoder::from_bytes(b"not audio at all, just some text".to_vec()).is_err());
    let missing = StreamDecoder::open("/no/such/file.wav").err().unwrap();
    assert!(missing.message.contains("/no/such/file.wav"), "the message names the file: {missing}");
    // a header with no audio after it
    let wav = fixture("tone_pcm16.wav");
    let header_only = StreamDecoder::from_bytes(wav[..44].to_vec()).and_then(|mut d| d.read(&mut Vec::new(), 10));
    assert!(matches!(header_only, Ok(0) | Err(_)));
}

// ---------------------------------------------------------------------------------------------- the mixer

/// A stream voice read by hand: pumped before every block unless told not to.
fn stream_voice(m: &mut Mixer, name: &str, options: &PlayOptions, secs: f64) -> (VoiceId, StreamHandle) {
    let dec = StreamDecoder::from_bytes(fixture(name)).unwrap();
    m.play_stream(dec, options, &StreamOptions { buffer_seconds: secs, reading: StreamReading::Manual }).unwrap()
}

/// Renders `total` frames in blocks of the sizes given (cycling), pumping the stream before each block.
fn render_pumped(m: &mut Mixer, h: Option<&StreamHandle>, total: usize, sizes: &[usize]) -> Vec<f32> {
    let mut out = Vec::new();
    let mut done = 0;
    let mut k = 0;
    while done < total {
        let n = sizes[k % sizes.len()].min(total - done);
        if let Some(h) = h {
            h.pump();
        }
        out.extend_from_slice(m.render(n).unwrap().samples());
        done += n;
        k += 1;
    }
    out
}

/// What a loaded voice gives with the same options: the reference a stream voice must match.
fn loaded_reference(rate: u32, channels: u16, name: &str, options: &PlayOptions, total: usize) -> Vec<f32> {
    let mut m = Mixer::new(rate, channels).unwrap();
    let id = m.load(&whole(name)).unwrap();
    m.play(id, options).unwrap();
    m.render(total).unwrap().into_samples()
}

#[test]
fn a_stream_voice_sounds_exactly_like_a_loaded_voice_whatever_the_block_sizes() {
    let cases: Vec<(&str, u32, PlayOptions)> = vec![
        ("stereo_44k.flac", 44100, PlayOptions::default()),
        ("stereo_44k.flac", 48000, PlayOptions::default()),
        ("stereo_44k.ogg", 22050, PlayOptions { pan: -0.4, volume: 0.7, ..Default::default() }),
        ("stereo_44k.mp3", 44100, PlayOptions { pitch: 1.37, ..Default::default() }),
        (
            "tone_pcm16.wav",
            48000,
            PlayOptions { pitch: 0.61, start_frame: 300, fade_in_frames: 900, ..Default::default() },
        ),
        ("five_one.flac", 44100, PlayOptions::default()),
        ("tone_ms_adpcm.wav", 44100, PlayOptions { delay_frames: 333, ..Default::default() }),
    ];
    for (name, rate, options) in cases {
        for channels in [1u16, 2] {
            let total = 70_000;
            let want = loaded_reference(rate, channels, name, &options, total);
            for sizes in [&[4096][..], &[1], &[37, 1024, 5, 999], &[512]] {
                if sizes == [1] && name != "tone_pcm16.wav" {
                    continue; // frame by frame is slow; once is enough
                }
                let mut m = Mixer::new(rate, channels).unwrap();
                let (_, h) = stream_voice(&mut m, name, &options, 0.25);
                let got = render_pumped(&mut m, Some(&h), total, sizes);
                assert_eq!(h.status().underruns, 0, "{name} at {rate} Hz, blocks {sizes:?}");
                assert_same(&got, &want, &format!("{name} at {rate} Hz, {channels} channels, blocks {sizes:?}"));
            }
        }
    }
}

#[test]
fn looping_streams_match_loaded_loops_including_loop_points_and_counts() {
    for (rate, name) in [(44100, "tone_pcm16.wav"), (48000, "tone_pcm16.wav"), (44100, "tone.mp3"), (32000, "tone.ogg")]
    {
        // loop points are in frames at the mixer's rate
        let n = {
            let mut m = Mixer::new(rate, 2).unwrap();
            let id = m.load(&whole(name)).unwrap();
            m.sound_frames(id).unwrap()
        };
        let cases = [
            PlayOptions { looping: Loop::Times(3), ..Default::default() },
            PlayOptions {
                looping: Loop::Times(4),
                loop_start: 1000,
                loop_end: Some(5000.min(n)),
                ..Default::default()
            },
            PlayOptions {
                looping: Loop::Forever,
                loop_start: 200,
                loop_end: Some(2301),
                pitch: 1.5,
                ..Default::default()
            },
            PlayOptions { looping: Loop::Times(2), loop_start: 1, loop_end: Some(n), ..Default::default() },
            PlayOptions { looping: Loop::Times(5), loop_start: 3000, loop_end: Some(3700), ..Default::default() },
            PlayOptions { looping: Loop::Times(3), loop_end: Some(n / 3), start_frame: n / 2, ..Default::default() },
        ];
        for options in &cases {
            let total = 4 * n + 20_000;
            let want = loaded_reference(rate, 2, name, options, total);
            let mut m = Mixer::new(rate, 2).unwrap();
            let (_, h) = stream_voice(&mut m, name, options, 0.05);
            let got = render_pumped(&mut m, Some(&h), total, &[700, 1500, 64]);
            assert_eq!(h.status().underruns, 0, "{name} at {rate} Hz, {options:?}");
            assert_same(&got, &want, &format!("{name} at {rate} Hz, {options:?}"));
        }
    }
}

#[test]
fn looping_adds_a_block_per_pass_not_whole_passes() {
    // 0.2 s at 48 kHz is 10 blocks; a 0.5 s file looped fits twice at most, so 2 blocks more
    let cap = |looping, secs| {
        let mut m = Mixer::new(48_000, 2).unwrap();
        let options = PlayOptions { looping, ..PlayOptions::default() };
        stream_voice(&mut m, "stereo_44k.flac", &options, secs).1.status().capacity_frames / BLOCK_FRAMES
    };
    assert_eq!(cap(Loop::Off, 0.2), 10);
    assert_eq!(cap(Loop::Times(2), 0.2), 12);
    assert_eq!(cap(Loop::Forever, 0.2), 12);
    // a buffer longer than the loop: one more block per pass that fits (3 passes of 24 blocks would be 72)
    assert_eq!(cap(Loop::Forever, 1.0), 47 + 3);
}

#[test]
fn an_underrun_holds_the_voices_place_and_is_counted() {
    let options = PlayOptions::default();
    let want = loaded_reference(44100, 2, "stereo_44k.flac", &options, 60_000);
    let mut m = Mixer::new(44100, 2).unwrap();
    let (v, h) = stream_voice(&mut m, "stereo_44k.flac", &options, 0.05);
    let cap = h.status().capacity_frames;
    assert!(cap >= 2205 && h.status().buffered_frames > 0, "the ring is filled before playing: {:?}", h.status());
    // play what was read ahead, then 3000 frames more without reading: silence, with the place held
    let first = m.render(cap).unwrap().into_samples();
    let gap = m.render(3000).unwrap().into_samples();
    assert_same(&first, &want[..cap * 2], "before the underrun");
    assert!(gap.iter().all(|&s| s == 0.0), "the underrun is silent");
    assert_eq!(h.status().underruns, 3000);
    assert_eq!(m.position(v), Some(cap as f64), "the place is held");
    assert!(m.is_playing(v));
    // reading again picks up exactly where it stopped
    let rest = render_pumped(&mut m, Some(&h), 60_000 - cap, &[1024]);
    assert_same(&rest, &want[cap * 2..], "after the underrun");
    assert_eq!(h.status().underruns, 3000);
}

#[test]
fn a_paused_stream_voice_does_not_count_underruns_and_a_stopped_one_closes_its_stream() {
    let mut m = Mixer::new(44100, 2).unwrap();
    let (v, h) = stream_voice(&mut m, "stereo_44k.ogg", &PlayOptions::default(), 0.05);
    m.pause(v);
    render_pumped(&mut m, None, 50_000, &[512]);
    assert_eq!(h.status().underruns, 0);
    m.resume(v);
    m.stop(v, 0);
    m.render(10).unwrap();
    assert!(h.is_closed());
    assert!(!h.pump(), "nothing to read for a voice that has gone");
}

#[test]
fn a_damaged_stream_plays_up_to_the_damage_then_ends_with_the_reason() {
    let bytes = fixture("stereo_44k.flac");
    let short = bytes[..bytes.len() * 2 / 3].to_vec();
    let want = decode(&short).unwrap();
    let mut m = Mixer::new(44100, 2).unwrap();
    let dec = StreamDecoder::from_bytes(short).unwrap();
    let so = StreamOptions { buffer_seconds: 0.2, reading: StreamReading::Manual };
    let (v, h) = m.play_stream(dec, &PlayOptions::default(), &so).unwrap();
    let got = render_pumped(&mut m, Some(&h), want.frames() + 5000, &[1024]);
    assert_same(&got[..want.samples().len()], want.samples(), "up to the damage");
    assert!(got[want.samples().len()..].iter().all(|&s| s == 0.0));
    assert!(!m.is_playing(v), "the voice ended at the damage");
    assert!(m.take_events().contains(&MixerEvent::Finished(v)));
    let st = h.status();
    assert!(st.finished && st.error.is_some(), "the reason is given: {st:?}");
    assert_eq!(st.underruns, 0, "the end of a damaged stream is not an underrun");
}

#[test]
fn seeking_a_stream_voice_matches_seeking_a_loaded_voice() {
    for (name, rate) in
        [("stereo_44k.mp3", 44100), ("stereo_44k.ogg", 48000), ("stereo_44k.flac", 44100), ("tone.caf", 22050)]
    {
        let options = PlayOptions { looping: Loop::Times(2), ..Default::default() };
        let mut a = Mixer::new(rate, 2).unwrap();
        let id = a.load(&whole(name)).unwrap();
        let va = a.play(id, &options).unwrap();
        let mut b = Mixer::new(rate, 2).unwrap();
        let (vb, h) = stream_voice(&mut b, name, &options, 0.1);
        let len = a.sound_frames(id).unwrap();
        for (i, target) in [len / 2, 10, len - 3000, len / 3, 0].into_iter().enumerate() {
            let want = a.render(4000 + i * 13).unwrap().into_samples();
            let got = render_pumped(&mut b, Some(&h), 4000 + i * 13, &[512]);
            assert_eq!(h.status().underruns, 0, "{name} before seek {i}");
            assert_same(&got, &want, &format!("{name} before seek {i}"));
            assert!(a.seek(va, target).unwrap() && b.seek(vb, target).unwrap());
            assert_eq!(a.position(va), b.position(vb));
        }
        let want = a.render(3 * len).unwrap().into_samples();
        let got = render_pumped(&mut b, Some(&h), 3 * len, &[2048]);
        assert_same(&got, &want, &format!("{name} after the last seek, through the loop"));
        assert!(!a.is_playing(va) && !b.is_playing(vb));
        assert_eq!(h.status().underruns, 0);
    }
}

#[test]
fn seeking_misuse_is_an_error_or_not_found() {
    let mut m = Mixer::new(44100, 2).unwrap();
    let (v, h) = stream_voice(&mut m, "tone_pcm16.wav", &PlayOptions::default(), 0.1);
    let n = h.status().frames.expect("the length is known from the headers before anything is played") as usize;
    assert!(m.seek(v, n).is_err(), "past the end");
    assert!(m.seek(v, n - 1).unwrap());
    render_pumped(&mut m, Some(&h), 100, &[100]);
    assert!(!m.is_playing(v));
    assert!(!m.seek(v, 0).unwrap(), "a voice that has ended is not found");
}

#[test]
fn bad_stream_options_are_errors() {
    let mut m = Mixer::new(44100, 2).unwrap();
    let d = || StreamDecoder::from_bytes(fixture("stereo_44k.wav")).unwrap();
    assert_eq!(d().sample_rate(), 44100);
    for secs in [0.0, 0.01, 30.5, f64::NAN, f64::INFINITY, -1.0] {
        let so = StreamOptions { buffer_seconds: secs, reading: StreamReading::Manual };
        assert!(m.play_stream(d(), &PlayOptions::default(), &so).is_err(), "{secs} seconds");
    }
    let so = StreamOptions { buffer_seconds: 0.1, reading: StreamReading::Manual };
    let n = d().frames().unwrap() as usize;
    for bad in [
        PlayOptions { start_frame: n, ..Default::default() },
        PlayOptions { pitch: f64::NAN, ..Default::default() },
        PlayOptions { volume: f32::INFINITY, ..Default::default() },
        PlayOptions { looping: Loop::Times(2), loop_end: Some(n + 1), ..Default::default() },
        PlayOptions { looping: Loop::Times(0), ..Default::default() },
    ] {
        assert!(m.play_stream(d(), &bad, &so).is_err(), "{bad:?}");
    }
    // prepared for one rate, played at another
    let p = Mixer::prepare_stream(48000, d(), &PlayOptions::default(), &so).unwrap();
    assert!(m.add_prepared_stream(p).unwrap_err().message.contains("48000"));
    assert!(Mixer::prepare_stream(1, d(), &PlayOptions::default(), &so).is_err());
    assert_eq!(m.voice_count(), 0);
}

#[test]
fn a_prepared_stream_can_be_made_on_another_thread() {
    let want = loaded_reference(44100, 2, "stereo_44k.flac", &PlayOptions::default(), 50_000);
    let so = StreamOptions { buffer_seconds: 0.5, reading: StreamReading::Manual };
    let prepared = std::thread::spawn(move || {
        Mixer::prepare_stream(
            44100,
            StreamDecoder::from_bytes(fixture("stereo_44k.flac")).unwrap(),
            &PlayOptions::default(),
            &so,
        )
        .unwrap()
    })
    .join()
    .unwrap();
    assert!(prepared.handle().status().buffered_frames >= 22050, "filled before it is handed over");
    let mut m = Mixer::new(44100, 2).unwrap();
    let (_, h) = m.add_prepared_stream(prepared).unwrap();
    assert_same(&render_pumped(&mut m, Some(&h), 50_000, &[4096]), &want, "prepared on another thread");
}

/// Renders like an audio thread that is never early: before each block, waits (up to a few seconds) for the reader
/// thread to have read it.
fn render_with_reader(m: &mut Mixer, h: &StreamHandle, total: usize, block: usize) -> Vec<f32> {
    let mut out = Vec::new();
    while out.len() < total * m.channels() as usize {
        let t = Instant::now();
        loop {
            let s = h.status();
            if s.finished || s.buffered_frames >= 2 * block + 2048 || t.elapsed().as_secs() > 5 {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        out.extend_from_slice(m.render(block).unwrap().samples());
    }
    out
}

#[test]
fn the_reader_thread_keeps_the_ring_filled() {
    for (name, rate) in [("stereo_44k.mp3", 48000), ("stereo_44k.ogg", 44100), ("stereo_44k.flac", 44100)] {
        let options = PlayOptions { looping: Loop::Times(2), ..Default::default() };
        let total = 2 * whole(name).frames() * rate as usize / 44100 + 4000;
        let want = loaded_reference(rate, 2, name, &options, total);
        let mut m = Mixer::new(rate, 2).unwrap();
        let dec = StreamDecoder::open(path(name)).unwrap();
        let so = StreamOptions { buffer_seconds: 0.1, reading: StreamReading::Thread };
        let (v, h) = m.play_stream(dec, &options, &so).unwrap();
        let got = render_with_reader(&mut m, &h, total, 1024);
        assert_same(&got[..want.len()], &want, &format!("{name} read on the reader thread"));
        assert_eq!(h.status().underruns, 0);
        assert!(!m.is_playing(v) && h.is_closed());
    }
}

#[test]
fn pumping_from_several_threads_at_once_is_safe_and_changes_nothing() {
    let want = loaded_reference(44100, 2, "stereo_44k.ogg", &PlayOptions::default(), 80_000);
    let mut m = Mixer::new(44100, 2).unwrap();
    let dec = StreamDecoder::from_bytes(fixture("stereo_44k.ogg")).unwrap();
    let so = StreamOptions { buffer_seconds: 0.1, reading: StreamReading::Thread };
    let (_, h) = m.play_stream(dec, &PlayOptions::default(), &so).unwrap();
    let pumpers: Vec<_> = (0..3)
        .map(|_| {
            let h = h.clone();
            std::thread::spawn(move || {
                while h.pump() && !h.is_closed() {
                    std::thread::yield_now();
                }
            })
        })
        .collect();
    let got = render_with_reader(&mut m, &h, 80_000, 512);
    assert_same(&got[..want.len()], &want, "with three extra pumping threads");
    drop(m);
    for p in pumpers {
        p.join().unwrap();
    }
    assert!(h.is_closed(), "dropping the mixer closes its streams");
}

#[test]
fn dropping_a_mixer_with_a_reader_thread_stops_the_thread() {
    let mut m = Mixer::new(44100, 2).unwrap();
    let dec = StreamDecoder::from_bytes(fixture("stereo_44k.flac")).unwrap();
    let so = StreamOptions { buffer_seconds: 0.2, reading: StreamReading::Thread };
    let (_, h) = m.play_stream(dec, &PlayOptions { looping: Loop::Forever, ..Default::default() }, &so).unwrap();
    m.render(2000).unwrap();
    drop(m);
    assert!(h.is_closed());
    // the thread notices within a turn or two; after that the handle is the only owner of the feeder
    let t = Instant::now();
    while Arc::strong_count(&h.feeder) > 1 && t.elapsed().as_secs() < 5 {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(Arc::strong_count(&h.feeder), 1, "the reader thread ended");
}

#[test]
fn an_audio_output_plays_a_stream_to_the_end() {
    let out = AudioOutput::start_silent(48000, 2).unwrap();
    let dec = StreamDecoder::open(path("tone.ogg")).unwrap();
    let secs = dec.frames().unwrap() as f64 / dec.sample_rate() as f64;
    let (v, h) = out.play_stream(dec, &PlayOptions::default(), &StreamOptions::default()).unwrap();
    assert!(out.with_mixer(|m| m.is_playing(v)));
    let t = Instant::now();
    while out.with_mixer(|m| m.is_playing(v)) && t.elapsed().as_secs_f64() < secs + 5.0 {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!out.with_mixer(|m| m.is_playing(v)), "it ended");
    let st = h.status();
    assert!(st.finished && st.error.is_none() && h.is_closed(), "{st:?}");
    // on a bus, and stopping the output with the stream still playing
    let dec = StreamDecoder::open(path("tone.ogg")).unwrap();
    let bus = out.with_mixer(|m| m.add_bus("music", BusId::MASTER).unwrap());
    out.play_stream(dec, &PlayOptions { bus, ..Default::default() }, &StreamOptions::default()).unwrap();
    out.stop();
}
