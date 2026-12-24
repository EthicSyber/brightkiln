"""Plays a few sounds through the default sound output, to hear that sound output works.

    python3 demos/audio/sound_demo.py

It plays an arpeggio that moves from the left speaker to the right, then a short beat from a soundboard (a kick, and a
hi-hat that is cut off by the next one), and prints how the audio thread did. Nothing is read from disk. `--silent`
needs no sound card: it does everything and nothing is heard. `--out FOLDER` plays nothing either: it writes what would
have been heard to sound.wav, with a log.
"""
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]

import brightkiln as bk
import demo_common as demo
from brightkiln import audio

RATE = 48000


def play(mixer, wait):
    """Plays it all on a mixer; `wait(ms)` lets the sound go on for so many milliseconds."""
    rate = mixer.sample_rate

    # 1. an A major arpeggio, panned from left to right
    for i, name in enumerate(("A4", "C#5", "E5", "A5")):
        note = audio.tone(audio.note_frequency(name), 0.7, wave="triangle", sample_rate=rate, amplitude=0.4)
        note.envelope(0.01, 0.12, 0.4, 0.35)
        mixer.play(mixer.load(note), pan=-0.8 + 0.5333 * i)
        wait(280)
    wait(800)

    # 2. a beat from a soundboard: a kick, and a hi-hat whose pads choke each other
    kick = audio.sweep(150, 40, 0.3, sample_rate=rate, amplitude=0.9).envelope(0.001, 0.25, 0.0, 0.04)
    hat = audio.noise(0.25, "white", sample_rate=rate, amplitude=0.25, seed=7).envelope(0.0, 0.2, 0.0, 0.04)
    with audio.Soundboard(mixer, "demo beat") as board:
        kick_pad = board.add_pad(audio.Pad("kick", polyphony=1), kick)
        hat_pad = board.add_pad(audio.Pad("hat", choke_group=1, volume=0.6, pan=0.3), hat)
        for step in range(16):
            if step % 4 == 0:
                board.press(kick_pad)
            board.press(hat_pad)
            wait(125)  # 8 steps a second: 120 beats a minute in eighth notes
        wait(600)


def write(folder):
    """Writes what would be heard: the mixer rendered by hand instead of by a sound card."""
    golden = demo.Golden(folder)
    with audio.Mixer(RATE, 2) as mixer:
        heard = audio.AudioBuffer(RATE, 2, 0)

        def wait(ms):
            sound = mixer.render(ms * RATE // 1000)
            heard.append(sound)
            golden.log(f"{sound.frames} frames, {mixer.voice_count} voices left, peak {sound.peak():.6f}")

        play(mixer, wait)
    heard.save_wav(golden.path("sound.wav"))
    golden.close()


def main():
    opts = demo.Options(sys.argv[1:])
    if opts.out:
        write(opts.out)
        return
    try:
        silent = "--silent" in sys.argv
        output = audio.AudioOutput.silent(RATE, 2) if silent else audio.AudioOutput.default()
    except bk.BrightkilnError as e:
        sys.exit(f"could not open the sound output: {e}")
    with output:
        print(f"sound output open: {output.sample_rate} Hz, {output.channels} channel(s)", flush=True)
        play(output.mixer, lambda ms: time.sleep(ms / 1000))
        s = output.status()
        print(f"{s['callbacks']} blocks, {s['frames']} frames; {s['contended']} blocks lost to contention, "
              f"{s['panics']} to panics")


if __name__ == "__main__":
    main()
