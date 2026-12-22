#!/usr/bin/env python3
"""Make the two textures of the glass look from the brand's chrome (needs Pillow).

    python3 scripts/textures.py

- `liquid.jpg`: the liquid chrome under the glass, softly blurred.
- `brushed.png`: the grain of brushed metal, light and dark streaks over transparency.
"""
from pathlib import Path
import random

from PIL import Image, ImageFilter

IMAGES = Path(__file__).resolve().parents[1] / "assets/images"


def liquid():
    chrome = Image.open(IMAGES / "chrome.jpg").convert("RGB")
    width, height = chrome.size
    crop = round(height * 16 / 10)
    left = (width - crop) // 2
    wide = chrome.crop((left, 0, left + crop, height)).resize((1440, 900), Image.LANCZOS)
    wide.filter(ImageFilter.GaussianBlur(8)).save(IMAGES / "liquid.jpg", quality=86, optimize=True)


def brushed():
    width, height = 512, 256
    rng = random.Random(7)
    noise = Image.new("L", (width, height))
    noise.putdata([rng.randrange(256) for _ in range(width * height)])
    # Long horizontal streaks: average far along x, hardly across. Tiled, so it wraps.
    tiled = Image.new("L", (width * 3, height))
    for x in range(3):
        tiled.paste(noise, (x * width, 0))
    streaks = tiled.resize((width * 3 // 96, height), Image.BOX).resize((width * 3, height), Image.BICUBIC)
    streaks = streaks.crop((width, 0, 2 * width, height))
    grain = Image.new("LA", (width, height))
    pixels = []
    for value in streaks.getdata():
        off = value - 128
        pixels.append((255 if off > 0 else 0, min(255, abs(off) * 4)))
    grain.putdata(pixels)
    grain.convert("RGBA").save(IMAGES / "brushed.png", optimize=True)


if __name__ == "__main__":
    liquid()
    brushed()
