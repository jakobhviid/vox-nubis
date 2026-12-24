#!/usr/bin/env python3
"""Vox Nubis's own ringtones (SPEC.md, "Sounds"), made here from nothing but arithmetic, so they are ours and anyone
can make them again:

    python3 -I shared/assets/ringtones/make.py           write <id>.oga (Linux) and <id>.m4a (the Mac) beside this
                                                         file, and print each tone's loudness and peak
    python3 -I shared/assets/ringtones/make.py --wav DIR also keep the 48 kHz WAV files in DIR

Each tone is synthesized at 48 kHz in mono: struck bars, bells and chimes as sums of decaying partials, the way a
physical instrument's modes ring. Each lasts 3 to 4 seconds: the phrase, faded to silence, and a rest of about a second, so a
player that loops the file rings with a pause between phrases and never cuts a note short. Each is scaled to about -16 LUFS (ITU-R BS.1770's integrated loudness, gated),
or less where that would bring a sample within 1.5 dB of full scale, and dithered to 16 bits.

The order of TONES is the apps' order, and its first is the fallback a ring falls back to on the Mac. The identifiers
are `vox_core::ringtones::OwnTone`'s, the same on both apps.

Python's standard library only; the encoding is GStreamer's (`gst-launch-1.0` with `vorbisenc`, `oggmux`, `fdkaacenc`
and `mp4mux`), which the Fedora toolbox has.
"""

import math
import random
import struct
import subprocess
import sys
import wave
from pathlib import Path

HERE = Path(__file__).resolve().parent
RATE = 48_000
TARGET_LUFS = -16.0
# The highest a sample may reach, in dB of full scale: room for an encoder's overshoot.
CEILING_DB = -1.5


def note(name):
    """A note's frequency in equal temperament, A4 = 440 Hz: `C5`, `F#4`, `Bb3`."""
    steps = {"C": -9, "D": -7, "E": -5, "F": -4, "G": -2, "A": 0, "B": 2}
    semitone = steps[name[0]]
    rest = name[1:]
    if rest.startswith("#"):
        semitone += 1
        rest = rest[1:]
    elif rest.startswith("b"):
        semitone -= 1
        rest = rest[1:]
    octave = int(rest)
    return 440.0 * 2 ** ((semitone + 12 * (octave - 4)) / 12)


def strike(samples, start, frequency, partials, level=1.0, attack=0.004):
    """Adds a struck sound to `samples` at `start` seconds: each partial (ratio to `frequency`, amplitude, decay time
    constant in seconds) a sine decaying exponentially, all faded in over `attack` seconds so nothing clicks. A partial
    above 18 kHz is left out. It stops where every partial has fallen 80 dB."""
    begin = int(start * RATE)
    longest = max(decay for _, _, decay in partials)
    length = min(len(samples) - begin, int(longest * math.log(10_000) * RATE))
    attack_samples = max(1, int(attack * RATE))
    for ratio, amplitude, decay in partials:
        partial = frequency * ratio
        if partial >= 18_000:
            continue
        step = 2 * math.pi * partial / RATE
        fall = math.exp(-1 / (decay * RATE))
        envelope = amplitude * level
        for index in range(length):
            fade = 0.5 - 0.5 * math.cos(math.pi * index / attack_samples) if index < attack_samples else 1.0
            samples[begin + index] += envelope * fade * math.sin(step * index)
            envelope *= fall


def silence(seconds):
    return [0.0] * int(seconds * RATE)


def rest(samples, fade_from, fade_to):
    """Fades the sound out between `fade_from` and `fade_to` seconds (a half cosine) and leaves silence after it, the
    pause before the ring comes round again, so a loop never cuts into a ringing note."""
    begin, end = int(fade_from * RATE), int(fade_to * RATE)
    for index in range(begin, len(samples)):
        if index < end:
            samples[index] *= 0.5 + 0.5 * math.cos(math.pi * (index - begin) / (end - begin))
        else:
            samples[index] = 0.0
    return samples


# The partials, as (ratio, amplitude, decay in seconds).
# A marimba's bar: its first modes near 1 : 4 : 10, the upper ones gone within a tenth of a second, which is the
# wooden knock at the start of each note.
MARIMBA = [(1.0, 1.0, 0.42), (3.93, 0.28, 0.09), (9.8, 0.06, 0.025)]
# A small bell, after Jean-Claude Risset's: inharmonic modes, the low hum longest.
BELL = [(0.56, 0.45, 1.10), (0.92, 0.32, 0.95), (1.0, 1.0, 0.80), (1.19, 0.40, 0.55), (1.71, 0.32, 0.42),
        (2.0, 0.40, 0.30), (2.74, 0.18, 0.22), (3.0, 0.14, 0.16), (3.76, 0.08, 0.12), (4.07, 0.06, 0.10)]
# A celesta's or a glockenspiel's bar, softened: a clear first mode and two faint, quickly gone, inharmonic ones.
CHIME = [(1.0, 1.0, 0.70), (2.756, 0.16, 0.20), (5.404, 0.05, 0.07)]
# One gong of an old telephone's bell, struck by its clapper: bright, ringing on a little after each blow.
GONG = [(1.0, 1.0, 0.16), (2.32, 0.42, 0.10), (4.25, 0.16, 0.06)]


def driftwood():
    """A soft marimba arpeggio, D major rising and turning back, then a rest."""
    samples = silence(3.6)
    for index, (name, level) in enumerate([("D5", 0.85), ("F#5", 0.8), ("A5", 0.85), ("D6", 1.0), ("A5", 0.7), ("F#5", 0.75)]):
        strike(samples, 0.02 + index * 0.17, note(name), MARIMBA, level)
    # The last note again an octave down, under the turn, so the phrase ends at rest.
    strike(samples, 0.02 + 6 * 0.17, note("D5"), MARIMBA, 0.9)
    return rest(samples, 2.0, 2.6)


def lantern():
    """A two-note bell, a rising fourth, and the second struck again softly as the first fades, then a rest."""
    samples = silence(3.8)
    strike(samples, 0.02, note("A4"), BELL, 1.0, attack=0.003)
    strike(samples, 0.52, note("D5"), BELL, 0.9, attack=0.003)
    strike(samples, 1.30, note("D5"), BELL, 0.45, attack=0.003)
    return rest(samples, 2.2, 2.9)


def meadow():
    """A gentle rising chime, G major in four steps and a held top, then a rest."""
    samples = silence(3.5)
    for index, (name, level) in enumerate([("G5", 0.7), ("B5", 0.75), ("D6", 0.85), ("G6", 1.0)]):
        strike(samples, 0.02 + index * 0.21, note(name), CHIME, level, attack=0.006)
    # The top again, softer, a fifth below it as well: the chime settles rather than stops.
    strike(samples, 1.10, note("D6"), CHIME, 0.45, attack=0.006)
    strike(samples, 1.10, note("G6"), CHIME, 0.35, attack=0.006)
    return rest(samples, 2.0, 2.6)


def landline():
    """A classic telephone's double ring, softened: two bells a minor third apart under a clapper striking twenty
    times a second, for 0.4 s, a 0.2 s gap and 0.4 s again, then a two-second rest (the British cadence)."""
    samples = silence(3.0)
    low, high = 620.0, 620.0 * 2 ** (3 / 12)
    for burst in (0.02, 0.62):
        for blow in range(8):
            at = burst + blow * 0.05
            # The clapper's first blows land a little harder; it alternates between the two gongs.
            level = 0.75 if blow < 2 else 0.6
            strike(samples, at, low if blow % 2 == 0 else high, GONG, level, attack=0.002)
    return rest(samples, 1.3, 1.8)


# The apps' order; the first is the fallback.
TONES = [("driftwood", driftwood), ("lantern", lantern), ("meadow", meadow), ("landline", landline)]


def biquad(samples, b, a):
    out = []
    x1 = x2 = y1 = y2 = 0.0
    for x in samples:
        y = b[0] * x + b[1] * x1 + b[2] * x2 - a[1] * y1 - a[2] * y2
        x2, x1, y2, y1 = x1, x, y1, y
        out.append(y)
    return out


def loudness(samples):
    """The integrated loudness in LUFS (ITU-R BS.1770-4) of mono samples at 48 kHz: K-weighted, in 400 ms blocks
    overlapping by 75%, gated at -70 LUFS and then 10 LU below the ungated mean."""
    shelf = biquad(samples, [1.53512485958697, -2.69169618940638, 1.19839281085285], [1.0, -1.69065929318241, 0.73248077421585])
    weighted = biquad(shelf, [1.0, -2.0, 1.0], [1.0, -1.99004745483398, 0.99007225036621])
    block, hop = int(0.4 * RATE), int(0.1 * RATE)
    powers = []
    for start in range(0, len(weighted) - block + 1, hop):
        powers.append(sum(value * value for value in weighted[start:start + block]) / block)

    def lufs(power):
        return -0.691 + 10 * math.log10(power) if power > 0 else -math.inf

    gated = [power for power in powers if lufs(power) > -70]
    if not gated:
        return -math.inf
    relative = lufs(sum(gated) / len(gated)) - 10
    gated = [power for power in gated if lufs(power) > relative]
    return lufs(sum(gated) / len(gated))


def normalized(samples):
    """The samples scaled to the target loudness, or to the ceiling where the target would pass it; with the gain."""
    peak = max(abs(value) for value in samples)
    gain = 10 ** ((TARGET_LUFS - loudness(samples)) / 20)
    gain = min(gain, 10 ** (CEILING_DB / 20) / peak)
    return [value * gain for value in samples]


def write_wav(path, samples, seed):
    """16-bit mono WAV, with triangular dither from a fixed seed, so a run makes the same file."""
    noise = random.Random(seed)
    frames = bytearray()
    for value in samples:
        dithered = value * 32767 + noise.random() - noise.random()
        frames += struct.pack("<h", max(-32768, min(32767, round(dithered))))
    with wave.open(str(path), "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(RATE)
        file.writeframes(bytes(frames))


def encode(wav, out, encoder):
    subprocess.run(["gst-launch-1.0", "-q", "filesrc", f"location={wav}", "!", "wavparse", "!", "audioconvert", "!",
                    "audioresample", "!", *encoder, "!", "filesink", f"location={out}"], check=True)


def main(arguments):
    keep = Path(arguments[arguments.index("--wav") + 1]) if "--wav" in arguments else None
    scratch = keep or HERE / ".wav"
    scratch.mkdir(parents=True, exist_ok=True)
    for seed, (name, make) in enumerate(TONES):
        samples = normalized(make())
        wav = scratch / f"{name}.wav"
        write_wav(wav, samples, seed)
        peak = 20 * math.log10(max(abs(value) for value in samples))
        print(f"{name}: {len(samples) / RATE:.1f} s, {loudness(samples):.1f} LUFS, peak {peak:.1f} dBFS")
        # Vorbis for Linux (GStreamer plays it everywhere); AAC in MPEG-4 for the Mac (AVFoundation's own).
        encode(wav, HERE / f"{name}.oga", ["vorbisenc", "quality=0.5", "!", "oggmux"])
        encode(wav, HERE / f"{name}.m4a", ["fdkaacenc", "bitrate=96000", "!", "mp4mux"])
        if keep is None:
            wav.unlink()
    if keep is None:
        scratch.rmdir()


if __name__ == "__main__":
    main(sys.argv[1:])
