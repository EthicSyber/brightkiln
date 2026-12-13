//! The audio C ABI: same results as the Rust API, and misuse (null, freed, wrong-kind handles, threads) reported, not crashed.
#![cfg(feature = "audio")]

use brightkiln::audio::effects::{Distortion, Effect, Filter, Reverb, Shape};
use brightkiln::audio::mixer::{EffectTarget, Loop, Mixer, PlayOptions};
use brightkiln::audio::soundboard::{PadSpec, Soundboard};
use brightkiln::audio::synth::{self, Waveform};
use brightkiln::audio::{wav, AudioBuffer};
use brightkiln::*;
use proptest::prelude::*;
use std::ptr::{null, null_mut};

fn last_error() -> String {
    let mut buf = vec![0u8; 512];
    let n = unsafe { bk_last_error_message(buf.as_mut_ptr(), buf.len()) };
    String::from_utf8_lossy(&buf[..n.min(buf.len())]).into_owned()
}

unsafe fn samples(b: *const BkAudioBuffer) -> Vec<f32> {
    let (mut rate, mut ch, mut frames) = (0u32, 0u16, 0usize);
    assert_eq!(bk_audio_buffer_info(b, &mut rate, &mut ch, &mut frames), BK_OK);
    let mut v = vec![0f32; frames * ch as usize];
    let mut n = 0usize;
    assert_eq!(bk_audio_buffer_read(b, 0, v.as_mut_ptr(), v.len(), &mut n), BK_OK);
    assert_eq!(n, v.len());
    v
}

unsafe fn tone_c(freq: f64, secs: f64, rate: u32) -> *mut BkAudioBuffer {
    let mut b = null_mut();
    assert_eq!(bk_audio_tone(BK_WAVE_SINE, 0.5, freq, secs, rate, 0.5, &mut b), BK_OK);
    b
}

#[test]
fn synthesis_matches_rust_bit_for_bit() {
    unsafe {
        let b = tone_c(440.0, 0.1, 48_000);
        let r = synth::tone(Waveform::Sine, 440.0, 0.1, 48_000, 0.5).unwrap();
        assert_eq!(samples(b), r.samples());
        bk_audio_buffer_free(b);

        let mut n = null_mut();
        assert_eq!(bk_audio_noise(BK_NOISE_PINK, 0.05, 22_050, 0.8, 7, &mut n), BK_OK);
        let r = synth::noise(synth::NoiseKind::Pink, 0.05, 22_050, 0.8, 7).unwrap();
        assert_eq!(samples(n), r.samples());
        assert_eq!(bk_audio_buffer_envelope(n, 0.01, 0.01, 0.5, 0.01), BK_OK);
        let mut r = r;
        synth::Adsr { attack: 0.01, decay: 0.01, sustain: 0.5, release: 0.01 }.apply(&mut r).unwrap();
        assert_eq!(samples(n), r.samples());
        bk_audio_buffer_free(n);

        let mut hz = 0.0;
        let name = "C#3";
        assert_eq!(bk_audio_note_frequency(name.as_ptr() as _, name.len(), &mut hz), BK_OK);
        assert_eq!(hz, synth::note_frequency("C#3").unwrap());
        assert_eq!(bk_audio_note_frequency("H9".as_ptr() as _, 2, &mut hz), BK_ERR_INVALID);
        assert!(last_error().contains("not a note name"), "{}", last_error());
    }
}

#[test]
fn wav_round_trip_matches_rust() {
    unsafe {
        let b = tone_c(1000.0, 0.02, 44_100);
        let (mut p, mut len) = (null_mut(), 0usize);
        assert_eq!(bk_audio_encode_wav(b, BK_WAV_PCM24, &mut p, &mut len), BK_OK);
        let bytes = std::slice::from_raw_parts(p, len).to_vec();
        bk_buffer_free(p, len);
        let r = synth::tone(Waveform::Sine, 1000.0, 0.02, 44_100, 0.5).unwrap();
        assert_eq!(bytes, wav::encode_wav(&r, wav::WavFormat::Pcm24).unwrap());
        let mut d = null_mut();
        assert_eq!(bk_audio_decode(bytes.as_ptr(), bytes.len(), &mut d), BK_OK);
        assert_eq!(samples(d), wav::decode_wav(&bytes).unwrap().samples());
        let mut name = [0u8; 8];
        assert_eq!(bk_audio_detect_format(bytes.as_ptr(), bytes.len(), name.as_mut_ptr(), 8), 3);
        assert_eq!(&name[..3], b"wav");
        assert_eq!(bk_audio_encode_wav(b, 9, &mut p, &mut len), BK_ERR_INVALID);
        assert_eq!(bk_audio_decode(b"nonsense".as_ptr(), 8, &mut d), BK_ERR_DECODE);
        let missing = "/nonexistent/x.wav";
        assert_eq!(bk_audio_decode_file(missing.as_ptr() as _, missing.len(), &mut d), BK_ERR_IO);
        bk_audio_buffer_free(b);
    }
}

#[test]
fn mixer_with_buses_and_effects_matches_rust() {
    unsafe {
        let sound = synth::tone(Waveform::Saw, 220.0, 0.3, 48_000, 0.6).unwrap();
        let tone = {
            let mut t = null_mut();
            assert_eq!(
                bk_audio_buffer_from_samples(48_000, 1, sound.samples().as_ptr(), sound.samples().len(), &mut t),
                BK_OK
            );
            t
        };
        // the C side
        let mut m = null_mut();
        assert_eq!(bk_mixer_new(48_000, 2, &mut m), BK_OK);
        let mut sid = 0u64;
        assert_eq!(bk_mixer_load(m, tone, &mut sid), BK_OK);
        assert_ne!(sid, 0);
        let mut bus = 0u32;
        assert_eq!(bk_mixer_add_bus(m, "sfx".as_ptr() as _, 3, BK_BUS_MASTER, &mut bus), BK_OK);
        assert_eq!(bk_mixer_set_bus_volume(m, bus, 0.7), BK_OK);
        let mut fx: BkEffect = std::mem::zeroed();
        assert_eq!(bk_effect_default(BK_EFFECT_FILTER, &mut fx), BK_OK);
        fx.freq_hz = 900.0;
        let mut fid = 0u64;
        assert_eq!(bk_mixer_add_effect(m, BK_TARGET_BUS, bus as u64, usize::MAX, &fx, &mut fid), BK_OK);
        assert_eq!(bk_effect_default(BK_EFFECT_REVERB, &mut fx), BK_OK);
        let mut rid = 0u64;
        assert_eq!(bk_mixer_add_effect(m, BK_TARGET_BUS, 0, 0, &fx, &mut rid), BK_OK);
        assert_eq!(bk_mixer_set_limiter(m, 1, 0.9, 0.05), BK_OK);
        let mut o: BkPlayOptions = std::mem::zeroed();
        assert_eq!(bk_play_options_default(&mut o), BK_OK);
        o.bus = bus;
        o.pan = -0.3;
        o.pitch = 1.5;
        o.loops = 3;
        let mut v = 0u64;
        assert_eq!(bk_mixer_play(m, sid, &o, &mut v), BK_OK);
        let mut out = null_mut();
        assert_eq!(bk_mixer_render(m, 9_000, &mut out), BK_OK);
        let mut tail = vec![0f32; 2 * 3000];
        assert_eq!(bk_mixer_render_into(m, tail.as_mut_ptr(), tail.len()), BK_OK);

        // the Rust side
        let mut r = Mixer::new(48_000, 2).unwrap();
        let rs = r.load(&sound).unwrap();
        let rb = r.add_bus("sfx", brightkiln::audio::mixer::BusId::MASTER).unwrap();
        r.set_bus_volume(rb, 0.7).unwrap();
        r.add_effect(EffectTarget::Bus(rb), Filter::low_pass(900.0)).unwrap();
        r.insert_effect(EffectTarget::Bus(brightkiln::audio::mixer::BusId::MASTER), 0, Reverb::default()).unwrap();
        r.set_limiter(true, 0.9, 0.05).unwrap();
        let opts = PlayOptions { bus: rb, pan: -0.3, pitch: 1.5, looping: Loop::Times(3), ..PlayOptions::default() };
        r.play(rs, &opts).unwrap();
        let expect = r.render(9_000).unwrap();
        let expect_tail = r.render(3000).unwrap();

        assert_eq!(samples(out), expect.samples());
        assert_eq!(tail, expect_tail.samples());
        assert!(expect.peak() > 0.05);

        // reading an effect back
        let mut got: BkEffect = std::mem::zeroed();
        assert_eq!(bk_mixer_get_effect(m, fid, &mut got, null_mut(), 0), 1);
        assert_eq!((got.kind, got.filter_kind, got.freq_hz), (BK_EFFECT_FILTER, BK_FILTER_LOW_PASS, 900.0));
        let mut ids = [0u64; 4];
        let mut n = 0usize;
        assert_eq!(bk_mixer_effects(m, BK_TARGET_BUS, 0, ids.as_mut_ptr(), 4, &mut n), BK_OK);
        assert_eq!((n, ids[0]), (1, rid));
        // a filter cannot become a reverb
        assert_eq!(bk_mixer_set_effect(m, fid, &fx), BK_ERR_INVALID);
        assert!(last_error().contains("filter"), "{}", last_error());
        assert_eq!(bk_mixer_remove_effect(m, fid), 1);
        assert_eq!(bk_mixer_remove_effect(m, fid), 0);
        for b in [tone, out] {
            assert_eq!(bk_audio_buffer_free(b), BK_OK);
        }
        assert_eq!(bk_mixer_free(m), BK_OK);
    }
}

#[test]
fn distortion_curve_round_trips() {
    unsafe {
        let mut m = null_mut();
        assert_eq!(bk_mixer_new(44_100, 1, &mut m), BK_OK);
        let curve = [-1.0f32, -0.2, 0.0, 0.2, 1.0];
        let mut fx: BkEffect = std::mem::zeroed();
        bk_effect_default(BK_EFFECT_DISTORTION, &mut fx);
        fx.shape = BK_SHAPE_CURVE;
        fx.curve = curve.as_ptr();
        fx.curve_len = curve.len();
        let mut id = 0u64;
        assert_eq!(bk_mixer_add_effect(m, BK_TARGET_BUS, 0, usize::MAX, &fx, &mut id), BK_OK);
        let mut got: BkEffect = std::mem::zeroed();
        let mut back = [0f32; 8];
        assert_eq!(bk_mixer_get_effect(m, id, &mut got, back.as_mut_ptr(), back.len()), 1);
        assert_eq!((got.shape, got.curve_len), (BK_SHAPE_CURVE, 5));
        assert!(got.curve.is_null());
        assert_eq!(&back[..5], &curve);
        // the same through Rust
        let mut r = Mixer::new(44_100, 1).unwrap();
        let rid = r
            .add_effect(
                EffectTarget::Bus(brightkiln::audio::mixer::BusId::MASTER),
                Distortion { shape: Shape::Curve(curve.to_vec()), ..Distortion::default() },
            )
            .unwrap();
        assert!(matches!(r.effect(rid), Some(Effect::Distortion(_))));
        fx.curve = null();
        assert_eq!(bk_mixer_add_effect(m, BK_TARGET_BUS, 0, 0, &fx, &mut id), BK_ERR_NULL);
        bk_mixer_free(m);
    }
}

#[test]
fn soundboard_matches_rust() {
    unsafe {
        let snd = synth::tone(Waveform::Square, 330.0, 0.2, 48_000, 0.4).unwrap();
        let mut b = null_mut();
        assert_eq!(bk_audio_buffer_from_samples(48_000, 1, snd.samples().as_ptr(), snd.samples().len(), &mut b), BK_OK);
        let mut m = null_mut();
        bk_mixer_new(48_000, 2, &mut m);
        let mut board = null_mut();
        assert_eq!(bk_sound_board_new(m, "kit".as_ptr() as _, 3, &mut board), BK_OK);
        let mut pad: BkPad = std::mem::zeroed();
        assert_eq!(bk_pad_default("kick".as_ptr() as _, 4, &mut pad), BK_OK);
        pad.has_key = 1;
        pad.key = 32;
        pad.pitch_semitones = 7.0;
        pad.pan = 0.25;
        let mut idx = 99usize;
        assert_eq!(bk_sound_board_add_pad(board, &pad, b, &mut idx), BK_OK);
        assert_eq!(idx, 0);
        let mut pressed = [0usize; 4];
        let mut n = 0usize;
        assert_eq!(bk_sound_board_press_key(board, 32, pressed.as_mut_ptr(), 4, &mut n), BK_OK);
        assert_eq!((n, pressed[0]), (1, 0));
        assert_eq!(bk_sound_board_is_active(board, 0), 1);
        let mut out = null_mut();
        assert_eq!(bk_mixer_render(m, 4800, &mut out), BK_OK);

        let mut rm = Mixer::new(48_000, 2).unwrap();
        let mut rb = Soundboard::new("kit");
        let mut spec = PadSpec::new("kick");
        spec.key = Some(32);
        spec.pitch_semitones = 7.0;
        spec.pan = 0.25;
        rb.add_pad(&mut rm, spec, Some(&snd)).unwrap();
        rb.press_key(&mut rm, 32);
        assert_eq!(samples(out), rm.render(4800).unwrap().samples());

        let (mut json, mut len) = (null_mut(), 0usize);
        assert_eq!(bk_sound_board_to_json(board, &mut json, &mut len), BK_OK);
        let text = String::from_utf8(std::slice::from_raw_parts(json, len).to_vec()).unwrap();
        bk_buffer_free(json, len);
        assert_eq!(text, rb.layout(&rm).to_json());

        let mut back: BkPad = std::mem::zeroed();
        assert_eq!(bk_sound_board_get_pad(board, 0, &mut back), BK_OK);
        assert_eq!(&back.name[..5], b"kick\0");
        back.mode = 7;
        assert_eq!(bk_sound_board_set_pad(board, 0, &back), BK_ERR_INVALID);
        back.mode = BK_PAD_HOLD;
        back.name = [b'x'; 65]; // no terminator
        assert_eq!(bk_sound_board_set_pad(board, 0, &back), BK_ERR_INVALID);
        assert!(last_error().contains("zero-terminated"));
        assert_eq!(bk_sound_board_get_pad(board, 5, &mut back), BK_ERR_INVALID);

        // the board keeps its mixer alive after the mixer handle is freed
        assert_eq!(bk_mixer_free(m), BK_OK);
        assert_eq!(bk_sound_board_press(board, 0, null_mut()), 1);
        assert_eq!(bk_sound_board_free(board), BK_OK);
        bk_audio_buffer_free(b);
        bk_audio_buffer_free(out);
    }
}

#[test]
fn null_freed_and_wrong_kind_handles_are_reported() {
    unsafe {
        let mut x = 0u64;
        assert_eq!(bk_mixer_play(null_mut(), 1, null(), &mut x), BK_ERR_NULL);
        assert_eq!(bk_audio_buffer_info(null(), null_mut(), null_mut(), null_mut()), BK_ERR_NULL);
        assert_eq!(bk_sound_board_press(null_mut(), 0, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_audio_output_status(null(), &mut BkOutputStatus::default()), BK_ERR_NULL);
        // freeing null is allowed, like free(NULL)
        assert_eq!(bk_audio_buffer_free(null_mut()), BK_OK);
        assert_eq!(bk_mixer_free(null_mut()), BK_OK);

        let b = tone_c(100.0, 0.01, 8000);
        assert_eq!(bk_audio_buffer_free(b), BK_OK);
        assert_eq!(bk_audio_buffer_free(b), BK_ERR_HANDLE);
        assert!(last_error().contains("freed"), "{}", last_error());
        assert_eq!(bk_audio_buffer_gain(b, 2.0), BK_ERR_HANDLE);

        // a mixer handle passed where a buffer is wanted (C would need a cast; Python would not)
        let mut m = null_mut();
        bk_mixer_new(8000, 1, &mut m);
        assert_eq!(bk_audio_buffer_gain(m as *mut BkAudioBuffer, 2.0), BK_ERR_HANDLE);
        assert!(last_error().contains("a mixer, not an audio buffer"), "{}", last_error());
        assert_eq!(bk_audio_buffer_free(m as *mut BkAudioBuffer), BK_ERR_HANDLE);
        // made-up handle values
        assert_eq!(bk_mixer_stop_all(0xdead_beef as *mut BkMixer, 0), BK_ERR_HANDLE);
        assert_eq!(bk_mixer_stop_all(usize::MAX as *mut BkMixer, 0), BK_ERR_HANDLE);
        // stale and made-up ids are "not found", never a crash
        for id in [0u64, 1, u64::MAX, 0x1234_5678_9abc] {
            assert_eq!(bk_mixer_is_playing(m, id), 0);
            assert_eq!(bk_mixer_stop(m, id, 10), 0);
            assert_eq!(bk_mixer_unload(m, id), 0);
            assert_eq!(bk_mixer_remove_effect(m, id), 0);
            assert_eq!(bk_mixer_play(m, id, null(), &mut x), BK_ERR_INVALID);
        }
        // null output pointers
        assert_eq!(bk_mixer_new(8000, 1, null_mut()), BK_ERR_NULL);
        assert_eq!(bk_mixer_load(m, null(), null_mut()), BK_ERR_NULL);
        assert_eq!(bk_mixer_free(m), BK_OK);
        assert_eq!(bk_mixer_free(m), BK_ERR_HANDLE);
    }
}

#[test]
fn handles_can_be_shared_between_threads() {
    unsafe {
        let mut m = null_mut();
        bk_mixer_new(48_000, 2, &mut m);
        let t = tone_c(440.0, 0.05, 48_000);
        let mut sid = 0u64;
        bk_mixer_load(m, t, &mut sid);
        let (mh, th) = (m as usize, t as usize);
        // Several threads play, render, read and change the same mixer and buffer at once. Each call locks its object.
        let workers: Vec<_> = (0..4)
            .map(|k| {
                std::thread::spawn(move || {
                    let (m, t) = (mh as *mut BkMixer, th as *mut BkAudioBuffer);
                    let mut block = vec![0f32; 512];
                    for i in 0..200 {
                        let mut v = 0u64;
                        let r = bk_mixer_play(m, sid, null(), &mut v);
                        assert!(r == BK_OK || r == BK_ERR_INVALID);
                        assert_eq!(bk_mixer_render_into(m, block.as_mut_ptr(), block.len()), BK_OK);
                        let mut evs = [BkMixerEvent { kind: 0, voice: 0 }; 8];
                        let mut n = 0usize;
                        assert_eq!(bk_mixer_take_events(m, evs.as_mut_ptr(), 8, &mut n), BK_OK);
                        if k == 0 && i % 10 == 0 {
                            assert_eq!(bk_audio_buffer_gain(t, 1.0), BK_OK);
                        }
                        let mut s = null_mut();
                        assert_eq!(bk_audio_buffer_slice(t, 0, 10, &mut s), BK_OK);
                        assert_eq!(bk_audio_buffer_free(s), BK_OK);
                    }
                })
            })
            .collect();
        for w in workers {
            w.join().unwrap();
        }
        // A handle freed on one thread is reported on another; each thread has its own error message.
        let freer = std::thread::spawn(move || bk_audio_buffer_free(th as *mut BkAudioBuffer));
        assert_eq!(freer.join().unwrap(), BK_OK);
        assert_eq!(bk_audio_buffer_gain(t, 1.0), BK_ERR_HANDLE);
        let msg = last_error();
        let other = std::thread::spawn(|| {
            let mut hz = 0.0;
            assert_eq!(bk_audio_note_frequency("Q".as_ptr() as _, 1, &mut hz), BK_ERR_INVALID);
            last_error()
        })
        .join()
        .unwrap();
        assert!(other.contains("note"));
        assert_eq!(last_error(), msg, "another thread's failure must not change this thread's message");
        bk_mixer_free(m);
    }
}

#[test]
fn freeing_on_one_thread_while_another_renders_is_safe() {
    unsafe {
        for _ in 0..20 {
            let mut m = null_mut();
            bk_mixer_new(48_000, 2, &mut m);
            let mh = m as usize;
            let renderer = std::thread::spawn(move || {
                let mut block = vec![0f32; 4096];
                let mut ok = 0;
                for _ in 0..50 {
                    match bk_mixer_render_into(mh as *mut BkMixer, block.as_mut_ptr(), block.len()) {
                        BK_OK => ok += 1,
                        BK_ERR_HANDLE => break,
                        other => panic!("unexpected {other}"),
                    }
                }
                ok
            });
            std::thread::yield_now();
            assert_eq!(bk_mixer_free(m), BK_OK);
            renderer.join().unwrap();
        }
    }
}

#[test]
fn silent_output_runs_and_its_mixer_outlives_it() {
    unsafe {
        let mut o = null_mut();
        assert_eq!(bk_audio_output_start_silent(48_000, 2, &mut o), BK_OK);
        let (mut rate, mut ch) = (0u32, 0u16);
        assert_eq!(bk_audio_output_info(o, &mut rate, &mut ch), BK_OK);
        assert_eq!((rate, ch), (48_000, 2));
        let mut m = null_mut();
        assert_eq!(bk_audio_output_mixer(o, &mut m), BK_OK);
        let t = tone_c(440.0, 0.05, 22_050);
        let mut sid = 0u64;
        let mut v = 0u64;
        assert_eq!(bk_mixer_load(m, t, &mut sid), BK_OK);
        assert_eq!(bk_mixer_play(m, sid, null(), &mut v), BK_OK);
        let mut st = BkOutputStatus::default();
        let start = std::time::Instant::now();
        while bk_mixer_is_playing(m, v) == 1 && start.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(bk_mixer_is_playing(m, v), 0, "the audio thread played the sound to its end");
        assert_eq!(bk_audio_output_status(o, &mut st), BK_OK);
        assert!(st.callbacks > 0 && st.frames > 0 && st.panics == 0);
        assert_eq!(bk_audio_output_free(o), BK_OK);
        // freeing stops the audio thread: the mixer is no longer pulled
        let mut before = 0u64;
        bk_mixer_info(m, null_mut(), null_mut(), &mut before);
        std::thread::sleep(std::time::Duration::from_millis(100));
        let mut after = 0u64;
        bk_mixer_info(m, null_mut(), null_mut(), &mut after);
        assert_eq!(before, after, "the output kept running after it was freed");
        assert_eq!(bk_audio_output_free(o), BK_ERR_HANDLE);
        assert_eq!(bk_audio_output_status(o, &mut st), BK_ERR_HANDLE);
        // the mixer handle still works; nothing pulls blocks now
        let mut out = null_mut();
        assert_eq!(bk_mixer_render(m, 100, &mut out), BK_OK);
        bk_audio_buffer_free(out);
        bk_mixer_free(m);
        bk_audio_buffer_free(t);
    }
}

#[test]
fn events_that_do_not_fit_wait_for_the_next_call() {
    unsafe {
        let mut m = null_mut();
        bk_mixer_new(8000, 1, &mut m);
        let t = tone_c(100.0, 0.01, 8000);
        let mut sid = 0u64;
        bk_mixer_load(m, t, &mut sid);
        let mut voices = Vec::new();
        for _ in 0..5 {
            let mut v = 0u64;
            bk_mixer_play(m, sid, null(), &mut v);
            voices.push(v);
        }
        let mut out = null_mut();
        bk_mixer_render(m, 1000, &mut out);
        let mut evs = [BkMixerEvent { kind: 0, voice: 0 }; 2];
        let mut got = Vec::new();
        loop {
            let mut n = 0usize;
            assert_eq!(bk_mixer_take_events(m, evs.as_mut_ptr(), 2, &mut n), BK_OK);
            if n == 0 {
                break;
            }
            got.extend(evs[..n].iter().map(|e| (e.kind, e.voice)));
        }
        let want: Vec<_> = voices.iter().map(|&v| (BK_MIXER_EVENT_FINISHED, v)).collect();
        let mut got_sorted = got.clone();
        got_sorted.sort();
        let mut want_sorted = want.clone();
        want_sorted.sort();
        assert_eq!(got_sorted, want_sorted);
        bk_audio_buffer_free(out);
        bk_audio_buffer_free(t);
        bk_mixer_free(m);
    }
}

#[test]
fn freed_handles_stay_freed() {
    // Other tests run in parallel and make handles too, so this checks this test's own balance only.
    unsafe {
        let before_mine: Vec<*mut BkAudioBuffer> = (0..10).map(|_| tone_c(200.0, 0.01, 8000)).collect();
        for b in &before_mine {
            assert_eq!(bk_audio_buffer_free(*b), BK_OK);
        }
        for b in &before_mine {
            assert_eq!(bk_audio_buffer_free(*b), BK_ERR_HANDLE);
        }
        let _ = bk_audio_live_handles();
    }
}

#[test]
fn stale_voice_ids_do_not_reach_the_voice_that_reused_the_slot() {
    unsafe {
        let mut m = null_mut();
        bk_mixer_new(8000, 1, &mut m);
        let t = tone_c(100.0, 0.05, 8000);
        let mut sid = 0u64;
        bk_mixer_load(m, t, &mut sid);
        let (mut old, mut new) = (0u64, 0u64);
        assert_eq!(bk_mixer_play(m, sid, null(), &mut old), BK_OK);
        assert_eq!(bk_mixer_stop(m, old, 0), 1);
        let mut out = null_mut();
        bk_mixer_render(m, 10, &mut out);
        bk_audio_buffer_free(out);
        assert_eq!(bk_mixer_play(m, sid, null(), &mut new), BK_OK);
        assert_ne!(old, new, "a reused slot gets a new id");
        assert_eq!(bk_mixer_is_playing(m, old), 0);
        assert_eq!(bk_mixer_stop(m, old, 0), 0, "the old id must not stop the new voice");
        assert_eq!(bk_mixer_is_playing(m, new), 1);
        bk_audio_buffer_free(t);
        bk_mixer_free(m);
    }
}

#[test]
fn loops_zero_repeats_until_stopped_and_one_plays_once() {
    unsafe {
        let mut m = null_mut();
        bk_mixer_new(8000, 1, &mut m);
        let t = tone_c(100.0, 0.01, 8000); // 80 frames
        let mut sid = 0u64;
        bk_mixer_load(m, t, &mut sid);
        let mut o: BkPlayOptions = std::mem::zeroed();
        bk_play_options_default(&mut o);
        let (mut once, mut forever) = (0u64, 0u64);
        bk_mixer_play(m, sid, &o, &mut once);
        o.loops = 0;
        bk_mixer_play(m, sid, &o, &mut forever);
        let mut out = null_mut();
        bk_mixer_render(m, 8000, &mut out);
        bk_audio_buffer_free(out);
        assert_eq!(bk_mixer_is_playing(m, once), 0);
        assert_eq!(bk_mixer_is_playing(m, forever), 1);
        bk_audio_buffer_free(t);
        bk_mixer_free(m);
    }
}

#[test]
fn reading_from_an_offset() {
    unsafe {
        let t = tone_c(300.0, 0.01, 8000);
        let all = samples(t);
        let mut part = [0f32; 10];
        let mut n = 0usize;
        assert_eq!(bk_audio_buffer_read(t, 30, part.as_mut_ptr(), 10, &mut n), BK_OK);
        assert_eq!((n, &part[..]), (10, &all[30..40]));
        assert_eq!(bk_audio_buffer_read(t, all.len() - 3, part.as_mut_ptr(), 10, &mut n), BK_OK);
        assert_eq!((n, &part[..3]), (3, &all[all.len() - 3..]));
        assert_eq!(bk_audio_buffer_read(t, all.len() + 1, part.as_mut_ptr(), 10, &mut n), BK_ERR_INVALID);
        bk_audio_buffer_free(t);
    }
}

#[derive(Debug, Clone)]
enum Op {
    Play(u8),
    Stop(u8, u16),
    Render(u16),
    Unload(u8),
    Load,
    Free(u8),
    Volume(u8, f32),
    Effect(u8, i32),
    Raw(u64),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        any::<u8>().prop_map(Op::Play),
        (any::<u8>(), any::<u16>()).prop_map(|(a, b)| Op::Stop(a, b)),
        (0u16..4000).prop_map(Op::Render),
        any::<u8>().prop_map(Op::Unload),
        Just(Op::Load),
        any::<u8>().prop_map(Op::Free),
        (any::<u8>(), any::<f32>()).prop_map(|(a, b)| Op::Volume(a, b)),
        (any::<u8>(), -2i32..9).prop_map(|(a, b)| Op::Effect(a, b)),
        any::<u64>().prop_map(Op::Raw),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// Random sequences of calls, with live, stale and made-up ids and handles, never crash or report a panic.
    #[test]
    fn random_call_sequences_never_panic(ops in proptest::collection::vec(op(), 1..60)) {
        unsafe {
            let mut m = null_mut();
            bk_mixer_new(8000, 2, &mut m);
            let mut bufs = vec![tone_c(300.0, 0.02, 11_025)];
            let mut sounds: Vec<u64> = Vec::new();
            let mut voices: Vec<u64> = vec![0];
            let pick = |v: &Vec<u64>, i: u8| if v.is_empty() { i as u64 } else { v[i as usize % v.len()] };
            for o in ops {
                let r = match o {
                    Op::Play(i) => { let mut v = 0; let r = bk_mixer_play(m, pick(&sounds, i), null(), &mut v); if r == BK_OK { voices.push(v) } r }
                    Op::Stop(i, f) => bk_mixer_stop(m, pick(&voices, i), f as usize),
                    Op::Render(n) => { let mut b = null_mut(); let r = bk_mixer_render(m, n as usize, &mut b); bk_audio_buffer_free(b); r }
                    Op::Unload(i) => bk_mixer_unload(m, pick(&sounds, i)),
                    Op::Load => { let mut s = 0; let r = bk_mixer_load(m, *bufs.last().unwrap(), &mut s); if r == BK_OK { sounds.push(s) } r }
                    Op::Free(i) => { let b = bufs[i as usize % bufs.len()]; let r = bk_audio_buffer_free(b); bufs.push(tone_c(200.0, 0.01, 8000)); r }
                    Op::Volume(i, v) => bk_mixer_set_volume(m, pick(&voices, i), v),
                    Op::Effect(i, k) => {
                        let mut fx: BkEffect = std::mem::zeroed();
                        bk_effect_default(BK_EFFECT_DELAY, &mut fx);
                        fx.kind = k;
                        let mut id = 0;
                        bk_mixer_add_effect(m, BK_TARGET_VOICE, pick(&voices, i), 0, &fx, &mut id)
                    }
                    Op::Raw(h) => bk_mixer_stop_all(h as usize as *mut BkMixer, 0),
                };
                prop_assert!(r != BK_ERR_PANIC, "panic: {}", last_error());
                prop_assert!(r >= BK_ERR_IO, "unexpected code {}", r);
            }
            for b in bufs { bk_audio_buffer_free(b); }
            prop_assert_eq!(bk_mixer_free(m), BK_OK);
        }
    }
}

#[test]
fn all_c_paths_agree_with_buffer_methods() {
    unsafe {
        let r = synth::tone(Waveform::Triangle, 300.0, 0.05, 16_000, 0.9).unwrap();
        let mut b = null_mut();
        bk_audio_buffer_from_samples(16_000, 1, r.samples().as_ptr(), r.samples().len(), &mut b);
        let mut rr = r.clone();
        assert_eq!(bk_audio_buffer_gain_db(b, -6.0), BK_OK);
        rr.gain_db(-6.0).unwrap();
        assert_eq!(bk_audio_buffer_fade_in(b, 100), BK_OK);
        rr.fade_in(100);
        assert_eq!(bk_audio_buffer_reverse(b), BK_OK);
        rr.reverse();
        let mut f = 0f32;
        assert_eq!(bk_audio_buffer_normalize(b, 0.5, &mut f), BK_OK);
        assert_eq!(f, rr.normalize(0.5).unwrap());
        assert_eq!(bk_audio_buffer_append(b, b), BK_OK, "appending a buffer to itself");
        let copy = rr.clone();
        rr.append(&copy).unwrap();
        assert_eq!(samples(b), rr.samples());
        let mut s = null_mut();
        assert_eq!(bk_audio_buffer_resample(b, 44_100, &mut s), BK_OK);
        assert_eq!(samples(s), rr.resampled(44_100).unwrap().samples());
        let mut st = null_mut();
        assert_eq!(bk_audio_buffer_to_channels(s, 2, &mut st), BK_OK);
        let mut i16s = vec![0i16; 64];
        let mut n = 0usize;
        assert_eq!(bk_audio_buffer_read_i16(st, 2, i16s.as_mut_ptr(), 64, &mut n), BK_OK);
        let want = rr.resampled(44_100).unwrap().to_channels(2).unwrap().to_i16();
        assert_eq!(&i16s[..n], &want[2..66]);
        assert_eq!(bk_audio_buffer_read_i16(st, usize::MAX, i16s.as_mut_ptr(), 64, &mut n), BK_ERR_INVALID);
        let (mut peak, mut rms) = (0f32, 0f32);
        assert_eq!(bk_audio_buffer_level(b, &mut peak, &mut rms), BK_OK);
        assert_eq!((peak, rms), (rr.peak(), rr.rms()));
        for h in [b, s, st] {
            bk_audio_buffer_free(h);
        }
        let _ = AudioBuffer::new(8000, 1);
    }
}

// ------------------------------------------------------------------ streams

mod streams {
    use super::last_error;
    use brightkiln::audio::mixer::{Mixer, PlayOptions};
    use brightkiln::audio::stream::{StreamDecoder, StreamOptions, StreamReading};
    use brightkiln::*;
    use std::ptr::{null, null_mut};

    fn asset(name: &str) -> String {
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/").to_string() + name
    }

    unsafe fn open(name: &str) -> *mut BkAudioStream {
        let p = asset(name);
        let mut s = null_mut();
        assert_eq!(bk_audio_stream_open(p.as_ptr() as _, p.len(), &mut s), BK_OK, "{}", last_error());
        s
    }

    unsafe fn status(s: *const BkAudioStream) -> BkStreamStatus {
        let mut st = BkStreamStatus::default();
        assert_eq!(bk_audio_stream_status(s, &mut st), BK_OK, "{}", last_error());
        st
    }

    unsafe fn error_text(s: *const BkAudioStream) -> String {
        let mut n = 0usize;
        assert_eq!(bk_audio_stream_error(s, null_mut(), 0, &mut n), BK_OK);
        let mut b = vec![0u8; n];
        assert_eq!(bk_audio_stream_error(s, b.as_mut_ptr(), n, &mut n), BK_OK);
        String::from_utf8(b).unwrap()
    }

    unsafe fn read_all_c(s: *mut BkAudioStream, ch: usize, piece: usize) -> Vec<f32> {
        let mut out = Vec::new();
        let mut buf = vec![0f32; piece * ch];
        loop {
            let mut n = 0usize;
            assert_eq!(bk_audio_stream_read(s, buf.as_mut_ptr(), piece, &mut n), BK_OK, "{}", last_error());
            if n == 0 {
                return out;
            }
            out.extend_from_slice(&buf[..n * ch]);
        }
    }

    fn read_all_rust(name: &str) -> Vec<f32> {
        let mut d = StreamDecoder::open(asset(name)).unwrap();
        let mut out = Vec::new();
        while d.read(&mut out, 4096).unwrap() > 0 {}
        out
    }

    #[test]
    fn a_c_stream_decodes_like_the_rust_stream_bit_for_bit() {
        for (name, format) in [
            ("stereo_44k.wav", "wav"),
            ("tone.aiff", "aiff"),
            ("tone.caf", "caf"),
            ("stereo_44k.flac", "flac"),
            ("stereo_44k.ogg", "ogg"),
            ("stereo_44k.mp3", "mp3"),
        ] {
            unsafe {
                let s = open(name);
                let d = StreamDecoder::open(asset(name)).unwrap();
                let (mut rate, mut ch, mut frames) = (0u32, 0u16, 0i64);
                assert_eq!(bk_audio_stream_info(s, &mut rate, &mut ch, &mut frames), BK_OK);
                assert_eq!((rate, ch), (d.sample_rate(), d.channels()), "{name}");
                assert_eq!(frames, d.frames().map_or(-1, |f| f as i64), "{name}");
                let mut b = [0u8; 8];
                let mut n = 0usize;
                assert_eq!(bk_audio_stream_format(s, b.as_mut_ptr(), b.len(), &mut n), BK_OK);
                assert_eq!(&b[..n], format.as_bytes());
                let want = read_all_rust(name);
                assert_eq!(read_all_c(s, ch as usize, 777), want, "{name}");
                let st = status(s);
                assert_eq!((st.state, st.finished, st.has_error), (BK_STREAM_DECODER, 1, 0), "{name}");
                assert_eq!(st.position as usize, want.len() / ch as usize);
                // seeking back lands on the same samples
                let at = (want.len() / ch as usize / 3) as u64;
                assert_eq!(bk_audio_stream_seek(s, at), BK_OK, "{}", last_error());
                assert_eq!(status(s).position, at);
                assert_eq!(read_all_c(s, ch as usize, 1000), want[at as usize * ch as usize..], "{name} after a seek");
                assert_eq!(bk_audio_stream_free(s), BK_OK);
            }
        }
    }

    #[test]
    fn a_c_stream_voice_renders_like_a_rust_stream_voice_and_seeks_alike() {
        let opts = PlayOptions { volume: 0.8, pan: 0.3, pitch: 1.25, ..Default::default() };
        let total = 20_000;
        // Rust
        let mut rm = Mixer::new(48_000, 2).unwrap();
        let so = StreamOptions { buffer_seconds: 0.25, reading: StreamReading::Manual };
        let dec = StreamDecoder::open(asset("stereo_44k.ogg")).unwrap();
        let (rv, rh) = rm.play_stream(dec, &opts, &so).unwrap();
        let mut want = Vec::new();
        for k in 0..total / 1000 {
            if k == 12 {
                assert!(rm.seek(rv, 5_000).unwrap());
            }
            rh.pump();
            want.extend_from_slice(rm.render(1000).unwrap().samples());
        }
        // C
        unsafe {
            let mut m = null_mut();
            assert_eq!(bk_mixer_new(48_000, 2, &mut m), BK_OK);
            let s = open("stereo_44k.ogg");
            let mut po = std::mem::zeroed::<BkPlayOptions>();
            bk_play_options_default(&mut po);
            po.volume = 0.8;
            po.pan = 0.3;
            po.pitch = 1.25;
            let mut so = std::mem::zeroed::<BkStreamOptions>();
            assert_eq!(bk_stream_options_default(&mut so), BK_OK);
            assert_eq!((so.buffer_seconds, so.reading), (0.5, BK_STREAM_READ_THREAD));
            so.buffer_seconds = 0.25;
            so.reading = BK_STREAM_READ_MANUAL;
            let mut v = 0u64;
            assert_eq!(bk_mixer_play_stream(m, s, &po, &so, &mut v), BK_OK, "{}", last_error());
            assert_eq!(status(s).state, BK_STREAM_PLAYING);
            let mut got = vec![0f32; total * 2];
            for k in 0..total / 1000 {
                if k == 12 {
                    assert_eq!(bk_mixer_seek(m, v, usize::MAX), BK_ERR_INVALID, "past the end");
                    assert_eq!(bk_mixer_seek(m, v, 5_000), 1);
                }
                assert!(bk_audio_stream_pump(s) >= 0);
                assert_eq!(bk_mixer_render_into(m, got[k * 2000..].as_mut_ptr(), 2000), BK_OK);
            }
            assert_eq!(got, want);
            assert_eq!(bk_mixer_seek(m, v + 12345, 0), 0, "not a voice");
            // the status matches the Rust handle's
            let (st, rst) = (status(s), rh.status());
            assert_eq!(st.capacity_frames as usize, rst.capacity_frames);
            assert_eq!(st.frames, rst.frames.map_or(-1, |f| f as i64));
            // the stream ends with its voice
            assert_eq!(bk_mixer_stop(m, v, 0), 1);
            let mut scratch = vec![0f32; 2000];
            bk_mixer_render_into(m, scratch.as_mut_ptr(), 2000);
            assert_eq!(status(s).state, BK_STREAM_CLOSED);
            assert_eq!(bk_audio_stream_pump(s), 0);
            // what the file had is still reported
            let mut rate = 0u32;
            assert_eq!(bk_audio_stream_info(s, &mut rate, null_mut(), null_mut()), BK_OK);
            assert_eq!(rate, 44_100);
            bk_audio_stream_free(s);
            bk_mixer_free(m);
        }
    }

    #[test]
    fn a_cut_short_file_streams_to_the_cut_and_says_why() {
        let bytes = std::fs::read(asset("stereo_44k.flac")).unwrap();
        let short = &bytes[..bytes.len() * 2 / 3];
        unsafe {
            let mut s = null_mut();
            assert_eq!(bk_audio_stream_open_memory(short.as_ptr(), short.len(), &mut s), BK_OK);
            let mut d = StreamDecoder::from_bytes(short.to_vec()).unwrap();
            let mut want = Vec::new();
            while d.read(&mut want, 4096).unwrap() > 0 {}
            assert_eq!(read_all_c(s, 2, 500), want);
            assert_eq!(status(s).has_error, 1);
            assert_eq!(error_text(s), d.damage().unwrap());
            bk_audio_stream_free(s);

            // played: the voice ends at the damage and the stream reports it
            let mut s = null_mut();
            assert_eq!(bk_audio_stream_open_memory(short.as_ptr(), short.len(), &mut s), BK_OK);
            let mut m = null_mut();
            bk_mixer_new(44_100, 2, &mut m);
            let so = BkStreamOptions { buffer_seconds: 0.2, reading: BK_STREAM_READ_MANUAL };
            let mut v = 0;
            assert_eq!(bk_mixer_play_stream(m, s, null(), &so, &mut v), BK_OK);
            let mut buf = vec![0f32; 2048];
            for _ in 0..(want.len() / 2048 + 4) {
                bk_audio_stream_pump(s);
                bk_mixer_render_into(m, buf.as_mut_ptr(), buf.len());
            }
            assert_eq!(bk_mixer_is_playing(m, v), 0);
            let st = status(s);
            assert_eq!((st.state, st.finished, st.has_error), (BK_STREAM_CLOSED, 1, 1));
            assert!(!error_text(s).is_empty());
            bk_audio_stream_free(s);
            bk_mixer_free(m);
        }
    }

    #[test]
    fn stream_misuse_is_reported_not_crashed() {
        unsafe {
            let mut s = null_mut();
            let missing = asset("no-such-file.flac");
            assert_eq!(bk_audio_stream_open(missing.as_ptr() as _, missing.len(), &mut s), BK_ERR_IO);
            let junk = [7u8; 300];
            assert_eq!(bk_audio_stream_open_memory(junk.as_ptr(), junk.len(), &mut s), BK_ERR_DECODE);
            assert_eq!(bk_audio_stream_open_memory(null(), 0, &mut s), BK_ERR_DECODE, "empty");
            assert_eq!(bk_audio_stream_open_memory(null(), 5, &mut s), BK_ERR_NULL);
            assert_eq!(bk_audio_stream_open(null(), 3, &mut s), BK_ERR_NULL);
            let mut st = BkStreamStatus::default();
            assert_eq!(bk_audio_stream_status(null(), &mut st), BK_ERR_NULL);
            assert_eq!(bk_audio_stream_free(null_mut()), BK_OK);

            let mut m = null_mut();
            bk_mixer_new(48_000, 2, &mut m);
            // a mixer handle is not a stream
            assert_eq!(bk_audio_stream_status(m as *const BkAudioStream, &mut st), BK_ERR_HANDLE);
            assert!(last_error().contains("a mixer, not an audio stream"), "{}", last_error());

            let s = open("stereo_44k.wav");
            assert_eq!(bk_audio_stream_pump(s), BK_ERR_INVALID, "a decoder is not pumped");
            assert_eq!(bk_audio_stream_read(s, null_mut(), 5, &mut 0), BK_ERR_NULL);
            assert_eq!(bk_audio_stream_read(s, null_mut(), usize::MAX, &mut 0), BK_ERR_NULL);
            let mut x = [0f32; 2];
            assert_eq!(bk_audio_stream_read(s, x.as_mut_ptr(), usize::MAX / 2, &mut 0), BK_ERR_INVALID);
            let mut v = 0;
            // refused options leave the decoder as it was
            let bad = BkStreamOptions { buffer_seconds: 0.001, reading: BK_STREAM_READ_MANUAL };
            assert_eq!(bk_mixer_play_stream(m, s, null(), &bad, &mut v), BK_ERR_INVALID);
            let bad = BkStreamOptions { buffer_seconds: 0.5, reading: 9 };
            assert_eq!(bk_mixer_play_stream(m, s, null(), &bad, &mut v), BK_ERR_INVALID);
            let mut po = std::mem::zeroed::<BkPlayOptions>();
            bk_play_options_default(&mut po);
            po.bus = 77;
            assert_eq!(bk_mixer_play_stream(m, s, &po, null(), &mut v), BK_ERR_INVALID);
            po.bus = BK_BUS_MASTER;
            po.start_frame = usize::MAX;
            assert_eq!(bk_mixer_play_stream(m, s, &po, null(), &mut v), BK_ERR_INVALID);
            assert_eq!(status(s).state, BK_STREAM_DECODER);
            assert_eq!(bk_mixer_play_stream(m, s, null(), null(), null_mut()), BK_ERR_NULL);
            assert_eq!(status(s).state, BK_STREAM_DECODER);
            assert_eq!(bk_mixer_play_stream(m, s, null(), null(), &mut v), BK_OK, "{}", last_error());
            // played: no longer a decoder, and not played twice
            assert_eq!(bk_audio_stream_read(s, x.as_mut_ptr(), 1, &mut 0), BK_ERR_INVALID);
            assert_eq!(bk_audio_stream_seek(s, 0), BK_ERR_INVALID);
            let mut v2 = 0;
            assert_eq!(bk_mixer_play_stream(m, s, null(), null(), &mut v2), BK_ERR_INVALID);
            assert!(last_error().contains("played already"), "{}", last_error());
            // freeing the stream handle leaves the voice playing (its reader thread goes on)
            assert_eq!(bk_audio_stream_free(s), BK_OK);
            assert_eq!(bk_audio_stream_free(s), BK_ERR_HANDLE, "freed twice");
            // (the file is 0.5 s long and its first 0.5 s were read when it started)
            let mut buf = vec![0f32; 2 * 12_000];
            bk_mixer_render_into(m, buf.as_mut_ptr(), buf.len());
            assert_eq!(bk_mixer_is_playing(m, v), 1);
            assert!(buf.iter().any(|&x| x != 0.0));
            bk_mixer_free(m);
        }
    }

    #[test]
    fn a_manual_stream_that_is_not_pumped_runs_dry() {
        unsafe {
            let mut m = null_mut();
            bk_mixer_new(48_000, 2, &mut m);
            let s = open("stereo_44k.wav");
            let so = BkStreamOptions { buffer_seconds: 0.05, reading: BK_STREAM_READ_MANUAL };
            let mut v = 0;
            assert_eq!(bk_mixer_play_stream(m, s, null(), &so, &mut v), BK_OK, "{}", last_error());
            let cap = status(s).capacity_frames as usize;
            assert!(cap > 0 && status(s).buffered_frames > 0, "the start is read before play returns");
            // render past what was read ahead, giving a reader thread (if there wrongly were one) time to refill
            let mut buf = vec![0f32; 2 * 1200];
            for _ in 0..(cap / 1200 + 4) {
                bk_mixer_render_into(m, buf.as_mut_ptr(), buf.len());
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            let st = status(s);
            assert_eq!(st.state, BK_STREAM_PLAYING);
            assert_eq!(st.buffered_frames, 0, "nothing reads a manual stream but bk_audio_stream_pump");
            assert!(st.underruns > 0);
            assert!(buf.iter().all(|&x| x == 0.0), "a dry stream renders silence");
            assert_eq!(bk_mixer_is_playing(m, v), 1, "and its voice waits");
            // one pump refills it and it sounds again
            assert_eq!(bk_audio_stream_pump(s), 1);
            assert!(status(s).buffered_frames > 0);
            bk_mixer_render_into(m, buf.as_mut_ptr(), buf.len());
            assert!(buf.iter().any(|&x| x != 0.0));
            bk_audio_stream_free(s);
            bk_mixer_free(m);
        }
    }

    #[test]
    fn a_stream_whose_voice_cannot_start_is_closed_with_the_reason() {
        // every voice busy with something more important: the stream has been handed over (and its reader thread
        // started) by the time the mixer refuses it
        unsafe {
            let mut m = null_mut();
            bk_mixer_new(48_000, 2, &mut m);
            assert_eq!(bk_mixer_set_max_voices(m, 1), BK_OK);
            let mut po = std::mem::zeroed::<BkPlayOptions>();
            bk_play_options_default(&mut po);
            po.priority = 200;
            let busy = open("stereo_44k.ogg");
            let mut v = 0;
            assert_eq!(bk_mixer_play_stream(m, busy, &po, null(), &mut v), BK_OK, "{}", last_error());
            po.priority = 10;
            let s = open("stereo_44k.wav");
            let mut v2 = 0;
            assert_eq!(bk_mixer_play_stream(m, s, &po, null(), &mut v2), BK_ERR_INVALID);
            assert!(last_error().contains("busy"), "{}", last_error());
            let st = status(s);
            assert_eq!((st.state, st.finished, st.has_error, st.frames), (BK_STREAM_CLOSED, 1, 1, -1));
            assert!(error_text(s).contains("busy"), "{}", error_text(s));
            assert_eq!(bk_audio_stream_pump(s), 0);
            assert_eq!(bk_mixer_play_stream(m, s, null(), null(), &mut v2), BK_ERR_INVALID);
            assert!(last_error().contains("played already"), "{}", last_error());
            assert_eq!(bk_mixer_is_playing(m, v), 1, "the more important voice plays on");
            bk_audio_stream_free(s);
            bk_audio_stream_free(busy);
            bk_mixer_free(m);
        }
    }

    #[test]
    fn streams_work_from_several_threads_with_an_output_playing() {
        unsafe {
            let mut o = null_mut();
            assert_eq!(bk_audio_output_start_silent(48_000, 2, &mut o), BK_OK);
            let mut m = null_mut();
            assert_eq!(bk_audio_output_mixer(o, &mut m), BK_OK);
            // each thread checks its own stream is gone: the process-wide handle count moves with tests running
            // in parallel, so it cannot be compared here
            let mh = m as usize;
            let threads: Vec<_> = ["stereo_44k.flac", "stereo_44k.mp3", "stereo_44k.ogg", "stereo_44k.wav"]
                .into_iter()
                .map(|name| {
                    std::thread::spawn(move || {
                        let m = mh as *mut BkMixer;
                        let s = open(name);
                        let mut v = 0;
                        assert_eq!(bk_mixer_play_stream(m, s, null(), null(), &mut v), BK_OK, "{}", last_error());
                        for k in 0..20 {
                            let st = status(s);
                            assert!(st.state == BK_STREAM_PLAYING || st.state == BK_STREAM_CLOSED);
                            if k == 5 {
                                assert_eq!(bk_mixer_seek(m, v, 1000), 1);
                            }
                            bk_audio_stream_pump(s);
                            std::thread::sleep(std::time::Duration::from_millis(3));
                        }
                        bk_mixer_stop(m, v, 0);
                        assert_eq!(bk_audio_stream_free(s), BK_OK);
                        assert_eq!(bk_audio_stream_free(s), BK_ERR_HANDLE, "the stream outlived its free");
                    })
                })
                .collect();
            for t in threads {
                t.join().unwrap();
            }
            let mut os = BkOutputStatus::default();
            assert_eq!(bk_audio_output_status(o, &mut os), BK_OK);
            assert_eq!(os.panics, 0);
            bk_mixer_free(m);
            bk_audio_output_free(o);
        }
    }
}
