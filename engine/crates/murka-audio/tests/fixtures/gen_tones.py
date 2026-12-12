#!/usr/bin/env python3
"""Writes the synthetic test tones of murka-audio as 16-bit WAV files (stdlib only).

Usage: gen_tones.py OUT_DIR
Every sound is computed here (sine tones), so the fixtures have no third-party content.
"""
import math
import struct
import sys
import wave


def write(path, rate, channels, frames):
    with wave.open(path, "wb") as w:
        w.setnchannels(channels)
        w.setsampwidth(2)
        w.setframerate(rate)
        data = bytearray()
        for frame in frames:
            for s in frame:
                data += struct.pack("<h", max(-32768, min(32767, int(round(s * 32767)))))
        w.writeframes(bytes(data))


def tone(rate, seconds, freq, amp=0.5):
    n = int(rate * seconds)
    return [(amp * math.sin(2 * math.pi * freq * i / rate),) for i in range(n)]


out = sys.argv[1]
# 0.1 s of 440 Hz, mono, 22050 Hz.
write(f"{out}/tone_mono.wav", 22050, 1, tone(22050, 0.1, 440))
# 0.05 s stereo, 44100 Hz: 440 Hz left, silence right.
write(
    f"{out}/tone_stereo.wav",
    44100,
    2,
    [(s[0], 0.0) for s in tone(44100, 0.05, 440)],
)
# Sources for the encoded fixtures: 0.5 s of 440 Hz, mono, 22050 Hz.
write(f"{out}/src_half_second.wav", 22050, 1, tone(22050, 0.5, 440))
