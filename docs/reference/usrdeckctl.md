<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# usrdeckctl

`usrdeckctl` does from a terminal or a script what the window does. Every command and group has `--help`.

Profiles, pages, decks and slideshows can be given by name or id, actions by id. Keys, dials, pages and slides count from 1, keys from the top left.

## The deck

| Command | |
|---|---|
| `status` | The deck, the open profile and the brightness |
| `deck list`, `deck info` | The decks that are plugged in, and everything about one |
| `brightness [VALUE]` | Show it, set it with `40`, or change it with `+10` and `-10` |
| `press KEY` | Press and release a key. `--hold 800` holds it for 800 milliseconds |
| `press DIAL --dial` | The same for a dial |
| `turn DIAL STEPS` | Turn a dial. Clockwise is positive |
| `tap X [Y]` | Tap on the touch strip, with `--long` for a long tap |
| `swipe FROM TO` | Swipe over the strip |

`press`, `turn`, `tap` and `swipe` do what the real deck would do.

With several decks, all commands are about the first one. `--deck` takes the name or serial number of another one:

```sh
usrdeckctl --deck AB12C3D45678 page next
```

## Profiles and pages

| Command | |
|---|---|
| `profile list` | All profiles, with a star at the open one |
| `profile show [PROFILE]` | What is on the pages of a profile, or of the open one |
| `profile switch PROFILE` | Open a profile |
| `profile new NAME` | Add a profile with one empty page |
| `profile rename PROFILE NAME` | |
| `profile duplicate PROFILE [NAME]` | Copy a profile with everything in it |
| `profile delete PROFILE` | The last one stays |
| `page list` | The pages of the open profile. Those in folders are indented |
| `page switch PAGE` | Open a page of the open profile |
| `page next`, `page previous`, `page parent` | `parent` leaves a folder |
| `page new [NAME]` | `--in PAGE` makes a folder on that page |
| `page rename PAGE NAME` | |
| `page duplicate PAGE` | |
| `page move PAGE [POSITION]` | Without a position it goes to the end. `--in PAGE` moves it into a folder, `--out` out of all |
| `page delete PAGE` | The last one stays |
| `export PROFILE FILE` | Write a profile. `--format` takes `usrdeck`, `opendeck`, `mandodeck` or `elgato`. `--with-sounds` puts the sound files of a [soundboard](../guide/soundboard.md) into it |
| `soundboard create FOLDER...` | [Make keys from many sounds](../guide/soundboard.md), as a new profile, pages, a folder or on free keys. `--dry-run` only says what it would do |
| `soundboard list`, `soundboard add NAME FILE...`, `soundboard change NAME` | See your soundboards, add sounds, or change the look, order and pages of all their keys |
| `import PATH` | Add the profiles of a file or folder |

Commands that make something print its id.

## Items

An item is an action on a key, a dial or the touch strip. Its place is written like this:

| Place | |
|---|---|
| `key3` | The third key |
| `dial2` | The second dial |
| `strip200` | The widget at 200 pixels from the left of the touch strip. A new widget starts there |
| `background` | Behind the whole strip |
| an id | The item with this id, wherever it is |

| Command | |
|---|---|
| `item list` | What is on the page, with ids |
| `item show PLACE` | One item with its settings, look, extra actions and menu |
| `item add PLACE ACTION [NAME=VALUE]...` | Settings follow the action, the look goes into `--look NAME=VALUE`. `--replace` takes away what is there |
| `item set PLACE [NAME=VALUE]...` | Change settings. `--reset NAME` puts one back to its default. For a setting with a search, such as [the place of the weather](../guide/weather.md#choose-a-place), write what to search for. If that is not clear, it changes nothing and lists what it found |
| `item look PLACE [NAME=VALUE]...` | Change `title`, `icon`, `color`, `icon-color`, `background`, `accent`, `font`, `effect` or `hide-title`. `--reset NAME` leaves it to the action again |
| `item move FROM TO` | Two items change places |
| `item copy FROM TO` | |
| `item resize PLACE` | Change a widget with `--x`, `--width` and `--dials 1,2`. On a key, `--columns` and `--rows` say how many keys a [visualizer](../guide/visualizer.md#keys) covers, as a number or `all`. `item add` takes them too |
| `item toggle PLACE` | Make a [toggle](../guide/slideshows.md#toggle) of a key or widget, and print the id of its slideshow. `--held` holds the action as long as the key |
| `item flip PLACE` | Switch a toggle on the open page without running its action |
| `item link PLACE DIAL_OR_KEY` | Let a free dial control what is on a key, such as `item link key3 dial2`, or a free key press a widget, such as `item link strip0 key5` |
| `item unlink PLACE` | |
| `item remove PLACE...` | |
| `item extra add PLACE GESTURE ACTION [NAME=VALUE]...` | An action of your own for `press`, `press-twice`, `turn`, `turn-pressed` (turning while the dial is held down), `tap` or `swipe` on a dial or widget. A key has `press-twice` |
| `item export PLACE... FILE` | [Write items to a file](../guide/import-and-export.md#share-a-part-of-a-page), to pass them on. It lists the commands, addresses and other things inside that could be private |
| `item import FILE PLACE` | Put them on a page. `--replace` takes away what is there |
| `item extra move ID POSITION`, `item extra remove ID` | |
| `item menu set PLACE SIDE ACTION [NAME=VALUE]...` | The `left` or `right` button that comes up when you hold a finger on a widget |
| `item menu suggested PLACE` | The buttons that the action suggests |
| `item menu remove PLACE [SIDE]` | One button, or the whole menu |
| `action list [SEARCH]` | All actions. `--place` takes `key`, `dial` or `strip` |
| `action show ACTION` | Where it fits, and its settings with the values they take. |
| `plugin settings PLACE` | Open the settings page that a plugin has for an item |

These commands work on the open page. `--profile` and `--page` choose another one, and `--pinned` means [what is pinned to all pages](../guide/pages-and-profiles.md).

Put a clock on the second key, and give it a color:

```sh
usrdeckctl action show builtin/clock
usrdeckctl item add key2 builtin/clock --look title=Home
usrdeckctl item look key2 color=#ffb000
```

Make a widget 400 pixels wide, and take the first two dials for it:

```sh
usrdeckctl item resize strip0 --width 400 --dials 1,2
```

Put a visualizer on the whole first row of keys:

```sh
usrdeckctl item add key1 builtin/equalizer --columns all
```

Values are checked. If one is wrong, nothing changes and the message says what is allowed. `--unchecked` is for settings that a plugin has but does not list, and for actions of a plugin that does not run.

When somebody changes the same profile in the window at the same moment, `usrdeckctl` reads it again and makes its own change in the new one.

## Slideshows

| Command | |
|---|---|
| `slideshow list`, `slideshow show SLIDESHOW` | |
| `slideshow new [NAME]` | `--keys 1,2`, `--strip X WIDTH`, `--every SECONDS`, `--on GESTURES`, `--change KIND`, `--ms MS` and `--slides NUMBER` |
| `slideshow set SLIDESHOW` | The same options, and `--name` |
| `slideshow delete SLIDESHOW` | `--keep 1` leaves on the page what is on the first slide |
| `slide next [SLIDESHOW]`, `slide previous [SLIDESHOW]` | Without a name for all on the open page |
| `slide switch SLIDE [SLIDESHOW]` | |
| `slide new SLIDESHOW` | Add an empty slide |
| `slide duplicate SLIDESHOW SLIDE`, `slide move SLIDESHOW SLIDE POSITION` | |
| `slide time SLIDESHOW SLIDE [SECONDS]` | How long this slide stays. Without a time as long as the slideshow says |
| `slide picture SLIDESHOW SLIDE [PICTURE]` | A picture over all its places. Without one it is taken away |
| `slide delete SLIDESHOW SLIDE` | |

`--change` takes `none`, `fade`, `slide-left`, `slide-right`, `slide-up`, `slide-down`, `cover`, `key-by-key` and `morph`. With `--every 0` the slides change only by hand.

`--on press,tap` lets a press of the key or dial, or a tap on the strip, go to the next slide. `--on none` ends that. This puts two widgets in one place that change with each press of the third dial:

```sh
usrdeckctl slideshow new Volumes --strip 400 200 --every 0 --on press,tap
usrdeckctl item add strip400 builtin/volume --dials 3 --slideshow Volumes --slide 1
usrdeckctl item add strip400 builtin/volume --slideshow Volumes --slide 2
```

A [timer](../guide/clock.md#until) that always runs until 16:00:

```sh
usrdeckctl item add key4 builtin/timer ends=clock at=16:00
```

`item` commands take `--slideshow` and `--slide` to work on a slide:

```sh
usrdeckctl slideshow new Home --strip 0 800 --every 10 --change fade
usrdeckctl item add strip0 builtin/clock --slideshow Home --slide 1
usrdeckctl item add strip0 spotify/now --slideshow Home --slide 2
```

`--run short` also runs the action of the open slide, which makes a [toggle](../guide/slideshows.md#toggle), and `--run held` holds it as long as the key. For a shortcut with another icon while it is on:

```sh
usrdeckctl item add key3 builtin/hotkey keys=ctrl+shift+m
toggle=$(usrdeckctl item toggle key3)
usrdeckctl item look key3 icon=ph-bold:microphone-slash --slideshow "$toggle" --slide 2
```

## Conditions

| Command | |
|---|---|
| `condition list` | The places of the page that show something else [under a condition](../guide/conditions.md), and which branch they show |
| `condition show PLACE` | Every branch with its condition, the answers and the reason if one is not known |
| `condition kinds [SEARCH]` | All kinds of conditions, also those of plugins |

The place is a key, a dial, a position on the strip, or the name or id from the list. A star marks what is on the deck now. Answers are there only for the open page.

```text
$ usrdeckctl condition show key1
key1 (4c1d3f8e): shows 2 of 2
  1  If firefox is open: no
     key1        builtin/text
* 2  Otherwise
     key1        builtin/clock
```

Conditions and the items under them are changed in the window. `item` commands say so when a place belongs to one. They do not work on the slides of a slideshow.

`code allow ID` and `code set ID --js FILE` also take the id of a condition in JavaScript. `code list` shows it.

## Routines

| Command | |
|---|---|
| `routine list` | All [routines](../customize/routines.md), and why one does not run |
| `routine show ROUTINE` | What starts it and what it does. With `--json` in the form that `save` takes |
| `routine run ROUTINE`, `routine stop ROUTINE` | Start it now, also when it is off, or end it |
| `routine on ROUTINE`, `routine off ROUTINE` | Whether its triggers count |
| `routine save FILE` | Add a routine, or replace the one with the same `id` |
| `routine script ROUTINE` | Print its script. `--js FILE` replaces it, and `--wants` says what it asks for |
| `routine allow ROUTINE [PERMISSION]`, `routine forbid ROUTINE` | Let its script run, or stop it |
| `routine delete ROUTINE` | |

`ROUTINE` is its name or id. `run` does not wait for the end. If the run fails, `routine list` says why.

## Pictures, icons and fonts

| Command | |
|---|---|
| `picture add FILE` | Keep a copy and print its name, which goes into a look or a slide |
| `picture list` | |
| `picture clean` | Count the pictures that no profile uses. `--yes` deletes them |
| `icons find PACK [SEARCH]` | Icons of a pack, such as `icons find ph-bold play` |
| `icons add PATH` | Add an [icon pack](../customize/icon-packs.md). `--replace` if it is there already |
| `icons list`, `icons remove FAMILY` | Packs that you added |
| `fonts` | The fonts of this computer |

## Settings, plugins and the rest

| Command | |
|---|---|
| `settings list` | [All settings](settings.md) of the daemon with their values |
| `settings get NAME`, `settings set NAME VALUE`, `settings reset NAME` | |
| `show-time` | [Announce the time](../guide/clock.md#time-signal) now, to see how it looks |
| `show-closed` | Show for 5 seconds what the deck shows [when usrdeck is closed](../guide/decks.md#closed) |
| `notification try` | Show an example of a [notification on the deck](../guide/decks.md#notifications) |
| `notification apps` | Apps that sent a notification since usrdeck started |
| `show-fall snow`, `show-fall rain` | Let it [snow](../guide/decks.md#snow) or rain over the deck for eight seconds |
| `standby on`, `standby off`, `standby` | Darken the deck now, wake it, or ask whether it is in [standby](../guide/decks.md#standby) |
| `statistics show [YEAR]` | How the deck was used |
| `statistics delete` | Delete the statistics of all years |
| `watch` | Print what happens until ++ctrl+c++ |
| `crashes` | The [crash reports](crash-reports.md) of all usrdeck programs |
| `quit` | Stop the daemon |
| `check-deck` | [Try the deck](../guide/decks.md#check) for 20 seconds and print what helps with a problem. Stop the daemon first. `--output FILE` also saves it |
| `completions SHELL` | Completions for `bash`, `zsh` or `fish` |

```sh
usrdeckctl settings set units.temperature celsius
usrdeckctl settings set slow_when_busy on
usrdeckctl settings set slow_rate 10
usrdeckctl settings set time_signal quarter
usrdeckctl settings set key_effect ripple
usrdeckctl settings set dial_effect glow
usrdeckctl settings set standby.on on
usrdeckctl settings set closed.shows black
```

### Plugins and code

| Command | |
|---|---|
| `plugin list`, `plugin reload` | |
| `plugin show PLUGIN` | Its settings, its buttons, what it offers and what it may do |
| `plugin install FILE` | Install a plugin [from a folder, a ZIP file or a `.streamDeckPlugin` file](../customize/plugin-browser.md#file). It shows what is in it and asks. `--yes` does not ask. A program needs `--trust` too |
| `plugin remove PLUGIN`, `plugin add PLUGIN` | Take away a plugin with its folder. `add` brings back one that comes with usrdeck, also when its files were changed |
| `plugin browser [on\|off]` | Whether the [plugin browser](../customize/plugin-browser.md) is on. It is off at first, and the commands below need it |
| `plugin browse` | The list. `--search`, `--category` and `--kind` make it shorter |
| `plugin info ID` | Everything about one of them |
| `plugin get ID` | Install it, or a newer version. It asks like `plugin install`, and a native plugin or another source needs `--trust` too. `--out FOLDER` is for code for the widget Custom |
| `plugin updates` | What has a newer version. It installs nothing |
| `plugin source show`, `plugin source set URL`, `plugin source reset` | [Another list](../customize/plugin-browser.md#source) |
| `plugin set PLUGIN NAME=VALUE` | Change settings of the plugin itself |
| `plugin press PLUGIN BUTTON` | Press one of its buttons, such as `connect` |
| `plugin allow PLUGIN [PERMISSION]`, `plugin forbid PLUGIN` | [What it may do](../customize/permissions.md). Without a permission, everything that it asks for |
| `code list` | Items and plugins that need permission |
| `code show PLACE [html\|css\|js]` | The code of a widget [Custom](../customize/html-widgets.md#custom) |
| `code set PLACE` | Replace it with files: `--html`, `--css` and `--js`. `--wants` says what the code asks for. The example of a new widget goes away with the first file |
| `code allow PLACE [PERMISSION]`, `code forbid PLACE` | Let it run, or stop it |

Before something is allowed, the command lists what that means and asks. `--yes` skips the question.

```sh
usrdeckctl item add key1 web/custom
usrdeckctl code set key1 --js load.js --wants system
usrdeckctl code allow key1
```

`crashes`, `picture`, `icons` and `completions` also work while `usrdeckd` is not running.

## In scripts

`--json` prints JSON, also for errors.

| Exit code | |
|---|---|
| 0 | It worked |
| 1 | It did not work, and the reason is on standard error |
| 2 | The command was not understood |
| 3 | `usrdeckd` is not running |

Open another profile while a program runs:

```sh
usrdeckctl profile switch Games
some-game
usrdeckctl profile switch Default
```

Two commands that make and use an id:

```sh
id=$(usrdeckctl item add key5 builtin/clock)
usrdeckctl item set "$id" --reset style
```

## Completions

They also complete the names of profiles, pages, places, actions and settings, for which they ask the daemon.

The packages and the [install script](../guide/install.md) bring them along. If you built usrdeck yourself without `tools/install-linux.sh`, make them like this:

=== "fish"

    ```sh
    usrdeckctl completions fish > ~/.config/fish/completions/usrdeckctl.fish
    ```

=== "bash"

    ```sh
    usrdeckctl completions bash > ~/.local/share/bash-completion/completions/usrdeckctl
    ```

=== "zsh"

    ```sh
    usrdeckctl completions zsh > "${fpath[1]}/_usrdeckctl"
    ```

## The socket

`usrdeckctl` and the window talk to the daemon over `$XDG_RUNTIME_DIR/usrutils/usrdeck/usrdeckd.sock`. Your own programs can do that too. Every line is one JSON message:

```json
{"id": 1, "call": "command", "with": {"name": "next-page"}}
```

The reply has the same `id`, and a `result` with either `ok` or `error`. The messages are in [`crates/core/src/ipc.rs`](https://github.com/usrutils/usrdeck/blob/main/crates/core/src/ipc.rs). They can change with a new release.
