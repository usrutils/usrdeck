<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# HTML widgets

An HTML widget is a page that usrdeck shows on a key or on the touch strip. It is written in HTML, CSS and JavaScript, needs no build step, and can have any width. On Linux it needs WebKitGTK for GTK 4. On Windows it needs the [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) from Microsoft, which is a part of Windows 11 and of most computers with Windows 10.

There are two ways to make one:

- The widget **Custom** takes HTML, CSS and JavaScript in the editor. Nothing has to be installed.
- A folder with files is better for larger widgets, for pictures, and to give to others.

Both have the same [usrdeck object](#the-usrdeck-object).

## Custom

Add **Custom** from the action list to a key, a dial or the strip. It starts with a small clock that you can change. The page is the HTML with the CSS and the JavaScript already in it, so you need no `<link>` or `<script>`.

The editor shows errors with their line, and everything from `console.log`. The three texts can have 512 KiB together.

New code runs after you have allowed it, see [permissions](permissions.md). Code that you type yourself stays allowed. `usrdeckctl code set` takes the texts from files, if you like your own editor better.

`usrdeck.settings` is empty at first in Custom. It holds what the page saves with `usrdeck.setSettings`, at most 256 KiB. A page can never change its own code or permissions.

## A widget in a folder

A widget is a folder with the ending `.usrdeckweb` in `~/.local/share/usrutils/usrdeck/plugins`, or in `%LOCALAPPDATA%\usrutils\usrdeck\data\plugins` on Windows. This one shows a word that you can type in:

```toml title="word.usrdeckweb/widget.toml"
name = "Word"
description = "Shows one word"
icon = "ph-bold:text-aa"
places = ["key", "strip"]
width = 300

[[fields]]
type = "text"
key = "word"
label = "Word"
default = "Hello"

[[fields]]
type = "color"
key = "color"
label = "Color"
default = "#ffb454"
```

```html title="word.usrdeckweb/index.html"
<!doctype html>
<style>
  body { margin: 0; height: 100vh; display: grid; place-items: center;
         font: bold 32px sans-serif; }
</style>
<body>
<script>
  function show(settings) {
    document.body.textContent = settings.word;
    document.body.style.color = settings.color;
  }
  show(usrdeck.settings);
  usrdeck.on("settings", show);
  usrdeck.on("tap", () => usrdeck.done());
</script>
```

Load it with `usrdeckctl plugin reload`. The repository has [another example](https://github.com/usrutils/usrdeck/tree/main/examples/plugins/seconds.usrdeckweb), a clock with a ring for the seconds.

## widget.toml

| Key | |
|---|---|
| `name` | |
| `version`, `author`, `description`, `homepage`, `icon` | Optional |
| `places` | Any of `"key"`, `"dial"` and `"strip"`. The default is `["strip"]` |
| `width` | Pixels on the strip when somebody adds it. The default is 200 |
| `ignores_press` | `true` when it only shows something and a press of its key does nothing. A widget can then be linked to that key. The default is `false` |
| `frames_per_second` | From 1 to 60. The default is 30 |
| `wants` | [Permissions](permissions.md#permissions), such as `["system", "network:api.example.org"]`. The user is asked for them. The default is none |
| `fields` | Settings, written as for [native plugins](plugins.md#settings) |

## The usrdeck object

Functions with an answer return a Promise. When something is not allowed or does not work, it fails with a message:

```js
try {
  const { cpu } = await usrdeck.system();
  document.body.textContent = `${Math.round(cpu)} %`;
} catch (error) {
  console.error(error.message); // not allowed: system
}
```

[usrdeck.d.ts](usrdeck.d.ts) describes all of it for TypeScript and for editors such as VS Code.

### Without a permission

| | |
|---|---|
| `usrdeck.settings` | The settings, with your defaults filled in |
| `usrdeck.setSettings({ color: "#ff0000" })` | Replaces them. They are saved in the profile |
| `usrdeck.place` | `"key"`, `"dial"` or `"strip"` |
| `usrdeck.width`, `usrdeck.height` | In pixels of the deck |
| `usrdeck.done()` | Shows for a moment that it worked |
| `usrdeck.fail("No answer")` | Shows for a moment that it did not work |
| `const { accent } = await usrdeck.look()` | `accent`, `font`, `units` and `locale` of the deck |
| `div.innerHTML = await usrdeck.icon("ph-bold:heart")` | An icon of the [packs](icon-packs.md) as SVG |
| `await usrdeck.storage.set("best", 12)` | Saves a value on this computer. Each item has its own 1 MiB |
| `await usrdeck.storage.get("best")` | `null` if there is nothing. There are also `delete(key)`, `keys()` and `clear()` |
| `const stop = usrdeck.on("tap", run)` | Calls `run` for every event with this name, until you call `stop()` |

### With a permission

| | Needs |
|---|---|
| `const { cpu, memory } = await usrdeck.system()` | `system` |
| `const song = await usrdeck.player.get()` | `player` |
| `usrdeck.player.toggle()`, `next()`, `previous()`, `seek(30)` | `player` |
| `const { outputs, inputs } = await usrdeck.sound.get()` | `sound` |
| `usrdeck.sound.set({ level: 0.5, muted: false })` | `sound` |
| `usrdeck.notify("Tea", "It is ready")` | `notify` |
| `usrdeck.open("https://example.org")` | `open` |
| `const profiles = await usrdeck.deck.pages()` | `deck` |
| `usrdeck.deck.openPage(id)`, `openProfile(id)`, `nextPage()`, `previousPage()` | `deck` |
| `usrdeck.deck.command({ name: "brightness", value: 70 })` | `deck` |
| `usrdeck.deck.status()`, `usrdeck.deck.list()` | `deck` |
| `usrdeck.deck.input({ input: "key-down", key: 0 })` | `actions` |
| `const answer = await usrdeck.fetch("https://example.org/a.json")` | `network:example.org` |
| `await usrdeck.plugins.lights.set({ on: true })` | `plugin:lights` |
| `usrdeck.profiles.list()`, `save(profile)`, `delete(id)`, `settings()`, `saveSettings(settings)` | `profiles` |
| `usrdeck.run("notify-send", "Hello")` | `commands` |
| `usrdeck.runAction("builtin/clock", {})` | `commands` |

What comes back is described in [calls](permissions.md#calls).

`usrdeck.fetch` works like `fetch`, but also with servers that do not expect web pages (CORS). It has 10 seconds and takes answers up to 4 MiB. The usual `fetch`, pictures and WebSockets work with allowed servers as well.

### Events

| Event | |
|---|---|
| `settings` | The new settings |
| `size` | `width`, `height` |
| `keydown`, `keyup` | |
| `turn` | `dial`, `steps`, `pressed`. Clockwise is positive |
| `dialdown`, `dialup` | `dial` |
| `tap` | `x`, `y`, `long` |
| `swipe` | `from` and `to`, each with `x` and `y` |
| `look` | The colors, font or units have changed |
| `system`, `player`, `sound`, `deck`, `input`, `profiles` | See [events](permissions.md#events). They need the permission named there |

`usrdeck.plugins.lights.on("changed", run)` listens to a plugin. [Spotify](../guide/spotify.md#in-your-own-widgets), [Tidal](../guide/tidal.md#in-your-own-widgets), [OpenXLR](../guide/openxlr.md#in-your-own-widgets), [Discord](../guide/discord.md#in-your-own-widgets) and [Weather](../guide/weather.md#in-your-own-widgets) come with usrdeck and can be used like this too.

These are events of usrdeck. Mouse events of the page do not happen on the deck.

## Conditions

The [condition](../guide/conditions.md) **JavaScript** is code that decides which branch is shown. It has the same `usrdeck` object, and says with `usrdeck.answer` whether it is true:

```js
usrdeck.on("player", (song) => usrdeck.answer(song?.artist === "Nina Simone"));
```

- Answer at the start, and again whenever it changes. `usrdeck.answer(null, "no answer from the server")` means that you do not know. It counts as not true, and the editor shows the reason.
- It runs only after you have allowed it, with the [permissions](permissions.md) that it wants. Each condition with code is asked about on its own.
- There is no picture and no input. `usrdeck.place` is `"condition"`, and `setSettings`, `done` and `fail` do nothing. `usrdeck.storage` works.
- It runs only while a page with it is open, and starts from the beginning each time. For something that you want to know when you come back, use the storage.
- On Linux, conditions that need no server share one process and its limits below. If one of them hangs, all of them stop until the page is opened again. They cannot read anything from each other.

## What a page may do

- Read the files in its own folder, and nothing else on your disk
- Talk to the servers that you have allowed. All others are blocked, and the log says which
- No windows, downloads, camera, microphone or location

A page that does nothing but calculate for 10 seconds, or that takes more than 512 MiB, is stopped, and the deck shows "Stopped". It starts again when the page of the deck is opened the next time or its code changes. If a page sends more than 200 messages in a second, the rest is left out.

The console of a widget in a folder goes into `~/.local/state/usrutils/usrdeck/logs/`, one file for each widget. The one of Custom is in the editor.

The page closes a while after it left the deck and then starts from the beginning. Keep what matters in the settings or the storage. A page that does not change costs almost nothing, so stop animations that nobody needs.
