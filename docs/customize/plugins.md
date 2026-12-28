<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Native plugins

A plugin is a program in any language. usrdeck starts it, writes lines of JSON to its standard input and reads lines of JSON from its standard output. The plugin says what to draw, and usrdeck draws it.

Plugins run with the rights of your user, like any program you start. Install only what you trust.

If you know HTML better, an [HTML widget](html-widgets.md) is less work.

## A small one

A plugin is a folder with the ending `.usrdeck` in `~/.local/share/usrutils/usrdeck/plugins` ([on Windows](../reference/settings.md#folders)). This one counts presses:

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
    id = message.get("item")
    if id is None:
        continue  # About everything, such as the units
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
| `wants` | [Permissions](permissions.md#permissions) for calls, such as `["deck", "sound"]`. The user is asked for them |
| `api` | What it [offers](#offer-an-api) to pages and other plugins |
| `soundboard` | `true` when it [offers a soundboard](#offer-a-soundboard) |

The folder name without `.usrdeck` is the id of the plugin. It can have letters, digits, `-`, `_` and `.`.

| Key of an action | |
|---|---|
| `id` | Unique in the plugin |
| `name` | |
| `places` | Any of `"key"`, `"dial"` and `"strip"` |
| `note` | One sentence for the action list. Optional |
| `icon` | `pack:name`, or an SVG or PNG file in the plugin folder. Optional |
| `width` | Pixels on the touch strip when somebody adds it. The default is 200 |
| `ignores_press` | `true` when it only shows something and a press of its key does nothing. A widget can then be linked to that key. The default is `false` |
| `turns_pressed` | `true` when a turn does something else while the dial is held down. It then gets those turns even if the user has set other actions for turning. The default is `false` |
| `presses_twice` | `{}` when it does something else for a double press. It then gets `pressed-twice`, and a single press comes a quarter of a second later. With `{ setting = "key" }` this is off while that setting is `false` or `"off"`, and with `needs_panel = true` it is only on for decks that can show a [large control](#large-controls) |
| `fields` | Its settings |

## Settings

usrdeck shows the settings, so they look the same everywhere. Every field has a `type`, a `key` and a `label`, and can have a `note` and a `default`. With `advanced = true` it goes into the section Advanced, which is closed at first. Use that for settings that few people need. With `help` set to an address, a link to that page stands below the field.

| Type | More keys | Value |
|---|---|---|
| `text` | `placeholder` | Text |
| `number` | `min`, `max`, `step` | Number |
| `switch` | | `true` or `false` |
| `choice` | `options`, a list of `{ value = …, label = "…", note = "…" }`. `note` is optional. With `search`, your plugin [looks for the options](#search) | The value of the option |
| `color` | | `"#rrggbb"` |
| `file` | `extensions`, such as `["wav", "ogg"]` | Path |
| `folder` | | Path |
| `program` | `placeholder`, `files` | A line for the shell, with a list of the installed programs beside it. With `files = true` it can also be a path or an address |
| `shortcut` | | Text such as `"ctrl+shift+m"` |

The plugin gets only what the user has changed. Use your own default when a key is missing. Settings can be `null` when nothing was changed yet.

### Options to search for { #search }

If there are too many options for a list, or if they come from somewhere else, give a `choice` a `search`. The user then gets a box to type into, with what your plugin finds below it:

```toml
[[actions.fields]]
type = "choice"
key = "station"
label = "Station"
note = "Names from the list of the station"
options = []
search = { placeholder = "Search for a station…", icon = "ph-bold:radio", help_label = "Where the names come from" }
```

All keys of `search` are optional. `note` stands on one line with the results, so keep it below 45 characters. The link in `help` is there until somebody types, and when nothing was found. If the field had a text setting for the search before, name its key in `old_text`. The box starts with that text as long as nothing is chosen.

When the user has paused, your plugin gets `look-up`, also for an item that is not on the deck. If it does not run, this starts it:

```json
{"type": "look-up", "id": 7, "action": "radio/play", "key": "station", "text": "jazz", "known": []}
```

For a field in the settings of a condition, `action` is the id of the condition. Answer with the same `id`, within 20 seconds:

```json
{"type": "found", "id": 7, "options": [{"value": "j1", "label": "Jazz 1", "note": "Berlin"}]}
```

| Key of `found` | |
|---|---|
| `options` | The best ones first, 50 at most |
| `note` | What to do when there are none, such as "No station has this name. Try a part of it" |
| `problem` | Why there is no answer, such as "The server cannot be reached". The user can try again |
| `is_clear` | `true` if the first option is surely what was meant. Then ++enter++ and `usrdeckctl` take it, even if there are others |

With an empty `text` the user has only opened the box, or usrdeck wants to know what values are called. Answer with options that are likely, or with none. `known` has the values that are chosen in this or in other items. Add an option for each of them, so that people read a name and not the value.

`label` is the name in the box. `note` is what tells options with the same name apart.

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
| `pressed-twice` | | Two presses or two short taps right after each other. Neither of them comes on its own. Only with `presses_twice` |
| `tap` | `x`, `y`, `long` | A place inside the widget |
| `swipe` | `from`, `to` | Two places, each as `[x, y]` |
| `panel` | `event` | See [Large controls](#large-controls) |
| `flash-ended` | | Somebody touched the deck, or it flashed for a minute. End your sound too |
| `away` | `is_deleted` | Comes once after `hide` when the item does not come back with its page. With `true` it is in no profile any more, with `false` another profile is open |
| `watch` | `id`, `condition`, `settings` | See [Conditions](#conditions) |
| `unwatch` | `id` | Nothing needs this condition any more |
| `look-up` | `id`, `action`, `key`, `text`, `known` | See [Options to search for](#search). There is no `item` |
| `units` | `temperature`, `distance`, `data`, `wind`, `rain` | Which units to show: `"celsius"` or `"fahrenheit"`, `"km"` or `"miles"`, `"gb"` or `"gib"`, `"kmh"`, `"mph"`, `"ms"` or `"knots"`, `"mm"` or `"inch"`. Comes before the first `show` and again after a change. There is no `item` |

`action` is written as `plugin/action`, such as `counter/count`. An item on a dial has no picture, so its width and height are 0. Ignore types that you do not know, because there can be new ones.

## Messages from the plugin

| Type | More keys | |
|---|---|---|
| `draw` | `item`, `drawing` | Replaces the picture |
| `settings` | `item`, `settings` | Replaces the settings. They are saved in the profile |
| `done` | `item` | Shows for a moment that it worked |
| `failed` | `item`, `message` | Shows for a moment that it did not work |
| `actions` | `actions` | Replaces the list of actions, for example when a choice has new options |
| `panel` | `item`, `change` | See [Large controls](#large-controls) |
| `flash` | `item`, `is_on`, `color` | The whole deck pulses, in red or in a color such as `"#3080ff"`. Needs the permission `deck` |
| `conditions` | `conditions` | Replaces the list of [conditions](#conditions) |
| `state` | `id`, `value`, `message` | The answer to `watch` |
| `found` | `id`, `options`, `note`, `problem`, `is_clear` | The answer to `look-up` |
| `command` | `command` | Does something with the deck, see below |
| `log` | `message` | Writes a line into the log |

Commands are `{"name": "next-page"}`, `{"name": "previous-page"}`, `{"name": "page", "id": "…"}`, `{"name": "profile", "id": "…"}`, `{"name": "brightness", "value": 70}`, `{"name": "change-brightness", "by": -10}` and `{"name": "standby", "is_on": true}`.

An item on a key also gets `dial-turn`, `dial-down` and `dial-up` when the user [links a dial](../guide/touch-strip.md#links) to it.

`flash` also works while the item is hidden, but not when another profile is open. The deck pulses once in two seconds, and you cannot change that, because fast flashing can trigger seizures. Any touch ends it and goes to nobody. After that, the same item has to wait for 10 seconds.

## Large controls

An item can open a large control over the whole touch strip, such as a bar to set a time. Its own picture stays as it is. Send this when somebody presses the item:

```json
{"type": "panel", "item": "…", "change": "open"}
```

It works while the item is held and for 2 seconds after that, once for each press. The answer is `opened` or `refused`.

With `"change": "view"` it only shows something, such as the time left. You get only `opened`, `refused` and `closed`: dials and keys go on to their items, and the first touch of the strip closes it. It has no time limit.

| `event` | More keys | |
|---|---|---|
| `opened` | `width`, `height`, `dials`, `columns`, `rows`, `key_size` | The size of the strip, how many dials and keys there are, and the size of a key. Draw now. After a second without a drawing the control closes |
| `refused` | `message` | The deck has no touch strip, or nobody pressed the item |
| `tap` | `x`, `y`, `long` | |
| `swipe` | `from`, `to` | Comes when the finger goes up. There is nothing before that, so nobody can drag |
| `turn` | `dial`, `steps`, `pressed` | From all dials of the deck |
| `press` | `dial` | |
| `key-down`, `key-up` | `key` | Only while you use the keys. They count from 0, row by row |
| `closed` | | Also when the user did not say yes. Then change nothing |

| `change` | More keys | |
|---|---|---|
| `draw` | `drawing` | Replaces the picture on the strip |
| `keys` | `keys` | Uses all keys of the deck. Each entry of the list has a `key` and a `drawing`, and all other keys are black. A new list replaces the old one. `null` gives the keys back |
| `close` | | |

Unless you use the keys, they work as always, so a second press of the item comes as `key-down`. The control closes by itself when the page changes, when another one opens, and after 15 seconds without a touch. After `hide` it is closed without another message. When it closes while a key is held, `key-up` does not come.

## Conditions

A plugin can offer [conditions](../guide/conditions.md), such as "in a voice channel". Write each one into `plugin.toml`:

```toml
[[conditions]]
id = "in-channel"
name = "In a voice channel"
sentence = "I am in the channel {channel}"

[[conditions.fields]]
key = "channel"
label = "Channel"
type = "text"
```

`sentence` is what the editor shows in its list, with the values of the fields in it. It can be left out if the name says enough. `note`, `icon` and `fields` are the same as for actions.

When a condition is on an open page, the plugin gets a `watch`:

```json
{"type": "watch", "id": "k3x9", "condition": "chat/in-channel", "settings": {"channel": "Games"}}
```

It answers with a `state`, and sends another one whenever that changes:

```json
{"type": "state", "id": "k3x9", "value": true}
```

- `value` is `true`, `false` or `null`. `null` means that you do not know, and counts as not true. Say why in `message`, such as `"not connected"`. The editor shows it.
- Answer soon, also with `false` or `null`. A page waits for up to a second for its first answers.
- Keep watching until `unwatch`. When the settings change, there is an `unwatch` and a new `watch`, which can have the same `id`.
- Send only changes, and do not ask other programs again and again if they can tell you by themselves. A change shows on the deck when it stays for 0.3 seconds.
- The program runs as long as a condition of it is watched. Nothing is watched while no visible page needs it.

## Plugins that come with usrdeck

Spotify, Tidal, OpenXLR, Discord and Weather are plugins too. Each has a folder in the plugin folder, such as `discord.usrdeck`, and runs in a process of its own, such as `usrdeck-discord`. The program is a part of `usrdeckd`, so the folder has only `plugin.toml` and an icon.

You can remove them in the list of plugins, with `usrdeckctl plugin remove discord`, or by deleting the folder and reloading the plugins. A removed plugin does not run, connects to nothing and is not in the action list, also after an update. Its items stay in your profiles and work again when you add it back, which needs no download.

They run only while something needs them: an item on the deck, a page that asks or listens, or their open settings. After 5 minutes without any of that they end. Discord goes on after you muted yourself from the deck, because Discord would turn the microphone on again.

usrdeck knows these folders by what is in them, not by their names. If a file in one is changed, the plugin is off, and the list of plugins says so. **Restore**, or `usrdeckctl plugin add discord`, writes the folder again and keeps the changed one as `discord.usrdeck.old`, or with a number when that is there already. To use your own version, rename the folder and give it a program. An update renews only folders that nobody has changed.

Pages and other plugins can use them like any plugin that [offers an API](#offer-an-api), with `plugin:spotify`, `plugin:tidal`, `plugin:openxlr`, `plugin:discord` or `plugin:weather`. What they offer is described for [Spotify](../guide/spotify.md#in-your-own-widgets), [Tidal](../guide/tidal.md#in-your-own-widgets), [OpenXLR](../guide/openxlr.md#in-your-own-widgets), [Discord](../guide/discord.md#in-your-own-widgets) and [Weather](../guide/weather.md#in-your-own-widgets). A question to a removed plugin fails.

## Control usrdeck

A plugin can do most of what the editor can do, such as saving a profile, changing a volume or running an action. It names the permissions in `wants` and sends `call`:

```python
send({"type": "call", "id": 1, "call": {"call": "set-sound", "with": {"level": 0.5}}})
# {"type": "reply", "id": 1, "item": null, "result": {"ok": null}}
```

[Calls and permissions](permissions.md#calls) lists all calls and events.

!!! note
    Permissions of a native plugin are a promise, not a fence. It is a program that runs as you, so it can do what you can do. usrdeck only checks what goes through usrdeck.

After an update of its files, a plugin with `wants` has to be allowed again. It cannot have links in its folder.

## Offer an API

A plugin can offer functions and events to HTML widgets, the widget Custom and other plugins. Name them in `plugin.toml`:

```toml
[[api]]
name = "roll"
note = "Rolls a die with this number of sides, and tells the number"

[[api]]
name = "rolled"
note = "Event: somebody rolled this number"
```

A page that wants `plugin:dice` can then use them:

```js
const number = await usrdeck.plugins.dice.roll(6);
usrdeck.plugins.dice.on("rolled", (number) => console.log(number));
```

The plugin gets `ask` and sends `answer`. For an event it sends `emit`. If it does not run, the first question starts it.

```python
for line in sys.stdin:
    message = json.loads(line)
    if message["type"] == "ask" and message["name"] == "roll":
        number = random.randint(1, message["with"] or 6)
        send({"type": "answer", "id": message["id"], "result": {"ok": number}})
        send({"type": "emit", "name": "rolled", "with": number})
```

A function has one value and one answer, both any JSON. It has 10 seconds. Names have letters, digits, `-`, `_` and `.`, and cannot be `on` or `off`. Check what you get, because every page with the permission can send anything.

The repository has [this plugin](https://github.com/usrutils/usrdeck/tree/main/examples/plugins/dice.usrdeck) and [a page that uses it](https://github.com/usrutils/usrdeck/tree/main/examples/plugins/dice-roll.usrdeckweb). [Plugins made for other apps](other-plugins.md) cannot offer an API, because their format has no place for it.

## Offer a soundboard

With `soundboard = true` in `plugin.toml`, the plugin can be chosen in **Play a sound**, **Stop all sounds** and **Volume of the soundboard**, and `usrdeckctl soundboard create --from` makes keys for its sounds. It gets these questions as `ask` and sends `answer`:

| Name | `with` | Answer |
|---|---|---|
| `sounds` | | A list of sounds, see below |
| `play_sound` | `{"id": "horn", "volume": 0.8}` | `null`, or an error that the key shows. `volume` goes from 0 to 1 |
| `release_sound` | `{"id": "horn"}` | `null`. The key was let go. For sounds that play only while it is held |
| `stop_sound` | `{"id": "horn"}` | `null` |
| `stop_sounds` | | `null` |
| `sound_volume` | `null`, or a number from 0 to 1 | The volume of all sounds together. With a number, set it first. Without such a volume, answer with an error |

A sound has these keys:

| Key | |
|---|---|
| `id` | Stays the same after a restart, because profiles keep it |
| `name` | |
| `group` | A folder or category. Optional |
| `picture` | `pack:name`, a full path or a `data:` address. Optional |
| `seconds` | The length. With it, the key can show the progress. Optional |
| `is_ready` | `false` when it cannot be played now. Optional |
| `is_playing` | Optional |

Send two events with `emit`:

- `sounds_changed`, without a value, when there are other sounds or names.
- `sound_state` with `{"id": "horn", "is_playing": true, "part": 0.25}` when a sound starts and when it ends. `part` says how much of it is over and is optional. If you send it in between, five times a second is enough: with `seconds`, usrdeck moves the progress on by itself.

```python
SOUNDS = [{"id": "horn", "name": "Air horn", "group": "Jokes", "seconds": 1.5}]

for line in sys.stdin:
    message = json.loads(line)
    if message["type"] != "ask":
        continue
    result = {"ok": None}
    if message["name"] == "sounds":
        result = {"ok": SOUNDS}
    elif message["name"] == "play_sound":
        play(message["with"]["id"], message["with"]["volume"])
        state = {"id": message["with"]["id"], "is_playing": True}
        send({"type": "emit", "name": "sound_state", "with": state})
    elif message["name"] == "sound_volume":
        result = {"error": "This soundboard has no volume"}
    send({"type": "answer", "id": message["id"], "result": result})
```

The settings that only usrdeck knows, such as the fades, are hidden for the sounds of a plugin.

HTML widgets cannot offer a soundboard, because only native plugins offer an API. [Plugins made for other apps](other-plugins.md) cannot either: their format has no place for it, and they keep their own actions.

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
