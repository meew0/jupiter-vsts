#!/usr/bin/env python3
"""Writes two short synthetic phrases for Chaldene's screenshot, so that it needs no sample
files of anybody's: a bowed string and a mallet instrument.

    samples.py <directory>   ->   <directory>/bowed.wav, <directory>/mallets.wav
"""
import array
import math
import os
import sys
import wave

SR = 44100
TAU = 2 * math.pi


def hz(note):
    return 440.0 * 2 ** ((note - 69) / 12)


def save(path, samples):
    peak = max(abs(v) for v in samples) or 1.0
    data = array.array("h", (int(30000 * v / peak) for v in samples))
    with wave.open(path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes(data.tobytes())


def bowed():
    """Three slurred notes: a sawtooth's harmonics under two body resonances, with vibrato."""
    notes = [(36, 1.9), (43, 1.7), (40, 2.4)]
    out = [0.0] * int(SR * sum(d for _, d in notes))
    body = lambda f: 0.25 + math.exp(-((math.log2(f / 280)) ** 2) * 2.0) + 0.6 * math.exp(-((math.log2(f / 1400)) ** 2) * 3.0)
    start = 0
    for note, dur in notes:
        f0, n = hz(note), int(SR * dur)
        partials = [(k, body(k * f0) / k) for k in range(1, 40) if k * f0 < 9000]
        phase = 0.0
        for i in range(n):
            t = i / SR
            vib = 1 + 0.006 * min(1.0, t / 0.6) * math.sin(TAU * 5.4 * t)
            phase += TAU * f0 * vib / SR
            env = min(1.0, t / 0.12) * min(1.0, (dur - t) / 0.25)
            # The upper partials come in with the bow pressure and leave first.
            bright = 0.35 + 0.65 * env * (0.8 + 0.2 * math.sin(TAU * 0.7 * t))
            v = sum(a * (bright ** (k / 8)) * math.sin(k * phase) for k, a in partials)
            if start + i < len(out):
                out[start + i] += env * v
        start += n
    return out


def mallets():
    """An arpeggio on a bar instrument: partials at 1 : 4 : 10, the upper ones gone at once."""
    notes = [57, 64, 69, 72, 76, 72, 69, 64, 60, 67]
    step = 0.42
    out = [0.0] * int(SR * (step * len(notes) + 1.2))
    for j, note in enumerate(notes):
        f0 = hz(note)
        start = int(SR * step * j)
        for i in range(int(SR * 1.5)):
            if start + i >= len(out):
                break
            t = i / SR
            v = math.exp(-t * 3.2) * math.sin(TAU * f0 * t)
            v += 0.35 * math.exp(-t * 11) * math.sin(TAU * 4 * f0 * t)
            v += 0.18 * math.exp(-t * 30) * math.sin(TAU * 10.1 * f0 * t)
            out[start + i] += min(1.0, t / 0.002) * v
    return out


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    os.makedirs(sys.argv[1], exist_ok=True)
    save(os.path.join(sys.argv[1], "bowed.wav"), bowed())
    save(os.path.join(sys.argv[1], "mallets.wav"), mallets())
