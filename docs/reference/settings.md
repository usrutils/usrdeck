<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Settings and files

Everything has a place in the window. The files are plain text, so you can also copy or edit them.

| Place | What is in it |
|---|---|
| `~/.config/usrutils/usrdeck/profiles/` | Your profiles, one JSON file each |
| `~/.config/usrutils/usrdeck/daemon.json` | Settings of the daemon, such as the accent color, units and the tray icon |
| `~/.config/usrutils/usrdeck/editor.toml` | Settings of the window |
| `~/.local/share/usrutils/usrdeck/plugins/` | Plugins and HTML widgets |
| `~/.local/share/usrutils/usrdeck/icons/` | Your [icon packs](../customize/icon-packs.md) |
| `~/.local/share/usrutils/usrdeck/pictures/` | Copies of [your own pictures](../customize/icon-packs.md#use-a-single-picture). `index.sqlite` is a list of them. usrdeck makes it again if it is missing |
| `~/.local/state/usrutils/usrdeck/daemon.json` | The open profile and pages, and the brightness, of each deck |
| `~/.local/state/usrutils/usrdeck/grants.json` | What you have [allowed code of others](../customize/permissions.md) to do. Only you can read it |
| `~/.local/state/usrutils/usrdeck/stats/` | [Statistics](../guide/statistics.md), if you turned them on |
| `~/.local/state/usrutils/usrdeck/logs/` | One log for each plugin |
| `~/.local/state/usrutils/usrdeck/crashes/` | [Crash reports](crash-reports.md) |
| `~/.local/state/usrutils/usrdeck/covers/` | The last covers |
| `~/.local/state/usrutils/usrdeck/discord.json` | The sign-in of the [Discord plugin](../guide/discord.md#what-is-saved). Do not share it |
| `~/.local/state/usrutils/usrdeck/discord-names.json` | Names of the channels and people that you chose for an item |

The state folder also has small lists with names of apps, players and OpenXLR channels, for the choices in the settings. You can delete the state folder while the daemon is not running. Then you are asked again before code of others runs. Only the statistics are lost for good, and you have to sign in to Discord again. Sign out first if you delete it for good, so that the sign-in ends at Discord too.

If you have set `XDG_CONFIG_HOME`, `XDG_DATA_HOME` or `XDG_STATE_HOME`, usrdeck uses those.

To move to another computer, copy the folder in `~/.config` and the one in `~/.local/share`. `usrdeckd` reads profiles when it starts, so stop it before you edit them: `usrdeckctl quit`. A file that it cannot read is renamed and kept, and never deleted.

## editor.toml

```toml
theme = "system"
accent = "#4caf6d"
select-on-press = false
```

| Key | |
|---|---|
| `theme` | `"system"`, `"light"` or `"dark"` |
| `accent` | A color. Without it the window uses the green of usrdeck |
| `select-on-press` | A press on the deck selects that key in the window |

## The daemon

`usrdeckd` writes its messages to standard error. When systemd runs it, read them with:

```sh
journalctl --user -u usrdeckd
```

| Option | |
|---|---|
| `--check-deck` | Shows a test picture for 20 seconds and prints what you press. Stop the running daemon first |
| `--simulate[=MODELS]` | Uses decks in memory instead of real ones, such as `--simulate=plus,xl` |

`USRDECK_HOME` puts all files and the socket into one folder. That is handy for trying something without touching your own profiles.

## Privacy

usrdeck has no account and no telemetry, and it does not look for updates. [Statistics](../guide/statistics.md) are off at first and stay on your computer. The daemon itself uses the internet for two things: [covers](../guide/spotify.md#covers), only while a music action is on the deck, and the sign-in to [Discord](../guide/discord.md), only after you have pressed Connect. Plugins are programs of their own and can use the network. HTML widgets can only reach the servers that their `widget.toml` names.
