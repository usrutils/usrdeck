<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Routines

A routine is something that usrdeck does by itself: at a time, when something happens, or when you start it. It runs a list of actions, or a script in JavaScript that can change the whole deck.

Routines belong to this computer. They are not in profiles, so an import or a profile from somebody else never brings one.

## Triggers

A routine can have up to 16 triggers. Any of them starts it.

| Trigger | `when` | |
|---|---|---|
| Start of usrdeck | `start` | After the plugins and the deck are ready, or after 5 seconds |
| Time | `time` | `at`, such as `"07:30"`, and `days` from 1, Monday, to 7, Sunday. Without days it is every day |
| Every few minutes | `every` | `minutes`, counted from midnight. 15 is each quarter of an hour |
| A condition becomes true | `becomes` | `condition`, one of the [conditions](../guide/conditions.md#what-there-is) for places on a page, such as a program or the window in front |
| Another page or profile opens | `page-changed`, `profile-changed` | |
| A deck is connected or unplugged | `deck-connected`, `deck-gone` | |
| Standby starts or ends | `standby-starts`, `standby-ends` | |
| A key is pressed | `key` | `key`, counted from 0. What is on the key still does its own thing |
| A dial is pressed or turned | `dial` | `dial`, counted from 0, and `turn` |
| An event | `event` | See [below](#events) |

What is true already when usrdeck starts does not count for `becomes`: it has to become false first.

After the computer has slept, times that were missed are left out.

`only_if` is a condition too. While it is not true, triggers do nothing. When you start the routine yourself, it does not count.

A routine is about the deck where something happened, or the first one. With `deck`, the serial number of a deck, it is only about that one.

### Events

`topic` is one of those that [pages can subscribe to](permissions.md#events), such as `player` or `plugin:discord`. `name` is the name of an event of a plugin. With `of`, only a change of that part counts, and with `to` only a change to that value. This one starts when you join or leave a voice channel in Discord:

```json
{"id": "call", "when": "event", "topic": "plugin:discord", "name": "change", "of": "channel.id"}
```

The first event after the start only tells how it is, and starts nothing.

## Start it yourself

- Put the action **Run a routine** on a key, a dial or the strip.
- `usrdeckctl routine run NAME`

Both also work while the routine is off. Off means that no trigger starts it.

## A list of actions

The actions run one after the other, like presses of a key, with waits of up to 30 seconds between them. There can be 50 steps. Actions with code of their own and **Run a routine** cannot be in the list.

What the actions do stays, as if you had pressed them.

## A script

A script does not run until you allow it, like all [code](permissions.md#how-it-works). It says what it wants, and you decide what it gets. The usual [calls](permissions.md#calls) are there, and these, which only routines have:

| Call | In JavaScript | `with` | Needs | |
|---|---|---|---|---|
| `items` | `items()` | | `deck` | What is on the deck now: `spot`, `id`, `action` and `look` of each. Without the settings, because there can be passwords in them |
| `change-look` | `look(spot, look)` | `spot`, `look` | `deck` | Changes `title`, `icon`, `color`, `icon_color`, `background`, `accent`, `font`, `effect` or `hide_title` of what is there. `null` takes one away |
| `clear-spot` | `clear(spot)` | `spot` | `deck` | Nothing is there for now |
| `put-item` | `put(spot, item)` | `spot`, `item` with `action`, `settings` and `look` | `commands` | Puts something else there |
| `restore` | `restore()` | | `deck` | Takes these changes back, also those of other routines |
| `keep` | `keep()` | | `profiles` | Saves them in the profile |

`spot` is `{"key": 0}`, `{"dial": 0}`, `{"x": 0, "width": 200, "dials": [0]}` for the strip, or `{"background": true}` for what is behind the whole strip.

`put-item` needs `commands`, because the new item can run a program when somebody presses it. The command `routine` with `id` starts another routine and needs `actions`.

The functions are in `usrdeck.deck`, which also has `brightness(value)` and `standby(on)`. `usrdeck.runRoutine(id)` starts another routine. The [types](usrdeck.d.ts) list everything.

The script is the inside of an `async` function, so `await` and `return` work anywhere in it. `usrdeck.event` says why it runs: `when`, `trigger`, `deck` and `data`. All but `deck` are `null` when you start the routine yourself. `data` is what came with the event, and `null` if the script may not know it.

This one is for a condition such as "Discord is in a call". It turns the first key red, dims the deck, and is done:

```js
const { when } = usrdeck.event;
console.log("started by", when ?? "hand");
await usrdeck.deck.look({ key: 0 }, { title: "In a call", background: "#7a1f1f" });
await usrdeck.deck.brightness(30);
```

It wants `deck`. A second routine with only `await usrdeck.deck.restore();` takes it back when the call is over.

`usrdeck.storage` keeps something for the next run. What `console.log` prints is in the window with the code. An error ends the script, and its text says the line.

### Changes are only for now

These changes lie over the open page. They end when another page or profile opens, with `restore`, or when usrdeck stops. The brightness goes back then as well, unless somebody has changed it since. Only `keep` writes them into the profile. It does not work in places of a slideshow or of conditions.

### The end of a script

The script is over when it returns. What it has not waited for with `await` is cut off.

## Limits

| | |
|---|---|
| Routines | 100 |
| Length of a script | 512 KiB |
| One run | 60 seconds. A script that does not answer for 10 seconds is stopped earlier |
| Runs of one routine at a time | 1. One more start waits, and further ones replace it |
| Starts by triggers and other routines | 30 in a minute for each routine |

A routine does not start itself. What it does, and what follows from that within 2 seconds, starts neither the routine nor those that led to it.

When a routine fails three times in a row, it is turned off, and you get a notification with the reason.

## In the terminal

```sh
usrdeckctl routine list
usrdeckctl routine run Work
usrdeckctl routine script Work --js work.js --wants deck
usrdeckctl routine allow Work
```

`usrdeckctl routine save FILE` adds a routine from a file. This one opens a profile on workdays:

```json title="work.json"
{
  "id": "work",
  "name": "Work",
  "on": true,
  "triggers": [{"id": "morning", "when": "time", "at": "08:00", "days": [1, 2, 3, 4, 5]}],
  "does": {
    "do": "actions",
    "steps": [
      {"step": "action", "id": "open", "action": "builtin/profile", "settings": {"profile": "ID"}}
    ]
  }
}
```

`usrdeckctl profile list` shows the id of the profile. [All commands](../reference/usrdeckctl.md#routines)

They are saved in `routines.json`, see [settings](../reference/settings.md#files).
