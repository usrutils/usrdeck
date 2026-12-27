#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2
"""Writes assets/icons: one compressed file per style of a pack, and packs.json about them.

Usage: bundle-icons.py DIR
DIR holds one unpacked @iconify-json npm package per pack: DIR/<pack>/package/icons.json.
Needs Python 3.14.

A line of a file is an icon: name, viewBox and content with tabs in between, sorted by name.
Without a viewBox it is another name, and the content is the name of the icon that is meant.
"""

import json
import re
import sys
from compression import zstd
from pathlib import Path

ICONS = Path(__file__).resolve().parent.parent / "assets" / "icons"

# No logos of the makers of the decks, so that nobody takes usrdeck for one of their products.
LEFT_OUT = re.compile(r"elgato|corsair|stream-?deck")

# folder: name, author, license, website, styles, sizes with the best one first
# A style is a name, what its id gets, and how the names of its icons end.
# Endings that belong to no style of ours are listed with None, or they would count as "".
PACKS = {
    "ph": ("Phosphor", "Phosphor Icons", "MIT", "https://phosphoricons.com",
        [("Regular", "", ""), ("Thin", "-thin", "-thin"), ("Light", "-light", "-light"),
         ("Bold", "-bold", "-bold"), ("Filled", "-fill", "-fill"),
         ("Duotone", "-duotone", "-duotone")], []),
    "tabler": ("Tabler", "Paweł Kuna", "MIT", "https://tabler.io/icons",
        [("Line", "", ""), ("Filled", "-fill", "-filled")], []),
    "lucide": ("Lucide", "Lucide Contributors", "ISC", "https://lucide.dev",
        [("Line", "", "")], []),
    "hugeicons": ("Hugeicons", "Hugeicons", "MIT", "https://hugeicons.com",
        [("Line", "", "")], []),
    "iconaut": ("Iconaut", "Iconaut", "MIT", "https://www.iconaut.design/icons",
        [("Line", "", ""), ("Duotone", "-duotone", "-duotone"), ("Filled", "-fill", "-solid"),
         (None, None, "-duo")], []),
    "iconmind": ("IconMind", "IconMind", "MIT", "https://iconmind.dev",
        [("Regular", "", "-outline-regular"), ("Thin", "-thin", "-outline-thin"),
         ("Bold", "-bold", "-outline-bold"), ("Duotone", "-duotone", "-duotone-regular"),
         ("Thin duotone", "-duotone-thin", "-duotone-thin"),
         ("Bold duotone", "-duotone-bold", "-duotone-bold")], []),
    "fluent": ("Fluent UI", "Microsoft Corporation", "MIT",
        "https://github.com/microsoft/fluentui-system-icons",
        [("Line", "", "-regular"), ("Filled", "-fill", "-filled")],
        [24, 20, 28, 32, 48, 16, 12, 10]),
    "mingcute": ("MingCute", "MingCute Design", "Apache-2.0", "https://www.mingcute.com",
        [("Line", "", "-line"), ("Filled", "-fill", "-fill")], []),
    "ri": ("Remix Icon", "Remix Design", "Apache-2.0", "https://remixicon.com",
        [("Line", "", "-line"), ("Filled", "-fill", "-fill")], []),
    "boxicons": ("Boxicons", "Boxicons", "MIT", "https://boxicons.com",
        [("Line", "", ""), ("Filled", "-fill", "-filled")], []),
    "majesticons": ("Majesticons", "Gerrit Halfmann", "MIT", "https://majesticons.com",
        [("Line", "", "-line"), ("Filled", "-fill", "")], []),
    "icon-park-twotone": ("IconPark", "ByteDance", "Apache-2.0",
        "https://iconpark.oceanengine.com", [("Two-tone", "", "")], []),
    "proicons": ("ProIcons", "ProCode", "MIT", "https://proicons.com", [("Line", "", "")], []),
    "material-symbols-light": ("Material Symbols Light", "Google", "Apache-2.0",
        "https://fonts.google.com/icons",
        [("Line", "", "-outline-rounded"), ("Filled", "-fill", "-rounded"),
         (None, None, "-outline-sharp"), (None, None, "-sharp"), (None, None, "-outline"),
         (None, None, "")], []),
    "qlementine-icons": ("Qlementine", "Olivier Cléro", "MIT",
        "https://github.com/oclero/qlementine-icons", [("Line", "", "")], [16, 24, 32, 12]),
    "pixelarticons": ("Pixelarticons", "Gerrit Halfmann", "MIT", "https://pixelarticons.com",
        [("Pixel", "", "")], []),
    "simple-icons": ("Simple Icons", "Simple Icons Contributors", "CC0-1.0",
        "https://simpleicons.org", [("Logos", "", "")], []),
}


def split(name, styles, sizes):
    """The name without style and size, the style, and how good the size is."""
    # The longest ending wins: "-outline-rounded" before "-rounded".
    ending = max((e for _, _, e in styles if name.endswith(e) and name != e), key=len, default=None)
    if ending is None:
        return None
    name = name[: len(name) - len(ending)]
    if sizes:
        match = re.fullmatch(r"(.+)-(\d+)", name)
        if not match or int(match[2]) not in sizes:
            return None
        return match[1], ending, sizes.index(int(match[2]))
    return name, ending, 0


def read(data, styles, sizes):
    """The lines for each ending."""
    best = {}
    # The packs hide icons that they took out or renamed. Logos are hidden when the owner of
    # the trademark wanted that, so they must not come back here.
    icons = {n: i for n, i in data["icons"].items() if not i.get("hidden") and not LEFT_OUT.search(n)}
    for full, icon in icons.items():
        if not (parts := split(full, styles, sizes)):
            continue
        name, ending, rank = parts
        get = lambda key, default: icon.get(key, data.get(key, default))
        box = f"{get('left', 0)} {get('top', 0)} {get('width', 16)} {get('height', 16)}"
        assert not re.search(r"[\t\r\n]", name + icon["body"]), full
        found = best.setdefault(ending, {})
        if name not in found or rank < found[name][0]:
            found[name] = (rank, box, icon["body"])
    for full, alias in data.get("aliases", {}).items():
        # Others are turned or mirrored.
        if set(alias) - {"parent", "hidden"} or alias["parent"] not in icons or LEFT_OUT.search(full):
            continue
        ours, parent = split(full, styles, sizes), split(alias["parent"], styles, sizes)
        if ours and parent and ours[1] == parent[1] and ours[0] != parent[0]:
            best[ours[1]].setdefault(ours[0], (0, "", parent[0]))
    return best


def main():
    source = Path(sys.argv[1])
    ICONS.mkdir(parents=True, exist_ok=True)
    for old in ICONS.glob("*.zst"):
        old.unlink()
    packs = []
    for pack, (name, author, license, url, styles, sizes) in PACKS.items():
        folder = source / pack / "package"
        data = json.loads((folder / "icons.json").read_text(encoding="utf-8"))
        version = json.loads((folder / "package.json").read_text(encoding="utf-8"))["version"]
        found = read(data, styles, sizes)
        for style, suffix, ending in styles:
            if style is None:
                continue
            icons = found[ending]
            lines = [f"{n}\t{box}\t{body}\n" for n, (_, box, body) in icons.items()]
            lines.sort(key=lambda line: line.split("\t")[0].encode())
            text = "".join(lines).encode()
            small = zstd.compress(text, options={
                zstd.CompressionParameter.compression_level: 19,
                zstd.CompressionParameter.window_log: 23,
                zstd.CompressionParameter.checksum_flag: 1,
            })
            (ICONS / f"{pack}{suffix}.zst").write_bytes(small)
            count = sum(1 for _, box, _ in icons.values() if box)
            packs.append({
                "id": pack + suffix, "family": pack, "name": name, "style": style,
                "ending": ending, "author": author, "license": license, "url": url,
                "version": version, "count": count,
            })
            print(f"{pack + suffix}: {count} icons, {len(small) // 1024} KiB")
    text = json.dumps(packs, ensure_ascii=False, indent=1) + "\n"
    (ICONS / "packs.json").write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
