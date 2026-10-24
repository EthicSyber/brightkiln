#!/usr/bin/env python3
"""Generate the MP3 test files in tests/assets/audio/mp3/ (committed; run this only to regenerate them).

    python3 scripts/make_mp3_fixtures.py

Needs ffmpeg with libmp3lame (`pip install imageio-ffmpeg` bundles one) and numpy. For every variant this writes
NAME.mp3 and NAME.ref.wav: ffmpeg's own decode of that file as 32-bit float, which the decoder written here is checked
against sample for sample.

The sound is not a plain tone. It has sustained chords with slow tremolo, a burst of noise (much data for the Huffman
stage), a train of clicks (forces short blocks), and passages that are the same in both channels or opposite in them
(exercises mid/side stereo). The encoder variants cover the three MPEG versions (44.1/48/32 kHz, 22.05/24/16 kHz and
11.025/12/8 kHz), mono, joint and independent stereo, constant and variable bit rates, an ID3 tag in front, and a Xing/LAME header (which makes players drop the encoder's padding)."""
import os, shutil, subprocess, sys, wave
import numpy as np

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tests", "assets", "audio", "mp3")

def ffmpeg():
    exe = shutil.which("ffmpeg")
    if exe:
        return exe
    import imageio_ffmpeg
    return imageio_ffmpeg.get_ffmpeg_exe()

def sound(rate, channels, seconds):
    rng = np.random.default_rng(1234)
    n = int(rate * seconds)
    t = np.arange(n) / rate
    top = min(rate * 0.45, 12000.0)                   # keep the content inside what the sample rate can hold
    def chord(f0, phase):
        env = 0.6 + 0.4 * np.sin(2 * np.pi * 3.0 * t + phase)
        return env * sum(a * np.sin(2 * np.pi * f0 * k * t + phase * k) for k, a in ((1, 0.30), (1.5, 0.22), (2.01, 0.15)) if f0 * k < top)
    left, right = chord(220.0, 0.0), chord(277.0, 1.3)
    third = n // 5
    noise = rng.standard_normal(n) * np.hanning(n) ** 8        # a swell of broadband noise around the middle
    left = left + 0.30 * noise
    right = right + 0.30 * np.roll(noise, 7)
    for c in (0.62, 0.70, 0.78):                               # clicks: sharp transients force short blocks
        i = int(n * c)
        left[i:i + 3] += 0.9; right[i:i + 3] -= 0.9
    same = (np.arange(n) >= 2 * third) & (np.arange(n) < 2 * third + n // 12)   # mid only: the channels are equal
    right[same] = left[same]
    opp = (np.arange(n) >= 3 * third) & (np.arange(n) < 3 * third + n // 12)    # side only: opposite
    right[opp] = -left[opp]
    out = np.stack([left, right], axis=1) if channels == 2 else ((left + right) / 2)[:, None]
    out = out / (np.max(np.abs(out)) * 1.15)
    return (out * 32767).astype("<i2")

# name, sample rate, channels, seconds, extra ffmpeg arguments
VARIANTS = [
    ("m1_44_st_128",       44100, 2, 0.40, ["-b:a", "128k"]),
    ("m1_44_st_independent", 44100, 2, 0.40, ["-b:a", "192k", "-joint_stereo", "0"]),
    ("m1_44_st_320",       44100, 2, 0.40, ["-b:a", "320k"]),
    ("m1_44_st_vbr0",      44100, 2, 0.40, ["-q:a", "0"]),
    ("m1_44_st_vbr9",      44100, 2, 0.40, ["-q:a", "9"]),
    ("m1_44_st_id3",       44100, 2, 0.40, ["-b:a", "128k", "-metadata", "title=brightkiln test", "-id3v2_version", "3"]),
    ("m1_44_st_xing",      44100, 2, 0.40, ["-b:a", "128k", "-write_xing", "1"]),
    ("m1_44_mono_64",      44100, 1, 0.50, ["-b:a", "64k"]),
    ("m1_48_st_160",       48000, 2, 0.40, ["-b:a", "160k"]),
    ("m1_32_st_96",        32000, 2, 0.50, ["-b:a", "96k"]),
    ("m2_22_st_64",        22050, 2, 0.60, ["-b:a", "64k"]),
    ("m2_24_mono_48",      24000, 1, 0.60, ["-b:a", "48k"]),
    ("m2_16_mono_32",      16000, 1, 0.60, ["-b:a", "32k"]),
    ("m25_11_mono_24",     11025, 1, 0.80, ["-b:a", "24k"]),
    ("m25_12_mono_24",     12000, 1, 0.80, ["-b:a", "24k"]),
    ("m25_8_mono_16",       8000, 1, 1.00, ["-b:a", "16k"]),
    ("m1_44_st_48",        44100, 2, 0.40, ["-b:a", "48k"]),
]

os.makedirs(OUT, exist_ok=True)
exe = ffmpeg()
for name, rate, ch, secs, extra in VARIANTS:
    wav = os.path.join(OUT, name + ".src.wav")
    with wave.open(wav, "wb") as w:
        w.setnchannels(ch); w.setsampwidth(2); w.setframerate(rate)
        w.writeframes(sound(rate, ch, secs).tobytes())
    mp3, ref = os.path.join(OUT, name + ".mp3"), os.path.join(OUT, name + ".ref.wav")
    flags = [] if "-write_xing" in extra else ["-write_xing", "0"]          # without it, nothing is trimmed on decode
    cmd = [exe, "-hide_banner", "-loglevel", "error", "-y", "-i", wav, "-c:a", "libmp3lame", "-ar", str(rate)] + flags + extra + [mp3]
    try:
        subprocess.run(cmd, check=True)
        subprocess.run([exe, "-hide_banner", "-loglevel", "error", "-y", "-i", mp3, "-c:a", "pcm_f32le", ref], check=True)
    finally:
        os.remove(wav)                                # never leave the source sound behind, even if an encode fails
    print("%-22s %6d Hz %d ch  %6d bytes mp3, %6d bytes reference" % (name, rate, ch, os.path.getsize(mp3), os.path.getsize(ref)))
