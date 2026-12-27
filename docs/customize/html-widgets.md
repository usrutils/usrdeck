<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: EUPL-1.2
-->

# HTML widgets

An HTML widget is a page that usrdeck shows on a key or on the touch strip. It is written in HTML, CSS and JavaScript, needs no build step, and can have any width. It needs WebKitGTK for GTK 4.

## A small one

A widget is a folder with the ending `.usrdeckweb` in `~/.local/share/usrutils/usrdeck/plugins`. This one shows a word that you can type in:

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
| `frames_per_second` | From 1 to 60. The default is 30 |
| `network` | Servers the page may talk to, such as `["api.example.org", "*.example.com", "localhost:8080"]`. The default is none |
| `fields` | Settings, written as for [native plugins](plugins.md#settings) |

## The usrdeck object

| | |
|---|---|
| `usrdeck.settings` | The settings, with your defaults filled in |
| `usrdeck.setSettings(settings)` | Replaces them. They are saved in the profile |
| `usrdeck.place` | `"key"`, `"dial"` or `"strip"` |
| `usrdeck.width`, `usrdeck.height` | In pixels of the deck |
| `usrdeck.done()` | Shows for a moment that it worked |
| `usrdeck.fail(message)` | Shows for a moment that it did not work |
| `usrdeck.on(name, run)` | Calls `run` for every event with this name |

| Event | |
|---|---|
| `settings` | The new settings |
| `size` | `width`, `height` |
| `keydown`, `keyup` | |
| `turn` | `dial`, `steps`, `pressed`. Clockwise is positive |
| `dialdown`, `dialup` | `dial` |
| `tap` | `x`, `y`, `long` |
| `swipe` | `from` and `to`, each with `x` and `y` |

These are events of usrdeck. Mouse events of the page do not happen on the deck.

## What a page may do

- Read the files in its own folder, and nothing else on your disk
- Talk to the servers in `network`. All others are blocked, and the log says which
- No windows, downloads, camera, microphone or location

`console.log` and errors go into `~/.local/state/usrutils/usrdeck/logs/`, one file for each widget.

The page closes a while after it left the deck and then starts from the beginning. Keep what matters in the settings. A page that does not change costs almost nothing, so stop animations that nobody needs.
