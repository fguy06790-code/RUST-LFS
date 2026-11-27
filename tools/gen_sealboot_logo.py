#!/usr/bin/env python3
"""Regenerates sealboot/src/seal_logo.rgba from branding/seal-logo.png.

sealboot has no image decoder (it runs before any OS), so the logo is stored as raw
RGBA pixels: the seal on a white disc (its dark outline needs a light background to
show on the black boot screen), SIZE x SIZE, row by row, 4 bytes per pixel.

    python3 tools/gen_sealboot_logo.py        (needs Pillow: apt install python3-pil)
"""
import os

from PIL import Image, ImageDraw

SIZE = 128          # must match LOGO_SIZE in sealboot/src/gop.rs
SEAL = 100          # the seal inside the disc
SUPER = 4           # draw the disc 4x larger, then shrink, for smooth edges

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(ROOT, "branding", "seal-logo.png")
OUT = os.path.join(ROOT, "sealboot", "src", "seal_logo.rgba")

disc = Image.new("RGBA", (SIZE * SUPER, SIZE * SUPER), (0, 0, 0, 0))
ImageDraw.Draw(disc).ellipse((0, 0, SIZE * SUPER - 1, SIZE * SUPER - 1), fill=(248, 250, 252, 255))
disc = disc.resize((SIZE, SIZE), Image.LANCZOS)

seal = Image.open(SRC).convert("RGBA").resize((SEAL, SEAL), Image.LANCZOS)
off = (SIZE - SEAL) // 2
disc.alpha_composite(seal, (off, off))

data = disc.tobytes()
assert len(data) == SIZE * SIZE * 4
with open(OUT, "wb") as f:
    f.write(data)
print(f"wrote {OUT} ({SIZE}x{SIZE} RGBA, {len(data)} bytes)")
