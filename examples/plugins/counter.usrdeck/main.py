#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2

"""Counts presses and turns. The count is a setting, so it is still there tomorrow."""

import json
import sys

shown = {}


def send(kind, **values):
    # Without flush, Python keeps the line back.
    print(json.dumps({"type": kind, **values}), flush=True)


def draw(item):
    width, height = shown[item]["width"], shown[item]["height"]
    if not width:
        return  # A dial without a widget has no picture.
    area = {"x": 0, "y": 0, "width": width, "height": height}
    text = str(shown[item]["settings"].get("count", 0))
    shapes = [
        {
            "type": "text",
            "area": area,
            "text": text,
            "size": height * 0.45,
            "color": "#ffffff",
            "bold": True,
            "mono": True,
            "align": "center",
        }
    ]
    send("draw", item=item, drawing={"background": "#1d2b26", "shapes": shapes})


def change(item, count):
    shown[item]["settings"]["count"] = count
    send("settings", item=item, settings=shown[item]["settings"])
    draw(item)


def handle(message):
    kind, item = message["type"], message.get("item")
    if item is None:
        return None  # About everything, such as the units. This plugin has no use for it.
    if kind == "show":
        shown[item] = {**message, "settings": message["settings"] or {}}
        return draw(item)
    if kind == "hide":
        return shown.pop(item, None)
    if kind == "settings":
        shown[item]["settings"] = message["settings"] or {}
        return draw(item)
    settings = shown[item]["settings"]
    count, step = settings.get("count", 0), int(settings.get("step", 1))
    if kind == "key-down" or (kind == "tap" and not message["long"]):
        change(item, count + step)
    elif kind == "dial-turn":
        change(item, count + step * message["steps"])
    elif kind in ("dial-down", "tap"):
        change(item, 0)


sys.stdin.reconfigure(encoding="utf-8")
for line in sys.stdin:
    handle(json.loads(line))
