<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Settings and files

Everything has a place in the window. The files are plain text, so you can also copy or edit them.

## Folders { #folders }

These pages use the names on Linux. On Windows the folders are:

| Linux | Windows |
|---|---|
| `~/.config/usrutils/usrdeck/` | `%APPDATA%\usrutils\usrdeck\` |
| `~/.local/share/usrutils/usrdeck/` | `%LOCALAPPDATA%\usrutils\usrdeck\data\` |
| `~/.local/state/usrutils/usrdeck/` | `%LOCALAPPDATA%\usrutils\usrdeck\state\` |

You can type a name from the right column into the address bar of the Explorer. The [portable version](../guide/install.md#portable) has `config`, `data` and `state` in the folder `usrdeck-data` next to the programs.

## Files

### In `~/.config/usrutils/usrdeck/`

| File | What is in it | Format | If you delete it |
|---|---|---|---|
| `profiles/*.json` | Your profiles, one file each | 4 | The profile is gone |
| `daemon.json` | Settings of the daemon, such as the accent color, units and the tray icon | 3 | The settings are the usual ones again |
| `routines.json` | Your [routines](../customize/routines.md) | 1 | The routines are gone |
| `editor.toml` | Settings of the window | 1 | The same |
| `plugins.json` | Which plugins that come with usrdeck you removed, and their settings | 1 | You have to set these plugins up again |
| `plugin-browser.json` | Whether the [plugin browser](../customize/plugin-browser.md) is on, and its source | 1 | It is off again |
| `plugins/*.json` | What plugins made for other apps keep for themselves. Only you can read it, because there can be passwords in it | 1 | You have to set the plugin up again |

### In `~/.local/share/usrutils/usrdeck/`

| File | What is in it | Format | If you delete it |
|---|---|---|---|
| `plugins/` | Plugins and HTML widgets, also [those that come with usrdeck](../customize/plugins.md#plugins-that-come-with-usrdeck) | Their own | The plugins are gone. You can add back those that come with usrdeck |
| `drafts/` | Plugins that wait for your answer before they are installed | | Safe, while the daemon does not run |
| `icons/` | Your [icon packs](../customize/icon-packs.md). `pack.json` in each says its name and license | 1 | Their icons are missing on the deck. Without `pack.json` only the names are lost |
| `pictures/*.webp` | Copies of [your own pictures](../customize/icon-packs.md#use-a-single-picture) | | The pictures are missing on the deck |
| `pictures/index.sqlite` | A list of them with their old names | 1 | Safe. usrdeck makes a new one, without the old names |
| `backups/` | Copies of your settings from before an update | | Safe, if you do not need them |

### In `~/.local/state/usrutils/usrdeck/`

Stop the daemon first with `usrdeckctl quit` if you want to delete something here.

| File | What is in it | Format | If you delete it |
|---|---|---|---|
| `daemon.json` | The open profile and pages, and the brightness, of each deck. Also what kind of deck was used last, so that the window can show its layout while no deck is connected | 1 | Safe. usrdeck opens the first page |
| `grants.json` | What you have [allowed code of others](../customize/permissions.md) to do. Only you can read it | 1 | Safe. You are asked again |
| `routine-grants.json` | The same for the scripts of [routines](../customize/routines.md) | 1 | Safe. You are asked again |
| `stats/*.json` | [Statistics](../guide/statistics.md) of one year each, if you turned them on | 1 | They are lost for good |
| `web/*.json` | What widgets with a page keep for themselves | 1 | The widgets start from the beginning |
| `plugin-origins.json` | What came from the [plugin browser](../customize/plugin-browser.md), with its version and source | 1 | usrdeck does not tell you about updates of these any more |
| `plugin-list.json` | The last list of the plugin browser | 1 | Safe |
| `plugin-folders.json` | Which folders of plugins usrdeck wrote, and a checksum of each, to see whether somebody changed them | 1 | Safe |
| `discord.json` | The sign-in of the [Discord plugin](../guide/discord.md#what-is-saved). Do not share it | 2 | You have to sign in again. Sign out instead, so that the sign-in ends at Discord too |
| `discord-names.json` | Names of the channels and people that you chose for an item | 1 | Safe |
| `weather.json` | The last [weather](../guide/weather.md#source) of up to 20 places, with their coordinates. Only you can read it | 1 | Safe. It is asked for again |
| `apps.json`, `players.json`, `openxlr-*.json` | Names of apps, players and OpenXLR channels, for the choices in the settings | 1 | Safe. The lists fill again |
| `covers/` | The last covers | | Safe |
| `logs/` | One log for each plugin | | Safe |
| `crashes/` | [Crash reports](crash-reports.md) | | Safe |

### Formats

`format` in a file says which form it has, and `app` which version of usrdeck wrote it. `.usrdeckprofile` and `.usrdeckitem` files have both too, and their format is 1. In `index.sqlite` the format is the `user_version`.

A newer usrdeck reads files of an older one, and writes them in the new form when it saves them the next time. An older usrdeck never replaces a file that has a newer format. It says so in its messages and goes on without the file. If it is about profiles, settings, grants or the sign-in to Discord, you cannot change them until you install the newer version again.

If you have set `XDG_CONFIG_HOME`, `XDG_DATA_HOME` or `XDG_STATE_HOME`, usrdeck uses those on Linux.

To move to another computer, copy the first two [folders](#folders). `usrdeckd` reads profiles when it starts, so stop it before you edit them: `usrdeckctl quit`. A file that it cannot read is renamed and kept, and never deleted.

## editor.toml

```toml
format = 1
app = "1-rw"
theme = "system"
accent = "#4caf6d"
select-on-press = false
```

| Key | |
|---|---|
| `format`, `app` | See [Formats](#formats). Leave them as they are |
| `theme` | `"system"`, `"light"` or `"dark"` |
| `accent` | A color. Without it the window uses the green of usrdeck |
| `select-on-press` | A press on the deck selects that key in the window |
| `keys` | Shortcuts that you changed, see [Keys](../customize/keys.md#in-the-settings-file) |

## The daemon

`usrdeckd` writes its messages to standard error. When systemd runs it, read them with:

```sh
journalctl --user -u usrdeckd
```

| Option | |
|---|---|
| `--check-deck` | Shows a test picture for 20 seconds and prints what you press. Stop the running daemon first. `usrdeckctl check-deck` does [the same](../guide/decks.md#check) and can save it |
| `--simulate[=MODELS]` | Uses decks in memory instead of real ones, such as `--simulate=plus,xl` |

`USRDECK_HOME` puts all files into one folder, on Linux the socket too. That is handy for trying something without touching your own profiles.

## Privacy

usrdeck has no account and no telemetry, and it does not look for updates. [Statistics](../guide/statistics.md) are off at first and stay on your computer. The daemon itself uses the internet for four things: [covers](../guide/spotify.md#covers), only while a music action is on the deck, the sign-in to [Discord](../guide/discord.md), only after you have pressed Connect, the [weather](../guide/weather.md#source), only after you have searched for a place or chosen one, and the [plugin browser](../customize/plugin-browser.md#privacy), only after you have turned it on and when you use it. Plugins are programs of their own and can use the network. HTML widgets can only reach the servers that their `widget.toml` names.
