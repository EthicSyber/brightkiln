"""The Python audio API.

Three kinds of check:
- against the Rust API: examples/audio_reference.rs writes what Rust produces for fixed scenarios, and the same scenarios
  through Python (and so the C API) must give the same samples, bit for bit;
- against code that is not ours: Python's ``math`` for oscillators and note frequencies, the standard library's ``wave``
  module for WAV files, ``scipy.signal`` for the low-pass filter (only in the tests; nothing ships with scipy);
- misuse: closed objects, forged and freed handles, wrong types, out-of-range numbers, and threads.
"""
import array
import gc
import math
import os
import shutil
import subprocess
import sys
import threading
import wave

import pytest

import brightkiln as bk
from brightkiln import audio

ROOT = os.path.join(os.path.dirname(__file__), "..", "..")


@pytest.fixture(scope="module")
def ref(tmp_path_factory):
    """The Rust API's results (built and run once per test session)."""
    cargo = shutil.which("cargo")
    if cargo is None:
        pytest.fail("cargo is needed to make the Rust reference results")
    out = tmp_path_factory.mktemp("audio_reference")
    subprocess.run([cargo, "run", "--quiet", "--example", "audio_reference", "--", str(out)], cwd=ROOT, check=True)

    class Ref:
        def f32(self, name):
            a = array.array("f")
            with open(out / f"{name}.f32", "rb") as f:
                a.frombytes(f.read())
            if sys.byteorder != "little":
                a.byteswap()
            return a

        def bytes(self, name):
            return (out / name).read_bytes()

    return Ref()


def same(buf, expected):
    got = buf.samples()
    assert len(got) == len(expected)
    assert got.tobytes() == expected.tobytes(), "differs from the Rust result"


# ---------------------------------------------------------------- against the Rust API


def test_synthesis_matches_rust(ref):
    same(audio.tone(220, 0.3, wave="saw", amplitude=0.6), ref.f32("tone_saw"))
    same(audio.tone(110, 0.05, wave="pulse", pulse_width=0.25, sample_rate=22050, amplitude=0.9), ref.f32("tone_pulse"))
    same(audio.sweep(100, 4000, 0.2, wave="triangle", sample_rate=44100, amplitude=0.7), ref.f32("sweep"))
    pink = audio.noise(0.1, kind="pink", sample_rate=32000, amplitude=0.8, seed=7)
    same(pink, ref.f32("noise_pink"))
    same(pink.envelope(0.01, 0.02, 0.6, 0.03), ref.f32("noise_pink_adsr"))


def test_buffer_editing_matches_rust(ref):
    b = audio.tone(330, 0.1, wave="square", sample_rate=16000, amplitude=0.9)
    b.gain_db(-3).fade_in(200).fade_out(300).reverse()
    b.normalize(0.7)
    b.mix_in(b.copy(), offset=400, gain=0.5)
    same(b.resampled(44100).to_channels(2).slice(100, 3000), ref.f32("edited"))


def test_wav_bytes_match_rust(ref):
    saw = audio.tone(220, 0.3, wave="saw", amplitude=0.6)
    assert saw.to_wav("pcm24") == ref.bytes("saw_pcm24.bin")
    assert saw.to_wav() == ref.bytes("saw_pcm16.bin")


def test_mixer_matches_rust(ref):
    saw = audio.tone(220, 0.3, wave="saw", amplitude=0.6)
    m = audio.Mixer(48000, 2)
    s = m.load(saw)
    blip = m.load(audio.tone(880, 0.25, sample_rate=22050))
    sfx = m.add_bus("sfx")
    m.set_bus_volume(sfx, 0.7)
    m.add_effect(audio.Filter("peak", 900, q=2.0, gain_db=6.0), bus=sfx)
    m.add_effect(audio.Reverb(decay_secs=0.8), bus=audio.MASTER, index=0)
    m.set_limiter(True, 0.8, 0.05)
    v = m.play(s, bus=sfx, pan=-0.3, pitch=1.5, loops=3)
    m.add_effect(audio.Distortion(shape=[-1.0, -0.3, 0.0, 0.5, 1.0]), voice=v)
    m.add_effect(audio.Chorus.flanger(), voice=v)
    w = m.play(blip, delay=1000, volume=0.8, pan=0.6, fade_in=64)
    m.add_effect(audio.Delay(time_secs=0.03, feedback=0.5, ping_pong=True), voice=w)
    m.add_effect(audio.Compressor(threshold_db=-20), voice=w)
    out = m.render(6000)
    m.stop(w, fade=500)
    m.set_volume(v, 0.5)
    out.append(m.render(12000))
    same(out, ref.f32("mixer"))


def test_soundboard_matches_rust(ref):
    m = audio.Mixer(44100, 2)
    m.set_bus_volume(m.add_bus("drums"), 0.8)
    board = audio.Soundboard(m, "kit")
    hat = audio.noise(0.2, sample_rate=44100, amplitude=0.4, seed=3)
    board.add_pad(audio.Pad("closed", bus="drums", choke_group=1, key=104), hat)
    board.add_pad(audio.Pad("open", bus="drums", choke_group=1, pitch=-5, pan=0.4), hat)
    board.add_pad(audio.Pad("drone", mode="hold", fade_out_ms=20), audio.tone(220, 0.3, wave="saw", amplitude=0.6))
    board.press(1)
    board.press(2)
    out = m.render(3000)
    assert board.press_key(104) == [0]
    board.release(2)
    out.append(m.render(5000))
    same(out, ref.f32("soundboard"))
    assert board.to_json() == ref.bytes("soundboard.json").decode()


# ---------------------------------------------------------------- against code that is not ours


def test_sine_matches_math_sin():
    b = audio.tone(440, 0.05, sample_rate=48000, amplitude=0.5)
    worst = max(abs(s - 0.5 * math.sin(2 * math.pi * 440 * i / 48000)) for i, s in enumerate(b.samples()))
    assert worst < 1e-5


def test_note_frequencies_follow_equal_temperament():
    for name, midi in [("A4", 69), ("C4", 60), ("C#3", 49), ("Bb2", 46), ("C-1", 0)]:
        want = 440 * 2 ** ((midi - 69) / 12)
        assert audio.note_frequency(name) == pytest.approx(want, rel=1e-12)
        assert audio.midi_frequency(midi) == pytest.approx(want, rel=1e-12)


def test_measuring():
    rate = 44100
    tone = audio.tone(1234.5, 0.5, sample_rate=rate, amplitude=0.8)
    assert abs(audio.goertzel(tone, 1234.5) - 0.8) < 0.02 and audio.goertzel(tone, 5000) < 0.01
    assert audio.goertzel(tone.samples(), 1234.5, sample_rate=rate) == audio.goertzel(tone, 1234.5)
    assert audio.goertzel(tone, 1234.5, sample_rate=rate) == audio.goertzel(tone, 1234.5)
    assert audio.goertzel([], 440) == audio.goertzel([1.0], 440) == audio.goertzel(tone, math.nan) == 0
    assert abs(tone.dominant_frequency() - 1234.5) < 0.5
    assert abs(tone.to_channels(2).dominant_frequency() - 1234.5) < 0.5
    assert audio.AudioBuffer(rate, 1, 5000).dominant_frequency() is None
    assert audio.tone(440, 0.001).dominant_frequency() is None  # too short
    assert len(audio.spectrum([], 8)) == 5
    for size in (0, 3, 2**21):
        with pytest.raises(audio.AudioError) as e:
            audio.spectrum(tone, size)
        assert e.value.kind == "invalid"
    for stereo in (lambda b: audio.spectrum(b, 8), lambda b: audio.goertzel(b, 440)):
        with pytest.raises(ValueError, match="2 channels"):
            stereo(tone.to_channels(2))
    with pytest.raises(ValueError, match="44100"):
        audio.goertzel(tone, 440, sample_rate=48000)
    with pytest.raises(TypeError):
        audio.goertzel(tone, "A4")


def test_the_spectrum_matches_numpy():
    np = pytest.importorskip("numpy")
    x = np.random.default_rng(5).uniform(-1, 1, 1000)
    x32 = x.astype(np.float32)
    for size in (2, 256, 4096):
        part = np.zeros(size)
        part[:min(size, 1000)] = x32[:size]
        window = 0.5 - 0.5 * np.cos(2 * np.pi * np.arange(size) / size)
        want = 2 * np.abs(np.fft.rfft(part * window)) / window.sum()
        assert np.allclose(audio.spectrum(x32, size), want, atol=1e-6)
        assert np.allclose(audio.spectrum(array.array("f", x32), size), want, atol=1e-6)


def test_wav_written_here_reads_with_the_wave_module(tmp_path):
    b = audio.AudioBuffer.from_samples([0.0, 0.5, -0.5, 1.0, -1.0, 0.25] * 50, 22050, 2)
    path = tmp_path / "x.wav"
    b.save_wav(path)
    with wave.open(str(path)) as w:
        assert (w.getnchannels(), w.getsampwidth(), w.getframerate(), w.getnframes()) == (2, 2, 22050, 150)
        frames = array.array("h", w.readframes(150))
    if sys.byteorder != "little":
        frames.byteswap()
    assert frames == b.to_i16()
    assert list(frames[:6]) == [0, 16384, -16384, 32767, -32767, 8192] or list(frames[:6]) == [
        0, 16384, -16384, 32767, -32768, 8192]


def test_wav_from_the_wave_module_decodes(tmp_path):
    samples = array.array("h", [int(10000 * math.sin(i / 7)) for i in range(3000)])
    path = tmp_path / "y.wav"
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(11025)
        data = array.array("h", samples)
        if sys.byteorder != "little":
            data.byteswap()
        w.writeframes(data.tobytes())
    b = audio.load(path)
    assert (b.sample_rate, b.channels, b.frames) == (11025, 1, 3000)
    assert b.to_i16() == samples
    assert audio.detect_format(path.read_bytes()) == "wav"


def test_low_pass_matches_scipy():
    signal = pytest.importorskip("scipy.signal")
    noise = audio.noise(0.2, sample_rate=48000, amplitude=0.5, seed=11)
    m = audio.Mixer(48000, 1)
    m.add_effect(audio.Filter("low_pass", 1000), bus=audio.MASTER)
    m.play(m.load(noise))
    got = m.render(noise.frames).samples()
    b, a = signal.butter(2, 1000, fs=48000)
    want = signal.lfilter(b, a, noise.samples())
    # the effect fades in over its first few milliseconds; after that it is the filter alone
    err = max(abs(g - w) for g, w in zip(got[2000:], want[2000:]))
    assert err < 1e-4, err


def test_pan_is_equal_power():
    m = audio.Mixer(8000, 2)
    s = m.load(audio.AudioBuffer.from_samples([0.5] * 400, 8000))
    for pan in (-1.0, -0.4, 0.0, 0.7, 1.0):
        m.stop_all()
        m.play(s, pan=pan)
        out = m.render(200).samples()
        left, right = out[2 * 150], out[2 * 150 + 1]
        angle = (pan + 1) * math.pi / 4
        assert left == pytest.approx(0.5 * math.cos(angle), abs=1e-6)
        assert right == pytest.approx(0.5 * math.sin(angle), abs=1e-6)


# ---------------------------------------------------------------- the API itself


def test_mixer_voice_and_bus_lifecycle():
    m = audio.Mixer(8000, 2)
    s = m.load(audio.tone(200, 0.1, sample_rate=8000))
    assert m.sound_frames(s) == 800
    v = m.play(s)
    assert m.is_playing(v) and m.voice_count == 1
    assert m.pause(v) and m.resume(v)
    m.render(100)
    assert m.position(v) == pytest.approx(100)
    assert m.stop(v) and not m.stop(v)
    m.render(10)
    assert m.events() == [("finished", v)]
    assert m.position(v) is None
    bus = m.add_bus("ui")
    assert m.bus("ui") == bus and m.bus("nope") is None and m.bus_count == 2
    m.set_bus_muted(bus, True)
    assert m.bus_info(bus) == {"name": "ui", "parent": 0, "volume": 1.0, "muted": True}
    assert m.unload(s) and not m.unload(s)
    with pytest.raises(bk.BrightkilnError, match="not loaded"):
        m.play(s)


def test_loops_and_i16_input():
    m = audio.Mixer(8000, 1)
    s = m.load(audio.AudioBuffer.from_i16([0, 16384, -16384, 32767] * 20, 8000))
    assert m.load(audio.AudioBuffer.from_samples([0.0, 0.5, -0.5, 32767 / 32768] * 20, 8000)) != s
    first = m.render(0)
    once, twice, forever = m.play(s), m.play(s, loops=2), m.play(s, loops=0)
    m.render(100)
    assert not m.is_playing(once) and m.is_playing(twice) and m.is_playing(forever)
    m.render(100)
    assert not m.is_playing(twice) and m.is_playing(forever)
    b = audio.AudioBuffer.from_i16([0, 16384, -16384, -32768], 8000)
    assert list(b.samples()) == [0.0, 0.5, -0.5, -1.0]
    assert first.frames == 0


def test_effects_read_back_and_change():
    m = audio.Mixer(48000, 2)
    eid = m.add_effect(audio.Filter("high_shelf", 3000, gain_db=-4), bus=audio.MASTER)
    e = m.get_effect(eid)
    assert isinstance(e, audio.Filter) and e.filter_kind == "high_shelf" and e.gain_db == -4
    assert m.set_effect(eid, audio.Filter("low_pass", 500))
    assert m.get_effect(eid).freq_hz == 500
    with pytest.raises(bk.BrightkilnError, match="filter, not a reverb"):
        m.set_effect(eid, audio.Reverb())
    assert m.set_bypassed(eid) and m.is_bypassed(eid)
    curve = [-1.0, 0.0, 0.25, 1.0]
    did = m.add_effect(audio.Distortion(shape=curve), bus=audio.MASTER, index=0)
    assert m.effects(bus=audio.MASTER) == [did, eid]
    assert m.get_effect(did).shape == curve
    assert m.remove_effect(eid) and m.get_effect(eid) is None
    assert m.get_effect(12345) is None
    with pytest.raises(TypeError, match="exactly one"):
        m.effects()
    with pytest.raises(TypeError, match="no setting"):
        audio.Reverb(size=3)
    with pytest.raises(ValueError, match="kind"):
        m.add_effect(audio.Filter("bandstop", 100), bus=0)


def test_soundboard_layout_round_trip(tmp_path):
    audio.tone(300, 0.1).save_wav(tmp_path / "beep.wav")
    m = audio.Mixer()
    board = audio.Soundboard(m, "fx")
    board.add_pad(audio.Pad("beep", file="beep.wav", key=32, mode="loop"), audio.load(tmp_path / "beep.wav"))
    board.add_pad("empty")
    board.add_pad(audio.Pad("missing", file="gone.wav"))
    board.set_pad(1, volume=0.5)
    assert board.pad(1).volume == 0.5 and not board.has_sound(1)
    board.save(tmp_path / "fx.json")
    m2 = audio.Mixer()
    again = audio.Soundboard.load(m2, tmp_path / "fx.json")
    assert len(again) == 3 and again.has_sound(0) and not again.has_sound(2)
    assert again.pad(0) == board.pad(0)
    assert len(again.problems) == 1 and "missing" in again.problems[0]
    assert again.press(0) is not None and again.is_active(0)
    assert again.press(0) is None and not again.is_active(0)  # a loop pad's second press stops it
    with pytest.raises(bk.BrightkilnError, match="no pad"):
        again.press(7)
    with pytest.raises(ValueError, match="mode"):
        again.set_pad(0, mode="toggle")
    outside = '{"format": "brightkiln-soundboard", "version": 1, "name": "x", "pads": [{"name": "a", "file": "../../etc/passwd"}]}'
    sneaky = audio.Soundboard.from_json(audio.Mixer(), outside, str(tmp_path))
    assert not sneaky.has_sound(0) and sneaky.problems


def test_silent_output_plays_to_the_end():
    with audio.AudioOutput.silent(44100, 2) as out:
        assert (out.sample_rate, out.channels) == (44100, 2)
        v = out.mixer.play(out.mixer.load(audio.tone(500, 0.05, sample_rate=22050)))
        for _ in range(500):
            if not out.mixer.is_playing(v):
                break
            threading.Event().wait(0.01)
        assert not out.mixer.is_playing(v)
        st = out.status()
        assert st["callbacks"] > 0 and st["panics"] == 0
        mixer = out.mixer
    with pytest.raises(bk.BrightkilnError, match="closed"):
        out.status()
    mixer.render(10)  # the mixer outlives the output


def test_default_output_opens_or_says_why():
    try:
        out = audio.AudioOutput.default()
    except bk.BrightkilnError as e:
        assert "sound device error" in str(e) and len(str(e)) > 40
        pytest.skip(f"no sound device here: {e}")
    with out:
        assert out.sample_rate > 0 and out.channels in (1, 2)


# ---------------------------------------------------------------- misuse


def test_closed_objects_raise_and_close_twice_is_harmless():
    b = audio.tone(100, 0.01)
    b.close()
    b.close()
    with pytest.raises(bk.BrightkilnError, match="closed"):
        b.peak()
    m = audio.Mixer()
    m.close()
    with pytest.raises(bk.BrightkilnError, match="closed"):
        m.play(1)


def test_forged_freed_and_wrong_kind_handles_are_reported():
    b = audio.tone(100, 0.01)
    h = b._handle
    b.close()
    forged = audio.AudioBuffer(_handle=h)  # the number of a buffer that has been freed
    with pytest.raises(bk.BrightkilnError, match="not a live handle"):
        forged.peak()
    with pytest.raises(bk.BrightkilnError, match="freed"):
        forged.close()  # a double free reaches the library and is refused
    m = audio.Mixer()
    as_buffer = audio.AudioBuffer(_handle=m._handle)
    with pytest.raises(bk.BrightkilnError, match="a mixer, not an audio buffer"):
        as_buffer.samples()
    as_buffer._h = None
    with pytest.raises(bk.BrightkilnError, match="not a live handle"):
        audio.Mixer(_handle=0xDEADBEEF).render(1)
    with pytest.raises(bk.BrightkilnError, match="null handle"):
        audio.Mixer(_handle=0).render(1)


def test_bad_arguments_are_refused_before_c():
    m = audio.Mixer()
    for bad, err in [(-1, ValueError), (2**64, ValueError), (1.5, TypeError), (True, TypeError), ("1", TypeError)]:
        with pytest.raises(err):
            m.play(bad)
    with pytest.raises(ValueError):
        audio.AudioBuffer(48000, 70000)
    with pytest.raises(ValueError):
        m.play(1, priority=256)
    with pytest.raises(TypeError):
        m.load([0.0, 1.0])
    with pytest.raises(ValueError, match="format"):
        audio.tone(100, 0.01).to_wav("mp3")
    with pytest.raises(bk.BrightkilnError, match="invalid argument"):
        audio.tone(float("nan"), 0.1)
    with pytest.raises(bk.BrightkilnError, match="file error"):
        audio.load("/no/such/file.wav")
    with pytest.raises(bk.BrightkilnError, match="decode error"):
        audio.loads(b"not audio at all")
    with pytest.raises(bk.BrightkilnError, match="whole number"):
        m.render_into(array.array("f", [0.0] * 3))


def test_objects_work_from_other_threads():
    m = audio.Mixer(48000, 2)
    s = m.load(audio.tone(440, 0.02))
    made = {}
    t = threading.Thread(target=lambda: made.update(buf=audio.tone(300, 0.01)))
    t.start()
    t.join()
    assert made["buf"].frames == 480  # made on another thread, used on this one
    errors = []

    def worker():
        try:
            for _ in range(100):
                v = m.play(s)
                m.render(256)
                m.stop(v, fade=10)
                m.events()
        except Exception as e:  # pragma: no cover - reported below
            errors.append(e)

    threads = [threading.Thread(target=worker) for _ in range(4)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    assert not errors
    closer = threading.Thread(target=made["buf"].close)
    closer.start()
    closer.join()
    with pytest.raises(bk.BrightkilnError, match="closed"):
        made["buf"].peak()


def test_each_thread_reads_its_own_error():
    seen = {}

    def fail_here():
        try:
            audio.note_frequency("Z9")
        except bk.BrightkilnError as e:
            seen["other"] = str(e)

    try:
        audio.AudioBuffer(1, 1)
    except bk.BrightkilnError as e:
        mine = str(e)
    t = threading.Thread(target=fail_here)
    t.start()
    t.join()
    assert "note" in seen["other"] and "sample rate" in mine.lower()
    assert "note" not in audio._message()


def test_no_native_objects_leak():
    gc.collect()
    before = audio.live_handles()
    for _ in range(20):
        m = audio.Mixer()
        b = audio.Soundboard(m)
        b.add_pad("x", audio.tone(100, 0.01))
        m.render(64)
        with audio.AudioOutput.silent() as o:
            o.mixer.load(audio.tone(100, 0.01))
    del m, b, o
    gc.collect()
    assert audio.live_handles() == before


# ---------------------------------------------------------------- streaming

ASSETS = os.path.join(ROOT, "tests", "assets", "audio")


def asset(name):
    return os.path.join(ASSETS, name)


def read_whole_stream(stream, piece):
    out = array.array("f")
    while True:
        b = stream.read(piece)
        if b is None:
            return out
        out.extend(b.samples())


def test_a_stream_reads_and_plays_like_the_rust_api(ref):
    s = audio.AudioStream.open(asset("stereo_44k.mp3"))
    assert read_whole_stream(s, 1500).tobytes() == ref.f32("stream_read").tobytes()
    assert s.status()["finished"] and s.state == "decoder" and s.error is None
    s.close()
    m = audio.Mixer(48000, 2)
    s = audio.AudioStream(asset("stereo_44k.ogg"))
    v = m.play_stream(s, volume=0.7, pan=-0.3, pitch=0.9, loops=2, buffer=0.1, reading="manual")
    assert s.state == "playing"
    out = array.array("f")
    for k in range(40):
        if k == 10:
            assert m.seek(v, 9000)
        s.pump()
        out.extend(m.render(1200).samples())
    assert out.tobytes() == ref.f32("stream_voice").tobytes()


def test_a_streamed_wav_gives_the_samples_the_wave_module_reads():
    with wave.open(asset("stereo_44k.wav")) as w:
        assert w.getsampwidth() == 2
        raw = array.array("h", w.readframes(w.getnframes()))
        if sys.byteorder != "little":
            raw.byteswap()
        rate, ch, n = w.getframerate(), w.getnchannels(), w.getnframes()
    with audio.AudioStream.from_bytes(open(asset("stereo_44k.wav"), "rb").read()) as s:
        assert (s.format, s.sample_rate, s.channels, s.frames) == ("wav", rate, ch, n)
        assert s.duration == n / rate
        got = read_whole_stream(s, 777)
        assert list(got) == [x / 32768.0 for x in raw]
        s.seek(1000)
        assert s.position == 1000
        assert list(s.read(3).samples()) == [x / 32768.0 for x in raw[2000:2006]]


def test_every_format_streams_and_names_itself():
    for name, fmt in [("stereo_44k.flac", "flac"), ("stereo_44k.ogg", "ogg"), ("stereo_44k.mp3", "mp3"),
                      ("tone.aiff", "aiff"), ("tone.caf", "caf")]:
        with audio.AudioStream(asset(name)) as s:
            assert s.format == fmt
            whole = audio.load(asset(name))
            assert (s.sample_rate, s.channels) == (whole.sample_rate, whole.channels)
            assert read_whole_stream(s, 4096).tobytes() == whole.samples().tobytes(), name


def test_a_cut_short_stream_plays_to_the_cut_and_says_why():
    data = open(asset("stereo_44k.flac"), "rb").read()
    short = data[: len(data) * 2 // 3]
    s = audio.AudioStream.from_bytes(short)
    got = read_whole_stream(s, 1000)
    assert got.tobytes() == audio.loads(short).samples().tobytes()
    assert s.error
    m = audio.Mixer(44100, 2)
    s = audio.AudioStream.from_bytes(short)
    v = m.play_stream(s, buffer=0.2, reading="manual")
    for _ in range(len(got) // 2048 + 4):
        s.pump()
        m.render(1024)
    assert not m.is_playing(v)
    st = s.status()
    assert st["state"] == "closed" and st["finished"] and st["error"]


def test_stream_misuse_raises():
    with pytest.raises(bk.BrightkilnError, match="file error"):
        audio.AudioStream(asset("no-such-file.ogg"))
    with pytest.raises(bk.BrightkilnError, match="decode error"):
        audio.AudioStream.from_bytes(b"\x07" * 300)
    with pytest.raises(TypeError):
        audio.AudioStream.from_bytes("text")
    with pytest.raises(TypeError):
        audio.AudioStream()
    m = audio.Mixer()
    s = audio.AudioStream(asset("stereo_44k.wav"))
    with pytest.raises(bk.BrightkilnError, match="not been played"):
        s.pump()
    with pytest.raises(TypeError):
        m.play_stream(audio.load(asset("stereo_44k.wav")))
    with pytest.raises(ValueError):
        m.play_stream(s, reading="sometimes")
    with pytest.raises(ValueError):
        s.read(0)
    for bad in [dict(buffer=0.001), dict(buffer=float("nan")), dict(bus=99), dict(volume=float("nan")), dict(start=10**9)]:
        with pytest.raises(bk.BrightkilnError):
            m.play_stream(s, **bad)
        assert s.state == "decoder", f"{bad} left the stream usable"
    v = m.play_stream(s)
    with pytest.raises(bk.BrightkilnError, match="played already"):
        m.play_stream(s)
    with pytest.raises(bk.BrightkilnError, match="no longer be read"):
        s.read()
    with pytest.raises(bk.BrightkilnError, match="no longer be read"):
        s.seek(0)
    with pytest.raises(bk.BrightkilnError, match="invalid argument"):
        m.seek(v, 10**9)
    with pytest.raises(ValueError):
        m.seek(v, -1)
    assert not m.seek(v + 999, 0)
    s.close()
    with pytest.raises(bk.BrightkilnError, match="closed"):
        s.status()
    assert m.is_playing(v), "closing the stream leaves its voice playing"
    m.stop(v)


def test_a_manual_stream_that_is_not_pumped_runs_dry():
    m = audio.Mixer(48000, 2)
    s = audio.AudioStream(asset("stereo_44k.wav"))
    v = m.play_stream(s, buffer=0.05, reading="manual")
    cap = s.status()["capacity_frames"]
    assert cap > 0 and s.status()["buffered_frames"] > 0
    for _ in range(cap // 1200 + 4):  # past what was read ahead; time enough for a reader thread, were there one
        out = m.render(1200)
        threading.Event().wait(0.015)
    st = s.status()
    assert st["state"] == "playing" and st["buffered_frames"] == 0 and st["underruns"] > 0, st
    assert not any(out.samples()) and m.is_playing(v)
    assert s.pump() and s.status()["buffered_frames"] > 0
    assert any(m.render(1200).samples())
    s.close()


def test_a_stream_whose_voice_cannot_start_is_closed_with_the_reason():
    m = audio.Mixer(48000, 2)
    m.max_voices = 1
    busy = audio.AudioStream(asset("stereo_44k.ogg"))
    v = m.play_stream(busy, priority=200)
    s = audio.AudioStream(asset("stereo_44k.wav"))
    with pytest.raises(bk.BrightkilnError, match="busy"):
        m.play_stream(s, priority=10)
    st = s.status()
    assert st["state"] == "closed" and st["finished"] and "busy" in st["error"], st
    assert s.state == "closed" and not s.pump()
    with pytest.raises(bk.BrightkilnError, match="played already"):
        m.play_stream(s)
    assert m.is_playing(v)
    s.close()
    busy.close()


def test_streams_play_through_an_output_from_several_threads():
    gc.collect()
    before = audio.live_handles()
    with audio.AudioOutput.silent(48000, 2) as out:
        errors = []

        def play(name):
            try:
                with audio.AudioStream(asset(name)) as s:
                    v = out.mixer.play_stream(s, volume=0.5)
                    assert s.status()["capacity_frames"] > 0
                    out.mixer.seek(v, 100)
                    for _ in range(50):
                        if s.state == "closed":
                            break
                        threading.Event().wait(0.02)
                    assert s.state == "closed", s.status()
                    assert s.status()["frames"] is not None
            except Exception as e:  # pragma: no cover - reported below
                errors.append(e)

        threads = [threading.Thread(target=play, args=(n,)) for n in
                   ["stereo_44k.flac", "stereo_44k.ogg", "stereo_44k.mp3", "stereo_44k.wav"]]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        assert not errors, errors
        assert out.status()["panics"] == 0
    out.mixer.close()  # an output's mixer outlives it, for rendering by hand
    gc.collect()
    assert audio.live_handles() == before


def _asset(name):
    return os.path.join(ROOT, "tests", "assets", "audio", name)


def test_errors_are_audio_errors_with_a_kind():
    """0.36: `AudioError` (a `BrightkilnError`) with the C status's kind."""
    with pytest.raises(audio.AudioError) as e:
        audio.load(_asset("tone_aac.m4a"))
    assert (e.value.kind, e.value.code) == ("unsupported", -10)
    with pytest.raises(audio.AudioError) as e:
        audio.loads(b"not audio at all")
    assert e.value.kind == "decode" and isinstance(e.value, bk.BrightkilnError)
    with pytest.raises(audio.AudioError) as e:
        audio.load("/no/such/file.wav")
    assert e.value.kind == "io"
    with pytest.raises(audio.AudioError) as e:
        audio.Mixer(0, 2)
    assert e.value.kind == "invalid"


def test_a_control_cancels_decoding_and_streams():
    """``control=``: with the flag not set the results are the plain calls'; set, `audio.Cancelled`, which is
    `brightkiln.Cancelled` and an `AudioError` too."""
    path = _asset("tone.flac")
    with open(path, "rb") as f:
        data = f.read()
    c = bk.Control()
    assert audio.load(path, control=c).samples() == audio.load(path).samples()
    assert audio.loads(data, control=c).samples() == audio.loads(data).samples()
    s = audio.AudioStream.open(path, control=c)
    s.seek(1000, control=c)
    assert s.position == 1000
    c.cancel()
    for call in (lambda: audio.load(path, control=c), lambda: audio.loads(data, control=c),
                 lambda: audio.AudioStream.open(path, control=c), lambda: audio.AudioStream.from_bytes(data, control=c),
                 lambda: s.seek(2000, control=c)):
        with pytest.raises(audio.Cancelled) as e:
            call()
        assert isinstance(e.value, bk.Cancelled) and isinstance(e.value, audio.AudioError)
        assert e.value.kind == "cancelled"
    assert s.position == 1000
    with pytest.raises(TypeError):
        audio.load(path, control=object())
    s.close()


def test_a_decode_under_way_is_cancelled_from_another_thread():
    with open(_asset("stereo_44k.mp3"), "rb") as f:
        data = f.read() * 400
    c = bk.Control()
    t = threading.Timer(0.005, c.cancel)
    t.start()
    with pytest.raises(audio.Cancelled):
        audio.loads(data, control=c)
    t.join()
