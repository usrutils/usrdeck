#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2
"""Draws the icon and the pictures of the installer for Windows from the logo files.

Needs rsvg-convert and Pillow. Run it again after a change to assets/logo, and commit the results.
"""

import io
import random
import subprocess
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
LOGO = ROOT / "assets/logo/usrdeck-icon-dark.svg"
BLACK, GREEN = (12, 12, 12), (63, 209, 95)


def logo(width):
    command = ["rsvg-convert", "-w", str(width), str(LOGO)]
    data = subprocess.run(command, check=True, capture_output=True).stdout
    return Image.open(io.BytesIO(data)).convert("RGBA")


def pixels(image, size, spots):
    """Scatters squares of the logo grid. `spots` says how likely and how strong one is at y."""
    draw = ImageDraw.Draw(image)
    dice = random.Random(7)
    for y in range(0, image.height, size):
        for x in range(0, image.width, size):
            chance = spots(y / image.height)
            if dice.random() < chance:
                strength = min(chance * dice.uniform(0.25, 0.9), 1)
                color = tuple(round(b + (g - b) * strength) for g, b in zip(GREEN, BLACK))
                draw.rectangle([x, y, x + size - 1, y + size - 1], fill=color)


def icon():
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    images = [logo(size) for size in sizes]
    images[-1].save(
        ROOT / "assets/windows/usrdeck.ico",
        sizes=[(size, size) for size in sizes],
        append_images=images[:-1],
        bitmap_format="bmp",  # Not every resource compiler reads small PNG icons.
    )


def installer():
    out = ROOT / "packaging/windows"
    # Left side of the first and the last page, at 250 %.
    side = Image.new("RGB", (534, 1022), BLACK)
    pixels(side, 32, lambda y: max(0, y - 0.5) * 1.5)
    mark = logo(384)
    side.paste(mark, (75, 224), mark)
    side.save(out / "side.png", optimize=True)
    # Upper right corner of the other pages.
    logo(160).save(out / "corner.png", optimize=True)


if __name__ == "__main__":
    icon()
    installer()
