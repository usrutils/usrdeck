#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2

"""Writes crates/core/src/sky/zones.rs: the time zones of places that have winter in the middle of
the year, or none. All others are in the north.

    tools/make-zones.py /usr/share/zoneinfo

It reads zone.tab and tzdata.zi of the tz database, https://www.iana.org/time-zones, which are in
the public domain. Only the names of zones are taken over.
"""

import re
import sys
from pathlib import Path

# Closer to the equator than this, in degrees, there is no winter. The same as in sky.rs.
NEAR = 15
TARGET = Path(__file__).parent.parent / "crates/core/src/sky/zones.rs"
HEAD = """// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Written by tools/make-zones.py from the tz database {version}, which is in the public domain.
//! Sorted, for a binary search.

"""


def latitude(text):
    sign, digits = re.match(r"([+-])(\d+)", text).groups()
    degrees = int(digits[:2]) + int(digits[2:4]) / 60
    return -degrees if sign == "-" else degrees


def main():
    folder = Path(sys.argv[1])
    zones = {}
    for line in (folder / "zone.tab").read_text().splitlines():
        if not line.startswith("#"):
            _, place, name = line.split("\t")[:3]
            zones[name] = latitude(place)
    data = (folder / "tzdata.zi").read_text().splitlines()
    version = re.search(r"\d{4}[a-z]", data[0]).group()
    names, links = set(), {}
    for line in data:
        parts = line.split(" ")
        if parts[0] == "Z":
            names.add(parts[1])
        elif parts[0] == "L":
            links[parts[2]] = parts[1]
    for name in links:
        target = name
        while target not in zones and target in links:
            target = links[target]
        if target in zones:
            zones.setdefault(name, zones[target])
    lists = {
        ("SOUTH", "Winter is from June to August there."): [
            name for name, degrees in zones.items() if degrees <= -NEAR
        ],
        ("EQUATOR", "Too near to the equator for a winter."): [
            name for name, degrees in zones.items() if abs(degrees) < NEAR
        ],
        ("NOWHERE", "No place at all."): [
            name for name in names | set(links) if name not in zones
        ],
    }
    text = HEAD.format(version=version)
    for (title, note), found in lists.items():
        rows = "".join(f'    "{name}",\n' for name in sorted(found))
        text += f"/// {note}\n#[rustfmt::skip]\npub const {title}: &[&str] = &[\n{rows}];\n\n"
    TARGET.write_text(text.rstrip() + "\n")


main()
