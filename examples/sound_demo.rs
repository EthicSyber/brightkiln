//! Plays a few sounds through the default sound output, to hear that sound output works.
//!
//!     cargo run --release --example sound_demo
//!
//! It plays an arpeggio that moves from the left speaker to the right, then a short beat from a soundboard (a kick, and a
//! hi-hat that is cut off by the next one), and prints how the audio thread did. Nothing is read from disk.

use brightkiln::audio::mixer::PlayOptions;
use brightkiln::audio::output::AudioOutput;
use brightkiln::audio::soundboard::{PadSpec, Soundboard};
use brightkiln::audio::synth::{noise, note_frequency, sweep, tone, Adsr, NoiseKind, SweepCurve, Waveform};
use std::thread::sleep;
use std::time::Duration;

fn main() {
    let output = match AudioOutput::start_default() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("could not open the sound output: {e}");
            std::process::exit(1);
        }
    };
    let rate = output.sample_rate();
    println!("sound output open: {} Hz, {} channel(s)", rate, output.channels());

    // 1. an A major arpeggio, panned from left to right
    let envelope = Adsr { attack: 0.01, decay: 0.12, sustain: 0.4, release: 0.35 };
    for (i, name) in ["A4", "C#5", "E5", "A5"].iter().enumerate() {
        let mut note = tone(Waveform::Triangle, note_frequency(name).unwrap(), 0.7, rate, 0.4).unwrap();
        envelope.apply(&mut note).unwrap();
        let sound = output.load(&note).unwrap();
        let pan = -0.8 + 0.5333 * i as f32;
        output.with_mixer(|mixer| mixer.play(sound, &PlayOptions { pan, ..PlayOptions::default() })).unwrap();
        sleep(Duration::from_millis(280));
    }
    sleep(Duration::from_millis(800));

    // 2. a beat from a soundboard: a kick, and a hi-hat whose pads choke each other
    let mut kick_sound = sweep(Waveform::Sine, 150.0, 40.0, 0.3, rate, 0.9, SweepCurve::Exponential).unwrap();
    Adsr { attack: 0.001, decay: 0.25, sustain: 0.0, release: 0.04 }.apply(&mut kick_sound).unwrap();
    let mut hat_sound = noise(NoiseKind::White, 0.25, rate, 0.25, 7).unwrap();
    Adsr { attack: 0.0, decay: 0.2, sustain: 0.0, release: 0.04 }.apply(&mut hat_sound).unwrap();

    let mut board = Soundboard::new("demo beat");
    let mut kick = PadSpec::new("kick");
    kick.polyphony = 1;
    let mut hat = PadSpec::new("hat");
    hat.choke_group = Some(1);
    hat.volume = 0.6;
    hat.pan = 0.3;
    let (kick_pad, hat_pad) = output.with_mixer(|mixer| {
        (board.add_pad(mixer, kick, Some(&kick_sound)).unwrap(), board.add_pad(mixer, hat, Some(&hat_sound)).unwrap())
    });
    for step in 0..16 {
        output.with_mixer(|mixer| {
            if step % 4 == 0 {
                board.press(mixer, kick_pad).unwrap();
            }
            board.press(mixer, hat_pad).unwrap();
        });
        sleep(Duration::from_millis(125)); // 8 steps a second: 120 beats a minute in eighth notes
    }
    sleep(Duration::from_millis(600));

    let status = output.status();
    println!(
        "{} blocks, {} frames; {} blocks lost to contention, {} to panics",
        status.callbacks, status.frames, status.contended, status.panics
    );
    output.stop();
}
