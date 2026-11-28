#!/usr/bin/env python3
"""Makes the pictures and sounds of examples/catgame (Python stdlib only).

    tools/gen-catgame-assets.py examples/catgame

Pictures are tiny pixel-art PNGs drawn from the text grids below (the game draws them larger
with the "nearest" filter): four running frames of a cat, a sitting cat and a jumping cat
(all looking right; the game mirrors them with flipX to look left), a fish and a rock. Sounds are short synthetic WAV files: a jump chirp, a catch bell and a
"game over" fall. Every pixel and sample is made here; there is no third-party art.
"""
import math
import os
import struct
import sys
import wave
import zlib

# ---- pictures ------------------------------------------------------------------------------

PALETTE = {
    ".": (0, 0, 0, 0),
    "k": (40, 30, 30, 255),  # outline
    "o": (245, 150, 60, 255),  # fur
    "d": (200, 100, 40, 255),  # stripes
    "w": (255, 240, 220, 255),  # muzzle, belly
    "p": (250, 140, 160, 255),  # nose, ears
    "g": (90, 200, 120, 255),  # eyes
    "b": (70, 140, 220, 255),  # fish
    "B": (40, 90, 170, 255),  # fish fins
    "y": (255, 230, 120, 255),  # fish belly
    "r": (130, 120, 115, 255),  # rock
    "R": (90, 82, 78, 255),  # rock shade
    "l": (175, 165, 160, 255),  # rock light
}

# The rows below are drawn with the head on the left; pictures() mirrors them so the saved
# cat looks right. Head and body are the same in every frame; the legs move.
CAT_TOP = [
    "..k.k...........",
    ".kpkpk..........",
    ".kooook.........",
    ".kogkgk......k..",
    ".kwwpwk.....kok.",
    "..kwwk.kkkkkkok.",
    "..kooookdododk..",
    "..koooooodoook..",
    "..kowwwwwwwook..",
]

CAT_LEGS = [
    [  # frame 1: legs apart
        "..kok.....kok...",
        ".kok.......kok..",
        ".kk.........kk..",
    ],
    [  # frame 2: legs passing
        "...kok...kok....",
        "...kok...kok....",
        "...kk.....kk....",
    ],
    [  # frame 3: legs together
        "....kok.kok.....",
        "....kok.kok.....",
        "....kk...kk.....",
    ],
    [  # frame 4: legs passing back
        "...kok...kok....",
        "..kok.....kok...",
        "..kk.......kk...",
    ],
]

CAT_SIT = [
    "..k.k...........",
    ".kpkpk..........",
    ".kooook.........",
    ".kogkgk.........",
    ".kwwpwk.........",
    "..kwwkkkkkk.....",
    "..koookdodok....",
    "..koooooodok....",
    "..kowwwwwook.k..",
    "..kowwwwwookok..",
    "..kokk.kkookok..",
    "..kk.....kkkk...",
]

CAT_JUMP = [
    "..k.k...........",
    ".kpkpk..........",
    ".kooook.........",
    ".kogkgk.......k.",
    ".kwwpwk......kok",
    "..kwwk.kkkkkkok.",
    ".kkooookdododk..",
    "kok.koooodoookk.",
    "kk..kowwwwwook.k",
    "...........kok..",
    "............kk..",
    "................",
]

FISH = [
    "....kkkk....",
    "..kkbbbbk..k",
    ".kbgbbbbbkkB",
    "kbbbbbbbbbBk",
    ".kyyyyyybkkB",
    "..kkyyyyk..k",
    "....kkkk....",
]

ROCK = [
    "....kkkkk...",
    "..kkllrrrkk.",
    ".klllrrrrrRk",
    "klrrrrrrrRRk",
    "krrrrrrrRRRk",
    "krrrrrRRRRRk",
    ".kRRRRRRRRk.",
    "..kkkkkkkk..",
]


def png(rows):
    width = len(rows[0])
    assert all(len(r) == width for r in rows), rows
    raw = b""
    for row in rows:
        raw += b"\x00" + b"".join(bytes(PALETTE[c]) for c in row)

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", width, len(rows), 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def pictures():
    out = {}
    # Only the right-looking cat: the game mirrors it with `flipX` to look left.
    def mirror(rows):
        return [row[::-1] for row in rows]

    for i, legs in enumerate(CAT_LEGS):
        out[f"cat_run{i + 1}.png"] = mirror(CAT_TOP + legs)
    out["cat_sit.png"] = mirror(CAT_SIT)
    out["cat_jump.png"] = mirror(CAT_JUMP)
    out["fish.png"] = FISH
    out["rock.png"] = ROCK
    return out


# ---- sounds --------------------------------------------------------------------------------

RATE = 22050


def write_wav(path, samples):
    with wave.open(path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(
            b"".join(struct.pack("<h", int(max(-1.0, min(1.0, s)) * 32767)) for s in samples)
        )


def tone(seconds, freq_at, volume=0.5, release=0.05):
    n = int(RATE * seconds)
    out, phase = [], 0.0
    for i in range(n):
        t = i / RATE
        phase += 2 * math.pi * freq_at(t / seconds) / RATE
        env = min(1.0, t / 0.005) * min(1.0, (n - i) / (RATE * release))
        out.append(volume * env * (math.sin(phase) + 0.3 * math.sin(2 * phase)) / 1.3)
    return out


def sounds():
    jump = tone(0.14, lambda p: 380 + 520 * p, 0.45)
    catch = tone(0.09, lambda p: 1320, 0.4) + tone(0.16, lambda p: 1760, 0.4, release=0.12)
    over = tone(0.55, lambda p: 520 - 330 * p, 0.5, release=0.2)
    return {"jump.wav": jump, "catch.wav": catch, "over.wav": over}


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    root = sys.argv[1]
    os.makedirs(os.path.join(root, "pictures"), exist_ok=True)
    os.makedirs(os.path.join(root, "sounds"), exist_ok=True)
    for name, rows in pictures().items():
        with open(os.path.join(root, "pictures", name), "wb") as f:
            f.write(png(rows))
    for name, samples in sounds().items():
        write_wav(os.path.join(root, "sounds", name), samples)


if __name__ == "__main__":
    main()
