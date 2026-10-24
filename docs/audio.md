# Audio

brightkiln reads audio files, holds sound in memory, makes sound from nothing, measures it, converts it, and writes
WAV files. Everything here is written in this crate: there are no audio libraries underneath.

**What is not here yet:** playing sound (to the speakers), mixing several sounds, effects and filters, and the Python and C
interfaces. Today audio is a **Rust API**, behind the `audio` feature, which is on by default. Those pieces are planned,
in that order: mixer and soundboard, effects, sound output, then Python and C.

Every example on this page is compiled and run by `cargo test`, from the root of the repository.

- [A first example](#a-first-example)
- [Reading files](#reading-files)
- [The formats](#the-formats)
- [AudioBuffer](#audiobuffer)
- [Writing WAV files](#writing-wav-files)
- [Making sound](#making-sound)
- [Measuring sound](#measuring-sound)
- [Changing the sample rate](#changing-the-sample-rate)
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
