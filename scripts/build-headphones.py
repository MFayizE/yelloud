#!/usr/bin/env python3
"""Packs the headphone corrections of AutoEq into one small file the app carries with it.

Usage: build-headphones.py AUTOEQ_CLONE

A partial clone is enough, and by far the quickest way:
    git clone --filter=blob:none --no-checkout --depth 1 https://github.com/jaakkopasanen/AutoEq.git
    cd AutoEq && git sparse-checkout set --no-cone '/results/**/*ParametricEQ.txt' && git checkout

Files are read from git itself, because some of their names are too long for Windows.

Layout of the result, little endian: "OSBH", count of sources (u8), sources, count of headphones
(u32), headphones. Texts have their length in front (u8). A headphone is: name, source (u8),
form (u8), preamp in -0.1 dB (u8), then ten times frequency in Hz (u16), gain in 0.1 dB (i16) and
Q in 0.01 (u16, the two highest bits being the shape).
"""

import re
import struct
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
OUT = REPO / "ui/src-tauri/data/headphones.bin"
LICENSE = REPO / "ui/src-tauri/licenses/AutoEq-MIT.txt"

# The most careful measurements first. The rest follows in alphabetical order.
TRUSTED = ["oratory1990", "crinacle", "Rtings", "Innerfidelity", "Super Review"]
FORMS = ["over-ear", "in-ear", "earbud"]
SHAPES = {"PK": 1, "LSC": 2, "HSC": 3}
FILTER = re.compile(r"Filter \d+: ON (\w+) Fc ([\d.]+) Hz Gain (-?[\d.]+) dB Q ([\d.]+)")


def git(clone, *args, **more):
    return subprocess.run(["git", "-C", clone, *args], check=True, capture_output=True, **more).stdout


def read_all(clone):
    """Yields path and text of every correction."""
    listing = git(clone, "ls-tree", "-r", "-z", "HEAD", "results").decode()
    files = [line.split("\t", 1) for line in listing.split("\0") if line.endswith("ParametricEQ.txt")]
    wanted = "\n".join(meta.split()[2] for meta, _ in files).encode()
    data = git(clone, "cat-file", "--batch", input=wanted)
    at = 0
    for _, path in files:
        end = data.index(b"\n", at)
        size = int(data[at:end].split()[2])
        yield path, data[end + 1 : end + 1 + size].decode()
        at = end + 1 + size + 1


def text(s):
    raw = s.encode()
    assert len(raw) < 256, s
    return bytes([len(raw)]) + raw


def main():
    clone = sys.argv[1]
    found = []
    for path, body in read_all(clone):
        _, source, rig, name, _ = path.split("/", 4)
        form = next(i for i, f in enumerate(FORMS) if rig.endswith(f))
        preamp = float(re.match(r"Preamp: (-?[\d.]+) dB", body)[1])
        filters = [(SHAPES[s], float(f), float(g), float(q)) for s, f, g, q in FILTER.findall(body)]
        assert len(filters) == 10 and -25.5 <= preamp <= 0, path
        found.append((name, source, form, preamp, filters))

    names = {source for _, source, *_ in found}
    sources = [s for s in TRUSTED if s in names] + sorted(names - set(TRUSTED), key=str.lower)
    found.sort(key=lambda h: (h[0].lower(), sources.index(h[1]), h[2]))

    out = bytearray(b"OSBH") + bytes([len(sources)])
    for source in sources:
        out += text(source)
    out += struct.pack("<I", len(found))
    for name, source, form, preamp, filters in found:
        out += text(name) + bytes([sources.index(source), form, round(-preamp * 10)])
        for shape, hz, db, q in filters:
            out += struct.pack("<HhH", round(hz), round(db * 10), round(q * 100) | shape << 14)

    OUT.parent.mkdir(exist_ok=True)
    OUT.write_bytes(out)
    LICENSE.write_bytes(git(clone, "show", "HEAD:LICENSE"))
    print(f"{len(found)} corrections from {len(sources)} sources, {len(out) / 1024:.0f} KB")


main()
