#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2
"""Makes the pictures of the first page from screenshots of the window.

    tools/site-pictures.py FOLDER [PART OF A NAME]

FOLDER has NAME-dark.png and NAME-light.png from a window of 1200 x 780 on a screen with a scale
of 2. Every picture is written in two sizes as AVIF and WebP, and in the small one as PNG for old
browsers. Needs avifenc and Pillow with WebP.
"""

import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw

OUT = Path(__file__).resolve().parent.parent / "docs" / "assets" / "img"

DECK = (386, 146, 1490, 968)

# name = (screenshot, box in its pixels, radius of the corners)
PICTURES = {
    "window": ("window", (0, 0, 2400, 1560), 24),
    "deck-folder": ("folder", DECK, 28),
    "deck-desk": ("desk", DECK, 28),
    "deck-clocks": ("clocks", DECK, 28),
    "deck-music": ("music", DECK, 28),
    "deck-mixer": ("mixer", DECK, 28),
    "deck-timer": ("timer", DECK, 28),
    "deck-slides": ("slides", DECK, 28),
    "code": ("code", (244, 84, 2156, 1476), 26),
    "icons": ("icons", (506, 220, 1894, 1340), 24),
    "heat": ("stat0", (426, 900, 1946, 1686), 24),
    "days": ("stat0", (426, 1719, 1946, 2052), 24),
}


def cut_corners(image, radius):
    """Real transparency outside the round corners."""
    times = 4
    mask = Image.new("L", (image.width * times, image.height * times), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, mask.width - 1, mask.height - 1), radius * times, fill=255)
    image = image.convert("RGBA")
    image.putalpha(mask.resize(image.size, Image.BOX))
    return image


def erase_deck(draw, color):
    """Paints over the keys, the widgets and the dials. The lines between them stay."""
    for column in range(4):
        x = 467 + column * 256
        for y in (187, 397):
            draw.rectangle((x - 2, y - 2, x + 175, y + 174), fill=color)
        draw.ellipse((x + 22, 803, x + 152, 933), fill=color)
    draw.rectangle((420, 594, 1462, 742), fill=color)


def scene(image):
    """What the scene needs besides the whole window: the empty window and the empty deck."""
    window = image.copy()
    draw = ImageDraw.Draw(window)
    draw.rectangle((1858, 100, 2400, 1560), fill=image.getpixel((1866, 1000)))
    for box in ((42, 106, 1830, 1541), (18, 130, 1853, 1518)):
        draw.rectangle(box, fill=image.getpixel((40, 900)))
    deck = image.copy()
    erase_deck(ImageDraw.Draw(deck), image.getpixel((420, 160)))
    return window, deck.crop(DECK)


def shrink(image, width):
    size = (width, round(image.height * width / image.width))
    if image.mode == "RGBA":
        return image.convert("RGBa").resize(size, Image.LANCZOS).convert("RGBA")
    return image.resize(size, Image.LANCZOS)


def save(name, image):
    OUT.mkdir(parents=True, exist_ok=True)
    half = image.width // 2
    report = []
    for width in (image.width, half):
        small = image if width == image.width else shrink(image, width)
        file = OUT / f"{name}-{width}"
        with tempfile.TemporaryDirectory() as folder:
            png = Path(folder) / "in.png"
            small.save(png)
            subprocess.run(["avifenc", "-q", "72", "-s", "4", "-j", "4", "-y", "444", png, f"{file}.avif"],
                           check=True, capture_output=True)
        small.save(f"{file}.webp", quality=86, method=6)
        if width == half:
            flat = small if small.mode == "RGB" else small.quantize(256, method=Image.Quantize.FASTOCTREE)
            flat.save(f"{file}.png", optimize=True)
        report.append(f"{width}: {Path(f'{file}.avif').stat().st_size // 1000} kB")
    print(name, image.size, ", ".join(report))


def main(folder, only=""):
    for theme in ("dark", "light"):
        for name, (source, box, radius) in PICTURES.items():
            image = Image.open(Path(folder) / f"{source}-{theme}.png").convert("RGB")
            if only in name:
                save(f"{name}-{theme}", cut_corners(image.crop(box), radius))
            if name == "window" and only in "scene":
                # The scene cuts out its parts itself, so these have no transparency.
                window, deck = scene(image)
                save(f"plate-{theme}", window)
                save(f"panel-{theme}", deck)


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    main(*sys.argv[1:])
