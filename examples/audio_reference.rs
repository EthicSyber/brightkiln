//! Writes what the Rust audio API produces for a few fixed scenarios, so the Python tests can check that going through the
//! C API and Python gives exactly the same samples. Run: `cargo run --example audio_reference -- <folder>`.
//!
//! Each `<name>.f32` is the interleaved samples as little-endian 32-bit floats; `<name>.bin` is raw bytes.

use brightkiln::audio::effects::{Chorus, Compressor, Delay, Distortion, Filter, FilterKind, Reverb, Shape};
use brightkiln::audio::mixer::{BusId, EffectTarget, Loop, Mixer, PlayOptions};
use brightkiln::audio::soundboard::{PadMode, PadSpec, Soundboard};
use brightkiln::audio::stream::{StreamDecoder, StreamOptions, StreamReading};
use brightkiln::audio::synth::{self, Adsr, NoiseKind, SweepCurve, Waveform};
use brightkiln::audio::wav::{encode_wav, WavFormat};
use brightkiln::audio::AudioBuffer;
use std::path::Path;

fn put(dir: &Path, name: &str, b: &AudioBuffer) {
    let bytes: Vec<u8> = b.samples().iter().flat_map(|s| s.to_le_bytes()).collect();
    std::fs::write(dir.join(format!("{name}.f32")), bytes).unwrap();
}

fn main() {
    let dir = std::env::args().nth(1).expect("usage: audio_reference <folder>");
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();

    // synthesis
    let saw = synth::tone(Waveform::Saw, 220.0, 0.3, 48_000, 0.6).unwrap();
    put(dir, "tone_saw", &saw);
    put(dir, "tone_pulse", &synth::tone(Waveform::Pulse(0.25), 110.0, 0.05, 22_050, 0.9).unwrap());
    put(
        dir,
        "sweep",
        &synth::sweep(Waveform::Triangle, 100.0, 4000.0, 0.2, 44_100, 0.7, SweepCurve::Exponential).unwrap(),
    );
    let mut pink = synth::noise(NoiseKind::Pink, 0.1, 32_000, 0.8, 7).unwrap();
    put(dir, "noise_pink", &pink);
    Adsr { attack: 0.01, decay: 0.02, sustain: 0.6, release: 0.03 }.apply(&mut pink).unwrap();
    put(dir, "noise_pink_adsr", &pink);

    // buffer editing
    let mut b = synth::tone(Waveform::Square, 330.0, 0.1, 16_000, 0.9).unwrap();
    b.gain_db(-3.0).unwrap();
    b.fade_in(200);
    b.fade_out(300);
    b.reverse();
    b.normalize(0.7).unwrap();
    let copy = b.clone();
    b.mix_in(&copy, 400, 0.5).unwrap();
    let b = b.resampled(44_100).unwrap().to_channels(2).unwrap().slice(100, 3000);
    put(dir, "edited", &b);

    // WAV bytes
    std::fs::write(dir.join("saw_pcm24.bin"), encode_wav(&saw, WavFormat::Pcm24).unwrap()).unwrap();
    std::fs::write(dir.join("saw_pcm16.bin"), encode_wav(&saw, WavFormat::Pcm16).unwrap()).unwrap();

    // a mixer: a bus with a filter, a reverb first on the master, the limiter, a looping, panned, pitched voice with its
    // own effects, a second voice that starts later and is stopped with a fade
    let mut m = Mixer::new(48_000, 2).unwrap();
    let s = m.load(&saw).unwrap();
    let blip = m.load(&synth::tone(Waveform::Sine, 880.0, 0.25, 22_050, 0.5).unwrap()).unwrap();
    let sfx = m.add_bus("sfx", BusId::MASTER).unwrap();
    m.set_bus_volume(sfx, 0.7).unwrap();
    m.add_effect(
        EffectTarget::Bus(sfx),
        Filter { kind: FilterKind::Peak, q: 2.0, gain_db: 6.0, ..Filter::low_pass(900.0) },
    )
    .unwrap();
    m.insert_effect(EffectTarget::Bus(BusId::MASTER), 0, Reverb { decay_secs: 0.8, ..Reverb::default() }).unwrap();
    m.set_limiter(true, 0.8, 0.05).unwrap();
    let v = m
        .play(s, &PlayOptions { bus: sfx, pan: -0.3, pitch: 1.5, looping: Loop::Times(3), ..PlayOptions::default() })
        .unwrap();
    m.add_effect(
        EffectTarget::Voice(v),
        Distortion { shape: Shape::Curve(vec![-1.0, -0.3, 0.0, 0.5, 1.0]), ..Distortion::default() },
    )
    .unwrap();
    m.add_effect(EffectTarget::Voice(v), Chorus::flanger()).unwrap();
    let w = m
        .play(
            blip,
            &PlayOptions { delay_frames: 1000, volume: 0.8, pan: 0.6, fade_in_frames: 64, ..PlayOptions::default() },
        )
        .unwrap();
    m.add_effect(EffectTarget::Voice(w), Delay { time_secs: 0.03, feedback: 0.5, ping_pong: true, ..Delay::default() })
        .unwrap();
    m.add_effect(EffectTarget::Voice(w), Compressor { threshold_db: -20.0, ..Compressor::default() }).unwrap();
    let mut first = m.render(6000).unwrap();
    m.stop(w, 500);
    m.set_volume(v, 0.5).unwrap();
    first.append(&m.render(12_000).unwrap()).unwrap();
    put(dir, "mixer", &first);

    // a soundboard: a choke group, a hold pad, a key
    let mut m = Mixer::new(44_100, 2).unwrap();
    let drums = m.add_bus("drums", BusId::MASTER).unwrap();
    m.set_bus_volume(drums, 0.8).unwrap();
    let mut board = Soundboard::new("kit");
    let hat = synth::noise(NoiseKind::White, 0.2, 44_100, 0.4, 3).unwrap();
    let pad = |name: &str| PadSpec { bus: "drums".to_string(), ..PadSpec::new(name) };
    board.add_pad(&mut m, PadSpec { choke_group: Some(1), key: Some(104), ..pad("closed") }, Some(&hat)).unwrap();
    board
        .add_pad(&mut m, PadSpec { choke_group: Some(1), pitch_semitones: -5.0, pan: 0.4, ..pad("open") }, Some(&hat))
        .unwrap();
    board
        .add_pad(&mut m, PadSpec { mode: PadMode::Hold, fade_out_ms: 20.0, ..PadSpec::new("drone") }, Some(&saw))
        .unwrap();
    board.press(&mut m, 1).unwrap();
    board.press(&mut m, 2).unwrap();
    let mut out = m.render(3000).unwrap();
    board.press_key(&mut m, 104);
    board.release(&mut m, 2).unwrap();
    out.append(&m.render(5000).unwrap()).unwrap();
    put(dir, "soundboard", &out);
    std::fs::write(dir.join("soundboard.json"), board.layout(&m).to_json()).unwrap();

    // streaming: a whole MP3 read in pieces, then an Ogg Vorbis stream voice looped twice, pumped by hand, with a seek
    let asset = |n: &str| concat!(env!("CARGO_MANIFEST_DIR"), "/tests/assets/audio/").to_string() + n;
    let mut d = StreamDecoder::open(&asset("stereo_44k.mp3")).unwrap();
    let mut all = Vec::new();
    while d.read(&mut all, 1500).unwrap() > 0 {}
    put(dir, "stream_read", &AudioBuffer::from_samples(d.sample_rate(), d.channels(), all).unwrap());
    let mut m = Mixer::new(48_000, 2).unwrap();
    let dec = StreamDecoder::open(&asset("stereo_44k.ogg")).unwrap();
    let opts = PlayOptions { volume: 0.7, pan: -0.3, pitch: 0.9, looping: Loop::Times(2), ..Default::default() };
    let so = StreamOptions { buffer_seconds: 0.1, reading: StreamReading::Manual };
    let (v, h) = m.play_stream(dec, &opts, &so).unwrap();
    let mut out = AudioBuffer::new(48_000, 2).unwrap();
    for k in 0..40 {
        if k == 10 {
            m.seek(v, 9000).unwrap();
        }
        h.pump();
        out.append(&m.render(1200).unwrap()).unwrap();
    }
    put(dir, "stream_voice", &out);
    println!("wrote reference results to {}", dir.display());
}
