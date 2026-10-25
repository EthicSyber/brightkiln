# Audio

brightkiln reads audio files, holds sound in memory, makes sound from nothing, measures it, converts it, and writes
WAV files. Everything here is written in this crate: there are no audio libraries underneath.

Audio is behind the `audio` feature, which is on by default, and can be used from **Rust**, **C** and **Python**
([From Python](#from-python), [From C](#from-c)). Sound output is written for **macOS**, **Linux** and **Windows** (see the
end of the output section for what has been run where). The **mixer**, with its **effects** (filters, delay, reverb, a
compressor, distortion, chorus and flanger), and the **soundboard** render to buffers you can write to a file, which is also
how they are tested. Long files can be [streamed](#streaming): played while they are read.

Every example on this page is compiled and run by `cargo test`, from the root of the repository.

- [A first example](#a-first-example)
- [Reading files](#reading-files)
- [The formats](#the-formats)
- [AudioBuffer](#audiobuffer)
- [Writing WAV files](#writing-wav-files)
- [Making sound](#making-sound)
- [Measuring sound](#measuring-sound)
- [Changing the sample rate](#changing-the-sample-rate)
- [The mixer](#the-mixer)
- [The soundboard](#the-soundboard)
- [Sound output](#sound-output)
- [From Python](#from-python)
- [From C](#from-c)
- [MP3 notes](#mp3-notes)
- [Limits and errors](#limits-and-errors)
- [How it is checked](#how-it-is-checked)
- [Where the numbers come from](#where-the-numbers-come-from)

## A first example

Read a file, look at it, change it, write it back as WAV. Whatever the format of the file (the contents decide, not
the name), what you get is an `AudioBuffer`.

```rust
use brightkiln::audio::decode::decode_file;
use brightkiln::audio::wav::{encode_wav, WavFormat};

let mut sound = decode_file("tests/assets/audio/tone.flac").unwrap();
println!("{} Hz, {} channel(s), {:.2} s", sound.sample_rate(), sound.channels(), sound.duration_secs());

sound.normalize(0.9).unwrap(); // make the loudest sample 0.9
sound.fade_out(1000);          // the last 1000 frames fade to silence

let bytes = encode_wav(&sound, WavFormat::Pcm16).unwrap();
std::fs::write(std::env::temp_dir().join("brightkiln_doc_first.wav"), bytes).unwrap();
```

Everything that can fail returns `Result<_, String>`: the `String` is a sentence that says what is wrong. Nothing in
the audio code panics on bad input.

## Reading files

Three functions, all in `brightkiln::audio::decode`:

| Function | What it does |
|---|---|
| `decode_file(path)` | reads a file from disk and decodes it |
| `decode(&bytes)` | decodes a file you already have in memory |
| `detect_format(&bytes)` | says which format the bytes are: `"wav"`, `"aiff"`, `"caf"`, `"flac"`, `"ogg"`, `"mp3"`, `"mp4"` or `"matroska"`, or `None` |

```rust
use brightkiln::audio::decode::{decode, detect_format};

let bytes = std::fs::read("tests/assets/audio/tone.ogg").unwrap();
assert_eq!(detect_format(&bytes), Some("ogg"));
let sound = decode(&bytes).unwrap();
assert_eq!(sound.channels(), 1);
```

Recognising a format is not the same as supporting it. A few formats are recognised so that the error can say what the
file is:

```rust
use brightkiln::audio::decode::decode_file;

let error = decode_file("tests/assets/audio/tone_aac.m4a").unwrap_err();
assert!(error.contains("not supported yet"), "{error}");
```

**A damaged file** gives back what could be decoded before the damage when there is any, and an error when there is
nothing. A file that is cut short decodes up to the cut. A damaged part of an MP3 comes out silent and decoding goes on
with the next frame.

## The formats

| Format | What is read | How it is checked |
|---|---|---|
| **WAV** | PCM 8, 16, 24 and 32 bit; float 32 and 64 bit; A-law; µ-law; IMA ADPCM; Microsoft ADPCM | PCM and float exactly; ADPCM identical to ffmpeg's output |
| **AIFF, AIFF-C** | big-endian PCM 8 to 32 bit; little-endian (`sowt`); float; A-law; µ-law | exactly |
| **CAF** | linear PCM 8 to 32 bit, either byte order; float; A-law; µ-law | exactly |
| **FLAC** | everything the format allows: 1 to 8 channels, 4 to 32 bits | every sample, against an independent encoder |
| **Ogg Vorbis** | what libvorbis writes: 1 to 8 channels, all residue types, channel coupling | within 5e-7 of ffmpeg's decode, sample for sample, and against the true tones the test files were made from |
| **MP3** | MPEG-1, MPEG-2 and MPEG-2.5 Layer III, all nine sample rates (8 to 48 kHz), mono and stereo, constant and variable bit rate | within about 2e-6 of ffmpeg's decode (float rounding), sample for sample |

**Recognised and refused, with a clear message:** AAC and ALAC (`.m4a`, `.mp4`), Opus (also inside Ogg), Matroska and
WebM, WMA.

**Not read:**

- Ogg Vorbis: floor type 0 (an old scheme libvorbis never writes), FLAC, Speex or Opus inside Ogg, and chained
  streams (only the first stream is read). Channel order is checked for 2 and 6 channels.
- MP3: Layers I and II (`.mp1`, `.mp2`), and free-format streams (bit rate index 0). Frames that differ in sample rate
  or channel count from the first one are skipped.

**Written from the standard but not checked against any file**, because no encoder available here makes them: MP3
*mixed blocks* and MP3 *intensity stereo*. They are decoded as the standard says, and the MPEG-2 scalefactor schemes that
encoders other than LAME use are checked against a second formulation of the standard instead of against audio. If you
have files that use them and something sounds wrong, that is where to look.

## AudioBuffer

`AudioBuffer` is a block of audio: **interleaved 32-bit float samples** (one value per channel for each frame), a sample
rate and a channel count. Samples are nominally between -1.0 and 1.0, but nothing is clipped until you write the
buffer out. Samples that are not finite (NaN, infinity) are replaced with silence when they enter a buffer, so they can
never poison a mix.

| Make one | |
|---|---|
| `AudioBuffer::new(rate, channels)` | empty |
| `AudioBuffer::silence(rate, channels, frames)` | silent |
| `AudioBuffer::from_samples(rate, channels, Vec<f32>)` | from interleaved floats |
| `AudioBuffer::from_i16(rate, channels, &[i16])` | from 16-bit integers |

| Look at one | |
|---|---|
| `sample_rate()`, `channels()`, `frames()`, `is_empty()`, `duration_secs()` | the shape |
| `samples()`, `frame(i)`, `into_samples()`, `to_i16()` | the data |
| `peak()`, `rms()` | how loud |

| Change one | |
|---|---|
| `gain(factor)`, `gain_db(db)`, `normalize(target_peak)` | volume (`normalize` returns the gain it applied) |
| `fade_in(frames)`, `fade_out(frames)`, `remove_dc()`, `reverse()` | shaping |
| `slice(start, end)`, `trim_silence(threshold)` | cutting (they return a new buffer) |
| `append(&other)`, `AudioBuffer::concat(&[..])`, `mix_in(&other, offset, gain)` | joining and mixing |
| `to_channels(n)`, `resampled(rate)` | converting |

```rust
use brightkiln::audio::synth::{tone, Waveform};

let mut a = tone(Waveform::Sine, 440.0, 1.0, 44100, 0.5).unwrap(); // 1 second of A, half scale
a.gain_db(-6.0).unwrap();                                           // 6 dB quieter: about half again
assert!((a.peak() - 0.25).abs() < 0.01);

let stereo = a.to_channels(2).unwrap();                             // the same sound in both channels
assert_eq!((stereo.channels(), stereo.frames()), (2, 44100));

let mut mix = stereo.clone();
mix.mix_in(&stereo, 0, 1.0).unwrap();                               // add it to itself: twice as loud
assert!((mix.peak() - 2.0 * stereo.peak()).abs() < 1e-5);
```

`append`, `concat` and `mix_in` need buffers with the same sample rate and channel count, and say so in the error if they
do not match. Convert first with `to_channels` and `resampled`.

## Writing WAV files

`brightkiln::audio::wav::encode_wav(&buffer, format)` gives the bytes of a WAV file. Writing them is up to you
(`std::fs::write`). The format is one of:

| `WavFormat` | |
|---|---|
| `Pcm16` | 16-bit integers: the usual choice, plays everywhere (louder than full scale is clipped) |
| `Pcm24` | 24-bit integers: more headroom for further editing |
| `Float32` | 32-bit floats: exact, nothing is clipped |

```rust
use brightkiln::audio::decode::decode;
use brightkiln::audio::synth::{tone, Waveform};
use brightkiln::audio::wav::{encode_wav, WavFormat};

let original = tone(Waveform::Triangle, 330.0, 0.25, 22050, 0.8).unwrap();
let bytes = encode_wav(&original, WavFormat::Float32).unwrap();
assert_eq!(decode(&bytes).unwrap(), original); // float32 loses nothing
```

## Making sound

`brightkiln::audio::synth` makes sound from numbers. The oscillators are anti-aliased (PolyBLEP), so high notes do not fold back into audible noise.

| Function | |
|---|---|
| `tone(wave, freq, secs, rate, amplitude)` | a steady tone. `Waveform` is `Sine`, `Square`, `Triangle`, `Saw` or `Pulse(duty)` |
| `sweep(wave, from_hz, to_hz, secs, rate, amplitude, curve)` | a glide. `SweepCurve` is `Linear` or `Exponential` (an even glide in pitch) |
| `noise(kind, secs, rate, amplitude, seed)` | `NoiseKind` is `White`, `Pink` or `Brown`. The same seed gives the same noise |
| `Adsr { attack, decay, sustain, release }` `.apply(&mut buffer)` | the loudness shape of a note |
| `note_frequency("A4")`, `midi_frequency(69.0)` | note names and MIDI numbers to hertz |

```rust
use brightkiln::audio::synth::{note_frequency, noise, sweep, tone, Adsr, NoiseKind, SweepCurve, Waveform};

let a4 = note_frequency("A4").unwrap();
assert!((a4 - 440.0).abs() < 1e-9);

let mut note = tone(Waveform::Saw, note_frequency("C4").unwrap(), 0.5, 44100, 0.6).unwrap();
Adsr { attack: 0.01, decay: 0.1, sustain: 0.6, release: 0.2 }.apply(&mut note).unwrap();
assert!(note.frame(note.frames() - 1)[0].abs() < 0.01); // it dies away to nothing

let _glide = sweep(Waveform::Sine, 200.0, 2000.0, 1.0, 44100, 0.5, SweepCurve::Exponential).unwrap();
let _rain = noise(NoiseKind::Pink, 1.0, 44100, 0.3, 42).unwrap();
```

## Measuring sound

`brightkiln::audio::analysis`:

| Function | |
|---|---|
| `spectrum(&samples, size)` | the magnitude of each frequency, as `size / 2 + 1` values from 0 Hz up to half the sample rate. `size` is a power of two, 2 to 2^20. A full-scale sine reads about 1.0 |
| `goertzel(&samples, rate, freq_hz)` | the strength at one frequency (any frequency, not only FFT bins) |
| `dominant_frequency(&buffer)` | the pitch of the strongest component, or `None` for silence |

```rust
use brightkiln::audio::analysis::{dominant_frequency, goertzel, spectrum};
use brightkiln::audio::synth::{tone, Waveform};

let sound = tone(Waveform::Sine, 1000.0, 1.0, 44100, 0.8).unwrap();
let pitch = dominant_frequency(&sound).unwrap();
assert!((pitch - 1000.0).abs() < 2.0, "{pitch}");

assert!(goertzel(sound.samples(), 44100, 1000.0) > 0.7); // it is there
assert!(goertzel(sound.samples(), 44100, 3000.0) < 0.05); // and this is not
assert_eq!(spectrum(sound.samples(), 4096).unwrap().len(), 2049);
```

## Changing the sample rate

`buffer.resampled(rate)` converts with a windowed-sinc filter that is anti-aliased when it lowers the rate (frequencies
the new rate cannot hold are removed first, not folded back as noise). The result has `round(frames * new / old)` frames.
`brightkiln::audio::resample::resample(&samples, channels, from, to)` does the same on a plain slice.

```rust
use brightkiln::audio::synth::{tone, Waveform};

let one_second = tone(Waveform::Sine, 440.0, 1.0, 44100, 0.5).unwrap();
let at_48k = one_second.resampled(48000).unwrap();
assert_eq!((at_48k.sample_rate(), at_48k.frames()), (48000, 48000));
```

## The mixer

`brightkiln::audio::mixer::Mixer` plays many sounds at once into one stream. It does not touch the sound card: you ask it
for audio with `render(frames)` (or `render_into(&mut slice)`) and do what you like with the result, such as writing a WAV
file. A sound-output backend will do the same thing for each block the device wants.

| Word | Meaning |
|---|---|
| **sound** | audio you have loaded with `mixer.load(&buffer)`. It is converted once to the mixer's sample rate and to mono or stereo (more channels are mixed down), so playing it costs no conversion. You get a `SoundId` |
| **voice** | one playing instance of a sound, started with `mixer.play(sound, &options)`. You get a `VoiceId`. Play the same sound ten times and you have ten voices. When a voice ends, its id refers to nothing, and using it is harmless |
| **bus** | a channel strip with a volume and a mute. A voice plays into a bus, and a bus plays into its parent. The tree ends at the **master**, `BusId::MASTER` |

```rust
use brightkiln::audio::mixer::{Mixer, PlayOptions};
use brightkiln::audio::synth::{tone, Waveform};

let mut mixer = Mixer::new(44100, 2).unwrap(); // 44.1 kHz, stereo
let note = mixer.load(&tone(Waveform::Sine, 440.0, 0.5, 44100, 0.5).unwrap()).unwrap();

mixer.play(note, &PlayOptions { pan: -0.8, ..PlayOptions::default() }).unwrap();            // on the left
mixer.play(note, &PlayOptions { pan: 0.8, pitch: 1.5, ..PlayOptions::default() }).unwrap(); // on the right, a fifth up

let one_second = mixer.render(44100).unwrap();
assert_eq!((one_second.channels(), one_second.frames()), (2, 44100));
assert!(one_second.peak() > 0.1);
assert_eq!(mixer.voice_count(), 0); // both were shorter than a second, and have ended
```

### What a voice can do

`PlayOptions::default()` plays a sound once, at full volume, centred, at its own pitch, into the master. Everything else is a
field you can set:

| Option | |
|---|---|
| `volume` | linear, 0.0 to 16.0 (more counts as 16) |
| `pan` | -1.0 (left) to 1.0 (right) |
| `pitch` | playback speed, 1/16 to 16: 2.0 is an octave up and twice as fast |
| `looping` | `Loop::Off`, `Loop::Forever`, or `Loop::Times(n)` (n times in all) |
| `loop_start`, `loop_end` | loop a region of the sound instead of all of it (frames) |
| `bus` | which bus it plays into |
| `priority` | 0 to 255: who is taken when the voices run out (below) |
| `delay_frames` | start this many frames after the next block begins |
| `start_frame` | start this far into the sound |
| `fade_in_frames` | fade in over this many frames |

While a voice plays you can `set_volume`, `set_pan` and `set_pitch`, `pause` and `resume` it, and `stop(voice, fade_frames)` it
(a fade of 0 stops it at once). `is_playing` and `position` ask about it, and `take_events()` reports each voice that finished
(`MixerEvent::Finished`) or was taken (`MixerEvent::Stolen`).

```rust
use brightkiln::audio::mixer::{Loop, Mixer, MixerEvent, PlayOptions};
use brightkiln::audio::synth::{tone, Waveform};

let mut mixer = Mixer::new(44100, 2).unwrap();
let hum = mixer.load(&tone(Waveform::Triangle, 110.0, 0.1, 44100, 0.4).unwrap()).unwrap();

let options = PlayOptions { looping: Loop::Forever, fade_in_frames: 4410, ..PlayOptions::default() };
let voice = mixer.play(hum, &options).unwrap();
mixer.render(44100).unwrap(); // a whole second, ten times the length of the sound: it loops
assert!(mixer.is_playing(voice));

mixer.stop(voice, 2205); // fade out over 50 ms
mixer.render(4410).unwrap();
assert!(!mixer.is_playing(voice));
assert_eq!(mixer.take_events(), vec![MixerEvent::Finished(voice)]);
```

**Pan.** A mono sound is panned with a constant-power law, so it keeps its loudness wherever it sits (3 dB down in each
side at the centre). A stereo sound is *balanced* instead: at the centre it passes unchanged, and panning left or right
turns the other side down in a straight line. On a mono mixer there is no pan, and a stereo sound is mixed down.

**Pitch** is interpolated with a cubic, and at exactly 1.0 the samples are copied untouched.

**No clicks.** Changes to a voice's volume or pan, a bus's volume or mute, and fades, pause and resume are all smoothed over
5 ms. A bus that has not played yet starts at the volume you gave it.

**When the voices run out.** A mixer plays up to 64 voices by default (`set_max_voices`, up to 1024). A new voice takes
the least important voice, the oldest of those at equal priority, and a `Stolen` event says which. If every voice is *more*
important than the new one, the new one is refused with an error.

### Buses, the master and the limiter

```rust
use brightkiln::audio::mixer::{BusId, Loop, Mixer, PlayOptions};
use brightkiln::audio::synth::{tone, Waveform};

let mut mixer = Mixer::new(44100, 2).unwrap();
let music = mixer.add_bus("music", BusId::MASTER).unwrap();
let effects = mixer.add_bus("effects", BusId::MASTER).unwrap();
mixer.set_bus_volume(music, 0.4).unwrap();

let drone = mixer.load(&tone(Waveform::Square, 55.0, 0.1, 44100, 0.9).unwrap()).unwrap();
let beep = mixer.load(&tone(Waveform::Sine, 880.0, 0.1, 44100, 0.9).unwrap()).unwrap();
mixer.play(drone, &PlayOptions { bus: music, looping: Loop::Forever, ..PlayOptions::default() }).unwrap();
mixer.play(beep, &PlayOptions { bus: effects, looping: Loop::Forever, ..PlayOptions::default() }).unwrap();

// the limiter: whatever is playing, the output never goes above 0.95. It comes back up over 100 ms
mixer.set_limiter(true, 0.95, 0.1).unwrap();
assert!(mixer.render(22050).unwrap().peak() <= 0.95);

mixer.set_bus_muted(music, true).unwrap(); // the music goes quiet (smoothly); the effects carry on
```

A bus plays into its parent, so a volume on a bus multiplies with the volumes above it. `add_bus(name, parent)` makes a bus
(names are unique, "master" is taken, and a mixer has at most 64). `bus_by_name`, `bus_name`, `bus_parent`, `bus_volume` and
`bus_muted` look them up. `set_master_volume` is the master bus's volume.

The **limiter** is off until you turn it on with `set_limiter(on, ceiling, release_seconds)`. When it is on, a peak is
brought down at once, so the output never exceeds the ceiling, and the level returns over the release time. Sound below the
ceiling is not touched at all.

### Effects

Effects go on a voice or on a bus. They are in `brightkiln::audio::effects`, and the mixer runs them.

```rust
use brightkiln::audio::effects::{Chorus, Compressor, Delay, Filter, Reverb};
use brightkiln::audio::mixer::{BusId, EffectTarget, Mixer, PlayOptions};
use brightkiln::audio::synth::{tone, Waveform};

let mut mixer = Mixer::new(48000, 2).unwrap();
let hall = mixer.add_bus("hall", BusId::MASTER).unwrap();
mixer.add_effect(EffectTarget::Bus(hall), Reverb { decay_secs: 2.5, ..Reverb::default() }).unwrap();
mixer.add_effect(EffectTarget::Bus(BusId::MASTER), Compressor::default()).unwrap();

let note = mixer.load(&tone(Waveform::Saw, 220.0, 0.3, 48000, 0.5).unwrap()).unwrap();
let voice = mixer.play(note, &PlayOptions { bus: hall, ..PlayOptions::default() }).unwrap();
let sweep = mixer.add_effect(EffectTarget::Voice(voice), Filter::low_pass(400.0)).unwrap();
mixer.add_effect(EffectTarget::Voice(voice), Delay { time_secs: 0.12, ..Delay::default() }).unwrap();

mixer.render(4800).unwrap();
mixer.set_effect(sweep, Filter::low_pass(4000.0)).unwrap(); // glides there over 20 ms: no click
mixer.render(48000).unwrap();
assert!(mixer.is_playing(voice)); // the note was 0.3 s, but its echoes are still ringing

let wide = mixer.add_effect(EffectTarget::Bus(hall), Chorus::default()).unwrap();
mixer.set_effect_bypassed(wide, true);
mixer.remove_effect(wide);
```

| Effect | What it does | Settings |
|---|---|---|
| `Filter` | a second-order filter: `LowPass`, `HighPass`, `BandPass`, `Notch`, `Peak`, `LowShelf`, `HighShelf` | frequency, Q, gain (peak and shelves) |
| `Delay` | echoes, each `feedback` times the last; optional damping and ping-pong | time (up to 10 s), feedback, damping frequency |
| `Reverb` | a feedback delay network of eight lines with diffusion and a pre-delay | decay time (to -60 dB), pre-delay, damping, width |
| `Compressor` | turns loud sound down; stereo-linked, peak-sensing, soft knee | threshold, ratio, knee, attack, release, makeup gain |
| `Distortion` | a waveshaper: `SoftClip` (tanh), `HardClip`, `Foldback`, or your own `Curve` | drive, output gain |
| `Chorus` | copies of the sound under a moving delay; `Chorus::flanger()` is the flanger | rate, depth, delay, feedback, voices (1 to 4), stereo spread |

Every effect also has a `mix`, from 0.0 (dry) to 1.0 (only the effect). Each field's range is in its documentation; a
value outside it is clamped (`mixer.effect(id)` gives back what is in use), and a value that is not a number is an error.

**Where they sit.** A voice's sound goes through its effects first, then its volume, pan and fades, so a fade or a stop
with a fade takes the effects with it. When the sound itself ends, the voice keeps playing (`is_playing` stays true and
`Finished` waits) while its effects ring out over silence, until they have been quiet (below -120 dB) for longer than they
can hold sound, or for 30 seconds at most, when it fades out. Stopping a voice with no fade ends it at once. A bus's effects
work on everything that plays into it, before the bus's volume; the master's come before the limiter.

**No clicks.** Every change of setting glides over 20 ms, and a filter can even change kind while it plays. Changing a
delay time (or the reverb's pre-delay) crossfades from the old echo to the new one over 30 ms instead of gliding, which
would bend the pitch. Adding an effect to something already playing fades it in; `remove_effect` fades it out first;
`set_effect_bypassed` crossfades to the dry sound, after which the effect does no work. Brought back, it starts from
silence. `set_effect` keeps the kind of effect: a filter stays a filter.

**Block sizes.** Effects work frame by frame and their glides count frames, so a mixer with effects, even while their
settings change, gives the same sound to the last bit whether it is rendered in blocks of 1 frame or 5000.

A voice or bus has at most 16 effects (`BK_EFFECT_MAX_PER_TARGET`); `insert_effect` puts one at a position, and
`mixer.effects(target)` lists them. An effect's id refers to nothing once it is removed or its voice has ended, and using
it is harmless. Not done yet: oversampling (strong distortion of high notes aliases), sidechain inputs, and sending one
bus to another as a parallel send.

## The soundboard

`brightkiln::audio::soundboard::Soundboard` is a list of **pads**. Each pad has a sound and settings, and plays through a
mixer. The soundboard does not own the mixer: every call that needs it takes it as an argument, so one mixer can serve a
soundboard and anything else that plays sound.

| A pad setting | |
|---|---|
| `mode` | `OneShot`: plays the sound once and lets it finish. `Loop`: a press starts it looping, the next press stops it. `Hold`: loops while the pad is held, stops when released |
| `polyphony` | how many copies can play at once (1 to 32). Pressing again beyond that fades out the oldest |
| `choke_group` | pads in the same group silence each other, **the pad itself included**: a closed hi-hat cutting off an open one |
| `fade_out_ms` | how long a stopped pad's voices take to fade out (0 to 10000 ms) |
| `volume`, `pan`, `pitch_semitones` | as for a voice; 12 semitones is an octave |
| `bus` | which bus it plays into: "master", or a bus's name |
| `key` | a number your program uses for a key (the `K_` constants will do) that triggers the pad |

```rust
use brightkiln::audio::mixer::Mixer;
use brightkiln::audio::soundboard::{PadSpec, Soundboard};
use brightkiln::audio::synth::{noise, NoiseKind};

let mut mixer = Mixer::new(44100, 2).unwrap();
let mut board = Soundboard::new("drums");

let mut open = PadSpec::new("hat open");
open.choke_group = Some(1);
open.key = Some(1);
let mut closed = PadSpec::new("hat closed");
closed.choke_group = Some(1);
closed.key = Some(2);
let hiss = noise(NoiseKind::White, 2.0, 44100, 0.2, 1).unwrap();
let tick = noise(NoiseKind::White, 0.05, 44100, 0.2, 2).unwrap();
let open_pad = board.add_pad(&mut mixer, open, Some(&hiss)).unwrap();
let closed_pad = board.add_pad(&mut mixer, closed, Some(&tick)).unwrap();

board.press(&mut mixer, open_pad).unwrap();
mixer.render(4410).unwrap();
assert!(board.is_active(&mixer, open_pad));

board.press_key(&mut mixer, 2); // the key bound to the closed hat: it chokes the open one
mixer.render(4410).unwrap();
assert!(!board.is_active(&mixer, open_pad) && !board.is_active(&mixer, closed_pad));
```

`press(&mut mixer, pad)` starts a pad (it returns the voice, or `None` if it started nothing: the pad has no sound, or it
was a loop pad that the press switched off). `release` ends a hold pad. `press_key` and `release_key` do the same for every
pad bound to a key. `stop_pad` and `stop_all` stop things, `is_active` asks. If the mixer refuses, because every voice is busy
with something more important, `press` says so as an error.

### Saving and loading layouts

A **layout** is the whole setup as data: the master volume, the buses, and the pads. It is a plain JSON text file that you
can read and edit by hand. Sounds are not stored in it: a pad names a file, relative to the layout file, and loading reads it.

```json
{
  "format": "brightkiln-soundboard",
  "version": 1,
  "name": "drum kit",
  "master_volume": 0.8,
  "buses": [
    { "name": "drums", "parent": "master", "volume": 0.9, "muted": false }
  ],
  "pads": [
    {
      "name": "kick", "file": "sounds/kick.wav", "key": 32, "mode": "one-shot",
      "volume": 1.0, "pan": 0.0, "pitch_semitones": 0.0, "polyphony": 1,
      "choke_group": null, "bus": "drums", "fade_out_ms": 0.0
    }
  ]
}
```

Fields that are missing take their usual values and unknown fields are ignored, so a file with extras still loads. A file
made by a newer version is refused, with a message that says so. Use forward slashes in file paths.

```rust
use brightkiln::audio::decode::decode_file;
use brightkiln::audio::mixer::Mixer;
use brightkiln::audio::soundboard::{BusSpec, Layout, PadSpec, Soundboard};
use brightkiln::audio::synth::{tone, Waveform};
use brightkiln::audio::wav::{encode_wav, WavFormat};

// a folder with one sound in it, and a layout that uses it
let dir = std::env::temp_dir().join("brightkiln_doc_soundboard");
std::fs::create_dir_all(&dir).unwrap();
let beep = tone(Waveform::Sine, 660.0, 0.2, 44100, 0.5).unwrap();
std::fs::write(dir.join("beep.wav"), encode_wav(&beep, WavFormat::Float32).unwrap()).unwrap();

let mut layout = Layout::new("demo");
layout.buses.push(BusSpec { name: "sfx".into(), parent: "master".into(), volume: 0.8, muted: false });
let mut pad = PadSpec::new("beep");
pad.file = "beep.wav".into();
pad.bus = "sfx".into();
layout.pads.push(pad);
layout.save(dir.join("demo.json")).unwrap();

// load it into a mixer: the buses are created, the sounds read, and a pad whose file is missing is kept without a sound
let mut mixer = Mixer::new(44100, 2).unwrap();
let (mut board, problems) = Soundboard::load(&mut mixer, dir.join("demo.json"), false).unwrap();
assert!(problems.is_empty(), "{problems:?}");
board.press(&mut mixer, 0).unwrap();
assert!(mixer.render(1000).unwrap().peak() > 0.1);

// and what you have now can be saved again, buses and all
board.save(&mixer, dir.join("copy.json")).unwrap();
assert_eq!(Layout::load(dir.join("copy.json")).unwrap(), layout);
assert!(decode_file(dir.join("beep.wav").to_str().unwrap()).is_ok());
```

**File paths are restricted.** Unless you pass `trusted = true`, a pad's file must be relative and stay inside the layout's
folder: no `..`, no absolute paths. That way a layout from somewhere else cannot make your program read arbitrary files.
Pass `true` for layouts you wrote yourself that point elsewhere.

**Problems do not lose the layout.** A pad whose file is missing, unreadable or not allowed is still added, without a sound,
and each such problem comes back in the list of messages beside the soundboard. `Layout::validate()` (which loading and
saving run) checks everything else: ranges, names, that buses are listed after their parents, and that pads name buses that exist.

## Sound output

`brightkiln::audio::output::AudioOutput` runs a mixer against a sound device. The device asks, on its own audio thread, for
each next block of sound, and the mixer renders it. Your program changes what plays from its own thread.

```rust,no_run
use brightkiln::audio::mixer::PlayOptions;
use brightkiln::audio::output::AudioOutput;
use brightkiln::audio::synth::{note_frequency, tone, Waveform};

let output = AudioOutput::start_default().unwrap();   // the system's default sound output
let rate = output.sample_rate();                       // the mixer runs at the device's own rate
let note = tone(Waveform::Sine, note_frequency("A4").unwrap(), 1.0, rate, 0.4).unwrap();
let sound = output.load(&note).unwrap();               // converted before the mixer is touched
output.with_mixer(|mixer| mixer.play(sound, &PlayOptions::default())).unwrap();
std::thread::sleep(std::time::Duration::from_secs(1));
println!("{:?}", output.status());
```

(That example is compiled but not run, because running it needs a sound card. `cargo run --release --example sound_demo` plays an
arpeggio and a short beat from a soundboard.)

| | |
|---|---|
| `AudioOutput::start_default()` | opens the default output: CoreAudio on **macOS**, ALSA's `default` device on **Linux** (usually routed on to PipeWire or PulseAudio), WASAPI's default endpoint on **Windows**; elsewhere it returns an error that says so |
| `AudioOutput::start_silent(rate, channels)` | no sound card: blocks are pulled from the mixer in real time and thrown away. For programs and tests without a device |
| `with_mixer(\|mixer\| ...)` | runs your change with the mixer: start a sound, stop a voice, press a pad |
| `load(&buffer)` | loads a sound, converting it *before* the mixer is locked |
| `status()` | blocks asked for, frames rendered, blocks lost to contention, blocks lost to a panic |
| `stop()` | stops the output (dropping it does the same) |

**The audio thread never waits.** It only *tries* to take the mixer. If your thread happens to hold it at that instant, that one
block is silent (and counted in `status().contended`) instead of the device stalling. So keep the work inside `with_mixer`
short, and do slow things (decoding a file, converting a sound) outside it. A panic in your closure does not stop the sound,
and a panic inside the mixer is caught and gives a silent block.

```rust
use brightkiln::audio::mixer::{Loop, PlayOptions};
use brightkiln::audio::output::AudioOutput;
use brightkiln::audio::synth::{tone, Waveform};

let output = AudioOutput::start_silent(44100, 2).unwrap();
let hum = output.load(&tone(Waveform::Sine, 110.0, 0.5, 44100, 0.3).unwrap()).unwrap();
let voice = output.with_mixer(|m| m.play(hum, &PlayOptions { looping: Loop::Forever, ..PlayOptions::default() })).unwrap();

std::thread::sleep(std::time::Duration::from_millis(100));
assert!(output.status().callbacks > 0, "the device has been asking for sound");
assert!(output.with_mixer(|m| m.is_playing(voice)));
output.stop();
```

The soundboard works the same way: `output.with_mixer(|mixer| board.press(mixer, pad))`.

## Streaming

Decoding a whole file first is right for short sounds, but a five-minute song is about 100 MB of samples. A *stream* reads
the file a piece at a time instead, so memory use does not grow with the file's length. `brightkiln::audio::stream` has
two layers.

**`StreamDecoder`** reads a file in pieces of any size and seeks to any frame. It gives exactly the samples a whole decode
gives. WAV (every kind the decoder reads, ADPCM included), AIFF, AIFF-C, CAF, FLAC, Ogg Vorbis and MP3 all stream and seek;
the formats that cannot be decoded at all (AAC, ALAC, Opus, Matroska, WMA) cannot be streamed either.

```rust
use brightkiln::audio::decode::decode_file;
use brightkiln::audio::stream::StreamDecoder;

let mut stream = StreamDecoder::open("tests/assets/audio/stereo_44k.mp3").unwrap(); // only the headers are read
assert_eq!((stream.format(), stream.sample_rate(), stream.channels()), ("mp3", 44100, 2));
let mut samples = Vec::new();
while stream.read(&mut samples, 1000).unwrap() > 0 {}   // 1000 frames at a time
assert_eq!(samples, decode_file("tests/assets/audio/stereo_44k.mp3").unwrap().samples());
stream.seek(4410).unwrap();                             // to the exact frame
assert_eq!(stream.position(), 4410);
```

**A stream voice.** `Mixer::play_stream` plays a `StreamDecoder` as a voice that does everything a voice does: stop, pause,
volume, pan, pitch, loops (with loop points), fades, effects, buses, and `Mixer::seek` (which works on every voice). It
sounds exactly like loading the whole file and playing that, whatever the block sizes. Reading and decoding happen away
from the audio thread, which only takes finished blocks from a ring:

- `StreamReading::Thread` (the default): a reader thread the library starts keeps the ring full, and stops when the voice
  ends.
- `StreamReading::Manual`: your program calls `handle.pump()` (a few times per ring's length, for example once a frame of
  your game-style polling loop). Useful where threads are unwelcome, and for tests that must be repeatable.

`StreamOptions::buffer_seconds` (0.05 to 30, default 0.5) is how much is read ahead: more survives longer stalls, less
starts sooner and wastes less reading on a seek. Before the voice starts, the start of the stream is read, so it has sound
from its first block.

```rust
use brightkiln::audio::mixer::{Loop, Mixer, PlayOptions};
use brightkiln::audio::stream::{StreamDecoder, StreamOptions, StreamReading};

let mut mixer = Mixer::new(48_000, 2).unwrap();
let stream = StreamDecoder::open("tests/assets/audio/stereo_44k.ogg").unwrap();
let options = PlayOptions { volume: 0.8, looping: Loop::Times(2), ..PlayOptions::default() };
let manual = StreamOptions { reading: StreamReading::Manual, ..StreamOptions::default() };
let (voice, handle) = mixer.play_stream(stream, &options, &manual).unwrap();
for block in 0..20 {
    if block == 10 {
        mixer.seek(voice, 0).unwrap();  // back to the start; the voice waits until that part has been read
    }
    handle.pump();                      // with StreamReading::Thread the reader thread does this
    mixer.render(1024).unwrap();
}
let status = handle.status();
assert_eq!(status.underruns, 0);        // the ring never ran dry
assert!(status.error.is_none());
```

**With an output**, use `AudioOutput::play_stream`: it reads the start of the stream before it takes the mixer, so what is
already playing is not interrupted. (`Mixer::prepare_stream` and `Mixer::add_prepared_stream` are the two halves, for doing
the same with a mixer of your own on another thread.)

**What can go wrong**, and what happens:

| | |
|---|---|
| The ring runs dry (the disk or the reader was too slow) | an *underrun*: the voice holds its place and is silent until there is more; the frames lost are counted in `status().underruns` |
| The file is damaged or cut short part way | it plays up to the damage, as a whole decode does, then the voice ends and `status().error` says why |
| A file with no audio at all before the damage | an error when it is first read (`play_stream` refuses it) |
| The voice ends or is stopped | the reader thread stops; `handle.is_closed()` is true |
| A seek | reading starts again from there; blocks already read are thrown away and the voice waits for the new ones (with a reader thread, a few hundredths of a second, counted in `underruns` like any wait) |
| The mixer refuses the voice after the stream was handed over (every voice is busy with something more important) | `play_stream` fails with the reason, and from C or Python the stream reports itself closed with that reason; open the file again to retry |

## From Python

`brightkiln.audio` wraps the C interface below, so it gives exactly the samples the Rust API gives (the tests compare them
bit for bit). Every name is described in [the Python reference](reference.md#audio).

```python
from brightkiln import audio

# Offline: render to a buffer, which you can save.
mixer = audio.Mixer(48000, 2)
kick = mixer.load(audio.tone(60, 0.15, amplitude=0.8).envelope(0.002, 0.1, 0.0, 0.04))
lead = mixer.load(audio.tone(audio.note_frequency("A4"), 0.5, wave="saw", amplitude=0.3))
music = mixer.add_bus("music")
mixer.add_effect(audio.Filter("low_pass", 1800), bus=music)
mixer.add_effect(audio.Reverb(decay_secs=1.2, mix=0.2), bus=audio.MASTER)
mixer.set_limiter(True, ceiling=0.9)
mixer.play(kick)
voice = mixer.play(lead, bus=music, pan=0.3, loops=2)
out = mixer.render(48000)
print(out, round(out.peak(), 3), mixer.is_playing(voice))

# A soundboard over the same mixer: keys trigger pads.
board = audio.Soundboard(mixer, "kit")
board.add_pad(audio.Pad("kick", key=32), audio.tone(60, 0.15, amplitude=0.8))
print(board.press_key(32))

# Live: an output's mixer is what you hear. silent() needs no sound card; default() opens the real one.
with audio.AudioOutput.silent() as speakers:
    beep = speakers.mixer.load(audio.tone(880, 0.1))
    speakers.mixer.play(beep, volume=0.5)
    # A long file plays while it is read; the stream reports how the reading goes.
    audio.tone(220, 3.0, amplitude=0.3).save_wav("song.wav")   # any WAV, AIFF, CAF, FLAC, Ogg Vorbis or MP3 file
    song = audio.AudioStream("song.wav")
    voice = speakers.mixer.play_stream(song, volume=0.6, loops=0)
    print(song.status()["underruns"], song.format)
```

In a game, open the output once with `AudioOutput.default()`, load your sounds at the start, and call
`speakers.mixer.play(...)` from your game-style polling loop when things happen. Keep what you do to an output's mixer short
(play, stop, change a volume): while a call runs, the audio thread's next block is silent. `load` does its slow part before
taking the mixer.

## From C

The same in C: `bk_audio_*` for buffers, files and synthesis, `bk_audio_stream_*` for streams, `bk_mixer_*`,
`bk_soundboard_*` and `bk_audio_output_*`.
Define `BK_AUDIO` before including the header to see these declarations. [The C guide](c-api.md#audio) gives the
conventions; `tests/c/audio_smoke.c` is a complete program.

```c
#define BK_AUDIO 1
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkAudioBuffer *beep = NULL, *out = NULL;
  BkMixer *mixer = NULL;
  uint64_t sound = 0, voice = 0;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 880.0, 0.1, 48000, 0.5f, &beep) || bk_mixer_new(48000, 2, &mixer)) return 1;
  BkPlayOptions opt;
  bk_play_options_default(&opt);
  opt.pan = -0.5f;
  if (bk_mixer_load(mixer, beep, &sound) || bk_mixer_play(mixer, sound, &opt, &voice)) return 2;
  if (bk_mixer_render(mixer, 4800, &out)) return 3;
  float peak = 0;
  bk_audio_buffer_level(out, &peak, NULL);
  printf("peak %.3f\n", peak);
  bk_audio_buffer_free(out);
  bk_mixer_free(mixer);
  bk_audio_buffer_free(beep);
  return 0;
}
```

## MP3 notes

**Gapless playback.** MP3 encoders add a little silence at the start and end of the sound (the encoder's delay and
padding), and every decoder adds its own 529 samples of delay. Files made by LAME and most encoders say how much in a
Xing/Info header in the first frame, and brightkiln removes it, so the sound comes out at exactly the length that was
encoded. Without that header there is nothing to go by, and every sample of every frame is returned.

```rust
use brightkiln::audio::decode::decode_file;

// the same 0.4 second sound, encoded twice: with the header, and without it
let with_header = decode_file("tests/assets/audio/mp3/m1_44_st_xing.mp3").unwrap();
let without = decode_file("tests/assets/audio/mp3/m1_44_st_128.mp3").unwrap();
assert_eq!(with_header.frames(), 17640);   // 0.4 s at 44100 Hz, to the sample
assert_eq!(without.frames(), 17 * 1152);   // 17 whole frames
```

**Other things it copes with:** ID3v2 tags in front (one or several), junk between frames (it looks for the next real
frame), the bit reservoir, CRC-protected frames (the checksum is skipped, not checked), and files that start in the
middle of a stream (frames whose data is missing come out silent until enough has been seen).

## Limits and errors

| Limit | Value |
|---|---|
| Channels | 1 to 8 |
| Sample rate | 1,000 to 768,000 Hz |
| One buffer | 2^27 samples, all channels together (about 25 minutes of CD-quality stereo) |
| A file read from disk | 1 GiB |
| FFT size | a power of two, 2 to 2^20 |
| Voices in a mixer | 64 by default; at most 1024 |
| Buses in a mixer | 64, the master included |
| Sounds loaded in a mixer | 4096, and 2^28 samples (1 GiB) in all |
| Pitch, volume | 1/16 to 16; 0 to 16 |
| Effects | 16 per voice or bus; delay time up to 10 s; reverb decay up to 30 s; a voice's tail up to 30 s |
| Pads in a soundboard | 256; polyphony 1 to 32 per pad |
| A layout file | 1 MiB |
| A stream's read-ahead | 0.05 to 30 seconds (and, for short loops, up to 8 times as many blocks as that) |

Going over a limit is an error, never a crash. The constants are `BK_AUDIO_MAX_CHANNELS`, `BK_AUDIO_MIN_SAMPLE_RATE`,
`BK_AUDIO_MAX_SAMPLE_RATE` and `BK_AUDIO_MAX_SAMPLES` in `brightkiln::audio`, and `BK_AUDIO_MAX_FILE_BYTES` in
`brightkiln::audio::decode`.

```rust
use brightkiln::audio::AudioBuffer;

assert!(AudioBuffer::new(500, 1).is_err());     // below 1000 Hz
assert!(AudioBuffer::new(44100, 9).is_err());   // more than 8 channels
assert!(AudioBuffer::silence(44100, 2, usize::MAX / 8).is_err()); // far too long
```

## How it is checked

Decoders are only worth having if they are right, so each is checked against something other than itself:

- **ffmpeg's output.** Test files made by real encoders, with ffmpeg's own decode of each stored beside it as 32-bit
  float. The decoders here must agree sample for sample: 9 Vorbis files, and 17 MP3 files covering every sample rate,
  mono, joint and independent stereo, constant and variable bit rate, short and long blocks, ID3 tags and the Xing header.
  ffmpeg is used only to *make* the test files. No ffmpeg code or library is part of brightkiln.
- **The truth.** Files made from known sine waves must decode to those sine waves, so a decoder and ffmpeg cannot both
  be wrong in the same way.
- **An independent encoder.** The FLAC decoder is checked against an encoder written separately for the tests that uses
  every mode of the format.
- **Damage.** Cut, corrupted and mutated files must never panic or give NaN. A fuzz target (`fuzz/fuzz_targets/decode_audio.rs`) feeds mutated files to every decoder.
- **Deliberate breakage.** Each decoder is broken on purpose in dozens of specific ways (a wrong sign, a table off by
  one, a window shifted), and a test has to fail on every one. A few such breaks went unnoticed at first and each led to a
  better test.

The mixer and the soundboard are checked with exact numbers, since they make sound from known input: a sound played at its own
pitch comes out as a bit-exact copy; the pan law keeps its power; a pitch change is measured with the analysis code and
compared with the ideal sine; fades, ramps and pauses are checked sample by sample; and the same mixer rendered in blocks of 1,
7, 64, 333 or 5999 frames must give identical sound. Layouts are written, read, refused when they make no sense, and loaded
from real files, and a long random sequence of calls must never break either of them. They were broken on purpose too, in more than fifty ways, and a test had to fail on each.

Effects are checked against things they did not come from:

- **Streams against whole decodes.** Every format is read as a stream in pieces of many sizes (1 frame up) and must give
  exactly the samples of decoding the whole file; seeks forwards and backwards must land on the exact frame. A stream voice
  must sound exactly like the same file loaded and played, with every option (pan, pitch, loops and loop points, seeks)
  and in any block size. Underruns, damaged and cut files, many threads pumping at once, and misuse are tested in Rust, C
  and Python; a WAV stream is also checked against the 16-bit values read by hand in C and by Python's `wave` module.
- **scipy.** `scripts/gen_filter_reference.py` designs 16 filters with scipy (its own `butter`, `iirpeak` and `iirnotch`
  where scipy has them, the cookbook's analog prototypes through `scipy.signal.bilinear` for peaks and shelves), checks
  that the routes agree where they overlap, and stores each filter's impulse and step responses (`lfilter`) and its
  magnitude at several frequencies (`freqz`). Ours must match to 1e-6 and 0.001 dB. scipy is used only to make those
  numbers; it is not needed to run the tests and is not part of brightkiln.
- **The transfer function, computed separately.** In the tests, each prototype's H(s) is written out again and evaluated
  through the bilinear map at 11 frequencies; the filter's response, measured from a 65,536-sample impulse response, must
  match in magnitude and phase to 2e-6, for every kind at four settings. Step responses settle where the prototype says
  at 0 Hz, and an alternating signal comes out at its gain at infinity.
- **Exact numbers where there are some.** A delay's echoes are exactly 1, 0.5, 0.25 ... at exactly the right frames; ping-pong
  alternates sides; a still chorus is an exact delay, and a moving one puts each click where the sine says; the damping
  matches the one-pole formula; the compressor settles on its static curve (with the knee joining both lines in value and
  slope) and its attack and release are 63% time constants; the waveshapers give their exact values, and a symmetric one
  only odd harmonics. The reverb's decay is measured by Schroeder's backward integration and must be within 5% of the time
  asked for (0.5, 2 and 8 s); its left and right are uncorrelated, its pre-delay and damping do what they say, and at 30 s
  of decay it falls 50 dB in 25 s without growing.
- **Abuse.** Every effect at the ends of every range, at 1 kHz and 768 kHz sample rates, fed loud noise and square waves,
  with every setting jumping somewhere random every few frames, must stay finite and bounded. Changes are checked for
  clicks (no spike in the second difference); bypassing ends exactly on the dry sound; removing leaves the chain; a voice's
  tail ends when it should, and a tail that would never end fades out at 30 s.
- **Deliberate breakage.** The effects were broken on purpose in 56 ways; a test fails on 55. The other one (still running an effect that
  is fully bypassed) changes no sound, only the work done. Every break that first went unnoticed led to a better test (ten did).

What is not verified: how the reverb *sounds* (only its decay, density and width are measured), and anything by ear on real
hardware.

Sound output is checked in two halves. The logic that does not depend on a platform (the lock the audio thread only tries, the
silent block when it is busy, panic and poisoning handling, starting and stopping, the counters, the real-time pacing of the
silent device) is tested directly. The macOS glue is tested on every platform against a *fake* CoreAudio that insists on being
used correctly: the calls in the order the real one needs, the sizes of the structures, the format set before the callback, the
unit stopped before it is torn down, and everything released after any failure; and the sound that comes out of the callback is
the mixer's. The declarations are also compared with bindings generated mechanically from Apple's own headers (every structure, constant and
function signature), and the real macOS build is type-checked and linted for `aarch64-apple-darwin`. None of that can show
that it sounds right on real hardware, so it was also run on a Mac: the built-in output opened at 48 kHz, stereo, in
512-frame blocks delivered at real-time pace, with no blocks lost, and pan moved the sound the right way. Not yet checked
there: plugging headphones in while it plays, and devices running at 44.1 or 96 kHz.

On **Linux**, ALSA's library is found when an output is opened (`libasound.so.2`), so building needs no ALSA development
files and a machine without ALSA gets an error rather than a program that will not start. The tests run the real library with
ALSA's `null` device (which takes sound faster than it plays it; the output keeps to real time anyway) and its `file` device,
whose output is read back: it is exactly what the mixer renders, sample for sample, and its sine matches a true sine computed
separately. A fake ALSA covers the error paths: a device that refuses float (16-bit is used, rounded correctly), one that
refuses everything, underruns and resumes (recovered), a device that cannot recover (the thread gives up; stop still cleans
up), and stopping promptly when the device never has room. `scripts/check_alsa_decls.sh` compiles every declaration against
ALSA's own header. Not yet run: a real sound card, or PipeWire or PulseAudio behind ALSA.

On **Windows**, the default endpoint is opened in shared mode, event-driven, and fed 32-bit float at the endpoint's own rate
(mono or stereo; the system converts the rest). It is tested on every other platform against a fake WASAPI that checks the
call order, the format, the event set before starting, never writing more than there is room for, every buffer released,
every COM object released exactly once, and COM left as it was found, after every possible failure. The declarations (every
method's slot and arguments, the structures, constants and GUIDs) are compiled against the MinGW-w64 headers by
`scripts/check_wasapi_decls.sh`, and were compared with the `windows` crate's bindings (generated from Microsoft's metadata);
the Windows build is type-checked and linted for `x86_64-pc-windows-gnu`. Not yet run: Windows itself.

The **C and Python interfaces** are checked three ways. Against the Rust API: `tests/ffi_audio.rs` runs the same synthesis,
buffer editing, WAV writing, mixer (buses, effects, the limiter, looping, pitch, pan) and soundboard through the C functions
and through Rust and requires identical samples and bytes; `examples/audio_reference.rs` writes the Rust results for the
Python tests to compare with, bit for bit. Against code that is not ours: the C smoke test compares a sine with libm's and
reads the WAV header and samples by hand; the Python tests compare with Python's `math`, write and read WAV files with the
standard library's `wave` module, check the pan law against its formula, and run white noise through the mixer's low-pass and
through `scipy.signal.lfilter` with `scipy.signal.butter`'s design (within 1e-4; scipy is used only by the tests). Misuse:
null, freed, forged and wrong-kind handles, double frees, stale and made-up ids, null output pointers, every enum out of
range, unterminated pad names, one mixer driven from four threads at once (in Rust, C and Python), a handle freed on one
thread while another renders with it, per-thread error messages, random call sequences (`proptest`), and no handle leaks.

Run the audio tests with `cargo test --lib audio` (about two minutes in a debug build; the decoders are much faster in a
release build: MP3 decodes at over 100 times real time, Ogg Vorbis at about 50 to 150 times).

The test files are in `tests/assets/audio/`, with a README that says where each came from. To regenerate them (you need
ffmpeg; `pip install imageio-ffmpeg` brings one):

```sh
python3 scripts/make_audio_fixtures.py     # WAV, AIFF, CAF, FLAC, Ogg and the other formats
python3 scripts/make_mp3_fixtures.py       # the MP3 files and their ffmpeg reference decodes
```

## Where the numbers come from

Every decoder is written from the published specifications. Almost everything in them is a formula or is stored in the
file itself. MP3 is the exception: it needs two sets of numbers that have no formula, the **Huffman code tables** and the
512-value **synthesis filter window**.

Those two are generated, not typed in, by scripts that check them:

- `scripts/gen_mp3_tables.py` reads the Huffman tables out of the packed form used by
  [minimp3](https://github.com/lieff/minimp3) (released into the public domain, CC0 1.0) and writes
  `src/audio/mp3_tables.rs`. It refuses to write a table that does not have the symbol count the standard gives it, that
  has one code starting another, or whose codes do not fill the code space exactly.
- `scripts/gen_mp3_window.py` *measures* the window: it builds that same public domain decoder as a test tool, feeds it
  random input, and solves for the window that makes a textbook synthesis written here produce the same output. The result
  must be exact to float rounding, made of whole numbers over 65536, and symmetric as the standard says.

Only numbers are used from that project, never its code, and nothing from it is linked or built into brightkiln. To
regenerate either file you need `minimp3.h`, `gcc` and `numpy`:

```sh
python3 scripts/gen_mp3_tables.py path/to/minimp3.h
python3 scripts/gen_mp3_window.py path/to/minimp3.h
```

The filter reference responses in `src/audio/effects_reference.rs` are generated the same way, by
`scripts/gen_filter_reference.py` (it needs numpy and scipy, and checks its own results before writing; see "How it is
checked"). The reverb's delay lengths have no table: they are primes near times spread evenly from 31 to 79 ms, computed
for the mixer's sample rate.
