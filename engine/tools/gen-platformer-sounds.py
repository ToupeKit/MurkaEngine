#!/usr/bin/env python3
"""Makes the synthetic sounds of examples/platformer (stdlib only, plus ffmpeg for OGG).

    tools/gen-platformer-sounds.py examples/platformer/sounds

jump.wav: a rising chirp; coin.wav: two quick bell notes; music.ogg: a 24 s arpeggio loop
(longer than 10 s, so the engine streams it). Every sample is computed here.
"""
import math
import os
import struct
import subprocess
import sys
import tempfile
import wave

RATE = 22050


def write_wav(path, samples):
    with wave.open(path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(
            b"".join(struct.pack("<h", int(max(-1.0, min(1.0, s)) * 32767)) for s in samples)
        )


def envelope(i, n, attack=0.005, release=0.3):
    t = i / RATE
    a = min(1.0, t / attack)
    r = min(1.0, (n - i) / (RATE * release)) if release > 0 else 1.0
    return a * r


def jump():
    n = int(RATE * 0.16)
    out, phase = [], 0.0
    for i in range(n):
        f = 300 + 600 * (i / n) ** 0.7
        phase += 2 * math.pi * f / RATE
        # A square-ish tone: a sine with its third harmonic.
        s = math.sin(phase) + 0.3 * math.sin(3 * phase)
        out.append(0.35 * s * envelope(i, n, release=0.08))
    return out


def coin():
    out = []
    for freq, seconds in [(988, 0.07), (1319, 0.22)]:
        n = int(RATE * seconds)
        for i in range(n):
            t = i / RATE
            s = math.sin(2 * math.pi * freq * t) + 0.25 * math.sin(4 * math.pi * freq * t)
            out.append(0.3 * s * envelope(i, n, release=seconds * 0.9))
    return out


def music():
    # A minor, F, C, G: 8 arpeggio notes per chord, the four chords twice (24 s), with a
    # soft bass under them.
    chords = [(57, [69, 72, 76]), (53, [65, 69, 72]), (48, [64, 67, 72]), (55, [62, 67, 71])]
    note = 0.375  # seconds per arpeggio note
    out = []
    for _ in range(2):
        for bass, tones in chords:
            pattern = tones + [tones[1]] + tones + [tones[1]]
            for k, m in enumerate(pattern):
                n = int(RATE * note)
                f = 440 * 2 ** ((m - 69) / 12)
                fb = 440 * 2 ** ((bass - 69) / 12)
                for i in range(n):
                    t = i / RATE
                    tb = (k * n + i) / RATE
                    s = 0.22 * math.sin(2 * math.pi * f * t) * math.exp(-4 * t)
                    s += 0.12 * math.sin(2 * math.pi * fb * tb)
                    out.append(s)
    # No click at the loop point: the bass fades in and out over 5 ms.
    edge = int(RATE * 0.005)
    for i in range(edge):
        out[i] *= i / edge
        out[-1 - i] *= i / edge
    return out


def main():
    out_dir = sys.argv[1]
    os.makedirs(out_dir, exist_ok=True)
    write_wav(os.path.join(out_dir, "jump.wav"), jump())
    write_wav(os.path.join(out_dir, "coin.wav"), coin())
    with tempfile.TemporaryDirectory() as tmp:
        src = os.path.join(tmp, "music.wav")
        write_wav(src, music())
        subprocess.run(
            ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", src,
             "-c:a", "libvorbis", "-q:a", "-1", os.path.join(out_dir, "music.ogg")],
            check=True,
        )


main()
