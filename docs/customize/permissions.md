<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Calls and permissions

Pages in the widget Custom and plugins can ask the daemon for more than drawing: values of the computer, what plays, other pages of the deck, or something that another plugin offers. They have to say what they want, and you decide what they get.

## How it works

- A widget with code of its own does not run until you allow it. This also counts for one that wants nothing. Until then it shows "Not allowed".
- An item without any code runs at once, so a new one is no trouble. Code that you type in the editor keeps what you have allowed. If it wants something new, you are asked again.
- What you allow belongs to exactly this code in this item. When the code changes in another way, it stops and you are asked again.
- An item from an import, a copy or a profile file of somebody else always starts without permissions. What you have allowed is never in a profile or an export.
- You can allow less than the code wants. It runs, and the calls that you did not allow fail.

What you have allowed is in `~/.local/state/usrutils/usrdeck/grants.json`, and for scripts of [routines](routines.md) in `routine-grants.json` beside it. Only you can read these files. If one is broken, or other people could write to it, nothing in it is allowed and you are asked again.

`usrdeckctl code list` shows all items with code and all plugins that want something. `usrdeckctl code allow` and `usrdeckctl code forbid` change what they may do.

## Permissions

| Name | Allows |
|---|---|
| `system` | Load, memory, temperature and network speed of this computer |
| `player` | What plays, and control of it |
| `sound` | Volumes and mutes |
| `notify` | Notifications |
| `deck` | Names of profiles and pages, and switching between them. Slides and brightness. Plugins can also make the deck [flash](../guide/touch-strip.md#flash) |
| `actions` | Pressing keys and turning dials like you, and seeing when you do. It starts whatever you have put there |
| `open` | Opening pages in your browser. Data can leave your computer in the address |
| `network:example.org` | Talking to this server. `*.example.org` and `localhost:8080` work too |
| `plugin:lights` | Everything that the plugin with the id `lights` offers |
| `plugin:discord` | Muting you in Discord and moving you between voice channels, and the names of the people in your call. Together with `network:…` a page could send those names away |
| `plugin:weather` | The weather at your place, but not where it is. Together with `network:…` a page could send it away, and somebody could guess your region from it |
| `profiles` | Reading and changing all profiles and settings |
| `commands` | Running any program |

!!! warning
    `profiles` and `commands` give away your whole account. With `commands`, code can read and delete your files. With `profiles` it can save an item that runs a command, and it can read all addresses and passwords in your items. Only allow them for code that you have read or whose author you trust.

A permission for a plugin says nothing about what that plugin can do itself. If `lights` can switch off your house, so can everybody with `plugin:lights`.

### Native plugins

A [native plugin](plugins.md) is a program that runs as you. It can read your files and use the network without asking usrdeck, and usrdeck cannot stop it. For such a plugin, permissions only decide which calls the daemon answers. Install only those that you trust.

## Calls

This is the form in which the daemon gets them. In a page, the [usrdeck object](html-widgets.md) writes them for you.

```json
{"type": "call", "id": 1, "call": {"call": "set-sound", "with": {"level": 0.5}}}
```

The daemon answers with the same `id`:

```json
{"type": "reply", "id": 1, "item": null, "result": {"ok": null}}
{"type": "reply", "id": 1, "item": null, "result": {"error": "not allowed: sound"}}
```

Choose a new `id` for every call. With `item`, a plugin calls for one of its items, which has to be on the deck.

| Call | `with` | Needs | Answer |
|---|---|---|---|
| `look` | | | `accent`, `font`, `units` and `locale`, to look like the rest of the deck |
| `icon` | `name`, such as `ph-bold:heart` | | The icon as SVG text |
| `system` | | `system` | `cpu` and `memory` in percent, `memory_used` and `memory_all` in bytes, `temperature` in °C, `gpu` and `vram` in percent, `vram_used` and `vram_all` in bytes, `gpu_temperature` in °C, `download` and `upload` in bytes per second. `null` if unknown |
| `player` | | `player` | `player`, `title`, `artist`, `album`, `is_playing`, `position` and `length` in seconds, `volume` from 0 to 1, `cover` as a `data:` address. `null` without a player |
| `player-do` | `do`: `toggle`, `next`, `previous`, or `seek` with `to` in seconds | `player` | |
| `sound` | | `sound` | `outputs` and `inputs`, each with `id`, `name`, `level`, `muted` and `is_default` |
| `set-sound` | `id`, `level` from 0 to 1, `muted`. All are optional, without `id` it is the usual output | `sound` | |
| `notify` | `title`, `text` | `notify` | |
| `open` | `address`, only `http` and `https` | `open` | |
| `status`, `decks` | | `deck` | The open page and the brightness, or all decks |
| `pages` | | `deck` | All profiles with `id`, `name` and `pages` |
| `command` | A [command](plugins.md#messages-from-the-plugin) | `deck` | |
| `input` | Such as `{"input": "key-down", "key": 0}` | `actions` | |
| `run-action` | `action`, `settings` | `commands` | Presses an action that does not have to be on the deck |
| `run` | `program`, `arguments` | `commands` | Does not wait for its end. There is no shell in between |
| `profiles`, `save-profile`, `delete-profile` | | `profiles` | |
| `settings`, `save-settings` | | `profiles` | |
| `items`, `change-look`, `clear-spot`, `put-item`, `restore`, `keep` | | | Only for [routines](routines.md#a-script) |
| `ask` | `plugin`, `name`, `with` | `plugin:…` | What the plugin says |
| `subscribe`, `unsubscribe` | `topics` | Like the topics | |

There is no call that allows something. Only you can do that, in the editor or with `usrdeckctl`.

## Events

After `subscribe`, the daemon sends `{"type": "event", "topic": "system", "event": …}`.

| Topic | Needs | Event |
|---|---|---|
| `system`, `player`, `sound` | The same name | The same as the answer to the call, when it changes and at most once a second |
| `look` | | The same as the answer to `look` |
| `deck` | `deck` | The page, the brightness or a slide has changed |
| `input` | `actions` | Somebody uses the deck |
| `profiles` | `profiles` | A profile or the settings have changed |
| `plugin:lights` | `plugin:lights` | `name` and `with`, as the plugin sends them |

Whoever does not keep up misses events. An item that is not on the deck gets none, and its calls fail.

## Offering something to others

A plugin names what it offers in its manifest. The daemon passes questions on:

```json
{"type": "ask", "id": 7, "from": "a1b2", "from_name": "My widget", "name": "color", "with": "#ff0000"}
```

`from` is the id of the item or plugin that asks. The daemon fills it in, so nobody can pretend to be somebody else. Answer with the same `id`:

```json
{"type": "answer", "id": 7, "result": {"ok": null}}
{"type": "answer", "id": 7, "result": {"error": "the lamp is off"}}
```

To tell those who have subscribed that something has changed, send `{"type": "emit", "name": "changed", "with": …}`.

Everybody with the permission can ask for everything that you offer. Do not offer a way to run commands or read files.

## Limits

| | |
|---|---|
| Length of a call | 64 KiB, for `save-profile` 1 MiB |
| Length of an answer or event | 1 MiB |
| Calls that wait at the same time | 64 |
| Calls in a second | 50. `notify`, `run` and `run-action` count as 11, `open` as 27 |
| Time for an answer | 10 seconds |

These are for each item or plugin. Above a limit the call fails. Of more than 200 calls in a second, some get no answer at all.
