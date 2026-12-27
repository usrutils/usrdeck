<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: EUPL-1.2
-->

# Native plugins

A plugin is a program in any language. usrdeck starts it, writes lines of JSON to its standard input and reads lines of JSON from its standard output. The plugin says what to draw, and usrdeck draws it.

Plugins run with the rights of your user, like any program you start. Install only what you trust.

If you know HTML better, an [HTML widget](html-widgets.md) is less work.

## A small one

A plugin is a folder with the ending `.usrdeck` in `~/.local/share/usrutils/usrdeck/plugins`. This one counts presses:

```toml title="counter.usrdeck/plugin.toml"
name = "Counter"
version = "1"
author = "You"
command = ["./counter.py"]

[[actions]]
id = "count"
name = "Count"
note = "Goes up with every press"
icon = "ph-bold:hash"
places = ["key", "strip"]

[[actions.fields]]
type = "number"
key = "step"
label = "Step"
default = 1
min = 1
max = 100
step = 1
```

```python title="counter.usrdeck/counter.py"
#!/usr/bin/env python3
import json
import sys

items = {}


def send(message):
    print(json.dumps(message), flush=True)


def draw(id):
    item = items[id]
    width, height = item["width"], item["height"]
    send({"type": "draw", "item": id, "drawing": {"shapes": [{
        "type": "text",
        "area": {"x": 0, "y": 0, "width": width, "height": height},
        "text": str(item["count"]),
        "size": height / 2,
        "color": "#ffffff",
        "bold": True,
        "align": "center",
    }]}})


for line in sys.stdin:
    message = json.loads(line)
    id = message["item"]
    match message["type"]:
        case "show":
            items[id] = {**message, "count": 0}
            draw(id)
        case "hide":
            items.pop(id, None)
        case "settings":
            items[id]["settings"] = message["settings"]
        case "key-down" | "tap":
            settings = items[id]["settings"] or {}
            items[id]["count"] += settings.get("step", 1)
            draw(id)
```

Make the program executable with `chmod +x counter.py`. Then load it:

```sh
usrdeckctl plugin reload
usrdeckctl plugin list
```

The second command also says what is wrong if a plugin does not work.

The repository has a [larger example](https://github.com/usrutils/usrdeck/tree/main/examples/plugins/counter.usrdeck) that saves its number and also works with dials.

## plugin.toml

| Key | |
|---|---|
| `name` | Name of the plugin, and its heading in the action list |
| `command` | The program and its arguments. A name with a slash is a file in the plugin folder, all others are looked up in `PATH` |
| `version`, `author`, `description`, `homepage` | Optional |
| `start` | `"when-shown"`, the default, or `"always"` |
| `actions` | See below. A plugin can also send them later with `actions` |

The folder name without `.usrdeck` is the id of the plugin. It can have letters, digits, `-`, `_` and `.`.

| Key of an action | |
|---|---|
| `id` | Unique in the plugin |
| `name` | |
| `places` | Any of `"key"`, `"dial"` and `"strip"` |
| `note` | One sentence for the action list. Optional |
| `icon` | `pack:name`, or an SVG or PNG file in the plugin folder. Optional |
| `width` | Pixels on the touch strip when somebody adds it. The default is 200 |
| `fields` | Its settings |

## Settings

usrdeck shows the settings, so they look the same everywhere. Every field has a `type`, a `key` and a `label`, and can have a `note` and a `default`. With `advanced = true` it goes into the section Advanced, which is closed at first. Use that for settings that few people need. With `help` set to an address, a link to that page stands below the field.

| Type | More keys | Value |
|---|---|---|
| `text` | `placeholder` | Text |
| `number` | `min`, `max`, `step` | Number |
| `switch` | | `true` or `false` |
| `choice` | `options`, a list of `{ value = …, label = "…" }` | The value of the option |
| `color` | | `"#rrggbb"` |
| `file` | `extensions`, such as `["wav", "ogg"]` | Path |
| `folder` | | Path |
| `shortcut` | | Text such as `"ctrl+shift+m"` |

The plugin gets only what the user has changed. Use your own default when a key is missing. Settings can be `null` when nothing was changed yet.

## Messages to the plugin

Every message has a `type` and an `item`. An item is one action on one key, dial or place on the strip. The same action can be there several times.

| Type | More keys | |
|---|---|---|
| `show` | `action`, `settings`, `place`, `position`, `width`, `height`, `look` | It is on the deck now. Draw it. `position` is the key or dial, counted from 0, and for a widget the first dial below it. `look` has the `title`, `icon` and colors that the user chose, and is left out when there are none. The message comes again when the item moves or its title or icon changes |
| `hide` | | It is not on the deck any more |
| `settings` | `settings` | The user changed them |
| `key-down`, `key-up` | | |
| `dial-turn` | `dial`, `steps`, `pressed` | Clockwise is positive |
| `dial-down`, `dial-up` | `dial` | |
| `tap` | `x`, `y`, `long` | A place inside the widget |
| `swipe` | `from`, `to` | Two places, each as `[x, y]` |
| `units` | `temperature`, `distance`, `data` | Which units to show: `"celsius"` or `"fahrenheit"`, `"km"` or `"miles"`, `"gb"` or `"gib"`. Comes before the first `show` and again after a change. There is no `item` |

`action` is written as `plugin/action`, such as `counter/count`. An item on a dial has no picture, so its width and height are 0. Ignore types that you do not know, because there can be new ones.

## Messages from the plugin

| Type | More keys | |
|---|---|---|
| `draw` | `item`, `drawing` | Replaces the picture |
| `settings` | `item`, `settings` | Replaces the settings. They are saved in the profile |
| `done` | `item` | Shows for a moment that it worked |
| `failed` | `item`, `message` | Shows for a moment that it did not work |
| `actions` | `actions` | Replaces the list of actions, for example when a choice has new options |
| `command` | `command` | Does something with the deck, see below |
| `log` | `message` | Writes a line into the log |

Commands are `{"name": "next-page"}`, `{"name": "previous-page"}`, `{"name": "page", "id": "…"}`, `{"name": "profile", "id": "…"}`, `{"name": "brightness", "value": 70}` and `{"name": "change-brightness", "by": -10}`.

## Drawings

A drawing has a list of `shapes`, from back to front, and can have a `background`. The top left corner is 0, 0. Every shape has an `area` with `x`, `y`, `width` and `height` in pixels. Colors are `#rrggbb` or `#rrggbbaa`.

| Type | More keys | |
|---|---|---|
| `box` | `color`, `radius` | |
| `text` | `text`, `size`, `color`, `bold`, `mono`, `align` | One line. It ends with an ellipsis when it is too long. `mono` keeps digits in place |
| `moving-text` | `text`, `size`, `color`, `bold`, `offset` | One line that starts `offset` pixels left of its area. Raise the offset to move it |
| `icon` | `name`, `color` | `name` is `pack:name` from the [icon packs](icon-packs.md) |
| `image` | `source`, `radius` | A file in the plugin folder, a full path, or a `data:` address. PNG, JPEG, WebP or SVG |
| `bar` | `part`, `color`, `track` | A level. `part` goes from 0 to 1 |
| `ring` | `part`, `width`, `color`, `track` | The same in round, open at the bottom |

`radius`, `bold`, `mono` and `align` are optional. `align` is `"left"`, `"center"` or `"right"`.

Title, icon and colors that the user has set replace yours.

## Good to know

- The program starts when one of its actions is on the deck, and ends five minutes after the last one is gone.
- To end it, usrdeck closes its standard input and sends SIGTERM. After a second it is killed.
- After a crash it starts again, each time with a longer pause.
- What it writes to standard error goes into `~/.local/state/usrutils/usrdeck/logs/`, one file for each plugin.
- A line can have 8 MiB. Only draw when something has changed. The deck shows about 30 pictures a second at most.
